//! Browser and native clients against the production login-free router.

use super::*;
use axum::body::to_bytes;
use tower::ServiceExt;

const HOST: &str = "127.0.0.1:3456";
const FOREIGN: &str = "https://other.example";

fn deploy(public_url: Option<&str>, origins: &[&str]) -> Router {
    let pool = db::open_memory().unwrap();
    {
        let conn = pool.write().unwrap();
        db::queries::settings::ensure(&conn, false).unwrap();
        let admin = crate::first_boot::create_first_admin(&conn, "Operator", None, true).unwrap();
        let project = db::queries::create_project(
            &conn,
            &db::models::CreateProject {
                name: "Private project".into(),
                identifier: "PRIV".into(),
                lead_user_id: Some(admin.id),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(project.id, 1);
    }
    let mut cfg = Config::default();
    cfg.auth.required = false;
    cfg.server.host = "127.0.0.1".into();
    cfg.server.public_url = public_url.map(str::to_owned);
    cfg.server.cors_origins = origins.iter().map(|s| s.to_string()).collect();
    build_app(&cfg, pool, realtime::RealtimeHub::new(), Arc::from([]))
}

async fn send(app: &Router, builder: axum::http::request::Builder) -> Response {
    app.clone()
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

#[tokio::test]
async fn foreign_site_cannot_read_or_delete_a_private_project() {
    let app = deploy(None, &[]);
    let read = send(
        &app,
        Request::get("/api/projects")
            .header("host", HOST)
            .header("origin", FOREIGN),
    )
    .await;
    // Also exercise the actual DELETE: a browser might have cached a preflight.
    let delete = send(
        &app,
        Request::delete("/api/projects/1")
            .header("host", HOST)
            .header("origin", FOREIGN),
    )
    .await;
    let local = send(&app, Request::get("/api/projects").header("host", HOST)).await;
    assert_eq!(local.status(), StatusCode::OK);
    let projects: serde_json::Value =
        serde_json::from_slice(&to_bytes(local.into_body(), 8192).await.unwrap()).unwrap();
    assert_eq!(
        (
            read.status(),
            delete.status(),
            projects[0]["identifier"].as_str()
        ),
        (StatusCode::FORBIDDEN, StatusCode::FORBIDDEN, Some("PRIV")),
    );
    for response in [read, delete] {
        assert!(
            !response
                .headers()
                .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN)
        );
    }
}

#[tokio::test]
async fn empty_allowlist_grants_no_cross_origin_preflight() {
    let app = deploy(None, &[]);
    for (path, method) in [("/api/projects/1", "DELETE"), ("/mcp", "POST")] {
        let response = send(
            &app,
            Request::builder()
                .method(Method::OPTIONS)
                .uri(path)
                .header("host", HOST)
                .header("origin", FOREIGN)
                .header("access-control-request-method", method),
        )
        .await;
        assert_eq!(
            response.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN),
            None,
            "{path}"
        );
    }
}

#[tokio::test]
async fn invalid_or_foreign_origins_never_fall_back_to_operator() {
    let app = deploy(None, &["null"]);
    let request = || Request::get("/api/projects").header("host", HOST);
    for builder in [
        request().header("origin", "null"),
        request().header("origin", "http://127.0.0.1:3457"),
        request().header("origin", "https://127.0.0.1:3456"),
        request().header("origin", "http://127.0.0.1:3456/path"),
        request().header("origin", "http://user@127.0.0.1:3456"),
        Request::get("/api/projects")
            .header("host", "localhost")
            .header("origin", "http://localhost:99999"),
        request()
            .header("origin", "http://127.0.0.1:3456")
            .header("origin", FOREIGN),
        request()
            .header("origin", FOREIGN)
            .header("cookie", "lific_token=lific_sess_expired"),
        request()
            .header("origin", FOREIGN)
            .header("authorization", "Basic eDp5"),
    ] {
        let response = send(&app, builder).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert!(
            !response
                .headers()
                .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN)
        );
    }
}

#[tokio::test]
async fn untrusted_host_cannot_establish_its_own_origin() {
    let app = deploy(None, &[]);
    for request in [
        Request::get("/api/projects").header("host", "other.example:3456"),
        Request::post("/api/auth/auto-login")
            .header("host", "other.example:3456")
            .header("origin", "http://other.example:3456"),
    ] {
        assert_eq!(send(&app, request).await.status(), StatusCode::FORBIDDEN);
    }
}

#[tokio::test]
async fn auto_login_checks_the_origin_before_issuing_a_cookie() {
    let app = deploy(None, &[]);
    let login = |origin| {
        Request::post("/api/auth/auto-login")
            .header("host", "localhost:3456")
            .header("origin", origin)
    };
    let refused = send(&app, login(FOREIGN)).await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    assert!(!refused.headers().contains_key(header::SET_COOKIE));
    let local = send(&app, login("http://localhost:3456")).await;
    assert_eq!(local.status(), StatusCode::OK);
    assert!(local.headers().contains_key(header::SET_COOKIE));
}

#[tokio::test]
async fn proxy_and_explicit_browser_client_are_trusted_but_only_the_client_needs_cors() {
    let client = "https://client.example";
    let app = deploy(Some("https://tracker.lan/"), &[client]);
    let read = |origin| {
        Request::get("/api/projects")
            .header("host", HOST)
            .header("origin", origin)
    };
    let proxied = send(&app, read("https://tracker.lan")).await;
    assert_eq!(proxied.status(), StatusCode::OK);
    assert!(
        !proxied
            .headers()
            .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN)
    );
    let denied = send(&app, read(FOREIGN)).await;
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    assert!(
        !denied
            .headers()
            .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN)
    );

    for request in [
        Request::builder()
            .method(Method::OPTIONS)
            .uri("/api/projects/1")
            .header("access-control-request-method", "DELETE"),
        Request::delete("/api/projects/1"),
    ] {
        let response = send(&app, request.header("host", HOST).header("origin", client)).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
            client
        );
    }
}

#[tokio::test]
async fn native_mcp_can_initialize_but_a_foreign_site_cannot() {
    let app = deploy(None, &[]);
    for (origin, expected) in [
        (None, StatusCode::OK),
        (Some(FOREIGN), StatusCode::FORBIDDEN),
    ] {
        let mut request = Request::post("/mcp")
            .header("host", HOST)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream");
        if let Some(origin) = origin {
            request = request.header("origin", origin);
        }
        let response = app
            .clone()
            .oneshot(
                request
                    .body(authenticated_mcp_tests::initialize_body())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), expected, "{origin:?}");
    }
}
