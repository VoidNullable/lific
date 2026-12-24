//! Only the interactive report needs the records behind its counts. Read
//! the same rows and eligibility flags as Overview without fetching issue
//! bodies, every audit entry, or a separate history per issue.

use std::collections::HashMap;

use chrono::NaiveDate;
use rusqlite::{Connection, params};
use serde::Serialize;

use super::LATEST_CLOSE;
use crate::db::models::{IssueChange, PageChange, ProjectRelation, Status};
use crate::db::queries::{changes, home, list_project_relations};
use crate::error::LificError;

#[derive(Debug, Serialize)]
pub struct ReportDetails {
    pub through: String,
    pub weeks: Vec<ReportWeek>,
    pub outcomes: Vec<Outcome>,
    pub issues: Vec<IssueChange>,
    pub pages: Vec<PageChange>,
    pub relations: Vec<ProjectRelation>,
    pub work: HashMap<i64, home::WorkState>,
}

#[derive(Debug, Default, Serialize)]
pub struct ReportWeek {
    pub week_start: String,
    pub done: i64,
    pub cancelled: i64,
    // Changes are audit entries, including repeat edits to one document.
    pub issue_changes: i64,
    pub page_changes: i64,
    pub comment_changes: i64,
    pub planning_changes: i64,
    pub other_changes: i64,
}

#[derive(Debug, Serialize)]
pub struct Outcome {
    pub issue_id: i64,
    pub closed_at: String,
    /// First recorded Active to final Done, including any time reopened.
    /// None for cancellations, missing starts or inconsistent timestamps.
    pub elapsed_seconds: Option<i64>,
}

pub(super) fn read(
    conn: &Connection,
    project_id: i64,
    starts: &[NaiveDate],
    today: NaiveDate,
) -> Result<ReportDetails, LificError> {
    let mut weeks: Vec<_> = starts
        .iter()
        .map(|date| ReportWeek {
            week_start: date.to_string(),
            ..Default::default()
        })
        .collect();
    let indices: HashMap<_, _> = starts
        .iter()
        .enumerate()
        .map(|(i, date)| (date.to_string(), i))
        .collect();
    let since = starts[0].to_string();
    let mut stmt = conn.prepare_cached(
        "SELECT date(ts, 'weekday 0', '-6 days') AS wk, entity_type, COUNT(*)
         FROM audit_log WHERE project_id = ?1 AND ts >= ?2 GROUP BY wk, entity_type",
    )?;
    let mut rows = stmt.query(params![project_id, since])?;
    while let Some(row) = rows.next()? {
        let Some(&i) = indices.get(&row.get::<_, String>(0)?) else {
            continue;
        };
        let week = &mut weeks[i];
        let count: i64 = row.get(2)?;
        match row.get::<_, String>(1)?.as_str() {
            "issue" => week.issue_changes += count,
            "page" => week.page_changes += count,
            "comment" => week.comment_changes += count,
            "plan" | "plan_step" | "milestone" | "feature" => week.planning_changes += count,
            _ => week.other_changes += count,
        }
    }

    // The original trend retains historical closes. Only resolve a link
    // or start time when the issue is still live in this project. The
    // first Active may predate the left edge of the chart. The `+` keeps
    // SQLite from looking for it through the whole project's history.
    let mut stmt = conn.prepare_cached(&format!(
        "WITH closed AS (
             SELECT a.id, a.ts, a.entity_id, a.new_value {LATEST_CLOSE}
         )
         SELECT date(c.ts, 'weekday 0', '-6 days'), c.new_value, i.id, c.ts,
                CASE WHEN i.status = 'done' THEN unixepoch(c.ts) - (
                    SELECT unixepoch(first.ts) FROM audit_log first
                    WHERE first.entity_type = 'issue' AND first.entity_id = i.id
                      AND +first.project_id = ?1 AND first.field = 'status'
                      AND first.new_value = 'active' AND first.id < c.id
                    ORDER BY first.id LIMIT 1
                ) END
         FROM closed c LEFT JOIN issues i ON i.id = c.entity_id
           AND i.project_id = ?1 AND i.deleted_at IS NULL AND i.status = c.new_value
         ORDER BY c.ts DESC, c.id DESC"
    ))?;
    let mut rows = stmt.query(params![project_id, since])?;
    let mut outcomes = Vec::new();
    while let Some(row) = rows.next()? {
        let Some(&i) = indices.get(&row.get::<_, String>(0)?) else {
            continue;
        };
        if row.get::<_, Status>(1)? == Status::Done {
            weeks[i].done += 1;
        } else {
            weeks[i].cancelled += 1;
        }
        if let Some(issue_id) = row.get(2)? {
            outcomes.push(Outcome {
                issue_id,
                closed_at: row.get(3)?,
                elapsed_seconds: row.get::<_, Option<i64>>(4)?.filter(|v| *v >= 0),
            });
        }
    }
    let (issues, pages) = changes::index_rows(conn, project_id)?;
    Ok(ReportDetails {
        through: today.to_string(),
        weeks,
        outcomes,
        issues,
        pages,
        relations: list_project_relations(conn, project_id)?,
        work: home::project_work(conn, project_id)?,
    })
}
