use super::*;

fn temp_dir(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("lp-agent-sel-{tag}-{}", uuid::Uuid::new_v4()))
}

#[test]
fn selection_store_roundtrips_deduplicates_and_matches_case_insensitively_for_wireless() {
    let dir = temp_dir("roundtrip");
    let store = SelectedDevicesStore::open(&dir).unwrap();
    assert!(!store.has_selected_devices());
    assert!(!store.is_selected(TransportKind::Usb, "04f9-2086-sn-A1"));

    store
        .replace_all(vec![
            SelectedDeviceEntry {
                transport: TransportKind::WifiDirect,
                device_key: "0200000200AA".into(),
                model: Some("VC-500W".into()),
                label: Some("Brother VC-500W 1234".into()),

                identity: Default::default(),
            },
            SelectedDeviceEntry {
                transport: TransportKind::Usb,
                device_key: "04f9-2086-sn-A1".into(),
                model: Some("PT-P900W".into()),
                label: Some("A1".into()),

                identity: Default::default(),
            },
            SelectedDeviceEntry {
                transport: TransportKind::WifiDirect,
                device_key: "0200000200aa".into(),
                model: Some("VC-500W".into()),
                label: None,

                identity: Default::default(),
            },
        ])
        .unwrap();

    let reopened = SelectedDevicesStore::open(&dir).unwrap();
    assert!(reopened.has_selected_devices());
    assert_eq!(reopened.entries().len(), 2);
    assert!(reopened.is_selected(TransportKind::Usb, "04f9-2086-sn-A1"));
    assert!(!reopened.is_selected(TransportKind::Usb, "04f9-2086-sn-a1"));
    assert!(reopened.is_selected(TransportKind::WifiDirect, "0200000200aa"));
    assert!(reopened.is_selected(TransportKind::WifiDirect, "0200000200AA"));
    assert!(reopened.has_selected_transport(TransportKind::WifiDirect));
    assert!(!reopened.has_selected_transport(TransportKind::Ble));

    // Editor Lite key transition replaces the old key with the new PID key (never keeping the stale drive key).
    reopened.record_key_transition(TransportKind::Usb, "04f9-2086-sn-A1", "04f9-2087-sn-A1");
    let reopened2 = SelectedDevicesStore::open(&dir).unwrap();
    assert!(reopened2.is_selected(TransportKind::Usb, "04f9-2087-sn-A1"));
    assert!(!reopened2.is_selected(TransportKind::Usb, "04f9-2086-sn-A1"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn corrupt_selection_file_falls_back_to_empty_selection() {
    let dir = temp_dir("corrupt");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(SELECTED_DEVICES_FILE), b"{not-json").unwrap();
    let store = SelectedDevicesStore::open_or_empty(&dir);
    assert!(!store.has_selected_devices());
    assert!(!store.is_selected(TransportKind::Usb, "04f9-2086-sn-A1"));
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn s2_wide_selection_file_is_rejected_on_open() {
    use std::os::unix::fs::PermissionsExt;

    let dir = temp_dir("wide-sel");
    let store = SelectedDevicesStore::open(&dir).unwrap();
    store
        .replace_all(vec![SelectedDeviceEntry {
            transport: TransportKind::Usb,
            device_key: "04f9-2086-sn-A1".into(),
            model: Some("PT-P900W".into()),
            label: Some("A1".into()),

            identity: Default::default(),
        }])
        .unwrap();
    let path = dir.join(SELECTED_DEVICES_FILE);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o666)).unwrap();
    let err = match SelectedDevicesStore::open(&dir) {
        Ok(_) => panic!("expected open to reject overly wide 0666 selection file"),
        Err(err) => err,
    };
    assert!(err.to_string().contains("权限过宽"), "err={err}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn s2_stale_store_cannot_overwrite_concurrent_selection_update() {
    let dir = temp_dir("concurrent-sel");
    let init = SelectedDevicesStore::open(&dir).unwrap();
    init.replace_all(vec![
        SelectedDeviceEntry {
            transport: TransportKind::Usb,
            device_key: "04f9-2000-sn-A1".into(),
            model: Some("PT-P900W".into()),
            label: Some("A1".into()),

            identity: Default::default(),
        },
        SelectedDeviceEntry {
            transport: TransportKind::Usb,
            device_key: "04f9-2086-sn-B2".into(),
            model: Some("QL-810W".into()),
            label: Some("B2".into()),

            identity: Default::default(),
        },
    ])
    .unwrap();

    let store_a = SelectedDevicesStore::open(&dir).unwrap();
    let store_b = SelectedDevicesStore::open(&dir).unwrap();

    // Process B deselects A1 and keeps only B2.
    store_b
        .replace_all(vec![SelectedDeviceEntry {
            transport: TransportKind::Usb,
            device_key: "04f9-2086-sn-B2".into(),
            model: Some("QL-810W".into()),
            label: Some("B2".into()),

            identity: Default::default(),
        }])
        .unwrap();

    // Process A holds a stale snapshot: replace_all must be rejected instead of clobbering B.
    assert!(
        store_a
            .replace_all(vec![SelectedDeviceEntry {
                transport: TransportKind::Usb,
                device_key: "04f9-2000-sn-A1".into(),
                model: Some("PT-P900W".into()),
                label: Some("A1".into()),

                identity: Default::default(),
            }])
            .is_err(),
        "stale replace_all must not overwrite a newer revision"
    );

    // Process A attempting key transition for deselected A1 must NOT revive it on disk.
    store_a.record_key_transition(TransportKind::Usb, "04f9-2000-sn-A1", "04f9-2086-sn-A1");
    let latest = SelectedDevicesStore::open(&dir).unwrap();
    assert!(latest.is_selected(TransportKind::Usb, "04f9-2086-sn-B2"));
    assert!(!latest.is_selected(TransportKind::Usb, "04f9-2000-sn-A1"));
    assert!(!latest.is_selected(TransportKind::Usb, "04f9-2086-sn-A1"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn b5_missing_selection_file_reports_unknown_until_explicit_commit() {
    let dir = temp_dir("missing-unknown");
    fs::create_dir_all(&dir).unwrap();
    let store = SelectedDevicesStore::open_or_empty(&dir);
    assert!(
        store.is_selection_unknown(),
        "missing selected_devices.json (e.g. lost file with kept credentials) must report Unknown so platform deletes nothing"
    );
    assert!(!store.has_selected_devices());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn b5_corrupt_selection_file_is_not_moved_before_setup_commits() {
    let dir = temp_dir("corrupt-no-early-move");
    fs::create_dir_all(&dir).unwrap();
    let sel_path = dir.join(SELECTED_DEVICES_FILE);
    fs::write(&sel_path, b"{corrupt-json").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(&sel_path, fs::Permissions::from_mode(0o600)).unwrap();
    }

    let (setup_store, corrupt) = SelectedDevicesStore::open_for_setup(&dir).unwrap();
    assert!(corrupt);
    assert!(
        sel_path.exists(),
        "open_for_setup must NOT move/quarantine corrupt selection file before commit"
    );
    let daemon_store = SelectedDevicesStore::open_or_empty(&dir);
    assert!(daemon_store.is_selection_unknown());
    assert_eq!(
        daemon_store.to_protocol_state(),
        AgentSelectionState::Unknown
    );

    // Once setup actually commits an explicit empty selection, corrupt bytes are backed up and
    // the committed file transitions protocol state to Empty.
    setup_store.replace_all(Vec::new()).unwrap();
    let committed = SelectedDevicesStore::open_or_empty(&dir);
    assert!(!committed.is_selection_unknown());
    assert_eq!(committed.to_protocol_state(), AgentSelectionState::Empty);
    let backups: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("selected_devices.json.corrupt."))
        })
        .collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(fs::read(&backups[0]).unwrap(), b"{corrupt-json");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn r3_old_instance_never_recreates_removed_selection_file_on_ack_key_transition_or_sync() {
    let dir = temp_dir("old-inst-no-recreate");
    let store = SelectedDevicesStore::open(&dir).unwrap();
    store
        .replace_all(vec![
            SelectedDeviceEntry {
                transport: TransportKind::Usb,
                device_key: "04f9-2000-editor".into(),
                model: Some("PT-P700".into()),
                label: None,
                identity: SelectedDeviceIdentity {
                    editor_lite: true,
                    ..Default::default()
                },
            },
            SelectedDeviceEntry {
                transport: TransportKind::WifiDirect,
                device_key: "020000aa1122".into(),
                model: Some("QL-810W".into()),
                label: Some("DIRECT-OLD".into()),
                identity: SelectedDeviceIdentity {
                    ssid: Some("DIRECT-OLD".into()),
                    ..Default::default()
                },
            },
        ])
        .unwrap();

    // Remove selected_devices.json externally while the old running daemon still holds `store`.
    let sel_path = dir.join(SELECTED_DEVICES_FILE);
    fs::remove_file(&sel_path).unwrap();

    store.record_key_transition(TransportKind::Usb, "04f9-2000-editor", "04f9-2061-sn-1");
    assert!(!sel_path.exists());
    assert!(store.is_selection_unknown());

    let secrets = crate::wifi::secrets::WifiSecretStore::open(&dir).unwrap();
    let id_err = crate::state_commit::commit_verified_wifi_identity(
        Some(&store),
        &secrets,
        crate::state_commit::VerifiedWifiIdentityWrite {
            device_key: "020000aa1122",
            ssid: "DIRECT-OLD",
            passphrase: None,
            identity: crate::wifi::secrets::WifiDeviceIdentity {
                serial: Some("SN-1".into()),
                ..Default::default()
            },
            update_secrets_only_if_present: false,
            require_serial_proof_for_new_bssid: false,
        },
    )
    .unwrap_err();
    assert!(matches!(
        id_err,
        crate::state_commit::IdentityWriteError::SelectionUnavailable(_)
    ));
    assert!(!sel_path.exists());
    assert!(store.is_selection_unknown());

    let acked = store
        .acknowledge_cancellations(&["cancel-1".to_owned()])
        .unwrap();
    assert!(!acked);
    assert!(!sel_path.exists());
    assert!(store.is_selection_unknown());

    let _ = fs::remove_dir_all(&dir);
}
