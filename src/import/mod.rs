//! Issue import (LIF-264 / LIF-265).
//!
//! Pulls issues from external trackers (GitHub, Linear, Jira, Beads) into a
//! Lific project. The sources share one spine so behavior is uniform:
//!
//! - **Idempotency.** Every imported issue records a stable `source` marker
//!   (`github:owner/name#12`, `linear:ENG-3`, `jira:site:KEY-7`). A partial
//!   unique index (`migrations/033_import_source.sql`) makes re-running a
//!   no-op: an issue whose source already exists is skipped, so an interrupted
//!   import resumes cleanly and a completed one never duplicates.
//! - **Provenance.** Comments are attributed to a dedicated *import bot*
//!   identity (created exactly like `lific connect` bots, owned by a human) so
//!   the audit log shows the import as its own actor. The original author +
//!   timestamp are preserved in a body prefix.
//! - **Labels.** Missing labels are created, preserving the source's color
//!   where the API provides one.
//! - **Dry run.** Counting is separated from writing: a dry run reports how
//!   many issues / comments / labels *would* be created and touches nothing.
//!
//! ## Fetch abstraction
//!
//! Network I/O is behind traits ([`github::GithubFetcher`],
//! [`linear::LinearFetcher`], [`jira::JiraFetcher`]) so the mapping logic —
//! the interesting, bug-prone part — is pure and unit-tested against fixture
//! JSON with no live network. The live implementations wrap the blocking
//! `reqwest` client already in the dependency tree (used by `lific login` /
//! `doctor`); no new HTTP stack is added.
//!
//! ## Links between issues
//!
//! A source that knows how its issues relate fills
//! [`FetchedIssues::relations`] and goes through [`run_linked_import`], which
//! writes issues and links in one transaction. An interrupted run therefore
//! leaves nothing behind, rather than issues whose blockers are missing.
//!
//! ## Module layout
//!
//! - this module — shared core: import bot, label ensure-with-color, the
//!   source-marker dedupe insert, [`ImportSummary`], and the generic
//!   [`apply_issue`] that turns a normalized [`NormalizedIssue`] into DB rows.
//! - [`github`] / [`linear`] / [`jira`] — per-source fetch + map to
//!   [`NormalizedIssue`].
//! - [`beads`]: parses a `bd export` file; no network.

pub mod beads;
pub mod github;
pub mod jira;
pub mod linear;

use std::collections::{BTreeMap, HashMap};

use crate::db::DbPool;
use crate::db::models::{CreateIssue, CreateLabel, Priority, Status};
use crate::db::queries;
use crate::error::LificError;

/// A source-agnostic issue ready to be written into Lific. Every importer maps
/// its native representation to this shape; the shared core does the rest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedIssue {
    /// Stable idempotency marker, e.g. `github:owner/name#12`.
    pub source: String,
    pub title: String,
    /// Markdown body (already converted for Jira's ADF).
    pub description: String,
    /// Mapped Lific status.
    pub status: Status,
    /// Mapped Lific priority.
    pub priority: Priority,
    /// Labels to attach, with the color the source reported (hex like
    /// `#EF4444`) or `None` to use the Lific default.
    pub labels: Vec<NormalizedLabel>,
    /// Comments to import, in chronological order.
    pub comments: Vec<NormalizedComment>,
    /// Due date as `YYYY-MM-DD`, from sources that carry one across.
    pub target_date: Option<String>,
}

/// A link between two imported issues, named by their `source` markers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedRelation {
    pub source: String,
    pub target: String,
    pub kind: RelationKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelationKind {
    /// `source` blocks `target`. `finished` says the source tracker had
    /// already closed the blocker, so the link must not hold the target even
    /// when Lific's copy of the blocker is still open.
    Blocks {
        finished: bool,
    },
    RelatesTo,
    /// `source` duplicates `target`.
    Duplicate,
}

impl RelationKind {
    fn as_str(self) -> &'static str {
        match self {
            RelationKind::Blocks { .. } => "blocks",
            RelationKind::RelatesTo => "relates_to",
            RelationKind::Duplicate => "duplicate",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedLabel {
    pub name: String,
    /// Hex color (`#RRGGBB`) if the source provided one.
    pub color: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedComment {
    /// Original author handle/name (without `@`).
    pub author: String,
    /// ISO-8601 timestamp of the original comment, if known.
    pub created_at: Option<String>,
    /// Comment body markdown.
    pub body: String,
}

impl NormalizedComment {
    /// Render the stored comment body with a provenance prefix so the original
    /// author + time survive the import (the DB comment is authored by the
    /// import bot). Shape: `Originally by @alice on 2024-01-02:\n\n<body>`.
    pub fn body_with_attribution(&self) -> String {
        let when = self
            .created_at
            .as_deref()
            .map(|t| format!(" on {t}"))
            .unwrap_or_default();
        format!("_Originally by @{}{}_\n\n{}", self.author, when, self.body)
    }
}

/// What a source produced after normalization but before any DB writes. Lets
/// the summary count labels/comments the same way whether we're doing a dry
/// run or a real import.
#[derive(Debug, Default, Clone)]
pub struct FetchedIssues {
    pub issues: Vec<NormalizedIssue>,
    /// Count of entries the source returned that were skipped before
    /// normalization (PRs on GitHub's issues endpoint, etc.).
    pub skipped_non_issues: usize,
    /// Assignees seen and skipped (we don't map external users).
    pub skipped_assignees: usize,
    /// Other skipped facets (milestone/sprint/epic/estimate/…), counted for
    /// the summary so the operator knows what didn't come across.
    pub skipped_other: usize,
    /// Links between the issues. Only [`run_linked_import`] writes them.
    pub relations: Vec<NormalizedRelation>,
    /// Everything else that has no place in Lific, by name.
    pub not_carried: BTreeMap<String, usize>,
    /// What the operator should know about how the issues were mapped.
    pub notes: Vec<String>,
}

/// Outcome of an import (or a dry-run preview).
#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct ImportSummary {
    /// True if nothing was written.
    pub dry_run: bool,
    /// Issues newly created this run.
    pub issues_created: usize,
    /// Issues skipped because their `source` already existed (idempotency).
    pub issues_skipped_existing: usize,
    /// Comments created (0 in a dry run — reported as `comments_planned`).
    pub comments_created: usize,
    /// Labels created (0 in a dry run — reported as `labels_planned`).
    pub labels_created: usize,
    /// For a dry run: comments that would be created.
    pub comments_planned: usize,
    /// For a dry run: distinct new labels that would be created.
    pub labels_planned: usize,
    /// Non-issue rows filtered out (GitHub PRs).
    pub skipped_non_issues: usize,
    /// Assignees dropped (we don't map external identities).
    pub skipped_assignees: usize,
    /// Milestone/sprint/epic/estimate/etc. dropped.
    pub skipped_other: usize,
    /// Links created, or that a dry run would create. Absent for sources
    /// without links.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relations_created: Option<usize>,
    /// Already imported issues that live in another project, by project.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub existing_in_other_projects: BTreeMap<String, usize>,
    /// Blockers between two issues imported earlier that Lific doesn't have.
    /// Reported and never added: someone may have removed them on purpose.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub blockers_not_added: Vec<BlockerNotAdded>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub not_carried: BTreeMap<String, usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct BlockerNotAdded {
    pub blocker: String,
    pub blocked: String,
}

/// Find-or-create the import bot for a source, owned by a human user, mirroring
/// `lific connect`'s bot-identity convention (`src/cli/connect/mod.rs`): the
/// bot's `owner_id` points at a human so authz resolves bot → owner. Bot
/// username is `import-{source}-{owner}`.
///
/// Returns the bot user id, used as the comment author for provenance.
pub fn ensure_import_bot(
    pool: &DbPool,
    owner_id: i64,
    source_slug: &str,
    display: &str,
) -> Result<i64, LificError> {
    let tool_id = format!("import-{source_slug}");
    let conn = pool.write()?;
    let bot = queries::users::ensure_bot(&conn, owner_id, &tool_id, display)?;
    Ok(bot.id)
}

/// Resolve the human who will own the import bot: explicit username, else the
/// sole human, else the sole admin — else an error asking for `--user`. Same
/// policy as `connect`'s `choose_owner`. Returns `None` only on a truly fresh
/// install (zero humans), where comments are attributed to the first admin if
/// one exists, or skipped entirely.
pub fn resolve_owner(pool: &DbPool, requested: Option<&str>) -> Result<Option<i64>, LificError> {
    let conn = pool.read()?;
    if let Some(username) = requested {
        let u = queries::users::get_user_by_username(&conn, username)?;
        return Ok(Some(u.id));
    }
    let users = queries::users::list_users(&conn)?;
    let humans: Vec<_> = users.iter().filter(|u| !u.is_bot).collect();
    match humans.len() {
        0 => Ok(None),
        1 => Ok(Some(humans[0].id)),
        _ => {
            let admins: Vec<_> = humans.iter().filter(|u| u.is_admin).collect();
            if admins.len() == 1 {
                Ok(Some(admins[0].id))
            } else {
                Err(LificError::BadRequest(
                    "multiple users exist — pass --user <username> to choose who owns the \
                     import bot (imported comments are attributed to it)."
                        .into(),
                ))
            }
        }
    }
}

/// True if a *live* issue with this `source` marker already exists
/// (idempotency).
///
/// LIF-438: soft-deleted issues are deliberately invisible here. Someone who
/// deletes an imported issue and re-runs the import is asking for it back, and
/// a tombstone answering "already imported" would leave them with nothing and
/// no way to say otherwise. The re-import creates a fresh issue; the tombstone
/// stays where it is until the retention purge collects it.
pub fn source_exists(conn: &rusqlite::Connection, source: &str) -> Result<bool, LificError> {
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM issues WHERE source = ?1 AND deleted_at IS NULL)",
        rusqlite::params![source],
        |row| row.get(0),
    )?;
    Ok(exists)
}

/// Ensure a label exists in the project, creating it with the given color when
/// missing. Returns `true` if a new label was created. An existing label's
/// color is left untouched (the operator may have customized it).
pub fn ensure_label(
    conn: &rusqlite::Connection,
    project_id: i64,
    label: &NormalizedLabel,
) -> Result<bool, LificError> {
    if queries::resolve_label_name(conn, project_id, &label.name).is_ok() {
        return Ok(false);
    }
    let color = label.color.clone().unwrap_or_else(|| "#6B7280".to_string());
    queries::create_label(
        conn,
        &CreateLabel {
            project_id,
            name: label.name.clone(),
            color,
        },
    )?;
    Ok(true)
}

/// The write side: import one normalized issue into `project_id`, attributing
/// comments to `bot_id` (when present). Idempotent — returns `Skipped` if the
/// source marker already exists. Non-dry-run only; callers gate on dry_run.
pub enum ApplyOutcome {
    /// Newly created; carries how many comments/labels were created.
    Created {
        comments_created: usize,
        labels_created: usize,
    },
    /// Already imported (source marker present); nothing written.
    Skipped,
}

/// Apply one normalized issue. Ensures labels first (so the issue's label
/// attach resolves), inserts the issue with its source marker, then creates
/// each comment authored by the import bot. Wrapped in a savepoint so a partial
/// failure doesn't leave a half-imported issue.
pub fn apply_issue(
    pool: &DbPool,
    project_id: i64,
    bot_id: Option<i64>,
    issue: &NormalizedIssue,
) -> Result<ApplyOutcome, LificError> {
    pool.transaction(|conn| {
        if source_exists(conn, &issue.source)? {
            return Ok(ApplyOutcome::Skipped);
        }

        let written = insert_issue(conn, project_id, bot_id, issue)?;
        Ok(ApplyOutcome::Created {
            comments_created: written.comments_created,
            labels_created: written.labels_created,
        })
    })
}

struct WrittenIssue {
    id: i64,
    comments_created: usize,
    labels_created: usize,
}

fn insert_issue(
    conn: &rusqlite::Connection,
    project_id: i64,
    bot_id: Option<i64>,
    issue: &NormalizedIssue,
) -> Result<WrittenIssue, LificError> {
    let mut labels_created = 0usize;
    let mut comments_created = 0usize;

    let id = queries::savepoint(conn, "import_issue", || {
        for label in &issue.labels {
            if ensure_label(conn, project_id, label)? {
                labels_created += 1;
            }
        }

        let created = queries::create_issue(
            conn,
            &CreateIssue {
                project_id,
                title: issue.title.clone(),
                description: issue.description.clone(),
                status: issue.status,
                priority: issue.priority,
                labels: issue.labels.iter().map(|l| l.name.clone()).collect(),
                target_date: issue.target_date.clone(),
                source: Some(issue.source.clone()),
                ..Default::default()
            },
        )?;

        if let Some(bot) = bot_id {
            for comment in &issue.comments {
                queries::comments::create_imported_comment(
                    conn,
                    queries::comments::CommentParent::Issue(created.id),
                    bot,
                    &comment.body_with_attribution(),
                )?;
                comments_created += 1;
            }
        }
        Ok(created.id)
    })?;

    Ok(WrittenIssue {
        id,
        comments_created,
        labels_created,
    })
}

/// Build the full summary for a set of fetched issues, either applying them
/// (dry_run = false) or just counting (dry_run = true). Shared by CLI + web so
/// a preview and a real run report the same shape.
pub fn run_import(
    pool: &DbPool,
    project_id: i64,
    bot_id: Option<i64>,
    fetched: &FetchedIssues,
    dry_run: bool,
) -> Result<ImportSummary, LificError> {
    let mut summary = ImportSummary {
        dry_run,
        skipped_non_issues: fetched.skipped_non_issues,
        skipped_assignees: fetched.skipped_assignees,
        skipped_other: fetched.skipped_other,
        ..Default::default()
    };

    if dry_run {
        // Count what a real run would do without writing. A label is "planned"
        // once across the whole batch even if several issues carry it and it
        // doesn't already exist.
        let conn = pool.read()?;
        let mut planned_labels: std::collections::HashSet<String> =
            std::collections::HashSet::new();
        for issue in &fetched.issues {
            if source_exists(&conn, &issue.source)? {
                summary.issues_skipped_existing += 1;
                continue;
            }
            summary.issues_created += 1;
            summary.comments_planned += issue.comments.len();
            for label in &issue.labels {
                if queries::resolve_label_name(&conn, project_id, &label.name).is_err() {
                    planned_labels.insert(label.name.clone());
                }
            }
        }
        summary.labels_planned = planned_labels.len();
        return Ok(summary);
    }

    for issue in &fetched.issues {
        match apply_issue(pool, project_id, bot_id, issue)? {
            ApplyOutcome::Created {
                comments_created,
                labels_created,
            } => {
                summary.issues_created += 1;
                summary.comments_created += comments_created;
                summary.labels_created += labels_created;
            }
            ApplyOutcome::Skipped => summary.issues_skipped_existing += 1,
        }
    }
    Ok(summary)
}

/// Import issues together with the links between them, in one transaction.
///
/// An issue whose marker already exists is left exactly as it is. A link is
/// written when at least one of its two issues is new in this run. Between two
/// issues that were both imported earlier, a missing link looks the same
/// whether the source gained it or someone here removed it, so nothing is
/// written and missing blockers are listed in the summary.
///
/// A dry run and a real run report the numbers from the same plan.
pub fn run_linked_import(
    pool: &DbPool,
    project_id: i64,
    bot_id: Option<i64>,
    fetched: &FetchedIssues,
    dry_run: bool,
) -> Result<ImportSummary, LificError> {
    if dry_run {
        let conn = pool.read()?;
        let plan = plan_linked_import(&conn, project_id, fetched)?;
        return Ok(plan.summary(fetched, true));
    }

    // Holds the write lock before reading, so a running server can't change
    // what the plan was based on.
    pool.transaction(|tx| {
        let plan = plan_linked_import(tx, project_id, fetched)?;
        let mut ids: HashMap<&str, i64> = plan
            .existing
            .iter()
            .map(|(source, issue)| (source.as_str(), issue.id))
            .collect();
        for issue in &plan.create {
            let written = insert_issue(tx, project_id, bot_id, issue)?;
            ids.insert(&issue.source, written.id);
        }
        for (source, target, relation_type) in &plan.links {
            queries::link_issues(
                tx,
                ids[source.as_str()],
                ids[target.as_str()],
                relation_type,
            )?;
        }
        Ok(plan.summary(fetched, false))
    })
}

struct ExistingIssue {
    id: i64,
    project: String,
    identifier: String,
    status: Status,
    here: bool,
}

struct LinkedPlan {
    create: Vec<NormalizedIssue>,
    existing: HashMap<String, ExistingIssue>,
    links: Vec<(String, String, &'static str)>,
    new_labels: usize,
    blockers_not_added: Vec<BlockerNotAdded>,
}

fn find_existing(
    conn: &rusqlite::Connection,
    project_id: i64,
    source: &str,
) -> Result<Option<ExistingIssue>, LificError> {
    use rusqlite::OptionalExtension;
    Ok(conn
        .prepare_cached(
            "SELECT i.id, p.identifier, i.sequence, i.status, i.project_id
             FROM issues i JOIN projects p ON p.id = i.project_id
             WHERE i.source = ?1 AND i.deleted_at IS NULL",
        )?
        .query_row(rusqlite::params![source], |row| {
            let project: String = row.get(1)?;
            let sequence: i64 = row.get(2)?;
            Ok(ExistingIssue {
                id: row.get(0)?,
                identifier: format!("{project}-{sequence}"),
                project,
                status: row.get(3)?,
                here: row.get::<_, i64>(4)? == project_id,
            })
        })
        .optional()?)
}

fn plan_linked_import(
    conn: &rusqlite::Connection,
    project_id: i64,
    fetched: &FetchedIssues,
) -> Result<LinkedPlan, LificError> {
    let mut existing = HashMap::new();
    let mut create = Vec::new();
    // Attaching a label needs its exact spelling, but `Docs` and `docs` are
    // one label. Settle on the project's spelling, else the first one seen.
    let mut spelling: HashMap<String, String> = HashMap::new();
    let mut new_labels = 0;
    for issue in &fetched.issues {
        if let Some(found) = find_existing(conn, project_id, &issue.source)? {
            existing.insert(issue.source.clone(), found);
            continue;
        }
        let mut issue = issue.clone();
        for label in &mut issue.labels {
            // `Web` and `web` can both exist in a project, so an exact match
            // always wins.
            let exact: bool = conn
                .prepare_cached(
                    "SELECT EXISTS(SELECT 1 FROM labels WHERE project_id = ?1 AND name = ?2)",
                )?
                .query_row(rusqlite::params![project_id, label.name], |row| row.get(0))?;
            if exact {
                continue;
            }
            let key = label.name.to_ascii_lowercase();
            if let Some(name) = spelling.get(&key) {
                label.name.clone_from(name);
                continue;
            }
            match queries::resolve_label_name(conn, project_id, &label.name) {
                Ok(id) => {
                    label.name = conn.query_row(
                        "SELECT name FROM labels WHERE id = ?1",
                        rusqlite::params![id],
                        |row| row.get(0),
                    )?;
                }
                Err(LificError::NotFound(_)) => new_labels += 1,
                Err(error) => return Err(error),
            }
            spelling.insert(key, label.name.clone());
        }
        create.push(issue);
    }

    let mut links = Vec::new();
    let mut blockers_not_added = Vec::new();
    for relation in &fetched.relations {
        let blocker = existing.get(&relation.source);
        if let (Some(from), Some(to)) = (blocker, existing.get(&relation.target)) {
            if relation.kind == (RelationKind::Blocks { finished: false })
                && !blocks_exists(conn, from.id, to.id)?
            {
                blockers_not_added.push(BlockerNotAdded {
                    blocker: from.identifier.clone(),
                    blocked: to.identifier.clone(),
                });
            }
            continue;
        }
        let still_open_here = blocker.is_some_and(|b| b.status != Status::Done);
        let relation_type = match relation.kind {
            RelationKind::Blocks { finished: true } if still_open_here => {
                RelationKind::RelatesTo.as_str()
            }
            kind => kind.as_str(),
        };
        links.push((
            relation.source.clone(),
            relation.target.clone(),
            relation_type,
        ));
    }

    Ok(LinkedPlan {
        create,
        existing,
        links,
        new_labels,
        blockers_not_added,
    })
}

fn blocks_exists(
    conn: &rusqlite::Connection,
    source_id: i64,
    target_id: i64,
) -> Result<bool, LificError> {
    Ok(conn
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM issue_relations
             WHERE source_id = ?1 AND target_id = ?2 AND relation_type = 'blocks')",
        )?
        .query_row(rusqlite::params![source_id, target_id], |row| row.get(0))?)
}

impl LinkedPlan {
    fn summary(&self, fetched: &FetchedIssues, dry_run: bool) -> ImportSummary {
        let comments: usize = self.create.iter().map(|issue| issue.comments.len()).sum();
        let mut summary = ImportSummary {
            dry_run,
            issues_created: self.create.len(),
            issues_skipped_existing: self.existing.len(),
            relations_created: Some(self.links.len()),
            blockers_not_added: self.blockers_not_added.clone(),
            ..Default::default()
        };
        if dry_run {
            summary.comments_planned = comments;
            summary.labels_planned = self.new_labels;
        } else {
            summary.comments_created = comments;
            summary.labels_created = self.new_labels;
        }
        for issue in self.existing.values().filter(|issue| !issue.here) {
            *summary
                .existing_in_other_projects
                .entry(issue.project.clone())
                .or_default() += 1;
        }
        // These describe the whole file, which says nothing useful once every
        // issue in it is already here.
        if !self.create.is_empty() || self.existing.is_empty() {
            summary.skipped_non_issues = fetched.skipped_non_issues;
            summary.skipped_assignees = fetched.skipped_assignees;
            summary.skipped_other = fetched.skipped_other;
            summary.not_carried = fetched.not_carried.clone();
            summary.notes = fetched.notes.clone();
        }
        summary
    }
}

/// A status-mapping table shared by importers: maps a source's state token to a
/// Lific status, with per-flag overrides. `open`/`closed` naming echoes
/// GitHub's flags but the mechanism is generic.
#[derive(Debug, Clone, Copy)]
pub struct StatusMap {
    pub open: Status,
    pub closed: Status,
}

impl Default for StatusMap {
    fn default() -> Self {
        StatusMap {
            open: Status::Backlog,
            closed: Status::Done,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn seed_project(pool: &DbPool, ident: &str) -> i64 {
        let conn = pool.write().unwrap();
        queries::create_project(
            &conn,
            &crate::db::models::CreateProject {
                conventions: None,
                name: format!("Project {ident}"),
                identifier: ident.into(),
                description: String::new(),
                emoji: None,
                lead_user_id: None,
            },
        )
        .unwrap()
        .id
    }

    #[test]
    fn an_import_is_credited_to_the_importer_beside_another_process() {
        let seeded = crate::actor::other_process::seeded();
        let issue = |source: &str| NormalizedIssue {
            source: source.into(),
            title: source.into(),
            description: String::new(),
            status: Status::Todo,
            priority: Priority::None,
            labels: vec![NormalizedLabel {
                name: "bug".into(),
                color: None,
            }],
            comments: Vec::new(),
            target_date: None,
        };
        let separate = FetchedIssues {
            issues: vec![issue("github:a/b#1"), issue("github:a/b#2")],
            ..Default::default()
        };
        let linked = FetchedIssues {
            issues: vec![issue("beads:1"), issue("beads:2")],
            relations: vec![NormalizedRelation {
                source: "beads:1".into(),
                target: "beads:2".into(),
                kind: RelationKind::RelatesTo,
            }],
            ..Default::default()
        };
        for (import, fetched) in [
            (run_import as fn(&_, _, _, &_, _) -> _, separate),
            (run_linked_import, linked),
        ] {
            let other = crate::actor::other_process::OtherProcess::beside(&seeded.pool);
            let summary: ImportSummary =
                import(&seeded.pool, seeded.project_id, None, &fetched, false).unwrap();
            assert_eq!(summary.issues_created, 2);
            other.assert_all_credited_to(None, "system");
        }
    }

    fn seed_user(pool: &DbPool, username: &str, admin: bool) -> i64 {
        let conn = pool.write().unwrap();
        queries::users::create_user(
            &conn,
            &crate::db::models::CreateUser {
                username: username.into(),
                email: format!("{username}@test.com"),
                password: "testpassword1".into(),
                display_name: None,
                is_admin: admin,
                is_bot: false,
            },
        )
        .unwrap()
        .id
    }

    fn norm(source: &str, title: &str) -> NormalizedIssue {
        NormalizedIssue {
            source: source.into(),
            title: title.into(),
            description: "body".into(),
            status: Status::Backlog,
            priority: Priority::None,
            labels: vec![],
            comments: vec![],
            target_date: None,
        }
    }

    #[test]
    fn attribution_prefix_includes_author_and_time() {
        let c = NormalizedComment {
            author: "octocat".into(),
            created_at: Some("2024-01-02T03:04:05Z".into()),
            body: "looks good".into(),
        };
        let out = c.body_with_attribution();
        assert!(out.contains("@octocat"));
        assert!(out.contains("2024-01-02T03:04:05Z"));
        assert!(out.ends_with("looks good"));
    }

    #[test]
    fn attribution_prefix_without_time() {
        let c = NormalizedComment {
            author: "bob".into(),
            created_at: None,
            body: "hi".into(),
        };
        let out = c.body_with_attribution();
        assert!(out.contains("@bob"));
        assert!(!out.contains(" on "));
    }

    #[test]
    fn resolve_owner_sole_human() {
        let pool = db::open_memory().unwrap();
        let id = seed_user(&pool, "solo", false);
        assert_eq!(resolve_owner(&pool, None).unwrap(), Some(id));
    }

    #[test]
    fn resolve_owner_fresh_install_is_none() {
        let pool = db::open_memory().unwrap();
        assert_eq!(resolve_owner(&pool, None).unwrap(), None);
    }

    #[test]
    fn resolve_owner_multiple_requires_user() {
        let pool = db::open_memory().unwrap();
        seed_user(&pool, "a", false);
        seed_user(&pool, "b", false);
        assert!(resolve_owner(&pool, None).is_err());
        // explicit choice works
        let a = {
            let conn = pool.read().unwrap();
            queries::users::get_user_by_username(&conn, "a").unwrap().id
        };
        assert_eq!(resolve_owner(&pool, Some("a")).unwrap(), Some(a));
    }

    #[test]
    fn resolve_owner_prefers_sole_admin() {
        let pool = db::open_memory().unwrap();
        seed_user(&pool, "user", false);
        let admin = seed_user(&pool, "boss", true);
        assert_eq!(resolve_owner(&pool, None).unwrap(), Some(admin));
    }

    #[test]
    fn import_bot_is_created_once_and_owned() {
        let pool = db::open_memory().unwrap();
        let owner = seed_user(&pool, "solo", true);
        let bot1 = ensure_import_bot(&pool, owner, "github", "GitHub Import").unwrap();
        let bot2 = ensure_import_bot(&pool, owner, "github", "GitHub Import").unwrap();
        assert_eq!(bot1, bot2, "second call reuses the bot");
        let conn = pool.read().unwrap();
        let (is_bot, owner_id): (bool, Option<i64>) = conn
            .query_row(
                "SELECT is_bot, owner_id FROM users WHERE id = ?1",
                rusqlite::params![bot1],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert!(is_bot);
        assert_eq!(owner_id, Some(owner));
    }

    #[test]
    fn apply_issue_creates_and_is_idempotent() {
        let pool = db::open_memory().unwrap();
        let pid = seed_project(&pool, "APP");
        let owner = seed_user(&pool, "solo", true);
        let bot = ensure_import_bot(&pool, owner, "github", "GitHub Import").unwrap();

        let mut issue = norm("github:o/n#1", "First");
        issue.labels = vec![NormalizedLabel {
            name: "bug".into(),
            color: Some("#EF4444".into()),
        }];
        issue.comments = vec![NormalizedComment {
            author: "octocat".into(),
            created_at: Some("2024-01-01".into()),
            body: "hi".into(),
        }];

        // First apply creates everything.
        match apply_issue(&pool, pid, Some(bot), &issue).unwrap() {
            ApplyOutcome::Created {
                comments_created,
                labels_created,
            } => {
                assert_eq!(comments_created, 1);
                assert_eq!(labels_created, 1);
            }
            ApplyOutcome::Skipped => panic!("first apply must create"),
        }

        // Second apply is a no-op (idempotent by source marker).
        assert!(matches!(
            apply_issue(&pool, pid, Some(bot), &issue).unwrap(),
            ApplyOutcome::Skipped
        ));

        // Exactly one issue, one comment.
        let conn = pool.read().unwrap();
        let issue_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM issues", [], |r| r.get(0))
            .unwrap();
        assert_eq!(issue_count, 1);
        let comment_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM comments", [], |r| r.get(0))
            .unwrap();
        assert_eq!(comment_count, 1);
    }

    #[test]
    fn dry_run_writes_nothing_and_counts() {
        let pool = db::open_memory().unwrap();
        let pid = seed_project(&pool, "APP");

        let mut a = norm("github:o/n#1", "A");
        a.labels = vec![NormalizedLabel {
            name: "bug".into(),
            color: None,
        }];
        a.comments = vec![NormalizedComment {
            author: "x".into(),
            created_at: None,
            body: "c".into(),
        }];
        let mut b = norm("github:o/n#2", "B");
        b.labels = vec![NormalizedLabel {
            name: "bug".into(),
            color: None,
        }]; // same label — planned once

        let fetched = FetchedIssues {
            issues: vec![a, b],
            skipped_non_issues: 3,
            skipped_assignees: 2,
            skipped_other: 1,
            ..Default::default()
        };

        let summary = run_import(&pool, pid, None, &fetched, true).unwrap();
        assert!(summary.dry_run);
        assert_eq!(summary.issues_created, 2);
        assert_eq!(summary.comments_planned, 1);
        assert_eq!(summary.labels_planned, 1, "shared label counted once");
        assert_eq!(summary.skipped_non_issues, 3);
        assert_eq!(summary.skipped_assignees, 2);

        // Nothing on disk.
        let conn = pool.read().unwrap();
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM issues", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0, "dry run must not write");
    }

    #[test]
    fn run_import_skips_already_imported() {
        let pool = db::open_memory().unwrap();
        let pid = seed_project(&pool, "APP");
        let fetched = FetchedIssues {
            issues: vec![norm("github:o/n#1", "A"), norm("github:o/n#2", "B")],
            ..Default::default()
        };
        // First run creates both.
        let s1 = run_import(&pool, pid, None, &fetched, false).unwrap();
        assert_eq!(s1.issues_created, 2);
        // Second run skips both.
        let s2 = run_import(&pool, pid, None, &fetched, false).unwrap();
        assert_eq!(s2.issues_created, 0);
        assert_eq!(s2.issues_skipped_existing, 2);
    }

    /// LIF-438: the source-marker dedupe sees live rows only. Deleting an
    /// imported issue and re-running the import is a request to have it back,
    /// so the tombstone must not answer "already imported" and leave the user
    /// with nothing.
    #[test]
    fn re_import_recreates_an_issue_that_was_deleted() {
        let pool = db::open_memory().unwrap();
        let pid = seed_project(&pool, "APP");
        let fetched = FetchedIssues {
            issues: vec![norm("github:o/n#1", "A")],
            ..Default::default()
        };
        run_import(&pool, pid, None, &fetched, false).unwrap();

        let deleted_id = {
            let conn = pool.write().unwrap();
            let id: i64 = conn
                .query_row(
                    "SELECT id FROM issues WHERE source = 'github:o/n#1'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            crate::db::queries::delete_issue(&conn, id).unwrap();
            id
        };

        let again = run_import(&pool, pid, None, &fetched, false).unwrap();
        assert_eq!(again.issues_created, 1);
        assert_eq!(again.issues_skipped_existing, 0);

        let conn = pool.read().unwrap();
        let live: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM issues WHERE source = 'github:o/n#1' AND deleted_at IS NULL",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(live, 1, "one live issue, plus the untouched tombstone");
        let tombstoned: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM issues WHERE id = ?1 AND deleted_at IS NOT NULL",
                [deleted_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tombstoned, 1);
    }
}
