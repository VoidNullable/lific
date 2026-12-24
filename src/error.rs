use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;
use tracing::error;

#[derive(Debug, thiserror::Error)]
pub enum LificError {
    #[error("Database error: {0}")]
    Database(#[from] rusqlite::Error),

    #[error("Not found: {0}")]
    NotFound(String),

    #[error("Bad request: {0}")]
    BadRequest(String),

    #[error("Forbidden: {0}")]
    Forbidden(String),

    #[error("Conflict: {0}")]
    Conflict(String),

    /// LIF-441: an `expected_seq` precondition that no longer holds. The
    /// caller read the entity at one `seq`, someone else wrote it since, and
    /// applying this update would silently clobber that write.
    ///
    /// Distinct from [`LificError::Conflict`] because it carries `current`:
    /// the entity as it stands now, in exactly the shape the GET endpoint
    /// returns, so a client can merge and retry without a second round trip.
    #[error("{message}")]
    UpdateConflict {
        message: String,
        current: Box<serde_json::Value>,
    },

    #[error("Too many requests: {0}")]
    TooManyRequests(String),

    /// The caller asked Lific to take on more data than it will accept — an
    /// import from a repository past the resource ceilings, say. Deliberate
    /// refusal, not a fault: the message names the limit and is safe to
    /// return verbatim.
    #[error("Payload too large: {0}")]
    PayloadTooLarge(String),

    /// A resource the request needs is held by something else right now, and
    /// the same request will succeed once it lets go. Distinct from
    /// [`LificError::Conflict`], which means the request cannot succeed as
    /// written, and from [`LificError::Internal`], which means something
    /// broke: this one is a scheduling answer and carries `Retry-After`.
    #[error("Service unavailable: {0}")]
    Unavailable(String),

    #[error("Internal error: {0}")]
    Internal(String),
}

/// What a caller is told when a request fails on damage in the database file:
/// what to do, and nothing about its tables or where it is.
pub const DAMAGED_DATABASE: &str =
    "the database is damaged; run `lific doctor` on the machine that holds it";

/// The same for a failure that damage is one explanation of. A damaged search
/// index can ask FTS5 for more memory than SQLite ever allocates.
pub const MAYBE_DAMAGED_DATABASE: &str =
    "the database may be damaged; run `lific doctor` on the machine that holds it";

/// Whether SQLite failed because the database file, or a search index in it, is
/// damaged.
pub fn is_damage(error: &rusqlite::Error) -> bool {
    error.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseCorrupt)
}

/// What to tell the caller of a request that failed on `error`, when damage in
/// the database caused it or may have.
pub fn damage_advice(error: &rusqlite::Error) -> Option<&'static str> {
    match error.sqlite_error_code() {
        Some(rusqlite::ErrorCode::DatabaseCorrupt) => Some(DAMAGED_DATABASE),
        Some(rusqlite::ErrorCode::OutOfMemory) => Some(MAYBE_DAMAGED_DATABASE),
        _ => None,
    }
}

/// Log a database error in full and return what its caller may see of it.
pub(crate) fn report_database_error(error: &rusqlite::Error) -> &'static str {
    let Some(advice) = damage_advice(error) else {
        error!(error = %error, "database error");
        return "internal server error";
    };
    // SQLite names the table in most messages about a search index. Where it
    // doesn't, the code still tells one from an ordinary table.
    let text = error.to_string();
    let table = if text.contains("search_index") {
        "search_index"
    } else if text.contains("attachments_fts") {
        "attachments_fts"
    } else if error.sqlite_extended_error_code() == Some(rusqlite::ffi::SQLITE_CORRUPT_VTAB) {
        "search_index or attachments_fts"
    } else {
        "unknown, `lific doctor` names it"
    };
    error!(error = %text, table, "{advice}");
    advice
}

impl LificError {
    /// Build the LIF-441 precondition failure for `entity` (an identifier the
    /// caller recognizes, e.g. `LIF-441` or `LIF-DOC-2`).
    ///
    /// `current` is serialized here rather than by each caller so the body
    /// under `current` is always the entity's own JSON representation, the
    /// same one `GET` serves.
    pub fn update_conflict<T: serde::Serialize>(
        entity: &str,
        expected: i64,
        actual: i64,
        current: &T,
    ) -> LificError {
        match serde_json::to_value(current) {
            Ok(current) => LificError::UpdateConflict {
                message: format!(
                    "{entity} has changed since seq {expected} (current seq {actual}); \
                     re-read it, merge your change, and retry"
                ),
                current: Box::new(current),
            },
            Err(error) => {
                LificError::Internal(format!("failed to serialize conflicting {entity}: {error}"))
            }
        }
    }

    /// A one-line digest of the conflicting entity for text transports (MCP),
    /// which get no structured `current` body to read. Only the fields an
    /// agent needs to decide what to do: whatever of title, status, priority
    /// and updated_at the entity actually has.
    pub fn conflict_summary(current: &serde_json::Value) -> String {
        let fields: Vec<String> = ["title", "status", "priority", "updated_at"]
            .into_iter()
            .filter_map(|field| {
                let value = current.get(field)?;
                if value.is_null() {
                    return None;
                }
                Some(match value.as_str() {
                    Some(text) => format!("{field}: {text}"),
                    None => format!("{field}: {value}"),
                })
            })
            .collect();
        fields.join(", ")
    }
}

/// A GitHub import that hit a deliberate ceiling is the caller's problem and
/// gets a 413 naming the limit. Everything else (GitHub unreachable, a
/// malformed response, an allocation failure here) stays a server-side fault
/// and keeps the generic 500 it has always returned.
impl From<crate::import::github::GithubImportError> for LificError {
    fn from(error: crate::import::github::GithubImportError) -> LificError {
        match error.limit() {
            Some(limit) => LificError::PayloadTooLarge(limit.to_string()),
            None => LificError::Internal(error.to_string()),
        }
    }
}

impl IntoResponse for LificError {
    fn into_response(self) -> Response {
        let (status, message) = match &self {
            // Log the real error server-side, return generic message to client
            LificError::Database(e) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                report_database_error(e).to_string(),
            ),
            LificError::NotFound(msg) => (StatusCode::NOT_FOUND, msg.clone()),
            LificError::BadRequest(msg) => (StatusCode::BAD_REQUEST, msg.clone()),
            LificError::Forbidden(msg) => (StatusCode::FORBIDDEN, msg.clone()),
            LificError::Conflict(msg) => (StatusCode::CONFLICT, msg.clone()),
            LificError::UpdateConflict { message, .. } => (StatusCode::CONFLICT, message.clone()),
            LificError::TooManyRequests(msg) => (StatusCode::TOO_MANY_REQUESTS, msg.clone()),
            LificError::PayloadTooLarge(msg) => (StatusCode::PAYLOAD_TOO_LARGE, msg.clone()),
            LificError::Unavailable(msg) => (StatusCode::SERVICE_UNAVAILABLE, msg.clone()),
            LificError::Internal(msg) => {
                error!(error = %msg, "internal error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal server error".to_string(),
                )
            }
        };

        let body = match &self {
            // LIF-441: the standard `error` field, plus a machine-readable
            // code and the entity's current state so a client can resolve the
            // conflict from this response alone.
            LificError::UpdateConflict { current, .. } => json!({
                "error": message,
                "code": "update_conflict",
                "current": current.as_ref(),
            }),
            _ => json!({ "error": message }),
        };
        let mut response = (status, axum::Json(body)).into_response();
        if matches!(self, LificError::Unavailable(_)) {
            // Whatever holds the store (a backup, a restore) is measured in
            // seconds to minutes, not hours. Two seconds is long enough not to
            // hammer and short enough that a retry lands promptly.
            response.headers_mut().insert(
                axum::http::header::RETRY_AFTER,
                axum::http::HeaderValue::from_static("2"),
            );
        }
        if matches!(self, LificError::TooManyRequests(_)) {
            // Export slots are typically freed in seconds, but a stalled
            // stream holds one until the 30-second idle timeout reaps it.
            // Advertise that horizon rather than an optimistic 1 (LIF-424).
            response.headers_mut().insert(
                axum::http::header::RETRY_AFTER,
                axum::http::HeaderValue::from_static("30"),
            );
        }
        response
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// What SQLite says when a search reads an index damaged by `sql`, which
    /// decides whether the message names the table.
    pub(crate) fn search_damage(sql: &str) -> rusqlite::Error {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE VIRTUAL TABLE search_index USING fts5(title);
             INSERT INTO search_index VALUES ('refund');",
        )
        .unwrap();
        conn.execute_batch(sql).unwrap();
        conn.query_row(
            "SELECT bm25(search_index) FROM search_index WHERE search_index MATCH 'refund'",
            [],
            |row| row.get::<_, f64>(0),
        )
        .expect_err("the index is damaged")
    }

    #[tokio::test]
    async fn damage_points_the_caller_to_doctor_and_names_the_table_only_in_the_log() {
        for (sql, logged) in [
            (
                "DELETE FROM search_index_data WHERE id > 10",
                "search_index",
            ),
            (
                "DELETE FROM search_index_docsize",
                "search_index or attachments_fts",
            ),
        ] {
            let error = search_damage(sql);
            let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let writer = log.clone();
            let subscriber = tracing_subscriber::fmt()
                .with_ansi(false)
                .with_writer(move || Log(writer.clone()))
                .finish();
            let response = tracing::subscriber::with_default(subscriber, || {
                LificError::Database(error).into_response()
            });

            assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
            let body = axum::body::to_bytes(response.into_body(), 4096)
                .await
                .unwrap();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body, json!({ "error": DAMAGED_DATABASE }));
            assert!(!DAMAGED_DATABASE.contains("search_index"));
            let log = String::from_utf8(log.lock().unwrap().clone()).unwrap();
            assert!(log.contains(&format!("table=\"{logged}\"")), "{log}");
        }
    }

    struct Log(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Log {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_busy_resource_answers_503_with_a_retry_after() {
        // The attachment store returns this when a dump or restore holds it.
        // The status and the header are the whole point: a client that reads
        // them retries, where a 500 would look like a bug in the upload.
        let response = LificError::Unavailable("attachment storage is busy".into()).into_response();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            response
                .headers()
                .get(axum::http::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok()),
            Some("2")
        );
    }
}
