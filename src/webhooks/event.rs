//! Webhook event names and payloads (GitHub #97).
//!
//! An event is one edit to one entity in a project. The triggers write one
//! row per changed field, so a single `update_issue` that renames an issue and
//! moves its status arrives here as two rows and leaves as one `issue.updated`
//! payload with two entries under `changes`.
//!
//! The payload goes to a URL outside Lific, configured for one project, so it
//! is built for a reader of that project and nothing else:
//!
//! * every row must belong to the scoping project, or no payload is built;
//! * the snapshot is read with explicit columns, and is `null` when the entity
//!   is deleted, gone, or has moved to another project since;
//! * issue identifiers that name another project (relations, moves, plan
//!   anchors, step links) are replaced with [`HIDDEN_ISSUE`] unless that
//!   project is published, as the activity feed does for anonymous readers;
//! * the actor carries id, username, bot flag and transport, never an email,
//!   display name or credential.

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value, json};

use crate::db::queries::activity::HIDDEN_ISSUE;
use crate::error::LificError;

/// Every event a webhook can subscribe to.
pub(super) const EVENTS: &[&str] = &[
    "issue.created",
    "issue.updated",
    "issue.deleted",
    "issue.restored",
    "issue.linked",
    "issue.unlinked",
    "comment.created",
    "comment.updated",
    "comment.deleted",
    "comment.restored",
    "page.created",
    "page.updated",
    "page.deleted",
    "page.restored",
    "plan.created",
    "plan.updated",
    "plan.deleted",
    "plan_step.created",
    "plan_step.updated",
    "plan_step.deleted",
];

/// The event an audit `(entity_type, action)` pair delivers as, or `None`
/// when it delivers nothing (projects, modules, members, comment mentions).
///
/// Label, assignee and wait changes are edits to the issue or page they sit
/// on, and the plan triggers' `auto-*` rows are status edits, so they all
/// read as `*.updated`.
pub(super) fn event_name(entity: &str, action: &str) -> Option<&'static str> {
    let verb = match action {
        "create" => "created",
        "delete" => "deleted",
        "restore" => "restored",
        "link" => "linked",
        "unlink" => "unlinked",
        "update" | "attach" | "detach" | "assign" | "unassign" | "wait" | "unwait"
        | "auto-complete" | "auto-reopen" | "auto-archive" => "updated",
        _ => return None,
    };
    let name = format!("{entity}.{verb}");
    EVENTS.iter().copied().find(|event| *event == name)
}

/// The first row names the event. Other fields in the same edit can include
/// changes to collections or be separated by cascading updates to other rows.
pub(super) fn payload(
    conn: &Connection,
    event: &str,
    first_id: i64,
    project_id: i64,
) -> Result<String, LificError> {
    let rows = load_rows(conn, first_id, project_id)?;
    let head = &rows[0];
    if event_name(&head.entity_type, &head.action) != Some(event) {
        return Err(LificError::BadRequest(format!(
            "audit row {first_id} ({} {}) does not deliver as {event}",
            head.entity_type, head.action
        )));
    }
    let body = json!({
        "event": event,
        "audit_id": rows[rows.len() - 1].id,
        "timestamp": timestamp(&head.ts),
        "actor": actor(conn, head)?,
        "project": project(conn, project_id)?,
        "entity_type": head.entity_type,
        "entity_id": head.entity_id,
        "entity_label": head.entity_label,
        "changes": changes(conn, project_id, &rows)?,
        "snapshot": snapshot(conn, project_id, &head.entity_type, head.entity_id)?,
    });
    serde_json::to_string(&body)
        .map_err(|err| LificError::Internal(format!("webhook payload: {err}")))
}

// ── Audit rows ──────────────────────────────────────────────────────────

struct AuditRow {
    id: i64,
    ts: String,
    actor_user_id: Option<i64>,
    transport: String,
    entity_type: String,
    entity_id: i64,
    entity_label: Option<String>,
    project_id: Option<i64>,
    action: String,
    field: Option<String>,
    old_value: Option<String>,
    new_value: Option<String>,
}

fn load_rows(
    conn: &Connection,
    first_id: i64,
    project_id: i64,
) -> Result<Vec<AuditRow>, LificError> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, ts, actor_user_id, transport, entity_type, entity_id, entity_label,
                project_id, action, field, old_value, new_value
         FROM audit_log WHERE id = ?1 OR mutation_id = ?1 ORDER BY id",
    )?;
    let rows = stmt
        .query_map([first_id], |row| {
            Ok(AuditRow {
                id: row.get(0)?,
                ts: row.get(1)?,
                actor_user_id: row.get(2)?,
                transport: row.get(3)?,
                entity_type: row.get(4)?,
                entity_id: row.get(5)?,
                entity_label: row.get(6)?,
                project_id: row.get(7)?,
                action: row.get(8)?,
                field: row.get(9)?,
                old_value: row.get(10)?,
                new_value: row.get(11)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let Some(head) = rows.first() else {
        return Err(LificError::NotFound(format!("no audit row {first_id}")));
    };
    let one_mutation = head.id == first_id
        && rows.iter().all(|row| {
            row.project_id == Some(project_id)
                && row.entity_type == head.entity_type
                && row.entity_id == head.entity_id
                && row.transport == head.transport
                && row.actor_user_id == head.actor_user_id
                && (row.action == head.action
                    || event_name(&row.entity_type, &row.action)
                        .is_some_and(|name| name.ends_with(".updated")))
        });
    if !one_mutation {
        return Err(LificError::BadRequest(format!(
            "audit rows starting at {first_id} are not one mutation in project {project_id}"
        )));
    }
    Ok(rows)
}

/// `audit_log.ts` is UTC at second resolution; send it as RFC 3339.
fn timestamp(ts: &str) -> String {
    chrono::NaiveDateTime::parse_from_str(ts, "%Y-%m-%d %H:%M:%S").map_or_else(
        |_| ts.to_string(),
        |instant| instant.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
    )
}

fn actor(conn: &Connection, row: &AuditRow) -> Result<Value, LificError> {
    let user: Option<(String, bool)> = match row.actor_user_id {
        Some(id) => conn
            .query_row(
                "SELECT username, is_bot FROM users WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get::<_, i64>(1)? != 0)),
            )
            .optional()?,
        None => None,
    };
    let (username, is_bot) = match user {
        Some((username, is_bot)) => (Some(username), is_bot),
        None => (None, false),
    };
    Ok(json!({
        "id": row.actor_user_id,
        "username": username,
        "is_bot": is_bot,
        "transport": row.transport,
    }))
}

fn project(conn: &Connection, project_id: i64) -> Result<Value, LificError> {
    let identifier: String = conn
        .query_row(
            "SELECT identifier FROM projects WHERE id = ?1",
            [project_id],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| LificError::NotFound(format!("project {project_id} not found")))?;
    Ok(json!({ "id": project_id, "identifier": identifier }))
}

// ── Changes ─────────────────────────────────────────────────────────────

/// Field changes keyed by field name.
///
/// Scalar edits are `{"old", "new"}`; a run that touches a field twice keeps
/// the first old value and the last new one. A create, delete or restore row
/// has no field and records the title (a comment's content), so it reads as
/// that key going from or to `null`. Set-like edits are `{"added": [...]}` or
/// `{"removed": [...]}` under `labels`, `assignees`, `relations` or `waits`,
/// since one mutation can attach several.
fn changes(conn: &Connection, scope: i64, rows: &[AuditRow]) -> Result<Value, LificError> {
    let mut out = Map::new();
    for row in rows {
        let (old, new) = row_values(conn, scope, row)?;
        if let Some((key, side)) = collection(&row.action) {
            let item = collection_item(key, row.field.as_deref(), new.or(old));
            let entry = out.entry(key).or_insert_with(|| json!({}));
            let list = entry
                .as_object_mut()
                .expect("collection entries are objects")
                .entry(side)
                .or_insert_with(|| json!([]));
            list.as_array_mut()
                .expect("collection sides are arrays")
                .push(item);
            continue;
        }
        let key = row
            .field
            .clone()
            .unwrap_or_else(|| lifecycle_key(&row.entity_type).to_string());
        match out.get_mut(&key) {
            Some(existing) => existing["new"] = json!(new),
            None => {
                out.insert(key, json!({ "old": old, "new": new }));
            }
        }
    }
    Ok(Value::Object(out))
}

/// A row's old and new values, with issue identifiers from projects the
/// webhook's project cannot read replaced.
fn row_values(
    conn: &Connection,
    scope: i64,
    row: &AuditRow,
) -> Result<(Option<String>, Option<String>), LificError> {
    if !names_an_issue(row) {
        return Ok((row.old_value.clone(), row.new_value.clone()));
    }
    let redact = |value: &Option<String>| -> Result<Option<String>, LificError> {
        Ok(match value {
            Some(identifier) if !identifier_readable(conn, scope, identifier)? => {
                Some(HIDDEN_ISSUE.to_string())
            }
            other => other.clone(),
        })
    };
    Ok((redact(&row.old_value)?, redact(&row.new_value)?))
}

/// The rows whose values are issue identifiers, as the activity feed's
/// redaction lists them.
fn names_an_issue(row: &AuditRow) -> bool {
    matches!(row.action.as_str(), "link" | "unlink")
        || (row.action == "update"
            && matches!(
                (row.entity_type.as_str(), row.field.as_deref()),
                ("issue", Some("project"))
                    | ("plan", Some("anchor_issue"))
                    | ("plan_step", Some("issue"))
            ))
}

/// The `changes` key and side for a set-like action.
fn collection(action: &str) -> Option<(&'static str, &'static str)> {
    Some(match action {
        "attach" => ("labels", "added"),
        "detach" => ("labels", "removed"),
        "assign" => ("assignees", "added"),
        "unassign" => ("assignees", "removed"),
        "link" => ("relations", "added"),
        "unlink" => ("relations", "removed"),
        "wait" => ("waits", "added"),
        "unwait" => ("waits", "removed"),
        _ => return None,
    })
}

/// Relations and waits keep their kind (the audit `field`) beside the value.
fn collection_item(key: &str, field: Option<&str>, value: Option<String>) -> Value {
    match key {
        "relations" => json!({ "type": field, "issue": value }),
        "waits" => json!({ "kind": field, "value": value }),
        _ => json!(value),
    }
}

fn lifecycle_key(entity_type: &str) -> &'static str {
    if entity_type == "comment" {
        "content"
    } else {
        "title"
    }
}

/// Whether an issue identifier names `scope` or a published project. Decided
/// by the project the identifier names, like the activity feed: a moved
/// issue's old identifier still names its old project.
fn identifier_readable(
    conn: &Connection,
    scope: i64,
    identifier: &str,
) -> Result<bool, LificError> {
    let Some((prefix, number)) = identifier.rsplit_once('-') else {
        return Ok(false);
    };
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(false);
    }
    let readable: Option<bool> = conn
        .query_row(
            "SELECT id = ?2 OR is_public = 1 FROM projects WHERE identifier = ?1",
            params![prefix, scope],
            |row| row.get(0),
        )
        .optional()?;
    Ok(readable.unwrap_or(false))
}

// ── Snapshots ───────────────────────────────────────────────────────────

/// The entity as it stands now, or `null` when it is deleted, gone, or no
/// longer in `scope`.
fn snapshot(
    conn: &Connection,
    scope: i64,
    entity_type: &str,
    entity_id: i64,
) -> Result<Value, LificError> {
    let found = match entity_type {
        "issue" => issue_snapshot(conn, scope, entity_id)?,
        "comment" => comment_snapshot(conn, scope, entity_id)?,
        "page" => page_snapshot(conn, scope, entity_id)?,
        "plan" => plan_snapshot(conn, scope, entity_id)?,
        "plan_step" => plan_step_snapshot(conn, scope, entity_id)?,
        _ => None,
    };
    Ok(found.unwrap_or(Value::Null))
}

fn issue_snapshot(conn: &Connection, scope: i64, id: i64) -> Result<Option<Value>, LificError> {
    let issue = conn
        .query_row(
            "SELECT p.identifier || '-' || i.sequence, i.title, i.description, i.status,
                    i.priority, m.name, i.start_date, i.target_date, i.created_at, i.updated_at
             FROM issues i
             JOIN projects p ON p.id = i.project_id
             LEFT JOIN modules m ON m.id = i.module_id
             WHERE i.id = ?1 AND i.project_id = ?2 AND i.deleted_at IS NULL",
            params![id, scope],
            |row| {
                Ok(json!({
                    "id": id,
                    "identifier": row.get::<_, String>(0)?,
                    "title": row.get::<_, String>(1)?,
                    "description": row.get::<_, String>(2)?,
                    "status": row.get::<_, String>(3)?,
                    "priority": row.get::<_, String>(4)?,
                    "module": row.get::<_, Option<String>>(5)?,
                    "start_date": row.get::<_, Option<String>>(6)?,
                    "target_date": row.get::<_, Option<String>>(7)?,
                    "created_at": row.get::<_, String>(8)?,
                    "updated_at": row.get::<_, String>(9)?,
                }))
            },
        )
        .optional()?;
    let Some(mut issue) = issue else {
        return Ok(None);
    };
    issue["labels"] = json!(strings(
        conn,
        "SELECT l.name FROM issue_labels il JOIN labels l ON l.id = il.label_id
         WHERE il.issue_id = ?1 ORDER BY l.name",
        id,
    )?);
    issue["assignees"] = json!(strings(
        conn,
        "SELECT CASE WHEN a.user_id IS NULL THEN 'human'
                     ELSE '@' || COALESCE(u.username, 'deleted user') END
         FROM issue_assignees a LEFT JOIN users u ON u.id = a.user_id
         WHERE a.issue_id = ?1 ORDER BY a.id",
        id,
    )?);
    Ok(Some(issue))
}

fn comment_snapshot(conn: &Connection, scope: i64, id: i64) -> Result<Option<Value>, LificError> {
    conn.query_row(
        "SELECT c.kind, c.content, COALESCE(c.imported_author, u.username),
                c.created_at, c.updated_at,
                CASE WHEN c.issue_id IS NOT NULL THEN 'issue' ELSE 'page' END,
                COALESCE(ip.identifier || '-' || i.sequence, pp.identifier || '-DOC-' || pg.sequence)
         FROM comments c
         LEFT JOIN users u ON u.id = c.user_id
         LEFT JOIN issues i ON i.id = c.issue_id
         LEFT JOIN projects ip ON ip.id = i.project_id
         LEFT JOIN pages pg ON pg.id = c.page_id
         LEFT JOIN projects pp ON pp.id = pg.project_id
         WHERE c.id = ?1 AND c.deleted_at IS NULL
           AND COALESCE(i.project_id, pg.project_id) = ?2
           AND COALESCE(i.deleted_at, pg.deleted_at) IS NULL",
        params![id, scope],
        |row| {
            Ok(json!({
                "id": id,
                "kind": row.get::<_, String>(0)?,
                "content": row.get::<_, String>(1)?,
                "author": row.get::<_, Option<String>>(2)?,
                "created_at": row.get::<_, String>(3)?,
                "updated_at": row.get::<_, String>(4)?,
                "parent": {
                    "type": row.get::<_, String>(5)?,
                    "identifier": row.get::<_, Option<String>>(6)?,
                },
            }))
        },
    )
    .optional()
    .map_err(LificError::Database)
}

fn page_snapshot(conn: &Connection, scope: i64, id: i64) -> Result<Option<Value>, LificError> {
    let page = conn
        .query_row(
            "SELECT p.identifier || '-DOC-' || pg.sequence, pg.title, pg.content, pg.status,
                    f.name, pg.pinned, pg.created_at, pg.updated_at
             FROM pages pg
             JOIN projects p ON p.id = pg.project_id
             LEFT JOIN folders f ON f.id = pg.folder_id
             WHERE pg.id = ?1 AND pg.project_id = ?2 AND pg.deleted_at IS NULL",
            params![id, scope],
            |row| {
                Ok(json!({
                    "id": id,
                    "identifier": row.get::<_, String>(0)?,
                    "title": row.get::<_, String>(1)?,
                    "content": row.get::<_, String>(2)?,
                    "status": row.get::<_, String>(3)?,
                    "folder": row.get::<_, Option<String>>(4)?,
                    "pinned": row.get::<_, i64>(5)? != 0,
                    "created_at": row.get::<_, String>(6)?,
                    "updated_at": row.get::<_, String>(7)?,
                }))
            },
        )
        .optional()?;
    let Some(mut page) = page else {
        return Ok(None);
    };
    page["labels"] = json!(strings(
        conn,
        "SELECT l.name FROM page_labels pl JOIN labels l ON l.id = pl.label_id
         WHERE pl.page_id = ?1 ORDER BY l.name",
        id,
    )?);
    Ok(Some(page))
}

fn plan_snapshot(conn: &Connection, scope: i64, id: i64) -> Result<Option<Value>, LificError> {
    let plan = conn
        .query_row(
            "SELECT p.identifier || '-PLAN-' || pl.sequence, pl.title, pl.status, pl.issue_id,
                    pl.created_at, pl.updated_at
             FROM plans pl JOIN projects p ON p.id = pl.project_id
             WHERE pl.id = ?1 AND pl.project_id = ?2",
            params![id, scope],
            |row| {
                Ok((
                    json!({
                        "id": id,
                        "identifier": row.get::<_, String>(0)?,
                        "title": row.get::<_, String>(1)?,
                        "status": row.get::<_, String>(2)?,
                        "created_at": row.get::<_, String>(4)?,
                        "updated_at": row.get::<_, String>(5)?,
                    }),
                    row.get::<_, Option<i64>>(3)?,
                ))
            },
        )
        .optional()?;
    let Some((mut plan, anchor)) = plan else {
        return Ok(None);
    };
    plan["anchor_issue"] = issue_ref(conn, scope, anchor)?;
    let mut stmt = conn.prepare_cached(
        "SELECT id, parent_step_id, position, title, description, done, issue_id
         FROM plan_steps WHERE plan_id = ?1 ORDER BY position, id",
    )?;
    let raw = stmt
        .query_map([id], |row| {
            Ok((
                json!({
                    "id": row.get::<_, i64>(0)?,
                    "parent_step_id": row.get::<_, Option<i64>>(1)?,
                    "position": row.get::<_, i64>(2)?,
                    "title": row.get::<_, String>(3)?,
                    "description": row.get::<_, String>(4)?,
                    "done": row.get::<_, i64>(5)? != 0,
                }),
                row.get::<_, Option<i64>>(6)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut steps = Vec::with_capacity(raw.len());
    for (mut step, issue) in raw {
        step["issue"] = issue_ref(conn, scope, issue)?;
        steps.push(step);
    }
    plan["steps"] = Value::Array(steps);
    Ok(Some(plan))
}

fn plan_step_snapshot(conn: &Connection, scope: i64, id: i64) -> Result<Option<Value>, LificError> {
    let step = conn
        .query_row(
            "SELECT p.identifier || '-PLAN-' || pl.sequence, s.parent_step_id, s.position,
                    s.title, s.description, s.done, s.issue_id, s.created_at, s.edited_at
             FROM plan_steps s
             JOIN plans pl ON pl.id = s.plan_id
             JOIN projects p ON p.id = pl.project_id
             WHERE s.id = ?1 AND pl.project_id = ?2",
            params![id, scope],
            |row| {
                Ok((
                    json!({
                        "id": id,
                        "plan": row.get::<_, String>(0)?,
                        "parent_step_id": row.get::<_, Option<i64>>(1)?,
                        "position": row.get::<_, i64>(2)?,
                        "title": row.get::<_, String>(3)?,
                        "description": row.get::<_, String>(4)?,
                        "done": row.get::<_, i64>(5)? != 0,
                        "created_at": row.get::<_, String>(7)?,
                        "edited_at": row.get::<_, Option<String>>(8)?,
                    }),
                    row.get::<_, Option<i64>>(6)?,
                ))
            },
        )
        .optional()?;
    let Some((mut step, issue)) = step else {
        return Ok(None);
    };
    step["issue"] = issue_ref(conn, scope, issue)?;
    Ok(Some(step))
}

/// An issue a plan or step points at: its identifier when `scope` may read
/// it, [`HIDDEN_ISSUE`] when it lives in another unpublished project, `null`
/// when there is none.
fn issue_ref(conn: &Connection, scope: i64, issue_id: Option<i64>) -> Result<Value, LificError> {
    let Some(issue_id) = issue_id else {
        return Ok(Value::Null);
    };
    let found: Option<(String, bool)> = conn
        .query_row(
            "SELECT p.identifier || '-' || i.sequence, i.project_id = ?2 OR p.is_public = 1
             FROM issues i JOIN projects p ON p.id = i.project_id WHERE i.id = ?1",
            params![issue_id, scope],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(match found {
        Some((identifier, true)) => json!(identifier),
        Some((_, false)) => json!(HIDDEN_ISSUE),
        None => Value::Null,
    })
}

fn strings(conn: &Connection, sql: &str, id: i64) -> Result<Vec<String>, LificError> {
    let mut stmt = conn.prepare_cached(sql)?;
    let rows = stmt.query_map([id], |row| row.get(0))?;
    rows.collect::<Result<Vec<String>, _>>()
        .map_err(LificError::Database)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actor::{ActorCtx, Transport};
    use crate::db::models::*;
    use crate::db::queries;

    fn project(conn: &Connection, identifier: &str) -> i64 {
        conn.execute(
            "INSERT OR IGNORE INTO webhook_settings(mode,url,secret,after_audit_id)
             VALUES ('custom','https://example.org','test',0)",
            [],
        )
        .unwrap();
        queries::create_project(
            conn,
            &CreateProject {
                name: identifier.into(),
                identifier: identifier.into(),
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

    fn user(conn: &Connection, username: &str, is_bot: bool) -> i64 {
        conn.execute(
            "INSERT INTO users (username, email, password_hash, display_name, is_bot)
             VALUES (?1, ?2, 'secret-hash', 'Private Name', ?3)",
            params![username, format!("{username}@private.test"), is_bot],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    fn mark(conn: &Connection) -> i64 {
        conn.query_row("SELECT COALESCE(MAX(id), 0) FROM audit_log", [], |row| {
            row.get(0)
        })
        .unwrap()
    }

    /// The audit range a mutation after `since` wrote for one entity and
    /// action, as the caller would hand it over.
    fn range(
        conn: &Connection,
        since: i64,
        entity: &str,
        id: i64,
        action: &str,
    ) -> (i64, i64, i64) {
        conn.query_row(
            "SELECT MIN(id), MAX(id), project_id FROM audit_log
             WHERE id > ?1 AND entity_type = ?2 AND entity_id = ?3 AND action = ?4",
            params![since, entity, id, action],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap()
    }

    /// Build the payload for that range and parse it back.
    fn fire(conn: &Connection, since: i64, entity: &str, id: i64, action: &str) -> Value {
        let (first, _, project_id) = range(conn, since, entity, id, action);
        let event = event_name(entity, action).expect("deliverable");
        let body = payload(conn, event, first, project_id).unwrap();
        serde_json::from_str(&body).unwrap()
    }

    #[test]
    fn audit_actions_map_onto_the_subscribable_events() {
        for (entity, action, event) in [
            ("issue", "create", Some("issue.created")),
            ("issue", "update", Some("issue.updated")),
            ("issue", "attach", Some("issue.updated")),
            ("issue", "unassign", Some("issue.updated")),
            ("issue", "wait", Some("issue.updated")),
            ("issue", "delete", Some("issue.deleted")),
            ("issue", "restore", Some("issue.restored")),
            ("issue", "link", Some("issue.linked")),
            ("issue", "unlink", Some("issue.unlinked")),
            ("comment", "create", Some("comment.created")),
            ("comment", "restore", Some("comment.restored")),
            ("comment", "mention", None),
            ("page", "detach", Some("page.updated")),
            ("page", "restore", Some("page.restored")),
            ("plan", "auto-archive", Some("plan.updated")),
            ("plan", "delete", Some("plan.deleted")),
            ("plan", "restore", None),
            ("plan_step", "auto-complete", Some("plan_step.updated")),
            ("plan_step", "create", Some("plan_step.created")),
            ("project", "create", None),
            ("member", "update", None),
            ("issue", "purge", None),
        ] {
            assert_eq!(event_name(entity, action), event, "{entity} {action}");
        }
        let mut sorted = EVENTS.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), EVENTS.len(), "no duplicate event names");
    }

    #[test]
    fn an_issue_update_carries_actor_project_changes_and_snapshot() {
        let pool = crate::db::open_memory().unwrap();
        let conn = pool.write().unwrap();
        let pid = project(&conn, "HOOK");
        let bot = user(&conn, "opencode-blake", true);
        queries::create_label(
            &conn,
            &CreateLabel {
                project_id: pid,
                name: "bug".into(),
                color: "#6B7280".into(),
            },
        )
        .unwrap();
        crate::actor::stamp(
            &conn,
            &ActorCtx {
                user_id: Some(bot),
                transport: Transport::Mcp,
            },
        );
        let since = mark(&conn);
        let created = issue(&conn, pid, "First");
        let body = fire(&conn, since, "issue", created.id, "create");
        assert_eq!(body["event"], "issue.created");
        assert_eq!(
            body["changes"]["title"],
            json!({ "old": null, "new": "First" })
        );
        assert_eq!(body["snapshot"]["status"], "backlog");

        let since = mark(&conn);
        queries::update_issue(
            &conn,
            created.id,
            &UpdateIssue {
                title: Some("Renamed".into()),
                status: Some(Status::Active),
                labels: Some(vec!["bug".into()]),
                ..Default::default()
            },
        )
        .unwrap();
        let body = fire(&conn, since, "issue", created.id, "update");
        let (_, last, _) = range(&conn, since, "issue", created.id, "attach");
        assert_eq!(body["event"], "issue.updated");
        assert_eq!(body["audit_id"], last);
        assert_eq!(body["entity_type"], "issue");
        assert_eq!(body["entity_id"], created.id);
        assert_eq!(body["entity_label"], "HOOK-1");
        assert_eq!(body["project"], json!({ "id": pid, "identifier": "HOOK" }));
        assert_eq!(
            body["actor"],
            json!({ "id": bot, "username": "opencode-blake", "is_bot": true, "transport": "mcp" })
        );
        assert_eq!(
            body["changes"],
            json!({
                "title": { "old": "First", "new": "Renamed" },
                "status": { "old": "backlog", "new": "active" },
                "labels": { "added": ["bug"] },
            })
        );
        assert_eq!(body["snapshot"]["identifier"], "HOOK-1");
        assert_eq!(body["snapshot"]["title"], "Renamed");
        assert_eq!(body["snapshot"]["labels"], json!(["bug"]));
        assert!(
            body["timestamp"].as_str().unwrap().ends_with('Z'),
            "{}",
            body["timestamp"]
        );

        let text = serde_json::to_string(&body).unwrap();
        for private in ["private.test", "secret-hash", "Private Name"] {
            assert!(!text.contains(private), "{private} leaked: {text}");
        }
    }

    #[test]
    fn a_deleted_issue_has_no_snapshot_until_it_is_restored() {
        let pool = crate::db::open_memory().unwrap();
        let conn = pool.write().unwrap();
        let pid = project(&conn, "HOOK");
        let doomed = issue(&conn, pid, "Doomed");

        let since = mark(&conn);
        queries::delete_issue(&conn, doomed.id).unwrap();
        let body = fire(&conn, since, "issue", doomed.id, "delete");
        assert_eq!(body["event"], "issue.deleted");
        assert_eq!(body["actor"]["transport"], "system");
        assert_eq!(body["actor"]["username"], Value::Null);
        assert_eq!(
            body["changes"]["title"],
            json!({ "old": "Doomed", "new": null })
        );
        assert_eq!(body["snapshot"], Value::Null);

        let since = mark(&conn);
        queries::restore_issue(&conn, doomed.id).unwrap();
        let body = fire(&conn, since, "issue", doomed.id, "restore");
        assert_eq!(body["event"], "issue.restored");
        assert_eq!(body["snapshot"]["title"], "Doomed");
    }

    #[test]
    fn comments_snapshot_their_author_and_parent() {
        let pool = crate::db::open_memory().unwrap();
        let conn = pool.write().unwrap();
        let pid = project(&conn, "HOOK");
        let author = user(&conn, "carol", false);
        let parent = issue(&conn, pid, "Busy");

        let since = mark(&conn);
        let comment = queries::comments::create_comment(
            &conn,
            queries::comments::CommentParent::Issue(parent.id),
            author,
            "hello",
        )
        .unwrap();
        let body = fire(&conn, since, "comment", comment.id, "create");
        assert_eq!(body["event"], "comment.created");
        assert_eq!(body["entity_label"], "HOOK-1");
        assert_eq!(
            body["changes"]["content"],
            json!({ "old": null, "new": "hello" })
        );
        assert_eq!(body["snapshot"]["author"], "carol");
        assert_eq!(
            body["snapshot"]["parent"],
            json!({ "type": "issue", "identifier": "HOOK-1" })
        );

        let since = mark(&conn);
        queries::comments::update_comment(&conn, comment.id, "edited").unwrap();
        let body = fire(&conn, since, "comment", comment.id, "update");
        assert_eq!(body["event"], "comment.updated");
        assert_eq!(
            body["changes"]["content"],
            json!({ "old": "hello", "new": "edited" })
        );
        assert_eq!(body["snapshot"]["content"], "edited");

        let since = mark(&conn);
        queries::comments::delete_comment(&conn, comment.id).unwrap();
        let body = fire(&conn, since, "comment", comment.id, "delete");
        assert_eq!(body["event"], "comment.deleted");
        assert_eq!(body["snapshot"], Value::Null);
    }

    #[test]
    fn page_edits_and_deletes() {
        let pool = crate::db::open_memory().unwrap();
        let conn = pool.write().unwrap();
        let pid = project(&conn, "HOOK");
        let page = queries::create_page(
            &conn,
            &CreatePage {
                project_id: Some(pid),
                title: "Notes".into(),
                ..Default::default()
            },
        )
        .unwrap();

        let since = mark(&conn);
        queries::update_page(
            &conn,
            page.id,
            &UpdatePage {
                title: Some("Better notes".into()),
                content: Some("body".into()),
                ..Default::default()
            },
        )
        .unwrap();
        let body = fire(&conn, since, "page", page.id, "update");
        assert_eq!(body["event"], "page.updated");
        assert_eq!(body["entity_label"], "HOOK-DOC-1");
        assert_eq!(
            body["changes"]["title"],
            json!({ "old": "Notes", "new": "Better notes" })
        );
        assert!(
            body["changes"]["content_diff"]["new"]
                .as_str()
                .unwrap()
                .contains("+body")
        );
        assert_eq!(body["snapshot"]["content"], "body");
        assert_eq!(body["snapshot"]["identifier"], "HOOK-DOC-1");

        let since = mark(&conn);
        queries::delete_page(&conn, page.id).unwrap();
        let body = fire(&conn, since, "page", page.id, "delete");
        assert_eq!(body["event"], "page.deleted");
        assert_eq!(body["snapshot"], Value::Null);
    }

    #[test]
    fn links_to_a_private_project_are_hidden_and_to_a_published_one_shown() {
        let pool = crate::db::open_memory().unwrap();
        let conn = pool.write().unwrap();
        let home = project(&conn, "HOME");
        let secret = project(&conn, "PRIV");
        let open = project(&conn, "OPEN");
        conn.execute("UPDATE projects SET is_public = 1 WHERE id = ?1", [open])
            .unwrap();
        let source = issue(&conn, home, "Source");
        let sibling = issue(&conn, home, "Sibling");
        let hidden = issue(&conn, secret, "Hidden");
        let shown = issue(&conn, open, "Shown");

        for (target, kind, expected) in [
            (sibling.id, "relates_to", "HOME-2"),
            (hidden.id, "blocks", HIDDEN_ISSUE),
            (shown.id, "duplicate", "OPEN-1"),
        ] {
            let since = mark(&conn);
            queries::link_issues(&conn, source.id, target, kind).unwrap();
            let body = fire(&conn, since, "issue", source.id, "link");
            assert_eq!(body["event"], "issue.linked");
            assert_eq!(
                body["changes"],
                json!({ "relations": { "added": [{ "type": kind, "issue": expected }] } })
            );
            assert!(!serde_json::to_string(&body).unwrap().contains("PRIV"));
        }

        let since = mark(&conn);
        queries::unlink_issues(&conn, source.id, hidden.id).unwrap();
        let body = fire(&conn, since, "issue", source.id, "unlink");
        assert_eq!(body["event"], "issue.unlinked");
        assert_eq!(
            body["changes"]["relations"]["removed"][0]["issue"],
            HIDDEN_ISSUE
        );
    }

    #[test]
    fn a_move_hides_the_private_origin_and_empties_the_old_projects_snapshot() {
        let pool = crate::db::open_memory().unwrap();
        let conn = pool.write().unwrap();
        let from = project(&conn, "FROM");
        let to = project(&conn, "TO");
        let moving = issue(&conn, from, "Traveller");

        let before = mark(&conn);
        queries::update_issue(
            &conn,
            moving.id,
            &UpdateIssue {
                title: Some("Packed".into()),
                ..Default::default()
            },
        )
        .unwrap();
        let (first, _, project_id) = range(&conn, before, "issue", moving.id, "update");
        assert_eq!(project_id, from);

        let since = mark(&conn);
        queries::issue_move::move_issue(
            &conn,
            moving.id,
            to,
            &queries::issue_move::MoveIssue { module_id: None },
        )
        .unwrap();
        let (move_first, _, move_project) = range(&conn, since, "issue", moving.id, "update");
        assert_eq!(move_project, to);
        let body: Value =
            serde_json::from_str(&payload(&conn, "issue.updated", move_first, to).unwrap())
                .unwrap();
        assert_eq!(
            body["changes"]["project"],
            json!({ "old": HIDDEN_ISSUE, "new": "TO-1" })
        );
        assert_eq!(body["snapshot"]["identifier"], "TO-1");
        assert!(!serde_json::to_string(&body).unwrap().contains("FROM-"));

        // The pre-move edit is still FROM's event, but the issue is no longer
        // FROM's to show.
        let body: Value =
            serde_json::from_str(&payload(&conn, "issue.updated", first, from).unwrap()).unwrap();
        assert_eq!(body["changes"]["title"]["new"], "Packed");
        assert_eq!(body["snapshot"], Value::Null);
    }

    #[test]
    fn plans_and_steps_hide_issues_from_other_private_projects() {
        let pool = crate::db::open_memory().unwrap();
        let conn = pool.write().unwrap();
        let home = project(&conn, "HOME");
        let secret = project(&conn, "PRIV");
        let local = issue(&conn, home, "Local");
        let hidden = issue(&conn, secret, "Hidden");

        let since = mark(&conn);
        let plan = queries::plans::create_plan(
            &conn,
            &CreatePlan {
                project_id: home,
                title: "Roadmap".into(),
                issue_id: Some(hidden.id),
                steps: vec![
                    CreatePlanStep {
                        title: "Here".into(),
                        description: String::new(),
                        issue_id: Some(local.id),
                        done: false,
                        steps: Vec::new(),
                    },
                    CreatePlanStep {
                        title: "There".into(),
                        description: String::new(),
                        issue_id: Some(hidden.id),
                        done: false,
                        steps: Vec::new(),
                    },
                ],
            },
        )
        .unwrap();
        let body = fire(&conn, since, "plan", plan.id, "create");
        assert_eq!(body["event"], "plan.created");
        assert_eq!(body["entity_label"], "HOME-PLAN-1");
        assert_eq!(body["snapshot"]["anchor_issue"], HIDDEN_ISSUE);
        let steps = body["snapshot"]["steps"].as_array().unwrap();
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0]["issue"], "HOME-1");
        assert_eq!(steps[1]["issue"], HIDDEN_ISSUE);
        assert!(!serde_json::to_string(&body).unwrap().contains("PRIV-"));

        let since = mark(&conn);
        queries::plans::update_plan(
            &conn,
            plan.id,
            &UpdatePlan {
                issue_id: Some(Some(local.id)),
                ..Default::default()
            },
        )
        .unwrap();
        let body = fire(&conn, since, "plan", plan.id, "update");
        assert_eq!(
            body["changes"]["anchor_issue"],
            json!({ "old": HIDDEN_ISSUE, "new": "HOME-1" })
        );
        assert_eq!(body["snapshot"]["anchor_issue"], "HOME-1");

        let step_ids: Vec<i64> = conn
            .prepare("SELECT id FROM plan_steps WHERE plan_id = ?1 ORDER BY position, id")
            .unwrap()
            .query_map([plan.id], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();

        let since = mark(&conn);
        queries::plans::set_step_issue(&conn, step_ids[0], Some(hidden.id)).unwrap();
        let body = fire(&conn, since, "plan_step", step_ids[0], "update");
        assert_eq!(body["event"], "plan_step.updated");
        assert_eq!(
            body["changes"]["issue"],
            json!({ "old": "HOME-1", "new": HIDDEN_ISSUE })
        );
        assert_eq!(body["snapshot"]["issue"], HIDDEN_ISSUE);
        assert_eq!(body["snapshot"]["plan"], "HOME-PLAN-1");

        // Checking every step completes the plan: the step's own edit and
        // the trigger's plan status change are separate runs.
        let since = mark(&conn);
        for step in &step_ids {
            queries::plans::set_step_done(&conn, *step, true).unwrap();
        }
        let body = fire(&conn, since, "plan_step", step_ids[1], "update");
        assert_eq!(body["changes"]["done"], json!({ "old": "0", "new": "1" }));
        assert_eq!(body["snapshot"]["done"], true);
        let body = fire(&conn, since, "plan", plan.id, "auto-complete");
        assert_eq!(body["event"], "plan.updated");
        assert_eq!(
            body["changes"]["status"],
            json!({ "old": "active", "new": "done" })
        );

        let since = mark(&conn);
        queries::plans::delete_step(&conn, step_ids[0]).unwrap();
        let body = fire(&conn, since, "plan_step", step_ids[0], "delete");
        assert_eq!(body["event"], "plan_step.deleted");
        assert_eq!(
            body["changes"]["title"],
            json!({ "old": "Here", "new": null })
        );
        assert_eq!(body["snapshot"], Value::Null);

        let since = mark(&conn);
        queries::plans::delete_plan(&conn, plan.id).unwrap();
        let body = fire(&conn, since, "plan", plan.id, "delete");
        assert_eq!(body["event"], "plan.deleted");
        assert_eq!(body["snapshot"], Value::Null);
        // Steps removed by the plan's cascade lose their project with it, so
        // they cannot be scoped to a webhook and the plan event stands alone.
        let (_, _, cascaded): (i64, i64, Option<i64>) = conn
            .query_row(
                "SELECT MIN(id), MAX(id), project_id FROM audit_log
                 WHERE id > ?1 AND entity_type = 'plan_step' AND entity_id = ?2",
                params![since, step_ids[1]],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(cascaded, None);
    }

    #[test]
    fn a_mismatched_mutation_or_project_is_refused() {
        let pool = crate::db::open_memory().unwrap();
        let conn = pool.write().unwrap();
        let home = project(&conn, "HOME");
        let other = project(&conn, "OTHER");
        let since = mark(&conn);
        let first = issue(&conn, home, "One");
        let second = issue(&conn, home, "Two");
        let (a, _, _) = range(&conn, since, "issue", first.id, "create");
        let (_, b, _) = range(&conn, since, "issue", second.id, "create");

        assert!(matches!(
            payload(&conn, "issue.created", a, other),
            Err(LificError::BadRequest(_))
        ));
        assert!(matches!(
            payload(&conn, "issue.deleted", a, home),
            Err(LificError::BadRequest(_))
        ));
        assert!(matches!(
            payload(&conn, "issue.created", b + 100, home),
            Err(LificError::NotFound(_))
        ));
        assert!(payload(&conn, "issue.created", a, home).is_ok());
        conn.execute(
            "UPDATE audit_log SET mutation_id=?1 WHERE id=?2",
            params![a, b],
        )
        .unwrap();
        assert!(matches!(
            payload(&conn, "issue.created", a, home),
            Err(LificError::BadRequest(_))
        ));
    }
}
