use super::{brother_printer, epson_printer, printer};
use label_printer_platform::{
    model::PrinterInput,
    print_profiles,
    print_settings::{PrintMode, PrintSettings},
};
use serde_json::json;
use std::io::Cursor;

#[test]
fn tiling_restrictions_enforce_vendor_media_rules_for_brother_and_epson() {
    // Brother PT: continuous laminated tape allowed; HS 2:1 (0x11), HS 3:1 (0x17), and FLe (0x13) denied.
    let pt_tze = brother_printer(0x01, 12);
    let pt_tze_settings = print_profiles::defaults(&pt_tze).unwrap();
    assert!(print_profiles::tiling_support(&pt_tze, &pt_tze_settings).supported);
    assert_eq!(
        print_profiles::capabilities(&pt_tze).unwrap()["fields"]["tiling"]["supported"],
        true
    );

    for (kind, width, expected_err) in [
        (0x11, 12, "热缩管"),
        (0x17, 11, "热缩管"),
        (0x13, 21, "模切标签"),
        (0x16, 24, "自覆膜带"),
    ] {
        let mut p = brother_printer(kind, width);
        if kind == 0x13 {
            p.capabilities["media_length_mm"] = json!(45);
        }
        let s = print_profiles::defaults(&p).unwrap();
        assert!(
            !print_profiles::tiling_support(&p, &s).supported,
            "brother kind {kind:#x} must disallow tiling"
        );
        let err = print_profiles::validate_tiling(&p, &s)
            .unwrap_err()
            .to_string();
        assert!(err.contains(expected_err), "unexpected error: {err}");
        assert_eq!(
            print_profiles::capabilities(&p).unwrap()["fields"]["tiling"]["supported"],
            false
        );
    }

    // PVC tube (0x12) disallows tiling both by loaded status and by explicit media selection.
    let mut pt_pvc = brother_printer(0x12, 24);
    pt_pvc.config.model = "PT-E850TKW".into();
    pt_pvc.capabilities["model_code"] = json!(0x6d);
    pt_pvc.capabilities["media_width_code"] = json!(35);
    pt_pvc.capabilities["media_width_mm"] = json!(35);
    let pvc_explicit = PrintSettings {
        mode: PrintMode::Standard,
        expected_media_type: Some(0x12),
        ..Default::default()
    };
    for s in [PrintSettings::default(), pvc_explicit] {
        assert!(!print_profiles::tiling_support(&pt_pvc, &s).supported);
        let err = print_profiles::validate_tiling(&pt_pvc, &s)
            .unwrap_err()
            .to_string();
        assert!(err.contains("PVC 套管"), "unexpected error: {err}");
    }

    // Brother QL: continuous DK-2205 (62) allowed; die-cut DK-11201 (29x90) denied.
    let mut ql = printer("brother_ql", 62, json!({}));
    ql.config.model = "QL-820NWB".into();
    let ql_cont = PrintSettings {
        mode: PrintMode::Standard,
        media_code: Some("62".into()),
        ..Default::default()
    };
    assert!(print_profiles::tiling_support(&ql, &ql_cont).supported);
    let ql_die = PrintSettings {
        mode: PrintMode::Standard,
        media_code: Some("29x90".into()),
        ..Default::default()
    };
    assert!(!print_profiles::tiling_support(&ql, &ql_die).supported);
    assert!(print_profiles::validate_tiling(&ql, &ql_die).is_err());

    // Unmatched die-cut roll reported via loaded_media.kind="die_cut" (shape="rectangular"/"round").
    for shape in ["rectangular", "round"] {
        let mut ql_unmatched_die = printer(
            "brother_ql",
            62,
            json!({
                "loaded_media": {
                    "kind": "die_cut",
                    "shape": shape,
                    "matched_code": null
                }
            }),
        );
        ql_unmatched_die.config.model = "QL-820NWB".into();
        let default_unset = PrintSettings {
            mode: PrintMode::Standard,
            media_code: None,
            ..Default::default()
        };
        assert!(
            !print_profiles::tiling_support(&ql_unmatched_die, &default_unset).supported,
            "unmatched QL die-cut ({shape}) must disallow tiling"
        );
        assert!(print_profiles::validate_tiling(&ql_unmatched_die, &default_unset).is_err());
    }

    // Brother FBPL: continuous sense allowed; gap & black_mark denied.
    let mut fbpl = printer("brother_fbpl", 60, json!({}));
    fbpl.config.model = "TD-4550DNWB".into();
    let fbpl_cont = PrintSettings {
        mode: PrintMode::Standard,
        media_sense: Some("continuous".into()),
        ..Default::default()
    };
    assert!(print_profiles::tiling_support(&fbpl, &fbpl_cont).supported);
    for sense in ["gap", "black_mark"] {
        let s = PrintSettings {
            mode: PrintMode::Standard,
            media_sense: Some(sense.into()),
            ..Default::default()
        };
        assert!(!print_profiles::tiling_support(&fbpl, &s).supported);
        assert!(print_profiles::validate_tiling(&fbpl, &s).is_err());
    }

    // Epson: continuous normal (0) & ribbon (146) allowed; die-cut (84, 96) & HST (112) denied.
    let ep_norm = epson_printer(0, 0);
    let ep_norm_s = print_profiles::defaults(&ep_norm).unwrap();
    assert!(print_profiles::tiling_support(&ep_norm, &ep_norm_s).supported);
    assert_eq!(
        print_profiles::capabilities(&ep_norm).unwrap()["fields"]["tiling"]["supported"],
        true
    );

    for (kind, expected_err) in [(84, "模切标签"), (96, "模切标签"), (112, "热缩管")] {
        let ep = epson_printer(kind, 0);
        let s = PrintSettings {
            mode: PrintMode::Fast,
            density: Some(0),
            expected_media_type: Some(kind),
            ..Default::default()
        };
        assert!(!print_profiles::tiling_support(&ep, &s).supported);
        let err = print_profiles::validate_tiling(&ep, &s)
            .unwrap_err()
            .to_string();
        assert!(err.contains(expected_err), "unexpected error: {err}");
        assert_eq!(
            print_profiles::capabilities(&ep).unwrap()["fields"]["tiling"]["supported"],
            false
        );
    }
}

#[tokio::test]
async fn preview_and_create_native_reject_tiled_requests_on_die_cut_and_tube_media() {
    use axum::{
        body::{Body, to_bytes},
        http::{Method, Request, StatusCode},
    };
    use base64::{Engine, engine::general_purpose::STANDARD};
    use image::{DynamicImage, ImageFormat};
    use label_printer_platform::{AppState, api, config::Config};
    use tower::ServiceExt;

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
        job_payload_retention_days: 30,
        audit_retention_days: 180,
    })
    .unwrap();
    let router = api::router(state.clone());

    // Register a Brother PT-P950NW with HS 2:1 tube loaded (media_type=0x11, 12mm -> printable height 106 dots).
    let added = state
        .store
        .add_printer(PrinterInput {
            name: "PT-P950NW Tube".into(),
            manufacturer: "Brother".into(),
            model: "PT-P950NW".into(),
            location: "Lab".into(),
            adapter: "brother_raster".into(),
            endpoint: "tcp://127.0.0.1:9100".into(),
            web_url: None,
            media_width_mm: Some(12),
            enabled: true,
        })
        .unwrap();
    state
        .store
        .probe_result(
            &added.id,
            &added.config.target_fingerprint(),
            "ready",
            Some(json!({
                "model_code":112,"media_width_mm":12,"media_type":0x11,"error_1":0,"error_2":0,
                "state_type":0,"phase_type":0,"extended_error":0,"country_code":48,"battery_level":4,
                "media_width_code":12,"media_length_mm":0,"mode":0,"phase_number":0,
                "notification_number":0,"tape_color":1,"text_color":8,"raw_status_hex":"synthetic-tube"
            })),
            None,
        )
        .unwrap();
    let updated = state.store.printer(&added.id).unwrap().unwrap();
    let sig = print_profiles::media_signature(&updated).unwrap();
    let fp = updated.config.target_fingerprint();
    let tube_settings = print_profiles::defaults(&updated).unwrap();
    let prof = print_profiles::profile(&updated, &tube_settings).unwrap();

    // Create a valid monochrome L8 PNG matching tube printable height.
    let img = image::GrayImage::from_pixel(120, prof.printable_height_points, image::Luma([255]));
    let mut png = Vec::new();
    DynamicImage::ImageLuma8(img)
        .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .unwrap();
    let png_b64 = STANDARD.encode(&png);

    let post = |uri: &str, payload: serde_json::Value| {
        let router = router.clone();
        let token = token.clone();
        let uri = uri.to_owned();
        async move {
            let resp = router
                .oneshot(
                    Request::builder()
                        .method(Method::POST)
                        .uri(uri)
                        .header("host", "127.0.0.1:8080")
                        .header("authorization", format!("Bearer {token}"))
                        .header("content-type", "application/json")
                        .body(Body::from(serde_json::to_vec(&payload).unwrap()))
                        .unwrap(),
                )
                .await
                .unwrap();
            let status = resp.status();
            let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
            let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_default();
            (status, json)
        }
    };

    // Preview with tiled=false succeeds; tiled=true is rejected on heat-shrink tube.
    let (ok_status, _) = post(
        "/api/print/preview",
        json!({
            "printer_id": added.id,
            "pages_base64": [png_b64],
            "copies": 1,
            "settings": tube_settings,
        }),
    )
    .await;
    assert_eq!(ok_status, StatusCode::OK);

    let (bad_preview, preview_err) = post(
        "/api/print/preview",
        json!({
            "printer_id": added.id,
            "pages_base64": [png_b64],
            "copies": 1,
            "settings": tube_settings,
            "tiled": true,
        }),
    )
    .await;
    assert_eq!(bad_preview, StatusCode::BAD_REQUEST, "{preview_err}");
    assert!(
        preview_err["error"]
            .as_str()
            .unwrap_or("")
            .contains("热缩管")
    );

    let (bad_create, create_err) = post(
        "/api/jobs/native",
        json!({
            "printer_id": added.id,
            "name": "Tiled tube test",
            "pages_base64": [png_b64],
            "copies": 1,
            "settings": tube_settings,
            "media_signature": sig,
            "target_fingerprint": fp,
            "idempotency_key": "tile-reject-tube-0001",
            "tiled": true,
        }),
    )
    .await;
    assert_eq!(bad_create, StatusCode::BAD_REQUEST, "{create_err}");
    assert!(
        create_err["error"]
            .as_str()
            .unwrap_or("")
            .contains("热缩管")
    );
}
