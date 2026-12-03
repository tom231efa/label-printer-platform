use super::*;
use crate::endpoint::TransportKind;
use serde_json::Value;
use std::collections::BTreeMap;

fn roundtrip(env: &Envelope) -> Value {
    let json = serde_json::to_string(env).unwrap();
    let decoded: Envelope = serde_json::from_str(&json).unwrap();
    assert_eq!(&decoded, env);
    serde_json::from_str(&json).unwrap()
}

#[test]
fn envelope_json_shape_and_all_message_roundtrips() {
    let sample_device = ReportedDevice {
        device_key: "04b8-0705-sn-SIM0001".into(),
        transport: TransportKind::Usb,
        online: true,
        vid: Some(0x04B8),
        pid: Some(0x0705),
        ieee1284_mfg: Some("EPSON".into()),
        ieee1284_mdl: Some("LW-Z5000".into()),
        serial: Some("SIM0001".into()),
        port_path: Some("1.2".into()),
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

    let frames = vec![
        Envelope::new(
            Some("req-1".into()),
            1_796_000_000,
            MessageBody::AgentHello(AgentHello {
                protocol_version: 1,
                min_protocol_version: 1,
                agent_version: "0.1.0".into(),
                os: "linux".into(),
                arch: "x86_64".into(),
                hostname: "workstation-1".into(),
                transports: vec![TransportKind::Usb],
                catalog_hash: Some("abc123".into()),
                active_jobs: vec![ActiveJobSnapshot {
                    job_id: "job-1".into(),
                    device_key: sample_device.device_key.clone(),
                    phase: JobPhase::WritingStarted,
                    confirmed_pages: 0,
                    transmitted_pages: 1,
                    total_pages: 2,
                    transport: Some(TransportKind::Usb),
                    adapter_id: None,
                }],
                recent_outcomes: vec![RecentJobOutcome {
                    job_id: "job-0".into(),
                    transport: Some(TransportKind::Usb),
                    device_key: sample_device.device_key.clone(),
                    outcome: JobOutcome::Completed,
                    confirmed_pages: 1,
                    transmitted_pages: Some(1),
                    total_pages: 1,
                    message: None,
                    final_raw_status_b64: Some("Tg==".into()),
                    finished_at: 1_795_999_990,
                }],
                capabilities: None,
                supported_features: Vec::new(),
            }),
        ),
        Envelope::new(
            Some("req-1".into()),
            1_796_000_001,
            MessageBody::PlatformWelcome(PlatformWelcome {
                negotiated_version: 1,
                agent_id: "ag_01".into(),
                heartbeat_secs: 20,
                idle_timeout_secs: 45,
                catalog_hash: "abc123".into(),
                min_recommended_agent_version: Some("0.1.0".into()),
                latest_agent_version: Some("0.1.0".into()),
                features: Vec::new(),
            }),
        ),
        Envelope::new(
            Some("req-err".into()),
            1_796_000_002,
            MessageBody::Error(ProtocolErrorFrame {
                code: ErrorCode::ProtocolUnsupported,
                message: "协议版本不支持".into(),
                retryable: false,
            }),
        ),
        Envelope::new(
            None,
            1_796_000_003,
            MessageBody::AgentSelectionSnapshot(AgentSelectionSnapshot {
                selection_version: 7,
                selection: AgentSelectionState::from_selected(vec![SelectedDeviceRef::new(
                    TransportKind::Usb,
                    sample_device.device_key.clone(),
                )]),
                pending_cancellations: vec![SelectionCancellation {
                    id: "cancel-7".into(),
                    transport: TransportKind::BtClassic,
                    device_key: "aabbccddeeff".into(),
                    cancelled_at: 1_796_000_003,
                    selection_version: 7,
                }],
            }),
        ),
        Envelope::new(
            None,
            1_796_000_003,
            MessageBody::AgentInventory(AgentInventory {
                devices: vec![sample_device.clone()],
            }),
        ),
        Envelope::new(
            None,
            1_796_000_004,
            MessageBody::AgentDeviceEvent(AgentDeviceEvent {
                kind: DeviceEventKind::Attached,
                device_key: sample_device.device_key.clone(),
                transport: TransportKind::Usb,
                device: Some(sample_device.clone()),
            }),
        ),
        Envelope::new(
            Some("req-probe".into()),
            1_796_000_005,
            MessageBody::DeviceProbe(DeviceProbeRequest {
                device_key: sample_device.device_key.clone(),
                transport: TransportKind::Usb,
                adapter: Some("epson_labelworks".into()),
                model: Some("LW-Z5000".into()),
                timeout_ms: Some(5000),
                no_connect: false,
            }),
        ),
        Envelope::new(
            Some("req-probe".into()),
            1_796_000_006,
            MessageBody::DeviceProbeResult(DeviceProbeResult {
                device_key: sample_device.device_key.clone(),
                ok: true,
                error_code: None,
                error_message: None,
                raw_status_b64: Some("AQID".into()),
                raw_media_chip_b64: None,
                status_format: Some(RawStatusFormat::EpsonBinary78b),
                model_hint: Some("LW-Z5000".into()),
                series_code: None,
                model_code: None,
                editor_lite: false,
                observed_at: 1_796_000_006,
            }),
        ),
        Envelope::new(
            Some("req-job-b".into()),
            1_796_000_007,
            MessageBody::JobDispatch(JobDispatch {
                job_id: "job-b1".into(),
                device_key: "04f9-2086-sn-SIM0002".into(),
                transport: TransportKind::Usb,
                adapter: "brother_raster".into(),
                model: "PT-P950NW".into(),
                payload_url: "/api/agent/jobs/job-b1/payload".into(),
                payload_ticket: "ticket-xyz".into(),
                payload_sha256: "00".repeat(32),
                payload_bytes: 512,
                total_pages: 2,
                expected_media: Some(ExpectedMedia::Brother(ExpectedBrotherMedia {
                    model_code: 0x70,
                    media_type: 0x01,
                    media_width_code: 24,
                    media_length_mm: 0,
                    tape_color: 0x01,
                    text_color: 0x08,
                })),
                transport_plan: TransportPlan::BrotherUsb(BrotherUsbPlan {
                    pages: vec![
                        ByteRange {
                            offset: 0,
                            len: 256,
                        },
                        ByteRange {
                            offset: 256,
                            len: 256,
                        },
                    ],
                    chunk_size: 10_000,
                    invalidate_bytes: 200,
                    send_auto_status_enable: false,
                    switch_to_mode_byte: None,
                    restore_mode_byte: None,
                    notify_mode: BrotherNotifyMode::ThreeFramePerPage,
                    status_timeout_ms: 15_000,
                    print_timeout_ms: 150_000,
                }),
            }),
        ),
        Envelope::new(
            Some("req-job-e".into()),
            1_796_000_008,
            MessageBody::JobDispatch(JobDispatch {
                job_id: "job-e1".into(),
                device_key: sample_device.device_key.clone(),
                transport: TransportKind::Usb,
                adapter: "epson_labelworks".into(),
                model: "LW-Z5000".into(),
                payload_url: "/api/agent/jobs/job-e1/payload".into(),
                payload_ticket: "ticket-abc".into(),
                payload_sha256: "11".repeat(32),
                payload_bytes: 1024,
                total_pages: 1,
                expected_media: Some(ExpectedMedia::Epson(ExpectedEpsonMedia {
                    media_width_code: 5,
                    media_type: 0,
                    raw_fields: BTreeMap::from([("TO".into(), 0)]),
                })),
                transport_plan: TransportPlan::EpsonUsb(EpsonUsbPlan {
                    groups: vec![EpsonGroupPlan {
                        offset: 0,
                        len: 1024,
                        expected_pages: 1,
                    }],
                    chunk_size: 8_192,
                    status_length: 78,
                    use_ownership_lock: true,
                    completion_mode: EpsonCompletionMode::PageCounter,
                    ep0_recipient: Some(EpsonEp0Recipient::Interface),
                    port_ready_timeout_ms: 10_000,
                    completion_timeout_ms: 120_000,
                }),
            }),
        ),
        Envelope::new(
            Some("req-job-e".into()),
            1_796_000_009,
            MessageBody::JobProgress(JobProgress {
                job_id: "job-e1".into(),
                device_key: sample_device.device_key.clone(),
                phase: JobPhase::WritingStarted,
                confirmed_pages: 0,
                transmitted_pages: 1,
                total_pages: 1,
                raw_status_b64: None,
                detail: None,
            }),
        ),
        Envelope::new(
            Some("req-job-e".into()),
            1_796_000_010,
            MessageBody::JobResult(JobResult {
                job_id: "job-e1".into(),
                device_key: sample_device.device_key.clone(),
                outcome: JobOutcome::Uncertain,
                busy: false,
                confirmed_pages: 0,
                transmitted_pages: Some(1),
                total_pages: 1,
                error_code: Some(ErrorCode::DeviceDetached),
                message: Some("设备已断开".into()),
                final_raw_status_b64: None,
            }),
        ),
        Envelope::new(
            Some("req-feed".into()),
            1_796_000_011,
            MessageBody::DeviceTapeFeed(DeviceTapeFeedRequest {
                device_key: sample_device.device_key.clone(),
                transport: TransportKind::Usb,
                model: "LW-Z5000".into(),
                cut: true,
                status_length: 78,
                use_ownership_lock: true,
                ep0_recipient: None,
            }),
        ),
        Envelope::new(
            Some("req-feed".into()),
            1_796_000_012,
            MessageBody::DeviceTapeFeedResult(DeviceTapeFeedResult {
                device_key: sample_device.device_key.clone(),
                ok: true,
                error_code: None,
                error_message: None,
                final_raw_status_b64: Some("Tg==".into()),
            }),
        ),
        Envelope::new(
            Some("req-set".into()),
            1_796_000_013,
            MessageBody::DeviceSettings(DeviceSettingsRequest {
                device_key: sample_device.device_key.clone(),
                transport: TransportKind::Usb,
                model: "LW-Z5000".into(),
                status_length: 78,
                use_ownership_lock: true,
                ep0_recipient: None,
                op: DeviceSettingsOp::Write {
                    changes: vec![SettingChange {
                        item_id: 0x1011,
                        value: 3,
                    }],
                },
            }),
        ),
        Envelope::new(
            Some("req-set".into()),
            1_796_000_014,
            MessageBody::DeviceSettingsResult(DeviceSettingsResult {
                device_key: sample_device.device_key.clone(),
                ok: true,
                error_code: None,
                error_message: None,
                values: vec![SettingValue {
                    item_id: 0x1011,
                    value: 3,
                }],
                writes: vec![SettingWriteOutcome {
                    item_id: 0x1011,
                    previous: Some(1),
                    requested: 3,
                    value: 3,
                }],
                final_raw_status_b64: Some("Tg==".into()),
            }),
        ),
        Envelope::new(
            Some("req-el".into()),
            1_796_000_015,
            MessageBody::DeviceSwitchEditorLite(SwitchEditorLiteRequest {
                device_key: "04f9-2065-path-1.3".into(),
                timeout_ms: Some(10_000),
            }),
        ),
        Envelope::new(
            Some("req-el".into()),
            1_796_000_016,
            MessageBody::DeviceSwitchEditorLiteResult(SwitchEditorLiteResult {
                device_key: "04f9-2065-path-1.3".into(),
                ok: true,
                new_device_key: Some("04f9-2062-sn-SIM0003".into()),
                error_code: None,
                error_message: None,
            }),
        ),
    ];

    let first = roundtrip(&frames[0]);
    assert_eq!(first["v"], 1);
    assert_eq!(first["type"], "agent.hello");
    assert_eq!(first["req_id"], "req-1");
    assert_eq!(first["ts"], 1_796_000_000);
    assert!(first["body"].is_object());

    for frame in &frames[1..] {
        let val = roundtrip(frame);
        assert_eq!(val["v"], 1);
        assert!(val["type"].is_string());
        assert!(val["body"].is_object());
    }
}

#[test]
fn version_negotiation_and_enroll_dto_roundtrip() {
    assert_eq!(negotiate_version(1, 1, 1, 1), Ok(1));
    assert_eq!(negotiate_version(1, 3, 2, 4), Ok(3));
    assert_eq!(
        negotiate_version(2, 3, 1, 1),
        Err(ErrorCode::ProtocolUnsupported)
    );
    assert_eq!(
        negotiate_version(0, 1, 1, 1),
        Err(ErrorCode::ProtocolUnsupported)
    );

    let req = EnrollRequest {
        pair_code: "lp_pair_test".into(),
        hostname: "host-a".into(),
        os: "linux".into(),
        arch: "x86_64".into(),
        agent_version: "0.1.0".into(),
        transports: vec![TransportKind::Usb],
    };
    let req_decoded: EnrollRequest =
        serde_json::from_str(&serde_json::to_string(&req).unwrap()).unwrap();
    assert_eq!(req_decoded, req);

    let resp = EnrollResponse {
        agent_id: "ag_01".into(),
        agent_token: "test-token-placeholder".into(),
        ws_path: Some("/api/agent/ws".into()),
        catalog_hash: Some("deadbeef".into()),
    };
    let resp_decoded: EnrollResponse =
        serde_json::from_str(&serde_json::to_string(&resp).unwrap()).unwrap();
    assert_eq!(resp_decoded, resp);
}

#[test]
fn uninstall_messages_and_removed_code_roundtrip() {
    let request =
        serde_json::to_value(MessageBody::AgentUninstall(AgentUninstallRequest::default()))
            .unwrap();
    assert_eq!(request["type"], "agent.uninstall");
    assert!(request["body"].is_object());

    let result = MessageBody::AgentUninstallResult(AgentUninstallResult {
        accepted: true,
        error_code: None,
        error_message: None,
    });
    let json = serde_json::to_string(&result).unwrap();
    assert_eq!(serde_json::from_str::<MessageBody>(&json).unwrap(), result);
    assert!(json.contains("\"agent.uninstall_result\""));

    assert_eq!(
        serde_json::to_value(ErrorCode::AgentRemoved).unwrap(),
        "agent_removed"
    );
}

#[test]
fn bt_classic_plans_and_status_formats_roundtrip() {
    let brother_plan = TransportPlan::BrotherBtClassic(BrotherBtClassicPlan {
        pages: vec![ByteRange { offset: 0, len: 64 }],
        chunk_size: 1_000,
        invalidate_bytes: 100,
        insecure_rfcomm: true,
        send_auto_status_enable: false,
        switch_to_mode_byte: None,
        restore_mode_byte: None,
        notify_mode: BrotherNotifyMode::ThreeFramePerPage,
        post_connect_delay_ms: 100,
        pre_close_delay_ms: 200,
        status_timeout_ms: 15_000,
        print_timeout_ms: 150_000,
    });
    let b_json = serde_json::to_string(&brother_plan).unwrap();
    assert!(b_json.contains("\"kind\":\"brother_bt_classic\""));
    assert_eq!(
        serde_json::from_str::<TransportPlan>(&b_json).unwrap(),
        brother_plan
    );

    // Defaults apply when optional fields are omitted.
    let minimal_brother: TransportPlan =
        serde_json::from_str(r#"{"kind":"brother_bt_classic","pages":[{"offset":0,"len":16}]}"#)
            .unwrap();
    assert!(matches!(
        minimal_brother,
        TransportPlan::BrotherBtClassic(BrotherBtClassicPlan {
            chunk_size: 1_000,
            invalidate_bytes: 200,
            insecure_rfcomm: false,
            post_connect_delay_ms: 100,
            pre_close_delay_ms: 200,
            ..
        })
    ));

    let epson_plan = TransportPlan::EpsonBtClassic(EpsonBtClassicPlan {
        groups: vec![EpsonGroupPlan {
            offset: 0,
            len: 512,
            expected_pages: 1,
        }],
        chunk_size: 1_024,
        status_protocol: EpsonBtStatusProtocol::Gen2I,
        completion_mode: EpsonCompletionMode::PageCounter,
        post_connect_delay_ms: 100,
        pre_close_delay_ms: 200,
        status_timeout_ms: 10_000,
        completion_timeout_ms: 120_000,
    });
    let e_json = serde_json::to_string(&epson_plan).unwrap();
    assert!(e_json.contains("\"kind\":\"epson_bt_classic\""));
    assert!(e_json.contains("\"status_protocol\":\"gen2_i\""));
    assert_eq!(
        serde_json::from_str::<TransportPlan>(&e_json).unwrap(),
        epson_plan
    );

    assert_eq!(
        serde_json::to_value(RawStatusFormat::EpsonAsciiBdcSt).unwrap(),
        "epson_ascii_bdc_st"
    );
    assert_eq!(
        serde_json::to_value(RawStatusFormat::EpsonBdcSt2).unwrap(),
        "epson_bdc_st2"
    );
    assert_eq!(
        serde_json::to_value(RawStatusFormat::BrotherFbpl8b).unwrap(),
        "brother_fbpl8b"
    );
}

#[test]
fn usb_family_plans_and_expected_media_roundtrip_and_defaults() {
    let ql_plan = TransportPlan::BrotherQlUsb(BrotherQlUsbPlan {
        pages: vec![ByteRange { offset: 0, len: 90 }],
        chunk_size: 10_000,
        send_auto_status_enable: false,
        switch_to_mode_byte: None,
        restore_mode_byte: Some(0xFF),
        notify_mode: BrotherNotifyMode::ThreeFramePerPage,
        status_timeout_ms: 15_000,
        print_timeout_ms: 150_000,
    });
    let ql_json = serde_json::to_string(&ql_plan).unwrap();
    assert!(ql_json.contains("\"kind\":\"brother_ql_usb\""));
    assert_eq!(
        serde_json::from_str::<TransportPlan>(&ql_json).unwrap(),
        ql_plan
    );
    let min_ql: TransportPlan =
        serde_json::from_str(r#"{"kind":"brother_ql_usb","pages":[{"offset":0,"len":12}]}"#)
            .unwrap();
    assert!(matches!(
        min_ql,
        TransportPlan::BrotherQlUsb(BrotherQlUsbPlan {
            chunk_size: 10_000,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            status_timeout_ms: 15_000,
            print_timeout_ms: 150_000,
            ..
        })
    ));

    let tdrj_plan = TransportPlan::BrotherTdRjUsb(BrotherTdRjUsbPlan {
        pages: vec![
            ByteRange { offset: 0, len: 80 },
            ByteRange {
                offset: 80,
                len: 80,
            },
        ],
        job_trailer: Some(ByteRange {
            offset: 160,
            len: 4,
        }),
        chunk_size: 10_000,
        send_auto_status_enable: false,
        switch_to_mode_byte: None,
        restore_mode_byte: None,
        notify_mode: BrotherNotifyMode::ThreeFramePerPage,
        status_timeout_ms: 15_000,
        print_timeout_ms: 150_000,
    });
    let tdrj_json = serde_json::to_string(&tdrj_plan).unwrap();
    assert!(tdrj_json.contains("\"kind\":\"brother_td_rj_usb\""));
    assert_eq!(
        serde_json::from_str::<TransportPlan>(&tdrj_json).unwrap(),
        tdrj_plan
    );
    let min_tdrj: TransportPlan =
        serde_json::from_str(r#"{"kind":"brother_td_rj_usb","pages":[{"offset":0,"len":12}]}"#)
            .unwrap();
    assert!(matches!(
        min_tdrj,
        TransportPlan::BrotherTdRjUsb(BrotherTdRjUsbPlan {
            job_trailer: None,
            chunk_size: 10_000,
            restore_mode_byte: None,
            ..
        })
    ));

    let fbpl_plan = TransportPlan::BrotherFbplUsb(BrotherFbplUsbPlan {
        data: Some(ByteRange {
            offset: 0,
            len: 256,
        }),
        chunk_size: 10_000,
        verify_model_on_precheck: true,
        status_timeout_ms: 5_000,
        write_timeout_ms: 30_000,
        completion_timeout_ms: 120_000,
    });
    let fbpl_json = serde_json::to_string(&fbpl_plan).unwrap();
    assert!(fbpl_json.contains("\"kind\":\"brother_fbpl_usb\""));
    assert_eq!(
        serde_json::from_str::<TransportPlan>(&fbpl_json).unwrap(),
        fbpl_plan
    );
    let min_fbpl: TransportPlan = serde_json::from_str(r#"{"kind":"brother_fbpl_usb"}"#).unwrap();
    assert!(matches!(
        min_fbpl,
        TransportPlan::BrotherFbplUsb(BrotherFbplUsbPlan {
            data: None,
            chunk_size: 10_000,
            verify_model_on_precheck: true,
            status_timeout_ms: 5_000,
            write_timeout_ms: 30_000,
            completion_timeout_ms: 120_000,
        })
    ));

    let ql_media = ExpectedMedia::BrotherQl(ExpectedBrotherQlMedia {
        series_code: 0x34,
        model_code: 0x38,
        media_type: 0x0A,
        media_width_code: 62,
        media_length_code: 0,
        require_two_color_detected: false,
    });
    let ql_m_json = serde_json::to_string(&ql_media).unwrap();
    assert!(ql_m_json.contains("\"vendor\":\"brother_ql\""));
    assert!(!ql_m_json.contains("require_two_color_detected"));
    assert_eq!(
        serde_json::from_str::<ExpectedMedia>(&ql_m_json).unwrap(),
        ql_media
    );

    let ql_bicolor_media = ExpectedMedia::BrotherQl(ExpectedBrotherQlMedia {
        series_code: 0x34,
        model_code: 0x38,
        media_type: 0x0A,
        media_width_code: 62,
        media_length_code: 0,
        require_two_color_detected: true,
    });
    let ql_bi_json = serde_json::to_string(&ql_bicolor_media).unwrap();
    assert!(ql_bi_json.contains("\"require_two_color_detected\":true"));
    assert_eq!(
        serde_json::from_str::<ExpectedMedia>(&ql_bi_json).unwrap(),
        ql_bicolor_media
    );
    let legacy_ql: ExpectedMedia = serde_json::from_str(
        r#"{"vendor":"brother_ql","series_code":52,"model_code":56,"media_type":10,"media_width_code":62,"media_length_code":0}"#,
    )
    .unwrap();
    assert_eq!(legacy_ql, ql_media);

    let tdrj_media = ExpectedMedia::BrotherTdRj(ExpectedBrotherTdRjMedia {
        series_code: 0x35,
        model_code: 0x42,
    });
    let tdrj_m_json = serde_json::to_string(&tdrj_media).unwrap();
    assert!(tdrj_m_json.contains("\"vendor\":\"brother_td_rj\""));
    assert_eq!(
        serde_json::from_str::<ExpectedMedia>(&tdrj_m_json).unwrap(),
        tdrj_media
    );
}

#[test]
fn brother_ql2_plan_media_probe_chip_and_cancel_roundtrip() {
    let plan = TransportPlan::BrotherQl2Usb(BrotherQl2UsbPlan {
        pages: vec![ByteRange { offset: 0, len: 64 }],
        chunk_size: 10_240,
        notify_mode: BrotherNotifyMode::ThreeFramePerPage,
        status_timeout_ms: 10_000,
        write_timeout_ms: 60_000,
        print_timeout_ms: 150_000,
    });
    let json = serde_json::to_string(&plan).unwrap();
    assert!(json.contains("\"kind\":\"brother_ql2_usb\""));
    assert_eq!(serde_json::from_str::<TransportPlan>(&json).unwrap(), plan);

    let min_plan: TransportPlan =
        serde_json::from_str(r#"{"kind":"brother_ql2_usb","pages":[{"offset":0,"len":12}]}"#)
            .unwrap();
    assert!(matches!(
        min_plan,
        TransportPlan::BrotherQl2Usb(BrotherQl2UsbPlan {
            chunk_size: 10_240,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            status_timeout_ms: 10_000,
            write_timeout_ms: 60_000,
            print_timeout_ms: 150_000,
            ..
        })
    ));

    let media = ExpectedMedia::BrotherQl2(ExpectedBrotherQl2Media {
        series_code: 0x44,
        model_code: 0x35,
        media_type: 0x0A,
        media_width_code: 62,
        media_length_code: 0,
        require_two_color: true,
        require_mode9: false,
        expected_color_mode_code: Some(0x81),
    });
    let m_json = serde_json::to_string(&media).unwrap();
    assert!(m_json.contains("\"vendor\":\"brother_ql2\""));
    assert!(m_json.contains("\"expected_color_mode_code\":129"));
    assert_eq!(
        serde_json::from_str::<ExpectedMedia>(&m_json).unwrap(),
        media
    );

    let min_media: ExpectedMedia = serde_json::from_str(
        r#"{"vendor":"brother_ql2","series_code":68,"model_code":50,"media_type":10,"media_width_code":62,"media_length_code":0}"#,
    )
    .unwrap();
    assert!(matches!(
        min_media,
        ExpectedMedia::BrotherQl2(ExpectedBrotherQl2Media {
            require_two_color: false,
            require_mode9: false,
            expected_color_mode_code: None,
            ..
        })
    ));
    let min_ser = serde_json::to_string(&min_media).unwrap();
    assert!(!min_ser.contains("expected_color_mode_code"));

    // Legacy DeviceProbeResult without raw_media_chip_b64 deserializes cleanly.
    let legacy_probe: DeviceProbeResult = serde_json::from_str(
        r#"{"device_key":"04f9-222a-sn-1","ok":true,"observed_at":1796000001}"#,
    )
    .unwrap();
    assert_eq!(legacy_probe.raw_media_chip_b64, None);
    let legacy_ser = serde_json::to_string(&legacy_probe).unwrap();
    assert!(!legacy_ser.contains("raw_media_chip_b64"));

    let chip_probe = DeviceProbeResult {
        raw_media_chip_b64: Some("SUwAmgA=".into()),
        ..legacy_probe
    };
    let chip_ser = serde_json::to_string(&chip_probe).unwrap();
    assert!(chip_ser.contains("\"raw_media_chip_b64\":\"SUwAmgA=\""));
    assert_eq!(
        serde_json::from_str::<DeviceProbeResult>(&chip_ser).unwrap(),
        chip_probe
    );

    let cancel_req = Envelope::new(
        Some("req-cancel-1".into()),
        1_796_000_010,
        MessageBody::DeviceCancel(DeviceCancelRequest {
            device_key: "04f9-222a-sn-1".into(),
            transport: TransportKind::Usb,
            adapter: Some("brother_ql2".into()),
            model: Some("QL-2150NWB".into()),
            timeout_ms: Some(10_000),
        }),
    );
    assert_eq!(roundtrip(&cancel_req)["type"], "device.cancel");

    let cancel_res = Envelope::new(
        Some("req-cancel-1".into()),
        1_796_000_011,
        MessageBody::DeviceCancelResult(DeviceCancelResult {
            device_key: "04f9-222a-sn-1".into(),
            ok: true,
            error_code: None,
            error_message: None,
        }),
    );
    assert_eq!(roundtrip(&cancel_res)["type"], "device.cancel_result");
}
