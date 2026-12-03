//! Scenario builders and deterministic RNG for the round-4 dynamic pool property suite.
use crate::{
    r3b_scheduling_helpers::{add_epson, epson_cap_colored},
    unsupported_options_fixtures::{TestEnv, brother_pt_cap, epson_cap},
};
use axum::http::{Method, StatusCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, GrayImage, ImageFormat, Luma};
use label_printer_platform::{
    model::Printer, models::ADAPTER_BROTHER_RASTER, print_profiles, protocol::epson,
};
use serde_json::{Value, json};
use std::io::Cursor;

pub struct Rng(pub u64);

impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    pub fn range(&mut self, bound: usize) -> usize {
        (self.next_u64() as usize) % bound.max(1)
    }
    pub fn bool(&mut self) -> bool {
        (self.next_u64() & 1) == 1
    }
}

pub struct DevMeta {
    pub printer: Printer,
    pub ready_cap: Value,
    pub swapped_cap: Value,
    pub expected_mirror: bool,
    pub black_by_slot: Vec<u64>,
}

pub struct PoolScenario {
    pub strategy: &'static str,
    pub primary_settings: Value,
    pub primary_pages: Vec<String>,
    pub variants_input: Vec<Value>,
    pub devs: Vec<DevMeta>,
    pub copies: u16,
}

/// Asymmetric directional PNG with strictly unique ink area per `slot` (`0..3`) and
/// `lead_blank = 8` (< 60 dots so Epson `pre_print_cut=false` always pads 52 dots on group start).
pub fn directional_slot_png(width: u32, height: u32, slot: usize) -> (String, u64) {
    let mut img = GrayImage::from_pixel(width, height, Luma([255]));
    let x0 = 8u32.min(width.saturating_sub(24));
    let bar_w = (6 + slot as u32 * 6).min((width / 4).max(6));
    let x1 = (x0 + bar_w).min(width / 2);
    // Keep ink strictly within the top printable band (`y in 10..42`) so Epson self-laminating
    // tape (`cross_start_mm = 5.1 mm`, ~60 dots) never masks out any test bar pixels.
    let y0 = 10u32.min(height.saturating_sub(16));
    let y1 = (y0 + 32).min(height.saturating_sub(4));
    let mut black = 0u64;
    for y in y0..y1 {
        for x in x0..x1 {
            img.put_pixel(x, y, Luma([0]));
            black += 1;
        }
    }
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    (STANDARD.encode(out.into_inner()), black)
}

fn make_variant_pages(width: u32, height: u32, source_pages: usize) -> (Vec<String>, Vec<u64>) {
    let mut b64s = Vec::with_capacity(source_pages);
    let mut blacks = Vec::with_capacity(source_pages);
    for slot in 0..source_pages {
        let (b64, blk) = directional_slot_png(width, height, slot);
        b64s.push(b64);
        blacks.push(blk);
    }
    (b64s, blacks)
}

fn brother_fle_cap() -> Value {
    let mut cap = brother_pt_cap(0x70, 21, 0x13);
    cap["media_width_mm"] = json!(21);
    cap["media_width_code"] = json!(21);
    cap["media_length_mm"] = json!(45);
    cap
}

async fn add_brother_pt(
    env: &TestEnv,
    name: &str,
    model: &str,
    endpoint: &str,
    width_mm: u8,
    cap: Value,
) -> Printer {
    let (st, v) = env
        .call(
            Method::POST,
            "/api/printers",
            Some(json!({
                "name": name,
                "manufacturer": "Brother",
                "model": model,
                "adapter": ADAPTER_BROTHER_RASTER,
                "endpoint": endpoint,
                "web_url": null,
                "media_width_mm": width_mm,
                "enabled": true,
            })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "add brother failed: {v}");
    let id = v["id"].as_str().unwrap();
    let p = env.state.store.printer(id).unwrap().unwrap();
    env.state
        .store
        .probe_result(
            &p.id,
            &p.config.target_fingerprint(),
            "ready",
            Some(cap),
            None,
        )
        .unwrap();
    env.state.store.printer(id).unwrap().unwrap()
}

fn endpoint_for(case_idx: usize, dev_idx: usize, is_agent: bool) -> String {
    if is_agent {
        format!("agent://r4p-c{case_idx}-d{dev_idx}/usb/{}", dev_idx + 1)
    } else {
        let oct3 = ((case_idx * 4 + dev_idx) % 200) + 10;
        let oct4 = ((case_idx * 7 + dev_idx * 3) % 200) + 10;
        format!("tcp://127.0.{oct3}.{oct4}:9100")
    }
}

pub async fn enqueue_dummy_job(env: &TestEnv, p: &Printer, pages: usize, key: &str) {
    let settings = print_profiles::defaults(p).unwrap();
    let (_, profile) = print_profiles::resolve(p, settings.clone()).unwrap();
    let h = profile.printable_height_points;
    let w = profile
        .label_length_mm
        .map_or(profile.min_length_dots.max(120), |_| {
            profile.min_length_dots.max(496)
        });
    let (b64, _) = directional_slot_png(w, h, 0);
    let (pst, prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": p.id,
                "pages_base64": [b64],
                "copies": pages,
                "settings": settings,
            })),
        )
        .await;
    assert_eq!(pst, StatusCode::OK, "dummy preview failed: {prev}");
    let (jst, created) = env
        .call(
            Method::POST,
            "/api/jobs/native",
            Some(json!({
                "printer_id": p.id,
                "name": format!("Dummy {key}"),
                "pages_base64": [b64],
                "copies": pages,
                "settings": prev["effective_settings"],
                "dispatch_mode": "fixed",
                "media_signature": prev["media_signature"],
                "target_fingerprint": prev["target_fingerprint"],
                "plan_fingerprint": prev["plan_fingerprint"],
                "idempotency_key": key,
            })),
        )
        .await;
    assert_eq!(jst, StatusCode::CREATED, "dummy enqueue failed: {created}");
}

pub fn expected_output_order(
    source_pages: usize,
    copies: usize,
    collate: bool,
    reverse: bool,
) -> Vec<usize> {
    let mut base: Vec<usize> = (0..source_pages).collect();
    if reverse {
        base.reverse();
    }
    if collate {
        (0..copies).flat_map(|_| base.iter().copied()).collect()
    } else {
        base.into_iter()
            .flat_map(|idx| std::iter::repeat_n(idx, copies))
            .collect()
    }
}

fn random_epson_settings(rng: &mut Rng, force_after_job: bool, allow_half_cut: bool) -> Value {
    let cut_pick = if force_after_job { 2 } else { rng.range(4) };
    let (cut_mode, cut_n) = match cut_pick {
        0 => ("each_label", None),
        1 => ("every_n", Some(2 + rng.range(3))),
        2 => ("after_job", None),
        _ => ("none", None),
    };
    let mut s = json!({
        "mode": "fast",
        "density": 0,
        "cut_mode": cut_mode,
        "half_cut": allow_half_cut && !matches!(cut_mode, "none" | "every_n") && rng.bool(),
        "mirror": rng.bool(),
        "collate": rng.bool(),
        "reverse_order": rng.bool(),
    });
    if cut_mode != "none" {
        s["pre_print_cut"] = json!(rng.bool());
    }
    if let Some(n) = cut_n {
        s["cut_every_n"] = json!(n);
    }
    s
}

fn random_brother_settings(rng: &mut Rng, allow_half_cut: bool, is_fle: bool) -> Value {
    let cut_pick = if is_fle { 0 } else { rng.range(4) };
    let (cut_mode, cut_n) = match cut_pick {
        0 => ("each_label", None),
        1 => ("every_n", Some(2 + rng.range(3))),
        2 => ("after_job", None),
        _ => ("none", None),
    };
    let half_cut = allow_half_cut && !is_fle && cut_mode != "none" && rng.bool();
    let chain = !is_fle && cut_mode != "none" && rng.bool();
    let mut s = json!({
        "mode": "standard",
        "cut_mode": cut_mode,
        "half_cut": half_cut,
        "chain_print": chain,
        "mirror": !is_fle && rng.bool(),
        "collate": rng.bool(),
        "reverse_order": rng.bool(),
    });
    if let Some(n) = cut_n {
        s["cut_every_n"] = json!(n);
    }
    s
}

pub async fn build_scenario(env: &TestEnv, rng: &mut Rng, case_idx: usize) -> PoolScenario {
    let ep_h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let scenario = case_idx % 6;
    let dev_count = 2 + rng.range(3);
    let source_pages = 1 + rng.range(3);

    match scenario {
        // 0: Same-vendor Epson LW-Z5000 (2..4, LAN + Agent mixed)
        0 => {
            let tr = if rng.bool() { 16 } else { 0 };
            let cap = epson_cap("LW-Z5000", 5, tr);
            let swap_cap = epson_cap("LW-Z5000", 3, tr);
            let w = 240 + (rng.range(4) as u32) * 180;
            let (pages, blacks) = make_variant_pages(w, ep_h, source_pages);
            let settings = random_epson_settings(rng, false, tr == 0);
            let mirror = settings["mirror"].as_bool().unwrap_or(false);
            let mut devs = Vec::new();
            for d in 0..dev_count {
                let ep = endpoint_for(case_idx, d, rng.bool());
                let p = add_epson(env, &format!("EP-{d}"), "LW-Z5000", &ep, 24, cap.clone()).await;
                devs.push(DevMeta {
                    printer: p,
                    ready_cap: cap.clone(),
                    swapped_cap: swap_cap.clone(),
                    expected_mirror: mirror,
                    black_by_slot: blacks.clone(),
                });
            }
            PoolScenario {
                strategy: "model_and_media",
                primary_settings: settings,
                primary_pages: pages,
                variants_input: Vec::new(),
                devs,
                copies: (3 + rng.range(10)) as u16,
            }
        }
        // 1: Tight 10 MB agent budget on LW-Z5000 (2..3 agents or LAN+Agent mixed)
        1 => {
            let n_devs = 2 + (case_idx % 2);
            let cap = epson_cap("LW-Z5000", 5, 0);
            let swap_cap = epson_cap("LW-Z5000", 3, 0);
            let w = 4800 + (rng.range(3) as u32) * 1200;
            let (pages, blacks) = make_variant_pages(w, ep_h, 1);
            let force_after = rng.bool();
            let mut settings = random_epson_settings(rng, force_after, true);
            settings["collate"] = json!(true);
            let mirror = settings["mirror"].as_bool().unwrap_or(false);
            let mut devs = Vec::new();
            for d in 0..n_devs {
                let is_agent = d > 0 || rng.bool();
                let ep = endpoint_for(case_idx, d, is_agent);
                let p = add_epson(
                    env,
                    &format!("EPTight-{d}"),
                    "LW-Z5000",
                    &ep,
                    24,
                    cap.clone(),
                )
                .await;
                devs.push(DevMeta {
                    printer: p,
                    ready_cap: cap.clone(),
                    swapped_cap: swap_cap.clone(),
                    expected_mirror: mirror,
                    black_by_slot: blacks.clone(),
                });
            }
            PoolScenario {
                strategy: "model_and_media",
                primary_settings: settings,
                primary_pages: pages,
                variants_input: Vec::new(),
                devs,
                copies: (18 + rng.range(16)) as u16,
            }
        }
        // 2: Same-vendor Brother PT (PT-P950NW or PT-P750W, 2..4, LAN + Agent mixed)
        2 => {
            let use_950 = rng.bool();
            let (model, mcode, allow_half) = if use_950 {
                ("PT-P950NW", 0x70u8, true)
            } else {
                ("PT-P750W", 0x68u8, false)
            };
            let cap = brother_pt_cap(mcode, 24, 1);
            let swap_cap = brother_pt_cap(mcode, 12, 1);
            let w = 220 + (rng.range(4) as u32) * 140;
            let settings = random_brother_settings(rng, allow_half, false);
            let mirror = settings["mirror"].as_bool().unwrap_or(false);
            let mut devs = Vec::new();
            let mut pages = Vec::new();
            let mut blacks = Vec::new();
            for d in 0..dev_count {
                let ep = endpoint_for(case_idx, d, rng.bool());
                let p = add_brother_pt(env, &format!("BRO-{d}"), model, &ep, 24, cap.clone()).await;
                if d == 0 {
                    let h = print_profiles::profile(&p, &print_profiles::defaults(&p).unwrap())
                        .unwrap()
                        .printable_height_points;
                    (pages, blacks) = make_variant_pages(w, h, source_pages);
                }
                devs.push(DevMeta {
                    printer: p,
                    ready_cap: cap.clone(),
                    swapped_cap: swap_cap.clone(),
                    expected_mirror: mirror,
                    black_by_slot: blacks.clone(),
                });
            }
            PoolScenario {
                strategy: "model_and_media",
                primary_settings: settings,
                primary_pages: pages,
                variants_input: Vec::new(),
                devs,
                copies: (3 + rng.range(10)) as u16,
            }
        }
        // 3: Brother PT-P950NW FLe 21x45mm fixed die-cut shape pool (2..3 devices)
        3 => {
            let n_devs = 2 + (case_idx % 2);
            let cap = brother_fle_cap();
            let swap_cap = brother_pt_cap(0x70, 24, 1);
            let (pages, blacks) = make_variant_pages(496, 254, source_pages);
            let settings = random_brother_settings(rng, false, true);
            let mirror = settings["mirror"].as_bool().unwrap_or(false);
            let mut devs = Vec::new();
            for d in 0..n_devs {
                let ep = endpoint_for(case_idx, d, rng.bool());
                let p = add_brother_pt(env, &format!("FLE-{d}"), "PT-P950NW", &ep, 21, cap.clone())
                    .await;
                devs.push(DevMeta {
                    printer: p,
                    ready_cap: cap.clone(),
                    swapped_cap: swap_cap.clone(),
                    expected_mirror: mirror,
                    black_by_slot: blacks.clone(),
                });
            }
            PoolScenario {
                strategy: "model_and_media",
                primary_settings: settings,
                primary_pages: pages,
                variants_input: Vec::new(),
                devs,
                copies: (3 + rng.range(8)) as u16,
            }
        }
        // 4: Cross-vendor Epson LW-Z5000 + Brother PT-P950NW (+ optional PT-P750W), 2..4 devices
        4 => {
            let ep_cap = epson_cap_colored("LW-Z5000", 5, 0);
            let ep_swap = epson_cap_colored("LW-Z5000", 3, 0);
            let b950_cap = brother_pt_cap(0x70, 24, 1);
            let b950_swap = brother_pt_cap(0x70, 12, 1);
            let b750_cap = brother_pt_cap(0x68, 24, 1);
            let b750_swap = brother_pt_cap(0x68, 12, 1);

            let ep_s = random_epson_settings(rng, false, true);
            let collate = ep_s["collate"].as_bool().unwrap();
            let reverse = ep_s["reverse_order"].as_bool().unwrap();
            let ep_mirror = ep_s["mirror"].as_bool().unwrap();

            let mut b950_s = random_brother_settings(rng, true, false);
            b950_s["collate"] = json!(collate);
            b950_s["reverse_order"] = json!(reverse);
            let b950_mirror = b950_s["mirror"].as_bool().unwrap();

            let mut b750_s = random_brother_settings(rng, false, false);
            b750_s["collate"] = json!(collate);
            b750_s["reverse_order"] = json!(reverse);
            let b750_mirror = b750_s["mirror"].as_bool().unwrap();

            let (ep_pages, ep_blacks) = make_variant_pages(300, ep_h, source_pages);
            let (b950_pages, b950_blacks) = make_variant_pages(360, 271, source_pages);

            let p0 = add_epson(
                env,
                "XV-EP0",
                "LW-Z5000",
                &endpoint_for(case_idx, 0, rng.bool()),
                24,
                ep_cap.clone(),
            )
            .await;
            let p1 = add_brother_pt(
                env,
                "XV-B950-1",
                "PT-P950NW",
                &endpoint_for(case_idx, 1, rng.bool()),
                24,
                b950_cap.clone(),
            )
            .await;
            let mut variants = vec![json!({
                "variant_id": "v_bro950",
                "representative_printer_id": p1.id,
                "settings": b950_s,
                "pages_base64": b950_pages,
            })];
            let mut devs = vec![
                DevMeta {
                    printer: p0,
                    ready_cap: ep_cap.clone(),
                    swapped_cap: ep_swap.clone(),
                    expected_mirror: ep_mirror,
                    black_by_slot: ep_blacks.clone(),
                },
                DevMeta {
                    printer: p1,
                    ready_cap: b950_cap.clone(),
                    swapped_cap: b950_swap.clone(),
                    expected_mirror: b950_mirror,
                    black_by_slot: b950_blacks.clone(),
                },
            ];
            if dev_count >= 3 {
                if rng.bool() {
                    let p2 = add_brother_pt(
                        env,
                        "XV-B750-2",
                        "PT-P750W",
                        &endpoint_for(case_idx, 2, rng.bool()),
                        24,
                        b750_cap.clone(),
                    )
                    .await;
                    let b750_h =
                        print_profiles::profile(&p2, &print_profiles::defaults(&p2).unwrap())
                            .unwrap()
                            .printable_height_points;
                    let (b750_pages, b750_blacks) = make_variant_pages(180, b750_h, source_pages);
                    variants.push(json!({
                        "variant_id": "v_bro750",
                        "representative_printer_id": p2.id,
                        "settings": b750_s,
                        "pages_base64": b750_pages,
                    }));
                    devs.push(DevMeta {
                        printer: p2,
                        ready_cap: b750_cap,
                        swapped_cap: b750_swap,
                        expected_mirror: b750_mirror,
                        black_by_slot: b750_blacks,
                    });
                } else {
                    let p2 = add_epson(
                        env,
                        "XV-EP2",
                        "LW-Z5000",
                        &endpoint_for(case_idx, 2, rng.bool()),
                        24,
                        ep_cap.clone(),
                    )
                    .await;
                    devs.push(DevMeta {
                        printer: p2,
                        ready_cap: ep_cap,
                        swapped_cap: ep_swap,
                        expected_mirror: ep_mirror,
                        black_by_slot: ep_blacks,
                    });
                }
            }
            if dev_count == 4 {
                let p3 = add_brother_pt(
                    env,
                    "XV-B950-3",
                    "PT-P950NW",
                    &endpoint_for(case_idx, 3, rng.bool()),
                    24,
                    b950_cap.clone(),
                )
                .await;
                devs.push(DevMeta {
                    printer: p3,
                    ready_cap: b950_cap,
                    swapped_cap: b950_swap,
                    expected_mirror: b950_mirror,
                    black_by_slot: b950_blacks,
                });
            }
            PoolScenario {
                strategy: "width_and_color",
                primary_settings: ep_s,
                primary_pages: ep_pages,
                variants_input: variants,
                devs,
                copies: (3 + rng.range(10)) as u16,
            }
        }
        // 5: Mixed standard + self-laminating Epson LW-Z5000 (`width_and_color`, 2..3 devices)
        _ => {
            let n_devs = 2 + (case_idx % 2);
            let std_cap = epson_cap_colored("LW-Z5000", 5, 0);
            let lam_cap = epson_cap_colored("LW-Z5000", 5, 16);
            let swap_cap = epson_cap_colored("LW-Z5000", 3, 0);
            let (pages, blacks) = make_variant_pages(360, ep_h, source_pages);
            let std_settings = random_epson_settings(rng, false, true);
            let mut lam_settings = std_settings.clone();
            lam_settings["half_cut"] = json!(false);
            let mirror = std_settings["mirror"].as_bool().unwrap();
            let p0 = add_epson(
                env,
                "MIX-STD0",
                "LW-Z5000",
                &endpoint_for(case_idx, 0, rng.bool()),
                24,
                std_cap.clone(),
            )
            .await;
            let p1 = add_epson(
                env,
                "MIX-LAM1",
                "LW-Z5000",
                &endpoint_for(case_idx, 1, rng.bool()),
                24,
                lam_cap.clone(),
            )
            .await;
            let variants = vec![json!({
                "variant_id": "v_lam",
                "representative_printer_id": p1.id,
                "settings": lam_settings,
                "pages_base64": pages,
            })];
            let mut devs = vec![
                DevMeta {
                    printer: p0,
                    ready_cap: std_cap.clone(),
                    swapped_cap: swap_cap.clone(),
                    expected_mirror: mirror,
                    black_by_slot: blacks.clone(),
                },
                DevMeta {
                    printer: p1,
                    ready_cap: lam_cap,
                    swapped_cap: swap_cap.clone(),
                    expected_mirror: mirror,
                    black_by_slot: blacks.clone(),
                },
            ];
            if n_devs >= 3 {
                let p2 = add_epson(
                    env,
                    "MIX-STD2",
                    "LW-Z5000",
                    &endpoint_for(case_idx, 2, rng.bool()),
                    24,
                    std_cap,
                )
                .await;
                devs.push(DevMeta {
                    printer: p2,
                    ready_cap: epson_cap_colored("LW-Z5000", 5, 0),
                    swapped_cap: swap_cap,
                    expected_mirror: mirror,
                    black_by_slot: blacks,
                });
            }
            PoolScenario {
                strategy: "width_and_color",
                primary_settings: std_settings,
                primary_pages: pages,
                variants_input: variants,
                devs,
                copies: (3 + rng.range(10)) as u16,
            }
        }
    }
}
