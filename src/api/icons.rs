//! Uploaded pictures used as project, module and feature icons.
//!
//! An upload answers with a value for the `emoji` field, `image:<hash>`, which
//! the ordinary update routes then store under their own permissions. The
//! picture itself is shrunk and re-encoded on the way in, and is addressed by
//! the hash of what is stored, so it can be cached forever.

use axum::{
    Extension, Json,
    body::Bytes,
    extract::{Path, State},
    http::header,
    response::{IntoResponse, Response},
};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::sync::Arc;

use crate::db::DbPool;
use crate::error::LificError;
use crate::resolve_caller::ResolvedIdentity;

use super::attachments::AttachmentUploadLimiter;
use super::{require_user, with_read, with_write};

/// Largest picture accepted. App icons are at most 1024px square.
pub(crate) const MAX_ICON_UPLOAD_BYTES: usize = 5 * 1024 * 1024;

/// What an `emoji` value starts with when it names an uploaded icon.
const PREFIX: &str = "image:";

/// Format a stored icon hash as the `emoji` field value accepted by project,
/// module, and feature updates.
pub(crate) fn emoji_value(hash: &str) -> String {
    format!("{PREFIX}{hash}")
}

/// Ensure the caller is signed in and within the shared per-user upload budget.
pub(crate) fn check_upload_allowed(
    identity: &Option<ResolvedIdentity>,
    limiter: &AttachmentUploadLimiter,
) -> Result<(), LificError> {
    let user = require_user(identity)?;
    if !limiter.0.check(&format!("user:{}", user.id)) {
        return Err(LificError::Forbidden(
            "upload rate limit exceeded — try again shortly".into(),
        ));
    }
    Ok(())
}

/// Resize and re-encode an uploaded image as lossless WebP and return
/// `(sha256_hex, webp_bytes)`.
pub(crate) fn encode_and_hash(bytes: &[u8]) -> Result<(String, Vec<u8>), LificError> {
    let data = crate::storage::generate_icon(bytes)?;
    let hash = format!("{:x}", Sha256::digest(&data));
    Ok((hash, data))
}

#[derive(serde::Serialize)]
pub(super) struct UploadedIcon {
    /// The value to store in a project, module or feature's `emoji`.
    emoji: String,
}

/// Store a picture and say what to save to use it. Open to any signed-in
/// user: nothing shows it until a record they may edit names it.
pub(super) async fn upload_icon(
    State(db): State<DbPool>,
    Extension(identity): Extension<Option<ResolvedIdentity>>,
    Extension(limiter): Extension<Arc<AttachmentUploadLimiter>>,
    body: Bytes,
) -> Result<Json<UploadedIcon>, LificError> {
    check_upload_allowed(&identity, &limiter)?;
    let (hash, data) = tokio::task::spawn_blocking(move || encode_and_hash(&body))
        .await
        .map_err(|e| LificError::Internal(format!("icon task: {e}")))??;
    with_write(&db, |conn| save(conn, &hash, &data))?;
    Ok(Json(UploadedIcon {
        emoji: emoji_value(&hash),
    }))
}

/// Serve an icon. A signed-in caller may read any, since only someone who can
/// see a record using it learns the hash. A signed-out one may read those a
/// published project shows.
pub(super) async fn get_icon(
    State(db): State<DbPool>,
    Extension(identity): Extension<Option<ResolvedIdentity>>,
    Path(hash): Path<String>,
) -> Result<Response, LificError> {
    let data = with_read(&db, |conn| {
        if identity.is_none() && !is_published(conn, &hash)? {
            return Ok(None);
        }
        Ok(conn
            .query_row(
                "SELECT data FROM icons WHERE hash = ?1",
                params![hash],
                |row| row.get::<_, Vec<u8>>(0),
            )
            .optional()?)
    })?
    .ok_or_else(|| LificError::NotFound("icon not found".into()))?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/webp"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (
                header::CACHE_CONTROL,
                "private, max-age=31536000, immutable",
            ),
        ],
        data,
    )
        .into_response())
}

/// Keep the picture, and drop earlier uploads nothing ended up using. A day's
/// grace covers a form that has the value but isn't saved yet.
pub(crate) fn save(conn: &Connection, hash: &str, data: &[u8]) -> Result<(), LificError> {
    conn.execute(
        "DELETE FROM icons WHERE created_at < datetime('now', '-1 day') AND hash <> ?1
           AND NOT EXISTS (SELECT 1 FROM projects WHERE emoji = 'image:' || hash)
           AND NOT EXISTS (SELECT 1 FROM modules WHERE emoji = 'image:' || hash)
           AND NOT EXISTS (SELECT 1 FROM features WHERE emoji = 'image:' || hash)
           AND NOT EXISTS (SELECT 1 FROM archived_projects WHERE emoji = 'image:' || hash)",
        params![hash],
    )?;
    conn.execute(
        "INSERT INTO icons (hash, data) VALUES (?1, ?2)
         ON CONFLICT(hash) DO UPDATE SET created_at = datetime('now')",
        params![hash, data],
    )?;
    Ok(())
}

fn is_published(conn: &Connection, hash: &str) -> Result<bool, LificError> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM projects WHERE is_public AND emoji = ?1)
             OR EXISTS (SELECT 1 FROM modules m JOIN projects p ON p.id = m.project_id
                        WHERE p.is_public AND m.emoji = ?1)
             OR EXISTS (SELECT 1 FROM features f JOIN projects p ON p.id = f.project_id
                        WHERE p.is_public AND f.emoji = ?1)",
        params![emoji_value(hash)],
        |row| row.get(0),
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(edge: u32) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(edge, edge, image::Rgba([200, 40, 90, 255]))
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    #[test]
    fn an_app_icon_is_shrunk_and_a_small_one_keeps_its_size() {
        let edge = |bytes: &[u8]| {
            crate::storage::image_dimensions(&crate::storage::generate_icon(bytes).unwrap())
        };
        assert_eq!(edge(&png(1024)), Some((128, 128)));
        assert_eq!(edge(&png(32)), Some((32, 32)));
        assert!(crate::storage::generate_icon(b"<svg onload='x()'/>").is_err());
    }

    #[test]
    fn a_rotated_jpeg_icon_is_oriented_before_reencoding() {
        // Minimal 16x8 JPEG with an EXIF Orientation=6 (90° CW) APP1 segment:
        // applying orientation swaps dimensions to 8x16 before WebP encoding.
        let mut raw = Vec::new();
        image::RgbImage::from_pixel(16, 8, image::Rgb([10, 80, 200]))
            .write_to(
                &mut std::io::Cursor::new(&mut raw),
                image::ImageFormat::Jpeg,
            )
            .unwrap();
        assert_eq!(&raw[..2], &[0xFF, 0xD8]);
        let exif_app1: &[u8] = &[
            0xFF, 0xE1, 0x00, 0x22, // APP1 marker + length (34 bytes)
            b'E', b'x', b'i', b'f', 0x00, 0x00, // Exif header
            b'M', b'M', 0x00, 0x2A, // Big-endian TIFF header
            0x00, 0x00, 0x00, 0x08, // IFD0 offset = 8
            0x00, 0x01, // 1 directory entry
            0x01, 0x12, 0x00, 0x03, // Tag 0x0112 (Orientation), SHORT
            0x00, 0x00, 0x00, 0x01, // Count = 1
            0x00, 0x06, 0x00, 0x00, // Value = 6 (Rotate90)
            0x00, 0x00, 0x00, 0x00, // Next IFD = 0
        ];
        let mut rotated = Vec::with_capacity(raw.len() + exif_app1.len());
        rotated.extend_from_slice(&raw[..2]);
        rotated.extend_from_slice(exif_app1);
        rotated.extend_from_slice(&raw[2..]);

        let icon = crate::storage::generate_icon(&rotated).unwrap();
        assert_eq!(crate::storage::image_dimensions(&icon), Some((8, 16)));
    }

    #[test]
    fn unused_uploads_go_after_a_day_and_used_ones_stay() {
        let db = crate::db::open_memory().unwrap();
        let conn = db.write().unwrap();
        for hash in ["used", "unused", "fresh"] {
            save(&conn, hash, b"x").unwrap();
        }
        conn.execute_batch(
            "UPDATE icons SET created_at = datetime('now', '-2 days') WHERE hash <> 'fresh';
             INSERT INTO projects (name, identifier, description, emoji)
             VALUES ('Icons', 'ICO', '', 'image:used');",
        )
        .unwrap();
        save(&conn, "new", b"x").unwrap();
        let left: Vec<String> = conn
            .prepare("SELECT hash FROM icons ORDER BY hash")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(left, ["fresh", "new", "used"]);
    }

    #[test]
    fn only_a_published_projects_icon_is_public() {
        let db = crate::db::open_memory().unwrap();
        let conn = db.write().unwrap();
        conn.execute_batch(
            "INSERT INTO projects (name, identifier, description, emoji, is_public)
             VALUES ('Open', 'OPEN', '', 'image:open', 1), ('Shut', 'SHUT', '', 'image:shut', 0);",
        )
        .unwrap();
        assert!(is_published(&conn, "open").unwrap());
        assert!(!is_published(&conn, "shut").unwrap());
        assert!(!is_published(&conn, "unused").unwrap());
    }
}
