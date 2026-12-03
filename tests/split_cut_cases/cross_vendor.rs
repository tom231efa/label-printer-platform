//! Cross-vendor split parity tests covering chain order and differing `cut_every_n` intervals.
use super::{Harness, encode_stored_job, make_png, parse_bools, parse_opt_bools};
use axum::http::{Method, StatusCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use label_printer_platform::{
    model::{Job, Printer},
    print_settings::{CutMode, PrintMode, PrintSettings},
    scheduling_split::cut_group_size,
};
use serde_json::json;

struct CrossCase {
    name: &'static str,
    brother_count: usize,
    brother_queues: &'static [usize],
    epson_queue: usize,
    total_pages: usize,
    brother_settings: PrintSettings,
    epson_settings: PrintSettings,
    expected_ranges: &'static [(usize, usize)],
}

#[tokio::test]
async fn cross_vendor_split_parity_including_chain_order_and_differing_cut_every_n() {
    let cases = [
        CrossCase {
            name: "brother_first_every2_chain",
            brother_count: 1,
            brother_queues: &[0],
            epson_queue: 1,
            total_pages: 6,
            brother_settings: PrintSettings {
                mode: PrintMode::Standard,
                cut_mode: CutMode::EveryN,
                cut_every_n: Some(2),
                chain_print: true,
                ..Default::default()
            },
            epson_settings: PrintSettings {
                mode: PrintMode::Fast,
                density: Some(0),
                cut_mode: CutMode::EveryN,
                cut_every_n: Some(2),
                ..Default::default()
            },
            expected_ranges: &[(1, 4), (5, 6)],
        },
        CrossCase {
            name: "epson_first_every2_brother_final_chain",
            brother_count: 1,
            brother_queues: &[1],
            epson_queue: 0,
            total_pages: 6,
            brother_settings: PrintSettings {
                mode: PrintMode::Standard,
                cut_mode: CutMode::EveryN,
                cut_every_n: Some(2),
                chain_print: true,
                ..Default::default()
            },
            epson_settings: PrintSettings {
                mode: PrintMode::Fast,
                density: Some(0),
                cut_mode: CutMode::EveryN,
                cut_every_n: Some(2),
                ..Default::default()
            },
            expected_ranges: &[(1, 4), (5, 6)],
        },
        CrossCase {
            name: "differing_n_three_printers_2_3_2",
            brother_count: 2,
            brother_queues: &[0, 2],
            epson_queue: 1,
            total_pages: 12,
            brother_settings: PrintSettings {
                mode: PrintMode::Standard,
                cut_mode: CutMode::EveryN,
                cut_every_n: Some(2),
                ..Default::default()
            },
            epson_settings: PrintSettings {
                mode: PrintMode::Fast,
                density: Some(0),
                cut_mode: CutMode::EveryN,
                cut_every_n: Some(3),
                ..Default::default()
            },
            // Ranks by queue depth: Brother0 (q=0, N=2), Epson (q=1, N=3), Brother1 (q=2, N=2).
            // Water-fill on 12 pages: 5, 4, 3 -> ends 5, 9, 12.
            // Align seg0 (N=2): round(5, 2) = 6 -> 1..=6.
            // Align seg1 (N=3): raw_len = 9 - 6 = 3 -> round(3, 3) = 3 -> 7..=9.
            // Final seg2 (N=2): 10..=12 (3 pages).
            expected_ranges: &[(1, 6), (7, 9), (10, 12)],
        },
        CrossCase {
            name: "differing_n_total_le_first_n_no_split",
            brother_count: 1,
            brother_queues: &[0],
            epson_queue: 1,
            total_pages: 3,
            brother_settings: PrintSettings {
                mode: PrintMode::Standard,
                cut_mode: CutMode::EveryN,
                cut_every_n: Some(4),
                ..Default::default()
            },
            epson_settings: PrintSettings {
                mode: PrintMode::Fast,
                density: Some(0),
                cut_mode: CutMode::EveryN,
                cut_every_n: Some(2),
                ..Default::default()
            },
            expected_ranges: &[(1, 3)],
        },
    ];

    for case in cases {
        let h = Harness::new();
        let brothers: Vec<Printer> = (0..case.brother_count)
            .map(|i| {
                let p = h.add_brother(&format!("Brother-{i}"), 19700 + i as u16);
                h.seed_queue_pages(&p, case.brother_queues[i], &format!("bseed-{i}"));
                p
            })
            .collect();
        let epson = h.add_epson("Epson-0", 90);
        h.seed_queue_pages(&epson, case.epson_queue, "eseed-0");

        let b_b64: Vec<String> = (0..case.total_pages)
            .map(|i| STANDARD.encode(make_png(57 + i as u32, 150)))
            .collect();
        let e_b64: Vec<String> = (0..case.total_pages)
            .map(|i| STANDARD.encode(make_png(60 + i as u32, 120)))
            .collect();
        let mut candidate_ids: Vec<String> = brothers[1..].iter().map(|p| p.id.clone()).collect();
        candidate_ids.push(epson.id.clone());

        let (pcode, preview) = h
            .call(
                Method::POST,
                "/api/print/preview",
                Some(&json!({
                    "printer_id": brothers[0].id,
                    "pages_base64": b_b64,
                    "copies": 1,
                    "settings": case.brother_settings,
                    "candidate_printer_ids": candidate_ids,
                    "scheduling_strategy": "width_and_color",
                    "split": true,
                    "variants": [{
                        "variant_id": "v1",
                        "representative_printer_id": epson.id,
                        "settings": case.epson_settings,
                        "pages_base64": e_b64
                    }]
                })),
            )
            .await;
        assert_eq!(pcode, StatusCode::OK, "{}: {preview}", case.name);

        let segments = preview["split_plan"]["segments"].as_array().unwrap();
        let ranges: Vec<(usize, usize)> = segments
            .iter()
            .map(|s| {
                (
                    s["page_start"].as_u64().unwrap() as usize,
                    s["page_end"].as_u64().unwrap() as usize,
                )
            })
            .collect();
        assert_eq!(ranges, case.expected_ranges, "{}", case.name);

        let split_active = preview["split_plan"]["split_active"].as_bool().unwrap();
        let epson_effective = preview["variants"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["variant_id"] == "v1")
            .unwrap()["effective_settings"]
            .clone();
        let submit = json!({
            "printer_id": brothers[0].id,
            "name": format!("cross-{}", case.name),
            "pages_base64": b_b64,
            "copies": 1,
            "settings": preview["effective_settings"],
            "media_signature": preview["media_signature"],
            "target_fingerprint": preview["target_fingerprint"],
            "idempotency_key": format!("cross-key-{}", case.name),
            "dispatch_mode": "pool",
            "scheduling_strategy": "width_and_color",
            "candidate_targets": preview["scheduling"]["targets"],
            "split": split_active,
            "variants": [{
                "variant_id": "v1",
                "representative_printer_id": epson.id,
                "settings": epson_effective,
                "pages_base64": e_b64
            }]
        });
        let (scode, created) = h
            .call(Method::POST, "/api/jobs/native", Some(&submit))
            .await;
        assert_eq!(scode, StatusCode::CREATED, "{}: {created}", case.name);

        let jobs: Vec<Job> = if split_active {
            serde_json::from_value(created["jobs"].clone()).unwrap()
        } else {
            vec![serde_json::from_value(created["job"].clone()).unwrap()]
        };
        assert_eq!(jobs.len(), segments.len(), "{}", case.name);

        let mut covered_indices = Vec::new();
        for (idx, (seg, job)) in segments.iter().zip(&jobs).enumerate() {
            let is_final = idx + 1 == segments.len();
            let wire = encode_stored_job(&h.state, job);
            let native = job.native.as_ref().unwrap();
            let step = cut_group_size(&native.settings);
            let count = seg["page_count"].as_u64().unwrap() as usize;
            if step > 1 && !is_final {
                assert_eq!(
                    count % step,
                    0,
                    "{}: seg {idx} count {count} % {step}",
                    case.name
                );
            }
            if split_active {
                assert_eq!(
                    parse_bools(&seg["cut_after"]),
                    wire.cut_after,
                    "{}",
                    case.name
                );
                assert_eq!(
                    parse_opt_bools(&seg["half_cut_after"]),
                    wire.half_cut_after,
                    "{}",
                    case.name
                );
                let seg_settings: PrintSettings =
                    serde_json::from_value(seg["effective_settings"].clone()).unwrap();
                assert_eq!(seg_settings, native.settings, "{}", case.name);
            }
            let base = if seg["variant_id"] == "v1" {
                60u32
            } else {
                57u32
            };
            covered_indices.extend(wire.page_widths.iter().map(|&w| (w - base) as usize));
        }
        assert_eq!(
            covered_indices,
            (0..case.total_pages).collect::<Vec<_>>(),
            "{}: pages lost, duplicated, or reordered",
            case.name
        );

        if case.name == "brother_first_every2_chain" {
            assert!(!jobs[0].native.as_ref().unwrap().settings.chain_print);
            assert_eq!(
                encode_stored_job(&h.state, &jobs[0]).cut_after,
                vec![false, true, false, true]
            );
            assert_eq!(
                encode_stored_job(&h.state, &jobs[1]).cut_after,
                vec![false, true]
            );
        } else if case.name == "epson_first_every2_brother_final_chain" {
            assert!(jobs[1].native.as_ref().unwrap().settings.chain_print);
            assert_eq!(
                encode_stored_job(&h.state, &jobs[0]).cut_after,
                vec![false, true, false, true]
            );
            assert_eq!(
                encode_stored_job(&h.state, &jobs[1]).cut_after,
                vec![false, false]
            );
        }
    }
}
