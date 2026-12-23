//! LIF-483: the reads behind `get_briefing` that no list query already
//! answers. Everything here is computed from live rows at call time; there is
//! no stored summary to drift. The one thing stored is each caller's cursor
//! (LIF-490), a position in the audit log that `since='last'` resumes from.

use rusqlite::Connection;

use crate::error::LificError;

use super::CachedQuery;

/// A span of the audit log: rows with `after < id <= upto`. LIF-490: the
/// briefing reads changes by audit position rather than by timestamp, so a
/// stored cursor resumes exactly where the last briefing stopped, and a
/// change made in the same second as a briefing is neither lost nor repeated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangeWindow {
    pub after: i64,
    pub upto: i64,
}

/// A live issue created in a project inside a window.
#[derive(Debug, Clone)]
pub struct CreatedIssue {
    pub identifier: String,
    pub title: String,
    pub status: String,
    pub priority: String,
    /// Username of whoever created it; `None` for a system write.
    pub actor: Option<String>,
}

/// An issue's net status movement inside a window: the status it had before
/// the first change and the status after the last. Issues that ended where
/// they started are not reported.
#[derive(Debug, Clone)]
pub struct StatusMove {
    pub identifier: String,
    pub title: String,
    pub from: String,
    pub to: String,
    /// Who made the last of the changes.
    pub actor: Option<String>,
}

/// A live page in a project edited inside a window.
#[derive(Debug, Clone)]
pub struct EditedPage {
    pub id: i64,
    pub identifier: String,
    pub title: String,
    /// Created inside the window as well, rather than only edited.
    pub new: bool,
    /// Who made the last edit.
    pub actor: Option<String>,
}

/// A live comment added inside a window to an issue or page of the project.
#[derive(Debug, Clone)]
pub struct NewComment {
    /// The issue or page identifier the comment is on.
    pub parent: String,
    /// Set when the parent is a page, for its link.
    pub page_id: Option<i64>,
    /// The first non-empty line of the comment.
    pub preview: String,
    pub actor: Option<String>,
}

/// Where a caller's previous briefing of a project left off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BriefingCursor {
    pub audit_id: i64,
    /// Stored UTC form, `YYYY-MM-DD HH:MM:SS`.
    pub briefed_at: String,
}

/// An unresolved `blocks` edge onto one of the requested issues.
#[derive(Debug, Clone)]
pub struct OpenBlocker {
    pub target_id: i64,
    pub identifier: String,
    pub status: String,
    pub project_id: i64,
}

/// The newest audit position, 0 on an empty log. Everything up to it has
/// been written; a briefing reports changes up to here and stores it.
pub fn latest_audit_id(conn: &Connection) -> Result<i64, LificError> {
    Ok(
        conn.query_row_cached("SELECT COALESCE(MAX(id), 0) FROM audit_log", [], |row| {
            row.get(0)
        })?,
    )
}

/// `+id`: a bare MIN(id) makes SQLite walk the log from its first row.
const FIRST_AFTER: &str = "SELECT MIN(+id) FROM audit_log WHERE ts > ?1";

/// The window of changes written strictly after `since` (stored UTC form),
/// up to `upto`. Reads forward from the timestamp index, so its cost follows
/// the number of changes since then, not the size of the log.
pub fn window_since_timestamp(
    conn: &Connection,
    since: &str,
    upto: i64,
) -> Result<ChangeWindow, LificError> {
    let first: Option<i64> = conn.query_row_cached(FIRST_AFTER, [since], |row| row.get(0))?;
    Ok(ChangeWindow {
        after: first.map_or(upto, |first| first - 1),
        upto,
    })
}

/// The caller's stored cursor for a project, if they have briefed it before.
pub fn get_cursor(
    conn: &Connection,
    user_id: i64,
    project_id: i64,
) -> Result<Option<BriefingCursor>, LificError> {
    use rusqlite::OptionalExtension;
    Ok(conn
        .query_row_cached(
            "SELECT audit_id, briefed_at FROM briefing_cursors
             WHERE user_id = ?1 AND project_id = ?2",
            rusqlite::params![user_id, project_id],
            |row| {
                Ok(BriefingCursor {
                    audit_id: row.get(0)?,
                    briefed_at: row.get(1)?,
                })
            },
        )
        .optional()?)
}

/// Record that the caller has been briefed on a project up to `audit_id`.
pub fn save_cursor(
    conn: &Connection,
    user_id: i64,
    project_id: i64,
    audit_id: i64,
) -> Result<(), LificError> {
    conn.execute(
        "INSERT INTO briefing_cursors (user_id, project_id, audit_id, briefed_at)
         VALUES (?1, ?2, ?3, datetime('now'))
         ON CONFLICT (user_id, project_id)
         DO UPDATE SET audit_id = excluded.audit_id, briefed_at = excluded.briefed_at",
        rusqlite::params![user_id, project_id, audit_id],
    )?;
    Ok(())
}

/// Live issues in `project_id` created inside `window`, newest first.
pub fn issues_created_in(
    conn: &Connection,
    project_id: i64,
    window: ChangeWindow,
) -> Result<Vec<CreatedIssue>, LificError> {
    let mut stmt = conn.prepare_cached(
        "SELECT p.identifier || '-' || i.sequence, i.title, i.status, i.priority, u.username
         FROM audit_log a
         JOIN issues i ON i.id = a.entity_id AND i.deleted_at IS NULL AND i.project_id = ?1
         JOIN projects p ON p.id = i.project_id
         LEFT JOIN users u ON u.id = a.actor_user_id
         WHERE a.project_id = ?1 AND a.id > ?2 AND a.id <= ?3
           AND a.entity_type = 'issue' AND a.action = 'create'
         ORDER BY a.id DESC",
    )?;
    let rows = stmt.query_map(
        rusqlite::params![project_id, window.after, window.upto],
        |row| {
            Ok(CreatedIssue {
                identifier: row.get(0)?,
                title: row.get(1)?,
                status: row.get(2)?,
                priority: row.get(3)?,
                actor: row.get(4)?,
            })
        },
    )?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Net status movement per live issue in `project_id` inside `window`, read
/// from the audit log, most recently moved first.
pub fn status_moves_in(
    conn: &Connection,
    project_id: i64,
    window: ChangeWindow,
) -> Result<Vec<StatusMove>, LificError> {
    let mut stmt = conn.prepare_cached(
        "SELECT a.entity_id, p.identifier || '-' || i.sequence, i.title,
                COALESCE(a.old_value, ''), COALESCE(a.new_value, ''), u.username
         FROM audit_log a
         JOIN issues i ON i.id = a.entity_id AND i.deleted_at IS NULL
         JOIN projects p ON p.id = i.project_id
         LEFT JOIN users u ON u.id = a.actor_user_id
         WHERE a.project_id = ?1 AND a.id > ?2 AND a.id <= ?3
           AND a.entity_type = 'issue' AND a.action = 'update' AND a.field = 'status'
           AND i.project_id = ?1
         ORDER BY a.id ASC",
    )?;
    let rows = stmt.query_map(
        rusqlite::params![project_id, window.after, window.upto],
        |row| {
            Ok((
                row.get::<_, i64>(0)?,
                StatusMove {
                    identifier: row.get(1)?,
                    title: row.get(2)?,
                    from: row.get(3)?,
                    to: row.get(4)?,
                    actor: row.get(5)?,
                },
            ))
        },
    )?;
    // Fold each issue's changes into one first-from, last-to move, remembering
    // the row index of its last change so the newest movement sorts first.
    let mut moves: std::collections::HashMap<i64, (usize, StatusMove)> =
        std::collections::HashMap::new();
    for (index, row) in rows.enumerate() {
        let (issue_id, change) = row?;
        moves
            .entry(issue_id)
            .and_modify(|(last, existing)| {
                *last = index;
                existing.to.clone_from(&change.to);
                existing.actor.clone_from(&change.actor);
            })
            .or_insert((index, change));
    }
    let mut moves: Vec<(usize, StatusMove)> = moves
        .into_values()
        .filter(|(_, change)| change.from != change.to)
        .collect();
    moves.sort_by_key(|(last, _)| std::cmp::Reverse(*last));
    Ok(moves.into_iter().map(|(_, change)| change).collect())
}

/// Live pages in `project_id` created or edited inside `window`, most
/// recently edited first.
pub fn pages_edited_in(
    conn: &Connection,
    project_id: i64,
    window: ChangeWindow,
) -> Result<Vec<EditedPage>, LificError> {
    let mut stmt = conn.prepare_cached(
        "SELECT pg.id, p.identifier || '-DOC-' || pg.sequence, pg.title,
                a.action = 'create', u.username
         FROM audit_log a
         JOIN pages pg ON pg.id = a.entity_id AND pg.deleted_at IS NULL AND pg.project_id = ?1
         JOIN projects p ON p.id = pg.project_id
         LEFT JOIN users u ON u.id = a.actor_user_id
         WHERE a.project_id = ?1 AND a.id > ?2 AND a.id <= ?3
           AND a.entity_type = 'page' AND a.action IN ('create', 'update')
         ORDER BY a.id ASC",
    )?;
    let rows = stmt.query_map(
        rusqlite::params![project_id, window.after, window.upto],
        |row| {
            Ok(EditedPage {
                id: row.get(0)?,
                identifier: row.get(1)?,
                title: row.get(2)?,
                new: row.get(3)?,
                actor: row.get(4)?,
            })
        },
    )?;
    let mut pages: std::collections::HashMap<i64, (usize, EditedPage)> =
        std::collections::HashMap::new();
    for (index, row) in rows.enumerate() {
        let edit = row?;
        pages
            .entry(edit.id)
            .and_modify(|(last, existing)| {
                *last = index;
                existing.new |= edit.new;
                existing.actor.clone_from(&edit.actor);
            })
            .or_insert((index, edit));
    }
    let mut pages: Vec<(usize, EditedPage)> = pages.into_values().collect();
    pages.sort_by_key(|(last, _)| std::cmp::Reverse(*last));
    Ok(pages.into_iter().map(|(_, page)| page).collect())
}

/// Live comments added inside `window` to live issues and pages of
/// `project_id`, newest first.
pub fn comments_added_in(
    conn: &Connection,
    project_id: i64,
    window: ChangeWindow,
) -> Result<Vec<NewComment>, LificError> {
    let mut stmt = conn.prepare_cached(
        "SELECT COALESCE(ip.identifier || '-' || i.sequence,
                         pp.identifier || '-DOC-' || pg.sequence),
                pg.id, c.content, u.username
         FROM audit_log a
         JOIN comments c ON c.id = a.entity_id AND c.deleted_at IS NULL
         LEFT JOIN issues i ON i.id = c.issue_id AND i.deleted_at IS NULL
         LEFT JOIN projects ip ON ip.id = i.project_id
         LEFT JOIN pages pg ON pg.id = c.page_id AND pg.deleted_at IS NULL
         LEFT JOIN projects pp ON pp.id = pg.project_id
         LEFT JOIN users u ON u.id = a.actor_user_id
         WHERE a.project_id = ?1 AND a.id > ?2 AND a.id <= ?3
           AND a.entity_type = 'comment' AND a.action = 'create'
           AND (i.project_id = ?1 OR pg.project_id = ?1)
         ORDER BY a.id DESC",
    )?;
    let rows = stmt.query_map(
        rusqlite::params![project_id, window.after, window.upto],
        |row| {
            let content: String = row.get(2)?;
            Ok(NewComment {
                parent: row.get(0)?,
                page_id: row.get(1)?,
                preview: content
                    .lines()
                    .map(str::trim)
                    .find(|line| !line.is_empty())
                    .unwrap_or_default()
                    .to_string(),
                actor: row.get(3)?,
            })
        },
    )?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Every unresolved blocker of the given issues, using the same definition as
/// `list_issues(blocked=true)`: a live source issue whose status is not done.
/// Ordered by target, then blocker identifier, for stable output.
pub fn open_blockers(
    conn: &Connection,
    target_ids: &[i64],
) -> Result<Vec<OpenBlocker>, LificError> {
    if target_ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare_cached(
        "SELECT ir.target_id, bp.identifier || '-' || b.sequence, b.status, b.project_id
         FROM issue_relations ir
         JOIN issues b ON b.id = ir.source_id
         JOIN projects bp ON bp.id = b.project_id
         WHERE ir.target_id IN (SELECT value FROM json_each(?1))
           AND ir.relation_type = 'blocks'
           AND b.status != 'done'
           AND b.deleted_at IS NULL
         ORDER BY ir.target_id, bp.identifier, b.sequence",
    )?;
    let rows = stmt.query_map([super::json_ids(target_ids)], |row| {
        Ok(OpenBlocker {
            target_id: row.get(0)?,
            identifier: row.get(1)?,
            status: row.get(2)?,
            project_id: row.get(3)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Open, live issues in a project with a date wait that no longer holds
/// (LIF-484): its earliest day has arrived, so it is due to check or overdue.
/// Most overdue first (earliest `latest`), then by identifier. `today` is
/// [`super::waits::today_text`].
pub fn issues_with_due_waits(
    conn: &Connection,
    project_id: i64,
    today: &str,
) -> Result<Vec<i64>, LificError> {
    let mut stmt = conn.prepare_cached(
        "SELECT i.id
           FROM issue_waits w
           CROSS JOIN issues i ON i.id = w.issue_id
          WHERE i.project_id = ?1
            AND i.deleted_at IS NULL
            AND i.status NOT IN ('done', 'cancelled')
            AND w.kind = 'date'
            AND w.earliest <= ?2
          GROUP BY i.id
          ORDER BY MIN(w.latest), i.sequence",
    )?;
    let rows = stmt.query_map(rusqlite::params![project_id, today], |row| row.get(0))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// LIF-495: an active plan with no recorded activity since a cutoff.
#[derive(Debug, Clone)]
pub struct IdlePlan {
    pub id: i64,
    pub identifier: String,
    pub title: String,
    /// The latest of the plan's own update and any step's creation or edit.
    pub last_activity: String,
    pub step_count: i64,
    pub done_count: i64,
}

/// LIF-495: an active module with no open, live issue.
#[derive(Debug, Clone)]
pub struct EmptyModule {
    pub id: i64,
    pub name: String,
    /// Live issues in the module, all of them done or cancelled.
    pub closed_count: i64,
}

/// Active plans in `project_id` whose last activity is strictly before
/// `cutoff` (stored UTC form), longest idle first. Step edits do not touch
/// `plans.updated_at`, so step creation and edit times count as activity too.
pub fn idle_plans(
    conn: &Connection,
    project_id: i64,
    cutoff: &str,
) -> Result<Vec<IdlePlan>, LificError> {
    let mut stmt = conn.prepare_cached(
        "SELECT pl.id, p.identifier || '-PLAN-' || pl.sequence, pl.title,
                MAX(pl.updated_at,
                    COALESCE((SELECT MAX(MAX(s.created_at, COALESCE(s.edited_at, '')))
                                FROM plan_steps s WHERE s.plan_id = pl.id), '')) AS last_activity,
                (SELECT COUNT(*) FROM plan_steps s WHERE s.plan_id = pl.id),
                (SELECT COUNT(*) FROM plan_steps s WHERE s.plan_id = pl.id AND s.done = 1)
           FROM plans pl JOIN projects p ON p.id = pl.project_id
          WHERE pl.project_id = ?1 AND pl.status = 'active' AND last_activity < ?2
          ORDER BY last_activity, pl.sequence",
    )?;
    let rows = stmt.query_map(rusqlite::params![project_id, cutoff], |row| {
        Ok(IdlePlan {
            id: row.get(0)?,
            identifier: row.get(1)?,
            title: row.get(2)?,
            last_activity: row.get(3)?,
            step_count: row.get(4)?,
            done_count: row.get(5)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Active modules in `project_id` with no open, live issue, by name.
pub fn modules_without_open_work(
    conn: &Connection,
    project_id: i64,
) -> Result<Vec<EmptyModule>, LificError> {
    let mut stmt = conn.prepare_cached(
        "SELECT m.id, m.name,
                (SELECT COUNT(*) FROM issues i
                  WHERE i.module_id = m.id AND i.deleted_at IS NULL)
           FROM modules m
          WHERE m.project_id = ?1 AND m.status = 'active'
            AND NOT EXISTS (
                SELECT 1 FROM issues i
                 WHERE i.module_id = m.id AND i.deleted_at IS NULL
                   AND i.status NOT IN ('done', 'cancelled'))
          ORDER BY m.name COLLATE NOCASE, m.id",
    )?;
    let rows = stmt.query_map(rusqlite::params![project_id], |row| {
        Ok(EmptyModule {
            id: row.get(0)?,
            name: row.get(1)?,
            closed_count: row.get(2)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Imported history has old timestamps under new ids, so the window is
    /// found by time and opens at the smallest id after it.
    #[test]
    fn a_window_opens_at_the_first_row_written_after_the_timestamp() {
        let pool = crate::db::open_memory().unwrap();
        let conn = pool.write().unwrap();
        let start = latest_audit_id(&conn).unwrap();
        for ts in ["2026-01-05", "2026-01-01", "2026-01-07", "2026-01-06"] {
            conn.execute(
                "INSERT INTO audit_log (ts, transport, entity_type, entity_id, action)
                 VALUES (?1 || ' 00:00:00', 'system', 'issue', 1, 'update')",
                [ts],
            )
            .unwrap();
        }
        let upto = latest_audit_id(&conn).unwrap();
        let after = |since| window_since_timestamp(&conn, since, upto).unwrap().after - start;
        assert_eq!(after("2025-12-31 00:00:00"), 0);
        assert_eq!(after("2026-01-05 00:00:00"), 2);
        assert_eq!(after("2026-01-07 00:00:00"), 4, "nothing after it: empty");
    }

    /// Reading the log from its first row costs more every day it grows.
    #[test]
    fn a_window_is_found_through_the_timestamp_index() {
        let pool = crate::db::open_memory().unwrap();
        let conn = pool.read().unwrap();
        let plan: String = conn
            .query_row(&format!("EXPLAIN QUERY PLAN {FIRST_AFTER}"), [""], |row| {
                row.get(3)
            })
            .unwrap();
        assert!(plan.contains("idx_audit_ts"), "{plan}");
    }
}
