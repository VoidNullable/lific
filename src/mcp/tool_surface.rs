//! The tool surface version advertised in `initialize` (LIF-521).
//!
//! Wrappers and agents that pin against Lific's tools read
//! `capabilities.experimental["dev.lific/toolSurface"]` instead of diffing
//! `tools/list`. It sits in capabilities rather than the instructions because
//! clients do not hand capabilities to the model, so it costs no context.
//!
//! The version is bumped by hand whenever any tool definition changes: a name,
//! description, schema, annotation or anything else `tools/list` returns. The
//! fingerprint is the SHA-256 of the canonical `tools/list` (see
//! [`fingerprint`]), and a test fails until both constants match the live
//! surface. Neither depends on the session: a repository binding changes the
//! instructions, never the tools.

use rmcp::model::{ExperimentalCapabilities, JsonObject};
use serde_json::Value;

/// Bump by one whenever [`TOOL_SURFACE_FINGERPRINT`] changes.
pub(crate) const TOOL_SURFACE_VERSION: u64 = 10;
/// SHA-256 of the canonical `tools/list`; see [`fingerprint`].
pub(crate) const TOOL_SURFACE_FINGERPRINT: &str =
    "sha256:1a857f656675e66e253200aeb2721c6c24e0ae9bcc523462f6184d97a0223ecc";
/// Every released surface, oldest first. Append one entry per bump, so a
/// fingerprint cannot change in place without the version moving too.
#[cfg(test)]
const TOOL_SURFACE_HISTORY: &[(u64, &str)] = &[
    (
        1,
        "sha256:62b52d20ff04978c6d0d3eb16e704fb80616232d81081ffbd6ce99e79cb14127",
    ),
    // Features and milestones: get_feature, manage_feature, get_milestone
    // and manage_milestone, plus both types in list_resources and delete.
    (
        2,
        "sha256:7c5c323168909be92645abb7ba2444eb4fe7fa0c0fa2156584fb9ced9b940812",
    ),
    // manage_feature accepts an optional emoji or Lucide icon.
    (
        3,
        "sha256:46a3cced911435822c5a1f39f7d1434f5c8de519d6b19d4e5bc594b2abbec157",
    ),
    // get_briefing names available work, and its issue items carry assignees.
    (
        4,
        "sha256:4cf91a66eb279cdf8d0a3c49afded84f27efe0740d99ebd33db8d27e0052cb6b",
    ),
    // Shorter tool and parameter descriptions, same inputs and outputs.
    (
        5,
        "sha256:e6b64d60fc6b7529f0582dfac4ee2ff04058a9f40e491cbbcaebea7d8357c4a5",
    ),
    // Issue and page updates take exact edits. Full body writes on those
    // records and comments require overwrite=true plus expected_seq. Shorter
    // definitions, without keywords that only state a default. A batch in
    // create_issue declares its fields. Structured results tell every fact of
    // the text.
    (
        6,
        "sha256:1138ad7f4672c0ac3d6d4dc6d53b846ae9c9bf63c8949d006f14b2a314e94d15",
    ),
    // list_comments takes `since`, and a project as well as an issue or page.
    (
        7,
        "sha256:38f944a1084294f57ed40c79cb674c205e97f844ac27fd823ead731d0355f9ef",
    ),
    // get_activity resumes with after_id and filters a project by actor.
    (
        8,
        "sha256:66d77c255760671d2e39c6cf4f8106b9da020dcc45ac9af7becbc0430f847c69",
    ),
    // upload_attachment says that a server may be configured with another size.
    (
        9,
        "sha256:b035c85deb1c520e706095edcca3f3570df1b0c97082969c61dcfa84fd0dc43c",
    ),
    // Added `upload_icon` tool for custom picture icons and noted
    // `image:<hash>` in `manage_resource` and `manage_feature` `emoji` fields.
    (
        10,
        "sha256:1a857f656675e66e253200aeb2721c6c24e0ae9bcc523462f6184d97a0223ecc",
    ),
];

/// The experimental capability key. Reverse-DNS, like the multi-instance
/// proxy's `dev.lific/instance` provenance key.
pub(crate) const TOOL_SURFACE_CAPABILITY: &str = "dev.lific/toolSurface";

/// `{"dev.lific/toolSurface": {"version": N, "fingerprint": "sha256:..."}}`.
pub(crate) fn experimental_capabilities() -> ExperimentalCapabilities {
    let mut surface = JsonObject::new();
    surface.insert("version".to_owned(), Value::from(TOOL_SURFACE_VERSION));
    surface.insert(
        "fingerprint".to_owned(),
        Value::from(TOOL_SURFACE_FINGERPRINT),
    );
    ExperimentalCapabilities::from([(TOOL_SURFACE_CAPABILITY.to_owned(), surface)])
}

/// `sha256:<hex>` of the tools sorted by name, each serialized as canonical
/// JSON: object keys sorted at every depth, no whitespace, serde_json's string
/// escaping and number formatting, joined into one JSON array.
#[cfg(test)]
pub(crate) fn fingerprint(tools: &[Value]) -> String {
    use sha2::{Digest, Sha256};

    let mut sorted: Vec<&Value> = tools.iter().collect();
    sorted.sort_by(|a, b| {
        let name = |tool: &Value| tool["name"].as_str().unwrap_or_default().to_owned();
        name(a).cmp(&name(b))
    });
    let mut canonical = String::from("[");
    for (index, tool) in sorted.into_iter().enumerate() {
        if index > 0 {
            canonical.push(',');
        }
        write_canonical(tool, &mut canonical);
    }
    canonical.push(']');
    format!("sha256:{:x}", Sha256::digest(canonical.as_bytes()))
}

/// Sorts keys explicitly instead of trusting `serde_json::Map`'s order, which
/// becomes insertion order if any crate in the build enables `preserve_order`.
#[cfg(test)]
fn write_canonical(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (index, key) in keys.into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&Value::from(key.as_str()).to_string());
                out.push(':');
                write_canonical(&map[key], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_canonical(item, out);
            }
            out.push(']');
        }
        scalar => out.push_str(&scalar.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rmcp::ServerHandler;

    fn live_tools(mcp: &crate::mcp::LificMcp) -> Vec<Value> {
        mcp.list_tool_names()
            .iter()
            .map(|name| serde_json::to_value(mcp.get_tool(name).unwrap()).unwrap())
            .collect()
    }

    /// The check that makes the version mean something: any change to any
    /// tool definition fails here until both constants move together.
    #[test]
    fn the_committed_fingerprint_matches_the_live_tool_surface() {
        let mcp = crate::mcp::LificMcp::new(crate::db::open_memory().unwrap());
        let tools = live_tools(&mcp);
        assert!(tools.len() > 20, "the real surface, not a stub");
        let live = fingerprint(&tools);
        assert_eq!(
            live, TOOL_SURFACE_FINGERPRINT,
            "tool surface changed: bump TOOL_SURFACE_VERSION and update \
             TOOL_SURFACE_FINGERPRINT to {live}, then append both to TOOL_SURFACE_HISTORY \
             (src/mcp/tool_surface.rs)"
        );
    }

    /// The test above catches a stale fingerprint, bumped version or not.
    /// This one catches the reverse: a new fingerprint under an old version.
    #[test]
    fn every_new_fingerprint_gets_its_own_version() {
        let (version, fingerprint) = *TOOL_SURFACE_HISTORY.last().unwrap();
        assert_eq!(
            (TOOL_SURFACE_VERSION, TOOL_SURFACE_FINGERPRINT),
            (version, fingerprint),
            "append ({TOOL_SURFACE_VERSION}, \"{TOOL_SURFACE_FINGERPRINT}\") to \
             TOOL_SURFACE_HISTORY; a changed fingerprint needs a bumped TOOL_SURFACE_VERSION"
        );
        for (index, (version, _)) in TOOL_SURFACE_HISTORY.iter().enumerate() {
            assert_eq!(
                *version,
                index as u64 + 1,
                "TOOL_SURFACE_HISTORY versions count up by one from 1"
            );
        }
        for (index, (_, fingerprint)) in TOOL_SURFACE_HISTORY.iter().enumerate() {
            assert!(
                !TOOL_SURFACE_HISTORY[..index]
                    .iter()
                    .any(|(_, earlier)| earlier == fingerprint),
                "a fingerprint appears twice in TOOL_SURFACE_HISTORY"
            );
        }
    }

    #[test]
    fn the_fingerprint_ignores_tool_order_and_key_order() {
        let a = serde_json::json!({ "name": "a", "description": "x", "inputSchema": { "type": "object" } });
        let b = serde_json::json!({ "inputSchema": { "type": "object" }, "name": "b" });
        let mut reordered = serde_json::Map::new();
        reordered.insert("inputSchema".into(), a["inputSchema"].clone());
        reordered.insert("description".into(), a["description"].clone());
        reordered.insert("name".into(), a["name"].clone());
        assert_eq!(
            fingerprint(&[a.clone(), b.clone()]),
            fingerprint(&[b.clone(), Value::Object(reordered)])
        );
        let mut changed = a.clone();
        changed["description"] = Value::from("y");
        assert_ne!(fingerprint(&[a, b.clone()]), fingerprint(&[changed, b]));
    }

    #[test]
    fn get_info_advertises_the_surface_in_experimental_capabilities() {
        let mcp = crate::mcp::LificMcp::new(crate::db::open_memory().unwrap());
        let info = serde_json::to_value(mcp.get_info()).unwrap();
        assert_eq!(
            info["capabilities"]["experimental"][TOOL_SURFACE_CAPABILITY],
            serde_json::json!({
                "version": TOOL_SURFACE_VERSION,
                "fingerprint": TOOL_SURFACE_FINGERPRINT,
            })
        );
        assert!(
            !info["instructions"]
                .as_str()
                .unwrap()
                .contains("toolSurface"),
            "the version costs no context: it stays out of the instructions"
        );
    }

    #[test]
    fn a_bound_session_advertises_the_same_surface() {
        let pool = crate::db::open_memory().unwrap();
        let unbound = crate::mcp::LificMcp::new(pool.clone());
        let bound = crate::mcp::LificMcp::new(pool).with_bound_project(Some("LIF".into()));
        assert_eq!(
            unbound.get_info().capabilities.experimental,
            bound.get_info().capabilities.experimental
        );
        assert_eq!(
            fingerprint(&live_tools(&unbound)),
            fingerprint(&live_tools(&bound))
        );
    }
}
