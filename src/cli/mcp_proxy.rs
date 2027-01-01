//! `lific mcp --remote --url <URL>`: a stdio MCP proxy.
//!
//! An AI client launches this process the same way it launches the local
//! stdio server, but instead of opening a SQLite database it forwards every
//! JSON-RPC request to a remote Lific instance's `/mcp` endpoint. That is what
//! gives a remote deployment a local presence: the client's config still names
//! a command, the data still lives on the server.
//!
//! Two framing facts drive the whole module:
//!
//! - MCP stdio is newline-delimited JSON-RPC, one message per line. Logs go to
//!   stderr only, because a stray stdout line corrupts the session.
//! - The remote endpoint is StreamableHTTP in stateless JSON mode, so a POSTed
//!   request answers with its own JSON-RPC response as `application/json`.
//!   There is no session to establish and nothing to notify, which is why
//!   notifications are dropped rather than forwarded.
//!
//! The loop never dies from a bad response. A remote that is down, throwing
//! 500s, or rejecting the credential turns into a JSON-RPC error carrying the
//! original request id, so the client sees a failed call instead of a dead
//! server. Only EOF on stdin ends the process.
//!
//! LIF-453: the proxy is also repository-aware, which is the one thing it does
//! that plain forwarding cannot. The local stdio server resolves the working
//! directory's binding against its own database at startup; a remote instance
//! has no idea what directory the client was launched in, so the proxy
//! resolves it here (once, before the pump, via `POST /api/repos/resolve`) and
//! then applies the binding on the wire: an omitted `project` on a
//! project-scoped `tools/call` is filled in on the way out, and the
//! `initialize` instructions say which project the session landed on. Every
//! step of the resolution is soft, because a proxy that refuses to start is
//! far worse than one that forwards verbatim.

use std::error::Error;

use reqwest::StatusCode;
use reqwest::header::{ACCEPT, CONTENT_TYPE};
use serde_json::Value;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};

use crate::mcp::INLINE_ATTACHMENT_HEADER;
pub(crate) use crate::mcp::local_file::{inline_upload_path, tool_error_response};

/// The largest file a proxy reads for `upload_attachment(path)`: the highest
/// cap any server can be configured with. A proxy does not know its server's
/// own cap, so the server is the one that enforces it.
pub(crate) const fn max_upload_bytes() -> usize {
    crate::config::MAX_FILE_SIZE_MB as usize * 1024 * 1024
}

/// Only attachment calls need the binary MCP result from an HTTP backend.
pub(crate) fn is_get_attachment_call(body: &str) -> bool {
    let Ok(message) = serde_json::from_str::<Value>(body) else {
        return false;
    };
    message["method"] == "tools/call" && message["params"]["name"] == "get_attachment"
}

/// A forward to the remote instance that produced no JSON-RPC response.
///
/// The message is already phrased for a human, because an agent will paste it
/// in front of one verbatim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ForwardError {
    pub(crate) message: String,
    /// The request or its reply was lost in transit, so the remote may or may
    /// not have run it. Only such a failure is worth retrying (LIF-526).
    pub(crate) transport: bool,
}

impl ForwardError {
    /// The remote could not be reached, or answered with something that is not
    /// a JSON-RPC response.
    pub(crate) fn unreachable(detail: impl std::fmt::Display) -> Self {
        Self {
            message: format!("remote lific unreachable: {}", tidy(&detail.to_string())),
            transport: false,
        }
    }

    /// The connection failed or timed out before a whole reply arrived.
    pub(crate) fn lost(detail: impl std::fmt::Display) -> Self {
        Self {
            transport: true,
            ..Self::unreachable(detail)
        }
    }

    /// The request is over the server's body limit. Only an upload gets that
    /// large in practice, and the limit follows the server's file size cap.
    pub(crate) fn too_large() -> Self {
        Self {
            message: "the request is too large for this server (HTTP 413); a file must fit its \
                      attachments.max_file_size_mb"
                .into(),
            transport: false,
        }
    }

    /// The remote is up and said no. Name the two ways to fix a credential,
    /// since this string is the only thing the human will see.
    pub(crate) fn rejected(status: StatusCode) -> Self {
        Self {
            message: format!(
                "remote lific rejected the credential (HTTP {status}): run `lific login` for this \
                 server, or set LIFIC_API_KEY to a valid API key"
            ),
            transport: false,
        }
    }
}

/// Collapse an error detail to one short single-line fragment. Error bodies
/// can be HTML pages or multi-line stack traces, and this string ends up
/// inside a single-line JSON-RPC message.
pub(crate) fn tidy(detail: &str) -> String {
    let mut cleaned: String = detail
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.chars().count() > 200 {
        cleaned = cleaned.chars().take(200).collect::<String>() + "…";
    }
    if cleaned.is_empty() {
        "no detail".to_owned()
    } else {
        cleaned
    }
}

/// The MCP 2026-07-28 HTTP headers for one request body. A client on that
/// revision names its version in `params._meta`; the server requires the same
/// version in `MCP-Protocol-Version`, plus `Mcp-Method` and, for named
/// requests, `Mcp-Name`. A stdio client cannot set HTTP headers, so the proxy
/// derives them. Older clients send no such metadata and get no headers.
fn routing_headers(body: &str) -> Vec<(&'static str, String)> {
    let Ok(message) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let params = message.get("params");
    let Some(version) = params
        .and_then(|params| params.get("_meta"))
        .and_then(|meta| meta.get("io.modelcontextprotocol/protocolVersion"))
        .and_then(Value::as_str)
    else {
        return Vec::new();
    };
    let mut headers = vec![("mcp-protocol-version", version.to_owned())];
    if let Some(method) = message.get("method").and_then(Value::as_str) {
        headers.push(("mcp-method", method.to_owned()));
    }
    if let Some(name) = params
        .and_then(|params| params.get("name").or_else(|| params.get("uri")))
        .and_then(Value::as_str)
    {
        headers.push(("mcp-name", name.to_owned()));
    }
    headers.retain(|(_, value)| reqwest::header::HeaderValue::from_str(value).is_ok());
    headers
}

fn is_json_rpc_error(body: &str) -> bool {
    serde_json::from_str::<Value>(body).is_ok_and(|value| {
        value.get("jsonrpc").and_then(Value::as_str) == Some("2.0")
            && value.get("error").is_some_and(Value::is_object)
    })
}

pub(super) const HTTP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

/// Sends one raw JSON-RPC request body to the remote and returns its raw
/// response body. Abstracted so the pump can be tested without a server.
///
/// Written as an explicit `impl Future + Send` rather than `async fn` so the
/// returned future is `Send`; `clippy::future_not_send` is denied here.
trait Forwarder {
    fn forward(
        &self,
        body: String,
    ) -> impl std::future::Future<Output = Result<String, ForwardError>> + Send;
}

/// The real forwarder: one POST per request against `{url}/mcp`.
struct HttpForwarder {
    client: reqwest::Client,
    endpoint: String,
    credential: Option<String>,
    /// LIF-525: one id for this proxy process, sent as `X-Lific-Worker` on
    /// every request so the server tells this session's claims apart from
    /// another session's on the same key, as it does for local stdio. A
    /// claim that resumes another worker replaces it, as `lific mcp` does.
    /// `None` for a one-shot `lific tool` call, which sends the header only
    /// when the call names a `worker`, so its claims are tied to the account
    /// alone.
    worker: std::sync::Mutex<Option<String>>,
}

impl HttpForwarder {
    fn new(client: reqwest::Client, endpoint: String, credential: Option<String>) -> Self {
        Self {
            client,
            endpoint,
            credential,
            worker: std::sync::Mutex::new(Some(crate::db::queries::claims::mint_worker("r"))),
        }
    }

    /// A forwarder for `lific tool`: no worker of its own.
    fn without_worker(
        client: reqwest::Client,
        endpoint: String,
        credential: Option<String>,
    ) -> Self {
        Self {
            client,
            endpoint,
            credential,
            worker: std::sync::Mutex::new(None),
        }
    }

    fn worker(&self) -> Option<String> {
        self.worker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

/// LIF-525: the worker an `update_issue` call resumes with its `worker`
/// argument. The proxy sends that call as that worker, and keeps it once the
/// call succeeds, since over HTTP the header is what names the worker.
fn resumed_worker(body: &str) -> Option<String> {
    let message = serde_json::from_str::<Value>(body).ok()?;
    let params = message.get("params")?;
    if message.get("method")?.as_str()? != "tools/call"
        || params.get("name")?.as_str()? != "update_issue"
    {
        return None;
    }
    let worker = params.get("arguments")?.get("worker")?.as_str()?;
    crate::db::queries::claims::validate_worker(worker)
        .is_ok()
        .then(|| worker.to_owned())
}

fn is_tool_success(body: &str) -> bool {
    serde_json::from_str::<Value>(body).is_ok_and(|value| {
        value.get("result").is_some_and(Value::is_object)
            && value["result"].get("isError").and_then(Value::as_bool) != Some(true)
    })
}

impl Forwarder for HttpForwarder {
    async fn forward(&self, body: String) -> Result<String, ForwardError> {
        let inline_attachment = is_get_attachment_call(&body);
        let routing = routing_headers(&body);
        let resumed = resumed_worker(&body);
        let worker = resumed.clone().or_else(|| self.worker());
        let mut request = self
            .client
            .post(&self.endpoint)
            .header(CONTENT_TYPE, "application/json")
            .header(ACCEPT, "application/json, text/event-stream")
            .body(body);
        if let Some(worker) = worker {
            request = request.header("x-lific-worker", worker);
        }
        for (name, value) in routing {
            request = request.header(name, value);
        }
        if inline_attachment {
            request = request.header(INLINE_ATTACHMENT_HEADER, "1");
        }
        if let Some(credential) = &self.credential {
            request = request.bearer_auth(credential);
        }

        let response = request.send().await.map_err(ForwardError::lost)?;
        let status = response.status();
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            return Err(ForwardError::rejected(status));
        }
        if status == StatusCode::PAYLOAD_TOO_LARGE {
            return Err(ForwardError::too_large());
        }
        if !status.is_success() {
            let detail = response.text().await.unwrap_or_default();
            // MCP 2026-07-28 servers answer protocol errors (an unsupported
            // version, a missing header) with HTTP 400 and a JSON-RPC error
            // body. Relay that body so the client sees the typed error.
            if status == StatusCode::BAD_REQUEST && is_json_rpc_error(&detail) {
                return Ok(detail);
            }
            return Err(ForwardError::unreachable(format!(
                "HTTP {status} from {}: {}",
                self.endpoint,
                tidy(&detail)
            )));
        }

        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        if !content_type.contains("application/json") {
            return Err(ForwardError::unreachable(format!(
                "expected a JSON response from {}, got content-type {}",
                self.endpoint,
                if content_type.is_empty() {
                    "(none)"
                } else {
                    &content_type
                }
            )));
        }

        let text = response.text().await.map_err(ForwardError::lost)?;
        if let Some(worker) = resumed
            && is_tool_success(&text)
        {
            *self.worker.lock().unwrap_or_else(|e| e.into_inner()) = Some(worker);
        }
        Ok(text)
    }
}

/// `{"jsonrpc":"2.0","id":null,"error":{"code":-32700,…}}`
pub(crate) fn parse_error_response(detail: &str) -> Value {
    serde_json::json!({
        "jsonrpc": "2.0",
        "id": Value::Null,
        "error": { "code": -32700, "message": format!("parse error: {}", tidy(detail)) },
    })
}

/// `{"jsonrpc":"2.0","id":<id>,"error":{"code":-32603,…}}`
pub(crate) fn internal_error_response(id: &Value, message: &str) -> Value {
    serde_json::json!({
        "jsonrpc": "2.0",
        "id": id.clone(),
        "error": { "code": -32603, "message": message },
    })
}

/// Write one stdio frame: the payload flattened to a single line, then `\n`,
/// then a flush so the client sees it immediately.
///
/// Stripping raw CR/LF cannot corrupt the JSON, because a literal newline is
/// illegal inside a JSON string; only insignificant whitespace between tokens
/// can carry one. So a pretty-printed remote response is passed through byte
/// for byte apart from its line breaks, rather than re-serialized (which would
/// reorder keys and renormalize numbers on their way to the client).
pub(crate) async fn write_line<W: AsyncWrite + Unpin + Send>(
    output: &mut W,
    payload: &str,
) -> std::io::Result<()> {
    let mut line: String = payload
        .chars()
        .filter(|c| *c != '\n' && *c != '\r')
        .collect();
    line.push('\n');
    output.write_all(line.as_bytes()).await?;
    output.flush().await
}

// ── Repository binding (LIF-453) ─────────────────────────────

/// What the proxy appends to the relayed `initialize` instructions when this
/// directory resolved to no project.
///
/// The in-process stdio server deliberately stays silent when unbound: it is
/// launched from the repository it serves, and an unbound directory there is
/// usually a deliberate choice. The proxy is the opposite case. It is the
/// entry point people reach for when their data lives on a server they did
/// not set up, so "you could bind this" is news, and one sentence is cheap
/// next to an agent guessing project identifiers.
pub(crate) const UNBOUND_BINDING_NOTE: &str = " No repository binding resolved for this directory; \
     run 'lific bind' here to bind it to a project.";

/// The wire name for an alias kind, matching what `/api/repos/resolve` takes.
pub(crate) fn alias_kind(kind: &crate::repo_identity::AliasKind) -> &'static str {
    match kind {
        crate::repo_identity::AliasKind::Remote => "remote",
        crate::repo_identity::AliasKind::Root => "root",
    }
}

/// Read `/api/repos/resolve`'s answer. Only `"one"` binds.
///
/// `"none"` is the common, uninteresting case (an unbound checkout) and stays
/// quiet. `"conflict"` is a state only a human can settle, so it says so.
pub(crate) fn binding_from_resolution(resolved: &Value) -> Option<String> {
    match resolved["resolution"].as_str().unwrap_or_default() {
        "one" => resolved["project"]["identifier"]
            .as_str()
            .map(str::to_owned),
        "conflict" => {
            tracing::warn!(
                "this repository is bound to more than one visible project; the session will \
                 proceed unbound — run `lific bind <PROJECT>` here to settle it"
            );
            None
        }
        _ => None,
    }
}

/// Resolve the current directory's project binding against the remote, once,
/// before the pump starts.
///
/// Every failure is soft and returns `None`: no git, not a repository, no
/// identity, an unreachable or unauthenticated server, a conflict. Each one
/// logs a single stderr line and the session proceeds unbound, behaving
/// exactly as the proxy did before this feature existed.
pub(crate) async fn resolve_binding(
    client: &reqwest::Client,
    url: &str,
    credential: Option<&str>,
) -> Option<String> {
    let dir = match std::env::current_dir() {
        Ok(dir) => dir,
        Err(error) => {
            tracing::info!(%error, "unbound session: could not read the current directory");
            return None;
        }
    };
    let aliases = match crate::repo_identity::compute(&dir) {
        Ok(aliases) if aliases.is_empty() => {
            tracing::info!("unbound session: this directory has no repository identity");
            return None;
        }
        Ok(aliases) => aliases,
        Err(error) => {
            tracing::info!(%error, "unbound session: no repository identity for this directory");
            return None;
        }
    };

    let body = serde_json::json!({
        "aliases": aliases
            .iter()
            .map(|alias| serde_json::json!({
                "kind": alias_kind(&alias.kind),
                "value": alias.value,
            }))
            .collect::<Vec<_>>(),
    });
    let endpoint = format!("{}/api/repos/resolve", url.trim_end_matches('/'));
    let mut request = client.post(&endpoint).json(&body);
    if let Some(credential) = credential {
        request = request.bearer_auth(credential);
    }

    let response = match request.send().await {
        Ok(response) => response,
        Err(error) => {
            tracing::warn!(
                %endpoint,
                error = %tidy(&error.to_string()),
                "unbound session: could not ask the remote what this repository is bound to"
            );
            return None;
        }
    };
    if !response.status().is_success() {
        tracing::warn!(
            %endpoint,
            status = %response.status(),
            "unbound session: the remote refused the repository lookup"
        );
        return None;
    }
    let resolved: Value = match response.json().await {
        Ok(resolved) => resolved,
        Err(error) => {
            tracing::warn!(
                error = %tidy(&error.to_string()),
                "unbound session: the remote's repository lookup was not JSON"
            );
            return None;
        }
    };

    let bound = binding_from_resolution(&resolved);
    match &bound {
        Some(project) => tracing::info!(%project, "session bound to project"),
        None => tracing::debug!("session is unbound"),
    }
    bound
}

/// Fill an omitted `project` on an outbound `tools/call` from the binding.
///
/// Returns the rewritten request body, or `None` to forward the original line
/// untouched. Untouched covers everything that is not an injectable call:
/// a different method, an unbound session, a tool where omitting `project`
/// already means something (see
/// [`crate::mcp::tools::project_fallback_applies`]), an argument the client
/// set explicitly, and any params shape that is not what `tools/call`
/// declares. Malformed params are the server's to reject, not the proxy's.
pub(crate) fn inject_bound_project(message: &Value, bound: Option<&str>) -> Option<String> {
    let bound = bound?;
    if message.get("method").and_then(Value::as_str) != Some("tools/call") {
        return None;
    }

    let params = message.get("params")?.as_object()?;
    let name = params.get("name")?.as_str()?;
    let arguments = params.get("arguments")?.as_object()?;
    let resource_type = arguments.get("resource_type").and_then(Value::as_str);
    let action = arguments.get("action").and_then(Value::as_str);
    if !crate::mcp::tools::project_fallback_applies(name, resource_type, action) {
        return None;
    }
    // An explicit project always wins. `null` is treated as absent: it is what
    // a client sends for an unset optional field, and the server reads it the
    // same way.
    if !matches!(arguments.get("project"), None | Some(Value::Null)) {
        return None;
    }

    let mut patched = message.clone();
    patched["params"]["arguments"]["project"] = Value::String(bound.to_owned());
    Some(encode(&patched))
}

/// The tools a relayed `tools/list` result says take an `op_key` (LIF-526):
/// creates the server replays rather than repeats when the same key comes
/// back. Learned from the server rather than hardcoded, because a server older
/// than the proxy rejects the parameter it does not know.
pub(crate) fn op_key_tools(response: &Value) -> Vec<String> {
    response
        .pointer("/result/tools")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|tool| tool.pointer("/inputSchema/properties/op_key").is_some())
        .filter_map(|tool| tool.get("name").and_then(Value::as_str).map(str::to_owned))
        .collect()
}

/// A random `op_key`, one per forwarded create.
pub(crate) fn new_op_key() -> String {
    format!("lific-proxy-{:032x}", rand::random::<u128>())
}

/// Prepare a create for one retry. A call to a tool in `keyable` without an
/// `op_key` gets a fresh one, so a retry after a lost reply replays the first
/// result instead of writing twice. Returns the message to forward when it
/// may be retried. Anything else is `None`, forwarded once and untouched; a
/// malformed call is the server's to reject.
pub(crate) fn keyed_for_retry(
    message: &Value,
    keyable: &std::collections::HashSet<String>,
) -> Option<Value> {
    if message.get("method").and_then(Value::as_str) != Some("tools/call") {
        return None;
    }
    let params = message.get("params")?.as_object()?;
    let name = params.get("name")?.as_str()?;
    let arguments = params.get("arguments")?.as_object()?;
    match arguments.get("op_key") {
        // The client chose its own key, so it already knows the server takes
        // one; a retry with it is as safe as with ours.
        Some(Value::String(key)) if !crate::mcp::arguments::is_blank(key) => Some(message.clone()),
        // A blank key is no key: the server may read it as not sent, and a
        // retry would then write twice.
        None | Some(Value::Null | Value::String(_)) if keyable.contains(name) => {
            let mut patched = message.clone();
            patched["params"]["arguments"]["op_key"] = Value::String(new_op_key());
            Some(patched)
        }
        _ => None,
    }
}

/// Forward `request`, and forward it once more if the first attempt was lost
/// in transit and `retry` says the request is safe to repeat.
async fn forward_with_retry<F: Forwarder + Sync>(
    forwarder: &F,
    request: String,
    retry: bool,
) -> Result<String, ForwardError> {
    if !retry {
        return forwarder.forward(request).await;
    }
    match forwarder.forward(request.clone()).await {
        Err(error) if error.transport => {
            tracing::warn!(error = %error.message, "retrying a create with its op_key");
            forwarder.forward(request).await
        }
        other => other,
    }
}

/// Append this session's binding status to a relayed `initialize` result.
///
/// Returns the rewritten response body, or `None` to relay the original bytes.
/// A result with no `instructions` string is relayed as-is rather than grown
/// one: the note is a footnote on the server's guidance, not a substitute.
fn augment_initialize(response: &Value, bound: Option<&str>) -> Option<String> {
    let instructions = response
        .get("result")?
        .get("instructions")?
        .as_str()?
        .to_owned();
    let note = match bound {
        Some(project) => crate::mcp::bound_project_note(project),
        None => UNBOUND_BINDING_NOTE.to_owned(),
    };
    let mut patched = response.clone();
    patched["result"]["instructions"] = Value::String(format!("{instructions}{note}"));
    Some(encode(&patched))
}

/// Serialize a response this module built. Constructed `json!` values always
/// serialize, but a proxy that dies on stdout is worse than one that says so.
pub(crate) fn encode(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| {
        r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32603,"message":"lific proxy could not serialize a response"}}"#
            .to_owned()
    })
}

/// Read newline-delimited JSON-RPC from `input`, forward requests, and write
/// exactly one line to `output` per request. Returns once `input` hits EOF.
///
/// `bound` is the project this working directory resolved to, if any. It is
/// the only reason a request is ever anything but verbatim.
async fn pump<R, W, F>(
    input: R,
    output: W,
    forwarder: &F,
    bound: Option<&str>,
) -> std::io::Result<()>
where
    R: AsyncBufRead + Unpin + Send,
    W: AsyncWrite + Unpin + Send,
    F: Forwarder + Sync,
{
    let mut lines = input.lines();
    let mut output = output;
    let mut keyable = std::collections::HashSet::new();

    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }

        let message: Value = match serde_json::from_str(&line) {
            Ok(message) => message,
            Err(error) => {
                write_line(
                    &mut output,
                    &encode(&parse_error_response(&error.to_string())),
                )
                .await?;
                continue;
            }
        };

        // No `id` member means a notification. The remote is stateless and
        // has nothing to do with it, so it is dropped rather than forwarded.
        let Some(id) = message.get("id").cloned() else {
            continue;
        };

        let is_initialize = message.get("method").and_then(Value::as_str) == Some("initialize");
        let is_tools_list = message.get("method").and_then(Value::as_str) == Some("tools/list");
        // A path upload is read here, on the agent's machine, so the bytes
        // reach the server without passing through the model.
        let (message, line) = match inline_upload_path(&message, max_upload_bytes()) {
            None => (message, line),
            Some(Ok(patched)) => {
                let line = encode(&patched);
                (patched, line)
            }
            Some(Err(error)) => {
                write_line(&mut output, &encode(&tool_error_response(&id, &error))).await?;
                continue;
            }
        };
        let (message, line, retry) = match keyed_for_retry(&message, &keyable) {
            Some(keyed) => {
                let line = encode(&keyed);
                (keyed, line, true)
            }
            None => (message, line, false),
        };
        let request = inject_bound_project(&message, bound).unwrap_or(line);

        let outcome = match forward_with_retry(forwarder, request, retry).await {
            // Validate before relaying: a body that is not JSON is a broken
            // remote, and the client deserves an error carrying its own id
            // rather than a garbage frame.
            Ok(body) => match serde_json::from_str::<Value>(&body) {
                // A stateless POST has only one response. Forwarding a
                // notification as that response would strand the caller.
                Ok(value) if value.get("method").is_some() => encode(&internal_error_response(
                    &id,
                    "remote MCP endpoint returned a method instead of a response",
                )),
                Ok(value) if is_initialize => augment_initialize(&value, bound).unwrap_or(body),
                Ok(value) if is_tools_list => {
                    keyable.extend(op_key_tools(&value));
                    body
                }
                Ok(_) => body,
                Err(error) => encode(&internal_error_response(
                    &id,
                    &ForwardError::unreachable(format!("response was not JSON ({error})")).message,
                )),
            },
            Err(error) => encode(&internal_error_response(&id, &error.message)),
        };
        write_line(&mut output, &outcome).await?;
    }

    Ok(())
}

/// Run the proxy against `url`, pumping this process's stdin and stdout.
///
/// `credential` is optional: an auth-optional instance takes requests with no
/// `Authorization` header at all, so `None` sends none rather than failing.
pub async fn run(url: String, credential: Option<String>) -> Result<(), Box<dyn Error>> {
    let (forwarder, bound) = connect(url, credential, HttpForwarder::new).await?;

    tracing::info!(
        endpoint = %forwarder.endpoint,
        authenticated = forwarder.credential.is_some(),
        bound_project = bound.as_deref().unwrap_or("(none)"),
        "lific MCP proxy started (stdio)"
    );

    pump(
        BufReader::new(tokio::io::stdin()),
        tokio::io::stdout(),
        &forwarder,
        bound.as_deref(),
    )
    .await?;
    Ok(())
}

/// `lific tool --backend http`: the proxy for one CLI call, pumping `input`
/// and `output` instead of this process's stdio. It sends no worker id, so
/// claims are tied to the account, as they are for the local `lific tool`.
///
/// The error is a String, not a boxed error, because the caller runs this
/// next to the session in one `join!`, which must stay `Send`.
pub(crate) async fn serve_cli<R, W>(
    url: String,
    credential: Option<String>,
    input: R,
    output: W,
) -> Result<(), String>
where
    R: AsyncBufRead + Unpin + Send,
    W: AsyncWrite + Unpin + Send,
{
    let (forwarder, bound) = connect(url, credential, HttpForwarder::without_worker)
        .await
        .map_err(|error| error.to_string())?;
    pump(input, output, &forwarder, bound.as_deref())
        .await
        .map_err(|error| error.to_string())
}

/// Check `url`, build the HTTP client and resolve the working directory's
/// binding: everything the proxy needs before its first request.
async fn connect(
    url: String,
    credential: Option<String>,
    forwarder: fn(reqwest::Client, String, Option<String>) -> HttpForwarder,
) -> Result<(HttpForwarder, Option<String>), Box<dyn Error>> {
    // The same plaintext rule the HTTP CLI backend enforces (http.rs:92-101):
    // a bearer credential never crosses unencrypted http to a non-loopback
    // host. The proxy would otherwise be the one door that leaks it.
    if let Ok(parsed) = reqwest::Url::parse(&url) {
        match parsed.scheme() {
            "http" | "https" => {}
            other => {
                return Err(format!("--url must be http:// or https://, got {other}://").into());
            }
        }
        let non_loopback = parsed
            .host_str()
            .is_some_and(|host| !super::http::is_loopback_host(host));
        if parsed.scheme() == "http" && non_loopback {
            if credential.is_some() {
                return Err(format!(
                    "refusing to send bearer credentials over plaintext http to {}",
                    parsed.host_str().unwrap_or_default()
                )
                .into());
            }
            eprintln!(
                "warning: connecting over unencrypted http to {}",
                parsed.host_str().unwrap_or_default()
            );
        }
    } else {
        return Err(format!("--url is not a valid URL: {url}").into());
    }

    // Bounded, because a proxy that hangs forever on a dead remote looks to
    // the agent like a tracker that stopped answering, with no error to show.
    let client = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(HTTP_TIMEOUT)
        .build()?;
    // Resolved before the pump, so the very first `initialize` already knows
    // the answer and no request is ever forwarded against a stale binding.
    let bound = resolve_binding(&client, &url, credential.as_deref()).await;

    let endpoint = format!("{}/mcp", url.trim_end_matches('/'));
    Ok((forwarder(client, endpoint, credential), bound))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ratelimit;
    use crate::{Config, auth, db, realtime, server, storage};
    use axum::body::Body;
    use base64::Engine;
    use http_body_util::BodyExt;
    use std::sync::{Arc, Mutex};
    use tower::ServiceExt;

    type Reply = Box<dyn Fn(&str) -> Result<String, ForwardError> + Send + Sync>;

    struct MockForwarder {
        received: Mutex<Vec<String>>,
        reply: Reply,
    }

    impl MockForwarder {
        fn replying(body: &str) -> Self {
            let body = body.to_owned();
            Self::new(move |_| Ok(body.clone()))
        }

        fn failing(error: ForwardError) -> Self {
            Self::new(move |_| Err(error.clone()))
        }

        fn new(
            reply: impl Fn(&str) -> Result<String, ForwardError> + Send + Sync + 'static,
        ) -> Self {
            Self {
                received: Mutex::new(Vec::new()),
                reply: Box::new(reply),
            }
        }

        fn received(&self) -> Vec<String> {
            self.received.lock().unwrap().clone()
        }
    }

    impl Forwarder for MockForwarder {
        async fn forward(&self, body: String) -> Result<String, ForwardError> {
            let result = (self.reply)(&body);
            self.received.lock().unwrap().push(body);
            result
        }
    }

    /// Run the pump over `input` and return the stdout lines it produced.
    async fn run_pump(input: &str, forwarder: &MockForwarder) -> Vec<Value> {
        run_pump_bound(input, forwarder, None).await
    }

    /// [`run_pump`] for a session bound to `bound`.
    async fn run_pump_bound(
        input: &str,
        forwarder: &MockForwarder,
        bound: Option<&str>,
    ) -> Vec<Value> {
        let mut output: Vec<u8> = Vec::new();
        pump(
            BufReader::new(input.as_bytes()),
            &mut output,
            forwarder,
            bound,
        )
        .await
        .expect("pump should not fail on in-memory IO");
        String::from_utf8(output)
            .expect("proxy output is UTF-8")
            .lines()
            .map(|line| serde_json::from_str(line).expect("each stdout line is one JSON value"))
            .collect()
    }

    const REQUEST: &str = r#"{"jsonrpc":"2.0","id":7,"method":"tools/list","params":{}}"#;

    #[tokio::test]
    async fn notification_only_http_reply_fails_the_original_request() {
        let remote = MockForwarder::replying(
            r#"{"jsonrpc":"2.0","method":"notifications/message","params":{"level":"info"}}"#,
        );
        let replies = run_pump(REQUEST, &remote).await;
        assert_eq!(replies.len(), 1);
        assert_eq!(replies[0]["id"], 7);
        assert_eq!(replies[0]["error"]["code"], -32603);
    }

    #[tokio::test]
    async fn a_request_is_forwarded_verbatim_and_its_reply_lands_on_stdout() {
        let forwarder =
            MockForwarder::replying(r#"{"jsonrpc":"2.0","id":7,"result":{"tools":[]}}"#);

        let out = run_pump(&format!("{REQUEST}\n"), &forwarder).await;

        assert_eq!(forwarder.received(), vec![REQUEST.to_owned()]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0]["id"], serde_json::json!(7));
        assert_eq!(out[0]["result"]["tools"], serde_json::json!([]));
    }

    #[tokio::test]
    async fn a_pretty_printed_reply_is_written_as_a_single_line() {
        let forwarder = MockForwarder::replying("{\n  \"jsonrpc\": \"2.0\",\n  \"id\": 7\n}");

        let mut output: Vec<u8> = Vec::new();
        pump(
            BufReader::new(format!("{REQUEST}\n").as_bytes()),
            &mut output,
            &forwarder,
            None,
        )
        .await
        .unwrap();

        let written = String::from_utf8(output).unwrap();
        assert_eq!(written.matches('\n').count(), 1, "exactly one frame");
        assert!(written.ends_with('\n'));
        assert_eq!(written, "{  \"jsonrpc\": \"2.0\",  \"id\": 7}\n");
    }

    #[tokio::test]
    async fn a_notification_is_swallowed_and_never_forwarded() {
        let forwarder = MockForwarder::replying(r#"{"jsonrpc":"2.0","id":1}"#);

        let out = run_pump(
            "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
            &forwarder,
        )
        .await;

        assert!(forwarder.received().is_empty(), "nothing should be sent");
        assert!(out.is_empty(), "a notification produces no stdout line");
    }

    #[tokio::test]
    async fn an_unparseable_line_answers_minus_32700_and_the_loop_continues() {
        let forwarder =
            MockForwarder::replying(r#"{"jsonrpc":"2.0","id":7,"result":{"tools":[]}}"#);

        let out = run_pump(&format!("not json at all\n{REQUEST}\n"), &forwarder).await;

        assert_eq!(out.len(), 2);
        assert_eq!(out[0]["error"]["code"], serde_json::json!(-32700));
        assert_eq!(out[0]["id"], Value::Null);
        assert_eq!(out[1]["id"], serde_json::json!(7));
        assert!(
            out[1].get("result").is_some(),
            "the next request still works"
        );
    }

    #[tokio::test]
    async fn a_forward_failure_answers_minus_32603_with_the_request_id_and_the_loop_continues() {
        let forwarder = MockForwarder::new(|body| {
            if body.contains("\"id\":7") {
                Err(ForwardError::unreachable("connection refused"))
            } else {
                Ok(r#"{"jsonrpc":"2.0","id":8,"result":{}}"#.to_owned())
            }
        });

        let out = run_pump(
            &format!("{REQUEST}\n{{\"jsonrpc\":\"2.0\",\"id\":8,\"method\":\"ping\"}}\n"),
            &forwarder,
        )
        .await;

        assert_eq!(out.len(), 2);
        assert_eq!(out[0]["id"], serde_json::json!(7));
        assert_eq!(out[0]["error"]["code"], serde_json::json!(-32603));
        assert_eq!(
            out[0]["error"]["message"],
            serde_json::json!("remote lific unreachable: connection refused")
        );
        assert_eq!(out[1]["id"], serde_json::json!(8));
        assert!(out[1].get("result").is_some(), "the loop survived");
    }

    #[tokio::test]
    async fn an_auth_rejected_forward_names_lific_login_and_lific_api_key() {
        let forwarder = MockForwarder::failing(ForwardError::rejected(StatusCode::UNAUTHORIZED));

        let out = run_pump(&format!("{REQUEST}\n"), &forwarder).await;

        let message = out[0]["error"]["message"].as_str().unwrap();
        assert_eq!(out[0]["error"]["code"], serde_json::json!(-32603));
        assert!(message.contains("lific login"), "got: {message}");
        assert!(message.contains("LIFIC_API_KEY"), "got: {message}");
        assert!(message.contains("rejected"), "got: {message}");
    }

    #[tokio::test]
    async fn a_non_json_reply_answers_minus_32603_with_the_request_id() {
        let forwarder = MockForwarder::replying("<html>gateway timeout</html>");

        let out = run_pump(&format!("{REQUEST}\n"), &forwarder).await;

        assert_eq!(out[0]["id"], serde_json::json!(7));
        assert_eq!(out[0]["error"]["code"], serde_json::json!(-32603));
    }

    #[tokio::test]
    async fn end_of_input_ends_the_pump_cleanly() {
        let forwarder = MockForwarder::replying(r#"{"jsonrpc":"2.0","id":7}"#);
        let mut output: Vec<u8> = Vec::new();

        let result = pump(BufReader::new(&b""[..]), &mut output, &forwarder, None).await;

        assert!(result.is_ok());
        assert!(output.is_empty());
        assert!(forwarder.received().is_empty());
    }

    // ── LIF-453: the binding applied on the wire ─────────────

    /// One `tools/call` line, with `arguments` spelled exactly as given.
    fn call(name: &str, arguments: Value) -> String {
        serde_json::to_string(&serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": name, "arguments": arguments },
        }))
        .unwrap()
    }

    /// The `arguments` object of the single request the mock received.
    fn forwarded_arguments(forwarder: &MockForwarder) -> Value {
        let received = forwarder.received();
        assert_eq!(received.len(), 1, "exactly one request was forwarded");
        let sent: Value = serde_json::from_str(&received[0]).expect("forwarded body is JSON");
        sent["params"]["arguments"].clone()
    }

    #[tokio::test]
    async fn remote_stdio_delivers_attachment_bytes_in_the_tool_result() {
        use axum::extract::State;
        use axum::http::HeaderMap;
        use axum::routing::post;

        let seen = Arc::new(Mutex::new(Vec::<Option<String>>::new()));
        async fn mcp(
            State(seen): State<Arc<Mutex<Vec<Option<String>>>>>,
            headers: HeaderMap,
            axum::Json(request): axum::Json<Value>,
        ) -> axum::Json<Value> {
            let inline = headers
                .get("x-lific-mcp-inline-attachment")
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned);
            seen.lock().unwrap().push(inline.clone());
            let content = if request["params"]["name"] == "get_attachment" {
                if inline.as_deref() == Some("1") {
                    serde_json::json!([{
                        "type": "resource",
                        "resource": {
                            "uri": "attachment://42",
                            "mimeType": "application/zip",
                            "blob": "UEsDBA==",
                        },
                    }])
                } else {
                    serde_json::json!([{ "type": "text", "text": "download at https://example.test/api/attachments/42" }])
                }
            } else {
                serde_json::json!([{ "type": "text", "text": "issue" }])
            };
            axum::Json(serde_json::json!({
                "jsonrpc": "2.0",
                "id": request["id"],
                "result": { "content": content },
            }))
        }

        let app = axum::Router::new()
            .route("/mcp", post(mcp))
            .with_state(Arc::clone(&seen));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let forwarder = HttpForwarder::new(
            reqwest::Client::new(),
            format!("http://{address}/mcp"),
            None,
        );

        let requests = format!(
            "{}\n{}\n",
            call("get_attachment", serde_json::json!({ "attachment_id": 42 })),
            call("get_issue", serde_json::json!({ "identifier": "TEST-1" })),
        );
        let mut stdout = Vec::new();
        pump(
            BufReader::new(requests.as_bytes()),
            &mut stdout,
            &forwarder,
            None,
        )
        .await
        .unwrap();
        let output: Vec<Value> = String::from_utf8(stdout)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();

        assert_eq!(
            output[0]["result"]["content"][0]["resource"]["blob"],
            "UEsDBA=="
        );
        assert_eq!(output[1]["result"]["content"][0]["text"], "issue");
        assert_eq!(seen.lock().unwrap().as_slice(), &[Some("1".into()), None]);
        task.abort();
    }

    /// Remote stdio carries both protocol generations to a real server: a
    /// 2025-03-26 client that initializes, and a 2026-07-28 client whose
    /// version travels in `_meta` and must reach the server as HTTP headers.
    #[tokio::test]
    async fn remote_stdio_serves_legacy_and_2026_07_28_clients() {
        let served = server::test_server::serve("Proxy project", "PRX").await;
        let forwarder = HttpForwarder::new(
            reqwest::Client::new(),
            served.endpoint.clone(),
            Some(served.key.clone()),
        );

        let meta = crate::mcp::protocol_tests::modern_meta();
        let list_projects = serde_json::json!({
            "name": "list_resources",
            "arguments": {"resource_type": "project"}
        });
        let mut modern_call = list_projects.clone();
        modern_call["_meta"] = meta.clone();
        let sessions = [
            vec![
                serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                    "protocolVersion": "2025-03-26", "capabilities": {},
                    "clientInfo": {"name": "legacy", "version": "1"}}}),
                serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
                serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}),
                serde_json::json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": list_projects}),
            ],
            vec![
                serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "server/discover",
                    "params": {"_meta": meta}}),
                serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list",
                    "params": {"_meta": meta}}),
                serde_json::json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": modern_call}),
            ],
        ];
        for (modern, session) in [false, true].into_iter().zip(sessions) {
            let input: String = session.iter().map(|m| m.to_string() + "\n").collect();
            let mut stdout = Vec::new();
            pump(
                BufReader::new(input.as_bytes()),
                &mut stdout,
                &forwarder,
                None,
            )
            .await
            .unwrap();
            let output: Vec<Value> = String::from_utf8(stdout)
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            assert_eq!(output.len(), 3, "{output:?}");
            if modern {
                let versions = &output[0]["result"]["supportedVersions"];
                assert!(
                    versions
                        .as_array()
                        .unwrap()
                        .contains(&serde_json::json!("2026-07-28")),
                    "{output:?}"
                );
            } else {
                assert_eq!(output[0]["result"]["protocolVersion"], "2025-03-26");
            }
            assert!(output[1]["result"]["tools"].as_array().unwrap().len() > 1);
            let text = output[2]["result"]["content"][0]["text"].as_str().unwrap();
            assert!(text.contains("Proxy project"), "{output:?}");
        }
    }

    /// LIF-525: two `lific mcp --remote` processes on one key are two
    /// workers, so the second cannot claim what the first holds.
    #[tokio::test]
    async fn two_remote_stdio_processes_on_one_key_claim_apart() {
        let served = server::test_server::serve("Proxy project", "PRX").await;
        let process = || {
            HttpForwarder::new(
                reqwest::Client::new(),
                served.endpoint.clone(),
                Some(served.key.clone()),
            )
        };
        let (first, second) = (process(), process());
        async fn run(forwarder: &HttpForwarder, name: &str, arguments: Value) -> String {
            let mut stdout = Vec::new();
            pump(
                BufReader::new(call(name, arguments).as_bytes()),
                &mut stdout,
                forwarder,
                None,
            )
            .await
            .unwrap();
            let reply: Value = serde_json::from_slice(&stdout).unwrap();
            reply["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .to_owned()
        }
        run(
            &first,
            "create_issue",
            serde_json::json!({"project": "PRX", "title": "Contested", "status": "todo"}),
        )
        .await;
        let claim = serde_json::json!({"identifier": "PRX-1", "claim": true});
        let held = run(&first, "update_issue", claim.clone()).await;
        assert!(held.contains("Claim held"), "{held}");
        let refused = run(&second, "update_issue", claim).await;
        assert!(
            refused.starts_with("Error:") && refused.contains("is claimed by"),
            "{refused}"
        );

        // A restarted proxy resumes by passing the id back, and from then on
        // its reads see the claim as its own.
        let worker = first.worker().expect("a proxy process has a worker");
        assert!(held.contains(&format!("as worker {worker}")), "{held}");
        let restarted = process();
        let workable = serde_json::json!({"project": "PRX", "workable": true});
        assert_eq!(
            run(&restarted, "list_issues", workable.clone()).await,
            "No issues found."
        );
        let resumed = run(
            &restarted,
            "update_issue",
            serde_json::json!({"identifier": "PRX-1", "claim": true, "worker": worker}),
        )
        .await;
        assert!(resumed.contains("Claim renewed"), "{resumed}");
        assert_eq!(restarted.worker(), Some(worker));
        let listed = run(&restarted, "list_issues", workable.clone()).await;
        assert!(listed.contains("Contested"), "{listed}");
        assert_eq!(
            run(&second, "list_issues", workable).await,
            "No issues found."
        );

        // A resume the server refuses leaves the proxy's own id alone.
        let own = second.worker();
        run(
            &second,
            "update_issue",
            serde_json::json!({"identifier": "PRX-1", "claim": true, "worker": "p-00000000"}),
        )
        .await;
        assert_eq!(second.worker(), own);
    }

    /// Noise, so the PNG encoder cannot shrink it below the size under test.
    fn noisy_png(width: u32, height: u32) -> Vec<u8> {
        let mut state = 0x2545_f491_u32;
        let image = image::RgbImage::from_fn(width, height, |_, _| {
            let mut channel = || {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state.to_le_bytes()[0]
            };
            image::Rgb([channel(), channel(), channel()])
        });
        let mut out = Vec::new();
        image::DynamicImage::ImageRgb8(image)
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    /// The proxy reads a path upload on the agent's side and the server
    /// stores exactly the file's bytes, without the model ever holding them.
    #[tokio::test]
    async fn remote_stdio_uploads_a_local_file_by_path() {
        use sha2::Digest;

        let served = server::test_server::serve("Proxy project", "PRX").await;
        let forwarder = HttpForwarder::new(
            reqwest::Client::new(),
            served.endpoint.clone(),
            Some(served.key.clone()),
        );
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("screen.png");
        let png = noisy_png(1000, 1000);
        assert!(png.len() > 3_000_000, "{}", png.len());
        std::fs::write(&file, &png).unwrap();

        let line = call(
            "upload_attachment",
            serde_json::json!({"path": file.to_str().unwrap()}),
        );
        let mut stdout = Vec::new();
        pump(
            BufReader::new(line.as_bytes()),
            &mut stdout,
            &forwarder,
            None,
        )
        .await
        .unwrap();
        let reply: Value = serde_json::from_slice(&stdout).unwrap();
        assert_ne!(reply["result"]["isError"], true, "{reply}");
        let text = reply["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("screen.png (image/png"), "{text}");

        let stored: String = served
            .pool
            .read()
            .unwrap()
            .query_row("SELECT sha256 FROM attachments", [], |row| row.get(0))
            .unwrap();
        let expected = format!("{:x}", sha2::Sha256::digest(&png));
        assert_eq!(stored, expected);
    }

    #[tokio::test]
    async fn a_path_icon_upload_reaches_the_remote_server_through_the_proxy() {
        let served = server::test_server::serve("Icon proxy", "IPR").await;
        let forwarder = HttpForwarder::new(
            reqwest::Client::new(),
            served.endpoint.clone(),
            Some(served.key.clone()),
        );
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("app-icon.png");
        let png = crate::storage::fixtures::png_image(256, 256);
        std::fs::write(&file, &png).unwrap();

        let line = call(
            "upload_icon",
            serde_json::json!({"path": file.to_str().unwrap()}),
        );
        let mut stdout = Vec::new();
        pump(
            BufReader::new(line.as_bytes()),
            &mut stdout,
            &forwarder,
            None,
        )
        .await
        .unwrap();
        let reply: Value = serde_json::from_slice(&stdout).unwrap();
        assert_ne!(reply["result"]["isError"], true, "{reply}");
        let text = reply["result"]["content"][0]["text"].as_str().unwrap();
        let hash = text
            .strip_prefix("Icon uploaded: image:")
            .and_then(|rest| rest.lines().next())
            .unwrap_or_else(|| panic!("expected icon emoji in: {text}"));
        let stored: Vec<u8> = served
            .pool
            .read()
            .unwrap()
            .query_row("SELECT data FROM icons WHERE hash = ?1", [hash], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(crate::storage::image_dimensions(&stored), Some((128, 128)));
    }

    #[tokio::test]
    async fn a_path_the_proxy_cannot_read_answers_a_tool_error_without_forwarding() {
        let forwarder = MockForwarder::replying(r#"{"jsonrpc":"2.0","id":1,"result":{}}"#);
        let line = call(
            "upload_attachment",
            serde_json::json!({"path": "/nonexistent/lific/shot.png"}),
        );
        let output = run_pump(&(line + "\n"), &forwarder).await;
        assert!(forwarder.received().is_empty());
        assert_eq!(output[0]["result"]["isError"], true, "{output:?}");
        let text = output[0]["result"]["content"][0]["text"].as_str().unwrap();
        assert!(
            text.starts_with("Error: cannot read /nonexistent/lific/shot.png"),
            "{text}"
        );
    }

    #[test]
    fn routing_headers_follow_the_request_meta() {
        let legacy = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#;
        assert!(routing_headers(legacy).is_empty());
        let modern = serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28"},
                       "name": "get_issue"}
        })
        .to_string();
        assert_eq!(
            routing_headers(&modern),
            vec![
                ("mcp-protocol-version", "2026-07-28".to_owned()),
                ("mcp-method", "tools/call".to_owned()),
                ("mcp-name", "get_issue".to_owned()),
            ]
        );
    }

    #[tokio::test]
    async fn real_mcp_server_embeds_authorized_attachment_bytes_and_denies_other_users() {
        let temp = tempfile::tempdir().unwrap();
        let db_path = temp.path().join("lific.db");
        let pool = db::open(&db_path).unwrap();
        {
            let conn = pool.write().unwrap();
            conn.execute(
                "INSERT INTO users (id, username, email, password_hash) VALUES (1, 'owner', 'owner@test', 'x'), (2, 'other', 'other@test', 'x')",
                [],
            )
            .unwrap();
        }
        let store = storage::AttachmentStore::from_db_path(&db_path);
        let bytes = b"PK\x03\x04zip bytes";
        let sha = store.write(bytes).unwrap();
        let attachment_id = {
            let conn = pool.write().unwrap();
            db::queries::attachments::create_attachment(
                &conn,
                &sha,
                "archive.zip",
                "application/zip",
                bytes.len() as i64,
                Some(1),
            )
            .unwrap()
            .id
        };
        let owner_key = auth::create_api_key(&pool, "owner", Some(1)).unwrap();
        let other_key = auth::create_api_key(&pool, "other", Some(2)).unwrap();

        let mut config = Config::default();
        config.database.path = db_path;
        config.auth.required = true;
        config.server.public_url = Some("https://example.test".into());
        config.server.host = "127.0.0.1".into();
        let trusted_proxies =
            Arc::<[ratelimit::IpNetwork]>::from(config.server.trusted_proxy_ranges().unwrap());
        let app = server::build_app_with_store(
            &config,
            pool,
            realtime::RealtimeHub::new(),
            trusted_proxies,
            store,
        );

        async fn call_server(app: &axum::Router, key: &str, attachment_id: i64) -> Value {
            let request = serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": { "name": "get_attachment", "arguments": { "attachment_id": attachment_id } },
            });
            let response = app
                .clone()
                .oneshot(
                    axum::http::Request::builder()
                        .method("POST")
                        .uri("/mcp")
                        .header("host", "example.test")
                        .header("authorization", format!("Bearer {key}"))
                        .header("content-type", "application/json")
                        .header("accept", "application/json, text/event-stream")
                        .header(INLINE_ATTACHMENT_HEADER, "1")
                        .body(Body::from(serde_json::to_vec(&request).unwrap()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), axum::http::StatusCode::OK);
            serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                .unwrap()
        }

        let owner = call_server(&app, &owner_key, attachment_id).await;
        let resource = &owner["result"]["content"][1]["resource"];
        assert_eq!(resource["mimeType"], "application/zip");
        assert_eq!(
            base64::engine::general_purpose::STANDARD.decode(resource["blob"].as_str().unwrap()),
            Ok(bytes.to_vec())
        );

        let other = call_server(&app, &other_key, attachment_id).await;
        assert!(
            other["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .starts_with("Error: ")
        );
        assert!(other["result"]["content"].get(1).is_none());
    }

    const OK: &str = r#"{"jsonrpc":"2.0","id":1,"result":{}}"#;

    #[tokio::test]
    async fn a_bound_session_fills_in_the_omitted_project_on_list_issues() {
        let forwarder = MockForwarder::replying(OK);

        run_pump_bound(
            &format!("{}\n", call("list_issues", serde_json::json!({}))),
            &forwarder,
            Some("BND"),
        )
        .await;

        assert_eq!(
            forwarded_arguments(&forwarder),
            serde_json::json!({ "project": "BND" })
        );
    }

    #[tokio::test]
    async fn a_null_project_counts_as_omitted_and_is_filled_in() {
        let forwarder = MockForwarder::replying(OK);

        run_pump_bound(
            &format!(
                "{}\n",
                call(
                    "create_issue",
                    serde_json::json!({ "title": "T", "project": null })
                )
            ),
            &forwarder,
            Some("BND"),
        )
        .await;

        assert_eq!(forwarded_arguments(&forwarder)["project"], "BND");
    }

    #[tokio::test]
    async fn an_explicit_project_is_never_overwritten_by_the_binding() {
        let forwarder = MockForwarder::replying(OK);
        let request = call("list_issues", serde_json::json!({ "project": "OTH" }));

        run_pump_bound(&format!("{request}\n"), &forwarder, Some("BND")).await;

        assert_eq!(
            forwarder.received(),
            vec![request],
            "an explicit project forwards byte-identical"
        );
    }

    #[tokio::test]
    async fn an_unbound_session_forwards_a_project_less_call_untouched() {
        let forwarder = MockForwarder::replying(OK);
        let request = call("list_issues", serde_json::json!({}));

        run_pump_bound(&format!("{request}\n"), &forwarder, None).await;

        assert_eq!(forwarder.received(), vec![request]);
    }

    #[tokio::test]
    async fn search_and_create_page_are_never_narrowed_by_the_binding() {
        for request in [
            call("search", serde_json::json!({ "query": "anything" })),
            call(
                "create_page",
                serde_json::json!({ "title": "Workspace note" }),
            ),
            call("bulk_update", serde_json::json!({ "identifiers": ["A-1"] })),
            call(
                "delete",
                serde_json::json!({ "resource_type": "issue", "identifier": "A-1" }),
            ),
        ] {
            let forwarder = MockForwarder::replying(OK);

            run_pump_bound(&format!("{request}\n"), &forwarder, Some("BND")).await;

            assert_eq!(
                forwarder.received(),
                vec![request.clone()],
                "meaning must be preserved for: {request}"
            );
        }
    }

    #[tokio::test]
    async fn list_resources_takes_the_binding_for_issues_but_not_for_pages() {
        let forwarder = MockForwarder::replying(OK);
        run_pump_bound(
            &format!(
                "{}\n",
                call(
                    "list_resources",
                    serde_json::json!({ "resource_type": "issue" })
                )
            ),
            &forwarder,
            Some("BND"),
        )
        .await;
        assert_eq!(forwarded_arguments(&forwarder)["project"], "BND");

        let pages = call(
            "list_resources",
            serde_json::json!({ "resource_type": "page" }),
        );
        let forwarder = MockForwarder::replying(OK);
        run_pump_bound(&format!("{pages}\n"), &forwarder, Some("BND")).await;
        assert_eq!(forwarder.received(), vec![pages]);
    }

    #[tokio::test]
    async fn a_malformed_tools_call_is_forwarded_for_the_server_to_reject() {
        for request in [
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call"}"#.to_owned(),
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":"nonsense"}"#.to_owned(),
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_issues"}}"#
                .to_owned(),
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":7,"arguments":{}}}"#
                .to_owned(),
        ] {
            let forwarder = MockForwarder::replying(OK);

            run_pump_bound(&format!("{request}\n"), &forwarder, Some("BND")).await;

            assert_eq!(forwarder.received(), vec![request.clone()], "{request}");
        }
    }

    const INITIALIZE: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;

    /// An `initialize` reply carrying the server's instructions verbatim.
    fn initialize_reply(instructions: &str) -> String {
        serde_json::to_string(&serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": { "protocolVersion": "2025-03-26", "instructions": instructions },
        }))
        .unwrap()
    }

    #[tokio::test]
    async fn a_bound_session_appends_the_servers_own_binding_note_to_initialize() {
        let forwarder = MockForwarder::replying(&initialize_reply("Base guidance."));

        let out = run_pump_bound(&format!("{INITIALIZE}\n"), &forwarder, Some("BND")).await;

        assert_eq!(
            out[0]["result"]["instructions"],
            serde_json::json!(format!(
                "Base guidance.{}",
                crate::mcp::bound_project_note("BND")
            )),
            "the note is appended to the server's words, never a rewrite"
        );
        assert_eq!(
            out[0]["result"]["protocolVersion"],
            serde_json::json!("2025-03-26"),
            "the rest of the result survives"
        );
    }

    /// Parity with the in-process server: an agent must be told the same thing
    /// whether it reached Lific over stdio or through this proxy.
    #[tokio::test]
    async fn the_proxys_binding_note_is_the_servers_binding_note() {
        let forwarder = MockForwarder::replying(&initialize_reply(""));

        let out = run_pump_bound(&format!("{INITIALIZE}\n"), &forwarder, Some("LIF")).await;

        assert_eq!(
            out[0]["result"]["instructions"].as_str().unwrap(),
            crate::mcp::bound_project_note("LIF"),
            "the proxy must not carry its own copy of this sentence"
        );
    }

    #[tokio::test]
    async fn an_unbound_session_appends_the_hint_that_names_lific_bind() {
        let forwarder = MockForwarder::replying(&initialize_reply("Base guidance."));

        let out = run_pump_bound(&format!("{INITIALIZE}\n"), &forwarder, None).await;

        let instructions = out[0]["result"]["instructions"].as_str().unwrap();
        assert!(
            instructions.starts_with("Base guidance."),
            "got: {instructions}"
        );
        assert!(instructions.contains("lific bind"), "got: {instructions}");
        assert!(
            instructions.contains("No repository binding resolved"),
            "got: {instructions}"
        );
    }

    #[tokio::test]
    async fn an_initialize_result_without_instructions_is_relayed_untouched() {
        let reply = r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-03-26"}}"#;
        let forwarder = MockForwarder::replying(reply);

        let mut output: Vec<u8> = Vec::new();
        pump(
            BufReader::new(format!("{INITIALIZE}\n").as_bytes()),
            &mut output,
            &forwarder,
            Some("BND"),
        )
        .await
        .unwrap();

        assert_eq!(String::from_utf8(output).unwrap(), format!("{reply}\n"));
    }

    #[tokio::test]
    async fn a_tools_list_response_passes_through_byte_identical_when_bound() {
        let reply = r#"{"jsonrpc":"2.0","id":7,"result":{"instructions":"untouched","tools":[]}}"#;
        let forwarder = MockForwarder::replying(reply);

        let mut output: Vec<u8> = Vec::new();
        pump(
            BufReader::new(format!("{REQUEST}\n").as_bytes()),
            &mut output,
            &forwarder,
            Some("BND"),
        )
        .await
        .unwrap();

        assert_eq!(forwarder.received(), vec![REQUEST.to_owned()]);
        assert_eq!(String::from_utf8(output).unwrap(), format!("{reply}\n"));
    }

    // ── the startup resolution's reading of /api/repos/resolve ──

    #[test]
    fn only_a_single_resolution_binds_the_session() {
        assert_eq!(
            binding_from_resolution(&serde_json::json!({
                "resolution": "one",
                "project": { "identifier": "BND", "name": "Bound" },
            })),
            Some("BND".to_owned())
        );
        for answer in [
            serde_json::json!({ "resolution": "none" }),
            serde_json::json!({
                "resolution": "conflict",
                "projects": [{ "identifier": "A" }, { "identifier": "B" }],
            }),
            serde_json::json!({ "resolution": "one" }),
            serde_json::json!({}),
        ] {
            assert_eq!(binding_from_resolution(&answer), None, "{answer}");
        }
    }

    // ── LIF-526: op_key on creates, and one retry after a lost reply ──

    const KEYED_TOOLS_LIST: &str = r#"{"jsonrpc":"2.0","id":1,"result":{"tools":[
        {"name":"create_issue","inputSchema":{"properties":{"title":{},"op_key":{}}}},
        {"name":"list_issues","inputSchema":{"properties":{"project":{}}}}]}}"#;

    fn list_tools() -> String {
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#.to_owned()
    }

    /// A remote that loses the first `tools/call` in transit and answers
    /// everything else.
    fn losing_first_call() -> MockForwarder {
        let calls = std::sync::atomic::AtomicUsize::new(0);
        MockForwarder::new(move |body| {
            if body.contains("tools/list") {
                return Ok(KEYED_TOOLS_LIST.replace('\n', ""));
            }
            if calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                return Err(ForwardError::lost("operation timed out"));
            }
            Ok(r#"{"jsonrpc":"2.0","id":2,"result":{"content":[]}}"#.to_owned())
        })
    }

    fn forwarded_calls(forwarder: &MockForwarder) -> Vec<Value> {
        forwarder
            .received()
            .iter()
            .map(|body| serde_json::from_str::<Value>(body).unwrap())
            .filter(|message| message["method"] == "tools/call")
            .collect()
    }

    #[tokio::test]
    async fn a_lost_create_is_retried_once_with_the_same_generated_op_key() {
        let forwarder = losing_first_call();
        let create = call("create_issue", serde_json::json!({"title": "Once"}));

        let out = run_pump(&format!("{}\n{create}\n", list_tools()), &forwarder).await;

        let calls = forwarded_calls(&forwarder);
        assert_eq!(calls.len(), 2, "one retry");
        let key = calls[0]["params"]["arguments"]["op_key"]
            .as_str()
            .expect("the proxy gave the create a key");
        assert!(key.starts_with("lific-proxy-"), "{key}");
        assert_eq!(calls[0], calls[1], "the retry is the same request");
        assert!(
            out[1].get("result").is_some(),
            "the retry's reply is relayed"
        );
    }

    #[tokio::test]
    async fn a_create_the_client_keyed_is_retried_with_its_own_key() {
        let forwarder = losing_first_call();
        let create = call(
            "create_issue",
            serde_json::json!({"title": "Once", "op_key": "mine"}),
        );

        run_pump(&format!("{}\n{create}\n", list_tools()), &forwarder).await;

        let calls = forwarded_calls(&forwarder);
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[1]["params"]["arguments"]["op_key"], "mine");
    }

    /// The server reads a blank key as not sent, so a retry carrying one
    /// would write a second record.
    #[tokio::test]
    async fn a_blank_op_key_is_replaced_before_a_create_may_be_retried() {
        for blank in ["", "  ", "\"\""] {
            let forwarder = losing_first_call();
            let create = call(
                "create_issue",
                serde_json::json!({"title": "Once", "op_key": blank}),
            );

            run_pump(&format!("{}\n{create}\n", list_tools()), &forwarder).await;
            let calls = forwarded_calls(&forwarder);
            assert_eq!(calls.len(), 2);
            let key = calls[0]["params"]["arguments"]["op_key"].as_str().unwrap();
            assert!(key.starts_with("lific-proxy-"), "{blank:?}: {key}");
            assert_eq!(calls[0], calls[1]);

            // Without a tool list the proxy cannot add a key, so no retry.
            let forwarder = losing_first_call();
            run_pump(&format!("{create}\n"), &forwarder).await;
            assert_eq!(forwarded_calls(&forwarder).len(), 1, "{blank:?}");
        }
    }

    #[tokio::test]
    async fn a_server_that_does_not_list_op_key_gets_creates_untouched_and_unretried() {
        let forwarder = losing_first_call();
        let create = call("create_issue", serde_json::json!({"title": "Once"}));

        // No tools/list first: the proxy does not know this server takes keys.
        let out = run_pump(&format!("{create}\n"), &forwarder).await;

        let calls = forwarded_calls(&forwarder);
        assert_eq!(calls.len(), 1, "never retried without a key");
        assert!(calls[0]["params"]["arguments"].get("op_key").is_none());
        assert_eq!(out[0]["error"]["code"], serde_json::json!(-32603));
    }

    #[tokio::test]
    async fn a_lost_read_is_not_retried_and_no_tool_without_op_key_gets_one() {
        let forwarder = losing_first_call();
        let read = call("list_issues", serde_json::json!({"project": "LIF"}));

        run_pump(&format!("{}\n{read}\n", list_tools()), &forwarder).await;

        let calls = forwarded_calls(&forwarder);
        assert_eq!(calls.len(), 1);
        assert!(calls[0]["params"]["arguments"].get("op_key").is_none());
    }

    #[tokio::test]
    async fn a_create_the_remote_answered_with_an_http_error_is_not_retried() {
        let forwarder = MockForwarder::new(|body| {
            if body.contains("tools/list") {
                return Ok(KEYED_TOOLS_LIST.replace('\n', ""));
            }
            Err(ForwardError::unreachable("HTTP 500 Internal Server Error"))
        });
        let create = call("create_issue", serde_json::json!({"title": "Once"}));

        run_pump(&format!("{}\n{create}\n", list_tools()), &forwarder).await;

        assert_eq!(forwarded_calls(&forwarder).len(), 1);
    }

    /// The real server commits the first create but its reply is lost; the
    /// proxy's retry gets the same issue back and the database holds one.
    #[tokio::test]
    async fn remote_stdio_retry_after_a_lost_reply_creates_the_issue_once() {
        struct LosesFirstReply {
            inner: HttpForwarder,
            lost: std::sync::atomic::AtomicBool,
        }
        impl Forwarder for LosesFirstReply {
            async fn forward(&self, body: String) -> Result<String, ForwardError> {
                let reply = self.inner.forward(body.clone()).await;
                if body.contains("create_issue")
                    && !self.lost.swap(true, std::sync::atomic::Ordering::SeqCst)
                {
                    return Err(ForwardError::lost("connection reset after the write"));
                }
                reply
            }
        }

        let served = server::test_server::serve("Proxy project", "PRX").await;
        let forwarder = LosesFirstReply {
            inner: HttpForwarder::new(
                reqwest::Client::new(),
                served.endpoint.clone(),
                Some(served.key.clone()),
            ),
            lost: std::sync::atomic::AtomicBool::new(false),
        };
        let create = call(
            "create_issue",
            serde_json::json!({"project": "PRX", "title": "Exactly once"}),
        );
        let mut stdout = Vec::new();
        pump(
            BufReader::new(format!("{}\n{create}\n", list_tools()).as_bytes()),
            &mut stdout,
            &forwarder,
            None,
        )
        .await
        .unwrap();

        let output: Vec<Value> = String::from_utf8(stdout)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let text = output[1]["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("Replayed op_key"), "{text}");
        assert!(text.contains("PRX-1"), "{text}");
        let issues: i64 = served
            .pool
            .read()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM issues WHERE title = 'Exactly once'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(issues, 1);
    }

    #[tokio::test]
    async fn a_bound_session_fills_in_the_project_only_when_a_feature_or_milestone_is_created() {
        for (tool, action) in [
            ("manage_feature", "create"),
            ("manage_milestone", "create"),
            ("manage_milestone", " Create "),
        ] {
            let forwarder = MockForwarder::replying(OK);
            run_pump_bound(
                &format!(
                    "{}\n",
                    call(tool, serde_json::json!({ "action": action, "title": "T" }))
                ),
                &forwarder,
                Some("BND"),
            )
            .await;
            assert_eq!(
                forwarded_arguments(&forwarder)["project"],
                "BND",
                "{tool} {action:?}"
            );
        }

        for request in [
            call(
                "manage_feature",
                serde_json::json!({ "action": "update", "identifier": "A-FEAT-1", "title": "T" }),
            ),
            call(
                "manage_milestone",
                serde_json::json!({ "action": "add_check", "identifier": "A-MS-1", "title": "T" }),
            ),
            call("manage_milestone", serde_json::json!({ "title": "T" })),
            call(
                "manage_milestone",
                serde_json::json!({ "action": "create", "project": "OTH", "title": "T" }),
            ),
        ] {
            let forwarder = MockForwarder::replying(OK);
            run_pump_bound(&format!("{request}\n"), &forwarder, Some("BND")).await;
            assert_eq!(forwarder.received(), vec![request.clone()], "{request}");
        }
    }

    /// The text of the tool result on stdout line `index`.
    fn result_text(output: &[Value], index: usize) -> String {
        output[index]["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_else(|| panic!("no tool text in {}", output[index]))
            .to_owned()
    }

    /// Through the real server from a session bound to PRX: a milestone and
    /// a feature created without `project` land in PRX, and an add_check
    /// whose reply is lost is retried with the proxy's key and written once.
    #[tokio::test]
    async fn remote_stdio_bound_milestone_create_and_lost_add_check_write_once() {
        struct LosesFirstCheckReply {
            inner: HttpForwarder,
            lost: std::sync::atomic::AtomicBool,
        }
        impl Forwarder for LosesFirstCheckReply {
            async fn forward(&self, body: String) -> Result<String, ForwardError> {
                let reply = self.inner.forward(body.clone()).await;
                if body.contains("add_check")
                    && !self.lost.swap(true, std::sync::atomic::Ordering::SeqCst)
                {
                    return Err(ForwardError::lost("connection reset after the write"));
                }
                reply
            }
        }

        let served = server::test_server::serve("Proxy project", "PRX").await;
        let forwarder = LosesFirstCheckReply {
            inner: HttpForwarder::new(
                reqwest::Client::new(),
                served.endpoint.clone(),
                Some(served.key.clone()),
            ),
            lost: std::sync::atomic::AtomicBool::new(false),
        };
        let input = [
            list_tools(),
            call(
                "manage_milestone",
                serde_json::json!({"action": "create", "title": "Pilot"}),
            ),
            call(
                "manage_feature",
                serde_json::json!({"action": "create", "title": "Refunds"}),
            ),
            call(
                "manage_milestone",
                serde_json::json!({"action": "add_check", "identifier": "PRX-MS-1", "title": "Exactly once"}),
            ),
        ]
        .join("\n");
        let mut stdout = Vec::new();
        pump(
            BufReader::new(format!("{input}\n").as_bytes()),
            &mut stdout,
            &forwarder,
            Some("PRX"),
        )
        .await
        .unwrap();

        let output: Vec<Value> = String::from_utf8(stdout)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let created = result_text(&output, 1);
        assert!(created.contains("PRX-MS-1"), "{created}");
        let feature = result_text(&output, 2);
        assert!(feature.contains("PRX-FEAT-1"), "{feature}");
        let check = result_text(&output, 3);
        assert!(check.contains("Replayed op_key"), "{check}");
        assert!(check.contains("Added check PRX-MS-1-C1"), "{check}");
        let checks: i64 = served
            .pool
            .read()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM milestone_checks WHERE title = 'Exactly once'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(checks, 1);
    }

    #[test]
    fn op_key_tools_are_learned_from_the_advertised_schemas() {
        let listed: Value = serde_json::from_str(KEYED_TOOLS_LIST).unwrap();
        assert_eq!(op_key_tools(&listed), ["create_issue"]);
    }
}
