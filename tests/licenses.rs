//! Integration tests for the unauthenticated `/licenses` endpoint, web entry link,
//! and `/agent/download/` license distribution allowlist.

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Method, Request, StatusCode, header},
};
use label_printer_platform::{AppState, api, config::Config};
use std::{fs, io::Read};
use tower::ServiceExt;

fn test_router() -> (AppState, Router) {
    let token = format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
    let state = AppState::new(Config {
        listen: "127.0.0.1:0".into(),
        database: ":memory:".into(),
        token,
        allow_loopback: true,
        allow_http_login: false,
        workers: 1,
        public_origin: None,
        allowed_ports: Vec::new(),
        job_payload_retention_days: 30,
        audit_retention_days: 180,
    })
    .unwrap();
    let router = api::router(state.clone());
    (state, router)
}

async fn send(
    router: &Router,
    method: Method,
    path: &str,
    headers: &[(&str, &str)],
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut req = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "127.0.0.1:8080");
    for (name, value) in headers {
        req = req.header(*name, *value);
    }
    let resp = router
        .clone()
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let (parts, body) = resp.into_parts();
    let bytes = to_bytes(body, usize::MAX).await.unwrap().to_vec();
    (parts.status, parts.headers, bytes)
}

#[tokio::test]
async fn licenses_route_serves_project_license_and_third_party_notices_without_login() {
    let (_, router) = test_router();

    let (status, headers, plain) = send(&router, Method::GET, "/licenses", &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "text/plain; charset=utf-8");
    assert_eq!(headers[header::CACHE_CONTROL], "no-cache");
    assert_eq!(headers[header::VARY], "Accept-Encoding");
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert!(!headers.contains_key(header::CONTENT_ENCODING));

    let text = std::str::from_utf8(&plain).expect("valid UTF-8");
    let root_license = fs::read_to_string("LICENSE").unwrap();
    let root_notices = fs::read_to_string("THIRD-PARTY-NOTICES.txt").unwrap();
    assert!(text.contains(root_license.trim()));
    assert!(text.contains(root_notices.trim()));
    for expected in ["axum", "rusqlite", "rustls", "aws-lc-sys", "react", "konva"] {
        assert!(text.contains(expected), "missing {expected} in /licenses");
    }

    // Gzip encoding round-trips cleanly.
    let (gz_status, gz_headers, packed) = send(
        &router,
        Method::GET,
        "/licenses",
        &[("accept-encoding", "gzip")],
    )
    .await;
    assert_eq!(gz_status, StatusCode::OK);
    assert_eq!(gz_headers[header::CONTENT_ENCODING], "gzip");
    assert!(packed.len() < plain.len() / 2);
    let mut unpacked = Vec::new();
    flate2::read::GzDecoder::new(packed.as_slice())
        .read_to_end(&mut unpacked)
        .unwrap();
    assert_eq!(unpacked, plain);

    // Conditional ETag returns 304 Not Modified.
    let etag = headers[header::ETAG].to_str().unwrap();
    let (status304, _, body304) = send(
        &router,
        Method::GET,
        "/licenses",
        &[("if-none-match", etag)],
    )
    .await;
    assert_eq!(status304, StatusCode::NOT_MODIFIED);
    assert!(body304.is_empty());

    // Strictly read-only.
    let (post_status, _, _) = send(&router, Method::POST, "/licenses", &[]).await;
    assert_eq!(post_status, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn index_html_exposes_open_source_license_entry_without_rewriting_route() {
    let (_, router) = test_router();
    let (status, _, body) = send(&router, Method::GET, "/", &[]).await;
    assert_eq!(status, StatusCode::OK);
    let html = std::str::from_utf8(&body).unwrap();
    assert!(html.contains(r#"id="licenses-link""#));
    assert!(html.contains(r#"href="/licenses""#));
    assert!(html.contains(r#"data-tip="开源许可""#));
    assert!(html.contains(r#"data-icon="document""#));
}

#[tokio::test]
async fn agent_download_serves_allowlisted_license_and_notices_as_plain_text() {
    let (state, router) = test_router();
    let dist_dir = std::env::temp_dir().join(format!("lp-agent-dist-lic-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dist_dir).unwrap();
    let root_license = fs::read_to_string("LICENSE").unwrap();
    let root_notices = fs::read_to_string("THIRD-PARTY-NOTICES.txt").unwrap();
    fs::write(dist_dir.join("LICENSE"), &root_license).unwrap();
    fs::write(dist_dir.join("THIRD-PARTY-NOTICES.txt"), &root_notices).unwrap();
    state.agents.set_dist_dir(dist_dir.clone());

    for (file, expected) in [
        ("LICENSE", root_license),
        ("THIRD-PARTY-NOTICES.txt", root_notices),
    ] {
        let path = format!("/agent/download/{file}");
        let (status, headers, body) = send(&router, Method::GET, &path, &[]).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(headers[header::CONTENT_TYPE], "text/plain; charset=utf-8");
        assert_eq!(std::str::from_utf8(&body).unwrap(), expected);
    }

    let _ = fs::remove_dir_all(&dist_dir);
}
