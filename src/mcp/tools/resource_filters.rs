//! LIF-588: `list_resources` takes one flat set of parameters for nine
//! resource types. A filter that means nothing for the requested type is
//! refused here, before anything is listed, because the full listing would
//! read as the filtered answer.
//!
//! Parameters that only order, page or decorate the rows are left alone:
//! `limit` and `offset` are documented as ignored where they do nothing.

use super::ListResourcesInput;
use crate::mcp::arguments::{sent, sent_entries};

const TYPES: [&str; 9] = [
    "project",
    "module",
    "label",
    "folder",
    "page",
    "issue",
    "plan",
    "feature",
    "milestone",
];
const PAGE_STATUSES: [&str; 4] = ["draft", "active", "complete", "archived"];
const PLAN_STATUSES: [&str; 3] = ["active", "done", "archived"];

/// Read blank values as omitted. An empty `statuses` or `show_members` stays:
/// it is documented to print no counts, or no names.
fn without_blanks(input: ListResourcesInput) -> ListResourcesInput {
    let kept_empty = |values: Option<Vec<String>>| match values {
        Some(values) if values.is_empty() => Some(values),
        values => sent_entries(values),
    };
    ListResourcesInput {
        resource_type: input.resource_type,
        project: sent(input.project),
        folder: sent(input.folder),
        label: sent(input.label),
        status: sent(input.status),
        order_by: sent(input.order_by),
        order: sent(input.order),
        limit: input.limit.filter(|limit| *limit != 0),
        offset: input.offset,
        members: sent_entries(input.members),
        roles: sent_entries(input.roles),
        statuses: kept_empty(input.statuses),
        show_members: kept_empty(input.show_members),
        verbose: input.verbose,
    }
}

/// The input with blank values read as omitted, or why its filters cannot be
/// applied to its `resource_type`.
pub(super) fn checked(input: ListResourcesInput) -> Result<ListResourcesInput, String> {
    let input = without_blanks(input);

    let kind = input.resource_type.as_str();
    if !TYPES.contains(&kind) {
        return Err(unknown_type(kind));
    }

    let any = |values: &Option<Vec<String>>| values.iter().flatten().next().is_some();
    let filters: [(&str, bool, &[&str]); 6] = [
        ("folder", input.folder.is_some(), &["page"]),
        ("label", input.label.is_some(), &["page"]),
        (
            "status",
            input.status.is_some(),
            &["page", "plan", "feature", "milestone"],
        ),
        ("members", any(&input.members), &["project"]),
        ("roles", any(&input.roles), &["project"]),
        ("statuses", any(&input.statuses), &["project"]),
    ];
    for (name, is_sent, applies_to) in filters {
        if is_sent && !applies_to.contains(&kind) {
            return Err(inapplicable(name, kind, applies_to));
        }
    }

    if input.folder.is_some() && input.project.is_none() {
        return Err(
            "`folder` needs `project`: a folder belongs to one project, and page listings do not \
             use the repository binding. Pass `project` as well."
                .into(),
        );
    }

    // Features and milestones validate their own status words in their query.
    let statuses: &[&str] = match kind {
        "page" => &PAGE_STATUSES,
        "plan" => &PLAN_STATUSES,
        _ => &[],
    };
    if let Some(status) = input.status.as_deref()
        && !statuses.is_empty()
        && !statuses.contains(&status)
    {
        return Err(format!(
            "invalid {kind} status '{status}'. Use {}.",
            statuses.join(", ")
        ));
    }
    Ok(input)
}

pub(super) fn unknown_type(kind: &str) -> String {
    format!("Unknown type '{kind}'. Use one of: {}.", TYPES.join(", "))
}

fn inapplicable(name: &str, kind: &str, applies_to: &[&str]) -> String {
    let hint = match (kind, name) {
        ("issue", "folder") => "",
        ("issue", _) => " Use list_issues to filter issues.",
        ("module", "status") => " Leave it out: every module row shows its status.",
        _ => " Leave it out to list them all.",
    };
    format!(
        "`{name}` does not filter resource_type='{kind}'. It applies to: {}.{hint}",
        applies_to.join(", ")
    )
}
