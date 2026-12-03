//! Reproduction and acceptance tests for r3c-fix-scheduling:
//! - Blocker 6 (dynamic cross-vendor pool aggregates full cut, half cut, and pre-print cut across
//!   surviving candidates; disagreements become uncertain)
//! - Should-Fix Row 3 backend (dynamic cut/half-cut/pre-cut union ONLY over budget-feasible
//!   partitions, with per-page definite vs uncertain pre-print cut markers).
#[allow(dead_code)]
mod r3b_scheduling_helpers;
#[allow(dead_code)]
mod unsupported_options_fixtures;

use axum::http::{Method, StatusCode};
use label_printer_platform::{print_profiles, protocol::epson};
use r3b_scheduling_helpers::{add_epson, b64_luma, epson_cap_colored};
use serde_json::json;
use unsupported_options_fixtures::{TestEnv, brother_pt_cap, epson_cap};

/// Blocker 6 (exact review-report scenario):
/// Dynamic cross-vendor pool (`width_and_color`): Epson LW-Z5000 (`half_cut=false`, `each_label`)
/// + Brother PT-P950NW (`half_cut=true`, `each_label`), 4 output pages.
/// Every page's `half_cut_after_uncertain` MUST be `true` so both UIs render "待定" instead of
/// definite "全切". When both candidates agree on `half_cut=false`, `half_cut_after_uncertain`
/// MUST be all `false`.
#[tokio::test]
async fn blocker6_dynamic_cross_vendor_half_cut_aggregates_and_marks_uncertain() {
    let env = TestEnv::new();
    let eps = add_epson(
        &env,
        "Z5000-Ref",
        "LW-Z5000",
        "tcp://127.0.0.161:9100",
        24,
        epson_cap_colored("LW-Z5000", 5, 0),
    )
    .await;
    let bro = env
        .add_ready(
            json!({
                "name": "P950NW-HalfCut",
                "manufacturer": "Brother",
                "model": "PT-P950NW",
                "adapter": "brother_raster",
                "endpoint": "tcp://127.0.0.162:9100",
                "media_width_mm": 24,
                "enabled": true,
            }),
            brother_pt_cap(0x70, 24, 1),
        )
        .await;

    let eps_h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let bro_h = print_profiles::profile(&bro, &print_profiles::defaults(&bro).unwrap())
        .unwrap()
        .printable_height_points;
    let eps_page = b64_luma(600, eps_h, 0, 0);
    let bro_page = b64_luma(600, bro_h, 0, 0);

    // 1) Disagreement: Epson half_cut=false vs Brother half_cut=true.
    let (st, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": eps.id,
                "candidate_printer_ids": [eps.id, bro.id],
                "scheduling_strategy": "width_and_color",
                "pages_base64": [&eps_page],
                "copies": 4,
                "settings": {
                    "mode": "fast",
                    "density": 0,
                    "cut_mode": "each_label",
                    "half_cut": false,
                    "pre_print_cut": true,
                },
                "variants": [{
                    "variant_id": "v_bro",
                    "representative_printer_id": bro.id,
                    "settings": {
                        "mode": "standard",
                        "cut_mode": "each_label",
                        "half_cut": true,
                    },
                    "pages_base64": [&bro_page],
                }],
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "cross-vendor preview failed: {prev}");
    assert_eq!(prev["auto_distribute"], json!(true));
    assert_eq!(prev["cut_after"], json!([true, true, true, true]));
    assert_eq!(
        prev["cut_after_uncertain"],
        json!([false, false, false, false])
    );
    assert_eq!(
        prev["half_cut_after_uncertain"],
        json!([true, true, true, true]),
        "Epson half_cut=false + Brother half_cut=true MUST mark half_cut_after_uncertain=true: {prev}"
    );
    // Page 0 can pre-print cut on Epson or not on Brother -> pre_print_cut_uncertain[0] == true.
    assert_eq!(
        prev["pre_print_cut_uncertain"][0],
        json!(true),
        "Epson precut + Brother no-precut must mark page 0 pre_print_cut_uncertain=true: {prev}"
    );

    // 2) Agreement: both Epson and Brother have half_cut=false.
    let (st2, prev2) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": eps.id,
                "candidate_printer_ids": [eps.id, bro.id],
                "scheduling_strategy": "width_and_color",
                "pages_base64": [&eps_page],
                "copies": 4,
                "settings": {
                    "mode": "fast",
                    "density": 0,
                    "cut_mode": "each_label",
                    "half_cut": false,
                    "pre_print_cut": true,
                },
                "variants": [{
                    "variant_id": "v_bro",
                    "representative_printer_id": bro.id,
                    "settings": {
                        "mode": "standard",
                        "cut_mode": "each_label",
                        "half_cut": false,
                    },
                    "pages_base64": [&bro_page],
                }],
            })),
        )
        .await;
    assert_eq!(st2, StatusCode::OK, "agreement preview failed: {prev2}");
    assert_eq!(
        prev2["half_cut_after_uncertain"],
        json!([false, false, false, false]),
        "when both candidates agree half_cut=false, half_cut_after_uncertain must be false: {prev2}"
    );
    assert_eq!(prev2["half_cut_after"], json!([false, false, false, false]));
}

/// Should-Fix Row 3a (exact review-report scenario):
/// Two identical agents that can each hold at most 23 pages (<= 10 MB) with 46 total pages:
/// the ONLY budget-feasible partition is 23 + 23, so page 23 (index 22) MUST be a definite cut
/// (`cut_after[22] == true, cut_after_uncertain[22] == false`), and pages 1..=22 / 24..=45 MUST
/// be definite non-cuts (`cut_after == false, cut_after_uncertain == false`).
/// Also checks a slightly smaller page where each agent holds up to 25 pages -> indices 20..=24
/// are uncertain while indices 0..20 and 25..45 remain definite non-cuts!
#[tokio::test]
async fn row3_budget_feasible_partitions_resolve_definite_cuts_and_narrow_uncertainty() {
    let env = TestEnv::new();
    let ag_a = add_epson(
        &env,
        "Z5000-Agent-A",
        "LW-Z5000",
        "agent://ag-row3a/usb/dev-1",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let ag_b = add_epson(
        &env,
        "Z5000-Agent-B",
        "LW-Z5000",
        "agent://ag-row3b/usb/dev-2",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;

    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    // Each raster column on LW-Z5000 24mm (240 pins -> 30 B/col + 8 B header = 38 B/col).
    // 10 MB = 10,485,760 B. 10,485,760 / 23 = 455,902 B/page (~11,997 cols -> clamp to max_length!).
    // Wait: LW-Z5000 300dpi max_length_dots = 11,811 dots -> 11,811 * 38 = 448,818 B/page!
    // Check: 23 * 448,818 = 10,322,814 B <= 10,485,760 B; 24 * 448,818 = 10,771,632 B > 10,485,760 B!
    let page_23max = b64_luma(11_800, h, 0, 0);
    let settings = json!({
        "mode": "fast",
        "density": 0,
        "cut_mode": "after_job",
        "pre_print_cut": true,
    });

    let (st, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": ag_a.id,
                "candidate_printer_ids": [ag_a.id, ag_b.id],
                "scheduling_strategy": "model_and_media",
                "pages_base64": [&page_23max],
                "copies": 46,
                "settings": settings,
            })),
        )
        .await;
    assert_eq!(
        st,
        StatusCode::OK,
        "46-page 23+23 agent preview failed: {prev}"
    );
    assert_eq!(prev["auto_distribute"], json!(true));
    let cut_after: Vec<bool> = serde_json::from_value(prev["cut_after"].clone()).unwrap();
    let cut_unc: Vec<bool> = serde_json::from_value(prev["cut_after_uncertain"].clone()).unwrap();
    let precut: Vec<bool> = serde_json::from_value(prev["pre_print_cut_before"].clone()).unwrap();
    let precut_unc: Vec<bool> =
        serde_json::from_value(prev["pre_print_cut_uncertain"].clone()).unwrap();
    assert_eq!(cut_after.len(), 46);
    assert_eq!(cut_unc.len(), 46);
    // ONLY 23 + 23 is budget-feasible: index 22 (page 23) and index 45 (page 46) are DEFINITE cuts!
    for idx in 0..46 {
        let expected_cut = idx == 22 || idx == 45;
        assert_eq!(
            cut_after[idx],
            expected_cut,
            "page {} cut_after mismatch (23+23 exact split)",
            idx + 1
        );
        assert!(
            !cut_unc[idx],
            "page {} must NOT be uncertain when only 23+23 is budget-feasible",
            idx + 1
        );
        // Likewise, ONLY page 1 (index 0) and page 24 (index 23) can start a segment -> definite pre-cut!
        let expected_precut = idx == 0 || idx == 23;
        assert_eq!(
            precut[idx],
            expected_precut,
            "page {} pre_print_cut_before mismatch (23+23 exact split)",
            idx + 1
        );
        assert!(
            !precut_unc[idx],
            "page {} pre_print_cut_uncertain must be false when only 23+23 is feasible",
            idx + 1
        );
    }
    assert_eq!(prev["pre_print_cut_estimated"], json!(false));

    // Slightly shorter label (10,800 dots -> ~410,400 B/page -> max 25 pages per 10 MB agent):
    // Feasible 2-chunk splits for 46 pages are 21+25, 22+24, 23+23, 24+22, 25+21 -> ONLY indices 20..=24 uncertain!
    let page_25max = b64_luma(10_800, h, 0, 0);
    let (st2, prev2) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": ag_a.id,
                "candidate_printer_ids": [ag_a.id, ag_b.id],
                "scheduling_strategy": "model_and_media",
                "pages_base64": [&page_25max],
                "copies": 46,
                "settings": settings,
            })),
        )
        .await;
    assert_eq!(st2, StatusCode::OK, "46-page 25max preview failed: {prev2}");
    let cut_unc2: Vec<bool> = serde_json::from_value(prev2["cut_after_uncertain"].clone()).unwrap();
    assert_eq!(cut_unc2.len(), 46);
    for (idx, &unc) in cut_unc2.iter().enumerate() {
        let expect_unc = (20..=24).contains(&idx);
        assert_eq!(
            unc,
            expect_unc,
            "page {} cut_after_uncertain mismatch for max-25 agents on 46 pages",
            idx + 1
        );
    }
}

/// Should-Fix Row 3b (exact review-report scenario):
/// Two identical Epsons, `cut_mode = every_n`, `cut_every_n = 2`, `pre_print_cut = true`, 4 pages
/// with dark ink at column 0:
/// Pages 1 and 3 (indices 0 and 2) are ALWAYS group starts -> definite `pre_print_cut_before`,
/// `pre_print_cut_uncertain = [false; 4]`, `pre_print_cut_estimated = false`!
/// By contrast, `after_job` + `pre_print_cut = true` on 4 pages has page 1 definite (`true, false`)
/// and pages 2..=4 uncertain (`false, true`).
#[tokio::test]
async fn row3_dynamic_epson_definite_vs_uncertain_pre_print_cut_per_page() {
    let env = TestEnv::new();
    let eps_a = add_epson(
        &env,
        "Z5000-A",
        "LW-Z5000",
        "tcp://127.0.0.163:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let eps_b = add_epson(
        &env,
        "Z5000-B",
        "LW-Z5000",
        "tcp://127.0.0.164:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let dark_page = b64_luma(600, h, 0, 0);

    // 1) EveryN(2) + pre_print_cut=true, 4 pages: definite [true, false, true, false]!
    let (st, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": eps_a.id,
                "candidate_printer_ids": [eps_a.id, eps_b.id],
                "scheduling_strategy": "model_and_media",
                "pages_base64": [&dark_page],
                "copies": 4,
                "settings": {
                    "mode": "fast",
                    "density": 0,
                    "cut_mode": "every_n",
                    "cut_every_n": 2,
                    "pre_print_cut": true,
                },
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "EveryN(2) preview failed: {prev}");
    assert_eq!(prev["auto_distribute"], json!(true));
    assert_eq!(prev["cut_after"], json!([false, true, false, true]));
    assert_eq!(
        prev["cut_after_uncertain"],
        json!([false, false, false, false])
    );
    assert_eq!(
        prev["pre_print_cut_before"],
        json!([true, false, true, false]),
        "EveryN(2) must mark pages 1 & 3 as definite pre_print_cut_before: {prev}"
    );
    assert_eq!(
        prev["pre_print_cut_uncertain"],
        json!([false, false, false, false]),
        "EveryN(2) must mark pre_print_cut_uncertain all false: {prev}"
    );
    assert_eq!(prev["pre_print_cut_estimated"], json!(false));

    // 2) AfterJob + pre_print_cut=true, 4 pages: page 0 definite, pages 1..=3 uncertain!
    let (st2, prev2) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": eps_a.id,
                "candidate_printer_ids": [eps_a.id, eps_b.id],
                "scheduling_strategy": "model_and_media",
                "pages_base64": [&dark_page],
                "copies": 4,
                "settings": {
                    "mode": "fast",
                    "density": 0,
                    "cut_mode": "after_job",
                    "pre_print_cut": true,
                },
            })),
        )
        .await;
    assert_eq!(st2, StatusCode::OK, "AfterJob preview failed: {prev2}");
    assert_eq!(
        prev2["pre_print_cut_before"],
        json!([true, false, false, false]),
        "page 1 must be definite pre_print_cut_before even in AfterJob dynamic pool: {prev2}"
    );
    assert_eq!(
        prev2["pre_print_cut_uncertain"],
        json!([false, true, true, true]),
        "pages 2..4 must be uncertain pre_print_cut in AfterJob dynamic pool: {prev2}"
    );
    assert_eq!(prev2["pre_print_cut_estimated"], json!(true));
}
