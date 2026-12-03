//! Integration tests for Brother TD / RJ (`brother_tdrj`) covering the 54-model catalog,
//! supplies, capability & option enforcement across all three families, 127-byte media blocks
//! (standard, custom, and 300 dpi `td-g-2000` raw import), and loopback TCP probe → preview →
//! enqueue → worker execution flows.
mod brother_tdrj_sim;

use axum::http::{Method, StatusCode};
use brother_tdrj_sim::{
    add_printer, call, confirmed_pages, custom_png_b64, native_job_body,
    official_td2130n_block_b64, png_b64, preview_body, run_one_job, seed_tdrj_ready,
    spawn_tdrj_sim, test_app, wait_for_wire_suffix,
};
use label_printer_platform::{
    models::{self, Proof},
    protocol::brother_tdrj::{self, MEDIA_COMMAND_PREFIX},
};
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex},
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
    let tdrj: Vec<&Value> = rows
        .iter()
        .filter(|m| m["adapter"] == models::ADAPTER_BROTHER_TDRJ)
        .collect();
    assert_eq!(tdrj.len(), 61);
    assert_eq!(
        tdrj.iter()
            .filter(|m| m["protocol_family"] == "td-g-2000")
            .count(),
        8
    );
    assert_eq!(
        tdrj.iter()
            .filter(|m| m["protocol_family"] == "td-g-4000")
            .count(),
        2
    );
    assert_eq!(
        tdrj.iter()
            .filter(|m| m["protocol_family"] == "td-g-modern")
            .count(),
        30
    );
    assert_eq!(
        tdrj.iter()
            .filter(|m| m["protocol_family"] == "rj-g")
            .count(),
        21
    );
    assert_eq!(
        tdrj.iter()
            .filter(|m| m["requires_local_agent"] == false)
            .count(),
        44
    );
    assert_eq!(
        tdrj.iter()
            .filter(|m| m["requires_local_agent"] == true)
            .count(),
        17
    );
    for m in &tdrj {
        assert_eq!(m["proof"], "official");
        assert_eq!(m["native"], true);
        assert_eq!(m["media_model"], "rd_paper");
        assert!(!m["supported_media"].as_array().unwrap().is_empty());
    }
    for cradle in ["RJ-3230B", "RJ-3235B"] {
        let row = tdrj.iter().find(|m| m["model"] == cradle).unwrap();
        assert_eq!(row["requires_local_agent"], false);
        assert_eq!(row["note"], "需配合以太网底座使用");
    }
    for promoted in [
        "TD-2120N",
        "TD-4100N",
        "TD-4550DNWB",
        "RJ-2050",
        "RJ-3050",
        "RJ-4040",
        "RJ-4250WB",
    ] {
        let hits: Vec<&Value> = rows.iter().filter(|m| m["model"] == promoted).collect();
        assert_eq!(hits.len(), 1, "{promoted} duplicated");
        assert_eq!(hits[0]["native"], true);
    }
    for (alias, canonical) in [
        ("TD-2020A", "TD-2020"),
        ("TD-4420DNFC", "TD-4420DN"),
        ("TD-4550DNWBFC", "TD-4550DNWB"),
    ] {
        let hit = models::identify(&format!("Brother {alias}")).expect(alias);
        assert_eq!(hit.name, canonical);
        assert_eq!(hit.proof, Proof::Official);
    }

    let (st, sup) = call(&router, tok, Method::GET, "/api/supplies", None).await;
    assert_eq!(st, StatusCode::OK);
    let makers = sup["manufacturers"].as_array().unwrap();
    let td_sup = makers
        .iter()
        .find(|m| m["adapter"] == "brother_tdrj")
        .expect("brother_tdrj in supplies");
    assert!(td_sup["media"].as_array().unwrap().len() > 10);

    // Networked models (including optional wired LAN cradle RJ-3230B) succeed with null width.
    for (idx, model) in [
        "TD-2120N",
        "TD-2130N",
        "TD-4550DNWB",
        "RJ-4250WB",
        "RJ-3230B",
    ]
    .iter()
    .enumerate()
    {
        let (st, resp) = add_printer(
            &router,
            tok,
            model,
            &format!("tcp://127.0.0.1:{}", 19200 + idx),
            Value::Null,
        )
        .await;
        assert_eq!(st, StatusCode::CREATED, "{model}: {resp}");
    }
    // Configured media_width_mm must be omitted for TD/RJ.
    let (st, err) = add_printer(
        &router,
        tok,
        "TD-4550DNWB",
        "tcp://127.0.0.1:19210",
        json!(58),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{err}");

    // USB/Bluetooth-only models are rejected for direct IP addition.
    for local_only in [
        "TD-2020",
        "TD-2030A",
        "TD-2310D (203 dpi)",
        "TD-4410D",
        "RJ-2030",
        "RJ-4230B",
    ] {
        let (st, err) = add_printer(
            &router,
            tok,
            local_only,
            "tcp://127.0.0.1:19220",
            Value::Null,
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{local_only}: {err}");
    }
}

#[tokio::test]
async fn tdrj_capabilities_option_validation_and_pool_exclusions() {
    let (state, router) = test_app();
    let tok = &state.config.token;
    let mut ids = Vec::new();
    for (idx, model) in [
        "TD-2120N",
        "TD-2130N",
        "TD-2350DF (300 dpi)",
        "TD-4550DNWB",
        "RJ-2050",
        "RJ-4250WB",
    ]
    .iter()
    .enumerate()
    {
        let (st, v) = add_printer(
            &router,
            tok,
            model,
            &format!("tcp://127.0.0.1:{}", 19300 + idx),
            Value::Null,
        )
        .await;
        assert_eq!(st, StatusCode::CREATED, "{model}: {v}");
        let pid = v["id"].as_str().unwrap().to_owned();
        seed_tdrj_ready(&state, &pid, model);
        ids.push(pid);
    }
    let [td2120, td2130, td2350df, td4550, rj2050, rj4250] = ids.as_slice() else {
        unreachable!();
    };

    let get_caps = |id: &str| {
        let path = format!("/api/printers/{id}/print-capabilities");
        let router = &router;
        async move { call(router, tok, Method::GET, &path, None).await }
    };
    let (st, cap2120) = get_caps(td2120).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(cap2120["fields"]["mode"]["supported"], true);
    assert_eq!(cap2120["fields"]["rotate_180"]["supported"], true);
    assert_eq!(cap2120["fields"]["peeler"]["supported"], true);
    assert_eq!(cap2120["fields"]["cut_mode"]["supported"], false);
    assert_eq!(cap2120["fields"]["wait_sec"]["supported"], false);
    assert_eq!(cap2120["fields"]["label_length_mm"]["max"], 1000.0);
    assert_eq!(cap2120["fields"]["tiling"]["supported"], true);

    // td-g-2000 300 dpi supports standard & custom media synthesis with confirmed energy ranks.
    let (st, cap2130) = get_caps(td2130).await;
    assert_eq!(st, StatusCode::OK, "{cap2130}");
    assert_eq!(cap2130["fields"]["media_code"]["synthesis_supported"], true);
    assert_eq!(cap2130["fields"]["media_block_base64"]["required"], false);
    assert!(cap2130["warnings"].as_array().unwrap().is_empty());
    assert!(
        cap2130["fields"]["media_code"]["values"]
            .as_array()
            .unwrap()
            .iter()
            .all(|v| v["synthesis_supported"] == true)
    );

    let (st, cap_lin) = get_caps(td2350df).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(cap_lin["tdrj_hardware"]["linerless"], true);
    assert_eq!(
        cap_lin["fields"]["media_sense"]["values"],
        json!(["continuous"])
    );
    assert_eq!(cap_lin["fields"]["peeler"]["supported"], false);
    assert_eq!(cap_lin["fields"]["cut_mode"]["supported"], true);

    let (st, cap4550) = get_caps(td4550).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        cap4550["fields"]["cut_mode"]["values"],
        json!(["each_label", "every_n", "none"])
    );
    assert_eq!(cap4550["fields"]["peeler"]["supported"], true);
    assert_eq!(cap4550["fields"]["wait_sec"]["supported"], true);
    assert_eq!(cap4550["fields"]["rotate_180"]["supported"], false);
    assert_eq!(cap4550["fields"]["mode"]["supported"], false);
    assert_eq!(cap4550["fields"]["label_length_mm"]["max"], 3000.0);
    assert_eq!(cap4550["fields"]["tiling"]["supported"], true);

    let (st, cap2050) = get_caps(rj2050).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        cap2050["fields"]["media_sense"]["values"],
        json!(["continuous", "black_mark"])
    );
    assert_eq!(cap2050["fields"]["wait_sec"]["supported"], false);

    // Valid default continuous paper dimensions for TD-2120N (416 pins), TD-4550DNWB (1200 pins),
    // RJ-2050 (408 pins), RJ-4250WB (832 pins), TD-2350DF 300dpi (672 pins).
    let td2120_def = cap2120["default_settings"]["media_code"]
        .as_str()
        .unwrap()
        .to_owned();
    let td2120_pins = cap2120["modes"][0]["printable_height_points"]
        .as_u64()
        .unwrap() as u32;
    let td4550_def = cap4550["default_settings"]["media_code"]
        .as_str()
        .unwrap()
        .to_owned();
    let td4550_pins = cap4550["modes"][0]["printable_height_points"]
        .as_u64()
        .unwrap() as u32;
    let td4550_die = cap4550["fields"]["media_code"]["values"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["sensor_mode"] == "die_cut")
        .unwrap();
    let td4550_die_code = td4550_die["code"].as_str().unwrap().to_owned();
    let td4550_die_img = png_b64(
        td4550_die["printable_length_dots"].as_u64().unwrap() as u32,
        td4550_die["printable_pins"].as_u64().unwrap() as u32,
    );
    let td2130_pins = cap2130["modes"][0]["printable_height_points"]
        .as_u64()
        .unwrap() as u32;
    let td2120_img = png_b64(250, td2120_pins);
    let td4550_img = png_b64(350, td4550_pins);
    let td2130_img = png_b64(350, td2130_pins);
    let td2350_img = png_b64(
        350,
        cap_lin["modes"][0]["printable_height_points"]
            .as_u64()
            .unwrap() as u32,
    );
    let rj2050_img = png_b64(
        250,
        cap2050["modes"][0]["printable_height_points"]
            .as_u64()
            .unwrap() as u32,
    );
    let (_, cap4250) = get_caps(rj4250).await;
    let rj4250_img = png_b64(
        250,
        cap4250["modes"][0]["printable_height_points"]
            .as_u64()
            .unwrap() as u32,
    );

    // TD-2130N accepts imported 127B raw blocks AND synthesized standard/custom media on preview.
    let (st, ok_raw) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(preview_body(
            td2130,
            &td2130_img,
            1,
            json!({"mode": "standard", "cut_mode": "none", "media_code": "raw", "media_block_base64": official_td2130n_block_b64()}),
        )),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "TD-2130N raw block failed: {ok_raw}");

    let td2130_custom_img = custom_png_b64(
        "TD-2130N",
        brother_tdrj::MediaSensorMode::Continuous,
        58.0,
        0.0,
        0.0,
        0.0,
    );
    let (st, ok_2130_custom) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(preview_body(
            td2130,
            &td2130_custom_img,
            1,
            json!({"mode": "standard", "cut_mode": "none", "media_code": "custom", "media_sense": "continuous", "label_width_mm": 58.0}),
        )),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "TD-2130N custom synthesis failed: {ok_2130_custom}"
    );

    // TD-4550DNWB accepts >255 mm fixed-length custom media (e.g. 25.4x279 mm black-mark wristband).
    let wb_img = custom_png_b64(
        "TD-4550DNWB",
        brother_tdrj::MediaSensorMode::BlackMark,
        25.4,
        279.0,
        3.0,
        3.0,
    );
    let (st, ok_wb) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(preview_body(
            td4550,
            &wb_img,
            1,
            json!({"mode": "standard", "media_code": "custom", "media_sense": "black_mark", "label_width_mm": 25.4, "label_length_mm": 279.0, "gap_mm": 3.0, "cut_mode": "each_label"}),
        )),
    )
    .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "TD-4550DNWB 279 mm wristband failed: {ok_wb}"
    );
    assert_eq!(ok_wb["profile"]["label_length_mm"], 279.0);

    let mut bad_cases: Vec<(&str, Value)> = [
        ("td2120 cutter", td2120, &td2120_img, 1, json!({"mode": "standard", "media_code": td2120_def, "cut_mode": "each_label"})),
        ("td2120 wait", td2120, &td2120_img, 1, json!({"mode": "standard", "media_code": td2120_def, "cut_mode": "none", "wait_sec": 1.0})),
        ("td2120 custom len>1000", td2120, &td2120_img, 1, json!({"mode": "standard", "media_code": "custom", "media_sense": "gap", "label_width_mm": 50.0, "label_length_mm": 1005.0, "gap_mm": 3.0, "cut_mode": "none"})),
        ("rj2050 peeler", rj2050, &rj2050_img, 1, json!({"mode": "standard", "media_code": cap2050["default_settings"]["media_code"], "cut_mode": "none", "peeler": true})),
        ("td2130 no raw block", td2130, &td2130_img, 1, json!({"mode": "standard", "cut_mode": "none", "media_code": "raw"})),
        ("td4550 high_quality", td4550, &td4550_img, 1, json!({"mode": "high_quality", "media_code": td4550_def, "cut_mode": "each_label"})),
        ("td4550 rotate_180", td4550, &td4550_img, 1, json!({"mode": "standard", "media_code": td4550_def, "cut_mode": "each_label", "rotate_180": true})),
        ("td4550 after_job", td4550, &td4550_img, 1, json!({"mode": "standard", "media_code": td4550_def, "cut_mode": "after_job"})),
        ("td4550 cut+peeler", td4550, &td4550_img, 1, json!({"mode": "standard", "media_code": td4550_def, "cut_mode": "each_label", "peeler": true})),
        ("td4550 cut_first_group", td4550, &td4550_img, 3, json!({"mode": "standard", "media_code": td4550_def, "cut_mode": "every_n", "cut_every_n": 2, "cut_first_group_n": 1})),
        ("td4550 diecut margin", td4550, &td4550_die_img, 1, json!({"mode": "standard", "media_code": td4550_die_code, "cut_mode": "each_label", "margin_mm": 2.0})),
        ("td4550 custom len>3000", td4550, &td4550_img, 1, json!({"mode": "standard", "media_code": "custom", "media_sense": "gap", "label_width_mm": 50.0, "label_length_mm": 3001.0, "gap_mm": 3.0, "cut_mode": "each_label"})),
        ("td2350df linerless gap", td2350df, &td2350_img, 1, json!({"mode": "standard", "media_code": "custom", "media_sense": "gap", "label_width_mm": 58.0, "label_length_mm": 40.0, "gap_mm": 3.0, "cut_mode": "each_label"})),
        ("td2350df linerless peeler", td2350df, &td2350_img, 1, json!({"mode": "standard", "media_code": cap_lin["default_settings"]["media_code"], "cut_mode": "none", "peeler": true})),
        ("rj2050 die_cut", rj2050, &rj2050_img, 1, json!({"mode": "standard", "media_code": "custom", "media_sense": "gap", "label_width_mm": 54.0, "label_length_mm": 40.0, "gap_mm": 3.0, "cut_mode": "none"})),
        ("rj2050 wait", rj2050, &rj2050_img, 1, json!({"mode": "standard", "media_code": cap2050["default_settings"]["media_code"], "cut_mode": "none", "wait_sec": 1.0})),
        ("rj4250 cutter", rj4250, &rj4250_img, 1, json!({"mode": "standard", "media_code": cap4250["default_settings"]["media_code"], "cut_mode": "each_label"})),
    ]
    .into_iter()
    .map(|(name, pid, img, copies, settings)| (name, preview_body(pid, img, copies, settings)))
    .collect();
    let mut pool_req = preview_body(
        td4550,
        &td4550_img,
        1,
        json!({"mode": "standard", "media_code": td4550_def, "cut_mode": "each_label"}),
    );
    pool_req["candidate_printer_ids"] = json!([td2120]);
    bad_cases.push(("tdrj print pool", pool_req));

    for (name, body) in bad_cases {
        let (st, resp) = call(&router, tok, Method::POST, "/api/print/preview", Some(body)).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{name}: {resp}");
        let err = resp["error"].as_str().unwrap_or("");
        assert!(
            !err.contains("未就绪"),
            "{name} hit offline guard instead of option guard: {resp}"
        );
    }

    // Auto-configuration repairs unsupported combinations on TD-4550DNWB and flags TD-2130N raw requirement.
    let (st, auto_4550) = call(
        &router,
        tok,
        Method::POST,
        &format!("/api/printers/{td4550}/print-configuration"),
        Some(json!({
            "source": "current",
            "settings": {"mode": "high_quality", "cut_mode": "after_job", "rotate_180": true, "media_code": td4550_def}
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{auto_4550}");
    assert_eq!(auto_4550["apply_allowed"], true);
    assert_eq!(auto_4550["proposed_settings"]["mode"], "standard");
    assert_eq!(auto_4550["proposed_settings"]["cut_mode"], "each_label");
    assert!(auto_4550["proposed_settings"].get("rotate_180").is_none());

    let (st, auto_2130) = call(
        &router,
        tok,
        Method::POST,
        &format!("/api/printers/{td2130}/print-configuration"),
        Some(json!({"source": "device"})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{auto_2130}");
    assert_eq!(auto_2130["apply_allowed"], true);
}

#[tokio::test]
async fn tdrj_end_to_end_probe_preview_print_standard_custom_and_300dpi_raw() {
    let (state, router) = test_app();
    let tok = &state.config.token;

    // 1. TD-4550DNWB: fresh boot (0x00 unspecified media), continuous standard paper -> custom die-cut back-to-back.
    let td4550_spec = brother_tdrj::find_model("TD-4550DNWB").unwrap();
    let (ep, wire, sim) =
        spawn_tdrj_sim(td4550_spec, Arc::new(Mutex::new((0x00, 0, 0))), None).await;
    let (_, created) = add_printer(&router, tok, "TD-4550DNWB", &ep, Value::Null).await;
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
        probed["capabilities"]["loaded_media"]["kind"],
        "unspecified"
    );

    let (_, caps) = call(
        &router,
        tok,
        Method::GET,
        &format!("/api/printers/{pid}/print-capabilities"),
        None,
    )
    .await;
    let cont_code = caps["default_settings"]["media_code"]
        .as_str()
        .unwrap()
        .to_owned();
    let cont_pins = caps["modes"][0]["printable_height_points"]
        .as_u64()
        .unwrap() as u32;
    let cont_img = png_b64(360, cont_pins);
    let (st, prev1) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(preview_body(
            &pid,
            &cont_img,
            2,
            json!({"mode": "standard", "media_code": cont_code, "cut_mode": "each_label", "cut_at_end": true, "wait_sec": 0.5}),
        )),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{prev1}");
    assert_eq!(prev1["cut_after"], json!([true, true]));
    let sig1 = prev1["media_signature"].as_str().unwrap().to_owned();

    let (st, enq1) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs/native",
        Some(native_job_body(
            &pid,
            "TD4550 Cont",
            &cont_img,
            2,
            "td4550-cont-0001",
            &prev1,
        )),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{enq1}");
    let job1_id = enq1["job"]["id"].as_str().unwrap().to_owned();
    timeout(Duration::from_secs(10), run_one_job(&state))
        .await
        .unwrap();
    let job1 = state.store.job(&job1_id).unwrap().unwrap();
    assert_eq!(job1.status, "completed", "{:?}", job1.detail);
    assert_eq!(confirmed_pages(&job1), Some(2));
    {
        let raw = wait_for_wire_suffix(&wire, &[0x1B, 0x69, 0x61, 0xFF]).await;
        assert!(
            raw.windows(5).any(|w| w == MEDIA_COMMAND_PREFIX),
            "must emit ESC i U w 01"
        );
        assert!(
            raw.windows(4).any(|w| w == [0x1B, 0x69, 0x77, 0x05]),
            "must emit ESC i w 05"
        );
        assert!(
            raw.ends_with(&[0x1B, 0x69, 0x61, 0xFF]),
            "td-g-modern must end with ESC i a FF"
        );
    }

    // Subsequent job switches to custom die-cut (50 x 30 mm) without failing media_signature preflight!
    wire.lock().unwrap().clear();
    let custom_block = brother_tdrj::build_media_block(
        td4550_spec,
        &brother_tdrj::MediaBlockParams {
            sensor_mode: brother_tdrj::MediaSensorMode::DieCut,
            width_mm: 50.0,
            length_mm: 30.0,
            top_margin_mm: 3.0,
            bottom_margin_mm: 3.0,
            left_margin_mm: 1.5,
            right_margin_mm: 1.5,
            gap_mm: 3.0,
            mark_offset_mm: 0.0,
            mark_height_mm: 0.0,
        },
    )
    .unwrap();
    let die_img = png_b64(
        u32::from(custom_block.image_area_length_dots),
        u32::from(custom_block.image_area_width_dots),
    );
    let (st, prev2) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(preview_body(
            &pid,
            &die_img,
            1,
            json!({"mode": "standard", "media_code": "custom", "media_sense": "gap", "label_width_mm": 50.0, "label_length_mm": 30.0, "gap_mm": 3.0, "cut_mode": "none"}),
        )),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{prev2}");
    assert_eq!(prev2["media_signature"].as_str(), Some(sig1.as_str()));

    let (st, enq2) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs/native",
        Some(native_job_body(
            &pid,
            "TD4550 Custom",
            &die_img,
            1,
            "td4550-custom-0002",
            &prev2,
        )),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{enq2}");
    let job2_id = enq2["job"]["id"].as_str().unwrap().to_owned();
    timeout(Duration::from_secs(10), run_one_job(&state))
        .await
        .unwrap();
    let job2 = state.store.job(&job2_id).unwrap().unwrap();
    assert_eq!(job2.status, "completed", "{:?}", job2.detail);
    let expected_cmd = brother_tdrj::encode_media_command(&custom_block).unwrap();
    assert!(wire.lock().unwrap().windows(132).any(|w| w == expected_cmd));
    sim.abort();

    // 2. TD-2130N (td-g-2000 300 dpi): prints with imported 127B official media block, omits ESC i a FF.
    let td2130_spec = brother_tdrj::find_model("TD-2130N").unwrap();
    let (ep2, wire2, sim2) =
        spawn_tdrj_sim(td2130_spec, Arc::new(Mutex::new((0x00, 0, 0))), None).await;
    let (_, created2) = add_printer(&router, tok, "TD-2130N", &ep2, Value::Null).await;
    let pid2 = created2["id"].as_str().unwrap().to_owned();
    assert_eq!(
        call(
            &router,
            tok,
            Method::POST,
            &format!("/api/printers/{pid2}/probe"),
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    let raw_b64 = official_td2130n_block_b64();
    let paper2 = brother_tdrj::papers_for_model(td2130_spec)
        .iter()
        .filter(|p| p.sensor_mode == brother_tdrj::MediaSensorMode::Continuous)
        .max_by_key(|p| p.width_01mm)
        .unwrap();
    let img2 = png_b64(360, u32::from(paper2.printable_pins));
    let (st, prev3) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(preview_body(
            &pid2,
            &img2,
            1,
            json!({"mode": "high_quality", "media_code": "raw", "media_block_base64": raw_b64, "cut_mode": "none", "rotate_180": true}),
        )),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{prev3}");
    let (st, enq3) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs/native",
        Some(native_job_body(
            &pid2,
            "TD2130 Raw",
            &img2,
            1,
            "td2130-raw-0003",
            &prev3,
        )),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{enq3}");
    let job3_id = enq3["job"]["id"].as_str().unwrap().to_owned();
    timeout(Duration::from_secs(10), run_one_job(&state))
        .await
        .unwrap();
    let job3 = state.store.job(&job3_id).unwrap().unwrap();
    assert_eq!(job3.status, "completed", "{:?}", job3.detail);
    let raw2 = wire2.lock().unwrap().clone();
    assert!(raw2.windows(5).any(|w| w == MEDIA_COMMAND_PREFIX));
    assert!(
        !raw2.ends_with(&[0x1B, 0x69, 0x61, 0xFF]),
        "td-g-2000 must omit ESC i a FF"
    );
    sim2.abort();
}

#[tokio::test]
async fn tdrj_mid_print_error_enters_needs_review_with_no_cross_device_switch() {
    let (state, router) = test_app();
    let tok = &state.config.token;
    let rj_spec = brother_tdrj::find_model("RJ-4250WB").unwrap();
    let (ep, _wire, sim) =
        spawn_tdrj_sim(rj_spec, Arc::new(Mutex::new((0x00, 0, 0))), Some(2)).await;
    let (_, created) = add_printer(&router, tok, "RJ-4250WB", &ep, Value::Null).await;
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

    let (_, caps) = call(
        &router,
        tok,
        Method::GET,
        &format!("/api/printers/{pid}/print-capabilities"),
        None,
    )
    .await;
    let code = caps["default_settings"]["media_code"]
        .as_str()
        .unwrap()
        .to_owned();
    let pins = caps["modes"][0]["printable_height_points"]
        .as_u64()
        .unwrap() as u32;
    let page = png_b64(250, pins);
    let (st, prev) = call(
        &router,
        tok,
        Method::POST,
        "/api/print/preview",
        Some(preview_body(
            &pid,
            &page,
            2,
            json!({"mode": "standard", "media_code": code, "cut_mode": "none"}),
        )),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{prev}");

    let (st, enq) = call(
        &router,
        tok,
        Method::POST,
        "/api/jobs/native",
        Some(native_job_body(
            &pid,
            "RJ MidFault",
            &page,
            2,
            "rj-midfault-0001",
            &prev,
        )),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{enq}");
    let job_id = enq["job"]["id"].as_str().unwrap().to_owned();
    timeout(Duration::from_secs(10), run_one_job(&state))
        .await
        .unwrap();

    let after = state.store.job(&job_id).unwrap().unwrap();
    assert_eq!(after.status, "needs_review");
    assert_eq!(confirmed_pages(&after), Some(1));

    let (st, rec) = call(
        &router,
        tok,
        Method::GET,
        &format!("/api/jobs/{job_id}/recovery"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{rec}");
    assert_eq!(rec["can_recover"], true);
    assert!(rec["candidates"].as_array().unwrap().is_empty());
    sim.abort();
}
