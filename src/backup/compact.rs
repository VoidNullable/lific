//! Give a database's empty space back to the disk.
//!
//! SQLite keeps the pages that deleted rows leave behind and reuses them
//! later, but the file never gets smaller. When a large part of it is empty,
//! this writes the live pages out again and drops the rest.
//!
//! `VACUUM` does that too, but it holds the write lock from start to finish.
//! Here the slow half runs beside everyone else: `VACUUM INTO` writes a
//! compact copy from a read snapshot. Only then is the write lock taken, to
//! check that nothing was committed since that snapshot and to copy the
//! compact pages over the live ones with SQLite's backup API. That is one
//! ordinary transaction in the write-ahead log. Readers keep the snapshot
//! they have, other processes see one more commit, and a crash at any point
//! leaves either the old pages or the new ones.
//!
//! `VACUUM` may renumber rows of a table without an `INTEGER PRIMARY KEY`, so
//! nothing may store such a rowid. The full-text tables hold their own text
//! and don't refer to another table's rows; a test below keeps it that way.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use rusqlite::backup::{Backup, StepResult};
use rusqlite::{Connection, OpenFlags};
use tracing::{info, warn};

use super::try_schedule_lock;
use crate::error::LificError;

/// Less empty space than this is not worth a rewrite.
const MIN_FREE_BYTES: u64 = 16 * 1024 * 1024;

/// The empty part of the file has to be at least one in this many pages.
const MIN_FREE_SHARE: u64 = 4;

/// The longest the write lock may be held. Every process waits five seconds
/// for that lock before it reports an error.
const MAX_HOLD: Duration = Duration::from_secs(2);

/// A disk too slow for that made writers wait for nothing, so don't try again
/// for a day.
const TOO_SLOW_PAUSE: Duration = Duration::from_secs(24 * 60 * 60);

/// Pages copied between two looks at the clock: 4 MB at the usual size.
const STEP_PAGES: i32 = 1024;

/// How often to start over when somebody wrote during the slow half.
const ATTEMPTS: u32 = 5;

/// How long to wait before starting over.
const RETRY_DELAY: Duration = Duration::from_secs(1);

/// How often to try to empty the write-ahead log, a second apart, while a
/// long read holds on to it.
const CHECKPOINT_ATTEMPTS: u32 = 10;

/// A write-ahead log this large is a leftover: SQLite starts copying it back
/// at 4 MB but never shrinks the file itself.
const LARGE_WAL_BYTES: u64 = 32 * 1024 * 1024;

/// What one run did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outcome {
    /// Too little of the file is empty.
    Unneeded,
    /// Another process is doing it.
    Busy,
    /// The copy and the log would leave too little room on the disk.
    NoSpace,
    /// Somebody wrote during every attempt.
    Changed,
    /// The write lock would have been held too long.
    TooSlow,
    /// Done, with the write lock held this long.
    Shrunk(Duration),
}

/// Shrink the database if enough of it is empty, and log what happened.
pub(super) fn run(db_path: &Path) {
    static TOO_SLOW_AT: Mutex<Option<Instant>> = Mutex::new(None);
    let mut too_slow_at = TOO_SLOW_AT.lock().unwrap_or_else(PoisonError::into_inner);
    if too_slow_at.is_some_and(|at| at.elapsed() < TOO_SLOW_PAUSE) {
        return;
    }
    let started = Instant::now();
    let size = |path: &Path| std::fs::metadata(path).map_or(0, |m| m.len());
    let before = size(db_path);
    match shrink(db_path, &mut || {}) {
        Ok(Outcome::Shrunk(held)) => {
            let after = size(db_path);
            // A read that is still running can keep the file as long as it
            // was, and on Windows any connection that maps it does. A later
            // checkpoint without one cuts it, or new data fills the rest.
            let done = if after < before {
                "gave the database's empty space back to the disk"
            } else {
                "the database needs less space now, but an open connection keeps its file as large as it was"
            };
            info!(
                before_kb = before / 1024,
                after_kb = after / 1024,
                seconds = started.elapsed().as_secs_f32(),
                writes_waited_ms = held.as_millis(),
                "{done}"
            );
        }
        Ok(Outcome::Unneeded | Outcome::Busy) => {}
        Ok(outcome) => {
            info!(reason = ?outcome, "the database has empty space but was not made smaller");
            *too_slow_at = (outcome == Outcome::TooSlow).then(Instant::now);
        }
        // The database is as it was: everything happens in a copy or in one
        // transaction.
        Err(e) => warn!(error = %e, "could not make the database smaller"),
    }
}

/// `before_swap` runs between the slow half and the write lock; tests use it
/// to write at the worst moment.
fn shrink(db_path: &Path, before_swap: &mut dyn FnMut()) -> Result<Outcome, LificError> {
    let db_path = &crate::dump::resolve_parent_dir(db_path)
        .map_err(|e| LificError::Internal(format!("resolve database directory: {e}")))?;
    let mut live = open(db_path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    let journal: String = live.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
    let copy_path = beside(db_path, "compact.db");
    let wal_bytes = std::fs::metadata(with_suffix(db_path, "-wal")).map_or(0, |m| m.len());
    let live_bytes = bytes_worth_keeping(&live)?;
    if journal != "wal"
        || (live_bytes.is_none() && !copy_path.exists() && wal_bytes < LARGE_WAL_BYTES)
    {
        return Ok(Outcome::Unneeded);
    }

    let Some(_lock) = try_schedule_lock(&beside(db_path, "compact.lock"))
        .map_err(|e| LificError::Internal(format!("open compact lock: {e}")))?
    else {
        return Ok(Outcome::Busy);
    };
    // Whatever a run that was killed left behind.
    remove_copy(&copy_path)?;
    if wal_bytes >= LARGE_WAL_BYTES {
        empty_wal(&live, 1)?;
    }
    let Some(live_bytes) = live_bytes else {
        return Ok(Outcome::Unneeded);
    };

    for attempt in 0..ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(RETRY_DELAY);
        }
        // The copy and the log each grow to the size of the live pages, until
        // the log is copied back. Leave that much again for everyone else.
        let dir = db_path.parent().unwrap_or_else(|| Path::new("."));
        let available = fs2::available_space(dir)
            .map_err(|e| LificError::Internal(format!("read free disk space: {e}")))?;
        if available < live_bytes.saturating_mul(3) {
            return Ok(Outcome::NoSpace);
        }
        let source = open(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let version = data_version(&source)?;
        let copy = write_copy(&source, &copy_path)?;
        before_swap();
        let swapped = swap(&copy.connection, &mut live, &source, version);
        drop(copy);
        drop(source);
        match swapped {
            Ok(Outcome::Shrunk(held)) => {
                empty_wal(&live, CHECKPOINT_ATTEMPTS)?;
                return Ok(Outcome::Shrunk(held));
            }
            Ok(Outcome::Changed) => {}
            stopped => {
                // Rolled back halfway. The pages it wrote mean nothing now,
                // but on a full disk their space is wanted back.
                let _ = empty_wal(&live, 1);
                return stopped;
            }
        }
    }
    Ok(Outcome::Changed)
}

/// The bytes a compact file would have, or `None` when too little is empty.
fn bytes_worth_keeping(conn: &Connection) -> Result<Option<u64>, LificError> {
    let pragma = |name: &str| conn.query_row(&format!("PRAGMA {name}"), [], |r| r.get::<_, i64>(0));
    let page = pragma("page_size")?.unsigned_abs();
    let pages = pragma("page_count")?.unsigned_abs();
    let free = pragma("freelist_count")?.unsigned_abs();
    let worth_it = free * page >= MIN_FREE_BYTES && free * MIN_FREE_SHARE >= pages;
    Ok(worth_it.then(|| pages.saturating_sub(free) * page))
}

/// Changes whenever another connection commits.
fn data_version(conn: &Connection) -> Result<i64, LificError> {
    Ok(conn.query_row("PRAGMA data_version", [], |r| r.get(0))?)
}

/// The compact copy. Its file is removed on drop, after the connection closes.
struct Copy {
    connection: Connection,
    _file: CopyFile,
}

struct CopyFile(PathBuf);

impl Drop for CopyFile {
    fn drop(&mut self) {
        let _ = remove_copy(&self.0);
    }
}

/// Write a compact copy of what `source` sees to `path` and check it.
fn write_copy(source: &Connection, path: &Path) -> Result<Copy, LificError> {
    // Created here, exclusively and owner-only, because it holds the whole
    // database. SQLite accepts an empty file as the target.
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    options
        .open(path)
        .map_err(|e| LificError::Internal(format!("create compact copy: {e}")))?;
    let file = CopyFile(path.to_path_buf());
    let target = path.to_str().ok_or_else(|| {
        LificError::Internal("the data directory's name is not valid UTF-8".into())
    })?;
    // The copy is thrown away after a crash, so it needs no fsync.
    source.execute_batch("PRAGMA synchronous = OFF")?;
    source.execute("VACUUM INTO ?1", [target])?;
    let connection = open(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let check: String = connection.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
    if check != "ok" {
        return Err(LificError::Internal(format!(
            "the compact copy is damaged: {check}"
        )));
    }
    Ok(Copy {
        connection,
        _file: file,
    })
}

/// Replace the live pages with the copy's in one transaction, unless `source`
/// sees a commit since `version`.
fn swap(
    copy: &Connection,
    live: &mut Connection,
    source: &Connection,
    version: i64,
) -> Result<Outcome, LificError> {
    let backup = Backup::new(copy, live)?;
    // The first step takes the write lock. Dropping `backup` before the last
    // one rolls everything back.
    let waiting = Instant::now();
    while let StepResult::Busy | StepResult::Locked = backup.step(1)? {
        if waiting.elapsed() > MAX_HOLD {
            return Ok(Outcome::Changed);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let held = Instant::now();
    if data_version(source)? != version {
        return Ok(Outcome::Changed);
    }
    loop {
        // The backup API leaves the message empty; the code says what happened.
        let step = backup.step(STEP_PAGES).map_err(|e| {
            LificError::Internal(format!("write compact pages: {:?}", e.sqlite_error_code()))
        })?;
        match step {
            StepResult::Done => return Ok(Outcome::Shrunk(held.elapsed())),
            _ if held.elapsed() > MAX_HOLD => return Ok(Outcome::TooSlow),
            _ => {}
        }
    }
}

/// Copy the write-ahead log back into the database and truncate both files.
///
/// The passive checkpoint does the bulk without blocking anyone. A long read
/// can keep it from finishing; then this tries again for a while and leaves
/// the rest to SQLite's own checkpoints and the next run.
fn empty_wal(live: &Connection, attempts: u32) -> Result<(), LificError> {
    // Truncating takes the write lock and waits for readers this long.
    live.busy_timeout(Duration::from_millis(100))?;
    let mut copied = false;
    for attempt in 0..attempts {
        if attempt > 0 {
            std::thread::sleep(Duration::from_secs(1));
        }
        if !copied {
            copied = live.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |r| {
                Ok(r.get::<_, i64>(0)? == 0 && r.get::<_, i64>(1)? == r.get::<_, i64>(2)?)
            })?;
        }
        if copied
            && live.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
                r.get::<_, i64>(0)
            })? == 0
        {
            return Ok(());
        }
    }
    Ok(())
}

fn open(path: &Path, mode: OpenFlags) -> Result<Connection, LificError> {
    let conn = Connection::open_with_flags(path, mode | OpenFlags::SQLITE_OPEN_NOFOLLOW)?;
    conn.execute_batch("PRAGMA synchronous = NORMAL")?;
    conn.busy_timeout(Duration::from_millis(100))?;
    Ok(conn)
}

/// A hidden file beside the database, named after it.
fn beside(db_path: &Path, what: &str) -> PathBuf {
    db_path.with_file_name(format!(".{}.{what}", super::db_stem(db_path)))
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

fn remove_copy(path: &Path) -> Result<(), LificError> {
    for path in [path.to_path_buf(), with_suffix(path, "-journal")] {
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(LificError::Internal(format!("remove compact copy: {e}")));
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A migrated database whose file is mostly empty: 1,000 audit rows stay
    /// and 24 MB of deleted ones don't.
    fn mostly_empty() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("lific.db");
        drop(crate::db::open(&path).unwrap());
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE kept (name TEXT PRIMARY KEY, body TEXT);
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 7000)
             INSERT INTO kept SELECT 'row ' || i, hex(randomblob(2000)) FROM n;
             DELETE FROM kept WHERE rowid > 1000;
             INSERT INTO search_index (title, body, entity_type, entity_id, project_id)
             VALUES ('compact', 'searchable afterwards', 'issue', 1, 1);
             PRAGMA wal_checkpoint(TRUNCATE);",
        )
        .unwrap();
        (tmp, path)
    }

    fn shrunk(outcome: Result<Outcome, LificError>) -> bool {
        matches!(outcome.unwrap(), Outcome::Shrunk(_))
    }

    fn file_len(path: &Path) -> u64 {
        std::fs::metadata(path).unwrap().len()
    }

    fn contents(conn: &Connection) -> (i64, i64, String) {
        let one = |sql: &str| conn.query_row(sql, [], |r| r.get(0)).unwrap();
        let fingerprint = conn
            .query_row(
                "SELECT group_concat(name || length(body) || substr(body, 1, 8))
                 FROM (SELECT * FROM kept ORDER BY name)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        (
            one("SELECT count(*) FROM kept"),
            one("SELECT count(*) FROM sqlite_schema"),
            fingerprint,
        )
    }

    fn assert_sound(path: &Path) {
        let conn = Connection::open(path).unwrap();
        let check: String = conn
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .unwrap();
        assert_eq!(check, "ok");
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
        let found: i64 = conn
            .query_row(
                "SELECT count(*) FROM search_index WHERE search_index MATCH 'searchable'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(found, 1);
        let dir = path.parent().unwrap();
        assert!(!dir.join(".lific.compact.db").exists(), "the copy is gone");
    }

    #[test]
    fn a_mostly_empty_database_shrinks_under_open_connections() {
        let (_tmp, path) = mostly_empty();
        let pool = crate::db::open(&path).unwrap();
        let before = contents(&pool.read().unwrap());
        let len = file_len(&path);

        assert!(shrunk(shrink(&path, &mut || {})));

        // Windows can't shorten a file that a connection has mapped.
        if !cfg!(windows) {
            assert!(file_len(&path) < len / 2, "{} of {len}", file_len(&path));
        }
        assert_eq!(file_len(&with_suffix(&path, "-wal")), 0);
        assert_eq!(contents(&pool.read().unwrap()), before);
        pool.write()
            .unwrap()
            .execute("INSERT INTO kept VALUES ('after', '')", [])
            .unwrap();
        assert_eq!(contents(&pool.read().unwrap()).0, before.0 + 1);
        assert_sound(&path);
        assert_eq!(shrink(&path, &mut || {}).unwrap(), Outcome::Unneeded);
        drop(pool);
        Connection::open(&path)
            .unwrap()
            .execute("INSERT INTO kept VALUES ('last', '')", [])
            .unwrap();
        assert!(file_len(&path) < len / 2, "{} of {len}", file_len(&path));
        assert_sound(&path);
    }

    #[test]
    fn a_database_without_much_empty_space_is_left_alone() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("lific.db");
        drop(crate::db::open(&path).unwrap());
        assert_eq!(shrink(&path, &mut || {}).unwrap(), Outcome::Unneeded);
        assert!(!tmp.path().join(".lific.compact.lock").exists());
    }

    #[test]
    fn a_write_after_the_snapshot_is_never_lost() {
        let (_tmp, path) = mostly_empty();
        let writer = Connection::open(&path).unwrap();
        let mut runs = 0;
        let outcome = shrink(&path, &mut || {
            runs += 1;
            // The first copy misses this row, so it must not be used.
            if runs == 1 {
                writer
                    .execute("INSERT INTO kept VALUES ('late', 'x')", [])
                    .unwrap();
            }
        });
        assert!(shrunk(outcome));
        assert_eq!(runs, 2, "it started over");
        assert_eq!(contents(&writer).0, 1001);
        assert_sound(&path);
    }

    #[test]
    fn a_long_read_keeps_its_snapshot_and_does_not_stop_the_shrinking() {
        let (_tmp, path) = mostly_empty();
        let reader = Connection::open(&path).unwrap();
        reader.execute_batch("BEGIN").unwrap();
        let before = contents(&reader);
        let len = file_len(&path);

        assert!(shrunk(shrink(&path, &mut || {})));
        assert_eq!(contents(&reader), before, "the read goes on undisturbed");
        assert_eq!(file_len(&path), len, "its pages are still in the file");
        reader.execute_batch("COMMIT").unwrap();

        // The next look finds the log and finishes.
        let writer = Connection::open(&path).unwrap();
        writer
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
            .unwrap();
        assert!(file_len(&path) < len / 2);
        assert_eq!(contents(&writer), before);
        assert_sound(&path);
    }

    #[test]
    fn a_leftover_copy_is_removed_even_when_nothing_needs_shrinking() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("lific.db");
        drop(crate::db::open(&path).unwrap());
        let copy = tmp.path().join(".lific.compact.db");
        std::fs::write(&copy, "half a copy").unwrap();
        let lock = try_schedule_lock(&tmp.path().join(".lific.compact.lock"))
            .unwrap()
            .unwrap();
        assert_eq!(shrink(&path, &mut || {}).unwrap(), Outcome::Busy);
        assert!(copy.exists(), "it belongs to the process with the lock");
        drop(lock);
        assert_eq!(shrink(&path, &mut || {}).unwrap(), Outcome::Unneeded);
        assert!(!copy.exists());
    }

    #[test]
    fn no_full_text_table_refers_to_rows_of_another_table() {
        // `VACUUM` may renumber those rows. An external content table would
        // need an `INTEGER PRIMARY KEY` behind it, and this test changed.
        let pool = crate::db::open_memory().unwrap();
        let conn = pool.read().unwrap();
        let mut stmt = conn
            .prepare("SELECT name, sql FROM sqlite_schema WHERE sql LIKE 'CREATE VIRTUAL TABLE%'")
            .unwrap();
        let tables: Vec<(String, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert!(!tables.is_empty());
        for (name, sql) in tables {
            assert!(!sql.contains("content="), "{name} has external content");
        }
    }
}
