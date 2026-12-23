//! The web UI's files, and how they answer a request.
//!
//! Release builds carry `web/dist` inside the executable, compressed by
//! `build.rs`, and send those bytes as they are. Development builds read
//! `web/dist` from disk on every request and leave compression to the server's
//! own layer, so a rebuilt frontend shows up without recompiling.

use std::borrow::Cow;

use axum::{
    body::{Body, Bytes},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};

/// Marks a response whose encoding is already settled, so the compression
/// layer leaves it alone.
#[derive(Clone, Copy)]
pub(crate) struct EncodingSettled;

#[cfg_attr(not(any(embedded_web_ui, test)), allow(dead_code))]
struct EmbeddedAsset {
    path: &'static str,
    /// Identifies the uncompressed content.
    hash: &'static str,
    body: EmbeddedBody,
}

#[cfg_attr(not(any(embedded_web_ui, test)), allow(dead_code))]
enum EmbeddedBody {
    Plain(&'static [u8]),
    Compressed {
        brotli: &'static [u8],
        gzip: &'static [u8],
    },
}

/// The response for the file at `path`, or `None` when the web UI has no such
/// file.
#[cfg(embedded_web_ui)]
pub(crate) fn respond(path: &str, request: &HeaderMap) -> Option<Response> {
    static ASSETS: &[EmbeddedAsset] = include!(concat!(env!("OUT_DIR"), "/web_assets.rs"));
    let index = ASSETS
        .binary_search_by_key(&path, |asset| asset.path)
        .ok()?;
    Some(ASSETS[index].respond(request))
}

/// See the embedded version above.
#[cfg(not(embedded_web_ui))]
pub(crate) fn respond(path: &str, _request: &HeaderMap) -> Option<Response> {
    use std::path::{Component, Path};

    let relative = Path::new(path);
    if !relative
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        return None;
    }
    let content = std::fs::read(Path::new(env!("LIFIC_WEB_DIST")).join(relative)).ok()?;
    Some((file_headers(path), content).into_response())
}

#[cfg_attr(not(any(embedded_web_ui, test)), allow(dead_code))]
impl EmbeddedAsset {
    fn respond(&self, request: &HeaderMap) -> Response {
        let (encoding, body) = match self.body {
            EmbeddedBody::Plain(content) => (None, Cow::Borrowed(content)),
            EmbeddedBody::Compressed { brotli, gzip } => match preferred_encoding(request) {
                Some(Encoding::Brotli) => (Some("br"), Cow::Borrowed(brotli)),
                Some(Encoding::Gzip) => (Some("gzip"), Cow::Borrowed(gzip)),
                None => (None, Cow::Owned(gunzip(gzip))),
            },
        };
        // Each encoding is its own representation and needs its own tag.
        let tag = match encoding {
            Some(encoding) => format!("\"{}-{encoding}\"", self.hash),
            None => format!("\"{}\"", self.hash),
        };
        let unchanged = already_has(request, &tag);

        let mut response = file_headers(self.path).into_response();
        response.extensions_mut().insert(EncodingSettled);
        let headers = response.headers_mut();
        headers.insert(
            header::ETAG,
            HeaderValue::try_from(tag).expect("a hex tag is a valid header"),
        );
        if matches!(self.body, EmbeddedBody::Compressed { .. }) {
            headers.insert(
                header::VARY,
                HeaderValue::from_static(header::ACCEPT_ENCODING.as_str()),
            );
        }
        if unchanged {
            headers.remove(header::CONTENT_TYPE);
            *response.status_mut() = StatusCode::NOT_MODIFIED;
            return response;
        }
        if let Some(encoding) = encoding {
            headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static(encoding));
        }
        // Set here rather than from the body, which a HEAD answer drops.
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from(body.len()));
        *response.body_mut() = Body::from(match body {
            Cow::Borrowed(content) => Bytes::from_static(content),
            Cow::Owned(content) => Bytes::from(content),
        });
        response
    }
}

fn file_headers(path: &str) -> [(header::HeaderName, &'static str); 2] {
    // Vite emits content-hashed filenames under assets/ (e.g.
    // index-xkSiPCqs.js), so those are safe to cache forever: a new build
    // changes the hash and thus the URL. Everything else (index.html, favicon)
    // is checked every time so a redeploy is picked up immediately.
    let cache_control = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    [
        (header::CONTENT_TYPE, content_type(path)),
        (header::CACHE_CONTROL, cache_control),
    ]
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map_or("", |(_, extension)| extension) {
        "html" => "text/html",
        "js" | "mjs" => "text/javascript",
        "css" => "text/css",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "wasm" => "application/wasm",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "txt" => "text/plain",
        "xml" => "text/xml",
        "pdf" => "application/pdf",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        _ => "application/octet-stream",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Encoding {
    Brotli,
    Gzip,
}

/// The smallest encoding the client accepts, or `None` for plain bytes.
fn preferred_encoding(request: &HeaderMap) -> Option<Encoding> {
    let (mut brotli, mut gzip, mut any) = (None, None, None);
    for item in request
        .get_all(header::ACCEPT_ENCODING)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
    {
        let mut parts = item.split(';');
        let name = parts.next().unwrap_or("").trim();
        let quality = parts
            .find_map(|part| {
                let (key, value) = part.split_once('=')?;
                key.trim().eq_ignore_ascii_case("q").then_some(value.trim())
            })
            .map_or(1.0, |value| value.parse::<f32>().unwrap_or(0.0));
        if name.eq_ignore_ascii_case("br") {
            brotli = Some(quality);
        } else if name.eq_ignore_ascii_case("gzip") || name.eq_ignore_ascii_case("x-gzip") {
            gzip = Some(quality);
        } else if name == "*" {
            any = Some(quality);
        }
    }
    let brotli = brotli.or(any).unwrap_or(0.0);
    let gzip = gzip.or(any).unwrap_or(0.0);
    if brotli > 0.0 && brotli >= gzip {
        Some(Encoding::Brotli)
    } else if gzip > 0.0 {
        Some(Encoding::Gzip)
    } else {
        None
    }
}

/// Whether `If-None-Match` names this representation.
fn already_has(request: &HeaderMap, tag: &str) -> bool {
    request
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .any(|known| known == "*" || known.strip_prefix("W/").unwrap_or(known) == tag)
}

fn gunzip(content: &[u8]) -> Vec<u8> {
    use std::io::Read as _;

    // A gzip file ends with its unpacked length.
    let length = content
        .last_chunk::<4>()
        .map_or(0, |bytes| u32::from_le_bytes(*bytes) as usize);
    let mut plain = Vec::with_capacity(length);
    flate2::read::GzDecoder::new(content)
        .read_to_end(&mut plain)
        .expect("the embedded web UI is valid gzip");
    plain
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, extract::Request, http::Method};
    use std::io::Read as _;
    use tower::ServiceExt;

    const SCRIPT: &str = "assets/index-1.js";

    fn text() -> String {
        "export const label = 'issue';\n".repeat(400)
    }

    fn leak(bytes: Vec<u8>) -> &'static [u8] {
        Box::leak(bytes.into_boxed_slice())
    }

    fn compressed(path: &'static str) -> EmbeddedAsset {
        let text = text();
        let mut brotli = Vec::new();
        brotli::BrotliCompress(&mut text.as_bytes(), &mut brotli, &Default::default()).unwrap();
        let mut gzip = Vec::new();
        flate2::read::GzEncoder::new(text.as_bytes(), flate2::Compression::best())
            .read_to_end(&mut gzip)
            .unwrap();
        EmbeddedAsset {
            path,
            hash: "00c0ffee",
            body: EmbeddedBody::Compressed {
                brotli: leak(brotli),
                gzip: leak(gzip),
            },
        }
    }

    fn plain(path: &'static str) -> EmbeddedAsset {
        EmbeddedAsset {
            path,
            hash: "00c0ffee",
            body: EmbeddedBody::Plain(leak(vec![7; 5000])),
        }
    }

    /// The answer a client gets, through the compression layer the server
    /// wraps around everything.
    async fn fetch(
        asset: EmbeddedAsset,
        method: Method,
        request_headers: &[(header::HeaderName, &str)],
    ) -> (StatusCode, HeaderMap, Vec<u8>) {
        let asset = std::sync::Arc::new(asset);
        let app =
            crate::server::with_compression(Router::new().fallback(move |request: Request| {
                let asset = asset.clone();
                async move { asset.respond(request.headers()) }
            }));
        let mut request = Request::builder().method(method).uri("/file");
        for (name, value) in request_headers {
            request = request.header(name, *value);
        }
        let response = app
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let (parts, body) = response.into_parts();
        let body = axum::body::to_bytes(body, usize::MAX).await.unwrap();
        (parts.status, parts.headers, body.to_vec())
    }

    fn value(headers: &HeaderMap, name: header::HeaderName) -> Option<&str> {
        headers.get(name).map(|value| value.to_str().unwrap())
    }

    fn unpack(encoding: Option<&str>, body: &[u8]) -> String {
        let mut text = String::new();
        match encoding {
            Some("br") => brotli::Decompressor::new(body, 4096).read_to_string(&mut text),
            Some("gzip") => flate2::read::GzDecoder::new(body).read_to_string(&mut text),
            None => return String::from_utf8(body.to_vec()).unwrap(),
            Some(other) => panic!("unexpected encoding {other}"),
        }
        .unwrap();
        text
    }

    #[tokio::test]
    async fn text_is_sent_in_the_best_encoding_the_client_accepts() {
        for (accept, expected) in [
            (Some("gzip, deflate, br, zstd"), Some("br")),
            (Some("gzip, deflate"), Some("gzip")),
            (Some("GZIP"), Some("gzip")),
            (Some("br;q=0.5, gzip;q=0.8"), Some("gzip")),
            (Some("br;q=0, gzip"), Some("gzip")),
            (Some("*"), Some("br")),
            (Some("br;q=0, *;q=0.1"), Some("gzip")),
            (Some("deflate, zstd"), None),
            (Some("identity"), None),
            (Some("br;q=0, gzip;q=0"), None),
            (Some(""), None),
            (None, None),
        ] {
            let request: Vec<_> = accept
                .map(|accept| (header::ACCEPT_ENCODING, accept))
                .into_iter()
                .collect();
            let (status, headers, body) = fetch(compressed(SCRIPT), Method::GET, &request).await;
            let encoding = value(&headers, header::CONTENT_ENCODING);
            assert_eq!(status, StatusCode::OK);
            assert_eq!(encoding, expected, "Accept-Encoding: {accept:?}");
            assert_eq!(unpack(encoding, &body), text());
            assert_eq!(
                value(&headers, header::CONTENT_LENGTH),
                Some(body.len().to_string().as_str())
            );
            assert_eq!(value(&headers, header::VARY), Some("accept-encoding"));
            assert_eq!(
                value(&headers, header::CONTENT_TYPE),
                Some("text/javascript")
            );
            assert_eq!(
                value(&headers, header::CACHE_CONTROL),
                Some("public, max-age=31536000, immutable")
            );
        }
    }

    #[tokio::test]
    async fn files_kept_plain_are_never_encoded() {
        for path in ["logo.webp", "assets/body-1.woff2"] {
            let (_, headers, body) = fetch(
                plain(path),
                Method::GET,
                &[(header::ACCEPT_ENCODING, "gzip, br")],
            )
            .await;
            assert_eq!(value(&headers, header::CONTENT_ENCODING), None, "{path}");
            assert_eq!(value(&headers, header::VARY), None, "{path}");
            assert_eq!(value(&headers, header::CONTENT_LENGTH), Some("5000"));
            assert_eq!(body, vec![7; 5000]);
        }
    }

    #[tokio::test]
    async fn a_known_copy_is_answered_with_not_modified() {
        let accept = (header::ACCEPT_ENCODING, "br, gzip");
        let page = "index.html";
        let (_, headers, _) =
            fetch(compressed(page), Method::GET, std::slice::from_ref(&accept)).await;
        let brotli_tag = value(&headers, header::ETAG).unwrap().to_owned();
        let (_, headers, _) = fetch(compressed(page), Method::GET, &[]).await;
        assert_ne!(value(&headers, header::ETAG), Some(brotli_tag.as_str()));

        for known in [
            brotli_tag.clone(),
            format!("W/{brotli_tag}"),
            format!("\"old\", {brotli_tag}"),
            "*".to_owned(),
        ] {
            let (status, headers, body) = fetch(
                compressed(page),
                Method::GET,
                &[accept.clone(), (header::IF_NONE_MATCH, &known)],
            )
            .await;
            assert_eq!(status, StatusCode::NOT_MODIFIED, "If-None-Match: {known}");
            assert!(body.is_empty());
            assert_eq!(value(&headers, header::ETAG), Some(brotli_tag.as_str()));
            assert_eq!(value(&headers, header::CACHE_CONTROL), Some("no-cache"));
            assert_eq!(value(&headers, header::VARY), Some("accept-encoding"));
            assert_eq!(value(&headers, header::CONTENT_ENCODING), None);
        }

        // The brotli copy says nothing about the plain one.
        for request in [
            vec![(header::IF_NONE_MATCH, brotli_tag.as_str())],
            vec![accept.clone(), (header::IF_NONE_MATCH, "\"old\"")],
        ] {
            let (status, _, _) = fetch(compressed(page), Method::GET, &request).await;
            assert_eq!(status, StatusCode::OK);
        }
    }

    #[tokio::test]
    async fn head_describes_the_body_and_ranges_get_the_whole_file() {
        for accept in ["br", "gzip", "identity"] {
            let accept = (header::ACCEPT_ENCODING, accept);
            let (_, get, body) = fetch(
                compressed(SCRIPT),
                Method::GET,
                std::slice::from_ref(&accept),
            )
            .await;
            let (status, head, empty) = fetch(
                compressed(SCRIPT),
                Method::HEAD,
                std::slice::from_ref(&accept),
            )
            .await;
            assert_eq!(status, StatusCode::OK);
            assert!(empty.is_empty());
            assert_eq!(head, get);

            let (status, headers, whole) = fetch(
                compressed(SCRIPT),
                Method::GET,
                &[accept, (header::RANGE, "bytes=0-9")],
            )
            .await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(headers.get(header::CONTENT_RANGE), None);
            assert_eq!(headers.get(header::ACCEPT_RANGES), None);
            assert_eq!(whole, body);
        }
    }

    #[test]
    fn browsers_get_the_type_each_kind_of_file_needs() {
        for (path, expected) in [
            ("index.html", "text/html"),
            ("assets/index-1.js", "text/javascript"),
            ("assets/index-1.css", "text/css"),
            ("manifest.webmanifest", "application/manifest+json"),
            ("assets/engine-1.wasm", "application/wasm"),
            ("assets/body-1.woff2", "font/woff2"),
            ("favicon.png", "image/png"),
            ("logo.webp", "image/webp"),
            ("assets/mark-1.svg", "image/svg+xml"),
            ("LICENSE", "application/octet-stream"),
        ] {
            assert_eq!(content_type(path), expected, "{path}");
        }
    }

    #[cfg(not(embedded_web_ui))]
    #[test]
    fn development_builds_never_read_outside_the_bundle() {
        for path in [
            "../package.json",
            "/etc/hostname",
            "assets/../../index.html",
            "",
        ] {
            assert!(respond(path, &HeaderMap::new()).is_none(), "{path}");
        }
    }
}
