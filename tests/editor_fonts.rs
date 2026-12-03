//! Integration tests for platform font library (schema v10, binary magic/name parsing,
//! deduplication, quota enforcement, HTTP API headers/caching/auth, and audit trail).
use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::{Compression, write::ZlibEncoder};
use label_printer_platform::{
    AppState, api,
    config::Config,
    editor_fonts::{
        DeleteFontOutcome, FontQuota, FontStoreError, MAX_FONT_UPLOAD_BYTES, is_valid_font_id,
        prepare_font, sanitize_font_family,
    },
    store::{AuditQuery, SCHEMA_VERSION, Store},
};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::{io::Write, path::PathBuf};
use tower::ServiceExt;

fn temp_db(tag: &str) -> PathBuf {
    let dir = PathBuf::from("work/tests");
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(format!("editor-fonts-{tag}-{}.db", uuid::Uuid::new_v4()))
}

/// Builds a minimal valid OpenType `name` table containing `(platform_id, encoding_id, language_id, name_id, text)`.
fn build_name_table(records: &[(u16, u16, u16, u16, &str)]) -> Vec<u8> {
    let mut strings = Vec::new();
    let mut encoded_records = Vec::new();
    for &(platform, encoding, lang, name_id, text) in records {
        let offset = strings.len() as u16;
        let bytes: Vec<u8> = if platform == 1 && encoding == 0 {
            text.as_bytes().to_vec()
        } else {
            text.encode_utf16()
                .flat_map(|unit| unit.to_be_bytes())
                .collect()
        };
        let len = bytes.len() as u16;
        strings.extend_from_slice(&bytes);
        encoded_records.push((platform, encoding, lang, name_id, len, offset));
    }
    let string_offset = (6 + encoded_records.len() * 12) as u16;
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_be_bytes()); // format = 0
    out.extend_from_slice(&(encoded_records.len() as u16).to_be_bytes());
    out.extend_from_slice(&string_offset.to_be_bytes());
    for (platform, encoding, lang, name_id, len, offset) in encoded_records {
        out.extend_from_slice(&platform.to_be_bytes());
        out.extend_from_slice(&encoding.to_be_bytes());
        out.extend_from_slice(&lang.to_be_bytes());
        out.extend_from_slice(&name_id.to_be_bytes());
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(&offset.to_be_bytes());
    }
    out.extend_from_slice(&strings);
    out
}

/// Builds a minimal structurally valid SFNT (TTF or OTF) buffer with `head` + `name` tables.
fn build_sfnt(sfnt_version: [u8; 4], name_table: &[u8], salt: u32) -> Vec<u8> {
    let mut head_table = vec![0u8; 54];
    head_table[0..4].copy_from_slice(&[0x00, 0x01, 0x00, 0x00]);
    head_table[12..16].copy_from_slice(&[0x5F, 0x0F, 0x3C, 0xF5]); // magicNumber
    head_table[16..20].copy_from_slice(&salt.to_be_bytes());

    let tables: [([u8; 4], &[u8]); 2] = [(*b"head", &head_table), (*b"name", name_table)];
    let num_tables = tables.len() as u16;
    let dir_end = 12 + tables.len() * 16;

    let mut out = Vec::new();
    out.extend_from_slice(&sfnt_version);
    out.extend_from_slice(&num_tables.to_be_bytes());
    out.extend_from_slice(&32u16.to_be_bytes()); // searchRange
    out.extend_from_slice(&1u16.to_be_bytes()); // entrySelector
    out.extend_from_slice(&0u16.to_be_bytes()); // rangeShift

    let mut offset = dir_end;
    let mut table_offsets = Vec::new();
    for &(_, data) in &tables {
        table_offsets.push(offset);
        offset += data.len();
        while !offset.is_multiple_of(4) {
            offset += 1;
        }
    }

    for (idx, &(tag, data)) in tables.iter().enumerate() {
        out.extend_from_slice(&tag);
        out.extend_from_slice(&0u32.to_be_bytes()); // checksum
        out.extend_from_slice(&(table_offsets[idx] as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    }

    for &(_, data) in &tables {
        out.extend_from_slice(data);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
    }
    out
}

/// Builds a minimal valid WOFF 1.0 buffer with zlib-compressed `name` table.
fn build_woff(name_table: &[u8], compress: bool) -> Vec<u8> {
    let comp_data = if compress {
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(name_table).unwrap();
        let compressed = enc.finish().unwrap();
        if compressed.len() < name_table.len() {
            compressed
        } else {
            name_table.to_vec()
        }
    } else {
        name_table.to_vec()
    };
    let table_offset = 44u32 + 20u32;
    let mut padded = comp_data.clone();
    while !padded.len().is_multiple_of(4) {
        padded.push(0);
    }
    let total_len = table_offset + padded.len() as u32;
    let mut out = Vec::new();
    out.extend_from_slice(b"wOFF");
    out.extend_from_slice(&[0x00, 0x01, 0x00, 0x00]); // flavor (TTF)
    out.extend_from_slice(&total_len.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes()); // numTables
    out.extend_from_slice(&0u16.to_be_bytes()); // reserved
    out.extend_from_slice(&(12u32 + 16u32 + name_table.len() as u32).to_be_bytes()); // totalSfntSize
    out.extend_from_slice(&1u16.to_be_bytes()); // majorVersion
    out.extend_from_slice(&0u16.to_be_bytes()); // minorVersion
    out.extend_from_slice(&0u32.to_be_bytes()); // metaOffset
    out.extend_from_slice(&0u32.to_be_bytes()); // metaLength
    out.extend_from_slice(&0u32.to_be_bytes()); // metaOrigLength
    out.extend_from_slice(&0u32.to_be_bytes()); // privOffset
    out.extend_from_slice(&0u32.to_be_bytes()); // privLength
    // TableDirectoryEntry (20 bytes)
    out.extend_from_slice(b"name");
    out.extend_from_slice(&table_offset.to_be_bytes());
    out.extend_from_slice(&(comp_data.len() as u32).to_be_bytes());
    out.extend_from_slice(&(name_table.len() as u32).to_be_bytes());
    out.extend_from_slice(&0u32.to_be_bytes()); // origChecksum
    out.extend_from_slice(&padded);
    out
}

/// Builds a minimal structurally valid WOFF 2.0 buffer.
fn build_woff2(payload_salt: u8) -> Vec<u8> {
    let body = vec![payload_salt; 16];
    let total_len = (48 + body.len()) as u32;
    let mut out = Vec::new();
    out.extend_from_slice(b"wOF2");
    out.extend_from_slice(&[0x00, 0x01, 0x00, 0x00]); // flavor
    out.extend_from_slice(&total_len.to_be_bytes());
    out.extend_from_slice(&2u16.to_be_bytes()); // numTables
    out.extend_from_slice(&0u16.to_be_bytes()); // reserved
    out.extend_from_slice(&256u32.to_be_bytes()); // totalSfntSize
    out.extend_from_slice(&(body.len() as u32).to_be_bytes()); // totalCompressedSize
    out.extend_from_slice(&1u16.to_be_bytes()); // majorVersion
    out.extend_from_slice(&0u16.to_be_bytes()); // minorVersion
    out.extend_from_slice(&0u32.to_be_bytes()); // metaOffset
    out.extend_from_slice(&0u32.to_be_bytes()); // metaLength
    out.extend_from_slice(&0u32.to_be_bytes()); // metaOrigLength
    out.extend_from_slice(&0u32.to_be_bytes()); // privOffset
    out.extend_from_slice(&0u32.to_be_bytes()); // privLength
    out.extend_from_slice(&body);
    out
}

fn test_state(tag: &str) -> (AppState, String) {
    let token = "b".repeat(48);
    let state = AppState::new(Config {
        listen: "127.0.0.1:0".into(),
        database: temp_db(tag),
        token: token.clone(),
        allow_loopback: true,
        allow_http_login: false,
        workers: 1,
        public_origin: None,
        allowed_ports: Vec::new(),
        job_payload_retention_days: 0,
        audit_retention_days: 0,
    })
    .unwrap();
    (state, token)
}

#[test]
fn v9_database_upgrades_to_v10_adding_editor_fonts_table() {
    const { assert!(SCHEMA_VERSION >= 10) };
    let db_path = temp_db("v9-to-v10");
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
               id TEXT PRIMARY KEY, kind TEXT NOT NULL, editor_kind TEXT NOT NULL DEFAULT 'mono',
               name TEXT NOT NULL, data TEXT NOT NULL, summary TEXT NOT NULL,
               revision INTEGER NOT NULL, updated_at INTEGER NOT NULL);
             CREATE TABLE print_batches(
               id TEXT PRIMARY KEY, fingerprint TEXT NOT NULL, job_ids TEXT NOT NULL);
             CREATE TABLE editor_drafts(
               id TEXT PRIMARY KEY, editor_kind TEXT NOT NULL DEFAULT 'mono',
               name TEXT NOT NULL, snapshot TEXT NOT NULL, summary TEXT NOT NULL,
               revision INTEGER NOT NULL, updated_at INTEGER NOT NULL);
             CREATE TABLE platform_settings(
               key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER NOT NULL);
             CREATE TABLE queue_state(id INTEGER PRIMARY KEY CHECK(id=1), revision INTEGER NOT NULL);
             INSERT INTO queue_state(id, revision) VALUES(1, 1);
             PRAGMA user_version = 9;",
        )
        .unwrap();
    }

    let store = Store::open(&db_path).unwrap();
    assert!(store.list_editor_fonts().unwrap().is_empty());

    let raw = Connection::open(&db_path).unwrap();
    let version: i32 = raw
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);
    let table_exists: bool = raw
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='editor_fonts')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(table_exists);
}

#[test]
fn font_magic_validation_family_extraction_and_sanitization() {
    // 1. TTF with Simplified Chinese typographic family (nameID=16) preferred over English nameID=1.
    let name_zh_en = build_name_table(&[
        (3, 1, 0x0409, 1, "Fallback Regular"),
        (3, 1, 0x0804, 16, "思源标签黑体"),
    ]);
    let ttf = build_sfnt([0x00, 0x01, 0x00, 0x00], &name_zh_en, 1);
    let parsed_ttf = prepare_font(&ttf, Some("ignored.ttf"), None).unwrap();
    assert_eq!(parsed_ttf.format, "ttf");
    assert_eq!(parsed_ttf.mime_type, "font/ttf");
    assert_eq!(parsed_ttf.family, "思源标签黑体");
    assert!(is_valid_font_id(&parsed_ttf.id));

    // 2. OTF ('OTTO') extraction.
    let name_otf = build_name_table(&[(3, 1, 0x0409, 1, "Brand Sans Pro")]);
    let otf = build_sfnt(*b"OTTO", &name_otf, 2);
    let parsed_otf = prepare_font(&otf, Some("brand.otf"), None).unwrap();
    assert_eq!(parsed_otf.format, "otf");
    assert_eq!(parsed_otf.mime_type, "font/otf");
    assert_eq!(parsed_otf.family, "Brand Sans Pro");

    // 3. WOFF 1.0 with zlib-compressed name table (make it long enough to compress).
    let long_name = "Label Serif Condensed ".repeat(3);
    let name_woff = build_name_table(&[(3, 1, 0x0409, 1, &long_name)]);
    let woff = build_woff(&name_woff, true);
    let parsed_woff = prepare_font(&woff, Some("fallback.woff"), None).unwrap();
    assert_eq!(parsed_woff.format, "woff");
    assert_eq!(parsed_woff.mime_type, "font/woff");
    assert!(parsed_woff.family.starts_with("Label Serif Condensed"));
    assert!(parsed_woff.family.chars().count() <= 64);

    // 4. WOFF 2.0 falls back to sanitized filename stem.
    let woff2 = build_woff2(0xAA);
    let parsed_woff2 = prepare_font(&woff2, Some("../../恶意<script>圆体.woff2"), None).unwrap();
    assert_eq!(parsed_woff2.format, "woff2");
    assert_eq!(parsed_woff2.mime_type, "font/woff2");
    assert!(!parsed_woff2.family.contains('<'));
    assert!(!parsed_woff2.family.contains('>'));
    assert!(!parsed_woff2.family.contains('/'));
    assert!(parsed_woff2.family.contains("圆体"));

    // 5. Sanitization strips HTML/CSS injection and control chars.
    let cleaned = sanitize_font_family("  \"Bad\"; } <img src=x> \x00\u{202E}字体\t名  ");
    assert!(!cleaned.contains('"'));
    assert!(!cleaned.contains(';'));
    assert!(!cleaned.contains('<'));
    assert!(!cleaned.contains('>'));
    assert!(!cleaned.contains('}'));
    assert!(!cleaned.contains('\0'));
    assert!(!cleaned.contains('\u{202E}'));
    assert!(cleaned.contains("字体 名"));

    // 6. Disguised non-font files (PNG, HTML, JS, ZIP, empty, > 15MB) are rejected.
    let fake_png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR";
    assert!(prepare_font(fake_png, Some("fake.ttf"), None).is_err());
    assert!(
        prepare_font(
            b"<html><script>alert(1)</script></html>",
            Some("x.woff2"),
            None
        )
        .is_err()
    );
    assert!(prepare_font(b"", Some("empty.ttf"), None).is_err());
    assert!(
        prepare_font(
            &[0x00, 0x01, 0x00, 0x00, 0x00, 0x01],
            Some("trunc.ttf"),
            None
        )
        .is_err()
    );
    let oversized = vec![0u8; MAX_FONT_UPLOAD_BYTES + 1];
    assert!(prepare_font(&oversized, Some("huge.ttf"), None).is_err());
}

#[test]
fn store_deduplicates_disambiguates_enforces_quota_and_audits() {
    let store = Store::open(std::path::Path::new(":memory:")).unwrap();
    let name_a = build_name_table(&[(3, 1, 0x0409, 1, "Shared Family")]);
    let font_a = build_sfnt([0x00, 0x01, 0x00, 0x00], &name_a, 10);
    let font_b = build_sfnt([0x00, 0x01, 0x00, 0x00], &name_a, 20); // same family, distinct bytes
    let font_c = build_woff2(0x33);

    let quota = FontQuota {
        max_count: 2,
        max_bytes: (font_a.len() + font_b.len() + 64) as u64,
    };

    // First insert
    let saved_a = store
        .save_editor_font_with_quota(&font_a, Some("a.ttf"), None, quota, 1_800_000_001)
        .unwrap();
    assert!(!saved_a.deduplicated);
    assert_eq!(saved_a.font.family, "Shared Family");

    // Exact same content deduplicates even when tight quota applies
    let dup_a = store
        .save_editor_font_with_quota(&font_a, Some("a-copy.ttf"), None, quota, 1_800_000_002)
        .unwrap();
    assert!(dup_a.deduplicated);
    assert_eq!(dup_a.font.id, saved_a.font.id);

    // Distinct bytes with same family name gets disambiguated
    let saved_b = store
        .save_editor_font_with_quota(&font_b, Some("b.ttf"), None, quota, 1_800_000_003)
        .unwrap();
    assert!(!saved_b.deduplicated);
    assert_ne!(saved_b.font.id, saved_a.font.id);
    assert_eq!(saved_b.font.family, "Shared Family 2");

    // Third distinct font hits max_count quota
    let err_count = store
        .save_editor_font_with_quota(&font_c, Some("c.woff2"), None, quota, 1_800_000_004)
        .unwrap_err();
    assert!(matches!(err_count, FontStoreError::QuotaExceeded(_)));

    // Tight byte quota rejects oversized addition
    let tight_bytes = FontQuota {
        max_count: 10,
        max_bytes: (font_a.len() + font_b.len()) as u64,
    };
    let err_bytes = store
        .save_editor_font_with_quota(&font_c, Some("c.woff2"), None, tight_bytes, 1_800_000_005)
        .unwrap_err();
    assert!(matches!(err_bytes, FontStoreError::QuotaExceeded(_)));

    // Rename succeeds and rejects collision
    let renamed = store
        .rename_editor_font(&saved_b.font.id, "企业专用体", 1_800_000_006)
        .unwrap()
        .unwrap();
    assert_eq!(renamed.family, "企业专用体");
    let conflict = store
        .rename_editor_font(&saved_b.font.id, "Shared Family", 1_800_000_007)
        .unwrap_err();
    assert!(matches!(conflict, FontStoreError::Conflict(_)));

    // Delete removes font
    assert_eq!(
        store.delete_editor_font(&saved_a.font.id).unwrap(),
        DeleteFontOutcome::Deleted
    );
    assert_eq!(
        store.delete_editor_font(&saved_a.font.id).unwrap(),
        DeleteFontOutcome::NotFound
    );
    assert_eq!(store.list_editor_fonts().unwrap().len(), 1);

    // Audit records exist for upload, rename, delete
    let audit = store
        .audits_filtered(&AuditQuery {
            limit: Some(50),
            offset: Some(0),
            category: None,
        })
        .unwrap();
    let actions: Vec<&str> = audit["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["action"].as_str())
        .collect();
    assert!(actions.contains(&"font.uploaded"), "{actions:?}");
    assert!(actions.contains(&"font.renamed"), "{actions:?}");
    assert!(actions.contains(&"font.deleted"), "{actions:?}");
}

#[tokio::test]
async fn http_api_enforces_auth_headers_caching_dedup_and_delete() {
    let (state, token) = test_state("http-api");
    let app = api::router(state);
    let auth_header = format!("Bearer {token}");

    let name_tbl = build_name_table(&[(3, 1, 0x0409, 1, "Api Test Font")]);
    let ttf = build_sfnt([0x00, 0x01, 0x00, 0x00], &name_tbl, 99);

    // 1. Unauthenticated requests are rejected with 401
    let unauth_list = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/editor/fonts")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth_list.status(), StatusCode::UNAUTHORIZED);

    let unauth_upload = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/editor/fonts")
                .header(header::CONTENT_TYPE, "application/octet-stream")
                .body(Body::from(ttf.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth_upload.status(), StatusCode::UNAUTHORIZED);

    // 2. Upload valid TTF as raw binary -> 201 Created
    let res_create = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/editor/fonts?file_name=api-test.ttf")
                .header(header::AUTHORIZATION, &auth_header)
                .header(header::CONTENT_TYPE, "application/octet-stream")
                .body(Body::from(ttf.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_create.status(), StatusCode::CREATED);
    let created: Value =
        serde_json::from_slice(&to_bytes(res_create.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    assert_eq!(created["deduplicated"], false);
    assert_eq!(created["font"]["family"], "Api Test Font");
    assert_eq!(created["font"]["format"], "ttf");
    assert_eq!(created["font"]["mime_type"], "font/ttf");
    let font_id = created["font"]["id"].as_str().unwrap().to_owned();
    assert!(is_valid_font_id(&font_id));

    // 3. Re-uploading identical bytes via JSON base64 -> 200 OK deduplicated
    let res_dup = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/editor/fonts")
                .header(header::AUTHORIZATION, &auth_header)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "payload_base64": STANDARD.encode(&ttf),
                        "file_name": "dup.ttf"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_dup.status(), StatusCode::OK);
    let dup_json: Value =
        serde_json::from_slice(&to_bytes(res_dup.into_body(), 1024 * 1024).await.unwrap()).unwrap();
    assert_eq!(dup_json["deduplicated"], true);
    assert_eq!(dup_json["font"]["id"], font_id);

    // 4. Reject disguised non-font file with short Chinese error
    let res_bad = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/editor/fonts?file_name=evil.ttf")
                .header(header::AUTHORIZATION, &auth_header)
                .header(header::CONTENT_TYPE, "application/octet-stream")
                .body(Body::from(b"not a real font file".to_vec()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_bad.status(), StatusCode::BAD_REQUEST);
    let bad_json: Value =
        serde_json::from_slice(&to_bytes(res_bad.into_body(), 64 * 1024).await.unwrap()).unwrap();
    let err_msg = bad_json["error"].as_str().unwrap();
    assert!(
        !err_msg.is_empty() && err_msg.chars().count() <= 20,
        "{err_msg}"
    );

    // 5. GET /api/editor/fonts returns metadata list + quota (no bytes)
    let res_list = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/editor/fonts")
                .header(header::AUTHORIZATION, &auth_header)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_list.status(), StatusCode::OK);
    let list_json: Value =
        serde_json::from_slice(&to_bytes(res_list.into_body(), 1024 * 1024).await.unwrap())
            .unwrap();
    assert_eq!(list_json["fonts"].as_array().unwrap().len(), 1);
    assert!(list_json["fonts"][0].get("bytes").is_none());
    assert_eq!(list_json["quota"]["used_count"], 1);

    // 6. GET /api/editor/fonts/{id} returns exact bytes + strict headers + ETag/304
    let res_dl = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/editor/fonts/{font_id}"))
                .header(header::AUTHORIZATION, &auth_header)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_dl.status(), StatusCode::OK);
    assert_eq!(
        res_dl.headers().get(header::CONTENT_TYPE).unwrap(),
        "font/ttf"
    );
    assert_eq!(
        res_dl
            .headers()
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .unwrap(),
        "nosniff"
    );
    let cc = res_dl
        .headers()
        .get(header::CACHE_CONTROL)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(
        cc.contains("immutable") && cc.contains("max-age=31536000"),
        "{cc}"
    );
    let etag = res_dl
        .headers()
        .get(header::ETAG)
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    let dl_bytes = to_bytes(res_dl.into_body(), 1024 * 1024).await.unwrap();
    assert_eq!(dl_bytes.as_ref(), ttf.as_slice());

    let res_304 = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/editor/fonts/{font_id}"))
                .header(header::AUTHORIZATION, &auth_header)
                .header(header::IF_NONE_MATCH, &etag)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_304.status(), StatusCode::NOT_MODIFIED);

    // 7. PUT /api/editor/fonts/{id} renames font
    let res_rename = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri(format!("/api/editor/fonts/{font_id}"))
                .header(header::AUTHORIZATION, &auth_header)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({"family": "平台黑体"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_rename.status(), StatusCode::OK);
    let renamed_json: Value =
        serde_json::from_slice(&to_bytes(res_rename.into_body(), 64 * 1024).await.unwrap())
            .unwrap();
    assert_eq!(renamed_json["family"], "平台黑体");

    // 8. DELETE /api/editor/fonts/{id} -> 204, then GET -> 404
    let res_del = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/editor/fonts/{font_id}"))
                .header(header::AUTHORIZATION, &auth_header)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_del.status(), StatusCode::NO_CONTENT);

    let res_gone = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/editor/fonts/{font_id}"))
                .header(header::AUTHORIZATION, &auth_header)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res_gone.status(), StatusCode::NOT_FOUND);
}
