//! Tail committed audit rows, including writes made outside the HTTP server.
//! Enqueue and advance the cursor in one transaction. Only delivery does I/O
//! outside SQLite, and it never borrows a connection while waiting on HTTP.
mod event;
mod settings;
mod transport;

pub(crate) use settings::{Settings, describe, save};

use std::{collections::HashMap, time::Duration};

use crate::{config::Config, db::DbPool, error::LificError, server::Reachability};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;
use tokio::{sync::Notify, task::spawn_blocking};
use tracing::warn;

const POLL: Duration = Duration::from_secs(2);
/// How often to look for a first webhook that [`wake`] didn't announce,
/// because another process saved it.
const POLL_UNUSED: Duration = Duration::from_secs(60);
static SAVED: Notify = Notify::const_new();
// Limit cursor progress, not the fields included in a single delivery.
const BATCH: usize = 64;
// No one receiver gets more than half the payload or sender slots. A
// receiver at its limit waits on compact audit references, not snapshots.
// If several receivers fill the whole queue, pause at the durable cursor.
const MAX_PENDING: i64 = 4096;
const MAX_PENDING_BYTES: i64 = 64 * 1024 * 1024;
// Allow a second burst twice the size of the receiver's ready queue.
// Beyond this, log a failed delivery rather than pin audit data forever.
const MAX_WAITING: i64 = MAX_PENDING;
const PARALLEL_REQUESTS: usize = 4;
const RETRIES: &[i64] = &[10, 60, 300, 1800];

/// The REST validator and the sender must use the same address policy.
/// A new project makes its creator a lead, so installations accessible to
/// other people should only let leads reach the LAN by explicit opt-in.
#[derive(Clone, Copy)]
pub(crate) struct Policy {
    pub allow_private_targets: bool,
}

impl Policy {
    pub fn from_config(cfg: &Config) -> Self {
        Self {
            allow_private_targets: cfg
                .webhooks
                .allow_private_targets
                .unwrap_or_else(|| Reachability::from_config(cfg).public_exposure().is_none()),
        }
    }
}

#[derive(Default)]
struct Usage {
    count: i64,
    bytes: i64,
}

impl Usage {
    fn saturated(&self) -> bool {
        self.count >= MAX_PENDING / 2 || self.bytes >= MAX_PENDING_BYTES / 2
    }
}

#[derive(Default)]
struct Budget {
    total: Usage,
    // None is the instance receiver, even when the event is from a project.
    receivers: HashMap<Option<i64>, Usage>,
}

impl Budget {
    fn read(conn: &Connection) -> rusqlite::Result<Self> {
        // octet_length reads the record header without loading the payload.
        let mut stmt = conn.prepare_cached(
            "SELECT receiver, count(*), sum(octet_length(payload))
             FROM webhook_deliveries WHERE status='pending' AND payload IS NOT NULL
             GROUP BY receiver",
        )?;
        let mut rows = stmt.query([])?;
        let mut budget = Self::default();
        while let Some(row) = rows.next()? {
            budget.charge(row.get(0)?, row.get(1)?, row.get(2)?);
        }
        Ok(budget)
    }

    fn charge(&mut self, receiver: Option<i64>, count: i64, bytes: i64) {
        let usage = self.receivers.entry(receiver).or_default();
        usage.count += count;
        self.total.count += count;
        // Admit the last body even if it crosses the threshold (a large
        // page must make progress), without charging it to another receiver.
        let room = (MAX_PENDING_BYTES / 2 - usage.bytes).max(0);
        self.total.bytes += bytes.min(room);
        usage.bytes += bytes;
    }

    fn saturated(&self, receiver: Option<i64>) -> bool {
        self.receivers.get(&receiver).is_some_and(Usage::saturated)
    }

    fn full(&self) -> bool {
        self.total.count >= MAX_PENDING || self.total.bytes >= MAX_PENDING_BYTES
    }
}

pub(crate) fn send_test(conn: &Connection, project: Option<i64>) -> Result<(), LificError> {
    let target = settings::resolve(conn, project)?.ok_or_else(|| {
        LificError::BadRequest("configure a webhook before sending a test".into())
    })?;
    let limited: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM webhook_deliveries
         WHERE event='webhook.test' AND project_id IS ?1
           AND (status='pending' OR created_at > datetime('now','-10 seconds')))",
        [project],
        |r| r.get(0),
    )?;
    if limited {
        return Err(LificError::TooManyRequests(
            "Wait for the previous test to finish and allow 10 seconds between tests.".into(),
        ));
    }
    let budget = Budget::read(conn)?;
    if budget.full() || budget.saturated(if target.via_instance { None } else { project }) {
        return Err(LificError::Unavailable(
            "webhook delivery queue is full".into(),
        ));
    }
    let payload = json!({"event": "webhook.test", "project_id": project}).to_string();
    conn.execute(
        "INSERT INTO webhook_deliveries(project_id,via_instance,event,payload)
         VALUES (?1,?2,'webhook.test',?3)",
        params![project, target.via_instance, payload],
    )?;
    Ok(())
}

struct AuditEntry {
    id: i64,
    project: Option<i64>,
    event: Option<&'static str>,
}

/// The first row enqueues all the fields, including any beyond the batch.
/// Later fields, imported history and deleted projects advance the cursor
/// without a destination. This also works if pruning has removed the head.
fn read_batch(conn: &Connection) -> rusqlite::Result<Vec<AuditEntry>> {
    let mut stmt = conn.prepare_cached(
        "SELECT a.id, p.id, a.entity_type, a.action
         FROM audit_log a LEFT JOIN projects p ON p.id = a.project_id AND a.transport != 'imported'
            AND (a.mutation_id IS NULL OR a.mutation_id = a.id)
         WHERE a.id > (SELECT cursor FROM webhook_state WHERE id = 1) ORDER BY a.id LIMIT ?1",
    )?;
    stmt.query_map([BATCH], |row| {
        let id = row.get(0)?;
        let event = match (row.get_ref(2)?.as_str(), row.get_ref(3)?.as_str()) {
            (Ok(entity), Ok(action)) => event::event_name(entity, action),
            _ => {
                warn!(audit_id = id, "invalid webhook entity or action");
                None
            }
        };
        Ok(AuditEntry {
            id,
            project: row.get(1)?,
            event,
        })
    })?
    .collect()
}

// Only quarantine data errors specific to this event. A failed SQLite
// operation must roll back intake, including any progress on the cursor.
fn invalid_event(err: &LificError) -> bool {
    use rusqlite::Error;
    matches!(
        err,
        LificError::BadRequest(_)
            | LificError::NotFound(_)
            | LificError::Database(
                Error::InvalidColumnType(..)
                    | Error::FromSqlConversionFailure(..)
                    | Error::IntegralValueOutOfRange(..)
                    | Error::Utf8Error(..)
            )
    )
}

// Only waiting mutations pin audit rows. A receiver that can't keep up
// keeps its oldest events; newer ones beyond the limit fail visibly.
fn waiting_receivers(conn: &Connection, budget: &Budget) -> rusqlite::Result<Vec<Option<i64>>> {
    let mut scopes = conn.prepare_cached(
        "SELECT receiver, count(*) FROM webhook_deliveries WHERE deferred_audit_id IS NOT NULL
         GROUP BY receiver ORDER BY min(id)",
    )?;
    let waiting = scopes
        .query_map([], |row| Ok((row.get(0)?, row.get::<_, i64>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut ready = Vec::new();
    for (receiver, count) in waiting {
        if count > MAX_WAITING {
            let failed = conn.execute(
                "UPDATE webhook_deliveries SET status='failed', deferred_audit_id=NULL,
                   error='receiver backlog full at audit row ' || deferred_audit_id
                 WHERE id IN (SELECT id FROM webhook_deliveries
                    WHERE deferred_audit_id IS NOT NULL AND receiver IS ?1
                    ORDER BY id DESC LIMIT ?2)",
                params![receiver, count - MAX_WAITING],
            )?;
            warn!(?receiver, failed, "webhook receiver backlog full");
        }
        if !budget.saturated(receiver) && ready.len() < BATCH {
            ready.push(receiver);
        }
    }
    Ok(ready)
}

fn prepare_bodies(conn: &Connection, budget: &mut Budget) -> Result<usize, LificError> {
    let mut pending = conn.prepare_cached(
        "SELECT id, deferred_audit_id, project_id, event FROM webhook_deliveries
         WHERE deferred_audit_id IS NOT NULL AND receiver IS ?1 ORDER BY id LIMIT ?2",
    )?;
    let mut prepared = 0;
    for receiver in waiting_receivers(conn, budget)? {
        let rows = pending
            .query_map(params![receiver, BATCH - prepared], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get::<_, String>(3)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (id, audit_id, project, event) in rows {
            match event::payload(conn, &event, audit_id, project) {
                Ok(body) => {
                    conn.prepare_cached(
                        "UPDATE webhook_deliveries SET deferred_audit_id=NULL, payload=?2 WHERE id=?1",
                    )?.execute(params![id, body])?;
                    budget.charge(receiver, 1, body.len() as i64);
                }
                Err(err) if invalid_event(&err) => {
                    warn!(project, event, audit_id, "invalid webhook event");
                    conn.execute(
                        "UPDATE webhook_deliveries SET deferred_audit_id=NULL, status='failed',
                         error='invalid event data at audit row ' || ?2 WHERE id=?1",
                        params![id, audit_id],
                    )?;
                }
                Err(err) => return Err(err),
            }
            prepared += 1;
            if budget.full() || prepared == BATCH {
                return Ok(prepared);
            }
            if budget.saturated(receiver) {
                break;
            }
        }
    }
    Ok(prepared)
}

fn ingest(pool: &DbPool) -> Result<bool, LificError> {
    // A read-only check keeps idle instances from taking the writer or
    // touching the WAL. Re-read the cursor under BEGIN IMMEDIATE below.
    let ready: bool = pool.read_for_upkeep(|conn| conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM webhook_settings WHERE url IS NOT NULL)
            AND (EXISTS (SELECT 1 FROM audit_log WHERE id > (SELECT cursor FROM webhook_state WHERE id=1))
                 OR EXISTS (SELECT 1 FROM webhook_deliveries WHERE deferred_audit_id IS NOT NULL))",
        [], |r| r.get(0)))?;
    if !ready {
        return Ok(false);
    }
    pool.transaction(|tx| {
        let mut budget = Budget::read(tx)?;
        if budget.full() {
            return Ok(false);
        }
        let batch = read_batch(tx)?;
        for m in &batch {
            if let Some(project) = m.project
                && let Some(event) = m.event
                && let Some(target) = settings::resolve(tx, Some(project))?
                && target.accepts(event, m.id)
            {
                tx.prepare_cached(
                    "INSERT INTO webhook_deliveries(project_id,via_instance,event,deferred_audit_id)
                     VALUES (?1,?2,?3,?4)",
                )?.execute(params![project, target.via_instance, event, m.id])?;
            }
        }
        if let Some(last) = batch.last() {
            tx.execute(
                "UPDATE webhook_state SET cursor = ?1 WHERE id = 1",
                [last.id],
            )?;
        }
        let prepared = prepare_bodies(tx, &mut budget)?;
        Ok((batch.len() == BATCH || prepared == BATCH) && !budget.full())
    })
}

struct Delivery {
    id: i64,
    event: String,
    body: String,
    attempts: usize,
    target: settings::Target,
}

/// A short lease lets another process recover an interrupted send. The
/// receiver can de-duplicate by delivery id if we crash after a 2xx.
fn claim(pool: &DbPool) -> Result<Option<Delivery>, LificError> {
    let ready: bool = pool.read_for_upkeep(|conn| {
        conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM webhook_deliveries
         WHERE status='pending' AND payload IS NOT NULL AND next_attempt <= unixepoch())",
            [],
            |r| r.get(0),
        )
    })?;
    if !ready {
        return Ok(None);
    }
    pool.transaction(|tx| {
        let row = tx
            .query_row(
                "UPDATE webhook_deliveries SET next_attempt = unixepoch()+60, leased=1
             WHERE id = (SELECT d.id FROM webhook_deliveries d
                WHERE d.status='pending' AND d.payload IS NOT NULL AND d.next_attempt <= unixepoch()
                  AND (SELECT count(*) FROM webhook_deliveries active
                       WHERE active.status='pending' AND active.leased=1
                         AND active.next_attempt > unixepoch() AND active.receiver IS d.receiver) < ?1
                ORDER BY next_attempt, id LIMIT 1)
             RETURNING id, project_id, event, payload, attempts",
                [PARALLEL_REQUESTS / 2],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()?;
        let Some((id, project, event, body, attempts)) = row else {
            return Ok(None);
        };
        let Some(target) = settings::resolve(tx, project)? else {
            tx.execute(
                "UPDATE webhook_deliveries SET status='cancelled', payload=NULL WHERE id=?1",
                [id],
            )?;
            return Ok(None);
        };
        Ok(Some(Delivery {
            id,
            event,
            body,
            attempts,
            target,
        }))
    })
}

fn record(
    pool: &DbPool,
    id: i64,
    attempts: usize,
    result: Result<u16, &'static str>,
) -> Result<(), LificError> {
    let (status, delay) = match result {
        Ok(200..=299) => ("delivered", 0),
        _ if attempts < RETRIES.len() => ("pending", RETRIES[attempts]),
        _ => ("failed", 0),
    };
    let changed = pool.transaction(|tx| {
        Ok(tx.execute(
            "UPDATE webhook_deliveries SET status=?2, next_attempt=unixepoch()+?3, leased=0,
                http_status=?4, error=?5, attempts=attempts+1,
                payload=CASE WHEN ?2='pending' THEN payload END
             WHERE id=?1 AND status='pending' AND attempts=?6",
            params![id, status, delay, result.ok(), result.err(), attempts],
        )?)
    })?;
    if changed > 0 && status == "failed" {
        warn!(id, ?result, "webhook delivery failed after all attempts");
    }
    Ok(())
}

async fn deliver(pool: DbPool, job: Delivery, config: Policy) -> Result<(), LificError> {
    let result = transport::send(
        &job.target.url,
        &job.target.secret,
        job.id,
        &job.event,
        &job.body,
        config.allow_private_targets,
    )
    .await;
    spawn_blocking(move || record(&pool, job.id, job.attempts, result))
        .await
        .map_err(|e| LificError::Internal(e.to_string()))?
}

/// Whether there is anything to poll for: a webhook to feed, or a delivery
/// left from one that was removed. Most instances have neither.
fn in_use(pool: &DbPool) -> Result<bool, LificError> {
    pool.read_for_upkeep(|conn| conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM webhook_settings WHERE url IS NOT NULL)
             OR EXISTS (SELECT 1 FROM webhook_deliveries WHERE status='pending' AND payload IS NOT NULL)
             OR EXISTS (SELECT 1 FROM webhook_deliveries WHERE deferred_audit_id IS NOT NULL)",
        [], |r| r.get(0)))
}

/// Start working right away on a webhook that was just saved.
pub(crate) fn wake() {
    SAVED.notify_waiters();
}

/// Return once there is something to poll for.
async fn wait_until_used(pool: &DbPool) {
    loop {
        // Listening before looking, so a save in between isn't missed.
        let saved = SAVED.notified();
        tokio::pin!(saved);
        saved.as_mut().enable();
        let db = pool.clone();
        match spawn_blocking(move || in_use(&db)).await {
            Ok(Ok(false)) => {}
            // On an error, let the poll that follows run into it and say so.
            _ => return,
        }
        let _ = tokio::time::timeout(POLL_UNUSED, saved).await;
    }
}

pub(crate) fn start(pool: DbPool, config: Policy) {
    let intake = pool.clone();
    tokio::spawn(async move {
        loop {
            wait_until_used(&intake).await;
            let db = intake.clone();
            match spawn_blocking(move || ingest(&db)).await {
                Ok(Ok(true)) => continue,
                Ok(Ok(false)) => {}
                err => warn!(?err, "webhook intake failed; will retry"),
            }
            tokio::time::sleep(POLL).await;
        }
    });
    tokio::spawn(async move {
        let mut sends = tokio::task::JoinSet::new();
        loop {
            if sends.is_empty() {
                wait_until_used(&pool).await;
            }
            while sends.len() < PARALLEL_REQUESTS {
                let db = pool.clone();
                match spawn_blocking(move || claim(&db)).await {
                    Ok(Ok(Some(job))) => {
                        sends.spawn(deliver(pool.clone(), job, config));
                    }
                    Ok(Ok(None)) => break,
                    Ok(Err(e)) => {
                        warn!(error = %e, "could not claim webhook delivery");
                        break;
                    }
                    Err(e) => {
                        warn!(error = %e, "webhook worker stopped");
                        break;
                    }
                }
            }
            tokio::select! {
                Some(result) = sends.join_next(), if !sends.is_empty() => {
                    if !matches!(result, Ok(Ok(()))) {
                        warn!(?result, "webhook delivery interrupted; lease will expire");
                    }
                }
                _ = tokio::time::sleep(POLL) => {}
            }
        }
    });
}

#[cfg(test)]
mod tests;
