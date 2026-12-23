//! Tool calls are credited to the agent that made them whatever other
//! processes do.

use serde_json::json;

use super::*;
use crate::actor::other_process;

type Call = fn(&LificMcp) -> String;

fn args<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> Parameters<T> {
    Parameters(serde_json::from_value(value).unwrap())
}

#[tokio::test]
async fn a_tool_call_is_credited_to_its_caller_beside_another_process() {
    let _guard = acquire_test_guard();
    let seeded = other_process::seeded();
    let pool = &seeded.pool;
    let caller = crate::db::models::AuthUser {
        id: seeded.admin.id,
        username: seeded.admin.username.clone(),
        display_name: seeded.admin.display_name.clone(),
        is_admin: true,
    };
    let server = LificMcp::new(pool.clone());

    let calls: [Call; 14] = [
        |m| {
            m.link_issues(args(
                json!({"source": "APP-1", "target": "APP-2", "relation_type": "blocks"}),
            ))
        },
        |m| m.unlink_issues(args(json!({"source": "APP-1", "target": "APP-2"}))),
        |m| m.bulk_update(args(json!({"project": "APP", "set_priority": "high"}))),
        |m| {
            m.manage_resource(args(json!({"resource_type": "project", "action": "create", "name": "New", "identifier": "NEW"})))
        },
        |m| {
            m.manage_resource(args(json!({"resource_type": "module", "action": "create", "project": "APP", "name": "Core"})))
        },
        |m| {
            m.manage_resource(args(json!({"resource_type": "module", "action": "update", "project": "APP", "current_name": "Core", "name": "Engine"})))
        },
        |m| {
            m.manage_resource(args(json!({"resource_type": "label", "action": "create", "project": "APP", "name": "bug"})))
        },
        |m| {
            m.manage_resource(args(json!({"resource_type": "folder", "action": "create", "project": "APP", "name": "Notes"})))
        },
        |m| {
            m.manage_resource(args(json!({"resource_type": "folder", "action": "update", "project": "APP", "current_name": "Notes", "name": "Docs"})))
        },
        |m| {
            m.create_plan(args(json!({"project": "APP", "title": "Plan", "steps": [{"title": "Step", "issue": "APP-3"}]})))
        },
        |m| {
            m.update_plan_step(args(
                json!({"plan": "APP-PLAN-1", "step_id": 1, "done": true}),
            ))
        },
        |m| {
            m.delete(args(
                json!({"resource_type": "plan", "identifier": "APP-PLAN-1"}),
            ))
        },
        |m| {
            m.delete(args(
                json!({"resource_type": "module", "project": "APP", "identifier": "Engine"}),
            ))
        },
        |m| {
            m.delete(args(
                json!({"resource_type": "issue", "identifier": "APP-4"}),
            ))
        },
    ];
    for call in calls {
        let other = other_process::OtherProcess::beside(pool);
        let reply =
            crate::mcp::with_request_user(Some(caller.clone()), || async { call(&server) }).await;
        assert!(!reply.starts_with("Error"), "{reply}");
        other.assert_all_credited_to(Some(caller.id), "mcp");
    }
}
