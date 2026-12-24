//! Beads importer (LIF-652).
//!
//! Reads the JSONL file written by `bd export -o issues.jsonl`, checked
//! against Beads 1.4.2: one JSON object per line, each with its labels,
//! dependencies and comments. There is no network. The whole file is parsed
//! and validated by [`parse`] before [`collect`] maps it, so a bad line stops
//! the import before anything is written.
//!
//! ## Rules behind the mapping
//!
//! - **Nothing becomes ready in Lific that Beads was holding.** Blockers that
//!   Lific can express become `blocks` links. An open issue held by anything
//!   else (a gate, a record that isn't in the file, a blocked or deferred
//!   parent, a future defer date) goes to Backlog and its description says why.
//! - **A closed blocker holds nothing.** Closed issues become Done, whatever
//!   the close reason says, because a Cancelled blocker still holds in Lific.
//! - **Identity is the Beads ID plus its creation time.** Two repositories can
//!   use the same prefix and so the same ID. The export doesn't name its
//!   repository, but the creation time never changes and tells them apart.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::BufRead;

use chrono::{DateTime, TimeZone, Utc};
use serde::Deserialize;
use serde_json::Value;

use super::{
    FetchedIssues, NormalizedComment, NormalizedIssue, NormalizedLabel, NormalizedRelation,
    RelationKind,
};
use crate::db::models::{Priority, Status};

/// Types Beads uses for its own bookkeeping. Core ones come from its type
/// list; the rest are the orchestrator types it hides from `bd ready` or
/// names as former built-ins.
const INTERNAL_TYPES: [&str; 10] = [
    "message",
    "molecule",
    "gate",
    "event",
    "agent",
    "role",
    "rig",
    "convoy",
    "slot",
    "merge-request",
];

/// Room for the attribution line and part number within a comment's cap.
const COMMENT_PART_BYTES: usize = crate::db::queries::comments::MAX_COMMENT_BYTES - 4096;

/// One line of the export. Fields Lific has no use for stay in `extra` so the
/// summary can name them, including ones a later Beads version adds.
#[derive(Debug, Clone, Deserialize)]
struct Record {
    #[serde(rename = "_type")]
    record_type: Option<String>,
    id: Option<String>,
    title: Option<String>,
    description: Option<String>,
    design: Option<String>,
    acceptance_criteria: Option<String>,
    notes: Option<String>,
    close_reason: Option<String>,
    status: Option<String>,
    priority: Option<i64>,
    issue_type: Option<String>,
    assignee: Option<String>,
    created_at: Option<DateTime<Utc>>,
    created_by: Option<String>,
    closed_at: Option<DateTime<Utc>>,
    due_at: Option<DateTime<Utc>>,
    defer_until: Option<DateTime<Utc>>,
    estimated_minutes: Option<i64>,
    external_ref: Option<String>,
    spec_id: Option<String>,
    labels: Option<Vec<String>>,
    dependencies: Option<Vec<Dependency>>,
    comments: Option<Vec<Comment>>,
    ephemeral: Option<bool>,
    /// The spelling of `ephemeral` in Beads 0.35 to 0.37.
    wisp: Option<bool>,
    wisp_plane: Option<bool>,
    is_template: Option<bool>,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}

/// `issue_id` depends on `depends_on_id`.
#[derive(Debug, Clone, Deserialize)]
struct Dependency {
    issue_id: Option<String>,
    depends_on_id: String,
    #[serde(rename = "type")]
    kind: Option<String>,
    metadata: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct Comment {
    author: Option<String>,
    text: Option<String>,
    created_at: Option<String>,
}

/// A validated line.
#[derive(Debug, Clone)]
pub struct Bead {
    id: String,
    created: DateTime<Utc>,
    priority: Priority,
    /// Why this record isn't an issue, such as `gate`.
    internal: Option<String>,
    record: Record,
}

/// A parsed export: the records with an ID, plus counts of those without.
#[derive(Debug, Default)]
pub struct Export {
    beads: Vec<Bead>,
    other_records: BTreeMap<String, usize>,
}

impl Bead {
    fn marker(&self) -> String {
        format!(
            "beads:{}@{}",
            self.id,
            self.created.format("%Y-%m-%dT%H:%M:%SZ")
        )
    }

    fn status(&self) -> &str {
        filled(&self.record.status).unwrap_or("open")
    }

    fn issue_type(&self) -> &str {
        filled(&self.record.issue_type).unwrap_or("task")
    }

    fn is_closed(&self) -> bool {
        matches!(self.status(), "closed" | "tombstone")
    }

    /// Beads ignores closed and pinned issues when it decides what is blocked.
    fn can_hold(&self) -> bool {
        !self.is_closed() && self.status() != "pinned"
    }

    fn dependencies(&self) -> impl Iterator<Item = &Dependency> {
        self.record
            .dependencies
            .iter()
            .flatten()
            .filter(|dependency| dependency.depends_on_id != self.id)
    }

    fn deferred_past(&self, now: DateTime<Utc>) -> bool {
        self.record.defer_until.is_some_and(|until| until > now)
    }
}

impl Dependency {
    fn kind(&self) -> &str {
        filled(&self.kind).unwrap_or("blocks")
    }

    fn metadata(&self) -> Value {
        self.metadata
            .as_deref()
            .and_then(|text| serde_json::from_str(text).ok())
            .unwrap_or(Value::Null)
    }
}

fn filled(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|text| !text.trim().is_empty())
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Map a Beads priority (0 critical to 4 backlog) to Lific's five.
pub fn map_priority(priority: i64) -> Option<Priority> {
    Some(match priority {
        0 => Priority::Urgent,
        1 => Priority::High,
        2 => Priority::Medium,
        3 => Priority::Low,
        4 => Priority::None,
        _ => return None,
    })
}

/// Map a Beads status. Work in progress returns to Todo: the claim doesn't
/// come along, and Active would show work nobody is doing while keeping it
/// out of the queue agents pick from. `blocked`, `deferred`, `pinned` and
/// custom statuses are ones Beads keeps out of `bd ready` or whose meaning the
/// export doesn't give, so they wait in Backlog.
pub fn map_status(status: &str) -> Status {
    match status {
        "open" | "in_progress" | "hooked" => Status::Todo,
        "closed" => Status::Done,
        _ => Status::Backlog,
    }
}

/// Parse and validate a whole export. Errors name the line.
pub fn parse(mut reader: impl BufRead) -> Result<Export, String> {
    let mut export = Export::default();
    let mut first_line: HashMap<String, usize> = HashMap::new();
    let mut buffer = Vec::new();
    let mut number = 0usize;
    loop {
        buffer.clear();
        number += 1;
        let read = reader
            .read_until(b'\n', &mut buffer)
            .map_err(|e| format!("can't read line {number}: {e}"))?;
        if read == 0 {
            return Ok(export);
        }
        let mut line = buffer.as_slice();
        if number == 1 {
            if line.starts_with(&[0xFF, 0xFE]) || line.starts_with(&[0xFE, 0xFF]) {
                return Err(
                    "the file is UTF-16, which some shells write when redirecting output. \
                     Write it with `bd export -o issues.jsonl` instead."
                        .into(),
                );
            }
            line = line.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(line);
        }
        let line = line.trim_ascii();
        if line.is_empty() {
            continue;
        }
        let record: Record = serde_json::from_slice(line)
            .map_err(|e| format!("line {number}: {}", json_error(&e)))?;
        if record.extra.contains_key("_schema") {
            continue;
        }
        match record.record_type.as_deref() {
            None | Some("issue") => {}
            Some(other) => {
                *export
                    .other_records
                    .entry(format!("{} record(s)", one_line(other)))
                    .or_default() += 1;
                continue;
            }
        }
        let bead = validate(record).map_err(|e| format!("line {number}: {e}"))?;
        if let Some(first) = first_line.insert(bead.id.clone(), number) {
            return Err(format!(
                "line {number}: {} is already on line {first}. \
                 The file may be two exports joined together. Import them one at a time.",
                bead.id
            ));
        }
        export.beads.push(bead);
    }
}

/// serde_json counts lines within the text it was given, which is always 1
/// here and would contradict the file's line number.
fn json_error(error: &serde_json::Error) -> String {
    let text = error.to_string();
    match text.rsplit_once(" at line ") {
        Some((message, _)) => format!("{message} (column {})", error.column()),
        None => text,
    }
}

fn validate(record: Record) -> Result<Bead, String> {
    let id = filled(&record.id)
        .ok_or("not a Beads issue: `id` is missing")?
        .to_string();
    let created = record
        .created_at
        .ok_or_else(|| format!("{id} has no `created_at`"))?;
    let internal = if record.status.as_deref() == Some("tombstone") {
        Some("deleted issue".to_string())
    } else if record.is_template == Some(true) {
        Some("template".to_string())
    } else if let Some(kind) = record
        .issue_type
        .as_deref()
        .filter(|kind| INTERNAL_TYPES.contains(kind))
    {
        Some(kind.to_string())
    } else if [record.ephemeral, record.wisp, record.wisp_plane].contains(&Some(true)) {
        Some("wisp".to_string())
    } else {
        None
    };
    let priority = match (record.priority, &internal) {
        (Some(value), None) => map_priority(value)
            .ok_or_else(|| format!("{id} has priority {value}; Beads uses 0 to 4"))?,
        (None, None) => return Err(format!("{id} has no `priority`")),
        _ => Priority::None,
    };
    if internal.is_none() && filled(&record.title).is_none() {
        return Err(format!("{id} has no title"));
    }
    for dependency in record.dependencies.iter().flatten() {
        if dependency.depends_on_id.trim().is_empty() {
            return Err(format!("{id} has a dependency without `depends_on_id`"));
        }
        if let Some(owner) = filled(&dependency.issue_id).filter(|owner| *owner != id) {
            return Err(format!("{id} lists a dependency that belongs to {owner}"));
        }
    }
    Ok(Bead {
        id,
        created,
        priority,
        internal,
        record,
    })
}

/// The export with the lookups the mapping needs.
struct Graph<'a> {
    beads: &'a [Bead],
    by_id: HashMap<&'a str, &'a Bead>,
    children: HashMap<&'a str, Vec<&'a Bead>>,
    now: DateTime<Utc>,
}

/// What one dependency means for readiness.
enum Hold<'a> {
    /// It holds nothing, because of its type or because its target is done.
    None,
    /// An imported issue holds it.
    By(&'a Bead),
    /// Something Lific can't link to holds it.
    Unlinkable(String),
}

impl<'a> Graph<'a> {
    fn new(beads: &'a [Bead], now: DateTime<Utc>) -> Self {
        let mut children: HashMap<&str, Vec<&Bead>> = HashMap::new();
        for bead in beads {
            for dependency in bead.dependencies().filter(|d| d.kind() == "parent-child") {
                children
                    .entry(dependency.depends_on_id.as_str())
                    .or_default()
                    .push(bead);
            }
        }
        Graph {
            beads,
            by_id: beads.iter().map(|bead| (bead.id.as_str(), bead)).collect(),
            children,
            now,
        }
    }

    fn imported(&self, id: &str) -> Option<&'a Bead> {
        self.by_id
            .get(id)
            .copied()
            .filter(|bead| bead.internal.is_none())
    }

    fn hold(&self, dependency: &Dependency) -> Hold<'a> {
        let id = dependency.depends_on_id.as_str();
        let waits_for = dependency.kind() == "waits-for";
        if !waits_for && !matches!(dependency.kind(), "blocks" | "conditional-blocks") {
            return Hold::None;
        }
        let Some(target) = self.by_id.get(id).copied() else {
            return Hold::Unlinkable(format!("it depends on `{id}`, which isn't in the export"));
        };
        let holding = if waits_for {
            self.waits_for_holds(dependency, target)
        } else {
            target.can_hold()
        };
        if !holding {
            return Hold::None;
        }
        match &target.internal {
            Some(kind) => Hold::Unlinkable(format!(
                "it depends on `{id}`, a Beads {kind} that was still open"
            )),
            None if !target.can_hold() => Hold::Unlinkable(format!(
                "it waits for the children of `{id}`, and some were still open"
            )),
            None => Hold::By(target),
        }
    }

    /// `waits-for` waits for the target's children, all of them or the first
    /// one to close, and for the target itself only with `also_blocks`.
    fn waits_for_holds(&self, dependency: &Dependency, target: &Bead) -> bool {
        let metadata = dependency.metadata();
        if metadata["also_blocks"] == Value::Bool(true) && target.can_hold() {
            return true;
        }
        let children = self.children.get(target.id.as_str());
        let mut children = children.into_iter().flatten();
        let open = children.clone().any(|child| child.can_hold());
        let first_is_enough = metadata["gate"] == "any-children";
        open && !(first_is_enough && children.any(|child| child.is_closed()))
    }

    /// Why Beads kept this issue out of `bd ready` for a reason Lific can't
    /// express as a link.
    fn held_because(&self, bead: &'a Bead) -> Option<String> {
        if bead.deferred_past(self.now) {
            return Some("it was deferred to a later date".into());
        }
        for dependency in bead.dependencies() {
            if let Hold::Unlinkable(reason) = self.hold(dependency) {
                return Some(reason);
            }
        }
        // A blocked or deferred parent holds its children in Beads. Lific's
        // links carry no such rule, and blocking the child on its parent
        // would turn the hierarchy into a dependency.
        let mut seen = HashSet::from([bead.id.as_str()]);
        let mut pending = vec![bead];
        while let Some(child) = pending.pop() {
            for parent in child
                .dependencies()
                .filter(|dependency| dependency.kind() == "parent-child")
                .filter_map(|dependency| self.by_id.get(dependency.depends_on_id.as_str()))
            {
                if !seen.insert(&parent.id) || !parent.can_hold() {
                    continue;
                }
                let state = if parent.deferred_past(self.now) {
                    Some("deferred")
                } else if parent
                    .dependencies()
                    .any(|dependency| !matches!(self.hold(dependency), Hold::None))
                {
                    Some("blocked")
                } else {
                    None
                };
                if let Some(state) = state {
                    return Some(format!("its parent `{}` was {state}", parent.id));
                }
                pending.push(parent);
            }
        }
        None
    }

    fn relations(&self) -> Vec<NormalizedRelation> {
        let mut directed = Vec::new();
        let mut related = Vec::new();
        for bead in self.beads.iter().filter(|bead| bead.internal.is_none()) {
            for dependency in bead.dependencies() {
                let Some(target) = self.imported(&dependency.depends_on_id) else {
                    continue;
                };
                let blocks = |finished| (target, bead, RelationKind::Blocks { finished });
                match dependency.kind() {
                    "duplicates" => directed.push((bead, target, RelationKind::Duplicate)),
                    "blocks" | "conditional-blocks" if target.is_closed() => {
                        directed.push(blocks(true));
                    }
                    _ if matches!(self.hold(dependency), Hold::By(_)) => {
                        directed.push(blocks(false));
                    }
                    _ => related.push((bead, target)),
                }
            }
        }

        // One link per pair: `related` is often recorded from both ends, and
        // a pair that blocks doesn't also need to be related.
        let mut linked = HashSet::new();
        let mut seen = HashSet::new();
        let mut relations = Vec::new();
        for (from, to, kind) in directed {
            linked.insert(unordered(from, to));
            if seen.insert((&from.id, &to.id, kind.as_str())) {
                relations.push(relation(from, to, kind));
            }
        }
        for (from, to) in related {
            if linked.insert(unordered(from, to)) {
                relations.push(relation(from, to, RelationKind::RelatesTo));
            }
        }
        relations
    }

    /// One cycle among open blockers, in blocking order, if there is any.
    fn blocker_cycle(&self) -> Option<Vec<&'a str>> {
        let mut blockers: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for bead in self
            .beads
            .iter()
            .filter(|b| b.internal.is_none() && b.can_hold())
        {
            for dependency in bead.dependencies() {
                if let Hold::By(target) = self.hold(dependency) {
                    blockers.entry(&bead.id).or_default().insert(&target.id);
                }
            }
        }
        // Drop everything that can become ready. Whatever is left is blocked
        // by something else that is left, so walking back must repeat.
        let mut blocks: HashMap<&str, Vec<&str>> = HashMap::new();
        let mut released = Vec::new();
        for (id, held_by) in &blockers {
            for blocker in held_by {
                blocks.entry(blocker).or_default().push(id);
                if !blockers.contains_key(blocker) {
                    released.push(*blocker);
                }
            }
        }
        while let Some(blocker) = released.pop() {
            for id in blocks.remove(blocker).unwrap_or_default() {
                let Some(held_by) = blockers.get_mut(id) else {
                    continue;
                };
                held_by.remove(blocker);
                if held_by.is_empty() {
                    blockers.remove(id);
                    released.push(id);
                }
            }
        }
        let mut id = *blockers.keys().next()?;
        let mut path = Vec::new();
        let mut position = HashMap::new();
        loop {
            if let Some(start) = position.insert(id, path.len()) {
                let mut cycle = path.split_off(start);
                cycle.push(id);
                cycle.reverse();
                return Some(cycle);
            }
            path.push(id);
            id = blockers[id].first()?;
        }
    }
}

fn unordered<'a>(a: &'a Bead, b: &'a Bead) -> (&'a str, &'a str) {
    let (a, b) = (a.id.as_str(), b.id.as_str());
    (a.min(b), a.max(b))
}

fn relation(from: &Bead, to: &Bead, kind: RelationKind) -> NormalizedRelation {
    NormalizedRelation {
        source: from.marker(),
        target: to.marker(),
        kind,
    }
}

/// Map a parsed export. Dates are read in `tz`: Beads stores the due date
/// `2027-02-03` as that day's local midnight in UTC, so east of Greenwich the
/// UTC date is the day before.
pub fn collect<Tz: TimeZone>(export: &Export, now: DateTime<Utc>, tz: &Tz) -> FetchedIssues {
    let graph = Graph::new(&export.beads, now);
    let mut out = FetchedIssues {
        not_carried: export.other_records.clone(),
        ..Default::default()
    };

    // Creation order, so Lific's numbers follow the project's history.
    let mut order: Vec<&Bead> = export.beads.iter().collect();
    order.sort_by_key(|bead| bead.created);

    let mut held = 0;
    let mut in_progress = 0;
    for bead in order {
        if let Some(kind) = &bead.internal {
            *out.not_carried
                .entry(format!("{kind} record(s)"))
                .or_default() += 1;
            continue;
        }
        count_dropped(bead, &graph, &mut out);

        let mut status = map_status(bead.status());
        let mut reason = None;
        if status == Status::Todo {
            reason = graph.held_because(bead);
            if reason.is_some() {
                status = Status::Backlog;
                held += 1;
            } else if bead.status() != "open" {
                in_progress += 1;
            }
        }

        out.issues.push(NormalizedIssue {
            source: bead.marker(),
            title: one_line(filled(&bead.record.title).unwrap_or_default()),
            description: describe(bead, &graph, reason.as_deref(), tz),
            status,
            priority: bead.priority,
            labels: labels(bead),
            comments: comments(bead),
            target_date: bead.record.due_at.map(|due| local_date(due, tz)),
        });
    }
    out.relations = graph.relations();

    if in_progress > 0 {
        out.notes.push(format!(
            "{in_progress} issue(s) in progress in Beads: imported as Todo, because claims \
             don't come along."
        ));
    }
    if held > 0 {
        out.notes.push(format!(
            "{held} open issue(s) held in Beads by something Lific can't link to: imported as \
             Backlog. Each description says why."
        ));
    }
    if let Some(cycle) = graph.blocker_cycle() {
        let shown = cycle.len().min(12);
        let more = match cycle.len() - shown {
            0 => String::new(),
            hidden => format!(", and {hidden} more"),
        };
        out.notes.push(format!(
            "Blockers form a cycle: {}{more}. None of these can be ready until you remove a link.",
            cycle[..shown].join(" blocks ")
        ));
    }
    out
}

fn local_date<Tz: TimeZone>(at: DateTime<Utc>, tz: &Tz) -> String {
    at.with_timezone(tz).date_naive().to_string()
}

/// The type becomes a label, except `task`, which is what Beads calls
/// anything unspecified.
fn labels(bead: &Bead) -> Vec<NormalizedLabel> {
    let kind = Some(bead.issue_type()).filter(|kind| *kind != "task");
    bead.record
        .labels
        .iter()
        .flatten()
        .map(String::as_str)
        .chain(kind)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(|name| NormalizedLabel {
            name: name.to_string(),
            color: None,
        })
        .collect()
}

/// A comment over Lific's size cap is split, not cut.
fn comments(bead: &Bead) -> Vec<NormalizedComment> {
    let mut out = Vec::new();
    for comment in bead.record.comments.iter().flatten() {
        let text = comment.text.as_deref().unwrap_or_default();
        let parts = split_text(text, COMMENT_PART_BYTES);
        let total = parts.len();
        for (index, part) in parts.into_iter().enumerate() {
            out.push(NormalizedComment {
                author: one_line(filled(&comment.author).unwrap_or("unknown")),
                created_at: comment.created_at.clone(),
                body: if total == 1 {
                    part.to_string()
                } else {
                    format!("Part {} of {total}\n\n{part}", index + 1)
                },
            });
        }
    }
    out
}

fn split_text(mut text: &str, max: usize) -> Vec<&str> {
    let mut parts = Vec::new();
    while text.len() > max {
        let mut end = max;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let (part, rest) = text.split_at(end);
        parts.push(part);
        text = rest;
    }
    parts.push(text);
    parts
}

fn describe<Tz: TimeZone>(
    bead: &Bead,
    graph: &Graph,
    held_because: Option<&str>,
    tz: &Tz,
) -> String {
    let record = &bead.record;
    let mut sections = Vec::new();
    if let Some(text) = filled(&record.description) {
        sections.push(text.trim_end().to_string());
    }
    for (heading, text) in [
        ("Design", &record.design),
        ("Acceptance criteria", &record.acceptance_criteria),
        ("Notes", &record.notes),
        ("Close reason", &record.close_reason),
    ] {
        if let Some(text) = filled(text) {
            sections.push(format!("## {heading}\n\n{}", text.trim_end()));
        }
    }

    let mut facts = vec![format!("Issue: `{}` ({})", bead.id, bead.issue_type())];
    let author = filled(&record.created_by).map(|name| format!(" by {}", one_line(name)));
    facts.push(format!(
        "Created: {}{}",
        local_date(bead.created, tz),
        author.unwrap_or_default()
    ));
    match bead.status() {
        "open" => {}
        "closed" => {
            if let Some(closed) = record.closed_at {
                facts.push(format!("Closed: {}", local_date(closed, tz)));
            }
        }
        "in_progress" | "hooked" => facts.push(
            "Status: in progress when exported. Check for unfinished work before starting.".into(),
        ),
        other => facts.push(format!("Status: {}", one_line(other))),
    }
    if let Some(reason) = held_because {
        facts.push(format!("In Backlog because {reason}."));
    }
    if let Some(until) = record.defer_until {
        facts.push(format!("Deferred until: {}", local_date(until, tz)));
    }
    if let Some(name) = filled(&record.assignee) {
        facts.push(format!("Assignee: {}", one_line(name)));
    }
    if let Some(minutes) = record.estimated_minutes {
        facts.push(format!("Estimate: {}", count_minutes(minutes)));
    }
    for (name, value) in [
        ("External reference", &record.external_ref),
        ("Spec", &record.spec_id),
    ] {
        if let Some(value) = filled(value) {
            facts.push(format!("{name}: {}", one_line(value)));
        }
    }
    for dependency in bead.dependencies() {
        let name = match dependency.kind() {
            "parent-child" => "Parent",
            "discovered-from" => "Discovered from",
            "supersedes" => "Superseded by",
            "duplicates" => "Duplicate of",
            "waits-for" => "Waits for the children of",
            "conditional-blocks" => "Runs only if this fails",
            "blocks" => "Blocked by",
            "related" | "relates-to" => "Related to",
            other => other,
        };
        let linked = graph.imported(&dependency.depends_on_id).is_some();
        // A link in Lific already says these in full.
        if linked
            && matches!(
                dependency.kind(),
                "blocks" | "related" | "relates-to" | "duplicates"
            )
        {
            continue;
        }
        facts.push(format!(
            "{}: `{}`{}",
            one_line(name),
            one_line(&dependency.depends_on_id),
            if linked { "" } else { " (not imported)" }
        ));
    }
    sections.push(format!(
        "## Imported from Beads\n\n- {}",
        facts.join("\n- ")
    ));
    sections.join("\n\n")
}

fn count_minutes(minutes: i64) -> String {
    format!(
        "{minutes} {}",
        if minutes == 1 { "minute" } else { "minutes" }
    )
}

fn count_dropped(bead: &Bead, graph: &Graph, out: &mut FetchedIssues) {
    if filled(&bead.record.assignee).is_some() {
        out.skipped_assignees += 1;
    }
    let mut drop = |name: &str| *out.not_carried.entry(name.to_string()).or_default() += 1;
    for (field, value) in &bead.record.extra {
        let empty = match value {
            Value::Null | Value::Bool(false) => true,
            Value::String(text) => text.is_empty(),
            Value::Array(items) => items.is_empty(),
            Value::Object(fields) => fields.is_empty(),
            Value::Number(number) => number.as_f64() == Some(0.0),
            Value::Bool(true) => false,
        };
        match field.as_str() {
            _ if empty => {}
            // Beads works these out from the links and comments.
            "dependency_count" | "dependent_count" | "comment_count" | "parent" => {}
            // Part of the lease, counted once.
            "heartbeat_at" | "lease_granted_node" => {}
            "lease_expires_at" => drop("claim lease(s)"),
            "started_at" => drop("start time(s)"),
            "updated_at" => drop("last-updated time(s)"),
            "owner" => drop("owner(s)"),
            "metadata" => drop("custom metadata object(s)"),
            other => drop(&format!("`{other}` field(s)")),
        }
    }
    for dependency in bead.record.dependencies.iter().flatten() {
        if dependency.depends_on_id == bead.id {
            drop("link(s) from an issue to itself");
        } else if graph.imported(&dependency.depends_on_id).is_none() {
            drop("link(s) to something not imported, named in the description");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{self, DbPool, queries};
    use crate::import::{BlockerNotAdded, ImportSummary, run_linked_import};

    /// Cut down from a real `bd export --all` written by Beads 1.4.2.
    const FIXTURE: &str = include_str!("fixtures/beads_issues.jsonl");
    /// A real 1.4.2 export of two tasks: demo-s93 depends on demo-wk4.
    const TWO: &str = include_str!("fixtures/beads_two_issues.jsonl");

    fn now() -> DateTime<Utc> {
        "2026-12-23T12:00:00Z".parse().unwrap()
    }

    fn fetched(text: &str) -> FetchedIssues {
        collect(&parse(text.as_bytes()).unwrap(), now(), &Utc)
    }

    fn error(text: &str) -> String {
        parse(text.as_bytes()).unwrap_err()
    }

    /// One line in the exporter's shape, with `extra` fields spliced in.
    fn bead(id: &str, extra: &str) -> String {
        let extra = if extra.is_empty() {
            String::new()
        } else {
            format!(",{extra}")
        };
        format!(
            r#"{{"_type":"issue","id":"{id}","title":"Title {id}","priority":2,"created_at":"2026-12-01T10:00:00Z"{extra}}}"#
        )
    }

    /// `(target, type)` pairs as a `dependencies` field.
    fn deps(id: &str, on: &[(&str, &str)]) -> String {
        let items: Vec<String> = on
            .iter()
            .map(|(target, kind)| {
                format!(
                    r#"{{"issue_id":"{id}","depends_on_id":"{target}","type":"{kind}","metadata":"{{}}"}}"#
                )
            })
            .collect();
        format!(r#""dependencies":[{}]"#, items.join(","))
    }

    fn issue<'a>(fetched: &'a FetchedIssues, id: &str) -> &'a NormalizedIssue {
        let prefix = format!("beads:{id}@");
        fetched
            .issues
            .iter()
            .find(|issue| issue.source.starts_with(&prefix))
            .unwrap_or_else(|| panic!("{id} was not mapped"))
    }

    fn bead_id(marker: &str) -> &str {
        marker
            .strip_prefix("beads:")
            .and_then(|rest| rest.split_once('@'))
            .unwrap()
            .0
    }

    fn links(fetched: &FetchedIssues) -> Vec<(&str, &'static str, &str)> {
        fetched
            .relations
            .iter()
            .map(|r| (bead_id(&r.source), r.kind.as_str(), bead_id(&r.target)))
            .collect()
    }

    struct Fixture {
        pool: DbPool,
        project: i64,
        bot: i64,
    }

    impl Fixture {
        fn new() -> Self {
            let pool = db::open_memory().unwrap();
            let owner = {
                let conn = pool.write().unwrap();
                queries::users::create_user(
                    &conn,
                    &crate::db::models::CreateUser {
                        username: "ada".into(),
                        email: "ada@test.com".into(),
                        password: "testpassword1".into(),
                        display_name: None,
                        is_admin: true,
                        is_bot: false,
                    },
                )
                .unwrap()
                .id
            };
            let bot = super::super::ensure_import_bot(&pool, owner, "beads", "Beads Import");
            let mut fixture = Fixture {
                pool,
                project: 0,
                bot: bot.unwrap(),
            };
            fixture.project = fixture.add_project("TRY");
            fixture
        }

        fn add_project(&self, identifier: &str) -> i64 {
            let conn = self.pool.write().unwrap();
            queries::create_project(
                &conn,
                &crate::db::models::CreateProject {
                    conventions: None,
                    name: identifier.into(),
                    identifier: identifier.into(),
                    description: String::new(),
                    emoji: None,
                    lead_user_id: None,
                },
            )
            .unwrap()
            .id
        }

        fn run(&self, text: &str, dry_run: bool) -> ImportSummary {
            let bot = (!dry_run).then_some(self.bot);
            run_linked_import(&self.pool, self.project, bot, &fetched(text), dry_run).unwrap()
        }

        fn import(&self, text: &str) -> ImportSummary {
            self.run(text, false)
        }

        fn sql(&self, sql: &str) {
            self.pool.write().unwrap().execute_batch(sql).unwrap();
        }

        /// Every row an import could touch.
        fn snapshot(&self) -> Vec<String> {
            let conn = self.pool.read().unwrap();
            conn.prepare(
                "SELECT 'issue ' || id || title || description || status || priority || seq FROM issues
                 UNION ALL SELECT 'label ' || id || name FROM labels
                 UNION ALL SELECT 'attached ' || issue_id || ' ' || label_id FROM issue_labels
                 UNION ALL SELECT 'comment ' || id || content FROM comments
                 UNION ALL SELECT 'link ' || source_id || relation_type || target_id FROM issue_relations
                 UNION ALL SELECT 'audit ' || id FROM audit_log",
            )
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
        }

        fn links(&self) -> Vec<(String, String, String)> {
            let conn = self.pool.read().unwrap();
            conn.prepare(
                "SELECT a.title, r.relation_type, b.title FROM issue_relations r
                 JOIN issues a ON a.id = r.source_id JOIN issues b ON b.id = r.target_id
                 ORDER BY 1, 2, 3",
            )
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
        }

        fn ready(&self) -> Vec<String> {
            let conn = self.pool.read().unwrap();
            queries::list_issues(
                &conn,
                &crate::db::models::ListIssuesQuery {
                    project_id: Some(self.project),
                    status: Some(Status::Todo),
                    workable: Some(true),
                    ..Default::default()
                },
            )
            .unwrap()
            .into_iter()
            .map(|issue| issue.title)
            .collect()
        }
    }

    #[test]
    fn statuses_and_priorities_map() {
        for (beads, lific) in [
            ("open", Status::Todo),
            ("in_progress", Status::Todo),
            ("hooked", Status::Todo),
            ("blocked", Status::Backlog),
            ("deferred", Status::Backlog),
            ("pinned", Status::Backlog),
            ("review", Status::Backlog),
            ("closed", Status::Done),
        ] {
            assert_eq!(map_status(beads), lific, "{beads}");
        }
        let mapped: Vec<_> = (0..5).filter_map(map_priority).collect();
        assert_eq!(
            mapped,
            [
                Priority::Urgent,
                Priority::High,
                Priority::Medium,
                Priority::Low,
                Priority::None
            ]
        );
        assert_eq!(map_priority(5), None);
        assert_eq!(map_priority(-1), None);
    }

    #[test]
    fn text_without_a_lific_field_goes_under_headings() {
        let fetched = fetched(FIXTURE);
        let reader = issue(&fetched, "demo-reader");
        assert_eq!(
            reader.description,
            "First line.\n\nSecond paragraph with `code\\n` and\ttab.\n\n\
             ## Design\n\nStream it.\n\n## Risks\n- big files\n\n\
             ## Acceptance criteria\n\n- [ ] reads a file\n- [ ] names the bad line\n\n\
             ## Notes\n\nAsk Zoë, naïve 日本語 🚀\n\n\
             ## Imported from Beads\n\n\
             - Issue: `demo-reader` (feature)\n\
             - Created: 2026-12-23 by Test Person\n\
             - Assignee: alice\n\
             - Estimate: 90 minutes\n\
             - External reference: gh-9\n\
             - Spec: docs/spec.md"
        );
        assert_eq!(reader.target_date.as_deref(), Some("2027-02-03"));
        assert_eq!(reader.labels[0].name, "feature");
        assert_eq!(reader.comments.len(), 2);
        assert_eq!(reader.comments[1].author, "zoë");
        assert_eq!(reader.comments[1].body, "Second\n\nwith **markdown** 日本");

        let done = issue(&fetched, "demo-done");
        assert!(
            done.description
                .contains("## Close reason\n\nShipped in 1.2\nsecond line")
        );
        // Lific keeps dependents of a cancelled issue blocked.
        assert_eq!(issue(&fetched, "demo-wont").status, Status::Done);
        let wip = issue(&fetched, "demo-wip");
        assert_eq!(wip.status, Status::Todo);
        assert!(
            wip.description
                .contains("Status: in progress when exported")
        );
        assert!(wip.description.contains("Assignee: bob"));
    }

    #[test]
    fn due_dates_are_read_in_the_local_time_zone() {
        let berlin = chrono::FixedOffset::east_opt(3600).unwrap();
        let text = bead("a-1", r#""due_at":"2027-02-02T23:00:00Z""#);
        let fetched = collect(&parse(text.as_bytes()).unwrap(), now(), &berlin);
        assert_eq!(fetched.issues[0].target_date.as_deref(), Some("2027-02-03"));
    }

    #[test]
    fn internal_records_and_dropped_fields_are_counted_by_name() {
        let fetched = fetched(FIXTURE);
        for (name, expected) in [
            ("gate record(s)", 1),
            ("event record(s)", 1),
            ("message record(s)", 1),
            ("wisp record(s)", 2),
            ("memory record(s)", 1),
            ("claim lease(s)", 1),
            ("start time(s)", 1),
            ("custom metadata object(s)", 1),
        ] {
            assert_eq!(fetched.not_carried.get(name), Some(&expected), "{name}");
        }
        assert_eq!(fetched.skipped_assignees, 3);
        assert!(!fetched.issues.iter().any(|i| i.title.starts_with("Gate:")));

        let odd = [
            bead("a-1", r#""status":"tombstone""#),
            bead("a-2", r#""is_template":true"#),
            bead("a-3", r#""issue_type":"molecule""#),
            bead("a-4", r#""brand_new":"x","updated_at":null,"owner":"""#),
        ]
        .join("\n");
        let fetched = super::tests::fetched(&odd);
        assert_eq!(fetched.issues.len(), 1);
        assert_eq!(
            fetched.not_carried,
            BTreeMap::from([
                ("deleted issue record(s)".to_string(), 1),
                ("template record(s)".to_string(), 1),
                ("molecule record(s)".to_string(), 1),
                ("`brand_new` field(s)".to_string(), 1),
            ])
        );
    }

    #[test]
    fn only_blocking_dependencies_block_and_the_prerequisite_comes_first() {
        let fetched = fetched(FIXTURE);
        let links = links(&fetched);
        for expected in [
            ("demo-format", "blocks", "demo-reader"),
            ("demo-format", "blocks", "demo-e-conditional-blocks"),
            ("demo-format", "blocks", "demo-epic2"),
            ("demo-epic", "blocks", "demo-wait"),
            ("demo-done", "blocks", "demo-uc"),
            ("demo-dup", "duplicate", "demo-format"),
            ("demo-epic.1", "relates_to", "demo-epic"),
            ("demo-old", "relates_to", "demo-format"),
            ("demo-e-discovered-from", "relates_to", "demo-format"),
            // Beads doesn't let a pinned issue hold anything.
            ("demo-up", "relates_to", "demo-pin"),
        ] {
            assert!(links.contains(&expected), "{expected:?} in {links:?}");
        }
        assert_eq!(links.iter().filter(|link| link.1 == "blocks").count(), 5);
        let idea = links
            .iter()
            .filter(|(a, _, b)| [*a, *b].contains(&"demo-idea"))
            .count();
        assert_eq!(idea, 1, "a link recorded from both ends is one link");

        for (id, line) in [
            ("demo-epic.1", "- Parent: `demo-epic`"),
            ("demo-old", "- Superseded by: `demo-format`"),
            ("demo-e-discovered-from", "- Discovered from: `demo-format`"),
            (
                "demo-e-conditional-blocks",
                "- Runs only if this fails: `demo-format`",
            ),
            ("demo-wait", "- Waits for the children of: `demo-epic`"),
        ] {
            let text = &issue(&fetched, id).description;
            assert!(text.contains(line), "{id}: {text}");
        }
    }

    #[test]
    fn waits_for_follows_the_state_of_the_children() {
        let export = |gate: &str, first: &str, second: &str| {
            [
                bead("a-epic", ""),
                bead("a-1", &format!(r#""status":"{first}",{}"#, deps("a-1", &[("a-epic", "parent-child")]))),
                bead("a-2", &format!(r#""status":"{second}",{}"#, deps("a-2", &[("a-epic", "parent-child")]))),
                bead(
                    "a-w",
                    &format!(
                        r#""dependencies":[{{"issue_id":"a-w","depends_on_id":"a-epic","type":"waits-for","metadata":"{{\"gate\":\"{gate}\"}}"}}]"#
                    ),
                ),
            ]
            .join("\n")
        };
        let holds = |text: &str| links(&fetched(text)).contains(&("a-epic", "blocks", "a-w"));
        assert!(holds(&export("all-children", "closed", "open")));
        assert!(!holds(&export("all-children", "closed", "closed")));
        assert!(holds(&export("any-children", "open", "open")));
        assert!(!holds(&export("any-children", "closed", "open")));
    }

    #[test]
    fn nothing_held_in_beads_becomes_ready() {
        let fetched = fetched(FIXTURE);
        for (id, reason) in [
            ("demo-gated", "`demo-kme`, a Beads gate that was still open"),
            (
                "demo-ext",
                "`external:other:cap`, which isn't in the export",
            ),
            ("demo-epic2.1", "its parent `demo-epic2` was blocked"),
        ] {
            let issue = issue(&fetched, id);
            assert_eq!(issue.status, Status::Backlog, "{id}");
            assert!(issue.description.contains(reason), "{}", issue.description);
        }
        assert!(
            fetched
                .notes
                .iter()
                .any(|n| n.starts_with("3 open issue(s) held"))
        );

        let dates = [
            bead("a-later", r#""defer_until":"2027-01-01T00:00:00Z""#),
            bead("a-past", r#""defer_until":"2026-01-01T00:00:00Z""#),
            bead("a-child", &deps("a-child", &[("a-later", "parent-child")])),
        ]
        .join("\n");
        let fetched = super::tests::fetched(&dates);
        assert_eq!(issue(&fetched, "a-later").status, Status::Backlog);
        assert_eq!(issue(&fetched, "a-past").status, Status::Todo);
        assert_eq!(issue(&fetched, "a-child").status, Status::Backlog);
    }

    #[test]
    fn a_bad_line_is_named_and_stops_the_import() {
        let good = bead("a-1", "");
        for (line, expected) in [
            ("{\"id\":", "line 3: EOF while parsing a value (column 6)"),
            ("[", "line 3: "),
            ("{}", "line 3: not a Beads issue: `id` is missing"),
            (
                r#"{"id":"a-2","title":"x","priority":2}"#,
                "line 3: a-2 has no `created_at`",
            ),
            (
                r#"{"id":"a-2","title":"x","created_at":"2026-12-01T10:00:00Z"}"#,
                "line 3: a-2 has no `priority`",
            ),
            (
                r#"{"id":"a-2","title":" ","priority":2,"created_at":"2026-12-01T10:00:00Z"}"#,
                "line 3: a-2 has no title",
            ),
            (
                r#"{"id":"a-2","title":"x","priority":7,"created_at":"2026-12-01T10:00:00Z"}"#,
                "line 3: a-2 has priority 7; Beads uses 0 to 4",
            ),
            (&good, "line 3: a-1 is already on line 1."),
        ] {
            let message = error(&format!("{good}\n\n{line}\n"));
            assert!(message.starts_with(expected), "{message}");
        }
        let foreign = bead("a-2", &deps("a-9", &[("a-1", "blocks")]));
        assert_eq!(
            error(&foreign),
            "line 1: a-2 lists a dependency that belongs to a-9"
        );
        let not_utf8 = [good.as_bytes(), b"\n{\"id\":\"\xFF\"}"].concat();
        assert!(parse(&not_utf8[..]).unwrap_err().starts_with("line 2: "));
        assert!(parse(&b"\xFF\xFE{\0"[..]).unwrap_err().contains("UTF-16"));
    }

    #[test]
    fn byte_order_marks_crlf_headers_and_empty_files_are_fine() {
        for empty in ["", "\n", "\u{feff}", "\r\n\r\n"] {
            assert!(fetched(empty).issues.is_empty());
        }
        let text = format!(
            "\u{feff}{{\"_schema\":\"beads-jsonl/1\"}}\r\n{}\r\n{}",
            bead("a-1", ""),
            bead("a-2", "")
        );
        assert_eq!(fetched(&text).issues.len(), 2);
        assert!(fetched(&text).not_carried.is_empty());
    }

    #[test]
    fn huge_text_survives_and_an_oversized_comment_is_split() {
        let body = "é".repeat(2 * 1024 * 1024);
        let comment = "é".repeat(queries::comments::MAX_COMMENT_BYTES);
        let text = bead(
            "a-1",
            &format!(r#""description":"{body}","comments":[{{"author":"x","text":"{comment}"}}]"#),
        );
        let fetched = fetched(&text);
        assert!(fetched.issues[0].description.starts_with(&body));
        let parts = &fetched.issues[0].comments;
        assert_eq!(parts.len(), 3);
        let joined: String = parts
            .iter()
            .map(|part| part.body.split_once("\n\n").unwrap().1)
            .collect();
        assert_eq!(joined, comment);

        let fixture = Fixture::new();
        assert_eq!(fixture.import(&text).comments_created, 3);
    }

    #[test]
    fn self_dependencies_are_dropped_and_cycles_are_named() {
        let text = [
            bead("a-1", &deps("a-1", &[("a-1", "blocks"), ("a-3", "blocks")])),
            bead("a-2", &deps("a-2", &[("a-1", "blocks")])),
            bead("a-3", &deps("a-3", &[("a-2", "blocks")])),
            bead("a-4", &deps("a-4", &[("a-3", "blocks")])),
            bead("a-5", &deps("a-5", &[("a-6", "parent-child")])),
            bead("a-6", &deps("a-6", &[("a-5", "parent-child")])),
        ]
        .join("\n");
        let fetched = fetched(&text);
        assert_eq!(
            fetched.not_carried.get("link(s) from an issue to itself"),
            Some(&1)
        );
        assert_eq!(fetched.notes.len(), 1, "{:?}", fetched.notes);
        assert!(
            fetched.notes[0].contains("a-1 blocks a-2 blocks a-3 blocks a-1"),
            "{}",
            fetched.notes[0]
        );
        let fixture = Fixture::new();
        fixture.import(&text);
        assert_eq!(fixture.ready(), ["Title a-5", "Title a-6"]);
    }

    #[test]
    fn finishing_the_prerequisite_makes_the_dependent_ready() {
        let fixture = Fixture::new();
        fixture.import(TWO);
        assert_eq!(fixture.ready(), ["Define the export format"]);
        fixture.sql("UPDATE issues SET status = 'done' WHERE title = 'Define the export format'");
        assert_eq!(fixture.ready(), ["Write the export reader"]);
    }

    #[test]
    fn a_dry_run_reports_the_real_numbers_and_writes_nothing() {
        let fixture = Fixture::new();
        fixture.sql("INSERT INTO labels (project_id, name) VALUES (1, 'DOCS')");
        let before = fixture.snapshot();
        let dry = fixture.run(FIXTURE, true);
        assert_eq!(fixture.snapshot(), before);

        let real = fixture.import(FIXTURE);
        assert_eq!(dry.issues_created, real.issues_created);
        assert_eq!(dry.comments_planned, real.comments_created);
        assert_eq!(dry.labels_planned, real.labels_created);
        assert_eq!(dry.relations_created, real.relations_created);
        assert_eq!(dry.not_carried, real.not_carried);
        assert_eq!(dry.notes, real.notes);

        // The numbers are also what the database holds.
        let conn = fixture.pool.read().unwrap();
        let count = |sql: &str| -> usize {
            usize::try_from(conn.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap()).unwrap()
        };
        assert_eq!(count("SELECT COUNT(*) FROM issues"), real.issues_created);
        assert_eq!(
            count("SELECT COUNT(*) FROM comments"),
            real.comments_created
        );
        assert_eq!(
            count("SELECT COUNT(*) FROM labels"),
            real.labels_created + 1
        );
        assert_eq!(
            Some(count("SELECT COUNT(*) FROM issue_relations")),
            real.relations_created
        );
        // `docs` and `Docs` in the file both attach to the project's `DOCS`.
        assert_eq!(
            count(
                "SELECT COUNT(*) FROM issue_labels il JOIN labels l ON l.id = il.label_id
                 WHERE l.name = 'DOCS'"
            ),
            2
        );
    }

    #[test]
    fn importing_the_same_file_again_changes_nothing_even_after_edits() {
        let fixture = Fixture::new();
        fixture.import(FIXTURE);
        fixture.sql(
            "DELETE FROM issue_relations WHERE relation_type = 'relates_to';
             DELETE FROM issue_relations WHERE target_id =
               (SELECT id FROM issues WHERE title = 'Write the export reader');
             DELETE FROM issue_labels;
             UPDATE comments SET content = 'edited';
             UPDATE issues SET title = 'Renamed', status = 'active' WHERE title = 'Bug';",
        );
        let before = fixture.snapshot();
        let again = fixture.import(FIXTURE);
        assert_eq!(fixture.snapshot(), before);
        assert_eq!(again.issues_created, 0);
        assert_eq!(again.relations_created, Some(0));
        assert_eq!(
            again.blockers_not_added.len(),
            1,
            "{:?}",
            again.blockers_not_added
        );
    }

    #[test]
    fn a_later_export_adds_new_issues_and_links_them_to_earlier_ones() {
        let fixture = Fixture::new();
        let first = [bead("a-1", ""), bead("a-2", ""), bead("a-3", "")].join("\n");
        fixture.import(&first);
        let later = [
            bead("a-1", &deps("a-1", &[("a-new", "blocks")])),
            // Closed in Beads since, still open here.
            bead("a-2", r#""status":"closed""#),
            bead("a-3", &deps("a-3", &[("a-1", "blocks")])),
            bead("a-new", &deps("a-new", &[("a-2", "blocks")])),
            bead("a-last", &deps("a-last", &[("a-3", "blocks")])),
        ]
        .join("\n");
        let summary = fixture.import(&later);
        assert_eq!(summary.issues_created, 2);
        assert_eq!(summary.issues_skipped_existing, 3);
        let link = |a: &str, kind: &str, b: &str| {
            (format!("Title {a}"), kind.to_string(), format!("Title {b}"))
        };
        assert_eq!(
            fixture.links(),
            [
                link("a-2", "relates_to", "a-new"),
                link("a-3", "blocks", "a-last"),
                link("a-new", "blocks", "a-1"),
            ]
        );
        // Both issues came in earlier, so this one is only reported.
        assert_eq!(
            summary.blockers_not_added,
            [BlockerNotAdded {
                blocker: "TRY-1".into(),
                blocked: "TRY-3".into(),
            }]
        );
        assert_eq!(fixture.ready(), ["Title a-2", "Title a-3", "Title a-new"]);
    }

    #[test]
    fn the_same_id_from_another_repository_is_a_different_issue() {
        let fixture = Fixture::new();
        fixture.import(&bead("demo-1", ""));
        let other = bead("demo-1", "").replace("2026-12-01T10:00:00Z", "2026-12-02T10:00:00Z");
        let summary = fixture.import(&other);
        assert_eq!(summary.issues_created, 1);
        assert_eq!(summary.issues_skipped_existing, 0);
        // The same moment written with an offset is still the same issue.
        let offset = other.replace("2026-12-02T10:00:00Z", "2026-12-02T11:00:00+01:00");
        assert_eq!(fixture.import(&offset).issues_skipped_existing, 1);
    }

    #[test]
    fn issues_already_in_another_project_are_named() {
        let mut fixture = Fixture::new();
        fixture.import(TWO);
        fixture.project = fixture.add_project("OTH");
        let summary = fixture.import(TWO);
        assert_eq!(summary.issues_created, 0);
        assert_eq!(
            summary.existing_in_other_projects,
            BTreeMap::from([("TRY".to_string(), 2)])
        );
    }

    #[test]
    fn an_interrupted_import_leaves_nothing_and_the_next_run_finishes_it() {
        let fixture = Fixture::new();
        // Fails on the last write of the run, after every issue is in.
        fixture.sql(
            "CREATE TRIGGER interrupt BEFORE INSERT ON issue_relations
             BEGIN SELECT RAISE(ABORT, 'interrupted'); END;",
        );
        let before = fixture.snapshot();
        let fetched = fetched(TWO);
        run_linked_import(
            &fixture.pool,
            fixture.project,
            Some(fixture.bot),
            &fetched,
            false,
        )
        .unwrap_err();
        assert_eq!(fixture.snapshot(), before);

        fixture.sql("DROP TRIGGER interrupt");
        assert_eq!(fixture.import(TWO).issues_created, 2);
        assert_eq!(fixture.links().len(), 1);
    }
}
