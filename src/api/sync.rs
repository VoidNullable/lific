//! LIF-439: the delta-sync read surface — `GET /api/projects/{id}/changes`
//! and `GET /api/projects/{id}/index`.
//!
//! Both are Viewer-gated project-scoped reads, shaped exactly like
//! `api::insights`: authorize, clamp, hand off to the query layer. All of the
//! interesting behaviour (the merged seq ordering, tombstones, and the
//! cursor-before-lists rule the bootstrap's correctness rests on) lives in
//! `db::queries::changes`.
//!
//! This is a web-client surface. There are no MCP tools for it: an agent
//! reads issues through the existing tools and has no replica to reconcile.

use axum::{
    Extension,
    extract::{Json, Path, Query, State},
    http::{HeaderName, HeaderValue, header},
    response::IntoResponse,
};

use crate::authz;
use crate::db::queries::changes::{
    clamp_changes_limit, get_index, get_project_index, list_changes,
};
use crate::db::queries::{self, home};
use crate::db::{
    DbPool,
    models::{IndexSnapshot, IssueStatusCounts, ProjectRelation},
};
use crate::error::LificError;

use super::with_read;

#[derive(Debug, serde::Deserialize)]
pub(super) struct ChangesQuery {
    /// Resume point: only rows with `seq > since` are returned. Absent or 0
    /// means everything, which works but is what `/index` is for.
    pub since: Option<i64>,
    /// Page size. Defaults to 5,000 and is clamped to `1..=50,000` — see
    /// `queries::changes::clamp_changes_limit`.
    pub limit: Option<i64>,
}

const NO_STORE: [(HeaderName, HeaderValue); 1] =
    [(header::CACHE_CONTROL, HeaderValue::from_static("no-store"))];

/// GET /api/projects/{id}/changes?since=N&limit=M
pub(super) async fn project_changes(
    State(db): State<DbPool>,
    Extension(identity): Extension<Option<crate::resolve_caller::ResolvedIdentity>>,
    Path(id): Path<i64>,
    Query(q): Query<ChangesQuery>,
) -> Result<impl IntoResponse, LificError> {
    authz::require_read(&db, &identity, id)?;
    let limit = clamp_changes_limit(q.limit);
    let since = q.since.unwrap_or(0);
    let page = with_read(&db, |conn| list_changes(conn, id, since, limit))?;
    Ok((NO_STORE, Json(page)))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum IndexView {
    Graph,
    Overview,
}

#[derive(Debug, serde::Deserialize)]
pub(super) struct IndexQuery {
    view: Option<IndexView>,
}

/// The plain sync snapshot is unchanged. Relations and availability are
/// point-in-time reads, not replicated state: a claim can expire without
/// advancing the issue cursor.
#[derive(serde::Serialize)]
pub(super) struct ProjectIndex {
    #[serde(flatten)]
    snapshot: IndexSnapshot,
    #[serde(skip_serializing_if = "Option::is_none")]
    relations: Option<Vec<ProjectRelation>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    work: Option<std::collections::HashMap<i64, home::WorkState>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    counts: Option<IssueStatusCounts>,
}

/// GET /api/projects/{id}/index[?view=graph|overview]
pub(super) async fn project_index(
    State(db): State<DbPool>,
    Extension(identity): Extension<Option<crate::resolve_caller::ResolvedIdentity>>,
    Path(id): Path<i64>,
    Query(q): Query<IndexQuery>,
) -> Result<impl IntoResponse, LificError> {
    authz::require_read(&db, &identity, id)?;
    // An anonymous reader gets the project's own watermark rather than the
    // instance-wide counter, so polling a published project cannot be used to
    // watch how often private projects are written to.
    let index = with_read(&db, |conn| {
        // A graph edit or status transition cannot land between the nodes,
        // edges and eligibility checks in this response.
        let tx = conn.unchecked_transaction()?;
        let snapshot = if identity.is_none() {
            get_project_index(&tx, id)?
        } else {
            get_index(&tx, id)?
        };
        let relations = q
            .view
            .as_ref()
            .map(|_| queries::list_project_relations(&tx, id))
            .transpose()?;
        let (work, counts) = match q.view {
            Some(IndexView::Overview) => (
                Some(home::project_work(&tx, id)?),
                Some(queries::count_issues_by_status(&tx, id)?),
            ),
            _ => (None, None),
        };
        Ok(ProjectIndex {
            snapshot,
            relations,
            work,
            counts,
        })
    })?;
    Ok((NO_STORE, Json(index)))
}

#[cfg(test)]
mod tests {
    use crate::api::test_helpers::*;
    use axum::http::StatusCode;

    async fn seed_issue(app: &axum::Router, project_id: i64, title: &str) -> serde_json::Value {
        parse_json(
            json_post(
                app,
                "/api/issues",
                serde_json::json!({ "project_id": project_id, "title": title }),
            )
            .await,
        )
        .await
    }

    #[tokio::test]
    async fn overview_and_graph_agree_with_filtered_lists_across_issue_pages() {
        use crate::db::queries::claims::pin_now;
        use rusqlite::params;
        use serde_json::{Value, json};

        let (db, _, lead, _, viewer, outsider, pid) = setup_membership_test();
        let app = app_as_user(db.clone(), &viewer);
        let _clock = pin_now("2026-12-18 12:00:00");
        let path = format!("/api/projects/{pid}/index");
        let overview = format!("{path}?view=overview");
        let graph = format!("{path}?view=graph");
        let other = app_as_user(db.clone(), &outsider);
        assert!(!json_get(&other, &overview).await.status().is_success());
        assert!(!json_get(&other, &graph).await.status().is_success());
        let (target, held, source, human) = {
            let conn = db.write().unwrap();
            conn.execute(
                "INSERT INTO modules(project_id,name) VALUES(?1,'Boundary')",
                [pid],
            )
            .unwrap();
            let module = conn.last_insert_rowid();
            conn.execute(
                "WITH RECURSIVE nums(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM nums WHERE n < 502)
                 INSERT INTO issues(project_id,sequence,sort_order,module_id,title,status)
                 SELECT ?1,n,n,?2,'Row ' || n,CASE WHEN n BETWEEN 3 AND 500 THEN 'done' ELSE 'todo' END
                 FROM nums", params![pid, module],
            ).unwrap();
            let id = |n: i64| {
                crate::db::queries::resolve_identifier(&conn, &format!("MEM-{n}")).unwrap()
            };
            let (target, held, source, human) = (id(1), id(2), id(501), id(502));
            conn.execute(
                "INSERT INTO issue_relations VALUES(?1,?2,'blocks')",
                [source, target],
            )
            .unwrap();
            conn.execute("INSERT INTO issue_assignees(issue_id) VALUES(?1)", [human])
                .unwrap();
            conn.execute(
                "INSERT INTO labels(project_id,name) VALUES(?1,'beyond')",
                [pid],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO issue_labels(issue_id,label_id) VALUES(?1,?3),(?2,?3)",
                [source, human, conn.last_insert_rowid()],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO issue_claims(issue_id,user_id,worker,claimed_at,renewed_at,expires_at)
                 VALUES(?1,?2,'worker-a','2026-12-18 12:00:00','2026-12-18 12:00:00','2026-12-18 12:10:00')",
                [held, lead.id],
            ).unwrap();
            (target, held, source, human)
        };
        let edge = json!([{"source_id":source,"source_identifier":"MEM-501",
                           "target_id":target,"target_identifier":"MEM-1","relation_type":"blocks"}]);
        let plain = parse_json(json_get(&app, &path).await).await;
        assert!(plain.get("work").is_none() && plain.get("relations").is_none());
        for _ in 0..2 {
            let body = parse_json(json_get(&app, &overview).await).await;
            let issues = body["issues"].as_array().unwrap();
            assert_eq!(issues.len(), 502);
            assert!(issues.iter().all(|i| i.get("description").is_none()));
            assert_eq!(body["counts"]["todo"], 4);
            assert_eq!(body["counts"]["done"], 498);
            let ids = |predicate: &dyn Fn(&Value) -> bool| {
                let mut ids: Vec<_> = issues
                    .iter()
                    .filter(|i| predicate(i))
                    .map(|i| i["id"].as_i64().unwrap())
                    .collect();
                ids.sort();
                ids
            };
            let state = |i: &Value| &body["work"][i["id"].to_string()];
            assert_eq!(
                ids(&|i| i["status"] == "todo"),
                [target, held, source, human]
            );
            assert_eq!(ids(&|i| i["needs_human"] == true), [human]);
            assert_eq!(ids(&|i| i["labels"] == json!(["beyond"])), [source, human]);
            assert_eq!(ids(&|i| state(i)["blocked"] == true), [target]);
            assert_eq!(ids(&|i| state(i)["claimed"] == true), [held]);
            assert_eq!(ids(&|i| state(i)["ready"] == true), [source]);
            assert_eq!(body["relations"], edge);
            let nodes = parse_json(json_get(&app, &graph).await).await;
            assert_eq!(nodes["issues"], body["issues"]);
            assert_eq!(nodes["relations"], edge);
            let list =
                format!("/api/issues?project_id={pid}&status=todo&assignee=none&workable=true");
            let rows = parse_json(json_get(&app, &list).await).await;
            assert_eq!(rows.as_array().unwrap().len(), 1);
            assert_eq!(rows[0]["identifier"], "MEM-501");
        }
        // A lease lapses without an edit to the issue or a sync event.
        let _later = pin_now("2026-12-18 12:10:00");
        let refreshed = parse_json(json_get(&app, &overview).await).await;
        assert_eq!(refreshed["work"][held.to_string()]["ready"], true);
        assert_eq!(refreshed["work"][held.to_string()]["blocked"], false);
    }

    #[tokio::test]
    async fn external_blockers_and_waits_hold_without_exposing_a_private_endpoint() {
        let (db, _, lead, _, viewer, outsider, pid) = setup_membership_test();
        let app = app_as_user(db.clone(), &viewer);
        let writer = app_as_user(db.clone(), &lead);
        let target = seed_issue(&writer, pid, "Local").await["id"]
            .as_i64()
            .unwrap();
        let waiting = seed_issue(&writer, pid, "Waiting").await["id"]
            .as_i64()
            .unwrap();
        {
            let conn = db.write().unwrap();
            // To Do, so only the holds below keep them from being ready.
            conn.execute(
                "UPDATE issues SET status='todo' WHERE id IN (?1,?2)",
                [target, waiting],
            )
            .unwrap();
            let hidden = crate::db::queries::create_project(
                &conn,
                &crate::db::models::CreateProject {
                    name: "Private".into(),
                    identifier: "HIDE".into(),
                    lead_user_id: Some(outsider.id),
                    ..Default::default()
                },
            )
            .unwrap();
            conn.execute(
                "INSERT INTO issues(project_id,sequence,title) VALUES(?1,1,'Secret blocker')",
                [hidden.id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO issue_relations VALUES(?1,?2,'blocks')",
                [conn.last_insert_rowid(), target],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO issue_waits(issue_id,kind,user_id) VALUES(?1,'user',?2)",
                [waiting, lead.id],
            )
            .unwrap();
        }
        for view in ["overview", "graph"] {
            let path = format!("/api/projects/{pid}/index?view={view}");
            let body = parse_json(json_get(&app, &path).await).await;
            assert_eq!(body["relations"], serde_json::json!([]));
            assert!(!body.to_string().contains("HIDE"));
            assert!(!body.to_string().contains("Secret blocker"));
            if view == "overview" {
                for id in [target, waiting] {
                    let work = &body["work"][id.to_string()];
                    assert_eq!(work["blocked"], true);
                    assert_eq!(work["waiting"], id == waiting);
                    assert_eq!(work["claimed"], false);
                    assert_eq!(work["ready"], false);
                }
            }
        }
    }

    #[tokio::test]
    async fn sync_responses_identify_the_database_and_reset_impossible_cursors() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        seed_issue(&app, project_id, "before backup").await;
        let snapshot =
            parse_json(json_get(&app, &format!("/api/projects/{project_id}/index")).await).await;
        assert_eq!(snapshot["database_id"].as_str().unwrap().len(), 32);
        let cursor = snapshot["cursor"].as_i64().unwrap();
        let response = json_get(
            &app,
            &format!("/api/projects/{project_id}/changes?since={}", cursor + 1),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        let reset = parse_json(response).await;
        assert_eq!(reset["database_id"], snapshot["database_id"]);
        assert_eq!(reset["reset"], true);
        assert_eq!(reset["cursor"], 0);
        assert_eq!(reset["changes"], serde_json::json!([]));
        let delta = parse_json(
            json_get(
                &app,
                &format!("/api/projects/{project_id}/changes?since={cursor}"),
            )
            .await,
        )
        .await;
        assert_eq!(delta["database_id"], snapshot["database_id"]);
        assert_eq!(delta["reset"], false);
    }

    #[tokio::test]
    async fn index_returns_live_rows_and_a_cursor() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        let live = seed_issue(&app, project_id, "live").await;
        let doomed = seed_issue(&app, project_id, "doomed").await;
        json_post(
            &app,
            "/api/pages",
            serde_json::json!({ "project_id": project_id, "title": "Design" }),
        )
        .await;
        json_delete(
            &app,
            &format!("/api/issues/{}", doomed["id"].as_i64().unwrap()),
        )
        .await;

        let resp = json_get(&app, &format!("/api/projects/{project_id}/index")).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let body = parse_json(resp).await;

        let issues = body["issues"].as_array().unwrap();
        assert_eq!(issues.len(), 1, "the tombstoned issue must not appear");
        assert_eq!(issues[0]["id"], live["id"]);
        assert_eq!(issues[0]["kind"], "issue");
        assert_eq!(issues[0]["deleted"], false);
        assert!(issues[0].get("description").is_none());

        let pages = body["pages"].as_array().unwrap();
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0]["identifier"], "TST-DOC-1");
        assert_eq!(pages[0]["conventions"], true);
        assert_eq!(pages[1]["identifier"], "TST-DOC-2");
        assert_eq!(pages[1]["conventions"], false);
        assert!(pages[1].get("content").is_none());

        let cursor = body["cursor"].as_i64().unwrap();
        assert!(
            issues
                .iter()
                .chain(pages.iter())
                .all(|row| row["seq"].as_i64().unwrap() <= cursor),
            "cursor must be at or above every row it shipped"
        );
    }

    /// The endpoint's core contract: hand it the cursor from a previous
    /// bootstrap and it reports exactly what happened since, deletions
    /// included.
    #[tokio::test]
    async fn changes_backfills_creates_updates_and_deletes_since_a_cursor() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        let untouched = seed_issue(&app, project_id, "untouched").await;
        let edited = seed_issue(&app, project_id, "edited").await;
        let doomed = seed_issue(&app, project_id, "doomed").await;

        let cursor = parse_json(json_get(&app, &format!("/api/projects/{project_id}/index")).await)
            .await["cursor"]
            .as_i64()
            .unwrap();

        json_put(
            &app,
            &format!("/api/issues/{}", edited["id"].as_i64().unwrap()),
            serde_json::json!({ "title": "edited twice" }),
        )
        .await;
        json_delete(
            &app,
            &format!("/api/issues/{}", doomed["id"].as_i64().unwrap()),
        )
        .await;

        let body = parse_json(
            json_get(
                &app,
                &format!("/api/projects/{project_id}/changes?since={cursor}"),
            )
            .await,
        )
        .await;
        let changes = body["changes"].as_array().unwrap();
        assert_eq!(changes.len(), 2, "only the two touched rows");
        assert!(!body["has_more"].as_bool().unwrap());

        let seqs: Vec<i64> = changes.iter().map(|c| c["seq"].as_i64().unwrap()).collect();
        let mut sorted = seqs.clone();
        sorted.sort_unstable();
        assert_eq!(seqs, sorted, "ascending by seq");
        assert_eq!(body["cursor"].as_i64().unwrap(), *seqs.last().unwrap());

        let edited_row = changes
            .iter()
            .find(|c| c["id"] == edited["id"])
            .expect("the edited issue");
        assert_eq!(edited_row["deleted"], false);
        assert_eq!(edited_row["title"], "edited twice");

        let tombstone = changes
            .iter()
            .find(|c| c["id"] == doomed["id"])
            .expect("the tombstone");
        assert_eq!(tombstone["deleted"], true);
        assert_eq!(tombstone["kind"], "issue");
        assert!(tombstone.get("title").is_none(), "tombstones carry no body");

        assert!(
            !changes.iter().any(|c| c["id"] == untouched["id"]),
            "an untouched row must not be re-delivered"
        );
    }

    #[tokio::test]
    async fn changes_includes_comments_scoped_to_the_project() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        let issue = seed_issue(&app, project_id, "commented").await;
        let issue_id = issue["id"].as_i64().unwrap();
        json_post(
            &app,
            &format!("/api/issues/{issue_id}/comments"),
            serde_json::json!({ "content": "hello there" }),
        )
        .await;

        let body =
            parse_json(json_get(&app, &format!("/api/projects/{project_id}/changes")).await).await;
        let comments: Vec<&serde_json::Value> = body["changes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["kind"] == "comment")
            .collect();
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0]["issue_id"], issue_id);
        assert_eq!(comments[0]["username"], "test-admin");
        assert!(
            comments[0].get("content").is_none(),
            "comment bodies load per-detail"
        );
    }

    #[tokio::test]
    async fn changes_paginate_without_gaps_or_duplicates() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        for n in 0..5 {
            seed_issue(&app, project_id, &format!("issue {n}")).await;
        }

        let first = parse_json(
            json_get(&app, &format!("/api/projects/{project_id}/changes?limit=2")).await,
        )
        .await;
        assert_eq!(first["changes"].as_array().unwrap().len(), 2);
        assert!(first["has_more"].as_bool().unwrap());
        assert_eq!(
            first["cursor"].as_i64().unwrap(),
            first["changes"][1]["seq"].as_i64().unwrap()
        );

        let mut ids: Vec<String> = first["changes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| format!("{}:{}", c["kind"], c["id"]))
            .collect();
        let mut cursor = first["cursor"].as_i64().unwrap();
        loop {
            let next = parse_json(
                json_get(
                    &app,
                    &format!("/api/projects/{project_id}/changes?since={cursor}&limit=2"),
                )
                .await,
            )
            .await;
            ids.extend(
                next["changes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|c| format!("{}:{}", c["kind"], c["id"])),
            );
            cursor = next["cursor"].as_i64().unwrap();
            if !next["has_more"].as_bool().unwrap() {
                break;
            }
        }

        // Five issues and the conventions page the project starts with.
        assert_eq!(ids.len(), 6, "every row arrived exactly once");
        let mut unique = ids.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), 6);
    }

    /// An oversized `limit` must not let a caller dump the instance in one
    /// request, and an absent one must still return a full page.
    #[tokio::test]
    async fn changes_clamps_limit_and_applies_a_default() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        for n in 0..3 {
            seed_issue(&app, project_id, &format!("issue {n}")).await;
        }

        for uri in [
            format!("/api/projects/{project_id}/changes?limit=999999"),
            format!("/api/projects/{project_id}/changes"),
            format!("/api/projects/{project_id}/changes?limit=-1"),
        ] {
            let resp = json_get(&app, &uri).await;
            assert_eq!(resp.status(), StatusCode::OK, "{uri}");
            let body = parse_json(resp).await;
            let count = body["changes"].as_array().unwrap().len();
            // Three issues plus the project's conventions page.
            assert!(count <= 4, "{uri} returned {count}");
        }

        // `limit=-1` must floor at 1 rather than becoming SQLite's "no limit".
        let clamped = parse_json(
            json_get(
                &app,
                &format!("/api/projects/{project_id}/changes?limit=-1"),
            )
            .await,
        )
        .await;
        assert_eq!(clamped["changes"].as_array().unwrap().len(), 1);
        assert!(clamped["has_more"].as_bool().unwrap());
    }

    /// A row created after a bootstrap's cursor must reappear in the next
    /// `/changes` call — the guarantee that makes the cursor-before-lists
    /// ordering in `queries::changes::get_index` worth having.
    #[tokio::test]
    async fn a_row_created_after_the_index_cursor_arrives_in_the_next_delta() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        seed_issue(&app, project_id, "before").await;

        let cursor = parse_json(json_get(&app, &format!("/api/projects/{project_id}/index")).await)
            .await["cursor"]
            .as_i64()
            .unwrap();
        let after = seed_issue(&app, project_id, "after").await;

        let body = parse_json(
            json_get(
                &app,
                &format!("/api/projects/{project_id}/changes?since={cursor}"),
            )
            .await,
        )
        .await;
        let changes = body["changes"].as_array().unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0]["id"], after["id"]);
        assert!(changes[0]["seq"].as_i64().unwrap() > cursor);
    }

    #[tokio::test]
    async fn sync_endpoints_disable_http_caching() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        for uri in [
            format!("/api/projects/{project_id}/index"),
            format!("/api/projects/{project_id}/changes?since=0"),
        ] {
            let resp = json_get(&app, &uri).await;
            assert_eq!(resp.status(), StatusCode::OK, "{uri}");
            assert_eq!(
                resp.headers()
                    .get(axum::http::header::CACHE_CONTROL)
                    .and_then(|v| v.to_str().ok()),
                Some("no-store"),
                "{uri}"
            );
        }
    }
}

/// LIF-197/LIF-201: Viewer-gated exactly like every sibling project-scoped
/// read (`api::insights`, `api::activity`), so a non-member gets 403 and a
/// viewer gets 200.
#[cfg(test)]
mod authz_gating_tests {
    use crate::api::test_helpers::*;
    use axum::http::StatusCode;

    #[tokio::test]
    async fn changes_and_index_deny_non_member_allow_viewer() {
        let (db, _admin, lead, _maintainer, viewer, non_member, project_id) =
            setup_membership_test();
        let lead_app = app_as_user(db.clone(), &lead);
        json_post(
            &lead_app,
            "/api/issues",
            serde_json::json!({ "project_id": project_id, "title": "Gated" }),
        )
        .await;

        let non_member_app = app_as_user(db.clone(), &non_member);
        for uri in [
            format!("/api/projects/{project_id}/changes"),
            format!("/api/projects/{project_id}/index"),
        ] {
            assert_eq!(
                json_get(&non_member_app, &uri).await.status(),
                StatusCode::FORBIDDEN,
                "{uri}"
            );
        }

        let viewer_app = app_as_user(db, &viewer);
        let changes =
            parse_json(json_get(&viewer_app, &format!("/api/projects/{project_id}/changes")).await)
                .await;
        assert_eq!(changes["changes"].as_array().unwrap().len(), 1);

        let index =
            parse_json(json_get(&viewer_app, &format!("/api/projects/{project_id}/index")).await)
                .await;
        assert_eq!(index["issues"].as_array().unwrap().len(), 1);
    }
}
