use super::*;
use std::collections::HashSet;

#[test]
fn every_combination_and_medium_refers_to_listed_colours_and_models() {
    let tape: HashSet<u8> = brother::TAPE.iter().map(|c| c.code).collect();
    let text: HashSet<u8> = brother::TEXT.iter().map(|c| c.code).collect();
    assert_eq!(tape.len(), brother::TAPE.len());
    assert_eq!(text.len(), brother::TEXT.len());
    let mut ids = HashSet::new();
    for c in brother::COMBINATIONS {
        assert!(tape.contains(&c.tape) && text.contains(&c.text), "{}", c.id);
        assert!(ids.insert(c.id), "{}", c.id);
    }
    for (adapter, table) in [
        ("brother_raster", brother::MEDIA),
        ("epson_labelworks", epson::MEDIA),
    ] {
        for medium in table {
            assert!(!medium.models.is_empty(), "{}", medium.name);
            for name in medium.models {
                assert!(models::find(adapter, name).is_some(), "{name}");
            }
        }
    }
    // Every registered width of a model matches a medium of the catalogue.
    for model in models::all() {
        if let Some(ql) = model.brother_ql() {
            for width in model.widths {
                assert!(
                    crate::protocol::brother_ql::find_continuous(ql, *width).is_ok(),
                    "{} {width} mm",
                    model.name
                );
            }
            continue;
        }
        if let Some(ql2) = model.brother_ql2() {
            for width in model.widths {
                assert!(
                    crate::protocol::brother_ql2::find_continuous(ql2, *width).is_ok(),
                    "{} {width} mm",
                    model.name
                );
            }
            continue;
        }
        if model.brother_fbpl().is_some() {
            continue;
        }
        if let Some(tdrj) = model.brother_tdrj() {
            assert!(
                !crate::protocol::brother_tdrj::papers_for_model(tdrj).is_empty(),
                "{}",
                model.name
            );
            continue;
        }
        if model.brother_vc500w().is_some() {
            for width in model.widths {
                assert!(
                    crate::protocol::brother_vc500w::find_roll_by_width_mm(*width).is_some(),
                    "{} {width} mm",
                    model.name
                );
            }
            continue;
        }
        let table = if model.adapter == "brother_raster" {
            brother::MEDIA
        } else {
            epson::MEDIA
        };
        for width in model.widths {
            let target = models::width_mm(model.adapter, *width);
            let is_pvc = model.adapter == "brother_raster"
                && crate::protocol::brother::options::pvc_tube_size(*width).is_some();
            assert!(
                table.iter().any(|medium| {
                    let kind_ok = if is_pvc {
                        medium.kind == "pvc_tube"
                    } else {
                        matches!(medium.kind, "tape" | "tube" | "flag")
                    };
                    kind_ok
                        && (f64::from(medium.width_mm) - target).abs() < 0.01
                        && medium.models.contains(&model.name)
                }),
                "{} {width} mm",
                model.name
            );
        }
    }
    // Every colour has a name: the reference's where it documents the code, else the editor's.
    for colour in brother::TAPE {
        assert!(
            reference::tape_color_name(colour.code).is_some() || colour.name.is_some(),
            "{}",
            colour.code
        );
    }
    // Every colour code of the command reference is drawable.
    for code in 0..=255 {
        if reference::tape_color_name(code).is_some() {
            assert!(tape.contains(&code), "{code:#x}");
        }
        if reference::text_color_name(code).is_some() {
            assert!(text.contains(&code), "{code:#x}");
        }
    }
}

#[test]
fn the_catalogue_names_what_each_model_prints_natively() {
    let catalogue = catalogue();
    let brother = &catalogue["manufacturers"][0];
    let colour = |list: &str, code: u64| {
        brother[list]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["code"] == code)
            .unwrap()
            .clone()
    };
    assert_eq!(
        colour("tape_colors", 1),
        json!({"code":1,"name":"白色","rgb":"#ffffff","finish":"plain"})
    );
    assert_eq!(colour("tape_colors", 0x41)["finish"], "fluorescent");
    assert_eq!(colour("tape_colors", 84)["name"], "酒红（缎带）");
    assert_eq!(colour("text_colors", 10)["rgb"], "#f2b706");
    let medium = |name: &str| {
        brother["media"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["name"] == name)
            .unwrap()
            .clone()
    };
    let wide = medium("36 mm");
    assert!(
        !wide["models"]
            .as_array()
            .unwrap()
            .contains(&json!("PT-P750W"))
    );
    assert!(
        wide["native_models"]
            .as_array()
            .unwrap()
            .contains(&json!("PT-P950NW"))
    );
    // The 3.5 mm tape is printed by every model; the tube 2:1 where its status width is documented.
    assert_eq!(
        medium("3.5 mm")["native_models"],
        medium("3.5 mm")["models"]
    );
    let list = |s: &str| json!(s.split_whitespace().collect::<Vec<_>>());
    assert_eq!(
        medium("HS 5.8 mm")["native_models"],
        list(
            "PT-P950NW PT-P900W PT-P900 PT-D800W PT-E800W PT-E850TKW PT-E800T PT-E800TK \
             PT-P750W PT-E550W PT-P710BT PT-P715eBT PT-E310BT PT-E510 PT-E560BT PT-P750Wc \
             PT-D410 PT-D460BT PT-D610BT PT-D450 PT-D600 PT-H500 PT-E500 PT-P700"
        )
    );
    for name in ["HS 5.2 mm", "HS 9.0 mm", "HS 11.2 mm"] {
        assert_eq!(
            medium(name)["native_models"],
            list(
                "PT-P950NW PT-P900W PT-P900 PT-D800W PT-E800W PT-E850TKW PT-E800T PT-E800TK \
                 PT-P750W PT-E550W PT-E310BT PT-E510 PT-E560BT PT-P750Wc PT-E500 PT-P700"
            ),
            "{name}"
        );
    }
    assert_eq!(
        medium("HS 21.0 mm")["native_models"],
        list(
            "PT-P950NW PT-P900W PT-P900 PT-D800W PT-E800W PT-E850TKW PT-E800T PT-E800TK \
             PT-P750W PT-E550W PT-E510 PT-E560BT PT-P750Wc PT-E500 PT-P700"
        )
    );
    assert_eq!(
        medium("HS 31.0 mm")["native_models"],
        json!([
            "PT-P950NW",
            "PT-P900W",
            "PT-P900",
            "PT-D800W",
            "PT-E800W",
            "PT-E850TKW",
            "PT-E800T",
            "PT-E800TK"
        ])
    );
    assert_eq!(
        medium("FL 21 mm x 45 mm")["native_models"],
        json!([
            "PT-P950NW",
            "PT-P900W",
            "PT-P900",
            "PT-D800W",
            "PT-E800W",
            "PT-E850TKW",
            "PT-E800T",
            "PT-E800TK",
            "PT-E920BT"
        ])
    );
    let combo_ids: HashSet<&str> = brother["combinations"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["id"].as_str())
        .collect();
    for expected_id in [
        "FlagBlackOnWhite",
        "FlagBlackOnYellow",
        "FlagBlackOnGreen",
        "SelfLamBlackOnWhite",
        "SelfLamBlackOnYellow",
    ] {
        assert!(combo_ids.contains(expected_id), "missing {expected_id}");
    }
    // Self-laminating 24/36 mm and all seven PVC tube diameters are natively supported on their models.
    assert_eq!(
        medium("SL 24 mm")["native_models"],
        medium("SL 24 mm")["models"]
    );
    assert_eq!(
        medium("SL 36 mm")["native_models"],
        medium("SL 36 mm")["models"]
    );
    assert_eq!(
        medium("PVC Dia 2.5 mm")["models"],
        json!(["PT-E850TKW", "PT-E800T", "PT-E800TK"])
    );
    for name in [
        "PVC Dia 2.5 mm",
        "PVC Dia 3.0 mm",
        "PVC Dia 3.5 mm",
        "PVC Dia 4.0 mm",
        "PVC Dia 5.0 mm",
        "PVC Dia 6.0 mm",
        "PVC Dia 6.5 mm",
    ] {
        assert_eq!(
            medium(name)["native_models"],
            json!(["PT-E850TKW", "PT-E800T", "PT-E800TK"]),
            "{name}"
        );
    }
    assert!(
        medium("SL 24 mm")["models"]
            .as_array()
            .unwrap()
            .contains(&json!("PT-E550W"))
    );
    let epson = &catalogue["manufacturers"][1];
    assert_eq!(epson["manufacturer"], "Epson");
    assert_eq!(epson["tape_colors"].as_array().unwrap().len(), 15);
    let medium = |name: &str| {
        epson["media"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["name"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(
        medium("50mm(2\")")["native_models"],
        json!(["LW-Z5000", "LW-Z5010", "Pro100", "PEARLabel 400iXL"])
    );
    assert_eq!(
        medium("100mm(4\")")["native_models"],
        json!(["Pro100", "PEARLabel 400iXL"])
    );
    assert!(
        !medium("4mm(1/6\")")["models"]
            .as_array()
            .unwrap()
            .contains(&json!("LW-1000P"))
    );
    assert_eq!(
        medium("24mm(1\")（线缆）")["native_models"],
        medium("24mm(1\")（线缆）")["models"]
    );
    assert_eq!(
        medium("模切线缆 12.7x19.1mm")["length_mm"]
            .as_f64()
            .unwrap() as f32,
        19.1
    );
}

pub(super) fn printer(
    adapter: &str,
    model: &str,
    width: Option<u8>,
    capabilities: Value,
) -> Printer {
    serde_json::from_value(
        json!({"id":"fixture","name":"Fixture","manufacturer":"Fixture",
        "model":model,"location":"","adapter":adapter,"endpoint":"tcp://127.0.0.1:9100",
        "web_url":null,"media_width_mm":width,"enabled":true,"capabilities":capabilities,
        "status":"ready","last_seen":1,"last_error":null,"created_at":1}),
    )
    .unwrap()
}

#[test]
fn a_brother_look_follows_the_status_block_and_never_invents_a_colour() {
    let brother = |capabilities| printer("brother_raster", "PT-P950NW", Some(24), capabilities);
    let look = super::look(&brother(
        json!({"media_type":1,"media_width_mm":12,"media_length_mm":0,
        "tape_color":1,"text_color":8}),
    ));
    assert_eq!(
        look,
        json!({"kind":"tape","kind_name":"覆膜带","width_mm":12.0,
            "tape":{"code":1,"name":"白色","rgb":"#ffffff","finish":"plain"},
            "text":{"code":8,"name":"黑色","rgb":"#000000","finish":"plain"}})
    );
    // Width code 4 is the 3.5 mm tape; a heat-shrink tube has its own physical widths.
    let narrow = super::look(&brother(
        json!({"media_type":1,"media_width_mm":4,"tape_color":3,"text_color":1}),
    ));
    assert_eq!(narrow["width_mm"], 3.5);
    assert_eq!(narrow["tape"]["finish"], "clear");
    let tube = super::look(&brother(
        json!({"media_type":0x11,"media_width_mm":12,"tape_color":0x70,"text_color":8}),
    ));
    assert_eq!(
        (tube["kind"].as_str(), tube["width_mm"].as_f64()),
        (Some("tube"), Some(11.7))
    );
    let satin = super::look(&brother(
        json!({"media_type":0x15,"media_width_mm":24,"tape_color":84,"text_color":10}),
    ));
    assert_eq!(
        (satin["kind"].as_str(), satin["tape"]["name"].as_str()),
        (Some("ribbon"), Some("酒红（缎带）"))
    );
    let sl = super::look(&brother(
        json!({"media_type":0x16,"media_width_mm":24,"media_length_mm":0,"tape_color":0x80,"text_color":8}),
    ));
    assert_eq!(
        (
            sl["kind"].as_str(),
            sl["kind_name"].as_str(),
            sl["width_mm"].as_f64(),
            sl["tape"]["name"].as_str(),
        ),
        (
            Some("self_laminating"),
            Some("自覆膜带"),
            Some(24.0),
            Some("白色（自覆膜）"),
        )
    );
    let pvc = super::look(&brother(
        json!({"media_type":0x12,"media_width_mm":35,"media_length_mm":0,"tape_color":0x70,"text_color":8}),
    ));
    assert_eq!(
        (
            pvc["kind"].as_str(),
            pvc["kind_name"].as_str(),
            pvc["width_mm"].as_f64(),
        ),
        (Some("pvc_tube"), Some("PVC 套管"), Some(3.5))
    );
    // The status web page reports the width alone; an unknown code stays unknown.
    let web = super::look(&brother(json!({"source":"brother_web","width_mm":18.0})));
    assert_eq!(
        web,
        json!({"kind":"tape","kind_name":null,"width_mm":18.0,"tape":null,"text":null})
    );
    let unknown = super::look(&brother(
        json!({"media_type":1,"media_width_mm":12,"tape_color":200,"text_color":8}),
    ));
    assert!(unknown["tape"].is_null() && unknown["text"]["code"] == 8);
    // Before the first status the configured width is drawn, without colours.
    let fresh = super::look(&brother(json!({})));
    assert_eq!(
        fresh,
        json!({"kind":"tape","kind_name":null,"width_mm":24.0,"tape":null,"text":null})
    );
    assert!(super::look(&printer("ipp", "Office", None, json!({}))).is_null());
    assert!(super::look(&printer("brother_raster", "PT-P950NW", None, json!({}))).is_null());
}

#[test]
fn catalogue_media_carries_media_type_and_per_model_native_specs() {
    let cat = super::catalogue();
    let makers = cat["manufacturers"].as_array().unwrap();
    let brother = makers
        .iter()
        .find(|m| m["adapter"] == "brother_raster")
        .unwrap();
    let brother_media = brother["media"].as_array().unwrap();
    let find_b = |name: &str| {
        brother_media
            .iter()
            .find(|m| m["name"] == name)
            .expect(name)
    };
    assert_eq!(
        find_b("3.5 mm")["native_specs"]["PT-P950NW"]["width_code"],
        4
    );
    assert_eq!(
        find_b("12 mm")["native_specs"]["PT-P950NW"]["printable_height_points"],
        150
    );
    assert_eq!(
        find_b("36 mm")["native_specs"]["PT-P950NW"]["printable_height_points"],
        454
    );
    assert!(find_b("36 mm")["native_specs"].get("PT-P750W").is_none());
    assert_eq!(find_b("HS 5.8 mm")["media_type"], 17);
    assert_eq!(
        find_b("HS 5.8 mm")["native_specs"]["PT-P950NW"]["printable_height_points"],
        56
    );
    assert_eq!(find_b("HS 11.2 mm")["media_type"], 23);
    assert_eq!(
        find_b("HS 11.2 mm")["native_specs"]["PT-P950NW"]["printable_height_points"],
        100
    );
    assert_eq!(find_b("FL 21 mm x 45 mm")["media_type"], 19);
    assert_eq!(
        find_b("FL 21 mm x 45 mm")["native_specs"]["PT-P950NW"]["min_length_dots"],
        496
    );
    assert_eq!(
        find_b("FL 21 mm x 45 mm")["native_specs"]["PT-P950NW"]["max_length_dots"],
        496
    );
    assert_eq!(find_b("SL 24 mm")["media_type"], 0x16);
    assert_eq!(
        find_b("SL 24 mm")["native_specs"]["PT-P950NW"]["printable_height_points"],
        320
    );
    assert_eq!(
        find_b("SL 24 mm")["native_specs"]["PT-E550W"]["printable_height_points"],
        128
    );
    assert_eq!(
        find_b("SL 24 mm")["native_specs"]["PT-E720BT"]["printable_height_points"],
        128
    );
    assert_eq!(find_b("SL 36 mm")["media_type"], 0x16);
    assert_eq!(
        find_b("SL 36 mm")["native_specs"]["PT-P950NW"]["printable_height_points"],
        454
    );
    assert!(find_b("SL 36 mm")["native_specs"].get("PT-E550W").is_none());
    for (name, code, pins) in [
        ("PVC Dia 2.5 mm", 25, 30),
        ("PVC Dia 3.0 mm", 30, 42),
        ("PVC Dia 3.5 mm", 35, 48),
        ("PVC Dia 4.0 mm", 40, 56),
        ("PVC Dia 5.0 mm", 50, 68),
        ("PVC Dia 6.0 mm", 60, 78),
        ("PVC Dia 6.5 mm", 65, 86),
    ] {
        let entry = find_b(name);
        assert_eq!(entry["media_type"], 0x12, "{name}");
        for model in ["PT-E850TKW", "PT-E800T", "PT-E800TK"] {
            let spec = &entry["native_specs"][model];
            assert_eq!(spec["width_code"], code, "{name} {model}");
            assert_eq!(spec["printable_height_points"], pins, "{name} {model}");
            assert_eq!(spec["min_length_dots"], 86, "{name} {model}");
            assert_eq!(spec["max_length_dots"], 1361, "{name} {model}");
            assert_eq!(spec["margin_dots"], 28, "{name} {model}");
        }
        assert!(entry["native_specs"].get("PT-D800W").is_none(), "{name}");
    }

    let epson = makers
        .iter()
        .find(|m| m["adapter"] == "epson_labelworks")
        .unwrap();
    let epson_media = epson["media"].as_array().unwrap();
    let find_e = |name: &str| epson_media.iter().find(|m| m["name"] == name).expect(name);
    assert_eq!(find_e("24mm(1\")")["media_type"], 0);
    assert_eq!(
        find_e("24mm(1\")")["native_specs"]["LW-Z5000"]["printable_height_points"],
        240
    );
    assert_eq!(
        find_e("50mm(2\")")["native_specs"]["LW-Z5000"]["printable_height_points"],
        566
    );
    assert!(
        find_e("50mm(2\")")["native_specs"]
            .get("LW-1000P")
            .is_none()
    );
    assert_eq!(find_e("24mm(1\")（线缆）")["media_type"], 16);

    let vc500w = makers
        .iter()
        .find(|m| m["adapter"] == "brother_vc500w")
        .expect("brother_vc500w catalogue section");
    let vc_media = vc500w["media"].as_array().unwrap();
    assert_eq!(vc_media.len(), 5);
    for (part, width) in [
        ("CZ-1001", 9.0),
        ("CZ-1002", 12.0),
        ("CZ-1003", 19.0),
        ("CZ-1004", 25.4),
        ("CZ-1005", 50.0),
    ] {
        let item = vc_media
            .iter()
            .find(|m| m["code"] == part)
            .unwrap_or_else(|| panic!("missing {part}"));
        assert_eq!(item["kind"], "tape");
        assert_eq!(item["width_mm"], width);
        assert_eq!(item["native_models"], json!(["VC-500W"]));
    }

    let fbpl = makers
        .iter()
        .find(|m| m["adapter"] == "brother_fbpl")
        .expect("brother_fbpl catalogue section");
    let fbpl_media = fbpl["media"].as_array().unwrap();
    let fbpl_by_type = |code: u64| {
        fbpl_media
            .iter()
            .find(|m| m["media_type"] == code)
            .expect("fbpl media_type")
    };
    assert_eq!(fbpl_by_type(1)["shape"], "continuous");
    assert_eq!(fbpl_by_type(2)["shape"], "rectangular");
    assert_eq!(fbpl_by_type(3)["shape"], "rectangular");
    let rfid = fbpl_by_type(4);
    assert_eq!(rfid["shape"], "rectangular");
    assert_eq!(rfid["rfid"], true);
    assert_eq!(rfid["min_pitch_mm"], 15.875);
    assert_eq!(
        rfid["models"],
        json!(["TD-4650TNWBR", "TD-4750TNWBR", "TJ-4021TNR", "TJ-4121TNR"])
    );
}

#[test]
fn ql2_catalogue_and_look_use_exact_specs_and_chip_colors() {
    let cat = super::catalogue();
    let makers = cat["manufacturers"].as_array().unwrap();
    let ql2 = makers
        .iter()
        .find(|m| m["adapter"] == "brother_ql2")
        .expect("brother_ql2 in supplies catalogue");
    let media = ql2["media"].as_array().unwrap();
    let find_q = |code: &str| media.iter().find(|m| m["code"] == code).expect(code);

    assert_eq!(
        find_q("62")["native_specs"]["QL-2150NWB"]["printable_height_points"],
        697
    );
    assert_eq!(
        find_q("62")["native_specs"]["QL-4150NWB"]["printable_height_points"],
        696
    );
    assert_eq!(
        find_q("29x90")["native_specs"]["QL-2150NWB"]["printable_height_points"],
        307
    );
    assert_eq!(
        find_q("29x90")["native_specs"]["QL-2150NWB"]["min_length_dots"],
        993
    );
    assert_eq!(
        find_q("29x90")["native_specs"]["QL-2150NWB"]["margin_dots"],
        0
    );
    assert_eq!(
        find_q("103.6")["native_specs"]["QL-4150NWB"]["printable_height_points"],
        1200
    );
    assert!(find_q("103.6")["native_specs"].get("QL-2150NWB").is_none());
    assert!(find_q("54")["native_specs"].get("QL-2010").is_none());

    let p_mono = printer(
        "brother_ql2",
        "QL-4150NWB",
        Some(104),
        json!({
            "remaining_percent": 72.5,
            "loaded_media": {
                "kind": "continuous",
                "shape": "continuous",
                "display_name": "连续卷 103.6 mm",
                "matched_code": "103.6",
                "width_mm": 103.6,
                "two_color_detected": false
            },
            "media_chip": {
                "display_name": "103.6 mm 连续卷",
                "total_length_mm": 30480,
                "background_color_rgb": [255, 255, 0],
                "text_color_1_rgb": [0, 0, 0]
            }
        }),
    );
    let look_mono = super::look(&p_mono);
    assert_eq!(look_mono["width_mm"], 103.6);
    assert_eq!(look_mono["tape"]["name"], "黄色");
    assert_eq!(look_mono["tape"]["rgb"], "#ffff00");
    assert_eq!(look_mono["text"]["name"], "黑色");
    assert_eq!(look_mono["remaining_percent"], 72.5);
    assert_eq!(look_mono["total_length_mm"], 30480);

    let p_two = printer(
        "brother_ql2",
        "QL-2150NWB",
        Some(62),
        json!({
            "loaded_media": {
                "kind": "continuous",
                "shape": "continuous",
                "display_name": "连续卷 62 mm（黑红卷）",
                "matched_code": "62",
                "width_mm": 62.0,
                "two_color_detected": true
            }
        }),
    );
    let look_two = super::look(&p_two);
    assert_eq!(look_two["two_color_detected"], true);
    assert_eq!(look_two["text"]["name"], "黑 / 红");
}

#[test]
fn catalogue_and_paper_display_names_omit_forbidden_series_and_part_abbreviations() {
    const FORBIDDEN: &[&str] = &[
        "FBPL",
        "TD/RJ",
        "TD / RJ",
        "CZ-",
        "DK-2251",
        "DK-2205",
        "RD ",
        "Normal",
        "Stencil",
        "Premium",
        "Flexible ID",
    ];
    let assert_clean = |ctx: &str, text: &str| {
        for bad in FORBIDDEN {
            assert!(
                !text.contains(bad),
                "{ctx} contains forbidden display term {bad:?}: {text:?}"
            );
        }
    };

    let cat = super::catalogue();
    for maker in cat["manufacturers"].as_array().unwrap() {
        let adapter = maker["adapter"].as_str().unwrap_or("?");
        if let Some(name) = maker["manufacturer"].as_str() {
            assert_clean(&format!("{adapter}.manufacturer"), name);
        }
        if let Some(src) = maker["source"].as_str() {
            assert_clean(&format!("{adapter}.source"), src);
        }
        for field in ["kinds", "tape_colors", "text_colors", "media"] {
            if let Some(items) = maker[field].as_array() {
                for item in items {
                    if let Some(name) = item["name"].as_str() {
                        assert_clean(&format!("{adapter}.{field}.name"), name);
                    }
                }
            }
        }
        if let Some(combos) = maker["combinations"].as_array() {
            for combo in combos {
                if let Some(label) = combo["label"].as_str() {
                    assert_clean(&format!("{adapter}.combinations.label"), label);
                }
            }
        }
    }

    for roll in &crate::protocol::brother_vc500w::ROLLS {
        let dn = roll.display_name();
        assert_clean("vc500w.roll.display_name", &dn);
        assert_eq!(dn, format!("{} mm 彩色连续卷", roll.nominal_width_mm));
        assert!(roll.part_number.starts_with("CZ-"));
    }

    let vc_printer = printer(
        "brother_vc500w",
        "VC-500W",
        Some(50),
        json!({
            "loaded_roll": {
                "present": true,
                "nominal_width_mm": 50,
                "part_number": "CZ-1005",
                "cassette_type": "2",
                "display_name": "50 mm 彩色连续卷",
                "remain_inches": 12.0,
                "low_media_warning": false
            }
        }),
    );
    let vc_look = super::look(&vc_printer);
    assert_eq!(vc_look["kind_name"], "彩色连续卷");
    assert_eq!(vc_look["width_mm"], 50.0);
    assert_eq!(vc_look["text"]["name"], "彩色");
    assert_clean(
        "vc500w.look.kind_name",
        vc_look["kind_name"].as_str().unwrap(),
    );

    for model in crate::protocol::brother_tdrj::all_models() {
        for paper in crate::protocol::brother_tdrj::papers_for_model(model) {
            assert_clean(&format!("tdrj.{}.name_mm", model.short_name), paper.name_mm);
            assert_clean(
                &format!("tdrj.{}.name_inch", model.short_name),
                paper.name_inch,
            );
            assert!(
                paper.name_mm.is_ascii() && paper.name_inch.is_ascii(),
                "TD/RJ wire MediaInfoBlock requires ASCII paper names: {:?} / {:?}",
                paper.name_mm,
                paper.name_inch
            );
        }
    }
}
