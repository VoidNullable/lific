use rmcp::schemars;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

// LIF-474: every input denies unknown fields, nested ones included, so a
// misspelled optional parameter fails instead of being silently dropped.
// `crate::mcp::arguments` rewrites the error to suggest the intended name.

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchInput {
    pub query: String,
    pub project: Option<String>,
    #[schemars(description = "issue, page, comment or attachment")]
    pub result_type: Option<String>,
    #[schemars(description = "fts: relevance (default) or recent")]
    pub sort: Option<String>,
    #[schemars(
        description = "fts (default, word prefixes) or literal (exact substring, newest first)"
    )]
    pub mode: Option<String>,
    #[schemars(description = "Default 20")]
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListIssuesInput {
    #[schemars(description = "Project ID unless repo-bound or using members")]
    pub project: Option<String>,
    #[schemars(description = "backlog, todo, active, done or cancelled")]
    pub status: Option<String>,
    #[schemars(description = "urgent, high, medium, low or none")]
    pub priority: Option<String>,
    #[schemars(description = "Name; requires project")]
    pub module: Option<String>,
    #[schemars(description = "Name; requires project")]
    pub label: Option<String>,
    #[schemars(description = "Open without unfinished blockers, holding waits or others' claims")]
    pub workable: Option<bool>,
    #[schemars(description = "Unfinished blocker (even cancelled) or holding wait")]
    pub blocked: Option<bool>,
    #[schemars(description = "Active but idle (default 3 days)")]
    pub stale: Option<bool>,
    #[schemars(description = "ISO date or datetime. since is inclusive, until exclusive")]
    pub created_since: Option<String>,
    pub created_until: Option<String>,
    pub updated_since: Option<String>,
    pub updated_until: Option<String>,
    #[schemars(
        description = "sort_order (default), sequence, created, updated, priority or target_date"
    )]
    pub order_by: Option<String>,
    #[schemars(description = "asc (default) or desc")]
    pub order: Option<String>,
    #[schemars(description = "Default 50, max 500")]
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    #[schemars(
        description = "Across these users' projects (me for yours). Default active and todo, by status, priority, recency"
    )]
    pub members: Option<Vec<String>>,
    #[schemars(description = "lead, maintainer, viewer or all (default). Alone: your projects")]
    pub roles: Option<Vec<String>>,
    #[schemars(description = "Several or all, instead of status")]
    pub statuses: Option<Vec<String>>,
    #[schemars(description = "none, human (any assignment), me or username")]
    pub assignee: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetIssueInput {
    // LIF-481: optional so a batch can omit it; the tool requires it
    // whenever `identifiers` is absent.
    #[serde(default)]
    #[schemars(description = "PRO-42")]
    pub identifier: String,
    #[schemars(description = "Up to 50 IDs")]
    pub identifiers: Option<Vec<String>>,
    #[schemars(description = "recent (default, last 3), all (newest 500) or none (count only)")]
    pub include_comments: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetActivityInput {
    #[schemars(description = "PRO-42, PRO-DOC-3 or PRO")]
    pub identifier: String,
    #[schemars(description = "After this ISO date or datetime, oldest first")]
    pub since: Option<String>,
    #[schemars(description = "Entry ID to resume after, named by the last reply; oldest first")]
    pub after_id: Option<i64>,
    #[schemars(description = "Only this username, or system; projects only")]
    pub actor: Option<String>,
    #[schemars(description = "Default 30, max 200")]
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetBriefingInput {
    pub project: Option<String>,
    #[schemars(description = "last, or ISO date or datetime")]
    pub since: Option<String>,
    #[schemars(description = "Page IDs instead of recently updated pages")]
    pub pages: Option<Vec<String>>,
}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateIssueInput {
    pub project: Option<String>,
    // LIF-478: optional so a batch can omit it; the tool requires it
    // whenever `issues` is absent.
    #[serde(default)]
    pub title: String,
    pub description: Option<String>,
    #[schemars(description = "backlog (default), todo, active, done or cancelled")]
    pub status: Option<String>,
    #[schemars(description = "urgent, high, medium, low or none (default)")]
    pub priority: Option<String>,
    #[schemars(description = "Name")]
    pub module: Option<String>,
    #[schemars(description = "Existing names; unknown labels ignored")]
    pub labels: Option<Vec<String>>,
    pub start_date: Option<String>,
    pub target_date: Option<String>,
    #[schemars(
        description = "Omit for agents, [\"human\"] for any person, or usernames (me = caller or bot owner)"
    )]
    pub assignees: Option<Vec<String>>,
    pub blocks: Option<Vec<String>>,
    pub blocked_by: Option<Vec<String>>,
    pub relates_to: Option<Vec<String>>,
    #[schemars(
        description = "Up to 50, atomic. Only project and op_key go outside. Relations also accept batch titles or indexes from \"0\"",
        schema_with = "create_issue_items_schema"
    )]
    // Without a serde default, the custom schema made schemars list
    // `issues` as required, so strict clients sent a batch on every call.
    #[serde(default)]
    pub issues: Option<Vec<CreateIssueItem>>,
    #[serde(default, skip_serializing)]
    #[schemars(description = "Unique key; reuse when retrying")]
    pub op_key: Option<String>,
}

/// The published shape of `CreateIssueInput::issues`. It names every field of
/// [`CreateIssueItem`], though not what each one means: the single-issue
/// fields beside it do. Gemini refuses a whole request, whichever tool it
/// wants to call, when a schema requires a property it doesn't declare.
fn create_issue_items_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    let text = serde_json::json!({ "type": "string" });
    let list = serde_json::json!({ "type": "array", "items": text });
    schemars::json_schema!({
        "type": ["array", "null"],
        "items": {
            "type": "object",
            "properties": {
                "title": text,
                "description": text,
                "status": text,
                "priority": text,
                "module": text,
                "labels": list,
                "start_date": text,
                "target_date": text,
                "assignees": list,
                "blocks": list,
                "blocked_by": list,
                "relates_to": list
            },
            "required": ["title"]
        }
    })
}

/// One issue in a `create_issue` batch (LIF-478). Field meanings match
/// [`CreateIssueInput`].
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateIssueItem {
    pub title: String,
    pub description: Option<String>,
    pub status: Option<String>,
    pub priority: Option<String>,
    pub module: Option<String>,
    pub labels: Option<Vec<String>>,
    pub start_date: Option<String>,
    pub target_date: Option<String>,
    pub assignees: Option<Vec<String>>,
    pub blocks: Option<Vec<String>>,
    pub blocked_by: Option<Vec<String>>,
    pub relates_to: Option<Vec<String>>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateIssueInput {
    #[schemars(description = "PRO-42")]
    pub identifier: String,
    pub title: Option<String>,
    #[schemars(description = "Whole body; requires overwrite=true and expected_seq")]
    pub description: Option<String>,
    pub overwrite: Option<bool>,
    #[schemars(description = "Exact edit; must match once unless replace_all")]
    #[serde(alias = "oldString")]
    pub old_string: Option<String>,
    #[serde(alias = "newString")]
    pub new_string: Option<String>,
    #[serde(alias = "replaceAll")]
    pub replace_all: Option<bool>,
    #[schemars(description = "To edit: description (default) or title")]
    pub field: Option<String>,
    #[schemars(description = "backlog, todo, active, done or cancelled")]
    pub status: Option<String>,
    #[schemars(description = "urgent, high, medium, low or none")]
    pub priority: Option<String>,
    #[schemars(description = "Name; \"\" clears")]
    pub module: Option<String>,
    #[schemars(description = "Replaces all; unknown labels ignored")]
    pub labels: Option<Vec<String>>,
    pub start_date: Option<String>,
    pub target_date: Option<String>,
    #[schemars(description = "Reject changes if seq differs")]
    pub expected_seq: Option<i64>,
    #[schemars(
        description = "Replace: [] frees for agents, [\"human\"] any person, or usernames (me = caller or bot owner)"
    )]
    pub assignees: Option<Vec<String>>,
    #[schemars(description = "Verification comment; only with status=done")]
    pub evidence: Option<String>,
    #[schemars(
        description = "true takes or renews an exclusive claim and activates todo/backlog; false releases"
    )]
    pub claim: Option<bool>,
    #[schemars(description = "1 to 1440 (default 15)")]
    pub claim_minutes: Option<i64>,
    #[schemars(description = "ID of the stdio claim to resume (HTTP: X-Lific-Worker header)")]
    pub worker: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MoveIssueInput {
    #[schemars(description = "PRO-42")]
    pub identifier: String,
    pub project: String,
    #[schemars(description = "Defaults to the same name there, else none")]
    pub module: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BulkUpdateInput {
    pub project: String,
    // ── Filter (which issues to change; mirrors list_issues) ──
    pub filter_status: Option<String>,
    pub filter_priority: Option<String>,
    pub filter_module: Option<String>,
    pub filter_label: Option<String>,
    // ── Target (fields to set on every matching issue) ──
    pub set_status: Option<String>,
    pub set_priority: Option<String>,
    pub set_module: Option<String>,
    #[schemars(description = "Replace: [] frees for agents, [\"human\"] any person, or usernames")]
    pub set_assignees: Option<Vec<String>>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetBoardInput {
    pub project: Option<String>,
    #[schemars(description = "status (default), priority or module")]
    pub group_by: Option<String>,
    pub include_closed: Option<bool>,
    pub max_per_column: Option<i64>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkIssuesInput {
    #[schemars(description = "Issue ID; omit for waits")]
    #[serde(default)]
    pub source: String,
    pub target: String,
    #[schemars(description = "blocks (also for waits), relates_to or duplicate")]
    pub relation_type: String,
    #[schemars(description = "Wait for this username until cleared")]
    pub user: Option<String>,
    #[schemars(description = "Wait lifts on this YYYY-MM-DD")]
    pub from: Option<String>,
    #[schemars(description = "Overdue after this date (default from)")]
    pub until: Option<String>,
    #[schemars(description = "Wait note")]
    pub note: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UnlinkIssuesInput {
    #[schemars(description = "Issue ID; omit for waits")]
    #[serde(default)]
    pub source: String,
    pub target: String,
    pub user: Option<String>,
    pub from: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetPageInput {
    #[schemars(description = "PRO-DOC-1 or DOC-1")]
    pub identifier: String,
    #[schemars(description = "Heading or anchor, including subsections")]
    pub section: Option<String>,
    #[schemars(description = "Headings, sizes and seq only")]
    pub outline: Option<bool>,
    #[schemars(description = "Content diff since this seq; use alone")]
    pub since_seq: Option<i64>,
    #[schemars(description = "First character within the section or page; not with outline")]
    pub offset: Option<usize>,
}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreatePageInput {
    pub project: Option<String>,
    pub title: String,
    pub content: Option<String>,
    pub folder: Option<String>,
    #[schemars(description = "draft (default), active, complete or archived")]
    pub status: Option<String>,
    #[schemars(description = "Existing names; unknown labels ignored")]
    pub labels: Option<Vec<String>>,
    #[schemars(description = "Make this the project's conventions page if it has none")]
    pub conventions: Option<bool>,
    #[serde(default, skip_serializing)]
    #[schemars(description = "Unique key; reuse when retrying")]
    pub op_key: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdatePageInput {
    #[schemars(description = "PRO-DOC-1 or DOC-1")]
    pub identifier: String,
    pub title: Option<String>,
    #[schemars(description = "Whole body; requires overwrite=true and expected_seq")]
    pub content: Option<String>,
    pub overwrite: Option<bool>,
    #[schemars(description = "Exact edit; must match once unless replace_all")]
    #[serde(alias = "oldString")]
    pub old_string: Option<String>,
    #[serde(alias = "newString")]
    pub new_string: Option<String>,
    #[serde(alias = "replaceAll")]
    pub replace_all: Option<bool>,
    #[schemars(description = "To edit: content (default) or title")]
    pub field: Option<String>,
    #[schemars(description = "Name; \"\" moves to project root")]
    pub folder: Option<String>,
    #[schemars(description = "draft, active, complete or archived")]
    pub status: Option<String>,
    pub pinned: Option<bool>,
    #[schemars(description = "Replaces all; unknown labels ignored")]
    pub labels: Option<Vec<String>>,
    #[schemars(description = "Reject changes if seq differs")]
    pub expected_seq: Option<i64>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteInput {
    #[schemars(
        description = "issue, page, plan, feature, milestone, project, module, label or folder"
    )]
    pub resource_type: String,
    #[schemars(description = "ID. Modules, labels and folders: name, with project")]
    pub identifier: String,
    pub project: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListResourcesInput {
    #[schemars(
        description = "project, module, label, folder, page, issue, plan, feature or milestone"
    )]
    pub resource_type: String,
    #[schemars(description = "Omit to list projects or all visible pages")]
    pub project: Option<String>,
    #[schemars(description = "Pages; requires project")]
    pub folder: Option<String>,
    #[schemars(description = "Pages")]
    pub label: Option<String>,
    #[schemars(description = "Pages, plans, features or milestones, like active or archived")]
    pub status: Option<String>,
    #[schemars(description = "Pages: sort_order (default), title, status, created or updated")]
    pub order_by: Option<String>,
    #[schemars(description = "Pages: asc (default) or desc")]
    pub order: Option<String>,
    #[schemars(description = "Default 100 for issues and pages, else 50. Max 500")]
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    #[schemars(description = "Projects for these users or me")]
    pub members: Option<Vec<String>>,
    #[schemars(description = "Projects: members' roles (default all). Alone: yours")]
    pub roles: Option<Vec<String>>,
    #[schemars(description = "Projects: issue statuses to count (default all, [] none)")]
    pub statuses: Option<Vec<String>>,
    #[schemars(description = "Projects: name members with these roles; [] counts only")]
    pub show_members: Option<Vec<String>>,
    #[schemars(description = "Projects: full descriptions instead of previews")]
    pub verbose: Option<bool>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ManageResourceInput {
    #[schemars(description = "project, module, label or folder")]
    pub resource_type: String,
    #[schemars(description = "create or update")]
    pub action: String,
    #[schemars(description = "Module, label or folder to update")]
    pub current_name: Option<String>,
    #[schemars(description = "Omit only when creating a project")]
    pub project: Option<String>,
    #[schemars(description = "Required to create; new name on update")]
    pub name: Option<String>,
    #[schemars(
        description = "Required for new projects: 1-5 uppercase letters/digits, letter first, not DOC. Updating it renames every ID"
    )]
    pub identifier: Option<String>,
    pub description: Option<String>,
    #[schemars(description = "Module, active by default")]
    pub status: Option<String>,
    #[schemars(description = "Label, like #EF4444")]
    pub color: Option<String>,
    #[schemars(description = "Emoji, lucide:Name or image:<hash> from upload_icon; \"\" clears")]
    pub emoji: Option<String>,
    #[schemars(
        description = "Project template: empty (default), ai_managed (agents write and close), human_managed (people write, agents close) or human_owned (people do both). On update, adds a missing conventions page; none stops the reminder"
    )]
    pub conventions: Option<String>,
}

impl ManageResourceInput {
    /// Normalize quote wrappers on scalar arguments at the tool boundary.
    /// Keep descriptions verbatim and current_name intact for exact-name lookup.
    #[must_use]
    pub(super) fn normalize_quotes(self) -> Self {
        use super::arguments::unquote;

        Self {
            resource_type: unquote(self.resource_type),
            action: unquote(self.action),
            project: self.project.map(unquote),
            name: self.name.map(unquote),
            identifier: self.identifier.map(unquote),
            status: self.status.map(unquote),
            color: self.color.map(unquote),
            emoji: self.emoji.map(unquote),
            conventions: self.conventions.map(unquote),
            ..self
        }
    }
}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddCommentInput {
    #[schemars(description = "PRO-42, PRO-DOC-1 or DOC-1")]
    pub identifier: String,
    pub content: String,
    #[serde(default)]
    #[schemars(description = "get_issue always lists decisions")]
    pub kind: crate::db::models::CommentWriteKind,
    #[serde(default, skip_serializing)]
    #[schemars(description = "Unique key; reuse when retrying")]
    pub op_key: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListCommentsInput {
    pub kind: Option<crate::db::models::CommentKind>,
    #[schemars(description = "PRO-42, PRO-DOC-1, DOC-1 or PRO")]
    pub identifier: String,
    #[schemars(description = "From this ISO date or datetime on, oldest first")]
    pub since: Option<String>,
    pub author: Option<String>,
    #[schemars(description = "desc (default) or asc")]
    pub order: Option<String>,
    #[schemars(description = "Default 50, max 500")]
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

/// Comments have no metadata-only mode. The revision belongs to the comment.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditCommentInput {
    pub comment_id: i64,
    #[schemars(description = "Whole body; requires overwrite=true and expected_seq")]
    pub content: Option<String>,
    pub overwrite: Option<bool>,
    #[schemars(description = "Comment seq from list_comments, not the parent seq")]
    pub expected_seq: Option<i64>,
    #[schemars(description = "Exact edit; must match once unless replace_all")]
    #[serde(alias = "oldString")]
    pub old_string: Option<String>,
    #[serde(alias = "newString")]
    pub new_string: Option<String>,
    #[serde(alias = "replaceAll")]
    pub replace_all: Option<bool>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteCommentInput {
    pub comment_id: i64,
}

// ── Plans (LIF-168/169/170/171) ──────────────────────────────

// Plain comments, because a doc comment would be published. What an agent has
// to know is in the description of `CreatePlanInput::steps`.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "Step")]
pub struct PlanStepInput {
    pub title: String,
    pub description: Option<String>,
    // The issue this step mirrors.
    pub issue: Option<String>,
    // Initially checked. Does not close the issue on creation.
    pub done: Option<bool>,
    pub steps: Option<Vec<PlanStepInput>>,
}

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreatePlanInput {
    pub project: Option<String>,
    pub title: String,
    #[schemars(description = "Marking this issue done archives the plan")]
    pub anchor_issue: Option<String>,
    #[schemars(description = "issue is an ID to mirror; done does not close it")]
    pub steps: Option<Vec<PlanStepInput>>,
    #[serde(default, skip_serializing)]
    #[schemars(description = "Unique key; reuse when retrying")]
    pub op_key: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetPlanInput {
    #[schemars(description = "PRO-PLAN-3")]
    pub plan: String,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditPlanStepInput {
    #[schemars(description = "PRO-PLAN-3")]
    pub plan: String,
    #[schemars(
        description = "Step ID from get_plan, not its position. For #18, pass integer step_id: 18 (no # or quotes)"
    )]
    pub step_id: i64,
    #[schemars(description = "Must match once unless replace_all")]
    #[serde(alias = "oldString")]
    pub old_string: String,
    #[serde(alias = "newString")]
    pub new_string: String,
    #[schemars(description = "description (default) or title")]
    pub field: Option<String>,
    #[serde(alias = "replaceAll")]
    pub replace_all: Option<bool>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdatePlanStepInput {
    #[schemars(description = "PRO-PLAN-3")]
    pub plan: String,
    #[schemars(
        description = "Step ID from get_plan, not its position. For #18, pass integer step_id: 18 (no # or quotes)"
    )]
    pub step_id: Option<i64>,
    #[schemars(description = "Rename step, or plan without step_id")]
    pub title: Option<String>,
    // ── Plan-level (step_id omitted) ──
    #[schemars(description = "Plan: active, done or archived. Checking all steps sets done")]
    pub status: Option<String>,
    #[schemars(description = "Marking this issue done archives the plan")]
    pub anchor_issue: Option<String>,
    pub clear_anchor: Option<bool>,
    // ── Step-level (step_id set) ──
    #[schemars(description = "Checking closes a linked open issue; unchecking never reopens it")]
    pub done: Option<bool>,
    #[schemars(description = "Issue ID to mirror; replaces any link")]
    pub attach_issue: Option<String>,
    pub detach_issue: Option<bool>,
    #[schemars(description = "Append under step_id or at top level without it")]
    pub add_child_title: Option<String>,
    pub add_child_description: Option<String>,
    #[schemars(description = "Issue the new step mirrors")]
    pub add_child_issue: Option<String>,
    pub move_parent_step_id: Option<i64>,
    pub move_to_root: Option<bool>,
    #[schemars(description = "Sibling sort key from 0. Omit to append")]
    pub move_position: Option<i64>,
    #[schemars(description = "Delete the whole subtree")]
    pub delete: Option<bool>,
    #[schemars(description = "Return tree instead of receipt")]
    pub echo_tree: Option<bool>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UploadAttachmentInput {
    #[serde(default)]
    #[schemars(description = "Required without path")]
    pub filename: String,
    #[serde(default)]
    pub content_base64: String,
    #[schemars(description = "Local file, stdio only")]
    pub path: Option<String>,
    #[schemars(description = "HTTP: byte count without file content for a one-time PUT URL")]
    pub size: Option<i64>,
    #[schemars(description = "Issue or page ID")]
    pub entity: Option<String>,
    #[schemars(description = "Instead of entity")]
    pub comment_id: Option<i64>,
    #[schemars(description = "Max 1000 characters")]
    pub alt_text: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UploadIconInput {
    #[serde(default)]
    pub content_base64: String,
    #[schemars(description = "Local file, stdio only")]
    pub path: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetAttachmentInput {
    #[schemars(description = "12 for /api/attachments/12")]
    pub attachment_id: i64,
    #[schemars(description = "Text/SVG: first line, zero-based")]
    pub offset: Option<i64>,
    #[schemars(description = "Text/SVG: lines (default 200, max 500)")]
    pub limit: Option<i64>,
    #[schemars(description = "Original image instead of 1600px preview")]
    pub full: Option<bool>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListAttachmentsInput {
    #[schemars(description = "Issue or page ID")]
    pub entity: Option<String>,
    pub project: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportInput {
    #[schemars(description = "PRO-42, PRO-DOC-3 or PRO")]
    pub identifier: String,
    #[schemars(description = "Project documents to skip")]
    pub offset: Option<i64>,
    #[schemars(description = "Project documents (default 20, max 100)")]
    pub limit: Option<i64>,
}
