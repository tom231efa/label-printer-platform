//! Integration tests for S-08 PDF export shape clipping (`W* n`) and vector outline/fold drawing
//! across monochrome and color modes, orientations, and `/api/export/pdf` HTTP API.
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, ImageFormat, Luma, Rgb, RgbImage};
use label_printer_platform::{AppState, api, config::Config};
use serde_json::{Value, json};
use std::io::Cursor;
use tower::ServiceExt;

fn mono_png_b64(w: u32, h: u32) -> String {
    let img = image::GrayImage::from_fn(w, h, |x, _| Luma([if x % 2 == 0 { 0 } else { 255 }]));
    let mut cur = Cursor::new(Vec::new());
    DynamicImage::ImageLuma8(img)
        .write_to(&mut cur, ImageFormat::Png)
        .unwrap();
    STANDARD.encode(cur.into_inner())
}

fn color_png_b64(w: u32, h: u32) -> String {
    let img = RgbImage::from_fn(w, h, |x, _| {
        if x % 2 == 0 {
            Rgb([214, 40, 40])
        } else {
            Rgb([255, 255, 255])
        }
    });
    let mut cur = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(img)
        .write_to(&mut cur, ImageFormat::Png)
        .unwrap();
    STANDARD.encode(cur.into_inner())
}

struct PdfClient {
    app: Router,
    auth: String,
}

impl PdfClient {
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
            app: api::router(state),
            auth: format!("Bearer {token}"),
        }
    }

    async fn export(&self, body: Value) -> (StatusCode, Value) {
        let req = Request::builder()
            .method(Method::POST)
            .uri("/api/export/pdf")
            .header("host", "127.0.0.1:8080")
            .header(header::AUTHORIZATION, &self.auth)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = self.app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = to_bytes(resp.into_body(), 4 * 1024 * 1024).await.unwrap();
        let val = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| json!({"raw": String::from_utf8_lossy(&bytes)}));
        (status, val)
    }

    async fn export_pdf_text(&self, body: Value) -> String {
        let (status, val) = self.export(body).await;
        assert_eq!(status, StatusCode::OK, "export failed: {val}");
        let raw = STANDARD
            .decode(val["pdf_base64"].as_str().unwrap())
            .unwrap();
        assert!(raw.starts_with(b"%PDF-"));
        String::from_utf8_lossy(&raw).into_owned()
    }
}

#[tokio::test]
async fn pdf_export_clips_round_center_hole_oval_rounded_rect_and_strokes_outlines() {
    let client = PdfClient::new();
    let mono = mono_png_b64(16, 16);
    let color = color_png_b64(16, 16);

    // 1. Plain PDF without label_shape keeps exact legacy content stream (no clipping / stroke).
    let plain = client
        .export_pdf_text(json!({
            "pages": [{"png_base64": mono, "width_mm": 50.0, "height_mm": 20.0}]
        }))
        .await;
    assert!(
        !plain.contains("W*"),
        "plain PDF should not emit clip: {plain}"
    );
    assert!(
        !plain.contains("\nS\n"),
        "plain PDF should not stroke: {plain}"
    );

    // 2. Round 58 mm CD label with 22 mm center hole (monochrome): clips outer + hole with W* n.
    let cd_clip_only = client
        .export_pdf_text(json!({
            "pages": [{
                "png_base64": mono,
                "width_mm": 52.32,
                "height_mm": 52.32,
                "label_shape": {"kind": "round", "center_hole": {"diameter_mm": 22.0}}
            }]
        }))
        .await;
    assert!(
        cd_clip_only.contains("W*\nn"),
        "expected even-odd clip: {cd_clip_only}"
    );
    assert!(
        cd_clip_only.matches(" c\n").count() >= 8,
        "expected >= 8 cubic Beziers for outer + center hole circles"
    );
    assert!(!cd_clip_only.contains("\nS\n"), "outline off by default");

    // 3. Color mode with both clip_to_shape + draw_outline enabled.
    let cd_color_outlined = client
        .export_pdf_text(json!({
            "color_mode": "color",
            "draw_outline": true,
            "label_shape": {"kind": "round", "center_hole": {"diameter_mm": 22.0}},
            "pages": [{"png_base64": color, "width_mm": 52.32, "height_mm": 52.32}]
        }))
        .await;
    assert!(cd_color_outlined.contains("/ColorSpace /DeviceRGB"));
    assert!(cd_color_outlined.contains("W*\nn"));
    assert!(cd_color_outlined.contains("0.5 w"));
    assert!(cd_color_outlined.contains(" RG\n"));
    assert!(cd_color_outlined.contains("\nS\n"));

    // 4. Outline-only mode (clip_to_shape: false, draw_outline: true).
    let oval_outline_only = client
        .export_pdf_text(json!({
            "clip_to_shape": false,
            "draw_outline": true,
            "pages": [{
                "png_base64": mono,
                "width_mm": 38.1,
                "height_mm": 25.4,
                "label_shape": {"kind": "oval"}
            }]
        }))
        .await;
    assert!(!oval_outline_only.contains("W*"));
    assert!(oval_outline_only.contains(" G\n"));
    assert!(oval_outline_only.contains("\nS\n"));

    // 5. Rounded rectangle clips with 4 corner cubic Beziers.
    let rounded = client
        .export_pdf_text(json!({
            "pages": [{
                "png_base64": mono,
                "width_mm": 60.0,
                "height_mm": 30.0,
                "label_shape": {"kind": "rounded_rectangle", "corner_radius_mm": 3.0}
            }]
        }))
        .await;
    assert!(rounded.contains("W*\nn"));
    assert_eq!(rounded.matches(" c\n").count(), 4);
}

#[tokio::test]
async fn pdf_export_handles_keepout_mask_vs_warn_folds_laminate_orientations_and_validation() {
    let client = PdfClient::new();
    let mono = mono_png_b64(16, 16);

    // 1. HangTag with circular Mask cutout + Perforation fold -> clips cutout and strokes dashed fold.
    let hang_tag = client
        .export_pdf_text(json!({
            "draw_outline": true,
            "pages": [{
                "png_base64": mono,
                "width_mm": 60.0,
                "height_mm": 30.0,
                "label_shape": {
                    "kind": "hang_tag",
                    "folds": [{
                        "position_axis": "feed",
                        "position_mm": 30.0,
                        "style": "perforation"
                    }],
                    "keepout_zones": [{
                        "kind": "cutout",
                        "circle": {"feed_mm": 5.0, "diameter_mm": 4.0}
                    }]
                }
            }]
        }))
        .await;
    assert!(hang_tag.contains("W*\nn"), "Mask cutout must clip");
    assert!(hang_tag.contains("[1.5 2] 0 d"), "Perforation dash missing");

    // 2. Rectangular label with ONLY a Warn keepout (rfid_inlay) does NOT emit a clip mask.
    let rfid_warn = client
        .export_pdf_text(json!({
            "pages": [{
                "png_base64": mono,
                "width_mm": 60.0,
                "height_mm": 40.0,
                "label_shape": {
                    "kind": "rectangular",
                    "keepout_zones": [{
                        "kind": "rfid_inlay",
                        "rect": {"feed_start_mm": 12.7}
                    }]
                }
            }]
        }))
        .await;
    assert!(
        !rfid_warn.contains("W*"),
        "Warn-only keepout must not clip raster output: {rfid_warn}"
    );

    // 3. Self-laminating (inside printable) + Flag fold line with Portrait orientation & upright_bitmap.
    let portrait_flag = client
        .export_pdf_text(json!({
            "draw_outline": true,
            "pages": [{
                "png_base64": mono,
                "width_mm": 20.0,
                "height_mm": 40.0,
                "orientation": "portrait",
                "label_shape": {
                    "kind": "flag",
                    "folds": [{
                        "position_axis": "cross",
                        "position_ratio": 0.5,
                        "style": "fold",
                        "invert_back_panel": true
                    }]
                }
            }]
        }))
        .await;
    assert!(portrait_flag.contains("[3 2] 0 d"), "Fold dash missing");
    // Cross=10 mm on a 20x40 portrait page maps to x=10 mm (28.346 pt) vertical line from y=0 to y=113.386 pt.
    assert!(
        portrait_flag.contains("28.346"),
        "expected vertical fold line at x=10 mm (28.346 pt): {portrait_flag}"
    );

    let self_lam = client
        .export_pdf_text(json!({
            "draw_outline": true,
            "pages": [{
                "png_base64": mono,
                "width_mm": 50.0,
                "height_mm": 24.0,
                "upright_bitmap": false,
                "label_shape": {
                    "kind": "self_laminating",
                    "laminate_zone": {
                        "region": {"cross_start_mm": 10.0},
                        "outside_printable": false
                    }
                }
            }]
        }))
        .await;
    assert!(
        self_lam.contains("[2 2] 0 d"),
        "Laminate dashed outline missing"
    );

    // 4. Malformed label_shape is rejected with 400 Bad Request.
    let (status, _) = client
        .export(json!({
            "pages": [{
                "png_base64": mono,
                "width_mm": 50.0,
                "height_mm": 50.0,
                "label_shape": {"kind": "round", "center_hole": {"diameter_mm": 0.0}}
            }]
        }))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
