//! Built-in templates shipped with the web client: every document passes the server-side template
//! validation, and every barcode fits its box on each print head it can be opened on.
use label_printer_platform::{
    barcodes::{BarcodeInput, generate_detailed},
    editor_store::{ResourceKind, validate_resource},
};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs};

const TAPES: [u64; 6] = [6, 9, 12, 18, 24, 36];
/// `(head dpi, printable dots per tape in `TAPES` order)`; 0 where the head takes no such tape.
const HEADS: &[(u32, [u32; 6])] = &[
    (360, [64, 106, 150, 234, 320, 454]),
    (180, [32, 50, 70, 112, 128, 0]),
    (360, [72, 108, 144, 216, 288, 384]),
    (360, [0, 0, 0, 0, 256, 0]),
    (180, [36, 54, 72, 108, 128, 0]),
    (180, [0, 0, 0, 96, 0, 0]),
    (300, [60, 90, 120, 180, 240, 361]),
    (270, [54, 81, 108, 162, 192, 0]),
];

fn templates() -> Vec<Value> {
    let mut files: Vec<_> = fs::read_dir("web")
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.starts_with("templates-") && n.ends_with(".json"))
        .collect();
    files.sort();
    assert_eq!(files.len(), 8, "one pack per category");
    files
        .iter()
        .flat_map(|name| {
            let pack: Value =
                serde_json::from_str(&fs::read_to_string(format!("web/{name}")).unwrap()).unwrap();
            let category = pack["category"].as_str().unwrap().to_owned();
            assert_eq!(name, &format!("templates-{category}.json"));
            pack["templates"].as_array().unwrap().clone()
        })
        .collect()
}

/// Sample values for data placeholders, as a user would bind them.
fn bind(text: &str) -> String {
    text.replace("{{打印序号}}", "999")
        .replace("{{档号}}", "2026-WS-0001")
}

fn barcode_size(object: &Value, dpi: u32, bar_height_mm: Option<f64>) -> (u32, u32) {
    let mut input = json!({
        "symbology": object["symbology"],
        "text": bind(object["text"].as_str().unwrap()),
        "include_text": false,
        "dpi": dpi,
        "narrow_bar_mm": object["narrow_bar_mm"],
    });
    if let Some(h) = bar_height_mm {
        input["bar_height_mm"] = json!(h);
    }
    if let Some(level) = object.get("qr_ec_level") {
        input["qr_ec_level"] = level.clone();
    }
    let input: BarcodeInput = serde_json::from_value(input).unwrap();
    let generated = generate_detailed(&input).unwrap();
    (generated.width, generated.height)
}

#[test]
fn every_builtin_template_passes_server_validation() {
    let all = templates();
    assert!((24..=64).contains(&all.len()), "{} templates", all.len());
    let ids: BTreeSet<_> = all.iter().map(|t| t["id"].as_str().unwrap()).collect();
    assert_eq!(ids.len(), all.len(), "template ids are unique");
    for template in &all {
        validate_resource(ResourceKind::Template, &template["document"])
            .unwrap_or_else(|e| panic!("{}: {e}", template["id"]));
    }
}

#[test]
fn every_barcode_fits_its_box_on_every_head() {
    let mut checked = 0;
    for template in templates() {
        let id = template["id"].as_str().unwrap();
        let document = &template["document"];
        let design_height = document["height_mm"].as_f64().unwrap();
        // (dpi, scale): tape templates open scaled to the printable height of a matching tape.
        let cases: Vec<(u32, f64)> = match template["tape_mm"].as_u64() {
            Some(tape) => HEADS
                .iter()
                .filter_map(|(dpi, table)| {
                    let dots = table[TAPES.iter().position(|t| *t == tape)?];
                    (dots > 0).then_some((
                        *dpi,
                        f64::from(dots) * 25.4 / f64::from(*dpi) / design_height,
                    ))
                })
                .collect(),
            None => vec![(document["dpi"].as_u64().unwrap() as u32, 1.0)],
        };
        assert!(!cases.is_empty(), "{id}: no head prints this tape");
        for object in document["objects"].as_array().unwrap() {
            if object["type"] != "barcode" {
                continue;
            }
            for &(dpi, k) in &cases {
                let k = if (k - 1.0).abs() > 0.005 { k } else { 1.0 };
                let bar = object["bar_height_mm"]
                    .as_f64()
                    .map(|h| (h * k * 10.0).round() / 10.0);
                let (w, h) = barcode_size(object, dpi, bar);
                let px = |mm: f64| mm * k * f64::from(dpi) / 25.4;
                let (box_w, box_h) = (
                    px(object["width_mm"].as_f64().unwrap()),
                    px(object["height_mm"].as_f64().unwrap()),
                );
                assert!(
                    f64::from(w) <= box_w + 1e-6 && f64::from(h) <= box_h + 1e-6,
                    "{id} at {dpi} dpi ×{k:.3}: barcode {w}×{h} px in a {box_w:.1}×{box_h:.1} px box"
                );
                checked += 1;
            }
        }
    }
    assert!(checked >= 40, "{checked} barcode placements checked");
}
