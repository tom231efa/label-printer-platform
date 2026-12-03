//! Integration tests for Epson `pre_print_cut` explicit submission validation,
//! capability/validation/automation 3-way consistency, manual media choices, and custom-length
//! continuous tape support.
#[allow(dead_code)]
mod unsupported_options_fixtures;

use axum::http::{Method, StatusCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, GrayImage, ImageFormat, Luma};
use label_printer_platform::{model::Printer, protocol::epson};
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
async fn explicit_pre_print_cut_true_or_false_rejected_on_all_unsupported_endpoints_and_media() {
    let env = TestEnv::new();
    let z5_std = add_epson(
        &env,
        "Z5000 Std",
        "LW-Z5000",
        "tcp://127.0.0.10:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let z5_br = add_epson(
        &env,
        "Z5000 BigRoll",
        "LW-Z5000",
        "tcp://127.0.0.11:9100",
        50,
        z5000_status_cap(0x57, 151, 0, true, 102),
    )
    .await;
    let z900_dc = add_epson(
        &env,
        "Z900 DieCut",
        "LW-Z900",
        "agent://test_agent/usb/z900-dc-explicit",
        36,
        epson_cap("LW-Z900", 6, 96),
    )
    .await;
    let pro_precut = add_epson(
        &env,
        "Pro100 PreCut",
        "Pro100",
        "agent://test_agent/usb/pro100-precut-explicit",
        100,
        pro100_status_cap(0x23, 0, 0x80),
    )
    .await;
    let pro_dc = add_epson(
        &env,
        "Pro100 DieCut",
        "Pro100",
        "agent://test_agent/usb/pro100-dc-explicit",
        100,
        pro100_status_cap(0x23, 84, 0),
    )
    .await;
    let z5_ribbon = add_epson(
        &env,
        "Z5000 Ribbon",
        "LW-Z5000",
        "tcp://127.0.0.12:9100",
        12,
        z5000_status_cap(3, 146, 0, false, 0),
    )
    .await;
    let z5_t8o_nocut = add_epson(
        &env,
        "Z5000 T8O NoCut",
        "LW-Z5000",
        "tcp://127.0.0.13:9100",
        24,
        z5000_status_cap(5, 0, 0x20, false, 0),
    )
    .await;
    let pt = env
        .add_ready(
            json!({"name":"PT","manufacturer":"Brother","model":"PT-P950NW","adapter":"brother_raster","endpoint":"tcp://127.0.0.1:19421","media_width_mm":24,"enabled":true}),
            brother_pt_cap(0x70, 24, 1),
        )
        .await;
    let ql = env
        .add_ready(
            json!({"name":"QL","manufacturer":"Brother","model":"QL-820NWB","adapter":"brother_ql","endpoint":"tcp://127.0.0.1:19422","media_width_mm":62,"enabled":true}),
            ql_cap("QL-820NWB", "62"),
        )
        .await;
    let ql2 = env
        .add_ready(
            json!({"name":"QL2","manufacturer":"Brother","model":"QL-2150NWB","adapter":"brother_ql2","endpoint":"tcp://127.0.0.1:19423","media_width_mm":62,"enabled":true}),
            ql2_cap("QL-2150NWB", "62"),
        )
        .await;
    let fbpl = env
        .add_ready(
            json!({"name":"FBPL","manufacturer":"Brother","model":"TD-4420TN","adapter":"brother_fbpl","endpoint":"tcp://127.0.0.1:19424","enabled":true}),
            fbpl_cap("TD-4420TN"),
        )
        .await;
    let tdrj = env
        .add_ready(
            json!({"name":"TDRJ","manufacturer":"Brother","model":"TD-4550DNWB","adapter":"brother_tdrj","endpoint":"tcp://127.0.0.1:19425","enabled":true}),
            tdrj_cap("TD-4550DNWB"),
        )
        .await;
    let vc = env
        .add_ready(
            json!({"name":"VC","manufacturer":"Brother","model":"VC-500W","adapter":"brother_vc500w","endpoint":"tcp://127.0.0.1:19426","media_width_mm":50,"enabled":true}),
            vc500w_cap(),
        )
        .await;

    let mut seq = 0usize;
    for printer in [
        &pt,
        &ql,
        &ql2,
        &fbpl,
        &tdrj,
        &vc,
        &z5_br,
        &z900_dc,
        &pro_precut,
        &pro_dc,
        &z5_ribbon,
        &z5_t8o_nocut,
    ] {
        let (_, caps) = env
            .call(
                Method::GET,
                &format!("/api/printers/{}/print-capabilities", printer.id),
                None,
            )
            .await;
        let page = png_b64_for_profile(&caps);
        let mut clean = caps["default_settings"].clone();
        clean.as_object_mut().unwrap().remove("pre_print_cut");
        let (ok_pst, ok_prev) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": printer.id,
                    "pages_base64": [page],
                    "copies": 1,
                    "settings": clean,
                })),
            )
            .await;
        assert_eq!(
            ok_pst,
            StatusCode::OK,
            "{} omitted preview failed: {ok_prev}",
            printer.config.name
        );

        seq += 1;
        let (ok_jst, ok_job) = env
            .call(
                Method::POST,
                "/api/jobs/native",
                Some(json!({
                    "printer_id": printer.id,
                    "name": format!("Omitted {}", printer.config.name),
                    "pages_base64": [page],
                    "copies": 1,
                    "settings": clean,
                    "media_signature": ok_prev["media_signature"],
                    "target_fingerprint": ok_prev["target_fingerprint"],
                    "idempotency_key": format!("precut-omitted-{seq}"),
                })),
            )
            .await;
        assert_eq!(
            ok_jst,
            StatusCode::CREATED,
            "{} omitted jobs/native failed: {ok_job}",
            printer.config.name
        );

        for explicit_val in [true, false] {
            let mut bad = clean.clone();
            bad["pre_print_cut"] = json!(explicit_val);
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
                "{} preview must reject explicit pre_print_cut={explicit_val}: {presp}",
                printer.config.name
            );
            assert_concise_zh_error(
                &presp,
                &format!("{} preview {explicit_val}", printer.config.name),
            );

            seq += 1;
            let (jst, jresp) = env
                .call(
                    Method::POST,
                    "/api/jobs/native",
                    Some(json!({
                        "printer_id": printer.id,
                        "name": format!("Explicit {explicit_val}"),
                        "pages_base64": [page],
                        "copies": 1,
                        "settings": bad,
                        "media_signature": ok_prev["media_signature"],
                        "target_fingerprint": ok_prev["target_fingerprint"],
                        "idempotency_key": format!("precut-explicit-{seq}"),
                    })),
                )
                .await;
            assert_eq!(
                jst,
                StatusCode::BAD_REQUEST,
                "{} jobs/native must reject explicit pre_print_cut={explicit_val}: {jresp}",
                printer.config.name
            );
            assert_concise_zh_error(
                &jresp,
                &format!("{} jobs/native {explicit_val}", printer.config.name),
            );

            let (cst, cresp) = env
                .call(
                    Method::POST,
                    &format!("/api/printers/{}/print-configuration", printer.id),
                    Some(json!({
                        "source": "current",
                        "settings": bad,
                    })),
                )
                .await;
            assert_eq!(
                cst,
                StatusCode::OK,
                "{} auto-config failed: {cresp}",
                printer.config.name
            );
            assert!(
                cresp["proposed_settings"].get("pre_print_cut").is_none(),
                "{} auto-config must clear pre_print_cut={explicit_val}: {cresp}",
                printer.config.name
            );
        }
    }

    // 2. Epson continuous tape with `cut_mode = none`: omitted succeeds; explicit true/false both 400; auto-config clears.
    let (_, z5_caps) = env
        .call(
            Method::GET,
            &format!("/api/printers/{}/print-capabilities", z5_std.id),
            None,
        )
        .await;
    let z5_page = png_b64_for_profile(&z5_caps);
    let mut none_clean = z5_caps["default_settings"].clone();
    none_clean["cut_mode"] = json!("none");
    none_clean.as_object_mut().unwrap().remove("pre_print_cut");
    let (ok_pst, ok_prev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": z5_std.id,
                "pages_base64": [z5_page],
                "copies": 1,
                "settings": none_clean,
            })),
        )
        .await;
    assert_eq!(
        ok_pst,
        StatusCode::OK,
        "cut_mode=none omitted preview: {ok_prev}"
    );
    for explicit_val in [true, false] {
        let mut bad = none_clean.clone();
        bad["pre_print_cut"] = json!(explicit_val);
        let (pst, presp) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": z5_std.id,
                    "pages_base64": [z5_page],
                    "copies": 1,
                    "settings": bad,
                })),
            )
            .await;
        assert_eq!(
            pst,
            StatusCode::BAD_REQUEST,
            "Epson cut_mode=none preview must reject pre_print_cut={explicit_val}: {presp}"
        );
        seq += 1;
        let (jst, jresp) = env
            .call(
                Method::POST,
                "/api/jobs/native",
                Some(json!({
                    "printer_id": z5_std.id,
                    "name": format!("CutNone {explicit_val}"),
                    "pages_base64": [z5_page],
                    "copies": 1,
                    "settings": bad,
                    "media_signature": ok_prev["media_signature"],
                    "target_fingerprint": ok_prev["target_fingerprint"],
                    "idempotency_key": format!("precut-none-{seq}"),
                })),
            )
            .await;
        assert_eq!(
            jst,
            StatusCode::BAD_REQUEST,
            "Epson cut_mode=none jobs/native must reject pre_print_cut={explicit_val}: {jresp}"
        );
        let (cst, cresp) = env
            .call(
                Method::POST,
                &format!("/api/printers/{}/print-configuration", z5_std.id),
                Some(json!({ "source": "current", "settings": bad })),
            )
            .await;
        assert_eq!(cst, StatusCode::OK);
        assert!(cresp["proposed_settings"].get("pre_print_cut").is_none());
    }

    // 3. Capabilities `expected_media_type.values` report `pre_print_cut_supported` matching validation & auto-config;
    //    manually selecting forbidden media (146) or die-cut (151) on standard-loaded printer rejects explicit true/false.
    let choices = z5_caps["fields"]["expected_media_type"]["values"]
        .as_array()
        .unwrap();
    let choice_flag = |code: u64| {
        choices
            .iter()
            .find(|c| c["value"].as_u64() == Some(code))
            .and_then(|c| c["pre_print_cut_supported"].as_bool())
    };
    assert_eq!(choice_flag(0), Some(true));
    assert_eq!(choice_flag(16), Some(true));
    assert_eq!(choice_flag(146), Some(false));
    assert_eq!(choice_flag(151), Some(false));

    for manual_code in [146u8, 151u8] {
        for explicit_val in [true, false] {
            let mut bad = z5_caps["default_settings"].clone();
            bad["expected_media_type"] = json!(manual_code);
            bad["pre_print_cut"] = json!(explicit_val);
            let (pst, presp) = env
                .call(
                    Method::POST,
                    "/api/print/preview",
                    Some(json!({
                        "printer_id": z5_std.id,
                        "pages_base64": [z5_page],
                        "copies": 1,
                        "settings": bad,
                    })),
                )
                .await;
            assert_eq!(
                pst,
                StatusCode::BAD_REQUEST,
                "manual media {manual_code} with pre_print_cut={explicit_val} must be rejected: {presp}"
            );
            let (cst, cresp) = env
                .call(
                    Method::POST,
                    &format!("/api/printers/{}/print-configuration", z5_std.id),
                    Some(json!({ "source": "current", "settings": bad })),
                )
                .await;
            assert_eq!(cst, StatusCode::OK);
            assert!(
                cresp["proposed_settings"].get("pre_print_cut").is_none(),
                "auto-config must clear pre_print_cut for manual media {manual_code}: {cresp}"
            );
        }
    }

    // 4. User-specified length on continuous tape (e.g. 40 mm = 472 dots at 300 dpi) STILL allows leading pad!
    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();
    let custom_len_page = luma_png_with_margins(472, h, 10, 0);
    let (cst, cprev) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": z5_std.id,
                "pages_base64": [STANDARD.encode(&custom_len_page)],
                "copies": 1,
                "settings": {
                    "mode": "fast",
                    "density": 0,
                    "cut_mode": "each_label",
                    "pre_print_cut": false,
                },
            })),
        )
        .await;
    assert_eq!(
        cst,
        StatusCode::OK,
        "custom length continuous tape: {cprev}"
    );
    assert_eq!(cprev["leading_pad_dots"], json!([50]));
}

#[tokio::test]
async fn pre_print_cut_before_follows_send_order_leading_blank_and_matches_off_when_bytes_identical()
 {
    let env = TestEnv::new();
    let z5_std = add_epson(
        &env,
        "Z5000 Std Badge",
        "LW-Z5000",
        "tcp://127.0.0.20:9100",
        24,
        epson_cap("LW-Z5000", 5, 0),
    )
    .await;
    let z5_selflam = add_epson(
        &env,
        "Z5000 SelfLam",
        "LW-Z5000",
        "tcp://127.0.0.21:9100",
        24,
        epson_cap("LW-Z5000", 5, 16),
    )
    .await;
    let st_std: epson::EpsonStatus = serde_json::from_value(z5_std.capabilities.clone()).unwrap();
    let st_lam: epson::EpsonStatus =
        serde_json::from_value(z5_selflam.capabilities.clone()).unwrap();
    let h = epson::printable_height(epson::profile("LW-Z5000").unwrap(), 24).unwrap();

    // Case A: 100 leading blank dots (>= 60 head-to-cutter). ON and OFF emit identical bytes and neither triggers pre-cut.
    let enough_png = luma_png_with_margins(240, h, 100, 0);
    let opts_on = epson::options::EpsonOptions::default();
    let opts_off = epson::options::EpsonOptions {
        pre_print_cut: false,
        ..Default::default()
    };
    let enc_on =
        epson::encode_pages_with_status("LW-Z5000", &[&enough_png], 24, 1, &opts_on, &st_std)
            .unwrap();
    let enc_off =
        epson::encode_pages_with_status("LW-Z5000", &[&enough_png], 24, 1, &opts_off, &st_std)
            .unwrap();
    assert_eq!(enc_on.groups[0].data, enc_off.groups[0].data);
    assert_eq!(enc_on.pre_print_cut_before, vec![false]);
    assert_eq!(enc_off.pre_print_cut_before, vec![false]);

    for flag in [true, false] {
        let (st, resp) = env
            .call(
                Method::POST,
                "/api/print/preview",
                Some(json!({
                    "printer_id": z5_std.id,
                    "pages_base64": [STANDARD.encode(&enough_png)],
                    "copies": 1,
                    "settings": { "mode": "fast", "density": 0, "cut_mode": "each_label", "pre_print_cut": flag },
                })),
            )
            .await;
        assert_eq!(st, StatusCode::OK, "flag={flag}: {resp}");
        assert_eq!(resp["leading_pad_dots"], json!([0]), "flag={flag}");
        assert_eq!(
            resp["pre_print_cut_before"],
            json!([false]),
            "flag={flag} must not mark pre-cut when leading blank >= head-to-cutter"
        );
    }

    // Case B: Asymmetric margins (lead=10 < 60, trail=80 >= 60). Mirror flips send-order leading edge.
    let asym_png = luma_png_with_margins(240, h, 10, 80);
    let (_, prev_normal) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": z5_std.id,
                "pages_base64": [STANDARD.encode(&asym_png)],
                "copies": 1,
                "settings": { "mode": "fast", "density": 0, "cut_mode": "each_label", "mirror": false, "pre_print_cut": true },
            })),
        )
        .await;
    assert_eq!(prev_normal["pre_print_cut_before"], json!([true]));

    let (_, prev_mirror) = env
        .call(
            Method::POST,
            "/api/print/preview",
            Some(json!({
                "printer_id": z5_std.id,
                "pages_base64": [STANDARD.encode(&asym_png)],
                "copies": 1,
                "settings": { "mode": "fast", "density": 0, "cut_mode": "each_label", "mirror": true, "pre_print_cut": true },
            })),
        )
        .await;
    assert_eq!(
        prev_mirror["pre_print_cut_before"],
        json!([false]),
        "mirrored send order has 80 leading blanks >= 60"
    );

    // Case C: 24 mm self-laminating tape (TR=16, white zone y < 60): ink at x=15 only in laminate zone (y=100),
    // white zone ink starts at x=180 -> leading blank in printable area is 180 >= 60 -> ON & OFF identical, no pre-cut.
    let mut lam_img = GrayImage::from_pixel(248, h, Luma([255]));
    for y in 10..40 {
        for x in 180..220 {
            lam_img.put_pixel(x, y, Luma([0]));
        }
    }
    for y in 90..150 {
        for x in 15..220 {
            lam_img.put_pixel(x, y, Luma([0]));
        }
    }
    let mut lam_png = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(lam_img)
        .write_to(&mut lam_png, ImageFormat::Png)
        .unwrap();
    let lam_bytes = lam_png.into_inner();
    let lam_on =
        epson::encode_pages_with_status("LW-Z5000", &[&lam_bytes], 24, 1, &opts_on, &st_lam)
            .unwrap();
    let lam_off =
        epson::encode_pages_with_status("LW-Z5000", &[&lam_bytes], 24, 1, &opts_off, &st_lam)
            .unwrap();
    assert_eq!(lam_on.groups[0].data, lam_off.groups[0].data);
    assert_eq!(lam_on.pre_print_cut_before, vec![false]);
    assert_eq!(lam_off.leading_pad_dots, vec![0]);

    // Case D: Unknown leading blanks in low-level planner never blindly mark pre-cut.
    let plan_unknown = epson::options::plan_pages_with_status(
        "LW-Z5000",
        &[(240, h, enough_png.len())],
        &[0],
        24,
        1,
        &opts_on,
        &st_std,
    )
    .unwrap();
    assert_eq!(plan_unknown.pre_print_cut_before, vec![false]);
}
