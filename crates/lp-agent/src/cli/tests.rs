use super::*;
use crate::usb::mock::{MockUsbBackend, MockUsbDevice, brother_status_frame};

#[test]
fn parses_all_subcommands_and_rejects_bad_flags() {
    assert_eq!(
        parse_args(["list", "--json"]).unwrap(),
        Command::List { json: true }
    );
    assert_eq!(
        parse_args([
            "probe",
            "dev-1",
            "--ep0-recipient",
            "device",
            "--timeout-ms",
            "1500"
        ])
        .unwrap(),
        Command::Probe {
            device_key: "dev-1".into(),
            transport: None,
            timeout_ms: Some(1500),
            ep0_recipient: EpsonEp0Recipient::Device,
            json: false,
        }
    );
    assert_eq!(
        parse_args(["probe", "020000AABBCC", "--transport", "bt_classic"]).unwrap(),
        Command::Probe {
            device_key: "020000AABBCC".into(),
            transport: Some(TransportKind::BtClassic),
            timeout_ms: None,
            ep0_recipient: EpsonEp0Recipient::Interface,
            json: false,
        }
    );
    assert_eq!(
        parse_args(["probe", "020000AABBCD", "--transport", "ble"]).unwrap(),
        Command::Probe {
            device_key: "020000AABBCD".into(),
            transport: Some(TransportKind::Ble),
            timeout_ms: None,
            ep0_recipient: EpsonEp0Recipient::Interface,
            json: false,
        }
    );
    assert_eq!(
        parse_args(["send-file", "dev-1", "/tmp/a.bin"]).unwrap(),
        Command::SendFile {
            device_key: "dev-1".into(),
            transport: None,
            file: PathBuf::from("/tmp/a.bin"),
            allow_raw_send: false,
            timeout_ms: 30_000,
        }
    );
    assert!(parse_args(["unknown"]).is_err());
    assert!(parse_args(["probe", "dev-1", "--ep0-recipient", "other"]).is_err());
    assert_eq!(
        parse_args([
            "install",
            "--server",
            "http://192.168.1.10:18088",
            "--code",
            "pair-123",
            "--state-dir",
            "/tmp/lp-state"
        ])
        .unwrap(),
        Command::Install {
            server: "http://192.168.1.10:18088".into(),
            code: Some("pair-123".into()),
            state_dir: PathBuf::from("/tmp/lp-state"),
            ca_cert: None,
            allow_insecure_lan: false,
        }
    );
    assert_eq!(
        parse_args(["uninstall", "--state-dir", "/tmp/lp-state"]).unwrap(),
        Command::Uninstall {
            state_dir: PathBuf::from("/tmp/lp-state"),
            from_service: false,
        }
    );
    assert_eq!(
        parse_args(["run", "--service", "--state-dir", "/tmp/lp-state"]).unwrap(),
        Command::Run {
            state_dir: PathBuf::from("/tmp/lp-state"),
            ep0_recipient: EpsonEp0Recipient::Interface,
            service: true,
            concurrency: ConcurrencyOverrides::default(),
            #[cfg(feature = "mock-wifi-cli")]
            mock_wifi_fixture: None,
        }
    );
    assert_eq!(
        parse_args([
            "run",
            "--state-dir",
            "/tmp/lp-state",
            "--max-concurrent-total",
            "unlimited",
            "--max-concurrent-bt",
            "2",
            "--max-concurrent-usb",
            "4",
            "--max-concurrent-wifi",
            "2"
        ])
        .unwrap(),
        Command::Run {
            state_dir: PathBuf::from("/tmp/lp-state"),
            ep0_recipient: EpsonEp0Recipient::Interface,
            service: false,
            concurrency: ConcurrencyOverrides {
                total: crate::session::LimitSetting::Unlimited,
                usb: crate::session::LimitSetting::Fixed(4),
                bt_classic: crate::session::LimitSetting::Fixed(2),
                ble: crate::session::LimitSetting::Inherit,
                wifi_direct: crate::session::LimitSetting::Fixed(2),
            },
            #[cfg(feature = "mock-wifi-cli")]
            mock_wifi_fixture: None,
        }
    );
    assert!(parse_args(["run", "--max-concurrent-bt", "0"]).is_err());
    assert!(parse_args(["run", "--max-concurrent-wifi", "2"]).is_ok());
    assert!(parse_args(["run", "--max-concurrent-wifi", "unlimited"]).is_ok());
    assert!(parse_args(["run", "--max-concurrent-wifi", "0"]).is_err());
    assert!(help_text().contains("--max-concurrent-wifi"));
    assert_eq!(
        parse_args(["logs"]).unwrap(),
        Command::Logs {
            state_dir: None,
            lines: crate::logging::DEFAULT_LOG_VIEW_LINES,
        }
    );
    assert_eq!(
        parse_args(["logs", "--lines", "50", "--state-dir", "/tmp/lp-state"]).unwrap(),
        Command::Logs {
            state_dir: Some(PathBuf::from("/tmp/lp-state")),
            lines: 50,
        }
    );
    assert_eq!(
        parse_args(["logs", "-n", "10"]).unwrap(),
        Command::Logs {
            state_dir: None,
            lines: 10,
        }
    );
    assert!(parse_args(["logs", "--lines", "0"]).is_err());
    assert!(parse_args(["logs", "--unknown"]).is_err());
    assert_eq!(parse_args(["licenses"]).unwrap(), Command::Licenses);
    assert_eq!(parse_args(["licenses", "--help"]).unwrap(), Command::Help);
    assert!(parse_args(["licenses", "--unknown"]).is_err());
    assert!(help_text().contains("lp-agent licenses"));
}

#[tokio::test]
async fn cli_list_probe_and_raw_send_guard_work_on_mock_backend() {
    let backend = Arc::new(MockUsbBackend::new());
    let mut dev = MockUsbDevice::brother_pt_p950nw("SIM-CLI-1");
    let key = dev.summary.device_key.clone();
    dev.push_bulk_read(brother_status_frame(0x70, 24, 0x01, 0x00, 0x00, 0, 0));
    backend.attach(dev);

    let (_tx, rx) = watch::channel(false);
    let list_out = execute_command(Command::List { json: false }, backend.clone(), rx.clone())
        .await
        .unwrap();
    assert!(list_out.contains("PT-P950NW"));
    assert!(list_out.contains(&key));

    let probe_out = execute_command(
        Command::Probe {
            device_key: key.clone(),
            transport: None,
            timeout_ms: Some(250),
            ep0_recipient: EpsonEp0Recipient::Interface,
            json: false,
        },
        backend.clone(),
        rx.clone(),
    )
    .await
    .unwrap();
    assert!(probe_out.contains("8020423070"));

    let tmp = std::env::temp_dir().join(format!("lp-agent-raw-{}.bin", uuid::Uuid::new_v4()));
    fs::write(&tmp, b"RAW-DEBUG-BYTES").unwrap();

    // Disabled by default without `--allow-raw-send`.
    let denied = execute_command(
        Command::SendFile {
            device_key: key.clone(),
            transport: None,
            file: tmp.clone(),
            allow_raw_send: false,
            timeout_ms: 1000,
        },
        backend.clone(),
        rx.clone(),
    )
    .await;
    assert!(denied.is_err());

    // Succeeds with explicit `--allow-raw-send`.
    let ok = execute_command(
        Command::SendFile {
            device_key: key.clone(),
            transport: None,
            file: tmp.clone(),
            allow_raw_send: true,
            timeout_ms: 1000,
        },
        backend.clone(),
        rx,
    )
    .await
    .unwrap();
    assert!(ok.contains("15"));
    assert!(backend.written_bytes(&key).ends_with(b"RAW-DEBUG-BYTES"));

    let _ = fs::remove_file(&tmp);
}

#[tokio::test]
async fn cli_lists_and_probes_paired_bluetooth_classic_devices() {
    use crate::bt::mock::{MockBtClassicBackend, MockBtDevice, epson_ascii_bdc_st_frame};

    let usb = Arc::new(MockUsbBackend::new());
    let bt = Arc::new(MockBtClassicBackend::new());
    let mut dev = MockBtDevice::epson_lw_c410(3);
    // Frame 1 answers `List` reachability check; Frame 2 answers `Probe`.
    dev.push_read(epson_ascii_bdc_st_frame(0x00, 0x00, 0x03, 0x00));
    dev.push_read(epson_ascii_bdc_st_frame(0x00, 0x00, 0x03, 0x00));
    let key = bt.attach(dev);

    let (_tx, rx) = watch::channel(false);
    let list_out = execute_command_with_bt(
        Command::List { json: false },
        usb.clone(),
        bt.clone(),
        rx.clone(),
    )
    .await
    .unwrap();
    assert!(list_out.contains("bt_classic"));
    assert!(list_out.contains("LW-C410"));
    assert!(list_out.contains(&key));

    let probe_out = execute_command_with_bt(
        Command::Probe {
            device_key: key.clone(),
            transport: None,
            timeout_ms: Some(250),
            ep0_recipient: EpsonEp0Recipient::Interface,
            json: false,
        },
        usb,
        bt.clone(),
        rx,
    )
    .await
    .unwrap();
    assert!(probe_out.contains("LW-C410"));
    assert!(probe_out.contains("64 字节"));
    assert_eq!(bt.open_count(&key), 0);
}

#[tokio::test]
async fn cli_lists_and_probes_paired_ble_devices() {
    use crate::ble::mock::{MockBleBackend, MockBleDevice, epson_ble_bdc_st2_36b};

    let usb = Arc::new(MockUsbBackend::new());
    let bt = Arc::new(UnsupportedBtClassicBackend);
    let ble = Arc::new(MockBleBackend::new());
    let mut dev = MockBleDevice::epson_lw_c630(21);
    dev.push_reply(epson_ble_bdc_st2_36b(0x00, 0x00, 0x00, 0x05, 0x00, 0));
    dev.push_reply(epson_ble_bdc_st2_36b(0x00, 0x00, 0x00, 0x05, 0x00, 0));
    let key = ble.attach(dev);

    let (_tx, rx) = watch::channel(false);
    let list_out = execute_command_with_transports(
        Command::List { json: false },
        usb.clone(),
        bt.clone(),
        ble.clone(),
        rx.clone(),
    )
    .await
    .unwrap();
    assert!(list_out.contains("ble"));
    assert!(list_out.contains("LW-C630"));
    assert!(list_out.contains(&key));

    let probe_out = execute_command_with_transports(
        Command::Probe {
            device_key: key.clone(),
            transport: None,
            timeout_ms: Some(500),
            ep0_recipient: EpsonEp0Recipient::Interface,
            json: false,
        },
        usb,
        bt,
        ble.clone(),
        rx,
    )
    .await
    .unwrap();
    assert!(probe_out.contains("LW-C630"));
    assert!(probe_out.contains("36 字节"));
    assert_eq!(ble.active_connections(), 0);
}

#[tokio::test]
async fn cli_logs_reads_rotated_logs_read_only_and_handles_missing_dir() {
    use crate::logging::{LogLevel, RollingFileLogger};

    let usb = Arc::new(MockUsbBackend::new());
    let (_tx, rx) = watch::channel(false);

    // Missing state dir returns concise notice without creating the directory.
    let missing = std::env::temp_dir().join(format!("lp-agent-cli-logs-{}", uuid::Uuid::new_v4()));
    let empty_out = execute_command(
        Command::Logs {
            state_dir: Some(missing.clone()),
            lines: 20,
        },
        usb.clone(),
        rx.clone(),
    )
    .await
    .unwrap();
    assert_eq!(empty_out, "暂无日志");
    assert!(!missing.exists());

    // Write enough entries to trigger rotation, then verify `logs` prints newest N in order.
    let logger = RollingFileLogger::with_limits(&missing, 200, 3, false);
    for idx in 1..=12 {
        logger.log(
            LogLevel::Info,
            "client",
            format_args!("连接记录 #{idx:02} 中文输出正常"),
        );
    }
    logger.close_file_sink();

    let out = execute_command(
        Command::Logs {
            state_dir: Some(missing.clone()),
            lines: 4,
        },
        usb,
        rx,
    )
    .await
    .unwrap();
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 4);
    assert!(lines[0].contains("连接记录 #09 中文输出正常"));
    assert!(lines[3].contains("连接记录 #12 中文输出正常"));

    let _ = fs::remove_dir_all(&missing);
}

#[tokio::test]
async fn cli_licenses_outputs_embedded_project_license_and_third_party_notices() {
    let usb = Arc::new(MockUsbBackend::new());
    let (_tx, rx) = watch::channel(false);

    let out = execute_command(Command::Licenses, usb, rx).await.unwrap();
    assert!(out.contains("MIT License"));
    assert!(out.contains("label-printer-platform contributors"));
    assert!(out.contains("THIRD-PARTY SOFTWARE NOTICES AND INFORMATION"));
    for expected in ["rustls", "aws-lc-sys", "icu_collections"] {
        assert!(
            out.contains(expected),
            "missing {expected} in lp-agent licenses output"
        );
    }
}
