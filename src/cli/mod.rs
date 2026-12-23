pub mod agents_md;
pub mod bind;
pub mod connect;
pub mod credentials;
pub mod doctor;
pub mod exec;
pub mod git_hook;
pub mod http;
pub mod import;
pub mod instance;
pub mod key;
pub mod login;
pub mod mcp_instances;
pub mod mcp_proxy;
pub mod member;
pub mod render;
pub mod service;
pub mod term;
#[cfg(test)]
pub(crate) mod test_env;
pub mod tool;
pub mod ui;
pub mod user;
pub mod weblinks;

use clap::{Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("--api-key was provided but empty")]
pub(super) struct EmptyHttpCredential;

#[derive(Debug, thiserror::Error)]
pub(super) enum HttpCredentialError {
    #[error(transparent)]
    Empty(#[from] EmptyHttpCredential),
    #[error("failed to load stored credential: {0}")]
    Stored(#[from] credentials::PlaintextCredentialFileError),
}

#[must_use = "iterate over the non-empty CSV values"]
pub(super) fn split_csv(value: &str) -> impl Iterator<Item = &str> {
    value
        .split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

/// Parse a `--labels` value into the owned list both backends put on a
/// request. LIF-374: the HTTP backend used to borrow into its own request
/// struct; it now fills the same `db::models` types the SQL backend does, so
/// there is one parser and one shape.
#[must_use = "use the parsed label values"]
pub(super) fn owned_labels(value: Option<&str>) -> Option<Vec<String>> {
    value.map(|value| split_csv(value).map(str::to_owned).collect())
}

/// LIF-147: `--assign a,b` or `--unassign` as the assignment the API takes.
/// `None` leaves it unchanged; `Some([])` clears it.
pub(super) fn assignment_arg(assign: Option<&str>, unassign: bool) -> Option<Vec<String>> {
    if unassign {
        return Some(Vec::new());
    }
    owned_labels(assign)
}

/// Whether `--url` was typed for `lific mcp`, rather than arriving from
/// `LIFIC_URL`.
///
/// The `mcp` subcommand's `--url` shares an id with the global one, so
/// `Command::Mcp { url }` is populated by an exported `LIFIC_URL` too. That is
/// right for `--remote` and wrong for `--instances`, which must refuse a
/// conflicting flag without refusing to start under an exported variable.
#[must_use]
pub(crate) fn mcp_url_was_explicit(matches: &clap::ArgMatches) -> bool {
    matches
        .subcommand_matches("mcp")
        .and_then(|mcp| mcp.value_source("url"))
        == Some(clap::parser::ValueSource::CommandLine)
}

#[must_use = "use the resolved HTTP credential"]
pub(super) fn resolve_http_credential(
    explicit: Option<&str>,
    stored: impl FnOnce() -> Result<Option<String>, credentials::PlaintextCredentialFileError>,
) -> Result<Option<String>, HttpCredentialError> {
    match explicit {
        Some(value) => {
            let value = value.trim();
            if value.is_empty() {
                Err(HttpCredentialError::Empty(EmptyHttpCredential))
            } else {
                Ok(Some(value.to_owned()))
            }
        }
        None => Ok(stored()?
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())),
    }
}

#[derive(Debug, Clone, Copy, ValueEnum, PartialEq, Eq)]
pub enum BackendKind {
    /// Execute commands against the configured SQLite database.
    Sql,
    /// Execute commands against a Lific HTTP server.
    Http,
}

#[derive(Parser)]
#[command(
    name = "lific",
    version,
    about = "Local-first, lightweight issue tracker"
)]
pub struct Cli {
    /// Path to config file (default: auto-discover lific.toml)
    #[arg(long, global = true)]
    pub config: Option<PathBuf>,

    /// Path to the SQLite database file (overrides config)
    #[arg(long, global = true)]
    pub db: Option<PathBuf>,

    /// Output as JSON (for scripting/agent consumption)
    #[arg(long, global = true)]
    pub json: bool,

    /// Backend for data commands (defaults to the local SQLite database).
    #[arg(long, global = true, value_enum, default_value_t = BackendKind::Sql)]
    pub backend: BackendKind,

    /// Base URL for the HTTP backend (also read from LIFIC_URL).
    #[arg(long, global = true, env = "LIFIC_URL")]
    pub url: Option<String>,

    /// API key for the HTTP backend (also read from LIFIC_API_KEY; login
    /// credentials are used when this is omitted).
    #[arg(
        long = "api-key",
        global = true,
        env = "LIFIC_API_KEY",
        hide_env_values = true
    )]
    pub api_key: Option<String>,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// Copy a complete project between local Lific databases.
    ProjectArchive {
        #[command(subcommand)]
        action: ProjectArchiveAction,
    },
    /// Start the HTTP API + MCP server
    Start {
        /// Port to listen on (overrides config)
        #[arg(short, long)]
        port: Option<u16>,

        /// Host to bind to (overrides config)
        #[arg(long)]
        host: Option<String>,

        /// Create and migrate the database when it does not exist yet,
        /// instead of refusing to start (container first boot). Requires a
        /// deliberate location (an explicit --config/--db, or a config file
        /// that was found) and both LIFIC_INIT_ADMIN_NAME and
        /// LIFIC_INIT_ADMIN_PASSWORD, which become the first admin: a new
        /// instance is never created without one. A no-op once the database
        /// exists.
        #[arg(long = "init-if-missing")]
        init_if_missing: bool,
    },

    /// Run MCP server over stdio (for AI assistants)
    Mcp {
        /// Proxy stdio JSON-RPC to a remote Lific instance instead of opening
        /// a local database. Gives a remote deployment a local presence.
        #[arg(long)]
        remote: bool,

        /// Base URL of the remote instance to proxy to (also read from
        /// LIFIC_URL). Only meaningful with `--remote`.
        #[arg(long)]
        url: Option<String>,

        /// Proxy stdio JSON-RPC to several separately authenticated Lific
        /// instances named by this TOML file. Each alias carries its own URL
        /// and credential, so no `--url` applies and no database is opened.
        #[arg(long, conflicts_with = "remote")]
        instances: Option<PathBuf>,
    },

    /// Call any MCP tool from the command line (the same tools an agent gets
    /// over MCP)
    ///
    /// Works on any initialized database, with no MCP client to configure, no
    /// running server and no sign-in. For example:
    ///
    /// `lific tool call list_resources resource_type=project`
    ///
    /// By default a call opens the local database and runs the MCP server
    /// inside this process, as the trusted operator with access to every
    /// project. Anyone who can open the database file has that access.
    ///
    /// To run local calls as an account, set LIFIC_TOKEN to an API key bound
    /// to it. That account's project permissions then apply. A valid key with
    /// no user still runs as the operator. An invalid, expired or revoked key
    /// is refused and never falls back to the operator.
    ///
    /// `--backend http` calls a running server's /mcp endpoint instead, with
    /// the usual HTTP credentials: `--api-key`, LIFIC_API_KEY, LIFIC_TOKEN
    /// when LIFIC_URL names that server, or `lific login`.
    ///
    /// Prints the tool's own text answer, or the full MCP result with
    /// `--json`. A tool error is printed to stderr (with `--json`, the result
    /// to stdout) and exits with status 1. Claims are tied to the account, not
    /// to one process.
    Tool {
        #[command(subcommand)]
        action: ToolAction,
    },

    /// Sign in to a Lific server via the OAuth 2.0 device flow (RFC 8628).
    ///
    /// Prints a verification URL and short code; approve it on any device
    /// (phone, browser) while this command polls until you do. The resulting
    /// OAuth token is stored in your OS keyring (or a 0600 file fallback) so
    /// later commands can reuse it.
    ///
    /// Agent/CI friendly: `--non-interactive` prints the code + device_code as
    /// JSON and exits immediately; complete the login later (after a human
    /// approves) with `lific login --complete <device_code>`.
    Login {
        /// Base URL of the server (default: server.public_url, else
        /// http://127.0.0.1:<port>).
        #[arg(long)]
        url: Option<String>,

        /// Print the device code as JSON and exit without polling (Stripe-style
        /// two-step flow). Also implied when stdin is not a TTY.
        #[arg(long = "non-interactive")]
        non_interactive: bool,

        /// Resume a previously started login by polling for this device_code
        /// until it is approved/denied/expired, then store the token.
        #[arg(long)]
        complete: Option<String>,

        /// Human-friendly label for this login, shown on the approval page.
        #[arg(long)]
        label: Option<String>,

        /// Don't persist the token (print it instead). Useful for one-off /
        /// scripted use where storage isn't wanted.
        #[arg(long = "no-store")]
        no_store: bool,
    },

    /// Sign out: delete the stored credential for a server and best-effort
    /// revoke it server-side.
    Logout {
        /// Base URL of the server (default: server.public_url, else
        /// http://127.0.0.1:<port>).
        #[arg(long)]
        url: Option<String>,
    },

    /// Diagnose the local setup (config, database, backups, running server).
    ///
    /// Runs a series of checks and prints a green/yellow/red status per check
    /// (pass/warn/fail), like `gh auth status` or `claude doctor`. Exits 0 when
    /// nothing failed, 1 otherwise — so agents and CI can gate on it. Safe to
    /// run whether or not a server is up; server-dependent checks are skipped
    /// (not failed) when nothing is listening.
    ///
    /// By default the database is inspected read-only: doctor runs no migrations
    /// and changes no schema or application data. SQLite may create or update
    /// WAL/SHM bookkeeping files. If the configuration file cannot be read,
    /// every check that depends on it is skipped rather than run against
    /// built-in defaults; pass --db PATH to inspect a specific database anyway.
    Doctor {
        /// API key to test an authorized MCP round-trip. Falls back to the
        /// LIFIC_API_KEY environment variable. Without a key, doctor still
        /// verifies that auth is enforced and discovery is advertised.
        #[arg(long, env = "LIFIC_API_KEY", hide_env_values = true)]
        key: Option<String>,

        /// Apply pending database migrations, and rebuild the search index if
        /// it is damaged. Needs a readable config, or an explicit --db PATH.
        #[arg(long)]
        repair: bool,
    },

    /// Set up a ready-to-use Lific instance.
    ///
    /// One command, whole story: writes lific.toml (kept if already present),
    /// creates the database and your administrator account, installs a
    /// background service (systemd user unit on Linux, LaunchAgent on macOS,
    /// per-user startup entry on Windows) and starts it, then waits until the server answers. It creates no API
    /// key; `lific connect` mints one per AI tool. Re-running is safe
    /// and repairs whatever is missing. Use `--no-service` if you'd rather run
    /// `lific start` in the foreground yourself.
    ///
    /// By default the instance lives in your OS's standard locations (config
    /// in ~/.config/lific/, data in ~/.local/share/lific/ on Linux; macOS and
    /// Windows equivalents) so running init from any directory targets the
    /// same instance. Use `--here` for a directory-local instance
    /// (./lific.toml + ./lific.db, the pre-2.1 behavior), or `--config
    /// <path>` to root it at an explicit config file. If the current
    /// directory already has a lific.toml, init keeps operating on it.
    Init {
        /// Only write config and create the database; don't install or start
        /// a background service.
        #[arg(long = "no-service")]
        no_service: bool,

        /// Create the instance in the current directory (./lific.toml,
        /// ./lific.db) instead of the OS config/data directories.
        /// Conflicts with --config (which already names an exact location;
        /// enforced at run time because --config is a global arg).
        #[arg(long)]
        here: bool,

        /// On a fresh install (no users yet), create the first human admin with
        /// this name instead of prompting. The operator name cannot be prompted
        /// for non-interactively.
        #[arg(long)]
        name: Option<String>,

        /// On a fresh install (no human operator), choose the auth mode instead
        /// of showing the interactive menu. Non-interactive path; must be one of
        /// `login-free` or `passwords`.
        #[arg(long)]
        auth_mode: Option<String>,

        /// The password for `--auth-mode passwords` (prompted interactively if
        /// omitted). Ignored in login-free mode.
        #[arg(long)]
        password: Option<String>,
    },

    /// Manage the background service that `lific init` installs.
    Service {
        #[command(subcommand)]
        action: ServiceAction,
    },

    /// Write a single self-contained backup archive of the whole data set.
    ///
    /// Produces `lific_YYYYMMDD_HHMMSS.tar.gz` (gitea-dump style) containing a
    /// consistent snapshot of the database, every attachment blob, and a
    /// `manifest.json`. Safe to run while the server is running (the DB is
    /// snapshotted via SQLite's online backup, no writer lock is held). The archive is
    /// chmod 0600. Point external harnesses (restic/borg/cron) at the output,
    /// or call this as a pre-backup hook.
    Dump {
        /// Output target: a file path, or a directory (the default filename is
        /// used inside it). Defaults to the current working directory.
        #[arg(long)]
        out: Option<PathBuf>,

        /// Write the archive even if the database is damaged. `lific restore`
        /// refuses such an archive; unpack it with `tar -xzf` to get at the data.
        #[arg(long)]
        allow_damaged: bool,
    },

    /// Restore the data set from a `lific dump` archive.
    ///
    /// STOP THE SERVER FIRST — restoring under a live server corrupts state.
    /// Validates the archive (manifest + db present, no path traversal in
    /// attachment entries, schema not newer than this binary), then stages the
    /// extraction in a temp dir and moves it into place, so a failure leaves
    /// the original data dir untouched. Refuses to overwrite an existing
    /// database unless `--force`; with `--force` the current db is moved aside
    /// to a file starting `lific.db.pre-restore-` rather than deleted. After a
    /// restore, start the server — any pending migrations apply on startup.
    Restore {
        /// Path to the `.tar.gz` archive produced by `lific dump`.
        archive: PathBuf,

        /// Overwrite an existing database (moving the current one aside).
        #[arg(long)]
        force: bool,

        /// Accept an archive larger than the default restore limits (512 MiB
        /// database, 64 MiB per attachment, 1 GiB total, 10,000 entries).
        ///
        /// `lific dump` has no size ceiling, so a big enough instance can take
        /// an honest backup that the bounded defaults refuse. Pass this only
        /// for an archive you produced yourself: the limits exist so an
        /// untrusted `.tar.gz` cannot fill the data volume before validation
        /// rejects it. Every other check (entry names, tar entry types,
        /// database integrity, per-blob hashes) still runs.
        #[arg(long)]
        allow_large: bool,
    },

    /// Write Lific's MCP config into your AI clients (the fastest way to
    /// connect an editor/agent to this Lific instance).
    ///
    /// With no --client and an interactive terminal, probes for installed
    /// clients and lets you pick. Non-interactively you must name at least one
    /// --client and pass --yes. One bot + API key is minted PER selected client
    /// (named after the tool, matching the web UI's Connected Tools) so the
    /// audit log attributes changes to the specific harness. --key reuses one
    /// key verbatim for all clients; --oauth mints nothing and writes
    /// header-less config for the client's native OAuth flow.
    Connect {
        /// Client id to configure (repeatable). Known ids: opencode,
        /// claude-code, claude-desktop, cursor, vscode, codex, zed, gemini,
        /// windsurf, goose, crush.
        #[arg(long = "client")]
        clients: Vec<String>,

        /// Scope to write: global (user home, default) or project (this repo).
        #[arg(long, default_value = "global")]
        scope: String,

        /// Write the local stdio form (`lific --db <db> mcp`) instead of a
        /// remote HTTP server. The server does not need to be running; the
        /// tool must support `LIFIC_TOKEN` (opencode, claude-code or codex).
        #[arg(long)]
        stdio: bool,

        /// Write a header-less remote config and let the client's native MCP
        /// OAuth flow authenticate. Mints no key or bot. Conflicts with --stdio
        /// and --key. OAuth-incapable clients are skipped with a note.
        #[arg(long)]
        oauth: bool,

        /// Override the MCP URL (default: server.public_url, else
        /// http://127.0.0.1:<port>/mcp).
        #[arg(long)]
        url: Option<String>,

        /// Use this API key verbatim instead of minting one.
        #[arg(long)]
        key: Option<String>,

        /// Active human owner of the new bot. Required when no single
        /// owner can be chosen. Omit with --key or --oauth.
        #[arg(long)]
        user: Option<String>,

        /// Proceed without interactive prompts (required non-interactively).
        #[arg(long)]
        yes: bool,

        /// Preview only the Lific entry, with credentials hidden. Does not
        /// open the database or write files.
        #[arg(long = "dry-run")]
        dry_run: bool,

        /// Don't write/update ./AGENTS.md.
        #[arg(long = "skip-agents")]
        skip_agents: bool,
    },

    /// Write or update the Lific block in a project's AGENTS.md so agents in
    /// that repo know it uses Lific for issue tracking (LIF-251).
    ///
    /// Idempotent: re-running replaces the marker-delimited block in place and
    /// preserves everything around it. Creates AGENTS.md if missing.
    AgentsMd {
        /// Path to the AGENTS.md file (default: ./AGENTS.md).
        #[arg(long)]
        path: Option<PathBuf>,

        /// Project identifier to bake into the CLI examples (e.g. LIF). If
        /// omitted, a generic placeholder is used with a discovery note.
        #[arg(long)]
        project: Option<String>,
    },

    /// Bind the repository containing the current directory to a project, so
    /// tools and agents can tell which project a checkout belongs to (LIF-450).
    ///
    /// With no PROJECT this reports what the repository currently resolves to,
    /// which doubles as the "where am I" diagnostic. Identity comes from the
    /// repository's `origin` remote and its root commit, never from the path,
    /// so a second clone of the same repository resolves to the same project
    /// without being bound again.
    ///
    /// Works against a local database and, with `--backend http`, against a
    /// remote instance.
    Bind {
        /// Project identifier to bind this repository to (e.g. LIF). Omit to
        /// report what the repository already resolves to.
        project: Option<String>,

        /// Create the project first if it does not exist yet.
        #[arg(long)]
        create: bool,
    },

    /// Close the issues that commit messages say they close (LIF-5).
    ///
    /// A message containing `closes LIF-42` (or `fixes`, or `resolves`, in any
    /// case) marks LIF-42 done. A bare mention does not: "see LIF-42" leaves
    /// the issue alone.
    ///
    /// With no `--range`, the whole of stdin is read as one message, which is
    /// what a `commit-msg` hook wants:
    ///
    ///   #!/bin/sh
    ///   lific git-hook < "$1"
    ///
    /// With `--range`, the messages come from `git log` over that range, which
    /// is what a `post-receive` hook or a CI step wants:
    ///
    ///   lific git-hook --range origin/master..HEAD
    ///
    /// Works against a local database and, with `--backend http`, against a
    /// remote instance.
    GitHook {
        /// Commit range to read messages from (e.g. `origin/master..HEAD`).
        /// Omit to read one message from stdin.
        #[arg(long)]
        range: Option<String>,

        /// Report what would close and write nothing.
        #[arg(long)]
        dry_run: bool,
    },

    /// Generate shell completions (e.g. `lific completion fish | source`)
    Completion {
        /// Shell to generate completions for (bash, zsh, fish, powershell, elvish)
        shell: clap_complete::Shell,
    },

    /// Inspect instance-wide settings and state (admin/operator scope)
    Instance {
        #[command(subcommand)]
        action: InstanceAction,
    },

    /// Manage API keys
    Key {
        #[command(subcommand)]
        action: KeyAction,
    },

    /// Manage user accounts
    User {
        #[command(subcommand)]
        action: UserAction,
    },

    /// Manage project membership (who can see and edit which project).
    ///
    /// Users only see private projects they are members of: a freshly created
    /// user sees none until granted access here (or via the web UI's project
    /// members page). Published projects are readable by everyone.
    Member {
        #[command(subcommand)]
        action: MemberAction,
    },

    /// Manage issues
    Issue {
        #[command(subcommand)]
        action: IssueAction,
    },

    /// Manage projects
    Project {
        #[command(subcommand)]
        action: ProjectAction,
    },

    /// Manage pages (documentation)
    Page {
        #[command(subcommand)]
        action: PageAction,
    },

    /// Export issues and pages as markdown
    Export {
        #[command(subcommand)]
        action: ExportAction,
    },

    /// Search issues, pages, and comments
    Search {
        /// Search query text
        query: String,

        /// Filter to a specific project (identifier, e.g. LIF)
        #[arg(short, long)]
        project: Option<String>,

        /// Max results (default 20)
        #[arg(short, long)]
        limit: Option<i64>,
    },

    /// Manage comments on issues
    Comment {
        #[command(subcommand)]
        action: CommentAction,
    },

    /// Manage modules
    Module {
        #[command(subcommand)]
        action: ModuleAction,
    },

    /// Manage labels
    Label {
        #[command(subcommand)]
        action: LabelAction,
    },

    /// Manage folders
    Folder {
        #[command(subcommand)]
        action: FolderAction,
    },

    /// Import issues from another tracker (GitHub, Linear, Jira, Beads).
    ///
    /// Each importer records a stable `source` marker per issue so re-running
    /// is idempotent: already-imported issues are skipped, never duplicated.
    /// Imported comments are attributed to a dedicated import bot (owned by a
    /// human, like `lific connect` bots) so the audit log shows provenance.
    /// `--dry-run` reports counts and writes nothing.
    Import {
        #[command(subcommand)]
        action: ImportAction,
    },
}

#[derive(Debug, Subcommand)]
pub enum ProjectArchiveAction {
    /// Write a private project archive, including deleted content and history.
    Export {
        project: String,
        #[arg(long)]
        out: PathBuf,
    },
    /// Import as a new private project. Existing identifiers are rejected.
    Import {
        archive: PathBuf,
        /// Active destination admin who will own the imported project.
        #[arg(long)]
        user: String,
    },
}

// ── Service ──────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum ServiceAction {
    /// Install the background service for the instance in the current
    /// directory (or --config) and start it. Safe to re-run; rewrites the
    /// definition to match this binary and config.
    Install,

    /// Stop the service and remove its definition.
    Uninstall,

    /// Show whether the service is installed and running.
    Status,

    /// Stop the running service (keeps it installed; it returns on reboot).
    Stop,

    /// Restart the service (or start it if stopped).
    Restart,

    /// Windows: what the logon entry runs. Starts the service supervisor for
    /// --config and exits at once.
    #[command(hide = true)]
    Run,

    /// Windows: keep `lific start` running for --config until stopped.
    #[command(hide = true)]
    Supervise,
}

// ── Import ───────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum ImportAction {
    /// Import GitHub repo issues (filters out pull requests).
    Github {
        /// Source repo as owner/name (e.g. octocat/hello).
        #[arg(long)]
        repo: String,

        /// Destination Lific project identifier (e.g. APP).
        #[arg(long)]
        project: String,

        /// Which issues to import: open, closed, or all.
        #[arg(long, default_value = "all")]
        state: String,

        /// GitHub token (falls back to GITHUB_TOKEN). Optional for public
        /// repos, but strongly recommended to avoid the 60 req/hr anon limit.
        #[arg(long, env = "GITHUB_TOKEN")]
        token: Option<String>,

        /// Lific status for open issues.
        #[arg(long = "map-open", default_value = "backlog")]
        map_open: String,

        /// Lific status for closed issues.
        #[arg(long = "map-closed", default_value = "done")]
        map_closed: String,

        /// Username who should own the import bot (defaults to the sole human
        /// / sole admin; required when several users exist).
        #[arg(long)]
        user: Option<String>,

        /// Report what would be imported without writing anything.
        #[arg(long = "dry-run")]
        dry_run: bool,
    },

    /// Import issues from a Beads export, with their dependencies.
    ///
    /// Write the file with `bd export -o issues.jsonl` in the Beads
    /// workspace. The whole file is checked before anything is written.
    /// Importing a later export adds only the new issues and their links.
    Beads {
        /// The JSONL file written by `bd export`.
        #[arg(long)]
        file: PathBuf,

        /// Destination Lific project identifier.
        #[arg(long)]
        project: String,

        /// Username who should own the import bot (defaults to the sole human
        /// / sole admin; required when several users exist).
        #[arg(long)]
        user: Option<String>,

        /// Report what would be imported without writing anything.
        #[arg(long = "dry-run")]
        dry_run: bool,
    },

    /// Import Linear team issues.
    Linear {
        /// Linear team key (e.g. ENG).
        #[arg(long)]
        team: String,

        /// Destination Lific project identifier.
        #[arg(long)]
        project: String,

        /// Linear personal API key (falls back to LINEAR_API_KEY).
        #[arg(long, env = "LINEAR_API_KEY")]
        token: Option<String>,

        /// Username who should own the import bot.
        #[arg(long)]
        user: Option<String>,

        /// Report what would be imported without writing anything.
        #[arg(long = "dry-run")]
        dry_run: bool,
    },

    /// Import Jira Cloud project issues.
    Jira {
        /// Jira site slug (the `<site>` in <site>.atlassian.net).
        #[arg(long)]
        site: String,

        /// Jira project key (e.g. PROJ).
        #[arg(long = "jira-project")]
        jira_project: String,

        /// Destination Lific project identifier.
        #[arg(long)]
        project: String,

        /// Jira account email (falls back to JIRA_EMAIL).
        #[arg(long, env = "JIRA_EMAIL")]
        email: Option<String>,

        /// Jira API token (falls back to JIRA_API_TOKEN).
        #[arg(long, env = "JIRA_API_TOKEN")]
        token: Option<String>,

        /// Username who should own the import bot.
        #[arg(long)]
        user: Option<String>,

        /// Report what would be imported without writing anything.
        #[arg(long = "dry-run")]
        dry_run: bool,
    },
}

// ── Issue ────────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum IssueAction {
    /// List issues in a project
    List {
        /// Project identifier (e.g. LIF)
        #[arg(short, long)]
        project: String,

        /// Filter by status: backlog, todo, active, done, cancelled
        #[arg(short, long)]
        status: Option<String>,

        /// Filter by priority: urgent, high, medium, low, none
        #[arg(long)]
        priority: Option<String>,

        /// Filter by module name
        #[arg(short, long)]
        module: Option<String>,

        /// Filter by label name
        #[arg(short, long)]
        label: Option<String>,

        /// Only show workable issues (no unresolved blockers)
        #[arg(short, long)]
        workable: bool,

        /// Filter by assignment: none (free for agents), human (needs a
        /// person), me, or a username
        #[arg(long)]
        assignee: Option<String>,

        /// Max results (default 50)
        #[arg(long)]
        limit: Option<i64>,
    },

    /// Get a single issue by identifier (e.g. LIF-42)
    Get {
        /// Issue identifier (e.g. LIF-42)
        identifier: String,
    },

    /// Create a new issue
    Create {
        /// Project identifier (e.g. LIF)
        #[arg(short, long)]
        project: String,

        /// Issue title
        #[arg(short, long)]
        title: String,

        /// Issue description (markdown)
        #[arg(short, long, default_value = "")]
        description: String,

        /// Status: backlog, todo, active, done, cancelled
        #[arg(short, long, default_value = "backlog")]
        status: String,

        /// Priority: urgent, high, medium, low, none
        #[arg(long, default_value = "none")]
        priority: String,

        /// Module name to assign to
        #[arg(short, long)]
        module: Option<String>,

        /// Labels to attach (comma-separated)
        #[arg(short, long)]
        labels: Option<String>,

        /// Who must do it (comma-separated): "human" for any person, or
        /// usernames ("me" is you). Omit to leave it free for agents
        #[arg(long, value_name = "WHO")]
        assign: Option<String>,
    },

    /// Update an existing issue
    Update {
        /// Issue identifier (e.g. LIF-42)
        identifier: String,

        /// New title
        #[arg(short, long)]
        title: Option<String>,

        /// New description
        #[arg(short, long)]
        description: Option<String>,

        /// New status
        #[arg(short, long)]
        status: Option<String>,

        /// New priority
        #[arg(long)]
        priority: Option<String>,

        /// New module name
        #[arg(short, long)]
        module: Option<String>,

        /// Replace labels (comma-separated)
        #[arg(short, long)]
        labels: Option<String>,

        /// Replace who must do it (comma-separated): "human" for any person,
        /// or usernames ("me" is you)
        #[arg(long, value_name = "WHO", conflicts_with = "unassign")]
        assign: Option<String>,

        /// Clear the assignment so any agent may take the issue
        #[arg(long)]
        unassign: bool,
    },

    /// Link two issues with a relation (e.g. LIF-1 blocks LIF-2)
    Link {
        /// Source issue identifier (e.g. LIF-1)
        source: String,

        /// Target issue identifier (e.g. LIF-2)
        target: String,

        /// Relation from source to target
        #[arg(short = 'r', long = "type", value_name = "TYPE", value_enum)]
        relation: RelationType,
    },

    /// Remove every relation between two issues, in either direction
    Unlink {
        /// First issue identifier (e.g. LIF-1)
        source: String,

        /// Second issue identifier (e.g. LIF-2)
        target: String,
    },
}

/// Relation kinds accepted by `issue link`, named as the API stores them.
#[derive(Debug, Clone, Copy, ValueEnum, PartialEq, Eq)]
pub enum RelationType {
    /// Source blocks target
    Blocks,
    /// Source and target are related
    #[value(name = "relates_to")]
    RelatesTo,
    /// Source duplicates target
    Duplicate,
}

impl RelationType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Blocks => "blocks",
            Self::RelatesTo => "relates_to",
            Self::Duplicate => "duplicate",
        }
    }
}

// ── Project ──────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum ProjectAction {
    /// List all projects
    List,

    /// Get a single project by identifier
    Get {
        /// Project identifier (e.g. LIF)
        identifier: String,
    },

    /// Create a new project
    Create {
        /// Project name
        #[arg(short, long)]
        name: String,

        /// Short identifier (max 5 chars, e.g. LIF)
        #[arg(short, long)]
        identifier: String,

        /// Description
        #[arg(short, long, default_value = "")]
        description: String,

        /// The conventions page it starts with: the rules agents and people
        /// follow in this project's tracker
        #[arg(
            long,
            default_value = "empty",
            value_parser = ["empty", "ai_managed", "human_managed", "human_owned"]
        )]
        conventions: String,
    },

    /// Update an existing project
    Update {
        /// Project identifier (e.g. LIF)
        identifier: String,

        /// New name
        #[arg(short, long)]
        name: Option<String>,

        /// New description
        #[arg(short, long)]
        description: Option<String>,
    },
}

// ── Page ─────────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum PageAction {
    /// List pages in a project (or workspace pages if no project)
    List {
        /// Project identifier (e.g. LIF). Omit for workspace pages.
        #[arg(short, long)]
        project: Option<String>,

        /// Filter by folder name
        #[arg(short, long)]
        folder: Option<String>,

        /// Filter by label name (LIF-105)
        #[arg(short, long)]
        label: Option<String>,
    },

    /// Get a single page by identifier (e.g. LIF-DOC-1)
    Get {
        /// Page identifier (e.g. LIF-DOC-1 or DOC-1)
        identifier: String,
    },

    /// Create a new page
    Create {
        /// Page title
        #[arg(short, long)]
        title: String,

        /// Project identifier (e.g. LIF). Omit for workspace page.
        #[arg(short, long)]
        project: Option<String>,

        /// Folder name to place page in
        #[arg(short, long)]
        folder: Option<String>,

        /// Page content (markdown)
        #[arg(short, long, default_value = "")]
        content: String,

        /// Labels to attach (comma-separated). Ignored for workspace pages.
        #[arg(short, long)]
        labels: Option<String>,
    },

    /// Update an existing page
    Update {
        /// Page identifier (e.g. LIF-DOC-1)
        identifier: String,

        /// New title
        #[arg(short, long)]
        title: Option<String>,

        /// New content
        #[arg(short, long)]
        content: Option<String>,

        /// Move to folder name
        #[arg(short, long)]
        folder: Option<String>,

        /// Replace labels (comma-separated). Ignored for workspace pages.
        #[arg(short, long)]
        labels: Option<String>,
    },
}

// ── Export ───────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum ExportAction {
    /// Export a single issue to a target directory
    Issue {
        /// Issue identifier (e.g. LIF-42)
        identifier: String,

        /// Output directory for exported files
        #[arg(short, long)]
        output: PathBuf,
    },

    /// Export a single page to a target directory
    Page {
        /// Page identifier (e.g. LIF-DOC-1)
        identifier: String,

        /// Output directory for exported files
        #[arg(short, long)]
        output: PathBuf,
    },

    /// Export a whole project to a target directory
    Project {
        /// Project identifier (e.g. LIF)
        project: String,

        /// Output directory for exported files
        #[arg(short, long)]
        output: PathBuf,
    },
}

// ── Tool ─────────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum ToolAction {
    /// List the tools, one per line with its summary
    List,

    /// Show a tool's description and parameters
    Describe {
        /// Tool name (e.g. update_issue)
        name: String,
    },

    /// Call a tool
    ///
    /// Arguments are key=value pairs, typed by the tool's parameters:
    /// numbers and true/false become JSON numbers and booleans, a list takes
    /// a,b,c or a JSON array, and [] is an empty list. A value of the wrong
    /// type is refused before the call, also inside --args. For example:
    /// `lific tool call update_issue identifier=APP-42 status=done`
    Call {
        /// Tool name (e.g. update_issue)
        name: String,

        /// Arguments as key=value pairs
        #[arg(value_name = "KEY=VALUE")]
        arguments: Vec<String>,

        /// Arguments as a JSON object; key=value pairs override its keys
        #[arg(long, value_name = "JSON", conflicts_with = "args_file")]
        args: Option<String>,

        /// Read the arguments JSON object from a file, or from stdin with -
        #[arg(long = "args-file", value_name = "PATH")]
        args_file: Option<PathBuf>,
    },
}

// ── Comment ──────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum CommentAction {
    /// List comments on an issue, newest first
    List {
        /// Issue identifier (e.g. LIF-42)
        identifier: String,

        /// Maximum comments to return (max 500)
        #[arg(short, long, default_value_t = crate::db::queries::DEFAULT_PAGE_LIMIT)]
        limit: i64,

        /// Number of comments to skip, for reading the next page
        #[arg(short, long, default_value_t = 0)]
        offset: i64,

        /// Creation-time sort direction
        #[arg(long, default_value = "desc", value_parser = ["asc", "desc"])]
        order: String,
    },

    /// Add a comment to an issue
    Add {
        /// Issue identifier (e.g. LIF-42)
        identifier: String,

        /// Comment content (markdown)
        #[arg(short, long)]
        content: String,

        /// Username of the comment author (defaults to first admin user)
        #[arg(short, long)]
        user: Option<String>,

        /// Mark this comment as a decision
        #[arg(long, value_enum, default_value = "comment")]
        kind: crate::db::models::CommentWriteKind,
    },
}

// ── Module ───────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum ModuleAction {
    /// List modules in a project
    List {
        /// Project identifier (e.g. LIF)
        #[arg(short, long)]
        project: String,
    },

    /// Create a new module
    Create {
        /// Project identifier (e.g. LIF)
        #[arg(short, long)]
        project: String,

        /// Module name
        #[arg(short, long)]
        name: String,

        /// Description
        #[arg(short, long, default_value = "")]
        description: String,

        /// Status: backlog, planned, active, paused, done, cancelled
        #[arg(short, long, default_value = "active")]
        status: String,
    },

    /// Update a module
    Update {
        /// Project identifier (e.g. LIF)
        #[arg(short, long)]
        project: String,

        /// Current module name
        #[arg(short, long)]
        name: String,

        /// New name
        #[arg(long)]
        new_name: Option<String>,

        /// New description
        #[arg(short, long)]
        description: Option<String>,

        /// New status
        #[arg(short, long)]
        status: Option<String>,
    },

    /// Delete a module
    Delete {
        /// Project identifier (e.g. LIF)
        #[arg(short, long)]
        project: String,

        /// Module name
        #[arg(short, long)]
        name: String,
    },
}

// ── Label ────────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum LabelAction {
    /// List labels in a project
    List {
        /// Project identifier (e.g. LIF)
        #[arg(short, long)]
        project: String,
    },

    /// Create a new label
    Create {
        /// Project identifier (e.g. LIF)
        #[arg(short, long)]
        project: String,

        /// Label name
        #[arg(short, long)]
        name: String,

        /// Color hex (e.g. #EF4444)
        #[arg(short, long, default_value = "#6B7280")]
        color: String,
    },

    /// Update a label
    Update {
        /// Project identifier (e.g. LIF)
        #[arg(short, long)]
        project: String,

        /// Current label name
        #[arg(short, long)]
        name: String,

        /// New name
        #[arg(long)]
        new_name: Option<String>,

        /// New color hex
        #[arg(short, long)]
        color: Option<String>,
    },

    /// Delete a label
    Delete {
        /// Project identifier (e.g. LIF)
        #[arg(short, long)]
        project: String,

        /// Label name
        #[arg(short, long)]
        name: String,
    },
}

// ── Folder ───────────────────────────────────────────────────

#[derive(Subcommand)]
pub enum FolderAction {
    /// List folders in a project
    List {
        /// Project identifier (e.g. LIF)
        #[arg(short, long)]
        project: String,
    },

    /// Create a new folder
    Create {
        /// Project identifier (e.g. LIF)
        #[arg(short, long)]
        project: String,

        /// Folder name
        #[arg(short, long)]
        name: String,
    },

    /// Update a folder
    Update {
        /// Project identifier (e.g. LIF)
        #[arg(short, long)]
        project: String,

        /// Current folder name
        #[arg(short, long)]
        name: String,

        /// New name
        #[arg(long)]
        new_name: String,
    },

    /// Delete a folder
    Delete {
        /// Project identifier (e.g. LIF)
        #[arg(short, long)]
        project: String,

        /// Folder name
        #[arg(short, long)]
        name: String,
    },
}

// ── Instance ─────────────────────────────────────────────────
//
// Instance-scoped settings and state, kept distinct from per-user `user`
// management and from the project/content commands. Today it is read-only
// (`info`); runtime-editable settings (signup toggle, instance name) land
// with the DB-backed instance-settings store.

#[derive(Subcommand)]
pub enum InstanceAction {
    /// Show instance settings and state
    Info,

    /// Change instance settings (only the flags you pass are updated)
    Set {
        /// Instance name (pass "" to clear and fall back to the host)
        #[arg(long)]
        name: Option<String>,

        /// Open or close self-service signup
        #[arg(long)]
        signups: Option<bool>,

        /// Comma-separated email domains allowed to self-register
        /// (e.g. "acme.com,sub.acme.com"; pass "" to allow any)
        #[arg(long = "signup-domains")]
        signup_domains: Option<String>,

        /// How long a login session stays valid, in days (1-365)
        #[arg(long = "session-days")]
        session_days: Option<i64>,

        /// Short message shown on the auth screen (pass "" to clear)
        #[arg(long = "login-message")]
        login_message: Option<String>,

        /// Single-user mode: auto-sign-in the web UI as the admin (no login
        /// screen). Browser-only; REST/MCP still need tokens. Dangerous if the
        /// instance is publicly reachable.
        #[arg(long = "auto-login")]
        auto_login: Option<bool>,

        /// Days an active issue may go untouched before the briefing and
        /// `list_issues(stale=true)` report it as stale (1-365, default 3)
        #[arg(long = "stale-active-days")]
        stale_active_days: Option<i64>,

        /// Days an active issue may go untouched before the server's daily
        /// pass moves it back to todo with a comment (0-365, default 14; 0 is off)
        #[arg(long = "stale-active-reset-days")]
        stale_active_reset_days: Option<i64>,
    },
}

#[derive(Subcommand)]
pub enum KeyAction {
    /// Create a new API key
    Create {
        /// Name for this key (e.g. "claude", "opencode", "personal")
        #[arg(short, long)]
        name: String,

        /// Username to assign this key to
        #[arg(short, long)]
        user: Option<String>,

        /// Expiry as an ISO 8601 date (2026-12-31) or datetime
        /// (2026-12-31T23:59:59Z). After this instant the key stops
        /// authenticating. Omit for a key that never expires.
        #[arg(short, long)]
        expires: Option<String>,
    },

    /// Assign an existing API key to a user
    Assign {
        /// Name of the API key
        #[arg(short, long)]
        name: String,

        /// Username to assign the key to
        #[arg(short, long)]
        user: String,
    },

    /// List all API keys (never shows the key itself)
    List,

    /// Revoke an API key by name
    Revoke {
        /// Name of the key to revoke
        #[arg(short, long)]
        name: String,
    },

    /// Rotate an API key (revoke old, generate new)
    Rotate {
        /// Name of the key to rotate
        #[arg(short, long)]
        name: String,
    },
}

#[derive(Subcommand)]
pub enum MemberAction {
    /// List a project's members and their roles
    List {
        /// Project identifier (e.g. LIF)
        #[arg(short, long)]
        project: String,
    },

    /// Grant a user access to a project (or to every project with --all)
    Add {
        /// Project identifier (e.g. LIF). Required unless --all is given.
        #[arg(short, long, conflicts_with = "all", required_unless_present = "all")]
        project: Option<String>,

        /// Username to grant access to
        #[arg(short, long)]
        user: String,

        /// Role: viewer, maintainer, or lead
        #[arg(short, long, default_value = "viewer")]
        role: String,

        /// Grant access to every existing project (projects where the user
        /// is already a member are skipped, their role untouched)
        #[arg(long)]
        all: bool,
    },

    /// Change an existing member's role
    Role {
        /// Project identifier (e.g. LIF)
        #[arg(short, long)]
        project: String,

        /// Username of the member
        #[arg(short, long)]
        user: String,

        /// New role: viewer, maintainer, or lead
        #[arg(short, long)]
        role: String,
    },

    /// Remove a user's access to a project
    Remove {
        /// Project identifier (e.g. LIF)
        #[arg(short, long)]
        project: String,

        /// Username of the member
        #[arg(short, long)]
        user: String,
    },
}

#[derive(Subcommand)]
pub enum UserAction {
    /// Create a new user account
    Create {
        /// Username (unique, case-insensitive)
        #[arg(short, long)]
        username: String,

        /// Email address (unique)
        #[arg(short, long)]
        email: String,

        /// Password (prompted interactively if omitted)
        #[arg(short, long)]
        password: Option<String>,

        /// Grant admin privileges
        #[arg(long)]
        admin: bool,

        /// Mark as a bot account
        #[arg(long)]
        bot: bool,
    },

    /// List all user accounts
    List,

    /// Set a user's password (operator password reset — no current password
    /// needed; shell access to the server is the trust boundary). Invalidates
    /// all of the user's sessions, same as a self-service password change.
    SetPassword {
        /// Username whose password to set
        #[arg(short, long)]
        username: String,

        /// New password (prompted interactively if omitted)
        #[arg(short, long)]
        password: Option<String>,
    },

    /// Promote a user to admin
    Promote {
        /// Username to promote
        #[arg(short, long)]
        username: String,
    },

    /// Demote an admin to regular user
    Demote {
        /// Username to demote
        #[arg(short, long)]
        username: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use proptest::prelude::*;

    #[test]
    fn owned_labels_preserve_values_and_discard_empty_items() {
        assert_eq!(
            owned_labels(Some(" bug, ,urgent ")),
            Some(vec!["bug".to_owned(), "urgent".to_owned()])
        );
        assert_eq!(owned_labels(None), None);
    }

    #[test]
    fn http_credential_prefers_explicit_and_ignores_blank_stored_values() {
        assert_eq!(
            resolve_http_credential(Some(" explicit "), || Ok(Some("stored".into()))).unwrap(),
            Some("explicit".into())
        );
        assert_eq!(
            resolve_http_credential(None, || Ok(Some(" stored ".into()))).unwrap(),
            Some("stored".into())
        );
        assert_eq!(
            resolve_http_credential(None, || Ok(Some("  ".into()))).unwrap(),
            None
        );
    }

    #[test]
    fn http_credential_rejects_blank_explicit_value() {
        let error = resolve_http_credential(Some("  "), || Ok(Some("stored".into()))).unwrap_err();
        assert_eq!(error.to_string(), "--api-key was provided but empty");
    }

    #[test]
    fn http_credential_skips_stored_lookup_when_explicit_is_present() {
        let mut loaded = false;
        let credential = resolve_http_credential(Some("explicit"), || {
            loaded = true;
            Ok(Some("stored".into()))
        });

        assert_eq!(credential.unwrap(), Some("explicit".into()));
        assert!(!loaded);
    }

    #[test]
    fn http_credential_surfaces_stored_read_errors() {
        let error = resolve_http_credential(None, || {
            Err(credentials::PlaintextCredentialFileError::Read {
                path: PathBuf::from("credentials.json"),
                source: std::io::Error::other("permission denied"),
            })
        })
        .unwrap_err();

        assert!(matches!(error, HttpCredentialError::Stored(_)));
        assert!(
            error
                .to_string()
                .contains("failed to load stored credential")
        );
    }

    #[test]
    fn parses_http_backend_connection_options() {
        let cli = Cli::try_parse_from([
            "lific",
            "--backend",
            "http",
            "--url",
            "https://tracker.example.test",
            "--api-key",
            "key-123",
            "issue",
            "list",
            "--project",
            "LIF",
        ])
        .expect("HTTP backend options should parse");

        assert_eq!(cli.backend, BackendKind::Http);
        assert_eq!(cli.url.as_deref(), Some("https://tracker.example.test"));
        assert_eq!(cli.api_key.as_deref(), Some("key-123"));
    }

    /// Value clap's `env` fallback will supply for `var` when the matching
    /// flag is absent. Tests that assert "this flag was not passed" must
    /// compare against this rather than `None`: `--url` and `--api-key` are
    /// declared with `env = "LIFIC_URL"` / `env = "LIFIC_API_KEY"`, so a
    /// developer with either exported (normal, it is how you talk to a real
    /// instance) would otherwise fail the suite on an unmodified checkout.
    fn env_fallback(var: &str) -> Option<String> {
        std::env::var(var).ok()
    }

    #[test]
    fn defaults_to_sql_backend_without_remote_options() {
        let _env = test_env::EnvGuard::set(&[]);
        let cli = Cli::try_parse_from(["lific", "project", "list"])
            .expect("default backend options should parse");

        assert_eq!(cli.backend, BackendKind::Sql);
        assert_eq!(cli.url, env_fallback("LIFIC_URL"));
        assert_eq!(cli.api_key, env_fallback("LIFIC_API_KEY"));
    }

    #[test]
    fn rejects_unknown_backend_values() {
        assert!(Cli::try_parse_from(["lific", "--backend", "remote", "project", "list"]).is_err());
    }

    #[test]
    fn parses_json_output_alongside_http_backend() {
        let cli = Cli::try_parse_from(["lific", "--backend", "http", "--json", "project", "list"])
            .expect("JSON output should be transport independent");

        assert_eq!(cli.backend, BackendKind::Http);
        assert!(cli.json);
    }

    #[test]
    fn parse_start_defaults() {
        let cli = Cli::try_parse_from(["lific", "start"]).unwrap();
        assert!(cli.config.is_none());
        assert!(cli.db.is_none());
        assert!(!cli.json);
        match cli.command {
            Command::Start {
                port,
                host,
                init_if_missing,
            } => {
                assert!(port.is_none());
                assert!(host.is_none());
                assert!(!init_if_missing, "first-boot init is opt-in");
            }
            _ => panic!("expected Start"),
        }
    }

    #[test]
    fn parse_start_with_overrides() {
        let cli = Cli::try_parse_from([
            "lific",
            "--db",
            "/tmp/test.db",
            "start",
            "--port",
            "8080",
            "--host",
            "127.0.0.1",
        ])
        .unwrap();
        assert_eq!(cli.db, Some(PathBuf::from("/tmp/test.db")));
        match cli.command {
            Command::Start {
                port,
                host,
                init_if_missing,
            } => {
                assert_eq!(port, Some(8080));
                assert_eq!(host, Some("127.0.0.1".into()));
                assert!(!init_if_missing);
            }
            _ => panic!("expected Start"),
        }
    }

    /// Backward compat: client configs written by `lific connect --stdio`
    /// pass no flags, so bare `lific mcp` must keep meaning the local server.
    /// The guard is needed because `--url` reads `LIFIC_URL`.
    #[test]
    fn parse_mcp() {
        let _env = test_env::EnvGuard::cleared(&["LIFIC_URL"]);
        let cli = Cli::try_parse_from(["lific", "mcp"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Mcp {
                remote: false,
                url: None,
                instances: None
            }
        ));
    }

    #[test]
    fn parse_mcp_remote_with_url() {
        let _env = test_env::EnvGuard::cleared(&["LIFIC_URL"]);
        let cli =
            Cli::try_parse_from(["lific", "mcp", "--remote", "--url", "https://lific.example"])
                .unwrap();
        match cli.command {
            Command::Mcp {
                remote,
                url,
                instances,
            } => {
                assert!(remote);
                assert_eq!(url.as_deref(), Some("https://lific.example"));
                assert_eq!(instances, None, "--instances is opt-in");
            }
            _ => panic!("expected Mcp"),
        }
    }

    /// The multi-instance proxy takes a config path and nothing else.
    #[test]
    fn parse_mcp_instances() {
        let _env = test_env::EnvGuard::cleared(&["LIFIC_URL"]);
        let cli = Cli::try_parse_from(["lific", "mcp", "--instances", "/etc/lific/instances.toml"])
            .unwrap();
        match cli.command {
            Command::Mcp {
                remote,
                url,
                instances,
            } => {
                assert!(!remote, "--instances does not imply --remote");
                assert_eq!(url, None);
                assert_eq!(
                    instances,
                    Some(PathBuf::from("/etc/lific/instances.toml")),
                    "the config path is the whole configuration"
                );
            }
            _ => panic!("expected Mcp"),
        }
    }

    /// Two answers to "where does this route?"; clap refuses the pair.
    #[test]
    fn mcp_instances_conflicts_with_remote() {
        let error = Cli::try_parse_from([
            "lific",
            "mcp",
            "--remote",
            "--instances",
            "/etc/lific/instances.toml",
        ])
        .err()
        .map(|error| error.to_string())
        .expect("--instances and --remote are mutually exclusive");
        assert!(error.contains("cannot be used with"), "got: {error}");
    }

    #[test]
    fn parse_init() {
        let cli = Cli::try_parse_from(["lific", "init"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Init {
                no_service: false,
                here: false,
                name: _,
                auth_mode: _,
                password: _,
            }
        ));
    }

    #[test]
    fn parse_init_no_service() {
        let cli = Cli::try_parse_from(["lific", "init", "--no-service"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Init {
                no_service: true,
                here: false,
                name: _,
                auth_mode: _,
                password: _,
            }
        ));
    }

    // LIF-295: --here forces the directory-local layout. (Its conflict with
    // the global --config is enforced at run time in cmd_init, out of clap's
    // reach — covered by main.rs's init_target_tests.)
    #[test]
    fn parse_init_here() {
        let cli = Cli::try_parse_from(["lific", "init", "--here"]).unwrap();
        assert!(matches!(cli.command, Command::Init { here: true, .. }));
    }

    #[test]
    fn parse_service_actions() {
        for (arg, want) in [
            ("install", "Install"),
            ("uninstall", "Uninstall"),
            ("status", "Status"),
            ("stop", "Stop"),
            ("restart", "Restart"),
            ("run", "Run"),
            ("supervise", "Supervise"),
        ] {
            let cli = Cli::try_parse_from(["lific", "service", arg]).unwrap();
            let Command::Service { action } = cli.command else {
                panic!("expected Service for {arg}");
            };
            let got = match action {
                ServiceAction::Install => "Install",
                ServiceAction::Uninstall => "Uninstall",
                ServiceAction::Status => "Status",
                ServiceAction::Stop => "Stop",
                ServiceAction::Restart => "Restart",
                ServiceAction::Run => "Run",
                ServiceAction::Supervise => "Supervise",
            };
            assert_eq!(got, want);
        }
    }

    #[test]
    fn service_requires_an_action() {
        assert!(Cli::try_parse_from(["lific", "service"]).is_err());
    }

    #[test]
    fn parse_dump_defaults() {
        let cli = Cli::try_parse_from(["lific", "dump"]).unwrap();
        match cli.command {
            Command::Dump { out, allow_damaged } => {
                assert!(out.is_none());
                assert!(!allow_damaged);
            }
            _ => panic!("expected Dump"),
        }
    }

    #[test]
    fn parse_dump_with_out() {
        let cli = Cli::try_parse_from(["lific", "dump", "--out", "/tmp/backups"]).unwrap();
        match cli.command {
            Command::Dump { out, .. } => assert_eq!(out, Some(PathBuf::from("/tmp/backups"))),
            _ => panic!("expected Dump"),
        }
    }

    #[test]
    fn parse_restore_defaults() {
        let cli = Cli::try_parse_from(["lific", "restore", "/tmp/b.tar.gz"]).unwrap();
        match cli.command {
            Command::Restore {
                archive,
                force,
                allow_large,
            } => {
                assert_eq!(archive, PathBuf::from("/tmp/b.tar.gz"));
                assert!(!force);
                assert!(!allow_large, "restore stays bounded unless asked otherwise");
            }
            _ => panic!("expected Restore"),
        }
    }

    #[test]
    fn parse_restore_force() {
        let cli = Cli::try_parse_from(["lific", "restore", "/tmp/b.tar.gz", "--force"]).unwrap();
        match cli.command {
            Command::Restore {
                archive,
                force,
                allow_large,
            } => {
                assert_eq!(archive, PathBuf::from("/tmp/b.tar.gz"));
                assert!(force);
                assert!(!allow_large);
            }
            _ => panic!("expected Restore"),
        }
    }

    #[test]
    fn parse_restore_allow_large() {
        let cli =
            Cli::try_parse_from(["lific", "restore", "/tmp/b.tar.gz", "--allow-large"]).unwrap();
        match cli.command {
            Command::Restore {
                force, allow_large, ..
            } => {
                assert!(!force);
                assert!(allow_large, "--allow-large raises the restore size limits");
            }
            _ => panic!("expected Restore"),
        }
    }

    #[test]
    fn parse_doctor_no_key() {
        // A bare `lific doctor` parses; key is absent unless LIFIC_API_KEY is
        // set in the environment (clap env fallback). Guard against a stray
        // env var polluting the assertion.
        let cli = Cli::try_parse_from(["lific", "doctor"]).unwrap();
        match cli.command {
            Command::Doctor { key, repair } => {
                assert_eq!(key, env_fallback("LIFIC_API_KEY"));
                assert!(!repair);
            }
            _ => panic!("expected Doctor"),
        }
    }

    // ── login / logout parse tests ───────────────────────────

    #[test]
    fn parse_login_defaults() {
        let cli = Cli::try_parse_from(["lific", "login"]).unwrap();
        match cli.command {
            Command::Login {
                url,
                non_interactive,
                complete,
                label,
                no_store,
            } => {
                // Global `--url` is declared with `env = "LIFIC_URL"` and
                // shares its long name with this subcommand's own `--url`,
                // so the env fallback reaches this field too.
                assert_eq!(url, env_fallback("LIFIC_URL"));
                assert!(!non_interactive);
                assert!(complete.is_none());
                assert!(label.is_none());
                assert!(!no_store);
            }
            _ => panic!("expected Login"),
        }
    }

    #[test]
    fn parse_login_all_flags() {
        let cli = Cli::try_parse_from([
            "lific",
            "login",
            "--url",
            "http://127.0.0.1:3998",
            "--non-interactive",
            "--label",
            "my-laptop",
            "--no-store",
        ])
        .unwrap();
        match cli.command {
            Command::Login {
                url,
                non_interactive,
                complete,
                label,
                no_store,
            } => {
                assert_eq!(url, Some("http://127.0.0.1:3998".into()));
                assert!(non_interactive);
                assert!(complete.is_none());
                assert_eq!(label, Some("my-laptop".into()));
                assert!(no_store);
            }
            _ => panic!("expected Login"),
        }
    }

    #[test]
    fn parse_login_complete() {
        let cli = Cli::try_parse_from([
            "lific",
            "login",
            "--complete",
            "abc123def",
            "--url",
            "http://h:1",
        ])
        .unwrap();
        match cli.command {
            Command::Login { complete, url, .. } => {
                assert_eq!(complete, Some("abc123def".into()));
                assert_eq!(url, Some("http://h:1".into()));
            }
            _ => panic!("expected Login"),
        }
    }

    #[test]
    fn parse_logout_defaults() {
        let cli = Cli::try_parse_from(["lific", "logout"]).unwrap();
        match cli.command {
            Command::Logout { url } => assert_eq!(url, env_fallback("LIFIC_URL")),
            _ => panic!("expected Logout"),
        }
    }

    #[test]
    fn parse_logout_with_url() {
        let cli =
            Cli::try_parse_from(["lific", "logout", "--url", "https://lific.example"]).unwrap();
        match cli.command {
            Command::Logout { url } => assert_eq!(url, Some("https://lific.example".into())),
            _ => panic!("expected Logout"),
        }
    }

    #[test]
    fn parse_doctor_with_key_flag() {
        let cli = Cli::try_parse_from(["lific", "doctor", "--key", "lific_sk-live-abc"]).unwrap();
        match cli.command {
            Command::Doctor { key, repair } => {
                assert_eq!(key, Some("lific_sk-live-abc".into()));
                assert!(!repair);
            }
            _ => panic!("expected Doctor"),
        }
    }

    #[test]
    fn parse_doctor_with_repair_flag() {
        let cli = Cli::try_parse_from(["lific", "doctor", "--repair"]).unwrap();
        match cli.command {
            Command::Doctor { key, repair } => {
                assert_eq!(key, env_fallback("LIFIC_API_KEY"));
                assert!(repair);
            }
            _ => panic!("expected Doctor"),
        }
    }

    // ── connect / agents-md parse tests ──────────────────────

    #[test]
    fn parse_connect_defaults() {
        // `--url` reads LIFIC_URL, which other tests set under this lock.
        let _env = test_env::EnvGuard::cleared(&["LIFIC_URL"]);
        let cli = Cli::try_parse_from(["lific", "connect"]).unwrap();
        match cli.command {
            Command::Connect {
                clients,
                scope,
                stdio,
                oauth,
                url,
                key,
                user,
                yes,
                dry_run,
                skip_agents,
            } => {
                assert!(clients.is_empty());
                assert_eq!(scope, "global");
                assert!(!stdio);
                assert!(!oauth);
                assert_eq!(url, env_fallback("LIFIC_URL"));
                assert!(key.is_none());
                assert!(user.is_none());
                assert!(!yes);
                assert!(!dry_run);
                assert!(!skip_agents);
            }
            _ => panic!("expected Connect"),
        }
    }

    #[test]
    fn parse_connect_oauth_flag() {
        let cli = Cli::try_parse_from([
            "lific", "connect", "--oauth", "--client", "opencode", "--yes",
        ])
        .unwrap();
        match cli.command {
            Command::Connect {
                oauth,
                clients,
                stdio,
                key,
                ..
            } => {
                assert!(oauth, "--oauth must parse");
                assert_eq!(clients, vec!["opencode".to_string()]);
                assert!(!stdio);
                assert!(key.is_none());
            }
            _ => panic!("expected Connect"),
        }
    }

    #[test]
    fn parse_connect_repeatable_client_and_flags() {
        let cli = Cli::try_parse_from([
            "lific",
            "connect",
            "--client",
            "opencode",
            "--client",
            "codex",
            "--scope",
            "project",
            "--stdio",
            "--url",
            "http://127.0.0.1:9000/mcp",
            "--key",
            "lific_sk-live-K",
            "--user",
            "blake",
            "--yes",
            "--dry-run",
            "--skip-agents",
        ])
        .unwrap();
        match cli.command {
            Command::Connect {
                clients,
                scope,
                stdio,
                oauth,
                url,
                key,
                user,
                yes,
                dry_run,
                skip_agents,
            } => {
                assert_eq!(clients, vec!["opencode".to_string(), "codex".to_string()]);
                assert_eq!(scope, "project");
                assert!(stdio);
                assert!(!oauth);
                assert_eq!(url, Some("http://127.0.0.1:9000/mcp".into()));
                assert_eq!(key, Some("lific_sk-live-K".into()));
                assert_eq!(user, Some("blake".into()));
                assert!(yes);
                assert!(dry_run);
                assert!(skip_agents);
            }
            _ => panic!("expected Connect"),
        }
    }

    #[test]
    fn parse_agents_md_defaults() {
        let cli = Cli::try_parse_from(["lific", "agents-md"]).unwrap();
        match cli.command {
            Command::AgentsMd { path, project } => {
                assert!(path.is_none());
                assert!(project.is_none());
            }
            _ => panic!("expected AgentsMd"),
        }
    }

    #[test]
    fn parse_agents_md_with_path_and_project() {
        let cli = Cli::try_parse_from([
            "lific",
            "agents-md",
            "--path",
            "docs/AGENTS.md",
            "--project",
            "LIF",
        ])
        .unwrap();
        match cli.command {
            Command::AgentsMd { path, project } => {
                assert_eq!(path, Some(PathBuf::from("docs/AGENTS.md")));
                assert_eq!(project, Some("LIF".into()));
            }
            _ => panic!("expected AgentsMd"),
        }
    }

    #[test]
    fn parse_bind_reports_when_no_project_is_named() {
        let cli = Cli::try_parse_from(["lific", "bind"]).unwrap();
        match cli.command {
            Command::Bind { project, create } => {
                assert!(project.is_none());
                assert!(!create);
            }
            _ => panic!("expected Bind"),
        }
    }

    #[test]
    fn parse_bind_with_a_project_and_create() {
        let cli = Cli::try_parse_from(["lific", "bind", "LIF", "--create"]).unwrap();
        match cli.command {
            Command::Bind { project, create } => {
                assert_eq!(project, Some("LIF".into()));
                assert!(create);
            }
            _ => panic!("expected Bind"),
        }
    }

    #[test]
    fn parse_completion_fish() {
        let cli = Cli::try_parse_from(["lific", "completion", "fish"]).unwrap();
        match cli.command {
            Command::Completion { shell } => {
                assert_eq!(shell, clap_complete::Shell::Fish);
            }
            _ => panic!("expected Completion"),
        }
    }

    #[test]
    fn parse_completion_bash() {
        let cli = Cli::try_parse_from(["lific", "completion", "bash"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Completion {
                shell: clap_complete::Shell::Bash,
            }
        ));
    }

    #[test]
    fn parse_completion_rejects_garbage() {
        assert!(Cli::try_parse_from(["lific", "completion", "notashell"]).is_err());
    }

    #[test]
    fn parse_instance_info() {
        let cli = Cli::try_parse_from(["lific", "instance", "info"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Instance {
                action: InstanceAction::Info,
            }
        ));
    }

    #[test]
    fn parse_instance_set() {
        let cli = Cli::try_parse_from([
            "lific",
            "instance",
            "set",
            "--name",
            "Acme Eng",
            "--signups",
            "false",
            "--signup-domains",
            "acme.com,sub.acme.com",
            "--session-days",
            "14",
            "--login-message",
            "Ask #it for access",
            "--auto-login",
            "true",
            "--stale-active-days",
            "5",
            "--stale-active-reset-days",
            "0",
        ])
        .unwrap();
        match cli.command {
            Command::Instance {
                action:
                    InstanceAction::Set {
                        name,
                        signups,
                        signup_domains,
                        session_days,
                        login_message,
                        auto_login,
                        stale_active_days,
                        stale_active_reset_days,
                    },
            } => {
                assert_eq!(name, Some("Acme Eng".into()));
                assert_eq!(signups, Some(false));
                assert_eq!(signup_domains, Some("acme.com,sub.acme.com".into()));
                assert_eq!(session_days, Some(14));
                assert_eq!(login_message, Some("Ask #it for access".into()));
                assert_eq!(auto_login, Some(true));
                assert_eq!(stale_active_days, Some(5));
                assert_eq!(stale_active_reset_days, Some(0));
            }
            _ => panic!("expected Instance Set"),
        }
    }

    #[test]
    fn parse_key_create() {
        let cli = Cli::try_parse_from(["lific", "key", "create", "--name", "test-key"]).unwrap();
        match cli.command {
            Command::Key {
                action:
                    KeyAction::Create {
                        name,
                        user,
                        expires,
                    },
            } => {
                assert_eq!(name, "test-key");
                assert!(user.is_none());
                assert!(expires.is_none());
            }
            _ => panic!("expected Key Create"),
        }
    }

    #[test]
    fn parse_key_create_with_user() {
        let cli = Cli::try_parse_from([
            "lific", "key", "create", "--name", "my-key", "--user", "blake",
        ])
        .unwrap();
        match cli.command {
            Command::Key {
                action:
                    KeyAction::Create {
                        name,
                        user,
                        expires,
                    },
            } => {
                assert_eq!(name, "my-key");
                assert_eq!(user, Some("blake".into()));
                assert!(expires.is_none());
            }
            _ => panic!("expected Key Create"),
        }
    }

    #[test]
    fn parse_key_create_with_expires() {
        let cli = Cli::try_parse_from([
            "lific",
            "key",
            "create",
            "--name",
            "temp-key",
            "--expires",
            "2026-12-31",
        ])
        .unwrap();
        match cli.command {
            Command::Key {
                action:
                    KeyAction::Create {
                        name,
                        user,
                        expires,
                    },
            } => {
                assert_eq!(name, "temp-key");
                assert!(user.is_none());
                assert_eq!(expires, Some("2026-12-31".into()));
            }
            _ => panic!("expected Key Create"),
        }
    }

    #[test]
    fn parse_key_assign() {
        let cli = Cli::try_parse_from([
            "lific", "key", "assign", "--name", "opencode", "--user", "blake",
        ])
        .unwrap();
        match cli.command {
            Command::Key {
                action: KeyAction::Assign { name, user },
            } => {
                assert_eq!(name, "opencode");
                assert_eq!(user, "blake");
            }
            _ => panic!("expected Key Assign"),
        }
    }

    #[test]
    fn parse_key_revoke() {
        let cli = Cli::try_parse_from(["lific", "key", "revoke", "--name", "old"]).unwrap();
        match cli.command {
            Command::Key {
                action: KeyAction::Revoke { name },
            } => assert_eq!(name, "old"),
            _ => panic!("expected Key Revoke"),
        }
    }

    #[test]
    fn parse_user_create() {
        let cli = Cli::try_parse_from([
            "lific",
            "user",
            "create",
            "--username",
            "blake",
            "--email",
            "b@test.com",
            "--password",
            "secret123",
            "--admin",
        ])
        .unwrap();
        match cli.command {
            Command::User {
                action:
                    UserAction::Create {
                        username,
                        email,
                        password,
                        admin,
                        bot,
                    },
            } => {
                assert_eq!(username, "blake");
                assert_eq!(email, "b@test.com");
                assert_eq!(password, Some("secret123".into()));
                assert!(admin);
                assert!(!bot);
            }
            _ => panic!("expected User Create"),
        }
    }

    #[test]
    fn parse_user_list() {
        let cli = Cli::try_parse_from(["lific", "user", "list"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::User {
                action: UserAction::List,
            }
        ));
    }

    // ── LIF-291: user set-password ───────────────────────────

    #[test]
    fn parse_user_set_password() {
        let cli =
            Cli::try_parse_from(["lific", "user", "set-password", "--username", "blake"]).unwrap();
        match cli.command {
            Command::User {
                action: UserAction::SetPassword { username, password },
            } => {
                assert_eq!(username, "blake");
                assert!(password.is_none(), "password omitted → interactive prompt");
            }
            _ => panic!("expected User SetPassword"),
        }
    }

    #[test]
    fn parse_user_set_password_with_password_flag() {
        let cli = Cli::try_parse_from([
            "lific",
            "user",
            "set-password",
            "-u",
            "blake",
            "-p",
            "newpass123",
        ])
        .unwrap();
        match cli.command {
            Command::User {
                action: UserAction::SetPassword { username, password },
            } => {
                assert_eq!(username, "blake");
                assert_eq!(password, Some("newpass123".into()));
            }
            _ => panic!("expected User SetPassword"),
        }
    }

    // ── LIF-290: member management ───────────────────────────

    #[test]
    fn parse_member_add_defaults_to_viewer() {
        let cli = Cli::try_parse_from([
            "lific",
            "member",
            "add",
            "--project",
            "LIF",
            "--user",
            "bob",
        ])
        .unwrap();
        match cli.command {
            Command::Member {
                action:
                    MemberAction::Add {
                        project,
                        user,
                        role,
                        all,
                    },
            } => {
                assert_eq!(project, Some("LIF".into()));
                assert_eq!(user, "bob");
                assert_eq!(role, "viewer");
                assert!(!all);
            }
            _ => panic!("expected Member Add"),
        }
    }

    #[test]
    fn parse_member_add_all_projects() {
        let cli = Cli::try_parse_from([
            "lific",
            "member",
            "add",
            "--all",
            "--user",
            "bob",
            "--role",
            "maintainer",
        ])
        .unwrap();
        match cli.command {
            Command::Member {
                action:
                    MemberAction::Add {
                        project,
                        user,
                        role,
                        all,
                    },
            } => {
                assert!(project.is_none());
                assert_eq!(user, "bob");
                assert_eq!(role, "maintainer");
                assert!(all);
            }
            _ => panic!("expected Member Add"),
        }
    }

    #[test]
    fn parse_member_add_requires_project_or_all() {
        assert!(
            Cli::try_parse_from(["lific", "member", "add", "--user", "bob"]).is_err(),
            "one of --project / --all is required"
        );
        assert!(
            Cli::try_parse_from([
                "lific",
                "member",
                "add",
                "--project",
                "LIF",
                "--all",
                "--user",
                "bob",
            ])
            .is_err(),
            "--project conflicts with --all"
        );
    }

    #[test]
    fn parse_member_list_role_remove() {
        assert!(matches!(
            Cli::try_parse_from(["lific", "member", "list", "--project", "LIF"])
                .unwrap()
                .command,
            Command::Member {
                action: MemberAction::List { .. }
            }
        ));
        match Cli::try_parse_from([
            "lific", "member", "role", "-p", "LIF", "-u", "bob", "-r", "lead",
        ])
        .unwrap()
        .command
        {
            Command::Member {
                action:
                    MemberAction::Role {
                        project,
                        user,
                        role,
                    },
            } => {
                assert_eq!(
                    (project.as_str(), user.as_str(), role.as_str()),
                    ("LIF", "bob", "lead")
                );
            }
            _ => panic!("expected Member Role"),
        }
        assert!(matches!(
            Cli::try_parse_from(["lific", "member", "remove", "-p", "LIF", "-u", "bob"])
                .unwrap()
                .command,
            Command::Member {
                action: MemberAction::Remove { .. }
            }
        ));
    }

    #[test]
    fn parse_global_config_flag() {
        let cli = Cli::try_parse_from(["lific", "--config", "/etc/lific.toml", "start"]).unwrap();
        assert_eq!(cli.config, Some(PathBuf::from("/etc/lific.toml")));
    }

    proptest! {
        #[test]
        fn arbitrary_unknown_commands_are_rejected(argument in "[a-z]{1,32}") {
            let invalid = format!("unknown-{argument}");
            let error = Cli::try_parse_from(["lific", invalid.as_str()]).err();
            prop_assert_eq!(error.map(|error| error.kind()), Some(clap::error::ErrorKind::InvalidSubcommand));
        }
    }

    #[test]
    fn missing_subcommand_errors() {
        assert!(Cli::try_parse_from(["lific"]).is_err());
    }

    // ── Issue CLI tests ──────────────────────────────────────

    #[test]
    fn parse_issue_list() {
        let cli = Cli::try_parse_from(["lific", "issue", "list", "--project", "LIF"]).unwrap();
        match cli.command {
            Command::Issue {
                action:
                    IssueAction::List {
                        project,
                        status,
                        priority,
                        module,
                        label,
                        workable,
                        assignee,
                        limit,
                    },
            } => {
                assert_eq!(project, "LIF");
                assert!(assignee.is_none());
                assert!(status.is_none());
                assert!(priority.is_none());
                assert!(module.is_none());
                assert!(label.is_none());
                assert!(!workable);
                assert!(limit.is_none());
            }
            _ => panic!("expected Issue List"),
        }
    }

    #[test]
    fn parse_issue_list_with_filters() {
        let cli = Cli::try_parse_from([
            "lific",
            "issue",
            "list",
            "--project",
            "LIF",
            "--status",
            "active",
            "--priority",
            "urgent",
            "--workable",
            "--limit",
            "10",
        ])
        .unwrap();
        match cli.command {
            Command::Issue {
                action:
                    IssueAction::List {
                        project,
                        status,
                        priority,
                        workable,
                        limit,
                        ..
                    },
            } => {
                assert_eq!(project, "LIF");
                assert_eq!(status, Some("active".into()));
                assert_eq!(priority, Some("urgent".into()));
                assert!(workable);
                assert_eq!(limit, Some(10));
            }
            _ => panic!("expected Issue List"),
        }
    }

    #[test]
    fn parse_issue_get() {
        let cli = Cli::try_parse_from(["lific", "issue", "get", "LIF-42"]).unwrap();
        match cli.command {
            Command::Issue {
                action: IssueAction::Get { identifier },
            } => assert_eq!(identifier, "LIF-42"),
            _ => panic!("expected Issue Get"),
        }
    }

    #[test]
    fn parse_issue_create() {
        let cli = Cli::try_parse_from([
            "lific",
            "issue",
            "create",
            "--project",
            "LIF",
            "--title",
            "Fix bug",
            "--priority",
            "high",
            "--labels",
            "bug,urgent",
        ])
        .unwrap();
        match cli.command {
            Command::Issue {
                action:
                    IssueAction::Create {
                        project,
                        title,
                        priority,
                        labels,
                        status,
                        ..
                    },
            } => {
                assert_eq!(project, "LIF");
                assert_eq!(title, "Fix bug");
                assert_eq!(priority, "high");
                assert_eq!(status, "backlog");
                assert_eq!(labels, Some("bug,urgent".into()));
            }
            _ => panic!("expected Issue Create"),
        }
    }

    #[test]
    fn parse_issue_update() {
        let cli = Cli::try_parse_from(["lific", "issue", "update", "LIF-42", "--status", "done"])
            .unwrap();
        match cli.command {
            Command::Issue {
                action:
                    IssueAction::Update {
                        identifier,
                        status,
                        title,
                        ..
                    },
            } => {
                assert_eq!(identifier, "LIF-42");
                assert_eq!(status, Some("done".into()));
                assert!(title.is_none());
            }
            _ => panic!("expected Issue Update"),
        }
    }

    // ── Project CLI tests ────────────────────────────────────

    #[test]
    fn parse_project_list() {
        let cli = Cli::try_parse_from(["lific", "project", "list"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Project {
                action: ProjectAction::List
            }
        ));
    }

    #[test]
    fn parse_project_create() {
        let cli = Cli::try_parse_from([
            "lific",
            "project",
            "create",
            "--name",
            "My Project",
            "--identifier",
            "MP",
        ])
        .unwrap();
        match cli.command {
            Command::Project {
                action:
                    ProjectAction::Create {
                        name,
                        identifier,
                        description,
                        conventions,
                    },
            } => {
                assert_eq!(name, "My Project");
                assert_eq!(identifier, "MP");
                assert_eq!(description, "");
                assert_eq!(conventions, "empty");
            }
            _ => panic!("expected Project Create"),
        }
    }

    // ── Search CLI test ──────────────────────────────────────

    #[test]
    fn parse_search() {
        let cli =
            Cli::try_parse_from(["lific", "search", "auth flow", "--project", "LIF"]).unwrap();
        match cli.command {
            Command::Search {
                query,
                project,
                limit,
            } => {
                assert_eq!(query, "auth flow");
                assert_eq!(project, Some("LIF".into()));
                assert!(limit.is_none());
            }
            _ => panic!("expected Search"),
        }
    }

    #[test]
    fn parse_export_project() {
        let cli =
            Cli::try_parse_from(["lific", "export", "project", "LIF", "--output", "/tmp/out"])
                .unwrap();
        match cli.command {
            Command::Export {
                action: ExportAction::Project { project, output },
            } => {
                assert_eq!(project, "LIF");
                assert_eq!(output, PathBuf::from("/tmp/out"));
            }
            _ => panic!("expected Export Project"),
        }
    }

    // ── Comment CLI tests ────────────────────────────────────

    #[test]
    fn parse_comment_list() {
        let cli = Cli::try_parse_from(["lific", "comment", "list", "LIF-42"]).unwrap();
        match cli.command {
            Command::Comment {
                action:
                    CommentAction::List {
                        identifier,
                        limit,
                        offset,
                        order,
                    },
            } => {
                assert_eq!(identifier, "LIF-42");
                // Bounded and newest-first unless the caller says otherwise.
                assert_eq!(limit, crate::db::queries::DEFAULT_PAGE_LIMIT);
                assert_eq!(offset, 0);
                assert_eq!(order, "desc");
            }
            _ => panic!("expected Comment List"),
        }
    }

    #[test]
    fn parse_comment_list_paging_flags() {
        let cli = Cli::try_parse_from([
            "lific", "comment", "list", "LIF-42", "--limit", "10", "--offset", "20", "--order",
            "asc",
        ])
        .unwrap();
        match cli.command {
            Command::Comment {
                action:
                    CommentAction::List {
                        limit,
                        offset,
                        order,
                        ..
                    },
            } => {
                assert_eq!(limit, 10);
                assert_eq!(offset, 20);
                assert_eq!(order, "asc");
            }
            _ => panic!("expected Comment List"),
        }
    }

    /// Only asc and desc are sort directions, and clap says so before any
    /// backend is reached. The SQL backend would reject it too, but the
    /// remote backend would otherwise ship the garbage value to the server.
    #[test]
    fn parse_comment_list_rejects_an_invalid_order() {
        assert!(
            Cli::try_parse_from(["lific", "comment", "list", "LIF-42", "--order", "newest"])
                .is_err()
        );
    }

    #[test]
    fn parse_comment_add() {
        let cli = Cli::try_parse_from([
            "lific",
            "comment",
            "add",
            "LIF-42",
            "--content",
            "Looking into this",
        ])
        .unwrap();
        match cli.command {
            Command::Comment {
                action:
                    CommentAction::Add {
                        identifier,
                        content,
                        user,
                        ..
                    },
            } => {
                assert_eq!(identifier, "LIF-42");
                assert_eq!(content, "Looking into this");
                assert!(user.is_none());
            }
            _ => panic!("expected Comment Add"),
        }
    }

    // ── Module CLI tests ─────────────────────────────────────

    #[test]
    fn parse_module_list() {
        let cli = Cli::try_parse_from(["lific", "module", "list", "--project", "LIF"]).unwrap();
        match cli.command {
            Command::Module {
                action: ModuleAction::List { project },
            } => assert_eq!(project, "LIF"),
            _ => panic!("expected Module List"),
        }
    }

    #[test]
    fn parse_module_create() {
        let cli = Cli::try_parse_from([
            "lific",
            "module",
            "create",
            "--project",
            "LIF",
            "--name",
            "Core",
        ])
        .unwrap();
        match cli.command {
            Command::Module {
                action:
                    ModuleAction::Create {
                        project,
                        name,
                        status,
                        ..
                    },
            } => {
                assert_eq!(project, "LIF");
                assert_eq!(name, "Core");
                assert_eq!(status, "active");
            }
            _ => panic!("expected Module Create"),
        }
    }

    // ── Label CLI tests ──────────────────────────────────────

    #[test]
    fn parse_label_create() {
        let cli = Cli::try_parse_from([
            "lific",
            "label",
            "create",
            "--project",
            "LIF",
            "--name",
            "bug",
            "--color",
            "#EF4444",
        ])
        .unwrap();
        match cli.command {
            Command::Label {
                action:
                    LabelAction::Create {
                        project,
                        name,
                        color,
                    },
            } => {
                assert_eq!(project, "LIF");
                assert_eq!(name, "bug");
                assert_eq!(color, "#EF4444");
            }
            _ => panic!("expected Label Create"),
        }
    }

    // ── Folder CLI tests ─────────────────────────────────────

    #[test]
    fn parse_folder_create() {
        let cli = Cli::try_parse_from([
            "lific",
            "folder",
            "create",
            "--project",
            "LIF",
            "--name",
            "Architecture",
        ])
        .unwrap();
        match cli.command {
            Command::Folder {
                action: FolderAction::Create { project, name },
            } => {
                assert_eq!(project, "LIF");
                assert_eq!(name, "Architecture");
            }
            _ => panic!("expected Folder Create"),
        }
    }

    // ── JSON flag test ───────────────────────────────────────

    #[test]
    fn parse_json_flag() {
        let cli = Cli::try_parse_from(["lific", "--json", "project", "list"]).unwrap();
        assert!(cli.json);
        assert!(matches!(
            cli.command,
            Command::Project {
                action: ProjectAction::List
            }
        ));
    }

    #[test]
    fn json_flag_defaults_to_false() {
        let cli = Cli::try_parse_from(["lific", "project", "list"]).unwrap();
        assert!(!cli.json);
    }
}
