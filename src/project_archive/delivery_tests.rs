//! Features and Milestones through project archives: a round trip into a
//! database whose IDs overlap, references to records that are gone, check
//! evidence, refused archives, archives from before either existed, and the
//! same-instance archive and unarchive.
use super::*;
use crate::actor::{ActorCtx, Transport};
use crate::db::models::*;
use crate::db::queries::{self, features, issue_move, milestones, milestones::checks, plans};

const EVIDENCE: &[u8] = b"retry log: two credits on one refund";

struct Source {
    draft: i64,
    moved: i64,
    purged: i64,
    deleted_plan: i64,
}

fn issue(conn: &Connection, project_id: i64, title: &str, module_id: Option<i64>) -> i64 {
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
    .id
}

fn finish(conn: &Connection, issue_id: i64) {
    queries::update_issue(
        conn,
        issue_id,
        &UpdateIssue {
            status: Some(Status::Done),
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

fn plan(conn: &Connection, title: &str, steps: Vec<CreatePlanStep>) -> i64 {
    plans::create_plan(
        conn,
        &CreatePlan {
            project_id: 10,
            title: title.into(),
            issue_id: None,
            steps,
        },
    )
    .unwrap()
    .id
}

fn feature(conn: &Connection, title: &str, issue_ids: Vec<i64>, plan_ids: Vec<i64>) -> i64 {
    features::create_feature(
        conn,
        &CreateFeature {
            project_id: 10,
            title: title.into(),
            emoji: Some("lucide:Wallet".into()),
            description: String::new(),
            module_id: Some(3),
            issue_ids,
            plan_ids,
        },
    )
    .unwrap()
    .id
}

fn check(title: &str, required: bool) -> CreateMilestoneCheck {
    CreateMilestoneCheck {
        title: title.into(),
        description: format!("{title}, checked by hand"),
        required,
    }
}

fn milestone(
    conn: &Connection,
    title: &str,
    issue_ids: Vec<i64>,
    checks: Vec<CreateMilestoneCheck>,
) -> i64 {
    milestones::create_milestone(
        conn,
        &CreateMilestone {
            project_id: 10,
            title: title.into(),
            goal: "Refunds without double credits".into(),
            start_date: Some("2026-12-01".into()),
            target_date: Some("2027-01-15".into()),
            issue_ids,
            plan_ids: Vec::new(),
            feature_ids: Vec::new(),
            checks,
        },
    )
    .unwrap()
    .id
}

fn result(
    result: &str,
    note: &str,
    url: Option<&str>,
    attachment_id: Option<i64>,
) -> RecordMilestoneCheckResult {
    RecordMilestoneCheckResult {
        result: result.into(),
        note: note.into(),
        url: url.map(Into::into),
        attachment_id,
    }
}

fn check_id(conn: &Connection, milestone_id: i64, number: i64) -> i64 {
    conn.query_row(
        "SELECT id FROM milestone_checks WHERE milestone_id = ?1 AND number = ?2",
        params![milestone_id, number],
        |r| r.get(0),
    )
    .unwrap()
}

/// SHOP: Features with home Modules and links, a completed pilot Milestone
/// whose baseline outlived a purged Issue and an Issue moved to OTHER, a
/// scope path from a deleted Plan, a failed then passed check with an
/// unlinked evidence upload, a planned Milestone, and deleted records that
/// leave number marks above the remaining rows.
fn seed_delivery(pool: &DbPool, store: &AttachmentStore) -> Source {
    let hash = store.write(EVIDENCE).unwrap();
    let conn = pool.write().unwrap();
    conn.execute_batch(
        "INSERT INTO users(id,username,email,password_hash) VALUES(2,'qa-agent','qa@example.test','x');
         UPDATE _actor_state SET user_id=2, transport='mcp';
         INSERT INTO projects(id,name,identifier) VALUES(10,'Shop','SHOP'),(20,'Other','OTHER');
         INSERT INTO modules(id,project_id,name) VALUES(3,10,'Billing'),(4,10,'Email');",
    )
    .unwrap();
    let retry = issue(&conn, 10, "Retry refund charge", Some(3));
    let receipt = issue(&conn, 10, "Receipt totals", Some(3));
    let email = issue(&conn, 10, "Refund email", Some(4));
    let purged = issue(&conn, 10, "Throwaway spike", None);
    let moved = issue(&conn, 10, "Ledger export", None);
    let late = issue(&conn, 10, "Refund audit trail", Some(3));

    let flow = plan(
        &conn,
        "Refund flow",
        vec![step(
            "Refunds",
            None,
            vec![step("Retry", Some(retry), vec![])],
        )],
    );
    let deleted_plan = plan(
        &conn,
        "Receipts pass",
        vec![step("Totals", Some(receipt), vec![])],
    );
    let refunds = feature(
        &conn,
        "Refunds",
        vec![retry, email],
        vec![flow, deleted_plan],
    );
    feature(&conn, "Receipts", vec![], vec![flow]);
    let scratch = feature(&conn, "Scratch", vec![], vec![]);
    features::delete_feature(&conn, scratch).unwrap();

    let pilot = milestone(
        &conn,
        "Pilot",
        vec![retry, purged, moved],
        vec![
            check("Retry charges once", true),
            check("Docs updated", false),
        ],
    );
    milestones::add_plan(&conn, pilot, deleted_plan, Some(&[receipt])).unwrap();
    milestones::add_feature(&conn, pilot, refunds, &[email]).unwrap();
    milestones::activate(&conn, pilot, Some(2)).unwrap();
    plans::delete_plan(&conn, deleted_plan).unwrap();
    conn.execute("DELETE FROM issues WHERE id = ?1", [purged])
        .unwrap();
    issue_move::move_issue(&conn, moved, 20, &issue_move::MoveIssue { module_id: None }).unwrap();
    milestones::add_issue(&conn, pilot, late).unwrap();

    conn.execute(
        "INSERT INTO attachments(sha256,filename,mime,size_bytes,uploader_id) VALUES(?1,'retry.log','text/plain',?2,2)",
        params![hash, EVIDENCE.len() as i64],
    )
    .unwrap();
    let evidence = conn.last_insert_rowid();
    let retry_check = check_id(&conn, pilot, 1);
    checks::record_result(
        &conn,
        pilot,
        retry_check,
        &result(
            "failed",
            "Two credits on retry",
            Some("https://ci.example.test/run/7"),
            Some(evidence),
        ),
        Some(2),
    )
    .unwrap();
    for id in [retry, receipt, email, late] {
        finish(&conn, id);
    }
    checks::record_result(
        &conn,
        pilot,
        retry_check,
        &result("passed", "One credit after the fix", None, None),
        Some(2),
    )
    .unwrap();
    milestones::complete(&conn, pilot, Some(2)).unwrap();

    let draft = milestone(
        &conn,
        "Receipts follow-up",
        vec![receipt],
        vec![check("Totals match", true)],
    );
    let second = checks::create_check(&conn, draft, &check("Rounding", true)).unwrap();
    checks::delete_check(&conn, draft, second).unwrap();
    let scrap = milestone(&conn, "Scrap", vec![], vec![]);
    milestones::delete_milestone(&conn, scrap).unwrap();

    Source {
        draft,
        moved,
        purged,
        deleted_plan,
    }
}

/// A destination whose low IDs are all taken by unrelated records, so a
/// reference that is not remapped lands on one of them.
fn clutter(pool: &DbPool) {
    pool.write()
        .unwrap()
        .execute_batch(
            "INSERT INTO projects(id,name,identifier) VALUES(1,'Clutter','CLU');
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 40)
             INSERT INTO issues(id,project_id,sequence,title) SELECT i, 1, i, 'Clutter issue ' || i FROM n;
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 20)
             INSERT INTO plans(id,project_id,sequence,title) SELECT i, 1, i, 'Clutter plan ' || i FROM n;
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 20)
             INSERT INTO features(id,project_id,sequence,title) SELECT i, 1, i, 'Clutter feature ' || i FROM n;
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 20)
             INSERT INTO milestones(id,project_id,sequence,title) SELECT i, 1, i, 'Clutter milestone ' || i FROM n;
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 20)
             INSERT INTO milestone_checks(id,milestone_id,number,title) SELECT i, i, 1, 'Clutter check' FROM n;",
        )
        .unwrap();
}

fn strip_ids(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.retain(|key, _| key != "id" && !key.ends_with("_id"));
            map.values_mut().for_each(strip_ids);
        }
        Value::Array(items) => items.iter_mut().for_each(strip_ids),
        _ => {}
    }
}

/// Every Feature and Milestone of a project as the API returns them, with
/// row IDs left out because an import allocates new ones.
fn delivery(conn: &Connection, identifier: &str) -> Value {
    let project = resolve_project(conn, identifier).unwrap();
    let features: Vec<Feature> = features::list_features(
        conn,
        &ListFeaturesQuery {
            project_id: Some(project),
            ..Default::default()
        },
    )
    .unwrap()
    .into_iter()
    .map(|f| features::get_feature(conn, f.id).unwrap())
    .collect();
    let milestones: Vec<Milestone> = milestones::list_milestones(
        conn,
        &ListMilestonesQuery {
            project_id: Some(project),
            ..Default::default()
        },
    )
    .unwrap()
    .into_iter()
    .map(|m| milestones::get_milestone(conn, m.id).unwrap())
    .collect();
    let mut value = serde_json::json!({ "features": features, "milestones": milestones });
    strip_ids(&mut value);
    value
}

/// Another instance has no local accounts behind activation or completion.
fn portable(mut value: Value) -> Value {
    for milestone in value["milestones"].as_array_mut().unwrap() {
        milestone["activated_by"] = Value::Null;
        milestone["closed_by"] = Value::Null;
    }
    value
}

fn by_title<'a>(list: &'a Value, title: &str) -> &'a Value {
    list.as_array()
        .unwrap()
        .iter()
        .find(|item| item["title"] == title)
        .unwrap()
}

fn count(conn: &Connection, sql: &str, project: i64) -> i64 {
    conn.query_row(sql, [project], |r| r.get(0)).unwrap()
}

fn audit_count(conn: &Connection, project: i64) -> i64 {
    count(
        conn,
        "SELECT count(*) FROM audit_log WHERE project_id = ?1 AND entity_type IN ('feature','milestone')",
        project,
    )
}

#[test]
fn features_and_milestones_survive_a_round_trip_into_unrelated_ids() {
    let (source, dir, store) = tests::fixture();
    let ids = seed_delivery(&source, &store);
    let archive = dir.path().join("shop.tar.gz");
    export(&source, &store, "SHOP", &archive).unwrap();
    let (before, source_audit) = {
        let conn = source.read().unwrap();
        let project = resolve_project(&conn, "SHOP").unwrap();
        (delivery(&conn, "SHOP"), audit_count(&conn, project))
    };
    // The fixture really has what the archive must keep.
    let pilot = by_title(&before["milestones"], "Pilot");
    assert_eq!(pilot["status"], "completed");
    assert_eq!(pilot["activated_by"], "qa-agent");
    assert_eq!(pilot["removed"].as_array().unwrap().len(), 2);
    assert_eq!(pilot["removed"][1]["identifier"], "SHOP-5");
    assert_eq!(pilot["removed"][1]["status"], Value::Null);

    let (dest, _dest_dir, dest_store) = tests::fixture();
    clutter(&dest);
    import(&dest, &dest_store, &archive, "owner").unwrap();
    let conn = dest.read().unwrap();
    let project = resolve_project(&conn, "SHOP").unwrap();
    let after = delivery(&conn, "SHOP");
    assert_eq!(after, portable(before));

    // Features: home Module, Issue and Plan links, a shared Plan, and the
    // email Issue still in its own Module.
    let refunds = by_title(&after["features"], "Refunds");
    assert_eq!(refunds["identifier"], "SHOP-FEAT-1");
    assert_eq!(refunds["emoji"], "lucide:Wallet");
    assert_eq!(refunds["module_name"], "Billing");
    assert_eq!(refunds["issues"][1]["module_name"], "Email");
    assert_eq!(refunds["plans"][0]["identifier"], "SHOP-PLAN-1");
    let receipts = by_title(&after["features"], "Receipts");
    assert_eq!(receipts["plans"][0]["identifier"], "SHOP-PLAN-1");
    assert_eq!(receipts["issues"], Value::Array(vec![]));

    let pilot = milestones::resolve_milestone_identifier(&conn, "SHOP-MS-1").unwrap();
    let draft = milestones::resolve_milestone_identifier(&conn, "SHOP-MS-2").unwrap();
    let imported = milestones::get_milestone(&conn, pilot).unwrap();
    assert!(imported.figures_final);
    assert_eq!(imported.figures.baseline, Some(5));
    assert_eq!(imported.figures.removed, 2);
    assert_eq!(imported.activated_by, None);
    assert_eq!(imported.closed_by, None);
    // The path from the deleted Plan reads by its label and never resolves
    // to the destination's Plan that happens to have the same source ID.
    let receipt = imported
        .issues
        .iter()
        .find(|i| i.title == "Receipt totals")
        .unwrap();
    assert_eq!(receipt.sources[0].kind, "plan");
    assert_eq!(receipt.sources[0].identifier, "SHOP-PLAN-2");
    assert_eq!(receipt.sources[0].id, -ids.deleted_plan);
    // The purged and the moved Issue stay in the starting scope as gone.
    let removed: Vec<_> = imported
        .removed
        .iter()
        .map(|r| (r.id, r.status.clone()))
        .collect();
    assert_eq!(removed, [(-ids.purged, None), (-ids.moved, None)]);
    assert_eq!(imported.removed[0].identifier, "SHOP-4");
    assert_eq!(imported.removed[1].identifier, "SHOP-5");
    assert_eq!(
        conn.query_row(
            "SELECT title FROM plans WHERE id = ?1",
            [ids.deleted_plan],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        format!("Clutter plan {}", ids.deleted_plan)
    );

    // The failure and its evidence read back, with the file itself.
    let retry = &imported.checks[0];
    assert_eq!(retry.identifier, "SHOP-MS-1-C1");
    assert_eq!(retry.result, "passed");
    let failure = &retry.history[1];
    assert_eq!(failure.result, "failed");
    assert_eq!(failure.note, "Two credits on retry");
    assert_eq!(
        failure.url.as_deref(),
        Some("https://ci.example.test/run/7")
    );
    assert_eq!(failure.verified_by.as_deref(), Some("qa-agent"));
    assert_eq!(failure.transport, "mcp");
    let file = failure.attachment.as_ref().unwrap();
    assert_eq!(file.filename, "retry.log");
    let hash: String = conn
        .query_row(
            "SELECT sha256 FROM attachments WHERE id = ?1",
            [file.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(dest_store.read(&hash).unwrap(), EVIDENCE);
    assert_eq!(
        count(
            &conn,
            "SELECT count(*) FROM milestone_check_results r JOIN milestone_checks c ON c.id = r.check_id
              WHERE c.milestone_id = ?1 AND r.verified_by IS NOT NULL",
            pilot
        ),
        0
    );

    // History came along, and the invariants hold again after the import.
    assert_eq!(audit_count(&conn, project), source_audit);
    assert_eq!(
        count(
            &conn,
            "SELECT count(*) FROM audit_log WHERE project_id = ?1 AND entity_type IN ('feature','milestone') AND transport <> 'imported'",
            project
        ),
        0
    );
    assert!(
        conn.execute(
            "UPDATE milestone_baseline SET status = 'done' WHERE milestone_id = ?1",
            [pilot]
        )
        .is_err()
    );
    assert!(
        conn.execute(
            "UPDATE milestones SET final_figures = '{}' WHERE id = ?1",
            [pilot]
        )
        .is_err()
    );
    assert!(
        checks::record_result(
            &conn,
            pilot,
            imported.checks[1].id,
            &result("passed", "", None, None),
            None
        )
        .is_err()
    );
    assert_eq!(
        conn.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| r
            .get::<_, i64>(
            0
        ))
        .unwrap(),
        0
    );
    drop(conn);

    // Numbers stay unique: a deleted Feature, Milestone and check number are
    // not handed out again.
    let conn = dest.write().unwrap();
    let next_feature = features::create_feature(
        &conn,
        &CreateFeature {
            project_id: project,
            title: "Next".into(),
            emoji: None,
            description: String::new(),
            module_id: None,
            issue_ids: vec![],
            plan_ids: vec![],
        },
    )
    .unwrap();
    assert_eq!(next_feature.identifier, "SHOP-FEAT-4");
    let next_check = checks::create_check(&conn, draft, &check("Next", true)).unwrap();
    assert_eq!(
        checks::get_check(&conn, draft, next_check)
            .unwrap()
            .identifier,
        "SHOP-MS-2-C3"
    );
    let next_milestone = milestones::create_milestone(
        &conn,
        &CreateMilestone {
            project_id: project,
            title: "Next".into(),
            goal: String::new(),
            start_date: None,
            target_date: None,
            issue_ids: vec![],
            plan_ids: vec![],
            feature_ids: vec![],
            checks: vec![],
        },
    )
    .unwrap();
    assert_eq!(next_milestone.identifier, "SHOP-MS-4");
}

#[test]
fn references_kept_as_gone_stay_gone_through_a_second_round_trip() {
    let (source, dir, store) = tests::fixture();
    seed_delivery(&source, &store);
    let first = dir.path().join("first.tar.gz");
    export(&source, &store, "SHOP", &first).unwrap();
    let (middle, middle_dir, middle_store) = tests::fixture();
    import(&middle, &middle_store, &first, "owner").unwrap();
    let second = middle_dir.path().join("second.tar.gz");
    export(&middle, &middle_store, "SHOP", &second).unwrap();
    let (last, _last_dir, last_store) = tests::fixture();
    clutter(&last);
    import(&last, &last_store, &second, "owner").unwrap();

    let gone = |pool: &DbPool| -> Vec<i64> {
        let conn = pool.read().unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT issue_id FROM milestone_baseline WHERE issue_id <= 0
                 UNION ALL SELECT source_id FROM milestone_issues WHERE source_id <= 0
                 ORDER BY 1",
            )
            .unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<i64>>>()
            .unwrap()
    };
    assert_eq!(gone(&middle).len(), 3);
    assert_eq!(gone(&middle), gone(&last));
    assert_eq!(
        delivery(&middle.read().unwrap(), "SHOP"),
        delivery(&last.read().unwrap(), "SHOP")
    );
}

fn cell<'a>(m: &'a mut Manifest, table: &str, row: usize, column: &str) -> &'a mut Value {
    let s = spec(table).unwrap();
    let index = s.index(column);
    &mut m.tables.iter_mut().find(|t| t.name == table).unwrap().rows[row][index]
}

fn duplicate(m: &mut Manifest, table: &str) {
    let rows = &mut m.tables.iter_mut().find(|t| t.name == table).unwrap().rows;
    rows.push(rows[0].clone());
}

#[test]
fn invalid_feature_and_milestone_rows_are_refused_before_anything_is_written() {
    let (source, dir, store) = tests::fixture();
    let ids = seed_delivery(&source, &store);
    let (dest, _dest_dir, dest_store) = tests::fixture();
    clutter(&dest);
    let path = dir.path().join("hostile.tar.gz");
    type Mutation = Box<dyn Fn(&mut Manifest)>;
    let set = |table: &'static str, row: usize, column: &'static str, value: Value| -> Mutation {
        Box::new(move |m| *cell(m, table, row, column) = value.clone())
    };
    let direct_row = {
        let m = collect_manifest(&source.read().unwrap(), "SHOP").unwrap();
        m.rows("milestone_issues")
            .iter()
            .position(|r| r[2] == "direct")
            .unwrap()
    };
    let cases: Vec<(&str, Mutation)> = vec![
        (
            "link to a missing issue",
            set("feature_issues", 0, "issue_id", 999_999.into()),
        ),
        (
            "unknown feature status",
            set("features", 0, "status", "deleted".into()),
        ),
        (
            "duplicate feature plan link",
            Box::new(|m| duplicate(m, "feature_plans")),
        ),
        (
            "unknown milestone status",
            set("milestones", 0, "status", "shipped".into()),
        ),
        (
            "planned milestone with a baseline time",
            set(
                "milestones",
                1,
                "activated_at",
                "2026-12-01 00:00:00".into(),
            ),
        ),
        (
            "unreadable final figures",
            set("milestones", 0, "final_figures", "not json".into()),
        ),
        (
            "impossible date",
            set("milestones", 0, "start_date", "2026-13-01".into()),
        ),
        (
            "unknown scope source",
            set("milestone_issues", 0, "source", "label".into()),
        ),
        (
            "direct path naming another issue",
            set("milestone_issues", direct_row, "source_id", 999_999.into()),
        ),
        (
            "baseline on a planned milestone",
            set("milestone_baseline", 0, "milestone_id", ids.draft.into()),
        ),
        (
            "duplicate baseline issue",
            Box::new(|m| duplicate(m, "milestone_baseline")),
        ),
        (
            "duplicate check number",
            set("milestone_checks", 1, "number", 1.into()),
        ),
        (
            "unknown check result",
            set("milestone_check_results", 0, "result", "flaky".into()),
        ),
        (
            "completed with a required check that failed",
            set("milestone_check_results", 1, "result", "failed".into()),
        ),
        (
            "evidence link that is not http",
            set(
                "milestone_check_results",
                0,
                "url",
                "javascript:alert(1)".into(),
            ),
        ),
        (
            "evidence file outside the archive",
            set(
                "milestone_check_results",
                0,
                "attachment_id",
                999_999.into(),
            ),
        ),
        (
            "evidence file with no result naming it",
            set("milestone_check_results", 0, "attachment_id", Value::Null),
        ),
    ];
    for (case, mutate) in cases {
        let conn = source.read().unwrap();
        let mut m = collect_manifest(&conn, "SHOP").unwrap();
        mutate(&mut m);
        assert!(
            matches!(validate_manifest(&m), Err(LificError::BadRequest(_))),
            "{case}"
        );
        let blobs: Vec<(String, &[u8])> = m
            .blobs
            .iter()
            .map(|b| (format!("blobs/{}", b.sha256), EVIDENCE))
            .collect();
        let blobs: Vec<(&str, &[u8])> = blobs.iter().map(|(n, b)| (n.as_str(), *b)).collect();
        tests::write_manifest(&path, &m, &blobs);
        assert!(
            matches!(
                import(&dest, &dest_store, &path, "owner"),
                Err(LificError::BadRequest(_))
            ),
            "{case}"
        );
    }
    let conn = dest.read().unwrap();
    assert!(resolve_project(&conn, "SHOP").is_err());
    assert_eq!(
        count(
            &conn,
            "SELECT count(*) FROM features WHERE project_id <> ?1",
            1
        ),
        0
    );
    assert_eq!(
        count(
            &conn,
            "SELECT count(*) FROM milestones WHERE project_id <> ?1",
            1
        ),
        0
    );
    assert_eq!(
        count(&conn, "SELECT count(*) FROM attachments WHERE id <> ?1", 0),
        0
    );
}

fn write_raw(path: &Path, manifest: &Value) {
    let gzip =
        flate2::write::GzEncoder::new(File::create(path).unwrap(), flate2::Compression::default());
    let mut tar = tar::Builder::new(gzip);
    append(
        &mut tar,
        "manifest.json",
        &serde_json::to_vec(manifest).unwrap(),
    )
    .unwrap();
    tar.into_inner().unwrap().finish().unwrap();
}

#[test]
fn format_three_features_import_without_an_icon() {
    let (source, dir, _store) = tests::fixture();
    let conn = source.write().unwrap();
    conn.execute_batch(
        "INSERT INTO projects(id,name,identifier) VALUES(10,'Legacy','LEG');
         INSERT INTO features(project_id,sequence,title) VALUES(10,1,'Checkout');",
    )
    .unwrap();
    let mut legacy = serde_json::to_value(collect_manifest(&conn, "LEG").unwrap()).unwrap();
    legacy["format_version"] = 3.into();
    let table = legacy["tables"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|t| t["name"] == "features")
        .unwrap();
    table["rows"][0].as_array_mut().unwrap().truncate(9);
    let path = dir.path().join("legacy-icons.tar.gz");
    write_raw(&path, &legacy);
    let (dest, _dest_dir, store) = tests::fixture();
    import(&dest, &store, &path, "owner").unwrap();
    let records = delivery(&dest.read().unwrap(), "LEG");
    let feature = by_title(&records["features"], "Checkout");
    assert_eq!(feature["identifier"], "LEG-FEAT-1");
    assert!(feature["emoji"].is_null());
}

#[test]
fn archives_from_before_features_and_milestones_import_without_seeding_either() {
    let (source, dir, _store) = tests::fixture();
    source
        .write()
        .unwrap()
        .execute_batch(
            "INSERT INTO projects(id,name,identifier) VALUES(10,'Legacy','LEG');
             INSERT INTO issues(project_id,sequence,title) VALUES(10,1,'Old fix'),(10,2,'Old plan step');
             INSERT INTO plans(id,project_id,sequence,title) VALUES(50,10,1,'Old plan');
             INSERT INTO plan_steps(plan_id,title,issue_id) VALUES(50,'Step',2);",
        )
        .unwrap();
    let current =
        serde_json::to_value(collect_manifest(&source.read().unwrap(), "LEG").unwrap()).unwrap();
    let delivery_tables = &OPTIONAL_TABLES[3..];
    for version in [3, 2, 1] {
        let mut legacy = current.clone();
        legacy["format_version"] = version.into();
        legacy["tables"]
            .as_array_mut()
            .unwrap()
            .retain(|t| !delivery_tables.contains(&t["name"].as_str().unwrap()));
        let marks = legacy.as_object_mut().unwrap();
        if version == 3 {
            let marks = marks["number_high_water"].as_object_mut().unwrap();
            marks.remove("features");
            marks.remove("milestones");
        } else {
            marks.remove("number_high_water");
        }
        if version == 1 {
            // Format 1 predates comment kinds; this project has no comments.
            assert!(
                legacy["tables"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|t| t["name"] == "comments" && t["rows"] == Value::Array(vec![]))
            );
        }
        let path = dir.path().join(format!("legacy-{version}.tar.gz"));
        write_raw(&path, &legacy);

        let (dest, _dest_dir, dest_store) = tests::fixture();
        clutter(&dest);
        import(&dest, &dest_store, &path, "owner").unwrap();
        let conn = dest.write().unwrap();
        let project = resolve_project(&conn, "LEG").unwrap();
        assert_eq!(
            delivery(&conn, "LEG"),
            serde_json::json!({ "features": [], "milestones": [] }),
            "format {version}"
        );
        assert_eq!(
            count(
                &conn,
                "SELECT features + milestones FROM project_number_sequences WHERE project_id = ?1",
                project
            ),
            0
        );
        // Ordinary work goes on as before, with nothing to set up.
        let fix = issue(&conn, project, "New fix", None);
        finish(&conn, fix);
        assert_eq!(queries::get_issue(&conn, fix).unwrap().status, Status::Done);
        let first = features::create_feature(
            &conn,
            &CreateFeature {
                project_id: project,
                title: "First".into(),
                emoji: None,
                description: String::new(),
                module_id: None,
                issue_ids: vec![],
                plan_ids: vec![],
            },
        )
        .unwrap();
        assert_eq!(first.identifier, "LEG-FEAT-1");
    }
}

#[test]
fn archiving_and_unarchiving_restores_features_and_milestones_exactly() {
    let (pool, _dir, store) = tests::fixture();
    let ids = seed_delivery(&pool, &store);
    let before = delivery(&pool.read().unwrap(), "SHOP");
    let accounts = |pool: &DbPool| -> (i64, i64) {
        let conn = pool.read().unwrap();
        (
            count(
                &conn,
                "SELECT count(*) FROM milestones WHERE activated_by = ?1 AND closed_by = ?1",
                2,
            ),
            count(
                &conn,
                "SELECT count(*) FROM milestone_check_results WHERE verified_by = ?1",
                2,
            ),
        )
    };
    assert_eq!(accounts(&pool), (1, 2));

    let admin = |_: &Connection| -> Result<ActorCtx> {
        Ok(ActorCtx {
            user_id: Some(1),
            transport: Transport::Web,
        })
    };
    let archived = crate::archived_projects::archive(&pool, &store, 10, &admin).unwrap();
    assert_eq!(
        count(
            &pool.read().unwrap(),
            "SELECT count(*) FROM milestones WHERE project_id = ?1",
            10
        ),
        0
    );
    let grant = |_: &Connection| -> Result<Grant> {
        Ok(Grant {
            user_id: 1,
            transport: Transport::Web,
            actor_user_id: Some(1),
        })
    };
    crate::archived_projects::unarchive(&pool, &store, archived.record.id, &grant).unwrap();

    let conn = pool.read().unwrap();
    assert_eq!(delivery(&conn, "SHOP"), before);
    drop(conn);
    assert_eq!(accounts(&pool), (1, 2));
    let conn = pool.read().unwrap();
    // The moved Issue and the deleted Plan are named by their own IDs again.
    assert_eq!(
        count(
            &conn,
            "SELECT count(*) FROM milestone_baseline WHERE issue_id IN (?1)",
            ids.moved
        ),
        1
    );
    assert_eq!(
        count(
            &conn,
            "SELECT count(*) FROM milestone_issues WHERE source = 'plan' AND source_id = ?1",
            ids.deleted_plan
        ),
        1
    );
    assert_eq!(
        count(
            &conn,
            "SELECT count(*) FROM milestone_baseline WHERE issue_id = ?1",
            ids.purged
        ),
        1
    );
}
