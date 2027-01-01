//! HTTP server construction and startup.
//!
//! [`build_app`] is the single place the production router is assembled:
//! REST API, authenticated MCP, OAuth, the
//! embedded frontend, and every middleware layer and extension they depend
//! on. [`run`] is `lific start`: guard rails, background tasks, bind, serve.
//!
//! Anything that wants to exercise the real request path (notably `lific
//! doctor`) calls `build_app` rather than hand-assembling a lookalike router
//! that can drift away from what production actually runs.

use std::{net::SocketAddr, sync::Arc};

use axum::{
    Router,
    body::Body,
    extract::Request,
    http::{Extensions, HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Version, header},
    middleware,
    response::{IntoResponse, Response},
    routing::any,
};
use rmcp::transport::streamable_http_server::{
    session::local::LocalSessionManager,
    tower::{StreamableHttpServerConfig, StreamableHttpService},
};
use tower_http::CompressionLevel;
use tower_http::compression::{Compression, DefaultPredicate, Predicate as _};
use tower_http::cors::{AllowOrigin, Any, CorsLayer};
use tracing::{info, warn};

use crate::config::{self, Config};
use crate::{api, auth, backup, db, links, mcp, oauth, ratelimit, realtime, storage, web_assets};

#[cfg(test)]
mod inline_attachment_tests {
    use super::*;

    #[test]
    fn only_the_exact_inline_header_suppresses_the_http_attachment_origin() {
        let mut headers = HeaderMap::new();
        let origin = Some("https://example.test/");
        assert!(mcp_issue_link_context(origin, &headers, &[]).is_some());

        headers.insert(mcp::INLINE_ATTACHMENT_HEADER, HeaderValue::from_static("0"));
        assert!(mcp_issue_link_context(origin, &headers, &[]).is_some());

        headers.insert(mcp::INLINE_ATTACHMENT_HEADER, HeaderValue::from_static("1"));
        assert!(mcp_issue_link_context(origin, &headers, &[]).is_none());
    }
}

/// LIF-583: where a link to the retired public view now lives. A published
/// project is read at its ordinary address, so `/public/LIF/issues/LIF-1` is
/// `/LIF/issues/LIF-1`. The two short forms the old view accepted keep their
/// meaning: `/public/LIF` was the issue list and `/public/LIF/LIF-1` an issue.
///
/// `None` for anything that is not such a link, including a first segment
/// that is not a project identifier, so the result is always a same-site
/// path and never `//host`.
fn legacy_public_location(path: &str, query: Option<&str>) -> Option<String> {
    let rest = path.strip_prefix("/public/")?;
    let mut segments = rest.splitn(2, '/');
    let project = segments.next()?;
    let tail = segments.next().unwrap_or("").trim_end_matches('/');
    let is_identifier = |s: &str| {
        s.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    if !is_identifier(project) || project.eq_ignore_ascii_case("api") {
        return None;
    }
    let is_issue_key = |s: &str| {
        s.rsplit_once('-').is_some_and(|(prefix, number)| {
            is_identifier(prefix)
                && !number.is_empty()
                && number.bytes().all(|b| b.is_ascii_digit())
        })
    };
    let target = if tail.is_empty() {
        format!("/{project}/issues")
    } else if is_issue_key(tail) {
        format!("/{project}/issues/{tail}")
    } else {
        format!("/{project}/{tail}")
    };
    Some(match query {
        Some(query) if !query.is_empty() => format!("{target}?{query}"),
        _ => target,
    })
}

/// Serve a file of the web UI, or fall back to index.html for SPA routing.
fn serve_frontend(uri: &axum::http::Uri, headers: &HeaderMap) -> Response {
    if let Some(location) = legacy_public_location(uri.path(), uri.query()) {
        return (
            StatusCode::MOVED_PERMANENTLY,
            [(header::LOCATION, location)],
        )
            .into_response();
    }
    // The retired public API: gone, and not an SPA page.
    if uri.path() == "/public/api" || uri.path().starts_with("/public/api/") {
        return crate::error::LificError::NotFound("not found".into()).into_response();
    }
    let path = uri.path().trim_start_matches('/');

    // The exact path first (e.g. assets/index-abc.js), then index.html for
    // every other route.
    web_assets::respond(path, headers)
        .or_else(|| web_assets::respond("index.html", headers))
        .unwrap_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                "Frontend not built. Run: cd web && bun run build",
            )
                .into_response()
        })
}

/// Apply browser security policy to every response, including OAuth consent
/// pages and CORS preflights. Route-specific policies such as the attachment
/// sandbox win when they are already present.
async fn add_security_headers(request: Request<Body>, next: middleware::Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    for (name, value) in [
        (header::X_FRAME_OPTIONS, "DENY"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (
            header::CONTENT_SECURITY_POLICY,
            "frame-ancestors 'none'; base-uri 'self'; object-src 'none'",
        ),
    ] {
        headers
            .entry(name)
            .or_insert(HeaderValue::from_static(value));
    }
    headers
        .entry(HeaderName::from_static("cross-origin-resource-policy"))
        .or_insert(HeaderValue::from_static("same-origin"));
    response
}

/// How far this instance can be reached from, as configured.
///
/// LIF-406: the guard rails around login-free mode and single-user web
/// auto-login used to ask only about the bind host. A loopback bind sitting
/// behind a public reverse proxy (Tailscale Funnel, nginx, Cloudflare) passed
/// that check while being reachable from the open internet, which is exactly
/// the deployment the guard rails exist for. The bind host and the advertised
/// `public_url` are both part of the answer, so both live here and every
/// caller asks the same question of the same type.
///
/// Layered as an axum extension by [`build_app`] so the runtime settings
/// update can re-run the startup guard before it persists anything.
#[derive(Debug, Clone)]
pub struct Reachability {
    /// `[server] host`: the address the listener binds.
    pub host: String,
    /// `[server] public_url`: the address the instance advertises, if any.
    pub public_url: Option<String>,
}

impl Reachability {
    pub fn from_config(cfg: &Config) -> Self {
        Self {
            host: cfg.server.host.clone(),
            public_url: cfg.server.public_url.clone(),
        }
    }

    /// Why this instance is reachable from beyond the local machine, or
    /// `None` when it genuinely is not: a loopback bind whose `public_url` is
    /// absent, loopback, or on a private network.
    ///
    /// The string is a clause ("[server] host (0.0.0.0) is not loopback"), so
    /// each caller can wrap it in the refusal that fits its surface.
    ///
    /// Conservative in both directions: an unparseable `public_url`, or one
    /// whose host cannot be positively classified as local, counts as
    /// publicly reachable. Guessing wrong in the other direction hands an
    /// admin session to the internet.
    pub fn public_exposure(&self) -> Option<String> {
        if !config::is_localhost_host(&self.host) {
            return Some(format!("[server] host ({}) is not loopback", self.host));
        }
        let url = self
            .public_url
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty())?;
        match public_url_host(url) {
            Some(host) if is_private_host(&host) => None,
            Some(host) => Some(format!(
                "[server] public_url ({url}) points at {host}, which is not a \
                 loopback or private-network address"
            )),
            None => Some(format!(
                "[server] public_url ({url}) has no host that can be read as \
                 loopback or private"
            )),
        }
    }
}

/// The host component of a configured `public_url`, if it has one. A value
/// with no authority (`example.com`, `/lific`) yields `None`, which callers
/// treat as "cannot be assumed local".
fn public_url_host(url: &str) -> Option<String> {
    let uri = url.parse::<axum::http::Uri>().ok()?;
    uri.authority().map(|a| a.host().to_string())
}

/// Whether a hostname names something only reachable from this machine or
/// from a private network.
///
/// Positive identification only: loopback and the RFC 1918 / ULA /
/// link-local ranges, plus the hostname suffixes reserved for local naming
/// (`localhost`, mDNS `.local`, `.internal`, `.home.arpa`, `.lan`). Anything
/// else, a public DNS name or a routable address, is not private. Note that
/// a tailnet name such as `magi.tailb93ac8.ts.net` is a public DNS name and
/// is treated as such: it is precisely the Funnel case LIF-406 is about.
fn is_private_host(host: &str) -> bool {
    let host = host.trim().trim_start_matches('[').trim_end_matches(']');
    if config::is_localhost_host(host) {
        return true;
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return is_private_ip(ip);
    }
    let lower = host.to_ascii_lowercase();
    [".localhost", ".local", ".internal", ".home.arpa", ".lan"]
        .iter()
        .any(|suffix| lower.ends_with(suffix))
}

fn is_private_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        std::net::IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            v6.is_loopback()
                // Unique local addresses, fc00::/7.
                || (first & 0xfe00) == 0xfc00
                // Link-local unicast, fe80::/10.
                || (first & 0xffc0) == 0xfe80
        }
    }
}

/// Assemble the full production router.
///
/// Everything a request can hit lives here: the REST API, the authed `/mcp`
/// endpoint, the OAuth
/// routes, and the embedded frontend fallback, wrapped in the middleware and
/// extensions they expect (auth, rate limiters, attachment storage, realtime
/// hub, CORS, body limit, compression).
///
/// Background tasks (backups, attachment GC) are [`run`]'s business, so tests
/// and diagnostics can build the app without spawning anything.
#[cfg_attr(not(test), allow(dead_code))]
pub fn build_app(
    cfg: &Config,
    pool: db::DbPool,
    realtime: realtime::RealtimeHub,
    trusted_proxies: Arc<[ratelimit::IpNetwork]>,
) -> Router {
    build_app_with_store(
        cfg,
        pool,
        realtime,
        trusted_proxies,
        storage::AttachmentStore::from_db_path(&cfg.database.path),
    )
}

pub(crate) fn build_app_with_store(
    cfg: &Config,
    pool: db::DbPool,
    realtime: realtime::RealtimeHub,
    trusted_proxies: Arc<[ratelimit::IpNetwork]>,
    attachment_store: storage::AttachmentStore,
) -> Router {
    // Auth state for middleware. When no public_url is configured the
    // issuer is derived from the bind address — but 0.0.0.0/:: are
    // bind-any addresses, not dialable URLs. They leak into
    // user-facing links (OAuth metadata, device verification_uri), so
    // map them to loopback.
    let issuer = cfg.server.public_url.clone().unwrap_or_else(|| {
        let host = match cfg.server.host.as_str() {
            "0.0.0.0" | "::" | "[::]" => "127.0.0.1",
            h => h,
        };
        format!("http://{}:{}", crate::display_host(host), cfg.server.port)
    });

    let auth_state = auth::AuthState {
        db: pool.clone(),
        public_url: issuer.clone(),
        required: cfg.auth.required,
    };

    let max_upload_bytes = cfg.attachments.max_file_bytes();

    // MCP StreamableHTTP service
    let db_for_mcp = pool.clone();
    let realtime_for_mcp = realtime.clone();
    let mut mcp_allowed_hosts: Vec<String> =
        vec!["localhost".into(), "127.0.0.1".into(), "::1".into()];

    // If public_url is set, allow its hostname through the DNS rebinding check
    // so reverse proxies (Tailscale funnel, nginx, etc.) can forward requests.
    if let Some(ref url) = cfg.server.public_url
        && let Ok(parsed) = url.parse::<axum::http::Uri>()
        && let Some(authority) = parsed.authority()
    {
        let host: String = authority.host().to_string();
        mcp_allowed_hosts.push(host);
    }

    let mcp_config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_max_request_body_bytes(mcp::max_request_body_bytes(max_upload_bytes))
        .with_allowed_hosts(mcp_allowed_hosts.clone());

    // LIF-262: attachment storage + upload guards. Bytes live in a
    // sidecar dir next to the database (content-addressed); the upload
    // routes and MCP upload_icon share one per-user limiter (30 / 10 min).
    let attachment_config = api::AttachmentConfig {
        max_bytes: max_upload_bytes,
    };
    let attachment_upload_limiter = Arc::new(api::AttachmentUploadLimiter::default());
    let upload_limiter_for_mcp = attachment_upload_limiter.clone();

    // rmcp's `Service::call` clones the service on every request. Keep
    // the service behind an `Arc` so Axum's clone boundary does not copy the
    // host allowlist (the SDK's `handle` method only needs `&self`).
    let mcp_service = Arc::new(StreamableHttpService::new(
        move || {
            Ok(
                mcp::LificMcp::with_realtime(db_for_mcp.clone(), realtime_for_mcp.clone())
                    .with_max_upload_bytes(max_upload_bytes)
                    .with_upload_limiter(upload_limiter_for_mcp.clone()),
            )
        },
        Arc::new(LocalSessionManager::default()),
        mcp_config,
    ));

    // Login rate limiter: 5 attempts per 15 minutes per identity
    let login_limiter = Arc::new(ratelimit::RateLimiter::new(
        5,
        std::time::Duration::from_secs(15 * 60),
    ));

    // LIF-449: repo-binding mutations are capped per user. The ceiling is
    // operator-configurable; `0` disables it for first-setup imports.
    let repo_binding_limiter = Arc::new(api::RepoBindingLimiter::from_per_hour(
        cfg.server.rate_limits.repo_binding_changes_per_hour,
    ));

    // Routes behind auth: REST API + MCP
    let mcp_public_url = cfg.server.public_url.clone();
    let mcp_allowed_hosts_for_links = mcp_allowed_hosts.clone();
    let authed_routes = api::router_with_attachment_store(
        pool.clone(),
        &cfg.server.cors_origins,
        attachment_store.clone(),
    );
    let authed_routes = authed_routes
        .route(
            "/mcp",
            any(move |mut request: Request<Body>| async move {
                // rmcp copies HTTP request extensions into the spawned tool
                // task's RequestContext. Keep identity bound to that request.
                let issue_links = mcp_issue_link_context(
                    mcp_public_url.as_deref(),
                    request.headers(),
                    &mcp_allowed_hosts_for_links,
                );

                if let Some(issue_links) = issue_links {
                    let auth_user = request
                        .extensions_mut()
                        .remove::<Option<db::models::AuthUser>>()
                        .unwrap_or(None);
                    request
                        .extensions_mut()
                        .insert(Arc::new(mcp::HttpRequestData {
                            user: auth_user,
                            issue_links,
                        }));
                }
                mcp_service.handle(request).await.into_response()
            }),
        )
        .layer(axum::Extension(realtime.clone()))
        .layer(axum::Extension(login_limiter))
        .layer(axum::Extension(trusted_proxies.clone()))
        .layer(axum::Extension(attachment_config))
        .layer(axum::Extension(attachment_upload_limiter))
        .layer(axum::Extension(repo_binding_limiter))
        .layer(axum::Extension(crate::webhooks::Policy::from_config(cfg)))
        .layer(axum::Extension(crate::config::AuthConfig::from_server(
            &cfg.auth,
            cfg.server.public_url.as_deref(),
        )))
        // LIF-406: the settings update path re-runs the startup reachability
        // guard before it may turn web auto-login on.
        .layer(axum::Extension(Reachability::from_config(cfg)))
        .layer(middleware::from_fn_with_state(
            auth_state,
            auth_middleware_wrapper,
        ))
        // Both cookie writes and login-free requests use this allowlist.
        .layer(axum::Extension(auth::BrowserOrigins(
            cfg.server.cors_origins.clone().into(),
        )))
        // LIF-583: outside the auth middleware so it can hand a credential-less
        // read of a published project to the anonymous budgets, and the
        // events socket can charge an anonymous connection against them.
        .layer(axum::Extension(Arc::new(api::AnonymousReads::new(
            trusted_proxies.clone(),
        ))));

    // OAuth client registration rate limiter: 10 clients per IP per hour.
    // /oauth/register is unauthenticated per RFC 7591; without this anyone
    // can flood the server with throwaway clients (LIF-64).
    let oauth_register_limiter = Arc::new(ratelimit::RateLimiter::new(
        10,
        std::time::Duration::from_secs(60 * 60),
    ));

    let oauth_state = oauth::OAuthState {
        db: pool.clone(),
        issuer,
        // LIF-287: an explicit public_url is advertised as-is; only a
        // bind-derived issuer may be replaced per-request by an
        // allowlisted Host header.
        issuer_is_explicit: cfg.server.public_url.is_some(),
        allowed_hosts: mcp_allowed_hosts.clone().into(),
        register_limiter: oauth_register_limiter,
        trusted_proxies,
        client_documents: Arc::new(oauth::cimd::HttpsSource),
    };

    let app = authed_routes.merge(oauth::router(oauth_state));
    // An upload ticket's URL is its own credential (the MCP files
    // extension's `credentials: "omit"`), so the route sits outside the auth
    // middleware.
    let app = app.merge(api::upload_tickets::router(
        pool,
        attachment_store,
        realtime,
    ));
    with_compression(
        app.fallback(frontend_fallback)
            // Top-level CORS layer.
            //
            // This wraps EVERYTHING (REST API, /mcp, OAuth, frontend). Two
            // things matter here:
            //
            // 1. `CorsLayer` intercepts OPTIONS preflight requests and
            //    short-circuits them with a 204 — they never reach the auth
            //    middleware. Without this, browser MCP clients like Claude
            //    Web get their preflight rejected with 401 and the actual
            //    POST is never sent.
            //
            // 2. We expose MCP-specific headers (`mcp-session-id`,
            //    `www-authenticate`) and accept the request headers MCP
            //    clients send (`mcp-protocol-version`, `mcp-session-id`,
            //    `last-event-id` for SSE resumption).
            //
            // This is the only CORS layer. Keeping it outside the merged router
            // gives REST, MCP, OAuth, and fallback routes one
            // equivalent policy boundary instead of wrapping every API route.
            .layer(build_global_cors(cfg))
            .layer(axum::extract::DefaultBodyLimit::max(2 * 1024 * 1024)) // 2 MB
            // Gzip compression for text responses. The embedded
            // frontend ships a ~1 MB JS bundle that was previously served
            // raw — uncompressed it took ~6-9s to transfer over the
            // tailnet, blocking first paint (and everything behind it).
            // Compression's DefaultPredicate already skips SSE
            // (text/event-stream — so MCP streaming is untouched), gRPC,
            // already-compressed images, and bodies under 32 bytes.
            .layer(middleware::from_fn(add_security_headers)),
    )
}

async fn frontend_fallback(request: Request<Body>) -> Response {
    // Removed MCP paths must not become SPA pages or authenticate credentials.
    if request.uri().path().starts_with("/mcp/") {
        return StatusCode::NOT_FOUND.into_response();
    }
    match *request.method() {
        Method::GET | Method::HEAD => {
            let head = request.method() == Method::HEAD;
            let mut response = serve_frontend(request.uri(), request.headers());
            if head {
                *response.body_mut() = Body::empty();
            }
            response
        }
        _ => (
            StatusCode::METHOD_NOT_ALLOWED,
            [(header::ALLOW, "GET,HEAD")],
        )
            .into_response(),
    }
}

/// Apply compression once around the completed router instead of asking
/// `Router::layer` to clone and install a wrapper on every route. The web UI
/// is compressed at build time and passes through as it is.
///
/// Replies get gzip only. A brotli encoder allocates up to 13 MB for one long
/// issue list where gzip needs 0.3 MB, and the reply is only 4% smaller.
pub(crate) fn with_compression(app: Router) -> Router {
    Router::new().fallback_service(
        Compression::new(app)
            .no_br()
            .quality(CompressionLevel::Precise(4))
            .compress_when(DefaultPredicate::new().and(
                |_: StatusCode, _: Version, _: &HeaderMap, extensions: &Extensions| {
                    extensions.get::<web_assets::EncodingSettled>().is_none()
                },
            )),
    )
}

/// `lific start`: bring up the HTTP server for `cfg` and serve until a
/// shutdown signal arrives.
pub async fn run(cfg: &Config) -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| format!("lific={}", cfg.log.level).into()),
        )
        .init();

    for warning in cfg.server.removed_setting_warnings() {
        warn!("{warning}");
    }

    // Parse trusted proxy CIDRs once at startup. Invalid entries must
    // stop the server rather than quietly disabling the trust boundary
    // around client-IP rate-limit and audit keys.
    let trusted_proxies = Arc::<[ratelimit::IpNetwork]>::from(
        cfg.server
            .trusted_proxy_ranges()
            .map_err(|error| format!("invalid server.trusted_proxies: {error}"))?,
    );

    // LIF-294: guard rails for auth-optional mode. Refuse outright
    // when the instance says it's publicly reachable; shout otherwise
    // (the default bind is 0.0.0.0 — the whole LAN can reach it).
    //
    // LIF-406: "publicly reachable" is [`Reachability`]'s question, not a
    // bind-host string comparison, so a loopback bind behind a public reverse
    // proxy is refused here too rather than sailing through.
    let reachability = Reachability::from_config(cfg);
    if !cfg.auth.required {
        if let Some(exposure) = reachability.public_exposure() {
            return Err(format!(
                "refusing to start: [auth] required = false (login-free mode) while \
                 {exposure}. Anyone who can reach this instance can administer it. \
                 Re-enable auth, bind to 127.0.0.1, or remove the public URL."
            )
            .into());
        }
        warn!(
            host = %cfg.server.host,
            "{} ([auth] required = false)",
            config::login_free_caution()
        );
    }

    let pool = db::open(&cfg.database.path)?;
    let unsupported_key_formats = auth::unsupported_api_key_format_count(&pool)?;
    if unsupported_key_formats > 0 {
        warn!(
            unsupported_key_formats,
            "API key records with an unsupported format cannot authenticate. Check `lific key list`; rotate before reuse only for integrations that still need credentials."
        );
    }
    info!(path = %cfg.database.path.display(), "database ready");

    // Seed the instance-settings row on first run, taking the initial
    // signup policy from TOML. Once seeded, the DB row is authoritative
    // and admins edit it live via the UI/CLI (LIF-210).
    {
        // Both writes happen once in an instance's life. Looking first lets an
        // ordinary start get by without a write connection.
        let conn = pool.read()?;
        let first_start = !db::queries::settings::is_seeded(&conn)?
            || db::queries::access_losses::any_unlogged(&conn)?;
        drop(conn);
        if first_start {
            let conn = pool.write()?;
            db::queries::settings::ensure(&conn, cfg.auth.allow_signup)?;

            // LIF-518: name, once, everyone the 3.0 upgrade left without a role
            // in a project they could reach before.
            let losses = db::queries::access_losses::take_unlogged(&conn)?;
            if !losses.is_empty() {
                warn!(
                    users_projects = losses.len(),
                    "project roles are now enforced on every instance. These users could reach \
                     these projects before and hold no role in them now. Restore anyone who \
                     needs access with `lific member add --project <PROJECT> --user <name> --role \
                     maintainer`; `lific doctor` lists whoever is still left out."
                );
                for line in db::queries::access_losses::summarize(&losses) {
                    warn!("lost project access: {line}");
                }
            }
        }

        // LIF-215: single-user web auto-login hands an admin session to
        // anyone who can load the page. It shares login-free mode's
        // threat model, so it gets the same guard rail (PR #23 review):
        // refuse outright when the instance is publicly reachable — the
        // [auth] required check above doesn't see this DB flag, and a
        // stale or toggled flag must not turn a reachable instance into
        // passwordless admin. On a genuinely local instance with an https
        // public_url on a private network, keep the loud warning.
        let auto_login = db::queries::settings::get(&*pool.read()?)?.web_auto_login;
        if auto_login && let Some(exposure) = reachability.public_exposure() {
            return Err(format!(
                "refusing to start: single-user web auto-login is enabled while \
                 {exposure}. Anyone who can reach this instance gets an admin \
                 session without a password. Disable web auto-login in the \
                 instance settings, bind to 127.0.0.1, or remove the public URL."
            )
            .into());
        }
        if auto_login
            && cfg
                .server
                .public_url
                .as_deref()
                .is_some_and(|u| u.trim().to_ascii_lowercase().starts_with("https://"))
        {
            warn!(
                "web_auto_login is ENABLED while public_url is https — anyone who can \
                 reach this instance gets an admin session without a password. Only \
                 enable single-user mode on a private/local instance."
            );
        }
    }

    // Auto-generate a key if none exist and no human operator exists
    // yet (LIFIC-9: once a human exists we stop auto-minting the
    // unbound "default" key — keys are minted on demand). The three
    // branches are mutually exclusive by construction:
    //   1. empty bootstrap (no human, no keys) → mint the default key
    //   2. human present, still no keys → passwordless mode
    //   3. keys exist → plain count
    if auth::should_mint_initial_key(&pool) {
        let key = auth::create_api_key(&pool, "default", None)?;
        info!("no API keys found, auto-generated initial key");
        print_initial_key(&key);
    } else if !auth::has_any_keys(&pool) {
        // A human operator exists (should_mint was false for lack of
        // keys alone) but no key has been created yet: keys are minted
        // on demand via `lific key create`.
        info!(
            "human operator present — passwordless mode; mint keys on demand with `lific key create`"
        );
    } else {
        let count = auth::list_api_keys(&pool)?
            .iter()
            .filter(|k| !k.revoked)
            .count();
        info!(active_keys = count, "API key auth enabled");
    }

    backup::start_scheduler(cfg, pool.clone());

    // Empty the trash on a schedule (LIF-438). A delete is a tombstone now, so
    // something has to collect them once they are past the recovery window.
    // The same sweep expires agent read telemetry (LIF-541).
    crate::retention::start_retention_task(pool.clone(), cfg.retention.trash_days);
    crate::webhooks::start(pool.clone(), crate::webhooks::Policy::from_config(cfg));

    // LIF-541: MCP reads are buffered in memory; write them out a few seconds
    // later.
    db::agent_reads::start_flush_task(pool.clone());

    // Give back what a burst of requests left in memory once it is over.
    db::quiet::start_task(pool.clone());

    // Return long-idle active issues to todo once a day (LIF-494). The
    // threshold is an instance setting read on each run; 0 turns it off.
    crate::stale_active::start_task(pool.clone());

    // Sweep abandoned (unlinked) attachments hourly. Share the store with the
    // request router so its operation lock covers both upload and GC paths.
    let attachment_store = storage::AttachmentStore::from_db_path(&cfg.database.path);
    let gc_attachment_store = attachment_store.clone();
    storage::start_gc_task(pool.clone(), gc_attachment_store);

    let app = build_app_with_store(
        cfg,
        pool.clone(),
        realtime::RealtimeHub::new(),
        trusted_proxies,
        attachment_store,
    );

    let addr = format!("{}:{}", cfg.server.host, cfg.server.port);
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    info!(addr = %addr, "lific server started (REST + MCP + OAuth at /mcp)");
    // Under the Windows service supervisor, report that the port is ours.
    crate::cli::service::windows::notify_ready();

    let shutdown_pool = pool.clone();
    let server = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal(shutdown_pool));
    server.await?;
    // LIF-541: reads recorded by requests that finished during the graceful
    // drain, after the shutdown hook's own flush.
    db::agent_reads::flush_blocking(&pool).await;
    Ok(())
}

/// Print the one-time initial API key. No box-drawing: keys are longer than
/// any fixed-width frame (the old box rendered broken), and plain lines are
/// easier to copy.
fn print_initial_key(key: &str) {
    println!();
    println!("  Initial API key — save it now, it will not be shown again:");
    println!();
    println!("    {key}");
    println!();
    println!("  Use it as: Authorization: Bearer <key>");
    println!();
}

/// Build the top-level CORS layer applied to the entire app.
///
/// Browser MCP clients can discover a password-protected server from any
/// origin by default. In login-free mode a request without credentials is
/// privileged, so cross-origin access always requires an explicit grant.
///
/// Methods, request headers, and exposed response headers are all configured
/// for the union of REST + MCP needs. Notably we accept the MCP transport
/// headers (`mcp-protocol-version`, `mcp-session-id`, `last-event-id`,
/// `mcp-method`, `mcp-name`) and
/// expose `mcp-session-id` and `www-authenticate` so MCP clients can read
/// the session id back and so 401 responses surface the resource metadata.
fn build_global_cors(cfg: &Config) -> CorsLayer {
    let cors_origins = &cfg.server.cors_origins;
    if !cfg.auth.required && cors_origins.is_empty() {
        return CorsLayer::new();
    }

    let layer = CorsLayer::new()
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PATCH,
            Method::PUT,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            header::ACCEPT,
            HeaderName::from_static("mcp-protocol-version"),
            HeaderName::from_static("mcp-session-id"),
            HeaderName::from_static("last-event-id"),
            // MCP 2026-07-28 routing headers. No tool promotes an argument
            // with `x-mcp-header`, so no `Mcp-Param-*` header is ever sent.
            HeaderName::from_static("mcp-method"),
            HeaderName::from_static("mcp-name"),
            // LIF-526: idempotent creates.
            HeaderName::from_static(crate::api::idempotency::KEY_HEADER),
            HeaderName::from_static(crate::api::project_groups::EXPECTED_USER_HEADER),
        ])
        .expose_headers([
            header::WWW_AUTHENTICATE,
            HeaderName::from_static("mcp-session-id"),
            // LIF-421: comment paging metadata. See `api::comments`.
            HeaderName::from_static(crate::api::comments::HAS_MORE_HEADER),
            HeaderName::from_static(crate::api::comments::NEXT_OFFSET_HEADER),
            HeaderName::from_static(crate::api::comments::RETURNED_HEADER),
            HeaderName::from_static(crate::api::comments::NEXT_CURSOR_AT_HEADER),
            HeaderName::from_static(crate::api::comments::NEXT_CURSOR_ID_HEADER),
            HeaderName::from_static(crate::api::idempotency::REPLAYED_HEADER),
        ])
        .max_age(std::time::Duration::from_secs(86400));

    if cors_origins.is_empty() {
        layer.allow_origin(Any)
    } else {
        let origins: Vec<HeaderValue> = cors_origins
            .iter()
            .filter(|o| cfg.auth.required || o.as_str() != "null")
            .filter_map(|o| o.parse().ok())
            .collect();
        assert!(
            !origins.contains(&HeaderValue::from_static("*")),
            "Wildcard origin (`*`) cannot be passed to configured cors_origins"
        );
        layer.allow_origin(AllowOrigin::predicate(move |origin, _| {
            origins.contains(origin)
        }))
    }
}

/// Stdio proxies ask for bytes in the MCP result because their client cannot
/// use the HTTP backend's authenticated download URL directly.
fn mcp_issue_link_context(
    public_url: Option<&str>,
    headers: &HeaderMap,
    allowed_hosts: &[String],
) -> Option<links::IssueLinkContext> {
    if headers
        .get(mcp::INLINE_ATTACHMENT_HEADER)
        .is_some_and(|value| value == "1")
    {
        return None;
    }
    links::IssueLinkContext::for_http_request(
        public_url,
        headers
            .get(header::HOST)
            .and_then(|value| value.to_str().ok()),
        allowed_hosts,
    )
}

/// Public routes skip credential validation, but auto-login can still
/// create an administrator session, so retain the login-free browser gate.
async fn auth_middleware_wrapper(
    state: axum::extract::State<auth::AuthState>,
    request: Request<Body>,
    next: middleware::Next,
) -> axum::response::Response {
    if skips_auth_middleware(request.uri().path()) {
        if let Err(error) = state.check_login_free_request(&request) {
            return error.into_response();
        }
        return next.run(request).await;
    }
    auth::require_api_key(state, request, next).await
}

fn skips_auth_middleware(path: &str) -> bool {
    matches!(
        path,
        "/api/health"
            | "/api/instance"
            | "/api/auth/signup"
            | "/api/auth/login"
            | "/api/auth/auto-login"
            | "/api/events/ws"
            | "/register"
            | "/authorize"
            | "/token"
            | "/revoke"
    ) || path.starts_with("/.well-known/")
        || path.starts_with("/oauth/")
}

/// Wait for SIGINT/SIGTERM, then checkpoint WAL before shutting down.
async fn shutdown_signal(pool: db::DbPool) {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("failed to install Ctrl+C handler");
    };

    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("failed to install SIGTERM handler")
            .recv()
            .await;
    };

    // Windows has no SIGTERM. A server run by the Windows service supervisor
    // is stopped through a named event instead; any other server never
    // resolves this.
    #[cfg(not(unix))]
    let terminate = crate::cli::service::windows::stop_requested();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }

    info!("shutdown signal received, checkpointing WAL...");
    // LIF-541: best-effort, so buffered agent reads reach the WAL before it
    // is checkpointed.
    db::agent_reads::flush_blocking(&pool).await;
    backup::checkpoint_wal(&pool);
    info!("shutdown complete");
}

#[cfg(test)]
mod reachability_tests {
    use super::*;

    fn reach(host: &str, public_url: Option<&str>) -> Reachability {
        Reachability {
            host: host.to_string(),
            public_url: public_url.map(str::to_string),
        }
    }

    /// The setups LIF-406 must keep working: a genuinely local instance,
    /// with no public URL or one that names the same machine or a private
    /// network. These are the login-free installs the guard rails exist to
    /// permit.
    #[test]
    fn a_local_instance_is_not_exposed() {
        for (host, url) in [
            ("127.0.0.1", None),
            ("localhost", None),
            ("::1", None),
            ("127.0.0.1", Some("http://127.0.0.1:3456")),
            ("127.0.0.1", Some("http://localhost:3456")),
            ("127.0.0.1", Some("http://[::1]:3456")),
            ("127.0.0.1", Some("https://10.0.0.5")),
            ("127.0.0.1", Some("https://192.168.1.20:3456")),
            ("127.0.0.1", Some("https://nas.local")),
            ("127.0.0.1", Some("https://lific.home.arpa")),
            ("127.0.0.1", Some("   ")),
        ] {
            assert_eq!(
                reach(host, url).public_exposure(),
                None,
                "host={host} public_url={url:?} should count as local"
            );
        }
    }

    /// The bind-host half of the guard, unchanged from LIF-294.
    #[test]
    fn a_non_loopback_bind_is_exposed() {
        for host in ["0.0.0.0", "::", "192.168.1.10", "not-an-address"] {
            let exposure = reach(host, None).public_exposure().unwrap_or_default();
            assert!(
                exposure.contains("[server] host"),
                "host={host} should be refused on the bind: {exposure:?}"
            );
        }
    }

    /// The hole LIF-406 closes: production binds loopback and is published to
    /// the internet by Tailscale Funnel, which the old bind-host-only check
    /// waved through.
    #[test]
    fn a_loopback_bind_behind_a_public_url_is_exposed() {
        for url in [
            "https://magi.tailb93ac8.ts.net",
            "https://lific.example.com/lific",
            "http://203.0.113.10:3456",
            "https://[2606:4700:4700::1111]",
            // No authority to read, so it cannot be assumed local.
            "lific.example.com",
        ] {
            let exposure = reach("127.0.0.1", Some(url))
                .public_exposure()
                .unwrap_or_default();
            assert!(
                exposure.contains("public_url"),
                "public_url={url} should be refused: {exposure:?}"
            );
        }
    }

    #[test]
    fn from_config_reads_both_halves() {
        let mut cfg = Config::default();
        cfg.server.host = "127.0.0.1".into();
        cfg.server.public_url = Some("https://lific.example.com".into());
        let r = Reachability::from_config(&cfg);
        assert_eq!(r.host, "127.0.0.1");
        assert_eq!(r.public_url.as_deref(), Some("https://lific.example.com"));
        assert!(r.public_exposure().is_some());
    }
}

#[cfg(test)]
mod cors_tests {
    use super::*;
    use crate::{db, realtime, storage};
    use axum::routing::post;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    fn password_cors(origins: &[String]) -> CorsLayer {
        let mut cfg = Config::default();
        cfg.auth.required = true;
        cfg.server.cors_origins = origins.to_vec();
        build_global_cors(&cfg)
    }

    #[test]
    fn websocket_path_skips_header_auth_middleware() {
        assert!(skips_auth_middleware("/api/events/ws"));
        assert!(!skips_auth_middleware("/api/issues"));
    }

    /// Build a minimal /mcp router behind an auth gate identical in spirit to
    /// the real one (returns 401 if Authorization is missing), wrapped with
    /// our global CORS layer.
    fn app_with_cors(origins: &[String]) -> Router {
        let inner = Router::new().route(
            "/mcp",
            post(|headers: axum::http::HeaderMap| async move {
                if headers.get(header::AUTHORIZATION).is_none() {
                    return (StatusCode::UNAUTHORIZED, "missing auth").into_response();
                }
                (StatusCode::OK, "ok").into_response()
            }),
        );
        inner.layer(password_cors(origins))
    }

    /// REST responses use the same top-level CORS policy as MCP responses.
    /// Keep the custom paging headers and authentication challenge visible to
    /// browser clients when the API router is composed into the full app.
    fn rest_app_with_cors(origins: &[String]) -> Router {
        let inner = Router::new().route(
            "/api/issues/1/comments",
            post(|| async {
                let mut response = StatusCode::UNAUTHORIZED.into_response();
                let headers = response.headers_mut();
                headers.insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
                headers.insert(
                    HeaderName::from_static(crate::api::comments::HAS_MORE_HEADER),
                    HeaderValue::from_static("false"),
                );
                headers.insert(
                    HeaderName::from_static(crate::api::comments::NEXT_OFFSET_HEADER),
                    HeaderValue::from_static("0"),
                );
                response
            }),
        );
        inner.layer(password_cors(origins))
    }

    /// A browser MCP client (Claude Web) issues a CORS preflight before the
    /// authenticated POST. That preflight must succeed WITHOUT any
    /// Authorization header — otherwise the browser blocks the real request
    /// and the user sees "Authorization with the MCP server failed".
    #[tokio::test]
    async fn cors_preflight_to_mcp_bypasses_auth() {
        let app = app_with_cors(&[]);

        let req = Request::builder()
            .method(Method::OPTIONS)
            .uri("/mcp")
            .header("origin", "https://claude.ai")
            .header("access-control-request-method", "POST")
            .header(
                "access-control-request-headers",
                "authorization,content-type",
            )
            .body(Body::empty())
            .unwrap();

        let res = app.oneshot(req).await.unwrap();

        // tower-http returns 200 OK for valid preflights (not 204, but either
        // is RFC-compliant). The critical thing is NOT 401.
        assert!(
            res.status().is_success(),
            "preflight should succeed without auth, got {}",
            res.status()
        );

        let headers = res.headers();
        assert_eq!(
            headers
                .get("access-control-allow-origin")
                .and_then(|v| v.to_str().ok()),
            Some("*"),
            "password mode allows browser MCP discovery by default"
        );

        let allow_methods = headers
            .get("access-control-allow-methods")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            allow_methods.contains("POST"),
            "POST must be in allowed methods, got: {allow_methods}"
        );
        assert!(
            allow_methods.contains("PATCH"),
            "PATCH must be in allowed methods, got: {allow_methods}"
        );

        let allow_headers = headers
            .get("access-control-allow-headers")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        assert!(
            allow_headers.contains("authorization"),
            "authorization must be allowed, got: {allow_headers}"
        );
        assert!(
            allow_headers.contains("mcp-session-id"),
            "mcp-session-id must be allowed, got: {allow_headers}"
        );
    }

    /// Real (post-preflight) requests still go through normal auth — CORS
    /// doesn't bypass the auth middleware for the actual call.
    #[tokio::test]
    async fn cors_does_not_bypass_auth_on_real_request() {
        let app = app_with_cors(&[]);

        let req = Request::builder()
            .method(Method::POST)
            .uri("/mcp")
            .header("origin", "https://claude.ai")
            .body(Body::empty())
            .unwrap();

        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }

    /// When configured with an explicit origin list, only those origins
    /// receive an Access-Control-Allow-Origin header echoing them back.
    #[tokio::test]
    async fn explicit_origins_are_allowlisted() {
        let app = app_with_cors(&[
            "https://claude.ai".to_string(),
            "invalid\norigin".to_string(),
        ]);

        let req = Request::builder()
            .method(Method::OPTIONS)
            .uri("/mcp")
            .header("origin", "https://claude.ai")
            .header("access-control-request-method", "POST")
            .body(Body::empty())
            .unwrap();

        let res = app.clone().oneshot(req).await.unwrap();
        assert!(res.status().is_success());
        assert_eq!(
            res.headers()
                .get("access-control-allow-origin")
                .and_then(|v| v.to_str().ok()),
            Some("https://claude.ai")
        );

        let req = Request::builder()
            .method(Method::OPTIONS)
            .uri("/mcp")
            .header("origin", "https://evil.example")
            .header("access-control-request-method", "POST")
            .body(Body::empty())
            .unwrap();

        let res = app.oneshot(req).await.unwrap();
        assert!(!res.headers().contains_key("access-control-allow-origin"));
    }

    #[test]
    #[should_panic(expected = "Wildcard origin (`*`)")]
    fn configured_wildcard_origin_keeps_rejection() {
        let _ = password_cors(&["*".to_string()]);
    }

    /// MCP responses must expose the session id header so the client can
    /// read it back — without `Access-Control-Expose-Headers`, browser
    /// JS can't see custom response headers cross-origin.
    #[tokio::test]
    async fn mcp_session_id_is_exposed() {
        // We make a synthetic GET that returns 200 with a header. The
        // preflight response also carries the expose-headers field, so we
        // check it there for simplicity.
        let app = app_with_cors(&[]);

        let req = Request::builder()
            .method(Method::OPTIONS)
            .uri("/mcp")
            .header("origin", "https://claude.ai")
            .header("access-control-request-method", "POST")
            .body(Body::empty())
            .unwrap();

        let res = app.oneshot(req).await.unwrap();
        // Expose-Headers is sent on actual responses, not preflight, in tower-http.
        // So instead, fire a real (failing) request and check exposed headers.
        let _ = res.into_body().collect().await;

        let app = app_with_cors(&[]);
        let req = Request::builder()
            .method(Method::POST)
            .uri("/mcp")
            .header("origin", "https://claude.ai")
            .body(Body::empty())
            .unwrap();
        let res = app.oneshot(req).await.unwrap();
        let expose = res
            .headers()
            .get("access-control-expose-headers")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        assert!(
            expose.contains("mcp-session-id"),
            "mcp-session-id must be exposed, got: {expose}"
        );
        assert!(
            expose.contains("www-authenticate"),
            "www-authenticate must be exposed, got: {expose}"
        );
    }

    #[tokio::test]
    async fn rest_metadata_and_auth_headers_are_cors_visible() {
        let app = rest_app_with_cors(&[]);

        let preflight = Request::builder()
            .method(Method::OPTIONS)
            .uri("/api/issues/1/comments")
            .header("origin", "https://app.example")
            .header("access-control-request-method", "POST")
            .header(
                "access-control-request-headers",
                "authorization,content-type,x-lific-expected-user",
            )
            .body(Body::empty())
            .unwrap();
        let response = app.clone().oneshot(preflight).await.unwrap();
        assert!(response.status().is_success());
        let allowed = response
            .headers()
            .get("access-control-allow-headers")
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        assert!(allowed.contains("authorization"));
        assert!(allowed.contains("content-type"));
        assert!(allowed.contains(crate::api::project_groups::EXPECTED_USER_HEADER));

        let request = Request::builder()
            .method(Method::POST)
            .uri("/api/issues/1/comments")
            .header("origin", "https://app.example")
            .header("authorization", "Bearer test")
            .body(Body::empty())
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let exposed = response
            .headers()
            .get("access-control-expose-headers")
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        assert!(exposed.contains("www-authenticate"));
        assert!(exposed.contains(crate::api::comments::HAS_MORE_HEADER));
        assert!(exposed.contains(crate::api::comments::NEXT_OFFSET_HEADER));
    }

    /// Production assembles one global CORS layer around every route family.
    /// Preflights must therefore remain independent of whether the request is
    /// handled by REST, authenticated MCP, or the fallback.
    #[tokio::test]
    async fn production_cors_covers_all_route_surfaces() {
        let pool = db::open_memory().expect("test db");
        let store_guard = tempfile::tempdir().expect("attachment tempdir");
        let mut cfg = Config::default();
        cfg.auth.required = true;
        cfg.server.cors_origins = vec!["https://client.example".into()];
        let trusted_proxies = Arc::<[ratelimit::IpNetwork]>::from(
            cfg.server.trusted_proxy_ranges().expect("proxy ranges"),
        );
        let app = build_app_with_store(
            &cfg,
            pool,
            realtime::RealtimeHub::new(),
            trusted_proxies,
            storage::AttachmentStore::new(store_guard.path().to_path_buf()),
        );

        for (uri, requested_method) in [
            ("/api/health", "GET"),
            ("/mcp", "POST"),
            ("/not-a-route", "GET"),
        ] {
            let response = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(Method::OPTIONS)
                        .uri(uri)
                        .header("origin", "https://client.example")
                        .header("access-control-request-method", requested_method)
                        .header("access-control-request-headers", "authorization")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();

            assert!(
                response.status().is_success(),
                "preflight for {uri} should succeed, got {}",
                response.status()
            );
            assert_eq!(
                response
                    .headers()
                    .get("access-control-allow-origin")
                    .and_then(|value| value.to_str().ok()),
                Some("https://client.example"),
                "preflight for {uri} lost the configured origin"
            );
        }
    }
}

#[cfg(test)]
mod compression_tests {
    use super::*;
    use axum::{
        body::Body,
        http::header::{ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_TYPE, VARY},
        response::Response,
        routing::get,
    };
    use tower::ServiceExt;

    fn app() -> Router {
        let body = "compression middleware should preserve response semantics ".repeat(4);
        let sse_body = body.clone();
        let encoded_body = body.clone();
        with_compression(
            Router::new()
                .route(
                    "/text",
                    get(move || {
                        let body = body.clone();
                        async move { ([(CONTENT_TYPE, "text/plain")], body) }
                    }),
                )
                .route(
                    "/sse",
                    get(move || {
                        let body = sse_body.clone();
                        async move { ([(CONTENT_TYPE, "text/event-stream")], body) }
                    }),
                )
                .route(
                    "/encoded",
                    get(move || {
                        let body = encoded_body.clone();
                        async move {
                            Response::builder()
                                .header(CONTENT_TYPE, "text/plain")
                                .header(CONTENT_ENCODING, "gzip")
                                .body(Body::from(body))
                                .unwrap()
                        }
                    }),
                ),
        )
    }

    async fn get_response(app: &Router, path: &str, accept_encoding: &str) -> Response {
        app.clone()
            .oneshot(
                Request::builder()
                    .uri(path)
                    .header(ACCEPT_ENCODING, accept_encoding)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn shared_boundary_negotiates_gzip() {
        let app = app();

        // The second is what a browser sends.
        for (accepted, encoding) in [
            ("gzip", Some("gzip")),
            ("gzip, deflate, br, zstd", Some("gzip")),
            ("br", None),
        ] {
            let response = get_response(&app, "/text", accepted).await;
            assert_eq!(
                response
                    .headers()
                    .get(CONTENT_ENCODING)
                    .and_then(|value| value.to_str().ok()),
                encoding,
                "{accepted}"
            );
            assert_eq!(
                response
                    .headers()
                    .get(VARY)
                    .and_then(|value| value.to_str().ok()),
                Some("accept-encoding")
            );
        }
    }

    /// Every reply being sent holds its own encoder, so what one costs decides
    /// what a busy server costs.
    #[test]
    fn compressing_a_long_reply_needs_little_memory() {
        use http_body_util::BodyExt;
        use std::fmt::Write;

        let mut body = String::new();
        for n in 0..20_000 {
            write!(body, "{{\"id\":{n},\"title\":\"issue {}\"}},", n * 7919).unwrap();
        }
        let app = with_compression(Router::new().route(
            "/list",
            get(move || {
                let body = body.clone();
                async move { ([(CONTENT_TYPE, "application/json")], body) }
            }),
        ));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let mut response = runtime.block_on(get_response(&app, "/list", "gzip, deflate, br, zstd"));
        assert!(response.headers().contains_key(CONTENT_ENCODING));

        let used = crate::storage::test_alloc::measure(|| {
            runtime.block_on(async {
                while let Some(frame) = response.body_mut().frame().await {
                    frame.unwrap();
                }
            });
        });
        assert!(
            used.allocated_bytes < 2 * 1024 * 1024,
            "one compressed reply allocated {used:?}"
        );
    }

    #[tokio::test]
    async fn shared_boundary_skips_sse_and_existing_encoding() {
        let app = app();

        for path in ["/sse", "/encoded"] {
            let response = get_response(&app, path, "br, gzip").await;
            assert_eq!(
                response
                    .headers()
                    .get(CONTENT_ENCODING)
                    .and_then(|value| value.to_str().ok()),
                (path == "/encoded").then_some("gzip")
            );
        }
    }
}

#[cfg(test)]
mod frontend_security_headers_tests {
    use super::*;
    use tower::ServiceExt;

    #[tokio::test]
    async fn frontend_responses_cannot_be_framed_or_mime_sniffed() {
        let app = Router::new()
            .fallback(frontend_fallback)
            .layer(middleware::from_fn(add_security_headers));
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/public/PUB")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let headers = response.headers();

        assert_eq!(
            headers
                .get(header::X_FRAME_OPTIONS)
                .and_then(|v| v.to_str().ok()),
            Some("DENY")
        );
        assert_eq!(
            headers
                .get(header::X_CONTENT_TYPE_OPTIONS)
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
        assert_eq!(
            headers
                .get(header::CONTENT_SECURITY_POLICY)
                .and_then(|v| v.to_str().ok()),
            Some("frame-ancestors 'none'; base-uri 'self'; object-src 'none'")
        );
        assert_eq!(
            headers
                .get(header::REFERRER_POLICY)
                .and_then(|v| v.to_str().ok()),
            Some("no-referrer")
        );
        assert_eq!(
            headers
                .get("cross-origin-resource-policy")
                .and_then(|v| v.to_str().ok()),
            Some("same-origin")
        );
    }
}

#[cfg(test)]
mod public_read_tests;

#[cfg(test)]
mod login_free_tests;

#[cfg(test)]
mod authenticated_mcp_tests {
    use super::*;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    #[derive(Clone)]
    struct McpClient {
        app: Router,
        key: String,
    }

    impl McpClient {
        fn new(pool: db::DbPool, user_id: Option<i64>) -> Self {
            let key =
                auth::create_api_key(&pool, &format!("test-client-{user_id:?}"), user_id).unwrap();
            let mut cfg = Config::default();
            cfg.auth.required = true;
            Self {
                app: build_app(&cfg, pool, realtime::RealtimeHub::new(), Arc::from([])),
                key,
            }
        }

        async fn oneshot(
            self,
            mut request: Request<Body>,
        ) -> Result<Response, std::convert::Infallible> {
            request.headers_mut().insert(
                header::AUTHORIZATION,
                format!("Bearer {}", self.key).parse().unwrap(),
            );
            self.app.oneshot(request).await
        }
    }

    pub(super) fn initialize_body() -> Body {
        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "test", "version": "1"}
            }
        });
        Body::from(serde_json::to_vec(&body).unwrap())
    }

    #[tokio::test]
    async fn bearer_header_serves_mcp() {
        let pool = db::open_memory().unwrap();
        let router = McpClient::new(pool, None);

        let req = Request::builder()
            .method(Method::POST)
            .uri("/mcp")
            .header("host", "localhost")
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .body(initialize_body())
            .unwrap();

        let res = router.oneshot(req).await.unwrap();
        assert_eq!(
            res.status(),
            StatusCode::OK,
            "MCP initialize must succeed with a bearer header"
        );
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let val: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert!(
            val["result"]["serverInfo"].is_object(),
            "expected an initialize result, got: {val}"
        );
    }

    fn router_with_project() -> McpClient {
        let pool = db::open_memory().unwrap();
        {
            let conn = pool.write().unwrap();
            db::queries::users::create_passwordless_admin(&conn, "Operator").unwrap();
            db::queries::create_project(
                &conn,
                &db::models::CreateProject {
                    name: "Protocol project".into(),
                    identifier: "PRO".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        }
        McpClient::new(pool, None)
    }

    /// POST one JSON-RPC message the way a stateless client does: no session
    /// id, the version in a header, and the 2026-07-28 routing headers when
    /// the client speaks that revision.
    async fn post_mcp(
        router: &McpClient,
        version: &str,
        body: serde_json::Value,
    ) -> serde_json::Value {
        let mut req = Request::builder()
            .method(Method::POST)
            .uri("/mcp")
            .header("host", "localhost")
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", version);
        if version >= "2026-07-28" {
            req = req.header("Mcp-Method", body["method"].as_str().unwrap());
            if let Some(name) = body["params"]["name"].as_str() {
                req = req.header("Mcp-Name", name);
            }
        }
        let res = router
            .clone()
            .oneshot(req.body(Body::from(body.to_string())).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(status, StatusCode::OK, "{value}");
        assert!(value.get("error").is_none(), "{value}");
        value
    }

    fn assert_project_listed(call: &serde_json::Value) {
        assert_ne!(call["result"]["isError"], true, "{call}");
        let text = call["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("Protocol project"), "{text}");
    }

    #[tokio::test]
    async fn an_issue_resource_reads_as_the_http_caller() {
        let router = router_with_project();
        let created = post_mcp(
            &router,
            "2025-06-18",
            serde_json::json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": {"name": "create_issue", "arguments": {"project": "PRO", "title": "Over HTTP"}}
            }),
        )
        .await;
        assert_ne!(created["result"]["isError"], true, "{created}");
        let read = post_mcp(
            &router,
            "2025-06-18",
            serde_json::json!({
                "jsonrpc": "2.0", "id": 2, "method": "resources/read",
                "params": {"uri": "lific://PRO/issues/PRO-1"}
            }),
        )
        .await;
        let text = read["result"]["contents"][0]["text"].as_str().unwrap();
        assert!(text.contains("Over HTTP"), "{read}");
    }

    #[tokio::test]
    async fn a_2025_03_26_client_initializes_lists_and_calls_over_http() {
        let router = router_with_project();
        let init = post_mcp(
            &router,
            "2025-03-26",
            serde_json::json!({
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {
                    "protocolVersion": "2025-03-26",
                    "capabilities": {},
                    "clientInfo": {"name": "legacy-client", "version": "1"}
                }
            }),
        )
        .await;
        assert_eq!(init["result"]["protocolVersion"], "2025-03-26", "{init}");

        let list = post_mcp(
            &router,
            "2025-03-26",
            serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}),
        )
        .await;
        assert!(list["result"]["tools"].as_array().unwrap().len() > 1);

        let call = post_mcp(
            &router,
            "2025-03-26",
            serde_json::json!({
                "jsonrpc": "2.0", "id": 3, "method": "tools/call",
                "params": {"name": "list_resources", "arguments": {"resource_type": "project"}}
            }),
        )
        .await;
        assert_project_listed(&call);
        assert!(call["result"].get("resultType").is_none(), "{call}");
    }

    #[tokio::test]
    async fn a_2026_07_28_client_discovers_lists_and_calls_over_http() {
        let router = router_with_project();
        let meta = crate::mcp::protocol_tests::modern_meta();
        let discover = post_mcp(
            &router,
            "2026-07-28",
            serde_json::json!({
                "jsonrpc": "2.0", "id": 1, "method": "server/discover",
                "params": {"_meta": meta}
            }),
        )
        .await;
        let versions = discover["result"]["supportedVersions"].as_array().unwrap();
        assert!(
            versions.contains(&serde_json::json!("2026-07-28")),
            "{discover}"
        );

        let list = post_mcp(
            &router,
            "2026-07-28",
            serde_json::json!({
                "jsonrpc": "2.0", "id": 2, "method": "tools/list",
                "params": {"_meta": meta}
            }),
        )
        .await;
        assert!(list["result"]["tools"].as_array().unwrap().len() > 1);

        let call = post_mcp(
            &router,
            "2026-07-28",
            serde_json::json!({
                "jsonrpc": "2.0", "id": 3, "method": "tools/call",
                "params": {
                    "_meta": meta,
                    "name": "list_resources",
                    "arguments": {"resource_type": "project"}
                }
            }),
        )
        .await;
        assert_project_listed(&call);
        assert_eq!(call["result"]["resultType"], "complete", "{call}");
    }

    /// The did-you-mean rewrite reaches an HTTP client as a failed tool result.
    #[tokio::test]
    async fn an_unknown_parameter_hint_reaches_an_http_client() {
        let router = router_with_project();
        let call = post_mcp(
            &router,
            "2025-03-26",
            serde_json::json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": {"name": "list_resources", "arguments": {"resource": "project"}}
            }),
        )
        .await;
        assert_eq!(call["result"]["isError"], true, "{call}");
        let text = call["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("Did you mean `resource_type`?"), "{text}");
    }

    #[tokio::test]
    async fn shared_mcp_routes_use_each_handlers_database() {
        let routers = ["ALPHA", "BETA"].map(|identifier| {
            let pool = db::open_memory().unwrap();
            {
                let conn = pool.write().unwrap();
                db::queries::users::create_passwordless_admin(&conn, "Operator").unwrap();
                db::queries::create_project(
                    &conn,
                    &db::models::CreateProject {
                        name: format!("{identifier} project"),
                        identifier: identifier.into(),
                        ..Default::default()
                    },
                )
                .unwrap();
            }
            McpClient::new(pool, None)
        });

        // Alternate servers and repeat requests: each request constructs a new
        // handler, while the shared tool callbacks must use that handler's DB.
        for index in [0, 1, 0, 1] {
            let req = Request::builder()
                .method(Method::POST)
                .uri("/mcp")
                .header("host", "localhost")
                .header("content-type", "application/json")
                .header("accept", "application/json, text/event-stream")
                .header("MCP-Protocol-Version", "2025-06-18")
                .body(Body::from(
                    serde_json::json!({
                        "jsonrpc": "2.0",
                        "id": 1,
                        "method": "tools/call",
                        "params": {
                            "name": "list_resources",
                            "arguments": {"resource_type": "project"}
                        }
                    })
                    .to_string(),
                ))
                .unwrap();
            let res = routers[index].clone().oneshot(req).await.unwrap();
            assert_eq!(res.status(), StatusCode::OK);
            let bytes = res.into_body().collect().await.unwrap().to_bytes();
            let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_ne!(value["result"]["isError"], true, "{value}");
            let text = value["result"]["content"][0]["text"].as_str().unwrap();
            assert!(
                text.contains(["ALPHA project", "BETA project"][index]),
                "{text}"
            );
            assert!(
                !text.contains(["BETA project", "ALPHA project"][index]),
                "{text}"
            );
        }
    }

    /// Two users, each the lead of one project, in `pool`.
    fn seed_two_project_leads(pool: &db::DbPool) -> [db::models::AuthUser; 2] {
        let users = {
            let conn = pool.write().unwrap();
            db::queries::settings::ensure(&conn, false).unwrap();
            db::queries::users::create_passwordless_admin(&conn, "Operator").unwrap();
            ["alice", "bob"].map(|name| {
                let user = db::queries::users::create_user(
                    &conn,
                    &db::models::CreateUser {
                        username: name.into(),
                        email: format!("{name}@example.test"),
                        password: "testpassword1".into(),
                        display_name: None,
                        is_admin: false,
                        is_bot: false,
                    },
                )
                .unwrap();
                db::models::AuthUser {
                    id: user.id,
                    username: user.username,
                    display_name: user.display_name,
                    is_admin: false,
                }
            })
        };
        {
            let conn = pool.write().unwrap();
            for (user, identifier) in users.iter().zip(["ALICE", "BOB"]) {
                db::queries::create_project(
                    &conn,
                    &db::models::CreateProject {
                        name: format!("{identifier} project"),
                        identifier: identifier.into(),
                        lead_user_id: Some(user.id),
                        ..Default::default()
                    },
                )
                .unwrap();
            }
        }
        users
    }

    fn user_mcp_routers(pool: &db::DbPool, users: &[db::models::AuthUser; 2]) -> [McpClient; 2] {
        users
            .clone()
            .map(|user| McpClient::new(pool.clone(), Some(user.id)))
    }

    /// Call one MCP tool over HTTP and return its first text block.
    async fn call_mcp_tool(router: McpClient, name: &str, arguments: serde_json::Value) -> String {
        let request = Request::builder()
            .method(Method::POST)
            .uri("/mcp")
            .header("host", "localhost")
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2025-06-18")
            .body(Body::from(
                serde_json::json!({
                    "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                    "params": {"name": name, "arguments": arguments}
                })
                .to_string(),
            ))
            .unwrap();
        let response = router.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_ne!(value["result"]["isError"], true, "{value}");
        value["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// Call one MCP tool over HTTP as a client whose session header names
    /// `session` (none for a stateless client). Returns the first text block.
    async fn call_in_session(
        router: &McpClient,
        session: Option<(&str, &str)>,
        name: &str,
        arguments: serde_json::Value,
    ) -> String {
        let mut request = Request::builder()
            .method(Method::POST)
            .uri("/mcp")
            .header("host", "localhost")
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2025-06-18");
        if let Some((header, value)) = session {
            request = request.header(header, value);
        }
        let body = serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": name, "arguments": arguments}
        });
        let response = router
            .clone()
            .oneshot(request.body(Body::from(body.to_string())).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        value["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// LIF-525 over the real transport: two clients on one credential are
    /// told apart by their session header, and a stateless client with none
    /// claims for the whole account.
    #[tokio::test]
    async fn http_sessions_on_one_key_hold_claims_apart() {
        let router = router_with_project();
        let first = Some(("Mcp-Session-Id", "session-one"));
        let second = Some(("X-Lific-Worker", "proxy-two"));
        call_in_session(
            &router,
            None,
            "create_issue",
            serde_json::json!({"project": "PRO", "title": "Contested", "status": "todo"}),
        )
        .await;
        let claim = serde_json::json!({"identifier": "PRO-1", "claim": true});
        let held = call_in_session(&router, first, "update_issue", claim.clone()).await;
        let worker = crate::db::queries::claims::worker_from_session("session-one").unwrap();
        assert!(held.contains(&format!("as worker {worker}")), "{held}");
        assert!(
            held.contains("| active |"),
            "a todo claim starts work: {held}"
        );

        let refused = call_in_session(&router, second, "update_issue", claim.clone()).await;
        assert!(
            refused.starts_with("Error:")
                && refused.contains(&format!("claimed by @operator (worker {worker})")),
            "{refused}"
        );
        let stateless = call_in_session(&router, None, "update_issue", claim.clone()).await;
        assert!(stateless.starts_with("Error:"), "{stateless}");

        let workable = serde_json::json!({"project": "PRO", "workable": true});
        let own = call_in_session(&router, first, "list_issues", workable.clone()).await;
        assert!(own.contains("Contested"), "{own}");
        let other = call_in_session(&router, second, "list_issues", workable).await;
        assert_eq!(other, "No issues found.");

        let release = serde_json::json!({"identifier": "PRO-1", "claim": false});
        let released = call_in_session(&router, first, "update_issue", release).await;
        assert!(released.contains("Claim released."), "{released}");
        let account = call_in_session(&router, None, "update_issue", claim).await;
        assert!(
            account.contains("for your whole account"),
            "a stateless claim is the account's: {account}"
        );
    }

    /// LIF-525: a new HTTP session resumes a claim by sending the worker id
    /// the claim reported as `X-Lific-Worker`. Its claims and its reads then
    /// agree; the `worker` argument cannot stand in for the header.
    #[tokio::test]
    async fn an_http_client_resumes_a_claim_by_sending_its_worker_id() {
        let router = router_with_project();
        call_in_session(
            &router,
            None,
            "create_issue",
            serde_json::json!({"project": "PRO", "title": "Resumed", "status": "todo"}),
        )
        .await;
        let claim = serde_json::json!({"identifier": "PRO-1", "claim": true});
        let first = Some(("Mcp-Session-Id", "session-one"));
        call_in_session(&router, first, "update_issue", claim.clone()).await;
        let worker = crate::db::queries::claims::worker_from_session("session-one").unwrap();

        // A fresh session passing the id as an argument is told to use the
        // header, and nothing changes.
        let fresh = Some(("Mcp-Session-Id", "session-two"));
        let argued = call_in_session(
            &router,
            fresh,
            "update_issue",
            serde_json::json!({"identifier": "PRO-1", "claim": true, "worker": worker}),
        )
        .await;
        assert!(
            argued.starts_with("Error:") && argued.contains(&format!("X-Lific-Worker: {worker}")),
            "{argued}"
        );

        let resumed = Some(("X-Lific-Worker", worker.as_str()));
        let renewed = call_in_session(&router, resumed, "update_issue", claim).await;
        assert!(
            renewed.contains("Claim renewed until") && renewed.contains(&worker),
            "{renewed}"
        );
        let workable = serde_json::json!({"project": "PRO", "workable": true});
        let own = call_in_session(&router, resumed, "list_issues", workable.clone()).await;
        assert!(own.contains("Resumed"), "the resumed holder sees it: {own}");
        let other = call_in_session(&router, fresh, "list_issues", workable).await;
        assert_eq!(other, "No issues found.");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_http_mcp_calls_keep_their_own_user() {
        let pool = db::open_memory().unwrap();
        let users = seed_two_project_leads(&pool);
        let routers = user_mcp_routers(&pool, &users);
        let list = serde_json::json!({"resource_type": "project"});
        let calls: Vec<_> = (0..16)
            .map(|index| {
                let router = routers[index % 2].clone();
                let list = list.clone();
                tokio::spawn(async move {
                    (
                        index % 2,
                        call_mcp_tool(router, "list_resources", list).await,
                    )
                })
            })
            .collect();
        for call in calls {
            let (caller, text) = call.await.unwrap();
            let (own, other) = [("ALICE", "BOB"), ("BOB", "ALICE")][caller];
            assert!(text.contains(&format!("{own} project")), "{text}");
            assert!(!text.contains(&format!("{other} project")), "{text}");
        }
    }

    /// LIF-155 over the real transport: rmcp runs each tool on its own
    /// spawned task, so the audit actor must come from that request's
    /// extensions. Overlapping writes from two users must each attribute to
    /// their own caller. A file database, because shared-cache in-memory
    /// SQLite reports table locks under genuinely concurrent writers.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_http_mcp_writes_keep_their_own_audit_actor() {
        let dir = tempfile::tempdir().unwrap();
        let pool = db::open(&dir.path().join("lific.db")).unwrap();
        let users = seed_two_project_leads(&pool);
        let routers = user_mcp_routers(&pool, &users);
        let calls: Vec<_> = (0..20)
            .map(|index| {
                let router = routers[index % 2].clone();
                let project = ["ALICE", "BOB"][index % 2];
                tokio::spawn(async move {
                    call_mcp_tool(
                        router,
                        "create_issue",
                        serde_json::json!({"project": project, "title": format!("write {index}")}),
                    )
                    .await
                })
            })
            .collect();
        for call in calls {
            let text = call.await.unwrap();
            assert!(text.starts_with("Created"), "{text}");
        }

        let conn = pool.read().unwrap();
        let mut statement = conn
            .prepare(
                "SELECT p.identifier, a.actor_user_id, a.transport
                   FROM audit_log a JOIN projects p ON p.id = a.project_id
                  WHERE a.entity_type = 'issue' AND a.action = 'create'",
            )
            .unwrap();
        let rows: Vec<(String, Option<i64>, String)> = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(rows.len(), 20, "{rows:?}");
        for (project, actor, transport) in rows {
            let lead = if project == "ALICE" {
                &users[0]
            } else {
                &users[1]
            };
            assert_eq!(
                actor,
                Some(lead.id),
                "{project} issue attributed to {actor:?}"
            );
            assert_eq!(transport, "mcp");
        }
    }

    #[tokio::test]
    async fn path_credentials_never_authenticate_in_the_production_router() {
        let pool = db::open_memory().unwrap();
        let mut client = McpClient::new(pool.clone(), None);
        let cfg: Config = toml::from_str(
            "[server]\nmcp_path_token = 'obsolete-secret'\nmcp_path_user = 'admin'\n",
        )
        .unwrap();
        client.app = build_app(&cfg, pool, realtime::RealtimeHub::new(), Arc::from([]));
        let obsolete = client
            .app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/mcp/obsolete-secret")
                    .body(initialize_body())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(obsolete.status(), StatusCode::NOT_FOUND);
        for method in [Method::GET, Method::HEAD, Method::POST, Method::DELETE] {
            for with_header in [false, true] {
                let mut req = Request::builder()
                    .method(method.clone())
                    .uri(format!("/mcp/{}", client.key))
                    .header("host", "localhost");
                if with_header {
                    req = req.header(header::AUTHORIZATION, format!("Bearer {}", client.key));
                }
                let res = client
                    .app
                    .clone()
                    .oneshot(req.body(initialize_body()).unwrap())
                    .await
                    .unwrap();
                assert_eq!(res.status(), StatusCode::NOT_FOUND);
                assert!(res.headers().get(header::WWW_AUTHENTICATE).is_none());
            }
        }
        let res = client
            .app
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/mcp")
                    .body(initialize_body())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn authenticated_mcp_rejects_unallowlisted_host() {
        let pool = db::open_memory().unwrap();
        let router = McpClient::new(pool, None);

        let req = Request::builder()
            .method(Method::POST)
            .uri("/mcp")
            .header("host", "spoofed.example")
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .body(initialize_body())
            .unwrap();

        let res = router.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }
}

#[cfg(test)]
pub(crate) mod test_server {
    use super::*;

    /// A real Lific HTTP server on a loopback port, with API-key auth on, an
    /// admin `owner` holding `key`, and one project.
    pub(crate) struct Served {
        pub(crate) endpoint: String,
        pub(crate) key: String,
        pub(crate) pool: db::DbPool,
        _temp: tempfile::TempDir,
        task: tokio::task::JoinHandle<()>,
    }

    impl Drop for Served {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    pub(crate) async fn serve(project_name: &str, identifier: &str) -> Served {
        serve_with(project_name, identifier, Config::default()).await
    }

    pub(crate) async fn serve_with(
        project_name: &str,
        identifier: &str,
        mut config: Config,
    ) -> Served {
        let temp = tempfile::tempdir().unwrap();
        let db_path = temp.path().join("lific.db");
        let pool = db::open(&db_path).unwrap();
        {
            let conn = pool.write().unwrap();
            conn.execute(
                "INSERT INTO users (id, username, email, password_hash, is_admin) VALUES (1, 'owner', 'owner@test', 'x', 1)",
                [],
            )
            .unwrap();
            db::queries::create_project(
                &conn,
                &db::models::CreateProject {
                    name: project_name.into(),
                    identifier: identifier.into(),
                    ..Default::default()
                },
            )
            .unwrap();
        }
        let key = auth::create_api_key(&pool, "owner", Some(1)).unwrap();
        config.database.path = db_path.clone();
        config.auth.required = true;
        config.server.host = "127.0.0.1".into();
        let trusted_proxies =
            Arc::<[ratelimit::IpNetwork]>::from(config.server.trusted_proxy_ranges().unwrap());
        let app = build_app_with_store(
            &config,
            pool.clone(),
            realtime::RealtimeHub::new(),
            trusted_proxies,
            storage::AttachmentStore::from_db_path(&db_path),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            .unwrap()
        });
        Served {
            endpoint: format!("http://{address}/mcp"),
            key,
            pool,
            _temp: temp,
            task,
        }
    }
}

#[cfg(test)]
mod mcp_http_upload_tests {
    use super::test_server::{Served, serve, serve_with};
    use super::*;
    use base64::Engine;

    async fn call(served: &Served, body: &serde_json::Value) -> (StatusCode, String) {
        let res = reqwest::Client::new()
            .post(&served.endpoint)
            .bearer_auth(&served.key)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2025-06-18")
            .body(body.to_string())
            .send()
            .await
            .unwrap();
        let status = StatusCode::from_u16(res.status().as_u16()).unwrap();
        (status, res.text().await.unwrap())
    }

    fn tool_call(name: &str, arguments: serde_json::Value) -> serde_json::Value {
        serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": name, "arguments": arguments}
        })
    }

    fn max_size_png_base64() -> String {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.resize(api::attachments::DEFAULT_MAX_ATTACHMENT_BYTES, 0);
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    #[tokio::test]
    async fn a_maximum_size_upload_fits_through_http_mcp() {
        let served = serve("Limit project", "LIM").await;
        let (status, text) = call(
            &served,
            &tool_call(
                "upload_attachment",
                serde_json::json!({
                    "filename": "max.png",
                    "content_base64": max_size_png_base64(),
                }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{text}");
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_ne!(value["result"]["isError"], true, "{value}");
        let count: i64 = served
            .pool
            .read()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM attachments", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[tokio::test]
    async fn the_configured_file_size_applies_to_every_upload_path() {
        const MIB: usize = 1024 * 1024;
        for size_mb in [1, 12] {
            let mut config = Config::default();
            config.attachments.max_file_size_mb = size_mb;
            let served = serve_with("Limit project", "LIM", config).await;
            let max = size_mb as usize * MIB;

            for (len, accepted) in [(max, true), (max + 1, false)] {
                let mut form = b"--b\r\nContent-Disposition: form-data; name=\"file\"; \
                    filename=\"rest.png\"\r\n\r\n"
                    .to_vec();
                form.extend(png(len));
                form.extend(b"\r\n--b--\r\n");
                let res = reqwest::Client::new()
                    .post(served.endpoint.replace("/mcp", "/api/attachments"))
                    .bearer_auth(&served.key)
                    .header("content-type", "multipart/form-data; boundary=b")
                    .body(form)
                    .send()
                    .await
                    .unwrap();
                assert_eq!(res.status().is_success(), accepted, "REST, {len} bytes");

                let encoded = base64::engine::general_purpose::STANDARD.encode(png(len));
                let arguments =
                    serde_json::json!({"filename": "mcp.png", "content_base64": encoded});
                let (status, text) =
                    call(&served, &tool_call("upload_attachment", arguments)).await;
                assert_eq!(status, StatusCode::OK, "{text}");
                assert_eq!(
                    !text.contains("file too large"),
                    accepted,
                    "MCP, {len} bytes: {text}"
                );

                let arguments = serde_json::json!({"filename": "ticket.png", "size": len});
                let (status, text) =
                    call(&served, &tool_call("upload_attachment", arguments)).await;
                assert_eq!(status, StatusCode::OK, "{text}");
                assert_eq!(
                    !text.contains("size must be 1 to"),
                    accepted,
                    "ticket, {len} bytes: {text}"
                );
            }
        }
    }

    #[tokio::test]
    async fn an_oversized_body_is_refused_before_any_tool_runs() {
        let served = serve("Limit project", "LIM").await;
        let padding = "x".repeat(mcp::max_request_body_bytes(
            api::attachments::DEFAULT_MAX_ATTACHMENT_BYTES,
        ));
        let (status, text) = call(
            &served,
            &tool_call(
                "create_issue",
                serde_json::json!({
                    "project": "LIM",
                    "title": "Should never exist",
                    "description": padding,
                }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{text}");
        assert_eq!(issue_count(&served), 0);
    }

    #[tokio::test]
    async fn a_path_upload_sent_straight_to_http_is_refused_without_reading_the_file() {
        let served = serve("Limit project", "LIM").await;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("server-side.png");
        std::fs::write(&file, b"\x89PNG\r\n\x1a\nbytes").unwrap();
        let (status, text) = call(
            &served,
            &tool_call(
                "upload_attachment",
                serde_json::json!({"path": file.to_str().unwrap()}),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{text}");
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["result"]["isError"], true, "{value}");
        assert_eq!(
            value["result"]["content"][0]["text"],
            format!("Error: {}", mcp::tools::PATH_UPLOAD_OVER_HTTP)
        );
        let count: i64 = served
            .pool
            .read()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM attachments", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }

    fn issue_count(served: &Served) -> i64 {
        served
            .pool
            .read()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM issues", [], |row| row.get(0))
            .unwrap()
    }

    /// Call a tool and return its first text block, asserting it succeeded.
    async fn tool_text(served: &Served, name: &str, arguments: serde_json::Value) -> String {
        let (status, text) = call(served, &tool_call(name, arguments)).await;
        assert_eq!(status, StatusCode::OK, "{text}");
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_ne!(value["result"]["isError"], true, "{value}");
        value["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// Ask for an upload ticket and return its URL.
    async fn ticket(served: &Served, arguments: serde_json::Value) -> String {
        let text = tool_text(served, "upload_attachment", arguments).await;
        let target = text
            .lines()
            .find_map(|line| line.strip_prefix("Target: "))
            .unwrap_or_else(|| panic!("no target in {text}"));
        let target: serde_json::Value = serde_json::from_str(target).unwrap();
        assert_eq!(target["method"], "PUT");
        assert_eq!(target["credentials"], "omit");
        target["url"].as_str().unwrap().to_owned()
    }

    async fn put(url: &str, bytes: Vec<u8>) -> (StatusCode, String) {
        let res = reqwest::Client::new()
            .put(url)
            .body(bytes)
            .send()
            .await
            .unwrap();
        let status = StatusCode::from_u16(res.status().as_u16()).unwrap();
        (status, res.text().await.unwrap())
    }

    fn png(len: usize) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.resize(len, 7);
        bytes
    }

    #[tokio::test]
    async fn an_upload_ticket_accepts_one_put_and_links_it_as_the_issuer() {
        let served = serve("Limit project", "LIM").await;
        tool_text(
            &served,
            "create_issue",
            serde_json::json!({"project": "LIM", "title": "Needs a screenshot"}),
        )
        .await;
        let url = ticket(
            &served,
            serde_json::json!({
                "filename": "shot.png", "size": 4096, "entity": "LIM-1", "alt_text": "the bug"
            }),
        )
        .await;
        assert!(url.contains("/api/uploads/"), "{url}");

        let (status, body) = put(&url, png(4096)).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        let created: serde_json::Value = serde_json::from_str(&body).unwrap();
        let id = created["id"].as_i64().unwrap();
        assert_eq!(
            created["markdown"],
            format!("![the bug](/api/attachments/{id})")
        );
        assert_eq!(created["size"], 4096);

        let conn = served.pool.read().unwrap();
        let (uploader, alt): (i64, String) = conn
            .query_row(
                "SELECT uploader_id, alt_text FROM attachments WHERE id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!((uploader, alt.as_str()), (1, "the bug"));
        let linked: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM attachment_links WHERE attachment_id = ?1 \
                 AND entity_type = 'issue'",
                [id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(linked, 1);
        drop(conn);

        let (status, body) = put(&url, png(4096)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    }

    #[tokio::test]
    async fn an_expired_ticket_is_refused() {
        let served = serve("Limit project", "LIM").await;
        let url = ticket(
            &served,
            serde_json::json!({"filename": "a.png", "size": 64}),
        )
        .await;
        served
            .pool
            .write()
            .unwrap()
            .execute(
                "UPDATE upload_tickets SET expires_at = datetime('now', '-1 seconds')",
                [],
            )
            .unwrap();
        let (status, body) = put(&url, png(64)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    }

    #[tokio::test]
    async fn a_put_that_does_not_match_the_declared_size_is_refused() {
        let served = serve("Limit project", "LIM").await;
        let url = ticket(
            &served,
            serde_json::json!({"filename": "a.png", "size": 64}),
        )
        .await;
        let (status, body) = put(&url, png(65)).await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{body}");

        let url = ticket(
            &served,
            serde_json::json!({"filename": "a.png", "size": 64}),
        )
        .await;
        let (status, body) = put(&url, png(63)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

        let (status, text) = call(
            &served,
            &tool_call(
                "upload_attachment",
                serde_json::json!({
                    "filename": "huge.png",
                    "size": api::attachments::DEFAULT_MAX_ATTACHMENT_BYTES + 1,
                }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(text.contains("size must be 1 to"), "{text}");
    }

    #[tokio::test]
    async fn a_ticket_stops_working_when_its_issuer_is_deactivated() {
        let served = serve("Limit project", "LIM").await;
        let url = ticket(
            &served,
            serde_json::json!({"filename": "a.png", "size": 64}),
        )
        .await;
        served
            .pool
            .write()
            .unwrap()
            .execute("UPDATE users SET is_active = 0 WHERE id = 1", [])
            .unwrap();
        let (status, body) = put(&url, png(64)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    }
}

#[cfg(test)]
mod cookie_session_tests {
    use super::*;
    use axum::body::Body;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    const PUBLIC: &str = "https://lific.example";
    const EXTRA: &str = "https://other.lific.example";

    struct Deployed {
        app: Router,
        session: String,
        api_key: String,
    }

    fn deploy() -> Deployed {
        let pool = db::open_memory().expect("test db");
        let (session, api_key) = {
            let conn = pool.write().unwrap();
            let user = db::queries::users::create_user(
                &conn,
                &db::models::CreateUser {
                    username: "writer".into(),
                    email: "writer@test.local".into(),
                    password: "writerpassword1".into(),
                    display_name: None,
                    is_admin: true,
                    is_bot: false,
                },
            )
            .unwrap();
            let session = db::queries::users::create_session(&conn, user.id, None)
                .unwrap()
                .token;
            drop(conn);
            let key = auth::create_api_key(&pool, "script", Some(user.id)).unwrap();
            (session, key)
        };

        let mut cfg = Config::default();
        cfg.auth.required = true;
        cfg.server.host = "127.0.0.1".into();
        cfg.server.public_url = Some(PUBLIC.into());
        cfg.server.cors_origins = vec![EXTRA.into()];
        let trusted_proxies = Arc::<[ratelimit::IpNetwork]>::from(
            cfg.server.trusted_proxy_ranges().expect("proxy ranges"),
        );
        let app = build_app(&cfg, pool, realtime::RealtimeHub::new(), trusted_proxies);
        Deployed {
            app,
            session,
            api_key,
        }
    }

    enum Credential<'a> {
        Cookie(&'a str),
        Bearer(&'a str),
    }

    async fn create_project(
        app: &Router,
        credential: Credential<'_>,
        origin: Option<&str>,
        identifier: &str,
    ) -> (StatusCode, serde_json::Value) {
        let mut builder = Request::builder()
            .method("POST")
            .uri("/api/projects")
            .header("host", "lific.example")
            .header("x-forwarded-proto", "https")
            .header("content-type", "application/json");
        builder = match credential {
            Credential::Cookie(token) => builder.header("cookie", format!("lific_token={token}")),
            Credential::Bearer(token) => builder.header("authorization", format!("Bearer {token}")),
        };
        if let Some(origin) = origin {
            builder = builder.header("origin", origin);
        }
        let body = serde_json::json!({ "name": identifier, "identifier": identifier });
        let response = app
            .clone()
            .oneshot(builder.body(Body::from(body.to_string())).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null),
        )
    }

    #[tokio::test]
    async fn a_cross_origin_post_riding_the_cookie_is_refused() {
        let d = deploy();
        let (status, body) = create_project(
            &d.app,
            Credential::Cookie(&d.session),
            Some("https://evil.example"),
            "EVIL",
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert!(
            body["error"]
                .as_str()
                .unwrap_or("")
                .contains("cross-origin"),
            "{body}"
        );

        // Nothing was written.
        let (status, _) =
            create_project(&d.app, Credential::Cookie(&d.session), Some(PUBLIC), "EVIL").await;
        assert_eq!(
            status,
            StatusCode::OK,
            "the refused request created nothing"
        );
    }

    #[tokio::test]
    async fn a_cookie_post_without_an_origin_is_refused() {
        let d = deploy();
        let (status, body) =
            create_project(&d.app, Credential::Cookie(&d.session), None, "BARE").await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    }

    #[tokio::test]
    async fn a_cookie_post_from_the_public_url_or_a_cors_origin_is_allowed() {
        let d = deploy();
        for (origin, identifier) in [(PUBLIC, "MINE"), (EXTRA, "PEER")] {
            let (status, body) = create_project(
                &d.app,
                Credential::Cookie(&d.session),
                Some(origin),
                identifier,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{origin}: {body}");
        }
    }

    /// API keys and OAuth tokens are not ambient: a page on another site
    /// cannot attach someone's Authorization header, so they skip the check.
    #[tokio::test]
    async fn an_api_key_write_is_unaffected_by_origin() {
        let d = deploy();
        for (origin, identifier) in [(None, "KEYA"), (Some("https://evil.example"), "KEYB")] {
            let (status, body) =
                create_project(&d.app, Credential::Bearer(&d.api_key), origin, identifier).await;
            assert_eq!(status, StatusCode::OK, "{origin:?}: {body}");
        }
    }

    #[tokio::test]
    async fn the_cookie_alone_signs_in_the_web_app() {
        let d = deploy();
        let response = d
            .app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/auth/me")
                    .header("cookie", format!("lific_token={}", d.session))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    /// Logout is a cookie write like any other, and it ends the session on
    /// the server: the cookie stops working even if a copy survives.
    #[tokio::test]
    async fn logout_with_the_cookie_ends_the_session_and_clears_it() {
        let d = deploy();
        let response = d
            .app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/logout")
                    .header("host", "lific.example")
                    .header("x-forwarded-proto", "https")
                    .header("origin", PUBLIC)
                    .header("cookie", format!("lific_token={}", d.session))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let cleared = response
            .headers()
            .get("set-cookie")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        assert!(cleared.starts_with("lific_token=;"), "{cleared}");
        assert!(cleared.contains("Max-Age=0"), "{cleared}");
        assert!(cleared.contains("; Secure"), "{cleared}");

        let after = d
            .app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/auth/me")
                    .header("cookie", format!("lific_token={}", d.session))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(after.status(), StatusCode::UNAUTHORIZED);
    }

    async fn me_status(
        app: &Router,
        authorization: Option<&str>,
        cookie: Option<&str>,
    ) -> StatusCode {
        let mut builder = Request::builder().uri("/api/auth/me");
        if let Some(authorization) = authorization {
            builder = builder.header("authorization", authorization);
        }
        if let Some(session) = cookie {
            builder = builder.header("cookie", format!("lific_token={session}"));
        }
        app.clone()
            .oneshot(builder.body(Body::empty()).unwrap())
            .await
            .unwrap()
            .status()
    }

    async fn logout(app: &Router, authorization: &str, session: &str) -> axum::response::Response {
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/logout")
                    .header("host", "lific.example")
                    .header("x-forwarded-proto", "https")
                    .header("origin", PUBLIC)
                    .header("authorization", authorization)
                    .header("cookie", format!("lific_token={session}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap()
    }

    /// A header with another scheme (a basic-auth proxy in front of Lific) is
    /// not a Lific credential: the cookie still signs the web app in.
    #[tokio::test]
    async fn a_non_bearer_authorization_header_leaves_the_cookie_in_charge() {
        let d = deploy();
        for header in ["Basic eDp5", "Token abc"] {
            assert_eq!(
                me_status(&d.app, Some(header), Some(&d.session)).await,
                StatusCode::OK,
                "{header}"
            );
            assert_eq!(
                me_status(&d.app, Some(header), None).await,
                StatusCode::UNAUTHORIZED,
                "{header} alone is no credential"
            );
        }
    }

    /// And logout behind such a proxy ends the cookie's session.
    #[tokio::test]
    async fn logout_with_a_basic_auth_header_ends_the_cookie_session() {
        let d = deploy();
        let response = logout(&d.app, "Basic eDp5", &d.session).await;
        assert_eq!(response.status(), StatusCode::OK);
        let cleared = response
            .headers()
            .get("set-cookie")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        assert!(cleared.starts_with("lific_token=;"), "{cleared}");
        assert_eq!(
            me_status(&d.app, None, Some(&d.session)).await,
            StatusCode::UNAUTHORIZED,
            "the session was deleted on the server"
        );
    }

    /// A Bearer header, in any case, decides the request on its own: a good
    /// one works without the cookie, and an unusable one is a 401 that never
    /// falls back to the cookie.
    #[tokio::test]
    async fn a_bearer_header_in_any_case_decides_alone() {
        let d = deploy();
        let lowercase = format!("bearer {}", d.session);
        assert_eq!(
            me_status(&d.app, Some(&lowercase), None).await,
            StatusCode::OK
        );
        for header in [
            "Bearer",
            "bearer",
            "bearer lific_sess_wrong",
            "Bearer lific_sk-live-wrong",
        ] {
            assert_eq!(
                me_status(&d.app, Some(header), Some(&d.session)).await,
                StatusCode::UNAUTHORIZED,
                "{header}"
            );
        }
    }

    /// Logout with an unusable Bearer header is refused rather than answering
    /// 200 while the cookie's session lives on.
    #[tokio::test]
    async fn logout_with_an_unusable_bearer_header_is_refused_and_changes_nothing() {
        let d = deploy();
        for header in ["Bearer", "bearer lific_sess_wrong"] {
            let response = logout(&d.app, header, &d.session).await;
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{header}");
            assert!(response.headers().get("set-cookie").is_none(), "{header}");
        }
        assert_eq!(
            me_status(&d.app, None, Some(&d.session)).await,
            StatusCode::OK
        );
    }

    /// `[auth] required = false` treats a missing credential as the operator,
    /// and a non-Bearer header as missing; an unusable Bearer header is still a
    /// broken client, not "no credential".
    #[tokio::test]
    async fn an_unusable_bearer_header_is_refused_when_auth_is_optional() {
        let pool = db::open_memory().expect("test db");
        let mut cfg = Config::default();
        cfg.auth.required = false;
        let trusted_proxies = Arc::<[ratelimit::IpNetwork]>::from(
            cfg.server.trusted_proxy_ranges().expect("proxy ranges"),
        );
        let app = build_app(&cfg, pool, realtime::RealtimeHub::new(), trusted_proxies);
        let request = |authorization: Option<&str>| {
            let mut builder = Request::builder().uri("/api/projects");
            if let Some(authorization) = authorization {
                builder = builder.header("authorization", authorization);
            }
            builder.body(Body::empty()).unwrap()
        };
        for header in ["Bearer", "bearer lific_sess_wrong"] {
            let refused = app.clone().oneshot(request(Some(header))).await.unwrap();
            assert_eq!(refused.status(), StatusCode::UNAUTHORIZED, "{header}");
        }
        for header in [None, Some("Basic eDp5")] {
            let anonymous = app.clone().oneshot(request(header)).await.unwrap();
            assert_eq!(anonymous.status(), StatusCode::OK, "{header:?}");
        }
    }
}
