use crate::api::test_helpers::*;
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt;

async fn ok_json(resp: axum::response::Response) -> Value {
    let status = resp.status();
    let body = parse_json(resp).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

async fn post(app: &axum::Router, uri: &str, body: Value) -> Value {
    ok_json(json_post(app, uri, body).await).await
}

async fn get(app: &axum::Router, uri: &str) -> Value {
    ok_json(json_get(app, uri).await).await
}

async fn new_issue(app: &axum::Router, project_id: i64, title: &str) -> i64 {
    post(
        app,
        "/api/issues",
        json!({"project_id": project_id, "title": title}),
    )
    .await["id"]
        .as_i64()
        .unwrap()
}

fn scope(milestone: &Value) -> Vec<&str> {
    milestone["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["identifier"].as_str().unwrap())
        .collect()
}

fn keyed_post(uri: &str, key: &str) -> axum::http::Request<axum::body::Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/json")
        .header("idempotency-key", key)
        .body(axum::body::Body::empty())
        .unwrap()
}

#[tokio::test]
async fn standalone_issues_work_without_any_milestone() {
    let app = test_app();
    let (project_id, _) = seed_project(&app).await;
    let issue_id = new_issue(&app, project_id, "Fix the Refund label").await;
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
    assert!(closed.get("milestones").is_none(), "{closed}");
    assert_eq!(
        get(&app, &format!("/api/milestones?project_id={project_id}")).await,
        json!([])
    );
    assert_eq!(
        get(&app, &format!("/api/milestones?issue_id={issue_id}")).await,
        json!([])
    );
}

/// The LIF-507 proof over REST: a pilot of ordinary Issues, no Features.
#[tokio::test]
async fn a_pilot_is_assembled_activated_changed_and_completed_explicitly() {
    let app = test_app();
    let (project_id, _) = seed_project(&app).await;
    let retry = new_issue(&app, project_id, "Retry pays twice").await;
    let ledger = new_issue(&app, project_id, "Ledger check").await;
    let receipt = new_issue(&app, project_id, "Receipt copy").await;

    let pilot = post(
        &app,
        "/api/milestones",
        json!({
            "project_id": project_id,
            "title": "Refunds pilot",
            "goal": "Ten pilot stores, one credit per refund.",
            "target_date": "2027-03-31",
            "issue_ids": [retry, ledger, receipt],
        }),
    )
    .await;
    assert_eq!(pilot["identifier"], "TST-MS-1");
    assert_eq!(pilot["status"], "planned");
    assert_eq!(pilot["figures"]["baseline"], Value::Null);
    assert_eq!(pilot["figures"]["scope"], 3);
    let id = pilot["id"].as_i64().unwrap();
    let base = format!("/api/milestones/{id}");

    // Work started before activation leaves no baseline behind.
    ok_json(
        json_put(
            &app,
            &format!("/api/issues/{retry}"),
            json!({"status": "active"}),
        )
        .await,
    )
    .await;
    let read = get(&app, &base).await;
    assert_eq!(read["activated_at"], Value::Null);
    assert_eq!(read["issues"][0]["in_baseline"], false);

    let active = post(&app, &format!("{base}/activate"), json!({})).await;
    assert_eq!(active["status"], "active");
    assert_eq!(active["figures"]["baseline"], 3);
    assert_eq!(active["issues"][0]["baseline_status"], "active");
    let again = json_post(&app, &format!("{base}/activate"), json!({})).await;
    assert_eq!(again.status(), StatusCode::CONFLICT);

    let store = new_issue(&app, project_id, "Pilot store list").await;
    post(&app, &format!("{base}/issues"), json!({"issue_id": store})).await;
    ok_json(
        json_put(
            &app,
            &format!("/api/issues/{receipt}"),
            json!({"status": "done"}),
        )
        .await,
    )
    .await;
    let changed = ok_json(json_delete(&app, &format!("{base}/issues/{receipt}")).await).await;
    assert_eq!(scope(&changed), ["TST-1", "TST-2", "TST-4"]);
    assert_eq!(changed["figures"]["added"], 1);
    assert_eq!(changed["figures"]["removed"], 1);
    assert_eq!(changed["figures"]["delivered"], 0);
    assert_eq!(changed["removed"][0]["identifier"], "TST-3");
    assert_eq!(changed["removed"][0]["status"], "done");

    // A shared Plan: review, choose, count the retry Issue once.
    let shared = post(
        &app,
        "/api/plans",
        json!({
            "project_id": project_id,
            "title": "Safe retries",
            "steps": [
                {"title": "Reuse ID", "issue_id": retry},
                {"title": "Explore", "steps": [{"title": "Notes"}]},
            ],
        }),
    )
    .await;
    let plan_id = shared["id"].as_i64().unwrap();
    let preview = get(&app, &format!("{base}/plans/{plan_id}/preview")).await;
    assert_eq!(preview["linked"], false);
    assert_eq!(preview["issues"].as_array().unwrap().len(), 1);
    assert_eq!(preview["issues"][0]["in_scope"], true);
    let linked = post(
        &app,
        &format!("{base}/plans"),
        json!({"plan_id": plan_id, "issue_ids": [retry]}),
    )
    .await;
    assert_eq!(linked["figures"]["scope"], 3);
    assert_eq!(linked["plans"][0]["chosen_count"], 1);
    let kinds: Vec<&str> = linked["issues"][0]["sources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["direct", "plan"]);

    // Every Issue done: the milestone stays active until someone completes it.
    for issue in [retry, ledger, store] {
        ok_json(
            json_put(
                &app,
                &format!("/api/issues/{issue}"),
                json!({"status": "done"}),
            )
            .await,
        )
        .await;
    }
    let all_done = get(&app, &base).await;
    assert_eq!(all_done["status"], "active");
    assert_eq!(all_done["figures"]["delivered"], 3);
    assert_eq!(all_done["figures"]["baseline_delivered"], 2);

    let completed = post(&app, &format!("{base}/complete"), json!({})).await;
    assert_eq!(completed["status"], "completed");
    assert_eq!(completed["figures_final"], true);
    assert!(completed["closed_at"].is_string());
    let resp = json_post(
        &app,
        &format!("{base}/issues"),
        json!({"issue_id": receipt}),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::CONFLICT);

    let feed = get(&app, &format!("{base}/activity")).await;
    let text = feed.to_string();
    assert!(text.contains("\"completed\""), "{feed}");
    assert!(text.contains("TST-PLAN-1"), "{feed}");
    let resolved = get(&app, "/api/milestones/resolve/TST-MS-1").await;
    assert_eq!(resolved["id"], id);
}

#[tokio::test]
async fn a_feature_link_brings_no_backlog_and_bad_input_is_refused() {
    let app = test_app();
    let (project_id, _) = seed_project(&app).await;
    let retry = new_issue(&app, project_id, "Retry").await;
    let redesign = new_issue(&app, project_id, "Receipt redesign").await;
    let feature = post(
        &app,
        "/api/features",
        json!({"project_id": project_id, "title": "Refunds", "issue_ids": [retry, redesign]}),
    )
    .await;
    let feature_id = feature["id"].as_i64().unwrap();
    let pilot = post(
        &app,
        "/api/milestones",
        json!({"project_id": project_id, "title": "Pilot", "feature_ids": [feature_id]}),
    )
    .await;
    assert_eq!(pilot["feature_count"], 1);
    assert_eq!(pilot["figures"]["scope"], 0);
    let id = pilot["id"].as_i64().unwrap();
    let base = format!("/api/milestones/{id}");

    let chosen = post(
        &app,
        &format!("{base}/features"),
        json!({"feature_id": feature_id, "issue_ids": [retry]}),
    )
    .await;
    assert_eq!(scope(&chosen), ["TST-1"]);
    let by_feature = get(&app, &format!("/api/milestones?feature_id={feature_id}")).await;
    assert_eq!(by_feature.as_array().unwrap().len(), 1);

    let removed = ok_json(json_delete(&app, &format!("{base}/features/{feature_id}")).await).await;
    assert_eq!(removed["figures"]["scope"], 0);
    let missing = json_delete(&app, &format!("{base}/features/{feature_id}")).await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);

    for (uri, body, status) in [
        (
            "/api/milestones".to_string(),
            json!({"project_id": project_id, "title": "Bad", "target_date": "soon"}),
            StatusCode::BAD_REQUEST,
        ),
        (
            format!("{base}/issues"),
            json!({"issue_id": 99999}),
            StatusCode::NOT_FOUND,
        ),
        (format!("{base}/complete"), json!({}), StatusCode::CONFLICT),
    ] {
        let resp = json_post(&app, &uri, body).await;
        assert_eq!(resp.status(), status, "{uri}");
    }
    let resp = json_get(&app, "/api/milestones?status=shipped").await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let resp = json_put(
        &app,
        &base,
        json!({"target_date": null, "title": "Pilot 2"}),
    )
    .await;
    assert_eq!(ok_json(resp).await["title"], "Pilot 2");
    let deleted = ok_json(json_delete(&app, &base).await).await;
    assert_eq!(deleted["deleted"], true);
    assert_eq!(json_get(&app, &base).await.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_retried_transition_replays_with_its_key_and_otherwise_conflicts() {
    let app = test_app();
    let (project_id, _) = seed_project(&app).await;
    let issue = new_issue(&app, project_id, "Work").await;
    let pilot = post(
        &app,
        "/api/milestones",
        json!({"project_id": project_id, "title": "Pilot", "issue_ids": [issue]}),
    )
    .await;
    let id = pilot["id"].as_i64().unwrap();
    let uri = format!("/api/milestones/{id}/activate");

    let first = ok_json(
        app.clone()
            .oneshot(keyed_post(&uri, "activate-1"))
            .await
            .unwrap(),
    )
    .await;
    let other = new_issue(&app, project_id, "Late").await;
    post(
        &app,
        &format!("/api/milestones/{id}/issues"),
        json!({"issue_id": other}),
    )
    .await;
    let replay = app
        .clone()
        .oneshot(keyed_post(&uri, "activate-1"))
        .await
        .unwrap();
    assert_eq!(replay.headers().get("idempotent-replayed").unwrap(), "true");
    let replay = parse_json(replay).await;
    assert_eq!(replay["activated_at"], first["activated_at"]);
    let fresh = app
        .clone()
        .oneshot(keyed_post(&uri, "activate-2"))
        .await
        .unwrap();
    assert_eq!(fresh.status(), StatusCode::CONFLICT);

    let now = get(&app, &format!("/api/milestones/{id}")).await;
    assert_eq!(
        now["figures"]["baseline"], 1,
        "the baseline was never retaken"
    );
    assert_eq!(now["figures"]["added"], 1);
}

#[tokio::test]
async fn reads_follow_project_access_and_writes_need_maintainer() {
    let (db, _admin, _lead, maintainer, viewer, non_member, project_id) = setup_membership_test();
    let (milestone_id, issue_id, hidden_id) = {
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
        // A blocker in a project the viewer cannot read.
        let hidden = crate::db::queries::create_project(
            &conn,
            &crate::db::models::CreateProject {
                name: "Hidden".into(),
                identifier: "HID".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let blocker = crate::db::queries::create_issue(
            &conn,
            &crate::db::models::CreateIssue {
                project_id: hidden.id,
                title: "Secret blocker".into(),
                ..Default::default()
            },
        )
        .unwrap();
        crate::db::queries::link_issues(&conn, blocker.id, issue.id, "blocks").unwrap();
        let milestone = crate::db::queries::milestones::create_milestone(
            &conn,
            &crate::db::models::CreateMilestone {
                project_id,
                title: "Pilot".into(),
                goal: String::new(),
                start_date: None,
                target_date: None,
                issue_ids: vec![issue.id],
                plan_ids: vec![],
                feature_ids: vec![],
                checks: vec![],
            },
        )
        .unwrap();
        (milestone.id, issue.id, hidden.id)
    };
    let base = format!("/api/milestones/{milestone_id}");

    let viewer_app = app_as_user(db.clone(), &viewer);
    let read = get(&viewer_app, &base).await;
    assert_eq!(read["figures"]["blocked"], 1);
    assert_eq!(
        read["issues"][0]["blocked_by"],
        json!([]),
        "a blocker in an unreadable project is left out"
    );
    for resp in [
        json_post(
            &viewer_app,
            "/api/milestones",
            json!({"project_id": project_id, "title": "No"}),
        )
        .await,
        json_put(&viewer_app, &base, json!({"title": "No"})).await,
        json_post(
            &viewer_app,
            &format!("{base}/issues"),
            json!({"issue_id": issue_id}),
        )
        .await,
        json_delete(&viewer_app, &format!("{base}/issues/{issue_id}")).await,
        json_post(&viewer_app, &format!("{base}/activate"), json!({})).await,
        json_post(&viewer_app, &format!("{base}/cancel"), json!({})).await,
        json_delete(&viewer_app, &base).await,
    ] {
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    }

    let outsider = app_as_user(db.clone(), &non_member);
    for uri in [
        base.clone(),
        format!("{base}/activity"),
        format!("/api/milestones?project_id={project_id}"),
    ] {
        assert_eq!(
            json_get(&outsider, &uri).await.status(),
            StatusCode::FORBIDDEN,
            "{uri}"
        );
    }
    assert_eq!(get(&outsider, "/api/milestones").await, json!([]));

    let realtime = crate::realtime::RealtimeHub::new();
    let mut events = realtime.subscribe();
    let maintainer_app = app_as_user_with_realtime(db.clone(), &maintainer, realtime);
    let activate = || keyed_post(&format!("{base}/activate"), "private-blocker");
    let active = ok_json(maintainer_app.clone().oneshot(activate()).await.unwrap()).await;
    assert_eq!(active["status"], "active");
    assert_eq!(active["activated_by"], maintainer.username.as_str());
    assert_eq!(active["issues"][0]["blocked_by"], json!([]));
    let retry = maintainer_app.clone().oneshot(activate()).await.unwrap();
    assert_eq!(retry.headers()["idempotent-replayed"], "true");
    assert_eq!(ok_json(retry).await, active);
    let event = tokio::time::timeout(std::time::Duration::from_secs(1), events.recv())
        .await
        .unwrap()
        .unwrap();
    let axum::extract::ws::Message::Text(text) = event.message else {
        panic!("expected a text event");
    };
    let event: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(event["type"], "project.updated");

    // A retry must neither reveal a previously hidden blocker nor keep a
    // readable blocker after the caller loses access to its project.
    {
        let conn = db.write().unwrap();
        crate::db::queries::members::add_member(&conn, hidden_id, maintainer.id, "viewer").unwrap();
    }
    assert_eq!(
        ok_json(maintainer_app.clone().oneshot(activate()).await.unwrap()).await,
        active
    );
    let cancel = || keyed_post(&format!("{base}/cancel"), "visible-blocker");
    let cancelled = ok_json(maintainer_app.clone().oneshot(cancel()).await.unwrap()).await;
    assert_eq!(
        cancelled["issues"][0]["blocked_by"][0]["title"],
        "Secret blocker"
    );
    {
        let conn = db.write().unwrap();
        crate::db::queries::members::remove_member(&conn, hidden_id, maintainer.id).unwrap();
    }
    let retry = maintainer_app.oneshot(cancel()).await.unwrap();
    assert_eq!(retry.headers()["idempotent-replayed"], "true");
    let redacted = ok_json(retry).await;
    assert_eq!(redacted["issues"][0]["blocked_by"], json!([]));
    assert_eq!(redacted["figures"], cancelled["figures"]);
}

/// The LIF-527 proof over REST.
#[tokio::test]
async fn a_failed_check_holds_a_finished_pilot_open_until_it_passes() {
    let app = test_app();
    let (project_id, _) = seed_project(&app).await;
    let retry = new_issue(&app, project_id, "Retry pays twice").await;
    let pilot = post(
        &app,
        "/api/milestones",
        json!({
            "project_id": project_id,
            "title": "Refunds pilot",
            "issue_ids": [retry],
            "checks": [{"title": "Replay 100 retries per store", "description": "One credit per request"}],
        }),
    )
    .await;
    let id = pilot["id"].as_i64().unwrap();
    let base = format!("/api/milestones/{id}");
    let check_id = pilot["checks"][0]["id"].as_i64().unwrap();
    assert_eq!(pilot["checks"][0]["identifier"], "TST-MS-1-C1");
    assert_eq!(pilot["checks"][0]["required"], true);
    assert_eq!(pilot["check_summary"]["blocking"], 1);
    post(&app, &format!("{base}/activate"), json!({})).await;
    ok_json(
        json_put(
            &app,
            &format!("/api/issues/{retry}"),
            json!({"status": "done"}),
        )
        .await,
    )
    .await;

    let failed = post(
        &app,
        &format!("{base}/checks/{check_id}/results"),
        json!({
            "result": "failed",
            "note": "Store 7 got two credits.",
            "url": "https://ci.example.test/runs/42",
        }),
    )
    .await;
    assert_eq!(failed["figures"]["open"], 0);
    assert_eq!(failed["can_complete"], false);
    let resp = json_post(&app, &format!("{base}/complete"), json!({})).await;
    assert_eq!(resp.status(), StatusCode::CONFLICT);
    let message = parse_json(resp).await.to_string();
    assert!(message.contains("TST-MS-1-C1 (failed)"), "{message}");

    // A fresh read: the failure, its evidence and its verifier.
    let read = get(&app, &format!("{base}/checks/{check_id}")).await;
    assert_eq!(read["result"], "failed");
    assert_eq!(read["history"][0]["note"], "Store 7 got two credits.");
    assert_eq!(read["history"][0]["url"], "https://ci.example.test/runs/42");
    assert_eq!(read["history"][0]["verified_by"], "test-admin");

    let resp = json_put(
        &app,
        &format!("{base}/checks/{check_id}"),
        json!({"required": false}),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::CONFLICT);
    let resp = json_delete(&app, &format!("{base}/checks/{check_id}")).await;
    assert_eq!(resp.status(), StatusCode::CONFLICT);
    let resp = json_post(
        &app,
        &format!("{base}/checks/{check_id}/results"),
        json!({"result": "passed", "url": "ftp://example.test/report"}),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    let passed = post(
        &app,
        &format!("{base}/checks/{check_id}/results"),
        json!({"result": "passed", "note": "One credit at all ten stores."}),
    )
    .await;
    assert_eq!(
        passed["status"], "active",
        "passing the last check is not delivery"
    );
    assert_eq!(passed["can_complete"], true);
    let completed = post(&app, &format!("{base}/complete"), json!({})).await;
    assert_eq!(completed["status"], "completed");
    assert_eq!(completed["checks"][0]["history"][1]["result"], "failed");

    let resp = json_post(
        &app,
        &format!("{base}/checks/{check_id}/results"),
        json!({"result": "failed"}),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::CONFLICT);
    let feed = get(&app, &format!("{base}/activity")).await.to_string();
    assert!(feed.contains("check C1"), "{feed}");
}

#[tokio::test]
async fn check_writes_need_maintainer_and_evidence_follows_the_milestone() {
    let (db, _admin, _lead, maintainer, viewer, non_member, project_id) = setup_membership_test();
    let (milestone_id, check_id, upload) = {
        let conn = db.write().unwrap();
        let milestone = crate::db::queries::milestones::create_milestone(
            &conn,
            &crate::db::models::CreateMilestone {
                project_id,
                title: "Pilot".into(),
                goal: String::new(),
                start_date: None,
                target_date: None,
                issue_ids: vec![],
                plan_ids: vec![],
                feature_ids: vec![],
                checks: vec![crate::db::models::CreateMilestoneCheck {
                    title: "Replay retries".into(),
                    description: String::new(),
                    required: true,
                }],
            },
        )
        .unwrap();
        let upload = crate::db::queries::attachments::create_attachment(
            &conn,
            &"cd".repeat(32),
            "report.pdf",
            "application/pdf",
            10,
            Some(maintainer.id),
        )
        .unwrap();
        (milestone.id, milestone.checks[0].id, upload)
    };
    let base = format!("/api/milestones/{milestone_id}");
    let uploaded_by_maintainer = |attachment: &crate::db::models::Attachment| {
        crate::api::attachments::authorize_read(
            &db,
            &Some(crate::resolve_caller::ResolvedIdentity {
                user: crate::db::models::AuthUser {
                    id: viewer.id,
                    username: viewer.username.clone(),
                    display_name: viewer.display_name.clone(),
                    is_admin: false,
                },
                transport: crate::actor::Transport::Web,
            }),
            attachment,
        )
    };
    assert!(
        uploaded_by_maintainer(&upload).is_err(),
        "an unlinked upload is private to its uploader"
    );

    let viewer_app = app_as_user(db.clone(), &viewer);
    for resp in [
        json_post(
            &viewer_app,
            &format!("{base}/checks"),
            json!({"title": "No"}),
        )
        .await,
        json_put(
            &viewer_app,
            &format!("{base}/checks/{check_id}"),
            json!({"title": "No"}),
        )
        .await,
        json_delete(&viewer_app, &format!("{base}/checks/{check_id}")).await,
        json_post(
            &viewer_app,
            &format!("{base}/checks/{check_id}/results"),
            json!({"result": "passed"}),
        )
        .await,
    ] {
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    }
    let outsider = app_as_user(db.clone(), &non_member);
    assert_eq!(
        json_get(&outsider, &format!("{base}/checks/{check_id}"))
            .await
            .status(),
        StatusCode::FORBIDDEN
    );

    let maintainer_app = app_as_user(db.clone(), &maintainer);
    let recorded = post(
        &maintainer_app,
        &format!("{base}/checks/{check_id}/results"),
        json!({"result": "failed", "note": "see report", "attachment_id": upload.id}),
    )
    .await;
    let evidence = &recorded["checks"][0]["history"][0];
    assert_eq!(evidence["attachment"]["id"], upload.id);
    assert_eq!(evidence["verified_by"], maintainer.username.as_str());

    // The viewer reads the milestone, so the viewer can open its evidence.
    let read = get(&viewer_app, &format!("{base}/checks/{check_id}")).await;
    assert_eq!(read["history"][0]["attachment"]["filename"], "report.pdf");
    assert!(uploaded_by_maintainer(&upload).is_ok());

    let added = post(
        &maintainer_app,
        &format!("{base}/checks"),
        json!({"title": "Support sign-off", "required": false}),
    )
    .await;
    assert_eq!(added["checks"][1]["identifier"], "MEM-MS-1-C2");
    assert_eq!(added["check_summary"]["total"], 2);
}
