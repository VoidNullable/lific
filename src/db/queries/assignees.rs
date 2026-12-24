//! LIF-147: who an issue is for.
//!
//! See migration 058 for the three states (unassigned, human, named people)
//! and how they are stored. The rules that live here rather than in SQL:
//!
//! * only active human accounts can be named; bots never can, because
//!   unassigned already means "any agent";
//! * a named person must be able to see the issue's project;
//! * `human` and names are exclusive in one request;
//! * a write replaces the whole set, touching only rows that change, so the
//!   audit log records exactly what was added and removed.

use std::collections::{BTreeSet, HashMap};

use rusqlite::{Connection, OptionalExtension, params};

use crate::db::models::IssueAssignee;
use crate::error::LificError;

/// The reserved name that marks an issue for any person.
pub const HUMAN: &str = "human";

/// An issue's assignment as read from the table.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Assignment {
    pub needs_human: bool,
    pub assignees: Vec<IssueAssignee>,
}

/// What a write asks for, after names are resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    Unassigned,
    Human,
    People(BTreeSet<i64>),
}

const SELECT: &str = "SELECT a.issue_id, a.user_id, u.username, u.display_name
       FROM issue_assignees a
       LEFT JOIN users u ON u.id = a.user_id";

fn push_row(assignment: &mut Assignment, user: Option<(i64, String, Option<String>)>) {
    assignment.needs_human = true;
    if let Some((user_id, username, display_name)) = user {
        assignment.assignees.push(IssueAssignee {
            user_id,
            username,
            display_name: display_name.filter(|name| !name.is_empty()),
        });
    }
}

type Row = (i64, Option<(i64, String, Option<String>)>);

fn read_row(row: &rusqlite::Row) -> rusqlite::Result<Row> {
    let issue_id: i64 = row.get(0)?;
    let user_id: Option<i64> = row.get(1)?;
    let user = match user_id {
        Some(id) => Some((
            id,
            row.get::<_, String>(2)?,
            row.get::<_, Option<String>>(3)?,
        )),
        None => None,
    };
    Ok((issue_id, user))
}

/// One issue's assignment.
pub fn assignment(conn: &Connection, issue_id: i64) -> Result<Assignment, LificError> {
    let mut stmt = conn.prepare_cached(&format!(
        "{SELECT} WHERE a.issue_id = ?1 ORDER BY u.username"
    ))?;
    let mut out = Assignment::default();
    for row in stmt.query_map(params![issue_id], read_row)? {
        push_row(&mut out, row?.1);
    }
    Ok(out)
}

/// Assignments for many issues in one round trip. Unassigned issues have no
/// entry.
pub fn assignments_by_issue(
    conn: &Connection,
    issue_ids: &[i64],
) -> Result<HashMap<i64, Assignment>, LificError> {
    let mut by_issue: HashMap<i64, Assignment> = HashMap::new();
    if issue_ids.is_empty() {
        return Ok(by_issue);
    }
    let mut stmt = conn.prepare_cached(&format!(
        "{SELECT} WHERE a.issue_id IN (SELECT value FROM json_each(?1)) ORDER BY u.username"
    ))?;
    for row in stmt.query_map([super::json_ids(issue_ids)], read_row)? {
        let (issue_id, user) = row?;
        push_row(by_issue.entry(issue_id).or_default(), user);
    }
    Ok(by_issue)
}

/// Whether `user_id` belongs to `project_id` (see
/// [`crate::authz::BELONGS_TO_PROJECT_SQL`]).
fn can_see_project(conn: &Connection, user_id: i64, project_id: i64) -> Result<bool, LificError> {
    Ok(conn.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM users u WHERE u.id = :user_id AND {})",
            crate::authz::BELONGS_TO_PROJECT_SQL
        ),
        rusqlite::named_params! { ":user_id": user_id, ":project_id": project_id },
        |row| row.get(0),
    )?)
}

/// LIF-487: unassign every named person who cannot see `project_id`, the
/// project an issue is moving into, and return their usernames. A "human"
/// marker names no one and stays.
pub fn drop_non_members(
    conn: &Connection,
    issue_id: i64,
    project_id: i64,
) -> Result<Vec<String>, LificError> {
    let mut dropped = Vec::new();
    for person in assignment(conn, issue_id)?.assignees {
        if !can_see_project(conn, person.user_id, project_id)? {
            conn.execute(
                "DELETE FROM issue_assignees WHERE issue_id = ?1 AND user_id = ?2",
                params![issue_id, person.user_id],
            )?;
            dropped.push(person.username);
        }
    }
    Ok(dropped)
}

/// An active human account that can see the project, by username.
fn resolve_person(conn: &Connection, name: &str, project_id: i64) -> Result<i64, LificError> {
    let name = name.trim().trim_start_matches('@');
    let found: Option<(i64, String, bool)> = conn
        .query_row(
            "SELECT id, username, is_bot FROM users
              WHERE username = ?1 COLLATE NOCASE AND is_active = 1",
            params![name],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let (id, username, is_bot) =
        found.ok_or_else(|| LificError::BadRequest(format!("no active user named '{name}'")))?;
    if is_bot {
        return Err(LificError::BadRequest(format!(
            "@{username} is an agent account; only people can be assigned. Leave the issue unassigned for agents"
        )));
    }
    if !can_see_project(conn, id, project_id)? {
        return Err(LificError::BadRequest(format!(
            "@{username} is not a member of this project"
        )));
    }
    Ok(id)
}

fn parse_target(
    conn: &Connection,
    names: &[String],
    project_id: i64,
) -> Result<Target, LificError> {
    let names: Vec<&str> = names
        .iter()
        .map(|name| name.trim())
        .filter(|name| !name.is_empty())
        .collect();
    let human = names.iter().any(|name| name.eq_ignore_ascii_case(HUMAN));
    match (human, names.len()) {
        (_, 0) => Ok(Target::Unassigned),
        (true, 1) => Ok(Target::Human),
        (true, _) => Err(LificError::BadRequest(
            "assign either \"human\" (any person) or usernames, not both".into(),
        )),
        (false, _) => names
            .iter()
            .map(|name| resolve_person(conn, name, project_id))
            .collect::<Result<BTreeSet<_>, _>>()
            .map(Target::People),
    }
}

/// Replace an issue's assignment. `names` is `[]` (unassigned), `["human"]`
/// or usernames; `me` must already be resolved. Only changed rows are
/// written, so re-sending the current assignment is a no-op that neither
/// bumps the issue's seq nor writes an audit entry.
pub fn set_assignment(
    conn: &Connection,
    issue_id: i64,
    project_id: i64,
    names: &[String],
    created_by: Option<i64>,
) -> Result<(), LificError> {
    let target = parse_target(conn, names, project_id)?;
    let current = assignment(conn, issue_id)?;
    let current_people: BTreeSet<i64> = current.assignees.iter().map(|a| a.user_id).collect();
    let current_human = current.needs_human && current_people.is_empty();

    let (want_human, want_people) = match target {
        Target::Unassigned => (false, BTreeSet::new()),
        Target::Human => (true, BTreeSet::new()),
        Target::People(people) => (false, people),
    };
    if current_human && !want_human {
        conn.execute(
            "DELETE FROM issue_assignees WHERE issue_id = ?1 AND user_id IS NULL",
            params![issue_id],
        )?;
    }
    for gone in current_people.difference(&want_people) {
        conn.execute(
            "DELETE FROM issue_assignees WHERE issue_id = ?1 AND user_id = ?2",
            params![issue_id, gone],
        )?;
    }
    if want_human && !current_human {
        conn.execute(
            "INSERT INTO issue_assignees (issue_id, user_id, created_by) VALUES (?1, NULL, ?2)",
            params![issue_id, created_by],
        )?;
    }
    for added in want_people.difference(&current_people) {
        conn.execute(
            "INSERT INTO issue_assignees (issue_id, user_id, created_by) VALUES (?1, ?2, ?3)",
            params![issue_id, added, created_by],
        )?;
    }
    Ok(())
}

/// The account the current write is attributed to, as the audit log sees it.
pub fn actor(conn: &Connection) -> Option<i64> {
    conn.query_row("SELECT user_id FROM _actor_state WHERE id = 1", [], |row| {
        row.get(0)
    })
    .optional()
    .ok()
    .flatten()
    .flatten()
}

/// Replace `me` (any case, with or without `@`) with the caller's username.
/// A request that says `me` without a caller is refused rather than guessed.
pub fn resolve_me(names: &mut [String], caller: Option<&str>) -> Result<(), LificError> {
    for name in names.iter_mut() {
        if name
            .trim()
            .trim_start_matches('@')
            .eq_ignore_ascii_case("me")
        {
            *name = caller
                .ok_or_else(|| {
                    LificError::BadRequest(
                        "\"me\" needs a signed-in caller; pass a username".into(),
                    )
                })?
                .to_string();
        }
    }
    Ok(())
}

/// The SQL condition for a list filter value, with its bound parameter if
/// any. `alias` is the issues table alias; a user parameter is written as
/// `?{param_index}`.
pub fn filter_condition(
    conn: &Connection,
    value: &str,
    caller_user_id: Option<i64>,
    alias: &str,
    param_index: usize,
) -> Result<(String, Option<i64>), LificError> {
    let value = value.trim().trim_start_matches('@');
    // A set read once, not a lookup per issue: both indexes on `issue_id` are
    // partial, so each lookup would scan the table.
    let assigned = "(SELECT fa.issue_id FROM issue_assignees fa";
    if value.eq_ignore_ascii_case("none") {
        return Ok((format!("{alias}.id NOT IN {assigned})"), None));
    }
    if value.eq_ignore_ascii_case(HUMAN) {
        return Ok((format!("{alias}.id IN {assigned})"), None));
    }
    let user_id = if value.eq_ignore_ascii_case("me") {
        caller_user_id.ok_or_else(|| {
            LificError::BadRequest("assignee=me needs a signed-in caller; pass a username".into())
        })?
    } else {
        conn.query_row(
            "SELECT id FROM users WHERE username = ?1 COLLATE NOCASE",
            params![value],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| LificError::BadRequest(format!("no user named '{value}'")))?
    };
    Ok((
        format!("{alias}.id IN {assigned} WHERE fa.user_id = ?{param_index})"),
        Some(user_id),
    ))
}

/// Most issues returned per group by [`attention`], most urgent first.
pub const ATTENTION_LIMIT: i64 = 50;

/// LIF-506: open issues waiting on one person, in three groups. An issue
/// can appear in `waiting` and in one of the other two. Each group is ordered
/// by priority, then last update, then id, so the cap keeps the most urgent.
#[derive(Debug, Default, serde::Serialize)]
pub struct Attention {
    /// Issues that name this person.
    pub assigned: Vec<crate::db::models::Issue>,
    /// Issues marked for any person, naming no one.
    pub human: Vec<crate::db::models::Issue>,
    /// Issues with a user wait on this person.
    pub waiting: Vec<crate::db::models::Issue>,
    /// What hiding blocked issues left out. Absent when nothing was asked
    /// to be hidden.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hidden: Option<HiddenBlocked>,
}

/// Blocked issues left out of an [`Attention`], by the group they belong to.
/// Uncapped, so a count of them is exact. Says nothing about the blockers.
#[derive(Debug, Default, serde::Serialize)]
pub struct HiddenBlocked {
    pub assigned: Vec<HiddenIssue>,
    pub human: Vec<HiddenIssue>,
}

/// Enough for a client to keep its read state for an issue it cannot show.
#[derive(Debug, serde::Serialize)]
pub struct HiddenIssue {
    pub id: i64,
    pub updated_at: String,
}

/// LIF-506: see [`Attention`]. `visible` is the caller's project filter
/// (`None` = every project).
///
/// `hide_blocked` leaves out assigned and human issues held by another issue,
/// under the same rule as `workable` ([`super::issues::HAS_BLOCKER`]): every
/// project's blockers count, and a cancelled one still blocks. Date waits and
/// claims are not blockers here, and an issue with a wait on this person
/// always stays, because answering it is something they can do. Blocked rows
/// are dropped before [`ATTENTION_LIMIT`], so they never crowd out others.
pub fn attention(
    conn: &Connection,
    user_id: i64,
    visible: Option<&std::collections::HashSet<i64>>,
    hide_blocked: bool,
) -> Result<Attention, LificError> {
    let open = "i.deleted_at IS NULL AND i.status NOT IN ('done', 'cancelled')";
    let asked = "EXISTS (SELECT 1 FROM issue_waits w
                          WHERE w.issue_id = i.id AND w.kind = 'user' AND w.user_id = ?1)";
    let order = "CASE i.priority WHEN 'urgent' THEN 0 WHEN 'high' THEN 1 WHEN 'medium' THEN 2
                   WHEN 'low' THEN 3 ELSE 4 END, i.updated_at DESC, i.id DESC";
    let left_out = if hide_blocked {
        format!("({} AND NOT {asked})", super::issues::HAS_BLOCKER)
    } else {
        "0".to_string()
    };
    let groups = [
        format!(
            "SELECT i.id, i.project_id, i.updated_at, {left_out} FROM issues i
              WHERE {open} AND EXISTS (SELECT 1 FROM issue_assignees a
                                        WHERE a.issue_id = i.id AND a.user_id = ?1)
              ORDER BY {order}"
        ),
        format!(
            "SELECT i.id, i.project_id, i.updated_at, {left_out} FROM issues i
              WHERE {open} AND ?1 IS NOT NULL
                AND EXISTS (SELECT 1 FROM issue_assignees a
                             WHERE a.issue_id = i.id AND a.user_id IS NULL)
              ORDER BY {order}"
        ),
        format!(
            "SELECT i.id, i.project_id, i.updated_at, 0 FROM issues i
              WHERE {open} AND {asked}
              ORDER BY {order}"
        ),
    ];
    let mut out: [Vec<crate::db::models::Issue>; 3] = Default::default();
    let mut hidden: [Vec<HiddenIssue>; 3] = Default::default();
    for ((sql, slot), hidden) in groups.iter().zip(out.iter_mut()).zip(hidden.iter_mut()) {
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt
            .query_map(params![user_id], |row| {
                let issue = HiddenIssue {
                    id: row.get(0)?,
                    updated_at: row.get(2)?,
                };
                Ok((issue, row.get::<_, i64>(1)?, row.get::<_, bool>(3)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for (issue, project_id, left_out) in rows {
            if visible.is_some_and(|visible| !visible.contains(&project_id)) {
                continue;
            }
            if left_out {
                hidden.push(issue);
            } else if (slot.len() as i64) < ATTENTION_LIMIT {
                slot.push(super::get_issue(conn, issue.id)?);
            } else if !hide_blocked {
                break;
            }
        }
    }
    let [assigned, human, waiting] = out;
    let [hidden_assigned, hidden_human, _] = hidden;
    Ok(Attention {
        assigned,
        human,
        waiting,
        hidden: hide_blocked.then_some(HiddenBlocked {
            assigned: hidden_assigned,
            human: hidden_human,
        }),
    })
}

/// One line for messages and listings: `human`, `@alice, @bob`, or `None`
/// when unassigned.
pub fn describe(needs_human: bool, assignees: &[IssueAssignee]) -> Option<String> {
    match (needs_human, assignees.is_empty()) {
        (false, _) => None,
        (true, true) => Some(HUMAN.to_string()),
        (true, false) => Some(
            assignees
                .iter()
                .map(|a| format!("@{}", a.username))
                .collect::<Vec<_>>()
                .join(", "),
        ),
    }
}

#[cfg(test)]
mod tests;
