//! Normalized tape/text colour identities and physical width extraction for cross-model and
//! cross-vendor scheduling comparisons.
use super::epson;
use crate::{model::Printer, protocol::brother::media as reference};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Vendor-independent colour identity used when comparing tape/text colours across models or vendors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NormalizedColor {
    White,
    Black,
    Clear,
    Red,
    Blue,
    Yellow,
    Green,
    Gold,
    Silver,
    Gray,
    Pink,
    Orange,
    Brown,
    Purple,
    LightBlue,
    MintGreen,
    DarkBlue,
    WineRed,
    BerryPink,
    LimeGreen,
    FluorescentOrange,
    FluorescentYellow,
}

/// Normalized tape and text colours reported by a device's loaded cassette.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalizedMediaColors {
    pub tape: NormalizedColor,
    pub text: NormalizedColor,
}

fn brother_tape_color(code: u8) -> Option<NormalizedColor> {
    use NormalizedColor::*;
    match code {
        1 | 32 | 112 | 128 | 144 => Some(White),
        3 | 9 | 33 => Some(Clear),
        4 | 49 => Some(Red),
        5 | 48 | 98 => Some(Blue),
        6 | 96 | 145 => Some(Yellow),
        7 => Some(Green),
        8 => Some(Black),
        11 | 35 => Some(Gold),
        12 | 17 | 34 | 36 => Some(Silver),
        15 => Some(LightBlue),
        16 => Some(MintGreen),
        37 => Some(Purple),
        64 => Some(FluorescentOrange),
        65 => Some(FluorescentYellow),
        80 => Some(BerryPink),
        81 => Some(Gray),
        82 => Some(LimeGreen),
        83 => Some(DarkBlue),
        84 => Some(WineRed),
        97 => Some(Pink),
        _ => None,
    }
}

fn brother_text_color(code: u8) -> Option<NormalizedColor> {
    use NormalizedColor::*;
    match code {
        1 => Some(White),
        4 => Some(Red),
        5 | 98 => Some(Blue),
        8 => Some(Black),
        10 => Some(Gold),
        _ => None,
    }
}

fn epson_tape_color(code: u8) -> Option<NormalizedColor> {
    use NormalizedColor::*;
    match code {
        0 => Some(Black),
        1 => Some(Gray),
        2 => Some(Clear),
        3 => Some(Gold),
        4 => Some(Red),
        5 => Some(Pink),
        6 => Some(Orange),
        7 | 9 => Some(White),
        8 => Some(Yellow),
        10 => Some(Green),
        11 => Some(Brown),
        12 => Some(Blue),
        13 => Some(Silver),
        14 => Some(Purple),
        _ => None,
    }
}

fn epson_text_color(code: u8) -> Option<NormalizedColor> {
    use NormalizedColor::*;
    match code {
        0x00 | 0x60 => Some(Black),
        0x20 => Some(Gray),
        0x40 => Some(Blue),
        0x80 => Some(Red),
        0xA0 => Some(Gold),
        0xC0 => Some(White),
        _ => None,
    }
}

fn cap_u8(cap: &Value, name: &str) -> Option<u8> {
    cap[name]
        .as_u64()
        .and_then(|value| u8::try_from(value).ok())
}

/// Normalized tape and text colour pair from a printer's latest status block.
/// Returns `None` when either colour is unknown, unreported, "other", or non-printable special media.
pub fn normalized_colors(printer: &Printer) -> Option<NormalizedMediaColors> {
    let cap = &printer.capabilities;
    match printer.config.adapter.as_str() {
        "brother_raster" => {
            if cap["source"] == "brother_web" {
                return None;
            }
            let tape = cap_u8(cap, "tape_color").and_then(brother_tape_color)?;
            let text = cap_u8(cap, "text_color").and_then(brother_text_color)?;
            Some(NormalizedMediaColors { tape, text })
        }
        "epson_labelworks" => {
            if !epson::supports_colour_sensing(&printer.config.model) {
                return None;
            }
            let (tape, text) = epson::colour_codes(cap);
            Some(NormalizedMediaColors {
                tape: tape.and_then(epson_tape_color)?,
                text: text.and_then(epson_text_color)?,
            })
        }
        _ => None,
    }
}

/// Physical tape width in millimetres reported by the device's full status block.
/// Returns `None` for unprobed printers, web-only Brother status, or unrecognized widths.
pub fn reported_width_mm(printer: &Printer) -> Option<f64> {
    let cap = &printer.capabilities;
    match printer.config.adapter.as_str() {
        "brother_raster" => {
            if cap["source"] == "brother_web" {
                return None;
            }
            let kind = cap_u8(cap, "media_type").filter(|code| *code != 0)?;
            let code = cap_u8(cap, "media_width_code")
                .or_else(|| cap_u8(cap, "media_width_mm"))
                .filter(|code| *code != 0)?;
            let length = cap_u8(cap, "media_length_mm").unwrap_or(0);
            reference::physical_size(kind, code, length).0
        }
        "epson_labelworks" => cap["media_width_mm"].as_f64().filter(|width| *width > 0.0),
        "brother_ql" | "brother_ql2" => cap["loaded_media"]["width_mm"]
            .as_f64()
            .filter(|width| *width > 0.0),
        "brother_vc500w" => cap["loaded_roll"]["nominal_width_mm"]
            .as_f64()
            .filter(|width| *width > 0.0),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Finish, brother};
    use super::*;
    use serde_json::json;

    fn printer(adapter: &str, model: &str, width: Option<u8>, capabilities: Value) -> Printer {
        serde_json::from_value(json!({
            "id": "fixture", "name": "Fixture", "manufacturer": "Fixture",
            "model": model, "location": "", "adapter": adapter,
            "endpoint": "tcp://127.0.0.1:9100", "web_url": null,
            "media_width_mm": width, "enabled": true, "capabilities": capabilities,
            "status": "ready", "last_seen": 1, "last_error": null, "created_at": 1
        }))
        .unwrap()
    }

    #[test]
    fn normalized_colors_cover_every_catalogue_code_and_align_across_vendors() {
        for (table, map) in [
            (
                brother::TAPE,
                brother_tape_color as fn(u8) -> Option<NormalizedColor>,
            ),
            (brother::TEXT, brother_text_color),
            (epson::TAPE, epson_tape_color),
            (epson::TEXT, epson_text_color),
        ] {
            for entry in table {
                let expected_known = !matches!(entry.finish, Finish::Other | Finish::Special);
                assert_eq!(
                    map(entry.code).is_some(),
                    expected_known,
                    "code {}",
                    entry.code
                );
            }
        }
        let b_white = printer(
            "brother_raster",
            "PT-P950NW",
            Some(12),
            json!({"media_type":1,"media_width_code":12,"media_length_mm":0,"tape_color":1,"text_color":8}),
        );
        let b_matte = printer(
            "brother_raster",
            "PT-P900W",
            Some(12),
            json!({"media_type":1,"media_width_code":12,"media_length_mm":0,"tape_color":32,"text_color":8}),
        );
        let e_white = printer(
            "epson_labelworks",
            "LW-Z5000",
            Some(12),
            json!({"media_type":0,"media_width_mm":12,"is_big_roll":false,"raw_fields":{"T8S":9}}),
        );
        let e_white_alt = printer(
            "epson_labelworks",
            "LW-Z5010",
            Some(12),
            json!({"media_type":0,"media_width_mm":12,"is_big_roll":false,"raw_fields":{"T8S":0x67}}),
        );
        assert_eq!(normalized_colors(&b_white), normalized_colors(&b_matte));
        assert_eq!(normalized_colors(&b_white), normalized_colors(&e_white));
        assert_eq!(normalized_colors(&e_white), normalized_colors(&e_white_alt));
        // Unknown / Other / Command Level 3 / web fallback remain None.
        let b_other = printer(
            "brother_raster",
            "PT-P950NW",
            Some(12),
            json!({"media_type":1,"media_width_code":12,"media_length_mm":0,"tape_color":2,"text_color":8}),
        );
        let b_web = printer(
            "brother_raster",
            "PT-P950NW",
            Some(12),
            json!({"source":"brother_web","width_mm":12.0}),
        );
        let e_level3 = printer(
            "epson_labelworks",
            "LW-1000P",
            Some(12),
            json!({"media_type":0,"media_width_mm":12,"is_big_roll":false,"raw_fields":{"TO":0}}),
        );
        assert!(normalized_colors(&b_other).is_none());
        assert!(normalized_colors(&b_web).is_none());
        assert!(normalized_colors(&e_level3).is_none());
        // F5 models carry T8S without colour sensing hardware; T8S=0 must never decode as black-on-black.
        for model in ["LW-C610", "LW-C630", "LW-Z730", "LW-C650"] {
            let f5_24 = printer(
                "epson_labelworks",
                model,
                Some(24),
                json!({"media_type":0,"media_width_mm":24,"is_big_roll":false,"raw_fields":{"T8S":0}}),
            );
            assert!(normalized_colors(&f5_24).is_none(), "{model} 24mm");
            let f5_4 = printer(
                "epson_labelworks",
                model,
                Some(4),
                json!({"media_type":0,"media_width_mm":4,"is_big_roll":false,"raw_fields":{"T8S":0}}),
            );
            assert!(normalized_colors(&f5_4).is_none(), "{model} 4mm");
        }
        // Physical width distinguishes Brother 3.5 mm (code 4) from Epson 4.0 mm (code 4) and HS 2:1.
        let b_narrow = printer(
            "brother_raster",
            "PT-P950NW",
            Some(4),
            json!({"media_type":1,"media_width_code":4,"media_length_mm":0,"tape_color":1,"text_color":8}),
        );
        let e_narrow = printer(
            "epson_labelworks",
            "LW-Z5000",
            Some(4),
            json!({"media_type":0,"media_width_mm":4,"is_big_roll":false,"raw_fields":{"T8S":0}}),
        );
        let b_tube = printer(
            "brother_raster",
            "PT-P950NW",
            Some(12),
            json!({"media_type":0x11,"media_width_code":12,"media_length_mm":0,"tape_color":0x70,"text_color":8}),
        );
        assert_eq!(reported_width_mm(&b_narrow), Some(3.5));
        assert_eq!(reported_width_mm(&e_narrow), Some(4.0));
        assert_eq!(reported_width_mm(&b_tube), Some(11.7));
        assert_eq!(reported_width_mm(&b_web), None);
    }
}
