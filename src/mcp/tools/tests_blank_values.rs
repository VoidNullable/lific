//! LIF-587: a blank optional parameter does what leaving it out does, in every
//! tool that shares one flat argument list across actions or resource types.

use std::time::Duration;

use rmcp::handler::server::wrapper::Parameters;
use rusqlite::{Connection, backup::Backup, types::Value as Sql};
use serde_json::{Map, Value, json};

use super::planning::{ManageFeatureInput, ManageMilestoneInput};
use super::tests::{mcp, seed_issue, seed_project};
use super::*;

type Arguments = Map<String, Value>;

fn read<T: serde::de::DeserializeOwned>(arguments: &Arguments) -> Parameters<T> {
    Parameters(serde_json::from_value(Value::Object(arguments.clone())).unwrap())
}

fn call(m: &LificMcp, tool: &str, arguments: &Arguments) -> String {
    match tool {
        "manage_milestone" => m.manage_milestone(read::<ManageMilestoneInput>(arguments)),
        "manage_feature" => m.manage_feature(read::<ManageFeatureInput>(arguments)),
        "manage_resource" => m.manage_resource(read(arguments)),
        "delete" => m.delete(read(arguments)),
        "list_resources" => {
            let reply = m.list_resources(read(arguments));
            format!("{}\n{:?}", reply.text, reply.structured)
        }
        other => panic!("{other}"),
    }
}

/// The calls to vary. Between them they give every parameter a value where it
/// applies and leave it out where it does not.
fn calls() -> Vec<(&'static str, Value)> {
    let mut calls = vec![
        (
            "manage_milestone",
            json!({"action": "create", "project": "BLK", "title": "New", "plans": ["BLK-PLAN-1"]}),
        ),
        (
            "manage_milestone",
            json!({"action": "create", "project": "BLK", "title": "New", "goal": "Goal", "start_date": "2026-01-01", "target_date": "2026-02-01", "issues": ["BLK-1"]}),
        ),
        (
            "manage_milestone",
            json!({"action": "update", "identifier": "BLK-MS-1", "title": "Renamed"}),
        ),
        (
            "manage_milestone",
            json!({"action": "add", "identifier": "BLK-MS-1", "issues": ["BLK-2"]}),
        ),
        (
            "manage_milestone",
            json!({"action": "add", "identifier": "BLK-MS-1", "plans": ["BLK-PLAN-1"], "choose": ["BLK-3"]}),
        ),
        (
            "manage_milestone",
            json!({"action": "add", "identifier": "BLK-MS-1", "plans": ["BLK-PLAN-1"], "features": ["BLK-FEAT-1"]}),
        ),
        (
            "manage_milestone",
            json!({"action": "remove", "identifier": "BLK-MS-1", "issues": ["BLK-1"]}),
        ),
        (
            "manage_milestone",
            json!({"action": "activate", "identifier": "BLK-MS-1"}),
        ),
        (
            "manage_milestone",
            json!({"action": "complete", "identifier": "BLK-MS-2"}),
        ),
        (
            "manage_milestone",
            json!({"action": "cancel", "identifier": "BLK-MS-1"}),
        ),
        (
            "manage_milestone",
            json!({"action": "add_check", "identifier": "BLK-MS-1", "title": "Holds", "description": "Look"}),
        ),
        (
            "manage_milestone",
            json!({"action": "update_check", "identifier": "BLK-MS-1", "check": "C1", "title": "Reworded"}),
        ),
        (
            "manage_milestone",
            json!({"action": "delete_check", "identifier": "BLK-MS-1", "check": "C1"}),
        ),
        (
            "manage_milestone",
            json!({"action": "record", "identifier": "BLK-MS-1", "check": "C1", "result": "passed", "note": "Seen", "url": "https://ci.example/1"}),
        ),
        (
            "manage_feature",
            json!({"action": "create", "project": "BLK", "title": "New", "description": "Words", "emoji": "lucide:Boxes", "module": "Old", "issues": ["BLK-1"], "plans": ["BLK-PLAN-1"]}),
        ),
        (
            "manage_feature",
            json!({"action": "update", "identifier": "BLK-FEAT-1", "title": "Renamed", "status": "archived"}),
        ),
        (
            "manage_feature",
            json!({"action": "link", "identifier": "BLK-FEAT-1", "issues": ["BLK-2"], "plans": ["BLK-PLAN-1"]}),
        ),
        (
            "manage_feature",
            json!({"action": "unlink", "identifier": "BLK-FEAT-1", "issues": ["BLK-1"]}),
        ),
        (
            "manage_resource",
            json!({"resource_type": "project", "action": "create", "name": "New", "identifier": "NEW", "description": "Words", "emoji": "lucide:Boxes", "conventions": "ai_managed"}),
        ),
        (
            "manage_resource",
            json!({"resource_type": "project", "action": "update", "project": "BLK", "name": "Renamed"}),
        ),
        (
            "manage_resource",
            json!({"resource_type": "module", "action": "create", "project": "BLK", "name": "New", "description": "Words", "status": "paused", "emoji": "lucide:Boxes"}),
        ),
        (
            "manage_resource",
            json!({"resource_type": "module", "action": "update", "project": "BLK", "current_name": "Old", "name": "Renamed"}),
        ),
        (
            "manage_resource",
            json!({"resource_type": "label", "action": "create", "project": "BLK", "name": "New", "color": "#EF4444"}),
        ),
        (
            "manage_resource",
            json!({"resource_type": "label", "action": "update", "project": "BLK", "current_name": "Old", "color": "#EF4444"}),
        ),
        (
            "manage_resource",
            json!({"resource_type": "folder", "action": "create", "project": "BLK", "name": "New"}),
        ),
        (
            "manage_resource",
            json!({"resource_type": "folder", "action": "update", "project": "BLK", "current_name": "Old", "name": "Renamed"}),
        ),
        (
            "list_resources",
            json!({"resource_type": "page", "project": "BLK", "folder": "Old", "label": "Old", "status": "draft", "order_by": "title", "order": "desc", "limit": 1}),
        ),
        ("list_resources", json!({"resource_type": "page"})),
        (
            "list_resources",
            json!({"resource_type": "project", "members": ["me"], "roles": ["lead"], "statuses": ["todo"], "show_members": ["lead"], "verbose": true}),
        ),
    ];
    for kind in [
        "project",
        "module",
        "label",
        "folder",
        "issue",
        "plan",
        "feature",
        "milestone",
    ] {
        calls.push((
            "list_resources",
            json!({"resource_type": kind, "project": "BLK"}),
        ));
    }
    for (kind, identifier) in [
        ("issue", "BLK-1"),
        ("page", "BLK-DOC-1"),
        ("plan", "BLK-PLAN-1"),
        ("feature", "BLK-FEAT-1"),
        ("milestone", "BLK-MS-1"),
        ("project", "BLK"),
        ("module", "Old"),
        ("label", "Old"),
        ("folder", "Old"),
    ] {
        calls.push((
            "delete",
            json!({"resource_type": kind, "identifier": identifier, "project": "BLK"}),
        ));
    }
    calls
}

/// Where an empty value means something, as the docs say: it clears the field
/// on an update, prints no counts or names, or makes a check optional.
fn has_meaning(tool: &str, arguments: &Arguments, field: &str, blank: &Value) -> bool {
    let kind = arguments.get("resource_type").and_then(Value::as_str);
    let action = arguments.get("action").and_then(Value::as_str);
    if blank.is_null() {
        return false;
    }
    match (tool, kind, action) {
        ("manage_milestone", _, Some("update")) => {
            ["goal", "start_date", "target_date"].contains(&field)
        }
        ("manage_milestone", _, Some("add_check")) => field == "required",
        ("manage_milestone", _, Some("update_check")) => {
            ["description", "required"].contains(&field)
        }
        ("manage_feature", _, Some("update")) => {
            ["emoji", "description", "module"].contains(&field)
        }
        ("manage_resource", Some("project" | "module"), Some("update")) => {
            ["emoji", "description"].contains(&field)
        }
        ("list_resources", Some("project"), _) => {
            ["statuses", "show_members"].contains(&field) && *blank == json!([])
        }
        _ => false,
    }
}

/// BLK holds three issues, a plan over two of them, and one page, module,
/// label, folder and feature. BLK-MS-1 is planned with a check, BLK-MS-2 is
/// active. Every field an empty string can clear is set.
fn seed(m: &LificMcp) {
    seed_project(m, "Blank", "BLK");
    for title in ["First", "Second", "Third"] {
        seed_issue(m, "BLK", title);
    }
    let run = |tool: &str, arguments: Value| {
        let reply = call(m, tool, arguments.as_object().unwrap());
        assert!(!reply.starts_with("Error"), "{tool} {arguments}: {reply}");
    };
    run(
        "manage_resource",
        json!({"resource_type": "project", "action": "update", "project": "BLK", "description": "Words", "emoji": "lucide:Boxes"}),
    );
    for kind in ["module", "label", "folder"] {
        let mut arguments =
            json!({"resource_type": kind, "action": "create", "project": "BLK", "name": "Old"});
        if kind == "module" {
            arguments["description"] = json!("Words");
            arguments["emoji"] = json!("lucide:Boxes");
        }
        run("manage_resource", arguments);
    }
    for (folder, label) in [(Some("Old"), Some("Old")), (None, None)] {
        let page = m.create_page(Parameters(CreatePageInput {
            project: Some("BLK".into()),
            title: "Page".into(),
            folder: folder.map(Into::into),
            labels: label.map(|label: &str| vec![label.into()]),
            ..Default::default()
        }));
        assert!(page.starts_with("Created"), "{page}");
    }
    let step = |issue: &str| PlanStepInput {
        title: "Step".into(),
        issue: Some(issue.into()),
        ..Default::default()
    };
    let plan = m.create_plan(Parameters(CreatePlanInput {
        project: Some("BLK".into()),
        title: "Plan".into(),
        steps: Some(vec![step("BLK-2"), step("BLK-3")]),
        ..Default::default()
    }));
    assert!(!plan.starts_with("Error"), "{plan}");
    run(
        "manage_feature",
        json!({"action": "create", "project": "BLK", "title": "Feature", "description": "Words", "emoji": "lucide:Boxes", "module": "Old", "issues": ["BLK-1"]}),
    );
    for title in ["Planned", "Active"] {
        run(
            "manage_milestone",
            json!({"action": "create", "project": "BLK", "title": title, "goal": "Goal", "start_date": "2026-01-01", "target_date": "2026-02-01", "issues": ["BLK-1"]}),
        );
    }
    run(
        "manage_milestone",
        json!({"action": "add_check", "identifier": "BLK-MS-1", "title": "Works", "description": "Look"}),
    );
    run(
        "manage_milestone",
        json!({"action": "activate", "identifier": "BLK-MS-2"}),
    );
}

fn copy(from: &Connection, to: &mut Connection) {
    Backup::new(from, to)
        .unwrap()
        .run_to_completion(10_000, Duration::ZERO, None)
        .unwrap();
}

/// `text` with every `YYYY-MM-DD HH:MM...` timestamp replaced.
fn without_times(text: &str) -> String {
    const SHAPE: &[u8] = b"0000-00-00 00:00";
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let stamped = bytes.get(at..at + SHAPE.len()).is_some_and(|window| {
            window.iter().zip(SHAPE).all(|(byte, shape)| match shape {
                b'0' => byte.is_ascii_digit(),
                b' ' => matches!(byte, b' ' | b'T'),
                shape => byte == shape,
            })
        });
        if stamped {
            out.extend_from_slice(b"<time>");
            at += SHAPE.len();
            while bytes
                .get(at)
                .is_some_and(|byte| byte.is_ascii_digit() || matches!(byte, b':' | b'.' | b'Z'))
            {
                at += 1;
            }
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

/// Every row of every ordinary table.
fn rows(conn: &Connection) -> Vec<String> {
    let tables: Vec<String> = conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table'
             AND sql NOT LIKE 'CREATE VIRTUAL%' ORDER BY name",
        )
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let mut out = Vec::new();
    for table in tables {
        let mut statement = conn.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
        let columns = statement.column_count();
        let mut found = statement.query([]).unwrap();
        while let Some(row) = found.next().unwrap() {
            let values: Vec<Sql> = (0..columns).map(|index| row.get(index).unwrap()).collect();
            out.push(without_times(&format!("{table} {values:?}")));
        }
    }
    out
}

#[test]
fn a_blank_parameter_does_what_leaving_it_out_does() {
    let (m, _guard) = mcp();
    seed(&m);
    let mut seeded = Connection::open_in_memory().unwrap();
    copy(&m.db.read().unwrap(), &mut seeded);
    let schemas = m.list_tool_schemas();
    // The reply and everything stored after one call on the seeded data.
    let run = |tool: &str, arguments: &Arguments| {
        let reads = tool == "list_resources";
        if !reads {
            copy(&seeded, &mut m.db.write().unwrap());
        }
        let reply = without_times(&call(&m, tool, arguments));
        let stored = if reads {
            Vec::new()
        } else {
            rows(&m.db.read().unwrap())
        };
        (reply, stored)
    };

    let mut failures = Vec::new();
    let mut compared = 0;
    for (tool, arguments) in calls() {
        let arguments = arguments.as_object().unwrap();
        copy(&seeded, &mut m.db.write().unwrap());
        let works = run(tool, arguments).0;
        assert!(!works.starts_with("Error"), "{tool} {arguments:?}: {works}");
        let (_, schema) = schemas.iter().find(|(name, _)| name == tool).unwrap();
        let required = schema["required"].as_array().unwrap();
        for (field, property) in schema["properties"].as_object().unwrap() {
            if required.contains(&json!(field)) {
                continue;
            }
            let has_type = |name: &str| {
                property["type"] == name
                    || property["type"]
                        .as_array()
                        .is_some_and(|types| types.contains(&json!(name)))
            };
            let blanks = if has_type("string") {
                vec![json!(""), json!("  "), json!("\"\""), json!("''")]
            } else if has_type("array") {
                vec![json!([]), json!([""]), json!(["  ", "\"\""])]
            } else if has_type("boolean") {
                vec![json!(false)]
            } else if has_type("integer") {
                vec![json!(0)]
            } else {
                panic!("{tool} {field}: no blank for {property}");
            };
            let with = |value: &Value| {
                let mut arguments = arguments.clone();
                arguments.insert(field.clone(), value.clone());
                run(tool, &arguments)
            };
            let mut left_out = arguments.clone();
            left_out.remove(field);
            let left_out = run(tool, &left_out);
            let cleared = blanks
                .iter()
                .any(|blank| has_meaning(tool, arguments, field, blank))
                .then(|| with(&blanks[0]));
            for blank in std::iter::once(&Value::Null).chain(&blanks) {
                // A blank that clears must clear in every form.
                let expected = match &cleared {
                    Some(cleared) if has_meaning(tool, arguments, field, blank) => cleared,
                    _ => &left_out,
                };
                compared += 1;
                let got = with(blank);
                if got != *expected {
                    failures.push(format!(
                        "{tool} {arguments:?} with {field}={blank}: {} instead of {}",
                        got.0, expected.0
                    ));
                }
            }
        }
    }
    assert!(compared > 1500, "only {compared} blanks compared");
    assert!(
        failures.is_empty(),
        "{} differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// The reported calls, with every unused list sent empty at once.
#[test]
fn an_empty_choose_adds_the_whole_plan() {
    let (m, _guard) = mcp();
    seed(&m);
    let created = call(
        &m,
        "manage_milestone",
        json!({"action": "create", "project": "BLK", "title": "New", "plans": ["BLK-PLAN-1"], "choose": []})
            .as_object()
            .unwrap(),
    );
    assert!(
        created.contains("Added to BLK-MS-3: BLK-2, BLK-3"),
        "{created}"
    );
    let added = call(
        &m,
        "manage_milestone",
        json!({"action": "add", "identifier": "BLK-MS-1", "issues": ["BLK-2"], "plans": [], "features": [], "choose": []})
            .as_object()
            .unwrap(),
    );
    assert!(added.contains("Added to BLK-MS-1: BLK-2"), "{added}");
}
