//! Integration tests verifying that direct print submissions (`POST /api/print/preview` and
//! `POST /api/jobs/native`) strictly reject unsupported non-default options across all 7 native
//! families in 1-to-1 parity with `print-capabilities`, while explicit off/default/empty values
//! are accepted and all internal adaptation paths (auto-config, stored preferences, legacy queued
//! jobs, job recovery, and print pool scheduling) continue to adapt cleanly.
mod unsupported_options_fixtures;

use axum::http::{Method, StatusCode};
use label_printer_platform::{
    model::{Job, Printer},
    models, native_api, native_payload,
    print_preferences::PrintPreference,
    print_profiles,
    print_settings::{NativeJob, PrintSettings},
    scheduling::{self, EvaluationInput, SchedulingStrategy},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use unsupported_options_fixtures::{
    TestEnv, active_sample_for_field, add_all_family_printers, assert_concise_zh_error,
    brother_pt_cap, epson_cap, explicit_unset_sample_for_field, fbpl_cap, png_b64_for_profile,
    png_b64_for_resolved_profile, png_bytes, populated_source_settings, ql_cap, ql2_cap,
    run_frontend_adapt_matrix, tdrj_cap, vc500w_cap,
};

#[tokio::test]
async fn audit_reproduction_cases_rejected_on_preview_and_jobs_native() {
    let env = TestEnv::new();
    let pt = env
        .add_ready(
            json!({"name":"Audit PT","manufacturer":"Brother","model":"PT-P950NW","adapter":"brother_raster","endpoint":"tcp://127.0.0.1:19101","media_width_mm":24,"enabled":true}),
            brother_pt_cap(0x70, 24, 0x01),
        )
        .await;
    let ql = env
        .add_ready(
            json!({"name":"Audit QL","manufacturer":"Brother","model":"QL-820NWB","adapter":"brother_ql","endpoint":"tcp://127.0.0.1:19102","media_width_mm":62,"enabled":true}),
            ql_cap("QL-820NWB", "62"),
        )
        .await;
    let ep = env
        .add_ready(
            json!({"name":"Audit Epson","manufacturer":"Epson","model":"LW-Z5000","adapter":"epson_labelworks","endpoint":"tcp://127.0.0.1:9100","media_width_mm":24,"enabled":true}),
            epson_cap("LW-Z5000", 5, 0),
        )
        .await;

    let cases: Vec<(&str, &Printer, &str, Value)> = vec![
        ("PT+density:3", &pt, "density", json!(3)),
        ("PT+drop_stop:true", &pt, "drop_stop", json!(true)),
        ("QL+half_cut:true", &ql, "half_cut", json!(true)),
        ("QL+chain_print:true", &ql, "chain_print", json!(true)),
        ("Epson+chain_print:true", &ep, "chain_print", json!(true)),
    ];

    for (idx, (label, printer, field, val)) in cases.into_iter().enumerate() {
        let (_, caps) = env
            .call(
                Method::GET,
                &format!("/api/printers/{}/print-capabilities", printer.id),
                None,
            )
            .await;
        let page = png_b64_for_profile(&caps);
        let clean = caps["default_settings"].clone();
        let (ok_st, preview_ok) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": printer.id,
                    "pages_base64": [page],
                    "copies": 1,
                    "settings": clean,
                })),
            )
            .await;
        assert_eq!(
            ok_st,
            StatusCode::OK,
            "{label} baseline preview: {preview_ok}"
        );

        let mut bad_settings = preview_ok["effective_settings"].clone();
        bad_settings[field] = val;
        let (st, resp) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": printer.id,
                    "pages_base64": [page],
                    "copies": 1,
                    "settings": bad_settings,
                })),
            )
            .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{label} preview: {resp}");
        assert_concise_zh_error(&resp, &format!("{label} preview"));

        let (jst, jresp) = env
            .call(
                Method::POST,
                "/api/jobs/native",
                Some(json!({
                    "printer_id": printer.id,
                    "name": format!("Reject {label}"),
                    "pages_base64": [page],
                    "copies": 1,
                    "settings": bad_settings,
                    "media_signature": preview_ok["media_signature"],
                    "target_fingerprint": preview_ok["target_fingerprint"],
                    "idempotency_key": format!("audit-reject-case-{idx:04}"),
                })),
            )
            .await;
        assert_eq!(jst, StatusCode::BAD_REQUEST, "{label} jobs/native: {jresp}");
        assert_concise_zh_error(&jresp, &format!("{label} jobs/native"));
    }
}

#[tokio::test]
async fn all_seven_families_reject_unsupported_and_accept_explicit_unset_defaults() {
    let env = TestEnv::new();
    let printers = vec![
        env.add_ready(
            json!({"name":"PT P950NW","manufacturer":"Brother","model":"PT-P950NW","adapter":"brother_raster","endpoint":"tcp://127.0.0.1:19201","media_width_mm":24,"enabled":true}),
            brother_pt_cap(0x70, 24, 0x01),
        )
        .await,
        env.add_ready(
            json!({"name":"PT P700","manufacturer":"Brother","model":"PT-P700","adapter":"brother_raster","endpoint":"agent://test_agent/usb/dev-p700","media_width_mm":24,"enabled":true}),
            brother_pt_cap(0x67, 24, 0x01),
        )
        .await,
        env.add_ready(
            json!({"name":"Epson Z5000","manufacturer":"Epson","model":"LW-Z5000","adapter":"epson_labelworks","endpoint":"tcp://127.0.0.1:9100","media_width_mm":24,"enabled":true}),
            epson_cap("LW-Z5000", 5, 0),
        )
        .await,
        env.add_ready(
            json!({"name":"Epson Z700","manufacturer":"Epson","model":"LW-Z700","adapter":"epson_labelworks","endpoint":"agent://test_agent/usb/dev-z700","media_width_mm":24,"enabled":true}),
            epson_cap("LW-Z700", 5, 0),
        )
        .await,
        env.add_ready(
            json!({"name":"QL 820NWB","manufacturer":"Brother","model":"QL-820NWB","adapter":"brother_ql","endpoint":"tcp://127.0.0.1:19205","media_width_mm":62,"enabled":true}),
            ql_cap("QL-820NWB", "62"),
        )
        .await,
        env.add_ready(
            json!({"name":"QL 700","manufacturer":"Brother","model":"QL-700","adapter":"brother_ql","endpoint":"agent://test_agent/usb/dev-ql700","media_width_mm":62,"enabled":true}),
            ql_cap("QL-700", "62"),
        )
        .await,
        env.add_ready(
            json!({"name":"QL2 2150NWB","manufacturer":"Brother","model":"QL-2150NWB","adapter":"brother_ql2","endpoint":"tcp://127.0.0.1:19207","media_width_mm":62,"enabled":true}),
            ql2_cap("QL-2150NWB", "62"),
        )
        .await,
        env.add_ready(
            json!({"name":"QL2 2110","manufacturer":"Brother","model":"QL-2110","adapter":"brother_ql2","endpoint":"agent://test_agent/usb/dev-ql2110","media_width_mm":62,"enabled":true}),
            ql2_cap("QL-2110", "62"),
        )
        .await,
        env.add_ready(
            json!({"name":"FBPL TD4420","manufacturer":"Brother","model":"TD-4420TN","adapter":"brother_fbpl","endpoint":"tcp://127.0.0.1:19209","enabled":true}),
            fbpl_cap("TD-4420TN"),
        )
        .await,
        env.add_ready(
            json!({"name":"FBPL TD4750R","manufacturer":"Brother","model":"TD-4750TNWBR","adapter":"brother_fbpl","endpoint":"tcp://127.0.0.1:19210","enabled":true}),
            fbpl_cap("TD-4750TNWBR"),
        )
        .await,
        env.add_ready(
            json!({"name":"TDRJ TD4550","manufacturer":"Brother","model":"TD-4550DNWB","adapter":"brother_tdrj","endpoint":"tcp://127.0.0.1:19211","enabled":true}),
            tdrj_cap("TD-4550DNWB"),
        )
        .await,
        env.add_ready(
            json!({"name":"TDRJ RJ2050","manufacturer":"Brother","model":"RJ-2050","adapter":"brother_tdrj","endpoint":"tcp://127.0.0.1:19212","enabled":true}),
            tdrj_cap("RJ-2050"),
        )
        .await,
        env.add_ready(
            json!({"name":"VC500W","manufacturer":"Brother","model":"VC-500W","adapter":"brother_vc500w","endpoint":"tcp://127.0.0.1:19213","media_width_mm":50,"enabled":true}),
            vc500w_cap(),
        )
        .await,
    ];

    let all_fields = [
        "density",
        "cut_every_n",
        "half_cut",
        "half_cut_continuous",
        "half_cut_error_detection",
        "drop_stop",
        "chain_print",
        "special_tape_no_cut",
        "margin_mm",
        "mirror",
        "reverse_order",
        "expected_media_type",
        "acknowledge_media_recommendations",
        "media_code",
        "cut_at_end",
        "label_width_mm",
        "label_length_mm",
        "media_sense",
        "gap_mm",
        "gap_offset_mm",
        "speed_ips",
        "rotate_180",
        "thermal_mode",
        "post_print",
        "backfeed_after_cut",
        "fbpl_quality",
        "rfid_media",
        "peeler",
        "wait_sec",
        "media_block_base64",
        "two_color",
        "bicolor_dither",
        "brightness",
        "color_balance",
        "custom_record",
        "die_cut_width_offset",
        "die_cut_length_offset",
        "pre_print_cut",
    ];

    for printer in &printers {
        let (_, caps) = env
            .call(
                Method::GET,
                &format!("/api/printers/{}/print-capabilities", printer.id),
                None,
            )
            .await;
        let page = png_b64_for_profile(&caps);
        let fields = caps["fields"].as_object().unwrap();

        for &field in &all_fields {
            let supported = fields
                .get(field)
                .and_then(|entry| entry.get("supported"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if supported {
                continue;
            }
            let Some((key, sample)) = active_sample_for_field(field) else {
                continue;
            };
            let mut bad = caps["default_settings"].clone();
            bad[key] = sample;
            if key == "cut_every_n" {
                bad["cut_mode"] = json!("every_n");
            }
            let (st, resp) = env
                .call(
                    Method::POST,
                    "/api/print/preview",
                    Some(json!({
                        "printer_id": printer.id,
                        "pages_base64": [page],
                        "copies": 1,
                        "settings": bad,
                    })),
                )
                .await;
            assert_eq!(
                st,
                StatusCode::BAD_REQUEST,
                "{} ({}) must reject unsupported {key}: {resp}",
                printer.config.model,
                printer.config.adapter
            );
            assert_concise_zh_error(&resp, &format!("{}+{key}", printer.config.model));
        }

        let mut with_unset = caps["default_settings"].clone();
        for &field in &all_fields {
            let supported = fields
                .get(field)
                .and_then(|entry| entry.get("supported"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if supported {
                continue;
            }
            if let Some(unset_val) = explicit_unset_sample_for_field(field) {
                with_unset[field] = unset_val;
            }
        }
        let (st, ok_resp) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": printer.id,
                    "pages_base64": [page],
                    "copies": 1,
                    "settings": with_unset,
                })),
            )
            .await;
        assert_eq!(
            st,
            StatusCode::OK,
            "{} ({}) must accept explicit off/default/empty values: {ok_resp}",
            printer.config.model,
            printer.config.adapter
        );
    }
}

#[tokio::test]
async fn internal_adaptation_paths_keep_working_across_autoconfig_prefs_queue_recovery_and_pool() {
    let env = TestEnv::new();
    let pt = env
        .add_ready(
            json!({"name":"Adapt PT","manufacturer":"Brother","model":"PT-P950NW","adapter":"brother_raster","endpoint":"tcp://127.0.0.1:19301","media_width_mm":24,"enabled":true}),
            brother_pt_cap(0x70, 24, 0x01),
        )
        .await;
    let pt_nonlam = env
        .add_ready(
            json!({"name":"Adapt PT NonLam","manufacturer":"Brother","model":"PT-P950NW","adapter":"brother_raster","endpoint":"tcp://127.0.0.1:19302","media_width_mm":24,"enabled":true}),
            brother_pt_cap(0x70, 24, 0x03),
        )
        .await;
    let epson = env
        .add_ready(
            json!({"name":"Adapt Epson","manufacturer":"Epson","model":"LW-Z5000","adapter":"epson_labelworks","endpoint":"tcp://127.0.0.1:9100","media_width_mm":24,"enabled":true}),
            epson_cap("LW-Z5000", 5, 0),
        )
        .await;
    let ql = env
        .add_ready(
            json!({"name":"Adapt QL","manufacturer":"Brother","model":"QL-820NWB","adapter":"brother_ql","endpoint":"tcp://127.0.0.1:19304","media_width_mm":62,"enabled":true}),
            ql_cap("QL-820NWB", "62"),
        )
        .await;
    let ql2 = env
        .add_ready(
            json!({"name":"Adapt QL2","manufacturer":"Brother","model":"QL-2150NWB","adapter":"brother_ql2","endpoint":"tcp://127.0.0.1:19305","media_width_mm":62,"enabled":true}),
            ql2_cap("QL-2150NWB", "62"),
        )
        .await;
    let fbpl = env
        .add_ready(
            json!({"name":"Adapt FBPL","manufacturer":"Brother","model":"TD-4420TN","adapter":"brother_fbpl","endpoint":"tcp://127.0.0.1:19306","enabled":true}),
            fbpl_cap("TD-4420TN"),
        )
        .await;
    let tdrj = env
        .add_ready(
            json!({"name":"Adapt TDRJ","manufacturer":"Brother","model":"TD-4550DNWB","adapter":"brother_tdrj","endpoint":"tcp://127.0.0.1:19307","enabled":true}),
            tdrj_cap("TD-4550DNWB"),
        )
        .await;
    let vc500w = env
        .add_ready(
            json!({"name":"Adapt VC500W","manufacturer":"Brother","model":"VC-500W","adapter":"brother_vc500w","endpoint":"tcp://127.0.0.1:19308","media_width_mm":50,"enabled":true}),
            vc500w_cap(),
        )
        .await;

    // 1. Auto-configuration repairs full cross-family payloads across all 7 families.
    for printer in [&pt, &epson, &ql, &ql2, &fbpl, &tdrj, &vc500w] {
        let (_, caps) = env
            .call(
                Method::GET,
                &format!("/api/printers/{}/print-capabilities", printer.id),
                None,
            )
            .await;
        let mut polluted = caps["default_settings"].clone();
        if printer.config.adapter != models::ADAPTER_EPSON_LABELWORKS {
            polluted["drop_stop"] = json!(true);
            polluted["die_cut_width_offset"] = json!(2);
            polluted["acknowledge_media_recommendations"] = json!(true);
            polluted["pre_print_cut"] = json!(false);
        }
        if printer.config.adapter != models::ADAPTER_BROTHER_FBPL {
            polluted["rfid_media"] = json!(true);
            polluted["fbpl_quality"] = json!("optimum");
            polluted["speed_ips"] = json!("4");
        }
        if printer.config.adapter != models::ADAPTER_BROTHER_VC500W {
            polluted["brightness"] = json!(2);
            polluted["color_balance"] = json!([1, -1, 2]);
        }
        if printer.config.adapter != models::ADAPTER_BROTHER_QL2 {
            polluted["custom_record"] = json!("LEGACY");
        }
        if printer.config.adapter == models::ADAPTER_BROTHER_RASTER {
            polluted["density"] = json!(3);
        }
        if printer.config.adapter == models::ADAPTER_BROTHER_QL {
            polluted["half_cut"] = json!(true);
            polluted["chain_print"] = json!(true);
            polluted["expected_media_type"] = json!(1);
        }
        if printer.config.adapter == models::ADAPTER_EPSON_LABELWORKS {
            polluted["margin_mm"] = json!(4.0);
            polluted["peeler"] = json!(true);
        }
        if printer.config.adapter == models::ADAPTER_BROTHER_FBPL {
            polluted["rfid_media"] = json!(true);
            polluted["half_cut"] = json!(true);
        }

        let (st, cfg) = env
            .call(
                Method::POST,
                &format!("/api/printers/{}/print-configuration", printer.id),
                Some(json!({"source": "current", "settings": polluted})),
            )
            .await;
        assert_eq!(
            st,
            StatusCode::OK,
            "{} auto-config: {cfg}",
            printer.config.adapter
        );
        assert_eq!(
            cfg["apply_allowed"], true,
            "{} auto-config blocked: {cfg}",
            printer.config.adapter
        );
        let page = png_b64_for_profile(&caps);
        let (pst, prev) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": printer.id,
                    "pages_base64": [page],
                    "copies": 1,
                    "settings": cfg["proposed_settings"],
                })),
            )
            .await;
        assert_eq!(
            pst,
            StatusCode::OK,
            "{} preview after auto-config failed: {prev}",
            printer.config.adapter
        );
    }

    // 2. Legacy `printer_print_preferences` with residual unsupported options adapt cleanly on read.
    {
        let conn = rusqlite::Connection::open(&env.db_path).unwrap();
        let seed_pref = |printer: &Printer, settings: PrintSettings| {
            let pref = PrintPreference {
                settings,
                adapter: printer.config.adapter.clone(),
                model: printer.config.model.clone(),
                media_width_mm: printer.config.media_width_mm,
            };
            conn.execute(
                "INSERT OR REPLACE INTO printer_print_preferences(printer_id,data,job_id,updated_at) VALUES(?1,?2,'legacy-pref',100)",
                rusqlite::params![printer.id, serde_json::to_string(&pref).unwrap()],
            )
            .unwrap();
        };
        let mut pt_pref = print_profiles::defaults(&pt).unwrap();
        pt_pref.density = Some(3);
        pt_pref.drop_stop = true;
        pt_pref.rfid_media = Some(true);
        seed_pref(&pt, pt_pref);

        let mut epson_pref = print_profiles::defaults(&epson).unwrap();
        epson_pref.chain_print = true;
        epson_pref.margin_mm = Some(5.0);
        epson_pref.custom_record = Some("old".into());
        seed_pref(&epson, epson_pref);

        let mut ql_pref = print_profiles::defaults(&ql).unwrap();
        ql_pref.half_cut = true;
        ql_pref.expected_media_type = Some(1);
        seed_pref(&ql, ql_pref);

        let mut fbpl_pref = print_profiles::defaults(&fbpl).unwrap();
        fbpl_pref.rfid_media = Some(true);
        fbpl_pref.peeler = Some(true);
        seed_pref(&fbpl, fbpl_pref);
    }
    for printer in [&pt, &epson, &ql, &fbpl] {
        let (st, caps) = env
            .call(
                Method::GET,
                &format!("/api/printers/{}/print-capabilities", printer.id),
                None,
            )
            .await;
        assert_eq!(st, StatusCode::OK);
        let last_used = &caps["last_used_settings"];
        assert!(
            last_used.is_object(),
            "{} missing last_used_settings",
            printer.config.adapter
        );
        let page = png_b64_for_profile(&caps);
        let (pst, prev) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": printer.id,
                    "pages_base64": [page],
                    "copies": 1,
                    "settings": last_used,
                })),
            )
            .await;
        assert_eq!(
            pst,
            StatusCode::OK,
            "{} cleaned last_used_settings must preview cleanly: {prev}",
            printer.config.adapter
        );
    }

    // 3. Legacy queued job preflight adapts foreign options while keeping media safety checks.
    let pt_prof = print_profiles::profile(&pt, &print_profiles::defaults(&pt).unwrap()).unwrap();
    let pt_payload =
        native_payload::pack(&[png_bytes(300, pt_prof.printable_height_points)]).unwrap();
    let pt_sig = print_profiles::media_signature(&pt).unwrap();
    let mut legacy_pt_settings = print_profiles::defaults(&pt).unwrap();
    legacy_pt_settings.density = Some(3);
    legacy_pt_settings.drop_stop = true;
    legacy_pt_settings.acknowledge_media_recommendations = true;
    let legacy_queued = Job {
        id: "legacy-queued-pt".into(),
        printer_id: pt.id.clone(),
        name: "Legacy PT".into(),
        document_format: native_payload::MIME.into(),
        copies: 1,
        status: "queued".into(),
        created_at: 1,
        updated_at: 1,
        remote_job_id: None,
        detail: None,
        payload_sha256: "synthetic".into(),
        payload_bytes: pt_payload.len(),
        target_fingerprint: pt.config.target_fingerprint(),
        recovery: None,
        native: Some(NativeJob {
            settings: legacy_pt_settings,
            source_pages: 1,
            output_pages: 1,
            codec_version: 1,
            media_signature: pt_sig.clone(),
            assignment: None,
            batch: None,
            confirmed_pages: None,
            recovery: None,
            source_ref: None,
            tiled: false,
        }),
        priority: 50,
        queue_order: 1,
        batch_id: None,
    };
    native_api::validate_queued(&pt, &legacy_queued, &pt_payload).unwrap();

    let mut unsafe_job = legacy_queued.clone();
    unsafe_job.printer_id = pt_nonlam.id.clone();
    unsafe_job.target_fingerprint = pt_nonlam.config.target_fingerprint();
    let nonlam_sig = print_profiles::media_signature(&pt_nonlam).unwrap();
    unsafe_job.native.as_mut().unwrap().media_signature = nonlam_sig;
    unsafe_job
        .native
        .as_mut()
        .unwrap()
        .settings
        .expected_media_type = Some(0x03);
    unsafe_job.native.as_mut().unwrap().settings.half_cut = true;
    assert!(native_api::validate_queued(&pt_nonlam, &unsafe_job, &pt_payload).is_err());

    // 4. Legacy `needs_review` job with residual foreign options recovers cleanly via HTTP API.
    let mut legacy_failed = legacy_queued;
    legacy_failed.id = "legacy-needs-review-pt".into();
    legacy_failed.status = "needs_review".into();
    legacy_failed.detail = Some("网络中断".into());
    legacy_failed.native.as_mut().unwrap().confirmed_pages = Some(0);
    {
        let conn = rusqlite::Connection::open(&env.db_path).unwrap();
        conn.execute(
            "INSERT INTO jobs(id,printer_id,status,created_at,updated_at,data,payload,idem,fingerprint,priority,queue_order,batch_id) \
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,50,1,NULL)",
            rusqlite::params![
                legacy_failed.id,
                legacy_failed.printer_id,
                legacy_failed.status,
                legacy_failed.created_at,
                legacy_failed.updated_at,
                serde_json::to_string(&legacy_failed).unwrap(),
                pt_payload,
                "legacy-needs-review-idem",
                "legacy-needs-review-fp",
            ],
        )
        .unwrap();
    }
    let (rst, rec) = env
        .call(
            Method::GET,
            "/api/jobs/legacy-needs-review-pt/recovery",
            None,
        )
        .await;
    assert_eq!(rst, StatusCode::OK, "{rec}");
    assert_eq!(rec["can_recover"], true, "{rec}");
    assert_eq!(rec["original_printer"]["can_retry"], true, "{rec}");

    let (exec_st, exec_body) = env
        .call(
            Method::POST,
            "/api/jobs/legacy-needs-review-pt/recover",
            Some(json!({
                "action": "retry",
                "resume_from_page": 1,
                "confirmed_pages": 0,
                "idempotency_key": "recover-legacy-pt-0001",
            })),
        )
        .await;
    assert_eq!(exec_st, StatusCode::CREATED, "{exec_body}");
    assert!(exec_body["continuation_job"]["native"]["settings"]["density"].is_null());
    assert_eq!(
        exec_body["continuation_job"]["native"]["settings"]["drop_stop"],
        false
    );

    // 5. Print pool WidthAndColor candidate adaptation drops foreign options while keeping media safety.
    let mut pt_base = print_profiles::defaults(&pt).unwrap();
    pt_base.half_cut = true;
    pt_base.chain_print = true;
    let adapted_epson =
        scheduling::candidate_settings(&epson, &pt_base, SchedulingStrategy::WidthAndColor);
    assert!(!adapted_epson.chain_print);
    assert!(adapted_epson.margin_mm.is_none());
    assert!(adapted_epson.half_cut);

    let pool_plan = scheduling::evaluate(EvaluationInput {
        reference: &pt,
        settings: &pt_base,
        confirmed_signature: pt_sig.as_deref().unwrap(),
        printers: &[pt.clone(), pt_nonlam.clone()],
        loads: &BTreeMap::new(),
        frozen: None,
        strategy: SchedulingStrategy::WidthAndColor,
        at: label_printer_platform::model::now(),
    })
    .unwrap();
    let nonlam_cand = pool_plan
        .candidates
        .iter()
        .find(|c| c.printer_id == pt_nonlam.id)
        .unwrap();
    assert!(
        !nonlam_cand.eligible,
        "non-laminated PT candidate must stay ineligible when half_cut=true"
    );
}

#[tokio::test]
async fn frontend_7x7_family_switch_accepted_by_backend() {
    let env = TestEnv::new();
    let specs = add_all_family_printers(&env).await;
    let keys: Vec<&str> = specs.iter().map(|(k, _)| *k).collect();
    let printers: BTreeMap<&str, label_printer_platform::model::Printer> =
        specs.into_iter().collect();
    let mut caps_map = serde_json::Map::new();
    let mut sources_map = serde_json::Map::new();
    for &key in &keys {
        let p = &printers[key];
        let (st, caps) = env
            .call(
                Method::GET,
                &format!("/api/printers/{}/print-capabilities", p.id),
                None,
            )
            .await;
        assert_eq!(st, StatusCode::OK, "capabilities failed for {key}: {caps}");
        sources_map.insert(key.into(), populated_source_settings(key, &caps));
        caps_map.insert(key.into(), caps);
    }

    let pairs = run_frontend_adapt_matrix(&keys, &sources_map, &caps_map);
    assert_eq!(pairs.len(), 64, "expected 8x8 (7x7 families + RFID FBPL)");

    for (from, to, adapted_val) in pairs {
        let dst = &printers[to.as_str()];
        let settings: PrintSettings =
            serde_json::from_value(adapted_val.clone()).unwrap_or_else(|e| {
                panic!("{from} -> {to}: invalid PrintSettings JSON: {e}\n{adapted_val}")
            });
        let (_resolved_settings, resolved_profile) = print_profiles::resolve(dst, settings)
            .unwrap_or_else(|e| {
                panic!("{from} -> {to}: resolve rejected adapted settings: {e}\n{adapted_val}")
            });
        let png = png_b64_for_resolved_profile(&resolved_profile);
        let (st, body) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": dst.id,
                    "pages_base64": [png],
                    "copies": 1,
                    "settings": adapted_val,
                })),
            )
            .await;
        assert_eq!(
            st,
            StatusCode::OK,
            "{from} -> {to}: /api/print/preview rejected frontend-adapted settings ({st}): {body}\nsettings={adapted_val}"
        );
    }
}
