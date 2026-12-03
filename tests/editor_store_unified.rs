//! Integration tests for schema v3 unified document validation, group-tree invariants,
//! cross-`editor_kind` (`?editor_kind=all`) template/draft queries, atomic template upgrade,
//! and orphan asset GC protection for `editor_kind = 'unified'` documents.
mod unified_support;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use label_printer_platform::{
    AppState, api,
    config::Config,
    editor_assets::AssetQuota,
    editor_store_unified::{
        MAX_GROUP_DEPTH, MAX_OBJECT_COUNT, UnifiedColorMode, extract_unified_asset_references,
        is_allowed_color_for_mode, is_allowed_monochrome_color, validate_unified_document,
    },
    model::now,
    store::SCHEMA_VERSION,
    worker::{self, RetentionBatchLimits},
};
use serde_json::{Value, json};
use std::io::Cursor;
use tokio::sync::watch;
use tower::ServiceExt;
use unified_support::{
    bg_image, color_v2_doc, mono_v1_doc, parse, unified_doc, v3_barcode, v3_datetime, v3_frame,
    v3_group, v3_image, v3_image_asset, v3_img_table, v3_line, v3_shape, v3_sticker, v3_symbol,
    v3_text,
};

struct Client {
    state: AppState,
    app: Router,
    auth: String,
}

fn test_client() -> Client {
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
        job_payload_retention_days: 0,
        audit_retention_days: 0,
    })
    .unwrap();
    Client {
        app: api::router(state.clone()),
        state,
        auth: format!("Bearer {token}"),
    }
}

fn encode_png(rgb: [u8; 3]) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(RgbImage::from_pixel(8, 8, Rgb(rgb)))
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

impl Client {
    async fn req(&self, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut b = Request::builder()
            .method(method)
            .uri(uri)
            .header("host", "127.0.0.1:8080")
            .header(header::AUTHORIZATION, &self.auth);
        let req_body = if let Some(v) = body {
            b = b.header(header::CONTENT_TYPE, "application/json");
            Body::from(v.to_string())
        } else {
            Body::empty()
        };
        let resp = self
            .app
            .clone()
            .oneshot(b.body(req_body).unwrap())
            .await
            .unwrap();
        let status = resp.status();
        let bytes = to_bytes(resp.into_body(), 2 * 1024 * 1024).await.unwrap();
        let val = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| json!({"raw": String::from_utf8_lossy(&bytes)}))
        };
        (status, val)
    }

    async fn get(&self, uri: &str) -> (StatusCode, Value) {
        self.req(Method::GET, uri, None).await
    }
    async fn post(&self, uri: &str, body: Value) -> (StatusCode, Value) {
        self.req(Method::POST, uri, Some(body)).await
    }
    async fn put(&self, uri: &str, body: Value) -> (StatusCode, Value) {
        self.req(Method::PUT, uri, Some(body)).await
    }
    async fn post_ok(&self, uri: &str, body: Value, expected: StatusCode) -> Value {
        let (st, val) = self.post(uri, body).await;
        assert_eq!(st, expected);
        val
    }

    async fn get_ok(&self, uri: &str) -> Value {
        let (st, val) = self.get(uri).await;
        assert_eq!(st, StatusCode::OK);
        val
    }

    async fn del(&self, uri: &str) -> StatusCode {
        self.req(Method::DELETE, uri, None).await.0
    }

    async fn upload_asset(&self, rgb: [u8; 3]) -> String {
        let req = Request::builder()
            .method(Method::POST)
            .uri("/api/editor/assets")
            .header("host", "127.0.0.1:8080")
            .header(header::AUTHORIZATION, &self.auth)
            .header(header::CONTENT_TYPE, "image/png")
            .body(Body::from(encode_png(rgb)))
            .unwrap();
        let resp = self.app.clone().oneshot(req).await.unwrap();
        assert!(matches!(
            resp.status(),
            StatusCode::CREATED | StatusCode::OK
        ));
        let body = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
        serde_json::from_slice::<Value>(&body).unwrap()["asset_id"]
            .as_str()
            .unwrap()
            .to_owned()
    }
}

#[test]
fn unified_v3_validation_accepts_all_object_types_and_enforces_color_mode_rules() {
    use UnifiedColorMode as M;
    const { assert!(SCHEMA_VERSION >= 9) };
    assert!(is_allowed_monochrome_color("#000000") && is_allowed_monochrome_color("#ffffff"));
    assert!(!is_allowed_monochrome_color("#D62828"));
    assert!(is_allowed_color_for_mode("#D62828", M::BicolorBlackRed));
    assert!(!is_allowed_color_for_mode("#2980B9", M::BicolorBlackRed));
    assert!(is_allowed_color_for_mode("#2980B9", M::FullColor));

    // Monochrome doc with 8 mono-capable object types + inline image + table_groups.
    let mut mono = unified_doc("monochrome");
    let inline_png = Some("data:image/png;base64,iVBORw0KGgo=");
    mono["objects"] = json!([
        v3_text("t1", None, "#000000"),
        v3_datetime("dt1", "#000000"),
        v3_barcode("bc1", "#000000"),
        v3_image("img1", None, inline_png),
        v3_shape("s1", "polygon", "#FFFFFF", "#000000"),
        v3_line("l1", "#000000"),
        v3_symbol("sym1", "#000000"),
        v3_frame("frm1", "#000000"),
    ]);
    mono["table_groups"] = parse(
        r##"[{"id":"tbl1","rows":1,"columns":2,"x_mm":2.0,"y_mm":2.0,"width_mm":40.0,"height_mm":12.0,
        "font_size_mm":3.2,"line_width_mm":0.3,"line_style":"solid","padding_mm":0.5,"cells":[
        {"row":0,"col":0,"rowspan":1,"colspan":1,"text":"A"},
        {"row":0,"col":1,"rowspan":1,"colspan":1,"text":"","kind":"image",
         "image":{"asset_id":"sha256_cell_asset_1","fit":"contain","flip_x":false,"flip_y":false,
         "transparent_bg":false,"crop_rect":{"x":0.0,"y":0.0,"w":1.0,"h":1.0}}}]}]"##,
    );
    let summary = validate_unified_document(&mono).unwrap();
    assert_eq!(summary["schema_version"], 3);
    assert_eq!(summary["color_mode"], "monochrome");
    assert_eq!(summary["objects"], 8);

    // Converted monochrome sticker with explicit black/white palette overrides is valid.
    let mut mono_stk = unified_doc("monochrome");
    mono_stk["objects"] = json!([v3_sticker(
        "stk_mono",
        json!({"primary": "#000000", "accent": "#FFFFFF"})
    )]);
    assert!(validate_unified_document(&mono_stk).is_ok());

    // Full-color doc with all 9 object types, photo background, page_frame, shadow deco.
    let mut full = unified_doc("full_color");
    full["background"] = bg_image("sha256_bg_asset");
    full["page_frame"] = parse(
        r##"{"frame_id":"frame-corner","primary_color":"#2980B9","secondary_color":"#F1C40F","inset_mm":1.0,"stroke_scale":1.0}"##,
    );
    let mut shadow_txt = v3_text("t1", None, "#2980B9");
    shadow_txt["color_deco"]["style"] = json!("shadow_outline");
    full["objects"] = json!([
        shadow_txt,
        v3_datetime("dt1", "#27AE60"),
        v3_barcode("bc1", "#1B2631"),
        v3_image_asset("img1", "sha256_obj_asset"),
        v3_shape("s1", "arc", "#E67E22", "#2980B9"),
        v3_line("l1", "#8E44AD"),
        v3_symbol("sym1", "#D62828"),
        v3_sticker("stk1", json!({"primary": "#E84393"})),
        v3_frame("frm1", "#16A085"),
    ]);
    assert_eq!(validate_unified_document(&full).unwrap()["objects"], 9);

    // Bicolor doc accepts black/red/white + pattern bg + outline deco + bicolor sticker.
    let mut bi = unified_doc("bicolor_black_red");
    bi["background"] = parse(
        r##"{"kind":"pattern","pattern_id":"stripe-01","primary_color":"#FFFFFF","secondary_color":"#D62828","scale":1.0,"rotation_deg":0.0}"##,
    );
    let mut bi_txt = v3_text("t1", None, "#D62828");
    bi_txt["color_deco"]["style"] = json!("outline");
    bi_txt["color_deco"]["stroke_color"] = json!("#000000");
    bi["objects"] = json!([
        bi_txt,
        v3_sticker("stk1", json!({"primary": "#D62828", "outline": "#000000"})),
        v3_barcode("bc1", "#000000"),
    ]);
    assert!(validate_unified_document(&bi).is_ok());

    // Strict color-mode and structural rejections.
    let mut st = v3_text("t", None, "#000000");
    st["color_deco"]["style"] = json!("shadow");
    let mut bc = v3_barcode("b", "#000000");
    bc["flip_x"] = json!(true);
    let svg = v3_image("i", None, Some("data:image/svg+xml;base64,AAAA"));
    let blk_bg = json!({"kind": "color", "color": "#000000"});
    let red_bc = json!([v3_barcode("b", "#D62828")]);
    for (mode, key, val) in [
        ("bicolor_black_red", "objects", json!([st])),
        ("full_color", "objects", json!([bc])),
        ("monochrome", "objects", json!([svg])),
        ("monochrome", "schema_version", json!(2)),
        ("monochrome", "objects", json!([v3_sticker("k", json!({}))])),
        ("monochrome", "background", blk_bg),
        ("monochrome", "background", bi["background"].clone()),
        (
            "bicolor_black_red",
            "background",
            full["background"].clone(),
        ),
        ("bicolor_black_red", "objects", red_bc),
    ] {
        let mut d = unified_doc(mode);
        d[key] = val;
        assert!(validate_unified_document(&d).is_err(), "expected err: {d}");
    }

    // Object count limit (200 ok, 201 rejected).
    let mut at_limit = unified_doc("monochrome");
    let objs = at_limit["objects"].as_array_mut().unwrap();
    for i in 0..MAX_OBJECT_COUNT {
        objs.push(v3_text(&format!("o{i}"), None, "#000000"));
    }
    assert!(validate_unified_document(&at_limit).is_ok());
    at_limit["objects"]
        .as_array_mut()
        .unwrap()
        .push(v3_text("o_extra", None, "#000000"));
    assert!(validate_unified_document(&at_limit).is_err());
}

#[test]
fn unified_v3_group_tree_enforces_depth_acyclicity_and_contiguous_z_band() {
    let mut doc = unified_doc("monochrome");
    doc["groups"] = json!([
        v3_group("g1", "编组 1", None),
        v3_group("g2", "子组", Some("g1"))
    ]);
    doc["objects"] = json!([
        v3_text("a", Some("g1"), "#000000"),
        v3_text("b", Some("g2"), "#000000"),
        v3_text("c", Some("g1"), "#000000"),
        v3_text("d", None, "#000000"),
    ]);
    assert_eq!(validate_unified_document(&doc).unwrap()["groups"], 2);

    // Non-contiguous z-band [A(g1), D(null), C(g1)] rejected.
    let mut interleaved = doc.clone();
    interleaved["objects"] = json!([
        v3_text("a", Some("g1"), "#000000"),
        v3_text("d", None, "#000000"),
        v3_text("c", Some("g1"), "#000000"),
    ]);
    assert!(validate_unified_document(&interleaved).is_err());

    // Cycle rejected.
    let mut cycle = unified_doc("monochrome");
    cycle["groups"] = json!([
        v3_group("g1", "A", Some("g2")),
        v3_group("g2", "B", Some("g1"))
    ]);
    assert!(validate_unified_document(&cycle).is_err());

    // Depth 8 ok, depth 9 rejected.
    let mut depth_doc = unified_doc("monochrome");
    let groups: Vec<Value> = (1..=MAX_GROUP_DEPTH)
        .map(|l| {
            let p = (l > 1).then(|| format!("g{}", l - 1));
            v3_group(&format!("g{l}"), "组", p.as_deref())
        })
        .collect();
    depth_doc["groups"] = Value::Array(groups);
    assert!(validate_unified_document(&depth_doc).is_ok());
    depth_doc["groups"]
        .as_array_mut()
        .unwrap()
        .push(v3_group("g9", "过深", Some("g8")));
    assert!(validate_unified_document(&depth_doc).is_err());

    // Asset extraction merges background, image objects, and table cell images sorted & deduped.
    let mut asset_doc = unified_doc("full_color");
    asset_doc["background"] = bg_image("sha256_b_bg");
    asset_doc["objects"] = json!([
        v3_image_asset("i1", "sha256_c_obj"),
        v3_image_asset("i2", "sha256_b_bg"),
    ]);
    asset_doc["table_groups"] = v3_img_table("t1", "sha256_a_cell");
    assert_eq!(
        extract_unified_asset_references(&asset_doc),
        vec!["sha256_a_cell", "sha256_b_bg", "sha256_c_obj"]
    );
}

#[tokio::test]
async fn unified_templates_and_drafts_support_crud_all_queries_and_atomic_upgrade() {
    let c = test_client();

    let mono_t = c
        .post_ok(
            "/api/templates",
            json!({"name": "单色模板", "document": mono_v1_doc()}),
            StatusCode::CREATED,
        )
        .await;
    let mono_id = mono_t["id"].as_str().unwrap().to_owned();
    let color_t = c
        .post_ok(
            "/api/templates?editor_kind=color",
            json!({"name": "彩色模板", "document": color_v2_doc()}),
            StatusCode::CREATED,
        )
        .await;
    let color_id = color_t["id"].as_str().unwrap().to_owned();

    // Missing asset rejected on unified save.
    let mut missing = unified_doc("full_color");
    missing["objects"] = json!([v3_image_asset("i1", &format!("sha256_{}", "a".repeat(64)))]);
    c.post_ok(
        "/api/templates?editor_kind=unified",
        json!({"name": "缺失", "document": missing}),
        StatusCode::CONFLICT,
    )
    .await;

    let asset_id = c.upload_asset([10, 120, 220]).await;
    let mut u_doc = unified_doc("full_color");
    u_doc["objects"] = json!([
        v3_image_asset("i1", &asset_id),
        v3_text("t1", None, "#2980B9")
    ]);
    let unified_t = c
        .post_ok(
            "/api/templates?editor_kind=unified",
            json!({"name": "统一模板", "editor_kind": "unified", "document": u_doc}),
            StatusCode::CREATED,
        )
        .await;
    assert_eq!(unified_t["editor_kind"], "unified");
    assert_eq!(unified_t["revision"], 1);
    let unified_id = unified_t["id"].as_str().unwrap().to_owned();

    // Isolation preserved for mono/color/unified; ?editor_kind=all merges all 3 with kind & schema_version.
    let mono_list = c.get_ok("/api/templates").await;
    assert_eq!(mono_list.as_array().unwrap().len(), 1);
    assert!(mono_list[0].get("editor_kind").is_none());

    let color_list = c.get_ok("/api/templates?editor_kind=color").await;
    assert_eq!(color_list.as_array().unwrap().len(), 1);
    assert_eq!(color_list[0]["id"], color_id);

    let uni_list = c.get_ok("/api/templates?editor_kind=unified").await;
    assert_eq!(uni_list.as_array().unwrap().len(), 1);
    assert_eq!(uni_list[0]["editor_kind"], "unified");
    assert_eq!(uni_list[0]["summary"]["schema_version"], 3);

    let all_list = c.get_ok("/api/templates?editor_kind=all").await;
    assert_eq!(all_list.as_array().unwrap().len(), 3);
    for item in all_list.as_array().unwrap() {
        let expected = match item["editor_kind"].as_str().unwrap() {
            "mono" => 1,
            "color" => 2,
            "unified" => 3,
            other => panic!("unexpected editor_kind: {other}"),
        };
        assert_eq!(item["schema_version"], expected);
        assert_eq!(item["summary"]["schema_version"], expected);
    }

    // Detail isolation vs ?editor_kind=all lookup.
    assert_eq!(
        c.get(&format!("/api/templates/{unified_id}")).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        c.get(&format!("/api/templates/{unified_id}?editor_kind=color"))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let detail = c
        .get_ok(&format!("/api/templates/{mono_id}?editor_kind=all"))
        .await;
    assert_eq!(detail["editor_kind"], "mono");
    assert_eq!(detail["schema_version"], 1);

    // Write/delete rejects editor_kind=all.
    let bad_post = json!({"name": "X", "document": unified_doc("monochrome")});
    assert_eq!(
        c.post("/api/templates?editor_kind=all", bad_post).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        c.del(&format!(
            "/api/templates/{unified_id}?revision=1&editor_kind=all"
        ))
        .await,
        StatusCode::BAD_REQUEST
    );

    // Atomic overwrite upgrade: mono template -> unified v3 template with optimistic lock.
    let up_uri = format!("/api/templates/{mono_id}?editor_kind=unified");
    let stale = json!({"name": "已升级", "document": unified_doc("monochrome"), "revision": 99});
    assert_eq!(c.put(&up_uri, stale).await.0, StatusCode::CONFLICT);
    let ok_up = json!({"name": "已升级", "document": unified_doc("monochrome"), "revision": 1});
    let (st, upgraded) = c.put(&up_uri, ok_up).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(upgraded["editor_kind"], "unified");
    assert_eq!(upgraded["revision"], 2);
    assert_eq!(
        c.get_ok("/api/templates").await.as_array().unwrap().len(),
        0
    );
    assert_eq!(
        c.get_ok("/api/templates?editor_kind=unified")
            .await
            .as_array()
            .unwrap()
            .len(),
        2
    );

    // Drafts CRUD + optional dataset + ?editor_kind=all merged listing.
    let mono_d = uuid::Uuid::new_v4().to_string();
    let color_d = uuid::Uuid::new_v4().to_string();
    let uni_d = uuid::Uuid::new_v4().to_string();
    let m_body = json!({"name": "单色草稿", "revision": 0, "snapshot": {"document": mono_v1_doc(), "dataset": null}});
    let c_body =
        json!({"name": "彩色草稿", "revision": 0, "snapshot": {"document": color_v2_doc()}});
    let u_body = json!({"name": "统一草稿", "revision": 0, "editor_kind": "unified",
        "snapshot": {"document": u_doc, "dataset": {"data": {"columns": ["序号"], "rows": [["001"], ["002"]]}}}});
    assert_eq!(
        c.put(&format!("/api/drafts/{mono_d}"), m_body).await.0,
        StatusCode::CREATED
    );
    assert_eq!(
        c.put(&format!("/api/drafts/{color_d}?editor_kind=color"), c_body)
            .await
            .0,
        StatusCode::CREATED
    );
    let u_uri = format!("/api/drafts/{uni_d}?editor_kind=unified");
    let (st, created_d) = c.put(&u_uri, u_body.clone()).await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(created_d["editor_kind"], "unified");
    assert_eq!(created_d["revision"], 1);
    assert_eq!(c.put(&u_uri, u_body).await.0, StatusCode::OK);

    let all_drafts = c.get_ok("/api/drafts?editor_kind=all").await;
    assert_eq!(all_drafts.as_array().unwrap().len(), 3);
    let uni_item = all_drafts
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == uni_d)
        .unwrap();
    assert_eq!(uni_item["editor_kind"], "unified");
    assert_eq!(uni_item["schema_version"], 3);
    assert_eq!(uni_item["summary"]["rows"], 2);
    assert_eq!(
        c.get(&format!("/api/drafts/{uni_d}")).await.0,
        StatusCode::NOT_FOUND
    );
    let d_all = c
        .get_ok(&format!("/api/drafts/{uni_d}?editor_kind=all"))
        .await;
    assert_eq!(d_all["editor_kind"], "unified");
    assert_eq!(d_all["schema_version"], 3);
}

#[tokio::test]
async fn orphan_asset_gc_and_delete_protect_assets_referenced_by_unified_templates_and_drafts() {
    let c = test_client();
    const DAY: i64 = 86_400;
    let base_now = now();
    let old_ts = base_now - 15 * DAY;
    let save_old = |rgb: [u8; 3]| -> String {
        c.state
            .store
            .save_editor_asset_with_quota(&encode_png(rgb), AssetQuota::default(), old_ts)
            .unwrap()
            .asset_id
    };

    let expired_orphan = save_old([11, 22, 33]);
    let tpl_img = save_old([44, 55, 66]);
    let tpl_bg = save_old([77, 88, 99]);
    let tpl_cell = save_old([110, 120, 130]);
    let draft_img = save_old([140, 150, 160]);

    // Unified template referencing image object + background image + table cell image.
    let mut tpl_doc = unified_doc("full_color");
    tpl_doc["background"] = bg_image(&tpl_bg);
    tpl_doc["objects"] = json!([v3_image_asset("img_tpl", &tpl_img)]);
    tpl_doc["table_groups"] = v3_img_table("tbl_img", &tpl_cell);
    let (st, created_tpl) = c
        .post(
            "/api/templates?editor_kind=unified",
            json!({"name": "GC保护模板", "document": tpl_doc}),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    let tpl_id = created_tpl["id"].as_str().unwrap().to_owned();

    // Unified draft referencing its own image asset.
    let draft_id = uuid::Uuid::new_v4().to_string();
    let mut draft_doc = unified_doc("full_color");
    draft_doc["objects"] = json!([v3_image_asset("img_draft", &draft_img)]);
    let d_body = json!({"name": "GC保护草稿", "revision": 0, "snapshot": {"document": draft_doc}});
    let d_uri = format!("/api/drafts/{draft_id}?editor_kind=unified");
    assert_eq!(c.put(&d_uri, d_body).await.0, StatusCode::CREATED);

    // Explicit DELETE rejects all 4 unified-referenced assets with 409 Conflict.
    for aid in [&tpl_img, &tpl_bg, &tpl_cell, &draft_img] {
        assert_eq!(
            c.del(&format!("/api/editor/assets/{aid}")).await,
            StatusCode::CONFLICT
        );
    }

    // Run retention GC 30 days ahead of base_now (past 7-day grace window for all 5 assets).
    let future_now = base_now + 30 * DAY;
    let (_tx, mut rx) = watch::channel(false);
    let stats = worker::run_retention_pass_with(
        &c.state,
        &mut rx,
        future_now,
        RetentionBatchLimits::default(),
    )
    .await
    .unwrap();

    assert_eq!(stats.editor_assets_deleted, 1);
    assert!(
        c.state
            .store
            .editor_asset(&expired_orphan)
            .unwrap()
            .is_none()
    );
    for aid in [&tpl_img, &tpl_bg, &tpl_cell, &draft_img] {
        assert!(
            c.state.store.editor_asset(aid).unwrap().is_some(),
            "asset {aid} must survive GC"
        );
    }

    // Once the unified template & draft are deleted, those assets become deletable & GC-eligible.
    assert_eq!(
        c.del(&format!(
            "/api/templates/{tpl_id}?revision=1&editor_kind=unified"
        ))
        .await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        c.del(&format!(
            "/api/drafts/{draft_id}?revision=1&editor_kind=unified"
        ))
        .await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        c.del(&format!("/api/editor/assets/{tpl_cell}")).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        c.state
            .store
            .prune_orphan_editor_assets_batch(future_now, 100)
            .unwrap(),
        3
    );
}

#[test]
fn unified_v3_canvas_media_selection_validation() {
    let mut follow = unified_doc("monochrome");
    follow["canvas"]["media_selection"] = json!({ "mode": "follow_loaded" });
    assert!(validate_unified_document(&follow).is_ok());

    let mut manual = unified_doc("monochrome");
    manual["canvas"]["media_selection"] = json!({
        "mode": "manual",
        "adapter": "brother_raster",
        "media_id": "brother_raster:tape:12",
        "label": "12 mm 标签带",
        "kind": "tape",
        "width_mm": 12.0,
        "length_mm": null,
        "media_type": 1,
        "media_code": null,
        "custom": false
    });
    assert!(validate_unified_document(&manual).is_ok());

    let mut custom = unified_doc("monochrome");
    custom["canvas"]["media_selection"] = json!({
        "mode": "manual",
        "label": "自定义尺寸",
        "custom": true
    });
    assert!(validate_unified_document(&custom).is_ok());

    for bad in [
        json!(null),
        json!("manual"),
        json!({ "mode": "invalid" }),
        json!({ "mode": "manual", "width_mm": 0.0 }),
        json!({ "mode": "manual", "width_mm": 1001.0 }),
        json!({ "mode": "manual", "length_mm": -1.0 }),
        json!({ "mode": "manual", "media_type": 300 }),
        json!({ "mode": "manual", "media_type": 1.5 }),
        json!({ "mode": "manual", "label": "bad\u{0007}ctrl" }),
        json!({ "mode": "manual", "custom": "true" }),
    ] {
        let mut d = unified_doc("monochrome");
        d["canvas"]["media_selection"] = bad.clone();
        assert!(
            validate_unified_document(&d).is_err(),
            "expected error for media_selection={bad}"
        );
    }
}
