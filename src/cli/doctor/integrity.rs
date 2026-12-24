//! Whether the database file is damaged, and the one repair Lific can make.
//!
//! SQLite's full `integrity_check` reads every table, its indexes and both
//! search indexes. On a 310 MB database it takes about 0.3 seconds, so there is
//! no reason to settle for a quicker check that finds less.

use std::path::Path;

use rusqlite::{Connection, TransactionBehavior};

use super::{Check, DATABASE_BUSY_TIMEOUT, DatabaseCheckMode, Inspection, Status};
use crate::error::is_damage;

/// The full-text indexes. Each keeps its own copy of the text it indexes, so
/// FTS5 can rebuild it as long as the tables it is stored in can be read.
const SEARCH_INDEXES: [&str; 2] = ["search_index", "attachments_fts"];

/// What is damaged, by table.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Damage {
    /// Search indexes that FTS5 can rebuild.
    search: Vec<String>,
    /// Everything else, including the tables a search index is stored in.
    other: Vec<String>,
}

impl Damage {
    pub(crate) fn is_none(&self) -> bool {
        *self == Self::default()
    }

    /// Every damaged table.
    pub(crate) fn tables(&self) -> impl Iterator<Item = &String> {
        self.other.iter().chain(&self.search)
    }
}

/// What is damaged and which command comes next, in one sentence.
impl std::fmt::Display for Damage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let tables = self.tables().map(String::as_str).collect::<Vec<_>>();
        let (what, next) = if self.other.is_empty() {
            ("search index", "`lific doctor --repair` to rebuild it")
        } else {
            ("database", "`lific doctor` for what to do")
        };
        write!(
            f,
            "the {what} is damaged ({}); run {next}",
            tables.join(", ")
        )
    }
}

/// Check the database at `path`, and rebuild a damaged search index in repair
/// mode. `None` when there is no Lific database to check, which the `database`
/// check already reports.
pub(super) fn check(path: &Path, mode: DatabaseCheckMode) -> Option<Check> {
    if !path.exists() {
        return None;
    }
    let version = match super::inspect_database(path) {
        Ok(Inspection::Lific { version }) => Some(version),
        Ok(Inspection::Busy(reason)) => return Some(unknown(&reason)),
        Err(error) if error.downcast_ref().is_some_and(is_damage) => None,
        Ok(Inspection::NotLific) | Err(_) => return None,
    };
    let damage = super::open_inspection_connection(path, DATABASE_BUSY_TIMEOUT)
        .map_err(|error| error.to_string())
        .and_then(|mut connection| {
            // One transaction, so a running server can't change the file
            // between the first check and the ones that name the tables.
            let snapshot = connection
                .transaction()
                .map_err(|error| error.to_string())?;
            find_damage(&snapshot)
        });
    let damage = match damage {
        Ok(damage) => damage,
        Err(reason) => return Some(unknown(&reason)),
    };
    if damage == Damage::default() {
        return Some(Check::new(
            "integrity",
            Status::Pass,
            "no damage in any table, index or search index",
        ));
    }
    if !damage.other.is_empty() {
        return Some(beyond_repair(damage));
    }
    let latest = crate::db::migrate::latest_version();
    let names = damage.search.join(" and ");
    if version.is_some_and(|version| version > latest) {
        return Some(search_damage(
            &names,
            "This database belongs to a newer Lific: run `lific doctor --repair` with that version.",
        ));
    }
    Some(match mode {
        DatabaseCheckMode::ReadOnly => search_damage(
            &names,
            if version == Some(latest) {
                "Run `lific doctor --repair` to rebuild it."
            } else {
                "Run `lific doctor --repair` to rebuild it. That also applies pending migrations."
            },
        ),
        DatabaseCheckMode::Repair => match rebuild(path, &damage) {
            Ok(()) => Check::new(
                "integrity",
                Status::Pass,
                format!(
                    "rebuilt the damaged search index ({names}); no damage is left in any table, \
                     index or search index"
                ),
            ),
            Err(reason) => search_damage(
                &names,
                &format!("It could not be rebuilt, and nothing was changed: {reason}"),
            ),
        },
    })
}

fn unknown(reason: &str) -> Check {
    Check::new(
        "integrity",
        Status::Warn,
        format!("could not check the database for damage, so it may or may not have any: {reason}"),
    )
}

fn search_damage(names: &str, next: &str) -> Check {
    Check::new(
        "integrity",
        Status::Fail,
        format!(
            "the search index is damaged ({names}), so saving and searching can fail. Your \
             issues, pages, comments and files are not damaged. {next}"
        ),
    )
}

fn beyond_repair(damage: Damage) -> Check {
    Check::new(
        "integrity",
        Status::Fail,
        "the database has damage Lific can't repair, and nothing was changed. Stop Lific, then \
         restore the newest backup with `lific restore <archive> --force`. No backup is written \
         while the database is damaged, but one that an older version wrote may have the damage \
         and won't restore. Without a good one, `lific project-archive export` may still save \
         your projects, and `lific dump --allow-damaged` keeps everything as it is. Damaged:",
    )
    .with_entries(damage.other.into_iter().chain(damage.search).collect())
}

/// What one integrity check says.
enum Finding {
    Sound,
    Damaged,
    /// It stopped on an error that a damaged search index can cause, and that
    /// can have another cause too.
    Stopped(String),
}

/// Every damaged table, or why that can't be told.
pub(crate) fn find_damage(connection: &Connection) -> Result<Damage, String> {
    let mut damage = Damage::default();
    let whole = look_at(connection, None)?;
    if matches!(whole, Finding::Sound) {
        return Ok(damage);
    }
    let tables = connection
        .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name")
        .and_then(|mut statement| {
            statement
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()
        });
    let tables = match tables {
        Ok(tables) => tables,
        Err(error) if is_damage(&error) => {
            damage.other.push("the list of tables".into());
            return Ok(damage);
        }
        Err(error) => return Err(error.to_string()),
    };
    for table in tables {
        let is_search_index = SEARCH_INDEXES.contains(&table.as_str());
        match look_at(connection, Some(&table))? {
            Finding::Sound => {}
            // The same check gets through every other table, so it's the index
            // that stops it.
            Finding::Damaged | Finding::Stopped(_) if is_search_index => damage.search.push(table),
            Finding::Damaged => damage.other.push(table),
            Finding::Stopped(reason) => return Err(reason),
        }
    }
    if damage == Damage::default() {
        if let Finding::Stopped(reason) = whole {
            return Err(reason);
        }
        damage.other.push("pages outside any table".into());
    }
    Ok(damage)
}

/// Check one table, or the whole database. An error that says nothing about
/// damage, such as a lock, ends the search for it.
fn look_at(connection: &Connection, table: Option<&str>) -> Result<Finding, String> {
    use rusqlite::ErrorCode::{OutOfMemory, TooBig, Unknown};

    let sql = match table {
        Some(table) => format!("PRAGMA integrity_check(\"{}\")", table.replace('"', "\"\"")),
        None => "PRAGMA integrity_check(1)".to_string(),
    };
    match connection.query_row(&sql, [], |row| row.get::<_, String>(0)) {
        Ok(finding) if finding == "ok" => Ok(Finding::Sound),
        // FTS5's words for a check that an error stopped, which it names last.
        Ok(finding) if finding.starts_with("unable to validate") => {
            let by_damage = ["out of memory", "SQL logic error", "string or blob too big"]
                .iter()
                .any(|error| finding.ends_with(error));
            if by_damage {
                Ok(Finding::Stopped(finding))
            } else {
                Err(finding)
            }
        }
        Ok(_) => Ok(Finding::Damaged),
        Err(error) if is_damage(&error) => Ok(Finding::Damaged),
        Err(error)
            if matches!(
                error.sqlite_error_code(),
                Some(OutOfMemory | TooBig | Unknown)
            ) =>
        {
            Ok(Finding::Stopped(error.to_string()))
        }
        Err(error) => Err(error.to_string()),
    }
}

/// Rebuild the damaged search indexes in one transaction, which commits only
/// when the whole database then checks out.
fn rebuild(path: &Path, damage: &Damage) -> Result<(), String> {
    let text = |error: rusqlite::Error| error.to_string();
    let mut connection = Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(text)?;
    connection
        .busy_timeout(DATABASE_BUSY_TIMEOUT)
        .map_err(text)?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(text)?;
    for table in &damage.search {
        transaction
            .execute(
                &format!("INSERT INTO {table}({table}) VALUES ('rebuild')"),
                [],
            )
            .map_err(text)?;
    }
    let left = find_damage(&transaction)?;
    if left != Damage::default() {
        return Err("the rebuilt index did not pass the check".into());
    }
    transaction.commit().map_err(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{models::CreateProject, queries};

    /// How each kind of damage is made, and the index it is made in. The bytes
    /// are fixed, because FTS5 answers random ones with different errors.
    const SEARCH_DAMAGE: [(&str, &str, &str); 7] = [
        (
            "every word page overwritten",
            "search_index",
            "UPDATE search_index_data
                SET block = CAST(printf('%.*c', length(block), '!') AS BLOB)
              WHERE id > 10",
        ),
        (
            "one word page overwritten",
            "search_index",
            "UPDATE search_index_data
                SET block = CAST(printf('%.*c', length(block), '!') AS BLOB)
              WHERE id = (SELECT min(id) FROM search_index_data WHERE id > 10)",
        ),
        (
            "one word page lost",
            "search_index",
            "DELETE FROM search_index_data
              WHERE id = (SELECT min(id) FROM search_index_data WHERE id > 10)",
        ),
        // 2,147,483,647 levels, more than FTS5 accepts.
        (
            "structure record with too many levels",
            "search_index",
            "UPDATE search_index_data SET block = x'0000000087ffffff7f01000000' WHERE id = 10",
        ),
        (
            "structure record that asks for too much memory",
            "search_index",
            OUT_OF_MEMORY,
        ),
        (
            "document sizes lost",
            "search_index",
            "DELETE FROM search_index_docsize",
        ),
        (
            "attachment index overwritten",
            "attachments_fts",
            "UPDATE attachments_fts_data SET block = zeroblob(length(block)) WHERE id >= 10",
        ),
    ];

    /// One level of 2,147,483,647 segments. FTS5 asks for 80 GB to hold them, and
    /// SQLite refuses any allocation over 2 GB, on every machine.
    const OUT_OF_MEMORY: &str =
        "UPDATE search_index_data SET block = x'000000000101000087ffffff7f' WHERE id = 10";

    /// A database with enough text for a few index pages, closed again.
    fn database() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lific.db");
        let pool = crate::db::open(&path).unwrap();
        pool.transaction(|conn| {
            let project = queries::create_project(
                conn,
                &CreateProject {
                    name: "Shop".into(),
                    identifier: "SHOP".into(),
                    ..Default::default()
                },
            )?;
            for n in 0..40 {
                conn.execute(
                    "INSERT INTO issues (project_id, sequence, title, description)
                     VALUES (?1, ?2, ?3, ?4)",
                    rusqlite::params![
                        project.id,
                        n + 1,
                        format!("refund {n}"),
                        format!("word{n} ").repeat(50)
                    ],
                )?;
            }
            conn.execute(
                "INSERT INTO attachments_fts (filename, extracted_text, attachment_id)
                 VALUES ('receipt.txt', 'refund receipt', 'a1')",
                [],
            )?;
            Ok(())
        })
        .unwrap();
        drop(pool);
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
            .unwrap();
        (dir, path)
    }

    fn damage_with(path: &Path, sql: &str) {
        assert!(Connection::open(path).unwrap().execute(sql, []).unwrap() > 0);
    }

    /// Overwrite the header of the first page of `name`, a table or an index.
    fn overwrite_page(path: &Path, name: &str) {
        use std::io::{Seek, SeekFrom, Write};
        let conn = Connection::open(path).unwrap();
        let offset: u64 = conn
            .query_row(
                "SELECT (rootpage - 1) * (SELECT page_size FROM pragma_page_size)
                   FROM sqlite_schema WHERE name = ?1",
                [name],
                |row| row.get(0),
            )
            .unwrap();
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
            .unwrap();
        drop(conn);
        let mut file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        file.seek(SeekFrom::Start(offset)).unwrap();
        file.write_all(&[0xff; 8]).unwrap();
    }

    fn saves(path: &Path) -> bool {
        let conn = Connection::open(path).unwrap();
        (1..=40).all(|id| {
            conn.execute(
                "UPDATE issues SET title = title || ' again' WHERE id = ?1",
                [id],
            )
            .is_ok()
        })
    }

    fn issues(path: &Path) -> Vec<(i64, String, String)> {
        let conn = Connection::open(path).unwrap();
        let mut statement = conn
            .prepare("SELECT id, title, description FROM issues ORDER BY id")
            .unwrap();
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn a_healthy_database_passes_and_repair_leaves_it_alone() {
        let (_dir, path) = database();
        let before = std::fs::read(&path).unwrap();
        for mode in [DatabaseCheckMode::ReadOnly, DatabaseCheckMode::Repair] {
            let check = check(&path, mode).unwrap();
            assert_eq!(check.status, Status::Pass, "{}", check.detail);
            assert!(!check.detail.contains("rebuilt"), "{}", check.detail);
        }
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn every_kind_of_search_damage_is_named_and_repaired_only_on_request() {
        for (kind, index, sql) in SEARCH_DAMAGE {
            let (_dir, path) = database();
            damage_with(&path, sql);
            let before = issues(&path);

            let found = check(&path, DatabaseCheckMode::ReadOnly).unwrap();
            assert_eq!(found.status, Status::Fail, "{kind}: {}", found.detail);
            for words in [index, "are not damaged", "lific doctor --repair"] {
                assert!(found.detail.contains(words), "{kind}: {}", found.detail);
            }
            let again = check(&path, DatabaseCheckMode::ReadOnly).unwrap();
            assert_eq!(again.status, Status::Fail, "{kind}: doctor changed it");

            let repaired = check(&path, DatabaseCheckMode::Repair).unwrap();
            assert_eq!(repaired.status, Status::Pass, "{kind}: {}", repaired.detail);
            assert!(
                repaired.detail.contains("rebuilt") && repaired.detail.contains(index),
                "{kind}: {}",
                repaired.detail
            );
            let after = check(&path, DatabaseCheckMode::ReadOnly).unwrap();
            assert_eq!(after.status, Status::Pass, "{kind}: {}", after.detail);
            assert_eq!(issues(&path), before, "{kind}");
            assert!(saves(&path), "{kind}");
        }
    }

    #[test]
    fn a_save_that_runs_out_of_memory_on_the_index_points_to_doctor() {
        let (_dir, path) = database();
        damage_with(&path, OUT_OF_MEMORY);
        let error = Connection::open(&path)
            .unwrap()
            .execute("UPDATE issues SET title = 'refund' WHERE id = 1", [])
            .expect_err("the index is damaged");
        assert_eq!(
            error.sqlite_error_code(),
            Some(rusqlite::ErrorCode::OutOfMemory)
        );
        assert_eq!(
            crate::error::report_database_error(&error),
            crate::error::MAYBE_DAMAGED_DATABASE
        );
    }

    #[test]
    fn damage_outside_the_search_index_is_reported_and_never_touched() {
        for (page, named) in [
            ("issues", "issues"),
            ("idx_folders_project", "folders"),
            ("search_index_data", "search_index_data"),
            ("search_index_content", "search_index_content"),
        ] {
            let (_dir, path) = database();
            overwrite_page(&path, page);
            let before = std::fs::read(&path).unwrap();
            for mode in [DatabaseCheckMode::ReadOnly, DatabaseCheckMode::Repair] {
                let check = check(&path, mode).unwrap();
                assert_eq!(check.status, Status::Fail, "{page}: {}", check.detail);
                assert!(check.detail.contains("lific restore"), "{}", check.detail);
                assert!(!check.detail.contains("--repair"), "{}", check.detail);
                assert!(
                    check.entries.contains(&named.to_string()),
                    "{page}: {:?}",
                    check.entries
                );
            }
            assert_eq!(std::fs::read(&path).unwrap(), before, "{page}");
        }
    }

    #[test]
    fn repair_leaves_the_search_index_alone_when_a_table_is_damaged_too() {
        let (_dir, path) = database();
        damage_with(&path, SEARCH_DAMAGE[0].2);
        overwrite_page(&path, "idx_folders_project");
        let before = std::fs::read(&path).unwrap();

        let checks = super::super::check_database_and_integrity(&path, DatabaseCheckMode::Repair);

        assert!(checks[0].detail.contains("no migrations run"));
        assert_eq!(checks[1].status, Status::Fail);
        assert_eq!(checks[1].entries, ["folders", "search_index"]);
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn a_locked_database_is_reported_as_not_checked() {
        let (_dir, path) = database();
        damage_with(&path, SEARCH_DAMAGE[0].2);

        // Out of WAL, an exclusive lock keeps readers out as well.
        let holder = Connection::open(&path).unwrap();
        holder
            .execute_batch("PRAGMA journal_mode = DELETE; BEGIN EXCLUSIVE")
            .unwrap();
        let check_locked = check(&path, DatabaseCheckMode::Repair).unwrap();
        assert_eq!(check_locked.status, Status::Warn, "{}", check_locked.detail);
        assert!(check_locked.detail.contains("could not check"));
        holder.execute_batch("ROLLBACK").unwrap();

        // In WAL a writer doesn't stop the check, but it does stop the repair.
        holder
            .execute_batch("PRAGMA journal_mode = WAL; BEGIN IMMEDIATE")
            .unwrap();
        let refused = check(&path, DatabaseCheckMode::Repair).unwrap();
        assert_eq!(refused.status, Status::Fail, "{}", refused.detail);
        assert!(refused.detail.contains("nothing was changed"));
        assert!(refused.detail.contains("locked"), "{}", refused.detail);
        holder.execute_batch("ROLLBACK").unwrap();
        assert_eq!(
            check(&path, DatabaseCheckMode::Repair).unwrap().status,
            Status::Pass
        );
    }

    #[test]
    fn a_newer_database_is_checked_but_left_to_its_own_version() {
        let (_dir, path) = database();
        damage_with(&path, SEARCH_DAMAGE[0].2);
        damage_with(&path, "UPDATE _migrations SET version = version + 1000");

        let refused = check(&path, DatabaseCheckMode::Repair).unwrap();
        assert_eq!(refused.status, Status::Fail);
        assert!(refused.detail.contains("newer Lific"), "{}", refused.detail);
        assert_eq!(
            check(&path, DatabaseCheckMode::ReadOnly).unwrap().status,
            Status::Fail
        );
    }

    #[test]
    fn an_unfinished_rebuild_leaves_the_old_index() {
        let (_dir, path) = database();
        damage_with(&path, SEARCH_DAMAGE[0].2);
        let mut connection = Connection::open(&path).unwrap();
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .unwrap();
        transaction
            .execute(
                "INSERT INTO search_index(search_index) VALUES ('rebuild')",
                [],
            )
            .unwrap();
        assert_eq!(find_damage(&transaction).unwrap(), Damage::default());
        drop(transaction);
        assert_eq!(find_damage(&connection).unwrap().search, ["search_index"]);
    }
}
