//! LIF-249: `lific connect` — write MCP config into AI clients from the CLI.
//!
//! The flagship onboarding command. It replaces the copy-a-snippet web page as
//! the primary path: pick clients (interactively or via `--client`), mint (or
//! reuse) an API key, and write correct MCP config directly into each client's
//! native config file — merging non-destructively.
//!
//! Structure:
//! - [`clients`] — the canonical server config + per-client schema/path matrix.
//! - [`writer`]  — format-native, merge-preserving JSON/TOML/YAML writers.
//! - this module — orchestration: CLI args → detection → key minting → writes →
//!   output, plus the optional AGENTS.md step (LIF-251).
//!
//! ## Key-minting & authz semantics (investigated, LIF-249)
//!
//! An API key with `user_id = NULL` (an "unassigned" key) acts as the
//! instance's first admin (operator trust, see `src/authz.rs`), exactly like
//! `lific start`'s first-run "default" key. Fine for a local single-user box,
//! but it hands an agent admin rights on a shared one.
//!
//! Therefore `connect` prefers a **bot identity owned by a human** (parity with
//! the web UI's Connected Tools): the bot inherits its owner's role and never
//! exceeds it. It only falls back to a plain unassigned key on a truly
//! fresh install (zero human users). If humans exist but none can be chosen
//! unambiguously and no `--user` was given, we surface guidance rather than mint
//! a key that might see nothing.
//!
//! **Per-tool identities (LIF-259).** `connect` mints ONE bot + key PER SELECTED
//! CLIENT, named after the tool the way the web UI's Connected Tools page does
//! (`{tool}-{owner.username}`, e.g. `opencode-blake`). This means the audit log
//! attributes each change to the specific harness ("OpenCode changed status"),
//! and CLI-connected tools show up on that page indistinguishable from
//! web-connected ones. On a fresh install (zero human users) it mints one plain
//! unassigned key per tool named just `{tool}` — still per-tool attribution in
//! the key name even without a human owner. `--key <k>` uses that one key
//! verbatim for every client (no minting); `--dry-run` uses a placeholder.
//!
//! **`--oauth` mode (LIF-259).** Writes the remote config WITHOUT any
//! `Authorization` header (URL only) so the client's native MCP OAuth flow takes
//! over. Mints nothing — no bot, no key. Only OAuth-capable clients are written;
//! the rest are surfaced as skipped outcomes with an explanatory note. Conflicts
//! with `--stdio` and `--key`.

pub mod clients;
pub mod writer;

use std::io::IsTerminal;
use std::path::PathBuf;

use rusqlite::OptionalExtension;

use crate::config::Config;
use crate::db::DbPool;

use clients::{ClientSpec, OauthSupport, Os, PathBase, Scope, ServerConfig};

/// Parsed, validated arguments for a `connect` run. Built from the CLI enum in
/// `cli/mod.rs` so the heavy lifting here is testable without clap.
#[derive(Debug, Clone)]
pub struct ConnectArgs {
    pub clients: Vec<String>,
    pub scope: Scope,
    pub stdio: bool,
    /// Write header-less remote config and let the client's native MCP OAuth
    /// flow authenticate. Mints nothing. Conflicts with `--stdio`/`--key`.
    pub oauth: bool,
    pub url: Option<String>,
    pub key: Option<String>,
    pub user: Option<String>,
    pub yes: bool,
    pub dry_run: bool,
    pub skip_agents: bool,
}

/// The transport a `lific connect` run uses, resolved once from flags or the
/// interactive menu. Both paths funnel through [`resolve_transport_inner`] so
/// the interactive and flag-driven runs can never diverge (LIFIC-19).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportMode {
    /// Local stdio: spawn `lific --db <path> mcp` (agent token LIFIC-18).
    Stdio,
    /// Streamable-HTTP remote with a bearer API key.
    Remote,
    /// Header-less remote driving the client's native MCP OAuth flow.
    Oauth,
}

/// The outcome for a single client write, for both human and JSON output.
#[derive(Debug, Default)]
pub struct ClientOutcome {
    pub id: String,
    pub display: String,
    pub format: String,
    pub path: Option<PathBuf>,
    pub action: Option<String>,
    pub notes: Vec<String>,
    pub error: Option<String>,
    pub manual_snippet: Option<String>,
    /// The proposed Lific entry alone, with a placeholder credential.
    pub dry_run_contents: Option<String>,
    /// The API key written into THIS client's config (LIF-259 per-tool keys).
    /// `None` for stdio, `--oauth`, and skipped clients.
    pub key: Option<String>,
    /// The post-connect auth command to run for this client under `--oauth`.
    pub auth_hint: Option<String>,
}

/// How this run's per-tool keys were obtained (all share one origin).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyOrigin {
    /// Supplied by the user via `--key`.
    Provided,
    /// Minted as a bot identity owned by a human user.
    Bot,
    /// Minted as a plain unassigned key (fresh install, zero users).
    Unassigned,
}

/// The full result of a run, returned so `main` (and tests) can render it.
///
/// Per-client keys now live on each [`ClientOutcome::key`] (LIF-259). The
/// run-level `key_origin` records how those keys were obtained (all clients in a
/// run share the same origin: provided / bot / unassigned).
#[derive(Debug)]
pub struct ConnectResult {
    pub outcomes: Vec<ClientOutcome>,
    pub key_origin: Option<KeyOrigin>,
    pub agents_md: Option<AgentsMdOutcome>,
    pub dry_run: bool,
    pub scope: Scope,
    pub preview_identity: Option<PreviewIdentity>,
    pub stdio: bool,
    /// True when this run wrote header-less OAuth configs (`--oauth`).
    pub oauth: bool,
    pub url: String,
    /// The resolved transport (LIFIC-19), so interactive and flag runs report
    /// the same choice.
    pub transport: TransportMode,
    /// Installed clients the menu didn't offer, because the chosen transport
    /// can't set them up.
    pub left_out: Vec<DetectedClient>,
}

/// The intended identity. A preview must not open the database to resolve it.
#[derive(Debug, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PreviewIdentity {
    Oauth,
    ProvidedKey,
    Owner { username: String },
    Automatic,
}

#[derive(Debug)]
pub struct AgentsMdOutcome {
    pub path: PathBuf,
    pub action: String,
}

/// The URL (or db path, for `--stdio`) this run will write into client
/// configs. Shared by `run` and by the pre-run announcement so they can never
/// disagree.
pub fn target_url(args: &ConnectArgs, cfg: &Config) -> Result<String, String> {
    if args.stdio {
        Ok(absolute_db_path(cfg))
    } else {
        let url = args.url.clone().unwrap_or_else(|| default_url(cfg));
        if is_path_token_url(&url) {
            return Err(PATH_TOKEN_GUIDANCE.into());
        }
        let invalid = "MCP URL must be an absolute http:// or https:// endpoint URL";
        let mut parsed = reqwest::Url::parse(url.trim()).map_err(|_| invalid)?;
        if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
            return Err(invalid.into());
        }
        if args.dry_run {
            // URLs can carry credentials too, including signed query strings.
            parsed.set_password(None).map_err(|_| invalid)?;
            parsed.set_username("").map_err(|_| invalid)?;
            parsed.set_query(None);
            parsed.set_fragment(None);
            return Ok(parsed.into());
        }
        Ok(url)
    }
}

pub(super) const PATH_TOKEN_GUIDANCE: &str = "MCP credentials in URL paths were removed in 3.0. Use /mcp with an \
     Authorization: Bearer <API_KEY> header, or use OAuth (lific connect --oauth). \
     The old mcp_path_token is not an API key; create a new API key if needed.";

pub(super) fn is_path_token_url(value: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(value.trim()) else {
        return false;
    };
    let path = urlencoding::decode(url.path()).unwrap_or_else(|_| url.path().into());
    path.split('/')
        .collect::<Vec<_>>()
        .windows(2)
        .any(|parts| parts[0] == "mcp" && !parts[1].is_empty())
}

/// Guard: refuse to run against an instance that doesn't exist yet.
///
/// Without this, `lific connect` in any random directory would silently
/// CREATE a fresh `lific.db` there and mint keys against it — wiring every
/// selected client to a brand-new empty instance the user never asked for
/// (and, worse, silently *replacing* their existing client config pointing at
/// the real one). Explicit `--db`/`--config`/cwd discovery must resolve to a
/// database that already exists; `lific init` is the thing that creates one.
pub fn ensure_instance_exists(cfg: &Config) -> Result<(), String> {
    let db = &cfg.database.path;
    if db.exists() {
        return Ok(());
    }
    Err(format!(
        "no Lific instance here: {} does not exist. Run `lific connect` from your instance's \
         directory (where lific.toml/lific.db live), point at it with --config or --db, or \
         create one first with `lific init`.",
        absolute_db_path(cfg)
    ))
}

/// Build the production [`PathBase`] from the real environment.
///
/// A `LIFIC_CONNECT_HOME` override is honored for the home dir. It exists for
/// smoke-testing so a manual run can be pointed at a scratch dir instead of the
/// operator's real `~/.config` — documented as test-only.
pub fn production_base() -> Result<PathBase, String> {
    let home = std::env::var_os("LIFIC_CONNECT_HOME")
        .map(PathBuf::from)
        .or_else(dirs::home_dir)
        .ok_or_else(|| "could not determine home directory".to_string())?;
    let project = std::env::current_dir().map_err(|e| format!("cannot read cwd: {e}"))?;
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
    Ok(PathBase {
        home,
        project,
        os: Os::host(),
        appdata,
    })
}

/// Compute the default MCP URL for remote configs.
///
/// Prefer `server.public_url` (with `/mcp` appended if it isn't already there).
/// Otherwise `http://127.0.0.1:{port}/mcp` — never `0.0.0.0`, which is a bind
/// address, not something a client can dial.
pub fn default_url(cfg: &Config) -> String {
    if let Some(pu) = cfg.server.public_url.as_deref() {
        let trimmed = pu.trim().trim_end_matches('/');
        if trimmed.ends_with("/mcp") {
            return trimmed.to_string();
        }
        return format!("{trimmed}/mcp");
    }
    format!("http://127.0.0.1:{}/mcp", cfg.server.port)
}

/// Absolute DB path for stdio configs (canonicalized when the file exists, else
/// made absolute against cwd so the spawned server opens the right file).
pub fn absolute_db_path(cfg: &Config) -> String {
    cfg.absolute_database_path()
}

/// Build the canonical [`ServerConfig`] for one client. `key` is that client's
/// own credential. For a remote transport it's the bearer API key; for stdio
/// (LIFIC-18) it's the agent token written into the client config's env field
/// as `LIFIC_TOKEN`. Ignored for oauth transports.
fn build_server_config(args: &ConnectArgs, cfg: &Config, key: &str) -> ServerConfig {
    if args.stdio {
        // An empty key (no agent identity) yields a plain operator stdio config.
        if key.is_empty() {
            ServerConfig::stdio(absolute_db_path(cfg))
        } else {
            ServerConfig::stdio_with_token(absolute_db_path(cfg), key)
        }
    } else if args.oauth {
        let url = args.url.clone().unwrap_or_else(|| default_url(cfg));
        ServerConfig::oauth_remote(url)
    } else {
        let url = args.url.clone().unwrap_or_else(|| default_url(cfg));
        ServerConfig::remote(url, key)
    }
}

// ── Client selection ─────────────────────────────────────────

/// Resolve the list of client ids to write. Explicit `--client` wins (each is
/// validated). With none given and a TTY, run the interactive picker. With none
/// and no TTY, refuse — naming the flags a non-interactive caller must pass.
///
/// Factored to take an injected `stdin_tty` and a picker closure so the refusal
/// branch is unit-testable (mirrors `term::confirm_inner`).
pub fn resolve_clients_inner(
    requested: &[String],
    stdin_tty: bool,
    base: &PathBase,
    scope: Scope,
    picker: impl FnOnce(&[DetectedClient]) -> Result<Vec<String>, String>,
) -> Result<Vec<String>, String> {
    if !requested.is_empty() {
        for id in requested {
            if clients::find_client(id).is_none() {
                return Err(format!(
                    "unknown client '{id}'. Known clients: {}",
                    clients::all_client_ids().join(", ")
                ));
            }
        }
        // De-dup while preserving order.
        let mut seen = std::collections::HashSet::new();
        return Ok(requested
            .iter()
            .filter(|id| seen.insert((*id).clone()))
            .cloned()
            .collect());
    }

    if !stdin_tty {
        return Err(format!(
            "no client selected and stdin is not a TTY. Pass --client <id> (repeatable) to choose \
             clients, and --yes to skip prompts. Known clients: {}",
            clients::all_client_ids().join(", ")
        ));
    }

    let detected = detect_clients(base, scope);
    picker(&detected)
}

/// A client and whether it was detected in the given scope.
#[derive(Debug, Clone)]
pub struct DetectedClient {
    pub id: String,
    pub display: String,
    pub detected: bool,
}

/// Probe the filesystem for every client's config presence in `scope`.
pub fn detect_clients(base: &PathBase, scope: Scope) -> Vec<DetectedClient> {
    clients::all_clients()
        .iter()
        .map(|c| DetectedClient {
            id: c.id.to_string(),
            display: c.display.to_string(),
            detected: c.detected(base, scope),
        })
        .collect()
}

/// Whether local stdio can set this client up. Its entry has to carry the
/// agent's token, or the agent would run as the operator.
fn takes_stdio(id: &str) -> bool {
    clients::find_client(id).is_some_and(|spec| spec.stdio_env_key.is_some())
}

/// The clients to list for this transport, and the installed ones it leaves
/// out. A menu that preselected a client only for the run to refuse it would
/// stop the others from connecting, too.
fn clients_to_offer(
    found: &[DetectedClient],
    stdio: bool,
) -> (Vec<DetectedClient>, Vec<DetectedClient>) {
    let (offered, mut rest): (Vec<_>, Vec<_>) = found
        .iter()
        .cloned()
        .partition(|c| !stdio || takes_stdio(&c.id));
    rest.retain(|c| c.detected);
    (offered, rest)
}

/// The default interactive picker: a real arrow-key multiselect (space to
/// toggle, enter to confirm). Detected clients are listed first and
/// preselected; the rest follow so an undetected client can still be chosen.
/// The prompt names the target instance so it's impossible to wire clients to
/// the wrong one without noticing.
fn interactive_picker(offered: &[DetectedClient], target: &str) -> Result<Vec<String>, String> {
    let any_installed = offered.iter().any(|c| c.detected);
    let mut ordered: Vec<&DetectedClient> = offered.iter().filter(|c| c.detected).collect();
    ordered.extend(offered.iter().filter(|c| !c.detected));

    let mut prompt = cliclack::multiselect(if any_installed {
        format!("Which clients should connect to {target}?")
    } else {
        format!(
            "None of these clients was detected in this scope. Pick any to configure for {target}:"
        )
    })
    .required(true);
    for c in &ordered {
        prompt = prompt.item(
            c.id.clone(),
            &c.display,
            if c.detected { "detected" } else { "" },
        );
    }
    let initial: Vec<String> = ordered
        .iter()
        .filter(|c| c.detected)
        .map(|c| c.id.clone())
        .collect();
    if !initial.is_empty() {
        prompt = prompt.initial_values(initial);
    }
    prompt.interact().map_err(|e| {
        if e.kind() == std::io::ErrorKind::Interrupted {
            "cancelled".to_string()
        } else {
            format!("selection failed: {e}")
        }
    })
}

// ── Transport selection (LIFIC-19) ───────────────────────────

/// Resolve the transport for a run. The flags win when present (non-interactive
/// path, unchanged). With neither `--stdio` nor `--oauth`, an interactive TTY
/// gets a visible transport menu; a non-TTY falls back to the remote default
/// (the historical behavior).
///
/// Factored to take an injected `stdin_tty` and a picker closure so the
/// flag/NON-tty branches are unit-testable (mirrors `resolve_clients_inner`).
pub fn resolve_transport_inner(
    stdio: bool,
    oauth: bool,
    stdin_tty: bool,
    picker: impl FnOnce() -> Result<TransportMode, String>,
) -> Result<TransportMode, String> {
    if stdio {
        return Ok(TransportMode::Stdio);
    }
    if oauth {
        return Ok(TransportMode::Oauth);
    }
    if stdin_tty {
        picker()
    } else {
        // No transport flag and not interactive → remote, the standing default.
        Ok(TransportMode::Remote)
    }
}

/// Where the transport menu starts: on stdio, unless it can't set up what this
/// run is for. That is every client named with `--client`, or else at least one
/// of the installed ones.
fn starting_transport(requested: &[String], found: &[DetectedClient]) -> TransportMode {
    let stdio = if requested.is_empty() {
        let installed: Vec<_> = found.iter().filter(|c| c.detected).collect();
        installed.is_empty() || installed.iter().any(|c| takes_stdio(&c.id))
    } else {
        requested.iter().all(|id| takes_stdio(id))
    };
    if stdio {
        TransportMode::Stdio
    } else {
        TransportMode::Remote
    }
}

/// The interactive transport menu. Does not prompt for a URL — the target URL
/// is a server-config fact derived upstream (LIFIC-19 AC: never a connect-time
/// prompt).
fn interactive_transport_picker(start: TransportMode) -> Result<TransportMode, String> {
    let on_stdio: Vec<_> = clients::all_clients()
        .iter()
        .filter(|c| takes_stdio(c.id))
        .map(|c| c.display)
        .collect();
    let mut prompt = cliclack::Select::new("How should clients connect to this Lific instance?");
    prompt = prompt
        .item(
            TransportMode::Stdio,
            "Local stdio",
            format!("{}; no running server needed", listed(&on_stdio)),
        )
        .item(
            TransportMode::Remote,
            "Remote (API key)",
            "any client, over HTTP to the running server",
        )
        .item(
            TransportMode::Oauth,
            "OAuth",
            "you approve the client in your browser; no key is written",
        )
        .initial_value(start);
    prompt.interact().map_err(|e| {
        if e.kind() == std::io::ErrorKind::Interrupted {
            "cancelled".to_string()
        } else {
            format!("transport selection failed: {e}")
        }
    })
}

/// `a`, `a and b`, `a, b and c`.
fn listed(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [only] => only.to_string(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// The CLI-shown label for a resolved transport (used in the run announcement
/// and JSON output) so both paths name the same thing.
impl TransportMode {
    pub fn as_str(self) -> &'static str {
        match self {
            TransportMode::Stdio => "stdio",
            TransportMode::Remote => "remote",
            TransportMode::Oauth => "oauth",
        }
    }
}

// ── Key minting ──────────────────────────────────────────────

/// How this run mints per-tool keys, resolved once up front (owner selection is
/// a run-wide decision) and then applied per selected client.
#[derive(Debug)]
enum KeySource {
    /// `--key <k>`: use this verbatim for every client, mint nothing.
    Provided(String),
    /// Humans exist: mint a bot `{tool}-{owner}` owned by `owner_id` per tool.
    Bot { owner_id: i64 },
    /// Fresh install (zero humans): mint a plain unassigned key named `{tool}`.
    FreshInstall,
}

impl KeySource {
    fn origin(&self) -> KeyOrigin {
        match self {
            KeySource::Provided(_) => KeyOrigin::Provided,
            KeySource::Bot { .. } => KeyOrigin::Bot,
            KeySource::FreshInstall => KeyOrigin::Unassigned,
        }
    }
}

/// Resolve the run-wide key source: `--key` short-circuits; otherwise pick an
/// owner (explicit `--user`, the sole human, or the sole admin — else require
/// `--user`). See the module docs for the authz rationale.
fn resolve_key_source(args: &ConnectArgs, pool: &DbPool) -> Result<KeySource, String> {
    if let Some(k) = &args.key {
        return Ok(KeySource::Provided(k.clone()));
    }
    match choose_owner(pool, args.user.as_deref())? {
        OwnerChoice::User(owner_id) => Ok(KeySource::Bot { owner_id }),
        OwnerChoice::FreshInstall => Ok(KeySource::FreshInstall),
    }
}

/// Claim this tool's identity and store `prepared` as its key, on the
/// caller's transaction.
///
/// - **Bot:** find-or-create the bot `{tool}-{owner}` (web-UI convention), with
///   the tool's display name, mint-or-rotate a key named after the bot, and
///   assign the key to the bot. The bot's `owner_id` points at the human, so
///   authz resolves bot → owner (src/authz.rs).
/// - **FreshInstall:** mint-or-rotate a plain unassigned key named just `{tool}`.
///
/// Every write lands in `tx`, so a bot created for a first install and the
/// rotation of an existing key both disappear if the config carrying the key
/// cannot be published. `Provided` never reaches here: it writes no rows.
fn mint_for_tool_in(
    tx: &rusqlite::Transaction<'_>,
    source: &KeySource,
    spec: &ClientSpec,
    prepared: crate::auth::PreparedApiKey,
) -> Result<String, String> {
    match source {
        KeySource::Provided(_) => unreachable!("a supplied key is never minted"),
        KeySource::Bot { owner_id } => {
            // Bot username = `{tool}-{owner.username}`, matching the web UI's
            // Connected Tools (src/api/auth.rs create_bot) so a CLI-connected
            // bot is indistinguishable from a web-connected one.
            let owner = crate::db::queries::users::get_user_by_id(tx, *owner_id)
                .map_err(|e| e.to_string())?;
            if owner.is_bot || !owner.is_active {
                return Err("the selected owner is no longer an active human account".into());
            }
            let bot_username = format!("{}-{}", spec.id, owner.username);
            let bot_id =
                crate::db::queries::users::ensure_bot(tx, *owner_id, spec.id, spec.display)
                    .map_err(|e| e.to_string())?
                    .id;
            // LIF-391: the key is bound to the bot as it is minted, never
            // created unbound and patched afterwards.
            mint_or_rotate_in(tx, prepared, &bot_username, Some(bot_id))
        }
        KeySource::FreshInstall => {
            if crate::db::queries::users::has_human_users(tx).map_err(|e| e.to_string())? {
                return Err(
                    "a user was added during setup; reconnect with --user <username>".into(),
                );
            }
            // Zero human users: enforcement can't be on (needs an admin to
            // enable), so a plain unassigned key behaves like `lific start`'s
            // first-run default key. Named just `{tool}` — per-tool attribution
            // in the key name even without a human owner.
            mint_or_rotate_in(tx, prepared, spec.id, None)
        }
    }
}

/// Keep the old binding and expiry until the replacement config is live.
fn mint_or_rotate_in(
    tx: &rusqlite::Transaction<'_>,
    prepared: crate::auth::PreparedApiKey,
    name: &str,
    user_id: Option<i64>,
) -> Result<String, String> {
    let existing_key = tx
        .query_row(
            "SELECT revoked, expires_at IS NOT NULL
                 AND (datetime(expires_at) IS NULL OR datetime(expires_at) <= datetime('now'))
             FROM api_keys WHERE name = ?1 ORDER BY revoked ASC, id DESC LIMIT 1",
            rusqlite::params![name],
            |row| Ok((row.get::<_, bool>(0)?, row.get::<_, bool>(1)?)),
        )
        .optional()
        .map_err(|e| format!("failed to inspect API key '{name}': {e}"))?;

    match existing_key {
        Some((false, true)) => Err(format!(
            "API key '{name}' has expired or an invalid expiry and cannot be rotated implicitly. \
             Revoke it with `lific key revoke --name '{name}'`, then rerun `lific connect` to \
             issue a replacement."
        )),
        Some((false, false)) => {
            crate::auth::rotate_api_key_in(tx, prepared, name, user_id).map_err(|e| e.to_string())
        }
        Some((true, _)) | None => prepared
            .insert(tx, name, None, user_id)
            .map_err(|e| e.to_string()),
    }
}

/// LIF-539: stage before taking the SQLite writer lock. Keep the old key
/// valid until the file swap and directory sync succeed. Keep the old file
/// available for rollback until the database commit succeeds, too.
fn mint_and_publish(
    source: &KeySource,
    spec: &ClientSpec,
    prepared: crate::auth::PreparedApiKey,
    staged: writer::Staged,
    pool: &DbPool,
) -> Result<writer::Action, String> {
    let key_id = prepared.key_id().to_string();
    let mut published = None;
    let committed = pool.transaction(|tx| {
        mint_for_tool_in(tx, source, spec, prepared)
            .map_err(|e| crate::error::LificError::Internal(format!("key minting failed: {e}")))?;
        #[cfg(test)]
        tests::faults::before_publish(tx);
        published = Some(
            staged
                .publish()
                .map_err(|e| crate::error::LificError::Internal(e.message))?,
        );
        #[cfg(test)]
        tests::faults::before_commit(tx);
        Ok(())
    });

    match (committed, published) {
        (Ok(()), Some(file)) => Ok(file.keep()),
        (Ok(()), None) => unreachable!("a committed connect always published its file"),
        (Err(e), Some(file)) => {
            // The file is live but the commit reported failure. SQLite rolls
            // back a failed COMMIT, but check rather than assume: if the new
            // key is stored, keeping the file is what leaves the tool working.
            let stored = pool.read().ok().and_then(|conn| {
                conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM api_keys WHERE key_id = ?1 AND revoked = 0)",
                    rusqlite::params![key_id],
                    |row| row.get::<_, bool>(0),
                )
                .ok()
            });
            if stored == Some(true) {
                return Ok(file.keep());
            }
            let recovery = match (file.rollback(), stored) {
                (Ok(()), Some(false)) => "the config and keys were left as they were".to_string(),
                (Err(restore), Some(false)) => format!("{restore}. The existing key still works"),
                (Ok(()), _) => {
                    "restored the config but could not verify the key. Run connect again"
                        .to_string()
                }
                (Err(restore), _) => {
                    format!("{restore}. Could not verify the key. Run connect again")
                }
            };
            Err(format!("could not save the new key ({e}); {recovery}"))
        }
        (Err(e), None) => Err(e.to_string()),
    }
}

enum OwnerChoice {
    User(i64),
    FreshInstall,
}

fn choose_owner(pool: &DbPool, requested_user: Option<&str>) -> Result<OwnerChoice, String> {
    let conn = pool.read().map_err(|e| e.to_string())?;

    if let Some(username) = requested_user {
        let user = crate::db::queries::users::get_user_by_username(&conn, username)
            .map_err(|_| "could not resolve --user; choose an existing human account")?;
        if user.is_bot || !user.is_active {
            return Err("pass --user <username> for an active human account".into());
        }
        return Ok(OwnerChoice::User(user.id));
    }

    let users = crate::db::queries::users::list_users(&conn).map_err(|e| e.to_string())?;
    let humans: Vec<_> = users.iter().filter(|u| !u.is_bot).collect();

    // A deactivated account does not turn an existing instance into a fresh
    // install. Never issue an unbound credential on its behalf.
    let owner = match humans.as_slice() {
        [] => return Ok(OwnerChoice::FreshInstall),
        [only] => *only,
        _ => {
            let mut admins = humans.iter().copied().filter(|u| u.is_admin);
            match (admins.next(), admins.next()) {
                (Some(only), None) => only,
                _ => return Err("multiple users exist; pass --user <username> to choose the owner of the connection".into()),
            }
        }
    };
    if !owner.is_active {
        return Err("pass --user <username> for an active human account".into());
    }
    Ok(OwnerChoice::User(owner.id))
}

// ── The run ──────────────────────────────────────────────────

/// Execute a `connect` run: select clients, then per client mint/reuse its own
/// key (LIF-259) and render or write its config; finally (optionally) update
/// AGENTS.md. Pure enough to test end-to-end against a temp base + in-memory DB.
pub fn run(
    args: &ConnectArgs,
    cfg: &Config,
    pool: Option<&DbPool>,
    base: &PathBase,
) -> Result<ConnectResult, String> {
    // Flag conflicts: --oauth mints nothing and writes header-less config, so a
    // stdio transport or an explicit key make no sense together with it.
    if args.oauth && args.stdio {
        return Err(
            "--oauth and --stdio are mutually exclusive: --oauth writes a header-less remote \
             config for the client's native OAuth flow, while --stdio writes a local spawn with \
             no network auth at all."
                .into(),
        );
    }
    if args.oauth && args.key.is_some() {
        return Err(
            "--oauth and --key are mutually exclusive: --oauth writes no key (the client \
             obtains its own token via OAuth), so passing --key contradicts it."
                .into(),
        );
    }
    if args.key.as_ref().is_some_and(|key| key.trim().is_empty()) {
        return Err("--key cannot be empty".into());
    }

    let stdin_tty = std::io::stdin().is_terminal();

    // LIFIC-19: resolve the transport — flags win (non-interactive path, the
    // scripted equivalent); an interactive TTY with neither flag gets a visible
    // menu. Resolving into the same `ConnectArgs` the flag path would have
    // produced guarantees the two can never diverge.
    let transport = resolve_transport_inner(args.stdio, args.oauth, stdin_tty, || {
        interactive_transport_picker(starting_transport(
            &args.clients,
            &detect_clients(base, args.scope),
        ))
    })?;
    let mut args = args.clone();
    match transport {
        TransportMode::Stdio => {
            args.stdio = true;
            args.oauth = false;
        }
        TransportMode::Remote => {
            args.stdio = false;
            args.oauth = false;
        }
        TransportMode::Oauth => {
            args.stdio = false;
            args.oauth = true;
        }
    }

    if args.user.is_some() && (args.key.is_some() || args.oauth) {
        return Err("--user chooses the owner of a new key; omit --key and --oauth".into());
    }
    let target = target_url(&args, cfg)?;
    if args.dry_run && !args.stdio {
        args.url = Some(target.clone());
    }
    let mut left_out = Vec::new();
    let selected = resolve_clients_inner(&args.clients, stdin_tty, base, args.scope, |found| {
        let (offered, rest) = clients_to_offer(found, args.stdio);
        left_out = rest;
        interactive_picker(&offered, &target)
    })?;

    // A client that drops LIFIC_TOKEN would run as the operator even with a
    // valid owner. Refuse the selection before changing any registration.
    if args.stdio
        && let Some(client) = selected
            .iter()
            .filter_map(|id| clients::find_client(id))
            .find(|spec| spec.stdio_env_key.is_none())
    {
        return Err(format!(
            "cannot configure {} with --stdio: its Lific adapter cannot pass LIFIC_TOKEN. \
             Use the remote HTTP transport for this client.",
            client.display
        ));
    }

    // Only a real, keyed write gets a database handle. Choose the owner
    // once for the whole run, before the first client is written.
    let credentials = if args.dry_run || args.oauth {
        None
    } else {
        let pool = pool.ok_or("connect requires a database to issue credentials")?;
        Some((pool, resolve_key_source(&args, pool)?))
    };
    let key_origin = credentials.as_ref().map(|(_, source)| source.origin());

    let outcomes = write_all_clients(&selected, &args, cfg, base, credentials);

    // AGENTS.md (LIF-251).
    let agents_md = if outcomes.iter().any(|o| o.action.is_some()) {
        maybe_write_agents_md(&args, base, stdin_tty)?
    } else {
        None
    };

    let preview_identity = args.dry_run.then(|| {
        if args.oauth {
            PreviewIdentity::Oauth
        } else if args.key.is_some() {
            PreviewIdentity::ProvidedKey
        } else if let Some(username) = args.user {
            PreviewIdentity::Owner { username }
        } else {
            PreviewIdentity::Automatic
        }
    });

    Ok(ConnectResult {
        outcomes,
        key_origin,
        agents_md,
        dry_run: args.dry_run,
        scope: args.scope,
        preview_identity,
        stdio: args.stdio,
        oauth: args.oauth,
        url: target,
        transport,
        left_out,
    })
}

/// Write (or render, under `--dry-run`) every selected client, minting each
/// client's own key as it goes (LIF-259). Per-client key-minting/write failures
/// and skips are recorded as outcomes so the run continues.
fn write_all_clients(
    selected: &[String],
    args: &ConnectArgs,
    cfg: &Config,
    base: &PathBase,
    credentials: Option<(&DbPool, KeySource)>,
) -> Vec<ClientOutcome> {
    let mut outcomes = Vec::new();
    for id in selected {
        let Some(spec) = clients::find_client(id) else {
            continue;
        };

        // --oauth: skip OAuth-incapable clients with an explanatory note rather
        // than silently dropping them (LIF-259).
        if args.oauth
            && let OauthSupport::Unsupported { reason } = spec.oauth
        {
            outcomes.push(ClientOutcome {
                id: id.clone(),
                display: spec.display.to_string(),
                format: spec.format.as_str().to_string(),
                error: Some(format!(
                    "{} does not support --oauth; skipped",
                    spec.display
                )),
                notes: vec![reason.to_string()],
                ..Default::default()
            });
            continue;
        }

        let Some(path) = spec.path_for(base, args.scope) else {
            outcomes.push(ClientOutcome {
                id: id.clone(),
                display: spec.display.to_string(),
                format: spec.format.as_str().to_string(),
                error: Some(format!(
                    "{} has no {}-scope config; skipped",
                    spec.display,
                    args.scope.as_str()
                )),
                ..Default::default()
            });
            continue;
        };

        let mut outcome = ClientOutcome {
            id: id.clone(),
            display: spec.display.to_string(),
            format: spec.format.as_str().to_string(),
            path: Some(path.clone()),
            ..Default::default()
        };
        let mut mint = None;
        let key = match &credentials {
            Some((_, KeySource::Provided(key))) => key.clone(),
            Some((pool, source)) => match crate::auth::PreparedApiKey::generate() {
                Ok(prepared) => {
                    let key = prepared.plaintext().to_string();
                    mint = Some((*pool, source, prepared));
                    key
                }
                Err(e) => {
                    outcome.error = Some(format!("key minting failed: {e}"));
                    outcomes.push(outcome);
                    continue;
                }
            },
            None => "<LIFIC_API_KEY>".into(), // Placeholder for previews; ignored for OAuth.
        };

        let entry = spec.compile(&build_server_config(args, cfg, &key));
        let edit = if args.dry_run {
            writer::preview(&path, spec.format, &entry).map(|rendered| {
                outcome.dry_run_contents = Some(rendered.contents);
                rendered.action
            })
        } else if let Some((pool, source, prepared)) = mint {
            writer::stage(&path, spec.format, &entry).and_then(|staged| {
                mint_and_publish(source, &spec, prepared, staged, pool)
                    .map_err(writer::WriteError::new)
            })
        } else {
            writer::write(&path, spec.format, &entry)
        };
        outcome.notes = entry.notes;
        match edit {
            Ok(action) => {
                outcome.action = Some(action.as_str().to_string());
                if !args.dry_run && !args.stdio && !args.oauth {
                    outcome.key = Some(key);
                }
                if args.oauth
                    && let OauthSupport::Capable { hint } = spec.oauth
                {
                    outcome.auth_hint = Some(hint.to_string());
                }
            }
            Err(e) => {
                outcome.error = Some(e.message);
                // A prepared credential that was never committed must not be
                // suggested for manual setup. Do not echo supplied keys either.
                outcome.manual_snippet = e.manual_snippet.map(|_| {
                    let masked = spec.compile(&build_server_config(args, cfg, "<LIFIC_API_KEY>"));
                    writer::manual_snippet(spec.format, &masked)
                });
            }
        }
        outcomes.push(outcome);
    }
    outcomes
}

/// Decide whether and how to touch AGENTS.md for this run.
///
/// Only in project scope, or when cwd looks like a project (has `.git`).
/// `--skip-agents` opts out silently. In interactive mode we'd ask; here the
/// consent model is: with `--yes` (or `--skip-agents`) the decision is explicit,
/// so in project scope with `--yes` we write it. Without a TTY and without
/// `--yes`, we skip (don't hang, don't surprise-write).
fn maybe_write_agents_md(
    args: &ConnectArgs,
    base: &PathBase,
    stdin_tty: bool,
) -> Result<Option<AgentsMdOutcome>, String> {
    if args.skip_agents {
        return Ok(None);
    }
    if args.dry_run {
        return Ok(None);
    }

    let looks_like_project = args.scope == Scope::Project || base.project.join(".git").exists();
    if !looks_like_project {
        return Ok(None);
    }

    // Consent: explicit --yes writes; interactive TTY asks; otherwise skip.
    let consented = if args.yes {
        true
    } else if stdin_tty {
        cliclack::confirm(
            "Write a Lific block into ./AGENTS.md so agents in this repo know about it?",
        )
        .initial_value(true)
        .interact()
        .unwrap_or(false)
    } else {
        false
    };
    if !consented {
        return Ok(None);
    }

    let path = base.project.join("AGENTS.md");
    let action = crate::cli::agents_md::write(&path, None)
        .map_err(|e| format!("AGENTS.md update failed: {e}"))?;
    Ok(Some(AgentsMdOutcome {
        path,
        action: action.as_str().to_string(),
    }))
}

// ── Output rendering ─────────────────────────────────────────

/// Render a run result to stdout, honoring `json`.
pub fn print_result(result: &ConnectResult, json: bool) {
    if json {
        print_json(result);
    } else {
        print_human(result);
    }
}

fn print_json(result: &ConnectResult) {
    // LIF-259: keys are per-client now. Each client carries its own `key`
    // (null for stdio/oauth/skipped) and, under --oauth, its `auth_hint`.
    let clients: Vec<serde_json::Value> = result
        .outcomes
        .iter()
        .map(|o| {
            serde_json::json!({
                "id": o.id,
                "format": o.format,
                "path": o.path.as_ref().map(|p| p.display().to_string()),
                "action": o.action,
                "notes": o.notes,
                "error": o.error,
                "manual_snippet": o.manual_snippet,
                "contents": o.dry_run_contents,
                "key": o.key,
                "auth_hint": o.auth_hint,
            })
        })
        .collect();
    let mut out = serde_json::json!({
        "clients": clients,
        // Top-level key is always null now — keys live per-client above.
        "key": serde_json::Value::Null,
        "dry_run": result.dry_run,
        "stdio": result.stdio,
        "oauth": result.oauth,
        "transport": result.transport.as_str(),
        "url": result.url,
        "agents_md": result.agents_md.as_ref().map(|a| serde_json::json!({
            "path": a.path.display().to_string(),
            "action": a.action,
        })),
    });
    if let Some(identity) = &result.preview_identity {
        out["scope"] = result.scope.as_str().into();
        out["identity"] = serde_json::json!(identity);
    }
    println!("{}", serde_json::to_string_pretty(&out).unwrap());
}

/// The clients the menu left out, and the command that connects them.
fn connect_the_rest(left_out: &[DetectedClient], scope: Scope) -> Option<(String, String)> {
    if left_out.is_empty() {
        return None;
    }
    let names: Vec<_> = left_out.iter().map(|c| c.display.as_str()).collect();
    let mut command = "lific connect".to_string();
    if scope == Scope::Project {
        command.push_str(" --scope project");
    }
    for client in left_out {
        command.push_str(&format!(" --client {}", client.id));
    }
    Some((listed(&names), command))
}

fn print_human(result: &ConnectResult) {
    use crate::cli::ui;

    if let Some(identity) = &result.preview_identity {
        let who = match identity {
            PreviewIdentity::Oauth => "client OAuth sign-in".into(),
            PreviewIdentity::ProvidedKey => "supplied key (hidden)".into(),
            PreviewIdentity::Owner { username } => {
                format!("bot owned by {username} (not verified)")
            }
            PreviewIdentity::Automatic => "automatic owner selection at setup".into(),
        };
        ui::info(format!(
            "Preview: {} scope, target {}",
            result.scope.as_str(),
            result.url
        ));
        ui::info(format!("Identity: {who}"));
    }
    // LIFIC-19: surface the resolved transport so an interactive pick is never
    // silent — the same choice a matching flag would have produced.
    ui::step(format!("Transport: {}", ui::dim(result.transport.as_str())));
    for o in &result.outcomes {
        match (&o.action, &o.error) {
            (Some(action), _) => {
                let path = o
                    .path
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                ui::step(format!("{} — {action} {}", o.display, ui::dim(&path)));
            }
            (None, Some(err)) => {
                ui::warn(format!("{} — skipped: {err}", o.display));
                if let Some(snippet) = &o.manual_snippet {
                    ui::note(format!("{} — merge this in manually", o.display), snippet);
                }
            }
            (None, None) => {}
        }
        for note in &o.notes {
            ui::info(note);
        }
        // LIF-259: this tool's own key right under its line.
        if let Some(key) = &o.key {
            // Codex reads its key from an env var — show the export for it.
            let body = if o.id == "codex" {
                format!("{key}\n\nexport LIFIC_API_KEY=\"{key}\"")
            } else {
                key.clone()
            };
            ui::note(format!("{} API key", o.display), body);
        }
        // --oauth: the client's native auth command instead of a key.
        if let Some(hint) = &o.auth_hint {
            ui::info(format!("Next: {}", ui::command(hint)));
        }
        if result.dry_run
            && let Some(contents) = &o.dry_run_contents
        {
            let path = o
                .path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            ui::note(path, contents.trim_end());
        }
    }

    if let Some((names, command)) = connect_the_rest(&result.left_out, result.scope) {
        ui::info(format!(
            "{names} can't use local stdio. To connect over HTTP, run {}",
            ui::command(command)
        ));
    }

    if let Some(a) = &result.agents_md {
        ui::step(format!(
            "AGENTS.md {} {}",
            a.action,
            ui::dim(a.path.display())
        ));
    }

    // One consolidated warning when real keys were written (LIF-259).
    let wrote_any_key = result.outcomes.iter().any(|o| o.key.is_some());
    if wrote_any_key {
        match result.key_origin {
            Some(KeyOrigin::Provided) => {}
            _ => {
                ui::warn("Save the key(s) above now. They will never be shown again.");
            }
        }
        if let Some(KeyOrigin::Unassigned) = result.key_origin {
            ui::info(
                "Unassigned keys — full access on this local instance. Create a user and \
                 re-run --user <name> if you enable project authorization.",
            );
        }
    }

    if result.dry_run {
        ui::outro("Preview only. No files or credentials changed.");
    } else {
        ui::outro("Restart your client(s) to pick up the new MCP server.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn run(
        args: &ConnectArgs,
        cfg: &Config,
        pool: &DbPool,
        base: &PathBase,
    ) -> Result<ConnectResult, String> {
        super::run(args, cfg, (!args.dry_run).then_some(pool), base)
    }

    fn cfg_with_port(port: u16) -> Config {
        let mut c = Config::default();
        c.server.port = port;
        c
    }

    // ── ensure_instance_exists (the wrong-directory guard) ───────

    #[test]
    fn connect_refuses_when_database_does_not_exist() {
        let guard = tmp();
        let dir = guard.path();
        std::fs::create_dir_all(dir).unwrap();
        let mut cfg = Config::default();
        cfg.database.path = dir.join("lific.db");
        let err = ensure_instance_exists(&cfg).expect_err("must refuse a nonexistent db");
        assert!(err.contains("does not exist"), "got: {err}");
        assert!(err.contains("lific init"), "should point at init: {err}");
    }

    #[test]
    fn connect_accepts_an_existing_database() {
        let guard = tmp();
        let dir = guard.path();
        std::fs::create_dir_all(dir).unwrap();
        let db_path = dir.join("lific.db");
        std::fs::write(&db_path, b"").unwrap();
        let mut cfg = Config::default();
        cfg.database.path = db_path;
        assert!(ensure_instance_exists(&cfg).is_ok());
    }

    // ── target_url ───────────────────────────────────────────────

    #[test]
    fn target_url_prefers_explicit_url_and_stdio_uses_db_path() {
        let cfg = cfg_with_port(4000);
        let mut args = ConnectArgs {
            clients: vec![],
            scope: Scope::Global,
            stdio: false,
            oauth: false,
            url: Some("https://example.com/mcp".into()),
            key: None,
            user: None,
            yes: true,
            dry_run: false,
            skip_agents: true,
        };
        assert_eq!(target_url(&args, &cfg).unwrap(), "https://example.com/mcp");
        args.url = None;
        assert_eq!(
            target_url(&args, &cfg).unwrap(),
            "http://127.0.0.1:4000/mcp"
        );
        args.stdio = true;
        assert!(target_url(&args, &cfg).unwrap().ends_with("lific.db"));
    }

    #[test]
    fn connect_rejects_path_credentials_before_writing_or_minting() {
        let guard = tmp();
        let b = base(guard.path());
        let pool = db::open_memory().unwrap();
        for oauth in [false, true] {
            for dry_run in [false, true] {
                for from_config in [false, true] {
                    let mut cfg = Config::default();
                    let mut a = args(&["opencode"], Scope::Project);
                    a.key = None;
                    a.oauth = oauth;
                    a.dry_run = dry_run;
                    let old_url = "https://example.test/lific/mcp/SECRET";
                    if from_config {
                        a.url = None;
                        cfg.server.public_url = Some(old_url.into());
                    } else {
                        a.url = Some(old_url.into());
                    }
                    let error = run(&a, &cfg, &pool, &b).unwrap_err();
                    assert!(error.contains("Authorization"), "{error}");
                    assert!(!error.contains("SECRET"));
                    assert!(!b.project.join("opencode.json").exists());
                    assert_eq!(
                        pool.read()
                            .unwrap()
                            .query_row("SELECT count(*) FROM api_keys", [], |row| row
                                .get::<_, i64>(0))
                            .unwrap(),
                        0
                    );
                }
            }
        }
    }

    #[test]
    fn path_token_detection_respects_url_path_boundaries() {
        for url in [
            "https://example.test/mcp/secret",
            "https://example.test/prefix/mcp/secret/",
            "https://example.test/%6dcp/secret",
            "https://example.test/mcp%2fsecret",
        ] {
            assert!(is_path_token_url(url), "{url}");
        }
        for url in [
            "https://example.test/mcp",
            "https://example.test/mcp/",
            "https://example.test/mcp-tools/guide",
            "https://example.test/mcp?next=/mcp/secret",
            "/local/mcp/database.db",
        ] {
            assert!(!is_path_token_url(url), "{url}");
        }
    }

    #[test]
    fn connect_rejects_relative_and_invalid_endpoint_urls() {
        let cfg = Config::default();
        for url in [
            "/mcp/secret",
            "example.test/mcp/secret",
            "file:///mcp/secret",
            "not a URL",
        ] {
            let mut a = args(&["opencode"], Scope::Project);
            a.url = Some(url.into());
            assert!(target_url(&a, &cfg).is_err(), "{url}");
        }
    }

    fn base(dir: &std::path::Path) -> PathBase {
        PathBase {
            home: dir.join("home"),
            project: dir.join("proj"),
            os: Os::Linux,
            appdata: None,
        }
    }

    /// Scratch directory for one test. Dropping the guard removes it, which
    /// also runs while a failed assertion unwinds, so no run inherits state
    /// from a previous one.
    fn tmp() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    // ── default_url ──────────────────────────────────────────

    #[test]
    fn default_url_uses_loopback_and_port_not_bind_host() {
        let c = cfg_with_port(9999);
        assert_eq!(default_url(&c), "http://127.0.0.1:9999/mcp");
    }

    #[test]
    fn default_url_prefers_public_url_and_appends_mcp() {
        let mut c = Config::default();
        c.server.public_url = Some("https://lific.example.com".into());
        assert_eq!(default_url(&c), "https://lific.example.com/mcp");
    }

    #[test]
    fn default_url_public_url_already_has_mcp() {
        let mut c = Config::default();
        c.server.public_url = Some("https://lific.example.com/mcp".into());
        assert_eq!(default_url(&c), "https://lific.example.com/mcp");
    }

    // ── resolve_clients_inner ────────────────────────────────

    fn no_picker(_: &[DetectedClient]) -> Result<Vec<String>, String> {
        panic!("picker must not be called when --client is given or stdin is not a TTY");
    }

    #[test]
    fn resolve_explicit_clients_validates_and_dedups() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let got = resolve_clients_inner(
            &["opencode".into(), "codex".into(), "opencode".into()],
            true,
            &b,
            Scope::Global,
            no_picker,
        )
        .unwrap();
        assert_eq!(got, vec!["opencode".to_string(), "codex".to_string()]);
    }

    #[test]
    fn resolve_unknown_client_errors() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let err = resolve_clients_inner(&["nope".into()], true, &b, Scope::Global, no_picker)
            .unwrap_err();
        assert!(err.contains("unknown client"));
    }

    #[test]
    fn resolve_no_client_non_tty_refuses_naming_flags() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let err = resolve_clients_inner(&[], false, &b, Scope::Global, no_picker).unwrap_err();
        assert!(err.contains("--client"), "must name --client: {err}");
        assert!(err.contains("--yes"), "must name --yes: {err}");
    }

    #[test]
    fn resolve_no_client_tty_calls_picker() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let got =
            resolve_clients_inner(&[], true, &b, Scope::Global, |_| Ok(vec!["cursor".into()]))
                .unwrap();
        assert_eq!(got, vec!["cursor".to_string()]);
    }

    // ── transport resolution (LIFIC-19) ──────────────────────

    fn no_transport_picker() -> Result<TransportMode, String> {
        panic!("picker must not be called when a transport flag is given or stdin is not a TTY")
    }

    #[test]
    fn transport_stdio_flag_wins_without_picker() {
        assert_eq!(
            resolve_transport_inner(true, false, true, no_transport_picker).unwrap(),
            TransportMode::Stdio
        );
        assert_eq!(
            resolve_transport_inner(true, false, false, no_transport_picker).unwrap(),
            TransportMode::Stdio
        );
    }

    #[test]
    fn transport_oauth_flag_wins_without_picker() {
        assert_eq!(
            resolve_transport_inner(false, true, true, no_transport_picker).unwrap(),
            TransportMode::Oauth
        );
    }

    #[test]
    fn transport_non_tty_no_flag_defaults_to_remote() {
        // The historical non-interactive default. No picker, no menu.
        assert_eq!(
            resolve_transport_inner(false, false, false, no_transport_picker).unwrap(),
            TransportMode::Remote
        );
    }

    #[test]
    fn transport_tty_no_flag_calls_picker() {
        let got = resolve_transport_inner(false, false, true, || Ok(TransportMode::Stdio)).unwrap();
        assert_eq!(got, TransportMode::Stdio);
        let got =
            resolve_transport_inner(false, false, true, || Ok(TransportMode::Remote)).unwrap();
        assert_eq!(got, TransportMode::Remote);
        let got = resolve_transport_inner(false, false, true, || Ok(TransportMode::Oauth)).unwrap();
        assert_eq!(got, TransportMode::Oauth);
    }

    fn found(installed: &[&str]) -> Vec<DetectedClient> {
        clients::all_clients()
            .iter()
            .map(|c| DetectedClient {
                id: c.id.into(),
                display: c.display.into(),
                detected: installed.contains(&c.id),
            })
            .collect()
    }

    fn ids(clients: &[DetectedClient]) -> Vec<&str> {
        clients.iter().map(|c| c.id.as_str()).collect()
    }

    #[test]
    fn the_stdio_menu_lists_only_clients_the_run_would_accept() {
        let found = found(&["claude-code", "cursor", "vscode", "codex"]);
        let (offered, left_out) = clients_to_offer(&found, true);
        assert_eq!(ids(&offered), ["opencode", "claude-code", "codex"]);
        assert_eq!(ids(&left_out), ["cursor", "vscode"]);
        assert_eq!(
            connect_the_rest(&left_out, Scope::Global).unwrap(),
            (
                "Cursor and VS Code".into(),
                "lific connect --client cursor --client vscode".into()
            )
        );
        assert_eq!(
            connect_the_rest(&left_out[..1], Scope::Project).unwrap().1,
            "lific connect --scope project --client cursor"
        );
    }

    #[test]
    fn other_transports_offer_every_client() {
        let found = found(&["cursor"]);
        let (offered, left_out) = clients_to_offer(&found, false);
        assert_eq!(offered.len(), found.len());
        assert!(left_out.is_empty());
        assert!(connect_the_rest(&left_out, Scope::Global).is_none());
    }

    #[test]
    fn the_transport_menu_starts_where_the_clients_can_connect() {
        let start = |requested: &[&str], installed: &[&str]| {
            let requested: Vec<String> = requested.iter().map(|s| s.to_string()).collect();
            starting_transport(&requested, &found(installed))
        };
        assert_eq!(start(&[], &[]), TransportMode::Stdio);
        assert_eq!(start(&[], &["cursor", "codex"]), TransportMode::Stdio);
        assert_eq!(start(&[], &["cursor", "vscode"]), TransportMode::Remote);
        assert_eq!(start(&["codex"], &["cursor"]), TransportMode::Stdio);
        // Named clients are refused together, so one is enough to need HTTP.
        assert_eq!(start(&["codex", "cursor"], &[]), TransportMode::Remote);
    }

    #[test]
    fn transport_labels_are_stable() {
        assert_eq!(TransportMode::Stdio.as_str(), "stdio");
        assert_eq!(TransportMode::Remote.as_str(), "remote");
        assert_eq!(TransportMode::Oauth.as_str(), "oauth");
    }

    #[test]
    fn run_remote_flag_and_nontty_default_agree() {
        // LIFIC-19 AC: the interactive menu and the flag/non-interactive path
        // must produce the same config for the same choice. Proving it at the
        // seam: a non-TTY run (remote default) and an explicit --stdio run
        // resolve to distinct transports, and the resolver decides them
        // deterministically without a picker.
        assert_eq!(
            resolve_transport_inner(false, false, false, no_transport_picker).unwrap(),
            TransportMode::Remote
        );
        assert_eq!(
            resolve_transport_inner(false, false, true, || Ok(TransportMode::Remote)).unwrap(),
            TransportMode::Remote
        );
    }

    // ── detection ────────────────────────────────────────────

    #[test]
    fn detect_finds_only_present_clients() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        // Create ~/.cursor/ and ~/.codex/config.toml in the injected home.
        std::fs::create_dir_all(b.home.join(".cursor")).unwrap();
        std::fs::create_dir_all(b.home.join(".codex")).unwrap();
        std::fs::write(b.home.join(".codex").join("config.toml"), "").unwrap();

        let detected = detect_clients(&b, Scope::Global);
        let by_id = |id: &str| detected.iter().find(|c| c.id == id).unwrap().detected;
        assert!(by_id("cursor"), "cursor should be detected");
        assert!(by_id("codex"), "codex should be detected");
        assert!(!by_id("gemini"), "gemini should not be detected");
        assert!(!by_id("windsurf"), "windsurf should not be detected");
    }

    // ── end-to-end run ───────────────────────────────────────

    fn args(clients: &[&str], scope: Scope) -> ConnectArgs {
        ConnectArgs {
            clients: clients.iter().map(|s| s.to_string()).collect(),
            scope,
            stdio: false,
            oauth: false,
            url: Some("http://127.0.0.1:3456/mcp".into()),
            key: Some("lific_sk-live-TESTKEY".into()),
            user: None,
            yes: true,
            dry_run: false,
            skip_agents: true,
        }
    }

    /// A single user for tests that exercise per-tool bot minting.
    fn seed_user(pool: &DbPool, username: &str, admin: bool) -> i64 {
        let conn = pool.write().unwrap();
        crate::db::queries::users::create_user(
            &conn,
            &crate::db::models::CreateUser {
                username: username.into(),
                email: format!("{username}@test.com"),
                password: "testpassword1".into(),
                display_name: None,
                is_admin: admin,
                is_bot: false,
            },
        )
        .unwrap()
        .id
    }

    fn seed_opencode_key(pool: &DbPool, expires_at: &str) -> i64 {
        let owner_id = seed_user(pool, "solo", true);
        let bot_id = {
            let conn = pool.write().unwrap();
            crate::db::queries::users::ensure_bot(&conn, owner_id, "opencode", "OpenCode")
                .unwrap()
                .id
        };
        crate::auth::create_api_key_with_expiry(
            pool,
            "opencode-solo",
            Some(expires_at),
            Some(bot_id),
        )
        .unwrap();
        pool.read()
            .unwrap()
            .query_row(
                "SELECT id FROM api_keys WHERE name = 'opencode-solo' AND revoked = 0",
                [],
                |row| row.get(0),
            )
            .unwrap()
    }

    #[test]
    fn run_writes_project_scope_configs_and_skips_no_project_clients() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let pool = db::open_memory().unwrap();
        let cfg = Config::default();
        // goose has no project path → should be skipped with a warning.
        let a = args(&["opencode", "codex", "goose"], Scope::Project);
        let result = run(&a, &cfg, &pool, &b).unwrap();

        let oc = result.outcomes.iter().find(|o| o.id == "opencode").unwrap();
        assert_eq!(oc.action.as_deref(), Some("created"));
        assert_eq!(
            oc.key.as_deref(),
            Some("lific_sk-live-TESTKEY"),
            "provided --key is used verbatim per client"
        );
        assert!(b.project.join("opencode.json").exists());

        let cx = result.outcomes.iter().find(|o| o.id == "codex").unwrap();
        assert_eq!(cx.action.as_deref(), Some("created"));
        assert_eq!(cx.key.as_deref(), Some("lific_sk-live-TESTKEY"));
        assert!(b.project.join(".codex/config.toml").exists());

        let goose = result.outcomes.iter().find(|o| o.id == "goose").unwrap();
        assert!(goose.action.is_none());
        assert!(
            goose.error.as_ref().unwrap().contains("project"),
            "goose skip should mention project scope"
        );
    }

    #[test]
    fn run_stdio_writes_absolute_db_and_no_key() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let pool = db::open_memory().unwrap();
        let mut cfg = Config::default();
        cfg.database.path = dir.join("mydb.db");
        let mut a = args(&["opencode"], Scope::Project);
        a.stdio = true;
        a.key = None;

        let result = run(&a, &cfg, &pool, &b).unwrap();
        // stdio needs no key: no per-client key on any outcome.
        assert!(
            result.outcomes.iter().all(|o| o.key.is_none()),
            "stdio needs no key"
        );

        let written = std::fs::read_to_string(b.project.join("opencode.json")).unwrap();
        let v: serde_json::Value = serde_json::from_str(&written).unwrap();
        assert_eq!(v["mcp"]["lific"]["type"], "local");
        let cmd = v["mcp"]["lific"]["command"].as_array().unwrap();
        // The db path is absolute.
        let db_arg = cmd[2].as_str().unwrap();
        assert!(
            std::path::Path::new(db_arg).is_absolute(),
            "stdio db path must be absolute, got {db_arg}"
        );
    }

    // ── LIFIC-18: stdio agent token carrier ───────────────────────────────

    #[test]
    fn run_stdio_with_owner_mints_agent_key_written_into_env() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let pool = db::open_memory().unwrap();
        let owner_id = seed_user(&pool, "solo", true);
        let mut cfg = Config::default();
        cfg.database.path = dir.join("mydb.db");
        let mut a = args(&["opencode"], Scope::Project);
        a.stdio = true;
        a.key = None;

        let result = run(&a, &cfg, &pool, &b).unwrap();

        // The outcome carries no bearer key (stdio surfaces none), but the
        // config MUST carry the minted agent token in the env field.
        assert!(result.outcomes.iter().all(|o| o.key.is_none()));

        let written = std::fs::read_to_string(b.project.join("opencode.json")).unwrap();
        let v: serde_json::Value = serde_json::from_str(&written).unwrap();
        assert_eq!(v["mcp"]["lific"]["type"], "local");
        let token = v["mcp"]["lific"]["environment"]["LIFIC_TOKEN"]
            .as_str()
            .expect("stdio config must write LIFIC_TOKEN into environment");
        assert!(token.starts_with("lific_sk-live-"), "got {token}");

        // The bot was minted as the per-tool agent owned by the operator.
        let conn = pool.read().unwrap();
        let (is_bot, owner): (bool, Option<i64>) = conn
            .query_row(
                "SELECT is_bot, owner_id FROM users WHERE username = 'opencode-solo'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert!(is_bot, "opencode-solo must be a bot");
        assert_eq!(owner, Some(owner_id), "bot must be owned by the operator");
    }

    #[test]
    fn run_stdio_openconfig_merges_with_existing_entries() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let pool = db::open_memory().unwrap();
        seed_user(&pool, "solo", true);
        let mut cfg = Config::default();
        cfg.database.path = dir.join("mydb.db");
        std::fs::create_dir_all(b.project.clone()).unwrap();
        std::fs::write(
            b.project.join("opencode.json"),
            r#"{ "mcp": { "other": { "type": "remote", "url": "http://other" } } }"#,
        )
        .unwrap();
        let mut a = args(&["opencode"], Scope::Project);
        a.stdio = true;
        a.key = None;

        let result = run(&a, &cfg, &pool, &b).unwrap();
        assert_eq!(result.outcomes[0].action.as_deref(), Some("updated"));

        let written = std::fs::read_to_string(b.project.join("opencode.json")).unwrap();
        let v: serde_json::Value = serde_json::from_str(&written).unwrap();
        // Unrelated entries survive.
        assert_eq!(v["mcp"]["other"]["url"], "http://other");
        // Lific entry has the stdio command + token env.
        assert_eq!(v["mcp"]["lific"]["type"], "local");
        assert!(
            v["mcp"]["lific"]["environment"]["LIFIC_TOKEN"]
                .as_str()
                .is_some()
        );
    }

    // ── connect idempotency / self-healing the stdio token ────────────────
    //
    // If a stdio config already lists `lific` but is MISSING the token (e.g. it
    // was written by a pre-token connect, or the env field was damaged), a
    // re-run of `connect --stdio` must mint a token and repair the entry in
    // place — reusing the same agent bot, keeping one active key, and not
    // corrupting other entries.

    #[test]
    fn run_stdio_reconnects_and_heals_a_tokenless_lific_entry() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let pool = db::open_memory().unwrap();
        seed_user(&pool, "solo", true);
        let mut cfg = Config::default();
        cfg.database.path = dir.join("mydb.db");
        std::fs::create_dir_all(b.project.clone()).unwrap();
        // A pre-existing stdio entry with NO environment/token, plus a sibling.
        std::fs::write(
            b.project.join("opencode.json"),
            r#"{ "mcp": { "lific": { "type": "local", "command": ["lific", "--db", "/abs/lific.db", "mcp"] }, "other": { "type": "remote" } } }"#,
        )
        .unwrap();
        let mut a = args(&["opencode"], Scope::Project);
        a.stdio = true;
        a.key = None;

        let result = run(&a, &cfg, &pool, &b).unwrap();
        assert_eq!(result.outcomes[0].action.as_deref(), Some("updated"));

        let v: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(b.project.join("opencode.json")).unwrap(),
        )
        .unwrap();
        // Lific entry healed: command kept, token env added.
        assert_eq!(v["mcp"]["lific"]["type"], "local");
        assert_eq!(
            v["mcp"]["lific"]["command"],
            serde_json::json!([
                "lific",
                "--db",
                dir.join("mydb.db").display().to_string(),
                "mcp"
            ])
        );
        let token = v["mcp"]["lific"]["environment"]["LIFIC_TOKEN"]
            .as_str()
            .expect("reconnect must write LIFIC_TOKEN");
        assert!(token.starts_with("lific_sk-live-"));

        // Sibling preserved.
        assert_eq!(v["mcp"]["other"]["type"], "remote");

        // The same agent bot is reused, not duplicated.
        let conn = pool.read().unwrap();
        let bots: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM users WHERE username = 'opencode-solo'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(bots, 1, "reconnect must not duplicate the agent bot");
        assert_eq!(active_key_count(&pool, "opencode-solo"), 1);
    }

    #[test]
    fn run_stdio_rerun_keeps_the_token_and_agent_stable() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let pool = db::open_memory().unwrap();
        seed_user(&pool, "solo", true);
        let mut cfg = Config::default();
        cfg.database.path = dir.join("mydb.db");
        let mut a = args(&["opencode"], Scope::Project);
        a.stdio = true;
        a.key = None;

        let _ = run(&a, &cfg, &pool, &b).unwrap();
        // Fresh connect run #2 must already be up-to-date and idempotent w.r.t.
        // the DB state: same single bot, single active key, a valid token write.
        let _ = run(&a, &cfg, &pool, &b).unwrap();
        let conn = pool.read().unwrap();
        let bots: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM users WHERE username = 'opencode-solo'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let keys: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM api_keys WHERE name = 'opencode-solo' AND revoked = 0",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(bots, 1, "no agent churn across reruns");
        assert_eq!(keys, 1, "exactly one active key across reruns");

        // The config remains well-formed and carries a live token after run #2
        // (a re-connect may rotate the key — that is a valid fresh plaintext).
        let second_v: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(b.project.join("opencode.json")).unwrap(),
        )
        .unwrap();
        let second_token = second_v["mcp"]["lific"]["environment"]["LIFIC_TOKEN"]
            .as_str()
            .expect("token must be present after rerun");
        assert!(second_token.starts_with("lific_sk-live-"));
        assert_eq!(second_v["mcp"]["lific"]["type"], "local");
    }

    #[test]
    fn run_stdio_codex_writes_env_table_in_toml() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let pool = db::open_memory().unwrap();
        seed_user(&pool, "solo", true);
        let mut cfg = Config::default();
        cfg.database.path = dir.join("mydb.db");
        let mut a = args(&["codex"], Scope::Project);
        a.stdio = true;
        a.key = None;

        let result = run(&a, &cfg, &pool, &b).unwrap();
        let outcome = &result.outcomes[0];
        assert_eq!(
            outcome.action.as_deref(),
            Some("created"),
            "codex stdio error: {:?}",
            outcome.error
        );

        let written = std::fs::read_to_string(b.project.join(".codex/config.toml")).unwrap();
        // The stdio command and the env table with LIFIC_TOKEN both land.
        assert!(
            written.contains("command = \"lific\""),
            "codex stdio must keep the lific command:\n{written}"
        );
        assert!(
            written.contains("args = [\"--db\""),
            "codex stdio must keep the db args:\n{written}"
        );
        assert!(
            written.contains("LIFIC_TOKEN"),
            "codex stdio must write LIFIC_TOKEN into env:\n{written}"
        );
        assert!(
            written.contains("lific_sk-live-"),
            "codex must carry a real minted key, not a placeholder:\n{written}"
        );
    }

    #[test]
    fn run_stdio_codex_env_merges_into_existing_config() {
        // LIFIC-18 spec: "The config write merges into an existing tool config
        // without destroying other entries." opencode covered it; this pins the
        // codex TOML merge path, which touches a different writer branch.
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let pool = db::open_memory().unwrap();
        seed_user(&pool, "solo", true);
        let mut cfg = Config::default();
        cfg.database.path = dir.join("mydb.db");
        std::fs::create_dir_all(b.project.join(".codex")).unwrap();
        std::fs::write(
            b.project.join(".codex/config.toml"),
            "model = \"gpt-5\"\n\n[mcp_servers.other]\nurl = \"http://other\"\n",
        )
        .unwrap();
        let mut a = args(&["codex"], Scope::Project);
        a.stdio = true;
        a.key = None;

        let result = run(&a, &cfg, &pool, &b).unwrap();
        assert_eq!(result.outcomes[0].action.as_deref(), Some("updated"));

        let written = std::fs::read_to_string(b.project.join(".codex/config.toml")).unwrap();
        // Unrelated config survives.
        assert!(
            written.contains("model = \"gpt-5\""),
            "user's model setting must survive:\n{written}"
        );
        assert!(
            written.contains("[mcp_servers.other]"),
            "unrelated server table must survive:\n{written}"
        );
        assert!(
            written.contains("url = \"http://other\""),
            "unrelated server's url must survive:\n{written}"
        );
        // Our entry: stdio command + token env.
        assert!(
            written.contains("command = \"lific\""),
            "codex lific command must be present:\n{written}"
        );
        assert!(
            written.contains("LIFIC_TOKEN"),
            "codex must write LIFIC_TOKEN into env on merge:\n{written}"
        );
    }

    #[test]
    fn run_dry_run_writes_nothing_but_returns_contents() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let pool = db::open_memory().unwrap();
        let cfg = Config::default();
        let mut a = args(&["cursor"], Scope::Global);
        a.dry_run = true;

        let result = run(&a, &cfg, &pool, &b).unwrap();
        let oc = &result.outcomes[0];
        assert!(oc.dry_run_contents.is_some());
        // Nothing on disk.
        assert!(!b.home.join(".cursor/mcp.json").exists());
    }

    // ── per-tool key minting (LIF-259) ───────────────────────

    /// Count active (unrevoked) keys with a given name.
    fn active_key_count(pool: &DbPool, name: &str) -> i64 {
        let conn = pool.read().unwrap();
        conn.query_row(
            "SELECT COUNT(*) FROM api_keys WHERE name = ?1 AND revoked = 0",
            rusqlite::params![name],
            |r| r.get(0),
        )
        .unwrap()
    }

    #[test]
    fn resolve_key_source_provided_is_verbatim() {
        let pool = db::open_memory().unwrap();
        let a = args(&["opencode"], Scope::Global); // provides --key
        match resolve_key_source(&a, &pool).unwrap() {
            KeySource::Provided(k) => assert_eq!(k, "lific_sk-live-TESTKEY"),
            _ => panic!("expected Provided"),
        }
    }

    #[test]
    fn provided_key_is_used_verbatim_for_all_clients() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let pool = db::open_memory().unwrap();
        let cfg = Config::default();
        // Two clients, one shared --key: both get the SAME verbatim key.
        let a = args(&["opencode", "cursor"], Scope::Global);
        let result = run(&a, &cfg, &pool, &b).unwrap();
        for id in ["opencode", "cursor"] {
            let oc = result.outcomes.iter().find(|o| o.id == id).unwrap();
            assert_eq!(oc.key.as_deref(), Some("lific_sk-live-TESTKEY"));
        }
        // Nothing was minted (no bots, no keys in the DB).
        let conn = pool.read().unwrap();
        let key_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM api_keys", [], |r| r.get(0))
            .unwrap();
        assert_eq!(key_count, 0, "--key mints nothing");
    }

    #[test]
    fn fresh_install_mints_per_tool_unassigned_keys() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let pool = db::open_memory().unwrap(); // zero users
        let cfg = Config::default();
        let mut a = args(&["opencode", "cursor"], Scope::Global);
        a.key = None; // force minting

        let result = run(&a, &cfg, &pool, &b).unwrap();
        assert_eq!(result.key_origin, Some(KeyOrigin::Unassigned));

        let oc = result.outcomes.iter().find(|o| o.id == "opencode").unwrap();
        let cur = result.outcomes.iter().find(|o| o.id == "cursor").unwrap();
        let ock = oc.key.clone().unwrap();
        let curk = cur.key.clone().unwrap();
        assert!(ock.starts_with("lific_sk-live-"));
        assert!(curk.starts_with("lific_sk-live-"));
        assert_ne!(ock, curk, "each tool gets a distinct key");

        // Keys are named just after the tool, and unassigned (user_id NULL).
        let conn = pool.read().unwrap();
        for name in ["opencode", "cursor"] {
            let uid: Option<i64> = conn
                .query_row(
                    "SELECT user_id FROM api_keys WHERE name = ?1",
                    rusqlite::params![name],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(uid, None, "{name} key must be unassigned");
        }
        // Each config file contains its own key.
        let oc_body =
            std::fs::read_to_string(b.home.join(".config/opencode/opencode.json")).unwrap();
        assert!(oc_body.contains(&ock));
        let cur_body = std::fs::read_to_string(b.home.join(".cursor/mcp.json")).unwrap();
        assert!(cur_body.contains(&curk));
    }

    #[test]
    fn single_user_mints_per_tool_bots_owned_by_them() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let pool = db::open_memory().unwrap();
        let owner_id = seed_user(&pool, "solo", true);
        let cfg = Config::default();
        let mut a = args(&["opencode", "cursor"], Scope::Global);
        a.key = None;

        let result = run(&a, &cfg, &pool, &b).unwrap();
        assert_eq!(result.key_origin, Some(KeyOrigin::Bot));

        let ock = result
            .outcomes
            .iter()
            .find(|o| o.id == "opencode")
            .unwrap()
            .key
            .clone()
            .unwrap();
        let curk = result
            .outcomes
            .iter()
            .find(|o| o.id == "cursor")
            .unwrap()
            .key
            .clone()
            .unwrap();
        assert_ne!(ock, curk, "each tool gets a distinct plaintext");

        let conn = pool.read().unwrap();
        // Two bots: `opencode-solo` and `cursor-solo`, correct display names,
        // owned by the human.
        for (username, display) in [("opencode-solo", "OpenCode"), ("cursor-solo", "Cursor")] {
            let (is_bot, owner, dn): (bool, Option<i64>, String) = conn
                .query_row(
                    "SELECT is_bot, owner_id, display_name FROM users WHERE username = ?1",
                    rusqlite::params![username],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .unwrap();
            assert!(is_bot, "{username} must be a bot");
            assert_eq!(owner, Some(owner_id), "{username} must be owned by solo");
            assert_eq!(dn, display, "{username} display name must match web UI");
        }
        // One active key per bot, each assigned to the right bot.
        assert_eq!(active_key_count(&pool, "opencode-solo"), 1);
        assert_eq!(active_key_count(&pool, "cursor-solo"), 1);
    }

    #[test]
    fn rerun_rotates_both_tool_keys_without_error() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let pool = db::open_memory().unwrap();
        seed_user(&pool, "solo", true);
        let cfg = Config::default();
        let mut a = args(&["opencode", "cursor"], Scope::Global);
        a.key = None;

        let first = run(&a, &cfg, &pool, &b).unwrap();
        let ock1 = first
            .outcomes
            .iter()
            .find(|o| o.id == "opencode")
            .unwrap()
            .key
            .clone()
            .unwrap();

        // Re-run: must succeed and rotate (fresh plaintext), still one active
        // key per bot.
        let second = run(&a, &cfg, &pool, &b).unwrap();
        let ock2 = second
            .outcomes
            .iter()
            .find(|o| o.id == "opencode")
            .unwrap()
            .key
            .clone()
            .unwrap();
        assert_ne!(ock1, ock2, "re-run must rotate the opencode key");
        assert_eq!(active_key_count(&pool, "opencode-solo"), 1);
        assert_eq!(active_key_count(&pool, "cursor-solo"), 1);
    }

    fn assert_expired_key_reconnect_does_not_write_config(stdio: bool) {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let pool = db::open_memory().unwrap();
        let existing_key_id = seed_opencode_key(&pool, "2000-01-01T00:00:00Z");
        let cfg = Config::default();
        let config_path = b.home.join(".config/opencode/opencode.json");
        std::fs::create_dir_all(config_path.parent().unwrap()).unwrap();
        let initial_config = if stdio {
            r#"{ "mcp": { "lific": { "type": "local", "environment": { "LIFIC_TOKEN": "expired" } }, "other": { "type": "remote" } } }"#
        } else {
            r#"{ "mcp": { "lific": { "type": "remote", "url": "http://old/mcp", "headers": { "Authorization": "Bearer expired" } }, "other": { "type": "remote" } } }"#
        };
        std::fs::write(&config_path, initial_config).unwrap();

        let mut a = args(&["opencode"], Scope::Global);
        a.key = None;
        a.stdio = stdio;
        let result = run(&a, &cfg, &pool, &b).unwrap();

        let outcome = &result.outcomes[0];
        assert!(
            outcome.action.is_none(),
            "expired key must not be installed"
        );
        let error = outcome
            .error
            .as_deref()
            .expect("expired key must be reported");
        assert!(error.contains("expired"), "got: {error}");
        assert!(error.contains("opencode-solo"), "got: {error}");
        assert!(error.contains("lific key revoke"), "got: {error}");
        assert_eq!(
            std::fs::read_to_string(&config_path).unwrap(),
            initial_config
        );
        assert_eq!(active_key_count(&pool, "opencode-solo"), 1);
        let current_key_id = pool
            .read()
            .unwrap()
            .query_row(
                "SELECT id FROM api_keys WHERE name = 'opencode-solo' AND revoked = 0",
                [],
                |row| row.get::<_, i64>(0),
            )
            .unwrap();
        assert_eq!(
            current_key_id, existing_key_id,
            "expired key is not replaced"
        );
    }

    #[test]
    fn run_remote_rejects_expired_tool_key_without_overwriting_config() {
        assert_expired_key_reconnect_does_not_write_config(false);
    }

    #[test]
    fn run_stdio_rejects_expired_tool_key_without_overwriting_config() {
        assert_expired_key_reconnect_does_not_write_config(true);
    }

    #[test]
    fn run_reconnect_rotates_future_expiring_key_and_preserves_expiry() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let pool = db::open_memory().unwrap();
        let expires_at = "2999-12-31T23:59:59Z";
        let old_key_id = seed_opencode_key(&pool, expires_at);
        let cfg = Config::default();
        let config_path = b.home.join(".config/opencode/opencode.json");
        std::fs::create_dir_all(config_path.parent().unwrap()).unwrap();
        std::fs::write(
            &config_path,
            r#"{ "mcp": { "lific": { "type": "remote", "url": "http://old/mcp", "headers": { "Authorization": "Bearer stale" } } } }"#,
        )
        .unwrap();
        let mut a = args(&["opencode"], Scope::Global);
        a.key = None;

        let result = run(&a, &cfg, &pool, &b).unwrap();

        let outcome = &result.outcomes[0];
        let token = outcome.key.as_deref().expect("future key is returned");
        assert!(outcome.error.is_none(), "got: {:?}", outcome.error);
        assert_eq!(outcome.action.as_deref(), Some("updated"));
        assert!(token.starts_with("lific_sk-live-"));
        let written: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&config_path).unwrap()).unwrap();
        assert_eq!(
            written["mcp"]["lific"]["headers"]["Authorization"],
            format!("Bearer {token}")
        );
        let stored_expiry = pool
            .read()
            .unwrap()
            .query_row(
                "SELECT expires_at FROM api_keys WHERE name = 'opencode-solo' AND revoked = 0",
                [],
                |row| row.get::<_, Option<String>>(0),
            )
            .unwrap();
        assert_eq!(stored_expiry.as_deref(), Some(expires_at));
        let new_key_id = pool
            .read()
            .unwrap()
            .query_row(
                "SELECT id FROM api_keys WHERE name = 'opencode-solo' AND revoked = 0",
                [],
                |row| row.get::<_, i64>(0),
            )
            .unwrap();
        assert_ne!(new_key_id, old_key_id, "future key was rotated");
    }

    // ── reconnect healing, all transports (idempotency) ────────────────────
    //
    // The same self-healing expectation as the stdio case, applied to remote
    // (API-key) and OAuth: re-running connect over an existing lific entry
    // repairs it in place, mints/asserts the right credential state, reuses the
    // agent bot, and never duplicates entries or keys.

    #[test]
    fn run_remote_reconnects_and_heals_a_stale_lific_entry() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let pool = db::open_memory().unwrap();
        seed_user(&pool, "solo", true);
        let cfg = Config::default();
        std::fs::create_dir_all(b.home.join(".config/opencode")).unwrap();
        // A pre-existing **remote** (API-key) entry pointing at a stale URL with
        // a bogus key that no longer exists in the DB.
        std::fs::write(
            b.home.join(".config/opencode/opencode.json"),
            r#"{ "mcp": { "lific": { "type": "remote", "url": "http://stale/mcp", "headers": { "Authorization": "Bearer lific_sk-live-STALE" } } } }"#,
        )
        .unwrap();
        let mut a = args(&["opencode"], Scope::Global);
        a.key = None;
        a.url = Some("http://127.0.0.1:3456/mcp".into());

        let result = run(&a, &cfg, &pool, &b).unwrap();
        assert_eq!(result.outcomes[0].action.as_deref(), Some("updated"));

        let v: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(b.home.join(".config/opencode/opencode.json")).unwrap(),
        )
        .unwrap();
        // Healed: url corrected, a real minted key present.
        assert_eq!(v["mcp"]["lific"]["url"], "http://127.0.0.1:3456/mcp");
        let auth = v["mcp"]["lific"]["headers"]["Authorization"]
            .as_str()
            .expect("remote reconnect must write an Authorization header");
        assert!(auth.starts_with("Bearer lific_sk-live-"), "got {auth}");

        // The stale key is gone; one live bot key remains; one agent bot.
        assert_eq!(active_key_count(&pool, "opencode-solo"), 1);
        let conn = pool.read().unwrap();
        let bots: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM users WHERE username = 'opencode-solo'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(bots, 1, "remote reconnect must not duplicate the bot");
    }

    #[test]
    fn run_oauth_reconnects_and_heals_a_stale_lific_entry() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let pool = db::open_memory().unwrap();
        seed_user(&pool, "solo", true);
        let cfg = Config::default();
        std::fs::create_dir_all(b.home.join(".config/opencode")).unwrap();
        // A pre-existing entry with a wrong URL and a stale bearer header.
        std::fs::write(
            b.home.join(".config/opencode/opencode.json"),
            r#"{ "mcp": { "lific": { "type": "remote", "url": "http://old/", "headers": { "Authorization": "Bearer gone" } } } }"#,
        )
        .unwrap();
        let mut a = args(&["opencode"], Scope::Global);
        a.key = None;
        a.oauth = true;
        a.url = Some("http://127.0.0.1:3456/mcp".into());

        let result = run(&a, &cfg, &pool, &b).unwrap();
        assert_eq!(result.outcomes[0].action.as_deref(), Some("updated"));

        // Healed: correct URL and NO headers (OAuth headerless).
        let v: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(b.home.join(".config/opencode/opencode.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(v["mcp"]["lific"]["url"], "http://127.0.0.1:3456/mcp");
        assert!(
            v["mcp"]["lific"].get("headers").is_none(),
            "oauth reconnect must drop the stale Authorization header"
        );

        // OAuth mints nothing, so the DB stays untouched.
        let conn = pool.read().unwrap();
        let keys: i64 = conn
            .query_row("SELECT COUNT(*) FROM api_keys", [], |r| r.get(0))
            .unwrap();
        assert_eq!(keys, 0, "oauth reconnects mint no keys");
    }

    #[test]
    fn explicit_user_owns_the_bots() {
        let pool = db::open_memory().unwrap();
        let alice = seed_user(&pool, "alice", false);
        let _bob = seed_user(&pool, "bob", false);

        let mut a = args(&["opencode"], Scope::Global);
        a.key = None;
        a.user = Some("alice".into());

        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let cfg = Config::default();
        let result = run(&a, &cfg, &pool, &b).unwrap();
        assert_eq!(result.key_origin, Some(KeyOrigin::Bot));

        let conn = pool.read().unwrap();
        let owner: Option<i64> = conn
            .query_row(
                "SELECT owner_id FROM users WHERE username = 'opencode-alice'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(owner, Some(alice), "explicit --user must own the bot");
    }

    #[test]
    fn multiple_users_no_user_flag_errors_with_guidance() {
        let pool = db::open_memory().unwrap();
        seed_user(&pool, "a", false);
        seed_user(&pool, "b", false);
        let mut a = args(&["opencode"], Scope::Global);
        a.key = None;
        let err = resolve_key_source(&a, &pool).unwrap_err();
        assert!(err.contains("--user"), "must guide toward --user: {err}");
    }

    #[test]
    fn stdio_owner_failures_preserve_the_registration_and_bound_token() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let pool = db::open_memory().unwrap();
        seed_user(&pool, "alice", false);
        seed_user(&pool, "bob", false);
        let mut cfg = Config::default();
        cfg.database.path = dir.join("mydb.db");
        let mut a = args(&["opencode"], Scope::Project);
        a.stdio = true;
        a.key = None;

        a.user = Some("alice".into());
        run(&a, &cfg, &pool, &b).unwrap();
        let path = b.project.join("opencode.json");
        let before = std::fs::read(&path).unwrap();
        let config: serde_json::Value = serde_json::from_slice(&before).unwrap();
        let token = config["mcp"]["lific"]["environment"]["LIFIC_TOKEN"]
            .as_str()
            .unwrap();
        a.skip_agents = false;
        for owner in [Some("alcie"), None, Some("opencode-alice")] {
            a.user = owner.map(String::from);
            let error = run(&a, &cfg, &pool, &b).unwrap_err();
            assert!(error.contains("--user"), "{error}");
            assert!(std::fs::read(&path).unwrap() == before);
            assert!(!b.project.join("AGENTS.md").exists());
            let agent = crate::auth::resolve_api_key_user(&pool, token)
                .unwrap()
                .unwrap();
            assert_eq!(agent.username, "opencode-alice");
        }
    }

    #[test]
    fn stdio_rejects_a_missing_token_carrier_or_blank_key_before_any_write() {
        let guard = tmp();
        let b = base(guard.path());
        let pool = db::open_memory().unwrap();
        seed_user(&pool, "alice", true);
        let mut a = args(&["opencode", "cursor"], Scope::Project);
        a.stdio = true;
        a.key = None;
        let error = run(&a, &Config::default(), &pool, &b).unwrap_err();
        assert!(error.contains("LIFIC_TOKEN"), "{error}");
        a.clients.pop();
        a.key = Some("  ".into());
        assert!(run(&a, &Config::default(), &pool, &b).is_err());
        assert!(!b.project.join("opencode.json").exists());
        assert!(!crate::auth::has_any_keys(&pool));
    }

    // ── --oauth mode (LIF-259) ───────────────────────────────

    #[test]
    fn oauth_writes_headerless_opencode_and_mints_nothing() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let pool = db::open_memory().unwrap();
        seed_user(&pool, "solo", true); // a human exists — must still not mint
        let cfg = Config::default();
        let mut a = args(&["opencode"], Scope::Global);
        a.key = None;
        a.oauth = true;

        let result = run(&a, &cfg, &pool, &b).unwrap();
        assert!(result.oauth);

        let oc = result.outcomes.iter().find(|o| o.id == "opencode").unwrap();
        assert_eq!(oc.action.as_deref(), Some("created"));
        assert!(oc.key.is_none(), "oauth writes no key");
        assert_eq!(oc.auth_hint.as_deref(), Some("opencode mcp auth lific"));

        // The written config has a url and NO headers key at all.
        let body = std::fs::read_to_string(b.home.join(".config/opencode/opencode.json")).unwrap();
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["mcp"]["lific"]["url"], "http://127.0.0.1:3456/mcp");
        assert!(
            v["mcp"]["lific"].get("headers").is_none(),
            "oauth opencode config must have no headers key: {body}"
        );

        // Zero keys and zero bots created.
        let conn = pool.read().unwrap();
        let keys: i64 = conn
            .query_row("SELECT COUNT(*) FROM api_keys", [], |r| r.get(0))
            .unwrap();
        let bots: i64 = conn
            .query_row("SELECT COUNT(*) FROM users WHERE is_bot = 1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(keys, 0, "oauth mints no keys");
        assert_eq!(bots, 0, "oauth creates no bots");
    }

    #[test]
    fn oauth_codex_toml_has_url_and_no_bearer_env_var() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let pool = db::open_memory().unwrap();
        let cfg = Config::default();
        let mut a = args(&["codex"], Scope::Global);
        a.key = None;
        a.oauth = true;

        run(&a, &cfg, &pool, &b).unwrap();
        let body = std::fs::read_to_string(b.home.join(".codex/config.toml")).unwrap();
        let doc: toml_edit::DocumentMut = body.parse().unwrap();
        assert_eq!(
            doc["mcp_servers"]["lific"]["url"].as_str(),
            Some("http://127.0.0.1:3456/mcp")
        );
        assert!(
            doc["mcp_servers"]["lific"]
                .get("bearer_token_env_var")
                .is_none(),
            "oauth codex must not set bearer_token_env_var: {body}"
        );
    }

    #[test]
    fn oauth_skips_incapable_clients_with_note() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let pool = db::open_memory().unwrap();
        let cfg = Config::default();
        let mut a = args(&["opencode", "goose", "claude-desktop"], Scope::Global);
        a.key = None;
        a.oauth = true;

        let result = run(&a, &cfg, &pool, &b).unwrap();
        for id in ["goose", "claude-desktop"] {
            let oc = result.outcomes.iter().find(|o| o.id == id).unwrap();
            assert!(oc.action.is_none(), "{id} must be skipped, not written");
            assert!(
                oc.error
                    .as_ref()
                    .unwrap()
                    .contains("does not support --oauth"),
                "{id} skip must explain why"
            );
            assert!(!oc.notes.is_empty(), "{id} must carry an explanatory note");
        }
        // opencode still went through.
        let oc = result.outcomes.iter().find(|o| o.id == "opencode").unwrap();
        assert_eq!(oc.action.as_deref(), Some("created"));
    }

    #[test]
    fn oauth_and_stdio_conflict_errors() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let pool = db::open_memory().unwrap();
        let cfg = Config::default();
        let mut a = args(&["opencode"], Scope::Global);
        a.key = None;
        a.oauth = true;
        a.stdio = true;
        let err = run(&a, &cfg, &pool, &b).unwrap_err();
        assert!(err.contains("--oauth") && err.contains("--stdio"));
    }

    #[test]
    fn oauth_and_key_conflict_errors() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        let pool = db::open_memory().unwrap();
        let cfg = Config::default();
        let mut a = args(&["opencode"], Scope::Global); // provides --key
        a.oauth = true;
        let err = run(&a, &cfg, &pool, &b).unwrap_err();
        assert!(err.contains("--oauth") && err.contains("--key"));
    }

    // ── AGENTS.md integration ────────────────────────────────

    #[test]
    fn run_writes_agents_md_in_project_scope_when_yes() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        std::fs::create_dir_all(&b.project).unwrap();
        let pool = db::open_memory().unwrap();
        let cfg = Config::default();
        let mut a = args(&["opencode"], Scope::Project);
        a.skip_agents = false; // allow it

        let result = run(&a, &cfg, &pool, &b).unwrap();
        assert!(result.agents_md.is_some());
        assert!(b.project.join("AGENTS.md").exists());
        let content = std::fs::read_to_string(b.project.join("AGENTS.md")).unwrap();
        assert!(content.contains("lific:begin"));
    }

    #[test]
    fn run_skip_agents_writes_no_agents_md() {
        let guard = tmp();
        let dir = guard.path();
        let b = base(dir);
        std::fs::create_dir_all(&b.project).unwrap();
        let pool = db::open_memory().unwrap();
        let cfg = Config::default();
        let a = args(&["opencode"], Scope::Project); // skip_agents = true
        let result = run(&a, &cfg, &pool, &b).unwrap();
        assert!(result.agents_md.is_none());
        assert!(!b.project.join("AGENTS.md").exists());
    }

    // ── failed reconnects keep the working connection (LIF-539) ─────────

    /// Test hooks inside `mint_and_publish`'s transaction: one runs just
    /// before the staged config is published, one just before the commit.
    pub(crate) mod faults {
        use std::cell::RefCell;

        type Hook = Box<dyn FnOnce(&rusqlite::Transaction<'_>)>;

        thread_local! {
            static BEFORE_PUBLISH: RefCell<Option<Hook>> = RefCell::new(None);
            static BEFORE_COMMIT: RefCell<Option<Hook>> = RefCell::new(None);
        }

        pub(crate) fn on_publish(hook: impl FnOnce(&rusqlite::Transaction<'_>) + 'static) {
            BEFORE_PUBLISH.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
        }

        pub(crate) fn on_commit(hook: impl FnOnce(&rusqlite::Transaction<'_>) + 'static) {
            BEFORE_COMMIT.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
        }

        /// Make this transaction's COMMIT fail: a deferred foreign key that
        /// is violated is only checked at commit, which then refuses and
        /// leaves SQLite to roll the whole transaction back.
        pub(crate) fn fail_commit() {
            on_commit(|tx| {
                tx.execute_batch(
                    "CREATE TEMP TABLE IF NOT EXISTS fault_parent (id INTEGER PRIMARY KEY);
                     CREATE TEMP TABLE IF NOT EXISTS fault_child (
                         parent INTEGER REFERENCES fault_parent(id) DEFERRABLE INITIALLY DEFERRED
                     );
                     INSERT INTO fault_child (parent) VALUES (42);",
                )
                .unwrap();
            });
        }

        pub(crate) fn before_publish(tx: &rusqlite::Transaction<'_>) {
            if let Some(hook) = BEFORE_PUBLISH.with(|slot| slot.borrow_mut().take()) {
                hook(tx);
            }
        }

        pub(crate) fn before_commit(tx: &rusqlite::Transaction<'_>) {
            if let Some(hook) = BEFORE_COMMIT.with(|slot| slot.borrow_mut().take()) {
                hook(tx);
            }
        }

        pub(crate) fn clear() {
            BEFORE_PUBLISH.with(|slot| slot.borrow_mut().take());
            BEFORE_COMMIT.with(|slot| slot.borrow_mut().take());
            crate::cli::connect::writer::faults::clear();
        }
    }

    /// (id, key_hash, key_id, user_id, expires_at, revoked).
    type KeyRow = (i64, String, String, Option<i64>, Option<String>, bool);

    /// Everything a failed reconnect must leave exactly as it was.
    #[derive(Debug, PartialEq)]
    struct ConnState {
        config: Option<Vec<u8>>,
        #[cfg(unix)]
        config_mode: Option<u32>,
        /// (id, key_hash, key_id, user_id, expires_at, revoked) per key row.
        keys: Vec<KeyRow>,
        bots: Vec<(i64, String)>,
    }

    fn snapshot(pool: &DbPool, config: &std::path::Path) -> ConnState {
        let conn = pool.read().unwrap();
        let mut keys = conn
            .prepare(
                "SELECT id, key_hash, key_id, user_id, expires_at, revoked FROM api_keys
                 ORDER BY id",
            )
            .unwrap();
        let keys = keys
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let mut bots = conn
            .prepare("SELECT id, username FROM users WHERE is_bot = 1 ORDER BY id")
            .unwrap();
        let bots = bots
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        ConnState {
            config: std::fs::read(config).ok(),
            #[cfg(unix)]
            config_mode: std::fs::metadata(config).ok().map(|m| {
                use std::os::unix::fs::PermissionsExt;
                m.permissions().mode() & 0o777
            }),
            keys,
            bots,
        }
    }

    /// A tool already connected through a bot, with a key that expires in
    /// the future, and the config `connect` wrote for it.
    struct Connected {
        _guard: tempfile::TempDir,
        base: PathBase,
        pool: DbPool,
        cfg: Config,
        args: ConnectArgs,
        config: PathBuf,
        key: String,
        bot_id: i64,
    }

    const FUTURE_EXPIRY: &str = "2999-12-31T23:59:59Z";

    fn connected() -> Connected {
        faults::clear();
        let guard = tmp();
        let base = base(guard.path());
        let pool = db::open_memory().unwrap();
        seed_user(&pool, "solo", true);
        let cfg = Config::default();
        let mut args = args(&["opencode"], Scope::Global);
        args.key = None;
        let first = run(&args, &cfg, &pool, &base).unwrap();
        let key = first.outcomes[0]
            .key
            .clone()
            .expect("first connect mints a key");
        // A bounded key: the expiry is one of the properties a failed
        // reconnect must not lose.
        pool.write()
            .unwrap()
            .execute(
                "UPDATE api_keys SET expires_at = ?1 WHERE name = 'opencode-solo'",
                [FUTURE_EXPIRY],
            )
            .unwrap();
        let bot_id = pool
            .read()
            .unwrap()
            .query_row(
                "SELECT id FROM users WHERE username = 'opencode-solo'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        Connected {
            config: base.home.join(".config/opencode/opencode.json"),
            _guard: guard,
            base,
            pool,
            cfg,
            args,
            key,
            bot_id,
        }
    }

    fn key_user(pool: &DbPool, key: &str) -> Option<i64> {
        crate::auth::resolve_api_key_user(pool, key)
            .ok()
            .flatten()
            .map(|user| user.id)
    }

    fn no_staging_left(dir: &std::path::Path) {
        let leftovers: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(".lific-config-"))
            .collect();
        assert!(leftovers.is_empty(), "staging left behind: {leftovers:?}");
    }

    /// Run a reconnect expected to fail, and check that the tool's existing
    /// connection survived it untouched: same config bytes and mode, same key
    /// row (credential, binding, expiry), the old key still authenticates as
    /// the bot, and no second key exists.
    fn assert_failed_reconnect_keeps_connection(c: &Connected) -> ClientOutcome {
        let before = snapshot(&c.pool, &c.config);
        let mut result = run(&c.args, &c.cfg, &c.pool, &c.base).unwrap();
        faults::clear();
        let outcome = result.outcomes.remove(0);
        assert!(outcome.action.is_none(), "reconnect must fail: {outcome:?}");
        assert!(outcome.key.is_none(), "a failed reconnect surfaces no key");
        assert_eq!(snapshot(&c.pool, &c.config), before);
        assert_eq!(key_user(&c.pool, &c.key), Some(c.bot_id));
        assert_eq!(active_key_count(&c.pool, "opencode-solo"), 1);
        no_staging_left(c.config.parent().unwrap());
        outcome
    }

    #[test]
    fn failed_reconnect_on_unparseable_config_keeps_connection() {
        let c = connected();
        let original = std::fs::read_to_string(&c.config).unwrap();
        std::fs::write(&c.config, format!("// edited by hand\n{original}")).unwrap();
        let outcome = assert_failed_reconnect_keeps_connection(&c);
        assert!(
            outcome.error.as_deref().unwrap().contains("not valid JSON"),
            "{outcome:?}"
        );
        let snippet = outcome.manual_snippet.unwrap();
        assert!(snippet.contains("<LIFIC_API_KEY>"));
        assert!(!snippet.contains("lific_sk-"));
    }

    #[test]
    fn failed_reconnect_on_staging_write_keeps_connection() {
        let c = connected();
        writer::faults::arm(writer::Fault::StageWrite);
        let outcome = assert_failed_reconnect_keeps_connection(&c);
        assert!(outcome.error.as_deref().unwrap().contains("injected"));
    }

    #[test]
    fn failed_reconnect_on_rename_keeps_connection() {
        let c = connected();
        writer::faults::arm(writer::Fault::Rename);
        let outcome = assert_failed_reconnect_keeps_connection(&c);
        assert!(
            outcome
                .error
                .as_deref()
                .unwrap()
                .contains("failed to finalize"),
            "{outcome:?}"
        );
    }

    /// The rename already happened when the directory sync fails: the
    /// original file has to be put back and the rotation rolled back.
    #[test]
    fn failed_reconnect_on_late_directory_sync_keeps_connection() {
        let c = connected();
        writer::faults::arm(writer::Fault::SyncParent);
        let outcome = assert_failed_reconnect_keeps_connection(&c);
        assert!(
            outcome.error.as_deref().unwrap().contains("failed to sync"),
            "{outcome:?}"
        );
    }

    /// The new config is live and the key rotated in the transaction when
    /// the commit fails: SQLite rolls the rotation back and the original
    /// config is restored.
    #[test]
    fn failed_reconnect_on_commit_keeps_connection() {
        let c = connected();
        faults::fail_commit();
        let outcome = assert_failed_reconnect_keeps_connection(&c);
        let error = outcome.error.as_deref().unwrap();
        assert!(error.contains("could not save the new key"), "{error}");
        assert!(error.contains("left as they were"), "{error}");
    }

    /// If even putting the original back fails, the original is not thrown
    /// away: the error names where it was kept, and the key is untouched.
    #[test]
    fn failed_restore_after_failed_commit_keeps_the_original_on_disk() {
        let c = connected();
        let before = snapshot(&c.pool, &c.config);
        faults::fail_commit();
        writer::faults::arm(writer::Fault::Restore);
        let result = run(&c.args, &c.cfg, &c.pool, &c.base).unwrap();
        faults::clear();
        let error = result.outcomes[0].error.clone().unwrap();
        assert!(error.contains("could not restore"), "{error}");
        assert!(error.contains("The existing key still works"), "{error}");
        let saved = error
            .split("the previous file is saved at ")
            .nth(1)
            .and_then(|rest| rest.split(". The existing key").next())
            .expect("error names the saved original");
        assert_eq!(std::fs::read(saved).ok(), before.config);
        assert_eq!(snapshot(&c.pool, &c.config).keys, before.keys);
        assert_eq!(key_user(&c.pool, &c.key), Some(c.bot_id));
    }

    /// Another writer edits the config while this reconnect holds the key
    /// rotation open: the reconnect refuses instead of overwriting the edit,
    /// and its rotation rolls back.
    #[test]
    fn reconnect_refuses_a_config_changed_under_it() {
        let c = connected();
        let keys_before = snapshot(&c.pool, &c.config).keys;
        let config = c.config.clone();
        let edited = r#"{ "mcp": { "other": { "type": "remote", "url": "http://other" } } }"#;
        faults::on_publish(move |_| std::fs::write(&config, edited).unwrap());
        let result = run(&c.args, &c.cfg, &c.pool, &c.base).unwrap();
        faults::clear();
        let error = result.outcomes[0].error.clone().unwrap();
        assert!(error.contains("changed while connecting"), "{error}");
        assert_eq!(std::fs::read_to_string(&c.config).unwrap(), edited);
        assert_eq!(snapshot(&c.pool, &c.config).keys, keys_before);
        assert_eq!(key_user(&c.pool, &c.key), Some(c.bot_id));
        no_staging_left(c.config.parent().unwrap());
    }

    /// A first install that fails late leaves nothing behind: no bot, no
    /// key, no config file and none of the directories it created.
    #[test]
    fn failed_first_install_leaves_no_orphans() {
        enum Late {
            Sync,
            Commit,
        }
        for (late, fresh) in [
            (Late::Sync, false),
            (Late::Commit, false),
            (Late::Sync, true),
            (Late::Commit, true),
        ] {
            faults::clear();
            let guard = tmp();
            let b = base(guard.path());
            let pool = db::open_memory().unwrap();
            if !fresh {
                seed_user(&pool, "solo", true);
            }
            let cfg = Config::default();
            let mut a = args(&["opencode"], Scope::Global);
            a.key = None;
            match late {
                Late::Sync => writer::faults::arm(writer::Fault::SyncParent),
                Late::Commit => faults::fail_commit(),
            }
            let result = run(&a, &cfg, &pool, &b).unwrap();
            faults::clear();
            assert!(result.outcomes[0].action.is_none());
            assert!(result.outcomes[0].error.is_some());
            let after = snapshot(&pool, &b.home.join(".config/opencode/opencode.json"));
            assert!(after.keys.is_empty(), "no key may survive: {after:?}");
            assert!(after.bots.is_empty(), "no bot may survive: {after:?}");
            assert!(!b.home.exists(), "created directories must be removed");
        }
    }

    #[test]
    fn successful_reconnect_replaces_the_key_and_keeps_its_properties() {
        let c = connected();
        let result = run(&c.args, &c.cfg, &c.pool, &c.base).unwrap();
        let outcome = &result.outcomes[0];
        assert_eq!(outcome.action.as_deref(), Some("updated"), "{outcome:?}");
        let new_key = outcome.key.clone().unwrap();
        assert_ne!(new_key, c.key);
        // Exactly one working key: the new one, still the bot's, still bounded.
        assert_eq!(key_user(&c.pool, &new_key), Some(c.bot_id));
        assert_eq!(key_user(&c.pool, &c.key), None, "old key stops working");
        assert_eq!(active_key_count(&c.pool, "opencode-solo"), 1);
        let after = snapshot(&c.pool, &c.config);
        assert_eq!(after.keys.len(), 1);
        assert_eq!(after.keys[0].3, Some(c.bot_id));
        assert_eq!(after.keys[0].4.as_deref(), Some(FUTURE_EXPIRY));
        let written: serde_json::Value =
            serde_json::from_slice(after.config.as_deref().unwrap()).unwrap();
        assert_eq!(
            written["mcp"]["lific"]["headers"]["Authorization"],
            format!("Bearer {new_key}")
        );
        #[cfg(unix)]
        assert_eq!(after.config_mode, Some(0o600));
        no_staging_left(c.config.parent().unwrap());
    }

    /// `lific key rotate` (the intentional rotation path) shares the
    /// transactional body connect now uses and keeps binding and expiry.
    #[test]
    fn intentional_rotation_keeps_binding_and_expiry() {
        let c = connected();
        let rotated = crate::auth::rotate_api_key(&c.pool, "opencode-solo").unwrap();
        assert_eq!(key_user(&c.pool, &rotated), Some(c.bot_id));
        assert_eq!(key_user(&c.pool, &c.key), None);
        let after = snapshot(&c.pool, &c.config);
        assert_eq!(after.keys.len(), 1);
        assert_eq!(after.keys[0].4.as_deref(), Some(FUTURE_EXPIRY));
    }
}
