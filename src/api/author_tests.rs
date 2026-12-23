//! REST writes are credited to the caller whatever other processes do.

use axum::http::StatusCode;
use serde_json::json;

use super::test_helpers::{app_as_user, json_delete, json_post, json_put};
use crate::actor::{ActorCtx, Transport, other_process, scope};

#[tokio::test]
async fn a_rest_write_is_credited_to_its_caller_beside_another_process() {
    let seeded = other_process::seeded();
    let (pool, project) = (&seeded.pool, seeded.project_id);
    let app = app_as_user(pool.clone(), &seeded.admin);

    for (method, uri, body) in [
        (
            "POST",
            "/api/issues/link",
            json!({"source": "APP-1", "target": "APP-2", "relation_type": "blocks"}),
        ),
        (
            "POST",
            "/api/issues/reverse",
            json!({"source": "APP-1", "target": "APP-2"}),
        ),
        (
            "POST",
            "/api/issues/unlink",
            json!({"source": "APP-1", "target": "APP-2"}),
        ),
        (
            "POST",
            "/api/labels",
            json!({"project_id": project, "name": "bug", "color": "#EF4444"}),
        ),
        ("DELETE", "/api/labels/1", json!(null)),
        (
            "POST",
            "/api/modules",
            json!({"project_id": project, "name": "Core"}),
        ),
        ("PUT", "/api/modules/1", json!({"name": "Engine"})),
        ("DELETE", "/api/issues/1", json!(null)),
        ("POST", "/api/issues/1/restore", json!(null)),
    ] {
        let other = other_process::OtherProcess::beside(pool);
        let caller = ActorCtx {
            user_id: Some(seeded.admin.id),
            transport: Transport::Web,
        };
        let response = scope(caller, async {
            match method {
                "POST" => json_post(&app, uri, body).await,
                "PUT" => json_put(&app, uri, body).await,
                _ => json_delete(&app, uri).await,
            }
        })
        .await;
        assert_eq!(response.status(), StatusCode::OK, "{method} {uri}");
        other.assert_all_credited_to(Some(seeded.admin.id), "web");
    }
}
