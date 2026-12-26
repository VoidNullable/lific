//! LIF-156: audit-log read surface.
//!
//! Capture happens entirely in SQL (migration 018 triggers) — this module
//! only reads. Every query LEFT JOINs `users` so actor display data rides
//! along, degrading gracefully when the actor's account is gone.

use rusqlite::{Connection, params};
use std::collections::HashSet;

use crate::db::models::{Activity, ActivityFeed};
use crate::error::LificError;

/// Which slice of the audit log to read.
///
/// `Issue`/`Page` use the denormalized parent columns, so an issue's feed
/// naturally includes its comments, label attach/detach, and relation
/// events — not just edits to the issue row itself.
#[derive(Debug, Clone, Copy)]
pub enum ActivityScope {
    Issue(i64),
    Page(i64),
    Project(i64),
    /// One actor's part of a project feed. No actor is the system bucket:
    /// writes made without a user, as [`actor_stats`] groups them.
    ProjectActor {
        project: i64,
        actor: Option<i64>,
    },
    /// A plan and all of its steps. Step rows are matched by the plan's
    /// PROJ-PLAN-n identifier (stored as their `entity_label`), so the feed
    /// includes step history even after a step row is deleted.
    Plan(i64),
    /// A feature's edits and its Issue and Plan links.
    Feature(i64),
    /// A milestone's edits, scope changes, activation and close.
    Milestone(i64),
}

/// Where a feed starts, which also decides its order.
#[derive(Debug, Clone, Copy)]
pub enum ActivityStart<'a> {
    /// At the newest entry, going back.
    Newest,
    /// Strictly after a time (already passed through [`normalize_since`]),
    /// oldest first.
    Since(&'a str),
    /// After the entry with this id, in the order entries were recorded. Ids
    /// only grow, so a reader that resumes here neither misses nor repeats
    /// an entry, however many share a second.
    AfterId(i64),
}

/// Activity caps lower than the shared 500: the feed is a rolling audit tail,
/// and each row carries old/new value blobs. Public so a transport that has to
/// compute its own paging hints clamps against this number rather than
/// restating it.
pub const MAX_LIMIT: i64 = 200;
const DEFAULT_LIMIT: i64 = super::DEFAULT_PAGE_LIMIT;

/// Return trailing-24-hour logical mutations for the websocket's initial snapshot.
/// Multi-field trigger rows are grouped by their realtime invalidation target so
/// the result uses the same one-update unit as the client counter.
/// `None` means unrestricted visibility; `Some` limits rows to visible projects.
pub fn activity_count(
    conn: &Connection,
    visible_project_ids: Option<&HashSet<i64>>,
) -> Result<i64, LificError> {
    let Some(project_filter) = project_filter(visible_project_ids) else {
        return Ok(0);
    };

    let sql = format!(
        "SELECT COUNT(*) FROM (
             SELECT 1 FROM audit_log a
             WHERE a.ts >= datetime('now', '-24 hours'){project_filter}
             GROUP BY a.ts, a.actor_user_id, a.transport, a.action,
                      a.project_id, a.issue_id, a.page_id, a.entity_type, a.entity_id
         )"
    );
    conn.prepare_cached(&sql)?
        .query_row(
            rusqlite::params_from_iter(visible_project_ids.into_iter().flatten()),
            |row| row.get(0),
        )
        .map_err(LificError::Database)
}

fn project_filter(visible_project_ids: Option<&HashSet<i64>>) -> Option<String> {
    match visible_project_ids {
        None => Some(String::new()),
        Some(ids) if ids.is_empty() => None,
        Some(ids) => Some(format!(
            " AND a.project_id IN ({})",
            (1..=ids.len())
                .map(|index| format!("?{index}"))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// Normalize a `since` cursor to the stored audit timestamp form.
///
/// `audit_log.ts` is SQLite's `datetime('now')`: UTC, second resolution,
/// `YYYY-MM-DD HH:MM:SS`. A cursor is read on the same clock: a bare date is
/// midnight UTC, a datetime without an offset is UTC, and a `Z` or `±HH:MM`
/// offset is converted to UTC. Fractional seconds are dropped, which keeps
/// "strictly after" exact against second-resolution rows.
pub fn normalize_since(input: &str) -> Result<String, LificError> {
    use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime};
    const STORED: &str = "%Y-%m-%d %H:%M:%S";
    let value = input.trim();
    if let Ok(date) = NaiveDate::parse_from_str(value, "%Y-%m-%d") {
        return Ok(date.and_time(NaiveTime::MIN).format(STORED).to_string());
    }
    if let Ok(instant) = DateTime::parse_from_rfc3339(value) {
        return Ok(instant.naive_utc().format(STORED).to_string());
    }
    let naive = value.replace('T', " ");
    ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%d %H:%M"]
        .iter()
        .find_map(|format| NaiveDateTime::parse_from_str(&naive, format).ok())
        .map(|instant| instant.format(STORED).to_string())
        .ok_or_else(|| {
            LificError::BadRequest(format!(
                "invalid since '{value}'. Use an ISO date or datetime, e.g. 2026-06-01 or \
                 2026-06-01T14:30:00Z (UTC unless an offset is given)."
            ))
        })
}

/// List activity newest-first. `limit` is clamped to 1..=200 (default 50).
/// Fetches limit+1 rows internally to compute `has_more` without a COUNT.
///
/// Unfiltered, so test-only: every served feed goes through
/// [`list_activity_for`] with the reader's [`ActivityAccess`] (LIF-583).
#[cfg(test)]
pub fn list_activity(
    conn: &Connection,
    scope: ActivityScope,
    limit: Option<i64>,
    offset: Option<i64>,
) -> Result<ActivityFeed, LificError> {
    list_activity_since(conn, scope, None, limit, offset)
}

/// [`list_activity`] with an optional cursor. With `since` (already passed
/// through [`normalize_since`]) only entries strictly after it are returned,
/// oldest-first, so a caller can page forward from where it left off. Without
/// it the feed is newest-first, as it always was. Unfiltered and test-only,
/// like [`list_activity`].
#[cfg(test)]
pub fn list_activity_since(
    conn: &Connection,
    scope: ActivityScope,
    since: Option<&str>,
    limit: Option<i64>,
    offset: Option<i64>,
) -> Result<ActivityFeed, LificError> {
    list_activity_for(
        conn,
        scope,
        &ActivityAccess::default(),
        since.map_or(ActivityStart::Newest, ActivityStart::Since),
        limit,
        offset,
    )
}

/// LIF-583: what one reader of the audit log may see.
///
/// A feed's scope (an issue, a page, a plan, a project) says nothing about
/// where each of its rows came from: a plan in one project writes rows onto
/// an issue it links in another, and a relation row names its target by
/// identifier. Gating the scope is therefore not enough once a published
/// project lets strangers read feeds; every row is checked against this.
#[derive(Debug, Clone, Default)]
pub struct ActivityAccess {
    /// Projects whose rows the reader may see. `None` is every project.
    pub readable: Option<HashSet<i64>>,
    /// Projects whose roster rows (membership and repository bindings) the
    /// reader may see: only the projects they belong to, published or not.
    /// `None` is every project.
    pub members_of: Option<HashSet<i64>>,
}

/// Audit rows that describe who belongs to a project or which checkouts are
/// bound to it. Members only, like the member list and the bindings list.
const ROSTER_ENTITIES: &str = "'member', 'repo_binding', 'repo_identity'";

/// What a reader sees in place of an issue identifier in a project they
/// cannot read.
pub const HIDDEN_ISSUE: &str = "a private issue";

fn id_list(ids: &HashSet<i64>) -> String {
    ids.iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

impl ActivityAccess {
    /// The extra `WHERE` terms on the audit rows aliased `table`, or `None` when nothing can be visible.
    /// Project ids are integers from the database, so they are written into
    /// the SQL directly rather than bound.
    fn sql_filter(&self, table: &str) -> Option<String> {
        let mut filter = String::new();
        if let Some(readable) = &self.readable {
            if readable.is_empty() {
                return None;
            }
            filter.push_str(&format!(
                " AND {table}.project_id IN ({})",
                id_list(readable)
            ));
        }
        if let Some(members_of) = &self.members_of {
            filter.push_str(&format!(
                " AND ({table}.entity_type NOT IN ({ROSTER_ENTITIES})"
            ));
            if !members_of.is_empty() {
                filter.push_str(&format!(
                    " OR {table}.project_id IN ({})",
                    id_list(members_of)
                ));
            }
            filter.push(')');
        }
        Some(filter)
    }

    /// Remove what a row says about projects the reader cannot read: issue
    /// identifiers in relation, move, anchor and step-link values, and the
    /// numeric issue or page a row is filed under.
    fn redact(&self, conn: &Connection, activity: &mut Activity) -> Result<(), LificError> {
        let Some(readable) = &self.readable else {
            return Ok(());
        };
        let names_an_issue = matches!(activity.action.as_str(), "link" | "unlink")
            || (activity.action == "update"
                && matches!(
                    (activity.entity_type.as_str(), activity.field.as_deref()),
                    ("issue", Some("project"))
                        | ("plan", Some("anchor_issue"))
                        | ("plan_step", Some("issue"))
                ));
        if names_an_issue {
            for value in [&mut activity.old_value, &mut activity.new_value] {
                if let Some(identifier) = value.as_deref()
                    && !issue_identifier_readable(conn, identifier, readable)?
                {
                    *value = Some(HIDDEN_ISSUE.to_string());
                }
            }
        }
        if let Some(issue_id) = activity.issue_id {
            let project: Option<i64> = rusqlite::OptionalExtension::optional(conn.query_row(
                "SELECT project_id FROM issues WHERE id = ?1",
                [issue_id],
                |row| row.get(0),
            ))?;
            if !project.is_some_and(|project| readable.contains(&project)) {
                activity.issue_id = None;
            }
        }
        if let Some(page_id) = activity.page_id {
            let project: Option<Option<i64>> =
                rusqlite::OptionalExtension::optional(conn.query_row(
                    "SELECT project_id FROM pages WHERE id = ?1",
                    [page_id],
                    |row| row.get(0),
                ))?;
            if !project
                .flatten()
                .is_some_and(|project| readable.contains(&project))
            {
                activity.page_id = None;
            }
        }
        Ok(())
    }
}

/// Whether an issue identifier recorded in the audit log names a project the
/// reader can read. Decided by the project the identifier names, not by the
/// issue it resolves to now: a moved issue's old identifier still names its
/// old project. A prefix that names no current project (it was renamed or
/// deleted) is treated as unreadable.
fn issue_identifier_readable(
    conn: &Connection,
    identifier: &str,
    readable: &HashSet<i64>,
) -> Result<bool, LificError> {
    let Some((prefix, number)) = identifier.rsplit_once('-') else {
        return Ok(false);
    };
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(false);
    }
    let project: Option<i64> = rusqlite::OptionalExtension::optional(conn.query_row(
        "SELECT id FROM projects WHERE identifier = ?1",
        [prefix],
        |row| row.get(0),
    ))?;
    Ok(project.is_some_and(|project| readable.contains(&project)))
}

/// The plan a `PAY-PLAN-3` identifier names in the row's own project.
fn plan_named(
    conn: &Connection,
    project_id: Option<i64>,
    identifier: Option<&str>,
) -> Result<Option<(i64, String)>, LificError> {
    let sequence: Option<i64> = identifier
        .and_then(|identifier| identifier.rsplit_once("-PLAN-"))
        .and_then(|(_, sequence)| sequence.parse().ok());
    Ok(rusqlite::OptionalExtension::optional(
        conn.prepare_cached("SELECT id, title FROM plans WHERE project_id = ?1 AND sequence = ?2")?
            .query_row(rusqlite::params![project_id, sequence], |row| {
                Ok((row.get(0)?, row.get(1)?))
            }),
    )?)
}

/// The plan a feature or milestone row links or unlinks. Both hold only plans
/// of their own project.
fn linked_plan(conn: &Connection, activity: &Activity) -> Result<Option<i64>, LificError> {
    if activity.field.as_deref() != Some("plan") {
        return Ok(None);
    }
    let value = activity
        .new_value
        .as_deref()
        .or(activity.old_value.as_deref());
    Ok(plan_named(conn, activity.project_id, value)?.map(|(id, _)| id))
}

/// Name what a row is about, by primary key or unique index. Runs after
/// [`ActivityAccess::redact`], which has already dropped the issue or page id
/// of anything the reader cannot open; plans, features and milestones never
/// leave the project the row was filed under.
fn add_titles(conn: &Connection, activity: &mut Activity) -> Result<(), LificError> {
    use rusqlite::OptionalExtension;
    let title = |sql: &str, id: i64| -> Result<Option<String>, LificError> {
        Ok(conn
            .prepare_cached(sql)?
            .query_row([id], |row| row.get(0))
            .optional()?)
    };
    match activity.entity_type.as_str() {
        "issue" | "page" | "comment" => {
            activity.entity_title = match (activity.issue_id, activity.page_id) {
                (Some(id), _) => title(
                    "SELECT title FROM issues WHERE id = ?1 AND deleted_at IS NULL",
                    id,
                )?,
                (None, Some(id)) => title(
                    "SELECT title FROM pages WHERE id = ?1 AND deleted_at IS NULL",
                    id,
                )?,
                (None, None) => None,
            };
        }
        "plan" => {
            activity.entity_title =
                title("SELECT title FROM plans WHERE id = ?1", activity.entity_id)?;
        }
        "plan_step" => {
            activity.part_title = title(
                "SELECT title FROM plan_steps WHERE id = ?1",
                activity.entity_id,
            )?;
            // Found through the label, so a deleted step still names its plan.
            if let Some((id, title)) =
                plan_named(conn, activity.project_id, activity.entity_label.as_deref())?
            {
                activity.plan_id = Some(id);
                activity.entity_title = Some(title);
            }
        }
        "feature" => {
            activity.entity_title = title(
                "SELECT title FROM features WHERE id = ?1",
                activity.entity_id,
            )?;
            activity.plan_id = linked_plan(conn, activity)?;
        }
        "milestone" => {
            activity.entity_title = title(
                "SELECT title FROM milestones WHERE id = ?1",
                activity.entity_id,
            )?;
            activity.plan_id = linked_plan(conn, activity)?;
            // `check C2`, `check C2 title`: the field names the check.
            let check: Option<i64> = activity
                .field
                .as_deref()
                .and_then(|field| field.strip_prefix("check C"))
                .and_then(|rest| rest.split(' ').next())
                .and_then(|number| number.parse().ok());
            if let Some(number) = check {
                activity.part_title = conn
                    .prepare_cached(
                        "SELECT title FROM milestone_checks WHERE milestone_id = ?1 AND number = ?2",
                    )?
                    .query_row([activity.entity_id, number], |row| row.get(0))
                    .optional()?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// The activity feed for one reader: rows from projects they cannot
/// read are left out, roster rows are left to members, and references into
/// unreadable projects are redacted. Paging counts only the rows the reader
/// sees.
pub fn list_activity_for(
    conn: &Connection,
    scope: ActivityScope,
    access: &ActivityAccess,
    start: ActivityStart<'_>,
    limit: Option<i64>,
    offset: Option<i64>,
) -> Result<ActivityFeed, LificError> {
    let Some(access_filter) = access.sql_filter("a") else {
        return Ok(ActivityFeed {
            items: Vec::new(),
            has_more: false,
        });
    };
    let (limit, offset) = super::page_with(limit, offset, DEFAULT_LIMIT, MAX_LIMIT);

    // Scope params come first (?1, optionally ?2 for plans); limit/offset are
    // appended after, so their placeholder indices depend on the scope arity.
    let mut sp: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
    let where_clause: String = match scope {
        ActivityScope::Issue(id) => {
            sp.push(Box::new(id));
            "a.issue_id = ?1".into()
        }
        ActivityScope::Page(id) => {
            sp.push(Box::new(id));
            "a.page_id = ?1".into()
        }
        ActivityScope::Project(id) => {
            sp.push(Box::new(id));
            "a.project_id = ?1".into()
        }
        ActivityScope::ProjectActor { project, actor } => {
            sp.push(Box::new(project));
            sp.push(Box::new(actor));
            "a.project_id = ?1 AND a.actor_user_id IS ?2".into()
        }
        ActivityScope::Plan(id) => {
            use rusqlite::OptionalExtension;
            let ident: String = conn
                .query_row(
                    "SELECT p.identifier || '-PLAN-' || pl.sequence
                     FROM plans pl JOIN projects p ON p.id = pl.project_id
                     WHERE pl.id = ?1",
                    rusqlite::params![id],
                    |r| r.get(0),
                )
                .optional()?
                .unwrap_or_default();
            sp.push(Box::new(id));
            sp.push(Box::new(ident));
            "((a.entity_type = 'plan' AND a.entity_id = ?1) \
              OR (a.entity_type = 'plan_step' AND a.entity_label = ?2))"
                .into()
        }
        ActivityScope::Feature(id) => {
            sp.push(Box::new(id));
            "a.entity_type = 'feature' AND a.entity_id = ?1".into()
        }
        ActivityScope::Milestone(id) => {
            sp.push(Box::new(id));
            "a.entity_type = 'milestone' AND a.entity_id = ?1".into()
        }
    };

    let (where_clause, order) = match start {
        // Filters and orders on the timestamp it is compared against, so
        // imported history (old `ts`, new `id`) still reads in time order.
        ActivityStart::Since(since) => {
            sp.push(Box::new(since.to_string()));
            (
                format!("({where_clause}) AND a.ts > ?{}", sp.len()),
                "a.ts ASC, a.id ASC",
            )
        }
        ActivityStart::AfterId(id) => {
            sp.push(Box::new(id));
            (
                format!("({where_clause}) AND a.id > ?{}", sp.len()),
                "a.id ASC",
            )
        }
        ActivityStart::Newest => (format!("({where_clause})"), "a.id DESC"),
    };
    let where_clause = format!("{where_clause}{access_filter}");

    let n = sp.len();
    sp.push(Box::new(super::over_fetch(limit)));
    sp.push(Box::new(offset));

    let sql = format!(
        "SELECT a.id, a.ts, a.actor_user_id,
                COALESCE(a.imported_author, u.username), COALESCE(a.imported_author, u.display_name),
                COALESCE(u.is_bot, 0), a.transport, a.entity_type, a.entity_id,
                a.entity_label, a.project_id, a.issue_id, a.page_id,
                a.action, a.field, a.old_value, a.new_value,
                CASE WHEN a.imported_author IS NULL THEN o.username END
         FROM audit_log a
         LEFT JOIN users u ON u.id = a.actor_user_id
         LEFT JOIN users o ON o.id = u.owner_id
         WHERE {where_clause}
         ORDER BY {order}
         LIMIT ?{} OFFSET ?{}",
        n + 1,
        n + 2,
    );

    let refs: Vec<&dyn rusqlite::types::ToSql> = sp.iter().map(|p| p.as_ref()).collect();
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map(refs.as_slice(), row_to_activity)?;
    let mut items: Vec<Activity> = rows.collect::<Result<Vec<_>, _>>()?;
    for activity in &mut items {
        access.redact(conn, activity)?;
        add_titles(conn, activity)?;
    }

    // ActivityFeed is the serialized shape the REST feed and the web UI read;
    // the split itself is the shared one (LIF-388).
    let page = super::Page::from_over_fetch(items, limit);
    Ok(ActivityFeed {
        items: page.items,
        has_more: page.has_more,
    })
}

/// Per-actor rollup for a project: action counts, last-seen, and their
/// dominant transport. Ordered most-active-first. `actor_user_id` NULL
/// groups all system/unattributed writes into one row. Counts the rows the
/// reader's own feed returns, so a count and its filtered feed agree.
pub fn actor_stats(
    conn: &Connection,
    project_id: i64,
    access: &ActivityAccess,
) -> Result<Vec<crate::db::models::ActorStat>, LificError> {
    let Some(visible) = access.sql_filter("a") else {
        return Ok(Vec::new());
    };
    rank_actors(conn, project_id, "", &visible, None)
}

/// The project's actors, busiest first, over the `audit_log a` rows from
/// `since` on that pass the SQL `filter`. Counts per actor and transport, so
/// one pass over the history also finds each actor's most used transport.
/// Ties go to the newest account and the last transport by name.
pub(super) fn rank_actors(
    conn: &Connection,
    project_id: i64,
    since: &str,
    filter: &str,
    limit: Option<i64>,
) -> Result<Vec<crate::db::models::ActorStat>, LificError> {
    let mut stmt = conn.prepare_cached(&format!(
        "WITH used AS MATERIALIZED (
             SELECT a.actor_user_id AS actor, a.transport, COUNT(*) AS n, MAX(a.ts) AS last_ts
               FROM audit_log a
              WHERE a.project_id = ?1 AND a.ts >= ?2{filter}
              GROUP BY a.actor_user_id, a.transport
         ), top AS (
             SELECT actor, SUM(n) AS actions, MAX(last_ts) AS last_ts
               FROM used GROUP BY actor ORDER BY actions DESC, actor DESC LIMIT ?3
         )
         SELECT top.actor, u.username, u.display_name, COALESCE(u.is_bot, 0),
                top.actions, top.last_ts,
                (SELECT used.transport FROM used WHERE used.actor IS top.actor
                  ORDER BY used.n DESC, used.transport DESC LIMIT 1),
                o.username
           FROM top
           LEFT JOIN users u ON u.id = top.actor
           LEFT JOIN users o ON o.id = u.owner_id
          ORDER BY top.actions DESC, top.actor DESC"
    ))?;
    // A negative LIMIT is none.
    let rows = stmt.query_map(params![project_id, since, limit.unwrap_or(-1)], |row| {
        Ok(crate::db::models::ActorStat {
            actor_user_id: row.get(0)?,
            username: row.get(1)?,
            display_name: row.get(2)?,
            is_bot: row.get::<_, i64>(3)? != 0,
            owner_username: row.get(7)?,
            actions: row.get(4)?,
            last_ts: row.get(5)?,
            top_transport: row.get(6)?,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(LificError::Database)
}

fn row_to_activity(row: &rusqlite::Row<'_>) -> Result<Activity, rusqlite::Error> {
    Ok(Activity {
        id: row.get(0)?,
        ts: row.get(1)?,
        actor_user_id: row.get(2)?,
        actor_username: row.get(3)?,
        actor_display_name: row.get(4)?,
        actor_is_bot: row.get::<_, i64>(5)? != 0,
        actor_owner_username: row.get(17)?,
        transport: row.get(6)?,
        entity_type: row.get(7)?,
        entity_id: row.get(8)?,
        entity_label: row.get(9)?,
        project_id: row.get(10)?,
        issue_id: row.get(11)?,
        page_id: row.get(12)?,
        action: row.get(13)?,
        field: row.get(14)?,
        old_value: row.get(15)?,
        new_value: row.get(16)?,
        entity_title: None,
        part_title: None,
        plan_id: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actor::{ActorCtx, Transport};
    use crate::db::models::*;
    use crate::db::queries;

    /// Seed a project and return (pool, project_id).
    fn seeded() -> (crate::db::DbPool, i64) {
        let pool = crate::db::open_memory().expect("test db");
        let project = {
            let conn = pool.write().unwrap();
            queries::create_project(
                &conn,
                &CreateProject {
                    name: "Audit Test".into(),
                    identifier: "AUD".into(),
                    ..Default::default()
                },
            )
            .unwrap()
        };
        (pool, project.id)
    }

    fn new_issue(pid: i64, title: &str) -> CreateIssue {
        CreateIssue {
            project_id: pid,
            title: title.into(),
            ..Default::default()
        }
    }

    fn seed_user(conn: &rusqlite::Connection, username: &str, is_bot: bool) -> i64 {
        conn.execute(
            "INSERT INTO users (username, email, password_hash, display_name, is_admin, is_bot)
             VALUES (?1, ?2, 'x', ?1, 0, ?3)",
            rusqlite::params![username, format!("{username}@test.local"), is_bot],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    fn issue_feed(pool: &crate::db::DbPool, issue_id: i64) -> Vec<Activity> {
        let conn = pool.read().unwrap();
        list_activity(&conn, ActivityScope::Issue(issue_id), Some(100), None)
            .unwrap()
            .items
    }

    #[test]
    fn activity_count_filters_to_last_day_and_visible_projects() {
        let pool = crate::db::open_memory().expect("test db");
        let (first_project, second_project) = {
            let conn = pool.write().unwrap();
            let first = queries::create_project(
                &conn,
                &CreateProject {
                    conventions: None,
                    name: "First".into(),
                    identifier: "FIRST".into(),
                    description: String::new(),
                    emoji: None,
                    lead_user_id: None,
                },
            )
            .unwrap();
            let second = queries::create_project(
                &conn,
                &CreateProject {
                    conventions: None,
                    name: "Second".into(),
                    identifier: "SECND".into(),
                    description: String::new(),
                    emoji: None,
                    lead_user_id: None,
                },
            )
            .unwrap();

            // Exclude setup activity so the fresh issue rows below are the
            // only events inside the rolling 24-hour window.
            conn.execute("UPDATE audit_log SET ts = datetime('now', '-25 hours')", [])
                .unwrap();
            let issue = queries::create_issue(&conn, &new_issue(first.id, "Fresh first")).unwrap();
            queries::update_issue(
                &conn,
                issue.id,
                &UpdateIssue {
                    title: Some("Renamed first".into()),
                    description: Some("Changed too".into()),
                    ..Default::default()
                },
            )
            .unwrap();
            queries::create_issue(&conn, &new_issue(second.id, "Fresh second one")).unwrap();
            queries::create_issue(&conn, &new_issue(second.id, "Fresh second two")).unwrap();
            (first.id, second.id)
        };

        let conn = pool.read().unwrap();
        assert_eq!(activity_count(&conn, None).unwrap(), 4);
        assert_eq!(
            activity_count(&conn, Some(&HashSet::from([first_project]))).unwrap(),
            2
        );
        assert_eq!(
            activity_count(&conn, Some(&HashSet::from([second_project]))).unwrap(),
            2
        );
        assert_eq!(activity_count(&conn, Some(&HashSet::new())).unwrap(), 0);
    }

    // ── Capture: per-field diffs ─────────────────────────

    #[test]
    fn issue_create_is_audited() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        let issue = queries::create_issue(&conn, &new_issue(pid, "First")).unwrap();
        drop(conn);

        let feed = issue_feed(&pool, issue.id);
        let create = feed.iter().find(|a| a.action == "create").unwrap();
        assert_eq!(create.entity_type, "issue");
        assert_eq!(create.entity_label.as_deref(), Some("AUD-1"));
        assert_eq!(create.new_value.as_deref(), Some("First"));
        assert_eq!(create.project_id, Some(pid));
    }

    #[test]
    fn issue_update_writes_one_row_per_changed_field() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        let issue = queries::create_issue(&conn, &new_issue(pid, "Original")).unwrap();

        queries::update_issue(
            &conn,
            issue.id,
            &UpdateIssue {
                title: Some("Renamed".into()),
                status: Some(Status::Active),
                priority: Some(Priority::High),
                ..Default::default()
            },
        )
        .unwrap();
        drop(conn);

        let feed = issue_feed(&pool, issue.id);
        let updates: Vec<&Activity> = feed.iter().filter(|a| a.action == "update").collect();
        assert_eq!(updates.len(), 3, "one row per changed field: {updates:#?}");

        let status = updates
            .iter()
            .find(|a| a.field.as_deref() == Some("status"))
            .unwrap();
        assert_eq!(status.old_value.as_deref(), Some("backlog"));
        assert_eq!(status.new_value.as_deref(), Some("active"));

        let title = updates
            .iter()
            .find(|a| a.field.as_deref() == Some("title"))
            .unwrap();
        assert_eq!(title.old_value.as_deref(), Some("Original"));
        assert_eq!(title.new_value.as_deref(), Some("Renamed"));
    }

    #[test]
    fn unchanged_fields_produce_no_rows() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        let issue = queries::create_issue(&conn, &new_issue(pid, "Same")).unwrap();

        queries::update_issue(
            &conn,
            issue.id,
            &UpdateIssue {
                title: Some("Same".into()),
                ..Default::default()
            },
        )
        .unwrap();
        drop(conn);

        let feed = issue_feed(&pool, issue.id);
        assert!(
            feed.iter().all(|a| a.action != "update"),
            "no-op update must not audit: {feed:#?}"
        );
    }

    #[test]
    fn module_change_records_names_not_ids() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        let module = queries::create_module(
            &conn,
            &CreateModule {
                project_id: pid,
                name: "Web UI".into(),
                description: String::new(),
                status: "active".into(),
                emoji: None,
            },
        )
        .unwrap();
        let issue = queries::create_issue(&conn, &new_issue(pid, "I")).unwrap();

        queries::update_issue(
            &conn,
            issue.id,
            &UpdateIssue {
                module_id: Some(Some(module.id)),
                ..Default::default()
            },
        )
        .unwrap();
        drop(conn);

        let feed = issue_feed(&pool, issue.id);
        let row = feed
            .iter()
            .find(|a| a.field.as_deref() == Some("module"))
            .unwrap();
        assert_eq!(row.old_value, None);
        assert_eq!(row.new_value.as_deref(), Some("Web UI"));
    }

    #[test]
    fn issue_delete_snapshots_label_and_title() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        let issue = queries::create_issue(&conn, &new_issue(pid, "Doomed")).unwrap();
        queries::delete_issue(&conn, issue.id).unwrap();
        drop(conn);

        let feed = issue_feed(&pool, issue.id);
        let del = feed
            .iter()
            // LIF-438: a delete is now a tombstone, audited as 'deleted'.
            // 'delete' is reserved for a physical row removal (the retention
            // purge, or a project delete cascading through the foreign keys).
            .find(|a| a.action == "delete" && a.entity_type == "issue")
            .unwrap();
        assert_eq!(del.entity_label.as_deref(), Some("AUD-1"));
        assert_eq!(del.old_value.as_deref(), Some("Doomed"));
    }

    // ── Capture: children land in the parent feed ────────

    #[test]
    fn comment_and_labels_appear_in_issue_feed() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        let user_id = seed_user(&conn, "carol", false);
        let issue = queries::create_issue(&conn, &new_issue(pid, "Busy")).unwrap();
        queries::comments::create_comment(
            &conn,
            queries::comments::CommentParent::Issue(issue.id),
            user_id,
            "hello world",
        )
        .unwrap();
        queries::create_label(
            &conn,
            &CreateLabel {
                project_id: pid,
                name: "bug".into(),
                color: "#6B7280".into(),
            },
        )
        .unwrap();
        queries::update_issue(
            &conn,
            issue.id,
            &UpdateIssue {
                labels: Some(vec!["bug".into()]),
                ..Default::default()
            },
        )
        .unwrap();
        drop(conn);

        let feed = issue_feed(&pool, issue.id);
        let comment = feed
            .iter()
            .find(|a| a.entity_type == "comment" && a.action == "create")
            .expect("comment create in issue feed");
        assert_eq!(comment.new_value.as_deref(), Some("hello world"));
        assert_eq!(comment.entity_label.as_deref(), Some("AUD-1"));

        let attach = feed
            .iter()
            .find(|a| a.action == "attach")
            .expect("label attach in issue feed");
        assert_eq!(attach.new_value.as_deref(), Some("bug"));
    }

    #[test]
    fn relation_link_records_target_identifier() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        let a = queries::create_issue(&conn, &new_issue(pid, "A")).unwrap();
        let b = queries::create_issue(&conn, &new_issue(pid, "B")).unwrap();
        queries::link_issues(&conn, a.id, b.id, "blocks").unwrap();
        queries::unlink_issues(&conn, a.id, b.id).unwrap();
        drop(conn);

        let feed = issue_feed(&pool, a.id);
        let link = feed.iter().find(|x| x.action == "link").unwrap();
        assert_eq!(link.field.as_deref(), Some("blocks"));
        assert_eq!(link.new_value.as_deref(), Some("AUD-2"));
        let unlink = feed.iter().find(|x| x.action == "unlink").unwrap();
        assert_eq!(unlink.old_value.as_deref(), Some("AUD-2"));
    }

    // ── Capture: pages ───────────────────────────────────

    #[test]
    fn page_edits_are_audited_with_doc_identifier() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        let page = queries::create_page(
            &conn,
            &CreatePage {
                project_id: Some(pid),
                title: "Notes".into(),
                ..Default::default()
            },
        )
        .unwrap();
        queries::update_page(
            &conn,
            page.id,
            &UpdatePage {
                content: Some("# new content".into()),
                ..Default::default()
            },
        )
        .unwrap();
        drop(conn);

        let conn = pool.read().unwrap();
        let feed = list_activity(&conn, ActivityScope::Page(page.id), None, None)
            .unwrap()
            .items;
        let edit = feed
            .iter()
            .find(|a| a.field.as_deref() == Some("content_diff"))
            .unwrap();
        assert_eq!(edit.entity_label.as_deref(), Some("AUD-DOC-1"));
        assert_eq!(edit.old_value, None);
        assert_eq!(
            edit.new_value.as_deref(),
            Some("@@ -0,0 +1 @@\n+# new content\n\\ No newline at end of file\n")
        );
    }

    /// LIF-486: an edit to a long page stores the changed hunk, not both
    /// bodies, and leaves no full-content row behind.
    #[test]
    fn page_content_edits_are_stored_as_line_diffs() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        let body: String = (1..=500)
            .map(|n| format!("paragraph {n}\n"))
            .collect::<Vec<_>>()
            .concat();
        let page = queries::create_page(
            &conn,
            &CreatePage {
                project_id: Some(pid),
                title: "Long".into(),
                content: body,
                ..Default::default()
            },
        )
        .unwrap();
        for (round, line) in [(1, "paragraph 10\n"), (2, "paragraph 400\n")] {
            let current = queries::get_page(&conn, page.id).unwrap().content;
            queries::update_page(
                &conn,
                page.id,
                &UpdatePage {
                    content: Some(current.replace(line, &format!("edited {round}\n"))),
                    title: Some(format!("Long {round}")),
                    ..Default::default()
                },
            )
            .unwrap();
        }

        let full: i64 = conn
            .query_row(
                "SELECT count(*) FROM audit_log WHERE entity_type = 'page' AND field = 'content'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(full, 0);
        drop(conn);

        let conn = pool.read().unwrap();
        let feed = list_activity(&conn, ActivityScope::Page(page.id), None, None)
            .unwrap()
            .items;
        let diffs: Vec<&str> = feed
            .iter()
            .filter(|a| a.field.as_deref() == Some("content_diff"))
            .map(|a| a.new_value.as_deref().unwrap())
            .collect();
        assert_eq!(diffs.len(), 2);
        // Newest first.
        assert!(diffs[0].contains("-paragraph 400\n+edited 2\n"));
        assert!(diffs[1].contains("-paragraph 10\n+edited 1\n"));
        assert!(diffs.iter().all(|diff| diff.len() < 300), "{diffs:?}");
        // Other fields in the same write keep their plain old/new shape.
        let title = feed
            .iter()
            .find(|a| a.field.as_deref() == Some("title"))
            .unwrap();
        assert_eq!(title.old_value.as_deref(), Some("Long 1"));
        assert_eq!(title.new_value.as_deref(), Some("Long 2"));
    }

    /// A writer that bypasses `update_page` (raw SQL) is still audited, in
    /// the full-content shape the readers keep supporting.
    #[test]
    fn a_raw_sql_content_update_keeps_the_full_values() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        let page = queries::create_page(
            &conn,
            &CreatePage {
                project_id: Some(pid),
                title: "Raw".into(),
                content: "before".into(),
                ..Default::default()
            },
        )
        .unwrap();
        conn.execute(
            "UPDATE pages SET content = 'after' WHERE id = ?1",
            [page.id],
        )
        .unwrap();
        drop(conn);

        let conn = pool.read().unwrap();
        let feed = list_activity(&conn, ActivityScope::Page(page.id), None, None)
            .unwrap()
            .items;
        let edit = feed
            .iter()
            .find(|a| a.field.as_deref() == Some("content"))
            .unwrap();
        assert_eq!(edit.old_value.as_deref(), Some("before"));
        assert_eq!(edit.new_value.as_deref(), Some("after"));
    }

    // ── Attribution ──────────────────────────────────────

    #[test]
    fn stamped_actor_is_attributed_and_joined() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        let bot_id = seed_user(&conn, "opencode-blake", true);

        crate::actor::stamp(
            &conn,
            &ActorCtx {
                user_id: Some(bot_id),
                transport: Transport::Mcp,
            },
        );
        let issue = queries::create_issue(&conn, &new_issue(pid, "By bot")).unwrap();
        drop(conn);

        let feed = issue_feed(&pool, issue.id);
        let create = feed.iter().find(|a| a.action == "create").unwrap();
        assert_eq!(create.actor_user_id, Some(bot_id));
        assert_eq!(create.actor_username.as_deref(), Some("opencode-blake"));
        assert!(create.actor_is_bot);
        assert_eq!(create.transport, "mcp");
    }

    #[test]
    fn unstamped_writes_attribute_to_system() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        let issue = queries::create_issue(&conn, &new_issue(pid, "Anon")).unwrap();
        drop(conn);

        let feed = issue_feed(&pool, issue.id);
        let create = feed.iter().find(|a| a.action == "create").unwrap();
        assert_eq!(create.actor_user_id, None);
        assert_eq!(create.transport, "system");
        assert!(!create.actor_is_bot);
    }

    #[tokio::test]
    async fn task_local_scope_flows_through_pool_write() {
        let (pool, pid) = seeded();
        let user_id = {
            let conn = pool.write().unwrap();
            seed_user(&conn, "dave", false)
        };

        // The full production path: actor scoped on the task, stamped by
        // DbPool::write() with no manual intervention.
        let issue = crate::actor::scope(
            ActorCtx {
                user_id: Some(user_id),
                transport: Transport::Web,
            },
            async {
                let conn = pool.write().unwrap();
                queries::create_issue(&conn, &new_issue(pid, "Via web")).unwrap()
            },
        )
        .await;

        let feed = issue_feed(&pool, issue.id);
        let create = feed.iter().find(|a| a.action == "create").unwrap();
        assert_eq!(create.actor_user_id, Some(user_id));
        assert_eq!(create.transport, "web");
        assert_eq!(create.actor_username.as_deref(), Some("dave"));
    }

    #[test]
    fn deleted_actor_degrades_gracefully() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        let uid = seed_user(&conn, "fleeting", false);
        crate::actor::stamp(
            &conn,
            &ActorCtx {
                user_id: Some(uid),
                transport: Transport::Api,
            },
        );
        let issue = queries::create_issue(&conn, &new_issue(pid, "Orphan")).unwrap();
        conn.execute("DELETE FROM users WHERE id = ?1", [uid])
            .unwrap();
        drop(conn);

        let feed = issue_feed(&pool, issue.id);
        let create = feed.iter().find(|a| a.action == "create").unwrap();
        assert_eq!(create.actor_user_id, Some(uid), "id survives user deletion");
        assert_eq!(create.actor_username, None, "join degrades to None");
    }

    // ── Transactionality ─────────────────────────────────

    #[test]
    fn rolled_back_writes_audit_nothing() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();

        let result: Result<(), crate::error::LificError> =
            queries::savepoint(&conn, "audit_rb_test", || {
                queries::create_issue(&conn, &new_issue(pid, "Ghost"))?;
                Err(crate::error::LificError::BadRequest("abort".into()))
            });
        assert!(result.is_err());
        drop(conn);

        let conn = pool.read().unwrap();
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM audit_log WHERE entity_type = 'issue' AND new_value = 'Ghost'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 0, "rolled-back create must not be audited");
    }

    // ── Read surface ─────────────────────────────────────

    #[test]
    fn project_feed_spans_entities_and_pages_through_results() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        for i in 0..5 {
            queries::create_issue(&conn, &new_issue(pid, &format!("Issue {i}"))).unwrap();
        }
        queries::create_module(
            &conn,
            &CreateModule {
                project_id: pid,
                name: "M".into(),
                description: String::new(),
                status: "active".into(),
                emoji: None,
            },
        )
        .unwrap();
        drop(conn);

        let conn = pool.read().unwrap();
        // Full feed: project create + 5 issue creates + module create = 7
        let all = list_activity(&conn, ActivityScope::Project(pid), Some(100), None).unwrap();
        assert_eq!(all.items.len(), 7);
        assert!(!all.has_more);
        assert!(all.items.iter().any(|a| a.entity_type == "module"));
        assert!(all.items.iter().any(|a| a.entity_type == "project"));

        // Newest-first ordering.
        assert!(all.items.windows(2).all(|w| w[0].id > w[1].id));

        // Paging: 3 + has_more, then offset to the tail.
        let first = list_activity(&conn, ActivityScope::Project(pid), Some(3), None).unwrap();
        assert_eq!(first.items.len(), 3);
        assert!(first.has_more);
        let rest = list_activity(&conn, ActivityScope::Project(pid), Some(10), Some(3)).unwrap();
        assert_eq!(rest.items.len(), 4);
        assert!(!rest.has_more);
        assert!(first.items.last().unwrap().id > rest.items.first().unwrap().id);
    }

    #[test]
    fn actor_stats_rollup_counts_ranks_and_transports() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        let alice = seed_user(&conn, "alice", false);
        let bot = seed_user(&conn, "opencode-alice", true);

        crate::actor::stamp(
            &conn,
            &ActorCtx {
                user_id: Some(alice),
                transport: Transport::Web,
            },
        );
        queries::create_issue(&conn, &new_issue(pid, "a1")).unwrap();
        queries::create_issue(&conn, &new_issue(pid, "a2")).unwrap();

        crate::actor::stamp(
            &conn,
            &ActorCtx {
                user_id: Some(bot),
                transport: Transport::Mcp,
            },
        );
        queries::create_issue(&conn, &new_issue(pid, "b1")).unwrap();
        queries::create_issue(&conn, &new_issue(pid, "b2")).unwrap();
        queries::create_issue(&conn, &new_issue(pid, "b3")).unwrap();
        drop(conn);

        let conn = pool.read().unwrap();
        let stats = actor_stats(&conn, pid, &ActivityAccess::default()).unwrap();
        // bot (3) > alice (2) > system (1: the project create itself)
        assert_eq!(stats.len(), 3, "{stats:#?}");
        assert_eq!(stats[0].username.as_deref(), Some("opencode-alice"));
        assert_eq!(stats[0].actions, 3);
        assert!(stats[0].is_bot);
        assert_eq!(stats[0].top_transport, "mcp");
        assert_eq!(stats[1].username.as_deref(), Some("alice"));
        assert_eq!(stats[1].actions, 2);
        assert_eq!(stats[1].top_transport, "web");
        assert_eq!(stats[2].actor_user_id, None, "system bucket last");
        assert_eq!(stats[2].top_transport, "system");
    }

    /// LIF-630: the actor filter runs before paging, so an actor whose rows
    /// all sit past the first page is still found, and paging agrees with the
    /// actor's count.
    #[test]
    fn an_actor_filter_pages_through_only_that_actors_history() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        let early = seed_user(&conn, "early", false);
        let busy = seed_user(&conn, "busy", false);
        for (user, count) in [(early, 7), (busy, 60)] {
            crate::actor::stamp(
                &conn,
                &ActorCtx {
                    user_id: Some(user),
                    transport: Transport::Web,
                },
            );
            for i in 0..count {
                queries::create_issue(&conn, &new_issue(pid, &format!("{user} {i}"))).unwrap();
            }
        }
        let read = |actor, limit, offset| {
            list_activity(
                &conn,
                ActivityScope::ProjectActor {
                    project: pid,
                    actor,
                },
                Some(limit),
                Some(offset),
            )
            .unwrap()
        };
        let newest = list_activity(&conn, ActivityScope::Project(pid), Some(50), None).unwrap();
        assert!(newest.items.iter().all(|a| a.actor_user_id == Some(busy)));

        let first = read(Some(early), 5, 0);
        let second = read(Some(early), 5, 5);
        assert_eq!((first.items.len(), first.has_more), (5, true));
        assert_eq!((second.items.len(), second.has_more), (2, false));
        let ids: HashSet<i64> = first
            .items
            .iter()
            .chain(&second.items)
            .map(|a| a.id)
            .collect();
        assert_eq!(ids.len(), 7);

        let system = read(None, 50, 0);
        assert_eq!(system.items.len(), 1, "the unattributed project create");
        assert_eq!(system.items[0].actor_user_id, None);

        for stat in actor_stats(&conn, pid, &ActivityAccess::default()).unwrap() {
            let feed = read(stat.actor_user_id, 200, 0);
            assert_eq!(feed.items.len() as i64, stat.actions, "{stat:?}");
        }
    }

    #[test]
    fn rows_name_their_record_step_and_check() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        let issue = queries::create_issue(&conn, &new_issue(pid, "Retry safely")).unwrap();
        conn.execute_batch(&format!(
            "INSERT INTO plans (project_id, sequence, title) VALUES ({pid}, 1, 'The plan');
             INSERT INTO plan_steps (plan_id, title) VALUES (1, 'Kept step'), (1, 'Dropped step');
             DELETE FROM plan_steps WHERE title = 'Dropped step';
             INSERT INTO milestones (project_id, sequence, title) VALUES ({pid}, 1, 'Pilot');
             INSERT INTO milestone_checks (milestone_id, number, title) VALUES (1, 1, 'Replay it');
             INSERT INTO milestone_check_results (check_id, result) VALUES (1, 'failed');
             INSERT INTO milestone_plans (milestone_id, plan_id) VALUES (1, 1);"
        ))
        .unwrap();
        let feed = list_activity(&conn, ActivityScope::Project(pid), Some(50), None)
            .unwrap()
            .items;
        let row = |entity: &str, action: &str| {
            feed.iter()
                .find(|a| a.entity_type == entity && a.action == action)
                .unwrap()
        };
        assert_eq!(
            row("issue", "create").entity_title.as_deref(),
            Some("Retry safely")
        );
        let dropped = row("plan_step", "delete");
        assert_eq!(dropped.entity_title.as_deref(), Some("The plan"));
        assert_eq!(
            (dropped.part_title.as_deref(), dropped.plan_id),
            (None, Some(1))
        );
        assert!(
            feed.iter()
                .any(|a| a.entity_type == "plan_step"
                    && a.part_title.as_deref() == Some("Kept step"))
        );
        assert_eq!(row("milestone", "attach").field.as_deref(), Some("plan"));
        assert_eq!(row("milestone", "attach").plan_id, Some(1));
        let failed = row("milestone", "update");
        assert_eq!(failed.entity_title.as_deref(), Some("Pilot"));
        assert_eq!(failed.part_title.as_deref(), Some("Replay it"));

        queries::delete_issue(&conn, issue.id).unwrap();
        let gone = list_activity(&conn, ActivityScope::Issue(issue.id), None, None).unwrap();
        assert!(gone.items.iter().all(|a| a.entity_title.is_none()));
    }

    /// An issue that moved into a project the reader cannot open keeps its
    /// old rows here, without the title it has now.
    #[test]
    fn titles_stay_out_of_reach_with_the_issue_they_name() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        let issue = queries::create_issue(&conn, &new_issue(pid, "Before")).unwrap();
        conn.execute_batch(
            "INSERT INTO projects (name, identifier) VALUES ('Private', 'PRV');
             UPDATE issues SET project_id = (SELECT id FROM projects WHERE identifier = 'PRV'),
                               title = 'Now private';",
        )
        .unwrap();
        let read = |access: &ActivityAccess| {
            list_activity_for(
                &conn,
                ActivityScope::Project(pid),
                access,
                ActivityStart::Newest,
                None,
                None,
            )
            .unwrap()
            .items
            .into_iter()
            .find(|a| a.entity_type == "issue" && a.action == "create")
            .unwrap()
        };
        let limited = read(&ActivityAccess {
            readable: Some(HashSet::from([pid])),
            members_of: None,
        });
        assert_eq!((limited.issue_id, limited.entity_title), (None, None));
        let whole = read(&ActivityAccess::default());
        assert_eq!(whole.issue_id, Some(issue.id));
        assert_eq!(whole.entity_title.as_deref(), Some("Now private"));
    }

    /// GitHub #122: two people's agents share the display name "Claude Code";
    /// the feed and the actor rollup carry each one's owner to tell them
    /// apart, and keep the raw account names as they were.
    #[test]
    fn same_named_agents_carry_their_owners() {
        let (pool, pid) = seeded();
        let conn = pool.write().unwrap();
        let issue = queries::create_issue(&conn, &new_issue(pid, "Shared")).unwrap();
        let mut agents = Vec::new();
        for owner in ["alice", "bob"] {
            let owner_id = seed_user(&conn, owner, false);
            let bot =
                queries::users::ensure_bot(&conn, owner_id, "claude-code", "Claude Code").unwrap();
            crate::actor::stamp(
                &conn,
                &ActorCtx {
                    user_id: Some(bot.id),
                    transport: Transport::Api,
                },
            );
            queries::comments::create_comment(
                &conn,
                queries::comments::CommentParent::Issue(issue.id),
                bot.id,
                &format!("from {owner}"),
            )
            .unwrap();
            agents.push(bot.id);
        }
        drop(conn);

        let feed = issue_feed(&pool, issue.id);
        for (bot_id, owner, bot_username) in [
            (agents[0], "alice", "claude-code-alice"),
            (agents[1], "bob", "claude-code-bob"),
        ] {
            let row = feed
                .iter()
                .find(|a| a.entity_type == "comment" && a.actor_user_id == Some(bot_id))
                .expect("agent comment in feed");
            assert_eq!(row.actor_display_name.as_deref(), Some("Claude Code"));
            assert_eq!(row.actor_username.as_deref(), Some(bot_username));
            assert_eq!(row.actor_owner_username.as_deref(), Some(owner));
        }
        let system = feed.iter().find(|a| a.actor_user_id.is_none()).unwrap();
        assert_eq!(
            system.actor_owner_username, None,
            "no owner without an agent"
        );

        let conn = pool.read().unwrap();
        let stats = actor_stats(&conn, pid, &ActivityAccess::default()).unwrap();
        let owners: Vec<_> = stats
            .iter()
            .filter(|s| s.is_bot)
            .map(|s| s.owner_username.as_deref())
            .collect();
        assert_eq!(owners.len(), 2, "{stats:#?}");
        assert!(owners.contains(&Some("alice")) && owners.contains(&Some("bob")));
    }
}

#[cfg(test)]
mod since_tests {
    //! LIF-482: `since` cursors on the activity feed.

    use super::*;
    use crate::db::models::*;
    use crate::db::queries;

    fn project(conn: &Connection) -> i64 {
        queries::create_project(
            conn,
            &CreateProject {
                name: "Cursor".into(),
                identifier: "CUR".into(),
                ..Default::default()
            },
        )
        .unwrap()
        .id
    }

    fn issue(conn: &Connection, project_id: i64, title: &str) -> Issue {
        queries::create_issue(
            conn,
            &CreateIssue {
                project_id,
                title: title.into(),
                ..Default::default()
            },
        )
        .unwrap()
    }

    #[test]
    fn a_cursor_returns_only_later_entries_oldest_first() {
        let pool = crate::db::open_memory().expect("test db");
        let conn = pool.write().unwrap();
        let pid = project(&conn);
        let first = issue(&conn, pid, "Before one");
        issue(&conn, pid, "Before two");
        // Audit timestamps have one-second resolution, so push the first batch
        // an hour back rather than sleeping across a second boundary.
        conn.execute("UPDATE audit_log SET ts = datetime('now', '-2 hours')", [])
            .unwrap();
        let cursor: String = conn
            .query_row("SELECT datetime('now', '-1 hour')", [], |row| row.get(0))
            .unwrap();

        issue(&conn, pid, "After one");
        queries::update_issue(
            &conn,
            first.id,
            &UpdateIssue {
                status: Some(Status::Active),
                ..Default::default()
            },
        )
        .unwrap();
        issue(&conn, pid, "After two");

        let feed = list_activity_since(
            &conn,
            ActivityScope::Project(pid),
            Some(&cursor),
            Some(50),
            None,
        )
        .unwrap();
        let summary: Vec<(String, Option<String>)> = feed
            .items
            .iter()
            .map(|entry| (entry.action.clone(), entry.new_value.clone()))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("create".to_string(), Some("After one".to_string())),
                ("update".to_string(), Some("active".to_string())),
                ("create".to_string(), Some("After two".to_string())),
            ]
        );
        assert!(feed.items.iter().all(|entry| entry.ts > cursor));
        assert!(!feed.has_more);

        // Paging still works, forward through the same ascending order.
        let head = list_activity_since(
            &conn,
            ActivityScope::Project(pid),
            Some(&cursor),
            Some(2),
            None,
        )
        .unwrap();
        assert_eq!(head.items.len(), 2);
        assert!(head.has_more);
        let tail = list_activity_since(
            &conn,
            ActivityScope::Project(pid),
            Some(&cursor),
            Some(2),
            Some(2),
        )
        .unwrap();
        assert_eq!(tail.items.len(), 1);
        assert_eq!(tail.items[0].new_value.as_deref(), Some("After two"));
        assert!(!tail.has_more);

        // Without a cursor the feed is newest-first, unchanged.
        let all = list_activity(&conn, ActivityScope::Project(pid), Some(50), None).unwrap();
        assert!(all.items.windows(2).all(|pair| pair[0].id > pair[1].id));
        assert_eq!(all.items.len(), 6, "project + 4 creates + 1 status update");
    }

    #[test]
    fn a_cursor_equal_to_an_entry_timestamp_excludes_it() {
        let pool = crate::db::open_memory().expect("test db");
        let conn = pool.write().unwrap();
        let pid = project(&conn);
        conn.execute("UPDATE audit_log SET ts = '2026-06-01 12:00:00'", [])
            .unwrap();
        let feed = list_activity_since(
            &conn,
            ActivityScope::Project(pid),
            Some("2026-06-01 12:00:00"),
            None,
            None,
        )
        .unwrap();
        assert!(feed.items.is_empty(), "strictly after: {:?}", feed.items);
    }

    #[test]
    fn cursors_normalize_to_the_stored_utc_form() {
        for (input, expected) in [
            ("2026-06-01", "2026-06-01 00:00:00"),
            ("2026-06-01T14:30", "2026-06-01 14:30:00"),
            ("2026-06-01 14:30:05", "2026-06-01 14:30:05"),
            ("2026-06-01T14:30:05.900", "2026-06-01 14:30:05"),
            ("2026-06-01T14:30:05Z", "2026-06-01 14:30:05"),
            ("2026-06-01T09:30:05-05:00", "2026-06-01 14:30:05"),
            ("2026-06-02T01:00:00+02:00", "2026-06-01 23:00:00"),
        ] {
            assert_eq!(normalize_since(input).unwrap(), expected, "{input}");
        }
        for input in ["", "yesterday", "2026-13-01", "06/01/2026"] {
            assert!(
                normalize_since(input).is_err(),
                "{input} should be rejected"
            );
        }
    }
}
