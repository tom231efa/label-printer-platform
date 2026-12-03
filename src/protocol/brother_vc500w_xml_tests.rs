//! Unit tests for Brother VC-500W XML command generation and bounded response framing/parsing.
//!
//! Expected command byte sequences are derived independently from the protocol specification.
use super::models::{
    ROLL_WIDTHS_MM, ROLLS, VC_500W, display_name_for_serial, find_roll_by_cassette_type,
    find_roll_by_media_id, find_roll_by_width_mm, matches_mdns_name, matches_model_name,
    matches_wireless_direct_ssid,
};
use super::xml::{
    MAX_ACK_HEADER_BYTES, MAX_READ_PAYLOAD_BYTES, Vc500wAckCode, Vc500wCutMode,
    Vc500wPrintCommandParams, Vc500wPrintMode, adjustment_step_to_wire_float, build_print_command,
    build_read_config_command, build_read_status_command, format_adjustment_step, parse_ack_xml,
    split_read_response,
};

#[test]
fn model_metadata_and_roll_lookup_match_official_spec() {
    const {
        assert!(VC_500W.connections.wifi);
        assert!(!VC_500W.connections.lan);
        assert!(VC_500W.connections.usb);
        assert!(!VC_500W.connections.bluetooth_classic);
        assert!(!VC_500W.connections.ble);
        assert!(!VC_500W.discovery.uses_snmp);
        assert!(!VC_500W.discovery.uses_ipp_http);
        assert!(!VC_500W.discovery.uses_udp_broadcast);
        assert!(VC_500W.capabilities.raw_rgb);
        assert!(!VC_500W.capabilities.jpeg_autofit);
        assert!(!VC_500W.capabilities.monochrome_mode);
        assert!(!VC_500W.capabilities.cut_none_and_default);
        assert!(!VC_500W.capabilities.standalone_maintenance_commands);
        assert!(!VC_500W.capabilities.wire_cancel_command);
    }
    assert_eq!(VC_500W.name, "VC-500W");
    assert_eq!(VC_500W.display_name, "Brother VC-500W");
    let usb = VC_500W.agent_identifiers.usb.expect("VC-500W USB ID");
    assert_eq!((usb.vid, usb.pid), (0x04F9, 0x20B0));
    assert_eq!(usb.device_id_model, "VC-500W");
    assert_eq!(
        VC_500W.agent_identifiers.mdns_service,
        Some("_ipp._tcp.local.")
    );
    assert_eq!(VC_500W.discovery.tcp_port, 9100);
    assert_eq!(VC_500W.discovery.mdns_timeout_ms, 60_000);
    assert_eq!(VC_500W.discovery.wireless_direct_ip, "192.168.0.1");

    assert_eq!(ROLLS.len(), 5);
    assert_eq!(ROLL_WIDTHS_MM, [9, 12, 19, 25, 50]);
    for (token, width_mm, part, media_id) in [
        ("3/8", 9, "CZ-1001", 262),
        ("1/2", 12, "CZ-1002", 263),
        ("3/4", 19, "CZ-1003", 264),
        ("1", 25, "CZ-1004", 265),
        ("2", 50, "CZ-1005", 266),
    ] {
        let by_token = find_roll_by_cassette_type(token).unwrap();
        let by_mm = find_roll_by_width_mm(width_mm).unwrap();
        let by_id = find_roll_by_media_id(media_id).unwrap();
        assert_eq!(by_token, by_mm);
        assert_eq!(by_token, by_id);
        assert_eq!(by_token.part_number, part);
    }
    assert!(find_roll_by_cassette_type("4").is_none());
    assert!(find_roll_by_width_mm(36).is_none());

    assert!(matches_mdns_name("Brother VC-500W._ipp._tcp.local."));
    assert!(matches_mdns_name("brwvc-500w-0001.local."));
    assert!(!matches_mdns_name("Brother QL-820NWB._ipp._tcp.local."));
    assert!(matches_wireless_direct_ssid("DIRECT-Brother VC-500W 1234"));
    assert!(!matches_wireless_direct_ssid("Brother PT-P950NW"));
    assert!(matches_model_name("VC-500W"));
    assert!(matches_model_name("Brother VC-500W"));
    assert!(!matches_model_name("QL-820NWB"));
    assert_eq!(
        display_name_for_serial("TESTSN9876"),
        "Brother VC-500W 9876"
    );
    assert_eq!(display_name_for_serial(""), "Brother VC-500W");
}

#[test]
fn read_commands_match_exact_official_byte_sequences() {
    let config_cmd = build_read_config_command();
    assert_eq!(
        config_cmd,
        b"<?xml version=\"1.0\" encoding=\"UTF-8\"?><read><path>/config.xml</path></read>"
    );
    assert_eq!(config_cmd.len(), 75);

    let status_cmd = build_read_status_command();
    assert_eq!(
        status_cmd,
        b"<?xml version=\"1.0\" encoding=\"UTF-8\"?> <read><path>/status.xml</path></read>"
    );
    assert_eq!(status_cmd.len(), 76);
}

#[test]
fn print_command_matches_exact_official_xml_order_and_formatting() {
    let xml = build_print_command(&Vc500wPrintCommandParams {
        mode: Vc500wPrintMode::Vivid,
        speed: 0,
        lpi: 317,
        width: 332,
        height: 1248,
        data_size: 332 * 1248 * 3,
        cut_mode: Vc500wCutMode::Full,
        brightness_step: 0,
        red_step: -3,
        green_step: 1,
        blue_step: 2,
    })
    .unwrap();

    let expected = concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
        "<print>\n",
        "<mode>vivid</mode>\n",
        "<speed>0</speed>\n",
        "<lpi>317</lpi>\n",
        "<width>332</width>\n",
        "<height>1248</height>\n",
        "<dataformat>rawrgb</dataformat>\n",
        "<datasize>1243008</datasize>\n",
        "<cutmode>full</cutmode>\n",
        "<brightness>0</brightness>\n",
        "<color_balance_red>-0.5</color_balance_red>\n",
        "<color_balance_green>0.17</color_balance_green>\n",
        "<color_balance_blue>0.33</color_balance_blue>\n",
        "</print>"
    );
    assert_eq!(xml, expected);
    assert!(!xml.ends_with('\n'));
    assert!(!xml.contains("<autofit>"));

    // Standard (high-speed) mode with half cut and opposite adjustment signs.
    let xml_fast = build_print_command(&Vc500wPrintCommandParams {
        mode: Vc500wPrintMode::Standard,
        speed: 1,
        lpi: 264,
        width: 132,
        height: 500,
        data_size: 132 * 500 * 3,
        cut_mode: Vc500wCutMode::Half,
        brightness_step: -1,
        red_step: -2,
        green_step: 3,
        blue_step: 0,
    })
    .unwrap();
    assert!(xml_fast.contains("<mode>color</mode>\n<speed>1</speed>\n<lpi>264</lpi>\n"));
    assert!(xml_fast.contains("<cutmode>half</cutmode>\n"));
    assert!(xml_fast.contains("<brightness>-0.17</brightness>\n"));
    assert!(xml_fast.contains("<color_balance_red>-0.33</color_balance_red>\n"));
    assert!(xml_fast.contains("<color_balance_green>0.5</color_balance_green>\n"));
    assert!(xml_fast.contains("<color_balance_blue>0</color_balance_blue>\n"));
}

#[test]
fn adjustment_step_mapping_covers_valid_range_and_rejects_out_of_range() {
    let expected = [
        (-3_i8, "-0.5", -0.5_f32),
        (-2, "-0.33", -2.0 / 6.0),
        (-1, "-0.17", -1.0 / 6.0),
        (0, "0", 0.0),
        (1, "0.17", 1.0 / 6.0),
        (2, "0.33", 2.0 / 6.0),
        (3, "0.5", 0.5),
    ];
    for (step, text, float_val) in expected {
        assert_eq!(format_adjustment_step(step).unwrap(), text);
        assert!((adjustment_step_to_wire_float(step).unwrap() - float_val).abs() < 1e-6);
    }
    for bad in [-128_i8, -4, 4, 127] {
        assert!(format_adjustment_step(bad).is_err());
        assert!(adjustment_step_to_wire_float(bad).is_err());
    }
}

#[test]
fn print_command_rejects_invalid_dimensions_or_datasize_mismatch() {
    let base = Vc500wPrintCommandParams {
        mode: Vc500wPrintMode::Vivid,
        speed: 0,
        lpi: 317,
        width: 10,
        height: 20,
        data_size: 600,
        cut_mode: Vc500wCutMode::Full,
        brightness_step: 0,
        red_step: 0,
        green_step: 0,
        blue_step: 0,
    };
    assert!(build_print_command(&Vc500wPrintCommandParams { width: 0, ..base }).is_err());
    assert!(build_print_command(&Vc500wPrintCommandParams { height: 0, ..base }).is_err());
    assert!(build_print_command(&Vc500wPrintCommandParams { lpi: 0, ..base }).is_err());
    assert!(
        build_print_command(&Vc500wPrintCommandParams {
            data_size: 599,
            ..base
        })
        .is_err()
    );
    assert!(
        build_print_command(&Vc500wPrintCommandParams {
            brightness_step: 4,
            ..base
        })
        .is_err()
    );
}

#[test]
fn ack_parsing_handles_all_codes_and_rejects_malformed_inputs() {
    let ok = parse_ack_xml(b"<status><code>0</code><comment>OK</comment></status>\0").unwrap();
    assert_eq!(ok.code, Vc500wAckCode::Ready);
    assert_eq!(ok.comment.as_deref(), Some("OK"));
    assert_eq!(ok.data_size, None);

    for (raw, expected) in [
        ("0", Vc500wAckCode::Ready),
        ("1", Vc500wAckCode::Busy),
        ("2", Vc500wAckCode::TemporaryError),
        ("3", Vc500wAckCode::PermanentError),
        ("4", Vc500wAckCode::OtherError(4)),
        ("99", Vc500wAckCode::OtherError(99)),
    ] {
        let xml = format!("<status><code>{raw}</code></status>");
        assert_eq!(parse_ack_xml(xml.as_bytes()).unwrap().code, expected);
    }

    // Missing <code>
    assert!(parse_ack_xml(b"<status><comment>no code</comment></status>").is_err());
    // Unknown root element
    assert!(parse_ack_xml(b"<error><code>0</code></error>").is_err());
    // Empty self-closing comment is valid and yields None
    let empty_comment = parse_ack_xml(b"<status><code>0</code><comment/></status>").unwrap();
    assert_eq!(empty_comment.code, Vc500wAckCode::Ready);
    assert_eq!(empty_comment.comment, None);

    // Unknown child element inside ACK (both non-empty and self-closing)
    assert!(parse_ack_xml(b"<status><code>0</code><extra>1</extra></status>").is_err());
    assert!(parse_ack_xml(b"<status><code>0</code><extra/></status>").is_err());
    // Non-numeric code
    assert!(parse_ack_xml(b"<status><code>abc</code></status>").is_err());
    // Truncated XML
    assert!(parse_ack_xml(b"<status><code>0</code>").is_err());
    // Illegal control byte inside XML
    assert!(parse_ack_xml(b"<status><code>0\x01</code></status>").is_err());
    // Embedded NUL inside XML
    assert!(parse_ack_xml(b"<status><code>0</code>\0<comment>a</comment></status>").is_err());
    // Invalid UTF-8
    assert!(parse_ack_xml(b"<status><code>0</code><comment>\xFF</comment></status>").is_err());
    // DTD / entity injection rejected
    assert!(parse_ack_xml(b"<!DOCTYPE status><status><code>0</code></status>").is_err());
    // Illegal char ref &#0;
    assert!(parse_ack_xml(b"<status><code>0</code><comment>&#0;</comment></status>").is_err());
    // Oversized ACK
    let big = format!(
        "<status><code>0</code><comment>{}</comment></status>",
        "A".repeat(MAX_ACK_HEADER_BYTES + 16)
    );
    assert!(parse_ack_xml(big.as_bytes()).is_err());
}

#[test]
fn read_response_framing_accepts_nul_and_lf_and_rejects_errors() {
    let body = b"<config><crossweb_dpi>320</crossweb_dpi></config>";

    // 1. Standard NUL 0x00 separator.
    let mut nul_frame = format!(
        "<status><code>0</code><datasize>{}</datasize></status>",
        body.len()
    )
    .into_bytes();
    nul_frame.push(0x00);
    nul_frame.extend_from_slice(body);
    let parsed = split_read_response(&nul_frame).unwrap();
    assert_eq!(parsed.ack.code, Vc500wAckCode::Ready);
    assert_eq!(parsed.ack.data_size, Some(body.len()));
    assert_eq!(parsed.separator, 0x00);
    assert_eq!(parsed.body, body);

    // 2. LF 0x0A separator.
    let mut lf_frame = format!(
        "<status><code>0</code><datasize>{}</datasize></status>",
        body.len()
    )
    .into_bytes();
    lf_frame.push(b'\n');
    lf_frame.extend_from_slice(body);
    let parsed_lf = split_read_response(&lf_frame).unwrap();
    assert_eq!(parsed_lf.separator, b'\n');
    assert_eq!(parsed_lf.body, body);

    // 3. Non-zero ACK code rejected.
    let busy_frame = b"<status><code>1</code><comment>Busy</comment></status>";
    assert!(split_read_response(busy_frame).is_err());

    // 4. Truncated body (shorter than declared datasize).
    let mut truncated = format!(
        "<status><code>0</code><datasize>{}</datasize></status>",
        body.len() + 5
    )
    .into_bytes();
    truncated.push(0x00);
    truncated.extend_from_slice(body);
    assert!(split_read_response(&truncated).is_err());

    // 5. Declared datasize shorter than actual body (trailing non-separator bytes).
    let mut too_short_declared = format!(
        "<status><code>0</code><datasize>{}</datasize></status>",
        body.len() - 5
    )
    .into_bytes();
    too_short_declared.push(0x00);
    too_short_declared.extend_from_slice(body);
    assert!(split_read_response(&too_short_declared).is_err());

    // 6. Oversized datasize exceeds ceiling.
    let oversized = format!(
        "<status><code>0</code><datasize>{}</datasize></status>\0<config/>",
        MAX_READ_PAYLOAD_BYTES + 1
    );
    assert!(split_read_response(oversized.as_bytes()).is_err());

    // 7. Missing separator byte (payload starts immediately with '<').
    let no_sep = format!(
        "<status><code>0</code><datasize>{}</datasize></status>{}",
        body.len(),
        std::str::from_utf8(body).unwrap()
    );
    assert!(split_read_response(no_sep.as_bytes()).is_err());

    // 8. Truncated header (no </status>).
    assert!(split_read_response(b"<status><code>0</code><datasize>10</datasize>").is_err());

    // 9. Zero datasize rejected.
    assert!(
        split_read_response(b"<status><code>0</code><datasize>0</datasize></status>\0").is_err()
    );
}
