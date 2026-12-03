//! Fixed-seed randomized property test for Recovery == Remainder:
//! Verifies across 36 deterministic scenarios (6 native protocol families, multi-page, multi-copy
//! including 101/202 copies, collated/uncollated, reverse, EachLabel/EveryN/AfterJob/None,
//! chain_print, and secondary interruptions) that:
//! 1. Concatenated re-encoded per-page records of continuation chunks equal `orig_records[confirmed..]`
//!    on every pixel digest, format, dimension, `cut_after`, and `half_cut_active()`.
//! 2. `Store::claim_with` strictly claims continuation chunks in physical page order — including
//!    after a secondary interruption and retry of Chunk 1.
#[allow(dead_code)]
mod r3b_scheduling_helpers;
#[allow(dead_code)]
mod unsupported_options_fixtures;

use axum::http::{Method, StatusCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{GrayImage, Luma, Rgba, RgbaImage, codecs::png::PngEncoder};
use label_printer_platform::{
    model::Printer,
    models,
    native_page_records::{PageRecordEncodeRequest, encode_adapter_records},
    native_payload, print_profiles,
    print_settings::{PrintMode, PrintSettings, output_order},
    protocol::{epson, page_record::EncodedPageRecord},
};
use r3b_scheduling_helpers::add_epson;
use serde_json::{Value, json};
use unsupported_options_fixtures::{
    TestEnv, brother_pt_cap, epson_cap, ql_cap, ql2_cap, tdrj_cap, vc500w_cap,
};

const SEED: u64 = 0x5234_5349_4E47_4C45; // "R4SINGLE"
const SAMPLE_COUNT: usize = 36;

struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn range(&mut self, lo: usize, hi_exclusive: usize) -> usize {
        lo + (self.next_u64() as usize % (hi_exclusive - lo))
    }

    fn coin(&mut self) -> bool {
        (self.next_u64() & 1) == 1
    }
}

fn make_luma_png(w: u32, h: u32, seed: u32) -> String {
    let mut img = GrayImage::from_pixel(w, h, Luma([255u8]));
    let x0 = (16 + seed * 11) % (w.saturating_sub(14).max(1));
    let y0 = (h / 4 + seed * 7) % (h.saturating_sub(14).max(1));
    for y in y0..(y0 + 10).min(h) {
        for x in x0..(x0 + 8).min(w) {
            img.put_pixel(x, y, Luma([0u8]));
        }
    }
    let mut out = Vec::new();
    let enc = PngEncoder::new(&mut out);
    image::ImageEncoder::write_image(enc, img.as_raw(), w, h, image::ExtendedColorType::L8)
        .unwrap();
    STANDARD.encode(out)
}

fn make_rgba_png(w: u32, h: u32, seed: u32) -> String {
    let mut img = RgbaImage::from_pixel(w, h, Rgba([255, 255, 255, 255]));
    let x0 = (24 + seed * 17) % (w.saturating_sub(24).max(1));
    let y0 = (h / 4 + seed * 13) % (h.saturating_sub(24).max(1));
    let color = [(seed * 53 % 200) as u8, (seed * 97 % 200) as u8, 40, 255];
    for y in y0..(y0 + 18).min(h) {
        for x in x0..(x0 + 14).min(w) {
            img.put_pixel(x, y, Rgba(color));
        }
    }
    let mut out = Vec::new();
    let enc = PngEncoder::new(&mut out);
    image::ImageEncoder::write_image(enc, img.as_raw(), w, h, image::ExtendedColorType::Rgba8)
        .unwrap();
    STANDARD.encode(out)
}

fn reencode_records(env: &TestEnv, printer: &Printer, job_id: &str) -> Vec<EncodedPageRecord> {
    let job = env.state.store.job(job_id).unwrap().unwrap();
    let raw = env.state.store.job_payload(job_id).unwrap();
    let native = job.native.as_ref().unwrap();
    let cap = label_printer_platform::imaging::job_color_capability(printer, &native.settings);
    let source_pages: Vec<Vec<u8>> = native_payload::unpack_for_capability(&raw, cap)
        .unwrap()
        .into_iter()
        .map(|s| s.to_vec())
        .collect();
    let order = output_order(source_pages.len(), job.copies as u16, &native.settings).unwrap();
    encode_adapter_records(&PageRecordEncodeRequest {
        printer,
        source_pages: &source_pages,
        order: &order,
        copies: job.copies as u16,
        settings: &native.settings,
        with_preview_pngs: false,
    })
    .unwrap()
    .page_records
}

async fn setup_family_printer(
    env: &TestEnv,
    family_idx: usize,
    sample: usize,
) -> (Printer, u32, bool) {
    let ep = format!("tcp://127.0.0.{}:9100", 140 + (sample % 80));
    let std_settings = PrintSettings {
        mode: PrintMode::Standard,
        ..Default::default()
    };
    match family_idx {
        0 => {
            let p = add_epson(
                env,
                &format!("Prop-Epson-{sample}"),
                "LW-Z5000",
                &ep,
                24,
                epson_cap("LW-Z5000", 5, 0),
            )
            .await;
            let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
            (p, h, false)
        }
        1 => {
            let p = env
                .add_ready(
                    json!({
                        "name": format!("Prop-PT-{sample}"), "manufacturer": "Brother",
                        "adapter": models::ADAPTER_BROTHER_RASTER, "model": "PT-P950NW",
                        "endpoint": ep, "media_width_mm": 24, "enabled": true,
                    }),
                    brother_pt_cap(0x70, 24, 0x01),
                )
                .await;
            let h = print_profiles::profile(&p, &std_settings)
                .unwrap()
                .printable_height_points;
            (p, h, false)
        }
        2 => {
            let p = env
                .add_ready(
                    json!({
                        "name": format!("Prop-QL-{sample}"), "manufacturer": "Brother",
                        "adapter": models::ADAPTER_BROTHER_QL, "model": "QL-820NWB",
                        "endpoint": ep, "media_width_mm": 62, "enabled": true,
                    }),
                    ql_cap("QL-820NWB", "62"),
                )
                .await;
            let h = print_profiles::profile(&p, &std_settings)
                .unwrap()
                .printable_height_points;
            (p, h, false)
        }
        3 => {
            let p = env
                .add_ready(
                    json!({
                        "name": format!("Prop-QL2-{sample}"), "manufacturer": "Brother",
                        "adapter": models::ADAPTER_BROTHER_QL2, "model": "QL-2150NWB",
                        "endpoint": ep, "media_width_mm": 62, "enabled": true,
                    }),
                    ql2_cap("QL-2150NWB", "62"),
                )
                .await;
            let h = print_profiles::profile(&p, &std_settings)
                .unwrap()
                .printable_height_points;
            (p, h, false)
        }
        4 => {
            let p = env
                .add_ready(
                    json!({
                        "name": format!("Prop-TDRJ-{sample}"), "manufacturer": "Brother",
                        "adapter": models::ADAPTER_BROTHER_TDRJ, "model": "TD-4550DNWB",
                        "endpoint": ep, "enabled": true,
                    }),
                    tdrj_cap("TD-4550DNWB"),
                )
                .await;
            let h = print_profiles::profile(&p, &std_settings)
                .unwrap()
                .printable_height_points;
            (p, h, false)
        }
        _ => {
            let p = env
                .add_ready(
                    json!({
                        "name": format!("Prop-VC-{sample}"), "manufacturer": "Brother",
                        "adapter": models::ADAPTER_BROTHER_VC500W, "model": "VC-500W",
                        "endpoint": ep, "media_width_mm": 50, "enabled": true,
                    }),
                    vc500w_cap(),
                )
                .await;
            let h = print_profiles::profile(
                &p,
                &serde_json::from_value(json!({"mode": "vivid", "cut_mode": "each_label"}))
                    .unwrap(),
            )
            .unwrap()
            .printable_height_points;
            (p, h, true)
        }
    }
}

fn build_settings(family_idx: usize, rng: &mut Rng, high_copy: bool) -> (Value, usize, u16) {
    let collate = rng.coin();
    let reverse = rng.coin();
    let page_count = if high_copy { 2 } else { rng.range(2, 6) };
    let copies: u16 = if high_copy {
        if rng.coin() { 105 } else { 202 }
    } else {
        rng.range(1, 4) as u16
    };
    let settings = match family_idx {
        0 => {
            // Epson LW-Z5000
            let cut_choice = rng.range(0, 4);
            let mut s = json!({
                "mode": "fast", "density": 0,
                "collate": collate, "reverse_order": reverse,
            });
            match cut_choice {
                0 => {
                    s["cut_mode"] = json!("each_label");
                    s["pre_print_cut"] = json!(true);
                }
                1 => {
                    s["cut_mode"] = json!("every_n");
                    s["cut_every_n"] = json!(rng.range(2, 5));
                    s["pre_print_cut"] = json!(true);
                }
                2 => {
                    s["cut_mode"] = json!("after_job");
                    s["pre_print_cut"] = json!(true);
                }
                _ => {
                    s["cut_mode"] = json!("none");
                }
            }
            s
        }
        1 => {
            // Brother PT-P950NW
            let cut_choice = rng.range(0, 4);
            let mut s = json!({
                "mode": "standard", "margin_mm": 2.0, "expected_media_type": 1,
                "collate": collate, "reverse_order": reverse,
            });
            match cut_choice {
                0 => {
                    s["cut_mode"] = json!("each_label");
                    s["chain_print"] = json!(rng.coin());
                }
                1 => {
                    s["cut_mode"] = json!("every_n");
                    s["cut_every_n"] = json!(rng.range(2, 5));
                    s["chain_print"] = json!(rng.coin());
                }
                2 => s["cut_mode"] = json!("after_job"),
                _ => s["cut_mode"] = json!("none"),
            }
            s
        }
        2 | 3 => {
            // Brother QL / QL2
            let cut_choice = rng.range(0, 4);
            let mut s = json!({
                "mode": "standard", "collate": collate, "reverse_order": reverse,
            });
            match cut_choice {
                0 => {
                    s["cut_mode"] = json!("each_label");
                    s["cut_at_end"] = json!(true);
                }
                1 => {
                    s["cut_mode"] = json!("every_n");
                    s["cut_every_n"] = json!(rng.range(2, 5));
                    s["cut_at_end"] = json!(rng.coin());
                }
                2 => {
                    s["cut_mode"] = json!("after_job");
                    s["cut_at_end"] = json!(true);
                }
                _ => {
                    s["cut_mode"] = json!("none");
                    s["cut_at_end"] = json!(false);
                }
            }
            s
        }
        4 => {
            // Brother TD-4550DNWB (supports EachLabel, EveryN, None; not AfterJob)
            let cut_choice = rng.range(0, 3);
            let mut s = json!({
                "mode": "standard", "collate": collate, "reverse_order": reverse,
            });
            match cut_choice {
                0 => {
                    s["cut_mode"] = json!("each_label");
                    s["cut_at_end"] = json!(true);
                }
                1 => {
                    s["cut_mode"] = json!("every_n");
                    s["cut_every_n"] = json!(rng.range(2, 5));
                    s["cut_at_end"] = json!(true);
                }
                _ => s["cut_mode"] = json!("none"),
            }
            s
        }
        _ => {
            // Brother VC-500W (only supports full-cut or half-cut on each label; no reverse/uncollated)
            json!({
                "mode": if rng.coin() { "vivid" } else { "standard" },
                "cut_mode": "each_label",
                "half_cut": rng.coin(),
            })
        }
    };
    let final_copies = if family_idx == 5 {
        copies.min(4)
    } else {
        copies
    };
    (settings, page_count, final_copies)
}

/// Property test: 36 fixed-seed randomized single-device recovery samples across 6 native families.
#[tokio::test]
async fn recovery_equals_remainder_and_claims_in_order_across_36_seeded_samples() {
    let mut rng = Rng(SEED);
    let mut multi_chunk_verified = 0usize;
    let mut secondary_retry_verified = 0usize;

    for sample in 0..SAMPLE_COUNT {
        let env = TestEnv::new();
        let family_idx = sample % 6;
        // Every 6th sample on Epson/PT/QL/QL2/TDRJ tests high-copy multi-chunk recovery!
        let high_copy = family_idx < 5 && (sample / 6).is_multiple_of(2) && sample >= 6;
        let (printer, height, is_color) = setup_family_printer(&env, family_idx, sample).await;
        let (settings, page_count, copies) = build_settings(family_idx, &mut rng, high_copy);

        let min_w = if family_idx == 2 || family_idx == 3 || family_idx == 4 {
            360u32
        } else if is_color {
            640u32
        } else {
            180u32
        };
        let pages: Vec<String> = (0..page_count)
            .map(|i| {
                let w = min_w + (i as u32) * 8;
                if is_color {
                    make_rgba_png(w, height, (sample * 7 + i) as u32)
                } else {
                    make_luma_png(w, height, (sample * 7 + i) as u32)
                }
            })
            .collect();

        let (pst, prev) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": printer.id,
                    "pages_base64": pages,
                    "copies": copies,
                    "settings": settings,
                })),
            )
            .await;
        assert_eq!(
            pst,
            StatusCode::OK,
            "sample={sample} family={family_idx} preview failed: {prev}"
        );

        let (jst, created) = env
            .call(
                Method::POST,
                "/api/jobs/native",
                Some(json!({
                    "printer_id": printer.id,
                    "name": format!("Prop-{sample}"),
                    "pages_base64": pages,
                    "copies": copies,
                    "settings": prev["effective_settings"],
                    "media_signature": prev["media_signature"],
                    "target_fingerprint": prev["target_fingerprint"],
                    "plan_fingerprint": prev["plan_fingerprint"],
                    "idempotency_key": format!("r4-prop-orig-{sample}"),
                })),
            )
            .await;
        assert_eq!(jst, StatusCode::CREATED, "sample={sample}: {created}");
        let job_id = created["job"]["id"].as_str().unwrap().to_owned();

        let orig_records = env.state.store.job_page_records(&job_id).unwrap().unwrap();
        let total = orig_records.len();
        let confirmed = if high_copy {
            1 // mid-first-set interruption forces multi-chunk split
        } else {
            rng.range(1, total)
        };
        let resume_from = confirmed + 1;

        env.state
            .store
            .transition(&job_id, &["queued"], "sending", None, "开始", "job.sending")
            .unwrap();
        env.state
            .store
            .transition_with_outcome(
                &job_id,
                &["sending"],
                "needs_review",
                None,
                "中断",
                "job.uncertain",
                Some(confirmed),
                None,
            )
            .unwrap();

        let (rst, out) = env
            .call(
                Method::POST,
                &format!("/api/jobs/{job_id}/recover"),
                Some(json!({
                    "action": "retry",
                    "resume_from_page": resume_from,
                    "confirmed_pages": confirmed,
                    "idempotency_key": format!("r4-prop-rec-{sample}"),
                })),
            )
            .await;
        assert_eq!(
            rst,
            StatusCode::CREATED,
            "sample={sample} family={family_idx} settings={settings} resume={resume_from}/{total}: {out}"
        );
        let chunk_ids: Vec<String> = out["continuation_jobs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_str().unwrap().to_owned())
            .collect();
        assert!(!chunk_ids.is_empty());

        let mut actual_records = Vec::new();
        for cid in &chunk_ids {
            actual_records.extend(reencode_records(&env, &printer, cid));
        }
        let expected = &orig_records[confirmed..];
        assert_eq!(
            actual_records.len(),
            expected.len(),
            "sample={sample} family={family_idx} remainder len"
        );
        for (i, (exp, act)) in expected.iter().zip(actual_records.iter()).enumerate() {
            let page_no = resume_from + i;
            assert_eq!(
                act.pixel_digest, exp.pixel_digest,
                "sample={sample} family={family_idx} page {page_no} pixel digest"
            );
            assert_eq!(
                (act.pixel_format, act.width_dots, act.height_dots),
                (exp.pixel_format, exp.width_dots, exp.height_dots),
                "sample={sample} family={family_idx} page {page_no} format/dims"
            );
            assert_eq!(
                act.cut_after, exp.cut_after,
                "sample={sample} family={family_idx} page {page_no} cut_after (settings={settings})"
            );
            assert_eq!(
                act.half_cut_active(),
                exp.half_cut_active(),
                "sample={sample} family={family_idx} page {page_no} half_cut"
            );
        }

        // Verify strict physical claim order via Store::claim_with (including secondary retry on Chunk 1).
        if chunk_ids.len() >= 2 {
            multi_chunk_verified += 1;
            let (c0, _, _) = env
                .state
                .store
                .claim_with(|_, _| Some(()))
                .unwrap()
                .unwrap();
            assert_eq!(
                c0.id, chunk_ids[0],
                "sample={sample}: Chunk 0 must claim first"
            );
            if sample % 2 == 0 {
                secondary_retry_verified += 1;
                env.state
                    .store
                    .transition_with_outcome(
                        &c0.id,
                        &["sending"],
                        "needs_review",
                        None,
                        "二次中断",
                        "job.uncertain",
                        Some(0),
                        None,
                    )
                    .unwrap();
                let (rst2, out2) = env
                    .call(
                        Method::POST,
                        &format!("/api/jobs/{}/recover", c0.id),
                        Some(json!({
                            "action": "retry",
                            "resume_from_page": 1,
                            "confirmed_pages": 0,
                            "idempotency_key": format!("r4-prop-rec2-{sample}"),
                        })),
                    )
                    .await;
                assert_eq!(
                    rst2,
                    StatusCode::CREATED,
                    "sample={sample} secondary: {out2}"
                );
                let retried_id = out2["continuation_job"]["id"].as_str().unwrap().to_owned();
                let (c0_retry, _, _) = env
                    .state
                    .store
                    .claim_with(|_, _| Some(()))
                    .unwrap()
                    .unwrap();
                assert_eq!(
                    c0_retry.id, retried_id,
                    "sample={sample}: retried Chunk 0 MUST claim before Chunk 1"
                );
                env.state
                    .store
                    .transition(
                        &retried_id,
                        &["sending"],
                        "completed",
                        None,
                        "ok",
                        "job.completed",
                    )
                    .unwrap();
            } else {
                env.state
                    .store
                    .transition(
                        &c0.id,
                        &["sending"],
                        "completed",
                        None,
                        "ok",
                        "job.completed",
                    )
                    .unwrap();
            }
            for expected_id in &chunk_ids[1..] {
                let (next_claimed, _, _) = env
                    .state
                    .store
                    .claim_with(|_, _| Some(()))
                    .unwrap()
                    .unwrap();
                assert_eq!(
                    next_claimed.id, *expected_id,
                    "sample={sample}: strict chunk order"
                );
                env.state
                    .store
                    .transition(
                        &next_claimed.id,
                        &["sending"],
                        "completed",
                        None,
                        "ok",
                        "job.completed",
                    )
                    .unwrap();
            }
        }
    }

    assert!(
        multi_chunk_verified >= 10,
        "expected >=10 multi-chunk recovery samples, got {multi_chunk_verified}"
    );
    assert!(
        secondary_retry_verified >= 5,
        "expected >=5 secondary interruption retries, got {secondary_retry_verified}"
    );
}
