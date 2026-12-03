//! Integration tests for schema v7 migration, color editor image assets, and color document storage.
use label_printer_platform::{
    editor_store::ResourceKind,
    store::{SCHEMA_VERSION, Store},
};
use rusqlite::{Connection, params};
use serde_json::json;
use std::path::PathBuf;

fn temp_db(tag: &str) -> PathBuf {
    let dir = PathBuf::from("work/tests");
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(format!("color-storage-{tag}-{}.db", uuid::Uuid::new_v4()))
}

#[test]
fn v6_database_upgrades_to_v7_preserving_mono_templates_datasets_and_drafts() {
    const { assert!(SCHEMA_VERSION >= 7) };
    let db_path = temp_db("v6-to-v7");
    let tpl_id = uuid::Uuid::new_v4().to_string();
    let ds_id = uuid::Uuid::new_v4().to_string();
    let draft_id = uuid::Uuid::new_v4().to_string();
    let mono_doc = json!({
        "schema_version": 1,
        "width_mm": 50.0,
        "height_mm": 18.0,
        "dpi": 360,
        "type_id": "general",
        "objects": []
    });
    let mono_dataset = json!({
        "columns": ["编号"],
        "rows": [["A01"]]
    });
    let mono_snapshot = json!({
        "document": mono_doc,
        "dataset": null
    });

    {
        let raw = Connection::open(&db_path).unwrap();
        raw.execute_batch(
            "CREATE TABLE printers(id TEXT PRIMARY KEY, data TEXT NOT NULL);
             CREATE TABLE jobs(
               id TEXT PRIMARY KEY, printer_id TEXT NOT NULL, status TEXT NOT NULL,
               created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL DEFAULT 0,
               payload_pruned_at INTEGER, data TEXT NOT NULL, payload BLOB NOT NULL,
               idem TEXT UNIQUE NOT NULL, fingerprint TEXT NOT NULL,
               priority INTEGER NOT NULL DEFAULT 50, queue_order INTEGER NOT NULL DEFAULT 0,
               batch_id TEXT);
             CREATE TABLE audit(
               seq INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL,
               action TEXT NOT NULL, subject TEXT NOT NULL, detail TEXT NOT NULL);
             CREATE TABLE editor_resources(
               id TEXT PRIMARY KEY, kind TEXT NOT NULL, name TEXT NOT NULL, data TEXT NOT NULL,
               summary TEXT NOT NULL, revision INTEGER NOT NULL, updated_at INTEGER NOT NULL);
             CREATE INDEX editor_kind ON editor_resources(kind, updated_at);
             CREATE TABLE print_batches(
               id TEXT PRIMARY KEY, fingerprint TEXT NOT NULL, job_ids TEXT NOT NULL);
             CREATE TABLE editor_drafts(
               id TEXT PRIMARY KEY, name TEXT NOT NULL, snapshot TEXT NOT NULL, summary TEXT NOT NULL,
               revision INTEGER NOT NULL, updated_at INTEGER NOT NULL);
             CREATE TABLE platform_settings(
               key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER NOT NULL);
             CREATE TABLE queue_state(id INTEGER PRIMARY KEY CHECK(id=1), revision INTEGER NOT NULL);
             INSERT INTO queue_state(id, revision) VALUES(1, 2);
             CREATE TABLE native_batches(
               id TEXT PRIMARY KEY, idem TEXT UNIQUE NOT NULL, fingerprint TEXT NOT NULL,
               name TEXT NOT NULL, created_at INTEGER NOT NULL, data TEXT NOT NULL,
               mode TEXT NOT NULL DEFAULT 'static_split', state TEXT NOT NULL DEFAULT 'settled',
               allocation TEXT);
             CREATE TABLE native_batch_variants(
               batch_id TEXT NOT NULL, variant_id TEXT NOT NULL, profile_key TEXT NOT NULL,
               data TEXT NOT NULL, payload BLOB NOT NULL, payload_pruned_at INTEGER,
               PRIMARY KEY(batch_id, variant_id));
             PRAGMA user_version = 6;",
        )
        .unwrap();
        raw.execute(
            "INSERT INTO editor_resources(id, kind, name, data, summary, revision, updated_at)
             VALUES(?1, 'template', '旧版单色模板', ?2, ?3, 2, 1700000001)",
            params![
                tpl_id,
                mono_doc.to_string(),
                json!({"type_id": "general", "width_mm": 50.0, "height_mm": 18.0, "objects": 0})
                    .to_string(),
            ],
        )
        .unwrap();
        raw.execute(
            "INSERT INTO editor_resources(id, kind, name, data, summary, revision, updated_at)
             VALUES(?1, 'dataset', '旧版数据集', ?2, ?3, 1, 1700000002)",
            params![
                ds_id,
                mono_dataset.to_string(),
                json!({"columns": 1, "rows": 1}).to_string(),
            ],
        )
        .unwrap();
        raw.execute(
            "INSERT INTO editor_drafts(id, name, snapshot, summary, revision, updated_at)
             VALUES(?1, '旧版单色草稿', ?2, ?3, 3, 1700000003)",
            params![
                draft_id,
                mono_snapshot.to_string(),
                json!({"objects": 0, "type_id": "general", "rows": 0}).to_string(),
            ],
        )
        .unwrap();
    }

    let store = Store::open(&db_path).unwrap();

    // All legacy mono rows remain intact via existing Store methods.
    let templates = store.resources(ResourceKind::Template).unwrap();
    assert_eq!(templates.len(), 1);
    assert_eq!(templates[0]["id"], tpl_id);
    assert_eq!(templates[0]["revision"], 2);
    let tpl_detail = store
        .resource(ResourceKind::Template, &tpl_id)
        .unwrap()
        .unwrap();
    assert_eq!(tpl_detail["document"], mono_doc);

    let datasets = store.resources(ResourceKind::Dataset).unwrap();
    assert_eq!(datasets.len(), 1);
    assert_eq!(datasets[0]["id"], ds_id);

    let drafts = store.drafts().unwrap();
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0]["id"], draft_id);
    assert_eq!(drafts[0]["revision"], 3);
    let draft_detail = store.draft(&draft_id).unwrap().unwrap();
    assert_eq!(draft_detail["snapshot"], mono_snapshot);

    // Inspect upgraded SQLite schema directly.
    let raw = Connection::open(&db_path).unwrap();
    let version: i32 = raw
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);

    let tpl_kind: String = raw
        .query_row(
            "SELECT editor_kind FROM editor_resources WHERE id=?1",
            [&tpl_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tpl_kind, "mono");

    let draft_kind: String = raw
        .query_row(
            "SELECT editor_kind FROM editor_drafts WHERE id=?1",
            [&draft_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(draft_kind, "mono");

    let assets_table: bool = raw
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='editor_assets')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(assets_table);

    let asset_cols: Vec<String> = raw
        .prepare("PRAGMA table_info(editor_assets)")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(1))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        asset_cols,
        vec![
            "id",
            "mime_type",
            "width",
            "height",
            "byte_len",
            "bytes",
            "created_at",
            "last_used_at"
        ]
    );
    drop(raw);
    drop(store);

    // Reopening an already-upgraded v7 database succeeds cleanly.
    let reopened = Store::open(&db_path).unwrap();
    assert_eq!(reopened.resources(ResourceKind::Template).unwrap().len(), 1);
    assert_eq!(reopened.drafts().unwrap().len(), 1);
}

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use label_printer_platform::{
    AppState, api,
    config::Config,
    editor_assets::{AssetQuota, MAX_ASSET_LONG_EDGE, MAX_ASSET_UPLOAD_BYTES, prepare_asset_image},
    worker::{self, RetentionBatchLimits},
};
use serde_json::Value;
use std::io::Cursor;
use tokio::sync::watch;
use tower::ServiceExt;

fn test_app(public_origin: Option<&str>) -> (AppState, Router) {
    let state = AppState::new(Config {
        listen: "127.0.0.1:0".into(),
        database: ":memory:".into(),
        token: format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4()),
        allow_loopback: true,
        allow_http_login: false,
        workers: 2,
        public_origin: public_origin.map(str::to_owned),
        allowed_ports: Vec::new(),
        job_payload_retention_days: 30,
        audit_retention_days: 180,
    })
    .unwrap();
    (state.clone(), api::router(state))
}

fn encode_png_rgb(img: &RgbImage) -> Vec<u8> {
    let mut buf = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(img.clone())
        .write_to(&mut buf, ImageFormat::Png)
        .unwrap();
    buf.into_inner()
}

fn encode_png_rgba(img: &RgbaImage) -> Vec<u8> {
    let mut buf = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(img.clone())
        .write_to(&mut buf, ImageFormat::Png)
        .unwrap();
    buf.into_inner()
}

/// Inserts a minimal EXIF APP1 segment with Orientation tag (0x0112) right after JPEG SOI.
fn jpeg_with_exif_orientation(img: &RgbImage, orientation: u16) -> Vec<u8> {
    let mut jpeg = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(img.clone())
        .write_to(&mut jpeg, ImageFormat::Jpeg)
        .unwrap();
    let raw = jpeg.into_inner();
    assert_eq!(&raw[..2], &[0xFF, 0xD8]);

    // Little-endian TIFF header + 1 IFD entry (tag 0x0112, type SHORT=3, count=1, value=orientation).
    let mut exif = Vec::new();
    exif.extend_from_slice(b"Exif\0\0");
    exif.extend_from_slice(b"II");
    exif.extend_from_slice(&42_u16.to_le_bytes());
    exif.extend_from_slice(&8_u32.to_le_bytes());
    exif.extend_from_slice(&1_u16.to_le_bytes());
    exif.extend_from_slice(&0x0112_u16.to_le_bytes());
    exif.extend_from_slice(&3_u16.to_le_bytes());
    exif.extend_from_slice(&1_u32.to_le_bytes());
    exif.extend_from_slice(&orientation.to_le_bytes());
    exif.extend_from_slice(&0_u16.to_le_bytes());
    exif.extend_from_slice(&0_u32.to_le_bytes());

    let seg_len = (exif.len() + 2) as u16;
    let mut out = Vec::with_capacity(raw.len() + exif.len() + 4);
    out.extend_from_slice(&raw[..2]);
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&seg_len.to_be_bytes());
    out.extend_from_slice(&exif);
    out.extend_from_slice(&raw[2..]);
    out
}

async fn send_req(
    router: &Router,
    method: Method,
    path: &str,
    headers: &[(&str, &str)],
    body: Vec<u8>,
) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let mut req = Request::builder().method(method).uri(path);
    if !headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case("host"))
    {
        req = req.header("host", "127.0.0.1:8080");
    }
    for (name, value) in headers {
        req = req.header(*name, *value);
    }
    let response = router
        .clone()
        .oneshot(req.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let resp_headers = response.headers().clone();
    let bytes = to_bytes(response.into_body(), 20 * 1024 * 1024)
        .await
        .unwrap()
        .to_vec();
    (status, resp_headers, bytes)
}

#[tokio::test]
async fn asset_http_upload_dedup_read_headers_etag_and_delete() {
    let (state, router) = test_app(None);
    let auth = format!("Bearer {}", state.config.token);

    // 1. Transparent RGBA PNG uploaded via JSON base64.
    let img = RgbaImage::from_fn(24, 16, |x, _| {
        if x < 12 {
            Rgba([220, 40, 40, 255])
        } else {
            Rgba([40, 120, 220, 128])
        }
    });
    let png_bytes = encode_png_rgba(&img);
    let body = json!({"payload_base64": STANDARD.encode(&png_bytes)})
        .to_string()
        .into_bytes();

    let (st, _, resp) = send_req(
        &router,
        Method::POST,
        "/api/editor/assets",
        &[
            ("authorization", &auth),
            ("content-type", "application/json"),
        ],
        body.clone(),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&resp)
    );
    let created: Value = serde_json::from_slice(&resp).unwrap();
    let asset_id = created["asset_id"].as_str().unwrap().to_owned();
    assert!(asset_id.starts_with("sha256_"));
    assert_eq!(asset_id.len(), 71);
    assert_eq!(created["mime_type"], "image/png");
    assert_eq!(created["width"], 24);
    assert_eq!(created["height"], 16);
    assert_eq!(created["deduplicated"], false);

    // 2. Re-uploading identical content via raw image/png deduplicates to same asset_id.
    let (st, _, resp) = send_req(
        &router,
        Method::POST,
        "/api/editor/assets",
        &[("authorization", &auth), ("content-type", "image/png")],
        png_bytes,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{}", String::from_utf8_lossy(&resp));
    let dup: Value = serde_json::from_slice(&resp).unwrap();
    assert_eq!(dup["asset_id"], asset_id);
    assert_eq!(dup["deduplicated"], true);

    // 3. GET returns exact image bytes, strict MIME, nosniff, private cache, and ETag.
    let asset_path = format!("/api/editor/assets/{asset_id}");
    let (st, headers, bytes) = send_req(
        &router,
        Method::GET,
        &asset_path,
        &[("authorization", &auth)],
        Vec::new(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "image/png");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(headers[header::CACHE_CONTROL], "private, max-age=86400");
    let etag = headers[header::ETAG].to_str().unwrap().to_owned();
    let decoded = image::load_from_memory(&bytes).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (24, 16));

    // Conditional GET with matching ETag returns 304.
    let (st, _, empty) = send_req(
        &router,
        Method::GET,
        &asset_path,
        &[("authorization", &auth), ("if-none-match", &etag)],
        Vec::new(),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_MODIFIED);
    assert!(empty.is_empty());

    // 4. DELETE removes unreferenced asset and subsequent GET returns 404.
    let (st, _, _) = send_req(
        &router,
        Method::DELETE,
        &asset_path,
        &[("authorization", &auth)],
        Vec::new(),
    )
    .await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (st, _, _) = send_req(
        &router,
        Method::GET,
        &asset_path,
        &[("authorization", &auth)],
        Vec::new(),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn asset_security_enforces_auth_csrf_upload_limit_format_rejection_and_id_format() {
    let (state, router) = test_app(Some("https://labels.example.test"));
    let auth = format!("Bearer {}", state.config.token);
    let valid_png = encode_png_rgb(&RgbImage::from_pixel(4, 4, Rgb([10, 20, 30])));

    // Unauthenticated upload and read are rejected with 401.
    let (st, _, _) = send_req(
        &router,
        Method::POST,
        "/api/editor/assets",
        &[("content-type", "image/png")],
        valid_png.clone(),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    let (st, _, _) = send_req(
        &router,
        Method::GET,
        &format!("/api/editor/assets/sha256_{}", "a".repeat(64)),
        &[],
        Vec::new(),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Cookie session login + CSRF / cross-site checks.
    let (st, login_headers, login_bytes) = send_req(
        &router,
        Method::POST,
        "/auth/login",
        &[
            ("origin", "https://labels.example.test"),
            ("content-type", "application/json"),
        ],
        json!({"access_key": state.config.token})
            .to_string()
            .into_bytes(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let cookie = login_headers[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    let csrf = serde_json::from_slice::<Value>(&login_bytes).unwrap()["csrf_token"]
        .as_str()
        .unwrap()
        .to_owned();

    // Missing CSRF token on upload -> 403.
    let (st, _, _) = send_req(
        &router,
        Method::POST,
        "/api/editor/assets",
        &[
            ("cookie", &cookie),
            ("origin", "https://labels.example.test"),
            ("content-type", "image/png"),
        ],
        valid_png.clone(),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // Valid cookie + CSRF succeeds.
    let (st, _, resp) = send_req(
        &router,
        Method::POST,
        "/api/editor/assets",
        &[
            ("cookie", &cookie),
            ("origin", "https://labels.example.test"),
            ("x-csrf-token", &csrf),
            ("content-type", "image/png"),
        ],
        valid_png.clone(),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let id = serde_json::from_slice::<Value>(&resp).unwrap()["asset_id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Cross-site GET -> 403.
    let (st, _, _) = send_req(
        &router,
        Method::GET,
        &format!("/api/editor/assets/{id}"),
        &[("cookie", &cookie), ("sec-fetch-site", "cross-site")],
        Vec::new(),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // Upload concurrency limit returns 429 before body decoding.
    let held = state.processing.clone().try_acquire_many_owned(2).unwrap();
    let (st, headers, _) = send_req(
        &router,
        Method::POST,
        "/api/editor/assets",
        &[
            ("authorization", &auth),
            ("content-type", "application/json"),
        ],
        b"{malformed".to_vec(),
    )
    .await;
    assert_eq!(st, StatusCode::TOO_MANY_REQUESTS);
    assert!(headers.contains_key(header::RETRY_AFTER));
    drop(held);

    // SVG / HTML / script payloads are rejected even when disguised as image/png or JSON.
    for (ct, payload) in [
        (
            "image/svg+xml",
            b"<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>".as_slice(),
        ),
        (
            "image/png",
            b"<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>".as_slice(),
        ),
        (
            "image/png",
            b"<!DOCTYPE html><html><script>x</script></html>".as_slice(),
        ),
        ("application/octet-stream", b"%PDF-1.4 fake".as_slice()),
    ] {
        let (st, _, _) = send_req(
            &router,
            Method::POST,
            "/api/editor/assets",
            &[("authorization", &auth), ("content-type", ct)],
            payload.to_vec(),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{ct}");
    }

    // Path characters and malformed asset IDs are rejected with 400 (or 404 when routing splits `/`).
    for bad_id in ["..", "sha256_short", "SHA256_UPPER", "not-an-asset"] {
        let (st, _, _) = send_req(
            &router,
            Method::GET,
            &format!("/api/editor/assets/{bad_id}"),
            &[("authorization", &auth)],
            Vec::new(),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{bad_id}");
    }
}

#[test]
fn asset_image_preparation_handles_exif_downscale_limits_quota_and_orphan_gc() {
    // 1. EXIF orientation 6 (90° CW): 16x8 image with red top-left becomes 8x16 with red top-right.
    let mut rect = RgbImage::from_pixel(16, 8, Rgb([255, 255, 255]));
    for y in 0..4 {
        for x in 0..4 {
            rect.put_pixel(x, y, Rgb([220, 20, 20]));
        }
    }
    let oriented_jpeg = jpeg_with_exif_orientation(&rect, 6);
    let prepared = prepare_asset_image(&oriented_jpeg).unwrap();
    assert_eq!(prepared.mime_type, "image/jpeg");
    assert_eq!((prepared.width, prepared.height), (8, 16));
    let decoded = image::load_from_memory(&prepared.bytes)
        .unwrap()
        .into_rgb8();
    let top_right = decoded.get_pixel(6, 1).0;
    let bottom_left = decoded.get_pixel(1, 14).0;
    assert!(top_right[0] > 170 && top_right[1] < 80, "{top_right:?}");
    assert!(
        bottom_left[0] > 230 && bottom_left[1] > 230,
        "{bottom_left:?}"
    );

    // 2. Proportional downscaling when long edge exceeds 2400 px.
    let wide = encode_png_rgb(&RgbImage::from_pixel(3000, 1500, Rgb([40, 120, 200])));
    let scaled = prepare_asset_image(&wide).unwrap();
    assert_eq!((scaled.width, scaled.height), (MAX_ASSET_LONG_EDGE, 1200));

    let tall = encode_png_rgb(&RgbImage::from_pixel(1200, 3000, Rgb([40, 120, 200])));
    let scaled_tall = prepare_asset_image(&tall).unwrap();
    assert_eq!(
        (scaled_tall.width, scaled_tall.height),
        (960, MAX_ASSET_LONG_EDGE)
    );

    // 3. Rejects payloads > 10 MiB and images exceeding 8192 px edge / 16M px.
    assert!(prepare_asset_image(&vec![0u8; MAX_ASSET_UPLOAD_BYTES + 1]).is_err());
    let over_edge = encode_png_rgb(&RgbImage::from_pixel(8193, 1, Rgb([0, 0, 0])));
    assert!(prepare_asset_image(&over_edge).is_err());

    // 4. Quota enforcement (count & byte caps) while allowing deduplication of existing asset.
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    let img_a = encode_png_rgb(&RgbImage::from_pixel(8, 8, Rgb([1, 2, 3])));
    let img_b = encode_png_rgb(&RgbImage::from_pixel(8, 8, Rgb([4, 5, 6])));
    let img_c = encode_png_rgb(&RgbImage::from_pixel(8, 8, Rgb([7, 8, 9])));
    let tight_count = AssetQuota {
        max_bytes: 1024 * 1024,
        max_count: 1,
    };
    let saved_a = store
        .save_editor_asset_with_quota(&img_a, tight_count, 1_800_000_000)
        .unwrap();
    assert!(!saved_a.deduplicated);
    // Dedup still succeeds even at max_count.
    let dup_a = store
        .save_editor_asset_with_quota(&img_a, tight_count, 1_800_000_010)
        .unwrap();
    assert!(dup_a.deduplicated);
    // Second distinct asset hits max_count.
    assert!(
        store
            .save_editor_asset_with_quota(&img_b, tight_count, 1_800_000_020)
            .is_err()
    );
    // Tight byte cap rejects new asset whose stored bytes exceed remaining budget.
    let tight_bytes = AssetQuota {
        max_bytes: saved_a.byte_len as u64,
        max_count: 10,
    };
    assert!(
        store
            .save_editor_asset_with_quota(&img_c, tight_bytes, 1_800_000_030)
            .is_err()
    );
}

#[tokio::test]
async fn retention_worker_prunes_only_expired_unreferenced_orphan_assets() {
    let db_path = temp_db("asset-gc");
    let state = AppState::new(Config {
        listen: "127.0.0.1:0".into(),
        database: db_path.clone(),
        token: "a".repeat(48),
        allow_loopback: true,
        allow_http_login: false,
        workers: 1,
        public_origin: None,
        allowed_ports: Vec::new(),
        job_payload_retention_days: 0,
        audit_retention_days: 0,
    })
    .unwrap();

    const DAY: i64 = 86_400;
    const NOW: i64 = 1_800_000_000;
    let old_orphan = state
        .store
        .save_editor_asset_with_quota(
            &encode_png_rgb(&RgbImage::from_pixel(4, 4, Rgb([10, 10, 10]))),
            AssetQuota::default(),
            NOW - 10 * DAY,
        )
        .unwrap();
    let fresh_orphan = state
        .store
        .save_editor_asset_with_quota(
            &encode_png_rgb(&RgbImage::from_pixel(4, 4, Rgb([20, 20, 20]))),
            AssetQuota::default(),
            NOW - 2 * DAY,
        )
        .unwrap();
    let old_referenced = state
        .store
        .save_editor_asset_with_quota(
            &encode_png_rgb(&RgbImage::from_pixel(4, 4, Rgb([30, 30, 30]))),
            AssetQuota::default(),
            NOW - 15 * DAY,
        )
        .unwrap();

    // Reference `old_referenced` from a color template row directly.
    {
        let raw = Connection::open(&db_path).unwrap();
        let doc = json!({
            "schema_version": 2,
            "background": { "kind": "image", "asset_id": old_referenced.asset_id },
            "objects": []
        });
        raw.execute(
            "INSERT INTO editor_resources(id, kind, editor_kind, name, data, summary, revision, updated_at)
             VALUES('color-ref-tpl', 'template', 'color', '引用资产', ?1, '{}', 1, ?2)",
            params![doc.to_string(), NOW - 15 * DAY],
        )
        .unwrap();
    }

    let (_tx, mut rx) = watch::channel(false);
    let stats =
        worker::run_retention_pass_with(&state, &mut rx, NOW, RetentionBatchLimits::default())
            .await
            .unwrap();
    assert_eq!(stats.editor_assets_deleted, 1);
    assert!(
        state
            .store
            .editor_asset(&old_orphan.asset_id)
            .unwrap()
            .is_none()
    );
    assert!(
        state
            .store
            .editor_asset(&fresh_orphan.asset_id)
            .unwrap()
            .is_some()
    );
    assert!(
        state
            .store
            .editor_asset(&old_referenced.asset_id)
            .unwrap()
            .is_some()
    );
}
