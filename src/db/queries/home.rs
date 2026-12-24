//! LIF-507: the Home dashboard's cross-project aggregates, in one read.
//!
//! Home used to assemble everything from capped list calls. These numbers
//! are counts over every open issue the caller can see, so a 500-row page
//! would quietly undercount them; they are computed here instead, over
//! `issues`, `issue_assignees`, `issue_relations`, `issue_waits` and
//! `audit_log`, with the caller's project filter applied in Rust.
//!
//! "Agent" means a bot account (`users.is_bot`). A person's own MCP key is
//! a person.
//!
//! Days are the caller's local days: the client sends its offset from UTC
//! and every per-day series shifts stored UTC timestamps by it.

use std::collections::{HashMap, HashSet};

use chrono::{Duration, NaiveDate, NaiveDateTime, NaiveTime};
use rusqlite::{Connection, params};
use serde::Serialize;

use crate::db::models::IssueClaim;
use crate::error::LificError;

const QUEUE_ROWS: usize = 7;

/// Days in the open-work trend, ending today.
pub const TREND_DAYS: i64 = 90;
/// Days in the caller's closure heatmap: twelve weeks, ending today.
pub const HEATMAP_DAYS: i64 = 84;
/// Widest real UTC offset is +14:00, so this bounds a client's `tz`.
const MAX_TZ_MINUTES: i32 = 14 * 60;

/// Age buckets, youngest first: key and exclusive upper bound in days.
const AGE_BUCKETS: [(&str, Option<i64>); 5] = [
    ("week", Some(7)),
    ("month", Some(28)),
    ("quarter", Some(91)),
    ("half", Some(182)),
    ("older", None),
];

#[derive(Debug, Serialize)]
pub struct HomeOverview {
    /// Open (not done or cancelled) issues across visible projects.
    pub open_total: i64,
    /// Open issues by days since created, youngest bucket first.
    pub age_buckets: Vec<AgeBucket>,
    /// Highest ranked ready work (To Do, unassigned, unblocked, unclaimed).
    /// The full count is the sum of the agent_ready buckets, incremented in
    /// the same pass.
    pub agent_queue: Vec<QueueIssue>,
    /// Open issues at the end of each of the last [`TREND_DAYS`] + 1 days.
    pub open_trend: Vec<DayCount>,
    /// Open count and most recent audit entry per project that has either.
    pub projects: Vec<ProjectPulse>,
    /// What agents and people opened and closed after `since`. Absent when
    /// the request named no `since`.
    pub since: Option<SinceSummary>,
    /// Issues the caller or one of their bots moved to done, per day.
    pub my_done: Vec<DayCount>,
    /// LIF-525: open issues someone holds a live claim on, most recently
    /// claimed first.
    pub claims: Vec<ClaimedIssue>,
}

#[derive(Debug, Serialize)]
pub struct QueueIssue {
    pub id: i64,
    pub project_id: i64,
    pub identifier: String,
    pub title: String,
    pub priority: String,
    pub created_at: String,
    pub updated_at: String,
    pub score: f64,
}

/// Priority, age and idle time in whole UTC days, as on Project Overview.
fn importance(priority: &str, status: &str, age: i64, idle: i64) -> f64 {
    let weight = match priority {
        "urgent" => 100.,
        "high" => 55.,
        "medium" => 25.,
        "low" => 10.,
        _ => 4.,
    };
    let multiplier = match status {
        "todo" => 1.25,
        "active" => 1.15,
        _ => 1.,
    };
    (weight + age as f64 * 0.5 + idle as f64 * 0.6) * multiplier
}

fn days_since(now: NaiveDateTime, timestamp: &str) -> i64 {
    parse_ts(timestamp).map_or(0, |date| (now - date).num_days().max(0))
}

/// The team queue never recommends someone's live claim, including the
/// reader's own. A claim alone does not make the issue blocked.
fn team_work_sql() -> String {
    format!(
        "SELECT i.project_id, i.priority, i.status, i.created_at,
                i.id IN (SELECT issue_id FROM issue_assignees),
                {}, {}, {}, i.id, i.updated_at, p.identifier, i.sequence, i.title
           FROM issues i JOIN projects p ON p.id = i.project_id
          WHERE i.deleted_at IS NULL AND i.status NOT IN ('done', 'cancelled')",
        super::issues::HAS_BLOCKER,
        super::issues::holding_wait_sql("?1"),
        super::claims::held_by_other_sql("i", "?2", None)
    )
}

#[derive(Debug, Serialize)]
pub struct TeamHolds {
    pub blocked: bool,
    pub waiting: bool,
    pub claimed: bool,
}

impl TeamHolds {
    fn read(row: &rusqlite::Row) -> rusqlite::Result<Self> {
        let blocker: bool = row.get(5)?;
        let waiting = row.get(6)?;
        Ok(Self {
            blocked: blocker || waiting,
            waiting,
            claimed: row.get(7)?,
        })
    }

    /// LIF-579: only committed work is ready for an agent. Backlog stays
    /// open, and counts toward open totals, but is not recommended.
    fn ready(&self, status: &str, needs_human: bool) -> bool {
        status == "todo" && !needs_human && !self.blocked && !self.claimed
    }
}

#[derive(Debug, Serialize)]
pub struct WorkState {
    #[serde(flatten)]
    pub holds: TeamHolds,
    pub ready: bool,
    pub score: f64,
}

/// Eligibility may depend on a private blocker. Only return the state of
/// the local target; visible endpoints come from list_project_relations.
pub fn project_work(
    conn: &Connection,
    project_id: i64,
) -> Result<HashMap<i64, WorkState>, LificError> {
    let now = super::claims::now();
    let mut stmt = conn.prepare_cached(&format!("{} AND i.project_id = ?3", team_work_sql()))?;
    let rows = stmt.query_map(
        params![
            super::waits::today_text(),
            now.format("%Y-%m-%d %H:%M:%S").to_string(),
            project_id
        ],
        |row| {
            let priority: String = row.get(1)?;
            let status: String = row.get(2)?;
            let age = days_since(now, &row.get::<_, String>(3)?);
            let idle = days_since(now, &row.get::<_, String>(9)?);
            let holds = TeamHolds::read(row)?;
            Ok((
                row.get(8)?,
                WorkState {
                    ready: holds.ready(&status, row.get(4)?),
                    score: importance(&priority, &status, age, idle),
                    holds,
                },
            ))
        },
    )?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// LIF-525: an open issue under a live claim, with its holder.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ClaimedIssue {
    pub issue_id: i64,
    pub project_id: i64,
    pub identifier: String,
    pub title: String,
    pub status: String,
    pub priority: String,
    pub claim: IssueClaim,
}

#[derive(Debug, Default, Serialize, PartialEq, Eq)]
pub struct AgeBucket {
    /// `week`, `month`, `quarter`, `half`, or `older`.
    pub key: &'static str,
    pub total: i64,
    pub urgent: i64,
    pub high: i64,
    pub medium: i64,
    pub low: i64,
    pub none: i64,
    /// To Do, unassigned, unblocked and not claimed: what an agent can pick
    /// up. Backlog is open but not ready.
    pub agent_ready: i64,
    /// Assigned to named people or marked for any person.
    pub needs_human: i64,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct DayCount {
    /// Local `YYYY-MM-DD`.
    pub date: String,
    pub count: i64,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ProjectPulse {
    pub project_id: i64,
    pub open: i64,
    /// UTC timestamp of the project's latest audit entry.
    pub last_activity: Option<String>,
}

#[derive(Debug, Default, Serialize, PartialEq, Eq)]
pub struct SinceSummary {
    pub agents_opened: i64,
    pub agents_closed: i64,
    pub people_opened: i64,
    pub people_closed: i64,
}

pub struct OverviewInput<'a> {
    /// The caller's project filter (`None` = every project).
    pub visible: Option<&'a HashSet<i64>>,
    /// The caller, for the closure heatmap. `None` leaves it all zeros.
    pub user_id: Option<i64>,
    /// Count opens and closes after this instant (ISO 8601, UTC).
    pub since: Option<&'a str>,
    /// The caller's offset from UTC in minutes, east positive.
    pub tz_minutes: i32,
    /// Current UTC time, injected so tests can pin it.
    pub now: NaiveDateTime,
}

pub fn overview(conn: &Connection, input: &OverviewInput) -> Result<HomeOverview, LificError> {
    let tz = input.tz_minutes.clamp(-MAX_TZ_MINUTES, MAX_TZ_MINUTES);
    let today = (input.now + Duration::minutes(tz as i64)).date();
    let visible = |pid: Option<i64>| match (input.visible, pid) {
        (None, _) => true,
        (Some(set), Some(pid)) => set.contains(&pid),
        (Some(_), None) => false,
    };

    let mut buckets: Vec<AgeBucket> = AGE_BUCKETS
        .iter()
        .map(|(key, _)| AgeBucket {
            key,
            ..Default::default()
        })
        .collect();
    let mut open_by_project: HashMap<i64, i64> = HashMap::new();
    let mut open_total = 0;
    let mut agent_queue: Vec<QueueIssue> = Vec::with_capacity(QUEUE_ROWS + 1);
    let mut trend = OpenTrend::new(input.now, tz, today);

    let today_text = super::waits::today_text();
    let mut stmt = conn.prepare_cached(&team_work_sql())?;
    let now_text = input.now.format("%Y-%m-%d %H:%M:%S").to_string();
    let mut rows = stmt.query(params![today_text, now_text])?;
    while let Some(row) = rows.next()? {
        let project_id = row.get(0)?;
        if !visible(Some(project_id)) {
            continue;
        }
        let priority: String = row.get(1)?;
        let status: String = row.get(2)?;
        let created_at: String = row.get(3)?;
        let needs_human: bool = row.get(4)?;
        let holds = TeamHolds::read(row)?;
        open_total += 1;
        trend.add(parse_ts(&created_at), None);
        *open_by_project.entry(project_id).or_default() += 1;

        let age = days_since(input.now, &created_at);
        let index = AGE_BUCKETS
            .iter()
            .position(|(_, bound)| bound.is_none_or(|limit| age < limit))
            .unwrap_or(AGE_BUCKETS.len() - 1);
        let bucket = &mut buckets[index];
        bucket.total += 1;
        match priority.as_str() {
            "urgent" => bucket.urgent += 1,
            "high" => bucket.high += 1,
            "medium" => bucket.medium += 1,
            "low" => bucket.low += 1,
            _ => bucket.none += 1,
        }
        if needs_human {
            bucket.needs_human += 1;
        } else if holds.ready(&status, needs_human) {
            bucket.agent_ready += 1;
            let id = row.get(8)?;
            let updated_at: String = row.get(9)?;
            let score = importance(&priority, &status, age, days_since(input.now, &updated_at));
            // Rank every eligible row, retaining only the seven best. The
            // stable issue id breaks ties regardless of the query plan.
            let rank =
                agent_queue.partition_point(|q| q.score > score || (q.score == score && q.id < id));
            if rank < QUEUE_ROWS {
                let project: String = row.get(10)?;
                let sequence: i64 = row.get(11)?;
                agent_queue.insert(
                    rank,
                    QueueIssue {
                        id,
                        project_id,
                        identifier: format!("{project}-{sequence}"),
                        title: row.get(12)?,
                        priority,
                        created_at,
                        updated_at,
                        score,
                    },
                );
                agent_queue.truncate(QUEUE_ROWS);
            }
        }
    }

    let mut my_done = MyDone::new(conn, input.user_id, tz, today)?;
    let mut last_change: HashMap<i64, NaiveDateTime> = HashMap::new();
    let history_from = trend.history_from();
    each_status_change(conn, history_from, |change| {
        let latest = last_change.entry(change.issue_id).or_insert(change.at);
        *latest = change.at.max(*latest);
        if visible(change.project_id) {
            my_done.add(&change);
        }
    })?;
    add_closed_issues(conn, &visible, &mut trend, &last_change)?;

    Ok(HomeOverview {
        open_total,
        age_buckets: buckets,
        agent_queue,
        open_trend: trend.days(),
        projects: project_pulse(conn, &visible, open_by_project)?,
        since: match input.since {
            Some(since) => Some(since_summary(conn, &visible, since)?),
            None => None,
        },
        my_done: my_done.days(),
        claims: live_claims(conn, &visible, &now_text)?,
    })
}

fn live_claims(
    conn: &Connection,
    visible: &dyn Fn(Option<i64>) -> bool,
    now: &str,
) -> Result<Vec<ClaimedIssue>, LificError> {
    let mut stmt = conn.prepare_cached(
        "SELECT i.id, i.project_id, p.identifier || '-' || i.sequence, i.title, i.status,
                i.priority, c.user_id, u.username, u.display_name, c.worker,
                c.claimed_at, c.expires_at, o.username
           FROM issue_claims c
           JOIN issues i ON i.id = c.issue_id
           JOIN projects p ON p.id = i.project_id
           JOIN users u ON u.id = c.user_id
           LEFT JOIN users o ON o.id = u.owner_id
          WHERE c.expires_at > ?1 AND i.deleted_at IS NULL
            AND i.status NOT IN ('done', 'cancelled')
          ORDER BY c.claimed_at DESC, i.id",
    )?;
    let rows = stmt.query_map(params![now], |row| {
        Ok(ClaimedIssue {
            issue_id: row.get(0)?,
            project_id: row.get(1)?,
            identifier: row.get(2)?,
            title: row.get(3)?,
            status: row.get(4)?,
            priority: row.get(5)?,
            claim: IssueClaim {
                user_id: row.get(6)?,
                username: row.get(7)?,
                display_name: row
                    .get::<_, Option<String>>(8)?
                    .filter(|name| !name.is_empty()),
                owner_username: row.get(12)?,
                worker: row.get(9)?,
                claimed_at: row.get(10)?,
                expires_at: row.get(11)?,
            },
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        let claimed = row?;
        if visible(Some(claimed.project_id)) {
            out.push(claimed);
        }
    }
    Ok(out)
}

/// Stored timestamps are `YYYY-MM-DD HH:MM:SS` (UTC), sometimes with
/// fractional seconds.
pub(super) fn parse_ts(ts: &str) -> Option<NaiveDateTime> {
    let head = ts.get(..19).unwrap_or(ts);
    parse_plain_ts(head.as_bytes()).or_else(|| {
        NaiveDateTime::parse_from_str(&head.replace('T', " "), "%Y-%m-%d %H:%M:%S").ok()
    })
}

/// The stored form without chrono's format interpreter, which costs more
/// than reading the row: these pages parse thousands of timestamps.
fn parse_plain_ts(ts: &[u8]) -> Option<NaiveDateTime> {
    let ts: &[u8; 19] = ts.try_into().ok()?;
    if [ts[4], ts[7], ts[13], ts[16]] != *b"--::" || !matches!(ts[10], b' ' | b'T') {
        return None;
    }
    let number = |range: std::ops::Range<usize>| {
        ts[range].iter().try_fold(0u32, |n, digit| {
            digit
                .is_ascii_digit()
                .then(|| n * 10 + u32::from(digit - b'0'))
        })
    };
    NaiveDate::from_ymd_opt(number(0..4)? as i32, number(5..7)?, number(8..10)?)?.and_hms_opt(
        number(11..13)?,
        number(14..16)?,
        number(17..19)?,
    )
}

/// Open count at the end of each local day. An issue is open from its
/// creation until the latest status change that closed it, which is the
/// same "latest transition" reading `queries::insights` uses: an issue
/// reopened since is open now and was counted closed nowhere. A closed
/// issue with no status history (imported that way) closes at its last
/// update.
struct OpenTrend {
    first: NaiveDate,
    /// Each local day's end in UTC, oldest first, capped at now for today.
    ends: Vec<NaiveDateTime>,
    /// Change in the open count from the day before.
    steps: Vec<i64>,
}

impl OpenTrend {
    fn new(now: NaiveDateTime, tz: i32, today: NaiveDate) -> Self {
        let first = today - Duration::days(TREND_DAYS);
        let offset = Duration::minutes(tz as i64);
        let ends: Vec<_> = (1..=TREND_DAYS + 1)
            .map(|k| {
                let end = (first + Duration::days(k)).and_time(NaiveTime::MIN) - offset;
                end.min(now)
            })
            .collect();
        Self {
            first,
            steps: vec![0; ends.len()],
            ends,
        }
    }

    /// An issue that closed before this UTC day isn't on the chart: it is
    /// over a day earlier than the first point in any time zone.
    fn history_from(&self) -> NaiveDate {
        self.first - Duration::days(1)
    }

    fn add(&mut self, created: Option<NaiveDateTime>, closed: Option<NaiveDateTime>) {
        let Some(created) = created else { return };
        let opens = self.ends.partition_point(|end| *end < created);
        let closes = closed.map_or(self.ends.len(), |closed| {
            self.ends.partition_point(|end| *end < closed)
        });
        if opens < closes {
            self.steps[opens] += 1;
            if let Some(step) = self.steps.get_mut(closes) {
                *step -= 1;
            }
        }
    }

    fn days(self) -> Vec<DayCount> {
        let mut count = 0;
        self.steps
            .into_iter()
            .zip(0..)
            .map(|(step, k)| {
                count += step;
                day_count(self.first + Duration::days(k), count)
            })
            .collect()
    }
}

fn day_count(day: NaiveDate, count: i64) -> DayCount {
    DayCount {
        date: day.format("%Y-%m-%d").to_string(),
        count,
    }
}

struct StatusChange {
    issue_id: i64,
    /// The issue's project at the time.
    project_id: Option<i64>,
    actor: Option<i64>,
    done: bool,
    at: NaiveDateTime,
}

/// Every issue status change since the start of `from` (UTC), in one pass
/// for the trend and the heatmap: finding these rows is most of Home's cost.
fn each_status_change(
    conn: &Connection,
    from: NaiveDate,
    mut each: impl FnMut(StatusChange),
) -> Result<(), LificError> {
    let mut stmt = conn.prepare_cached(
        // Reads only `idx_audit_status`. The `+` keeps SQLite from going
        // through the history of every issue ever by the entity index.
        "SELECT a.entity_id, a.project_id, a.actor_user_id, a.new_value IS 'done', a.ts
           FROM audit_log a
          WHERE a.ts >= ?1 AND +a.entity_type = 'issue' AND a.field = 'status'",
    )?;
    let mut rows = stmt.query(params![from.format("%Y-%m-%d").to_string()])?;
    while let Some(row) = rows.next()? {
        if let Some(at) = read_ts(row, 4)? {
            each(StatusChange {
                issue_id: row.get(0)?,
                project_id: row.get(1)?,
                actor: row.get(2)?,
                done: row.get(3)?,
                at,
            });
        }
    }
    Ok(())
}

/// A timestamp column, without copying its text.
pub(super) fn read_ts(
    row: &rusqlite::Row,
    column: usize,
) -> rusqlite::Result<Option<NaiveDateTime>> {
    Ok(row.get_ref(column)?.as_str().ok().and_then(parse_ts))
}

/// `last_change` holds the latest status change of each issue that had one
/// since [`OpenTrend::history_from`].
fn add_closed_issues(
    conn: &Connection,
    visible: &dyn Fn(Option<i64>) -> bool,
    trend: &mut OpenTrend,
    last_change: &HashMap<i64, NaiveDateTime>,
) -> Result<(), LificError> {
    let history_from = trend.history_from().and_time(NaiveTime::MIN);
    let mut stmt = conn.prepare_cached(
        "SELECT i.id, i.project_id, i.created_at, i.updated_at FROM issues i
          WHERE i.deleted_at IS NULL AND i.status IN ('done', 'cancelled')",
    )?;
    let mut has_history = conn.prepare_cached(
        "SELECT 1 FROM audit_log a
          WHERE a.entity_type = 'issue' AND a.entity_id = ?1 AND a.field = 'status'",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        if !visible(row.get(1)?) {
            continue;
        }
        let id: i64 = row.get(0)?;
        let closed = match last_change.get(&id) {
            Some(at) => Some(*at),
            None => {
                let updated = read_ts(row, 3)?;
                // With no status change since `history_from`, it closed
                // before that or, without any history, at this update.
                if updated.is_some_and(|at| at < history_from) || has_history.exists([id])? {
                    continue;
                }
                updated
            }
        };
        trend.add(read_ts(row, 2)?, closed);
    }
    Ok(())
}

fn project_pulse(
    conn: &Connection,
    visible: &dyn Fn(Option<i64>) -> bool,
    mut open: HashMap<i64, i64>,
) -> Result<Vec<ProjectPulse>, LificError> {
    // Steps from project to project in the index and takes each one's newest
    // row, instead of reading the whole history. History is written as it
    // happens, except an imported project's, which arrives with its original
    // timestamps from another machine's clock: there the latest one counts.
    let mut stmt = conn.prepare_cached(
        "WITH RECURSIVE p(id) AS (
             SELECT MIN(project_id) FROM audit_log
             UNION ALL
             SELECT (SELECT MIN(project_id) FROM audit_log WHERE project_id > p.id)
               FROM p WHERE p.id IS NOT NULL
         )
         SELECT p.id,
                CASE WHEN p.id IN (SELECT project_id FROM project_archive_provenance)
                     THEN (SELECT MAX(a.ts) FROM audit_log a WHERE a.project_id = p.id)
                     ELSE (SELECT a.ts FROM audit_log a WHERE a.project_id = p.id
                            ORDER BY a.id DESC LIMIT 1)
                END
           FROM p WHERE p.id IS NOT NULL",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (project_id, ts) = row?;
        if !visible(Some(project_id)) {
            continue;
        }
        out.push(ProjectPulse {
            project_id,
            open: open.remove(&project_id).unwrap_or(0),
            last_activity: Some(ts),
        });
    }
    out.extend(open.into_iter().map(|(project_id, open)| ProjectPulse {
        project_id,
        open,
        last_activity: None,
    }));
    out.sort_by_key(|p| p.project_id);
    Ok(out)
}

fn since_summary(
    conn: &Connection,
    visible: &dyn Fn(Option<i64>) -> bool,
    since: &str,
) -> Result<SinceSummary, LificError> {
    let since = parse_ts(since)
        .ok_or_else(|| LificError::BadRequest(format!("invalid since '{since}'")))?
        .format("%Y-%m-%d %H:%M:%S")
        .to_string();
    let mut stmt = conn.prepare_cached(
        "SELECT a.project_id, COALESCE(u.is_bot, 0),
                a.action = 'create', COUNT(*)
           FROM audit_log a LEFT JOIN users u ON u.id = a.actor_user_id
          WHERE a.ts > ?1 AND +a.entity_type = 'issue'
            AND (a.action = 'create'
                 OR (a.field = 'status' AND a.new_value IN ('done', 'cancelled')))
          GROUP BY a.project_id, 2, 3",
    )?;
    let rows = stmt.query_map(params![since], |row| {
        Ok((
            row.get::<_, Option<i64>>(0)?,
            row.get::<_, bool>(1)?,
            row.get::<_, bool>(2)?,
            row.get::<_, i64>(3)?,
        ))
    })?;
    let mut out = SinceSummary::default();
    for row in rows {
        let (project_id, is_bot, created, n) = row?;
        if !visible(project_id) {
            continue;
        }
        let slot = match (is_bot, created) {
            (true, true) => &mut out.agents_opened,
            (true, false) => &mut out.agents_closed,
            (false, true) => &mut out.people_opened,
            (false, false) => &mut out.people_closed,
        };
        *slot += n;
    }
    Ok(out)
}

/// Issues the caller or one of their bots moved to done, per local day.
struct MyDone {
    /// The caller and their bots.
    actors: Vec<i64>,
    offset: Duration,
    first: NaiveDate,
    counts: [i64; HEATMAP_DAYS as usize],
}

impl MyDone {
    fn new(
        conn: &Connection,
        user_id: Option<i64>,
        tz: i32,
        today: NaiveDate,
    ) -> Result<Self, LificError> {
        let mut actors: Vec<i64> = user_id.into_iter().collect();
        if let Some(user_id) = user_id {
            let mut stmt =
                conn.prepare_cached("SELECT id FROM users WHERE is_bot = 1 AND owner_id = ?1")?;
            for bot in stmt.query_map([user_id], |row| row.get(0))? {
                actors.push(bot?);
            }
        }
        Ok(Self {
            actors,
            offset: Duration::minutes(tz as i64),
            first: today - Duration::days(HEATMAP_DAYS - 1),
            counts: [0; HEATMAP_DAYS as usize],
        })
    }

    fn add(&mut self, change: &StatusChange) {
        if !change.done || !change.actor.is_some_and(|id| self.actors.contains(&id)) {
            return;
        }
        let day = ((change.at + self.offset).date() - self.first).num_days();
        if let Some(count) = usize::try_from(day)
            .ok()
            .and_then(|k| self.counts.get_mut(k))
        {
            *count += 1;
        }
    }

    fn days(self) -> Vec<DayCount> {
        self.counts
            .into_iter()
            .zip(0..)
            .map(|(count, k)| day_count(self.first + Duration::days(k), count))
            .collect()
    }
}

#[cfg(test)]
mod tests;
