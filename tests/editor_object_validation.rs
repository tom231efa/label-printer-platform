//! Backend validation and persistence roundtrip checks for extended editor objects:
//! text-box modes, text effects, drag-box limits, date/time objects, extended line/shape
//! properties, "More" attributes, and legacy template compatibility.
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode},
};
use label_printer_platform::{
    AppState, api,
    config::Config,
    editor_store::{ResourceKind, validate_resource},
};
use serde_json::{Value, json};
use tower::ServiceExt;

fn test_app() -> (Router, String) {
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
    (api::router(state), token)
}

async fn api_json(
    router: &Router,
    token: &str,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "127.0.0.1:8080")
        .header("authorization", format!("Bearer {token}"));
    let body = if let Some(v) = body {
        builder = builder.header("content-type", "application/json");
        Body::from(serde_json::to_vec(&v).unwrap())
    } else {
        Body::empty()
    };
    let response = router
        .clone()
        .oneshot(builder.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let parsed = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, parsed)
}

fn full_modern_document() -> Value {
    let text_obj = json!({
        "id": "obj-text",
        "type": "text",
        "name": "主标题",
        "x_mm": 3.0, "y_mm": 2.0, "width_mm": 30.0, "height_mm": 10.0, "rotation": 0.0,
        "locked": true, "hidden": false, "edit_locked": false,
        "link_id": "link-group-1",
        "text": "1234567",
        "font_family": "Microsoft YaHei",
        "font_size_mm": 4.5,
        "bold": true, "italic": false,
        "underline": false, "double_underline": true,
        "strike": false, "double_strike": true,
        "text_box_mode": "fixed_frame_wrap",
        "wrap_text": true, "fix_frame_size": true, "keep_aspect": true,
        "text_effect": "surround", "outline_width_mm": 0.4,
        "align": "justify", "valign": "middle", "baseline": "center",
        "invert_text": true, "background_fill": "solid", "background_color": "#000000",
        "thousand_sep": true,
        "drag_box": {
            "max_font_size_mm": 8.0,
            "max_text_width_mm": 40.0,
            "max_char_spacing_mm": 2.0,
            "variable_length": true
        }
    });
    let dt_obj = json!({
        "id": "obj-dt",
        "type": "datetime",
        "name": "有效期",
        "x_mm": 35.0, "y_mm": 2.0, "width_mm": 25.0, "height_mm": 8.0, "rotation": 0.0,
        "locked": false, "hidden": false, "edit_locked": false,
        "font_family": "Microsoft YaHei", "font_size_mm": 3.5,
        "text_box_mode": "auto_length",
        "text_effect": "shadow_light",
        "dt_format": "YYYY-MM-DD",
        "dt_update_mode": "at_print",
        "dt_fixed_value": "2024-02-29T12:00:00",
        "dt_half_width": false,
        "dt_offset": {"years": 1, "months": 2, "weeks": 0, "days": -3, "hours": 0, "minutes": 0},
        "dt_offset_field": "保质期天",
        "dt_offset_field_unit": "days",
        "dt_offset_field_sign": 1
    });
    let line_obj = json!({
        "id": "obj-line",
        "type": "line",
        "x_mm": 3.0, "y_mm": 14.0, "width_mm": 30.0, "height_mm": 2.0, "rotation": 0.0,
        "stroke": "#000000", "stroke_mm": 0.4, "line_style": "dash_dot",
        "line_start_cap": "circle", "line_end_cap": "arrow_filled",
        "cap_angle": 35.0, "cap_length_mm": 2.5
    });
    let poly_obj = json!({
        "id": "obj-poly",
        "type": "polygon",
        "x_mm": 38.0, "y_mm": 11.0, "width_mm": 10.0, "height_mm": 10.0, "rotation": 0.0,
        "stroke_mm": 0.3, "line_style": "double",
        "sides": 6, "star": true, "star_ratio": 45.0,
        "fill_pattern": "diag_cross", "pattern_color": "#000000", "pattern_bg": "#ffffff",
        "pattern_spacing_mm": 1.2
    });
    let arc_obj = json!({
        "id": "obj-arc",
        "type": "arc",
        "x_mm": 52.0, "y_mm": 11.0, "width_mm": 10.0, "height_mm": 10.0, "rotation": 0.0,
        "stroke_mm": 0.3, "arc_kind": "pie", "start_angle": 0.0, "end_angle": 270.0,
        "fill_pattern": "dots_dense"
    });
    let rect_obj = json!({
        "id": "obj-rect",
        "type": "rect",
        "x_mm": 64.0, "y_mm": 11.0, "width_mm": 10.0, "height_mm": 10.0, "rotation": 0.0,
        "stroke_mm": 0.3, "radius_mm": 2.0, "radius_y_mm": 1.0,
        "fill_pattern": "horizontal"
    });
    let image_obj = json!({
        "id": "obj-img",
        "type": "image",
        "x_mm": 2.0, "y_mm": 2.0, "width_mm": 10.0, "height_mm": 10.0, "rotation": 0.0,
        "source": "data:image/png;base64,iVBORw0KGgo=",
        "fit": "contain",
        "transparent_bg": true,
        "crop": {"x": 0.1, "y": 0.1, "width": 0.8, "height": 0.8}
    });
    json!({
        "schema_version": 1,
        "width_mm": 80.0,
        "height_mm": 24.0,
        "dpi": 360,
        "type_id": "general",
        "orientation": "landscape",
        "length_mode": "fixed",
        "margins_mm": {"top": 1.0, "right": 2.0, "bottom": 1.0, "left": 2.0},
        "margin_uniform": true,
        "objects": [text_obj, dt_obj, line_obj, poly_obj, arc_obj, rect_obj, image_obj],
        "image_settings": {}
    })
}

#[test]
fn table_cell_extents_reject_out_of_range_integers() {
    let mut document = full_modern_document();
    for (row, col, rowspan, colspan) in [(1, 0, i64::MAX, 1), (0, 1, 1, i64::MAX)] {
        document["table_groups"] = json!([{"id":"grid","rows":2,"columns":2,"cells":[
            {"row":row,"col":col,"rowspan":rowspan,"colspan":colspan,"text":""}
        ]}]);
        assert!(validate_resource(ResourceKind::Template, &document).is_err());
    }
}

#[tokio::test]
async fn modern_object_template_and_legacy_template_roundtrip_via_http() {
    let (router, token) = test_app();

    // 1. Modern template with all new object types and fields roundtrips intact.
    let doc = full_modern_document();
    let (status, created) = api_json(
        &router,
        &token,
        Method::POST,
        "/api/templates",
        Some(json!({"name": "完整对象模板", "document": doc})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let id = created["id"].as_str().unwrap();
    let (get_status, fetched) = api_json(
        &router,
        &token,
        Method::GET,
        &format!("/api/templates/{id}"),
        None,
    )
    .await;
    assert_eq!(get_status, StatusCode::OK);
    assert_eq!(fetched["document"]["objects"].as_array().unwrap().len(), 7);
    assert_eq!(
        fetched["document"]["objects"][0]["text_box_mode"],
        "fixed_frame_wrap"
    );
    assert_eq!(fetched["document"]["objects"][1]["type"], "datetime");
    assert_eq!(fetched["document"]["objects"][3]["sides"], 6);
    assert_eq!(fetched["document"]["objects"][6]["transparent_bg"], true);

    // 2. Legacy template lacking all new optional fields (including image transparent_bg) still saves and loads.
    let legacy = json!({
        "schema_version": 1,
        "width_mm": 50.0, "height_mm": 12.0, "dpi": 300, "type_id": "general",
        "objects": [
            {"id": "legacy-t", "type": "text", "x_mm": 2.0, "y_mm": 2.0, "width_mm": 20.0, "height_mm": 6.0, "rotation": 0.0, "text": "旧版", "font_size_mm": 4.0},
            {"id": "legacy-r", "type": "rect", "x_mm": 1.0, "y_mm": 1.0, "width_mm": 10.0, "height_mm": 6.0, "rotation": 0.0, "stroke_mm": 0.25, "fill": "none"},
            {"id": "legacy-i", "type": "image", "x_mm": 12.0, "y_mm": 1.0, "width_mm": 8.0, "height_mm": 8.0, "rotation": 0.0, "source": "data:image/png;base64,iVBORw0KGgo=", "fit": "contain"}
        ]
    });
    let (legacy_status, legacy_created) = api_json(
        &router,
        &token,
        Method::POST,
        "/api/templates",
        Some(json!({"name": "旧模板兼容", "document": legacy})),
    )
    .await;
    assert_eq!(legacy_status, StatusCode::CREATED, "{legacy_created}");
}

#[test]
fn invalid_object_fields_are_strictly_rejected() {
    let base = full_modern_document();
    assert!(validate_resource(ResourceKind::Template, &base).is_ok());

    type Mutator = fn(&mut Value);
    let cases: &[(&str, Mutator)] = &[
        ("unknown type", |d| {
            d["objects"][0]["type"] = json!("freehand")
        }),
        ("bad text_box_mode", |d| {
            d["objects"][0]["text_box_mode"] = json!("stretch")
        }),
        ("bad text_effect", |d| {
            d["objects"][0]["text_effect"] = json!("neon")
        }),
        ("outline_width out of range", |d| {
            d["objects"][0]["outline_width_mm"] = json!(2.5)
        }),
        ("bad align", |d| {
            d["objects"][0]["align"] = json!("distributed")
        }),
        ("bad valign", |d| {
            d["objects"][0]["valign"] = json!("center")
        }),
        ("bad baseline", |d| {
            d["objects"][0]["baseline"] = json!("bottom")
        }),
        ("bad background_fill", |d| {
            d["objects"][0]["background_fill"] = json!("gradient")
        }),
        ("bad drag_box max_font", |d| {
            d["objects"][0]["drag_box"]["max_font_size_mm"] = json!(250.0)
        }),
        ("name too long", |d| {
            d["objects"][0]["name"] = json!("a".repeat(101))
        }),
        ("bad edit_locked type", |d| {
            d["objects"][0]["edit_locked"] = json!("yes")
        }),
        ("bad dt_update_mode", |d| {
            d["objects"][1]["dt_update_mode"] = json!("never")
        }),
        ("non-leap dt_fixed_value", |d| {
            d["objects"][1]["dt_fixed_value"] = json!("2025-02-29T00:00:00")
        }),
        ("non-integer dt_offset", |d| {
            d["objects"][1]["dt_offset"]["days"] = json!(1.5)
        }),
        ("out-of-range dt_offset", |d| {
            d["objects"][1]["dt_offset"]["years"] = json!(10000)
        }),
        ("bad dt_offset_field_sign", |d| {
            d["objects"][1]["dt_offset_field_sign"] = json!(2)
        }),
        ("bad line_style", |d| {
            d["objects"][2]["line_style"] = json!("wavy")
        }),
        ("bad line_end_cap", |d| {
            d["objects"][2]["line_end_cap"] = json!("triangle")
        }),
        ("cap_angle out of range", |d| {
            d["objects"][2]["cap_angle"] = json!(85.0)
        }),
        ("cap_length_mm out of range", |d| {
            d["objects"][2]["cap_length_mm"] = json!(12.0)
        }),
        ("polygon sides too few", |d| {
            d["objects"][3]["sides"] = json!(2)
        }),
        ("polygon sides too many", |d| {
            d["objects"][3]["sides"] = json!(61)
        }),
        ("star_ratio > 100", |d| {
            d["objects"][3]["star_ratio"] = json!(120.0)
        }),
        ("bad fill_pattern", |d| {
            d["objects"][3]["fill_pattern"] = json!("checker")
        }),
        ("bad arc_kind", |d| {
            d["objects"][4]["arc_kind"] = json!("ring")
        }),
        ("bad image transparent_bg", |d| {
            d["objects"][6]["transparent_bg"] = json!("yes")
        }),
    ];

    for (label, mutate) in cases {
        let mut doc = base.clone();
        mutate(&mut doc);
        assert!(
            validate_resource(ResourceKind::Template, &doc).is_err(),
            "expected validation error for case: {label}"
        );
    }
}

#[test]
fn table_groups_validation_accepts_line_style_and_legacy_and_rejects_invalid() {
    let mut doc = full_modern_document();
    doc["table_groups"] = json!([{
        "id": "tbl-1",
        "rows": 2,
        "columns": 2,
        "x_mm": 2.0,
        "y_mm": 2.0,
        "width_mm": 40.0,
        "height_mm": 16.0,
        "font_size_mm": 2.5,
        "line_width_mm": 0.35,
        "line_style": "dash",
        "padding_mm": 0.5,
        "cells": [
            {"row": 0, "col": 0, "rowspan": 1, "colspan": 2, "text": "标题"},
            {"row": 1, "col": 0, "rowspan": 1, "colspan": 1, "text": "A"},
            {"row": 1, "col": 1, "rowspan": 1, "colspan": 1, "text": "123", "kind": "barcode", "barcode": {"symbology": "CODE_128", "scale": 2, "height": 50}}
        ]
    }]);
    assert!(validate_resource(ResourceKind::Template, &doc).is_ok());

    // Legacy table_groups without line_style remains valid.
    let mut legacy = doc.clone();
    legacy["table_groups"][0]
        .as_object_mut()
        .unwrap()
        .remove("line_style");
    assert!(validate_resource(ResourceKind::Template, &legacy).is_ok());

    // Invalid table line styles, widths, and cell grids are rejected.
    for mutator in [
        (|d: &mut Value| d["table_groups"][0]["line_style"] = json!("wavy")) as fn(&mut Value),
        (|d: &mut Value| d["table_groups"][0]["line_width_mm"] = json!(0.01)) as fn(&mut Value),
        (|d: &mut Value| d["table_groups"][0]["line_width_mm"] = json!(12.0)) as fn(&mut Value),
        (|d: &mut Value| d["table_groups"][0]["rows"] = json!(25)) as fn(&mut Value),
        (|d: &mut Value| {
            d["table_groups"][0]["cells"].as_array_mut().unwrap().pop();
        }) as fn(&mut Value),
        (|d: &mut Value| {
            d["table_groups"][0]["cells"][1]["colspan"] = json!(2);
        }) as fn(&mut Value),
    ] {
        let mut bad = doc.clone();
        mutator(&mut bad);
        assert!(validate_resource(ResourceKind::Template, &bad).is_err());
    }
}

#[test]
fn mirror_flags_allowed_for_non_barcodes_and_rejected_for_barcodes() {
    let mut doc = full_modern_document();
    doc["objects"][0]["mirror_x"] = json!(true);
    doc["objects"][0]["mirror_y"] = json!(false);
    doc["objects"][1]["mirror_y"] = json!(true);
    doc["objects"][2]["mirror_x"] = json!(true);
    doc["objects"][3]["mirror_x"] = json!(true);
    doc["objects"][4]["mirror_y"] = json!(true);
    doc["objects"][5]["mirror_x"] = json!(true);
    doc["objects"][6]["mirror_x"] = json!(true);
    doc["objects"].as_array_mut().unwrap().push(json!({
        "id": "obj-sym", "type": "symbol", "symbol_id": "arrow-right",
        "x_mm": 1.0, "y_mm": 1.0, "width_mm": 8.0, "height_mm": 8.0, "rotation": 0.0,
        "mirror_x": true, "mirror_y": true
    }));
    doc["objects"].as_array_mut().unwrap().push(json!({
        "id": "obj-frm", "type": "frame", "frame_id": "folded",
        "x_mm": 1.0, "y_mm": 1.0, "width_mm": 40.0, "height_mm": 18.0, "rotation": 0.0,
        "mirror_x": true, "mirror_y": false
    }));
    doc["objects"].as_array_mut().unwrap().push(json!({
        "id": "obj-bc", "type": "barcode", "symbology": "CODE_128", "text": "123",
        "x_mm": 2.0, "y_mm": 2.0, "width_mm": 20.0, "height_mm": 10.0, "rotation": 0.0,
        "mirror_x": false, "mirror_y": false
    }));
    assert!(validate_resource(ResourceKind::Template, &doc).is_ok());

    let mut bad_bc_x = doc.clone();
    bad_bc_x["objects"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap()["mirror_x"] = json!(true);
    assert!(validate_resource(ResourceKind::Template, &bad_bc_x).is_err());

    let mut bad_bc_y = doc.clone();
    bad_bc_y["objects"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap()["mirror_y"] = json!(true);
    assert!(validate_resource(ResourceKind::Template, &bad_bc_y).is_err());

    let mut bad_type = doc.clone();
    bad_type["objects"][0]["mirror_x"] = json!("yes");
    assert!(validate_resource(ResourceKind::Template, &bad_type).is_err());
}

#[test]
fn guides_validation_accepts_valid_and_legacy_and_rejects_invalid() {
    let mut doc = full_modern_document();
    // Legacy document without guides / guides_locked remains valid.
    assert!(validate_resource(ResourceKind::Template, &doc).is_ok());

    doc["guides_locked"] = json!(true);
    doc["guides"] = json!([
        {"id": "g1", "axis": "x", "pos_mm": 12.5},
        {"id": "g2", "axis": "y", "pos_mm": 6.0}
    ]);
    assert!(validate_resource(ResourceKind::Template, &doc).is_ok());

    for bad in [
        json!({"guides_locked": "yes"}),
        json!({"guides": "not-an-array"}),
        json!({"guides": [{"id": "", "axis": "x", "pos_mm": 5.0}]}),
        json!({"guides": [{"id": "g1", "axis": "z", "pos_mm": 5.0}]}),
        json!({"guides": [{"id": "g1", "axis": "x", "pos_mm": -1.0}]}),
        json!({"guides": [{"id": "g1", "axis": "x", "pos_mm": 1001.0}]}),
        json!({"guides": [{"id": "dup", "axis": "x", "pos_mm": 5.0}, {"id": "dup", "axis": "y", "pos_mm": 8.0}]}),
    ] {
        let mut mutated = full_modern_document();
        for (k, v) in bad.as_object().unwrap() {
            mutated[k] = v.clone();
        }
        assert!(
            validate_resource(ResourceKind::Template, &mutated).is_err(),
            "expected invalid guides to fail: {bad}"
        );
    }

    let mut too_many = full_modern_document();
    too_many["guides"] = Value::Array(
        (0..101)
            .map(|i| json!({"id": format!("g-{i}"), "axis": "x", "pos_mm": 1.0}))
            .collect(),
    );
    assert!(validate_resource(ResourceKind::Template, &too_many).is_err());
}

#[test]
fn table_regional_borders_size_locks_and_rich_cells_validate_and_reject_invalid() {
    let mut doc = full_modern_document();
    doc["table_groups"] = json!([{
        "id": "tbl-rich",
        "rows": 2,
        "columns": 2,
        "x_mm": 2.0,
        "y_mm": 2.0,
        "width_mm": 50.0,
        "height_mm": 20.0,
        "font_size_mm": 2.5,
        "line_width_mm": 0.5,
        "line_style": "solid",
        "padding_mm": 0.4,
        "lock_table_size": true,
        "lock_cell_size": false,
        "borders": {
            "outer": { "style": "solid", "width_mm": 0.6 },
            "inner_h": { "style": "dash", "width_mm": 0.2 },
            "inner_v": { "style": "none", "width_mm": 0.2 }
        },
        "cells": [
            {
                "row": 0, "col": 0, "rowspan": 1, "colspan": 1, "text": "QR-01",
                "kind": "barcode",
                "barcode": {
                    "symbology": "QR_CODE",
                    "size_mode": "mm",
                    "narrow_bar_mm": 0.35,
                    "qr_ec_level": "H",
                    "qr_version": 4,
                    "charset": "UTF-8"
                }
            },
            {
                "row": 0, "col": 1, "rowspan": 1, "colspan": 1, "text": "",
                "kind": "image",
                "image": {
                    "source": "data:image/png;base64,iVBORw0KGgo=",
                    "fit": "cover",
                    "mirror_x": true,
                    "mirror_y": false,
                    "transparent_bg": true,
                    "crop": { "x": 0.05, "y": 0.05, "width": 0.9, "height": 0.9 }
                }
            },
            {
                "row": 1, "col": 0, "rowspan": 1, "colspan": 1, "text": "",
                "kind": "datetime",
                "datetime": {
                    "dt_format": "YYYY/MM/DD",
                    "dt_update_mode": "manual",
                    "dt_fixed_value": "2026-11-30T10:00:00",
                    "dt_half_width": true,
                    "dt_offset": { "years": 0, "months": 6, "weeks": 0, "days": 0, "hours": 0, "minutes": 0 },
                    "dt_offset_field": "保质期",
                    "dt_offset_field_unit": "days",
                    "dt_offset_field_sign": 1
                }
            },
            {
                "row": 1, "col": 1, "rowspan": 1, "colspan": 1, "text": "12345",
                "kind": "barcode",
                "barcode": {
                    "symbology": "CODE_39",
                    "scale": 2,
                    "height": 48,
                    "include_text": true,
                    "check_digit": true,
                    "wide_ratio": "2.5"
                }
            }
        ]
    }]);
    assert!(validate_resource(ResourceKind::Template, &doc).is_ok());

    type Mutator = fn(&mut Value);
    let cases: &[(&str, Mutator)] = &[
        ("unknown border region", |d| {
            d["table_groups"][0]["borders"]["diag"] = json!({"style": "solid", "width_mm": 0.2});
        }),
        ("invalid border style", |d| {
            d["table_groups"][0]["borders"]["outer"]["style"] = json!("double");
        }),
        ("border width too thin", |d| {
            d["table_groups"][0]["borders"]["inner_h"]["width_mm"] = json!(0.02);
        }),
        ("border width too thick", |d| {
            d["table_groups"][0]["borders"]["outer"]["width_mm"] = json!(15.0);
        }),
        ("lock_table_size non-bool", |d| {
            d["table_groups"][0]["lock_table_size"] = json!("yes");
        }),
        ("lock_cell_size non-bool", |d| {
            d["table_groups"][0]["lock_cell_size"] = json!(1);
        }),
        ("bad cell kind", |d| {
            d["table_groups"][0]["cells"][0]["kind"] = json!("shape");
        }),
        ("mm barcode missing narrow_bar_mm", |d| {
            d["table_groups"][0]["cells"][0]["barcode"]
                .as_object_mut()
                .unwrap()
                .remove("narrow_bar_mm");
        }),
        ("bad cell barcode qr_ec_level", |d| {
            d["table_groups"][0]["cells"][0]["barcode"]["qr_ec_level"] = json!("Z");
        }),
        ("bad cell barcode wide_ratio", |d| {
            d["table_groups"][0]["cells"][3]["barcode"]["wide_ratio"] = json!(4.0);
        }),
        ("cell image invalid url", |d| {
            d["table_groups"][0]["cells"][1]["image"]["source"] =
                json!("https://example.com/a.png");
        }),
        ("cell image invalid fit", |d| {
            d["table_groups"][0]["cells"][1]["image"]["fit"] = json!("tile");
        }),
        ("cell image invalid crop", |d| {
            d["table_groups"][0]["cells"][1]["image"]["crop"]["width"] = json!(1.5);
        }),
        ("cell datetime invalid update mode", |d| {
            d["table_groups"][0]["cells"][2]["datetime"]["dt_update_mode"] = json!("never");
        }),
        ("cell datetime non-leap fixed date", |d| {
            d["table_groups"][0]["cells"][2]["datetime"]["dt_fixed_value"] =
                json!("2025-02-29T00:00:00");
        }),
    ];
    for (label, mutate) in cases {
        let mut bad = doc.clone();
        mutate(&mut bad);
        assert!(
            validate_resource(ResourceKind::Template, &bad).is_err(),
            "expected validation error for case: {label}"
        );
    }
}
