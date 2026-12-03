//! Fixed-seed randomized stateful property test for Wi-Fi Direct identity invariants:
//! - `selected_devices.json` and `wifi_secrets.json` ALWAYS stay mutually consistent (same raw
//!   SSID, compatible model/serial, identical normalized BSSID; zero impostor identity ever written).
//! - ZERO `Confirmed` confidence (in runtime reports OR persisted secrets) without a real live
//!   connection + matching protocol probe.
//! - ZERO scan-only BSSID persistence for unbound (`bssid == None`) SSID-added devices.
//! - Outer-space SSID variants (`base`, ` base`, `base `) always remain 3 distinct keys & raw SSIDs.

use crate::{
    catalog::CatalogStore,
    selection::{SelectedDeviceEntry, SelectedDeviceIdentity, SelectedDevicesStore},
    session::{
        AutoVerifyOutcome, DeviceManager, SessionConfig,
        wifi_tests::mocks::{MockVc500wServer, probe_req},
    },
    state::WriteJournal,
    usb::mock::MockUsbBackend,
    wifi::{
        mock::{MockWifiAp, MockWifiDirectBackend},
        secrets::{StagedWifiSecretUpdate, WifiDeviceIdentity, WifiSecretStore},
        uplink::WifiDirectConfig,
    },
};
use lp_agent_proto::{
    IdentificationConfidence, SecretPassphrase, TransportKind, WifiScanRequest, WifiSecurityKind,
    WifiSetCredentialRequest, build_wifi_direct_device_key, serial_matches_loose,
};
use std::{collections::HashSet, fs, path::Path, sync::Arc, time::Duration};

const ID_SM_SEED: u64 = 0x5233_4349_4445_4E02;
const ID_SM_SEQUENCES: usize = 36;
const ID_SM_STEPS_PER_SEQ: usize = 20;

struct Rng(u64);
impl Rng {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn next_usize(&mut self, bound: usize) -> usize {
        (self.next_u64() as usize) % bound
    }
}

fn norm_bssid(raw: Option<&str>) -> Option<String> {
    let raw = raw?;
    let hex: String = raw
        .bytes()
        .filter(|b| b.is_ascii_hexdigit())
        .map(|b| (b as char).to_ascii_lowercase())
        .collect();
    (hex.len() == 12).then_some(hex)
}

fn build_mgr(
    dir: &Path,
    mock_wifi: MockWifiDirectBackend,
    hint: crate::wifi::UplinkHint,
) -> DeviceManager {
    let mgr = DeviceManager::new(
        Arc::new(MockUsbBackend::new()),
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::fast_for_tests(),
    )
    .with_wifi_backend(
        Arc::new(mock_wifi),
        Arc::new(WifiSecretStore::open(dir).unwrap()),
        WifiDirectConfig {
            idle_timeout: Duration::from_secs(60),
            scan_interval: Duration::from_secs(60),
            connect_timeout: Duration::from_secs(3),
            scan_timeout: Duration::from_secs(2),
            offline_miss_threshold: 2,
            uplink_policy: Default::default(),
        },
    )
    .with_selection_state_dir(dir);
    mgr.set_wifi_uplink_hint(hint);
    mgr.set_wifi_feature_active(true);
    mgr
}

fn assert_identity_invariants(
    seq: usize,
    step: usize,
    dir: &Path,
    mgr: &DeviceManager,
    unbound_key: &str,
    ever_live_verified_keys: &HashSet<String>,
    current_run_verified_keys: &HashSet<String>,
) {
    let disk_sel = SelectedDevicesStore::open(dir).expect("selection store must open cleanly");
    let disk_sec = WifiSecretStore::open(dir).expect("secret store must open cleanly");
    let sec_records = disk_sec.list_persisted_devices();

    for sel in disk_sel.entries() {
        if sel.transport != TransportKind::WifiDirect {
            continue;
        }
        // Impostor serial / BSSID must NEVER enter selected_devices.json.
        assert_ne!(
            sel.identity.serial.as_deref(),
            Some("SYNTH-SM-FAKE"),
            "seq={seq} step={step}: impostor serial leaked into selected_devices.json"
        );
        assert_ne!(
            norm_bssid(sel.identity.bssid.as_deref()).as_deref(),
            Some("02000007000a"),
            "seq={seq} step={step}: impostor BSSID leaked into selected_devices.json"
        );

        if let Some(sec) = sec_records.iter().find(|r| r.device_key == sel.device_key) {
            // Dual-store strict field-by-field consistency check (missing on one side fails too).
            assert_eq!(
                sel.identity.ssid.as_deref(),
                Some(sec.ssid.as_str()),
                "seq={seq} step={step}: SSID missing or diverged for {}",
                sel.device_key
            );
            let sel_model = sel.identity.model.as_deref().or(sel.model.as_deref());
            match (sel_model, sec.identity.model.as_deref()) {
                (Some(sm), Some(km)) => assert!(
                    sm.eq_ignore_ascii_case(km),
                    "seq={seq} step={step}: model diverged ({sm} vs {km}) for {}",
                    sel.device_key
                ),
                (None, None) => {}
                (sm, km) => panic!(
                    "seq={seq} step={step}: one-sided model mismatch ({sm:?} vs {km:?}) for {}",
                    sel.device_key
                ),
            }
            match (
                sel.identity.serial.as_deref(),
                sec.identity.serial.as_deref(),
            ) {
                (Some(ss), Some(ks)) => assert!(
                    serial_matches_loose(ss, ks),
                    "seq={seq} step={step}: serial diverged ({ss} vs {ks}) for {}",
                    sel.device_key
                ),
                (None, None) => {}
                (ss, ks) => panic!(
                    "seq={seq} step={step}: one-sided serial mismatch ({ss:?} vs {ks:?}) for {}",
                    sel.device_key
                ),
            }
            assert_eq!(
                norm_bssid(sel.identity.bssid.as_deref()),
                norm_bssid(sec.identity.bssid.as_deref()),
                "seq={seq} step={step}: BSSID diverged for {}",
                sel.device_key
            );
        }
    }

    for sec in &sec_records {
        assert_ne!(
            sec.identity.serial.as_deref(),
            Some("SYNTH-SM-FAKE"),
            "seq={seq} step={step}: impostor serial leaked into wifi_secrets.json"
        );
        assert_ne!(
            norm_bssid(sec.identity.bssid.as_deref()).as_deref(),
            Some("02000007000a"),
            "seq={seq} step={step}: impostor BSSID leaked into wifi_secrets.json"
        );
        // Zero `Confirmed` in persisted store without a real live connect + matching probe.
        if !ever_live_verified_keys.contains(&sec.device_key) {
            assert!(
                !sec.identity.confirmed,
                "seq={seq} step={step}: key {} became confirmed in secrets without live connect",
                sec.device_key
            );
        }
    }

    // Zero scan-only BSSID persistence on the unbound key prior to live matching connect.
    if !ever_live_verified_keys.contains(unbound_key) {
        let sel_u = disk_sel
            .entry_for(TransportKind::WifiDirect, unbound_key)
            .expect("unbound key must remain selected");
        let sec_u = sec_records
            .iter()
            .find(|r| r.device_key == unbound_key)
            .expect("unbound key must remain in secrets");
        assert_eq!(
            sel_u.identity.bssid, None,
            "seq={seq} step={step}: unbound key gained BSSID in selection without live connect"
        );
        assert_eq!(
            sec_u.identity.bssid, None,
            "seq={seq} step={step}: unbound key gained BSSID in secrets without live connect"
        );
    }

    // Zero `Confirmed` in runtime reported devices without live matching connect; and any
    // persisted unbound-BSSID device or name-only observation must stay unconfirmed & offline
    // unless verified in the CURRENT run.
    for dev in mgr.list_wifi_devices_from_permit() {
        let persisted_unbound = sec_records
            .iter()
            .find(|r| r.device_key == dev.device_key)
            .is_some_and(|r| r.identity.bssid.is_none());
        let reported_name_only = dev
            .wifi_direct
            .as_ref()
            .and_then(|w| w.bssid.as_deref())
            .is_none();
        if !ever_live_verified_keys.contains(&dev.device_key)
            || ((persisted_unbound || reported_name_only)
                && !current_run_verified_keys.contains(&dev.device_key))
        {
            assert_ne!(
                dev.identification_confidence,
                IdentificationConfidence::Confirmed,
                "seq={seq} step={step}: reported device {} is Confirmed without required live proof",
                dev.device_key
            );
        }
        if (persisted_unbound || reported_name_only)
            && !current_run_verified_keys.contains(&dev.device_key)
        {
            assert!(
                !dev.online,
                "seq={seq} step={step}: unbound/name-only device {} reported online without current-run live verify",
                dev.device_key
            );
        }
    }
}

#[tokio::test]
async fn r3c_sm_wifi_identity_consistency_property() {
    let srv_real_a = MockVc500wServer::start("SYNTH-SM-REAL1", "CZ-1004", false).await;
    let srv_fake_a = MockVc500wServer::start("SYNTH-SM-FAKE", "CZ-1004", false).await;
    let srv_lead = MockVc500wServer::start("SYNTH-SM-LEAD", "CZ-1004", false).await;
    let srv_trail = MockVc500wServer::start("SYNTH-SM-TRAIL", "CZ-1004", false).await;

    let ssid_base = "Brother VC-500W 7001";
    let ssid_lead = " Brother VC-500W 7001";
    let ssid_trail = "Brother VC-500W 7001 ";

    let key_base = build_wifi_direct_device_key(None, ssid_base).unwrap();
    let key_lead = build_wifi_direct_device_key(None, ssid_lead).unwrap();
    let key_trail = build_wifi_direct_device_key(None, ssid_trail).unwrap();
    assert_eq!(
        HashSet::from([key_base.clone(), key_lead.clone(), key_trail.clone()]).len(),
        3,
        "three outer-space SSIDs must yield three distinct keys"
    );

    let key_bound =
        build_wifi_direct_device_key(Some("02:00:00:07:00:0C"), "Brother VC-500W 7002").unwrap();
    let ssid_bound = "Brother VC-500W 7002";

    let mut rng = Rng(ID_SM_SEED);
    let mut total_steps = 0usize;
    let mut live_confirmations = 0usize;

    for seq in 0..ID_SM_SEQUENCES {
        let dir = std::env::temp_dir().join(format!("lp-r3c-sm-id-{seq}-{}", uuid::Uuid::new_v4()));
        let sel_store = SelectedDevicesStore::open(&dir).unwrap();
        let sec_store = WifiSecretStore::open(&dir).unwrap();

        // Seed 4 selected devices (all starting unconfirmed Candidate; key_base/lead/trail unbound):
        // - key_base: unbound SSID, recorded serial SYNTH-SM-REAL1
        // - key_lead: leading-space SSID, unbound, recorded serial SYNTH-SM-LEAD
        // - key_trail: trailing-space SSID, unbound, recorded serial SYNTH-SM-TRAIL
        // - key_bound: BSSID-bound, recorded serial SYNTH-SM-REAL1 (may face impostor printer!)
        let entries = vec![
            SelectedDeviceEntry {
                transport: TransportKind::WifiDirect,
                device_key: key_base.clone(),
                model: Some("VC-500W".into()),
                label: Some(ssid_base.into()),
                identity: SelectedDeviceIdentity {
                    adapter: Some("brother_vc500w".into()),
                    model: Some("VC-500W".into()),
                    serial: Some("SYNTH-SM-REAL1".into()),
                    ssid: Some(ssid_base.into()),
                    bssid: None,
                    ..Default::default()
                },
            },
            SelectedDeviceEntry {
                transport: TransportKind::WifiDirect,
                device_key: key_lead.clone(),
                model: Some("VC-500W".into()),
                label: Some(ssid_lead.into()),
                identity: SelectedDeviceIdentity {
                    adapter: Some("brother_vc500w".into()),
                    model: Some("VC-500W".into()),
                    serial: Some("SYNTH-SM-LEAD".into()),
                    ssid: Some(ssid_lead.into()),
                    bssid: None,
                    ..Default::default()
                },
            },
            SelectedDeviceEntry {
                transport: TransportKind::WifiDirect,
                device_key: key_trail.clone(),
                model: Some("VC-500W".into()),
                label: Some(ssid_trail.into()),
                identity: SelectedDeviceIdentity {
                    adapter: Some("brother_vc500w".into()),
                    model: Some("VC-500W".into()),
                    serial: Some("SYNTH-SM-TRAIL".into()),
                    ssid: Some(ssid_trail.into()),
                    bssid: None,
                    ..Default::default()
                },
            },
            SelectedDeviceEntry {
                transport: TransportKind::WifiDirect,
                device_key: key_bound.clone(),
                model: Some("VC-500W".into()),
                label: Some(ssid_bound.into()),
                identity: SelectedDeviceIdentity {
                    adapter: Some("brother_vc500w".into()),
                    model: Some("VC-500W".into()),
                    serial: Some("SYNTH-SM-REAL1".into()),
                    ssid: Some(ssid_bound.into()),
                    bssid: Some("02000007000c".into()),
                    ..Default::default()
                },
            },
        ];
        let staged = vec![
            StagedWifiSecretUpdate::UpsertIdentity {
                device_key: key_base.clone(),
                ssid: ssid_base.into(),
                identity: WifiDeviceIdentity {
                    adapter: Some("brother_vc500w".into()),
                    model: Some("VC-500W".into()),
                    serial: Some("SYNTH-SM-REAL1".into()),
                    bssid: None,
                    security: Some(WifiSecurityKind::Open),
                    confirmed: false,
                    custom_ssid: false,
                },
            },
            StagedWifiSecretUpdate::UpsertIdentity {
                device_key: key_lead.clone(),
                ssid: ssid_lead.into(),
                identity: WifiDeviceIdentity {
                    adapter: Some("brother_vc500w".into()),
                    model: Some("VC-500W".into()),
                    serial: Some("SYNTH-SM-LEAD".into()),
                    bssid: None,
                    security: Some(WifiSecurityKind::Open),
                    confirmed: false,
                    custom_ssid: false,
                },
            },
            StagedWifiSecretUpdate::UpsertIdentity {
                device_key: key_trail.clone(),
                ssid: ssid_trail.into(),
                identity: WifiDeviceIdentity {
                    adapter: Some("brother_vc500w".into()),
                    model: Some("VC-500W".into()),
                    serial: Some("SYNTH-SM-TRAIL".into()),
                    bssid: None,
                    security: Some(WifiSecurityKind::Open),
                    confirmed: false,
                    custom_ssid: false,
                },
            },
            StagedWifiSecretUpdate::UpsertIdentity {
                device_key: key_bound.clone(),
                ssid: ssid_bound.into(),
                identity: WifiDeviceIdentity {
                    adapter: Some("brother_vc500w".into()),
                    model: Some("VC-500W".into()),
                    serial: Some("SYNTH-SM-REAL1".into()),
                    bssid: Some("02:00:00:07:00:0C".into()),
                    security: Some(WifiSecurityKind::Open),
                    confirmed: false,
                    custom_ssid: false,
                },
            },
        ];
        crate::state_commit::commit_setup_state(
            &dir,
            &sel_store,
            Some(entries),
            crate::cli::setup::ExplicitCancellationBatch::empty(),
            &sec_store,
            &staged,
        )
        .unwrap();

        let (mock_wifi, hint) = MockWifiDirectBackend::with_wired_uplink_and_secondary(1);
        let mut mgr = build_mgr(&dir, mock_wifi.clone(), hint.clone());
        let mut ever_live_verified_keys: HashSet<String> = HashSet::new();
        let mut current_run_verified_keys: HashSet<String> = HashSet::new();

        let make_ap_impostor_base = || {
            let mut ap = MockWifiAp::custom(1, ssid_base, WifiSecurityKind::Open, None)
                .with_loopback_endpoints(Some(srv_fake_a.tcp_port), None, None);
            ap.bssid = Some("02:00:00:07:00:0A".into());
            ap
        };
        let make_ap_genuine_base = || {
            let mut ap = MockWifiAp::custom(2, ssid_base, WifiSecurityKind::Open, None)
                .with_loopback_endpoints(Some(srv_real_a.tcp_port), None, None);
            ap.bssid = Some("02:00:00:07:00:0B".into());
            ap
        };
        let make_ap_lead = |genuine: bool| {
            let port = if genuine {
                srv_lead.tcp_port
            } else {
                srv_fake_a.tcp_port
            };
            let mut ap = MockWifiAp::custom(3, ssid_lead, WifiSecurityKind::Open, None)
                .with_loopback_endpoints(Some(port), None, None);
            ap.bssid = Some(if genuine {
                "02:00:00:07:00:1B".into()
            } else {
                "02:00:00:07:00:0A".into()
            });
            ap
        };
        let make_ap_trail = |genuine: bool| {
            let port = if genuine {
                srv_trail.tcp_port
            } else {
                srv_fake_a.tcp_port
            };
            let mut ap = MockWifiAp::custom(4, ssid_trail, WifiSecurityKind::Open, None)
                .with_loopback_endpoints(Some(port), None, None);
            ap.bssid = Some(if genuine {
                "02:00:00:07:00:2B".into()
            } else {
                "02:00:00:07:00:0A".into()
            });
            ap
        };
        let make_ap_bound = |genuine: bool, require_pw: bool| {
            let port = if genuine {
                srv_real_a.tcp_port
            } else {
                srv_fake_a.tcp_port
            };
            let mut ap = MockWifiAp::custom(
                5,
                ssid_bound,
                if require_pw {
                    WifiSecurityKind::Wpa2Psk
                } else {
                    WifiSecurityKind::Open
                },
                require_pw.then_some("synthetic-pw-7002"),
            )
            .with_loopback_endpoints(Some(port), None, None);
            ap.bssid = Some("02:00:00:07:00:0C".into());
            ap
        };

        let all_keys = [&key_base, &key_lead, &key_trail, &key_bound];
        let all_ssids = [ssid_base, ssid_lead, ssid_trail, ssid_bound];

        for step in 0..ID_SM_STEPS_PER_SEQ {
            total_steps += 1;
            match rng.next_usize(8) {
                0 => {
                    // Mutate airwaves for same-SSID multi-APs (impostor only / genuine only / both / none)
                    mock_wifi.remove_ap(ssid_base);
                    match rng.next_usize(4) {
                        0 => mock_wifi.add_ap(make_ap_impostor_base()),
                        1 => mock_wifi.add_ap(make_ap_genuine_base()),
                        2 => {
                            mock_wifi.add_ap(make_ap_impostor_base());
                            mock_wifi.add_ap(make_ap_genuine_base());
                        }
                        _ => {}
                    }
                    mock_wifi.remove_ap(ssid_lead);
                    if rng.next_usize(2) == 0 {
                        mock_wifi.add_ap(make_ap_lead(rng.next_usize(2) == 0));
                    }
                    mock_wifi.remove_ap(ssid_trail);
                    if rng.next_usize(2) == 0 {
                        mock_wifi.add_ap(make_ap_trail(rng.next_usize(2) == 0));
                    }
                    mock_wifi.remove_ap(ssid_bound);
                    mock_wifi.add_ap(make_ap_bound(
                        rng.next_usize(2) == 0,
                        rng.next_usize(3) == 0,
                    ));
                }
                1 => {
                    // Scan only (must NEVER persist BSSID or mark Confirmed without live connect!)
                    let before_connects: usize = all_ssids
                        .iter()
                        .map(|s| mock_wifi.connect_attempts_for_ssid(s))
                        .sum();
                    let _ = mgr
                        .wifi_scan(&WifiScanRequest {
                            include_unrecognized: false,
                        })
                        .await;
                    let after_connects: usize = all_ssids
                        .iter()
                        .map(|s| mock_wifi.connect_attempts_for_ssid(s))
                        .sum();
                    assert_eq!(before_connects, after_connects, "scan must never connect");
                }
                2 => {
                    // Background auto-verify
                    let idx = rng.next_usize(all_keys.len());
                    let k = all_keys[idx];
                    let before = mock_wifi.connect_attempts_for_ssid(all_ssids[idx]);
                    let outcome = mgr.auto_verify_selected_wifi_candidate(k).await;
                    let after = mock_wifi.connect_attempts_for_ssid(all_ssids[idx]);
                    if let AutoVerifyOutcome::Confirmed(_) = outcome {
                        assert!(
                            after > before,
                            "seq={seq} step={step}: Confirmed returned without a live connect!"
                        );
                        ever_live_verified_keys.insert(k.clone());
                        current_run_verified_keys.insert(k.clone());
                        live_confirmations += 1;
                    }
                }
                3 => {
                    // wifi.set_credential(verify=true) with right or wrong password
                    let idx = rng.next_usize(all_keys.len());
                    let k = all_keys[idx];
                    let s = all_ssids[idx];
                    let pw = if rng.next_usize(2) == 0 {
                        "synthetic-pw-7002"
                    } else {
                        "wrong-synth-pw-99"
                    };
                    let before = mock_wifi.connect_attempts_for_ssid(s);
                    let res = mgr
                        .wifi_set_credential(&WifiSetCredentialRequest {
                            device_key: k.clone(),
                            ssid: s.into(),
                            password: SecretPassphrase::new(pw),
                            adapter: None,
                            model: None,
                            verify: true,
                        })
                        .await;
                    let after = mock_wifi.connect_attempts_for_ssid(s);
                    if res.ok {
                        assert!(after > before, "verify=true ok must have connected live");
                        ever_live_verified_keys.insert(k.clone());
                        current_run_verified_keys.insert(k.clone());
                        live_confirmations += 1;
                    }
                }
                4 => {
                    // wifi.set_credential(verify=false) with valid or conflicting model
                    let idx = rng.next_usize(all_keys.len());
                    let k = all_keys[idx];
                    let s = all_ssids[idx];
                    let conflict = rng.next_usize(2) == 0;
                    let res = mgr
                        .wifi_set_credential(&WifiSetCredentialRequest {
                            device_key: k.clone(),
                            ssid: s.into(),
                            password: SecretPassphrase::new("synthetic-pw-7002"),
                            adapter: conflict.then(|| "brother_ql".into()),
                            model: conflict.then(|| "QL-810W".into()),
                            verify: false,
                        })
                        .await;
                    if conflict {
                        assert!(
                            !res.ok,
                            "seq={seq} step={step}: conflicting model in verify=false must fail"
                        );
                    }
                }
                5 => {
                    // Live device.probe
                    let idx = rng.next_usize(all_keys.len());
                    let k = all_keys[idx];
                    let s = all_ssids[idx];
                    let before = mock_wifi.connect_attempts_for_ssid(s);
                    let res = mgr.probe(&probe_req(k, false)).await;
                    let after = mock_wifi.connect_attempts_for_ssid(s);
                    if res.ok && after > before {
                        ever_live_verified_keys.insert(k.clone());
                        current_run_verified_keys.insert(k.clone());
                        live_confirmations += 1;
                    }
                }
                6 => {
                    // Simulate daemon restart from disk (checks persistence consistency!)
                    mgr = build_mgr(&dir, mock_wifi.clone(), hint.clone());
                    current_run_verified_keys.clear();
                    let _ = mgr.wifi_pool().assess_host().await;
                }
                _ => {
                    // Verify outer-space SSIDs still preserve raw spaces via verify_wifi_device_without_saving
                    let idx = rng.next_usize(3);
                    let raw_ssid = all_ssids[idx];
                    if let Ok(verified) = mgr
                        .verify_wifi_device_without_saving(raw_ssid, Some("VC-500W"), None)
                        .await
                    {
                        assert_eq!(
                            verified
                                .reported
                                .wifi_direct
                                .as_ref()
                                .map(|w| w.ssid.as_str()),
                            Some(raw_ssid),
                            "raw outer-space SSID must survive verify_wifi_device_without_saving"
                        );
                    }
                }
            }

            assert_identity_invariants(
                seq,
                step,
                &dir,
                &mgr,
                &key_base,
                &ever_live_verified_keys,
                &current_run_verified_keys,
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    assert_eq!(total_steps, ID_SM_SEQUENCES * ID_SM_STEPS_PER_SEQ);
    assert!(
        live_confirmations > 20,
        "expected meaningful live confirmation coverage, got {live_confirmations}"
    );
}
