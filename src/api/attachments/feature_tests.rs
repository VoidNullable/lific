//! A file embedded in a Feature's description, end to end over REST: kept by
//! the save, readable by the project's readers, left alone by the orphan
//! sweep, and released when the description stops using it (migration 083).

use super::api_tests::upload;
use crate::api::test_helpers::*;
use crate::db::models::*;
use crate::storage::AttachmentStore;
use axum::http::StatusCode;
use http_body_util::BodyExt;
use serde_json::json;

/// A signed-in app for `user` over a store every app in the test shares, so
/// one user's upload is the bytes another user downloads.
fn app_for(db: &crate::db::DbPool, user: &User, store: &AttachmentStore) -> axum::Router {
    let auth_user = AuthUser {
        id: user.id,
        username: user.username.clone(),
        display_name: user.display_name.clone(),
        is_admin: user.is_admin,
    };
    let identity = crate::resolve_caller::ResolvedIdentity {
        user: auth_user.clone(),
        transport: crate::actor::Transport::Web,
    };
    let router = with_attachment_layers_store(crate::api::router(db.clone(), &[]), store.clone())
        .layer(axum::Extension(crate::realtime::RealtimeHub::new()))
        .layer(axum::Extension(crate::config::AuthConfig {
            allow_signup: true,
            required: true,
            secure_cookies: false,
        }))
        .layer(axum::Extension(Some(auth_user)))
        .layer(axum::Extension(Some(identity)));
    with_session_header(router, db, user.id)
}

fn png(label: &str) -> Vec<u8> {
    let mut bytes = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    bytes.extend_from_slice(label.as_bytes());
    bytes
}

async fn upload_png(app: &axum::Router, label: &str) -> i64 {
    let resp = upload(app, &format!("{label}.png"), "image/png", &png(label), None).await;
    assert_eq!(resp.status(), StatusCode::OK);
    parse_json(resp).await["id"].as_i64().unwrap()
}

async fn download(app: &axum::Router, id: i64) -> (StatusCode, Vec<u8>) {
    let resp = json_get(app, &format!("/api/attachments/{id}")).await;
    let status = resp.status();
    let body = resp
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec();
    (status, body)
}

#[tokio::test]
async fn a_feature_description_keeps_its_uploads_through_the_sweep() {
    let (db, _admin, _lead, maintainer, viewer, non_member, project_id) = setup_membership_test();
    let (store, _guard) = test_attachment_store();
    let maintainer_app = app_for(&db, &maintainer, &store);
    let viewer_app = app_for(&db, &viewer, &store);
    let outsider_app = app_for(&db, &non_member, &store);

    // The web editor uploads without a link, then saves the Markdown it
    // inserted.
    let shot = upload_png(&maintainer_app, "shot").await;
    let created = json_post(
        &maintainer_app,
        "/api/features",
        json!({
            "project_id": project_id,
            "title": "Refunds",
            "description": format!("Partial refunds.\n\n![shot](/api/attachments/{shot})"),
        }),
    )
    .await;
    assert_eq!(created.status(), StatusCode::OK);
    let feature_id = parse_json(created).await["id"].as_i64().unwrap();

    // A day later the sweep runs; the file is still there for every reader.
    assert_eq!(crate::storage::sweep_orphans(&db, &store, -1).unwrap(), 0);
    assert_eq!(
        download(&viewer_app, shot).await,
        (StatusCode::OK, png("shot"))
    );
    assert_eq!(
        download(&outsider_app, shot).await.0,
        StatusCode::FORBIDDEN,
        "keeping a file opens it to the project's readers only"
    );

    // Someone else's unlinked upload cannot be pulled in by naming its id.
    let theirs = upload_png(&outsider_app, "theirs").await;
    let edited = json_put(
        &maintainer_app,
        &format!("/api/features/{feature_id}"),
        json!({
            "description": format!(
                "![shot](/api/attachments/{shot}) ![theirs](/api/attachments/{theirs})"
            ),
        }),
    )
    .await;
    assert_eq!(edited.status(), StatusCode::OK);
    assert_eq!(
        download(&viewer_app, theirs).await.0,
        StatusCode::FORBIDDEN,
        "a file the editor may not introduce stays private to its uploader"
    );
    assert_eq!(
        crate::storage::sweep_orphans(&db, &store, -1).unwrap(),
        1,
        "only the unowned stranger's upload is swept"
    );
    assert_eq!(download(&viewer_app, shot).await.0, StatusCode::OK);

    // Dropping the reference releases the file to the sweep.
    let edited = json_put(
        &maintainer_app,
        &format!("/api/features/{feature_id}"),
        json!({"description": "Partial refunds, no picture."}),
    )
    .await;
    assert_eq!(edited.status(), StatusCode::OK);
    assert_eq!(crate::storage::sweep_orphans(&db, &store, -1).unwrap(), 1);
    assert_eq!(
        download(&maintainer_app, shot).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn a_feature_maintainer_may_delete_the_file_and_a_viewer_may_not() {
    let (db, _admin, lead, maintainer, viewer, _non_member, project_id) = setup_membership_test();
    let (store, _guard) = test_attachment_store();
    let lead_app = app_for(&db, &lead, &store);
    let maintainer_app = app_for(&db, &maintainer, &store);
    let viewer_app = app_for(&db, &viewer, &store);

    let shot = upload_png(&lead_app, "shot").await;
    let created = json_post(
        &lead_app,
        "/api/features",
        json!({
            "project_id": project_id,
            "title": "Refunds",
            "description": format!("![shot](/api/attachments/{shot})"),
        }),
    )
    .await;
    assert_eq!(created.status(), StatusCode::OK);

    let resp = json_delete(&viewer_app, &format!("/api/attachments/{shot}")).await;
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let resp = json_delete(&maintainer_app, &format!("/api/attachments/{shot}")).await;
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(download(&lead_app, shot).await.0, StatusCode::NOT_FOUND);
}
