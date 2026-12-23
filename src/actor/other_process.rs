//! Another process beside the one under test, for proving that a write is
//! credited to whoever made it.
//!
//! It has its own connection and claims to be the author before every single
//! statement the pool's write connection runs. That is the worst another
//! process can do, and it happens on every run, so no test needs a race.

use std::collections::BTreeSet;
use std::ffi::{c_int, c_uint, c_void};
use std::time::Duration;

use rusqlite::{Connection, ErrorCode, ffi};

use crate::db::{self, DbPool, queries};

const NAME: &str = "another process";

struct Attempts {
    connection: Connection,
    claimed: usize,
    refused: usize,
}

pub(crate) struct OtherProcess<'a> {
    pool: &'a DbPool,
    attempts: *mut Attempts,
    first_row: i64,
}

unsafe extern "C" fn claim(
    _: c_uint,
    attempts: *mut c_void,
    _: *mut c_void,
    _: *mut c_void,
) -> c_int {
    // SAFETY: `Drop` removes this callback before it frees the attempts, and
    // SQLite calls it only while the pool's writer is locked.
    let attempts = unsafe { &mut *attempts.cast::<Attempts>() };
    let claimed = attempts.connection.execute(
        "UPDATE _actor_state SET user_id = NULL, transport = ?1",
        [NAME],
    );
    match claimed {
        Ok(_) => attempts.claimed += 1,
        Err(error) if error.sqlite_error_code() == Some(ErrorCode::DatabaseBusy) => {
            attempts.refused += 1;
        }
        Err(_) => {}
    }
    0
}

impl<'a> OtherProcess<'a> {
    /// Start it beside `pool`, which has to be a database file.
    pub(crate) fn beside(pool: &'a DbPool) -> Self {
        let connection = Connection::open(pool.path()).unwrap();
        connection.busy_timeout(Duration::ZERO).unwrap();
        let first_row = connection
            .query_row("SELECT COALESCE(MAX(id), 0) FROM audit_log", [], |row| {
                row.get(0)
            })
            .unwrap();
        let attempts = Box::into_raw(Box::new(Attempts {
            connection,
            claimed: 0,
            refused: 0,
        }));
        let this = Self {
            pool,
            attempts,
            first_row,
        };
        this.watch(ffi::SQLITE_TRACE_STMT as c_uint, Some(claim));
        this
    }

    fn watch(
        &self,
        events: c_uint,
        callback: Option<
            unsafe extern "C" fn(c_uint, *mut c_void, *mut c_void, *mut c_void) -> c_int,
        >,
    ) {
        let writer = self.pool.write().unwrap();
        // SAFETY: the handle is open for as long as the guard, and the
        // attempts live until `Drop` has removed the callback.
        unsafe { ffi::sqlite3_trace_v2(writer.handle(), events, callback, self.attempts.cast()) };
    }

    /// Everything the audit log recorded since is credited to this author, and
    /// the other process was refused while it was being written.
    pub(crate) fn assert_all_credited_to(self, user_id: Option<i64>, transport: &str) {
        let credited: BTreeSet<(Option<i64>, String)> = self
            .pool
            .read()
            .unwrap()
            .prepare("SELECT actor_user_id, transport FROM audit_log WHERE id > ?1")
            .unwrap()
            .query_map([self.first_row], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(credited, BTreeSet::from([(user_id, transport.to_owned())]));

        // SAFETY: only the callback writes these, with the writer locked.
        let _writer = self.pool.write().unwrap();
        let attempts = unsafe { &*self.attempts };
        assert!(attempts.claimed > 0, "it never got to write at all");
        assert!(attempts.refused > 0, "it could write whenever it liked");
    }
}

impl Drop for OtherProcess<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            // The writer may be poisoned, so the callback may have to stay.
            return;
        }
        self.watch(0, None);
        // SAFETY: made by `Box::into_raw`, and nothing points to it any more.
        drop(unsafe { Box::from_raw(self.attempts) });
    }
}

/// A database file with a human admin, an agent, and project `APP` with
/// issues `APP-1` to `APP-4`.
pub(crate) struct Seeded {
    _dir: tempfile::TempDir,
    pub(crate) pool: DbPool,
    pub(crate) project_id: i64,
    pub(crate) admin: db::models::User,
}

pub(crate) fn seeded() -> Seeded {
    let dir = tempfile::tempdir().unwrap();
    let pool = db::open(&dir.path().join("lific.db")).unwrap();
    let (project_id, admin) = pool
        .transaction(|conn| {
            let admin = queries::users::insert_user_with_hash(
                conn,
                &db::models::CreateUser {
                    username: "ada".into(),
                    email: "ada@test.local".into(),
                    password: String::new(),
                    display_name: None,
                    is_admin: true,
                    is_bot: false,
                },
                "no password",
            )?;
            let project = queries::create_project(
                conn,
                &db::models::CreateProject {
                    name: "App".into(),
                    identifier: "APP".into(),
                    lead_user_id: Some(admin.id),
                    ..Default::default()
                },
            )?;
            for number in 1..=4 {
                queries::create_issue(
                    conn,
                    &db::models::CreateIssue {
                        project_id: project.id,
                        title: format!("Issue {number}"),
                        ..Default::default()
                    },
                )?;
            }
            Ok((project.id, admin))
        })
        .unwrap();
    Seeded {
        _dir: dir,
        pool,
        project_id,
        admin,
    }
}
