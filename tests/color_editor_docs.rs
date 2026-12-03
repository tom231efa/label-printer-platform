//! Integration tests for schema v2 color document validation parity with
//! `frontend/color-editor/src/model/` and isolated HTTP CRUD for color templates & drafts.
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
};
use image::{ImageFormat, Rgb, RgbImage};
use label_printer_platform::{
    AppState, api,
    config::Config,
    editor_store_color::{
        MAX_OBJECT_COUNT, MAX_TEXT_CONTENT_LENGTH, extract_asset_references,
        is_allowed_bicolor_color, is_valid_color_string, parse_color_rgba, validate_color_document,
    },
};
use serde_json::{Value, json};
use std::io::Cursor;
use tower::ServiceExt;

struct Client {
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
        workers: 2,
        public_origin: None,
        allowed_ports: Vec::new(),
        job_payload_retention_days: 30,
        audit_retention_days: 180,
    })
    .unwrap();
    Client {
        app: api::router(state),
        auth: format!("Bearer {token}"),
    }
}

impl Client {
    async fn req(&self, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut builder = Request::builder()
            .method(method)
            .uri(uri)
            .header("host", "127.0.0.1:8080")
            .header(header::AUTHORIZATION, &self.auth);
        let req_body = if let Some(v) = body {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(v.to_string())
        } else {
            Body::empty()
        };
        let resp = self
            .app
            .clone()
            .oneshot(builder.body(req_body).unwrap())
            .await
            .unwrap();
        let status = resp.status();
        let bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
        let val = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| json!({"raw": String::from_utf8_lossy(&bytes)}))
        };
        (status, val)
    }

    async fn status(&self, method: Method, uri: &str, body: Option<Value>) -> StatusCode {
        self.req(method, uri, body).await.0
    }

    async fn upload_asset(&self, rgb: [u8; 3]) -> String {
        let img = RgbImage::from_pixel(16, 16, Rgb(rgb));
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, ImageFormat::Png).unwrap();
        let req = Request::builder()
            .method(Method::POST)
            .uri("/api/editor/assets")
            .header("host", "127.0.0.1:8080")
            .header(header::AUTHORIZATION, &self.auth)
            .header(header::CONTENT_TYPE, "image/png")
            .body(Body::from(out.into_inner()))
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

fn default_filter() -> Value {
    json!({"preset": "none", "brightness": 0, "contrast": 0, "saturation": 0})
}

fn default_doc(color_mode: &str, width_mm: f64, length_mm: f64, orientation: &str) -> Value {
    let bleed_mm = if color_mode == "full_color" && width_mm != 50.0 {
        0.508
    } else {
        0.0
    };
    let dpi = if color_mode == "full_color" { 313 } else { 300 };
    let m = if width_mm <= 9.0 { 1.0 } else { 2.0 };
    json!({
        "schema_version": 2,
        "color_mode": color_mode,
        "canvas": {
            "width_mm": width_mm, "length_mm": length_mm, "auto_length": false,
            "orientation": orientation, "margin_preset": "small",
            "margin_mm": {"top": m, "right": m, "bottom": m, "left": m},
            "bleed_mm": bleed_mm, "reference_dpi": dpi
        },
        "background": {"kind": "color", "color": "#FFFFFF"},
        "frame": null,
        "objects": [],
        "print_prefs": {"mode": "vivid", "brightness": 0, "color_balance": [0, 0, 0], "cut_mode": "full"}
    })
}

fn text_obj(id: &str) -> Value {
    json!({
        "id": id, "type": "text", "name": "文本",
        "x_mm": 4.0, "y_mm": 4.0, "width_mm": 30.0, "height_mm": 10.0,
        "rotation_deg": 0, "opacity": 1.0,
        "flip_x": false, "flip_y": false, "visible": true, "locked": false,
        "content": "Sample", "font_family": "sans-serif", "font_size_pt": 14,
        "bold": false, "italic": false, "underline": false, "vertical": false,
        "align": "left", "line_height": 1.2, "letter_spacing": 0,
        "fill": {"kind": "solid", "color": "#000000"},
        "deco": {
            "style": "none", "stroke_color": "#FFFFFF", "stroke_width_mm": 0.3,
            "shadow_color": "rgba(0,0,0,0.35)", "shadow_blur_mm": 0.5,
            "shadow_offset_x_mm": 0.2, "shadow_offset_y_mm": 0.2
        }
    })
}

fn image_obj(id: &str, asset_id: &str) -> Value {
    json!({
        "id": id, "type": "image", "name": "图片",
        "x_mm": 4.0, "y_mm": 4.0, "width_mm": 20.0, "height_mm": 15.0,
        "rotation_deg": 0, "opacity": 1.0,
        "flip_x": false, "flip_y": false, "visible": true, "locked": false,
        "asset_id": asset_id, "natural_width": 800, "natural_height": 600,
        "crop_rect": {"x": 0, "y": 0, "w": 1, "h": 1},
        "trim_shape": "rectangle", "filter": default_filter(), "bicolor_mode": "threshold"
    })
}

fn shape_obj(id: &str, shape_kind: &str) -> Value {
    json!({
        "id": id, "type": "shape", "name": "图形",
        "x_mm": 4.0, "y_mm": 4.0, "width_mm": 18.0, "height_mm": 12.0,
        "rotation_deg": 0, "opacity": 1.0,
        "flip_x": false, "flip_y": false, "visible": true, "locked": false,
        "shape_kind": shape_kind, "corner_radius_mm": 1.5,
        "fill": {"kind": "solid", "color": "#000000"},
        "stroke_color": "#000000", "stroke_width_mm": 0.4, "dash": []
    })
}

fn line_obj(id: &str) -> Value {
    json!({
        "id": id, "type": "line", "name": "线条",
        "x_mm": 4.0, "y_mm": 10.0, "width_mm": 30.0, "height_mm": 0.0,
        "rotation_deg": 0, "opacity": 1.0,
        "flip_x": false, "flip_y": false, "visible": true, "locked": false,
        "x1_mm": 4.0, "y1_mm": 10.0, "x2_mm": 34.0, "y2_mm": 10.0,
        "stroke_color": "#000000", "stroke_width_mm": 0.4, "dash": [],
        "start_cap": "none", "end_cap": "none"
    })
}

fn sticker_obj(id: &str, sticker_id: &str, overrides: Value) -> Value {
    json!({
        "id": id, "type": "sticker", "name": "贴纸",
        "x_mm": 5.0, "y_mm": 5.0, "width_mm": 12.0, "height_mm": 12.0,
        "rotation_deg": 0, "opacity": 1.0,
        "flip_x": false, "flip_y": false, "visible": true, "locked": false,
        "sticker_id": sticker_id, "palette_overrides": overrides
    })
}

fn mono_template_doc() -> Value {
    json!({
        "schema_version": 1, "width_mm": 50.0, "height_mm": 18.0,
        "dpi": 360, "type_id": "general", "objects": []
    })
}

#[test]
fn color_string_parsing_and_bicolor_palette_match_frontend() {
    assert_eq!(parse_color_rgba("#000"), Some([0, 0, 0, 255]));
    assert_eq!(parse_color_rgba("#d62828"), Some([214, 40, 40, 255]));
    assert_eq!(parse_color_rgba("#FF000080"), Some([255, 0, 0, 128]));
    assert_eq!(parse_color_rgba("rgb(12, 34, 56)"), Some([12, 34, 56, 255]));
    assert_eq!(parse_color_rgba("rgba(0, 0, 0, 0.35)"), Some([0, 0, 0, 89]));

    for invalid in [
        "",
        "red",
        "#12",
        "#12345",
        "#GGGGGG",
        "rgb(256, 0, 0)",
        "rgba(0, 0, 0, 1.5)",
        "rgba(0, 0, 0, -0.1)",
        "hsl(0, 100%, 50%)",
    ] {
        assert!(
            !is_valid_color_string(invalid),
            "expected invalid: {invalid}"
        );
    }

    for valid in ["#000000", "#000", "#d62828", "#FFFFFF", "rgb(214, 40, 40)"] {
        assert!(is_allowed_bicolor_color(valid), "expected allowed: {valid}");
    }
    for disallowed in ["#FF0000", "#2980B9", "rgba(0, 0, 0, 0.5)", "#D6282880"] {
        assert!(
            !is_allowed_bicolor_color(disallowed),
            "expected disallowed: {disallowed}"
        );
    }
}

#[test]
fn color_document_validation_matches_frontend_valid_fixtures() {
    for (width, min_len) in [
        (9.0, 16.0),
        (12.0, 16.0),
        (19.0, 19.0),
        (25.0, 25.4),
        (50.0, 50.0),
    ] {
        for orient in ["horizontal", "vertical"] {
            let summary =
                validate_color_document(&default_doc("full_color", width, min_len, orient))
                    .unwrap_or_else(|e| panic!("width={width}, orient={orient}: {e}"));
            assert_eq!(summary["schema_version"], 2);
            assert_eq!(summary["color_mode"], "full_color");
        }
    }

    for length in [12.7, 100.0, 1000.0] {
        for orient in ["horizontal", "vertical"] {
            validate_color_document(&default_doc("bicolor_black_red", 62.0, length, orient))
                .unwrap();
        }
    }

    for mode in ["full_color", "bicolor_black_red"] {
        let width = if mode == "full_color" { 50.0 } else { 62.0 };
        let mut doc = default_doc(mode, width, 85.0, "horizontal");
        let objs = doc["objects"].as_array_mut().unwrap();
        objs.push(text_obj("txt_1"));
        objs.push(image_obj("img_1", "sha256_0123456789abcdef"));
        objs.push(line_obj("line_1"));
        objs.push(sticker_obj(
            "stk_1",
            "sticker-office-star",
            json!({"primary": "#000000", "accent": "#D62828"}),
        ));
        for kind in [
            "rectangle",
            "rounded_rectangle",
            "circle",
            "triangle",
            "hexagon",
            "star",
        ] {
            objs.push(shape_obj(&format!("shp_{kind}"), kind));
        }
        for trim in [
            "rectangle",
            "ellipse",
            "heart",
            "star",
            "explosion",
            "scalloped",
            "zigzagged",
            "banner",
        ] {
            let mut img = image_obj(&format!("img_{trim}"), "sha256_0123456789abcdef");
            img["trim_shape"] = json!(trim);
            objs.push(img);
        }
        let mut zero_stroke = shape_obj("shp_zero_stroke", "rectangle");
        zero_stroke["stroke_width_mm"] = json!(0.0);
        zero_stroke["stroke_color"] = json!("#2980B9");
        objs.push(zero_stroke);

        let summary = validate_color_document(&doc).unwrap();
        assert_eq!(summary["objects"], 19);
    }
}

#[test]
fn color_document_validation_rejects_all_frontend_invalid_cases() {
    assert!(validate_color_document(&Value::Null).is_err());
    assert!(validate_color_document(&json!([])).is_err());

    let reject = |mut doc: Value, mutate: &dyn Fn(&mut Value)| {
        mutate(&mut doc);
        assert!(validate_color_document(&doc).is_err());
    };
    let full = || default_doc("full_color", 50.0, 85.0, "horizontal");
    let bi = || default_doc("bicolor_black_red", 62.0, 85.0, "horizontal");

    reject(full(), &|d| d["schema_version"] = json!(1));
    reject(full(), &|d| d["schema_version"] = json!(3));
    reject(full(), &|d| d["color_mode"] = json!("cmyk"));

    // Canvas width/length/margin bounds
    for bad in [
        default_doc("full_color", 36.0, 85.0, "horizontal"),
        default_doc("full_color", 50.0, 49.9, "horizontal"),
        default_doc("full_color", 25.0, 25.3, "horizontal"),
        default_doc("full_color", 50.0, 432.0, "horizontal"),
        default_doc("bicolor_black_red", 50.0, 85.0, "horizontal"),
        default_doc("bicolor_black_red", 62.0, 12.6, "horizontal"),
        default_doc("bicolor_black_red", 62.0, 1000.1, "horizontal"),
    ] {
        assert!(validate_color_document(&bad).is_err());
    }
    reject(full(), &|d| {
        d["canvas"]["margin_mm"] = json!({"top": 25, "bottom": 25, "left": 2, "right": 2});
    });

    // Object count limit (200 ok, 201 rejected) & duplicate IDs
    let mut at_limit = full();
    for i in 0..MAX_OBJECT_COUNT {
        at_limit["objects"]
            .as_array_mut()
            .unwrap()
            .push(text_obj(&format!("obj_{i}")));
    }
    assert!(validate_color_document(&at_limit).is_ok());
    reject(at_limit, &|d| {
        d["objects"]
            .as_array_mut()
            .unwrap()
            .push(text_obj("obj_overflow"));
    });
    reject(full(), &|d| {
        d["objects"] = json!([text_obj("dup_id"), shape_obj("dup_id", "circle")]);
    });

    // Unknown type & reserved cutline
    for bad_type in ["barcode", "cutline"] {
        reject(full(), &|d| {
            let mut o = shape_obj("o1", "rectangle");
            o["type"] = json!(bad_type);
            d["objects"] = json!([o]);
        });
    }

    // Malformed color & bicolor palette strictness
    reject(full(), &|d| {
        d["background"] = json!({"kind": "color", "color": "#GGGGGG"});
    });
    reject(bi(), &|d| {
        d["background"] = json!({"kind": "color", "color": "#2980B9"});
    });
    reject(bi(), &|d| {
        d["background"] = json!({
            "kind": "pattern", "pattern_id": "stripe-01",
            "primary_color": "#FFFFFF", "secondary_color": "#FF0000",
            "scale": 1, "rotation_deg": 0
        });
    });
    reject(bi(), &|d| {
        d["frame"] = json!({
            "frame_id": "frame-01", "primary_color": "#000000",
            "secondary_color": "#27AE60", "inset_mm": 1, "stroke_scale": 1
        });
    });
    reject(bi(), &|d| {
        let mut t = text_obj("t1");
        t["fill"]["color"] = json!("#123456");
        d["objects"] = json!([t]);
    });
    reject(bi(), &|d| {
        let mut t = text_obj("t2");
        t["deco"]["style"] = json!("shadow_outline");
        t["deco"]["stroke_color"] = json!("#00FF00");
        d["objects"] = json!([t]);
    });
    reject(bi(), &|d| {
        let mut s = shape_obj("s1", "rectangle");
        s["stroke_color"] = json!("#8E44AD");
        d["objects"] = json!([s]);
    });
    reject(bi(), &|d| {
        let mut l = line_obj("l1");
        l["stroke_color"] = json!("#16A085");
        d["objects"] = json!([l]);
    });
    reject(bi(), &|d| {
        d["objects"] = json!([sticker_obj("k1", "stk-warn", json!({"primary": "#E67E22"}))]);
    });

    // Data URL, traversal asset_id, invalid crop, long text, >8 sticker slots
    reject(full(), &|d| {
        d["objects"] = json!([image_obj("img_bad", "data:image/png;base64,AAAA")]);
    });
    reject(full(), &|d| {
        d["objects"] = json!([image_obj("img_trav", "..")]);
    });
    reject(full(), &|d| {
        let mut img = image_obj("img_crop", "sha256_abc");
        img["crop_rect"] = json!({"x": 0.8, "y": 0, "w": 0.5, "h": 1});
        d["objects"] = json!([img]);
    });
    reject(full(), &|d| {
        let mut tl = text_obj("txt_long");
        tl["content"] = json!("a".repeat(MAX_TEXT_CONTENT_LENGTH + 1));
        d["objects"] = json!([tl]);
    });
    reject(full(), &|d| {
        d["objects"] = json!([sticker_obj(
            "stk_9",
            "stk-01",
            json!({
                "s1": "#000", "s2": "#000", "s3": "#000", "s4": "#000",
                "s5": "#000", "s6": "#000", "s7": "#000", "s8": "#000", "s9": "#000"
            })
        )]);
    });

    // Print prefs bounds & device-specific cut_mode
    reject(full(), &|d| d["print_prefs"]["brightness"] = json!(4));
    reject(full(), &|d| {
        d["print_prefs"]["color_balance"] = json!([-4, 0, 2]);
    });
    reject(full(), &|d| d["print_prefs"]["cut_mode"] = json!("none"));
    let mut vc_half = full();
    vc_half["print_prefs"]["cut_mode"] = json!("half");
    assert!(validate_color_document(&vc_half).is_ok());

    reject(bi(), &|d| d["print_prefs"]["cut_mode"] = json!("half"));
    let mut ql_none = bi();
    ql_none["print_prefs"]["cut_mode"] = json!("none");
    assert!(validate_color_document(&ql_none).is_ok());
}

#[test]
fn extract_asset_references_deduplicates_and_sorts_bg_and_objects() {
    let mut doc = default_doc("full_color", 50.0, 85.0, "horizontal");
    assert!(extract_asset_references(&doc).is_empty());

    doc["background"] = json!({
        "kind": "image", "asset_id": "sha256_bg_001", "fit": "cover",
        "crop_rect": {"x": 0, "y": 0, "w": 1, "h": 1},
        "filter": default_filter(), "opacity": 1.0
    });
    doc["objects"] = json!([
        image_obj("img_1", "sha256_z_last"),
        image_obj("img_2", "sha256_a_first"),
        image_obj("img_3", "sha256_bg_001"),
        text_obj("txt_1")
    ]);
    assert_eq!(
        extract_asset_references(&doc),
        vec!["sha256_a_first", "sha256_bg_001", "sha256_z_last"]
    );
}

#[tokio::test]
async fn color_templates_isolate_from_mono_check_assets_and_enforce_optimistic_lock() {
    let c = test_client();

    let (st, mono_created) = c
        .req(
            Method::POST,
            "/api/templates",
            Some(json!({"name": "单色模板A", "document": mono_template_doc()})),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);
    let mono_id = mono_created["id"].as_str().unwrap().to_owned();

    // Invalid or mismatched editor_kind -> 400
    assert_eq!(
        c.status(Method::GET, "/api/templates?editor_kind=invalid", None)
            .await,
        StatusCode::BAD_REQUEST
    );
    let mismatch = json!({
        "name": "冲突",
        "editor_kind": "color",
        "document": default_doc("full_color", 50.0, 85.0, "horizontal")
    });
    assert_eq!(
        c.status(
            Method::POST,
            "/api/templates?editor_kind=mono",
            Some(mismatch)
        )
        .await,
        StatusCode::BAD_REQUEST
    );

    // Non-existent referenced asset rejected
    let mut missing_doc = default_doc("full_color", 50.0, 85.0, "horizontal");
    missing_doc["objects"] = json!([image_obj("img_m", &format!("sha256_{}", "a".repeat(64)))]);
    let (st, body) = c
        .req(
            Method::POST,
            "/api/templates?editor_kind=color",
            Some(json!({"name": "缺失资产模板", "document": missing_doc})),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert!(body["error"].as_str().unwrap().contains("图片"));

    // Upload real asset & save color template
    let asset_id = c.upload_asset([214, 40, 40]).await;
    let mut color_doc = default_doc("full_color", 50.0, 85.0, "horizontal");
    color_doc["objects"] = json!([image_obj("img_1", &asset_id), text_obj("txt_1")]);
    let (st, color_created) = c
        .req(
            Method::POST,
            "/api/templates?editor_kind=color",
            Some(json!({"name": "彩色模板A", "document": color_doc})),
        )
        .await;
    assert_eq!(
        (
            st,
            color_created["editor_kind"].as_str(),
            color_created["revision"].as_i64()
        ),
        (StatusCode::CREATED, Some("color"), Some(1))
    );
    let color_id = color_created["id"].as_str().unwrap().to_owned();

    // Strict list/detail isolation
    let (st, mono_list) = c.req(Method::GET, "/api/templates", None).await;
    assert_eq!(
        (st, mono_list.as_array().unwrap().len()),
        (StatusCode::OK, 1)
    );
    assert_eq!(mono_list[0]["id"], mono_id);

    let (st, color_list) = c
        .req(Method::GET, "/api/templates?editor_kind=color", None)
        .await;
    assert_eq!(
        (st, color_list.as_array().unwrap().len()),
        (StatusCode::OK, 1)
    );
    assert_eq!(color_list[0]["id"], color_id);

    assert_eq!(
        c.status(Method::GET, &format!("/api/templates/{color_id}"), None)
            .await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        c.status(
            Method::GET,
            &format!("/api/templates/{mono_id}?editor_kind=color"),
            None
        )
        .await,
        StatusCode::NOT_FOUND
    );

    // Referenced asset protected from deletion (409)
    let asset_uri = format!("/api/editor/assets/{asset_id}");
    assert_eq!(
        c.status(Method::DELETE, &asset_uri, None).await,
        StatusCode::CONFLICT
    );

    // Optimistic locking on update
    let mut updated_doc = color_doc.clone();
    updated_doc["canvas"]["length_mm"] = json!(90.0);
    let color_uri = format!("/api/templates/{color_id}?editor_kind=color");
    let stale = json!({"name": "彩色模板A-改", "document": updated_doc, "revision": 99});
    assert_eq!(
        c.status(Method::PUT, &color_uri, Some(stale)).await,
        StatusCode::CONFLICT
    );
    let valid_upd = json!({"name": "彩色模板A-改", "document": updated_doc, "revision": 1});
    let (st, updated) = c.req(Method::PUT, &color_uri, Some(valid_upd)).await;
    assert_eq!(
        (st, updated["revision"].as_i64()),
        (StatusCode::OK, Some(2))
    );

    // Delete only via color kind, then asset becomes deletable
    assert_eq!(
        c.status(
            Method::DELETE,
            &format!("/api/templates/{color_id}?revision=2"),
            None
        )
        .await,
        StatusCode::CONFLICT
    );
    assert_eq!(
        c.status(
            Method::DELETE,
            &format!("/api/templates/{color_id}?revision=2&editor_kind=color"),
            None
        )
        .await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        c.status(Method::DELETE, &asset_uri, None).await,
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn color_drafts_isolate_from_mono_reject_missing_assets_and_handle_revisions() {
    let c = test_client();
    let mono_id = uuid::Uuid::new_v4().to_string();
    let color_id = uuid::Uuid::new_v4().to_string();

    let mono_body = json!({"name": "单色草稿", "revision": 0, "snapshot": {"document": mono_template_doc(), "dataset": null}});
    assert_eq!(
        c.status(
            Method::PUT,
            &format!("/api/drafts/{mono_id}"),
            Some(mono_body)
        )
        .await,
        StatusCode::CREATED
    );

    // Cross-kind collision on same UUID -> 409
    let collide = json!({"name": "冲突彩色草稿", "revision": 1, "snapshot": {"document": default_doc("full_color", 50.0, 85.0, "horizontal")}});
    assert_eq!(
        c.status(
            Method::PUT,
            &format!("/api/drafts/{mono_id}?editor_kind=color"),
            Some(collide)
        )
        .await,
        StatusCode::CONFLICT
    );

    // Missing background asset -> 400
    let mut missing_bg = default_doc("full_color", 50.0, 85.0, "horizontal");
    missing_bg["background"] = json!({"kind": "image", "asset_id": format!("sha256_{}", "b".repeat(64)), "fit": "cover", "crop_rect": {"x": 0, "y": 0, "w": 1, "h": 1}, "filter": default_filter(), "opacity": 1.0});
    let color_uri = format!("/api/drafts/{color_id}?editor_kind=color");
    let bad_draft =
        json!({"name": "缺失背景草稿", "revision": 0, "snapshot": {"document": missing_bg}});
    assert_eq!(
        c.status(Method::PUT, &color_uri, Some(bad_draft)).await,
        StatusCode::BAD_REQUEST
    );

    // Save color draft with real background asset + idempotent retry
    let bg_asset = c.upload_asset([40, 120, 214]).await;
    let mut color_doc = default_doc("full_color", 50.0, 85.0, "horizontal");
    color_doc["background"] = json!({"kind": "image", "asset_id": bg_asset, "fit": "cover", "crop_rect": {"x": 0, "y": 0, "w": 1, "h": 1}, "filter": default_filter(), "opacity": 1.0});
    let payload = json!({"name": "彩色草稿1", "revision": 0, "editor_kind": "color", "snapshot": {"document": color_doc}});
    let (st, created) = c.req(Method::PUT, &color_uri, Some(payload.clone())).await;
    assert_eq!(
        (
            st,
            created["revision"].as_i64(),
            created["editor_kind"].as_str()
        ),
        (StatusCode::CREATED, Some(1), Some("color"))
    );

    let (st, retry) = c.req(Method::PUT, &color_uri, Some(payload)).await;
    assert_eq!((st, retry["revision"].as_i64()), (StatusCode::OK, Some(1)));

    // List & detail isolation
    let (st, mono_list) = c.req(Method::GET, "/api/drafts", None).await;
    assert_eq!(
        (st, mono_list.as_array().unwrap().len()),
        (StatusCode::OK, 1)
    );
    let (st, color_list) = c
        .req(Method::GET, "/api/drafts?editor_kind=color", None)
        .await;
    assert_eq!(
        (st, color_list.as_array().unwrap().len()),
        (StatusCode::OK, 1)
    );
    assert_eq!(color_list[0]["id"], color_id);
    assert_eq!(
        c.status(Method::GET, &format!("/api/drafts/{color_id}"), None)
            .await,
        StatusCode::NOT_FOUND
    );

    // Asset in-use protection, revision conflict, update dropping asset, then delete asset & draft
    let asset_uri = format!("/api/editor/assets/{bg_asset}");
    assert_eq!(
        c.status(Method::DELETE, &asset_uri, None).await,
        StatusCode::CONFLICT
    );
    let bi_doc = default_doc("bicolor_black_red", 62.0, 85.0, "horizontal");
    let conflict_upd = json!({"name": "冲突", "revision": 0, "snapshot": {"document": bi_doc}});
    assert_eq!(
        c.status(Method::PUT, &color_uri, Some(conflict_upd)).await,
        StatusCode::CONFLICT
    );
    let valid_upd =
        json!({"name": "彩色草稿1-双色", "revision": 1, "snapshot": {"document": bi_doc}});
    let (st, updated) = c.req(Method::PUT, &color_uri, Some(valid_upd)).await;
    assert_eq!(
        (st, updated["revision"].as_i64()),
        (StatusCode::OK, Some(2))
    );

    assert_eq!(
        c.status(Method::DELETE, &asset_uri, None).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        c.status(
            Method::DELETE,
            &format!("/api/drafts/{color_id}?revision=2"),
            None
        )
        .await,
        StatusCode::CONFLICT
    );
    assert_eq!(
        c.status(
            Method::DELETE,
            &format!("/api/drafts/{color_id}?revision=2&editor_kind=color"),
            None
        )
        .await,
        StatusCode::NO_CONTENT
    );
}
