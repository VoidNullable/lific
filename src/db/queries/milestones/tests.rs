use super::*;
use crate::db::{self, queries};

struct Fixture {
    db: db::DbPool,
    project: i64,
}

fn fixture() -> Fixture {
    let db = db::open_memory().expect("test db");
    let project = {
        let conn = db.write().unwrap();
        project(&conn, "SHOP")
    };
    Fixture { db, project }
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

fn issue(conn: &Connection, project_id: i64, title: &str) -> Issue {
    queries::create_issue(
        conn,
        &CreateIssue {
            project_id,
            title: title.into(),
            ..Default::default()
        },
    )
    .unwrap()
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

fn milestone(conn: &Connection, project_id: i64, title: &str, issue_ids: Vec<i64>) -> Milestone {
    create_milestone(
        conn,
        &CreateMilestone {
            project_id,
            title: title.into(),
            goal: String::new(),
            start_date: None,
            target_date: None,
            issue_ids,
            plan_ids: vec![],
            feature_ids: vec![],
            checks: vec![],
        },
    )
    .unwrap()
}

fn scope(m: &Milestone) -> Vec<&str> {
    m.issues.iter().map(|i| i.identifier.as_str()).collect()
}

fn baseline_rows(conn: &Connection, milestone_id: i64) -> Vec<String> {
    conn.prepare(
        "SELECT issue_id || ' ' || identifier || ' ' || title || ' ' || status
         FROM milestone_baseline WHERE milestone_id = ?1 ORDER BY issue_id",
    )
    .unwrap()
    .query_map([milestone_id], |row| row.get(0))
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

/// The LIF-507 proof, on ordinary Issues and no Features.
#[test]
fn a_pilot_of_ordinary_issues_keeps_its_starting_scope() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let retry = issue(&conn, f.project, "Retry pays twice");
    let ledger = issue(&conn, f.project, "Ledger check");
    let receipt = issue(&conn, f.project, "Receipt copy");
    let pilot = milestone(
        &conn,
        f.project,
        "Refunds pilot",
        vec![retry.id, ledger.id, receipt.id],
    );
    assert_eq!(pilot.identifier, "SHOP-MS-1");
    assert_eq!(pilot.status, "planned");

    // Work starts before activation: no baseline yet.
    set_status(&conn, retry.id, Status::Active);
    let before = get_milestone(&conn, pilot.id).unwrap();
    assert_eq!(before.figures.baseline, None);
    assert_eq!(before.figures.scope, 3);
    assert_eq!(before.figures.added, 0);
    assert!(before.activated_at.is_none());
    assert!(before.issues.iter().all(|i| !i.in_baseline));
    assert!(before.removed.is_empty());
    assert!(baseline_rows(&conn, pilot.id).is_empty());

    activate(&conn, pilot.id, None).unwrap();
    let started = baseline_rows(&conn, pilot.id);
    assert_eq!(started.len(), 3);
    let active = get_milestone(&conn, pilot.id).unwrap();
    assert_eq!(active.status, "active");
    assert!(active.activated_at.is_some());
    assert_eq!(active.figures.baseline, Some(3));
    let retry_item = &active.issues[0];
    assert_eq!(retry_item.baseline_status.as_deref(), Some("active"));

    // Add one Issue, finish another and then remove it.
    let store = issue(&conn, f.project, "Pilot store list");
    assert!(add_issue(&conn, pilot.id, store.id).unwrap());
    set_status(&conn, receipt.id, Status::Done);
    remove_issue(&conn, pilot.id, receipt.id).unwrap();

    let changed = get_milestone(&conn, pilot.id).unwrap();
    assert_eq!(scope(&changed), ["SHOP-1", "SHOP-2", "SHOP-4"]);
    assert_eq!(
        changed.figures,
        MilestoneFigures {
            baseline: Some(3),
            scope: 3,
            added: 1,
            removed: 1,
            delivered: 0,
            baseline_delivered: 0,
            cancelled: 0,
            open: 3,
            blocked: 0,
        },
        "removed work is not delivered, even when done"
    );
    assert_eq!(changed.removed.len(), 1);
    assert_eq!(changed.removed[0].identifier, "SHOP-3");
    assert_eq!(changed.removed[0].status.as_deref(), Some("done"));
    assert!(!changed.issues[2].in_baseline);

    // A shared Plan reaches the retry Issue a second time: still one item.
    let shared = plan(
        &conn,
        f.project,
        "Safe retries",
        vec![
            step("Reuse the ID", Some(retry.id), vec![]),
            step("Explore providers", None, vec![]),
        ],
    );
    assert!(add_plan(&conn, pilot.id, shared.id, None).unwrap());
    let linked = get_milestone(&conn, pilot.id).unwrap();
    assert_eq!(linked.figures.scope, 3);
    assert_eq!(linked.issues[0].sources.len(), 2);
    assert_eq!(linked.plans[0].chosen_count, 1);

    // An exploratory step added to the Plan stays out of the commitment, and
    // repeating the link does not take it in.
    let explore = issue(&conn, f.project, "Try a second provider");
    queries::plans::add_step(&conn, shared.id, None, "Spike", "", Some(explore.id)).unwrap();
    assert!(!add_plan(&conn, pilot.id, shared.id, None).unwrap());
    let after = get_milestone(&conn, pilot.id).unwrap();
    assert_eq!(after.figures.scope, 3);
    assert!(!scope(&after).contains(&"SHOP-5"));
    assert_eq!(baseline_rows(&conn, pilot.id), started);
}

#[test]
fn activation_happens_once_and_nothing_replaces_the_baseline() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let a = issue(&conn, f.project, "A");
    let b = issue(&conn, f.project, "B");
    let pilot = milestone(&conn, f.project, "Pilot", vec![a.id]);
    activate(&conn, pilot.id, None).unwrap();
    let first = get_milestone(&conn, pilot.id).unwrap();
    let rows = baseline_rows(&conn, pilot.id);

    add_issue(&conn, pilot.id, b.id).unwrap();
    let retry = activate(&conn, pilot.id, None);
    assert!(
        matches!(retry, Err(LificError::Conflict(ref m)) if m.contains("baseline taken")),
        "{retry:?}"
    );

    for sql in [
        "INSERT INTO milestone_baseline (milestone_id, issue_id, identifier, title, status)
         VALUES (?1, 999, 'SHOP-9', 'x', 'todo')",
        "UPDATE milestone_baseline SET status = 'done' WHERE milestone_id = ?1",
        "DELETE FROM milestone_baseline WHERE milestone_id = ?1",
        "UPDATE milestones SET activated_at = datetime('now', '+1 day') WHERE id = ?1",
        "UPDATE milestones SET activated_at = NULL, status = 'planned' WHERE id = ?1",
        "UPDATE milestones SET status = 'planned' WHERE id = ?1",
    ] {
        assert!(
            conn.execute(sql, [pilot.id]).is_err(),
            "the schema should refuse: {sql}"
        );
    }
    assert_eq!(baseline_rows(&conn, pilot.id), rows);
    let again = get_milestone(&conn, pilot.id).unwrap();
    assert_eq!(again.activated_at, first.activated_at);
    assert_eq!(again.figures.baseline, Some(1));
    assert_eq!(again.figures.added, 1);
}

#[test]
fn completion_is_explicit_and_preserves_the_final_figures() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let a = issue(&conn, f.project, "A");
    let b = issue(&conn, f.project, "B");
    let pilot = milestone(&conn, f.project, "Pilot", vec![a.id, b.id]);
    assert!(matches!(
        complete(&conn, pilot.id, None),
        Err(LificError::Conflict(_))
    ));
    activate(&conn, pilot.id, None).unwrap();

    set_status(&conn, a.id, Status::Done);
    set_status(&conn, b.id, Status::Done);
    let finished_work = get_milestone(&conn, pilot.id).unwrap();
    assert_eq!(
        finished_work.status, "active",
        "closing every issue is not delivery"
    );
    assert_eq!(finished_work.figures.delivered, 2);
    assert!(!finished_work.figures_final);

    complete(&conn, pilot.id, None).unwrap();
    let done = get_milestone(&conn, pilot.id).unwrap();
    assert_eq!(done.status, "completed");
    assert!(done.closed_at.is_some());
    assert!(done.figures_final);
    let preserved = done.figures;
    assert_eq!(preserved.delivered, 2);
    assert_eq!(preserved.baseline_delivered, 2);

    // Reopening work afterwards leaves the preserved figures alone.
    set_status(&conn, a.id, Status::Todo);
    let later = get_milestone(&conn, pilot.id).unwrap();
    assert_eq!(later.figures, preserved);

    let c = issue(&conn, f.project, "C");
    for result in [
        add_issue(&conn, pilot.id, c.id).map(|_| ()),
        remove_issue(&conn, pilot.id, a.id),
        complete(&conn, pilot.id, None),
        cancel(&conn, pilot.id, None),
        activate(&conn, pilot.id, None),
    ] {
        assert!(matches!(result, Err(LificError::Conflict(_))), "{result:?}");
    }
    for sql in [
        "UPDATE milestones SET final_figures = '{}' WHERE id = ?1",
        "UPDATE milestones SET closed_at = datetime('now', '+1 day') WHERE id = ?1",
        "UPDATE milestones SET status = 'active' WHERE id = ?1",
    ] {
        assert!(conn.execute(sql, [pilot.id]).is_err(), "{sql}");
    }

    // Titles and dates can still be corrected.
    let renamed = update_milestone(
        &conn,
        pilot.id,
        &UpdateMilestone {
            title: Some("Refunds pilot".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(renamed.title, "Refunds pilot");
    assert_eq!(renamed.figures, preserved);
}

#[test]
fn a_planned_milestone_can_be_cancelled_without_a_baseline() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let a = issue(&conn, f.project, "A");
    let pilot = milestone(&conn, f.project, "Pilot", vec![a.id]);
    cancel(&conn, pilot.id, None).unwrap();
    let cancelled = get_milestone(&conn, pilot.id).unwrap();
    assert_eq!(cancelled.status, "cancelled");
    assert!(cancelled.figures_final);
    assert_eq!(cancelled.figures.baseline, None);
    assert_eq!(cancelled.figures.scope, 1);
    assert!(baseline_rows(&conn, pilot.id).is_empty());
    assert!(activate(&conn, pilot.id, None).is_err());
}

#[test]
fn plan_work_is_previewed_and_chosen_explicitly() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let other = project(&conn, "OTH");
    let service = issue(&conn, f.project, "Service change");
    let client = issue(&conn, f.project, "Client change");
    let trashed = issue(&conn, f.project, "Old idea");
    let foreign = issue(&conn, other, "Partner change");
    let shared = plan(
        &conn,
        f.project,
        "Safe retries",
        vec![
            step(
                "Service",
                None,
                vec![
                    step("Save request ID", Some(service.id), vec![]),
                    step("Reuse it", Some(service.id), vec![]),
                ],
            ),
            step("Client", Some(client.id), vec![]),
            step("Partner", Some(foreign.id), vec![]),
            step("Idea", Some(trashed.id), vec![]),
        ],
    );
    queries::delete_issue(&conn, trashed.id).unwrap();
    let pilot = milestone(&conn, f.project, "Pilot", vec![client.id]);

    let preview = plan_preview(&conn, pilot.id, shared.id).unwrap();
    assert!(!preview.linked);
    let offered: Vec<(&str, bool, bool)> = preview
        .issues
        .iter()
        .map(|c| (c.identifier.as_str(), c.eligible, c.in_scope))
        .collect();
    assert_eq!(
        offered,
        [
            ("SHOP-1", true, false),
            ("SHOP-2", true, true),
            ("SHOP-3", false, false),
        ]
    );
    assert_eq!(preview.issues[0].step_title, "Save request ID");
    assert_eq!(preview.issues[2].reason.as_deref(), Some("in the trash"));

    let unrelated = issue(&conn, f.project, "Unrelated");
    for id in [unrelated.id, foreign.id] {
        let refused = add_plan(&conn, pilot.id, shared.id, Some(&[id]));
        assert!(
            matches!(refused, Err(LificError::BadRequest(ref m)) if m.contains("not in a step") && !m.contains("OTH-1")),
            "{refused:?}"
        );
    }
    assert_eq!(get_milestone(&conn, pilot.id).unwrap().plan_count, 0);

    assert!(add_plan(&conn, pilot.id, shared.id, Some(&[client.id])).unwrap());
    let linked = get_milestone(&conn, pilot.id).unwrap();
    assert_eq!(scope(&linked), ["SHOP-2"]);
    assert_eq!(linked.plans[0].chosen_count, 1);
    // Expanding a linked Plan needs the Issues named.
    assert!(!add_plan(&conn, pilot.id, shared.id, None).unwrap());
    assert!(add_plan(&conn, pilot.id, shared.id, Some(&[service.id])).unwrap());
    assert_eq!(get_milestone(&conn, pilot.id).unwrap().figures.scope, 2);

    // Unlinking the Plan keeps the Issue that is also picked directly.
    remove_plan(&conn, pilot.id, shared.id).unwrap();
    let unlinked = get_milestone(&conn, pilot.id).unwrap();
    assert_eq!(scope(&unlinked), ["SHOP-2"]);
    assert_eq!(unlinked.issues[0].sources.len(), 1);
    assert!(matches!(
        remove_plan(&conn, pilot.id, shared.id),
        Err(LificError::NotFound(_))
    ));

    // Deleting a Plan never shrinks the commitment.
    add_plan(&conn, pilot.id, shared.id, Some(&[service.id])).unwrap();
    queries::plans::delete_plan(&conn, shared.id).unwrap();
    let kept = get_milestone(&conn, pilot.id).unwrap();
    assert_eq!(scope(&kept), ["SHOP-1", "SHOP-2"]);
    assert_eq!(kept.plan_count, 0);
    let source = &kept.issues[0].sources[0];
    assert_eq!(
        (source.kind.as_str(), source.identifier.as_str()),
        ("plan", "SHOP-PLAN-1")
    );

    let other_plan = plan(&conn, other, "Partner plan", vec![]);
    assert!(matches!(
        add_plan(&conn, pilot.id, other_plan.id, None),
        Err(LificError::BadRequest(_))
    ));
}

#[test]
fn a_feature_link_adds_only_the_issues_chosen_from_it() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let retry = issue(&conn, f.project, "Retry");
    let receipts = issue(&conn, f.project, "Receipt redesign");
    let loose = issue(&conn, f.project, "Loose");
    let refunds = queries::features::create_feature(
        &conn,
        &CreateFeature {
            project_id: f.project,
            title: "Refunds".into(),
            emoji: None,
            description: String::new(),
            module_id: None,
            issue_ids: vec![retry.id, receipts.id],
            plan_ids: vec![],
        },
    )
    .unwrap();
    let pilot = milestone(&conn, f.project, "Pilot", vec![]);

    assert!(add_feature(&conn, pilot.id, refunds.id, &[]).unwrap());
    let linked = get_milestone(&conn, pilot.id).unwrap();
    assert_eq!(linked.feature_count, 1);
    assert_eq!(linked.figures.scope, 0, "the feature's backlog stays out");

    assert!(add_feature(&conn, pilot.id, refunds.id, &[retry.id]).unwrap());
    assert!(!add_feature(&conn, pilot.id, refunds.id, &[]).unwrap());
    let chosen = get_milestone(&conn, pilot.id).unwrap();
    assert_eq!(scope(&chosen), ["SHOP-1"]);
    assert_eq!(chosen.features[0].chosen_count, 1);
    assert!(matches!(
        add_feature(&conn, pilot.id, refunds.id, &[loose.id]),
        Err(LificError::BadRequest(_))
    ));

    remove_feature(&conn, pilot.id, refunds.id).unwrap();
    let removed = get_milestone(&conn, pilot.id).unwrap();
    assert_eq!(removed.figures.scope, 0);
    assert_eq!(removed.feature_count, 0);
}

#[test]
fn existing_blockers_are_listed_and_counted() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let blocker = issue(&conn, f.project, "Provider sandbox");
    let retry = issue(&conn, f.project, "Retry");
    queries::link_issues(&conn, blocker.id, retry.id, "blocks").unwrap();
    let pilot = milestone(&conn, f.project, "Pilot", vec![retry.id]);

    let blocked = get_milestone(&conn, pilot.id).unwrap();
    assert_eq!(blocked.figures.blocked, 1);
    assert_eq!(blocked.issues[0].blocked_by[0].identifier, "SHOP-1");
    assert_eq!(
        queries::get_issue(&conn, retry.id).unwrap().blocked_by,
        ["SHOP-1"]
    );

    set_status(&conn, blocker.id, Status::Cancelled);
    let cancelled = get_milestone(&conn, pilot.id).unwrap();
    assert_eq!(cancelled.figures.blocked, 1);
    assert_eq!(cancelled.issues[0].blocked_by[0].status, "cancelled");

    set_status(&conn, blocker.id, Status::Done);
    let clear = get_milestone(&conn, pilot.id).unwrap();
    assert_eq!(clear.figures.blocked, 0);
    assert!(clear.issues[0].blocked_by.is_empty());
}

#[test]
fn moved_trashed_and_purged_issues_leave_scope_but_not_the_baseline() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let other = project(&conn, "OTH");
    let moved = issue(&conn, f.project, "Moved");
    let trashed = issue(&conn, f.project, "Trashed");
    let purged = issue(&conn, f.project, "Purged");
    let linked_plan = plan(
        &conn,
        f.project,
        "Pilot plan",
        vec![
            step("First", Some(moved.id), vec![]),
            step("Second", Some(trashed.id), vec![]),
        ],
    );
    let pilot = milestone(
        &conn,
        f.project,
        "Pilot",
        vec![moved.id, trashed.id, purged.id],
    );
    activate(&conn, pilot.id, None).unwrap();

    let result = queries::issue_move::move_issue(
        &conn,
        moved.id,
        other,
        &queries::issue_move::MoveIssue::default(),
    )
    .unwrap();
    assert_eq!(result.dropped_milestones, ["SHOP-MS-1"]);
    set_status(&conn, moved.id, Status::Active);
    let preview = plan_preview(&conn, pilot.id, linked_plan.id).unwrap();
    assert_eq!(preview.issues.len(), 1);
    assert_eq!(preview.issues[0].id, trashed.id);

    queries::delete_issue(&conn, trashed.id).unwrap();
    let hidden = get_milestone(&conn, pilot.id).unwrap();
    assert_eq!(scope(&hidden), ["SHOP-3"]);
    assert_eq!(hidden.figures.removed, 2);

    queries::restore_issue(&conn, trashed.id).unwrap();
    assert_eq!(get_milestone(&conn, pilot.id).unwrap().figures.scope, 2);

    conn.execute("DELETE FROM issues WHERE id = ?1", [purged.id])
        .unwrap();
    let after = get_milestone(&conn, pilot.id).unwrap();
    assert_eq!(scope(&after), ["SHOP-2"]);
    assert_eq!(after.figures.baseline, Some(3));
    let removed: Vec<(&str, Option<&str>)> = after
        .removed
        .iter()
        .map(|r| (r.identifier.as_str(), r.status.as_deref()))
        .collect();
    assert_eq!(removed, [("SHOP-1", None), ("SHOP-3", None)]);
    assert_eq!(after.removed[0].baseline_status, "backlog");
}

#[test]
fn scope_changes_are_audited_once_per_issue() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let retry = issue(&conn, f.project, "Retry");
    let shared = plan(
        &conn,
        f.project,
        "Safe retries",
        vec![step("Reuse", Some(retry.id), vec![])],
    );
    let pilot = milestone(&conn, f.project, "Pilot", vec![retry.id]);
    add_plan(&conn, pilot.id, shared.id, None).unwrap();
    update_milestone(
        &conn,
        pilot.id,
        &UpdateMilestone {
            goal: Some("Ten stores".into()),
            target_date: Some(Some("2027-03-31".into())),
            ..Default::default()
        },
    )
    .unwrap();
    activate(&conn, pilot.id, None).unwrap();
    remove_plan(&conn, pilot.id, shared.id).unwrap();
    remove_issue(&conn, pilot.id, retry.id).unwrap();
    cancel(&conn, pilot.id, None).unwrap();
    delete_milestone(&conn, pilot.id).unwrap();

    let rows: Vec<String> = conn
        .prepare(
            "SELECT action || ' ' || COALESCE(field, '-') || ' ' || COALESCE(old_value, '-')
                    || ' ' || COALESCE(new_value, '-') || ' ' || COALESCE(issue_id, '-')
             FROM audit_log WHERE entity_type = 'milestone' ORDER BY id",
        )
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let issue_id = retry.id;
    assert_eq!(
        rows,
        [
            "create - - Pilot -".to_string(),
            format!("attach issue - SHOP-1 {issue_id}"),
            "attach plan - SHOP-PLAN-1 -".to_string(),
            "update goal  Ten stores -".to_string(),
            "update target_date - 2027-03-31 -".to_string(),
            "update status planned active -".to_string(),
            "detach plan SHOP-PLAN-1 - -".to_string(),
            format!("detach issue SHOP-1 - {issue_id}"),
            "update status active cancelled -".to_string(),
            "delete - Pilot - -".to_string(),
        ]
    );
}

#[test]
fn numbers_dates_lists_and_validation() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let first = milestone(&conn, f.project, "First", vec![]);
    delete_milestone(&conn, first.id).unwrap();
    let second = create_milestone(
        &conn,
        &CreateMilestone {
            project_id: f.project,
            title: "  Second  ".into(),
            goal: "Ship it".into(),
            start_date: Some("2027-01-04".into()),
            target_date: Some("2027-02-01".into()),
            issue_ids: vec![],
            plan_ids: vec![],
            feature_ids: vec![],
            checks: vec![],
        },
    )
    .unwrap();
    assert_eq!(second.identifier, "SHOP-MS-2", "numbers are never reused");
    assert_eq!(second.title, "Second");
    assert_eq!(
        resolve_milestone_identifier(&conn, "SHOP-MS-2").unwrap(),
        second.id
    );
    assert!(matches!(
        resolve_milestone_identifier(&conn, "SHOP-MS-1"),
        Err(LificError::NotFound(_))
    ));
    assert!(matches!(
        resolve_milestone_identifier(&conn, "SHOP-PLAN-1"),
        Err(LificError::BadRequest(_))
    ));

    for (start, target) in [
        (Some("2027-02-30"), None),
        (None, Some("next week")),
        (Some("2027-03-01"), Some("2027-02-01")),
    ] {
        let refused = create_milestone(
            &conn,
            &CreateMilestone {
                project_id: f.project,
                title: "Bad".into(),
                goal: String::new(),
                start_date: start.map(Into::into),
                target_date: target.map(Into::into),
                issue_ids: vec![],
                plan_ids: vec![],
                feature_ids: vec![],
                checks: vec![],
            },
        );
        assert!(
            matches!(refused, Err(LificError::BadRequest(_))),
            "{refused:?}"
        );
    }
    assert!(matches!(
        update_milestone(
            &conn,
            second.id,
            &UpdateMilestone {
                start_date: Some(Some("2027-03-01".into())),
                ..Default::default()
            },
        ),
        Err(LificError::BadRequest(_))
    ));
    let cleared = update_milestone(
        &conn,
        second.id,
        &UpdateMilestone {
            target_date: Some(None),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(cleared.target_date, None);
    assert!(matches!(
        update_milestone(
            &conn,
            second.id,
            &UpdateMilestone {
                title: Some("   ".into()),
                ..Default::default()
            },
        ),
        Err(LificError::BadRequest(_))
    ));

    let a = issue(&conn, f.project, "A");
    let active = milestone(&conn, f.project, "Active", vec![a.id]);
    activate(&conn, active.id, None).unwrap();
    let listed = list_milestones(
        &conn,
        &ListMilestonesQuery {
            project_id: Some(f.project),
            ..Default::default()
        },
    )
    .unwrap();
    let titles: Vec<&str> = listed.iter().map(|m| m.title.as_str()).collect();
    assert_eq!(titles, ["Active", "Second"]);
    assert_eq!(listed[0].figures.baseline, Some(1));
    assert!(listed[0].issues.is_empty());
    let by_issue = list_milestones(
        &conn,
        &ListMilestonesQuery {
            issue_id: Some(a.id),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(by_issue.len(), 1);
    assert!(matches!(
        list_milestones(
            &conn,
            &ListMilestonesQuery {
                status: Some("done".into()),
                ..Default::default()
            },
        ),
        Err(LificError::BadRequest(_))
    ));

    let other = project(&conn, "OTH");
    let foreign = issue(&conn, other, "Foreign");
    let refused = create_milestone(
        &conn,
        &CreateMilestone {
            project_id: f.project,
            title: "Mixed".into(),
            goal: String::new(),
            start_date: None,
            target_date: None,
            issue_ids: vec![foreign.id],
            plan_ids: vec![],
            feature_ids: vec![],
            checks: vec![],
        },
    );
    assert!(matches!(refused, Err(LificError::BadRequest(_))));
    let count: i64 = conn
        .query_row(
            "SELECT count(*) FROM milestones WHERE title = 'Mixed'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 0, "a refused create leaves nothing behind");
}
