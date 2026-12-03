use super::*;
use crate::catalog::load_embedded_catalog;

fn usb_summary(vid: u16, pid: u16, class: u8) -> UsbDeviceSummary {
    UsbDeviceSummary {
        device_key: format!("{vid:04x}-{pid:04x}-sn-SIM01"),
        vid,
        pid,
        interface_class: class,
        interface_number: 0,
        serial: Some("SIM01".into()),
        port_path: Some("1.1".into()),
        container_id: None,
        location_warning: None,
        manufacturer_string: None,
        product_string: None,
        ieee1284_id: None,
        hardware_id: None,
        mount_path: None,
    }
}

#[test]
fn parses_ieee1284_with_and_without_length_prefix() {
    let raw = b"MFG:EPSON;CMD:ESCPL2;MDL:LW-Z5000;CLS:PRINTER;";
    let mut prefixed = Vec::with_capacity(2 + raw.len());
    prefixed.extend_from_slice(&((2 + raw.len()) as u16).to_be_bytes());
    prefixed.extend_from_slice(raw);

    let parsed = parse_ieee1284_bytes(&prefixed).unwrap();
    assert_eq!(parsed.mfg.as_deref(), Some("EPSON"));
    assert_eq!(parsed.mdl.as_deref(), Some("LW-Z5000"));
    assert_eq!(parsed.cmd.as_deref(), Some("ESCPL2"));

    let plain = parse_ieee1284_bytes(raw).unwrap();
    assert_eq!(plain.mdl.as_deref(), Some("LW-Z5000"));
}

#[test]
fn disambiguates_shared_epson_vid_pid_by_ieee1284_mdl() {
    let catalog = load_embedded_catalog();

    // Shared 04B8:0705 without MDL must NOT be guessed or reported.
    let bare = usb_summary(VENDOR_EPSON, 0x0705, USB_CLASS_PRINTER);
    assert!(identify_usb_device(&catalog, &bare).is_none());

    // Same VID/PID with two distinct MDL values identifies each model cleanly.
    let mut z5000 = bare.clone();
    z5000.ieee1284_id = Some("MFG:EPSON;MDL:LW-Z5000;".into());
    let id1 = identify_usb_device(&catalog, &z5000).unwrap();
    assert_eq!(id1.catalog_model.as_ref().unwrap().model, "LW-Z5000");
    assert_eq!(id1.confidence, IdentificationConfidence::Confirmed);

    let mut lw700 = bare.clone();
    lw700.ieee1284_id = Some("MFG:EPSON;MDL:EPSON LW-700;".into());
    let id2 = identify_usb_device(&catalog, &lw700).unwrap();
    assert_eq!(id2.catalog_model.as_ref().unwrap().model, "LW-700");

    // Second shared Epson USB PID (0x0704) behaves identically: bare rejected, MDL confirmed.
    let bare_0704 = usb_summary(VENDOR_EPSON, 0x0704, USB_CLASS_PRINTER);
    assert!(identify_usb_device(&catalog, &bare_0704).is_none());
    let mut z5000_0704 = bare_0704;
    z5000_0704.ieee1284_id = Some("MFG:EPSON;MDL:LW-Z5000;".into());
    let id3 = identify_usb_device(&catalog, &z5000_0704).unwrap();
    assert_eq!(id3.catalog_model.as_ref().unwrap().model, "LW-Z5000");
    assert_eq!(id3.confidence, IdentificationConfidence::Confirmed);

    // Excluded or unrelated Epson model sharing VID/PID is rejected.
    let mut excluded = bare;
    excluded.ieee1284_id = Some("MFG:EPSON;MDL:OK500P;".into());
    assert!(identify_usb_device(&catalog, &excluded).is_none());
}

#[test]
fn identifies_ksun_aliases_and_rejects_mismatched_mdl() {
    let catalog = load_embedded_catalog();

    let mut ksun = usb_summary(VENDOR_KSUN, 0x2012, USB_CLASS_PRINTER);
    ksun.ieee1284_id = Some("MFG:K-SUN;MDL:LABELShop(R) GR;".into());
    let identified = identify_usb_device(&catalog, &ksun).unwrap();
    assert_eq!(identified.catalog_model.as_ref().unwrap().model, "2020LSTB");
    assert_eq!(identified.manufacturer, "K-Sun");

    // Conflicting MDL on a K-Sun PID must be rejected rather than misidentified.
    ksun.ieee1284_id = Some("MFG:K-SUN;MDL:UNKNOWN-MODEL;".into());
    assert!(identify_usb_device(&catalog, &ksun).is_none());
}

#[test]
fn handles_brother_mdl_alias_pid_collision_and_editor_lite() {
    let catalog = load_embedded_catalog();

    // PT-P950NW reporting shortened IEEE-1284 MDL "PT-P950".
    let mut p950 = usb_summary(VENDOR_BROTHER, 0x2086, USB_CLASS_PRINTER);
    p950.ieee1284_id = Some("MFG:Brother;MDL:PT-P950;".into());
    let id = identify_usb_device(&catalog, &p950).unwrap();
    assert_eq!(id.catalog_model.as_ref().unwrap().model, "PT-P950NW");
    assert_eq!(id.confidence, IdentificationConfidence::Confirmed);

    // Without MDL, colliding PID 0x2083 (marked requires_disambiguation on PT-P900) stays an
    // ambiguous Candidate instead of guessing.
    let colliding = usb_summary(VENDOR_BROTHER, 0x2083, USB_CLASS_PRINTER);
    let cand = identify_usb_device(&catalog, &colliding).unwrap();
    assert_eq!(cand.confidence, IdentificationConfidence::Candidate);
    assert!(cand.catalog_model.is_none());

    // PT-E800T has verified official USB PID 0x2081: stays Candidate without MDL and confirms
    // with MDL or ESC i S. An unknown Brother PID without MDL/product string is strictly rejected
    // once every cataloged Brother USB model carries a verified PID.
    let unknown_pid = usb_summary(VENDOR_BROTHER, 0x2FF0, USB_CLASS_PRINTER);
    assert!(identify_usb_device(&catalog, &unknown_pid).is_none());

    let e800t_pid = usb_summary(VENDOR_BROTHER, 0x2081, USB_CLASS_PRINTER);
    let e800t_cand = identify_usb_device(&catalog, &e800t_pid).unwrap();
    assert_eq!(e800t_cand.confidence, IdentificationConfidence::Candidate);
    assert_eq!(e800t_cand.catalog_model.as_ref().unwrap().model, "PT-E800T");

    let mut e800t = e800t_pid;
    e800t.ieee1284_id = Some("MFG:Brother;MDL:PT-E800T;".into());
    let e800t_id = identify_usb_device(&catalog, &e800t).unwrap();
    assert_eq!(e800t_id.catalog_model.as_ref().unwrap().model, "PT-E800T");
    assert_eq!(e800t_id.confidence, IdentificationConfidence::Confirmed);

    // Authoritative status codes resolve Brother models unambiguously.
    assert_eq!(
        refine_brother_by_status(&catalog, 0x30, 0x6D)
            .unwrap()
            .model,
        "PT-E850TKW"
    );
    assert_eq!(
        refine_brother_by_status(&catalog, 0x30, 0x71)
            .unwrap()
            .model,
        "PT-P900"
    );
    assert_eq!(
        refine_brother_by_status(&catalog, 0x30, 0x7D)
            .unwrap()
            .model,
        "PT-E310BT"
    );
    assert!(refine_brother_by_status(&catalog, 0x30, 0xFF).is_none());

    // Brother Editor Lite (Mass Storage class + known PIDs 0x2064 / 0x2065).
    let el_p750 = usb_summary(VENDOR_BROTHER, 0x2065, USB_CLASS_MASS_STORAGE);
    let el_id = identify_usb_device(&catalog, &el_p750).unwrap();
    assert!(el_id.editor_lite);
    assert_eq!(el_id.confidence, IdentificationConfidence::EditorLite);
    assert_eq!(el_id.catalog_model.as_ref().unwrap().model, "PT-P750W");

    let el_p700 = usb_summary(VENDOR_BROTHER, 0x2064, USB_CLASS_MASS_STORAGE);
    let el_p700_id = identify_usb_device(&catalog, &el_p700).unwrap();
    assert!(el_p700_id.editor_lite);
    assert_eq!(el_p700_id.catalog_model.as_ref().unwrap().model, "PT-P700");

    // Brother Editor Lite with generic labeler-range UMS PID (not in explicit list).
    let el_generic = usb_summary(VENDOR_BROTHER, 0x2089, USB_CLASS_MASS_STORAGE);
    let el_generic_id = identify_usb_device(&catalog, &el_generic).unwrap();
    assert!(el_generic_id.editor_lite);
    assert_eq!(
        el_generic_id.confidence,
        IdentificationConfidence::EditorLite
    );
}

#[test]
fn rejects_non_whitelisted_devices_and_non_printer_classes() {
    let catalog = load_embedded_catalog();

    // Unrelated USB vendor (e.g. keyboard / flash drive).
    let keyboard = usb_summary(0x046D, 0xC52B, 0x03);
    assert!(identify_usb_device(&catalog, &keyboard).is_none());

    // Epson USB Mass Storage / HID device is strictly rejected.
    let epson_ums = usb_summary(VENDOR_EPSON, 0x0705, USB_CLASS_MASS_STORAGE);
    assert!(identify_usb_device(&catalog, &epson_ums).is_none());

    // Unlisted Brother office laser printer is rejected.
    let mut laser = usb_summary(VENDOR_BROTHER, 0x03F0, USB_CLASS_PRINTER);
    laser.ieee1284_id = Some("MFG:Brother;MDL:HL-L2350DW;".into());
    assert!(identify_usb_device(&catalog, &laser).is_none());
}

#[test]
fn identifies_brother_ql_tdrj_and_fbpl_usb_devices() {
    let catalog = load_embedded_catalog();

    // Brother QL: unique PID without MDL stays Candidate with model hint; MDL / alias confirms.
    let ql800_pid = usb_summary(VENDOR_BROTHER, 0x209B, USB_CLASS_PRINTER);
    let ql800_cand = identify_usb_device(&catalog, &ql800_pid).unwrap();
    assert_eq!(ql800_cand.adapter, "brother_ql");
    assert_eq!(ql800_cand.confidence, IdentificationConfidence::Candidate);
    assert_eq!(ql800_cand.catalog_model.as_ref().unwrap().model, "QL-800");

    let mut ql810wc = usb_summary(VENDOR_BROTHER, 0x209C, USB_CLASS_PRINTER);
    ql810wc.ieee1284_id = Some("MFG:Brother;MDL:QL-810Wc;".into());
    let ql810_id = identify_usb_device(&catalog, &ql810wc).unwrap();
    assert_eq!(ql810_id.adapter, "brother_ql");
    assert_eq!(ql810_id.catalog_model.as_ref().unwrap().model, "QL-810W");
    assert_eq!(ql810_id.confidence, IdentificationConfidence::Confirmed);

    // QL-800 / QL-700 / QL-1100 in Editor Lite UMS mode resolve by verified Editor Lite PID even
    // without a USB product string.
    let ql_el = usb_summary(VENDOR_BROTHER, 0x209E, USB_CLASS_MASS_STORAGE);
    let ql_el_id = identify_usb_device(&catalog, &ql_el).unwrap();
    assert!(ql_el_id.editor_lite);
    assert_eq!(ql_el_id.adapter, "brother_ql");
    assert_eq!(ql_el_id.catalog_model.as_ref().unwrap().model, "QL-800");

    let ql700_el = usb_summary(VENDOR_BROTHER, 0x2049, USB_CLASS_MASS_STORAGE);
    let ql700_el_id = identify_usb_device(&catalog, &ql700_el).unwrap();
    assert!(ql700_el_id.editor_lite);
    assert_eq!(ql700_el_id.adapter, "brother_ql");
    assert_eq!(ql700_el_id.catalog_model.as_ref().unwrap().model, "QL-700");

    let ql1100_el = usb_summary(VENDOR_BROTHER, 0x20A9, USB_CLASS_MASS_STORAGE);
    let ql1100_el_id = identify_usb_device(&catalog, &ql1100_el).unwrap();
    assert!(ql1100_el_id.editor_lite);
    assert_eq!(ql1100_el_id.adapter, "brother_ql");
    assert_eq!(
        ql1100_el_id.catalog_model.as_ref().unwrap().model,
        "QL-1100"
    );

    // QL 32-byte status refinement: QL-800 is USB-only; QL-820NWB supports both USB & Classic BT.
    assert_eq!(
        refine_brother_usb_by_status(&catalog, 0x34, 0x38)
            .unwrap()
            .model,
        "QL-800"
    );
    assert!(refine_brother_bt_by_status(&catalog, 0x34, 0x38).is_none());
    assert_eq!(
        refine_brother_bt_by_status(&catalog, 0x34, 0x41)
            .unwrap()
            .model,
        "QL-820NWB"
    );

    // Brother TD-2000: unique PID + regional alias TD-2020A.
    let td2020_pid = usb_summary(VENDOR_BROTHER, 0x2055, USB_CLASS_PRINTER);
    let td2020_cand = identify_usb_device(&catalog, &td2020_pid).unwrap();
    assert_eq!(td2020_cand.adapter, "brother_tdrj");
    assert_eq!(td2020_cand.catalog_model.as_ref().unwrap().model, "TD-2020");
    assert_eq!(td2020_cand.confidence, IdentificationConfidence::Candidate);

    let mut td2020a = td2020_pid;
    td2020a.ieee1284_id = Some("MFG:Brother;MDL:Brother TD-2020A;".into());
    let td2020a_id = identify_usb_device(&catalog, &td2020a).unwrap();
    assert_eq!(td2020a_id.catalog_model.as_ref().unwrap().model, "TD-2020");
    assert_eq!(td2020a_id.confidence, IdentificationConfidence::Confirmed);

    // Brother TD-modern alias (TD-4550DNWBFC) confirms via MDL on its official PID 0x20BA.
    let mut td4550fc = usb_summary(VENDOR_BROTHER, 0x20BA, USB_CLASS_PRINTER);
    td4550fc.ieee1284_id = Some("MFG:Brother;MDL:TD-4550DNWBFC;".into());
    let td4550_id = identify_usb_device(&catalog, &td4550fc).unwrap();
    assert_eq!(td4550_id.adapter, "brother_tdrj");
    assert_eq!(
        td4550_id.catalog_model.as_ref().unwrap().model,
        "TD-4550DNWB"
    );
    assert_eq!(td4550_id.confidence, IdentificationConfidence::Confirmed);

    // Dual-DPI TD-2350D bare MDL must stay Candidate (never guess 203 vs 300 dpi), while
    // explicit DPI MDL or `ESC i S` `(0x35, 0x63)` confirms unambiguously.
    let mut td2350_bare = usb_summary(VENDOR_BROTHER, 0x220D, USB_CLASS_PRINTER);
    td2350_bare.ieee1284_id = Some("MFG:Brother;MDL:TD-2350D;".into());
    let td2350_cand = identify_usb_device(&catalog, &td2350_bare).unwrap();
    assert_eq!(td2350_cand.adapter, "brother_tdrj");
    assert_eq!(td2350_cand.confidence, IdentificationConfidence::Candidate);
    assert!(td2350_cand.catalog_model.is_none());

    let mut td2350_300 = td2350_bare;
    td2350_300.ieee1284_id = Some("MFG:Brother;MDL:TD-2350D (300 dpi);".into());
    let td2350_300_id = identify_usb_device(&catalog, &td2350_300).unwrap();
    assert_eq!(
        td2350_300_id.catalog_model.as_ref().unwrap().model,
        "TD-2350D (300 dpi)"
    );
    assert_eq!(
        td2350_300_id.confidence,
        IdentificationConfidence::Confirmed
    );

    assert_eq!(
        refine_brother_usb_by_status(&catalog, 0x35, 0x63)
            .unwrap()
            .model,
        "TD-2350D (300 dpi)"
    );
    assert_eq!(
        refine_brother_usb_by_status(&catalog, 0x37, 0x44)
            .unwrap()
            .model,
        "RJ-4250WB"
    );
    assert_eq!(
        refine_brother_bt_by_status(&catalog, 0x37, 0x44)
            .unwrap()
            .model,
        "RJ-4250WB"
    );
    // USB-only TD-2020 (0x35, 0x31) has no Classic BT rule.
    assert!(refine_brother_bt_by_status(&catalog, 0x35, 0x31).is_none());

    // PT-E720BT / RJ-2131 shared PID 0x224A stays ambiguous Candidate without MDL.
    let e720_pid = usb_summary(VENDOR_BROTHER, 0x224A, USB_CLASS_PRINTER);
    let e720_cand = identify_usb_device(&catalog, &e720_pid).unwrap();
    assert_eq!(e720_cand.confidence, IdentificationConfidence::Candidate);
    assert!(e720_cand.catalog_model.is_none());

    // Brother FBPL: unique PID without MDL yields Candidate with model hint; longest-token MDL
    // matching (`TD-4650TNWBR` wins over `TD-4650TNWB`) confirms; FBPL never matches 32B codes.
    let fbpl_pid_only = usb_summary(VENDOR_BROTHER, 0x20CA, USB_CLASS_PRINTER);
    let fbpl_pid_cand = identify_usb_device(&catalog, &fbpl_pid_only).unwrap();
    assert_eq!(fbpl_pid_cand.adapter, "brother_fbpl");
    assert_eq!(
        fbpl_pid_cand.confidence,
        IdentificationConfidence::Candidate
    );
    assert_eq!(
        fbpl_pid_cand.catalog_model.as_ref().unwrap().model,
        "TD-4650TNWBR"
    );

    let mut fbpl_r = fbpl_pid_only;
    fbpl_r.ieee1284_id = Some("MFG:Brother;MDL:Brother TD-4650TNWBR Ver1.0;".into());
    let fbpl_r_id = identify_usb_device(&catalog, &fbpl_r).unwrap();
    assert_eq!(fbpl_r_id.adapter, "brother_fbpl");
    assert_eq!(
        fbpl_r_id.catalog_model.as_ref().unwrap().model,
        "TD-4650TNWBR"
    );
    assert_eq!(fbpl_r_id.confidence, IdentificationConfidence::Confirmed);

    assert_eq!(
        refine_brother_fbpl_by_model_str(&catalog, "TD-4420TN")
            .unwrap()
            .model,
        "TD-4420TN"
    );
    assert!(refine_brother_fbpl_bt_by_model_str(&catalog, "TD-4420TN").is_none());
    assert_eq!(
        refine_brother_fbpl_bt_by_model_str(&catalog, "RJ-2055WB_1234")
            .unwrap()
            .model,
        "RJ-2055WB"
    );
    assert!(refine_brother_usb_by_status(&catalog, 0x43, 0x31).is_none());

    // Brother VC-500W: USB PID 0x20B0 Candidate without MDL, Confirmed with MDL.
    let vc_pid = usb_summary(VENDOR_BROTHER, 0x20B0, USB_CLASS_PRINTER);
    let vc_cand = identify_usb_device(&catalog, &vc_pid).unwrap();
    assert_eq!(vc_cand.adapter, "brother_vc500w");
    assert_eq!(vc_cand.confidence, IdentificationConfidence::Candidate);
    assert_eq!(vc_cand.catalog_model.as_ref().unwrap().model, "VC-500W");

    let mut vc_mdl = vc_pid;
    vc_mdl.ieee1284_id = Some("MFG:Brother;MDL:VC-500W;".into());
    let vc_id = identify_usb_device(&catalog, &vc_mdl).unwrap();
    assert_eq!(vc_id.adapter, "brother_vc500w");
    assert_eq!(vc_id.confidence, IdentificationConfidence::Confirmed);
    assert_eq!(vc_id.catalog_model.as_ref().unwrap().model, "VC-500W");
}

#[test]
fn identifies_all_brother_ql2_usb_and_bt_classic_models() {
    let catalog = load_embedded_catalog();
    let cases = [
        (0x2227_u16, 0x32_u8, "QL-2010", false),
        (0x2228, 0x33, "QL-2110", false),
        (0x2229, 0x34, "QL-2140NW", false),
        (0x222A, 0x35, "QL-2150NWB", true),
        (0x222B, 0x36, "QL-4110", false),
        (0x222C, 0x37, "QL-4150NWB", true),
    ];
    for (pid, model_code, name, has_bt) in cases {
        // Unique PID without MDL yields Candidate with exact model hint.
        let pid_only = usb_summary(VENDOR_BROTHER, pid, USB_CLASS_PRINTER);
        let cand = identify_usb_device(&catalog, &pid_only).expect(name);
        assert_eq!(cand.adapter, "brother_ql2");
        assert_eq!(cand.confidence, IdentificationConfidence::Candidate);
        assert_eq!(cand.catalog_model.as_ref().unwrap().model, name);

        // IEEE-1284 MDL confirms immediately.
        let mut with_mdl = pid_only;
        with_mdl.ieee1284_id = Some(format!("MFG:Brother;MDL:Brother {name};CMD:PT-CBP;"));
        let confirmed = identify_usb_device(&catalog, &with_mdl).expect(name);
        assert_eq!(confirmed.adapter, "brother_ql2");
        assert_eq!(confirmed.confidence, IdentificationConfidence::Confirmed);
        assert_eq!(confirmed.catalog_model.as_ref().unwrap().model, name);

        // 32-byte status `(0x44, model_code)` resolves on USB, and on BT Classic iff hardware has BT.
        let refined = refine_brother_usb_by_status(&catalog, 0x44, model_code).expect(name);
        assert_eq!(refined.adapter, "brother_ql2");
        assert_eq!(refined.model, name);
        let bt_refined = refine_brother_bt_by_status(&catalog, 0x44, model_code);
        assert_eq!(bt_refined.is_some(), has_bt, "{name}");
    }
}
