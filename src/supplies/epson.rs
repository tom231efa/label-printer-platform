//! Epson LabelWorks consumables: status colour codes, display RGB approximations matching
//! official software behavior, and supported media
//! widths per networked model. Cartridge part numbers (SKUs) are not stored here.
use super::Finish::{Clear, Metallic, Plain};
use super::{Colour, Finish, Medium};
use serde_json::{Value, json};

pub const SOURCE: &str = "Epson 耗材规格";

const fn colour(code: u8, rgb: [u8; 3], finish: Finish, name: &'static str) -> Colour {
    Colour {
        code,
        rgb,
        finish,
        name: Some(name),
    }
}

/// Tape colours: the low four bits of status byte 21 (T8S), with Simplified Chinese display names.
pub const TAPE: &[Colour] = &[
    colour(0, [0x00, 0x00, 0x00], Plain, "黑色"),
    colour(1, [0xDA, 0xDA, 0xDA], Plain, "灰色"),
    colour(2, [0xD4, 0xF0, 0xFF], Clear, "透明"),
    colour(3, [0xDC, 0xDC, 0x00], Metallic, "金色"),
    colour(4, [0xFF, 0x48, 0x48], Plain, "红色"),
    colour(5, [0xFF, 0x6B, 0xC6], Plain, "粉色"),
    colour(6, [0xFF, 0xAA, 0x00], Plain, "橙色"),
    colour(7, [0xFF, 0xFF, 0xFF], Plain, "白色"),
    colour(8, [0xFF, 0xFF, 0x00], Plain, "黄色"),
    colour(9, [0xFF, 0xFF, 0xFF], Plain, "白色"),
    colour(10, [0x00, 0xB9, 0x7A], Plain, "绿色"),
    colour(11, [0x50, 0x32, 0x00], Plain, "棕色"),
    colour(12, [0x6B, 0x8F, 0xFF], Plain, "蓝色"),
    colour(13, [0xB6, 0xB6, 0xB6], Metallic, "银色"),
    colour(14, [0xC6, 0x6B, 0xFF], Plain, "紫色"),
];

/// Text colours: the three high bits of status byte 21 (T8S).
pub const TEXT: &[Colour] = &[
    colour(0x00, [0x00, 0x00, 0x00], Plain, "黑色"),
    colour(0x20, [0xDA, 0xDA, 0xDA], Plain, "灰色"),
    colour(0x40, [0x6B, 0x8F, 0xFF], Plain, "蓝色"),
    colour(0x60, [0x00, 0x00, 0x00], Plain, "黑色"),
    colour(0x80, [0xFF, 0x48, 0x48], Plain, "红色"),
    colour(0xA0, [0xDC, 0xDC, 0x00], Plain, "金色"),
    colour(0xC0, [0xFF, 0xFF, 0xFF], Plain, "白色"),
];

/// Status tape kind code and how the medium is drawn.
pub const KINDS: &[(u8, &str)] = &[
    (0, "tape"),
    (1, "tape"),
    (16, "self_laminating"),
    (17, "folder"),
    (64, "tape"),
    (80, "tape"),
    (81, "tape"),
    (82, "tube"),
    (83, "tape"),
    (84, "die_cut"),
    (85, "die_cut"),
    (86, "die_cut"),
    (87, "die_cut"),
    (88, "die_cut"),
    (96, "die_cut_round"),
    (97, "die_cut_oval"),
    (98, "die_cut"),
    (112, "tube"),
    (113, "tube"),
    (114, "tube"),
    (115, "tube"),
    (116, "tube"),
    (117, "tube"),
    (118, "tube"),
    (128, "tape"),
    (145, "tape"),
    (146, "ribbon"),
    (147, "tape"),
    (148, "tape"),
    (149, "tape"),
    (150, "fabric"),
    (151, "die_cut"),
];

const WIDTH_4_MM: &[&str] = &[
    "LW-Z5000",
    "LW-Z5010",
    "OK1000P",
    "LW-PX800",
    "LW-Z900",
    "LW-PX900",
    "LW-PX400",
    "OK600P",
    "LW-C410",
    "LW-Z710",
    "LW-700",
    "2020LSTB",
    "OK730",
    "LW-K740",
    "LW-900P",
    "PEARLabel 360",
    "OK900P",
    "PEARLabel 270",
    "LW-Z700",
    "LW-PX700",
    "LW-K600",
    "LW-PX750",
    "LW-C610",
    "LW-Z730",
    "LW-C650",
];
const WIDTH_6_TO_18_MM: &[&str] = &[
    "LW-Z5000",
    "LW-Z5010",
    "LW-1000P",
    "OK1000P",
    "LW-PX800",
    "LW-Z900",
    "LW-PX900",
    "LW-600P",
    "LW-PX400",
    "OK600P",
    "LW-C410",
    "LW-Z710",
    "LW-700",
    "2020LSTB",
    "OK730",
    "LW-K740",
    "LW-900P",
    "PEARLabel 360",
    "OK900P",
    "PEARLabel 270",
    "LW-Z700",
    "LW-PX700",
    "LW-K600",
    "LW-PX750",
    "LW-C610",
    "LW-C630",
    "LW-Z730",
    "LW-C650",
];
const WIDTH_24_MM: &[&str] = &[
    "LW-Z5000",
    "LW-Z5010",
    "LW-1000P",
    "OK1000P",
    "LW-PX800",
    "LW-Z900",
    "LW-PX900",
    "LW-600P",
    "LW-PX400",
    "OK600P",
    "LW-Z710",
    "LW-700",
    "2020LSTB",
    "OK730",
    "LW-K740",
    "LW-900P",
    "PEARLabel 360",
    "OK900P",
    "PEARLabel 270",
    "LW-Z700",
    "LW-PX700",
    "LW-K600",
    "LW-PX750",
    "LW-C610",
    "LW-C630",
    "LW-Z730",
    "LW-C650",
    "Pro100",
    "PEARLabel 400iXL",
];
const WIDTH_36_MM: &[&str] = &[
    "LW-Z5000",
    "LW-Z5010",
    "LW-1000P",
    "OK1000P",
    "LW-PX800",
    "LW-Z900",
    "LW-PX900",
    "LW-900P",
    "PEARLabel 360",
    "OK900P",
];
const WIDTH_50_MM: &[&str] = &["LW-Z5000", "LW-Z5010", "Pro100", "PEARLabel 400iXL"];
const WIDTH_100_MM: &[&str] = &["Pro100", "PEARLabel 400iXL"];
const WIDE: &[&str] = &["LW-Z5000", "LW-Z5010"];
const Z900_MODELS: &[&str] = &["LW-Z900", "LW-PX900"];
/// Non-Pro100 models with 24 mm tape capability (official drivers: 24 mm folder, self-lam, Ø6/Ø10-11 mm tube).
const NON_PRO100_24_MM: &[&str] = &[
    "LW-Z5000",
    "LW-Z5010",
    "LW-1000P",
    "OK1000P",
    "LW-PX800",
    "LW-Z900",
    "LW-PX900",
    "LW-600P",
    "LW-PX400",
    "OK600P",
    "LW-Z710",
    "LW-700",
    "2020LSTB",
    "OK730",
    "LW-K740",
    "LW-900P",
    "PEARLabel 360",
    "OK900P",
    "PEARLabel 270",
    "LW-Z700",
    "LW-PX700",
    "LW-K600",
    "LW-PX750",
    "LW-C610",
    "LW-C630",
    "LW-Z730",
    "LW-C650",
];
/// Models whose official drivers list Ø14 mm shrink tube (all non-Pro100 24 mm models except 900P family).
const TUBE_14_MM: &[&str] = &[
    "LW-Z5000",
    "LW-Z5010",
    "LW-1000P",
    "OK1000P",
    "LW-PX800",
    "LW-Z900",
    "LW-PX900",
    "LW-600P",
    "LW-PX400",
    "OK600P",
    "LW-Z710",
    "LW-700",
    "2020LSTB",
    "OK730",
    "LW-K740",
    "PEARLabel 270",
    "LW-Z700",
    "LW-PX700",
    "LW-K600",
    "LW-PX750",
    "LW-C610",
    "LW-C630",
    "LW-Z730",
    "LW-C650",
];
/// Models whose official drivers list Ø21 mm shrink tube.
const TUBE_21_MM: &[&str] = &[
    "LW-Z5000", "LW-Z5010", "LW-1000P", "OK1000P", "LW-PX800", "LW-Z900", "LW-PX900",
];

const fn medium(
    id: Option<u16>,
    name: &'static str,
    kind: &'static str,
    width_mm: f32,
    models: &'static [&'static str],
) -> Medium {
    Medium {
        id,
        name,
        kind,
        width_mm,
        length_mm: None,
        models,
    }
}

const fn cut_for(
    id: u16,
    name: &'static str,
    kind: &'static str,
    width_mm: f32,
    length_mm: f32,
    models: &'static [&'static str],
) -> Medium {
    Medium {
        length_mm: Some(length_mm),
        ..medium(Some(id), name, kind, width_mm, models)
    }
}

/// Supported Epson LabelWorks media widths and fixed sizes; `id` is absent for plain continuous widths.
pub const MEDIA: &[Medium] = &[
    medium(None, "4mm(1/6\")", "tape", 4.0, WIDTH_4_MM),
    medium(None, "6mm(1/4\")", "tape", 6.0, WIDTH_6_TO_18_MM),
    medium(None, "9mm(3/8\")", "tape", 9.0, WIDTH_6_TO_18_MM),
    medium(None, "12mm(1/2\")", "tape", 12.0, WIDTH_6_TO_18_MM),
    medium(None, "18mm(3/4\")", "tape", 18.0, WIDTH_6_TO_18_MM),
    medium(None, "24mm(1\")", "tape", 24.0, WIDTH_24_MM),
    medium(None, "36mm(1-1/2\")", "tape", 36.0, WIDTH_36_MM),
    medium(None, "50mm(2\")", "tape", 50.0, WIDTH_50_MM),
    medium(None, "100mm(4\")", "tape", 100.0, WIDTH_100_MM),
    medium(
        Some(4),
        "18mm(3/4\")（文件夹）",
        "folder",
        18.0,
        WIDTH_6_TO_18_MM,
    ),
    medium(
        Some(3),
        "24mm(1\")（文件夹）",
        "folder",
        24.0,
        NON_PRO100_24_MM,
    ),
    medium(
        Some(9),
        "36mm(1-1/2\")（文件夹）",
        "folder",
        36.0,
        WIDTH_36_MM,
    ),
    medium(
        Some(1),
        "24mm(1\")（线缆）",
        "self_laminating",
        24.0,
        NON_PRO100_24_MM,
    ),
    medium(
        Some(2),
        "36mm(1-1/2\")（线缆）",
        "self_laminating",
        36.0,
        WIDTH_36_MM,
    ),
    medium(Some(5), "Ø3mm（热缩管）", "tube", 3.0, WIDTH_6_TO_18_MM),
    medium(Some(6), "Ø5mm（热缩管）", "tube", 5.0, WIDTH_6_TO_18_MM),
    medium(Some(7), "Ø6mm（热缩管）", "tube", 6.0, NON_PRO100_24_MM),
    medium(
        Some(8),
        "Ø10/11mm（热缩管）",
        "tube",
        10.0,
        NON_PRO100_24_MM,
    ),
    medium(Some(12), "Ø14mm（热缩管）", "tube", 14.0, TUBE_14_MM),
    medium(Some(13), "Ø21mm（热缩管）", "tube", 21.0, TUBE_21_MM),
    medium(Some(313), "24mm(1\")（热缩管）", "tube", 24.0, WIDTH_100_MM),
    medium(Some(314), "50mm(2\")（热缩管）", "tube", 50.0, WIDTH_100_MM),
    cut_for(
        299,
        "圆形模切 25.4x25.4mm",
        "die_cut_round",
        25.4,
        25.4,
        Z900_MODELS,
    ),
    cut_for(
        300,
        "椭圆模切 25.4x38.1mm",
        "die_cut_oval",
        25.4,
        38.1,
        Z900_MODELS,
    ),
    cut_for(
        301,
        "矩形模切 25.4x38.1mm",
        "die_cut",
        25.4,
        38.1,
        Z900_MODELS,
    ),
    cut_for(
        311,
        "预裁切标签 90x45mm",
        "die_cut",
        90.0,
        45.0,
        WIDTH_100_MM,
    ),
    cut_for(
        315,
        "模切标签 96x150mm",
        "die_cut",
        96.0,
        150.0,
        WIDTH_100_MM,
    ),
    cut_for(316, "模切标签 96x75mm", "die_cut", 96.0, 75.0, WIDTH_100_MM),
    cut_for(317, "模切标签 96x50mm", "die_cut", 96.0, 50.0, WIDTH_100_MM),
    cut_for(318, "模切标签 62x75mm", "die_cut", 62.0, 75.0, WIDTH_100_MM),
    cut_for(319, "模切标签 25x50mm", "die_cut", 25.0, 50.0, WIDTH_100_MM),
    cut_for(
        71,
        "模切线缆 12.7x19.1mm",
        "self_laminating",
        12.7,
        19.1,
        WIDE,
    ),
    cut_for(
        72,
        "模切线缆 12.7x38.1mm",
        "self_laminating",
        12.7,
        38.1,
        WIDE,
    ),
    cut_for(
        73,
        "模切线缆 25.4x38.1mm",
        "self_laminating",
        25.4,
        38.1,
        WIDE,
    ),
    cut_for(
        74,
        "模切线缆 38.1x38.1mm",
        "self_laminating",
        38.1,
        38.1,
        WIDE,
    ),
    cut_for(75, "模切热缩管 Ø3.2x25mm", "tube", 3.2, 25.0, WIDE),
    cut_for(76, "模切热缩管 Ø6.4x35mm", "tube", 6.4, 35.0, WIDE),
];

fn find(table: &'static [Colour], code: u8) -> Option<Value> {
    table
        .iter()
        .find(|colour| colour.code == code)
        .map(|colour| colour.view(None))
}

fn direct(value: u64) -> Value {
    // The red component is the highest byte of the 32-bit field.
    let hex = format!("#{:06x}", (value >> 8) & 0xff_ff_ff);
    json!({"code":null,"name":null,"rgb":hex,"finish":"plain"})
}

/// Whether the Epson model's hardware and official SDK report cartridge tape/ribbon colours
/// (`LW-Z5000` / `LW-Z5010` only, per the official LW-Print SDK manual).
pub fn supports_colour_sensing(model: &str) -> bool {
    crate::protocol::epson::profile(model).is_ok_and(|profile| profile.extended_status)
}

/// Decoded Epson tape and text palette codes from status byte 21 (T8S), or `None` when the model
/// does not sense cartridge colours or the status does not carry named colours (bit 4 set or big roll).
pub fn colour_codes(status: &Value) -> (Option<u8>, Option<u8>) {
    if status["model"]
        .as_str()
        .is_some_and(|model| !supports_colour_sensing(model))
    {
        return (None, None);
    }
    if status["is_big_roll"] == true {
        return (None, None);
    }
    let Some(shade) = status["raw_fields"]["T8S"]
        .as_u64()
        .and_then(|value| u8::try_from(value).ok())
    else {
        return (None, None);
    };
    if status["media_width_mm"] == 4 {
        let tape = match shade & 38 {
            2 => 12,
            4 => 2,
            32 => 8,
            34 => 10,
            36 => 4,
            _ => 9,
        };
        return (Some(tape), Some(0x00));
    }
    if shade & 0x10 != 0 {
        return (None, None);
    }
    let tape = shade & 0x0f;
    let text = shade & 0xe0;
    // Unreported non-4 mm colour byte (`T8S == 0`) or impossible black-on-black (`0x60`)
    // must not render as #000000 on #000000; genuine black-ground tapes carry nonzero ink bits.
    if tape == 0 && matches!(text, 0x00 | 0x60) {
        return (None, None);
    }
    (Some(tape), Some(text))
}

/// Tape and text colour of the loaded cartridge derived from the device status.
/// Only models with colour sensing (`LW-Z5000` / `LW-Z5010`) decode colours: a big roll states
/// both as RGB (`BTR`, `BRR`), otherwise `T8S` holds them while bit 4 is clear (with a separate
/// 4 mm table). Models without colour sensing return `(None, None)` even when `T8S` is present.
pub fn colours(status: &Value) -> (Option<Value>, Option<Value>) {
    if status["model"]
        .as_str()
        .is_some_and(|model| !supports_colour_sensing(model))
    {
        return (None, None);
    }
    let field = |name: &str| status["raw_fields"][name].as_u64();
    if status["is_big_roll"] == true {
        let btr = field("BTR");
        let brr = field("BRR");
        if matches!((btr, brr), (Some(0), Some(0))) {
            return (None, None);
        }
        return (btr.map(direct), brr.map(direct));
    }
    let (tape, text) = colour_codes(status);
    (
        tape.and_then(|code| find(TAPE, code)),
        text.and_then(|code| find(TEXT, code)),
    )
}
