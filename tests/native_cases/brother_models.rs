//! Brother models of the table over the HTTP API: each takes the limits of its series.
use super::{Server, capabilities, png};
use base64::{Engine, engine::general_purpose::STANDARD};
use label_printer_platform::model::Printer;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

/// A device of the given model with 12 mm laminated tape, as its status block would report it.
async fn add(server: &Server, model: &str, code: u8, host: u8) -> Printer {
    let body = json!({"name":format!("Synthetic {model}"),"manufacturer":"Brother","model":model,
        "adapter":"brother_raster","endpoint":format!("tcp://127.0.0.{host}:9100"),
        "web_url":null,"media_width_mm":12,"enabled":true});
    let (status, created) = server
        .call(Method::POST, "/api/printers", Some(&body))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let id = created["id"].as_str().unwrap();
    let stored = server.state.store.printer(id).unwrap().unwrap();
    let mut reported = capabilities(1, 1);
    reported["model_code"] = json!(code);
    server.set_capability(&stored, reported);
    server.state.store.printer(id).unwrap().unwrap()
}

async fn preview(
    server: &Server,
    printer: &Printer,
    page: &[u8],
    copies: u16,
) -> (StatusCode, Value) {
    let body =
        json!({"printer_id":printer.id,"pages_base64":[STANDARD.encode(page)],"copies":copies});
    server
        .call(Method::POST, "/api/print/preview", Some(&body))
        .await
}

#[tokio::test]
async fn single_png_upload_uses_the_registered_brother_head() {
    let server = Server::start().await;
    let p = add(&server, "PT-P750W", 0x68, 2).await;
    let body = json!({"printer_id":p.id, "name":"单页","copies":1,"document_format":"image/png",
        "payload_base64":STANDARD.encode(png(100,70,0)), "idempotency_key":"single-narrow-head"});
    let (status, result) = server.call(Method::POST, "/api/jobs", Some(&body)).await;
    assert_eq!(status, StatusCode::CREATED, "{result}");
}

#[tokio::test]
async fn copies_and_modes_follow_the_series_of_the_configured_brother_model() {
    let server = Server::start().await;
    // 180 dpi head: 12 mm tape prints 70 pins. The official editor sends this series 200 copies at most.
    let narrow = add(&server, "PT-P750W", 0x68, 2).await;
    let page = png(100, 70, 0);
    let (code, value) = preview(&server, &narrow, &page, 200).await;
    assert_eq!(code, StatusCode::OK, "{value}");
    assert_eq!(value["output_order"].as_array().unwrap().len(), 200);
    let (code, value) = preview(&server, &narrow, &page, 201).await;
    assert_eq!(code, StatusCode::BAD_REQUEST, "{value}");
    assert!(value["error"].as_str().unwrap().contains("最多打印 200 份"));
    // PT-D800W takes the commands of the PT-P900 series: 150 pins on 12 mm tape, no quality priority.
    let wide = add(&server, "PT-D800W", 0x6E, 3).await;
    let page = png(100, 150, 0);
    let (code, value) = preview(&server, &wide, &page, 201).await;
    assert_eq!(code, StatusCode::OK, "{value}");
    let path = format!("/api/printers/{}/print-capabilities", wide.id);
    let (code, cap) = server.call(Method::GET, &path, None).await;
    assert_eq!(code, StatusCode::OK, "{cap}");
    let modes: Vec<&str> = cap["modes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|mode| mode["id"].as_str().unwrap())
        .collect();
    assert_eq!(modes, ["standard", "high_resolution", "fast"]);
    assert_eq!(cap["copies"]["max"], 1000);
    let body = json!({"printer_id":wide.id,"pages_base64":[STANDARD.encode(&page)],"copies":1,
        "settings":{"mode":"high_quality"}});
    let (code, value) = server
        .call(Method::POST, "/api/print/preview", Some(&body))
        .await;
    assert_eq!(code, StatusCode::BAD_REQUEST, "{value}");
    // PT-P750Wc is a native networked model (Wi-Fi + USB, 180 dpi, 35-dot minimum).
    let p750wc = add(&server, "PT-P750Wc", 0x84, 5).await;
    let (code, value) = preview(&server, &p750wc, &png(35, 70, 0), 1).await;
    assert_eq!(code, StatusCode::OK, "{value}");
    let (code, _) = preview(&server, &p750wc, &png(34, 70, 0), 1).await;
    assert_eq!(code, StatusCode::BAD_REQUEST);
    // PT-9800PCN is a native 384-pin LAN+USB model supporting TZ laminated/non-laminated and HG tape.
    let p9800 = add(&server, "PT-9800PCN", 0x61, 4).await;
    let (code, cap9800) = server
        .call(
            Method::GET,
            &format!("/api/printers/{}/print-capabilities", p9800.id),
            None,
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{cap9800}");
    assert_eq!(
        cap9800["fields"]["mode"]["values"],
        json!(["standard", "high_resolution", "fast"])
    );
    assert!(
        cap9800["fields"]["expected_media_type"]["values"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["value"] == 9)
    );
    assert_eq!(cap9800["copies"]["max"], 1000);
    // Standard on 12 mm laminated tape succeeds (150 pins); HighResolution on laminated tape fails.
    let (code, value) = preview(&server, &p9800, &png(57, 150, 0), 1).await;
    assert_eq!(code, StatusCode::OK, "{value}");
    let hi_on_tz = json!({"printer_id":p9800.id,"pages_base64":[STANDARD.encode(png(114, 150, 0))],
        "copies":1,"settings":{"mode":"high_resolution"}});
    let (code, _) = server
        .call(Method::POST, "/api/print/preview", Some(&hi_on_tz))
        .await;
    assert_eq!(code, StatusCode::BAD_REQUEST);
    // Switch loaded media to HG tape (0x09, color bytes 0): HighResolution succeeds.
    let mut hg_cap = capabilities(0x09, 1);
    hg_cap["model_code"] = json!(0x61);
    hg_cap["tape_color"] = json!(0);
    hg_cap["text_color"] = json!(0);
    hg_cap["battery_level"] = json!(0);
    server.set_capability(&p9800, hg_cap);
    let hi_on_hg = json!({"printer_id":p9800.id,"pages_base64":[STANDARD.encode(png(114, 150, 0))],
        "copies":1,"settings":{"mode":"high_resolution","half_cut":true}});
    let (code, value) = server
        .call(Method::POST, "/api/print/preview", Some(&hi_on_hg))
        .await;
    assert_eq!(code, StatusCode::OK, "{value}");
    // A model outside the native table cannot be configured for the native adapter at all.
    let unlisted = json!({"name":"Synthetic","manufacturer":"Brother","model":"PT-N30BT",
        "adapter":"brother_raster","endpoint":"tcp://127.0.0.6:9100","web_url":null,
        "media_width_mm":12,"enabled":true});
    let (code, _) = server
        .call(Method::POST, "/api/printers", Some(&unlisted))
        .await;
    assert_eq!(code, StatusCode::BAD_REQUEST);
    assert_eq!(server.count(), 0);
}

#[tokio::test]
async fn pt_p950nw_serves_hs_3_to_1_and_fle_over_http_api() {
    let server = Server::start().await;
    // PT-P950NW with HS 3:1 (media type 0x17, width code 11 -> 11.2 mm, 100 printable pins).
    let hs3_body = json!({"name":"Synthetic P950 HS3","manufacturer":"Brother","model":"PT-P950NW",
        "adapter":"brother_raster","endpoint":"tcp://127.0.0.11:9100","web_url":null,
        "media_width_mm":11,"enabled":true});
    let (status, created) = server
        .call(Method::POST, "/api/printers", Some(&hs3_body))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let hs3_id = created["id"].as_str().unwrap().to_owned();
    let stored = server.state.store.printer(&hs3_id).unwrap().unwrap();
    let mut cap_hs3 = capabilities(0x17, 0x70);
    cap_hs3["media_width_mm"] = json!(11);
    cap_hs3["media_width_code"] = json!(11);
    server.set_capability(&stored, cap_hs3);
    let (code, cap) = server
        .call(
            Method::GET,
            &format!("/api/printers/{hs3_id}/print-capabilities"),
            None,
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{cap}");
    assert_eq!(cap["modes"][0]["printable_height_points"], 100);
    assert_eq!(cap["modes"][0]["margin_dots"], 28);
    assert_eq!(cap["fields"]["cut_mode"]["values"], json!(["none"]));
    let ok_hs3 = json!({"printer_id":hs3_id,"pages_base64":[STANDARD.encode(png(100, 100, 0))],
        "copies":1,"settings":cap["default_settings"]});
    let (code, preview_hs3) = server
        .call(Method::POST, "/api/print/preview", Some(&ok_hs3))
        .await;
    assert_eq!(code, StatusCode::OK, "{preview_hs3}");
    assert_eq!(preview_hs3["cut_after"], json!([false]));
    let bad_hs3 = json!({"printer_id":hs3_id,"pages_base64":[STANDARD.encode(png(100, 150, 0))],
        "copies":1,"settings":cap["default_settings"]});
    let (code, _) = server
        .call(Method::POST, "/api/print/preview", Some(&bad_hs3))
        .await;
    assert_eq!(code, StatusCode::BAD_REQUEST);

    // PT-P950NW with FLe 21 × 45 mm (media type 0x13, width 21, length 45 -> 254 × 496 dots).
    let fle_body = json!({"name":"Synthetic P950 FLe","manufacturer":"Brother","model":"PT-P950NW",
        "adapter":"brother_raster","endpoint":"tcp://127.0.0.12:9100","web_url":null,
        "media_width_mm":21,"enabled":true});
    let (status, created) = server
        .call(Method::POST, "/api/printers", Some(&fle_body))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let fle_id = created["id"].as_str().unwrap().to_owned();
    let stored = server.state.store.printer(&fle_id).unwrap().unwrap();
    let mut cap_fle = capabilities(0x13, 1);
    cap_fle["media_width_mm"] = json!(21);
    cap_fle["media_width_code"] = json!(21);
    cap_fle["media_length_mm"] = json!(45);
    server.set_capability(&stored, cap_fle);
    let (code, cap) = server
        .call(
            Method::GET,
            &format!("/api/printers/{fle_id}/print-capabilities"),
            None,
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{cap}");
    assert_eq!(cap["modes"][0]["printable_height_points"], 254);
    assert_eq!(cap["modes"][0]["min_length_dots"], 496);
    assert_eq!(cap["modes"][0]["max_length_dots"], 496);
    assert_eq!(cap["modes"][0]["margin_dots"], 70);
    assert_eq!(cap["fields"]["cut_mode"]["values"], json!(["each_label"]));
    assert_eq!(cap["fields"]["margin_mm"]["supported"], false);
    assert_eq!(cap["fields"]["mirror"]["supported"], false);
    let ok_fle = json!({"printer_id":fle_id,"pages_base64":[STANDARD.encode(png(496, 254, 0))],
        "copies":1,"settings":cap["default_settings"]});
    let (code, preview_fle) = server
        .call(Method::POST, "/api/print/preview", Some(&ok_fle))
        .await;
    assert_eq!(code, StatusCode::OK, "{preview_fle}");
    assert_eq!(preview_fle["cut_after"], json!([true]));
    // Wrong raster length (495 instead of 496) or forbidden mirror/no-cut option is rejected.
    let short_fle = json!({"printer_id":fle_id,"pages_base64":[STANDARD.encode(png(495, 254, 0))],
        "copies":1,"settings":cap["default_settings"]});
    let (code, _) = server
        .call(Method::POST, "/api/print/preview", Some(&short_fle))
        .await;
    assert_eq!(code, StatusCode::BAD_REQUEST);
    let mut mirrored = cap["default_settings"].clone();
    mirrored["mirror"] = json!(true);
    let mirror_fle = json!({"printer_id":fle_id,"pages_base64":[STANDARD.encode(png(496, 254, 0))],
        "copies":1,"settings":mirrored});
    let (code, _) = server
        .call(Method::POST, "/api/print/preview", Some(&mirror_fle))
        .await;
    assert_eq!(code, StatusCode::BAD_REQUEST);

    // Models without that width code still refuse unsupported widths at registration time.
    for (model, host, bad_width) in [("PT-P750W", 13, 31u8), ("PT-P750Wc", 14, 21u8)] {
        let body = json!({"name":format!("Synthetic {model}"),"manufacturer":"Brother","model":model,
            "adapter":"brother_raster","endpoint":format!("tcp://127.0.0.{host}:9100"),
            "web_url":null,"media_width_mm":bad_width,"enabled":true});
        let (code, _) = server
            .call(Method::POST, "/api/printers", Some(&body))
            .await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{model} width {bad_width}");
    }
}
