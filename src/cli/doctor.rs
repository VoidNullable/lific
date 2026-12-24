//! `lific doctor` — diagnostic command.
//!
//! Runs a series of checks over the local setup and prints a colored
//! green/yellow/red status per check, in the spirit of `gh auth status` and
//! `claude doctor`. Both humans and agents run this to confirm a setup works;
//! it is the anti-"silent setup bug" tool.
//!
//! Exit semantics: any `fail` makes the process exit non-zero (we return an
//! `Err` string so `main`'s `?` propagation sets the code). `warn` never fails
//! the run — a warn means "works, but you should know" (e.g. no config file, no
//! server running). Server-dependent checks are `skipped` (neither pass nor
//! fail) when nothing is listening, so `doctor` is useful offline.
//!
//! ## Check catalogue (exact semantics)
//!
//! 1. **config** — which config file is in use. Explicit `--config` / `./lific.toml`
//!    / `~/.config/lific/lific.toml` = pass. Built-in defaults (no file) = warn.
//!    A file that exists but fails to parse = fail; the already-computed
//!    resolution is reported without repeating candidate discovery.
//!
//!    When the candidate search finds nothing (or fails), the run diagnoses
//!    the operator's instance instead of an abstraction, via witnesses ranked
//!    by freshness: the running server process's own `--config` first, then
//!    the config the installed background service's definition names. A
//!    witness-found config passes with its provenance named ("the running
//!    lific process"); a witness naming a missing file fails with that path
//!    named; a witness that disagrees with a candidate-found config warns,
//!    naming both (a repo-local config beside a running personal instance is
//!    legitimate — the divergence is the fact worth surfacing). A candidate
//!    that failed to parse and was replaced by a witness also warns, naming
//!    the parse error.
//!
//!    A failed resolution is **fail-closed**: every check that would otherwise
//!    read a configured value is skipped with that reason named, because the
//!    built-in defaults describe a different instance than the one the operator
//!    meant to diagnose. Only an explicit `--db PATH` names a target
//!    independently of config, so it is the one thing still inspected (or
//!    repaired) after a resolution failure. Backups and every server-dependent
//!    check are skipped outright, so no stored credential is ever presented to
//!    the default endpoint on the strength of a configuration we failed to read.
//! 2. **database** — file present and readable without migrations. Missing file
//!    with a writable parent = warn (run `lific init`); unwritable parent =
//!    fail. An existing non-Lific database = fail. A database another process
//!    holds locked = warn (inconclusive, not corrupt). `--repair` opts into
//!    applying pending migrations through the normal database opener.
//!
//!    **project_access** follows it, only on a database that went through the
//!    3.0 upgrade from legacy authorization (it records who lost access then).
//!    Anyone still without a role in a project they could reach before = warn,
//!    naming them and the `lific member add` command that restores access;
//!    everyone restored or gone = pass. Read-only, like the database check.
//!
//!    Read-only inspection is a **logical** contract: it opens the file with
//!    `SQLITE_OPEN_READ_ONLY`, bounds contention with a busy timeout, and reads
//!    both facts inside one deferred transaction, so it never runs migrations
//!    and never changes schema or application data. It does allow SQLite's own
//!    bookkeeping, notably creating or updating the `-shm` file needed to read a
//!    WAL database, which is what lets doctor see data that has not been
//!    checkpointed yet.
//!
//!    **integrity** follows the database check: SQLite's full
//!    `integrity_check`. A damaged search index = fail, naming it and saying
//!    that the records are sound; `--repair` rebuilds it, before migrations
//!    run. Any other damage = fail with the way back, and then `--repair`
//!    changes nothing and runs no migrations. Not checked (locked) = warn.
//! 3. **backups** — only when enabled. Dir missing = warn (server creates it);
//!    dir present but unwritable = fail; no backups yet = warn; otherwise pass
//!    with the most-recent backup age vs the configured interval. Fail while
//!    the database is too damaged to back up.
//! 4. **service** — the background service installed by `lific init`. No
//!    service manager on this platform = skipped (the operator's only mode is
//!    foreground `lific start`; there is nothing to diagnose). Unreadable
//!    service state = warn. Not installed = skipped: doctor inspects the
//!    *per-user* service, and its absence says nothing about the instance (a
//!    system-level unit, a container, or another supervisor may own the
//!    server), so it is reported without a warning and the `server` check
//!    carries the alarm. Installed but not running = warn with the restart
//!    command and the platform's log hint. Installed and running = pass. The
//!    check reads no configured value — it inspects the machine's installed
//!    service — so it still runs when configuration resolution failed (see the
//!    fail-closed note under config).
//! 5. **server** — HTTP reachability of `http://{host}:{port}/api/health`
//!    (0.0.0.0 → 127.0.0.1). A 2xx response passes; another HTTP status warns
//!    while dependent checks continue. Not running warns and skips them.
//! 6. **oauth_discovery** — `GET {base}/.well-known/oauth-protected-resource/mcp`
//!    → 200 + JSON containing `resource`. Skipped when the server is unreachable.
//! 7. **mcp** — `POST {base}/mcp` JSON-RPC `initialize`. No key → expect 401 with
//!    a `WWW-Authenticate` header (auth enforced, discovery advertised) = pass.
//!    With a key → expect 200 + a `serverInfo` result = pass; wrong key = fail.
//!    Skipped when the server is unreachable.
//! 8. **public_url** — only when `server.public_url` is set. `GET
//!    {public_url}/.well-known/oauth-protected-resource/mcp` reachable = pass;
//!    unreachable = warn (may be firewalled from this vantage point).

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;

use crate::cli::service::{self, Manager, StatusReport};
use crate::config::Config;

mod client_configs;
mod integrity;

pub(crate) use integrity::{Damage, find_damage};

/// How long read-only inspection waits for a competing lock before reporting
/// the database as busy. Bounded so `doctor` stays a fast command even when the
/// server is mid-write.
const DATABASE_BUSY_TIMEOUT: Duration = Duration::from_secs(3);

/// Outcome of a single check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Pass,
    Warn,
    Fail,
    /// The check could not run (e.g. server offline). Neither success nor
    /// failure — never affects the exit code.
    Skipped,
}

/// One check's result.
#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub name: String,
    pub status: Status,
    pub detail: String,
    /// Every item the check is about, when it is about a list. JSON carries
    /// all of them; the text report shows the first [`TEXT_ENTRIES_SHOWN`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<String>,
}

/// How many [`Check::entries`] the text report lists before summarizing.
const TEXT_ENTRIES_SHOWN: usize = 10;

impl Check {
    fn new(name: &str, status: Status, detail: impl Into<String>) -> Self {
        Self {
            name: name.to_string(),
            status,
            detail: detail.into(),
            entries: Vec::new(),
        }
    }

    fn with_entries(mut self, entries: Vec<String>) -> Self {
        self.entries = entries;
        self
    }

    /// The detail as the text report prints it, with the entries shortened.
    fn text_detail(&self) -> String {
        if self.entries.is_empty() {
            return self.detail.clone();
        }
        let mut listed = self
            .entries
            .iter()
            .take(TEXT_ENTRIES_SHOWN)
            .cloned()
            .collect::<Vec<_>>()
            .join("; ");
        if self.entries.len() > TEXT_ENTRIES_SHOWN {
            listed.push_str(&format!(
                "; and {} more (--json lists every one)",
                self.entries.len() - TEXT_ENTRIES_SHOWN
            ));
        }
        format!("{} {listed}", self.detail)
    }
}

/// The full report: the ordered checks plus the derived ok flag.
#[derive(Debug, Serialize)]
pub struct Report {
    pub checks: Vec<Check>,
    pub ok: bool,
}

impl Report {
    fn new(checks: Vec<Check>) -> Self {
        let ok = !checks.iter().any(|c| c.status == Status::Fail);
        Self { checks, ok }
    }

    /// Count of failed checks (drives the error message / exit code).
    pub fn fail_count(&self) -> usize {
        self.checks
            .iter()
            .filter(|c| c.status == Status::Fail)
            .count()
    }

    /// Human-readable one-line summary, e.g. "5 passed, 1 warning, 1 skipped".
    pub fn summary(&self) -> String {
        let mut passed = 0;
        let mut warned = 0;
        let mut failed = 0;
        let mut skipped = 0;
        for c in &self.checks {
            match c.status {
                Status::Pass => passed += 1,
                Status::Warn => warned += 1,
                Status::Fail => failed += 1,
                Status::Skipped => skipped += 1,
            }
        }
        let mut parts = vec![format!("{passed} passed")];
        if warned > 0 {
            parts.push(format!("{warned} warning{}", plural(warned)));
        }
        if failed > 0 {
            parts.push(format!("{failed} failed"));
        }
        if skipped > 0 {
            parts.push(format!("{skipped} skipped"));
        }
        parts.join(", ")
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// Resolve `0.0.0.0` / `::` (bind-all) to a loopback address a client can
/// actually connect to. Everything else passes through unchanged.
fn connect_host(host: &str) -> &str {
    match host {
        "0.0.0.0" => "127.0.0.1",
        "::" | "[::]" => "127.0.0.1",
        other => other,
    }
}

/// The base URL a client on this machine would dial to reach the configured
/// server. Bind-all is rewritten to loopback and IPv6 literals are bracketed,
/// so a `[server] host = "::1"` yields `http://[::1]:PORT` rather than the
/// unparseable `http://::1:PORT`.
fn connect_base(cfg: &Config) -> String {
    format!(
        "http://{}:{}",
        crate::display_host(connect_host(&cfg.server.host)),
        cfg.server.port
    )
}

/// Run doctor with the canonical configuration-selection result. A malformed
/// configuration is reported and every configuration-dependent check is
/// skipped, so doctor never diagnoses defaults the operator did not choose.
/// `database_override` names a target independently of config, and `repair`
/// explicitly opts into applying migrations and rebuilding a damaged search
/// index.
pub async fn run(
    resolution: Result<crate::config::ResolvedConfig, crate::config::ConfigError>,
    explicit_config: bool,
    database_override: Option<&Path>,
    key: Option<&str>,
    repair: bool,
    json: bool,
) -> Result<(), String> {
    let database_mode = if repair {
        DatabaseCheckMode::Repair
    } else {
        DatabaseCheckMode::ReadOnly
    };
    // An explicit --config stands the witnesses down: nothing is discovered.
    let (running, installed) = if explicit_config {
        (None, None)
    } else {
        (service::running_config(), service::installed_config())
    };
    let witnesses = Witnesses {
        explicit: explicit_config,
        running: running.as_deref(),
        installed: installed.as_deref(),
    };
    let report = build_report(resolution, witnesses, database_override, key, database_mode).await;
    print_report(&report, json);
    match report.fail_count() {
        0 => Ok(()),
        count => Err(format!("doctor: {count} check(s) failed")),
    }
}

/// Reason attached to every check skipped because configuration selection
/// failed. Named on each check so the output says why it did not run.
const CONFIG_UNRESOLVED: &str = "configuration could not be resolved; skipped";

/// Which config this doctor run diagnoses, and how it was found. Doctor's
/// object of diagnosis is the operator's instance on this machine, and the
/// witnesses of that instance are ranked by freshness: the live process's
/// own `--config` beats the install-time service definition, which beats the
/// ordinary candidate search. An explicit `--config` overrides them all.
struct ConfigSelection {
    resolution: Result<crate::config::ResolvedConfig, crate::config::ConfigError>,
    /// Where the config came from, when a witness found it rather than the
    /// ordinary candidate search.
    provenance: Option<&'static str>,
    /// The candidate-search failure a witness replaced, if any — kept so a
    /// broken candidate file is still named, not silently papered over.
    superseded: Option<String>,
    /// Witnesses that point somewhere other than the selected config:
    /// `(witness label, their path)`. The canonical case is a stale service
    /// definition naming a config the live process left behind.
    divergent: Vec<(&'static str, PathBuf)>,
}

const RUNNING_PROCESS_LABEL: &str = "the running lific process";
const INSTALLED_SERVICE_LABEL: &str = "the installed service's definition";

/// Apply the freshness-ranked witnesses to the ordinary resolution. Pure
/// apart from [`crate::config::Config::resolve`] and the same-file probe
/// ([`same_config`]), so the policy is tested with tempdir files through
/// the same entrance the report uses.
fn select_instance_config(
    resolution: Result<crate::config::ResolvedConfig, crate::config::ConfigError>,
    explicit: bool,
    running: Option<&Path>,
    installed: Option<&Path>,
) -> ConfigSelection {
    // An operator-named config is the object of diagnosis; its failure is
    // reported as found, never replaced by a machine witness.
    if explicit {
        return ConfigSelection {
            resolution,
            provenance: None,
            superseded: None,
            divergent: Vec::new(),
        };
    }
    let witnesses = [
        (RUNNING_PROCESS_LABEL, running),
        (INSTALLED_SERVICE_LABEL, installed),
    ];
    // A candidate that named a real file wins on its own; witnesses only
    // diverge from it (reported, not overruled — a repo-local lific.toml
    // beside a running personal instance is a legitimate state).
    let candidate_won = matches!(&resolution, Ok(resolved) if resolved.source != crate::config::ConfigSource::BuiltInDefault);
    if candidate_won {
        let selected = resolution
            .as_ref()
            .ok()
            .and_then(|resolved| resolved.path.clone());
        let divergent = witnesses
            .iter()
            .filter_map(|(label, path)| {
                let path = (*path)?;
                let same = selected
                    .as_deref()
                    .is_some_and(|selected| same_config(selected, path));
                (!same).then(|| (*label, path.to_path_buf()))
            })
            .collect();
        return ConfigSelection {
            resolution,
            provenance: None,
            superseded: None,
            divergent,
        };
    }
    // Nothing found by candidates (or the search itself failed): the
    // freshest witness that has a path decides what this run diagnoses.
    let Some((label, path)) = witnesses
        .iter()
        .find_map(|(label, path)| path.map(|p| (*label, p)))
    else {
        return ConfigSelection {
            resolution,
            provenance: None,
            superseded: None,
            divergent: Vec::new(),
        };
    };
    let superseded = resolution.as_ref().err().map(ToString::to_string);
    let divergent = witnesses
        .iter()
        .filter_map(|(other, other_path)| {
            let other_path = (*other_path)?;
            (!same_config(other_path, path) && *other != label)
                .then(|| (*other, other_path.to_path_buf()))
        })
        .collect();
    ConfigSelection {
        resolution: crate::config::Config::resolve(Some(path)),
        provenance: Some(label),
        superseded,
        divergent,
    }
}

/// Whether two config paths name the same file. Witness paths arrive as raw
/// command-line and definition text — symlinks, `./` prefixes, whatever the
/// installer wrote — so textual equality alone would report divergence
/// between two spellings of one file. Canonicalize when both sides exist; a
/// missing side cannot be canonicalized, and a missing witness file is its
/// own check outcome rather than a same-file question.
fn same_config(a: &Path, b: &Path) -> bool {
    a == b
        || match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
}

/// The local witnesses of "which instance runs on this machine", fetched by
/// [`run`] and injected into [`build_report`] so tests diagnose a constructed
/// world instead of whatever happens to run on the machine the test is on.
#[derive(Default)]
struct Witnesses<'a> {
    /// The operator named a config with `--config`: that choice is the object
    /// of diagnosis, and its failure (missing, unparseable) is the report —
    /// witnesses stand down rather than overrule the instruction.
    explicit: bool,
    running: Option<&'a Path>,
    installed: Option<&'a Path>,
}

/// Assemble the structured report from the single configuration-selection
/// result. This function owns doctor's fail-closed policy, so callers cannot
/// report one resolution while checking an unrelated configuration.
async fn build_report(
    resolution: Result<crate::config::ResolvedConfig, crate::config::ConfigError>,
    witnesses: Witnesses<'_>,
    database_override: Option<&Path>,
    key: Option<&str>,
    database_mode: DatabaseCheckMode,
) -> Report {
    let selection = select_instance_config(
        resolution,
        witnesses.explicit,
        witnesses.running,
        witnesses.installed,
    );
    let config_check = check_config(&selection);
    let service_check = check_service();
    let Ok(resolved) = selection.resolution else {
        return Report::new(unconfigured_checks(
            config_check,
            service_check,
            database_override,
            database_mode,
        ));
    };

    let mut cfg = resolved.config;
    if let Some(path) = database_override {
        cfg.database.path = path.to_owned();
    }
    let mut checks = vec![config_check];
    checks.extend(check_database_and_integrity(
        &cfg.database.path,
        database_mode,
    ));
    // Repaired just now, or never damaged: the next backup needn't wait.
    if matches!(database_mode, DatabaseCheckMode::Repair)
        && checks
            .iter()
            .any(|check| check.name == "integrity" && check.status == Status::Pass)
    {
        crate::backup::forget_refusal(&cfg);
    }
    checks.extend(check_project_access(&cfg.database.path));
    checks.extend(
        cfg.server
            .removed_setting_warnings()
            .map(|warning| Check::new("removed_setting", Status::Warn, warning)),
    );
    checks.extend(check_backups(&cfg));
    checks.push(service_check);
    checks.extend(client_configs::check(&cfg));
    checks.extend(check_remote(&cfg, key).await);
    Report::new(checks)
}

/// The report doctor produces when configuration selection failed. The failure
/// itself is retained, an explicit `--db` target is still inspected because it
/// was named on the command line rather than read from the file we could not
/// load, the config-independent service check still runs, and everything that
/// reads the configuration is skipped with the reason spelled out.
fn unconfigured_checks(
    config_check: Check,
    service_check: Check,
    database_override: Option<&Path>,
    database_mode: DatabaseCheckMode,
) -> Vec<Check> {
    let database = match database_override {
        Some(path) => check_database_and_integrity(path, database_mode),
        None => vec![Check::new(
            "database",
            Status::Skipped,
            format!("{CONFIG_UNRESOLVED} (pass --db PATH to inspect one anyway)"),
        )],
    };
    // Reads only the named database, so it runs whenever that was inspected.
    let project_access = match database_override {
        Some(path) if database[0].status != Status::Fail => check_project_access(path),
        _ => None,
    };
    let mut checks = vec![config_check];
    checks.extend(database);
    checks.extend(project_access);
    checks.extend([
        Check::new("backups", Status::Skipped, CONFIG_UNRESOLVED),
        // Reads no configured value — it inspects the machine's installed
        // service — so the fail-closed policy does not hold it back; same
        // slot as in the configured report.
        service_check,
        Check::new("server", Status::Skipped, CONFIG_UNRESOLVED),
        Check::new("oauth_discovery", Status::Skipped, CONFIG_UNRESOLVED),
        Check::new("mcp", Status::Skipped, CONFIG_UNRESOLVED),
    ]);
    checks
}

/// Run checks that depend on the configured server or its credentials.
async fn check_remote(cfg: &Config, key: Option<&str>) -> Vec<Check> {
    if cfg
        .server
        .public_url
        .as_deref()
        .is_some_and(super::connect::is_path_token_url)
    {
        return vec![Check::new(
            "public_url",
            Status::Fail,
            super::connect::PATH_TOKEN_GUIDANCE,
        )];
    }
    let base = connect_base(cfg);
    let credential_base = cfg.server.public_url.as_deref().unwrap_or(&base);
    let mut checks = Vec::new();

    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
    else {
        checks.push(Check::new(
            "server",
            Status::Warn,
            "could not build HTTP client — skipped",
        ));
        checks.extend(skipped_local_checks("skipped"));
        return checks;
    };

    checks.extend(check_local_remote(&client, &base, key, credential_base).await);

    if let Some(url) = cfg.server.public_url.as_deref() {
        checks.push(check_public_url(&client, url).await);
    }

    checks
}

#[cfg(test)]
mod removed_mcp_url_tests {
    use super::*;

    #[tokio::test]
    async fn doctor_rejects_path_credentials_before_remote_probes() {
        let mut cfg = Config::default();
        cfg.server.public_url = Some("https://example.test/mcp/DO_NOT_PRINT".into());
        let checks = check_remote(&cfg, Some("header-secret")).await;
        assert_eq!(checks.len(), 1);
        assert_eq!(checks[0].status, Status::Fail);
        assert_eq!(checks[0].name, "public_url");
        assert!(checks[0].detail.contains("Authorization"));
        assert!(!checks[0].detail.contains("DO_NOT_PRINT"));
    }
}

/// Run the server checks sharing the local configured endpoint.
async fn check_local_remote(
    client: &reqwest::Client,
    base: &str,
    explicit_key: Option<&str>,
    credential_base: &str,
) -> Vec<Check> {
    let probe = http_server_reachable(client, base).await;
    let mut checks = vec![server_check_result(&probe)];
    match probe {
        ServerProbe::Reachable(_) => {
            checks.extend(check_reachable_remote(client, base, explicit_key, credential_base).await)
        }
        ServerProbe::Unreachable => {
            checks.extend(skipped_local_checks("server not reachable — skipped"));
        }
    }
    checks
}

async fn check_reachable_remote(
    client: &reqwest::Client,
    base: &str,
    explicit_key: Option<&str>,
    credential_base: &str,
) -> Vec<Check> {
    let mut checks = vec![check_oauth_discovery(client, base).await];
    let mut withheld = false;
    let (key, key_source) = match explicit_key {
        Some(key) => (Some(key.to_owned()), None),
        None => match crate::cli::credentials::load_with_source(credential_base) {
            // A stored credential is issued for `credential_base`; present it
            // only to an endpoint it may travel to. A mismatch yields no token,
            // so the check runs unauthenticated rather than leaking the token.
            Ok(Some((credential, source))) => match credential.for_endpoint(base) {
                Some(token) => (Some(token.to_owned()), Some(source)),
                None => {
                    withheld = true;
                    (None, None)
                }
            },
            Ok(None) => (None, None),
            Err(error) => {
                checks.push(Check::new(
                    "credentials",
                    Status::Fail,
                    format!("failed to read stored credentials: {error}"),
                ));
                (None, None)
            }
        },
    };
    let mut mcp = check_mcp(client, base, key.as_deref()).await;
    if let Some(source) = key_source {
        mcp.detail = format!("{} (using {})", mcp.detail, source.label());
    }
    if withheld {
        mcp.detail = withheld_credential_note(&mcp.detail, credential_base, base);
    }
    checks.push(mcp);
    checks
}

/// Say why a stored key was not used, so a withheld credential does not read
/// like a missing one.
fn withheld_credential_note(detail: &str, credential_base: &str, base: &str) -> String {
    format!(
        "{detail} (stored key for {credential_base} not sent to {base}: a stored key \
         only goes to its own origin or a loopback address; pass --key to use one)"
    )
}

fn skipped_local_checks(detail: &str) -> [Check; 2] {
    [
        Check::new("oauth_discovery", Status::Skipped, detail),
        Check::new("mcp", Status::Skipped, detail),
    ]
}

// ── Check 1: config ──────────────────────────────────────────────────────

/// Report the configuration selection this run made: which file, and how it
/// was found. Doctor keeps running after a configuration error so it can
/// report other independent checks, but it never hides the failed selection
/// behind defaults.
fn check_config(selection: &ConfigSelection) -> Check {
    let ConfigSelection {
        resolution,
        provenance,
        superseded,
        divergent,
    } = selection;
    match resolution {
        Err(error) => {
            // A witness-named config that is gone is a named, actionable
            // failure ("the service points at X, which does not exist"),
            // not the CLI-flavoured "--config path ... does not exist".
            let detail = match (provenance, error) {
                (Some(label), crate::config::ConfigError::MissingExplicit { path }) => {
                    // Advice follows the witness: a live process pointing at
                    // a vanished file needs the file back (or a restart
                    // against one that exists); a stale definition is what a
                    // reinstall rewrites.
                    let advice = if *label == RUNNING_PROCESS_LABEL {
                        "restore the file, or restart the server against one that exists"
                    } else {
                        "reinstall with `lific service install`, restore the file, \
                         or remove the service with `lific service uninstall`"
                    };
                    format!(
                        "{label} names {}, which does not exist — {advice}",
                        path.display()
                    )
                }
                _ => error.to_string(),
            };
            let detail = match superseded {
                Some(original) => format!("{detail}; candidate search had failed with: {original}"),
                None => detail,
            };
            Check::new("config", Status::Fail, detail)
        }
        Ok(resolved) if resolved.source == crate::config::ConfigSource::BuiltInDefault => {
            Check::new(
                "config",
                Status::Warn,
                "no lific.toml found — using built-in defaults (run `lific init`)",
            )
        }
        Ok(resolved) => {
            let path = resolved
                .path
                .as_deref()
                .expect("non-default config resolution must have a path");
            let mut detail = format!(
                "using {} ({})",
                path.display(),
                provenance.unwrap_or_else(|| resolved.source.label()),
            );
            if let Some(original) = superseded {
                detail.push_str(&format!("; candidate search had failed with: {original}"));
            }
            // Witnesses that disagree with the selected config surface here
            // rather than overruling it: the divergence is the fact worth
            // knowing (a stale service definition is its own problem). A
            // broken candidate the witness replaced warns too: every command
            // run without --config from here still resolves to that file.
            let status = if divergent.is_empty() && superseded.is_none() {
                Status::Pass
            } else {
                Status::Warn
            };
            for (label, other) in divergent {
                detail.push_str(&format!("; note: {label} points at {}", other.display()));
            }
            Check::new("config", status, detail)
        }
    }
}

// ── Check 2: database ────────────────────────────────────────────────────

#[derive(Clone, Copy)]
enum DatabaseCheckMode {
    ReadOnly,
    Repair,
}

#[cfg(test)]
fn check_database(cfg: &Config, mode: DatabaseCheckMode) -> Check {
    check_database_at(&cfg.database.path, mode)
}

/// The `database` check, then `integrity` when there is a database to check.
fn check_database_and_integrity(path: &Path, mode: DatabaseCheckMode) -> Vec<Check> {
    // A search index is repaired before migrations run, because one that writes
    // issues or pages would fail on it. A damaged database isn't migrated.
    let integrity = integrity::check(path, mode);
    let mode = match &integrity {
        Some(check) if check.status == Status::Fail => DatabaseCheckMode::ReadOnly,
        _ => mode,
    };
    let mut checks = vec![check_database_at(path, mode)];
    checks.extend(integrity);
    checks
}

fn check_database_at(path: &Path, mode: DatabaseCheckMode) -> Check {
    if !path.exists() {
        // Missing is fine if init could create it; the deciding factor is
        // whether the parent directory is writable.
        let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
        let parent_writable = match parent {
            Some(p) => dir_is_writable(p),
            None => dir_is_writable(Path::new(".")),
        };
        return if parent_writable {
            Check::new(
                "database",
                Status::Warn,
                format!(
                    "{} does not exist yet; run `lific init` to create it",
                    path.display()
                ),
            )
        } else {
            Check::new(
                "database",
                Status::Fail,
                format!(
                    "{} missing and its parent directory is not writable",
                    path.display()
                ),
            )
        };
    }

    match mode {
        DatabaseCheckMode::ReadOnly => check_database_read_only(path),
        DatabaseCheckMode::Repair => check_database_with_repair(path),
    }
}

fn check_database_read_only(path: &Path) -> Check {
    // Doctor must not run migrations or change schema or application data,
    // because those operations mutate the instance being diagnosed.
    describe_inspection(path, inspect_database(path))
}

fn describe_inspection(path: &Path, result: anyhow::Result<Inspection>) -> Check {
    match result {
        Ok(Inspection::Lific { version }) => Check::new(
            "database",
            Status::Pass,
            format!(
                "{} opens read-only (schema v{version}); no migrations run",
                path.display()
            ),
        ),
        Ok(Inspection::NotLific) => Check::new(
            "database",
            Status::Fail,
            format!("{} is not a Lific database", path.display()),
        ),
        // A lock held by another process says nothing about the database's
        // health, so this is inconclusive rather than a failure.
        Ok(Inspection::Busy(reason)) => Check::new(
            "database",
            Status::Warn,
            format!(
                "{} is locked by another process, so its schema could not be read ({reason})",
                path.display()
            ),
        ),
        Err(e) => Check::new(
            "database",
            Status::Fail,
            format!("{} failed to inspect read-only: {e}", path.display()),
        ),
    }
}

fn check_database_with_repair(path: &Path) -> Check {
    match crate::db::open(path) {
        Ok(pool) => match pool
            .read()
            .ok()
            .and_then(|connection| schema_version(&connection).ok())
        {
            Some(version) => Check::new(
                "database",
                Status::Pass,
                format!(
                    "{} opens; migrations applied (schema v{version})",
                    path.display()
                ),
            ),
            None => Check::new(
                "database",
                Status::Pass,
                format!("{} opens; migrations applied", path.display()),
            ),
        },
        Err(error) => Check::new(
            "database",
            Status::Fail,
            format!("{} failed to open: {error}", path.display()),
        ),
    }
}

fn schema_version(connection: &rusqlite::Connection) -> rusqlite::Result<i64> {
    connection.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM _migrations",
        [],
        |row| row.get::<_, i64>(0),
    )
}

/// What read-only inspection learned about a database file.
#[derive(Debug)]
enum Inspection {
    /// A Lific database at the given schema version.
    Lific { version: i64 },
    /// The file opened as a database, but carries no `_migrations` table.
    NotLific,
    /// Another process holds a conflicting lock, so the answer is unknown.
    Busy(String),
}

/// Inspect the migration marker without running migrations and without
/// changing schema or application data.
///
/// The connection is opened `SQLITE_OPEN_READ_ONLY`, so SQLite refuses any
/// write to the database itself. SQLite's own bookkeeping is still permitted:
/// reading a WAL database requires the `-shm` index, and permitting it is what
/// lets doctor observe rows that have not been checkpointed into the main file
/// yet. Both facts are read inside one deferred transaction, so a concurrent
/// writer cannot make the table probe and the version read disagree.
fn inspect_database(path: &Path) -> anyhow::Result<Inspection> {
    inspect_database_with_timeout(path, DATABASE_BUSY_TIMEOUT)
}

fn inspect_database_with_timeout(path: &Path, timeout: Duration) -> anyhow::Result<Inspection> {
    let result = open_inspection_connection(path, timeout)
        .and_then(|mut connection| inspect_connection(&mut connection));
    Ok(classify_inspection(result)?)
}

fn open_inspection_connection(
    path: &Path,
    timeout: Duration,
) -> rusqlite::Result<rusqlite::Connection> {
    let connection = open_read_only_database(path)?;
    // Bounded, so a busy instance makes doctor inconclusive rather than slow.
    connection.busy_timeout(timeout)?;
    Ok(connection)
}

/// Turn a lock conflict into an inconclusive result; every other error stays an
/// error, because it means the file could not be read at all.
fn classify_inspection(result: rusqlite::Result<Inspection>) -> rusqlite::Result<Inspection> {
    match result {
        Err(error) if is_busy(&error) => Ok(Inspection::Busy(error.to_string())),
        other => other,
    }
}

fn is_busy(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(rusqlite::ErrorCode::DatabaseBusy) | Some(rusqlite::ErrorCode::DatabaseLocked)
    )
}

fn inspect_connection(connection: &mut rusqlite::Connection) -> rusqlite::Result<Inspection> {
    use rusqlite::OptionalExtension;

    let transaction =
        connection.transaction_with_behavior(rusqlite::TransactionBehavior::Deferred)?;
    let migration_table: Option<String> = transaction
        .query_row(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name = '_migrations'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    if migration_table.is_none() {
        return Ok(Inspection::NotLific);
    }
    schema_version(&transaction).map(|version| Inspection::Lific { version })
}

fn open_read_only_database(path: &Path) -> rusqlite::Result<rusqlite::Connection> {
    rusqlite::Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
}

/// Best-effort writability probe: try to create (and remove) a temp file in the
/// directory. Returns false if the dir doesn't exist or the write is refused.
fn dir_is_writable(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let probe = dir.join(format!(".lific-doctor-write-{}", std::process::id()));
    match std::fs::File::create(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

// ── Project access after the 3.0 upgrade ─────────────────────────────────

/// LIF-518: who could reach a project before roles were enforced everywhere
/// and still holds no role in it. Omitted when the database can't be read or
/// never went through that upgrade (a fresh install records nothing).
fn check_project_access(path: &Path) -> Option<Check> {
    let conn = open_inspection_connection(path, DATABASE_BUSY_TIMEOUT).ok()?;
    let recorded: i64 = conn
        .query_row("SELECT COUNT(*) FROM authz_upgrade_losses", [], |row| {
            row.get(0)
        })
        .ok()?;
    if recorded == 0 {
        return None;
    }
    let losses = crate::db::queries::access_losses::unresolved(&conn).ok()?;
    Some(project_access_check(&losses))
}

fn project_access_check(losses: &[crate::db::queries::access_losses::AccessLoss]) -> Check {
    if losses.is_empty() {
        return Check::new(
            "project_access",
            Status::Pass,
            "everyone left without a role by the 3.0 upgrade has a role again or is gone",
        );
    }
    let lines = crate::db::queries::access_losses::summarize(losses);
    Check::new(
        "project_access",
        Status::Warn,
        format!(
            "{} user{} could reach projects before 3.0 and hold no role in them now. Restore \
             anyone who needs access with `lific member add --project <PROJECT> --user <name> \
             --role maintainer`. Still left out:",
            lines.len(),
            plural(lines.len()),
        ),
    )
    .with_entries(lines)
}

// ── Check 3: backups ─────────────────────────────────────────────────────

/// Returns `None` when backups are disabled (the check is omitted entirely).
fn check_backups(cfg: &Config) -> Option<Check> {
    if !cfg.backup.enabled {
        return None;
    }
    let dir = cfg.backup_dir();
    if !dir.is_dir() {
        // The server creates the dir on first backup, so a missing dir is only
        // a warning — unless we can't even reach the intended location's parent.
        return Some(Check::new(
            "backups",
            Status::Warn,
            format!(
                "backup dir {} does not exist yet — created on first backup",
                dir.display()
            ),
        ));
    }
    if !dir_is_writable(&dir) {
        return Some(Check::new(
            "backups",
            Status::Fail,
            format!("backup dir {} exists but is not writable", dir.display()),
        ));
    }

    let newest = newest_backup_age_minutes(&dir);
    if let Some((age, reason)) = crate::backup::last_refusal(cfg) {
        let kept = match newest {
            Some(age_min) => format!("The newest backup is {age_min}m old and is kept."),
            None => "There is no older backup.".to_string(),
        };
        return Some(Check::new(
            "backups",
            Status::Fail,
            format!(
                "backups have stopped: {}m ago, {reason}. {kept}",
                age.as_secs() / 60
            ),
        ));
    }

    match newest {
        Some(age_min) => {
            let interval = cfg.backup.interval_minutes;
            // A backup older than ~2 intervals suggests the backup task isn't
            // running; flag it. Otherwise it's healthy.
            if interval > 0 && age_min > interval.saturating_mul(2) {
                Some(Check::new(
                    "backups",
                    Status::Warn,
                    format!(
                        "most recent backup is {age_min}m old (interval {interval}m) — task may be stopped"
                    ),
                ))
            } else {
                Some(Check::new(
                    "backups",
                    Status::Pass,
                    format!("most recent backup {age_min}m old (interval {interval}m)"),
                ))
            }
        }
        None => Some(Check::new(
            "backups",
            Status::Warn,
            format!("{} is writable but has no backups yet", dir.display()),
        )),
    }
}

/// Age in minutes of the most recent backup artifact in the backup dir, or
/// `None` if there are none.
///
/// LIF-266: backups are now single `lific_*.tar.gz` archives. Legacy bare
/// `lific_*.db` snapshots from the pre-archive scheme are still counted so a
/// mixed backup dir mid-migration reports freshness correctly. Other files
/// (e.g. the legacy mirrored `attachments/` dir) are ignored.
fn newest_backup_age_minutes(dir: &Path) -> Option<u64> {
    let mut newest: Option<std::time::SystemTime> = None;
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let is_backup_artifact = name.ends_with(".tar.gz") || name.ends_with(".db");
        if !is_backup_artifact {
            continue;
        }
        if let Ok(meta) = entry.metadata()
            && meta.is_file()
            && let Ok(modified) = meta.modified()
        {
            newest = Some(match newest {
                Some(cur) if cur >= modified => cur,
                _ => modified,
            });
        }
    }
    let newest = newest?;
    let elapsed = std::time::SystemTime::now()
        .duration_since(newest)
        .unwrap_or_default();
    Some(elapsed.as_secs() / 60)
}

// ── Check 4: background service ────────────────────────────────────────

/// Inspect the background service installed by `lific init` (`lific service
/// status|restart|stop|uninstall` manages it). The check reads no configured
/// value — the installed service belongs to the machine, not to whichever
/// config file this run resolved — so it stays out even when configuration
/// selection failed.
fn check_service() -> Check {
    let observation = match service::detect() {
        None => ServiceObservation::NoManager,
        Some(mgr) => ServiceObservation::State(mgr, service::status(mgr)),
    };
    service_check_outcome(observation)
}

/// What [`check_service`] observed about this machine's background service.
/// One variant per state the platform can actually be in: with the old
/// two-argument shape, "manager present but no state" was representable and
/// needed a dead defensive branch.
enum ServiceObservation {
    /// The platform has no service manager at all.
    NoManager,
    /// A manager exists; this is what probing its state returned. The
    /// manager rides along because the not-running advice names its log
    /// location.
    State(Manager, Result<StatusReport, String>),
}

/// Map service observations onto doctor's statuses. The judgement runs on
/// whatever [`check_service`] fetched so tests can construct the same
/// observations without touching systemctl or the registry.
fn service_check_outcome(observation: ServiceObservation) -> Check {
    let (mgr, report) = match observation {
        ServiceObservation::NoManager => {
            // The platform has no service manager: the same machine state
            // `lific init` and `lific service` report, so they share one
            // statement rather than doctor phrasing its own.
            return Check::new(
                "service",
                Status::Skipped,
                service::missing_manager_message(),
            );
        }
        ServiceObservation::State(_, Err(e)) => {
            return Check::new(
                "service",
                Status::Warn,
                format!("could not read the service's state: {e}"),
            );
        }
        ServiceObservation::State(mgr, Ok(report)) => (mgr, report),
    };
    if !report.installed {
        // Informational: doctor inspects the *per-user* service, and its
        // absence says nothing about the instance. Something else may own the
        // server — a system-level unit, a container, another supervisor — and
        // the `server` check reports whether anything answers, so a warn here
        // was false for a healthy instance and pressed toward a second copy.
        return Check::new(
            "service",
            Status::Skipped,
            "no per-user service installed — `lific service install` starts one at login, \
             or the server keeps running while you keep it started",
        );
    }
    if !report.active {
        return Check::new(
            "service",
            Status::Warn,
            format!(
                "installed but not running — start with `lific service restart` \
                 (logs: {}), or remove it with `lific service uninstall`",
                service::logs_hint(mgr)
            ),
        );
    }
    Check::new(
        "service",
        Status::Pass,
        format!(
            "installed and running — {} ({})",
            report.manager, report.definition
        ),
    )
}

// ── Check 5: server reachability ─────────────────────────────────────────

/// Result of probing the server's health endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ServerProbe {
    Reachable(reqwest::StatusCode),
    Unreachable,
}

/// Probe `GET {base}/api/health`. Kept separate from the `Check` so the
/// follow-on HTTP checks can gate on `reachable` without re-parsing a detail
/// string.
async fn http_server_reachable(client: &reqwest::Client, base: &str) -> ServerProbe {
    let url = format!("{}/api/health", base.trim_end_matches('/'));
    match client.get(&url).send().await {
        Ok(response) => ServerProbe::Reachable(response.status()),
        Err(_) => ServerProbe::Unreachable,
    }
}

fn server_check_result(probe: &ServerProbe) -> Check {
    match probe {
        ServerProbe::Reachable(status) if status.is_success() => Check::new(
            "server",
            Status::Pass,
            format!(
                "reachable (health {}); this binary is lific {}",
                status.as_u16(),
                env!("CARGO_PKG_VERSION")
            ),
        ),
        ServerProbe::Reachable(status) => Check::new(
            "server",
            Status::Warn,
            format!(
                "reachable, but health returned HTTP {}; server checks will continue",
                status.as_u16()
            ),
        ),
        ServerProbe::Unreachable => Check::new(
            "server",
            Status::Warn,
            "not running (start it with `lific start`) — server checks skipped",
        ),
    }
}

// ── Check 6: OAuth discovery ──────────────────────────────────────────────

/// `GET {base}/.well-known/oauth-protected-resource/mcp` → 200 + JSON with a
/// `resource` field.
async fn check_oauth_discovery(client: &reqwest::Client, base: &str) -> Check {
    let url = format!(
        "{}/.well-known/oauth-protected-resource/mcp",
        base.trim_end_matches('/')
    );
    let response = match client.get(&url).send().await {
        Ok(response) => response,
        Err(error) => {
            return Check::new(
                "oauth_discovery",
                Status::Fail,
                format!("request failed: {error}"),
            );
        }
    };
    let status = response.status();
    if !status.is_success() {
        return Check::new(
            "oauth_discovery",
            Status::Fail,
            format!("discovery endpoint returned HTTP {}", status.as_u16()),
        );
    }
    match response.json::<serde_json::Value>().await {
        Ok(body) => check_oauth_discovery_body(body),
        Err(error) => Check::new(
            "oauth_discovery",
            Status::Fail,
            format!("200 but body was not JSON: {error}"),
        ),
    }
}

fn check_oauth_discovery_body(body: serde_json::Value) -> Check {
    match body.get("resource").and_then(serde_json::Value::as_str) {
        Some(resource) => Check::new(
            "oauth_discovery",
            Status::Pass,
            format!("advertised, resource = {resource}"),
        ),
        None => Check::new(
            "oauth_discovery",
            Status::Fail,
            "200 but JSON is missing the `resource` field",
        ),
    }
}

// ── Check 7: MCP round-trip ───────────────────────────────────────────────

/// The JSON-RPC `initialize` request body. Protocol version pinned to the one
/// the server supports (`V_2025_03_26`).
fn initialize_body() -> serde_json::Value {
    serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": { "name": "lific-doctor", "version": env!("CARGO_PKG_VERSION") }
        }
    })
}

/// `POST {base}/mcp` an `initialize`. Without a key we expect a 401 carrying a
/// `WWW-Authenticate` header (auth enforced, discovery advertised). With a key
/// we expect a 200 whose JSON-RPC result contains `serverInfo`.
async fn check_mcp(client: &reqwest::Client, base: &str, key: Option<&str>) -> Check {
    let response = match send_mcp_initialize(client, base, key).await {
        Ok(response) => response,
        Err(error) => {
            return Check::new("mcp", Status::Fail, format!("request failed: {error}"));
        }
    };

    match key {
        None => check_mcp_auth_response(&response),
        Some(_) => check_mcp_authorized_response(response).await,
    }
}

async fn send_mcp_initialize(
    client: &reqwest::Client,
    base: &str,
    key: Option<&str>,
) -> Result<reqwest::Response, reqwest::Error> {
    let url = format!("{}/mcp", base.trim_end_matches('/'));
    let mut req = client
        .post(&url)
        .header("Accept", "application/json, text/event-stream")
        .header("Content-Type", "application/json")
        .json(&initialize_body());
    if let Some(k) = key {
        req = req.bearer_auth(k);
    }
    req.send().await
}

fn check_mcp_auth_response(response: &reqwest::Response) -> Check {
    let status = response.status();
    let has_www_auth = response
        .headers()
        .contains_key(reqwest::header::WWW_AUTHENTICATE);

    // No key: the correct, healthy behavior is a 401 that advertises where to
    // discover auth.
    if status == reqwest::StatusCode::UNAUTHORIZED && has_www_auth {
        Check::new(
            "mcp",
            Status::Pass,
            "auth enforced (401 + WWW-Authenticate); discovery advertised",
        )
    } else if status == reqwest::StatusCode::UNAUTHORIZED {
        Check::new(
            "mcp",
            Status::Warn,
            "401 but no WWW-Authenticate header — discovery not advertised",
        )
    } else {
        Check::new(
            "mcp",
            Status::Fail,
            format!(
                "expected 401 without a key, got HTTP {} (auth may be disabled)",
                status.as_u16()
            ),
        )
    }
}

async fn check_mcp_authorized_response(response: reqwest::Response) -> Check {
    let status = response.status();
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Check::new(
            "mcp",
            Status::Fail,
            "provided key was rejected (401) — wrong or revoked key",
        );
    }
    if !status.is_success() {
        return Check::new(
            "mcp",
            Status::Fail,
            format!("initialize returned HTTP {}", status.as_u16()),
        );
    }

    // json_response mode: the body is a plain JSON-RPC envelope.
    match response.json::<serde_json::Value>().await {
        Ok(body) => check_mcp_json_response(body),
        Err(error) => Check::new(
            "mcp",
            Status::Fail,
            format!("200 but body was not JSON: {error}"),
        ),
    }
}

fn check_mcp_json_response(body: serde_json::Value) -> Check {
    if body
        .get("result")
        .and_then(|result| result.get("serverInfo"))
        .is_some()
    {
        let name = body
            .pointer("/result/serverInfo/name")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("lific");
        Check::new(
            "mcp",
            Status::Pass,
            format!("authorized initialize succeeded (serverInfo: {name})"),
        )
    } else if let Some(error) = body.get("error") {
        Check::new(
            "mcp",
            Status::Fail,
            format!("initialize returned a JSON-RPC error: {error}"),
        )
    } else {
        Check::new("mcp", Status::Fail, "200 but result had no serverInfo")
    }
}

// ── Check 8: public_url ───────────────────────────────────────────────────

async fn check_public_url(client: &reqwest::Client, public_url: &str) -> Check {
    let url = format!(
        "{}/.well-known/oauth-protected-resource/mcp",
        public_url.trim_end_matches('/')
    );
    match client.get(&url).send().await {
        Ok(resp) if resp.status().is_success() => Check::new(
            "public_url",
            Status::Pass,
            format!("{public_url} reachable (discovery 200)"),
        ),
        Ok(resp) => Check::new(
            "public_url",
            Status::Warn,
            format!(
                "{public_url} returned HTTP {} — may be firewalled/misconfigured from here",
                resp.status().as_u16()
            ),
        ),
        Err(_) => Check::new(
            "public_url",
            Status::Warn,
            format!("{public_url} unreachable from this vantage (may be firewalled)"),
        ),
    }
}

// ── Output ───────────────────────────────────────────────────────────────

fn print_report(report: &Report, json: bool) {
    if json {
        // Machine output: stable shape for agents/scripts.
        match serde_json::to_string_pretty(report) {
            Ok(s) => println!("{s}"),
            Err(e) => println!("{{\"error\":\"failed to serialize report: {e}\"}}"),
        }
        return;
    }

    use crate::cli::ui;
    ui::intro("lific doctor");
    let name_width = report
        .checks
        .iter()
        .map(|c| c.name.len())
        .max()
        .unwrap_or(0);

    for c in &report.checks {
        let line = format!(
            "{:<width$}  {}",
            c.name,
            c.text_detail(),
            width = name_width
        );
        match c.status {
            Status::Pass => ui::step(line),
            Status::Warn => ui::warn(line),
            Status::Fail => ui::error(line),
            Status::Skipped => ui::skipped(line),
        }
    }
    if report.ok {
        ui::outro(report.summary());
    } else {
        ui::outro_cancel(report.summary());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::{prop_assert, prop_assert_eq};
    use rusqlite::OptionalExtension;

    fn check(name: &str, status: Status) -> Check {
        Check::new(name, status, "")
    }

    // ── Report / exit-logic ──────────────────────────────────────────────

    #[test]
    fn report_ok_when_no_fail() {
        let r = Report::new(vec![
            check("a", Status::Pass),
            check("b", Status::Warn),
            check("c", Status::Skipped),
        ]);
        assert!(r.ok);
        assert_eq!(r.fail_count(), 0);
    }

    #[test]
    fn report_not_ok_with_any_fail() {
        let r = Report::new(vec![check("a", Status::Pass), check("b", Status::Fail)]);
        assert!(!r.ok);
        assert_eq!(r.fail_count(), 1);
    }

    #[test]
    fn warn_and_skip_never_fail_the_run() {
        let r = Report::new(vec![
            check("a", Status::Warn),
            check("b", Status::Skipped),
            check("c", Status::Warn),
        ]);
        assert!(r.ok);
        assert_eq!(r.fail_count(), 0);
    }

    proptest::proptest! {
        #[test]
        fn report_failure_state_matches_every_status_set(values in proptest::collection::vec(0u8..4, 0..64)) {
            let statuses = values.into_iter().map(|value| match value {
                0 => Status::Pass,
                1 => Status::Warn,
                2 => Status::Fail,
                _ => Status::Skipped,
            });
            let checks: Vec<_> = statuses
                .enumerate()
                .map(|(index, status)| Check::new(&index.to_string(), status, ""))
                .collect();
            let expected_failures = checks
                .iter()
                .filter(|check| check.status == Status::Fail)
                .count();

            let report = Report::new(checks);

            prop_assert_eq!(report.fail_count(), expected_failures);
            prop_assert_eq!(report.ok, expected_failures == 0);
        }
    }

    // ── Summary text ─────────────────────────────────────────────────────

    #[test]
    fn summary_counts_and_pluralizes() {
        let r = Report::new(vec![
            check("a", Status::Pass),
            check("b", Status::Pass),
            check("c", Status::Warn),
            check("d", Status::Skipped),
        ]);
        assert_eq!(r.summary(), "2 passed, 1 warning, 1 skipped");
    }

    #[test]
    fn summary_plural_warnings_and_fails() {
        let r = Report::new(vec![
            check("a", Status::Pass),
            check("b", Status::Warn),
            check("c", Status::Warn),
            check("d", Status::Fail),
        ]);
        assert_eq!(r.summary(), "1 passed, 2 warnings, 1 failed");
    }

    #[test]
    fn summary_all_pass() {
        let r = Report::new(vec![check("a", Status::Pass), check("b", Status::Pass)]);
        assert_eq!(r.summary(), "2 passed");
    }

    // ── JSON shape ───────────────────────────────────────────────────────

    #[test]
    fn json_shape_matches_spec() {
        let r = Report::new(vec![
            Check::new("config", Status::Pass, "using ./lific.toml"),
            Check::new("server", Status::Warn, "not running"),
            Check::new("mcp", Status::Skipped, "skipped"),
        ]);
        let v: serde_json::Value = serde_json::to_value(&r).unwrap();
        assert_eq!(v["ok"], serde_json::json!(true));
        let checks = v["checks"].as_array().unwrap();
        assert_eq!(checks.len(), 3);
        assert_eq!(checks[0]["name"], "config");
        assert_eq!(checks[0]["status"], "pass");
        assert_eq!(checks[0]["detail"], "using ./lific.toml");
        assert_eq!(checks[1]["status"], "warn");
        assert_eq!(checks[2]["status"], "skipped");
    }

    #[test]
    fn json_ok_false_when_failing() {
        let r = Report::new(vec![Check::new("database", Status::Fail, "boom")]);
        let v: serde_json::Value = serde_json::to_value(&r).unwrap();
        assert_eq!(v["ok"], serde_json::json!(false));
        assert_eq!(v["checks"][0]["status"], "fail");
    }

    // ── connect_host ─────────────────────────────────────────────────────

    #[test]
    fn connect_host_rewrites_bind_all() {
        assert_eq!(connect_host("0.0.0.0"), "127.0.0.1");
        assert_eq!(connect_host("::"), "127.0.0.1");
        assert_eq!(connect_host("[::]"), "127.0.0.1");
        assert_eq!(connect_host("127.0.0.1"), "127.0.0.1");
        assert_eq!(connect_host("example.com"), "example.com");
    }

    #[test]
    fn connect_base_brackets_ipv6_literal_hosts() {
        let mut cfg = Config::default();
        cfg.server.host = "::1".into();
        cfg.server.port = 7777;
        assert_eq!(connect_base(&cfg), "http://[::1]:7777");

        cfg.server.host = "fd00::5".into();
        assert_eq!(connect_base(&cfg), "http://[fd00::5]:7777");
    }

    #[test]
    fn a_withheld_credential_is_named_with_both_origins() {
        let note = withheld_credential_note(
            "auth enforced",
            "https://lific.example.com",
            "http://tracker.example:3456",
        );
        assert!(note.starts_with("auth enforced"), "{note}");
        assert!(note.contains("https://lific.example.com"), "{note}");
        assert!(note.contains("http://tracker.example:3456"), "{note}");
        assert!(note.contains("--key"), "{note}");
    }

    #[test]
    fn connect_base_leaves_ipv4_and_hostnames_bare() {
        let mut cfg = Config::default();
        cfg.server.port = 3456;

        cfg.server.host = "127.0.0.1".into();
        assert_eq!(connect_base(&cfg), "http://127.0.0.1:3456");

        cfg.server.host = "tracker.example".into();
        assert_eq!(connect_base(&cfg), "http://tracker.example:3456");

        // Bind-all still rewrites to loopback before bracketing applies.
        cfg.server.host = "::".into();
        assert_eq!(connect_base(&cfg), "http://127.0.0.1:3456");
    }

    // ── config check (provenance + parse-error surfacing) ────────────────

    #[test]
    fn config_check_fails_on_unparseable_file() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("bad.toml");
        std::fs::write(&path, "{{{ not toml").unwrap();

        let resolution = Config::resolve(Some(&path));
        assert!(matches!(
            resolution,
            Err(crate::config::ConfigError::Parse { .. })
        ));
        let check = check_config(&ConfigSelection {
            resolution,
            provenance: None,
            superseded: None,
            divergent: Vec::new(),
        });

        assert_eq!(check.status, Status::Fail);
        assert!(
            check.detail.contains("bad.toml"),
            "detail: {}",
            check.detail
        );
    }

    #[test]
    fn config_check_warns_for_built_in_defaults() {
        let resolution = crate::config::ResolvedConfig {
            config: Config::default(),
            path: None,
            source: crate::config::ConfigSource::BuiltInDefault,
        };

        let check = check_config(&ConfigSelection {
            resolution: Ok(resolution),
            provenance: None,
            superseded: None,
            divergent: Vec::new(),
        });

        assert_eq!(check.status, Status::Warn);
        assert!(check.detail.contains("built-in defaults"));
    }

    proptest::proptest! {
        #[test]
        fn every_explicit_config_failure_is_reported_as_a_fail(
            name in "[a-zA-Z0-9_-]{1,24}"
        ) {
            let error = crate::config::ConfigError::MissingExplicit {
                path: std::path::PathBuf::from(format!("{name}.toml")),
            };

            let check = check_config(&ConfigSelection {
                resolution: Err(error),
                provenance: None,
                superseded: None,
                divergent: Vec::new(),
            });

            prop_assert_eq!(check.status, Status::Fail);
            prop_assert!(check.detail.contains("does not exist"));
        }
    }

    // ── database check ───────────────────────────────────────────────────

    #[test]
    fn database_check_warns_when_missing_but_parent_writable() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut cfg = Config::default();
        cfg.database.path = dir.join("nope.db");

        let c = check_database(&cfg, DatabaseCheckMode::ReadOnly);
        assert_eq!(c.status, Status::Warn, "detail: {}", c.detail);
        assert!(c.detail.contains("lific init"), "detail: {}", c.detail);
    }

    #[test]
    fn database_check_fails_when_parent_unwritable() {
        let mut cfg = Config::default();
        // A path under a directory that does not exist → parent not writable.
        cfg.database.path = std::path::PathBuf::from("/nonexistent-lific-doctor-xyz/deep/lific.db");
        let c = check_database(&cfg, DatabaseCheckMode::ReadOnly);
        assert_eq!(c.status, Status::Fail, "detail: {}", c.detail);
    }

    #[test]
    fn database_check_passes_on_real_db() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let db_path = dir.join("lific.db");
        // Create a real migrated DB.
        let _pool = crate::db::open(&db_path).unwrap();

        let mut cfg = Config::default();
        cfg.database.path = db_path;
        let c = check_database(&cfg, DatabaseCheckMode::ReadOnly);
        assert_eq!(c.status, Status::Pass, "detail: {}", c.detail);
        assert!(c.detail.contains("no migrations run"));
    }

    /// Seed `users` users who each lost access to one project, as migration
    /// 070 records it.
    fn seed_access_losses(db_path: &Path, users: usize) {
        let pool = crate::db::open(db_path).unwrap();
        let conn = pool.write().unwrap();
        conn.execute(
            "INSERT INTO projects (name, identifier) VALUES ('Api', 'API')",
            [],
        )
        .unwrap();
        for n in 0..users {
            conn.execute(
                "INSERT INTO users (username, email, password_hash, is_admin, is_bot)
                 VALUES (?1, ?1 || '@test.local', 'x', 0, 0)",
                [format!("user{n:02}")],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO authz_upgrade_losses (user_id, project_id)
             SELECT u.id, p.id FROM users u, projects p",
            [],
        )
        .unwrap();
    }

    #[test]
    fn project_access_json_lists_every_entry_and_text_shortens_them() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("lific.db");
        seed_access_losses(&db_path, TEXT_ENTRIES_SHOWN + 3);

        let check = check_project_access(&db_path).unwrap();
        let json = serde_json::to_value(Report::new(vec![check.clone()])).unwrap();
        let entries = json["checks"][0]["entries"].as_array().unwrap();
        assert_eq!(entries.len(), TEXT_ENTRIES_SHOWN + 3);
        assert_eq!(entries.last().unwrap(), "user12: API");
        assert!(!json.to_string().contains("more"), "{json}");

        let text = check.text_detail();
        assert!(text.contains("user09: API"), "{text}");
        assert!(!text.contains("user10: API"), "{text}");
        assert!(text.contains("and 3 more"), "{text}");
    }

    #[test]
    fn checks_without_entries_serialize_as_before() {
        let json = serde_json::to_value(check("database", Status::Pass)).unwrap();
        assert!(json.get("entries").is_none(), "{json}");
    }

    #[test]
    fn project_access_is_omitted_without_an_upgrade_record() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("lific.db");
        let _pool = crate::db::open(&db_path).unwrap();
        assert!(check_project_access(&db_path).is_none());
        assert!(check_project_access(&tmp.path().join("missing.db")).is_none());
    }

    #[test]
    fn project_access_names_who_is_still_left_out_until_restored() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("lific.db");
        let pool = crate::db::open(&db_path).unwrap();
        let project_id = {
            let conn = pool.write().unwrap();
            conn.execute_batch(
                "INSERT INTO users (username, email, password_hash, display_name, is_admin, is_bot)
                 VALUES ('bob', 'bob@test.local', 'x', 'Bob', 0, 0);
                 INSERT INTO projects (name, identifier) VALUES ('Api', 'API');
                 INSERT INTO authz_upgrade_losses (user_id, project_id)
                 SELECT u.id, p.id FROM users u, projects p;",
            )
            .unwrap();
            conn.query_row("SELECT id FROM projects", [], |r| r.get::<_, i64>(0))
                .unwrap()
        };

        let c = check_project_access(&db_path).expect("recorded losses are reported");
        assert_eq!(c.status, Status::Warn, "detail: {}", c.detail);
        assert_eq!(c.entries, vec!["bob: API".to_string()]);
        assert!(c.text_detail().contains("bob: API"), "{}", c.text_detail());
        assert!(
            c.detail.contains("lific member add"),
            "detail: {}",
            c.detail
        );

        {
            let conn = pool.write().unwrap();
            conn.execute(
                "INSERT INTO project_members (project_id, user_id, role)
                 SELECT ?1, id, 'viewer' FROM users WHERE username = 'bob'",
                [project_id],
            )
            .unwrap();
        }
        let c = check_project_access(&db_path).unwrap();
        assert_eq!(c.status, Status::Pass, "detail: {}", c.detail);
    }

    #[test]
    fn database_check_does_not_migrate_an_old_database() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("old.db");
        create_unrecognized_database(&db_path);

        let mut cfg = Config::default();
        cfg.database.path = db_path.clone();
        let c = check_database(&cfg, DatabaseCheckMode::ReadOnly);

        assert_eq!(c.status, Status::Fail, "an unrecognized database must fail");
        assert!(!has_migration_table(&db_path));
        assert_no_database_sidecars(&db_path);
    }

    proptest::proptest! {
        #[test]
        fn read_only_database_checks_never_repair_arbitrary_paths(
            name in "[a-zA-Z0-9 _#%é-]{1,24}"
        ) {
            let tmp = tempfile::tempdir().unwrap();
            // Keep generated paths valid on Windows and away from reserved
            // device names such as CON and NUL.
            let db_path = tmp.path().join(format!("db-{name}.db"));
            create_unrecognized_database(&db_path);

            let mut cfg = Config::default();
            cfg.database.path = db_path.clone();

            let check = check_database(&cfg, DatabaseCheckMode::ReadOnly);

            prop_assert_eq!(check.status, Status::Fail);
            prop_assert!(!has_migration_table(&db_path));
            assert_no_database_sidecars(&db_path);
        }
    }

    #[test]
    fn read_only_inspection_leaves_data_and_schema_untouched() {
        // The contract is logical, not byte-for-byte: SQLite may write its own
        // `-shm` bookkeeping to read a WAL database, but nothing the operator
        // stored may change.
        let tmp = tempfile::tempdir().unwrap();
        let database = tmp.path().join("active.db");
        let writer = rusqlite::Connection::open(&database).unwrap();
        writer.pragma_update(None, "journal_mode", "WAL").unwrap();
        writer
            .execute_batch(
                "CREATE TABLE _migrations (version INTEGER NOT NULL);
                 INSERT INTO _migrations VALUES (9);
                 CREATE TABLE issues (id TEXT PRIMARY KEY, title TEXT NOT NULL);
                 INSERT INTO issues VALUES ('LIF-1', 'stays put');",
            )
            .unwrap();
        let before = logical_contents(&writer);

        assert_version(inspect_database(&database).unwrap(), 9);

        assert_eq!(
            logical_contents(&writer),
            before,
            "read-only inspection must not change schema or application data"
        );
        assert_eq!(
            journal_mode(&writer),
            "wal",
            "read-only inspection must not change the journal mode"
        );
    }

    #[test]
    fn read_only_inspection_reads_an_uncheckpointed_wal() {
        let tmp = tempfile::tempdir().unwrap();
        let database = tmp.path().join("wal.db");
        let writer = rusqlite::Connection::open(&database).unwrap();
        writer.pragma_update(None, "journal_mode", "WAL").unwrap();
        writer
            .execute_batch(
                "CREATE TABLE _migrations (version INTEGER NOT NULL);
                 INSERT INTO _migrations VALUES (6);
                 PRAGMA wal_checkpoint(TRUNCATE);",
            )
            .unwrap();
        let wal = sidecar(&database, "-wal");
        assert_eq!(
            std::fs::metadata(&wal).unwrap().len(),
            0,
            "the truncating checkpoint must empty the WAL"
        );

        // v7 now lives only in the WAL, never in the main database file.
        writer
            .execute("UPDATE _migrations SET version = 7", [])
            .unwrap();
        assert!(std::fs::metadata(&wal).unwrap().len() > 0);

        assert_version(inspect_database(&database).unwrap(), 7);
    }

    #[test]
    fn read_only_inspection_reads_both_facts_from_one_snapshot() {
        let tmp = tempfile::tempdir().unwrap();
        let database = tmp.path().join("snapshot.db");
        let writer = rusqlite::Connection::open(&database).unwrap();
        writer.pragma_update(None, "journal_mode", "WAL").unwrap();
        writer
            .execute_batch(
                "CREATE TABLE _migrations (version INTEGER NOT NULL);
                 INSERT INTO _migrations VALUES (3);",
            )
            .unwrap();

        // Commit between the two production queries, after the table probe has
        // established the snapshot but before the version query is prepared.
        let mut reader = open_inspection_connection(&database, DATABASE_BUSY_TIMEOUT).unwrap();
        let mut updated = false;
        reader
            .authorizer(Some(move |context: rusqlite::hooks::AuthContext<'_>| {
                if !updated
                    && matches!(
                        context.action,
                        rusqlite::hooks::AuthAction::Read {
                            table_name: "_migrations",
                            ..
                        }
                    )
                {
                    writer
                        .execute_batch(
                            "UPDATE _migrations SET version = 4; PRAGMA wal_checkpoint(PASSIVE);",
                        )
                        .unwrap();
                    updated = true;
                }
                rusqlite::hooks::Authorization::Allow
            }))
            .unwrap();
        assert_version(inspect_connection(&mut reader).unwrap(), 3);
        drop(reader);

        // A later check, with its own transaction, sees the new version.
        assert_version(inspect_database(&database).unwrap(), 4);
    }

    #[test]
    fn a_locked_database_is_inconclusive_rather_than_a_failure() {
        let tmp = tempfile::tempdir().unwrap();
        let database = tmp.path().join("locked.db");
        let writer = rusqlite::Connection::open(&database).unwrap();
        writer
            .execute_batch(
                "CREATE TABLE _migrations (version INTEGER NOT NULL);
                 INSERT INTO _migrations VALUES (5);",
            )
            .unwrap();
        // Rollback-journal mode, where an exclusive lock shuts readers out
        // outright instead of letting them read an older snapshot.
        assert_eq!(journal_mode(&writer), "delete");
        writer
            .execute_batch("BEGIN EXCLUSIVE; UPDATE _migrations SET version = 6;")
            .unwrap();

        // A short timeout keeps the test fast; the production timeout only
        // decides how long to wait, not how the outcome is classified.
        let inspection =
            inspect_database_with_timeout(&database, Duration::from_millis(50)).unwrap();

        assert!(
            matches!(inspection, Inspection::Busy(_)),
            "a locked database must be reported busy, got {inspection:?}"
        );
        let check = describe_inspection(&database, Ok(inspection));
        assert_eq!(check.status, Status::Warn, "detail: {}", check.detail);
        assert!(
            check.detail.contains("locked by another process"),
            "detail: {}",
            check.detail
        );
        writer.execute_batch("ROLLBACK;").unwrap();
    }

    fn assert_version(inspection: Inspection, expected: i64) {
        match inspection {
            Inspection::Lific { version } => assert_eq!(version, expected),
            other => panic!("expected schema v{expected}, got {other:?}"),
        }
    }

    fn sidecar(path: &Path, suffix: &str) -> std::path::PathBuf {
        let mut sidecar = path.as_os_str().to_os_string();
        sidecar.push(suffix);
        sidecar.into()
    }

    fn journal_mode(connection: &rusqlite::Connection) -> String {
        connection
            .query_row("PRAGMA journal_mode", [], |row| row.get::<_, String>(0))
            .unwrap()
    }

    /// Everything an operator would care about: the schema, plus the rows of
    /// every user table in it.
    fn logical_contents(connection: &rusqlite::Connection) -> Vec<String> {
        let names: Vec<(String, String)> = connection
            .prepare("SELECT name, COALESCE(sql, '') FROM sqlite_master ORDER BY name")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();

        let mut contents = Vec::new();
        for (name, sql) in &names {
            contents.push(format!("schema:{name}:{sql}"));
        }
        for (name, sql) in &names {
            if !sql.starts_with("CREATE TABLE") {
                continue;
            }
            let mut statement = connection
                .prepare(&format!("SELECT * FROM \"{name}\""))
                .unwrap();
            let columns = statement.column_count();
            let rows: Vec<String> = statement
                .query_map([], |row| {
                    let mut cells = Vec::new();
                    for index in 0..columns {
                        cells.push(format!("{:?}", row.get_ref(index)?));
                    }
                    Ok(cells.join(","))
                })
                .unwrap()
                .map(Result::unwrap)
                .collect();
            contents.push(format!("rows:{name}:{}", rows.join(";")));
        }
        contents
    }

    #[test]
    fn database_check_repairs_an_old_database_only_when_requested() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("old.db");
        create_unrecognized_database(&db_path);

        let mut cfg = Config::default();
        cfg.database.path = db_path.clone();

        let read_only = check_database(&cfg, DatabaseCheckMode::ReadOnly);
        assert_eq!(read_only.status, Status::Fail);
        assert!(
            !has_migration_table(&db_path),
            "read-only doctor must not repair"
        );
        assert_no_database_sidecars(&db_path);

        let repaired = check_database(&cfg, DatabaseCheckMode::Repair);
        assert_eq!(repaired.status, Status::Pass, "detail: {}", repaired.detail);
        assert!(repaired.detail.contains("migrations applied"));
        let identity = crate::db::queries::changes::database_id(
            &rusqlite::Connection::open(&db_path).unwrap(),
        )
        .unwrap();
        assert_eq!(
            check_database(&cfg, DatabaseCheckMode::Repair).status,
            Status::Pass
        );
        assert_eq!(
            identity,
            crate::db::queries::changes::database_id(
                &rusqlite::Connection::open(&db_path).unwrap(),
            )
            .unwrap()
        );
    }

    fn has_migration_table(path: &Path) -> bool {
        let connection = rusqlite::Connection::open(path).unwrap();
        connection
            .query_row(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name = '_migrations'",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .unwrap()
            .is_some()
    }

    fn create_unrecognized_database(path: &Path) {
        rusqlite::Connection::open(path)
            .unwrap()
            .execute("CREATE TABLE marker (value TEXT NOT NULL)", [])
            .unwrap();
    }

    fn assert_no_database_sidecars(path: &Path) {
        assert!(!sidecar(path, "-wal").exists());
        assert!(!sidecar(path, "-shm").exists());
        assert!(!path.with_extension("db.bak").exists());
    }

    // ── backups check ────────────────────────────────────────────────────

    #[test]
    fn backups_check_none_when_disabled() {
        let mut cfg = Config::default();
        cfg.backup.enabled = false;
        assert!(check_backups(&cfg).is_none());
    }

    #[test]
    fn backups_check_warns_when_dir_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut cfg = Config::default();
        cfg.backup.enabled = true;
        cfg.database.path = dir.join("lific.db");
        cfg.backup.dir = std::path::PathBuf::from("backups"); // resolves under dir, absent
        let c = check_backups(&cfg).unwrap();
        assert_eq!(c.status, Status::Warn, "detail: {}", c.detail);
        assert!(c.detail.contains("first backup"));
    }

    #[test]
    fn backups_check_warns_when_empty_but_writable() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let bkdir = dir.join("backups");
        std::fs::create_dir_all(&bkdir).unwrap();
        let mut cfg = Config::default();
        cfg.backup.enabled = true;
        cfg.database.path = dir.join("lific.db");
        cfg.backup.dir = std::path::PathBuf::from("backups");
        let c = check_backups(&cfg).unwrap();
        assert_eq!(c.status, Status::Warn, "detail: {}", c.detail);
        assert!(c.detail.contains("no backups yet"));
    }

    #[test]
    fn backups_check_passes_with_recent_backup() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let bkdir = dir.join("backups");
        std::fs::create_dir_all(&bkdir).unwrap();
        std::fs::write(bkdir.join("lific-20260101.db"), b"x").unwrap();
        let mut cfg = Config::default();
        cfg.backup.enabled = true;
        cfg.backup.interval_minutes = 60;
        cfg.database.path = dir.join("lific.db");
        cfg.backup.dir = std::path::PathBuf::from("backups");
        let c = check_backups(&cfg).unwrap();
        assert_eq!(c.status, Status::Pass, "detail: {}", c.detail);
    }

    #[test]
    fn backups_check_recognizes_tar_gz_archives() {
        // LIF-266: the interval task now writes `lific_*.tar.gz` archives.
        // Freshness must be reported against the new naming.
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let bkdir = dir.join("backups");
        std::fs::create_dir_all(&bkdir).unwrap();
        std::fs::write(bkdir.join("lific_20260101_120000.tar.gz"), b"x").unwrap();
        let mut cfg = Config::default();
        cfg.backup.enabled = true;
        cfg.backup.interval_minutes = 60;
        cfg.database.path = dir.join("lific.db");
        cfg.backup.dir = std::path::PathBuf::from("backups");
        let c = check_backups(&cfg).unwrap();
        assert_eq!(c.status, Status::Pass, "detail: {}", c.detail);
    }

    #[test]
    fn backups_check_ignores_non_artifact_files() {
        // A backup dir containing only a leftover mirrored `attachments/` dir
        // (and no archive) must still report "no backups yet", not treat the
        // dir's contents as a fresh backup.
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let bkdir = dir.join("backups");
        std::fs::create_dir_all(bkdir.join("attachments")).unwrap();
        std::fs::write(bkdir.join("attachments").join("deadbeef"), b"blob").unwrap();
        let mut cfg = Config::default();
        cfg.backup.enabled = true;
        cfg.backup.interval_minutes = 60;
        cfg.database.path = dir.join("lific.db");
        cfg.backup.dir = std::path::PathBuf::from("backups");
        let c = check_backups(&cfg).unwrap();
        assert_eq!(c.status, Status::Warn, "detail: {}", c.detail);
        assert!(c.detail.contains("no backups yet"));
    }

    // ── service check ────────────────────────────────────────────

    fn status_report(installed: bool, active: bool) -> StatusReport {
        StatusReport {
            manager: Manager::SystemdUser.label().into(),
            installed,
            active,
            definition: "~/.config/systemd/user/lific.service".into(),
        }
    }

    #[test]
    fn service_check_passes_when_installed_and_running() {
        let c = service_check_outcome(ServiceObservation::State(
            Manager::SystemdUser,
            Ok(status_report(true, true)),
        ));
        assert_eq!(c.status, Status::Pass, "detail: {}", c.detail);
        assert!(c.detail.contains("installed and running"));
    }

    /// The maintainer's case: a system-level unit, a container, or any other
    /// supervisor owns the server, so "not installed" says nothing about the
    /// instance. It is informational, not a warning — a warn here was false for
    /// a healthy instance and nudged toward installing a second, per-user copy.
    /// The `server` check reports whether anything answers.
    #[test]
    fn service_check_reports_not_installed_without_warning() {
        let c = service_check_outcome(ServiceObservation::State(
            Manager::SystemdUser,
            Ok(status_report(false, false)),
        ));
        assert_eq!(c.status, Status::Skipped, "detail: {}", c.detail);
        // Says which service it means: doctor only inspects the per-user one.
        assert!(
            c.detail.contains("per-user service"),
            "detail: {}",
            c.detail
        );
        assert!(c.detail.contains("lific service install"));
    }

    #[test]
    fn service_check_warns_when_installed_but_stopped() {
        let c = service_check_outcome(ServiceObservation::State(
            Manager::SystemdUser,
            Ok(status_report(true, false)),
        ));
        assert_eq!(c.status, Status::Warn, "detail: {}", c.detail);
        assert!(c.detail.contains("lific service restart"));
        // The detail names where to look when a restart does not stick.
        assert!(c.detail.contains("logs:"));
        // Turning the service off is surfaced, not just restarting it.
        assert!(c.detail.contains("uninstall"));
    }

    #[test]
    fn service_check_warns_when_state_is_unreadable() {
        let c = service_check_outcome(ServiceObservation::State(
            Manager::SystemdUser,
            Err("systemctl exploded".into()),
        ));
        assert_eq!(c.status, Status::Warn, "detail: {}", c.detail);
        assert!(c.detail.contains("could not read"));
    }

    #[test]
    fn service_check_skips_when_there_is_no_service_manager() {
        let c = service_check_outcome(ServiceObservation::NoManager);
        assert_eq!(c.status, Status::Skipped, "detail: {}", c.detail);
        // One statement for this machine state rather than a second copy in
        // doctor: `lific service install` says the same words about the same
        // machine, so the two can no longer drift apart.
        assert_eq!(c.detail, service::missing_manager_message());
    }

    #[test]
    fn same_config_tolerates_symlinked_spellings_of_one_file() {
        let tmp = tempfile::tempdir().unwrap();
        let real = witness_config_file(tmp.path(), "real.toml");

        // Textually identical.
        assert!(same_config(&real, &real));
        // Different files are divergent.
        let other = witness_config_file(tmp.path(), "other.toml");
        assert!(!same_config(&real, &other));
        // A missing side cannot be canonicalized; divergence stands (the
        // missing witness file is reported by its own check outcome).
        assert!(!same_config(&real, &tmp.path().join("gone.toml")));

        // Two spellings of one file — the case textual equality got wrong.
        #[cfg(unix)]
        {
            let link = tmp.path().join("link.toml");
            std::os::unix::fs::symlink(&real, &link).unwrap();
            assert!(same_config(&link, &real));
        }
    }

    // ── server probe (offline) ───────────────────────────────────────────

    #[tokio::test]
    async fn server_probe_reports_unreachable_when_nothing_listens() {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_millis(500))
            .build()
            .unwrap();
        let addr = serve_reset_connections().await;
        let probe = http_server_reachable(&client, &format!("http://{addr}")).await;
        assert_eq!(probe, ServerProbe::Unreachable);
        let c = server_check_result(&probe);
        assert_eq!(c.status, Status::Warn);
    }

    #[test]
    fn every_health_status_is_classified_by_success() {
        for code in 100..=999 {
            let probe = ServerProbe::Reachable(reqwest::StatusCode::from_u16(code).unwrap());
            let expected = if (200..300).contains(&code) {
                Status::Pass
            } else {
                Status::Warn
            };

            assert_eq!(server_check_result(&probe).status, expected, "HTTP {code}");
        }
    }

    // ── HTTP integration: spin up a real server in-process ───────────────
    //
    // LIF-390: this used to hand-assemble a lookalike router, which drifted
    // from production (it ran `with_request_user` instead of
    // `with_request_context` and wired no realtime hub, so doctor validated a
    // stack nothing served). It now calls `server::build_app` — the exact
    // router `lific start` builds — binds it on an ephemeral loopback port,
    // and runs the doctor HTTP check functions against it. This proves the
    // three paths that matter: 401-with-WWW-Authenticate (no key), discovery
    // 200, and an authorized `initialize` round-trip with a real key.

    use std::net::SocketAddr;
    use std::sync::Arc;

    /// Build the production app for an instance whose issuer is `issuer`.
    fn build_test_app(pool: crate::db::DbPool, issuer: &str) -> axum::Router {
        let mut cfg = Config::default();
        // An explicit public_url is what makes the issuer authoritative
        // (`issuer_is_explicit`), matching a deployed instance.
        cfg.server.public_url = Some(issuer.to_string());
        let trusted_proxies = Arc::<[crate::ratelimit::IpNetwork]>::from(
            cfg.server
                .trusted_proxy_ranges()
                .expect("default trusted proxy ranges must parse"),
        );
        crate::server::build_app(
            &cfg,
            pool,
            crate::realtime::RealtimeHub::new(),
            trusted_proxies,
        )
    }

    /// Bind an ephemeral loopback port, serve `app`, and return the base URL.
    async fn serve_ephemeral(app: axum::Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            // Connect info is part of the production service: the login and
            // OAuth registration handlers extract `ConnectInfo<SocketAddr>`
            // for their rate-limit keys.
            let _ = axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await;
        });
        format!("http://127.0.0.1:{}", addr.port())
    }

    /// Accept connections on an owned ephemeral port and reset them before an
    /// HTTP response, deterministically exercising the transport-error path.
    async fn serve_reset_connections() -> SocketAddr {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                drop(stream);
            }
        });
        addr
    }

    fn test_client() -> reqwest::Client {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap()
    }

    fn config_at(base: &str) -> Config {
        let url = reqwest::Url::parse(base).unwrap();
        let mut config = Config::default();
        config.server.host = url.host_str().unwrap().into();
        config.server.port = url.port().unwrap();
        config
    }

    fn status_of(checks: &[Check], name: &str) -> Option<Status> {
        checks
            .iter()
            .find(|check| check.name == name)
            .map(|check| check.status)
    }

    fn initialize_response() -> axum::Json<serde_json::Value> {
        axum::Json(serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": { "serverInfo": { "name": "test" } }
        }))
    }

    #[tokio::test]
    async fn http_server_reachable_true_against_live_server() {
        let pool = crate::db::open_memory().unwrap();
        let app = build_test_app(pool, "http://127.0.0.1");
        let base = serve_ephemeral(app).await;

        let probe = http_server_reachable(&test_client(), &base).await;
        assert_eq!(probe, ServerProbe::Reachable(reqwest::StatusCode::OK));
    }

    #[tokio::test]
    async fn unhealthy_server_still_runs_dependent_checks() {
        let app = axum::Router::new()
            .route(
                "/api/health",
                axum::routing::get(|| async { reqwest::StatusCode::SERVICE_UNAVAILABLE }),
            )
            .route(
                "/.well-known/oauth-protected-resource/mcp",
                axum::routing::get(|| async {
                    axum::Json(serde_json::json!({ "resource": "http://example.test/mcp" }))
                }),
            )
            .route(
                "/mcp",
                axum::routing::post(|| async { initialize_response() }),
            );
        let base = serve_ephemeral(app).await;
        let config = config_at(&base);

        let checks = check_remote(&config, Some("explicit-test-key")).await;
        assert_eq!(status_of(&checks, "server"), Some(Status::Warn));
        assert_eq!(status_of(&checks, "oauth_discovery"), Some(Status::Pass));
        assert_eq!(status_of(&checks, "mcp"), Some(Status::Pass));
    }

    #[tokio::test]
    async fn reachable_server_runs_mcp_when_discovery_fails() {
        let app = axum::Router::new()
            .route(
                "/api/health",
                axum::routing::get(|| async { reqwest::StatusCode::OK }),
            )
            .route(
                "/.well-known/oauth-protected-resource/mcp",
                axum::routing::get(|| async { reqwest::StatusCode::SERVICE_UNAVAILABLE }),
            )
            .route(
                "/mcp",
                axum::routing::post(|| async { initialize_response() }),
            );
        let base = serve_ephemeral(app).await;

        let checks = check_remote(&config_at(&base), Some("explicit-test-key")).await;

        assert_eq!(status_of(&checks, "server"), Some(Status::Pass));
        assert_eq!(status_of(&checks, "oauth_discovery"), Some(Status::Fail));
        assert_eq!(status_of(&checks, "mcp"), Some(Status::Pass));
    }

    #[tokio::test]
    async fn unreachable_server_skips_local_checks_without_loading_credentials() {
        let addr = serve_reset_connections().await;
        let checks = check_remote(
            &config_at(&format!("http://{addr}")),
            Some("explicit-test-key"),
        )
        .await;

        assert_eq!(status_of(&checks, "server"), Some(Status::Warn));
        assert_eq!(status_of(&checks, "oauth_discovery"), Some(Status::Skipped));
        assert_eq!(status_of(&checks, "mcp"), Some(Status::Skipped));
        assert_eq!(status_of(&checks, "credentials"), None);
    }

    #[tokio::test]
    async fn oauth_discovery_passes_against_live_server() {
        let pool = crate::db::open_memory().unwrap();
        let issuer = "http://127.0.0.1:9999";
        let app = build_test_app(pool, issuer);
        let base = serve_ephemeral(app).await;

        let c = check_oauth_discovery(&test_client(), &base).await;
        assert_eq!(c.status, Status::Pass, "detail: {}", c.detail);
        // The discovery `resource` is issuer + /mcp per oauth.rs.
        assert!(c.detail.contains("/mcp"), "detail: {}", c.detail);
    }

    #[tokio::test]
    async fn mcp_no_key_gets_401_with_www_authenticate() {
        let pool = crate::db::open_memory().unwrap();
        let app = build_test_app(pool, "http://127.0.0.1");
        let base = serve_ephemeral(app).await;

        let c = check_mcp(&test_client(), &base, None).await;
        assert_eq!(c.status, Status::Pass, "detail: {}", c.detail);
        assert!(c.detail.contains("auth enforced"), "detail: {}", c.detail);
    }

    #[tokio::test]
    async fn mcp_with_real_key_completes_initialize() {
        let pool = crate::db::open_memory().unwrap();
        let key = crate::auth::create_api_key(&pool, "doctor-test", None).unwrap();
        let app = build_test_app(pool, "http://127.0.0.1");
        let base = serve_ephemeral(app).await;

        let c = check_mcp(&test_client(), &base, Some(&key)).await;
        assert_eq!(c.status, Status::Pass, "detail: {}", c.detail);
        assert!(c.detail.contains("serverInfo"), "detail: {}", c.detail);
    }

    #[tokio::test]
    async fn mcp_with_wrong_key_fails() {
        let pool = crate::db::open_memory().unwrap();
        let app = build_test_app(pool, "http://127.0.0.1");
        let base = serve_ephemeral(app).await;

        // A syntactically plausible but nonexistent key.
        let bogus = "lific_sk-live-AAAAAAAAAAAAAAAAAAAAAAAAAAAA.0000000000000000";
        let c = check_mcp(&test_client(), &base, Some(bogus)).await;
        assert_eq!(c.status, Status::Fail, "detail: {}", c.detail);
    }

    // ── full report offline: no fails, server checks skipped ─────────────

    #[tokio::test]
    async fn full_report_offline_has_no_fails_and_skips_http() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut cfg = Config::default();
        cfg.database.path = dir.join("lific.db");
        let addr = serve_reset_connections().await;
        cfg.server.host = addr.ip().to_string();
        cfg.server.port = addr.port();
        cfg.backup.enabled = false;

        let resolution = Ok(crate::config::ResolvedConfig {
            config: cfg,
            path: Some(dir.join("lific.toml")),
            source: crate::config::ConfigSource::Explicit,
        });
        let report = build_report(
            resolution,
            Witnesses::default(),
            None,
            None,
            DatabaseCheckMode::ReadOnly,
        )
        .await;
        assert_eq!(report.fail_count(), 0, "offline run must not fail");
        assert!(report.ok);

        // server = warn, oauth_discovery + mcp = skipped
        let by = |n: &str| report.checks.iter().find(|c| c.name == n).map(|c| c.status);
        assert_eq!(by("server"), Some(Status::Warn));
        assert_eq!(by("oauth_discovery"), Some(Status::Skipped));
        assert_eq!(by("mcp"), Some(Status::Skipped));
    }

    #[tokio::test]
    async fn public_url_is_checked_when_the_local_server_is_offline() {
        let tmp = tempfile::tempdir().unwrap();
        let app = build_test_app(crate::db::open_memory().unwrap(), "http://127.0.0.1");
        let public_url = serve_ephemeral(app).await;
        let mut config = Config::default();
        config.database.path = tmp.path().join("missing.db");
        config.backup.enabled = false;
        let addr = serve_reset_connections().await;
        config.server.host = addr.ip().to_string();
        config.server.port = addr.port();
        config.server.public_url = Some(public_url);
        let resolution = Ok(crate::config::ResolvedConfig {
            config,
            path: Some(tmp.path().join("lific.toml")),
            source: crate::config::ConfigSource::Explicit,
        });

        let report = build_report(
            resolution,
            Witnesses::default(),
            None,
            Some("unused-explicit-key"),
            DatabaseCheckMode::ReadOnly,
        )
        .await;
        let status = |name: &str| {
            report
                .checks
                .iter()
                .find(|check| check.name == name)
                .map(|check| check.status)
        };

        assert_eq!(status("server"), Some(Status::Warn));
        assert_eq!(status("oauth_discovery"), Some(Status::Skipped));
        assert_eq!(status("mcp"), Some(Status::Skipped));
        assert_eq!(status("public_url"), Some(Status::Pass));
    }

    // ── fail-closed on a configuration failure ───────────────────────────

    fn detail_of(checks: &[Check], name: &str) -> String {
        let Some(check) = checks.iter().find(|check| check.name == name) else {
            panic!("no `{name}` check in the report");
        };
        check.detail.clone()
    }

    /// Every check that would have read a configured value, and so must be
    /// skipped rather than run against built-in defaults.
    fn assert_config_dependent_checks_skipped(report: &Report) {
        for name in ["backups", "server", "oauth_discovery", "mcp"] {
            assert_eq!(
                status_of(&report.checks, name),
                Some(Status::Skipped),
                "`{name}` must be skipped after a configuration failure"
            );
            assert!(
                detail_of(&report.checks, name).contains("configuration"),
                "`{name}` must name why it was skipped"
            );
        }
        assert_eq!(
            status_of(&report.checks, "public_url"),
            None,
            "no public URL is known, so nothing may be dialed"
        );
        assert_eq!(status_of(&report.checks, "credentials"), None);
    }

    fn malformed_config_resolution(
        dir: &Path,
    ) -> Result<crate::config::ResolvedConfig, crate::config::ConfigError> {
        let path = dir.join("bad.toml");
        std::fs::write(&path, "{{{ not toml").unwrap();
        Config::resolve(Some(&path))
    }

    #[tokio::test]
    async fn a_malformed_config_never_repairs_the_default_database() {
        let tmp = tempfile::tempdir().unwrap();
        let resolution = malformed_config_resolution(tmp.path());

        let report = build_report(
            resolution,
            Witnesses::default(),
            None,
            None,
            DatabaseCheckMode::Repair,
        )
        .await;

        assert_eq!(status_of(&report.checks, "config"), Some(Status::Fail));
        assert_eq!(status_of(&report.checks, "database"), Some(Status::Skipped));
        assert!(
            detail_of(&report.checks, "database").contains("--db"),
            "the skip must say how to inspect a database anyway"
        );
        assert_config_dependent_checks_skipped(&report);
        assert!(!report.ok, "the configuration failure is retained");
    }

    #[tokio::test]
    async fn a_missing_explicit_config_never_repairs_the_default_database() {
        let tmp = tempfile::tempdir().unwrap();
        let resolution = Config::resolve(Some(&tmp.path().join("missing.toml")));
        assert!(matches!(
            resolution,
            Err(crate::config::ConfigError::MissingExplicit { .. })
        ));

        let report = build_report(
            resolution,
            Witnesses::default(),
            None,
            None,
            DatabaseCheckMode::Repair,
        )
        .await;

        assert_eq!(status_of(&report.checks, "config"), Some(Status::Fail));
        assert_eq!(status_of(&report.checks, "database"), Some(Status::Skipped));
        assert_config_dependent_checks_skipped(&report);
        assert!(!report.ok);
    }

    #[tokio::test]
    async fn an_explicit_database_is_still_inspected_after_a_config_failure() {
        let tmp = tempfile::tempdir().unwrap();
        let database_path = tmp.path().join("override.db");
        drop(crate::db::open(&database_path).unwrap());
        let resolution = malformed_config_resolution(tmp.path());

        let report = build_report(
            resolution,
            Witnesses::default(),
            Some(&database_path),
            None,
            DatabaseCheckMode::ReadOnly,
        )
        .await;

        assert_eq!(status_of(&report.checks, "config"), Some(Status::Fail));
        assert_eq!(status_of(&report.checks, "database"), Some(Status::Pass));
        let detail = detail_of(&report.checks, "database");
        assert!(detail.contains(database_path.to_str().unwrap()), "{detail}");
        assert!(detail.contains("no migrations run"), "{detail}");
        assert_config_dependent_checks_skipped(&report);
        assert!(!report.ok, "the configuration failure is retained");
        assert_eq!(status_of(&report.checks, "project_access"), None);
    }

    #[tokio::test]
    async fn an_explicit_database_reports_project_access_after_a_config_failure() {
        let tmp = tempfile::tempdir().unwrap();
        let database_path = tmp.path().join("override.db");
        seed_access_losses(&database_path, 1);
        let resolution = malformed_config_resolution(tmp.path());

        let report = build_report(
            resolution,
            Witnesses::default(),
            Some(&database_path),
            None,
            DatabaseCheckMode::ReadOnly,
        )
        .await;

        assert_eq!(status_of(&report.checks, "database"), Some(Status::Pass));
        assert_eq!(
            status_of(&report.checks, "project_access"),
            Some(Status::Warn)
        );
        assert_config_dependent_checks_skipped(&report);
    }

    #[tokio::test]
    async fn an_explicit_database_can_still_be_repaired_after_a_config_failure() {
        let tmp = tempfile::tempdir().unwrap();
        let database_path = tmp.path().join("old.db");
        create_unrecognized_database(&database_path);
        let resolution = malformed_config_resolution(tmp.path());

        let report = build_report(
            resolution,
            Witnesses::default(),
            Some(&database_path),
            None,
            DatabaseCheckMode::Repair,
        )
        .await;

        assert_eq!(status_of(&report.checks, "config"), Some(Status::Fail));
        assert_eq!(status_of(&report.checks, "database"), Some(Status::Pass));
        assert!(detail_of(&report.checks, "database").contains("migrations applied"));
        assert!(has_migration_table(&database_path));
        assert_config_dependent_checks_skipped(&report);
        assert!(!report.ok);
    }

    #[tokio::test]
    async fn built_in_defaults_still_run_every_check() {
        // A successful resolution with no config file on disk is a warning, not
        // a failure, so the defaults it yields stay fully diagnosable.
        let tmp = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        config.database.path = tmp.path().join("lific.db");
        let addr = serve_reset_connections().await;
        config.server.host = addr.ip().to_string();
        config.server.port = addr.port();
        let resolution = Ok(crate::config::ResolvedConfig {
            config,
            path: None,
            source: crate::config::ConfigSource::BuiltInDefault,
        });

        let report = build_report(
            resolution,
            Witnesses::default(),
            None,
            None,
            DatabaseCheckMode::ReadOnly,
        )
        .await;

        assert_eq!(status_of(&report.checks, "config"), Some(Status::Warn));
        assert_eq!(status_of(&report.checks, "database"), Some(Status::Warn));
        assert_eq!(status_of(&report.checks, "backups"), Some(Status::Warn));
        assert_eq!(status_of(&report.checks, "server"), Some(Status::Warn));
        assert!(report.ok);
    }

    // ── instance witnesses (the running process, the installed service) ──

    /// An empty lific.toml resolves to all defaults, which is exactly what a
    /// witness-found file needs to parse in a test.
    fn witness_config_file(dir: &Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, "").unwrap();
        path
    }

    fn builtin_default_resolution(db_path: PathBuf) -> crate::config::ResolvedConfig {
        let mut config = Config::default();
        config.database.path = db_path;
        crate::config::ResolvedConfig {
            config,
            path: None,
            source: crate::config::ConfigSource::BuiltInDefault,
        }
    }

    #[tokio::test]
    async fn an_explicit_config_failure_is_not_overridden_by_witnesses() {
        // The operator named a config with --config; a live server elsewhere
        // must not turn that failure into a pass. This exact scenario failed
        // on machines running lific while CI (no server) stayed green — the
        // cli_contract tests pin it end-to-end; this pins it deterministically.
        let tmp = tempfile::tempdir().unwrap();
        let witness = witness_config_file(tmp.path(), "live.toml");

        let report = build_report(
            Err(crate::config::ConfigError::MissingExplicit {
                path: tmp.path().join("named.toml"),
            }),
            Witnesses {
                explicit: true,
                running: Some(&witness),
                installed: None,
            },
            None,
            None,
            DatabaseCheckMode::ReadOnly,
        )
        .await;

        assert_eq!(status_of(&report.checks, "config"), Some(Status::Fail));
        let detail = detail_of(&report.checks, "config");
        assert!(detail.contains("named.toml"), "detail: {detail}");
        assert!(
            !detail.contains("the running lific process"),
            "detail: {detail}"
        );
        // Fail-closed holds: nothing reads a config that was never selected.
        assert!(
            detail_of(&report.checks, "database").contains(CONFIG_UNRESOLVED),
            "detail: {}",
            detail_of(&report.checks, "database")
        );
    }

    #[tokio::test]
    async fn running_process_witness_supplies_the_config_when_candidates_find_none() {
        let tmp = tempfile::tempdir().unwrap();
        let witness_config = witness_config_file(tmp.path(), "lific.toml");

        let report = build_report(
            Ok(builtin_default_resolution(tmp.path().join("lific.db"))),
            Witnesses {
                explicit: false,
                running: Some(&witness_config),
                installed: None,
            },
            None,
            None,
            DatabaseCheckMode::ReadOnly,
        )
        .await;

        let config = status_of(&report.checks, "config");
        assert_eq!(config, Some(Status::Pass));
        let detail = detail_of(&report.checks, "config");
        assert!(
            detail.contains(witness_config.to_str().unwrap()),
            "detail: {detail}"
        );
        assert!(
            detail.contains("the running lific process"),
            "detail: {detail}"
        );
        // The database check now inspects the witness instance's database
        // instead of being skipped by the fail-closed policy.
        assert_eq!(status_of(&report.checks, "database"), Some(Status::Warn));
        assert!(!detail_of(&report.checks, "database").contains(CONFIG_UNRESOLVED));
    }

    #[tokio::test]
    async fn stale_service_definition_diverges_from_the_running_process() {
        // The key temporal case: the server was started with config X, the
        // service definition still names the config Y it was installed with.
        // Doctor diagnoses the live instance and surfaces the stale snapshot.
        let tmp = tempfile::tempdir().unwrap();
        let running_config = witness_config_file(tmp.path(), "running.toml");
        let installed_config = witness_config_file(tmp.path(), "installed.toml");

        let report = build_report(
            Ok(builtin_default_resolution(tmp.path().join("lific.db"))),
            Witnesses {
                explicit: false,
                running: Some(&running_config),
                installed: Some(&installed_config),
            },
            None,
            None,
            DatabaseCheckMode::ReadOnly,
        )
        .await;

        let detail = detail_of(&report.checks, "config");
        assert!(
            detail.contains("the running lific process"),
            "detail: {detail}"
        );
        assert!(
            detail.contains(&format!(
                "the installed service's definition points at {}",
                installed_config.display()
            )),
            "detail: {detail}"
        );
        assert_eq!(status_of(&report.checks, "config"), Some(Status::Warn));
    }

    #[tokio::test]
    async fn witness_naming_a_missing_file_fails_with_the_path_named() {
        let tmp = tempfile::tempdir().unwrap();
        let missing = tmp.path().join("gone.toml");

        let report = build_report(
            Ok(builtin_default_resolution(tmp.path().join("lific.db"))),
            Witnesses {
                explicit: false,
                running: None,
                installed: Some(&missing),
            },
            None,
            None,
            DatabaseCheckMode::ReadOnly,
        )
        .await;

        assert_eq!(status_of(&report.checks, "config"), Some(Status::Fail));
        let detail = detail_of(&report.checks, "config");
        assert!(detail.contains("which does not exist"), "detail: {detail}");
        assert!(
            detail.contains("the installed service's definition"),
            "detail: {detail}"
        );
        assert!(detail.contains("gone.toml"), "detail: {detail}");
        // The install-time witness gets the reinstall advice, with
        // uninstall as the opt-out for an operator who no longer wants it.
        assert!(detail.contains("reinstall"), "detail: {detail}");
        assert!(detail.contains("uninstall"), "detail: {detail}");
    }

    #[tokio::test]
    async fn a_missing_file_named_by_the_running_process_skips_the_reinstall_advice() {
        // The process is alive but its config vanished — restoring the file
        // is the advice; "reinstall" would rewrite a definition that is fine.
        let tmp = tempfile::tempdir().unwrap();
        let missing = tmp.path().join("gone.toml");

        let report = build_report(
            Ok(builtin_default_resolution(tmp.path().join("lific.db"))),
            Witnesses {
                explicit: false,
                running: Some(&missing),
                installed: None,
            },
            None,
            None,
            DatabaseCheckMode::ReadOnly,
        )
        .await;

        assert_eq!(status_of(&report.checks, "config"), Some(Status::Fail));
        let detail = detail_of(&report.checks, "config");
        assert!(
            detail.contains("the running lific process"),
            "detail: {detail}"
        );
        assert!(!detail.contains("reinstall"), "detail: {detail}");
        assert!(detail.contains("restore the file"), "detail: {detail}");
    }

    #[tokio::test]
    async fn a_broken_candidate_replaced_by_a_witness_still_warns() {
        // The witness supplies the instance, but the malformed candidate is
        // what every command without --config resolves to from here, so it
        // must not hide behind a pass.
        let tmp = tempfile::tempdir().unwrap();
        let witness = witness_config_file(tmp.path(), "running.toml");
        let resolution = malformed_config_resolution(tmp.path());
        assert!(resolution.is_err());

        let report = build_report(
            resolution,
            Witnesses {
                explicit: false,
                running: Some(&witness),
                installed: None,
            },
            None,
            None,
            DatabaseCheckMode::ReadOnly,
        )
        .await;

        assert_eq!(status_of(&report.checks, "config"), Some(Status::Warn));
        let detail = detail_of(&report.checks, "config");
        assert!(
            detail.contains("the running lific process"),
            "detail: {detail}"
        );
        assert!(
            detail.contains("candidate search had failed"),
            "detail: {detail}"
        );
    }

    #[tokio::test]
    async fn candidate_found_config_warns_when_the_running_process_uses_another() {
        // A repo-local lific.toml beside a running personal instance is a
        // legitimate state; doctor diagnoses the found config and surfaces
        // the divergence instead of silently diagnosing either one.
        let tmp = tempfile::tempdir().unwrap();
        let candidate = witness_config_file(tmp.path(), "candidate.toml");
        let running = witness_config_file(tmp.path(), "running.toml");
        let resolution = Ok(crate::config::ResolvedConfig {
            config: Config::default(),
            path: Some(candidate.clone()),
            source: crate::config::ConfigSource::ProjectLocal,
        });

        let report = build_report(
            resolution,
            Witnesses {
                explicit: false,
                running: Some(&running),
                installed: None,
            },
            None,
            None,
            DatabaseCheckMode::ReadOnly,
        )
        .await;

        assert_eq!(status_of(&report.checks, "config"), Some(Status::Warn));
        let detail = detail_of(&report.checks, "config");
        assert!(
            detail.contains(candidate.to_str().unwrap()),
            "detail: {detail}"
        );
        assert!(
            detail.contains(&format!(
                "the running lific process points at {}",
                running.display()
            )),
            "detail: {detail}"
        );
    }
}
