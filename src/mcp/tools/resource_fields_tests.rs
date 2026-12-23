//! LIF-589: `manage_resource` refuses fields its type and action never read,
//! and `delete` refuses a `project` the record is not in, before any write.

use super::tests::{mcp, seed_issue, seed_project};
use super::*;
use rmcp::handler::server::wrapper::Parameters;
use serde_json::{Value, json};

const CALLS: [(&str, &str); 8] = [
    ("project", "create"),
    ("project", "update"),
    ("module", "create"),
    ("module", "update"),
    ("label", "create"),
    ("label", "update"),
    ("folder", "create"),
    ("folder", "update"),
];

/// Every resource-specific field with a value that is valid where it applies,
/// and the calls that take it. Written out here rather than read from the
/// implementation's table.
const FIELDS: [(&str, &str, &[&str]); 8] = [
    (
        "current_name",
        "Elsewhere",
        &["module/update", "label/update", "folder/update"],
    ),
    (
        "project",
        "TWO",
        &[
            "project/update",
            "module/create",
            "module/update",
            "label/create",
            "label/update",
            "folder/create",
            "folder/update",
        ],
    ),
    ("identifier", "NEW", &["project/create", "project/update"]),
    (
        "description",
        "Words",
        &[
            "project/create",
            "project/update",
            "module/create",
            "module/update",
        ],
    ),
    ("status", "paused", &["module/create", "module/update"]),
    ("color", "#EF4444", &["label/create", "label/update"]),
    (
        "emoji",
        "lucide:Boxes",
        &[
            "project/create",
            "project/update",
            "module/create",
            "module/update",
        ],
    ),
    (
        "conventions",
        "ai_managed",
        &["project/create", "project/update"],
    ),
];

/// ONE holds a module, label and folder named "Old"; TWO is empty.
fn seeded() -> (
    LificMcp,
    tokio::sync::broadcast::Receiver<crate::realtime::RealtimeMessage>,
    super::McpTestGuard,
) {
    let (m, guard) = mcp();
    let realtime = crate::realtime::RealtimeHub::new();
    let rx = realtime.subscribe();
    let m = LificMcp::with_realtime((*m.db).clone(), realtime);
    seed_project(&m, "One", "ONE");
    seed_project(&m, "Two", "TWO");
    for resource_type in ["module", "label", "folder"] {
        let created = manage(
            &m,
            json!({"resource_type": resource_type, "action": "create", "project": "ONE", "name": "Old"}),
        );
        assert!(created.starts_with("Created"), "{created}");
    }
    (m, rx, guard)
}

fn manage(m: &LificMcp, arguments: Value) -> String {
    m.manage_resource(Parameters(serde_json::from_value(arguments).unwrap()))
}

fn delete(m: &LificMcp, resource_type: &str, identifier: &str, project: Option<&str>) -> String {
    m.delete(Parameters(DeleteInput {
        resource_type: resource_type.into(),
        identifier: identifier.into(),
        project: project.map(Into::into),
    }))
}

/// The smallest valid call of each kind.
fn minimal(resource_type: &str, action: &str) -> Value {
    let mut call = json!({"resource_type": resource_type, "action": action, "name": "New"});
    match (resource_type, action) {
        ("project", "create") => call["identifier"] = json!("NEW"),
        ("project", _) => call["project"] = json!("ONE"),
        (_, "create") => call["project"] = json!("ONE"),
        _ => {
            call["project"] = json!("ONE");
            call["current_name"] = json!("Old");
        }
    }
    call
}

/// Everything a refused call must leave alone, audit rows included.
fn stored(m: &LificMcp) -> Vec<String> {
    m.read(|conn| {
        [
            "SELECT group_concat(name || identifier || description || ifnull(emoji, ''), '|') FROM projects",
            "SELECT group_concat(name || description || status || ifnull(emoji, ''), '|') FROM modules",
            "SELECT group_concat(name || color, '|') FROM labels",
            "SELECT group_concat(name, '|') FROM folders",
            "SELECT count(*) || '' FROM pages WHERE deleted_at IS NULL",
            "SELECT count(*) || '' FROM issues WHERE deleted_at IS NULL",
            "SELECT count(*) || '' FROM audit_log",
        ]
        .iter()
        .map(|sql| {
            conn.query_row(sql, [], |row| row.get::<_, Option<String>>(0))
                .map(Option::unwrap_or_default)
                .map_err(Into::into)
        })
        .collect()
    })
    .unwrap()
}

#[test]
fn foreign_fields_are_refused_before_any_write() {
    let (m, mut rx, _guard) = seeded();
    while rx.try_recv().is_ok() {}
    let before = stored(&m);
    let mut refused = 0;
    for (resource_type, action) in CALLS {
        for (field, value, takes) in FIELDS {
            if takes.contains(&format!("{resource_type}/{action}").as_str()) {
                continue;
            }
            let mut call = minimal(resource_type, action);
            call[field] = json!(value);
            let out = manage(&m, call);
            assert!(
                out.starts_with("Error: ") && out.contains(field),
                "{resource_type} {action} with {field}: {out}"
            );
            assert_eq!(stored(&m), before, "{resource_type} {action} with {field}");
            assert!(rx.try_recv().is_err(), "{resource_type} {action}: {field}");
            refused += 1;
        }
    }
    assert_eq!(refused, 38);
}

#[test]
fn the_error_names_every_foreign_field_and_where_it_belongs() {
    let (m, _rx, _guard) = seeded();
    let out = manage(
        &m,
        json!({
            "resource_type": "label", "action": "create", "project": "ONE", "name": "triage",
            "status": "paused", "conventions": "ai_managed",
        }),
    );
    assert_eq!(
        out,
        "Error: label create does not use status (modules only), conventions (projects only). Nothing was saved. Retry with only: project, name, color."
    );
}

#[test]
fn every_field_is_accepted_where_it_applies() {
    for (resource_type, action) in CALLS {
        let (m, mut rx, _guard) = seeded();
        while rx.try_recv().is_ok() {}
        let mut call = minimal(resource_type, action);
        for (field, value, takes) in FIELDS {
            if takes.contains(&format!("{resource_type}/{action}").as_str())
                && call.get(field).is_none()
            {
                call[field] = json!(value);
            }
        }
        let out = manage(&m, call);
        let verb = if action == "create" {
            "Created"
        } else {
            "Updated"
        };
        assert!(out.starts_with(verb), "{resource_type} {action}: {out}");
        assert!(rx.try_recv().is_ok(), "{resource_type} {action}");
    }
}

#[test]
fn blank_values_for_unused_parameters_are_accepted() {
    for blank in [
        json!(null),
        json!(""),
        json!("  "),
        json!("\"\""),
        json!("''"),
    ] {
        for (resource_type, action) in CALLS {
            let (m, _rx, _guard) = seeded();
            let mut call = minimal(resource_type, action);
            for (field, _, takes) in FIELDS {
                if !takes.contains(&format!("{resource_type}/{action}").as_str()) {
                    call[field] = blank.clone();
                }
            }
            let out = manage(&m, call);
            assert!(
                !out.starts_with("Error"),
                "{resource_type} {action} {blank}: {out}"
            );
        }
    }
}

#[test]
fn blank_values_never_erase_a_name_or_color() {
    let (m, _rx, _guard) = seeded();
    let before = stored(&m);
    for (resource_type, target) in [
        ("project", None),
        ("module", Some("Old")),
        ("label", Some("Old")),
        ("folder", Some("Old")),
    ] {
        let out = manage(
            &m,
            json!({
                "resource_type": resource_type, "action": "update", "project": "ONE",
                "current_name": target, "name": "", "identifier": "", "status": "",
                "color": "", "conventions": "",
            }),
        );
        assert!(out.starts_with("Updated"), "{resource_type}: {out}");
    }
    let out = manage(
        &m,
        json!({"resource_type": "label", "action": "create", "project": "ONE", "name": ""}),
    );
    assert_eq!(out, "Error: name required");
    // Everything but the audit count, which a no-op update may add to.
    assert_eq!(stored(&m)[..6], before[..6]);
}

#[test]
fn an_empty_string_still_clears_a_description_and_emoji() {
    let (m, _rx, _guard) = seeded();
    for (resource_type, current_name) in [("project", None), ("module", Some("Old"))] {
        let blank = stored(&m);
        for (description, emoji) in [("Words", "lucide:Boxes"), ("", "")] {
            let out = manage(
                &m,
                json!({
                    "resource_type": resource_type, "action": "update", "project": "ONE",
                    "current_name": current_name, "description": description, "emoji": emoji,
                }),
            );
            assert!(out.starts_with("Updated"), "{resource_type}: {out}");
            assert_eq!(stored(&m)[..2] == blank[..2], description.is_empty());
        }
    }
}

#[test]
fn a_create_may_repeat_its_own_name_and_identifier() {
    let (m, _rx, _guard) = seeded();
    for call in [
        json!({"resource_type": "project", "action": "create", "name": "New", "current_name": "New", "identifier": "NEW", "project": "NEW"}),
        json!({"resource_type": "label", "action": "create", "project": "ONE", "name": "triage", "current_name": "triage"}),
    ] {
        let out = manage(&m, call);
        assert!(out.starts_with("Created"), "{out}");
    }
}

#[test]
fn a_project_update_refuses_the_name_of_something_else() {
    let (m, _rx, _guard) = seeded();
    let before = stored(&m);
    let update = |current: &str| {
        manage(
            &m,
            json!({"resource_type": "project", "action": "update", "project": "ONE", "current_name": current, "description": "Words"}),
        )
    };
    let out = update("Old");
    assert!(
        out.starts_with("Error: current_name 'Old' is not project ONE"),
        "{out}"
    );
    assert_eq!(stored(&m), before);
    for current in ["One", "one", "ONE", "\"One\"", ""] {
        let out = update(current);
        assert!(out.starts_with("Updated project"), "{current:?}: {out}");
    }
}

#[test]
fn unknown_types_and_actions_are_errors_that_list_the_choices() {
    let (m, _rx, _guard) = seeded();
    for (resource_type, action) in [("widget", "create"), ("label", "delete")] {
        let out = manage(
            &m,
            json!({"resource_type": resource_type, "action": action, "status": "paused"}),
        );
        assert_eq!(
            out,
            format!(
                "Error: Unsupported: {resource_type}/{action}. Types: project, module, label, folder. Actions: create, update."
            )
        );
    }
    let out = delete(&m, "widget", "ONE", None);
    assert!(out.starts_with("Error: Unknown type 'widget'"), "{out}");
}

#[test]
fn delete_refuses_a_project_the_record_is_not_in() {
    let (m, _rx, _guard) = seeded();
    seed_issue(&m, "ONE", "Keep");
    for project in [Some("ONE"), None] {
        let page = m.create_page(Parameters(CreatePageInput {
            project: project.map(Into::into),
            title: "Keep".into(),
            ..Default::default()
        }));
        assert!(page.starts_with("Created"), "{page}");
    }
    m.create_plan(Parameters(CreatePlanInput {
        project: Some("ONE".into()),
        title: "Keep".into(),
        ..Default::default()
    }));
    m.write(|conn| {
        let project_id = queries::resolve_project_identifier(conn, "ONE")?;
        let record = || json!({"project_id": project_id, "title": "Keep"});
        queries::features::create_feature(conn, &serde_json::from_value(record()).unwrap())?;
        queries::milestones::create_milestone(conn, &serde_json::from_value(record()).unwrap())?;
        Ok(())
    })
    .unwrap();

    let records = [
        ("issue", "ONE-1", Some("ONE")),
        ("page", "ONE-DOC-1", Some("one")),
        ("page", "DOC-1", None),
        ("plan", "ONE-PLAN-1", Some("'ONE'")),
        ("feature", "ONE-FEAT-1", Some("ONE")),
        ("milestone", "ONE-MS-1", Some("")),
        // Last: it takes the rest with it.
        ("project", "ONE", Some("ONE")),
    ];
    let before = stored(&m);
    for (resource_type, identifier, _) in records {
        let out = delete(&m, resource_type, identifier, Some("TWO"));
        assert_eq!(
            out,
            format!(
                "Error: {resource_type} {identifier} is not in project TWO. Nothing was deleted. Check the identifier and resource_type, or leave project out."
            )
        );
    }
    assert_eq!(stored(&m), before);
    for (resource_type, identifier, project) in records {
        let out = delete(&m, resource_type, identifier, project);
        assert!(out.starts_with("Deleted"), "{resource_type}: {out}");
    }
}
