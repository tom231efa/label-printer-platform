use super::brother_printer;
use label_printer_platform::{
    print_profiles::{self, LabelShapeKind},
    print_settings::{CutMode, PrintMode, PrintSettings},
};
use serde_json::json;

#[test]
fn pvc_tube_profiles_capabilities_and_model_gates_match_e800t_series() {
    // PVC tube (0x12) on PT-E850TKW / PT-E800T / PT-E800TK: exposed, native profile/shape/defaults,
    // half-cut toggleable, auto-cut/chain/mirror/tiling disabled; non-PVC models hide & reject it.
    for (model, code) in [
        ("PT-E850TKW", 0x6du8),
        ("PT-E800T", 0x6b),
        ("PT-E800TK", 0x6c),
    ] {
        let mut pvc = brother_printer(0x12, 35);
        pvc.config.model = model.into();
        pvc.capabilities["model_code"] = json!(code);
        pvc.capabilities["media_width_code"] = json!(35);
        pvc.capabilities["media_width_mm"] = json!(35);
        let cap = print_profiles::capabilities(&pvc).unwrap();
        assert_eq!(cap["native"], true, "{model}");
        let vals = cap["fields"]["expected_media_type"]["values"]
            .as_array()
            .unwrap();
        assert!(
            vals.iter().any(|v| v["value"] == 0x12),
            "{model} must expose PVC"
        );
        assert_eq!(
            cap["fields"]["mode"]["values"],
            json!(["standard"]),
            "{model}"
        );
        assert_eq!(
            cap["fields"]["cut_mode"]["values"],
            json!(["none"]),
            "{model}"
        );
        assert_eq!(cap["fields"]["half_cut"]["supported"], true, "{model}");
        for disabled in ["chain_print", "special_tape_no_cut", "mirror", "tiling"] {
            assert_eq!(
                cap["fields"][disabled]["supported"], false,
                "{model}.{disabled}"
            );
        }

        let pvc_defaults = print_profiles::defaults(&pvc).unwrap();
        assert_eq!(
            (
                pvc_defaults.expected_media_type,
                pvc_defaults.cut_mode,
                pvc_defaults.special_tape_no_cut,
                pvc_defaults.half_cut,
            ),
            (Some(0x12), CutMode::None, false, false)
        );
        print_profiles::validate_media(&pvc, &pvc_defaults).unwrap();

        let pvc_half = PrintSettings {
            half_cut: true,
            ..pvc_defaults.clone()
        };
        let prof = print_profiles::profile(&pvc, &pvc_half).unwrap();
        assert_eq!(
            (
                prof.printable_height_points,
                prof.min_length_dots,
                prof.max_length_dots,
                prof.total_max_length_dots,
                prof.margin_dots,
                prof.min_margin_dots,
                prof.max_margin_dots,
            ),
            (48, 86, 1361, 1417, 28, 28, 694)
        );
        assert_eq!(prof.tape_width_mm, 3.5);
        assert_eq!(prof.media_shape.as_deref(), Some("tube"));
        assert_eq!(
            prof.label_shape.as_ref().map(|s| s.kind),
            Some(LabelShapeKind::Tube)
        );
        print_profiles::validate_media(&pvc, &pvc_half).unwrap();
    }

    // Non-PVC wide models (PT-D800W, PT-E800W, PT-P950NW) hide and reject PVC 0x12.
    for (model, code) in [
        ("PT-D800W", 0x6eu8),
        ("PT-E800W", 0x74),
        ("PT-P950NW", 0x70),
    ] {
        let mut p = brother_printer(1, 24);
        p.config.model = model.into();
        p.capabilities["model_code"] = json!(code);
        let cap = print_profiles::capabilities(&p).unwrap();
        assert!(
            !cap["fields"]["expected_media_type"]["values"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["value"] == 0x12),
            "{model} must hide PVC"
        );
        let pvc_req = PrintSettings {
            mode: PrintMode::Standard,
            cut_mode: CutMode::None,
            expected_media_type: Some(0x12),
            ..Default::default()
        };
        assert!(
            print_profiles::brother_options(&pvc_req, &p)
                .unwrap_err()
                .to_string()
                .contains("PVC 套管"),
            "{model}"
        );
    }
}

fn e800_raw_frame(
    model_code: u8,
    media_type: u8,
    media_width_code: u8,
    tube_ready: bool,
) -> [u8; 32] {
    let mut f = [0u8; 32];
    f[0] = 0x80;
    f[1] = 0x20;
    f[2] = 0x42;
    f[3] = 0x30;
    f[4] = model_code;
    f[5] = 0x30;
    f[6] = 0x04;
    f[10] = media_width_code;
    f[11] = media_type;
    f[24] = if media_type == 0x12 { 0x70 } else { 0x01 };
    f[25] = 0x08;
    if tube_ready {
        f[26] = 0x08;
        f[27] = 0x01;
        f[28] = 0x01;
        f[29] = 0x00;
    }
    f
}

#[tokio::test]
async fn pvc_tube_end_to_end_register_probe_profile_preview_and_print() {
    use axum::{
        body::{Body, to_bytes},
        http::{Method, Request, StatusCode},
    };
    use base64::{Engine, engine::general_purpose::STANDARD};
    use image::{DynamicImage, GrayImage, ImageFormat, Luma};
    use label_printer_platform::{
        AppState, api, config::Config, model::PrinterInput, models, protocol::brother,
    };
    use std::io::Cursor;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    use tower::ServiceExt;

    // 1. Width-to-diameter mapping reuses PVC_TUBE_SIZES; labels show diameter with PVC tag;
    //    only PT-E800T / PT-E800TK / PT-E850TKW accept PVC width codes (never as plain tape).
    for size in brother::options::PVC_TUBE_SIZES {
        assert_eq!(
            models::width_mm("brother_raster", size.width_code),
            f64::from(size.diameter_mm)
        );
        assert!(models::brother::E800T.supports_width(size.width_code));
        assert!(models::brother::E800T.tape(size.width_code).is_err());
        assert_eq!(
            models::brother::E800T.width_label(size.width_code),
            Some(format!("{}（PVC 套管）", f64::from(size.diameter_mm)))
        );
        assert!(!models::brother::D800.supports_width(size.width_code));
        assert_eq!(models::brother::D800.width_label(size.width_code), None);
        assert!(!models::brother::P900.supports_width(size.width_code));
    }

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let token = format!("{}{}", uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
    let state = AppState::new(Config {
        listen: "127.0.0.1:0".into(),
        database: ":memory:".into(),
        token: token.clone(),
        allow_loopback: true,
        allow_http_login: false,
        workers: 1,
        public_origin: None,
        allowed_ports: vec![label_printer_platform::config::PortRange::single(
            addr.port(),
        )],
        job_payload_retention_days: 30,
        audit_retention_days: 180,
    })
    .unwrap();
    let router = api::router(state.clone());

    let req = |method: Method, uri: &str, payload: Option<serde_json::Value>| {
        let router = router.clone();
        let token = token.clone();
        let uri = uri.to_owned();
        async move {
            let mut builder = Request::builder()
                .method(method)
                .uri(uri)
                .header("host", "127.0.0.1:8080")
                .header("authorization", format!("Bearer {token}"));
            let body = if let Some(json_body) = payload {
                builder = builder.header("content-type", "application/json");
                Body::from(serde_json::to_vec(&json_body).unwrap())
            } else {
                Body::empty()
            };
            let resp = router.oneshot(builder.body(body).unwrap()).await.unwrap();
            let status = resp.status();
            let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
            let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_default();
            (status, json)
        }
    };

    // 2. Non-PVC models reject PVC diameter codes during printer registration.
    for other_model in ["PT-P950NW", "PT-D800W", "PT-E800W"] {
        let (status, _) = req(
            Method::POST,
            "/api/printers",
            Some(json!({
                "name": format!("Reject PVC {other_model}"),
                "manufacturer": "Brother",
                "model": other_model,
                "location": "Lab",
                "adapter": "brother_raster",
                "endpoint": "tcp://127.0.0.1:9100",
                "web_url": null,
                "media_width_mm": 35,
                "enabled": true,
            })),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "{other_model} must reject PVC width code 35"
        );
    }

    // 3. USB-only PT-E800T and PT-E800TK accept PVC diameter codes via agent endpoints.
    for (usb_model, pid) in [("PT-E800T", "2081"), ("PT-E800TK", "2082")] {
        let input = PrinterInput {
            name: format!("{usb_model} PVC"),
            manufacturer: "Brother".into(),
            model: usb_model.into(),
            location: "Lab".into(),
            adapter: "brother_raster".into(),
            endpoint: format!("agent://ag_test/usb/04f9-{pid}-sn-PVC1"),
            web_url: None,
            media_width_mm: Some(25),
            enabled: true,
        };
        state.config.printer(&input).unwrap();
    }

    // 4. Start a simulated PT-E850TKW (model_code 0x6D) reporting 3.5 mm PVC tube (0x12, code 35):
    //    - connection 1: probe (ESC i S -> 32B status)
    //    - connection 2: print job (ESC i S -> 32B status -> raster bytes -> completion frame)
    let img = {
        let g = GrayImage::from_pixel(86, 48, Luma([0]));
        let mut buf = Vec::new();
        DynamicImage::ImageLuma8(g)
            .write_to(&mut Cursor::new(&mut buf), ImageFormat::Png)
            .unwrap();
        buf
    };
    let png_b64 = STANDARD.encode(&img);
    let expected_wire_bytes = brother::encode_job(
        &[img.as_slice()],
        35,
        &brother::options::PrintOptions {
            auto_cut: false,
            half_cut: true,
            cut_every: 0,
            margin_dots: 28,
            expected_media_type: Some(0x12),
            series: &models::brother::E800T,
            ..Default::default()
        },
    )
    .unwrap()
    .encoded_bytes;

    let sim = tokio::spawn(async move {
        let pvc_frame = e800_raw_frame(0x6D, 0x12, 35, true);
        // Connection 1: POST /api/printers/{id}/probe
        let (mut s1, _) = listener.accept().await.unwrap();
        let mut cmd = [0u8; 3];
        s1.read_exact(&mut cmd).await.unwrap();
        assert_eq!(&cmd, &[0x1b, 0x69, 0x53]);
        s1.write_all(&pvc_frame).await.unwrap();
        drop(s1);

        // Connection 2: direct native print
        let (mut s2, _) = listener.accept().await.unwrap();
        s2.read_exact(&mut cmd).await.unwrap();
        assert_eq!(&cmd, &[0x1b, 0x69, 0x53]);
        s2.write_all(&pvc_frame).await.unwrap();
        let mut wire = vec![0u8; expected_wire_bytes];
        s2.read_exact(&mut wire).await.unwrap();
        let mut done = pvc_frame;
        done[18] = 0x01;
        s2.write_all(&done).await.unwrap();
    });

    // Register PT-E850TKW with PVC diameter code 35 (3.5 mm).
    let (create_status, created) = req(
        Method::POST,
        "/api/printers",
        Some(json!({
            "name": "PT-E850TKW PVC",
            "manufacturer": "Brother",
            "model": "PT-E850TKW",
            "location": "Lab",
            "adapter": "brother_raster",
            "endpoint": format!("tcp://{addr}"),
            "web_url": null,
            "media_width_mm": 35,
            "enabled": true,
        })),
    )
    .await;
    assert_eq!(create_status, StatusCode::CREATED, "{created}");
    let printer_id = created["id"].as_str().unwrap().to_owned();

    // Probe device and verify PVC tube recognition.
    let (probe_status, probed) = req(
        Method::POST,
        &format!("/api/printers/{printer_id}/probe"),
        None,
    )
    .await;
    assert_eq!(probe_status, StatusCode::OK, "{probed}");
    assert_eq!(probed["status"], "ready");
    assert_eq!(probed["capabilities"]["media_type"], 0x12);
    assert_eq!(probed["capabilities"]["media_width_code"], 35);

    // Fetch capabilities & profile.
    let (cap_status, cap) = req(
        Method::GET,
        &format!("/api/printers/{printer_id}/print-capabilities"),
        None,
    )
    .await;
    assert_eq!(cap_status, StatusCode::OK, "{cap}");
    assert_eq!(cap["default_settings"]["expected_media_type"], 0x12);
    assert_eq!(cap["modes"][0]["tape_width_mm"], 3.5);
    assert_eq!(cap["modes"][0]["printable_height_points"], 48);
    assert_eq!(cap["modes"][0]["media_shape"], "tube");
    assert_eq!(cap["loaded_media"]["width_mm"], 3.5);
    assert_eq!(cap["loaded_media"]["appearance"]["kind"], "pvc_tube");
    assert_eq!(cap["loaded_media"]["appearance"]["width_mm"], 3.5);

    // Preview with half_cut enabled.
    let mut settings: PrintSettings =
        serde_json::from_value(cap["default_settings"].clone()).unwrap();
    settings.half_cut = true;
    let (prev_status, preview) = req(
        Method::POST,
        "/api/print/preview",
        Some(json!({
            "printer_id": printer_id,
            "pages_base64": [png_b64],
            "copies": 1,
            "settings": settings,
        })),
    )
    .await;
    assert_eq!(prev_status, StatusCode::OK, "{preview}");
    assert_eq!(preview["profile"]["tape_width_mm"], 3.5);
    assert_eq!(preview["profile"]["printable_height_points"], 48);
    assert_eq!(preview["encoded_bytes"], expected_wire_bytes);
    assert_eq!(preview["cut_after"], json!([false]));
    assert_eq!(preview["half_cut_after"], json!([true]));

    // Submit native job and execute via native_dispatch::print_adapter against simulated printer.
    let (job_status, job_json) = req(
        Method::POST,
        "/api/jobs/native",
        Some(json!({
            "printer_id": printer_id,
            "name": "PVC 3.5mm job",
            "pages_base64": [png_b64],
            "copies": 1,
            "settings": preview["effective_settings"],
            "media_signature": preview["media_signature"],
            "target_fingerprint": preview["target_fingerprint"],
            "idempotency_key": "pvc-e2e-35mm-0001",
        })),
    )
    .await;
    assert_eq!(job_status, StatusCode::CREATED, "{job_json}");
    let printer = state.store.printer(&printer_id).unwrap().unwrap();
    let frozen_settings: PrintSettings =
        serde_json::from_value(preview["effective_settings"].clone()).unwrap();
    label_printer_platform::native_dispatch::print_adapter(
        &printer,
        &[img.as_slice()],
        &[0],
        1,
        &frozen_settings,
        false,
    )
    .await
    .unwrap();
    sim.await.unwrap();

    // 5. Dual-bay safety: PT-E850TKW configured with PVC 35 while TZe 24 mm sits in tape bay
    //    and tube bay is ready still produces a valid PVC profile and capabilities.
    let mut dual_printer = printer.clone();
    let tze_frame = e800_raw_frame(0x6D, 0x01, 24, true);
    let tze_status = brother::parse_status(&tze_frame).unwrap();
    dual_printer.capabilities = serde_json::to_value(&tze_status).unwrap();
    let dual_cap = print_profiles::capabilities(&dual_printer).unwrap();
    assert_eq!(dual_cap["default_settings"]["expected_media_type"], 0x12);
    assert_eq!(dual_cap["modes"][0]["tape_width_mm"], 3.5);
    assert_eq!(dual_cap["modes"][0]["printable_height_points"], 48);
    let dual_defaults = print_profiles::defaults(&dual_printer).unwrap();
    print_profiles::validate_media(&dual_printer, &dual_defaults).unwrap();

    // 6. Web-only tape status (width_mm = 3.5 -> 3.5 mm TZe tape) must never pass validation
    //    for a printer configured with PVC diameter code 35 (also 3.5 mm).
    let mut web_printer = printer;
    web_printer.capabilities = json!({
        "source": "brother_web",
        "model_name": "PT-E850TKW",
        "device_status": "READY",
        "command_mode": "P-touch Template",
        "width_mm": 3.5
    });
    assert!(print_profiles::validate_media(&web_printer, &dual_defaults).is_err());
}
