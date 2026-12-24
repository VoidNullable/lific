//! `GET /api/attachments?entity_type=issue|page&entity_id=N&include_comments=true`:
//! every file an issue or page uses, from its own text and from its live
//! comments, once per attachment id, behind the same read gate as the plain
//! listing.

use crate::api::test_helpers::*;
use crate::db::DbPool;
use crate::db::models::*;
use crate::db::queries::{self, attachments as q};
use axum::http::StatusCode;
use rusqlite::params;
use serde_json::Value;

fn sha(label: &str) -> String {
    crate::storage::AttachmentStore::hash_bytes(label.as_bytes())
}

fn attachment(db: &DbPool, label: &str, bytes_label: &str) -> i64 {
    let conn = db.write().unwrap();
    q::create_attachment(
        &conn,
        &sha(bytes_label),
        &format!("{label}.png"),
        "image/png",
        8,
        None,
    )
    .unwrap()
    .id
}

fn issue(db: &DbPool, project_id: i64, title: &str) -> i64 {
    let conn = db.write().unwrap();
    queries::create_issue(
        &conn,
        &CreateIssue {
            project_id,
            title: title.into(),
            ..Default::default()
        },
    )
    .unwrap()
    .id
}

fn page(db: &DbPool, project_id: Option<i64>, title: &str) -> i64 {
    let conn = db.write().unwrap();
    queries::create_page(
        &conn,
        &CreatePage {
            project_id,
            title: title.into(),
            ..Default::default()
        },
    )
    .unwrap()
    .id
}

/// A comment with a fixed creation time, so ordering is deterministic.
fn comment(db: &DbPool, parent: AttachmentEntity, parent_id: i64, at: &str, kind: &str) -> i64 {
    let conn = db.write().unwrap();
    let column = match parent {
        AttachmentEntity::Issue => "issue_id",
        AttachmentEntity::Page => "page_id",
        AttachmentEntity::Comment => unreachable!(),
    };
    let user_id: i64 = conn
        .query_row("SELECT id FROM users ORDER BY id LIMIT 1", [], |row| {
            row.get(0)
        })
        .unwrap();
    conn.execute(
        &format!(
            "INSERT INTO comments ({column}, user_id, content, kind, created_at)
             VALUES (?1, ?2, 'see attachment', ?3, ?4)"
        ),
        params![parent_id, user_id, kind, at],
    )
    .unwrap();
    conn.last_insert_rowid()
}

fn link(db: &DbPool, attachment_id: i64, entity: AttachmentEntity, entity_id: i64) {
    let conn = db.write().unwrap();
    q::link_attachment(&conn, attachment_id, entity, entity_id).unwrap();
}

fn anonymous_app(db: &DbPool) -> axum::Router {
    with_client_ip_test_layers(
        crate::api::router(db.clone(), &[]).layer(axum::Extension(
            None::<crate::resolve_caller::ResolvedIdentity>,
        )),
        test_peer(),
    )
}

fn uri(entity: &str, id: i64) -> String {
    format!("/api/attachments?entity_type={entity}&entity_id={id}&include_comments=true")
}

async fn get_rows(app: &axum::Router, uri: &str) -> Vec<Value> {
    let resp = json_get(app, uri).await;
    assert_eq!(resp.status(), StatusCode::OK, "{uri}");
    parse_json(resp).await.as_array().unwrap().clone()
}

fn ids(rows: &[Value]) -> Vec<i64> {
    rows.iter().map(|row| row["id"].as_i64().unwrap()).collect()
}

fn comment_ids(row: &Value) -> Vec<i64> {
    row["comments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_i64().unwrap())
        .collect()
}

#[tokio::test]
async fn include_comments_lists_document_and_comment_files_once_per_id() {
    let (db, _admin, _lead, _maintainer, viewer, _non_member, project_id) = setup_membership_test();
    let target = issue(&db, project_id, "target");
    let other = issue(&db, project_id, "other");

    let direct = attachment(&db, "direct", "direct");
    let both = attachment(&db, "both", "both");
    let old = attachment(&db, "old", "old");
    let elsewhere = attachment(&db, "elsewhere", "elsewhere");
    let shared = attachment(&db, "shared", "shared");
    // Two rows over the same bytes stay two files.
    let twin_a = attachment(&db, "twin-a", "twin");
    let twin_b = attachment(&db, "twin-b", "twin");
    let deleted_only = attachment(&db, "deleted-only", "deleted-only");

    link(&db, direct, AttachmentEntity::Issue, target);
    link(&db, both, AttachmentEntity::Issue, target);
    link(&db, twin_a, AttachmentEntity::Issue, target);

    // 60 comments, more than one default comment page, oldest first.
    let mut thread = Vec::new();
    for minute in 0..60 {
        thread.push(comment(
            &db,
            AttachmentEntity::Issue,
            target,
            &format!("2026-01-01 10:{minute:02}:00"),
            "comment",
        ));
    }
    let oldest = thread[0];
    let decision = comment(
        &db,
        AttachmentEntity::Issue,
        target,
        "2026-01-02 09:00:00",
        "decision",
    );
    link(&db, old, AttachmentEntity::Comment, oldest);
    link(&db, both, AttachmentEntity::Comment, thread[10]);
    link(&db, both, AttachmentEntity::Comment, decision);
    link(&db, twin_b, AttachmentEntity::Comment, thread[30]);
    link(&db, shared, AttachmentEntity::Comment, thread[20]);

    // Another issue's references never show up here.
    let other_comment = comment(
        &db,
        AttachmentEntity::Issue,
        other,
        "2026-01-03 09:00:00",
        "comment",
    );
    link(&db, elsewhere, AttachmentEntity::Issue, other);
    link(&db, elsewhere, AttachmentEntity::Comment, other_comment);
    link(&db, shared, AttachmentEntity::Comment, other_comment);
    link(&db, shared, AttachmentEntity::Issue, other);

    // A deleted comment's file is gone, and so is its entry on a file that
    // another live comment still links.
    let deleted = comment(
        &db,
        AttachmentEntity::Issue,
        target,
        "2026-01-05 09:00:00",
        "comment",
    );
    link(&db, deleted_only, AttachmentEntity::Comment, deleted);
    link(&db, both, AttachmentEntity::Comment, deleted);
    {
        let conn = db.write().unwrap();
        queries::comments::delete_comment(&conn, deleted).unwrap();
    }

    let app = app_as_user(db.clone(), &viewer);
    let rows = get_rows(&app, &uri("issue", target)).await;

    // Document links first in link order, then comment-only files by their
    // newest comment, newest first.
    assert_eq!(ids(&rows), vec![direct, both, twin_a, twin_b, shared, old]);

    let row = |id: i64| rows.iter().find(|r| r["id"] == id).unwrap();

    assert_eq!(row(direct)["on_document"], true);
    assert_eq!(comment_ids(row(direct)), Vec::<i64>::new());

    assert_eq!(row(both)["on_document"], true);
    assert_eq!(comment_ids(row(both)), vec![decision, thread[10]]);
    assert_eq!(row(both)["comments"][0]["kind"], "decision");
    assert_eq!(
        row(both)["comments"][0]["created_at"],
        "2026-01-02 09:00:00"
    );
    assert_eq!(row(both)["comments"][1]["kind"], "comment");

    assert_eq!(row(old)["on_document"], false);
    assert_eq!(comment_ids(row(old)), vec![oldest]);

    assert_eq!(row(twin_a)["on_document"], true);
    assert_eq!(row(twin_b)["on_document"], false);
    assert_eq!(comment_ids(row(twin_b)), vec![thread[30]]);

    assert_eq!(row(shared)["on_document"], false);
    assert_eq!(comment_ids(row(shared)), vec![thread[20]]);

    // Each row is the ordinary attachment record, flattened.
    let first = row(direct).as_object().unwrap();
    let mut keys: Vec<&str> = first.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        vec![
            "alt_text",
            "comments",
            "created_at",
            "filename",
            "has_thumbnail",
            "height",
            "id",
            "mime",
            "on_document",
            "size_bytes",
            "uploader_id",
            "width",
        ]
    );
    assert_eq!(first["filename"], "direct.png");
    assert_eq!(first["mime"], "image/png");
    assert_eq!(
        row(both)["comments"][0].as_object().unwrap().len(),
        3,
        "a comment entry is exactly id, kind and created_at"
    );
}

#[tokio::test]
async fn without_the_flag_the_listing_is_unchanged() {
    let (db, _admin, _lead, _maintainer, viewer, _non_member, project_id) = setup_membership_test();
    let target = issue(&db, project_id, "target");
    let direct = attachment(&db, "direct", "direct");
    let in_comment = attachment(&db, "in-comment", "in-comment");
    link(&db, direct, AttachmentEntity::Issue, target);
    let c = comment(
        &db,
        AttachmentEntity::Issue,
        target,
        "2026-01-01 10:00:00",
        "comment",
    );
    link(&db, in_comment, AttachmentEntity::Comment, c);

    let app = app_as_user(db.clone(), &viewer);
    for query in ["", "&include_comments=false"] {
        let rows = get_rows(
            &app,
            &format!("/api/attachments?entity_type=issue&entity_id={target}{query}"),
        )
        .await;
        assert_eq!(ids(&rows), vec![direct]);
        let object = rows[0].as_object().unwrap();
        assert!(!object.contains_key("on_document"));
        assert!(!object.contains_key("comments"));
        assert!(!object.contains_key("sha256"));
    }
}

#[tokio::test]
async fn pages_list_their_comment_files_too() {
    let (db, _admin, _lead, _maintainer, viewer, _non_member, project_id) = setup_membership_test();
    let target = page(&db, Some(project_id), "notes");
    let other = page(&db, Some(project_id), "other notes");
    let direct = attachment(&db, "direct", "direct");
    let in_comment = attachment(&db, "in-comment", "in-comment");
    let elsewhere = attachment(&db, "elsewhere", "elsewhere");
    link(&db, direct, AttachmentEntity::Page, target);
    let c = comment(
        &db,
        AttachmentEntity::Page,
        target,
        "2026-01-01 10:00:00",
        "comment",
    );
    link(&db, in_comment, AttachmentEntity::Comment, c);
    let other_comment = comment(
        &db,
        AttachmentEntity::Page,
        other,
        "2026-01-01 11:00:00",
        "comment",
    );
    link(&db, elsewhere, AttachmentEntity::Comment, other_comment);

    let app = app_as_user(db.clone(), &viewer);
    let rows = get_rows(&app, &uri("page", target)).await;
    assert_eq!(ids(&rows), vec![direct, in_comment]);
    assert_eq!(rows[0]["on_document"], true);
    assert_eq!(rows[1]["on_document"], false);
    assert_eq!(comment_ids(&rows[1]), vec![c]);
}

#[tokio::test]
async fn include_comments_keeps_the_read_gate() {
    let (db, admin, _lead, _maintainer, viewer, non_member, project_id) = setup_membership_test();
    let target = issue(&db, project_id, "target");
    let file = attachment(&db, "file", "file");
    let c = comment(
        &db,
        AttachmentEntity::Issue,
        target,
        "2026-01-01 10:00:00",
        "comment",
    );
    link(&db, file, AttachmentEntity::Comment, c);

    let workspace_page = page(&db, None, "workspace notes");
    let wc = comment(
        &db,
        AttachmentEntity::Page,
        workspace_page,
        "2026-01-01 10:00:00",
        "comment",
    );
    link(&db, file, AttachmentEntity::Comment, wc);

    let anonymous = anonymous_app(&db);
    let non_member_app = app_as_user(db.clone(), &non_member);
    let viewer_app = app_as_user(db.clone(), &viewer);
    let admin_app = app_as_user(db.clone(), &admin);

    // Private project: members read, nobody else.
    assert_eq!(
        json_get(&non_member_app, &uri("issue", target))
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        json_get(&anonymous, &uri("issue", target)).await.status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        ids(&get_rows(&viewer_app, &uri("issue", target)).await),
        vec![file]
    );

    // Workspace page: workspace admins only, never anonymous.
    assert_eq!(
        json_get(&viewer_app, &uri("page", workspace_page))
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        json_get(&anonymous, &uri("page", workspace_page))
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        ids(&get_rows(&admin_app, &uri("page", workspace_page)).await),
        vec![file]
    );

    // A published project is readable by anyone, the same as the plain list.
    {
        let conn = db.write().unwrap();
        conn.execute(
            "UPDATE projects SET is_public = 1 WHERE id = ?1",
            params![project_id],
        )
        .unwrap();
    }
    assert_eq!(
        ids(&get_rows(&anonymous, &uri("issue", target)).await),
        vec![file]
    );
    assert_eq!(
        ids(&get_rows(&non_member_app, &uri("issue", target)).await),
        vec![file]
    );

    // A deleted issue is not found, not an empty list.
    {
        let conn = db.write().unwrap();
        queries::delete_issue(&conn, target).unwrap();
    }
    assert_eq!(
        json_get(&viewer_app, &uri("issue", target)).await.status(),
        StatusCode::NOT_FOUND
    );

    // The flag means nothing for a comment.
    assert_eq!(
        json_get(&admin_app, &uri("comment", wc)).await.status(),
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn project_file_search_keeps_the_read_gate_and_reaches_signed_out_readers() {
    let (db, _admin, _lead, _maintainer, viewer, non_member, project_id) = setup_membership_test();
    let target = issue(&db, project_id, "target");
    let private = crate::db::queries::create_project(
        &db.write().unwrap(),
        &crate::db::models::CreateProject {
            name: "Private".into(),
            identifier: "PRV".into(),
            ..Default::default()
        },
    )
    .unwrap()
    .id;
    let hidden = issue(&db, private, "hidden");
    for (sha, name, entity) in [
        ("done", "100%_done", target),
        ("near", "100x_done", target),
        ("umlaut", "Übersicht", target),
        ("secret", "100%_done secret", hidden),
    ] {
        let id = attachment(&db, name, sha);
        link(&db, id, AttachmentEntity::Issue, entity);
    }
    let uri = |project: i64, search: &str| {
        format!("/api/projects/{project}/attachments?search={search}&mime_class=image")
    };

    let member = app_as_user(db.clone(), &viewer);
    let stranger = app_as_user(db.clone(), &non_member);
    let anonymous = anonymous_app(&db);
    assert_eq!(
        json_get(&stranger, &uri(project_id, "done")).await.status(),
        StatusCode::FORBIDDEN
    );
    assert_ne!(
        json_get(&anonymous, &uri(project_id, "done"))
            .await
            .status(),
        StatusCode::OK
    );

    db.write()
        .unwrap()
        .execute(
            "UPDATE projects SET is_public = 1 WHERE id = ?1",
            params![project_id],
        )
        .unwrap();
    for app in [&member, &anonymous] {
        for (search, expected) in [
            ("100%25_DONE", "100%_done.png"),
            ("%C3%BCbersicht", "Übersicht.png"),
        ] {
            let body = parse_json(json_get(app, &uri(project_id, search)).await).await;
            assert_eq!(body["total_count"], 1, "{search}: {body}");
            assert_eq!(body["items"][0]["filename"], expected);
            assert_eq!(body["items"][0]["has_thumbnail"], false);
        }
        assert_ne!(
            json_get(app, &uri(private, "secret")).await.status(),
            StatusCode::OK,
            "a private project stays closed"
        );
    }
}
