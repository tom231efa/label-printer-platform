//! Deterministic randomized property test verifying single-source-of-truth invariants across
//! preview, enqueue, split, dynamic distribution, and real protocol re-encoding (Epson + Brother).
#[allow(dead_code)]
mod r3b_scheduling_helpers;
#[allow(dead_code)]
mod unsupported_options_fixtures;

use axum::http::{Method, StatusCode};
use label_printer_platform::{
    model::Printer,
    native_payload, print_profiles,
    print_settings::{PrintMode, PrintSettings, output_order},
    protocol::brother,
};
use r3b_scheduling_helpers::{add_epson, b64_luma, encode_queued_epson, epson_cap_colored};
use serde_json::{Value, json};
use unsupported_options_fixtures::{TestEnv, epson_cap};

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

fn brother_24_cap() -> Value {
    json!({
        "model_code": 112, "media_width_mm": 24, "media_type": 1,
        "error_1": 0, "error_2": 0, "state_type": 0, "phase_type": 0,
        "extended_error": 0, "country_code": 48, "battery_level": 4,
        "media_width_code": 24, "media_length_mm": 0, "mode": 0,
        "phase_number": 0, "notification_number": 0,
        "tape_color": 1, "text_color": 8, "raw_status_hex": "synthetic-prop"
    })
}

async fn add_brother_24(env: &TestEnv, name: &str, endpoint: &str) -> Printer {
    env.add_ready(
        json!({
            "name": name,
            "manufacturer": "Brother",
            "model": "PT-P950NW",
            "adapter": "brother_raster",
            "endpoint": endpoint,
            "media_width_mm": 24,
            "enabled": true,
        }),
        brother_24_cap(),
    )
    .await
}

struct ReencodedJob {
    cut_after: Vec<bool>,
    leading_pad_dots: Vec<u32>,
    page_lengths_mm: Vec<f64>,
    encoded_bytes: usize,
    is_agent: bool,
}

fn reencode_stored_job(env: &TestEnv, printer: &Printer, job_id: &str) -> ReencodedJob {
    let job = env.state.store.job(job_id).unwrap().unwrap();
    let payload = env.state.store.job_payload(job_id).unwrap();
    let native = job.native.as_ref().unwrap();
    let pages = native_payload::unpack(&payload).unwrap();
    let copies = u16::try_from(job.copies).unwrap();
    let order = output_order(pages.len(), copies, &native.settings).unwrap();
    let (_, profile) = print_profiles::resolve(printer, native.settings.clone()).unwrap();
    let is_agent = printer.config.endpoint.starts_with("agent://");

    match printer.config.adapter.as_str() {
        "epson_labelworks" => {
            let enc = encode_queued_epson(env, printer, job_id);
            let page_dims: Vec<u32> = pages
                .iter()
                .map(|p| image::load_from_memory(p).unwrap().width())
                .collect();
            let lengths: Vec<f64> = order
                .iter()
                .zip(&enc.leading_pad_dots)
                .map(|(&src_idx, &pad)| {
                    f64::from(page_dims[src_idx] + pad) * 25.4 / f64::from(profile.feed_dpi)
                        + 2.0 * profile.actual_margin_mm
                })
                .collect();
            ReencodedJob {
                cut_after: enc.cut_after,
                leading_pad_dots: enc.leading_pad_dots,
                page_lengths_mm: lengths,
                encoded_bytes: enc.encoded_bytes,
                is_agent,
            }
        }
        "brother_raster" => {
            let refs: Vec<&[u8]> = order.iter().map(|&i| pages[i]).collect();
            let width = print_profiles::width(printer).unwrap();
            let opts = print_profiles::brother_options(&native.settings, printer).unwrap();
            let enc = brother::encode_job(&refs, width, &opts).unwrap();
            let page_dims: Vec<u32> = pages
                .iter()
                .map(|p| image::load_from_memory(p).unwrap().width())
                .collect();
            let lengths: Vec<f64> = order
                .iter()
                .map(|&src_idx| {
                    f64::from(page_dims[src_idx]) * 25.4 / f64::from(profile.feed_dpi)
                        + 2.0 * profile.actual_margin_mm
                })
                .collect();
            let encoded_bytes: usize = enc.pages.iter().map(Vec::len).sum();
            let count = order.len();
            ReencodedJob {
                cut_after: enc.cut_after,
                leading_pad_dots: vec![0; count],
                page_lengths_mm: lengths,
                encoded_bytes,
                is_agent,
            }
        }
        other => panic!("unexpected adapter {other}"),
    }
}

async fn seed_queue(env: &TestEnv, printer: &Printer, copies: u16, key: &str) {
    let is_brother = printer.config.adapter == "brother_raster";
    let mode = if is_brother {
        PrintMode::Standard
    } else {
        PrintMode::Fast
    };
    let prof = print_profiles::profile(
        printer,
        &PrintSettings {
            mode,
            ..Default::default()
        },
    )
    .unwrap();
    let h = prof.printable_height_points;
    let w = if is_brother { 300 } else { 240 };
    let settings = if is_brother {
        json!({"mode":"standard","cut_mode":"each_label"})
    } else {
        json!({"mode":"fast","density":0,"cut_mode":"each_label","pre_print_cut":true})
    };
    let page = b64_luma(w, h, 0, 0);
    let (pst, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": printer.id,
                "pages_base64": [page],
                "copies": copies,
                "settings": settings,
            })),
        )
        .await;
    assert_eq!(pst, StatusCode::OK, "seed preview: {prev}");
    let (jst, job) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": printer.id,
                "name": format!("seed-{key}"),
                "pages_base64": [page],
                "copies": copies,
                "settings": prev["effective_settings"],
                "dispatch_mode": "fixed",
                "media_signature": prev["media_signature"],
                "target_fingerprint": prev["target_fingerprint"],
                "idempotency_key": key,
            })),
        )
        .await;
    assert_eq!(jst, StatusCode::CREATED, "seed enqueue: {job}");
}

#[tokio::test]
async fn randomized_property_preview_accepts_iff_enqueued_segments_encode_and_match() {
    let mut rng = Rng::new(0x5EED_2026_03B1_77A9);
    let mut accepted = 0usize;
    let mut rejected = 0usize;
    let mut hit_static_split = 0usize;
    let mut hit_dynamic = 0usize;
    let mut hit_cross_vendor = 0usize;
    let mut hit_multi_agent = 0usize;

    for case_idx in 0..84usize {
        let env = TestEnv::new();
        let topo = case_idx % 6;
        let (printers, strategy, cross_brother): (Vec<Printer>, &str, bool) = match topo {
            0 => (
                vec![
                    add_epson(
                        &env,
                        "E0",
                        "LW-Z5000",
                        "tcp://127.0.0.151:9100",
                        24,
                        epson_cap("LW-Z5000", 5, 0),
                    )
                    .await,
                    add_epson(
                        &env,
                        "E1",
                        "LW-Z5000",
                        "tcp://127.0.0.152:9100",
                        24,
                        epson_cap("LW-Z5000", 5, 0),
                    )
                    .await,
                ],
                "model_and_media",
                false,
            ),
            1 => (
                vec![
                    add_epson(
                        &env,
                        "E0",
                        "LW-Z5000",
                        "tcp://127.0.0.153:9100",
                        24,
                        epson_cap("LW-Z5000", 5, 0),
                    )
                    .await,
                    add_epson(
                        &env,
                        "E1",
                        "LW-Z5000",
                        "tcp://127.0.0.154:9100",
                        24,
                        epson_cap("LW-Z5000", 5, 0),
                    )
                    .await,
                    add_epson(
                        &env,
                        "E2",
                        "LW-Z5000",
                        "tcp://127.0.0.155:9100",
                        24,
                        epson_cap("LW-Z5000", 5, 0),
                    )
                    .await,
                ],
                "model_and_media",
                false,
            ),
            2 => (
                vec![
                    add_epson(
                        &env,
                        "E-Lam",
                        "LW-Z5000",
                        "tcp://127.0.0.156:9100",
                        24,
                        epson_cap_colored("LW-Z5000", 5, 16),
                    )
                    .await,
                    add_epson(
                        &env,
                        "E-Std",
                        "LW-Z5000",
                        "tcp://127.0.0.157:9100",
                        24,
                        epson_cap_colored("LW-Z5000", 5, 0),
                    )
                    .await,
                ],
                "width_and_color",
                false,
            ),
            3 => (
                vec![
                    add_epson(
                        &env,
                        "E-Cross",
                        "LW-Z5000",
                        "tcp://127.0.0.158:9100",
                        24,
                        epson_cap_colored("LW-Z5000", 5, 0),
                    )
                    .await,
                    add_brother_24(&env, "B-Cross", "tcp://127.0.0.159:9100").await,
                ],
                "width_and_color",
                true,
            ),
            4 => (
                vec![
                    add_epson(
                        &env,
                        "Ag0",
                        "LW-Z5000",
                        "agent://ag_prop_0/usb/z0",
                        24,
                        epson_cap("LW-Z5000", 5, 0),
                    )
                    .await,
                    add_epson(
                        &env,
                        "Ag1",
                        "LW-Z5000",
                        "agent://ag_prop_1/usb/z1",
                        24,
                        epson_cap("LW-Z5000", 5, 0),
                    )
                    .await,
                ],
                "model_and_media",
                false,
            ),
            _ => (
                vec![
                    add_epson(
                        &env,
                        "AgMix",
                        "LW-Z5000",
                        "agent://ag_prop_mix/usb/zm",
                        24,
                        epson_cap("LW-Z5000", 5, 0),
                    )
                    .await,
                    add_epson(
                        &env,
                        "LanMix",
                        "LW-Z5000",
                        "tcp://127.0.0.160:9100",
                        24,
                        epson_cap("LW-Z5000", 5, 0),
                    )
                    .await,
                ],
                "model_and_media",
                false,
            ),
        };

        // Optional unequal initial queue load on one device.
        let load_choice = rng.range(3);
        if load_choice == 1 {
            seed_queue(
                &env,
                &printers[0],
                (1 + rng.range(4)) as u16,
                &format!("prop-seed-{case_idx}-0"),
            )
            .await;
        } else if load_choice == 2 {
            seed_queue(
                &env,
                &printers[1],
                (1 + rng.range(4)) as u16,
                &format!("prop-seed-{case_idx}-1"),
            )
            .await;
        }

        let copies_choices: &[u16] = if topo == 4 || topo == 5 {
            &[1, 3, 12, 80, 220, 420]
        } else {
            &[1, 1, 2, 5, 11, 45, 125]
        };
        let mut copies = copies_choices[rng.range(copies_choices.len())];
        let collate = rng.bool();
        let reverse_order = rng.bool();
        let pre_print_cut = rng.bool();
        let split_flag = copies == 1 && rng.bool();
        let source_pages = if split_flag {
            4 + rng.range(5)
        } else {
            1 + rng.range(4)
        };
        while source_pages * usize::from(copies) > 450 {
            copies = (copies / 2).max(1);
        }
        let near_max = case_idx == 0;
        let over_agent_budget = case_idx == 4;
        let (source_pages, copies, pre_print_cut, cut_mode, cut_every_n) = if near_max {
            (1, 1, false, "each_label", None)
        } else if over_agent_budget {
            (1, 1000, false, "every_n", Some(2))
        } else {
            let (cm, cn) = match rng.range(4) {
                0 => ("each_label", None),
                1 => ("after_job", None),
                2 => ("every_n", Some(2 + rng.range(4))),
                _ => ("none", None),
            };
            (source_pages, copies, pre_print_cut, cm, cn)
        };

        let brother_h = if cross_brother {
            print_profiles::profile(
                &printers[1],
                &PrintSettings {
                    mode: PrintMode::Standard,
                    ..Default::default()
                },
            )
            .unwrap()
            .printable_height_points
        } else {
            0
        };
        let mut epson_pages = Vec::with_capacity(source_pages);
        let mut brother_pages = Vec::with_capacity(source_pages);
        for p_idx in 0..source_pages {
            let lead = if near_max || over_agent_budget {
                0
            } else {
                [0u32, 20, 80][rng.range(3)]
            };
            let w_eps = if near_max {
                11_780
            } else if over_agent_budget || ((topo == 4 || topo == 5) && copies >= 220) {
                535
            } else {
                200 + (p_idx as u32) * 35 + (rng.range(4) as u32) * 40
            };
            epson_pages.push(b64_luma(w_eps, 240, lead, 0));
            if cross_brother {
                let w_bro = ((f64::from(w_eps) * 360.0 / 300.0).round() as u32).max(100);
                brother_pages.push(b64_luma(w_bro, brother_h, 0, 0));
            }
        }

        let mut settings = json!({
            "mode": "fast",
            "density": 0,
            "cut_mode": cut_mode,
            "collate": collate,
            "reverse_order": reverse_order,
        });
        if cut_mode != "none" {
            settings["pre_print_cut"] = json!(pre_print_cut);
        }
        if let Some(n) = cut_every_n {
            settings["cut_every_n"] = json!(n);
        }

        let mut bro_settings = json!({
            "mode": "standard",
            "cut_mode": cut_mode,
            "collate": collate,
            "reverse_order": reverse_order,
        });
        if cut_mode == "none" {
            bro_settings["chain_print"] = json!(true);
        }
        if let Some(n) = cut_every_n {
            bro_settings["cut_every_n"] = json!(n);
        }

        let cand_ids: Vec<String> = printers.iter().map(|p| p.id.clone()).collect();
        let mut prev_req = json!({
            "printer_id": printers[0].id,
            "candidate_printer_ids": cand_ids,
            "scheduling_strategy": strategy,
            "pages_base64": epson_pages,
            "copies": copies,
            "settings": settings,
        });
        if copies == 1 {
            prev_req["split"] = json!(split_flag);
        }
        if cross_brother {
            prev_req["variants"] = json!([{
                "variant_id": "v1",
                "representative_printer_id": printers[1].id,
                "settings": bro_settings,
                "pages_base64": brother_pages,
            }]);
        }

        let (pst, prev) = env
            .call(Method::POST, "/api/print/preview", Some(prev_req))
            .await;
        if pst != StatusCode::OK || prev["scheduling"]["selected_printer_id"].is_null() {
            rejected += 1;
            continue;
        }

        accepted += 1;
        let auto_dist = prev["auto_distribute"].as_bool().unwrap_or(false);
        let split_active = prev["split_plan"]["split_active"]
            .as_bool()
            .unwrap_or(false);
        if split_active {
            hit_static_split += 1;
        }
        if auto_dist {
            hit_dynamic += 1;
        }
        if cross_brother {
            hit_cross_vendor += 1;
        }
        if topo == 4 {
            hit_multi_agent += 1;
        }

        let mut submit = json!({
            "printer_id": printers[0].id,
            "name": format!("prop-case-{case_idx}"),
            "pages_base64": epson_pages,
            "copies": copies,
            "settings": prev["effective_settings"],
            "dispatch_mode": "pool",
            "scheduling_strategy": strategy,
            "candidate_targets": prev["scheduling"]["targets"],
            "media_signature": prev["media_signature"],
            "target_fingerprint": prev["target_fingerprint"],
            "idempotency_key": format!("prop-case-key-{case_idx}"),
        });
        if split_active {
            submit["split"] = json!(true);
        }
        if cross_brother
            && let Some(v1_prev) = prev["variants"].as_array().and_then(|arr| {
                arr.iter()
                    .find(|v| v["variant_id"] == "v1" && v["eligible"] == true)
            })
        {
            submit["variants"] = json!([{
                "variant_id": "v1",
                "representative_printer_id": printers[1].id,
                "settings": v1_prev["effective_settings"],
                "pages_base64": brother_pages,
            }]);
        }

        let (jst, created) = env
            .call(Method::POST, "/api/jobs/native", Some(submit))
            .await;
        assert_eq!(
            jst,
            StatusCode::CREATED,
            "case {case_idx} (topo={topo}, pages={source_pages}, copies={copies}, cut={cut_mode:?}, precut={pre_print_cut}): preview accepted but enqueue failed: {created}"
        );

        let jobs: Vec<Value> = if let Some(arr) = created["jobs"].as_array() {
            arr.clone()
        } else {
            vec![created["job"].clone()]
        };
        assert!(!jobs.is_empty(), "case {case_idx}: no jobs created");
        for j in &jobs {
            assert_ne!(
                j["status"],
                json!("failed"),
                "case {case_idx}: Blocker 2 violation — job created in failed state: {j}"
            );
        }

        // Sort sub-jobs by batch page_start and re-encode every sub-job with the REAL codec.
        let mut sorted_jobs: Vec<(usize, Value)> = jobs
            .into_iter()
            .map(|j| {
                let start = j["native"]["batch"]["page_start"].as_u64().unwrap_or(1) as usize;
                (start, j)
            })
            .collect();
        sorted_jobs.sort_by_key(|(s, _)| *s);

        let mut actual_cuts = Vec::new();
        let mut actual_pads = Vec::new();
        let mut actual_lengths = Vec::new();
        let printer_refs: Vec<&Printer> = printers.iter().collect();

        for (_, j) in &sorted_jobs {
            let jid = j["id"].as_str().unwrap();
            let pid = j["printer_id"].as_str().unwrap();
            let printer = printer_refs
                .iter()
                .copied()
                .find(|p| p.id == pid)
                .expect("assigned printer exists");
            let reenc = reencode_stored_job(&env, printer, jid);
            let limit = if reenc.is_agent {
                lp_agent_proto::MAX_PAYLOAD_BYTES
            } else {
                64 * 1024 * 1024
            };
            assert!(
                reenc.encoded_bytes <= limit,
                "case {case_idx}: sub-job {jid} encoded {} B exceeds channel limit {limit} B",
                reenc.encoded_bytes
            );
            actual_cuts.extend(reenc.cut_after);
            actual_pads.extend(reenc.leading_pad_dots);
            actual_lengths.extend(reenc.page_lengths_mm);
        }

        let total_expected = source_pages * usize::from(copies);
        assert_eq!(
            actual_cuts.len(),
            total_expected,
            "case {case_idx}: page count mismatch"
        );

        if split_active {
            let segs = prev["split_plan"]["segments"].as_array().unwrap();
            let mut prev_cuts = Vec::new();
            let mut prev_pads = Vec::new();
            let mut prev_lens = Vec::new();
            for seg in segs {
                prev_cuts.extend(
                    seg["cut_after"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|v| v.as_bool().unwrap()),
                );
                prev_pads.extend(
                    seg["leading_pad_dots"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|v| v.as_u64().unwrap() as u32),
                );
                prev_lens.extend(
                    seg["page_lengths_mm"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|v| v.as_f64().unwrap()),
                );
            }
            assert_eq!(
                actual_cuts, prev_cuts,
                "case {case_idx}: static split cuts mismatch"
            );
            assert_eq!(
                actual_pads, prev_pads,
                "case {case_idx}: static split pads mismatch"
            );
            for (i, (&a, &p)) in actual_lengths.iter().zip(&prev_lens).enumerate() {
                assert!(
                    (a - p).abs() < 1e-2,
                    "case {case_idx} page {i}: static split length actual={a} vs preview={p}"
                );
            }
        } else {
            let prev_cuts: Vec<bool> = prev["cut_after"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_bool().unwrap())
                .collect();
            let prev_uncertain: Vec<bool> = prev["cut_after_uncertain"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_bool().unwrap())
                .collect();
            let prev_pads: Vec<u32> = prev["leading_pad_dots"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_u64().unwrap() as u32)
                .collect();
            let prev_lens: Vec<f64> = prev["page_lengths_mm"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect();
            let prev_total_mm = prev["total_length_mm"].as_f64().unwrap();
            let len_est = prev["length_estimated"].as_bool().unwrap();
            let pad_est = prev["pre_print_cut_estimated"].as_bool().unwrap_or(false);

            for i in 0..total_expected {
                if !prev_uncertain[i] {
                    assert_eq!(
                        actual_cuts[i], prev_cuts[i],
                        "case {case_idx} page {i} (cut={cut_mode}, auto={auto_dist}): deterministic cut mismatch"
                    );
                }
                if len_est {
                    assert!(
                        actual_lengths[i] <= prev_lens[i] + 1e-2,
                        "case {case_idx} page {i}: actual length {} exceeds upper bound {}",
                        actual_lengths[i],
                        prev_lens[i]
                    );
                } else {
                    assert!(
                        (actual_lengths[i] - prev_lens[i]).abs() < 1e-2,
                        "case {case_idx} page {i}: exact length actual={} vs preview={}",
                        actual_lengths[i],
                        prev_lens[i]
                    );
                }
                if !cross_brother {
                    if pad_est {
                        assert!(
                            actual_pads[i] <= prev_pads[i],
                            "case {case_idx} page {i}: actual pad {} exceeds upper bound {}",
                            actual_pads[i],
                            prev_pads[i]
                        );
                    } else {
                        assert_eq!(
                            actual_pads[i], prev_pads[i],
                            "case {case_idx} page {i}: exact pad mismatch"
                        );
                    }
                }
            }
            let actual_total_mm: f64 = actual_lengths.iter().sum();
            if len_est {
                assert!(
                    actual_total_mm <= prev_total_mm + 0.05,
                    "case {case_idx}: actual total {actual_total_mm} exceeds upper bound {prev_total_mm}"
                );
            } else {
                assert!(
                    (actual_total_mm - prev_total_mm).abs() < 0.05,
                    "case {case_idx}: exact total actual={actual_total_mm} vs preview={prev_total_mm}"
                );
            }
        }
    }

    assert!(
        accepted >= 55,
        "expected >= 55 accepted cases, got {accepted}"
    );
    assert!(
        rejected >= 1,
        "expected >= 1 rejected cases, got {rejected}"
    );
    assert!(
        hit_static_split >= 4,
        "expected static split coverage, got {hit_static_split}"
    );
    assert!(
        hit_dynamic >= 20,
        "expected dynamic pool coverage, got {hit_dynamic}"
    );
    assert!(
        hit_cross_vendor >= 8,
        "expected cross-vendor coverage, got {hit_cross_vendor}"
    );
    assert!(
        hit_multi_agent >= 6,
        "expected multi-agent coverage, got {hit_multi_agent}"
    );
}
