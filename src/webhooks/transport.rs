//! Webhook delivery over HTTP.
//!
//! One delivery is one signed `POST` of a JSON body to a URL an administrator
//! configured. The URL is still outside input as far as the server is
//! concerned, so the transport treats it as a server-side request forgery
//! risk:
//!
//! - only `http` and `https`, no credentials in the URL, no fragment;
//! - unless private targets are allowed, the host must resolve only to public
//!   unicast addresses. The check runs on the resolved addresses, and the
//!   connection is pinned to exactly those addresses, with a resolver that
//!   refuses every other lookup, so there is no second DNS answer to rebind;
//! - IPv4-mapped IPv6 addresses are judged as the IPv4 address they carry;
//! - no proxies (environment proxy settings are ignored) and no redirects: a
//!   `3xx` is reported as that status, never followed;
//! - the whole delivery, DNS included, is bounded by [`DELIVERY_TIMEOUT`].
//!
//! Errors are static strings. They never carry the URL, the secret or the
//! underlying library error, which can quote either, so callers may store and
//! log them as they are.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use hmac::{Hmac, Mac};
use reqwest::header::{CONTENT_TYPE, HeaderValue, USER_AGENT};
use sha2::Sha256;

use crate::error::LificError;

/// Upper bound on one delivery: DNS, connect, TLS, request and response
/// headers together.
const DELIVERY_TIMEOUT: Duration = Duration::from_secs(10);
/// Upper bound on establishing the TCP (and TLS) connection.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Longest URL accepted, in bytes.
const MAX_URL_LEN: usize = 2048;

const SIGNATURE_HEADER: &str = "x-lific-signature";
const DELIVERY_HEADER: &str = "x-lific-delivery";
const EVENT_HEADER: &str = "x-lific-event";

/// Why a URL is refused. Kept separate from the error type so the save path
/// and the delivery path report the same reasons in their own form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UrlProblem {
    Invalid,
    TooLong,
    Scheme,
    Credentials,
    Fragment,
    NoHost,
    PrivateTarget,
    NotUnicast,
}

impl UrlProblem {
    fn message(self) -> &'static str {
        match self {
            Self::Invalid => "webhook URL is not a valid URL",
            Self::TooLong => "webhook URL is longer than 2048 bytes",
            Self::Scheme => "webhook URL must use http or https",
            Self::Credentials => "webhook URL must not contain a username or password",
            Self::Fragment => "webhook URL must not contain a fragment",
            Self::NoHost => "webhook URL must name a host",
            Self::PrivateTarget => {
                "webhook URL points at a loopback, private or reserved address, \
                 which is refused unless allow_private_targets is enabled"
            }
            Self::NotUnicast => {
                "webhook URL points at an unspecified, broadcast or multicast address"
            }
        }
    }
}

/// The host part of a checked URL.
#[derive(Debug, PartialEq, Eq)]
enum Target {
    /// An IP literal, already checked against the policy.
    Ip,
    /// A name that still has to be resolved and checked.
    Domain(String),
}

/// Check a webhook URL when it is saved. Synchronous and offline: it checks
/// the URL's shape and, when the host is an IP literal or a `localhost` name,
/// the address policy. Names are checked again, against what they resolve
/// to, at every delivery.
pub(crate) fn validate_url(url: &str, allow_private: bool) -> Result<(), LificError> {
    check_url(url, allow_private)
        .map(|_| ())
        .map_err(|problem| LificError::BadRequest(problem.message().to_owned()))
}

fn check_url(raw: &str, allow_private: bool) -> Result<(reqwest::Url, Target), UrlProblem> {
    if raw.len() > MAX_URL_LEN {
        return Err(UrlProblem::TooLong);
    }
    let url = reqwest::Url::parse(raw).map_err(|_| UrlProblem::Invalid)?;
    if url.scheme() != "http" && url.scheme() != "https" {
        return Err(UrlProblem::Scheme);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(UrlProblem::Credentials);
    }
    // The parser keeps an empty fragment as `Some("")`, but check the raw
    // string as well so a bare `#` can never slip through.
    if url.fragment().is_some() || raw.contains('#') {
        return Err(UrlProblem::Fragment);
    }
    let host = url
        .host_str()
        .filter(|host| !host.is_empty())
        .ok_or(UrlProblem::NoHost)?;

    // The parser normalizes IPv4 literals in every spelling (`0x7f.1`,
    // `2130706433`) to dotted form and keeps IPv6 literals in brackets, so
    // these two parses see every literal the connector would.
    let literal = host
        .strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'))
        .and_then(|inner| inner.parse::<Ipv6Addr>().ok())
        .map(IpAddr::V6)
        .or_else(|| host.parse::<Ipv4Addr>().ok().map(IpAddr::V4));
    let target = match literal {
        Some(ip) => {
            check_ip(ip, allow_private)?;
            Target::Ip
        }
        None => {
            let name = host.trim_end_matches('.');
            // RFC 6761: `localhost` and every name under it are loopback.
            if !allow_private && (name == "localhost" || name.ends_with(".localhost")) {
                return Err(UrlProblem::PrivateTarget);
            }
            Target::Domain(host.to_owned())
        }
    };
    Ok((url, target))
}

/// Apply the address policy to one address.
fn check_ip(ip: IpAddr, allow_private: bool) -> Result<(), UrlProblem> {
    // Judge a mapped address as the IPv4 address it reaches.
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        IpAddr::V4(_) => ip,
    };
    let not_unicast = match ip {
        IpAddr::V4(v4) => v4.is_unspecified() || v4.is_broadcast() || v4.is_multicast(),
        IpAddr::V6(v6) => v6.is_unspecified() || v6.is_multicast(),
    };
    if not_unicast {
        return Err(UrlProblem::NotUnicast);
    }
    if allow_private || is_public_target(ip) {
        Ok(())
    } else {
        Err(UrlProblem::PrivateTarget)
    }
}

/// Whether a webhook may reach `ip` when private targets are not allowed.
///
/// Starts from the server-wide public-address rule shared with the OAuth
/// metadata fetch and attachment import, then narrows IPv6 further: a
/// webhook target must be global unicast (`2000::/3`), outside the IETF
/// protocol block (`2001::/23`, which holds Teredo and benchmarking) and the
/// newer documentation prefix (`3fff::/20`).
fn is_public_target(ip: IpAddr) -> bool {
    if !crate::oauth::cimd::is_public_address(ip) {
        return false;
    }
    match ip {
        IpAddr::V4(_) => true,
        IpAddr::V6(v6) => {
            let [first, second, ..] = v6.segments();
            (first & 0xe000) == 0x2000
                && !(first == 0x2001 && second < 0x0200)
                && (first & 0xfff0) != 0x3ff0
        }
    }
}

/// Resolve `host` once and check every answer. Any refused address refuses
/// the whole name, so a name cannot mix a public and a private answer.
async fn resolve_pinned(
    host: &str,
    port: u16,
    allow_private: bool,
) -> Result<Vec<SocketAddr>, &'static str> {
    let answers = tokio::net::lookup_host((host, port))
        .await
        .map_err(|_| "webhook host could not be resolved")?;
    pin_addresses(answers, allow_private)
}

fn pin_addresses(
    answers: impl IntoIterator<Item = SocketAddr>,
    allow_private: bool,
) -> Result<Vec<SocketAddr>, &'static str> {
    let mut pinned = Vec::new();
    for address in answers {
        check_ip(address.ip(), allow_private).map_err(|problem| match problem {
            UrlProblem::NotUnicast => "webhook host resolved to an unusable address",
            _ => "webhook host resolved to a loopback, private or reserved address",
        })?;
        if !pinned.contains(&address) {
            pinned.push(address);
        }
    }
    if pinned.is_empty() {
        return Err("webhook host resolved to no addresses");
    }
    Ok(pinned)
}

/// A resolver that answers nothing. Every name the client may reach is
/// supplied as a pinned override, which reqwest consults before its
/// resolver; anything that reaches this one would be a second lookup.
struct NoLookups;

impl reqwest::dns::Resolve for NoLookups {
    fn resolve(&self, _name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        Box::pin(async {
            Err::<reqwest::dns::Addrs, _>(Box::<dyn std::error::Error + Send + Sync>::from(
                "lookups outside the pinned addresses are not allowed",
            ))
        })
    }
}

/// `sha256=` followed by the lowercase hex HMAC-SHA256 of `body` under the
/// raw bytes of `secret`.
fn signature(secret: &str, body: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut mac =
        Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC accepts keys of any length");
    mac.update(body);
    let digest = mac.finalize().into_bytes();
    let mut out = String::with_capacity("sha256=".len() + digest.len() * 2);
    out.push_str("sha256=");
    for byte in digest {
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    out
}

/// Deliver one event: `POST` the exact `body` bytes to `url` with the
/// signature, delivery id and event headers, and return the response status,
/// whatever it is. The response body is not read.
pub(super) async fn send(
    url: &str,
    secret: &str,
    id: i64,
    event: &str,
    body: &str,
    allow_private: bool,
) -> Result<u16, &'static str> {
    send_within(
        url,
        secret,
        id,
        event,
        body,
        allow_private,
        DELIVERY_TIMEOUT,
    )
    .await
}

async fn send_within(
    url: &str,
    secret: &str,
    id: i64,
    event: &str,
    body: &str,
    allow_private: bool,
    limit: Duration,
) -> Result<u16, &'static str> {
    tokio::time::timeout(
        limit,
        deliver(url, secret, id, event, body, allow_private, limit),
    )
    .await
    .unwrap_or(Err("webhook delivery timed out"))
}

async fn deliver(
    raw_url: &str,
    secret: &str,
    id: i64,
    event: &str,
    body: &str,
    allow_private: bool,
    limit: Duration,
) -> Result<u16, &'static str> {
    let (url, target) = check_url(raw_url, allow_private).map_err(|problem| match problem {
        UrlProblem::PrivateTarget => "webhook URL points at a refused address",
        UrlProblem::NotUnicast => "webhook URL points at an unusable address",
        _ => "webhook URL is invalid",
    })?;
    let event_value = HeaderValue::from_str(event).map_err(|_| "webhook event name is invalid")?;
    let mut signature_value = HeaderValue::from_str(&signature(secret, body.as_bytes()))
        .map_err(|_| "webhook signature could not be encoded")?;
    signature_value.set_sensitive(true);

    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .referer(false)
        .dns_resolver(Arc::new(NoLookups))
        .pool_max_idle_per_host(0)
        .connect_timeout(CONNECT_TIMEOUT.min(limit))
        .timeout(limit);
    if let Target::Domain(host) = &target {
        let port = url
            .port_or_known_default()
            .ok_or("webhook URL is invalid")?;
        let pinned = resolve_pinned(host, port, allow_private).await?;
        builder = builder.resolve_to_addrs(host, &pinned);
    }
    let client = builder
        .build()
        .map_err(|_| "webhook client could not be set up")?;

    let response = client
        .post(url)
        .header(CONTENT_TYPE, "application/json")
        .header(
            USER_AGENT,
            concat!("Lific-Webhook/", env!("CARGO_PKG_VERSION")),
        )
        .header(SIGNATURE_HEADER, signature_value)
        .header(DELIVERY_HEADER, id.to_string())
        .header(EVENT_HEADER, event_value)
        .body(body.to_owned())
        .send()
        .await
        .map_err(|error| {
            if error.is_timeout() {
                "webhook delivery timed out"
            } else if error.is_connect() {
                "webhook target could not be reached"
            } else {
                "webhook request failed"
            }
        })?;
    Ok(response.status().as_u16())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    /// One request as a test server saw it.
    struct Seen {
        head: String,
        body: Vec<u8>,
    }

    impl Seen {
        fn header(&self, name: &str) -> Option<&str> {
            self.head.lines().skip(1).find_map(|line| {
                let (key, value) = line.split_once(':')?;
                key.trim()
                    .eq_ignore_ascii_case(name)
                    .then_some(value.trim())
            })
        }
    }

    async fn read_request(stream: &mut TcpStream) -> Seen {
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 4096];
        let head_end = loop {
            let read = stream.read(&mut chunk).await.unwrap();
            assert!(read > 0, "connection closed before the request head");
            buffer.extend_from_slice(&chunk[..read]);
            if let Some(at) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                break at + 4;
            }
        };
        let head = String::from_utf8(buffer[..head_end].to_vec()).unwrap();
        let seen = Seen {
            head,
            body: Vec::new(),
        };
        let length: usize = seen
            .header("content-length")
            .map_or(0, |value| value.parse().unwrap());
        let mut body = buffer[head_end..].to_vec();
        while body.len() < length {
            let read = stream.read(&mut chunk).await.unwrap();
            assert!(read > 0, "connection closed before the request body");
            body.extend_from_slice(&chunk[..read]);
        }
        Seen { body, ..seen }
    }

    /// Accept one connection, read one request, answer with `response`.
    async fn serve_once(listener: TcpListener, response: &'static str) -> Seen {
        let (mut stream, _) = listener.accept().await.unwrap();
        let seen = read_request(&mut stream).await;
        stream.write_all(response.as_bytes()).await.unwrap();
        stream.shutdown().await.ok();
        seen
    }

    const NO_CONTENT: &str =
        "HTTP/1.1 204 No Content\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";

    #[test]
    fn signature_matches_rfc_4231_test_case_2() {
        assert_eq!(
            signature("Jefe", b"what do ya want for nothing?"),
            "sha256=5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[tokio::test]
    async fn sends_a_signed_post_with_exact_body_and_headers() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(serve_once(listener, NO_CONTENT));

        let body = r#"{"event":"issue.created","data":{"title":"caf\u00e9 ☕"}}"#;
        let url = format!("http://127.0.0.1:{port}/hooks/in?x=1");
        let status = send(&url, "s3cret", 42, "issue.created", body, true)
            .await
            .unwrap();
        assert_eq!(status, 204);

        let seen = server.await.unwrap();
        assert!(seen.head.starts_with("POST /hooks/in?x=1 HTTP/1.1\r\n"));
        assert_eq!(seen.body, body.as_bytes());
        assert_eq!(seen.header("content-type"), Some("application/json"));
        assert_eq!(seen.header("x-lific-delivery"), Some("42"));
        assert_eq!(seen.header("x-lific-event"), Some("issue.created"));
        let expected = signature("s3cret", body.as_bytes());
        assert_eq!(seen.header("x-lific-signature"), Some(expected.as_str()));
        let hex = expected.strip_prefix("sha256=").unwrap();
        assert_eq!(hex.len(), 64);
        assert!(
            hex.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
    }

    #[tokio::test]
    async fn reports_error_statuses_as_statuses() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(serve_once(
            listener,
            "HTTP/1.1 503 Service Unavailable\r\ncontent-length: 4\r\nconnection: close\r\n\r\nbusy",
        ));
        let url = format!("http://127.0.0.1:{port}/");
        assert_eq!(send(&url, "k", 1, "ping", "{}", true).await, Ok(503));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn resolves_names_through_the_pinned_addresses() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(serve_once(listener, NO_CONTENT));
        let url = format!("http://localhost:{port}/");
        assert_eq!(send(&url, "k", 7, "ping", "{}", true).await, Ok(204));
        let seen = server.await.unwrap();
        assert_eq!(
            seen.header("host"),
            Some(format!("localhost:{port}").as_str())
        );
    }

    #[tokio::test]
    async fn does_not_follow_redirects() {
        let elsewhere = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let elsewhere_port = elsewhere.local_addr().unwrap().port();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let response: &'static str = Box::leak(
            format!(
                "HTTP/1.1 307 Temporary Redirect\r\nlocation: http://127.0.0.1:{elsewhere_port}/\r\n\
                 content-length: 0\r\nconnection: close\r\n\r\n"
            )
            .into_boxed_str(),
        );
        let server = tokio::spawn(serve_once(listener, response));

        let url = format!("http://127.0.0.1:{port}/");
        assert_eq!(send(&url, "k", 1, "ping", "{}", true).await, Ok(307));
        server.await.unwrap();
        let followed = tokio::time::timeout(Duration::from_millis(300), elsewhere.accept()).await;
        assert!(followed.is_err(), "the redirect target was contacted");
    }

    #[tokio::test]
    async fn refuses_private_literals_without_connecting() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        for url in [
            format!("http://127.0.0.1:{port}/"),
            format!("http://[::ffff:127.0.0.1]:{port}/"),
            format!("http://0x7f.1:{port}/"),
            format!("http://localhost:{port}/"),
        ] {
            let result = send(&url, "k", 1, "ping", "{}", false).await;
            assert!(result.is_err(), "{url} was not refused");
        }
        let contacted = tokio::time::timeout(Duration::from_millis(200), listener.accept()).await;
        assert!(contacted.is_err(), "a refused target was contacted");
    }

    #[tokio::test]
    async fn bounds_a_delivery_that_never_answers() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            tokio::time::sleep(Duration::from_secs(5)).await;
            drop(stream);
        });
        let url = format!("http://127.0.0.1:{port}/");
        let started = std::time::Instant::now();
        let result =
            send_within(&url, "k", 1, "ping", "{}", true, Duration::from_millis(300)).await;
        assert_eq!(result, Err("webhook delivery timed out"));
        assert!(started.elapsed() < Duration::from_secs(2));
        server.abort();
    }

    #[tokio::test]
    async fn errors_never_quote_the_url_or_secret() {
        let secret = "topsecretvalue";
        for (url, allow) in [
            ("ftp://user.example.invalid/topsecretvalue", true),
            ("http://user:topsecretvalue@example.com/", true),
            ("http://10.0.0.1/topsecretvalue", false),
            (
                "http://name-that-does-not-exist.invalid/topsecretvalue",
                true,
            ),
        ] {
            let error = send(url, secret, 1, "ping", "{}", allow).await.unwrap_err();
            assert!(!error.contains(secret), "{error}");
            assert!(
                !error.contains("example") && !error.contains("invalid/"),
                "{error}"
            );
        }
    }

    #[tokio::test]
    async fn rejects_event_names_that_are_not_header_values() {
        let result = send("http://127.0.0.1:9/", "k", 1, "bad\nname", "{}", true).await;
        assert_eq!(result, Err("webhook event name is invalid"));
    }

    #[test]
    fn validate_url_rejects_bad_shapes() {
        for url in [
            "not a url",
            "ftp://example.com/",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "http://user@example.com/",
            "http://user:pass@example.com/",
            "https://example.com/#frag",
            "https://example.com/#",
            "http:///",
        ] {
            assert!(validate_url(url, true).is_err(), "{url} was accepted");
        }
        let long = format!("https://example.com/{}", "a".repeat(MAX_URL_LEN));
        assert!(validate_url(&long, true).is_err());
    }

    #[test]
    fn validate_url_errors_do_not_echo_the_url() {
        let error = validate_url("http://user:hunter2@example.com/", true).unwrap_err();
        let text = error.to_string();
        assert!(
            !text.contains("hunter2") && !text.contains("example.com"),
            "{text}"
        );
    }

    #[test]
    fn validate_url_accepts_public_targets() {
        for url in [
            "https://example.com/hook",
            "http://example.com:8080/a?b=c",
            "https://93.184.215.14/",
            "https://[2606:2800:21f:cb07:6820:80da:af6b:8b2c]/",
        ] {
            assert!(validate_url(url, false).is_ok(), "{url} was refused");
        }
    }

    #[test]
    fn validate_url_refuses_private_literals_unless_allowed() {
        for url in [
            "http://127.0.0.1/",
            "http://127.1/",
            "http://0x7f000001/",
            "http://2130706433/",
            "http://10.1.2.3/",
            "http://172.16.0.1/",
            "http://192.168.1.1/",
            "http://169.254.169.254/latest/meta-data",
            "http://100.64.0.1/",
            "http://[::1]/",
            "http://[::ffff:127.0.0.1]/",
            "http://[::ffff:a9fe:a9fe]/",
            "http://[fd00::1]/",
            "http://[fe80::1]/",
            "http://[64:ff9b::7f00:1]/",
            "http://[2002:7f00:1::]/",
            "http://[2001:db8::1]/",
            "http://localhost/",
            "http://LOCALHOST./",
            "http://api.localhost/",
        ] {
            assert!(validate_url(url, false).is_err(), "{url} was accepted");
            assert!(
                validate_url(url, true).is_ok(),
                "{url} was refused when allowed"
            );
        }
    }

    #[test]
    fn validate_url_always_refuses_non_unicast_literals() {
        for url in [
            "http://0.0.0.0/",
            "http://255.255.255.255/",
            "http://224.0.0.1/",
            "http://[::]/",
            "http://[ff02::1]/",
            "http://[::ffff:0.0.0.0]/",
        ] {
            assert!(validate_url(url, true).is_err(), "{url} was accepted");
            assert!(validate_url(url, false).is_err(), "{url} was accepted");
        }
    }

    #[test]
    fn pinning_refuses_any_private_answer() {
        let public: SocketAddr = "93.184.215.14:443".parse().unwrap();
        assert_eq!(pin_addresses([public, public], false), Ok(vec![public]));
        for private in [
            "127.0.0.1:443",
            "10.0.0.5:443",
            "[::1]:443",
            "[::ffff:127.0.0.1]:443",
            "[::ffff:10.0.0.5]:443",
            "[fc00::1]:443",
            "[2001::1]:443",
            "[100::1]:443",
            "[3fff::1]:443",
        ] {
            let private: SocketAddr = private.parse().unwrap();
            assert!(
                pin_addresses([public, private], false).is_err(),
                "{private}"
            );
            assert_eq!(pin_addresses([private], true), Ok(vec![private]));
        }
        let unspecified: SocketAddr = "0.0.0.0:443".parse().unwrap();
        assert!(pin_addresses([unspecified], true).is_err());
        assert!(pin_addresses([], true).is_err());
    }
}
