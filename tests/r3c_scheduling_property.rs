//! Expanded randomized property tests for r3c-fix-scheduling covering:
//! 1. Mixed media (standard tape + self-laminating tape) printable-area matching & ink masking
//! 2. Brother VC-500W over `agent://` (portrait + landscape geometry length & 10 MB RGB+XML budget)
//! 3. Brother compressed high-copy (`PT-E550W` over `agent://`, compressible & incompressible)
//! 4. High-copy recovery interrupted mid-set / mid-group (collated & uncollated, fixed & pool)
#[allow(dead_code)]
mod r3b_scheduling_helpers;
#[allow(dead_code)]
mod unsupported_options_fixtures;

use axum::http::{Method, StatusCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, GrayImage, ImageFormat, Luma, Rgb, RgbImage};
use label_printer_platform::{
    model::Printer,
    native_payload, print_profiles,
    print_settings::output_order,
    protocol::{brother, brother_vc500w, epson},
};
use r3b_scheduling_helpers::{add_epson, b64_luma, encode_queued_epson, epson_cap_colored};
use serde_json::{Value, json};
use std::io::Cursor;
use unsupported_options_fixtures::{TestEnv, brother_pt_cap, epson_cap};

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn range(&mut self, max_exclusive: usize) -> usize {
        (self.next_u64() as usize) % max_exclusive
    }

    fn bool(&mut self) -> bool {
        (self.next_u64() & 1) == 1
    }
}

fn encode_png_b64(img: DynamicImage) -> String {
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png).unwrap();
    STANDARD.encode(out.into_inner())
}

fn png_with_ink_band(width: u32, height: u32, y_start: u32, y_end: u32) -> String {
    let mut img = GrayImage::from_pixel(width, height, Luma([255]));
    for y in y_start.min(height)..y_end.min(height) {
        for x in 10..60.min(width) {
            img.put_pixel(x, y, Luma([0]));
        }
    }
    encode_png_b64(DynamicImage::ImageLuma8(img))
}

fn solid_rgb_png_b64(width: u32, height: u32) -> String {
    encode_png_b64(DynamicImage::ImageRgb8(RgbImage::from_pixel(
        width,
        height,
        Rgb([30, 110, 210]),
    )))
}

fn incompressible_mono_png_b64(width: u32, height: u32) -> String {
    let img = GrayImage::from_fn(width, height, |x, y| {
        let mut v = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA6B);
        v ^= v >> 13;
        v = v.wrapping_mul(0xC2B2_AE35);
        v ^= v >> 16;
        Luma([if (v & 1) == 0 { 0 } else { 255 }])
    });
    encode_png_b64(DynamicImage::ImageLuma8(img))
}

fn queued_job_widths(env: &TestEnv, id: &str) -> Vec<u32> {
    let job = env.state.store.job(id).unwrap().unwrap();
    let raw = env.state.store.job_payload(id).unwrap();
    let unpacked = native_payload::unpack(&raw).unwrap();
    let ws: Vec<u32> = unpacked
        .iter()
        .map(|b| image::load_from_memory(b).unwrap().width())
        .collect();
    let order = output_order(
        unpacked.len(),
        job.copies as u16,
        &job.native.as_ref().unwrap().settings,
    )
    .unwrap();
    order.into_iter().map(|i| ws[i]).collect()
}

fn vc500w_25mm_cap() -> Value {
    let cfg_xml = concat!(
        r#"<?xml version="1.0" encoding="UTF-8"?><config>"#,
        "<model_name>VC-500W</model_name><serial_number>SNVC500WPROP</serial_number>",
        "<fw_version_number>2025060100</fw_version_number><wlan0_mac_address>02:00:00:00:00:77</wlan0_mac_address>",
        "<crossweb_dpi>313</crossweb_dpi><maxprintsize>432</maxprintsize><idle_off_timeout>60</idle_off_timeout>",
        "<user_speed>normal</user_speed><tab_length_mm>10</tab_length_mm><tracking_width_offset>0</tracking_width_offset>",
        "<fullcut_trim>-1</fullcut_trim><kisscut_trim_lead>2</kisscut_trim_lead><kisscut_trim_trail>-2</kisscut_trim_trail>",
        "<cutmode>full</cutmode><brightness>0</brightness><color_balance_red>0</color_balance_red>",
        "<color_balance_green>0</color_balance_green><color_balance_blue>0</color_balance_blue>",
        "<media_feature><cassette_type>1</cassette_type><cassette_sn>CASS25</cassette_sn>",
        "<width_inches>1.0</width_inches><media_id>CZ1004001</media_id><media_length_initial>197</media_length_initial>",
        "<tape_lane_id>LANE1</tape_lane_id><adhesive>standard</adhesive><topcoat>gloss</topcoat></media_feature>",
        "<media_modes><media_mode><mode>vivid</mode><speed>0</speed><lpi>313</lpi></media_mode>",
        "<media_mode><mode>color</mode><speed>1</speed><lpi>313</lpi></media_mode></media_modes></config>",
    );
    let status_xml = concat!(
        r#"<?xml version="1.0" encoding="UTF-8"?><status>"#,
        "<print_state>IDLE</print_state><print_job_stage>READY FOR PRINT</print_job_stage>",
        "<print_job_error>NONE</print_job_error><remain>120</remain><print_line>0</print_line><print_num>0</print_num></status>",
    );
    let cfg = brother_vc500w::parse_config_xml(cfg_xml.as_bytes()).unwrap();
    let status = brother_vc500w::parse_status_xml(status_xml.as_bytes()).unwrap();
    let mut cap = serde_json::to_value(&status).unwrap();
    cap["config"] = serde_json::to_value(&cfg).unwrap();
    cap
}

async fn add_z5000(env: &TestEnv, name: &str, ep: &str, cap: Value) -> Printer {
    add_epson(env, name, "LW-Z5000", ep, 24, cap).await
}

/// Property 1: Mixed media (standard tape `TR=0` + self-laminating `TR=16`) randomized suite.
#[tokio::test]
async fn property_mixed_standard_and_self_laminating_media() {
    let mut rng = Rng::new(0xC301_2026_51A7_0001);
    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let mut rejected_masked = 0usize;
    let mut accepted_split = 0usize;

    for idx in 0..24usize {
        let env = TestEnv::new();
        let std_p = add_z5000(
            &env,
            "Z5000-PropStd",
            "tcp://127.0.0.221:9100",
            epson_cap_colored("LW-Z5000", 5, 0),
        )
        .await;
        let lam_p = add_z5000(
            &env,
            "Z5000-PropLam",
            "tcp://127.0.0.222:9100",
            epson_cap_colored("LW-Z5000", 5, 16),
        )
        .await;

        let masked_only = idx % 3 == 0;
        let n_pages = 2 + rng.range(3);
        let copies = if idx % 4 == 0 { 2 } else { 1 };
        let split = copies == 1;
        let reverse = rng.bool();
        let pre_cut = rng.bool();

        let pages: Vec<String> = (0..n_pages)
            .map(|p| {
                let w = 220 + (p as u32) * 20;
                if masked_only {
                    // Ink exclusively in the self-lam masked band (rows 108..135).
                    png_with_ink_band(w, h, 108, 135)
                } else {
                    // Ink safely inside printable rows (rows 20..60).
                    png_with_ink_band(w, h, 20, 60)
                }
            })
            .collect();

        let settings = json!({
            "mode": "fast", "density": 0, "cut_mode": "each_label",
            "reverse_order": reverse, "pre_print_cut": pre_cut,
        });
        let (pst, prev) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": std_p.id,
                    "candidate_printer_ids": [std_p.id, lam_p.id],
                    "scheduling_strategy": "width_and_color",
                    "pages_base64": &pages,
                    "copies": copies,
                    "settings": &settings,
                    "split": split,
                    "variants": [{
                        "variant_id": "v_lam",
                        "representative_printer_id": lam_p.id,
                        "settings": &settings,
                        "pages_base64": &pages,
                    }],
                })),
            )
            .await;
        assert_eq!(pst, StatusCode::OK, "case {idx}: {prev}");

        let lam_cand = prev["scheduling"]["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["printer_id"] == lam_p.id)
            .unwrap();
        if masked_only {
            assert_eq!(
                lam_cand["eligible"], false,
                "case {idx}: self-lam must be ineligible when all ink lies in masked band: {prev}"
            );
            rejected_masked += 1;
            continue;
        }
        assert_eq!(lam_cand["eligible"], true, "case {idx}: {prev}");

        let v_lam_settings = prev["variants"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["variant_id"] == "v_lam")
            .unwrap()["effective_settings"]
            .clone();
        let mut submit = json!({
            "printer_id": std_p.id,
            "name": format!("prop-mix-{idx}"),
            "pages_base64": &pages,
            "copies": copies,
            "settings": prev["effective_settings"],
            "dispatch_mode": "pool",
            "scheduling_strategy": "width_and_color",
            "candidate_targets": prev["scheduling"]["targets"],
            "media_signature": prev["media_signature"],
            "target_fingerprint": prev["target_fingerprint"],
            "plan_fingerprint": prev["plan_fingerprint"],
            "idempotency_key": format!("r3c-prop-mix-{idx}"),
            "variants": [{
                "variant_id": "v_lam",
                "representative_printer_id": lam_p.id,
                "settings": v_lam_settings,
                "pages_base64": &pages,
            }],
        });
        let split_active = prev["split_plan"]["split_active"]
            .as_bool()
            .unwrap_or(false);
        if split_active {
            submit["split"] = json!(true);
            accepted_split += 1;
            for seg in prev["split_plan"]["segments"].as_array().unwrap() {
                if seg["printer_id"] == lam_p.id {
                    assert_eq!(
                        seg["profile"]["media_shape"],
                        json!("self_laminating"),
                        "case {idx}: self-lam segment must carry self_laminating shape: {seg}"
                    );
                } else {
                    assert!(
                        seg["profile"].get("media_shape").is_none_or(Value::is_null),
                        "case {idx}: standard tape segment must not carry self_laminating shape: {seg}"
                    );
                }
            }
        }
        let (jst, created) = env
            .call(Method::POST, "/api/jobs/native", Some(submit))
            .await;
        assert_eq!(jst, StatusCode::CREATED, "case {idx}: {created}");
        let jobs = created["jobs"]
            .as_array()
            .cloned()
            .unwrap_or_else(|| vec![created["job"].clone()]);
        for j in &jobs {
            let pid = j["printer_id"].as_str().unwrap();
            let printer = if pid == lam_p.id { &lam_p } else { &std_p };
            let enc = encode_queued_epson(&env, printer, j["id"].as_str().unwrap());
            assert!(enc.encoded_bytes > 0);
        }
    }
    assert!(rejected_masked >= 6);
    assert!(accepted_split >= 8);
}

/// Property 2: VC-500W over `agent://` randomized portrait & landscape geometry + 10 MB budget.
#[tokio::test]
async fn property_vc500w_via_agent_geometry_and_budget() {
    let mut rng = Rng::new(0xC302_2026_51A7_0002);
    let mut accepted = 0usize;
    let mut rejected_budget = 0usize;

    for idx in 0..20usize {
        let env = TestEnv::new();
        let vc = env
            .add_ready(
                json!({
                    "name": format!("VC500W-Prop-{idx}"),
                    "manufacturer": "Brother",
                    "model": "VC-500W",
                    "adapter": "brother_vc500w",
                    "endpoint": format!("agent://ag_vc_prop_{idx}/usb/vc"),
                    "media_width_mm": 25,
                    "enabled": true,
                }),
                vc500w_25mm_cap(),
            )
            .await;

        let portrait = rng.bool();
        let n_pages = if idx % 4 == 0 { 5 } else { 1 + rng.range(5) };
        let copies = (1 + rng.range(4)) as u16;
        let half_cut = rng.bool();
        let settings = json!({
            "mode": "vivid", "cut_mode": "each_label", "half_cut": half_cut,
        });
        let parsed_settings: label_printer_platform::print_settings::PrintSettings =
            serde_json::from_value(settings.clone()).unwrap();
        let cfg = print_profiles::vc500w_live_config(&vc).unwrap();
        let roll = cfg.loaded_roll().unwrap();
        let mut vc_opts = print_profiles::vc500w_options(&parsed_settings).unwrap();
        vc_opts.copies = copies as u8;
        let resolved_mode = cfg.resolve_mode(vc_opts.mode).unwrap();

        let mut pages = Vec::with_capacity(n_pages);
        let mut specs = Vec::with_capacity(n_pages);
        for p in 0..n_pages {
            let long_side = if idx % 4 == 0 {
                // Deliberately push near/over 10 MB on multi-page jobs.
                2350 + (p as u32) * 10
            } else {
                500 + (rng.range(12) as u32) * 120 + (p as u32) * 5
            };
            let (w, h) = if portrait {
                (325u32, long_side)
            } else {
                (long_side, 325u32)
            };
            pages.push(solid_rgb_png_b64(w, h));
            let (orientation, includes_overprint_bleed) =
                print_profiles::vc500w_infer_page_geometry_hint(
                    w,
                    h,
                    roll,
                    cfg.crossweb_dpi,
                    resolved_mode.lpi,
                );
            specs.push(brother_vc500w::Vc500wPageSpec {
                width: w,
                height: h,
                orientation,
                design_roll: None,
                includes_overprint_bleed,
            });
        }
        let vc_plan = brother_vc500w::plan_job(&cfg, &specs, &vc_opts).unwrap();
        let expected_xml_bytes: usize =
            vc_plan.dispatches.iter().map(|d| d.xml_command.len()).sum();
        let expected_total_bytes = vc_plan.unique_rgb_bytes + expected_xml_bytes;
        let expected_lengths: Vec<f64> = vc_plan
            .pages
            .iter()
            .map(|p| f64::from(p.geometry.dst_height) * 25.4 / f64::from(vc_plan.resolved_mode.lpi))
            .collect();

        let (pst, prev) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": vc.id,
                    "pages_base64": &pages,
                    "copies": copies,
                    "settings": settings,
                })),
            )
            .await;

        if expected_total_bytes > lp_agent_proto::MAX_PAYLOAD_BYTES {
            assert_eq!(
                pst,
                StatusCode::BAD_REQUEST,
                "case {idx}: >10MB RGB+XML ({expected_total_bytes} B) must be rejected: {prev}"
            );
            rejected_budget += 1;
            continue;
        }
        assert_eq!(pst, StatusCode::OK, "case {idx}: {prev}");
        let encoded_bytes = prev["encoded_bytes"].as_u64().unwrap() as usize;
        assert!(encoded_bytes <= lp_agent_proto::MAX_PAYLOAD_BYTES);
        assert!(encoded_bytes >= expected_total_bytes);

        // Verify portrait & landscape lengths equal exact target geometry.
        let order: Vec<usize> = prev["output_order"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap() as usize)
            .collect();
        let prev_lens: Vec<f64> = prev["page_lengths_mm"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap())
            .collect();
        assert_eq!(prev_lens.len(), order.len());
        for (pos, &src_idx) in order.iter().enumerate() {
            assert!(
                (prev_lens[pos] - expected_lengths[src_idx]).abs() < 0.05,
                "case {idx} pos {pos} (portrait={portrait}): preview={} vs geo={}",
                prev_lens[pos],
                expected_lengths[src_idx]
            );
        }

        let (jst, created) = env
            .call(
                Method::POST,
                "/api/jobs/native",
                Some(json!({
                    "printer_id": vc.id,
                    "name": format!("vc-prop-{idx}"),
                    "pages_base64": &pages,
                    "copies": copies,
                    "settings": prev["effective_settings"],
                    "dispatch_mode": "fixed",
                    "media_signature": prev["media_signature"],
                    "target_fingerprint": prev["target_fingerprint"],
                    "plan_fingerprint": prev["plan_fingerprint"],
                    "idempotency_key": format!("r3c-prop-vc-{idx}"),
                })),
            )
            .await;
        assert_eq!(jst, StatusCode::CREATED, "case {idx}: {created}");
        accepted += 1;
    }
    assert!(accepted >= 12);
    assert!(rejected_budget >= 2);
}

/// Property 3: Brother compressed high-copy (`PT-E550W` over `agent://`) randomized suite.
#[tokio::test]
async fn property_brother_compressed_high_copy_via_agent() {
    let mut rng = Rng::new(0xC303_2026_51A7_0003);
    let mut compressible_accepted = 0usize;
    let mut incompressible_rejected = 0usize;

    for idx in 0..16usize {
        let env = TestEnv::new();
        let p1 = env
            .add_ready(
                json!({
                    "name": format!("E550W-Prop-1-{idx}"),
                    "manufacturer": "Brother",
                    "model": "PT-E550W",
                    "adapter": "brother_raster",
                    "endpoint": format!("agent://ag_e550_p1_{idx}/usb/e550"),
                    "media_width_mm": 24,
                    "enabled": true,
                }),
                brother_pt_cap(0x66, 24, 1),
            )
            .await;
        let p2 = env
            .add_ready(
                json!({
                    "name": format!("E550W-Prop-2-{idx}"),
                    "manufacturer": "Brother",
                    "model": "PT-E550W",
                    "adapter": "brother_raster",
                    "endpoint": format!("agent://ag_e550_p2_{idx}/usb/e550"),
                    "media_width_mm": 24,
                    "enabled": true,
                }),
                brother_pt_cap(0x66, 24, 1),
            )
            .await;
        let prof = print_profiles::profile(&p1, &print_profiles::defaults(&p1).unwrap()).unwrap();
        let h = prof.printable_height_points;
        let incompressible = idx % 4 == 3;
        let n_pages = 3;
        let copies = if incompressible {
            99u16
        } else {
            [60u16, 99, 140][rng.range(3)]
        };
        let pages: Vec<String> = (0..n_pages)
            .map(|p| {
                let w = 4800 + (p as u32) * 32;
                if incompressible {
                    incompressible_mono_png_b64(w, h)
                } else {
                    png_with_ink_band(w, h, h / 3, h * 2 / 3)
                }
            })
            .collect();
        let cut_mode = ["each_label", "every_n", "after_job"][rng.range(3)];
        let mut settings = json!({
            "mode": "standard",
            "cut_mode": cut_mode,
            "collate": rng.bool(),
            "reverse_order": rng.bool(),
            "half_cut": rng.bool(),
        });
        if cut_mode == "every_n" {
            settings["cut_every_n"] = json!(2 + rng.range(3));
        }

        let use_pool = rng.bool();
        let mut req = json!({
            "printer_id": p1.id,
            "pages_base64": &pages,
            "copies": copies,
            "settings": settings,
        });
        if use_pool && !incompressible {
            req["candidate_printer_ids"] = json!([p1.id, p2.id]);
            req["scheduling_strategy"] = json!("model_and_media");
        }
        let (pst, prev) = env
            .call(Method::POST, "/api/print/preview", Some(req))
            .await;

        if incompressible {
            assert_eq!(
                pst,
                StatusCode::BAD_REQUEST,
                "case {idx}: incompressible 3x99 > 10MB must reject: {prev}"
            );
            incompressible_rejected += 1;
            continue;
        }

        assert_eq!(
            pst,
            StatusCode::OK,
            "case {idx}: compressible PT-E550W high-copy must not be falsely rejected: {prev}"
        );
        let mut submit = json!({
            "printer_id": p1.id,
            "name": format!("e550-prop-{idx}"),
            "pages_base64": &pages,
            "copies": copies,
            "settings": prev["effective_settings"],
            "dispatch_mode": prev["dispatch_mode"],
            "media_signature": prev["media_signature"],
            "target_fingerprint": prev["target_fingerprint"],
            "plan_fingerprint": prev["plan_fingerprint"],
            "idempotency_key": format!("r3c-prop-e550-{idx}"),
        });
        if prev["dispatch_mode"] == "pool" {
            submit["scheduling_strategy"] = json!("model_and_media");
            submit["candidate_targets"] = prev["scheduling"]["targets"].clone();
        }
        let (jst, created) = env
            .call(Method::POST, "/api/jobs/native", Some(submit))
            .await;
        assert_eq!(jst, StatusCode::CREATED, "case {idx}: {created}");
        let jobs = created["jobs"]
            .as_array()
            .cloned()
            .unwrap_or_else(|| vec![created["job"].clone()]);
        for j in &jobs {
            let jid = j["id"].as_str().unwrap();
            let printer = if j["printer_id"] == p2.id { &p2 } else { &p1 };
            let job = env.state.store.job(jid).unwrap().unwrap();
            let raw = env.state.store.job_payload(jid).unwrap();
            let unpacked = native_payload::unpack(&raw).unwrap();
            let native = job.native.as_ref().unwrap();
            let order = output_order(unpacked.len(), job.copies as u16, &native.settings).unwrap();
            let refs: Vec<&[u8]> = order.iter().map(|&i| unpacked[i]).collect();
            let width = print_profiles::width(printer).unwrap();
            let opts = print_profiles::brother_options(&native.settings, printer).unwrap();
            let enc = brother::encode_job(&refs, width, &opts).unwrap();
            let actual_bytes: usize = enc.pages.iter().map(Vec::len).sum();
            assert!(
                actual_bytes <= lp_agent_proto::MAX_PAYLOAD_BYTES,
                "case {idx}: actual encoded bytes {actual_bytes} exceed 10 MB"
            );
        }
        compressible_accepted += 1;
    }
    assert!(compressible_accepted >= 10);
    assert!(incompressible_rejected >= 3);
}

/// Property 4: High-copy recovery interrupted mid-set / mid-group (collated & uncollated, fixed & pool).
#[tokio::test]
async fn property_high_copy_recovery_mid_set_and_mid_group() {
    let mut rng = Rng::new(0xC304_2026_51A7_0004);
    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let mut multi_chunk_hits = 0usize;

    for idx in 0..24usize {
        let env = TestEnv::new();
        let p1 = add_z5000(
            &env,
            "Z5000-RecP1",
            "tcp://127.0.0.223:9100",
            epson_cap("LW-Z5000", 5, 0),
        )
        .await;
        let p2 = add_z5000(
            &env,
            "Z5000-RecP2",
            "tcp://127.0.0.224:9100",
            epson_cap("LW-Z5000", 5, 0),
        )
        .await;

        let n_pages = 2 + rng.range(2); // 2 or 3 distinct pages
        let copies = (105 + rng.range(70)) as u16; // > 100 so mid-set / mid-run remainder > 100
        let collate = rng.bool();
        let reverse = rng.bool();
        let every_n = if rng.bool() {
            Some(2 + rng.range(4))
        } else {
            None
        };
        let use_pool = rng.bool();
        let widths_src: Vec<u32> = (0..n_pages).map(|i| 210 + (i as u32) * 15).collect();
        let pages: Vec<String> = widths_src.iter().map(|&w| b64_luma(w, h, 0, 0)).collect();

        let mut settings = json!({
            "mode": "fast", "density": 0,
            "cut_mode": if every_n.is_some() { "every_n" } else { "each_label" },
            "collate": collate, "reverse_order": reverse, "pre_print_cut": true,
        });
        if let Some(n) = every_n {
            settings["cut_every_n"] = json!(n);
        }

        let mut prev_req = json!({
            "printer_id": p1.id,
            "pages_base64": &pages,
            "copies": copies,
            "settings": settings,
        });
        if use_pool {
            prev_req["candidate_printer_ids"] = json!([p1.id, p2.id]);
            prev_req["scheduling_strategy"] = json!("model_and_media");
        }
        let (pst, prev) = env
            .call(Method::POST, "/api/print/preview", Some(prev_req))
            .await;
        assert_eq!(pst, StatusCode::OK, "case {idx}: {prev}");

        let mut submit = json!({
            "printer_id": p1.id,
            "name": format!("rec-prop-{idx}"),
            "pages_base64": &pages,
            "copies": copies,
            "settings": prev["effective_settings"],
            "dispatch_mode": prev["dispatch_mode"],
            "media_signature": prev["media_signature"],
            "target_fingerprint": prev["target_fingerprint"],
            "plan_fingerprint": prev["plan_fingerprint"],
            "idempotency_key": format!("r3c-prop-rec-{idx}"),
        });
        if prev["dispatch_mode"] == "pool" {
            submit["scheduling_strategy"] = json!("model_and_media");
            submit["candidate_targets"] = prev["scheduling"]["targets"].clone();
        }
        let (jst, created) = env
            .call(Method::POST, "/api/jobs/native", Some(submit))
            .await;
        assert_eq!(jst, StatusCode::CREATED, "case {idx}: {created}");
        let orig_job = created["jobs"]
            .as_array()
            .map(|a| a[0].clone())
            .unwrap_or_else(|| created["job"].clone());
        let orig_id = orig_job["id"].as_str().unwrap().to_owned();
        let orig_printer: &Printer = if orig_job["printer_id"] == p2.id {
            &p2
        } else {
            &p1
        };
        let peer_printer: &Printer = if orig_printer.id == p1.id { &p2 } else { &p1 };

        // Record the exact pre-failure sequence & cuts of `orig_job`.
        let orig_enc = encode_queued_epson(&env, orig_printer, &orig_id);
        let orig_widths = queued_job_widths(&env, &orig_id);
        let total = orig_widths.len();

        // Interrupt mid-set / mid-group (1..=min(7, total-1)).
        let confirmed = 1 + rng.range(7.min(total - 1));
        let resume_from = confirmed + 1;
        env.state
            .store
            .transition(
                &orig_id,
                &["queued"],
                "sending",
                None,
                "开始",
                "job.sending",
            )
            .unwrap();
        env.state
            .store
            .transition_with_outcome(
                &orig_id,
                &["sending"],
                "needs_review",
                None,
                "中断",
                "job.uncertain",
                Some(confirmed),
                None,
            )
            .unwrap();

        let do_switch = !use_pool && rng.bool();
        let (ost, opts) = env
            .call(
                Method::GET,
                &format!("/api/jobs/{orig_id}/recovery?resume_from_page={resume_from}"),
                None,
            )
            .await;
        assert_eq!(ost, StatusCode::OK, "case {idx}: {opts}");
        assert_eq!(opts["evaluated_resume_page"], resume_from);
        if do_switch {
            let cand = opts["candidates"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["printer_id"] == peer_printer.id)
                .unwrap();
            assert_eq!(cand["eligible"], true, "case {idx}: {opts}");
        } else {
            assert_eq!(
                opts["original_printer"]["can_retry"], true,
                "case {idx}: {opts}"
            );
        }

        let target_p = if do_switch {
            peer_printer
        } else {
            orig_printer
        };
        let recover_req = if do_switch {
            json!({
                "action": "switch_printer",
                "target_printer_id": target_p.id,
                "resume_from_page": resume_from,
                "confirmed_pages": confirmed,
                "idempotency_key": format!("r3c-prop-rec-act-{idx}"),
            })
        } else {
            json!({
                "action": "retry",
                "resume_from_page": resume_from,
                "confirmed_pages": confirmed,
                "idempotency_key": format!("r3c-prop-rec-act-{idx}"),
            })
        };
        let (rst, out) = env
            .call(
                Method::POST,
                &format!("/api/jobs/{orig_id}/recover"),
                Some(recover_req),
            )
            .await;
        assert_eq!(rst, StatusCode::CREATED, "case {idx}: {out}");
        let cont_jobs = out["continuation_jobs"].as_array().unwrap();
        if cont_jobs.len() > 1 {
            multi_chunk_hits += 1;
        }

        // Re-encode every chunk and assert zero skipped pages & exact cut-phase parity!
        let mut actual_widths = Vec::new();
        let mut actual_cuts = Vec::new();
        for cj in cont_jobs {
            let cid = cj["id"].as_str().unwrap();
            let cenc = encode_queued_epson(&env, target_p, cid);
            actual_widths.extend(queued_job_widths(&env, cid));
            actual_cuts.extend(cenc.cut_after);
        }
        assert_eq!(
            actual_widths,
            orig_widths[confirmed..],
            "case {idx}: recovered widths must match remainder from page {resume_from}"
        );
        assert_eq!(
            actual_cuts,
            orig_enc.cut_after[confirmed..],
            "case {idx}: recovered cuts must match original EveryN/EachLabel phase"
        );
    }
    assert!(
        multi_chunk_hits >= 8,
        "expected >= 8 multi-chunk recoveries in property suite, got {multi_chunk_hits}"
    );
}
