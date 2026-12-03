//! Independent-model randomized state-machine verification for setup wizard, selection/secrets
//! persistence, old-instance disk reload, cross-transport same-key disambiguation, and crash
//! pause-marker recovery.
//!
//! Fixed seed: `0x5234_5345_5455_5002` (`12` episodes x `25` steps = `300` total steps).
//!
//! Zero SUT peeking: expected selection membership, saved serial anchors, pending cancellation
//! channels, revision monotonicity, and service-running state are computed purely by `SetupModel`.

#[path = "setup_r3_sm_model.rs"]
mod sm_model;

use super::*;
use crate::{
    logging::{set_global_logger, test_global_logger_lock},
    runtime_status::{SETUP_PAUSED_MARKER_FILE, SetupPausedMarker},
    selection::{SELECTED_DEVICES_FILE, SelectedDeviceEntry, SelectedDevicesStore},
    service::private_acl,
    state::unix_now,
    state_commit::{
        IdentityWriteError, SETUP_COMMIT_JOURNAL_FILE, VerifiedWifiIdentityWrite,
        commit_verified_wifi_identity, recover_pending_commit,
    },
    wifi::secrets::{WIFI_SECRETS_FILE, WifiDeviceIdentity, WifiSecretStore},
};
use lp_agent_proto::{SecretPassphrase, TransportKind};
use sm_model::{
    ModelEntry, SHARED_BT_BLE_KEY, ScriptIo, SetupModel, SplitMix64, TrackingSvc, U1_KEY, U2_KEY,
    WIFI_KEY, WIFI_SSID, canon_key, make_ctx, make_shared_bt_ble_ctx, seed_creds,
    seed_wifi_selected_and_secret, temp_dir,
};
use std::{fs, sync::atomic::Ordering};

const SM_SEED: u64 = 0x5234_5345_5455_5002;
const SM_SAMPLES: usize = 12;
const SM_STEPS_PER_SAMPLE: usize = 25;

#[tokio::test]
async fn r3_setup_and_selection_file_randomized_state_machine() {
    let _log_lock = test_global_logger_lock().lock().await;
    set_global_logger(None);

    let mut rng = SplitMix64(SM_SEED);
    let mut total_steps = 0usize;
    let mut select_adds_verified = 0usize;
    let mut cross_transport_checks = 0usize;
    let mut old_instance_reload_checks = 0usize;
    let mut pause_recovery_checks = 0usize;
    let mut empty_unknown_checks = 0usize;
    let mut wal_recovery_checks = 0usize;

    let u1_k = canon_key(TransportKind::Usb, U1_KEY);
    let u2_k = canon_key(TransportKind::Usb, U2_KEY);
    let bt_k = canon_key(TransportKind::BtClassic, SHARED_BT_BLE_KEY);
    let ble_k = canon_key(TransportKind::Ble, SHARED_BT_BLE_KEY);

    for sample in 0..SM_SAMPLES {
        let dir = temp_dir(&format!("s{sample}"));
        seed_creds(&dir);
        let svc = TrackingSvc::new(dir.clone(), false);
        let mut model = SetupModel::default();
        // Keep one long-lived "foreground agent" SelectedDevicesStore open across setup mutations!
        let old_foreground_store = SelectedDevicesStore::open_or_empty(&dir);

        for step in 0..SM_STEPS_PER_SAMPLE {
            total_steps += 1;
            let sel_path = dir.join(SELECTED_DEVICES_FILE);
            let sec_path = dir.join(WIFI_SECRETS_FILE);
            let before_sel_bytes = fs::read(&sel_path).ok();
            let before_sec_bytes = fs::read(&sec_path).ok();
            let ctx_tag = format!("sample={sample} step={step}");

            let action = rng.usize(11);
            match action {
                // 0: Incremental `--select` (MUST assert Ok & added when non-conflicting!).
                0 => {
                    let pick_u1 = rng.bool();
                    let u1_swapped = rng.bool();
                    let (target_str, target_k, serial_on_desk) = if pick_u1 {
                        (
                            U1_KEY,
                            u1_k.clone(),
                            if u1_swapped { "SWAP-U1" } else { "ORIG-U1" },
                        )
                    } else {
                        (U2_KEY, u2_k.clone(), "ORIG-U2")
                    };
                    let conflicts_existing = model
                        .entries
                        .get(&target_k)
                        .and_then(|e| e.serial.as_deref())
                        .is_some_and(|saved| saved != serial_on_desk);

                    let ctx = make_ctx(true, u1_swapped, true, false);
                    let mut io = ScriptIo::non_tty();
                    let res = run_setup_with(
                        SetupOptions {
                            state_dir: dir.clone(),
                            select: vec![target_str.into()],
                            no_service: true,
                            ..Default::default()
                        },
                        ctx,
                        &mut io,
                        &svc,
                    )
                    .await;
                    if conflicts_existing {
                        assert!(
                            res.is_err(),
                            "{ctx_tag}: conflicting --select on {target_str} must fail closed"
                        );
                    } else {
                        res.unwrap_or_else(|e| {
                            panic!("{ctx_tag}: valid --select {target_str} MUST succeed: {e}")
                        });
                        model.select_key(target_k, Some(serial_on_desk));
                        select_adds_verified += 1;
                    }
                }

                // 1: Incremental `--deselect` for one USB device.
                1 => {
                    let (target_str, target_k) = if rng.bool() {
                        (U1_KEY, u1_k.clone())
                    } else {
                        (U2_KEY, u2_k.clone())
                    };
                    let ctx = make_ctx(rng.bool(), false, rng.bool(), false);
                    let mut io = ScriptIo::non_tty();
                    let res = run_setup_with(
                        SetupOptions {
                            state_dir: dir.clone(),
                            deselect: vec![target_str.into()],
                            no_service: true,
                            ..Default::default()
                        },
                        ctx,
                        &mut io,
                        &svc,
                    )
                    .await;
                    if model.entries.contains_key(&target_k) {
                        res.unwrap_or_else(|e| {
                            panic!("{ctx_tag}: valid --deselect {target_str} MUST succeed: {e}")
                        });
                        model.deselect_key(&target_k);
                    } else {
                        assert!(
                            res.is_err(),
                            "{ctx_tag}: deselecting absent key must reject"
                        );
                    }
                }

                // 2: Cross-transport same key (`bt_classic` + `ble` sharing SHARED_BT_BLE_KEY):
                //    select both via qualified prefix -> bare `--deselect` MUST reject without
                //    mutating disk -> `ble:...` qualified `--deselect` cancels ONLY BLE!
                2 => {
                    let mut io = ScriptIo::non_tty();
                    run_setup_with(
                        SetupOptions {
                            state_dir: dir.clone(),
                            select: vec![
                                format!("bt_classic:{SHARED_BT_BLE_KEY}"),
                                format!("ble:{SHARED_BT_BLE_KEY}"),
                            ],
                            no_service: true,
                            ..Default::default()
                        },
                        make_shared_bt_ble_ctx(),
                        &mut io,
                        &svc,
                    )
                    .await
                    .expect("qualified bt_classic + ble --select must succeed");
                    model.select_key(bt_k.clone(), None);
                    model.select_key(ble_k.clone(), None);

                    let snap_before_ambig = fs::read(&sel_path).ok();
                    let ambig_err = run_setup_with(
                        SetupOptions {
                            state_dir: dir.clone(),
                            deselect: vec![SHARED_BT_BLE_KEY.into()],
                            no_service: true,
                            ..Default::default()
                        },
                        make_shared_bt_ble_ctx(),
                        &mut io,
                        &svc,
                    )
                    .await
                    .expect_err("bare --deselect matching BtClassic + BLE MUST reject");
                    assert!(ambig_err.to_string().contains("传输"));
                    assert_eq!(fs::read(&sel_path).ok(), snap_before_ambig);

                    run_setup_with(
                        SetupOptions {
                            state_dir: dir.clone(),
                            deselect: vec![format!("ble:{SHARED_BT_BLE_KEY}")],
                            no_service: true,
                            ..Default::default()
                        },
                        make_shared_bt_ble_ctx(),
                        &mut io,
                        &svc,
                    )
                    .await
                    .expect("qualified ble: --deselect must succeed");
                    model.deselect_key(&ble_k);
                    cross_transport_checks += 1;
                }

                // 3: `--select-all` (adds newly seen devices, preserves existing entries' serials).
                3 => {
                    let u1_swapped = rng.bool();
                    let ctx = make_ctx(true, u1_swapped, true, false);
                    let mut io = ScriptIo::non_tty();
                    run_setup_with(
                        SetupOptions {
                            state_dir: dir.clone(),
                            select_all: true,
                            no_service: true,
                            ..Default::default()
                        },
                        ctx,
                        &mut io,
                        &svc,
                    )
                    .await
                    .expect("--select-all must succeed");
                    let u1_sn = if u1_swapped { "SWAP-U1" } else { "ORIG-U1" };
                    model.select_key(u1_k.clone(), Some(u1_sn));
                    model.select_key(u2_k.clone(), Some("ORIG-U2"));
                }

                // 4: `--replace-selection --select U2` (replaces set, cancels all dropped entries).
                4 => {
                    let ctx = make_ctx(true, false, true, false);
                    let mut io = ScriptIo::non_tty();
                    run_setup_with(
                        SetupOptions {
                            state_dir: dir.clone(),
                            select: vec![U2_KEY.into()],
                            replace_selection: true,
                            no_service: true,
                            ..Default::default()
                        },
                        ctx,
                        &mut io,
                        &svc,
                    )
                    .await
                    .expect("--replace-selection --select U2 must succeed");
                    let dropped: Vec<(TransportKind, String)> = model
                        .entries
                        .keys()
                        .filter(|k| *k != &u2_k)
                        .cloned()
                        .collect();
                    for dk in dropped {
                        model.deselect_key(&dk);
                    }
                    model.select_key(u2_k.clone(), Some("ORIG-U2"));
                }

                // 5: Interactive setup (empty site or explicit `none`) vs mid-way cancel (EOF).
                5 => {
                    let empty_site = rng.bool();
                    let (mut io, ctx, explicit_none) = if !empty_site {
                        (
                            ScriptIo::tty_with(vec![None]),
                            make_ctx(true, false, true, false),
                            false,
                        )
                    } else if model.entries.is_empty() {
                        (
                            ScriptIo::tty_with(vec![]),
                            make_ctx(false, false, false, false),
                            false,
                        )
                    } else {
                        (
                            ScriptIo::tty_with(vec![Some("none")]),
                            make_ctx(false, false, false, false),
                            true,
                        )
                    };
                    let res = run_setup_with(
                        SetupOptions {
                            state_dir: dir.clone(),
                            no_service: true,
                            ..Default::default()
                        },
                        ctx,
                        &mut io,
                        &svc,
                    )
                    .await;
                    if empty_site {
                        res.expect("empty site / explicit none interactive setup must succeed");
                        if explicit_none {
                            let all_k: Vec<_> = model.entries.keys().cloned().collect();
                            for k in all_k {
                                model.deselect_key(&k);
                            }
                        } else if !model.known {
                            empty_unknown_checks += 1;
                        }
                    } else {
                        assert!(res.is_err());
                        assert_eq!(fs::read(&sel_path).ok(), before_sel_bytes);
                        assert_eq!(fs::read(&sec_path).ok(), before_sec_bytes);
                    }
                }

                // 6: Delete or corrupt `selected_devices.json` -> fail closed Unknown, old
                //    foreground instance MUST NOT recreate deleted file!
                6 => {
                    let deleted = rng.bool();
                    if deleted {
                        let _ = fs::remove_file(&sel_path);
                    } else {
                        private_acl::write_private_file_atomic(&sel_path, b"{corrupt").unwrap();
                    }
                    model.reset_unknown();
                    let secrets = WifiSecretStore::open(&dir).unwrap();
                    let wres = commit_verified_wifi_identity(
                        Some(&old_foreground_store),
                        &secrets,
                        VerifiedWifiIdentityWrite {
                            device_key: WIFI_KEY,
                            ssid: WIFI_SSID,
                            passphrase: None,
                            identity: WifiDeviceIdentity {
                                model: Some("PT-P750W".into()),
                                serial: Some("WF-SN-01".into()),
                                ..Default::default()
                            },
                            update_secrets_only_if_present: true,
                            require_serial_proof_for_new_bssid: false,
                        },
                    );
                    assert!(matches!(
                        wres,
                        Err(IdentityWriteError::SelectionUnavailable(_))
                    ));
                    let mut io = ScriptIo::tty_with(vec![]);
                    run_setup_with(
                        SetupOptions {
                            state_dir: dir.clone(),
                            no_service: true,
                            ..Default::default()
                        },
                        make_ctx(false, false, false, false),
                        &mut io,
                        &svc,
                    )
                    .await
                    .unwrap();
                    if deleted {
                        assert!(!sel_path.exists());
                    }
                    empty_unknown_checks += 1;
                }

                // 7: Crash pause-marker recovery under `--no-service --stop-service`!
                7 => {
                    svc.running.store(false, Ordering::Release);
                    let stale = SetupPausedMarker {
                        pid: 999_999_999,
                        start_time: Some(1),
                        boot_id: None,
                        paused_at: unix_now() - 60,
                    };
                    private_acl::write_private_file_atomic(
                        &dir.join(SETUP_PAUSED_MARKER_FILE),
                        &serde_json::to_vec(&stale).unwrap(),
                    )
                    .unwrap();
                    let before_starts = svc.start_calls.load(Ordering::Acquire);
                    let mut io = ScriptIo::non_tty();
                    run_setup_with(
                        SetupOptions {
                            state_dir: dir.clone(),
                            select: vec![U2_KEY.into()],
                            stop_service: true,
                            no_service: true,
                            ..Default::default()
                        },
                        make_ctx(false, false, true, false),
                        &mut io,
                        &svc,
                    )
                    .await
                    .expect("--no-service --stop-service must recover stale pause marker");
                    assert!(svc.running.load(Ordering::Acquire));
                    assert!(svc.start_calls.load(Ordering::Acquire) > before_starts);
                    assert!(!dir.join(SETUP_PAUSED_MARKER_FILE).exists());
                    svc.running.store(false, Ordering::Release);
                    model.select_key(u2_k.clone(), Some("ORIG-U2"));
                    pause_recovery_checks += 1;
                }

                // 8: Wi-Fi identity anchor conflict check (must fail closed touching neither file).
                8 => {
                    let (sel_store, secrets) = seed_wifi_selected_and_secret(&dir, &mut model);
                    let snap_sel = fs::read(&sel_path).ok();
                    let snap_sec = fs::read(&sec_path).ok();
                    let err = commit_verified_wifi_identity(
                        Some(&sel_store),
                        &secrets,
                        VerifiedWifiIdentityWrite {
                            device_key: WIFI_KEY,
                            ssid: WIFI_SSID,
                            passphrase: Some(SecretPassphrase::new("99999999")),
                            identity: WifiDeviceIdentity {
                                bssid: Some("02:00:00:AA:11:22".into()),
                                model: Some("PT-P750W".into()),
                                serial: Some("CONFLICT-SERIAL".into()),
                                ..Default::default()
                            },
                            update_secrets_only_if_present: false,
                            require_serial_proof_for_new_bssid: false,
                        },
                    );
                    assert!(matches!(err, Err(IdentityWriteError::AnchorConflict(_))));
                    assert_eq!(fs::read(&sel_path).ok(), snap_sel);
                    assert_eq!(fs::read(&sec_path).ok(), snap_sec);
                }

                // 9: Simulated WAL crash-recovery journal replay.
                9 => {
                    let next_rev = model.min_version + 5;
                    let target_sel = crate::selection::SelectedDevicesFile {
                        revision: next_rev,
                        devices: vec![SelectedDeviceEntry {
                            transport: TransportKind::Usb,
                            device_key: U2_KEY.into(),
                            model: Some("PT-P950NW".into()),
                            label: Some("PT-P950NW".into()),
                            identity: crate::selection::SelectedDeviceIdentity {
                                serial: Some("ORIG-U2".into()),
                                ..Default::default()
                            },
                        }],
                        pending_cancellations: vec![],
                        ..Default::default()
                    };
                    let journal =
                        serde_json::json!({ "version": 1, "target_selection": target_sel });
                    private_acl::write_private_file_atomic(
                        &dir.join(SETUP_COMMIT_JOURNAL_FILE),
                        &serde_json::to_vec(&journal).unwrap(),
                    )
                    .unwrap();
                    assert!(recover_pending_commit(&dir).unwrap());
                    assert!(!dir.join(SETUP_COMMIT_JOURNAL_FILE).exists());
                    model.known = true;
                    model.entries.clear();
                    model.entries.insert(
                        u2_k.clone(),
                        ModelEntry {
                            serial: Some("ORIG-U2".into()),
                        },
                    );
                    model.pending_cancel_keys.clear();
                    model.min_version = next_rev;
                    wal_recovery_checks += 1;
                }

                // 10: Acknowledge pending cancellations via the OLD foreground instance!
                _ => {
                    let ids: Vec<String> = old_foreground_store
                        .pending_cancellations()
                        .into_iter()
                        .map(|c| c.id)
                        .collect();
                    if !ids.is_empty() {
                        old_foreground_store
                            .acknowledge_cancellations(&ids)
                            .unwrap();
                        model.pending_cancel_keys.clear();
                    }
                }
            }

            // === INDEPENDENT-MODEL VERIFICATION ON BOTH FRESH AND OLD FOREGROUND INSTANCE ===
            assert!(!dir.join(SETUP_COMMIT_JOURNAL_FILE).exists());
            let fresh_store = SelectedDevicesStore::open_or_empty(&dir);
            model.assert_matches_store(&fresh_store, &format!("{ctx_tag} fresh"));
            model.assert_matches_store(&old_foreground_store, &format!("{ctx_tag} old_fg"));
            old_instance_reload_checks += 1;
            if model.known {
                model.min_version = model
                    .min_version
                    .max(fresh_store.load_authoritative_snapshot().selection_version);
            }
            let reopened_sec =
                WifiSecretStore::open(&dir).expect("wifi_secrets must remain openable");
            for rec in reopened_sec.list_persisted_devices() {
                if let Some(mut sel_e) =
                    fresh_store.entry_for(TransportKind::WifiDirect, &rec.device_key)
                {
                    assert!(
                        sel_e
                            .merge_wifi_identity_checked(&rec.ssid, &rec.identity)
                            .is_ok()
                    );
                }
            }
        }

        let _ = fs::remove_dir_all(&dir);
    }

    assert_eq!(total_steps, SM_SAMPLES * SM_STEPS_PER_SAMPLE);
    assert!(
        select_adds_verified >= 10,
        "select_adds={select_adds_verified}"
    );
    assert!(
        cross_transport_checks >= 5,
        "cross_transport={cross_transport_checks}"
    );
    assert!(old_instance_reload_checks == total_steps);
    assert!(
        pause_recovery_checks >= 5,
        "pause_recovery={pause_recovery_checks}"
    );
    assert!(
        empty_unknown_checks >= 10,
        "empty_unknown={empty_unknown_checks}"
    );
    assert!(
        wal_recovery_checks >= 5,
        "wal_recovery={wal_recovery_checks}"
    );
    eprintln!(
        "[r4_setup_selection_sm] seed=0x{SM_SEED:016X} samples={SM_SAMPLES} steps={total_steps} select_adds={select_adds_verified} cross_transport={cross_transport_checks} old_fg_reloads={old_instance_reload_checks} pause_recovery={pause_recovery_checks} empty_unknown={empty_unknown_checks} wal_recovery={wal_recovery_checks}"
    );
}
