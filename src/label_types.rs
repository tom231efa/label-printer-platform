mod catalog;

use crate::model::Printer;
use serde_json::{Value, json};

pub fn catalog() -> Value {
    json!({
        "items": catalog::items(),
        "detection_note": ""
    })
}

/// The loaded medium as the device reports it, with the look the web client draws.
pub fn media(printer: &Printer) -> Value {
    let mut result = reported_media(printer);
    result["appearance"] = crate::supplies::look(printer);
    result
}

fn reported_media(printer: &Printer) -> Value {
    let cap = &printer.capabilities;
    if printer.config.adapter == "brother_raster" {
        // A web fallback may supply width only. Never upgrade it to Raster evidence.
        if cap["source"] == "brother_web" {
            let mut result = cap.clone();
            result["last_seen"] = json!(printer.last_seen);
            return result;
        }
        let mut result =
            crate::protocol::brother::media::describe(cap, printer.config.media_width_mm);
        result["last_seen"] = json!(printer.last_seen);
        // Preserve Template-mode web metadata when SNMP status was merged with the web page.
        for key in [
            "command_mode",
            "device_status",
            "web_media_status",
            "web_media_label",
            "can_switch_mode_for_print",
        ] {
            if let Some(value) = cap.get(key).filter(|v| !v.is_null()) {
                result[key] = value.clone();
            }
        }
        if let Some(series) = crate::models::brother_series(&printer.config.model) {
            result["compatibility"] = crate::protocol::brother::media::compatibility_table(series);
        }
        return result;
    }
    if printer.config.adapter == "brother_ql" {
        let loaded = &cap["loaded_media"];
        let recognized = loaded["matched_code"]
            .as_str()
            .is_some_and(|s| !s.is_empty());
        let center_hole = loaded["center_hole_no_print_mm"]
            .as_f64()
            .filter(|v| *v > 0.0)
            .or_else(|| {
                loaded["matched_code"]
                    .as_str()
                    .and_then(crate::protocol::brother_ql::media_center_hole_no_print_mm)
            });
        return json!({
            "source": "brother_ql_status",
            "recognized": recognized,
            "model_name": cap["model_name"],
            "media_type": cap["media_type"],
            "media_name": loaded["display_name"],
            "matched_code": loaded["matched_code"],
            "kind": loaded["kind"],
            "shape": loaded["shape"],
            "width_mm": loaded["width_mm"],
            "length_mm": loaded["length_mm"],
            "center_hole_no_print_mm": center_hole,
            "two_color_detected": loaded["two_color_detected"] == true,
            "two_color_capable": loaded["two_color_capable"] == true,
            "roll_media_kind": crate::print_profiles::ql_roll_media_kind(printer),
            "roll_media_confirmable": crate::print_profiles::ql_is_roll_media_confirmable(printer),
            "device_state": cap["device_state"],
            "last_seen": printer.last_seen,
            "warnings": [],
        });
    }
    if printer.config.adapter == "brother_ql2" {
        let loaded = &cap["loaded_media"];
        let recognized = loaded["matched_code"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
            || loaded["chip_supported"] == true;
        return json!({
            "source": "brother_ql2_status",
            "recognized": recognized,
            "model_name": cap["model_name"],
            "media_type": cap["media_type"],
            "media_name": loaded["display_name"],
            "matched_code": loaded["matched_code"],
            "kind": loaded["kind"],
            "shape": loaded["shape"],
            "width_mm": loaded["width_mm"],
            "length_mm": loaded["length_mm"],
            "remaining_percent": cap["remaining_percent"],
            "supports_mode9": cap["supports_mode9"] == true,
            "two_color_detected": loaded["two_color_detected"] == true,
            "two_color_capable": loaded["two_color_capable"] == true,
            "media_chip": cap["media_chip"],
            "device_state": cap["device_state"],
            "last_seen": printer.last_seen,
            "warnings": [],
        });
    }
    if printer.config.adapter == "brother_fbpl" {
        return json!({
            "source": "brother_fbpl_status",
            "recognized": false,
            "model_name": cap["matched_model"].as_str().or_else(|| cap["reported_model"].as_str()),
            "media_type": null,
            "media_name": null,
            "width_mm": null,
            "length_mm": null,
            "consumables": cap["consumables"],
            "mileage_meters": cap["mileage_meters"],
            "device_state": cap["device_state"],
            "last_seen": printer.last_seen,
            "warnings": [],
        });
    }
    if printer.config.adapter == "brother_tdrj" {
        let loaded = &cap["loaded_media"];
        let recognized = loaded["matched_paper_id"].as_u64().is_some();
        return json!({
            "source": "brother_tdrj_status",
            "recognized": recognized,
            "sensor_reported": false,
            "model_name": cap["model_name"],
            "media_type": cap["media_type_raw"],
            "media_name": loaded["display_name"],
            "matched_paper_id": loaded["matched_paper_id"],
            "matched_code": loaded["matched_code"],
            "kind": loaded["kind"],
            "width_mm": loaded["width_mm"],
            "length_mm": loaded["length_mm"],
            "battery": cap["battery"],
            "device_state": cap["device_state"],
            "last_seen": printer.last_seen,
            "warnings": [],
        });
    }
    if printer.config.adapter == "brother_vc500w" {
        let loaded = &cap["loaded_roll"];
        let recognized = loaded["present"] == true && loaded["supported"] == true;
        let mut warnings = Vec::new();
        if loaded["low_media_warning"] == true || cap["low_media_warning"] == true {
            warnings.push("标签卷余量不足，请及时备卷");
        }
        return json!({
            "source": "brother_vc500w_xml",
            "recognized": recognized,
            "model_name": cap["config"]["model_name"],
            "media_type": null,
            "media_name": loaded["display_name"],
            "part_number": loaded["part_number"],
            "cassette_type": loaded["cassette_type"],
            "width_mm": loaded["nominal_width_mm"],
            "physical_width_mm": loaded["physical_width_mm"],
            "length_mm": null,
            "remain_inches": loaded["remain_inches"].as_f64().or_else(|| cap["remain_inches"].as_f64()),
            "low_media_warning": loaded["low_media_warning"] == true || cap["low_media_warning"] == true,
            "crossweb_dpi": cap["crossweb_dpi"],
            "modes": cap["modes"],
            "device_state": cap["device_state"],
            "last_seen": printer.last_seen,
            "warnings": warnings,
        });
    }
    if printer.config.adapter == "epson_labelworks" {
        let kind = cap["media_type"].as_u64();
        let name = cap["media_type_name"]
            .as_str()
            .filter(|name| *name != "Unknown");
        return json!({"source":"epson_labelworks_status","recognized":name.is_some(),
            "model_name":cap["model"],"media_type":kind,"media_name":name,
            "media_width_code":cap["media_width_code"],"width_mm":cap["media_width_mm"],"length_mm":null,
            "is_big_roll":cap["is_big_roll"],"tape_color_code":cap["tape_color"],"tape_color_name":null,
            "text_color_code":cap["ribbon_color"],"text_color_name":null,
            "status_code":cap["status"],"error_code":cap["error"],"error_remain":cap["error_remain"],
            "warning_code":cap["warning_code"],"device_state":cap["device_state"],
            "hardware_calibrated":false,"last_seen":printer.last_seen,"raw":cap["raw_fields"],
            "warnings":[]});
    }
    if printer.config.adapter == "ipp" {
        return json!({"source":"ipp_attributes","recognized":cap["media"].as_array().is_some_and(|v|!v.is_empty()),
            "media_type":null,"media_name":null,"width_mm":null,"raw":cap["media"],
            "warnings":[]});
    }
    json!({"source":"unknown","recognized":false,"media_type":null,"media_name":null,"width_mm":null,"raw":null,
        "warnings":[]})
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn printer(adapter: &str, capabilities: Value) -> Printer {
        serde_json::from_value(json!({"id":"fixture","name":"Fixture","manufacturer":"Fixture","model":"Fixture",
            "location":"","adapter":adapter,"endpoint":"tcp://127.0.0.1:9100","web_url":null,"media_width_mm":12,"enabled":true,
            "capabilities":capabilities,"status":"ready","last_seen":123,"last_error":null,"created_at":1})).unwrap()
    }

    #[test]
    fn catalog_contains_all_30_merged_styles_with_legacy_and_special_shape_ids() {
        let data = catalog();
        let items = data["items"].as_array().expect("items array");
        assert_eq!(items.len(), 30);

        let ids: BTreeSet<&str> = items
            .iter()
            .map(|item| item["id"].as_str().expect("string id"))
            .collect();
        assert_eq!(ids.len(), 30);

        let legacy = [
            "general",
            "die_cut",
            "faceplate",
            "cable_wrap",
            "cable_flag",
            "diecut_flag",
            "self_laminating",
            "heat_shrink",
            "pvc_tube",
            "patch_panel",
            "punchdown_block",
            "terminal_block",
            "breaker_box",
            "asset",
            "address",
            "barcode",
        ];
        for id in legacy {
            assert!(ids.contains(id), "missing legacy id: {id}");
        }

        let expected: BTreeSet<&str> = legacy
            .into_iter()
            .chain([
                "block_66",
                "mix_length",
                "ribbon_repeat",
                "vertical_text",
                "import_horizontal",
                "import_vertical",
                "round_label",
                "cd_dvd_label",
                "oval_label",
                "wristband",
                "price_tag",
                "glasses_tag",
                "self_expiring",
                "folder_index",
            ])
            .collect();
        assert_eq!(ids, expected);
    }

    #[test]
    fn catalog_origin_matches_official_entries_and_layouts() {
        let data = catalog();
        let items = data["items"].as_array().unwrap();
        let valid_layouts = [
            "standard",
            "ribbon",
            "wrap",
            "flag",
            "self_laminating",
            "heat_shrink",
            "panel",
            "terminal",
            "die_cut",
            "round",
            "cd_dvd",
            "oval",
            "wristband",
            "price_tag",
            "glasses_tag",
            "self_expiring",
            "folder_index",
        ];
        let valid_media_kinds = [
            "tape",
            "fabric",
            "flexible",
            "ribbon",
            "self_laminating",
            "tube",
            "flag",
            "die_cut",
            "die_cut_round",
            "cd_dvd",
            "die_cut_oval",
            "wristband",
            "price_tag",
            "glasses",
            "self_expiring",
            "folder",
        ];

        let mut counts = [0usize; 4];
        for item in items {
            let id = item["id"].as_str().unwrap();
            let origin = item["origin"].as_str().unwrap();
            let layout = item["layout"].as_str().unwrap();
            assert!(
                valid_layouts.contains(&layout),
                "unexpected layout {layout} for {id}"
            );
            let compat = item["compatibility"]
                .as_object()
                .unwrap_or_else(|| panic!("missing compatibility for {id}"));
            let kinds = compat["media_kinds"]
                .as_array()
                .unwrap_or_else(|| panic!("missing media_kinds for {id}"));
            assert!(!kinds.is_empty(), "empty media_kinds for {id}");
            for kind in kinds {
                let kind = kind.as_str().unwrap();
                assert!(
                    valid_media_kinds.contains(&kind),
                    "unexpected media_kind {kind} for {id}"
                );
            }
            if let Some(min_w) = compat.get("min_width_mm") {
                assert!(min_w.as_f64().is_some_and(|v| v > 0.0 && v <= 100.0));
            }
            if let Some(max_w) = compat.get("max_width_mm") {
                assert!(max_w.as_f64().is_some_and(|v| v > 0.0 && v <= 100.0));
            }
            let official = item["official"].as_object().unwrap();
            let has_brother = official.contains_key("brother");
            let has_epson = official.contains_key("epson");
            assert!(
                official.keys().all(|k| k == "brother" || k == "epson"),
                "unexpected official vendor key in {id}"
            );
            match origin {
                "both" => {
                    counts[0] += 1;
                    assert!(has_brother && has_epson, "{id} must have both vendors");
                }
                "brother" => {
                    counts[1] += 1;
                    assert!(has_brother && !has_epson, "{id} must have brother only");
                }
                "epson" => {
                    counts[2] += 1;
                    assert!(!has_brother && has_epson, "{id} must have epson only");
                }
                "platform" => {
                    counts[3] += 1;
                    assert!(!has_brother && !has_epson, "{id} must have no vendor");
                }
                other => panic!("unexpected origin {other} for {id}"),
            }
            for vendor in official.values() {
                let name = vendor["name"].as_str().unwrap();
                assert!(!name.trim().is_empty(), "empty official name in {id}");
                if let Some(name_en) = vendor.get("name_en") {
                    assert!(
                        !name_en.as_str().unwrap().trim().is_empty(),
                        "empty name_en in {id}"
                    );
                }
                let software = vendor["software"].as_array().unwrap();
                assert!(!software.is_empty(), "empty software list in {id}");
                for entry in software {
                    assert!(!entry["product"].as_str().unwrap().trim().is_empty());
                    assert!(!entry["name"].as_str().unwrap().trim().is_empty());
                }
            }
            if let Some(req) = item.get("requires") {
                assert!(!req.as_str().unwrap().trim().is_empty());
            }
        }
        assert_eq!(counts, [9, 9, 9, 3]);

        let by_id = |target: &str| {
            items
                .iter()
                .find(|item| item["id"] == target)
                .unwrap_or_else(|| panic!("missing {target}"))
        };
        assert_eq!(by_id("faceplate")["layout"], "panel");
        assert_eq!(by_id("block_66")["layout"], "panel");
        assert_eq!(by_id("vertical_text")["layout"], "standard");
        assert_eq!(by_id("import_horizontal")["layout"], "standard");
        assert_eq!(by_id("import_vertical")["layout"], "standard");
        assert_eq!(by_id("mix_length")["layout"], "standard");
        assert_eq!(by_id("ribbon_repeat")["layout"], "ribbon");
        assert_eq!(
            by_id("ribbon_repeat")["official"]["epson"]["name"],
            "重复文本打印"
        );
        assert_eq!(by_id("pvc_tube")["official"]["brother"]["name"], "PVC套管");
        assert_eq!(
            by_id("cable_flag")["official"]["brother"]["name"],
            "电缆标记"
        );
        assert_eq!(by_id("general")["official"]["epson"]["name"], "横写");
        assert_eq!(
            by_id("import_horizontal")["official"]["epson"]["name"],
            "拖曳（横写）"
        );
        assert_eq!(
            by_id("import_vertical")["official"]["epson"]["name"],
            "拖曳（竖写）"
        );
        assert!(by_id("diecut_flag")["requires"].as_str().is_some());
        assert_eq!(by_id("diecut_flag")["width_mm"], 44.87);
        assert_eq!(by_id("diecut_flag")["height_mm"], 17.92);
        assert_eq!(by_id("round_label")["category"], "异形");
        assert_eq!(by_id("folder_index")["layout"], "folder_index");
        assert_eq!(by_id("wristband")["width_mm"], 138.01);
        assert_eq!(by_id("wristband")["height_mm"], 21.42);
    }

    #[test]
    fn epson_status_does_not_invent_material_or_color_names() {
        let cap = json!({"model":"LW-Z5000","media_type":0,"media_type_name":"Normal","media_width_mm":12,
            "media_width_code":3,"tape_color":1,"ribbon_color":10,"is_big_roll":false,"status":0,"error":0,
            "raw_fields":{"TR":0,"TW":3,"TC":1,"RC":10}});
        let reported = media(&printer("epson_labelworks", cap));
        assert_eq!(reported["media_name"], "Normal");
        assert_eq!(reported["width_mm"], 12);
        assert_eq!(reported["tape_color_code"], 1);
        assert_eq!(reported["text_color_code"], 10);
        assert!(reported["tape_color_name"].is_null());
        assert!(reported["text_color_name"].is_null());
        assert_eq!(reported["hardware_calibrated"], false);
        let unknown = media(&printer(
            "epson_labelworks",
            json!({"media_type":254,"media_type_name":"Unknown","media_width_mm":null}),
        ));
        assert_eq!(unknown["recognized"], false);
        assert!(unknown["media_name"].is_null());
        assert!(unknown["width_mm"].is_null());
    }

    #[test]
    fn brother_web_width_never_becomes_raster_media_evidence() {
        let report = media(&printer(
            "brother_raster",
            json!({"source":"brother_web","width_mm":12,
            "media_type":null,"tape_color_code":null,"native_print_allowed":false}),
        ));
        assert_eq!(report["source"], "brother_web");
        assert_eq!(report["width_mm"], 12);
        assert!(report["media_type"].is_null());
        assert_eq!(report["native_print_allowed"], false);
        assert_eq!(report["last_seen"], 123);
    }

    #[test]
    fn special_shape_catalog_and_user_facing_errors_avoid_legacy_copy_and_jargon() {
        let items = catalog()["items"].as_array().unwrap().clone();
        let by_id = |id: &str| items.iter().find(|i| i["id"] == id).unwrap();

        for item in &items {
            let id = item["id"].as_str().unwrap();
            let desc = item["description"].as_str().unwrap();
            assert!(
                desc.chars().count() <= 15,
                "{id} description too long ({}): {desc}",
                desc.chars().count()
            );
            assert!(!desc.contains("mm"), "{id} description leaks mm: {desc}");
            if let Some(req) = item.get("requires").and_then(Value::as_str) {
                assert!(
                    req.chars().count() <= 20,
                    "{id} requires too long ({}): {req}",
                    req.chars().count()
                );
                assert!(!req.contains("mm"), "{id} requires leaks mm: {req}");
            }
        }

        let round = by_id("round_label");
        assert!(!round["description"].as_str().unwrap().contains("58"));

        let oval = by_id("oval_label");
        assert_eq!(oval["width_mm"], 37.96);
        assert_eq!(oval["height_mm"], 24.98);

        let glasses = by_id("glasses_tag");
        let g_desc = glasses["description"].as_str().unwrap();
        assert!(!g_desc.contains("中桥") && g_desc.contains("中折"));

        let exp = by_id("self_expiring");
        assert_eq!(exp["name"], "自失效标签");
        let e_desc = exp["description"].as_str().unwrap();
        assert!(!e_desc.contains("自过期") && !e_desc.contains("变色"));
        assert_eq!(exp["official"]["brother"]["name"], "自失效标签");

        let folder = by_id("folder_index");
        assert_eq!(folder["height_mm"], 15.24);
        assert_eq!(folder["compatibility"]["min_width_mm"], 18.0);
        assert!(!folder["description"].as_str().unwrap().contains("12"));

        // Corrupt / oversized PNG errors never leak raw English `image` crate strings.
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(10);
        limits.max_image_height = Some(10);
        let corrupt = crate::imaging::open_png_decoder(b"not a png", limits.clone())
            .err()
            .unwrap()
            .to_string();
        assert_eq!(corrupt, "PNG 图像无法读取");
        let mut big_png = Vec::new();
        image::DynamicImage::ImageLuma8(image::GrayImage::new(20, 20))
            .write_to(
                &mut std::io::Cursor::new(&mut big_png),
                image::ImageFormat::Png,
            )
            .unwrap();
        let oversized = crate::imaging::open_png_decoder(&big_png, limits)
            .err()
            .unwrap()
            .to_string();
        assert_eq!(oversized, "图像尺寸超出上限");

        // Margin range errors use mm and never leak dot counts.
        let m_err = crate::protocol::check_margin_dots(10, 35, 1500, 300)
            .unwrap_err()
            .to_string();
        assert!(m_err.contains("mm") && !m_err.contains("35") && !m_err.contains("1500"));
        assert!(m_err.chars().count() <= 20, "margin err too long: {m_err}");
    }
}
