//! Features and Milestones in a project archive.
//!
//! Most of their rows travel like any other: IDs are remapped, links resolve
//! inside the archive. Two columns are different. A Milestone's starting
//! scope keeps Issues that were purged or moved away after activation, and a
//! scope path keeps the Plan or Feature it was chosen from after that record
//! is deleted. Those references cannot resolve in the archive, and on another
//! database their source IDs could name an unrelated record. Import keeps
//! every such row and stores the reference as the negated source ID, which no
//! live record has, so it reads as gone exactly as it did at the source.
//!
//! Imports run with every trigger suspended, so the rules those triggers keep
//! (status flow, a baseline only once activated, the completion gate) are
//! checked here before any row is written.
use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;
use serde_json::Value;

use super::{
    IdMaps, MAX_NUMBER_HIGH_WATER, Manifest, Result, Row, Spec, invalid, number, spec, text,
};

const FEATURE_STATUSES: &[&str] = &["active", "archived"];
const MILESTONE_STATUSES: &[&str] = &["planned", "active", "completed", "cancelled"];
const CHECK_RESULTS: &[&str] = &["pending", "passed", "failed"];
const MAX_URL: usize = 2048;

/// Columns that name a record which may no longer exist, so they are not
/// foreign keys: export keeps the row, import keeps it as a gone reference.
pub(super) fn retained_column(table: &str, column: &str) -> bool {
    matches!(
        (table, column),
        ("milestone_baseline", "issue_id") | ("milestone_issues", "source_id")
    )
}

/// Export order. The link tables are `WITHOUT ROWID`, so they are read in
/// key order instead.
pub(super) fn row_order(table: &str) -> &'static str {
    match table {
        "feature_issues" => "feature_id, issue_id",
        "feature_plans" => "feature_id, plan_id",
        "feature_attachments" => "feature_id, attachment_id",
        "milestone_issues" => "milestone_id, issue_id, source, source_id",
        "milestone_plans" => "milestone_id, plan_id",
        "milestone_features" => "milestone_id, feature_id",
        "milestone_baseline" => "milestone_id, issue_id",
        _ => "rowid",
    }
}

/// The table a scope path's `source_id` points into.
fn source_table(source: &str) -> Result<&'static str> {
    match source {
        "direct" => Ok("issues"),
        "plan" => Ok("plans"),
        "feature" => Ok("features"),
        _ => Err(invalid("invalid milestone scope source")),
    }
}

/// The destination ID for a source reference in `ids`, or the negated source
/// ID when the record is not in the archive. A reference that is already
/// non-positive (one an earlier import kept) stays as it is.
fn retained_id(id: i64, ids: &BTreeMap<i64, i64>) -> i64 {
    match ids.get(&id) {
        Some(new) => *new,
        None if id > 0 => -id,
        None => id,
    }
}

/// Rewrite the retained columns of one imported row.
pub(super) fn retain_references(
    s: &Spec,
    original: &Row,
    row: &mut Row,
    maps: &IdMaps,
) -> Result<()> {
    let (column, table) = match s.name {
        "milestone_baseline" => ("issue_id", "issues"),
        "milestone_issues" => ("source_id", source_table(text(s.get(original, "source"))?)?),
        _ => return Ok(()),
    };
    let id = retained_id(number(s.get(original, column))?, &maps[table]);
    s.set(row, column, id.into());
    Ok(())
}

/// Attachments named as check evidence. They belong to the archive even when
/// nothing links them.
pub(super) fn evidence_attachments(m: &Manifest) -> Result<BTreeSet<i64>> {
    let s = spec("milestone_check_results")?;
    let mut ids = BTreeSet::new();
    for row in m.rows("milestone_check_results") {
        let value = s.get(row, "attachment_id");
        if !value.is_null() {
            ids.insert(number(value)?);
        }
    }
    Ok(ids)
}

/// Attachments a Feature keeps. Like evidence, they belong to the archive
/// even when no issue, page or comment links them.
pub(super) fn feature_attachments(m: &Manifest) -> Result<BTreeSet<i64>> {
    let s = spec("feature_attachments")?;
    m.rows("feature_attachments")
        .iter()
        .map(|row| number(s.get(row, "attachment_id")))
        .collect()
}

fn one_of(value: &Value, allowed: &[&str], what: &str) -> Result<()> {
    if allowed.contains(&text(value)?) {
        Ok(())
    } else {
        Err(invalid(format!("invalid {what}")))
    }
}

fn valid_date(value: &Value) -> Result<()> {
    if value.is_null() {
        return Ok(());
    }
    let day = text(value)?;
    if day.len() == 10 && chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").is_ok() {
        Ok(())
    } else {
        Err(invalid("invalid milestone date"))
    }
}

/// Reject a second row with the same key.
fn unique<K: Ord>(seen: &mut BTreeSet<K>, key: K, what: &str) -> Result<()> {
    if seen.insert(key) {
        Ok(())
    } else {
        Err(invalid(format!("duplicate {what}")))
    }
}

/// Link tables keyed by both their columns.
fn validate_pairs(m: &Manifest) -> Result<()> {
    for (table, left, right) in [
        ("feature_issues", "feature_id", "issue_id"),
        ("feature_plans", "feature_id", "plan_id"),
        ("feature_attachments", "feature_id", "attachment_id"),
        ("milestone_plans", "milestone_id", "plan_id"),
        ("milestone_features", "milestone_id", "feature_id"),
    ] {
        let s = spec(table)?;
        let mut seen = BTreeSet::new();
        for row in m.rows(table) {
            let key = (number(s.get(row, left))?, number(s.get(row, right))?);
            unique(&mut seen, key, &format!("{table} row"))?;
        }
    }
    Ok(())
}

struct MilestoneState {
    status: String,
    activated: bool,
}

fn validate_milestones(m: &Manifest) -> Result<BTreeMap<i64, MilestoneState>> {
    let s = spec("milestones")?;
    let mut milestones = BTreeMap::new();
    for row in m.rows("milestones") {
        let status = text(s.get(row, "status"))?;
        one_of(s.get(row, "status"), MILESTONE_STATUSES, "milestone status")?;
        let activated = !s.get(row, "activated_at").is_null();
        let closed = !s.get(row, "closed_at").is_null();
        let figures = s.get(row, "final_figures");
        let consistent = match status {
            "planned" => !activated && !closed,
            "active" => activated && !closed,
            "completed" => activated && closed,
            _ => closed,
        } && closed != figures.is_null();
        if !consistent {
            return Err(invalid(
                "milestone status, activation and final figures disagree",
            ));
        }
        if let Some(json) = figures.as_str()
            && serde_json::from_str::<crate::db::models::MilestoneFigures>(json).is_err()
        {
            return Err(invalid("unreadable milestone final figures"));
        }
        valid_date(s.get(row, "start_date"))?;
        valid_date(s.get(row, "target_date"))?;
        let mark = number(s.get(row, "check_mark"))?;
        if !(0..=MAX_NUMBER_HIGH_WATER).contains(&mark) {
            return Err(invalid("invalid milestone check number mark"));
        }
        milestones.insert(
            number(s.get(row, "id"))?,
            MilestoneState {
                status: status.to_string(),
                activated,
            },
        );
    }
    Ok(milestones)
}

fn validate_scope(
    m: &Manifest,
    maps: &IdMaps,
    milestones: &BTreeMap<i64, MilestoneState>,
) -> Result<()> {
    let s = spec("milestone_issues")?;
    let mut seen = BTreeSet::new();
    for row in m.rows("milestone_issues") {
        let source = text(s.get(row, "source"))?;
        let issue = number(s.get(row, "issue_id"))?;
        let source_id = number(s.get(row, "source_id"))?;
        if source == "direct" && source_id != issue {
            return Err(invalid(
                "a direct milestone scope path must name its own issue",
            ));
        }
        let key = (
            number(s.get(row, "milestone_id"))?,
            issue,
            source,
            retained_id(source_id, &maps[source_table(source)?]),
        );
        unique(&mut seen, key, "milestone scope path")?;
    }

    let s = spec("milestone_baseline")?;
    let mut seen = BTreeSet::new();
    for row in m.rows("milestone_baseline") {
        let milestone = number(s.get(row, "milestone_id"))?;
        if !milestones
            .get(&milestone)
            .is_some_and(|state| state.activated)
        {
            return Err(invalid("a milestone baseline needs an activated milestone"));
        }
        let issue = retained_id(number(s.get(row, "issue_id"))?, &maps["issues"]);
        unique(&mut seen, (milestone, issue), "milestone baseline issue")?;
    }
    Ok(())
}

fn validate_checks(m: &Manifest, milestones: &BTreeMap<i64, MilestoneState>) -> Result<()> {
    let s = spec("milestone_checks")?;
    let mut numbers = BTreeSet::new();
    let mut required = BTreeMap::new();
    for row in m.rows("milestone_checks") {
        let milestone = number(s.get(row, "milestone_id"))?;
        let check_number = number(s.get(row, "number"))?;
        if !(1..=MAX_NUMBER_HIGH_WATER).contains(&check_number) {
            return Err(invalid("invalid milestone check number"));
        }
        unique(
            &mut numbers,
            (milestone, check_number),
            "milestone check number",
        )?;
        required.insert(
            number(s.get(row, "id"))?,
            (milestone, number(s.get(row, "required"))? == 1),
        );
    }

    let s = spec("milestone_check_results")?;
    let mut latest: BTreeMap<i64, (i64, &str)> = BTreeMap::new();
    for row in m.rows("milestone_check_results") {
        one_of(
            s.get(row, "result"),
            CHECK_RESULTS,
            "milestone check result",
        )?;
        if let Some(url) = s.get(row, "url").as_str() {
            let lower = url.get(..8).unwrap_or(url).to_ascii_lowercase();
            if url.len() > MAX_URL
                || !(lower.starts_with("http://") || lower.starts_with("https://"))
            {
                return Err(invalid("invalid milestone check evidence link"));
            }
        }
        let id = number(s.get(row, "id"))?;
        let check = number(s.get(row, "check_id"))?;
        let result = text(s.get(row, "result"))?;
        if latest
            .get(&check)
            .is_none_or(|(previous, _)| *previous < id)
        {
            latest.insert(check, (id, result));
        }
    }

    // The completion gate: every required check's latest result passed.
    for (check, (milestone, is_required)) in &required {
        let completed = milestones
            .get(milestone)
            .is_some_and(|state| state.status == "completed");
        let passed = latest
            .get(check)
            .is_some_and(|(_, result)| *result == "passed");
        if completed && *is_required && !passed {
            return Err(invalid(
                "a completed milestone has a required check that did not pass",
            ));
        }
    }
    Ok(())
}

/// The rules the Feature and Milestone triggers and constraints keep, checked
/// before an import writes anything.
pub(super) fn validate_rows(m: &Manifest, maps: &IdMaps) -> Result<()> {
    let features = spec("features")?;
    for row in m.rows("features") {
        one_of(
            features.get(row, "status"),
            FEATURE_STATUSES,
            "feature status",
        )?;
    }
    validate_pairs(m)?;
    let milestones = validate_milestones(m)?;
    validate_scope(m, maps, &milestones)?;
    validate_checks(m, &milestones)
}

/// Check numbers are never reused inside a Milestone. The trigger that keeps
/// the mark is suspended during an import, so raise it to every imported
/// check's number.
pub(super) fn settle_check_marks(conn: &Connection, project: i64) -> Result<()> {
    conn.execute(
        "UPDATE milestones
            SET check_mark = MAX(check_mark,
                COALESCE((SELECT MAX(number) FROM milestone_checks c
                           WHERE c.milestone_id = milestones.id), 0))
          WHERE project_id = ?1",
        [project],
    )?;
    Ok(())
}
