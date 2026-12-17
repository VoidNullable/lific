//! REST surface for Milestones (migration 081). Reads use the project's read
//! gate, writes need Maintainer on the Milestone's project. A Milestone holds
//! only Issues, Plans and Features of its own project, so no second project
//! is ever involved in a check. Blockers from projects the caller cannot
//! read are left out of responses.

use axum::{
    Extension,
    extract::{Json, Path, Query, State},
};

use crate::authz;
use crate::db::queries::milestones;
use crate::db::{DbPool, models::*};
use crate::error::LificError;
use crate::realtime::{RealtimeEvent, RealtimeHub};

use super::idempotency;
use super::{with_read, with_write};
use crate::db::queries::op_keys::{OpKey, Stored, Written};

type Identity = Option<crate::resolve_caller::ResolvedIdentity>;

fn require_milestone_role(db: &DbPool, identity: &Identity, id: i64) -> Result<i64, LificError> {
    let project_id = with_read(db, |conn| milestones::milestone_project_id(conn, id))?;
    authz::require_role(db, identity, project_id, Role::Maintainer)?;
    Ok(project_id)
}

fn actor(identity: &Identity) -> Option<i64> {
    identity.as_ref().map(|identity| identity.user.id)
}

/// Drop blockers in projects the caller cannot read.
fn visible(
    db: &DbPool,
    identity: &Identity,
    milestone: Milestone,
) -> Result<Milestone, LificError> {
    with_read(db, |conn| visible_on(conn, identity, milestone))
}

fn visible_on(
    conn: &rusqlite::Connection,
    identity: &Identity,
    mut milestone: Milestone,
) -> Result<Milestone, LificError> {
    if milestone
        .issues
        .iter()
        .all(|issue| issue.blocked_by.is_empty())
    {
        return Ok(milestone);
    }
    if let Some(readable) = authz::readable_project_ids_conn(conn, identity)? {
        for issue in &mut milestone.issues {
            issue
                .blocked_by
                .retain(|blocker| readable.contains(&blocker.project_id));
        }
    }
    Ok(milestone)
}

/// Cache only the caller's view. A retry must also respect any loss of
/// access to a blocking project since the original write.
fn write_once(
    db: &DbPool,
    identity: &Identity,
    realtime: &RealtimeHub,
    project_id: i64,
    key: Option<&OpKey>,
    write: impl FnOnce(&rusqlite::Connection) -> Result<Milestone, LificError>,
) -> Result<Written<Milestone>, LificError> {
    let written = db.transaction(|conn| {
        authz::require_role_conn(conn, identity, project_id, Role::Maintainer)?;
        if let Some(stored) = idempotency::replay(conn, key)? {
            let Stored::Result(body) = stored else {
                return Ok(Written::Replayed(Stored::TooLarge));
            };
            let original = serde_json::from_str(&body)
                .map_err(|e| LificError::Internal(format!("reading stored milestone: {e}")))?;
            let filtered = visible_on(conn, identity, original)?;
            let body = serde_json::to_string(&filtered)
                .map_err(|e| LificError::Internal(format!("replaying milestone: {e}")))?;
            return Ok(Written::Replayed(Stored::Result(body)));
        }
        let milestone = visible_on(conn, identity, write(conn)?)?;
        idempotency::record(conn, key, &milestone)?;
        Ok(Written::Fresh(milestone))
    })?;
    if matches!(written, Written::Fresh(_)) {
        realtime.send(RealtimeEvent::ProjectUpdated { project_id });
    }
    Ok(written)
}

pub(super) async fn list_milestones(
    State(db): State<DbPool>,
    Extension(identity): Extension<Identity>,
    Query(q): Query<ListMilestonesQuery>,
) -> Result<Json<Vec<Milestone>>, LificError> {
    if let Some(project_id) = q.project_id {
        authz::require_read(&db, &identity, project_id)?;
        return with_read(&db, |conn| milestones::list_milestones(conn, &q)).map(Json);
    }
    let readable = authz::readable_project_ids(&db, &identity)?;
    with_read(&db, |conn| {
        milestones::list_visible_milestones(conn, &q, readable.as_ref())
    })
    .map(Json)
}

pub(super) async fn get_milestone(
    State(db): State<DbPool>,
    Extension(identity): Extension<Identity>,
    Path(id): Path<i64>,
) -> Result<Json<Milestone>, LificError> {
    let project_id = with_read(&db, |conn| milestones::milestone_project_id(conn, id))?;
    authz::require_read(&db, &identity, project_id)?;
    let milestone = with_read(&db, |conn| milestones::get_milestone(conn, id))?;
    Ok(Json(visible(&db, &identity, milestone)?))
}

pub(super) async fn resolve_milestone(
    State(db): State<DbPool>,
    Extension(identity): Extension<Identity>,
    Path(identifier): Path<String>,
) -> Result<Json<Milestone>, LificError> {
    let id = with_read(&db, |conn| {
        milestones::resolve_milestone_identifier(conn, &identifier)
    })?;
    let project_id = with_read(&db, |conn| milestones::milestone_project_id(conn, id))?;
    authz::require_read(&db, &identity, project_id)?;
    let milestone = with_read(&db, |conn| milestones::get_milestone(conn, id))?;
    Ok(Json(visible(&db, &identity, milestone)?))
}

/// GET /api/milestones/{id}/plans/{plan_id}/preview — the Issues a Plan's
/// steps would offer, so the chosen work can be reviewed before it is added.
pub(super) async fn plan_preview(
    State(db): State<DbPool>,
    Extension(identity): Extension<Identity>,
    Path((id, plan_id)): Path<(i64, i64)>,
) -> Result<Json<MilestonePlanPreview>, LificError> {
    let project_id = with_read(&db, |conn| milestones::milestone_project_id(conn, id))?;
    authz::require_read(&db, &identity, project_id)?;
    with_read(&db, |conn| milestones::plan_preview(conn, id, plan_id)).map(Json)
}

pub(super) async fn create_milestone(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    headers: axum::http::HeaderMap,
    Json(input): Json<CreateMilestone>,
) -> Result<Written<Milestone>, LificError> {
    let op_key = idempotency::key(&identity, &headers, "rest.create_milestone", &input)?;
    write_once(
        &db,
        &identity,
        &realtime,
        input.project_id,
        op_key.as_ref(),
        |conn| milestones::create_milestone(conn, &input),
    )
}

pub(super) async fn update_milestone(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    Path(id): Path<i64>,
    Json(input): Json<UpdateMilestone>,
) -> Result<Json<Milestone>, LificError> {
    let project_id = require_milestone_role(&db, &identity, id)?;
    let milestone = with_write(&db, |conn| milestones::update_milestone(conn, id, &input))?;
    realtime.send(RealtimeEvent::ProjectUpdated { project_id });
    Ok(Json(visible(&db, &identity, milestone)?))
}

pub(super) async fn delete_milestone(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, LificError> {
    let project_id = require_milestone_role(&db, &identity, id)?;
    with_write(&db, |conn| milestones::delete_milestone(conn, id))?;
    realtime.send(RealtimeEvent::ProjectUpdated { project_id });
    Ok(Json(serde_json::json!({"deleted": true})))
}

/// Run one scope or status write and answer with the whole milestone.
fn write_and_read(
    db: &DbPool,
    identity: &Identity,
    realtime: &RealtimeHub,
    id: i64,
    write: impl FnOnce(&rusqlite::Connection) -> Result<bool, LificError>,
) -> Result<Json<Milestone>, LificError> {
    let project_id = require_milestone_role(db, identity, id)?;
    let (milestone, changed) = db.transaction(|conn| {
        let changed = write(conn)?;
        Ok((milestones::get_milestone(conn, id)?, changed))
    })?;
    if changed {
        realtime.send(RealtimeEvent::ProjectUpdated { project_id });
    }
    Ok(Json(visible(db, identity, milestone)?))
}

/// POST /api/milestones/{id}/issues — pick one Issue directly. Picking it
/// again changes nothing and answers the same.
pub(super) async fn add_issue(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    Path(id): Path<i64>,
    Json(input): Json<AddMilestoneIssue>,
) -> Result<Json<Milestone>, LificError> {
    let issue_id = input.issue_id;
    let response = write_and_read(&db, &identity, &realtime, id, |conn| {
        milestones::add_issue(conn, id, issue_id)
    })?;
    realtime.send(RealtimeEvent::IssueUpdated {
        project_id: response.project_id,
        issue_id,
    });
    Ok(response)
}

/// DELETE /api/milestones/{id}/issues/{issue_id} — take the Issue out of
/// scope by every path.
pub(super) async fn remove_issue(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    Path((id, issue_id)): Path<(i64, i64)>,
) -> Result<Json<Milestone>, LificError> {
    let response = write_and_read(&db, &identity, &realtime, id, |conn| {
        milestones::remove_issue(conn, id, issue_id).map(|()| true)
    })?;
    realtime.send(RealtimeEvent::IssueUpdated {
        project_id: response.project_id,
        issue_id,
    });
    Ok(response)
}

/// POST /api/milestones/{id}/plans — link a Plan and choose work from its
/// steps (see [`milestones::add_plan`]).
pub(super) async fn add_plan(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    Path(id): Path<i64>,
    Json(input): Json<AddMilestonePlan>,
) -> Result<Json<Milestone>, LificError> {
    write_and_read(&db, &identity, &realtime, id, |conn| {
        milestones::add_plan(conn, id, input.plan_id, input.issue_ids.as_deref())
    })
}

pub(super) async fn remove_plan(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    Path((id, plan_id)): Path<(i64, i64)>,
) -> Result<Json<Milestone>, LificError> {
    write_and_read(&db, &identity, &realtime, id, |conn| {
        milestones::remove_plan(conn, id, plan_id).map(|()| true)
    })
}

/// POST /api/milestones/{id}/features — link a Feature, choosing only the
/// Issues named in `issue_ids`.
pub(super) async fn add_feature(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    Path(id): Path<i64>,
    Json(input): Json<AddMilestoneFeature>,
) -> Result<Json<Milestone>, LificError> {
    write_and_read(&db, &identity, &realtime, id, |conn| {
        milestones::add_feature(conn, id, input.feature_id, &input.issue_ids)
    })
}

pub(super) async fn remove_feature(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    Path((id, feature_id)): Path<(i64, i64)>,
) -> Result<Json<Milestone>, LificError> {
    write_and_read(&db, &identity, &realtime, id, |conn| {
        milestones::remove_feature(conn, id, feature_id).map(|()| true)
    })
}

/// GET /api/milestones/{id}/checks/{check_id} — one check with every
/// recorded outcome and its evidence, newest first.
pub(super) async fn get_check(
    State(db): State<DbPool>,
    Extension(identity): Extension<Identity>,
    Path((id, check_id)): Path<(i64, i64)>,
) -> Result<Json<MilestoneCheck>, LificError> {
    let project_id = with_read(&db, |conn| milestones::milestone_project_id(conn, id))?;
    authz::require_read(&db, &identity, project_id)?;
    with_read(&db, |conn| {
        milestones::checks::get_check(conn, id, check_id)
    })
    .map(Json)
}

/// POST /api/milestones/{id}/checks — add a check (required unless
/// `required: false`).
pub(super) async fn create_check(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    Path(id): Path<i64>,
    Json(input): Json<CreateMilestoneCheck>,
) -> Result<Json<Milestone>, LificError> {
    write_and_read(&db, &identity, &realtime, id, |conn| {
        milestones::checks::create_check(conn, id, &input).map(|_| true)
    })
}

pub(super) async fn update_check(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    Path((id, check_id)): Path<(i64, i64)>,
    Json(input): Json<UpdateMilestoneCheck>,
) -> Result<Json<Milestone>, LificError> {
    write_and_read(&db, &identity, &realtime, id, |conn| {
        milestones::checks::update_check(conn, id, check_id, &input).map(|()| true)
    })
}

pub(super) async fn delete_check(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    Path((id, check_id)): Path<(i64, i64)>,
) -> Result<Json<Milestone>, LificError> {
    write_and_read(&db, &identity, &realtime, id, |conn| {
        milestones::checks::delete_check(conn, id, check_id).map(|()| true)
    })
}

/// POST /api/milestones/{id}/checks/{check_id}/results — record an outcome
/// with optional evidence; the caller is the verifier. A retry carrying the
/// same Idempotency-Key gets the first answer back instead of a second row.
pub(super) async fn record_result(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    headers: axum::http::HeaderMap,
    Path((id, check_id)): Path<(i64, i64)>,
    Json(input): Json<RecordMilestoneCheckResult>,
) -> Result<Written<Milestone>, LificError> {
    let project_id = require_milestone_role(&db, &identity, id)?;
    let op_key = idempotency::key(
        &identity,
        &headers,
        "rest.record_milestone_check",
        &serde_json::json!({"milestone_id": id, "check_id": check_id, "input": &input}),
    )?;
    let verifier = actor(&identity);
    write_once(
        &db,
        &identity,
        &realtime,
        project_id,
        op_key.as_ref(),
        |conn| {
            milestones::checks::record_result(conn, id, check_id, &input, verifier)?;
            milestones::get_milestone(conn, id)
        },
    )
}

#[derive(Clone, Copy)]
enum Transition {
    Activate,
    Complete,
    Cancel,
}

impl Transition {
    fn operation(self) -> &'static str {
        match self {
            Self::Activate => "rest.activate_milestone",
            Self::Complete => "rest.complete_milestone",
            Self::Cancel => "rest.cancel_milestone",
        }
    }
}

/// Activate, complete or cancel. Each refuses a second run with 409, so a
/// retry can never take a second baseline or overwrite preserved figures; a
/// retry carrying the same Idempotency-Key gets the first answer back.
fn transition(
    db: DbPool,
    realtime: RealtimeHub,
    identity: Identity,
    headers: axum::http::HeaderMap,
    id: i64,
    transition: Transition,
) -> Result<Written<Milestone>, LificError> {
    let project_id = require_milestone_role(&db, &identity, id)?;
    let op_key = idempotency::key(
        &identity,
        &headers,
        transition.operation(),
        &serde_json::json!({"milestone_id": id}),
    )?;
    let actor = actor(&identity);
    write_once(
        &db,
        &identity,
        &realtime,
        project_id,
        op_key.as_ref(),
        |conn| {
            match transition {
                Transition::Activate => milestones::activate(conn, id, actor)?,
                Transition::Complete => milestones::complete(conn, id, actor)?,
                Transition::Cancel => milestones::cancel(conn, id, actor)?,
            }
            milestones::get_milestone(conn, id)
        },
    )
}

/// POST /api/milestones/{id}/activate — take the baseline. Planned only.
pub(super) async fn activate(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    headers: axum::http::HeaderMap,
    Path(id): Path<i64>,
) -> Result<Written<Milestone>, LificError> {
    transition(db, realtime, identity, headers, id, Transition::Activate)
}

/// POST /api/milestones/{id}/complete — close an active milestone and
/// preserve its figures. Never happens on its own.
pub(super) async fn complete(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    headers: axum::http::HeaderMap,
    Path(id): Path<i64>,
) -> Result<Written<Milestone>, LificError> {
    transition(db, realtime, identity, headers, id, Transition::Complete)
}

/// POST /api/milestones/{id}/cancel — close a planned or active milestone
/// and preserve its figures.
pub(super) async fn cancel(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    headers: axum::http::HeaderMap,
    Path(id): Path<i64>,
) -> Result<Written<Milestone>, LificError> {
    transition(db, realtime, identity, headers, id, Transition::Cancel)
}

#[cfg(test)]
mod tests;
