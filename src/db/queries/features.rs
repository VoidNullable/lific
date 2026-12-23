//! Features: optional, durable records of what a capability does today and
//! which Issues and Plans changed it (migration 080).
//!
//! Every link is explicit and stays inside the Feature's project. A Plan link
//! never stands for the Issues in that Plan's steps, and an Issue link never
//! touches the Issue's own Module. Finishing or archiving a Plan leaves its
//! link in place, so the Feature keeps its history.

use rusqlite::{Connection, OptionalExtension, params};

use super::CachedQuery;
use crate::db::models::*;
use crate::error::LificError;

use super::{savepoint, unescape_text};

const FEATURE_STATUSES: [&str; 2] = ["active", "archived"];

/// Resolve "PROJ-FEAT-7" to a feature id.
pub fn resolve_feature_identifier(conn: &Connection, identifier: &str) -> Result<i64, LificError> {
    let idx = identifier.rfind("-FEAT-").ok_or_else(|| {
        LificError::BadRequest(format!("invalid feature identifier: {identifier}"))
    })?;
    let project_ident = &identifier[..idx];
    let sequence: i64 = identifier[idx + 6..]
        .parse()
        .map_err(|_| LificError::BadRequest(format!("invalid sequence in: {identifier}")))?;

    conn.query_row_cached(
        "SELECT f.id FROM features f
         JOIN projects p ON p.id = f.project_id
         WHERE p.identifier = ?1 AND f.sequence = ?2",
        params![project_ident, sequence],
        |row| row.get(0),
    )
    .optional()?
    .ok_or_else(|| LificError::NotFound(format!("feature {identifier} not found")))
}

/// The project a feature belongs to, for authorization before a read or write.
pub fn feature_project_id(conn: &Connection, id: i64) -> Result<i64, LificError> {
    conn.query_row_cached(
        "SELECT project_id FROM features WHERE id = ?1",
        params![id],
        |row| row.get(0),
    )
    .optional()?
    .ok_or_else(|| LificError::NotFound(format!("feature {id} not found")))
}

/// Columns read by [`row_to_feature`], for a `features f` joined to its
/// project `p` and home module `m`. Counts leave out trashed Issues and any
/// row whose record is no longer in the Feature's project.
const FEATURE_COLUMNS: &str = "f.id, f.project_id, f.sequence, p.identifier, f.module_id, m.name,
        f.title, f.description, f.status, f.created_at, f.updated_at,
        (SELECT COUNT(*) FROM feature_issues fi
           JOIN issues i ON i.id = fi.issue_id
          WHERE fi.feature_id = f.id AND i.deleted_at IS NULL AND i.project_id = f.project_id),
        (SELECT COUNT(*) FROM feature_issues fi
           JOIN issues i ON i.id = fi.issue_id
          WHERE fi.feature_id = f.id AND i.deleted_at IS NULL AND i.project_id = f.project_id
            AND i.status NOT IN ('done', 'cancelled')),
        (SELECT COUNT(*) FROM feature_plans fp
           JOIN plans pl ON pl.id = fp.plan_id
          WHERE fp.feature_id = f.id AND pl.project_id = f.project_id), f.emoji";

const FEATURE_FROM: &str = "FROM features f
         JOIN projects p ON p.id = f.project_id
         LEFT JOIN modules m ON m.id = f.module_id";

fn row_to_feature(row: &rusqlite::Row<'_>) -> rusqlite::Result<Feature> {
    let project: String = row.get(3)?;
    let sequence: i64 = row.get(2)?;
    Ok(Feature {
        id: row.get(0)?,
        project_id: row.get(1)?,
        sequence,
        identifier: format!("{project}-FEAT-{sequence}"),
        module_id: row.get(4)?,
        module_name: row.get(5)?,
        title: row.get(6)?,
        description: row.get(7)?,
        status: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
        issue_count: row.get(11)?,
        open_issue_count: row.get(12)?,
        plan_count: row.get(13)?,
        emoji: row.get(14)?,
        issues: Vec::new(),
        plans: Vec::new(),
    })
}

fn read_feature_row(conn: &Connection, id: i64) -> Result<Feature, LificError> {
    conn.query_row_cached(
        &format!("SELECT {FEATURE_COLUMNS} {FEATURE_FROM} WHERE f.id = ?1"),
        params![id],
        row_to_feature,
    )
    .optional()?
    .ok_or_else(|| LificError::NotFound(format!("feature {id} not found")))
}

/// A feature with the Issues and Plans it links directly.
pub fn get_feature(conn: &Connection, id: i64) -> Result<Feature, LificError> {
    let mut feature = read_feature_row(conn, id)?;

    let mut stmt = conn.prepare_cached(
        "SELECT i.id, ip.identifier || '-' || i.sequence, i.title, i.status, i.priority,
                i.module_id, m.name, fi.created_at
         FROM feature_issues fi
         JOIN issues i ON i.id = fi.issue_id AND i.deleted_at IS NULL
         JOIN projects ip ON ip.id = i.project_id
         LEFT JOIN modules m ON m.id = i.module_id
         WHERE fi.feature_id = ?1 AND i.project_id = ?2
         ORDER BY i.sort_order ASC, i.sequence ASC",
    )?;
    feature.issues = stmt
        .query_map(params![id, feature.project_id], |row| {
            Ok(FeatureIssue {
                id: row.get(0)?,
                identifier: row.get(1)?,
                title: row.get(2)?,
                status: row.get(3)?,
                priority: row.get(4)?,
                module_id: row.get(5)?,
                module_name: row.get(6)?,
                linked_at: row.get(7)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let mut stmt = conn.prepare_cached(
        "SELECT pl.id, pp.identifier || '-PLAN-' || pl.sequence, pl.title, pl.status,
                (SELECT COUNT(*) FROM plan_steps s WHERE s.plan_id = pl.id),
                (SELECT COALESCE(SUM(s.done), 0) FROM plan_steps s WHERE s.plan_id = pl.id),
                fp.created_at
         FROM feature_plans fp
         JOIN plans pl ON pl.id = fp.plan_id
         JOIN projects pp ON pp.id = pl.project_id
         WHERE fp.feature_id = ?1 AND pl.project_id = ?2
         ORDER BY pl.sequence DESC",
    )?;
    feature.plans = stmt
        .query_map(params![id, feature.project_id], |row| {
            Ok(FeaturePlan {
                id: row.get(0)?,
                identifier: row.get(1)?,
                title: row.get(2)?,
                status: row.get(3)?,
                step_count: row.get(4)?,
                done_count: row.get(5)?,
                linked_at: row.get(6)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;

    Ok(feature)
}

/// Feature headers (no linked records), active before archived, then by
/// title. An `issue_id` or `plan_id` filter matches direct links only.
pub fn list_features(conn: &Connection, q: &ListFeaturesQuery) -> Result<Vec<Feature>, LificError> {
    list_visible_features(conn, q, None)
}

/// [`list_features`] limited to the projects in `visible` (`None` means
/// every project), applied before paging so pages stay full.
pub fn list_visible_features(
    conn: &Connection,
    q: &ListFeaturesQuery,
    visible: Option<&std::collections::HashSet<i64>>,
) -> Result<Vec<Feature>, LificError> {
    let mut conditions: Vec<String> = Vec::new();
    let mut values: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();

    let (visibility, visible_ids) = super::project_visibility_sql("f.project_id", visible);
    if visibility != "1=1" {
        conditions.push(visibility);
        for id in visible_ids {
            values.push(Box::new(id));
        }
    }

    if let Some(project_id) = q.project_id {
        values.push(Box::new(project_id));
        conditions.push(format!("f.project_id = ?{}", values.len()));
    }
    if let Some(module_id) = q.module_id {
        values.push(Box::new(module_id));
        conditions.push(format!("f.module_id = ?{}", values.len()));
    }
    if let Some(ref status) = q.status {
        validate_status(status)?;
        values.push(Box::new(status.clone()));
        conditions.push(format!("f.status = ?{}", values.len()));
    }
    if let Some(issue_id) = q.issue_id {
        values.push(Box::new(issue_id));
        conditions.push(format!(
            "(f.id, f.project_id) IN (
                 SELECT fi.feature_id, i.project_id
                 FROM feature_issues fi JOIN issues i ON i.id = fi.issue_id
                 WHERE fi.issue_id = ?{} AND i.deleted_at IS NULL)",
            values.len()
        ));
    }
    if let Some(plan_id) = q.plan_id {
        values.push(Box::new(plan_id));
        conditions.push(format!(
            "f.id IN (SELECT fp.feature_id FROM feature_plans fp WHERE fp.plan_id = ?{})",
            values.len()
        ));
    }

    let mut sql = format!("SELECT {FEATURE_COLUMNS} {FEATURE_FROM}");
    if !conditions.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&conditions.join(" AND "));
    }
    sql.push_str(" ORDER BY f.status = 'archived', f.title COLLATE NOCASE, f.id");
    let (limit, offset) = super::page(q.limit, q.offset);
    values.push(Box::new(limit));
    values.push(Box::new(offset));
    sql.push_str(&format!(
        " LIMIT ?{} OFFSET ?{}",
        values.len() - 1,
        values.len()
    ));

    let refs: Vec<&dyn rusqlite::types::ToSql> = values.iter().map(|v| v.as_ref()).collect();
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map(refs.as_slice(), row_to_feature)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn validate_title(title: &str) -> Result<String, LificError> {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return Err(LificError::BadRequest(
            "feature title must not be empty".into(),
        ));
    }
    Ok(trimmed.to_string())
}

fn feature_icon(value: Option<&str>) -> Result<Option<&str>, LificError> {
    let icon = value.map(str::trim).filter(|s| !s.is_empty());
    if icon.is_some_and(|s| s.len() > 128 || s.chars().any(char::is_control)) {
        return Err(LificError::BadRequest("invalid feature icon".into()));
    }
    Ok(icon)
}

fn validate_status(status: &str) -> Result<(), LificError> {
    if FEATURE_STATUSES.contains(&status) {
        Ok(())
    } else {
        Err(LificError::BadRequest(format!(
            "invalid feature status '{status}'. Use active or archived."
        )))
    }
}

fn validate_module(conn: &Connection, project_id: i64, module_id: i64) -> Result<(), LificError> {
    let module_project: Option<i64> = conn
        .query_row(
            "SELECT project_id FROM modules WHERE id = ?1",
            params![module_id],
            |row| row.get(0),
        )
        .optional()?;
    match module_project {
        Some(owner) if owner == project_id => Ok(()),
        Some(_) => Err(LificError::BadRequest(format!(
            "module {module_id} belongs to another project; a feature's home module must be in its own project"
        ))),
        None => Err(LificError::NotFound(format!(
            "module {module_id} not found"
        ))),
    }
}

fn require_issue_in_project(
    conn: &Connection,
    project_id: i64,
    issue_id: i64,
) -> Result<(), LificError> {
    // The other project's identifier stays out of the error: the caller may
    // have no access to that project.
    let found: Option<i64> = conn
        .query_row(
            "SELECT project_id FROM issues WHERE id = ?1 AND deleted_at IS NULL",
            params![issue_id],
            |row| row.get(0),
        )
        .optional()?;
    match found {
        Some(owner) if owner == project_id => Ok(()),
        Some(_) => Err(LificError::BadRequest(
            "issue is in another project; a feature links only issues in its own project".into(),
        )),
        None => Err(LificError::NotFound(format!("issue {issue_id} not found"))),
    }
}

fn require_plan_in_project(
    conn: &Connection,
    project_id: i64,
    plan_id: i64,
) -> Result<(), LificError> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT project_id FROM plans WHERE id = ?1",
            params![plan_id],
            |row| row.get(0),
        )
        .optional()?;
    match found {
        Some(owner) if owner == project_id => Ok(()),
        Some(_) => Err(LificError::BadRequest(
            "plan is in another project; a feature links only plans in its own project".into(),
        )),
        None => Err(LificError::NotFound(format!("plan {plan_id} not found"))),
    }
}

/// Create a feature and its initial links atomically, with no caller to keep
/// attachments for. A description that uses an existing attachment is
/// refused; see [`create_feature_as`]. Test fixtures only: every transport
/// names its caller.
#[cfg(test)]
pub fn create_feature(conn: &Connection, input: &CreateFeature) -> Result<Feature, LificError> {
    create_feature_as(conn, input, AttachmentActor::Unattributed)
}

/// Create a feature and its initial links atomically. The attachments its
/// description uses are kept on behalf of `actor`, in the same savepoint
/// (`attachments::sync_feature_links`), so the orphan sweep never takes them.
pub fn create_feature_as(
    conn: &Connection,
    input: &CreateFeature,
    actor: AttachmentActor,
) -> Result<Feature, LificError> {
    let title = validate_title(&input.title)?;
    let id = savepoint(conn, "create_feature", || {
        super::get_project(conn, input.project_id)?;
        if let Some(module_id) = input.module_id {
            validate_module(conn, input.project_id, module_id)?;
        }
        let sequence = super::number_sequences::next(
            conn,
            Some(input.project_id),
            super::number_sequences::Entity::Feature,
        )?;
        conn.execute(
            "INSERT INTO features (project_id, sequence, module_id, title, description, emoji)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                input.project_id,
                sequence,
                input.module_id,
                title,
                unescape_text(&input.description),
                feature_icon(input.emoji.as_deref())?
            ],
        )?;
        let id = conn.last_insert_rowid();
        let description: String = conn.query_row(
            "SELECT description FROM features WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )?;
        super::attachments::sync_feature_links(conn, id, input.project_id, &description, actor)?;
        for &issue_id in &input.issue_ids {
            link_issue(conn, id, issue_id)?;
        }
        for &plan_id in &input.plan_ids {
            link_plan(conn, id, plan_id)?;
        }
        Ok(id)
    })?;
    get_feature(conn, id)
}

/// Update a feature with no caller to keep attachments for. A new description
/// that adds an existing attachment is refused; see [`update_feature_as`].
/// Test fixtures only: every transport names its caller.
#[cfg(test)]
pub fn update_feature(
    conn: &Connection,
    id: i64,
    input: &UpdateFeature,
) -> Result<Feature, LificError> {
    update_feature_as(conn, id, input, AttachmentActor::Unattributed)
}

/// Update a feature. With an attributed `actor`, the stored description is
/// re-scanned and the attachments it uses are kept, in the same savepoint as
/// the edit, exactly as an issue or page save reconciles its links.
pub fn update_feature_as(
    conn: &Connection,
    id: i64,
    input: &UpdateFeature,
    actor: AttachmentActor,
) -> Result<Feature, LificError> {
    let project_id = feature_project_id(conn, id)?;
    super::audited_edit(conn, "update_feature", || {
        if let Some(emoji) = &input.emoji {
            conn.execute(
                "UPDATE features SET emoji = ?1 WHERE id = ?2",
                params![feature_icon(emoji.as_deref())?, id],
            )?;
        }
        if let Some(ref title) = input.title {
            conn.execute(
                "UPDATE features SET title = ?1 WHERE id = ?2",
                params![validate_title(title)?, id],
            )?;
        }
        if let Some(ref description) = input.description {
            conn.execute(
                "UPDATE features SET description = ?1 WHERE id = ?2",
                params![unescape_text(description), id],
            )?;
        }
        if let Some(ref status) = input.status {
            validate_status(status)?;
            conn.execute(
                "UPDATE features SET status = ?1 WHERE id = ?2",
                params![status, id],
            )?;
        }
        if let Some(module_id) = input.module_id {
            if let Some(module_id) = module_id {
                validate_module(conn, project_id, module_id)?;
            }
            conn.execute(
                "UPDATE features SET module_id = ?1 WHERE id = ?2",
                params![module_id, id],
            )?;
        }
        // An unattributed write reconciles only a description it sets, so a
        // title or status change never trips over an older reference.
        if input.description.is_some() || !matches!(actor, AttachmentActor::Unattributed) {
            let description: String = conn.query_row(
                "SELECT description FROM features WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )?;
            super::attachments::sync_feature_links(conn, id, project_id, &description, actor)?;
        }
        Ok(())
    })?;
    get_feature(conn, id)
}

/// Delete a feature and its links. Linked Issues and Plans are untouched.
pub fn delete_feature(conn: &Connection, id: i64) -> Result<(), LificError> {
    let changed = conn.execute("DELETE FROM features WHERE id = ?1", params![id])?;
    if changed == 0 {
        return Err(LificError::NotFound(format!("feature {id} not found")));
    }
    Ok(())
}

/// Link an Issue of the feature's project. Returns false when it was already
/// linked.
pub fn link_issue(conn: &Connection, feature_id: i64, issue_id: i64) -> Result<bool, LificError> {
    let project_id = feature_project_id(conn, feature_id)?;
    require_issue_in_project(conn, project_id, issue_id)?;
    let changed = conn.execute(
        "INSERT OR IGNORE INTO feature_issues (feature_id, issue_id) VALUES (?1, ?2)",
        params![feature_id, issue_id],
    )?;
    Ok(changed > 0)
}

/// Remove an Issue link. NotFound when the Issue was not linked.
pub fn unlink_issue(conn: &Connection, feature_id: i64, issue_id: i64) -> Result<(), LificError> {
    feature_project_id(conn, feature_id)?;
    let changed = conn.execute(
        "DELETE FROM feature_issues WHERE feature_id = ?1 AND issue_id = ?2",
        params![feature_id, issue_id],
    )?;
    if changed == 0 {
        return Err(LificError::NotFound(format!(
            "issue {issue_id} is not linked to feature {feature_id}"
        )));
    }
    Ok(())
}

/// Link a Plan of the feature's project. Only the Plan is linked: the Issues
/// in its steps stay unlinked unless they are linked themselves. Returns
/// false when it was already linked.
pub fn link_plan(conn: &Connection, feature_id: i64, plan_id: i64) -> Result<bool, LificError> {
    let project_id = feature_project_id(conn, feature_id)?;
    require_plan_in_project(conn, project_id, plan_id)?;
    let changed = conn.execute(
        "INSERT OR IGNORE INTO feature_plans (feature_id, plan_id) VALUES (?1, ?2)",
        params![feature_id, plan_id],
    )?;
    Ok(changed > 0)
}

/// Remove a Plan link. NotFound when the Plan was not linked.
pub fn unlink_plan(conn: &Connection, feature_id: i64, plan_id: i64) -> Result<(), LificError> {
    feature_project_id(conn, feature_id)?;
    let changed = conn.execute(
        "DELETE FROM feature_plans WHERE feature_id = ?1 AND plan_id = ?2",
        params![feature_id, plan_id],
    )?;
    if changed == 0 {
        return Err(LificError::NotFound(format!(
            "plan {plan_id} is not linked to feature {feature_id}"
        )));
    }
    Ok(())
}

/// Drop every Feature link of an Issue that is leaving its project, and
/// return the Features it was linked to. Called by the issue move, since a
/// Feature links only Issues of its own project.
pub(crate) fn drop_issue_links(
    conn: &Connection,
    issue_id: i64,
) -> Result<Vec<String>, LificError> {
    let mut stmt = conn.prepare_cached(
        "SELECT p.identifier || '-FEAT-' || f.sequence
         FROM feature_issues fi
         JOIN features f ON f.id = fi.feature_id
         JOIN projects p ON p.id = f.project_id
         WHERE fi.issue_id = ?1
         ORDER BY f.sequence",
    )?;
    let identifiers = stmt
        .query_map(params![issue_id], |row| row.get(0))?
        .collect::<Result<Vec<String>, _>>()?;
    conn.execute(
        "DELETE FROM feature_issues WHERE issue_id = ?1",
        params![issue_id],
    )?;
    Ok(identifiers)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod attachment_tests;
