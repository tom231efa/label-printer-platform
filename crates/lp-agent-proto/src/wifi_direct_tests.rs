//! Round-trip and bidirectional backward-compatibility tests for Wi-Fi Direct extensions
//! under `agent-ws/v1` (`PROTOCOL_VERSION = 1`).

use super::*;
use crate::{
    PROTOCOL_VERSION,
    capabilities::{
        AdapterCapability, AgentCapabilities, TransportCapability, WifiDirectHostStatus,
    },
    catalog::{
        ALLOWED_USB_VENDORS, AgentCatalog, CATALOG_SCHEMA_VERSION, CatalogModel,
        CatalogWifiDirectRule, DEFAULT_WIFI_DIRECT_TCP_PORT, WifiDirectDefaultPasswordPolicy,
        WifiDirectNetProtocol,
    },
    endpoint::TransportKind,
};
use serde::Deserialize;
use serde_json::Value;

fn roundtrip(env: &Envelope) -> Value {
    let json = serde_json::to_string(env).unwrap();
    let decoded: Envelope = serde_json::from_str(&json).unwrap();
    assert_eq!(&decoded, env);
    serde_json::from_str(&json).unwrap()
}

#[test]
fn secret_passphrase_redacts_debug_and_transparently_roundtrips_json() {
    let secret = SecretPassphrase::new("s3cr3t-passphrase");
    assert_eq!(secret.as_str(), "s3cr3t-passphrase");
    assert_eq!(secret.len(), 17);
    assert!(!secret.is_empty());
    assert_eq!(format!("{secret:?}"), "[REDACTED]");

    let req = WifiSetCredentialRequest {
        device_key: "020000112233".into(),
        ssid: "DIRECT-12345_TD-2350D".into(),
        password: secret.clone(),
        adapter: Some("brother_tdrj".into()),
        model: Some("TD-2350D (300 dpi)".into()),
        verify: true,
    };
    let debug_text = format!("{req:?}");
    assert!(debug_text.contains("[REDACTED]"));
    assert!(!debug_text.contains("s3cr3t-passphrase"));

    let json = serde_json::to_string(&req).unwrap();
    assert!(json.contains("\"password\":\"s3cr3t-passphrase\""));
    let decoded: WifiSetCredentialRequest = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, req);
}

#[test]
fn wifi_direct_control_messages_and_error_codes_roundtrip() {
    let wd_device = ReportedDevice {
        device_key: "020000112233".into(),
        transport: TransportKind::WifiDirect,
        online: true,
        vid: None,
        pid: None,
        ieee1284_mfg: None,
        ieee1284_mdl: None,
        serial: Some("SIM00012345".into()),
        port_path: None,
        adapter_id: Some("wifi:wlan1".into()),
        location_warning: None,
        manufacturer: Some("Brother".into()),
        model: Some("QL-810W".into()),
        adapter: Some("brother_ql".into()),
        protocol_family: Some("ql-g".into()),
        editor_lite: false,
        identification_confidence: IdentificationConfidence::Confirmed,
        wifi_direct: Some(WifiDirectDeviceMeta {
            ssid: "DIRECT-12345_QL-810W".into(),
            bssid: Some("02:00:00:11:22:33".into()),
            signal_percent: Some(82),
            security: WifiSecurityKind::Wpa2Psk,
            credential_state: WifiCredentialState::Configured,
            connected: true,
            custom_ssid: false,
        }),
    };

    let frames = vec![
        (
            "wifi.set_credential",
            Envelope::new(
                Some("req-wd-1".into()),
                1_796_000_100,
                MessageBody::WifiSetCredential(WifiSetCredentialRequest {
                    device_key: "020000112233".into(),
                    ssid: "DIRECT-12345_QL-810W".into(),
                    password: SecretPassphrase::from("81012345"),
                    adapter: Some("brother_ql".into()),
                    model: Some("QL-810W".into()),
                    verify: true,
                }),
            ),
        ),
        (
            "wifi.set_credential_result",
            Envelope::new(
                Some("req-wd-1".into()),
                1_796_000_101,
                MessageBody::WifiSetCredentialResult(WifiSetCredentialResult {
                    device_key: "020000112233".into(),
                    ok: true,
                    credential_state: Some(WifiCredentialState::Configured),
                    verified_model: Some("QL-810W".into()),
                    verified_serial: Some("SIM00012345".into()),
                    error_code: None,
                    error_message: None,
                }),
            ),
        ),
        (
            "wifi.clear_credential",
            Envelope::new(
                Some("req-wd-2".into()),
                1_796_000_102,
                MessageBody::WifiClearCredential(WifiClearCredentialRequest {
                    device_key: "020000112233".into(),
                    ssid: "DIRECT-12345_QL-810W".into(),
                }),
            ),
        ),
        (
            "wifi.clear_credential_result",
            Envelope::new(
                Some("req-wd-2".into()),
                1_796_000_103,
                MessageBody::WifiClearCredentialResult(WifiClearCredentialResult {
                    device_key: "020000112233".into(),
                    ok: true,
                    error_code: None,
                    error_message: None,
                }),
            ),
        ),
        (
            "wifi.scan",
            Envelope::new(
                Some("req-wd-3".into()),
                1_796_000_104,
                MessageBody::WifiScan(WifiScanRequest {
                    include_unrecognized: true,
                }),
            ),
        ),
        (
            "wifi.scan_result",
            Envelope::new(
                Some("req-wd-3".into()),
                1_796_000_105,
                MessageBody::WifiScanResult(WifiScanResult {
                    ok: true,
                    devices: vec![wd_device],
                    unrecognized_ssids: vec![ScannedWifiAp {
                        ssid: "CustomPrinterAP".into(),
                        bssid: Some("02:00:00:44:55:66".into()),
                        signal_percent: Some(64),
                        security: WifiSecurityKind::Wpa2Psk,
                    }],
                    host_status: Some(WifiDirectHostStatus::Ready),
                    error_code: None,
                    error_message: None,
                }),
            ),
        ),
        (
            "wifi.disconnect",
            Envelope::new(
                Some("req-wd-4".into()),
                1_796_000_106,
                MessageBody::WifiDisconnect(WifiDisconnectRequest {
                    device_key: "020000112233".into(),
                    adapter_id: Some("wifi:wlan1".into()),
                    ssid: "DIRECT-12345_QL-810W".into(),
                }),
            ),
        ),
        (
            "wifi.disconnect_result",
            Envelope::new(
                Some("req-wd-4".into()),
                1_796_000_107,
                MessageBody::WifiDisconnectResult(WifiDisconnectResult {
                    ok: false,
                    error_code: Some(ErrorCode::DeviceBusyPrinting),
                    error_message: Some("设备打印中".into()),
                }),
            ),
        ),
    ];

    for (expected_type, env) in frames {
        let value = roundtrip(&env);
        assert_eq!(value["v"], PROTOCOL_VERSION);
        assert_eq!(value["type"], expected_type);
    }

    for (code, wire) in [
        (ErrorCode::WifiAuthFailed, "wifi_auth_failed"),
        (ErrorCode::WifiNoDedicatedNic, "wifi_no_dedicated_nic"),
        (ErrorCode::WifiPermissionDenied, "wifi_permission_denied"),
        (ErrorCode::WifiSubnetConflict, "wifi_subnet_conflict"),
    ] {
        let v = serde_json::to_value(code).unwrap();
        assert_eq!(v, wire);
        assert_eq!(serde_json::from_value::<ErrorCode>(v).unwrap(), code);
    }
}

#[test]
fn all_six_wifi_direct_transport_plans_roundtrip_and_apply_defaults() {
    let plans = vec![
        (
            "brother_wifi_direct",
            TransportPlan::BrotherWifiDirect(BrotherWifiDirectPlan {
                pages: vec![ByteRange { offset: 0, len: 64 }],
                tcp_port: 9100,
                prefer_snmp: true,
                chunk_size: 10_000,
                invalidate_bytes: 200,
                send_auto_status_enable: false,
                switch_to_mode_byte: Some(0x01),
                restore_mode_byte: None,
                notify_mode: BrotherNotifyMode::ThreeFramePerPage,
                connect_timeout_ms: 5_000,
                snmp_timeout_ms: 1_500,
                status_timeout_ms: 15_000,
                write_timeout_ms: 30_000,
                print_timeout_ms: 150_000,
            }),
        ),
        (
            "brother_ql_wifi_direct",
            TransportPlan::BrotherQlWifiDirect(BrotherQlWifiDirectPlan {
                pages: vec![ByteRange { offset: 0, len: 64 }],
                tcp_port: 9100,
                prefer_snmp: true,
                chunk_size: 10_000,
                send_auto_status_enable: false,
                switch_to_mode_byte: None,
                restore_mode_byte: None,
                notify_mode: BrotherNotifyMode::ThreeFramePerPage,
                connect_timeout_ms: 5_000,
                snmp_timeout_ms: 1_500,
                status_timeout_ms: 15_000,
                write_timeout_ms: 30_000,
                print_timeout_ms: 150_000,
            }),
        ),
        (
            "brother_ql2_wifi_direct",
            TransportPlan::BrotherQl2WifiDirect(BrotherQl2WifiDirectPlan {
                pages: vec![ByteRange {
                    offset: 0,
                    len: 128,
                }],
                tcp_port: 9100,
                prefer_snmp: true,
                chunk_size: 10_240,
                notify_mode: BrotherNotifyMode::ThreeFramePerPage,
                connect_timeout_ms: 5_000,
                snmp_timeout_ms: 1_500,
                status_timeout_ms: 10_000,
                write_timeout_ms: 60_000,
                print_timeout_ms: 150_000,
            }),
        ),
        (
            "brother_td_rj_wifi_direct",
            TransportPlan::BrotherTdRjWifiDirect(BrotherTdRjWifiDirectPlan {
                pages: vec![ByteRange { offset: 0, len: 64 }],
                job_trailer: Some(ByteRange { offset: 64, len: 4 }),
                tcp_port: 9100,
                prefer_snmp: true,
                chunk_size: 10_000,
                send_auto_status_enable: false,
                switch_to_mode_byte: None,
                restore_mode_byte: Some(0xFF),
                notify_mode: BrotherNotifyMode::ThreeFramePerPage,
                connect_timeout_ms: 5_000,
                snmp_timeout_ms: 1_500,
                status_timeout_ms: 15_000,
                write_timeout_ms: 30_000,
                print_timeout_ms: 150_000,
            }),
        ),
        (
            "brother_vc500w_wifi_direct",
            TransportPlan::BrotherVc500wWifiDirect(BrotherVc500wUsbPlan {
                dispatches: vec![BrotherVc500wDispatchPlan {
                    xml_command: ByteRange { offset: 0, len: 96 },
                    raw_rgb: ByteRange {
                        offset: 96,
                        len: 300,
                    },
                }],
                chunk_size: 4_096,
                read_ack_timeout_ms: 5_000,
                data_ack_timeout_ms: 30_000,
                write_timeout_ms: 30_000,
                completion_timeout_ms: 300_000,
                busy_send_retries: 10,
            }),
        ),
        (
            "epson_wifi_direct",
            TransportPlan::EpsonWifiDirect(EpsonWifiDirectPlan {
                groups: vec![EpsonGroupPlan {
                    offset: 0,
                    len: 256,
                    expected_pages: 1,
                }],
                tcp_port: 9100,
                udp_port: 9100,
                chunk_size: 8_192,
                status_length: 78,
                use_ownership_lock: true,
                completion_mode: EpsonCompletionMode::PageCounter,
                connect_timeout_ms: 5_000,
                udp_timeout_ms: 3_000,
                port_ready_timeout_ms: 10_000,
                completion_timeout_ms: 120_000,
            }),
        ),
    ];

    for (expected_kind, plan) in plans {
        let val = serde_json::to_value(&plan).unwrap();
        assert_eq!(val["kind"], expected_kind);
        let decoded: TransportPlan = serde_json::from_value(val).unwrap();
        assert_eq!(decoded, plan);
    }

    // Minimal JSON relies on defaults for every optional network parameter.
    let min_brother: TransportPlan =
        serde_json::from_str(r#"{"kind":"brother_wifi_direct","pages":[{"offset":0,"len":32}]}"#)
            .unwrap();
    match min_brother {
        TransportPlan::BrotherWifiDirect(p) => {
            assert_eq!(p.tcp_port, 9100);
            assert!(p.prefer_snmp);
            assert_eq!(p.chunk_size, 10_000);
            assert_eq!(p.invalidate_bytes, 200);
            assert_eq!(p.connect_timeout_ms, 5_000);
            assert_eq!(p.snmp_timeout_ms, 1_500);
            assert_eq!(p.write_timeout_ms, 30_000);
        }
        other => panic!("unexpected plan: {other:?}"),
    }

    let min_epson: TransportPlan = serde_json::from_str(
        r#"{"kind":"epson_wifi_direct","groups":[{"offset":0,"len":32,"expected_pages":1}],"status_length":78,"use_ownership_lock":true,"completion_mode":"page_counter"}"#,
    )
    .unwrap();
    match min_epson {
        TransportPlan::EpsonWifiDirect(p) => {
            assert_eq!(p.tcp_port, 9100);
            assert_eq!(p.udp_port, 9100);
            assert_eq!(p.chunk_size, 8_192);
            assert_eq!(p.connect_timeout_ms, 5_000);
            assert_eq!(p.udp_timeout_ms, 3_000);
            assert_eq!(p.port_ready_timeout_ms, 10_000);
            assert_eq!(p.completion_timeout_ms, 120_000);
        }
        other => panic!("unexpected plan: {other:?}"),
    }
}

/// Direction 1: Old agent / old platform JSON (missing every new Wi-Fi Direct field) must
/// deserialize cleanly on the new protocol types with `PROTOCOL_VERSION == 1`.
#[test]
fn backward_compat_old_wire_json_deserializes_into_new_types() {
    assert_eq!(PROTOCOL_VERSION, 1);

    let old_hello_env: Envelope = serde_json::from_str(
        r#"{
            "v": 1,
            "req_id": "h1",
            "ts": 1796000000,
            "type": "agent.hello",
            "body": {
                "protocol_version": 1,
                "min_protocol_version": 1,
                "agent_version": "0.1.0",
                "os": "linux",
                "arch": "x86_64",
                "hostname": "legacy-host",
                "transports": ["usb", "bt_classic", "ble"],
                "capabilities": {
                    "total_max_concurrent": 8,
                    "transports": [{"transport": "usb"}]
                }
            }
        }"#,
    )
    .unwrap();
    match old_hello_env.payload {
        MessageBody::AgentHello(h) => {
            assert!(h.supported_features.is_empty());
            assert!(!h.supports_feature(PROTOCOL_FEATURE_WIFI_DIRECT));
            assert_eq!(h.capabilities.unwrap().wifi_direct_status, None);
        }
        other => panic!("unexpected body: {other:?}"),
    }

    let old_welcome_env: Envelope = serde_json::from_str(
        r#"{
            "v": 1,
            "req_id": "h1",
            "ts": 1796000001,
            "type": "platform.welcome",
            "body": {
                "negotiated_version": 1,
                "agent_id": "ag_legacy",
                "heartbeat_secs": 20,
                "idle_timeout_secs": 45,
                "catalog_hash": "deadbeef"
            }
        }"#,
    )
    .unwrap();
    match old_welcome_env.payload {
        MessageBody::PlatformWelcome(w) => {
            assert!(w.features.is_empty());
            assert!(!w.has_feature(PROTOCOL_FEATURE_WIFI_DIRECT));
        }
        other => panic!("unexpected body: {other:?}"),
    }

    let old_probe_env: Envelope = serde_json::from_str(
        r#"{
            "v": 1,
            "req_id": "p1",
            "ts": 1796000002,
            "type": "device.probe",
            "body": {
                "device_key": "04b8-0705-sn-SIM0001",
                "transport": "usb"
            }
        }"#,
    )
    .unwrap();
    match old_probe_env.payload {
        MessageBody::DeviceProbe(req) => assert!(!req.no_connect),
        other => panic!("unexpected body: {other:?}"),
    }

    let old_device: ReportedDevice = serde_json::from_str(
        r#"{
            "device_key": "04b8-0705-sn-SIM0001",
            "transport": "usb",
            "online": true,
            "identification_confidence": "confirmed"
        }"#,
    )
    .unwrap();
    assert_eq!(old_device.wifi_direct, None);

    let old_catalog_model: CatalogModel = serde_json::from_str(
        r#"{
            "adapter": "epson_labelworks",
            "manufacturer": "Epson",
            "model": "LW-Z5000",
            "requires_local_agent": false
        }"#,
    )
    .unwrap();
    assert_eq!(old_catalog_model.wifi_direct, None);
}

/// Direction 2: New agent / new platform wire JSON must be safely readable by older peers that
/// only know the pre-Wi-Fi-Direct fields and transport enum variants (`usb`, `bt_classic`, `ble`).
#[test]
fn forward_compat_new_wire_json_is_ignored_cleanly_by_legacy_peers() {
    #[derive(Debug, Deserialize, PartialEq, Eq)]
    #[serde(rename_all = "snake_case")]
    enum LegacyTransportKind {
        Usb,
        BtClassic,
        Ble,
    }

    #[derive(Debug, Deserialize)]
    struct LegacyAgentCapabilities {
        #[serde(default)]
        total_max_concurrent: Option<u32>,
    }

    #[derive(Debug, Deserialize)]
    struct LegacyAgentHello {
        protocol_version: u32,
        transports: Vec<LegacyTransportKind>,
        #[serde(default)]
        capabilities: Option<LegacyAgentCapabilities>,
    }

    #[derive(Debug, Deserialize)]
    struct LegacyPlatformWelcome {
        negotiated_version: u32,
        agent_id: String,
    }

    #[derive(Debug, Deserialize)]
    struct LegacyDeviceProbeRequest {
        device_key: String,
        transport: LegacyTransportKind,
    }

    #[derive(Debug, Deserialize)]
    struct LegacyReportedDevice {
        device_key: String,
        transport: LegacyTransportKind,
        online: bool,
    }

    #[derive(Debug, Deserialize)]
    struct LegacyCatalogModel {
        adapter: String,
        model: String,
        requires_local_agent: bool,
    }

    // New agent advertises legacy transports in `transports` and puts `"wifi_direct"` in
    // `supported_features`, so an old platform that only parses `LegacyTransportKind` succeeds.
    let new_hello = AgentHello {
        protocol_version: PROTOCOL_VERSION,
        min_protocol_version: PROTOCOL_VERSION,
        agent_version: "0.2.0".into(),
        os: "windows".into(),
        arch: "x86_64".into(),
        hostname: "host-new".into(),
        transports: vec![
            TransportKind::Usb,
            TransportKind::BtClassic,
            TransportKind::Ble,
        ],
        catalog_hash: Some("hash".into()),
        active_jobs: Vec::new(),
        recent_outcomes: Vec::new(),
        capabilities: Some(AgentCapabilities {
            total_max_concurrent: Some(8),
            transports: vec![TransportCapability {
                transport: TransportKind::Usb,
                max_concurrent: None,
                adapters: vec![AdapterCapability {
                    adapter_id: "usb0".into(),
                    max_concurrent: None,
                }],
            }],
            wifi_direct_status: Some(WifiDirectHostStatus::Ready),
        }),
        supported_features: vec![PROTOCOL_FEATURE_WIFI_DIRECT.into()],
    };
    assert!(new_hello.supports_feature(PROTOCOL_FEATURE_WIFI_DIRECT));
    let hello_json = serde_json::to_string(&new_hello).unwrap();
    let legacy_parsed_hello: LegacyAgentHello = serde_json::from_str(&hello_json).unwrap();
    assert_eq!(legacy_parsed_hello.protocol_version, 1);
    assert_eq!(legacy_parsed_hello.transports.len(), 3);
    assert_eq!(
        legacy_parsed_hello
            .capabilities
            .unwrap()
            .total_max_concurrent,
        Some(8)
    );

    // New platform echoes `features: ["wifi_direct"]`; an older agent ignores unknown `features`.
    let new_welcome = PlatformWelcome {
        negotiated_version: PROTOCOL_VERSION,
        agent_id: "ag_new".into(),
        heartbeat_secs: 20,
        idle_timeout_secs: 45,
        catalog_hash: "hash".into(),
        min_recommended_agent_version: None,
        latest_agent_version: None,
        features: vec![PROTOCOL_FEATURE_WIFI_DIRECT.into()],
    };
    assert!(new_welcome.has_feature(PROTOCOL_FEATURE_WIFI_DIRECT));
    let welcome_json = serde_json::to_string(&new_welcome).unwrap();
    let legacy_parsed_welcome: LegacyPlatformWelcome = serde_json::from_str(&welcome_json).unwrap();
    assert_eq!(legacy_parsed_welcome.negotiated_version, 1);
    assert_eq!(legacy_parsed_welcome.agent_id, "ag_new");

    // Probe request with `no_connect = false` omits `no_connect` completely; with `no_connect = true`
    // an older agent ignores the unknown boolean field.
    let probe_default = DeviceProbeRequest {
        device_key: "04b8-0705-sn-SIM0001".into(),
        transport: TransportKind::Usb,
        adapter: None,
        model: None,
        timeout_ms: None,
        no_connect: false,
    };
    let probe_default_json = serde_json::to_string(&probe_default).unwrap();
    assert!(!probe_default_json.contains("no_connect"));

    let probe_no_connect = DeviceProbeRequest {
        no_connect: true,
        ..probe_default
    };
    let probe_nc_json = serde_json::to_string(&probe_no_connect).unwrap();
    assert!(probe_nc_json.contains("\"no_connect\":true"));
    let legacy_probe: LegacyDeviceProbeRequest = serde_json::from_str(&probe_nc_json).unwrap();
    assert_eq!(legacy_probe.device_key, "04b8-0705-sn-SIM0001");
    assert_eq!(legacy_probe.transport, LegacyTransportKind::Usb);

    // Legacy USB ReportedDevice omits `wifi_direct` when `None`.
    let usb_device = ReportedDevice {
        device_key: "04b8-0705-sn-SIM0001".into(),
        transport: TransportKind::Usb,
        online: true,
        vid: Some(0x04B8),
        pid: Some(0x0705),
        ieee1284_mfg: None,
        ieee1284_mdl: None,
        serial: None,
        port_path: None,
        adapter_id: None,
        location_warning: None,
        manufacturer: Some("Epson".into()),
        model: Some("LW-Z5000".into()),
        adapter: Some("epson_labelworks".into()),
        protocol_family: Some("esclw_l4_78b".into()),
        editor_lite: false,
        identification_confidence: IdentificationConfidence::Confirmed,
        wifi_direct: None,
    };
    let usb_dev_json = serde_json::to_string(&usb_device).unwrap();
    assert!(!usb_dev_json.contains("wifi_direct"));
    let legacy_dev: LegacyReportedDevice = serde_json::from_str(&usb_dev_json).unwrap();
    assert_eq!(legacy_dev.device_key, "04b8-0705-sn-SIM0001");
    assert!(legacy_dev.online);
    assert_eq!(legacy_dev.transport, LegacyTransportKind::Usb);

    // New catalog containing `wifi_direct` rules can be parsed by an old agent that only knows
    // `LegacyCatalogModel`.
    let new_catalog = AgentCatalog {
        catalog_version: CATALOG_SCHEMA_VERSION,
        catalog_hash: String::new(),
        allowed_vendors: ALLOWED_USB_VENDORS.to_vec(),
        models: vec![CatalogModel {
            adapter: "epson_labelworks".into(),
            manufacturer: "Epson".into(),
            model: "LW-Z5000".into(),
            protocol_family: Some("esclw_l4_78b".into()),
            requires_local_agent: false,
            usb: None,
            bluetooth_classic: None,
            ble: None,
            wifi_direct: Some(CatalogWifiDirectRule {
                protocol: WifiDirectNetProtocol::EpsonTprtTcp9100,
                ssid_prefixes: vec!["DIRECT-".into()],
                ssid_model_tokens: vec!["LW-Z5000".into(), "Z5000".into()],
                default_password_policy: WifiDirectDefaultPasswordPolicy::FixedOnce,
                default_password_hint: Some("12345678".into()),
                fallback_ip: None,
                tcp_port: DEFAULT_WIFI_DIRECT_TCP_PORT,
                series_code: None,
                model_code: None,
                status_length: Some(78),
                invalidate_bytes: None,
                supports_tape_feed: true,
                supports_device_settings: true,
                supports_cancel: false,
            }),
        }],
    }
    .with_computed_hash();
    let cat_model_json = serde_json::to_string(&new_catalog.models[0]).unwrap();
    let legacy_cat_model: LegacyCatalogModel = serde_json::from_str(&cat_model_json).unwrap();
    assert_eq!(legacy_cat_model.adapter, "epson_labelworks");
    assert_eq!(legacy_cat_model.model, "LW-Z5000");
    assert!(!legacy_cat_model.requires_local_agent);
}
