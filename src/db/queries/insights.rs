//! LIF-240: per-project analytics ("Insights" tab). Read-only aggregation
//! over `issues` + `audit_log` — no new tables, no writes.
//!
//! ── Week bucketing ──────────────────────────────────────────────────
//! Every trend line buckets by ISO week start (Monday). SQL and Rust must
//! agree on where a week begins, so both sides use the same definition:
//! `date(ts, 'weekday 0', '-6 days')` in SQL, mirrored in Rust by
//! `NaiveDate::weekday().num_days_from_monday()`. Whatever day `ts` falls
//! on, that expression walks forward to the next Sunday (or stays put if
//! `ts` already *is* a Sunday) and then steps back 6 days — landing on the
//! Monday that starts `ts`'s week, both for weekday and Sunday inputs.
//! `week_starts()` produces the same set of Mondays independently so
//! per-week buckets from the SQL query line up with the dense Vec the
//! frontend renders (including weeks with zero activity).
//!
//! ── Closure-counting semantics ──────────────────────────────────────
//! `closed_per_week` counts issue closures once per issue: for each issue,
//! find its most recent `field = 'status'` audit row, and count it toward
//! `closed_per_week` only if that latest transition landed on `done` or
//! `cancelled`. This means:
//!   - An issue closed once: counted once, on its close date.
//!   - An issue closed, reopened, and closed again: counted once, on the
//!     *second* close date (the first close is superseded — the latest
//!     transition is what determines "is it currently closed").
//!   - An issue closed and then reopened (currently open): not counted at
//!     all, in any week — it isn't currently closed.
//!
//! This avoids the double-counting the reopen case would otherwise cause,
//! at the cost of not being a literal "count of close events" — it's a
//! "count of issues whose current state became closed in week W" metric.
//! No join back to `issues.status` is needed: the latest `field='status'`
//! audit row's `new_value` already reflects the issue's current status
//! (or the status it had at deletion, for since-deleted issues — audit
//! rows have no FK and outlive their entity by design, so those still
//! surface here).

use std::collections::HashMap;

use chrono::{Datelike, Duration, NaiveDate, Utc};
use rusqlite::{Connection, params};

use crate::db::models::*;
use crate::error::LificError;

mod details;

#[derive(Debug, serde::Serialize)]
pub struct InsightsReport {
    #[serde(flatten)]
    pub summary: InsightsPayload,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<details::ReportDetails>,
}

pub const DEFAULT_WEEKS: i64 = 12;
pub const MAX_WEEKS: i64 = 52;

/// Clamp a client-requested week count to `1..=MAX_WEEKS`, defaulting to
/// `DEFAULT_WEEKS` when absent.
pub fn clamp_weeks(weeks: Option<i64>) -> i64 {
    weeks.unwrap_or(DEFAULT_WEEKS).clamp(1, MAX_WEEKS)
}

/// The Monday-aligned week-start dates covering the requested window,
/// oldest first, ending with the week containing "today" (UTC). Always
/// `count` entries long.
fn week_starts(count: i64, today: NaiveDate) -> Vec<NaiveDate> {
    let this_monday = today - Duration::days(today.weekday().num_days_from_monday() as i64);
    (0..count)
        .rev()
        .map(|k| this_monday - Duration::days(7 * k))
        .collect()
}

/// Run a `(week_bucket TEXT, count INTEGER)` query and fold its rows into a
/// dense `Vec<WeekPoint>` spanning every date in `starts`, defaulting
/// missing weeks to 0. `sql` must select exactly two columns and accept
/// `project_id` as `?1` and the `since` lower-bound (inclusive, `?2`) as a
/// string comparable against the raw `TEXT` timestamp column (works because
/// `datetime('now')`-formatted timestamps sort lexicographically and a bare
/// `YYYY-MM-DD` is a valid prefix-comparable lower bound).
fn bucket_weekly(
    conn: &Connection,
    sql: &str,
    project_id: i64,
    since: &str,
    starts: &[NaiveDate],
) -> Result<Vec<WeekPoint>, LificError> {
    let mut stmt = conn.prepare_cached(sql)?;
    let rows = stmt.query_map(params![project_id, since], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    })?;
    let mut counts: HashMap<String, i64> = HashMap::new();
    for row in rows {
        let (week, n) = row?;
        counts.insert(week, n);
    }
    Ok(starts
        .iter()
        .map(|d| {
            let key = d.format("%Y-%m-%d").to_string();
            let count = counts.get(&key).copied().unwrap_or(0);
            WeekPoint {
                week_start: key,
                count,
            }
        })
        .collect())
}

fn created_per_week(
    conn: &Connection,
    project_id: i64,
    since: &str,
    starts: &[NaiveDate],
) -> Result<Vec<WeekPoint>, LificError> {
    bucket_weekly(
        conn,
        "SELECT date(created_at, 'weekday 0', '-6 days') AS wk, COUNT(*)
         FROM issues
         WHERE project_id = ?1 AND created_at >= ?2 AND deleted_at IS NULL
         GROUP BY wk",
        project_id,
        since,
        starts,
    )
}

// Keep Overview and the detailed report on the same definition of a
// close, including issues since removed.
const LATEST_CLOSE: &str = "FROM audit_log a
    WHERE a.project_id = ?1 AND a.entity_type = 'issue' AND a.field = 'status'
      AND a.ts >= ?2 AND a.new_value IN ('done', 'cancelled')
      AND a.id = (SELECT MAX(a2.id) FROM audit_log a2
                  WHERE a2.entity_type = 'issue' AND a2.entity_id = a.entity_id
                    AND a2.field = 'status')";

fn closed_per_week(
    conn: &Connection,
    project_id: i64,
    since: &str,
    starts: &[NaiveDate],
) -> Result<Vec<WeekPoint>, LificError> {
    bucket_weekly(
        conn,
        &format!(
            "SELECT date(a.ts, 'weekday 0', '-6 days') AS wk, COUNT(*) {LATEST_CLOSE} GROUP BY wk"
        ),
        project_id,
        since,
        starts,
    )
}

fn priority_counts(conn: &Connection, project_id: i64) -> Result<PriorityCounts, LificError> {
    let mut counts = PriorityCounts::default();
    let mut stmt = conn.prepare_cached(
        "SELECT priority, COUNT(*) FROM issues
         WHERE project_id = ?1 AND deleted_at IS NULL GROUP BY priority",
    )?;
    let rows = stmt.query_map(params![project_id], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    })?;
    for row in rows {
        let (priority, n) = row?;
        // Parsed rather than read as `Priority` directly, so a hand-edited DB
        // row still counts toward the total instead of failing the whole query
        // (mirrors count_issues_by_status).
        match priority.parse() {
            Ok(Priority::Urgent) => counts.urgent = n,
            Ok(Priority::High) => counts.high = n,
            Ok(Priority::Medium) => counts.medium = n,
            Ok(Priority::Low) => counts.low = n,
            Ok(Priority::None) => counts.none = n,
            Err(_) => {}
        }
        counts.total += n;
    }
    Ok(counts)
}

fn module_counts(conn: &Connection, project_id: i64) -> Result<Vec<ModuleCount>, LificError> {
    let mut stmt = conn.prepare_cached(
        "SELECT i.module_id, COALESCE(m.name, 'No module'), COUNT(*)
         FROM issues i LEFT JOIN modules m ON m.id = i.module_id
         WHERE i.project_id = ?1 AND i.deleted_at IS NULL
         GROUP BY i.module_id
         ORDER BY COUNT(*) DESC, name ASC",
    )?;
    let rows = stmt.query_map(params![project_id], |row| {
        Ok(ModuleCount {
            module_id: row.get(0)?,
            name: row.get(1)?,
            count: row.get(2)?,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

const TOP_ACTORS_LIMIT: i64 = 10;

/// Actor rollup scoped to `since..` (unlike `activity::actor_stats`, which
/// is all-time).
fn top_actors(
    conn: &Connection,
    project_id: i64,
    since: &str,
) -> Result<Vec<ActorStat>, LificError> {
    super::activity::rank_actors(conn, project_id, since, "", Some(TOP_ACTORS_LIMIT))
}

/// Compute the full Insights payload for a project. `weeks` should already
/// be clamped via `clamp_weeks` — this function trusts its caller.
pub fn get_insights(
    conn: &Connection,
    project_id: i64,
    weeks: i64,
    detailed: bool,
) -> Result<InsightsReport, LificError> {
    let today = Utc::now().date_naive();
    let starts = week_starts(weeks, today);
    let since = starts[0].format("%Y-%m-%d").to_string();
    let details = detailed
        .then(|| details::read(conn, project_id, &starts, today))
        .transpose()?;
    let closed_per_week = match &details {
        Some(report) => report
            .weeks
            .iter()
            .map(|week| WeekPoint {
                week_start: week.week_start.clone(),
                count: week.done + week.cancelled,
            })
            .collect(),
        None => closed_per_week(conn, project_id, &since, &starts)?,
    };
    let summary = InsightsPayload {
        weeks,
        created_per_week: created_per_week(conn, project_id, &since, &starts)?,
        closed_per_week,
        status_counts: super::count_issues_by_status(conn, project_id)?,
        priority_counts: priority_counts(conn, project_id)?,
        module_counts: module_counts(conn, project_id)?,
        top_actors: top_actors(conn, project_id, &since)?,
    };
    Ok(InsightsReport { summary, details })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::queries;

    fn seeded() -> (crate::db::DbPool, i64) {
        let pool = crate::db::open_memory().expect("test db");
        let project = {
            let conn = pool.write().unwrap();
            queries::create_project(
                &conn,
                &CreateProject {
                    name: "Insights Test".into(),
                    identifier: "INS".into(),
                    ..Default::default()
                },
            )
            .unwrap()
        };
        (pool, project.id)
    }

    fn quick_issue(conn: &Connection, pid: i64, title: &str, priority: Priority) -> Issue {
        queries::create_issue(
            conn,
            &CreateIssue {
                project_id: pid,
                title: title.into(),
                priority,
                ..Default::default()
            },
        )
        .unwrap()
    }

    fn set_status(conn: &Connection, id: i64, status: Status) {
        queries::update_issue(
            conn,
            id,
            &UpdateIssue {
                status: Some(status),
                ..Default::default()
            },
        )
        .unwrap();
    }

    #[test]
    fn history_uses_first_active_and_final_done_even_when_work_started_before_the_window() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        let done = quick_issue(&conn, pid, "Reclosed", Priority::Medium);
        let reopened = quick_issue(&conn, pid, "Reopened", Priority::None);
        let cancelled = quick_issue(&conn, pid, "Dropped", Priority::High);
        for issue in [&done, &reopened, &cancelled] {
            set_status(&conn, issue.id, Status::Active);
            set_status(&conn, issue.id, Status::Done);
            set_status(&conn, issue.id, Status::Active);
        }
        set_status(&conn, done.id, Status::Done);
        set_status(&conn, cancelled.id, Status::Cancelled);
        conn.execute(
            "UPDATE audit_log SET ts = datetime(
                (SELECT MAX(ts) FROM audit_log WHERE entity_type='issue'
                    AND entity_id=?1 AND field='status'), '-10 days'
             ) WHERE id = (SELECT MIN(id) FROM audit_log WHERE entity_type='issue'
                    AND entity_id=?1 AND field='status' AND new_value='active')",
            [done.id],
        )
        .unwrap();
        let report = get_insights(&conn, pid, 1, true).unwrap();
        let data = report.details.unwrap();
        assert_eq!(report.summary.closed_per_week[0].count, 2);
        assert_eq!(data.weeks[0].done, 1);
        assert_eq!(data.weeks[0].cancelled, 1);
        assert_eq!(data.outcomes.len(), 2);
        let elapsed = |id| {
            data.outcomes
                .iter()
                .find(|o| o.issue_id == id)
                .unwrap()
                .elapsed_seconds
        };
        assert_eq!(elapsed(done.id), Some(864_000));
        assert_eq!(elapsed(cancelled.id), None);
        assert!(data.work.contains_key(&reopened.id));
        assert!(!data.work.contains_key(&done.id));
    }

    #[test]
    fn deleted_and_moved_issues_cannot_be_opened_from_historical_totals() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        let other = queries::create_project(
            &conn,
            &CreateProject {
                name: "Private".into(),
                identifier: "OTHR".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let deleted = quick_issue(&conn, pid, "Trashed", Priority::None);
        let moved = quick_issue(&conn, pid, "Moved", Priority::None);
        set_status(&conn, deleted.id, Status::Done);
        set_status(&conn, moved.id, Status::Cancelled);
        queries::delete_issue(&conn, deleted.id).unwrap();
        queries::issue_move::move_issue(&conn, moved.id, other.id, &Default::default()).unwrap();
        let private = quick_issue(&conn, other.id, "Not visible", Priority::High);
        set_status(&conn, private.id, Status::Done);
        let report = get_insights(&conn, pid, 1, true).unwrap();
        let compact = get_insights(&conn, pid, 1, false).unwrap();
        let data = report.details.unwrap();
        assert!(data.issues.is_empty());
        assert!(data.outcomes.is_empty());
        assert!(data.relations.is_empty());
        assert_eq!(data.weeks[0].done, 1);
        assert_eq!(
            report.summary.closed_per_week[0].count,
            compact.summary.closed_per_week[0].count
        );
    }

    #[test]
    fn project_changes_use_the_same_mondays_as_issue_flow() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        conn.execute("DELETE FROM audit_log", []).unwrap();
        for (at, kind) in [
            ("2026-04-05 23:59:59", "page"),
            ("2026-04-06 00:00:00", "page"),
            ("2026-04-06 12:00:00", "plan_step"),
            ("2026-04-12 23:59:59", "page"),
            ("2026-04-13 00:00:00", "comment"),
        ] {
            conn.execute(
                "INSERT INTO audit_log(ts,transport,entity_type,entity_id,project_id,action)
                 VALUES (?1,'web',?2,1,?3,'update')",
                params![at, kind, pid],
            )
            .unwrap();
        }
        let today = NaiveDate::from_ymd_opt(2026, 4, 14).unwrap();
        let data = details::read(&conn, pid, &week_starts(2, today), today).unwrap();
        assert_eq!(data.weeks[0].page_changes, 2);
        assert_eq!(data.weeks[0].planning_changes, 1);
        assert_eq!(data.weeks[1].page_changes, 0);
        assert_eq!(data.weeks[1].comment_changes, 1);
    }

    // ── clamp_weeks ───────────────────────────────────────────

    #[test]
    fn clamp_weeks_defaults_and_bounds() {
        assert_eq!(clamp_weeks(None), DEFAULT_WEEKS);
        assert_eq!(clamp_weeks(Some(0)), 1);
        assert_eq!(clamp_weeks(Some(1)), 1);
        assert_eq!(clamp_weeks(Some(4)), 4);
        assert_eq!(clamp_weeks(Some(999)), MAX_WEEKS);
        assert_eq!(clamp_weeks(Some(-5)), 1);
    }

    // ── week_starts ───────────────────────────────────────────

    #[test]
    fn week_starts_are_dense_ascending_mondays() {
        let starts = week_starts(6, Utc::now().date_naive());
        assert_eq!(starts.len(), 6);
        for w in &starts {
            assert_eq!(w.weekday(), chrono::Weekday::Mon, "{w} must be a Monday");
        }
        for pair in starts.windows(2) {
            assert_eq!(
                (pair[1] - pair[0]).num_days(),
                7,
                "buckets must be exactly one week apart"
            );
        }
        // The last bucket must contain "today".
        let today = Utc::now().date_naive();
        let last = *starts.last().unwrap();
        assert!(today >= last && (today - last).num_days() < 7);
    }

    // ── created_per_week ──────────────────────────────────────

    #[test]
    fn created_per_week_buckets_by_iso_week_and_fills_gaps() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        quick_issue(&conn, pid, "A", Priority::None);
        quick_issue(&conn, pid, "B", Priority::None);
        drop(conn);

        let conn = pool.read().unwrap();
        let payload = get_insights(&conn, pid, 4, false).unwrap().summary;
        assert_eq!(payload.weeks, 4);
        assert_eq!(
            payload.created_per_week.len(),
            4,
            "dense — one point per week"
        );
        // Every bucket is Monday-aligned.
        for pt in &payload.created_per_week {
            let d = NaiveDate::parse_from_str(&pt.week_start, "%Y-%m-%d").unwrap();
            assert_eq!(d.weekday(), chrono::Weekday::Mon);
        }
        // Both issues were created "now", so the current week's bucket
        // holds both and every other bucket is 0.
        let total: i64 = payload.created_per_week.iter().map(|p| p.count).sum();
        assert_eq!(total, 2);
        assert_eq!(payload.created_per_week.last().unwrap().count, 2);
        assert!(payload.created_per_week[..3].iter().all(|p| p.count == 0));
    }

    // ── closed_per_week semantics ─────────────────────────────

    #[test]
    fn closed_per_week_counts_a_simple_close_once() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        let issue = quick_issue(&conn, pid, "Close me", Priority::None);
        queries::update_issue(
            &conn,
            issue.id,
            &UpdateIssue {
                status: Some(Status::Done),
                ..Default::default()
            },
        )
        .unwrap();
        drop(conn);

        let conn = pool.read().unwrap();
        let payload = get_insights(&conn, pid, 4, false).unwrap().summary;
        let total: i64 = payload.closed_per_week.iter().map(|p| p.count).sum();
        assert_eq!(total, 1, "one close event must be counted exactly once");
    }

    #[test]
    fn closed_per_week_excludes_reopened_issues() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        let issue = quick_issue(&conn, pid, "Reopened", Priority::None);
        queries::update_issue(
            &conn,
            issue.id,
            &UpdateIssue {
                status: Some(Status::Done),
                ..Default::default()
            },
        )
        .unwrap();
        // Reopen: latest status transition is no longer terminal.
        queries::update_issue(
            &conn,
            issue.id,
            &UpdateIssue {
                status: Some(Status::Todo),
                ..Default::default()
            },
        )
        .unwrap();
        drop(conn);

        let conn = pool.read().unwrap();
        let payload = get_insights(&conn, pid, 4, false).unwrap().summary;
        let total: i64 = payload.closed_per_week.iter().map(|p| p.count).sum();
        assert_eq!(
            total, 0,
            "currently-open issue must not appear in closed_per_week"
        );
    }

    #[test]
    fn closed_per_week_counts_reclosed_issue_once_not_twice() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        let issue = quick_issue(&conn, pid, "Closed twice", Priority::None);
        queries::update_issue(
            &conn,
            issue.id,
            &UpdateIssue {
                status: Some(Status::Done),
                ..Default::default()
            },
        )
        .unwrap();
        queries::update_issue(
            &conn,
            issue.id,
            &UpdateIssue {
                status: Some(Status::Todo),
                ..Default::default()
            },
        )
        .unwrap();
        queries::update_issue(
            &conn,
            issue.id,
            &UpdateIssue {
                status: Some(Status::Cancelled),
                ..Default::default()
            },
        )
        .unwrap();
        drop(conn);

        let conn = pool.read().unwrap();
        let payload = get_insights(&conn, pid, 4, false).unwrap().summary;
        let total: i64 = payload.closed_per_week.iter().map(|p| p.count).sum();
        assert_eq!(
            total, 1,
            "the superseded first close must not be double-counted alongside the second"
        );
    }

    // ── status / priority / module counts ──────────────────────

    #[test]
    fn status_and_priority_counts_match_seeded_issues() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        quick_issue(&conn, pid, "A", Priority::Urgent);
        quick_issue(&conn, pid, "B", Priority::High);
        let c = quick_issue(&conn, pid, "C", Priority::None);
        queries::update_issue(
            &conn,
            c.id,
            &UpdateIssue {
                status: Some(Status::Done),
                ..Default::default()
            },
        )
        .unwrap();
        drop(conn);

        let conn = pool.read().unwrap();
        let payload = get_insights(&conn, pid, 4, false).unwrap().summary;
        assert_eq!(payload.status_counts.total, 3);
        assert_eq!(payload.status_counts.backlog, 2);
        assert_eq!(payload.status_counts.done, 1);
        assert_eq!(payload.priority_counts.total, 3);
        assert_eq!(payload.priority_counts.urgent, 1);
        assert_eq!(payload.priority_counts.high, 1);
        assert_eq!(payload.priority_counts.none, 1);
    }

    #[test]
    fn module_counts_include_a_no_module_bucket() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        let module = queries::create_module(
            &conn,
            &CreateModule {
                project_id: pid,
                name: "Backend".into(),
                description: String::new(),
                status: "active".into(),
                emoji: None,
            },
        )
        .unwrap();
        let a = quick_issue(&conn, pid, "A", Priority::None);
        queries::update_issue(
            &conn,
            a.id,
            &UpdateIssue {
                module_id: Some(Some(module.id)),
                ..Default::default()
            },
        )
        .unwrap();
        quick_issue(&conn, pid, "B", Priority::None);
        drop(conn);

        let conn = pool.read().unwrap();
        let payload = get_insights(&conn, pid, 4, false).unwrap().summary;
        assert_eq!(payload.module_counts.len(), 2);
        let backend = payload
            .module_counts
            .iter()
            .find(|m| m.module_id == Some(module.id))
            .unwrap();
        assert_eq!(backend.name, "Backend");
        assert_eq!(backend.count, 1);
        let unassigned = payload
            .module_counts
            .iter()
            .find(|m| m.module_id.is_none())
            .unwrap();
        assert_eq!(unassigned.name, "No module");
        assert_eq!(unassigned.count, 1);
    }

    // ── top_actors ──────────────────────────────────────────────

    #[test]
    fn top_actors_ranks_by_action_count_within_window() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        let alice = {
            conn.execute(
                "INSERT INTO users (username, email, password_hash, display_name, is_admin, is_bot)
                 VALUES ('alice', 'alice@test.local', 'x', 'Alice', 0, 0)",
                [],
            )
            .unwrap();
            conn.last_insert_rowid()
        };
        crate::actor::stamp(
            &conn,
            &crate::actor::ActorCtx {
                user_id: Some(alice),
                transport: crate::actor::Transport::Web,
            },
        );
        quick_issue(&conn, pid, "A1", Priority::None);
        quick_issue(&conn, pid, "A2", Priority::None);
        drop(conn);

        let conn = pool.read().unwrap();
        let payload = get_insights(&conn, pid, 4, false).unwrap().summary;
        assert!(!payload.top_actors.is_empty());
        assert_eq!(payload.top_actors[0].username.as_deref(), Some("alice"));
        assert_eq!(payload.top_actors[0].actions, 2);
    }

    #[test]
    fn top_actors_name_the_transport_used_most_and_break_ties_in_order() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        conn.execute("DELETE FROM audit_log", []).unwrap();
        for (id, name) in [(501, "ann"), (502, "bob")] {
            conn.execute(
                "INSERT INTO users (id, username, email, password_hash, display_name, is_admin, is_bot)
                 VALUES (?1, ?2, ?2 || '@test.local', 'x', ?2, 0, 0)",
                params![id, name],
            )
            .unwrap();
        }
        for (actor, transport, ts, times) in [
            (None, "system", "2026-04-07 10:00:00", 3),
            (Some(501), "web", "2026-04-08 10:00:00", 2),
            (Some(501), "mcp", "2026-04-07 10:00:00", 2),
            // Most of bob's work came over the CLI, but before the window.
            (Some(502), "cli", "2026-04-01 10:00:00", 9),
            (Some(502), "api", "2026-04-07 10:00:00", 1),
            (Some(502), "web", "2026-04-09 10:00:00", 3),
            (Some(999), "web", "2026-04-07 10:00:00", 5),
        ] {
            for _ in 0..times {
                conn.execute(
                    "INSERT INTO audit_log(ts,actor_user_id,transport,entity_type,entity_id,project_id,action)
                     VALUES (?1,?2,?3,'page',1,?4,'update')",
                    params![ts, actor, transport, pid],
                )
                .unwrap();
            }
        }
        let actors = top_actors(&conn, pid, "2026-04-06").unwrap();
        let rows: Vec<_> = actors
            .iter()
            .map(|a| {
                (
                    a.actor_user_id,
                    a.username.as_deref(),
                    a.actions,
                    a.last_ts.as_str(),
                    a.top_transport.as_str(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                (Some(999), None, 5, "2026-04-07 10:00:00", "web"),
                (Some(502), Some("bob"), 4, "2026-04-09 10:00:00", "web"),
                (Some(501), Some("ann"), 4, "2026-04-08 10:00:00", "web"),
                (None, None, 3, "2026-04-07 10:00:00", "system"),
            ]
        );
    }

    // ── project isolation ───────────────────────────────────────

    #[test]
    fn insights_are_scoped_to_the_requested_project() {
        let (pool, pid) = seeded();
        let other_pid = {
            let conn = pool.write().unwrap();
            queries::create_project(
                &conn,
                &CreateProject {
                    name: "Other".into(),
                    identifier: "OTH".into(),
                    ..Default::default()
                },
            )
            .unwrap()
            .id
        };
        let conn = pool.write().unwrap();
        quick_issue(&conn, pid, "Mine", Priority::None);
        quick_issue(&conn, other_pid, "Not mine", Priority::None);
        quick_issue(&conn, other_pid, "Also not mine", Priority::None);
        drop(conn);

        let conn = pool.read().unwrap();
        let payload = get_insights(&conn, pid, 4, false).unwrap().summary;
        assert_eq!(payload.status_counts.total, 1);
    }
}
