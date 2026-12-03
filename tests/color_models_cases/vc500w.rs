//! Brother VC-500W full-color ZINK end-to-end integration tests:
//! discovery -> add -> probe -> capabilities -> preview -> print -> recovery -> roll mismatch.
use crate::color_models_sim::{
    VcSimState, add_printer, call, confirmed_pages, run_one_job, solid_rgb_png_b64,
    spawn_vc500w_sim, test_app,
};
use axum::http::{Method, StatusCode};
use label_printer_platform::{
    discovery::{self, Ports},
    models::{self, Proof},
};
use serde_json::json;
use std::{
    net::Ipv4Addr,
    sync::{Arc, Mutex},
};

#[tokio::test]
async fn vc500w_end_to_end_discovery_probe_preview_print_and_recovery() {
    let (state, router) = test_app();
    let tok = &state.config.token;

    // 1. Model table and consumables catalogue expose VC-500W + all 5 CZ rolls.
    let (st, models_val) = call(&router, tok, Method::GET, "/api/models", None).await;
    assert_eq!(st, StatusCode::OK);
    let vc_model = models_val
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["model"] == "VC-500W")
        .expect("VC-500W present in /api/models");
    assert_eq!(vc_model["adapter"], models::ADAPTER_BROTHER_VC500W);
    assert_eq!(vc_model["proof"], "official");
    assert_eq!(vc_model["native"], true);
    assert_eq!(vc_model["requires_local_agent"], false);
    assert_eq!(vc_model["color_capability"], "full_color_rgb24");
    assert_eq!(vc_model["copies_max"], 99);
    assert_eq!(
        models::identify("Brother VC-500W").unwrap().proof,
        Proof::Official
    );

    let (st, supplies_val) = call(&router, tok, Method::GET, "/api/supplies", None).await;
    assert_eq!(st, StatusCode::OK);
    let vc_sup = supplies_val["manufacturers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["adapter"] == models::ADAPTER_BROTHER_VC500W)
        .expect("brother_vc500w in /api/supplies");
    let cz_media = vc_sup["media"].as_array().unwrap();
    assert_eq!(cz_media.len(), 5);
    for code in ["CZ-1001", "CZ-1002", "CZ-1003", "CZ-1004", "CZ-1005"] {
        assert!(
            cz_media
                .iter()
                .any(|m| m["code"] == code && m["kind"] == "tape"),
            "missing {code}"
        );
    }

    // 2. Start loopback VC-500W simulator with 50 mm CZ-1005 roll and test TCP /config.xml discovery.
    let sim_state = Arc::new(Mutex::new(VcSimState::default()));
    let (endpoint, port, _sim_task) = spawn_vc500w_sim(Arc::clone(&sim_state)).await;

    let discovered = discovery::scan(
        vec![Ipv4Addr::LOCALHOST],
        Ports {
            snmp: 1,
            raw: port,
            ipp: 1,
        },
        &state.ipp,
    )
    .await;
    assert!(
        discovered
            .iter()
            .any(|f| f.adapter == Some("brother_vc500w") && f.model == "VC-500W"),
        "VC-500W not discovered: {discovered:?}"
    );

    // 3. Register VC-500W and probe.
    let (st, created) = add_printer(
        &router,
        tok,
        models::ADAPTER_BROTHER_VC500W,
        "VC-500W",
        &endpoint,
        json!(50),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{created}");
    let pid = created["id"].as_str().unwrap().to_owned();

    let (st, probed) = call(
        &router,
        tok,
        Method::POST,
        &format!("/api/printers/{pid}/probe"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{probed}");
    assert_eq!(probed["status"], "ready");
    assert_eq!(
        probed["capabilities"]["loaded_roll"]["part_number"],
        "CZ-1005"
    );
    assert_eq!(probed["capabilities"]["remain_inches"], 10.5);
    assert_eq!(probed["capabilities"]["low_media_warning"], false);

    // /api/printers and /print-capabilities expose full_color_rgb24 + official limits.
    let (_, printers) = call(&router, tok, Method::GET, "/api/printers", None).await;
    let p_row = printers
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == pid)
        .unwrap();
    assert_eq!(p_row["color_capability"], "full_color_rgb24");

    let (st, caps) = call(
        &router,
        tok,
        Method::GET,
        &format!("/api/printers/{pid}/print-capabilities"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{caps}");
    assert_eq!(caps["color_capability"], "full_color_rgb24");
    assert_eq!(caps["dynamic_geometry"], true);
    assert_eq!(caps["copies"]["max"], 99);
    assert_eq!(caps["limits"]["max_source_bytes"], 40 * 1024 * 1024);
    assert_eq!(caps["fields"]["brightness"]["min"], -3);
    assert_eq!(caps["fields"]["brightness"]["max"], 3);
    assert_eq!(caps["fields"]["color_balance"]["min"], -3);
    assert_eq!(caps["fields"]["color_balance"]["max"], 3);
    assert_eq!(caps["fields"]["half_cut"]["supported"], true);
    assert_eq!(caps["fields"]["density"]["supported"], false);
    assert_eq!(caps["fields"]["mirror"]["supported"], false);
    assert_eq!(caps["fields"]["reverse_order"]["supported"], false);
    assert_eq!(caps["fields"]["two_color"]["supported"], false);

    // 4. Reject unsupported options & print pool explicitly.
    // 1071 x 640 = 85 mm x 50 mm pre-bled color-editor canvas (CZ-1005 min length is 50 mm).
    let img_50mm = solid_rgb_png_b64(1071, 640, [40, 120, 220]);
    for (desc, bad_settings, copies) in [
        (
            "density",
            json!({"mode":"vivid","cut_mode":"each_label","density":1}),
            1u16,
        ),
        (
            "mirror",
            json!({"mode":"vivid","cut_mode":"each_label","mirror":true}),
            1,
        ),
        (
            "reverse",
            json!({"mode":"vivid","cut_mode":"each_label","reverse_order":true}),
            1,
        ),
        (
            "two_color",
            json!({"mode":"vivid","cut_mode":"each_label","two_color":true}),
            1,
        ),
        ("cut_none", json!({"mode":"vivid","cut_mode":"none"}), 1),
        (
            "copies_100",
            json!({"mode":"vivid","cut_mode":"each_label"}),
            100,
        ),
        (
            "brightness_4",
            json!({"mode":"vivid","cut_mode":"each_label","brightness":4}),
            1,
        ),
        (
            "balance_4",
            json!({"mode":"vivid","cut_mode":"each_label","color_balance":[4,0,0]}),
            1,
        ),
    ] {
        let (st, err) = call(
            &router,
            tok,
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": pid,
                "pages_base64": [&img_50mm],
                "copies": copies,
                "settings": bad_settings,
            })),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{desc} should fail: {err}");
    }

    let (st, p2) = add_printer(
        &router,
        tok,
        models::ADAPTER_BROTHER_VC500W,
        "VC-500W",
        "tcp://127.0.0.1:19199",
        json!(50),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let (st, pool_err) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(json!({
            "printer_id": pid,
            "pages_base64": [&img_50mm],
            "copies": 1,
            "settings": {"mode":"vivid","cut_mode":"each_label"},
            "candidate_printer_ids": [p2["id"]],
        })),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::BAD_REQUEST,
        "pool should be rejected: {pool_err}"
    );

    // 5. Preview + enqueue + print 2 copies (vivid, brightness=2, color_balance=[1,-1,2], full cut).
    let (st, prev) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(json!({
            "printer_id": pid,
            "pages_base64": [&img_50mm],
            "copies": 2,
            "settings": {
                "mode": "vivid",
                "cut_mode": "each_label",
                "half_cut": false,
                "brightness": 2,
                "color_balance": [1, -1, 2],
            }
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{prev}");
    assert_eq!(prev["cut_after"], json!([false, true]));
    assert_eq!(prev["half_cut_after"], json!([true, false]));

    let (st, enq) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs/native",
        Some(json!({
            "printer_id": pid,
            "name": "VC-500W 全彩测试",
            "pages_base64": [&img_50mm],
            "copies": 2,
            "settings": prev["effective_settings"],
            "media_signature": prev["media_signature"],
            "target_fingerprint": prev["target_fingerprint"],
            "idempotency_key": "vc500w-e2e-full-001",
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{enq}");
    let job_id = enq["job"]["id"].as_str().unwrap().to_owned();

    run_one_job(&state).await;
    let job = state.store.job(&job_id).unwrap().unwrap();
    assert_eq!(job.status, "completed", "detail: {:?}", job.detail);
    {
        let guard = sim_state.lock().unwrap();
        assert_eq!(guard.recorded_prints.len(), 2);
        assert!(guard.recorded_prints[0].xml.contains("<mode>vivid</mode>"));
        assert!(
            guard.recorded_prints[0]
                .xml
                .contains("<cutmode>half</cutmode>")
        );
        assert!(
            guard.recorded_prints[0]
                .xml
                .contains("<brightness>0.33</brightness>")
        );
        assert!(
            guard.recorded_prints[0]
                .xml
                .contains("<color_balance_red>0.17</color_balance_red>")
        );
        assert!(
            guard.recorded_prints[0]
                .xml
                .contains("<color_balance_green>-0.17</color_balance_green>")
        );
        assert!(
            guard.recorded_prints[0]
                .xml
                .contains("<color_balance_blue>0.33</color_balance_blue>")
        );
        assert!(
            guard.recorded_prints[0]
                .xml
                .contains("<dataformat>rawrgb</dataformat>")
        );
        assert!(
            guard.recorded_prints[1]
                .xml
                .contains("<cutmode>full</cutmode>")
        );
        assert_eq!(guard.recorded_prints[0].rgb.len(), 640 * 1060 * 3);
        assert_eq!(&guard.recorded_prints[0].rgb[..3], &[40, 120, 220]);
    }

    // 6. Standard mode (`<mode>color</mode>`) + half cut + low remain soft warning (non-blocking).
    {
        let mut guard = sim_state.lock().unwrap();
        guard.remain = 0.5;
        guard.recorded_prints.clear();
    }
    let (st, _) = call(
        &router,
        tok,
        Method::POST,
        &format!("/api/printers/{pid}/probe"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (st, prev_std) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(json!({
            "printer_id": pid,
            "pages_base64": [&img_50mm],
            "copies": 1,
            "settings": {"mode":"standard","cut_mode":"each_label","half_cut":true},
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{prev_std}");
    assert!(
        prev_std["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("余量")),
        "low remain warning missing: {prev_std}"
    );
    let (st, enq_std) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs/native",
        Some(json!({
            "printer_id": pid,
            "name": "VC-500W 标准半切",
            "pages_base64": [&img_50mm],
            "copies": 1,
            "settings": prev_std["effective_settings"],
            "media_signature": prev_std["media_signature"],
            "target_fingerprint": prev_std["target_fingerprint"],
            "idempotency_key": "vc500w-e2e-std-002",
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{enq_std}");
    run_one_job(&state).await;
    let std_job = state
        .store
        .job(enq_std["job"]["id"].as_str().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(std_job.status, "completed");
    {
        let guard = sim_state.lock().unwrap();
        assert_eq!(guard.recorded_prints.len(), 1);
        assert!(guard.recorded_prints[0].xml.contains("<mode>color</mode>"));
        assert!(
            guard.recorded_prints[0]
                .xml
                .contains("<cutmode>half</cutmode>")
        );
    }

    // 7. Mid-write disconnect transitions to needs_review (never auto-resends) + same-device resume.
    {
        let mut guard = sim_state.lock().unwrap();
        guard.remain = 10.0;
        guard.print_count = 0;
        guard.drop_on_print_index = Some(2);
        guard.recorded_prints.clear();
    }
    let (st, prev_rec) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(json!({
            "printer_id": pid,
            "pages_base64": [&img_50mm],
            "copies": 2,
            "settings": {"mode":"vivid","cut_mode":"each_label","half_cut":false},
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{prev_rec}");
    let (st, enq_rec) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs/native",
        Some(json!({
            "printer_id": pid,
            "name": "VC-500W 断点续打",
            "pages_base64": [&img_50mm],
            "copies": 2,
            "settings": prev_rec["effective_settings"],
            "media_signature": prev_rec["media_signature"],
            "target_fingerprint": prev_rec["target_fingerprint"],
            "idempotency_key": "vc500w-e2e-rec-003",
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{enq_rec}");
    let rec_id = enq_rec["job"]["id"].as_str().unwrap().to_owned();
    run_one_job(&state).await;
    let unc = state.store.job(&rec_id).unwrap().unwrap();
    assert_eq!(unc.status, "needs_review", "expected needs_review: {unc:?}");
    assert_eq!(confirmed_pages(&unc), Some(1));

    {
        let mut guard = sim_state.lock().unwrap();
        guard.drop_on_print_index = None;
        guard.recorded_prints.clear();
    }
    let (st, _) = call(
        &router,
        tok,
        Method::POST,
        &format!("/api/printers/{pid}/probe"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (st, resumed) = call(
        &router,
        tok,
        Method::POST,
        &format!("/api/jobs/{rec_id}/recover"),
        Some(json!({
            "action": "retry",
            "resume_from_page": 2,
            "confirmed_pages": 1,
            "idempotency_key": "vc500w-e2e-rec-retry-001",
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "resume failed: {resumed}");
    let resumed_id = resumed["continuation_job"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    run_one_job(&state).await;
    let done = state.store.job(&resumed_id).unwrap().unwrap();
    assert_eq!(done.status, "completed", "detail: {:?}", done.detail);
    assert_eq!(sim_state.lock().unwrap().recorded_prints.len(), 1);

    // 8. Roll change after preview fails cleanly before sending any <print>.
    sim_state.lock().unwrap().cassette_type = "3/8".into();
    sim_state.lock().unwrap().recorded_prints.clear();
    let (st, enq_mismatch) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs/native",
        Some(json!({
            "printer_id": pid,
            "name": "VC-500W 错卷拦截",
            "pages_base64": [&img_50mm],
            "copies": 1,
            "settings": prev_rec["effective_settings"],
            "media_signature": prev_rec["media_signature"],
            "target_fingerprint": prev_rec["target_fingerprint"],
            "idempotency_key": "vc500w-e2e-mismatch-004",
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{enq_mismatch}");
    let mismatch_id = enq_mismatch["job"]["id"].as_str().unwrap().to_owned();
    run_one_job(&state).await;
    let failed = state.store.job(&mismatch_id).unwrap().unwrap();
    assert_eq!(
        failed.status, "failed",
        "roll mismatch should fail cleanly: {failed:?}"
    );
    assert_eq!(sim_state.lock().unwrap().recorded_prints.len(), 0);
}
