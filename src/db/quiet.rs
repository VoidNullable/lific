//! What a process gives back once nobody has used its database for a while.
//!
//! A burst of requests opens up to eight readers. Each holds its own copy of
//! the parsed schema (about 1 MB, most of it our triggers), its compiled
//! statements and up to 4 MB of cached pages. That pays for itself while
//! requests keep coming and is waste in a server or a `lific mcp` that sits
//! open all day.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rusqlite::Connection;
use tokio::sync::Notify;
use tracing::warn;

use super::{DbPool, MAP_BYTES};

/// How long a reader may go unused before it closes, and the whole pool before
/// it counts as quiet. Both are noticed within twice that. Reopening a reader
/// takes 2 to 3 ms, so this only has to be longer than the pauses inside a
/// piece of work.
const QUIET: Duration = Duration::from_secs(10);

/// Whether the pool has been used since [`start_task`] last looked.
#[derive(Default)]
pub(super) struct Activity {
    used: AtomicBool,
    started: Notify,
}

impl Activity {
    pub(super) fn note(&self) {
        // The load keeps busy readers from fighting over the cache line.
        if !self.used.load(Ordering::Relaxed) && !self.used.swap(true, Ordering::Relaxed) {
            self.started.notify_one();
        }
    }

    fn take(&self) -> bool {
        self.used.swap(false, Ordering::Relaxed)
    }

    async fn begun(&self) {
        while !self.take() {
            self.started.notified().await;
        }
    }
}

/// Close readers that a burst opened and nobody needs any more, and settle the
/// pool after every spell of use. Nothing wakes up while the process is idle.
pub fn start_task(pool: DbPool) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            pool.use_since_quiet.begun().await;
            while !pool.look_after_a_while().await {}
        }
    })
}

impl DbPool {
    /// Wait for [`QUIET`], then release what went unused. Returns whether
    /// nobody used the pool in that time.
    async fn look_after_a_while(&self) -> bool {
        tokio::time::sleep(QUIET).await;
        let quiet = !self.use_since_quiet.take();
        let cold = self
            .readers
            .take_cold(if quiet { Duration::ZERO } else { QUIET });
        if quiet || !cold.is_empty() {
            let pool = self.clone();
            let released = tokio::task::spawn_blocking(move || {
                drop(cold);
                if quiet {
                    pool.release_pages();
                }
                crate::memory::return_freed();
            });
            if let Err(error) = released.await {
                warn!(%error, "releasing idle database memory failed to run to completion");
            }
        }
        quiet
    }

    /// Let go of the pages held by the connections that stay open.
    fn release_pages(&self) {
        for idle in [&self.readers, &self.first] {
            if let Some(connection) = idle.pop() {
                release_pages(&connection);
                idle.push(connection);
            }
        }
        // A busy writer means it isn't quiet after all.
        if let Some(writer) = self.writer.connection.get()
            && let Ok(connection) = writer.try_lock()
        {
            release_pages(&connection);
        }
    }
}

/// Empty the page cache, and drop the map with its page tables. The next read
/// maps the file again.
fn release_pages(connection: &Connection) {
    let released = connection
        .execute_batch("PRAGMA shrink_memory")
        .and_then(|()| connection.pragma_update(None, "mmap_size", 0))
        .and_then(|()| connection.pragma_update(None, "mmap_size", MAP_BYTES));
    if let Err(error) = released {
        warn!(%error, "could not release a connection's pages");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{ReadConn, open, queries};

    fn page_cache_bytes(connection: &Connection) -> i32 {
        let (mut now, mut peak) = (0, 0);
        let status = unsafe {
            rusqlite::ffi::sqlite3_db_status(
                connection.handle(),
                rusqlite::ffi::SQLITE_DBSTATUS_CACHE_USED,
                &raw mut now,
                &raw mut peak,
                0,
            )
        };
        assert_eq!(status, rusqlite::ffi::SQLITE_OK);
        now
    }

    /// A pool on a file, its writer open, and `count` readers just returned.
    fn after_a_burst(count: usize) -> (tempfile::TempDir, DbPool) {
        let dir = tempfile::tempdir().unwrap();
        let pool = open(&dir.path().join("lific.db")).unwrap();
        drop(pool.write().unwrap());
        let burst: Vec<ReadConn> = (0..count).map(|_| pool.read().unwrap()).collect();
        for connection in &burst {
            queries::list_projects(connection).unwrap();
        }
        drop(burst);
        (dir, pool)
    }

    #[tokio::test(start_paused = true)]
    async fn a_quiet_pool_keeps_one_reader_and_the_writer_without_their_pages() {
        let (_dir, pool) = after_a_burst(5);
        let last = unsafe { pool.read().unwrap().handle() };
        let before = page_cache_bytes(&pool.write().unwrap());
        assert!(!pool.look_after_a_while().await, "it was used just now");
        assert!(pool.look_after_a_while().await);

        assert_eq!(pool.readers.lock().len(), 1);
        let kept = pool.read().unwrap();
        assert_eq!(unsafe { kept.handle() }, last);
        assert!(page_cache_bytes(&pool.write().unwrap()) < before);
        for connection in [&*kept, &*pool.write().unwrap()] {
            let map: i64 = connection
                .pragma_query_value(None, "mmap_size", |row| row.get(0))
                .unwrap();
            assert_eq!(map, MAP_BYTES);
        }
        assert!(queries::list_projects(&kept).unwrap().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn readers_nobody_needs_close_while_others_stay_in_use() {
        let (_dir, pool) = after_a_burst(5);
        let steady = async {
            for _ in 0..20 {
                drop(pool.read().unwrap());
                tokio::time::sleep(QUIET / 10).await;
            }
        };
        let looks = async {
            assert!(!pool.look_after_a_while().await);
            assert!(!pool.look_after_a_while().await);
        };
        tokio::join!(steady, looks);
        assert_eq!(pool.readers.lock().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn readers_in_use_together_stay_open() {
        let (_dir, pool) = after_a_burst(5);
        let together = async {
            for _ in 0..8 {
                drop((0..3).map(|_| pool.read().unwrap()).collect::<Vec<_>>());
                tokio::time::sleep(QUIET / 3).await;
            }
        };
        let looks = async {
            assert!(!pool.look_after_a_while().await);
            assert!(!pool.look_after_a_while().await);
        };
        tokio::join!(together, looks);
        assert_eq!(pool.readers.lock().len(), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn upkeep_does_not_count_as_use() {
        let pool = crate::db::open_memory().unwrap();
        pool.read_for_upkeep(queries::list_projects).unwrap();
        pool.record_agent_read(crate::db::agent_reads::AgentRead {
            ts: crate::db::agent_reads::now_ts(),
            user_id: 1,
            tool: "search",
            project_id: None,
            entity_type: None,
            entity_id: None,
            entity_label: None,
        });
        assert_eq!(pool.flush_agent_reads().unwrap(), 1);
        let begun = tokio::time::timeout(100 * QUIET, pool.use_since_quiet.begun()).await;
        assert!(begun.is_err(), "nobody used it");
        drop(pool.read().unwrap());
        pool.use_since_quiet.begun().await;
    }
}
