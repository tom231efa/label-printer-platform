use super::*;

#[test]
fn a_device_is_recognised_by_the_name_it_reports() {
    assert_eq!(identify("Brother PT-P950NW").unwrap().name, "PT-P950NW");
    assert_eq!(identify("Brother PT-P950").unwrap().name, "PT-P950NW");
    assert_eq!(identify("Brother PT-P910BT").unwrap().name, "PT-P910BT");
    assert_eq!(identify("Brother PT-P710BT").unwrap().name, "PT-P710BT");
    assert_eq!(identify("Brother PT-E310BT").unwrap().name, "PT-E310BT");
    assert_eq!(identify("Brother PT-H500").unwrap().name, "PT-H500");
    assert_eq!(identify("EPSON LW-Z5000").unwrap().name, "LW-Z5000");
    assert_eq!(identify(" lw-z5000 ").unwrap().name, "LW-Z5000");
    assert!(identify("Brother PT-P950NWX").is_none());
    assert!(identify("Brother").is_none());
    assert!(identify("打印机").is_none());
    // Newly opened official PT models are identified as Proof::Official.
    for opened in [
        "PT-E920BT",
        "PT-P715eBT",
        "PT-E720BT",
        "PT-P750Wc",
        "PT-D410",
        "PT-D460BT",
        "PT-D610BT",
        "PT-D450",
        "PT-D600",
        "PT-P300BT",
        "PT-P320BT",
        "PT-N25BT",
        "PT-9800PCN",
    ] {
        let entry = identify(&format!("Brother {opened}")).expect(opened);
        assert_eq!((entry.name, entry.proof), (opened, Proof::Official));
        assert!(listed(&format!("Brother {opened}")).is_none(), "{opened}");
    }
    // All in-scope models are native; unshipped PT-N30BT / PT-N31BT stubs are removed from LISTED.
    assert!(LISTED.is_empty());
    for nonexistent in ["PT-N30BT", "PT-N31BT"] {
        assert!(
            identify(&format!("Brother {nonexistent}")).is_none(),
            "{nonexistent}"
        );
        assert!(
            listed(&format!("Brother {nonexistent}")).is_none(),
            "{nonexistent}"
        );
    }

    // Promoted & newly added QL, TD/RJ, PT, and FBPL models are native.
    for (name, adapter) in [
        ("QL-580N", ADAPTER_BROTHER_QL),
        ("QL-700", ADAPTER_BROTHER_QL),
        ("QL-710W", ADAPTER_BROTHER_QL),
        ("QL-720NW", ADAPTER_BROTHER_QL),
        ("QL-1060N", ADAPTER_BROTHER_QL),
        ("RJ-3050", ADAPTER_BROTHER_TDRJ),
        ("RJ-3050Ai", ADAPTER_BROTHER_TDRJ),
        ("RJ-4030", ADAPTER_BROTHER_TDRJ),
        ("RJ-4030Ai", ADAPTER_BROTHER_TDRJ),
        ("RJ-4040", ADAPTER_BROTHER_TDRJ),
        ("TD-4000", ADAPTER_BROTHER_TDRJ),
        ("TD-4100N", ADAPTER_BROTHER_TDRJ),
        ("PT-P300BTz", ADAPTER_BROTHER_RASTER),
        ("TJ-6421TN", ADAPTER_BROTHER_FBPL),
        ("TJ-6521TN", ADAPTER_BROTHER_FBPL),
    ] {
        let hit = identify(&format!("Brother {name}")).expect(name);
        assert_eq!((hit.name, hit.adapter), (name, adapter));
        assert!(listed(&format!("Brother {name}")).is_none(), "{name}");
    }
    // Confirmed P-touch `c` and Epson `PX` regional aliases resolve to canonical models.
    for (alias, canonical) in [
        ("Brother PT-P900c", "PT-P900"),
        ("Brother PT-P900Wc", "PT-P900W"),
        ("Brother PT-P950NWc", "PT-P950NW"),
        ("EPSON LW-Z5000PX", "LW-Z5000"),
        ("EPSON LW-Z5010PX", "LW-Z5010"),
        ("EPSON LW-C410PX", "LW-C410"),
        ("EPSON LW-C610PX", "LW-C610"),
        ("EPSON LW-K740PX", "LW-K740"),
        ("EPSON LW-Z730PX", "LW-Z730"),
    ] {
        assert_eq!(identify(alias).expect(alias).name, canonical);
        assert!(listed(alias).is_none(), "{alias}");
    }

    // Promoted QL, FBPL, and TD/RJ models (plus confirmed aliases) are native.
    assert_eq!(identify("Brother QL-820NWB").unwrap().name, "QL-820NWB");
    assert_eq!(identify("Brother QL-820NWBc").unwrap().name, "QL-820NWB");
    assert_eq!(identify("Brother QL-1110NWBc").unwrap().name, "QL-1110NWB");
    assert_eq!(identify("Brother TD-4420TN").unwrap().name, "TD-4420TN");
    assert_eq!(identify("RJ-2055WB").unwrap().name, "RJ-2055WB");
    assert_eq!(identify("Brother TD-2120N").unwrap().name, "TD-2120N");
    assert_eq!(identify("Brother TD-2020A").unwrap().name, "TD-2020");
    assert_eq!(identify("Brother TD-4420DNFC").unwrap().name, "TD-4420DN");
    assert_eq!(
        identify("Brother TD-4550DNWBFC").unwrap().name,
        "TD-4550DNWB"
    );
    assert_eq!(
        identify("Brother TD-2350D (300 dpi)").unwrap().name,
        "TD-2350D (300 dpi)"
    );
    assert_eq!(identify("Brother RJ-4250WB").unwrap().name, "RJ-4250WB");
    assert_eq!(identify("Brother RJ-3230B").unwrap().name, "RJ-3230B");
    assert!(listed("Brother QL-820NWB").is_none());
    assert!(listed("Brother PT-P950NW").is_none());
    assert!(listed("Brother TD-4550DNWB").is_none());
    assert!(listed("Brother RJ-4250WB").is_none());
    for name in ["LW-Z5010", "LW-1000P", "OK1000P", "LW-PX800"] {
        let listed = identify(&format!("EPSON {name}")).unwrap();
        assert_eq!((listed.name, listed.proof), (name, Proof::Official));
    }
    // K-Sun aliases match by display name and IEEE-1284 model string.
    assert_eq!(identify("PEARLabel 360").unwrap().name, "PEARLabel 360");
    assert_eq!(
        identify("K-SUN PEARLabel 270").unwrap().name,
        "PEARLabel 270"
    );
    assert_eq!(identify("2020LSTB").unwrap().name, "2020LSTB");
    assert_eq!(identify("K-SUN LABELShop(R) GR").unwrap().name, "2020LSTB");
    assert_eq!(
        identify("PEARLabel 400iXL").unwrap().name,
        "PEARLabel 400iXL"
    );
    // Non-label A4 document printers (PJ series) are permanently excluded from both native and listed tables.
    for excluded in ["PJ-673", "PJ-773", "PJ-883"] {
        assert!(
            identify(&format!("Brother {excluded}")).is_none(),
            "{excluded}"
        );
        assert!(
            listed(&format!("Brother {excluded}")).is_none(),
            "{excluded}"
        );
    }
    // Legacy ESC/P2 hybrid OK500P is intentionally excluded from the model table.
    assert!(identify("EPSON OK500P").is_none());
    assert!(find("epson_labelworks", "OK500P").is_none());
}

#[test]
fn a_status_block_names_one_model_and_no_model_is_both_native_and_listed() {
    let mut codes: Vec<(u8, u8)> = all()
        .iter()
        .filter_map(|model| match &model.profile {
            Profile::Brother(b) => Some((b.series_code, b.model_code)),
            Profile::BrotherQl(ql) => Some((ql.series_code, ql.model_code)),
            Profile::BrotherQl2(ql2) => Some((ql2.series_code, ql2.model_code)),
            Profile::BrotherFbpl(spec) => {
                Some((spec.identifiers.series_code, spec.identifiers.model_code))
            }
            Profile::BrotherTdRj(spec) => Some((spec.series_code, spec.model_code)),
            Profile::Epson(_) | Profile::BrotherVc500w(_) => None,
        })
        .collect();
    let count = codes.len();
    codes.sort_unstable();
    codes.dedup();
    assert_eq!(
        codes.len(),
        count,
        "two Brother models share a (series_code, model_code)"
    );
    for group in LISTED {
        for name in group.names {
            assert!(
                all().iter().all(|model| model.name != *name),
                "{name} is native and listed"
            );
        }
    }
    for model in all() {
        if let Some(brother) = model.brother() {
            // Every configurable width belongs to at least one supported medium of the series.
            for width in model.widths {
                assert!(
                    brother.series.supports_width(*width),
                    "{} width {width}",
                    model.name
                );
            }
            if model.has_network() {
                assert_eq!(model.port, 9100, "{}", model.name);
                assert!(
                    brother.agent_identifiers.snmp_status_oid.is_some(),
                    "{}",
                    model.name
                );
            } else {
                assert_eq!(model.port, 0, "{}", model.name);
                assert!(
                    brother.connections.usb
                        || brother.connections.bluetooth_classic
                        || brother.connections.ble,
                    "{}",
                    model.name
                );
            }
        }
    }
    // Special-medium-only widths on PT-P900 are never accepted as ordinary continuous tape.
    for width in [5, 11, 21, 31] {
        assert!(brother::P900.tape(width).is_err(), "width {width}");
    }
}

#[test]
fn tdrj_catalog_registers_all_61_models_and_four_families() {
    let tdrj: Vec<&Model> = all()
        .iter()
        .filter(|m| m.adapter == ADAPTER_BROTHER_TDRJ)
        .collect();
    assert_eq!(tdrj.len(), 61);
    let networked = tdrj.iter().filter(|m| m.has_network()).count();
    let local_only = tdrj.iter().filter(|m| !m.has_network()).count();
    assert_eq!((networked, local_only), (44, 17));
    for m in &tdrj {
        assert_eq!(m.proof, Proof::Official, "{}", m.name);
        let spec = m.brother_tdrj().unwrap();
        assert_eq!(
            brother_by_status_codes(spec.series_code, spec.model_code)
                .unwrap()
                .name,
            m.name
        );
        if m.has_network() {
            assert_eq!(m.port, 9100, "{}", m.name);
        } else {
            assert_eq!(m.port, 0, "{}", m.name);
        }
    }
    let tbl = table();
    let rows = tbl.as_array().unwrap();
    let find_row = |name: &str| rows.iter().find(|r| r["model"] == name).unwrap();
    assert_eq!(find_row("TD-2120N")["protocol_family"], "td-g-2000");
    assert_eq!(find_row("TD-2120N")["requires_local_agent"], false);
    assert_eq!(find_row("TD-2020")["requires_local_agent"], true);
    assert_eq!(find_row("TD-4550DNWB")["protocol_family"], "td-g-modern");
    assert_eq!(find_row("TD-4550DNWB")["aliases"], json!(["TD-4550DNWBFC"]));
    assert_eq!(find_row("RJ-4250WB")["protocol_family"], "rj-g");
    assert_eq!(find_row("RJ-4230B")["requires_local_agent"], true);
    assert_eq!(find_row("RJ-3230B")["requires_local_agent"], false);
    assert_eq!(find_row("RJ-3230B")["note"], "需配合以太网底座使用");
    assert_eq!(
        find_row("TD-2130N")["tdrj_hardware"]["supports_media_synthesis"],
        true
    );
    assert_eq!(
        find_row("TD-2120N")["tdrj_hardware"]["supports_media_synthesis"],
        true
    );
}

#[test]
fn epson_entries_follow_the_sdk_model_table() {
    let epson = |name| find("epson_labelworks", name).unwrap().epson().unwrap();
    let all_epson: Vec<&Model> = all()
        .iter()
        .filter(|model| model.epson().is_some())
        .collect();
    assert_eq!(all_epson.len(), 30);
    for model in &all_epson {
        let profile = model.epson().unwrap();
        let listed: Vec<u8> = profile.printable_dots.iter().map(|(w, _)| *w).collect();
        assert_eq!(listed, model.widths, "{}", model.name);
        let level_4 = profile.family == EpsonFamily::L4_78b;
        assert_eq!(profile.middle_speed, level_4, "{}", model.name);
        assert_eq!(profile.continuous_half_cut, level_4, "{}", model.name);
        assert_eq!(profile.extended_status, level_4, "{}", model.name);
        assert_eq!(profile.half_cut_error_detection, level_4, "{}", model.name);
        assert_eq!(profile.drop_stop, level_4, "{}", model.name);
        assert_eq!(
            profile.device_setting_half_cut_depth, level_4,
            "{}",
            model.name
        );
        assert_eq!(profile.device_setting_power_off, level_4, "{}", model.name);
        if model.name == "LW-Z5000" {
            assert_eq!(model.proof, Proof::Device);
        } else {
            assert_eq!(model.proof, Proof::Official, "{}", model.name);
        }
        if model.has_network() {
            assert_eq!(model.port, 9100, "{}", model.name);
            assert!(
                profile.agent_identifiers.mdns_service.is_some(),
                "{}",
                model.name
            );
        } else {
            assert_eq!(model.port, 0, "{}", model.name);
            assert!(
                profile.connections.usb
                    || profile.connections.bluetooth_classic
                    || profile.connections.ble,
                "{}",
                model.name
            );
        }
    }
    // Special print-head overrides, status layouts, and width limits.
    assert_eq!(epson("LW-C410").printable_height(18), Some(96));
    assert_eq!(epson("LW-C410").printable_height(24), None);
    assert_eq!(
        epson("LW-C410").status_layout,
        EpsonStatusLayout::AsciiBdcSt
    );
    assert_eq!(epson("LW-C410").status_length, 64);
    assert_eq!(epson("LW-Z900").family, EpsonFamily::Usb20bZ900);
    assert_eq!(epson("LW-Z900").raster_vh, [0x0a, 0x0a]);
    assert_eq!(epson("LW-PX900").family, EpsonFamily::Usb20bZ900);
    assert_eq!(epson("LW-PX900").raster_vh, [0x0a, 0x0a]);
    // Epson USB models accept both official driver PIDs (0x0705 and 0x0704); K-Sun uses its single PID.
    for model in &all_epson {
        if let Some(usb) = model.epson().unwrap().agent_identifiers.usb {
            if model.manufacturer == "Epson" {
                assert_eq!(usb.vid, 0x04B8, "{}", model.name);
                assert_eq!(usb.pid, 0x0705, "{}", model.name);
                assert_eq!(usb.pids, &[0x0705, 0x0704], "{}", model.name);
                assert!(usb.matches_vid_pid(0x04B8, 0x0705), "{}", model.name);
                assert!(usb.matches_vid_pid(0x04B8, 0x0704), "{}", model.name);
                assert!(!usb.matches_vid_pid(0x04B8, 0x0706), "{}", model.name);
            } else {
                assert_eq!(usb.vid, 0x144D, "{}", model.name);
                assert_eq!(usb.pids, &[usb.pid], "{}", model.name);
                assert!(usb.matches_vid_pid(0x144D, usb.pid), "{}", model.name);
                assert!(!usb.matches_vid_pid(0x04B8, 0x0704), "{}", model.name);
            }
        }
    }
    assert_eq!(epson("LW-C610").printable_height(24), Some(256));
    assert_eq!(epson("LW-C650").printable_height(24), Some(256));
    assert_eq!(epson("LW-C650").printable_height(36), None);
    assert_eq!(epson("LW-C630").printable_height(4), None);
    assert_eq!(epson("LW-600P").printable_height(4), None);
    assert_eq!(epson("LW-PX400").printable_height(4), Some(22));
    assert_eq!(epson("PEARLabel 270").resolution_dpi, 270);
    assert_eq!(epson("PEARLabel 270").printable_height(24), Some(192));
    for wide_model in ["Pro100", "PEARLabel 400iXL"] {
        let p = epson(wide_model);
        assert_eq!(p.resolution_dpi, 300, "{wide_model}");
        assert_eq!(p.printable_height(24), Some(188), "{wide_model}");
        assert_eq!(p.printable_height(50), Some(496), "{wide_model}");
        assert_eq!(p.printable_height(100), Some(1088), "{wide_model}");
        assert_eq!(p.printable_height(12), None, "{wide_model}");
    }
    let (z5000, z5010) = (epson("LW-Z5000"), epson("LW-Z5010"));
    assert_eq!(
        (
            z5010.resolution_dpi,
            z5010.status_length,
            z5010.command_level
        ),
        (
            z5000.resolution_dpi,
            z5000.status_length,
            z5000.command_level
        )
    );
    assert_eq!(z5010.printable_dots, z5000.printable_dots);
    for name in ["LW-1000P", "OK1000P", "LW-PX800"] {
        let profile = epson(name);
        assert_eq!(
            (
                profile.resolution_dpi,
                profile.status_length,
                profile.command_level
            ),
            (360, 20, 3)
        );
        for (width, dots) in [
            (6, 72),
            (9, 108),
            (12, 144),
            (18, 216),
            (24, 288),
            (36, 384),
        ] {
            assert_eq!(profile.printable_height(width), Some(dots), "{name}");
        }
        assert_eq!(profile.printable_height(50), None);
    }
    assert_eq!(epson("LW-1000P").printable_height(4), None);
    assert_eq!(epson("OK1000P").printable_height(4), Some(44));
    assert_eq!(epson("LW-PX800").printable_height(4), Some(44));
    let table = table();
    let row = |name| {
        table
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["model"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(row("LW-Z5010")["resolution_dpi"], 300);
    assert_eq!(row("LW-Z5010")["requires_local_agent"], false);
    assert_eq!(row("LW-Z5010")["port"], 9100);
    assert_eq!(row("LW-1000P")["resolution_dpi"], 360);
    assert_eq!(row("LW-1000P")["widths"], json!([6, 9, 12, 18, 24, 36]));
    assert_eq!(
        row("LW-1000P")["widths_mm"],
        json!([6.0, 9.0, 12.0, 18.0, 24.0, 36.0])
    );
    assert_eq!(row("LW-Z900")["requires_local_agent"], true);
    assert!(row("LW-Z900")["port"].is_null());
    assert_eq!(row("LW-Z900")["note"], "需通过代理接入");
    assert_eq!(row("LW-C650")["widths"], json!([4, 6, 9, 12, 18, 24]));
    assert_eq!(
        row("LW-C650")["agent_identifiers"]["ble"]["name_filter"],
        "LW-C650"
    );
    assert_eq!(row("LW-C650")["agent_identifiers"]["ble"]["speed_type"], 1);
    assert_eq!(row("LW-Z5000")["copies_max"], 1000);
    assert_eq!(
        row("LW-Z5000")["device_settings"],
        json!({
            "half_cut_depth": true,
            "power_off": true,
            "half_cut_depth_guide": epson::LW_Z5000_SERIES_HALF_CUT_DEPTH,
            "half_cut_test_print": true,
        })
    );
    assert_eq!(
        row("LW-Z5010")["device_settings"],
        json!({
            "half_cut_depth": true,
            "power_off": true,
            "half_cut_depth_guide": epson::LW_Z5000_SERIES_HALF_CUT_DEPTH,
            "half_cut_test_print": true,
        })
    );
    assert_eq!(row("LW-1000P")["copies_max"], 1000);
    assert!(row("LW-1000P")["device_settings"].is_null());
    assert!(row("OK1000P")["device_settings"].is_null());
    assert!(row("LW-PX800")["device_settings"].is_null());
    assert!(row("PT-P950NW")["device_settings"].is_null());
    assert_eq!(row("PT-P950NW")["resolution_dpi"], 360);
    assert_eq!(row("PT-P950NW")["protocol_family"], "pt-G-core");
    assert_eq!(row("PT-P950NW")["requires_local_agent"], false);
    assert_eq!(row("PT-P950NW")["port"], 9100);
    assert_eq!(
        row("PT-P950NW")["widths"],
        json!([4, 5, 6, 9, 11, 12, 18, 21, 24, 31, 36])
    );
    assert_eq!(
        row("PT-P950NW")["widths_mm"],
        json!([3.5, 5.2, 6.0, 9.0, 11.2, 12.0, 18.0, 21.0, 24.0, 31.0, 36.0])
    );
    assert_eq!(
        row("PT-P950NW")["width_labels"],
        json!([
            null,
            "5.2（热缩管 3:1）",
            null,
            null,
            "11.2（热缩管 3:1）",
            null,
            null,
            "21（FLe / 热缩管 3:1）",
            null,
            "31（热缩管 3:1）",
            null
        ])
    );
    assert_eq!(row("PT-P950NW")["copies_max"], 1000);
    assert_eq!(row("PT-P900")["requires_local_agent"], true);
    assert!(row("PT-P900")["port"].is_null());
    assert_eq!(row("PT-P900")["protocol_family"], "pt-G-core");
    assert_eq!(row("PT-P910BT")["protocol_family"], "pt-G-p910bt");
    assert_eq!(row("PT-E920BT")["protocol_family"], "pt-G-p910bt");
    assert_eq!(row("PT-P710BT")["protocol_family"], "pt-G-p710bt");
    assert_eq!(row("PT-P715eBT")["protocol_family"], "pt-G-p710bt");
    assert_eq!(row("PT-E720BT")["protocol_family"], "pt-G-p710bt");
    assert_eq!(row("PT-E310BT")["protocol_family"], "pt-G-e3e5");
    assert_eq!(row("PT-P750Wc")["protocol_family"], "pt-G-e3e5");
    assert_eq!(row("PT-P750Wc")["requires_local_agent"], false);
    assert_eq!(row("PT-P750Wc")["port"], 9100);
    assert_eq!(row("PT-D410")["protocol_family"], "pt-G-d410");
    assert_eq!(row("PT-D460BT")["protocol_family"], "pt-G-d410");
    assert_eq!(row("PT-D610BT")["protocol_family"], "pt-G-d410");
    assert_eq!(row("PT-D450")["protocol_family"], "pt-G-d450");
    assert_eq!(row("PT-D600")["protocol_family"], "pt-G-d450");
    assert_eq!(row("PT-P300BT")["protocol_family"], "pt-bt-cube");
    assert_eq!(row("PT-P320BT")["protocol_family"], "pt-bt-cube");
    assert_eq!(row("PT-N25BT")["protocol_family"], "pt-bt-cube");
    assert_eq!(row("PT-N25BT")["widths"], json!([12]));
    assert_eq!(row("PT-H500")["protocol_family"], "pt-g-h500");
    assert_eq!(
        row("PT-D800W")["widths"],
        json!([4, 5, 6, 9, 11, 12, 18, 21, 24, 31, 36])
    );
    let pvc_expected_widths = json!([
        4, 5, 6, 9, 11, 12, 18, 21, 24, 31, 36, 25, 30, 35, 40, 50, 60, 65
    ]);
    let pvc_expected_widths_mm = json!([
        3.5, 5.2, 6.0, 9.0, 11.2, 12.0, 18.0, 21.0, 24.0, 31.0, 36.0, 2.5, 3.0, 3.5, 4.0, 5.0, 6.0,
        6.5
    ]);
    let pvc_expected_labels = json!([
        null,
        "5.2（热缩管 3:1）",
        null,
        null,
        "11.2（热缩管 3:1）",
        null,
        null,
        "21（FLe / 热缩管 3:1）",
        null,
        "31（热缩管 3:1）",
        null,
        "2.5（PVC 套管）",
        "3（PVC 套管）",
        "3.5（PVC 套管）",
        "4（PVC 套管）",
        "5（PVC 套管）",
        "6（PVC 套管）",
        "6.5（PVC 套管）"
    ]);
    for name in ["PT-E800T", "PT-E800TK", "PT-E850TKW"] {
        assert_eq!(row(name)["widths"], pvc_expected_widths, "{name}");
        assert_eq!(row(name)["widths_mm"], pvc_expected_widths_mm, "{name}");
        assert_eq!(row(name)["width_labels"], pvc_expected_labels, "{name}");
    }
    // Non-PVC Brother models must never expose PVC diameter codes (25..=65).
    for model in all().iter().filter(|m| m.adapter == ADAPTER_BROTHER_RASTER) {
        let is_pvc_model = matches!(model.name, "PT-E800T" | "PT-E800TK" | "PT-E850TKW");
        for code in [25_u8, 30, 35, 40, 50, 60, 65] {
            assert_eq!(
                model.widths.contains(&code),
                is_pvc_model,
                "{} code {code}",
                model.name
            );
        }
    }
    assert_eq!(
        row("PT-P700")["widths"],
        json!([4, 5, 6, 9, 11, 12, 18, 21, 24])
    );
    assert_eq!(brother_series("PT-P700"), Some(&brother::E500));
    assert!(brother::H500.tubes_for(0x11).is_some());
    assert!(brother::H500.tubes_for(0x17).is_none());
    assert_eq!(brother_series("PT-E850TKW"), Some(&brother::E800T));
    assert_eq!(brother_series("PT-D800W"), Some(&brother::D800));
    assert_eq!(brother_series("PT-E800W"), Some(&brother::D800));
    let e720_series = brother_series("PT-E720BT").expect("PT-E720BT series");
    assert_ne!(e720_series, &brother::P710BT);
    assert!(e720_series.tubes.is_empty());
    assert!(brother::P710BT.tubes_for(0x11).is_some());
    assert_eq!(row("PT-D800W")["copies_max"], 1000);
    assert_eq!(row("PT-P750W")["protocol_family"], "pt-G-e550");
    assert_eq!(row("PT-P750W")["resolution_dpi"], 180);
    assert_eq!(
        row("PT-P750W")["widths"],
        json!([4, 5, 6, 9, 11, 12, 18, 21, 24])
    );
    assert_eq!(
        row("PT-P750W")["widths_mm"],
        json!([3.5, 5.2, 6.0, 9.0, 11.2, 12.0, 18.0, 21.0, 24.0])
    );
    assert_eq!(row("PT-P750W")["copies_max"], 200);
    assert_eq!(row("PT-E550W")["copies_max"], 200);
    assert_eq!(row("QL-720NW")["adapter"], "brother_ql");
    assert_eq!(row("QL-720NW")["copies_max"], 1000);
    assert_eq!(row("PT-9800PCN")["native"], true);
    assert_eq!(row("PT-9800PCN")["protocol_family"], "pt-G-9800");
    assert_eq!(row("PT-9800PCN")["resolution_dpi"], 360);
    assert_eq!(row("PT-9800PCN")["requires_local_agent"], false);
    assert_eq!(row("PT-9800PCN")["port"], 9100);
    assert_eq!(
        row("PT-9800PCN")["widths"],
        json!([4, 6, 9, 12, 18, 24, 36])
    );
    assert_eq!(row("PT-9800PCN")["copies_max"], 1000);
    assert_eq!(
        row("PT-9800PCN")["connections"],
        json!({"lan": true, "wifi": false, "usb": true, "bluetooth_classic": false, "ble": false})
    );
    assert_eq!(row("PT-P950NW")["aliases"], json!(["PT-P950NWc"]));
    assert_eq!(row("LW-Z5000")["aliases"], json!(["LW-Z5000PX"]));
    assert_eq!(row("QL-820NWB")["adapter"], "brother_ql");
    assert_eq!(row("QL-820NWB")["copies_max"], 1000);
    assert_eq!(row("QL-600")["requires_local_agent"], true);
    assert_eq!(row("TD-4420TN")["adapter"], "brother_fbpl");
    assert_eq!(row("RJ-2035B")["requires_local_agent"], true);
    assert_eq!(row("RJ-2055WB")["requires_local_agent"], false);
}

#[test]
fn every_entry_is_unique_and_consistent() {
    for (index, model) in all().iter().enumerate() {
        if model.widths.is_empty() {
            assert_eq!(model.default_width, 0, "{}", model.name);
        } else {
            assert!(
                model.widths.contains(&model.default_width),
                "{}",
                model.name
            );
        }
        assert!(!model.source.is_empty(), "{}", model.name);
        assert!(
            all()[..index]
                .iter()
                .all(|other| (other.adapter, other.name) != (model.adapter, model.name)),
            "{} is listed twice",
            model.name
        );
        match model.adapter {
            "brother_raster" => assert!(model.brother().is_some()),
            "brother_ql" => assert!(model.brother_ql().is_some()),
            "brother_ql2" => assert!(model.brother_ql2().is_some()),
            "brother_fbpl" => assert!(model.brother_fbpl().is_some()),
            "brother_tdrj" => assert!(model.brother_tdrj().is_some()),
            "brother_vc500w" => assert!(model.brother_vc500w().is_some()),
            "epson_labelworks" => assert!(model.epson().is_some()),
            other => panic!("unknown adapter {other}"),
        }
    }
}

#[test]
fn ql2_catalog_registers_all_6_models_and_connection_boundaries() {
    let table_json = table();
    let rows = table_json.as_array().unwrap();
    let ql2_rows: Vec<&serde_json::Value> = rows
        .iter()
        .filter(|m| m["adapter"] == ADAPTER_BROTHER_QL2)
        .collect();
    assert_eq!(ql2_rows.len(), 6);
    assert!(is_native_adapter(ADAPTER_BROTHER_QL2));
    assert!(!supports_print_pool(ADAPTER_BROTHER_QL2));
    assert!(!supports_cut_first_group(ADAPTER_BROTHER_QL2));

    let row = |name: &str| {
        ql2_rows
            .iter()
            .copied()
            .find(|m| m["model"] == name)
            .expect(name)
    };
    for ql2 in crate::protocol::brother_ql2::MODELS {
        let r = row(ql2.name);
        assert_eq!(r["native"], true);
        assert_eq!(r["proof"], "official");
        assert_eq!(r["protocol_family"], "ql2-bson");
        assert_eq!(r["media_model"], "ql2_roll");
        assert_eq!(r["copies_max"], 1000);
        assert_eq!(
            r["color_capability"],
            if ql2.options.two_color_black_red {
                "bicolor_black_red"
            } else {
                "monochrome_1bit"
            }
        );
        assert!(listed(&format!("Brother {}", ql2.name)).is_none());
        let id_hit = identify(&format!("Brother {}", ql2.name)).expect(ql2.name);
        assert_eq!(id_hit.adapter, ADAPTER_BROTHER_QL2);
        assert_eq!(id_hit.name, ql2.name);
        let code_hit = brother_by_status_codes(ql2.series_code, ql2.model_code).expect(ql2.name);
        assert_eq!(code_hit.adapter, ADAPTER_BROTHER_QL2);
        assert_eq!(code_hit.name, ql2.name);
        if ql2.is_networked() {
            assert_eq!(r["requires_local_agent"], false);
            assert_eq!(r["port"], 9100);
        } else {
            assert_eq!(r["requires_local_agent"], true);
            assert!(r["port"].is_null());
        }
    }
    assert_eq!(
        row("QL-2010")["widths"],
        json!([12, 29, 38, 50, 62]),
        "QL-2010 excludes 54 mm"
    );
    assert_eq!(row("QL-2150NWB")["widths"], json!([12, 29, 38, 50, 54, 62]));
    assert_eq!(
        row("QL-4150NWB")["widths"],
        json!([12, 29, 38, 50, 54, 62, 90, 104])
    );
    assert_eq!(
        row("QL-4150NWB")["widths_mm"],
        json!([12.0, 29.0, 38.0, 50.0, 54.0, 62.0, 90.0, 103.6])
    );
    assert_eq!(row("QL-2010")["ql2_hardware"]["cutter"]["auto_cut"], false);
    assert_eq!(
        row("QL-2150NWB")["ql2_hardware"]["cutter"]["auto_cut"],
        true
    );
}
