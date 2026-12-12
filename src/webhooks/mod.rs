//! Tail committed audit rows, including writes made outside the HTTP server.
//! Enqueue and advance the cursor in one transaction. Only delivery does I/O
//! outside SQLite, and it never borrows a connection while waiting on HTTP.
mod event;
mod settings;
mod transport;

pub(crate) use settings::{Settings, describe, save};

use std::time::Duration;

use crate::{config::Config, db::DbPool, error::LificError, server::Reachability};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;
use tokio::task::spawn_blocking;
use tracing::warn;

const POLL: Duration = Duration::from_secs(2);
// Limit cursor progress, not the fields included in a single delivery.
const BATCH: usize = 64;
// Apply backpressure to intake rather than drop events. The next payload may
// cross the byte threshold so even a single very large page can make progress.
const MAX_PENDING: i64 = 4096;
const MAX_PENDING_BYTES: i64 = 64 * 1024 * 1024;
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

struct Budget {
    count: i64,
    bytes: i64,
}

impl Budget {
    fn read(conn: &Connection) -> rusqlite::Result<Self> {
        // octet_length reads the record header without loading the payload.
        conn.query_row(
            "SELECT count(*), COALESCE(sum(octet_length(payload)),0)
             FROM webhook_deliveries WHERE status='pending'",
            [],
            |row| {
                Ok(Self {
                    count: row.get(0)?,
                    bytes: row.get(1)?,
                })
            },
        )
    }

    fn full(&self) -> bool {
        self.count >= MAX_PENDING || self.bytes >= MAX_PENDING_BYTES
    }
}

fn enqueue(
    conn: &Connection,
    project: Option<i64>,
    via_instance: bool,
    event: &str,
    payload: &str,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT INTO webhook_deliveries(project_id,via_instance,event,payload) VALUES (?1,?2,?3,?4)",
    )?.execute(params![project, via_instance, event, payload])?;
    Ok(())
}

pub(crate) fn send_test(conn: &Connection, project: Option<i64>) -> Result<(), LificError> {
    let target = settings::resolve(conn, project)?.ok_or_else(|| {
        LificError::BadRequest("configure a webhook before sending a test".into())
    })?;
    if Budget::read(conn)?.full() {
        return Err(LificError::Unavailable(
            "webhook delivery queue is full".into(),
        ));
    }
    let payload = json!({"event": "webhook.test", "project_id": project}).to_string();
    enqueue(conn, project, target.via_instance, "webhook.test", &payload)?;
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
                    | Error::Utf8Error(_)
            )
    )
}

fn ingest(pool: &DbPool) -> Result<bool, LificError> {
    // A read-only check keeps idle instances from taking the writer or
    // touching the WAL. Re-read the cursor under BEGIN IMMEDIATE below.
    let ready: bool = pool.read()?.query_row(
        "SELECT EXISTS (SELECT 1 FROM webhook_settings WHERE url IS NOT NULL)
            AND EXISTS (SELECT 1 FROM audit_log WHERE id > (SELECT cursor FROM webhook_state WHERE id=1))",
        [], |r| r.get(0),
    )?;
    if !ready {
        return Ok(false);
    }
    pool.transaction(|tx| {
        let mut budget = Budget::read(tx)?;
        let mut cursor = None;
        let batch = read_batch(tx)?;
        for m in &batch {
            if budget.full() {
                break;
            }
            if let Some(project) = m.project
                && let Some(event) = m.event
                && let Some(target) = settings::resolve(tx, Some(project))?
                && target.accepts(event, m.id)
            {
                match event::payload(tx, event, m.id, project) {
                    Ok(payload) => {
                        enqueue(tx, Some(project), target.via_instance, event, &payload)?;
                        budget.count += 1;
                        budget.bytes += payload.len() as i64;
                    }
                    Err(err) if invalid_event(&err) => {
                        warn!(project, event, audit_id = m.id, "invalid webhook event");
                        tx.execute(
                            "INSERT INTO webhook_deliveries(project_id,via_instance,event,status,error)
                             VALUES (?1,?2,?3,'failed','invalid event data at audit row ' || ?4)",
                            params![project, target.via_instance, event, m.id],
                        )?;
                    }
                    Err(err) => return Err(err),
                }
            }
            cursor = Some(m.id);
        }
        if let Some(id) = cursor {
            tx.execute("UPDATE webhook_state SET cursor = ?1 WHERE id = 1", [id])?;
        }
        Ok(batch.len() == BATCH && !budget.full())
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
    let ready: bool = pool.read()?.query_row(
        "SELECT EXISTS (SELECT 1 FROM webhook_deliveries
         WHERE status='pending' AND next_attempt <= unixepoch())",
        [],
        |row| row.get(0),
    )?;
    if !ready {
        return Ok(None);
    }
    pool.transaction(|tx| {
        let row = tx
            .query_row(
                "UPDATE webhook_deliveries SET next_attempt = unixepoch()+60
             WHERE id = (SELECT id FROM webhook_deliveries
                WHERE status='pending' AND next_attempt <= unixepoch()
                ORDER BY next_attempt, id LIMIT 1)
             RETURNING id, project_id, event, payload, attempts",
                [],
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
            "UPDATE webhook_deliveries SET status=?2, next_attempt=unixepoch()+?3,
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

pub(crate) fn start(pool: DbPool, config: Policy) {
    let intake = pool.clone();
    tokio::spawn(async move {
        loop {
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
