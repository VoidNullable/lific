//! Migration 086: a save finds its row in the search index through MATCH. A
//! row it missed would leave the old text searchable, so these compare the
//! index with the records after every way they change.

use rusqlite::{Connection, params};

use super::comments::{self, CommentParent};
use super::*;
use crate::db::models::*;

/// Every live record has one index row with its current text and project, and
/// nothing else is in the index. `integrity-check` compares the full-text side
/// with the rows it was built from.
pub(crate) fn assert_index_matches(conn: &Connection) {
    let mut stmt = conn
        .prepare(
            "WITH expected(kind, id, title, body, project) AS (
                 SELECT 'issue', id, title, description, project_id
                   FROM issues WHERE deleted_at IS NULL
                 UNION ALL
                 SELECT 'page', id, title, content, project_id
                   FROM pages WHERE deleted_at IS NULL
                 UNION ALL
                 SELECT 'comment', c.id, '', c.content, COALESCE(i.project_id, p.project_id)
                   FROM comments c
                   LEFT JOIN issues i ON i.id = c.issue_id
                   LEFT JOIN pages p ON p.id = c.page_id
                  WHERE c.deleted_at IS NULL
             ), indexed AS (
                 SELECT entity_type, entity_id, title, body, project_id FROM search_index
             )
             SELECT 'missing', kind, id FROM (SELECT * FROM expected EXCEPT SELECT * FROM indexed)
             UNION ALL
             SELECT 'stale', entity_type, entity_id
               FROM (SELECT * FROM indexed EXCEPT SELECT * FROM expected)
             UNION ALL
             SELECT 'twice', entity_type, entity_id FROM indexed
              GROUP BY entity_type, entity_id HAVING COUNT(*) > 1",
        )
        .unwrap();
    let wrong: Vec<(String, String, i64)> = stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(wrong.is_empty(), "{wrong:?}");
    conn.execute(
        "INSERT INTO search_index(search_index) VALUES('integrity-check')",
        [],
    )
    .expect("search_index integrity");
}

fn project(conn: &Connection, identifier: &str) -> i64 {
    create_project(
        conn,
        &CreateProject {
            name: format!("Project {identifier}"),
            identifier: identifier.into(),
            ..Default::default()
        },
    )
    .unwrap()
    .id
}

fn user(conn: &Connection) -> i64 {
    conn.execute(
        "INSERT INTO users (username, email, password_hash) VALUES ('writer', 'w@test', 'x')",
        [],
    )
    .unwrap();
    conn.last_insert_rowid()
}

fn issue(conn: &Connection, project_id: i64, title: &str) -> i64 {
    create_issue(
        conn,
        &CreateIssue {
            project_id,
            title: title.into(),
            description: format!("{title} body"),
            ..Default::default()
        },
    )
    .unwrap()
    .id
}

fn page(conn: &Connection, project_id: Option<i64>, title: &str) -> i64 {
    create_page(
        conn,
        &CreatePage {
            project_id,
            title: title.into(),
            content: format!("{title} content"),
            ..Default::default()
        },
    )
    .unwrap()
    .id
}

fn retitle(conn: &Connection, table: &str, id: i64, text: &str) {
    match table {
        "issues" => {
            let change = UpdateIssue {
                title: Some(text.into()),
                ..Default::default()
            };
            update_issue(conn, id, &change).unwrap();
        }
        "pages" => {
            let change = UpdatePage {
                title: Some(text.into()),
                ..Default::default()
            };
            update_page(conn, id, &change).unwrap();
        }
        _ => {
            comments::update_comment(conn, id, text).unwrap();
        }
    }
}

/// Ids are matched as text, so each length is tried, next to ids that start,
/// end or continue the same way, and the same id in all three tables.
#[test]
fn a_record_is_found_whatever_its_id() {
    let pool = crate::db::open_memory().unwrap();
    let conn = pool.write().unwrap();
    let (project, writer) = (project(&conn, "IDS"), user(&conn));
    let mut ids: Vec<i64> = vec![0, i64::MAX - 1];
    for length in 1..=18_u32 {
        let first = 10_i64.pow(length - 1);
        ids.extend([first, first + 1, first * 9 + first / 2, first * 10 - 1]);
    }
    ids.sort_unstable();
    ids.dedup();
    for (n, id) in ids.iter().enumerate() {
        // The words the lookup is made of, and the ids, are text here too.
        let text = format!("entity_id issue page comment {}", ids[(n + 1) % ids.len()]);
        conn.execute(
            "INSERT INTO issues (id, project_id, sequence, title) VALUES (?1, ?2, ?3, ?4)",
            params![id, project, n as i64 + 1, text],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO pages (id, project_id, sequence, title) VALUES (?1, ?2, ?3, ?4)",
            params![id, project, n as i64 + 1, text],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO comments (id, issue_id, user_id, content) VALUES (?1, ?1, ?2, ?3)",
            params![id, writer, text],
        )
        .unwrap();
    }
    for id in &ids {
        for table in ["issues", "pages", "comments"] {
            retitle(&conn, table, *id, &format!("changed {table} {id}"));
        }
    }
    assert_index_matches(&conn);
    for table in ["comments", "issues", "pages"] {
        for id in ids.iter().step_by(2) {
            conn.execute(&format!("DELETE FROM {table} WHERE id = ?1"), [id])
                .unwrap();
        }
    }
    assert_index_matches(&conn);
}

/// A long, mixed series, checked as it goes: edits, trash and restore of a
/// record and of what hangs off it, moves, renamed projects, deleted projects.
#[test]
fn the_index_follows_a_mixed_series_of_changes() {
    let pool = crate::db::open_memory().unwrap();
    let conn = pool.write().unwrap();
    let writer = user(&conn);
    let projects = [project(&conn, "ONE"), project(&conn, "TWO")];
    let doomed = project(&conn, "END");
    let mut issues: Vec<i64> = Vec::new();
    let mut pages: Vec<i64> = Vec::new();
    let mut notes: Vec<i64> = Vec::new();
    for n in 0..12 {
        issues.push(issue(&conn, projects[n % 2], &format!("issue {n}")));
        let home = [Some(projects[0]), None, Some(projects[1])][n % 3];
        pages.push(page(&conn, home, &format!("page {n}")));
        for parent in [
            CommentParent::Issue(issues[n]),
            CommentParent::Page(pages[n]),
        ] {
            let text = format!("comment on {n}");
            notes.push(
                comments::create_comment(&conn, parent, writer, &text)
                    .unwrap()
                    .id,
            );
        }
    }
    let on_doomed = issue(&conn, doomed, "goes with its project");
    comments::create_comment(&conn, CommentParent::Issue(on_doomed), writer, "too").unwrap();
    assert_index_matches(&conn);

    // A fixed sequence, so a failure names a step that can be run again.
    let mut state = 0x2545_f491_u32;
    let mut pick = |from: usize| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as usize % from
    };
    for step in 0..600 {
        let (issue, page, note) = (
            issues[pick(issues.len())],
            pages[pick(pages.len())],
            notes[pick(notes.len())],
        );
        let text = format!("step {step}");
        // Refusals (an edit of something in the trash) are part of the series.
        match pick(11) {
            0 | 1 => {
                let change = UpdateIssue {
                    description: Some(text),
                    status: Some(Status::ALL[pick(5)]),
                    ..Default::default()
                };
                let _ = update_issue(&conn, issue, &change);
            }
            2 => {
                let change = UpdatePage {
                    content: Some(text),
                    ..Default::default()
                };
                let _ = update_page(&conn, page, &change);
            }
            3 => {
                let _ = comments::update_comment(&conn, note, &text);
            }
            4 => {
                let _ = delete_issue(&conn, issue);
            }
            5 => {
                let _ = restore_issue(&conn, issue);
            }
            6 => {
                let _ = delete_page(&conn, page);
            }
            7 => {
                let _ = restore_page(&conn, page);
            }
            8 => {
                let _ = comments::delete_comment(&conn, note);
            }
            9 => {
                let target = projects[pick(2)];
                let _ =
                    issue_move::move_issue(&conn, issue, target, &issue_move::MoveIssue::default());
            }
            _ => {
                let change = UpdateProject {
                    identifier: Some(format!("P{}", step % 100)),
                    name: Some(text),
                    ..Default::default()
                };
                update_project(&conn, projects[pick(2)], &change).unwrap();
            }
        }
        if step % 20 == 0 {
            assert_index_matches(&conn);
        }
    }
    trash::purge_tombstones(&conn, 0).unwrap();
    delete_project(&conn, doomed).unwrap();
    assert_index_matches(&conn);
}

/// Rows a 3.1.1 or schema 85 database already holds are found like new ones,
/// and the upgrade itself changes no row.
#[test]
fn rows_indexed_before_the_upgrade_are_found_after_it() {
    let conn = Connection::open_in_memory().unwrap();
    crate::db::migrate::apply_up_to(&conn, 86);
    let writer = user(&conn);
    let home = project(&conn, "OLD");
    let issues: Vec<i64> = (0..30)
        .map(|n| issue(&conn, home, &format!("old {n}")))
        .collect();
    let old_page = page(&conn, None, "old page");
    let note = comments::create_comment(&conn, CommentParent::Page(old_page), writer, "old note")
        .unwrap()
        .id;
    delete_issue(&conn, issues[3]).unwrap();
    let rows = |conn: &Connection| -> Vec<(i64, String, i64)> {
        conn.prepare("SELECT rowid, entity_type, entity_id FROM search_index ORDER BY rowid")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let before = rows(&conn);
    crate::db::migrate::run(&conn).unwrap();
    assert_eq!(rows(&conn), before);
    assert_index_matches(&conn);

    for id in issues.iter().filter(|id| **id != issues[3]) {
        retitle(&conn, "issues", *id, &format!("new {id}"));
    }
    retitle(&conn, "pages", old_page, "new page");
    retitle(&conn, "comments", note, "new note");
    restore_issue(&conn, issues[3]).unwrap();
    assert_index_matches(&conn);
}

/// An index that lost its entries while the table kept its rows. MATCH finds
/// nothing there, and the old text must still go.
#[test]
fn a_row_the_index_has_lost_is_still_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lost.db");
    let (issue, page, note) = {
        let pool = crate::db::open(&path).unwrap();
        let conn = pool.write().unwrap();
        let (writer, home) = (user(&conn), project(&conn, "LST"));
        let issue = issue(&conn, home, "lost issue");
        let page = page(&conn, Some(home), "lost page");
        let parent = CommentParent::Issue(issue);
        let note = comments::create_comment(&conn, parent, writer, "lost note").unwrap();
        conn.execute_batch(
            "CREATE VIRTUAL TABLE blank USING fts5(
                 title, body, entity_type, entity_id, project_id, tokenize='porter unicode61');
             -- Record 1 holds the table's totals, which are still right.
             DELETE FROM search_index_data WHERE id != 1;
             INSERT INTO search_index_data SELECT * FROM blank_data WHERE id != 1;
             DELETE FROM search_index_idx;
             INSERT INTO search_index_idx SELECT * FROM blank_idx;
             DROP TABLE blank;",
        )
        .unwrap();
        (issue, page, note.id)
    };
    let pool = crate::db::open(&path).unwrap();
    let conn = pool.write().unwrap();
    let count = |sql: &str| conn.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap();
    assert_eq!(
        count("SELECT COUNT(*) FROM search_index WHERE search_index MATCH 'lost'"),
        0
    );
    retitle(&conn, "issues", issue, "kept issue");
    retitle(&conn, "pages", page, "kept page");
    retitle(&conn, "comments", note, "kept note");
    assert_eq!(count("SELECT COUNT(*) FROM search_index"), 3);
    assert_eq!(
        count("SELECT COUNT(*) FROM search_index WHERE search_index MATCH 'title : kept'"),
        2
    );
    delete_issue(&conn, issue).unwrap();
    delete_page(&conn, page).unwrap();
    assert_eq!(count("SELECT COUNT(*) FROM search_index"), 0);
}

/// The point of the migration: a save, a move to the trash and a restore cost
/// the same however much is stored. Counted in SQLite's own steps, which don't depend on the machine.
#[test]
fn a_save_does_not_read_the_rest_of_the_index() {
    let steps = |documents: usize| {
        let pool = crate::db::open_memory().unwrap();
        let conn = pool.write().unwrap();
        let home = project(&conn, "BIG");
        let edited = issue(&conn, home, "edited");
        conn.execute(
            "WITH RECURSIVE n(i) AS (SELECT 2 UNION ALL SELECT i + 1 FROM n WHERE i < ?2)
             INSERT INTO issues (project_id, sequence, title) SELECT ?1, i, 'filler' FROM n",
            params![home, documents as i64 + 1],
        )
        .unwrap();
        let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = count.clone();
        conn.progress_handler(
            1,
            Some(move || {
                seen.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                false
            }),
        )
        .unwrap();
        update_issue(
            &conn,
            edited,
            &UpdateIssue {
                title: Some("saved".into()),
                ..Default::default()
            },
        )
        .unwrap();
        delete_issue(&conn, edited).unwrap();
        restore_issue(&conn, edited).unwrap();
        conn.progress_handler(0, None::<fn() -> bool>).unwrap();
        count.load(std::sync::atomic::Ordering::Relaxed)
    };
    let (few, many) = (steps(20), steps(3_000));
    assert!(
        many < few * 2,
        "{few} steps with 20 issues, {many} with 3,000"
    );
}
