use super::*;
use crate::{
    bt::mock::{MockBtClassicBackend, MockBtDevice, epson_ascii_bdc_st_frame},
    catalog::CatalogStore,
    client::{ClientConfig, ClientStopReason, PlatformClient, enroll_agent},
    identify::UsbDeviceSummary,
    service::clear_local_state_files,
    session::{DeviceManager, SessionConfig},
    state::{StateStore, WriteJournal, unix_now},
    usb::mock::{MockUsbBackend, MockUsbDevice, brother_status_frame},
};
use futures_util::{SinkExt, StreamExt};
use lp_agent_proto::{
    BrotherNotifyMode, BrotherUsbPlan, ByteRange, DeviceProbeRequest, EnrollRequest,
    EnrollResponse, Envelope, JobDispatch, JobOutcome, MessageBody, PlatformWelcome, TransportKind,
    TransportPlan, USB_CLASS_PRINTER, VENDOR_EPSON, WS_SUBPROTOCOL,
    messages::AgentUninstallRequest,
};
use sha2::{Digest, Sha256};
use std::{
    sync::atomic::{AtomicUsize, Ordering as AtomicOrdering},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::watch,
};
use tokio_tungstenite::{
    accept_hdr_async,
    tungstenite::{
        Message,
        handshake::server::{ErrorResponse, Request as ServerReq, Response as ServerResp},
        http::HeaderValue,
    },
};

/// Serializes tests that install a process-global logger so parallel tests never interfere.
fn global_test_lock() -> &'static tokio::sync::Mutex<()> {
    test_global_logger_lock()
}

struct ScopedGlobalLogger {
    prev: Option<Arc<RollingFileLogger>>,
}

impl ScopedGlobalLogger {
    fn install(logger: Arc<RollingFileLogger>) -> Self {
        let prev = set_global_logger(Some(logger));
        Self { prev }
    }
}

impl Drop for ScopedGlobalLogger {
    fn drop(&mut self) {
        close_file_sink();
        set_global_logger(self.prev.take());
    }
}

fn temp_log_dir(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("lp-agent-log-{tag}-{}", uuid::Uuid::new_v4()))
}

fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[test]
fn utc_timestamp_formatting_matches_known_dates() {
    assert_eq!(format_utc_timestamp(UNIX_EPOCH), "1970-01-01T00:00:00.000Z");
    // 2000-02-29T23:59:59.999Z (leap day in century divisible by 400).
    let leap = UNIX_EPOCH + Duration::from_secs(951_868_799) + Duration::from_millis(999);
    assert_eq!(format_utc_timestamp(leap), "2000-02-29T23:59:59.999Z");
    // 2024-03-01T00:00:00.000Z.
    let mar = UNIX_EPOCH + Duration::from_secs(1_709_251_200);
    assert_eq!(format_utc_timestamp(mar), "2024-03-01T00:00:00.000Z");
}

#[test]
fn rolling_logger_rotates_enforces_size_cap_and_reads_chronologically() {
    let dir = temp_log_dir("rotate");
    let max_file = 256u64;
    let max_files = 3usize;
    let logger = RollingFileLogger::with_limits(&dir, max_file, max_files, false);

    for idx in 1..=30 {
        logger.log(
            LogLevel::Info,
            "test",
            format_args!("第 {idx:02} 条日志事件 device=dev-01"),
        );
    }
    logger.close_file_sink();

    // Must never exceed max_files files or max_file * max_files total bytes.
    let mut total_bytes = 0u64;
    let mut file_count = 0usize;
    for entry in fs::read_dir(&dir).unwrap().flatten() {
        let meta = entry.metadata().unwrap();
        assert!(
            meta.len() <= max_file,
            "file {} exceeded cap: {} > {max_file}",
            entry.path().display(),
            meta.len()
        );
        total_bytes += meta.len();
        file_count += 1;
    }
    assert_eq!(file_count, max_files);
    assert!(total_bytes <= max_file * max_files as u64);
    assert!(!dir.join("agent.log.3").exists());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir_mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        let file_mode = fs::metadata(dir.join(LOG_FILE_NAME))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(file_mode, 0o600);
    }

    // Reading recent logs returns chronological entries spanning archives -> active.
    let all = read_recent_logs(&dir, 100).unwrap().unwrap();
    let lines: Vec<&str> = all.lines().collect();
    assert!(lines.len() >= 4);
    assert!(lines.last().unwrap().contains("第 30 条日志事件"));
    assert!(lines.first().unwrap().contains("INFO "));
    assert!(lines.first().unwrap().contains("[test]"));

    // Oldest entries were evicted by rotation.
    assert!(!all.contains("第 01 条日志事件"));

    // `--lines` limit returns only the newest N lines in chronological order.
    let tail = read_recent_logs(&dir, 3).unwrap().unwrap();
    let tail_lines: Vec<&str> = tail.lines().collect();
    assert_eq!(tail_lines.len(), 3);
    assert!(tail_lines[0].contains("第 28 条日志事件"));
    assert!(tail_lines[1].contains("第 29 条日志事件"));
    assert!(tail_lines[2].contains("第 30 条日志事件"));

    remove_log_files(&dir);
    assert!(!dir.join("agent.log").exists());
    assert!(!dir.join("agent.log.1").exists());
    assert!(!dir.join("agent.log.2").exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn write_failures_are_swallowed_and_do_not_panic_or_disrupt_caller() {
    let blocker = temp_log_dir("blocker");
    fs::write(&blocker, b"not-a-directory").unwrap();

    let logger = RollingFileLogger::new(&blocker, false);
    logger.log(LogLevel::Error, "client", format_args!("磁盘写入失败测试"));
    logger.log(LogLevel::Info, "job", format_args!("后续日志也不应崩溃"));
    logger.close_file_sink();

    assert_eq!(fs::read(&blocker).unwrap(), b"not-a-directory");
    let _ = fs::remove_file(&blocker);
}

#[test]
fn formatter_sanitizes_newlines_and_redacts_sensitive_patterns() {
    let line = format_log_line(
        UNIX_EPOCH,
        LogLevel::Warn,
        "client",
        "请求失败\nAuthorization: Bearer secret-tok-999, X-Payload-Ticket: tick-888 pair_code=PAIR123",
    );
    assert_eq!(line.matches('\n').count(), 1);
    assert!(!line.contains("secret-tok-999"));
    assert!(!line.contains("tick-888"));
    assert!(!line.contains("PAIR123"));
    assert!(line.contains("[REDACTED]"));
}

#[test]
fn formatter_redacts_wifi_passphrases_psk_and_key_material_xml() {
    let xml = "<WLANProfile><sharedKey><keyMaterial>synthetic-xml-key 01</keyMaterial></sharedKey></WLANProfile>";
    let xml_line = format_log_line(UNIX_EPOCH, LogLevel::Debug, "wifi", xml);
    assert!(!xml_line.contains("synthetic-xml-key"));
    assert!(xml_line.contains("<keyMaterial>[REDACTED]</keyMaterial>"));

    let json = r#"{"ssid":"DIRECT-12345_QL-810W","password":"synth \"quoted\" pass","psk":"synth-psk-02","passphrase":null}"#;
    let json_line = format_log_line(UNIX_EPOCH, LogLevel::Debug, "wifi", json);
    assert!(!json_line.contains("synth "));
    assert!(!json_line.contains("quoted"));
    assert!(!json_line.contains("synth-psk-02"));
    assert!(json_line.contains(r#""password":"[REDACTED]""#));
    assert!(json_line.contains(r#""psk":"[REDACTED]""#));
    assert!(json_line.contains(r#""passphrase":null"#));

    let kv = "connect failed password=synth-kv-03 psk: 'synth psk 04' default_password_policy=fixed_once";
    let kv_line = format_log_line(UNIX_EPOCH, LogLevel::Warn, "wifi", kv);
    assert!(!kv_line.contains("synth-kv-03"));
    assert!(!kv_line.contains("synth psk 04"));
    assert!(kv_line.contains("password=[REDACTED]"));
    assert!(kv_line.contains("psk: '[REDACTED]'"));
    assert!(kv_line.contains("default_password_policy=fixed_once"));
}

#[test]
fn read_recent_logs_is_strictly_read_only_for_missing_dir() {
    let missing = temp_log_dir("missing-ro");
    assert!(!missing.exists());
    assert_eq!(read_recent_logs(&missing, 50).unwrap(), None);
    assert!(!missing.exists());
}

#[tokio::test]
async fn disk_write_failure_does_not_affect_device_probe_or_print_job() {
    let _lock = global_test_lock().lock().await;
    let blocker = temp_log_dir("blocker-job");
    fs::write(&blocker, b"not-a-dir").unwrap();
    let _guard = ScopedGlobalLogger::install(Arc::new(RollingFileLogger::new(&blocker, false)));

    let usb = Arc::new(MockUsbBackend::new());
    let mut dev = MockUsbDevice::brother_pt_p950nw("SIM-LOG-FAIL");
    let key = dev.summary.device_key.clone();
    // Queue 1 status for probe + pre-check + 2 pages × 3 frames.
    dev.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x00, 0x00, 0, 0));
    dev.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x00, 0x00, 0, 0));
    for _ in 0..2 {
        dev.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x06, 0x00, 0, 0));
        dev.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x01, 0x00, 0, 0));
        dev.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x06, 0x00, 0, 0));
    }
    usb.attach(dev);

    let mgr = DeviceManager::new(
        usb,
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    );

    let probe = mgr
        .probe(&DeviceProbeRequest {
            device_key: key.clone(),
            transport: TransportKind::Usb,
            adapter: None,
            model: None,
            timeout_ms: Some(250),
            no_connect: false,
        })
        .await;
    assert!(probe.ok);

    let payload = b"PAGE1-DATA-PAGE2-DATA".to_vec();
    let dispatch = JobDispatch {
        job_id: "job-disk-fail".into(),
        device_key: key,
        transport: TransportKind::Usb,
        adapter: "brother_raster".into(),
        model: "PT-P950NW".into(),
        payload_url: "http://127.0.0.1/api/agent/jobs/job-disk-fail/payload".into(),
        payload_ticket: "ticket-unused".into(),
        payload_sha256: sha256_hex(&payload),
        payload_bytes: payload.len(),
        total_pages: 2,
        expected_media: None,
        transport_plan: TransportPlan::BrotherUsb(BrotherUsbPlan {
            pages: vec![
                ByteRange { offset: 0, len: 10 },
                ByteRange {
                    offset: 10,
                    len: 11,
                },
            ],
            chunk_size: 16,
            invalidate_bytes: 16,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            status_timeout_ms: 250,
            print_timeout_ms: 400,
        }),
    };
    let res = mgr.execute_job(&dispatch, &payload, None).await;
    assert_eq!(res.outcome, JobOutcome::Completed);
    assert_eq!(res.confirmed_pages, 2);

    let _ = fs::remove_file(&blocker);
}

#[tokio::test]
async fn agent_workflow_logs_required_events_and_never_leaks_secrets() {
    const SECRET_PAIR_CODE: &str = "PAIR-SECRET-CODE-991122";
    const SECRET_AGENT_TOKEN: &str = "AGENT-SECRET-TOKEN-883344";
    const SECRET_PAYLOAD_TICKET: &str = "TICKET-SECRET-775566";
    const SECRET_PAYLOAD_TEXT: &str = "SENSITIVE-LABEL-PAYLOAD-CONTENT-XYZ-664422";

    let _lock = global_test_lock().lock().await;
    let state_dir = temp_log_dir("e2e-secrets");
    let _guard = ScopedGlobalLogger::install(Arc::new(RollingFileLogger::new(&state_dir, false)));

    let payload_bytes =
        format!("{SECRET_PAYLOAD_TEXT}::PAGE1||{SECRET_PAYLOAD_TEXT}::PAGE2").into_bytes();
    let split = payload_bytes.len() / 2;

    // 1. Setup mock USB & BT devices (including unrecognized devices for rejection diagnostics).
    let usb = Arc::new(MockUsbBackend::new());
    let mut brother = MockUsbDevice::brother_pt_p950nw("SIM-LOG-01");
    let brother_key = brother.summary.device_key.clone();
    // Job 1 (2 pages succeed) + Job 3 (detaches mid-print -> uncertain).
    brother.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x00, 0x00, 0, 0));
    for _ in 0..2 {
        brother.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x06, 0x00, 0, 0));
        brother.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x01, 0x00, 0, 0));
        brother.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x06, 0x00, 0, 0));
    }
    // Job 3: pre-check ok, then printer reports cover-open error mid-print -> uncertain.
    brother.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x00, 0x00, 0, 0));
    brother.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x02, 0x00, 0x10, 0));
    usb.attach(brother);

    // Unrecognized Epson shared PID without IEEE-1284 MDL -> should log disambiguation rejection.
    let unknown_usb = MockUsbDevice::new(UsbDeviceSummary {
        device_key: "04b8-0705-path-1-9".into(),
        vid: VENDOR_EPSON,
        pid: 0x0705,
        interface_class: USB_CLASS_PRINTER,
        interface_number: 0,
        serial: None,
        port_path: Some("1-9".into()),
        container_id: None,
        location_warning: None,
        manufacturer_string: Some("EPSON".into()),
        product_string: Some("USB Printer".into()),
        ieee1284_id: None,
        hardware_id: None,
        mount_path: None,
    });
    usb.attach(unknown_usb);

    let bt = Arc::new(MockBtClassicBackend::new());
    let mut bt_epson = MockBtDevice::epson_lw_c410(1);
    bt_epson.push_read(epson_ascii_bdc_st_frame(0x00, 0x00, 0x03, 0x00));
    let bt_epson_key = bt.attach(bt_epson);
    let bt_headset_key = bt.attach(MockBtDevice::non_printer_headset(2));

    // 2. Spawn minimal mock HTTP + WS server:
    //    - Rejects first WS session to trigger disconnect + reconnect log.
    //    - Second WS session sends: ok 2-page job, pre-start-failed job, uncertain job, uninstall.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server_url = format!("http://{addr}");

    let ws_attempt = Arc::new(AtomicUsize::new(0));
    let payload_for_srv = payload_bytes.clone();
    let brother_key_for_srv = brother_key.clone();
    let catalog_hash = CatalogStore::embedded().current_hash();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let attempt_counter = ws_attempt.clone();
            let payload_buf = payload_for_srv.clone();
            let dev_key = brother_key_for_srv.clone();
            let cat_hash = catalog_hash.clone();
            tokio::spawn(async move {
                handle_mock_logging_server(
                    stream,
                    attempt_counter,
                    payload_buf,
                    split,
                    dev_key,
                    cat_hash,
                    SECRET_PAIR_CODE,
                    SECRET_AGENT_TOKEN,
                    SECRET_PAYLOAD_TICKET,
                )
                .await;
            });
        }
    });

    // 3. Exercise enrollment (fail once with wrong code, then succeed) & credential loading.
    let store = StateStore::new(&state_dir);
    assert!(
        enroll_agent(&server_url, "WRONG-PAIR-CODE", None, false, &store)
            .await
            .is_err()
    );
    let creds = enroll_agent(&server_url, SECRET_PAIR_CODE, None, false, &store)
        .await
        .unwrap();
    let loaded = store.load_credentials().unwrap().unwrap();
    assert_eq!(loaded.agent_id, creds.agent_id);

    // 4. Exercise USB & BT enumeration (with add & remove) and probe failure logging.
    let mgr = DeviceManager::new(
        usb.clone(),
        CatalogStore::embedded(),
        Arc::new(store.open_journal().unwrap()),
        SessionConfig::fast_for_tests(),
    )
    .with_bluetooth(bt.clone());

    assert_eq!(mgr.list_devices().await.unwrap().len(), 1);
    usb.detach("04b8-0705-path-1-9");
    assert_eq!(mgr.list_devices().await.unwrap().len(), 1);

    assert_eq!(mgr.list_bt_devices().await.len(), 1);
    bt.detach(&bt_headset_key);
    assert_eq!(mgr.list_bt_devices().await.len(), 1);
    let _ = bt_epson_key;

    let bad_probe = mgr
        .probe(&DeviceProbeRequest {
            device_key: "missing-device-key".into(),
            transport: TransportKind::Usb,
            adapter: None,
            model: None,
            timeout_ms: Some(100),
            no_connect: false,
        })
        .await;
    assert!(!bad_probe.ok);

    // 5. Run PlatformClient through disconnect/reconnect, jobs, and remote uninstall.
    let mut cfg = ClientConfig::from_credentials(loaded);
    cfg.backoff_base = Duration::from_millis(20);
    cfg.backoff_cap = Duration::from_millis(40);
    cfg.handshake_timeout = Duration::from_secs(3);
    cfg.uninstall_drain_timeout = Duration::from_secs(3);

    let client = PlatformClient::new(cfg, mgr).unwrap();
    let (_tx, rx) = watch::channel(false);
    let stop = client.run(rx).await.unwrap();
    assert!(matches!(stop, ClientStopReason::UninstallRequested(_)));

    // 6. Inspect all logged text: every required event present, zero secrets leaked.
    let log_text = read_recent_logs(&state_dir, 1000).unwrap().unwrap();
    assert!(log_text.contains("[enroll]"), "missing enroll log");
    assert!(log_text.contains("平台拒绝登记"), "missing enroll failure");
    assert!(log_text.contains("平台登记成功"), "missing enroll success");
    assert!(log_text.contains("[state]"), "missing state log");
    assert!(log_text.contains("凭据加载成功"), "missing cred load log");
    assert!(log_text.contains("[client]"), "missing client log");
    assert!(log_text.contains("平台连接断开"), "missing disconnect log");
    assert!(log_text.contains("已连接平台"), "missing connected log");
    assert!(log_text.contains("[usb]"), "missing usb log");
    assert!(log_text.contains("发现 USB 打印机"), "missing usb found");
    assert!(
        log_text.contains("共享 PID 缺少 IEEE-1284 MDL"),
        "missing usb reject reason: {log_text}"
    );
    assert!(
        log_text.contains("未识别 USB 设备已移除"),
        "missing usb removal"
    );
    assert!(log_text.contains("[bt]"), "missing bt log");
    assert!(log_text.contains("发现蓝牙打印机"), "missing bt found");
    assert!(
        log_text.contains("未提供 SPP (0x1101) 串口服务"),
        "missing bt reject reason: {log_text}"
    );
    assert!(
        log_text.contains("未识别蓝牙设备已移除"),
        "missing bt removal"
    );
    assert!(log_text.contains("[probe]"), "missing probe log");
    assert!(log_text.contains("设备探测失败"), "missing probe failure");
    assert!(log_text.contains("[job]"), "missing job log");
    assert!(log_text.contains("开始执行作业"), "missing job start");
    assert!(
        log_text.contains("confirmed=1/2") && log_text.contains("confirmed=2/2"),
        "missing per-page confirmation: {log_text}"
    );
    assert!(
        log_text.contains("outcome=completed"),
        "missing completed outcome"
    );
    assert!(
        log_text.contains("outcome=pre_start_failed"),
        "missing pre_start_failed classification"
    );
    assert!(
        log_text.contains("outcome=uncertain"),
        "missing uncertain classification"
    );
    assert!(log_text.contains("[uninstall]"), "missing uninstall log");
    assert!(
        log_text.contains("触发远程卸载"),
        "missing remote uninstall"
    );
    // Platform URL is explicitly allowed in logs.
    assert!(log_text.contains(&server_url));

    // Sensitive data MUST NEVER appear in any log file.
    assert!(!log_text.contains(SECRET_PAIR_CODE));
    assert!(!log_text.contains("WRONG-PAIR-CODE"));
    assert!(!log_text.contains(SECRET_AGENT_TOKEN));
    assert!(!log_text.contains(SECRET_PAYLOAD_TICKET));
    assert!(!log_text.contains(SECRET_PAYLOAD_TEXT));

    // 7. Uninstall local cleanup must remove log files alongside credentials and journal.
    clear_local_state_files(&state_dir);
    assert!(!state_dir.join(LOG_FILE_NAME).exists());
    assert_eq!(read_recent_logs(&state_dir, 10).unwrap(), None);
    let _ = fs::remove_dir_all(&state_dir);
}

#[allow(clippy::too_many_arguments)]
async fn handle_mock_logging_server(
    mut stream: TcpStream,
    ws_attempt: Arc<AtomicUsize>,
    payload: Vec<u8>,
    split: usize,
    device_key: String,
    catalog_hash: String,
    expected_pair_code: &'static str,
    expected_token: &'static str,
    expected_ticket: &'static str,
) {
    let mut peek = [0u8; 2048];
    let Ok(n) = stream.peek(&mut peek).await else {
        return;
    };
    let head = String::from_utf8_lossy(&peek[..n]).to_ascii_lowercase();
    if head.contains("upgrade: websocket") {
        let attempt = ws_attempt.fetch_add(1, AtomicOrdering::SeqCst);
        #[allow(clippy::result_large_err)]
        fn accept_subprotocol(
            _req: &ServerReq,
            mut resp: ServerResp,
        ) -> Result<ServerResp, ErrorResponse> {
            resp.headers_mut().insert(
                "Sec-WebSocket-Protocol",
                HeaderValue::from_static(WS_SUBPROTOCOL),
            );
            Ok(resp)
        }
        let ws = accept_hdr_async(stream, accept_subprotocol).await;
        let Ok(mut ws) = ws else {
            return;
        };
        // Read agent.hello.
        let _ = ws.next().await;
        if attempt == 0 {
            // Force disconnect before welcome to exercise disconnect + reconnect logging.
            let _ = ws.send(Message::Close(None)).await;
            return;
        }
        let welcome = Envelope::new(
            None,
            unix_now(),
            MessageBody::PlatformWelcome(PlatformWelcome {
                negotiated_version: 1,
                agent_id: "ag_log_test".into(),
                heartbeat_secs: 30,
                idle_timeout_secs: 60,
                catalog_hash,
                min_recommended_agent_version: None,
                latest_agent_version: None,
                features: Vec::new(),
            }),
        );
        let _ = ws
            .send(Message::Text(
                serde_json::to_string(&welcome).unwrap().into(),
            ))
            .await;

        // Dispatch 1: 2-page job that completes.
        let make_dispatch = |job_id: &str, key: &str, pages: Vec<ByteRange>| JobDispatch {
            job_id: job_id.into(),
            device_key: key.into(),
            transport: TransportKind::Usb,
            adapter: "brother_raster".into(),
            model: "PT-P950NW".into(),
            payload_url: format!("/api/agent/jobs/{job_id}/payload"),
            payload_ticket: expected_ticket.into(),
            payload_sha256: sha256_hex(&payload),
            payload_bytes: payload.len(),
            total_pages: pages.len(),
            expected_media: None,
            transport_plan: TransportPlan::BrotherUsb(BrotherUsbPlan {
                pages,
                chunk_size: 32,
                invalidate_bytes: 16,
                send_auto_status_enable: false,
                switch_to_mode_byte: None,
                restore_mode_byte: None,
                notify_mode: BrotherNotifyMode::ThreeFramePerPage,
                status_timeout_ms: 250,
                print_timeout_ms: 400,
            }),
        };

        let jobs = [
            make_dispatch(
                "job-ok",
                &device_key,
                vec![
                    ByteRange {
                        offset: 0,
                        len: split,
                    },
                    ByteRange {
                        offset: split,
                        len: payload.len() - split,
                    },
                ],
            ),
            make_dispatch(
                "job-pre-fail",
                "nonexistent-printer",
                vec![ByteRange {
                    offset: 0,
                    len: payload.len(),
                }],
            ),
            make_dispatch(
                "job-uncertain",
                &device_key,
                vec![ByteRange {
                    offset: 0,
                    len: payload.len(),
                }],
            ),
        ];

        for job in jobs {
            let expected_id = job.job_id.clone();
            let env = Envelope::new(
                Some(format!("req-{expected_id}")),
                unix_now(),
                MessageBody::JobDispatch(job),
            );
            let _ = ws
                .send(Message::Text(serde_json::to_string(&env).unwrap().into()))
                .await;
            while let Some(Ok(Message::Text(text))) = ws.next().await {
                if let Ok(reply) = serde_json::from_str::<Envelope>(text.as_str())
                    && let MessageBody::JobResult(res) = reply.payload
                    && res.job_id == expected_id
                {
                    break;
                }
            }
        }

        // Trigger remote uninstall.
        let uninst = Envelope::new(
            Some("req-uninst".into()),
            unix_now(),
            MessageBody::AgentUninstall(AgentUninstallRequest {}),
        );
        let _ = ws
            .send(Message::Text(
                serde_json::to_string(&uninst).unwrap().into(),
            ))
            .await;
        while let Some(Ok(frame)) = ws.next().await {
            if matches!(frame, Message::Close(_)) {
                break;
            }
        }
        return;
    }

    // Minimal HTTP handler for `/api/agents/enroll` and `/api/agent/jobs/*/payload`.
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let header_end = loop {
        let Ok(n) = stream.read(&mut tmp).await else {
            return;
        };
        if n == 0 {
            return;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
    };
    let head_str = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let req_line = head_str.lines().next().unwrap_or("");
    let path = req_line.split_whitespace().nth(1).unwrap_or("");
    let content_len = head_str
        .lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.eq_ignore_ascii_case("content-length")
                .then(|| v.trim().parse::<usize>().ok())
                .flatten()
        })
        .unwrap_or(0);
    while buf.len() < header_end + content_len {
        let Ok(n) = stream.read(&mut tmp).await else {
            return;
        };
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }

    if path == "/api/agents/enroll" {
        let req: EnrollRequest = serde_json::from_slice(&buf[header_end..]).unwrap();
        if req.pair_code != expected_pair_code {
            let _ = stream
                .write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n")
                .await;
            return;
        }
        let body = serde_json::to_vec(&EnrollResponse {
            agent_id: "ag_log_test".into(),
            agent_token: expected_token.into(),
            ws_path: Some("/api/agent/ws".into()),
            catalog_hash: None,
        })
        .unwrap();
        let hdr = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(hdr.as_bytes()).await;
        let _ = stream.write_all(&body).await;
    } else if path.starts_with("/api/agent/jobs/") && path.ends_with("/payload") {
        let hdr = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\n\r\n",
            payload.len()
        );
        let _ = stream.write_all(hdr.as_bytes()).await;
        let _ = stream.write_all(&payload).await;
    } else {
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
            .await;
    }
}
