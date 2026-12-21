//! Per-user sidebar folders (stored as project groups) and dock pins.
//!
//! Authorization here is identity-only: any authenticated user manages their
//! own folders and dock, and every query is scoped by `user_id` in the query
//! layer, so folder CRUD has no project role to check. Anything whose body
//! names a project id (move, assign, create-around, pin) also needs the caller
//! to be able to read that project, published projects included. Without
//! that, a user could file a project they can't see and learn the id exists.
//! A dock import is the one exception; see [`update_dock_pins`].
//!
//! Every response is built inside one transaction with the caller's freshly
//! resolved visibility, so membership that outlived access never shows.
//!
//! The `ProjectGroupsChanged` events below are addressed to the owning user,
//! which in this codebase still means admins receive them. See that
//! variant's doc comment for what that does and doesn't expose.

use axum::{
    Extension,
    extract::{Json, Path, State},
    http::HeaderMap,
};

use crate::authz;
use crate::db::queries::project_groups;
use crate::db::{DbPool, models::*};
use crate::error::LificError;
use crate::realtime::{RealtimeEvent, RealtimeHub};

use super::{require_user, with_read};

type Identity = Option<crate::resolve_caller::ResolvedIdentity>;

/// Preflight for a body that names a project: unreadable projects stop here
/// with the usual 403, before the writer is taken.
fn require_readable(
    db: &DbPool,
    identity: &Identity,
    item: Option<SidebarItem>,
) -> Result<(), LificError> {
    if let Some(SidebarItem::Project { id }) = item {
        authz::require_read(db, identity, id)?;
    }
    Ok(())
}

fn changed(realtime: &RealtimeHub, user_id: i64) {
    realtime.send_to_users(RealtimeEvent::ProjectGroupsChanged, vec![user_id]);
}

pub(super) async fn list_groups(
    State(db): State<DbPool>,
    Extension(identity): Extension<Identity>,
) -> Result<Json<Vec<ProjectGroup>>, LificError> {
    let user = require_user(&identity)?;
    let groups = with_read(&db, |conn| {
        let tx = conn.unchecked_transaction()?;
        let visible = super::projects::sidebar_visibility(&tx, user.id)?;
        let groups = project_groups::list_groups(&tx, user.id, &visible)?;
        tx.commit()?;
        Ok(groups)
    })?;
    Ok(Json(groups))
}

/// GET /api/project-groups/layout: the whole sidebar tree.
pub(super) async fn layout(
    State(db): State<DbPool>,
    Extension(identity): Extension<Identity>,
) -> Result<Json<SidebarLayout>, LificError> {
    let user = require_user(&identity)?;
    let layout = with_read(&db, |conn| {
        let tx = conn.unchecked_transaction()?;
        let visible = super::projects::sidebar_visibility(&tx, user.id)?;
        let layout = project_groups::layout(&tx, user.id, &visible)?;
        tx.commit()?;
        Ok(layout)
    })?;
    Ok(Json(layout))
}

/// PUT /api/project-groups/move: put a project or folder somewhere in the
/// tree. Answers with the whole new tree.
pub(super) async fn move_item(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    Json(input): Json<MoveSidebarItem>,
) -> Result<Json<SidebarLayout>, LificError> {
    let user = require_user(&identity)?;
    require_readable(&db, &identity, Some(input.item))?;
    let layout = db.transaction(|tx| {
        let visible = super::projects::sidebar_visibility(tx, user.id)?;
        project_groups::move_item(tx, user.id, &visible, &input)
    })?;
    changed(&realtime, user.id);
    Ok(Json(layout))
}

pub(super) async fn reorder_groups(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    Json(input): Json<ReorderProjectGroups>,
) -> Result<Json<Vec<ProjectGroup>>, LificError> {
    let user = require_user(&identity)?;
    let groups = db.transaction(|tx| {
        let visible = super::projects::sidebar_visibility(tx, user.id)?;
        project_groups::reorder_groups(tx, user.id, &visible, &input.ids)
    })?;
    changed(&realtime, user.id);
    Ok(Json(groups))
}

pub(super) async fn create_group(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    Json(input): Json<CreateProjectGroup>,
) -> Result<Json<ProjectGroup>, LificError> {
    let user = require_user(&identity)?;
    require_readable(&db, &identity, input.contains)?;
    let group = db.transaction(|tx| {
        let visible = super::projects::sidebar_visibility(tx, user.id)?;
        project_groups::create_group(tx, user.id, &visible, &input)
    })?;
    changed(&realtime, user.id);
    Ok(Json(group))
}

pub(super) async fn update_group(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    Path(id): Path<i64>,
    Json(input): Json<UpdateProjectGroup>,
) -> Result<Json<ProjectGroup>, LificError> {
    let user = require_user(&identity)?;
    let group = db.transaction(|tx| {
        let visible = super::projects::sidebar_visibility(tx, user.id)?;
        project_groups::update_group(tx, id, user.id, &visible, &input)
    })?;
    changed(&realtime, user.id);
    Ok(Json(group))
}

/// DELETE /api/project-groups/{id}: the folder's contents move to its parent.
pub(super) async fn delete_group(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, LificError> {
    let user = require_user(&identity)?;
    let deleted = db.transaction(|tx| {
        let visible = super::projects::sidebar_visibility(tx, user.id)?;
        project_groups::delete_group(tx, id, user.id, &visible)
    })?;
    changed(&realtime, user.id);
    Ok(Json(serde_json::json!({ "deleted": deleted })))
}

/// PUT /api/project-groups/assign: the positionless form of `move`, kept for
/// existing clients. The project goes last in the folder (or the top level).
pub(super) async fn assign_project(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    Json(input): Json<AssignProjectGroup>,
) -> Result<Json<serde_json::Value>, LificError> {
    let user = require_user(&identity)?;
    require_readable(
        &db,
        &identity,
        Some(SidebarItem::Project {
            id: input.project_id,
        }),
    )?;
    db.transaction(|tx| {
        let visible = super::projects::sidebar_visibility(tx, user.id)?;
        project_groups::assign_project(tx, user.id, &visible, input.project_id, input.group_id)
    })?;
    changed(&realtime, user.id);
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// Two ports on one host share a cookie but have separate local storage
/// and session broadcasts. This optional check keeps an old tab from
/// importing its pins into a new login. Only the credential selects the user.
pub(crate) const EXPECTED_USER_HEADER: &str = "x-lific-expected-user";

fn require_expected_user(headers: &HeaderMap, user_id: i64) -> Result<(), LificError> {
    let matches = headers
        .get_all(EXPECTED_USER_HEADER)
        .iter()
        .all(|value| value.to_str().ok().and_then(|id| id.parse::<i64>().ok()) == Some(user_id));
    if matches {
        return Ok(());
    }
    Err(LificError::Conflict(
        "You're signed in to a different account now. Reload this page to continue.".into(),
    ))
}

/// PUT /api/project-groups/dock-pins. A single edit requires read access.
/// For the initial import the query silently drops both missing and
/// inaccessible projects so their ids cannot be distinguished.
pub(super) async fn update_dock_pins(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    headers: HeaderMap,
    Json(change): Json<DockPinChange>,
) -> Result<Json<serde_json::Value>, LificError> {
    let user = require_user(&identity)?;
    require_expected_user(&headers, user.id)?;
    if let DockPinChange::Set { project_id, .. } = change {
        authz::require_read(&db, &identity, project_id)?;
    }
    let dock_pins = db.transaction(|tx| {
        let visible = super::projects::sidebar_visibility(tx, user.id)?;
        project_groups::update_dock_pins(tx, user.id, &visible, &change)
    })?;
    changed(&realtime, user.id);
    Ok(Json(serde_json::json!({ "dock_pins": dock_pins })))
}

#[cfg(test)]
mod tests {
    use crate::api::test_helpers::*;
    use axum::http::StatusCode;

    #[tokio::test]
    async fn a_user_can_create_list_rename_and_delete_their_own_group() {
        let (db, _admin, _lead, _maintainer, viewer, _non_member, _project_id) =
            setup_membership_test();
        let app = app_as_user(db, &viewer);

        let resp = json_post(
            &app,
            "/api/project-groups",
            serde_json::json!({ "name": "Work" }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let created = parse_json(resp).await;
        let group_id = created["id"].as_i64().unwrap();
        assert_eq!(created["name"], "Work");
        assert_eq!(created["project_ids"].as_array().unwrap().len(), 0);

        let resp = json_get(&app, "/api/project-groups").await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(parse_json(resp).await.as_array().unwrap().len(), 1);

        let resp = json_patch(
            &app,
            &format!("/api/project-groups/{group_id}"),
            serde_json::json!({ "name": "Day job" }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(parse_json(resp).await["name"], "Day job");

        let resp = json_delete(&app, &format!("/api/project-groups/{group_id}")).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(parse_json(resp).await["deleted"], true);
    }

    #[tokio::test]
    async fn group_listing_rechecks_a_demoted_and_disabled_caller() {
        let (db, admin, _, _, _, _, project) = setup_membership_test();
        let group_id = {
            let conn = db.write().unwrap();
            let group = crate::db::queries::project_groups::create_group(
                &conn,
                admin.id,
                &None,
                &crate::db::models::CreateProjectGroup {
                    name: "Private".into(),
                    parent_id: None,
                    contains: None,
                },
            )
            .unwrap();
            crate::db::queries::project_groups::assign_project(
                &conn,
                admin.id,
                &None,
                project,
                Some(group.id),
            )
            .unwrap();
            group.id
        };
        // The router retains the original middleware identity across requests.
        let app = app_as_user(db.clone(), &admin);
        let before = json_get(&app, "/api/project-groups").await;
        assert_eq!(before.status(), StatusCode::OK);
        assert_eq!(
            parse_json(before).await[0]["project_ids"],
            serde_json::json!([project])
        );
        {
            let conn = db.write().unwrap();
            conn.execute("UPDATE users SET is_admin = 0 WHERE id = ?1", [admin.id])
                .unwrap();
        }
        let demoted = json_get(&app, "/api/project-groups").await;
        assert_eq!(demoted.status(), StatusCode::OK);
        let groups = parse_json(demoted).await;
        assert_eq!(groups.as_array().unwrap().len(), 1);
        assert_eq!(groups[0]["id"], group_id);
        assert_eq!(groups[0]["project_ids"], serde_json::json!([]));
        {
            let conn = db.write().unwrap();
            conn.execute("UPDATE users SET is_active = 0 WHERE id = ?1", [admin.id])
                .unwrap();
        }
        assert_eq!(
            json_get(&app, "/api/project-groups").await.status(),
            StatusCode::FORBIDDEN
        );
    }

    #[tokio::test]
    async fn group_reorder_is_owned_atomic_and_keeps_omitted_groups_stable() {
        let (db, _, lead, _, viewer, _, project) = setup_membership_test();
        let (a, b, c, other) = {
            let conn = db.write().unwrap();
            let group = |user_id, name: &str| {
                crate::db::queries::project_groups::create_group(
                    &conn,
                    user_id,
                    &None,
                    &crate::db::models::CreateProjectGroup {
                        name: name.into(),
                        parent_id: None,
                        contains: None,
                    },
                )
                .unwrap()
                .id
            };
            let a = group(viewer.id, "A");
            let b = group(viewer.id, "B");
            let c = group(viewer.id, "C");
            let other = group(lead.id, "Private");
            crate::db::queries::project_groups::assign_project(
                &conn,
                viewer.id,
                &None,
                project,
                Some(a),
            )
            .unwrap();
            (a, b, c, other)
        };
        let hub = crate::realtime::RealtimeHub::new();
        let mut events = hub.subscribe();
        let app = app_as_user_with_realtime(db.clone(), &viewer, hub);
        let ids = |value: serde_json::Value| {
            value
                .as_array()
                .unwrap()
                .iter()
                .map(|g| g["id"].as_i64().unwrap())
                .collect::<Vec<_>>()
        };
        for (submitted, expected) in [
            (vec![c], vec![c, a, b]),
            (vec![b], vec![b, c, a]),
            (vec![], vec![b, c, a]),
        ] {
            let response = json_put(
                &app,
                "/api/project-groups/reorder",
                serde_json::json!({"ids": submitted}),
            )
            .await;
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(ids(parse_json(response).await), expected);
            assert_eq!(
                events.try_recv().unwrap().event,
                crate::realtime::RealtimeEvent::ProjectGroupsChanged
            );
        }
        let before = parse_json(json_get(&app, "/api/project-groups").await).await;
        let mut errors = Vec::new();
        for bad in [other, 99999] {
            let response = json_put(
                &app,
                "/api/project-groups/reorder",
                serde_json::json!({"ids": [a, bad]}),
            )
            .await;
            assert_eq!(response.status(), StatusCode::BAD_REQUEST);
            errors.push(parse_json(response).await);
        }
        assert_eq!(errors[0], errors[1]);
        let duplicate = json_put(
            &app,
            "/api/project-groups/reorder",
            serde_json::json!({"ids": [a, b, a]}),
        )
        .await;
        assert_eq!(duplicate.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            parse_json(json_get(&app, "/api/project-groups").await).await,
            before
        );
        assert!(events.try_recv().is_err());
        let other_app = app_as_user(db.clone(), &lead);
        let others = parse_json(json_get(&other_app, "/api/project-groups").await).await;
        assert_eq!(ids(others.clone()), [other]);
        assert_eq!(others[0]["sort_order"], 0);
        // Group membership may outlive access. Reorder must not leak those IDs.
        {
            let conn = db.write().unwrap();
            conn.execute(
                "DELETE FROM project_members WHERE project_id = ?1 AND user_id = ?2",
                rusqlite::params![project, viewer.id],
            )
            .unwrap();
        }
        let response = json_put(
            &app,
            "/api/project-groups/reorder",
            serde_json::json!({"ids": []}),
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        for group in parse_json(response).await.as_array().unwrap() {
            assert_eq!(group["project_ids"], serde_json::json!([]));
        }
        {
            let conn = db.write().unwrap();
            conn.execute("UPDATE users SET is_active = 0 WHERE id = ?1", [viewer.id])
                .unwrap();
        }
        assert_eq!(
            json_put(
                &app,
                "/api/project-groups/reorder",
                serde_json::json!({"ids": []})
            )
            .await
            .status(),
            StatusCode::FORBIDDEN
        );
    }

    #[tokio::test]
    async fn duplicate_group_name_conflicts() {
        let (db, _admin, _lead, _maintainer, viewer, _non_member, _project_id) =
            setup_membership_test();
        let app = app_as_user(db, &viewer);

        json_post(
            &app,
            "/api/project-groups",
            serde_json::json!({ "name": "Work" }),
        )
        .await;
        let resp = json_post(
            &app,
            "/api/project-groups",
            serde_json::json!({ "name": "Work" }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn another_users_group_is_not_found_rather_than_forbidden() {
        let (db, _admin, _lead, _maintainer, viewer, non_member, _project_id) =
            setup_membership_test();
        let owner_app = app_as_user(db.clone(), &viewer);
        let other_app = app_as_user(db, &non_member);

        let created = parse_json(
            json_post(
                &owner_app,
                "/api/project-groups",
                serde_json::json!({ "name": "Work" }),
            )
            .await,
        )
        .await;
        let group_id = created["id"].as_i64().unwrap();

        let resp = json_patch(
            &other_app,
            &format!("/api/project-groups/{group_id}"),
            serde_json::json!({ "name": "Stolen" }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);

        // And it must not appear in their own list either.
        let resp = json_get(&other_app, "/api/project-groups").await;
        assert_eq!(parse_json(resp).await.as_array().unwrap().len(), 0);
    }

    #[tokio::test]
    async fn assigning_a_project_the_caller_cannot_view_is_refused() {
        let (db, _admin, _lead, _maintainer, _viewer, non_member, project_id) =
            setup_membership_test();
        let app = app_as_user(db, &non_member);

        let created = parse_json(
            json_post(
                &app,
                "/api/project-groups",
                serde_json::json!({ "name": "Mine" }),
            )
            .await,
        )
        .await;
        let group_id = created["id"].as_i64().unwrap();

        let resp = json_put(
            &app,
            "/api/project-groups/assign",
            serde_json::json!({ "project_id": project_id, "group_id": group_id }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn assigned_project_appears_in_the_group_listing() {
        let (db, _admin, _lead, _maintainer, viewer, _non_member, project_id) =
            setup_membership_test();
        let app = app_as_user(db, &viewer);

        let created = parse_json(
            json_post(
                &app,
                "/api/project-groups",
                serde_json::json!({ "name": "Work" }),
            )
            .await,
        )
        .await;
        let group_id = created["id"].as_i64().unwrap();

        let resp = json_put(
            &app,
            "/api/project-groups/assign",
            serde_json::json!({ "project_id": project_id, "group_id": group_id }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);

        let resp = json_get(&app, "/api/project-groups").await;
        let groups = parse_json(resp).await;
        assert_eq!(groups[0]["project_ids"][0].as_i64().unwrap(), project_id);
    }

    #[tokio::test]
    async fn deleting_another_users_group_is_not_found_and_leaves_it_intact() {
        let (db, _admin, _lead, _maintainer, viewer, non_member, _project_id) =
            setup_membership_test();
        let owner_app = app_as_user(db.clone(), &viewer);
        let other_app = app_as_user(db, &non_member);

        let created = parse_json(
            json_post(
                &owner_app,
                "/api/project-groups",
                serde_json::json!({ "name": "Work" }),
            )
            .await,
        )
        .await;
        let group_id = created["id"].as_i64().unwrap();

        let resp = json_delete(&other_app, &format!("/api/project-groups/{group_id}")).await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);

        // 404 has to mean "left alone", not "deleted but reported as missing":
        // delete_group runs get_owned_group first, and this is what proves the
        // ownership check gates the DELETE rather than merely shaping its
        // response.
        let resp = json_get(&owner_app, "/api/project-groups").await;
        let groups = parse_json(resp).await;
        assert_eq!(groups.as_array().unwrap().len(), 1);
        assert_eq!(groups[0]["id"].as_i64().unwrap(), group_id);
    }

    #[tokio::test]
    async fn revoking_access_drops_the_project_from_the_group_listing() {
        let (db, _admin, _lead, _maintainer, viewer, _non_member, project_id) =
            setup_membership_test();
        let app = app_as_user(db.clone(), &viewer);

        let created = parse_json(
            json_post(
                &app,
                "/api/project-groups",
                serde_json::json!({ "name": "Work" }),
            )
            .await,
        )
        .await;
        let group_id = created["id"].as_i64().unwrap();

        let resp = json_put(
            &app,
            "/api/project-groups/assign",
            serde_json::json!({ "project_id": project_id, "group_id": group_id }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);

        // The membership row outlives the caller's access to the project.
        // list_groups intersects project_ids against visible_project_ids so the
        // sidebar never renders an entry that 403s the moment it is clicked.
        {
            let conn = db.write().unwrap();
            crate::db::queries::members::remove_member(&conn, project_id, viewer.id).unwrap();
        }

        let resp = json_get(&app, "/api/project-groups").await;
        let groups = parse_json(resp).await;
        assert_eq!(
            groups.as_array().unwrap().len(),
            1,
            "the group itself stays"
        );
        assert!(
            groups[0]["project_ids"].as_array().unwrap().is_empty(),
            "a project the caller can no longer see must not be listed"
        );

        // Filtered from the response, not deleted: restoring access brings it
        // back without the user having to file the project again.
        {
            let conn = db.write().unwrap();
            crate::db::queries::members::upsert_member(
                &conn,
                project_id,
                viewer.id,
                crate::db::models::Role::Viewer,
            )
            .unwrap();
        }

        let resp = json_get(&app, "/api/project-groups").await;
        let groups = parse_json(resp).await;
        assert_eq!(groups[0]["project_ids"][0].as_i64().unwrap(), project_id);
    }

    // ── nesting and moves over REST ─────────────────────────────

    async fn create(app: &axum::Router, body: serde_json::Value) -> i64 {
        let resp = json_post(app, "/api/project-groups", body).await;
        assert_eq!(resp.status(), StatusCode::OK);
        parse_json(resp).await["id"].as_i64().unwrap()
    }

    async fn move_to(
        app: &axum::Router,
        body: serde_json::Value,
    ) -> (StatusCode, serde_json::Value) {
        let resp = json_put(app, "/api/project-groups/move", body).await;
        (resp.status(), parse_json(resp).await)
    }

    #[tokio::test]
    async fn folders_nest_move_and_delete_over_rest() {
        let (db, _admin, _lead, _maintainer, viewer, _non_member, project) =
            setup_membership_test();
        let hub = crate::realtime::RealtimeHub::new();
        let mut events = hub.subscribe();
        let app = app_as_user_with_realtime(db, &viewer, hub);

        let work = create(&app, serde_json::json!({ "name": "Work" })).await;
        let sub = create(
            &app,
            serde_json::json!({ "name": "Sub", "parent_id": work }),
        )
        .await;
        let (status, layout) = move_to(
            &app,
            serde_json::json!({
                "item": { "kind": "project", "id": project },
                "parent_id": sub,
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            layout["root"],
            serde_json::json!([{ "kind": "folder", "id": work }])
        );
        assert_eq!(layout["max_depth"], 4);
        assert_eq!(
            layout["groups"][0]["items"],
            serde_json::json!([{ "kind": "folder", "id": sub }])
        );
        assert_eq!(layout["groups"][1]["parent_id"], work);
        assert_eq!(layout["groups"][1]["depth"], 2);
        assert_eq!(
            layout["groups"][1]["project_ids"],
            serde_json::json!([project])
        );

        let (status, layout) = move_to(
            &app,
            serde_json::json!({
                "item": { "kind": "project", "id": project },
                "parent_id": null,
                "before": { "kind": "folder", "id": work },
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            layout["root"],
            serde_json::json!([{ "kind": "project", "id": project }, { "kind": "folder", "id": work }])
        );

        let resp = json_delete(&app, &format!("/api/project-groups/{work}")).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let layout = parse_json(json_get(&app, "/api/project-groups/layout").await).await;
        assert_eq!(
            layout["root"],
            serde_json::json!([{ "kind": "project", "id": project }, { "kind": "folder", "id": sub }])
        );
        assert_eq!(layout["groups"][0]["parent_id"], serde_json::Value::Null);

        let mut seen = 0;
        while let Ok(event) = events.try_recv() {
            assert_eq!(
                event.event,
                crate::realtime::RealtimeEvent::ProjectGroupsChanged
            );
            seen += 1;
        }
        assert_eq!(seen, 5, "two creates, two moves and a delete");
    }

    #[tokio::test]
    async fn refused_moves_explain_themselves_and_change_nothing() {
        let (db, _admin, _lead, _maintainer, viewer, _non_member, _project) =
            setup_membership_test();
        let hub = crate::realtime::RealtimeHub::new();
        let mut events = hub.subscribe();
        let app = app_as_user_with_realtime(db, &viewer, hub);
        let l1 = create(&app, serde_json::json!({ "name": "L1" })).await;
        let l2 = create(&app, serde_json::json!({ "name": "L2", "parent_id": l1 })).await;
        let l3 = create(&app, serde_json::json!({ "name": "L3", "parent_id": l2 })).await;
        let l4 = create(&app, serde_json::json!({ "name": "L4", "parent_id": l3 })).await;
        let other = create(&app, serde_json::json!({ "name": "Other" })).await;
        while events.try_recv().is_ok() {}
        let before = parse_json(json_get(&app, "/api/project-groups/layout").await).await;

        let (status, body) = move_to(
            &app,
            serde_json::json!({ "item": { "kind": "folder", "id": l1 }, "parent_id": l3 }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(
            body["error"].as_str().unwrap().contains("inside itself"),
            "{body}"
        );

        let (status, body) = move_to(
            &app,
            serde_json::json!({ "item": { "kind": "folder", "id": other }, "parent_id": l4 }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(
            body["error"].as_str().unwrap().contains("4 levels deep"),
            "{body}"
        );

        let resp = json_post(
            &app,
            "/api/project-groups",
            serde_json::json!({ "name": "L5", "parent_id": l4 }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

        assert_eq!(
            parse_json(json_get(&app, "/api/project-groups/layout").await).await,
            before
        );
        assert!(
            events.try_recv().is_err(),
            "refused writes announce nothing"
        );
    }

    #[tokio::test]
    async fn moving_an_unreadable_project_is_forbidden_and_a_published_one_is_allowed() {
        let (db, _admin, _lead, _maintainer, _viewer, non_member, project) =
            setup_membership_test();
        let app = app_as_user(db.clone(), &non_member);
        let mine = create(&app, serde_json::json!({ "name": "Mine" })).await;
        let body = serde_json::json!({
            "item": { "kind": "project", "id": project },
            "parent_id": mine,
        });
        let (status, _) = move_to(&app, body.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let resp = json_post(
            &app,
            "/api/project-groups",
            serde_json::json!({ "name": "Around", "contains": { "kind": "project", "id": project } }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
        assert_eq!(
            parse_json(json_get(&app, "/api/project-groups").await)
                .await
                .as_array()
                .unwrap()
                .len(),
            1,
            "the refused create left no folder"
        );

        // Published projects are readable by every account, so they can be filed.
        {
            let conn = db.write().unwrap();
            conn.execute("UPDATE projects SET is_public = 1 WHERE id = ?1", [project])
                .unwrap();
        }
        let (status, layout) = move_to(&app, body).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            layout["groups"][0]["project_ids"],
            serde_json::json!([project])
        );
    }

    #[tokio::test]
    async fn another_users_folder_is_not_found_for_move_and_create() {
        let (db, _admin, _lead, _maintainer, viewer, non_member, project) = setup_membership_test();
        let owner = app_as_user(db.clone(), &viewer);
        let other = app_as_user(db, &non_member);
        let work = create(&owner, serde_json::json!({ "name": "Work" })).await;
        let theirs = create(&other, serde_json::json!({ "name": "Theirs" })).await;
        let (status, _) = move_to(
            &other,
            serde_json::json!({ "item": { "kind": "folder", "id": work }, "parent_id": null }),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = move_to(
            &other,
            serde_json::json!({ "item": { "kind": "folder", "id": theirs }, "parent_id": work }),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let resp = json_post(
            &other,
            "/api/project-groups",
            serde_json::json!({ "name": "Sneaky", "parent_id": work }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
        // The owner's tree is untouched and holds only their own folder.
        let layout = parse_json(json_get(&owner, "/api/project-groups/layout").await).await;
        assert_eq!(layout["groups"].as_array().unwrap().len(), 1);
        assert_eq!(
            layout["root"],
            serde_json::json!([{ "kind": "folder", "id": work }, { "kind": "project", "id": project }])
        );
    }

    // ── dock pins over REST ─────────────────────────────────────
    //
    // The query tests own the pin rules. These cover what the handler adds:
    // who may call it, the read check, fresh access inside the write, one
    // transaction per change, the answer's shape and the refresh event.

    mod dock_pins {
        use crate::api::test_helpers::*;
        use crate::db::DbPool;
        use crate::realtime::{RealtimeEvent, RealtimeHub, RealtimeMessage};
        use axum::http::StatusCode;
        use serde_json::{Value, json};
        use tokio::sync::broadcast::Receiver;
        use tower::ServiceExt;

        const DOCK: &str = "/api/project-groups/dock-pins";

        fn publish(db: &DbPool, project_id: i64) {
            let sql = "UPDATE projects SET is_public = 1 WHERE id = ?1";
            db.write().unwrap().execute(sql, [project_id]).unwrap();
        }

        /// Change `is_active` or `is_admin` behind the router's back.
        fn set_user(db: &DbPool, user_id: i64, column: &str, value: bool) {
            let sql = format!("UPDATE users SET {column} = ?1 WHERE id = ?2");
            let conn = db.write().unwrap();
            conn.execute(&sql, rusqlite::params![value, user_id])
                .unwrap();
        }

        fn set_viewer(db: &DbPool, project_id: i64, user_id: i64, member: bool) {
            let conn = db.write().unwrap();
            if member {
                crate::db::queries::members::upsert_member(
                    &conn,
                    project_id,
                    user_id,
                    crate::db::models::Role::Viewer,
                )
                .unwrap();
            } else {
                crate::db::queries::members::remove_member(&conn, project_id, user_id).unwrap();
            }
        }

        /// A project whose only member is `viewer`, or that has no members.
        fn add_project(db: &DbPool, identifier: &str, viewer: Option<i64>) -> i64 {
            let id = {
                let conn = db.write().unwrap();
                crate::db::queries::create_project(
                    &conn,
                    &crate::db::models::CreateProject {
                        name: identifier.into(),
                        identifier: identifier.into(),
                        ..Default::default()
                    },
                )
                .unwrap()
                .id
            };
            if let Some(user_id) = viewer {
                set_viewer(db, id, user_id, true);
            }
            id
        }

        /// The router with no caller at all.
        fn signed_out(db: &DbPool) -> axum::Router {
            crate::api::router(db.clone(), &[])
                .layer(axum::Extension(RealtimeHub::new()))
                .layer(axum::Extension(
                    None::<crate::resolve_caller::ResolvedIdentity>,
                ))
        }

        fn pin(project_id: i64, pinned: bool) -> Value {
            json!({ "project_id": project_id, "pinned": pinned })
        }

        fn import(ids: &[i64]) -> Value {
            json!({ "import_ids": ids })
        }

        /// The dock as the layout reports it: null until the account saves one.
        async fn dock(app: &axum::Router) -> Value {
            let resp = json_get(app, "/api/project-groups/layout").await;
            assert_eq!(resp.status(), StatusCode::OK);
            let layout = parse_json(resp).await;
            let pins = layout.get("dock_pins").cloned();
            pins.unwrap_or_else(|| panic!("the layout has no dock_pins: {layout}"))
        }

        /// An accepted change, answered with the dock and nothing else.
        async fn change(app: &axum::Router, body: Value) -> Value {
            let resp = json_put(app, DOCK, body).await;
            assert_eq!(resp.status(), StatusCode::OK);
            let answer = parse_json(resp).await;
            assert_eq!(
                answer.as_object().map(|fields| fields.len()),
                Some(1),
                "{answer}"
            );
            answer["dock_pins"].clone()
        }

        async fn put_status(app: &axum::Router, body: Value) -> StatusCode {
            json_put(app, DOCK, body).await.status()
        }

        /// A change from a tab that says which account it was loaded for.
        async fn put_expecting(
            app: &axum::Router,
            expected_user: &str,
            body: Value,
        ) -> axum::response::Response {
            let request = axum::http::Request::builder()
                .method("PUT")
                .uri(DOCK)
                .header("content-type", "application/json")
                .header("x-lific-expected-user", expected_user)
                .body(axum::body::Body::from(body.to_string()))
                .unwrap();
            app.clone().oneshot(request).await.unwrap()
        }

        fn announced(events: &mut Receiver<RealtimeMessage>) -> usize {
            let mut seen = 0;
            while let Ok(message) = events.try_recv() {
                assert_eq!(message.event, RealtimeEvent::ProjectGroupsChanged);
                seen += 1;
            }
            seen
        }

        /// Two sessions of one account stand in for two browsers, or two
        /// origins of one server: they read and edit the same saved dock.
        #[tokio::test]
        async fn the_dock_follows_the_account_between_browsers_in_order() {
            let (db, _admin, _lead, maintainer, viewer, _non_member, mem) = setup_membership_test();
            let a = add_project(&db, "AAA", Some(viewer.id));
            let b = add_project(&db, "BBB", Some(viewer.id));
            let secret = add_project(&db, "SEC", None);
            let hub = RealtimeHub::new();
            let mut events = hub.subscribe();
            let laptop = app_as_user_with_realtime(db.clone(), &viewer, hub.clone());
            let phone = app_as_user_with_realtime(db.clone(), &viewer, hub);

            // Null rather than empty: the dock still shows first-use shortcuts.
            assert_eq!(dock(&phone).await, Value::Null);
            // The first import keeps the browser's order and skips repeats,
            // missing projects and projects this account can't read.
            assert_eq!(
                change(&laptop, import(&[b, secret, mem, b, 99_999])).await,
                json!([b, mem])
            );
            assert_eq!(dock(&phone).await, json!([b, mem]));
            // Any later import, such as another browser's older copy, is ignored.
            assert_eq!(change(&phone, import(&[a])).await, json!([b, mem]));

            // Another account keeps its own dock, starting from its own defaults.
            let other = app_as_user(db.clone(), &maintainer);
            assert_eq!(dock(&other).await, Value::Null);
            assert_eq!(change(&other, pin(mem, false)).await, json!([]));
            assert_eq!(dock(&phone).await, json!([b, mem]));

            // A change applies to the saved dock, not the sender's copy: the
            // laptop never saw `a` arrive, and removing `mem` there keeps it.
            assert_eq!(change(&phone, pin(a, true)).await, json!([a, b, mem]));
            assert_eq!(change(&laptop, pin(mem, false)).await, json!([a, b]));
            assert_eq!(dock(&phone).await, json!([a, b]));
            // Repeats leave the order alone, and a new pin goes in front.
            assert_eq!(change(&laptop, pin(b, true)).await, json!([a, b]));
            assert_eq!(change(&phone, pin(mem, false)).await, json!([a, b]));
            assert_eq!(change(&laptop, pin(mem, true)).await, json!([mem, a, b]));

            // Unpinning everything saves an empty dock, which no import refills.
            for project in [mem, a, b] {
                change(&phone, pin(project, false)).await;
            }
            assert_eq!(dock(&laptop).await, json!([]));
            assert_eq!(change(&laptop, import(&[a, b])).await, json!([]));

            assert_eq!(
                announced(&mut events),
                11,
                "every accepted change tells the account's browsers to refresh"
            );
        }

        #[tokio::test]
        async fn refused_changes_leak_nothing_and_save_nothing() {
            let (db, admin, _lead, _maintainer, _viewer, non_member, project) =
                setup_membership_test();
            add_project(&db, "SEC", None);
            let hub = RealtimeHub::new();
            let mut events = hub.subscribe();
            let app = app_as_user_with_realtime(db.clone(), &non_member, hub.clone());

            // A project the caller can't read and one that doesn't exist are
            // refused alike, pinned or not, so a refusal can't probe ids.
            let mut refusals = Vec::new();
            for body in [pin(project, true), pin(project, false), pin(99_999, true)] {
                let resp = json_put(&app, DOCK, body).await;
                assert_eq!(resp.status(), StatusCode::FORBIDDEN);
                refusals.push(parse_json(resp).await);
            }
            assert!(refusals.iter().all(|r| *r == refusals[0]), "{refusals:?}");

            // A request is one change, in exactly one of the two shapes.
            for body in [
                json!({ "project_id": project, "pinned": true, "import_ids": [project] }),
                json!({ "import_ids": [project], "replace": true }),
                json!({ "project_id": project }),
                json!({}),
            ] {
                let status = put_status(&app, body.clone()).await;
                assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
            }

            // An admin can read any id, so only the write can refuse a missing
            // project, and it takes the first edit's default pins with it.
            let admin_app = app_as_user_with_realtime(db.clone(), &admin, hub);
            assert_eq!(
                put_status(&admin_app, pin(99_999, true)).await,
                StatusCode::NOT_FOUND
            );
            assert_eq!(dock(&admin_app).await, Value::Null);
            assert_eq!(dock(&app).await, Value::Null);
            assert_eq!(announced(&mut events), 0, "refusals announce nothing");

            // Anyone may pin a published project. The defaults the first edit
            // saves still leave out the project this account can't read.
            publish(&db, project);
            assert_eq!(change(&app, pin(project, true)).await, json!([project]));

            // No caller, or one disabled since signing in, changes nothing.
            assert_eq!(
                put_status(&signed_out(&db), import(&[project])).await,
                StatusCode::FORBIDDEN
            );
            set_user(&db, non_member.id, "is_active", false);
            assert_eq!(
                put_status(&app, pin(project, false)).await,
                StatusCode::FORBIDDEN
            );
            set_user(&db, non_member.id, "is_active", true);
            assert_eq!(dock(&app).await, json!([project]));
        }

        #[tokio::test]
        async fn a_pin_hides_while_access_is_lost_and_returns_with_it() {
            let (db, admin, _lead, _maintainer, viewer, _non_member, mem) = setup_membership_test();
            let a = add_project(&db, "AAA", Some(viewer.id));
            let app = app_as_user(db.clone(), &viewer);
            assert_eq!(change(&app, import(&[a, mem])).await, json!([a, mem]));

            // The pin outlives the membership, but neither the layout nor the
            // answer to another change shows it, and it can't be pinned again.
            set_viewer(&db, a, viewer.id, false);
            assert_eq!(dock(&app).await, json!([mem]));
            assert_eq!(put_status(&app, pin(a, true)).await, StatusCode::FORBIDDEN);
            assert_eq!(change(&app, pin(mem, false)).await, json!([]));
            set_viewer(&db, a, viewer.id, true);
            assert_eq!(dock(&app).await, json!([a]));

            // The write rereads access instead of trusting the request's
            // identity, which this router never refreshes: once demoted, the
            // admin loses a project they could only reach as an admin. The
            // stale identity passes the read check, so the write refuses the
            // pin as not found.
            let admin_app = app_as_user(db.clone(), &admin);
            assert_eq!(change(&admin_app, import(&[mem])).await, json!([mem]));
            set_user(&db, admin.id, "is_admin", false);
            assert_eq!(change(&admin_app, import(&[mem])).await, json!([]));
            assert_eq!(
                put_status(&admin_app, pin(mem, true)).await,
                StatusCode::NOT_FOUND
            );
            set_user(&db, admin.id, "is_admin", true);
            assert_eq!(dock(&admin_app).await, json!([mem]));
        }

        /// Tabs on other ports of one host share the session cookie but not
        /// local storage, so an old tab can outlive a sign-in made on another
        /// port. Its pins must not land in the account signed in now.
        #[tokio::test]
        async fn a_tab_loaded_for_another_account_changes_nothing() {
            let (db, _admin, _lead, maintainer, viewer, _non_member, mem) = setup_membership_test();
            let hub = RealtimeHub::new();
            let mut events = hub.subscribe();
            // The session is now the viewer's. Old tabs still expect the
            // maintainer, or send something that isn't an account id.
            let app = app_as_user_with_realtime(db.clone(), &viewer, hub);
            let stale = [maintainer.id.to_string(), "viewer".into(), String::new()];
            for expected in &stale {
                for body in [import(&[mem]), pin(mem, true)] {
                    let resp = put_expecting(&app, expected, body).await;
                    assert_eq!(resp.status(), StatusCode::CONFLICT, "{expected:?}");
                    let error = parse_json(resp).await["error"].clone();
                    assert!(error.as_str().unwrap().contains("Reload"), "{error}");
                }
            }
            // The viewer's own first import is still to come.
            assert_eq!(dock(&app).await, Value::Null);
            assert_eq!(announced(&mut events), 0, "refusals announce nothing");

            let resp = put_expecting(&app, &viewer.id.to_string(), import(&[mem])).await;
            assert_eq!(resp.status(), StatusCode::OK);
            assert_eq!(parse_json(resp).await, json!({ "dock_pins": [mem] }));
            assert_eq!(announced(&mut events), 1);
        }
    }
}
