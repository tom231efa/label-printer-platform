//! Platform-level scheduling, pool splitting, dynamic copies, recovery, and cancel/resend
//! integration tests for Epson LabelWorks `pre_print_cut`.
#[allow(dead_code)]
mod unsupported_options_fixtures;

use axum::http::{Method, StatusCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, GrayImage, ImageFormat, Luma};
use label_printer_platform::{
    native_api, native_payload, print_profiles,
    print_settings::{CutMode, NativeJob, PrintMode, PrintSettings},
    protocol::epson,
    scheduling::{self, SchedulingStrategy},
};
use serde_json::{Value, json};
use std::io::Cursor;
use unsupported_options_fixtures::{TestEnv, brother_pt_cap, epson_cap};

fn luma_png_with_margins(width: u32, height: u32, lead_blank: u32, trail_blank: u32) -> Vec<u8> {
    let mut img = GrayImage::from_pixel(width, height, Luma([255]));
    let x0 = lead_blank.min(width);
    let x1 = width.saturating_sub(trail_blank).max(x0);
    for y in 0..height {
        for x in x0..x1 {
            img.put_pixel(x, y, Luma([0]));
        }
    }
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

fn epson_cap_colored(model: &str, width_code: u8, tr: u8) -> Value {
    let mut cap = epson_cap(model, width_code, tr);
    if let Some(rf) = cap["raw_fields"].as_object_mut() {
        // T8S = 0x07 -> tape=7 (White), text=0x00 (Black) on extended-status Epson models.
        rf.insert("T8S".into(), json!(0x07));
    }
    cap
}

#[tokio::test]
async fn pool_splitting_dynamic_copies_recovery_and_cancel_resend_preserve_pre_print_cut() {
    let env = TestEnv::new();
    let z5_a = env
        .add_ready(
            json!({"name":"Z5000-A","manufacturer":"Epson","model":"LW-Z5000","adapter":"epson_labelworks","endpoint":"tcp://127.0.0.1:9100","media_width_mm":24,"enabled":true}),
            epson_cap_colored("LW-Z5000", 5, 0),
        )
        .await;
    let z5_b = env
        .add_ready(
            json!({"name":"Z5000-B","manufacturer":"Epson","model":"LW-Z5000","adapter":"epson_labelworks","endpoint":"tcp://127.0.0.2:9100","media_width_mm":24,"enabled":true}),
            epson_cap_colored("LW-Z5000", 5, 0),
        )
        .await;
    let lw1000p = env
        .add_ready(
            json!({"name":"LW-1000P","manufacturer":"Epson","model":"LW-1000P","adapter":"epson_labelworks","endpoint":"tcp://127.0.0.3:9100","media_width_mm":24,"enabled":true}),
            epson_cap("LW-1000P", 5, 0),
        )
        .await;
    let pt = env
        .add_ready(
            json!({"name":"PT-P950NW","manufacturer":"Brother","model":"PT-P950NW","adapter":"brother_raster","endpoint":"tcp://127.0.0.1:19434","media_width_mm":24,"enabled":true}),
            brother_pt_cap(0x70, 24, 1),
        )
        .await;

    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let solid = luma_png_with_margins(200, h, 0, 0);
    let pages_b64 = vec![
        STANDARD.encode(&solid),
        STANDARD.encode(&solid),
        STANDARD.encode(&solid),
        STANDARD.encode(&solid),
    ];
    let pt_prof = print_profiles::profile(&pt, &print_profiles::defaults(&pt).unwrap()).unwrap();
    let pt_solid = luma_png_with_margins(200, pt_prof.printable_height_points, 0, 0);
    let pt_pages_b64 = vec![
        STANDARD.encode(&pt_solid),
        STANDARD.encode(&pt_solid),
        STANDARD.encode(&pt_solid),
        STANDARD.encode(&pt_solid),
    ];

    let off_settings = PrintSettings {
        mode: PrintMode::Fast,
        density: Some(0),
        cut_mode: CutMode::EachLabel,
        pre_print_cut: Some(false),
        ..Default::default()
    };

    // 1. Cross-vendor candidate adaptation: Brother drops pre_print_cut, Epson keeps Some(false).
    let pt_adapted =
        scheduling::candidate_settings(&pt, &off_settings, SchedulingStrategy::WidthAndColor);
    assert_eq!(pt_adapted.pre_print_cut, None);
    let epson_adapted =
        scheduling::candidate_settings(&lw1000p, &off_settings, SchedulingStrategy::WidthAndColor);
    assert_eq!(epson_adapted.pre_print_cut, Some(false));

    // 2. Cross-vendor Epson (LW-Z5000, pre_print_cut=false -> 60 dots pad) + Brother PT split preview:
    // Epson segment gets 60-dot leading pad; Brother segment drops pre_print_cut and has 0 pad.
    let pt_var_settings = print_profiles::defaults(&pt).unwrap();
    let (st_x, prev_x) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": z5_a.id,
                "candidate_printer_ids": [z5_a.id, pt.id],
                "scheduling_strategy": "width_and_color",
                "split": true,
                "pages_base64": pages_b64,
                "copies": 1,
                "settings": off_settings,
                "variants": [{
                    "variant_id": "brother_pt",
                    "representative_printer_id": pt.id,
                    "settings": pt_var_settings,
                    "pages_base64": pt_pages_b64,
                }],
            })),
        )
        .await;
    assert_eq!(st_x, StatusCode::OK, "{prev_x}");
    assert_eq!(prev_x["split_plan"]["split_active"], true, "{prev_x}");
    let segs = prev_x["split_plan"]["segments"].as_array().unwrap();
    assert_eq!(segs.len(), 2);
    for seg in segs {
        let pid = seg["printer_id"].as_str().unwrap();
        let pads = seg["leading_pad_dots"].as_array().unwrap();
        if pid == z5_a.id {
            assert_eq!(pads[0].as_u64().unwrap(), 60, "{seg}");
            assert_eq!(pads[1].as_u64().unwrap(), 0, "{seg}");
            assert_eq!(seg["effective_settings"]["pre_print_cut"], false);
        } else {
            assert_eq!(pid, pt.id);
            assert_eq!(pads, &vec![json!(0), json!(0)], "{seg}");
            assert!(seg["effective_settings"].get("pre_print_cut").is_none());
        }
    }
    // Also verify 10 mm model (LW-1000P, 360 dpi) gets 142-dot leading pad on preview.
    let h360 = epson::printable_height(epson::profile("LW-1000P").unwrap(), 24).unwrap();
    let solid360 = luma_png_with_margins(200, h360, 0, 0);
    let (st_1000p, prev_1000p) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": lw1000p.id,
                "pages_base64": [STANDARD.encode(&solid360)],
                "copies": 1,
                "settings": off_settings,
            })),
        )
        .await;
    assert_eq!(st_1000p, StatusCode::OK, "{prev_1000p}");
    assert_eq!(prev_1000p["leading_pad_dots"], json!([142]));

    // 3. Homogeneous Epson split enqueue + dynamic copies enqueue preserve pre_print_cut=false per job.
    let (st_hom, prev_hom) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": z5_a.id,
                "candidate_printer_ids": [z5_a.id, z5_b.id],
                "scheduling_strategy": "model_and_media",
                "split": true,
                "pages_base64": pages_b64,
                "copies": 1,
                "settings": off_settings,
            })),
        )
        .await;
    assert_eq!(st_hom, StatusCode::OK, "{prev_hom}");
    let (cst, created) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": z5_a.id,
                "name": "Split PreCut Off",
                "pages_base64": pages_b64,
                "copies": 1,
                "settings": off_settings,
                "media_signature": prev_hom["media_signature"],
                "target_fingerprint": prev_hom["target_fingerprint"],
                "dispatch_mode": "pool",
                "candidate_targets": prev_hom["scheduling"]["targets"],
                "scheduling_strategy": "model_and_media",
                "split": true,
                "idempotency_key": "epson-split-precut-0001",
            })),
        )
        .await;
    assert_eq!(cst, StatusCode::CREATED, "{created}");
    let split_jobs = created["jobs"].as_array().unwrap();
    assert_eq!(split_jobs.len(), 2);
    for job in split_jobs {
        assert_eq!(job["native"]["settings"]["pre_print_cut"], false);
    }

    // Dynamic copies batch (copies=4 across 2 homogeneous Epsons).
    let (dst_p, prev_dyn) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": z5_a.id,
                "candidate_printer_ids": [z5_a.id, z5_b.id],
                "scheduling_strategy": "model_and_media",
                "pages_base64": [STANDARD.encode(&solid)],
                "copies": 4,
                "settings": off_settings,
            })),
        )
        .await;
    assert_eq!(dst_p, StatusCode::OK, "{prev_dyn}");
    let (dst_c, dyn_created) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": z5_a.id,
                "name": "Dynamic Copies PreCut Off",
                "pages_base64": [STANDARD.encode(&solid)],
                "copies": 4,
                "settings": off_settings,
                "media_signature": prev_dyn["media_signature"],
                "target_fingerprint": prev_dyn["target_fingerprint"],
                "dispatch_mode": "pool",
                "candidate_targets": prev_dyn["scheduling"]["targets"],
                "scheduling_strategy": "model_and_media",
                "idempotency_key": "epson-dynamic-precut-0001",
            })),
        )
        .await;
    assert_eq!(dst_c, StatusCode::CREATED, "{dyn_created}");
    assert_eq!(
        dyn_created["job"]["native"]["settings"]["pre_print_cut"],
        false
    );

    // 4. Recovery (`retry` and `switch_printer`) preserves `pre_print_cut: false` and validates cleanly.
    let job_payload = native_payload::pack(&[solid.clone(), solid.clone(), solid.clone()]).unwrap();
    let z5_sig = print_profiles::media_signature(&z5_a).unwrap();
    let mut every2_off = off_settings.clone();
    every2_off.cut_mode = CutMode::EveryN;
    every2_off.cut_every_n = Some(2);
    let seed_failed = |id: &str| {
        let j = label_printer_platform::model::Job {
            id: id.into(),
            printer_id: z5_a.id.clone(),
            name: "Recover PreCut".into(),
            document_format: native_payload::MIME.into(),
            copies: 1,
            status: "needs_review".into(),
            created_at: 1,
            updated_at: 1,
            remote_job_id: None,
            detail: Some("网络中断".into()),
            payload_sha256: "synthetic".into(),
            payload_bytes: job_payload.len(),
            target_fingerprint: z5_a.config.target_fingerprint(),
            recovery: None,
            native: Some(NativeJob {
                settings: every2_off.clone(),
                source_pages: 3,
                output_pages: 3,
                codec_version: 1,
                media_signature: z5_sig.clone(),
                assignment: None,
                batch: None,
                confirmed_pages: Some(1),
                recovery: None,
                source_ref: None,
                tiled: false,
            }),
            priority: 50,
            queue_order: 1,
            batch_id: None,
        };
        let conn = rusqlite::Connection::open(&env.db_path).unwrap();
        conn.execute(
            "INSERT INTO jobs(id,printer_id,status,created_at,updated_at,data,payload,idem,fingerprint,priority,queue_order,batch_id) \
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,50,1,NULL)",
            rusqlite::params![
                j.id,
                j.printer_id,
                j.status,
                j.created_at,
                j.updated_at,
                serde_json::to_string(&j).unwrap(),
                job_payload,
                format!("idem-{id}"),
                format!("fp-{id}"),
            ],
        )
        .unwrap();
    };

    seed_failed("recover-retry-precut");
    let (rst, rbody) = env
        .call(
            Method::POST,
            "/api/jobs/recover-retry-precut/recover",
            Some(json!({
                "action": "retry",
                "resume_from_page": 2,
                "confirmed_pages": 1,
                "idempotency_key": "recover-retry-precut-0001",
            })),
        )
        .await;
    assert_eq!(rst, StatusCode::CREATED, "{rbody}");
    assert_eq!(
        rbody["continuation_job"]["native"]["settings"]["pre_print_cut"],
        false
    );
    assert_eq!(
        rbody["continuation_job"]["native"]["settings"]["cut_first_group_n"],
        1
    );

    seed_failed("recover-switch-precut");
    let (sst, sbody) = env
        .call(
            Method::POST,
            "/api/jobs/recover-switch-precut/recover",
            Some(json!({
                "action": "switch_printer",
                "target_printer_id": z5_b.id,
                "resume_from_page": 2,
                "confirmed_pages": 1,
                "idempotency_key": "recover-switch-precut-0001",
            })),
        )
        .await;
    assert_eq!(sst, StatusCode::CREATED, "{sbody}");
    assert_eq!(
        sbody["continuation_job"]["native"]["settings"]["pre_print_cut"],
        false
    );
    let cont_id = sbody["continuation_job"]["id"].as_str().unwrap();
    let cont_job = env.state.store.job(cont_id).unwrap().unwrap();
    let cont_payload = env.state.store.job_payload(cont_id).unwrap();
    native_api::validate_queued(&z5_b, &cont_job, &cont_payload).unwrap();

    // 5. Cancel + resend with flipped `pre_print_cut` (false -> true) has zero cross-job state leakage.
    let (fst_prev, fprev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": z5_a.id,
                "pages_base64": [STANDARD.encode(&solid)],
                "copies": 1,
                "settings": off_settings,
            })),
        )
        .await;
    assert_eq!(fst_prev, StatusCode::OK);
    let (fst_job, job1) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": z5_a.id,
                "name": "Job1 PreCut Off",
                "pages_base64": [STANDARD.encode(&solid)],
                "copies": 1,
                "settings": off_settings,
                "media_signature": fprev["media_signature"],
                "target_fingerprint": fprev["target_fingerprint"],
                "idempotency_key": "epson-cancel-resend-0001",
            })),
        )
        .await;
    assert_eq!(fst_job, StatusCode::CREATED, "{job1}");
    let job1_id = job1["job"]["id"].as_str().unwrap();
    let (cst_cancel, _) = env
        .call(Method::POST, &format!("/api/jobs/{job1_id}/cancel"), None)
        .await;
    assert_eq!(cst_cancel, StatusCode::OK);

    let mut on_settings = off_settings.clone();
    on_settings.pre_print_cut = Some(true);
    let (snd_job, job2) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": z5_a.id,
                "name": "Job2 PreCut On",
                "pages_base64": [STANDARD.encode(&solid)],
                "copies": 1,
                "settings": on_settings,
                "media_signature": fprev["media_signature"],
                "target_fingerprint": fprev["target_fingerprint"],
                "idempotency_key": "epson-cancel-resend-0002",
            })),
        )
        .await;
    assert_eq!(snd_job, StatusCode::CREATED, "{job2}");
    assert_eq!(job2["job"]["native"]["settings"]["pre_print_cut"], true);
}
