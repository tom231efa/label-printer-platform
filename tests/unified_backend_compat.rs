//! Integration tests for P5-4 backend unified-editor compatibility:
//! - Updated VC-500W legacy submission wording without dual-editor references.
//! - Shared dataset access across mono, color, and unified editor kinds.
//! - Job recovery compatibility for legacy mono/color and new unified `source_ref` metadata.
//! - Platform JSON v1/v2/v3 import in `label_import` without regressing official formats.
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, GrayImage, ImageFormat, Luma};
use label_printer_platform::{
    AppState, api,
    config::{Config, PortRange},
    editor_store::{EditorKind, EditorKindFilter, ResourceKind},
    label_import, models,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fs, io::Cursor, path::Path};
use tower::ServiceExt;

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
        allowed_ports: vec![PortRange::range(9100, 9110)],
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
        let bytes = to_bytes(resp.into_body(), 4 * 1024 * 1024).await.unwrap();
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
    async fn del(&self, uri: &str) -> StatusCode {
        self.req(Method::DELETE, uri, None).await.0
    }
    async fn add_printer(&self, name: &str, model: &str, adapter: &str, width_mm: u16) -> String {
        let endpoint = if adapter == models::ADAPTER_BROTHER_VC500W {
            "tcp://127.0.0.1:9101"
        } else {
            "tcp://127.0.0.1:9100"
        };
        let body = json!({
            "name": name, "manufacturer": "Brother", "model": model, "location": "测试区",
            "adapter": adapter, "endpoint": endpoint,
            "media_width_mm": width_mm, "enabled": true
        });
        let (st, created) = self.post("/api/printers", body).await;
        assert_eq!(st, StatusCode::CREATED, "{created}");
        created["id"].as_str().unwrap().to_owned()
    }
}

fn parse(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap()
}

fn mono_png(width: u32, height: u32) -> Vec<u8> {
    let mut img = GrayImage::from_pixel(width, height, Luma([255]));
    for y in 0..height.min(16) {
        for x in 0..width.min(16) {
            img.put_pixel(x, y, Luma([0]));
        }
    }
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

fn sample_v1_doc() -> Value {
    parse(
        r#"{"schema_version":1,"width_mm":60.0,"height_mm":24.0,"dpi":360,"type_id":"general","objects":[]}"#,
    )
}

fn sample_v2_doc(color_mode: &str) -> Value {
    let mut doc = parse(
        r##"{"schema_version":2,"color_mode":"full_color",
        "canvas":{"width_mm":50.0,"length_mm":85.0,"auto_length":false,"orientation":"horizontal",
          "margin_preset":"small","margin_mm":{"top":2.0,"right":2.0,"bottom":2.0,"left":2.0},
          "bleed_mm":0.0,"reference_dpi":313},
        "background":{"kind":"color","color":"#FFFFFF"},"frame":null,"objects":[],
        "print_prefs":{"mode":"vivid","brightness":0,"color_balance":[0,0,0],"cut_mode":"full"}}"##,
    );
    doc["color_mode"] = json!(color_mode);
    if color_mode == "bicolor_black_red" {
        doc["canvas"]["width_mm"] = json!(62.0);
        doc["canvas"]["reference_dpi"] = json!(300);
    }
    doc
}

fn sample_v3_doc(color_mode: &str) -> Value {
    let mut doc = parse(
        r##"{"schema_version":3,"color_mode":"monochrome",
        "canvas":{"width_mm":62.0,"height_mm":24.0,"dpi":300,"type_id":"","orientation":"landscape",
          "length_mode":"fixed","margin_preset":"small",
          "margins_mm":{"top":2.0,"right":2.0,"bottom":2.0,"left":2.0},"margin_uniform":true,"bleed_mm":0.0},
        "background":{"kind":"color","color":"#FFFFFF"},"page_frame":null,
        "groups":[],"objects":[],"table_groups":[],
        "image_settings":{"algorithm":"threshold","threshold":128,"invert":false},
        "sequence":{"enabled":false,"field":"序号","mode":"numeric","radix":10,"start":1,"start_text":"1",
          "step":1,"digits":3,"zero_fill":true,"thousand_sep":false,"limit":"","format":"",
          "prefix":"","suffix":"","repeat":1,"alpha_start":"A","substring_template":"",
          "substring_start":0,"substring_length":1,"substring_kind":"numeric",
          "segments":[{"kind":"string","text":"A-"}],
          "continue_offset":0,"reset_after_print":false,"reset_per_record":false},
        "guides":[],"guides_locked":false,"guide_regions":[],"mirror_output":false,
        "print_prefs":{"mode":"vivid","brightness":0,"color_balance":[0,0,0],"cut_mode":"full"}}"##,
    );
    doc["color_mode"] = json!(color_mode);
    if color_mode == "full_color" {
        doc["canvas"]["bleed_mm"] = json!(0.508);
    }
    doc
}

fn sample_dataset(tag: &str) -> Value {
    json!({"columns": ["编号", "名称"], "rows": [[tag, "设备标签"]], "marked": [true]})
}

#[tokio::test]
async fn legacy_native_vc500w_wording_removes_dual_editor_reference() {
    let c = test_client();
    let vc_id = c
        .add_printer("VC 测试机", "VC-500W", models::ADAPTER_BROTHER_VC500W, 50)
        .await;
    let payload = STANDARD.encode(mono_png(16, 16));
    let (st, err) = c
        .post(
            "/api/jobs",
            json!({
                "printer_id": vc_id, "name": "旧单文件提交", "document_format": "image/png",
                "copies": 1, "payload_base64": payload, "idempotency_key": "legacy-vc500w-001"
            }),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{err}");
    let msg = err["error"].as_str().unwrap();
    assert_eq!(msg, "请通过编辑提交");
    assert!(!msg.contains("彩色编辑") && msg.chars().count() <= 15);

    let ql_id = c
        .add_printer("QL 测试机", "QL-820NWB", models::ADAPTER_BROTHER_QL, 62)
        .await;
    let (st, ql_err) = c
        .post(
            "/api/jobs",
            json!({
                "printer_id": ql_id, "name": "旧单文件提交", "document_format": "image/png",
                "copies": 1, "payload_base64": payload, "idempotency_key": "legacy-ql-001"
            }),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{ql_err}");
    assert_eq!(
        ql_err["error"].as_str().unwrap(),
        "请通过编辑或快速打印提交"
    );
}

#[tokio::test]
async fn datasets_coexist_across_mono_color_and_unified_without_breaking_template_isolation() {
    let c = test_client();
    let store = &c.state.store;

    // Previously rejected with "彩色编辑不支持数据集"; now all editor kinds share datasets.
    let ds_u = store
        .save_resource_for_editor(
            ResourceKind::Dataset,
            EditorKind::Unified,
            None,
            "统一数据集",
            sample_dataset("U-01"),
            None,
        )
        .unwrap();
    let ds_c = store
        .save_resource_for_editor(
            ResourceKind::Dataset,
            EditorKind::Color,
            None,
            "兼容数据集",
            sample_dataset("C-01"),
            None,
        )
        .unwrap();
    assert!(ds_u.get("editor_kind").is_none() && ds_c.get("editor_kind").is_none());
    let u_id = ds_u["id"].as_str().unwrap().to_owned();
    let c_id = ds_c["id"].as_str().unwrap().to_owned();

    assert_eq!(c.get("/api/datasets").await.1.as_array().unwrap().len(), 2);
    for kind in [EditorKind::Mono, EditorKind::Color, EditorKind::Unified] {
        let list = store
            .resources_by_editor(ResourceKind::Dataset, kind)
            .unwrap();
        assert_eq!(list.len(), 2);
        assert!(list.iter().all(|item| item.get("editor_kind").is_none()));
        assert!(
            store
                .resource_by_editor(ResourceKind::Dataset, &u_id, kind)
                .unwrap()
                .is_some()
        );
    }
    assert_eq!(
        store
            .resources_by_filter(ResourceKind::Dataset, EditorKindFilter::All)
            .unwrap()
            .len(),
        2
    );

    // Optimistic locking works across unified and HTTP dataset endpoints.
    assert!(
        store
            .save_resource_for_editor(
                ResourceKind::Dataset,
                EditorKind::Unified,
                Some(&u_id),
                "过期",
                sample_dataset("X"),
                Some(99)
            )
            .is_err()
    );
    let updated = store
        .save_resource_for_editor(
            ResourceKind::Dataset,
            EditorKind::Unified,
            Some(&u_id),
            "统一数据集-改",
            sample_dataset("U-02"),
            Some(1),
        )
        .unwrap();
    assert_eq!(updated["revision"], 2);
    let (st, detail) = c.get(&format!("/api/datasets/{u_id}")).await;
    assert_eq!(
        (st, detail["name"].as_str(), detail["revision"].as_i64()),
        (StatusCode::OK, Some("统一数据集-改"), Some(2))
    );

    assert!(
        store
            .delete_resource_for_editor(ResourceKind::Dataset, EditorKind::Unified, &u_id, 2)
            .unwrap()
    );
    assert_eq!(
        c.del(&format!("/api/datasets/{c_id}?revision=1")).await,
        StatusCode::NO_CONTENT
    );
    assert!(store.resources(ResourceKind::Dataset).unwrap().is_empty());

    // Template isolation between mono/color/unified remains strictly unchanged.
    for (uri, name, doc) in [
        ("/api/templates", "单色模板", sample_v1_doc()),
        (
            "/api/templates?editor_kind=color",
            "彩色模板",
            sample_v2_doc("full_color"),
        ),
        (
            "/api/templates?editor_kind=unified",
            "统一模板",
            sample_v3_doc("monochrome"),
        ),
    ] {
        assert_eq!(
            c.post(uri, json!({"name": name, "document": doc})).await.0,
            StatusCode::CREATED
        );
    }
    for (uri, expected) in [
        ("/api/templates", 1),
        ("/api/templates?editor_kind=color", 1),
        ("/api/templates?editor_kind=unified", 1),
        ("/api/templates?editor_kind=all", 3),
    ] {
        assert_eq!(
            c.get(uri).await.1.as_array().unwrap().len(),
            expected,
            "{uri}"
        );
    }
}

#[tokio::test]
async fn job_recovery_api_handles_mono_color_and_unified_source_refs_and_continuations() {
    let c = test_client();
    let pid = c
        .add_printer(
            "P950 恢复测试",
            "PT-P950NW",
            models::ADAPTER_BROTHER_RASTER,
            12,
        )
        .await;
    let printer = c.state.store.printer(&pid).unwrap().unwrap();
    let ready_cap = parse(
        r#"{"model_code":112,"media_width_mm":12,"media_type":1,"error_1":0,"error_2":0,
        "state_type":0,"phase_type":0,"extended_error":0,"country_code":48,"battery_level":4,
        "media_width_code":12,"media_length_mm":0,"mode":0,"phase_number":0,
        "notification_number":0,"tape_color":1,"text_color":8,"raw_status_hex":"synthetic-frame",
        "device_state":{"blocking":false,"category":"ready","label":"就绪"}}"#,
    );
    c.state
        .store
        .probe_result(
            &pid,
            &printer.config.target_fingerprint(),
            "ready",
            Some(ready_cap),
            None,
        )
        .unwrap();

    let (st, caps) = c
        .get(&format!("/api/printers/{pid}/print-capabilities"))
        .await;
    assert_eq!(st, StatusCode::OK, "{caps}");
    let mode_prof = &caps["modes"][0];
    let height_px = mode_prof["printable_height_points"].as_u64().unwrap() as u32;
    let width_px = mode_prof["min_length_dots"].as_u64().unwrap().max(120) as u32;
    let page_b64 = STANDARD.encode(mono_png(width_px, height_px));
    let (st, prev) = c
        .post(
            "/api/print/preview",
            json!({"printer_id": pid, "pages_base64": [&page_b64, &page_b64], "copies": 1, "settings": {"mode": mode_prof["id"], "cut_mode": "each_label"}}),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{prev}");

    let mono_draft_id = uuid::Uuid::new_v4().to_string();
    let color_draft_id = uuid::Uuid::new_v4().to_string();
    let unified_draft_id = uuid::Uuid::new_v4().to_string();
    for (uri, body) in [
        (
            format!("/api/drafts/{mono_draft_id}"),
            json!({"name": "单色草稿", "revision": 0, "snapshot": {"document": sample_v1_doc(), "dataset": null}}),
        ),
        (
            format!("/api/drafts/{color_draft_id}?editor_kind=color"),
            json!({"name": "彩色草稿", "revision": 0, "snapshot": {"document": sample_v2_doc("bicolor_black_red")}}),
        ),
        (
            format!("/api/drafts/{unified_draft_id}?editor_kind=unified"),
            json!({"name": "统一草稿", "revision": 0, "snapshot": {"document": sample_v3_doc("monochrome"), "dataset": {"data": sample_dataset("R-1")}}}),
        ),
    ] {
        assert_eq!(c.put(&uri, body).await.0, StatusCode::CREATED, "{uri}");
    }

    let color_tpl_id = c
        .post(
            "/api/templates?editor_kind=color",
            json!({"name": "彩色模板", "document": sample_v2_doc("full_color")}),
        )
        .await
        .1["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let upgraded_tpl_id = c
        .post(
            "/api/templates",
            json!({"name": "待升级模板", "document": sample_v1_doc()}),
        )
        .await
        .1["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        c.put(
            &format!("/api/templates/{upgraded_tpl_id}?editor_kind=unified"),
            json!({"name": "已升级模板", "document": sample_v3_doc("monochrome"), "revision": 1})
        )
        .await
        .0,
        StatusCode::OK
    );

    let submit_job = |key: &str, source_ref: Value| {
        json!({
            "printer_id": pid, "name": format!("恢复测试-{key}"),
            "pages_base64": [&page_b64, &page_b64], "copies": 1,
            "settings": prev["effective_settings"], "media_signature": prev["media_signature"],
            "target_fingerprint": prev["target_fingerprint"], "idempotency_key": key,
            "source_ref": source_ref,
        })
    };

    assert_eq!(
        c.post(
            "/api/jobs/native",
            submit_job(
                "rec-bad-kind-001",
                json!({"draft_id": unified_draft_id, "editor_kind": "invalid"})
            )
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    let cases = [
        (
            "rec-unified-001",
            json!({"source_kind": "unified_editor", "editor_kind": "unified", "draft_id": unified_draft_id}),
            Some("unified"),
            Some("unified_editor"),
        ),
        (
            "rec-legacy-mono-001",
            json!({"source_kind": "editor", "draft_id": mono_draft_id}),
            Some("mono"),
            Some("editor"),
        ),
        (
            "rec-legacy-color-001",
            json!({"source_kind": "color_editor", "draft_id": color_draft_id}),
            Some("color"),
            Some("color_editor"),
        ),
        (
            "rec-upgraded-tpl-001",
            json!({"source_kind": "editor", "template_id": upgraded_tpl_id}),
            Some("unified"),
            Some("editor"),
        ),
        (
            "rec-deleted-draft-tpl-001",
            json!({"draft_id": uuid::Uuid::new_v4().to_string(), "template_id": color_tpl_id}),
            Some("color"),
            None,
        ),
        (
            "rec-deleted-unified-001",
            json!({"source_kind": "unified_editor", "draft_id": uuid::Uuid::new_v4().to_string()}),
            Some("unified"),
            Some("unified_editor"),
        ),
        (
            "rec-deleted-color-001",
            json!({"source_kind": "color_editor", "draft_id": uuid::Uuid::new_v4().to_string()}),
            Some("color"),
            Some("color_editor"),
        ),
        (
            "rec-bare-legacy-001",
            json!({"draft_id": uuid::Uuid::new_v4().to_string()}),
            Some("mono"),
            None,
        ),
        (
            "rec-quick-print-001",
            json!({"source_kind": "quick_text"}),
            None,
            Some("quick_text"),
        ),
    ];

    let mut unified_job_id = String::new();
    for (key, src, want_editor, want_source) in cases {
        let req = submit_job(key, src);
        let (st, created) = c.post("/api/jobs/native", req.clone()).await;
        assert_eq!(st, StatusCode::CREATED, "key={key}: {created}");
        assert_eq!(c.post("/api/jobs/native", req).await.0, StatusCode::OK);
        let jid = created["job"]["id"].as_str().unwrap().to_owned();
        c.state
            .store
            .transition_with_confirmed(
                &jid,
                &["queued"],
                "needs_review",
                None,
                "中断待核对",
                "test",
                Some(1),
            )
            .unwrap()
            .unwrap();
        let (st, rec) = c.get(&format!("/api/jobs/{jid}/recovery")).await;
        assert_eq!(st, StatusCode::OK, "key={key}: {rec}");
        assert_eq!(
            (
                rec["source_ref"]["editor_kind"].as_str(),
                rec["source_ref"]["source_kind"].as_str()
            ),
            (want_editor, want_source),
            "key={key}: {rec}"
        );
        if key == "rec-unified-001" {
            unified_job_id = jid;
        } else {
            let body = json!({"action": "abandon", "confirmed_pages": 1, "idempotency_key": format!("abandon-{key}")});
            assert_eq!(
                c.post(&format!("/api/jobs/{jid}/recover"), body).await.0,
                StatusCode::OK
            );
        }
    }

    let retry_body = json!({"action": "retry", "resume_from_page": 2, "confirmed_pages": 1, "idempotency_key": "retry-rec-unified-001"});
    let (st, retried) = c
        .post(&format!("/api/jobs/{unified_job_id}/recover"), retry_body)
        .await;
    assert_eq!(st, StatusCode::CREATED, "{retried}");
    let cont_id = retried["continuation_job"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        retried["continuation_job"]["native"]["source_ref"]["editor_kind"],
        "unified"
    );
    c.state
        .store
        .transition_with_confirmed(
            &cont_id,
            &["queued"],
            "needs_review",
            None,
            "续打中断",
            "test",
            Some(0),
        )
        .unwrap()
        .unwrap();
    let (st, cont_rec) = c.get(&format!("/api/jobs/{cont_id}/recovery")).await;
    assert_eq!(st, StatusCode::OK, "{cont_rec}");
    assert_eq!(
        (
            cont_rec["source_ref"]["editor_kind"].as_str(),
            cont_rec["source_ref"]["draft_id"].as_str()
        ),
        (Some("unified"), Some(unified_draft_id.as_str()))
    );
}

#[derive(Deserialize)]
struct FixtureManifest {
    fixtures: Vec<FixtureEntry>,
}
#[derive(Deserialize)]
struct FixtureEntry {
    file: String,
}

#[tokio::test]
async fn label_import_supports_v1_v2_v3_json_and_preserves_official_format_behavior() {
    let c = test_client();

    let mut v1 = sample_v1_doc();
    v1["name"] = json!("导出单色标签");
    let mut v1_bom = b"\xef\xbb\xbf".to_vec();
    v1_bom.extend_from_slice(v1.to_string().as_bytes());
    let (st, res_v1) = c
        .post(
            "/api/labels/identify",
            json!({"filename": "mono.json", "payload_base64": STANDARD.encode(&v1_bom)}),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{res_v1}");
    assert_eq!(
        (
            res_v1["format"].as_str(),
            res_v1["schema_version"].as_i64(),
            res_v1["editor_kind"].as_str(),
            res_v1["editable"].as_bool()
        ),
        (Some("platform_json"), Some(1), Some("mono"), Some(true))
    );
    assert_eq!(res_v1["document"], v1);

    for (ver, kind, doc) in [
        (2, "color", sample_v2_doc("full_color")),
        (2, "color", sample_v2_doc("bicolor_black_red")),
        (3, "unified", sample_v3_doc("monochrome")),
        (3, "unified", sample_v3_doc("bicolor_black_red")),
        (3, "unified", sample_v3_doc("full_color")),
    ] {
        let mut exported = doc;
        exported["name"] = json!("导出标签");
        let (st, res) = c.post("/api/labels/identify", json!({"filename": "label.json", "payload_base64": STANDARD.encode(exported.to_string().as_bytes())})).await;
        assert_eq!(st, StatusCode::OK, "v{ver}: {res}");
        assert_eq!(
            (
                res["format"].as_str(),
                res["schema_version"].as_i64(),
                res["editor_kind"].as_str(),
                res["editable"].as_bool()
            ),
            (Some("platform_json"), Some(ver), Some(kind), Some(true))
        );
        assert_eq!(res["document"], exported);
    }

    // Every valid v3 contract fixture passes label_import and every invalid fixture fails.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/unified-editor");
    let valid_m: FixtureManifest =
        serde_json::from_str(&fs::read_to_string(root.join("v3/manifest.json")).unwrap()).unwrap();
    for entry in &valid_m.fixtures {
        let bytes = fs::read(root.join("v3").join(&entry.file)).unwrap();
        let res = label_import::identify(&entry.file, &bytes)
            .unwrap_or_else(|e| panic!("{} rejected: {e:#}", entry.file));
        assert_eq!(
            (
                res["format"].as_str(),
                res["schema_version"].as_i64(),
                res["editor_kind"].as_str()
            ),
            (Some("platform_json"), Some(3), Some("unified")),
            "{}",
            entry.file
        );
    }
    let invalid_m: FixtureManifest =
        serde_json::from_str(&fs::read_to_string(root.join("v3-invalid/manifest.json")).unwrap())
            .unwrap();
    for entry in &invalid_m.fixtures {
        let bytes = fs::read(root.join("v3-invalid").join(&entry.file)).unwrap();
        assert!(
            label_import::identify(&entry.file, &bytes).is_err(),
            "invalid {} passed",
            entry.file
        );
    }

    let mut bad_v1 = sample_v1_doc();
    bad_v1["dpi"] = json!(999);
    let mut bad_v2 = sample_v2_doc("bicolor_black_red");
    bad_v2["background"] = json!({"kind": "color", "color": "#2980B9"});
    for bad in [
        bad_v1.to_string(),
        bad_v2.to_string(),
        json!({"schema_version": 0}).to_string(),
        json!({"schema_version": 4}).to_string(),
        json!({"schema_version": "3"}).to_string(),
        json!({"objects": []}).to_string(),
        "[]".to_owned(),
        "{not-json".to_owned(),
    ] {
        let (st, err) = c
            .post(
                "/api/labels/identify",
                json!({"filename": "bad.json", "payload_base64": STANDARD.encode(bad.as_bytes())}),
            )
            .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{bad} -> {err}");
    }

    // Official Brother LBX XML, standalone PNG, and PDF continue working without regression.
    let lbx_xml = r##"<?xml version="1.0" encoding="UTF-8"?>
<pt:document xmlns:pt="http://schemas.brother.info/ptouch/2007/lbx/main"
  xmlns:style="http://schemas.brother.info/ptouch/2007/lbx/style"
  xmlns:text="http://schemas.brother.info/ptouch/2007/lbx/text">
  <pt:body><style:sheet name="S">
    <style:paper width="68.03pt" height="141.73pt" orientation="landscape" />
    <pt:objects><text:text>
      <pt:objectStyle x="6pt" y="6pt" width="80pt" height="14pt" angle="0" />
      <text:ptFontInfo><text:logFont name="Arial" weight="400" /><text:fontExt size="10pt" textColor="#000000" /></text:ptFontInfo>
      <pt:data>LBX-OK</pt:data>
    </text:text></pt:objects>
  </style:sheet></pt:body>
</pt:document>"##;
    let res_lbx = label_import::identify("official.xml", lbx_xml.as_bytes()).unwrap();
    assert_eq!(
        (
            res_lbx["format"].as_str(),
            res_lbx["editable"].as_bool(),
            res_lbx["document"]["schema_version"].as_i64()
        ),
        (Some("brother_lbx_subset"), Some(true), Some(1))
    );
    let res_png = label_import::identify("pic.png", &mono_png(20, 12)).unwrap();
    assert_eq!(
        (
            res_png["format"].as_str(),
            res_png["editable"].as_bool(),
            res_png["supported"].as_bool()
        ),
        (Some("png"), Some(false), Some(true))
    );
    let res_pdf = label_import::identify("doc.pdf", b"%PDF-1.4\n%%EOF").unwrap();
    assert_eq!(
        (
            res_pdf["format"].as_str(),
            res_pdf["editable"].as_bool(),
            res_pdf["supported"].as_bool()
        ),
        (Some("pdf"), Some(false), Some(false))
    );
}
