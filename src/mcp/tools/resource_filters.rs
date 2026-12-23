//! LIF-588: `list_resources` takes one flat set of parameters for nine
//! resource types. A filter that means nothing for the requested type is
//! refused here, before anything is listed, because the full listing would
//! read as the filtered answer.
//!
//! Parameters that only order, page or decorate the rows are left alone:
//! `limit` and `offset` are documented as ignored where they do nothing.

use super::ListResourcesInput;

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

/// The input with blank strings read as omitted, or why its filters cannot
/// be applied to its `resource_type`.
pub(super) fn checked(mut input: ListResourcesInput) -> Result<ListResourcesInput, String> {
    for value in [
        &mut input.project,
        &mut input.folder,
        &mut input.label,
        &mut input.status,
        &mut input.order_by,
        &mut input.order,
    ] {
        if value.as_deref().is_some_and(|text| text.trim().is_empty()) {
            *value = None;
        }
    }

    let kind = input.resource_type.as_str();
    if !TYPES.contains(&kind) {
        return Err(unknown_type(kind));
    }

    let sent = |values: &Option<Vec<String>>| {
        values
            .iter()
            .flatten()
            .any(|value| !value.trim().is_empty())
    };
    let filters: [(&str, bool, &[&str]); 6] = [
        ("folder", input.folder.is_some(), &["page"]),
        ("label", input.label.is_some(), &["page"]),
        (
            "status",
            input.status.is_some(),
            &["page", "plan", "feature", "milestone"],
        ),
        ("members", sent(&input.members), &["project"]),
        ("roles", sent(&input.roles), &["project"]),
        ("statuses", sent(&input.statuses), &["project"]),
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
