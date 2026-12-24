use crate::api::test_helpers::*;
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt;

async fn ok_json(resp: axum::response::Response) -> Value {
    assert_eq!(resp.status(), StatusCode::OK);
    parse_json(resp).await
}

async fn post(app: &axum::Router, uri: &str, body: Value) -> Value {
    ok_json(json_post(app, uri, body).await).await
}

fn titles(list: &Value) -> Vec<&str> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|item| item["title"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn standalone_issues_work_without_any_feature() {
    let app = test_app();
    let (project_id, _) = seed_project(&app).await;
    let issue = post(
        &app,
        "/api/issues",
        json!({"project_id": project_id, "title": "One-off fix"}),
    )
    .await;
    let issue_id = issue["id"].as_i64().unwrap();
    let closed = ok_json(
        json_put(
            &app,
            &format!("/api/issues/{issue_id}"),
            json!({"status": "done"}),
        )
        .await,
    )
    .await;
    assert_eq!(closed["status"], "done");
    assert!(closed.get("features").is_none(), "{closed}");

    let list =
        ok_json(json_get(&app, &format!("/api/features?project_id={project_id}")).await).await;
    assert_eq!(list, json!([]));
    let list = ok_json(json_get(&app, &format!("/api/features?issue_id={issue_id}")).await).await;
    assert_eq!(list, json!([]));
}

#[tokio::test]
async fn feature_routes_create_read_link_and_delete() {
    let app = test_app();
    let (project_id, _) = seed_project(&app).await;
    let billing = post(
        &app,
        "/api/modules",
        json!({"project_id": project_id, "name": "Billing"}),
    )
    .await["id"]
        .as_i64()
        .unwrap();
    let email = post(
        &app,
        "/api/modules",
        json!({"project_id": project_id, "name": "Email"}),
    )
    .await["id"]
        .as_i64()
        .unwrap();
    let retry = post(
        &app,
        "/api/issues",
        json!({"project_id": project_id, "title": "Retry pays twice", "module_id": billing}),
    )
    .await;
    let retry_id = retry["id"].as_i64().unwrap();
    let mail = post(
        &app,
        "/api/issues",
        json!({"project_id": project_id, "title": "Refund email", "module_id": email}),
    )
    .await;
    let mail_id = mail["id"].as_i64().unwrap();
    let shared = post(
        &app,
        "/api/plans",
        json!({
            "project_id": project_id,
            "title": "Safe retries",
            "steps": [{"title": "Service", "steps": [{"title": "Reuse ID", "issue_id": retry_id}]}],
        }),
    )
    .await;
    let shared_id = shared["id"].as_i64().unwrap();

    let refunds = post(
        &app,
        "/api/features",
        json!({
            "project_id": project_id,
            "title": "Refunds",
            "emoji": "lucide:Wallet",
            "description": "Customers can return all or part of a payment.",
            "module_id": billing,
            "issue_ids": [retry_id],
            "plan_ids": [shared_id],
        }),
    )
    .await;
    assert_eq!(refunds["identifier"], "TST-FEAT-1");
    assert_eq!(refunds["emoji"], "lucide:Wallet");
    assert_eq!(refunds["module_name"], "Billing");
    assert_eq!(refunds["issues"][0]["identifier"], retry["identifier"]);
    assert_eq!(refunds["plans"][0]["identifier"], "TST-PLAN-1");
    let refunds_id = refunds["id"].as_i64().unwrap();

    let receipts = post(
        &app,
        "/api/features",
        json!({"project_id": project_id, "title": "Receipts", "module_id": billing}),
    )
    .await;
    let receipts_id = receipts["id"].as_i64().unwrap();
    let receipts = post(
        &app,
        &format!("/api/features/{receipts_id}/plans"),
        json!({"plan_id": shared_id}),
    )
    .await;
    assert_eq!(receipts["plans"].as_array().unwrap().len(), 1);
    assert_eq!(receipts["issues"], json!([]), "a plan link links no issues");

    let refunds = post(
        &app,
        &format!("/api/features/{refunds_id}/issues"),
        json!({"issue_id": mail_id}),
    )
    .await;
    assert_eq!(refunds["issue_count"], 2);
    assert_eq!(refunds["issues"][1]["module_name"], "Email");
    let mail_after = ok_json(json_get(&app, &format!("/api/issues/{mail_id}")).await).await;
    assert_eq!(mail_after["module_id"], email);

    let resolved = ok_json(json_get(&app, "/api/features/resolve/TST-FEAT-1").await).await;
    assert_eq!(resolved["id"], refunds_id);
    let by_issue =
        ok_json(json_get(&app, &format!("/api/features?issue_id={retry_id}")).await).await;
    assert_eq!(titles(&by_issue), ["Refunds"]);
    assert_eq!(by_issue[0]["emoji"], "lucide:Wallet");
    let by_plan =
        ok_json(json_get(&app, &format!("/api/features?plan_id={shared_id}")).await).await;
    assert_eq!(titles(&by_plan), ["Receipts", "Refunds"]);
    let by_module = ok_json(
        json_get(
            &app,
            &format!("/api/features?project_id={project_id}&module_id={billing}"),
        )
        .await,
    )
    .await;
    assert_eq!(by_module.as_array().unwrap().len(), 2);

    let updated = ok_json(
        json_put(
            &app,
            &format!("/api/features/{refunds_id}"),
            json!({"title": "Refunds and returns", "module_id": null}),
        )
        .await,
    )
    .await;
    assert_eq!(updated["title"], "Refunds and returns");
    assert_eq!(updated["module_id"], Value::Null);
    assert_eq!(updated["emoji"], "lucide:Wallet");
    for emoji in [json!("🪙"), Value::Null] {
        let changed = ok_json(
            json_put(
                &app,
                &format!("/api/features/{refunds_id}"),
                json!({"emoji": emoji}),
            )
            .await,
        )
        .await;
        assert_eq!(changed["emoji"], emoji);
        assert_eq!(changed["issue_count"], 2);
    }

    let unlinked = ok_json(
        json_delete(
            &app,
            &format!("/api/features/{refunds_id}/issues/{mail_id}"),
        )
        .await,
    )
    .await;
    assert_eq!(unlinked["issue_count"], 1);
    let resp = json_delete(
        &app,
        &format!("/api/features/{refunds_id}/issues/{mail_id}"),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    let unlinked = ok_json(
        json_delete(
            &app,
            &format!("/api/features/{refunds_id}/plans/{shared_id}"),
        )
        .await,
    )
    .await;
    assert_eq!(unlinked["plans"], json!([]));

    let feed = ok_json(json_get(&app, &format!("/api/features/{refunds_id}/activity")).await).await;
    let actions: Vec<String> = feed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| {
            format!(
                "{} {}",
                a["action"].as_str().unwrap(),
                a["field"].as_str().unwrap_or("-")
            )
        })
        .collect();
    assert_eq!(
        actions,
        [
            "detach plan",
            "detach issue",
            "update emoji",
            "update emoji",
            "update module",
            "update title",
            "attach issue",
            "attach plan",
            "attach issue",
            "create -",
        ]
    );

    let resp = json_delete(&app, &format!("/api/features/{refunds_id}")).await;
    assert_eq!(resp.status(), StatusCode::OK);
    let resp = json_get(&app, &format!("/api/features/{refunds_id}")).await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        ok_json(json_get(&app, &format!("/api/issues/{retry_id}")).await).await["id"],
        retry_id
    );
    assert_eq!(
        ok_json(json_get(&app, &format!("/api/plans/{shared_id}")).await).await["id"],
        shared_id
    );
}

#[tokio::test]
async fn bad_input_and_cross_project_links_are_refused() {
    let app = test_app();
    let (project_id, _) = seed_project(&app).await;
    let other = post(
        &app,
        "/api/projects",
        json!({"name": "Other", "identifier": "OTH"}),
    )
    .await;
    let other_id = other["id"].as_i64().unwrap();
    let foreign_issue = post(
        &app,
        "/api/issues",
        json!({"project_id": other_id, "title": "Theirs"}),
    )
    .await;
    let foreign_plan = post(
        &app,
        "/api/plans",
        json!({"project_id": other_id, "title": "Theirs"}),
    )
    .await;
    let foreign_module = post(
        &app,
        "/api/modules",
        json!({"project_id": other_id, "name": "Theirs"}),
    )
    .await;
    let feature = post(
        &app,
        "/api/features",
        json!({"project_id": project_id, "title": "Refunds"}),
    )
    .await;
    let id = feature["id"].as_i64().unwrap();

    for (uri, body) in [
        (
            format!("/api/features/{id}/issues"),
            json!({"issue_id": foreign_issue["id"]}),
        ),
        (
            format!("/api/features/{id}/plans"),
            json!({"plan_id": foreign_plan["id"]}),
        ),
        (
            "/api/features".to_string(),
            json!({"project_id": project_id, "title": "X", "module_id": foreign_module["id"]}),
        ),
        (
            "/api/features".to_string(),
            json!({"project_id": project_id, "title": " "}),
        ),
    ] {
        let resp = json_post(&app, &uri, body.clone()).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "{uri} {body}");
    }
    let resp = json_put(
        &app,
        &format!("/api/features/{id}"),
        json!({"status": "retired"}),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let resp = json_get(&app, "/api/features?status=retired").await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let resp = json_post(
        &app,
        &format!("/api/features/{id}/issues"),
        json!({"issue_id": 99999}),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);

    let list = ok_json(json_get(&app, "/api/features").await).await;
    assert_eq!(titles(&list), ["Refunds"]);
}

#[tokio::test]
async fn reads_follow_project_access_and_writes_need_maintainer() {
    let (db, _admin, _lead, maintainer, viewer, non_member, project_id) = setup_membership_test();
    let (feature_id, issue_id) = {
        let conn = db.write().unwrap();
        let issue = crate::db::queries::create_issue(
            &conn,
            &crate::db::models::CreateIssue {
                project_id,
                title: "Work".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let feature = crate::db::queries::features::create_feature(
            &conn,
            &crate::db::models::CreateFeature {
                project_id,
                title: "Refunds".into(),
                emoji: None,
                description: String::new(),
                module_id: None,
                issue_ids: vec![],
                plan_ids: vec![],
            },
        )
        .unwrap();
        (feature.id, issue.id)
    };

    let viewer_app = app_as_user(db.clone(), &viewer);
    ok_json(json_get(&viewer_app, &format!("/api/features/{feature_id}")).await).await;
    for resp in [
        json_post(
            &viewer_app,
            &format!("/api/features/{feature_id}/issues"),
            json!({"issue_id": issue_id}),
        )
        .await,
        json_post(
            &viewer_app,
            "/api/features",
            json!({"project_id": project_id, "title": "No"}),
        )
        .await,
        json_put(
            &viewer_app,
            &format!("/api/features/{feature_id}"),
            json!({"title": "No"}),
        )
        .await,
        json_delete(&viewer_app, &format!("/api/features/{feature_id}")).await,
    ] {
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    }

    let outsider = app_as_user(db.clone(), &non_member);
    let resp = json_get(&outsider, &format!("/api/features/{feature_id}")).await;
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let resp = json_get(&outsider, &format!("/api/features/{feature_id}/activity")).await;
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let resp = json_get(&outsider, &format!("/api/features?project_id={project_id}")).await;
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let list = ok_json(json_get(&outsider, "/api/features").await).await;
    assert_eq!(
        list,
        json!([]),
        "the cross-project list leaves unreadable projects out"
    );

    let realtime = crate::realtime::RealtimeHub::new();
    let mut events = realtime.subscribe();
    let maintainer_app = app_as_user_with_realtime(db.clone(), &maintainer, realtime);
    let linked = ok_json(
        json_post(
            &maintainer_app,
            &format!("/api/features/{feature_id}/issues"),
            json!({"issue_id": issue_id}),
        )
        .await,
    )
    .await;
    assert_eq!(linked["issue_count"], 1);
    let mut kinds = Vec::new();
    for _ in 0..2 {
        let event = tokio::time::timeout(std::time::Duration::from_secs(1), events.recv())
            .await
            .unwrap()
            .unwrap();
        let axum::extract::ws::Message::Text(text) = event.message else {
            panic!("expected a text event");
        };
        let event: Value = serde_json::from_str(&text).unwrap();
        kinds.push(event["type"].as_str().unwrap().to_string());
    }
    assert_eq!(kinds, ["project.updated", "issue.updated"]);
}

#[tokio::test]
async fn a_repeated_create_with_the_same_key_is_replayed() {
    let app = test_app();
    let (project_id, _) = seed_project(&app).await;
    let body = json!({"project_id": project_id, "title": "Refunds"});
    let send = || {
        app.clone().oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/features")
                .header("content-type", "application/json")
                .header("idempotency-key", "feature-create-1")
                .body(axum::body::Body::from(serde_json::to_vec(&body).unwrap()))
                .unwrap(),
        )
    };
    let first = ok_json(send().await.unwrap()).await;
    let second = send().await.unwrap();
    assert_eq!(second.headers().get("idempotent-replayed").unwrap(), "true");
    assert_eq!(parse_json(second).await["id"], first["id"]);
    let list =
        ok_json(json_get(&app, &format!("/api/features?project_id={project_id}")).await).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
}
