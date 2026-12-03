//! Settings offered and refused per Epson model, through the HTTP API. No real device is contacted.
use super::{Server, png};
use base64::{Engine, engine::general_purpose::STANDARD};
use label_printer_platform::model::{Page, Printer};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{io::AsyncReadExt, time::timeout};

const UNREADABLE: &str = "耗材限制未知";

struct Expected {
    model: &'static str,
    /// Whether the status is the 78-byte layout with the cartridge options.
    extended: bool,
    modes: &'static [&'static str],
    continuous: bool,
    detection: bool,
    drop_stop: bool,
    dpi: u32,
    height: u32,
    max_length: u32,
}

const MODELS: [Expected; 5] = [
    Expected {
        model: "LW-Z5000",
        extended: true,
        modes: &["fast", "medium", "slow"],
        continuous: true,
        detection: true,
        drop_stop: true,
        dpi: 300,
        height: 240,
        max_length: 11_811,
    },
    Expected {
        model: "LW-Z5010",
        extended: true,
        modes: &["fast", "medium", "slow"],
        continuous: true,
        detection: true,
        drop_stop: true,
        dpi: 300,
        height: 240,
        max_length: 11_811,
    },
    Expected {
        model: "LW-1000P",
        extended: false,
        modes: &["fast", "slow"],
        continuous: false,
        detection: false,
        drop_stop: false,
        dpi: 360,
        height: 288,
        max_length: 14_173,
    },
    Expected {
        model: "OK1000P",
        extended: false,
        modes: &["fast", "slow"],
        continuous: false,
        detection: false,
        drop_stop: false,
        dpi: 360,
        height: 288,
        max_length: 14_173,
    },
    Expected {
        model: "LW-PX800",
        extended: false,
        modes: &["fast", "slow"],
        continuous: false,
        detection: false,
        drop_stop: false,
        dpi: 360,
        height: 288,
        max_length: 14_173,
    },
];

fn device_at(model: &str, width: u8, endpoint: &str) -> Value {
    json!({"name":format!("Synthetic {model}"),"manufacturer":"Epson","model":model,
        "adapter":"epson_labelworks","endpoint":endpoint,
        "web_url":null,"media_width_mm":width,"enabled":true})
}

/// Every registered device needs its own endpoint; `host` picks a loopback address.
fn device(model: &str, width: u8, host: usize) -> Value {
    device_at(model, width, &format!("tcp://127.0.0.{host}:9100"))
}

/// The cached status of an idle device with 24 mm Normal tape, as the probe stores it.
fn status(reported: &str, extended: bool) -> Value {
    let raw_fields = if extended {
        json!({"TO":0,"TS":0,"T8S":0,"T8O":0,"T8T":0,"T8B":0,"TWS":0,"BR":0})
    } else {
        json!({"TO":0})
    };
    json!({"model":reported,"media_width_mm":24,"media_width_code":5,"media_type":0,
        "media_type_name":"Normal","status":0,"error":0,"error_remain":0,"completed_pages":0,
        "printing_page":0,"job_id":0,"tape_color":1,"ribbon_color":10,"is_big_roll":false,
        "receive_buffer_bytes":0,"warning_code":0,"raw_fields":raw_fields,"warnings":[]})
}

async fn add(server: &Server, index: usize) -> Printer {
    let expected = &MODELS[index];
    let (code, created) = server
        .call(
            Method::POST,
            "/api/printers",
            Some(&device(expected.model, 24, index + 1)),
        )
        .await;
    assert_eq!(code, StatusCode::CREATED, "{created}");
    let stored = server
        .state
        .store
        .printer(created["id"].as_str().unwrap())
        .unwrap()
        .unwrap();
    server.set_capability(&stored, status(expected.model, expected.extended));
    server.state.store.printer(&stored.id).unwrap().unwrap()
}

/// The error text of a preview the server refuses.
async fn refused(server: &Server, printer: &Printer, page: &[u8], settings: Value) -> String {
    let body = json!({"printer_id":printer.id,"pages_base64":[STANDARD.encode(page)],
        "copies":1,"settings":settings});
    let (code, value) = server
        .call(Method::POST, "/api/print/preview", Some(&body))
        .await;
    assert_eq!(code, StatusCode::BAD_REQUEST, "{value}");
    value["error"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn print_capabilities_and_validation_follow_the_configured_epson_model() {
    let server = Server::start().await;
    for (index, expected) in MODELS.iter().enumerate() {
        let printer = add(&server, index).await;
        let path = format!("/api/printers/{}/print-capabilities", printer.id);
        let (code, cap) = server.call(Method::GET, &path, None).await;
        let model = expected.model;
        assert_eq!(code, StatusCode::OK, "{model}: {cap}");
        let fields = &cap["fields"];
        assert_eq!(fields["mode"]["values"], json!(expected.modes), "{model}");
        let listed: Vec<&str> = cap["modes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|mode| mode["id"].as_str().unwrap())
            .collect();
        assert_eq!(listed, expected.modes, "{model}");
        for mode in cap["modes"].as_array().unwrap() {
            assert_eq!(mode["feed_dpi"], expected.dpi, "{model}");
            assert_eq!(mode["head_dpi"], expected.dpi, "{model}");
            assert_eq!(mode["printable_height_points"], expected.height, "{model}");
            assert_eq!(mode["max_length_dots"], expected.max_length, "{model}");
        }
        assert_eq!(fields["half_cut"]["supported"], true, "{model}");
        assert_eq!(
            fields["half_cut_continuous"]["supported"], expected.continuous,
            "{model}"
        );
        assert_eq!(
            fields["half_cut_error_detection"]["supported"], expected.detection,
            "{model}"
        );
        assert_eq!(
            fields["drop_stop"]["supported"], expected.drop_stop,
            "{model}"
        );
        assert_eq!(
            fields["acknowledge_media_recommendations"]["supported"], expected.extended,
            "{model}"
        );
        assert_eq!(fields["density"]["supported"], true, "{model}");
        assert_eq!(fields["chain_print"]["supported"], false, "{model}");
        assert_eq!(fields["margin_mm"]["supported"], false, "{model}");
        assert_eq!(fields["margin_mm"]["adjustable"], false, "{model}");
        assert!(fields["margin_mm"].get("fixed").is_none(), "{model}");
        assert_eq!(fields["margin_mm"]["min"], 0.0, "{model}");
        assert_eq!(fields["margin_mm"]["max"], 0.0, "{model}");
        assert_eq!(
            fields["margin_mm"]["reason"], "余白请在布局中设置",
            "{model}"
        );
        assert_eq!(fields["margin_mm"]["note"], "余白请在布局中设置", "{model}");
        assert!(cap["default_settings"]["margin_mm"].is_null(), "{model}");
        let materials = fields["expected_media_type"]["values"].as_array().unwrap();
        let constraints = &cap["material_constraints"];
        assert_eq!(constraints["limits_readable"], expected.extended, "{model}");
        let hinted = cap["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|warning| warning.as_str().unwrap().contains(UNREADABLE));
        assert_eq!(hinted, !expected.extended, "{model}");
        assert_eq!(cap["device_maintenance"].is_null(), !expected.extended);
        let offered_codes: Vec<u64> = materials
            .iter()
            .map(|m| m["value"].as_u64().unwrap())
            .collect();
        let enabled_codes: Vec<u64> = constraints["material_support"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|s| s["native_print_enabled"] == true)
            .map(|s| s["code"].as_u64().unwrap())
            .collect();
        assert_eq!(offered_codes, enabled_codes, "{model}");
        assert_eq!(offered_codes[0], 0, "{model}");
        for must_have in [0, 1, 16, 17, 112, 146, 147, 150] {
            assert!(
                offered_codes.contains(&must_have),
                "{model} missing {must_have}"
            );
        }
        assert_eq!(offered_codes.contains(&151), expected.extended, "{model}");
        for closed in [64, 81, 84, 96, 144] {
            assert!(
                !offered_codes.contains(&closed),
                "{model} must close {closed}"
            );
        }
        if expected.extended {
            assert_eq!(constraints["raw_tape_options"], 0, "{model}");
        } else {
            // Missing limits on 20-byte status models are never reported as "0".
            assert!(constraints["raw_tape_options"].is_null(), "{model}");
        }

        let page = png(200, expected.height, 0);
        let half = json!({"mode":"slow","half_cut":true});
        let preview = server
            .preview(&printer, std::slice::from_ref(&page), 1, Some(half))
            .await;
        assert_eq!(preview["effective_settings"]["mode"], "slow", "{model}");
        assert_eq!(preview["effective_settings"]["half_cut"], true, "{model}");
        if !expected.modes.contains(&"medium") {
            let error = refused(&server, &printer, &page, json!({"mode":"medium"})).await;
            assert!(error.contains("不支持中速"), "{model}: {error}");
        }
        let continuous = json!({"half_cut":true,"half_cut_continuous":true});
        if expected.continuous {
            server
                .preview(&printer, std::slice::from_ref(&page), 1, Some(continuous))
                .await;
        } else {
            let error = refused(&server, &printer, &page, continuous).await;
            assert!(error.contains("不支持连续半切"), "{model}: {error}");
        }
        let detection = json!({"half_cut_error_detection":true});
        if expected.detection {
            server
                .preview(&printer, std::slice::from_ref(&page), 1, Some(detection))
                .await;
        } else {
            let error = refused(&server, &printer, &page, detection).await;
            assert!(error.contains("不支持半切异常检测"), "{model}: {error}");
        }
        let drop_stop = json!({"cut_mode":"each_label","half_cut":false,"drop_stop":true});
        if expected.drop_stop {
            let preview = server
                .preview(&printer, std::slice::from_ref(&page), 1, Some(drop_stop))
                .await;
            assert_eq!(preview["effective_settings"]["drop_stop"], true, "{model}");
            let bad = refused(
                &server,
                &printer,
                &page,
                json!({"cut_mode":"after_job","drop_stop":true}),
            )
            .await;
            assert!(bad.contains("智能感应裁切"), "{model}: {bad}");
        } else {
            let error = refused(&server, &printer, &page, drop_stop).await;
            assert!(error.contains("不支持智能感应裁切"), "{model}: {error}");
        }
        // Non-zero Epson device margin is refused with Epson's official "余白" term; 0 and null succeed.
        let bad_margin = refused(&server, &printer, &page, json!({"margin_mm":5.0})).await;
        assert_eq!(bad_margin, "余白请在布局中设置", "{model}: {bad_margin}");
        let zero_margin = server
            .preview(
                &printer,
                std::slice::from_ref(&page),
                1,
                Some(json!({"margin_mm":0.0})),
            )
            .await;
        assert!(
            zero_margin["effective_settings"]["margin_mm"].is_null(),
            "{model}"
        );
        assert_eq!(zero_margin["profile"]["margin_dots"], 0, "{model}");
        // An image prepared for the other resolution does not fit this model.
        let foreign = png(200, if expected.dpi == 300 { 288 } else { 240 }, 0);
        refused(&server, &printer, &foreign, json!({})).await;
    }
    assert_eq!(server.count(), 0);
}

#[tokio::test]
async fn configuration_takes_out_what_the_model_lacks_and_widths_follow_the_table() {
    let server = Server::start().await;
    let carried = json!({"mode":"medium","half_cut":true,"half_cut_continuous":true,
        "half_cut_error_detection":true,"drop_stop":true});
    for (index, (proposed_mode, continuous)) in [
        (1, ("medium", true)),
        (2, ("slow", false)),
        (3, ("slow", false)),
        (4, ("slow", false)),
    ] {
        let printer = add(&server, index).await;
        let model = MODELS[index].model;
        let path = format!("/api/printers/{}/print-configuration", printer.id);
        let request = json!({"source":"current","settings":carried});
        let (code, proposal) = server.call(Method::POST, &path, Some(&request)).await;
        assert_eq!(code, StatusCode::OK, "{model}: {proposal}");
        let settings = &proposal["proposed_settings"];
        assert_eq!(settings["mode"], proposed_mode, "{model}");
        assert_eq!(settings["half_cut"], true, "{model}");
        assert_eq!(settings["half_cut_continuous"], continuous, "{model}");
        let detection = MODELS[index].detection;
        assert_eq!(settings["half_cut_error_detection"], detection, "{model}");
        // Carried settings have half_cut=true, so drop_stop is cleared on every model.
        assert_eq!(settings["drop_stop"], false, "{model}");
        assert_eq!(proposal["apply_allowed"], true, "{model}: {proposal}");
        let reason = proposal["changes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|change| change["field"] == "half_cut_error_detection");
        assert_eq!(reason.is_none(), detection, "{model}: {proposal}");
        if let Some(reason) = reason {
            assert!(
                reason["reason"]
                    .as_str()
                    .unwrap()
                    .contains("不支持半切异常检测")
            );
        }
        let unreadable = proposal["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|warning| warning.as_str().unwrap().contains(UNREADABLE));
        assert_eq!(unreadable, !MODELS[index].extended, "{model}");
        // A barcode limits a fast job to the middle speed, or to low speed where none exists.
        let barcode = json!({"source":"current","settings":{"mode":"fast"},
            "content":{"limited_barcodes":1}});
        let (code, proposal) = server.call(Method::POST, &path, Some(&barcode)).await;
        assert_eq!(code, StatusCode::OK, "{model}: {proposal}");
        assert_eq!(
            proposal["proposed_settings"]["mode"], proposed_mode,
            "{model}"
        );
    }
    // Historic Epson print preference carrying a non-zero margin_mm is cleared in both
    // capabilities.last_used_settings and `source: "last_used"` proposals without blocking.
    let z5000 = add(&server, 0).await;
    {
        use label_printer_platform::{
            model::Job,
            native_payload,
            print_settings::{NativeJob, PrintMode, PrintSettings},
        };
        let legacy_job = Job {
            id: "legacy-epson-pref-job".into(),
            printer_id: z5000.id.clone(),
            name: "Legacy Epson".into(),
            document_format: native_payload::MIME.into(),
            copies: 1,
            status: "queued".into(),
            created_at: 1,
            updated_at: 1,
            remote_job_id: None,
            detail: None,
            payload_sha256: "synthetic".into(),
            payload_bytes: 3,
            target_fingerprint: z5000.config.target_fingerprint(),
            recovery: None,
            native: Some(NativeJob {
                settings: PrintSettings {
                    mode: PrintMode::Fast,
                    density: Some(0),
                    margin_mm: Some(5.0),
                    expected_media_type: Some(0),
                    ..Default::default()
                },
                source_pages: 1,
                output_pages: 1,
                codec_version: 1,
                media_signature: label_printer_platform::print_profiles::media_signature(&z5000)
                    .unwrap(),
                assignment: None,
                batch: None,
                confirmed_pages: None,
                recovery: None,
                source_ref: None,
                tiled: false,
            }),
            priority: 50,
            queue_order: 0,
            batch_id: None,
        };
        let stored_job = server
            .state
            .store
            .enqueue(legacy_job, b"png", "legacy-epson-pref", "legacy-fp")
            .unwrap()
            .unwrap()
            .0;
        server.state.store.claim().unwrap().unwrap();
        server
            .state
            .store
            .transition(
                &stored_job.id,
                &["sending"],
                "completed",
                None,
                "synthetic historic completion",
                "test",
            )
            .unwrap();
    }
    let (code, cap) = server
        .call(
            Method::GET,
            &format!("/api/printers/{}/print-capabilities", z5000.id),
            None,
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{cap}");
    assert!(cap["last_used_settings"]["margin_mm"].is_null(), "{cap}");
    let (code, proposal) = server
        .call(
            Method::POST,
            &format!("/api/printers/{}/print-configuration", z5000.id),
            Some(&json!({"source": "last_used"})),
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{proposal}");
    assert_eq!(proposal["apply_allowed"], true, "{proposal}");
    assert!(
        proposal["proposed_settings"]["margin_mm"].is_null(),
        "{proposal}"
    );
    let (code, cur_proposal) = server
        .call(
            Method::POST,
            &format!("/api/printers/{}/print-configuration", z5000.id),
            Some(&json!({"source": "current", "settings": {"mode": "fast", "margin_mm": 5.0}})),
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{cur_proposal}");
    assert!(
        cur_proposal["changes"].as_array().is_some_and(|arr| arr
            .iter()
            .any(|c| c["field"] == "margin_mm" && c["reason"] == "余白请在布局中设置")),
        "{cur_proposal}"
    );

    for (host, (model, width, accepted)) in [
        ("LW-1000P", 4, false),
        ("OK1000P", 4, true),
        ("LW-PX800", 4, true),
        ("LW-PX800", 50, false),
        ("LW-Z5010", 50, true),
        ("LW-Z5020", 24, false),
    ]
    .into_iter()
    .enumerate()
    {
        let request = device(model, width, host + 10);
        let (code, body) = server
            .call(Method::POST, "/api/printers", Some(&request))
            .await;
        let expected = if accepted {
            StatusCode::CREATED
        } else {
            StatusCode::BAD_REQUEST
        };
        assert_eq!(code, expected, "{model} {width} mm: {body}");
    }
}

#[tokio::test]
async fn a_cached_status_of_another_model_blocks_the_preview() {
    let server = Server::start().await;
    let printer = add(&server, 1).await;
    // The device at this address answered as the sibling model with the same status layout.
    server.set_capability(&printer, status("LW-Z5000", true));
    let page = png(200, 240, 0);
    let error = refused(&server, &printer, &page, json!({})).await;
    assert!(error.contains("不符"), "{error}");
    assert_eq!(server.count(), 0);
}

#[tokio::test]
async fn thirty_six_mm_to_0x80_disables_half_cut_in_capabilities_preview_and_automation() {
    let server = Server::start().await;
    let (code, created) = server
        .call(
            Method::POST,
            "/api/printers",
            Some(&device("LW-Z5000", 36, 30)),
        )
        .await;
    assert_eq!(code, StatusCode::CREATED, "{created}");
    let stored = server
        .state
        .store
        .printer(created["id"].as_str().unwrap())
        .unwrap()
        .unwrap();
    let mut wide = status("LW-Z5000", true);
    wide["media_width_mm"] = json!(36);
    wide["media_width_code"] = json!(6);
    wide["raw_fields"]["TO"] = json!(0x80);
    server.set_capability(&stored, wide);
    let printer = server.state.store.printer(&stored.id).unwrap().unwrap();

    let (code, cap) = server
        .call(
            Method::GET,
            &format!("/api/printers/{}/print-capabilities", printer.id),
            None,
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{cap}");
    assert_eq!(cap["fields"]["half_cut"]["supported"], false);
    assert!(
        cap["fields"]["half_cut"]["reason"]
            .as_str()
            .unwrap()
            .contains("36 mm 标签带不支持半切")
    );
    assert_eq!(cap["fields"]["half_cut_continuous"]["supported"], false);

    let page = png(200, 361, 0);
    let err = refused(&server, &printer, &page, json!({"half_cut":true})).await;
    assert!(err.contains("36 mm 标签带不支持半切"), "{err}");

    let (code, proposal) = server
        .call(
            Method::POST,
            &format!("/api/printers/{}/print-configuration", printer.id),
            Some(&json!({"source":"current","settings":{"mode":"fast","half_cut":true}})),
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{proposal}");
    assert_eq!(proposal["proposed_settings"]["half_cut"], false);
    let half_change = proposal["changes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["field"] == "half_cut")
        .unwrap();
    assert!(
        half_change["reason"]
            .as_str()
            .unwrap()
            .contains("36 mm 标签带不支持半切")
    );
}

fn tprt_reply(request: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = request.to_vec();
    out[..4].copy_from_slice(b"tprt");
    out[20..24].copy_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

fn epson_info(name: &[u8]) -> Vec<u8> {
    let mut info = vec![0; 64];
    info[..name.len()].copy_from_slice(name);
    info
}

fn epson_status_78(state: u8, t8o: u8) -> [u8; 78] {
    let mut s = [0; 78];
    s[0] = 78;
    s[1] = state;
    s[3] = 5; // 24 mm Normal
    s[22] = t8o;
    s
}

#[tokio::test]
async fn tape_feed_http_endpoint_enforces_auth_adapter_lock_media_and_audits() {
    let server = Server::start().await;

    // Non-Epson (Brother) printer is rejected with 400.
    let brother = server
        .printer(
            "tcp://127.0.0.50:19100",
            json!({"model_code":112,"media_width_mm":12,"media_type":1,"error_1":0,"error_2":0,
            "state_type":0,"phase_type":0,"extended_error":0,"country_code":48,"battery_level":4,
            "media_width_code":12,"media_length_mm":0,"mode":0,"phase_number":0,
            "notification_number":0,"tape_color":1,"text_color":8,"raw_status_hex":"synthetic"}),
        )
        .await;
    let unauth = server
        .client
        .post(format!(
            "{}/api/printers/{}/tape-feed",
            server.base, brother.id
        ))
        .header("content-type", "application/json")
        .body(serde_json::to_vec(&json!({"cut": false})).unwrap())
        .send()
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);
    let (code, body) = server
        .call(
            Method::POST,
            &format!("/api/printers/{}/tape-feed", brother.id),
            Some(&json!({"cut":false})),
        )
        .await;
    assert_eq!(code, StatusCode::BAD_REQUEST, "{body}");

    // Loopback Epson simulator on dynamic loopback :9100: feed & feed-and-cut both succeed and audit.
    let (tcp, udp, addr) = super::test_ports::bind_loopback_pair_on_port(9100).await;
    let endpoint = format!("tcp://{addr}");
    let (code, created) = server
        .call(
            Method::POST,
            "/api/printers",
            Some(&device_at("LW-Z5000", 24, &endpoint)),
        )
        .await;
    assert_eq!(code, StatusCode::CREATED, "{created}");
    let printer_id = created["id"].as_str().unwrap().to_owned();

    // Holding the endpoint device lock makes tape-feed return 409 immediately.
    let gate = server.state.device_lock(&endpoint).await;
    let hold = gate.lock_owned().await;
    let (code, body) = server
        .call(
            Method::POST,
            &format!("/api/printers/{printer_id}/tape-feed"),
            Some(&json!({"cut":false})),
        )
        .await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    drop(hold);

    // Run two full operations: cut=false then cut=true.
    let tcp_peer = tokio::spawn(async move {
        for expected in [
            b"\x1b{\x04+\x00+}".as_slice(),
            b"\x1b{\x04+\x01,}".as_slice(),
        ] {
            let (mut stream, _) = tcp.accept().await.unwrap();
            let mut data = Vec::new();
            stream.read_to_end(&mut data).await.unwrap();
            assert_eq!(data, expected);
        }
    });
    let udp_peer = tokio::spawn(async move {
        for _ in 0..2 {
            let mut reads = 0;
            loop {
                let mut packet = [0; 32];
                let (_, peer) = timeout(Duration::from_secs(5), udp.recv_from(&mut packet))
                    .await
                    .unwrap()
                    .unwrap();
                let command = u32::from_be_bytes(packet[16..20].try_into().unwrap());
                let payload = match command {
                    5 => epson_info(b"EPSON LW-Z5000"),
                    2..=4 => vec![3, 0, 0],
                    0x101 => vec![],
                    0x100 => vec![0x10],
                    1 => {
                        reads += 1;
                        epson_status_78(if reads == 4 { 1 } else { 0 }, 0).to_vec()
                    }
                    _ => panic!("unexpected command {command}"),
                };
                udp.send_to(&tprt_reply(&packet, &payload), peer)
                    .await
                    .unwrap();
                if command == 3 {
                    break;
                }
            }
        }
    });
    for cut in [false, true] {
        let (code, body) = server
            .call(
                Method::POST,
                &format!("/api/printers/{printer_id}/tape-feed"),
                Some(&json!({"cut":cut})),
            )
            .await;
        assert_eq!(code, StatusCode::OK, "{body}");
        assert_eq!(body["cut"], cut);
        assert_eq!(body["printer"]["status"], "ready");
    }
    tcp_peer.await.unwrap();
    udp_peer.await.unwrap();

    // Cut-prohibited cartridge (T8O=0x20) refuses cut=true (400) before TCP.
    let (tcp2, udp2, addr2) = super::test_ports::bind_loopback_pair_on_port(9100).await;
    let endpoint2 = format!("tcp://{addr2}");
    let (code, created2) = server
        .call(
            Method::POST,
            "/api/printers",
            Some(&device_at("LW-Z5000", 24, &endpoint2)),
        )
        .await;
    assert_eq!(code, StatusCode::CREATED, "{created2}");
    let printer2_id = created2["id"].as_str().unwrap().to_owned();
    let udp2_peer = tokio::spawn(async move {
        for _ in 0..2 {
            let mut packet = [0; 32];
            let (_, peer) = timeout(Duration::from_secs(5), udp2.recv_from(&mut packet))
                .await
                .unwrap()
                .unwrap();
            let command = u32::from_be_bytes(packet[16..20].try_into().unwrap());
            let payload = if command == 5 {
                epson_info(b"EPSON LW-Z5000")
            } else {
                epson_status_78(0, 0x20).to_vec()
            };
            udp2.send_to(&tprt_reply(&packet, &payload), peer)
                .await
                .unwrap();
        }
    });
    let (code, body) = server
        .call(
            Method::POST,
            &format!("/api/printers/{printer2_id}/tape-feed"),
            Some(&json!({"cut":true})),
        )
        .await;
    assert_eq!(code, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        timeout(Duration::from_millis(80), tcp2.accept())
            .await
            .is_err()
    );
    udp2_peer.await.unwrap();

    // A printer with a currently sending job refuses tape-feed with 409.
    let page = png(200, 240, 0);
    let stored = server.state.store.printer(&printer_id).unwrap().unwrap();
    let (code, _) = server
        .call(
            Method::POST,
            "/api/jobs",
            Some(&json!({
                "printer_id": stored.id,
                "name": "Sending blocker",
                "document_format": "image/png",
                "copies": 1,
                "payload_base64": STANDARD.encode(&page),
                "idempotency_key": "tape-feed-sending-blocker-1"
            })),
        )
        .await;
    assert_eq!(code, StatusCode::CREATED);
    let claimed = server.state.store.claim().unwrap().unwrap();
    assert_eq!(claimed.0.status, "sending");
    let (code, body) = server
        .call(
            Method::POST,
            &format!("/api/printers/{printer_id}/tape-feed"),
            Some(&json!({"cut":false})),
        )
        .await;
    assert_eq!(code, StatusCode::CONFLICT, "{body}");
    assert!(body["error"].as_str().unwrap().contains("正在打印"));

    // Verify audit trail recorded success and failure entries.
    let audits = server.state.store.audits(&Page::default()).unwrap();
    let actions: Vec<&str> = audits["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["action"].as_str().unwrap())
        .collect();
    assert!(actions.contains(&"printer.tape_feed"), "{actions:?}");
    assert!(actions.contains(&"printer.tape_feed_cut"), "{actions:?}");
    assert!(actions.contains(&"printer.tape_feed_failed"), "{actions:?}");
}
