//! LIF-147 / LIF-506: assignment over REST and the attention listing.

use axum::http::StatusCode;

use crate::api::test_helpers::*;

async fn issue(
    app: &axum::Router,
    project_id: i64,
    title: &str,
    assignees: serde_json::Value,
) -> serde_json::Value {
    let resp = json_post(
        app,
        "/api/issues",
        serde_json::json!({
            "project_id": project_id, "title": title, "status": "todo", "assignees": assignees
        }),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    parse_json(resp).await
}

fn usernames(issue: &serde_json::Value) -> Vec<String> {
    issue["assignees"]
        .as_array()
        .map(|list| {
            list.iter()
                .map(|a| a["username"].as_str().unwrap().to_string())
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test]
async fn assignment_round_trips_and_filters_over_rest() {
    let (db, _admin, lead, maintainer, viewer, _outsider, project_id) = setup_membership_test();
    let app = app_as_user(db.clone(), &maintainer);

    let mine = issue(&app, project_id, "Mine", serde_json::json!(["me"])).await;
    assert_eq!(mine["needs_human"], true);
    assert_eq!(usernames(&mine), ["maintainer"]);

    let anyone = issue(&app, project_id, "Anyone", serde_json::json!(["human"])).await;
    assert_eq!(anyone["needs_human"], true);
    assert!(anyone.get("assignees").is_none(), "{anyone}");

    let free = issue(&app, project_id, "Free", serde_json::json!(null)).await;
    assert_eq!(free["needs_human"], false);

    let id = free["id"].as_i64().unwrap();
    let updated = parse_json(
        json_put(
            &app,
            &format!("/api/issues/{id}"),
            serde_json::json!({"assignees": ["lead", "@Viewer"]}),
        )
        .await,
    )
    .await;
    assert_eq!(usernames(&updated), ["lead", "viewer"]);

    let list = |filter: &'static str| {
        let app = app.clone();
        async move {
            let rows = parse_json(
                json_get(
                    &app,
                    &format!("/api/issues?project_id={project_id}&assignee={filter}"),
                )
                .await,
            )
            .await;
            rows.as_array()
                .unwrap()
                .iter()
                .map(|row| row["title"].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(list("me").await, ["Mine"]);
    assert_eq!(list("lead").await, ["Free"]);
    let mut human = list("human").await;
    human.sort();
    assert_eq!(human, ["Anyone", "Free", "Mine"]);
    assert!(list("none").await.is_empty());

    // Clearing hands it back to agents.
    let cleared = parse_json(
        json_put(
            &app,
            &format!("/api/issues/{id}"),
            serde_json::json!({"assignees": []}),
        )
        .await,
    )
    .await;
    assert_eq!(cleared["needs_human"], false);
    assert_eq!(list("none").await, ["Free"]);

    // The web read model carries it.
    let index =
        parse_json(json_get(&app, &format!("/api/projects/{project_id}/index")).await).await;
    let rows = index["issues"].as_array().unwrap();
    let mine_row = rows.iter().find(|row| row["title"] == "Mine").unwrap();
    assert_eq!(mine_row["needs_human"], true);
    assert_eq!(usernames(mine_row), ["maintainer"]);

    let _ = (lead, viewer);
}

#[tokio::test]
async fn invalid_assignments_are_client_errors() {
    let (db, _admin, _lead, maintainer, _viewer, outsider, project_id) = setup_membership_test();
    let app = app_as_user(db.clone(), &maintainer);
    let target = issue(&app, project_id, "Target", serde_json::json!(null)).await;
    let uri = format!("/api/issues/{}", target["id"]);
    for (body, needle) in [
        (serde_json::json!(["non_member"]), "not a member"),
        (serde_json::json!(["human", "lead"]), "not both"),
        (serde_json::json!(["ghost"]), "no active user named 'ghost'"),
    ] {
        let resp = json_put(&app, &uri, serde_json::json!({ "assignees": body })).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        let text = parse_json(resp).await.to_string();
        assert!(text.contains(needle), "{text}");
    }
    let _ = outsider;
}

#[tokio::test]
async fn viewers_cannot_assign() {
    let (db, _admin, _lead, maintainer, viewer, _outsider, project_id) = setup_membership_test();
    let target = issue(
        &app_as_user(db.clone(), &maintainer),
        project_id,
        "Target",
        serde_json::json!(null),
    )
    .await;
    let resp = json_put(
        &app_as_user(db.clone(), &viewer),
        &format!("/api/issues/{}", target["id"]),
        serde_json::json!({"assignees": ["me"]}),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn attention_lists_what_waits_on_the_caller_in_visible_projects() {
    let (db, admin, lead, maintainer, viewer, _outsider, project_id) = setup_membership_test();
    let app = app_as_user(db.clone(), &maintainer);
    issue(&app, project_id, "Assigned", serde_json::json!(["viewer"])).await;
    issue(&app, project_id, "Anyone", serde_json::json!(["human"])).await;
    let done = issue(&app, project_id, "Done", serde_json::json!(["viewer"])).await;
    json_put(
        &app,
        &format!("/api/issues/{}", done["id"]),
        serde_json::json!({"status": "done"}),
    )
    .await;
    let waiting = issue(&app, project_id, "Waits", serde_json::json!(null)).await;
    let resp = json_post(
        &app,
        &format!("/api/issues/{}/waits", waiting["id"]),
        serde_json::json!({"user": "viewer"}),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);

    // A project the viewer cannot see, with an issue for any human.
    let admin_app = app_as_user(db.clone(), &admin);
    let hidden = parse_json(
        json_post(
            &admin_app,
            "/api/projects",
            serde_json::json!({"name": "Hidden", "identifier": "HID"}),
        )
        .await,
    )
    .await;
    issue(
        &admin_app,
        hidden["id"].as_i64().unwrap(),
        "Secret",
        serde_json::json!(["human"]),
    )
    .await;

    let titles = |group: &serde_json::Value| -> Vec<String> {
        group
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["title"].as_str().unwrap().to_string())
            .collect()
    };
    let attention =
        parse_json(json_get(&app_as_user(db.clone(), &viewer), "/api/issues/attention").await)
            .await;
    assert_eq!(titles(&attention["assigned"]), ["Assigned"]);
    assert_eq!(titles(&attention["human"]), ["Anyone"]);
    assert_eq!(titles(&attention["waiting"]), ["Waits"]);

    let mut admin_human =
        titles(&parse_json(json_get(&admin_app, "/api/issues/attention").await).await["human"]);
    admin_human.sort();
    assert_eq!(admin_human, ["Anyone", "Secret"]);
    let _ = lead;
}

const ATTENTION: &str = "/api/issues/attention";

async fn read(app: &axum::Router, uri: &str) -> serde_json::Value {
    let resp = json_get(app, uri).await;
    assert_eq!(resp.status(), StatusCode::OK, "{uri}");
    parse_json(resp).await
}

/// The titles in one group, sorted: rows made in the same second tie.
fn sorted_titles(attention: &serde_json::Value, group: &str) -> Vec<String> {
    let mut titles: Vec<String> = attention[group]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["title"].as_str().unwrap().to_string())
        .collect();
    titles.sort();
    titles
}

#[tokio::test]
async fn hiding_blocked_issues_follows_blockers_the_caller_cannot_see() {
    let (db, admin, _lead, _maintainer, viewer, _outsider, project_id) = setup_membership_test();
    let app = app_as_user(db.clone(), &admin);
    let me = app_as_user(db.clone(), &viewer);
    let secret = parse_json(
        json_post(
            &app,
            "/api/projects",
            serde_json::json!({"name": "Hidden", "identifier": "HID"}),
        )
        .await,
    )
    .await["id"]
        .as_i64()
        .unwrap();
    let blocker = issue(&app, secret, "Blocker", serde_json::json!(null)).await;
    let post = |uri: String, body: serde_json::Value| {
        let app = app.clone();
        async move {
            let resp = json_post(&app, &uri, body).await;
            assert_eq!(resp.status(), StatusCode::OK, "{uri}");
        }
    };

    issue(&app, project_id, "Free", serde_json::json!(["viewer"])).await;
    let dated = issue(&app, project_id, "Dated", serde_json::json!(["viewer"])).await;
    post(
        format!("/api/issues/{}/waits", dated["id"]),
        serde_json::json!({"from": "2999-01-01"}),
    )
    .await;
    post(
        format!("/api/issues/{}/claim", dated["id"]),
        serde_json::json!({}),
    )
    .await;
    let mine = issue(&app, project_id, "Mine", serde_json::json!(["viewer"])).await;
    let anyone = issue(&app, project_id, "Anyone", serde_json::json!(["human"])).await;
    let asked = issue(&app, project_id, "Asked", serde_json::json!(["viewer"])).await;
    post(
        format!("/api/issues/{}/waits", asked["id"]),
        serde_json::json!({"user": "viewer"}),
    )
    .await;
    for blocked in [&mine, &anyone, &asked] {
        post(
            "/api/issues/link".into(),
            serde_json::json!({
                "source": blocker["identifier"], "target": blocked["identifier"],
                "relation_type": "blocks"
            }),
        )
        .await;
    }

    let all = ["Asked", "Dated", "Free", "Mine"];
    let default = read(&me, ATTENTION).await;
    assert_eq!(sorted_titles(&default, "assigned"), all);
    assert!(default.get("hidden").is_none());

    // A cancelled blocker still blocks. Date waits and claims never hide an
    // issue, and neither does a blocker when someone is waiting on the caller.
    let hide = format!("{ATTENTION}?hide_blocked=true");
    let status = format!("/api/issues/{}", blocker["id"]);
    for state in ["todo", "cancelled"] {
        json_put(&app, &status, serde_json::json!({"status": state})).await;
        let read = read(&me, &hide).await;
        assert_eq!(
            sorted_titles(&read, "assigned"),
            ["Asked", "Dated", "Free"],
            "{state}"
        );
        assert!(sorted_titles(&read, "human").is_empty());
        assert_eq!(sorted_titles(&read, "waiting"), ["Asked"]);
        assert_eq!(
            read["hidden"],
            serde_json::json!({
                "assigned": [{"id": mine["id"], "updated_at": hidden_stamp(&default, "assigned", &mine)}],
                "human": [{"id": anyone["id"], "updated_at": hidden_stamp(&default, "human", &anyone)}],
            })
        );
        assert!(!read.to_string().contains("HID-"), "{read}");
    }

    json_put(&app, &status, serde_json::json!({"status": "done"})).await;
    let back = read(&me, &hide).await;
    assert_eq!(sorted_titles(&back, "assigned"), all);
    assert_eq!(sorted_titles(&back, "human"), ["Anyone"]);
    assert_eq!(
        back["hidden"],
        serde_json::json!({"assigned": [], "human": []})
    );
}

/// `updated_at` as the unfiltered listing shows it.
fn hidden_stamp(
    listing: &serde_json::Value,
    group: &str,
    issue: &serde_json::Value,
) -> serde_json::Value {
    let rows = listing[group].as_array().unwrap();
    rows.iter().find(|row| row["id"] == issue["id"]).unwrap()["updated_at"].clone()
}
