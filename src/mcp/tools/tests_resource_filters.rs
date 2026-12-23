//! LIF-588: `list_resources` refuses a filter it would not apply, and still
//! accepts what clients send without meaning a filter.

use super::tests::{mcp, seed_issue, seed_project};
use super::*;
use rmcp::handler::server::wrapper::Parameters;
use serde_json::{Value, json};

fn list(m: &LificMcp, arguments: Value) -> StructuredReply {
    m.list_resources(Parameters(
        serde_json::from_value(arguments).expect("arguments deserialize"),
    ))
}

/// The error text of a refused call, which carries no structured result.
#[track_caller]
fn refused(m: &LificMcp, arguments: Value) -> String {
    let reply = list(m, arguments.clone());
    assert!(
        reply.text.starts_with("Error: "),
        "{arguments} was accepted: {}",
        reply.text
    );
    assert!(reply.structured.is_none(), "{arguments}: {reply:?}");
    reply.text
}

/// The number of rows a successful call returns.
#[track_caller]
fn rows(m: &LificMcp, arguments: Value) -> usize {
    let reply = list(m, arguments.clone());
    assert!(
        !reply.text.starts_with("Error"),
        "{arguments} was refused: {}",
        reply.text
    );
    let structured = reply.structured.as_ref().expect("structured result");
    structured["items"].as_array().expect("items").len()
}

fn seed(m: &LificMcp) {
    seed_project(m, "Filters", "FIL");
    seed_issue(m, "FIL", "An issue");
    for (resource_type, name) in [("module", "Core"), ("label", "bug"), ("folder", "Specs")] {
        let created = m.manage_resource(Parameters(ManageResourceInput {
            resource_type: resource_type.into(),
            action: "create".into(),
            project: Some("FIL".into()),
            name: Some(name.into()),
            ..Default::default()
        }));
        assert!(created.starts_with("Created"), "{created}");
    }
    let page = m.create_page(Parameters(CreatePageInput {
        project: Some("FIL".into()),
        title: "Spec page".into(),
        folder: Some("Specs".into()),
        labels: Some(vec!["bug".into()]),
        ..Default::default()
    }));
    assert!(page.starts_with("Created"), "{page}");
    let plan = m.create_plan(Parameters(CreatePlanInput {
        project: Some("FIL".into()),
        title: "A plan".into(),
        ..Default::default()
    }));
    assert!(plan.contains("FIL-PLAN-1"), "{plan}");
}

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

#[test]
fn a_filter_the_type_does_not_take_is_refused_and_names_the_types_that_do() {
    let (m, _guard) = mcp();
    seed(&m);
    let filters: [(&str, Value, &[&str]); 6] = [
        ("folder", json!("Specs"), &["page"]),
        ("label", json!("bug"), &["page"]),
        (
            "status",
            json!("active"),
            &["page", "plan", "feature", "milestone"],
        ),
        ("members", json!(["me"]), &["project"]),
        ("roles", json!(["lead"]), &["project"]),
        ("statuses", json!(["active"]), &["project"]),
    ];
    for (name, value, applies_to) in filters {
        for kind in TYPES {
            let arguments = json!({"resource_type": kind, "project": "FIL", name: value});
            if applies_to.contains(&kind) {
                rows(&m, arguments);
                continue;
            }
            let error = refused(&m, arguments);
            assert!(
                error.contains(&format!("`{name}` does not filter resource_type='{kind}'")),
                "{error}"
            );
            assert!(error.contains(&applies_to.join(", ")), "{error}");
        }
    }
    let error = refused(
        &m,
        json!({"resource_type": "module", "project": "FIL", "status": "paused"}),
    );
    assert!(
        error.contains("every module row shows its status"),
        "{error}"
    );
    let error = refused(
        &m,
        json!({"resource_type": "issue", "project": "FIL", "label": "bug"}),
    );
    assert!(error.contains("Use list_issues"), "{error}");
}

#[test]
fn a_page_folder_needs_a_project_even_in_a_bound_session() {
    let (m, _guard) = mcp();
    seed(&m);
    let bound = m.clone().with_bound_project(Some("FIL".into()));
    for session in [&m, &bound] {
        let error = refused(session, json!({"resource_type": "page", "folder": "Specs"}));
        assert!(error.contains("`folder` needs `project`"), "{error}");
    }
}

#[test]
fn an_invalid_status_or_type_names_the_valid_choices() {
    let (m, _guard) = mcp();
    seed(&m);
    for (kind, choices) in [
        (
            "page",
            ["draft", "active", "complete", "archived"].as_slice(),
        ),
        ("plan", &["active", "done", "archived"]),
        ("feature", &["active", "archived"]),
        (
            "milestone",
            &["planned", "active", "completed", "cancelled"],
        ),
    ] {
        let error = refused(
            &m,
            json!({"resource_type": kind, "project": "FIL", "status": "shipped"}),
        );
        assert!(
            error.contains(&format!("invalid {kind} status 'shipped'")),
            "{error}"
        );
        for choice in choices {
            assert!(error.contains(choice), "{kind} omits {choice}: {error}");
            rows(
                &m,
                json!({"resource_type": kind, "project": "FIL", "status": choice}),
            );
        }
    }
    let error = refused(&m, json!({"resource_type": "widget"}));
    assert!(error.contains("Unknown type 'widget'"), "{error}");
    for kind in TYPES {
        assert!(error.contains(kind), "{error}");
    }
}

#[test]
fn blank_values_and_paging_hints_are_not_filters() {
    let (m, _guard) = mcp();
    seed(&m);
    for kind in TYPES {
        let plain = rows(&m, json!({"resource_type": kind, "project": "FIL"}));
        for unset in [json!(""), json!("  "), Value::Null] {
            let list_value = if unset.is_null() {
                Value::Null
            } else {
                json!([unset])
            };
            let mut arguments = json!({
                "resource_type": kind, "project": "FIL", "folder": unset, "label": unset,
                "status": unset, "order_by": unset, "order": unset, "limit": 50, "offset": 0,
            });
            if kind != "project" {
                for name in ["members", "roles", "statuses", "show_members"] {
                    arguments[name] = list_value.clone();
                }
            }
            assert_eq!(rows(&m, arguments), plain, "{kind} with {unset:?}");
        }
        if kind != "project" {
            let empty_lists = json!({
                "resource_type": kind, "project": "FIL",
                "members": [], "roles": [], "statuses": [], "verbose": false,
            });
            assert_eq!(rows(&m, empty_lists), plain, "{kind} with empty lists");
        }
    }
    for kind in ["project", "module", "label", "folder"] {
        let past_the_end = json!({
            "resource_type": kind, "project": "FIL", "limit": 1, "offset": 40,
        });
        assert_eq!(rows(&m, past_the_end), 1, "{kind}");
    }
    let bound = m.with_bound_project(Some("FIL".into()));
    assert_eq!(
        rows(&bound, json!({"resource_type": "module", "project": ""})),
        1
    );
}

#[test]
fn a_valid_filter_with_no_match_is_an_empty_success() {
    let (m, _guard) = mcp();
    seed(&m);
    for filter in [
        json!({"resource_type": "page", "status": "archived"}),
        json!({"resource_type": "page", "label": "nothing-has-this"}),
        json!({"resource_type": "plan", "status": "done"}),
        json!({"resource_type": "feature", "status": "archived"}),
        json!({"resource_type": "milestone", "status": "planned"}),
    ] {
        let mut arguments = filter;
        arguments["project"] = json!("FIL");
        assert_eq!(rows(&m, arguments), 0);
    }
    assert_eq!(
        rows(
            &m,
            json!({"resource_type": "page", "project": "FIL", "folder": "Specs",
                   "label": "bug", "status": "draft"})
        ),
        1
    );
}
