//! The embedded web client: complete, compressed once, immutable when versioned, and revalidated at `/`.
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Request, StatusCode, header},
};
use label_printer_platform::{AppState, api, config::Config, web_assets};
use std::{
    collections::{BTreeSet, VecDeque},
    fs,
    io::Read,
};
use tower::ServiceExt;

fn app() -> (String, Router) {
    let token = format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
    let state = AppState::new(Config {
        listen: "127.0.0.1:0".into(),
        database: ":memory:".into(),
        token: token.clone(),
        allow_loopback: true,
        allow_http_login: false,
        workers: 1,
        public_origin: None,
        allowed_ports: Vec::new(),
        job_payload_retention_days: 30,
        audit_retention_days: 180,
    })
    .unwrap();
    (token, api::router(state))
}

async fn get(
    router: &Router,
    path: &str,
    headers: &[(&str, &str)],
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut request = Request::builder()
        .uri(path)
        .header("host", "127.0.0.1:8080");
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let response = router
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let (parts, body) = response.into_parts();
    let bytes = to_bytes(body, usize::MAX).await.unwrap().to_vec();
    (parts.status, parts.headers, bytes)
}

/// Strips `//` and `/* ... */` comments and replaces template-literal bodies with spaces so
/// documentation comments or HTML snippets cannot mimic ES module imports.
fn strip_js_comments_and_templates(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'/' => {
                i += 2;
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
                out.push(' ');
            }
            q @ (b'\'' | b'"') => {
                let start = i;
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i = (i + 2).min(bytes.len());
                        continue;
                    }
                    if bytes[i] == q {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                out.push_str(&src[start..i]);
            }
            b'`' => {
                i += 1;
                out.push(' ');
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i = (i + 2).min(bytes.len());
                        continue;
                    }
                    if bytes[i] == b'`' {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                out.push(' ');
            }
            _ => {
                let ch = src[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    out
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

fn read_relative_js_specifier(s: &str) -> Option<(String, usize)> {
    let trimmed_len = s.len() - s.trim_start().len();
    let rest = &s[trimmed_len..];
    let quote = rest.as_bytes().first().copied()?;
    if quote != b'\'' && quote != b'"' {
        return None;
    }
    let after = &rest[1..];
    let end = after.find(quote as char)?;
    let spec = &after[..end];
    let consumed = trimmed_len + 1 + end + 1;
    let file = spec.strip_prefix("./")?;
    if file.ends_with(".js") && !file.contains('/') {
        Some((file.to_owned(), consumed))
    } else {
        None
    }
}

/// Extracts all relative `./*.js` static (`import`/`export ... from`, side-effect `import`)
/// and dynamic (`import('./*.js')`) module specifiers from a JS source file.
fn parse_relative_js_imports(src: &str) -> BTreeSet<String> {
    let cleaned = strip_js_comments_and_templates(src);
    let bytes = cleaned.as_bytes();
    let mut deps = BTreeSet::new();
    let mut i = 0;
    while i < bytes.len() {
        let prev_is_ident = i > 0 && is_ident_byte(bytes[i - 1]);
        let prev_is_dot = i > 0 && bytes[i - 1] == b'.';
        if !prev_is_ident && !prev_is_dot {
            if bytes[i..].starts_with(b"from")
                && !bytes.get(i + 4).copied().is_some_and(is_ident_byte)
                && let Some((file, consumed)) = read_relative_js_specifier(&cleaned[i + 4..])
            {
                deps.insert(file);
                i += 4 + consumed;
                continue;
            }
            if bytes[i..].starts_with(b"import")
                && !bytes.get(i + 6).copied().is_some_and(is_ident_byte)
            {
                let after_kw = &cleaned[i + 6..];
                if let Some((file, consumed)) = read_relative_js_specifier(after_kw) {
                    deps.insert(file);
                    i += 6 + consumed;
                    continue;
                }
                let trimmed = after_kw.trim_start();
                if let Some(inside_paren) = trimmed.strip_prefix('(')
                    && let Some((file, _)) = read_relative_js_specifier(inside_paren)
                {
                    deps.insert(file);
                }
            }
        }
        i += 1;
    }
    deps
}

fn html_attr_targets(html: &str, prefix: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(pos) = rest.find(prefix) {
        let after = &rest[pos + prefix.len()..];
        let Some(end) = after.find('"') else {
            break;
        };
        out.push(after[..end].to_owned());
        rest = &after[end + 1..];
    }
    out
}

fn reachable_native_js_modules(page: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let entries: BTreeSet<String> = html_attr_targets(page, "<script type=\"module\" src=\"/")
        .into_iter()
        .collect();
    assert!(
        !entries.is_empty(),
        "index.html must declare a module entry"
    );

    let mut reachable = entries.clone();
    let mut queue: VecDeque<String> = entries.iter().cloned().collect();
    while let Some(module) = queue.pop_front() {
        let src = fs::read_to_string(format!("web/{module}"))
            .unwrap_or_else(|e| panic!("failed to read imported module web/{module}: {e}"));
        for dep in parse_relative_js_imports(&src) {
            if reachable.insert(dep.clone()) {
                queue.push_back(dep);
            }
        }
    }
    (entries, reachable)
}

#[test]
fn native_imported_modules_match_preloads_and_embedded_assets() {
    let on_disk: BTreeSet<String> = fs::read_dir("web")
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    let page = fs::read_to_string("web/index.html").unwrap();
    let (entries, reachable_js) = reachable_native_js_modules(&page);
    let imported_js: BTreeSet<String> = reachable_js.difference(&entries).cloned().collect();

    let preload_list = html_attr_targets(&page, "<link rel=\"modulepreload\" href=\"/");
    let preloaded_js: BTreeSet<String> = preload_list.iter().cloned().collect();
    assert_eq!(
        preload_list.len(),
        preloaded_js.len(),
        "index.html contains duplicate modulepreload links"
    );
    assert_eq!(
        preloaded_js, imported_js,
        "preloaded modules in web/index.html must exactly match modules imported by the native page"
    );

    let mut expected_embedded: BTreeSet<String> = on_disk
        .iter()
        .filter(|name| !name.ends_with(".js"))
        .cloned()
        .collect();
    expected_embedded.extend(reachable_js.iter().cloned());

    let embedded: BTreeSet<String> = web_assets::names().map(str::to_owned).collect();
    assert_eq!(
        embedded, expected_embedded,
        "embedded assets must include all non-JS web assets plus only native-reachable JS modules"
    );
}

#[tokio::test]
async fn index_rewrites_asset_urls_to_immutable_versioned_paths_and_stays_no_cache() {
    let (_, router) = app();
    let ver = web_assets::version();
    assert_eq!(ver.len(), 16);

    let (status, headers, html_bytes) = get(&router, "/", &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "text/html; charset=utf-8");
    assert_eq!(headers[header::CACHE_CONTROL], "no-cache");
    assert_eq!(headers[header::VARY], "Accept-Encoding");
    let html = std::str::from_utf8(&html_bytes).unwrap();
    assert!(html.contains(&format!("href=\"/assets/{ver}/favicon.svg\"")));
    assert!(html.contains(&format!("href=\"/assets/{ver}/style.css\"")));
    assert!(html.contains(&format!("href=\"/assets/{ver}/editor.css\"")));
    assert!(html.contains(&format!("src=\"/assets/{ver}/app.js\"")));
    assert!(html.contains(&format!("href=\"/assets/{ver}/ui.js\"")));
    assert!(!html.contains("href=\"/style.css\""));
    assert!(!html.contains("src=\"/app.js\""));

    // Index supports gzip and 304 revalidation.
    let etag = headers[header::ETAG].to_str().unwrap().to_owned();
    let (status, gz_headers, packed) = get(&router, "/", &[("accept-encoding", "gzip")]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(gz_headers[header::CONTENT_ENCODING], "gzip");
    let mut unpacked = Vec::new();
    flate2::read::GzDecoder::new(packed.as_slice())
        .read_to_end(&mut unpacked)
        .unwrap();
    assert_eq!(unpacked, html_bytes);

    let (status, headers304, body304) = get(&router, "/", &[("if-none-match", &etag)]).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    assert!(body304.is_empty());
    assert_eq!(headers304[header::CACHE_CONTROL], "no-cache");

    // Versioned JS/CSS assets carry long-term immutable caching and serve exact file bytes.
    for (name, file, kind) in [
        ("style.css", "web/style.css", "text/css; charset=utf-8"),
        ("app.js", "web/app.js", "text/javascript; charset=utf-8"),
    ] {
        let source = fs::read(file).unwrap();
        let path = format!("/assets/{ver}/{name}");
        let (status, headers, plain) = get(&router, &path, &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(plain, source);
        assert_eq!(headers[header::CONTENT_TYPE], kind);
        assert_eq!(
            headers[header::CACHE_CONTROL],
            "public, max-age=31536000, immutable"
        );
        assert_eq!(headers[header::VARY], "Accept-Encoding");

        let (status, gz_headers, packed) =
            get(&router, &path, &[("accept-encoding", "br;q=1, gzip;q=0.8")]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(gz_headers[header::CONTENT_ENCODING], "gzip");
        assert!(packed.len() < source.len() / 2);
        let mut unpacked = Vec::new();
        flate2::read::GzDecoder::new(packed.as_slice())
            .read_to_end(&mut unpacked)
            .unwrap();
        assert_eq!(unpacked, source);

        let etag = headers[header::ETAG].to_str().unwrap();
        let (status, _, body) = get(&router, &path, &[("if-none-match", etag)]).await;
        assert_eq!(status, StatusCode::NOT_MODIFIED);
        assert!(body.is_empty());
    }

    // Wrong version or index.html under /assets/ must never be cached or served.
    for bad in [
        "/assets/0000000000000000/app.js",
        &format!("/assets/{ver}/index.html"),
        &format!("/assets/{ver}/missing.js"),
    ] {
        let (status, headers, _) = get(&router, bad, &[]).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{bad}");
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    }
}

#[tokio::test]
async fn unversioned_files_are_compressed_on_request_and_answer_304_when_unchanged() {
    let (_, router) = app();
    for (path, file, kind) in [
        ("/style.css", "web/style.css", "text/css; charset=utf-8"),
        ("/app.js", "web/app.js", "text/javascript; charset=utf-8"),
    ] {
        let source = fs::read(file).unwrap();
        let (status, headers, plain) = get(&router, path, &[]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(plain, source);
        assert_eq!(headers[header::CONTENT_TYPE], kind);
        assert_eq!(headers[header::CACHE_CONTROL], "no-cache");
        assert_eq!(headers[header::VARY], "Accept-Encoding");
        assert!(!headers.contains_key(header::CONTENT_ENCODING));
        let etag = headers[header::ETAG].to_str().unwrap().to_owned();

        // A strong validator for the same opaque value also matches on GET.
        let strong = etag.strip_prefix("W/").unwrap();
        assert_eq!(
            get(&router, path, &[("if-none-match", strong)]).await.0,
            StatusCode::NOT_MODIFIED
        );
        let (status, headers, packed) =
            get(&router, path, &[("accept-encoding", "br;q=1, gzip;q=0.8")]).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers[header::CONTENT_ENCODING], "gzip");
        assert_eq!(headers[header::ETAG], etag.as_str());
        assert!(packed.len() < source.len() / 2);
        let mut unpacked = Vec::new();
        flate2::read::GzDecoder::new(packed.as_slice())
            .read_to_end(&mut unpacked)
            .unwrap();
        assert_eq!(unpacked, source);

        // A refused coding is not used.
        let (_, headers, body) =
            get(&router, path, &[("accept-encoding", "gzip;q=0, identity")]).await;
        assert!(!headers.contains_key(header::CONTENT_ENCODING));
        assert_eq!(body, source);

        let other = format!("\"other\", {etag}");
        let (status, headers, body) = get(&router, path, &[("if-none-match", &other)]).await;
        assert_eq!(status, StatusCode::NOT_MODIFIED);
        assert!(body.is_empty());
        assert_eq!(headers[header::ETAG], etag.as_str());
        let (status, _, _) = get(&router, path, &[("if-none-match", "\"other\"")]).await;
        assert_eq!(status, StatusCode::OK);
        let (status, _, _) = get(&router, path, &[("if-none-match", "\"a,*,b\"")]).await;
        assert_eq!(status, StatusCode::OK);
    }
}

#[tokio::test]
async fn polled_api_endpoints_support_conditional_etag_while_keeping_no_store() {
    let (token, router) = app();
    let bearer = format!("Bearer {token}");
    for path in ["/api/overview", "/api/jobs", "/api/queue", "/api/audit"] {
        let (status, headers, body) =
            get(&router, path, &[("authorization", bearer.as_str())]).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
        assert!(!body.is_empty());
        let etag = headers[header::ETAG].to_str().unwrap().to_owned();

        let (status, headers304, body304) = get(
            &router,
            path,
            &[("authorization", bearer.as_str()), ("if-none-match", &etag)],
        )
        .await;
        assert_eq!(status, StatusCode::NOT_MODIFIED, "{path}");
        assert!(body304.is_empty());
        assert_eq!(headers304[header::CACHE_CONTROL], "no-store");
        assert_eq!(headers304[header::ETAG], etag.as_str());
    }

    // Static catalogue endpoints serve cached plain JSON or gzip on request, still with no-store.
    for path in [
        "/api/models",
        "/api/supplies",
        "/api/label-types",
        "/api/barcodes",
    ] {
        let (status, headers, plain) =
            get(&router, path, &[("authorization", bearer.as_str())]).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
        assert!(!headers.contains_key(header::CONTENT_ENCODING));
        let (status, gz_headers, packed) = get(
            &router,
            path,
            &[
                ("authorization", bearer.as_str()),
                ("accept-encoding", "gzip"),
            ],
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(gz_headers[header::CONTENT_ENCODING], "gzip");
        assert_eq!(gz_headers[header::CACHE_CONTROL], "no-store");
        assert!(packed.len() < plain.len() / 2);
        let mut unpacked = Vec::new();
        flate2::read::GzDecoder::new(packed.as_slice())
            .read_to_end(&mut unpacked)
            .unwrap();
        assert_eq!(unpacked, plain);
    }
}

#[tokio::test]
async fn only_listed_files_are_served_and_everything_else_is_never_stored() {
    let (_, router) = app();
    for path in ["/favicon.svg", "/favicon.ico"] {
        let (status, headers, body) = get(&router, path, &[]).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(headers[header::CONTENT_TYPE], "image/svg+xml");
        assert!(body.starts_with(b"<svg"));
    }
    for path in [
        "/Cargo.toml",
        "/..%2FCargo.toml",
        "/app.js.map",
        "/web/app.js",
        "/editor-canvas.js",
        "/editor-layouts.js",
        "/design-match.js",
        &format!("/assets/{}/editor-canvas.js", web_assets::version()),
    ] {
        let (status, headers, _) = get(&router, path, &[]).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    }
    // Runtime JSON packs used by the unified editor stay embedded and served.
    for path in [
        format!("/assets/{}/templates-asset.json", web_assets::version()),
        format!("/assets/{}/symbols-arrows.json", web_assets::version()),
    ] {
        let (status, headers, body) = get(&router, &path, &[]).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(headers[header::CONTENT_TYPE], "application/json");
        assert!(!body.is_empty());
    }
    let (status, headers, _) = get(&router, "/api/overview", &[]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    let (_, headers, _) = get(&router, "/healthz", &[]).await;
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
}

#[tokio::test]
async fn index_does_not_preload_color_editor_bundle_and_keeps_strict_csp() {
    let (_, router) = app();
    let ver = web_assets::version();
    let (status, headers, html_bytes) = get(&router, "/", &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers["content-security-policy"],
        "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data: blob:; font-src 'self'; connect-src 'self'; base-uri 'none'; object-src 'none'; frame-ancestors 'none'; form-action 'self'"
    );

    let html = std::str::from_utf8(&html_bytes).unwrap();
    assert!(html.contains(&format!("href=\"/assets/{ver}/unified-editor-host.js\"")));
    for forbidden in [
        "color-editor/entry.js",
        "color-editor/entry.css",
        "color-editor/chunks",
        "vendor-react",
        "vendor-konva",
    ] {
        assert!(
            !html.contains(forbidden),
            "index.html must not preload or reference {forbidden}"
        );
    }
}

#[tokio::test]
async fn versioned_color_editor_assets_support_immutable_cache_gzip_etag_and_reject_traversal() {
    let (_, router) = app();
    let ver = web_assets::version();

    let embedded_names: BTreeSet<String> = web_assets::color_editor_names()
        .map(str::to_owned)
        .collect();
    assert!(embedded_names.contains("color-editor/entry.js"));
    assert!(embedded_names.contains("color-editor/entry.css"));
    assert!(
        embedded_names.iter().all(|name| !name.ends_with(".map")),
        "sourcemap files must never be embedded"
    );

    for (subpath, expected_type) in [
        ("entry.js", "text/javascript; charset=utf-8"),
        ("entry.css", "text/css; charset=utf-8"),
    ] {
        let path = format!("/assets/{ver}/color-editor/{subpath}");
        let (status, headers, plain) = get(&router, &path, &[]).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert!(!plain.is_empty(), "{path}");
        assert_eq!(headers[header::CONTENT_TYPE], expected_type);
        assert_eq!(
            headers[header::CACHE_CONTROL],
            "public, max-age=31536000, immutable"
        );
        assert_eq!(headers[header::VARY], "Accept-Encoding");
        assert!(!headers.contains_key(header::CONTENT_ENCODING));
        assert_eq!(
            headers["content-security-policy"],
            "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data: blob:; font-src 'self'; connect-src 'self'; base-uri 'none'; object-src 'none'; frame-ancestors 'none'; form-action 'self'"
        );

        let text = std::str::from_utf8(&plain).unwrap();
        if subpath == "entry.js" {
            assert!(text.contains("mountUnifiedEditor"));
            if web_assets::color_editor_embedded() {
                let on_disk = fs::read("frontend/color-editor/dist/entry.js").unwrap();
                assert_eq!(plain, on_disk);
            } else {
                assert!(text.contains("data-color-editor-fallback"));
            }
        }

        let (status, gz_headers, packed) =
            get(&router, &path, &[("accept-encoding", "br;q=1, gzip;q=0.8")]).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(gz_headers[header::CONTENT_ENCODING], "gzip");
        let mut unpacked = Vec::new();
        flate2::read::GzDecoder::new(packed.as_slice())
            .read_to_end(&mut unpacked)
            .unwrap();
        assert_eq!(unpacked, plain);

        let (_, plain_headers, plain_again) =
            get(&router, &path, &[("accept-encoding", "gzip;q=0, identity")]).await;
        assert!(!plain_headers.contains_key(header::CONTENT_ENCODING));
        assert_eq!(plain_again, plain);

        let etag = headers[header::ETAG].to_str().unwrap();
        let (status, headers304, body304) = get(&router, &path, &[("if-none-match", etag)]).await;
        assert_eq!(status, StatusCode::NOT_MODIFIED);
        assert!(body304.is_empty());
        assert_eq!(
            headers304[header::CACHE_CONTROL],
            "public, max-age=31536000, immutable"
        );
    }

    for bad in [
        "/assets/0000000000000000/color-editor/entry.js".to_owned(),
        format!("/assets/{ver}/color-editor/../app.js"),
        format!("/assets/{ver}/color-editor/..%2Fapp.js"),
        format!("/assets/{ver}/color-editor/chunks/..%2F..%2Fapp.js"),
        format!("/assets/{ver}/color-editor/./entry.js"),
        format!("/assets/{ver}/color-editor/chunks%5Centry.js"),
        format!("/assets/{ver}/color-editor/missing.js"),
        format!("/assets/{ver}/color-editor/chunks/missing.js"),
        format!("/assets/{ver}/color-editor/entry.js.map"),
        format!("/assets/{ver}/color-editor/manifest.json"),
        format!("/assets/{ver}/color-editor/index.html"),
        format!("/assets/{ver}/color-editor/notes.txt"),
        "/color-editor/entry.js".to_owned(),
    ] {
        let (status, headers, _) = get(&router, &bad, &[]).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{bad}");
        assert_eq!(headers[header::CACHE_CONTROL], "no-store", "{bad}");
    }
}
