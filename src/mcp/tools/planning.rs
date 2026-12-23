//! Features and Milestones over MCP (LIF-506, LIF-507, LIF-527).
//!
//! Both records are optional. Nothing here is needed to file, work or close
//! an issue, and no other tool asks for either. Two reads and two writes keep
//! the schema cost small: `get_feature` and `get_milestone` read,
//! `manage_feature` and `manage_milestone` write. Listing and deleting go
//! through `list_resources` and `delete`, like every other record type.
//!
//! Every rule lives in `db::queries::{features, milestones}`, shared with
//! REST: same-project scope, the baseline taken once at activation, figures
//! frozen at close, and required checks that keep a milestone open. This
//! module resolves identifiers, applies the project's role gates and renders
//! compact text.

use std::collections::{BTreeSet, HashSet};

use rmcp::schemars;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::*;
use crate::db::queries::{features, milestones};
use crate::error::LificError;
use crate::mcp::arguments::{is_blank, sent, sent_entries, sent_or_clear};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_action_fields;

// ── Inputs ───────────────────────────────────────────────────

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetFeatureInput {
    #[schemars(description = "Feature ID like PRO-FEAT-1")]
    pub identifier: String,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetMilestoneInput {
    #[schemars(description = "PRO-MS-1 or PRO-MS-1-C1 for check history")]
    pub identifier: String,
    #[schemars(description = "Plan ID to preview the issues it would add")]
    pub plan: Option<String>,
}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ManageFeatureInput {
    #[schemars(description = "create, update, link or unlink")]
    pub action: String,
    #[schemars(description = "PRO-FEAT-1; omit on create")]
    pub identifier: Option<String>,
    #[schemars(description = "Project ID for create unless repo-bound")]
    pub project: Option<String>,
    #[schemars(description = "Required on create")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(description = "Emoji or lucide:Name; \"\" clears")]
    pub emoji: Option<String>,
    #[schemars(description = "Current behavior in Markdown")]
    pub description: Option<String>,
    #[schemars(description = "Home module name; \"\" clears without moving issues")]
    pub module: Option<String>,
    #[schemars(description = "Update: active or archived")]
    pub status: Option<String>,
    #[schemars(description = "Issue IDs")]
    pub issues: Option<Vec<String>>,
    #[schemars(description = "Plan IDs; excludes their issues")]
    pub plans: Option<Vec<String>>,
    #[serde(default, skip_serializing)]
    #[schemars(
        description = "Create only: reuse this unique key when retrying to replay the result"
    )]
    pub op_key: Option<String>,
}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ManageMilestoneInput {
    #[schemars(
        description = "create, update, add, remove, activate, complete, cancel, add_check, update_check, delete_check or record"
    )]
    pub action: String,
    #[schemars(description = "PRO-MS-1; omit on create")]
    pub identifier: Option<String>,
    #[schemars(description = "Project ID for create unless repo-bound")]
    pub project: Option<String>,
    #[schemars(description = "Required on create. Check title for add_check/update_check")]
    pub title: Option<String>,
    pub goal: Option<String>,
    #[schemars(description = "How to verify the check")]
    pub description: Option<String>,
    #[schemars(description = "YYYY-MM-DD; \"\" clears")]
    pub start_date: Option<String>,
    #[schemars(description = "YYYY-MM-DD; \"\" clears. Informational only")]
    pub target_date: Option<String>,
    #[schemars(description = "Issue IDs; remove drops them from all scope sources")]
    pub issues: Option<Vec<String>>,
    #[schemars(description = "Plan IDs; first add includes current step issues")]
    pub plans: Option<Vec<String>>,
    #[schemars(description = "Feature IDs; excludes their issues unless chosen")]
    pub features: Option<Vec<String>>,
    #[schemars(description = "Include only these issue IDs from one plan or feature being added")]
    pub choose: Option<Vec<String>>,
    #[schemars(description = "C1 or PRO-MS-1-C1")]
    pub check: Option<String>,
    #[schemars(description = "Must pass to complete (default true on add_check)")]
    pub required: Option<bool>,
    #[schemars(description = "record: passed, failed or pending")]
    pub result: Option<String>,
    #[schemars(description = "record: observation")]
    pub note: Option<String>,
    #[schemars(description = "record: HTTP(S) evidence link")]
    pub url: Option<String>,
    #[schemars(description = "record: evidence from upload_attachment")]
    pub attachment_id: Option<i64>,
    #[serde(default, skip_serializing)]
    #[schemars(
        description = "Unique key for create, add_check, activate, complete, cancel or record; reuse when retrying to replay the result"
    )]
    pub op_key: Option<String>,
}

// ── Which action takes which field ───────────────────────────

const FEATURE_ACTIONS: &[&str] = &["create", "update", "link", "unlink"];

const MILESTONE_ACTIONS: &[&str] = &[
    "create",
    "update",
    "add",
    "remove",
    "activate",
    "complete",
    "cancel",
    "add_check",
    "update_check",
    "delete_check",
    "record",
];

/// One optional field of a `manage_*` call, and the actions that act on it.
struct ActionField {
    name: &'static str,
    /// The call sent a value here, rather than nothing or an empty default.
    sent: bool,
    actions: &'static [&'static str],
}

fn action_field(name: &'static str, sent: bool, actions: &'static [&'static str]) -> ActionField {
    ActionField {
        name,
        sent,
        actions,
    }
}

impl ManageFeatureInput {
    /// Read blank values as omitted, except where an empty string clears the
    /// field on `update`.
    fn without_blanks(self) -> Self {
        Self {
            action: self.action,
            identifier: sent(self.identifier),
            project: sent(self.project),
            title: sent(self.title),
            emoji: sent_or_clear(self.emoji),
            description: sent_or_clear(self.description),
            module: sent_or_clear(self.module),
            status: sent(self.status),
            issues: sent_entries(self.issues),
            plans: sent_entries(self.plans),
            op_key: sent(self.op_key),
        }
    }
}

impl ManageMilestoneInput {
    /// Read blank values as omitted, except where an empty string clears the
    /// field on `update` or `update_check`. `required=false` is a real answer
    /// on a check and ignored elsewhere, so it stays.
    fn without_blanks(self) -> Self {
        Self {
            action: self.action,
            identifier: sent(self.identifier),
            project: sent(self.project),
            title: sent(self.title),
            goal: sent_or_clear(self.goal),
            description: sent_or_clear(self.description),
            start_date: sent_or_clear(self.start_date),
            target_date: sent_or_clear(self.target_date),
            issues: sent_entries(self.issues),
            plans: sent_entries(self.plans),
            features: sent_entries(self.features),
            choose: sent_entries(self.choose),
            check: sent(self.check),
            required: self.required,
            result: sent(self.result),
            note: sent(self.note),
            url: sent(self.url),
            attachment_id: self.attachment_id.filter(|id| *id != 0),
            op_key: sent(self.op_key),
        }
    }
}

fn sent_text(value: &Option<String>) -> bool {
    value.as_deref().is_some_and(|value| !is_blank(value))
}

fn sent_list(values: &Option<Vec<String>>) -> bool {
    values.as_ref().is_some_and(|values| !values.is_empty())
}

/// The `manage_feature` fields. Destructured in full, so a new field does not
/// compile until it is given its actions. `project` and `op_key` are allowed
/// on every action.
fn feature_fields(action: &str, input: &ManageFeatureInput) -> Vec<ActionField> {
    let ManageFeatureInput {
        action: _,
        identifier,
        project: _,
        title,
        emoji,
        description,
        module,
        status,
        issues,
        plans,
        op_key: _,
    } = input;
    // A new feature is active, so asking for that on create drops nothing.
    let default_status = action == "create"
        && status
            .as_deref()
            .is_some_and(|status| status.trim().eq_ignore_ascii_case("active"));
    let edit = &["create", "update"];
    let link = &["create", "link", "unlink"];
    vec![
        action_field("identifier", sent_text(identifier), &FEATURE_ACTIONS[1..]),
        action_field("title", sent_text(title), edit),
        action_field("emoji", sent_text(emoji), edit),
        action_field("description", sent_text(description), edit),
        action_field("module", sent_text(module), edit),
        action_field("status", sent_text(status) && !default_status, &["update"]),
        action_field("issues", sent_list(issues), link),
        action_field("plans", sent_list(plans), link),
    ]
}

/// The `manage_milestone` fields, destructured in full like
/// [`feature_fields`].
fn milestone_fields(input: &ManageMilestoneInput) -> Vec<ActionField> {
    let ManageMilestoneInput {
        action: _,
        identifier,
        project: _,
        title,
        goal,
        description,
        start_date,
        target_date,
        issues,
        plans,
        features,
        choose,
        check,
        required,
        result,
        note,
        url,
        attachment_id,
        op_key: _,
    } = input;
    let edit = &["create", "update"];
    let scope = &["create", "add", "remove"];
    let word_check = &["add_check", "update_check"];
    let record = &["record"];
    vec![
        action_field("identifier", sent_text(identifier), &MILESTONE_ACTIONS[1..]),
        action_field(
            "title",
            sent_text(title),
            &["create", "update", "add_check", "update_check"],
        ),
        action_field("goal", sent_text(goal), edit),
        action_field("start_date", sent_text(start_date), edit),
        action_field("target_date", sent_text(target_date), edit),
        action_field("issues", sent_list(issues), scope),
        action_field("plans", sent_list(plans), scope),
        action_field("features", sent_list(features), scope),
        action_field("choose", sent_list(choose), &["create", "add"]),
        action_field(
            "check",
            sent_text(check),
            &["update_check", "delete_check", "record"],
        ),
        action_field("description", sent_text(description), word_check),
        action_field("required", *required == Some(true), word_check),
        action_field("result", sent_text(result), record),
        action_field("note", sent_text(note), record),
        action_field("url", sent_text(url), record),
        action_field(
            "attachment_id",
            attachment_id.is_some_and(|id| id != 0),
            record,
        ),
    ]
}

/// `a`, `a or b`, `a, b, or c`.
fn listed(items: &[&str], conjunction: &str) -> String {
    match items {
        [] => String::new(),
        [only] => only.to_string(),
        [first, second] => format!("{first} {conjunction} {second}"),
        [head @ .., last] => format!("{}, {conjunction} {last}", head.join(", ")),
    }
}

/// Refuse an action that does not exist, and any sent field the action would
/// drop: answering "Added check" to a call that also sent a result reads as if
/// the result were saved. Runs before anything is read or written.
fn check_action(action: &str, known: &[&str], fields: &[ActionField]) -> Result<(), String> {
    if !known.contains(&action) {
        return Err(format!(
            "Unknown action '{action}'. Use {}.",
            listed(known, "or")
        ));
    }
    let foreign: Vec<&ActionField> = fields
        .iter()
        .filter(|field| field.sent && !field.actions.contains(&action))
        .collect();
    if foreign.is_empty() {
        return Ok(());
    }
    let names: Vec<&str> = foreign.iter().map(|field| field.name).collect();
    let mut message = format!(
        "action='{action}' does not take {}, so nothing was changed.",
        listed(&names, "or")
    );
    for group in foreign.chunk_by(|a, b| a.actions == b.actions) {
        let names: Vec<&str> = group.iter().map(|field| field.name).collect();
        let _ = write!(
            message,
            " For {}, use action={}.",
            listed(&names, "and"),
            listed(group[0].actions, "or")
        );
    }
    Err(message)
}

/// The identifier names the record on every action but create, so `project`
/// is redundant there. One naming another project may be meant as a move,
/// which neither tool does.
fn check_project(
    conn: &rusqlite::Connection,
    project: &Option<String>,
    project_id: i64,
    identifier: &str,
) -> Result<(), String> {
    match project.as_deref() {
        Some(name) if sent_text(project) && resolve_project(conn, name)? != project_id => {
            Err(format!(
                "{identifier} is not in project {name}, and it cannot be moved. Omit project; it only says where create puts a new record."
            ))
        }
        _ => Ok(()),
    }
}

// ── Identifier helpers ───────────────────────────────────────

/// Identifiers are stored uppercase; agents sometimes send them lowercase.
fn normalized(identifier: &str) -> String {
    super::super::arguments::unquote(identifier.trim().to_string()).to_uppercase()
}

/// Split `PRO-MS-1-C2` into the milestone and the check number.
fn split_check(identifier: &str) -> Option<(&str, i64)> {
    let (milestone, check) = identifier.rsplit_once("-C")?;
    if !milestone.contains("-MS-") {
        return None;
    }
    check.parse().ok().map(|number| (milestone, number))
}

/// A check named `C1`, `1` or `PRO-MS-1-C1` on `milestone`.
fn resolve_check(
    conn: &rusqlite::Connection,
    milestone_id: i64,
    milestone: &str,
    check: &str,
) -> Result<i64, LificError> {
    let check = normalized(check);
    let number = match split_check(&check) {
        Some((owner, number)) if owner == milestone => Some(number),
        Some(_) => {
            return Err(LificError::BadRequest(format!(
                "check {check} belongs to another milestone than {milestone}"
            )));
        }
        None => check.strip_prefix('C').unwrap_or(&check).parse().ok(),
    };
    let checks = milestones::checks::list_checks(conn, milestone_id)?;
    number
        .and_then(|number| checks.iter().find(|item| item.number == number))
        .map(|item| item.id)
        .ok_or_else(|| {
            let known: Vec<String> = checks.iter().map(|item| item.identifier.clone()).collect();
            LificError::NotFound(if known.is_empty() {
                format!("check {check} not found; {milestone} has no checks")
            } else {
                format!(
                    "check {check} not found; {milestone} has {}",
                    known.join(", ")
                )
            })
        })
}

/// Resolve issue identifiers to `(id, identifier)`, in the order given.
fn resolve_issues(
    conn: &rusqlite::Connection,
    identifiers: &[String],
) -> Result<Vec<(i64, String)>, LificError> {
    identifiers
        .iter()
        .map(|identifier| {
            let id = queries::resolve_identifier(conn, &normalized(identifier))?;
            Ok((id, queries::get_issue(conn, id)?.identifier))
        })
        .collect()
}

fn resolve_plans(
    conn: &rusqlite::Connection,
    identifiers: &[String],
) -> Result<Vec<(i64, String)>, LificError> {
    identifiers
        .iter()
        .map(|identifier| {
            let identifier = normalized(identifier);
            let id = queries::plans::resolve_plan_identifier(conn, &identifier)?;
            Ok((id, identifier))
        })
        .collect()
}

fn resolve_features(
    conn: &rusqlite::Connection,
    identifiers: &[String],
) -> Result<Vec<(i64, String)>, LificError> {
    identifiers
        .iter()
        .map(|identifier| {
            let identifier = normalized(identifier);
            let id = features::resolve_feature_identifier(conn, &identifier)?;
            Ok((id, identifier))
        })
        .collect()
}

/// `""` clears an optional field; anything else sets it.
fn tristate(value: Option<&String>) -> Option<Option<String>> {
    value.map(|value| {
        let value = value.trim();
        (!value.is_empty()).then(|| value.to_string())
    })
}

fn list_or_empty(values: &Option<Vec<String>>) -> &[String] {
    values.as_deref().unwrap_or_default()
}

/// `YYYY-MM-DD HH:MM` from a stored timestamp.
fn minute(timestamp: &str) -> &str {
    timestamp.get(..16).unwrap_or(timestamp)
}

fn by_user(name: Option<&str>) -> String {
    name.map(|name| format!(" by @{name}")).unwrap_or_default()
}

/// Rename a numeric NotFound from the shared layer with the identifiers the
/// agent used.
fn not_linked(error: LificError, what: &str, to: &str) -> LificError {
    match error {
        LificError::NotFound(_) => LificError::NotFound(format!("{what} is not linked to {to}")),
        other => other,
    }
}

/// Drop blockers in projects the caller cannot read. Counts still include
/// them, as in REST.
fn hide_blockers(milestone: &mut models::Milestone, visible: Option<&HashSet<i64>>) {
    if let Some(visible) = visible {
        for issue in &mut milestone.issues {
            issue
                .blocked_by
                .retain(|blocker| visible.contains(&blocker.project_id));
        }
    }
}

fn scope_ids(milestone: &models::Milestone) -> BTreeSet<i64> {
    milestone.issues.iter().map(|issue| issue.id).collect()
}

fn identifiers_of(milestone: &models::Milestone, ids: &BTreeSet<i64>) -> Vec<String> {
    milestone
        .issues
        .iter()
        .filter(|issue| ids.contains(&issue.id))
        .map(|issue| issue.identifier.clone())
        .collect()
}

// ── Rendering ────────────────────────────────────────────────

fn plan_ref<'a>(
    context: Option<&'a IssueLinkContext>,
    identifier: &'a str,
    id: i64,
) -> Reference<'a> {
    reference_with_context(context, ReferenceKind::Plan(identifier, id))
}

fn feature_ref<'a>(context: Option<&'a IssueLinkContext>, identifier: &'a str) -> Reference<'a> {
    reference_with_context(context, ReferenceKind::Feature(identifier))
}

fn milestone_ref<'a>(context: Option<&'a IssueLinkContext>, identifier: &'a str) -> Reference<'a> {
    reference_with_context(
        context,
        ReferenceKind::Milestone(identifier, None, identifier),
    )
}

/// A check's full identifier, linked to its Milestone opened at the check.
fn check_ref<'a>(
    context: Option<&'a IssueLinkContext>,
    milestone: &'a models::Milestone,
    check: &'a models::MilestoneCheck,
) -> Reference<'a> {
    reference_with_context(
        context,
        ReferenceKind::Milestone(&milestone.identifier, Some(check.number), &check.identifier),
    )
}

fn write_feature_header(
    output: &mut String,
    context: Option<&IssueLinkContext>,
    feature: &models::Feature,
) -> fmt::Result {
    writeln!(
        output,
        "{} — {}",
        feature_ref(context, &feature.identifier),
        feature.title
    )?;
    write!(output, "Status: {}", feature.status)?;
    if let Some(emoji) = &feature.emoji {
        write!(output, " | Icon: {emoji}")?;
    }
    if let Some(module) = &feature.module_name {
        write!(output, " | Home module: {module}")?;
    }
    writeln!(
        output,
        " | {} issues ({} open) | {} plans",
        feature.issue_count, feature.open_issue_count, feature.plan_count
    )
}

fn write_feature(
    output: &mut String,
    context: Option<&IssueLinkContext>,
    feature: &models::Feature,
    in_milestones: &[models::Milestone],
) -> fmt::Result {
    write_feature_header(output, context, feature)?;
    if !in_milestones.is_empty() {
        let named: Vec<String> = in_milestones
            .iter()
            .map(|milestone| {
                format!(
                    "{} {} ({})",
                    milestone_ref(context, &milestone.identifier),
                    milestone.title,
                    milestone.status
                )
            })
            .collect();
        writeln!(output, "Milestones: {}", named.join(", "))?;
    }
    if !feature.description.trim().is_empty() {
        writeln!(output, "\n{}", feature.description.trim())?;
    }
    if !feature.issues.is_empty() {
        writeln!(output, "\nIssues:")?;
        for issue in &feature.issues {
            write!(
                output,
                "- {} | {} | {} | {}",
                issue_reference(context, &issue.identifier),
                issue.status,
                issue.priority,
                issue.title
            )?;
            match &issue.module_name {
                Some(module) => writeln!(output, " | module {module}")?,
                None => writeln!(output)?,
            }
        }
    }
    if !feature.plans.is_empty() {
        writeln!(output, "\nPlans:")?;
        for plan in &feature.plans {
            writeln!(
                output,
                "- {} | {} | {} ({}/{} done)",
                plan_ref(context, &plan.identifier, plan.id),
                plan.status,
                plan.title,
                plan.done_count,
                plan.step_count
            )?;
        }
    }
    Ok(())
}

/// One recorded check result, evidence included.
fn write_result(output: &mut String, result: &models::MilestoneCheckResult) -> fmt::Result {
    write!(
        output,
        "{}{} at {}",
        result.result,
        by_user(result.verified_by.as_deref()),
        minute(&result.recorded_at)
    )?;
    if !result.note.trim().is_empty() {
        write!(output, ": {}", result.note.trim())?;
    }
    if let Some(url) = &result.url {
        write!(output, " | evidence {url}")?;
    }
    if let Some(file) = &result.attachment {
        write!(
            output,
            " | attachment {} ({}): get_attachment(attachment_id={})",
            file.filename, file.mime, file.id
        )?;
    }
    Ok(())
}

/// Header, work and acceptance: what every milestone write answers with.
fn write_milestone_summary(
    output: &mut String,
    context: Option<&IssueLinkContext>,
    milestone: &models::Milestone,
) -> fmt::Result {
    writeln!(
        output,
        "{} — {}",
        milestone_ref(context, &milestone.identifier),
        milestone.title
    )?;
    match milestone.status.as_str() {
        "planned" => write!(output, "Status: planned, no baseline until activated")?,
        "active" => write!(
            output,
            "Status: active since {}{}",
            minute(milestone.activated_at.as_deref().unwrap_or("?")),
            by_user(milestone.activated_by.as_deref())
        )?,
        status => write!(
            output,
            "Status: {status} {}{}, figures final",
            minute(milestone.closed_at.as_deref().unwrap_or("?")),
            by_user(milestone.closed_by.as_deref())
        )?,
    }
    if let Some(start) = &milestone.start_date {
        write!(output, " | start {start}")?;
    }
    if let Some(target) = &milestone.target_date {
        write!(output, " | target {target}")?;
    }
    writeln!(output)?;
    if !milestone.goal.trim().is_empty() {
        writeln!(output, "Goal: {}", milestone.goal.trim())?;
    }
    let figures = &milestone.figures;
    write!(
        output,
        "Work: {} in scope: {} done, {} open ({} blocked), {} cancelled.",
        figures.scope, figures.delivered, figures.open, figures.blocked, figures.cancelled
    )?;
    if let Some(baseline) = figures.baseline {
        write!(
            output,
            " Baseline {baseline}: +{} added, -{} removed (not delivered), {} delivered.",
            figures.added, figures.removed, figures.baseline_delivered
        )?;
    }
    writeln!(output)?;
    let checks = &milestone.check_summary;
    if checks.total > 0 {
        write!(
            output,
            "Acceptance: {} checks ({} required): {} passed, {} failed, {} pending.",
            checks.total, checks.required, checks.passed, checks.failed, checks.pending
        )?;
        if checks.blocking > 0 {
            write!(
                output,
                " {} required not passed, so it stays open.",
                checks.blocking
            )?;
        }
        writeln!(output)?;
    }
    if milestone.can_complete {
        writeln!(
            output,
            "Nothing blocks completion. Completing is explicit: manage_milestone(action='complete')."
        )?;
    }
    Ok(())
}

fn write_milestone(
    output: &mut String,
    context: Option<&IssueLinkContext>,
    milestone: &models::Milestone,
) -> fmt::Result {
    write_milestone_summary(output, context, milestone)?;
    if !milestone.checks.is_empty() {
        writeln!(output, "\nChecks:")?;
        for check in &milestone.checks {
            write!(
                output,
                "- {} {}{}: ",
                check_ref(context, milestone, check),
                check.title,
                if check.required { "" } else { " (optional)" }
            )?;
            match check.history.first() {
                Some(latest) => write_result(output, latest)?,
                None => output.write_str("pending, nothing recorded")?,
            }
            if check.history.len() > 1 {
                write!(output, " ({} earlier)", check.history.len() - 1)?;
            }
            writeln!(output)?;
        }
    }
    if !milestone.issues.is_empty() {
        writeln!(output, "\nIssues:")?;
        for issue in &milestone.issues {
            write!(
                output,
                "- {} | {} | {} | {}",
                issue_reference(context, &issue.identifier),
                issue.status,
                issue.priority,
                issue.title
            )?;
            if milestone.activated_at.is_some() {
                output.write_str(if issue.in_baseline {
                    " | baseline"
                } else {
                    " | added"
                })?;
            }
            let sources: Vec<&str> = issue
                .sources
                .iter()
                .map(|source| match source.kind.as_str() {
                    "direct" => "direct",
                    _ => source.identifier.as_str(),
                })
                .collect();
            write!(output, " | via {}", sources.join(", "))?;
            if !issue.blocked_by.is_empty() {
                let blockers: Vec<String> = issue
                    .blocked_by
                    .iter()
                    .map(|blocker| {
                        format!(
                            "{} ({})",
                            issue_reference(context, &blocker.identifier),
                            blocker.status
                        )
                    })
                    .collect();
                write!(output, " | blocked by {}", blockers.join(", "))?;
            }
            writeln!(output)?;
        }
    }
    if !milestone.removed.is_empty() {
        writeln!(
            output,
            "\nRemoved since activation (never counted as delivered):"
        )?;
        for issue in &milestone.removed {
            writeln!(
                output,
                "- {} {} (was {}, now {})",
                issue.identifier,
                issue.title,
                issue.baseline_status,
                issue.status.as_deref().unwrap_or("outside this project")
            )?;
        }
    }
    if !milestone.plans.is_empty() {
        writeln!(output, "\nPlans:")?;
        for plan in &milestone.plans {
            writeln!(
                output,
                "- {} | {} | {} ({}/{} done), {} issues chosen",
                plan_ref(context, &plan.identifier, plan.id),
                plan.status,
                plan.title,
                plan.done_count,
                plan.step_count,
                plan.chosen_count
            )?;
        }
    }
    if !milestone.features.is_empty() {
        writeln!(output, "\nFeatures:")?;
        for feature in &milestone.features {
            writeln!(
                output,
                "- {} {}, {} issues chosen",
                feature_ref(context, &feature.identifier),
                feature.title,
                feature.chosen_count
            )?;
        }
    }
    Ok(())
}

fn write_check(
    output: &mut String,
    context: Option<&IssueLinkContext>,
    milestone: &models::Milestone,
    check: &models::MilestoneCheck,
) -> fmt::Result {
    writeln!(
        output,
        "{} — {}",
        check_ref(context, milestone, check),
        check.title
    )?;
    writeln!(
        output,
        "Milestone: {} {} ({}) | {} | current: {}",
        milestone_ref(context, &milestone.identifier),
        milestone.title,
        milestone.status,
        if check.required {
            "required"
        } else {
            "optional"
        },
        check.result
    )?;
    if !check.description.trim().is_empty() {
        writeln!(output, "\n{}", check.description.trim())?;
    }
    if check.history.is_empty() {
        return writeln!(output, "\nNo result recorded yet.");
    }
    writeln!(output, "\nHistory, newest first:")?;
    for result in &check.history {
        output.write_str("- ")?;
        write_result(output, result)?;
        writeln!(output, " (via {})", result.transport)?;
    }
    Ok(())
}

fn write_preview(output: &mut String, preview: &models::MilestonePlanPreview) -> fmt::Result {
    writeln!(
        output,
        "\n{} {} ({}){}:",
        preview.identifier,
        preview.title,
        preview.status,
        if preview.linked {
            ", already linked"
        } else {
            ""
        }
    )?;
    if preview.issues.is_empty() {
        return writeln!(output, "No step points at an issue.");
    }
    for candidate in &preview.issues {
        write!(
            output,
            "- {} | {} | {} | step #{} {}",
            candidate.identifier,
            candidate.status,
            candidate.title,
            candidate.step_id,
            candidate.step_title
        )?;
        if !candidate.eligible {
            write!(
                output,
                " | not eligible: {}",
                candidate.reason.as_deref().unwrap_or("unavailable")
            )?;
        } else if candidate.in_scope {
            output.write_str(" | already in scope")?;
        }
        writeln!(output)?;
    }
    Ok(())
}

/// What `get_issue` adds for an issue that belongs to a Feature or is in a
/// Milestone's scope. `None` for every other issue, which is most of them.
pub(super) fn issue_tracking_line(
    conn: &rusqlite::Connection,
    issue_id: i64,
) -> Result<Option<String>, LificError> {
    let in_features = features::list_features(
        conn,
        &models::ListFeaturesQuery {
            issue_id: Some(issue_id),
            ..Default::default()
        },
    )?;
    let in_milestones = milestones::list_milestones(
        conn,
        &models::ListMilestonesQuery {
            issue_id: Some(issue_id),
            ..Default::default()
        },
    )?;
    if in_features.is_empty() && in_milestones.is_empty() {
        return Ok(None);
    }
    let mut parts = Vec::new();
    if !in_features.is_empty() {
        let named: Vec<String> = in_features
            .iter()
            .map(|feature| format!("{} {}", feature.identifier, feature.title))
            .collect();
        parts.push(format!("Features: {}", named.join(", ")));
    }
    if !in_milestones.is_empty() {
        let named: Vec<String> = in_milestones
            .iter()
            .map(|milestone| {
                format!(
                    "{} {} ({})",
                    milestone.identifier, milestone.title, milestone.status
                )
            })
            .collect();
        parts.push(format!("Milestones: {}", named.join(", ")));
    }
    Ok(Some(parts.join(" | ")))
}

/// One list row per Feature or Milestone for `list_resources`.
impl LificMcp {
    pub(super) fn list_features_or_milestones(
        &self,
        kind: &str,
        input: &ListResourcesInput,
        log: &mut ReadLog,
    ) -> Result<(String, Vec<outputs::ResourceRow>), String> {
        let proj = self.project_or_bound(input.project.as_deref())?;
        let pid = resolve_project(&*self.read_conn()?, proj)?;
        require_read_mcp(&self.db, pid)?;
        log.scope(Some(pid));
        let rows: Vec<(String, String, String, String)> = if kind == "feature" {
            self.read(|conn| {
                features::list_features(
                    conn,
                    &models::ListFeaturesQuery {
                        project_id: Some(pid),
                        status: input.status.clone(),
                        limit: input.limit,
                        offset: input.offset,
                        ..Default::default()
                    },
                )
            })?
            .into_iter()
            .map(|feature| {
                let mut detail = format!(
                    "{} issues ({} open), {} plans",
                    feature.issue_count, feature.open_issue_count, feature.plan_count
                );
                if let Some(module) = feature.module_name {
                    let _ = write!(detail, ", home module {module}");
                }
                if let Some(emoji) = feature.emoji {
                    let _ = write!(detail, ", icon {emoji}");
                }
                (feature.identifier, feature.status, feature.title, detail)
            })
            .collect()
        } else {
            self.read(|conn| {
                milestones::list_milestones(
                    conn,
                    &models::ListMilestonesQuery {
                        project_id: Some(pid),
                        status: input.status.clone(),
                        limit: input.limit,
                        offset: input.offset,
                        ..Default::default()
                    },
                )
            })?
            .into_iter()
            .map(|milestone| {
                let mut detail = format!(
                    "{}/{} done, {} open",
                    milestone.figures.delivered, milestone.figures.scope, milestone.figures.open
                );
                if milestone.check_summary.blocking > 0 {
                    let _ = write!(
                        detail,
                        ", {} required checks not passed",
                        milestone.check_summary.blocking
                    );
                }
                if let Some(target) = &milestone.target_date {
                    let _ = write!(detail, ", target {target}");
                }
                (
                    milestone.identifier,
                    milestone.status,
                    milestone.title,
                    detail,
                )
            })
            .collect()
        };
        if rows.is_empty() {
            return Ok((format!("No {kind}s found."), Vec::new()));
        }
        let items = rows
            .iter()
            .map(|(identifier, status, title, _)| outputs::ResourceRow {
                identifier: Some(identifier.clone()),
                title: Some(title.clone()),
                status: Some(status.clone()),
                ..Default::default()
            })
            .collect();
        let text = render_response(|output| {
            writeln!(output, "{} {kind}s:", rows.len())?;
            rows.iter()
                .try_for_each(|(identifier, status, title, detail)| {
                    writeln!(output, "- {identifier} | {status} | {title} | {detail}")
                })
        });
        Ok((text, items))
    }

    /// `delete(resource_type='feature' | 'milestone')`.
    pub(super) fn delete_feature_or_milestone(
        &self,
        kind: &str,
        input: &DeleteInput,
    ) -> Result<String, String> {
        let identifier = normalized(&input.identifier);
        let (id, project_id) = self.read(|conn| {
            if kind == "feature" {
                let id = features::resolve_feature_identifier(conn, &identifier)?;
                Ok((id, features::feature_project_id(conn, id)?))
            } else {
                let id = milestones::resolve_milestone_identifier(conn, &identifier)?;
                Ok((id, milestones::milestone_project_id(conn, id)?))
            }
        })?;
        require_role_mcp(&self.db, project_id, models::Role::Maintainer)?;
        resource_fields::check_delete_project(&*self.read_conn()?, input, Some(project_id))?;
        self.write(|conn| {
            if kind == "feature" {
                features::delete_feature(conn, id)
            } else {
                milestones::delete_milestone(conn, id)
            }
        })?;
        self.emit(crate::realtime::RealtimeEvent::ProjectUpdated { project_id });
        Ok(format!(
            "Deleted {kind} {identifier}. Its issues and plans are unchanged."
        ))
    }
}

// ── Tools ────────────────────────────────────────────────────

#[tool_router(router = planning_router, vis = "pub(crate)")]
impl LificMcp {
    #[tool(
        annotations(read_only_hint = true, open_world_hint = false),
        description = "Read a feature's current behavior, linked issues, plans and milestones."
    )]
    fn get_feature(&self, Parameters(input): Parameters<GetFeatureInput>) -> String {
        let mut log = ReadLog::new("get_feature");
        let result = self.get_feature_inner(input, &mut log);
        self.logged_read(log, result)
    }

    #[tool(
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        ),
        description = "Create or update a feature. Link or unlink same-project issues and plans without moving them. One-off fixes need only an issue."
    )]
    pub(super) fn manage_feature(
        &self,
        Parameters(input): Parameters<ManageFeatureInput>,
    ) -> String {
        self.manage_feature_inner(input)
            .unwrap_or_else(error_response)
    }

    #[tool(
        annotations(read_only_hint = true, open_world_hint = false),
        description = "Read a milestone's goal, scope changes, blockers, acceptance checks and evidence."
    )]
    fn get_milestone(&self, Parameters(input): Parameters<GetMilestoneInput>) -> String {
        let mut log = ReadLog::new("get_milestone");
        let result = self.get_milestone_inner(input, &mut log);
        self.logged_read(log, result)
    }

    #[tool(
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        ),
        description = "Manage an agreed milestone, its project scope and checks. Only create goals set by the user or project. activate records starting scope; complete is explicit and requires an active milestone and passing required checks."
    )]
    pub(super) fn manage_milestone(
        &self,
        Parameters(input): Parameters<ManageMilestoneInput>,
    ) -> String {
        self.manage_milestone_inner(input)
            .unwrap_or_else(error_response)
    }
}

impl LificMcp {
    fn get_feature_inner(
        &self,
        input: GetFeatureInput,
        log: &mut ReadLog,
    ) -> Result<String, String> {
        let identifier = normalized(&input.identifier);
        let id = self.read(|conn| features::resolve_feature_identifier(conn, &identifier))?;
        let project_id = self.read(|conn| features::feature_project_id(conn, id))?;
        require_read_mcp(&self.db, project_id)?;
        let (feature, in_milestones) = self.read(|conn| {
            Ok((
                features::get_feature(conn, id)?,
                milestones::list_milestones(
                    conn,
                    &models::ListMilestonesQuery {
                        feature_id: Some(id),
                        ..Default::default()
                    },
                )?,
            ))
        })?;
        log.entity(
            Some(project_id),
            "feature",
            feature.id,
            feature.identifier.as_str(),
        );
        let context = current_issue_link_context();
        Ok(render_response(|output| {
            write_feature(output, context.as_deref(), &feature, &in_milestones)
        }))
    }

    fn manage_feature_inner(&self, input: ManageFeatureInput) -> Result<String, String> {
        let action = input.action.trim().to_ascii_lowercase();
        let input = input.without_blanks();
        check_action(&action, FEATURE_ACTIONS, &feature_fields(&action, &input))?;
        let context = current_issue_link_context();
        let issues = list_or_empty(&input.issues);
        let plans = list_or_empty(&input.plans);
        let render = |note: &str, feature: &models::Feature| {
            render_response(|output| {
                writeln!(output, "{note}")?;
                write_feature_header(output, context.as_deref(), feature)
            })
        };

        if action == "create" {
            let title = input
                .title
                .as_deref()
                .map(str::trim)
                .filter(|title| !title.is_empty())
                .ok_or("title is required to create a feature")?;
            let pid = resolve_project(
                &*self.read_conn()?,
                self.project_or_bound(input.project.as_deref())?,
            )?;
            require_role_mcp(&self.db, pid, models::Role::Maintainer)?;
            let op_key = self.op_key(
                "mcp.create_feature",
                input.op_key.as_deref(),
                &(pid, &input),
            )?;
            if let Some(replayed) = self.replay(op_key.as_ref())? {
                return Ok(replayed);
            }
            let written = self.transaction(|conn| {
                let actor = sync_link_actor_conn(conn, Some(pid), models::Role::Maintainer)?;
                if let Some(stored) = queries::op_keys::replay_opt(conn, op_key.as_ref())? {
                    return Ok(Written::Replayed(stored));
                }
                let module_id = match input.module.as_deref().map(str::trim) {
                    Some(name) if !name.is_empty() => Some(names::module_id(conn, pid, name)?),
                    _ => None,
                };
                let feature = features::create_feature_as(
                    conn,
                    &models::CreateFeature {
                        project_id: pid,
                        title: title.to_string(),
                        emoji: emoji_for_create(&input.emoji),
                        description: input.description.clone().unwrap_or_default(),
                        module_id,
                        issue_ids: resolve_issues(conn, issues)?
                            .into_iter()
                            .map(|(id, _)| id)
                            .collect(),
                        plan_ids: resolve_plans(conn, plans)?
                            .into_iter()
                            .map(|(id, _)| id)
                            .collect(),
                    },
                    actor,
                )?;
                let rendered = render(&format!("Created {}", feature.identifier), &feature);
                queries::op_keys::record_opt(conn, op_key.as_ref(), || Ok(rendered.clone()))?;
                Ok(Written::Fresh((feature, rendered)))
            })?;
            let (feature, rendered) = match written {
                Written::Fresh(fresh) => fresh,
                Written::Replayed(stored) => return Ok(replay_text(op_key.as_ref(), stored)),
            };
            self.emit(crate::realtime::RealtimeEvent::ProjectUpdated {
                project_id: feature.project_id,
            });
            for issue in &feature.issues {
                self.emit(crate::realtime::RealtimeEvent::IssueUpdated {
                    project_id: feature.project_id,
                    issue_id: issue.id,
                });
            }
            return Ok(rendered);
        }

        let identifier = normalized(
            input
                .identifier
                .as_deref()
                .ok_or_else(|| format!("identifier is required to {action} a feature"))?,
        );
        let (id, project_id) = self.read(|conn| {
            let id = features::resolve_feature_identifier(conn, &identifier)?;
            Ok((id, features::feature_project_id(conn, id)?))
        })?;
        require_role_mcp(&self.db, project_id, models::Role::Maintainer)?;
        check_project(&*self.read_conn()?, &input.project, project_id, &identifier)?;
        let (note, feature, touched) = match action.as_str() {
            "update" => {
                let update = self.read(|conn| {
                    Ok(models::UpdateFeature {
                        title: input.title.clone(),
                        emoji: emoji_for_update(&input.emoji),
                        description: input.description.clone(),
                        status: input.status.clone(),
                        module_id: match input.module.as_deref().map(str::trim) {
                            None => None,
                            Some("") => Some(None),
                            Some(name) => Some(Some(names::module_id(conn, project_id, name)?)),
                        },
                    })
                })?;
                if update.title.is_none()
                    && update.emoji.is_none()
                    && update.description.is_none()
                    && update.status.is_none()
                    && update.module_id.is_none()
                {
                    return Err(
                        "Nothing to update: pass title, emoji, description, status or module."
                            .into(),
                    );
                }
                let feature = self.transaction(|conn| {
                    let actor =
                        sync_link_actor_conn(conn, Some(project_id), models::Role::Maintainer)?;
                    features::update_feature_as(conn, id, &update, actor)
                })?;
                (format!("Updated {identifier}"), feature, Vec::new())
            }
            "link" | "unlink" => {
                if issues.is_empty() && plans.is_empty() {
                    return Err(format!("{action} needs issues or plans"));
                }
                let link = action == "link";
                let (changes, feature, touched) = self.transaction(|conn| {
                    let mut changes = Vec::new();
                    let mut unchanged = Vec::new();
                    let mut touched = Vec::new();
                    for (issue_id, issue) in resolve_issues(conn, issues)? {
                        let changed = if link {
                            features::link_issue(conn, id, issue_id)?
                        } else {
                            features::unlink_issue(conn, id, issue_id)
                                .map_err(|error| not_linked(error, &issue, &identifier))?;
                            true
                        };
                        if changed {
                            touched.push(issue_id);
                            changes.push(issue);
                        } else {
                            unchanged.push(issue);
                        }
                    }
                    for (plan_id, plan) in resolve_plans(conn, plans)? {
                        let changed = if link {
                            features::link_plan(conn, id, plan_id)?
                        } else {
                            features::unlink_plan(conn, id, plan_id)
                                .map_err(|error| not_linked(error, &plan, &identifier))?;
                            true
                        };
                        if changed {
                            changes.push(plan);
                        } else {
                            unchanged.push(plan);
                        }
                    }
                    let mut note = if changes.is_empty() {
                        "Nothing changed".to_string()
                    } else if link {
                        format!("Linked {} to {identifier}", changes.join(", "))
                    } else {
                        format!("Unlinked {} from {identifier}", changes.join(", "))
                    };
                    if !unchanged.is_empty() {
                        let _ = write!(note, "; already linked: {}", unchanged.join(", "));
                    }
                    Ok((note, features::get_feature(conn, id)?, touched))
                })?;
                (changes, feature, touched)
            }
            _ => unreachable!("actions are checked first"),
        };
        self.emit(crate::realtime::RealtimeEvent::ProjectUpdated { project_id });
        for issue_id in touched {
            self.emit(crate::realtime::RealtimeEvent::IssueUpdated {
                project_id,
                issue_id,
            });
        }
        Ok(render(&note, &feature))
    }

    fn get_milestone_inner(
        &self,
        input: GetMilestoneInput,
        log: &mut ReadLog,
    ) -> Result<String, String> {
        let identifier = normalized(&input.identifier);
        let (milestone_identifier, check_number) = match split_check(&identifier) {
            Some((milestone, number)) => (milestone.to_string(), Some(number)),
            None => (identifier.clone(), None),
        };
        let id = self
            .read(|conn| milestones::resolve_milestone_identifier(conn, &milestone_identifier))?;
        let project_id = self.read(|conn| milestones::milestone_project_id(conn, id))?;
        require_read_mcp(&self.db, project_id)?;
        let mut milestone = self.read(|conn| milestones::get_milestone(conn, id))?;
        hide_blockers(&mut milestone, visible_project_ids_mcp(&self.db)?.as_ref());
        log.entity(
            Some(project_id),
            "milestone",
            milestone.id,
            milestone.identifier.as_str(),
        );
        if let Some(number) = check_number {
            let check = milestone
                .checks
                .iter()
                .find(|check| check.number == number)
                .ok_or_else(|| format!("Not found: check {identifier} not found"))?;
            let context = current_issue_link_context();
            return Ok(render_response(|output| {
                write_check(output, context.as_deref(), &milestone, check)
            }));
        }
        let preview = match input.plan.as_deref() {
            Some(plan) => {
                let plan = normalized(plan);
                Some(self.read(|conn| {
                    let plan_id = queries::plans::resolve_plan_identifier(conn, &plan)?;
                    milestones::plan_preview(conn, id, plan_id)
                })?)
            }
            None => None,
        };
        let context = current_issue_link_context();
        Ok(render_response(|output| {
            write_milestone(output, context.as_deref(), &milestone)?;
            match &preview {
                Some(preview) => write_preview(output, preview),
                None => Ok(()),
            }
        }))
    }

    fn manage_milestone_inner(&self, input: ManageMilestoneInput) -> Result<String, String> {
        let action = input.action.trim().to_ascii_lowercase();
        let input = input.without_blanks();
        check_action(&action, MILESTONE_ACTIONS, &milestone_fields(&input)).map_err(|error| {
            // Only checks have a description, so say where a milestone's goes.
            if matches!(action.as_str(), "create" | "update") && sent_text(&input.description) {
                format!("{error} A milestone's own text goes in goal.")
            } else {
                error
            }
        })?;
        let actor = super::super::current_identity(&self.db).map(|identity| identity.user.id);
        let visible = visible_project_ids_mcp(&self.db)?;

        let (target, operation) = match action.as_str() {
            "create" => {
                let pid = resolve_project(
                    &*self.read_conn()?,
                    self.project_or_bound(input.project.as_deref())?,
                )?;
                (None, (pid, "mcp.create_milestone"))
            }
            _ => {
                let identifier =
                    normalized(input.identifier.as_deref().ok_or_else(|| {
                        format!("identifier is required to {action} a milestone")
                    })?);
                let (id, pid) = self.read(|conn| {
                    let id = milestones::resolve_milestone_identifier(conn, &identifier)?;
                    Ok((id, milestones::milestone_project_id(conn, id)?))
                })?;
                let operation = match action.as_str() {
                    "activate" => "mcp.activate_milestone",
                    "complete" => "mcp.complete_milestone",
                    "cancel" => "mcp.cancel_milestone",
                    "record" => "mcp.record_milestone_check",
                    "add_check" => "mcp.add_milestone_check",
                    _ => "",
                };
                (Some((id, identifier)), (pid, operation))
            }
        };
        let (project_id, operation) = operation;
        require_role_mcp(&self.db, project_id, models::Role::Maintainer)?;
        if let Some((_, identifier)) = &target {
            check_project(&*self.read_conn()?, &input.project, project_id, identifier)?;
        }
        // Creates (the milestone's and a check's), status moves and results
        // honor op_key: a retry after a lost reply gets the first answer
        // instead of a second row or a 409. The remote proxy keys every call
        // to this tool and retries a lost one, so an unkeyed create here
        // would be written twice.
        let op_key = if operation.is_empty() {
            None
        } else {
            let scope = target.as_ref().map_or(project_id, |(id, _)| *id);
            self.op_key(operation, input.op_key.as_deref(), &(scope, &input))?
        };
        if let Some(replayed) = self.replay(op_key.as_ref())? {
            return Ok(replayed);
        }

        let context = current_issue_link_context();
        let written = self.transaction(|conn| {
            if let Some(stored) = queries::op_keys::replay_opt(conn, op_key.as_ref())? {
                return Ok(Written::Replayed(stored));
            }
            let (id, notes, touched) = match &target {
                None => create_milestone(conn, project_id, &input)?,
                Some((id, identifier)) => {
                    let (notes, touched) =
                        apply_milestone_action(conn, &action, *id, identifier, &input, actor)?;
                    (*id, notes, touched)
                }
            };
            let mut milestone = milestones::get_milestone(conn, id)?;
            hide_blockers(&mut milestone, visible.as_ref());
            let rendered = render_response(|output| {
                for note in &notes {
                    writeln!(output, "{note}")?;
                }
                write_milestone_summary(output, context.as_deref(), &milestone)
            });
            queries::op_keys::record_opt(conn, op_key.as_ref(), || Ok(rendered.clone()))?;
            Ok(Written::Fresh((rendered, touched)))
        })?;
        let (rendered, touched) = match written {
            Written::Fresh(fresh) => fresh,
            Written::Replayed(stored) => return Ok(replay_text(op_key.as_ref(), stored)),
        };
        self.emit(crate::realtime::RealtimeEvent::ProjectUpdated { project_id });
        for issue_id in touched {
            self.emit(crate::realtime::RealtimeEvent::IssueUpdated {
                project_id,
                issue_id,
            });
        }
        Ok(rendered)
    }
}

fn require_text<'a>(value: Option<&'a String>, what: &str) -> Result<&'a str, LificError> {
    value
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| LificError::BadRequest(format!("{what} is required")))
}

/// Create a milestone, then add its first scope through the same path as
/// `action='add'`, so `choose` means the same thing in both.
fn create_milestone(
    conn: &rusqlite::Connection,
    project_id: i64,
    input: &ManageMilestoneInput,
) -> Result<(i64, Vec<String>, Vec<i64>), LificError> {
    let title = require_text(input.title.as_ref(), "title")?;
    let milestone = milestones::create_milestone(
        conn,
        &models::CreateMilestone {
            project_id,
            title: title.to_string(),
            goal: input.goal.clone().unwrap_or_default(),
            start_date: tristate(input.start_date.as_ref()).flatten(),
            target_date: tristate(input.target_date.as_ref()).flatten(),
            issue_ids: Vec::new(),
            plan_ids: Vec::new(),
            feature_ids: Vec::new(),
            checks: Vec::new(),
        },
    )?;
    let mut notes = vec![format!(
        "Created {} (planned). Activate it to record the starting scope.",
        milestone.identifier
    )];
    let mut touched = Vec::new();
    let has_scope = !list_or_empty(&input.issues).is_empty()
        || !list_or_empty(&input.plans).is_empty()
        || !list_or_empty(&input.features).is_empty()
        || sent_list(&input.choose);
    if has_scope {
        let (more, issues) = add_scope(conn, milestone.id, &milestone.identifier, input)?;
        notes.extend(more);
        touched = issues;
    }
    Ok((milestone.id, notes, touched))
}

/// Add issues, plans and features. Answers with what entered scope, so the
/// chosen work is visible right after a plan is added.
fn add_scope(
    conn: &rusqlite::Connection,
    id: i64,
    identifier: &str,
    input: &ManageMilestoneInput,
) -> Result<(Vec<String>, Vec<i64>), LificError> {
    let issues = resolve_issues(conn, list_or_empty(&input.issues))?;
    let plans = resolve_plans(conn, list_or_empty(&input.plans))?;
    let features_to_add = resolve_features(conn, list_or_empty(&input.features))?;
    if issues.is_empty()
        && plans.is_empty()
        && features_to_add.is_empty()
        && !sent_list(&input.choose)
    {
        return Err(LificError::BadRequest(
            "add needs issues, plans or features".into(),
        ));
    }
    let chosen = match &input.choose {
        Some(choose) if plans.len() + features_to_add.len() == 1 => Some(
            resolve_issues(conn, choose)?
                .into_iter()
                .map(|(id, _)| id)
                .collect::<Vec<_>>(),
        ),
        Some(_) => {
            return Err(LificError::BadRequest(
                "choose applies to exactly one plan or feature; add the others in separate calls"
                    .into(),
            ));
        }
        None => None,
    };
    let before = scope_ids(&milestones::get_milestone(conn, id)?);
    let mut direct = BTreeSet::new();
    let mut notes = Vec::new();
    for (issue_id, _) in &issues {
        milestones::add_issue(conn, id, *issue_id)?;
        direct.insert(*issue_id);
    }
    for (plan_id, plan) in &plans {
        let preview = milestones::plan_preview(conn, id, *plan_id)?;
        let skipped: Vec<String> = preview
            .issues
            .iter()
            .filter(|candidate| !candidate.eligible)
            .map(|candidate| {
                format!(
                    "{} ({})",
                    candidate.identifier,
                    candidate.reason.as_deref().unwrap_or("not eligible")
                )
            })
            .collect();
        let changed = milestones::add_plan(conn, id, *plan_id, chosen.as_deref())?;
        let mut note = if changed || !preview.linked {
            format!("Linked {plan}")
        } else {
            format!("{plan} was already linked; its later steps stay out unless chosen")
        };
        if !skipped.is_empty() {
            let _ = write!(note, "; left out {}", skipped.join(", "));
        }
        notes.push(note);
    }
    for (feature_id, feature) in &features_to_add {
        let picks = chosen.clone().unwrap_or_default();
        milestones::add_feature(conn, id, *feature_id, &picks)?;
        notes.push(if picks.is_empty() {
            format!("Linked {feature}; none of its issues were added")
        } else {
            format!("Linked {feature}")
        });
    }
    let after = milestones::get_milestone(conn, id)?;
    let added: BTreeSet<i64> = scope_ids(&after).difference(&before).copied().collect();
    notes.push(if added.is_empty() {
        format!("Scope of {identifier} unchanged: everything named was already in it")
    } else {
        format!(
            "Added to {identifier}: {}",
            identifiers_of(&after, &added).join(", ")
        )
    });
    Ok((notes, direct.into_iter().collect()))
}

fn apply_milestone_action(
    conn: &rusqlite::Connection,
    action: &str,
    id: i64,
    identifier: &str,
    input: &ManageMilestoneInput,
    actor: Option<i64>,
) -> Result<(Vec<String>, Vec<i64>), LificError> {
    let check_id = || {
        let check = require_text(input.check.as_ref(), "check")?;
        resolve_check(conn, id, identifier, check)
    };
    let check_identifier =
        |check_id: i64| milestones::checks::get_check(conn, id, check_id).map(|c| c.identifier);
    Ok(match action {
        "update" => {
            let update = models::UpdateMilestone {
                title: input.title.clone(),
                goal: input.goal.clone(),
                start_date: tristate(input.start_date.as_ref()),
                target_date: tristate(input.target_date.as_ref()),
            };
            if update.title.is_none()
                && update.goal.is_none()
                && update.start_date.is_none()
                && update.target_date.is_none()
            {
                return Err(LificError::BadRequest(
                    "Nothing to update: pass title, goal, start_date or target_date".into(),
                ));
            }
            milestones::update_milestone(conn, id, &update)?;
            (vec![format!("Updated {identifier}")], Vec::new())
        }
        "add" => add_scope(conn, id, identifier, input)?,
        "remove" => {
            let issues = resolve_issues(conn, list_or_empty(&input.issues))?;
            let plans = resolve_plans(conn, list_or_empty(&input.plans))?;
            let features_to_remove = resolve_features(conn, list_or_empty(&input.features))?;
            if issues.is_empty() && plans.is_empty() && features_to_remove.is_empty() {
                return Err(LificError::BadRequest(
                    "remove needs issues, plans or features".into(),
                ));
            }
            let before_milestone = milestones::get_milestone(conn, id)?;
            let before = scope_ids(&before_milestone);
            let mut unlinked = Vec::new();
            for (issue_id, issue) in &issues {
                milestones::remove_issue(conn, id, *issue_id).map_err(|error| match error {
                    LificError::NotFound(_) => {
                        LificError::NotFound(format!("{issue} is not in {identifier}"))
                    }
                    other => other,
                })?;
            }
            for (plan_id, plan) in &plans {
                milestones::remove_plan(conn, id, *plan_id)
                    .map_err(|error| not_linked(error, plan, identifier))?;
                unlinked.push(plan.clone());
            }
            for (feature_id, feature) in &features_to_remove {
                milestones::remove_feature(conn, id, *feature_id)
                    .map_err(|error| not_linked(error, feature, identifier))?;
                unlinked.push(feature.clone());
            }
            let after = scope_ids(&milestones::get_milestone(conn, id)?);
            let removed: BTreeSet<i64> = before.difference(&after).copied().collect();
            let mut notes = Vec::new();
            if !unlinked.is_empty() {
                notes.push(format!("Unlinked {}", unlinked.join(", ")));
            }
            notes.push(if removed.is_empty() {
                format!("Scope of {identifier} unchanged: another path still holds those issues")
            } else {
                format!(
                    "Removed from {identifier}: {}",
                    identifiers_of(&before_milestone, &removed).join(", ")
                )
            });
            (notes, issues.into_iter().map(|(id, _)| id).collect())
        }
        "activate" => {
            milestones::activate(conn, id, actor)?;
            (
                vec![format!(
                    "Activated {identifier}: its current scope is now the baseline."
                )],
                Vec::new(),
            )
        }
        "complete" => {
            milestones::complete(conn, id, actor)?;
            (
                vec![format!("Completed {identifier}; its figures are final.")],
                Vec::new(),
            )
        }
        "cancel" => {
            milestones::cancel(conn, id, actor)?;
            (
                vec![format!("Cancelled {identifier}; its figures are final.")],
                Vec::new(),
            )
        }
        "add_check" => {
            let title = require_text(input.title.as_ref(), "title (the check's)")?;
            let check_id = milestones::checks::create_check(
                conn,
                id,
                &models::CreateMilestoneCheck {
                    title: title.to_string(),
                    description: input.description.clone().unwrap_or_default(),
                    required: input.required.unwrap_or(true),
                },
            )?;
            (
                vec![format!("Added check {}", check_identifier(check_id)?)],
                Vec::new(),
            )
        }
        "update_check" => {
            let check_id = check_id()?;
            let update = models::UpdateMilestoneCheck {
                title: input.title.clone(),
                description: input.description.clone(),
                required: input.required,
            };
            if update.title.is_none() && update.description.is_none() && update.required.is_none() {
                return Err(LificError::BadRequest(
                    "Nothing to update: pass title, description or required".into(),
                ));
            }
            milestones::checks::update_check(conn, id, check_id, &update)?;
            (
                vec![format!("Updated check {}", check_identifier(check_id)?)],
                Vec::new(),
            )
        }
        "delete_check" => {
            let check_id = check_id()?;
            let check = check_identifier(check_id)?;
            milestones::checks::delete_check(conn, id, check_id)?;
            (vec![format!("Deleted check {check}")], Vec::new())
        }
        "record" => {
            let check_id = check_id()?;
            let result = require_text(input.result.as_ref(), "result (passed, failed or pending)")?;
            milestones::checks::record_result(
                conn,
                id,
                check_id,
                &models::RecordMilestoneCheckResult {
                    result: result.to_ascii_lowercase(),
                    note: input.note.clone().unwrap_or_default(),
                    url: tristate(input.url.as_ref()).flatten(),
                    attachment_id: input.attachment_id,
                },
                actor,
            )?;
            (
                vec![format!(
                    "Recorded {} for {}",
                    result.to_ascii_lowercase(),
                    check_identifier(check_id)?
                )],
                Vec::new(),
            )
        }
        _ => unreachable!("actions are checked first"),
    })
}
