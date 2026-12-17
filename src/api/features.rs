//! REST surface for Features (migration 080). Reads use the project's read
//! gate, writes need Maintainer on the Feature's project. A Feature links
//! only Issues and Plans of its own project, so no second project is ever
//! involved in a check.

use axum::{
    Extension,
    extract::{Json, Path, Query, State},
};

use crate::authz;
use crate::db::queries::features;
use crate::db::{DbPool, models::*};
use crate::error::LificError;
use crate::realtime::{RealtimeEvent, RealtimeHub};

use super::idempotency;
use super::{with_read, with_write};
use crate::db::queries::op_keys::Written;

type Identity = Option<crate::resolve_caller::ResolvedIdentity>;

/// The caller a description's attachments are kept for.
fn attachment_actor(identity: &Identity) -> Result<AttachmentActor, LificError> {
    let user = super::require_user(identity)?;
    Ok(AttachmentActor::Authenticated(CommentActor::from(&user)))
}

fn require_feature_role(db: &DbPool, identity: &Identity, id: i64) -> Result<i64, LificError> {
    let project_id = with_read(db, |conn| features::feature_project_id(conn, id))?;
    authz::require_role(db, identity, project_id, Role::Maintainer)?;
    Ok(project_id)
}

pub(super) async fn list_features(
    State(db): State<DbPool>,
    Extension(identity): Extension<Identity>,
    Query(q): Query<ListFeaturesQuery>,
) -> Result<Json<Vec<Feature>>, LificError> {
    if let Some(project_id) = q.project_id {
        authz::require_read(&db, &identity, project_id)?;
        return with_read(&db, |conn| features::list_features(conn, &q)).map(Json);
    }
    let visible = authz::readable_project_ids(&db, &identity)?;
    with_read(&db, |conn| {
        features::list_visible_features(conn, &q, visible.as_ref())
    })
    .map(Json)
}

pub(super) async fn get_feature(
    State(db): State<DbPool>,
    Extension(identity): Extension<Identity>,
    Path(id): Path<i64>,
) -> Result<Json<Feature>, LificError> {
    let feature = with_read(&db, |conn| features::get_feature(conn, id))?;
    authz::require_read(&db, &identity, feature.project_id)?;
    Ok(Json(feature))
}

pub(super) async fn resolve_feature(
    State(db): State<DbPool>,
    Extension(identity): Extension<Identity>,
    Path(identifier): Path<String>,
) -> Result<Json<Feature>, LificError> {
    let feature = with_read(&db, |conn| {
        let id = features::resolve_feature_identifier(conn, &identifier)?;
        features::get_feature(conn, id)
    })?;
    authz::require_read(&db, &identity, feature.project_id)?;
    Ok(Json(feature))
}

pub(super) async fn create_feature(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    headers: axum::http::HeaderMap,
    Json(input): Json<CreateFeature>,
) -> Result<Written<Feature>, LificError> {
    authz::require_role(&db, &identity, input.project_id, Role::Maintainer)?;
    let actor = attachment_actor(&identity)?;
    let op_key = idempotency::key(&identity, &headers, "rest.create_feature", &input)?;
    let written = db.transaction(|conn| {
        // Re-check on the connection that keeps the description's
        // attachments, so the role deciding what may be kept cannot go stale
        // between the check and the write (the issue and page routes do the
        // same).
        authz::require_role_conn(conn, &identity, input.project_id, Role::Maintainer)?;
        if let Some(stored) = idempotency::replay(conn, op_key.as_ref())? {
            return Ok(Written::Replayed(stored));
        }
        let feature = features::create_feature_as(conn, &input, actor)?;
        idempotency::record(conn, op_key.as_ref(), &feature)?;
        Ok(Written::Fresh(feature))
    })?;
    let Written::Fresh(feature) = written else {
        return Ok(written);
    };
    realtime.send(RealtimeEvent::ProjectUpdated {
        project_id: feature.project_id,
    });
    for issue in &feature.issues {
        realtime.send(RealtimeEvent::IssueUpdated {
            project_id: feature.project_id,
            issue_id: issue.id,
        });
    }
    Ok(Written::Fresh(feature))
}

pub(super) async fn update_feature(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    Path(id): Path<i64>,
    Json(input): Json<UpdateFeature>,
) -> Result<Json<Feature>, LificError> {
    let project_id = require_feature_role(&db, &identity, id)?;
    let actor = attachment_actor(&identity)?;
    let feature = db.transaction(|conn| {
        authz::require_role_conn(
            conn,
            &identity,
            features::feature_project_id(conn, id)?,
            Role::Maintainer,
        )?;
        features::update_feature_as(conn, id, &input, actor)
    })?;
    realtime.send(RealtimeEvent::ProjectUpdated { project_id });
    Ok(Json(feature))
}

pub(super) async fn delete_feature(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, LificError> {
    let project_id = require_feature_role(&db, &identity, id)?;
    with_write(&db, |conn| features::delete_feature(conn, id))?;
    realtime.send(RealtimeEvent::ProjectUpdated { project_id });
    Ok(Json(serde_json::json!({"deleted": true})))
}

#[derive(Debug, serde::Deserialize)]
pub(super) struct LinkIssueRequest {
    pub issue_id: i64,
}

#[derive(Debug, serde::Deserialize)]
pub(super) struct LinkPlanRequest {
    pub plan_id: i64,
}

/// POST /api/features/{id}/issues — link one Issue. Linking an Issue that is
/// already linked changes nothing and answers the same.
pub(super) async fn link_issue(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    Path(id): Path<i64>,
    Json(input): Json<LinkIssueRequest>,
) -> Result<Json<Feature>, LificError> {
    let project_id = require_feature_role(&db, &identity, id)?;
    let (feature, changed) = with_write(&db, |conn| {
        let changed = features::link_issue(conn, id, input.issue_id)?;
        Ok((features::get_feature(conn, id)?, changed))
    })?;
    if changed {
        realtime.send(RealtimeEvent::ProjectUpdated { project_id });
        realtime.send(RealtimeEvent::IssueUpdated {
            project_id,
            issue_id: input.issue_id,
        });
    }
    Ok(Json(feature))
}

pub(super) async fn unlink_issue(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    Path((id, issue_id)): Path<(i64, i64)>,
) -> Result<Json<Feature>, LificError> {
    let project_id = require_feature_role(&db, &identity, id)?;
    let feature = with_write(&db, |conn| {
        features::unlink_issue(conn, id, issue_id)?;
        features::get_feature(conn, id)
    })?;
    realtime.send(RealtimeEvent::ProjectUpdated { project_id });
    realtime.send(RealtimeEvent::IssueUpdated {
        project_id,
        issue_id,
    });
    Ok(Json(feature))
}

/// POST /api/features/{id}/plans — link one Plan. The Issues in its steps
/// are not linked by this.
pub(super) async fn link_plan(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    Path(id): Path<i64>,
    Json(input): Json<LinkPlanRequest>,
) -> Result<Json<Feature>, LificError> {
    let project_id = require_feature_role(&db, &identity, id)?;
    let (feature, changed) = with_write(&db, |conn| {
        let changed = features::link_plan(conn, id, input.plan_id)?;
        Ok((features::get_feature(conn, id)?, changed))
    })?;
    if changed {
        realtime.send(RealtimeEvent::ProjectUpdated { project_id });
    }
    Ok(Json(feature))
}

pub(super) async fn unlink_plan(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Identity>,
    Path((id, plan_id)): Path<(i64, i64)>,
) -> Result<Json<Feature>, LificError> {
    let project_id = require_feature_role(&db, &identity, id)?;
    let feature = with_write(&db, |conn| {
        features::unlink_plan(conn, id, plan_id)?;
        features::get_feature(conn, id)
    })?;
    realtime.send(RealtimeEvent::ProjectUpdated { project_id });
    Ok(Json(feature))
}

#[cfg(test)]
mod tests;
