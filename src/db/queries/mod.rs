pub(crate) mod access_losses;
pub(crate) mod activity;
pub(crate) mod agents;
pub(crate) mod assignees;
pub(crate) mod attachments;
pub(crate) mod briefing;
pub(crate) mod changes;
pub(crate) mod claims;
pub(crate) mod comments;
pub(crate) mod features;
pub(crate) mod home;
pub(crate) mod human_queue;
pub(crate) mod insights;
pub(crate) mod issue_move;
mod issues;
pub(crate) mod members;
pub(crate) mod milestones;
pub(crate) mod number_sequences;
pub(crate) mod op_keys;
pub(crate) mod page_meta;
mod pages;
pub(crate) mod plans;
pub(crate) mod project_groups;
mod projects;
/// Anonymous reads use explicit project publication predicates.
pub(crate) mod repo_bindings;
mod resources;
mod search;
#[cfg(test)]
pub(crate) mod search_index_tests;
pub(crate) mod settings;
pub(crate) mod stale;
pub(crate) mod trash;
pub(crate) mod upload_tickets;
pub(crate) mod users;
pub(crate) mod views;
pub(crate) mod waits;

/// Repair literal `\n` and `\t` sequences from clients that double-escape JSON.
///
/// A real newline or tab indicates that the client sent proper JSON, so preserve
/// the input unchanged and treat any literal escapes as intentional content. This
/// still repairs intentional literal escapes in single-line content with no real
/// control characters, an acceptable tradeoff because the common corruption case
/// is multi-line code blocks, which contain real newlines.
pub(crate) fn unescape_text(s: &str) -> String {
    if s.contains('\n') || s.contains('\t') {
        return s.to_string();
    }
    s.replace("\\n", "\n").replace("\\t", "\t")
}

/// Only repair text received from a client. An exact edit has already
/// normalized its two operands. Reprocessing the assembled body can change
/// untouched code when the edit removes the last actual newline.
#[derive(Clone, Copy)]
pub(crate) enum TextSource {
    Client,
    ExactEdit,
}

impl TextSource {
    fn prepare(self, text: &str) -> std::borrow::Cow<'_, str> {
        match self {
            Self::Client => std::borrow::Cow::Owned(unescape_text(text)),
            Self::ExactEdit => std::borrow::Cow::Borrowed(text),
        }
    }
}

/// The SQL expression that stamps a tombstone's `deleted_at` (LIF-438).
///
/// Millisecond resolution, unlike every other timestamp in the schema, and the
/// precision is load-bearing rather than decorative. A parent's delete copies
/// its exact `deleted_at` onto its comments, and the restore revives exactly
/// the children carrying that value — so two deletes that land on the same
/// timestamp become one indistinguishable event, and restoring an issue would
/// resurrect a comment the user had retracted seconds earlier. `datetime('now')`
/// ticks once a second, which is an eternity next to two consecutive
/// statements; `%f` makes an accidental collision require the same millisecond.
///
/// Still string-comparable against a `datetime('now', '-N days')` cutoff: the
/// fractional part only ever extends a prefix the cutoff already shares.
pub(crate) const TOMBSTONE_NOW: &str = "strftime('%Y-%m-%d %H:%M:%f', 'now')";

/// Default page size when a caller does not ask for one.
pub const DEFAULT_PAGE_LIMIT: i64 = 50;

/// Hard cap on a single page. Every paginated query clamps to this unless it
/// documents a deliberately lower cap of its own (see `activity::list_activity`).
pub const MAX_PAGE_LIMIT: i64 = 500;

/// SQLite's "no limit" sentinel: `LIMIT -1` returns every row. Only reachable
/// through `page_unbounded`, where an absent limit means "no limit" by design.
pub const NO_LIMIT: i64 = -1;

/// Clamp caller-supplied pagination into `(limit, offset)` ready for SQL.
///
/// LIF-141 class: SQLite treats `LIMIT -1` as "no limit", so an unclamped
/// `?limit=-1` would dump the whole table. Floor at 1 so a 0/negative value
/// still paginates, cap at [`MAX_PAGE_LIMIT`], and floor the offset at 0.
pub fn page(limit: Option<i64>, offset: Option<i64>) -> (i64, i64) {
    page_with(limit, offset, DEFAULT_PAGE_LIMIT, MAX_PAGE_LIMIT)
}

/// [`page`] with a query-specific default and cap, for the few queries whose
/// published defaults differ (search defaults to 20, activity caps at 200).
pub fn page_with(
    limit: Option<i64>,
    offset: Option<i64>,
    default_limit: i64,
    max_limit: i64,
) -> (i64, i64) {
    (
        limit.unwrap_or(default_limit).clamp(1, max_limit),
        offset.unwrap_or(0).max(0),
    )
}

/// [`page`] for queries where an absent limit means "return everything".
///
/// Used by the page and comment listings, whose export/REST/CLI callers rely on
/// unbounded reads; only explicit paging callers pass a limit. A limit that is
/// present is clamped exactly like [`page`].
pub fn page_unbounded(limit: Option<i64>, offset: Option<i64>) -> (i64, i64) {
    (
        limit.map_or(NO_LIMIT, |n| n.clamp(1, MAX_PAGE_LIMIT)),
        offset.unwrap_or(0).max(0),
    )
}

/// One page of rows plus whether the query saw another row past it.
///
/// LIF-388: every paginated read surface used to open-code the same dance —
/// ask for `limit + 1` rows, compare the length against the limit, truncate,
/// hand `has_more` to the renderer. Doing it here instead of at the call site
/// is not only shorter, it is the only place it can be *correct*: a caller
/// that clamps to the cap and then asks for `cap + 1` gets clamped back down
/// to `cap`, so `has_more` is always false on the last legal page size.
/// [`Page::from_over_fetch`] runs inside the query, after its own clamp, so
/// the extra row is never subject to the cap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub has_more: bool,
}

impl<T> Page<T> {
    /// Split rows fetched with [`over_fetch`] into the page the caller asked
    /// for, plus the `has_more` the extra row implies.
    pub fn from_over_fetch(mut items: Vec<T>, limit: i64) -> Self {
        let limit = usize::try_from(limit.max(0)).unwrap_or(usize::MAX);
        let has_more = items.len() > limit;
        if has_more {
            items.truncate(limit);
        }
        Self { items, has_more }
    }

    /// A page that is known to hold everything there is: an unbounded read
    /// ([`NO_LIMIT`]) has nothing beyond it by definition.
    pub fn complete(items: Vec<T>) -> Self {
        Self {
            items,
            has_more: false,
        }
    }
}

/// The SQL `LIMIT` that reads one row past `limit` so [`Page::from_over_fetch`]
/// can answer `has_more` without a second COUNT query. [`NO_LIMIT`] passes
/// through: there is no row past "everything".
pub fn over_fetch(limit: i64) -> i64 {
    match limit {
        NO_LIMIT => NO_LIMIT,
        n => n.saturating_add(1),
    }
}

/// `?,?,?…` for `count` bound parameters, for the queries whose `IN` list is
/// only known at runtime. Every value is still bound, never formatted in.
pub(crate) fn placeholders(count: usize) -> String {
    let mut out = String::with_capacity(count * 2);
    for i in 0..count {
        if i > 0 {
            out.push(',');
        }
        out.push('?');
    }
    out
}

/// `Connection::query_row` for fixed SQL on a read path: the statement stays
/// compiled on the connection. Compiling usually costs more than running.
pub(crate) trait CachedQuery {
    fn query_row_cached<T, P, F>(&self, sql: &str, params: P, row: F) -> rusqlite::Result<T>
    where
        P: rusqlite::Params,
        F: FnOnce(&rusqlite::Row<'_>) -> rusqlite::Result<T>;
}

impl CachedQuery for rusqlite::Connection {
    fn query_row_cached<T, P, F>(&self, sql: &str, params: P, row: F) -> rusqlite::Result<T>
    where
        P: rusqlite::Params,
        F: FnOnce(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
    {
        self.prepare_cached(sql)?.query_row(params, row)
    }
}

/// `ids` as the JSON array that `IN (SELECT value FROM json_each(?n))` reads.
/// One bound value whatever the count, so the statement's text never changes
/// and stays cached, where a list of `?` compiles again for each length.
pub(crate) fn json_ids<'a>(ids: impl IntoIterator<Item = &'a i64>) -> String {
    use std::fmt::Write as _;
    let mut out = String::from("[");
    for id in ids {
        if out.len() > 1 {
            out.push(',');
        }
        let _ = write!(out, "{id}");
    }
    out.push(']');
    out
}

/// SQL predicate restricting `column` (a project id, or an expression that
/// resolves to one) to the projects the caller may see, plus the ids to bind.
///
/// `None` means the caller is unrestricted; an empty set means they may see
/// nothing at all, which is a real state (a user who belongs to no project)
/// and must match no row rather than every row. Callers splice this into the
/// `WHERE` clause so scoping happens before `ORDER BY`/`LIMIT` — filtering
/// hits out in transport, after the page was cut, silently shortens pages.
pub(crate) fn project_visibility_sql(
    column: &str,
    visible: Option<&std::collections::HashSet<i64>>,
) -> (String, Vec<i64>) {
    match visible {
        None => ("1=1".into(), Vec::new()),
        Some(ids) if ids.is_empty() => ("1=0".into(), Vec::new()),
        Some(ids) => (
            format!("{column} IN ({})", vec!["?"; ids.len()].join(", ")),
            ids.iter().copied().collect(),
        ),
    }
}

/// A single user edit can write each field with a separate UPDATE. Give the
/// audit triggers a common starting point while this savepoint holds the
/// writer. Nested edits share it, and rollback clears it on failure.
pub(crate) fn audited_edit<T>(
    conn: &rusqlite::Connection,
    name: &str,
    edit: impl FnOnce() -> Result<T, crate::error::LificError>,
) -> Result<T, crate::error::LificError> {
    savepoint(conn, name, || {
        let started = conn.execute(
            "UPDATE webhook_state SET edit_start = (SELECT COALESCE(MAX(id),0) FROM audit_log)
             WHERE edit_start IS NULL AND EXISTS (SELECT 1 FROM webhook_settings WHERE url IS NOT NULL)",
            [],
        )?;
        let value = edit()?;
        if started != 0 {
            conn.execute("UPDATE webhook_state SET edit_start = NULL", [])?;
        }
        Ok(value)
    })
}

/// Run a closure inside a SQLite SAVEPOINT so that multi-statement writes are atomic.
/// On success the savepoint is released; on error it is rolled back.
pub(crate) fn savepoint<F, T>(
    conn: &rusqlite::Connection,
    name: &str,
    f: F,
) -> Result<T, crate::error::LificError>
where
    F: FnOnce() -> Result<T, crate::error::LificError>,
{
    conn.execute_batch(&format!("SAVEPOINT {name}"))?;
    match f() {
        Ok(val) => {
            conn.execute_batch(&format!("RELEASE {name}"))?;
            Ok(val)
        }
        Err(e) => {
            // Best-effort rollback — if this fails, the outer transaction will
            // still see the savepoint and rollback at its level.
            let _ = conn.execute_batch(&format!("ROLLBACK TO {name}"));
            let _ = conn.execute_batch(&format!("RELEASE {name}"));
            Err(e)
        }
    }
}

// Re-export everything so callers don't need to know the internal split.
// (activity is accessed via queries::activity:: directly, like users —
// its names are only used by the API/MCP read surface.)
pub use issues::*;
pub use pages::*;
pub use projects::*;
pub use resources::*;
pub use search::*;
// users module is accessed via queries::users:: directly (not wildcard re-exported)
// to keep the namespace clean — user functions are only used by auth/CLI code.

#[cfg(test)]
mod tests {
    use super::{
        DEFAULT_PAGE_LIMIT, MAX_PAGE_LIMIT, NO_LIMIT, Page, page, page_unbounded, page_with,
        unescape_text,
    };

    // ── page ──────────────────────────────────────────────────

    #[test]
    fn page_defaults_when_nothing_is_supplied() {
        assert_eq!(page(None, None), (DEFAULT_PAGE_LIMIT, 0));
    }

    #[test]
    fn page_passes_through_values_inside_the_bounds() {
        assert_eq!(page(Some(10), Some(25)), (10, 25));
        assert_eq!(page(Some(1), Some(0)), (1, 0));
        assert_eq!(page(Some(MAX_PAGE_LIMIT), Some(0)), (MAX_PAGE_LIMIT, 0));
    }

    // SQLite reads LIMIT -1 as "no limit", so a negative or zero limit must
    // floor at 1 rather than dumping the whole table (LIF-141 class).
    #[test]
    fn page_floors_zero_and_negative_limits_at_one() {
        assert_eq!(page(Some(0), None).0, 1);
        assert_eq!(page(Some(-1), None).0, 1);
        assert_eq!(page(Some(i64::MIN), None).0, 1);
    }

    #[test]
    fn page_caps_oversized_limits() {
        assert_eq!(page(Some(MAX_PAGE_LIMIT + 1), None).0, MAX_PAGE_LIMIT);
        assert_eq!(page(Some(i64::MAX), None).0, MAX_PAGE_LIMIT);
    }

    #[test]
    fn page_floors_negative_offsets_at_zero() {
        assert_eq!(page(None, Some(-10)).1, 0);
        assert_eq!(page(None, Some(i64::MIN)).1, 0);
    }

    // ── page_with ─────────────────────────────────────────────

    #[test]
    fn page_with_honours_a_query_specific_default_and_cap() {
        assert_eq!(page_with(None, None, 20, 200), (20, 0));
        assert_eq!(page_with(Some(999), None, 20, 200).0, 200);
        assert_eq!(page_with(Some(0), Some(-3), 20, 200), (1, 0));
    }

    // ── page_unbounded ────────────────────────────────────────

    #[test]
    fn page_unbounded_treats_an_absent_limit_as_no_limit() {
        assert_eq!(page_unbounded(None, None), (NO_LIMIT, 0));
        assert_eq!(page_unbounded(None, Some(7)), (NO_LIMIT, 7));
    }

    #[test]
    fn page_unbounded_clamps_a_supplied_limit_like_page() {
        assert_eq!(page_unbounded(Some(10), None).0, 10);
        assert_eq!(page_unbounded(Some(0), None).0, 1);
        assert_eq!(page_unbounded(Some(-5), None).0, 1);
        assert_eq!(page_unbounded(Some(i64::MAX), None).0, MAX_PAGE_LIMIT);
        assert_eq!(page_unbounded(Some(5), Some(-5)).1, 0);
    }

    #[test]
    fn page_from_over_fetch_handles_signed_bounds() {
        assert_eq!(
            Page::from_over_fetch(vec![1, 2], -1),
            Page {
                items: Vec::new(),
                has_more: true,
            }
        );
        assert_eq!(
            Page::from_over_fetch(vec![1, 2], i64::MAX),
            Page {
                items: vec![1, 2],
                has_more: false,
            }
        );
    }

    #[test]
    fn unescape_text_preserves_literal_newline_escape_in_multiline_content() {
        let input = "```c\nprintf(\"\\n\");\n```";

        assert_eq!(unescape_text(input), input);
    }

    #[test]
    fn unescape_text_preserves_literal_tab_escape_when_input_has_real_tab() {
        let input = "column\tprintf(\"\\t\");";

        assert_eq!(unescape_text(input), input);
    }

    #[test]
    fn unescape_text_repairs_single_line_double_escaped_newline() {
        assert_eq!(unescape_text("line1\\nline2"), "line1\nline2");
    }

    #[test]
    fn json_ids_writes_what_json_each_reads() {
        assert_eq!(super::json_ids(&[]), "[]");
        assert_eq!(super::json_ids(&[7]), "[7]");
        assert_eq!(
            super::json_ids(&[7, -1, i64::MAX]),
            "[7,-1,9223372036854775807]"
        );
    }
}
