//! End-to-end parity tests for group-aligned multi-device splitting, non-final end-cut handling,
//! and honest per-segment cut/half-cut previews across Brother, Epson, and cross-vendor pools.
#[path = "split_cut_cases/cross_vendor.rs"]
mod cross_vendor;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, GrayImage, ImageFormat, Luma};
use label_printer_platform::{
    AppState, api,
    config::Config,
    model::{Job, Printer, PrinterInput, digest_hex, now},
    native_payload, print_profiles,
    print_settings::{CutMode, NativeJob, PrintMode, PrintSettings, output_order},
    protocol::{brother, epson},
    scheduling_split::cut_group_size,
};
use serde_json::{Value, json};
use std::io::Cursor;
use tower::ServiceExt;

struct Harness {
    state: AppState,
    token: String,
    router: Router,
}

impl Harness {
    fn new() -> Self {
        let token = format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
        let state = AppState::new(Config {
            listen: "127.0.0.1:0".into(),
            database: ":memory:".into(),
            token: token.clone(),
            allow_loopback: true,
            allow_http_login: false,
            workers: 1,
            public_origin: None,
            allowed_ports: vec![label_printer_platform::config::PortRange::range(
                1024, 65535,
            )],
            job_payload_retention_days: 30,
            audit_retention_days: 180,
        })
        .unwrap();
        let router = api::router(state.clone());
        Self {
            state,
            token,
            router,
        }
    }

    async fn call(&self, method: Method, path: &str, body: Option<&Value>) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("host", "127.0.0.1:8080")
            .header("authorization", format!("Bearer {}", self.token));
        let bytes = if let Some(body) = body {
            req = req.header("content-type", "application/json");
            serde_json::to_vec(body).unwrap()
        } else {
            Vec::new()
        };
        let response = self
            .router
            .clone()
            .oneshot(req.body(Body::from(bytes)).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let raw = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let value = serde_json::from_slice(&raw)
            .unwrap_or_else(|_| json!({ "text": String::from_utf8_lossy(&raw) }));
        (status, value)
    }

    fn add_brother(&self, name: &str, port: u16) -> Printer {
        let p = self
            .state
            .store
            .add_printer(PrinterInput {
                name: name.into(),
                manufacturer: "Brother".into(),
                model: "PT-P950NW".into(),
                location: "Test".into(),
                adapter: "brother_raster".into(),
                endpoint: format!("tcp://127.0.0.1:{port}"),
                web_url: None,
                media_width_mm: Some(12),
                enabled: true,
            })
            .unwrap();
        self.state
            .store
            .probe_result(
                &p.id,
                &p.config.target_fingerprint(),
                "ready",
                Some(brother_caps()),
                None,
            )
            .unwrap();
        self.state.store.printer(&p.id).unwrap().unwrap()
    }

    fn add_epson(&self, name: &str, host_octet: u8) -> Printer {
        let p = self
            .state
            .store
            .add_printer(PrinterInput {
                name: name.into(),
                manufacturer: "Epson".into(),
                model: "LW-Z5000".into(),
                location: "Test".into(),
                adapter: "epson_labelworks".into(),
                endpoint: format!("tcp://127.0.0.{host_octet}:9100"),
                web_url: None,
                media_width_mm: Some(12),
                enabled: true,
            })
            .unwrap();
        self.state
            .store
            .probe_result(
                &p.id,
                &p.config.target_fingerprint(),
                "ready",
                Some(epson_caps()),
                None,
            )
            .unwrap();
        self.state.store.printer(&p.id).unwrap().unwrap()
    }

    fn seed_queue_pages(&self, printer: &Printer, pages: usize, key: &str) {
        if pages == 0 {
            return;
        }
        let settings = if printer.config.adapter == "brother_raster" {
            PrintSettings {
                mode: PrintMode::Standard,
                ..Default::default()
            }
        } else {
            PrintSettings {
                mode: PrintMode::Fast,
                density: Some(0),
                ..Default::default()
            }
        };
        let job = Job {
            id: uuid::Uuid::new_v4().to_string(),
            printer_id: printer.id.clone(),
            name: format!("seed-{key}"),
            document_format: native_payload::MIME.into(),
            copies: 1,
            status: "queued".into(),
            created_at: now(),
            updated_at: now(),
            remote_job_id: None,
            detail: None,
            payload_sha256: digest_hex(b"seed"),
            payload_bytes: 4,
            target_fingerprint: printer.config.target_fingerprint(),
            recovery: None,
            native: Some(NativeJob {
                settings,
                source_pages: 1,
                output_pages: pages,
                codec_version: 1,
                media_signature: print_profiles::media_signature(printer).unwrap(),
                assignment: None,
                batch: None,
                confirmed_pages: None,
                recovery: None,
                source_ref: None,
                tiled: false,
            }),
            priority: 50,
            queue_order: 0,
            batch_id: None,
        };
        self.state
            .store
            .enqueue(job, b"seed", key, &format!("fp-{key}"))
            .unwrap()
            .unwrap();
    }
}

fn brother_caps() -> Value {
    json!({
        "model_code": 112, "media_width_mm": 12, "media_type": 1, "error_1": 0, "error_2": 0,
        "state_type": 0, "phase_type": 0, "extended_error": 0, "country_code": 48, "battery_level": 4,
        "media_width_code": 12, "media_length_mm": 0, "mode": 0, "phase_number": 0, "notification_number": 0,
        "tape_color": 1, "text_color": 8, "raw_status_hex": "synthetic-frame"
    })
}

fn epson_caps() -> Value {
    json!({
        "model": "LW-Z5000", "media_width_mm": 12, "media_width_code": 3,
        "media_type": 0, "media_type_name": "Normal", "status": 0, "error": 0,
        "error_remain": 0, "completed_pages": 0, "printing_page": 0, "job_id": 0,
        "tape_color": 9, "ribbon_color": 0, "is_big_roll": false,
        "receive_buffer_bytes": 0, "warning_code": 0,
        "raw_fields": {"TO":0,"TS":0,"T8S":9,"T8O":0,"T8T":0,"T8B":0,"TWS":0,"BR":0},
        "warnings": []
    })
}

fn make_png(width: u32, height: u32) -> Vec<u8> {
    let mut img = GrayImage::from_pixel(width, height, Luma([255]));
    img.put_pixel(0, 0, Luma([0]));
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

struct WireOutcome {
    cut_after: Vec<bool>,
    half_cut_after: Vec<Option<bool>>,
    page_widths: Vec<u32>,
}

/// Runs the exact protocol wire encoder used by `native_api::print_queued` against a stored job.
fn encode_stored_job(state: &AppState, job: &Job) -> WireOutcome {
    let printer = state.store.printer(&job.printer_id).unwrap().unwrap();
    let payload = state.store.job_payload(&job.id).unwrap();
    let native = job.native.as_ref().unwrap();
    let source = native_payload::unpack(&payload).unwrap();
    let order = output_order(
        source.len(),
        u16::try_from(job.copies).unwrap(),
        &native.settings,
    )
    .unwrap();
    let refs: Vec<&[u8]> = order.iter().map(|&i| source[i]).collect();
    let width = print_profiles::width(&printer).unwrap();
    match printer.config.adapter.as_str() {
        "brother_raster" => {
            let options = print_profiles::brother_options(&native.settings, &printer).unwrap();
            let encoded = brother::encode_job(&refs, width, &options).unwrap();
            let series = options.series;
            let page_widths = encoded
                .pages
                .iter()
                .enumerate()
                .map(|(i, page)| {
                    let start = if i == 0 {
                        series.invalidate_bytes + 6
                    } else {
                        0
                    };
                    u32::from_le_bytes(page[start + 7..start + 11].try_into().unwrap())
                })
                .collect();
            WireOutcome {
                cut_after: encoded.cut_after,
                half_cut_after: encoded.half_cut_after.into_iter().map(Some).collect(),
                page_widths,
            }
        }
        "epson_labelworks" => {
            let options =
                print_profiles::epson_options(&printer.config.model, &native.settings).unwrap();
            let encoded =
                epson::encode_pages(&printer.config.model, &refs, width, 1, &options).unwrap();
            let page_widths = encoded
                .groups
                .iter()
                .flat_map(|g| {
                    g.data
                        .windows(8)
                        .filter(|w| w.starts_with(b"\x1b{\x07L"))
                        .map(|w| u32::from_le_bytes(w[4..8].try_into().unwrap()))
                })
                .collect();
            WireOutcome {
                cut_after: encoded.cut_after,
                half_cut_after: encoded.half_cut_after,
                page_widths,
            }
        }
        other => panic!("unexpected adapter {other}"),
    }
}

fn parse_bools(value: &Value) -> Vec<bool> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_bool().unwrap())
        .collect()
}

fn parse_opt_bools(value: &Value) -> Vec<Option<bool>> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            if v.is_null() {
                None
            } else {
                Some(v.as_bool().unwrap())
            }
        })
        .collect()
}

struct Topology {
    name: &'static str,
    queues: &'static [usize],
    source_pages: usize,
    copies: u16,
    reverse: bool,
    collate: bool,
}

async fn assert_single_vendor_parity(
    vendor: &str,
    topo: &Topology,
    settings: PrintSettings,
    case_label: &str,
) {
    let h = Harness::new();
    let printers: Vec<Printer> = topo
        .queues
        .iter()
        .enumerate()
        .map(|(i, &depth)| {
            let p = if vendor == "brother" {
                h.add_brother(&format!("B{i}"), 19600 + i as u16)
            } else {
                h.add_epson(&format!("E{i}"), 70 + i as u8)
            };
            h.seed_queue_pages(&p, depth, &format!("seed-{i}"));
            p
        })
        .collect();

    let (base_w, height) = if vendor == "brother" {
        (57u32, 150u32)
    } else {
        (60u32, 120u32)
    };
    let widths: Vec<u32> = (0..topo.source_pages).map(|i| base_w + i as u32).collect();
    let pages_b64: Vec<String> = widths
        .iter()
        .map(|&w| STANDARD.encode(make_png(w, height)))
        .collect();
    let candidate_ids: Vec<String> = printers[1..].iter().map(|p| p.id.clone()).collect();

    let (pcode, preview) = h
        .call(
            Method::POST,
            "/api/print/preview",
            Some(&json!({
                "printer_id": printers[0].id,
                "pages_base64": pages_b64,
                "copies": topo.copies,
                "settings": settings,
                "candidate_printer_ids": candidate_ids,
                "split": true
            })),
        )
        .await;
    assert_eq!(pcode, StatusCode::OK, "{case_label}: {preview}");

    let total_pages = topo.source_pages * usize::from(topo.copies);
    let split_plan = &preview["split_plan"];
    let segments = split_plan["segments"].as_array().unwrap();
    let split_active = split_plan["split_active"].as_bool().unwrap();
    assert_eq!(split_active, segments.len() > 1, "{case_label}");

    let effective_settings: PrintSettings =
        serde_json::from_value(preview["effective_settings"].clone()).unwrap();
    let group_n = cut_group_size(&effective_settings);
    if group_n > 1 && total_pages <= group_n {
        assert!(
            !split_active,
            "{case_label}: must not split when total <= N"
        );
        assert_eq!(segments.len(), 1, "{case_label}");
    }

    let submit_body = json!({
        "printer_id": printers[0].id,
        "name": format!("parity-{case_label}"),
        "pages_base64": pages_b64,
        "copies": topo.copies,
        "settings": preview["effective_settings"],
        "media_signature": preview["media_signature"],
        "target_fingerprint": preview["target_fingerprint"],
        "idempotency_key": "parity-key-0001",
        "dispatch_mode": "pool",
        "candidate_targets": preview["scheduling"]["targets"],
        "split": split_active
    });
    let (scode, created) = h
        .call(Method::POST, "/api/jobs/native", Some(&submit_body))
        .await;
    assert_eq!(scode, StatusCode::CREATED, "{case_label}: {created}");
    assert_eq!(created["created"], true, "{case_label}");

    let jobs: Vec<Job> = if split_active {
        serde_json::from_value(created["jobs"].clone()).unwrap()
    } else {
        vec![serde_json::from_value(created["job"].clone()).unwrap()]
    };
    assert_eq!(jobs.len(), segments.len(), "{case_label}");

    let mut preview_cuts = Vec::with_capacity(total_pages);
    let mut preview_half_cuts = Vec::with_capacity(total_pages);
    let mut wire_cuts = Vec::with_capacity(total_pages);
    let mut wire_half_cuts = Vec::with_capacity(total_pages);
    let mut wire_widths = Vec::with_capacity(total_pages);
    let mut expected_start = 1usize;

    for (idx, (seg, job)) in segments.iter().zip(&jobs).enumerate() {
        let is_final = idx + 1 == segments.len();
        let start = seg["page_start"].as_u64().unwrap() as usize;
        let end = seg["page_end"].as_u64().unwrap() as usize;
        let count = seg["page_count"].as_u64().unwrap() as usize;
        assert!(count >= 1, "{case_label}: empty segment {idx}");
        assert_eq!(start, expected_start, "{case_label}: non-contiguous start");
        assert_eq!(end, start + count - 1, "{case_label}: bad range");
        expected_start = end + 1;

        assert_eq!(
            job.printer_id,
            seg["printer_id"].as_str().unwrap(),
            "{case_label}"
        );
        let job_native = job.native.as_ref().unwrap();
        assert_eq!(job_native.output_pages, count, "{case_label}");

        // (b) Every non-final boundary is a multiple of N when CutMode::EveryN (N > 1).
        if group_n > 1 && !is_final {
            assert_eq!(
                end % group_n,
                0,
                "{case_label}: boundary {end} % {group_n} != 0"
            );
            assert_eq!(
                count % group_n,
                0,
                "{case_label}: count {count} % {group_n} != 0"
            );
        }

        // (c) With do-not-cut-at-end (chain_print), only the final segment leaves its last page uncut.
        let wire = encode_stored_job(&h.state, job);
        assert_eq!(wire.cut_after.len(), count, "{case_label}");
        assert_eq!(wire.half_cut_after.len(), count, "{case_label}");
        if effective_settings.chain_print {
            if is_final {
                assert!(job_native.settings.chain_print, "{case_label}");
                assert_eq!(wire.cut_after.last(), Some(&false), "{case_label}");
            } else {
                assert!(!job_native.settings.chain_print, "{case_label}");
                if effective_settings.cut_mode == CutMode::None {
                    assert_eq!(
                        job_native.settings.cut_mode,
                        CutMode::AfterJob,
                        "{case_label}"
                    );
                }
                assert_eq!(wire.cut_after.last(), Some(&true), "{case_label}");
            }
        }

        // (a) Preview per-segment cut/half-cut/settings equal the real job & wire encoder.
        if split_active {
            let seg_cut = parse_bools(&seg["cut_after"]);
            let seg_half = parse_opt_bools(&seg["half_cut_after"]);
            let seg_settings: PrintSettings =
                serde_json::from_value(seg["effective_settings"].clone()).unwrap();
            assert_eq!(
                seg_cut, wire.cut_after,
                "{case_label}: seg {idx} cut parity"
            );
            assert_eq!(
                seg_half, wire.half_cut_after,
                "{case_label}: seg {idx} half-cut parity"
            );
            assert_eq!(
                seg_settings, job_native.settings,
                "{case_label}: seg {idx} settings"
            );
            preview_cuts.extend(seg_cut);
            preview_half_cuts.extend(seg_half);
        } else {
            preview_cuts.extend(parse_bools(&preview["cut_after"]));
            preview_half_cuts.extend(parse_opt_bools(&preview["half_cut_after"]));
        }
        wire_cuts.extend(wire.cut_after);
        wire_half_cuts.extend(wire.half_cut_after);
        wire_widths.extend(wire.page_widths);
    }
    assert_eq!(expected_start - 1, total_pages, "{case_label}");
    assert_eq!(preview_cuts, wire_cuts, "{case_label}");
    assert_eq!(preview_half_cuts, wire_half_cuts, "{case_label}");
    if group_n > 1 {
        assert_eq!(
            wire_cuts,
            parse_bools(&preview["cut_after"]),
            "{case_label}"
        );
    }

    // (d) Pages are neither lost nor duplicated and stay in exact global output order.
    let expected_order = output_order(topo.source_pages, topo.copies, &effective_settings).unwrap();
    let expected_widths: Vec<u32> = expected_order.iter().map(|&i| widths[i]).collect();
    assert_eq!(wire_widths, expected_widths, "{case_label}");

    // Idempotent replay keeps returning identical job IDs & settings.
    let (rcode, replay) = h
        .call(Method::POST, "/api/jobs/native", Some(&submit_body))
        .await;
    assert_eq!(rcode, StatusCode::OK, "{case_label}: {replay}");
    assert_eq!(replay["created"], false, "{case_label}");
}

#[tokio::test]
async fn brother_split_cut_parity_matrix() {
    let cut_configs = [
        ("none_special", CutMode::None, None, false, false, true),
        ("each_label", CutMode::EachLabel, None, false, false, false),
        ("each_half", CutMode::EachLabel, None, true, false, false),
        ("each_chain", CutMode::EachLabel, None, false, true, false),
        (
            "each_half_chain",
            CutMode::EachLabel,
            None,
            true,
            true,
            false,
        ),
        ("after_job", CutMode::AfterJob, None, false, false, false),
        (
            "after_job_half",
            CutMode::AfterJob,
            None,
            true,
            false,
            false,
        ),
        ("none_half_chain", CutMode::None, None, true, true, false),
        ("none_chain", CutMode::None, None, false, true, false),
        ("every_2", CutMode::EveryN, Some(2), false, false, false),
        ("every_2_half", CutMode::EveryN, Some(2), true, false, false),
        (
            "every_2_chain",
            CutMode::EveryN,
            Some(2),
            false,
            true,
            false,
        ),
        (
            "every_2_half_chain",
            CutMode::EveryN,
            Some(2),
            true,
            true,
            false,
        ),
        ("every_3", CutMode::EveryN, Some(3), false, false, false),
        (
            "every_3_chain",
            CutMode::EveryN,
            Some(3),
            false,
            true,
            false,
        ),
        ("every_4", CutMode::EveryN, Some(4), false, false, false),
        ("every_6", CutMode::EveryN, Some(6), false, false, false),
    ];
    let topologies = [
        Topology {
            name: "2dev_eq_6p",
            queues: &[0, 0],
            source_pages: 6,
            copies: 1,
            reverse: false,
            collate: false,
        },
        Topology {
            name: "2dev_eq_6p_rev",
            queues: &[0, 0],
            source_pages: 6,
            copies: 1,
            reverse: true,
            collate: true,
        },
        Topology {
            name: "2dev_eq_2p",
            queues: &[0, 0],
            source_pages: 2,
            copies: 1,
            reverse: false,
            collate: false,
        },
        Topology {
            name: "2dev_skew_7p",
            queues: &[0, 2],
            source_pages: 7,
            copies: 1,
            reverse: false,
            collate: false,
        },
        Topology {
            name: "2dev_heavy_6p",
            queues: &[0, 20],
            source_pages: 6,
            copies: 1,
            reverse: false,
            collate: false,
        },
        Topology {
            name: "3dev_eq_9p",
            queues: &[0, 0, 0],
            source_pages: 9,
            copies: 1,
            reverse: false,
            collate: false,
        },
        Topology {
            name: "3dev_skew_7p",
            queues: &[0, 1, 2],
            source_pages: 7,
            copies: 1,
            reverse: true,
            collate: false,
        },
        Topology {
            name: "4dev_eq_8p",
            queues: &[0, 0, 0, 0],
            source_pages: 8,
            copies: 1,
            reverse: false,
            collate: true,
        },
    ];

    for topo in &topologies {
        for &(cut_name, cut_mode, cut_every_n, half_cut, chain_print, special_tape_no_cut) in
            &cut_configs
        {
            let settings = PrintSettings {
                mode: PrintMode::Standard,
                cut_mode,
                cut_every_n,
                half_cut,
                chain_print,
                special_tape_no_cut,
                reverse_order: topo.reverse,
                collate: topo.collate,
                ..Default::default()
            };
            assert_single_vendor_parity(
                "brother",
                topo,
                settings,
                &format!("brother_{}_{cut_name}", topo.name),
            )
            .await;
        }
    }
}

#[tokio::test]
async fn epson_split_cut_parity_matrix() {
    let cut_configs = [
        ("none", CutMode::None, None, false, false, false),
        ("each_label", CutMode::EachLabel, None, false, false, false),
        ("each_half", CutMode::EachLabel, None, true, false, false),
        (
            "each_drop_stop",
            CutMode::EachLabel,
            None,
            false,
            false,
            true,
        ),
        ("after_job", CutMode::AfterJob, None, false, false, false),
        ("after_job_half", CutMode::AfterJob, None, true, true, false),
        ("every_2", CutMode::EveryN, Some(2), false, false, false),
        ("every_3", CutMode::EveryN, Some(3), false, false, false),
        ("every_4", CutMode::EveryN, Some(4), false, false, false),
    ];
    let topologies = [
        Topology {
            name: "2dev_eq_6p",
            queues: &[0, 0],
            source_pages: 6,
            copies: 1,
            reverse: false,
            collate: false,
        },
        Topology {
            name: "2dev_eq_6p_rev",
            queues: &[0, 0],
            source_pages: 6,
            copies: 1,
            reverse: true,
            collate: true,
        },
        Topology {
            name: "2dev_eq_2p",
            queues: &[0, 0],
            source_pages: 2,
            copies: 1,
            reverse: false,
            collate: false,
        },
        Topology {
            name: "2dev_skew_7p",
            queues: &[0, 2],
            source_pages: 7,
            copies: 1,
            reverse: false,
            collate: false,
        },
        Topology {
            name: "2dev_heavy_6p",
            queues: &[0, 20],
            source_pages: 6,
            copies: 1,
            reverse: false,
            collate: false,
        },
        Topology {
            name: "3dev_eq_10p",
            queues: &[0, 0, 0],
            source_pages: 10,
            copies: 1,
            reverse: false,
            collate: false,
        },
    ];

    for topo in &topologies {
        for &(cut_name, cut_mode, cut_every_n, half_cut, half_cut_continuous, drop_stop) in
            &cut_configs
        {
            let settings = PrintSettings {
                mode: PrintMode::Fast,
                density: Some(0),
                cut_mode,
                cut_every_n,
                half_cut,
                half_cut_continuous,
                drop_stop,
                reverse_order: topo.reverse,
                collate: topo.collate,
                ..Default::default()
            };
            assert_single_vendor_parity(
                "epson",
                topo,
                settings,
                &format!("epson_{}_{cut_name}", topo.name),
            )
            .await;
        }
    }
}
