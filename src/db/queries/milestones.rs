//! Milestones: optional, agreed delivery goals with explicit scope
//! (migration 081).
//!
//! Scope is a set of Issues of the Milestone's project. Each Issue enters by
//! one or more paths: picked directly, chosen from a Plan's steps, or chosen
//! from a Feature's Issues. Linking a Plan or Feature never brings in work
//! that was not chosen, and a later change to the Plan or Feature leaves the
//! chosen scope alone.
//!
//! Activation is explicit and happens once: it copies the scope to the
//! baseline. Completing or cancelling preserves the figures as they stood.
//! The schema refuses a second baseline or a change to preserved figures, so
//! the rules hold for every caller.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};

use crate::db::models::*;
use crate::error::LificError;

use super::{savepoint, unescape_text};

pub mod checks;

const MILESTONE_STATUSES: [&str; 4] = ["planned", "active", "completed", "cancelled"];

/// Resolve "PROJ-MS-7" to a milestone id.
pub fn resolve_milestone_identifier(
    conn: &Connection,
    identifier: &str,
) -> Result<i64, LificError> {
    let idx = identifier.rfind("-MS-").ok_or_else(|| {
        LificError::BadRequest(format!("invalid milestone identifier: {identifier}"))
    })?;
    let project_ident = &identifier[..idx];
    let sequence: i64 = identifier[idx + 4..]
        .parse()
        .map_err(|_| LificError::BadRequest(format!("invalid sequence in: {identifier}")))?;

    conn.query_row(
        "SELECT m.id FROM milestones m
         JOIN projects p ON p.id = m.project_id
         WHERE p.identifier = ?1 AND m.sequence = ?2",
        params![project_ident, sequence],
        |row| row.get(0),
    )
    .optional()?
    .ok_or_else(|| LificError::NotFound(format!("milestone {identifier} not found")))
}

/// The project a milestone belongs to, for authorization before a read or
/// write.
pub fn milestone_project_id(conn: &Connection, id: i64) -> Result<i64, LificError> {
    conn.query_row(
        "SELECT project_id FROM milestones WHERE id = ?1",
        params![id],
        |row| row.get(0),
    )
    .optional()?
    .ok_or_else(|| LificError::NotFound(format!("milestone {id} not found")))
}

const MILESTONE_COLUMNS: &str = "m.id, m.project_id, m.sequence, p.identifier, m.title, m.goal,
        m.status, m.start_date, m.target_date, m.activated_at, ua.username,
        m.closed_at, uc.username, m.final_figures, m.created_at, m.updated_at,
        (SELECT COUNT(*) FROM milestone_plans mp WHERE mp.milestone_id = m.id),
        (SELECT COUNT(*) FROM milestone_features mf WHERE mf.milestone_id = m.id)";

const MILESTONE_FROM: &str = "FROM milestones m
         JOIN projects p ON p.id = m.project_id
         LEFT JOIN users ua ON ua.id = m.activated_by
         LEFT JOIN users uc ON uc.id = m.closed_by";

/// A header row plus the stored final figures, before live figures are read.
fn row_to_milestone(row: &rusqlite::Row<'_>) -> rusqlite::Result<(Milestone, Option<String>)> {
    let project: String = row.get(3)?;
    let sequence: i64 = row.get(2)?;
    Ok((
        Milestone {
            id: row.get(0)?,
            project_id: row.get(1)?,
            sequence,
            identifier: format!("{project}-MS-{sequence}"),
            title: row.get(4)?,
            goal: row.get(5)?,
            status: row.get(6)?,
            start_date: row.get(7)?,
            target_date: row.get(8)?,
            activated_at: row.get(9)?,
            activated_by: row.get(10)?,
            closed_at: row.get(11)?,
            closed_by: row.get(12)?,
            created_at: row.get(14)?,
            updated_at: row.get(15)?,
            figures: MilestoneFigures::default(),
            figures_final: false,
            plan_count: row.get(16)?,
            feature_count: row.get(17)?,
            issues: Vec::new(),
            plans: Vec::new(),
            features: Vec::new(),
            removed: Vec::new(),
            check_summary: MilestoneCheckSummary::default(),
            can_complete: false,
            checks: Vec::new(),
        },
        row.get(13)?,
    ))
}

/// "PROJ-MS-n" for a milestone id.
fn milestone_identifier(conn: &Connection, id: i64) -> Result<String, LificError> {
    conn.query_row(
        "SELECT p.identifier || '-MS-' || m.sequence
         FROM milestones m JOIN projects p ON p.id = m.project_id WHERE m.id = ?1",
        params![id],
        |row| row.get(0),
    )
    .optional()?
    .ok_or_else(|| LificError::NotFound(format!("milestone {id} not found")))
}

/// Fill in the figures: the preserved ones once closed, live ones otherwise.
fn with_figures(
    conn: &Connection,
    (mut milestone, final_figures): (Milestone, Option<String>),
) -> Result<Milestone, LificError> {
    match final_figures {
        Some(json) => {
            milestone.figures = serde_json::from_str(&json).map_err(|error| {
                LificError::Internal(format!(
                    "stored figures of {} are unreadable: {error}",
                    milestone.identifier
                ))
            })?;
            milestone.figures_final = true;
        }
        None => {
            milestone.figures = live_figures(conn, milestone.id, milestone.activated_at.is_some())?;
        }
    }
    milestone.check_summary = checks::summary(conn, milestone.id)?;
    milestone.can_complete = milestone.status == "active" && milestone.check_summary.blocking == 0;
    Ok(milestone)
}

/// The live scope of a milestone: Issues reached by any path that are still
/// in its project and not in the trash. A CTE body taking the milestone id as
/// `?1`.
const LIVE_SCOPE: &str = "SELECT DISTINCT i.id, i.status
         FROM milestone_issues mi
         JOIN milestones m ON m.id = mi.milestone_id
         JOIN issues i ON i.id = mi.issue_id
          AND i.deleted_at IS NULL AND i.project_id = m.project_id
         WHERE mi.milestone_id = ?1";

/// An open Issue has an open blocker through the existing `blocks` relation.
const HAS_OPEN_BLOCKER: &str = "EXISTS (
            SELECT 1 FROM issue_relations r
            JOIN issues b ON b.id = r.source_id AND b.deleted_at IS NULL
            WHERE r.target_id = s.id AND r.relation_type = 'blocks'
              AND b.status NOT IN ('done', 'cancelled'))";

fn live_figures(
    conn: &Connection,
    milestone_id: i64,
    activated: bool,
) -> Result<MilestoneFigures, LificError> {
    let sql = format!(
        "WITH scope AS ({LIVE_SCOPE}),
              base AS (SELECT issue_id FROM milestone_baseline WHERE milestone_id = ?1)
         SELECT
            (SELECT COUNT(*) FROM base),
            (SELECT COUNT(*) FROM scope),
            (SELECT COUNT(*) FROM scope WHERE id NOT IN (SELECT issue_id FROM base)),
            (SELECT COUNT(*) FROM base WHERE issue_id NOT IN (SELECT id FROM scope)),
            (SELECT COUNT(*) FROM scope WHERE status = 'done'),
            (SELECT COUNT(*) FROM scope WHERE status = 'done'
                AND id IN (SELECT issue_id FROM base)),
            (SELECT COUNT(*) FROM scope WHERE status = 'cancelled'),
            (SELECT COUNT(*) FROM scope WHERE status NOT IN ('done', 'cancelled')),
            (SELECT COUNT(*) FROM scope s WHERE s.status NOT IN ('done', 'cancelled')
                AND {HAS_OPEN_BLOCKER})"
    );
    let figures = conn.query_row(&sql, params![milestone_id], |row| {
        Ok(MilestoneFigures {
            baseline: Some(row.get(0)?),
            scope: row.get(1)?,
            added: row.get(2)?,
            removed: row.get(3)?,
            delivered: row.get(4)?,
            baseline_delivered: row.get(5)?,
            cancelled: row.get(6)?,
            open: row.get(7)?,
            blocked: row.get(8)?,
        })
    })?;
    if activated {
        Ok(figures)
    } else {
        Ok(MilestoneFigures {
            baseline: None,
            added: 0,
            removed: 0,
            baseline_delivered: 0,
            ..figures
        })
    }
}

fn read_milestone_row(conn: &Connection, id: i64) -> Result<Milestone, LificError> {
    let row = conn
        .query_row(
            &format!("SELECT {MILESTONE_COLUMNS} {MILESTONE_FROM} WHERE m.id = ?1"),
            params![id],
            row_to_milestone,
        )
        .optional()?
        .ok_or_else(|| LificError::NotFound(format!("milestone {id} not found")))?;
    with_figures(conn, row)
}

/// A milestone with its scope, links, removed baseline work and figures.
pub fn get_milestone(conn: &Connection, id: i64) -> Result<Milestone, LificError> {
    let mut milestone = read_milestone_row(conn, id)?;
    milestone.issues = scope_issues(conn, id)?;
    milestone.checks = checks::list_checks(conn, id)?;

    let mut stmt = conn.prepare_cached(
        "SELECT pl.id, pp.identifier || '-PLAN-' || pl.sequence, pl.title, pl.status,
                (SELECT COUNT(*) FROM plan_steps s WHERE s.plan_id = pl.id),
                (SELECT COALESCE(SUM(s.done), 0) FROM plan_steps s WHERE s.plan_id = pl.id),
                (SELECT COUNT(DISTINCT mi.issue_id) FROM milestone_issues mi
                   JOIN issues i ON i.id = mi.issue_id
                    AND i.deleted_at IS NULL AND i.project_id = ?2
                  WHERE mi.milestone_id = mp.milestone_id
                    AND mi.source = 'plan' AND mi.source_id = pl.id),
                mp.created_at
         FROM milestone_plans mp
         JOIN plans pl ON pl.id = mp.plan_id
         JOIN projects pp ON pp.id = pl.project_id
         WHERE mp.milestone_id = ?1
         ORDER BY mp.created_at, pl.sequence",
    )?;
    milestone.plans = stmt
        .query_map(params![id, milestone.project_id], |row| {
            Ok(MilestonePlan {
                id: row.get(0)?,
                identifier: row.get(1)?,
                title: row.get(2)?,
                status: row.get(3)?,
                step_count: row.get(4)?,
                done_count: row.get(5)?,
                chosen_count: row.get(6)?,
                linked_at: row.get(7)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let mut stmt = conn.prepare_cached(
        "SELECT f.id, fp.identifier || '-FEAT-' || f.sequence, f.title, f.status,
                (SELECT COUNT(DISTINCT mi.issue_id) FROM milestone_issues mi
                   JOIN issues i ON i.id = mi.issue_id
                    AND i.deleted_at IS NULL AND i.project_id = ?2
                  WHERE mi.milestone_id = mf.milestone_id
                    AND mi.source = 'feature' AND mi.source_id = f.id),
                mf.created_at
         FROM milestone_features mf
         JOIN features f ON f.id = mf.feature_id
         JOIN projects fp ON fp.id = f.project_id
         WHERE mf.milestone_id = ?1
         ORDER BY mf.created_at, f.sequence",
    )?;
    milestone.features = stmt
        .query_map(params![id, milestone.project_id], |row| {
            Ok(MilestoneFeature {
                id: row.get(0)?,
                identifier: row.get(1)?,
                title: row.get(2)?,
                status: row.get(3)?,
                chosen_count: row.get(4)?,
                linked_at: row.get(5)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let mut stmt = conn.prepare_cached(&format!(
        "WITH scope AS ({LIVE_SCOPE})
         SELECT b.issue_id, b.identifier, b.title, b.status, i.status
         FROM milestone_baseline b
         LEFT JOIN issues i ON i.id = b.issue_id
         WHERE b.milestone_id = ?1 AND b.issue_id NOT IN (SELECT id FROM scope)
         ORDER BY b.identifier"
    ))?;
    milestone.removed = stmt
        .query_map(params![id], |row| {
            Ok(MilestoneRemovedIssue {
                id: row.get(0)?,
                identifier: row.get(1)?,
                title: row.get(2)?,
                baseline_status: row.get(3)?,
                status: row.get(4)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;

    Ok(milestone)
}

/// The Issues in scope, each once with every path that reaches it and its
/// open blockers.
fn scope_issues(conn: &Connection, id: i64) -> Result<Vec<MilestoneIssue>, LificError> {
    let mut stmt = conn.prepare_cached(
        "SELECT i.id, ip.identifier || '-' || i.sequence, i.title, i.status, i.priority,
                i.module_id, mo.name, b.status,
                mi.source, mi.source_id,
                CASE mi.source
                    WHEN 'plan' THEN COALESCE(
                        (SELECT pp.identifier || '-PLAN-' || pl.sequence FROM plans pl
                           JOIN projects pp ON pp.id = pl.project_id WHERE pl.id = mi.source_id),
                        mi.source_label)
                    WHEN 'feature' THEN COALESCE(
                        (SELECT fp.identifier || '-FEAT-' || f.sequence FROM features f
                           JOIN projects fp ON fp.id = f.project_id WHERE f.id = mi.source_id),
                        mi.source_label)
                    ELSE ip.identifier || '-' || i.sequence
                END,
                mi.created_at
         FROM milestone_issues mi
         JOIN milestones m ON m.id = mi.milestone_id
         JOIN issues i ON i.id = mi.issue_id
          AND i.deleted_at IS NULL AND i.project_id = m.project_id
         JOIN projects ip ON ip.id = i.project_id
         LEFT JOIN modules mo ON mo.id = i.module_id
         LEFT JOIN milestone_baseline b ON b.milestone_id = m.id AND b.issue_id = i.id
         WHERE mi.milestone_id = ?1
         ORDER BY i.sort_order ASC, i.sequence ASC, mi.created_at, mi.source, mi.source_id",
    )?;
    let mut issues: Vec<MilestoneIssue> = Vec::new();
    let mut index: HashMap<i64, usize> = HashMap::new();
    let mut rows = stmt.query(params![id])?;
    while let Some(row) = rows.next()? {
        let issue_id: i64 = row.get(0)?;
        let source = MilestoneSource {
            kind: row.get(8)?,
            id: row.get(9)?,
            identifier: row.get(10)?,
            added_at: row.get(11)?,
        };
        if let Some(&at) = index.get(&issue_id) {
            let issue = &mut issues[at];
            if source.added_at < issue.added_at {
                issue.added_at = source.added_at.clone();
            }
            issue.sources.push(source);
            continue;
        }
        let baseline_status: Option<String> = row.get(7)?;
        index.insert(issue_id, issues.len());
        issues.push(MilestoneIssue {
            id: issue_id,
            identifier: row.get(1)?,
            title: row.get(2)?,
            status: row.get(3)?,
            priority: row.get(4)?,
            module_id: row.get(5)?,
            module_name: row.get(6)?,
            in_baseline: baseline_status.is_some(),
            baseline_status,
            added_at: source.added_at.clone(),
            sources: vec![source],
            blocked_by: Vec::new(),
        });
    }

    let mut stmt = conn.prepare_cached(
        "SELECT r.target_id, b.id, b.project_id, bp.identifier || '-' || b.sequence,
                b.title, b.status
         FROM issue_relations r
         JOIN issues b ON b.id = r.source_id AND b.deleted_at IS NULL
         JOIN projects bp ON bp.id = b.project_id
         WHERE r.relation_type = 'blocks' AND b.status NOT IN ('done', 'cancelled')
           AND r.target_id IN (SELECT issue_id FROM milestone_issues WHERE milestone_id = ?1)
         ORDER BY bp.identifier, b.sequence",
    )?;
    let mut rows = stmt.query(params![id])?;
    while let Some(row) = rows.next()? {
        let target: i64 = row.get(0)?;
        if let Some(&at) = index.get(&target) {
            issues[at].blocked_by.push(MilestoneBlocker {
                id: row.get(1)?,
                project_id: row.get(2)?,
                identifier: row.get(3)?,
                title: row.get(4)?,
                status: row.get(5)?,
            });
        }
    }
    Ok(issues)
}

/// Milestone headers with figures (no scope lists): active first, then
/// planned, completed and cancelled; within each, by target date (undated
/// last), then number.
pub fn list_milestones(
    conn: &Connection,
    q: &ListMilestonesQuery,
) -> Result<Vec<Milestone>, LificError> {
    list_visible_milestones(conn, q, None)
}

/// [`list_milestones`] limited to the projects in `visible` (`None` means
/// every project), applied before paging so pages stay full.
pub fn list_visible_milestones(
    conn: &Connection,
    q: &ListMilestonesQuery,
    visible: Option<&HashSet<i64>>,
) -> Result<Vec<Milestone>, LificError> {
    let mut conditions: Vec<String> = Vec::new();
    let mut values: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();

    let (visibility, visible_ids) = super::project_visibility_sql("m.project_id", visible);
    if visibility != "1=1" {
        conditions.push(visibility);
        for id in visible_ids {
            values.push(Box::new(id));
        }
    }
    if let Some(project_id) = q.project_id {
        values.push(Box::new(project_id));
        conditions.push(format!("m.project_id = ?{}", values.len()));
    }
    if let Some(ref status) = q.status {
        validate_status(status)?;
        values.push(Box::new(status.clone()));
        conditions.push(format!("m.status = ?{}", values.len()));
    }
    if let Some(issue_id) = q.issue_id {
        values.push(Box::new(issue_id));
        conditions.push(format!(
            "EXISTS (SELECT 1 FROM milestone_issues mi JOIN issues i ON i.id = mi.issue_id
                     WHERE mi.milestone_id = m.id AND mi.issue_id = ?{}
                       AND i.deleted_at IS NULL AND i.project_id = m.project_id)",
            values.len()
        ));
    }
    if let Some(plan_id) = q.plan_id {
        values.push(Box::new(plan_id));
        conditions.push(format!(
            "EXISTS (SELECT 1 FROM milestone_plans mp WHERE mp.milestone_id = m.id AND mp.plan_id = ?{})",
            values.len()
        ));
    }
    if let Some(feature_id) = q.feature_id {
        values.push(Box::new(feature_id));
        conditions.push(format!(
            "EXISTS (SELECT 1 FROM milestone_features mf WHERE mf.milestone_id = m.id AND mf.feature_id = ?{})",
            values.len()
        ));
    }

    let mut sql = format!("SELECT {MILESTONE_COLUMNS} {MILESTONE_FROM}");
    if !conditions.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&conditions.join(" AND "));
    }
    sql.push_str(
        " ORDER BY CASE m.status WHEN 'active' THEN 0 WHEN 'planned' THEN 1
                                 WHEN 'completed' THEN 2 ELSE 3 END,
                   m.target_date IS NULL, m.target_date, m.sequence",
    );
    let (limit, offset) = super::page(q.limit, q.offset);
    values.push(Box::new(limit));
    values.push(Box::new(offset));
    sql.push_str(&format!(
        " LIMIT ?{} OFFSET ?{}",
        values.len() - 1,
        values.len()
    ));

    let refs: Vec<&dyn rusqlite::types::ToSql> = values.iter().map(|v| v.as_ref()).collect();
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map(refs.as_slice(), row_to_milestone)?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|row| with_figures(conn, row))
        .collect()
}

fn validate_title(title: &str) -> Result<String, LificError> {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return Err(LificError::BadRequest(
            "milestone title must not be empty".into(),
        ));
    }
    Ok(trimmed.to_string())
}

fn validate_status(status: &str) -> Result<(), LificError> {
    if MILESTONE_STATUSES.contains(&status) {
        Ok(())
    } else {
        Err(LificError::BadRequest(format!(
            "invalid milestone status '{status}'. Use planned, active, completed or cancelled."
        )))
    }
}

fn validate_date(conn: &Connection, field: &str, value: &str) -> Result<(), LificError> {
    let valid: bool = conn.query_row("SELECT date(?1) IS ?1", params![value], |row| row.get(0))?;
    if valid {
        Ok(())
    } else {
        Err(LificError::BadRequest(format!(
            "{field} must be a date like 2027-03-31, got '{value}'"
        )))
    }
}

fn validate_dates(
    conn: &Connection,
    start: Option<&str>,
    target: Option<&str>,
) -> Result<(), LificError> {
    if let Some(start) = start {
        validate_date(conn, "start_date", start)?;
    }
    if let Some(target) = target {
        validate_date(conn, "target_date", target)?;
    }
    if let (Some(start), Some(target)) = (start, target)
        && start > target
    {
        return Err(LificError::BadRequest(format!(
            "start_date {start} is after target_date {target}"
        )));
    }
    Ok(())
}

struct State {
    project_id: i64,
    identifier: String,
    status: String,
    activated_at: Option<String>,
}

fn state(conn: &Connection, id: i64) -> Result<State, LificError> {
    conn.query_row(
        "SELECT m.project_id, p.identifier || '-MS-' || m.sequence, m.status, m.activated_at
         FROM milestones m JOIN projects p ON p.id = m.project_id WHERE m.id = ?1",
        params![id],
        |row| {
            Ok(State {
                project_id: row.get(0)?,
                identifier: row.get(1)?,
                status: row.get(2)?,
                activated_at: row.get(3)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| LificError::NotFound(format!("milestone {id} not found")))
}

/// Scope changes are allowed while planned or active.
fn open_state(conn: &Connection, id: i64) -> Result<State, LificError> {
    let state = state(conn, id)?;
    if matches!(state.status.as_str(), "planned" | "active") {
        Ok(state)
    } else {
        Err(LificError::Conflict(format!(
            "{} is {}; its scope can no longer change",
            state.identifier, state.status
        )))
    }
}

/// An Issue a milestone may hold: live and in the milestone's project.
fn require_issue_in_project(
    conn: &Connection,
    project_id: i64,
    issue_id: i64,
) -> Result<String, LificError> {
    let found: Option<(i64, String, bool)> = conn
        .query_row(
            "SELECT i.project_id, p.identifier || '-' || i.sequence, i.deleted_at IS NOT NULL
             FROM issues i JOIN projects p ON p.id = i.project_id
             WHERE i.id = ?1",
            params![issue_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    match found {
        Some((_, _, true)) | None => {
            Err(LificError::NotFound(format!("issue {issue_id} not found")))
        }
        Some((owner, identifier, false)) if owner == project_id => Ok(identifier),
        Some((_, identifier, false)) => Err(LificError::BadRequest(format!(
            "{identifier} is in another project; a milestone holds only issues in its own project"
        ))),
    }
}

fn require_plan_in_project(
    conn: &Connection,
    project_id: i64,
    plan_id: i64,
) -> Result<String, LificError> {
    let found: Option<(i64, String)> = conn
        .query_row(
            "SELECT pl.project_id, p.identifier || '-PLAN-' || pl.sequence
             FROM plans pl JOIN projects p ON p.id = pl.project_id
             WHERE pl.id = ?1",
            params![plan_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    match found {
        Some((owner, identifier)) if owner == project_id => Ok(identifier),
        Some((_, identifier)) => Err(LificError::BadRequest(format!(
            "{identifier} is in another project; a milestone links only plans in its own project"
        ))),
        None => Err(LificError::NotFound(format!("plan {plan_id} not found"))),
    }
}

fn require_feature_in_project(
    conn: &Connection,
    project_id: i64,
    feature_id: i64,
) -> Result<String, LificError> {
    let found: Option<(i64, String)> = conn
        .query_row(
            "SELECT f.project_id, p.identifier || '-FEAT-' || f.sequence
             FROM features f JOIN projects p ON p.id = f.project_id
             WHERE f.id = ?1",
            params![feature_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    match found {
        Some((owner, identifier)) if owner == project_id => Ok(identifier),
        Some((_, identifier)) => Err(LificError::BadRequest(format!(
            "{identifier} is in another project; a milestone links only features in its own project"
        ))),
        None => Err(LificError::NotFound(format!(
            "feature {feature_id} not found"
        ))),
    }
}

fn insert_path(
    conn: &Connection,
    milestone_id: i64,
    issue_id: i64,
    source: &str,
    source_id: i64,
    source_label: &str,
) -> Result<bool, LificError> {
    let changed = conn.execute(
        "INSERT OR IGNORE INTO milestone_issues
             (milestone_id, issue_id, source, source_id, source_label)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![milestone_id, issue_id, source, source_id, source_label],
    )?;
    Ok(changed > 0)
}

/// Create a milestone, planned, with any first scope, atomically.
pub fn create_milestone(
    conn: &Connection,
    input: &CreateMilestone,
) -> Result<Milestone, LificError> {
    let title = validate_title(&input.title)?;
    validate_dates(
        conn,
        input.start_date.as_deref(),
        input.target_date.as_deref(),
    )?;
    let id = savepoint(conn, "create_milestone", || {
        super::get_project(conn, input.project_id)?;
        let sequence = super::number_sequences::next(
            conn,
            Some(input.project_id),
            super::number_sequences::Entity::Milestone,
        )?;
        conn.execute(
            "INSERT INTO milestones (project_id, sequence, title, goal, start_date, target_date)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                input.project_id,
                sequence,
                title,
                unescape_text(&input.goal),
                input.start_date,
                input.target_date
            ],
        )?;
        let id = conn.last_insert_rowid();
        for &issue_id in &input.issue_ids {
            add_issue(conn, id, issue_id)?;
        }
        for &plan_id in &input.plan_ids {
            add_plan(conn, id, plan_id, None)?;
        }
        for &feature_id in &input.feature_ids {
            add_feature(conn, id, feature_id, &[])?;
        }
        for check in &input.checks {
            checks::create_check(conn, id, check)?;
        }
        Ok(id)
    })?;
    get_milestone(conn, id)
}

/// Edit the title, goal or dates. Status, baseline and figures change only
/// through activate, complete and cancel.
pub fn update_milestone(
    conn: &Connection,
    id: i64,
    input: &UpdateMilestone,
) -> Result<Milestone, LificError> {
    let (start, target): (Option<String>, Option<String>) = conn
        .query_row(
            "SELECT start_date, target_date FROM milestones WHERE id = ?1",
            params![id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
        .ok_or_else(|| LificError::NotFound(format!("milestone {id} not found")))?;
    let start = input.start_date.clone().unwrap_or(start);
    let target = input.target_date.clone().unwrap_or(target);
    validate_dates(conn, start.as_deref(), target.as_deref())?;

    super::audited_edit(conn, "update_milestone", || {
        if let Some(ref title) = input.title {
            conn.execute(
                "UPDATE milestones SET title = ?1 WHERE id = ?2",
                params![validate_title(title)?, id],
            )?;
        }
        if let Some(ref goal) = input.goal {
            conn.execute(
                "UPDATE milestones SET goal = ?1 WHERE id = ?2",
                params![unescape_text(goal), id],
            )?;
        }
        if input.start_date.is_some() {
            conn.execute(
                "UPDATE milestones SET start_date = ?1 WHERE id = ?2",
                params![start, id],
            )?;
        }
        if input.target_date.is_some() {
            conn.execute(
                "UPDATE milestones SET target_date = ?1 WHERE id = ?2",
                params![target, id],
            )?;
        }
        Ok(())
    })?;
    get_milestone(conn, id)
}

/// Delete a milestone with its links and baseline. The Issues, Plans and
/// Features it named are untouched.
pub fn delete_milestone(conn: &Connection, id: i64) -> Result<(), LificError> {
    let changed = conn.execute("DELETE FROM milestones WHERE id = ?1", params![id])?;
    if changed == 0 {
        return Err(LificError::NotFound(format!("milestone {id} not found")));
    }
    Ok(())
}

/// Pick an Issue directly. Returns false when it was already picked
/// directly.
pub fn add_issue(conn: &Connection, milestone_id: i64, issue_id: i64) -> Result<bool, LificError> {
    let state = open_state(conn, milestone_id)?;
    let identifier = require_issue_in_project(conn, state.project_id, issue_id)?;
    insert_path(
        conn,
        milestone_id,
        issue_id,
        "direct",
        issue_id,
        &identifier,
    )
}

/// Take an Issue out of scope by every path. NotFound when it was not in
/// scope.
pub fn remove_issue(conn: &Connection, milestone_id: i64, issue_id: i64) -> Result<(), LificError> {
    open_state(conn, milestone_id)?;
    let changed = conn.execute(
        "DELETE FROM milestone_issues WHERE milestone_id = ?1 AND issue_id = ?2",
        params![milestone_id, issue_id],
    )?;
    if changed == 0 {
        return Err(LificError::NotFound(format!(
            "issue {issue_id} is not in milestone {milestone_id}"
        )));
    }
    Ok(())
}

/// The Issues a Plan's steps point at, once each, in plan order.
pub fn plan_preview(
    conn: &Connection,
    milestone_id: i64,
    plan_id: i64,
) -> Result<MilestonePlanPreview, LificError> {
    let state = state(conn, milestone_id)?;
    let identifier = require_plan_in_project(conn, state.project_id, plan_id)?;
    let (title, status): (String, String) = conn.query_row(
        "SELECT title, status FROM plans WHERE id = ?1",
        params![plan_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let linked: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM milestone_plans WHERE milestone_id = ?1 AND plan_id = ?2)",
        params![milestone_id, plan_id],
        |row| row.get(0),
    )?;

    struct Step {
        id: i64,
        parent: Option<i64>,
        position: i64,
        title: String,
        issue_id: Option<i64>,
    }
    let mut stmt = conn.prepare_cached(
        "SELECT id, parent_step_id, position, title, issue_id
         FROM plan_steps WHERE plan_id = ?1 ORDER BY position, id",
    )?;
    let steps = stmt
        .query_map(params![plan_id], |row| {
            Ok(Step {
                id: row.get(0)?,
                parent: row.get(1)?,
                position: row.get(2)?,
                title: row.get(3)?,
                issue_id: row.get(4)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut children: HashMap<Option<i64>, Vec<&Step>> = HashMap::new();
    for step in &steps {
        children.entry(step.parent).or_default().push(step);
    }
    for list in children.values_mut() {
        list.sort_by_key(|step| (step.position, step.id));
    }
    let mut ordered: Vec<&Step> = Vec::new();
    let mut stack: Vec<&Step> = children
        .get(&None)
        .map(|roots| roots.iter().rev().copied().collect())
        .unwrap_or_default();
    while let Some(step) = stack.pop() {
        ordered.push(step);
        if let Some(kids) = children.get(&Some(step.id)) {
            stack.extend(kids.iter().rev().copied());
        }
    }

    let in_scope: HashSet<i64> = {
        let mut stmt = conn.prepare_cached(LIVE_SCOPE)?;
        stmt.query_map(params![milestone_id], |row| row.get(0))?
            .collect::<Result<_, _>>()?
    };
    let chosen: HashSet<i64> = {
        let mut stmt = conn.prepare_cached(
            "SELECT issue_id FROM milestone_issues
             WHERE milestone_id = ?1 AND source = 'plan' AND source_id = ?2",
        )?;
        stmt.query_map(params![milestone_id, plan_id], |row| row.get(0))?
            .collect::<Result<_, _>>()?
    };

    let mut seen = HashSet::new();
    let mut issues = Vec::new();
    let mut issue_stmt = conn.prepare_cached(
        "SELECT p.identifier || '-' || i.sequence, i.title, i.status, i.project_id,
                i.deleted_at IS NOT NULL
         FROM issues i JOIN projects p ON p.id = i.project_id WHERE i.id = ?1",
    )?;
    for step in ordered {
        let Some(issue_id) = step.issue_id else {
            continue;
        };
        if !seen.insert(issue_id) {
            continue;
        }
        let Some((ident, issue_title, issue_status, project_id, trashed)) = issue_stmt
            .query_row(params![issue_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, bool>(4)?,
                ))
            })
            .optional()?
        else {
            continue;
        };
        let reason = if project_id != state.project_id {
            Some("in another project".to_string())
        } else if trashed {
            Some("in the trash".to_string())
        } else {
            None
        };
        issues.push(MilestonePlanCandidate {
            id: issue_id,
            identifier: ident,
            title: issue_title,
            status: issue_status,
            step_id: step.id,
            step_title: step.title.clone(),
            eligible: reason.is_none(),
            reason,
            in_scope: in_scope.contains(&issue_id),
            chosen: chosen.contains(&issue_id),
        });
    }

    Ok(MilestonePlanPreview {
        plan_id,
        identifier,
        title,
        status,
        linked,
        issues,
    })
}

/// Link a Plan and choose work from its steps. With `issue_ids` absent,
/// every eligible Issue the steps point at now is chosen, but only on the
/// first link: repeating the call never takes in steps added since. Named
/// Issues must come from the Plan's steps. Steps without an Issue are not
/// scope. Returns false when nothing changed.
pub fn add_plan(
    conn: &Connection,
    milestone_id: i64,
    plan_id: i64,
    issue_ids: Option<&[i64]>,
) -> Result<bool, LificError> {
    open_state(conn, milestone_id)?;
    let preview = plan_preview(conn, milestone_id, plan_id)?;
    let chosen: Vec<i64> = match issue_ids {
        None if preview.linked => return Ok(false),
        None => preview
            .issues
            .iter()
            .filter(|candidate| candidate.eligible)
            .map(|candidate| candidate.id)
            .collect(),
        Some(ids) => {
            for &id in ids {
                match preview.issues.iter().find(|candidate| candidate.id == id) {
                    Some(candidate) if candidate.eligible => {}
                    Some(candidate) => {
                        return Err(LificError::BadRequest(format!(
                            "{} is {}; it cannot be chosen from {}",
                            candidate.identifier,
                            candidate.reason.as_deref().unwrap_or("not eligible"),
                            preview.identifier
                        )));
                    }
                    None => {
                        return Err(LificError::BadRequest(format!(
                            "issue {id} is not in a step of {}",
                            preview.identifier
                        )));
                    }
                }
            }
            ids.to_vec()
        }
    };
    savepoint(conn, "add_milestone_plan", || {
        let mut changed = conn.execute(
            "INSERT OR IGNORE INTO milestone_plans (milestone_id, plan_id) VALUES (?1, ?2)",
            params![milestone_id, plan_id],
        )? > 0;
        for issue_id in chosen {
            changed |= insert_path(
                conn,
                milestone_id,
                issue_id,
                "plan",
                plan_id,
                &preview.identifier,
            )?;
        }
        Ok(changed)
    })
}

/// Unlink a Plan and drop the Issues chosen from it, unless another path
/// still holds them. Also clears paths left by a Plan that was deleted.
pub fn remove_plan(conn: &Connection, milestone_id: i64, plan_id: i64) -> Result<(), LificError> {
    open_state(conn, milestone_id)?;
    savepoint(conn, "remove_milestone_plan", || {
        let paths = conn.execute(
            "DELETE FROM milestone_issues
             WHERE milestone_id = ?1 AND source = 'plan' AND source_id = ?2",
            params![milestone_id, plan_id],
        )?;
        let links = conn.execute(
            "DELETE FROM milestone_plans WHERE milestone_id = ?1 AND plan_id = ?2",
            params![milestone_id, plan_id],
        )?;
        if paths + links == 0 {
            return Err(LificError::NotFound(format!(
                "plan {plan_id} is not linked to milestone {milestone_id}"
            )));
        }
        Ok(())
    })
}

/// Link a Feature and choose any of its directly linked Issues. A Feature
/// link alone adds no work. Returns false when nothing changed.
pub fn add_feature(
    conn: &Connection,
    milestone_id: i64,
    feature_id: i64,
    issue_ids: &[i64],
) -> Result<bool, LificError> {
    let state = open_state(conn, milestone_id)?;
    let identifier = require_feature_in_project(conn, state.project_id, feature_id)?;
    for &issue_id in issue_ids {
        let issue = require_issue_in_project(conn, state.project_id, issue_id)?;
        let linked: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM feature_issues WHERE feature_id = ?1 AND issue_id = ?2)",
            params![feature_id, issue_id],
            |row| row.get(0),
        )?;
        if !linked {
            return Err(LificError::BadRequest(format!(
                "{issue} is not linked to {identifier}"
            )));
        }
    }
    savepoint(conn, "add_milestone_feature", || {
        let mut changed = conn.execute(
            "INSERT OR IGNORE INTO milestone_features (milestone_id, feature_id) VALUES (?1, ?2)",
            params![milestone_id, feature_id],
        )? > 0;
        for &issue_id in issue_ids {
            changed |= insert_path(
                conn,
                milestone_id,
                issue_id,
                "feature",
                feature_id,
                &identifier,
            )?;
        }
        Ok(changed)
    })
}

/// Unlink a Feature and drop the Issues chosen from it, unless another path
/// still holds them.
pub fn remove_feature(
    conn: &Connection,
    milestone_id: i64,
    feature_id: i64,
) -> Result<(), LificError> {
    open_state(conn, milestone_id)?;
    savepoint(conn, "remove_milestone_feature", || {
        let paths = conn.execute(
            "DELETE FROM milestone_issues
             WHERE milestone_id = ?1 AND source = 'feature' AND source_id = ?2",
            params![milestone_id, feature_id],
        )?;
        let links = conn.execute(
            "DELETE FROM milestone_features WHERE milestone_id = ?1 AND feature_id = ?2",
            params![milestone_id, feature_id],
        )?;
        if paths + links == 0 {
            return Err(LificError::NotFound(format!(
                "feature {feature_id} is not linked to milestone {milestone_id}"
            )));
        }
        Ok(())
    })
}

/// Activate a planned milestone: copy its scope to the baseline and stamp
/// the time, in one step. A second activation, including a retry, is a
/// Conflict and leaves the first baseline as it was.
pub fn activate(conn: &Connection, id: i64, actor: Option<i64>) -> Result<(), LificError> {
    savepoint(conn, "activate_milestone", || {
        let state = state(conn, id)?;
        if state.status != "planned" {
            let since = state
                .activated_at
                .map(|at| format!(" (baseline taken {at})"))
                .unwrap_or_default();
            return Err(LificError::Conflict(format!(
                "{} is {}{since}; only a planned milestone can be activated",
                state.identifier, state.status
            )));
        }
        conn.execute(
            &format!(
                "INSERT INTO milestone_baseline (milestone_id, issue_id, identifier, title, status)
                 SELECT ?1, i.id, p.identifier || '-' || i.sequence, i.title, i.status
                 FROM issues i JOIN projects p ON p.id = i.project_id
                 WHERE i.id IN (SELECT id FROM ({LIVE_SCOPE}))"
            ),
            params![id],
        )?;
        conn.execute(
            "UPDATE milestones SET status = 'active', activated_at = datetime('now'),
                    activated_by = ?2
             WHERE id = ?1 AND status = 'planned'",
            params![id, actor],
        )?;
        Ok(())
    })
}

/// Close a milestone as `completed` or `cancelled`, preserving its figures.
fn close(conn: &Connection, id: i64, status: &str, actor: Option<i64>) -> Result<(), LificError> {
    let state = state(conn, id)?;
    let figures = live_figures(conn, id, state.activated_at.is_some())?;
    let json = serde_json::to_string(&figures)
        .map_err(|error| LificError::Internal(format!("serializing figures: {error}")))?;
    conn.execute(
        "UPDATE milestones SET status = ?2, closed_at = datetime('now'), closed_by = ?3,
                final_figures = ?4
         WHERE id = ?1",
        params![id, status, actor, json],
    )?;
    Ok(())
}

/// Complete an active milestone. Only an explicit call does this: finishing
/// the last Issue or passing the last check never does. Every required
/// check must have passed. Open work stays recorded as open in the preserved
/// figures.
pub fn complete(conn: &Connection, id: i64, actor: Option<i64>) -> Result<(), LificError> {
    savepoint(conn, "complete_milestone", || {
        let state = state(conn, id)?;
        if state.status != "active" {
            return Err(LificError::Conflict(format!(
                "{} is {}; only an active milestone can be completed",
                state.identifier, state.status
            )));
        }
        let blocking = checks::blocking(conn, id)?;
        if !blocking.is_empty() {
            return Err(LificError::Conflict(format!(
                "{} stays open until every required check passes: {}",
                state.identifier,
                blocking.join(", ")
            )));
        }
        close(conn, id, "completed", actor)
    })
}

/// Cancel a planned or active milestone, preserving its figures.
pub fn cancel(conn: &Connection, id: i64, actor: Option<i64>) -> Result<(), LificError> {
    savepoint(conn, "cancel_milestone", || {
        let state = state(conn, id)?;
        if !matches!(state.status.as_str(), "planned" | "active") {
            return Err(LificError::Conflict(format!(
                "{} is already {}",
                state.identifier, state.status
            )));
        }
        close(conn, id, "cancelled", actor)
    })
}

/// Drop an Issue that is leaving its project from every milestone, and
/// return those milestones. Called by the issue move, since a milestone
/// holds only Issues of its own project.
pub(crate) fn drop_issue_paths(
    conn: &Connection,
    issue_id: i64,
) -> Result<Vec<String>, LificError> {
    let mut stmt = conn.prepare_cached(
        "SELECT DISTINCT p.identifier || '-MS-' || m.sequence, m.sequence
         FROM milestone_issues mi
         JOIN milestones m ON m.id = mi.milestone_id
         JOIN projects p ON p.id = m.project_id
         WHERE mi.issue_id = ?1
         ORDER BY m.sequence",
    )?;
    let identifiers = stmt
        .query_map(params![issue_id], |row| row.get(0))?
        .collect::<Result<Vec<String>, _>>()?;
    conn.execute(
        "DELETE FROM milestone_issues WHERE issue_id = ?1",
        params![issue_id],
    )?;
    Ok(identifiers)
}

#[cfg(test)]
mod tests;
