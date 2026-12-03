//! Regression tests ensuring defensive disclaimers are omitted from API responses and completed jobs.
use super::{Server, capabilities, create_body, frame, png};
use label_printer_platform::worker;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::timeout,
};

#[tokio::test]
async fn preview_capabilities_and_completed_jobs_omit_defensive_disclaimers() {
    const FORBIDDEN: &[&str] = &[
        "无法确定预印图案",
        "偏离建议的设置需在预览时确认",
        "切割标记表示下发策略",
        "请以实际纸带核对",
        "TR=0表示SDK的Normal类别",
        "编码成功不等于特定扫描器可读",
        "临时切换Raster",
        "本结果只是一份可审核的配置提案",
        "版式、文件格式与物理耗材分别识别",
        "同规格换卷后须现场重新登记",
        "颜色仅用于界面示意",
    ];
    const FORBIDDEN_USER_TEXT: &[&str] = &[
        "按设备回报",
        "设备回报",
        "设备自报",
        "SDK",
        "驱动默认",
        "状态位",
        "状态网页",
        "设备网页",
        "SNMP",
        "Raster",
        "P-touch Template",
        "栅格",
        "光栅",
        "点阵",
        "量化",
        "取整",
        "签名",
        "指纹",
        "冻结",
        "幂等",
        "复核",
        "锁内",
        "依据：",
        "待实机验证",
        "仅官方资料",
        "软件展开",
        "原厂 Windows",
        "T8O",
        "TR=",
        "ER=",
        "WA=",
        "ST=",
        "0x",
        "余白",
        "留白",
        "纸带",
        "胶带",
        "介质",
        "作业",
        "Hello Kitty",
        "重复节距",
        "相位",
        "请注意",
        "仅供参考",
        "以实际为准",
        "不会静默",
    ];
    fn check_user_fields(label: &str, key: Option<&str>, value: &Value) {
        const USER_KEYS: &[&str] = &[
            "label",
            "title",
            "note",
            "reason",
            "reasons",
            "evidence",
            "error",
            "detail",
            "tip",
            "warnings",
            "unresolved",
            "limitations",
            "action",
            "description",
            "summary",
            "family",
        ];
        const ALLOWED_EPSON_YUBAI: &[&str] =
            &["余白请在布局中设置", "设备余白已清除，请在布局中设置"];
        match value {
            Value::String(s) => {
                if key.is_some_and(|k| USER_KEYS.contains(&k)) {
                    for term in FORBIDDEN_USER_TEXT {
                        if *term == "余白"
                            && label.starts_with("epson ")
                            && ALLOWED_EPSON_YUBAI.contains(&s.as_str())
                        {
                            continue;
                        }
                        assert!(
                            !s.contains(term),
                            "{label}.{k} must not contain `{term}`: {s}",
                            k = key.unwrap_or("")
                        );
                    }
                }
            }
            Value::Array(items) => {
                for item in items {
                    check_user_fields(label, key, item);
                }
            }
            Value::Object(map) => {
                for (k, v) in map {
                    check_user_fields(label, Some(k.as_str()), v);
                }
            }
            _ => {}
        }
    }
    let assert_clean = |label: &str, payload: &Value| {
        let text = payload.to_string();
        for phrase in FORBIDDEN {
            assert!(
                !text.contains(phrase),
                "{label} must not contain defensive disclaimer `{phrase}`: {text}"
            );
        }
        check_user_fields(label, None, payload);
    };

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("tcp://{}", listener.local_addr().unwrap());
    let s = Server::start().await;

    // Ready Brother printer with standard laminated tape.
    let brother = s.printer(&endpoint, capabilities(1, 1)).await;
    let (_, b_cap) = s
        .call(
            Method::GET,
            &format!("/api/printers/{}/print-capabilities", brother.id),
            None,
        )
        .await;
    assert_eq!(b_cap["warnings"], json!([]));
    assert_clean("brother capabilities", &b_cap);

    let b_pages = vec![png(57, 150, 0)];
    let b_preview = s.preview(&brother, &b_pages, 1, None).await;
    assert_eq!(b_preview["warnings"], json!([]));
    assert_clean("brother preview", &b_preview);

    // Ready Epson LW-Z5000 with Normal 24 mm tape.
    let (code, created_e) = s
        .call(
            Method::POST,
            "/api/printers",
            Some(&json!({
                "name": "Synthetic Epson", "manufacturer": "Epson", "model": "LW-Z5000",
                "adapter": "epson_labelworks", "endpoint": "tcp://127.0.0.2:9100",
                "web_url": null, "media_width_mm": 24, "enabled": true
            })),
        )
        .await;
    assert_eq!(code, StatusCode::CREATED, "{created_e}");
    let epson = s
        .state
        .store
        .printer(created_e["id"].as_str().unwrap())
        .unwrap()
        .unwrap();
    s.set_capability(
        &epson,
        json!({
            "model": "LW-Z5000", "media_width_mm": 24, "media_width_code": 5,
            "media_type": 0, "media_type_name": "Normal", "status": 0, "error": 0,
            "error_remain": 0, "completed_pages": 0, "printing_page": 0, "job_id": 0,
            "tape_color": 1, "ribbon_color": 10, "is_big_roll": false,
            "receive_buffer_bytes": 0, "warning_code": 0,
            "raw_fields": {"TO":0,"TS":0,"T8S":0,"T8O":0,"T8T":0,"T8B":0,"TWS":0,"BR":0},
            "warnings": []
        }),
    );
    let epson = s.state.store.printer(&epson.id).unwrap().unwrap();
    let (_, e_cap) = s
        .call(
            Method::GET,
            &format!("/api/printers/{}/print-capabilities", epson.id),
            None,
        )
        .await;
    assert_eq!(e_cap["warnings"], json!([]));
    assert_clean("epson capabilities", &e_cap);

    let e_pages = vec![png(200, 240, 0)];
    let e_preview = s.preview(&epson, &e_pages, 1, None).await;
    assert_eq!(e_preview["warnings"], json!([]));
    assert_clean("epson preview", &e_preview);

    let (cfg_status, e_cfg) = s
        .call(
            Method::POST,
            &format!("/api/printers/{}/print-configuration", epson.id),
            Some(&json!({"source": "device"})),
        )
        .await;
    assert_eq!(cfg_status, StatusCode::OK, "{e_cfg}");
    assert_eq!(e_cfg["warnings"], json!([]));
    assert_eq!(e_cfg["unresolved"], json!([]));
    assert_clean("epson configuration", &e_cfg);

    // Brother web-mode preview also omits mode-switch disclaimer.
    let b_web = s
        .printer(
            "tcp://127.0.0.3:9100",
            json!({
                "source": "brother_web", "model_name": "PT-P950NW",
                "device_status": "READY", "command_mode": "P-touch Template",
                "width_mm": 12.0, "can_switch_mode_for_print": true, "warnings": []
            }),
        )
        .await;
    let b_web_preview = s.preview(&b_web, &b_pages, 1, None).await;
    assert_eq!(b_web_preview["warnings"], json!([]));
    assert_clean("brother web preview", &b_web_preview);

    // Metadata endpoints keep JSON keys intact without disclaimers or technical jargon.
    for (label, path) in [
        ("models", "/api/models".to_string()),
        ("label-types", "/api/label-types".to_string()),
        ("barcodes", "/api/barcodes".to_string()),
        ("supplies", "/api/supplies".to_string()),
        ("epson media", format!("/api/printers/{}/media", epson.id)),
        (
            "brother media",
            format!("/api/printers/{}/media", brother.id),
        ),
    ] {
        let (status, payload) = s.call(Method::GET, &path, None).await;
        assert_eq!(status, StatusCode::OK, "{label}: {payload}");
        assert_clean(label, &payload);
    }

    // Representative error responses stay concise and free of internal jargon.
    for (label, method, path, body) in [
        (
            "invalid automation source",
            Method::POST,
            format!("/api/printers/{}/print-configuration", epson.id),
            json!({"source": "driver_default"}),
        ),
        (
            "epson nonzero device margin",
            Method::POST,
            "/api/print/preview".to_string(),
            json!({
                "printer_id": epson.id,
                "pages_base64": [base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &e_pages[0])],
                "copies": 1,
                "settings": {"mode": "fast", "margin_mm": 5.0}
            }),
        ),
    ] {
        let (status, payload) = s.call(method, &path, Some(&body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}: {payload}");
        assert_clean(label, &payload);
    }

    // Completed native job detail stays concise without physical verification disclaimer.
    let body = create_body(&brother, &b_pages, 1, &b_preview, "clean-completion-001");
    assert_eq!(
        s.call(Method::POST, "/api/jobs/native", Some(&body))
            .await
            .0,
        StatusCode::CREATED
    );
    let device = tokio::spawn(async move {
        let (mut probe, _) = listener.accept().await.unwrap();
        let mut query = [0u8; 3];
        probe.read_exact(&mut query).await.unwrap();
        probe.write_all(&frame(0, 1, 1)).await.unwrap();
        drop(probe);
        let (mut print, _) = listener.accept().await.unwrap();
        print.read_exact(&mut query).await.unwrap();
        assert_eq!(query, [0x1b, 0x69, 0x53]);
        print.write_all(&frame(0, 1, 1)).await.unwrap();
        let mut data = vec![0u8; 206 + 33 + 57 * 73];
        print.read_exact(&mut data).await.unwrap();
        assert_eq!(data.last(), Some(&0x1a));
        print.write_all(&frame(1, 1, 1)).await.unwrap();
    });
    let (job, printer) = s.state.store.claim().unwrap().unwrap();
    timeout(
        Duration::from_secs(10),
        worker::execute(&s.state, &job, &printer),
    )
    .await
    .unwrap()
    .unwrap();
    timeout(Duration::from_secs(5), device)
        .await
        .unwrap()
        .unwrap();
    let completed = s.state.store.job(&job.id).unwrap().unwrap();
    assert_eq!(completed.status, "completed");
    let detail = completed.detail.unwrap_or_default();
    assert_eq!(detail, "已完成（1 张）");
    assert_clean("completed job detail", &json!(detail));
}
