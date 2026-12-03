//! Shared test fixtures and re-encoding helpers for r3b scheduling parity tests.
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, GrayImage, ImageFormat, Luma};
use label_printer_platform::{
    model::Printer, native_payload, print_profiles, print_settings::output_order, protocol::epson,
};
use serde_json::{Value, json};
use std::io::Cursor;

use crate::unsupported_options_fixtures::{TestEnv, epson_cap};

pub fn luma_png_with_margins(
    width: u32,
    height: u32,
    lead_blank: u32,
    trail_blank: u32,
) -> Vec<u8> {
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

pub fn luma_png_selflam_only_laminate_lead(width: u32, height: u32) -> Vec<u8> {
    // 24 mm 300 dpi self-lam white printable zone (y < 60) has 80 leading blank dots,
    // while laminate zone (y >= 60) has ink starting at x = 0.
    let mut img = GrayImage::from_pixel(width, height, Luma([255]));
    for y in 10..40 {
        for x in 80..width.min(180) {
            img.put_pixel(x, y, Luma([0]));
        }
    }
    for y in 90..150 {
        for x in 0..40.min(width) {
            img.put_pixel(x, y, Luma([0]));
        }
    }
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

pub fn epson_cap_colored(model: &str, width_code: u8, tr: u8) -> Value {
    let mut cap = epson_cap(model, width_code, tr);
    if let Some(rf) = cap["raw_fields"].as_object_mut() {
        rf.insert("T8S".into(), json!(0x07));
    }
    cap
}

pub async fn add_epson(
    env: &TestEnv,
    name: &str,
    model: &str,
    endpoint: &str,
    width: u8,
    cap: Value,
) -> Printer {
    env.add_ready(
        json!({
            "name": name,
            "manufacturer": "Epson",
            "model": model,
            "adapter": "epson_labelworks",
            "endpoint": endpoint,
            "media_width_mm": width,
            "enabled": true,
        }),
        cap,
    )
    .await
}

pub fn encode_queued_epson(env: &TestEnv, printer: &Printer, job_id: &str) -> epson::EncodedJob {
    let job = env.state.store.job(job_id).unwrap().unwrap();
    let payload = env.state.store.job_payload(job_id).unwrap();
    let native = job.native.as_ref().unwrap();
    let pages = native_payload::unpack(&payload).unwrap();
    let copies = u16::try_from(job.copies).unwrap();
    let order = output_order(pages.len(), copies, &native.settings).unwrap();
    let ordered: Vec<&[u8]> = order.iter().map(|&i| pages[i]).collect();
    let width = print_profiles::width(printer).unwrap();
    let opts = print_profiles::epson_options(&printer.config.model, &native.settings).unwrap();
    let st: epson::EpsonStatus = serde_json::from_value(printer.capabilities.clone()).unwrap();
    epson::encode_pages_with_status(&printer.config.model, &ordered, width, 1, &opts, &st).unwrap()
}

pub fn cut_positions_1based(cut_after: &[bool]) -> Vec<usize> {
    cut_after
        .iter()
        .enumerate()
        .filter_map(|(i, &c)| c.then_some(i + 1))
        .collect()
}

pub fn collect_sorted_batch_epson_encodings(
    env: &TestEnv,
    printers: &[&Printer],
    jobs: &[Value],
) -> (Vec<bool>, Vec<u32>, Vec<usize>) {
    let mut rows: Vec<(usize, String, String)> = jobs
        .iter()
        .map(|j| {
            let start = j["native"]["batch"]["page_start"].as_u64().unwrap_or(1) as usize;
            (
                start,
                j["id"].as_str().unwrap().to_owned(),
                j["printer_id"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    rows.sort_by_key(|(s, _, _)| *s);
    let mut cuts = Vec::new();
    let mut pads = Vec::new();
    let mut bytes = Vec::new();
    for (_, jid, pid) in rows {
        let p = printers
            .iter()
            .copied()
            .find(|p| p.id == pid)
            .expect("printer exists");
        let enc = encode_queued_epson(env, p, &jid);
        cuts.extend(enc.cut_after);
        pads.extend(enc.leading_pad_dots);
        bytes.push(enc.encoded_bytes);
    }
    (cuts, pads, bytes)
}

pub fn b64_luma(width: u32, height: u32, lead_blank: u32, trail_blank: u32) -> String {
    STANDARD.encode(luma_png_with_margins(
        width,
        height,
        lead_blank,
        trail_blank,
    ))
}
