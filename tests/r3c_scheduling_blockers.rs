//! Reproduction and acceptance integration tests for r3c-fix-scheduling: Blockers 1 & 3.
#[allow(dead_code)]
mod r3b_scheduling_helpers;
#[allow(dead_code)]
mod unsupported_options_fixtures;

use axum::http::{Method, StatusCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, GrayImage, ImageDecoder, ImageFormat, Luma};
use label_printer_platform::{
    native_payload, print_profiles, print_settings::output_order, protocol::epson,
};
use r3b_scheduling_helpers::{add_epson, b64_luma, encode_queued_epson, epson_cap_colored};
use serde_json::json;
use std::io::Cursor;
use unsupported_options_fixtures::{TestEnv, epson_cap};

fn luma_png_with_y_band(width: u32, height: u32, y_start: u32, y_end_inclusive: u32) -> Vec<u8> {
    let mut img = GrayImage::from_pixel(width, height, Luma([255]));
    for y in y_start..=y_end_inclusive.min(height.saturating_sub(1)) {
        for x in 10..width.saturating_sub(10).max(11).min(width) {
            img.put_pixel(x, y, Luma([0]));
        }
    }
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

fn queued_output_widths(env: &TestEnv, job_id: &str) -> Vec<u32> {
    let job = env.state.store.job(job_id).unwrap().unwrap();
    let payload = env.state.store.job_payload(job_id).unwrap();
    let native = job.native.as_ref().unwrap();
    let pages = native_payload::unpack(&payload).unwrap();
    let copies = u16::try_from(job.copies).unwrap();
    let order = output_order(pages.len(), copies, &native.settings).unwrap();
    order
        .into_iter()
        .map(|i| {
            image::codecs::png::PngDecoder::new(Cursor::new(pages[i]))
                .unwrap()
                .dimensions()
                .0
        })
        .collect()
}

/// Blocker 1 (exact review-report scenario):
/// Two LW-Z5000 (24 mm), 4 labels with widths 211, 212, 213, 214, `reverse_order = true`,
/// static split (`split = true`, `copies = 1`). Preview order is 4, 3, 2, 1.
/// Before submit (direct API call without `plan_fingerprint`), one printer goes offline so static
/// split falls back to single device: stored job MUST preserve reversed order [214, 213, 212, 211]
/// (not flip to [211, 212, 213, 214]) AND when page 1 is 11,811 dots with `pre_print_cut = false`,
/// re-encoding the queued job MUST succeed with 11,811 dots last (not fail as overlong first page).
#[tokio::test]
async fn blocker1_static_split_single_device_fallback_preserves_reverse_order_and_encodes() {
    let env = TestEnv::new();
    let p1 = add_epson(
        &env,
        "Z5000-R3C-B1A",
        "LW-Z5000",
        "tcp://127.0.0.141:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let p2 = add_epson(
        &env,
        "Z5000-R3C-B1B",
        "LW-Z5000",
        "tcp://127.0.0.142:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let pages = vec![
        b64_luma(211, h, 0, 0),
        b64_luma(212, h, 0, 0),
        b64_luma(213, h, 0, 0),
        b64_luma(214, h, 0, 0),
    ];
    let settings = json!({
        "mode": "fast",
        "density": 0,
        "cut_mode": "after_job",
        "reverse_order": true,
        "pre_print_cut": false
    });

    let (pst, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p1.id,
                "candidate_printer_ids": [p1.id, p2.id],
                "scheduling_strategy": "model_and_media",
                "split": true,
                "pages_base64": pages,
                "copies": 1,
                "settings": settings,
            })),
        )
        .await;
    assert_eq!(pst, StatusCode::OK, "preview failed: {prev}");
    assert_eq!(prev["output_order"], json!([3, 2, 1, 0]));

    // Take p2 offline before submit -> static split falls back to single device p1.
    env.state
        .store
        .probe_result(
            &p2.id,
            &p2.config.target_fingerprint(),
            "offline",
            Some(epson_cap("LW-Z5000", 5, 0)),
            Some("离线".into()),
        )
        .unwrap();

    let (jst, created) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p1.id,
                "name": "Blocker1 Reversed Fallback",
                "pages_base64": pages,
                "copies": 1,
                "settings": prev["effective_settings"],
                "dispatch_mode": "pool",
                "scheduling_strategy": "model_and_media",
                "split": true,
                "candidate_targets": prev["scheduling"]["targets"],
                "media_signature": prev["media_signature"],
                "target_fingerprint": prev["target_fingerprint"],
                "idempotency_key": "r3c-b1-reversed-fallback-1",
            })),
        )
        .await;
    assert_eq!(jst, StatusCode::CREATED, "enqueue failed: {created}");
    let job_id = created["job"]["id"].as_str().unwrap();
    assert_eq!(
        queued_output_widths(&env, job_id),
        vec![214, 213, 212, 211],
        "fallback job must preserve reversed order 4,3,2,1"
    );
    let enc = encode_queued_epson(&env, &p1, job_id);
    assert_eq!(enc.leading_pad_dots, vec![60, 0, 0, 0]);

    // Second half of Blocker 1: page 1 is 11,811 dots (exact max_length_dots on LW-Z5000).
    // In reversed order (4, 3, 2, 1), the 11,811-dot page is LAST (pad=0) -> valid and MUST encode!
    let max_len = epson::max_length_dots(epson::profile("LW-Z5000").unwrap());
    assert_eq!(max_len, 11_811);
    let pages_max = vec![
        b64_luma(max_len, h, 0, 0),
        b64_luma(212, h, 0, 0),
        b64_luma(213, h, 0, 0),
        b64_luma(214, h, 0, 0),
    ];
    let (jst2, created2) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p1.id,
                "name": "Blocker1 MaxLen Reversed Fallback",
                "pages_base64": pages_max,
                "copies": 1,
                "settings": prev["effective_settings"],
                "dispatch_mode": "pool",
                "scheduling_strategy": "model_and_media",
                "split": true,
                "candidate_targets": prev["scheduling"]["targets"],
                "media_signature": prev["media_signature"],
                "target_fingerprint": prev["target_fingerprint"],
                "idempotency_key": "r3c-b1-maxlen-fallback-2",
            })),
        )
        .await;
    assert_eq!(
        jst2,
        StatusCode::CREATED,
        "maxlen enqueue failed: {created2}"
    );
    let job_id2 = created2["job"]["id"].as_str().unwrap();
    assert_eq!(
        queued_output_widths(&env, job_id2),
        vec![214, 213, 212, max_len]
    );
    // Must re-encode cleanly without "关闭打印前裁切后标签超长".
    let enc2 = encode_queued_epson(&env, &p1, job_id2);
    assert_eq!(enc2.leading_pad_dots, vec![60, 0, 0, 0]);
}

/// Blocker 1 sibling coverage: `reverse_order = true`, `mirror = true`, `collate = true`,
/// `cut_mode = every_n` across BOTH fallback paths (static split fallback & dynamic pool
/// single-device fallback) MUST preserve full plan (order, copies, mirror, cut phase, pads).
#[tokio::test]
async fn blocker1_sibling_fallbacks_preserve_reverse_mirror_collate_and_cut_phase() {
    let env = TestEnv::new();
    let p1 = add_epson(
        &env,
        "Z5000-SibA",
        "LW-Z5000",
        "tcp://127.0.0.145:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let p2 = add_epson(
        &env,
        "Z5000-SibB",
        "LW-Z5000",
        "tcp://127.0.0.146:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    // Asymmetric leading vs trailing blank margins so `mirror = true` visibly changes padding!
    // Page 0: lead=0, trail=60 (when mirrored -> lead=60 -> pad=0!)
    // Page 1: lead=60, trail=0 (when mirrored -> lead=0 -> pad=60!)
    let p0 = b64_luma(220, h, 0, 60);
    let p1_img = b64_luma(240, h, 60, 0);

    // 1) Dynamic pool (`copies = 3, collate = true, reverse_order = true, mirror = true, every_n = 3`)
    //    Preview with 2 printers, then p2 goes offline -> falls back to single device p1.
    let dyn_settings = json!({
        "mode": "fast",
        "density": 0,
        "cut_mode": "every_n",
        "cut_every_n": 3,
        "cut_first_group_n": 1,
        "reverse_order": true,
        "mirror": true,
        "collate": true,
        "pre_print_cut": false
    });
    let (dpst, dprev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p1.id,
                "candidate_printer_ids": [p1.id, p2.id],
                "scheduling_strategy": "model_and_media",
                "pages_base64": [&p0, &p1_img],
                "copies": 3,
                "settings": dyn_settings,
            })),
        )
        .await;
    assert_eq!(dpst, StatusCode::OK, "dyn preview failed: {dprev}");

    env.state
        .store
        .probe_result(
            &p2.id,
            &p2.config.target_fingerprint(),
            "offline",
            Some(epson_cap("LW-Z5000", 5, 0)),
            Some("离线".into()),
        )
        .unwrap();

    let (djst, dcreated) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p1.id,
                "name": "Dynamic Single Fallback Reverse Mirror Collate",
                "pages_base64": [&p0, &p1_img],
                "copies": 3,
                "settings": dprev["effective_settings"],
                "dispatch_mode": "pool",
                "scheduling_strategy": "model_and_media",
                "candidate_targets": dprev["scheduling"]["targets"],
                "media_signature": dprev["media_signature"],
                "target_fingerprint": dprev["target_fingerprint"],
                "idempotency_key": "r3c-b1-sib-dyn-1",
            })),
        )
        .await;
    assert_eq!(djst, StatusCode::CREATED, "dyn fallback failed: {dcreated}");
    let djob_id = dcreated["job"]["id"].as_str().unwrap();
    // Reversed collated order of [p0(220), p1(240)] x 3 = [240, 220, 240, 220, 240, 220].
    assert_eq!(
        queued_output_widths(&env, djob_id),
        vec![240, 220, 240, 220, 240, 220]
    );
    let denc = encode_queued_epson(&env, &p1, djob_id);
    // Cut phase: every 3 with first=1 -> cuts at positions 1, 4, 6.
    assert_eq!(denc.cut_after, vec![true, false, false, true, false, true]);
    // Group starts at indices 0 (240, mirrored lead=0 -> pad=60), 1 (220, mirrored lead=60 -> pad=0),
    // and 4 (240, mirrored lead=0 -> pad=60).
    assert_eq!(denc.leading_pad_dots, vec![60, 0, 0, 0, 60, 0]);

    // 2) Static split (`split = true, copies = 1`) with mirror + reverse_order + every_n=2,
    //    p2 still offline -> falls back to single device p1.
    let stat_settings = json!({
        "mode": "fast",
        "density": 0,
        "cut_mode": "every_n",
        "cut_every_n": 2,
        "reverse_order": true,
        "mirror": true,
        "pre_print_cut": false
    });
    let (spst, sprev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p1.id,
                "candidate_printer_ids": [p1.id, p2.id],
                "scheduling_strategy": "model_and_media",
                "split": true,
                "pages_base64": [&p0, &p1_img, &p0],
                "copies": 1,
                "settings": stat_settings,
            })),
        )
        .await;
    assert_eq!(spst, StatusCode::OK, "stat preview failed: {sprev}");
    let (sjst, screated) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p1.id,
                "name": "Static Single Fallback Reverse Mirror",
                "pages_base64": [&p0, &p1_img, &p0],
                "copies": 1,
                "settings": sprev["effective_settings"],
                "dispatch_mode": "pool",
                "scheduling_strategy": "model_and_media",
                "split": true,
                "candidate_targets": sprev["scheduling"]["targets"],
                "media_signature": sprev["media_signature"],
                "target_fingerprint": sprev["target_fingerprint"],
                "idempotency_key": "r3c-b1-sib-stat-1",
            })),
        )
        .await;
    assert_eq!(
        sjst,
        StatusCode::CREATED,
        "stat fallback failed: {screated}"
    );
    let sjob_id = screated["job"]["id"].as_str().unwrap();
    assert_eq!(queued_output_widths(&env, sjob_id), vec![220, 240, 220]);
    let senc = encode_queued_epson(&env, &p1, sjob_id);
    assert_eq!(senc.cut_after, vec![false, true, true]);
    // Mirrored p0 (lead=60 -> pad=0) at index 0 & 2 -> pads [0, 0, 0]!
    assert_eq!(senc.leading_pad_dots, vec![0, 0, 0]);
}

/// Blocker 3 (exact review-report scenario):
/// Two 24 mm LW-Z5000: p_std has standard tape (TR=0), p_selflam has self-laminating tape (TR=16).
/// Image has a black block ONLY in rows 102..=131 (outside self-lam's printable white zone y < 60).
/// 1) Under `width_and_color` without a dedicated self-lam variant, p_selflam MUST NOT be treated
///    as equivalent to p_std (rejected with "可打印区域不同").
/// 2) Even when an explicit variant is supplied for p_selflam, assigning a page whose dark ink is
///    100% masked out by the self-laminating zone MUST be rejected ("内容超出可打印区域") instead
///    of encoding an all-white label.
/// 3) When a valid page WITH ink inside rows 0..55 is supplied via an explicit self-lam variant,
///    split preview MUST return the target device's self-laminating `profile` (`label_shape`) on
///    that segment, and intentionally all-white pages remain allowed.
#[tokio::test]
async fn blocker3_printable_area_matching_segment_profile_and_total_mask_rejection() {
    let env = TestEnv::new();
    let p_std = add_epson(
        &env,
        "Z5000-STD",
        "LW-Z5000",
        "tcp://127.0.0.143:9100",
        24,
        epson_cap_colored("LW-Z5000", 5, 0),
    )
    .await;
    let p_selflam = add_epson(
        &env,
        "Z5000-SELFLAM",
        "LW-Z5000",
        "tcp://127.0.0.144:9100",
        24,
        epson_cap_colored("LW-Z5000", 5, 16),
    )
    .await;
    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let masked_png = luma_png_with_y_band(200, h, 102, 131);
    let masked_b64 = STANDARD.encode(&masked_png);
    let settings = json!({
        "mode": "fast",
        "density": 0,
        "cut_mode": "each_label",
        "pre_print_cut": true
    });

    // 1) Without an explicit variant, p_selflam cannot share primary's printable area.
    let (st1, prev1) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p_std.id,
                "candidate_printer_ids": [p_std.id, p_selflam.id],
                "scheduling_strategy": "width_and_color",
                "split": true,
                "pages_base64": [&masked_b64, &masked_b64],
                "copies": 1,
                "settings": settings,
            })),
        )
        .await;
    assert_eq!(st1, StatusCode::OK, "preview1 failed: {prev1}");
    let cand_sl = prev1["scheduling"]["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["printer_id"] == p_selflam.id)
        .unwrap();
    assert_eq!(
        cand_sl["eligible"], false,
        "self-lam must not match standard printable area without variant: {cand_sl}"
    );
    assert!(
        cand_sl["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r.as_str().unwrap_or("").contains("可打印区域")),
        "expected printable-area mismatch reason, got: {cand_sl}"
    );
    assert_eq!(prev1["split_plan"]["split_active"], false);

    // 2) Even with an explicit variant (or fixed print) targeting p_selflam, a page whose ink is
    //    100% masked out by TR=16 MUST be rejected ("内容超出可打印区域").
    let (st_fixed, err_fixed) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p_selflam.id,
                "pages_base64": [&masked_b64],
                "copies": 1,
                "settings": settings,
            })),
        )
        .await;
    assert_eq!(
        st_fixed,
        StatusCode::BAD_REQUEST,
        "100% masked content on self-lam must be rejected: {err_fixed}"
    );
    assert!(
        err_fixed["error"]
            .as_str()
            .unwrap_or("")
            .contains("可打印区域"),
        "unexpected error: {err_fixed}"
    );

    let (st2, prev2) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p_std.id,
                "candidate_printer_ids": [p_std.id, p_selflam.id],
                "scheduling_strategy": "width_and_color",
                "split": true,
                "pages_base64": [&masked_b64, &masked_b64],
                "copies": 1,
                "settings": settings,
                "variants": [{
                    "variant_id": "v1",
                    "representative_printer_id": p_selflam.id,
                    "settings": settings,
                    "pages_base64": [&masked_b64, &masked_b64]
                }],
            })),
        )
        .await;
    assert_eq!(st2, StatusCode::OK, "preview2 failed: {prev2}");
    // Variant v1 / p_selflam must NOT receive masked pages!
    assert_eq!(
        prev2["split_plan"]["split_active"], false,
        "masked content must not be split onto self-lam: {prev2}"
    );

    // 3) Valid content inside rows 10..=40 via explicit variant -> split succeeds and carries
    //    target device's self-laminating `profile.label_shape` on its segment!
    let valid_selflam_b64 = STANDARD.encode(luma_png_with_y_band(200, h, 10, 40));
    let (st3, prev3) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p_std.id,
                "candidate_printer_ids": [p_std.id, p_selflam.id],
                "scheduling_strategy": "width_and_color",
                "split": true,
                "pages_base64": [&masked_b64, &masked_b64],
                "copies": 1,
                "settings": settings,
                "variants": [{
                    "variant_id": "v1",
                    "representative_printer_id": p_selflam.id,
                    "settings": settings,
                    "pages_base64": [&valid_selflam_b64, &valid_selflam_b64]
                }],
            })),
        )
        .await;
    assert_eq!(st3, StatusCode::OK, "preview3 failed: {prev3}");
    assert_eq!(prev3["split_plan"]["split_active"], true, "{prev3}");
    let segs = prev3["split_plan"]["segments"].as_array().unwrap();
    let sl_seg = segs
        .iter()
        .find(|s| s["printer_id"] == p_selflam.id)
        .expect("self-lam segment present");
    assert_eq!(
        sl_seg["profile"]["label_shape"]["kind"], "self_laminating",
        "segment must carry target device's self-laminating profile: {sl_seg}"
    );
    let std_seg = segs
        .iter()
        .find(|s| s["printer_id"] == p_std.id)
        .expect("std segment present");
    assert!(
        std_seg["profile"]["label_shape"].is_null(),
        "standard segment should have null label_shape: {std_seg}"
    );

    // 4) Intentionally all-white label on self-lam MUST still be accepted.
    let blank_img = GrayImage::from_pixel(200, h, Luma([255]));
    let mut blank_out = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(blank_img)
        .write_to(&mut blank_out, ImageFormat::Png)
        .unwrap();
    let blank_b64 = STANDARD.encode(blank_out.into_inner());
    let (st_blank, prev_blank) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p_selflam.id,
                "pages_base64": [&blank_b64],
                "copies": 1,
                "settings": settings,
            })),
        )
        .await;
    assert_eq!(
        st_blank,
        StatusCode::OK,
        "intentionally blank page must remain allowed: {prev_blank}"
    );
    let _ = print_profiles::profile(&p_selflam, &Default::default());
}
