//! LIF-682: `get_briefing`, `list_issues`, `search` and `list_resources`
//! answer twice, as text and as a structured result, and a client may give the
//! agent only one of them (Claude Code the structured one, Codex the text). So
//! both must tell the same facts.
//!
//! One project holds every fact these tools can show. For each reply, every
//! word of the text has to be in the structured result too, apart from
//! [`CHROME`]. A fact added to a line alone fails here without anyone having
//! to remember this file.

use std::collections::BTreeSet;

use super::tests::setup_membership_mcp;
use super::*;
use rmcp::handler::server::wrapper::Parameters;
use serde_json::{Value, json};

/// Words of headings, labels and separators. The structured result says these
/// with its field names, section keys and links.
const CHROME: &[&str] = &[
    // Around the rows.
    "active",
    "all",
    "at",
    "briefing",
    "by",
    "conventions",
    "every",
    "human",
    "issue",
    "issues",
    "last",
    "later",
    "like",
    "links",
    "list_issues",
    "look",
    "mem",
    "mem-1",
    "needs",
    "labels",
    "modules",
    "folders",
    "features",
    "milestones",
    "more",
    "not",
    "other",
    "plans",
    "project",
    "queue",
    "results",
    "resume",
    "since",
    "use",
    "utc",
    "with",
    "filtering",
    "for",
    "yet",
    "blocked",
    "due",
    "to",
    "check",
    "available",
    "pick",
    "up",
    "priority",
    "workable",
    "available",
    "call",
    "again",
    "offset",
    "overview",
    // On a row.
    "attachment",
    "blocked_by",
    "blocks",
    "checklist",
    "claimed",
    "closed",
    "comment",
    "duplicated_by",
    "duplicates",
    "folder",
    "module",
    "moved",
    "new",
    "on",
    "page",
    "pages",
    "plan",
    "projects",
    "unassigned",
    "updated",
    "this",
    "s",
    "turned",
    "off",
    // `list_issues` gives a wait as a token, the structured row as a sentence.
    "waiting_on",
    "waiting_until",
    "due_since",
    "overdue_since",
];

fn words(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !(c.is_alphanumeric() || "_-.@#".contains(c)))
        .map(|word| {
            word.trim_matches(|c: char| !(c.is_alphanumeric()))
                .to_lowercase()
        })
        .filter(|word| !word.is_empty())
        .collect()
}

/// The words of every string and number in `value`, of its field names, and
/// how many items each list has.
fn told(value: &Value) -> BTreeSet<String> {
    match value {
        Value::Object(fields) => fields
            .iter()
            .flat_map(|(name, field)| words(name).into_iter().chain(told(field)))
            .collect(),
        Value::Array(items) => items
            .iter()
            .flat_map(told)
            .chain([items.len().to_string()])
            .collect(),
        Value::String(text) => words(text),
        other => words(&other.to_string()),
    }
}

/// What the text says and the structured result doesn't.
fn untold(text: &str, structured: &Value) -> Vec<String> {
    let told = told(structured);
    words(text)
        .into_iter()
        .filter(|word| !told.contains(word) && !CHROME.contains(&word.as_str()))
        .collect()
}

fn checked(m: &LificMcp, tool: &str, reply: StructuredReply) -> (String, Value) {
    assert!(!reply.text.starts_with("Error"), "{tool}: {}", reply.text);
    let structured = reply.structured.expect("a structured result");
    outputs::validate(&m.tool_output_schema(tool).unwrap(), &structured, tool);
    let untold = untold(&reply.text, &structured);
    assert!(
        untold.is_empty(),
        "{tool} says {untold:?} only in its text:\n{}\n{structured:#}",
        reply.text
    );
    (reply.text, structured)
}

fn as_linked<T>(user: &models::AuthUser, f: impl FnOnce() -> T) -> T {
    let links = crate::links::IssueLinkContext::parse("https://tracker.example").unwrap();
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(crate::mcp::with_request_context(
            Some(user.clone()),
            Some(links),
            || async { f() },
        ))
}

macro_rules! call {
    ($m:expr, $tool:ident, $arguments:tt) => {
        $m.$tool(Parameters(
            serde_json::from_value(json!($arguments)).expect("valid arguments"),
        ))
    };
}

macro_rules! done {
    ($m:expr, $tool:ident, $arguments:tt) => {{
        let reply = call!($m, $tool, $arguments);
        assert!(!reply.starts_with("Error"), "{reply}");
        reply
    }};
}

fn row<'a>(rows: &'a Value, identifier: &str) -> &'a Value {
    rows.as_array()
        .unwrap()
        .iter()
        .find(|row| row["identifier"] == identifier)
        .unwrap_or_else(|| panic!("no {identifier} in {rows:#}"))
}

fn section<'a>(briefing: &'a Value, key: &str) -> &'a Value {
    briefing["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|section| section["section"] == key)
        .unwrap_or_else(|| panic!("no {key} section in {briefing:#}"))
}

const RULES: &str = "Name the module in every title.\n\n## Closing\nQuote the failing test.";

/// Every fact the four tools can print, in project MEM.
fn seed(m: &LificMcp, rival: &LificMcp, lead: &str, today: chrono::NaiveDate) {
    let day = |days: i64| (today + chrono::Duration::days(days)).to_string();
    done!(m, manage_resource, {"resource_type": "project", "action": "update", "project": "MEM",
        "description": "Takes card payments."});
    done!(m, manage_resource, {"resource_type": "module", "action": "create", "project": "MEM",
        "name": "Billing", "description": "Money in and out."});
    done!(m, manage_resource, {"resource_type": "module", "action": "create", "project": "MEM",
        "name": "Archive"});
    done!(m, manage_resource, {"resource_type": "label", "action": "create", "project": "MEM",
        "name": "regression", "color": "#EF4444"});
    done!(m, manage_resource, {"resource_type": "folder", "action": "create", "project": "MEM",
        "name": "Runbooks"});
    done!(m, create_page, {"project": "MEM", "title": "House rules", "content": RULES,
        "conventions": true});

    // MEM-1 to MEM-4: held by another agent, waiting, blocked, and a blocker.
    done!(m, create_issue, {"project": "MEM", "title": "Claimed elsewhere", "status": "active",
        "priority": "high", "module": "Billing", "labels": ["regression"],
        "target_date": "2031-02-03", "description": "- [x] one\n- [ ] two\n- [ ] three"});
    done!(rival, update_issue, {"identifier": "MEM-1", "claim": true});
    done!(m, create_issue, {"project": "MEM", "title": "Paused twice", "status": "todo"});
    done!(m, link_issues, {"target": "MEM-2", "relation_type": "blocks", "user": lead,
        "note": "sign the contract"});
    done!(m, link_issues, {"target": "MEM-2", "relation_type": "blocks", "from": day(5),
        "until": day(6), "note": "bank holiday"});
    done!(m, create_issue, {"project": "MEM", "title": "Held up", "status": "todo"});
    done!(m, create_issue, {"project": "MEM", "title": "Write the ledger", "status": "todo",
        "priority": "urgent", "blocks": ["MEM-3"]});
    // MEM-5 to MEM-9: for people, due to check, overdue, a duplicate, idle.
    done!(m, create_issue, {"project": "MEM", "title": "Call the bank", "status": "todo",
        "assignees": ["human"], "target_date": "2031-04-05"});
    done!(m, create_issue, {"project": "MEM", "title": "call the  bank", "status": "backlog",
        "assignees": [lead]});
    done!(m, create_issue, {"project": "MEM", "title": "Ask again", "status": "todo"});
    done!(m, link_issues, {"target": "MEM-7", "relation_type": "blocks", "from": day(-1),
        "until": day(3), "note": "reply expected"});
    done!(m, create_issue, {"project": "MEM", "title": "Asked long ago", "status": "todo"});
    done!(m, link_issues, {"target": "MEM-8", "relation_type": "blocks", "from": day(-9),
        "until": day(-7), "note": "no answer"});
    done!(m, create_issue, {"project": "MEM", "title": "Forgotten", "status": "active"});
    done!(m, link_issues, {"source": "MEM-9", "target": "MEM-4", "relation_type": "duplicate"});

    done!(m, create_page, {"project": "MEM", "title": "Refund runbook", "status": "active",
        "content": "Reverse the settlement by hand.", "folder": "Runbooks",
        "labels": ["regression"]});
    done!(m, update_page, {"identifier": "MEM-DOC-2", "pinned": true});
    done!(m, create_plan, {"project": "MEM", "title": "Ship refunds", "anchor_issue": "MEM-1",
        "steps": [{"title": "Prepare", "done": true}, {"title": "Settle", "issue": "MEM-4"}]});
    done!(m, create_plan, {"project": "MEM", "title": "Old idea"});
    done!(m, manage_feature, {"action": "create", "project": "MEM", "title": "Refunds",
        "module": "Billing", "emoji": "💸", "issues": ["MEM-1"], "plans": ["MEM-PLAN-1"]});
    done!(m, manage_milestone, {"action": "create", "project": "MEM", "title": "Pilot",
        "target_date": "2031-06-07", "issues": ["MEM-3", "MEM-4"], "plans": ["MEM-PLAN-1"]});
    done!(m, manage_milestone, {"action": "add_check", "identifier": "MEM-MS-1",
        "title": "Replay a refund"});
    done!(m, manage_milestone, {"action": "add_check", "identifier": "MEM-MS-1",
        "title": "Ask support"});
    done!(m, manage_milestone, {"action": "activate", "identifier": "MEM-MS-1"});
    done!(m, manage_milestone, {"action": "add", "identifier": "MEM-MS-1", "issues": ["MEM-2"]});
    done!(m, manage_milestone, {"action": "record", "identifier": "MEM-MS-1", "check": "C1",
        "result": "failed", "note": "credited twice", "url": "https://ci.example/run/7"});
    // A plan nobody has touched for a long time.
    m.write(|conn| {
        conn.execute_batch(
            "UPDATE plans SET created_at = '2020-01-02 00:00:00', updated_at = '2020-01-02 00:00:00'
              WHERE title = 'Old idea';",
        )?;
        Ok(())
    })
    .unwrap();
}

#[test]
fn the_structured_half_tells_every_fact_of_the_text() {
    let (m, _admin, lead, _maintainer, _viewer, _outsider, _project, _guard) =
        setup_membership_mcp();
    let files = tempfile::tempdir().unwrap();
    let m = m.with_attachment_store(crate::storage::AttachmentStore::new(
        files.path().to_path_buf(),
    ));
    let rival = LificMcp::new((*m.db).clone());
    let today = Utc::now().date_naive();
    let name = lead.username.as_str();

    as_linked(&lead, || {
        // The cursor is set before anything exists, so all of it is news.
        let first = call!(m, get_briefing, {"project": "MEM", "since": "last"});
        let (_, first) = checked(&m, "get_briefing", first);
        assert!(
            first["note"]
                .as_str()
                .unwrap()
                .contains("No earlier briefing"),
            "{first}"
        );
        seed(&m, &rival, name, today);

        // ── list_issues ──
        let every = call!(m, list_issues, {"project": "MEM"});
        let (_, listed) = checked(&m, "list_issues", every);
        let issues = &listed["issues"];
        let claimed = row(issues, "MEM-1");
        let holder = claimed["claimed_by"].as_str().unwrap();
        assert!(
            holder.starts_with(&format!("@{name} (worker ")) && holder.ends_with(" UTC"),
            "{holder}"
        );
        assert_eq!(claimed["module"], "Billing");
        assert_eq!(claimed["labels"], json!(["regression"]));
        assert_eq!(claimed["due"], "2031-02-03");
        assert_eq!(claimed["checklist"], "1/3");
        let waits = row(issues, "MEM-2")["waits"].to_string();
        assert!(
            waits.contains(&format!("Waiting on @{name} (sign the contract)"))
                && waits.contains("(bank holiday)"),
            "{waits}"
        );
        assert_eq!(row(issues, "MEM-5")["assignees"], json!(["human"]));
        assert_eq!(row(issues, "MEM-6")["assignees"], json!([name]));
        assert_eq!(
            listed["links"],
            json!({"issue": "https://tracker.example/{project}/issues/{identifier}"})
        );
        // Nothing about an issue: nothing in its row.
        assert_eq!(
            row(issues, "MEM-7")["waits"].as_array().unwrap().len(),
            1,
            "{issues}"
        );
        assert!(row(issues, "MEM-7").get("claimed_by").is_none());
        // Relations are on the rows of a `blocked` list.
        let held = call!(m, list_issues, {"project": "MEM", "blocked": true});
        let (text, held) = checked(&m, "list_issues", held);
        assert!(text.contains("Held up blocked_by:MEM-4"), "{text}");
        assert_eq!(
            row(&held["issues"], "MEM-3")["blocked_by"],
            json!(["MEM-4"])
        );
        let mine = call!(m, list_issues, {"members": ["me"], "limit": 2});
        let (_, mine) = checked(&m, "list_issues", mine);
        assert_eq!(mine["note"], "Your roles: MEM lead");
        assert_eq!(mine["next_offset"], 2);
        let none = call!(m, list_issues, {"project": "MEM", "status": "cancelled"});
        checked(&m, "list_issues", none);

        // ── search ──
        done!(m, add_comment, {"identifier": "MEM-4", "content": "The settlement needs a stamp."});
        done!(m, add_comment, {"identifier": "MEM-DOC-2", "content": "Settlement moved to noon."});
        done!(m, upload_attachment, {"filename": "settlement.txt", "entity": "MEM-4",
            "content_base64": "c2V0dGxlbWVudCBmaWd1cmVz"});
        let found = call!(m, search, {"query": "settlement"});
        let (_, found) = checked(&m, "search", found);
        for (kind, snippet) in [
            ("page", "Reverse the **settlement** by hand."),
            ("comment", "needs a stamp"),
            ("attachment", "settlement"),
        ] {
            let hits = found["results"].as_array().unwrap();
            assert!(
                hits.iter()
                    .any(|hit| hit["type"] == kind
                        && hit["snippet"].as_str().unwrap().contains(snippet)),
                "{kind}: {found:#}"
            );
        }
        let partial = call!(m, search, {"query": "ledger unicorn"});
        let (_, partial) = checked(&m, "search", partial);
        assert!(
            partial["note"]
                .as_str()
                .unwrap()
                .contains("partial matches")
        );
        checked(&m, "search", call!(m, search, {"query": "unicorn"}));

        // ── list_resources ──
        for kind in [
            "project",
            "module",
            "label",
            "folder",
            "page",
            "issue",
            "plan",
            "feature",
            "milestone",
        ] {
            let (_, listed) = checked(
                &m,
                "list_resources",
                call!(m, list_resources, {"resource_type": kind, "project": "MEM"}),
            );
            assert!(!listed["items"].as_array().unwrap().is_empty(), "{kind}");
        }
        let projects = call!(m, list_resources, {"resource_type": "project",
            "show_members": ["lead"], "verbose": true});
        let (_, projects) = checked(&m, "list_resources", projects);
        let listed = row(&projects["items"], "MEM");
        assert_eq!(listed["description"], "Takes card payments.");
        let detail = listed["detail"].as_str().unwrap();
        assert!(
            detail.contains("workable")
                && detail.contains("6 todo")
                && detail.contains("you: lead"),
            "{detail}"
        );
        done!(m, manage_resource, {"resource_type": "folder", "action": "create", "project": "MEM",
            "name": "Unused"});

        // ── get_briefing ──
        done!(m, update_issue, {"identifier": "MEM-9", "status": "backlog"});
        done!(m, update_issue, {"identifier": "MEM-9", "status": "active"});
        m.write(|conn| {
            conn.execute_batch(
                "UPDATE issues SET updated_at = '2020-01-02 00:00:00', seq = seq + 1000000
                  WHERE title = 'Forgotten'",
            )?;
            Ok(())
        })
        .unwrap();
        done!(m, create_issue, {"project": "MEM", "title": "Shipped", "status": "todo"});
        done!(m, update_issue, {"identifier": "MEM-10", "status": "done"});
        let since = call!(m, get_briefing, {"project": "MEM", "since": "last"});
        let (text, briefing) = checked(&m, "get_briefing", since);

        // The conventions, cut and nested as the text has them.
        let rules = section(&briefing, "conventions")["items"][0]["text"]
            .as_str()
            .unwrap();
        assert_eq!(rules, RULES.replace("## Closing", "### Closing"));
        assert!(text.contains(rules), "{text}");
        let changes = section(&briefing, "changes");
        let summary = changes["note"].as_str().unwrap();
        assert!(
            summary.starts_with("Since your last briefing (") && summary.contains("closed 1"),
            "{summary}"
        );
        assert_eq!(
            row(&changes["items"], "MEM-10")["detail"],
            format!("closed by @{name}")
        );
        assert_eq!(
            row(&section(&briefing, "plans")["items"], "MEM-PLAN-1")["detail"]
                .as_str()
                .unwrap()
                .split(" #")
                .next(),
            Some("1/2 done, next:")
        );
        let active = row(&section(&briefing, "active")["items"], "MEM-1");
        assert_eq!(active["claimed_by"], holder);
        assert_eq!(active["priority"], "high");
        assert!(
            active["detail"]
                .as_str()
                .unwrap()
                .contains("feature MEM-FEAT-1")
        );
        let blocked = &section(&briefing, "blocked")["items"];
        assert_eq!(row(blocked, "MEM-3")["blocked_by"], json!(["MEM-4 (todo)"]));
        assert!(
            row(blocked, "MEM-2")["waits"]
                .to_string()
                .contains("(sign the contract)")
        );
        assert!(
            row(&section(&briefing, "due")["items"], "MEM-8")["waits"]
                .to_string()
                .contains("(no answer)")
        );
        assert_eq!(
            row(&section(&briefing, "human_queue")["items"], "MEM-5")["assignees"],
            json!(["human"])
        );
        for key in [
            "milestones",
            "available",
            "workable",
            "pages",
            "stale",
            "triage",
        ] {
            section(&briefing, key);
        }
        // Issues take the one link pattern, everything else has its URL.
        for section in briefing["sections"].as_array().unwrap() {
            for item in section["items"].as_array().unwrap() {
                assert_eq!(
                    item.get("url").is_none(),
                    item.get("kind").is_none()
                        || (item["kind"] == "comment"
                            && !item["identifier"].as_str().unwrap().contains("-DOC-")),
                    "{item}"
                );
            }
        }
        let named = call!(m, get_briefing, {"project": "MEM", "since": "last",
            "pages": ["MEM-DOC-2", "MEM-DOC-404"]});
        let (_, named) = checked(&m, "get_briefing", named);
        assert!(
            named["note"]
                .as_str()
                .unwrap()
                .starts_with("No changes since")
        );
    });
}

/// The comparison above has to notice a fact that only the text tells.
#[test]
fn a_fact_missing_from_the_structured_half_is_noticed() {
    let text = "1 issues:\n- MEM-1 | todo | none | Title | claimed by @ada until 09:30 UTC";
    let row =
        json!({"identifier": "MEM-1", "title": "Title", "status": "todo", "priority": "none"});
    assert_eq!(
        untold(text, &json!({"issues": [row]})),
        ["09", "30", "ada", "until"]
    );
    let mut full = row;
    full["claimed_by"] = json!("@ada until 09:30 UTC");
    assert!(untold(text, &json!({"issues": [full]})).is_empty());
}
