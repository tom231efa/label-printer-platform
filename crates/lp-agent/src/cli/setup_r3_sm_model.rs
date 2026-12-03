//! Independent in-memory model, deterministic PRNG, and mock harnesses for
//! `setup_r3_state_machine_tests.rs`.

use crate::{
    ble::mock::{MockBleBackend, MockBleDevice},
    bt::mock::{MockBtClassicBackend, MockBtDevice},
    cli::{setup::SetupContext, setup_io::SetupIo, setup_service::SetupServiceController},
    selection::{
        SELECTED_DEVICES_FILE, SelectedDeviceEntry, SelectedDevicesStore, canonical_selection_key,
    },
    service::private_acl,
    state::{StateStore, StoredCredentials},
    state_commit::{VerifiedWifiIdentityWrite, commit_verified_wifi_identity},
    usb::mock::{MockUsbBackend, MockUsbDevice},
    wifi::{
        secrets::{WifiDeviceIdentity, WifiSecretStore},
        unsupported::UnsupportedWifiDirectBackend,
    },
};
use anyhow::Result;
use lp_agent_proto::{AgentSelectionState, SecretPassphrase, TransportKind};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

pub(super) const U1_KEY: &str = "04f9-2086-path-1-1";
pub(super) const U2_KEY: &str = "04f9-2086-path-1-2";
pub(super) const SHARED_BT_BLE_KEY: &str = "020000112233";
pub(super) const WIFI_KEY: &str = "020000aa1122";
pub(super) const WIFI_SSID: &str = "DIRECT-brPT-P750W1234";

pub(super) struct SplitMix64(pub(super) u64);

impl SplitMix64 {
    pub(super) fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub(super) fn usize(&mut self, bound: usize) -> usize {
        (self.next_u64() as usize) % bound
    }

    pub(super) fn bool(&mut self) -> bool {
        (self.next_u64() & 1) == 1
    }
}

pub(super) struct ScriptIo {
    tty: bool,
    lines: VecDeque<Option<String>>,
}

impl ScriptIo {
    pub(super) fn non_tty() -> Self {
        Self {
            tty: false,
            lines: VecDeque::new(),
        }
    }

    pub(super) fn tty_with(inputs: Vec<Option<&str>>) -> Self {
        Self {
            tty: true,
            lines: inputs.into_iter().map(|o| o.map(str::to_owned)).collect(),
        }
    }
}

impl SetupIo for ScriptIo {
    fn is_tty(&self) -> bool {
        self.tty
    }
    fn write_line(&mut self, _line: &str) {}
    fn write_prompt(&mut self, _prompt: &str) {}
    fn read_line(&mut self) -> Result<Option<String>> {
        Ok(self.lines.pop_front().flatten())
    }
    fn read_secret(&mut self) -> Result<Option<String>> {
        Ok(self.lines.pop_front().flatten())
    }
}

pub(super) struct TrackingSvc {
    state_dir: PathBuf,
    pub(super) running: AtomicBool,
    pub(super) start_calls: AtomicUsize,
}

impl TrackingSvc {
    pub(super) fn new(state_dir: PathBuf, running: bool) -> Self {
        Self {
            state_dir,
            running: AtomicBool::new(running),
            start_calls: AtomicUsize::new(0),
        }
    }
}

impl SetupServiceController for TrackingSvc {
    fn ensure_privileged(&self) -> Result<()> {
        Ok(())
    }
    fn is_running(&self) -> Result<bool> {
        Ok(self.running.load(Ordering::Acquire))
    }
    fn stop_if_running(&self) -> Result<bool> {
        Ok(self.running.swap(false, Ordering::AcqRel))
    }
    fn start_existing(&self) -> Result<()> {
        self.running.store(true, Ordering::Release);
        self.start_calls.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }
    fn install_and_start(&self, _state_dir: &Path) -> Result<()> {
        self.start_existing()
    }
    fn resolve_running_service_state_dir(&self, _fallback: &Path) -> Result<PathBuf> {
        Ok(self.state_dir.clone())
    }
}

pub(super) fn canon_key(transport: TransportKind, key: &str) -> (TransportKind, String) {
    (transport, canonical_selection_key(transport, key))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ModelEntry {
    pub(super) serial: Option<String>,
}

/// 100% independent in-memory model of `selected_devices.json`.
#[derive(Debug, Default)]
pub(super) struct SetupModel {
    pub(super) known: bool,
    pub(super) entries: BTreeMap<(TransportKind, String), ModelEntry>,
    pub(super) pending_cancel_keys: BTreeSet<(TransportKind, String)>,
    pub(super) min_version: u64,
}

impl SetupModel {
    pub(super) fn reset_unknown(&mut self) {
        self.known = false;
        self.entries.clear();
        self.pending_cancel_keys.clear();
        self.min_version = 0;
    }

    pub(super) fn select_key(&mut self, k: (TransportKind, String), serial: Option<&str>) {
        self.known = true;
        self.entries.entry(k.clone()).or_insert(ModelEntry {
            serial: serial.map(str::to_owned),
        });
        self.pending_cancel_keys.remove(&k);
        self.min_version = self.min_version.max(1);
    }

    pub(super) fn deselect_key(&mut self, k: &(TransportKind, String)) {
        if self.entries.remove(k).is_some() {
            self.known = true;
            self.pending_cancel_keys.insert(k.clone());
            self.min_version = self.min_version.max(1);
        }
    }

    pub(super) fn assert_matches_store(&self, store: &SelectedDevicesStore, ctx: &str) {
        let snap = store.load_authoritative_snapshot();
        if !self.known {
            assert_eq!(
                snap.selection,
                AgentSelectionState::Unknown,
                "{ctx}: unknown model expects AgentSelectionState::Unknown"
            );
            assert_eq!(
                snap.selection_version, 0,
                "{ctx}: unknown model expects selection_version == 0"
            );
            assert!(
                snap.pending_cancellations.is_empty(),
                "{ctx}: unknown model expects 0 pending cancellations"
            );
            return;
        }
        assert!(
            snap.selection_version >= self.min_version.max(1),
            "{ctx}: version {} < floor {}",
            snap.selection_version,
            self.min_version
        );
        let actual_entries: BTreeMap<(TransportKind, String), SelectedDeviceEntry> = store
            .entries()
            .into_iter()
            .map(|e| (canon_key(e.transport, &e.device_key), e))
            .collect();
        let actual_keys: BTreeSet<_> = actual_entries.keys().cloned().collect();
        let expected_keys: BTreeSet<_> = self.entries.keys().cloned().collect();
        assert_eq!(
            actual_keys, expected_keys,
            "{ctx}: selected device set mismatch"
        );
        for (k, me) in &self.entries {
            if let Some(ref expected_sn) = me.serial {
                assert_eq!(
                    actual_entries[k].identity.serial.as_deref(),
                    Some(expected_sn.as_str()),
                    "{ctx}: saved serial mismatch for {k:?}"
                );
            }
        }
        assert_eq!(
            matches!(snap.selection, AgentSelectionState::Empty),
            self.entries.is_empty(),
            "{ctx}: protocol selection variant mismatch (actual={:?})",
            snap.selection
        );
        let actual_cancel_keys: BTreeSet<_> = snap
            .pending_cancellations
            .iter()
            .map(|c| {
                assert!(c.selection_version > 0 && c.selection_version <= snap.selection_version);
                canon_key(c.transport, &c.device_key)
            })
            .collect();
        assert_eq!(
            actual_cancel_keys, self.pending_cancel_keys,
            "{ctx}: cancellation set mismatch"
        );
    }
}

pub(super) fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lp-agent-sm-{tag}-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

pub(super) fn seed_creds(dir: &Path) {
    StateStore::new(dir)
        .save_credentials(&StoredCredentials {
            server_url: "http://127.0.0.1:18080".into(),
            agent_id: "agt-sm".into(),
            agent_token: "tok-sm".into(),
            ws_path: Some("/api/agent/ws".into()),
            ca_cert_path: None,
            allow_insecure_lan: true,
        })
        .unwrap();
}

pub(super) fn make_ctx(usb_u1: bool, u1_swapped: bool, usb_u2: bool, bt_b1: bool) -> SetupContext {
    let usb = Arc::new(MockUsbBackend::new());
    if usb_u1 {
        let mut dev =
            MockUsbDevice::brother_pt_p950nw(if u1_swapped { "SWAP-U1" } else { "ORIG-U1" });
        dev.summary.device_key = U1_KEY.into();
        usb.attach(dev);
    }
    if usb_u2 {
        let mut dev = MockUsbDevice::brother_pt_p950nw("ORIG-U2");
        dev.summary.device_key = U2_KEY.into();
        usb.attach(dev);
    }
    let bt = Arc::new(MockBtClassicBackend::new());
    if bt_b1 {
        let mut d = MockBtDevice::epson_lw_c410(1);
        d.summary.device_key = SHARED_BT_BLE_KEY.into();
        d.summary.address = "02:00:00:11:22:33".into();
        let _ = bt.attach(d);
    }
    SetupContext {
        usb,
        bt,
        ble: Arc::new(MockBleBackend::new()),
        wifi: Arc::new(UnsupportedWifiDirectBackend),
        wifi_uplink_hint: None,
    }
}

pub(super) fn make_shared_bt_ble_ctx() -> SetupContext {
    let bt = Arc::new(MockBtClassicBackend::new());
    let mut b = MockBtDevice::epson_lw_c410(1);
    b.summary.device_key = SHARED_BT_BLE_KEY.into();
    b.summary.address = "02:00:00:11:22:33".into();
    let _ = bt.attach(b);
    let ble = Arc::new(MockBleBackend::new());
    let mut g = MockBleDevice::brother_pt_p320bt(1);
    g.summary.device_key = SHARED_BT_BLE_KEY.into();
    g.summary.address = Some("02:00:00:11:22:33".into());
    let _ = ble.attach(g);
    SetupContext {
        usb: Arc::new(MockUsbBackend::new()),
        bt,
        ble,
        wifi: Arc::new(UnsupportedWifiDirectBackend),
        wifi_uplink_hint: None,
    }
}

pub(super) fn seed_wifi_selected_and_secret(
    dir: &Path,
    model: &mut SetupModel,
) -> (SelectedDevicesStore, WifiSecretStore) {
    let secrets = WifiSecretStore::open(dir).unwrap();
    let store = SelectedDevicesStore::open_or_empty(dir);
    let wifi_k = canon_key(TransportKind::WifiDirect, WIFI_KEY);
    if !model.entries.contains_key(&wifi_k) {
        let mut entries = store.entries();
        entries.push(SelectedDeviceEntry {
            transport: TransportKind::WifiDirect,
            device_key: WIFI_KEY.into(),
            model: Some("PT-P750W".into()),
            label: Some(WIFI_SSID.into()),
            identity: crate::selection::SelectedDeviceIdentity {
                serial: Some("WF-SN-01".into()),
                ssid: Some(WIFI_SSID.into()),
                bssid: Some("02:00:00:AA:11:22".into()),
                ..Default::default()
            },
        });
        let next_rev = store.load_authoritative_snapshot().selection_version + 1;
        let doc = crate::selection::SelectedDevicesFile {
            revision: next_rev,
            devices: entries,
            pending_cancellations: store.pending_cancellations(),
            ..Default::default()
        };
        private_acl::write_private_file_atomic(
            &dir.join(SELECTED_DEVICES_FILE),
            &serde_json::to_vec(&doc).unwrap(),
        )
        .unwrap();
        model.select_key(wifi_k, Some("WF-SN-01"));
    }
    let store = SelectedDevicesStore::open_or_empty(dir);
    commit_verified_wifi_identity(
        Some(&store),
        &secrets,
        VerifiedWifiIdentityWrite {
            device_key: WIFI_KEY,
            ssid: WIFI_SSID,
            passphrase: Some(SecretPassphrase::new("00000000")),
            identity: WifiDeviceIdentity {
                bssid: Some("02:00:00:AA:11:22".into()),
                model: Some("PT-P750W".into()),
                serial: Some("WF-SN-01".into()),
                ..Default::default()
            },
            update_secrets_only_if_present: false,
            require_serial_proof_for_new_bssid: false,
        },
    )
    .expect("compatible wifi identity commit must succeed");
    (SelectedDevicesStore::open_or_empty(dir), secrets)
}
