//! LIF-589: `manage_resource` and `delete` share one flat argument list across
//! several resource types, so a caller can send a field its call never reads.
//! These checks refuse one before anything is written, instead of reporting
//! success and dropping it.

use super::*;
use crate::mcp::arguments::unquote_if_wrapped;

/// The fields each `manage_resource` call applies. `None` for a type or action
/// the tool does not have, which the tool reports itself.
fn applied(resource_type: &str, action: &str) -> Option<&'static [&'static str]> {
    Some(match (resource_type, action) {
        ("project", "create") => &["name", "identifier", "description", "emoji", "conventions"],
        // `current_name` picks nothing here; `check_project_name` holds it to
        // the project that `project` picked.
        ("project", "update") => &[
            "project",
            "current_name",
            "name",
            "identifier",
            "description",
            "emoji",
            "conventions",
        ],
        ("module", "create") => &["project", "name", "description", "status", "emoji"],
        ("module", "update") => &[
            "project",
            "current_name",
            "name",
            "description",
            "status",
            "emoji",
        ],
        ("label", "create") => &["project", "name", "color"],
        ("label", "update") => &["project", "current_name", "name", "color"],
        ("folder", "create") => &["project", "name"],
        ("folder", "update") => &["project", "current_name", "name"],
        _ => return None,
    })
}

/// Some clients fill every parameter they don't use with an empty string.
fn is_blank(value: &str) -> bool {
    unquote_if_wrapped(value).unwrap_or(value).trim().is_empty()
}

fn sent(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|value| !is_blank(value))
}

fn same(a: Option<&str>, b: Option<&str>) -> bool {
    matches!((a, b), (Some(a), Some(b)) if a.eq_ignore_ascii_case(b))
}

/// Treat a blank value as not sent, so a client that fills in every parameter
/// cannot rename a record to nothing. An empty `description` or `emoji` stays:
/// that is how an update clears one.
pub(super) fn without_blanks(input: ManageResourceInput) -> ManageResourceInput {
    let kept = |value: Option<String>| value.filter(|value| !is_blank(value));
    ManageResourceInput {
        current_name: kept(input.current_name),
        project: kept(input.project),
        name: kept(input.name),
        identifier: kept(input.identifier),
        status: kept(input.status),
        color: kept(input.color),
        conventions: kept(input.conventions),
        ..input
    }
}

/// Refuse every field that means nothing for this resource type and action.
pub(super) fn refuse_foreign(input: &ManageResourceInput) -> Result<(), String> {
    // Destructured in full, so a new parameter cannot skip the check.
    let ManageResourceInput {
        resource_type,
        action,
        current_name,
        project,
        name,
        identifier,
        description,
        status,
        color,
        emoji,
        conventions,
    } = input;
    let Some(applied) = applied(resource_type, action) else {
        return Ok(());
    };
    // On a create, repeating the new record's own name or ID loses nothing.
    let current_name = sent(current_name).filter(|current| !same(Some(current), sent(name)));
    let project = sent(project).filter(|project| !same(Some(project), sent(identifier)));
    let foreign: Vec<String> = [
        ("current_name", current_name, "updates only"),
        ("project", project, "existing projects only"),
        ("name", sent(name), "every type"),
        ("identifier", sent(identifier), "projects only"),
        (
            "description",
            sent(description),
            "projects and modules only",
        ),
        ("status", sent(status), "modules only"),
        ("color", sent(color), "labels only"),
        ("emoji", sent(emoji), "projects and modules only"),
        ("conventions", sent(conventions), "projects only"),
    ]
    .into_iter()
    .filter(|(field, value, _)| value.is_some() && !applied.contains(field))
    .map(|(field, _, takes)| format!("{field} ({takes})"))
    .collect();
    if foreign.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{resource_type} {action} does not use {}. Nothing was saved. Retry with only: {}.",
        foreign.join(", "),
        applied.join(", ")
    ))
}

/// A project update is targeted by `project`. A `current_name` that names
/// something else usually means a module, label or folder update was sent with
/// the wrong type, and applying it would rename the project.
pub(super) fn check_project_name(
    project: &models::Project,
    current_name: &Option<String>,
) -> Result<(), String> {
    let Some(current) = sent(current_name) else {
        return Ok(());
    };
    let matches = |candidate: &str| {
        [&project.name, &project.identifier]
            .iter()
            .any(|known| known.to_lowercase() == candidate.trim().to_lowercase())
    };
    names::with_decoded_retry(current, |candidate| {
        matches(candidate)
            .then_some(())
            .ok_or_else(|| crate::error::LificError::NotFound(candidate.to_owned()))
    })
    .map_err(|_| {
        format!(
            "current_name '{current}' is not project {}, which is named '{}'. Nothing was saved. Leave current_name out to update the project, or set resource_type to module, label or folder.",
            project.identifier, project.name
        )
    })
}

/// `delete` finds everything but modules, labels and folders by identifier
/// alone. A `project` that disagrees with the record found means the caller
/// had another record in mind. `owner` is `None` for a workspace page.
pub(super) fn check_delete_project(
    conn: &rusqlite::Connection,
    input: &DeleteInput,
    owner: Option<i64>,
) -> Result<(), String> {
    let Some(project) = sent(&input.project) else {
        return Ok(());
    };
    let project = unquote_if_wrapped(project).unwrap_or(project);
    if Some(resolve_project(conn, project)?) == owner {
        return Ok(());
    }
    Err(format!(
        "{} {} is not in project {project}. Nothing was deleted. Check the identifier and resource_type, or leave project out.",
        input.resource_type, input.identifier
    ))
}
