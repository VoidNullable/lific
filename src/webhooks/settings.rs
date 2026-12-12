use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use super::{event::EVENTS, transport};
use crate::{db::page_audit::last_audit_id, error::LificError};

/// A URL and its key are one unit. A project can override the events for
/// the instance receiver, but it can never read or reuse that receiver's key.
#[derive(serde::Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Settings {
    mode: String,
    url: Option<String>,
    secret: Option<String>,
    events: Option<Vec<String>>,
    #[serde(skip)]
    after_audit_id: i64,
}

pub(super) struct Target {
    pub url: String,
    pub secret: String,
    pub via_instance: bool,
    events: Option<Vec<String>>,
    after_audit_id: i64,
}

impl Target {
    pub fn accepts(&self, event: &str, audit_id: i64) -> bool {
        audit_id > self.after_audit_id
            && self
                .events
                .as_ref()
                .is_none_or(|list| list.iter().any(|name| name == event))
    }
}

fn load(conn: &Connection, project: Option<i64>) -> Result<Settings, LificError> {
    let settings = conn.prepare_cached(
        "SELECT mode, url, secret, events, after_audit_id FROM webhook_settings WHERE project_id IS ?1",
    )?.query_row([project], |r| {
        let events: Option<String> = r.get(3)?;
        Ok(Settings {
            mode: r.get(0)?,
            url: r.get(1)?,
            secret: r.get(2)?,
            events: events.map(|s| serde_json::from_str(&s)).transpose().map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, Box::new(e))
            })?,
            after_audit_id: r.get(4)?,
        })
    }).optional()?;
    Ok(settings.unwrap_or_else(|| Settings {
        mode: if project.is_some() { "inherit" } else { "off" }.into(),
        url: None,
        secret: None,
        events: None,
        after_audit_id: 0,
    }))
}

pub(super) fn resolve(
    conn: &Connection,
    project: Option<i64>,
) -> Result<Option<Target>, LificError> {
    let mut own = load(conn, project)?;
    if own.mode == "off" {
        return Ok(None);
    }
    let via_instance = project.is_none() || own.url.is_none();
    if project.is_some() && (via_instance || own.events.is_none()) {
        let global = load(conn, None)?;
        if via_instance {
            own.url = global.url;
            own.secret = global.secret;
            own.after_audit_id = own.after_audit_id.max(global.after_audit_id);
        }
        own.events = own.events.or(global.events);
    }
    Ok(match (own.url, own.secret) {
        (Some(url), Some(secret)) => Some(Target {
            url,
            secret,
            via_instance,
            events: own.events,
            after_audit_id: own.after_audit_id,
        }),
        _ => None,
    })
}

pub(crate) fn save(
    conn: &Connection,
    project: Option<i64>,
    mut input: Settings,
    allow_private: bool,
) -> Result<(), LificError> {
    let old = load(conn, project)?;
    match input.mode.as_str() {
        "custom" => {
            if let Some(events) = &input.events
                && (events.is_empty()
                    || events.len() > EVENTS.len()
                    || events.iter().any(|e| !EVENTS.contains(&e.as_str())))
            {
                return Err(LificError::BadRequest(
                    "choose at least one supported webhook event".into(),
                ));
            }
            if let Some(url) = &input.url {
                transport::validate_url(url, allow_private)?;
                if input.secret.is_none() && input.url == old.url {
                    input.secret = old.secret.clone();
                }
                if !input.secret.as_ref().is_some_and(|key| {
                    (32..=128).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_graphic())
                }) {
                    return Err(LificError::BadRequest(
                        "supply a signing secret of 32 to 128 printable ASCII characters without spaces for this URL".into(),
                    ));
                }
            } else if project.is_none() || input.secret.is_some() {
                return Err(LificError::BadRequest("a webhook URL is required".into()));
            }
        }
        "inherit" | "off" if input.mode == "off" || project.is_some() => {
            input.url = None;
            input.secret = None;
            input.events = None;
        }
        _ => return Err(LificError::BadRequest("invalid webhook mode".into())),
    }

    input.after_audit_id = old.after_audit_id;
    if input == old {
        return Ok(());
    }
    // A newly configured receiver must not get old audit history, including
    // unsent retries addressed to its predecessor. Updating the instance
    // receiver leaves independent project receivers alone.
    let high = last_audit_id(conn)?;
    conn.execute(
        "UPDATE webhook_deliveries SET status = 'cancelled', payload = NULL, deferred_audit_id = NULL,
             error = 'settings changed'
         WHERE status = 'pending' AND
            ((?1 IS NULL AND via_instance = 1) OR project_id = ?1)",
        [project],
    )?;
    conn.execute(
        "UPDATE webhook_state SET cursor = ?1 WHERE id = 1
         AND NOT EXISTS (SELECT 1 FROM webhook_settings WHERE url IS NOT NULL)",
        [high],
    )?;
    let events = input.events.map(|events| json!(events).to_string());
    conn.execute(
        "INSERT INTO webhook_settings(project_id, mode, url, secret, events, after_audit_id)
         VALUES (?1,?2,?3,?4,?5,?6)
         ON CONFLICT DO UPDATE SET mode=excluded.mode, url=excluded.url, secret=excluded.secret,
            events=excluded.events, after_audit_id=excluded.after_audit_id",
        params![project, input.mode, input.url, input.secret, events, high],
    )?;
    Ok(())
}

pub(crate) fn describe(conn: &Connection, project: Option<i64>) -> Result<Value, LificError> {
    let own = load(conn, project)?;
    let filter = if project.is_some() {
        "project_id = ?1"
    } else {
        "via_instance = 1"
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT id, event, status, attempts, http_status, error, created_at
         FROM webhook_deliveries WHERE {filter} ORDER BY id DESC LIMIT 25"
    ))?;
    let deliveries = stmt
        .query_map(rusqlite::params_from_iter(project), |row| {
            Ok(json!({
                "id": row.get::<_,i64>(0)?,
                "event": row.get::<_,String>(1)?,
                "status": row.get::<_,String>(2)?,
                "attempts": row.get::<_,i64>(3)?,
                "http_status": row.get::<_,Option<i64>>(4)?,
                "error": row.get::<_,Option<String>>(5)?,
                "created_at": row.get::<_,String>(6)?,
            }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!({
        "mode": own.mode, "url": own.url, "events": own.events, "has_secret": own.secret.is_some(),
        "available_events": EVENTS, "enabled": resolve(conn, project)?.is_some(),
        "deliveries": deliveries,
    }))
}
