use super::*;

#[tokio::test]
async fn design_can_match_both_vendors_before_each_renders_at_native_dpi() {
    let server = Server::start().await;
    let brother = server
        .printer("tcp://127.0.0.1:19501", capabilities(1, 1))
        .await;
    let request = json!({"name":"Loopback Epson","manufacturer":"Epson","model":"LW-Z5000","adapter":"epson_labelworks","endpoint":"tcp://127.0.0.1:9100","media_width_mm":24});
    let (code, device) = server
        .call(Method::POST, "/api/printers", Some(&request))
        .await;
    assert_eq!(code, StatusCode::CREATED, "{device}");
    let epson = server
        .state
        .store
        .printer(device["id"].as_str().unwrap())
        .unwrap()
        .unwrap();
    server.set_capability(&epson,json!({"model":"LW-Z5000","media_width_mm":24,"media_width_code":5,"media_type":0,"media_type_name":"Normal","status":0,
        "error":0,"error_remain":0,"completed_pages":0,"printing_page":0,"job_id":0,"tape_color":1,"ribbon_color":10,"is_big_roll":false,
        "receive_buffer_bytes":4096,"warning_code":0,"raw_fields":{"T8O":0,"TS":0,"TO":0,"TWS":0},"warnings":[]}));
    let path = "/api/print/match-design";
    let mut design =
        json!({"length_mm":60,"height_mm":9,"family":"ordinary","content":{"bitmap_images":1}});
    let (code, matched) = server.call(Method::POST, path, Some(&design)).await;
    assert_eq!(code, StatusCode::OK, "{matched}");
    let options = matched["candidates"].as_array().unwrap();
    assert_eq!(options.len(), 2);
    assert!(options.iter().all(|p| p["eligible"] == true));
    assert_eq!(matched["selected_printer_id"], brother.id); // Less unused physical height.
    let a = options
        .iter()
        .find(|p| p["printer_id"] == brother.id)
        .unwrap();
    let b = options
        .iter()
        .find(|p| p["printer_id"] == epson.id)
        .unwrap();
    assert_eq!(a["length_dots"], 850);
    assert_eq!(b["length_dots"], 709);
    assert_eq!(b["settings"]["mode"], "slow"); // Original image-content recommendation.
    assert_eq!(
        a["design_height_dots"].as_u64().unwrap() + a["bottom_padding_dots"].as_u64().unwrap(),
        150
    );
    assert_eq!(
        b["design_height_dots"].as_u64().unwrap() + b["bottom_padding_dots"].as_u64().unwrap(),
        240
    );
    // Explicit 5 mm feed margin: Brother subtracts 2 * 71 dots (~5.009 mm) while Epson keeps full 60 mm (709 dots).
    let mut with_margin = design.clone();
    with_margin["feed_margin_mm"] = json!(5.0);
    let (code, margined) = server.call(Method::POST, path, Some(&with_margin)).await;
    assert_eq!(code, StatusCode::OK, "{margined}");
    let m_options = margined["candidates"].as_array().unwrap();
    let ma = m_options
        .iter()
        .find(|p| p["printer_id"] == brother.id)
        .unwrap();
    let mb = m_options
        .iter()
        .find(|p| p["printer_id"] == epson.id)
        .unwrap();
    assert_eq!(ma["length_dots"], 708);
    assert_eq!(ma["profile"]["margin_dots"], 71);
    assert_eq!(mb["length_dots"], 709);
    assert_eq!(mb["profile"]["margin_dots"], 0);
    assert!(mb["settings"]["margin_mm"].is_null());
    design["mode"] = json!("slow");
    let (_, only) = server.call(Method::POST, path, Some(&design)).await;
    assert_eq!(only["selected_printer_id"], epson.id);
    design["tape_width_mm"] = json!(12);
    let (_, none) = server.call(Method::POST, path, Some(&design)).await;
    assert_eq!(none["selected_printer_id"], Value::Null);
    assert!(
        none["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["eligible"] == false)
    );
    design["height_mm"] = json!(-1);
    assert_eq!(
        server.call(Method::POST, path, Some(&design)).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(server.count(), 0);
}

#[tokio::test]
async fn removed_stock_routes_and_request_fields_are_rejected() {
    let server = Server::start().await;
    let p = server
        .printer("tcp://127.0.0.1:19501", capabilities(1, 1))
        .await;
    let stock_path = format!("/api/printers/{}/stock", p.id);
    assert_eq!(
        server.call(Method::GET, &stock_path, None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        server
            .call(
                Method::PUT,
                &stock_path,
                Some(&json!({"expected_binding": null, "identity": {"sku": "TZe-231", "preprinted": false}}))
            )
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        server
            .call(
                Method::DELETE,
                &stock_path,
                Some(&json!({"expected_binding": null}))
            )
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let (_, cap) = server
        .call(
            Method::GET,
            &format!("/api/printers/{}/print-capabilities", p.id),
            None,
        )
        .await;
    assert!(cap.get("stock").is_none(), "{cap}");

    let pages = vec![png(57, 150, 0)];
    let preview = server.preview(&p, &pages, 1, None).await;
    assert!(preview.get("required_stock").is_none(), "{preview}");

    let legacy_stock = json!({"sku": "TZe-231", "pattern": null, "preprinted": false});
    let mut bad_preview = json!({
        "printer_id": p.id,
        "pages_base64": [STANDARD.encode(&pages[0])],
        "required_stock": legacy_stock
    });
    assert_eq!(
        server
            .call(Method::POST, "/api/print/preview", Some(&bad_preview))
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    bad_preview
        .as_object_mut()
        .unwrap()
        .remove("required_stock");
    assert_eq!(
        server
            .call(Method::POST, "/api/print/preview", Some(&bad_preview))
            .await
            .0,
        StatusCode::OK
    );

    let mut bad_native = create_body(&p, &pages, 1, &preview, "reject-legacy-stock-field");
    bad_native["required_stock"] = legacy_stock.clone();
    assert_eq!(
        server
            .call(Method::POST, "/api/jobs/native", Some(&bad_native))
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    let bad_design = json!({
        "length_mm": 60,
        "height_mm": 8,
        "family": "ordinary",
        "required_stock": legacy_stock
    });
    assert_eq!(
        server
            .call(Method::POST, "/api/print/match-design", Some(&bad_design))
            .await
            .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(server.count(), 0);
}

#[tokio::test]
async fn epson_ribbon_instructions_override_permissive_status_and_explicit_acknowledgement() {
    let s = Server::start().await;
    let p = s
        .state
        .store
        .add_printer(
            serde_json::from_value(json!({
                "name":"Epson fixture","manufacturer":"Epson","model":"LW-Z5000","adapter":"epson_labelworks",
                "endpoint":"tcp://127.0.0.1:9100","media_width_mm":12,"enabled":true
            }))
            .unwrap(),
        )
        .unwrap();
    let mut status = json!({"model":"LW-Z5000","media_width_mm":12,"media_width_code":3,"media_type":0,
        "media_type_name":"Normal","status":0,"error":0,"error_remain":0,"completed_pages":0,"printing_page":0,"job_id":0,
        "tape_color":1,"ribbon_color":10,"is_big_roll":false,"receive_buffer_bytes":4096,"warning_code":0,
        "raw_fields":{"T8O":0,"TS":0,"TO":0,"TWS":0},"warnings":[]});
    let cap_path = format!("/api/printers/{}/print-capabilities", p.id);
    let config_path = format!("/api/printers/{}/print-configuration", p.id);
    let pages = vec![png(200, 120, 0)];
    for code in [146, 150] {
        status["media_type"] = json!(code);
        s.set_capability(&p, status.clone());
        let (rc, cap) = s.call(Method::GET, &cap_path, None).await;
        assert_eq!(rc, StatusCode::OK, "{cap}");
        assert_eq!(cap["material_constraints"]["raw_tape_options"], 0);
        assert_eq!(cap["material_constraints"]["manual_cut_only"], true);
        assert_eq!(cap["fields"]["cut_mode"]["values"], json!(["none"]));
        assert_eq!(cap["fields"]["half_cut"]["supported"], false);
        assert_eq!(cap["default_settings"]["cut_mode"], "none");
        let safe = s.preview(&p, &pages, 1, None).await;
        assert_eq!(safe["cut_after"], json!([false]));
        let mut body = create_body(&p, &pages, 1, &safe, &format!("reject-cutter-media-{code}"));
        body["settings"]["cut_mode"] = json!("each_label");
        body["settings"]["acknowledge_media_recommendations"] = json!(true);
        assert_eq!(
            s.call(Method::POST, "/api/jobs/native", Some(&body))
                .await
                .0,
            StatusCode::BAD_REQUEST
        );
        let (rc, fix) = s
            .call(
                Method::POST,
                &config_path,
                Some(&json!({"source":"current","settings":body["settings"]})),
            )
            .await;
        assert_eq!(rc, StatusCode::OK, "{fix}");
        assert_eq!(fix["proposed_settings"]["cut_mode"], "none");
        let change = fix["changes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["field"] == "cut_mode")
            .unwrap();
        assert!(change["reason"].as_str().unwrap().contains("剪刀"));
        assert!(
            change["evidence"]
                .as_str()
                .unwrap()
                .contains("官方耗材说明")
        );
    }
    assert_eq!(s.count(), 0);
}

#[tokio::test]
async fn offline_fixed_printer_cannot_be_marked_eligible_using_historical_ready_capabilities() {
    let s = Server::start().await;
    let p = s.printer("tcp://127.0.0.1:19145", capabilities(1, 1)).await;
    let pages = vec![png(57, 150, 0)];
    let preview = s.preview(&p, &pages, 1, None).await;
    let body = create_body(&p, &pages, 1, &preview, "offline-fixed");
    s.state
        .store
        .probe_result(
            &p.id,
            &p.config.target_fingerprint(),
            "offline",
            None,
            Some("synthetic".into()),
        )
        .unwrap();
    let request = json!({"printer_id":p.id,"pages_base64":[STANDARD.encode(&pages[0])]});
    assert_eq!(
        s.call(Method::POST, "/api/print/preview", Some(&request))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        s.call(Method::POST, "/api/jobs/native", Some(&body))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(s.count(), 0);
}

#[tokio::test]
async fn changing_fixed_endpoint_after_preview_requires_fresh_confirmation_even_on_identical_media()
{
    let s = Server::start().await;
    let p = s.printer("tcp://127.0.0.1:19501", capabilities(1, 1)).await;
    let pages = vec![png(57, 150, 0)];
    let preview = s.preview(&p, &pages, 1, None).await;
    let body = create_body(&p, &pages, 1, &preview, "frozen-endpoint-change");
    let mut config = p.config.clone();
    config.endpoint = "tcp://127.0.0.1:19503".into();
    let changed = s
        .state
        .store
        .replace_printer(&p.id, config)
        .unwrap()
        .unwrap();
    s.set_capability(&changed, capabilities(1, 1));
    let (code, error) = s.call(Method::POST, "/api/jobs/native", Some(&body)).await;
    assert_eq!(code, StatusCode::CONFLICT, "{error}");
    assert_eq!(s.count(), 0);
    let updated = s.preview(&changed, &pages, 1, None).await;
    assert_eq!(updated["media_signature"], preview["media_signature"]);
    assert_ne!(updated["target_fingerprint"], preview["target_fingerprint"]);
    let new = create_body(&changed, &pages, 1, &updated, "fresh-endpoint-choice");
    assert_eq!(
        s.call(Method::POST, "/api/jobs/native", Some(&new)).await.0,
        StatusCode::CREATED
    );
}
