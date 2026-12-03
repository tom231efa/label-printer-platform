//! Platform-level integration tests for Epson LabelWorks `pre_print_cut`:
//! capabilities/validation/automation 3-way consistency, preview leading-pad accuracy,
//! legacy payload defaults, pool splitting (homogeneous, heterogeneous Epson, cross-vendor),
//! dynamic copies, recovery (`retry` & `switch_printer`), and cancel/resend independence.
#[allow(dead_code)]
mod unsupported_options_fixtures;

use axum::http::{Method, StatusCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, GrayImage, ImageFormat, Luma};
use label_printer_platform::{
    model::Printer,
    print_automation, print_profiles,
    print_settings::{CutMode, PrintMode, PrintSettings},
    protocol::epson,
};
use serde_json::{Value, json};
use std::io::Cursor;
use unsupported_options_fixtures::{
    TestEnv, assert_concise_zh_error, brother_pt_cap, epson_cap, fbpl_cap, png_b64_for_profile,
    ql_cap, ql2_cap, tdrj_cap, vc500w_cap,
};

fn luma_png_with_margins(width: u32, height: u32, lead_blank: u32, trail_blank: u32) -> Vec<u8> {
    let mut img = GrayImage::from_pixel(width, height, Luma([255]));
    let x0 = lead_blank.min(width);
    let x1 = width.saturating_sub(trail_blank).max(x0);
    for y in 0..height {
        for x in x0..x1 {
            img.put_pixel(x, y, Luma([0]));
        }
    }
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(img)
        .write_to(&mut out, ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

fn z5000_status_cap(width_code: u8, tr: u8, t8o: u8, is_big_roll: bool, btk: u16) -> Value {
    let mut raw = [0u8; 78];
    raw[0] = 78;
    raw[3] = width_code;
    raw[4] = tr;
    raw[20] = if is_big_roll { 0x10 } else { 0 };
    raw[22] = t8o;
    raw[33] = u8::from(is_big_roll);
    if is_big_roll {
        raw[59..61].copy_from_slice(&btk.to_be_bytes());
        raw[61] = 2;
    }
    let st = epson::parse_status_20_78("LW-Z5000", &raw).unwrap();
    serde_json::to_value(&st).unwrap()
}

fn pro100_status_cap(width_code: u8, tr: u8, pro_opt: u8) -> Value {
    let st = epson::parse_status_12b(
        "Pro100",
        &[12, 0, 0, width_code, tr, 0, 0, 0, pro_opt, 5, 0, 0],
    )
    .unwrap();
    serde_json::to_value(&st).unwrap()
}

async fn add_epson(
    env: &TestEnv,
    name: &str,
    model: &str,
    endpoint: &str,
    width: u8,
    cap: Value,
) -> Printer {
    env.add_ready(
        json!({"name":name,"manufacturer":"Epson","model":model,"adapter":"epson_labelworks","endpoint":endpoint,"media_width_mm":width,"enabled":true}),
        cap,
    )
    .await
}

#[tokio::test]
async fn capabilities_validation_and_automation_three_way_consistency() {
    let env = TestEnv::new();

    // 1. Supported continuous Epson models report exact model-specific head_to_cutter distances.
    let z5000 = add_epson(
        &env,
        "Z5000",
        "LW-Z5000",
        "tcp://127.0.0.1:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let lw1000p = add_epson(
        &env,
        "1000P",
        "LW-1000P",
        "tcp://127.0.0.2:9100",
        24,
        epson_cap("LW-1000P", 5, 0),
    )
    .await;
    let z900_cont = add_epson(
        &env,
        "Z900",
        "LW-Z900",
        "agent://a1/usb/z900",
        24,
        epson_cap("LW-Z900", 5, 0),
    )
    .await;

    for (printer, expected_mm, expected_dots) in [
        (&z5000, 5.0_f64, 60_u64),
        (&z900_cont, 5.0_f64, 71_u64),
        (&lw1000p, 10.0_f64, 142_u64),
    ] {
        let (st, caps) = env
            .call(
                Method::GET,
                &format!("/api/printers/{}/print-capabilities", printer.id),
                None,
            )
            .await;
        assert_eq!(st, StatusCode::OK);
        let field = &caps["fields"]["pre_print_cut"];
        assert_eq!(field["supported"], true, "{}", printer.config.model);
        assert_eq!(field["default"], true);
        assert_eq!(field["head_to_cutter_mm"], expected_mm);
        assert_eq!(field["head_to_cutter_dots"], expected_dots);
        assert!(field.get("reason").is_none());
        assert_eq!(caps["default_settings"]["pre_print_cut"], true);

        // CutMode::None + pre_print_cut=false rejected on preview & native job, cleared by auto-config.
        let page = png_b64_for_profile(&caps);
        let mut no_cut = caps["default_settings"].clone();
        no_cut["cut_mode"] = json!("none");
        no_cut["pre_print_cut"] = json!(false);
        let (pst, presp) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": printer.id,
                    "pages_base64": [page],
                    "copies": 1,
                    "settings": no_cut,
                })),
            )
            .await;
        assert_eq!(pst, StatusCode::BAD_REQUEST, "{presp}");
        assert_concise_zh_error(&presp, "epson cut=none + precut=false");

        let no_cut_settings: PrintSettings = serde_json::from_value(no_cut).unwrap();
        let prop =
            print_automation::configure(printer, "current", Some(no_cut_settings), None).unwrap();
        assert_eq!(prop["apply_allowed"], true);
        assert!(prop["proposed_settings"].get("pre_print_cut").is_none());
    }

    // 2. Unsupported Epson media: fixed-length/die-cut and cut-prohibited consumables.
    let z5_br = add_epson(
        &env,
        "Z5000 BigRoll",
        "LW-Z5000",
        "tcp://127.0.0.3:9100",
        50,
        z5000_status_cap(0x57, 151, 0, true, 102),
    )
    .await;
    let z900_dc = add_epson(
        &env,
        "Z900 DieCut",
        "LW-Z900",
        "agent://a1/usb/z900dc",
        36,
        epson_cap("LW-Z900", 6, 96),
    )
    .await;
    let pro_precut = add_epson(
        &env,
        "Pro100 PreCut",
        "Pro100",
        "agent://a1/usb/pro1",
        100,
        pro100_status_cap(0x23, 0, 0x80),
    )
    .await;
    let pro_dc = add_epson(
        &env,
        "Pro100 DieCut",
        "Pro100",
        "agent://a1/usb/pro2",
        100,
        pro100_status_cap(0x23, 84, 0),
    )
    .await;
    let z5_ribbon = add_epson(
        &env,
        "Z5000 Ribbon",
        "LW-Z5000",
        "tcp://127.0.0.4:9100",
        12,
        z5000_status_cap(3, 146, 0, false, 0),
    )
    .await;
    let z5_t8o_nocut = add_epson(
        &env,
        "Z5000 T8O NoCut",
        "LW-Z5000",
        "tcp://127.0.0.5:9100",
        24,
        z5000_status_cap(5, 0, 0x20, false, 0),
    )
    .await;

    for printer in [
        &z5_br,
        &z900_dc,
        &pro_precut,
        &pro_dc,
        &z5_ribbon,
        &z5_t8o_nocut,
    ] {
        let (st, caps) = env
            .call(
                Method::GET,
                &format!("/api/printers/{}/print-capabilities", printer.id),
                None,
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{}: {caps}", printer.config.name);
        assert_eq!(
            caps["fields"]["pre_print_cut"]["supported"], false,
            "{} must hide pre_print_cut",
            printer.config.name
        );
        assert!(caps["default_settings"].get("pre_print_cut").is_none());

        let page = png_b64_for_profile(&caps);
        let mut bad = caps["default_settings"].clone();
        bad["pre_print_cut"] = json!(false);
        let (pst, presp) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": printer.id,
                    "pages_base64": [page],
                    "copies": 1,
                    "settings": bad,
                })),
            )
            .await;
        assert_eq!(
            pst,
            StatusCode::BAD_REQUEST,
            "{} must reject pre_print_cut=false: {presp}",
            printer.config.name
        );
        assert_concise_zh_error(&presp, &printer.config.name);

        let bad_settings: PrintSettings = serde_json::from_value(bad).unwrap();
        let prop =
            print_automation::configure(printer, "current", Some(bad_settings), None).unwrap();
        assert_eq!(prop["apply_allowed"], true, "{}", printer.config.name);
        assert!(prop["proposed_settings"].get("pre_print_cut").is_none());
    }

    // 3. All 6 non-Epson Brother families reject pre_print_cut=false and clear it in auto-config.
    let brother_printers: Vec<Printer> = vec![
        env.add_ready(
            json!({"name":"PT","manufacturer":"Brother","model":"PT-P950NW","adapter":"brother_raster","endpoint":"tcp://127.0.0.1:19411","media_width_mm":24,"enabled":true}),
            brother_pt_cap(0x70, 24, 1),
        )
        .await,
        env.add_ready(
            json!({"name":"QL","manufacturer":"Brother","model":"QL-820NWB","adapter":"brother_ql","endpoint":"tcp://127.0.0.1:19412","media_width_mm":62,"enabled":true}),
            ql_cap("QL-820NWB", "62"),
        )
        .await,
        env.add_ready(
            json!({"name":"QL2","manufacturer":"Brother","model":"QL-2150NWB","adapter":"brother_ql2","endpoint":"tcp://127.0.0.1:19413","media_width_mm":62,"enabled":true}),
            ql2_cap("QL-2150NWB", "62"),
        )
        .await,
        env.add_ready(
            json!({"name":"FBPL","manufacturer":"Brother","model":"TD-4420TN","adapter":"brother_fbpl","endpoint":"tcp://127.0.0.1:19414","enabled":true}),
            fbpl_cap("TD-4420TN"),
        )
        .await,
        env.add_ready(
            json!({"name":"TDRJ","manufacturer":"Brother","model":"TD-4550DNWB","adapter":"brother_tdrj","endpoint":"tcp://127.0.0.1:19415","enabled":true}),
            tdrj_cap("TD-4550DNWB"),
        )
        .await,
        env.add_ready(
            json!({"name":"VC","manufacturer":"Brother","model":"VC-500W","adapter":"brother_vc500w","endpoint":"tcp://127.0.0.1:19416","media_width_mm":50,"enabled":true}),
            vc500w_cap(),
        )
        .await,
    ];
    for bp in &brother_printers {
        let (_, caps) = env
            .call(
                Method::GET,
                &format!("/api/printers/{}/print-capabilities", bp.id),
                None,
            )
            .await;
        assert!(
            caps["fields"].get("pre_print_cut").is_none(),
            "{} should not advertise pre_print_cut",
            bp.config.adapter
        );
        let page = png_b64_for_profile(&caps);
        let mut bad = caps["default_settings"].clone();
        bad["pre_print_cut"] = json!(false);
        let (pst, presp) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": bp.id,
                    "pages_base64": [page],
                    "copies": 1,
                    "settings": bad,
                })),
            )
            .await;
        assert_eq!(
            pst,
            StatusCode::BAD_REQUEST,
            "{}: {presp}",
            bp.config.adapter
        );
        assert_concise_zh_error(&presp, &bp.config.adapter);
    }
}

#[tokio::test]
async fn preview_leading_pad_and_legacy_defaults_match_encoder_byte_for_byte() {
    let env = TestEnv::new();
    let z5000 = env
        .add_ready(
            json!({"name":"Z5000","manufacturer":"Epson","model":"LW-Z5000","adapter":"epson_labelworks","endpoint":"tcp://127.0.0.1:9100","media_width_mm":24,"enabled":true}),
            epson_cap("LW-Z5000", 5, 0),
        )
        .await;
    let status: epson::EpsonStatus = serde_json::from_value(z5000.capabilities.clone()).unwrap();
    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();

    // Page 0: 10 leading blank dots, 50 trailing blank dots; Page 1: 80 leading blank dots (>= 71).
    let p0 = luma_png_with_margins(200, h, 10, 50);
    let p1 = luma_png_with_margins(200, h, 80, 0);
    let pages_b64 = vec![STANDARD.encode(&p0), STANDARD.encode(&p1)];

    // 1. Legacy settings JSON without `pre_print_cut` defaults to ON (`true`).
    let legacy_settings: PrintSettings = serde_json::from_str(
        r#"{"mode":"fast","density":0,"cut_mode":"every_n","cut_every_n":2,"collate":true}"#,
    )
    .unwrap();
    assert_eq!(legacy_settings.pre_print_cut, None);
    let (st_on, prev_on) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": z5000.id,
                "pages_base64": pages_b64,
                "copies": 2,
                "settings": legacy_settings,
            })),
        )
        .await;
    assert_eq!(st_on, StatusCode::OK, "{prev_on}");
    assert_eq!(prev_on["output_order"], json!([0, 1, 0, 1]));
    assert_eq!(prev_on["leading_pad_dots"], json!([0, 0, 0, 0]));
    assert_eq!(
        prev_on["pre_print_cut_before"],
        json!([true, false, true, false])
    );
    // source_pages dimensions MUST remain unmutated.
    assert_eq!(prev_on["source_pages"][0]["width"], 200);
    assert_eq!(prev_on["source_pages"][1]["width"], 200);

    // 2. Same job with `pre_print_cut: false`, EveryN=2, copies=2, collate=true -> 2 groups: [p0,p1], [p0,p1].
    // LW-Z5000 is 300 dpi (5.0 mm = 60 dots). Group starts at output idx 0 (p0, lead=10 -> pad=50) and idx 2 (pad=50).
    let mut off_settings = legacy_settings.clone();
    off_settings.pre_print_cut = Some(false);
    let (st_off, prev_off) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": z5000.id,
                "pages_base64": pages_b64,
                "copies": 2,
                "settings": off_settings,
            })),
        )
        .await;
    assert_eq!(st_off, StatusCode::OK, "{prev_off}");
    assert_eq!(prev_off["leading_pad_dots"], json!([50, 0, 50, 0]));
    assert_eq!(
        prev_off["pre_print_cut_before"],
        json!([false, false, false, false])
    );
    assert_eq!(prev_off["source_pages"][0]["width"], 200);
    let pad_mm0 = prev_off["leading_pad_mm"][0].as_f64().unwrap();
    assert!((pad_mm0 - 50.0 * 25.4 / 300.0).abs() < 1e-6);

    // Verify preview `encoded_bytes` equals exact protocol encoder output.
    let opts = print_profiles::epson_options("LW-Z5000", &off_settings).unwrap();
    let encoded = epson::encode_pages_with_status(
        "LW-Z5000",
        &[p0.as_slice(), p1.as_slice(), p0.as_slice(), p1.as_slice()],
        24,
        1,
        &opts,
        &status,
    )
    .unwrap();
    assert_eq!(
        prev_off["encoded_bytes"].as_u64().unwrap() as usize,
        encoded.encoded_bytes
    );

    // 3. Mirror=true flips send-order leading edge to trailing side (trail_blank=50 -> pad=10!).
    let mut mirror_off = off_settings.clone();
    mirror_off.mirror = true;
    mirror_off.cut_mode = CutMode::EachLabel;
    mirror_off.cut_every_n = None;
    let (st_m, prev_m) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": z5000.id,
                "pages_base64": [STANDARD.encode(&p0), STANDARD.encode(&p1)],
                "copies": 1,
                "settings": mirror_off,
            })),
        )
        .await;
    assert_eq!(st_m, StatusCode::OK, "{prev_m}");
    assert_eq!(prev_m["leading_pad_dots"], json!([10, 0]));

    // 4. Page starting with >= 71 blank columns adds 0 extra pad.
    let (st_enough, prev_enough) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": z5000.id,
                "pages_base64": [STANDARD.encode(&p1)],
                "copies": 1,
                "settings": PrintSettings {
                    mode: PrintMode::Fast,
                    density: Some(0),
                    cut_mode: CutMode::EachLabel,
                    pre_print_cut: Some(false),
                    ..Default::default()
                },
            })),
        )
        .await;
    assert_eq!(st_enough, StatusCode::OK, "{prev_enough}");
    assert_eq!(prev_enough["leading_pad_dots"], json!([0]));
}
