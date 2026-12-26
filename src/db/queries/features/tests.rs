use super::*;
use crate::db::{self, queries};

struct Fixture {
    db: db::DbPool,
    project: i64,
    billing: i64,
    email: i64,
}

fn fixture() -> Fixture {
    let db = db::open_memory().expect("test db");
    let (project, billing, email) = {
        let conn = db.write().unwrap();
        let project = project(&conn, "SHOP");
        let billing = module(&conn, project, "Billing");
        let email = module(&conn, project, "Email");
        (project, billing, email)
    };
    Fixture {
        db,
        project,
        billing,
        email,
    }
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

fn module(conn: &Connection, project_id: i64, name: &str) -> i64 {
    queries::create_module(
        conn,
        &CreateModule {
            project_id,
            name: name.into(),
            description: String::new(),
            status: "active".into(),
            emoji: None,
        },
    )
    .unwrap()
    .id
}

fn issue(conn: &Connection, project_id: i64, title: &str, module_id: Option<i64>) -> Issue {
    queries::create_issue(
        conn,
        &CreateIssue {
            project_id,
            title: title.into(),
            module_id,
            ..Default::default()
        },
    )
    .unwrap()
}

fn step(title: &str, issue_id: Option<i64>, steps: Vec<CreatePlanStep>) -> CreatePlanStep {
    CreatePlanStep {
        title: title.into(),
        description: String::new(),
        issue_id,
        done: false,
        steps,
    }
}

fn plan(conn: &Connection, project_id: i64, title: &str, steps: Vec<CreatePlanStep>) -> Plan {
    queries::plans::create_plan(
        conn,
        &CreatePlan {
            project_id,
            title: title.into(),
            issue_id: None,
            steps,
        },
    )
    .unwrap()
}

fn feature(conn: &Connection, project_id: i64, title: &str, module_id: Option<i64>) -> Feature {
    create_feature(
        conn,
        &CreateFeature {
            project_id,
            title: title.into(),
            emoji: None,
            description: String::new(),
            module_id,
            issue_ids: vec![],
            plan_ids: vec![],
        },
    )
    .unwrap()
}

fn identifiers<T>(items: &[T], f: impl Fn(&T) -> &str) -> Vec<String> {
    items.iter().map(|item| f(item).to_string()).collect()
}

fn set_status(conn: &Connection, issue_id: i64, status: Status) {
    queries::update_issue(
        conn,
        issue_id,
        &UpdateIssue {
            status: Some(status),
            ..Default::default()
        },
    )
    .unwrap();
}

#[test]
fn a_project_without_features_files_and_closes_issues_as_before() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let fix = issue(&conn, f.project, "Fix the spelling of Refund", None);
    set_status(&conn, fix.id, Status::Done);

    let closed = queries::get_issue(&conn, fix.id).unwrap();
    assert_eq!(closed.status, Status::Done);
    assert!(
        list_features(&conn, &ListFeaturesQuery::default())
            .unwrap()
            .is_empty(),
        "nothing may be seeded"
    );
    let rows: i64 = conn
        .query_row(
            "SELECT (SELECT count(*) FROM features) + (SELECT count(*) FROM feature_issues)
                  + (SELECT count(*) FROM feature_plans)",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(rows, 0);
    assert!(
        list_features(
            &conn,
            &ListFeaturesQuery {
                issue_id: Some(fix.id),
                ..Default::default()
            }
        )
        .unwrap()
        .is_empty()
    );
}

/// The proof scenario: one Plan shared by Refunds and Receipts under Billing,
/// only the retry Issue linked to Refunds, then a second Plan and an Email
/// Issue after the first Plan finishes.
#[test]
fn a_feature_keeps_its_plans_and_work_while_a_shared_plan_stays_isolated() {
    let f = fixture();
    let conn = f.db.write().unwrap();

    let refunds = feature(&conn, f.project, "Refunds", Some(f.billing));
    let receipts = feature(&conn, f.project, "Receipts", Some(f.billing));
    assert_eq!(refunds.identifier, "SHOP-FEAT-1");
    assert_eq!(receipts.identifier, "SHOP-FEAT-2");

    let retry = issue(
        &conn,
        f.project,
        "Retrying a refund after a timeout can pay twice",
        Some(f.billing),
    );
    let layout = issue(&conn, f.project, "Receipt layout", Some(f.billing));
    let safe_retries = plan(
        &conn,
        f.project,
        "Make refund retries safe",
        vec![step(
            "Service change",
            None,
            vec![
                step("Reuse the request ID", Some(retry.id), vec![]),
                step("Receipt copy", Some(layout.id), vec![]),
            ],
        )],
    );

    assert!(link_plan(&conn, refunds.id, safe_retries.id).unwrap());
    assert!(link_plan(&conn, receipts.id, safe_retries.id).unwrap());
    assert!(link_issue(&conn, refunds.id, retry.id).unwrap());
    assert!(
        !link_issue(&conn, refunds.id, retry.id).unwrap(),
        "linking twice changes nothing"
    );

    // Finish the Plan: resolving its Issues completes their steps, and
    // checking the parent completes the Plan.
    set_status(&conn, retry.id, Status::Done);
    set_status(&conn, layout.id, Status::Done);
    queries::plans::set_step_done(&conn, safe_retries.steps[0].id, true).unwrap();
    let finished = queries::plans::get_plan(&conn, safe_retries.id).unwrap();
    assert_eq!(finished.status, "done");

    let receipt_email = plan(&conn, f.project, "Refund receipts by email", vec![]);
    let email_issue = issue(&conn, f.project, "Send a refund email", Some(f.email));
    link_plan(&conn, refunds.id, receipt_email.id).unwrap();
    link_issue(&conn, refunds.id, email_issue.id).unwrap();

    let refunds = get_feature(&conn, refunds.id).unwrap();
    assert_eq!(
        identifiers(&refunds.plans, |p| &p.identifier),
        ["SHOP-PLAN-2", "SHOP-PLAN-1"]
    );
    assert_eq!(refunds.plans[1].status, "done");
    assert_eq!(
        identifiers(&refunds.issues, |i| &i.identifier),
        [retry.identifier, email_issue.identifier.clone()]
    );
    assert_eq!((refunds.issue_count, refunds.open_issue_count), (2, 1));
    assert_eq!(refunds.plan_count, 2);
    assert_eq!(refunds.module_name.as_deref(), Some("Billing"));
    let email_link = &refunds.issues[1];
    assert_eq!(email_link.module_id, Some(f.email));
    assert_eq!(email_link.module_name.as_deref(), Some("Email"));
    assert_eq!(
        queries::get_issue(&conn, email_issue.id).unwrap().module_id,
        Some(f.email),
        "linking never moves an issue between modules"
    );

    let receipts = get_feature(&conn, receipts.id).unwrap();
    assert_eq!(
        identifiers(&receipts.plans, |p| &p.identifier),
        ["SHOP-PLAN-1"]
    );
    assert!(
        receipts.issues.is_empty(),
        "a plan link never links its step issues: {:?}",
        receipts.issues
    );
    assert_eq!(receipts.issue_count, 0);

    // Archiving the finished Plan keeps the history.
    queries::plans::update_plan(
        &conn,
        safe_retries.id,
        &UpdatePlan {
            status: Some("archived".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let refunds = get_feature(&conn, refunds.id).unwrap();
    assert_eq!(refunds.plans[1].status, "archived");

    let plan_features = list_features(
        &conn,
        &ListFeaturesQuery {
            plan_id: Some(safe_retries.id),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        identifiers(&plan_features, |f| &f.identifier),
        ["SHOP-FEAT-2", "SHOP-FEAT-1"],
        "both features link the shared plan, listed by title"
    );
    let issue_features = list_features(
        &conn,
        &ListFeaturesQuery {
            issue_id: Some(layout.id),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(
        issue_features.is_empty(),
        "no feature links the layout issue"
    );
}

#[test]
fn links_stay_inside_the_features_project() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let other = project(&conn, "OTH");
    let other_module = module(&conn, other, "Billing");
    let foreign_issue = issue(&conn, other, "Elsewhere", None);
    let foreign_plan = plan(&conn, other, "Elsewhere", vec![]);
    let refunds = feature(&conn, f.project, "Refunds", None);

    for result in [
        link_issue(&conn, refunds.id, foreign_issue.id),
        link_plan(&conn, refunds.id, foreign_plan.id),
    ] {
        let Err(LificError::BadRequest(message)) = result else {
            panic!("expected a 400, got {result:?}");
        };
        // The caller may not be able to read the other project, so the
        // refusal names neither it nor the record's number there.
        assert!(message.contains("another project"), "{message}");
        assert!(!message.contains("OTH"), "{message}");
    }
    let moved = update_feature(
        &conn,
        refunds.id,
        &UpdateFeature {
            module_id: Some(Some(other_module)),
            ..Default::default()
        },
    );
    assert!(matches!(moved, Err(LificError::BadRequest(_))), "{moved:?}");

    let created = create_feature(
        &conn,
        &CreateFeature {
            project_id: f.project,
            title: "Mixed".into(),
            emoji: None,
            description: String::new(),
            module_id: None,
            issue_ids: vec![foreign_issue.id],
            plan_ids: vec![],
        },
    );
    assert!(matches!(created, Err(LificError::BadRequest(_))));
    let count: i64 = conn
        .query_row("SELECT count(*) FROM features", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 1, "a refused create leaves no feature behind");

    let refunds = get_feature(&conn, refunds.id).unwrap();
    assert!(refunds.issues.is_empty() && refunds.plans.is_empty());
    assert_eq!(refunds.module_id, None);
}

#[test]
fn an_issue_moved_to_another_project_leaves_its_features() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let other = project(&conn, "OTH");
    let retry = issue(&conn, f.project, "Retry", None);
    let refunds = feature(&conn, f.project, "Refunds", None);
    link_issue(&conn, refunds.id, retry.id).unwrap();

    let moved = queries::issue_move::move_issue(
        &conn,
        retry.id,
        other,
        &queries::issue_move::MoveIssue::default(),
    )
    .unwrap();

    assert_eq!(moved.dropped_features, ["SHOP-FEAT-1"]);
    let refunds = get_feature(&conn, refunds.id).unwrap();
    assert!(refunds.issues.is_empty());
    assert_eq!(refunds.issue_count, 0);
}

#[test]
fn trashed_issues_hide_and_return_and_purged_ones_unlink() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let retry = issue(&conn, f.project, "Retry", None);
    let refunds = feature(&conn, f.project, "Refunds", None);
    link_issue(&conn, refunds.id, retry.id).unwrap();

    queries::delete_issue(&conn, retry.id).unwrap();
    let hidden = get_feature(&conn, refunds.id).unwrap();
    assert!(hidden.issues.is_empty());
    assert_eq!(hidden.issue_count, 0);
    assert!(matches!(
        link_issue(&conn, refunds.id, retry.id),
        Err(LificError::NotFound(_))
    ));

    queries::restore_issue(&conn, retry.id).unwrap();
    assert_eq!(get_feature(&conn, refunds.id).unwrap().issues.len(), 1);

    conn.execute("DELETE FROM issues WHERE id = ?1", [retry.id])
        .unwrap();
    let links: i64 = conn
        .query_row("SELECT count(*) FROM feature_issues", [], |row| row.get(0))
        .unwrap();
    assert_eq!(links, 0);
}

#[test]
fn deleting_a_plan_or_a_feature_removes_only_the_link() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let retry = issue(&conn, f.project, "Retry", None);
    let first = plan(&conn, f.project, "First", vec![]);
    let second = plan(&conn, f.project, "Second", vec![]);
    let refunds = feature(&conn, f.project, "Refunds", None);
    link_plan(&conn, refunds.id, first.id).unwrap();
    link_plan(&conn, refunds.id, second.id).unwrap();
    link_issue(&conn, refunds.id, retry.id).unwrap();

    queries::plans::delete_plan(&conn, first.id).unwrap();
    let refunds_after = get_feature(&conn, refunds.id).unwrap();
    assert_eq!(
        identifiers(&refunds_after.plans, |p| &p.identifier),
        ["SHOP-PLAN-2"]
    );

    delete_feature(&conn, refunds.id).unwrap();
    assert!(queries::get_issue(&conn, retry.id).is_ok());
    assert!(queries::plans::get_plan(&conn, second.id).is_ok());
    assert!(matches!(
        get_feature(&conn, refunds.id),
        Err(LificError::NotFound(_))
    ));

    // The number is never handed out again.
    let next = feature(&conn, f.project, "Receipts", None);
    assert_eq!(next.identifier, "SHOP-FEAT-2");
    assert_eq!(
        resolve_feature_identifier(&conn, "SHOP-FEAT-2").unwrap(),
        next.id
    );
    assert!(matches!(
        resolve_feature_identifier(&conn, "SHOP-FEAT-1"),
        Err(LificError::NotFound(_))
    ));
    assert!(matches!(
        resolve_feature_identifier(&conn, "SHOP-PLAN-2"),
        Err(LificError::BadRequest(_))
    ));
}

#[test]
fn deleting_the_home_module_leaves_the_feature_without_one() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let refunds = feature(&conn, f.project, "Refunds", Some(f.billing));
    queries::delete_module(&conn, f.billing).unwrap();
    let refunds = get_feature(&conn, refunds.id).unwrap();
    assert_eq!(refunds.module_id, None);
    assert_eq!(refunds.module_name, None);
}

#[test]
fn edits_validate_and_lists_filter() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let refunds = feature(&conn, f.project, "Refunds", Some(f.billing));
    feature(&conn, f.project, "Notifications", Some(f.email));

    for input in [
        UpdateFeature {
            title: Some("   ".into()),
            ..Default::default()
        },
        UpdateFeature {
            status: Some("retired".into()),
            ..Default::default()
        },
    ] {
        assert!(matches!(
            update_feature(&conn, refunds.id, &input),
            Err(LificError::BadRequest(_))
        ));
    }
    let blank = create_feature(
        &conn,
        &CreateFeature {
            project_id: f.project,
            title: "".into(),
            emoji: None,
            description: String::new(),
            module_id: None,
            issue_ids: vec![],
            plan_ids: vec![],
        },
    );
    assert!(matches!(blank, Err(LificError::BadRequest(_))));

    let updated = update_feature(
        &conn,
        refunds.id,
        &UpdateFeature {
            title: Some(" Refunds and returns ".into()),
            emoji: Some(Some("lucide:Wallet".into())),
            description: Some("Customers can return part of a payment.".into()),
            status: Some("archived".into()),
            module_id: Some(None),
        },
    )
    .unwrap();
    assert_eq!(updated.title, "Refunds and returns");
    assert_eq!(updated.emoji.as_deref(), Some("lucide:Wallet"));
    assert_eq!(updated.status, "archived");
    assert_eq!(updated.module_id, None);

    let titles =
        |q: ListFeaturesQuery| identifiers(&list_features(&conn, &q).unwrap(), |f| &f.title);
    assert_eq!(
        titles(ListFeaturesQuery::default()),
        ["Notifications", "Refunds and returns"],
        "archived features list last"
    );
    assert_eq!(
        titles(ListFeaturesQuery {
            module_id: Some(f.email),
            ..Default::default()
        }),
        ["Notifications"]
    );
    assert_eq!(
        titles(ListFeaturesQuery {
            status: Some("archived".into()),
            ..Default::default()
        }),
        ["Refunds and returns"]
    );
    assert!(matches!(
        list_features(
            &conn,
            &ListFeaturesQuery {
                status: Some("gone".into()),
                ..Default::default()
            }
        ),
        Err(LificError::BadRequest(_))
    ));

    let visible = std::collections::HashSet::from([f.project + 100]);
    assert!(
        list_visible_features(&conn, &ListFeaturesQuery::default(), Some(&visible))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn edits_and_links_are_audited_on_the_feature() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let retry = issue(&conn, f.project, "Retry", None);
    let safe = plan(&conn, f.project, "Safe retries", vec![]);
    let refunds = feature(&conn, f.project, "Refunds", None);
    link_issue(&conn, refunds.id, retry.id).unwrap();
    link_plan(&conn, refunds.id, safe.id).unwrap();
    update_feature(
        &conn,
        refunds.id,
        &UpdateFeature {
            module_id: Some(Some(f.billing)),
            emoji: Some(Some("💰".into())),
            ..Default::default()
        },
    )
    .unwrap();
    unlink_issue(&conn, refunds.id, retry.id).unwrap();
    unlink_plan(&conn, refunds.id, safe.id).unwrap();
    assert!(matches!(
        unlink_plan(&conn, refunds.id, safe.id),
        Err(LificError::NotFound(_))
    ));

    let rows = |sql: &str| -> Vec<String> {
        conn.prepare(sql)
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    assert_eq!(
        rows(
            "SELECT entity_label || ' ' || action || ' ' || COALESCE(field, '-') || ' '
                    || COALESCE(old_value, '-') || ' ' || COALESCE(new_value, '-')
             FROM audit_log WHERE entity_type = 'feature' ORDER BY id"
        ),
        [
            "SHOP-FEAT-1 create - - Refunds",
            "SHOP-FEAT-1 attach issue - SHOP-1",
            "SHOP-FEAT-1 attach plan - SHOP-PLAN-1",
            "SHOP-FEAT-1 update emoji - 💰",
            "SHOP-FEAT-1 update module - Billing",
            "SHOP-FEAT-1 detach issue SHOP-1 -",
            "SHOP-FEAT-1 detach plan SHOP-PLAN-1 -",
        ]
    );
    // The issue's own history shows that it joined and left the feature.
    assert_eq!(
        rows(&format!(
            "SELECT action FROM audit_log WHERE entity_type = 'feature' AND issue_id = {}",
            retry.id
        )),
        ["attach", "detach"]
    );

    link_plan(&conn, refunds.id, safe.id).unwrap();
    delete_feature(&conn, refunds.id).unwrap();
    assert_eq!(
        rows(
            "SELECT action FROM audit_log WHERE entity_type = 'feature' AND id > (
                 SELECT max(id) FROM audit_log WHERE action = 'attach')"
        ),
        ["delete"],
        "deleting a feature records the delete, not a detach per link"
    );

    let feed = queries::activity::list_activity_for(
        &conn,
        queries::activity::ActivityScope::Feature(refunds.id),
        &queries::activity::ActivityAccess {
            readable: None,
            members_of: None,
        },
        queries::activity::ActivityStart::Newest,
        None,
        None,
    )
    .unwrap();
    assert_eq!(feed.items.len(), 9);
    assert!(feed.items.iter().all(|a| a.entity_type == "feature"));
}
