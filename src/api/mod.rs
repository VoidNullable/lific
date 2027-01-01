mod activity;
mod agents;
// LIF-583: budgets and boundary for reading published projects without an
// account. Entered from the auth middleware.
pub(crate) mod anonymous;
mod archived_projects;
mod attachment_import;
/// LIF-418: the MCP attachment tools reuse this module's authorization gates
/// and filename hygiene verbatim rather than growing a second copy, so the
/// module is crate-visible even though its handlers stay `pub(super)`.
pub(crate) mod attachments;
mod auth;
#[cfg(test)]
mod author_tests;
#[cfg(test)]
mod publication_tests;
// `pub` only for the three comment paging header names, which the global CORS
// layer in `server` has to expose by the same names this module sets them by.
pub mod comments;
mod export;
mod features;
mod git_hook;
mod home;
pub(crate) mod icons;
/// `pub(crate)` for the header names the global CORS layer allows and exposes.
pub(crate) mod idempotency;
mod insights;
mod issues;
mod members;
mod milestones;
mod page_meta;
mod pages;
mod plans;
mod project_archives;
pub(crate) mod project_groups;
mod projects;
mod repo_bindings;
mod resources;
mod sync;
pub(crate) mod upload_tickets;
mod views;
mod waits;
mod webhooks;

use axum::{
    Router,
    extract::{DefaultBodyLimit, Extension, Json, Query, State, ws::WebSocketUpgrade},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{delete, get, patch, post, put},
};

/// Transport-level body-size ceiling for the multipart upload route only. The
/// per-instance `AttachmentConfig.max_bytes` (default 10 MB) is the real limit
/// the handler enforces with an exact byte count and a friendly error; this
/// ceiling just has to be comfortably above it so the raised limit isn't the
/// thing that rejects a legitimate upload before the handler can. It overrides
/// the global 2 MB `DefaultBodyLimit` (main.rs) for this route alone —
/// everything else stays capped at 2 MB.
const UPLOAD_BODY_LIMIT: usize = 64 * 1024 * 1024;

// The largest configurable file still has to fit with its multipart framing.
const _: () = assert!((crate::config::MAX_FILE_SIZE_MB as usize) * 1024 * 1024 < UPLOAD_BODY_LIMIT);

// LIF-377: the cross-project read filter lives in authz, next to the
// `visible_project_ids` that produces its input. Re-exported here so the
// route modules keep reaching for it through `super::`.
use crate::authz::filter_visible;
use crate::db::{DbPool, models::*, queries};
use crate::error::LificError;

pub use anonymous::AnonymousReads;
pub(crate) use anonymous::{is_anonymous_read, serve as serve_anonymous};
pub use attachments::{AttachmentConfig, AttachmentUploadLimiter};
pub(crate) use repo_bindings::RepoBindingLimiter;

/// Build the full API router.
#[cfg_attr(not(test), allow(dead_code))]
pub fn router(db: DbPool, cors_origins: &[String]) -> Router {
    router_impl(db, cors_origins, None)
}

/// Build the authenticated API with the attachment store scoped to the
/// attachment and project-archive routes that extract it. Applying the store
/// to the whole router makes axum wrap every route, including MCP and routes
/// that never touch attachments.
pub(crate) fn router_with_attachment_store(
    db: DbPool,
    cors_origins: &[String],
    store: crate::storage::AttachmentStore,
) -> Router {
    router_impl(db, cors_origins, Some(store))
}

fn router_impl(
    db: DbPool,
    cors_origins: &[String],
    attachment_store: Option<crate::storage::AttachmentStore>,
) -> Router {
    Router::new()
        // Public instance metadata for the auth screen (unauthenticated).
        .route("/api/instance", get(auth::instance_info))
        // Admin-only instance settings (authenticated; admin enforced in handler).
        .route(
            "/api/instance/settings",
            get(auth::instance_settings_get).patch(auth::instance_settings_patch),
        )
        .route(
            "/api/instance/webhook",
            get(webhooks::get).put(webhooks::put),
        )
        .route("/api/instance/webhook/test", post(webhooks::test))
        .route(
            "/api/projects/{id}/webhook",
            get(webhooks::get).put(webhooks::put),
        )
        .route("/api/projects/{id}/webhook/test", post(webhooks::test))
        // Auth
        .route("/api/auth/signup", post(auth::auth_signup))
        .route("/api/auth/login", post(auth::auth_login))
        // Single-user mode: mint an admin session without a password when the
        // instance flag is set. Public (the carve-out in auth_middleware_wrapper
        // must include this path) and default-deny when disabled. LIF-215.
        .route("/api/auth/auto-login", post(auth::auth_auto_login))
        .route("/api/auth/logout", post(auth::auth_logout))
        .route("/api/auth/me", get(auth::auth_me).patch(auth::update_me))
        .route("/api/auth/me/password", post(auth::change_password))
        .route("/api/auth/me/sessions", delete(auth::revoke_all_sessions))
        // Same-user session refresh: the honest way to satisfy the
        // recent-authentication rule from a tab that has been open a while.
        // Never mints for anyone but the caller. See `auth::refresh_session`.
        .route("/api/auth/me/refresh", post(auth::refresh_session))
        .route(
            "/api/auth/keys",
            get(auth::list_keys).post(auth::create_key),
        )
        .route("/api/auth/keys/{id}", delete(auth::revoke_key))
        // Connected tools (bots)
        .route(
            "/api/auth/bots",
            get(auth::list_bots).post(auth::create_bot),
        )
        .route("/api/auth/bots/{id}/disconnect", post(auth::disconnect_bot))
        .route(
            "/api/auth/bots/{id}",
            patch(auth::rename_bot).delete(auth::delete_bot),
        )
        // Comments
        .route(
            "/api/issues/{issue_id}/comments",
            get(comments::list_comments).post(comments::create_comment),
        )
        .route(
            "/api/pages/{page_id}/comments",
            get(comments::list_page_comments).post(comments::create_page_comment),
        )
        .route(
            "/api/comments/{id}",
            put(comments::update_comment_handler).delete(comments::delete_comment_handler),
        )
        // Projects
        .route(
            "/api/projects",
            get(projects::list_projects).post(projects::create_project),
        )
        // Reorder must be registered before the `{id}` route so the static
        // segment wins the match (axum/matchit prioritises static over param,
        // but keeping it adjacent makes the intent obvious). LIF-233.
        .route("/api/projects/reorder", put(projects::reorder_projects))
        .route(
            "/api/projects/issue-counts",
            get(projects::all_issue_counts),
        )
        .route(
            "/api/projects/{id}",
            get(projects::get_project)
                .put(projects::update_project)
                .delete(projects::delete_project_handler),
        )
        // Per-user sidebar project groups. Identity-scoped, no project role
        // for CRUD — see src/api/project_groups.rs's doc comment. `assign`
        // sits before `{id}` for the same reason as `projects/reorder`.
        .route(
            "/api/project-groups",
            get(project_groups::list_groups).post(project_groups::create_group),
        )
        .route(
            "/api/project-groups/assign",
            put(project_groups::assign_project),
        )
        .route(
            "/api/project-groups/reorder",
            put(project_groups::reorder_groups),
        )
        .route("/api/project-groups/layout", get(project_groups::layout))
        .route(
            "/api/project-groups/dock-pins",
            put(project_groups::update_dock_pins),
        )
        .route("/api/project-groups/move", put(project_groups::move_item))
        .route(
            "/api/project-groups/{id}",
            patch(project_groups::update_group).delete(project_groups::delete_group),
        )
        // Issues
        .route(
            "/api/issues",
            get(issues::list_issues).post(issues::create_issue),
        )
        .route("/api/issues/attention", get(issues::my_attention))
        .route("/api/home/overview", get(home::home_overview))
        .route("/api/agents/activity", get(agents::agent_activity))
        .route(
            "/api/issues/{id}",
            get(issues::get_issue)
                .put(issues::update_issue)
                .delete(issues::delete_issue_handler),
        )
        .route(
            "/api/issues/resolve/{identifier}",
            get(issues::resolve_issue),
        )
        // Undo a soft delete (LIF-438). Gated exactly like DELETE: whoever
        // could tombstone the issue can bring it back.
        .route(
            "/api/issues/{id}/restore",
            post(issues::restore_issue_handler),
        )
        // Move to another project (LIF-487): Maintainer on both ends.
        .route("/api/issues/{id}/move", post(issues::move_issue_handler))
        // Claims (LIF-525): Maintainer, like any other issue write.
        .route("/api/issues/{id}/claim", post(issues::claim_issue))
        .route("/api/issues/{id}/release", post(issues::release_issue))
        // Activity (audit log read surface — LIF-156)
        .route("/api/issues/{id}/activity", get(activity::issue_activity))
        .route("/api/pages/{id}/activity", get(activity::page_activity))
        .route(
            "/api/projects/{id}/activity",
            get(activity::project_activity),
        )
        .route(
            "/api/projects/{id}/activity/actors",
            get(activity::project_activity_actors),
        )
        // Insights (per-project analytics tab — LIF-240)
        .route(
            "/api/projects/{id}/insights",
            get(insights::project_insights),
        )
        // Delta sync (LIF-439) — Viewer-gated. `/index` is the cold-start
        // snapshot, `/changes` the incremental backfill above a cursor;
        // together they let a local-first client rebuild without refetching
        // the project. See src/api/sync.rs.
        .route("/api/projects/{id}/changes", get(sync::project_changes))
        .route("/api/projects/{id}/index", get(sync::project_index))
        // Pages tab metadata (excerpt, words, authors, incoming links),
        // gated like `/index`. See src/api/page_meta.rs.
        .route(
            "/api/projects/{id}/pages/meta",
            get(page_meta::project_pages_meta),
        )
        .route("/api/export/issues/{identifier}", get(export::export_issue))
        .route("/api/export/pages/{identifier}", get(export::export_page))
        .route(
            "/api/export/projects/{identifier}",
            get(export::export_project),
        )
        // Issue relations
        .route("/api/issues/link", post(issues::link_issues))
        .route("/api/issues/unlink", post(issues::unlink_issues))
        // Atomic direction swap for an existing edge (LIF-413)
        .route("/api/issues/reverse", post(issues::reverse_relation))
        // User and date blockers (LIF-484)
        .route("/api/clock", get(waits::server_clock))
        // Conventions page templates (LIF-524)
        .route(
            "/api/conventions/templates",
            get(pages::conventions_templates),
        )
        .route(
            "/api/issues/{id}/waits",
            get(waits::list_waits).post(waits::add_wait),
        )
        .route(
            "/api/issues/{id}/waits/{wait_id}",
            delete(waits::clear_wait),
        )
        // Project-wide relation edges (dependency graph — LIF-363)
        .route(
            "/api/projects/{id}/relations",
            get(issues::project_relations),
        )
        // Modules
        .route(
            "/api/modules",
            get(resources::list_structure::<resources::Modules>)
                .post(resources::create_structure::<resources::Modules>),
        )
        .route(
            "/api/modules/{id}",
            get(resources::get_module)
                .put(resources::update_structure::<resources::Modules>)
                .delete(resources::delete_structure::<resources::Modules>),
        )
        // Labels
        .route(
            "/api/labels",
            get(resources::list_structure::<resources::Labels>)
                .post(resources::create_structure::<resources::Labels>),
        )
        .route(
            "/api/labels/{id}",
            put(resources::update_structure::<resources::Labels>)
                .delete(resources::delete_structure::<resources::Labels>),
        )
        .route(
            "/api/labels/{id}/merge",
            post(resources::merge_label_handler),
        )
        // Pages
        .route(
            "/api/pages",
            get(pages::list_pages_handler).post(pages::create_page),
        )
        .route("/api/pages/resolve/{identifier}", get(pages::resolve_page))
        .route(
            "/api/pages/{id}",
            get(pages::get_page)
                .put(pages::update_page)
                .delete(pages::delete_page_handler),
        )
        // Undo a soft delete (LIF-438), gated exactly like DELETE.
        .route("/api/pages/{id}/restore", post(pages::restore_page_handler))
        // Plans (LIF-172)
        .route(
            "/api/plans",
            get(plans::list_plans).post(plans::create_plan),
        )
        .route(
            "/api/plans/{id}",
            get(plans::get_plan)
                .put(plans::update_plan)
                .delete(plans::delete_plan_handler),
        )
        .route("/api/plans/resolve/{identifier}", get(plans::resolve_plan))
        .route("/api/plans/{id}/activity", get(activity::plan_activity))
        .route("/api/plans/{id}/steps", post(plans::add_step))
        .route(
            "/api/plans/{plan_id}/steps/{step_id}",
            put(plans::update_step).delete(plans::delete_step_handler),
        )
        // Features
        .route(
            "/api/features",
            get(features::list_features).post(features::create_feature),
        )
        .route(
            "/api/features/{id}",
            get(features::get_feature)
                .put(features::update_feature)
                .delete(features::delete_feature),
        )
        .route(
            "/api/features/resolve/{identifier}",
            get(features::resolve_feature),
        )
        .route(
            "/api/features/{id}/activity",
            get(activity::feature_activity),
        )
        .route("/api/features/{id}/issues", post(features::link_issue))
        .route(
            "/api/features/{id}/issues/{issue_id}",
            delete(features::unlink_issue),
        )
        .route("/api/features/{id}/plans", post(features::link_plan))
        .route(
            "/api/features/{id}/plans/{plan_id}",
            delete(features::unlink_plan),
        )
        // Milestones
        .route(
            "/api/milestones",
            get(milestones::list_milestones).post(milestones::create_milestone),
        )
        .route(
            "/api/milestones/{id}",
            get(milestones::get_milestone)
                .put(milestones::update_milestone)
                .delete(milestones::delete_milestone),
        )
        .route(
            "/api/milestones/resolve/{identifier}",
            get(milestones::resolve_milestone),
        )
        .route(
            "/api/milestones/{id}/activity",
            get(activity::milestone_activity),
        )
        .route("/api/milestones/{id}/issues", post(milestones::add_issue))
        .route(
            "/api/milestones/{id}/issues/{issue_id}",
            delete(milestones::remove_issue),
        )
        .route("/api/milestones/{id}/plans", post(milestones::add_plan))
        .route(
            "/api/milestones/{id}/plans/{plan_id}",
            delete(milestones::remove_plan),
        )
        .route(
            "/api/milestones/{id}/plans/{plan_id}/preview",
            get(milestones::plan_preview),
        )
        .route(
            "/api/milestones/{id}/features",
            post(milestones::add_feature),
        )
        .route(
            "/api/milestones/{id}/features/{feature_id}",
            delete(milestones::remove_feature),
        )
        .route("/api/milestones/{id}/activate", post(milestones::activate))
        .route("/api/milestones/{id}/complete", post(milestones::complete))
        .route("/api/milestones/{id}/cancel", post(milestones::cancel))
        .route(
            "/api/milestones/{id}/checks",
            post(milestones::create_check),
        )
        .route(
            "/api/milestones/{id}/checks/{check_id}",
            get(milestones::get_check)
                .put(milestones::update_check)
                .delete(milestones::delete_check),
        )
        .route(
            "/api/milestones/{id}/checks/{check_id}/results",
            post(milestones::record_result),
        )
        // Folders
        .route(
            "/api/folders",
            get(resources::list_structure::<resources::Folders>)
                .post(resources::create_structure::<resources::Folders>),
        )
        .route(
            "/api/folders/{id}",
            put(resources::update_structure::<resources::Folders>)
                .delete(resources::delete_structure::<resources::Folders>),
        )
        // Users (for dropdowns). The roster read is open to any authenticated
        // caller; every mutation below it is admin-gated in the handler and
        // guard-railed in the query layer (LIF-214).
        .route(
            "/api/users",
            get(auth::list_users).post(auth::create_user_handler),
        )
        .route("/api/users/{id}/promote", post(auth::promote_user))
        .route("/api/users/{id}/demote", post(auth::demote_user))
        .route("/api/users/{id}/deactivate", post(auth::deactivate_user))
        .route("/api/users/{id}/reactivate", post(auth::reactivate_user))
        .route("/api/events/ws", get(events_ws))
        // Search
        .route("/api/search", get(search))
        // Board view
        .route("/api/projects/{id}/board", get(projects::get_board))
        // Membership management (LIF-199) — lead-gated, web/REST only per
        // design LIF-DOC-7 decision #14 (no MCP tools).
        .route(
            "/api/projects/{id}/members",
            get(members::list_project_members).post(members::add_project_member),
        )
        .route(
            "/api/projects/{id}/members/{user_id}",
            patch(members::update_project_member).delete(members::remove_project_member),
        )
        // The caller's own effective role on a project (LIF-234) — Viewer-gated,
        // so any member can learn their role to drive role-aware UI affordances
        // without reading the full roster or the admin-only instance settings.
        .route("/api/projects/{id}/my-role", get(members::my_project_role))
        // @mention autocomplete candidates (LIF-263) — Viewer-gated,
        // member-scoped.
        .route(
            "/api/projects/{id}/mention-candidates",
            get(comments::mention_candidates),
        )
        // Per-status issue counts (topbar tallies — LIF-161)
        .route(
            "/api/projects/{id}/issue-counts",
            get(projects::issue_counts),
        )
        // Exact Planning menu totals, archived included (LIF-573).
        .route(
            "/api/projects/{id}/planning-counts",
            get(projects::planning_counts),
        )
        // GitHub import (LIF-264) — lead-gated. dry_run in the body drives the
        // preview step.
        .route(
            "/api/projects/{id}/import/github",
            post(projects::import_github).layer(DefaultBodyLimit::max(16 * 1024)),
        )
        // Saved views (LIF-242) — Viewer-gated + strict per-user ownership
        // enforced in the query layer (see src/api/views.rs doc comment).
        .route(
            "/api/projects/{id}/views",
            get(views::list_views).post(views::create_view),
        )
        .route(
            "/api/projects/{id}/views/{view_id}",
            patch(views::update_view).delete(views::delete_view),
        )
        // Repo → project bindings (LIF-449). `resolve` is open to any
        // authenticated caller and visibility-filtered; every mutation is
        // Lead-or-admin on the bound project and rate limited per user. See
        // src/api/repo_bindings.rs, design LIF-DOC-27.
        .route("/api/repos/resolve", post(repo_bindings::resolve_repo))
        .route("/api/repos/bind", post(repo_bindings::bind_repo))
        .route("/api/repos/merge", post(repo_bindings::merge_repo_bindings))
        .route(
            "/api/repos/bindings/{id}",
            delete(repo_bindings::delete_repo_binding),
        )
        .route(
            "/api/projects/{id}/bindings",
            get(repo_bindings::list_project_bindings),
        )
        // LIF-5: close the issues a batch of commit messages says it closes.
        // For CI; `lific git-hook` is the same thing for a local hook.
        .route("/api/git-hook", post(git_hook::git_hook))
        // Health
        .route("/api/health", get(health))
        .merge(attachment_routes(attachment_store))
        .with_state(db)
        .layer(Extension(cors_origins.to_vec()))
}

fn attachment_routes(store: Option<crate::storage::AttachmentStore>) -> Router<DbPool> {
    let routes = Router::new()
        // Whole-project archives (LIF-467). Browser-session-only, and the
        // only REST surface that refuses API keys, operator keys and OAuth
        // tokens outright — see src/api/project_archives.rs. The upload route
        // raises the transport body limit for itself alone; the handler
        // enforces the real ceiling by counting bytes as they arrive.
        .route(
            "/api/project-archives",
            get(project_archives::archive_capabilities)
                .post(project_archives::import_project_archive)
                .layer(DefaultBodyLimit::max(
                    project_archives::ARCHIVE_UPLOAD_BODY_LIMIT,
                )),
        )
        .route(
            "/api/project-archives/{identifier}",
            get(project_archives::export_project_archive),
        )
        // Archived projects: moved out of the database into one file in the
        // data dir, and back. See src/api/archived_projects.rs.
        .route(
            "/api/projects/{id}/archive",
            post(archived_projects::archive_project),
        )
        .route(
            "/api/archived-projects",
            get(archived_projects::list_archived_projects),
        )
        .route(
            "/api/archived-projects/{id}/unarchive",
            post(archived_projects::unarchive_project),
        )
        // Attachments (LIF-262) — image + file uploads on issues, comments,
        // and pages. The upload route carries its own larger DefaultBodyLimit
        // (overriding the global 2 MB) so multipart uploads up to the
        // configured max aren't rejected at the transport layer.
        .route(
            "/api/attachments",
            get(attachments::list_entity_attachments)
                .post(attachments::upload_attachment)
                .layer(DefaultBodyLimit::max(UPLOAD_BODY_LIMIT)),
        )
        .route(
            "/api/icons",
            post(icons::upload_icon).layer(DefaultBodyLimit::max(icons::MAX_ICON_UPLOAD_BYTES)),
        )
        .route("/api/icons/{hash}", get(icons::get_icon))
        .route(
            "/api/attachments/import",
            post(attachment_import::import_attachment),
        )
        .route(
            "/api/attachments/{id}",
            get(attachments::download_attachment)
                .patch(attachments::update_attachment)
                .delete(attachments::delete_attachment),
        )
        // LIF-418: derived views of one attachment. All three read the same
        // bytes the download route does and carry the same authorization.
        .route(
            "/api/attachments/{id}/thumbnail",
            get(attachments::attachment_thumbnail),
        )
        .route(
            "/api/attachments/{id}/links",
            get(attachments::attachment_links),
        )
        .route(
            "/api/attachments/{id}/preview",
            get(attachments::attachment_preview),
        )
        // Project files manager (LIF-418) — Viewer-gated listing of every
        // attachment linked anywhere in the project, plus the unlinked uploads
        // waiting on the orphan sweeper.
        .route(
            "/api/projects/{id}/attachments",
            get(attachments::list_project_attachments),
        )
        .route(
            "/api/projects/{id}/attachments/orphans",
            get(attachments::list_project_orphans),
        );

    match store {
        Some(store) => routes.layer(Extension(store)),
        None => routes,
    }
}

#[allow(clippy::too_many_arguments)]
async fn events_ws(
    State(db): State<DbPool>,
    Extension(realtime): Extension<crate::realtime::RealtimeHub>,
    Extension(allowed_origins): Extension<Vec<String>>,
    anonymous: Option<Extension<std::sync::Arc<AnonymousReads>>>,
    auth_config: Option<Extension<crate::config::AuthConfig>>,
    peer: Option<Extension<axum::extract::ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<Response, LificError> {
    // LIF-583: a socket with no usable session is an anonymous reader, who may
    // follow published projects. That covers no cookie at all and a cookie
    // whose session has expired or been revoked: the REST API already reads
    // such a request anonymously, and the cookie is httpOnly, so the browser
    // cannot clear it and a 403 here would leave a reader with no live
    // updates until they sign in again. Downgrading rather than answering
    // with a clearing Set-Cookie keeps one rule for REST and the socket, and
    // does not depend on a browser applying cookies from a refused upgrade.
    // A wrong origin is still refused outright.
    let anonymous = anonymous
        .filter(|_| websocket_origin_allowed(&headers, &allowed_origins))
        .filter(|_| auth_config.is_some_and(|Extension(config)| config.required));
    let validated = match validate_websocket_request(&db, &headers, &allowed_origins) {
        Ok(validated) => validated,
        Err(LificError::Forbidden(message)) => {
            let no_session = websocket_session_token(&headers).is_none()
                || message == crate::db::queries::users::INVALID_SESSION_MESSAGE;
            return match anonymous {
                Some(Extension(reads)) if no_session => {
                    let peer = peer.map(|Extension(axum::extract::ConnectInfo(addr))| addr);
                    anonymous_events_socket(&reads, peer, &headers, ws, realtime, db)
                }
                _ => Err(LificError::Forbidden(message)),
            };
        }
        Err(error) => return Err(error),
    };
    let Some(permit) = realtime.try_acquire_socket(validated.user.id) else {
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            Json(serde_json::json!({ "error": "websocket connection limit reached" })),
        )
            .into_response());
    };
    Ok(upgrade_events_socket(
        ws,
        realtime,
        db,
        crate::realtime::SocketViewer::Session {
            token: validated.session_token,
            user: validated.user,
        },
        permit,
    ))
}

/// LIF-583: an events socket for a reader with no session, charged against
/// the anonymous rate limit and the shared anonymous socket budget.
fn anonymous_events_socket(
    reads: &AnonymousReads,
    peer: Option<std::net::SocketAddr>,
    headers: &HeaderMap,
    ws: WebSocketUpgrade,
    realtime: crate::realtime::RealtimeHub,
    db: DbPool,
) -> Result<Response, LificError> {
    reads.admit(peer, headers)?;
    let Some(permit) = realtime.try_acquire_anonymous_socket() else {
        return Ok((
            StatusCode::TOO_MANY_REQUESTS,
            Json(serde_json::json!({ "error": "websocket connection limit reached" })),
        )
            .into_response());
    };
    Ok(upgrade_events_socket(
        ws,
        realtime,
        db,
        crate::realtime::SocketViewer::Anonymous,
        permit,
    ))
}

fn upgrade_events_socket(
    ws: WebSocketUpgrade,
    realtime: crate::realtime::RealtimeHub,
    db: DbPool,
    viewer: crate::realtime::SocketViewer,
    permit: crate::realtime::SocketPermit,
) -> Response {
    // Realtime is server-pushed; clients send only heartbeats and bounded
    // activity-baseline requests. Cap application data far below
    // Axum/Tungstenite's 64 MiB default so a peer cannot force large
    // discarded message allocations.
    ws.read_buffer_size(crate::realtime::MAX_CLIENT_FRAME_BYTES)
        .max_message_size(crate::realtime::MAX_CLIENT_MESSAGE_BYTES)
        .max_frame_size(crate::realtime::MAX_CLIENT_FRAME_BYTES)
        .on_upgrade(move |socket| {
            crate::realtime::serve_socket(socket, realtime, db, viewer, permit)
        })
        .into_response()
}

struct ValidatedWebSocket {
    session_token: String,
    user: AuthUser,
}

fn validate_websocket_request(
    db: &DbPool,
    headers: &HeaderMap,
    allowed_origins: &[String],
) -> Result<ValidatedWebSocket, LificError> {
    match (
        websocket_origin_allowed(headers, allowed_origins),
        websocket_session_token(headers),
    ) {
        (false, _) => Err(LificError::Forbidden("websocket origin not allowed".into())),
        (true, None) => Err(LificError::Forbidden("authentication required".into())),
        (true, Some(token)) => {
            with_read(
                db,
                |conn| match crate::db::queries::users::validate_session(conn, token) {
                    Ok(user) => Ok(ValidatedWebSocket {
                        session_token: token.to_string(),
                        user: AuthUser {
                            id: user.id,
                            username: user.username,
                            display_name: user.display_name,
                            is_admin: user.is_admin,
                        },
                    }),
                    Err(LificError::BadRequest(message))
                        if message == crate::db::queries::users::INVALID_SESSION_MESSAGE =>
                    {
                        Err(LificError::Forbidden(
                            crate::db::queries::users::INVALID_SESSION_MESSAGE.into(),
                        ))
                    }
                    Err(error) => Err(error),
                },
            )
        }
    }
}

/// Whether the request's `Origin` is one of `allowed_origins` or the same
/// scheme and host the request was addressed to. A missing Origin passes;
/// the cookie write check in `crate::auth` requires one before asking.
pub(crate) fn websocket_origin_allowed(headers: &HeaderMap, allowed_origins: &[String]) -> bool {
    match headers.get(header::ORIGIN).map(|value| value.to_str()) {
        None => true,
        Some(Ok(origin)) => {
            allowed_origins.iter().any(|allowed| allowed == origin)
                || headers
                    .get(header::HOST)
                    .and_then(|value| value.to_str().ok())
                    .is_some_and(|host| {
                        websocket_same_origin(origin, host, websocket_request_scheme(headers))
                    })
        }
        Some(Err(_)) => false,
    }
}

fn websocket_request_scheme(headers: &HeaderMap) -> Option<&str> {
    headers
        .get("x-forwarded-proto")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .or_else(|| {
            headers
                .get("forwarded")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| {
                    value.split(';').find_map(|part| {
                        part.trim()
                            .strip_prefix("proto=")
                            .map(str::trim)
                            .filter(|proto| !proto.is_empty())
                    })
                })
        })
        // LIF-431: no forwarding metadata means the peer reached our own
        // listener directly, and that listener only speaks plaintext HTTP —
        // the browser-visible scheme is definitionally "http". Without this
        // fallback every direct same-origin handshake (`lific start` +
        // http://localhost:3456) was rejected 403, because browsers always
        // send an Origin header on WebSocket upgrades. An `https://` Origin
        // still mismatches and rejects, so a TLS-terminating proxy that
        // strips forwarding headers fails closed exactly as before.
        .or(Some("http"))
}

fn websocket_same_origin(origin: &str, host: &str, request_scheme: Option<&str>) -> bool {
    // Origin is a scheme and authority only. Parsing a full URL here would
    // silently discard user information, paths and queries before comparing.
    let Some((scheme, authority)) = origin.split_once("://") else {
        return false;
    };
    let (Some(default_port), Some(origin), Some(host)) = (
        websocket_default_port(scheme),
        crate::links::parse_http_authority(authority),
        crate::links::parse_http_authority(host),
    ) else {
        return false;
    };
    // port_u16() also returns None for an invalid port. Only an omitted
    // port means the scheme's default.
    let port = |a: &axum::http::uri::Authority| {
        a.port_u16()
            .or_else(|| (a.as_str() == a.host()).then_some(default_port))
    };
    request_scheme.is_some_and(|s| s.eq_ignore_ascii_case(scheme))
        && origin.host().eq_ignore_ascii_case(host.host())
        && port(&origin).is_some_and(|p| Some(p) == port(&host))
}

fn websocket_default_port(scheme: &str) -> Option<u16> {
    match scheme {
        "http" => Some(80),
        "https" => Some(443),
        _ => None,
    }
}

fn websocket_session_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::COOKIE)
        .and_then(|value| value.to_str().ok())
        .and_then(|cookie| {
            cookie.split(';').find_map(|part| {
                part.trim()
                    .strip_prefix("lific_token=")
                    .map(str::trim)
                    .filter(|token| token.starts_with("lific_sess_"))
            })
        })
}

// ── Shared helpers ───────────────────────────────────────────

/// Execute a read-only operation against the read pool.
fn with_read<F, T>(db: &DbPool, f: F) -> Result<T, LificError>
where
    F: FnOnce(&rusqlite::Connection) -> Result<T, LificError>,
{
    let conn = db.read()?;
    f(&conn)
}

/// LIF-488: drop relation identifiers into projects the caller cannot view
/// before issues are returned. See [`queries::retain_visible_relations`].
/// A signed-out reader of a published project isn't told that something
/// private holds an issue.
fn retain_visible_relations(
    db: &DbPool,
    identity: &Option<crate::resolve_caller::ResolvedIdentity>,
    issues: &mut [Issue],
) -> Result<(), LificError> {
    let visible = crate::authz::readable_project_ids(db, identity)?;
    with_read(db, |conn| {
        queries::retain_visible_relations(conn, issues, visible.as_ref());
        if identity.is_none() {
            for issue in issues.iter_mut() {
                issue.hidden_blocker = false;
            }
        }
        Ok(())
    })
}

/// Run a write operation in one transaction with the author the audit log
/// credits it to.
fn with_write<F, T>(db: &DbPool, f: F) -> Result<T, LificError>
where
    F: FnOnce(&rusqlite::Connection) -> Result<T, LificError>,
{
    db.transaction(|conn| f(conn))
}

/// Check if the authenticated user can manage a project (update settings, manage structure).
/// Returns Ok(()) if: user is admin, or user is project lead.
/// Default-deny: returns Forbidden when auth_user is None (OAuth tokens, legacy keys).
///
/// LIF-102: when `project.lead_user_id IS NULL`, only admins can edit. This
/// prevents the previous behavior where `Some(user.id) == None` was always
/// false and thus locked out every non-admin user. New projects default the
/// lead to the creator (see `create_project`), and the 011 migration backfills
/// existing unowned projects, so this branch should be rare in practice.
///
/// LIF-196: thin wrapper over `authz::require_role(.., Role::Lead)`, the
/// single enforcement primitive shared with MCP. Kept as its own function so
/// existing call sites (`api/resources.rs`, `api/projects.rs`) don't churn.
/// Since 3.0 a lead without a membership row is not enough: the role comes
/// from `project_members` (see `src/authz.rs`).
fn require_project_lead(
    db: &DbPool,
    identity: &Option<crate::resolve_caller::ResolvedIdentity>,
    project_id: i64,
) -> Result<(), LificError> {
    crate::authz::require_role(db, identity, project_id, Role::Lead)
}

/// LIF-197: thin wrapper over `authz::require_structure_role` for the
/// module/label/folder ("structure") endpoints. See that function's doc
/// comment for why it can't just be `require_role(.., Maintainer)`.
fn require_structure_role(
    db: &DbPool,
    identity: &Option<crate::resolve_caller::ResolvedIdentity>,
    project_id: i64,
) -> Result<(), LificError> {
    crate::authz::require_structure_role(db, identity, project_id)
}

/// LIF-197: thin wrapper over `authz::require_project_delete_role`, used by
/// `DELETE /api/projects/{id}`. See that function's doc comment for why the
/// legacy branch reproduces `require_admin` exactly rather than delegating
/// to `require_role(.., Lead)`.
fn require_project_delete(
    db: &DbPool,
    identity: &Option<crate::resolve_caller::ResolvedIdentity>,
    project_id: i64,
) -> Result<(), LificError> {
    crate::authz::require_project_delete_role(db, identity, project_id)
}

/// Require any authenticated user, and hand back who they are (LIF-233,
/// LIF-372). The single "is there a caller at all?" gate for the whole API:
/// used both by low-stakes instance-wide actions like sidebar project
/// ordering (which shouldn't need per-project lead/admin rights the way
/// structural project edits do) and by every per-user resource that needs an
/// owner to attribute to: saved views, project groups, comments, API keys,
/// bots, attachments.
///
/// Default-deny: returns Forbidden when identity is None. `LificError` has no
/// Unauthorized variant, so Forbidden (403) is what "no authenticated caller"
/// means here. Callers that only need the gate can discard the returned user.
///
/// LIFIC-10: in passwordless mode (`[auth] required = false`) the middleware
/// resolves a `ResolvedIdentity` (first-admin fallback) even for a
/// credential-less request, so this passes — fixing the auth-off bug where
/// `/api/projects/reorder` previously 403'd.
pub(super) fn require_user(
    identity: &Option<crate::resolve_caller::ResolvedIdentity>,
) -> Result<AuthUser, LificError> {
    identity
        .as_ref()
        .map(|i| i.user.clone())
        .ok_or_else(|| LificError::Forbidden("authentication required".into()))
}

/// Check if the authenticated user is an admin.
/// Default-deny: returns Forbidden when identity is None (legacy unbound
/// OAuth token pre-LIFIC-9 bootstrap, or a resolve failure).
///
/// LIFIC-10: consumes `ResolvedIdentity`. An unbound API key resolves to the
/// first admin (via `resolve_caller`), so it now passes — fixing the auth-off
/// bug where `/api/instance/settings` previously 403'd. The separate operator
/// signal is gone; `identity.user.is_admin` is the single check.
fn require_admin(
    identity: &Option<crate::resolve_caller::ResolvedIdentity>,
) -> Result<(), LificError> {
    match identity {
        Some(i) if i.user.is_admin => Ok(()),
        _ => Err(LificError::Forbidden("only an admin can do this".into())),
    }
}

// ── Cross-cutting endpoints ──────────────────────────────────

async fn health() -> &'static str {
    "ok"
}

async fn search(
    State(db): State<DbPool>,
    axum::Extension(identity): axum::Extension<Option<crate::resolve_caller::ResolvedIdentity>>,
    Query(q): Query<SearchQuery>,
) -> Result<Json<Vec<SearchResult>>, LificError> {
    // Cross-project read (LIF-197 scope item 2): non-visible projects are
    // simply absent from results, not an error — even when `q.project_id`
    // narrows the search to one project, since a non-member of that project
    // shouldn't be able to probe its existence via a 403 vs. empty-results
    // side channel here.
    //
    // LIF-476: when no hit contains every word, the results are the ranked
    // any-word fallback and each carries `partial_match: true`.
    let visible = crate::authz::readable_project_ids(&db, &identity)?;
    let results = with_read(&db, |conn| {
        queries::search_page(conn, &q, visible.as_ref()).map(|page| page.items)
    })?;
    Ok(Json(results))
}

/// LIF-476: the REST search the web palette calls flags fallback hits.
#[cfg(test)]
mod search_fallback_tests {
    use super::test_helpers::{json_get, json_post, parse_json, seed_project, test_app};

    #[tokio::test]
    async fn rest_search_flags_partial_matches_and_leaves_full_matches_unflagged() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;
        for title in ["Search ranking ignores empty titles", "Search is slow"] {
            json_post(
                &app,
                "/api/issues",
                serde_json::json!({ "project_id": project_id, "title": title }),
            )
            .await;
        }

        let full = parse_json(json_get(&app, "/api/search?query=search%20ranking").await).await;
        let full = full.as_array().unwrap();
        assert_eq!(full.len(), 1);
        assert!(full[0].get("partial_match").is_none(), "got: {full:?}");

        let partial =
            parse_json(json_get(&app, "/api/search?query=ranking%20zeppelin").await).await;
        let partial = partial.as_array().unwrap();
        assert_eq!(partial.len(), 1);
        assert_eq!(partial[0]["title"], "Search ranking ignores empty titles");
        assert_eq!(partial[0]["partial_match"], true);
    }
}

// ── Shared test helpers ──────────────────────────────────────

#[cfg(test)]
pub(crate) mod test_helpers {
    use axum::extract::connect_info::MockConnectInfo;
    use axum::http::Request;
    use axum::{Extension, Router};
    use http_body_util::BodyExt;
    use std::{net::SocketAddr, sync::Arc};
    use tower::ServiceExt;

    use crate::db::DbPool;
    use crate::db::models::*;

    pub struct RealtimeTestApp {
        pub app: Router,
        pub realtime: crate::realtime::RealtimeHub,
    }

    /// The loopback peer supplied to test routers. `MockConnectInfo` mirrors
    /// production's `into_make_service_with_connect_info` path for handlers
    /// that need the TCP peer. Tests that exercise forwarded headers opt into
    /// an explicit trusted range here; production defaults trust none.
    pub fn test_peer() -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], 4242))
    }

    /// Add the client-IP dependencies normally supplied by `lific start`.
    /// Callers can provide an untrusted peer to test spoofing defenses.
    pub fn with_client_ip_test_layers(router: Router, peer: SocketAddr) -> Router {
        let trusted_proxies = Arc::<[crate::ratelimit::IpNetwork]>::from(
            crate::ratelimit::parse_trusted_proxies(&["127.0.0.0/8".into()])
                .expect("test trusted proxy range must parse"),
        );
        router
            .layer(Extension(trusted_proxies))
            .layer(MockConnectInfo(peer))
    }

    /// A unique tempdir-backed attachment store for a test app, plus the
    /// config + rate-limiter extensions the attachment routes need. Layered
    /// onto every test app so the attachment endpoints work in tests without a
    /// real data dir.
    /// Returns the store plus the guard that owns its directory. Keep the
    /// guard alive for as long as the store is used; dropping it removes the
    /// directory, including while a failed assertion unwinds.
    pub fn test_attachment_store() -> (crate::storage::AttachmentStore, tempfile::TempDir) {
        let tmp = tempfile::tempdir().expect("test attachment tempdir");
        let store = crate::storage::AttachmentStore::new(tmp.path().to_path_buf());
        (store, tmp)
    }

    /// Layer the three attachment extensions onto a router under test.
    ///
    /// The tempdir guard is layered onto the router as a fourth extension so
    /// it lives exactly as long as the app under test does. No handler reads
    /// it; the router is simply the only thing here that outlives the store,
    /// and letting it own the guard means the scratch directory is removed
    /// when the test ends, panic or not, without every caller having to
    /// thread a guard binding through.
    pub fn with_attachment_layers(router: Router) -> Router {
        let (store, guard) = test_attachment_store();
        with_attachment_layers_store(router, store).layer(Extension(Arc::new(guard)))
    }

    pub fn with_attachment_layers_store(
        router: Router,
        store: crate::storage::AttachmentStore,
    ) -> Router {
        router
            .layer(Extension(store))
            .layer(Extension(super::AttachmentConfig::default()))
            .layer(Extension(Arc::new(super::AttachmentUploadLimiter(
                crate::ratelimit::RateLimiter::new(1000, std::time::Duration::from_secs(3600)),
            ))))
    }

    /// Attach a real, freshly minted session token to every request the test
    /// router serves, unless the test set its own `Authorization` header.
    ///
    /// `app_as_user` and `test_app` model "requests made by this signed-in
    /// person", and a signed-in person has a session. Several endpoints now
    /// require one explicitly (the recent-authentication rule on credential
    /// minting, account creation, admin grants, instance settings and
    /// membership grants), so the fixture has to supply the thing it always
    /// claimed to represent. The gate itself is proven separately, over the
    /// real middleware stack, in `api::auth::tests::lockdown` and
    /// `api::members::tests::recent_auth`.
    pub fn with_session_header(router: Router, db: &DbPool, user_id: i64) -> Router {
        let token = {
            let conn = db.write().expect("test session");
            crate::db::queries::users::create_session(&conn, user_id, None)
                .expect("mint test session")
                .token
        };
        router.layer(axum::middleware::from_fn(
            move |mut request: axum::http::Request<axum::body::Body>,
                  next: axum::middleware::Next| {
                let token = token.clone();
                async move {
                    if !request.headers().contains_key("authorization") {
                        request.headers_mut().insert(
                            "authorization",
                            format!("Bearer {token}").parse().expect("header"),
                        );
                    }
                    next.run(request).await
                }
            },
        ))
    }

    pub fn test_app() -> Router {
        test_app_with_realtime().app
    }

    /// Like [`test_app`] but with an explicit `[auth] required` value, for
    /// LIF-297's auth-optional web bootstrap tests.
    pub fn test_app_with_auth(required: bool) -> Router {
        test_app_with_realtime_and_auth(required).app
    }

    pub fn test_app_with_realtime() -> RealtimeTestApp {
        test_app_with_realtime_and_auth(true)
    }

    fn test_app_with_realtime_and_auth(required: bool) -> RealtimeTestApp {
        let db = crate::db::open_memory().expect("test db");
        // Insert a real admin row so FK constraints (e.g. projects.lead_user_id
        // now defaults to the creator — see LIF-102) pass. Direct SQL skips
        // argon2 hashing, keeping the test fixture cheap.
        let admin_id = {
            let conn = db.write().unwrap();
            conn.execute(
                "INSERT INTO users (username, email, password_hash, display_name, is_admin, is_bot)
                 VALUES ('test-admin', 'admin@test.local', 'x', 'Test Admin', 1, 0)",
                [],
            )
            .expect("seed test admin");
            conn.last_insert_rowid()
        };
        let realtime = crate::realtime::RealtimeHub::new();
        let app = with_client_ip_test_layers(
            with_attachment_layers(super::router(db.clone(), &[])),
            test_peer(),
        )
        .layer(Extension(realtime.clone()))
        .layer(Extension(crate::config::AuthConfig {
            allow_signup: true,
            required,
            secure_cookies: false,
        }))
        .layer(Extension(Some(AuthUser {
            id: admin_id,
            username: "test-admin".into(),
            display_name: "Test Admin".into(),
            is_admin: true,
        })))
        .layer(Extension(Some(crate::resolve_caller::ResolvedIdentity {
            user: AuthUser {
                id: admin_id,
                username: "test-admin".into(),
                display_name: "Test Admin".into(),
                is_admin: true,
            },
            transport: crate::actor::Transport::Web,
        })))
        .layer(Extension(Some(crate::resolve_caller::ResolvedIdentity {
            user: AuthUser {
                id: admin_id,
                username: "test-admin".into(),
                display_name: "Test Admin".into(),
                is_admin: true,
            },
            transport: crate::actor::Transport::Web,
        })))
        .layer(Extension(Some(crate::resolve_caller::ResolvedIdentity {
            user: AuthUser {
                id: admin_id,
                username: "test-admin".into(),
                display_name: "Test Admin".into(),
                is_admin: true,
            },
            transport: crate::actor::Transport::Web,
        })));
        let app = with_session_header(app, &db, admin_id);
        RealtimeTestApp { app, realtime }
    }

    /// Seed a project and return its id.
    pub async fn seed_project(app: &Router) -> (i64, serde_json::Value) {
        let body = serde_json::json!({
            "name": "Test Project",
            "identifier": "TST",
            "description": "integration test project"
        });
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/projects")
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(serde_json::to_vec(&body).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let val: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let id = val["id"].as_i64().unwrap();
        (id, val)
    }

    pub async fn json_post(
        app: &Router,
        uri: &str,
        body: serde_json::Value,
    ) -> axum::response::Response {
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(uri)
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(serde_json::to_vec(&body).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap()
    }

    pub async fn json_get(app: &Router, uri: &str) -> axum::response::Response {
        app.clone()
            .oneshot(
                Request::builder()
                    .method("GET")
                    .uri(uri)
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap()
    }

    pub async fn json_put(
        app: &Router,
        uri: &str,
        body: serde_json::Value,
    ) -> axum::response::Response {
        app.clone()
            .oneshot(
                Request::builder()
                    .method("PUT")
                    .uri(uri)
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(serde_json::to_vec(&body).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap()
    }

    pub async fn json_delete(app: &Router, uri: &str) -> axum::response::Response {
        app.clone()
            .oneshot(
                Request::builder()
                    .method("DELETE")
                    .uri(uri)
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap()
    }

    pub async fn json_patch(
        app: &Router,
        uri: &str,
        body: serde_json::Value,
    ) -> axum::response::Response {
        app.clone()
            .oneshot(
                Request::builder()
                    .method("PATCH")
                    .uri(uri)
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(serde_json::to_vec(&body).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap()
    }

    pub async fn parse_json(resp: axum::response::Response) -> serde_json::Value {
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        serde_json::from_slice(&bytes).unwrap()
    }

    /// Like [`app_as_user`], but with a realtime hub the caller can observe.
    ///
    /// `app_as_user` layers its own hub; a hub added *outside* that router is
    /// overwritten by it, so a test that wants to see what was broadcast has
    /// to supply it from the start.
    pub fn app_as_user_with_realtime(
        db: DbPool,
        user: &User,
        realtime: crate::realtime::RealtimeHub,
    ) -> Router {
        app_as_user_inner(db, user, realtime)
    }

    /// Build a test app authenticated as a specific user.
    pub fn app_as_user(db: DbPool, user: &User) -> Router {
        app_as_user_inner(db, user, crate::realtime::RealtimeHub::new())
    }

    fn app_as_user_inner(
        db: DbPool,
        user: &User,
        realtime: crate::realtime::RealtimeHub,
    ) -> Router {
        let auth_user = AuthUser {
            id: user.id,
            username: user.username.clone(),
            display_name: user.display_name.clone(),
            is_admin: user.is_admin,
        };
        let identity = crate::resolve_caller::ResolvedIdentity {
            user: auth_user.clone(),
            transport: crate::actor::Transport::Web,
        };
        let router = with_client_ip_test_layers(
            with_attachment_layers(super::router(db.clone(), &[])),
            test_peer(),
        )
        .layer(Extension(realtime))
        .layer(Extension(crate::config::AuthConfig {
            allow_signup: true,
            required: true,
            secure_cookies: false,
        }))
        .layer(Extension(Some(auth_user)))
        .layer(Extension(Some(identity)));
        with_session_header(router, &db, user.id)
    }

    /// Set up a DB with an admin, a project lead, a regular user, and a project.
    pub fn setup_lead_test() -> (DbPool, User, User, User, i64) {
        let db = crate::db::open_memory().expect("test db");
        let conn = db.write().unwrap();

        let admin = crate::db::queries::users::create_user(
            &conn,
            &CreateUser {
                username: "admin".into(),
                email: "admin@test.com".into(),
                password: "testpassword1".into(),
                display_name: None,
                is_admin: true,
                is_bot: false,
            },
        )
        .unwrap();

        let lead = crate::db::queries::users::create_user(
            &conn,
            &CreateUser {
                username: "lead".into(),
                email: "lead@test.com".into(),
                password: "testpassword1".into(),
                display_name: None,
                is_admin: false,
                is_bot: false,
            },
        )
        .unwrap();

        let regular = crate::db::queries::users::create_user(
            &conn,
            &CreateUser {
                username: "regular".into(),
                email: "regular@test.com".into(),
                password: "testpassword1".into(),
                display_name: None,
                is_admin: false,
                is_bot: false,
            },
        )
        .unwrap();

        let project = crate::db::queries::create_project(
            &conn,
            &CreateProject {
                name: "Lead Test".into(),
                identifier: "LDT".into(),
                lead_user_id: Some(lead.id),
                ..Default::default()
            },
        )
        .unwrap();

        drop(conn);
        (db, admin, lead, regular, project.id)
    }

    /// LIF-197: set up a DB with an admin and a project with a
    /// lead/maintainer/viewer member plus a non-member: the fixture the
    /// LIF-197 test matrix (and its LIF-198 MCP sibling) both need. Returns
    /// `(db, admin, lead, maintainer, viewer, non_member, project_id)`.
    pub fn setup_membership_test() -> (DbPool, User, User, User, User, User, i64) {
        let db = crate::db::open_memory().expect("test db");
        let conn = db.write().unwrap();

        let mk_user = |username: &str, is_admin: bool| {
            crate::db::queries::users::create_user(
                &conn,
                &CreateUser {
                    username: username.into(),
                    email: format!("{username}@test.com"),
                    password: "testpassword1".into(),
                    display_name: None,
                    is_admin,
                    is_bot: false,
                },
            )
            .unwrap()
        };

        let admin = mk_user("admin", true);
        let lead = mk_user("lead", false);
        let maintainer = mk_user("maintainer", false);
        let viewer = mk_user("viewer", false);
        let non_member = mk_user("non_member", false);

        let project = crate::db::queries::create_project(
            &conn,
            &CreateProject {
                name: "Membership Test".into(),
                identifier: "MEM".into(),
                lead_user_id: Some(lead.id),
                ..Default::default()
            },
        )
        .unwrap();

        crate::db::queries::members::upsert_member(
            &conn,
            project.id,
            maintainer.id,
            Role::Maintainer,
        )
        .unwrap();
        crate::db::queries::members::upsert_member(&conn, project.id, viewer.id, Role::Viewer)
            .unwrap();

        drop(conn);
        (db, admin, lead, maintainer, viewer, non_member, project.id)
    }
}

#[cfg(test)]
mod tests {
    use super::test_helpers::*;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    /// LIF-372: the single "is there a caller at all?" gate answers 403, not
    /// 400. Fourteen handlers (profile, keys, bots, comments) used to answer
    /// 400 for the same condition simply because each had written the check
    /// out by hand.
    #[tokio::test]
    async fn require_user_without_identity_is_403_authentication_required() {
        use axum::response::IntoResponse;

        let err = super::require_user(&None).expect_err("no identity must be rejected");
        let resp = err.into_response();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);

        let body = resp.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["error"], "authentication required");
    }

    #[tokio::test]
    async fn health_returns_ok() {
        let app = test_app();
        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/health")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }

    /// From PR #80. CORS is no longer applied here (the global layer in
    /// `server.rs` is the only one, see `production_cors_covers_all_route_surfaces`),
    /// so this keeps the part that still guards the API router itself: routes,
    /// state and the 404 fallback survive the final layers.
    #[tokio::test]
    async fn api_router_preserves_routes_and_fallback() {
        let app = super::router(
            crate::db::open_memory().unwrap(),
            &["https://example.com".to_string()],
        )
        .layer(axum::Extension(crate::config::AuthConfig {
            allow_signup: true,
            required: false,
            secure_cookies: false,
        }))
        .layer(axum::Extension(
            None::<crate::resolve_caller::ResolvedIdentity>,
        ));

        let health = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/health")
                    .header("origin", "https://example.com")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(health.status(), StatusCode::OK);

        let instance = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/instance")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(instance.status(), StatusCode::OK);

        let missing = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/does-not-exist")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);

        let issue = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/issues/1")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let fallback = app
            .fallback(|| async { StatusCode::IM_A_TEAPOT })
            .oneshot(
                Request::builder()
                    .uri("/api/does-not-exist")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            (issue.status(), fallback.status()),
            (StatusCode::NOT_FOUND, StatusCode::IM_A_TEAPOT),
            "numeric path extraction and application fallback must remain intact",
        );
    }

    #[tokio::test]
    async fn presented_invalid_api_key_returns_401() {
        let db = crate::db::open_memory().expect("test db");
        let valid_key =
            crate::auth::create_api_key(&db, "valid-test-key", None).expect("create valid key");
        let invalid_key = crate::auth::generate_api_key_token().unwrap();
        let invalid_key_id = crate::auth::api_key_id(&invalid_key);
        let never_issued = crate::auth::generate_api_key_token().unwrap();
        let app = crate::api::router(db.clone(), &[])
            .layer(axum::Extension(crate::realtime::RealtimeHub::new()))
            .layer(axum::Extension(crate::config::AuthConfig {
                allow_signup: true,
                required: true,
                secure_cookies: false,
            }))
            .layer(axum::middleware::from_fn_with_state(
                crate::auth::AuthState {
                    db: db.clone(),
                    public_url: "https://example.com".into(),
                    required: true,
                },
                crate::auth::require_api_key,
            ));

        // Control. Without this the two 401 assertions below could both pass
        // for an unrelated reason (misbuilt router, wrong route) and the test
        // would prove nothing.
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/projects")
                    .header("authorization", format!("Bearer {valid_key}"))
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "the valid key must authenticate, otherwise the 401s below are vacuous"
        );

        {
            // Keep checksum validation and the indexed lookup valid so the
            // middleware reaches its stored-hash comparison branch. This is a
            // state that cannot arise naturally; it exists only to reach that
            // branch.
            let conn = db.write().expect("test db write lock");
            conn.execute(
                "UPDATE api_keys SET key_id = ?1 WHERE name = 'valid-test-key'",
                rusqlite::params![invalid_key_id],
            )
            .expect("point lookup at the mismatched key");
        }

        // Deepest branch: checksum valid and key_id resolves to a row, but the
        // stored hash does not match. Guards the comparison itself, which a
        // never-issued key cannot reach because it fails at lookup first.
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/projects")
                    .header("authorization", format!("Bearer {invalid_key}"))
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

        // The realistic case: a well-formed key that was simply never issued.
        // Fails at the key_id lookup rather than the hash comparison, so it
        // covers a different branch than the assertion above.
        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/projects")
                    .header("authorization", format!("Bearer {never_issued}"))
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn issue_crud_round_trip_over_http() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;

        let created = json_post(
            &app,
            "/api/issues",
            serde_json::json!({
                "project_id": project_id,
                "title": "Created through HTTP"
            }),
        )
        .await;
        assert_eq!(created.status(), StatusCode::OK);
        let created = parse_json(created).await;
        assert_eq!(created["identifier"], "TST-1");
        let issue_id = created["id"].as_i64().expect("created issue id");

        let read = json_get(&app, &format!("/api/issues/{issue_id}")).await;
        assert_eq!(read.status(), StatusCode::OK);
        assert_eq!(parse_json(read).await["title"], "Created through HTTP");

        let updated = json_put(
            &app,
            &format!("/api/issues/{issue_id}"),
            serde_json::json!({ "title": "Updated through HTTP" }),
        )
        .await;
        assert_eq!(updated.status(), StatusCode::OK);
        assert_eq!(parse_json(updated).await["title"], "Updated through HTTP");

        let deleted = json_delete(&app, &format!("/api/issues/{issue_id}")).await;
        assert_eq!(deleted.status(), StatusCode::OK);
        assert_eq!(parse_json(deleted).await["deleted"], true);

        let missing = json_get(&app, &format!("/api/issues/{issue_id}")).await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn search_returns_results() {
        let app = test_app();
        let (project_id, _) = seed_project(&app).await;

        // Create an issue to search for
        let body = serde_json::json!({
            "project_id": project_id,
            "title": "Unique searchable title xyz"
        });
        app.clone()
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

        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/search?query=searchable")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let results: Vec<serde_json::Value> = serde_json::from_slice(&bytes).unwrap();
        assert!(!results.is_empty());
    }
}

/// LIF-197: project-scoped authorization enforcement across every REST
/// handler: the full viewer/maintainer/lead matrix.
#[cfg(test)]
mod authz_gating_tests {
    use super::test_helpers::*;
    use crate::db::models::*;
    use axum::http::StatusCode;
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::{
        Message,
        client::IntoClientRequest,
        protocol::frame::{
            Frame,
            coding::{Data, OpCode},
        },
    };

    // ── Reads: single-resource Viewer gate ──────────────────────

    #[tokio::test]
    async fn issue_read_denies_non_member_allows_viewer() {
        let (db, _admin, lead, _maintainer, viewer, non_member, project_id) =
            setup_membership_test();
        let lead_app = app_as_user(db.clone(), &lead);
        let issue = parse_json(
            json_post(
                &lead_app,
                "/api/issues",
                serde_json::json!({ "project_id": project_id, "title": "Secret work" }),
            )
            .await,
        )
        .await;
        let issue_id = issue["id"].as_i64().unwrap();

        let non_member_app = app_as_user(db.clone(), &non_member);
        assert_eq!(
            json_get(&non_member_app, &format!("/api/issues/{issue_id}"))
                .await
                .status(),
            StatusCode::FORBIDDEN
        );

        let viewer_app = app_as_user(db, &viewer);
        assert_eq!(
            json_get(&viewer_app, &format!("/api/issues/{issue_id}"))
                .await
                .status(),
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn page_and_plan_reads_follow_the_same_viewer_gate() {
        let (db, _admin, lead, _maintainer, viewer, non_member, project_id) =
            setup_membership_test();
        let lead_app = app_as_user(db.clone(), &lead);
        let page = parse_json(
            json_post(
                &lead_app,
                "/api/pages",
                serde_json::json!({ "project_id": project_id, "title": "Doc" }),
            )
            .await,
        )
        .await;
        let page_id = page["id"].as_i64().unwrap();
        let plan = parse_json(
            json_post(
                &lead_app,
                "/api/plans",
                serde_json::json!({ "project_id": project_id, "title": "Plan" }),
            )
            .await,
        )
        .await;
        let plan_id = plan["id"].as_i64().unwrap();

        let non_member_app = app_as_user(db.clone(), &non_member);
        assert_eq!(
            json_get(&non_member_app, &format!("/api/pages/{page_id}"))
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            json_get(&non_member_app, &format!("/api/plans/{plan_id}"))
                .await
                .status(),
            StatusCode::FORBIDDEN
        );

        let viewer_app = app_as_user(db, &viewer);
        assert_eq!(
            json_get(&viewer_app, &format!("/api/pages/{page_id}"))
                .await
                .status(),
            StatusCode::OK
        );
        assert_eq!(
            json_get(&viewer_app, &format!("/api/plans/{plan_id}"))
                .await
                .status(),
            StatusCode::OK
        );
    }

    // ── Reads: cross-project list/search filter instead of denying ──

    #[tokio::test]
    async fn issue_cross_project_list_filters_instead_of_denying() {
        let (db, _admin, lead, _maintainer, viewer, non_member, project_id) =
            setup_membership_test();
        let lead_app = app_as_user(db.clone(), &lead);
        json_post(
            &lead_app,
            "/api/issues",
            serde_json::json!({ "project_id": project_id, "title": "Members only" }),
        )
        .await;

        // No project_id filter → cross-project list. A non-member must get
        // 200 with an empty (filtered) result, never a 403.
        let non_member_app = app_as_user(db.clone(), &non_member);
        let resp = json_get(&non_member_app, "/api/issues").await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(parse_json(resp).await.as_array().unwrap().len(), 0);

        let viewer_app = app_as_user(db, &viewer);
        let resp = json_get(&viewer_app, "/api/issues").await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(parse_json(resp).await.as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn search_filters_out_non_visible_projects() {
        let (db, _admin, lead, _maintainer, _viewer, non_member, project_id) =
            setup_membership_test();
        let lead_app = app_as_user(db.clone(), &lead);
        json_post(
            &lead_app,
            "/api/issues",
            serde_json::json!({ "project_id": project_id, "title": "Unique searchable xyzzy" }),
        )
        .await;

        let non_member_app = app_as_user(db, &non_member);
        let resp = json_get(&non_member_app, "/api/search?query=xyzzy").await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(
            parse_json(resp).await.as_array().unwrap().is_empty(),
            "non-member must not see search hits from a project they can't see"
        );
    }

    #[tokio::test]
    async fn search_filters_hidden_hits_before_limiting() {
        let (db, admin, _lead, _maintainer, viewer, _non_member, visible_project_id) =
            setup_membership_test();
        {
            let conn = db.write().unwrap();
            crate::db::queries::create_issue(
                &conn,
                &crate::db::models::CreateIssue {
                    project_id: visible_project_id,
                    title: "oracle visible canary".into(),
                    ..Default::default()
                },
            )
            .unwrap();
            let hidden_project = crate::db::queries::create_project(
                &conn,
                &crate::db::models::CreateProject {
                    name: "Hidden Search".into(),
                    identifier: "HID".into(),
                    lead_user_id: Some(admin.id),
                    ..Default::default()
                },
            )
            .unwrap();
            for number in 0..3 {
                crate::db::queries::create_issue(
                    &conn,
                    &crate::db::models::CreateIssue {
                        project_id: hidden_project.id,
                        title: format!("oracle hidden {number}"),
                        ..Default::default()
                    },
                )
                .unwrap();
            }
        }

        let app = app_as_user(db, &viewer);
        let response = json_get(&app, "/api/search?query=oracle&mode=literal&limit=1").await;
        assert_eq!(response.status(), StatusCode::OK);
        let results = parse_json(response).await;
        let results = results.as_array().unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0]["identifier"], "MEM-1");
    }

    #[tokio::test]
    async fn project_list_filters_to_member_projects() {
        let (db, _admin, lead, _maintainer, _viewer, non_member, _project_id) =
            setup_membership_test();

        let non_member_app = app_as_user(db.clone(), &non_member);
        let list = parse_json(json_get(&non_member_app, "/api/projects").await).await;
        assert_eq!(list.as_array().unwrap().len(), 0);

        let lead_app = app_as_user(db, &lead);
        let list = parse_json(json_get(&lead_app, "/api/projects").await).await;
        assert_eq!(list.as_array().unwrap().len(), 1);
    }

    // ── Writes: content mutations gated at Maintainer ────────────

    #[tokio::test]
    async fn issue_create_gated_by_maintainer_role() {
        let (db, admin, lead, maintainer, viewer, non_member, project_id) = setup_membership_test();

        for (user, expect_ok) in [
            (&non_member, false),
            (&viewer, false),
            (&maintainer, true),
            (&lead, true),
            (&admin, true),
        ] {
            let app = app_as_user(db.clone(), user);
            let resp = json_post(
                &app,
                "/api/issues",
                serde_json::json!({ "project_id": project_id, "title": format!("by {}", user.username) }),
            )
            .await;
            let expected = if expect_ok {
                StatusCode::OK
            } else {
                StatusCode::FORBIDDEN
            };
            assert_eq!(
                resp.status(),
                expected,
                "{} create expected {expected}",
                user.username
            );
        }
    }

    #[tokio::test]
    async fn issue_update_and_delete_gated_by_maintainer_role() {
        let (db, _admin, lead, maintainer, viewer, non_member, project_id) =
            setup_membership_test();
        let maintainer_app = app_as_user(db.clone(), &maintainer);
        let issue = parse_json(
            json_post(
                &maintainer_app,
                "/api/issues",
                serde_json::json!({ "project_id": project_id, "title": "Target" }),
            )
            .await,
        )
        .await;
        let issue_id = issue["id"].as_i64().unwrap();

        let viewer_app = app_as_user(db.clone(), &viewer);
        assert_eq!(
            json_put(
                &viewer_app,
                &format!("/api/issues/{issue_id}"),
                serde_json::json!({"title": "hijack"})
            )
            .await
            .status(),
            StatusCode::FORBIDDEN
        );
        let non_member_app = app_as_user(db.clone(), &non_member);
        assert_eq!(
            json_put(
                &non_member_app,
                &format!("/api/issues/{issue_id}"),
                serde_json::json!({"title": "hijack"})
            )
            .await
            .status(),
            StatusCode::FORBIDDEN
        );

        let lead_app = app_as_user(db.clone(), &lead);
        assert_eq!(
            json_put(
                &lead_app,
                &format!("/api/issues/{issue_id}"),
                serde_json::json!({"title": "renamed"})
            )
            .await
            .status(),
            StatusCode::OK
        );

        assert_eq!(
            json_delete(&viewer_app, &format!("/api/issues/{issue_id}"))
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            json_delete(&lead_app, &format!("/api/issues/{issue_id}"))
                .await
                .status(),
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn page_and_plan_writes_gated_by_maintainer_role() {
        let (db, _admin, lead, maintainer, viewer, non_member, project_id) =
            setup_membership_test();

        for (user, expect_ok) in [
            (&viewer, false),
            (&non_member, false),
            (&maintainer, true),
            (&lead, true),
        ] {
            let app = app_as_user(db.clone(), user);
            let resp = json_post(
                &app,
                "/api/pages",
                serde_json::json!({ "project_id": project_id, "title": format!("page by {}", user.username) }),
            )
            .await;
            let expected = if expect_ok {
                StatusCode::OK
            } else {
                StatusCode::FORBIDDEN
            };
            assert_eq!(resp.status(), expected, "page create by {}", user.username);

            let resp = json_post(
                &app,
                "/api/plans",
                serde_json::json!({ "project_id": project_id, "title": format!("plan by {}", user.username) }),
            )
            .await;
            assert_eq!(resp.status(), expected, "plan create by {}", user.username);
        }
    }

    // ── Comments: Viewer can read + create; non-member cannot ───

    #[tokio::test]
    async fn comment_create_allows_viewer_denies_non_member() {
        let (db, _admin, lead, _maintainer, viewer, non_member, project_id) =
            setup_membership_test();
        let lead_app = app_as_user(db.clone(), &lead);
        let issue = parse_json(
            json_post(
                &lead_app,
                "/api/issues",
                serde_json::json!({ "project_id": project_id, "title": "Commentable" }),
            )
            .await,
        )
        .await;
        let issue_id = issue["id"].as_i64().unwrap();

        let viewer_app = app_as_user(db.clone(), &viewer);
        let resp = json_post(
            &viewer_app,
            &format!("/api/issues/{issue_id}/comments"),
            serde_json::json!({ "content": "viewers can comment" }),
        )
        .await;
        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "viewer must be allowed to comment"
        );

        let non_member_app = app_as_user(db, &non_member);
        let resp = json_post(
            &non_member_app,
            &format!("/api/issues/{issue_id}/comments"),
            serde_json::json!({ "content": "should not land" }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    }

    // ── Structure endpoints: loosened to Maintainer once enforced ──

    #[tokio::test]
    async fn structure_endpoints_viewer_denied_maintainer_allowed() {
        let (db, _admin, _lead, maintainer, viewer, non_member, project_id) =
            setup_membership_test();

        let viewer_app = app_as_user(db.clone(), &viewer);
        assert_eq!(
            json_post(
                &viewer_app,
                "/api/modules",
                serde_json::json!({"project_id": project_id, "name": "Nope"})
            )
            .await
            .status(),
            StatusCode::FORBIDDEN
        );
        let non_member_app = app_as_user(db.clone(), &non_member);
        assert_eq!(
            json_post(
                &non_member_app,
                "/api/labels",
                serde_json::json!({"project_id": project_id, "name": "nope"})
            )
            .await
            .status(),
            StatusCode::FORBIDDEN
        );

        let maintainer_app = app_as_user(db.clone(), &maintainer);
        assert_eq!(
            json_post(
                &maintainer_app,
                "/api/modules",
                serde_json::json!({"project_id": project_id, "name": "Backend"})
            )
            .await
            .status(),
            StatusCode::OK,
            "maintainer should manage structure once enforcement loosens the gate"
        );
        assert_eq!(
            json_post(
                &maintainer_app,
                "/api/folders",
                serde_json::json!({"project_id": project_id, "name": "Docs"})
            )
            .await
            .status(),
            StatusCode::OK
        );
    }

    // ── Project settings / delete: Lead ──────────────────────────

    #[tokio::test]
    async fn project_settings_update_maintainer_denied_lead_allowed() {
        let (db, _admin, lead, maintainer, _viewer, _non_member, project_id) =
            setup_membership_test();

        let maintainer_app = app_as_user(db.clone(), &maintainer);
        assert_eq!(
            json_put(
                &maintainer_app,
                &format!("/api/projects/{project_id}"),
                serde_json::json!({"name": "Nope"})
            )
            .await
            .status(),
            StatusCode::FORBIDDEN
        );

        let lead_app = app_as_user(db, &lead);
        assert_eq!(
            json_put(
                &lead_app,
                &format!("/api/projects/{project_id}"),
                serde_json::json!({"name": "Renamed"})
            )
            .await
            .status(),
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn project_delete_maintainer_denied_lead_allowed_when_enforced() {
        // Design decision #6: deletion loosens Admin -> Lead once enforced.
        let (db, _admin, lead, maintainer, _viewer, _non_member, project_id) =
            setup_membership_test();

        let maintainer_app = app_as_user(db.clone(), &maintainer);
        assert_eq!(
            json_delete(&maintainer_app, &format!("/api/projects/{project_id}"))
                .await
                .status(),
            StatusCode::FORBIDDEN
        );

        let lead_app = app_as_user(db, &lead);
        assert_eq!(
            json_delete(&lead_app, &format!("/api/projects/{project_id}"))
                .await
                .status(),
            StatusCode::OK
        );
    }

    // ── Cross-project relations: role required on BOTH sides ─────

    #[tokio::test]
    async fn relation_link_requires_maintainer_on_both_projects() {
        let (db, _admin, lead, maintainer, _viewer, _non_member, project_id) =
            setup_membership_test();
        let lead_app = app_as_user(db.clone(), &lead);
        let issue_a = parse_json(
            json_post(
                &lead_app,
                "/api/issues",
                serde_json::json!({"project_id": project_id, "title": "A"}),
            )
            .await,
        )
        .await;

        let other_project_id = {
            let conn = db.write().unwrap();
            crate::db::queries::create_project(
                &conn,
                &CreateProject {
                    name: "Other".into(),
                    identifier: "OTH".into(),
                    lead_user_id: Some(lead.id),
                    ..Default::default()
                },
            )
            .unwrap()
            .id
        };
        let issue_b = parse_json(
            json_post(
                &lead_app,
                "/api/issues",
                serde_json::json!({"project_id": other_project_id, "title": "B"}),
            )
            .await,
        )
        .await;

        let maintainer_app = app_as_user(db.clone(), &maintainer);
        let link_body = serde_json::json!({
            "source": issue_a["identifier"], "target": issue_b["identifier"], "relation_type": "relates_to"
        });
        assert_eq!(
            json_post(&maintainer_app, "/api/issues/link", link_body.clone())
                .await
                .status(),
            StatusCode::FORBIDDEN,
            "maintainer has no role on the target's project"
        );

        {
            let conn = db.write().unwrap();
            crate::db::queries::members::upsert_member(
                &conn,
                other_project_id,
                maintainer.id,
                Role::Maintainer,
            )
            .unwrap();
        }
        assert_eq!(
            json_post(&maintainer_app, "/api/issues/link", link_body)
                .await
                .status(),
            StatusCode::OK,
            "maintainer now has Maintainer on both sides"
        );
    }

    // ── Workspace-level (project-less) pages: admin-only ─────────

    #[tokio::test]
    async fn workspace_page_mutation_requires_admin() {
        let (db, admin, _lead, maintainer, _viewer, _non_member, _project_id) =
            setup_membership_test();

        let maintainer_app = app_as_user(db.clone(), &maintainer);
        assert_eq!(
            json_post(
                &maintainer_app,
                "/api/pages",
                serde_json::json!({"title": "Workspace doc"})
            )
            .await
            .status(),
            StatusCode::FORBIDDEN
        );

        let admin_app = app_as_user(db, &admin);
        assert_eq!(
            json_post(
                &admin_app,
                "/api/pages",
                serde_json::json!({"title": "Workspace doc"})
            )
            .await
            .status(),
            StatusCode::OK
        );
    }

    // ── Admin override: non-member admin reads/writes/manages members ──

    #[tokio::test]
    async fn admin_non_member_can_read_write_and_manage_members_across_the_board() {
        // LIF-201 gap: authz.rs's `enforced_admin_non_member_allowed_all_levels`
        // exercises the require_role primitive directly; this spot-checks the
        // same guarantee through the actual REST handlers the primitive
        // gates, on a project the admin holds no membership row on at all.
        let (db, admin, lead, _maintainer, _viewer, non_member, project_id) =
            setup_membership_test();
        let lead_app = app_as_user(db.clone(), &lead);
        let issue = parse_json(
            json_post(
                &lead_app,
                "/api/issues",
                serde_json::json!({ "project_id": project_id, "title": "Admin spot-check" }),
            )
            .await,
        )
        .await;
        let issue_id = issue["id"].as_i64().unwrap();

        let admin_app = app_as_user(db.clone(), &admin);

        // Read: project + issue, despite no membership row for admin.
        assert_eq!(
            json_get(&admin_app, &format!("/api/projects/{project_id}"))
                .await
                .status(),
            StatusCode::OK,
            "admin must read a project they're not a member of"
        );
        assert_eq!(
            json_get(&admin_app, &format!("/api/issues/{issue_id}"))
                .await
                .status(),
            StatusCode::OK
        );

        // Write: create + update.
        assert_eq!(
            json_post(
                &admin_app,
                "/api/issues",
                serde_json::json!({ "project_id": project_id, "title": "by admin" })
            )
            .await
            .status(),
            StatusCode::OK
        );
        assert_eq!(
            json_put(
                &admin_app,
                &format!("/api/issues/{issue_id}"),
                serde_json::json!({"title": "renamed by admin"})
            )
            .await
            .status(),
            StatusCode::OK
        );

        // Manage members: admin adds a member despite not being one itself
        // (also covered at the members-endpoint level by
        // `admin_can_manage_members_of_a_project_they_are_not_in` in
        // api/members.rs — kept here too as the "everywhere" spot-check).
        assert_eq!(
            json_post(
                &admin_app,
                &format!("/api/projects/{project_id}/members"),
                serde_json::json!({ "user_id": non_member.id, "role": "viewer" }),
            )
            .await
            .status(),
            StatusCode::OK
        );
    }

    // ── Token-backed lockout regression (the epic's landmine) ─────
    //
    // LIF-DOC-7 decision #9 / LIF-204: OAuth tokens resolve to a real
    // `AuthUser` via `require_api_key` (proven in isolation by
    // `auth.rs`'s `oauth_token_rest_request_resolves_to_correct_auth_user`).
    // Every test above this point proves the *role* matrix using
    // `app_as_user`, which injects `Extension<Option<AuthUser>>` directly —
    // it never exercises the real bearer-token → middleware → handler path.
    // This test closes that gap at the layer closest to production: the
    // actual `api::router` wrapped in the actual `require_api_key`
    // middleware (mirroring `main.rs`'s `authed_routes`), fed a real OAuth
    // bearer token. A token bound to a project member (maintainer)
    // must succeed on read AND write — the specific "member gets bricked by
    // default-deny" failure mode the design doc calls the lockout landmine.
    // A token bound to a non-member must still be denied on both.

    #[tokio::test]
    async fn oauth_token_backed_member_succeeds_non_member_denied_when_enforced() {
        use axum::http::{Request, StatusCode as SC};
        use rusqlite::params;
        use tower::ServiceExt;

        let (db, _admin, _lead, maintainer, _viewer, non_member, project_id) =
            setup_membership_test();

        let issue_id = {
            let conn = db.write().unwrap();
            crate::db::queries::create_issue(
                &conn,
                &crate::db::models::CreateIssue {
                    project_id,
                    title: "Token-guarded".into(),
                    description: String::new(),
                    status: Status::Todo,
                    priority: Priority::Medium,
                    module_id: None,
                    start_date: None,
                    target_date: None,
                    labels: vec![],
                    source: None,
                    ..Default::default()
                },
            )
            .unwrap()
            .id
        };

        fn insert_oauth_token(db: &crate::db::DbPool, suffix: &str, user_id: i64) -> String {
            let token = format!("lific_at_test-{suffix}");
            let hash = crate::auth::sha256_hex(token.as_bytes());
            let expires = (chrono::Utc::now() + chrono::Duration::hours(1)).to_rfc3339();
            let client_id = format!("client-{suffix}");
            let conn = db.write().unwrap();
            conn.execute(
                "INSERT INTO oauth_clients (client_id, client_name, redirect_uris) VALUES (?1, 'Test', '[\"http://localhost\"]')",
                params![client_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO oauth_tokens (access_token, client_id, expires_at, scope, user_id) VALUES (?1, ?2, ?3, 'mcp', ?4)",
                params![hash, client_id, expires, user_id],
            )
            .unwrap();
            token
        }

        let member_token = insert_oauth_token(&db, "member", maintainer.id);
        let outsider_token = insert_oauth_token(&db, "outsider", non_member.id);

        let auth_state = crate::auth::AuthState {
            db: db.clone(),
            public_url: "https://example.com".into(),
            required: true,
        };
        // The real request path: api::router behind the real require_api_key
        // middleware — not the app_as_user() Extension-injection shortcut.
        let app = crate::api::router(db.clone(), &[])
            .layer(axum::Extension(crate::realtime::RealtimeHub::new()))
            .layer(axum::Extension(crate::config::AuthConfig {
                allow_signup: true,
                required: true,
                secure_cookies: false,
            }))
            .layer(axum::middleware::from_fn_with_state(
                auth_state,
                crate::auth::require_api_key,
            ));

        async fn get_with_token(app: axum::Router, uri: String, token: &str) -> SC {
            app.oneshot(
                Request::builder()
                    .uri(uri)
                    .header("authorization", format!("Bearer {token}"))
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap()
            .status()
        }

        async fn post_with_token(
            app: axum::Router,
            uri: String,
            body: serde_json::Value,
            token: &str,
        ) -> SC {
            app.oneshot(
                Request::builder()
                    .method("POST")
                    .uri(uri)
                    .header("content-type", "application/json")
                    .header("authorization", format!("Bearer {token}"))
                    .body(axum::body::Body::from(serde_json::to_vec(&body).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap()
            .status()
        }

        // Token-backed MEMBER succeeds on read + write.
        assert_eq!(
            get_with_token(
                app.clone(),
                format!("/api/issues/{issue_id}"),
                &member_token
            )
            .await,
            SC::OK,
            "token-backed member must be able to read"
        );
        assert_eq!(
            post_with_token(
                app.clone(),
                "/api/issues".into(),
                serde_json::json!({ "project_id": project_id, "title": "by token member" }),
                &member_token
            )
            .await,
            SC::OK,
            "token-backed member must be able to write"
        );

        // Token-backed NON-MEMBER is denied on both.
        assert_eq!(
            get_with_token(
                app.clone(),
                format!("/api/issues/{issue_id}"),
                &outsider_token
            )
            .await,
            SC::FORBIDDEN,
            "token-backed non-member must be denied on read"
        );
        assert_eq!(
            post_with_token(
                app.clone(),
                "/api/issues".into(),
                serde_json::json!({ "project_id": project_id, "title": "by token outsider" }),
                &outsider_token
            )
            .await,
            SC::FORBIDDEN,
            "token-backed non-member must be denied on write"
        );
    }

    // ── LIF-518: what legacy mode allowed is gone ─────────────────

    #[tokio::test]
    async fn legacy_open_access_is_gone() {
        // setup_lead_test: a lead, an admin, and an authenticated non-member,
        // the caller legacy mode let read and write everything.
        let (db, admin, lead, regular, project_id) = setup_lead_test();
        let random_app = app_as_user(db.clone(), &regular);

        assert_eq!(
            json_get(&random_app, &format!("/api/projects/{project_id}"))
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            json_post(
                &random_app,
                "/api/issues",
                serde_json::json!({ "project_id": project_id, "title": "No longer open" })
            )
            .await
            .status(),
            StatusCode::FORBIDDEN
        );

        // The lead manages structure and may delete the project, which the
        // legacy delete gate kept for admins alone.
        let lead_app = app_as_user(db.clone(), &lead);
        assert_eq!(
            json_post(
                &lead_app,
                "/api/modules",
                serde_json::json!({"project_id": project_id, "name": "Yes"})
            )
            .await
            .status(),
            StatusCode::OK
        );
        let admin_app = app_as_user(db, &admin);
        assert_eq!(
            json_get(&admin_app, &format!("/api/projects/{project_id}"))
                .await
                .status(),
            StatusCode::OK
        );
        assert_eq!(
            json_delete(&lead_app, &format!("/api/projects/{project_id}"))
                .await
                .status(),
            StatusCode::OK
        );
    }

    fn websocket_session() -> (crate::db::DbPool, String) {
        let db = crate::db::open_memory().expect("test db");
        let token = {
            let conn = db.write().unwrap();
            let user = crate::db::queries::users::create_user(
                &conn,
                &crate::db::models::CreateUser {
                    username: "ws-user".into(),
                    email: "ws@test.local".into(),
                    password: "testpassword1".into(),
                    display_name: None,
                    is_admin: false,
                    is_bot: false,
                },
            )
            .unwrap();
            crate::db::queries::users::create_session(&conn, user.id, None)
                .unwrap()
                .token
        };
        (db, token)
    }

    async fn websocket_test_server(
        db: crate::db::DbPool,
        realtime: crate::realtime::RealtimeHub,
    ) -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let app = super::router(db, &[]).layer(axum::Extension(realtime));
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        (format!("ws://{address}/api/events/ws"), server)
    }

    fn websocket_request(url: &str, token: &str) -> axum::http::Request<()> {
        let mut request = url.into_client_request().unwrap();
        request.headers_mut().insert(
            axum::http::header::COOKIE,
            format!("lific_token={token}").parse().unwrap(),
        );
        request
    }

    type TestWebSocket = tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >;
    const ACTIVITY_BASELINE_REQUEST: &str = r#"{"type":"activity.baseline.request"}"#;

    async fn request_activity_baseline(socket: &mut TestWebSocket) -> i64 {
        request_activity_baseline_with(socket, ACTIVITY_BASELINE_REQUEST.to_owned()).await
    }

    async fn request_activity_baseline_with(socket: &mut TestWebSocket, request: String) -> i64 {
        socket.send(Message::Text(request.into())).await.unwrap();
        receive_activity_baseline(socket).await
    }

    async fn receive_activity_baseline(socket: &mut TestWebSocket) -> i64 {
        loop {
            let event = next_realtime_event(socket).await;
            if event["type"] == "activity.baseline" {
                return event["day_count"].as_i64().unwrap();
            }
        }
    }

    /// Read the next application event, skipping the server's liveness pings
    /// (and the client's own automatic pongs), which can arrive at any point
    /// once a test advances the clock past the server ping interval.
    async fn next_realtime_event(socket: &mut TestWebSocket) -> serde_json::Value {
        loop {
            let received =
                tokio::time::timeout(std::time::Duration::from_secs(2), socket.next()).await;
            match received {
                Ok(Some(Ok(Message::Text(text)))) => return serde_json::from_str(&text).unwrap(),
                Ok(Some(Ok(Message::Ping(_) | Message::Pong(_)))) => continue,
                other => panic!("expected a realtime event, got {other:?}"),
            }
        }
    }

    fn activity_baseline_request(bytes: usize) -> String {
        let mut request = ACTIVITY_BASELINE_REQUEST.to_owned();
        assert!(request.len() <= bytes);
        request.extend(std::iter::repeat_n(' ', bytes - request.len()));
        request
    }

    async fn send_fragmented_text(socket: &mut TestWebSocket, text: String) {
        let frame_bytes = crate::realtime::MAX_CLIENT_FRAME_BYTES;
        for (index, chunk) in text.as_bytes().chunks(frame_bytes).enumerate() {
            let opcode = if index == 0 {
                OpCode::Data(Data::Text)
            } else {
                OpCode::Data(Data::Continue)
            };
            let is_final = (index + 1) * frame_bytes >= text.len();
            socket
                .send(Message::Frame(Frame::message(
                    chunk.to_vec(),
                    opcode,
                    is_final,
                )))
                .await
                .unwrap();
        }
    }

    async fn assert_websocket_closed(socket: &mut TestWebSocket) {
        loop {
            let received =
                tokio::time::timeout(std::time::Duration::from_secs(1), socket.next()).await;
            // Liveness pings queued before the close are not the close itself.
            if matches!(received, Ok(Some(Ok(Message::Ping(_) | Message::Pong(_))))) {
                continue;
            }
            assert!(
                matches!(
                    received,
                    Ok(Some(Ok(Message::Close(_)))) | Ok(Some(Err(_))) | Ok(None)
                ),
                "expected the socket to be closed, got {received:?}"
            );
            return;
        }
    }

    #[tokio::test]
    async fn websocket_socket_cap_rejects_before_upgrade() {
        let (db, token) = websocket_session();
        let realtime = crate::realtime::RealtimeHub::new();
        let (url, server) = websocket_test_server(db, realtime).await;
        let mut sockets = Vec::new();

        for _ in 0..crate::realtime::MAX_SOCKETS_PER_USER {
            let (mut socket, _) = tokio_tungstenite::connect_async(websocket_request(&url, &token))
                .await
                .unwrap();
            request_activity_baseline(&mut socket).await;
            sockets.push(socket);
        }

        match tokio_tungstenite::connect_async(websocket_request(&url, &token)).await {
            Err(tokio_tungstenite::tungstenite::Error::Http(response)) => {
                assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
            }
            Ok(_) => panic!("socket cap must reject before returning HTTP 101"),
            Err(error) => panic!("expected HTTP rejection, got {error}"),
        }

        let mut released = sockets.pop().unwrap();
        released.close(None).await.unwrap();
        assert_websocket_closed(&mut released).await;
        let (mut replacement, _) =
            tokio_tungstenite::connect_async(websocket_request(&url, &token))
                .await
                .expect("closing a socket must release its permit");
        request_activity_baseline(&mut replacement).await;

        server.abort();
    }

    #[tokio::test]
    async fn websocket_reuses_recent_activity_baseline() {
        let (db, token) = websocket_session();
        let realtime = crate::realtime::RealtimeHub::new();
        let (url, server) = websocket_test_server(db.clone(), realtime).await;
        let (mut socket, _) = tokio_tungstenite::connect_async(websocket_request(&url, &token))
            .await
            .unwrap();

        let initial = request_activity_baseline(&mut socket).await;
        {
            let conn = db.write().unwrap();
            crate::db::queries::create_project(
                &conn,
                &crate::db::models::CreateProject {
                    name: "After baseline".into(),
                    identifier: "AFTER".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        }

        assert_eq!(request_activity_baseline(&mut socket).await, initial);
        server.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn websocket_refreshes_activity_baseline_after_cache_expiry() {
        let (db, token) = websocket_session();
        let realtime = crate::realtime::RealtimeHub::new();
        let project_id = websocket_project(&db, "EXP");
        let (url, server) = websocket_test_server(db.clone(), realtime).await;
        let (mut socket, _) = tokio_tungstenite::connect_async(websocket_request(&url, &token))
            .await
            .unwrap();

        let initial = request_activity_baseline(&mut socket).await;
        websocket_module(&db, project_id, "After baseline expiry");

        tokio::time::advance(std::time::Duration::from_secs(60)).await;
        assert_eq!(request_activity_baseline(&mut socket).await, initial + 1);
        server.abort();
    }

    #[tokio::test]
    async fn websocket_closes_on_client_message_flood() {
        let (db, token) = websocket_session();
        let realtime = crate::realtime::RealtimeHub::new();
        let (url, server) = websocket_test_server(db, realtime).await;
        let (mut socket, _) = tokio_tungstenite::connect_async(websocket_request(&url, &token))
            .await
            .unwrap();

        for _ in 0..=crate::realtime::MAX_CLIENT_MESSAGES_PER_WINDOW {
            socket.send(Message::Pong(Vec::new().into())).await.unwrap();
        }

        assert!(matches!(
            tokio::time::timeout(std::time::Duration::from_secs(1), socket.next()).await,
            Ok(Some(Ok(Message::Close(_))))
        ));
        server.abort();
    }

    #[tokio::test]
    async fn websocket_enforces_frame_and_message_size_boundaries() {
        let (db, token) = websocket_session();
        let realtime = crate::realtime::RealtimeHub::new();
        let (url, server) = websocket_test_server(db, realtime).await;

        let (mut max_frame, _) = tokio_tungstenite::connect_async(websocket_request(&url, &token))
            .await
            .unwrap();
        assert_eq!(
            request_activity_baseline_with(
                &mut max_frame,
                activity_baseline_request(crate::realtime::MAX_CLIENT_FRAME_BYTES),
            )
            .await,
            0
        );

        let (mut oversized_frame, _) =
            tokio_tungstenite::connect_async(websocket_request(&url, &token))
                .await
                .unwrap();
        oversized_frame
            .send(Message::Text(
                activity_baseline_request(crate::realtime::MAX_CLIENT_FRAME_BYTES + 1).into(),
            ))
            .await
            .unwrap();
        assert_websocket_closed(&mut oversized_frame).await;

        let (mut max_message, _) =
            tokio_tungstenite::connect_async(websocket_request(&url, &token))
                .await
                .unwrap();
        send_fragmented_text(
            &mut max_message,
            activity_baseline_request(crate::realtime::MAX_CLIENT_MESSAGE_BYTES),
        )
        .await;
        assert_eq!(receive_activity_baseline(&mut max_message).await, 0);

        let (mut oversized_message, _) =
            tokio_tungstenite::connect_async(websocket_request(&url, &token))
                .await
                .unwrap();
        send_fragmented_text(
            &mut oversized_message,
            activity_baseline_request(crate::realtime::MAX_CLIENT_MESSAGE_BYTES + 1),
        )
        .await;
        assert_websocket_closed(&mut oversized_message).await;

        server.abort();
    }

    #[tokio::test]
    async fn websocket_closes_incomplete_fragment_when_the_peer_answers_nothing() {
        let (db, token) = websocket_session();
        let realtime = crate::realtime::RealtimeHub::new();
        let (url, server) = websocket_test_server(db, realtime).await;
        let (mut socket, _) = tokio_tungstenite::connect_async(websocket_request(&url, &token))
            .await
            .unwrap();

        // Open a fragment and never finish it. The socket is genuinely live at
        // this point: a client ping still round-trips.
        socket
            .send(Message::Frame(Frame::message(
                Vec::new(),
                OpCode::Data(Data::Text),
                false,
            )))
            .await
            .unwrap();
        socket
            .send(Message::Ping(vec![1, 2, 3].into()))
            .await
            .unwrap();
        assert!(matches!(
            socket.next().await,
            Some(Ok(Message::Pong(payload))) if payload.as_ref() == [1, 2, 3]
        ));

        // Then go completely silent. The client is never polled or flushed
        // again, so tungstenite never answers the server's liveness pings
        // either, and the progress deadline is the only thing left to fire.
        tokio::time::pause();
        tokio::time::advance(std::time::Duration::from_secs(121)).await;
        tokio::time::resume();
        assert_websocket_closed(&mut socket).await;

        server.abort();
    }

    #[tokio::test]
    async fn websocket_keeps_a_passive_client_alive_on_protocol_pongs_alone() {
        let (db, token) = websocket_session();
        let realtime = crate::realtime::RealtimeHub::new();
        let (url, server) = websocket_test_server(db, realtime).await;
        let (mut socket, _) = tokio_tungstenite::connect_async(websocket_request(&url, &token))
            .await
            .unwrap();

        // Round-trip once so the socket task is definitely running, and its
        // ping timer definitely started, before the test moves the clock.
        assert_eq!(request_activity_baseline(&mut socket).await, 0);

        // Six steps of just over the ping interval is more than 180 seconds,
        // well past the 120 second progress deadline. The client never sends an
        // application message: only tungstenite's automatic replies to the
        // server's pings keep it alive, which is exactly what an existing
        // passive client does with no code changes at all. Each step overshoots
        // the interval slightly because the socket task starts its ping timer a
        // moment after the test reads the clock.
        for step in 0..6 {
            tokio::time::pause();
            tokio::time::advance(std::time::Duration::from_secs(31)).await;
            tokio::time::resume();

            let received =
                tokio::time::timeout(std::time::Duration::from_secs(1), socket.next()).await;
            assert!(
                matches!(received, Ok(Some(Ok(Message::Ping(_))))),
                "step {step}: expected a server liveness ping, got {received:?}"
            );
            // Push the queued pong out and give the server a moment to read it.
            socket.flush().await.unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }

        assert_eq!(request_activity_baseline(&mut socket).await, 0);
        server.abort();
    }

    #[tokio::test]
    async fn websocket_resync_invalidates_the_cached_activity_baseline() {
        let (db, token) = websocket_session();
        // A one-slot channel lags the socket's receiver as soon as the test
        // queues more than one event without yielding to the socket task.
        let realtime = crate::realtime::RealtimeHub::with_capacity(1);
        let project_id = websocket_project(&db, "RSNC");
        let (url, server) = websocket_test_server(db.clone(), realtime.clone()).await;
        let (mut socket, _) = tokio_tungstenite::connect_async(websocket_request(&url, &token))
            .await
            .unwrap();

        let initial = request_activity_baseline(&mut socket).await;
        websocket_module(&db, project_id, "After resync");

        // Queued synchronously: the socket task cannot drain between sends, so
        // its receiver overflows and the next recv reports a lag.
        for project_id in 1..=3 {
            realtime.send(crate::realtime::RealtimeEvent::ProjectUpdated { project_id });
        }
        assert_eq!(
            next_realtime_event(&mut socket).await["type"],
            "resync.required"
        );

        // The resync must drop the 60 second baseline cache with it. Without
        // that this still answers `initial`, telling a client that was just
        // told its view is stale to resync against the stale number.
        assert_eq!(request_activity_baseline(&mut socket).await, initial + 1);
        server.abort();
    }

    // ── LIF-583: anonymous sockets on published projects ─────────

    async fn anonymous_websocket_server(
        db: crate::db::DbPool,
        realtime: crate::realtime::RealtimeHub,
    ) -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let mut auth = crate::config::Config::default().auth;
        auth.required = true;
        let app = super::router(db, &[])
            .layer(axum::Extension(realtime))
            .layer(axum::Extension(auth))
            .layer(axum::Extension(std::sync::Arc::new(
                super::AnonymousReads::new(std::sync::Arc::from(Vec::new())),
            )));
        let server = tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .await
            .unwrap();
        });
        (format!("ws://{address}/api/events/ws"), server)
    }

    #[tokio::test]
    async fn an_anonymous_socket_follows_published_projects_only() {
        let db = crate::db::open_memory().expect("test db");
        let (published, private) = {
            let conn = db.write().unwrap();
            let project = |identifier: &str| {
                crate::db::queries::create_project(
                    &conn,
                    &crate::db::models::CreateProject {
                        name: identifier.into(),
                        identifier: identifier.into(),
                        ..Default::default()
                    },
                )
                .unwrap()
                .id
            };
            let (published, private) = (project("PUB"), project("PRIV"));
            conn.execute(
                "UPDATE projects SET is_public = 1 WHERE id = ?1",
                [published],
            )
            .unwrap();
            (published, private)
        };
        let realtime = crate::realtime::RealtimeHub::new();
        let (url, server) = anonymous_websocket_server(db, realtime.clone()).await;
        let (mut socket, _) = tokio_tungstenite::connect_async(url.as_str())
            .await
            .expect("a visitor with no cookie opens a socket");
        // The baseline round trip proves the socket loop is running before
        // anything is sent.
        request_activity_baseline(&mut socket).await;

        // One at a time, each followed by a baseline round trip: an event the
        // socket forwarded would arrive before the baseline answer.
        let hidden = [
            (
                crate::realtime::RealtimeEvent::ProjectUpdated {
                    project_id: private,
                },
                None,
            ),
            (
                crate::realtime::RealtimeEvent::ProjectCreated {
                    project_id: published,
                },
                Some(vec![1]),
            ),
        ];
        for (event, users) in hidden {
            match users {
                Some(users) => realtime.send_to_users(event, users),
                None => realtime.send(event),
            }
            socket
                .send(Message::Text(ACTIVITY_BASELINE_REQUEST.into()))
                .await
                .unwrap();
            let next = next_realtime_event(&mut socket).await;
            assert_eq!(next["type"], "activity.baseline", "{next}");
        }
        realtime.send(crate::realtime::RealtimeEvent::ProjectUpdated {
            project_id: published,
        });
        let event = next_realtime_event(&mut socket).await;
        assert_eq!(event["type"], "project.updated", "{event}");
        assert_eq!(event["project_id"], published, "{event}");
        server.abort();
    }

    /// The session cookie is httpOnly, so a browser whose session expired
    /// cannot drop it. Its socket reads as anonymous, like its REST reads,
    /// rather than being refused.
    #[tokio::test]
    async fn a_socket_with_a_dead_session_reads_as_anonymous() {
        let (db, token) = websocket_session();
        let published = {
            let conn = db.write().unwrap();
            let project = crate::db::queries::create_project(
                &conn,
                &crate::db::models::CreateProject {
                    name: "PUB".into(),
                    identifier: "PUB".into(),
                    ..Default::default()
                },
            )
            .unwrap();
            conn.execute(
                "UPDATE projects SET is_public = 1 WHERE id = ?1",
                [project.id],
            )
            .unwrap();
            conn.execute("DELETE FROM sessions", []).unwrap();
            assert!(crate::db::queries::users::validate_session(&conn, &token).is_err());
            project.id
        };
        let realtime = crate::realtime::RealtimeHub::new();
        let (url, server) = anonymous_websocket_server(db, realtime.clone()).await;
        let (mut socket, _) = tokio_tungstenite::connect_async(websocket_request(&url, &token))
            .await
            .expect("a dead session cookie downgrades to an anonymous socket");
        request_activity_baseline(&mut socket).await;
        realtime.send(crate::realtime::RealtimeEvent::ProjectUpdated {
            project_id: published,
        });
        let event = next_realtime_event(&mut socket).await;
        assert_eq!(event["project_id"], published, "{event}");

        // A foreign origin is still refused, cookie or not.
        let mut foreign = websocket_request(&url, &token);
        foreign.headers_mut().insert(
            axum::http::header::ORIGIN,
            "https://evil.example".parse().unwrap(),
        );
        match tokio_tungstenite::connect_async(foreign).await {
            Err(tokio_tungstenite::tungstenite::Error::Http(response)) => {
                assert_eq!(response.status(), StatusCode::FORBIDDEN);
            }
            other => panic!("a foreign origin must be refused, got {other:?}"),
        }
        server.abort();
    }

    #[tokio::test]
    async fn anonymous_sockets_share_one_bounded_budget() {
        let hub = crate::realtime::RealtimeHub::new();
        let held: Vec<_> = (0..crate::realtime::MAX_ANONYMOUS_SOCKETS)
            .map(|_| hub.try_acquire_anonymous_socket().expect("within budget"))
            .collect();
        assert!(hub.try_acquire_anonymous_socket().is_none());
        // Signed-in users are not crowded out.
        assert!(hub.try_acquire_socket(1).is_some());
        drop(held);
        assert!(hub.try_acquire_anonymous_socket().is_some());
    }

    // ── LIF-440: WebSocket event replay ──────────────────────────

    /// Seed a project the websocket user can see, and return its id.
    /// A project the `websocket_session` user can see.
    fn websocket_project(db: &crate::db::DbPool, identifier: &str) -> i64 {
        let project_id = websocket_hidden_project(db, identifier);
        let conn = db.write().unwrap();
        let user = crate::db::queries::users::get_user_by_username(&conn, "ws-user").unwrap();
        crate::db::queries::members::upsert_member(&conn, project_id, user.id, Role::Viewer)
            .unwrap();
        project_id
    }

    /// A project the `websocket_session` user holds no role in.
    fn websocket_hidden_project(db: &crate::db::DbPool, identifier: &str) -> i64 {
        let conn = db.write().unwrap();
        crate::db::queries::create_project(
            &conn,
            &crate::db::models::CreateProject {
                name: format!("Replay {identifier}"),
                identifier: identifier.into(),
                ..Default::default()
            },
        )
        .unwrap()
        .id
    }

    /// One new audit row in `project_id`.
    fn websocket_module(db: &crate::db::DbPool, project_id: i64, name: &str) {
        let conn = db.write().unwrap();
        crate::db::queries::create_module(
            &conn,
            &crate::db::models::CreateModule {
                project_id,
                name: name.into(),
                description: String::new(),
                status: "active".into(),
                emoji: None,
            },
        )
        .unwrap();
    }

    /// Ask for the activity baseline and require it to be the very next
    /// application frame. A replay that leaked an event the socket was not
    /// owed would arrive ahead of it and fail here.
    async fn assert_nothing_queued_ahead_of_the_baseline(socket: &mut TestWebSocket) {
        socket
            .send(Message::Text(ACTIVITY_BASELINE_REQUEST.into()))
            .await
            .unwrap();
        assert_eq!(
            next_realtime_event(socket).await["type"],
            "activity.baseline"
        );
    }

    fn resume_frame(project_id: i64, cursor: i64) -> Message {
        Message::Text(
            serde_json::json!({"type": "resume", "project_id": project_id, "cursor": cursor})
                .to_string()
                .into(),
        )
    }

    /// The whole point of the ring: events published while nobody was
    /// connected are still delivered to the socket that reconnects afterwards.
    #[tokio::test]
    async fn websocket_resume_replays_the_events_published_while_it_was_away() {
        let (db, token) = websocket_session();
        let realtime = crate::realtime::RealtimeHub::new();
        let project_id = websocket_project(&db, "RPL");
        for seq in 1..=4 {
            realtime.send_with_seq(
                crate::realtime::RealtimeEvent::IssueUpdated {
                    project_id,
                    issue_id: seq,
                },
                seq,
            );
        }

        let (url, server) = websocket_test_server(db, realtime).await;
        let (mut socket, _) = tokio_tungstenite::connect_async(websocket_request(&url, &token))
            .await
            .unwrap();
        socket.send(resume_frame(project_id, 2)).await.unwrap();

        for seq in [3, 4] {
            let event = next_realtime_event(&mut socket).await;
            assert_eq!(event["type"], "issue.updated");
            assert_eq!(event["project_id"], project_id);
            assert_eq!(event["seq"], seq);
        }
        // Nothing else is owed, and the socket stays live.
        assert_nothing_queued_ahead_of_the_baseline(&mut socket).await;
        server.abort();
    }

    /// One project's replay never leaks into another's resume.
    #[tokio::test]
    async fn websocket_resume_is_scoped_to_the_project_it_names() {
        let (db, token) = websocket_session();
        let realtime = crate::realtime::RealtimeHub::new();
        let noisy = websocket_project(&db, "NOIS");
        let quiet = websocket_project(&db, "QUIT");
        realtime.send_with_seq(
            crate::realtime::RealtimeEvent::IssueUpdated {
                project_id: noisy,
                issue_id: 1,
            },
            1,
        );

        let (url, server) = websocket_test_server(db, realtime).await;
        let (mut socket, _) = tokio_tungstenite::connect_async(websocket_request(&url, &token))
            .await
            .unwrap();
        socket.send(resume_frame(quiet, 0)).await.unwrap();

        // The next thing off the wire is the baseline answer, not the other
        // project's buffered event.
        assert_nothing_queued_ahead_of_the_baseline(&mut socket).await;
        server.abort();
    }

    /// Past the ring's coverage the server refuses to guess: the client is
    /// told to backfill from `/api/projects/{id}/changes` instead.
    #[tokio::test]
    async fn websocket_resume_past_the_ring_asks_the_client_to_sync() {
        let (db, token) = websocket_session();
        let realtime = crate::realtime::RealtimeHub::new();
        let project_id = websocket_project(&db, "EVIC");
        for seq in 1..=(crate::realtime::RING_CAPACITY as i64 + 10) {
            realtime.send_with_seq(
                crate::realtime::RealtimeEvent::IssueUpdated {
                    project_id,
                    issue_id: seq,
                },
                seq,
            );
        }

        let (url, server) = websocket_test_server(db, realtime).await;
        let (mut socket, _) = tokio_tungstenite::connect_async(websocket_request(&url, &token))
            .await
            .unwrap();
        socket.send(resume_frame(project_id, 1)).await.unwrap();

        let event = next_realtime_event(&mut socket).await;
        assert_eq!(event["type"], "sync_required");
        assert_eq!(event["project_id"], project_id);
        server.abort();
    }

    /// A client that cannot see the project learns nothing from the ring.
    #[tokio::test]
    async fn websocket_resume_on_an_invisible_project_replays_nothing() {
        let (db, token) = websocket_session();
        let realtime = crate::realtime::RealtimeHub::new();
        let project_id = websocket_hidden_project(&db, "HIDE");
        realtime.send_with_seq(
            crate::realtime::RealtimeEvent::IssueUpdated {
                project_id,
                issue_id: 1,
            },
            1,
        );

        let (url, server) = websocket_test_server(db, realtime).await;
        let (mut socket, _) = tokio_tungstenite::connect_async(websocket_request(&url, &token))
            .await
            .unwrap();
        socket.send(resume_frame(project_id, 0)).await.unwrap();

        let event = next_realtime_event(&mut socket).await;
        assert_eq!(event["type"], "sync_required");
        server.abort();
    }

    #[tokio::test]
    async fn websocket_accepts_baseline_and_closes_on_invalid_payloads() {
        let (db, token) = websocket_session();
        let realtime = crate::realtime::RealtimeHub::new();
        let (url, server) = websocket_test_server(db, realtime).await;

        let (mut valid, _) = tokio_tungstenite::connect_async(websocket_request(&url, &token))
            .await
            .unwrap();
        valid
            .send(Message::Text(r#"{"type":"heartbeat"}"#.into()))
            .await
            .unwrap();
        request_activity_baseline(&mut valid).await;

        let (mut invalid_text, _) =
            tokio_tungstenite::connect_async(websocket_request(&url, &token))
                .await
                .unwrap();
        invalid_text.send(Message::Text("{}".into())).await.unwrap();
        assert_websocket_closed(&mut invalid_text).await;

        let (mut invalid_binary, _) =
            tokio_tungstenite::connect_async(websocket_request(&url, &token))
                .await
                .unwrap();
        invalid_binary
            .send(Message::Binary(Vec::new().into()))
            .await
            .unwrap();
        assert_websocket_closed(&mut invalid_binary).await;

        server.abort();
    }

    #[test]
    fn websocket_session_token_reads_cookie_only() {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(
            axum::http::header::AUTHORIZATION,
            "Bearer lific_sess_bearer".parse().unwrap(),
        );
        headers.insert(
            axum::http::header::COOKIE,
            "theme=dark; lific_token=lific_sess_cookie; other=1"
                .parse()
                .unwrap(),
        );
        assert_eq!(
            super::websocket_session_token(&headers),
            Some("lific_sess_cookie")
        );
    }

    #[test]
    fn websocket_session_token_rejects_empty_credentials() {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(axum::http::header::COOKIE, "lific_token=".parse().unwrap());
        assert_eq!(super::websocket_session_token(&headers), None);

        headers.insert(
            axum::http::header::COOKIE,
            "lific_token=   ".parse().unwrap(),
        );
        assert_eq!(super::websocket_session_token(&headers), None);
    }

    #[test]
    fn websocket_session_token_rejects_non_session_credentials() {
        for value in ["lific_sk_live_x", "lific_at_x", "garbage"] {
            let mut headers = axum::http::HeaderMap::new();
            headers.insert(
                axum::http::header::COOKIE,
                format!("lific_token={value}").parse().unwrap(),
            );
            assert_eq!(
                super::websocket_session_token(&headers),
                None,
                "websocket cookie auth must only accept session tokens"
            );
        }
    }

    #[tokio::test]
    async fn websocket_rejects_missing_or_invalid_session_cookie() {
        let (db, _) = websocket_session();

        let missing = axum::http::HeaderMap::new();
        assert!(matches!(
            super::validate_websocket_request(&db, &missing, &[]),
            Err(crate::error::LificError::Forbidden(_))
        ));

        let mut invalid = axum::http::HeaderMap::new();
        invalid.insert(
            axum::http::header::COOKIE,
            "lific_token=lific_sess_fake".parse().unwrap(),
        );
        assert!(matches!(
            super::validate_websocket_request(&db, &invalid, &[]),
            Err(crate::error::LificError::Forbidden(_))
        ));
    }

    #[tokio::test]
    async fn websocket_accepts_valid_session_cookie_before_upgrade() {
        let (db, token) = websocket_session();
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(
            axum::http::header::COOKIE,
            format!("lific_token={token}").parse().unwrap(),
        );

        super::validate_websocket_request(&db, &headers, &[]).unwrap();
    }

    #[tokio::test]
    async fn websocket_origin_policy_uses_configured_origins() {
        let origins = vec!["https://app.example.test".to_string()];
        let (db, token) = websocket_session();

        let mut rejected = axum::http::HeaderMap::new();
        rejected.insert(
            axum::http::header::ORIGIN,
            "https://evil.example.test".parse().unwrap(),
        );
        rejected.insert(
            axum::http::header::COOKIE,
            format!("lific_token={token}").parse().unwrap(),
        );
        assert!(matches!(
            super::validate_websocket_request(&db, &rejected, &origins),
            Err(crate::error::LificError::Forbidden(_))
        ));

        let mut accepted = axum::http::HeaderMap::new();
        accepted.insert(
            axum::http::header::ORIGIN,
            "https://app.example.test".parse().unwrap(),
        );
        accepted.insert(
            axum::http::header::COOKIE,
            format!("lific_token={token}").parse().unwrap(),
        );
        super::validate_websocket_request(&db, &accepted, &origins).unwrap();
    }

    #[tokio::test]
    async fn websocket_origin_policy_rejects_cross_site_by_default() {
        let (db, token) = websocket_session();

        let mut rejected = axum::http::HeaderMap::new();
        rejected.insert(
            axum::http::header::ORIGIN,
            "https://evil.example.test".parse().unwrap(),
        );
        rejected.insert(
            axum::http::header::HOST,
            "app.example.test".parse().unwrap(),
        );
        rejected.insert(
            axum::http::header::COOKIE,
            format!("lific_token={token}").parse().unwrap(),
        );
        assert!(matches!(
            super::validate_websocket_request(&db, &rejected, &[]),
            Err(crate::error::LificError::Forbidden(_))
        ));

        let mut malformed = axum::http::HeaderMap::new();
        malformed.insert(
            axum::http::header::ORIGIN,
            axum::http::HeaderValue::from_bytes(b"\xff").unwrap(),
        );
        malformed.insert(
            axum::http::header::COOKIE,
            format!("lific_token={token}").parse().unwrap(),
        );
        assert!(matches!(
            super::validate_websocket_request(&db, &malformed, &[]),
            Err(crate::error::LificError::Forbidden(_))
        ));

        let mut same_origin = axum::http::HeaderMap::new();
        same_origin.insert(
            axum::http::header::ORIGIN,
            "https://app.example.test".parse().unwrap(),
        );
        same_origin.insert(
            axum::http::header::HOST,
            "app.example.test".parse().unwrap(),
        );
        same_origin.insert("x-forwarded-proto", "https".parse().unwrap());
        same_origin.insert(
            axum::http::header::COOKIE,
            format!("lific_token={token}").parse().unwrap(),
        );
        super::validate_websocket_request(&db, &same_origin, &[]).unwrap();

        same_origin.insert(
            axum::http::header::ORIGIN,
            "https://app.example.test".parse().unwrap(),
        );
        same_origin.insert(
            axum::http::header::HOST,
            "app.example.test:443".parse().unwrap(),
        );
        super::validate_websocket_request(&db, &same_origin, &[]).unwrap();

        same_origin.insert(
            axum::http::header::ORIGIN,
            "http://app.example.test:80".parse().unwrap(),
        );
        same_origin.insert(
            axum::http::header::HOST,
            "app.example.test".parse().unwrap(),
        );
        same_origin.insert("x-forwarded-proto", "http".parse().unwrap());
        super::validate_websocket_request(&db, &same_origin, &[]).unwrap();
    }

    /// LIF-431: a browser talking straight to the server (no reverse proxy)
    /// sends no `x-forwarded-proto`/`forwarded` headers, and the same-origin
    /// check used to fail closed on the missing scheme — every direct
    /// handshake at http://localhost:3456 got a 403 and realtime never
    /// worked outside a proxy. Direct plaintext handshakes must pass; an
    /// https Origin against the plaintext listener must still be rejected.
    #[tokio::test]
    async fn websocket_origin_policy_accepts_direct_connections_without_proxy_headers() {
        let (db, token) = websocket_session();

        let mut direct = axum::http::HeaderMap::new();
        direct.insert(
            axum::http::header::ORIGIN,
            "http://localhost:3456".parse().unwrap(),
        );
        direct.insert(axum::http::header::HOST, "localhost:3456".parse().unwrap());
        direct.insert(
            axum::http::header::COOKIE,
            format!("lific_token={token}").parse().unwrap(),
        );
        super::validate_websocket_request(&db, &direct, &[]).unwrap();

        // TLS-terminating proxy that strips forwarding metadata: the https
        // Origin mismatches the plaintext fallback scheme and fails closed,
        // exactly as before the fallback existed.
        let mut mismatched = axum::http::HeaderMap::new();
        mismatched.insert(
            axum::http::header::ORIGIN,
            "https://localhost:3456".parse().unwrap(),
        );
        mismatched.insert(axum::http::header::HOST, "localhost:3456".parse().unwrap());
        mismatched.insert(
            axum::http::header::COOKIE,
            format!("lific_token={token}").parse().unwrap(),
        );
        assert!(matches!(
            super::validate_websocket_request(&db, &mismatched, &[]),
            Err(crate::error::LificError::Forbidden(_))
        ));
    }
}
