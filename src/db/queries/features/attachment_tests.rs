//! A Feature keeps the files its description uses (migration 083), on the
//! same terms an issue or page keeps its links.

use super::*;
use crate::db::{self, queries};
use queries::attachments as att;

struct Fixture {
    db: db::DbPool,
    project: i64,
    other_project: i64,
    /// Maintainer who uploads the files the tests reference.
    author: i64,
    /// Another non-admin user with uploads of their own.
    stranger: i64,
    admin: i64,
}

fn user(conn: &Connection, username: &str, is_admin: bool) -> i64 {
    conn.execute(
        "INSERT INTO users (username, email, password_hash, display_name, is_admin, is_bot)
         VALUES (?1, ?2, 'x', ?1, ?3, 0)",
        params![username, format!("{username}@test.local"), is_admin],
    )
    .unwrap();
    conn.last_insert_rowid()
}

fn project(conn: &Connection, identifier: &str) -> i64 {
    queries::create_project(
        conn,
        &CreateProject {
            name: identifier.into(),
            identifier: identifier.into(),
            ..Default::default()
        },
    )
    .unwrap()
    .id
}

fn fixture() -> Fixture {
    let db = db::open_memory().expect("test db");
    let conn = db.write().unwrap();
    Fixture {
        project: project(&conn, "SHOP"),
        other_project: project(&conn, "OTH"),
        author: user(&conn, "author", false),
        stranger: user(&conn, "stranger", false),
        admin: user(&conn, "admin", true),
        db: db.clone(),
    }
}

fn as_user(user_id: i64, is_admin: bool) -> AttachmentActor {
    AttachmentActor::Authenticated(CommentActor { user_id, is_admin })
}

fn upload(conn: &Connection, uploader: i64, label: &str) -> i64 {
    let sha = crate::storage::AttachmentStore::hash_bytes(label.as_bytes());
    att::create_attachment(conn, &sha, label, "image/png", 8, Some(uploader))
        .unwrap()
        .id
}

fn embed(ids: &[i64]) -> String {
    ids.iter()
        .map(|id| format!("![shot](/api/attachments/{id})"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn new_feature(
    conn: &Connection,
    project_id: i64,
    description: String,
    actor: AttachmentActor,
) -> Result<Feature, LificError> {
    create_feature_as(
        conn,
        &CreateFeature {
            project_id,
            title: "Refunds".into(),
            emoji: None,
            description,
            module_id: None,
            issue_ids: vec![],
            plan_ids: vec![],
        },
        actor,
    )
}

fn describe(
    conn: &Connection,
    id: i64,
    description: String,
    actor: AttachmentActor,
) -> Result<Feature, LificError> {
    update_feature_as(
        conn,
        id,
        &UpdateFeature {
            description: Some(description),
            ..Default::default()
        },
        actor,
    )
}

fn kept(conn: &Connection, feature_id: i64) -> Vec<i64> {
    conn.prepare(
        "SELECT attachment_id FROM feature_attachments WHERE feature_id = ?1 ORDER BY attachment_id",
    )
    .unwrap()
    .query_map(params![feature_id], |row| row.get(0))
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

fn orphans(conn: &Connection) -> Vec<i64> {
    let mut ids: Vec<i64> = att::find_orphans(conn, -60)
        .unwrap()
        .into_iter()
        .map(|o| o.id)
        .collect();
    ids.sort_unstable();
    ids
}

#[test]
fn a_description_keeps_its_files_and_the_sweep_leaves_them() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let shot = upload(&conn, f.author, "shot");
    let later = upload(&conn, f.author, "later");
    assert_eq!(orphans(&conn), [shot, later], "fresh uploads are unowned");

    let refunds = new_feature(
        &conn,
        f.project,
        format!("Customers can refund.\n\n{}", embed(&[shot])),
        as_user(f.author, false),
    )
    .unwrap();
    assert_eq!(kept(&conn, refunds.id), [shot]);
    assert_eq!(orphans(&conn), [later]);
    assert_eq!(
        att::delete_orphan_attachment(&conn, shot).unwrap(),
        None,
        "the sweep's final check leaves a kept file alone"
    );
    queries::members::upsert_member(&conn, f.project, f.author, Role::Maintainer).unwrap();
    assert_eq!(
        att::list_project_orphans(&conn, f.project, 86_400)
            .unwrap()
            .iter()
            .map(|o| o.id)
            .collect::<Vec<_>>(),
        [later],
        "the Files view's sweep countdown leaves out what a Feature keeps"
    );
    assert_eq!(
        att::list_for_project(&conn, f.project)
            .unwrap()
            .iter()
            .map(|a| a.id)
            .collect::<Vec<_>>(),
        [shot]
    );
    assert_eq!(att::feature_project_ids(&conn, shot).unwrap(), [f.project]);

    // An edit that adds one file and drops the other reconciles both ways.
    describe(&conn, refunds.id, embed(&[later]), as_user(f.author, false)).unwrap();
    assert_eq!(kept(&conn, refunds.id), [later]);
    assert_eq!(orphans(&conn), [shot]);

    // A title change by a signed-in caller keeps what the text still uses.
    update_feature_as(
        &conn,
        refunds.id,
        &UpdateFeature {
            title: Some("Refunds and credits".into()),
            ..Default::default()
        },
        as_user(f.author, false),
    )
    .unwrap();
    assert_eq!(kept(&conn, refunds.id), [later]);
}

#[test]
fn only_files_the_caller_may_introduce_are_kept() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let theirs = upload(&conn, f.stranger, "theirs");
    let in_project = upload(&conn, f.stranger, "in-project");
    let elsewhere = upload(&conn, f.stranger, "elsewhere");
    let issue = queries::create_issue(
        &conn,
        &CreateIssue {
            project_id: f.project,
            title: "Screenshot".into(),
            ..Default::default()
        },
    )
    .unwrap();
    att::link_attachment(&conn, in_project, AttachmentEntity::Issue, issue.id).unwrap();
    let other_issue = queries::create_issue(
        &conn,
        &CreateIssue {
            project_id: f.other_project,
            title: "Theirs".into(),
            ..Default::default()
        },
    )
    .unwrap();
    att::link_attachment(&conn, elsewhere, AttachmentEntity::Issue, other_issue.id).unwrap();

    // Someone else's unlinked upload, and a file used only in another
    // project, stay out; a file already used in this project is kept.
    let refunds = new_feature(
        &conn,
        f.project,
        embed(&[theirs, in_project, elsewhere, 99_999]),
        as_user(f.author, false),
    )
    .unwrap();
    assert_eq!(kept(&conn, refunds.id), [in_project]);
    assert_eq!(orphans(&conn), [theirs], "the refused upload stays unowned");
    assert!(
        att::feature_project_ids(&conn, elsewhere)
            .unwrap()
            .is_empty(),
        "another project's file does not become readable through this one"
    );

    // Once a Feature keeps a file, another Feature of the project may use it,
    // but a Feature of another project may not.
    let mine = upload(&conn, f.author, "mine");
    describe(
        &conn,
        refunds.id,
        embed(&[in_project, mine]),
        as_user(f.author, false),
    )
    .unwrap();
    let credits =
        new_feature(&conn, f.project, embed(&[mine]), as_user(f.stranger, false)).unwrap();
    assert_eq!(kept(&conn, credits.id), [mine]);
    let foreign = new_feature(
        &conn,
        f.other_project,
        embed(&[mine]),
        as_user(f.stranger, false),
    )
    .unwrap();
    assert!(kept(&conn, foreign.id).is_empty());

    // An administrator may introduce any file.
    describe(&conn, refunds.id, embed(&[theirs]), as_user(f.admin, true)).unwrap();
    assert_eq!(kept(&conn, refunds.id), [theirs]);
}

#[test]
fn an_unattributed_write_refuses_rather_than_losing_a_file() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let shot = upload(&conn, f.author, "shot");

    let refused = create_feature(
        &conn,
        &CreateFeature {
            project_id: f.project,
            title: "Refunds".into(),
            emoji: None,
            description: embed(&[shot]),
            module_id: None,
            issue_ids: vec![],
            plan_ids: vec![],
        },
    );
    let Err(LificError::BadRequest(message)) = refused else {
        panic!("expected a 400, got {refused:?}");
    };
    assert!(message.contains(&shot.to_string()), "{message}");
    let features: i64 = conn
        .query_row("SELECT count(*) FROM features", [], |row| row.get(0))
        .unwrap();
    assert_eq!(features, 0, "a refused create leaves no feature behind");

    // Plain Markdown, or a path that names no file, is fine.
    let refunds = create_feature(
        &conn,
        &CreateFeature {
            project_id: f.project,
            title: "Refunds".into(),
            emoji: None,
            description: "Partial refunds. See `/api/attachments/99999` for nothing.".into(),
            module_id: None,
            issue_ids: vec![],
            plan_ids: vec![],
        },
    )
    .unwrap();

    let refused = update_feature(
        &conn,
        refunds.id,
        &UpdateFeature {
            description: Some(embed(&[shot])),
            ..Default::default()
        },
    );
    assert!(
        matches!(refused, Err(LificError::BadRequest(_))),
        "{refused:?}"
    );
    assert_eq!(
        get_feature(&conn, refunds.id).unwrap().description,
        "Partial refunds. See `/api/attachments/99999` for nothing."
    );

    // Once a signed-in save keeps the file, unattributed edits that leave
    // the reference in place, or change only the title, go through and drop
    // nothing.
    describe(&conn, refunds.id, embed(&[shot]), as_user(f.author, false)).unwrap();
    update_feature(
        &conn,
        refunds.id,
        &UpdateFeature {
            description: Some(format!("Now with words.\n{}", embed(&[shot]))),
            ..Default::default()
        },
    )
    .unwrap();
    update_feature(
        &conn,
        refunds.id,
        &UpdateFeature {
            description: Some("Words only.".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        kept(&conn, refunds.id),
        [shot],
        "an unattributed write cannot release a file either"
    );
}

#[test]
fn deleting_a_feature_releases_its_files() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let shot = upload(&conn, f.author, "shot");
    let refunds = new_feature(&conn, f.project, embed(&[shot]), as_user(f.author, false)).unwrap();
    assert!(orphans(&conn).is_empty());

    delete_feature(&conn, refunds.id).unwrap();
    assert!(kept(&conn, refunds.id).is_empty());
    assert_eq!(orphans(&conn), [shot]);
    assert!(
        att::delete_orphan_attachment(&conn, shot)
            .unwrap()
            .is_some()
    );
}

#[test]
fn a_description_over_the_reference_cap_is_refused() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let ids: Vec<i64> = (1..=(att::MAX_BODY_REFERENCES as i64 + 1)).collect();
    let refused = new_feature(&conn, f.project, embed(&ids), as_user(f.author, false));
    assert!(
        matches!(refused, Err(LificError::BadRequest(_))),
        "{refused:?}"
    );
}
