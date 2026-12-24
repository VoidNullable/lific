//! LIF-262: attachment metadata + link bookkeeping.
//!
//! Pure data access over the `attachments` / `attachment_links` tables
//! (migration 031). No file I/O and no authorization live here — the API
//! layer (`api::attachments`) owns byte storage (`crate::storage`) and the
//! project-role gate. Bytes are content-addressed on disk; a row here just
//! records the metadata and the `sha256` that points at the blob.

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, params, types::Value};

use crate::db::models::{
    Attachment, AttachmentActor, AttachmentEntity, CommentKind, LinkedEntity, PendingOrphan,
    ProjectAttachment, ProjectAttachmentPage, ProjectAttachmentQuery,
};
use crate::error::LificError;

/// Insert a new attachment metadata row and return it. The caller coordinates
/// this row with the content-addressed blob write in its database transaction.
pub fn create_attachment(
    conn: &Connection,
    sha256: &str,
    filename: &str,
    mime: &str,
    size_bytes: i64,
    uploader_id: Option<i64>,
) -> Result<Attachment, LificError> {
    conn.execute(
        "INSERT INTO attachments (sha256, filename, mime, size_bytes, uploader_id)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![sha256, filename, mime, size_bytes, uploader_id],
    )?;
    get_attachment(conn, conn.last_insert_rowid())
}

/// The column list every attachment read shares, in the order
/// [`row_to_attachment`] expects. Kept in one place so adding a column is a
/// single edit rather than a hunt through four query strings.
const ATTACHMENT_COLUMNS: &str =
    "id, sha256, filename, mime, size_bytes, uploader_id, created_at, width, height, alt_text";

/// Fetch one attachment by id. `NotFound` when it doesn't exist.
pub fn get_attachment(conn: &Connection, id: i64) -> Result<Attachment, LificError> {
    conn.prepare_cached(&format!(
        "SELECT {ATTACHMENT_COLUMNS} FROM attachments WHERE id = ?1"
    ))?
    .query_row(params![id], row_to_attachment)
    .optional()?
    .ok_or_else(|| LificError::NotFound(format!("attachment {id} not found")))
}

/// [`ATTACHMENT_COLUMNS`] with a table alias prefix, for joined queries where
/// bare column names would be ambiguous. Keeps every read on the one shared
/// column list so [`row_to_attachment`] never sees a short row (the exact
/// failure mode that broke `list_for_project` when columns were added).
fn prefixed_attachment_columns(alias: &str) -> String {
    ATTACHMENT_COLUMNS
        .split(", ")
        .map(|c| format!("{alias}.{c}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn row_to_attachment(row: &rusqlite::Row) -> rusqlite::Result<Attachment> {
    let mime: String = row.get(3)?;
    let width: Option<i64> = row.get(7)?;
    let height: Option<i64> = row.get(8)?;
    Ok(Attachment {
        id: row.get(0)?,
        sha256: row.get(1)?,
        filename: row.get(2)?,
        has_thumbnail: crate::storage::expects_thumbnail(&mime, width, height),
        mime,
        size_bytes: row.get(4)?,
        uploader_id: row.get(5)?,
        created_at: row.get(6)?,
        width,
        height,
        alt_text: row.get(9)?,
    })
}

/// Record the decoded pixel dimensions of a raster upload (LIF-418). Called
/// immediately after `create_attachment`, inside the same write transaction,
/// once the bytes have been decoded.
pub fn set_dimensions(
    conn: &Connection,
    id: i64,
    width: i64,
    height: i64,
) -> Result<(), LificError> {
    conn.execute(
        "UPDATE attachments SET width = ?2, height = ?3 WHERE id = ?1",
        params![id, width, height],
    )?;
    Ok(())
}

/// Set (or clear, with `None`) an attachment's accessibility description and
/// return the updated row.
pub fn update_alt_text(
    conn: &Connection,
    id: i64,
    alt_text: Option<&str>,
) -> Result<Attachment, LificError> {
    let changed = conn.execute(
        "UPDATE attachments SET alt_text = ?2 WHERE id = ?1",
        params![id, alt_text],
    )?;
    if changed == 0 {
        return Err(LificError::NotFound(format!("attachment {id} not found")));
    }
    get_attachment(conn, id)
}

/// Every OTHER attachment row pointing at the same bytes. Uploading the same
/// screenshot into two projects produces two rows over one blob, and this is
/// how `GET /api/attachments/{id}/links` finds the twin so a caller can see
/// the file is already in the tracker before uploading a third copy.
pub fn duplicates_of(
    conn: &Connection,
    id: i64,
    sha256: &str,
) -> Result<Vec<Attachment>, LificError> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {ATTACHMENT_COLUMNS} FROM attachments
         WHERE sha256 = ?1 AND id != ?2 ORDER BY id"
    ))?;
    let rows = stmt.query_map(params![sha256, id], row_to_attachment)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

/// The raw `(entity_type, entity_id)` link rows for one attachment, in a
/// stable order.
pub fn links_for_attachment(
    conn: &Connection,
    attachment_id: i64,
) -> Result<Vec<(String, i64)>, LificError> {
    let mut stmt = conn.prepare_cached(
        "SELECT entity_type, entity_id FROM attachment_links
         WHERE attachment_id = ?1 ORDER BY entity_type, entity_id",
    )?;
    let rows = stmt.query_map(params![attachment_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

/// Delete an attachment row by id. Its `attachment_links` rows cascade via the
/// FK. Returns whether a row was removed.
pub fn delete_attachment(conn: &Connection, id: i64) -> Result<bool, LificError> {
    let changed = conn.execute("DELETE FROM attachments WHERE id = ?1", params![id])?;
    Ok(changed > 0)
}

/// Delete an unlinked attachment only if it is still unlinked on this writer
/// connection. The returned hash is safe for the caller to garbage-collect
/// after checking whether another row still shares it.
pub fn delete_orphan_attachment(conn: &Connection, id: i64) -> Result<Option<String>, LificError> {
    conn.query_row(
        "DELETE FROM attachments
         WHERE id = ?1
           AND NOT EXISTS (
               SELECT 1 FROM attachment_links WHERE attachment_id = ?1
           )
           AND NOT EXISTS (
               SELECT 1 FROM milestone_check_results WHERE attachment_id = ?1
           )
           AND NOT EXISTS (
               SELECT 1 FROM feature_attachments WHERE attachment_id = ?1
           )
         RETURNING sha256",
        params![id],
        |row| row.get::<_, String>(0),
    )
    .optional()
    .map_err(Into::into)
}

/// How many `attachments` rows still reference a given content hash. Used by
/// the orphan GC to decide whether the sidecar blob can be removed: bytes are
/// shared across rows, so a file is only deletable when this hits zero.
pub fn count_rows_for_sha(conn: &Connection, sha256: &str) -> Result<i64, LificError> {
    conn.query_row(
        "SELECT COUNT(*) FROM attachments WHERE sha256 = ?1",
        params![sha256],
        |row| row.get(0),
    )
    .map_err(Into::into)
}

// ── Links ────────────────────────────────────────────────────

/// Record that `entity` references `attachment_id`. Idempotent (the composite
/// PK makes a repeat a no-op via ON CONFLICT).
pub fn link_attachment(
    conn: &Connection,
    attachment_id: i64,
    entity: AttachmentEntity,
    entity_id: i64,
) -> Result<(), LificError> {
    conn.execute(
        "INSERT INTO attachment_links (attachment_id, entity_type, entity_id)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(attachment_id, entity_type, entity_id) DO NOTHING",
        params![attachment_id, entity.as_str(), entity_id],
    )?;
    Ok(())
}

/// List the attachments linked to a given entity, newest-linked last (stable
/// display order for the detail-view "Attachments (n)" section).
pub fn list_for_entity(
    conn: &Connection,
    entity: AttachmentEntity,
    entity_id: i64,
) -> Result<Vec<Attachment>, LificError> {
    let columns = prefixed_attachment_columns("a");
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {columns}
         FROM attachments a
         JOIN attachment_links l ON l.attachment_id = a.id
         WHERE l.entity_type = ?1 AND l.entity_id = ?2
         ORDER BY l.created_at, a.id"
    ))?;
    let rows = stmt.query_map(params![entity.as_str(), entity_id], row_to_attachment)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

/// One live comment on an issue or page that references an attachment, as
/// listed by [`list_for_parent_with_comments`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AttachmentCommentRef {
    pub id: i64,
    pub kind: CommentKind,
    pub created_at: String,
}

/// An attachment used by an issue or page, either linked directly
/// (`on_document`) or in one or more of its live comments (`comments`, newest
/// first), or both. Serializes as the ordinary attachment record with those
/// two fields added.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ParentAttachment {
    #[serde(flatten)]
    pub attachment: Attachment,
    pub on_document: bool,
    pub comments: Vec<AttachmentCommentRef>,
}

/// Every attachment an issue or page uses: the directly linked files,
/// followed by the ones only its comments link. One row per attachment id,
/// however many comments reference it.
///
/// Rows linked by the document keep [`list_for_entity`]'s order. Rows linked
/// only by comments follow, ordered by their newest referencing comment,
/// newest first. Each row's `comments` lists the live comments of THIS parent
/// that link it, newest first; a link from another issue's or page's comment
/// is not reported. Deleted comments are left out, and a deleted parent
/// lists nothing from its comments.
///
/// Two statements regardless of how many files or comments there are. The
/// caller resolves the parent and applies the read gate on the same
/// connection, inside the same read transaction.
pub fn list_for_parent_with_comments(
    conn: &Connection,
    entity: AttachmentEntity,
    parent_id: i64,
) -> Result<Vec<ParentAttachment>, LificError> {
    let (parent_column, parent_table) = match entity {
        AttachmentEntity::Issue => ("issue_id", "issues"),
        AttachmentEntity::Page => ("page_id", "pages"),
        AttachmentEntity::Comment => {
            return Err(LificError::BadRequest(
                "include_comments applies to an issue or page, not a comment".into(),
            ));
        }
    };

    let mut rows: Vec<ParentAttachment> = list_for_entity(conn, entity, parent_id)?
        .into_iter()
        .map(|attachment| ParentAttachment {
            attachment,
            on_document: true,
            comments: Vec::new(),
        })
        .collect();
    let mut position: std::collections::HashMap<i64, usize> = rows
        .iter()
        .enumerate()
        .map(|(index, row)| (row.attachment.id, index))
        .collect();

    let columns = prefixed_attachment_columns("a");
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {columns}, c.id, c.kind, c.created_at
         FROM comments c
         JOIN {parent_table} parent ON parent.id = c.{parent_column} AND parent.deleted_at IS NULL
         JOIN attachment_links l ON l.entity_type = 'comment' AND l.entity_id = c.id
         JOIN attachments a ON a.id = l.attachment_id
         WHERE c.{parent_column} = ?1 AND c.deleted_at IS NULL
         ORDER BY c.created_at DESC, c.id DESC, a.id"
    ))?;
    let linked = stmt.query_map(params![parent_id], |row| {
        let attachment = row_to_attachment(row)?;
        let comment = AttachmentCommentRef {
            id: row.get(10)?,
            kind: row.get(11)?,
            created_at: row.get(12)?,
        };
        Ok((attachment, comment))
    })?;
    for item in linked {
        let (attachment, comment) = item?;
        match position.get(&attachment.id) {
            Some(&index) => rows[index].comments.push(comment),
            None => {
                position.insert(attachment.id, rows.len());
                rows.push(ParentAttachment {
                    attachment,
                    on_document: false,
                    comments: vec![comment],
                });
            }
        }
    }
    Ok(rows)
}

/// One place an attachment is used, as a listing names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkLabel {
    /// The issue or page identifier; `PRO-1#c7` for a comment on it.
    pub label: String,
    /// The project it belongs to, so a caller can drop links it has no role
    /// on. `None` for a workspace page.
    pub project_id: Option<i64>,
}

/// Where each of `attachment_ids` is used, in link order. A link whose
/// entity, or whose comment's issue or page, is gone (the orphan sweep has
/// not reached it yet) is left out.
pub fn link_labels(
    conn: &Connection,
    attachment_ids: &[i64],
) -> Result<std::collections::HashMap<i64, Vec<LinkLabel>>, LificError> {
    let mut stmt = conn.prepare_cached(
        "SELECT l.attachment_id, c.id,
                ip.identifier, i.sequence, i.project_id,
                pp.identifier, pg.sequence, pg.project_id, pg.id
         FROM attachment_links l
         LEFT JOIN comments c ON l.entity_type = 'comment' AND c.id = l.entity_id
              AND c.deleted_at IS NULL
         LEFT JOIN issues i ON i.deleted_at IS NULL
              AND i.id = CASE l.entity_type WHEN 'issue' THEN l.entity_id ELSE c.issue_id END
         LEFT JOIN projects ip ON ip.id = i.project_id
         LEFT JOIN pages pg ON pg.deleted_at IS NULL
              AND pg.id = CASE l.entity_type WHEN 'page' THEN l.entity_id ELSE c.page_id END
         LEFT JOIN projects pp ON pp.id = pg.project_id
         WHERE l.attachment_id IN (SELECT value FROM json_each(?1))
         ORDER BY l.attachment_id, l.created_at, l.entity_id, l.entity_type",
    )?;
    let mut rows = stmt.query([super::json_ids(attachment_ids)])?;
    let mut labels = std::collections::HashMap::<i64, Vec<LinkLabel>>::new();
    while let Some(row) = rows.next()? {
        let project: Option<String> = row.get(2)?;
        let (parent, project_id) = match project {
            Some(project) => (issue_identifier(Some(&project), row.get(3)?), row.get(4)?),
            None if row.get::<_, Option<i64>>(8)?.is_some() => (
                page_identifier(row.get::<_, Option<String>>(5)?.as_deref(), row.get(6)?),
                row.get(7)?,
            ),
            None => continue,
        };
        let parent = parent.unwrap_or_default();
        labels.entry(row.get(0)?).or_default().push(LinkLabel {
            label: match row.get::<_, Option<i64>>(1)? {
                Some(comment_id) => format!("{parent}#c{comment_id}"),
                None => parent,
            },
            project_id,
        });
    }
    Ok(labels)
}

/// Every attachment linked to any entity owned by `project_id`, deduplicated
/// (one attachment can be linked into several entities in the same project).
/// Comment links resolve through the comment's parent issue or page, matching
/// how `attachment_allowed_for_project` scopes an attachment to a project.
/// Files kept by one of the project's Features count too.
pub fn list_for_project(conn: &Connection, project_id: i64) -> Result<Vec<Attachment>, LificError> {
    let columns = prefixed_attachment_columns("a");
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {columns}
         FROM attachments a
         WHERE a.id IN (
             SELECT l.attachment_id FROM attachment_links l
             CROSS JOIN issues i ON i.id = l.entity_id
             WHERE l.entity_type = 'issue' AND i.project_id = ?1 AND i.deleted_at IS NULL
             UNION ALL
             SELECT l.attachment_id FROM attachment_links l
             CROSS JOIN pages p ON p.id = l.entity_id
             WHERE l.entity_type = 'page' AND p.project_id = ?1 AND p.deleted_at IS NULL
             UNION ALL
             SELECT l.attachment_id FROM attachment_links l
             CROSS JOIN comments c ON c.id = l.entity_id AND c.deleted_at IS NULL
             LEFT JOIN issues ci ON ci.id = c.issue_id AND ci.deleted_at IS NULL
             LEFT JOIN pages cp ON cp.id = c.page_id AND cp.deleted_at IS NULL
             WHERE l.entity_type = 'comment' AND ?1 IN (ci.project_id, cp.project_id)
             UNION ALL
             SELECT fa.attachment_id FROM feature_attachments fa
             JOIN features f ON f.id = fa.feature_id
             WHERE f.project_id = ?1
         )
         ORDER BY a.id"
    ))?;
    let rows = stmt.query_map(params![project_id], row_to_attachment)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

/// The most distinct `/api/attachments/{id}` references one body may carry
/// (LIF-421).
///
/// Reconciliation is proportional to this number, and it used to be
/// proportional to its square: `Vec::contains` on both sides of the set
/// difference, plus one admissibility query per new id. A 256 KiB body can
/// name tens of thousands of distinct ids, so the cap is what makes a save a
/// bounded amount of work; the batching below is what makes it a cheap one.
///
/// Past the cap the write is **refused**, not truncated. Reconciling a
/// truncated reference set would unlink attachments the body still references,
/// and the orphan sweep deletes an unlinked blob 24 hours later: silent,
/// permanent data loss dressed up as a successful save. Refusing is the only
/// safe answer, so a legacy body past the cap must have its references reduced
/// before it can be edited at all. That is a deliberate, documented corner —
/// 256 distinct attachments in one body is far past anything a person writes.
pub const MAX_BODY_REFERENCES: usize = 256;

/// Replace an entity's link set to exactly the given attachment ids. Adds
/// missing links, removes ones no longer referenced. Called after an
/// issue/page description or a comment is saved, with the ids parsed out of the
/// markdown (`/api/attachments/{id}` references). This is the "re-scan on save"
/// mechanism: the source of truth for which attachments an entity uses is the
/// entity's own text, and this reconciles the join table to match.
///
/// LIF-421: the reconciliation is a set difference over hash sets and two
/// batched statements, not a scan and a query per reference.
pub fn sync_entity_links(
    conn: &Connection,
    entity: AttachmentEntity,
    entity_id: i64,
    referenced_ids: &[i64],
    actor: AttachmentActor,
    project_id: Option<i64>,
) -> Result<(), LificError> {
    // An unattributed write carries no editing caller, so it has nothing to
    // reconcile on anyone's behalf and must not silently drop links either.
    if matches!(actor, AttachmentActor::Unattributed) {
        return Ok(());
    }
    if referenced_ids.len() > MAX_BODY_REFERENCES {
        return Err(LificError::BadRequest(format!(
            "this {} references more than {MAX_BODY_REFERENCES} distinct attachments; \
             reduce them before saving (reconciling a partial set would unlink \
             attachments the text still uses)",
            entity.as_str()
        )));
    }
    let referenced: HashSet<i64> = referenced_ids.iter().copied().collect();

    // Current links for this entity.
    let mut stmt = conn.prepare_cached(
        "SELECT attachment_id FROM attachment_links WHERE entity_type = ?1 AND entity_id = ?2",
    )?;
    let current: HashSet<i64> = stmt
        .query_map(params![entity.as_str(), entity_id], |row| row.get(0))?
        .collect::<Result<HashSet<_>, _>>()?;
    drop(stmt);

    // Remove links whose attachment id is no longer referenced.
    let stale: Vec<i64> = current.difference(&referenced).copied().collect();
    if !stale.is_empty() {
        unlink_all(conn, entity, entity_id, &stale)?;
    }

    // Add newly-referenced links, in the order the body named them so link
    // order stays deterministic. Ids that don't correspond to a real (or
    // reachable) attachment row are skipped rather than linked — a stale or
    // typo'd reference must not create a dangling link — and admissibility is
    // resolved for the whole set in one query.
    let missing: Vec<i64> = referenced_ids
        .iter()
        .copied()
        .filter(|id| !current.contains(id))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    let admissible = admissible_ids(conn, &missing, actor, project_id)?;
    for id in missing.iter().filter(|id| admissible.contains(id)) {
        link_attachment(conn, *id, entity, entity_id)?;
    }
    Ok(())
}

/// Drop several of an entity's links in one statement.
fn unlink_all(
    conn: &Connection,
    entity: AttachmentEntity,
    entity_id: i64,
    attachment_ids: &[i64],
) -> Result<(), LificError> {
    let sql = format!(
        "DELETE FROM attachment_links
          WHERE entity_type = ?1 AND entity_id = ?2
            AND attachment_id IN ({})",
        super::placeholders(attachment_ids.len())
    );
    let mut values: Vec<Box<dyn rusqlite::types::ToSql>> =
        vec![Box::new(entity.as_str().to_owned()), Box::new(entity_id)];
    values.extend(
        attachment_ids
            .iter()
            .map(|id| Box::new(*id) as Box<dyn rusqlite::types::ToSql>),
    );
    let refs: Vec<&dyn rusqlite::types::ToSql> = values.iter().map(|v| v.as_ref()).collect();
    conn.execute(&sql, refs.as_slice())?;
    Ok(())
}

/// Which of `ids` this actor may introduce.
///
/// The one attachment-introduction policy, shared by REST, MCP and the CLI
/// (LIF-409). Before that there were two near-identical predicates, one per
/// transport, which is exactly how two surfaces drift apart.
///
/// An authenticated caller may introduce an attachment only when they uploaded
/// it, they are an administrator, or it is already linked to another entity in
/// the same project. That is what stops a user who can edit one document from
/// guessing another user's unlinked attachment id and importing it. A file one
/// of the project's Features keeps counts as linked in that project.
///
/// A trusted local operator (the direct-SQL CLI) is past every gate the moment
/// they can open the database file, so the check collapses to "does the row
/// exist" — a nonexistent id must still not produce a dangling link.
///
/// LIF-421: resolved for the whole set in one query rather than once per
/// reference, since the correlated `EXISTS` is the expensive half of a save.
/// `ids` is bounded by [`MAX_BODY_REFERENCES`], comfortably inside SQLite's
/// 999-parameter default, so this never needs chunking.
fn admissible_ids(
    conn: &Connection,
    ids: &[i64],
    actor: AttachmentActor,
    project_id: Option<i64>,
) -> Result<HashSet<i64>, LificError> {
    if ids.is_empty() {
        return Ok(HashSet::new());
    }
    let actor = match actor {
        AttachmentActor::Unattributed => return Ok(HashSet::new()),
        // A trusted local operator is past every gate the moment they can open
        // the database file, so the question collapses to "does the row exist".
        AttachmentActor::TrustedLocal => {
            let sql = format!(
                "SELECT id FROM attachments WHERE id IN ({})",
                super::placeholders(ids.len())
            );
            let mut stmt = conn.prepare(&sql)?;
            let values: Vec<&dyn rusqlite::types::ToSql> = ids
                .iter()
                .map(|id| id as &dyn rusqlite::types::ToSql)
                .collect();
            return stmt
                .query_map(values.as_slice(), |row| row.get::<_, i64>(0))?
                .collect::<Result<HashSet<_>, _>>()
                .map_err(Into::into);
        }
        AttachmentActor::Authenticated(actor) => actor,
    };
    // The ids take parameters 1..=n; the three actor parameters follow. All
    // positional, so there is one numbering scheme to keep straight.
    let n = ids.len();
    let sql = format!(
        "SELECT a.id
           FROM attachments a
          WHERE a.id IN ({ids})
            AND (
                ?{is_admin}
                OR a.uploader_id = ?{actor_id}
                OR EXISTS (
                    SELECT 1
                    FROM attachment_links l
                    LEFT JOIN issues i ON l.entity_type = 'issue' AND i.id = l.entity_id
                    LEFT JOIN pages p ON l.entity_type = 'page' AND p.id = l.entity_id
                    LEFT JOIN comments c ON l.entity_type = 'comment' AND c.id = l.entity_id
                    LEFT JOIN issues ci ON ci.id = c.issue_id
                    LEFT JOIN pages cp ON cp.id = c.page_id
                    WHERE l.attachment_id = a.id
                      AND ?{project} IN (
                          i.project_id,
                          p.project_id,
                          ci.project_id,
                          cp.project_id
                      )
                )
                OR EXISTS (
                    SELECT 1 FROM feature_attachments fa
                    JOIN features f ON f.id = fa.feature_id
                    WHERE fa.attachment_id = a.id AND f.project_id = ?{project}
                )
            )",
        ids = super::placeholders(n),
        is_admin = n + 1,
        actor_id = n + 2,
        project = n + 3,
    );
    let mut values: Vec<Box<dyn rusqlite::types::ToSql>> = ids
        .iter()
        .map(|id| Box::new(*id) as Box<dyn rusqlite::types::ToSql>)
        .collect();
    values.push(Box::new(actor.is_admin));
    values.push(Box::new(actor.user_id));
    values.push(Box::new(project_id));
    let bound: Vec<&dyn rusqlite::types::ToSql> = values.iter().map(|v| v.as_ref()).collect();
    let mut stmt = conn.prepare(&sql)?;
    stmt.query_map(bound.as_slice(), |row| row.get::<_, i64>(0))?
        .collect::<Result<HashSet<_>, _>>()
        .map_err(Into::into)
}

/// [`admissible_ids`] for a single attachment.
///
/// Test-only: production reconciliation always has a set in hand and resolves
/// it in one query. Kept so the introduction policy itself stays directly
/// testable, one actor and one attachment at a time.
#[cfg(test)]
fn attachment_admissible(
    conn: &Connection,
    attachment_id: i64,
    actor: AttachmentActor,
    project_id: Option<i64>,
) -> Result<bool, LificError> {
    Ok(admissible_ids(conn, &[attachment_id], actor, project_id)?.contains(&attachment_id))
}

// ── Orphan GC ────────────────────────────────────────────────

/// One collectable orphan: an attachment row with zero links, older than the
/// grace window.
#[derive(Debug, Clone)]
pub struct OrphanAttachment {
    pub id: i64,
}

/// Find attachments with no links whose `created_at` is older than
/// `grace_seconds` ago. Evidence on a milestone check and a file a Feature
/// keeps both count as a use and are never swept. The grace window keeps a just-uploaded attachment
/// (linked a moment later, once its markdown is saved) from being swept out
/// from under an in-progress compose.
pub fn find_orphans(
    conn: &Connection,
    grace_seconds: i64,
) -> Result<Vec<OrphanAttachment>, LificError> {
    let mut stmt = conn.prepare_cached(
        "SELECT a.id
         FROM attachments a
         LEFT JOIN attachment_links l ON l.attachment_id = a.id
         WHERE l.attachment_id IS NULL
           AND NOT EXISTS (SELECT 1 FROM milestone_check_results r WHERE r.attachment_id = a.id)
           AND NOT EXISTS (SELECT 1 FROM feature_attachments fa WHERE fa.attachment_id = a.id)
           AND a.created_at < datetime('now', ?1)",
    )?;
    // A negative grace means "collect everything, even brand-new" (used by
    // tests) — expressed as a positive offset into the future so the
    // `created_at < cutoff` comparison passes for just-created rows. SQLite's
    // datetime modifier needs an explicit sign, and `--1` is invalid, so build
    // the sign ourselves rather than interpolating a bare negative.
    let modifier = if grace_seconds >= 0 {
        format!("-{grace_seconds} seconds")
    } else {
        format!("+{} seconds", -grace_seconds)
    };
    let rows = stmt.query_map(params![modifier], |row| {
        Ok(OrphanAttachment { id: row.get(0)? })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

// ── Project files manager (LIF-418) ──────────────────────────
//
// The per-project Files view answers two questions the detail-view section
// can't: "what is attached anywhere in this project?" and "what did we upload
// that is about to be swept?". Both are pure reads assembled here; the API
// layer owns the Viewer gate.

/// Coarse MIME buckets the files manager filters and iconifies by.
///
/// One SQL expression is the single source of truth: the same CASE both
/// filters rows and labels them in the response, so a filter chip can never
/// select a class the returned rows disagree with.
const MIME_CLASS_SQL: &str = "CASE
        WHEN a.mime LIKE 'image/%' THEN 'image'
        WHEN a.mime LIKE 'video/%' THEN 'video'
        WHEN a.mime LIKE 'audio/%' THEN 'audio'
        WHEN a.mime LIKE 'text/%' THEN 'text'
        WHEN a.mime = 'application/pdf' THEN 'pdf'
        WHEN a.mime IN (
            'application/zip', 'application/gzip', 'application/x-tar',
            'application/x-7z-compressed', 'application/x-bzip2',
            'application/vnd.rar', 'application/x-rar-compressed'
        ) THEN 'archive'
        ELSE 'other'
    END";

/// The accepted `mime_class` filter values, in the order the UI shows them.
pub const MIME_CLASSES: &[&str] = &["image", "video", "audio", "text", "pdf", "archive", "other"];

/// `EXISTS` fragment: does `a` (an `attachments` row) have at least one link
/// reaching `:project_id`? A comment link resolves through the comment's
/// parent issue/page, mirroring `attachment_allowed_for_project`.
fn project_link_exists(filter_entity_type: bool) -> String {
    let entity_clause = if filter_entity_type {
        "AND l.entity_type = :entity_type"
    } else {
        ""
    };
    format!(
        "EXISTS (
             SELECT 1
             FROM attachment_links l
             LEFT JOIN issues   i   ON l.entity_type = 'issue'   AND i.id   = l.entity_id AND i.deleted_at IS NULL
             LEFT JOIN pages    pg  ON l.entity_type = 'page'    AND pg.id  = l.entity_id AND pg.deleted_at IS NULL
             LEFT JOIN comments c   ON l.entity_type = 'comment' AND c.id   = l.entity_id AND c.deleted_at IS NULL
             LEFT JOIN issues   ci  ON ci.id  = c.issue_id AND ci.deleted_at IS NULL
             LEFT JOIN pages    cpg ON cpg.id = c.page_id AND cpg.deleted_at IS NULL
             WHERE l.attachment_id = a.id
               {entity_clause}
               AND :project_id IN (i.project_id, pg.project_id, ci.project_id, cpg.project_id)
         )"
    )
}

/// `ORDER BY` fragment for the listing. Fixed strings only — never
/// interpolated user input.
fn listing_order_clause(sort: Option<&str>, order: Option<&str>) -> Result<String, LificError> {
    let (column, default_desc) = match sort {
        None | Some("created_at") => ("a.created_at", true),
        Some("size") => ("a.size_bytes", true),
        Some("filename") => ("a.filename COLLATE NOCASE", false),
        Some(other) => {
            return Err(LificError::BadRequest(format!(
                "invalid sort '{other}'. Use created_at, size, or filename."
            )));
        }
    };
    let descending = match order {
        None => default_desc,
        Some("desc") => true,
        Some("asc") => false,
        Some(other) => {
            return Err(LificError::BadRequest(format!(
                "invalid order '{other}'. Use asc or desc."
            )));
        }
    };
    // `a.id` is the stable tiebreak so paging can't repeat or skip a row when
    // two files share a timestamp, size, or name.
    Ok(format!(
        "ORDER BY {column} {}, a.id DESC",
        if descending { "DESC" } else { "ASC" }
    ))
}

/// Longest accepted filename search. Stored names stop at 255 characters, and
/// the bound keeps the pattern well under SQLite's own limit.
const MAX_FILENAME_SEARCH: usize = 255;

/// `GLOB` pattern for "contains `needle`, ignoring case".
///
/// `LIKE` and `lower()` only fold ASCII, so `ÜBERSICHT.pdf` would not answer
/// to `übersicht`. Spelling each character as a class of its case variants
/// folds every script, and a class also makes GLOB's own wildcards literal.
fn filename_pattern(needle: &str) -> String {
    fn single(mut chars: impl Iterator<Item = char>) -> Option<char> {
        let first = chars.next()?;
        chars.next().is_none().then_some(first)
    }
    let mut pattern = String::from("*");
    for c in needle.chars() {
        let mut variants = vec![c];
        let upper = single(c.to_uppercase());
        for variant in [
            upper,
            single(c.to_lowercase()),
            upper.and_then(|u| single(u.to_lowercase())),
        ]
        .into_iter()
        .flatten()
        {
            if !variants.contains(&variant) {
                variants.push(variant);
            }
        }
        if variants.len() == 1 && !matches!(c, '*' | '?' | '[') {
            pattern.push(c);
        } else {
            pattern.push('[');
            pattern.extend(variants);
            pattern.push(']');
        }
    }
    pattern.push('*');
    pattern
}

type NamedParams = Vec<(&'static str, Box<dyn rusqlite::ToSql>)>;

/// Bind a `NamedParams` for one `query_map` call.
fn bind(params: &NamedParams) -> Vec<(&str, &dyn rusqlite::ToSql)> {
    params.iter().map(|(k, v)| (*k, v.as_ref())).collect()
}

/// Every attachment linked to any entity in `project_id`, one page at a time,
/// with the aggregate count + byte total for the whole filtered set.
pub fn list_project_attachments(
    conn: &Connection,
    project_id: i64,
    query: &ProjectAttachmentQuery,
) -> Result<ProjectAttachmentPage, LificError> {
    // Validate the enum-ish filters up front so a typo errors instead of
    // silently widening the result set.
    if let Some(class) = query.mime_class.as_deref()
        && !MIME_CLASSES.contains(&class)
    {
        return Err(LificError::BadRequest(format!(
            "invalid mime_class '{class}'. Use one of: {}.",
            MIME_CLASSES.join(", ")
        )));
    }
    if let Some(entity_type) = query.entity_type.as_deref() {
        entity_type
            .parse::<AttachmentEntity>()
            .map_err(LificError::BadRequest)?;
    }
    let search = query.search.as_deref().filter(|s| !s.trim().is_empty());
    if search.is_some_and(|s| s.chars().count() > MAX_FILENAME_SEARCH) {
        return Err(LificError::BadRequest(format!(
            "search is too long. Use at most {MAX_FILENAME_SEARCH} characters."
        )));
    }
    let order_clause = listing_order_clause(query.sort.as_deref(), query.order.as_deref())?;

    let (limit, offset) = super::page(query.limit, query.offset);
    let fetch = super::over_fetch(limit);

    let mut conditions = vec![project_link_exists(query.entity_type.is_some())];
    if search.is_some() {
        conditions.push("a.filename GLOB :search".to_string());
    }
    if query.mime_class.is_some() {
        conditions.push(format!("({MIME_CLASS_SQL}) = :mime_class"));
    }
    if query.uploader.is_some() {
        conditions
            .push("lower(COALESCE(a.imported_author, u.username)) = lower(:uploader)".to_string());
    }
    let where_clause = conditions.join(" AND ");

    let base_params = || -> NamedParams {
        let mut params: NamedParams = vec![(":project_id", Box::new(project_id))];
        if let Some(entity_type) = query.entity_type.clone() {
            params.push((":entity_type", Box::new(entity_type)));
        }
        if let Some(search) = search {
            params.push((":search", Box::new(filename_pattern(search))));
        }
        if let Some(class) = query.mime_class.clone() {
            params.push((":mime_class", Box::new(class)));
        }
        if let Some(uploader) = query.uploader.clone() {
            params.push((":uploader", Box::new(uploader)));
        }
        params
    };

    let sql = format!(
        "SELECT a.id, a.filename, a.mime, ({MIME_CLASS_SQL}) AS mime_class, a.size_bytes,
                a.uploader_id, COALESCE(a.imported_author, u.username),
                COALESCE(a.imported_author, u.display_name), a.created_at,
                a.width, a.height
         FROM attachments a
         LEFT JOIN users u ON u.id = a.uploader_id
         WHERE {where_clause}
         {order_clause}
         LIMIT :limit OFFSET :offset"
    );
    let mut params = base_params();
    params.push((":limit", Box::new(fetch)));
    params.push((":offset", Box::new(offset)));

    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(bind(&params).as_slice(), |row| {
        let mime: String = row.get(2)?;
        let width: Option<i64> = row.get(9)?;
        let height: Option<i64> = row.get(10)?;
        Ok(ProjectAttachment {
            id: row.get(0)?,
            filename: row.get(1)?,
            has_thumbnail: crate::storage::expects_thumbnail(&mime, width, height),
            mime,
            width,
            height,
            mime_class: row.get(3)?,
            size_bytes: row.get(4)?,
            uploader_id: row.get(5)?,
            uploader: row.get(6)?,
            uploader_display_name: row.get(7)?,
            created_at: row.get(8)?,
            entities: Vec::new(),
        })
    })?;
    let page = super::Page::from_over_fetch(rows.collect::<Result<Vec<_>, _>>()?, limit);
    let mut items = page.items;

    // Aggregate header: the whole filtered set, not this page.
    let totals_sql = format!(
        "SELECT COUNT(*), COALESCE(SUM(a.size_bytes), 0)
         FROM attachments a
         LEFT JOIN users u ON u.id = a.uploader_id
         WHERE {where_clause}"
    );
    let totals_params = base_params();
    let (total_count, total_bytes): (i64, i64) =
        conn.query_row(&totals_sql, bind(&totals_params).as_slice(), |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;

    // Independent of the filters, so a chosen uploader never hides the others
    // and a name is offered before any of its rows has been loaded.
    let uploaders_sql = format!(
        "SELECT MIN(name) FROM (
             SELECT COALESCE(a.imported_author, u.username) AS name
             FROM attachments a
             LEFT JOIN users u ON u.id = a.uploader_id
             WHERE {}
         )
         WHERE name IS NOT NULL
         GROUP BY lower(name)
         ORDER BY lower(name)",
        project_link_exists(false)
    );
    let mut stmt = conn.prepare(&uploaders_sql)?;
    let uploaders = stmt
        .query_map(&[(":project_id", &project_id)], |row| row.get(0))?
        .collect::<Result<Vec<String>, _>>()?;

    let ids: Vec<i64> = items.iter().map(|item| item.id).collect();
    let mut entities = linked_entities_in_project(conn, project_id, &ids)?;
    for item in &mut items {
        item.entities = entities.remove(&item.id).unwrap_or_default();
    }

    Ok(ProjectAttachmentPage {
        items,
        has_more: page.has_more,
        total_count,
        total_bytes,
        uploaders,
    })
}

/// Resolve, per attachment id, the entities *in this project* that reference
/// it — identifier and title included, so a row can render navigable chips
/// without a second round trip.
pub fn linked_entities_in_project(
    conn: &Connection,
    project_id: i64,
    attachment_ids: &[i64],
) -> Result<std::collections::HashMap<i64, Vec<LinkedEntity>>, LificError> {
    let mut out: std::collections::HashMap<i64, Vec<LinkedEntity>> =
        std::collections::HashMap::new();
    if attachment_ids.is_empty() {
        return Ok(out);
    }
    // Interpolating the ids is safe: they are i64s we just read out of the
    // database, never caller-supplied text.
    let id_list = attachment_ids
        .iter()
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(",");

    let sql = format!(
        "        SELECT l.attachment_id, l.entity_type, l.entity_id,
                pi.identifier,  i.sequence,   i.title,
                pp.identifier,  pg.sequence,  pg.title,
                c.issue_id, c.page_id,
                cip.identifier, ci.sequence,  ci.title,
                cpp.identifier, cpg.sequence, cpg.title,
                pg.id, cpg.id
         FROM attachment_links l
         LEFT JOIN issues   i   ON l.entity_type = 'issue'   AND i.id   = l.entity_id AND i.deleted_at IS NULL
         LEFT JOIN projects pi  ON pi.id  = i.project_id
         LEFT JOIN pages    pg  ON l.entity_type = 'page'    AND pg.id  = l.entity_id AND pg.deleted_at IS NULL
         LEFT JOIN projects pp  ON pp.id  = pg.project_id
         LEFT JOIN comments c   ON l.entity_type = 'comment' AND c.id   = l.entity_id AND c.deleted_at IS NULL
         LEFT JOIN issues   ci  ON ci.id  = c.issue_id AND ci.deleted_at IS NULL
         LEFT JOIN projects cip ON cip.id = ci.project_id
         LEFT JOIN pages    cpg ON cpg.id = c.page_id AND cpg.deleted_at IS NULL
         LEFT JOIN projects cpp ON cpp.id = cpg.project_id
         WHERE l.attachment_id IN ({id_list})
           AND ?1 IN (i.project_id, pg.project_id, ci.project_id, cpg.project_id)
         ORDER BY l.attachment_id, l.entity_type, l.entity_id"
    );

    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![project_id], |row| {
        let attachment_id: i64 = row.get(0)?;
        let entity_type: String = row.get(1)?;
        let entity_id: i64 = row.get(2)?;
        let issue_project: Option<String> = row.get(3)?;
        let issue_sequence: Option<i64> = row.get(4)?;
        let issue_title: Option<String> = row.get(5)?;
        let page_project: Option<String> = row.get(6)?;
        let page_sequence: Option<i64> = row.get(7)?;
        let page_title: Option<String> = row.get(8)?;
        let comment_issue_id: Option<i64> = row.get(9)?;
        let comment_page_id: Option<i64> = row.get(10)?;
        let comment_issue_project: Option<String> = row.get(11)?;
        let comment_issue_sequence: Option<i64> = row.get(12)?;
        let comment_issue_title: Option<String> = row.get(13)?;
        let comment_page_project: Option<String> = row.get(14)?;
        let comment_page_sequence: Option<i64> = row.get(15)?;
        let comment_page_title: Option<String> = row.get(16)?;
        let page_row_id: Option<i64> = row.get(17)?;
        let comment_page_row_id: Option<i64> = row.get(18)?;

        // A comment carries no identifier or title of its own; it renders as a
        // reference to the issue/page the thread lives on, which is where a
        // click should land.
        let (identifier, title, page) = match entity_type.as_str() {
            "issue" => (
                issue_identifier(issue_project.as_deref(), issue_sequence),
                issue_title.unwrap_or_default(),
                None,
            ),
            "page" => (
                page_identifier(page_project.as_deref(), page_sequence),
                page_title.unwrap_or_default(),
                page_row_id,
            ),
            "comment" if comment_issue_id.is_some() => (
                issue_identifier(comment_issue_project.as_deref(), comment_issue_sequence),
                comment_issue_title.unwrap_or_default(),
                None,
            ),
            "comment" if comment_page_id.is_some() => (
                page_identifier(comment_page_project.as_deref(), comment_page_sequence),
                comment_page_title.unwrap_or_default(),
                comment_page_row_id,
            ),
            _ => (None, String::new(), None),
        };
        Ok((
            attachment_id,
            LinkedEntity {
                entity_type,
                entity_id,
                identifier,
                title,
                page_id: page,
            },
        ))
    })?;

    for row in rows {
        let (attachment_id, entity) = row?;
        out.entry(attachment_id).or_default().push(entity);
    }
    Ok(out)
}

/// `PRJ-42`, or `None` when either half is missing.
pub(crate) fn issue_identifier(project: Option<&str>, sequence: Option<i64>) -> Option<String> {
    match (project, sequence) {
        (Some(project), Some(sequence)) => Some(format!("{project}-{sequence}")),
        _ => None,
    }
}

/// `PRJ-DOC-7`, or the workspace-level `DOC-7` when the page has no project.
pub(crate) fn page_identifier(project: Option<&str>, sequence: Option<i64>) -> Option<String> {
    match (project, sequence) {
        (Some(project), Some(sequence)) => Some(format!("{project}-DOC-{sequence}")),
        (None, Some(sequence)) => Some(format!("DOC-{sequence}")),
        _ => None,
    }
}

/// Uploads by this project's members that carry no links at all and are
/// therefore queued for the orphan sweeper.
///
/// "Orphan" is exactly [`find_orphans`]'s definition (an `attachments` row with
/// no `attachment_links`), minus the grace-window cutoff: the point of this
/// listing is to show the files *before* they vanish, with the countdown, so
/// it deliberately includes rows still inside the window and reports how long
/// each has left. A row with `seconds_until_sweep = 0` is one the sweeper would
/// take on its next pass.
///
/// Scoped by uploader membership because an unlinked attachment belongs to no
/// project yet — the uploader is the only association it has.
pub fn list_project_orphans(
    conn: &Connection,
    project_id: i64,
    grace_seconds: i64,
) -> Result<Vec<PendingOrphan>, LificError> {
    let mut stmt = conn.prepare_cached(
        "SELECT a.id, a.filename, a.mime, a.size_bytes, a.uploader_id, u.username, a.created_at,
                MAX(
                    CAST(strftime('%s', 'now') AS INTEGER)
                        - CAST(strftime('%s', a.created_at) AS INTEGER),
                    0
                ) AS age_seconds
         FROM attachments a
         JOIN project_members m ON m.user_id = a.uploader_id AND m.project_id = ?1
         LEFT JOIN users u ON u.id = a.uploader_id
         LEFT JOIN attachment_links l ON l.attachment_id = a.id
         WHERE l.attachment_id IS NULL
           AND NOT EXISTS (SELECT 1 FROM milestone_check_results r WHERE r.attachment_id = a.id)
           AND NOT EXISTS (SELECT 1 FROM feature_attachments fa WHERE fa.attachment_id = a.id)
         ORDER BY a.created_at ASC, a.id ASC",
    )?;
    let rows = stmt.query_map(params![project_id], |row| {
        let age_seconds: i64 = row.get(7)?;
        Ok(PendingOrphan {
            id: row.get(0)?,
            filename: row.get(1)?,
            mime: row.get(2)?,
            size_bytes: row.get(3)?,
            uploader_id: row.get(4)?,
            uploader: row.get(5)?,
            uploaded_at: row.get(6)?,
            age_seconds,
            seconds_until_sweep: (grace_seconds - age_seconds).max(0),
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

/// Where a search hit on an attachment should send the caller: the project it
/// belongs to and the entity that references it.
#[derive(Debug, Clone)]
pub struct AttachmentLinkTarget {
    pub project_id: Option<i64>,
    pub identifier: Option<String>,
    /// Set when the link resolves to a page (directly or through a page
    /// comment), so a renderer can build a page link rather than an issue one.
    pub page_id: Option<i64>,
}

/// The project an `attachment_links` row resolves to, in terms of the alias
/// set both [`primary_link`] and [`visible_link_scope_sql`] join with. Shared
/// so the "does a visible link exist" test and the "which link do we render"
/// choice can never disagree about what a link's project is.
pub const LINK_PROJECT: &str =
    "COALESCE(i.project_id, pg.project_id, ci.project_id, cpg.project_id)";

/// The joins that resolve an `attachment_links` row (`l`) to its entity, and
/// through that to `LINK_PROJECT`.
const LINK_ENTITY_JOINS: &str =
    "LEFT JOIN issues   i   ON l.entity_type = 'issue'   AND i.id   = l.entity_id
         LEFT JOIN pages    pg  ON l.entity_type = 'page'    AND pg.id  = l.entity_id
         LEFT JOIN comments c   ON l.entity_type = 'comment' AND c.id   = l.entity_id
         LEFT JOIN issues   ci  ON ci.id  = c.issue_id
         LEFT JOIN pages    cpg ON cpg.id = c.page_id";

/// The scope test for one link row: inside `project_id` when the caller
/// narrowed to a project, and inside `visible` when the caller is restricted.
fn link_scope_predicate(
    project_id: Option<i64>,
    visible: Option<&HashSet<i64>>,
) -> (String, Vec<Value>) {
    let mut clauses = Vec::new();
    let mut params = Vec::new();
    if let Some(project_id) = project_id {
        clauses.push(format!("{LINK_PROJECT} = ?"));
        params.push(Value::Integer(project_id));
    }
    let (visibility, ids) = super::project_visibility_sql(LINK_PROJECT, visible);
    clauses.push(visibility);
    params.extend(ids.into_iter().map(Value::Integer));
    (clauses.join(" AND "), params)
}

/// `EXISTS (…)` SQL asserting that the attachment identified by
/// `attachment_column` in the enclosing query has at least one link the caller
/// is allowed to see, plus the values to bind.
///
/// Search splices this into its `WHERE` clause so scope and visibility are
/// settled before `LIMIT`. An attachment with no qualifying link is not a hit
/// at all, which also keeps never-linked uploads out of results.
pub fn visible_link_scope_sql(
    attachment_column: &str,
    project_id: Option<i64>,
    visible: Option<&HashSet<i64>>,
) -> (String, Vec<Value>) {
    let (predicate, params) = link_scope_predicate(project_id, visible);
    let sql = format!(
        "EXISTS (
             SELECT 1
             FROM attachment_links l
             {LINK_ENTITY_JOINS}
             WHERE l.attachment_id = {attachment_column}
               AND {predicate}
         )"
    );
    (sql, params)
}

/// The single entity a search hit should point at, preferring a link inside
/// `prefer_project` when the attachment is used in several places. `None` for
/// an attachment with no links at all — those never surface in search, since
/// there is no project to authorize them against.
pub fn primary_link(
    conn: &Connection,
    attachment_id: i64,
    prefer_project: Option<i64>,
) -> Result<Option<AttachmentLinkTarget>, LificError> {
    select_link(conn, attachment_id, prefer_project, "1=1", Vec::new())
}

/// [`primary_link`] restricted to links the caller may see.
///
/// The difference matters for a file shared between a visible and a hidden
/// project: preferring a visible link is not enough, because the fallback
/// would render the hidden project's identifier and leak both the entity's
/// existence and its title. Here `project_id` and `visible` are hard filters
/// on the candidate set, so an out-of-scope link can never be chosen — it can
/// only make the hit disappear, which is what the same filters already did in
/// SQL when the row was selected.
pub fn visible_primary_link(
    conn: &Connection,
    attachment_id: i64,
    project_id: Option<i64>,
    visible: Option<&HashSet<i64>>,
) -> Result<Option<AttachmentLinkTarget>, LificError> {
    if visible.is_none() {
        // Nothing is hidden from this caller, so there is nothing to filter
        // out: the plain preference resolution already lands on a
        // `project_id` link when one exists, and the row would not have been
        // selected unless one did.
        return primary_link(conn, attachment_id, project_id);
    }
    let (predicate, params) = link_scope_predicate(project_id, visible);
    select_link(conn, attachment_id, project_id, &predicate, params)
}

fn select_link(
    conn: &Connection,
    attachment_id: i64,
    prefer_project: Option<i64>,
    predicate: &str,
    predicate_params: Vec<Value>,
) -> Result<Option<AttachmentLinkTarget>, LificError> {
    let sql = format!(
        "SELECT {LINK_PROJECT} AS project_id,
                l.entity_type,
                pi.identifier,  i.sequence,
                pp.identifier,  pg.sequence,  pg.id,
                c.issue_id, c.page_id,
                cip.identifier, ci.sequence,
                cpp.identifier, cpg.sequence, cpg.id
         FROM attachment_links l
         LEFT JOIN issues   i   ON l.entity_type = 'issue'   AND i.id   = l.entity_id
         LEFT JOIN projects pi  ON pi.id  = i.project_id
         LEFT JOIN pages    pg  ON l.entity_type = 'page'    AND pg.id  = l.entity_id
         LEFT JOIN projects pp  ON pp.id  = pg.project_id
         LEFT JOIN comments c   ON l.entity_type = 'comment' AND c.id   = l.entity_id
         LEFT JOIN issues   ci  ON ci.id  = c.issue_id
         LEFT JOIN projects cip ON cip.id = ci.project_id
         LEFT JOIN pages    cpg ON cpg.id = c.page_id
         LEFT JOIN projects cpp ON cpp.id = cpg.project_id
         WHERE l.attachment_id = ?
           AND {predicate}
         ORDER BY
             CASE WHEN {LINK_PROJECT} = ? THEN 0 ELSE 1 END,
             l.entity_type, l.entity_id
         LIMIT 1"
    );
    // Every placeholder is positional and bound in SQL text order: the
    // attachment, then the scope predicate's ids, then the preferred project.
    let mut values = vec![Value::Integer(attachment_id)];
    values.extend(predicate_params);
    values.push(prefer_project.map_or(Value::Null, Value::Integer));

    let mut stmt = conn.prepare_cached(&sql)?;
    let target = stmt
        .query_row(rusqlite::params_from_iter(values), |row| {
            let project_id: Option<i64> = row.get(0)?;
            let entity_type: String = row.get(1)?;
            let issue_project: Option<String> = row.get(2)?;
            let issue_sequence: Option<i64> = row.get(3)?;
            let page_project: Option<String> = row.get(4)?;
            let page_sequence: Option<i64> = row.get(5)?;
            let page_id: Option<i64> = row.get(6)?;
            let comment_issue_id: Option<i64> = row.get(7)?;
            let comment_page_id: Option<i64> = row.get(8)?;
            let comment_issue_project: Option<String> = row.get(9)?;
            let comment_issue_sequence: Option<i64> = row.get(10)?;
            let comment_page_project: Option<String> = row.get(11)?;
            let comment_page_sequence: Option<i64> = row.get(12)?;
            let comment_page_row_id: Option<i64> = row.get(13)?;

            let (identifier, page) = match entity_type.as_str() {
                "issue" => (
                    issue_identifier(issue_project.as_deref(), issue_sequence),
                    None,
                ),
                "page" => (
                    page_identifier(page_project.as_deref(), page_sequence),
                    page_id,
                ),
                "comment" if comment_issue_id.is_some() => (
                    issue_identifier(comment_issue_project.as_deref(), comment_issue_sequence),
                    None,
                ),
                "comment" if comment_page_id.is_some() => (
                    page_identifier(comment_page_project.as_deref(), comment_page_sequence),
                    comment_page_row_id,
                ),
                _ => (None, None),
            };
            Ok(AttachmentLinkTarget {
                project_id,
                identifier,
                page_id: page,
            })
        })
        .optional()?;
    Ok(target)
}

// ── Attachment search index (LIF-418, migration 042) ─────────

/// Upper bound on the text we pull into the search index for one attachment.
/// Filenames are always indexed; contents only for `text/*` uploads at or
/// under this size, so a 40 MB log can't bloat the FTS table.
pub const MAX_EXTRACT_BYTES: i64 = 512 * 1024;

/// Whether an upload's contents should be extracted into `attachments_fts`.
pub fn is_extractable(mime: &str, size_bytes: i64) -> bool {
    mime.starts_with("text/") && size_bytes <= MAX_EXTRACT_BYTES
}

/// Store an attachment's extracted text in the FTS index. The row itself is
/// created by migration 042's insert trigger, so this only fills the column
/// in; a missing row (an attachment deleted mid-flight) is a silent no-op.
pub fn set_extracted_text(
    conn: &Connection,
    attachment_id: i64,
    text: &str,
) -> Result<(), LificError> {
    conn.execute(
        "UPDATE attachments_fts SET extracted_text = ?1 WHERE attachment_id = ?2",
        params![text, attachment_id],
    )?;
    Ok(())
}

/// Text attachments whose contents are not in the index yet: uploads that
/// predate migration 042, or ones whose extraction failed. Returns
/// `(id, sha256)` so the caller can read the blob and index it.
///
/// Runs at every server start. An FTS table has no index on `attachment_id`,
/// so the subquery must not depend on the row: this way it is read once, and
/// not once per text attachment.
pub fn unindexed_text_attachments(conn: &Connection) -> Result<Vec<(i64, String)>, LificError> {
    let mut stmt = conn.prepare(
        "SELECT a.id, a.sha256
         FROM attachments a
         WHERE a.mime LIKE 'text/%'
           AND a.size_bytes <= ?1
           AND a.id NOT IN (
               SELECT f.attachment_id FROM attachments_fts f
               WHERE f.extracted_text <> ''
           )
         ORDER BY a.id",
    )?;
    let rows = stmt.query_map(params![MAX_EXTRACT_BYTES], |row| {
        Ok((row.get(0)?, row.get(1)?))
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

/// Parse `/api/attachments/{id}` references out of a markdown body, returning
/// the distinct attachment ids it mentions. Matches both image embeds
/// (`![alt](/api/attachments/12)`) and link chips (`[file](/api/attachments/12)`),
/// plus a bare occurrence of the path, so re-scan-on-save catches every form
/// the composer can insert.
pub fn parse_referenced_ids(markdown: &str) -> Vec<i64> {
    let mut ids = Vec::new();
    // Hash dedup, not `Vec::contains` (LIF-421): a body repeating references
    // made the scan quadratic in the number of occurrences, which is the one
    // thing a 256 KiB attacker-controlled body can turn into real CPU.
    let mut seen: HashSet<i64> = HashSet::new();
    let needle = "/api/attachments/";
    let bytes = markdown.as_bytes();
    let mut search_from = 0;
    while let Some(rel) = markdown[search_from..].find(needle) {
        let start = search_from + rel + needle.len();
        // Consume the run of ASCII digits following the path.
        let mut end = start;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
        if end > start
            && let Ok(id) = markdown[start..end].parse::<i64>()
            && seen.insert(id)
        {
            ids.push(id);
            // One past the cap is enough to prove the body is over it, and
            // stopping there bounds the scan. `sync_entity_links` turns that
            // extra id into the refusal.
            if ids.len() > MAX_BODY_REFERENCES {
                return ids;
            }
        }
        search_from = end.max(search_from + rel + needle.len());
    }
    ids
}

/// Re-scan an entity's markdown body for `/api/attachments/{id}` references
/// and reconcile the link table to match (LIF-262 "re-scan on save").
///
/// LIF-409: called from inside the issue/page/comment write itself, in the
/// same savepoint that stored the body, rather than being re-implemented once
/// per transport. The entity's own text is the source of truth for which
/// attachments it uses; this makes the join table agree, admitting new
/// references only as far as `actor` reaches.
pub fn sync_links(
    conn: &Connection,
    entity: AttachmentEntity,
    entity_id: i64,
    markdown: &str,
    actor: AttachmentActor,
    project_id: Option<i64>,
) -> Result<(), LificError> {
    if matches!(actor, AttachmentActor::Unattributed) {
        return Ok(());
    }
    let ids = parse_referenced_ids(markdown);
    sync_entity_links(conn, entity, entity_id, &ids, actor, project_id)
}

// ── Feature attachments (migration 083) ──────────────────────

/// Reconcile the files a Feature keeps with the `/api/attachments/{id}`
/// references in its description.
///
/// A Feature keeps its files in `feature_attachments` rather than
/// `attachment_links`, but the rules are the ones [`sync_links`] applies to an
/// issue or page: a reference the text no longer makes is dropped, and a new
/// reference is kept only when [`admissible_ids`] lets this actor introduce
/// it. A reference to a file the actor may not introduce, or to no file at
/// all, is left in the text and kept by nothing.
///
/// An unattributed write has no actor to check, so it cannot keep anything.
/// Unlike an issue or page, which leave their links alone then, a Feature
/// refuses an unattributed write that adds a reference to an existing file it
/// does not keep yet: saving it would report success while the orphan sweep
/// deleted the file a day later.
pub fn sync_feature_links(
    conn: &Connection,
    feature_id: i64,
    project_id: i64,
    markdown: &str,
    actor: AttachmentActor,
) -> Result<(), LificError> {
    let referenced_ids = parse_referenced_ids(markdown);
    if referenced_ids.len() > MAX_BODY_REFERENCES {
        return Err(LificError::BadRequest(format!(
            "this feature references more than {MAX_BODY_REFERENCES} distinct attachments; \
             reduce them before saving"
        )));
    }
    let referenced: HashSet<i64> = referenced_ids.iter().copied().collect();

    let mut stmt =
        conn.prepare_cached("SELECT attachment_id FROM feature_attachments WHERE feature_id = ?1")?;
    let current: HashSet<i64> = stmt
        .query_map(params![feature_id], |row| row.get(0))?
        .collect::<Result<HashSet<_>, _>>()?;
    drop(stmt);

    let missing: Vec<i64> = referenced_ids
        .iter()
        .copied()
        .filter(|id| !current.contains(id))
        .collect();

    if matches!(actor, AttachmentActor::Unattributed) {
        // "Does the row exist" is exactly what the trusted-local policy asks.
        let existing = admissible_ids(conn, &missing, AttachmentActor::TrustedLocal, None)?;
        let mut unkept: Vec<i64> = missing
            .iter()
            .copied()
            .filter(|id| existing.contains(id))
            .collect();
        if unkept.is_empty() {
            return Ok(());
        }
        unkept.sort_unstable();
        let ids = unkept
            .iter()
            .map(i64::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        return Err(LificError::BadRequest(format!(
            "this write cannot keep attachments for a feature, so it would lose attachment {ids}; \
             save the description as a signed-in user"
        )));
    }

    let stale: Vec<i64> = current.difference(&referenced).copied().collect();
    if !stale.is_empty() {
        let sql = format!(
            "DELETE FROM feature_attachments WHERE feature_id = ? AND attachment_id IN ({})",
            super::placeholders(stale.len())
        );
        let mut values = vec![Value::Integer(feature_id)];
        values.extend(stale.iter().map(|id| Value::Integer(*id)));
        conn.execute(&sql, rusqlite::params_from_iter(values))?;
    }

    if missing.is_empty() {
        return Ok(());
    }
    let admissible = admissible_ids(conn, &missing, actor, Some(project_id))?;
    let mut insert = conn.prepare_cached(
        "INSERT INTO feature_attachments (feature_id, attachment_id) VALUES (?1, ?2)
         ON CONFLICT(feature_id, attachment_id) DO NOTHING",
    )?;
    for id in missing.iter().filter(|id| admissible.contains(id)) {
        insert.execute(params![feature_id, id])?;
    }
    Ok(())
}

/// Every project whose Features keep this attachment.
pub fn feature_project_ids(conn: &Connection, attachment_id: i64) -> Result<Vec<i64>, LificError> {
    let mut stmt = conn.prepare_cached(
        "SELECT DISTINCT f.project_id
         FROM feature_attachments fa
         JOIN features f ON f.id = fa.feature_id
         WHERE fa.attachment_id = ?1
         ORDER BY f.project_id",
    )?;
    let rows = stmt.query_map(params![attachment_id], |row| row.get(0))?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::models::CreateProject;
    use crate::db::{self, queries};

    fn test_sha(label: &str) -> String {
        crate::storage::AttachmentStore::hash_bytes(label.as_bytes())
    }

    fn test_db() -> db::DbPool {
        db::open_memory().expect("test db")
    }

    fn seed_user(conn: &Connection, username: &str) -> i64 {
        conn.execute(
            "INSERT INTO users (username, email, password_hash, display_name, is_admin, is_bot)
             VALUES (?1, ?2, 'x', ?1, 0, 0)",
            params![username, format!("{username}@test.local")],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    fn seed_issue(conn: &Connection) -> i64 {
        let project = queries::create_project(
            conn,
            &CreateProject {
                name: "Att".into(),
                identifier: "ATT".into(),
                ..Default::default()
            },
        )
        .unwrap();
        queries::create_issue(
            conn,
            &crate::db::models::CreateIssue {
                project_id: project.id,
                title: "i".into(),
                description: String::new(),
                status: crate::db::models::Status::Todo,
                priority: crate::db::models::Priority::Medium,
                module_id: None,
                start_date: None,
                target_date: None,
                labels: vec![],
                source: None,
                ..Default::default()
            },
        )
        .unwrap()
        .id
    }

    #[test]
    fn create_get_delete_roundtrip() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let uploader = seed_user(&conn, "up");
        let att = create_attachment(
            &conn,
            &test_sha("abc123"),
            "shot.png",
            "image/png",
            42,
            Some(uploader),
        )
        .unwrap();
        assert_eq!(att.filename, "shot.png");
        assert_eq!(att.size_bytes, 42);

        let fetched = get_attachment(&conn, att.id).unwrap();
        assert_eq!(fetched.sha256, test_sha("abc123"));

        assert!(delete_attachment(&conn, att.id).unwrap());
        assert!(get_attachment(&conn, att.id).is_err());
    }

    #[test]
    fn parent_listing_merges_comment_links_once_per_file() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let user = seed_user(&conn, "writer");
        let issue = seed_issue(&conn);
        let comment = |at: &str| {
            conn.execute(
                "INSERT INTO comments (issue_id, user_id, content, created_at)
                 VALUES (?1, ?2, 'c', ?3)",
                params![issue, user, at],
            )
            .unwrap();
            conn.last_insert_rowid()
        };
        let older = comment("2026-01-01 10:00:00");
        let newer = comment("2026-01-01 11:00:00");
        let gone = comment("2026-01-01 12:00:00");
        let file = |label: &str| {
            create_attachment(&conn, &test_sha(label), label, "text/plain", 1, None)
                .unwrap()
                .id
        };
        let direct = file("direct");
        let both = file("both");
        let comment_only = file("comment-only");
        let removed = file("removed");
        link_attachment(&conn, direct, AttachmentEntity::Issue, issue).unwrap();
        link_attachment(&conn, both, AttachmentEntity::Issue, issue).unwrap();
        for comment_id in [older, newer] {
            link_attachment(&conn, both, AttachmentEntity::Comment, comment_id).unwrap();
            link_attachment(&conn, comment_only, AttachmentEntity::Comment, comment_id).unwrap();
        }
        link_attachment(&conn, removed, AttachmentEntity::Comment, gone).unwrap();
        queries::comments::delete_comment(&conn, gone).unwrap();

        let rows = list_for_parent_with_comments(&conn, AttachmentEntity::Issue, issue).unwrap();
        let summary: Vec<(i64, bool, Vec<i64>)> = rows
            .iter()
            .map(|row| {
                (
                    row.attachment.id,
                    row.on_document,
                    row.comments.iter().map(|c| c.id).collect(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                (direct, true, vec![]),
                (both, true, vec![newer, older]),
                (comment_only, false, vec![newer, older]),
            ]
        );

        // A deleted parent contributes no comment links even if asked directly.
        queries::delete_issue(&conn, issue).unwrap();
        let rows = list_for_parent_with_comments(&conn, AttachmentEntity::Issue, issue).unwrap();
        assert!(rows.iter().all(|row| row.comments.is_empty()));

        assert!(matches!(
            list_for_parent_with_comments(&conn, AttachmentEntity::Comment, older),
            Err(LificError::BadRequest(_))
        ));
    }

    #[test]
    fn attachment_scope_uses_actor_identity_and_admin_status() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let uploader_id = seed_user(&conn, "uploader");
        let attachment = create_attachment(
            &conn,
            &test_sha("owned"),
            "owned.txt",
            "text/plain",
            1,
            Some(uploader_id),
        )
        .unwrap();

        let authenticated = |user_id, is_admin| {
            AttachmentActor::Authenticated(crate::db::models::CommentActor { user_id, is_admin })
        };
        let uploader = authenticated(uploader_id, false);
        let stranger = authenticated(uploader_id + 1, false);
        let admin = authenticated(uploader_id + 1, true);

        assert!(attachment_admissible(&conn, attachment.id, uploader, None).unwrap());
        assert!(!attachment_admissible(&conn, attachment.id, stranger, None).unwrap());
        assert!(attachment_admissible(&conn, attachment.id, admin, None).unwrap());
        assert!(!attachment_admissible(&conn, i64::MAX, admin, None).unwrap());

        // LIF-409: the direct-SQL operator is past every gate that could apply
        // — they can INSERT the link row by hand — so the policy collapses to
        // "does the attachment exist". A nonexistent id must still be refused,
        // or a typo in a body would create a dangling link.
        assert!(
            attachment_admissible(&conn, attachment.id, AttachmentActor::TrustedLocal, None)
                .unwrap()
        );
        assert!(
            !attachment_admissible(&conn, i64::MAX, AttachmentActor::TrustedLocal, None).unwrap()
        );

        // And an unattributed write introduces nothing at all.
        assert!(
            !attachment_admissible(&conn, attachment.id, AttachmentActor::Unattributed, None)
                .unwrap()
        );
    }

    #[test]
    fn linking_is_idempotent_and_unlink_clears_it() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let issue = seed_issue(&conn);
        let att = create_attachment(&conn, &test_sha("h1"), "a.pdf", "application/pdf", 10, None)
            .unwrap();

        assert!(
            list_for_entity(&conn, AttachmentEntity::Issue, issue)
                .unwrap()
                .is_empty()
        );
        link_attachment(&conn, att.id, AttachmentEntity::Issue, issue).unwrap();
        link_attachment(&conn, att.id, AttachmentEntity::Issue, issue).unwrap(); // idempotent

        let listed = list_for_entity(&conn, AttachmentEntity::Issue, issue).unwrap();
        assert_eq!(
            listed.len(),
            1,
            "the second link must not duplicate the row"
        );
        assert_eq!(listed[0].id, att.id);

        unlink_all(&conn, AttachmentEntity::Issue, issue, &[att.id]).unwrap();
        assert!(
            list_for_entity(&conn, AttachmentEntity::Issue, issue)
                .unwrap()
                .is_empty()
        );
        // With no links left the attachment is collectable by the orphan GC.
        assert_eq!(find_orphans(&conn, -1).unwrap().len(), 1);
    }

    #[test]
    fn dedup_count_rows_for_sha() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        create_attachment(&conn, &test_sha("same"), "a.png", "image/png", 1, None).unwrap();
        create_attachment(&conn, &test_sha("same"), "b.png", "image/png", 1, None).unwrap();
        assert_eq!(count_rows_for_sha(&conn, &test_sha("same")).unwrap(), 2);
    }

    /// LIF-409: reconciliation now runs inside `create_issue`'s own savepoint,
    /// which is the whole point — a link that cannot be written must take the
    /// issue down with it rather than leaving a row whose body references an
    /// attachment the join table has never heard of. The transports used to do
    /// this afterwards, where only their own transaction covered it, and the
    /// CLI had no transaction at all.
    #[test]
    fn a_failed_link_rolls_back_the_issue_that_referenced_it() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let issue = seed_issue(&conn);
        let project_id = queries::get_issue(&conn, issue).unwrap().project_id;
        let attachment =
            create_attachment(&conn, &test_sha("boom"), "b.png", "image/png", 1, None).unwrap();

        conn.execute_batch(
            "CREATE TEMP TRIGGER fail_attachment_link BEFORE INSERT ON attachment_links
             BEGIN SELECT RAISE(ABORT, 'link write failed'); END",
        )
        .unwrap();

        let before: i64 = conn
            .query_row("SELECT COUNT(*) FROM issues", [], |row| row.get(0))
            .unwrap();
        let failed = queries::create_issue(
            &conn,
            &crate::db::models::CreateIssue {
                project_id,
                title: "references a doomed link".into(),
                description: format!("![x](/api/attachments/{})", attachment.id),
                attachments: AttachmentActor::TrustedLocal,
                ..Default::default()
            },
        );
        assert!(failed.is_err(), "the link failure must fail the write");
        let after: i64 = conn
            .query_row("SELECT COUNT(*) FROM issues", [], |row| row.get(0))
            .unwrap();
        assert_eq!(
            before, after,
            "no half-created issue may survive a failed link"
        );
    }

    /// LIF-409: the hydrating read is inside the savepoint too. `get_issue`
    /// joins `projects`, so a project that vanishes mid-write makes the final
    /// read fail — and that failure has to take the row with it. Hydrating
    /// after the savepoint released would commit the issue and still report an
    /// error, telling the caller one thing and the database another.
    #[test]
    fn a_failed_hydrating_read_rolls_the_write_back() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let issue = seed_issue(&conn);
        let project_id = queries::get_issue(&conn, issue).unwrap().project_id;

        // Make the issue unreadable the instant it is written: `get_issue`
        // filters tombstones, so the trigger's tombstone turns the hydrating
        // read into a NotFound.
        conn.execute_batch(
            "CREATE TEMP TRIGGER tombstone_new_issue AFTER INSERT ON issues
             BEGIN UPDATE issues SET deleted_at = datetime('now') WHERE id = NEW.id; END",
        )
        .unwrap();

        let before: i64 = conn
            .query_row("SELECT COUNT(*) FROM issues", [], |row| row.get(0))
            .unwrap();
        let failed = queries::create_issue(
            &conn,
            &crate::db::models::CreateIssue {
                project_id,
                title: "unreadable the moment it exists".into(),
                ..Default::default()
            },
        );
        assert!(
            matches!(failed, Err(LificError::NotFound(_))),
            "a failed hydrating read must surface as an error"
        );
        let after: i64 = conn
            .query_row("SELECT COUNT(*) FROM issues", [], |row| row.get(0))
            .unwrap();
        assert_eq!(
            before, after,
            "and must roll the row it could not read back out"
        );
    }

    #[test]
    fn sync_entity_links_reconciles() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let issue = seed_issue(&conn);
        let a = create_attachment(&conn, &test_sha("a"), "a.png", "image/png", 1, None).unwrap();
        let b = create_attachment(&conn, &test_sha("b"), "b.png", "image/png", 1, None).unwrap();
        let c = create_attachment(&conn, &test_sha("c"), "c.png", "image/png", 1, None).unwrap();

        // Start linking a + b.
        sync_entity_links(
            &conn,
            AttachmentEntity::Issue,
            issue,
            &[a.id, b.id],
            AttachmentActor::TrustedLocal,
            Some(1),
        )
        .unwrap();
        let ids: Vec<i64> = list_for_entity(&conn, AttachmentEntity::Issue, issue)
            .unwrap()
            .into_iter()
            .map(|x| x.id)
            .collect();
        assert_eq!(ids, vec![a.id, b.id]);

        // Re-sync to b + c: a is unlinked, c is added.
        sync_entity_links(
            &conn,
            AttachmentEntity::Issue,
            issue,
            &[b.id, c.id],
            AttachmentActor::TrustedLocal,
            Some(1),
        )
        .unwrap();
        let mut ids: Vec<i64> = list_for_entity(&conn, AttachmentEntity::Issue, issue)
            .unwrap()
            .into_iter()
            .map(|x| x.id)
            .collect();
        ids.sort();
        let mut want = vec![b.id, c.id];
        want.sort();
        assert_eq!(ids, want);
    }

    #[test]
    fn sync_ignores_nonexistent_ids() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let issue = seed_issue(&conn);
        // 99999 doesn't exist — must not create a dangling link.
        sync_entity_links(
            &conn,
            AttachmentEntity::Issue,
            issue,
            &[99999],
            AttachmentActor::TrustedLocal,
            Some(1),
        )
        .unwrap();
        assert!(
            list_for_entity(&conn, AttachmentEntity::Issue, issue)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn attachment_metadata_rejects_invalid_hash_and_mime() {
        let pool = test_db();
        let conn = pool.write().unwrap();

        assert!(create_attachment(&conn, "../outside", "file.png", "image/png", 1, None,).is_err());
        assert!(
            create_attachment(
                &conn,
                &test_sha("valid"),
                "file.bin",
                "application/octet-stream",
                1,
                None,
            )
            .is_err()
        );
    }

    #[test]
    fn sync_does_not_import_unlinked_attachment_from_another_user() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let owner = seed_user(&conn, "owner");
        let editor = seed_user(&conn, "editor");
        let editor_actor = AttachmentActor::Authenticated(crate::db::models::CommentActor {
            user_id: editor,
            is_admin: false,
        });
        let issue = seed_issue(&conn);
        let att = create_attachment(
            &conn,
            &test_sha("foreign"),
            "f.png",
            "image/png",
            1,
            Some(owner),
        )
        .unwrap();

        sync_entity_links(
            &conn,
            AttachmentEntity::Issue,
            issue,
            &[att.id],
            editor_actor,
            Some(1),
        )
        .unwrap();
        assert!(
            list_for_entity(&conn, AttachmentEntity::Issue, issue)
                .unwrap()
                .is_empty()
        );

        // Once the owner has placed the attachment in the same project, a
        // maintainer editing another entity in that project may reference it.
        link_attachment(&conn, att.id, AttachmentEntity::Issue, issue).unwrap();
        let second = queries::create_issue(
            &conn,
            &crate::db::models::CreateIssue {
                project_id: queries::get_issue(&conn, issue).unwrap().project_id,
                title: "second".into(),
                description: String::new(),
                status: crate::db::models::Status::Todo,
                priority: crate::db::models::Priority::Medium,
                module_id: None,
                start_date: None,
                target_date: None,
                labels: vec![],
                source: None,
                ..Default::default()
            },
        )
        .unwrap()
        .id;
        sync_entity_links(
            &conn,
            AttachmentEntity::Issue,
            second,
            &[att.id],
            editor_actor,
            Some(1),
        )
        .unwrap();
        assert_eq!(
            list_for_entity(&conn, AttachmentEntity::Issue, second)
                .unwrap()
                .len(),
            1
        );
    }

    /// A reference set can be part authorized and part not, and the two
    /// outcomes are decided one attachment at a time. Committed, that is the
    /// documented filtering: the allowed reference links, the unauthorized one
    /// is dropped in silence. Aborted, it is all or nothing — the caller must
    /// never be able to observe the allowed half of a save whose gate went on
    /// to deny, which is why the filter and the link writes run on the
    /// connection that owns the transaction rather than one of their own.
    #[test]
    fn a_partly_authorized_reference_set_commits_or_rolls_back_whole() {
        let pool = test_db();
        let (issue, project_id, editor, mine, theirs) = {
            let conn = pool.write().unwrap();
            let owner = seed_user(&conn, "owner");
            let editor = seed_user(&conn, "editor");
            let issue = seed_issue(&conn);
            let project_id = queries::get_issue(&conn, issue).unwrap().project_id;
            let mine = create_attachment(
                &conn,
                &test_sha("mine"),
                "m.png",
                "image/png",
                1,
                Some(editor),
            )
            .unwrap();
            let theirs = create_attachment(
                &conn,
                &test_sha("theirs"),
                "t.png",
                "image/png",
                1,
                Some(owner),
            )
            .unwrap();
            (issue, project_id, editor, mine.id, theirs.id)
        };
        let editor_actor = AttachmentActor::Authenticated(crate::db::models::CommentActor {
            user_id: editor,
            is_admin: false,
        });

        // Abort after the set is reconciled, standing in for the in-transaction
        // gate denying: nothing at all is left behind, not even the half that
        // was allowed.
        let denied: Result<(), LificError> = pool.transaction(|conn| {
            sync_entity_links(
                conn,
                AttachmentEntity::Issue,
                issue,
                &[mine, theirs],
                editor_actor,
                Some(project_id),
            )?;
            Err(LificError::Forbidden("revoked mid-save".into()))
        });
        assert!(matches!(denied, Err(LificError::Forbidden(_))));
        {
            let conn = pool.read().unwrap();
            assert!(
                list_for_entity(&conn, AttachmentEntity::Issue, issue)
                    .unwrap()
                    .is_empty(),
                "a denied save must not commit the references it had already allowed"
            );
        }

        // The same set, committed: filtering semantics are unchanged.
        pool.transaction(|conn| {
            sync_entity_links(
                conn,
                AttachmentEntity::Issue,
                issue,
                &[mine, theirs],
                editor_actor,
                Some(project_id),
            )
        })
        .unwrap();
        let conn = pool.read().unwrap();
        let linked: Vec<i64> = list_for_entity(&conn, AttachmentEntity::Issue, issue)
            .unwrap()
            .into_iter()
            .map(|a| a.id)
            .collect();
        assert_eq!(
            linked,
            vec![mine],
            "the uploader's own reference links; another user's unlinked upload does not"
        );
    }

    #[test]
    fn find_orphans_respects_grace_window() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let issue = seed_issue(&conn);
        let linked =
            create_attachment(&conn, &test_sha("l"), "l.png", "image/png", 1, None).unwrap();
        link_attachment(&conn, linked.id, AttachmentEntity::Issue, issue).unwrap();
        let orphan =
            create_attachment(&conn, &test_sha("o"), "o.png", "image/png", 1, None).unwrap();

        // Grace of 1 hour: the just-created orphan is too new to collect.
        assert!(find_orphans(&conn, 3600).unwrap().is_empty());

        // Grace of 0 (or negative): the unlinked orphan surfaces; the linked
        // one never does.
        let found = find_orphans(&conn, -1).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, orphan.id);
    }

    #[test]
    fn orphan_delete_rechecks_links_on_writer() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let issue = seed_issue(&conn);
        let attachment =
            create_attachment(&conn, &test_sha("race"), "a.png", "image/png", 1, None).unwrap();
        link_attachment(&conn, attachment.id, AttachmentEntity::Issue, issue).unwrap();

        assert_eq!(
            delete_orphan_attachment(&conn, attachment.id).unwrap(),
            None
        );
        assert!(get_attachment(&conn, attachment.id).is_ok());
    }

    #[test]
    fn link_cascades_on_entity_delete_via_trigger() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let issue = seed_issue(&conn);
        let att = create_attachment(&conn, &test_sha("h"), "a.png", "image/png", 1, None).unwrap();
        link_attachment(&conn, att.id, AttachmentEntity::Issue, issue).unwrap();
        assert_eq!(
            list_for_entity(&conn, AttachmentEntity::Issue, issue)
                .unwrap()
                .len(),
            1
        );

        // LIF-438: a soft delete leaves the link alone on purpose — the issue
        // can come back, and an orphan sweep in the meantime would delete the
        // blob out from under a restore. Only the physical purge fires the
        // foreign-key cascade below.
        queries::delete_issue(&conn, issue).unwrap();
        assert_eq!(
            list_for_entity(&conn, AttachmentEntity::Issue, issue)
                .unwrap()
                .len(),
            1,
            "a tombstoned issue keeps its attachment links"
        );
        assert!(find_orphans(&conn, -1).unwrap().is_empty());

        conn.execute("DELETE FROM issues WHERE id = ?1", params![issue])
            .unwrap();
        // Trigger drops the link; the attachment row itself survives (GC's job).
        assert!(
            list_for_entity(&conn, AttachmentEntity::Issue, issue)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            find_orphans(&conn, -1).unwrap().len(),
            1,
            "the now-unlinked attachment is collectable"
        );
        assert!(get_attachment(&conn, att.id).is_ok());
    }

    // ── Project files manager (LIF-418) ──────────────────────

    fn seed_named_project(conn: &Connection, ident: &str) -> i64 {
        queries::create_project(
            conn,
            &CreateProject {
                name: format!("Project {ident}"),
                identifier: ident.into(),
                ..Default::default()
            },
        )
        .unwrap()
        .id
    }

    fn seed_issue_in(conn: &Connection, project_id: i64, title: &str) -> i64 {
        queries::create_issue(
            conn,
            &crate::db::models::CreateIssue {
                project_id,
                title: title.into(),
                ..Default::default()
            },
        )
        .unwrap()
        .id
    }

    /// Attach `filename` (of `mime`) to an issue in `project_id`, returning the
    /// attachment id.
    fn attach_to_issue(
        conn: &Connection,
        issue_id: i64,
        sha: &str,
        filename: &str,
        mime: &str,
        size: i64,
        uploader: Option<i64>,
    ) -> i64 {
        let sha = test_sha(sha);
        let att = create_attachment(conn, &sha, filename, mime, size, uploader).unwrap();
        link_attachment(conn, att.id, AttachmentEntity::Issue, issue_id).unwrap();
        att.id
    }

    #[test]
    fn project_listing_returns_linked_files_with_aggregate_totals() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let project = seed_named_project(&conn, "FIL");
        let issue = seed_issue_in(&conn, project, "Bug with a screenshot");
        let uploader = seed_user(&conn, "uploader");
        attach_to_issue(
            &conn,
            issue,
            "s1",
            "shot.png",
            "image/png",
            100,
            Some(uploader),
        );
        attach_to_issue(
            &conn,
            issue,
            "s2",
            "trace.log",
            "text/plain",
            250,
            Some(uploader),
        );
        // An unlinked upload is NOT part of the project listing.
        create_attachment(
            &conn,
            &test_sha("s3"),
            "stray.png",
            "image/png",
            999,
            Some(uploader),
        )
        .unwrap();

        let page =
            list_project_attachments(&conn, project, &ProjectAttachmentQuery::default()).unwrap();
        assert_eq!(page.total_count, 2);
        assert_eq!(page.total_bytes, 350, "bytes cover the filtered set");
        assert!(!page.has_more);
        assert_eq!(page.items.len(), 2);

        let names: Vec<&str> = page.items.iter().map(|a| a.filename.as_str()).collect();
        assert!(names.contains(&"shot.png") && names.contains(&"trace.log"));
        let shot = page
            .items
            .iter()
            .find(|a| a.filename == "shot.png")
            .unwrap();
        assert_eq!(shot.mime_class, "image");
        assert_eq!(shot.uploader.as_deref(), Some("uploader"));
        assert_eq!(shot.entities.len(), 1);
        assert_eq!(shot.entities[0].entity_type, "issue");
        assert_eq!(shot.entities[0].identifier.as_deref(), Some("FIL-1"));
        assert_eq!(shot.entities[0].title, "Bug with a screenshot");
    }

    #[test]
    fn project_listing_hides_files_from_other_projects() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let mine = seed_named_project(&conn, "MIN");
        let theirs = seed_named_project(&conn, "THR");
        let my_issue = seed_issue_in(&conn, mine, "mine");
        let their_issue = seed_issue_in(&conn, theirs, "theirs");
        attach_to_issue(&conn, my_issue, "a", "mine.png", "image/png", 1, None);
        attach_to_issue(&conn, their_issue, "b", "theirs.png", "image/png", 1, None);

        let page =
            list_project_attachments(&conn, mine, &ProjectAttachmentQuery::default()).unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].filename, "mine.png");
    }

    #[test]
    fn project_listing_filters_by_mime_class_uploader_and_entity_type() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let project = seed_named_project(&conn, "FLT");
        let issue = seed_issue_in(&conn, project, "target");
        let alice = seed_user(&conn, "alice");
        let bob = seed_user(&conn, "bob");
        attach_to_issue(&conn, issue, "a", "a.png", "image/png", 10, Some(alice));
        attach_to_issue(&conn, issue, "b", "b.pdf", "application/pdf", 20, Some(bob));

        // A page-linked file, so the entity_type filter has something to
        // exclude.
        let page_row = queries::pages::create_page(
            &conn,
            &crate::db::models::CreatePage {
                project_id: Some(project),
                title: "Design".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let on_page = create_attachment(
            &conn,
            &test_sha("c"),
            "c.zip",
            "application/zip",
            30,
            Some(alice),
        )
        .unwrap();
        link_attachment(&conn, on_page.id, AttachmentEntity::Page, page_row.id).unwrap();

        let by_class = list_project_attachments(
            &conn,
            project,
            &ProjectAttachmentQuery {
                mime_class: Some("image".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(by_class.total_count, 1);
        assert_eq!(by_class.items[0].filename, "a.png");

        let by_uploader = list_project_attachments(
            &conn,
            project,
            &ProjectAttachmentQuery {
                // Case-insensitive on purpose: the chip shows the username as
                // stored, the URL may not.
                uploader: Some("ALICE".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(by_uploader.total_count, 2);

        let by_entity = list_project_attachments(
            &conn,
            project,
            &ProjectAttachmentQuery {
                entity_type: Some("page".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(by_entity.total_count, 1);
        assert_eq!(by_entity.items[0].filename, "c.zip");
        assert_eq!(by_entity.items[0].mime_class, "archive");
        assert_eq!(
            by_entity.items[0].entities[0].identifier.as_deref(),
            Some("FLT-DOC-1")
        );
        assert_eq!(
            by_entity.items[0].entities[0].page_id,
            Some(page_row.id),
            "a page link carries the numeric id the web route needs"
        );
    }

    #[test]
    fn project_listing_sorts_and_pages() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let project = seed_named_project(&conn, "SRT");
        let issue = seed_issue_in(&conn, project, "target");
        attach_to_issue(
            &conn,
            issue,
            "a",
            "big.bin",
            "application/vnd.sqlite3",
            900,
            None,
        );
        attach_to_issue(&conn, issue, "b", "mid.png", "image/png", 500, None);
        attach_to_issue(&conn, issue, "c", "small.txt", "text/plain", 10, None);

        let by_size = list_project_attachments(
            &conn,
            project,
            &ProjectAttachmentQuery {
                sort: Some("size".into()),
                ..Default::default()
            },
        )
        .unwrap();
        let sizes: Vec<i64> = by_size.items.iter().map(|a| a.size_bytes).collect();
        assert_eq!(sizes, vec![900, 500, 10], "size sorts largest first");
        assert_eq!(by_size.items[0].mime_class, "other");

        let by_name = list_project_attachments(
            &conn,
            project,
            &ProjectAttachmentQuery {
                sort: Some("filename".into()),
                ..Default::default()
            },
        )
        .unwrap();
        let names: Vec<&str> = by_name.items.iter().map(|a| a.filename.as_str()).collect();
        assert_eq!(names, vec!["big.bin", "mid.png", "small.txt"]);

        // Paging: the aggregate header still describes the whole set.
        let first = list_project_attachments(
            &conn,
            project,
            &ProjectAttachmentQuery {
                sort: Some("size".into()),
                limit: Some(2),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(first.items.len(), 2);
        assert!(first.has_more);
        assert_eq!(first.total_count, 3);
        assert_eq!(first.total_bytes, 1410);

        let second = list_project_attachments(
            &conn,
            project,
            &ProjectAttachmentQuery {
                sort: Some("size".into()),
                limit: Some(2),
                offset: Some(2),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(second.items.len(), 1);
        assert!(!second.has_more);
        assert_eq!(second.items[0].filename, "small.txt");
    }

    fn search_names(conn: &Connection, project: i64, search: &str) -> Vec<String> {
        let page = list_project_attachments(
            conn,
            project,
            &ProjectAttachmentQuery {
                search: Some(search.into()),
                sort: Some("filename".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(usize::try_from(page.total_count).unwrap(), page.items.len());
        page.items.into_iter().map(|a| a.filename).collect()
    }

    #[test]
    fn project_listing_search_is_literal_and_ignores_case_in_every_script() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let project = seed_named_project(&conn, "SRC");
        let issue = seed_issue_in(&conn, project, "target");
        let names = [
            "100%_done.png",
            "100X_done.png",
            "100%-done.png",
            "ÜBERSICHT Straße.pdf",
            "отчёт.txt",
            "ΣΊΣΥΦΟΣ.txt",
            "結果 レポート.png",
            "a*b?[c]^d.log",
            "axbyc.log",
        ];
        for (i, name) in names.iter().enumerate() {
            attach_to_issue(&conn, issue, &format!("s{i}"), name, "image/png", 1, None);
        }

        for (search, expected) in [
            ("100%_DONE", vec!["100%_done.png"]),
            ("0%", vec!["100%-done.png", "100%_done.png"]),
            ("_", vec!["100%_done.png", "100X_done.png"]),
            ("übersicht", vec!["ÜBERSICHT Straße.pdf"]),
            ("STRAßE", vec!["ÜBERSICHT Straße.pdf"]),
            ("ОТЧЁТ", vec!["отчёт.txt"]),
            ("σίσυφος", vec!["ΣΊΣΥΦΟΣ.txt"]),
            ("レポート", vec!["結果 レポート.png"]),
            ("*", vec!["a*b?[c]^d.log"]),
            ("B?[C]^", vec!["a*b?[c]^d.log"]),
            ("[a-z]", vec![]),
            ("missing", vec![]),
        ] {
            assert_eq!(search_names(&conn, project, search), expected, "{search}");
        }
        assert_eq!(
            search_names(&conn, project, "  ").len(),
            names.len(),
            "a blank search is no search"
        );
        let too_long = ProjectAttachmentQuery {
            search: Some("é".repeat(256)),
            ..Default::default()
        };
        assert!(list_project_attachments(&conn, project, &too_long).is_err());
        assert!(search_names(&conn, project, &"é".repeat(255)).is_empty());
    }

    #[test]
    fn project_listing_search_covers_every_page_and_combines_with_filters() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let project = seed_named_project(&conn, "BIG");
        let elsewhere = seed_named_project(&conn, "OTH");
        let issue = seed_issue_in(&conn, project, "target");
        let other_issue = seed_issue_in(&conn, elsewhere, "other");
        let alice = seed_user(&conn, "alice");
        let bob = seed_user(&conn, "Bob");
        let carol = seed_user(&conn, "carol");
        // The oldest row, so the default order puts it on the last page.
        attach_to_issue(&conn, issue, "n", "Needle.PNG", "image/png", 7, Some(bob));
        let tx = conn.unchecked_transaction().unwrap();
        for i in 0..3000 {
            let (name, mime) = if i % 10 == 0 {
                (format!("replay-{i:04}.log"), "text/plain")
            } else {
                (format!("shot-{i:04}.png"), "image/png")
            };
            attach_to_issue(&conn, issue, &format!("b{i}"), &name, mime, 1, Some(alice));
        }
        tx.commit().unwrap();
        attach_to_issue(
            &conn,
            other_issue,
            "o",
            "needle.png",
            "image/png",
            9,
            Some(carol),
        );

        let found = list_project_attachments(
            &conn,
            project,
            &ProjectAttachmentQuery {
                search: Some("needle".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!((found.total_count, found.total_bytes), (1, 7));
        assert_eq!(found.items[0].filename, "Needle.PNG");
        assert!(!found.has_more);
        assert_eq!(
            found.uploaders,
            ["alice", "Bob"],
            "every uploader in this project, and nobody from another one"
        );

        let query = |offset| ProjectAttachmentQuery {
            search: Some("REPLAY".into()),
            mime_class: Some("text".into()),
            uploader: Some("alice".into()),
            sort: Some("filename".into()),
            limit: Some(200),
            offset: Some(offset),
            ..Default::default()
        };
        let first = list_project_attachments(&conn, project, &query(0)).unwrap();
        let second = list_project_attachments(&conn, project, &query(200)).unwrap();
        assert_eq!((first.items.len(), first.has_more), (200, true));
        assert_eq!((second.items.len(), second.has_more), (100, false));
        assert_eq!((first.total_count, first.total_bytes), (300, 300));
        assert_eq!((second.total_count, second.total_bytes), (300, 300));
        assert_eq!(first.items[199].filename, "replay-1990.log");
        assert_eq!(second.items[0].filename, "replay-2000.log");

        let mismatch = ProjectAttachmentQuery {
            uploader: Some("bob".into()),
            ..query(0)
        };
        let none = list_project_attachments(&conn, project, &mismatch).unwrap();
        assert_eq!((none.total_count, none.total_bytes), (0, 0));
        assert_eq!(none.uploaders, ["alice", "Bob"]);
    }

    #[test]
    fn project_listing_rejects_unknown_filters() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let project = seed_named_project(&conn, "BAD");

        for query in [
            ProjectAttachmentQuery {
                mime_class: Some("hologram".into()),
                ..Default::default()
            },
            ProjectAttachmentQuery {
                entity_type: Some("widget".into()),
                ..Default::default()
            },
            ProjectAttachmentQuery {
                sort: Some("colour".into()),
                ..Default::default()
            },
            ProjectAttachmentQuery {
                order: Some("sideways".into()),
                ..Default::default()
            },
        ] {
            assert!(
                list_project_attachments(&conn, project, &query).is_err(),
                "unknown filter value must error: {query:?}"
            );
        }
    }

    #[test]
    fn comment_linked_file_resolves_to_its_parent_entity() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let project = seed_named_project(&conn, "CMT");
        let issue = seed_issue_in(&conn, project, "Thread parent");
        let author = seed_user(&conn, "author");
        let comment = queries::comments::create_comment(
            &conn,
            queries::comments::CommentParent::Issue(issue),
            author,
            "see the log",
        )
        .unwrap();
        let att = create_attachment(
            &conn,
            &test_sha("z"),
            "log.txt",
            "text/plain",
            5,
            Some(author),
        )
        .unwrap();
        link_attachment(&conn, att.id, AttachmentEntity::Comment, comment.id).unwrap();

        let page =
            list_project_attachments(&conn, project, &ProjectAttachmentQuery::default()).unwrap();
        assert_eq!(page.items.len(), 1);
        let entity = &page.items[0].entities[0];
        assert_eq!(entity.entity_type, "comment");
        assert_eq!(entity.entity_id, comment.id);
        assert_eq!(
            entity.identifier.as_deref(),
            Some("CMT-1"),
            "a comment link points at the issue the thread lives on"
        );
        assert_eq!(entity.title, "Thread parent");

        // The same resolution drives search hits.
        let target = primary_link(&conn, att.id, Some(project)).unwrap().unwrap();
        assert_eq!(target.project_id, Some(project));
        assert_eq!(target.identifier.as_deref(), Some("CMT-1"));
        assert_eq!(target.page_id, None);
    }

    #[test]
    fn primary_link_prefers_the_searched_project() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let first = seed_named_project(&conn, "ONE");
        let second = seed_named_project(&conn, "TWO");
        let first_issue = seed_issue_in(&conn, first, "one");
        let second_issue = seed_issue_in(&conn, second, "two");
        let att =
            create_attachment(&conn, &test_sha("s"), "shared.png", "image/png", 1, None).unwrap();
        link_attachment(&conn, att.id, AttachmentEntity::Issue, first_issue).unwrap();
        link_attachment(&conn, att.id, AttachmentEntity::Issue, second_issue).unwrap();

        assert_eq!(
            primary_link(&conn, att.id, Some(second))
                .unwrap()
                .unwrap()
                .identifier
                .as_deref(),
            Some("TWO-1")
        );
        // No link at all: nothing to point at.
        let unlinked =
            create_attachment(&conn, &test_sha("u"), "u.png", "image/png", 1, None).unwrap();
        assert!(primary_link(&conn, unlinked.id, None).unwrap().is_none());
    }

    #[test]
    fn project_orphans_list_members_uploads_with_a_countdown() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let project = seed_named_project(&conn, "ORP");
        let issue = seed_issue_in(&conn, project, "target");
        let member = seed_user(&conn, "member");
        let stranger = seed_user(&conn, "stranger");
        queries::members::upsert_member(
            &conn,
            project,
            member,
            crate::db::models::Role::Maintainer,
        )
        .unwrap();

        // Linked: never an orphan.
        attach_to_issue(&conn, issue, "a", "used.png", "image/png", 10, Some(member));
        // Unlinked, by a member: the row this endpoint exists for.
        let pending = create_attachment(
            &conn,
            &test_sha("b"),
            "draft.png",
            "image/png",
            20,
            Some(member),
        )
        .unwrap();
        // Unlinked, by a non-member: not this project's business.
        create_attachment(
            &conn,
            &test_sha("c"),
            "other.png",
            "image/png",
            30,
            Some(stranger),
        )
        .unwrap();

        let orphans = list_project_orphans(&conn, project, 24 * 60 * 60).unwrap();
        assert_eq!(orphans.len(), 1);
        assert_eq!(orphans[0].id, pending.id);
        assert_eq!(orphans[0].filename, "draft.png");
        assert_eq!(orphans[0].uploader.as_deref(), Some("member"));
        assert!(
            orphans[0].seconds_until_sweep > 23 * 60 * 60,
            "a fresh upload has nearly the whole grace window left, got {}",
            orphans[0].seconds_until_sweep
        );

        // Past the window the countdown floors at zero rather than going
        // negative: the sweeper takes it on its next pass.
        let due = list_project_orphans(&conn, project, 0).unwrap();
        assert_eq!(due[0].seconds_until_sweep, 0);
    }

    // ── Attachment text extraction (LIF-418) ─────────────────

    #[test]
    fn only_small_text_uploads_are_extractable() {
        assert!(is_extractable("text/plain", 1024));
        assert!(is_extractable("text/plain", MAX_EXTRACT_BYTES));
        assert!(!is_extractable("text/plain", MAX_EXTRACT_BYTES + 1));
        assert!(!is_extractable("image/png", 10));
        assert!(!is_extractable("application/pdf", 10));
    }

    #[test]
    fn extracted_text_is_indexed_once_and_not_reoffered() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let text =
            create_attachment(&conn, &test_sha("t1"), "notes.txt", "text/plain", 12, None).unwrap();
        create_attachment(&conn, &test_sha("i1"), "shot.png", "image/png", 12, None).unwrap();

        // The insert trigger indexed the filename but no contents yet, so the
        // text row is the only backfill candidate.
        let pending = unindexed_text_attachments(&conn).unwrap();
        assert_eq!(pending, vec![(text.id, test_sha("t1"))]);

        set_extracted_text(&conn, text.id, "the quokka migration notes").unwrap();
        assert!(
            unindexed_text_attachments(&conn).unwrap().is_empty(),
            "a second backfill pass must find nothing to do"
        );
    }

    // ── parse_referenced_ids ─────────────────────────────────

    #[test]
    fn parse_ids_from_image_and_link_forms() {
        let md = "text ![alt](/api/attachments/12) more [file.pdf](/api/attachments/7) \
                  and bare /api/attachments/12 again and /api/attachments/99";
        let ids = parse_referenced_ids(md);
        assert_eq!(ids, vec![12, 7, 99]); // distinct, in first-seen order
    }

    // ── LIF-418 metadata ─────────────────────────────────────

    #[test]
    fn dimensions_drive_the_derived_thumbnail_flag() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let att =
            create_attachment(&conn, &test_sha("dim"), "big.png", "image/png", 1, None).unwrap();
        assert_eq!(att.width, None);
        assert!(
            !att.has_thumbnail,
            "an image with no recorded size offers no thumbnail"
        );

        set_dimensions(&conn, att.id, 1600, 900).unwrap();
        let att = get_attachment(&conn, att.id).unwrap();
        assert_eq!((att.width, att.height), (Some(1600), Some(900)));
        assert!(att.has_thumbnail);

        // A raster that already fits the thumbnail box needs none.
        let small =
            create_attachment(&conn, &test_sha("small"), "s.png", "image/png", 1, None).unwrap();
        set_dimensions(&conn, small.id, 100, 100).unwrap();
        assert!(!get_attachment(&conn, small.id).unwrap().has_thumbnail);

        // Nor does a non-raster, whatever dimensions someone recorded.
        let pdf = create_attachment(&conn, &test_sha("pdf"), "a.pdf", "application/pdf", 1, None)
            .unwrap();
        set_dimensions(&conn, pdf.id, 2000, 2000).unwrap();
        assert!(!get_attachment(&conn, pdf.id).unwrap().has_thumbnail);
    }

    #[test]
    fn alt_text_round_trips_and_clears() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let att =
            create_attachment(&conn, &test_sha("alt"), "a.png", "image/png", 1, None).unwrap();
        assert_eq!(att.alt_text, None);

        let updated = update_alt_text(&conn, att.id, Some("a red square")).unwrap();
        assert_eq!(updated.alt_text.as_deref(), Some("a red square"));

        let cleared = update_alt_text(&conn, att.id, None).unwrap();
        assert_eq!(cleared.alt_text, None);

        assert!(update_alt_text(&conn, 99999, Some("nope")).is_err());
    }

    #[test]
    fn duplicates_are_the_other_rows_over_the_same_bytes() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let a =
            create_attachment(&conn, &test_sha("shared"), "a.png", "image/png", 1, None).unwrap();
        let b =
            create_attachment(&conn, &test_sha("shared"), "b.png", "image/png", 1, None).unwrap();
        let other =
            create_attachment(&conn, &test_sha("alone"), "c.png", "image/png", 1, None).unwrap();

        let dupes = duplicates_of(&conn, a.id, &test_sha("shared")).unwrap();
        assert_eq!(dupes.len(), 1);
        assert_eq!(dupes[0].id, b.id);
        assert_eq!(dupes[0].filename, "b.png");
        assert!(
            duplicates_of(&conn, other.id, &test_sha("alone"))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn links_for_attachment_lists_every_referencing_entity() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let issue = seed_issue(&conn);
        let att = create_attachment(&conn, &test_sha("l"), "a.png", "image/png", 1, None).unwrap();
        assert!(links_for_attachment(&conn, att.id).unwrap().is_empty());

        link_attachment(&conn, att.id, AttachmentEntity::Issue, issue).unwrap();
        link_attachment(&conn, att.id, AttachmentEntity::Comment, 7).unwrap();
        assert_eq!(
            links_for_attachment(&conn, att.id).unwrap(),
            vec![("comment".to_string(), 7), ("issue".to_string(), issue)]
        );
    }

    #[test]
    fn parse_ids_empty_when_none() {
        assert!(parse_referenced_ids("no attachments here").is_empty());
        assert!(parse_referenced_ids("/api/attachments/ trailing slash no id").is_empty());
    }

    #[test]
    fn link_labels_name_live_uses_in_link_order() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let user = seed_user(&conn, "labeller");
        let project = seed_named_project(&conn, "LBL");
        let [kept, deleted] = ["kept", "deleted"].map(|title| seed_issue_in(&conn, project, title));
        let page = |project_id| {
            queries::create_page(
                &conn,
                &crate::db::models::CreatePage {
                    project_id,
                    title: "Page".into(),
                    ..Default::default()
                },
            )
            .unwrap()
        };
        let (in_project, workspace) = (page(Some(project)), page(None));
        let comment = |issue| {
            queries::comments::create_comment(
                &conn,
                queries::comments::CommentParent::Issue(issue),
                user,
                "note",
            )
            .unwrap()
            .id
        };
        let (on_kept, on_deleted) = (comment(kept), comment(deleted));
        let [used, unused] = ["used", "unused"].map(|name| {
            create_attachment(&conn, &test_sha(name), name, "image/png", 1, Some(user))
                .unwrap()
                .id
        });
        for (minute, (entity, id)) in [
            (AttachmentEntity::Comment, on_kept),
            (AttachmentEntity::Page, workspace.id),
            (AttachmentEntity::Comment, on_deleted),
            (AttachmentEntity::Issue, deleted),
            (AttachmentEntity::Page, in_project.id),
            (AttachmentEntity::Issue, kept),
        ]
        .into_iter()
        .enumerate()
        {
            conn.execute(
                "INSERT INTO attachment_links (attachment_id, entity_type, entity_id, created_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    used,
                    entity.as_str(),
                    id,
                    format!("2026-01-01 00:0{minute}:00")
                ],
            )
            .unwrap();
        }
        queries::delete_issue(&conn, deleted).unwrap();

        let labels = link_labels(&conn, &[used, unused]).unwrap();
        let named: Vec<(&str, Option<i64>)> = labels[&used]
            .iter()
            .map(|link| (link.label.as_str(), link.project_id))
            .collect();
        let comment_label = format!("LBL-1#c{on_kept}");
        assert_eq!(
            named,
            [
                (comment_label.as_str(), Some(project)),
                (workspace.identifier.as_str(), None),
                ("LBL-DOC-1", Some(project)),
                ("LBL-1", Some(project)),
            ]
        );
        assert!(!labels.contains_key(&unused));
    }

    #[test]
    fn link_labels_ignore_missing_entities_but_propagate_database_errors() {
        let pool = test_db();
        let conn = pool.write().unwrap();
        let att = create_attachment(&conn, &test_sha("a"), "a.png", "image/png", 1, None).unwrap();
        link_attachment(&conn, att.id, AttachmentEntity::Issue, 1).unwrap();

        assert!(link_labels(&conn, &[att.id]).unwrap().is_empty());

        conn.execute("DROP TABLE issues", []).unwrap();
        assert!(matches!(
            link_labels(&conn, &[att.id]),
            Err(LificError::Database(_))
        ));
    }
}
