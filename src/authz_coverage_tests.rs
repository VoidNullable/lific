//! LIF-201: enumeration-derived authorization completeness checks — design
//! decision #15 in LIF-DOC-7. "Enumeration-derived" means the manifests
//! below are checked against the *actual* set of REST routes / MCP tools
//! shipped in the binary (parsed from `api/mod.rs` source for REST, read at
//! runtime from the live `ToolRouter` for MCP), not hand-maintained lists
//! that can silently drift. Add a new `.route(...)` or `#[tool]` and forget
//! to classify it here, and `every_rest_route_is_classified` /
//! `every_mcp_tool_is_classified` fail with the exact method+path (or tool
//! name) that needs a manifest entry — the enforcement equivalent of an
//! exhaustive `match`.
//!
//! This module does **not** re-verify the actual runtime behavior (allow vs.
//! deny for each role) — that's the job of `authz.rs`'s unit tests, the
//! `authz_gating_tests` modules in `api/mod.rs` / `mcp/tools.rs`, and
//! `api/members.rs`'s tests. This module's only job is "is every surface
//! accounted for at all," which is a different (and easy to silently miss)
//! failure mode than "is the gate correct."

use std::collections::HashMap;

/// The role level a `Gated` surface checks. Mirrors `crate::authz`'s public
/// gates so the manifest below reads as "which function guards this."
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gate {
    /// `authz::require_read` (LIF-583): a published project is readable by
    /// everyone, anything else needs Viewer.
    Read,
    /// `authz::require_role(.., Role::Viewer)` (member-only read, and the
    /// floor for commenting and per-user saved views).
    Viewer,
    /// `authz::require_role(.., Role::Maintainer)` (content mutation).
    Maintainer,
    /// `authz::require_role(.., Role::Lead)` (project settings).
    Lead,
    /// `authz::require_structure_role` (modules/labels/folders).
    StructureRole,
    /// `authz::require_project_delete_role` (`DELETE` project / `delete`
    /// MCP tool with `resource_type="project"`).
    ProjectDelete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Classification {
    /// Denies below `Gate`; see `authz.rs`.
    Gated(Gate),
    /// Cross-project read: never denies, filters via
    /// `authz::readable_project_ids` (reads) or `authz::visible_project_ids`
    /// (the caller's own work) instead (LIF-DOC-7's "visibility primitive").
    Filtered,
    /// A handler or tool has several operations with different gates.
    /// Summarize the gate for each branch, such as editing a pin versus
    /// importing a list of old shortcuts.
    Mixed(&'static str),
    /// Deliberately outside `authz.rs`'s project-role model — global
    /// account/instance surfaces, ownership-based checks, health/public
    /// endpoints. `&str` is the reason, checked only for non-emptiness (so
    /// a lazy `Exempt("")` doesn't slip through unreviewed).
    Exempt(&'static str),
}

// ── REST: source-derived route extraction ───────────────────────────

/// Extract every `(METHOD, PATH)` pair registered via `.route(...)` in the
/// given axum router source. Deliberately a small hand-rolled parser rather
/// than pulling in `regex` as a new dependency (LIF-201 is test-only code;
/// AGENTS.md scopes this issue to `src/` — a `dev-dependencies` bump is
/// avoidable here). Works because we control the source formatting: method
/// calls always appear as a bare identifier immediately followed by `(`
/// (`get(`, `.post(`, etc.), which can't collide with a handler function
/// name like `get_issue(` because the character after `get` there is `_`,
/// not `(`.
fn extract_rest_routes(src: &str) -> Vec<(String, String)> {
    const METHODS: [&str; 5] = ["get", "post", "put", "patch", "delete"];
    let mut routes = Vec::new();
    let bytes = src.as_bytes();
    let mut idx = 0;

    while let Some(rel) = src[idx..].find(".route(") {
        let start = idx + rel + ".route(".len();
        let mut depth = 1usize;
        let mut in_string = false;
        let mut i = start;
        while i < bytes.len() && depth > 0 {
            match bytes[i] {
                b'"' => in_string = !in_string,
                b'(' if !in_string => depth += 1,
                b')' if !in_string => depth -= 1,
                _ => {}
            }
            i += 1;
        }
        let call_body = &src[start..i.saturating_sub(1)];
        idx = i;

        let Some(q1) = call_body.find('"') else {
            continue;
        };
        let Some(q2_rel) = call_body[q1 + 1..].find('"') else {
            continue;
        };
        let path = call_body[q1 + 1..q1 + 1 + q2_rel].to_string();

        for method in METHODS {
            let needle = format!("{method}(");
            let mut search_from = 0;
            while let Some(pos) = call_body[search_from..].find(needle.as_str()) {
                let abs = search_from + pos;
                let word_start = abs == 0
                    || !call_body[..abs]
                        .chars()
                        .next_back()
                        .is_some_and(|c| c.is_alphanumeric() || c == '_');
                if word_start {
                    routes.push((method.to_ascii_uppercase(), path.clone()));
                    break;
                }
                search_from = abs + needle.len();
            }
        }
    }
    routes
}

/// The classification manifest for every route `api::router` registers
/// (`src/api/mod.rs`). Hand-authored, checked for completeness (not
/// correctness — see module docs) by `every_rest_route_is_classified`.
fn rest_manifest() -> HashMap<(&'static str, &'static str), Classification> {
    use Classification::{Exempt, Filtered, Gated, Mixed};
    use Gate::*;

    const NOT_PROJECT_SCOPED: &str = "global account/instance surface, not project-scoped — gated (or intentionally open) independent of authz.rs";
    const PUBLIC: &str = "unauthenticated by design (auth screen / health check)";

    HashMap::from([
        // ── Public / instance ──
        (("GET", "/api/instance"), Exempt(PUBLIC)),
        (
            ("GET", "/api/instance/settings"),
            Exempt(NOT_PROJECT_SCOPED),
        ),
        (
            ("PATCH", "/api/instance/settings"),
            Exempt(NOT_PROJECT_SCOPED),
        ),
        (("GET", "/api/health"), Exempt(PUBLIC)),
        (("GET", "/api/instance/webhook"), Exempt(NOT_PROJECT_SCOPED)),
        (("PUT", "/api/instance/webhook"), Exempt(NOT_PROJECT_SCOPED)),
        (
            ("POST", "/api/instance/webhook/test"),
            Exempt(NOT_PROJECT_SCOPED),
        ),
        (
            ("GET", "/api/events/ws"),
            Exempt("cookie-authenticated event stream, not project-scoped"),
        ),
        // ── Auth: self-service, own account, not project-scoped ──
        (("POST", "/api/auth/signup"), Exempt(PUBLIC)),
        (("POST", "/api/auth/login"), Exempt(PUBLIC)),
        (
            ("POST", "/api/auth/auto-login"),
            Exempt("public but instance-flag gated — LIF-215"),
        ),
        (("POST", "/api/auth/logout"), Exempt(NOT_PROJECT_SCOPED)),
        (("GET", "/api/auth/me"), Exempt(NOT_PROJECT_SCOPED)),
        (("PATCH", "/api/auth/me"), Exempt(NOT_PROJECT_SCOPED)),
        (
            ("POST", "/api/auth/me/password"),
            Exempt(NOT_PROJECT_SCOPED),
        ),
        (
            ("DELETE", "/api/auth/me/sessions"),
            Exempt(NOT_PROJECT_SCOPED),
        ),
        (("POST", "/api/auth/me/refresh"), Exempt(NOT_PROJECT_SCOPED)),
        (("GET", "/api/auth/keys"), Exempt(NOT_PROJECT_SCOPED)),
        (("POST", "/api/auth/keys"), Exempt(NOT_PROJECT_SCOPED)),
        (
            ("DELETE", "/api/auth/keys/{id}"),
            Exempt(NOT_PROJECT_SCOPED),
        ),
        (("GET", "/api/auth/bots"), Exempt(NOT_PROJECT_SCOPED)),
        (("POST", "/api/auth/bots"), Exempt(NOT_PROJECT_SCOPED)),
        (
            ("POST", "/api/auth/bots/{id}/disconnect"),
            Exempt(NOT_PROJECT_SCOPED),
        ),
        (("PATCH", "/api/auth/bots/{id}"), Exempt(NOT_PROJECT_SCOPED)),
        (
            ("DELETE", "/api/auth/bots/{id}"),
            Exempt(NOT_PROJECT_SCOPED),
        ),
        (
            ("GET", "/api/users"),
            Exempt(
                "global user directory for UI dropdowns; auth-required only, via the outer auth_middleware_wrapper plus a handler-level require_user backstop (PR #29 report)",
            ),
        ),
        // LIF-214: the instance-admin axis. Orthogonal to project roles:
        // `require_admin` in the handler, plus the last-admin and no-bots
        // guard rails in db::queries::users.
        (
            ("POST", "/api/users"),
            Exempt("instance-admin roster: create an account, require_admin"),
        ),
        (
            ("POST", "/api/users/{id}/promote"),
            Exempt("instance-admin roster: grant instance admin, require_admin"),
        ),
        (
            ("POST", "/api/users/{id}/demote"),
            Exempt("instance-admin roster: revoke instance admin, require_admin"),
        ),
        (
            ("POST", "/api/users/{id}/deactivate"),
            Exempt("instance-admin roster: switch an account off, require_admin"),
        ),
        (
            ("POST", "/api/users/{id}/reactivate"),
            Exempt("instance-admin roster: restore an account, require_admin"),
        ),
        // ── Comments: Viewer to read/create (project resolved from parent) ──
        (("GET", "/api/issues/{issue_id}/comments"), Gated(Read)),
        (("POST", "/api/issues/{issue_id}/comments"), Gated(Viewer)),
        (("GET", "/api/pages/{page_id}/comments"), Gated(Read)),
        (("POST", "/api/pages/{page_id}/comments"), Gated(Viewer)),
        // LIF-410: mutating a comment takes the same Viewer gate reading one
        // does, checked *before* the author-or-admin ownership test on top of
        // it — authorship alone used to be enough, so an ex-member could keep
        // editing and deleting comments in a project they'd been removed
        // from. Gated(Viewer) is the project-role floor; ownership is the
        // additional check the Gate enum has no vocabulary for (same shape as
        // the saved-views entries above).
        (("PUT", "/api/comments/{id}"), Gated(Viewer)),
        (("DELETE", "/api/comments/{id}"), Gated(Viewer)),
        // ── Uploaded icons ──
        (
            ("POST", "/api/icons"),
            Exempt(
                "any authenticated user may store a picture (per-user rate-limited); it shows nowhere until a project, module or feature they may edit names it",
            ),
        ),
        (
            ("GET", "/api/icons/{hash}"),
            Exempt(
                "content-addressed: a signed-in caller needs the hash, a signed-out one only gets icons a published project uses, see api::icons::is_published",
            ),
        ),
        // ── Attachments (LIF-262) ──
        // The list endpoint gates on the owning entity's project at Viewer.
        (("GET", "/api/attachments"), Gated(Read)),
        (
            ("POST", "/api/attachments/import"),
            Exempt(
                "authenticated, per-user upload rate limit; optional entity link uses authorize_link before fetching and again in store_upload: Maintainer for issues/pages, Viewer for comments, workspace-admin for project-less pages",
            ),
        ),
        // Upload is open to any authenticated user (per-user rate-limited); the
        // blob only becomes project-visible once linked into an entity, so
        // there's no project to gate at upload time.
        (
            ("POST", "/api/attachments"),
            Exempt(
                "any authenticated user may upload the blob itself (per-user rate-limited; it stays invisible until linked) — but the optional entity_type/entity_id link is gated dynamically against the target's project: Maintainer for an issue/page, Viewer for a comment, workspace-admin for a project-less page. See api::attachments::authorize_link (LIF-262, LIF-405)",
            ),
        ),
        // Download/delete authorize dynamically against EVERY project the
        // attachment is linked into (Viewer to read, Maintainer/uploader/admin
        // to delete), which no single fixed gate level captures.
        (
            ("GET", "/api/attachments/{id}"),
            Exempt(
                "read gated by authz::require_read on any linked project (so a published one is readable by everyone), or uploader/admin when still unlinked: dynamic, see api::attachments::authorize_read (LIF-262)",
            ),
        ),
        (
            ("DELETE", "/api/attachments/{id}"),
            Exempt(
                "delete gated at uploader, Maintainer on any linked project, or admin — dynamic, see api::attachments::authorize_delete (LIF-262)",
            ),
        ),
        // LIF-418. Alt text is metadata on the file, so it reuses the delete
        // gate verbatim; the three derived reads reuse the download gate.
        (
            ("PATCH", "/api/attachments/{id}"),
            Exempt(
                "alt-text edit gated identically to delete (uploader, Maintainer on any linked project, or admin): dynamic, see api::attachments::authorize_delete (LIF-418)",
            ),
        ),
        (
            ("GET", "/api/attachments/{id}/thumbnail"),
            Exempt(
                "same dynamic read gate as the download it derives from. See api::attachments::authorize_read (LIF-418)",
            ),
        ),
        (
            ("GET", "/api/attachments/{id}/links"),
            Exempt(
                "read gate on the attachment, then each linked entity is filtered by Viewer on its own project so the where-used list never leaks titles from invisible projects. See api::attachments::visible_links (LIF-418)",
            ),
        ),
        (
            ("GET", "/api/attachments/{id}/preview"),
            Exempt(
                "same dynamic read gate as the download it derives from. See api::attachments::authorize_read (LIF-418)",
            ),
        ),
        // LIF-418: the project files manager reads one project's whole
        // attachment set, so unlike the endpoints above it has a single fixed
        // project to gate on. Viewer, checked before the project is touched at
        // all so a non-member cannot tell an existing project from a
        // nonexistent one.
        (("GET", "/api/projects/{id}/attachments"), Gated(Read)),
        (
            ("GET", "/api/projects/{id}/attachments/orphans"),
            Gated(Viewer),
        ),
        // ── Projects ──
        (("GET", "/api/projects"), Filtered),
        (("GET", "/api/projects/issue-counts"), Filtered),
        (
            ("POST", "/api/projects"),
            Exempt(
                "open to any authenticated user; creator auto-becomes lead — LIF-DOC-7 decision #13",
            ),
        ),
        (
            ("PUT", "/api/projects/reorder"),
            Exempt(
                "per-user ordering; fresh caller and project visibility checked in one transaction",
            ),
        ),
        (("GET", "/api/projects/{id}"), Gated(Read)),
        (("PUT", "/api/projects/{id}"), Gated(Lead)),
        (("DELETE", "/api/projects/{id}"), Gated(ProjectDelete)),
        // ── Sidebar project groups (per-user) ──
        // CRUD is identity-scoped, not project-scoped: every query filters on
        // the caller's user_id and an id belonging to someone else 404s, so
        // there is no project role to gate on. `assign`, `move` and a create
        // with `contains` name a project in the body, so they take the Read
        // gate: published projects can be filed like any other readable one.
        (
            ("GET", "/api/project-groups"),
            Exempt("per-user groups; ownership enforced in the query layer by user_id"),
        ),
        (
            ("POST", "/api/project-groups"),
            Exempt(
                "per-user groups; creates only for the caller, and a `contains` project takes the Read gate",
            ),
        ),
        (
            ("GET", "/api/project-groups/layout"),
            Exempt("per-user tree; projects filtered by fresh visibility in one transaction"),
        ),
        (
            ("PUT", "/api/project-groups/dock-pins"),
            Mixed("own dock only; set requires Read, initial import filters by fresh visibility"),
        ),
        (("PUT", "/api/project-groups/move"), Gated(Read)),
        (
            ("PATCH", "/api/project-groups/{id}"),
            Exempt("per-user groups; another user's id is NotFound, never Forbidden"),
        ),
        (
            ("DELETE", "/api/project-groups/{id}"),
            Exempt("per-user groups; another user's id is NotFound, never Forbidden"),
        ),
        (("PUT", "/api/project-groups/assign"), Gated(Read)),
        (
            ("PUT", "/api/project-groups/reorder"),
            Exempt(
                "per-user ordering; fresh caller and group ownership checked in one transaction",
            ),
        ),
        (("GET", "/api/projects/{id}/board"), Gated(Read)),
        (("GET", "/api/projects/{id}/issue-counts"), Gated(Read)),
        (("GET", "/api/projects/{id}/planning-counts"), Gated(Read)),
        // Dependency graph edges (LIF-363).
        (("GET", "/api/projects/{id}/relations"), Gated(Read)),
        (("POST", "/api/projects/{id}/import/github"), Gated(Lead)),
        // ── Membership management (LIF-199, REST/web-only) ──
        (("GET", "/api/projects/{id}/members"), Gated(Viewer)),
        (("GET", "/api/projects/{id}/webhook"), Gated(Lead)),
        (("PUT", "/api/projects/{id}/webhook"), Gated(Lead)),
        (("POST", "/api/projects/{id}/webhook/test"), Gated(Lead)),
        (("POST", "/api/projects/{id}/members"), Gated(Lead)),
        (
            ("PATCH", "/api/projects/{id}/members/{user_id}"),
            Gated(Lead),
        ),
        (
            ("DELETE", "/api/projects/{id}/members/{user_id}"),
            Gated(Lead),
        ),
        // LIF-234: caller's own effective role — Viewer-gated, drives
        // role-aware UI affordances.
        (("GET", "/api/projects/{id}/my-role"), Gated(Read)),
        // @mention autocomplete candidates (LIF-263) — Viewer-gated, and
        // member-scoped in the query layer.
        (
            ("GET", "/api/projects/{id}/mention-candidates"),
            Gated(Viewer),
        ),
        // ── Saved views (LIF-242, REST/web-only) ──
        // Gated(Viewer) is the *project-role* floor only — every one of
        // these additionally enforces strict per-user ownership in the
        // query layer (db::queries::views::get_owned_view), which this
        // manifest's Gate enum has no vocabulary for since it isn't a
        // project-role check at all: a project's Viewer, Maintainer, and
        // Lead can each only ever see/modify their *own* saved views, never
        // a teammate's. See src/api/views.rs's module doc comment.
        (("GET", "/api/projects/{id}/views"), Gated(Viewer)),
        (("POST", "/api/projects/{id}/views"), Gated(Viewer)),
        (
            ("PATCH", "/api/projects/{id}/views/{view_id}"),
            Gated(Viewer),
        ),
        (
            ("DELETE", "/api/projects/{id}/views/{view_id}"),
            Gated(Viewer),
        ),
        // ── Issues ──
        (("GET", "/api/issues"), Filtered),
        // LIF-506: issues waiting on the caller, filtered to visible projects.
        (("GET", "/api/issues/attention"), Filtered),
        (("GET", "/api/home/overview"), Filtered),
        // LIF-542: agent activity, filtered to visible projects.
        (("GET", "/api/agents/activity"), Filtered),
        (("POST", "/api/issues"), Gated(Maintainer)),
        (("GET", "/api/issues/{id}"), Gated(Read)),
        (("PUT", "/api/issues/{id}"), Gated(Maintainer)),
        (("DELETE", "/api/issues/{id}"), Gated(Maintainer)),
        // LIF-438: undoing a soft delete is the same authority as performing
        // one, on the same project (read past the tombstone filter to find it).
        (("POST", "/api/issues/{id}/restore"), Gated(Maintainer)),
        // LIF-487: Maintainer on the source and on the target project.
        (("POST", "/api/issues/{id}/move"), Gated(Maintainer)),
        (("POST", "/api/issues/{id}/claim"), Gated(Maintainer)),
        (("POST", "/api/issues/{id}/release"), Gated(Maintainer)),
        (("GET", "/api/issues/resolve/{identifier}"), Gated(Read)),
        (("POST", "/api/issues/link"), Gated(Maintainer)),
        (("POST", "/api/issues/unlink"), Gated(Maintainer)),
        (("GET", "/api/issues/{id}/waits"), Gated(Read)),
        (
            ("GET", "/api/clock"),
            Exempt(
                "server calendar day and UTC offset; no project data, so open to anonymous \
                 readers of a published project (LIF-583)",
            ),
        ),
        (
            ("GET", "/api/conventions/templates"),
            Exempt("fixed conventions page templates for any signed-in caller; no project data"),
        ),
        (("POST", "/api/issues/{id}/waits"), Gated(Maintainer)),
        (
            ("DELETE", "/api/issues/{id}/waits/{wait_id}"),
            Gated(Maintainer),
        ),
        (("POST", "/api/issues/reverse"), Gated(Maintainer)),
        // ── Activity / export (all read-side, Viewer) ──
        (("GET", "/api/issues/{id}/activity"), Gated(Read)),
        (("GET", "/api/pages/{id}/activity"), Gated(Read)),
        (("GET", "/api/projects/{id}/activity"), Gated(Read)),
        (("GET", "/api/projects/{id}/activity/actors"), Gated(Read)),
        (("GET", "/api/projects/{id}/insights"), Gated(Read)),
        // ── Delta sync (LIF-439) — read-side, Viewer ──
        (("GET", "/api/projects/{id}/changes"), Gated(Read)),
        (("GET", "/api/projects/{id}/index"), Gated(Read)),
        (("GET", "/api/projects/{id}/pages/meta"), Gated(Read)),
        (("GET", "/api/export/issues/{identifier}"), Gated(Read)),
        (("GET", "/api/export/pages/{identifier}"), Gated(Read)),
        (("GET", "/api/export/projects/{identifier}"), Gated(Read)),
        // ── Project archives (LIF-467) ──
        // Export is the project's whole history including tombstones and the
        // audit log, so it sits at Lead rather than Viewer. Import creates a
        // project and grants a lead membership on it, which the project-role
        // model has nothing to say about: it is instance admin, enforced on a
        // freshly-read browser session in both modes. The capabilities read
        // only describes the caller and the instance's limits.
        (("GET", "/api/project-archives/{identifier}"), Gated(Lead)),
        (
            ("POST", "/api/project-archives"),
            Exempt("instance admin on a live browser session; creates a project"),
        ),
        (
            ("GET", "/api/project-archives"),
            Exempt("describes the caller's own import capability and instance limits"),
        ),
        // ── Archived projects ──
        // Archiving removes the project from the instance, so it carries the
        // delete gate. Listing and unarchiving are instance-level: archived
        // projects belong to no live project, and unarchiving creates one and
        // grants a lead membership, like an archive import.
        (("POST", "/api/projects/{id}/archive"), Gated(ProjectDelete)),
        (
            ("GET", "/api/archived-projects"),
            Exempt("instance admin; archived projects belong to no live project"),
        ),
        (
            ("POST", "/api/archived-projects/{id}/unarchive"),
            Exempt("instance admin; creates a project, like an archive import"),
        ),
        // ── Structure: modules / labels / folders ──
        (("GET", "/api/modules"), Gated(Read)),
        (("POST", "/api/modules"), Gated(StructureRole)),
        (("GET", "/api/modules/{id}"), Gated(Read)),
        (("PUT", "/api/modules/{id}"), Gated(StructureRole)),
        (("DELETE", "/api/modules/{id}"), Gated(StructureRole)),
        (("GET", "/api/labels"), Gated(Read)),
        (("POST", "/api/labels"), Gated(StructureRole)),
        (("PUT", "/api/labels/{id}"), Gated(StructureRole)),
        (("DELETE", "/api/labels/{id}"), Gated(StructureRole)),
        (("POST", "/api/labels/{id}/merge"), Gated(StructureRole)),
        (("GET", "/api/folders"), Gated(Read)),
        (("POST", "/api/folders"), Gated(StructureRole)),
        (("PUT", "/api/folders/{id}"), Gated(StructureRole)),
        (("DELETE", "/api/folders/{id}"), Gated(StructureRole)),
        // ── Pages ──
        (("GET", "/api/pages"), Filtered),
        (("POST", "/api/pages"), Gated(Maintainer)),
        (("GET", "/api/pages/resolve/{identifier}"), Gated(Read)),
        (("GET", "/api/pages/{id}"), Gated(Read)),
        (("PUT", "/api/pages/{id}"), Gated(Maintainer)),
        (("DELETE", "/api/pages/{id}"), Gated(Maintainer)),
        // LIF-438: same authority as the delete it undoes.
        (("POST", "/api/pages/{id}/restore"), Gated(Maintainer)),
        // ── Plans ──
        (("GET", "/api/plans"), Filtered),
        (("POST", "/api/plans"), Gated(Maintainer)),
        (("GET", "/api/plans/{id}"), Gated(Read)),
        (("PUT", "/api/plans/{id}"), Gated(Maintainer)),
        (("DELETE", "/api/plans/{id}"), Gated(Maintainer)),
        (("GET", "/api/plans/resolve/{identifier}"), Gated(Read)),
        (("GET", "/api/plans/{id}/activity"), Gated(Read)),
        (("POST", "/api/plans/{id}/steps"), Gated(Maintainer)),
        (
            ("PUT", "/api/plans/{plan_id}/steps/{step_id}"),
            Gated(Maintainer),
        ),
        (
            ("DELETE", "/api/plans/{plan_id}/steps/{step_id}"),
            Gated(Maintainer),
        ),
        // ── Features ──
        // A feature links only issues and plans of its own project, so its
        // project's gate is the only one a link needs.
        (("GET", "/api/features"), Filtered),
        (("POST", "/api/features"), Gated(Maintainer)),
        (("GET", "/api/features/{id}"), Gated(Read)),
        (("PUT", "/api/features/{id}"), Gated(Maintainer)),
        (("DELETE", "/api/features/{id}"), Gated(Maintainer)),
        (("GET", "/api/features/resolve/{identifier}"), Gated(Read)),
        (("GET", "/api/features/{id}/activity"), Gated(Read)),
        (("POST", "/api/features/{id}/issues"), Gated(Maintainer)),
        (
            ("DELETE", "/api/features/{id}/issues/{issue_id}"),
            Gated(Maintainer),
        ),
        (("POST", "/api/features/{id}/plans"), Gated(Maintainer)),
        (
            ("DELETE", "/api/features/{id}/plans/{plan_id}"),
            Gated(Maintainer),
        ),
        // ── Milestones ──
        // A milestone holds only issues, plans and features of its own
        // project, so its project's gate is the only one a write needs.
        (("GET", "/api/milestones"), Filtered),
        (("POST", "/api/milestones"), Gated(Maintainer)),
        (("GET", "/api/milestones/{id}"), Gated(Read)),
        (("PUT", "/api/milestones/{id}"), Gated(Maintainer)),
        (("DELETE", "/api/milestones/{id}"), Gated(Maintainer)),
        (("GET", "/api/milestones/resolve/{identifier}"), Gated(Read)),
        (("GET", "/api/milestones/{id}/activity"), Gated(Read)),
        (("POST", "/api/milestones/{id}/issues"), Gated(Maintainer)),
        (
            ("DELETE", "/api/milestones/{id}/issues/{issue_id}"),
            Gated(Maintainer),
        ),
        (("POST", "/api/milestones/{id}/plans"), Gated(Maintainer)),
        (
            ("DELETE", "/api/milestones/{id}/plans/{plan_id}"),
            Gated(Maintainer),
        ),
        (
            ("GET", "/api/milestones/{id}/plans/{plan_id}/preview"),
            Gated(Read),
        ),
        (("POST", "/api/milestones/{id}/features"), Gated(Maintainer)),
        (
            ("DELETE", "/api/milestones/{id}/features/{feature_id}"),
            Gated(Maintainer),
        ),
        (("POST", "/api/milestones/{id}/activate"), Gated(Maintainer)),
        (("POST", "/api/milestones/{id}/complete"), Gated(Maintainer)),
        (("POST", "/api/milestones/{id}/cancel"), Gated(Maintainer)),
        (("POST", "/api/milestones/{id}/checks"), Gated(Maintainer)),
        (
            ("GET", "/api/milestones/{id}/checks/{check_id}"),
            Gated(Read),
        ),
        (
            ("PUT", "/api/milestones/{id}/checks/{check_id}"),
            Gated(Maintainer),
        ),
        (
            ("DELETE", "/api/milestones/{id}/checks/{check_id}"),
            Gated(Maintainer),
        ),
        (
            ("POST", "/api/milestones/{id}/checks/{check_id}/results"),
            Gated(Maintainer),
        ),
        // ── Search ──
        (("GET", "/api/search"), Filtered),
        // ── Repo → project bindings (LIF-449, design LIF-DOC-27) ──
        // `resolve` takes aliases, not a project, so there is no project to
        // gate on before the lookup: it filters the answer through
        // `authz::visible_project_ids` instead, and a match in an invisible
        // project is reported byte-identically to no match.
        (("POST", "/api/repos/resolve"), Filtered),
        (("POST", "/api/repos/bind"), Gated(Lead)),
        // Both of these resolve the binding to its project first, answering a
        // constant 404 when that project is invisible, then gate on Lead.
        // `merge` runs the gate on *both* bound projects.
        (("POST", "/api/repos/merge"), Gated(Lead)),
        (("DELETE", "/api/repos/bindings/{id}"), Gated(Lead)),
        (("GET", "/api/projects/{id}/bindings"), Gated(Viewer)),
        // ── Git-driven closing (LIF-5) ──
        // The body carries commit messages, not a project, so there is no
        // single project to gate on before the parse. Each referenced
        // identifier is then resolved and gated on its own project at
        // Maintainer — the same bar `PUT /api/issues/{id}` takes — and a
        // failure is reported per identifier rather than failing the request:
        // an issue in a project the caller cannot see is skipped with the same
        // "not found" an identifier naming nothing at all gets, and one in a
        // project they can read but not write is skipped as "forbidden". See
        // src/api/git_hook.rs.
        (
            ("POST", "/api/git-hook"),
            Exempt(
                "per-identifier, not per-request: every referenced issue is gated at Maintainer on \
                 its own project (authz::require_role), and an invisible project is skipped \
                 byte-identically to a nonexistent identifier via authz::can_view_project — see \
                 api::git_hook (LIF-5)",
            ),
        ),
    ])
}

#[test]
fn every_rest_route_is_classified() {
    let src = include_str!("api/mod.rs");
    let routes = extract_rest_routes(src);
    assert!(
        routes.len() > 40,
        "sanity check: route extraction found suspiciously few routes ({}) — the parser in \
         extract_rest_routes() is probably out of sync with api/mod.rs's formatting",
        routes.len()
    );

    let manifest = rest_manifest();
    let mut unclassified: Vec<String> = routes
        .iter()
        .filter(|(m, p)| !manifest.contains_key(&(m.as_str(), p.as_str())))
        .map(|(m, p)| format!("{m} {p}"))
        .collect();
    unclassified.sort();
    unclassified.dedup();

    assert!(
        unclassified.is_empty(),
        "New REST route(s) registered in api/mod.rs are not classified in \
         `rest_manifest()` (src/authz_coverage_tests.rs). Every route must be \
         Gated(<level>), Filtered, Mixed(<per-branch summary>), or Exempt(<reason>) before it ships. \
         See LIF-DOC-7 decision #15. Unclassified:\n  {}",
        unclassified.join("\n  ")
    );
}

#[test]
fn rest_manifest_has_no_stale_entries() {
    // The inverse of the completeness check: a manifest entry for a route
    // that was renamed/removed would otherwise sit there un-exercised
    // forever, silently hiding the fact that the *real* new route name is
    // unclassified (extract_rest_routes finds it, but a human skimming the
    // manifest sees an entry and assumes it's covered).
    let src = include_str!("api/mod.rs");
    let routes: std::collections::HashSet<(String, String)> =
        extract_rest_routes(src).into_iter().collect();

    let mut stale: Vec<String> = rest_manifest()
        .keys()
        .filter(|(m, p)| !routes.contains(&(m.to_string(), p.to_string())))
        .map(|(m, p)| format!("{m} {p}"))
        .collect();
    stale.sort();

    assert!(
        stale.is_empty(),
        "rest_manifest() has entries that no longer match a real route in api/mod.rs \
         (renamed or removed) — remove them so the manifest can't mask an unclassified \
         replacement route:\n  {}",
        stale.join("\n  ")
    );
}

/// LIF-583: every route a credential-less caller may reach is a `GET` whose
/// handler is a read gate or a read filter. A write, or a member-only read,
/// on the anonymous allowlist fails here with the offending pattern.
#[test]
fn the_anonymous_allowlist_holds_only_read_gated_routes() {
    // Exempt routes whose handler is still a read gate, spelled out rather
    // than inferred from the reason text.
    const DYNAMIC_READS: [&str; 6] = [
        "/api/attachments/{}",
        "/api/attachments/{}/thumbnail",
        "/api/attachments/{}/preview",
        "/api/attachments/{}/links",
        "/api/icons/{}",
        "/api/clock",
    ];
    let shape = |path: &str| {
        path.split('/')
            .map(|segment| {
                if segment.starts_with('{') {
                    "{}"
                } else {
                    segment
                }
            })
            .collect::<Vec<_>>()
            .join("/")
    };
    let manifest: HashMap<(String, String), Classification> = rest_manifest()
        .into_iter()
        .map(|((method, path), class)| ((method.to_string(), shape(path)), class))
        .collect();
    for pattern in crate::api::anonymous::anonymous_read_patterns() {
        let key = ("GET".to_string(), shape(pattern));
        let class = manifest
            .get(&key)
            .unwrap_or_else(|| panic!("anonymous route {pattern} is not a registered GET route"));
        let read = match class {
            Classification::Gated(Gate::Read) | Classification::Filtered => true,
            Classification::Exempt(_) => DYNAMIC_READS.contains(&key.1.as_str()),
            _ => false,
        };
        assert!(
            read,
            "anonymous route {pattern} is {class:?}, not a read gate"
        );
    }
}

#[test]
fn rest_manifest_exempt_and_mixed_reasons_are_non_empty() {
    for ((method, path), classification) in rest_manifest() {
        if let Classification::Exempt(reason) | Classification::Mixed(reason) = classification {
            assert!(
                !reason.trim().is_empty(),
                "{method} {path} needs a reason for its {classification:?} classification"
            );
        }
    }
}

// ── MCP: runtime tool enumeration ────────────────────────────────────

/// The classification manifest for every MCP tool `LificMcp` registers
/// (`src/mcp/tools.rs`, `#[tool_router]` block). Checked against the tool
/// names the live `ToolRouter` reports at runtime (`list_tool_names`,
/// `src/mcp/mod.rs`) — not a hand-copied list of `#[tool]` fns, so a
/// rename that only touches one side still gets caught.
fn mcp_manifest() -> HashMap<&'static str, Classification> {
    use Classification::{Exempt, Filtered, Gated, Mixed};
    use Gate::*;

    HashMap::from([
        ("search", Filtered),
        ("get_activity", Gated(Read)),
        ("get_briefing", Gated(Viewer)),
        ("list_issues", Gated(Read)),
        ("get_issue", Gated(Read)),
        ("export", Gated(Read)),
        ("create_issue", Gated(Maintainer)),
        ("update_issue", Gated(Maintainer)),
        ("move_issue", Gated(Maintainer)),
        ("bulk_update", Gated(Maintainer)),
        ("get_board", Gated(Read)),
        ("link_issues", Gated(Maintainer)),
        ("unlink_issues", Gated(Maintainer)),
        ("get_page", Gated(Read)),
        ("create_page", Gated(Maintainer)),
        ("update_page", Gated(Maintainer)),
        (
            "delete",
            Mixed(
                "dispatches on resource_type: issue/plan/page = Maintainer (page falls back to \
                 workspace-admin when project-less); project = ProjectDelete; \
                 module/label/folder = StructureRole",
            ),
        ),
        (
            "list_resources",
            Mixed(
                "dispatches on resource_type: project = Filtered (readable_project_ids, with \
                 rosters kept to visible_project_ids); module/label/folder/issue/plan = Read; \
                 page = Read when project given, else Filtered (readable_project_ids)",
            ),
        ),
        (
            "manage_resource",
            Mixed(
                "dispatches on (resource_type, action): project/create = open to any \
                 authenticated user (mirrors REST decision #13); project/update = Lead; \
                 module|label|folder (create/update) = StructureRole",
            ),
        ),
        ("add_comment", Gated(Viewer)),
        ("list_comments", Gated(Read)),
        // LIF-143: mirror REST PUT/DELETE /api/comments/{id} — author-or-admin
        // ownership check, not a project-role gate.
        (
            "edit_comment",
            Exempt("author-or-admin ownership check (ownership, not project role)"),
        ),
        (
            "delete_comment",
            Exempt("author-or-admin ownership check (ownership, not project role)"),
        ),
        // LIF-418: attachment tools. Their gates are REST's, called directly
        // (`api::attachments::authorize_link` / `authorize_read`), so the two
        // transports cannot drift apart.
        (
            "upload_attachment",
            Mixed(
                "dispatches on the link target: entity=issue/page = Maintainer (workspace page \
                 falls back to workspace-admin); comment_id = Viewer; no target = open to any \
                 authenticated user, mirroring REST POST /api/attachments",
            ),
        ),
        (
            "get_attachment",
            Mixed(
                "dispatches on link state: an attachment linked into any project = Viewer on any \
                 one of them; an unlinked attachment = uploader-or-admin ownership check. Mirrors \
                 REST GET /api/attachments/{id}",
            ),
        ),
        ("list_attachments", Gated(Read)),
        (
            "upload_icon",
            Exempt(
                "any authenticated user may store a picture (per-user rate-limited); it shows \
                 nowhere until a project, module or feature they may edit names it. Mirrors REST \
                 POST /api/icons",
            ),
        ),
        ("create_plan", Gated(Maintainer)),
        ("get_plan", Gated(Read)),
        ("edit_plan_step", Gated(Maintainer)),
        ("update_plan_step", Gated(Maintainer)),
        // Features and milestones hold only their own project's records, so
        // the one project gate covers every link, check and result.
        ("get_feature", Gated(Read)),
        ("manage_feature", Gated(Maintainer)),
        ("get_milestone", Gated(Read)),
        ("manage_milestone", Gated(Maintainer)),
    ])
}

#[test]
fn every_mcp_tool_is_classified() {
    let db = crate::db::open_memory().expect("test db");
    let mcp = crate::mcp::LificMcp::new(db);
    let tools = mcp.list_tool_names();
    assert!(
        tools.len() > 15,
        "sanity check: only found {} MCP tools at runtime — list_tool_names()/ToolRouter \
         wiring is probably broken",
        tools.len()
    );

    let manifest = mcp_manifest();
    let mut unclassified: Vec<&str> = tools
        .iter()
        .filter(|name| !manifest.contains_key(name.as_str()))
        .map(|s| s.as_str())
        .collect();
    unclassified.sort();
    unclassified.dedup();

    assert!(
        unclassified.is_empty(),
        "New MCP tool(s) registered in src/mcp/tools.rs are not classified in \
         `mcp_manifest()` (src/authz_coverage_tests.rs). Every tool must be \
         Gated(<level>), Filtered, or Mixed(<per-branch summary>) before it ships — \
         see LIF-DOC-7 decision #15. Unclassified:\n  {}",
        unclassified.join("\n  ")
    );
}

#[test]
fn mcp_manifest_has_no_stale_entries() {
    let db = crate::db::open_memory().expect("test db");
    let mcp = crate::mcp::LificMcp::new(db);
    let tools: std::collections::HashSet<String> = mcp.list_tool_names().into_iter().collect();

    let mut stale: Vec<&str> = mcp_manifest()
        .keys()
        .filter(|name| !tools.contains(**name))
        .copied()
        .collect();
    stale.sort();

    assert!(
        stale.is_empty(),
        "mcp_manifest() has entries that no longer match a real MCP tool (renamed or \
         removed) — remove them so the manifest can't mask an unclassified replacement \
         tool:\n  {}",
        stale.join("\n  ")
    );
}

#[test]
fn mcp_manifest_mixed_reasons_are_non_empty() {
    for (name, classification) in mcp_manifest() {
        if let Classification::Mixed(reason) = classification {
            assert!(
                !reason.trim().is_empty(),
                "MCP tool '{name}' is Mixed() with no per-branch summary"
            );
        }
    }
}
