//! Integration tests for S-19 design auto-match across all 7 native adapters, special media shapes,
//! center holes, fixed-size die-cut ranking, color modes, and RFID requirements.
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
};
use label_printer_platform::{
    AppState, api,
    config::Config,
    model::{Printer, PrinterInput},
    protocol::{brother_fbpl, brother_ql, brother_ql2, brother_tdrj, brother_vc500w},
};
use serde_json::{Value, json};
use tower::ServiceExt;

struct Harness {
    state: AppState,
    app: Router,
    auth: String,
}

impl Harness {
    fn new() -> Self {
        let token = format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
        let state = AppState::new(Config {
            listen: "127.0.0.1:0".into(),
            database: ":memory:".into(),
            token: token.clone(),
            allow_loopback: true,
            allow_http_login: false,
            workers: 1,
            public_origin: None,
            allowed_ports: Vec::new(),
            job_payload_retention_days: 0,
            audit_retention_days: 0,
        })
        .unwrap();
        Self {
            app: api::router(state.clone()),
            state,
            auth: format!("Bearer {token}"),
        }
    }

    fn add_synced(&self, input: Value, cap: Value) -> Printer {
        let cfg: PrinterInput = serde_json::from_value(input).unwrap();
        let p = self.state.store.add_printer(cfg).unwrap();
        self.state
            .store
            .probe_result(
                &p.id,
                &p.config.target_fingerprint(),
                "ready",
                Some(cap),
                None,
            )
            .unwrap();
        self.state.store.printer(&p.id).unwrap().unwrap()
    }

    async fn match_design(&self, body: Value) -> (StatusCode, Value) {
        let req = Request::builder()
            .method(Method::POST)
            .uri("/api/print/match-design")
            .header("host", "127.0.0.1:8080")
            .header(header::AUTHORIZATION, &self.auth)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = self.app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = to_bytes(resp.into_body(), 2 * 1024 * 1024).await.unwrap();
        let val = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| json!({"raw": String::from_utf8_lossy(&bytes)}));
        (status, val)
    }
}

fn brother_pt_cap(media_type: u8, width_code: u8, length_mm: u8) -> Value {
    json!({
        "series_code": 0x30,
        "model_code": 0x71,
        "media_width_mm": width_code,
        "media_width_code": width_code,
        "media_type": media_type,
        "media_length_mm": length_mm,
        "tape_color": 0x01,
        "text_color": 0x08,
        "error_1": 0,
        "error_2": 0,
        "state_type": 0,
        "phase_type": 0,
        "phase_number": 0,
        "extended_error": 0,
        "country_code": 0x30,
        "battery_level": 0,
        "mode": 0,
        "notification_number": 0,
        "raw_status_hex": "00".repeat(32)
    })
}

fn epson_cap(model: &str, width_mm: u8, width_code: u8, media_type: u8) -> Value {
    json!({
        "model": model,
        "media_width_mm": width_mm,
        "media_width_code": width_code,
        "media_type": media_type,
        "media_type_name": "Special",
        "status": 0,
        "error": 0,
        "error_remain": 0,
        "completed_pages": 0,
        "printing_page": 0,
        "job_id": 0,
        "tape_color": 1,
        "ribbon_color": 10,
        "is_big_roll": false,
        "receive_buffer_bytes": 4096,
        "warning_code": 0,
        "raw_fields": {"T8O": 0, "TS": 0, "TO": 0, "TWS": 0},
        "warnings": []
    })
}

fn ql_cap(
    model_name: &str,
    media_type: u8,
    width: u8,
    length: u8,
    matched_code: &str,
    two_color: bool,
) -> Value {
    let ql = label_printer_platform::models::find("brother_ql", model_name)
        .unwrap()
        .brother_ql()
        .unwrap();
    let mut frame = [0u8; 32];
    frame[0] = 0x80;
    frame[1] = 0x20;
    frame[2] = 0x42;
    frame[3] = ql.series_code;
    frame[4] = ql.model_code;
    frame[5] = 0x30;
    frame[6] = ql.protocol.status_byte6_reserved;
    frame[10] = width;
    frame[11] = media_type;
    frame[14] = ql.protocol.status_byte14_sensor.unwrap_or(0);
    frame[17] = length;
    if two_color {
        frame[25] = 0x01;
    }
    let status = brother_ql::parse_status(&frame).unwrap();
    let media = brother_ql::find_media(ql, matched_code).unwrap();
    let mut cap = serde_json::to_value(&status).unwrap();
    cap["source"] = json!("brother_ql_status");
    cap["loaded_media"] = json!({
        "kind": if media.is_die_cut() { "die_cut" } else { "continuous" },
        "matched_code": media.code,
        "shape": media.shape,
        "two_color_detected": two_color,
    });
    cap["roll_media_kind"] = if two_color {
        json!("dk_2251_bicolor")
    } else {
        json!("dk_2205_mono")
    };
    cap
}

fn ql2_cap(
    model_name: &str,
    media_type: u8,
    width: u8,
    length: u8,
    matched_code: &str,
    two_color: bool,
) -> Value {
    let ql2 = label_printer_platform::models::find("brother_ql2", model_name)
        .unwrap()
        .brother_ql2()
        .unwrap();
    let mut frame = [0u8; 32];
    frame[0] = 0x80;
    frame[1] = 0x20;
    frame[2] = 0x42;
    frame[3] = ql2.series_code;
    frame[4] = ql2.model_code;
    frame[5] = 0x30;
    frame[10] = width;
    frame[11] = media_type;
    frame[15] = 0x01;
    frame[16] = 0x37;
    frame[17] = length;
    frame[25] = if two_color { 0x81 } else { 0x01 };
    let status = brother_ql2::parse_status(&frame).unwrap();
    let media = brother_ql2::find_media(ql2, matched_code).unwrap();
    let mut cap = serde_json::to_value(&status).unwrap();
    cap["source"] = json!("brother_ql2_status");
    cap["supports_mode9"] = json!(true);
    cap["loaded_media"] = json!({
        "kind": if media.is_die_cut() { "die_cut" } else { "continuous" },
        "matched_code": media.code,
        "two_color_detected": two_color,
    });
    cap
}

fn tdrj_cap(model_name: &str) -> Value {
    let spec = label_printer_platform::models::find("brother_tdrj", model_name)
        .unwrap()
        .brother_tdrj()
        .unwrap();
    let mut f = [0u8; 32];
    f[0] = 0x80;
    f[1] = 0x20;
    f[2] = 0x42;
    f[3] = spec.series_code;
    f[4] = spec.model_code;
    f[5] = 0x30;
    f[10] = 102;
    f[11] = 0x4A;
    f[14] = 0x3F;
    f[15] = spec.capabilities.expected_mode_byte.unwrap_or(0);
    let status = brother_tdrj::parse_status(&f).unwrap();
    let mut cap = serde_json::to_value(&status).unwrap();
    cap["source"] = json!("brother_tdrj_status");
    cap["loaded_media"] = json!({"kind": "continuous", "sensor_reported": false});
    cap
}

fn fbpl_cap(model_name: &str) -> Value {
    let probe = brother_fbpl::FbplProbeStatus::from_immediate(
        brother_fbpl::FbplStatusSource::TcpImmediate,
        brother_fbpl::FbplImmediateStatus::decode(0x00),
        Some(model_name.to_owned()),
        None,
    );
    serde_json::to_value(&probe).unwrap()
}

fn vc500w_cap(cassette_type: &str) -> Value {
    let config_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<config>
  <model_name>VC-500W</model_name>
  <serial_number>TESTSN0042</serial_number>
  <fw_version_number>2025060100</fw_version_number>
  <wlan0_mac_address>02:00:00:00:00:42</wlan0_mac_address>
  <crossweb_dpi>313</crossweb_dpi>
  <maxprintsize>432</maxprintsize>
  <idle_off_timeout>60</idle_off_timeout>
  <user_speed>normal</user_speed>
  <tab_length_mm>10</tab_length_mm>
  <tracking_width_offset>0</tracking_width_offset>
  <fullcut_trim>-1</fullcut_trim>
  <kisscut_trim_lead>2</kisscut_trim_lead>
  <kisscut_trim_trail>-2</kisscut_trim_trail>
  <cutmode>full</cutmode>
  <brightness>0</brightness>
  <color_balance_red>0</color_balance_red>
  <color_balance_green>0</color_balance_green>
  <color_balance_blue>0</color_balance_blue>
  <media_feature>
    <cassette_type>{cassette_type}</cassette_type>
    <cassette_sn>CASS123456</cassette_sn>
    <width_inches>2.0</width_inches>
    <media_id>CZ1005001EXTRA</media_id>
    <media_length_initial>197</media_length_initial>
    <tape_lane_id>LANE1</tape_lane_id>
    <adhesive>standard</adhesive>
    <topcoat>gloss</topcoat>
  </media_feature>
  <media_modes>
    <media_mode><mode>vivid</mode><speed>0</speed><lpi>313</lpi></media_mode>
    <media_mode><mode>color</mode><speed>1</speed><lpi>313</lpi></media_mode>
  </media_modes>
</config>"#
    );
    let status_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<status>
  <print_state>IDLE</print_state>
  <print_job_stage>READY FOR PRINT</print_job_stage>
  <print_job_error>NONE</print_job_error>
  <remain>120</remain>
  <print_line>0</print_line>
  <print_num>0</print_num>
</status>"#;
    let cfg = brother_vc500w::parse_config_xml(config_xml.as_bytes()).unwrap();
    let status = brother_vc500w::parse_status_xml(status_xml.as_bytes()).unwrap();
    let mut cap = serde_json::to_value(&status).unwrap();
    cap["config"] = serde_json::to_value(&cfg).unwrap();
    cap
}

#[tokio::test]
async fn design_match_routes_special_shapes_and_center_hole_across_ql_ql2_pt_and_epson() {
    let h = Harness::new();

    // QL-820NWB with 58 mm CD round (22 mm center hole)
    let ql_cd = h.add_synced(
        json!({"name":"QL CD","manufacturer":"Brother","model":"QL-820NWB","adapter":"brother_ql","endpoint":"tcp://127.0.0.1:9101","enabled":true}),
        ql_cap("QL-820NWB", 0x4B, 58, 58, "58dia", false),
    );
    // QL-820NWB with 24 mm solid round (no center hole)
    let ql_round24 = h.add_synced(
        json!({"name":"QL 24dia","manufacturer":"Brother","model":"QL-820NWB","adapter":"brother_ql","endpoint":"tcp://127.0.0.1:9102","enabled":true}),
        ql_cap("QL-820NWB", 0x4B, 24, 24, "24dia", false),
    );
    // QL-2150NWB with wristband
    let ql2_band = h.add_synced(
        json!({"name":"QL2 Wristband","manufacturer":"Brother","model":"QL-2150NWB","adapter":"brother_ql2","endpoint":"tcp://127.0.0.1:9103","enabled":true}),
        ql2_cap("QL-2150NWB", 0x4B, 25, 254, "25x254wristband", false),
    );
    // QL-2150NWB with price tag
    let ql2_price = h.add_synced(
        json!({"name":"QL2 PriceTag","manufacturer":"Brother","model":"QL-2150NWB","adapter":"brother_ql2","endpoint":"tcp://127.0.0.1:9104","enabled":true}),
        ql2_cap("QL-2150NWB", 0x4B, 57, 26, "57x26pricetag", false),
    );
    // QL-2150NWB with glasses
    let ql2_glasses = h.add_synced(
        json!({"name":"QL2 Glasses","manufacturer":"Brother","model":"QL-2150NWB","adapter":"brother_ql2","endpoint":"tcp://127.0.0.1:9105","enabled":true}),
        ql2_cap("QL-2150NWB", 0x4B, 30, 18, "30x18glasses", false),
    );
    // QL-2150NWB with self-expiring badge
    let ql2_expire = h.add_synced(
        json!({"name":"QL2 SelfExpiring","manufacturer":"Brother","model":"QL-2150NWB","adapter":"brother_ql2","endpoint":"tcp://127.0.0.1:9106","enabled":true}),
        ql2_cap("QL-2150NWB", 0x4B, 47, 71, "47x71selfexpiring", false),
    );
    // PT-P900W with FLe 21x45 flag
    let pt_flag = h.add_synced(
        json!({"name":"PT Flag","manufacturer":"Brother","model":"PT-P900W","adapter":"brother_raster","endpoint":"tcp://127.0.0.1:9107","media_width_mm":21,"enabled":true}),
        brother_pt_cap(0x13, 21, 45),
    );
    // PT-P900W with HS 2:1 12 mm tube
    let pt_tube = h.add_synced(
        json!({"name":"PT Tube","manufacturer":"Brother","model":"PT-P900W","adapter":"brother_raster","endpoint":"tcp://127.0.0.1:9108","media_width_mm":12,"enabled":true}),
        brother_pt_cap(0x11, 12, 0),
    );
    // Epson LW-Z5000 with 24 mm self-laminating cable tape (TR=16)
    let epson_sl = h.add_synced(
        json!({"name":"Epson SL","manufacturer":"Epson","model":"LW-Z5000","adapter":"epson_labelworks","endpoint":"tcp://127.0.0.1:9109","media_width_mm":24,"enabled":true}),
        epson_cap("LW-Z5000", 24, 5, 16),
    );
    // Epson LW-Z5000 with 24 mm index folder tape (TR=17)
    let epson_folder = h.add_synced(
        json!({"name":"Epson Folder","manufacturer":"Epson","model":"LW-Z5000","adapter":"epson_labelworks","endpoint":"tcp://127.0.0.1:9110","media_width_mm":24,"enabled":true}),
        epson_cap("LW-Z5000", 24, 5, 17),
    );

    // 1. Generic ordinary rectangular design must NOT accidentally match any specialty stock above.
    let (code, res) = h
        .match_design(json!({"length_mm": 40, "height_mm": 12, "family": "ordinary"}))
        .await;
    assert_eq!(code, StatusCode::OK, "{res}");
    assert_eq!(res["selected_printer_id"], Value::Null, "{res}");

    // 2. Round with 22 mm center hole selects ONLY ql_cd (excludes ql_round24).
    let (code, res) = h
        .match_design(json!({
            "length_mm": 50,
            "height_mm": 50,
            "label_shape": {"kind": "round", "center_hole": {"diameter_mm": 22.0}}
        }))
        .await;
    assert_eq!(code, StatusCode::OK, "{res}");
    assert_eq!(res["selected_printer_id"], ql_cd.id, "{res}");

    // 3. Solid round without center hole selects ONLY ql_round24 (excludes ql_cd).
    let (code, res) = h
        .match_design(json!({
            "length_mm": 18,
            "height_mm": 18,
            "label_shape": {"kind": "round"}
        }))
        .await;
    assert_eq!(code, StatusCode::OK, "{res}");
    assert_eq!(res["selected_printer_id"], ql_round24.id, "{res}");

    // 4. Wristband, price_tag, glasses, self_expiring route to their exact QL2 printers.
    let (code, res) = h
        .match_design(json!({"length_mm": 100, "height_mm": 20, "media_shape": "wristband"}))
        .await;
    assert_eq!(code, StatusCode::OK, "{res}");
    assert_eq!(res["selected_printer_id"], ql2_band.id, "{res}");

    let (code, res) = h
        .match_design(json!({"length_mm": 20, "height_mm": 40, "media_shape": "price_tag"}))
        .await;
    assert_eq!(code, StatusCode::OK, "{res}");
    assert_eq!(res["selected_printer_id"], ql2_price.id, "{res}");

    let (code, res) = h
        .match_design(json!({"length_mm": 12, "height_mm": 20, "media_shape": "glasses"}))
        .await;
    assert_eq!(code, StatusCode::OK, "{res}");
    assert_eq!(res["selected_printer_id"], ql2_glasses.id, "{res}");

    let (code, res) = h
        .match_design(json!({"length_mm": 60, "height_mm": 40, "media_shape": "self_expiring"}))
        .await;
    assert_eq!(code, StatusCode::OK, "{res}");
    assert_eq!(res["selected_printer_id"], ql2_expire.id, "{res}");

    // 5. PT FLe flag, PT heat-shrink tube, Epson self-laminating, Epson folder route accurately.
    let (code, res) = h
        .match_design(json!({"length_mm": 34, "height_mm": 17, "media_shape": "flag"}))
        .await;
    assert_eq!(code, StatusCode::OK, "{res}");
    assert_eq!(res["selected_printer_id"], pt_flag.id, "{res}");

    let (code, res) = h
        .match_design(json!({"length_mm": 40, "height_mm": 8, "family": "tube"}))
        .await;
    assert_eq!(code, StatusCode::OK, "{res}");
    assert_eq!(res["selected_printer_id"], pt_tube.id, "{res}");

    let (code, res) = h
        .match_design(json!({"length_mm": 40, "height_mm": 16, "media_shape": "self_laminating"}))
        .await;
    assert_eq!(code, StatusCode::OK, "{res}");
    assert_eq!(res["selected_printer_id"], epson_sl.id, "{res}");

    let (code, res) = h
        .match_design(json!({"length_mm": 40, "height_mm": 16, "media_shape": "folder"}))
        .await;
    assert_eq!(code, StatusCode::OK, "{res}");
    assert_eq!(res["selected_printer_id"], epson_folder.id, "{res}");
}

#[tokio::test]
async fn design_match_supports_bicolor_full_color_tdrj_fbpl_rfid_and_rejects_bad_inputs() {
    let h = Harness::new();

    // QL-820NWB with 62 mm black/red roll (DK-2251)
    let ql_bi = h.add_synced(
        json!({"name":"QL Bicolor","manufacturer":"Brother","model":"QL-820NWB","adapter":"brother_ql","endpoint":"tcp://127.0.0.1:9121","enabled":true}),
        ql_cap("QL-820NWB", 0x4A, 62, 0, "62", true),
    );
    // VC-500W with 50 mm CZ-1005 full-color roll
    let vc = h.add_synced(
        json!({"name":"VC-500W","manufacturer":"Brother","model":"VC-500W","adapter":"brother_vc500w","endpoint":"tcp://127.0.0.1:9100","enabled":true}),
        vc500w_cap("2"),
    );
    // TD-4420DN (continuous & custom synthesis)
    let td = h.add_synced(
        json!({"name":"TD-4420DN","manufacturer":"Brother","model":"TD-4420DN","adapter":"brother_tdrj","endpoint":"tcp://127.0.0.1:9122","enabled":true}),
        tdrj_cap("TD-4420DN"),
    );
    // FBPL non-RFID (TJ-4021TN) & RFID (TJ-4021TNR)
    let fb_plain = h.add_synced(
        json!({"name":"TJ Plain","manufacturer":"Brother","model":"TJ-4021TN","adapter":"brother_fbpl","endpoint":"tcp://127.0.0.1:9123","enabled":true}),
        fbpl_cap("TJ-4021TN"),
    );
    let fb_rfid = h.add_synced(
        json!({"name":"TJ RFID","manufacturer":"Brother","model":"TJ-4021TNR","adapter":"brother_fbpl","endpoint":"tcp://127.0.0.1:9124","enabled":true}),
        fbpl_cap("TJ-4021TNR"),
    );

    // 1. Bicolor routes to QL-820NWB with two_color enabled.
    let (code, res) = h
        .match_design(json!({
            "length_mm": 80,
            "height_mm": 50,
            "color_mode": "bicolor_black_red"
        }))
        .await;
    assert_eq!(code, StatusCode::OK, "{res}");
    assert_eq!(res["selected_printer_id"], ql_bi.id, "{res}");
    let cand = res["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["printer_id"] == ql_bi.id)
        .unwrap();
    assert_eq!(cand["settings"]["two_color"], true);

    // 2. Full color routes ONLY to VC-500W.
    let (code, res) = h
        .match_design(json!({
            "length_mm": 80,
            "height_mm": 40,
            "color_mode": "full_color"
        }))
        .await;
    assert_eq!(code, StatusCode::OK, "{res}");
    assert_eq!(res["selected_printer_id"], vc.id, "{res}");

    // 3. Explicit monochrome excludes VC-500W.
    let (code, res) = h
        .match_design(json!({
            "length_mm": 80,
            "height_mm": 40,
            "color_mode": "monochrome"
        }))
        .await;
    assert_eq!(code, StatusCode::OK, "{res}");
    let vc_row = res["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["printer_id"] == vc.id)
        .unwrap();
    assert_eq!(vc_row["eligible"], false, "{vc_row}");

    // 4. RFID requirement routes ONLY to TJ-4021TNR and rejects non-RFID TJ-4021TN.
    let (code, res) = h
        .match_design(json!({
            "length_mm": 50,
            "height_mm": 40,
            "require_rfid": true
        }))
        .await;
    assert_eq!(code, StatusCode::OK, "{res}");
    assert_eq!(res["selected_printer_id"], fb_rfid.id, "{res}");
    let plain_row = res["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["printer_id"] == fb_plain.id)
        .unwrap();
    assert_eq!(plain_row["eligible"], false, "{plain_row}");

    // 5. RFID pitch violation (length 10 mm + 3 mm gap < 15.875 mm) rejects even RFID printer.
    let (code, res) = h
        .match_design(json!({
            "length_mm": 10,
            "height_mm": 40,
            "require_rfid": true
        }))
        .await;
    assert_eq!(code, StatusCode::OK, "{res}");
    assert_eq!(res["selected_printer_id"], Value::Null, "{res}");

    // 6. Wide 90 mm rectangular die-cut matches TD-4420DN and FBPL.
    let (code, res) = h
        .match_design(json!({
            "length_mm": 50,
            "height_mm": 90,
            "media_shape": "rectangular"
        }))
        .await;
    assert_eq!(code, StatusCode::OK, "{res}");
    let eligible_ids: Vec<&str> = res["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["eligible"] == true)
        .filter_map(|c| c["printer_id"].as_str())
        .collect();
    assert!(eligible_ids.contains(&td.id.as_str()), "{res}");
    assert!(eligible_ids.contains(&fb_plain.id.as_str()), "{res}");

    // 7. Conflicting media_shape + label_shape and malformed label_shape return 400.
    let (code, _) = h
        .match_design(json!({
            "length_mm": 40,
            "height_mm": 40,
            "media_shape": "round",
            "label_shape": {"kind": "oval"}
        }))
        .await;
    assert_eq!(code, StatusCode::BAD_REQUEST);

    let (code, _) = h
        .match_design(json!({
            "length_mm": 40,
            "height_mm": 40,
            "label_shape": {"kind": "round", "center_hole": {"diameter_mm": 0}}
        }))
        .await;
    assert_eq!(code, StatusCode::BAD_REQUEST);
}
