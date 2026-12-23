//! Milestone checks (migration 082): acceptance, kept apart from the work.
//!
//! Each outcome is a new, permanent row with its verifier, time and
//! evidence; the latest is the check's result. A required check that is
//! failed or pending blocks completion, and the schema enforces that for
//! every caller. Passing the last check never completes anything.

use rusqlite::{Connection, OptionalExtension, params};

use super::super::CachedQuery;
use crate::db::models::*;
use crate::error::LificError;

use super::super::{savepoint, unescape_text};
use super::{milestone_identifier, open_state};

const RESULTS: [&str; 3] = ["pending", "passed", "failed"];

/// Longest evidence link accepted.
const MAX_URL: usize = 2048;

/// The latest result of check `c`, or pending.
const LATEST_RESULT: &str = "COALESCE((SELECT r.result FROM milestone_check_results r
                      WHERE r.check_id = c.id ORDER BY r.id DESC LIMIT 1), 'pending')";

pub fn summary(conn: &Connection, milestone_id: i64) -> Result<MilestoneCheckSummary, LificError> {
    let sql = format!(
        "WITH latest AS (SELECT c.required, {LATEST_RESULT} AS result
                           FROM milestone_checks c WHERE c.milestone_id = ?1)
         SELECT COUNT(*),
                COALESCE(SUM(required), 0),
                COALESCE(SUM(result = 'passed'), 0),
                COALESCE(SUM(result = 'failed'), 0),
                COALESCE(SUM(result = 'pending'), 0),
                COALESCE(SUM(required = 1 AND result <> 'passed'), 0)
         FROM latest"
    );
    Ok(conn.query_row_cached(&sql, params![milestone_id], |row| {
        Ok(MilestoneCheckSummary {
            total: row.get(0)?,
            required: row.get(1)?,
            passed: row.get(2)?,
            failed: row.get(3)?,
            pending: row.get(4)?,
            blocking: row.get(5)?,
        })
    })?)
}

/// Required checks that are not passed, as "PROJ-MS-1-C2 (failed)".
pub(super) fn blocking(conn: &Connection, milestone_id: i64) -> Result<Vec<String>, LificError> {
    let identifier = milestone_identifier(conn, milestone_id)?;
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT c.number, {LATEST_RESULT} FROM milestone_checks c
         WHERE c.milestone_id = ?1 AND c.required = 1 AND {LATEST_RESULT} <> 'passed'
         ORDER BY c.number"
    ))?;
    let rows = stmt
        .query_map(params![milestone_id], |row| {
            Ok(format!(
                "{identifier}-C{} ({})",
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Every check of a milestone with its history, in number order.
pub fn list_checks(
    conn: &Connection,
    milestone_id: i64,
) -> Result<Vec<MilestoneCheck>, LificError> {
    let identifier = milestone_identifier(conn, milestone_id)?;
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT c.id, c.number, c.title, c.description, c.required, {LATEST_RESULT},
                c.created_at, c.updated_at
         FROM milestone_checks c WHERE c.milestone_id = ?1 ORDER BY c.number"
    ))?;
    let mut checks = stmt
        .query_map(params![milestone_id], |row| {
            let number: i64 = row.get(1)?;
            Ok(MilestoneCheck {
                id: row.get(0)?,
                milestone_id,
                number,
                identifier: format!("{identifier}-C{number}"),
                title: row.get(2)?,
                description: row.get(3)?,
                required: row.get(4)?,
                result: row.get(5)?,
                created_at: row.get(6)?,
                updated_at: row.get(7)?,
                history: Vec::new(),
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let mut stmt = conn.prepare_cached(
        "SELECT r.check_id, r.id, r.result, r.note, r.url, a.id, a.filename, a.mime,
                r.verifier, r.transport, r.recorded_at
         FROM milestone_check_results r
         JOIN milestone_checks c ON c.id = r.check_id
         LEFT JOIN attachments a ON a.id = r.attachment_id
         WHERE c.milestone_id = ?1
         ORDER BY r.id DESC",
    )?;
    let mut rows = stmt.query(params![milestone_id])?;
    while let Some(row) = rows.next()? {
        let check_id: i64 = row.get(0)?;
        let attachment = match row.get::<_, Option<i64>>(5)? {
            Some(id) => Some(MilestoneEvidenceFile {
                id,
                filename: row.get(6)?,
                mime: row.get(7)?,
            }),
            None => None,
        };
        if let Some(check) = checks.iter_mut().find(|check| check.id == check_id) {
            check.history.push(MilestoneCheckResult {
                id: row.get(1)?,
                result: row.get(2)?,
                note: row.get(3)?,
                url: row.get(4)?,
                attachment,
                verified_by: row.get(8)?,
                transport: row.get(9)?,
                recorded_at: row.get(10)?,
            });
        }
    }
    Ok(checks)
}

/// One check with its history. NotFound unless it belongs to the milestone.
pub fn get_check(
    conn: &Connection,
    milestone_id: i64,
    check_id: i64,
) -> Result<MilestoneCheck, LificError> {
    list_checks(conn, milestone_id)?
        .into_iter()
        .find(|check| check.id == check_id)
        .ok_or_else(|| {
            LificError::NotFound(format!(
                "check {check_id} not found in milestone {milestone_id}"
            ))
        })
}

fn require_check(conn: &Connection, milestone_id: i64, check_id: i64) -> Result<(), LificError> {
    let found: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM milestone_checks WHERE id = ?1 AND milestone_id = ?2)",
        params![check_id, milestone_id],
        |row| row.get(0),
    )?;
    if found {
        Ok(())
    } else {
        Err(LificError::NotFound(format!(
            "check {check_id} not found in milestone {milestone_id}"
        )))
    }
}

fn has_results(conn: &Connection, check_id: i64) -> Result<bool, LificError> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM milestone_check_results WHERE check_id = ?1)",
        params![check_id],
        |row| row.get(0),
    )?)
}

fn validate_title(title: &str) -> Result<String, LificError> {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return Err(LificError::BadRequest(
            "check title must not be empty".into(),
        ));
    }
    Ok(trimmed.to_string())
}

/// Add a check to a planned or active milestone. Returns its id.
pub fn create_check(
    conn: &Connection,
    milestone_id: i64,
    input: &CreateMilestoneCheck,
) -> Result<i64, LificError> {
    let title = validate_title(&input.title)?;
    open_state(conn, milestone_id)?;
    conn.execute(
        "INSERT INTO milestone_checks (milestone_id, number, title, description, required)
         VALUES (?1, (SELECT check_mark + 1 FROM milestones WHERE id = ?1), ?2, ?3, ?4)",
        params![
            milestone_id,
            title,
            unescape_text(&input.description),
            input.required
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Edit a check's text or requirement.
///
/// Once a check has results its wording is what those results verified,
/// so the title and description are fixed: rewording a passed check would
/// carry the pass to a different criterion. Resending the recorded wording
/// is accepted and changes nothing; a different criterion is a new check.
/// A required check with recorded results also stays required, so a
/// failure cannot be edited out of the way.
pub fn update_check(
    conn: &Connection,
    milestone_id: i64,
    check_id: i64,
    input: &UpdateMilestoneCheck,
) -> Result<(), LificError> {
    let title = input.title.as_deref().map(validate_title).transpose()?;
    let description = input.description.as_deref().map(unescape_text);
    super::super::audited_edit(conn, "update_milestone_check", || {
        let state = open_state(conn, milestone_id)?;
        require_check(conn, milestone_id, check_id)?;
        let (number, old_title, old_description, required): (i64, String, String, bool) = conn
            .query_row(
                "SELECT number, title, description, required FROM milestone_checks WHERE id = ?1",
                params![check_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )?;
        let recorded = has_results(conn, check_id)?;
        let label = format!("{}-C{number}", state.identifier);
        if recorded {
            let retitled = title.as_deref().is_some_and(|t| t != old_title);
            let redescribed = description
                .as_deref()
                .is_some_and(|d| d.trim() != old_description.trim());
            if retitled || redescribed {
                return Err(LificError::Conflict(format!(
                    "{label} has recorded results, so its title and description stay as recorded. \
                     To verify something different, add a new check."
                )));
            }
            if input.required == Some(false) && required {
                return Err(LificError::Conflict(format!(
                    "{label} has recorded results, so it stays required"
                )));
            }
        }
        // With results, the wording matched what is recorded: nothing to write.
        if !recorded {
            if let Some(ref title) = title {
                conn.execute(
                    "UPDATE milestone_checks SET title = ?1 WHERE id = ?2",
                    params![title, check_id],
                )?;
            }
            if let Some(ref description) = description {
                conn.execute(
                    "UPDATE milestone_checks SET description = ?1 WHERE id = ?2",
                    params![description, check_id],
                )?;
            }
        }
        if let Some(required) = input.required {
            conn.execute(
                "UPDATE milestone_checks SET required = ?1 WHERE id = ?2",
                params![required, check_id],
            )?;
        }
        Ok(())
    })
}

/// Remove a check that has no recorded results.
pub fn delete_check(conn: &Connection, milestone_id: i64, check_id: i64) -> Result<(), LificError> {
    let state = open_state(conn, milestone_id)?;
    require_check(conn, milestone_id, check_id)?;
    if has_results(conn, check_id)? {
        return Err(LificError::Conflict(format!(
            "a check of {} with recorded results cannot be removed",
            state.identifier
        )));
    }
    conn.execute(
        "DELETE FROM milestone_checks WHERE id = ?1",
        params![check_id],
    )?;
    Ok(())
}

fn validate_url(url: &str) -> Result<(), LificError> {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://"))
        || url.len() > MAX_URL
        || url.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(LificError::BadRequest(format!(
            "evidence url must be an http or https link of at most {MAX_URL} characters"
        )));
    }
    Ok(())
}

/// Evidence must stay readable to exactly the Milestone's readers. A file
/// qualifies when it is already part of the project (linked from a live
/// issue, page, comment or Feature there, or evidence there already), or
/// when it is the verifier's own upload that is not part of anything yet.
fn require_evidence_attachment(
    conn: &Connection,
    project_id: i64,
    attachment_id: i64,
    verifier: Option<i64>,
) -> Result<(), LificError> {
    let uploader: Option<i64> = conn
        .query_row(
            "SELECT uploader_id FROM attachments WHERE id = ?1",
            params![attachment_id],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| LificError::NotFound(format!("attachment {attachment_id} not found")))?;
    let (in_project, used_anywhere): (bool, bool) = conn.query_row(
        "SELECT
            EXISTS (SELECT 1 FROM attachment_links l
                    LEFT JOIN issues i ON l.entity_type = 'issue' AND i.id = l.entity_id
                                      AND i.deleted_at IS NULL
                    LEFT JOIN pages p ON l.entity_type = 'page' AND p.id = l.entity_id
                                     AND p.deleted_at IS NULL
                    LEFT JOIN comments c ON l.entity_type = 'comment' AND c.id = l.entity_id
                                        AND c.deleted_at IS NULL
                    LEFT JOIN issues ci ON ci.id = c.issue_id AND ci.deleted_at IS NULL
                    LEFT JOIN pages cp ON cp.id = c.page_id AND cp.deleted_at IS NULL
                    WHERE l.attachment_id = ?1
                      AND ?2 IN (i.project_id, p.project_id, ci.project_id, cp.project_id))
            OR EXISTS (SELECT 1 FROM milestone_check_results r
                       JOIN milestone_checks mc ON mc.id = r.check_id
                       JOIN milestones m ON m.id = mc.milestone_id
                       WHERE r.attachment_id = ?1 AND m.project_id = ?2)
            OR EXISTS (SELECT 1 FROM feature_attachments fa
                       JOIN features f ON f.id = fa.feature_id
                       WHERE fa.attachment_id = ?1 AND f.project_id = ?2),
            EXISTS (SELECT 1 FROM attachment_links WHERE attachment_id = ?1)
            OR EXISTS (SELECT 1 FROM feature_attachments WHERE attachment_id = ?1)
            OR EXISTS (SELECT 1 FROM milestone_check_results WHERE attachment_id = ?1)",
        params![attachment_id, project_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if in_project || (!used_anywhere && verifier.is_some() && uploader == verifier) {
        Ok(())
    } else {
        Err(LificError::BadRequest(format!(
            "attachment {attachment_id} is not part of this project; upload it as evidence or attach it to one of the project's issues first"
        )))
    }
}

/// Record an outcome for a check of a planned or active milestone. The
/// verifier is the calling user. Returns the new result's id.
pub fn record_result(
    conn: &Connection,
    milestone_id: i64,
    check_id: i64,
    input: &RecordMilestoneCheckResult,
    verifier: Option<i64>,
) -> Result<i64, LificError> {
    if !RESULTS.contains(&input.result.as_str()) {
        return Err(LificError::BadRequest(format!(
            "invalid check result '{}'. Use pending, passed or failed.",
            input.result
        )));
    }
    let url = input
        .url
        .as_deref()
        .map(str::trim)
        .filter(|url| !url.is_empty());
    if let Some(url) = url {
        validate_url(url)?;
    }
    savepoint(conn, "record_milestone_check", || {
        let state = open_state(conn, milestone_id)?;
        require_check(conn, milestone_id, check_id)?;
        if let Some(attachment_id) = input.attachment_id {
            require_evidence_attachment(conn, state.project_id, attachment_id, verifier)?;
        }
        conn.execute(
            "INSERT INTO milestone_check_results
                 (check_id, result, note, url, attachment_id, verified_by, verifier, transport)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6,
                     (SELECT username FROM users WHERE id = ?6),
                     COALESCE((SELECT transport FROM _actor_state WHERE id = 1), 'system'))",
            params![
                check_id,
                input.result,
                unescape_text(&input.note),
                url,
                input.attachment_id,
                verifier
            ],
        )?;
        Ok(conn.last_insert_rowid())
    })
}

#[cfg(test)]
mod tests;
