//! HTTP/queue contract tests; all printer transport is synthetic loopback TCP.
#[path = "native_cases/brother_models.rs"]
mod brother_models;
#[path = "native_cases/clean_copy.rs"]
mod clean_copy;
#[path = "native_cases/cross_vendor_split.rs"]
mod cross_vendor_split;
#[path = "native_print_workflow/design.rs"]
mod design;
#[path = "native_cases/dynamic_copies.rs"]
mod dynamic_copies;
#[path = "native_cases/dynamic_copies_lifecycle.rs"]
mod dynamic_copies_lifecycle;
#[path = "native_cases/dynamic_copies_recovery.rs"]
mod dynamic_copies_recovery;
#[path = "native_cases/epson_local_agent.rs"]
mod epson_local_agent;
#[path = "native_cases/epson_models.rs"]
mod epson_models;
#[path = "native_cases/epson_settings.rs"]
mod epson_settings;
#[path = "native_cases/error_states.rs"]
mod error_states;
#[path = "native_cases/recovery_cut_phase.rs"]
mod recovery_cut_phase;
#[path = "native_cases/recovery_strategy_auto.rs"]
mod recovery_strategy_auto;
#[path = "native_cases/scheduling_strategy.rs"]
mod scheduling_strategy;
#[path = "../src/protocol/test_ports.rs"]
mod test_ports;
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, GrayImage, ImageFormat, Luma};
use label_printer_platform::{
    AppState, api,
    config::Config,
    model::{Page, Printer},
    native_payload, worker,
};
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use std::{io::Cursor, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    task::JoinHandle,
    time::timeout,
};

struct Server {
    state: AppState,
    base: String,
    client: Client,
    task: JoinHandle<()>,
}
impl Server {
    async fn start() -> Self {
        let state = AppState::new(Config {
            listen: "127.0.0.1:0".into(),
            database: ":memory:".into(),
            token: format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4()),
            allow_loopback: true,
            allow_http_login: false,
            workers: 1,
            public_origin: None,
            allowed_ports: vec![label_printer_platform::config::PortRange::range(
                1024, 65535,
            )],
            job_payload_retention_days: 30,
            audit_retention_days: 180,
        })
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = api::router(state.clone());
        let task = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(20))
            .build()
            .unwrap();
        Self {
            state,
            base,
            client,
            task,
        }
    }
    async fn call(&self, method: Method, path: &str, body: Option<&Value>) -> (StatusCode, Value) {
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.base))
            .header(
                "authorization",
                format!("Bearer {}", self.state.config.token),
            );
        if let Some(body) = body {
            request = request
                .header("content-type", "application/json")
                .body(serde_json::to_vec(body).unwrap());
        }
        let response = request.send().await.unwrap();
        let code = response.status();
        let bytes = response.bytes().await.unwrap();
        let value = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| json!({"text":String::from_utf8_lossy(&bytes)}));
        (code, value)
    }
    async fn printer(&self, endpoint: &str, capabilities: Value) -> Printer {
        let body = json!({"name":"Synthetic native printer","manufacturer":"Brother","model":"PT-P950NW",
            "adapter":"brother_raster","endpoint":endpoint,"web_url":null,"media_width_mm":12,"enabled":true});
        let (status, p) = self.call(Method::POST, "/api/printers", Some(&body)).await;
        assert_eq!(status, StatusCode::CREATED, "{p}");
        let stored = self
            .state
            .store
            .printer(p["id"].as_str().unwrap())
            .unwrap()
            .unwrap();
        self.set_capability(&stored, capabilities);
        self.state.store.printer(&stored.id).unwrap().unwrap()
    }
    fn set_capability(&self, p: &Printer, capabilities: Value) {
        self.state
            .store
            .probe_result(
                &p.id,
                &p.config.target_fingerprint(),
                "ready",
                Some(capabilities),
                None,
            )
            .unwrap();
    }
    fn count(&self) -> u64 {
        self.state.store.jobs(&Page::default()).unwrap()["total"]
            .as_u64()
            .unwrap()
    }
    async fn preview(
        &self,
        p: &Printer,
        pages: &[Vec<u8>],
        copies: u16,
        settings: Option<Value>,
    ) -> Value {
        let mut body = json!({"printer_id":p.id,"pages_base64":pages.iter().map(|p|STANDARD.encode(p)).collect::<Vec<_>>(),"copies":copies});
        if let Some(settings) = settings {
            body["settings"] = settings;
        }
        let (status, value) = self
            .call(Method::POST, "/api/print/preview", Some(&body))
            .await;
        assert_eq!(status, StatusCode::OK, "{value}");
        value
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn capabilities(kind: u8, color: u8) -> Value {
    json!({"model_code":112,"media_width_mm":12,"media_type":kind,"error_1":0,"error_2":0,
        "state_type":0,"phase_type":0,"extended_error":0,"country_code":48,"battery_level":4,
        "media_width_code":12,"media_length_mm":0,"mode":0,"phase_number":0,"notification_number":0,
        "tape_color":color,"text_color":8,"raw_status_hex":"synthetic-frame"})
}
fn template_capabilities() -> Value {
    json!({"source":"brother_web","model_name":"PT-P950NW","device_status":"READY",
        "command_mode":"P-touch Template","width_mm":12.0,"media_type":null,
        "native_print_allowed":false,"can_switch_mode_for_print":true})
}
fn png(width: u32, height: u32, gray: u8) -> Vec<u8> {
    let mut image = GrayImage::from_pixel(width, height, Luma([255]));
    image.put_pixel(0, 0, Luma([gray]));
    let mut output = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(image)
        .write_to(&mut output, ImageFormat::Png)
        .unwrap();
    output.into_inner()
}
fn create_body(p: &Printer, pages: &[Vec<u8>], copies: u16, preview: &Value, key: &str) -> Value {
    json!({"printer_id":p.id,"name":"Native workflow fixture",
        "pages_base64":pages.iter().map(|p|STANDARD.encode(p)).collect::<Vec<_>>(),"copies":copies,
        "settings":preview["effective_settings"],"media_signature":preview["media_signature"],"target_fingerprint":preview["target_fingerprint"],"idempotency_key":key})
}

#[tokio::test]
async fn multi_copy_pool_preview_uses_auto_distribute_instead_of_static_split() {
    let s = Server::start().await;
    let a = s.printer("tcp://127.0.0.1:19100", capabilities(1, 1)).await;
    let b = s.printer("tcp://127.0.0.1:19101", capabilities(1, 1)).await;
    let pages = vec![png(57, 150, 0)];
    let preview = s.preview(&b, &pages, 1, None).await;
    let load = create_body(&b, &pages, 1, &preview, "one-queued-on-peer");
    assert_eq!(
        s.call(Method::POST, "/api/jobs/native", Some(&load))
            .await
            .0,
        StatusCode::CREATED
    );
    let input = json!({"printer_id":a.id,"candidate_printer_ids":[b.id],"copies":101,
        "pages_base64":[STANDARD.encode(&pages[0]), STANDARD.encode(png(58,150,0))],"split":true});
    let (code, body) = s
        .call(Method::POST, "/api/print/preview", Some(&input))
        .await;
    assert_eq!(code, StatusCode::OK, "{body}");
    assert_eq!(body["auto_distribute"], true);
    assert!(body.get("split_plan").is_none());
    assert!(body.get("split").is_none());
    assert_eq!(s.count(), 1);
}

#[tokio::test]
async fn split_replay_retains_original_request_key_and_job_ids_after_recovery() {
    let s = Server::start().await;
    let a = s.printer("tcp://127.0.0.1:19100", capabilities(1, 1)).await;
    let b = s.printer("tcp://127.0.0.1:19101", capabilities(1, 1)).await;
    let pages = vec![png(57, 150, 0)];
    let input = json!({"printer_id":a.id,"pages_base64":[STANDARD.encode(&pages[0])],
        "copies":2,"candidate_printer_ids":[b.id],"split":true});
    let (code, preview) = s
        .call(Method::POST, "/api/print/preview", Some(&input))
        .await;
    assert_eq!(code, StatusCode::OK);
    let fixed = create_body(&a, &pages, 2, &preview, "split-replay-key");
    let mut split = fixed.clone();
    split["dispatch_mode"] = json!("pool");
    split["candidate_targets"] = preview["scheduling"]["targets"].clone();
    split["split"] = json!(true);
    let path = "/api/jobs/native";
    let (code, created) = s.call(Method::POST, path, Some(&split)).await;
    assert_eq!(code, StatusCode::CREATED);
    let ids = |response: &Value| {
        response["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|j| j["id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let original = ids(&created);
    assert_eq!(original.len(), 2);
    assert_eq!(
        s.call(Method::POST, path, Some(&fixed)).await.0,
        StatusCode::CONFLICT
    );

    let id = &original[0];
    s.state
        .store
        .transition(id, &["queued"], "failed", None, "待处理", "test")
        .unwrap()
        .unwrap();
    let retry =
        json!({"action":"retry","resume_from_page":1,"idempotency_key":"split-recovery-key"});
    assert_eq!(
        s.call(
            Method::POST,
            &format!("/api/jobs/{id}/recover"),
            Some(&retry)
        )
        .await
        .0,
        StatusCode::CREATED
    );
    let (code, replay) = s.call(Method::POST, path, Some(&split)).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(ids(&replay), original);
    assert_eq!(replay["batch"]["segments"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn pool_preview_submission_and_ordering_share_frozen_contract_without_network() {
    let s = Server::start().await;
    let a = s.printer("tcp://127.0.0.1:19100", capabilities(1, 1)).await;
    let b = s.printer("tcp://127.0.0.1:19101", capabilities(1, 1)).await;
    let incompatible = s.printer("tcp://127.0.0.1:19102", capabilities(1, 6)).await;
    let pages = vec![png(57, 150, 0)];
    let preview_input = json!({"printer_id":a.id,"pages_base64":[STANDARD.encode(&pages[0])],"copies":1,"candidate_printer_ids":[b.id,incompatible.id],"priority":70});
    let (code, preview) = s
        .call(Method::POST, "/api/print/preview", Some(&preview_input))
        .await;
    assert_eq!(code, StatusCode::OK, "{preview}");
    assert_eq!(preview["dispatch_mode"], "pool");
    let candidates = preview["scheduling"]["candidates"].as_array().unwrap();
    assert_eq!(candidates.len(), 3);
    assert_eq!(
        candidates
            .iter()
            .find(|c| c["printer_id"] == incompatible.id)
            .unwrap()["eligible"],
        false
    );
    assert_eq!(
        preview["scheduling"]["targets"].as_array().unwrap().len(),
        2
    );
    let mut body = create_body(&a, &pages, 1, &preview, "pool-native-wiring-001");
    body["dispatch_mode"] = json!("pool");
    body["candidate_targets"] = preview["scheduling"]["targets"].clone();
    body["priority"] = json!(70);
    let (code, first) = s.call(Method::POST, "/api/jobs/native", Some(&body)).await;
    assert_eq!(code, StatusCode::CREATED, "{first}");
    assert_eq!(first["job"]["priority"], 70);
    assert!(first["job"]["native"]["assignment"]["reason"].is_string());
    body["idempotency_key"] = json!("pool-native-wiring-002");
    let (code, second) = s.call(Method::POST, "/api/jobs/native", Some(&body)).await;
    assert_eq!(code, StatusCode::CREATED, "{second}");
    assert_ne!(first["job"]["printer_id"], second["job"]["printer_id"]);
    let (code, queue) = s.call(Method::GET, "/api/queue", None).await;
    assert_eq!(code, StatusCode::OK, "{queue}");
    assert_eq!(queue["items"][0]["id"], first["job"]["id"]);
    let move_body = json!({"priority":70,"before_job_id":first["job"]["id"],"expected_revision":queue["revision"]});
    let path = format!("/api/jobs/{}/queue", second["job"]["id"].as_str().unwrap());
    assert_eq!(
        s.call(Method::PUT, &path, Some(&move_body)).await.0,
        StatusCode::OK
    );
    assert_eq!(
        s.call(Method::PUT, &path, Some(&move_body)).await.0,
        StatusCode::CONFLICT
    );
    let (_, queue) = s.call(Method::GET, "/api/queue", None).await;
    assert_eq!(queue["items"][0]["id"], second["job"]["id"]);
    // Replaying a submitted pool request remains the same job even after a media change.
    s.set_capability(&a, capabilities(21, 1));
    let (code, replay) = s.call(Method::POST, "/api/jobs/native", Some(&body)).await;
    assert_eq!(code, StatusCode::OK, "{replay}");
    assert_eq!(replay["job"]["id"], second["job"]["id"]);
    body["idempotency_key"] = json!("pool-native-wiring-003");
    assert_eq!(
        s.call(Method::POST, "/api/jobs/native", Some(&body))
            .await
            .0,
        StatusCode::CONFLICT
    );
    assert_eq!(s.count(), 2);
}

#[tokio::test]
async fn empty_pool_is_diagnostic_only_and_cannot_fall_back_to_fixed_target() {
    let s = Server::start().await;
    let a = s.printer("tcp://127.0.0.1:19100", capabilities(1, 1)).await;
    let b = s.printer("tcp://127.0.0.1:19101", capabilities(1, 1)).await;
    for p in [&a, &b] {
        let mut input = p.config.clone();
        input.enabled = false;
        s.state.store.replace_printer(&p.id, input).unwrap();
    }
    let pages = vec![png(57, 150, 0)];
    let input = json!({"printer_id":a.id,"pages_base64":[STANDARD.encode(&pages[0])],"candidate_printer_ids":[b.id]});
    let (code, preview) = s
        .call(Method::POST, "/api/print/preview", Some(&input))
        .await;
    assert_eq!(code, StatusCode::OK, "{preview}");
    assert!(preview["scheduling"]["selected_printer_id"].is_null());
    assert_eq!(preview["scheduling"]["targets"], json!([]));
    let mut body = create_body(&a, &pages, 1, &preview, "empty-pool-not-fixed-001");
    body["dispatch_mode"] = json!("pool");
    body["candidate_targets"] = json!([]);
    assert_eq!(
        s.call(Method::POST, "/api/jobs/native", Some(&body))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(s.count(), 0);
}
fn frame(kind: u8, media: u8, color: u8) -> [u8; 32] {
    let mut f = [0u8; 32];
    f[..6].copy_from_slice(&[0x80, 0x20, 0x42, 0x30, 0x70, 0x30]);
    f[6] = 4;
    f[10] = 12;
    f[11] = media;
    f[18] = kind;
    f[24] = color;
    f[25] = 8;
    f
}

#[tokio::test]
async fn configuration_reports_special_media_repairs_without_mutating_or_printing() {
    let s = Server::start().await;
    let p = s.printer("tcp://127.0.0.1:9100", capabilities(21, 1)).await;
    let path = format!("/api/printers/{}/print-configuration", p.id);
    let before = serde_json::to_value(&p).unwrap();
    let request = json!({"source":"current","settings":{"mode":"fast","cut_mode":"each_label","half_cut":true,"chain_print":true,"expected_media_type":21},"content":{"bitmap_images":0}});
    let response = s
        .client
        .post(format!("{}{path}", s.base))
        .header("content-type", "application/json")
        .body(serde_json::to_vec(&request).unwrap())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let (status, proposal) = s.call(Method::POST, &path, Some(&request)).await;
    assert_eq!(status, StatusCode::OK, "{proposal}");
    assert_eq!(proposal["apply_allowed"], true);
    assert_eq!(proposal["proposed_settings"]["cut_mode"], "none");
    assert_eq!(proposal["proposed_settings"]["half_cut"], false);
    assert_eq!(proposal["proposed_settings"]["chain_print"], false);
    assert_eq!(proposal["proposed_settings"]["mode"], "standard");
    assert!(!proposal["changes"].as_array().unwrap().is_empty());
    assert_eq!(s.count(), 0);
    assert_eq!(
        serde_json::to_value(s.state.store.printer(&p.id).unwrap().unwrap()).unwrap(),
        before
    );
    let invalid = json!({"source":"current","settings":{},"content":{"bitmap_images":201}});
    assert_eq!(
        s.call(Method::POST, &path, Some(&invalid)).await.0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn preferences_only_follow_confirmed_completion_and_are_revalidated_for_new_media() {
    let s = Server::start().await;
    let p = s.printer("tcp://127.0.0.1:9100", capabilities(1, 1)).await;
    let pages = vec![png(57, 150, 0)];
    let preview = s.preview(&p, &pages, 1, None).await;
    let request = create_body(&p, &pages, 1, &preview, "preference-native-001");
    let (_, created) = s
        .call(Method::POST, "/api/jobs/native", Some(&request))
        .await;
    let id = created["job"]["id"].as_str().unwrap();
    assert!(s.state.store.print_preference(&p).unwrap().is_none());
    s.state
        .store
        .transition(
            id,
            &["queued"],
            "needs_review",
            None,
            "synthetic unknown",
            "test.unknown",
        )
        .unwrap()
        .unwrap();
    assert!(s.state.store.print_preference(&p).unwrap().is_none());
    s.state
        .store
        .transition(
            id,
            &["needs_review"],
            "completed",
            None,
            "synthetic manual confirmation",
            "test.confirmed",
        )
        .unwrap()
        .unwrap();
    let (saved, _) = s.state.store.print_preference(&p).unwrap().unwrap();
    assert_eq!(
        serde_json::to_value(saved.settings).unwrap(),
        preview["effective_settings"]
    );
    let cap_path = format!("/api/printers/{}/print-capabilities", p.id);
    let (_, cap) = s.call(Method::GET, &cap_path, None).await;
    assert_eq!(cap["last_used_settings"], preview["effective_settings"]);
    assert!(cap["last_used_at"].as_i64().is_some());
    s.set_capability(&p, capabilities(21, 1));
    let path = format!("/api/printers/{}/print-configuration", p.id);
    let request = json!({"source":"last_used","settings":preview["effective_settings"]});
    let (status, proposal) = s.call(Method::POST, &path, Some(&request)).await;
    assert_eq!(status, StatusCode::OK, "{proposal}");
    assert_eq!(proposal["proposed_settings"]["expected_media_type"], 21);
    assert_eq!(proposal["proposed_settings"]["cut_mode"], "none");
    assert_eq!(
        proposal["proposed_settings"]["acknowledge_media_recommendations"],
        false
    );
    assert_eq!(s.count(), 1);
}

#[tokio::test]
async fn preview_freezes_anisotropic_pixels_mirror_order_settings_and_original_payload() {
    let s = Server::start().await;
    let p = s.printer("tcp://127.0.0.1:9100", capabilities(1, 1)).await;
    let path = format!("/api/printers/{}/print-capabilities", p.id);
    assert_eq!(
        s.client
            .get(format!("{}{path}", s.base))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let (status, cap) = s.call(Method::GET, &path, None).await;
    assert_eq!(status, StatusCode::OK, "{cap}");
    let pages = vec![png(720, 150, 0), png(800, 150, 0)];
    let preview = s
        .preview(
            &p,
            &pages,
            2,
            Some(json!({"mode":"high_resolution","margin_mm":1.3,
        "mirror":true,"reverse_order":true,"collate":false,"cut_mode":"every_n","cut_every_n":3})),
        )
        .await;
    assert_eq!(preview["profile"]["feed_dpi"], 720);
    assert_eq!(preview["profile"]["head_dpi"], 360);
    assert_eq!(preview["output_order"], json!([1, 1, 0, 0]));
    assert_eq!(preview["cut_after"], json!([false, false, true, true]));
    for (index, width) in [720, 800].into_iter().enumerate() {
        let bytes = STANDARD
            .decode(
                preview["source_pages"][index]["png_base64"]
                    .as_str()
                    .unwrap(),
            )
            .unwrap();
        let mirrored = image::load_from_memory(&bytes).unwrap().into_luma8();
        assert_eq!(mirrored.dimensions(), (width, 150));
        assert_eq!(mirrored.get_pixel(width - 1, 0).0, [0]);
        assert_eq!(mirrored.get_pixel(0, 0).0, [255]);
    }
    let input = create_body(&p, &pages, 2, &preview, "freeze-native-job-001");
    let (status, created) = s.call(Method::POST, "/api/jobs/native", Some(&input)).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(s.count(), 1);
    let job = s
        .state
        .store
        .job(created["job"]["id"].as_str().unwrap())
        .unwrap()
        .unwrap();
    let native = job.native.as_ref().unwrap();
    assert_eq!(native.output_pages, 4);
    assert_eq!(native.source_pages, 2);
    assert_eq!(
        serde_json::to_value(&native.settings).unwrap(),
        preview["effective_settings"]
    );
    let payload = s.state.store.job_payload(&job.id).unwrap();
    let stored = native_payload::unpack(&payload).unwrap();
    assert_eq!(stored[0], pages[0]);
    assert_eq!(stored[1], pages[1]); // Hardware mirror must not be doubled.
    let (status, replayed) = s.call(Method::POST, "/api/jobs/native", Some(&input)).await;
    assert_eq!(status, StatusCode::OK, "{replayed}");
    assert_eq!(replayed["job"]["id"], created["job"]["id"]);
    assert_eq!(replayed["created"], false);
    assert_eq!(s.count(), 1);
    let mut conflicting = input;
    conflicting["name"] = json!("Different content");
    assert_eq!(
        s.call(Method::POST, "/api/jobs/native", Some(&conflicting))
            .await
            .0,
        StatusCode::CONFLICT
    );
    assert_eq!(s.count(), 1);
}

#[tokio::test]
async fn invalid_second_page_or_resource_limits_leave_no_partial_native_job() {
    let s = Server::start().await;
    let p = s.printer("tcp://127.0.0.1:9100", capabilities(1, 1)).await;
    let good = png(57, 150, 0);
    let preview = s.preview(&p, std::slice::from_ref(&good), 1, None).await;
    let cases = [
        (vec![good.clone(), png(57, 150, 127)], 1),
        (vec![good.clone(), png(57, 149, 0)], 1),
        (vec![good.clone(); 101], 1),
        (vec![good], 1001),
        (vec![png(1000, 150, 0)], 1000),
    ];
    for (i, (pages, copies)) in cases.into_iter().enumerate() {
        let body = create_body(
            &p,
            &pages,
            copies,
            &preview,
            &format!("invalid-native-job-{i}"),
        );
        let (status, value) = s.call(Method::POST, "/api/jobs/native", Some(&body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{value}");
        assert_eq!(s.count(), 0);
    }
}

#[tokio::test]
async fn missing_or_changed_media_signature_blocks_new_job_but_identical_replay_survives() {
    let s = Server::start().await;
    let p = s.printer("tcp://127.0.0.1:9100", capabilities(1, 1)).await;
    let pages = vec![png(57, 150, 0)];
    let preview = s.preview(&p, &pages, 1, None).await;
    let mut input = create_body(&p, &pages, 1, &preview, "media-native-job-001");
    input["media_signature"] = Value::Null;
    assert_eq!(
        s.call(Method::POST, "/api/jobs/native", Some(&input))
            .await
            .0,
        StatusCode::CONFLICT
    );
    assert_eq!(s.count(), 0);
    input["media_signature"] = preview["media_signature"].clone();
    let (status, created) = s.call(Method::POST, "/api/jobs/native", Some(&input)).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    s.set_capability(&p, capabilities(1, 6));
    let (status, replayed) = s.call(Method::POST, "/api/jobs/native", Some(&input)).await;
    assert_eq!(status, StatusCode::OK, "{replayed}");
    assert_eq!(replayed["job"]["id"], created["job"]["id"]);
    input["idempotency_key"] = json!("media-native-job-002");
    assert_eq!(
        s.call(Method::POST, "/api/jobs/native", Some(&input))
            .await
            .0,
        StatusCode::CONFLICT
    );
    assert_eq!(s.count(), 1);
}

#[tokio::test]
async fn template_unknown_media_request_replays_after_cache_becomes_raster_without_rebinding() {
    let s = Server::start().await;
    let p = s
        .printer("tcp://127.0.0.1:9100", template_capabilities())
        .await;
    let pages = vec![png(57, 150, 0)];
    let preview = s.preview(&p, &pages, 1, None).await;
    assert!(preview["media_signature"].is_null());
    // Template transfer emits this page without a raster initialization prefix.
    assert_eq!(preview["encoded_bytes"], 33 + 57 * (70 + 3));
    assert!(preview["effective_settings"]["expected_media_type"].is_null());
    let input = create_body(&p, &pages, 1, &preview, "template-replay-job-001");
    let (status, created) = s.call(Method::POST, "/api/jobs/native", Some(&input)).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    for kind in [1, 0x17] {
        s.set_capability(&p, capabilities(kind, 1));
        let (status, replayed) = s.call(Method::POST, "/api/jobs/native", Some(&input)).await;
        assert_eq!(status, StatusCode::OK, "{replayed}");
        assert_eq!(replayed["job"]["id"], created["job"]["id"]);
        assert!(replayed["job"]["native"]["settings"]["expected_media_type"].is_null());
    }
    assert_eq!(s.count(), 1);
}

#[tokio::test]
async fn native_preview_and_enqueue_share_the_cpu_concurrency_gate() {
    let s = Server::start().await;
    let p = s.printer("tcp://127.0.0.1:9100", capabilities(1, 1)).await;
    let pages = vec![png(57, 150, 0)];
    let preview = s.preview(&p, &pages, 1, None).await;
    let held = s
        .state
        .processing
        .clone()
        .acquire_many_owned(2)
        .await
        .unwrap();
    let request = json!({"printer_id":p.id,"pages_base64":[STANDARD.encode(&pages[0])]});
    assert_eq!(
        s.call(Method::POST, "/api/print/preview", Some(&request))
            .await
            .0,
        StatusCode::TOO_MANY_REQUESTS
    );
    let input = create_body(&p, &pages, 1, &preview, "limited-native-job-001");
    assert_eq!(
        s.call(Method::POST, "/api/jobs/native", Some(&input))
            .await
            .0,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(s.count(), 0);
    drop(held);
    assert_eq!(
        s.call(Method::POST, "/api/print/preview", Some(&request))
            .await
            .0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn advanced_ribbon_job_reaches_loopback_printer_with_one_multipage_no_cut_session() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("tcp://{}", listener.local_addr().unwrap());
    let s = Server::start().await;
    let p = s.printer(&endpoint, capabilities(21, 1)).await;
    let pages = vec![png(57, 150, 0), png(61, 150, 0)];
    let preview = s.preview(&p, &pages, 2, None).await;
    assert_eq!(preview["effective_settings"]["special_tape_no_cut"], true);
    let body = create_body(&p, &pages, 2, &preview, "ribbon-wire-job-001");
    let (status, created) = s.call(Method::POST, "/api/jobs/native", Some(&body)).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let device = tokio::spawn(async move {
        let (mut probe, _) = listener.accept().await.unwrap();
        let mut query = [0u8; 3];
        probe.read_exact(&mut query).await.unwrap();
        assert_eq!(query, [0x1b, 0x69, 0x53]);
        probe.write_all(&frame(0, 21, 1)).await.unwrap();
        drop(probe);
        let (mut print, _) = listener.accept().await.unwrap();
        print.read_exact(&mut query).await.unwrap();
        assert_eq!(query, [0x1b, 0x69, 0x53]);
        print.write_all(&frame(0, 21, 1)).await.unwrap();
        for (index, width) in [57, 57, 61, 61].into_iter().enumerate() {
            let mut data = vec![0u8; 33 + width * 73 + if index == 0 { 206 } else { 0 }];
            print.read_exact(&mut data).await.unwrap();
            let c = if index == 0 { &data[206..] } else { &data[..] };
            assert_eq!(&c[..3], &[0x1b, 0x69, 0x7a]);
            assert_eq!(c[11], [0, 1, 1, 2][index]);
            assert_eq!(c[16], 0);
            assert_eq!(c[20], 0);
            assert_eq!(c[24], 0x18);
            assert_eq!(
                u32::from_le_bytes(c[7..11].try_into().unwrap()),
                width as u32
            );
            assert_eq!(data.last(), Some(if index == 3 { &0x1a } else { &0x0c }));
            print.write_all(&frame(1, 21, 1)).await.unwrap();
        }
    });
    let (job, printer) = s.state.store.claim().unwrap().unwrap();
    timeout(
        Duration::from_secs(10),
        worker::execute(&s.state, &job, &printer),
    )
    .await
    .unwrap()
    .unwrap();
    timeout(Duration::from_secs(5), device)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        s.state.store.job(&job.id).unwrap().unwrap().status,
        "completed"
    );
    assert_eq!(s.count(), 1);
}

#[tokio::test]
async fn queued_material_signature_change_fails_before_any_print_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("tcp://{}", listener.local_addr().unwrap());
    let s = Server::start().await;
    let p = s.printer(&endpoint, capabilities(1, 1)).await;
    let pages = vec![png(57, 150, 0)];
    let preview = s.preview(&p, &pages, 1, None).await;
    let body = create_body(&p, &pages, 1, &preview, "changed-before-wire-001");
    assert_eq!(
        s.call(Method::POST, "/api/jobs/native", Some(&body))
            .await
            .0,
        StatusCode::CREATED
    );
    let device = tokio::spawn(async move {
        let (mut probe, _) = listener.accept().await.unwrap();
        let mut query = [0u8; 3];
        probe.read_exact(&mut query).await.unwrap();
        assert_eq!(query, [0x1b, 0x69, 0x53]);
        probe.write_all(&frame(0, 1, 6)).await.unwrap();
        drop(probe);
        assert!(
            timeout(Duration::from_millis(500), listener.accept())
                .await
                .is_err(),
            "changed material must not open a print connection"
        );
    });
    let (job, printer) = s.state.store.claim().unwrap().unwrap();
    timeout(
        Duration::from_secs(10),
        worker::execute(&s.state, &job, &printer),
    )
    .await
    .unwrap()
    .unwrap();
    timeout(Duration::from_secs(5), device)
        .await
        .unwrap()
        .unwrap();
    let result = s.state.store.job(&job.id).unwrap().unwrap();
    assert_eq!(result.status, "failed");
    assert!(result.detail.unwrap().contains("耗材"));
}
