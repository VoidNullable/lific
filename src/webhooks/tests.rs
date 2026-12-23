use super::*;
use crate::db::{
    self,
    models::{CreateIssue, CreatePage, CreateProject, Status, UpdateIssue},
    queries,
};
use serde_json::Value;

const KEY: &str = "a-test-key-of-at-least-thirty-two-characters";

#[test]
fn only_a_local_instance_defaults_to_allowing_private_receivers() {
    let mut cfg = Config::default();
    cfg.server.host = "127.0.0.1".into();
    assert!(Policy::from_config(&cfg).allow_private_targets);
    cfg.webhooks.allow_private_targets = Some(false);
    assert!(!Policy::from_config(&cfg).allow_private_targets);
    cfg.webhooks.allow_private_targets = None;
    cfg.server.public_url = Some("https://tracker.example.org".into());
    assert!(!Policy::from_config(&cfg).allow_private_targets);
    cfg.server.public_url = None;
    cfg.server.host = "0.0.0.0".into();
    assert!(!Policy::from_config(&cfg).allow_private_targets);
    cfg.webhooks.allow_private_targets = Some(true);
    assert!(Policy::from_config(&cfg).allow_private_targets);
}

fn project(pool: &DbPool, name: &str) -> i64 {
    let conn = pool.write().unwrap();
    queries::create_project(
        &conn,
        &CreateProject {
            name: name.into(),
            identifier: name.into(),
            ..Default::default()
        },
    )
    .unwrap()
    .id
}

fn issue(pool: &DbPool, project_id: i64) -> i64 {
    let conn = pool.write().unwrap();
    queries::create_issue(
        &conn,
        &CreateIssue {
            project_id,
            title: "First".into(),
            ..Default::default()
        },
    )
    .unwrap()
    .id
}

fn configure(pool: &DbPool, project: Option<i64>, body: Value) {
    pool.transaction(|tx| save(tx, project, serde_json::from_value(body).unwrap(), true))
        .unwrap();
}

fn enabled() -> (DbPool, i64) {
    let pool = db::open_memory().unwrap();
    let id = project(&pool, "WEB");
    issue(&pool, id); // History predating the subscription must not be sent.
    configure(
        &pool,
        None,
        json!({"mode":"custom","url":"https://example.org","secret":KEY}),
    );
    (pool, id)
}

#[test]
fn one_issue_edit_spans_separate_field_writes_but_not_the_next_edit() {
    let (pool, project) = enabled();
    let id = issue(&pool, project);
    pool.transaction(|tx| {
        for (title, status) in [("Picked", Status::Active), ("Finished", Status::Done)] {
            queries::update_issue(
                tx,
                id,
                &UpdateIssue {
                    title: Some(title.into()),
                    status: Some(status),
                    ..Default::default()
                },
            )?;
        }
        Ok(())
    })
    .unwrap();
    ingest(&pool).unwrap();
    let created = claim(&pool).unwrap().unwrap();
    assert_eq!(created.event, "issue.created");
    record(&pool, created.id, 0, Ok(204)).unwrap();
    for (title, status) in [("Picked", "active"), ("Finished", "done")] {
        let job = claim(&pool).unwrap().unwrap();
        let event: Value = serde_json::from_str(&job.body).unwrap();
        assert_eq!(event["changes"]["title"]["new"], title);
        assert_eq!(event["changes"]["status"]["new"], status);
        record(&pool, job.id, 0, Ok(204)).unwrap();
    }
    assert!(claim(&pool).unwrap().is_none());
}

#[test]
fn one_delivery_per_row_update_even_in_one_transaction_and_at_a_batch_boundary() {
    let (pool, project) = enabled();
    let id = issue(&pool, project);
    pool.transaction(|tx| {
        for _ in 0..BATCH - 2 {
            tx.execute(
                "INSERT INTO audit_log (entity_type,entity_id,project_id,action,transport)
                        VALUES ('issue',?1,?2,'create','imported')",
                params![id, project],
            )?;
        }
        tx.execute(
            "UPDATE issues SET title='Second', description='two' WHERE id=?1",
            [id],
        )?;
        tx.execute(
            "UPDATE issues SET title='Third', description='three' WHERE id=?1",
            [id],
        )?;
        Ok(())
    })
    .unwrap();
    assert!(ingest(&pool).unwrap());
    assert!(!ingest(&pool).unwrap());
    assert!(!ingest(&pool).unwrap());
    let created = claim(&pool).unwrap().unwrap();
    assert_eq!(created.event, "issue.created");
    record(&pool, created.id, 0, Ok(204)).unwrap();
    for (old, new) in [("First", "Second"), ("Second", "Third")] {
        let job = claim(&pool).unwrap().unwrap();
        assert_eq!(job.event, "issue.updated");
        let body: Value = serde_json::from_str(&job.body).unwrap();
        assert_eq!(body["changes"]["title"], json!({"old":old,"new":new}));
        assert!(body["changes"]["description"].is_object());
        assert_eq!(body["snapshot"]["title"], "Third");
        record(&pool, job.id, 0, Ok(204)).unwrap();
    }
    assert!(claim(&pool).unwrap().is_none());
}

#[test]
fn a_project_inherits_each_field_and_never_sends_to_two_destinations() {
    let (pool, first) = enabled();
    let second = project(&pool, "SEC");
    let third = project(&pool, "THD");
    let fourth = project(&pool, "FTH");
    configure(
        &pool,
        None,
        json!({"mode":"custom","url":"https://example.org","events":["issue.created"]}),
    );
    configure(
        &pool,
        Some(first),
        json!({"mode":"custom","events":["issue.updated"]}),
    );
    configure(
        &pool,
        Some(second),
        json!({"mode":"custom","url":"https://example.net","secret":KEY}),
    );
    configure(&pool, Some(third), json!({"mode":"off"}));
    for p in [first, second, third, fourth] {
        let id = issue(&pool, p);
        pool.write()
            .unwrap()
            .execute("UPDATE issues SET title='New' WHERE id=?1", [id])
            .unwrap();
    }
    ingest(&pool).unwrap();
    for (event, url) in [
        ("issue.updated", "https://example.org"),
        ("issue.created", "https://example.net"),
        ("issue.created", "https://example.org"),
    ] {
        let job = claim(&pool).unwrap().unwrap();
        assert_eq!(job.event, event);
        assert_eq!(job.target.url, url);
        record(&pool, job.id, 0, Ok(204)).unwrap();
    }
    assert!(claim(&pool).unwrap().is_none());
}

#[test]
fn interruption_and_retries_keep_the_same_bytes_and_id_then_discard_the_body() {
    let (pool, project) = enabled();
    issue(&pool, project);
    ingest(&pool).unwrap();
    let original = claim(&pool).unwrap().unwrap();
    assert!(claim(&pool).unwrap().is_none(), "leased");
    for retry in 0..=RETRIES.len() {
        pool.write()
            .unwrap()
            .execute("UPDATE webhook_deliveries SET next_attempt=0", [])
            .unwrap();
        let job = claim(&pool).unwrap().unwrap();
        assert_eq!((job.id, &job.body), (original.id, &original.body));
        assert_eq!(job.attempts, retry);
        record(&pool, job.id, retry, Ok(503)).unwrap();
        assert!(claim(&pool).unwrap().is_none(), "not due");
    }
    let conn = pool.read().unwrap();
    let state: (String, Option<String>, i64) = conn
        .query_row(
            "SELECT status,payload,http_status FROM webhook_deliveries",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(state, ("failed".into(), None, 503));
}

#[test]
fn changing_the_destination_never_redirects_backlog_or_delayed_retries() {
    let (pool, project) = enabled();
    issue(&pool, project);
    ingest(&pool).unwrap();
    let first = claim(&pool).unwrap().unwrap();
    issue(&pool, project);
    configure(
        &pool,
        Some(project),
        json!({"mode":"custom","url":"https://example.net","secret":KEY}),
    );
    record(&pool, first.id, 0, Err("timeout")).unwrap();
    issue(&pool, project);
    ingest(&pool).unwrap();
    let job = claim(&pool).unwrap().unwrap();
    assert_eq!(job.target.url, "https://example.net");
    record(&pool, job.id, 0, Ok(204)).unwrap();
    assert!(claim(&pool).unwrap().is_none());
    let conn = pool.read().unwrap();
    let log = describe(&conn, Some(project)).unwrap();
    assert_eq!(log["deliveries"][0]["status"], "delivered");
    assert_eq!(log["deliveries"][1]["status"], "cancelled");
}

#[test]
fn an_invalid_snapshot_is_logged_without_blocking_other_projects() {
    let (pool, broken) = enabled();
    let healthy = project(&pool, "GOOD");
    {
        let conn = pool.write().unwrap();
        let page = queries::create_page(
            &conn,
            &CreatePage {
                project_id: Some(broken),
                title: "Old notes".into(),
                ..Default::default()
            },
        )
        .unwrap();
        conn.execute("UPDATE pages SET sequence=NULL WHERE id=?1", [page.id])
            .unwrap();
    }
    issue(&pool, healthy);
    ingest(&pool).unwrap();
    assert_eq!(claim(&pool).unwrap().unwrap().event, "issue.created");
    assert!(!ingest(&pool).unwrap());
    let conn = pool.read().unwrap();
    let log = describe(&conn, Some(broken)).unwrap();
    let failed = &log["deliveries"][0];
    assert_eq!(failed["event"], "page.created");
    assert_eq!(failed["status"], "failed");
    assert_eq!(failed["attempts"], 0);
    assert!(failed["error"].as_str().unwrap().contains("audit row"));
    assert_eq!(log["deliveries"].as_array().unwrap().len(), 1);
}

#[test]
fn a_database_failure_rolls_back_the_whole_batch_for_retry() {
    let (pool, project) = enabled();
    issue(&pool, project);
    issue(&pool, project);
    pool.write()
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER stop_second BEFORE INSERT ON webhook_deliveries
         WHEN EXISTS (SELECT 1 FROM webhook_deliveries)
         BEGIN SELECT RAISE(ABORT, 'write refused'); END;",
        )
        .unwrap();
    assert!(ingest(&pool).is_err());
    assert!(claim(&pool).unwrap().is_none());
    pool.write()
        .unwrap()
        .execute_batch("DROP TRIGGER stop_second")
        .unwrap();
    ingest(&pool).unwrap();
    for _ in 0..2 {
        assert_eq!(claim(&pool).unwrap().unwrap().event, "issue.created");
    }
}

#[test]
fn a_saturated_receiver_defers_work_without_delaying_another_receiver() {
    let (pool, slow) = enabled();
    let healthy = project(&pool, "GOOD");
    configure(
        &pool,
        Some(healthy),
        json!({"mode":"custom","url":"https://example.net","secret":KEY}),
    );
    pool.write()
        .unwrap()
        .execute(
            "WITH RECURSIVE ids(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM ids WHERE x < ?1)
         INSERT INTO webhook_deliveries(project_id,event,via_instance,payload,next_attempt)
         SELECT ?2,'issue.updated',1,'{}',0 FROM ids",
            params![MAX_PENDING / 2, slow],
        )
        .unwrap();
    let waiting = issue(&pool, slow);
    issue(&pool, healthy);
    assert!(!ingest(&pool).unwrap());
    assert!(matches!(
        send_test(&pool.write().unwrap(), None),
        Err(LificError::Unavailable(_))
    ));
    // The first two requests are still in flight, with another 2,046
    // already due behind them. The next sender is free for another URL.
    let a = claim(&pool).unwrap().unwrap();
    let b = claim(&pool).unwrap().unwrap();
    assert_eq!(a.target.url, "https://example.org");
    assert_eq!(b.target.url, a.target.url);
    let job = claim(&pool).unwrap().unwrap();
    assert_eq!(job.target.url, "https://example.net");
    assert!(claim(&pool).unwrap().is_none());
    record(&pool, job.id, 0, Ok(204)).unwrap();
    // Backoff is not a lease, and freeing space wakes the deferred event
    // even if there has been no new activity since the previous poll.
    record(&pool, a.id, 0, Ok(503)).unwrap();
    assert_eq!(claim(&pool).unwrap().unwrap().event, "issue.updated");
    record(&pool, b.id, 0, Ok(204)).unwrap();
    pool.write().unwrap().execute(
        "UPDATE webhook_deliveries SET next_attempt=unixepoch()+3600 WHERE event='issue.updated'",
        [],
    ).unwrap();
    ingest(&pool).unwrap();
    let resumed = claim(&pool).unwrap().unwrap();
    assert_eq!(resumed.target.url, "https://example.org");
    assert_eq!(
        serde_json::from_str::<Value>(&resumed.body).unwrap()["entity_id"],
        waiting
    );
}

#[test]
fn a_prolonged_outage_bounds_retained_mutations_and_reports_overflow() {
    let (pool, id) = enabled();
    pool.write()
        .unwrap()
        .execute(
            "WITH RECURSIVE ids(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM ids WHERE x < ?1)
         INSERT INTO webhook_deliveries(project_id,event,via_instance,payload,next_attempt)
         SELECT ?2,'issue.updated',1,'{}',unixepoch()+3600 FROM ids",
            params![MAX_PENDING / 2, id],
        )
        .unwrap();
    pool.write()
        .unwrap()
        .execute(
            "WITH RECURSIVE ids(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM ids WHERE x < ?1)
         INSERT INTO audit_log(project_id,entity_type,entity_id,action,transport)
         SELECT ?2,'issue',x,'create','cli' FROM ids",
            params![MAX_WAITING + 1, id],
        )
        .unwrap();
    while ingest(&pool).unwrap() {}
    let conn = pool.read().unwrap();
    let log = describe(&conn, Some(id)).unwrap();
    assert_eq!(log["deliveries"][0]["status"], "failed");
    assert_eq!(log["deliveries"][0]["attempts"], 0);
    assert_eq!(log["deliveries"][1]["status"], "pending");
    let (held, last) = conn
        .query_row(
            "SELECT count(deferred_audit_id),max(deferred_audit_id) FROM webhook_deliveries",
            [],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
        )
        .unwrap();
    assert_eq!(held, MAX_WAITING);
    assert_eq!(last + 1, db::page_audit::last_audit_id(&conn).unwrap());
}

#[test]
fn changing_a_saturated_receiver_cancels_its_waiting_references() {
    let (pool, id) = enabled();
    pool.write()
        .unwrap()
        .execute(
            "INSERT INTO webhook_deliveries(event,via_instance,payload,next_attempt)
         VALUES ('issue.updated',1,zeroblob(?1),unixepoch()+3600)",
            [MAX_PENDING_BYTES / 2],
        )
        .unwrap();
    issue(&pool, id);
    ingest(&pool).unwrap();
    assert!(claim(&pool).unwrap().is_none());
    configure(
        &pool,
        None,
        json!({"mode":"custom","url":"https://example.net","secret":KEY}),
    );
    ingest(&pool).unwrap();
    assert!(claim(&pool).unwrap().is_none());
    let conn = pool.read().unwrap();
    assert_eq!(
        describe(&conn, Some(id)).unwrap()["deliveries"][0]["status"],
        "cancelled"
    );
    assert_eq!(
        conn.query_row(
            "SELECT count(*) FROM webhook_deliveries WHERE deferred_audit_id IS NOT NULL",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}

#[test]
fn a_full_queue_resumes_at_the_first_unread_row() {
    let (pool, first) = enabled();
    let other = project(&pool, "SEC");
    configure(
        &pool,
        Some(other),
        json!({"mode":"custom","url":"https://example.net","secret":KEY}),
    );
    issue(&pool, first);
    pool.write()
        .unwrap()
        .execute(
            "WITH RECURSIVE ids(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM ids WHERE x < ?1)
         INSERT INTO webhook_deliveries(project_id,event,via_instance,payload,next_attempt)
         SELECT CASE WHEN x%2 THEN ?2 ELSE ?3 END,'issue.updated',x%2,'{}',unixepoch()+3600 FROM ids",
            params![MAX_PENDING, first, other],
        )
        .unwrap();
    assert!(!ingest(&pool).unwrap());
    assert!(claim(&pool).unwrap().is_none());
    pool.write()
        .unwrap()
        .execute("DELETE FROM webhook_deliveries WHERE id=1", [])
        .unwrap();
    ingest(&pool).unwrap();
    assert_eq!(claim(&pool).unwrap().unwrap().event, "issue.created");
}

#[tokio::test(start_paused = true)]
async fn nothing_polls_until_a_webhook_is_saved_and_then_it_starts_at_once() {
    let pool = db::open_memory().unwrap();
    issue(&pool, project(&pool, "WEB"));
    let mut waiting = Box::pin(wait_until_used(&pool));
    let idle = tokio::time::timeout(10 * POLL_UNUSED + POLL, &mut waiting).await;
    assert!(idle.is_err(), "no webhook, nothing to poll for");

    configure(
        &pool,
        None,
        json!({"mode":"custom","url":"https://example.org","secret":KEY}),
    );
    let saved = tokio::time::Instant::now();
    wake();
    waiting.await;
    assert!(saved.elapsed() < POLL);
}

#[tokio::test(start_paused = true)]
async fn deliveries_of_a_removed_webhook_are_still_settled() {
    let (pool, project) = enabled();
    issue(&pool, project);
    ingest(&pool).unwrap();
    let remove = "UPDATE webhook_settings SET url = NULL, secret = NULL";
    pool.write().unwrap().execute_batch(remove).unwrap();
    assert!(in_use(&pool).unwrap());

    assert!(claim(&pool).unwrap().is_none(), "cancelled, not sent");
    assert!(!in_use(&pool).unwrap());
}
