//! Integration tests for Brother next-generation QL2 (`brother_ql2`) covering model/supply
//! catalogues, option validation, closed-option rejection, exact QL2 die-cut pixel locking,
//! reserved bi-color backend hook, and loopback TCP E2E print, media mismatch, fault recovery,
//! auto Mode9/TIFF compression selection, and cancellation flows.
mod brother_ql2_sim;

use axum::http::{Method, StatusCode};
use brother_ql2_sim::{
    Ql2SimState, add_printer, call, confirmed_pages, mock_printer, native_job_body, png_b64,
    preview_body, preview_req, probe_printer, run_one_job, spawn_ql2_sim, test_app,
};
use label_printer_platform::{
    models::{self, Proof},
    print_profiles,
    print_settings::{CutMode, PrintMode, PrintSettings},
    protocol::brother_ql2::{self, Ql2Compression},
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[tokio::test]
async fn ql2_catalog_supplies_and_device_creation_contracts() {
    let (state, router) = test_app();
    let tok = &state.config.token;

    let (st, models_json) = call(&router, tok, Method::GET, "/api/models", None).await;
    assert_eq!(st, StatusCode::OK);
    let rows = models_json.as_array().unwrap();
    let ql2: Vec<&Value> = rows
        .iter()
        .filter(|m| m["adapter"] == models::ADAPTER_BROTHER_QL2)
        .collect();
    assert_eq!(ql2.len(), 6);
    assert_eq!(
        ql2.iter()
            .filter(|m| m["requires_local_agent"] == false)
            .count(),
        3
    );
    assert_eq!(
        ql2.iter()
            .filter(|m| m["requires_local_agent"] == true)
            .count(),
        3
    );
    for m in &ql2 {
        assert_eq!(m["proof"], "official");
        assert_eq!(m["native"], true);
        assert_eq!(m["protocol_family"], "ql2-bson");
        assert_eq!(m["media_model"], "ql2_roll");
    }
    for promoted in ["QL-2140NW", "QL-2150NWB", "QL-4150NWB"] {
        let hits: Vec<&Value> = rows.iter().filter(|m| m["model"] == promoted).collect();
        assert_eq!(hits.len(), 1, "{promoted} duplicated");
        assert_eq!(hits[0]["native"], true);
        let id_hit = models::identify(&format!("Brother {promoted}")).expect(promoted);
        assert_eq!(id_hit.proof, Proof::Official);
    }

    let (st, sup) = call(&router, tok, Method::GET, "/api/supplies", None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(
        sup["manufacturers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["adapter"] == "brother_ql2")
    );

    for (idx, model) in ["QL-2140NW", "QL-2150NWB", "QL-4150NWB"].iter().enumerate() {
        let endpoint = format!("tcp://127.0.0.1:{}", 19200 + idx);
        let (st, v) = add_printer(&router, tok, "brother_ql2", model, &endpoint, json!(62)).await;
        assert_eq!(st, StatusCode::CREATED, "{model}: {v}");
    }
    for usb_only in ["QL-2010", "QL-2110", "QL-4110"] {
        let (st, err) = add_printer(
            &router,
            tok,
            "brother_ql2",
            usb_only,
            "tcp://127.0.0.1:19210",
            json!(62),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{usb_only}: {err}");
    }
}

#[tokio::test]
async fn ql2_capabilities_closed_options_die_cut_locking_and_two_color_hook() {
    let (state, router) = test_app();
    let tok = &state.config.token;
    let (_, v2150) = add_printer(
        &router,
        tok,
        "brother_ql2",
        "QL-2150NWB",
        "tcp://127.0.0.1:19221",
        json!(62),
    )
    .await;
    let (_, v4150) = add_printer(
        &router,
        tok,
        "brother_ql2",
        "QL-4150NWB",
        "tcp://127.0.0.1:19222",
        json!(104),
    )
    .await;
    let id2150 = v2150["id"].as_str().unwrap();
    let id4150 = v4150["id"].as_str().unwrap();

    let cap_url = |id: &str| format!("/api/printers/{id}/print-capabilities");
    let (st, cap2150) = call(&router, tok, Method::GET, &cap_url(id2150), None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(
        cap2150["fields"]["mode"]["values"]
            .as_array()
            .unwrap()
            .contains(&json!("high_resolution"))
    );
    assert_eq!(cap2150["fields"]["density"]["min"], -5);
    assert_eq!(cap2150["fields"]["density"]["max"], 5);
    assert_eq!(cap2150["fields"]["custom_record"]["max_bytes"], 64);
    assert_eq!(cap2150["fields"]["two_color"]["supported"], false);
    assert_eq!(cap2150["fields"]["half_cut"]["supported"], false);
    assert_eq!(cap2150["fields"]["chain_print"]["supported"], false);
    assert_eq!(cap2150["fields"]["drop_stop"]["supported"], false);

    let (st, cap4150) = call(&router, tok, Method::GET, &cap_url(id4150), None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(
        !cap4150["fields"]["mode"]["values"]
            .as_array()
            .unwrap()
            .contains(&json!("high_resolution"))
    );
    assert_eq!(cap4150["ql2_hardware"]["head_pins"], 1280);

    let p2010 = mock_printer("QL-2010", Some(62));
    let cap2010 = print_profiles::capabilities(&p2010).unwrap();
    assert_eq!(cap2010["fields"]["cut_mode"]["supported"], false);
    assert_eq!(cap2010["fields"]["cut_mode"]["values"], json!(["none"]));
    assert_eq!(cap2010["fields"]["cut_at_end"]["supported"], false);
    assert!(
        !cap2010["fields"]["mode"]["values"]
            .as_array()
            .unwrap()
            .contains(&json!("high_resolution"))
    );
    let m2010_codes: Vec<&str> = cap2010["fields"]["media_code"]["values"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["code"].as_str())
        .collect();
    assert!(!m2010_codes.contains(&"54"));
    assert!(!m2010_codes.contains(&"12dia"));
    assert!(!m2010_codes.contains(&"57x26pricetag"));
    assert!(m2010_codes.contains(&"30x18glasses"));

    for bad_2010 in [
        PrintSettings {
            cut_mode: CutMode::EachLabel,
            ..PrintSettings::default()
        },
        PrintSettings {
            cut_mode: CutMode::None,
            cut_at_end: Some(true),
            ..PrintSettings::default()
        },
        PrintSettings {
            mode: PrintMode::HighResolution,
            cut_mode: CutMode::None,
            ..PrintSettings::default()
        },
        PrintSettings {
            cut_mode: CutMode::None,
            media_code: Some("54".into()),
            ..PrintSettings::default()
        },
    ] {
        assert!(print_profiles::ql2_options(&bad_2010, &p2010).is_err());
    }

    let (img697, img696, img2990_ql2, img2990_old, img1200, img1201) = (
        png_b64(300, 697),
        png_b64(300, 696),
        png_b64(993, 307),
        png_b64(991, 306),
        png_b64(300, 1200),
        png_b64(300, 1201),
    );
    let over64 = "a".repeat(65);
    let bad_cases: Vec<(&str, Value)> = vec![
        (
            "legacy 62 height 696",
            preview_body(
                id2150,
                &img696,
                1,
                json!({"mode": "standard", "media_code": "62"}),
            ),
        ),
        (
            "legacy 29x90 991x306",
            preview_body(
                id2150,
                &img2990_old,
                1,
                json!({"mode": "standard", "media_code": "29x90"}),
            ),
        ),
        (
            "103.6 height 1201",
            preview_body(
                id4150,
                &img1201,
                1,
                json!({"mode": "standard", "media_code": "103.6"}),
            ),
        ),
        (
            "die-cut non-zero margin",
            preview_body(
                id2150,
                &img2990_ql2,
                1,
                json!({"mode": "standard", "media_code": "29x90", "margin_mm": 3.0}),
            ),
        ),
        (
            "two_color closed",
            preview_body(
                id2150,
                &img697,
                1,
                json!({"mode": "standard", "media_code": "62", "two_color": true}),
            ),
        ),
        (
            "bicolor_dither closed",
            preview_body(
                id2150,
                &img697,
                1,
                json!({"mode": "standard", "media_code": "62", "bicolor_dither": true}),
            ),
        ),
        (
            "half_cut closed",
            preview_body(
                id2150,
                &img697,
                1,
                json!({"mode": "standard", "media_code": "62", "half_cut": true}),
            ),
        ),
        (
            "chain_print closed",
            preview_body(
                id2150,
                &img697,
                1,
                json!({"mode": "standard", "media_code": "62", "chain_print": true}),
            ),
        ),
        (
            "drop_stop closed",
            preview_body(
                id2150,
                &img697,
                1,
                json!({"mode": "standard", "media_code": "62", "drop_stop": true}),
            ),
        ),
        (
            "cut_first_group_n closed",
            preview_body(
                id2150,
                &img697,
                3,
                json!({"mode": "standard", "media_code": "62", "cut_mode": "every_n", "cut_every_n": 2, "cut_first_group_n": 1}),
            ),
        ),
        (
            "QL-4150NWB high_res closed",
            preview_body(
                id4150,
                &img1200,
                1,
                json!({"mode": "high_resolution", "media_code": "103.6"}),
            ),
        ),
        (
            "density > 5",
            preview_body(
                id2150,
                &img697,
                1,
                json!({"mode": "standard", "media_code": "62", "density": 6}),
            ),
        ),
        (
            "density < -5",
            preview_body(
                id2150,
                &img697,
                1,
                json!({"mode": "standard", "media_code": "62", "density": -6}),
            ),
        ),
        (
            "custom_record > 64B",
            preview_body(
                id2150,
                &img697,
                1,
                json!({"mode": "standard", "media_code": "62", "custom_record": over64}),
            ),
        ),
        (
            "custom_record control char",
            preview_body(
                id2150,
                &img697,
                1,
                json!({"mode": "standard", "media_code": "62", "custom_record": "a\nb"}),
            ),
        ),
        (
            "tiling on die-cut rejected",
            json!({"printer_id": id2150, "pages_base64": [img2990_ql2], "copies": 1, "tiled": true, "settings": {"mode": "standard", "media_code": "29x90"}}),
        ),
        (
            "print pool rejected",
            json!({"printer_id": id2150, "candidate_printer_ids": [id2150, id4150], "pages_base64": [img697], "copies": 2, "settings": {"mode": "standard", "media_code": "62"}}),
        ),
    ];
    for (label, body) in bad_cases {
        let (st, resp) = call(&router, tok, Method::POST, "/api/print/preview", Some(body)).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{label}: {resp}");
    }

    let (st, legacy_err) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs",
        Some(json!({"printer_id": id2150, "name": "legacy", "document_format": "image/png", "copies": 1, "payload_base64": img697, "idempotency_key": "ql2-legacy-0001"})),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{legacy_err}");

    // Bi-color options require a confirmed 62 mm black/red roll on QL-2110/2140NW/2150NWB,
    // use TIFF PackBits, and reject unprobed devices, QL-4150NWB, and die-cut labels.
    let mut p2150 = mock_printer("QL-2150NWB", Some(62));
    let mut p4150 = mock_printer("QL-4150NWB", Some(62));
    let base_62 = PrintSettings {
        mode: PrintMode::Standard,
        cut_mode: CutMode::EachLabel,
        media_code: Some("62".into()),
        two_color: Some(true),
        bicolor_dither: Some(true),
        ..PrintSettings::default()
    };
    assert!(print_profiles::ql2_options_with_two_color(&base_62, &p2150, true).is_err());
    let bicolor_cap = json!({
        "loaded_media": {
            "kind": "continuous",
            "matched_code": "62",
            "two_color_detected": true
        }
    });
    p2150.capabilities = bicolor_cap.clone();
    p4150.capabilities = bicolor_cap;
    let (media, opts) = print_profiles::ql2_options_with_two_color(&base_62, &p2150, true).unwrap();
    assert_eq!(media.code, "62");
    assert!(opts.two_color);
    assert_eq!(opts.compression, Ql2Compression::Tiff);
    assert_eq!(
        opts.bicolor_mode,
        label_printer_platform::imaging::BicolorSeparationMode::Dither
    );
    assert!(print_profiles::ql2_options_with_two_color(&base_62, &p4150, true).is_err());
    let die = PrintSettings {
        media_code: Some("29x90".into()),
        ..base_62
    };
    assert!(print_profiles::ql2_options_with_two_color(&die, &p2150, true).is_err());
}

#[tokio::test]
async fn ql2_e2e_probe_auto_compression_two_color_mono_and_complete() {
    let (state, router) = test_app();
    let tok = &state.config.token;
    let sim_state = Arc::new(Mutex::new(Ql2SimState::continuous(62, true, true)));
    let sim = spawn_ql2_sim(&brother_ql2::QL_2150NWB, sim_state.clone()).await;

    let (st, created) = add_printer(
        &router,
        tok,
        "brother_ql2",
        "QL-2150NWB",
        &sim.endpoint,
        json!(62),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let pid = created["id"].as_str().unwrap();

    let (st, probed) = probe_printer(&router, tok, pid).await;
    assert_eq!(st, StatusCode::OK, "{probed}");
    assert_eq!(probed["status"], "ready");
    assert_eq!(probed["capabilities"]["remaining_percent"], 85.0);
    assert_eq!(probed["capabilities"]["supports_mode9"], true);
    assert_eq!(
        probed["capabilities"]["loaded_media"]["two_color_detected"],
        true
    );
    let (st, listed_printers) = call(&router, tok, Method::GET, "/api/printers", None).await;
    assert_eq!(st, StatusCode::OK);
    let p_view = listed_printers
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == pid)
        .unwrap();
    assert_eq!(p_view["supply"]["text"]["name"], "黑 / 红");

    // On a ready 62 mm QL-2150NWB, legacy QL height 696 is rejected while exact QL2 height 697 passes.
    let img = png_b64(260, 697);
    let (st, bad_696) = preview_req(
        &router,
        tok,
        pid,
        &png_b64(260, 696),
        1,
        json!({"mode": "standard", "media_code": "62"}),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{bad_696}");
    let (st, prev) = preview_req(
        &router,
        tok,
        pid,
        &img,
        2,
        json!({"mode": "standard", "media_code": "62", "density": 2, "custom_record": "LOT-2026", "cut_mode": "every_n", "cut_every_n": 2, "cut_at_end": true}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{prev}");
    assert_eq!(prev["cut_after"], json!([false, true]));
    assert_eq!(prev["half_cut_after"], json!([false, false]));
    assert!(
        prev["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("按黑白打印"))
    );

    let (st, job_v) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs/native",
        Some(native_job_body(
            pid,
            "ql2-mode9",
            &img,
            2,
            "ql2-mode9-0001",
            &prev,
        )),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{job_v}");
    run_one_job(&state).await;

    let job = state
        .store
        .job(job_v["job"]["id"].as_str().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(job.status, "completed");
    assert_eq!(confirmed_pages(&job), Some(2));
    {
        let wire = sim.recorded_prints.lock().unwrap();
        assert!(wire.windows(2).any(|w| w == [0x4D, 0x06]));
        assert!(wire.windows(3).any(|w| w == [0x1B, 0x5E, 0x39]));
        assert!(wire.windows(4).any(|w| w == [0x1B, 0x69, 0x4B, 0x08]));
        assert!(
            wire.windows(6)
                .any(|w| w == [0x1B, 0x69, 0x55, 0x68, 0x00, 0x82])
        );
        let mut expected_rec = vec![0x1B, 0x69, 0x11, 0x53, 0x64, 0x01, 0x08, 0x00];
        expected_rec.extend_from_slice(b"LOT-2026");
        assert!(
            wire.windows(expected_rec.len())
                .any(|w| w == expected_rec.as_slice())
        );
        assert!(wire.windows(4).any(|w| w == [0x1B, 0x69, 0x41, 0x02]));
        assert!(!wire.windows(4).any(|w| w == [0x1B, 0x69, 0x61, 0xFF]));
        assert!(!wire.windows(3).any(|w| w == [0x1B, 0x5E, 0x40]));
        assert!(!wire.windows(3).any(|w| w == [0x1B, 0x69, 0x53]));
    }

    // Flip Mode 9 capability off -> automatically switches to TIFF (`4D 02`).
    sim.recorded_prints.lock().unwrap().clear();
    sim_state.lock().unwrap().supports_mode9 = false;
    assert_eq!(probe_printer(&router, tok, pid).await.0, StatusCode::OK);
    let (st, prev2) = preview_req(
        &router,
        tok,
        pid,
        &img,
        1,
        json!({"mode": "standard", "media_code": "62"}),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (st, job2) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs/native",
        Some(native_job_body(
            pid,
            "ql2-tiff",
            &img,
            1,
            "ql2-tiff-0002",
            &prev2,
        )),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    run_one_job(&state).await;
    assert_eq!(
        state
            .store
            .job(job2["job"]["id"].as_str().unwrap())
            .unwrap()
            .unwrap()
            .status,
        "completed"
    );
    let wire2 = sim.recorded_prints.lock().unwrap();
    assert!(wire2.windows(2).any(|w| w == [0x4D, 0x02]));
    assert!(!wire2.windows(2).any(|w| w == [0x4D, 0x06]));
    sim.task.abort();
}

#[tokio::test]
async fn ql2_e2e_media_mismatch_mid_print_fault_recovery_and_cancel() {
    let (state, router) = test_app();
    let tok = &state.config.token;

    // 1. Die-cut 29x90 exact QL2 pixel locking + PreStart media mismatch -> failed with 0 bytes written.
    let die_state = Arc::new(Mutex::new(Ql2SimState::die_cut(29, 90, true)));
    let die_sim = spawn_ql2_sim(&brother_ql2::QL_2140NW, die_state.clone()).await;
    let (_, p1) = add_printer(
        &router,
        tok,
        "brother_ql2",
        "QL-2140NW",
        &die_sim.endpoint,
        json!(62),
    )
    .await;
    let pid1 = p1["id"].as_str().unwrap();
    assert_eq!(probe_printer(&router, tok, pid1).await.0, StatusCode::OK);
    let (st, _) = preview_req(
        &router,
        tok,
        pid1,
        &png_b64(991, 306),
        1,
        json!({"mode": "standard", "media_code": "29x90"}),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let img_2990 = png_b64(993, 307);
    let (st, prev_die) = preview_req(
        &router,
        tok,
        pid1,
        &img_2990,
        1,
        json!({"mode": "standard", "media_code": "29x90"}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{prev_die}");
    let (st, job_mm) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs/native",
        Some(native_job_body(
            pid1,
            "ql2-mismatch",
            &img_2990,
            1,
            "ql2-mismatch-01",
            &prev_die,
        )),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{job_mm}");
    *die_state.lock().unwrap() = Ql2SimState::continuous(62, false, true);
    run_one_job(&state).await;
    let mm_job = state
        .store
        .job(job_mm["job"]["id"].as_str().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(mm_job.status, "failed");
    assert_eq!(confirmed_pages(&mm_job).unwrap_or(0), 0);
    assert!(die_sim.recorded_prints.lock().unwrap().is_empty());

    // 2. Cancel queued job via POST /api/jobs/{id}/cancel.
    *die_state.lock().unwrap() = Ql2SimState::die_cut(29, 90, true);
    assert_eq!(probe_printer(&router, tok, pid1).await.0, StatusCode::OK);
    let (st, job_q) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs/native",
        Some(native_job_body(
            pid1,
            "ql2-queued-cancel",
            &img_2990,
            1,
            "ql2-cancel-0001",
            &prev_die,
        )),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let qid = job_q["job"]["id"].as_str().unwrap();
    let (st, _) = call(
        &router,
        tok,
        Method::POST,
        &format!("/api/jobs/{qid}/cancel"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(state.store.job(qid).unwrap().unwrap().status, "canceled");

    // 3. Hardware cancel via POST /api/printers/{id}/cancel sends exact 661*0x00 + 1B 69 18.
    let (st, cancel_resp) = call(
        &router,
        tok,
        Method::POST,
        &format!("/api/printers/{pid1}/cancel"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{cancel_resp}");
    assert_eq!(cancel_resp["canceled"], true);
    assert_eq!(
        die_sim.recorded_cancels.lock().unwrap().as_slice(),
        &[brother_ql2::cancel_command()]
    );
    die_sim.task.abort();

    // 4. Mid-print fault on page 2 of 2 (QL-4150NWB 103.6 mm) -> needs_review, confirmed=1.
    let mut s4 = Ql2SimState::continuous(104, false, true);
    s4.fail_on_page = Some(2);
    let sim4 = spawn_ql2_sim(&brother_ql2::QL_4150NWB, Arc::new(Mutex::new(s4))).await;
    let (_, p4) = add_printer(
        &router,
        tok,
        "brother_ql2",
        "QL-4150NWB",
        &sim4.endpoint,
        json!(104),
    )
    .await;
    let pid4 = p4["id"].as_str().unwrap();
    assert_eq!(probe_printer(&router, tok, pid4).await.0, StatusCode::OK);
    let (st, _) = preview_req(
        &router,
        tok,
        pid4,
        &png_b64(360, 1201),
        1,
        json!({"mode": "standard", "media_code": "103.6"}),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let img_1036 = png_b64(360, 1200);
    let (st, prev4) = preview_req(
        &router,
        tok,
        pid4,
        &img_1036,
        2,
        json!({"mode": "standard", "media_code": "103.6"}),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{prev4}");
    let (st, job_fault) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs/native",
        Some(native_job_body(
            pid4,
            "ql2-fault",
            &img_1036,
            2,
            "ql2-fault-0001",
            &prev4,
        )),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let fault_id = job_fault["job"]["id"].as_str().unwrap();
    run_one_job(&state).await;

    let done_fault = state.store.job(fault_id).unwrap().unwrap();
    assert_eq!(done_fault.status, "needs_review");
    assert_eq!(confirmed_pages(&done_fault), Some(1));
    let (st, rec) = call(
        &router,
        tok,
        Method::GET,
        &format!("/api/jobs/{fault_id}/recovery"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{rec}");
    assert_eq!(rec["can_recover"], true);
    assert_eq!(rec["candidates"], json!([]));
    sim4.task.abort();
}
