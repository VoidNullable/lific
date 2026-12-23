//! LIF-587: `manage_milestone` and `manage_feature` refuse a field the action
//! would drop, before writing anything, and keep taking every valid shape.

use rmcp::handler::server::wrapper::Parameters;
use serde_json::{Map, Value, json};

use super::super::tests::{mcp, seed_issue, seed_project};
use super::*;

type Fields = &'static [&'static str];
type Actions = &'static [(&'static str, Fields)];

/// Each action with the fields it takes, written out apart from the table in
/// the code so a wrong entry there fails here.
const MILESTONE: Actions = &[
    (
        "create",
        &[
            "title",
            "goal",
            "start_date",
            "target_date",
            "issues",
            "plans",
            "features",
            "choose",
        ],
    ),
    (
        "update",
        &["identifier", "title", "goal", "start_date", "target_date"],
    ),
    (
        "add",
        &["identifier", "issues", "plans", "features", "choose"],
    ),
    ("remove", &["identifier", "issues", "plans", "features"]),
    ("activate", &["identifier"]),
    ("complete", &["identifier"]),
    ("cancel", &["identifier"]),
    (
        "add_check",
        &["identifier", "title", "description", "required"],
    ),
    (
        "update_check",
        &["identifier", "check", "title", "description", "required"],
    ),
    ("delete_check", &["identifier", "check"]),
    (
        "record",
        &[
            "identifier",
            "check",
            "result",
            "note",
            "url",
            "attachment_id",
        ],
    ),
];

const FEATURE: Actions = &[
    (
        "create",
        &["title", "emoji", "description", "module", "issues", "plans"],
    ),
    (
        "update",
        &[
            "identifier",
            "title",
            "emoji",
            "description",
            "module",
            "status",
        ],
    ),
    ("link", &["identifier", "issues", "plans"]),
    ("unlink", &["identifier", "issues", "plans"]),
];

/// The optional fields with a value that asks for something.
fn milestone_values() -> Value {
    json!({
        "identifier": "FLD-MS-1",
        "title": "Another title",
        "goal": "Another goal",
        "description": "Another way to verify",
        "start_date": "2026-01-01",
        "target_date": "2026-02-01",
        "issues": ["FLD-2"],
        "plans": ["FLD-PLAN-1"],
        "features": ["FLD-FEAT-1"],
        "choose": ["FLD-2"],
        "check": "C1",
        "required": true,
        "result": "passed",
        "note": "Saw it work",
        "url": "https://ci.example/1",
        "attachment_id": 1,
    })
}

fn feature_values() -> Value {
    json!({
        "identifier": "FLD-FEAT-1",
        "title": "Another title",
        "emoji": "🪙",
        "description": "Another behavior",
        "module": "Billing",
        "status": "archived",
        "issues": ["FLD-2"],
        "plans": ["FLD-PLAN-1"],
    })
}

/// The empty value a client sends for a parameter it left unset.
fn empty(value: &Value) -> Value {
    match value {
        Value::String(_) => json!(""),
        Value::Array(_) => json!([]),
        Value::Bool(_) => json!(false),
        Value::Number(_) => json!(0),
        other => panic!("no empty value for {other}"),
    }
}

/// Deserialize and run a call as the MCP transport does.
fn call(m: &LificMcp, tool: &str, arguments: &Map<String, Value>) -> String {
    let arguments = Value::Object(arguments.clone());
    match tool {
        "manage_milestone" => {
            m.manage_milestone(Parameters(serde_json::from_value(arguments).unwrap()))
        }
        "manage_feature" => {
            m.manage_feature(Parameters(serde_json::from_value(arguments).unwrap()))
        }
        other => panic!("{other}"),
    }
}

fn object(value: Value) -> Map<String, Value> {
    value.as_object().expect("an object").clone()
}

fn succeed(m: &LificMcp, tool: &str, arguments: Value) -> String {
    let reply = call(m, tool, &object(arguments.clone()));
    assert!(!reply.starts_with("Error"), "{tool} {arguments}: {reply}");
    reply
}

/// Every row of every table, audit and op_key records included.
fn snapshot(m: &LificMcp) -> Vec<String> {
    m.read(|conn| {
        let tables: Vec<String> = conn
            .prepare(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND sql NOT LIKE 'CREATE VIRTUAL%'
                 ORDER BY name",
            )?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        for table in ["audit_log", "op_keys", "milestone_checks", "milestones"] {
            assert!(tables.iter().any(|name| name == table), "no {table} table");
        }
        let mut rows = Vec::new();
        for table in tables {
            let mut statement = conn.prepare(&format!("SELECT * FROM \"{table}\""))?;
            let columns = statement.column_count();
            let mut found = statement.query([])?;
            while let Some(row) = found.next()? {
                let values: Vec<_> = (0..columns)
                    .map(|index| row.get::<_, rusqlite::types::Value>(index))
                    .collect::<Result<_, _>>()?;
                rows.push(format!("{table} {values:?}"));
            }
        }
        Ok(rows)
    })
    .unwrap()
}

/// FLD holds two issues, a plan over the second, a module, a feature linking
/// the first issue, and a planned milestone with the first issue and a check.
fn seed(m: &LificMcp) {
    seed_project(m, "Fields", "FLD");
    seed_issue(m, "FLD", "First");
    seed_issue(m, "FLD", "Second");
    let made = m.manage_resource(Parameters(ManageResourceInput {
        resource_type: "module".into(),
        action: "create".into(),
        project: Some("FLD".into()),
        name: Some("Billing".into()),
        ..Default::default()
    }));
    assert!(made.starts_with("Created"), "{made}");
    let made = m.create_plan(Parameters(CreatePlanInput {
        project: Some("FLD".into()),
        title: "Plan".into(),
        steps: Some(vec![PlanStepInput {
            title: "Step".into(),
            issue: Some("FLD-2".into()),
            ..Default::default()
        }]),
        ..Default::default()
    }));
    assert!(!made.starts_with("Error"), "{made}");
    succeed(
        m,
        "manage_feature",
        json!({"action": "create", "project": "FLD", "title": "Feature", "issues": ["FLD-1"]}),
    );
    succeed(
        m,
        "manage_milestone",
        json!({"action": "create", "project": "FLD", "title": "Goal", "issues": ["FLD-1"]}),
    );
    succeed(
        m,
        "manage_milestone",
        json!({"action": "add_check", "identifier": "FLD-MS-1", "title": "Works"}),
    );
}

/// The smallest call that makes each action do its work on the seeded data.
fn minimal(tool: &str, action: &str) -> Map<String, Value> {
    let mut arguments = match (tool, action) {
        (_, "create") => json!({"project": "FLD", "title": "New"}),
        (_, "update") => json!({"title": "Renamed"}),
        ("manage_feature", "link") => json!({"issues": ["FLD-2"]}),
        ("manage_feature", "unlink") => json!({"issues": ["FLD-1"]}),
        (_, "add") => json!({"issues": ["FLD-2"]}),
        (_, "remove") => json!({"issues": ["FLD-1"]}),
        (_, "activate" | "complete" | "cancel") => json!({}),
        (_, "add_check") => json!({"title": "Holds"}),
        (_, "update_check") => json!({"check": "C1", "description": "Look"}),
        (_, "delete_check") => json!({"check": "C1"}),
        (_, "record") => json!({"check": "C1", "result": "passed"}),
        other => panic!("{other:?}"),
    };
    arguments["action"] = json!(action);
    if action != "create" {
        arguments["identifier"] = json!(if tool == "manage_feature" {
            "FLD-FEAT-1"
        } else {
            "FLD-MS-1"
        });
    }
    object(arguments)
}

/// A seeded server where `action` is allowed to run.
fn ready(m: &LificMcp, action: &str) {
    seed(m);
    if action == "complete" {
        for step in [
            json!({"action": "activate", "identifier": "FLD-MS-1"}),
            json!({"action": "record", "identifier": "FLD-MS-1", "check": "C1", "result": "passed"}),
        ] {
            succeed(m, "manage_milestone", step);
        }
    }
}

fn tools() -> [(&'static str, Actions, Value); 2] {
    [
        ("manage_milestone", MILESTONE, milestone_values()),
        ("manage_feature", FEATURE, feature_values()),
    ]
}

#[test]
fn every_field_is_covered_by_these_tests() {
    let schemas = LificMcp::new(crate::db::open_memory().unwrap()).list_tool_schemas();
    for (tool, _, values) in tools() {
        let (_, schema) = schemas.iter().find(|(name, _)| name == tool).unwrap();
        let mut published: Vec<&str> = schema["properties"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .filter(|name| !["action", "project", "op_key"].contains(name))
            .collect();
        let mut covered: Vec<&str> = values
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        published.sort_unstable();
        covered.sort_unstable();
        assert_eq!(published, covered, "{tool}");
    }
}

#[test]
fn a_field_the_action_does_not_take_is_refused_with_nothing_written() {
    for (tool, actions, values) in tools() {
        for (action, takes) in actions {
            let (m, _guard) = mcp();
            ready(&m, action);
            let before = snapshot(&m);
            for (field, value) in values.as_object().unwrap() {
                if takes.contains(&field.as_str()) {
                    continue;
                }
                let mut arguments = minimal(tool, action);
                arguments.insert(field.clone(), value.clone());
                arguments.insert("op_key".into(), json!("retry-1"));
                let refused = call(&m, tool, &arguments);
                assert!(
                    refused.starts_with(&format!(
                        "Error: action='{action}' does not take {field}, so nothing was changed. \
                         For {field}, use action="
                    )),
                    "{tool} {action} {field}: {refused}"
                );
                // The actions the error offers are the ones that take it.
                let offered = refused.rsplit_once("action=").unwrap().1;
                let (offered, hint) = offered.split_once('.').unwrap();
                assert_eq!(
                    hint.contains("goes in goal"),
                    *field == "description" && matches!(*action, "create" | "update"),
                    "{refused}"
                );
                let offered: Vec<&str> = offered
                    .split([',', ' '])
                    .filter(|word| !word.is_empty() && *word != "or")
                    .collect();
                let expected: Vec<&str> = actions
                    .iter()
                    .filter(|(_, takes)| takes.contains(&field.as_str()))
                    .map(|(action, _)| *action)
                    .collect();
                assert_eq!(offered, expected, "{tool} {field}");
                assert!(
                    snapshot(&m) == before,
                    "{tool} {action} wrote something while refusing {field}"
                );
            }
            // The refusals did not use up the key.
            let mut arguments = minimal(tool, action);
            arguments.insert("op_key".into(), json!("retry-1"));
            let reply = call(&m, tool, &arguments);
            assert!(
                !reply.starts_with("Error") && !reply.starts_with("Replayed"),
                "{tool} {action}: {reply}"
            );
        }
    }
}

#[test]
fn unset_parameters_project_and_op_key_are_harmless_on_every_action() {
    for (tool, actions, values) in tools() {
        for (action, takes) in actions {
            for unset in [(|_| Value::Null) as fn(&Value) -> Value, empty] {
                let (m, _guard) = mcp();
                ready(&m, action);
                let mut arguments = minimal(tool, action);
                for (field, value) in values.as_object().unwrap() {
                    if !takes.contains(&field.as_str()) {
                        arguments.insert(field.clone(), unset(value));
                    }
                }
                arguments.insert("project".into(), json!("FLD"));
                arguments.insert("op_key".into(), json!("retry-1"));
                let before = snapshot(&m);
                let reply = call(&m, tool, &arguments);
                assert!(!reply.starts_with("Error"), "{tool} {arguments:?}: {reply}");
                assert!(snapshot(&m) != before, "{tool} {action} did nothing");
            }
        }
    }
}

#[test]
fn every_field_an_action_takes_is_accepted_together() {
    for (tool, actions, values) in tools() {
        for (action, takes) in actions {
            let (m, _guard) = mcp();
            ready(&m, action);
            queries::attachments::create_attachment(
                &m.db.write().unwrap(),
                &"ab".repeat(32),
                "log.txt",
                "text/plain",
                3,
                queries::users::first_admin(&m.db.read().unwrap())
                    .unwrap()
                    .map(|user| user.id),
            )
            .unwrap();
            let mut arguments = object(json!({"action": action}));
            for field in *takes {
                arguments.insert((*field).into(), values[*field].clone());
            }
            if *action == "create" {
                arguments.insert("project".into(), json!("FLD"));
            }
            // `choose` picks from exactly one plan or feature, and only
            // linked work can be removed.
            if takes.contains(&"choose") {
                arguments.remove("features");
            }
            if matches!(*action, "remove" | "unlink") {
                let mut link = arguments.clone();
                link.insert(
                    "action".into(),
                    json!(if *action == "remove" { "add" } else { "link" }),
                );
                succeed(&m, tool, Value::Object(link));
            }
            succeed(&m, tool, Value::Object(arguments));
        }
    }
}

#[test]
fn a_refusal_names_every_dropped_field_and_where_each_goes() {
    let (m, _guard) = mcp();
    seed(&m);
    let reply = call(
        &m,
        "manage_milestone",
        &object(json!({
            "action": "activate", "identifier": "FLD-MS-1", "title": "New title",
            "issues": ["FLD-2"], "result": "passed", "note": "Seen",
        })),
    );
    assert_eq!(
        reply,
        "Error: action='activate' does not take title, issues, result, or note, so nothing was \
         changed. For title, use action=create, update, add_check, or update_check. For issues, \
         use action=create, add, or remove. For result and note, use action=record."
    );
    let read = m.get_milestone(Parameters(GetMilestoneInput {
        identifier: "FLD-MS-1".into(),
        plan: None,
    }));
    assert!(read.contains("no baseline until activated"), "{read}");
}

#[test]
fn choosing_issues_on_create_without_a_plan_or_feature_is_refused() {
    let (m, _guard) = mcp();
    seed(&m);
    let before = snapshot(&m);
    let reply = call(
        &m,
        "manage_milestone",
        &object(json!({"action": "create", "project": "FLD", "title": "New", "choose": ["FLD-2"]})),
    );
    assert!(reply.contains("exactly one plan or feature"), "{reply}");
    assert!(snapshot(&m) == before);
}

#[test]
fn another_project_is_refused_instead_of_looking_like_a_move() {
    let (m, _guard) = mcp();
    seed(&m);
    seed_project(&m, "Other", "OTH");
    let before = snapshot(&m);
    for tool in ["manage_milestone", "manage_feature"] {
        let mut arguments = minimal(tool, "update");
        arguments.insert("project".into(), json!("OTH"));
        let reply = call(&m, tool, &arguments);
        assert!(reply.contains("is not in project OTH"), "{reply}");
    }
    assert!(snapshot(&m) == before);
}

#[test]
fn a_new_feature_may_say_it_is_active() {
    let (m, _guard) = mcp();
    seed(&m);
    let created = succeed(
        &m,
        "manage_feature",
        json!({"action": "create", "project": "FLD", "title": "New", "status": "active"}),
    );
    assert!(created.contains("Status: active"), "{created}");
}

#[test]
fn an_unknown_action_is_named_before_its_fields() {
    let (m, _guard) = mcp();
    for (tool, last) in [
        ("manage_milestone", "or record."),
        ("manage_feature", "or unlink."),
    ] {
        let reply = call(
            &m,
            tool,
            &object(json!({"action": "close", "title": "Any"})),
        );
        assert!(
            reply.starts_with("Error: Unknown action 'close'. Use create, update, ")
                && reply.ends_with(last),
            "{reply}"
        );
    }
}
