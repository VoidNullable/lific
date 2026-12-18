//! `lific tool`: call any MCP tool from the command line.
//!
//! The CLI's own commands cover the common cases; this covers the rest, so a
//! script or an agent working in a shell can do everything an MCP client can.
//! There is no second implementation of any tool: every call is an MCP
//! session over an in-process pipe, served by the same stdio server
//! `lific mcp` runs (the local database) or by the same proxy
//! `lific mcp --remote` runs (`--backend http`). Authorization, repository
//! binding, argument checks and the tools' answers are therefore exactly
//! what an MCP client gets.
//!
//! The output is the tool's own text, not JSON, even when stdout is piped:
//! that text is what MCP agents read, and it is several times shorter than the
//! records behind it. `--json` prints the whole MCP result instead.

use std::error::Error;
use std::io::Write;
use std::path::Path;

use serde_json::{Map, Value, json};
use tokio::io::{
    AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, Lines, ReadHalf, WriteHalf,
};

use super::ToolAction;

/// The protocol revision `lific tool` speaks, for structured results. A
/// local server answers `get_attachment` with a resource link for it, which
/// [`inline_resource_links`] reads.
const PROTOCOL_VERSION: &str = "2025-06-18";

/// The client end of an in-process MCP session.
pub struct Session {
    input: WriteHalf<DuplexStream>,
    output: Lines<BufReader<ReadHalf<DuplexStream>>>,
    next_id: i64,
}

/// A connected session, and the two ends to hand to the server or the proxy
/// that answers it: what it reads, and where it writes.
pub fn pipe() -> (Session, ReadHalf<DuplexStream>, WriteHalf<DuplexStream>) {
    let (client, server) = tokio::io::duplex(1 << 16);
    let (reader, input) = tokio::io::split(client);
    let session = Session {
        input,
        output: BufReader::new(reader).lines(),
        next_id: 0,
    };
    let (server_reader, server_writer) = tokio::io::split(server);
    (session, server_reader, server_writer)
}

/// Refuse a message the other end would not read. The local server skips,
/// without a word, a line over its length limit and a line it cannot parse,
/// and a request that is never read is never answered. Only one thing makes
/// JSON this process wrote unreadable: nesting deeper than the parser goes.
fn sendable(line: &str) -> Result<(), String> {
    let limit = rmcp::transport::async_rw::DEFAULT_MAX_LINE_LENGTH;
    if line.len() > limit {
        return Err(format!(
            "the call is too large for one MCP message: {} MiB, and the limit is {} MiB",
            line.len().div_ceil(1 << 20),
            limit >> 20
        ));
    }
    serde_json::from_str::<Value>(line)
        .map(drop)
        .map_err(|error| {
            format!(
                "the arguments are nested too deeply: an MCP request has room for 125 levels of \
                 JSON in them ({error})"
            )
        })
}

impl Session {
    async fn send(&mut self, message: &Value) -> Result<(), Box<dyn Error>> {
        let line = format!("{message}\n");
        sendable(&line)?;
        self.input
            .write_all(line.as_bytes())
            .await
            .map_err(|error| format!("the MCP session stopped: {error}"))?;
        Ok(())
    }

    /// Send one request and return its `result`, or its JSON-RPC error as an
    /// error.
    ///
    /// One request is open at a time, so the first line that is not a
    /// message of the server's own (a notification, or a request to the
    /// client) is its answer. An error counts whatever its id: the other end
    /// answers a request it could not read with an error that has none.
    /// Anything else is an error too, so a run never waits for an answer
    /// that is not coming.
    async fn request(&mut self, method: &str, params: Value) -> Result<Value, Box<dyn Error>> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await?;
        loop {
            let line = self
                .output
                .next_line()
                .await?
                .ok_or("the MCP session closed without answering")?;
            if line.trim().is_empty() {
                continue;
            }
            let unexpected = || {
                format!(
                    "the MCP session answered {method} with something else: {}",
                    super::mcp_proxy::tidy(&line)
                )
            };
            let mut message: Value = serde_json::from_str(&line).map_err(|_| unexpected())?;
            if message.get("method").is_some() {
                continue;
            }
            if let Some(error) = message.get("error") {
                let text = error
                    .get("message")
                    .and_then(Value::as_str)
                    .map_or_else(|| error.to_string(), str::to_owned);
                return Err(text.into());
            }
            if message.get("id") != Some(&json!(id)) {
                return Err(unexpected().into());
            }
            return match message.get_mut("result") {
                Some(result) => Ok(result.take()),
                None => Err(unexpected().into()),
            };
        }
    }

    async fn initialize(&mut self) -> Result<(), Box<dyn Error>> {
        self.request(
            "initialize",
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": {"name": "lific-tool", "version": env!("CARGO_PKG_VERSION")}
            }),
        )
        .await?;
        self.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await
    }

    /// End the session, so the server on the other end stops.
    pub async fn close(mut self) {
        let _ = self.input.shutdown().await;
    }
}

/// Run `action` over `session`, writing its answer to `out` (a tool error to
/// `err`, unless `json_output`). Returns whether the tool reported an error,
/// which the caller turns into exit status 1.
pub async fn run(
    action: &ToolAction,
    json_output: bool,
    session: &mut Session,
    out: &mut (dyn Write + Send),
    err: &mut (dyn Write + Send),
) -> Result<bool, Box<dyn Error>> {
    // Before the session starts, so bad JSON is reported as such even when
    // the server is unreachable, and `--args-file -` reads stdin up front.
    let mut call_arguments = match action {
        ToolAction::Call {
            args, args_file, ..
        } => base_arguments(args.as_deref(), args_file.as_deref())?,
        _ => Map::new(),
    };
    session.initialize().await?;
    let listed = session.request("tools/list", json!({})).await?;
    let tools = listed
        .get("tools")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    match action {
        ToolAction::List => {
            if json_output {
                writeln!(out, "{}", serde_json::to_string_pretty(&tools)?)?;
            } else {
                write!(out, "{}", render_list(&tools))?;
            }
            Ok(false)
        }
        ToolAction::Describe { name } => {
            let tool = find_tool(&tools, name)?;
            if json_output {
                writeln!(out, "{}", serde_json::to_string_pretty(tool)?)?;
            } else {
                write!(out, "{}", render_description(tool))?;
            }
            Ok(false)
        }
        ToolAction::Call {
            name, arguments, ..
        } => {
            let tool = find_tool(&tools, name)?;
            let schema = tool.get("inputSchema").unwrap_or(&Value::Null);
            for pair in arguments {
                let (key, value) = typed_pair(pair, schema)?;
                call_arguments.insert(key, value);
            }
            let mut result = session
                .request(
                    "tools/call",
                    json!({"name": name, "arguments": call_arguments}),
                )
                .await?;
            if let Err(error) = inline_resource_links(session, &mut result).await {
                result = json!({
                    "content": [{"type": "text", "text": format!("Error: {error}")}],
                    "isError": true
                });
            }
            let failed = result.get("isError").and_then(Value::as_bool) == Some(true);
            if json_output {
                writeln!(out, "{}", serde_json::to_string_pretty(&result)?)?;
            } else if failed {
                writeln!(err, "{}", render_content(&result))?;
            } else {
                writeln!(out, "{}", render_content(&result))?;
            }
            Ok(failed)
        }
    }
}

/// Replace each resource link in `result` with the resource it names. A
/// local `get_attachment` links to the file rather than embedding it, and a
/// terminal cannot follow the link; over HTTP the server already embeds it.
/// A link that cannot be read is the error the caller turns the result into,
/// as the tool itself fails over HTTP when it cannot read the file.
async fn inline_resource_links(session: &mut Session, result: &mut Value) -> Result<(), String> {
    let Some(blocks) = result.get_mut("content").and_then(Value::as_array_mut) else {
        return Ok(());
    };
    for block in blocks {
        if block.get("type").and_then(Value::as_str) != Some("resource_link") {
            continue;
        }
        let Some(uri) = block.get("uri").and_then(Value::as_str).map(str::to_owned) else {
            continue;
        };
        let mut read = session
            .request("resources/read", json!({"uri": uri}))
            .await
            .map_err(|error| error.to_string())?;
        let contents = read
            .pointer_mut("/contents/0")
            .ok_or_else(|| format!("{uri} has no contents"))?;
        *block = json!({"type": "resource", "resource": contents.take()});
    }
    Ok(())
}

fn find_tool<'a>(tools: &'a [Value], name: &str) -> Result<&'a Value, String> {
    tools
        .iter()
        .find(|tool| tool.get("name").and_then(Value::as_str) == Some(name))
        .ok_or_else(|| format!("no tool named '{name}' (run `lific tool list`)"))
}

/// The first line of a tool's description.
fn summary(tool: &Value) -> &str {
    tool.get("description")
        .and_then(Value::as_str)
        .and_then(|text| text.lines().next())
        .unwrap_or_default()
}

/// `name  summary`, one tool per line, names padded to one column.
fn render_list(tools: &[Value]) -> String {
    let names: Vec<&str> = tools
        .iter()
        .map(|tool| tool.get("name").and_then(Value::as_str).unwrap_or_default())
        .collect();
    let width = names.iter().map(|name| name.len()).max().unwrap_or(0);
    let mut out = String::new();
    for (name, tool) in names.iter().zip(tools) {
        out.push_str(format!("{name:<width$}  {}", summary(tool)).trim_end());
        out.push('\n');
    }
    out
}

/// A parameter's type in words: `string`, `integer`, `list of string`.
fn type_label(property: &Value) -> String {
    match schema_type(property) {
        Some("array") => match property.get("items").and_then(schema_type) {
            Some(item) => format!("list of {item}"),
            None => "list".to_owned(),
        },
        Some(other) => other.to_owned(),
        None => "json".to_owned(),
    }
}

/// The tool's description, whether it changes data, and its parameters
/// (required ones first), as `lific tool call` takes them.
fn render_description(tool: &Value) -> String {
    let name = tool.get("name").and_then(Value::as_str).unwrap_or_default();
    let mut out = format!("{name}\n");
    if let Some(description) = tool.get("description").and_then(Value::as_str) {
        out.push_str(description.trim_end());
        out.push('\n');
    }
    let annotations = tool.get("annotations");
    let hint = |key: &str| {
        annotations
            .and_then(|annotations| annotations.get(key))
            .and_then(Value::as_bool)
    };
    if hint("readOnlyHint") == Some(true) {
        out.push_str("Read-only.\n");
    } else if hint("destructiveHint") == Some(true) {
        out.push_str("Can change or delete existing data.\n");
    }

    let schema = tool.get("inputSchema").unwrap_or(&Value::Null);
    let required: Vec<&str> = schema
        .get("required")
        .and_then(Value::as_array)
        .map(|names| names.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
        out.push_str("\nNo parameters.\n");
        return out;
    };
    let mut rows: Vec<(&str, String, &str)> = properties
        .iter()
        .map(|(key, property)| {
            let mut kind = type_label(property);
            if required.contains(&key.as_str()) {
                kind.push_str(", required");
            }
            let description = property
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default();
            (key.as_str(), kind, description)
        })
        .collect();
    rows.sort_by_key(|(key, _, _)| (!required.contains(key), *key));
    let key_width = rows.iter().map(|(key, _, _)| key.len()).max().unwrap_or(0);
    let kind_width = rows
        .iter()
        .map(|(_, kind, _)| kind.len())
        .max()
        .unwrap_or(0);
    out.push_str("\nParameters:\n");
    for (key, kind, description) in rows {
        out.push_str(format!("  {key:<key_width$}  {kind:<kind_width$}  {description}").trim_end());
        out.push('\n');
    }
    out
}

/// A tool result as text: each text block as it is, anything else as one
/// bracketed line that says where to get it.
fn render_content(result: &Value) -> String {
    let blocks = result
        .get("content")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if blocks.is_empty() {
        return result
            .get("structuredContent")
            .map(|value| serde_json::to_string_pretty(value).unwrap_or_default())
            .unwrap_or_default();
    }
    let field = |block: &Value, key: &str| {
        block
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    blocks
        .iter()
        .map(|block| match block.get("type").and_then(Value::as_str) {
            Some("text") => field(block, "text"),
            Some(kind @ ("image" | "audio")) => format!(
                "[{kind} {}: use --json to get the data]",
                field(block, "mimeType")
            ),
            Some("resource_link") => {
                let mime = field(block, "mimeType");
                let mime = if mime.is_empty() {
                    mime
                } else {
                    format!(" {mime}")
                };
                format!("[resource {}{mime}]", field(block, "uri"))
            }
            Some("resource") => {
                let resource = block.get("resource").unwrap_or(&Value::Null);
                match resource.get("text").and_then(Value::as_str) {
                    Some(text) => text.to_owned(),
                    None => format!(
                        "[resource {} {}: use --json to get the data]",
                        field(resource, "uri"),
                        field(resource, "mimeType")
                    ),
                }
            }
            _ => block.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The `--args` / `--args-file` object, or an empty one.
fn base_arguments(
    args: Option<&str>,
    args_file: Option<&Path>,
) -> Result<Map<String, Value>, Box<dyn Error>> {
    let (text, source) = match (args, args_file) {
        (Some(args), _) => (args.to_owned(), "--args"),
        (None, Some(path)) if path == Path::new("-") => {
            (std::io::read_to_string(std::io::stdin())?, "--args-file")
        }
        (None, Some(path)) => (
            std::fs::read_to_string(path)
                .map_err(|error| format!("cannot read {}: {error}", path.display()))?,
            "--args-file",
        ),
        (None, None) => return Ok(Map::new()),
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(object)) => Ok(object),
        Ok(_) => Err(format!("{source} must be a JSON object").into()),
        Err(error) => Err(format!("{source} is not valid JSON: {error}").into()),
    }
}

/// The JSON type a schema property declares, ignoring `null` in a union.
fn schema_type(property: &Value) -> Option<&str> {
    match property.get("type")? {
        Value::String(kind) => Some(kind),
        Value::Array(kinds) => kinds
            .iter()
            .filter_map(Value::as_str)
            .find(|kind| *kind != "null"),
        _ => None,
    }
}

/// Split `key=value` and type the value by the tool's input schema.
fn typed_pair(pair: &str, schema: &Value) -> Result<(String, Value), String> {
    let (key, raw) = pair
        .split_once('=')
        .ok_or_else(|| format!("expected KEY=VALUE, got '{pair}'"))?;
    let key = key.trim();
    if key.is_empty() {
        return Err(format!("expected KEY=VALUE, got '{pair}'"));
    }
    let property = schema
        .get("properties")
        .and_then(|properties| properties.get(key));
    Ok((key.to_owned(), typed_value(key, raw, property)?))
}

/// A parameter not in the schema stays a string: the server answers it with
/// the parameters it does take.
fn typed_value(key: &str, raw: &str, property: Option<&Value>) -> Result<Value, String> {
    let Some(property) = property else {
        return Ok(Value::String(raw.to_owned()));
    };
    let trimmed = raw.trim();
    match schema_type(property) {
        Some("string") => Ok(Value::String(raw.to_owned())),
        Some("integer") => trimmed
            .parse::<i64>()
            .map(Value::from)
            .map_err(|_| format!("{key} takes a whole number, got '{raw}'")),
        Some("boolean") => match trimmed {
            "true" => Ok(Value::Bool(true)),
            "false" => Ok(Value::Bool(false)),
            _ => Err(format!("{key} takes true or false, got '{raw}'")),
        },
        Some("array") if trimmed.starts_with('[') => match serde_json::from_str(trimmed) {
            Ok(list @ Value::Array(_)) => Ok(list),
            _ => Err(format!(
                "{key} takes a list: a,b,c or a JSON array, got '{raw}'"
            )),
        },
        Some("array") => super::split_csv(trimmed)
            .map(|item| typed_value(key, item, property.get("items")))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array),
        _ => Ok(serde_json::from_str(trimmed).unwrap_or_else(|_| Value::String(raw.to_owned()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema() -> Value {
        json!({
            "type": "object",
            "properties": {
                "identifier": {"type": "string", "description": "Issue ID like PRO-42"},
                "claim": {"type": "boolean"},
                "claim_minutes": {"type": "integer"},
                "labels": {"type": "array", "items": {"type": "string"}},
                "ids": {"type": "array", "items": {"type": "integer"}},
                "due": {"type": ["string", "null"]},
                "steps": {"anyOf": [{"type": "array"}, {"type": "null"}]}
            },
            "required": ["identifier"]
        })
    }

    fn typed(pair: &str) -> Result<Value, String> {
        typed_pair(pair, &schema()).map(|(_, value)| value)
    }

    #[test]
    fn values_follow_the_parameter_types() {
        assert_eq!(typed("identifier=APP-42"), Ok(json!("APP-42")));
        assert_eq!(typed("claim=true"), Ok(json!(true)));
        assert_eq!(typed("claim_minutes=90"), Ok(json!(90)));
        assert_eq!(typed("due=2027-01-31"), Ok(json!("2027-01-31")));
        assert_eq!(typed("steps=[1,2]"), Ok(json!([1, 2])));
        assert_eq!(typed("steps=plain"), Ok(json!("plain")));
    }

    #[test]
    fn a_request_one_level_too_deep_or_one_byte_too_long_cannot_be_sent() {
        let request = |arguments: Value| {
            let params = json!({"name": "create_plan", "arguments": arguments});
            format!(
                "{}\n",
                json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": params})
            )
        };
        // Arguments `levels` deep: the object, then lists inside lists.
        let nested = |levels: usize| {
            let mut value = json!([]);
            for _ in 2..levels {
                value = json!([value]);
            }
            json!({ "steps": value })
        };
        assert_eq!(sendable(&request(nested(125))), Ok(()));
        let error = sendable(&request(nested(126))).unwrap_err();
        assert!(error.contains("room for 125 levels"), "{error}");
        assert_eq!(sendable(&request(nested_plan("APP", 62))), Ok(()));
        let error = sendable(&request(nested_plan("APP", 63))).unwrap_err();
        assert!(error.contains("nested too deeply"), "{error}");

        let limit = rmcp::transport::async_rw::DEFAULT_MAX_LINE_LENGTH;
        assert_eq!(
            sendable(&format!("\"{}\"\n", "a".repeat(limit - 3))),
            Ok(())
        );
        let error = sendable(&format!("\"{}\"\n", "a".repeat(limit - 2))).unwrap_err();
        assert!(error.contains("17 MiB, and the limit is 16 MiB"), "{error}");
    }

    #[test]
    fn a_string_keeps_everything_after_the_first_equals_sign() {
        assert_eq!(typed("identifier= a=b "), Ok(json!(" a=b ")));
        assert_eq!(typed("identifier="), Ok(json!("")));
    }

    #[test]
    fn lists_take_commas_or_json_and_type_their_items() {
        assert_eq!(typed("labels=bug, ui"), Ok(json!(["bug", "ui"])));
        assert_eq!(typed(r#"labels=["a,b"]"#), Ok(json!(["a,b"])));
        assert_eq!(typed("labels=[]"), Ok(json!([])));
        assert_eq!(typed("labels="), Ok(json!([])));
        assert_eq!(typed("ids=1,2"), Ok(json!([1, 2])));
    }

    #[test]
    fn wrong_values_are_refused_before_the_call() {
        assert!(typed("claim=yes").unwrap_err().contains("true or false"));
        assert!(
            typed("claim_minutes=soon")
                .unwrap_err()
                .contains("whole number")
        );
        assert!(typed("ids=1,x").unwrap_err().contains("whole number"));
        assert!(
            typed("labels=[oops")
                .unwrap_err()
                .contains("a,b,c or a JSON array")
        );
        assert!(typed("claim").unwrap_err().contains("KEY=VALUE"));
        assert!(typed("=x").unwrap_err().contains("KEY=VALUE"));
    }

    #[test]
    fn an_unknown_parameter_is_passed_on_for_the_server_to_explain() {
        assert_eq!(typed("colour=red"), Ok(json!("red")));
    }

    #[test]
    fn args_json_must_be_an_object() {
        assert_eq!(
            base_arguments(Some(r#"{"identifier":"APP-1"}"#), None).unwrap()["identifier"],
            "APP-1"
        );
        assert!(
            base_arguments(Some("[1]"), None)
                .unwrap_err()
                .to_string()
                .contains("object")
        );
        assert!(
            base_arguments(Some("{"), None)
                .unwrap_err()
                .to_string()
                .contains("valid JSON")
        );
        assert!(base_arguments(None, None).unwrap().is_empty());
    }

    #[test]
    fn content_renders_as_text_with_a_pointer_for_binary_blocks() {
        let result = json!({"content": [
            {"type": "text", "text": "Updated APP-42"},
            {"type": "image", "mimeType": "image/png", "data": "AAAA"},
            {"type": "resource_link", "uri": "lific://attachments/1", "name": "a.pdf", "mimeType": "application/pdf"}
        ]});
        assert_eq!(
            render_content(&result),
            "Updated APP-42\n[image image/png: use --json to get the data]\n[resource lific://attachments/1 application/pdf]"
        );
    }

    #[test]
    fn a_description_lists_required_parameters_first() {
        let tool = json!({
            "name": "update_issue",
            "description": "Update an issue.",
            "inputSchema": schema(),
            "annotations": {"readOnlyHint": false, "destructiveHint": true}
        });
        let text = render_description(&tool);
        assert!(
            text.starts_with(
                "update_issue\nUpdate an issue.\nCan change or delete existing data.\n"
            ),
            "{text}"
        );
        let parameters: Vec<&str> = text
            .split("Parameters:\n")
            .nth(1)
            .unwrap()
            .lines()
            .map(|line| line.split_whitespace().next().unwrap())
            .collect();
        assert_eq!(parameters[0], "identifier");
        assert!(text.contains("list of string"), "{text}");
        assert!(text.contains("string, required"), "{text}");
    }

    fn call(name: &str, arguments: &[&str]) -> ToolAction {
        ToolAction::Call {
            name: name.into(),
            arguments: arguments.iter().map(|pair| (*pair).to_owned()).collect(),
            args: None,
            args_file: None,
        }
    }

    /// What one `lific tool` run printed: (tool failed, stdout, stderr).
    type Printed = (bool, String, String);

    async fn drive(
        session: &mut Session,
        action: &ToolAction,
        json_output: bool,
    ) -> Result<Printed, String> {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let failed = run(action, json_output, session, &mut out, &mut err)
            .await
            .map_err(|error| error.to_string())?;
        Ok((
            failed,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        ))
    }

    /// One run against `server`, as `lific tool` wires it up.
    async fn session_with(
        server: crate::mcp::LificMcp,
        action: ToolAction,
        json_output: bool,
    ) -> Result<Printed, String> {
        use rmcp::ServiceExt;
        use rmcp::transport::async_rw::AsyncRwTransport;

        let (mut session, reader, writer) = pipe();
        let serve = async move {
            server
                .serve(AsyncRwTransport::new_server(reader, writer))
                .await
                .expect("the session starts")
                .waiting()
                .await
                .expect("the session closes cleanly");
        };
        let client = async {
            let printed = drive(&mut session, &action, json_output).await;
            session.close().await;
            printed
        };
        tokio::join!(serve, client).1
    }

    /// One local `lific tool` run: a fresh process, so a fresh server.
    async fn local(pool: &crate::db::DbPool, action: ToolAction) -> Result<Printed, String> {
        session_with(
            crate::mcp::LificMcp::for_cli(pool.clone(), None),
            action,
            false,
        )
        .await
    }

    /// One `lific tool --backend http` run against `base`.
    async fn remote(base: &str, key: &str, action: ToolAction) -> Result<Printed, String> {
        remote_with(base, key, action, false).await
    }

    async fn remote_with(
        base: &str,
        key: &str,
        action: ToolAction,
        json_output: bool,
    ) -> Result<Printed, String> {
        let (mut session, reader, writer) = pipe();
        let proxy = crate::cli::mcp_proxy::serve_cli(
            base.to_owned(),
            Some(key.to_owned()),
            BufReader::new(reader),
            writer,
        );
        let client = async {
            let printed = drive(&mut session, &action, json_output).await;
            session.close().await;
            printed
        };
        let (proxied, printed) = tokio::join!(proxy, client);
        proxied.expect("the proxy runs");
        printed
    }

    fn database() -> crate::db::DbPool {
        let pool = crate::db::open_memory().unwrap();
        let conn = pool.write().unwrap();
        crate::db::queries::users::create_passwordless_admin(&conn, "Operator").unwrap();
        crate::db::queries::create_project(
            &conn,
            &crate::db::models::CreateProject {
                name: "Tool project".into(),
                identifier: "TOOL".into(),
                ..Default::default()
            },
        )
        .unwrap();
        drop(conn);
        pool
    }

    #[tokio::test]
    async fn the_list_names_every_tool_the_server_serves() {
        let pool = database();
        let (failed, out, _) = local(&pool, ToolAction::List).await.unwrap();
        assert!(!failed);
        let listed: Vec<&str> = out
            .lines()
            .map(|line| line.split_whitespace().next().unwrap())
            .collect();
        assert_eq!(listed, crate::mcp::LificMcp::new(pool).list_tool_names());
    }

    #[tokio::test]
    async fn describe_shows_the_parameters_a_call_takes() {
        let (_, out, _) = local(
            &database(),
            ToolAction::Describe {
                name: "update_issue".into(),
            },
        )
        .await
        .unwrap();
        assert!(out.starts_with("update_issue\n"), "{out}");
        assert!(out.contains("identifier"), "{out}");
        assert!(out.contains("claim_minutes"), "{out}");
    }

    #[tokio::test]
    async fn a_local_call_answers_with_the_tools_own_text() {
        let pool = database();
        let (failed, out, err) = local(
            &pool,
            call(
                "create_issue",
                &["project=TOOL", "title=First", "labels=bug,ui"],
            ),
        )
        .await
        .unwrap();
        assert!(!failed, "{err}");
        assert!(out.contains("TOOL-1"), "{out}");

        let (failed, out, _) = local(&pool, call("get_issue", &["identifier=TOOL-1"]))
            .await
            .unwrap();
        assert!(!failed);
        assert!(out.contains("First"), "{out}");
        assert!(!out.trim_start().starts_with('{'), "text, not JSON: {out}");
    }

    #[tokio::test]
    async fn a_tool_error_goes_to_stderr_and_fails_the_run() {
        let (failed, out, err) = local(&database(), call("get_issue", &["identifier=TOOL-99"]))
            .await
            .unwrap();
        assert!(failed);
        assert!(out.is_empty(), "{out}");
        assert!(!err.trim().is_empty());
    }

    #[tokio::test]
    async fn an_unknown_tool_or_a_mistyped_value_is_refused_before_any_call() {
        let pool = database();
        let error = local(&pool, call("get_issues", &[])).await.unwrap_err();
        assert!(error.contains("no tool named 'get_issues'"), "{error}");
        let error = local(
            &pool,
            call("update_issue", &["identifier=TOOL-1", "claim=maybe"]),
        )
        .await
        .unwrap_err();
        assert!(error.contains("true or false"), "{error}");
    }

    /// Every run is a new process. A claim the first run took must stay the
    /// account's: a later run renews it, sees the issue as workable, and
    /// releases it.
    #[tokio::test]
    async fn a_claim_belongs_to_the_account_not_to_one_run() {
        let pool = database();
        local(
            &pool,
            call(
                "create_issue",
                &["project=TOOL", "title=Claimed", "status=todo"],
            ),
        )
        .await
        .unwrap();
        let (failed, out, err) = local(
            &pool,
            call("update_issue", &["identifier=TOOL-1", "claim=true"]),
        )
        .await
        .unwrap();
        assert!(!failed && out.contains("Claim held"), "{out}{err}");
        let (failed, out, err) = local(
            &pool,
            call("update_issue", &["identifier=TOOL-1", "claim=true"]),
        )
        .await
        .unwrap();
        assert!(!failed && out.contains("Claim renewed"), "{out}{err}");
        let (_, out, _) = local(
            &pool,
            call("list_issues", &["project=TOOL", "workable=true"]),
        )
        .await
        .unwrap();
        assert!(out.contains("Claimed"), "{out}");
        let (failed, out, err) = local(
            &pool,
            call("update_issue", &["identifier=TOOL-1", "claim=false"]),
        )
        .await
        .unwrap();
        assert!(!failed, "{out}{err}");
    }

    /// `worker` names the claim a `lific mcp` session took, as it does for a
    /// restarted stdio session.
    #[tokio::test]
    async fn a_run_acts_on_an_agent_sessions_claim_by_naming_its_worker() {
        let pool = database();
        local(
            &pool,
            call(
                "create_issue",
                &["project=TOOL", "title=Agent's", "status=todo"],
            ),
        )
        .await
        .unwrap();
        let (failed, held, err) = session_with(
            crate::mcp::LificMcp::for_stdio(pool.clone(), None),
            call("update_issue", &["identifier=TOOL-1", "claim=true"]),
            false,
        )
        .await
        .unwrap();
        assert!(!failed, "{held}{err}");
        let worker = held
            .split("as worker ")
            .nth(1)
            .and_then(|rest| {
                rest.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
                    .next()
            })
            .expect("the claim names its worker");

        let (failed, _, err) = local(
            &pool,
            call("update_issue", &["identifier=TOOL-1", "claim=false"]),
        )
        .await
        .unwrap();
        assert!(failed && err.contains("is claimed by"), "{err}");
        let release = format!("worker={worker}");
        let (failed, out, err) = local(
            &pool,
            call(
                "update_issue",
                &["identifier=TOOL-1", "claim=false", &release],
            ),
        )
        .await
        .unwrap();
        assert!(!failed, "{out}{err}");
    }

    #[tokio::test]
    async fn json_prints_the_whole_mcp_result_even_for_a_tool_error() {
        let pool = database();
        let (failed, out, err) = session_with(
            crate::mcp::LificMcp::for_cli(pool, None),
            call("get_issue", &["identifier=TOOL-99"]),
            true,
        )
        .await
        .unwrap();
        assert!(failed);
        assert!(err.is_empty(), "{err}");
        let result: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(result["isError"], true, "{out}");
    }

    /// Locally `get_attachment` answers with a link; the run reads it, so a
    /// binary file arrives in the result as it does over HTTP.
    #[tokio::test]
    async fn a_linked_attachment_is_read_into_the_result() {
        let pool = database();
        let files = tempfile::tempdir().unwrap();
        let pdf = files.path().join("spec.pdf");
        std::fs::write(
            &pdf,
            b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n1 0 obj<<>>endobj\ntrailer<<>>\n%%EOF\n",
        )
        .unwrap();
        let server = || {
            crate::mcp::LificMcp::for_cli(pool.clone(), None).with_attachment_store(
                crate::storage::AttachmentStore::new(files.path().join("attachments")),
            )
        };
        let upload = format!("path={}", pdf.display());
        let (failed, out, err) =
            session_with(server(), call("upload_attachment", &[&upload]), false)
                .await
                .unwrap();
        assert!(!failed, "{out}{err}");

        let (failed, out, err) =
            session_with(server(), call("get_attachment", &["attachment_id=1"]), true)
                .await
                .unwrap();
        assert!(!failed, "{out}{err}");
        let result: Value = serde_json::from_str(&out).unwrap();
        let resource = &result["content"]
            .as_array()
            .unwrap()
            .iter()
            .find(|block| block["type"] == "resource")
            .unwrap_or_else(|| panic!("no embedded resource: {out}"))["resource"];
        assert_eq!(resource["mimeType"], "application/pdf", "{out}");
        assert!(
            resource["blob"]
                .as_str()
                .is_some_and(|blob| !blob.is_empty()),
            "{out}"
        );
    }

    #[test]
    fn args_file_reads_a_json_object_from_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("args.json");
        std::fs::write(&path, r#"{"identifier":"APP-7"}"#).unwrap();
        assert_eq!(
            base_arguments(None, Some(&path)).unwrap()["identifier"],
            "APP-7"
        );
        let missing = dir.path().join("missing.json");
        assert!(
            base_arguments(None, Some(&missing))
                .unwrap_err()
                .to_string()
                .contains("cannot read")
        );
    }

    #[tokio::test]
    async fn the_http_backend_calls_the_same_tools_through_the_proxy() {
        let served = crate::server::test_server::serve("Remote project", "REM").await;
        let base = served.endpoint.trim_end_matches("/mcp").to_owned();
        let (failed, out, err) = remote(
            &base,
            &served.key,
            call(
                "create_issue",
                &["project=REM", "title=Remote", "status=todo"],
            ),
        )
        .await
        .unwrap();
        assert!(!failed && out.contains("REM-1"), "{out}{err}");

        let (failed, out, err) = remote(
            &base,
            &served.key,
            call("update_issue", &["identifier=REM-1", "claim=true"]),
        )
        .await
        .unwrap();
        assert!(!failed && out.contains("Claim held"), "{out}{err}");
        let (failed, out, err) = remote(
            &base,
            &served.key,
            call("update_issue", &["identifier=REM-1", "claim=true"]),
        )
        .await
        .unwrap();
        assert!(!failed && out.contains("Claim renewed"), "{out}{err}");
        let (failed, out, err) = remote(
            &base,
            &served.key,
            call("update_issue", &["identifier=REM-1", "claim=false"]),
        )
        .await
        .unwrap();
        assert!(!failed, "{out}{err}");

        let (failed, _, err) = remote(
            &base,
            &served.key,
            call("get_issue", &["identifier=REM-99"]),
        )
        .await
        .unwrap();
        assert!(failed && !err.trim().is_empty());
    }

    #[test]
    fn the_list_pads_names_into_one_column() {
        let tools = [
            json!({"name": "get_issue", "description": "Read one issue.\nMore."}),
            json!({"name": "update_issue", "description": "Update an issue."}),
        ];
        assert_eq!(
            render_list(&tools),
            "get_issue     Read one issue.\nupdate_issue  Update an issue.\n"
        );
    }

    fn call_json(name: &str, arguments: &Value) -> ToolAction {
        ToolAction::Call {
            name: name.into(),
            arguments: Vec::new(),
            args: Some(arguments.to_string()),
            args_file: None,
        }
    }

    /// `create_plan` arguments with one chain of steps, `depth` steps deep.
    fn nested_plan(project: &str, depth: usize) -> Value {
        let mut step = json!({"title": "Leaf"});
        for _ in 1..depth {
            step = json!({"title": "Step", "steps": [step]});
        }
        json!({"project": project, "title": "Deep", "steps": [step]})
    }

    /// A run that waits for an answer that never comes fails its test here
    /// instead of hanging it.
    async fn ends<T>(run: impl std::future::Future<Output = T>) -> T {
        tokio::time::timeout(std::time::Duration::from_secs(20), run)
            .await
            .expect("the run ends with an answer or an error")
    }

    /// 63 steps are valid JSON on their own, but one level too deep once the
    /// MCP request is wrapped around them, so neither server reads the call.
    #[tokio::test]
    async fn arguments_nested_too_deeply_for_an_mcp_request_are_refused_on_both_backends() {
        let pool = database();
        let error = ends(local(
            &pool,
            call_json("create_plan", &nested_plan("TOOL", 63)),
        ))
        .await
        .unwrap_err();
        assert!(error.contains("nested too deeply"), "{error}");

        let served = crate::server::test_server::serve("Remote project", "REM").await;
        let base = served.endpoint.trim_end_matches("/mcp").to_owned();
        let error = ends(remote(
            &base,
            &served.key,
            call_json("create_plan", &nested_plan("REM", 63)),
        ))
        .await
        .unwrap_err();
        assert!(error.contains("nested too deeply"), "{error}");
    }

    /// The local server skips a line over its length limit without a word.
    #[tokio::test]
    async fn a_call_too_large_for_one_mcp_message_is_refused() {
        let arguments = json!({"filename": "big.txt", "content_base64": "QUFB".repeat(5 << 20)});
        let error = ends(local(
            &database(),
            call_json("upload_attachment", &arguments),
        ))
        .await
        .unwrap_err();
        assert!(error.contains("too large"), "{error}");
    }

    /// What one request gets back when the other end answers it with `lines`
    /// and then says nothing more.
    async fn answered_with(lines: &[&str]) -> Result<Value, String> {
        let (mut session, reader, mut writer) = pipe();
        let answer = lines.join("\n") + "\n";
        let peer = async move {
            let mut requests = BufReader::new(reader).lines();
            requests.next_line().await.unwrap();
            writer.write_all(answer.as_bytes()).await.unwrap();
            std::future::pending::<()>().await;
        };
        ends(async {
            tokio::select! {
                answer = session.request("tools/list", json!({})) => {
                    answer.map_err(|error| error.to_string())
                }
                () = peer => unreachable!(),
            }
        })
        .await
    }

    #[tokio::test]
    async fn an_error_without_an_id_answers_the_request_that_is_waiting() {
        // What the proxy sends for a line it cannot parse.
        let error = answered_with(&[
            r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"parse error: too deep"}}"#,
        ])
        .await
        .unwrap_err();
        assert!(error.contains("parse error: too deep"), "{error}");
        // What the local server sends for a message it cannot place.
        let error = answered_with(&[
            r#"{"jsonrpc":"2.0","error":{"code":-32600,"message":"Invalid request"}}"#,
        ])
        .await
        .unwrap_err();
        assert!(error.contains("Invalid request"), "{error}");
    }

    #[tokio::test]
    async fn a_reply_that_is_not_an_answer_to_the_request_fails_it() {
        for reply in [
            "{}",
            r#"{"jsonrpc":"2.0","id":7,"result":{}}"#,
            r#"{"jsonrpc":"2.0","id":1}"#,
            "<html>502 Bad Gateway</html>",
        ] {
            let error = answered_with(&[reply]).await.unwrap_err();
            assert!(error.contains("MCP"), "{reply}: {error}");
        }
    }

    #[tokio::test]
    async fn messages_from_the_server_are_skipped_on_the_way_to_the_answer() {
        let answer = answered_with(&[
            "",
            r#"{"jsonrpc":"2.0","method":"notifications/message","params":{"level":"info"}}"#,
            // A request of the server's own, which happens to reuse the id.
            r#"{"jsonrpc":"2.0","id":1,"method":"roots/list"}"#,
            r#"{"jsonrpc":"2.0","id":1,"result":{"tools":[]}}"#,
        ])
        .await
        .unwrap();
        assert_eq!(answer, json!({"tools": []}));
    }

    /// The record is there but the file is gone. Over HTTP the server reads
    /// the file and the tool fails; locally the run reads the link, and that
    /// failure must fail the run the same way.
    #[tokio::test]
    async fn a_missing_attachment_file_fails_the_run_the_same_way_on_both_backends() {
        let files = tempfile::tempdir().unwrap();
        let pdf = files.path().join("spec.pdf");
        std::fs::write(
            &pdf,
            b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n1 0 obj<<>>endobj\ntrailer<<>>\n%%EOF\n",
        )
        .unwrap();
        let upload = format!("path={}", pdf.display());
        let read = || call("get_attachment", &["attachment_id=1"]);

        let pool = database();
        let store = files.path().join("attachments");
        let server = || {
            crate::mcp::LificMcp::for_cli(pool.clone(), None)
                .with_attachment_store(crate::storage::AttachmentStore::new(store.clone()))
        };
        let (failed, out, err) =
            session_with(server(), call("upload_attachment", &[&upload]), false)
                .await
                .unwrap();
        assert!(!failed, "{out}{err}");
        std::fs::remove_dir_all(&store).unwrap();
        let (failed, out, local_error) = session_with(server(), read(), false).await.unwrap();
        assert!(failed, "{out}");
        assert!(out.is_empty(), "{out}");
        assert!(local_error.contains("not found on disk"), "{local_error}");
        let (failed, local_json, err) = session_with(server(), read(), true).await.unwrap();
        assert!(failed && err.is_empty(), "{err}");
        let result: Value = serde_json::from_str(&local_json).unwrap();
        assert_eq!(result["isError"], true, "{local_json}");

        let served = crate::server::test_server::serve("Remote project", "REM").await;
        let base = served.endpoint.trim_end_matches("/mcp").to_owned();
        let (failed, out, err) = remote(&base, &served.key, call("upload_attachment", &[&upload]))
            .await
            .unwrap();
        assert!(!failed, "{out}{err}");
        let store = crate::storage::AttachmentStore::from_db_path(served.pool.path());
        std::fs::remove_dir_all(store.dir()).unwrap();
        let (failed, out, remote_error) = remote(&base, &served.key, read()).await.unwrap();
        assert!(failed && out.is_empty(), "{out}");
        assert_eq!(local_error, remote_error);
        let (failed, remote_json, _) = remote_with(&base, &served.key, read(), true).await.unwrap();
        assert!(failed);
        assert_eq!(local_json, remote_json);
    }
}
