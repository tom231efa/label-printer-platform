//! Regression tests for draft capacity auto-eviction, named-draft protection,
//! transactional rollback, asset reference cleanup, and concurrency bounds.
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode},
};
use image::{ImageBuffer, ImageFormat, Rgb};
use label_printer_platform::{
    AppState, api, config::Config, editor_assets::AssetQuota, model::now,
};
use serde_json::{Value, json};
use std::io::Cursor;
use tokio::task::JoinSet;
use tower::ServiceExt;

struct Client {
    state: AppState,
    router: Router,
    auth: String,
}

impl Client {
    fn new() -> Self {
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
        let router = api::router(state.clone());
        Self {
            state,
            router,
            auth: format!("Bearer {token}"),
        }
    }

    async fn req(&self, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut builder = Request::builder()
            .method(method)
            .uri(uri)
            .header("host", "127.0.0.1:8080")
            .header("authorization", &self.auth);
        let payload = if let Some(v) = body {
            builder = builder.header("content-type", "application/json");
            Body::from(v.to_string())
        } else {
            Body::empty()
        };
        let resp = self
            .router
            .clone()
            .oneshot(builder.body(payload).unwrap())
            .await
            .unwrap();
        let status = resp.status();
        let bytes = to_bytes(resp.into_body(), 4 * 1024 * 1024).await.unwrap();
        let parsed = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or(Value::Null)
        };
        (status, parsed)
    }

    async fn put_draft(
        &self,
        id: &str,
        name: &str,
        revision: i64,
        doc: Value,
    ) -> (StatusCode, Value) {
        let uri = format!("/api/drafts/{id}?editor_kind=unified");
        let body = json!({
            "name": name,
            "revision": revision,
            "editor_kind": "unified",
            "snapshot": {
                "document": doc,
                "dataset": null
            }
        });
        self.req(Method::PUT, &uri, Some(body)).await
    }
}

fn unified_doc(objects: Value) -> Value {
    let mut doc: Value = serde_json::from_str(
        r##"{
        "schema_version":3,"color_mode":"full_color",
        "canvas":{"width_mm":62.0,"height_mm":24.0,"dpi":300,"type_id":"","orientation":"landscape",
          "length_mode":"fixed","margin_preset":"small",
          "margins_mm":{"top":2.0,"right":2.0,"bottom":2.0,"left":2.0},"margin_uniform":true,"bleed_mm":0.508},
        "background":{"kind":"color","color":"#FFFFFF"},"page_frame":null,
        "groups":[],"objects":[],"table_groups":[],
        "image_settings":{"algorithm":"threshold","threshold":128,"invert":false},
        "sequence":{"enabled":false,"field":"序号","mode":"segments","radix":10,"start":1,"start_text":"1",
          "step":1,"digits":3,"zero_fill":true,"thousand_sep":false,"limit":"","format":"",
          "prefix":"","suffix":"","repeat":1,"alpha_start":"A","substring_template":"",
          "substring_start":0,"substring_length":1,"substring_kind":"numeric",
          "segments":[
            {"kind":"string","text":"A-"},
            {"kind":"numeric","radix":10,"start":1,"start_text":"1","step":1,"repeat":1,
             "digits":3,"zero_fill":true,"thousand_sep":false,"limit":"","format":""}],
          "continue_offset":0,"reset_after_print":false,"reset_per_record":false},
        "guides":[],"guides_locked":false,
        "guide_regions":[],"mirror_output":false,
        "print_prefs":{"mode":"vivid","brightness":0,"color_balance":[0,0,0],"cut_mode":"full"}
    }"##,
    )
    .unwrap();
    doc["objects"] = objects;
    doc
}

fn image_obj(id: &str, asset_id: &str) -> Value {
    let mut obj: Value = serde_json::from_str(
        r##"{"id":"","type":"image","name":"image","parent_id":null,"x_mm":4.0,"y_mm":4.0,
        "width_mm":20.0,"height_mm":10.0,"rotation_deg":0.0,"flip_x":false,"flip_y":false,
        "opacity":1.0,"visible":true,"locked":false,"asset_id":null,"inline_source":null,
        "natural_width":8,"natural_height":8,"fit":"contain",
        "crop_rect":{"x":0.0,"y":0.0,"w":1.0,"h":1.0},"trim_shape":"rectangle",
        "transparent_bg":false,"filter":{"preset":"none","brightness":0,"contrast":0,"saturation":0},
        "bicolor_mode":"dither"}"##,
    )
    .unwrap();
    obj["id"] = json!(id);
    obj["asset_id"] = json!(asset_id);
    obj
}

fn encode_png(rgb: [u8; 3]) -> Vec<u8> {
    let img: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_pixel(4, 4, Rgb(rgb));
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png).unwrap();
    out.into_inner()
}

#[tokio::test]
async fn evicts_oldest_unnamed_draft_while_preserving_named_draft_and_releases_assets() {
    let c = Client::new();
    let old_ts = now() - 15 * 86_400;
    let evicted_only_asset = c
        .state
        .store
        .save_editor_asset_with_quota(&encode_png([10, 20, 30]), AssetQuota::default(), old_ts)
        .unwrap()
        .asset_id;
    let gc_evicted_asset = c
        .state
        .store
        .save_editor_asset_with_quota(&encode_png([70, 80, 90]), AssetQuota::default(), old_ts)
        .unwrap()
        .asset_id;
    let shared_asset = c
        .state
        .store
        .save_editor_asset_with_quota(&encode_png([40, 50, 60]), AssetQuota::default(), old_ts)
        .unwrap()
        .asset_id;

    // 1 named draft created FIRST (oldest overall) must NEVER be evicted.
    let named_id = uuid::Uuid::new_v4().to_string();
    let (st, _) = c
        .put_draft(
            &named_id,
            "工位资产标签",
            0,
            unified_doc(json!([image_obj("img_named", &shared_asset)])),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED);

    // 99 unnamed auto-saved drafts: first one references evicted_only_asset + gc_evicted_asset + shared_asset.
    let mut unnamed_ids = Vec::with_capacity(99);
    for i in 0..99 {
        let id = uuid::Uuid::new_v4().to_string();
        let objects = if i == 0 {
            json!([
                image_obj("img_evicted", &evicted_only_asset),
                image_obj("img_gc_evicted", &gc_evicted_asset),
                image_obj("img_shared", &shared_asset)
            ])
        } else {
            json!([])
        };
        let (st, _) = c
            .put_draft(&id, "未命名标签", 0, unified_doc(objects))
            .await;
        assert_eq!(st, StatusCode::CREATED, "unnamed draft {i}");
        unnamed_ids.push(id);
    }

    // Before eviction, evicted_only_asset is protected as in-use.
    assert_eq!(
        c.req(
            Method::DELETE,
            &format!("/api/editor/assets/{evicted_only_asset}"),
            None
        )
        .await
        .0,
        StatusCode::CONFLICT
    );

    // Creating a 101st draft succeeds by evicting the oldest unnamed draft (unnamed_ids[0]).
    let new_id = uuid::Uuid::new_v4().to_string();
    let (st, created) = c
        .put_draft(&new_id, "未命名标签", 0, unified_doc(json!([])))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{created}");

    let (list_st, list) = c
        .req(Method::GET, "/api/drafts?editor_kind=unified", None)
        .await;
    assert_eq!(list_st, StatusCode::OK);
    let items = list.as_array().unwrap();
    assert_eq!(items.len(), 100);

    // Oldest unnamed draft was evicted; named draft and second-oldest unnamed draft remain.
    assert_eq!(
        c.req(
            Method::GET,
            &format!("/api/drafts/{}?editor_kind=unified", unnamed_ids[0]),
            None
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        c.req(
            Method::GET,
            &format!("/api/drafts/{named_id}?editor_kind=unified"),
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        c.req(
            Method::GET,
            &format!("/api/drafts/{}?editor_kind=unified", unnamed_ids[1]),
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        c.req(
            Method::GET,
            &format!("/api/drafts/{new_id}?editor_kind=unified"),
            None
        )
        .await
        .0,
        StatusCode::OK
    );

    // Asset referenced only by the evicted draft is now unreferenced and eligible for cleanup,
    // while the asset still referenced by the named draft remains protected.
    assert_eq!(
        c.req(
            Method::DELETE,
            &format!("/api/editor/assets/{shared_asset}"),
            None
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        c.req(
            Method::DELETE,
            &format!("/api/editor/assets/{evicted_only_asset}"),
            None
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    // Periodic orphan GC reclaims gc_evicted_asset once past grace period while keeping shared_asset.
    let future_cutoff = now() + 30 * 86_400;
    assert_eq!(
        c.state
            .store
            .prune_orphan_editor_assets_batch(future_cutoff, 100)
            .unwrap(),
        1
    );
    assert!(
        c.state
            .store
            .editor_asset(&gc_evicted_asset)
            .unwrap()
            .is_none()
    );
    assert!(c.state.store.editor_asset(&shared_asset).unwrap().is_some());
}

#[tokio::test]
async fn rejects_when_all_100_drafts_are_named_and_rolls_back_on_validation_error() {
    let c = Client::new();
    let mut named_ids = Vec::with_capacity(100);
    for i in 0..100 {
        let id = uuid::Uuid::new_v4().to_string();
        let (st, _) = c
            .put_draft(&id, &format!("已命名草稿 {i}"), 0, unified_doc(json!([])))
            .await;
        assert_eq!(st, StatusCode::CREATED);
        named_ids.push(id);
    }

    // The 101st draft is refused with the cap message, as a plain error rather than a revision conflict.
    let overflow_id = uuid::Uuid::new_v4().to_string();
    let (st, body) = c
        .put_draft(&overflow_id, "未命名标签", 0, unified_doc(json!([])))
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "草稿已达 100 份上限，请先清理");

    // Updating an existing named draft at capacity still succeeds.
    let (upd_st, _) = c
        .put_draft(
            &named_ids[0],
            "已命名草稿 0（修改）",
            1,
            unified_doc(json!([])),
        )
        .await;
    assert_eq!(upd_st, StatusCode::OK);

    // Replace one named draft with an unnamed draft to verify transactional rollback:
    // failing asset check during 101st creation must NOT evict the unnamed draft.
    assert_eq!(
        c.req(
            Method::DELETE,
            &format!(
                "/api/drafts/{}?revision=1&editor_kind=unified",
                named_ids[99]
            ),
            None
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    let unnamed_id = uuid::Uuid::new_v4().to_string();
    assert_eq!(
        c.put_draft(&unnamed_id, "未命名标签", 0, unified_doc(json!([])))
            .await
            .0,
        StatusCode::CREATED
    );

    let missing_asset_id = format!("sha256_{}", "a".repeat(64));
    let bad_new_id = uuid::Uuid::new_v4().to_string();
    let (bad_st, _) = c
        .put_draft(
            &bad_new_id,
            "新草稿",
            0,
            unified_doc(json!([image_obj("img_missing", &missing_asset_id)])),
        )
        .await;
    assert_eq!(bad_st, StatusCode::BAD_REQUEST);

    // Eviction was rolled back because creation failed inside the same transaction.
    assert_eq!(
        c.req(
            Method::GET,
            &format!("/api/drafts/{unnamed_id}?editor_kind=unified"),
            None
        )
        .await
        .0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn concurrent_draft_creation_never_exceeds_limit_and_protects_named_drafts() {
    let c = Client::new();

    // Seed 98 named drafts + 2 unnamed drafts (= 100 total).
    let mut named_ids = Vec::with_capacity(98);
    for i in 0..98 {
        let id = uuid::Uuid::new_v4().to_string();
        assert_eq!(
            c.put_draft(&id, &format!("保留草稿 {i}"), 0, unified_doc(json!([])))
                .await
                .0,
            StatusCode::CREATED
        );
        named_ids.push(id);
    }
    let mut unnamed_ids = Vec::with_capacity(2);
    for _ in 0..2 {
        let id = uuid::Uuid::new_v4().to_string();
        assert_eq!(
            c.put_draft(&id, "未命名标签", 0, unified_doc(json!([])))
                .await
                .0,
            StatusCode::CREATED
        );
        unnamed_ids.push(id);
    }

    // Concurrently attempt to create new named drafts across parallel HTTP waves:
    // the upload limiter permits 2 simultaneous heavy requests; bursts beyond 2 may return 429,
    // while across all concurrent requests at most 2 can evict the 2 unnamed drafts and total
    // drafts must never exceed 100.
    let mut created = 0usize;
    let mut conflicts = 0usize;
    let mut busy = 0usize;
    for wave in 0..4 {
        let mut set = JoinSet::new();
        for i in 0..4 {
            let router = c.router.clone();
            let auth = c.auth.clone();
            let idx = wave * 4 + i;
            set.spawn(async move {
                let id = uuid::Uuid::new_v4().to_string();
                let body = json!({
                    "name": format!("并发命名草稿 {idx}"),
                    "revision": 0,
                    "editor_kind": "unified",
                    "snapshot": {
                        "document": unified_doc(json!([])),
                        "dataset": null
                    }
                });
                let req = Request::builder()
                    .method(Method::PUT)
                    .uri(format!("/api/drafts/{id}?editor_kind=unified"))
                    .header("host", "127.0.0.1:8080")
                    .header("authorization", auth)
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap();
                router.oneshot(req).await.unwrap().status()
            });
        }
        while let Some(res) = set.join_next().await {
            match res.unwrap() {
                StatusCode::CREATED => created += 1,
                StatusCode::BAD_REQUEST => conflicts += 1,
                StatusCode::TOO_MANY_REQUESTS => busy += 1,
                other => panic!("unexpected status: {other}"),
            }
        }
    }
    assert_eq!(created, 2);
    assert!(
        conflicts >= 2,
        "expected refusals once unnamed drafts were exhausted (conflicts={conflicts}, busy={busy})"
    );
    assert_eq!(created + conflicts + busy, 16);

    let (_, list) = c
        .req(Method::GET, "/api/drafts?editor_kind=unified", None)
        .await;
    let items = list.as_array().unwrap();
    assert_eq!(items.len(), 100);
    for id in &unnamed_ids {
        assert!(!items.iter().any(|item| item["id"] == *id));
    }
    for id in &named_ids {
        assert!(items.iter().any(|item| item["id"] == *id));
    }
}
