//! Brother next-generation QL2 (`ql2-bson`) consumables catalogue & device look.
use crate::{
    model::Printer,
    models,
    protocol::brother_ql2::{self, Ql2MediaKind, Ql2MediaShape},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn ql2_kind_key(kind: Ql2MediaKind, shape: Ql2MediaShape) -> &'static str {
    match (kind, shape) {
        (Ql2MediaKind::Continuous, _) => "tape",
        (Ql2MediaKind::DieCut, Ql2MediaShape::Round) => "die_cut_round",
        (Ql2MediaKind::DieCut, Ql2MediaShape::Wristband) => "wristband",
        (Ql2MediaKind::DieCut, Ql2MediaShape::PriceTag) => "price_tag",
        (Ql2MediaKind::DieCut, Ql2MediaShape::Glasses) => "glasses",
        (Ql2MediaKind::DieCut, Ql2MediaShape::SelfExpiring) => "self_expiring",
        (Ql2MediaKind::DieCut, _) => "die_cut",
    }
}

type Ql2MediaEntry<'a> = (
    &'a brother_ql2::Ql2Media,
    Vec<&'static str>,
    serde_json::Map<String, Value>,
);

/// Consumable catalogue section for Brother QL2 (`brother_ql2`).
pub fn ql2_catalogue() -> Value {
    let mut by_code: BTreeMap<&'static str, Ql2MediaEntry<'_>> = BTreeMap::new();
    for ql2 in brother_ql2::MODELS {
        let f = ql2.standard_feed;
        for media in brother_ql2::supported_media(ql2) {
            let entry = by_code
                .entry(media.code)
                .or_insert_with(|| (media, Vec::new(), serde_json::Map::new()));
            entry.1.push(ql2.name);
            let cont_min = f.margin_dots.0.max(media.length_offset_dots);
            let (min_len, max_len, margin, max_margin) =
                if let Some(len) = media.printable_length_dots_300 {
                    (len, len, 0, 0)
                } else {
                    (
                        f.total_length_dots
                            .0
                            .saturating_sub(2 * u32::from(cont_min))
                            .max(1),
                        (f.total_length_dots
                            .1
                            .saturating_sub(2 * u32::from(cont_min)))
                        .min(crate::imaging::MAX_EDGE),
                        cont_min,
                        f.margin_dots.1,
                    )
                };
            let cross_mm = f64::from(media.width_offset_dots) * 25.4 / f64::from(ql2.head_dpi);
            entry.2.insert(
                ql2.name.to_owned(),
                json!({
                    "media_code": media.code,
                    "media_type": media.kind.wire_code(),
                    "head_dpi": ql2.head_dpi,
                    "feed_dpi": f.feed_dpi,
                    "printable_height_points": media.printable_pins,
                    "width_offset_dots": media.width_offset_dots,
                    "left_margin_pins": media.left_margin_pins,
                    "right_margin_pins": media.right_margin_pins,
                    "min_length_dots": min_len,
                    "max_length_dots": max_len,
                    "margin_dots": margin,
                    "max_margin_dots": max_margin,
                    "continuous_min_margin_dots": cont_min,
                    "continuous_max_margin_dots": f.margin_dots.1,
                    "device_margin_supported": true,
                    "tape_width_mm": media.width_mm,
                    "cross_min_margin_mm": cross_mm,
                }),
            );
        }
    }
    let media: Vec<Value> = by_code
        .into_values()
        .map(|(m, model_names, specs)| {
            json!({
                "id": m.id,
                "code": m.code,
                "name": m.display_name(),
                "kind": ql2_kind_key(m.kind, m.shape),
                "shape": m.shape,
                "width_mm": m.width_mm,
                "length_mm": m.length_mm,
                "media_type": m.kind.wire_code(),
                "models": model_names,
                "native_models": model_names,
                "native_specs": specs,
            })
        })
        .collect();
    json!({
        "manufacturer": "Brother QL 新一代",
        "adapter": models::ADAPTER_BROTHER_QL2,
        "source": "新一代 QL 耗材规格",
        "tape_colors": [],
        "text_colors": [],
        "kinds": [
            {"code": 0x0A, "kind": "tape", "name": "连续卷"},
            {"code": 0x0B, "kind": "die_cut", "name": "模切标签"},
            {"code": 0x0B, "kind": "die_cut_round", "name": "圆形标签"},
            {"code": 0x0B, "kind": "wristband", "name": "腕带"},
            {"code": 0x0B, "kind": "price_tag", "name": "价签"},
            {"code": 0x0B, "kind": "glasses", "name": "眼镜标签"},
            {"code": 0x0B, "kind": "self_expiring", "name": "自失效标签"},
        ],
        "combinations": [],
        "media": media,
    })
}

fn chip_rgb(value: &Value) -> Option<[u8; 3]> {
    let arr = value.as_array()?;
    if arr.len() != 3 {
        return None;
    }
    Some([
        u8::try_from(arr[0].as_u64()?).ok()?,
        u8::try_from(arr[1].as_u64()?).ok()?,
        u8::try_from(arr[2].as_u64()?).ok()?,
    ])
}

fn rgb_color_name([r, g, b]: [u8; 3]) -> &'static str {
    match (r >= 200, g >= 200, b >= 200) {
        (true, true, true) => "白色",
        (false, false, false) if r <= 60 && g <= 60 && b <= 60 => "黑色",
        (true, false, false) => "红色",
        (true, true, false) => "黄色",
        (false, true, false) => "绿色",
        (false, false, true) => "蓝色",
        _ => "自定义色",
    }
}

fn rgb_hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Visual consumable summary for a Brother QL2 printer based on status and optional media chip.
pub fn ql2_look(printer: &Printer) -> Option<Value> {
    let cap = &printer.capabilities;
    let loaded = &cap["loaded_media"];
    let chip = &cap["media_chip"];
    let remaining_percent = cap["remaining_percent"].as_f64();
    if loaded.is_object() {
        let kind_str = loaded["kind"].as_str().unwrap_or("");
        if kind_str == "no_media" {
            return None;
        }
        let shape = loaded["shape"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| chip["shape"].as_str())
            .unwrap_or("");
        let kind = match (kind_str, shape) {
            ("die_cut", "round") => "die_cut_round",
            ("die_cut", "wristband") => "wristband",
            ("die_cut", "price_tag") => "price_tag",
            ("die_cut", "glasses") => "glasses",
            ("die_cut", "self_expiring") => "self_expiring",
            ("die_cut", _) => "die_cut",
            _ => "tape",
        };
        let chip_dim = |cent_key: &str, mm_key: &str| {
            chip[cent_key]
                .as_u64()
                .filter(|&v| v > 0)
                .map(|v| (v as f64 * 0.254 * 100.0).round() / 100.0)
                .or_else(|| chip[mm_key].as_f64().filter(|&v| v > 0.0))
        };
        let width = loaded["width_mm"]
            .as_f64()
            .filter(|w| *w > 0.0)
            .or_else(|| chip_dim("width_cent_inch", "width_mm"))
            .or_else(|| {
                printer
                    .config
                    .media_width_mm
                    .map(|w| models::width_mm(&printer.config.adapter, w))
            })?;
        let length = loaded["length_mm"]
            .as_f64()
            .filter(|l| *l > 0.0)
            .or_else(|| chip_dim("length_cent_inch", "length_mm"));
        let two_color = loaded["two_color_detected"] == true;
        let bg_rgb = chip_rgb(&chip["background_color_rgb"]);
        let fg_rgb = chip_rgb(&chip["text_color_1_rgb"]);
        let tape = match bg_rgb {
            Some(rgb) => json!({
                "code": null,
                "name": rgb_color_name(rgb),
                "rgb": rgb_hex(rgb),
                "finish": "plain",
            }),
            None => json!({"code": 1, "name": "白色", "rgb": "#ffffff", "finish": "plain"}),
        };
        let text = if two_color {
            let rgb = fg_rgb.unwrap_or([0x11, 0x11, 0x11]);
            json!({
                "code": 4,
                "name": "黑 / 红",
                "rgb": rgb_hex(rgb),
                "finish": "plain",
            })
        } else if let Some(rgb) = fg_rgb {
            json!({
                "code": null,
                "name": rgb_color_name(rgb),
                "rgb": rgb_hex(rgb),
                "finish": "plain",
            })
        } else {
            json!({"code": 8, "name": "黑色", "rgb": "#111111", "finish": "plain"})
        };
        let total_length_mm = chip["total_length_mm"]
            .as_u64()
            .filter(|&len| len > 0)
            .or_else(|| loaded["total_length_mm"].as_u64().filter(|&len| len > 0));
        let chip_name = chip["display_name"]
            .as_str()
            .or_else(|| loaded["chip_name"].as_str())
            .filter(|s| !s.trim().is_empty());
        return Some(json!({
            "kind": kind,
            "kind_name": loaded["display_name"].as_str(),
            "chip_name": chip_name,
            "media_code": loaded["matched_code"].as_str(),
            "width_mm": width,
            "length_mm": length,
            "total_length_mm": total_length_mm,
            "remaining_percent": remaining_percent,
            "two_color_detected": two_color,
            "tape": tape,
            "text": text,
        }));
    }
    let width = printer
        .config
        .media_width_mm
        .map(|w| models::width_mm(&printer.config.adapter, w))?;
    Some(json!({
        "kind": "tape",
        "kind_name": null,
        "width_mm": width,
        "tape": null,
        "text": null,
    }))
}
