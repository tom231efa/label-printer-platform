//! Integration tests for Brother QL (`brother_ql`) and Brother FBPL (`brother_fbpl`)
//! covering model/supply catalogues, option validation, pool/cut-phase exclusions,
//! and loopback TCP probe → preview → enqueue → worker execution flows.
mod brother_ql_fbpl_sim;

use axum::http::{Method, StatusCode};
use brother_ql_fbpl_sim::{
    add_printer, call, confirmed_pages, native_job_body, png_b64, preview_body, run_one_job,
    spawn_fbpl_sim, spawn_ql_sim, test_app,
};
use label_printer_platform::{
    models::{self, Proof},
    protocol::{brother_fbpl, brother_ql},
};
use serde_json::{Value, json};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::time::timeout;

#[tokio::test]
async fn catalog_supplies_and_device_creation_contracts() {
    let (state, router) = test_app();
    let tok = &state.config.token;
    let (st, models_json) = call(&router, tok, Method::GET, "/api/models", None).await;
    assert_eq!(st, StatusCode::OK);
    let rows = models_json.as_array().unwrap();
    let ql: Vec<&Value> = rows
        .iter()
        .filter(|m| m["adapter"] == models::ADAPTER_BROTHER_QL)
        .collect();
    let fbpl: Vec<&Value> = rows
        .iter()
        .filter(|m| m["adapter"] == models::ADAPTER_BROTHER_FBPL)
        .collect();
    assert_eq!(ql.len(), 12);
    assert_eq!(fbpl.len(), 25);
    assert_eq!(
        ql.iter()
            .filter(|m| m["requires_local_agent"] == false)
            .count(),
        8
    );
    assert_eq!(
        fbpl.iter()
            .filter(|m| m["requires_local_agent"] == false)
            .count(),
        23
    );
    for m in ql.iter().chain(fbpl.iter()) {
        assert_eq!(m["proof"], "official");
        assert_eq!(m["native"], true);
    }
    for promoted in ["QL-810W", "QL-820NWB", "QL-1110NWB", "QL-1115NWB"] {
        let hits: Vec<&Value> = rows.iter().filter(|m| m["model"] == promoted).collect();
        assert_eq!(hits.len(), 1, "{promoted} duplicated");
        assert_eq!(hits[0]["native"], true);
    }
    for (alias, canonical) in [
        ("QL-810Wc", "QL-810W"),
        ("QL-820NWBc", "QL-820NWB"),
        ("QL-1100c", "QL-1100"),
        ("QL-1110NWBc", "QL-1110NWB"),
    ] {
        let hit = models::identify(&format!("Brother {alias}")).expect(alias);
        assert_eq!(hit.name, canonical);
        assert_eq!(hit.proof, Proof::Official);
    }

    let (st, sup) = call(&router, tok, Method::GET, "/api/supplies", None).await;
    assert_eq!(st, StatusCode::OK);
    let makers = sup["manufacturers"].as_array().unwrap();
    assert!(makers.iter().any(|m| m["adapter"] == "brother_ql"));
    assert!(makers.iter().any(|m| m["adapter"] == "brother_fbpl"));

    assert_eq!(
        add_printer(
            &router,
            tok,
            "brother_ql",
            "QL-820NWB",
            "tcp://127.0.0.1:9100",
            json!(62)
        )
        .await
        .0,
        StatusCode::CREATED
    );
    assert_eq!(
        add_printer(
            &router,
            tok,
            "brother_fbpl",
            "TD-4520TN",
            "tcp://127.0.0.1:9101",
            Value::Null
        )
        .await
        .0,
        StatusCode::CREATED
    );
    for (adapter, model) in [
        ("brother_ql", "QL-600"),
        ("brother_ql", "QL-800"),
        ("brother_ql", "QL-1100"),
        ("brother_fbpl", "RJ-2035B"),
        ("brother_fbpl", "RJ-3035B"),
    ] {
        let (st, err) = add_printer(
            &router,
            tok,
            adapter,
            model,
            "tcp://127.0.0.1:9102",
            Value::Null,
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{model}: {err}");
    }
}

#[tokio::test]
async fn ql_and_fbpl_capabilities_validation_and_pool_exclusions() {
    let (state, router) = test_app();
    let tok = &state.config.token;
    let mut ids = Vec::new();
    for (a, m, p, w) in [
        ("brother_ql", "QL-820NWB", 19101u16, json!(62)),
        ("brother_ql", "QL-1110NWB", 19102, json!(62)),
        ("brother_fbpl", "TD-4520TN", 19103, Value::Null),
        ("brother_fbpl", "RJ-2055WB", 19104, Value::Null),
        ("brother_fbpl", "TJ-4005DN", 19105, Value::Null),
        ("brother_fbpl", "TJ-4420TN", 19106, Value::Null),
        ("brother_fbpl", "TD-4750TNWBR", 19107, Value::Null),
    ] {
        let (st, v) = add_printer(&router, tok, a, m, &format!("tcp://127.0.0.1:{p}"), w).await;
        assert_eq!(st, StatusCode::CREATED, "{v}");
        ids.push(v["id"].as_str().unwrap().to_owned());
    }
    let [ql820, ql1110, td4520, rj2055, tj4005, tj4420, td4750r] = ids.as_slice() else {
        unreachable!();
    };

    let (_, cap820) = call(
        &router,
        tok,
        Method::GET,
        &format!("/api/printers/{ql820}/print-capabilities"),
        None,
    )
    .await;
    assert!(
        cap820["fields"]["mode"]["values"]
            .as_array()
            .unwrap()
            .contains(&json!("high_resolution"))
    );
    let m58 = cap820["fields"]["media_code"]["values"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["code"] == "58dia")
        .unwrap();
    assert_eq!(m58["center_hole_no_print_mm"], json!(22.0));
    assert_eq!(m58["shape"], "round");

    let (_, cap1110) = call(
        &router,
        tok,
        Method::GET,
        &format!("/api/printers/{ql1110}/print-capabilities"),
        None,
    )
    .await;
    assert!(
        !cap1110["fields"]["mode"]["values"]
            .as_array()
            .unwrap()
            .contains(&json!("high_resolution"))
    );
    let (_, cap_rj) = call(
        &router,
        tok,
        Method::GET,
        &format!("/api/printers/{rj2055}/print-capabilities"),
        None,
    )
    .await;
    assert!(cap_rj["persistent_settings_note"].is_string());
    assert!(
        !cap_rj["fields"]["media_sense"]["values"]
            .as_array()
            .unwrap()
            .contains(&json!("gap"))
    );
    assert_eq!(cap_rj["fields"]["fbpl_quality"]["supported"], true);
    assert_eq!(cap_rj["modes"][0]["media_shape"], "continuous");
    let (_, cap_rfid) = call(
        &router,
        tok,
        Method::GET,
        &format!("/api/printers/{td4750r}/print-capabilities"),
        None,
    )
    .await;
    assert_eq!(cap_rfid["fields"]["rfid_media"]["supported"], true);
    assert_eq!(cap_rfid["fields"]["rfid_media"]["min_pitch_mm"], 15.875);

    let (img696, img2990, img_bad, fbpl_img) = (
        png_b64(300, 696),
        png_b64(991, 306),
        png_b64(990, 306),
        png_b64(400, 240),
    );
    let mut bad_cases: Vec<(&str, Value)> = vec![
        (
            "ql1110 high_res",
            preview_body(
                ql1110,
                &img696,
                1,
                json!({"mode": "high_resolution", "media_code": "62"}),
            ),
        ),
        (
            "ql half_cut",
            preview_body(
                ql820,
                &img696,
                1,
                json!({"mode": "standard", "media_code": "62", "half_cut": true}),
            ),
        ),
        (
            "ql die_cut margin",
            preview_body(
                ql820,
                &img2990,
                1,
                json!({"mode": "standard", "media_code": "29x90", "margin_mm": 3.0}),
            ),
        ),
        (
            "ql die_cut width",
            preview_body(
                ql820,
                &img_bad,
                1,
                json!({"mode": "standard", "media_code": "29x90"}),
            ),
        ),
        (
            "ql cut_first",
            preview_body(
                ql820,
                &img696,
                3,
                json!({"mode": "standard", "media_code": "62", "cut_mode": "every_n", "cut_every_n": 2, "cut_first_group_n": 1}),
            ),
        ),
        (
            "rj2055 gap",
            preview_body(
                rj2055,
                &fbpl_img,
                1,
                json!({"label_width_mm": 50.0, "label_length_mm": 30.0, "media_sense": "gap", "gap_mm": 2.0}),
            ),
        ),
        (
            "rj2055 cutter",
            preview_body(
                rj2055,
                &fbpl_img,
                1,
                json!({"label_width_mm": 50.0, "label_length_mm": 30.0, "media_sense": "continuous", "post_print": "full_cutter", "cut_mode": "after_job"}),
            ),
        ),
        (
            "tj4005 thermal",
            preview_body(
                tj4005,
                &fbpl_img,
                1,
                json!({"label_width_mm": 50.0, "label_length_mm": 30.0, "thermal_mode": "thermal_transfer"}),
            ),
        ),
        (
            "tj4420 partial",
            preview_body(
                tj4420,
                &fbpl_img,
                1,
                json!({"label_width_mm": 50.0, "label_length_mm": 30.0, "post_print": "partial_cutter", "cut_mode": "after_job"}),
            ),
        ),
        (
            "tj4420 ceiling",
            preview_body(
                tj4420,
                &fbpl_img,
                1,
                json!({"label_width_mm": 106.0, "label_length_mm": 30.0}),
            ),
        ),
        (
            "td4750r rfid+cut",
            preview_body(
                td4750r,
                &fbpl_img,
                1,
                json!({"label_width_mm": 50.0, "label_length_mm": 30.0, "rfid_media": true, "post_print": "full_cutter", "cut_mode": "after_job"}),
            ),
        ),
        (
            "td4750r rfid+continuous",
            preview_body(
                td4750r,
                &fbpl_img,
                1,
                json!({"label_width_mm": 50.0, "label_length_mm": 30.0, "media_sense": "continuous", "rfid_media": true}),
            ),
        ),
        (
            "td4750r rfid+short_pitch",
            preview_body(
                td4750r,
                &fbpl_img,
                1,
                json!({"label_width_mm": 50.0, "label_length_mm": 12.0, "media_sense": "gap", "gap_mm": 3.0, "rfid_media": true}),
            ),
        ),
        (
            "fbpl cut_first",
            preview_body(
                td4520,
                &fbpl_img,
                3,
                json!({"label_width_mm": 50.0, "label_length_mm": 30.0, "post_print": "full_cutter", "cut_mode": "every_n", "cut_every_n": 2, "cut_first_group_n": 1}),
            ),
        ),
    ];
    let mut ql_pool = preview_body(
        ql820,
        &img696,
        1,
        json!({"mode": "standard", "media_code": "62"}),
    );
    ql_pool["candidate_printer_ids"] = json!([ql1110]);
    bad_cases.push(("ql pool", ql_pool));
    let mut fbpl_pool = preview_body(
        td4520,
        &fbpl_img,
        1,
        json!({"label_width_mm": 50.0, "label_length_mm": 30.0}),
    );
    fbpl_pool["candidate_printer_ids"] = json!([tj4420]);
    bad_cases.push(("fbpl pool", fbpl_pool));

    for (name, body) in bad_cases {
        let (st, resp) = call(&router, tok, Method::POST, "/api/print/preview", Some(body)).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{name}: {resp}");
    }
}

#[tokio::test]
async fn ql_end_to_end_probe_preview_print_and_two_color_monochrome() {
    let (state, router) = test_app();
    let tok = &state.config.token;
    let (ep, wire, sim) = spawn_ql_sim(
        &brother_ql::QL_820NWB,
        Arc::new(Mutex::new((0x0A, 62, 0, true))),
        None,
    )
    .await;
    let (_, created) = add_printer(&router, tok, "brother_ql", "QL-820NWB", &ep, json!(62)).await;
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
        probed["capabilities"]["loaded_media"]["two_color_detected"],
        true
    );
    assert!(
        probed["capabilities"]["loaded_media"]["display_name"]
            .as_str()
            .unwrap()
            .contains("黑红卷")
    );

    let (_, caps) = call(
        &router,
        tok,
        Method::GET,
        &format!("/api/printers/{pid}/print-capabilities"),
        None,
    )
    .await;
    assert_eq!(caps["fields"]["media_code"]["locked"], true);
    assert!(
        caps["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap().contains("黑红卷"))
    );

    let page = png_b64(300, 696);
    let settings = json!({"mode": "standard", "media_code": "62", "cut_mode": "each_label", "cut_at_end": true});
    let (st, prev) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(preview_body(&pid, &page, 2, settings)),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{prev}");
    assert_eq!(prev["cut_after"], json!([true, true]));

    let (st, enq) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs/native",
        Some(native_job_body(
            &pid,
            "QL Mono",
            &page,
            2,
            "ql-mono-job-0001",
            &prev,
        )),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{enq}");
    let job_id = enq["job"]["id"].as_str().unwrap().to_owned();

    timeout(Duration::from_secs(10), run_one_job(&state))
        .await
        .expect("ql completes");
    let job = state.store.job(&job_id).unwrap().unwrap();
    assert_eq!(job.status, "completed", "{:?}", job.detail);
    assert_eq!(confirmed_pages(&job), Some(2));
    let raw = wire.lock().unwrap().clone();
    let esc_k = raw
        .windows(4)
        .find(|w| w[0..3] == [0x1B, 0x69, 0x4B])
        .expect("ESC i K");
    assert_eq!(esc_k[3] & 0x01, 0, "two_color bit must stay 0");
    sim.abort();
}

#[tokio::test]
async fn ql_media_mismatch_prestart_and_mid_print_uncertain_needs_review() {
    let (state, router) = test_app();
    let tok = &state.config.token;
    let media_state = Arc::new(Mutex::new((0x0Bu8, 29u8, 90u8, false)));
    let (ep, wire, sim) = spawn_ql_sim(&brother_ql::QL_820NWB, media_state.clone(), Some(2)).await;
    let (_, created) = add_printer(&router, tok, "brother_ql", "QL-820NWB", &ep, json!(29)).await;
    let pid = created["id"].as_str().unwrap().to_owned();
    assert_eq!(
        call(
            &router,
            tok,
            Method::POST,
            &format!("/api/printers/{pid}/probe"),
            None
        )
        .await
        .0,
        StatusCode::OK
    );

    let page = png_b64(991, 306);
    let settings = json!({"mode": "standard", "media_code": "29x90", "cut_mode": "each_label"});
    let (st, prev) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(preview_body(&pid, &page, 2, settings)),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{prev}");

    *media_state.lock().unwrap() = (0x0A, 62, 0, false);
    let (_, enq_a) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs/native",
        Some(native_job_body(
            &pid,
            "QL Mismatch",
            &page,
            2,
            "ql-mismatch-0001",
            &prev,
        )),
    )
    .await;
    let job_a = enq_a["job"]["id"].as_str().unwrap().to_owned();
    timeout(Duration::from_secs(10), run_one_job(&state))
        .await
        .unwrap();
    let after_a = state.store.job(&job_a).unwrap().unwrap();
    assert_eq!(after_a.status, "failed");
    assert_eq!(confirmed_pages(&after_a), Some(0));
    assert!(wire.lock().unwrap().is_empty());

    *media_state.lock().unwrap() = (0x0B, 29, 90, false);
    assert_eq!(
        call(
            &router,
            tok,
            Method::POST,
            &format!("/api/printers/{pid}/probe"),
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    let (_, enq_b) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs/native",
        Some(native_job_body(
            &pid,
            "QL MidFault",
            &page,
            2,
            "ql-midfault-0002",
            &prev,
        )),
    )
    .await;
    let job_b = enq_b["job"]["id"].as_str().unwrap().to_owned();
    timeout(Duration::from_secs(10), run_one_job(&state))
        .await
        .unwrap();
    let after_b = state.store.job(&job_b).unwrap().unwrap();
    assert_eq!(after_b.status, "needs_review");
    assert_eq!(confirmed_pages(&after_b), Some(1));

    let (st, rec) = call(
        &router,
        tok,
        Method::GET,
        &format!("/api/jobs/{job_b}/recovery"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{rec}");
    assert_eq!(rec["can_recover"], true);
    assert!(rec["candidates"].as_array().unwrap().is_empty());
    sim.abort();
}

#[tokio::test]
async fn fbpl_end_to_end_probe_preview_upright_print_and_mid_print_error() {
    let (state, router) = test_app();
    let tok = &state.config.token;
    let fail_after = Arc::new(AtomicBool::new(false));
    let (ep, wire, sim) = spawn_fbpl_sim(b"TD-4520TN\r\n", fail_after.clone()).await;
    let (st, created) =
        add_printer(&router, tok, "brother_fbpl", "TD-4520TN", &ep, Value::Null).await;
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
    assert_eq!(probed["capabilities"]["matched_model"], "TD-4520TN");

    let page = png_b64(600, 360);
    let settings = json!({
        "mode": "standard", "label_width_mm": 50.0, "label_length_mm": 30.0,
        "media_sense": "gap", "gap_mm": 2.5, "gap_offset_mm": 0.0,
        "speed_ips": "4", "density": 8, "thermal_mode": "direct_thermal",
        "post_print": "full_cutter", "cut_mode": "after_job", "rotate_180": false
    });
    let (st, prev) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(preview_body(&pid, &page, 3, settings)),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{prev}");
    assert_eq!(prev["profile"]["upright_bitmap"], true);
    assert_eq!(prev["profile"]["dots_per_mm"], 12);
    assert_eq!(prev["cut_after"], json!([false, false, true]));

    let (st, enq) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs/native",
        Some(native_job_body(
            &pid,
            "FBPL Batch",
            &page,
            3,
            "fbpl-upright-0001",
            &prev,
        )),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{enq}");
    let job_id = enq["job"]["id"].as_str().unwrap().to_owned();

    timeout(Duration::from_secs(10), run_one_job(&state))
        .await
        .expect("fbpl completes");
    let done = state.store.job(&job_id).unwrap().unwrap();
    assert_eq!(done.status, "completed", "{:?}", done.detail);

    let sent = String::from_utf8_lossy(&wire.lock().unwrap()).into_owned();
    assert!(sent.contains("SIZE 50 mm,30 mm\r\n"), "{sent}");
    assert!(sent.contains("GAP 2.5 mm,0 mm\r\n"), "{sent}");
    assert!(sent.contains("SET CUTTER BATCH\r\n"), "{sent}");
    assert!(sent.contains("BITMAP 0,0,75,360,0,"), "{sent}");
    assert!(sent.contains("\r\nPRINT 1,3\r\n"), "{sent}");

    fail_after.store(true, Ordering::SeqCst);
    let (st, enq2) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs/native",
        Some(native_job_body(
            &pid,
            "FBPL Fault",
            &page,
            1,
            "fbpl-midfault-0002",
            &prev,
        )),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{enq2}");
    let job2 = enq2["job"]["id"].as_str().unwrap().to_owned();
    timeout(Duration::from_secs(10), run_one_job(&state))
        .await
        .unwrap();
    let after2 = state.store.job(&job2).unwrap().unwrap();
    assert_eq!(after2.status, "needs_review");
    assert_eq!(confirmed_pages(&after2), Some(0));

    let (st, rec) = call(
        &router,
        tok,
        Method::GET,
        &format!("/api/jobs/{job2}/recovery"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{rec}");
    assert_eq!(rec["can_recover"], true);
    assert!(rec["candidates"].as_array().unwrap().is_empty());
    assert_eq!(brother_fbpl::MODELS.len(), 25);
    sim.abort();
}
