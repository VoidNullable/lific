pub mod agent_reads;
pub mod migrate;
pub mod models;
pub mod page_audit;
pub mod queries;
pub mod quiet;

use rusqlite::config::DbConfig;
use rusqlite::{Connection, Transaction, TransactionBehavior};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::Instant;

use crate::error::LificError;

/// Most read connections the pool keeps for reuse.
/// SQLite WAL mode supports unlimited concurrent readers.
const READ_POOL_SIZE: usize = 8;

/// How much of the database file a connection maps instead of copying pages
/// into its own cache. Mapped pages belong to the system's file cache, which
/// all connections share, though each counts them in the process's RSS.
///
/// The largest of 64, 96, 128 and 256 MB whose peak RSS stays below what nine
/// always-open connections with 64 MB each reached, measured with 8 clients reading and writing a real 146 MB database
/// (296 MB before its empty space was given back). Against 64 MB it takes a
/// quarter less CPU and leaves half the private memory after use. More would
/// not help: SQLite drops a reader's whole map each time another connection
/// has written, and mapping it again costs more the more of it was in use.
///
/// Set before anything else on a connection: the next statement reads the
/// schema, and without a map it copies that into the page cache.
const MAP_BYTES: i64 = 256 * 1024 * 1024;

/// Database pool with read/write splitting.
///
/// SQLite allows concurrent reads but only one writer at a time.
/// - Writes go through a single Mutex-protected connection.
/// - Reads take an idle read-only connection, the one used last first, so a
///   process that does one thing at a time keeps using one warm connection.
/// - Readers never block each other. Readers never block writers.
///
/// Every connection parses the whole schema before its first query, which
/// costs more than most commands do. So connections open when they are first
/// needed, and a process that only reads a little has just the one from
/// [`open`]. [`quiet`] closes the ones a burst opened once they go unused.
#[derive(Clone)]
pub struct DbPool {
    readers: Arc<Idle>,
    /// The connection [`open`] checked the migrations on. It serves reads
    /// (`query_only`) until the first write takes it over as the writer.
    first: Arc<Idle>,
    /// Below the read connections because fields drop in order, and only the
    /// last connection to close can check the WAL in. See [`Writer`]'s `Drop`.
    writer: Arc<Writer>,
    path: PathBuf,
    export_slots: Arc<Semaphore>,
    /// LIF-467: whole-project archive export/import. One at a time per
    /// instance, on its own semaphore rather than sharing `export_slots`,
    /// because an archive run holds a temp file, the attachment-store lock
    /// and (on import) the single writer for its whole duration. Letting two
    /// share the ordinary export budget would let one archive starve every
    /// issue/page export on the instance.
    archive_slots: Arc<Semaphore>,
    /// LIF-541: MCP reads waiting to be written to `agent_reads`. Shared by
    /// every clone; see [`agent_reads`] for why reads are buffered.
    agent_reads: agent_reads::ReadBuffer,
    use_since_quiet: Arc<quiet::Activity>,
    upkeep: Arc<Mutex<()>>,
}

/// Connections nobody is using, the most recently used last.
struct Idle {
    connections: Mutex<Vec<(Connection, Instant)>>,
    /// Most to keep. One returned beyond this closes.
    keep: usize,
}

impl Idle {
    fn new(keep: usize, connections: Vec<Connection>) -> Arc<Self> {
        let now = Instant::now();
        Arc::new(Self {
            connections: Mutex::new(connections.into_iter().map(|c| (c, now)).collect()),
            keep,
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<(Connection, Instant)>> {
        self.connections
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn pop(&self) -> Option<Connection> {
        self.lock().pop().map(|(connection, _)| connection)
    }

    fn push(&self, connection: Connection) {
        let mut connections = self.lock();
        if connections.len() < self.keep {
            connections.push((connection, Instant::now()));
        } else {
            // Closing takes a while, so not while holding everyone up.
            drop(connections);
            drop(connection);
        }
    }

    /// Take out the connections unused for at least `unused`, but leave the
    /// one used last.
    fn take_cold(&self, unused: Duration) -> Vec<Connection> {
        let mut connections = self.lock();
        let cold = connections
            .iter()
            .take(connections.len().saturating_sub(1))
            .take_while(|(_, returned)| returned.elapsed() >= unused)
            .count();
        connections.drain(..cold).map(|(c, _)| c).collect()
    }
}

#[derive(Default)]
struct Writer {
    connection: OnceLock<Mutex<Connection>>,
    /// Held while opening, so two first writes don't both open one.
    opening: Mutex<()>,
}

/// WAL size above which the last process to write copies it back on exit.
const WAL_KEPT_ON_EXIT: u64 = 1024 * 1024;

impl Writer {
    fn left_a_large_wal(&self) -> bool {
        let Some(Ok(connection)) = self.connection.get().map(Mutex::lock) else {
            return false;
        };
        connection
            .path()
            .and_then(|path| std::fs::metadata(format!("{path}-wal")).ok())
            .is_some_and(|wal| wal.len() > WAL_KEPT_ON_EXIT)
    }
}

/// The next process has to read the whole WAL back, so a small one is left
/// for it and a large one is not. Without this it would only ever grow: a
/// command that writes once and exits never gives SQLite the second write
/// that starts the file over.
impl Drop for Writer {
    fn drop(&mut self) {
        if self.left_a_large_wal()
            && let Some(Ok(connection)) = self.connection.get_mut().map(Mutex::get_mut)
        {
            let _ = connection.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, false);
        }
    }
}

/// RAII guard that returns the read connection to where it came from on drop.
pub struct ReadConn {
    conn: Option<Connection>,
    pool: Arc<Idle>,
}

impl std::ops::Deref for ReadConn {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        self.conn.as_ref().unwrap()
    }
}

impl Drop for ReadConn {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            self.pool.push(conn);
        }
    }
}

impl DbPool {
    pub(crate) fn acquire_export_slot(&self) -> Result<OwnedSemaphorePermit, LificError> {
        self.export_slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| LificError::TooManyRequests("too many exports are already running".into()))
    }

    /// The single project-archive slot. Acquired before any body is read or
    /// any temp file is created, so a rejected request costs nothing.
    pub(crate) fn acquire_archive_slot(&self) -> Result<OwnedSemaphorePermit, LificError> {
        self.archive_slots.clone().try_acquire_owned().map_err(|_| {
            LificError::TooManyRequests("another project archive is already running".into())
        })
    }

    /// The database file this pool was opened from. Callers that need to
    /// place sidecar data next to the database (attachments, backups) resolve
    /// it from here rather than re-reading the config, so every consumer of a
    /// given pool agrees on the same data directory. For an in-memory test
    /// pool this is the `file:...?mode=memory` URI, which has no parent
    /// directory.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Acquire a read-only connection from the pool, opening one if every
    /// connection it has is in use.
    pub fn read(&self) -> Result<ReadConn, LificError> {
        self.use_since_quiet.note();
        self.idle_or_new_reader()
    }

    /// Run `look`, a short read for upkeep that runs at start or on a timer.
    ///
    /// These take turns, or tasks that start together would open a connection
    /// each. They don't count as use, or a poll would keep the pool from ever
    /// going quiet.
    pub(crate) fn read_for_upkeep<T, E: Into<LificError>>(
        &self,
        look: impl FnOnce(&Connection) -> Result<T, E>,
    ) -> Result<T, LificError> {
        let _turn = self.upkeep.lock().unwrap_or_else(PoisonError::into_inner);
        look(&*self.idle_or_new_reader()?).map_err(Into::into)
    }

    fn idle_or_new_reader(&self) -> Result<ReadConn, LificError> {
        for idle in [&self.readers, &self.first] {
            if let Some(conn) = idle.pop() {
                return Ok(ReadConn {
                    conn: Some(conn),
                    pool: Arc::clone(idle),
                });
            }
        }
        Ok(ReadConn {
            conn: Some(open_read_connection(&self.path)?),
            pool: Arc::clone(&self.readers),
        })
    }

    /// Let go of the pool at the end of a process. Freeing a parsed schema
    /// piece by piece takes longer than most queries, and the exit does it
    /// anyway, so the connections only close when there is a WAL to check in.
    pub fn leave_to_exit(self) {
        if !self.writer.left_a_large_wal() {
            std::mem::forget(self);
        }
    }

    fn lock_writer(&self) -> Result<std::sync::MutexGuard<'_, Connection>, LificError> {
        let poisoned = |error: &dyn std::fmt::Display| {
            LificError::Internal(format!("write lock poisoned: {error}"))
        };
        if self.writer.connection.get().is_none() {
            let _opening = self.writer.opening.lock().map_err(|e| poisoned(&e))?;
            if self.writer.connection.get().is_none() {
                let connection = match self.first.pop() {
                    Some(connection) => connection,
                    None => open_write_connection(&self.path)?,
                };
                connection.pragma_update(None, "query_only", false)?;
                // Another process may hold the write lock. Say so here:
                // stamping the actor ignores errors, so a command would wait
                // out the timeout there and then once more for its write.
                connection.execute_batch("BEGIN IMMEDIATE; COMMIT")?;
                let _ = self.writer.connection.set(Mutex::new(connection));
            }
        }
        self.writer
            .connection
            .get()
            .ok_or_else(|| LificError::Internal("write connection did not open".into()))?
            .lock()
            .map_err(|e| poisoned(&e))
    }

    /// Acquire the exclusive write connection, for writes the audit log
    /// doesn't record: checkpoints, pruning, sessions and tokens.
    ///
    /// Anything it does record belongs in [`transaction`](Self::transaction).
    /// The guard keeps out this process's other threads, not other processes,
    /// and the actor stamped here is a commit of its own: another process can
    /// replace it before the caller writes, and the change is then credited
    /// to whoever that was.
    pub fn write(&self) -> Result<std::sync::MutexGuard<'_, Connection>, LificError> {
        self.use_since_quiet.note();
        let connection = self.lock_writer()?;
        crate::actor::stamp(&connection, &crate::actor::current());
        Ok(connection)
    }

    /// Run a write operation in an immediate SQLite transaction.
    ///
    /// The immediate lock serializes the caller's reads and writes with
    /// writers in other processes. Errors roll back on drop.
    ///
    /// LIF-155: the current actor (a task-local set by the REST middleware and
    /// the MCP wrapper, or the CLI's default) is stamped onto `_actor_state`
    /// under that same lock, so the audit triggers credit the operation's
    /// writes to it whatever other processes do.
    pub fn transaction<T>(
        &self,
        operation: impl FnOnce(&Transaction<'_>) -> Result<T, LificError>,
    ) -> Result<T, LificError> {
        self.use_since_quiet.note();
        let mut connection = self.lock_writer()?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        crate::actor::stamp(&transaction, &crate::actor::current());
        let result = operation(&transaction)?;
        transaction.commit()?;
        Ok(result)
    }
}

fn open_write_connection(path: &Path) -> Result<Connection, LificError> {
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "mmap_size", MAP_BYTES)?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;
         PRAGMA cache_size = -8000;",
    )?;
    // Match the read pool's statement-cache headroom so prepare_cached()
    // on the write connection (used for many reads in CLI/tests too) keeps
    // every distinct static query compiled. See open_read_connection().
    conn.set_prepared_statement_cache_capacity(64);
    compile_statements_once(&conn)?;
    // Copying the WAL back when the last connection closes means an fsync, at
    // the end of a command that may only have read. `Writer` decides instead.
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
    Ok(conn)
}

/// Disable SQLite's memory-usage statistics before the first connection is
/// created. When memstatus is on (the default), every sqlite3 malloc/free in
/// the entire process serializes on one global mutex (`mem0`) — with many
/// threads (e.g. the parallel test runner) this becomes a futex storm that
/// burns more CPU in the kernel than the actual queries. We never read
/// sqlite3_memory_used(), so the stats are pure overhead. Must run before
/// SQLite initializes; once it has, the call returns SQLITE_MISUSE and is a
/// harmless no-op.
fn disable_sqlite_memstatus() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        rusqlite::ffi::sqlite3_config(rusqlite::ffi::SQLITE_CONFIG_MEMSTATUS, 0i32);
    });
}

fn open_read_connection(path: &Path) -> Result<Connection, LificError> {
    let conn = Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
            | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX
            | rusqlite::OpenFlags::SQLITE_OPEN_URI,
    )?;
    conn.pragma_update(None, "mmap_size", MAP_BYTES)?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;
         PRAGMA cache_size = -4000;",
    )?;
    // Hold every distinct static read query the pool runs without LRU
    // eviction. The query layer leans on prepare_cached() to skip SQL
    // recompilation (~2µs/statement → ~80ns cache hit); rusqlite's default
    // capacity is 16, which a read connection can exceed across endpoints.
    conn.set_prepared_statement_cache_capacity(64);
    compile_statements_once(&conn)?;
    Ok(conn)
}

/// SQLite 3.47 and later plan a `LIMIT ?` around the number bound to it, and
/// compile the statement again every time one is bound. That was a third of
/// `get_briefing`. The planner stability guarantee keeps the first plan.
fn compile_statements_once(conn: &Connection) -> Result<(), LificError> {
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_QPSG, true)?;
    Ok(())
}

/// Hands out a distinct name to every test database. See the comment at the
/// `name` binding in `open_memory` for why this is a counter and not a clock.
#[cfg(test)]
static TEST_DB_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Create an in-memory database for testing, with the same writer + reader
/// pool shape as [`open`]. An anonymous `:memory:` database cannot be shared
/// across connections, so this opens a uniquely *named* one in shared-cache
/// mode instead, which every connection in the returned pool can reach.
#[cfg(test)]
pub fn open_memory() -> Result<DbPool, LificError> {
    disable_sqlite_memstatus();

    // Use a unique named in-memory DB so all connections share the same data.
    //
    // LIF-362: the name must be unique per pool, and a clock read is not a
    // safe way to get that. `cache=shared` means two pools that pick the same
    // name get the SAME database rather than two isolated ones, so a
    // collision has one test migrating while another prepares statements
    // against it: `DatabaseLocked` / "database schema is locked: main". This
    // was previously seeded from `SystemTime::now().as_nanos()`, which is
    // fine-grained enough on Linux to hide the problem and coarse enough on
    // Windows to lose the race in CI. Shared-cache in-memory databases are
    // scoped to the process, and every test in a binary shares one process,
    // so a process-local counter is collision-free by construction.
    let name = format!(
        "file:lific_test_{}?mode=memory&cache=shared",
        TEST_DB_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );

    let writer = Connection::open_with_flags(
        &name,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE
            | rusqlite::OpenFlags::SQLITE_OPEN_CREATE
            | rusqlite::OpenFlags::SQLITE_OPEN_URI,
    )?;
    writer.execute_batch("PRAGMA foreign_keys = ON;")?;
    migrate::run(&writer)?;

    let mut readers = Vec::with_capacity(READ_POOL_SIZE);
    for _ in 0..READ_POOL_SIZE {
        let conn = Connection::open_with_flags(
            &name,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
        )?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        readers.push(conn);
    }

    Ok(DbPool {
        writer: Arc::new(Writer {
            connection: Mutex::new(writer).into(),
            opening: Mutex::default(),
        }),
        readers: Idle::new(READ_POOL_SIZE, readers),
        first: Idle::new(1, Vec::new()),
        path: PathBuf::from(&name),
        export_slots: Arc::new(Semaphore::new(2)),
        archive_slots: Arc::new(Semaphore::new(1)),
        agent_reads: agent_reads::ReadBuffer::default(),
        use_since_quiet: Arc::default(),
        upkeep: Arc::default(),
    })
}

/// Open (or create) the SQLite database, run migrations, and return a pool.
pub fn open(path: &Path) -> Result<DbPool, LificError> {
    disable_sqlite_memstatus();
    secure_parent(path)?;
    ensure_private_file(path)?;
    secure_file(path)?;
    let connection = open_write_connection(path)?;
    secure_sidecars(path)?;
    migrate::run(&connection)?;
    secure_sidecars(path)?;

    connection.pragma_update(None, "query_only", true)?;

    Ok(DbPool {
        writer: Arc::default(),
        readers: Idle::new(READ_POOL_SIZE, Vec::new()),
        first: Idle::new(1, vec![connection]),
        path: path.to_path_buf(),
        export_slots: Arc::new(Semaphore::new(2)),
        archive_slots: Arc::new(Semaphore::new(1)),
        agent_reads: agent_reads::ReadBuffer::default(),
        use_since_quiet: Arc::default(),
        upkeep: Arc::default(),
    })
}

fn ensure_private_file(path: &Path) -> Result<(), LificError> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW).mode(0o600);
    }
    match options.open(path) {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            let metadata = std::fs::symlink_metadata(path)
                .map_err(|error| LificError::Internal(format!("inspect database file: {error}")))?;
            if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
                return Err(LificError::Internal(
                    "database path must be a regular file, not a link".into(),
                ));
            }
            #[cfg(unix)]
            if std::os::unix::fs::MetadataExt::nlink(&metadata) != 1 {
                return Err(LificError::Internal(
                    "database path must not have multiple hard links".into(),
                ));
            }
            Ok(())
        }
        Err(error) => Err(LificError::Internal(format!(
            "create database file: {error}"
        ))),
    }
}

fn secure_parent(path: &Path) -> Result<(), LificError> {
    let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return Ok(());
    };
    #[cfg(unix)]
    let existed = parent.exists();
    std::fs::create_dir_all(parent)
        .map_err(|error| LificError::Internal(format!("create database directory: {error}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let metadata = parent.symlink_metadata().map_err(|error| {
            LificError::Internal(format!("inspect database directory: {error}"))
        })?;
        if metadata.file_type().is_symlink() {
            return Err(LificError::Internal(
                "database directory must not be a symlink".into(),
            ));
        }
        let mode = metadata.mode() & 0o777;
        if existed && mode & 0o022 != 0 {
            return Err(LificError::Internal(format!(
                "database directory {} is writable by group/others; remove group/other write permissions or choose a private data directory",
                parent.display()
            )));
        }
        if !existed {
            std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700)).map_err(
                |error| LificError::Internal(format!("secure database directory: {error}")),
            )?;
        }
    }
    Ok(())
}

#[cfg_attr(
    not(unix),
    expect(clippy::unnecessary_wraps, reason = "fallible on Unix")
)]
fn secure_file(_path: &Path) -> Result<(), LificError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(_path, std::fs::Permissions::from_mode(0o600))
            .map_err(|error| LificError::Internal(format!("secure database file: {error}")))?;
    }
    Ok(())
}

fn secure_sidecars(path: &Path) -> Result<(), LificError> {
    for suffix in ["-wal", "-shm"] {
        let mut sidecar = path.as_os_str().to_os_string();
        sidecar.push(suffix);
        let sidecar = PathBuf::from(sidecar);
        if sidecar.exists() {
            secure_file(&sidecar)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{models::CreateProject, queries};

    #[test]
    fn transaction_rolls_back_when_operation_fails() {
        let db = open_memory().expect("test db");

        let result: Result<(), LificError> = db.transaction(|conn| {
            queries::create_project(
                conn,
                &CreateProject {
                    name: "Rolled back".into(),
                    identifier: "RBK".into(),
                    ..Default::default()
                },
            )?;
            Err(LificError::BadRequest("abort transaction".into()))
        });

        assert!(matches!(result, Err(LificError::BadRequest(_))));
        let conn = db.read().unwrap();
        assert!(queries::list_projects(&conn).unwrap().is_empty());
    }

    #[test]
    fn binding_a_limit_does_not_compile_the_statement_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lific.db");
        let writer = open_write_connection(&path).unwrap();
        writer.execute_batch("CREATE TABLE t (n)").unwrap();
        let reader = open_read_connection(&path).unwrap();
        for conn in [&writer, &reader] {
            let mut statement = conn.prepare("SELECT n FROM t LIMIT ?1").unwrap();
            for limit in [1, 2, 3] {
                assert!(!statement.exists([limit]).unwrap());
            }
            assert_eq!(
                statement.get_status(rusqlite::StatementStatus::RePrepare),
                0
            );
        }
    }

    fn file_pool() -> (tempfile::TempDir, DbPool) {
        let dir = tempfile::tempdir().unwrap();
        let pool = open(&dir.path().join("lific.db")).unwrap();
        (dir, pool)
    }

    /// Connections the pool holds right now, not counting any lent out.
    fn idle_connections(pool: &DbPool) -> usize {
        pool.readers.lock().len()
            + pool.first.lock().len()
            + pool.writer.connection.get().iter().count()
    }

    fn new_project(conn: &Connection, identifier: &str) -> i64 {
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

    #[test]
    fn reads_one_at_a_time_share_the_connection_the_database_was_opened_on() {
        let (_dir, pool) = file_pool();
        for _ in 0..3 {
            let conn = pool.read().unwrap();
            assert!(queries::list_projects(&conn).unwrap().is_empty());
        }
        assert_eq!(idle_connections(&pool), 1);
    }

    #[test]
    fn concurrent_reads_open_their_own_connections_and_keep_at_most_a_full_pool() {
        let (_dir, pool) = file_pool();
        let held: Vec<ReadConn> = (0..READ_POOL_SIZE + 4)
            .map(|_| pool.read().unwrap())
            .collect();
        for conn in &held {
            assert!(queries::list_projects(conn).unwrap().is_empty());
        }
        drop(held);
        assert_eq!(pool.readers.lock().len(), READ_POOL_SIZE);
        assert_eq!(pool.first.lock().len(), 1);
    }

    #[test]
    fn a_read_gets_the_connection_that_was_used_last() {
        let (_dir, pool) = file_pool();
        // Two from the pool, one of them the connection it was opened on.
        let (first, second, third) = (
            pool.read().unwrap(),
            pool.read().unwrap(),
            pool.read().unwrap(),
        );
        let last = unsafe { second.handle() };
        drop(first);
        drop(third);
        drop(second);
        for _ in 0..3 {
            assert_eq!(unsafe { pool.read().unwrap().handle() }, last);
        }
    }

    #[test]
    fn upkeep_reads_that_start_together_share_a_connection() {
        let (_dir, pool) = file_pool();
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    pool.read_for_upkeep(|conn| {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                        queries::list_projects(conn)
                    })
                    .unwrap()
                });
            }
        });
        assert_eq!(idle_connections(&pool), 1);
    }

    #[test]
    fn the_first_write_takes_over_an_idle_first_connection() {
        let (_dir, pool) = file_pool();
        drop(pool.read().unwrap());
        new_project(&pool.write().unwrap(), "ONE");
        assert_eq!(idle_connections(&pool), 1);

        let conn = pool.read().unwrap();
        assert_eq!(queries::list_projects(&conn).unwrap().len(), 1);
    }

    #[test]
    fn one_write_per_process_does_not_grow_the_wal_without_end() {
        let (dir, pool) = file_pool();
        let path = dir.path().join("lific.db");
        let wal = dir.path().join("lific.db-wal");
        drop(pool);
        let title = "x".repeat(200_000);
        let mut largest = 0;
        for n in 0..20 {
            let pool = open(&path).unwrap();
            let _ = queries::list_projects(&pool.read().unwrap()).unwrap();
            pool.write()
                .unwrap()
                .execute(
                    "INSERT INTO projects (name, identifier, description) VALUES (?1, ?1, ?2)",
                    rusqlite::params![format!("P{n}"), title],
                )
                .unwrap();
            // A read after the write, so the writer isn't the only connection.
            let _ = queries::list_projects(&pool.read().unwrap()).unwrap();
            drop(pool);
            largest = largest.max(std::fs::metadata(&wal).map_or(0, |file| file.len()));
        }
        assert!(largest <= WAL_KEPT_ON_EXIT, "{largest} bytes of WAL left");

        let pool = open(&path).unwrap();
        let projects = queries::list_projects(&pool.read().unwrap()).unwrap();
        assert_eq!(projects.len(), 20);
    }

    #[test]
    fn a_process_that_only_reads_leaves_a_large_wal_alone() {
        let (dir, pool) = file_pool();
        let path = dir.path().join("lific.db");
        let wal = dir.path().join("lific.db-wal");
        pool.write()
            .unwrap()
            .execute(
                "INSERT INTO projects (name, identifier, description) VALUES ('A', 'A', ?1)",
                ["x".repeat(2_000_000)],
            )
            .unwrap();
        // Ends without closing, as a killed process would.
        std::mem::forget(pool);
        let before = std::fs::metadata(&wal).unwrap().len();
        assert!(before > WAL_KEPT_ON_EXIT);

        let pool = open(&path).unwrap();
        let _ = queries::list_projects(&pool.read().unwrap()).unwrap();
        drop(pool);
        assert_eq!(std::fs::metadata(&wal).unwrap().len(), before);
    }

    #[test]
    fn a_write_does_not_wait_for_a_read_in_progress() {
        let (_dir, pool) = file_pool();
        let reading = pool.read().unwrap();
        new_project(&pool.write().unwrap(), "ONE");
        assert_eq!(queries::list_projects(&reading).unwrap().len(), 1);
        drop(reading);
        new_project(&pool.write().unwrap(), "TWO");
    }

    #[test]
    fn no_read_connection_can_write() {
        let (_dir, pool) = file_pool();
        let first = pool.read().unwrap();
        let second = pool.read().unwrap();
        for conn in [&first, &second] {
            let error = conn
                .execute("DELETE FROM projects", [])
                .expect_err("a read connection must refuse a write");
            assert_eq!(
                error.sqlite_error_code(),
                Some(rusqlite::ErrorCode::ReadOnly)
            );
        }
    }

    #[test]
    fn simultaneous_first_writes_share_one_writer() {
        let (_dir, pool) = file_pool();
        std::thread::scope(|scope| {
            for n in 0..8 {
                let pool = &pool;
                scope.spawn(move || new_project(&pool.write().unwrap(), &format!("P{n}")));
            }
        });
        assert_eq!(idle_connections(&pool), 1);
        assert_eq!(
            queries::list_projects(&pool.read().unwrap()).unwrap().len(),
            8
        );
    }

    #[test]
    fn an_up_to_date_database_opens_and_reads_while_another_process_writes() {
        let (dir, _pool) = file_pool();
        let path = dir.path().join("lific.db");
        let other = Connection::open(&path).unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();

        let pool = open(&path).expect("opening must not need the write lock");
        assert!(
            queries::list_projects(&pool.read().unwrap())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_first_write_against_a_locked_database_fails_and_can_be_retried() {
        let (dir, pool) = file_pool();
        let other = Connection::open(dir.path().join("lific.db")).unwrap();
        other.execute_batch("BEGIN IMMEDIATE").unwrap();
        pool.read()
            .unwrap()
            .busy_timeout(std::time::Duration::from_millis(10))
            .unwrap();

        let error = pool.write().expect_err("the database is locked");
        assert!(error.to_string().contains("database is locked"), "{error}");

        other.execute_batch("COMMIT").unwrap();
        new_project(&pool.write().unwrap(), "ONE");
    }

    /// The `_actor_state` row outlives the process that stamped it.
    #[test]
    fn writes_are_not_attributed_to_whoever_wrote_before_this_process() {
        let (dir, pool) = file_pool();
        let path = dir.path().join("lific.db");
        drop(pool);
        Connection::open(&path)
            .unwrap()
            .execute("UPDATE _actor_state SET transport = 'mcp'", [])
            .unwrap();
        let transports = |pool: &DbPool| -> Vec<String> {
            let conn = pool.read().unwrap();
            let mut stmt = conn
                .prepare("SELECT DISTINCT transport FROM audit_log")
                .unwrap();
            stmt.query_map([], |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };

        let pool = open(&path).unwrap();
        new_project(&pool.write().unwrap(), "ONE");
        assert_eq!(transports(&pool), ["system"]);

        Connection::open(&path)
            .unwrap()
            .execute("UPDATE _actor_state SET transport = 'mcp'", [])
            .unwrap();
        let pool = open(&path).unwrap();
        pool.transaction(|conn| Ok(new_project(conn, "TWO")))
            .unwrap();
        assert_eq!(transports(&pool), ["system"]);
    }

    #[cfg(unix)]
    #[test]
    fn every_database_file_stays_private() {
        use std::os::unix::fs::PermissionsExt;

        let (dir, pool) = file_pool();
        let path = dir.path().join("lific.db");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        drop(pool);
        for sidecar in ["lific.db-wal", "lific.db-shm"] {
            let _ = std::fs::remove_file(dir.path().join(sidecar));
        }

        let pool = open(&path).unwrap();
        new_project(&pool.write().unwrap(), "ONE");
        let _reading = (pool.read().unwrap(), pool.read().unwrap());
        for file in ["lific.db", "lific.db-wal", "lific.db-shm"] {
            let mode = std::fs::metadata(dir.path().join(file))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "{file}");
        }
    }

    /// What [`open`] says about a database after `edit`.
    fn reopen_error(edit: &str) -> String {
        let (dir, pool) = file_pool();
        let path = dir.path().join("lific.db");
        drop(pool);
        Connection::open(&path)
            .unwrap()
            .execute_batch(edit)
            .unwrap();
        open(&path)
            .err()
            .expect("this database must be refused")
            .to_string()
    }

    #[test]
    fn open_refuses_a_database_this_binary_does_not_match() {
        let newer = reopen_error(
            "INSERT INTO _migrations (version, name, checksum) VALUES (9999, 'later', 'x')",
        );
        assert!(newer.contains("newer than this binary supports"), "{newer}");

        let edited = reopen_error("UPDATE _migrations SET checksum = 'x' WHERE version = 17");
        assert!(
            edited.contains("has changed since it was applied"),
            "{edited}"
        );

        // The last migration's tables are there but it was never stamped.
        let half = reopen_error(
            "DELETE FROM _migrations WHERE version = (SELECT max(version) FROM _migrations)",
        );
        assert!(half.contains("already exists"), "{half}");
    }

    #[cfg(unix)]
    #[test]
    fn secure_parent_allows_traversal_but_rejects_shared_writes() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("lific.db");

        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        secure_parent(&db_path).unwrap();

        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o775)).unwrap();
        assert!(secure_parent(&db_path).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn secure_parent_rejects_symlinked_data_directory() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        let link = dir.path().join("link");
        std::fs::create_dir(&real).unwrap();
        symlink(&real, &link).unwrap();

        assert!(secure_parent(&link.join("lific.db")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn ensure_private_file_rejects_symlinks_and_hard_links() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("original.db");
        ensure_private_file(&original).unwrap();

        let symlinked = dir.path().join("symlinked.db");
        symlink(&original, &symlinked).unwrap();
        assert!(ensure_private_file(&symlinked).is_err());

        let linked = dir.path().join("linked.db");
        std::fs::hard_link(&original, &linked).unwrap();
        assert!(ensure_private_file(&linked).is_err());
    }
}
