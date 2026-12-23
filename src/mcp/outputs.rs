//! LIF-563: the structured half of `list_issues`, `search`, `list_resources`
//! and `get_briefing`, returned as `structuredContent` next to their text and
//! declared by an `outputSchema`.
//!
//! LIF-682: some clients (Claude Code, Codex) hand the agent only this half,
//! so it carries every fact the text does, as fields that appear only when
//! they have a value. `tests_same_facts.rs` holds the two halves together.
//! Prose facts are the very strings the text prints.
//!
//! Every connected agent pays for these schemas on each `tools/list`, and for
//! the values on each call. So the shapes carry no field descriptions, and a
//! link is given once as a pattern. The types use plain comments, not doc
//! comments: schemars would publish a doc comment as a `description`.

use std::{collections::BTreeMap, sync::Arc};

use rmcp::{
    handler::server::tool::IntoCallToolResult,
    model::{CallToolResponse, CallToolResult, ContentBlock, JsonObject},
    schemars::{self, JsonSchema},
};
use serde::Serialize;

/// The output schema a `#[tool(output_schema = ...)]` attribute publishes.
/// `LificMcp::shared_tool_router` compacts it like the input schemas.
pub(crate) fn schema<T: JsonSchema + 'static>() -> Arc<JsonObject> {
    rmcp::handler::server::common::schema_for_output::<T>()
}

/// A tool reply with text and, on success, its structured form. Failures
/// carry only the `Error: ` text, so `mark_tool_error` still flags them and
/// no result that fails the declared schema is ever sent.
#[derive(Debug)]
pub(crate) struct StructuredReply {
    pub(crate) text: String,
    pub(crate) structured: Option<serde_json::Value>,
}

impl StructuredReply {
    pub(crate) fn new<T: Serialize>(result: Result<(String, T), String>) -> Self {
        match result {
            // A render failure is already error text; it gets no structure.
            Ok((text, _)) if text.starts_with(super::TOOL_ERROR_PREFIX) => Self {
                text,
                structured: None,
            },
            Ok((text, value)) => match serde_json::to_value(value) {
                Ok(value) => Self {
                    text,
                    structured: Some(value),
                },
                Err(error) => Self::error(format!("failed to encode structured result: {error}")),
            },
            Err(error) => Self::error(error),
        }
    }

    fn error(error: String) -> Self {
        Self {
            text: format!("{}{error}", super::TOOL_ERROR_PREFIX),
            structured: None,
        }
    }
}

impl IntoCallToolResult for StructuredReply {
    fn into_call_tool_result(self) -> Result<CallToolResponse, rmcp::ErrorData> {
        let mut result = CallToolResult::success(vec![ContentBlock::text(self.text)]);
        result.structured_content = self.structured;
        Ok(result.into())
    }
}

// Tests read a reply as its text, exactly as they read the `String` these
// tools returned before.
#[cfg(test)]
impl std::ops::Deref for StructuredReply {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

#[cfg(test)]
impl std::fmt::Display for StructuredReply {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.text)
    }
}

#[cfg(test)]
impl PartialEq<&str> for StructuredReply {
    fn eq(&self, other: &&str) -> bool {
        self.text == *other
    }
}

#[cfg(test)]
impl PartialEq<str> for StructuredReply {
    fn eq(&self, other: &str) -> bool {
        self.text == other
    }
}

#[cfg(test)]
impl PartialEq<String> for StructuredReply {
    fn eq(&self, other: &String) -> bool {
        &self.text == other
    }
}

// The URL pattern for each kind of row in a reply, such as
// `{"issue": "https://tracker.example/{project}/issues/{identifier}"}`.
// `{identifier}` and `{id}` are the row's fields, `{project}` is its
// identifier up to the first `-`. A row whose link needs anything else has
// its own `url`. Absent when the server doesn't know its public origin.
pub(crate) type Links = BTreeMap<String, String>;

fn absent<T>(values: &[T]) -> bool {
    values.is_empty()
}

// `list_issues`: one row per issue line, and the offset of the next page when
// the text ends with a paging hint. `note`, here and below, is what the text
// says outside its rows: the roles a `members` list goes by, or why the list
// is empty.
#[derive(Debug, Default, Serialize, JsonSchema)]
pub(crate) struct IssueList {
    pub(crate) issues: Vec<IssueRow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) links: Option<Links>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) next_offset: Option<i64>,
}

// `assignees` is as update_issue takes it: `["human"]` for any person, or
// usernames. Without it the issue is open to agents. `claimed_by` names the
// holder and when the claim ends, and `waits` has one sentence per person or
// date the issue waits for.
#[derive(Debug, Default, Serialize, JsonSchema)]
#[schemars(inline)]
pub(crate) struct IssueRow {
    pub(crate) identifier: String,
    pub(crate) title: String,
    pub(crate) status: String,
    pub(crate) priority: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) module: Option<String>,
    #[serde(skip_serializing_if = "absent")]
    pub(crate) labels: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) due: Option<String>,
    #[serde(skip_serializing_if = "absent")]
    pub(crate) assignees: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) claimed_by: Option<String>,
    #[serde(skip_serializing_if = "absent")]
    pub(crate) waits: Vec<String>,
    #[serde(skip_serializing_if = "absent")]
    pub(crate) blocked_by: Vec<String>,
    #[serde(skip_serializing_if = "absent")]
    pub(crate) blocks: Vec<String>,
    #[serde(skip_serializing_if = "absent")]
    pub(crate) duplicates: Vec<String>,
    #[serde(skip_serializing_if = "absent")]
    pub(crate) duplicated_by: Vec<String>,
    // Done and total, as `2/5`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) checklist: Option<String>,
}

// `search`: `type` is issue, page, plan, comment or attachment; `identifier`
// is the hit's, or for a comment or attachment the issue or page it belongs
// to. `id` is the hit's own number, here and in `list_resources` left out for
// issues and projects, which every tool and link takes by identifier. A
// comment has no title.
#[derive(Debug, Default, Serialize, JsonSchema)]
pub(crate) struct SearchResults {
    pub(crate) results: Vec<SearchHit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) links: Option<Links>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) next_offset: Option<i64>,
}

#[derive(Debug, Serialize, JsonSchema)]
#[schemars(inline)]
pub(crate) struct SearchHit {
    #[serde(rename = "type")]
    pub(crate) kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) identifier: Option<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) title: String,
    pub(crate) snippet: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) url: Option<String>,
}

// `list_resources`: projects, modules, labels and folders have a `name`;
// issues, pages and plans a `title`. `detail` is the counts and roles the
// row's line ends with.
#[derive(Debug, Default, Serialize, JsonSchema)]
pub(crate) struct ResourceList {
    pub(crate) resource_type: String,
    pub(crate) items: Vec<ResourceRow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) links: Option<Links>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) next_offset: Option<i64>,
}

#[derive(Debug, Default, Serialize, JsonSchema)]
#[schemars(inline)]
pub(crate) struct ResourceRow {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) identifier: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) detail: Option<String>,
    #[serde(skip_serializing_if = "absent")]
    pub(crate) labels: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) folder: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) pinned: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) updated: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) color: Option<String>,
    // Set on the project's conventions page only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) conventions: Option<bool>,
}

// `get_briefing`: the sections in text order, each keyed by a stable name
// (conventions, human_queue, changes, plans, milestones, due, blocked,
// available, workable, pages, active, stale, triage) with its full count and
// the items its lines show. A project with no active milestone has no
// milestones section. LIF-534: `available` is To Do, unassigned, unblocked
// work no other worker holds; `workable` is the rest of the workable,
// non-active issues (backlog, or assigned to a person), so each appears once.
// `at` is when it was taken, in UTC.
#[derive(Debug, Default, Serialize, JsonSchema)]
pub(crate) struct Briefing {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) project: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) links: Option<Links>,
    pub(crate) sections: Vec<BriefingSection>,
}

// `note` explains the section. `more` says how many items were left out and
// which call lists them.
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(inline)]
pub(crate) struct BriefingSection {
    pub(crate) section: String,
    pub(crate) total: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) note: Option<String>,
    pub(crate) items: Vec<BriefingItem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) more: Option<String>,
}

// An item is an issue unless `kind` says page, plan, module, comment,
// milestone or check. A comment names the issue or page it is on; a check is
// a milestone's acceptance check (PRO-MS-1-C1) with its current result as
// `status`. The issue fields mean what they do in `IssueRow`, except that
// `blocked_by` gives each blocker's status too. `detail` is the rest of the
// item's line: a plan's next step, who changed an issue, how long it's idle.
// `text` is the conventions page's own text.
#[derive(Debug, Clone, Default, Serialize, JsonSchema)]
#[schemars(inline)]
pub(crate) struct BriefingItem {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) identifier: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) priority: Option<String>,
    #[serde(skip_serializing_if = "absent")]
    pub(crate) assignees: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) claimed_by: Option<String>,
    #[serde(skip_serializing_if = "absent")]
    pub(crate) waits: Vec<String>,
    #[serde(skip_serializing_if = "absent")]
    pub(crate) blocked_by: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) url: Option<String>,
}

/// A JSON Schema check for the keywords these output schemas use (`type`,
/// `properties`, `additionalProperties`, `required`, `items`). Any other
/// keyword fails the check
/// rather than being skipped, so a schema that grows one (a `$ref`, an
/// `anyOf`) cannot pass untested.
#[cfg(test)]
pub(crate) fn validate(schema: &serde_json::Value, value: &serde_json::Value, path: &str) {
    use serde_json::Value;
    let schema = schema.as_object().expect("a schema is an object");
    for keyword in schema.keys() {
        assert!(
            matches!(
                keyword.as_str(),
                "type" | "properties" | "additionalProperties" | "required" | "items"
            ),
            "{path}: the test validator does not know schema keyword '{keyword}'"
        );
    }
    if let Some(expected) = schema.get("type").and_then(Value::as_str) {
        let matches = match expected {
            "object" => value.is_object(),
            "array" => value.is_array(),
            "string" => value.is_string(),
            "integer" => value.is_i64() || value.is_u64(),
            "number" => value.is_number(),
            "boolean" => value.is_boolean(),
            other => panic!("{path}: unknown type '{other}'"),
        };
        assert!(matches, "{path}: expected {expected}, got {value}");
    }
    if let Some(object) = value.as_object() {
        let properties = schema.get("properties").and_then(Value::as_object);
        if let Some(required) = schema.get("required").and_then(Value::as_array) {
            for name in required {
                let name = name.as_str().expect("required names are strings");
                assert!(
                    object.contains_key(name),
                    "{path}: missing required '{name}' in {value}"
                );
            }
        }
        for (name, field) in object {
            match properties
                .and_then(|properties| properties.get(name))
                .or_else(|| schema.get("additionalProperties"))
            {
                Some(field_schema) => validate(field_schema, field, &format!("{path}.{name}")),
                // Stricter than JSON Schema, which allows undeclared fields:
                // a field the schema does not name means the two drifted.
                None => panic!("{path}: '{name}' is not declared in the schema"),
            }
        }
    }
    if let (Some(items), Some(array)) = (schema.get("items"), value.as_array()) {
        for (index, item) in array.iter().enumerate() {
            validate(items, item, &format!("{path}[{index}]"));
        }
    }
}
