//! Tests for atomic dual-file setup commits, crash-recovery WAL replay, and the single
//! authoritative agent-side verified identity write function (`commit_verified_wifi_identity`).

use super::*;
use crate::{
    selection::SelectedDeviceIdentity,
    wifi::secrets::{WifiDeviceIdentity, WifiSecretStore},
};
use lp_agent_proto::{SecretPassphrase, TransportKind, WifiSecurityKind};
use std::path::PathBuf;

fn temp_dir(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("lp-agent-commit-{tag}-{}", uuid::Uuid::new_v4()))
}

#[test]
fn b7_crash_mid_commit_replays_to_all_applied_on_next_open() {
    let dir = temp_dir("crash-redo");
    let sel = SelectedDevicesStore::open(&dir).unwrap();
    let secrets = WifiSecretStore::open(&dir).unwrap();

    let entries = vec![SelectedDeviceEntry {
        transport: TransportKind::WifiDirect,
        device_key: "020000aa1122".into(),
        model: Some("QL-810W".into()),
        label: Some("DIRECT-WAL_QL-810W".into()),
        identity: Default::default(),
    }];
    let staged = vec![StagedWifiSecretUpdate::SetCredential {
        device_key: "020000aa1122".into(),
        ssid: "DIRECT-WAL_QL-810W".into(),
        passphrase: SecretPassphrase::new("wal-secret-pass-99"),
        identity: WifiDeviceIdentity::default(),
    }];

    // Simulate crash right after writing WAL + wifi_secrets.json (before selected_devices.json).
    let err = commit_setup_state_inner(
        &dir,
        &sel,
        Some(entries),
        crate::cli::setup::ExplicitCancellationBatch::empty(),
        &secrets,
        &staged,
        true,
    );
    assert!(err.is_err());
    assert!(dir.join(SETUP_COMMIT_JOURNAL_FILE).exists());
    assert!(dir.join(WIFI_SECRETS_FILE).exists());
    assert!(!dir.join(SELECTED_DEVICES_FILE).exists());

    // Next process opening SelectedDevicesStore automatically replays WAL -> BOTH files applied!
    let recovered_sel = SelectedDevicesStore::open(&dir).unwrap();
    assert!(recovered_sel.is_selected(TransportKind::WifiDirect, "020000aa1122"));
    assert!(!dir.join(SETUP_COMMIT_JOURNAL_FILE).exists());

    let recovered_sec = WifiSecretStore::open(&dir).unwrap();
    assert_eq!(
        recovered_sec
            .get_for_ssid("020000aa1122", "DIRECT-WAL_QL-810W")
            .unwrap()
            .map(|s| s.passphrase.as_str().to_owned())
            .as_deref(),
        Some("wal-secret-pass-99")
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn b7_stale_selection_revision_aborts_commit_with_neither_file_modified() {
    let dir = temp_dir("abort-none");
    let init_sel = SelectedDevicesStore::open(&dir).unwrap();
    init_sel
        .replace_all(vec![SelectedDeviceEntry {
            transport: TransportKind::Usb,
            device_key: "04f9-2086-sn-INITIAL".into(),
            model: Some("PT-P950NW".into()),
            label: Some("INITIAL".into()),
            identity: Default::default(),
        }])
        .unwrap();

    let stale_sel = SelectedDevicesStore::open(&dir).unwrap();
    let concurrent_sel = SelectedDevicesStore::open(&dir).unwrap();
    concurrent_sel
        .replace_all(vec![SelectedDeviceEntry {
            transport: TransportKind::Usb,
            device_key: "04f9-2086-sn-CONCURRENT".into(),
            model: Some("PT-P950NW".into()),
            label: Some("CONCURRENT".into()),
            identity: Default::default(),
        }])
        .unwrap();

    let secrets = WifiSecretStore::open(&dir).unwrap();
    let staged = vec![StagedWifiSecretUpdate::SetCredential {
        device_key: "020000bb3344".into(),
        ssid: "DIRECT-ABORT_QL-810W".into(),
        passphrase: SecretPassphrase::new("should-not-write"),
        identity: WifiDeviceIdentity::default(),
    }];

    let res = commit_setup_state(
        &dir,
        &stale_sel,
        Some(vec![SelectedDeviceEntry {
            transport: TransportKind::WifiDirect,
            device_key: "020000bb3344".into(),
            model: Some("QL-810W".into()),
            label: Some("DIRECT-ABORT_QL-810W".into()),
            identity: Default::default(),
        }]),
        crate::cli::setup::ExplicitCancellationBatch::empty(),
        &secrets,
        &staged,
    );
    assert!(
        res.is_err(),
        "stale revision must abort atomic setup commit"
    );
    assert!(
        !dir.join(WIFI_SECRETS_FILE).exists(),
        "aborted commit must NOT write wifi_secrets.json"
    );
    assert!(!dir.join(SETUP_COMMIT_JOURNAL_FILE).exists());
    let latest = SelectedDevicesStore::open(&dir).unwrap();
    assert!(latest.is_selected(TransportKind::Usb, "04f9-2086-sn-CONCURRENT"));
    assert!(!latest.is_selected(TransportKind::WifiDirect, "020000bb3344"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn single_identity_write_rejects_anchor_conflict_and_leaves_both_stores_untouched() {
    let dir = temp_dir("id-conflict");
    let sel = SelectedDevicesStore::open(&dir).unwrap();
    let secrets = WifiSecretStore::open(&dir).unwrap();

    sel.replace_all(vec![SelectedDeviceEntry {
        transport: TransportKind::WifiDirect,
        device_key: "020000cc5566".into(),
        model: Some("QL-810W".into()),
        label: Some("DIRECT-ID_QL-810W".into()),
        identity: SelectedDeviceIdentity {
            adapter: Some("brother_ql".into()),
            model: Some("QL-810W".into()),
            serial: Some("SN-ORIG-001".into()),
            ssid: Some("DIRECT-ID_QL-810W".into()),
            bssid: Some("020000cc5566".into()),
            ..Default::default()
        },
    }])
    .unwrap();

    // Conflicting serial MUST fail and touch neither wifi_secrets.json nor selected_devices.json.
    let err = commit_verified_wifi_identity(
        Some(&sel),
        &secrets,
        VerifiedWifiIdentityWrite {
            device_key: "020000cc5566",
            ssid: "DIRECT-ID_QL-810W",
            passphrase: Some(SecretPassphrase::new("NewSecretPass88")),
            identity: WifiDeviceIdentity {
                adapter: Some("brother_ql".into()),
                model: Some("QL-810W".into()),
                serial: Some("SN-SPOOF-999".into()),
                bssid: Some("02:00:00:CC:55:66".into()),
                security: Some(WifiSecurityKind::Wpa2Psk),
                confirmed: true,
                custom_ssid: false,
            },
            update_secrets_only_if_present: false,
            require_serial_proof_for_new_bssid: false,
        },
    )
    .unwrap_err();
    assert!(
        matches!(err, IdentityWriteError::AnchorConflict(_)),
        "expected AnchorConflict, got {err:?}"
    );
    assert!(!dir.join(WIFI_SECRETS_FILE).exists());
    let reloaded_sel = SelectedDevicesStore::open(&dir).unwrap();
    assert_eq!(
        reloaded_sel
            .entry_for(TransportKind::WifiDirect, "020000cc5566")
            .unwrap()
            .identity
            .serial
            .as_deref(),
        Some("SN-ORIG-001")
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn single_identity_write_commits_both_files_atomically_and_replays_after_crash() {
    let dir = temp_dir("id-atomic");
    let sel = SelectedDevicesStore::open(&dir).unwrap();
    let secrets = WifiSecretStore::open(&dir).unwrap();

    // Raw SSID with leading and trailing spaces MUST be preserved verbatim.
    let raw_ssid = " DIRECT-SPACE_QL-810W ";
    sel.replace_all(vec![SelectedDeviceEntry {
        transport: TransportKind::WifiDirect,
        device_key: "wd-space-key".into(),
        model: Some("QL-810W".into()),
        label: Some(raw_ssid.into()),
        identity: SelectedDeviceIdentity {
            adapter: Some("brother_ql".into()),
            model: Some("QL-810W".into()),
            ssid: Some(raw_ssid.into()),
            ..Default::default()
        },
    }])
    .unwrap();

    let crash_res = commit_verified_wifi_identity_inner(
        Some(&sel),
        &secrets,
        VerifiedWifiIdentityWrite {
            device_key: "wd-space-key",
            ssid: raw_ssid,
            passphrase: Some(SecretPassphrase::new("SpacePass123")),
            identity: WifiDeviceIdentity {
                adapter: Some("brother_ql".into()),
                model: Some("QL-810W".into()),
                serial: Some("SN-VERIFIED-7".into()),
                bssid: Some("02:00:00:DD:77:88".into()),
                security: Some(WifiSecurityKind::Wpa2Psk),
                confirmed: true,
                custom_ssid: false,
            },
            update_secrets_only_if_present: false,
            require_serial_proof_for_new_bssid: false,
        },
        true,
    );
    assert!(crash_res.is_err());
    assert!(dir.join(SETUP_COMMIT_JOURNAL_FILE).exists());

    // Reopening replays WAL so BOTH selection and secrets have the exact verified identity.
    let recovered_sel = SelectedDevicesStore::open(&dir).unwrap();
    let recovered_sec = WifiSecretStore::open(&dir).unwrap();
    let entry = recovered_sel
        .entry_for(TransportKind::WifiDirect, "wd-space-key")
        .unwrap();
    assert_eq!(entry.identity.serial.as_deref(), Some("SN-VERIFIED-7"));
    assert_eq!(entry.identity.bssid.as_deref(), Some("020000dd7788"));
    assert_eq!(entry.identity.ssid.as_deref(), Some(raw_ssid));

    let secret = recovered_sec
        .get_for_ssid("wd-space-key", raw_ssid)
        .unwrap()
        .expect("secret must be stored under exact raw SSID");
    assert_eq!(secret.passphrase.as_str(), "SpacePass123");
    let meta = recovered_sec
        .list_persisted_devices()
        .into_iter()
        .find(|d| d.device_key == "wd-space-key")
        .unwrap();
    assert_eq!(meta.identity.serial.as_deref(), Some("SN-VERIFIED-7"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn single_identity_write_refuses_to_recreate_removed_selection_file() {
    let dir = temp_dir("id-removed-sel");
    let sel = SelectedDevicesStore::open(&dir).unwrap();
    let secrets = WifiSecretStore::open(&dir).unwrap();

    sel.replace_all(vec![SelectedDeviceEntry {
        transport: TransportKind::WifiDirect,
        device_key: "020000ee9900".into(),
        model: Some("QL-810W".into()),
        label: Some("DIRECT-OLD_QL-810W".into()),
        identity: SelectedDeviceIdentity {
            adapter: Some("brother_ql".into()),
            model: Some("QL-810W".into()),
            ssid: Some("DIRECT-OLD_QL-810W".into()),
            ..Default::default()
        },
    }])
    .unwrap();

    // Remove selected_devices.json while the old process instance still holds `sel` in memory.
    fs::remove_file(dir.join(SELECTED_DEVICES_FILE)).unwrap();

    let err = commit_verified_wifi_identity(
        Some(&sel),
        &secrets,
        VerifiedWifiIdentityWrite {
            device_key: "020000ee9900",
            ssid: "DIRECT-OLD_QL-810W",
            passphrase: Some(SecretPassphrase::new("ShouldNotWrite1")),
            identity: WifiDeviceIdentity {
                adapter: Some("brother_ql".into()),
                model: Some("QL-810W".into()),
                serial: Some("SN-NEW".into()),
                bssid: Some("02:00:00:EE:99:00".into()),
                security: Some(WifiSecurityKind::Wpa2Psk),
                confirmed: true,
                custom_ssid: false,
            },
            update_secrets_only_if_present: false,
            require_serial_proof_for_new_bssid: false,
        },
    )
    .unwrap_err();
    assert!(
        matches!(err, IdentityWriteError::SelectionUnavailable(_)),
        "expected SelectionUnavailable, got {err:?}"
    );
    assert!(
        !dir.join(SELECTED_DEVICES_FILE).exists(),
        "must NEVER recreate deleted selected_devices.json from stale memory"
    );
    assert!(
        !dir.join(WIFI_SECRETS_FILE).exists(),
        "must NOT write wifi_secrets.json when selection file is missing/unknown"
    );
    assert!(
        sel.is_selection_unknown(),
        "old store instance must drop stale memory back to Unknown"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn single_identity_write_enforces_serial_proof_for_new_bssid_and_key_bssid_match() {
    let dir = temp_dir("id-bssid-rules");
    let sel = SelectedDevicesStore::open(&dir).unwrap();
    let secrets = WifiSecretStore::open(&dir).unwrap();

    sel.replace_all(vec![
        SelectedDeviceEntry {
            transport: TransportKind::WifiDirect,
            device_key: "wd-unbound-serial".into(),
            model: Some("VC-500W".into()),
            label: Some("Brother VC-500W 1234".into()),
            identity: SelectedDeviceIdentity {
                adapter: Some("brother_vc500w".into()),
                model: Some("VC-500W".into()),
                serial: Some("SN-RECORDED-1".into()),
                ssid: Some("Brother VC-500W 1234".into()),
                bssid: None,
                ..Default::default()
            },
        },
        SelectedDeviceEntry {
            transport: TransportKind::WifiDirect,
            device_key: "020000112233".into(),
            model: Some("VC-500W".into()),
            label: Some("Brother VC-500W 5678".into()),
            identity: SelectedDeviceIdentity {
                adapter: Some("brother_vc500w".into()),
                model: Some("VC-500W".into()),
                ssid: Some("Brother VC-500W 5678".into()),
                ..Default::default()
            },
        },
    ])
    .unwrap();

    // 1. First-time BSSID binding without live serial proof when serial anchor exists MUST fail.
    let err = commit_verified_wifi_identity(
        Some(&sel),
        &secrets,
        VerifiedWifiIdentityWrite {
            device_key: "wd-unbound-serial",
            ssid: "Brother VC-500W 1234",
            passphrase: Some(SecretPassphrase::new("PassNoSerial1")),
            identity: WifiDeviceIdentity {
                adapter: Some("brother_vc500w".into()),
                model: Some("VC-500W".into()),
                serial: None,
                bssid: Some("02:00:00:AA:BB:CC".into()),
                security: Some(WifiSecurityKind::Wpa2Psk),
                confirmed: true,
                custom_ssid: false,
            },
            update_secrets_only_if_present: false,
            require_serial_proof_for_new_bssid: true,
        },
    )
    .unwrap_err();
    assert!(matches!(err, IdentityWriteError::AnchorConflict(_)));
    assert!(!dir.join(WIFI_SECRETS_FILE).exists());
    assert_eq!(
        SelectedDevicesStore::open(&dir)
            .unwrap()
            .entry_for(TransportKind::WifiDirect, "wd-unbound-serial")
            .unwrap()
            .identity
            .bssid,
        None
    );

    // 2. Embedded 12-hex BSSID in device_key contradicting incoming BSSID MUST fail.
    let key_err = commit_verified_wifi_identity(
        Some(&sel),
        &secrets,
        VerifiedWifiIdentityWrite {
            device_key: "020000112233",
            ssid: "Brother VC-500W 5678",
            passphrase: None,
            identity: WifiDeviceIdentity {
                adapter: Some("brother_vc500w".into()),
                model: Some("VC-500W".into()),
                bssid: Some("02:00:00:99:88:77".into()),
                ..Default::default()
            },
            update_secrets_only_if_present: false,
            require_serial_proof_for_new_bssid: false,
        },
    )
    .unwrap_err();
    assert!(matches!(key_err, IdentityWriteError::AnchorConflict(_)));
    assert!(!dir.join(WIFI_SECRETS_FILE).exists());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn concurrent_cancellation_ack_and_wifi_identity_commit_never_deadlock() {
    use std::sync::{Arc, Barrier, mpsc};
    use std::time::Duration;

    let dir = temp_dir("lock-order-stress");
    let sel = Arc::new(SelectedDevicesStore::open(&dir).unwrap());
    let secrets = Arc::new(WifiSecretStore::open(&dir).unwrap());

    sel.replace_all(vec![SelectedDeviceEntry {
        transport: TransportKind::WifiDirect,
        device_key: "020000aa4455".into(),
        model: Some("QL-810W".into()),
        label: Some("DIRECT-LOCK_QL-810W".into()),
        identity: SelectedDeviceIdentity {
            adapter: Some("brother_ql".into()),
            model: Some("QL-810W".into()),
            ssid: Some("DIRECT-LOCK_QL-810W".into()),
            ..Default::default()
        },
    }])
    .unwrap();

    const ITERS: usize = 80;
    let barrier = Arc::new(Barrier::new(3));
    let (tx, rx) = mpsc::channel();

    let sel_a = Arc::clone(&sel);
    let b_a = Arc::clone(&barrier);
    let tx_a = tx.clone();
    std::thread::spawn(move || {
        b_a.wait();
        for i in 0..ITERS {
            let id = format!("ack-race-{i}");
            let _ = sel_a.acknowledge_cancellations(&[id]);
            sel_a.record_key_transition_with_device(
                TransportKind::Usb,
                "04f9-2000-nonexistent",
                "04f9-2042-nonexistent",
                None,
            );
        }
        let _ = tx_a.send("ack");
    });

    let sel_b = Arc::clone(&sel);
    let sec_b = Arc::clone(&secrets);
    let b_b = Arc::clone(&barrier);
    let tx_b = tx.clone();
    std::thread::spawn(move || {
        b_b.wait();
        for i in 0..ITERS {
            let pass = format!("LockStressPass{i:03}");
            let res = commit_verified_wifi_identity(
                Some(&sel_b),
                &sec_b,
                VerifiedWifiIdentityWrite {
                    device_key: "020000aa4455",
                    ssid: "DIRECT-LOCK_QL-810W",
                    passphrase: Some(SecretPassphrase::new(pass)),
                    identity: WifiDeviceIdentity {
                        adapter: Some("brother_ql".into()),
                        model: Some("QL-810W".into()),
                        serial: Some("SN-LOCK-01".into()),
                        bssid: Some("02:00:00:AA:44:55".into()),
                        security: Some(WifiSecurityKind::Wpa2Psk),
                        confirmed: true,
                        custom_ssid: false,
                    },
                    update_secrets_only_if_present: false,
                    require_serial_proof_for_new_bssid: false,
                },
            );
            assert!(res.is_ok(), "identity commit failed at iter {i}: {res:?}");
        }
        let _ = tx_b.send("commit");
    });

    let sec_c = Arc::clone(&secrets);
    let b_c = Arc::clone(&barrier);
    let tx_c = tx;
    std::thread::spawn(move || {
        b_c.wait();
        for _ in 0..ITERS {
            let _ = sec_c.has_for_ssid("020000aa4455", "DIRECT-LOCK_QL-810W");
            let _ = sec_c.list_persisted_devices();
        }
        let _ = tx_c.send("secrets_read");
    });

    for _ in 0..3 {
        rx.recv_timeout(Duration::from_secs(10))
            .expect("deadlock detected between StateMutationLock and store mutexes");
    }

    let _ = fs::remove_dir_all(&dir);
}
