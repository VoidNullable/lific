use super::*;
use crate::db::models::{CreateIssue, CreateProject, Priority};
use crate::db::queries;

fn now() -> NaiveDateTime {
    chrono::Utc::now().naive_utc()
}

fn input(now: NaiveDateTime) -> OverviewInput<'static> {
    OverviewInput {
        visible: None,
        user_id: None,
        since: None,
        tz_minutes: 0,
        now,
    }
}

fn project(conn: &Connection, ident: &str) -> i64 {
    queries::create_project(
        conn,
        &CreateProject {
            name: ident.into(),
            identifier: ident.into(),
            ..Default::default()
        },
    )
    .unwrap()
    .id
}

fn issue(conn: &Connection, pid: i64, title: &str, priority: Priority, age_days: i64) -> i64 {
    let id = queries::create_issue(
        conn,
        &CreateIssue {
            project_id: pid,
            title: title.into(),
            priority,
            ..Default::default()
        },
    )
    .unwrap()
    .id;
    conn.execute(
        "UPDATE issues SET created_at = datetime('now', ?2) WHERE id = ?1",
        params![id, format!("-{age_days} days")],
    )
    .unwrap();
    id
}

fn user(conn: &Connection, name: &str, owner: Option<i64>) -> i64 {
    conn.execute(
        "INSERT INTO users (username, email, password_hash, display_name, is_admin, is_bot, owner_id)
         VALUES (?1, ?1 || '@test.local', 'x', ?1, 0, ?2, ?3)",
        params![name, owner.is_some(), owner],
    )
    .unwrap();
    conn.last_insert_rowid()
}

fn act_as(conn: &Connection, user_id: i64) {
    conn.execute("UPDATE _actor_state SET user_id = ?1", params![user_id])
        .unwrap();
}

fn set_status(conn: &Connection, id: i64, status: &str) {
    conn.execute(
        "UPDATE issues SET status = ?2 WHERE id = ?1",
        params![id, status],
    )
    .unwrap();
}

#[test]
fn an_old_idle_urgent_todo_outranks_a_fresh_one() {
    let pool = crate::db::open_memory().unwrap();
    let conn = pool.write().unwrap();
    let pid = project(&conn, "AGE");
    let fresh = issue(&conn, pid, "Fresh", Priority::Urgent, 0);
    let old = issue(&conn, pid, "Older", Priority::Urgent, 40);
    conn.execute(
        "UPDATE issues SET status = 'todo', updated_at = datetime('now', CASE WHEN id = ?1 THEN '-30 days' ELSE '0 days' END)",
        [old],
    ).unwrap();
    let queue = overview(&conn, &input(now())).unwrap().agent_queue;
    assert_eq!((queue[0].id, queue[1].id), (old, fresh));
    assert!(queue[0].score > queue[1].score);
}

#[test]
fn queue_ranks_the_entire_visible_ready_pool_on_the_bucket_clock() {
    let pool = crate::db::open_memory().unwrap();
    let conn = pool.write().unwrap();
    let pid = project(&conn, "POOL");
    let hidden = project(&conn, "HIDE");
    let me = user(&conn, "reader", None);
    let at = "2026-12-18 12:00:00";
    conn.execute(
        // LIF-579: 507 and 508 are open Backlog. 507 would outrank
        // everything if uncommitted work still counted.
        "WITH RECURSIVE nums(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM nums WHERE n < 508)
         INSERT INTO issues(project_id, sequence, title, priority, status, created_at, updated_at)
         SELECT ?1, n, 'Item ' || n,
                CASE WHEN n <= 500 OR n = 508 THEN 'high' WHEN n = 501 THEN 'medium' ELSE 'urgent' END,
                CASE WHEN n = 502 THEN 'active' WHEN n >= 507 THEN 'backlog' ELSE 'todo' END,
                CASE WHEN n IN (501, 507) THEN datetime(?2, '-30 days') ELSE ?2 END,
                CASE WHEN n IN (501, 507) THEN datetime(?2, '-30 days') ELSE ?2 END FROM nums",
        params![pid, at],
    )
    .unwrap();
    let external = issue(&conn, hidden, "Private", Priority::Urgent, 50);
    conn.execute(
        "INSERT INTO issue_waits(issue_id, kind, user_id)
         SELECT id, 'user', ?2 FROM issues WHERE project_id = ?1 AND sequence = 503",
        params![pid, me],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO issue_claims(issue_id, user_id, claimed_at, renewed_at, expires_at)
         SELECT id, ?2, ?3, ?3, datetime(?3, '+10 minutes') FROM issues
         WHERE project_id = ?1 AND sequence = 504",
        params![pid, me, at],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO issue_relations SELECT ?2, id, 'blocks' FROM issues
         WHERE project_id = ?1 AND sequence = 505",
        params![pid, external],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO issue_assignees(issue_id) SELECT id FROM issues
         WHERE project_id = ?1 AND sequence = 506",
        [pid],
    )
    .unwrap();
    let visible = HashSet::from([pid]);
    let out = overview(
        &conn,
        &OverviewInput {
            visible: Some(&visible),
            user_id: Some(me),
            ..input(parse_ts(at).unwrap())
        },
    )
    .unwrap();
    assert_eq!(out.open_total, 508);
    assert_eq!(
        out.age_buckets.iter().map(|b| b.agent_ready).sum::<i64>(),
        501
    );
    assert_eq!(
        out.age_buckets.iter().map(|b| b.needs_human).sum::<i64>(),
        1
    );
    assert_eq!(
        (out.age_buckets[0].total, out.age_buckets[0].agent_ready),
        (506, 500)
    );
    assert_eq!(
        (out.age_buckets[2].total, out.age_buckets[2].agent_ready),
        (2, 1)
    );
    let ids: Vec<_> = out
        .agent_queue
        .iter()
        .map(|q| q.identifier.as_str())
        .collect();
    assert_eq!(
        ids,
        [
            "POOL-501", "POOL-1", "POOL-2", "POOL-3", "POOL-4", "POOL-5", "POOL-6"
        ]
    );
    assert_eq!(out.agent_queue[0].score, 72.5);
    assert_eq!(out.agent_queue[1].score, 68.75);
}

/// LIF-579: Home and Project Overview share one readiness rule. Only To Do
/// with no assignee, blocker or live claim is ready; Backlog stays open and
/// keeps its human count.
#[test]
fn only_committed_unheld_work_is_ready_on_home_and_project_overview() {
    let pool = crate::db::open_memory().unwrap();
    let conn = pool.write().unwrap();
    let pid = project(&conn, "MIX");
    let person = user(&conn, "person", None);
    let at = "2026-12-18 12:00:00";
    let _clock = queries::claims::pin_now(at);
    // (sequence, status, priority, days old and idle)
    for (n, status, priority, days) in [
        (1, "backlog", "urgent", 60),
        (2, "todo", "medium", 0),
        (3, "todo", "high", 0),
        (4, "active", "urgent", 0),
        (5, "done", "urgent", 0),
        (6, "todo", "urgent", 0),
        (7, "todo", "urgent", 0),
        (8, "todo", "urgent", 0),
        (9, "todo", "urgent", 0),
        (10, "backlog", "high", 0),
        (11, "todo", "low", 60),
        (12, "cancelled", "urgent", 0),
    ] {
        conn.execute(
            "INSERT INTO issues(project_id, sequence, title, status, priority, created_at, updated_at)
             VALUES (?1, ?2, 'Item ' || ?2, ?3, ?4, datetime(?5, ?6), datetime(?5, ?6))",
            params![pid, n, status, priority, at, format!("-{days} days")],
        )
        .unwrap();
    }
    let id = |n: i64| queries::resolve_identifier(&conn, &format!("MIX-{n}")).unwrap();
    conn.execute(
        "INSERT INTO issue_assignees(issue_id, user_id) VALUES (?1, NULL), (?2, ?3), (?4, NULL)",
        params![id(6), id(7), person, id(10)],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO issue_relations VALUES (?1, ?2, 'blocks')",
        params![id(3), id(8)],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO issue_claims(issue_id, user_id, claimed_at, renewed_at, expires_at)
         VALUES (?1, ?2, ?3, ?3, datetime(?3, '+10 minutes'))",
        params![id(9), person, at],
    )
    .unwrap();

    let out = overview(&conn, &input(parse_ts(at).unwrap())).unwrap();
    assert_eq!(out.open_total, 10);
    let sum = |f: fn(&AgeBucket) -> i64| out.age_buckets.iter().map(f).sum::<i64>();
    assert_eq!(sum(|b| b.agent_ready), 3);
    assert_eq!(sum(|b| b.needs_human), 3);
    assert_eq!(sum(|b| b.urgent), 6);
    let queue: Vec<_> = out
        .agent_queue
        .iter()
        .map(|q| (q.identifier.as_str(), q.score))
        .collect();
    assert_eq!(queue, [("MIX-11", 95.), ("MIX-3", 68.75), ("MIX-2", 31.25)]);

    let work = project_work(&conn, pid).unwrap();
    assert_eq!(work.len(), 10);
    let mut ready: Vec<_> = work
        .iter()
        .filter(|(_, w)| w.ready)
        .map(|(&issue, w)| (issue, w.score))
        .collect();
    ready.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    assert_eq!(ready, [(id(11), 95.), (id(3), 68.75), (id(2), 31.25)]);
    // Backlog keeps its place in the attention ranking.
    assert_eq!(work[&id(1)].score, (100. + 30. + 36.));
    assert!(!work[&id(1)].ready && !work[&id(10)].ready);
}

#[test]
fn age_buckets_split_by_priority_and_who_can_pick_the_work_up() {
    let pool = crate::db::open_memory().unwrap();
    let conn = pool.write().unwrap();
    let pid = project(&conn, "HOM");

    let blocker = issue(&conn, pid, "Fresh urgent", Priority::Urgent, 1);
    set_status(&conn, blocker, "todo");
    let person = issue(&conn, pid, "Needs a person", Priority::High, 40);
    conn.execute(
        "INSERT INTO issue_assignees (issue_id, user_id) VALUES (?1, NULL)",
        params![person],
    )
    .unwrap();
    let blocked = issue(&conn, pid, "Blocked", Priority::Medium, 10);
    conn.execute(
        "INSERT INTO issue_relations (source_id, target_id, relation_type) VALUES (?1, ?2, 'blocks')",
        params![blocker, blocked],
    )
    .unwrap();
    let active = issue(&conn, pid, "In progress", Priority::None, 200);
    set_status(&conn, active, "active");
    let done = issue(&conn, pid, "Finished", Priority::Low, 3);
    set_status(&conn, done, "done");

    let out = overview(&conn, &input(now())).unwrap();
    assert_eq!(out.open_total, 4);
    let keys: Vec<_> = out.age_buckets.iter().map(|b| b.key).collect();
    assert_eq!(keys, ["week", "month", "quarter", "half", "older"]);

    let [week, month, quarter, half, older] = &out.age_buckets[..] else {
        panic!("five buckets");
    };
    assert_eq!((week.total, week.urgent, week.agent_ready), (1, 1, 1));
    assert_eq!((month.total, month.medium, month.agent_ready), (1, 1, 0));
    assert_eq!(
        (quarter.total, quarter.high, quarter.needs_human),
        (1, 1, 1)
    );
    assert_eq!(quarter.agent_ready, 0);
    assert_eq!(half.total, 0);
    assert_eq!((older.total, older.none, older.agent_ready), (1, 1, 0));

    assert_eq!(
        out.projects,
        [ProjectPulse {
            project_id: pid,
            open: 4,
            last_activity: out.projects[0].last_activity.clone(),
        }]
    );
    assert!(out.projects[0].last_activity.is_some());
}

#[test]
fn every_aggregate_skips_projects_the_caller_cannot_see() {
    let pool = crate::db::open_memory().unwrap();
    let conn = pool.write().unwrap();
    let mine = project(&conn, "MINE");
    let theirs = project(&conn, "HIDE");
    let me = user(&conn, "me", None);
    act_as(&conn, me);
    issue(&conn, mine, "Mine", Priority::High, 2);
    let hidden = issue(&conn, theirs, "Hidden", Priority::Urgent, 2);
    set_status(&conn, hidden, "done");
    issue(&conn, theirs, "Hidden open", Priority::Urgent, 2);

    let visible: HashSet<i64> = [mine].into();
    let out = overview(
        &conn,
        &OverviewInput {
            visible: Some(&visible),
            user_id: Some(me),
            since: Some("2000-01-01T00:00:00Z"),
            ..input(now())
        },
    )
    .unwrap();

    assert_eq!(out.open_total, 1);
    assert_eq!(out.age_buckets[0].urgent, 0);
    assert_eq!(out.open_trend.last().unwrap().count, 1);
    assert!(out.projects.iter().all(|p| p.project_id == mine));
    let since = out.since.unwrap();
    assert_eq!((since.people_opened, since.people_closed), (1, 0));
    assert_eq!(out.my_done.iter().map(|d| d.count).sum::<i64>(), 0);
}

#[test]
fn open_trend_counts_an_issue_from_creation_until_it_closed() {
    let pool = crate::db::open_memory().unwrap();
    let conn = pool.write().unwrap();
    let pid = project(&conn, "TRD");
    let id = issue(&conn, pid, "Lived ten days", Priority::None, 20);
    set_status(&conn, id, "done");
    conn.execute(
        "UPDATE audit_log SET ts = datetime('now', '-10 days')
          WHERE entity_type = 'issue' AND entity_id = ?1 AND field = 'status'",
        params![id],
    )
    .unwrap();

    let out = overview(&conn, &input(now())).unwrap();
    assert_eq!(out.open_trend.len() as i64, TREND_DAYS + 1);
    let at = |back: usize| out.open_trend[out.open_trend.len() - 1 - back].count;
    assert_eq!(at(25), 0, "before it was created");
    assert_eq!(at(15), 1, "open between creation and close");
    assert_eq!(at(5), 0, "closed ten days ago");
    assert_eq!(at(0), 0);
    assert_eq!(
        out.open_trend.last().unwrap().date,
        now().date().format("%Y-%m-%d").to_string()
    );
}

#[test]
fn since_summary_separates_agents_from_people() {
    let pool = crate::db::open_memory().unwrap();
    let conn = pool.write().unwrap();
    let pid = project(&conn, "SNC");
    let person = user(&conn, "blake", None);
    let bot = user(&conn, "blake-agent", Some(person));

    act_as(&conn, bot);
    let a = issue(&conn, pid, "Agent filed", Priority::None, 0);
    let b = issue(&conn, pid, "Agent filed too", Priority::None, 0);
    set_status(&conn, a, "done");
    set_status(&conn, b, "cancelled");
    act_as(&conn, person);
    let c = issue(&conn, pid, "Person filed", Priority::None, 0);
    set_status(&conn, c, "active");

    let earlier = (now() - Duration::hours(1))
        .format("%Y-%m-%dT%H:%M:%S.000Z")
        .to_string();
    let out = overview(
        &conn,
        &OverviewInput {
            since: Some(&earlier),
            ..input(now())
        },
    )
    .unwrap();
    assert_eq!(
        out.since.unwrap(),
        SinceSummary {
            agents_opened: 2,
            agents_closed: 2,
            people_opened: 1,
            people_closed: 0,
        }
    );

    let later = (now() + Duration::hours(1))
        .format("%Y-%m-%d %H:%M:%S")
        .to_string();
    let out = overview(
        &conn,
        &OverviewInput {
            since: Some(&later),
            ..input(now())
        },
    )
    .unwrap();
    assert_eq!(out.since.unwrap(), SinceSummary::default());
}

#[test]
fn my_done_counts_the_caller_and_their_own_agents_only() {
    let pool = crate::db::open_memory().unwrap();
    let conn = pool.write().unwrap();
    let pid = project(&conn, "DNE");
    let me = user(&conn, "me", None);
    let my_bot = user(&conn, "my-bot", Some(me));
    let other = user(&conn, "other", None);
    let other_bot = user(&conn, "other-bot", Some(other));

    for (actor, status) in [
        (me, "done"),
        (my_bot, "done"),
        (my_bot, "cancelled"),
        (other, "done"),
        (other_bot, "done"),
    ] {
        act_as(&conn, actor);
        let id = issue(&conn, pid, "Work", Priority::None, 0);
        set_status(&conn, id, status);
    }

    let out = overview(
        &conn,
        &OverviewInput {
            user_id: Some(me),
            ..input(now())
        },
    )
    .unwrap();
    assert_eq!(out.my_done.len() as i64, HEATMAP_DAYS);
    assert_eq!(out.my_done.last().unwrap().count, 2);
    assert_eq!(out.my_done.iter().map(|d| d.count).sum::<i64>(), 2);
}

#[test]
fn project_freshness_reads_the_latest_timestamp_not_the_latest_row() {
    let pool = crate::db::open_memory().unwrap();
    let conn = pool.write().unwrap();
    let pid = project(&conn, "IMP");
    issue(&conn, pid, "Recent", Priority::None, 0);
    conn.execute(
        "UPDATE audit_log SET ts = '2026-09-01 10:00:00' WHERE project_id = ?1",
        params![pid],
    )
    .unwrap();
    // An imported row lands later in the table with an older timestamp.
    conn.execute(
        "INSERT INTO project_archive_provenance
             (project_id, format_version, source_project_id, exported_at, external_references)
         VALUES (?1, 1, 1, '2025-01-01 00:00:00', '[]')",
        params![pid],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO audit_log (ts, transport, entity_type, entity_id, project_id, action)
         VALUES ('2025-01-01 00:00:00', 'system', 'issue', 999, ?1, 'create')",
        params![pid],
    )
    .unwrap();

    let out = overview(&conn, &input(now())).unwrap();
    assert_eq!(
        out.projects[0].last_activity.as_deref(),
        Some("2026-09-01 10:00:00")
    );
}

#[test]
fn freshness_names_every_project_with_history_even_a_removed_one() {
    let pool = crate::db::open_memory().unwrap();
    let conn = pool.write().unwrap();
    let [first, removed, last] = ["ONE", "TWO", "THR"].map(|ident| project(&conn, ident));
    issue(&conn, last, "Open", Priority::None, 0);
    queries::delete_project(&conn, removed).unwrap();
    let newest = |pid: i64| -> Option<String> {
        conn.query_row(
            "SELECT MAX(ts) FROM audit_log WHERE project_id = ?1",
            [pid],
            |row| row.get(0),
        )
        .unwrap()
    };
    let expected = [(first, 0), (removed, 0), (last, 1)].map(|(project_id, open)| ProjectPulse {
        project_id,
        open,
        last_activity: newest(project_id),
    });
    assert!(expected.iter().all(|p| p.last_activity.is_some()));
    assert_eq!(
        overview(&conn, &input(now())).unwrap().projects,
        expected,
        "the history outlives the project"
    );

    conn.execute("DELETE FROM audit_log", []).unwrap();
    assert_eq!(
        overview(&conn, &input(now())).unwrap().projects,
        [ProjectPulse {
            project_id: last,
            open: 1,
            last_activity: None,
        }]
    );
}

/// The trend and the heatmap read straight from their definitions: every
/// issue's whole status history, however old.
fn trend_and_done_by_definition(
    conn: &Connection,
    now: NaiveDateTime,
    tz: i32,
    me: i64,
) -> (Vec<i64>, HashMap<String, i64>) {
    let spans: Vec<(NaiveDateTime, Option<NaiveDateTime>)> = conn
        .prepare(
            "SELECT i.created_at,
                    CASE WHEN i.status IN ('done', 'cancelled') THEN
                        COALESCE((SELECT MAX(a.ts) FROM audit_log a
                                   WHERE a.entity_type = 'issue' AND a.entity_id = i.id
                                     AND a.field = 'status'),
                                 i.updated_at)
                    END
               FROM issues i WHERE i.deleted_at IS NULL",
        )
        .unwrap()
        .query_map([], |row| {
            let at = |ts: String| NaiveDateTime::parse_from_str(&ts, "%Y-%m-%d %H:%M:%S").unwrap();
            Ok((at(row.get(0)?), row.get::<_, Option<String>>(1)?.map(at)))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let offset = Duration::minutes(tz as i64);
    let today = (now + offset).date();
    let trend = (0..=TREND_DAYS)
        .rev()
        .map(|back| {
            let midnight = (today - Duration::days(back - 1)).and_time(NaiveTime::MIN) - offset;
            let end = midnight.min(now);
            let open = |(created, closed): &&(NaiveDateTime, Option<NaiveDateTime>)| {
                *created <= end && closed.is_none_or(|closed| closed > end)
            };
            spans.iter().filter(open).count() as i64
        })
        .collect();
    let done = conn
        .prepare(
            "SELECT date(a.ts, ?2) AS day, COUNT(*) FROM audit_log a
              WHERE a.entity_type = 'issue' AND a.field = 'status' AND a.new_value = 'done'
                AND a.actor_user_id = ?1 GROUP BY day",
        )
        .unwrap()
        .query_map(params![me, format!("{tz:+} minutes")], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    (trend, done)
}

#[test]
fn closes_land_on_their_local_day_however_the_history_looks() {
    let pool = crate::db::open_memory().unwrap();
    let conn = pool.write().unwrap();
    let pid = project(&conn, "DAY");
    let me = user(&conn, "me", None);
    let now = parse_ts("2026-12-18 12:00:00").unwrap();
    // Each issue on its own: status, created, updated, status changes, and
    // the local days (at UTC-5) it is open on the chart, first and last.
    type Case = (
        &'static str,
        &'static str,
        &'static str,
        &'static [(&'static str, &'static str)],
        Option<(&'static str, &'static str)>,
    );
    let cases: &[Case] = &[
        // Closed, then reopened: open all along.
        (
            "todo",
            "2026-12-01 12:00:00",
            "2026-12-14 12:00:00",
            &[
                ("2026-12-10 12:00:00", "done"),
                ("2026-12-14 12:00:00", "todo"),
            ],
            Some(("2026-12-01", "2026-12-18")),
        ),
        // Closed twice: the second time counts.
        (
            "done",
            "2026-12-01 12:00:00",
            "2026-12-12 12:00:00",
            &[
                ("2026-12-05 12:00:00", "done"),
                ("2026-12-06 12:00:00", "todo"),
                ("2026-12-12 12:00:00", "done"),
            ],
            Some(("2026-12-01", "2026-12-11")),
        ),
        // Closed without any history: its last update stands in.
        (
            "cancelled",
            "2026-01-01 12:00:00",
            "2026-12-08 12:00:00",
            &[],
            Some(("2026-09-19", "2026-12-07")),
        ),
        (
            "done",
            "2025-01-01 12:00:00",
            "2025-02-01 12:00:00",
            &[],
            None,
        ),
        // Closed long ago, edited yesterday.
        (
            "done",
            "2025-01-01 12:00:00",
            "2026-12-17 12:00:00",
            &[("2025-02-01 12:00:00", "done")],
            None,
        ),
        // Imported with old dates by a later write.
        (
            "done",
            "2026-11-01 12:00:00",
            "2026-11-20 12:00:00",
            &[
                ("2026-11-20 12:00:00", "done"),
                ("2026-11-10 12:00:00", "active"),
            ],
            Some(("2026-11-01", "2026-11-19")),
        ),
        // One second before local midnight, at it and after it.
        (
            "done",
            "2026-12-01 12:00:00",
            "2026-12-11 04:59:59",
            &[("2026-12-11 04:59:59", "done")],
            Some(("2026-12-01", "2026-12-09")),
        ),
        (
            "done",
            "2026-12-01 12:00:00",
            "2026-12-11 05:00:00",
            &[("2026-12-11 05:00:00", "done")],
            Some(("2026-12-01", "2026-12-09")),
        ),
        (
            "done",
            "2026-12-01 12:00:00",
            "2026-12-11 05:00:01",
            &[("2026-12-11 05:00:01", "done")],
            Some(("2026-12-01", "2026-12-10")),
        ),
        // Around the end of the chart's first day.
        (
            "done",
            "2026-01-01 12:00:00",
            "2026-12-17 12:00:00",
            &[("2026-09-20 05:00:00", "done")],
            None,
        ),
        (
            "done",
            "2026-01-01 12:00:00",
            "2026-12-17 12:00:00",
            &[("2026-09-20 05:00:01", "done")],
            Some(("2026-09-19", "2026-09-19")),
        ),
        // Created and closed within one day.
        (
            "done",
            "2026-12-03 12:00:00",
            "2026-12-03 13:00:00",
            &[("2026-12-03 13:00:00", "done")],
            None,
        ),
    ];
    let insert = |sequence: usize, (status, created, updated, changes, _): &Case| {
        conn.execute(
            "INSERT INTO issues(project_id, sequence, title, status, created_at, updated_at)
             VALUES (?1, ?2, 'Item', ?3, ?4, ?5)",
            params![pid, sequence as i64, status, created, updated],
        )
        .unwrap();
        let id = conn.last_insert_rowid();
        for (ts, status) in *changes {
            conn.execute(
                "INSERT INTO audit_log(ts, actor_user_id, transport, entity_type, entity_id,
                                       project_id, action, field, new_value)
                 VALUES (?1, ?2, 'web', 'issue', ?3, ?4, 'update', 'status', ?5)",
                params![ts, me, id, pid, status],
            )
            .unwrap();
        }
    };
    let read = |tz| {
        let input = OverviewInput {
            user_id: Some(me),
            tz_minutes: tz,
            ..input(now)
        };
        overview(&conn, &input).unwrap()
    };

    for (n, case) in cases.iter().enumerate() {
        conn.execute("DELETE FROM issues", []).unwrap();
        insert(n + 1, case);
        let trend = read(-300).open_trend;
        let open: Vec<_> = trend.iter().filter(|day| day.count == 1).collect();
        let span = open
            .first()
            .map(|first| (first.date.as_str(), open.last().unwrap().date.as_str()));
        assert_eq!(span, case.4, "case {n}");
        assert!(trend.iter().all(|day| (0..=1).contains(&day.count)));
    }

    // All of them together, in every kind of time zone.
    conn.execute("DELETE FROM issues", []).unwrap();
    for (n, case) in cases.iter().enumerate() {
        insert(n + 1, case);
    }
    for tz in [-840, -720, -300, -1, 0, 1, 330, 345, 765, 840] {
        let out = read(tz);
        let (trend, done) = trend_and_done_by_definition(&conn, now, tz, me);
        let counts: Vec<i64> = out.open_trend.iter().map(|day| day.count).collect();
        assert_eq!(counts, trend, "trend at {tz}");
        for day in &out.my_done {
            let expected = done.get(&day.date).copied().unwrap_or(0);
            assert_eq!(day.count, expected, "done on {} at {tz}", day.date);
        }
    }
}

/// Counted in SQLite's own steps, which don't depend on the machine.
#[test]
fn home_does_not_read_history_that_is_not_about_status() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let steps = |edits: i64| {
        let pool = crate::db::open_memory().unwrap();
        let conn = pool.write().unwrap();
        let pid = project(&conn, "BIG");
        let id = issue(&conn, pid, "Edited", Priority::None, 5);
        set_status(&conn, id, "done");
        conn.execute(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?3)
             INSERT INTO audit_log(transport, entity_type, entity_id, project_id, action, field)
             SELECT 'web', 'issue', ?1, ?2, 'update', 'description' FROM n",
            params![id, pid, edits],
        )
        .unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let seen = count.clone();
        conn.progress_handler(
            1,
            Some(move || {
                seen.fetch_add(1, Ordering::Relaxed);
                false
            }),
        )
        .unwrap();
        overview(&conn, &input(now())).unwrap();
        conn.progress_handler(0, None::<fn() -> bool>).unwrap();
        count.load(Ordering::Relaxed)
    };
    let (few, many) = (steps(20), steps(3_000));
    assert!(
        many < few * 2,
        "{few} steps with 20 edits, {many} with 3,000"
    );
}

#[test]
fn timestamps_parse_the_same_with_and_without_the_short_path() {
    for ts in [
        "2026-12-18 12:34:56",
        "2026-12-18T12:34:56.789Z",
        "2024-02-29 00:00:00",
        "2026-02-29 00:00:00",
        "2026-12-18 24:00:00",
        "2026-12-18 12:34:60",
        "2026-12-18 1:34:56",
        "2026-12-1x 12:34:56",
        "+026-12-18 12:34:56",
        "2026-12-18",
        "",
    ] {
        let head = ts.get(..19).unwrap_or(ts).replace('T', " ");
        let slow = NaiveDateTime::parse_from_str(&head, "%Y-%m-%d %H:%M:%S").ok();
        assert_eq!(parse_ts(ts), slow, "{ts:?}");
    }
}

#[test]
fn a_since_that_is_not_a_timestamp_is_rejected() {
    let pool = crate::db::open_memory().unwrap();
    let conn = pool.write().unwrap();
    let err = overview(
        &conn,
        &OverviewInput {
            since: Some("yesterday"),
            ..input(now())
        },
    )
    .unwrap_err();
    assert!(matches!(err, LificError::BadRequest(_)), "{err:?}");
}

#[test]
fn local_days_follow_the_callers_offset() {
    let pool = crate::db::open_memory().unwrap();
    let conn = pool.write().unwrap();
    let at = NaiveDate::from_ymd_opt(2026, 10, 9)
        .unwrap()
        .and_hms_opt(2, 0, 0)
        .unwrap();
    let out = overview(
        &conn,
        &OverviewInput {
            tz_minutes: -300,
            ..input(at)
        },
    )
    .unwrap();
    assert_eq!(out.open_trend.last().unwrap().date, "2026-10-08");
    assert_eq!(out.my_done.last().unwrap().date, "2026-10-08");
}
