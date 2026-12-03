use super::tests::printer;
use super::*;

#[test]
fn an_epson_look_reads_the_colours_the_official_software_reads() {
    let epson = |capabilities| printer("epson_labelworks", "LW-Z5000", Some(24), capabilities);
    // T8S 9: tape colour 9 (white), text colour bits 0 (black).
    let look = super::look(&epson(
        json!({"media_type":0,"media_width_mm":24,"media_width_code":5,
        "is_big_roll":false,"raw_fields":{"T8S":9}}),
    ));
    assert_eq!(
        look,
        json!({"kind":"tape","kind_name":"常规标签带","width_mm":24.0,
            "tape":{"code":9,"name":"白色","rgb":"#ffffff","finish":"plain"},
            "text":{"code":0,"name":"黑色","rgb":"#000000","finish":"plain"}})
    );
    let coloured = super::look(&epson(json!({"media_type":146,"media_width_mm":12,
        "is_big_roll":false,"raw_fields":{"T8S":0xA4}})));
    assert_eq!(coloured["kind"], "ribbon");
    assert_eq!(
        (
            coloured["tape"]["name"].as_str(),
            coloured["text"]["name"].as_str()
        ),
        (Some("红色"), Some("金色"))
    );
    // Bit 4 set: the byte does not hold the colours, except on 4 mm tape with its own table.
    let none = super::look(&epson(
        json!({"media_type":0,"media_width_mm":24,"is_big_roll":false,"raw_fields":{"T8S":0x19}}),
    ));
    assert!(none["tape"].is_null() && none["text"].is_null());
    let thin = super::look(&epson(
        json!({"media_type":0,"media_width_mm":4,"is_big_roll":false,"raw_fields":{"T8S":0xB8}}),
    ));
    assert_eq!(thin["tape"]["name"], "黄色");
    assert_eq!(thin["text"]["name"], "黑色");
    // A big roll states its colours as RGB; a 20-byte status has no colour byte.
    let roll = super::look(&epson(
        json!({"media_type":0,"media_width_mm":50,"is_big_roll":true,
        "raw_fields":{"T8S":9,"BTR":0xFFAA_0000_u32,"BRR":0x0000_0000_u32}}),
    ));
    assert_eq!(
        (roll["tape"]["rgb"].as_str(), roll["text"]["rgb"].as_str()),
        (Some("#ffaa00"), Some("#000000"))
    );
    let short = super::look(&printer(
        "epson_labelworks",
        "LW-1000P",
        Some(24),
        json!({"media_type":0,"media_width_mm":24,"is_big_roll":false,"raw_fields":{"TO":0}}),
    ));
    assert_eq!(
        short,
        json!({"kind":"tape","kind_name":"常规标签带","width_mm":24.0,"tape":null,"text":null})
    );
    // Models without colour sensing (F5) report no colours even when T8S is present as 0.
    for model in ["LW-C610", "LW-C630", "LW-Z730", "LW-C650"] {
        for width in [24u8, 4u8] {
            if width == 4 && model == "LW-C630" {
                continue;
            }
            let raw_cap = json!({
                "model": model, "media_type": 0, "media_width_mm": width,
                "is_big_roll": false, "raw_fields": {"T8S": 0}
            });
            assert_eq!(epson::colours(&raw_cap), (None, None), "{model} {width}mm");
            let shown_f5 = with_look(&printer("epson_labelworks", model, Some(width), raw_cap));
            assert!(shown_f5["supply"]["tape"].is_null(), "{model} {width}mm");
            assert!(shown_f5["supply"]["text"].is_null(), "{model} {width}mm");
            assert!(shown_f5["media_color"].is_null(), "{model} {width}mm");
        }
    }
    // The web client receives the look with the printer.
    let shown = with_look(&epson(
        json!({"media_type":0,"media_width_mm":24,"is_big_roll":false,"raw_fields":{"T8S":9}}),
    ));
    assert_eq!(shown["supply"]["tape"]["code"], 9);
    assert_eq!(shown["media_color"], json!({"tape":"white","text":"black"}));
    assert_eq!(shown["model"], "LW-Z5000");
}

#[test]
fn epson_t8s_zero_avoids_black_on_black_and_specialty_catalogue_matches_drivers() {
    // S-20: T8S = 0 (or black-on-black 0x60) on non-4 mm cartridges means unreported colour.
    for model in ["LW-Z5000", "LW-Z5010"] {
        for (media_type, width, t8s) in [
            (0u8, 24u8, 0x00u8),
            (16, 24, 0x00),
            (17, 24, 0x00),
            (116, 12, 0x00),
            (146, 12, 0x00),
            (150, 12, 0x00),
            (0, 24, 0x60),
        ] {
            let cap = json!({
                "model": model, "media_type": media_type, "media_width_mm": width,
                "is_big_roll": false, "raw_fields": { "T8S": t8s }
            });
            assert_eq!(
                epson::colour_codes(&cap),
                (None, None),
                "{model} {media_type}"
            );
            assert_eq!(epson::colours(&cap), (None, None), "{model} {media_type}");
            let shown = with_look(&printer("epson_labelworks", model, Some(width), cap));
            assert!(shown["supply"]["tape"].is_null() && shown["supply"]["text"].is_null());
            assert!(shown["media_color"].is_null());
        }
        // Genuine black-background tapes carry nonzero text colour bits and remain decoded.
        for (t8s, expected_text) in [(0xC0u8, "白色"), (0xA0, "金色"), (0x20, "灰色")] {
            let cap = json!({"model": model, "media_type": 0, "media_width_mm": 24,
                "is_big_roll": false, "raw_fields": { "T8S": t8s }});
            let (tape, text) = epson::colours(&cap);
            assert_eq!(tape.unwrap()["name"], "黑色", "T8S={t8s:#x}");
            assert_eq!(text.unwrap()["name"], expected_text, "T8S={t8s:#x}");
        }
        // 4 mm tape keeps its dedicated table (T8S=0 -> white/black); BTR=BRR=0 big roll -> None.
        let thin_zero = json!({"model": model, "media_type": 0, "media_width_mm": 4,
            "is_big_roll": false, "raw_fields": { "T8S": 0 }});
        assert_eq!(epson::colour_codes(&thin_zero), (Some(9), Some(0x00)));
        let zero_big = json!({"model": model, "media_type": 151, "media_width_mm": 50,
            "is_big_roll": true, "raw_fields": { "BTR": 0, "BRR": 0 }});
        assert_eq!(epson::colours(&zero_big), (None, None));
    }
    // S-17: TR=17 reports kind="folder", TR=82 "tube", TR=96 "die_cut_round".
    let folder = super::look(&printer(
        "epson_labelworks",
        "LW-Z5000",
        Some(24),
        json!({"media_type": 17, "media_width_mm": 24, "is_big_roll": false, "raw_fields": {"T8S": 0}}),
    ));
    assert_eq!(
        (folder["kind"].as_str(), folder["kind_name"].as_str()),
        (Some("folder"), Some("索引标签带"))
    );
    assert!(folder["tape"].is_null());
    assert_eq!(
        super::look(&printer(
            "epson_labelworks",
            "LW-Z900",
            Some(36),
            json!({"media_type": 96, "media_width_mm": 36, "is_big_roll": false, "raw_fields": {}})
        ))["kind"],
        "die_cut_round"
    );
    assert_eq!(
        super::look(&printer(
            "epson_labelworks",
            "Pro100",
            Some(50),
            json!({"media_type": 82, "media_width_mm": 50, "is_big_roll": false, "raw_fields": {}})
        ))["kind"],
        "tube"
    );

    let cat = super::catalogue();
    let media = cat["manufacturers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["adapter"] == "epson_labelworks")
        .unwrap()["media"]
        .as_array()
        .unwrap();
    let find_m = |name: &str| media.iter().find(|m| m["name"] == name).expect(name);
    let models_of = |name: &str| -> Vec<&str> {
        find_m(name)["models"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect()
    };
    assert_eq!(models_of("18mm(3/4\")（文件夹）").len(), 28);
    assert!(models_of("18mm(3/4\")（文件夹）").contains(&"LW-C410"));
    assert_eq!(models_of("24mm(1\")（文件夹）").len(), 27);
    assert_eq!(models_of("36mm(1-1/2\")（文件夹）").len(), 10);
    assert_eq!(models_of("24mm(1\")（线缆）").len(), 27);
    assert_eq!(models_of("36mm(1-1/2\")（线缆）").len(), 10);
    assert_eq!(models_of("Ø3mm（热缩管）").len(), 28);
    assert_eq!(models_of("Ø6mm（热缩管）").len(), 27);
    assert_eq!(models_of("Ø14mm（热缩管）").len(), 24);
    assert!(!models_of("Ø14mm（热缩管）").contains(&"LW-900P"));
    assert_eq!(models_of("Ø21mm（热缩管）").len(), 7);
    assert_eq!(find_m("圆形模切 25.4x25.4mm")["kind"], "die_cut_round");
    for name in [
        "圆形模切 25.4x25.4mm",
        "椭圆模切 25.4x38.1mm",
        "矩形模切 25.4x38.1mm",
    ] {
        assert_eq!(models_of(name), vec!["LW-Z900", "LW-PX900"]);
    }
    for name in [
        "24mm(1\")（热缩管）",
        "50mm(2\")（热缩管）",
        "预裁切标签 90x45mm",
        "模切标签 96x150mm",
        "模切标签 96x75mm",
        "模切标签 96x50mm",
        "模切标签 62x75mm",
        "模切标签 25x50mm",
    ] {
        assert_eq!(models_of(name), vec!["Pro100", "PEARLabel 400iXL"]);
    }
}

#[test]
fn epson_special_media_catalogue_exposes_native_models_and_specs_for_all_kinds() {
    let cat = super::catalogue();
    let epson = cat["manufacturers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["adapter"] == "epson_labelworks")
        .unwrap();
    let media = epson["media"].as_array().unwrap();
    let find_m = |name: &str| media.iter().find(|m| m["name"] == name).expect(name);

    // Every Epson catalogue entry must resolve native_models matching its declared models list.
    for entry in media {
        let name = entry["name"].as_str().unwrap();
        assert_eq!(
            entry["native_models"], entry["models"],
            "{name}: native_models mismatch"
        );
        let native_specs = entry["native_specs"].as_object().unwrap();
        assert_eq!(
            native_specs.len(),
            entry["models"].as_array().unwrap().len(),
            "{name}: native_specs count mismatch"
        );
    }

    // Folder (TR=17)
    let folder24 = find_m("24mm(1\")（文件夹）");
    assert_eq!(folder24["media_type"], 17);
    assert_eq!(folder24["native_specs"]["LW-Z5000"]["width_code"], 24);
    assert_eq!(
        folder24["native_specs"]["LW-Z5000"]["printable_height_points"],
        240
    );

    // Self-laminating (TR=16)
    let sl36 = find_m("36mm(1-1/2\")（线缆）");
    assert_eq!(sl36["media_type"], 16);
    assert_eq!(
        sl36["native_specs"]["LW-Z900"]["printable_height_points"],
        384
    );

    // Heat-shrink tubes: standard (TR=113..=118) and Pro100 (TR=82)
    assert_eq!(find_m("Ø3mm（热缩管）")["media_type"], 113);
    assert_eq!(
        find_m("Ø3mm（热缩管）")["native_specs"]["LW-Z5000"]["width_code"],
        6
    );
    assert_eq!(find_m("Ø14mm（热缩管）")["media_type"], 117);
    assert!(
        find_m("Ø14mm（热缩管）")["native_specs"]
            .get("LW-900P")
            .is_none()
    );
    assert_eq!(find_m("Ø21mm（热缩管）")["media_type"], 118);
    assert_eq!(find_m("50mm(2\")（热缩管）")["media_type"], 82);
    assert_eq!(
        find_m("50mm(2\")（热缩管）")["native_specs"]["Pro100"]["printable_height_points"],
        472
    );

    // Z900 36 mm die-cut (TR=96..=98): printable canvas fits inside nominal die-cut bounds.
    let z9_round = find_m("圆形模切 25.4x25.4mm");
    assert_eq!(z9_round["media_type"], 96);
    assert_eq!(
        z9_round["native_specs"]["LW-Z900"]["printable_height_points"],
        354
    );
    assert_eq!(z9_round["native_specs"]["LW-Z900"]["min_length_dots"], 354);
    assert_eq!(z9_round["native_specs"]["LW-Z900"]["max_length_dots"], 354);
    let z9_oval = find_m("椭圆模切 25.4x38.1mm");
    assert_eq!(z9_oval["media_type"], 97);
    assert_eq!(
        z9_oval["native_specs"]["LW-Z900"]["printable_height_points"],
        354
    );
    assert_eq!(z9_oval["native_specs"]["LW-Z900"]["min_length_dots"], 538);
    assert_eq!(z9_oval["native_specs"]["LW-Z900"]["max_length_dots"], 538);

    // Pro100 pre-cut (TR=0) and die-cut 1..5 (TR=84..=88)
    let pro_pre = find_m("预裁切标签 90x45mm");
    assert_eq!(pro_pre["media_type"], 0);
    assert_eq!(
        pro_pre["native_specs"]["Pro100"]["printable_height_points"],
        968
    );
    assert_eq!(pro_pre["native_specs"]["Pro100"]["max_length_dots"], 413);
    let pro_dc5 = find_m("模切标签 25x50mm");
    assert_eq!(pro_dc5["media_type"], 88);
    assert_eq!(
        pro_dc5["native_specs"]["Pro100"]["printable_height_points"],
        200
    );
    assert_eq!(pro_dc5["native_specs"]["Pro100"]["max_length_dots"], 472);

    // LW-Z5000 / LW-Z5010 big-roll die-cut (TR=151, BTK=100..=105)
    let br100 = find_m("模切线缆 12.7x19.1mm");
    assert_eq!(br100["kind"], "self_laminating");
    assert_eq!(br100["media_type"], 151);
    assert_eq!(
        br100["native_specs"]["LW-Z5000"]["printable_height_points"],
        52
    );
    assert_eq!(br100["native_specs"]["LW-Z5000"]["max_length_dots"], 128);
    let br105 = find_m("模切热缩管 Ø6.4x35mm");
    assert_eq!(br105["kind"], "tube");
    assert_eq!(br105["media_type"], 151);
    assert_eq!(
        br105["native_specs"]["LW-Z5010"]["printable_height_points"],
        407
    );
    assert_eq!(br105["native_specs"]["LW-Z5010"]["max_length_dots"], 112);

    // Oval TR=97 is subdivided to die_cut_oval in catalogue, kinds, and device look.
    let z9_oval = find_m("椭圆模切 25.4x38.1mm");
    assert_eq!(z9_oval["kind"], "die_cut_oval");
    assert_eq!(z9_oval["media_type"], 97);
    let oval_look = super::look(&printer(
        "epson_labelworks",
        "LW-Z900",
        Some(36),
        json!({"media_type": 97, "media_width_mm": 36, "is_big_roll": false, "raw_fields": {}}),
    ));
    assert_eq!(oval_look["kind"], "die_cut_oval");

    // Big-roll TR=151 device look resolves BTK=100..=103 to self_laminating and 104..=105 to tube.
    for (btk, expected_kind) in [
        (100u16, "self_laminating"),
        (103, "self_laminating"),
        (104, "tube"),
        (105, "tube"),
    ] {
        let br_look = super::look(&printer(
            "epson_labelworks",
            "LW-Z5000",
            Some(50),
            json!({
                "media_type": 151,
                "media_width_mm": 50,
                "is_big_roll": true,
                "raw_fields": {"BTK": btk, "BTR": 0, "BRR": 0}
            }),
        ));
        assert_eq!(br_look["kind"], expected_kind, "BTK={btk}");
    }
}

#[test]
fn ql_and_ql2_special_shape_names_and_center_hole_match_across_catalogue_and_device_look() {
    let cat = super::catalogue();
    let makers = cat["manufacturers"].as_array().unwrap();
    let ql = makers
        .iter()
        .find(|m| m["adapter"] == "brother_ql")
        .unwrap();
    let ql_media = ql["media"].as_array().unwrap();
    let find_ql = |code: &str| ql_media.iter().find(|m| m["code"] == code).unwrap();

    // QL1 round labels drop redundant "模切标签 " prefix; ordinary rect keeps it.
    assert_eq!(find_ql("12dia")["name"], "12 mm 圆形");
    assert_eq!(find_ql("24dia")["name"], "24 mm 圆形");
    assert_eq!(find_ql("58dia")["name"], "58 mm 圆形");
    assert_eq!(find_ql("29x90")["name"], "模切标签 29×90 mm");
    assert_eq!(find_ql("62")["name"], "连续卷 62 mm");

    // Center hole comes from the single profile source on both catalogue and device look.
    assert_eq!(find_ql("58dia")["center_hole_no_print_mm"], json!(22.0));
    assert!(find_ql("24dia")["center_hole_no_print_mm"].is_null());
    assert!(find_ql("29x90")["center_hole_no_print_mm"].is_null());

    // QL1 status decode + device look match catalogue names and center hole.
    let mut raw_ql = [0u8; 32];
    raw_ql[0] = 0x80;
    raw_ql[1] = 0x20;
    raw_ql[2] = b'B';
    raw_ql[3] = crate::protocol::brother_ql::QL_SERIES_CODE;
    raw_ql[4] = 0x41; // QL-820NWB
    raw_ql[5] = 0x30;
    raw_ql[10] = 58;
    raw_ql[11] = 0x4B;
    raw_ql[17] = 58;
    let ql_st = crate::protocol::brother_ql::parse_status(&raw_ql).unwrap();
    let ql_loaded = crate::protocol::brother_ql::decode_loaded_media(&ql_st);
    assert_eq!(ql_loaded.display_name, "58 mm 圆形");
    let ql_p = printer(
        "brother_ql",
        "QL-820NWB",
        Some(62),
        json!({
            "loaded_media": {
                "kind": "die_cut",
                "shape": "round",
                "matched_code": "58dia",
                "display_name": "58 mm 圆形",
                "width_mm": 58.3,
                "length_mm": 58.3,
                "center_hole_no_print_mm": 22.0
            }
        }),
    );
    let ql_look = super::look(&ql_p);
    assert_eq!(ql_look["kind"], "die_cut_round");
    assert_eq!(ql_look["kind_name"], "58 mm 圆形");
    assert_eq!(ql_look["center_hole_no_print_mm"], json!(22.0));
    assert_eq!(
        crate::label_types::media(&ql_p)["center_hole_no_print_mm"],
        json!(22.0)
    );

    // QL2 round & specialty shapes drop "模切标签 " prefix; ordinary rect keeps it.
    let ql2 = makers
        .iter()
        .find(|m| m["adapter"] == "brother_ql2")
        .unwrap();
    let ql2_media = ql2["media"].as_array().unwrap();
    let find_ql2 = |code: &str| ql2_media.iter().find(|m| m["code"] == code).unwrap();
    for (code, expected) in [
        ("12dia", "12 mm 圆形"),
        ("24dia", "24 mm 圆形"),
        ("30x18glasses", "30×18 mm 眼镜标签"),
        ("35x21glasses", "35×21 mm 眼镜标签"),
        ("57x26pricetag", "57×26 mm 价签（对折 13 mm）"),
        ("25x254wristband", "25.4×254 mm 腕带"),
        ("47x71selfexpiring", "47×71 mm 自失效标签"),
        ("29x90", "模切标签 29×90 mm"),
        ("62", "连续卷 62 mm"),
    ] {
        assert_eq!(find_ql2(code)["name"], expected, "QL2 code={code}");
    }
}

#[test]
fn all_families_expose_consistent_margin_and_cross_bounds_in_catalogue_and_capabilities() {
    let cat = super::catalogue();
    let makers = cat["manufacturers"].as_array().unwrap();
    let maker_of = |adapter: &str| {
        makers
            .iter()
            .find(|m| m["adapter"] == adapter)
            .expect(adapter)["media"]
            .as_array()
            .unwrap()
    };

    // Epson: no hardware feed margin, exact tape_width_mm and cross_min_margin_mm per media.
    let epson_media = maker_of("epson_labelworks");
    let epson_12 = epson_media
        .iter()
        .find(|m| m["kind"] == "tape" && m["width_mm"] == 12.0)
        .unwrap();
    let epson_12_z5 = &epson_12["native_specs"]["LW-Z5000"];
    assert_eq!(epson_12_z5["device_margin_supported"], json!(false));
    assert_eq!(epson_12_z5["max_margin_dots"], json!(0));
    assert_eq!(epson_12_z5["tape_width_mm"], json!(12.0));
    assert!((epson_12_z5["cross_min_margin_mm"].as_f64().unwrap() - 0.92).abs() < 0.02);

    let epson_tube3 = epson_media
        .iter()
        .find(|m| m["name"] == "Ø3mm（热缩管）")
        .unwrap();
    let epson_tube3_z5 = &epson_tube3["native_specs"]["LW-Z5000"];
    assert_eq!(epson_tube3_z5["device_margin_supported"], json!(false));
    assert_eq!(epson_tube3_z5["tape_width_mm"], json!(6.0));
    let expected_tube3_cross =
        (6.0 - epson_tube3_z5["printable_height_points"].as_f64().unwrap() * 25.4 / 300.0) / 2.0;
    assert!(
        (epson_tube3_z5["cross_min_margin_mm"].as_f64().unwrap() - expected_tube3_cross).abs()
            < 1e-6
    );
    assert!(epson_tube3_z5["cross_min_margin_mm"].as_f64().unwrap() > 0.0);

    let epson_sl_dc = epson_media
        .iter()
        .find(|m| m["name"] == "模切线缆 12.7x19.1mm")
        .unwrap();
    assert_eq!(
        epson_sl_dc["native_specs"]["LW-Z5000"]["cross_min_margin_mm"],
        json!(0.0)
    );

    // Brother PT: continuous tape exposes max_margin_dots & cross_min_margin_mm; FLe exposes continuous bounds too.
    let pt_media = maker_of("brother_raster");
    let pt_12 = pt_media
        .iter()
        .find(|m| m["kind"] == "tape" && m["width_mm"] == 12.0)
        .unwrap();
    let pt_12_p950 = &pt_12["native_specs"]["PT-P950NW"];
    assert_eq!(pt_12_p950["device_margin_supported"], json!(true));
    assert_eq!(pt_12_p950["margin_dots"], json!(14));
    assert_eq!(pt_12_p950["max_margin_dots"], json!(1800));
    assert!((pt_12_p950["cross_min_margin_mm"].as_f64().unwrap() - 0.708).abs() < 0.02);

    let pt_fle = pt_media.iter().find(|m| m["kind"] == "flag").unwrap();
    let pt_fle_p950 = &pt_fle["native_specs"]["PT-P950NW"];
    assert_eq!(pt_fle_p950["device_margin_supported"], json!(true));
    assert_eq!(pt_fle_p950["margin_dots"], json!(70));
    assert_eq!(pt_fle_p950["max_margin_dots"], json!(70));
    assert_eq!(pt_fle_p950["continuous_min_margin_dots"], json!(14));
    assert_eq!(pt_fle_p950["continuous_max_margin_dots"], json!(1800));

    // Brother PT capabilities when FLe flag is loaded must also include continuous_min / continuous_max.
    let pt_fle_printer = printer(
        "brother_raster",
        "PT-P950NW",
        Some(21),
        json!({"media_type": 0x13, "media_width_mm": 21, "media_length_mm": 45}),
    );
    let pt_fle_caps = crate::print_profiles::capabilities(&pt_fle_printer).unwrap();
    let pt_fle_margin = &pt_fle_caps["fields"]["margin_mm"];
    assert_eq!(pt_fle_margin["supported"], json!(false));
    assert!(pt_fle_margin["continuous_min"].as_f64().unwrap() > 0.9);
    assert!(pt_fle_margin["continuous_max"].as_f64().unwrap() > 100.0);

    // Brother QL: continuous & die-cut expose width_offset_dots, cross_min_margin_mm, max_margin_dots, and true fixed margin.
    let ql_media = maker_of("brother_ql");
    let ql_62 = ql_media.iter().find(|m| m["code"] == "62").unwrap();
    let ql_62_820 = &ql_62["native_specs"]["QL-820NWB"];
    assert_eq!(ql_62_820["device_margin_supported"], json!(true));
    assert_eq!(ql_62_820["margin_dots"], json!(35));
    assert_eq!(ql_62_820["max_margin_dots"], json!(1500));
    assert!(ql_62_820["width_offset_dots"].as_u64().is_some());
    assert!(ql_62_820["cross_min_margin_mm"].as_f64().unwrap() > 1.0);

    // Legacy QL-580N 12dia has non-zero fixed margin_dots (35 dots).
    let ql_12dia = ql_media.iter().find(|m| m["code"] == "12dia").unwrap();
    assert_eq!(
        ql_12dia["native_specs"]["QL-580N"]["margin_dots"],
        json!(35)
    );
    assert_eq!(
        ql_12dia["native_specs"]["QL-580N"]["max_margin_dots"],
        json!(35)
    );
    assert_eq!(
        ql_12dia["native_specs"]["QL-820NWB"]["margin_dots"],
        json!(0)
    );

    // Brother QL2: exposes width_offset_dots, cross_min_margin_mm, and max_margin_dots.
    let ql2_media = maker_of("brother_ql2");
    let ql2_62 = ql2_media.iter().find(|m| m["code"] == "62").unwrap();
    let ql2_62_spec = &ql2_62["native_specs"]["QL-2150NWB"];
    assert_eq!(ql2_62_spec["device_margin_supported"], json!(true));
    assert!(ql2_62_spec["max_margin_dots"].as_u64().unwrap() >= 1500);
    assert!(ql2_62_spec["width_offset_dots"].as_u64().is_some());
    assert!(ql2_62_spec["cross_min_margin_mm"].as_f64().unwrap() > 1.0);

    // Brother TD/RJ: continuous exposes max_margin_dots and cross_min_margin_mm; die-cut has max_margin_dots = 0.
    let tdrj_media = maker_of("brother_tdrj");
    let tdrj_cont = tdrj_media
        .iter()
        .find(|m| m["kind"] == "tape" && m["code"] != "custom")
        .unwrap();
    let tdrj_cont_spec = tdrj_cont["native_specs"]
        .as_object()
        .unwrap()
        .values()
        .next()
        .unwrap();
    assert_eq!(tdrj_cont_spec["device_margin_supported"], json!(true));
    assert!(tdrj_cont_spec["max_margin_dots"].as_u64().unwrap() >= 1000);
    assert!(tdrj_cont_spec["cross_min_margin_mm"].as_f64().unwrap() >= 0.0);

    let tdrj_dc = tdrj_media.iter().find(|m| m["kind"] == "die_cut").unwrap();
    let tdrj_dc_spec = tdrj_dc["native_specs"]
        .as_object()
        .unwrap()
        .values()
        .next()
        .unwrap();
    assert_eq!(tdrj_dc_spec["max_margin_dots"], json!(0));
    assert!(tdrj_dc_spec["continuous_max_margin_dots"].as_u64().unwrap() >= 1000);
}
