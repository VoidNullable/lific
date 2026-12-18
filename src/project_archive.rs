//! Local project portability. Archive data supplies neither SQL nor extraction destinations.
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io::{BufReader, Read, Write};
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::db::{self, DbPool};
use crate::error::LificError;
use crate::storage::{AttachmentStore, valid_sha256};

/// Format 4 appends the optional icon to Feature rows. Older archives
/// still import: see [`upgrade_manifest`].
const VERSION: u32 = 4;

/// Imported marks must leave room for future allocations.
const MAX_NUMBER_HIGH_WATER: i64 = 1_000_000_000;

/// One resource profile for a whole export or import.
///
/// Every ceiling in this module reads from the profile that is active on the
/// current thread, so the local operator keeps the generous CLI budget while
/// an HTTP caller gets a much smaller one. The limits are enforced while the
/// work happens (row by row, entry by entry, byte by byte), never as a
/// post-hoc size check on something already built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Manifest JSON bytes, in either direction.
    pub max_metadata: u64,
    /// One attachment blob.
    pub max_blob: u64,
    /// Every attachment blob added together.
    pub max_blob_total: u64,
    /// The gzip archive file itself.
    pub max_compressed: u64,
    /// Everything the gzip stream is allowed to decompress to.
    pub max_expanded: u64,
    /// Distinct blobs.
    pub max_blobs: usize,
    /// Rows across every table, and the cap on generated report messages.
    pub max_rows: usize,
}

impl Limits {
    /// The local operator's profile: they already hold the database file.
    pub const CLI: Self = Self {
        max_metadata: 64 * 1024 * 1024,
        max_blob: 256 * 1024 * 1024,
        max_blob_total: 2 * 1024 * 1024 * 1024,
        max_compressed: 2 * 1024 * 1024 * 1024,
        max_expanded: 2 * 1024 * 1024 * 1024 + 64 * 1024 * 1024 + 16 * 1024 * 1024,
        max_blobs: 10_000,
        max_rows: 200_000,
    };

    /// The HTTP profile. A browser upload runs on shared server resources, so
    /// it gets budgets an instance can absorb rather than the operator's.
    /// These exact numbers are the contract `GET /api/project-archives`
    /// publishes; changing one changes that response.
    pub const WEB: Self = Self {
        max_metadata: 16 * 1024 * 1024,
        max_blob: 64 * 1024 * 1024,
        // Metadata plus blobs plus tar framing has to stay under
        // `max_expanded`, or this profile could build an archive it would
        // then refuse to read back.
        max_blob_total: 192 * 1024 * 1024,
        max_compressed: 128 * 1024 * 1024,
        max_expanded: 256 * 1024 * 1024,
        max_blobs: 2_000,
        max_rows: 50_000,
    };
}

thread_local! {
    /// The profile in force for the current export/import. Both entry points
    /// run their whole body synchronously on one thread (the CLI's own, or a
    /// `spawn_blocking` worker), so a thread-local is the narrowest way to
    /// reach the serde deserializers, which have no place to take an
    /// argument.
    static ACTIVE_LIMITS: std::cell::Cell<Limits> = const { std::cell::Cell::new(Limits::CLI) };
}

fn limits() -> Limits {
    ACTIVE_LIMITS.with(std::cell::Cell::get)
}

/// Installs `limits` for as long as it is held, then restores the previous
/// profile. Restoring matters because the CLI default has to survive a web
/// import that ran earlier on the same pooled blocking thread.
struct ActiveLimits(Limits);

impl ActiveLimits {
    fn enter(new: Limits) -> Self {
        Self(ACTIVE_LIMITS.with(|cell| cell.replace(new)))
    }
}

impl Drop for ActiveLimits {
    fn drop(&mut self) {
        ACTIVE_LIMITS.with(|cell| cell.set(self.0));
    }
}

/// Render a byte ceiling the way the error messages have always spelled it.
fn size_label(bytes: u64) -> String {
    const GIB: u64 = 1024 * 1024 * 1024;
    if bytes >= GIB && bytes.is_multiple_of(GIB) {
        format!("{} GiB", bytes / GIB)
    } else {
        format!("{} MiB", bytes / (1024 * 1024))
    }
}

type Result<T> = std::result::Result<T, LificError>;
type Row = Vec<Value>;
type IdMaps = BTreeMap<&'static str, BTreeMap<i64, i64>>;

fn invalid(message: impl Into<String>) -> LificError {
    LificError::BadRequest(format!("project archive: {}", message.into()))
}
fn io(error: std::io::Error) -> LificError {
    LificError::Internal(format!("project archive I/O: {error}"))
}
/// A deliberate resource ceiling, not a malformed archive. 413, so a client
/// can tell "too big for this instance" from "this file is broken".
fn too_large(message: impl Into<String>) -> LificError {
    LificError::PayloadTooLarge(format!("project archive: {}", message.into()))
}

thread_local! {
    /// Set whenever a ceiling is hit somewhere that can only report an opaque
    /// error: a serde visitor, or a `Write` impl. Read back by the caller to
    /// classify the failure from our own flag rather than from error text the
    /// archive author influences.
    static BUDGET_TRIPPED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn arm_budget_marker() {
    BUDGET_TRIPPED.with(|tripped| tripped.set(false));
}
fn budget_marker_tripped() -> bool {
    BUDGET_TRIPPED.with(std::cell::Cell::get)
}
/// Raise a deserializer error that the marker identifies as a budget trip.
fn budget<E: serde::de::Error>(message: &'static str) -> E {
    BUDGET_TRIPPED.with(|tripped| tripped.set(true));
    E::custom(message)
}
fn metadata_too_large() -> LificError {
    too_large(format!(
        "metadata exceeds {}",
        size_label(limits().max_metadata)
    ))
}
fn blob_too_large() -> LificError {
    too_large(format!("blob exceeds {}", size_label(limits().max_blob)))
}
/// Unreadable archive bytes are the caller's problem, not a server fault. A
/// stream cut short by our own expansion budget is a resource answer, and the
/// marker is what tells the two apart.
fn malformed(error: std::io::Error) -> LificError {
    if budget_marker_tripped() {
        return too_large(format!(
            "archive contents exceed {}",
            size_label(limits().max_expanded)
        ));
    }
    invalid(format!("unreadable archive: {error}"))
}
fn compressed_too_large() -> LificError {
    too_large(format!(
        "compressed archive exceeds {}",
        size_label(limits().max_compressed)
    ))
}

struct Spec {
    name: &'static str,
    columns: &'static str,
    scope: &'static str,
}
// This list, including column order, is format v2. No SELECT * and no schema dump.
// `page_revisions` (LIF-480) is left out on purpose: its seqs are instance-scoped
// and mean nothing on the importing instance.
const SPECS: &[Spec] = &[
    Spec {
        name: "projects",
        columns: "id,name,identifier,description,emoji,created_at,updated_at,sort_order",
        scope: "id = ?1",
    },
    Spec {
        name: "modules",
        columns: "id,project_id,name,description,status,created_at,updated_at,emoji",
        scope: "project_id = ?1",
    },
    Spec {
        name: "labels",
        columns: "id,project_id,name,color",
        scope: "project_id = ?1",
    },
    Spec {
        name: "folders",
        columns: "id,project_id,parent_id,name,sort_order",
        scope: "project_id = ?1",
    },
    Spec {
        name: "issues",
        columns: "id,project_id,sequence,title,description,status,priority,module_id,sort_order,start_date,target_date,created_at,updated_at,source,deleted_at",
        scope: "project_id = ?1",
    },
    Spec {
        name: "pages",
        columns: "id,project_id,folder_id,title,content,sort_order,created_at,updated_at,sequence,status,pinned,deleted_at",
        scope: "project_id = ?1",
    },
    // LIF-524. Archives written before conventions pages existed lack it.
    Spec {
        name: "project_conventions",
        columns: "project_id,page_id,enabled",
        scope: "project_id = ?1",
    },
    Spec {
        name: "plans",
        columns: "id,project_id,sequence,issue_id,title,status,created_at,updated_at",
        scope: "project_id = ?1",
    },
    Spec {
        name: "plan_steps",
        columns: "id,plan_id,parent_step_id,position,title,description,issue_id,done,reopened_via_issue_at,created_at,edited_at",
        scope: "plan_id IN (SELECT id FROM plans WHERE project_id = ?1)",
    },
    // Features and Milestones (migrations 080 to 082). Archives written
    // before they existed lack these tables; see `OPTIONAL_TABLES`. Account
    // IDs (`activated_by`, `closed_by`, `verified_by`) do not travel, like
    // every other account ID here; `verifier` is the stored name snapshot.
    Spec {
        name: "features",
        columns: "id,project_id,sequence,module_id,title,description,status,created_at,updated_at,emoji",
        scope: "project_id = ?1",
    },
    Spec {
        name: "feature_issues",
        columns: "feature_id,issue_id,created_at",
        scope: "feature_id IN (SELECT id FROM features WHERE project_id = ?1)",
    },
    Spec {
        name: "feature_plans",
        columns: "feature_id,plan_id,created_at",
        scope: "feature_id IN (SELECT id FROM features WHERE project_id = ?1)",
    },
    Spec {
        name: "milestones",
        columns: "id,project_id,sequence,title,goal,status,start_date,target_date,activated_at,closed_at,final_figures,check_mark,created_at,updated_at",
        scope: "project_id = ?1",
    },
    // `source_id` names an Issue, Plan or Feature by `source`, and may name
    // one that was deleted since; see `delivery::retained_reference`.
    Spec {
        name: "milestone_issues",
        columns: "milestone_id,issue_id,source,source_id,source_label,created_at",
        scope: "milestone_id IN (SELECT id FROM milestones WHERE project_id = ?1)",
    },
    Spec {
        name: "milestone_plans",
        columns: "milestone_id,plan_id,created_at",
        scope: "milestone_id IN (SELECT id FROM milestones WHERE project_id = ?1)",
    },
    Spec {
        name: "milestone_features",
        columns: "milestone_id,feature_id,created_at",
        scope: "milestone_id IN (SELECT id FROM milestones WHERE project_id = ?1)",
    },
    // The starting scope keeps Issues that were purged or moved away since
    // activation, so `issue_id` is not a foreign key here either.
    Spec {
        name: "milestone_baseline",
        columns: "milestone_id,issue_id,identifier,title,status",
        scope: "milestone_id IN (SELECT id FROM milestones WHERE project_id = ?1)",
    },
    Spec {
        name: "milestone_checks",
        columns: "id,milestone_id,number,title,description,required,created_at,updated_at",
        scope: "milestone_id IN (SELECT id FROM milestones WHERE project_id = ?1)",
    },
    Spec {
        name: "milestone_check_results",
        columns: "id,check_id,result,note,url,attachment_id,verifier,transport,recorded_at",
        scope: "check_id IN (SELECT c.id FROM milestone_checks c JOIN milestones m ON m.id = c.milestone_id WHERE m.project_id = ?1)",
    },
    Spec {
        name: "comments",
        columns: "id,issue_id,page_id,content,created_at,updated_at,deleted_at,imported_author,kind",
        scope: "issue_id IN (SELECT id FROM issues WHERE project_id = ?1) OR page_id IN (SELECT id FROM pages WHERE project_id = ?1)",
    },
    Spec {
        name: "issue_labels",
        columns: "issue_id,label_id",
        scope: "issue_id IN (SELECT id FROM issues WHERE project_id = ?1)",
    },
    Spec {
        name: "page_labels",
        columns: "page_id,label_id",
        scope: "page_id IN (SELECT id FROM pages WHERE project_id = ?1)",
    },
    Spec {
        name: "issue_relations",
        columns: "source_id,target_id,relation_type",
        scope: "source_id IN (SELECT id FROM issues WHERE project_id = ?1) OR target_id IN (SELECT id FROM issues WHERE project_id = ?1)",
    },
    // LIF-484. `username` is not a column: the account id means nothing on
    // another instance, so the wait travels by name and binds to the
    // destination account of that name on import (see `insert_wait`).
    // Archives written before this table existed simply lack it.
    Spec {
        name: "issue_waits",
        columns: "id,issue_id,kind,username,earliest,latest,note,created_at",
        scope: "issue_id IN (SELECT id FROM issues WHERE project_id = ?1)",
    },
    // LIF-147. Same by-name binding as waits; a NULL username is the
    // "any human" mark. See `insert_assignee`.
    Spec {
        name: "issue_assignees",
        columns: "id,issue_id,username,created_at",
        scope: "issue_id IN (SELECT id FROM issues WHERE project_id = ?1)",
    },
    Spec {
        name: "page_issue_links",
        columns: "page_id,issue_id",
        scope: "page_id IN (SELECT id FROM pages WHERE project_id = ?1) OR issue_id IN (SELECT id FROM issues WHERE project_id = ?1)",
    },
    Spec {
        name: "attachment_links",
        columns: "attachment_id,entity_type,entity_id,created_at",
        scope: "(entity_type = 'issue' AND entity_id IN (SELECT id FROM issues WHERE project_id = ?1)) OR (entity_type = 'page' AND entity_id IN (SELECT id FROM pages WHERE project_id = ?1)) OR (entity_type = 'comment' AND entity_id IN (SELECT c.id FROM comments c LEFT JOIN issues i ON i.id = c.issue_id LEFT JOIN pages p ON p.id = c.page_id WHERE i.project_id = ?1 OR p.project_id = ?1))",
    },
    // The files a Feature's description uses (migration 083). Archives
    // written before it lack the table; see `OPTIONAL_TABLES`.
    Spec {
        name: "feature_attachments",
        columns: "feature_id,attachment_id,created_at",
        scope: "feature_id IN (SELECT id FROM features WHERE project_id = ?1)",
    },
    Spec {
        name: "attachments",
        columns: "id,sha256,filename,mime,size_bytes,created_at,width,height,alt_text,imported_author",
        // Check evidence can be an upload nothing links to, so it is in
        // scope through the check result that names it. A file a Feature
        // keeps is in scope through that Feature.
        scope: "id IN (SELECT attachment_id FROM attachment_links WHERE (entity_type = 'issue' AND entity_id IN (SELECT id FROM issues WHERE project_id = ?1)) OR (entity_type = 'page' AND entity_id IN (SELECT id FROM pages WHERE project_id = ?1)) OR (entity_type = 'comment' AND entity_id IN (SELECT c.id FROM comments c LEFT JOIN issues i ON i.id = c.issue_id LEFT JOIN pages p ON p.id = c.page_id WHERE i.project_id = ?1 OR p.project_id = ?1))) OR id IN (SELECT r.attachment_id FROM milestone_check_results r JOIN milestone_checks c ON c.id = r.check_id JOIN milestones m ON m.id = c.milestone_id WHERE m.project_id = ?1) OR id IN (SELECT fa.attachment_id FROM feature_attachments fa JOIN features f ON f.id = fa.feature_id WHERE f.project_id = ?1)",
    },
    Spec {
        name: "audit_log",
        columns: "id,ts,transport,entity_type,entity_id,entity_label,project_id,issue_id,page_id,action,field,old_value,new_value,imported_author,imported_source",
        scope: "project_id = ?1 AND entity_type IN ('project','module','label','folder','issue','page','comment','plan','plan_step','feature','milestone') AND (entity_type <> 'project' OR field IS NULL OR field IN ('name','identifier','description','emoji','sort_order'))",
    },
    Spec {
        name: "status_transitions",
        columns: "id,issue_id,from_status,to_status,transport,created_at,imported_author,imported_source",
        scope: "issue_id IN (SELECT id FROM issues WHERE project_id = ?1)",
    },
];

impl Spec {
    fn cols(&self) -> Vec<&'static str> {
        self.columns.split(',').collect()
    }
    fn index(&self, name: &str) -> usize {
        self.cols()
            .iter()
            .position(|c| *c == name)
            .expect("static archive column")
    }
    fn get<'a>(&self, row: &'a Row, name: &str) -> &'a Value {
        &row[self.index(name)]
    }
    fn set(&self, row: &mut Row, name: &str, value: Value) {
        row[self.index(name)] = value;
    }
}
/// The `WHERE` clause (bound to the project ID as `?1`) that decides which
/// rows of `table` belong to a project's archive.
pub(crate) fn table_scope(table: &str) -> Result<&'static str> {
    Ok(spec(table)?.scope)
}

fn spec(name: &str) -> Result<&'static Spec> {
    SPECS
        .iter()
        .find(|s| s.name == name)
        .ok_or_else(|| invalid("unknown table"))
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Table {
    name: String,
    #[serde(deserialize_with = "parse_rows")]
    rows: Vec<Row>,
}

// Reject nested objects/arrays while parsing, before constructing a Value tree.
// Fixed row widths and row counts also bound Vec overhead for tiny JSON inputs.
fn parse_rows<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Vec<Row>, D::Error> {
    use serde::de::{Error, SeqAccess, Visitor};
    struct Scalar(Value);
    impl<'de> Deserialize<'de> for Scalar {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
            struct V;
            impl<'de> Visitor<'de> for V {
                type Value = Scalar;
                fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                    f.write_str("a scalar database value")
                }
                fn visit_unit<E: Error>(self) -> std::result::Result<Scalar, E> {
                    Ok(Scalar(Value::Null))
                }
                fn visit_i64<E: Error>(self, v: i64) -> std::result::Result<Scalar, E> {
                    Ok(Scalar(v.into()))
                }
                fn visit_u64<E: Error>(self, v: u64) -> std::result::Result<Scalar, E> {
                    let n = i64::try_from(v).map_err(E::custom)?;
                    Ok(Scalar(n.into()))
                }
                fn visit_f64<E: Error>(self, v: f64) -> std::result::Result<Scalar, E> {
                    serde_json::Number::from_f64(v)
                        .map(|n| Scalar(n.into()))
                        .ok_or_else(|| E::custom("nonfinite number"))
                }
                fn visit_str<E: Error>(self, v: &str) -> std::result::Result<Scalar, E> {
                    Ok(Scalar(v.into()))
                }
                fn visit_string<E: Error>(self, v: String) -> std::result::Result<Scalar, E> {
                    Ok(Scalar(v.into()))
                }
            }
            d.deserialize_any(V)
        }
    }
    struct ParsedRow(Row);
    impl<'de> Deserialize<'de> for ParsedRow {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
            struct V;
            impl<'de> Visitor<'de> for V {
                type Value = ParsedRow;
                fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                    f.write_str("a bounded row")
                }
                fn visit_seq<A: SeqAccess<'de>>(
                    self,
                    mut a: A,
                ) -> std::result::Result<ParsedRow, A::Error> {
                    let mut row = Vec::new();
                    while let Some(Scalar(v)) = a.next_element()? {
                        if row.len() == 15 {
                            return Err(A::Error::custom("too many columns"));
                        }
                        row.push(v);
                    }
                    if row.is_empty() {
                        return Err(A::Error::custom("empty row"));
                    }
                    Ok(ParsedRow(row))
                }
            }
            d.deserialize_seq(V)
        }
    }
    struct V;
    impl<'de> Visitor<'de> for V {
        type Value = Vec<Row>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("bounded project rows")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> std::result::Result<Vec<Row>, A::Error> {
            let mut rows = Vec::new();
            while let Some(ParsedRow(row)) = a.next_element()? {
                if rows.len() == limits().max_rows {
                    return Err(budget("too many rows"));
                }
                rows.push(row);
            }
            Ok(rows)
        }
    }
    d.deserialize_seq(V)
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Blob {
    sha256: String,
    size: u64,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format_version: u32,
    exported_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    number_high_water: Option<NumberHighWater>,
    #[serde(deserialize_with = "parse_tables")]
    tables: Vec<Table>,
    #[serde(deserialize_with = "parse_blobs")]
    blobs: Vec<Blob>,
    #[serde(deserialize_with = "parse_references")]
    external_references: Vec<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NumberHighWater {
    issues: i64,
    pages: i64,
    plans: i64,
    /// Absent from archives written before Features and Milestones.
    #[serde(default)]
    features: i64,
    #[serde(default)]
    milestones: i64,
}

impl NumberHighWater {
    fn read(conn: &Connection, project: i64) -> Result<Self> {
        Ok(conn
            .query_row(
                "SELECT issues, pages, plans, features, milestones
                   FROM project_number_sequences WHERE project_id = ?1",
                [project],
                |row| {
                    Ok(Self {
                        issues: row.get(0)?,
                        pages: row.get(1)?,
                        plans: row.get(2)?,
                        features: row.get(3)?,
                        milestones: row.get(4)?,
                    })
                },
            )
            .optional()?
            .unwrap_or_default())
    }

    fn marks(&self) -> [(&'static str, i64); 5] {
        [
            ("issue", self.issues),
            ("page", self.pages),
            ("plan", self.plans),
            ("feature", self.features),
            ("milestone", self.milestones),
        ]
    }

    fn apply(&self, conn: &Connection, project: i64) -> Result<()> {
        // Import suspends triggers. Seed from the rows as well as the archive
        // so legacy archives and restore hooks cannot leave counters behind.
        conn.execute(
            "INSERT INTO project_number_sequences (project_id, issues, pages, plans, features, milestones)
             VALUES (?1,
                 MAX(?2, (SELECT COALESCE(MAX(sequence), 0) FROM issues WHERE project_id = ?1),
                         (SELECT COALESCE(MAX(sequence), 0) FROM issue_aliases WHERE project_id = ?1)),
                 MAX(?3, (SELECT COALESCE(MAX(sequence), 0) FROM pages WHERE project_id = ?1)),
                 MAX(?4, (SELECT COALESCE(MAX(sequence), 0) FROM plans WHERE project_id = ?1)),
                 MAX(?5, (SELECT COALESCE(MAX(sequence), 0) FROM features WHERE project_id = ?1)),
                 MAX(?6, (SELECT COALESCE(MAX(sequence), 0) FROM milestones WHERE project_id = ?1)))
             ON CONFLICT(project_id) DO UPDATE SET
                 issues = MAX(issues, excluded.issues),
                 pages = MAX(pages, excluded.pages),
                 plans = MAX(plans, excluded.plans),
                 features = MAX(features, excluded.features),
                 milestones = MAX(milestones, excluded.milestones)",
            params![
                project,
                self.issues,
                self.pages,
                self.plans,
                self.features,
                self.milestones
            ],
        )?;
        Ok(())
    }
}

fn parse_tables<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Vec<Table>, D::Error> {
    use serde::de::{SeqAccess, Visitor};
    struct V;
    impl<'de> Visitor<'de> for V {
        type Value = Vec<Table>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("bounded archive tables")
        }
        fn visit_seq<A: SeqAccess<'de>>(
            self,
            mut a: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut tables = Vec::new();
            let mut rows = 0usize;
            while let Some(table) = a.next_element::<Table>()? {
                rows += table.rows.len();
                if tables.len() == SPECS.len() || rows > limits().max_rows {
                    return Err(budget("too many tables or rows"));
                }
                tables.push(table);
            }
            Ok(tables)
        }
    }
    d.deserialize_seq(V)
}

fn bounded_list<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
    max: usize,
) -> std::result::Result<Vec<T>, D::Error> {
    use serde::de::{SeqAccess, Visitor};
    struct V<T>(usize, std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for V<T> {
        type Value = Vec<T>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a bounded list")
        }
        fn visit_seq<A: SeqAccess<'de>>(
            self,
            mut a: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut values = Vec::new();
            while let Some(value) = a.next_element()? {
                if values.len() == self.0 {
                    return Err(budget("too many list entries"));
                }
                values.push(value);
            }
            Ok(values)
        }
    }
    d.deserialize_seq(V::<T>(max, std::marker::PhantomData))
}

fn parse_blobs<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Vec<Blob>, D::Error> {
    bounded_list::<D, Blob>(d, limits().max_blobs)
}
fn parse_references<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Vec<String>, D::Error> {
    bounded_list::<D, String>(d, limits().max_rows)
}
impl Manifest {
    fn rows(&self, name: &str) -> &[Row] {
        &self
            .tables
            .iter()
            .find(|t| t.name == name)
            .expect("validated table")
            .rows
    }
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub project: String,
    pub rows: usize,
    pub blobs: usize,
    pub external_references: Vec<String>,
}

fn number(value: &Value) -> Result<i64> {
    value
        .as_i64()
        .ok_or_else(|| invalid("expected an integer ID"))
}
fn text(value: &Value) -> Result<&str> {
    value.as_str().ok_or_else(|| invalid("expected text"))
}
fn sql_value(value: &Value) -> Result<rusqlite::types::Value> {
    use rusqlite::types::Value as Sql;
    match value {
        Value::Null => Ok(Sql::Null),
        Value::String(s) => Ok(Sql::Text(s.clone())),
        Value::Number(n) => n
            .as_i64()
            .map(Sql::Integer)
            .or_else(|| n.as_f64().map(Sql::Real))
            .ok_or_else(|| invalid("invalid number")),
        _ => Err(invalid("rows may contain only text, numbers, or null")),
    }
}

fn read_table(
    conn: &Connection,
    s: &Spec,
    project: i64,
    bytes: &mut u64,
    remaining_rows: &mut usize,
) -> Result<Table> {
    let columns = s.cols().into_iter().map(|c| {
        if c == "imported_author" {
            let actor = match s.name { "comments" => "user_id", "attachments" => "uploader_id", _ => "actor_user_id" };
            format!("COALESCE(imported_author, (SELECT COALESCE(NULLIF(display_name,''), username) || ' (imported)' FROM users WHERE id = {}.{actor}), 'Unknown author (imported)')", s.name)
        } else if s.name == "issue_waits" && c == "username" {
            "(SELECT username FROM users WHERE id = issue_waits.user_id)".to_string()
        } else if s.name == "issue_assignees" && c == "username" {
            "(SELECT username FROM users WHERE id = issue_assignees.user_id)".to_string()
        } else { c.to_string() }
    }).collect::<Vec<_>>().join(",");
    let sql = format!(
        "SELECT {columns} FROM {} WHERE ({}) ORDER BY {} LIMIT {}",
        s.name,
        s.scope,
        delivery::row_order(s.name),
        limits().max_rows + 1
    );
    let mut stmt = conn.prepare(&sql)?;
    let count = s.cols().len();
    let mut cursor = stmt.query([project])?;
    let mut rows = Vec::new();
    while let Some(row) = cursor.next()? {
        let mut values = Vec::with_capacity(count);
        for index in 0..count {
            use rusqlite::types::ValueRef;
            values.push(match row.get_ref(index)? {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(v) => v.into(),
                ValueRef::Real(v) => serde_json::Number::from_f64(v)
                    .ok_or_else(|| invalid("nonfinite value"))?
                    .into(),
                ValueRef::Text(v) => {
                    *bytes += v.len() as u64;
                    if *bytes > limits().max_metadata {
                        return Err(metadata_too_large());
                    }
                    std::str::from_utf8(v)
                        .map_err(|_| invalid("invalid UTF-8 in database"))?
                        .into()
                }
                ValueRef::Blob(_) => return Err(invalid("unexpected SQL blob")),
            });
        }
        rows.push(values);
        *remaining_rows = remaining_rows
            .checked_sub(1)
            .ok_or_else(|| too_large("too many rows"))?;
    }
    Ok(Table {
        name: s.name.into(),
        rows,
    })
}

fn table_for_entity(entity: &str) -> Result<&'static str> {
    match entity {
        "project" => Ok("projects"),
        "module" => Ok("modules"),
        "label" => Ok("labels"),
        "folder" => Ok("folders"),
        "issue" => Ok("issues"),
        "page" => Ok("pages"),
        "comment" => Ok("comments"),
        "plan" => Ok("plans"),
        "plan_step" => Ok("plan_steps"),
        "feature" => Ok("features"),
        "milestone" => Ok("milestones"),
        _ => Err(invalid("unsupported entity type")),
    }
}

// Foreign keys which can legitimately point outside a project are detached on
// export and reported. On import every remaining reference must resolve locally.
fn foreign_keys(s: &Spec) -> Vec<(&'static str, &'static str, bool)> {
    let mut keys = Vec::new();
    for c in s.cols() {
        if delivery::retained_column(s.name, c) {
            continue;
        }
        let target = match c {
            "project_id" => "projects",
            "module_id" => "modules",
            "label_id" => "labels",
            "folder_id" | "parent_id" => "folders",
            "plan_id" => "plans",
            "parent_step_id" => "plan_steps",
            "issue_id" | "source_id" | "target_id" => "issues",
            "page_id" => "pages",
            "attachment_id" => "attachments",
            "feature_id" => "features",
            "milestone_id" => "milestones",
            "check_id" => "milestone_checks",
            _ => continue,
        };
        // A check result outlives its evidence file (ON DELETE SET NULL).
        let optional = matches!(
            c,
            "module_id" | "folder_id" | "parent_id" | "parent_step_id"
        ) || (c == "issue_id" && matches!(s.name, "plans" | "plan_steps"))
            || (c == "page_id" && s.name == "project_conventions")
            || (c == "attachment_id" && s.name == "milestone_check_results");
        keys.push((c, target, optional));
    }
    keys
}

fn source_maps(m: &Manifest) -> Result<IdMaps> {
    let mut maps = IdMaps::new();
    for t in &m.tables {
        let s = spec(&t.name)?;
        if !s.cols().contains(&"id") {
            continue;
        }
        let mut ids = BTreeMap::new();
        for row in &t.rows {
            let id = number(s.get(row, "id"))?;
            if id <= 0 || ids.insert(id, id).is_some() {
                return Err(invalid("duplicate or nonpositive row ID"));
            }
        }
        maps.insert(s.name, ids);
    }
    Ok(maps)
}

fn detach_external(m: &mut Manifest) -> Result<()> {
    let maps = source_maps(m)?;
    let mut external = RewriteState::new(&m.external_references)?;
    for t in &mut m.tables {
        let s = spec(&t.name)?;
        if s.name == "audit_log" {
            continue;
        }
        let mut kept = Vec::new();
        for mut row in t.rows.drain(..) {
            let mut keep = true;
            for (column, target, nullable) in foreign_keys(s) {
                let v = s.get(&row, column);
                if v.is_null() {
                    continue;
                }
                let id = number(v)?;
                if !maps[target].contains_key(&id) {
                    external.record(&[
                        s.name,
                        ".",
                        column,
                        " references source ",
                        target,
                        " ID ",
                        &id.to_string(),
                        "; not imported",
                    ])?;
                    if nullable {
                        s.set(&mut row, column, Value::Null);
                    } else {
                        keep = false;
                    }
                }
            }
            if keep {
                kept.push(row);
            }
        }
        t.rows = kept;
    }
    m.external_references = external.references.into_iter().collect();
    Ok(())
}

fn resolve_project(conn: &Connection, identifier: &str) -> Result<i64> {
    conn.query_row(
        "SELECT id FROM projects WHERE identifier = ?1",
        [identifier],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(|| invalid("project not found"))
}

#[cfg(test)]
fn collect_manifest(conn: &Connection, project: &str) -> Result<Manifest> {
    collect_manifest_by_id(conn, resolve_project(conn, project)?)
}

/// Collect by row ID, never by identifier. An identifier is a mutable label:
/// resolving it a second time can land on a different project than the one
/// the caller was authorized for.
fn collect_manifest_by_id(conn: &Connection, id: i64) -> Result<Manifest> {
    conn.query_row("SELECT 1 FROM projects WHERE id = ?1", [id], |r| {
        r.get::<_, i64>(0)
    })
    .optional()?
    .ok_or_else(|| invalid("project not found"))?;
    let mut m = Manifest {
        format_version: VERSION,
        exported_at: chrono::Utc::now().to_rfc3339(),
        number_high_water: Some(NumberHighWater::read(conn, id)?),
        tables: Vec::new(),
        blobs: Vec::new(),
        external_references: Vec::new(),
    };
    let mut bytes = 0;
    let mut remaining_rows = limits().max_rows;
    for s in SPECS {
        m.tables
            .push(read_table(conn, s, id, &mut bytes, &mut remaining_rows)?);
    }
    detach_external(&mut m)?;
    let s = spec("attachments")?;
    let mut blobs = BTreeMap::new();
    for row in m.rows("attachments") {
        let hash = text(s.get(row, "sha256"))?.to_string();
        let size = s
            .get(row, "size_bytes")
            .as_u64()
            .ok_or_else(|| invalid("invalid blob size"))?;
        if let Some(previous) = blobs.insert(hash, size)
            && previous != size
        {
            return Err(invalid("conflicting blob sizes"));
        }
    }
    m.blobs = blobs
        .into_iter()
        .map(|(sha256, size)| Blob { sha256, size })
        .collect();
    validate_manifest(&m)?;
    let maps = source_maps(&m)?;
    let mut external = RewriteState::new(&m.external_references)?;
    for t in &m.tables {
        let s = spec(&t.name)?;
        for row in &t.rows {
            for column in markdown_columns(s) {
                if let Some(body) = s.get(row, column).as_str() {
                    remap_markdown(body, &maps, &mut external)?;
                }
            }
        }
    }
    m.external_references = external.references.into_iter().collect();
    validate_manifest(&m)?;
    Ok(m)
}

fn encode_manifest(m: &Manifest) -> Result<Vec<u8>> {
    struct Bounded(Vec<u8>);
    impl Write for Bounded {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if self.0.len() as u64 + bytes.len() as u64 > limits().max_metadata {
                BUDGET_TRIPPED.with(|tripped| tripped.set(true));
                return Err(std::io::Error::other("metadata budget exhausted"));
            }
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut out = Bounded(Vec::new());
    arm_budget_marker();
    serde_json::to_writer(&mut out, m).map_err(|e| {
        if budget_marker_tripped() {
            metadata_too_large()
        } else {
            invalid(e.to_string())
        }
    })?;
    Ok(out.0)
}

fn regular(path: &Path) -> Result<File> {
    if !std::fs::symlink_metadata(path)
        .map_err(io)?
        .file_type()
        .is_file()
    {
        return Err(invalid("input must be a regular file, not a symlink"));
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let f = opts.open(path).map_err(io)?;
    if !f.metadata().map_err(io)?.is_file() {
        return Err(invalid("input is not a regular file"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if f.metadata().map_err(io)?.nlink() != 1 {
            return Err(invalid("hard-linked inputs are not accepted"));
        }
    }
    Ok(f)
}

fn check_store(store: &AttachmentStore) -> Result<()> {
    match std::fs::symlink_metadata(store.dir()) {
        Ok(m) if !m.file_type().is_dir() => Err(invalid(
            "attachment storage must be a directory, not a symlink",
        )),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io(e)),
    }
}

fn verified_blob(path: &Path, size: u64, hash: &str) -> Result<Vec<u8>> {
    if size > limits().max_blob {
        return Err(blob_too_large());
    }
    let file = regular(path)?;
    if file.metadata().map_err(io)?.len() != size {
        return Err(invalid("blob size mismatch"));
    }
    let mut bytes = Vec::new();
    file.take(size + 1).read_to_end(&mut bytes).map_err(io)?;
    if bytes.len() as u64 != size || format!("{:x}", Sha256::digest(&bytes)) != hash {
        return Err(invalid("blob checksum mismatch"));
    }
    Ok(bytes)
}

fn append<W: Write>(tar: &mut tar::Builder<W>, name: &str, bytes: &[u8]) -> Result<()> {
    let mut header = tar::Header::new_ustar();
    header.set_size(bytes.len() as u64);
    header.set_mode(0o600);
    header.set_cksum();
    tar.append_data(&mut header, name, bytes).map_err(io)
}

fn report(m: &Manifest) -> Result<Report> {
    Ok(Report {
        project: text(spec("projects")?.get(&m.rows("projects")[0], "identifier"))?.to_string(),
        rows: m.tables.iter().map(|t| t.rows.len()).sum(),
        blobs: m.blobs.len(),
        external_references: m.external_references.clone(),
    })
}

/// A writer that refuses to grow past `max`, so a ceiling is hit while the
/// archive is being produced rather than measured afterwards on a file that
/// already occupies the disk. `overflowed` carries the reason out past the
/// `io::Error` the `Write` trait forces us to return.
struct BoundedWriter<W: Write> {
    inner: W,
    written: u64,
    max: u64,
    overflowed: std::rc::Rc<std::cell::Cell<bool>>,
}

impl<W: Write> BoundedWriter<W> {
    fn new(inner: W, max: u64, overflowed: &std::rc::Rc<std::cell::Cell<bool>>) -> Self {
        Self {
            inner,
            written: 0,
            max,
            overflowed: std::rc::Rc::clone(overflowed),
        }
    }
}

/// [`BoundedWriter`] on the read side. Without it an over-budget stream is
/// indistinguishable from a truncated archive, and a resource refusal would
/// be reported as a broken file.
struct BoundedReader<R: Read> {
    inner: R,
    read: u64,
    max: u64,
}

impl<R: Read> BoundedReader<R> {
    fn new(inner: R, max: u64) -> Self {
        Self {
            inner,
            read: 0,
            max,
        }
    }
    fn into_inner(self) -> R {
        self.inner
    }
}

impl<R: Read> Read for BoundedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let read = self.inner.read(buf)?;
        self.read = self.read.saturating_add(read as u64);
        if self.read > self.max {
            BUDGET_TRIPPED.with(|tripped| tripped.set(true));
            return Err(std::io::Error::other("expansion budget exhausted"));
        }
        Ok(read)
    }
}

impl<W: Write> Write for BoundedWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let total = self.written.saturating_add(bytes.len() as u64);
        if total > self.max {
            self.overflowed.set(true);
            return Err(std::io::Error::other("project archive exceeds its limit"));
        }
        let written = self.inner.write(bytes)?;
        self.written += written as u64;
        Ok(written)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

pub fn export(pool: &DbPool, store: &AttachmentStore, project: &str, out: &Path) -> Result<Report> {
    export_with(pool, store, project, out, Limits::CLI, &|_| Ok(()))
}

/// Export the project named by `project`, resolving the identifier inside the
/// snapshot. For the local operator, who owns the database anyway.
pub fn export_with(
    pool: &DbPool,
    store: &AttachmentStore,
    project: &str,
    out: &Path,
    profile: Limits,
    authorize: &dyn Fn(&Connection) -> Result<()>,
) -> Result<Report> {
    export_inner(
        pool,
        store,
        out,
        profile,
        &|conn| resolve_project(conn, project),
        authorize,
    )
}

/// Export the project with this row ID. The ID is immutable, so a rename or a
/// reassignment of the identifier between the caller's authorization check and
/// this snapshot cannot redirect the export at a different project.
pub fn export_by_id_with(
    pool: &DbPool,
    store: &AttachmentStore,
    project_id: i64,
    out: &Path,
    profile: Limits,
    authorize: &dyn Fn(&Connection) -> Result<()>,
) -> Result<Report> {
    export_inner(pool, store, out, profile, &|_| Ok(project_id), authorize)
}

/// `resolve` and `authorize` both run as the first statements of the read
/// transaction that becomes the snapshot, before any project content, comment
/// body or audit row is read, and the ID they agree on is the only thing the
/// collection below uses.
fn export_inner(
    pool: &DbPool,
    store: &AttachmentStore,
    out: &Path,
    profile: Limits,
    resolve: &dyn Fn(&Connection) -> Result<i64>,
    authorize: &dyn Fn(&Connection) -> Result<()>,
) -> Result<Report> {
    let _limits = ActiveLimits::enter(profile);
    check_store(store)?;
    store.with_lock(|store| {
        check_store(store)?;
        let conn = pool.read()?;
        let tx = conn.unchecked_transaction()?;
        let project_id = resolve(&tx)?;
        authorize(&tx)?;
        let report = write_archive_locked(&tx, store, project_id, out)?;
        tx.commit()?;
        Ok(report)
    })
}

/// Write the archive of `project_id` as `conn` currently sees it, publishing
/// it at `out` (never overwriting). The caller holds the store lock and owns
/// the transaction, so it decides what the snapshot is: a read snapshot for
/// an export, or the writer transaction that then deletes the project for an
/// archive (see [`crate::archived_projects`]).
pub(crate) fn write_archive_locked(
    conn: &Connection,
    store: &AttachmentStore,
    project_id: i64,
    out: &Path,
) -> Result<Report> {
    let m = collect_manifest_by_id(conn, project_id)?;
    let metadata = encode_manifest(&m)?;
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut staged = tempfile::NamedTempFile::new_in(parent).map_err(io)?;
    let compressed_over = std::rc::Rc::new(std::cell::Cell::new(false));
    let expanded_over = std::rc::Rc::new(std::cell::Cell::new(false));
    let written = {
        let file = BoundedWriter::new(
            staged.as_file_mut(),
            limits().max_compressed,
            &compressed_over,
        );
        let gzip = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        let mut tar = tar::Builder::new(BoundedWriter::new(
            gzip,
            limits().max_expanded,
            &expanded_over,
        ));
        (|| {
            append(&mut tar, "manifest.json", &metadata)?;
            for blob in &m.blobs {
                let bytes = verified_blob(&store.path_for(&blob.sha256)?, blob.size, &blob.sha256)?;
                append(&mut tar, &format!("blobs/{}", blob.sha256), &bytes)?;
            }
            tar.into_inner()
                .map_err(io)?
                .inner
                .finish()
                .map_err(io)?
                .flush()
                .map_err(io)
        })()
    };
    if compressed_over.get() {
        return Err(compressed_too_large());
    }
    if expanded_over.get() {
        return Err(too_large(format!(
            "archive contents exceed {}",
            size_label(limits().max_expanded)
        )));
    }
    written?;
    staged.as_file().sync_all().map_err(io)?;
    staged.persist_noclobber(out).map_err(|e| io(e.error))?;
    sync_directory(parent)?;
    report(&m)
}

/// Run `operation` with `profile` as the active limits, for callers outside
/// this module that drive [`write_archive_locked`] themselves.
pub(crate) fn with_limits<T>(profile: Limits, operation: impl FnOnce() -> T) -> T {
    let _limits = ActiveLimits::enter(profile);
    operation()
}

#[cfg_attr(
    not(unix),
    expect(clippy::unnecessary_wraps, reason = "directory fsync is Unix-only")
)]
fn sync_directory(_path: &Path) -> Result<()> {
    #[cfg(unix)]
    File::open(_path).and_then(|f| f.sync_all()).map_err(io)?;
    Ok(())
}

/// Legacy archives lack stored number marks; import seeds them from their
/// rows. Format 1 also predates comment kinds.
fn upgrade_manifest(m: &mut Manifest) {
    if m.format_version == 1 {
        for table in m.tables.iter_mut().filter(|t| t.name == "comments") {
            for row in &mut table.rows {
                row.push("comment".into());
            }
        }
    }
    if matches!(m.format_version, 1 | 2) {
        m.number_high_water.get_or_insert_with(Default::default);
    }
    if matches!(m.format_version, 1..=3) {
        for table in m.tables.iter_mut().filter(|t| t.name == "features") {
            for row in &mut table.rows {
                row.push(Value::Null);
            }
        }
        m.format_version = VERSION;
    }
}

/// Tables added after format v1 shipped. An archive from an older Lific
/// lacks them, which means "none of these rows", not a damaged archive.
const OPTIONAL_TABLES: &[&str] = &[
    "issue_waits",
    "issue_assignees",
    "project_conventions",
    "features",
    "feature_issues",
    "feature_plans",
    "milestones",
    "milestone_issues",
    "milestone_plans",
    "milestone_features",
    "milestone_baseline",
    "milestone_checks",
    "milestone_check_results",
    "feature_attachments",
];

fn backfill_optional_tables(m: &mut Manifest) {
    for name in OPTIONAL_TABLES {
        if !m.tables.iter().any(|t| t.name == *name) {
            m.tables.push(Table {
                name: (*name).into(),
                rows: Vec::new(),
            });
        }
    }
}

/// An `issue_waits` row must satisfy the table's CHECK and uniqueness rules
/// before it reaches SQLite, so a bad archive is a 400 and not a failed
/// statement.
fn validate_wait_rows(m: &Manifest) -> Result<()> {
    let s = spec("issue_waits")?;
    let day = |value: &Value| -> Result<String> {
        let text = text(value)?;
        chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d")
            .ok()
            .filter(|_| text.len() == 10)
            .map(|_| text.to_string())
            .ok_or_else(|| invalid("invalid wait date"))
    };
    let mut seen = BTreeSet::new();
    for row in m.rows("issue_waits") {
        let issue = number(s.get(row, "issue_id"))?;
        let key = match text(s.get(row, "kind"))? {
            "user" => {
                if !s.get(row, "earliest").is_null() || !s.get(row, "latest").is_null() {
                    return Err(invalid("a user wait carries no dates"));
                }
                format!("user:{}", text(s.get(row, "username"))?.to_lowercase())
            }
            "date" => {
                if !s.get(row, "username").is_null() {
                    return Err(invalid("a date wait carries no user"));
                }
                let (earliest, latest) = (day(s.get(row, "earliest"))?, day(s.get(row, "latest"))?);
                if latest < earliest {
                    return Err(invalid("wait ends before it starts"));
                }
                format!("date:{earliest}:{latest}")
            }
            _ => return Err(invalid("invalid wait kind")),
        };
        if !s.get(row, "note").is_string() {
            return Err(invalid("invalid type for issue_waits.note"));
        }
        if !seen.insert((issue, key)) {
            return Err(invalid("duplicate wait"));
        }
    }
    Ok(())
}

/// Insert one imported wait, binding a user wait to the destination account
/// with the same username. With no such active account there is nobody to
/// clear it, so the wait is left out and reported rather than invented.
fn insert_wait(conn: &Connection, row: &Row, external: &mut RewriteState) -> Result<()> {
    let s = spec("issue_waits")?;
    let user_id: Option<i64> = match s.get(row, "username").as_str() {
        None => None,
        Some(username) => {
            let found: Option<i64> = conn
                .query_row(
                    "SELECT id FROM users WHERE username = ?1 COLLATE NOCASE AND is_active = 1",
                    [username],
                    |r| r.get(0),
                )
                .optional()?;
            if found.is_none() {
                external.record(&[
                    "issue_waits: no active user named ",
                    username,
                    " on this instance; wait not imported",
                ])?;
                return Ok(());
            }
            found
        }
    };
    let value = |name: &str| sql_value(s.get(row, name));
    conn.execute(
        "INSERT INTO issue_waits (id, issue_id, kind, user_id, earliest, latest, note, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        rusqlite::params![
            value("id")?,
            value("issue_id")?,
            value("kind")?,
            user_id,
            value("earliest")?,
            value("latest")?,
            value("note")?,
            value("created_at")?,
        ],
    )?;
    Ok(())
}

/// An issue's assignment rows must form one of the three states: a single
/// "any human" row (NULL username), or distinct usernames.
fn validate_assignee_rows(m: &Manifest) -> Result<()> {
    let s = spec("issue_assignees")?;
    let mut human = BTreeSet::new();
    let mut named = BTreeSet::new();
    for row in m.rows("issue_assignees") {
        let issue = number(s.get(row, "issue_id"))?;
        match s.get(row, "username") {
            Value::Null => {
                if !human.insert(issue) {
                    return Err(invalid("duplicate human assignment"));
                }
            }
            value => {
                if !named.insert((issue, text(value)?.to_lowercase())) {
                    return Err(invalid("duplicate assignee"));
                }
            }
        }
    }
    if named.iter().any(|(issue, _)| human.contains(issue)) {
        return Err(invalid(
            "an issue is assigned to a human and to named people",
        ));
    }
    Ok(())
}

/// Insert one imported assignment, binding a named person to the active
/// human account with that username. Without one, the issue still needs a
/// person, so it is marked for any human and the name is reported;
/// [`settle_imported_assignments`] drops that mark again if another named
/// person on the same issue did bind.
fn insert_assignee(conn: &Connection, row: &Row, external: &mut RewriteState) -> Result<()> {
    let s = spec("issue_assignees")?;
    let user_id: Option<i64> = match s.get(row, "username").as_str() {
        None => None,
        Some(username) => {
            let found: Option<i64> = conn
                .query_row(
                    "SELECT id FROM users
                      WHERE username = ?1 COLLATE NOCASE AND is_active = 1 AND is_bot = 0",
                    [username],
                    |r| r.get(0),
                )
                .optional()?;
            if found.is_none() {
                external.record(&[
                    "issue_assignees: no active person named ",
                    username,
                    " on this instance; marked for any human instead",
                ])?;
            }
            found
        }
    };
    let value = |name: &str| sql_value(s.get(row, name));
    conn.execute(
        "INSERT OR IGNORE INTO issue_assignees (id, issue_id, user_id, created_at)
         VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![
            value("id")?,
            value("issue_id")?,
            user_id,
            value("created_at")?
        ],
    )?;
    Ok(())
}

/// Keep the human mark and named people exclusive after an import fell
/// back to the mark for an unknown name.
fn settle_imported_assignments(conn: &Connection, project: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM issue_assignees
          WHERE user_id IS NULL
            AND issue_id IN (SELECT id FROM issues WHERE project_id = ?1)
            AND issue_id IN (SELECT issue_id FROM issue_assignees WHERE user_id IS NOT NULL)",
        [project],
    )?;
    Ok(())
}

fn validate_manifest(m: &Manifest) -> Result<()> {
    if m.external_references.len() > limits().max_rows {
        return Err(too_large("too many external references"));
    }
    if m.format_version != VERSION {
        return Err(invalid("unsupported format version"));
    }
    let marks = m
        .number_high_water
        .as_ref()
        .ok_or_else(|| invalid("missing number high-water marks"))?;
    if marks.marks().iter().any(|(_, value)| *value < 0) {
        return Err(invalid("negative number high-water mark"));
    }
    for (entity, value) in marks.marks() {
        if value > MAX_NUMBER_HIGH_WATER {
            return Err(invalid(format!(
                "{entity} number high-water mark exceeds {MAX_NUMBER_HIGH_WATER}"
            )));
        }
    }
    if m.tables.len() != SPECS.len() {
        return Err(invalid("missing or extra tables"));
    }
    let mut seen = BTreeSet::new();
    let mut total_rows = 0usize;
    for t in &m.tables {
        let s = spec(&t.name)?;
        if !seen.insert(s.name) {
            return Err(invalid("duplicate table"));
        }
        total_rows += t.rows.len();
        if total_rows > limits().max_rows {
            return Err(too_large("too many rows"));
        }
        for row in &t.rows {
            if row.len() != s.cols().len() {
                return Err(invalid("invalid column count"));
            }
            for (column, value) in s.cols().into_iter().zip(row) {
                sql_value(value)?;
                if value.is_null() {
                    continue;
                }
                let integer = column == "id"
                    || column.ends_with("_id")
                    || (s.name == "projects" && column == "sort_order")
                    || matches!(
                        column,
                        "sequence"
                            | "position"
                            | "done"
                            | "pinned"
                            | "enabled"
                            | "required"
                            | "number"
                            | "check_mark"
                            | "width"
                            | "height"
                            | "size_bytes"
                    );
                let valid_type = if integer {
                    value.as_i64().is_some()
                } else if column == "sort_order" {
                    value.as_f64().is_some()
                } else {
                    value.is_string()
                };
                if !valid_type {
                    return Err(invalid(format!("invalid type for {}.{column}", s.name)));
                }
                if matches!(column, "done" | "pinned" | "enabled" | "required")
                    && !matches!(value.as_i64(), Some(0 | 1))
                {
                    return Err(invalid(format!("invalid boolean for {}.{column}", s.name)));
                }
                if s.name == "attachments"
                    && column == "mime"
                    && !crate::storage::ALLOWED_MIMES.contains(&text(value)?)
                {
                    return Err(invalid("unsupported attachment MIME type"));
                }
                if s.name == "attachments" && column == "filename" {
                    let filename = text(value)?;
                    if filename.len() > 1024 || filename.chars().any(char::is_control) {
                        return Err(invalid(
                            "attachment filename is too long or contains controls",
                        ));
                    }
                }
            }
        }
    }
    if m.rows("projects").len() != 1 {
        return Err(invalid("archive must contain exactly one project"));
    }
    let maps = source_maps(m)?;
    let project_id = number(&m.rows("projects")[0][0])?;
    let identifier = text(spec("projects")?.get(&m.rows("projects")[0], "identifier"))?;
    db::queries::validate_identifier(identifier)?;
    for t in &m.tables {
        let s = spec(&t.name)?;
        let mut sequences = BTreeSet::new();
        for row in &t.rows {
            if s.cols().contains(&"sequence") {
                let sequence = number(s.get(row, "sequence"))?;
                if sequence <= 0 || !sequences.insert(sequence) {
                    return Err(invalid("duplicate or invalid readable sequence"));
                }
            }
            if s.cols().contains(&"project_id") && number(s.get(row, "project_id"))? != project_id {
                return Err(invalid("cross-project row"));
            }
            if s.name == "audit_log" {
                table_for_entity(text(s.get(row, "entity_type"))?)?;
                continue;
            }
            for (column, target, _) in foreign_keys(s) {
                let v = s.get(row, column);
                if !v.is_null() && !maps[target].contains_key(&number(v)?) {
                    return Err(invalid("unresolved foreign key"));
                }
            }
            if s.name == "attachment_links" {
                let entity = text(s.get(row, "entity_type"))?;
                if !matches!(entity, "issue" | "page" | "comment") {
                    return Err(invalid("invalid attachment parent"));
                }
                if !maps[table_for_entity(entity)?].contains_key(&number(s.get(row, "entity_id"))?)
                {
                    return Err(invalid("unresolved attachment parent"));
                }
            }
            if s.name == "comments" {
                let issue = s.get(row, "issue_id");
                let page = s.get(row, "page_id");
                if issue.is_null() == page.is_null() {
                    return Err(invalid("comment must have exactly one parent"));
                }
                if !matches!(
                    s.get(row, "kind").as_str(),
                    Some("comment" | "verification" | "decision")
                ) {
                    return Err(invalid("invalid comment kind"));
                }
            }
        }
    }
    // Parent chains must be acyclic and remain within their own plan.
    for (table, parent) in [("folders", "parent_id"), ("plan_steps", "parent_step_id")] {
        let s = spec(table)?;
        let rows: BTreeMap<i64, &Row> = m
            .rows(table)
            .iter()
            .map(|r| Ok((number(&r[0])?, r)))
            .collect::<Result<_>>()?;
        let mut completed = BTreeMap::<i64, usize>::new();
        for id in rows.keys() {
            let mut chain = BTreeSet::new();
            let mut order = Vec::new();
            let mut current = *id;
            let mut depth = 0;
            while !completed.contains_key(&current) {
                if !chain.insert(current) {
                    return Err(invalid("cyclic parent chain"));
                }
                order.push(current);
                if order.len() > 128 {
                    return Err(invalid("parent nesting exceeds 128 levels"));
                }
                let r = rows[&current];
                let p = s.get(r, parent);
                if p.is_null() {
                    break;
                }
                let p = number(p)?;
                if table == "plan_steps" && s.get(r, "plan_id") != s.get(rows[&p], "plan_id") {
                    return Err(invalid("step parent belongs to another plan"));
                }
                current = p;
            }
            if let Some(existing) = completed.get(&current) {
                depth = *existing;
            }
            for id in order.into_iter().rev() {
                depth += 1;
                if depth > 128 {
                    return Err(invalid("parent nesting exceeds 128 levels"));
                }
                completed.insert(id, depth);
            }
        }
    }
    if m.blobs.len() > limits().max_blobs {
        return Err(too_large("too many blobs"));
    }
    let mut hashes = BTreeMap::new();
    let mut total = 0u64;
    for b in &m.blobs {
        if !valid_sha256(&b.sha256) || hashes.insert(b.sha256.as_str(), b.size).is_some() {
            return Err(invalid("invalid or duplicate blob descriptor"));
        }
        if b.size > limits().max_blob {
            return Err(blob_too_large());
        }
        total += b.size;
        if total > limits().max_blob_total {
            return Err(too_large(format!(
                "blobs exceed {}",
                size_label(limits().max_blob_total)
            )));
        }
    }
    let s = spec("attachments")?;
    let mut used = BTreeSet::new();
    for r in m.rows("attachments") {
        let hash = text(s.get(r, "sha256"))?;
        if hashes.get(hash).copied() != s.get(r, "size_bytes").as_u64() {
            return Err(invalid("missing blob descriptor or size mismatch"));
        }
        used.insert(hash);
    }
    if used.len() != hashes.len() {
        return Err(invalid("unreferenced blob"));
    }
    validate_wait_rows(m)?;
    validate_assignee_rows(m)?;
    delivery::validate_rows(m, &maps)?;
    let mut linked: BTreeSet<i64> = m
        .rows("attachment_links")
        .iter()
        .map(|r| number(&r[0]))
        .collect::<Result<_>>()?;
    linked.extend(delivery::evidence_attachments(m)?);
    linked.extend(delivery::feature_attachments(m)?);
    if linked.len() != maps["attachments"].len() {
        return Err(invalid("unlinked attachment metadata"));
    }
    Ok(())
}

struct Staged {
    manifest: Manifest,
    dir: tempfile::TempDir,
}
fn stage(path: &Path) -> Result<Staged> {
    arm_budget_marker();
    let file = regular(path)?;
    if file.metadata().map_err(io)?.len() > limits().max_compressed {
        return Err(compressed_too_large());
    }
    let gzip =
        flate2::bufread::GzDecoder::new(BufReader::new(file.take(limits().max_compressed + 1)));
    let mut tar = tar::Archive::new(BoundedReader::new(gzip, limits().max_expanded));
    let dir = tempfile::tempdir().map_err(io)?;
    let mut manifest = None;
    let mut seen = BTreeSet::new();
    for entry in tar.entries().map_err(malformed)?.raw(true) {
        let mut entry = entry.map_err(malformed)?;
        if !entry.header().entry_type().is_file() {
            return Err(invalid("only regular file entries are accepted"));
        }
        let name = std::str::from_utf8(&entry.path_bytes())
            .map_err(|_| invalid("invalid entry name"))?
            .to_string();
        if !seen.insert(name.clone()) {
            return Err(invalid("duplicate archive entry"));
        }
        if seen.len() > limits().max_blobs + 1 {
            return Err(too_large("too many archive entries"));
        }
        if name == "manifest.json" {
            if manifest.is_some() || seen.len() != 1 {
                return Err(invalid("manifest must be the first entry"));
            }
            if entry.size() > limits().max_metadata {
                return Err(metadata_too_large());
            }
            let mut bytes = Vec::new();
            entry
                .by_ref()
                .take(limits().max_metadata + 1)
                .read_to_end(&mut bytes)
                .map_err(malformed)?;
            if bytes.len() as u64 > limits().max_metadata {
                return Err(metadata_too_large());
            }
            arm_budget_marker();
            let mut m: Manifest = serde_json::from_slice(&bytes).map_err(|e| {
                if budget_marker_tripped() {
                    too_large("manifest exceeds a resource limit")
                } else {
                    invalid(format!("invalid manifest: {e}"))
                }
            })?;
            upgrade_manifest(&mut m);
            backfill_optional_tables(&mut m);
            validate_manifest(&m)?;
            manifest = Some(m);
        } else {
            let hash = name
                .strip_prefix("blobs/")
                .filter(|h| valid_sha256(h))
                .ok_or_else(|| invalid("unsafe or unknown archive path"))?;
            let m = manifest
                .as_ref()
                .ok_or_else(|| invalid("manifest must be first"))?;
            let b = m
                .blobs
                .iter()
                .find(|b| b.sha256 == hash)
                .ok_or_else(|| invalid("unexpected blob"))?;
            if entry.size() != b.size {
                return Err(invalid("blob size mismatch"));
            }
            let mut dest = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(dir.path().join(hash))
                .map_err(io)?;
            let mut hasher = Sha256::new();
            let mut count = 0u64;
            let mut buf = [0u8; 64 * 1024];
            loop {
                let n = entry.read(&mut buf).map_err(malformed)?;
                if n == 0 {
                    break;
                }
                count += n as u64;
                if count > b.size {
                    return Err(invalid("blob exceeds declared size"));
                }
                hasher.update(&buf[..n]);
                dest.write_all(&buf[..n]).map_err(io)?;
            }
            if count != b.size || format!("{:x}", hasher.finalize()) != hash {
                return Err(invalid("blob checksum mismatch"));
            }
            dest.sync_all().map_err(io)?;
        }
    }
    // Consume the gzip trailer and reject hidden tar entries after its end marker.
    let mut rest = tar.into_inner();
    let mut tail = Vec::new();
    rest.by_ref()
        .take(1025)
        .read_to_end(&mut tail)
        .map_err(malformed)?;
    if tail.len() > 1024 || tail.iter().any(|b| *b != 0) {
        return Err(invalid("unexpected trailing archive data"));
    }
    let mut compressed = rest.into_inner().into_inner();
    let mut byte = [0];
    if compressed.read(&mut byte).map_err(malformed)? != 0 {
        return Err(invalid("trailing compressed data or multiple gzip members"));
    }
    let m = manifest.ok_or_else(|| invalid("missing manifest"))?;
    if seen.len() != m.blobs.len() + 1 {
        return Err(invalid("missing blob"));
    }
    Ok(Staged { manifest: m, dir })
}

fn allocate_maps(conn: &Connection, m: &Manifest) -> Result<IdMaps> {
    let mut maps = source_maps(m)?;
    for (table, ids) in &mut maps {
        let mut next: i64 = conn.query_row(&format!("SELECT max(COALESCE((SELECT max(id) FROM {table}),0), COALESCE((SELECT seq FROM sqlite_sequence WHERE name = ?1),0))"), [table], |r| r.get(0))?;
        for value in ids.values_mut() {
            next = next
                .checked_add(1)
                .ok_or_else(|| invalid("ID space exhausted"))?;
            *value = next;
        }
    }
    Ok(maps)
}

/// Bound report growth and output appends across the entire export/import.
struct RewriteState {
    references: BTreeSet<String>,
    reference_bytes: usize,
    output_bytes: usize,
    max_references: usize,
    max_reference_bytes: usize,
    max_output_bytes: usize,
}

impl RewriteState {
    fn new(references: &[String]) -> Result<Self> {
        let mut state = Self {
            references: BTreeSet::new(),
            reference_bytes: 0,
            output_bytes: 0,
            max_references: limits().max_rows,
            max_reference_bytes: limits().max_metadata as usize,
            max_output_bytes: limits().max_metadata as usize,
        };
        for reference in references {
            state.record(&[reference])?;
        }
        Ok(state)
    }

    fn record(&mut self, parts: &[&str]) -> Result<()> {
        let size = parts
            .iter()
            .try_fold(0usize, |n, part| n.checked_add(part.len()))
            .ok_or_else(|| too_large("external reference size overflow"))?;
        if size > self.max_reference_bytes {
            return Err(too_large("external reference byte limit exceeded"));
        }
        // This temporary is bounded even for a single malformed, enormous ID.
        // Duplicates remain legal after the count/total-byte budget is full.
        let message = parts.concat();
        if self.references.contains(&message) {
            return Ok(());
        }
        if self.references.len() >= self.max_references {
            return Err(too_large("too many external references"));
        }
        if size
            > self
                .max_reference_bytes
                .saturating_sub(self.reference_bytes)
        {
            return Err(too_large("external reference byte limit exceeded"));
        }
        self.reference_bytes += size;
        self.references.insert(message);
        Ok(())
    }

    fn append(&mut self, output: &mut String, part: &str) -> Result<()> {
        if part.len() > self.max_output_bytes.saturating_sub(self.output_bytes) {
            return Err(too_large("rewritten content byte limit exceeded"));
        }
        self.output_bytes += part.len();
        output.push_str(part);
        Ok(())
    }
}

fn remap_markdown(body: &str, maps: &IdMaps, external: &mut RewriteState) -> Result<String> {
    let needle = "/api/attachments/";
    let mut output = String::new();
    let mut rest = body;
    let mut scanned = 0;
    let mut absolute_token = false;
    let mut previous_slash = false;
    while let Some(index) = rest.find(needle) {
        let prefix = &rest[..index];
        let position = body.len() - rest.len() + index;
        // Scan each original character once, keeping URL context across multiple
        // references in the same URL. `//` covers any scheme casing and network
        // paths. Neither '=' (unquoted HTML attributes/query strings) nor '(' in
        // a URL path ends its context. Ambiguous tokens are preserved, not moved.
        for c in body[scanned..position].chars() {
            if c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>') {
                absolute_token = false;
                previous_slash = false;
            } else {
                absolute_token |= previous_slash && c == '/';
                previous_slash = c == '/';
            }
        }
        scanned = position;
        let absolute = absolute_token || previous_slash;
        external.append(&mut output, prefix)?;
        rest = &rest[index + needle.len()..];
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            external.append(&mut output, needle)?;
            continue;
        }
        let old = &rest[..digits];
        if absolute {
            external.record(&[
                "absolute attachment URL references source ID ",
                old,
                "; URL retained for manual review",
            ])?;
            external.append(&mut output, needle)?;
            external.append(&mut output, old)?;
        } else if let Some(new) = old
            .parse::<i64>()
            .ok()
            .and_then(|id| maps["attachments"].get(&id))
        {
            external.append(&mut output, needle)?;
            external.append(&mut output, &new.to_string())?;
        } else {
            // Never let a dangling source ID bind to an unrelated destination blob.
            external.record(&[
                "source attachment ID ",
                old,
                " is outside the archive; link disabled",
            ])?;
            external.append(&mut output, "/unresolved-source-attachment/")?;
            external.append(&mut output, old)?;
        }
        rest = &rest[digits..];
    }
    external.append(&mut output, rest)?;
    Ok(output)
}

fn imported_row(
    s: &Spec,
    original: &Row,
    maps: &IdMaps,
    external: &mut RewriteState,
) -> Result<Row> {
    let mut row = original.clone();
    if s.cols().contains(&"imported_author") {
        let author = s
            .get(original, "imported_author")
            .as_str()
            .unwrap_or("Unknown author");
        let author = if author.ends_with(" (imported)") {
            author.to_string()
        } else {
            format!("{author} (imported)")
        };
        s.set(&mut row, "imported_author", author.into());
    }
    for (column, target, _) in foreign_keys(s) {
        let v = s.get(original, column);
        if v.is_null() {
            continue;
        }
        let mapped = maps[target].get(&number(v)?);
        if s.name == "audit_log" && mapped.is_none() {
            s.set(&mut row, column, Value::Null);
        } else {
            s.set(
                &mut row,
                column,
                (*mapped.ok_or_else(|| invalid("unresolved ID"))?).into(),
            );
        }
    }
    if s.cols().contains(&"id") {
        s.set(
            &mut row,
            "id",
            maps[s.name][&number(s.get(original, "id"))?].into(),
        );
    }
    if s.name == "attachment_links" || s.name == "audit_log" {
        let table = table_for_entity(text(s.get(original, "entity_type"))?)?;
        let source = number(s.get(original, "entity_id"))?;
        // A purged historical entity has no destination ID. Zero is explicitly
        // non-live; the source record is retained in imported_source.
        s.set(
            &mut row,
            "entity_id",
            maps[table].get(&source).copied().unwrap_or(0).into(),
        );
    }
    if matches!(s.name, "audit_log" | "status_transitions") {
        if s.get(original, "imported_source").is_null() {
            let snapshot: BTreeMap<_, _> = s.cols().into_iter().zip(original.iter()).collect();
            s.set(
                &mut row,
                "imported_source",
                serde_json::to_string(&snapshot)
                    .map_err(|e| invalid(e.to_string()))?
                    .into(),
            );
        }
        s.set(&mut row, "transport", "imported".into());
    }
    delivery::retain_references(s, original, &mut row, maps)?;
    for c in markdown_columns(s) {
        if let Some(body) = s.get(&row, c).as_str() {
            let rewritten = remap_markdown(body, maps, external)?;
            s.set(&mut row, c, rewritten.into());
        }
    }
    Ok(row)
}

/// Columns whose text can embed `/api/attachments/N` links.
fn markdown_columns(s: &Spec) -> Vec<&'static str> {
    s.cols()
        .into_iter()
        .filter(|c| {
            matches!(
                *c,
                "description" | "content" | "old_value" | "new_value" | "goal"
            ) || (*c == "note" && s.name == "milestone_check_results")
        })
        .collect()
}

fn insert_row(conn: &Connection, s: &Spec, row: &Row) -> Result<()> {
    let placeholders = vec!["?"; row.len()].join(",");
    let values = row.iter().map(sql_value).collect::<Result<Vec<_>>>()?;
    conn.execute(
        &format!(
            "INSERT INTO {} ({}) VALUES ({placeholders})",
            s.name, s.columns
        ),
        rusqlite::params_from_iter(values),
    )?;
    Ok(())
}

fn rebuild_derived(conn: &Connection, project: i64, maps: &IdMaps) -> Result<()> {
    for table in ["issues", "pages", "comments", "status_transitions"] {
        for id in maps[table].values() {
            conn.execute("UPDATE sync_seq SET value = value + 1 WHERE id = 1", [])?;
            conn.execute(&format!("UPDATE {table} SET seq = (SELECT value FROM sync_seq WHERE id = 1) WHERE id = ?1"), [id])?;
        }
    }
    conn.execute("INSERT INTO search_index(title,body,entity_type,entity_id,project_id) SELECT title,description,'issue',id,project_id FROM issues WHERE project_id = ?1 AND deleted_at IS NULL", [project])?;
    conn.execute("INSERT INTO search_index(title,body,entity_type,entity_id,project_id) SELECT title,content,'page',id,project_id FROM pages WHERE project_id = ?1 AND deleted_at IS NULL", [project])?;
    conn.execute("INSERT INTO search_index(title,body,entity_type,entity_id,project_id) SELECT '',c.content,'comment',c.id,?1 FROM comments c LEFT JOIN issues i ON i.id = c.issue_id LEFT JOIN pages p ON p.id = c.page_id WHERE (i.project_id = ?1 OR p.project_id = ?1) AND c.deleted_at IS NULL AND (c.issue_id IS NULL OR i.deleted_at IS NULL) AND (c.page_id IS NULL OR p.deleted_at IS NULL)", [project])?;
    for id in maps["attachments"].values() {
        conn.execute("INSERT INTO attachments_fts(filename,extracted_text,attachment_id) SELECT filename,'',id FROM attachments WHERE id = ?1", [id])?;
    }
    Ok(())
}

/// Who the destination project is handed to, and how that grant is audited.
///
/// The importer is resolved inside the writer transaction, so the answer is
/// the database's answer at the moment of the write, not one read earlier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grant {
    /// The destination human admin who becomes the project's lead.
    pub user_id: i64,
    /// The transport recorded on the audit row for the lead grant.
    pub transport: crate::actor::Transport,
    /// The actor the audit row attributes the grant to. `None` for the local
    /// CLI, which has no authenticated user; `Some` for a browser session.
    pub actor_user_id: Option<i64>,
}

/// Resolve `--user` the way the CLI always has: an active human admin named
/// on the destination, with no authenticated actor behind the grant.
pub fn cli_grant(conn: &Connection, user: &str) -> Result<Grant> {
    let user_id: i64 = conn
        .query_row(
            "SELECT id FROM users WHERE username = ?1 COLLATE NOCASE
             AND is_admin = 1 AND is_active = 1 AND is_bot = 0",
            [user],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(|| invalid("--user must name an active destination human admin"))?;
    Ok(Grant {
        user_id,
        transport: crate::actor::Transport::Cli,
        actor_user_id: None,
    })
}

/// Everything an import produced, for callers that need more than the CLI's
/// report. The report itself keeps its published shape.
#[derive(Debug)]
pub struct ImportOutcome {
    /// The CLI's JSON report, unchanged.
    pub report: Report,
    /// The destination project ID, read out of the committed transaction
    /// rather than looked up by identifier afterwards, where another writer
    /// could already have replaced it.
    pub project_id: i64,
    /// Imported row counts per archive table.
    pub rows_by_table: BTreeMap<&'static str, usize>,
    /// How many distinct external references were generated in total, which
    /// can exceed the number a caller chooses to display.
    pub external_reference_count: usize,
}

pub fn import(
    pool: &DbPool,
    store: &AttachmentStore,
    archive: &Path,
    user: &str,
) -> Result<Report> {
    import_with(pool, store, archive, Limits::CLI, &|tx| cli_grant(tx, user))
        .map(|outcome| outcome.report)
}

/// Import `archive` under `limits`, handing the new project to whoever
/// `authorize` names.
///
/// `authorize` runs as the first statement of the immediate writer
/// transaction. SQLite serializes writers, so a permission revoked
/// concurrently is either already visible here (and the import fails) or
/// lands after the commit (and revokes what was just granted). There is no
/// interleaving that writes on the strength of a permission that is gone.
pub fn import_with(
    pool: &DbPool,
    store: &AttachmentStore,
    archive: &Path,
    profile: Limits,
    authorize: &dyn Fn(&Connection) -> Result<Grant>,
) -> Result<ImportOutcome> {
    import_with_hooks(pool, store, archive, profile, authorize, &ImportHooks::NONE)
}

/// The destination IDs an import allocated, keyed by archive table and the
/// source row ID the archive carried.
pub(crate) struct ImportedIds<'a> {
    pub project: i64,
    maps: &'a IdMaps,
}

impl ImportedIds<'_> {
    pub fn get(&self, table: &str, source: i64) -> Option<i64> {
        self.maps.get(table)?.get(&source).copied()
    }
}

type RestoreHook<'a> = &'a dyn Fn(&Connection, &ImportedIds<'_>) -> Result<()>;

/// Extra work inside the import's own transaction, for a caller that knows
/// more about the project than the portable format carries (an archived
/// project coming back to the instance it left). Both hooks commit or roll
/// back with the import.
pub(crate) struct ImportHooks<'a> {
    /// Runs with every trigger suspended, after all rows and derived indexes
    /// exist, so corrections here neither audit nor bump anything.
    pub restore: RestoreHook<'a>,
    /// Runs after the lead grant with the grant's actor recorded, so writes
    /// here are audited as that actor. Last step before the foreign key check
    /// and the commit.
    pub finish: RestoreHook<'a>,
}

impl ImportHooks<'_> {
    const NONE: ImportHooks<'static> = ImportHooks {
        restore: &|_, _| Ok(()),
        finish: &|_, _| Ok(()),
    };
}

pub(crate) fn import_with_hooks(
    pool: &DbPool,
    store: &AttachmentStore,
    archive: &Path,
    profile: Limits,
    authorize: &dyn Fn(&Connection) -> Result<Grant>,
    hooks: &ImportHooks<'_>,
) -> Result<ImportOutcome> {
    let _limits = ActiveLimits::enter(profile);
    let staged = stage(archive)?;
    check_store(store)?;
    store.with_lock(|store| {
        check_store(store)?;
        let mut conn = pool.write()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let grant = authorize(&tx)?;
        let admin = grant.user_id;
        let m = &staged.manifest;
        let mut result = report(m)?;
        let rows_by_table: BTreeMap<&'static str, usize> = SPECS
            .iter()
            .map(|s| Ok((s.name, m.rows(s.name).len())))
            .collect::<Result<_>>()?;
        let collision: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM projects WHERE identifier = ?1 COLLATE NOCASE)", [&result.project], |r| r.get(0))?;
        if collision { return Err(invalid("project identifier already exists; import never merges or overwrites")); }
        let maps = allocate_maps(&tx, m)?;
        let project = maps["projects"][&number(&m.rows("projects")[0][0])?];
        let triggers = db::migrate::suspend_triggers(&tx)?;
        tx.execute_batch("PRAGMA defer_foreign_keys = ON")?;
        let mut external = RewriteState::new(&m.external_references)?;
        for s in SPECS {
            for original in m.rows(s.name) {
                let row = imported_row(s, original, &maps, &mut external)?;
                if s.name == "issue_waits" {
                    insert_wait(&tx, &row, &mut external)?;
                } else if s.name == "issue_assignees" {
                    insert_assignee(&tx, &row, &mut external)?;
                } else {
                    insert_row(&tx, s, &row)?;
                }
            }
        }
        settle_imported_assignments(&tx, project)?;
        delivery::settle_check_marks(&tx, project)?;
        // Preserve the source timestamp while assigning the destination lead.
        tx.execute("UPDATE projects SET lead_user_id = ?1 WHERE id = ?2", params![admin, project])?;
        result.external_references = external.references.into_iter().collect();
        tx.execute("INSERT INTO project_archive_provenance(project_id,format_version,source_project_id,exported_at,external_references) VALUES (?1,?2,?3,?4,?5)", params![project, VERSION, number(&m.rows("projects")[0][0])?, m.exported_at, serde_json::to_string(&result.external_references).map_err(|e| invalid(e.to_string()))?])?;
        rebuild_derived(&tx, project, &maps)?;
        let attachments = spec("attachments")?;
        for row in m.rows("attachments") {
            let mime = text(attachments.get(row,"mime"))?;
            let size = number(attachments.get(row,"size_bytes"))?;
            if db::queries::attachments::is_extractable(mime,size) {
                let hash = text(attachments.get(row,"sha256"))?;
                let bytes = verified_blob(&staged.dir.path().join(hash), u64::try_from(size).map_err(|_|invalid("negative attachment size"))?, hash)?;
                if let Ok(body) = std::str::from_utf8(&bytes) {
                    let id = maps["attachments"][&number(&row[0])?];
                    db::queries::attachments::set_extracted_text(&tx,id,body)?;
                }
            }
        }
        let ids = ImportedIds { project, maps: &maps };
        (hooks.restore)(&tx, &ids)?;
        m.number_high_water.as_ref().expect("validated number marks").apply(&tx, project)?;
        for sql in triggers { tx.execute_batch(&sql)?; }
        // Audit this new local grant, not an imported permission or owner action.
        let prior_actor: (Option<i64>, String) = tx.query_row(
            "SELECT user_id,transport FROM _actor_state WHERE id=1", [],
            |row| Ok((row.get(0)?,row.get(1)?)),
        )?;
        tx.execute("UPDATE _actor_state SET user_id=?1,transport=?2 WHERE id=1", params![grant.actor_user_id, grant.transport.as_str()])?;
        tx.execute("INSERT INTO project_members(project_id,user_id,role) VALUES (?1,?2,'lead')", params![project,admin])?;
        (hooks.finish)(&tx, &ids)?;
        tx.execute("UPDATE _actor_state SET user_id=?1,transport=?2 WHERE id=1", params![prior_actor.0,prior_actor.1])?;
        let violations: i64 = tx.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| r.get(0))?;
        if violations != 0 { return Err(invalid("import would create invalid foreign keys")); }
        // Lock store before DB. Verify existing files without overwriting them;
        // make new files durable before committing their database rows.
        let mut added = Vec::new();
        let outcome = (|| {
            for blob in &m.blobs {
                let path = store.path_for(&blob.sha256)?;
                match std::fs::symlink_metadata(&path) {
                    Ok(_) => { verified_blob(&path, blob.size, &blob.sha256)?; }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        let bytes = verified_blob(&staged.dir.path().join(&blob.sha256), blob.size, &blob.sha256)?;
                        added.push(blob.sha256.clone());
                        store.write_unlocked(&bytes)?;
                    }
                    Err(e) => return Err(io(e)),
                }
            }
            tx.commit()?;
            Ok(())
        })();
        if let Err(e) = outcome {
            // Never remove a pre-existing/shared blob, including a blob whose
            // metadata existed before import but whose file was missing.
            for hash in added {
                let referenced: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM attachments WHERE sha256 = ?1)", [&hash], |r| r.get(0)).unwrap_or(true);
                if !referenced { let _ = store.delete_unlocked(&hash); }
            }
            return Err(e);
        }
        let external_reference_count = result.external_references.len();
        Ok(ImportOutcome {
            report: result,
            project_id: project,
            rows_by_table,
            external_reference_count,
        })
    })
}

mod delivery;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod delivery_tests;

#[cfg(test)]
mod feature_attachment_tests;

#[cfg(test)]
mod comment_kind_tests;

#[cfg(test)]
mod waits_tests;

#[cfg(test)]
mod assignees_tests;

#[cfg(test)]
mod number_sequence_tests;

#[cfg(test)]
mod claims_tests;
