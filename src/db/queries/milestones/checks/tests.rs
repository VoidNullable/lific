use super::super::*;
use super::*;
use crate::db::{self, queries};

struct Fixture {
    db: db::DbPool,
    project: i64,
    verifier: i64,
    someone: i64,
}

fn fixture() -> Fixture {
    let db = db::open_memory().expect("test db");
    let (project, verifier, someone) = {
        let conn = db.write().unwrap();
        let user = |name: &str| -> i64 {
            conn.execute(
                "INSERT INTO users (username, email, password_hash, display_name)
                 VALUES (?1, ?1 || '@test.local', 'x', ?1)",
                [name],
            )
            .unwrap();
            conn.last_insert_rowid()
        };
        let verifier = user("qa-agent");
        let someone = user("someone");
        (project(&conn, "SHOP"), verifier, someone)
    };
    Fixture {
        db,
        project,
        verifier,
        someone,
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

fn check(title: &str, required: bool) -> CreateMilestoneCheck {
    CreateMilestoneCheck {
        title: title.into(),
        description: String::new(),
        required,
    }
}

fn pilot(conn: &Connection, project_id: i64, issue_ids: Vec<i64>) -> Milestone {
    create_milestone(
        conn,
        &CreateMilestone {
            project_id,
            title: "Refunds pilot".into(),
            goal: String::new(),
            start_date: None,
            target_date: None,
            issue_ids,
            plan_ids: vec![],
            feature_ids: vec![],
            checks: vec![
                check("Replay 100 retries per store", true),
                check("Retain the test report", false),
            ],
        },
    )
    .unwrap()
}

fn outcome(result: &str, note: &str) -> RecordMilestoneCheckResult {
    RecordMilestoneCheckResult {
        result: result.into(),
        note: note.into(),
        url: None,
        attachment_id: None,
    }
}

fn attachment(conn: &Connection, uploader: Option<i64>) -> i64 {
    queries::attachments::create_attachment(
        conn,
        &"ab".repeat(32),
        "report.pdf",
        "application/pdf",
        10,
        uploader,
    )
    .unwrap()
    .id
}

/// The LIF-527 proof: every Issue done, the retry check failing.
#[test]
fn a_failed_check_keeps_the_milestone_open_until_it_passes_and_is_completed() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let retry = issue(&conn, f.project, "Retry pays twice");
    let pilot = pilot(&conn, f.project, vec![retry.id]);
    assert_eq!(pilot.checks[0].identifier, "SHOP-MS-1-C1");
    assert_eq!(pilot.checks[0].result, "pending");
    activate(&conn, pilot.id, None).unwrap();
    queries::update_issue(
        &conn,
        retry.id,
        &UpdateIssue {
            status: Some(Status::Done),
            ..Default::default()
        },
    )
    .unwrap();

    let retry_check = pilot.checks[0].id;
    record_result(
        &conn,
        pilot.id,
        retry_check,
        &RecordMilestoneCheckResult {
            result: "failed".into(),
            note: "Store 7 got two credits for one refund.".into(),
            url: Some("https://ci.example.test/runs/42".into()),
            attachment_id: None,
        },
        Some(f.verifier),
    )
    .unwrap();

    let failing = get_milestone(&conn, pilot.id).unwrap();
    assert_eq!(failing.figures.delivered, 1);
    assert_eq!(failing.figures.open, 0);
    assert_eq!(
        failing.check_summary,
        MilestoneCheckSummary {
            total: 2,
            required: 1,
            passed: 0,
            failed: 1,
            pending: 1,
            blocking: 1,
        }
    );
    assert!(!failing.can_complete);
    let refused = complete(&conn, pilot.id, None);
    assert!(
        matches!(refused, Err(LificError::Conflict(ref m)) if m.contains("SHOP-MS-1-C1 (failed)")),
        "{refused:?}"
    );
    assert!(
        conn.execute(
            "UPDATE milestones SET status = 'completed', closed_at = datetime('now'),
                    final_figures = '{}' WHERE id = ?1",
            [pilot.id],
        )
        .is_err(),
        "the schema refuses completion past a failed required check"
    );

    // A fresh read shows the failure and its evidence.
    let read = get_check(&conn, pilot.id, retry_check).unwrap();
    assert_eq!(read.result, "failed");
    let failure = &read.history[0];
    assert_eq!(failure.note, "Store 7 got two credits for one refund.");
    assert_eq!(
        failure.url.as_deref(),
        Some("https://ci.example.test/runs/42")
    );
    assert_eq!(failure.verified_by.as_deref(), Some("qa-agent"));
    assert!(!failure.recorded_at.is_empty());

    // Passing the last required check does not complete it either.
    record_result(
        &conn,
        pilot.id,
        retry_check,
        &outcome("passed", "One credit per request at all ten stores."),
        Some(f.verifier),
    )
    .unwrap();
    let ready = get_milestone(&conn, pilot.id).unwrap();
    assert_eq!(ready.status, "active");
    assert!(ready.can_complete);
    assert_eq!(ready.checks[0].history.len(), 2);
    assert_eq!(
        ready.checks[0].history[1].result, "failed",
        "history keeps the failure"
    );

    complete(&conn, pilot.id, None).unwrap();
    let done = get_milestone(&conn, pilot.id).unwrap();
    assert_eq!(done.status, "completed");
    assert!(done.closed_at.is_some());
    assert!(!done.can_complete);
}

#[test]
fn results_are_permanent_and_checks_cannot_be_edited_out_of_the_way() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let pilot = pilot(&conn, f.project, vec![]);
    activate(&conn, pilot.id, None).unwrap();
    let required = pilot.checks[0].id;
    let optional = pilot.checks[1].id;
    record_result(
        &conn,
        pilot.id,
        required,
        &outcome("failed", "two credits"),
        Some(f.verifier),
    )
    .unwrap();

    for sql in [
        "UPDATE milestone_check_results SET result = 'passed'",
        "UPDATE milestone_check_results SET note = 'fine'",
        "DELETE FROM milestone_check_results",
        "UPDATE milestone_checks SET required = 0 WHERE id = ?1",
        "DELETE FROM milestone_checks WHERE id = ?1",
    ] {
        let refused = if sql.contains("?1") {
            conn.execute(sql, [required])
        } else {
            conn.execute(sql, [])
        };
        assert!(refused.is_err(), "the schema should refuse: {sql}");
    }
    let lower = update_check(
        &conn,
        pilot.id,
        required,
        &UpdateMilestoneCheck {
            required: Some(false),
            ..Default::default()
        },
    );
    assert!(matches!(lower, Err(LificError::Conflict(_))), "{lower:?}");
    let remove = delete_check(&conn, pilot.id, required);
    assert!(matches!(remove, Err(LificError::Conflict(_))), "{remove:?}");
    assert_eq!(
        get_check(&conn, pilot.id, required).unwrap().result,
        "failed"
    );

    // An optional check never blocks, a resolved required one does not
    // either, and a reset to pending blocks again.
    record_result(
        &conn,
        pilot.id,
        optional,
        &outcome("failed", ""),
        Some(f.verifier),
    )
    .unwrap();
    record_result(
        &conn,
        pilot.id,
        required,
        &outcome("passed", ""),
        Some(f.verifier),
    )
    .unwrap();
    assert!(get_milestone(&conn, pilot.id).unwrap().can_complete);
    record_result(
        &conn,
        pilot.id,
        required,
        &outcome("pending", "re-running after the provider fix"),
        Some(f.verifier),
    )
    .unwrap();
    assert!(matches!(
        complete(&conn, pilot.id, None),
        Err(LificError::Conflict(ref m)) if m.contains("(pending)")
    ));

    // A new required check added late blocks until it passes; an unused
    // check can be removed and its number is not handed out again.
    let extra = create_check(&conn, pilot.id, &check("Support sign-off", true)).unwrap();
    delete_check(&conn, pilot.id, extra).unwrap();
    let next = create_check(&conn, pilot.id, &check("Finance sign-off", true)).unwrap();
    assert_eq!(get_check(&conn, pilot.id, next).unwrap().number, 4);
    update_check(
        &conn,
        pilot.id,
        next,
        &UpdateMilestoneCheck {
            title: Some("Finance sign-off on ledger".into()),
            required: Some(false),
            ..Default::default()
        },
    )
    .unwrap();
    let edited = get_check(&conn, pilot.id, next).unwrap();
    assert!(!edited.required);
    assert_eq!(edited.identifier, "SHOP-MS-1-C4");
    assert!(matches!(
        get_check(&conn, pilot.id, 999),
        Err(LificError::NotFound(_))
    ));
}

/// Astra's finding on LIF-527: a pass recorded against "one retry" must not
/// carry over to "100 retries". The recorded wording is fixed, the pass and
/// its evidence stay with it, and the stricter bar is a new check that has
/// to pass on its own before the milestone can be completed.
#[test]
fn a_passed_check_cannot_be_reworded_into_a_stricter_one() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let pilot = create_milestone(
        &conn,
        &CreateMilestone {
            project_id: f.project,
            title: "Refunds pilot".into(),
            goal: String::new(),
            start_date: None,
            target_date: None,
            issue_ids: vec![],
            plan_ids: vec![],
            feature_ids: vec![],
            checks: vec![CreateMilestoneCheck {
                title: "Replay one retry per store".into(),
                description: "Replay the accepted refund once after losing its reply.".into(),
                required: true,
            }],
        },
    )
    .unwrap();
    activate(&conn, pilot.id, None).unwrap();
    let one = pilot.checks[0].id;
    record_result(
        &conn,
        pilot.id,
        one,
        &RecordMilestoneCheckResult {
            url: Some("https://ci.example.test/runs/41".into()),
            ..outcome("passed", "One credit after one replay at every store.")
        },
        Some(f.verifier),
    )
    .unwrap();
    assert!(get_milestone(&conn, pilot.id).unwrap().can_complete);

    for reword in [
        UpdateMilestoneCheck {
            title: Some("Replay 100 retries per store".into()),
            ..Default::default()
        },
        UpdateMilestoneCheck {
            description: Some("Replay the accepted refund 100 times.".into()),
            ..Default::default()
        },
        UpdateMilestoneCheck {
            title: Some("Replay one retry per store".into()),
            description: Some("Replay the accepted refund 100 times.".into()),
            required: Some(true),
        },
    ] {
        let refused = update_check(&conn, pilot.id, one, &reword);
        assert!(
            matches!(refused, Err(LificError::Conflict(ref m))
                if m.contains("SHOP-MS-1-C1") && m.contains("add a new check")),
            "{refused:?}"
        );
    }

    // Resending the recorded wording, as a form does, changes nothing.
    update_check(
        &conn,
        pilot.id,
        one,
        &UpdateMilestoneCheck {
            title: Some("  Replay one retry per store ".into()),
            description: Some("Replay the accepted refund once after losing its reply.\n".into()),
            required: Some(true),
        },
    )
    .unwrap();
    let kept = get_check(&conn, pilot.id, one).unwrap();
    assert_eq!(kept.title, "Replay one retry per store");
    assert_eq!(
        kept.description,
        "Replay the accepted refund once after losing its reply."
    );
    assert_eq!(kept.result, "passed");
    assert_eq!(kept.history.len(), 1);
    assert_eq!(
        kept.history[0].note,
        "One credit after one replay at every store."
    );
    assert_eq!(
        kept.history[0].url.as_deref(),
        Some("https://ci.example.test/runs/41")
    );
    let audited: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE entity_type = 'milestone'
               AND field IN ('check C1 title', 'check C1 description')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(audited, 0, "a refused or unchanged edit leaves no trace");

    // The stricter bar is a new check, and it blocks until it passes.
    let hundred = create_check(
        &conn,
        pilot.id,
        &check("Replay 100 retries per store", true),
    )
    .unwrap();
    let blocked = complete(&conn, pilot.id, None);
    assert!(
        matches!(blocked, Err(LificError::Conflict(ref m)) if m.contains("SHOP-MS-1-C2 (pending)")),
        "{blocked:?}"
    );
    record_result(
        &conn,
        pilot.id,
        hundred,
        &outcome("passed", "One credit per request after 100 replays."),
        Some(f.verifier),
    )
    .unwrap();
    complete(&conn, pilot.id, None).unwrap();

    let done = get_milestone(&conn, pilot.id).unwrap();
    assert_eq!(done.status, "completed");
    let titles: Vec<(&str, &str, usize)> = done
        .checks
        .iter()
        .map(|c| (c.title.as_str(), c.result.as_str(), c.history.len()))
        .collect();
    assert_eq!(
        titles,
        [
            ("Replay one retry per store", "passed", 1),
            ("Replay 100 retries per store", "passed", 1),
        ]
    );
}

#[test]
fn a_check_without_results_can_still_be_reworded() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let pilot = pilot(&conn, f.project, vec![]);
    let unused = pilot.checks[1].id;
    update_check(
        &conn,
        pilot.id,
        unused,
        &UpdateMilestoneCheck {
            title: Some("Keep the replay report".into()),
            description: Some("Attach it to the milestone.".into()),
            required: Some(true),
        },
    )
    .unwrap();
    let edited = get_check(&conn, pilot.id, unused).unwrap();
    assert_eq!(edited.title, "Keep the replay report");
    assert_eq!(edited.description, "Attach it to the milestone.");
    assert!(edited.required);

    // An optional check with results can still become required.
    let optional = create_check(&conn, pilot.id, &check("Support sign-off", false)).unwrap();
    record_result(
        &conn,
        pilot.id,
        optional,
        &outcome("failed", ""),
        Some(f.verifier),
    )
    .unwrap();
    update_check(
        &conn,
        pilot.id,
        optional,
        &UpdateMilestoneCheck {
            required: Some(true),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(get_check(&conn, pilot.id, optional).unwrap().required);
}

#[test]
fn closed_milestones_take_no_more_check_changes() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let pilot = pilot(&conn, f.project, vec![]);
    activate(&conn, pilot.id, None).unwrap();
    let required = pilot.checks[0].id;
    record_result(
        &conn,
        pilot.id,
        required,
        &outcome("passed", ""),
        Some(f.verifier),
    )
    .unwrap();
    complete(&conn, pilot.id, None).unwrap();

    for result in [
        record_result(
            &conn,
            pilot.id,
            required,
            &outcome("failed", ""),
            Some(f.verifier),
        ),
        create_check(&conn, pilot.id, &check("Late", true)),
    ] {
        assert!(matches!(result, Err(LificError::Conflict(_))), "{result:?}");
    }
    assert!(
        conn.execute(
            "INSERT INTO milestone_check_results (check_id, result) VALUES (?1, 'failed')",
            [required],
        )
        .is_err()
    );
    assert!(
        conn.execute(
            "INSERT INTO milestone_checks (milestone_id, number, title) VALUES (?1, 9, 'Late')",
            [pilot.id],
        )
        .is_err()
    );
}

#[test]
fn bad_outcomes_and_links_are_refused() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let pilot = pilot(&conn, f.project, vec![]);
    let required = pilot.checks[0].id;
    for input in [
        outcome("shipped", ""),
        RecordMilestoneCheckResult {
            url: Some("javascript:alert(1)".into()),
            ..outcome("failed", "")
        },
        RecordMilestoneCheckResult {
            url: Some("https://example.test/a b".into()),
            ..outcome("failed", "")
        },
    ] {
        let refused = record_result(&conn, pilot.id, required, &input, Some(f.verifier));
        assert!(
            matches!(refused, Err(LificError::BadRequest(_))),
            "{refused:?}"
        );
    }
    let other = pilot_in(&conn, f.project);
    let foreign = record_result(
        &conn,
        other,
        required,
        &outcome("passed", ""),
        Some(f.verifier),
    );
    assert!(matches!(foreign, Err(LificError::NotFound(_))));
    assert!(matches!(
        create_check(&conn, pilot.id, &check("  ", true)),
        Err(LificError::BadRequest(_))
    ));
    // A planned milestone can already record results.
    record_result(
        &conn,
        pilot.id,
        required,
        &outcome("failed", "dry run"),
        Some(f.verifier),
    )
    .unwrap();
}

fn pilot_in(conn: &Connection, project_id: i64) -> i64 {
    pilot(conn, project_id, vec![]).id
}

#[test]
fn evidence_files_stay_inside_the_project_and_are_kept() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let other = project(&conn, "OTH");
    let here = issue(&conn, f.project, "Report lives here");
    let there = issue(&conn, other, "Elsewhere");
    let pilot = pilot(&conn, f.project, vec![]);
    let required = pilot.checks[0].id;

    let linked_here = attachment(&conn, Some(f.someone));
    queries::attachments::link_attachment(&conn, linked_here, AttachmentEntity::Issue, here.id)
        .unwrap();
    let linked_there = attachment(&conn, Some(f.verifier));
    queries::attachments::link_attachment(&conn, linked_there, AttachmentEntity::Issue, there.id)
        .unwrap();
    let own_upload = attachment(&conn, Some(f.verifier));
    let someone_elses = attachment(&conn, Some(f.someone));

    let with_file = |attachment_id: i64| RecordMilestoneCheckResult {
        attachment_id: Some(attachment_id),
        ..outcome("failed", "see the report")
    };
    for refused in [linked_there, someone_elses] {
        let result = record_result(
            &conn,
            pilot.id,
            required,
            &with_file(refused),
            Some(f.verifier),
        );
        assert!(
            matches!(result, Err(LificError::BadRequest(_))),
            "{result:?}"
        );
    }
    assert!(matches!(
        record_result(
            &conn,
            pilot.id,
            required,
            &with_file(9999),
            Some(f.verifier)
        ),
        Err(LificError::NotFound(_))
    ));
    for accepted in [linked_here, own_upload] {
        record_result(
            &conn,
            pilot.id,
            required,
            &with_file(accepted),
            Some(f.verifier),
        )
        .unwrap();
    }
    let history = get_check(&conn, pilot.id, required).unwrap().history;
    assert_eq!(history[0].attachment.as_ref().unwrap().id, own_upload);
    assert_eq!(
        history[0].attachment.as_ref().unwrap().filename,
        "report.pdf"
    );

    // Evidence is never swept as an orphan, even once its issue lets go.
    conn.execute("DELETE FROM attachment_links", []).unwrap();
    let orphans: Vec<i64> = queries::attachments::find_orphans(&conn, -60)
        .unwrap()
        .into_iter()
        .map(|o| o.id)
        .collect();
    assert!(!orphans.contains(&own_upload) && !orphans.contains(&linked_here));
    assert!(orphans.contains(&someone_elses));
    assert!(
        queries::attachments::delete_orphan_attachment(&conn, own_upload)
            .unwrap()
            .is_none()
    );

    // An explicitly deleted file leaves the recorded result in place.
    queries::attachments::delete_attachment(&conn, linked_here).unwrap();
    let history = get_check(&conn, pilot.id, required).unwrap().history;
    assert_eq!(history.len(), 2);
    assert!(history[1].attachment.is_none());
    assert_eq!(history[1].note, "see the report");
}

#[test]
fn check_changes_are_audited_on_the_milestone() {
    let f = fixture();
    let conn = f.db.write().unwrap();
    let pilot = pilot(&conn, f.project, vec![]);
    let required = pilot.checks[0].id;
    record_result(
        &conn,
        pilot.id,
        required,
        &outcome("failed", ""),
        Some(f.verifier),
    )
    .unwrap();
    record_result(
        &conn,
        pilot.id,
        required,
        &outcome("passed", ""),
        Some(f.verifier),
    )
    .unwrap();
    update_check(
        &conn,
        pilot.id,
        pilot.checks[1].id,
        &UpdateMilestoneCheck {
            title: Some("Keep the report".into()),
            ..Default::default()
        },
    )
    .unwrap();
    delete_check(&conn, pilot.id, pilot.checks[1].id).unwrap();

    let rows: Vec<String> = conn
        .prepare(
            "SELECT action || ' ' || COALESCE(field, '-') || ' ' || COALESCE(old_value, '-')
                    || ' ' || COALESCE(new_value, '-')
             FROM audit_log WHERE entity_type = 'milestone' AND field LIKE 'check%' ORDER BY id",
        )
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        rows,
        [
            "attach check - C1 Replay 100 retries per store",
            "attach check - C2 Retain the test report",
            "update check C1 pending failed",
            "update check C1 failed passed",
            "update check C2 title Retain the test report Keep the report",
            "detach check C2 Keep the report -",
        ]
    );
}
