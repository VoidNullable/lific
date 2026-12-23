use axum::{
    Extension,
    extract::{Json, Path, Query, State},
};

use crate::authz;
use crate::db::{DbPool, models::*};
use crate::error::LificError;
use crate::realtime::{RealtimeEvent, RealtimeHub};

use super::idempotency;
use super::{filter_visible, retain_visible_relations, with_read, with_write};
use crate::db::queries::op_keys::Written;

pub(super) async fn list_issues(
    State(db): State<DbPool>,
    Extension(identity): Extension<Option<crate::resolve_caller::ResolvedIdentity>>,
    headers: axum::http::HeaderMap,
    Query(mut q): Query<ListIssuesQuery>,
) -> Result<Json<Vec<Issue>>, LificError> {
    if q.assignee.is_some() {
        q.caller_user_id = caller_id(&db, &identity)?;
    }
    // LIF-525: workable leaves out what another worker holds.
    if q.workable == Some(true) && identity.is_some() {
        q.claimant = Some(rest_claimant(&identity, &headers)?);
    }
    if let Some(pid) = q.project_id {
        authz::require_read(&db, &identity, pid)?;
        let mut issues = with_read(&db, |conn| crate::db::queries::list_issues(conn, &q))?;
        retain_visible_relations(&db, &identity, &mut issues)?;
        return Ok(Json(issues));
    }
    // Cross-project list: filter instead of denying (LIF-197 scope item 2).
    let visible = authz::readable_project_ids(&db, &identity)?;
    let issues = with_read(&db, |conn| crate::db::queries::list_issues(conn, &q))?;
    let mut issues = filter_visible(issues, &visible, |i| Some(i.project_id));
    retain_visible_relations(&db, &identity, &mut issues)?;
    Ok(Json(issues))
}

/// LIF-147: the account `me` means. A bot's "me" is its owner, as in MCP.
fn caller_id(
    db: &DbPool,
    identity: &Option<crate::resolve_caller::ResolvedIdentity>,
) -> Result<Option<i64>, LificError> {
    let user = identity.as_ref().map(|identity| identity.user.clone());
    with_read(db, |conn| {
        Ok(authz::effective_user(conn, &user).map(|u| u.id))
    })
}

/// LIF-147: replace `me` in a requested assignment with the caller's
/// username, on the connection that writes it.
fn resolve_me(
    conn: &rusqlite::Connection,
    identity: &Option<crate::resolve_caller::ResolvedIdentity>,
    names: Option<&mut Vec<String>>,
) -> Result<(), LificError> {
    let Some(names) = names else {
        return Ok(());
    };
    let user = identity.as_ref().map(|identity| identity.user.clone());
    let caller = authz::effective_user(conn, &user).map(|u| u.username);
    crate::db::queries::assignees::resolve_me(names, caller.as_deref())
}

#[derive(Debug, serde::Deserialize)]
pub(super) struct AttentionQuery {
    /// Leave out issues held by another issue, except those with a wait on
    /// the caller.
    #[serde(default)]
    hide_blocked: bool,
}

/// LIF-147/LIF-506: what is waiting on the caller across every project they
/// can see. Open issues only (not done or cancelled), by priority and then
/// newest activity, at most [`ATTENTION_LIMIT`] per group.
pub(super) async fn my_attention(
    State(db): State<DbPool>,
    Extension(identity): Extension<Option<crate::resolve_caller::ResolvedIdentity>>,
    Query(query): Query<AttentionQuery>,
) -> Result<Json<crate::db::queries::assignees::Attention>, LificError> {
    super::require_user(&identity)?;
    let user_id = caller_id(&db, &identity)?
        .ok_or_else(|| LificError::Forbidden("authentication required".into()))?;
    let visible = authz::visible_project_ids(&db, &identity)?;
    let mut attention = with_read(&db, |conn| {
        crate::db::queries::assignees::attention(
            conn,
            user_id,
            visible.as_ref(),
            query.hide_blocked,
        )
    })?;
    for group in [
        &mut attention.assigned,
        &mut attention.human,
        &mut attention.waiting,
    ] {
        retain_visible_relations(&db, &identity, group)?;
    }
    Ok(Json(attention))
}

pub(super) async fn get_issue(
    State(db): State<DbPool>,
    Extension(identity): Extension<Option<crate::resolve_caller::ResolvedIdentity>>,
    Path(id): Path<i64>,
) -> Result<Json<Issue>, LificError> {
    let mut issue = with_read(&db, |conn| crate::db::queries::get_issue(conn, id))?;
    authz::require_read(&db, &identity, issue.project_id)?;
    retain_visible_relations(&db, &identity, std::slice::from_mut(&mut issue))?;
    Ok(Json(issue))
}

pub(super) async fn resolve_issue(
    State(db): State<DbPool>,
    Extension(identity): Extension<Option<crate::resolve_caller::ResolvedIdentity>>,
    Path(identifier): Path<String>,
) -> Result<Json<Issue>, LificError> {
    let issue = with_read(&db, |conn| {
        let id = crate::db::queries::resolve_identifier(conn, &identifier)?;
        crate::db::queries::get_issue(conn, id)
    })?;
    authz::require_read(&db, &identity, issue.project_id)?;
    let mut issue = issue;
    retain_visible_relations(&db, &identity, std::slice::from_mut(&mut issue))?;
    Ok(Json(issue))
}

pub(super) async fn create_issue(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Option<crate::resolve_caller::ResolvedIdentity>>,
    headers: axum::http::HeaderMap,
    Json(mut input): Json<CreateIssue>,
) -> Result<Written<Issue>, LificError> {
    authz::require_role(&db, &identity, input.project_id, Role::Maintainer)?;
    let user = super::require_user(&identity)?;
    let op_key = idempotency::key(&identity, &headers, "rest.create_issue", &input)?;
    // LIF-262/LIF-409: the description's attachment references are linked by
    // `create_issue` itself, inside its savepoint, with the caller's reach.
    input.attachments = AttachmentActor::Authenticated(CommentActor::from(&user));
    let written = db.transaction(|conn| {
        // The gate above ran on a read connection before this write began.
        // Re-run it here so the role that decides which attachment references
        // may be linked is read on the connection that writes those links,
        // inside one immediate transaction: no revocation can slip between.
        authz::require_role_conn(conn, &identity, input.project_id, Role::Maintainer)?;
        if let Some(stored) = idempotency::replay(conn, op_key.as_ref())? {
            return Ok(Written::Replayed(stored));
        }
        resolve_me(conn, &identity, input.assignees.as_mut())?;
        let issue = crate::db::queries::create_issue(conn, &input)?;
        idempotency::record(conn, op_key.as_ref(), &issue)?;
        Ok(Written::Fresh(issue))
    })?;
    let Written::Fresh(issue) = written else {
        return Ok(written);
    };
    realtime.send_with_seq(
        RealtimeEvent::IssueCreated {
            project_id: issue.project_id,
            issue_id: issue.id,
        },
        issue.seq,
    );
    Ok(Written::Fresh(issue))
}

pub(super) async fn update_issue(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Option<crate::resolve_caller::ResolvedIdentity>>,
    Path(id): Path<i64>,
    Json(input): Json<UpdateIssue>,
) -> Result<Json<Issue>, LificError> {
    let project_id = with_read(&db, |conn| crate::db::queries::get_issue(conn, id))?.project_id;
    authz::require_role(&db, &identity, project_id, Role::Maintainer)?;
    let mut issue = commit_issue_update(&db, &realtime, &identity, id, input)?;
    retain_visible_relations(&db, &identity, std::slice::from_mut(&mut issue))?;
    Ok(Json(issue))
}

/// The REST editor and commit-message hook share one authorized transaction
/// and one post-commit publication. Query-layer side effects (audit, status
/// transitions, attachment reconciliation and plan sync) cannot drift by caller.
pub(super) fn commit_issue_update(
    db: &DbPool,
    realtime: &RealtimeHub,
    identity: &Option<crate::resolve_caller::ResolvedIdentity>,
    id: i64,
    mut input: UpdateIssue,
) -> Result<Issue, LificError> {
    let user = super::require_user(identity)?;
    input.attachments = AttachmentActor::Authenticated(CommentActor::from(&user));
    let issue = db.transaction(|conn| {
        // Same recheck as the create path, against the issue's project as it
        // stands inside this transaction rather than as it read a moment ago.
        // An update cannot move an issue between projects, so reading it here
        // and writing below are the same project by construction.
        let project_id = crate::db::queries::get_issue(conn, id)?.project_id;
        authz::require_role_conn(conn, identity, project_id, Role::Maintainer)?;
        resolve_me(conn, identity, input.assignees.as_mut())?;
        // LIF-262: `update_issue` re-scans the stored description and
        // reconciles links in the same savepoint as the edit.
        crate::db::queries::update_issue(conn, id, &input)
    })?;
    realtime.send_with_seq(
        RealtimeEvent::IssueUpdated {
            project_id: issue.project_id,
            issue_id: issue.id,
        },
        issue.seq,
    );
    Ok(issue)
}

/// Optional body of `POST /api/issues/{id}/claim` and `/release` (LIF-525).
#[derive(Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ClaimRequest {
    /// Claim length, 1 to 1440 minutes (default 15). Claim only.
    pub minutes: Option<i64>,
}

impl ClaimRequest {
    /// An empty body is the defaults.
    fn parse(body: &[u8]) -> Result<Self, LificError> {
        if body.iter().all(u8::is_ascii_whitespace) {
            return Ok(Self::default());
        }
        serde_json::from_slice(body)
            .map_err(|error| LificError::BadRequest(format!("invalid claim body: {error}")))
    }
}

/// LIF-525: who a REST call claims as: the authenticated account, and the
/// worker its `X-Lific-Worker` or `Mcp-Session-Id` header names. The header
/// is the only source, so the list's `workable` filter, which reads the same
/// header, always agrees with the claim. Neither header means a claim tied
/// to the account alone.
fn rest_claimant(
    identity: &Option<crate::resolve_caller::ResolvedIdentity>,
    headers: &axum::http::HeaderMap,
) -> Result<Claimant, LificError> {
    let user = super::require_user(identity)?;
    Ok(Claimant {
        user_id: user.id,
        worker: crate::mcp::worker_from_headers(headers),
    })
}

/// LIF-525: `POST /api/issues/{id}/claim`. Hold the issue for the caller,
/// or extend the claim they hold; a todo or backlog issue becomes active. A
/// live claim held by someone else is refused with 409, naming the holder.
pub(super) async fn claim_issue(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Option<crate::resolve_caller::ResolvedIdentity>>,
    headers: axum::http::HeaderMap,
    Path(id): Path<i64>,
    body: axum::body::Bytes,
) -> Result<Json<Issue>, LificError> {
    let request = ClaimRequest::parse(&body)?;
    let minutes = crate::db::queries::claims::minutes(request.minutes)?;
    let claimant = rest_claimant(&identity, &headers)?;
    let project_id = with_read(&db, |conn| crate::db::queries::get_issue(conn, id))?.project_id;
    authz::require_role(&db, &identity, project_id, Role::Maintainer)?;
    let (issue, moved) = db.transaction(|conn| {
        let current = crate::db::queries::get_issue(conn, id)?;
        authz::require_role_conn(conn, &identity, current.project_id, Role::Maintainer)?;
        if matches!(current.status, Status::Done | Status::Cancelled) {
            return Err(LificError::BadRequest(format!(
                "{} is {}; only open issues can be claimed",
                current.identifier, current.status
            )));
        }
        crate::db::queries::claims::claim(conn, id, &current.identifier, &claimant, minutes)?;
        match crate::db::queries::claims::status_on_claim(current.status) {
            Some(status) => {
                let issue = crate::db::queries::update_issue(
                    conn,
                    id,
                    &UpdateIssue {
                        status: Some(status),
                        ..Default::default()
                    },
                )?;
                Ok((issue, true))
            }
            None => Ok((crate::db::queries::get_issue(conn, id)?, false)),
        }
    })?;
    publish_claim_change(&realtime, &issue, moved);
    let mut issue = issue;
    retain_visible_relations(&db, &identity, std::slice::from_mut(&mut issue))?;
    Ok(Json(issue))
}

/// LIF-525: `POST /api/issues/{id}/release`. End the caller's claim.
/// Releasing when nothing is held succeeds; a live claim held by someone
/// else is refused with 409.
pub(super) async fn release_issue(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Option<crate::resolve_caller::ResolvedIdentity>>,
    headers: axum::http::HeaderMap,
    Path(id): Path<i64>,
    body: axum::body::Bytes,
) -> Result<Json<Issue>, LificError> {
    let request = ClaimRequest::parse(&body)?;
    if request.minutes.is_some() {
        return Err(LificError::BadRequest(
            "minutes applies to claim only".into(),
        ));
    }
    let claimant = rest_claimant(&identity, &headers)?;
    let project_id = with_read(&db, |conn| crate::db::queries::get_issue(conn, id))?.project_id;
    authz::require_role(&db, &identity, project_id, Role::Maintainer)?;
    let issue = db.transaction(|conn| {
        let current = crate::db::queries::get_issue(conn, id)?;
        authz::require_role_conn(conn, &identity, current.project_id, Role::Maintainer)?;
        crate::db::queries::claims::release(conn, id, &current.identifier, &claimant)?;
        crate::db::queries::get_issue(conn, id)
    })?;
    publish_claim_change(&realtime, &issue, false);
    let mut issue = issue;
    retain_visible_relations(&db, &identity, std::slice::from_mut(&mut issue))?;
    Ok(Json(issue))
}

/// A claim alone writes no issue row, so its seq has not moved and a
/// replaying client would drop a seq-stamped event as a duplicate: send it
/// seq-less instead, as advice to refresh. A claim that also moved the
/// status wrote the row and gets the ordinary replayable event.
fn publish_claim_change(realtime: &RealtimeHub, issue: &Issue, wrote_row: bool) {
    let event = RealtimeEvent::IssueUpdated {
        project_id: issue.project_id,
        issue_id: issue.id,
    };
    if wrote_row {
        realtime.send_with_seq(event, issue.seq);
    } else {
        realtime.send(event);
    }
}

/// Body of `POST /api/issues/{id}/move` (LIF-487). The target is named by id
/// or by identifier; `module_id` must belong to the target.
#[derive(Debug, serde::Deserialize)]
pub(super) struct MoveIssueRequest {
    pub project_id: Option<i64>,
    pub project: Option<String>,
    pub module_id: Option<i64>,
}

/// LIF-487: move an issue to another project. It takes a new identifier and
/// the old one becomes an alias that keeps resolving. Writing to both projects
/// needs Maintainer on each.
pub(super) async fn move_issue_handler(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Option<crate::resolve_caller::ResolvedIdentity>>,
    Path(id): Path<i64>,
    Json(input): Json<MoveIssueRequest>,
) -> Result<Json<crate::db::queries::issue_move::MovedIssue>, LificError> {
    super::require_user(&identity)?;
    let (source, target) = with_read(&db, |conn| {
        let source = crate::db::queries::get_issue(conn, id)?.project_id;
        let target = match (input.project_id, input.project.as_deref()) {
            (Some(pid), _) => pid,
            (None, Some(identifier)) => {
                crate::db::queries::resolve_project_identifier(conn, identifier)?
            }
            (None, None) => {
                return Err(LificError::BadRequest(
                    "project_id or project is required".into(),
                ));
            }
        };
        Ok((source, target))
    })?;
    authz::require_role(&db, &identity, source, Role::Maintainer)?;
    authz::require_role(&db, &identity, target, Role::Maintainer)?;
    let moved = db.transaction(|conn| {
        // Recheck both gates on the writing connection, against the issue's
        // project as it stands inside this transaction.
        let source = crate::db::queries::get_issue(conn, id)?.project_id;
        authz::require_role_conn(conn, &identity, source, Role::Maintainer)?;
        authz::require_role_conn(conn, &identity, target, Role::Maintainer)?;
        crate::db::queries::issue_move::move_issue(
            conn,
            id,
            target,
            &crate::db::queries::issue_move::MoveIssue {
                module_id: input.module_id,
            },
        )
    })?;
    // Subscribers of the old project see the issue leave; subscribers of the
    // new one see it arrive.
    realtime.send_with_seq(
        RealtimeEvent::IssueDeleted {
            project_id: moved.previous_project_id,
            issue_id: moved.issue.id,
        },
        moved.issue.seq,
    );
    realtime.send_with_seq(
        RealtimeEvent::IssueCreated {
            project_id: moved.issue.project_id,
            issue_id: moved.issue.id,
        },
        moved.issue.seq,
    );
    let mut moved = moved;
    retain_visible_relations(&db, &identity, std::slice::from_mut(&mut moved.issue))?;
    Ok(Json(moved))
}

pub(super) async fn delete_issue_handler(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Option<crate::resolve_caller::ResolvedIdentity>>,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, LificError> {
    let project_id = with_read(&db, |conn| crate::db::queries::get_issue(conn, id))?.project_id;
    authz::require_role(&db, &identity, project_id, Role::Maintainer)?;
    let (issue, seq) = with_write(&db, |conn| {
        let issue = crate::db::queries::get_issue(conn, id)?;
        crate::db::queries::delete_issue(conn, id)?;
        // The tombstone's seq, not the pre-delete one (LIF-440).
        let seq = crate::db::queries::issue_seq(conn, id)?;
        Ok((issue, seq))
    })?;
    realtime.send_with_seq(
        RealtimeEvent::IssueDeleted {
            project_id: issue.project_id,
            issue_id: issue.id,
        },
        seq,
    );
    Ok(Json(serde_json::json!({"deleted": true})))
}

/// Undo a soft delete (LIF-438).
///
/// The issue is invisible to `get_issue` while tombstoned, so the project the
/// authorization gate needs comes from `deleted_issue_project_id`, the one read
/// that deliberately looks past the tombstone filter. Restoring revives the
/// comments that went down with the issue and re-indexes it for search, all
/// inside the single UPDATE below (migration 047's cascade triggers).
pub(super) async fn restore_issue_handler(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Option<crate::resolve_caller::ResolvedIdentity>>,
    Path(id): Path<i64>,
) -> Result<Json<Issue>, LificError> {
    let project_id = with_read(&db, |conn| {
        crate::db::queries::deleted_issue_project_id(conn, id)
    })?;
    authz::require_role(&db, &identity, project_id, Role::Maintainer)?;
    let issue = with_write(&db, |conn| crate::db::queries::restore_issue(conn, id))?;
    realtime.send_with_seq(
        RealtimeEvent::IssueCreated {
            project_id: issue.project_id,
            issue_id: issue.id,
        },
        issue.seq,
    );
    let mut issue = issue;
    retain_visible_relations(&db, &identity, std::slice::from_mut(&mut issue))?;
    Ok(Json(issue))
}

/// LIF-363: every relation edge inside one project, in one round trip. Feeds
/// the dependency-graph view; the client filters to `blocks` edges itself so
/// a future view mode (e.g. relates_to clusters) needs no new endpoint.
pub(super) async fn project_relations(
    State(db): State<DbPool>,
    Extension(identity): Extension<Option<crate::resolve_caller::ResolvedIdentity>>,
    Path(id): Path<i64>,
) -> Result<Json<Vec<ProjectRelation>>, LificError> {
    authz::require_read(&db, &identity, id)?;
    with_read(&db, |conn| {
        crate::db::queries::list_project_relations(conn, id)
    })
    .map(Json)
}

#[derive(serde::Deserialize)]
pub(super) struct LinkRequest {
    source: String,
    target: String,
    relation_type: String,
}

#[derive(serde::Deserialize)]
pub(super) struct UnlinkRequest {
    source: String,
    target: String,
}

#[derive(serde::Deserialize)]
pub(super) struct ReverseRequest {
    source: String,
    target: String,
}

pub(super) async fn link_issues(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Option<crate::resolve_caller::ResolvedIdentity>>,
    Json(input): Json<LinkRequest>,
) -> Result<Json<serde_json::Value>, LificError> {
    let (source, target) = with_read(&db, |conn| {
        let source_id = crate::db::queries::resolve_identifier(conn, &input.source)?;
        let target_id = crate::db::queries::resolve_identifier(conn, &input.target)?;
        Ok((
            crate::db::queries::get_issue(conn, source_id)?,
            crate::db::queries::get_issue(conn, target_id)?,
        ))
    })?;
    // Cross-project relation: the caller must be a Maintainer on BOTH sides
    // (LIF-197 scope item 3), even when source and target share a project.
    authz::require_role(&db, &identity, source.project_id, Role::Maintainer)?;
    authz::require_role(&db, &identity, target.project_id, Role::Maintainer)?;

    with_write(&db, |conn| {
        crate::db::queries::link_issues(conn, source.id, target.id, &input.relation_type)
    })?;
    realtime.send(RealtimeEvent::IssueLinked {
        project_id: source.project_id,
        issue_id: source.id,
    });
    realtime.send(RealtimeEvent::IssueLinked {
        project_id: target.project_id,
        issue_id: target.id,
    });
    Ok(Json(serde_json::json!({"linked": true})))
}

pub(super) async fn unlink_issues(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Option<crate::resolve_caller::ResolvedIdentity>>,
    Json(input): Json<UnlinkRequest>,
) -> Result<Json<serde_json::Value>, LificError> {
    let (source, target) = with_read(&db, |conn| {
        let source_id = crate::db::queries::resolve_identifier(conn, &input.source)?;
        let target_id = crate::db::queries::resolve_identifier(conn, &input.target)?;
        Ok((
            crate::db::queries::get_issue(conn, source_id)?,
            crate::db::queries::get_issue(conn, target_id)?,
        ))
    })?;
    authz::require_role(&db, &identity, source.project_id, Role::Maintainer)?;
    authz::require_role(&db, &identity, target.project_id, Role::Maintainer)?;

    with_write(&db, |conn| {
        crate::db::queries::unlink_issues(conn, source.id, target.id)
    })?;
    realtime.send(RealtimeEvent::IssueUnlinked {
        project_id: source.project_id,
        issue_id: source.id,
    });
    realtime.send(RealtimeEvent::IssueUnlinked {
        project_id: target.project_id,
        issue_id: target.id,
    });
    Ok(Json(serde_json::json!({"unlinked": true})))
}

/// LIF-413: flip an existing relation's direction in a single write.
///
/// The dependency graph did this client-side as unlink-then-link, so a failed
/// second call destroyed the relation outright. The swap now happens in one
/// savepoint: on any failure the original edge is still there. Gating matches
/// link/unlink (Maintainer on both endpoints' projects) and the emitted
/// events are exactly what the old two-call sequence produced, so every
/// listener invalidates the same way.
pub(super) async fn reverse_relation(
    State(db): State<DbPool>,
    Extension(realtime): Extension<RealtimeHub>,
    Extension(identity): Extension<Option<crate::resolve_caller::ResolvedIdentity>>,
    Json(input): Json<ReverseRequest>,
) -> Result<Json<serde_json::Value>, LificError> {
    let (source, target) = with_read(&db, |conn| {
        let source_id = crate::db::queries::resolve_identifier(conn, &input.source)?;
        let target_id = crate::db::queries::resolve_identifier(conn, &input.target)?;
        Ok((
            crate::db::queries::get_issue(conn, source_id)?,
            crate::db::queries::get_issue(conn, target_id)?,
        ))
    })?;
    authz::require_role(&db, &identity, source.project_id, Role::Maintainer)?;
    authz::require_role(&db, &identity, target.project_id, Role::Maintainer)?;

    with_write(&db, |conn| {
        crate::db::queries::reverse_relation(conn, source.id, target.id)
    })?;
    for (project_id, issue_id) in [
        (source.project_id, source.id),
        (target.project_id, target.id),
    ] {
        realtime.send(RealtimeEvent::IssueUnlinked {
            project_id,
            issue_id,
        });
        realtime.send(RealtimeEvent::IssueLinked {
            project_id,
            issue_id,
        });
    }
    Ok(Json(serde_json::json!({"reversed": true})))
}

#[cfg(test)]
mod tests {
    use crate::api::test_helpers::*;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    #[tokio::test]
    async fn issue_create_emits_realtime_event() {
        let test = test_app_with_realtime();
        let (project_id, _) = seed_project(&test.app).await;
        let mut events = test.realtime.subscribe();
        let body = serde_json::json!({
            "project_id": project_id,
            "title": "Fresh event",
        });

        let resp = json_post(&test.app, "/api/issues", body).await;

        assert_eq!(resp.status(), StatusCode::OK);
        let event = tokio::time::timeout(std::time::Duration::from_secs(1), events.recv())
            .await
            .unwrap()
            .unwrap();
        let axum::extract::ws::Message::Text(text) = event.message else {
            panic!("expected text realtime event");
        };
        let event: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(event["type"], "issue.created");
        assert_eq!(event["project_id"], project_id);
    }

    /// LIF-440: the event a mutation publishes carries the seq of the row it
    /// wrote, which is what makes it replayable to a reconnecting client. If
    /// this drifted, a resume would hand back a cursor that predates the write
    /// the client just saw.
    #[tokio::test]
    async fn issue_write_events_carry_the_row_seq() {
        let test = test_app_with_realtime();
        let (project_id, _) = seed_project(&test.app).await;
        let mut events = test.realtime.subscribe();

        let created = body_of(
            json_post(
                &test.app,
                "/api/issues",
                serde_json::json!({"project_id": project_id, "title": "Seq carrier"}),
            )
            .await,
        )
        .await;
        let id = created["id"].as_i64().unwrap();
        assert_eq!(next_event(&mut events).await["seq"], created["seq"]);

        let updated = body_of(
            json_put(
                &test.app,
                &format!("/api/issues/{id}"),
                serde_json::json!({"title": "Seq carrier, edited"}),
            )
            .await,
        )
        .await;
        assert!(updated["seq"].as_i64().unwrap() > created["seq"].as_i64().unwrap());
        assert_eq!(next_event(&mut events).await["seq"], updated["seq"]);

        // The delete event advertises the tombstone's seq, not the seq the
        // issue carried before it was deleted.
        let resp = json_delete(&test.app, &format!("/api/issues/{id}")).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let deleted = next_event(&mut events).await;
        assert_eq!(deleted["type"], "issue.deleted");
        assert!(deleted["seq"].as_i64().unwrap() > updated["seq"].as_i64().unwrap());
    }

    // ── LIF-487: move to another project ────

    #[tokio::test]
    async fn moved_issue_resolves_by_its_old_identifier() {
        let test = test_app_with_realtime();
        let (source, _) = seed_project(&test.app).await;
        let target = body_of(
            json_post(
                &test.app,
                "/api/projects",
                serde_json::json!({"name": "Other", "identifier": "OTH"}),
            )
            .await,
        )
        .await["id"]
            .as_i64()
            .unwrap();
        let created = body_of(
            json_post(
                &test.app,
                "/api/issues",
                serde_json::json!({"project_id": source, "title": "Wandering"}),
            )
            .await,
        )
        .await;
        let id = created["id"].as_i64().unwrap();
        let mut events = test.realtime.subscribe();

        let resp = json_post(
            &test.app,
            &format!("/api/issues/{id}/move"),
            serde_json::json!({"project": "OTH"}),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let moved = body_of(resp).await;
        assert_eq!(moved["previous_identifier"], "TST-1");
        assert_eq!(moved["issue"]["identifier"], "OTH-1");
        assert_eq!(moved["issue"]["project_id"], target);

        let left = next_event(&mut events).await;
        assert_eq!(left["type"], "issue.deleted");
        assert_eq!(left["project_id"], source);
        let arrived = next_event(&mut events).await;
        assert_eq!(arrived["type"], "issue.created");
        assert_eq!(arrived["project_id"], target);

        let resolved = json_get(&test.app, "/api/issues/resolve/TST-1").await;
        assert_eq!(resolved.status(), StatusCode::OK);
        let resolved = body_of(resolved).await;
        assert_eq!(resolved["id"], id);
        assert_eq!(resolved["identifier"], "OTH-1");
    }

    #[tokio::test]
    async fn move_needs_a_target_and_a_different_project() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        let (id, _) = seed_issue_with_seq(&app, project_id, "Staying").await;

        let resp = json_post(
            &app,
            &format!("/api/issues/{id}/move"),
            serde_json::json!({}),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

        let resp = json_post(
            &app,
            &format!("/api/issues/{id}/move"),
            serde_json::json!({"project_id": project_id}),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn move_needs_maintainer_on_both_projects() {
        use crate::db::models::{CreateProject, Role};

        let (db, _admin, _lead, maintainer, _viewer, _non_member, source) = setup_membership_test();
        let target = {
            let conn = db.write().unwrap();
            let target = crate::db::queries::create_project(
                &conn,
                &CreateProject {
                    name: "Destination".into(),
                    identifier: "DST".into(),
                    ..Default::default()
                },
            )
            .unwrap()
            .id;
            crate::db::queries::members::upsert_member(&conn, target, maintainer.id, Role::Viewer)
                .unwrap();
            target
        };
        let app = app_as_user(db.clone(), &maintainer);
        let (id, _) = seed_issue_with_seq(&app, source, "Gated").await;
        let uri = format!("/api/issues/{id}/move");

        let resp = json_post(&app, &uri, serde_json::json!({"project_id": target})).await;
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
        let still = body_of(json_get(&app, &format!("/api/issues/{id}")).await).await;
        assert_eq!(still["identifier"], "MEM-1");

        {
            let conn = db.write().unwrap();
            crate::db::queries::members::upsert_member(
                &conn,
                target,
                maintainer.id,
                Role::Maintainer,
            )
            .unwrap();
        }
        let resp = json_post(&app, &uri, serde_json::json!({"project_id": target})).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(body_of(resp).await["issue"]["identifier"], "DST-1");
    }

    async fn next_event(
        events: &mut tokio::sync::broadcast::Receiver<crate::realtime::RealtimeMessage>,
    ) -> serde_json::Value {
        let message = tokio::time::timeout(std::time::Duration::from_secs(1), events.recv())
            .await
            .unwrap()
            .unwrap();
        let axum::extract::ws::Message::Text(text) = message.message else {
            panic!("expected text realtime event");
        };
        serde_json::from_str(&text).unwrap()
    }

    // ── LIF-438: delete is a tombstone, restore undoes it ────

    async fn body_of(resp: axum::response::Response) -> serde_json::Value {
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        serde_json::from_slice(&bytes).unwrap()
    }

    // ── LIF-441: `expected_seq` as an optimistic-concurrency precondition ──

    /// Create one issue and hand back (id, its seq).
    async fn seed_issue_with_seq(app: &axum::Router, project_id: i64, title: &str) -> (i64, i64) {
        let created = body_of(
            json_post(
                app,
                "/api/issues",
                serde_json::json!({"project_id": project_id, "title": title}),
            )
            .await,
        )
        .await;
        (
            created["id"].as_i64().unwrap(),
            created["seq"].as_i64().unwrap(),
        )
    }

    #[tokio::test]
    async fn a_stale_expected_seq_is_refused_with_the_current_issue() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        let (id, stale_seq) = seed_issue_with_seq(&app, project_id, "Contended").await;

        // Somebody else writes first, moving the seq past what we hold.
        json_put(
            &app,
            &format!("/api/issues/{id}"),
            serde_json::json!({"status": "active"}),
        )
        .await;

        let resp = json_put(
            &app,
            &format!("/api/issues/{id}"),
            serde_json::json!({"title": "Clobbered", "expected_seq": stale_seq}),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::CONFLICT);
        let body = body_of(resp).await;
        assert_eq!(body["code"], "update_conflict");
        assert!(
            body["error"].as_str().unwrap().contains("TST-1"),
            "the message names the entity: {body}"
        );

        // `current` is exactly what a fresh GET returns, so the caller can
        // merge from this response alone — no second round trip.
        let fresh = body_of(json_get(&app, &format!("/api/issues/{id}")).await).await;
        assert_eq!(body["current"], fresh);
        assert_eq!(
            fresh["title"], "Contended",
            "the refused write landed nowhere"
        );
        assert_eq!(fresh["status"], "active");
    }

    #[tokio::test]
    async fn a_fresh_expected_seq_lets_the_update_through_and_returns_the_new_seq() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        let (id, seq) = seed_issue_with_seq(&app, project_id, "Uncontended").await;

        let resp = json_put(
            &app,
            &format!("/api/issues/{id}"),
            serde_json::json!({"title": "Edited", "expected_seq": seq}),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let updated = body_of(resp).await;
        assert_eq!(updated["title"], "Edited");
        assert!(
            updated["seq"].as_i64().unwrap() > seq,
            "the response carries the new seq the next precondition should use"
        );
    }

    #[tokio::test]
    async fn omitting_expected_seq_keeps_last_writer_wins() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        let (id, _) = seed_issue_with_seq(&app, project_id, "Unguarded").await;

        json_put(
            &app,
            &format!("/api/issues/{id}"),
            serde_json::json!({"status": "active"}),
        )
        .await;
        // Stale by any measure, but no precondition was asked for.
        let resp = json_put(
            &app,
            &format!("/api/issues/{id}"),
            serde_json::json!({"title": "Later writer"}),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(body_of(resp).await["title"], "Later writer");
    }

    /// A tombstone is invisible, and it stays invisible: the precondition
    /// never gets a chance to turn a 404 into a 409.
    #[tokio::test]
    async fn a_deleted_issue_is_a_404_even_with_a_precondition() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        let (id, seq) = seed_issue_with_seq(&app, project_id, "Doomed").await;
        json_delete(&app, &format!("/api/issues/{id}")).await;

        for expected in [seq, seq + 999] {
            let resp = json_put(
                &app,
                &format!("/api/issues/{id}"),
                serde_json::json!({"title": "Ghost", "expected_seq": expected}),
            )
            .await;
            assert_eq!(resp.status(), StatusCode::NOT_FOUND);
        }
    }

    /// Regression guard for the partial-update contract LIF-441 audited:
    /// two writers touching different fields without preconditions must both
    /// land. If an update ever started writing fields the caller omitted,
    /// the second write here would revert the first.
    #[tokio::test]
    async fn field_disjoint_updates_without_preconditions_both_land() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        let (id, _) = seed_issue_with_seq(&app, project_id, "Shared").await;

        json_put(
            &app,
            &format!("/api/issues/{id}"),
            serde_json::json!({"status": "active"}),
        )
        .await;
        json_put(
            &app,
            &format!("/api/issues/{id}"),
            serde_json::json!({"priority": "high"}),
        )
        .await;

        let issue = body_of(json_get(&app, &format!("/api/issues/{id}")).await).await;
        assert_eq!(issue["status"], "active");
        assert_eq!(issue["priority"], "high");
        assert_eq!(issue["title"], "Shared");
    }

    #[tokio::test]
    async fn deleted_issue_is_gone_from_every_read_surface() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        let created = body_of(
            json_post(
                &app,
                "/api/issues",
                serde_json::json!({"project_id": project_id, "title": "Tombstoned widget"}),
            )
            .await,
        )
        .await;
        let id = created["id"].as_i64().unwrap();

        assert_eq!(
            json_delete(&app, &format!("/api/issues/{id}"))
                .await
                .status(),
            StatusCode::OK
        );

        assert_eq!(
            json_get(&app, &format!("/api/issues/{id}")).await.status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            json_get(&app, "/api/issues/resolve/TST-1").await.status(),
            StatusCode::NOT_FOUND
        );
        let list: Vec<serde_json::Value> = serde_json::from_value(
            body_of(json_get(&app, &format!("/api/issues?project_id={project_id}")).await).await,
        )
        .unwrap();
        assert!(list.is_empty(), "the list drops it too");

        let board =
            body_of(json_get(&app, &format!("/api/projects/{project_id}/board")).await).await;
        assert_eq!(
            board.as_object().map(|columns| columns.len()),
            Some(0),
            "the board has no column to put a tombstone in: {board}"
        );

        let hits: Vec<serde_json::Value> =
            serde_json::from_value(body_of(json_get(&app, "/api/search?query=widget").await).await)
                .unwrap();
        assert!(hits.is_empty(), "search drops it too");

        let export = json_get(&app, "/api/export/issues/TST-1").await;
        assert_eq!(export.status(), StatusCode::NOT_FOUND);

        // Deleting it again is a 404, not a second tombstone.
        assert_eq!(
            json_delete(&app, &format!("/api/issues/{id}"))
                .await
                .status(),
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn restoring_an_issue_makes_it_readable_again() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        let created = body_of(
            json_post(
                &app,
                "/api/issues",
                serde_json::json!({"project_id": project_id, "title": "Comes back"}),
            )
            .await,
        )
        .await;
        let id = created["id"].as_i64().unwrap();
        json_delete(&app, &format!("/api/issues/{id}")).await;

        let resp = json_post(
            &app,
            &format!("/api/issues/{id}/restore"),
            serde_json::json!({}),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let restored = body_of(resp).await;
        assert_eq!(restored["identifier"], "TST-1");
        assert_eq!(restored["title"], "Comes back");

        assert_eq!(
            json_get(&app, &format!("/api/issues/{id}")).await.status(),
            StatusCode::OK
        );
        let list: Vec<serde_json::Value> = serde_json::from_value(
            body_of(json_get(&app, &format!("/api/issues?project_id={project_id}")).await).await,
        )
        .unwrap();
        assert_eq!(list.len(), 1);
    }

    #[tokio::test]
    async fn list_orders_by_target_date_with_undated_last() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        for (title, target_date) in [
            ("Undated", None),
            ("Later", Some("2026-09-01")),
            ("Sooner", Some("2026-03-01")),
        ] {
            json_post(
                &app,
                "/api/issues",
                serde_json::json!({"project_id": project_id, "title": title, "target_date": target_date}),
            )
            .await;
        }

        for (order, expected) in [
            ("asc", ["Sooner", "Later", "Undated"]),
            ("desc", ["Later", "Sooner", "Undated"]),
        ] {
            let list: Vec<serde_json::Value> = serde_json::from_value(
                body_of(
                    json_get(
                        &app,
                        &format!(
                            "/api/issues?project_id={project_id}&order_by=target_date&order={order}"
                        ),
                    )
                    .await,
                )
                .await,
            )
            .unwrap();
            let titles: Vec<&str> = list
                .iter()
                .map(|issue| issue["title"].as_str().unwrap())
                .collect();
            assert_eq!(titles, expected, "{order}");
        }
    }

    #[tokio::test]
    async fn restoring_something_that_is_not_in_the_trash_is_a_404() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        let created = body_of(
            json_post(
                &app,
                "/api/issues",
                serde_json::json!({"project_id": project_id, "title": "Alive"}),
            )
            .await,
        )
        .await;
        let id = created["id"].as_i64().unwrap();

        assert_eq!(
            json_post(
                &app,
                &format!("/api/issues/{id}/restore"),
                serde_json::json!({})
            )
            .await
            .status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            json_post(&app, "/api/issues/999999/restore", serde_json::json!({}))
                .await
                .status(),
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn issue_crud_lifecycle() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;

        // Create issue
        let body = serde_json::json!({
            "project_id": project_id,
            "title": "Fix the bug",
            "status": "todo",
            "priority": "high"
        });
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/issues")
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(serde_json::to_vec(&body).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let issue: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let issue_id = issue["id"].as_i64().unwrap();
        assert_eq!(issue["identifier"], "TST-1");
        assert_eq!(issue["priority"], "high");

        // List with filter
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/issues?project_id={project_id}&status=todo"))
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let list: Vec<serde_json::Value> = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(list.len(), 1);

        // Update
        let update = serde_json::json!({"status": "active"});
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri(format!("/api/issues/{issue_id}"))
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(serde_json::to_vec(&update).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let updated: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(updated["status"], "active");

        // Resolve by identifier
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/issues/resolve/TST-1")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        // Delete
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("DELETE")
                    .uri(format!("/api/issues/{issue_id}"))
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }

    /// LIF-363: the graph endpoint returns every edge whose endpoints both
    /// live in the project — all relation types, both chain links — and
    /// excludes cross-project edges entirely (a node for the far endpoint
    /// wouldn't exist in a project-scoped graph).
    #[tokio::test]
    async fn project_relations_returns_in_project_edges_only() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;

        for title in ["A", "B", "C"] {
            let resp = json_post(
                &app,
                "/api/issues",
                serde_json::json!({"project_id": project_id, "title": title}),
            )
            .await;
            assert_eq!(resp.status(), StatusCode::OK);
        }
        // A blocks B, B blocks C (the acceptance-criteria chain), plus one
        // relates_to edge to prove type passthrough.
        for (source, target, rel) in [
            ("TST-1", "TST-2", "blocks"),
            ("TST-2", "TST-3", "blocks"),
            ("TST-1", "TST-3", "relates_to"),
        ] {
            let resp = json_post(
                &app,
                "/api/issues/link",
                serde_json::json!({"source": source, "target": target, "relation_type": rel}),
            )
            .await;
            assert_eq!(resp.status(), StatusCode::OK);
        }

        // A second project with a cross-project link back into TST: the edge
        // must not appear in either project's graph.
        let resp = json_post(
            &app,
            "/api/projects",
            serde_json::json!({"name": "Other", "identifier": "OTH"}),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let other: serde_json::Value = parse_json(resp).await;
        let other_id = other["id"].as_i64().unwrap();
        let resp = json_post(
            &app,
            "/api/issues",
            serde_json::json!({"project_id": other_id, "title": "Outsider"}),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let resp = json_post(
            &app,
            "/api/issues/link",
            serde_json::json!({"source": "OTH-1", "target": "TST-1", "relation_type": "blocks"}),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);

        let resp = json_get(&app, &format!("/api/projects/{project_id}/relations")).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let edges: serde_json::Value = parse_json(resp).await;
        let edges = edges.as_array().unwrap();
        assert_eq!(edges.len(), 3);
        let as_tuples: Vec<(String, String, String)> = edges
            .iter()
            .map(|e| {
                (
                    e["source_identifier"].as_str().unwrap().to_string(),
                    e["target_identifier"].as_str().unwrap().to_string(),
                    e["relation_type"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        for expected in [
            ("TST-1", "TST-2", "blocks"),
            ("TST-2", "TST-3", "blocks"),
            ("TST-1", "TST-3", "relates_to"),
        ] {
            assert!(
                as_tuples.contains(&(
                    expected.0.to_string(),
                    expected.1.to_string(),
                    expected.2.to_string()
                )),
                "missing edge {expected:?} in {as_tuples:?}"
            );
        }
        // Numeric ids come along for O(1) node lookup client-side.
        assert!(
            edges
                .iter()
                .all(|e| e["source_id"].is_i64() && e["target_id"].is_i64())
        );

        let resp = json_get(&app, &format!("/api/projects/{other_id}/relations")).await;
        let edges: serde_json::Value = parse_json(resp).await;
        assert_eq!(edges.as_array().unwrap().len(), 0);
    }

    /// An empty project graphs to an empty edge list, not an error.
    #[tokio::test]
    async fn project_relations_empty_project() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        let resp = json_get(&app, &format!("/api/projects/{project_id}/relations")).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let edges: serde_json::Value = parse_json(resp).await;
        assert_eq!(edges.as_array().unwrap().len(), 0);
    }

    /// LIF-413: reversing an edge swaps its direction and keeps its type,
    /// leaving exactly one relation behind (not two, and not zero).
    #[tokio::test]
    async fn reverse_relation_swaps_direction() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        for title in ["A", "B"] {
            let resp = json_post(
                &app,
                "/api/issues",
                serde_json::json!({"project_id": project_id, "title": title}),
            )
            .await;
            assert_eq!(resp.status(), StatusCode::OK);
        }
        let resp = json_post(
            &app,
            "/api/issues/link",
            serde_json::json!({"source": "TST-1", "target": "TST-2", "relation_type": "blocks"}),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);

        let resp = json_post(
            &app,
            "/api/issues/reverse",
            serde_json::json!({"source": "TST-1", "target": "TST-2"}),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let body: serde_json::Value = parse_json(resp).await;
        assert_eq!(body["reversed"], true);

        let edges: serde_json::Value =
            parse_json(json_get(&app, &format!("/api/projects/{project_id}/relations")).await)
                .await;
        let edges = edges.as_array().unwrap();
        assert_eq!(edges.len(), 1, "reversal must not duplicate the edge");
        assert_eq!(edges[0]["source_identifier"], "TST-2");
        assert_eq!(edges[0]["target_identifier"], "TST-1");
        assert_eq!(edges[0]["relation_type"], "blocks");
    }

    /// The gate matches link/unlink: Maintainer on both endpoints' projects.
    /// A Viewer is refused, and the edge is untouched.
    #[tokio::test]
    async fn reverse_relation_denied_for_viewer() {
        let (db, _admin, lead, _maintainer, viewer, _non_member, project_id) =
            setup_membership_test();
        let lead_app = app_as_user(db.clone(), &lead);
        for title in ["A", "B"] {
            let resp = json_post(
                &lead_app,
                "/api/issues",
                serde_json::json!({"project_id": project_id, "title": title}),
            )
            .await;
            assert_eq!(resp.status(), StatusCode::OK);
        }
        let resp = json_post(
            &lead_app,
            "/api/issues/link",
            serde_json::json!({"source": "MEM-1", "target": "MEM-2", "relation_type": "blocks"}),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);

        let viewer_app = app_as_user(db.clone(), &viewer);
        let resp = json_post(
            &viewer_app,
            "/api/issues/reverse",
            serde_json::json!({"source": "MEM-1", "target": "MEM-2"}),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);

        let edges: serde_json::Value =
            parse_json(json_get(&lead_app, &format!("/api/projects/{project_id}/relations")).await)
                .await;
        let edges = edges.as_array().unwrap();
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0]["source_identifier"], "MEM-1");
        assert_eq!(edges[0]["target_identifier"], "MEM-2");
    }

    /// Reversing a pair with no edge from source to target is a 404, and it
    /// must not conjure the reversed relation into existence.
    #[tokio::test]
    async fn reverse_missing_relation_404s_and_creates_nothing() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        for title in ["A", "B"] {
            let resp = json_post(
                &app,
                "/api/issues",
                serde_json::json!({"project_id": project_id, "title": title}),
            )
            .await;
            assert_eq!(resp.status(), StatusCode::OK);
        }

        let resp = json_post(
            &app,
            "/api/issues/reverse",
            serde_json::json!({"source": "TST-1", "target": "TST-2"}),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);

        let edges: serde_json::Value =
            parse_json(json_get(&app, &format!("/api/projects/{project_id}/relations")).await)
                .await;
        assert_eq!(edges.as_array().unwrap().len(), 0);

        // An edge running the other way is not a match either: reversing
        // TST-1 -> TST-2 when only TST-2 -> TST-1 exists is still a 404, and
        // leaves that edge as it was.
        let resp = json_post(
            &app,
            "/api/issues/link",
            serde_json::json!({"source": "TST-2", "target": "TST-1", "relation_type": "blocks"}),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let resp = json_post(
            &app,
            "/api/issues/reverse",
            serde_json::json!({"source": "TST-1", "target": "TST-2"}),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
        let edges: serde_json::Value =
            parse_json(json_get(&app, &format!("/api/projects/{project_id}/relations")).await)
                .await;
        let edges = edges.as_array().unwrap();
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0]["source_identifier"], "TST-2");
        assert_eq!(edges[0]["target_identifier"], "TST-1");
    }

    /// LIF-385: `status` and `priority` are enums, so a value outside the set
    /// is refused by the extractor. Before, it travelled all the way to
    /// SQLite's CHECK constraint and came back as a 500.
    #[tokio::test]
    async fn out_of_set_status_and_priority_are_refused() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;

        for body in [
            serde_json::json!({"project_id": project_id, "title": "T", "status": "shipped"}),
            serde_json::json!({"project_id": project_id, "title": "T", "priority": "critical"}),
        ] {
            let resp = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/api/issues")
                        .header("content-type", "application/json")
                        .body(axum::body::Body::from(serde_json::to_vec(&body).unwrap()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::UNPROCESSABLE_ENTITY);
        }

        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!(
                        "/api/issues?project_id={project_id}&status=shipped"
                    ))
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    /// LIF-488: an issue read never names a related issue in a project the
    /// caller cannot view, in either relation direction.
    #[tokio::test]
    async fn issue_reads_leave_out_relations_to_projects_the_caller_cannot_view() {
        let (db, admin, _, _, viewer, _, project_id) = setup_membership_test();
        let [blocker, visible, hidden] = {
            let conn = db.write().unwrap();
            let ids = crate::export::seed_hidden_relation(&conn, project_id);
            let id = |i: &str| crate::db::queries::resolve_identifier(&conn, i).unwrap();
            crate::db::queries::link_issues(&conn, id(&ids[2]), id(&ids[1]), "blocks").unwrap();
            ids
        };
        let (blocker_id, visible_id) = {
            let conn = db.read().unwrap();
            (
                crate::db::queries::resolve_identifier(&conn, &blocker).unwrap(),
                crate::db::queries::resolve_identifier(&conn, &visible).unwrap(),
            )
        };
        let identity_of = |user: crate::db::models::User| {
            Some(crate::resolve_caller::ResolvedIdentity {
                user: crate::db::models::AuthUser {
                    id: user.id,
                    username: user.username,
                    display_name: user.display_name,
                    is_admin: user.is_admin,
                },
                transport: crate::actor::Transport::Web,
            })
        };
        let reads = |identity: Option<crate::resolve_caller::ResolvedIdentity>| {
            let db = db.clone();
            let (blocker, visible) = (blocker.clone(), visible.clone());
            async move {
                use axum::Extension;
                use axum::extract::{Path, Query, State};
                let json = |value: serde_json::Value| value.to_string();
                let get =
                    |id| super::get_issue(State(db.clone()), Extension(identity.clone()), Path(id));
                let list = |project_id: Option<i64>| {
                    super::list_issues(
                        State(db.clone()),
                        Extension(identity.clone()),
                        axum::http::HeaderMap::new(),
                        Query(crate::db::models::ListIssuesQuery {
                            project_id,
                            ..Default::default()
                        }),
                    )
                };
                let board_query: super::super::projects::BoardQuery =
                    serde_json::from_value(serde_json::json!({})).unwrap();
                vec![
                    (
                        "get blocker",
                        json(serde_json::to_value(get(blocker_id).await.unwrap().0).unwrap()),
                    ),
                    (
                        "get visible",
                        json(serde_json::to_value(get(visible_id).await.unwrap().0).unwrap()),
                    ),
                    (
                        "resolve",
                        json(
                            serde_json::to_value(
                                super::resolve_issue(
                                    State(db.clone()),
                                    Extension(identity.clone()),
                                    Path(blocker),
                                )
                                .await
                                .unwrap()
                                .0,
                            )
                            .unwrap(),
                        ),
                    ),
                    (
                        "list project",
                        json(
                            serde_json::to_value(list(Some(project_id)).await.unwrap().0).unwrap(),
                        ),
                    ),
                    (
                        "list all",
                        json(serde_json::to_value(list(None).await.unwrap().0).unwrap()),
                    ),
                    (
                        "board",
                        json(
                            super::super::projects::get_board(
                                State(db.clone()),
                                Extension(identity.clone()),
                                Path(project_id),
                                Query(board_query),
                            )
                            .await
                            .unwrap()
                            .0,
                        ),
                    ),
                    ("visible id", visible),
                ]
            }
        };

        let scoped_identity = identity_of(viewer);
        let scoped = reads(scoped_identity.clone()).await;
        let visible = scoped.last().unwrap().1.clone();
        for (surface, body) in &scoped[..scoped.len() - 1] {
            assert!(!body.contains(&hidden), "{surface} leaked {hidden}: {body}");
        }
        assert!(
            scoped[0].1.contains(&visible),
            "visible relation kept: {}",
            scoped[0].1
        );

        // The reader learns that something hidden holds the issue, until it
        // is done. Cancelling it does not clear the block.
        let hidden_id = {
            let conn = db.read().unwrap();
            crate::db::queries::resolve_identifier(&conn, &hidden).unwrap()
        };
        for (status, holds) in [("cancelled", true), ("done", false), ("todo", true)] {
            db.write()
                .unwrap()
                .execute(
                    "UPDATE issues SET status = ?1 WHERE id = ?2",
                    rusqlite::params![status, hidden_id],
                )
                .unwrap();
            let body = reads(scoped_identity.clone()).await[1].1.clone();
            assert_eq!(
                body.contains("\"hidden_blocker\":true"),
                holds,
                "{status}: {body}"
            );
            assert!(!body.contains(&hidden), "{status} leaked {hidden}: {body}");
        }
        assert!(
            !scoped[0].1.contains("hidden_blocker"),
            "a hidden issue this one blocks does not hold it: {}",
            scoped[0].1
        );

        // Publishing the project doesn't tell strangers about the private one.
        db.write()
            .unwrap()
            .execute(
                "UPDATE projects SET is_public = 1 WHERE id = (SELECT project_id FROM issues WHERE id = ?1)",
                rusqlite::params![{
                    let conn = db.read().unwrap();
                    crate::db::queries::resolve_identifier(&conn, &visible).unwrap()
                }],
            )
            .unwrap();
        for (surface, body) in reads(None).await {
            assert!(
                !body.contains("hidden_blocker") && !body.contains(&hidden),
                "{surface} told a signed-out reader: {body}"
            );
        }

        let full = reads(identity_of(admin)).await;
        assert!(
            full[0].1.contains(&hidden),
            "admin sees blocks: {}",
            full[0].1
        );
        assert!(
            full[1].1.contains(&hidden) && !full[1].1.contains("hidden_blocker"),
            "admin sees blocked_by: {}",
            full[1].1
        );
    }
}

#[cfg(test)]
#[path = "issue_assignees_tests.rs"]
mod assignee_tests;

#[cfg(test)]
#[path = "issue_claims_tests.rs"]
mod claim_tests;
