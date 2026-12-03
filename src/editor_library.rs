//! Identifiers of the editor's built-in symbol library and decorative frame styles.
//!
//! Symbol identifiers are read from the same `web/symbols-*.json` packs the browser loads, so a
//! template can only reference a symbol that ships with this build. Frame styles are generated in
//! code by `web/editor-frames.js`; their identifiers are listed here and checked against that file
//! by the tests.
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{collections::HashSet, sync::OnceLock};

/// Symbol packs in library order, as embedded web assets.
pub const SYMBOL_PACKS: &[(&str, &str)] = &[
    ("electric", include_str!("../web/symbols-electric.json")),
    ("warning", include_str!("../web/symbols-warning.json")),
    ("chemical", include_str!("../web/symbols-chemical.json")),
    ("logistics", include_str!("../web/symbols-logistics.json")),
    ("cable", include_str!("../web/symbols-cable.json")),
    ("office", include_str!("../web/symbols-office.json")),
    ("device", include_str!("../web/symbols-device.json")),
    ("arrows", include_str!("../web/symbols-arrows.json")),
    ("marks", include_str!("../web/symbols-marks.json")),
    ("life", include_str!("../web/symbols-life.json")),
];

/// Decorative frame styles drawn by the editor.
pub const FRAME_IDS: &[&str] = &[
    "single",
    "double",
    "bold_thin",
    "rounded",
    "rounded_double",
    "chamfer",
    "notched",
    "folded",
    "brackets",
    "ornate",
    "title_bar",
    "side_tab",
    "capsule",
    "ribbon",
    "tag",
    "dashed",
    "dotted",
    "stamp",
    "scallop",
    "hazard",
];

fn parse_symbol_ids() -> HashSet<String> {
    let mut ids = HashSet::new();
    for (category, raw) in SYMBOL_PACKS {
        let pack: Value = serde_json::from_str(raw).expect("embedded symbol pack is valid JSON");
        assert_eq!(
            pack["category"].as_str(),
            Some(*category),
            "symbol pack category"
        );
        for symbol in pack["symbols"]
            .as_array()
            .expect("symbol pack lists symbols")
        {
            let id = symbol["id"].as_str().expect("symbol has an id");
            assert!(ids.insert(id.to_owned()), "duplicate symbol id {id}");
        }
    }
    ids
}

/// Every symbol identifier in the built-in library.
pub fn symbol_ids() -> &'static HashSet<String> {
    static IDS: OnceLock<HashSet<String>> = OnceLock::new();
    IDS.get_or_init(parse_symbol_ids)
}

fn opt_mm(o: &Value, key: &str, min: f64, max: f64, label: &str) -> Result<()> {
    if let Some(v) = o.get(key)
        && !v.is_null()
    {
        let n = v.as_f64().with_context(|| format!("{label}数值无效"))?;
        ensure!(
            n.is_finite() && (min..=max).contains(&n),
            "{label}须在 {min}–{max} mm 之间"
        );
    }
    Ok(())
}

/// A symbol object must name a symbol of the built-in library.
pub fn validate_symbol(o: &Value) -> Result<()> {
    let id = o["symbol_id"].as_str().context("符号对象缺少符号")?;
    ensure!(symbol_ids().contains(id), "符号不存在：{id}");
    Ok(())
}

/// A frame object must name a built-in style; line width and corner size are optional.
pub fn validate_frame(o: &Value) -> Result<()> {
    let id = o["frame_id"].as_str().context("边框对象缺少样式")?;
    ensure!(FRAME_IDS.contains(&id), "边框样式不存在：{id}");
    opt_mm(o, "stroke_mm", 0.1, 3.0, "边框线宽")?;
    opt_mm(o, "corner_mm", 0.5, 20.0, "边框角部")?;
    Ok(())
}
