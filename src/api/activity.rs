//! LIF-156: REST read surface for the audit log (captured in migration
//! 018's triggers — see queries::activity for the read layer).

use axum::{
    Extension,
    extract::{Json, Path, Query, State},
};

use crate::authz;
use crate::db::queries::activity::{ActivityScope, ActivityStart, actor_stats, list_activity_for};
use crate::db::{
    DbPool,
    models::{ActivityFeed, ActorStat},
};
use crate::error::LificError;

use super::with_read;

/// Resolve the `project_id` an activity scope belongs to, for the
/// `Viewer` gate (LIF-197 scope item 2: single-resource reads resolve
/// project_id from the target then check). Workspace-level pages
/// (`project_id = None`) fall back to admin-only.
fn require_scope_viewer(
    db: &DbPool,
    identity: &Option<crate::resolve_caller::ResolvedIdentity>,
    scope: &ActivityScope,
) -> Result<(), LificError> {
    let project_id: Option<i64> = match *scope {
        ActivityScope::Issue(id) => {
            Some(with_read(db, |conn| crate::db::queries::get_issue(conn, id))?.project_id)
        }
        ActivityScope::Page(id) => {
            with_read(db, |conn| crate::db::queries::get_page(conn, id))?.project_id
        }
        ActivityScope::Plan(id) => {
            Some(with_read(db, |conn| crate::db::queries::plans::get_plan(conn, id))?.project_id)
        }
        ActivityScope::Feature(id) => Some(with_read(db, |conn| {
            crate::db::queries::features::feature_project_id(conn, id)
        })?),
        ActivityScope::Milestone(id) => Some(with_read(db, |conn| {
            crate::db::queries::milestones::milestone_project_id(conn, id)
        })?),
        ActivityScope::Project(id) | ActivityScope::ProjectActor { project: id, .. } => Some(id),
    };
    authz::require_read_or_workspace(db, identity, project_id)
}

/// LIF-583: the scope gate says the caller may read the feed; this reads
/// only the rows of it they may see.
fn read_feed(
    db: &DbPool,
    identity: &Option<crate::resolve_caller::ResolvedIdentity>,
    scope: ActivityScope,
    q: &ActivityQuery,
) -> Result<Json<ActivityFeed>, LificError> {
    let access = authz::activity_access(db, identity)?;
    let start = q
        .after_id
        .map_or(ActivityStart::Newest, ActivityStart::AfterId);
    with_read(db, |conn| {
        list_activity_for(conn, scope, &access, start, q.limit, q.offset)
    })
    .map(Json)
}

#[derive(Debug, serde::Deserialize)]
pub(super) struct ActivityQuery {
    /// Resume after the entry with this id, oldest first.
    pub after_id: Option<i64>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

/// GET /api/issues/{id}/activity — the issue's own edits plus its
/// comments, label attach/detach, and relation link/unlink events.
pub(super) async fn issue_activity(
    State(db): State<DbPool>,
    Extension(identity): Extension<Option<crate::resolve_caller::ResolvedIdentity>>,
    Path(id): Path<i64>,
    Query(q): Query<ActivityQuery>,
) -> Result<Json<ActivityFeed>, LificError> {
    let scope = ActivityScope::Issue(id);
    require_scope_viewer(&db, &identity, &scope)?;
    read_feed(&db, &identity, scope, &q)
}

/// GET /api/pages/{id}/activity
pub(super) async fn page_activity(
    State(db): State<DbPool>,
    Extension(identity): Extension<Option<crate::resolve_caller::ResolvedIdentity>>,
    Path(id): Path<i64>,
    Query(q): Query<ActivityQuery>,
) -> Result<Json<ActivityFeed>, LificError> {
    let scope = ActivityScope::Page(id);
    require_scope_viewer(&db, &identity, &scope)?;
    read_feed(&db, &identity, scope, &q)
}

/// GET /api/plans/{id}/activity — the plan's own edits plus every step
/// create/edit/done/move/delete and the issue-driven cascade rows.
pub(super) async fn plan_activity(
    State(db): State<DbPool>,
    Extension(identity): Extension<Option<crate::resolve_caller::ResolvedIdentity>>,
    Path(id): Path<i64>,
    Query(q): Query<ActivityQuery>,
) -> Result<Json<ActivityFeed>, LificError> {
    let scope = ActivityScope::Plan(id);
    require_scope_viewer(&db, &identity, &scope)?;
    read_feed(&db, &identity, scope, &q)
}

/// GET /api/features/{id}/activity — the feature's edits plus every Issue
/// and Plan it linked or unlinked.
pub(super) async fn feature_activity(
    State(db): State<DbPool>,
    Extension(identity): Extension<Option<crate::resolve_caller::ResolvedIdentity>>,
    Path(id): Path<i64>,
    Query(q): Query<ActivityQuery>,
) -> Result<Json<ActivityFeed>, LificError> {
    let scope = ActivityScope::Feature(id);
    require_scope_viewer(&db, &identity, &scope)?;
    read_feed(&db, &identity, scope, &q)
}

/// GET /api/milestones/{id}/activity — the milestone's edits, the Issues,
/// Plans and Features that entered or left it, and its status changes.
pub(super) async fn milestone_activity(
    State(db): State<DbPool>,
    Extension(identity): Extension<Option<crate::resolve_caller::ResolvedIdentity>>,
    Path(id): Path<i64>,
    Query(q): Query<ActivityQuery>,
) -> Result<Json<ActivityFeed>, LificError> {
    let scope = ActivityScope::Milestone(id);
    require_scope_viewer(&db, &identity, &scope)?;
    read_feed(&db, &identity, scope, &q)
}

/// GET /api/projects/{id}/activity — everything in the project, newest
/// first: issues, pages, comments, modules, labels, folders. `actor` keeps
/// one actor's rows, before paging.
pub(super) async fn project_activity(
    State(db): State<DbPool>,
    Extension(identity): Extension<Option<crate::resolve_caller::ResolvedIdentity>>,
    Path(id): Path<i64>,
    Query(q): Query<ProjectActivityQuery>,
) -> Result<Json<ActivityFeed>, LificError> {
    require_scope_viewer(&db, &identity, &ActivityScope::Project(id))?;
    let scope = match q.actor.as_deref() {
        None => ActivityScope::Project(id),
        Some(actor) => ActivityScope::ProjectActor {
            project: id,
            actor: parse_actor(actor)?,
        },
    };
    let page = ActivityQuery {
        after_id: q.after_id,
        limit: q.limit,
        offset: q.offset,
    };
    read_feed(&db, &identity, scope, &page)
}

#[derive(Debug, serde::Deserialize)]
pub(super) struct ProjectActivityQuery {
    /// Resume after the entry with this id, oldest first.
    pub after_id: Option<i64>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    /// A user id from the actors list, or `system` for writes without a user.
    pub actor: Option<String>,
}

fn parse_actor(actor: &str) -> Result<Option<i64>, LificError> {
    if actor == "system" {
        return Ok(None);
    }
    actor.parse().map(Some).map_err(|_| {
        LificError::BadRequest(format!(
            "invalid actor '{actor}'. Use a user id from the project's activity actors, or \"system\"."
        ))
    })
}

/// GET /api/projects/{id}/activity/actors — per-actor rollup, most
/// active first (LIF-158: actor rail + expanded-entry stats).
pub(super) async fn project_activity_actors(
    State(db): State<DbPool>,
    Extension(identity): Extension<Option<crate::resolve_caller::ResolvedIdentity>>,
    Path(id): Path<i64>,
) -> Result<Json<Vec<ActorStat>>, LificError> {
    authz::require_read(&db, &identity, id)?;
    let access = authz::activity_access(&db, &identity)?;
    with_read(&db, |conn| actor_stats(conn, id, &access)).map(Json)
}

#[cfg(test)]
mod tests {
    use crate::api::test_helpers::*;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    async fn get_json(app: &axum::Router, uri: &str) -> serde_json::Value {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(uri)
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        serde_json::from_slice(&bytes).unwrap()
    }

    #[tokio::test]
    async fn issue_activity_records_authenticated_web_actor() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;

        let issue = parse_json(
            json_post(
                &app,
                "/api/issues",
                serde_json::json!({ "project_id": project_id, "title": "Watch me" }),
            )
            .await,
        )
        .await;
        let issue_id = issue["id"].as_i64().unwrap();

        // Mutate via the API: status + priority.
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri(format!("/api/issues/{issue_id}"))
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(
                        serde_json::to_vec(&serde_json::json!({
                            "status": "active", "priority": "high"
                        }))
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), axum::http::StatusCode::OK);

        let feed = get_json(&app, &format!("/api/issues/{issue_id}/activity")).await;
        let items = feed["items"].as_array().unwrap();

        let status_row = items
            .iter()
            .find(|a| a["field"] == "status")
            .expect("status change audited");
        assert_eq!(status_row["old_value"], "backlog");
        assert_eq!(status_row["new_value"], "active");
        assert_eq!(status_row["action"], "update");

        assert!(items.iter().any(|a| a["field"] == "priority"));
        assert!(items.iter().any(|a| a["action"] == "create"));
        assert_eq!(feed["has_more"], false);
    }

    #[tokio::test]
    async fn project_activity_pages_with_has_more() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;

        for i in 0..5 {
            json_post(
                &app,
                "/api/issues",
                serde_json::json!({ "project_id": project_id, "title": format!("i{i}") }),
            )
            .await;
        }

        let feed = get_json(
            &app,
            &format!("/api/projects/{project_id}/activity?limit=3"),
        )
        .await;
        assert_eq!(feed["items"].as_array().unwrap().len(), 3);
        assert_eq!(feed["has_more"], true);

        let rest = get_json(
            &app,
            &format!("/api/projects/{project_id}/activity?limit=50&offset=3"),
        )
        .await;
        // 8 total (project create + its auto-seeded lead membership row
        // (LIF-199 audits `project_members`, LIF-102 defaults the creator
        // as lead) + its conventions page (LIF-524) + 5 issues) minus the 3
        // already seen.
        assert_eq!(rest["items"].as_array().unwrap().len(), 5);
        assert_eq!(rest["has_more"], false);
    }

    #[tokio::test]
    async fn activity_after_an_id_reads_forward() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        let mut issue_id = 0;
        for i in 0..4 {
            let resp = json_post(
                &app,
                "/api/issues",
                serde_json::json!({ "project_id": project_id, "title": format!("i{i}") }),
            )
            .await;
            let body = resp.into_body().collect().await.unwrap().to_bytes();
            let issue: serde_json::Value = serde_json::from_slice(&body).unwrap();
            issue_id = issue["id"].as_i64().unwrap();
        }
        let ids = |feed: &serde_json::Value| -> Vec<i64> {
            let items = feed["items"].as_array().unwrap();
            items.iter().map(|a| a["id"].as_i64().unwrap()).collect()
        };
        let uri = |query: &str| format!("/api/projects/{project_id}/activity?{query}");

        let mut oldest_first = ids(&get_json(&app, &uri("limit=200")).await);
        oldest_first.reverse();
        let from = oldest_first[1];
        let page = get_json(&app, &uri(&format!("after_id={from}&limit=2"))).await;
        assert_eq!(ids(&page), oldest_first[2..4]);
        assert_eq!(page["has_more"], true);
        let rest = get_json(&app, &uri(&format!("after_id={}", oldest_first[3]))).await;
        assert_eq!(ids(&rest), oldest_first[4..]);
        assert_eq!(rest["has_more"], false);

        let last = oldest_first.last().unwrap();
        let issue = |after: i64| format!("/api/issues/{issue_id}/activity?after_id={after}");
        assert_eq!(ids(&get_json(&app, &issue(0)).await), [*last]);
        assert!(ids(&get_json(&app, &issue(*last)).await).is_empty());
        let resp = json_get(&app, &uri("after_id=x")).await;
        assert_eq!(resp.status(), axum::http::StatusCode::BAD_REQUEST);
    }

    /// Two people's entries alternate, so a page that ignored `actor` would
    /// return the other one's.
    #[tokio::test]
    async fn activity_after_an_id_keeps_to_the_actor() {
        let (db, _, lead, maintainer, _, _, project_id) = setup_membership_test();
        let app = app_as_user(db.clone(), &maintainer);
        for i in 0..6 {
            let resp = json_post(
                &app,
                "/api/issues",
                serde_json::json!({ "project_id": project_id, "title": format!("i{i}") }),
            )
            .await;
            assert!(resp.status().is_success());
            let actor = if i % 2 == 0 { &lead } else { &maintainer };
            db.write()
                .unwrap()
                .execute(
                    "UPDATE audit_log SET actor_user_id = ?1 WHERE new_value = ?2",
                    rusqlite::params![actor.id, format!("i{i}")],
                )
                .unwrap();
        }
        let base = format!(
            "/api/projects/{project_id}/activity?actor={}",
            maintainer.id
        );
        let all = get_json(&app, &base).await;
        let labels = |feed: &serde_json::Value| -> Vec<String> {
            let items = feed["items"].as_array().unwrap();
            items.iter().map(|a| a["new_value"].to_string()).collect()
        };
        assert_eq!(labels(&all), ["\"i5\"", "\"i3\"", "\"i1\""]);

        let first = &all["items"][2]["id"];
        let page = get_json(&app, &format!("{base}&after_id={first}&limit=1")).await;
        assert_eq!(labels(&page), ["\"i3\""]);
        assert_eq!(page["has_more"], true);
        let next = &page["items"][0]["id"];
        let rest = get_json(&app, &format!("{base}&after_id={next}&limit=1")).await;
        assert_eq!(labels(&rest), ["\"i5\""]);
        assert_eq!(rest["has_more"], false);
    }

    #[tokio::test]
    async fn every_item_feed_reads_after_an_id() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        for (route, body) in [
            ("issues", serde_json::json!({ "title": "I" })),
            ("pages", serde_json::json!({ "title": "P" })),
            ("plans", serde_json::json!({ "title": "L", "steps": [] })),
            ("features", serde_json::json!({ "title": "F" })),
            ("milestones", serde_json::json!({ "title": "M" })),
        ] {
            let mut body = body;
            body["project_id"] = project_id.into();
            let resp = json_post(&app, &format!("/api/{route}"), body).await;
            assert!(resp.status().is_success(), "{route}: {}", resp.status());
            let bytes = resp.into_body().collect().await.unwrap().to_bytes();
            let made: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            let base = format!("/api/{route}/{}/activity", made["id"]);

            let mut all = get_json(&app, &base).await["items"].clone();
            let newest = all[0]["id"].clone();
            assert!(newest.is_i64(), "{route} records its creation");
            all.as_array_mut().unwrap().reverse();
            let forward = get_json(&app, &format!("{base}?after_id=0")).await;
            assert_eq!(forward["items"], all, "{route}");
            let rest = get_json(&app, &format!("{base}?after_id={newest}")).await;
            assert_eq!(rest["items"], serde_json::json!([]), "{route}");
        }
    }

    #[tokio::test]
    async fn project_activity_filters_by_actor_and_rejects_anything_else() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        let uri = |query: &str| format!("/api/projects/{project_id}/activity?{query}");

        let all = get_json(&app, &uri("limit=200")).await;
        let system = get_json(&app, &uri("limit=200&actor=system")).await;
        assert_eq!(system["items"], all["items"], "unscoped test writes");
        let nobody = get_json(&app, &uri("actor=424242")).await;
        assert_eq!(nobody["items"].as_array().unwrap().len(), 0);
        assert_eq!(nobody["has_more"], false);

        for bad in ["actor=ada", "actor="] {
            let resp = json_get(&app, &uri(bad)).await;
            assert_eq!(resp.status(), axum::http::StatusCode::BAD_REQUEST, "{bad}");
        }
    }

    #[tokio::test]
    async fn page_activity_tracks_content_edits() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;

        let page = parse_json(
            json_post(
                &app,
                "/api/pages",
                serde_json::json!({ "project_id": project_id, "title": "Doc" }),
            )
            .await,
        )
        .await;
        let page_id = page["id"].as_i64().unwrap();

        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri(format!("/api/pages/{page_id}"))
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(
                        serde_json::to_vec(&serde_json::json!({ "content": "# hello" })).unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), axum::http::StatusCode::OK);

        let feed = get_json(&app, &format!("/api/pages/{page_id}/activity")).await;
        let items = feed["items"].as_array().unwrap();
        let edit = items
            .iter()
            .find(|a| a["field"] == "content_diff")
            .expect("content edit audited");
        assert!(edit["old_value"].is_null());
        assert!(edit["new_value"].as_str().unwrap().contains("+# hello"));
        // TST-DOC-1 is the conventions page the project starts with.
        assert_eq!(edit["entity_label"], "TST-DOC-2");
    }

    #[tokio::test]
    async fn actors_endpoint_returns_rollup() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        for i in 0..3 {
            json_post(
                &app,
                "/api/issues",
                serde_json::json!({ "project_id": project_id, "title": format!("i{i}") }),
            )
            .await;
        }

        let actors = get_json(&app, &format!("/api/projects/{project_id}/activity/actors")).await;
        let arr = actors.as_array().unwrap();
        assert_eq!(arr.len(), 1, "test app writes are unscoped → one bucket");
        assert!(arr[0]["actions"].as_i64().unwrap() >= 4); // project + 3 issues
        assert!(arr[0]["last_ts"].is_string());
        assert_eq!(arr[0]["top_transport"], "system");
    }
}
