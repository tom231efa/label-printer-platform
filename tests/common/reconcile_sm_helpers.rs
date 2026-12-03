//! Independent in-memory model, deterministic PRNG, and test fixtures for
//! `tests/agent_platform_r3_reconcile_sm.rs`.
//!
//! IMPORTANT: This model NEVER reads expected channels, serials, or cancellation state back from
//! SQLite or the SUT. All expected state is computed exclusively from the sequence of inputs fed
//! into the SUT.

use crate::harness::AgentTestServer;
use label_printer_platform::{
    agent::{channels::ChannelKey, hub::OutboundFrame},
    model::{Job, Printer, digest_hex, now},
    models, print_profiles,
    print_settings::{NativeJob, PrintSettings},
};
use lp_agent_proto::{
    AgentSelectionSnapshot, AgentSelectionState, IdentificationConfidence, MessageBody,
    ReportedDevice, SelectedDeviceRef, TransportKind,
};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use tokio::sync::mpsc;

pub const USB_DUAL_KEY: &str = "04f9-20af-sn-DUAL01";
pub const BT_DUAL_KEY: &str = "020000D0A101";
pub const USB_SOLO_KEY: &str = "04f9-2086-path-1-3";
pub const USB_MAN_KEY: &str = "04f9-20af-path-1-4";
pub const BT_MAN_KEY: &str = "020000B0B102";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoloHardware {
    Original,
    SwappedSerial,
    MissingSerial,
    SwappedModel,
    MissingAdapter,
}

pub struct SplitMix64(pub u64);

impl SplitMix64 {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn usize(&mut self, bound: usize) -> usize {
        (self.next_u64() as usize) % bound
    }

    pub fn bool(&mut self) -> bool {
        (self.next_u64() & 1) == 1
    }
}

pub fn make_dev(
    transport: TransportKind,
    key: &str,
    pid: Option<u16>,
    adapter: Option<&str>,
    model: Option<&str>,
    serial: Option<&str>,
    online: bool,
) -> ReportedDevice {
    let is_usb = transport == TransportKind::Usb;
    let port_path = if is_usb {
        "1-1".to_owned()
    } else if key.len() == 12 {
        format!(
            "{}:{}:{}:{}:{}:{}",
            &key[0..2],
            &key[2..4],
            &key[4..6],
            &key[6..8],
            &key[8..10],
            &key[10..12]
        )
    } else {
        key.to_owned()
    };
    ReportedDevice {
        device_key: key.into(),
        transport,
        online,
        vid: is_usb.then_some(0x04f9),
        pid,
        ieee1284_mfg: is_usb.then(|| "Brother".into()),
        ieee1284_mdl: is_usb.then(|| model.unwrap_or("PT-P950NW").into()),
        serial: serial.map(str::to_owned),
        port_path: Some(port_path),
        location_warning: None,
        manufacturer: Some("Brother".into()),
        model: model.map(str::to_owned),
        adapter: adapter.map(str::to_owned),
        protocol_family: Some("pt_p700".into()),
        editor_lite: false,
        identification_confidence: IdentificationConfidence::Confirmed,
        adapter_id: (!is_usb).then(|| "hci0".into()),
        wifi_direct: None,
    }
}

pub fn all_channel_specs() -> [ChannelKey; 5] {
    [
        ChannelKey::new(TransportKind::Usb, USB_DUAL_KEY),
        ChannelKey::new(TransportKind::BtClassic, BT_DUAL_KEY),
        ChannelKey::new(TransportKind::Usb, USB_SOLO_KEY),
        ChannelKey::new(TransportKind::Usb, USB_MAN_KEY),
        ChannelKey::new(TransportKind::BtClassic, BT_MAN_KEY),
    ]
}

pub fn device_for_channel(ck: &ChannelKey, online: bool, solo_hw: SoloHardware) -> ReportedDevice {
    use TransportKind::{BtClassic, Usb};
    let br = Some(models::ADAPTER_BROTHER_RASTER);
    match (ck.transport, ck.device_key.as_str()) {
        (Usb, USB_DUAL_KEY) => make_dev(
            Usb,
            USB_DUAL_KEY,
            Some(0x20af),
            br,
            Some("PT-P710BT"),
            Some("DUAL01"),
            online,
        ),
        (BtClassic, BT_DUAL_KEY) => make_dev(
            BtClassic,
            BT_DUAL_KEY,
            None,
            br,
            Some("PT-P710BT"),
            Some("DUAL01"),
            online,
        ),
        (Usb, USB_SOLO_KEY) => match solo_hw {
            SoloHardware::Original => make_dev(
                Usb,
                USB_SOLO_KEY,
                Some(0x2086),
                br,
                Some("PT-P950NW"),
                Some("SOLO01"),
                online,
            ),
            SoloHardware::SwappedSerial => make_dev(
                Usb,
                USB_SOLO_KEY,
                Some(0x2086),
                br,
                Some("PT-P950NW"),
                Some("SWAP99"),
                online,
            ),
            SoloHardware::MissingSerial => make_dev(
                Usb,
                USB_SOLO_KEY,
                Some(0x2086),
                br,
                Some("PT-P950NW"),
                None,
                online,
            ),
            SoloHardware::SwappedModel => make_dev(
                Usb,
                USB_SOLO_KEY,
                Some(0x2062),
                br,
                Some("PT-P750W"),
                Some("SOLO01"),
                online,
            ),
            SoloHardware::MissingAdapter => make_dev(
                Usb,
                USB_SOLO_KEY,
                Some(0x2086),
                None,
                Some("PT-P950NW"),
                Some("SOLO01"),
                online,
            ),
        },
        (Usb, USB_MAN_KEY) => make_dev(
            Usb,
            USB_MAN_KEY,
            Some(0x20af),
            br,
            Some("PT-P710BT"),
            None,
            online,
        ),
        (BtClassic, BT_MAN_KEY) => make_dev(
            BtClassic,
            BT_MAN_KEY,
            None,
            br,
            Some("PT-P710BT"),
            None,
            online,
        ),
        _ => unreachable!(),
    }
}

#[derive(Debug, Clone)]
pub struct ModelChannel {
    pub last_selected_ver: u64,
    pub cancel_ver: Option<u64>,
}

impl ModelChannel {
    pub fn is_cancelled(&self) -> bool {
        self.cancel_ver
            .is_some_and(|cv| cv >= self.last_selected_ver)
    }
}

#[derive(Debug, Clone)]
pub struct ModelPrinter {
    pub agent_id: String,
    pub primary_key: ChannelKey,
    pub bound_adapter: String,
    pub bound_model: String,
    pub bound_serial: Option<String>,
    pub channels: BTreeMap<ChannelKey, ModelChannel>,
    pub unresolved_jobs: BTreeSet<String>,
    pub had_preference: bool,
    pub manual_linked_bt: Option<ChannelKey>,
    pub alive: bool,
}

impl ModelPrinter {
    pub fn all_channels_cancelled(&self) -> bool {
        !self.channels.is_empty() && self.channels.values().all(ModelChannel::is_cancelled)
    }

    pub fn matches_reported_positively(&self, dev: &ReportedDevice) -> bool {
        if !dev.online {
            return false;
        }
        if dev.adapter.as_deref() != Some(self.bound_adapter.as_str()) {
            return false;
        }
        if dev.model.as_deref() != Some(self.bound_model.as_str()) {
            return false;
        }
        if let Some(ref expected_sn) = self.bound_serial {
            let ck = ChannelKey::from_reported(dev).canonical();
            let requires_sn = ck.transport == TransportKind::Usb || ck == self.primary_key;
            if requires_sn {
                let Some(actual) = dev.serial.as_deref() else {
                    return false;
                };
                if !actual.eq_ignore_ascii_case(expected_sn) {
                    return false;
                }
            }
        }
        true
    }
}

#[derive(Debug, Default)]
pub struct AgentModel {
    pub last_applied_version: u64,
    pub last_selected: BTreeSet<ChannelKey>,
    pub acked_ids: BTreeSet<String>,
    pub next_version: u64,
    pub live_devices: BTreeMap<ChannelKey, ReportedDevice>,
}

#[derive(Debug, Default)]
pub struct ReconcileModel {
    pub agents: BTreeMap<String, AgentModel>,
    pub printers: BTreeMap<String, ModelPrinter>,
}

impl ReconcileModel {
    pub fn agent_mut(&mut self, agent_id: &str) -> &mut AgentModel {
        self.agents.entry(agent_id.to_owned()).or_default()
    }

    /// Applies a single `ReportedDevice` (from `apply_inventory` or `apply_device_event`) to the
    /// independent model. Newly created printers are linked to their assigned UUID by matching the
    /// single newly appeared DB printer for `(agent_id, primary_key)` — NEVER reading channels or
    /// identity state from SQLite.
    pub fn apply_reported_device(
        &mut self,
        srv: &AgentTestServer,
        agent_id: &str,
        dev: &ReportedDevice,
        auto_merges: &mut usize,
    ) {
        let canon = ChannelKey::from_reported(dev).canonical();
        let last_sel_ver = {
            let a = self.agent_mut(agent_id);
            if a.last_selected.contains(&canon) {
                a.last_applied_version
            } else {
                0
            }
        };

        // 1. Existing alive printer with same primary endpoint or persisted channel.
        if let Some(pid) = self
            .printers
            .iter()
            .find(|(_, p)| p.alive && p.agent_id == agent_id && p.channels.contains_key(&canon))
            .map(|(id, _)| id.clone())
        {
            let p = self.printers.get_mut(&pid).unwrap();
            if p.matches_reported_positively(dev) {
                p.channels.entry(canon).or_insert(ModelChannel {
                    last_selected_ver: last_sel_ver,
                    cancel_ver: None,
                });
            }
            return;
        }

        // 2. Peer auto-merge (Dual USB + BT sharing serial "DUAL01", even when offline in inventory).
        if dev.adapter.as_deref() == Some(models::ADAPTER_BROTHER_RASTER)
            && dev.model.as_deref() == Some("PT-P710BT")
            && dev.serial.as_deref() == Some("DUAL01")
        {
            let peer_in_session = self.agents.get(agent_id).is_some_and(|a| {
                a.live_devices.iter().any(|(k, d)| {
                    k.transport != dev.transport
                        && d.model.as_deref() == Some("PT-P710BT")
                        && d.serial.as_deref() == Some("DUAL01")
                })
            });
            let peer_pid = self
                .printers
                .iter()
                .find(|(_, p)| {
                    p.alive
                        && p.agent_id == agent_id
                        && p.bound_serial.as_deref() == Some("DUAL01")
                        && p.bound_model == "PT-P710BT"
                        && (peer_in_session
                            || (dev.transport == TransportKind::BtClassic
                                && p.primary_key.transport == TransportKind::Usb))
                })
                .map(|(id, _)| id.clone());
            if let Some(pid) = peer_pid {
                let p = self.printers.get_mut(&pid).unwrap();
                let had_len = p.channels.len();
                p.channels.entry(canon).or_insert(ModelChannel {
                    last_selected_ver: last_sel_ver,
                    cancel_ver: None,
                });
                if had_len < 2 && p.channels.len() >= 2 {
                    *auto_merges += 1;
                }
                return;
            }
        }

        // 3. Otherwise, online confirmed device with valid (adapter, model) auto-registers!
        if !dev.online {
            return;
        }
        let (Some(adapter), Some(model)) = (dev.adapter.as_deref(), dev.model.as_deref()) else {
            return;
        };
        let ep_str = format!(
            "agent://{agent_id}/{}/{}",
            match dev.transport {
                TransportKind::Usb => "usb",
                TransportKind::BtClassic => "bt_classic",
                TransportKind::Ble => "ble",
                TransportKind::WifiDirect => "wifi_direct",
            },
            dev.device_key
        );
        let db_printers = srv.state.store.printers().unwrap();
        let created = db_printers
            .into_iter()
            .find(|p| p.config.endpoint == ep_str && !self.printers.contains_key(&p.id))
            .unwrap_or_else(|| {
                panic!(
                    "model predicted auto-registration of {ep_str} but no new DB printer appeared"
                )
            });
        let mut channels = BTreeMap::new();
        channels.insert(
            canon.clone(),
            ModelChannel {
                last_selected_ver: last_sel_ver,
                cancel_ver: None,
            },
        );
        self.printers.insert(
            created.id,
            ModelPrinter {
                agent_id: agent_id.to_owned(),
                primary_key: canon,
                bound_adapter: adapter.to_owned(),
                bound_model: model.to_owned(),
                bound_serial: dev.serial.clone(),
                channels,
                unresolved_jobs: BTreeSet::new(),
                had_preference: false,
                manual_linked_bt: None,
                alive: true,
            },
        );
    }

    /// Applies an `AgentSelectionSnapshot` to the independent model and returns the EXACT set of
    /// cancellation IDs expected to be acknowledged by the platform.
    pub fn apply_selection_snapshot(
        &mut self,
        agent_id: &str,
        snap: &AgentSelectionSnapshot,
    ) -> BTreeSet<String> {
        let mut expected_acks = BTreeSet::new();
        let v = snap.selection_version;
        let selected_keys: Option<BTreeSet<ChannelKey>> = match &snap.selection {
            AgentSelectionState::Unknown => None,
            AgentSelectionState::Empty => Some(BTreeSet::new()),
            AgentSelectionState::Known { selected_devices } => {
                let mut s = BTreeSet::new();
                for r in selected_devices {
                    let c = ChannelKey::new(r.transport, r.device_key.clone()).canonical();
                    if !c.device_key.is_empty() {
                        s.insert(c);
                    }
                }
                if s.is_empty() { None } else { Some(s) }
            }
        };
        let Some(selected) = selected_keys else {
            return expected_acks;
        };
        if v == 0 {
            return expected_acks;
        }
        let (prev_v, prev_acked, live_devices) = {
            let a = self.agent_mut(agent_id);
            (
                a.last_applied_version,
                a.acked_ids.clone(),
                a.live_devices.clone(),
            )
        };
        if v < prev_v {
            return expected_acks;
        }
        if v == prev_v {
            for c in &snap.pending_cancellations {
                let id = c.id.trim();
                if !id.is_empty() && prev_acked.contains(id) {
                    expected_acks.insert(id.to_owned());
                }
            }
            return expected_acks;
        }

        // Phase 1: selected channels advance `last_selected_ver` and clear prior cancellations.
        for p in self.printers.values_mut() {
            if !p.alive || p.agent_id != agent_id {
                continue;
            }
            let bound_adapter = p.bound_adapter.clone();
            let bound_model = p.bound_model.clone();
            let bound_serial = p.bound_serial.clone();
            for (canon, ch) in p.channels.iter_mut() {
                if !selected.contains(canon) {
                    continue;
                }
                let ref_conflict = match &snap.selection {
                    AgentSelectionState::Known { selected_devices } => selected_devices
                        .iter()
                        .find(|r| {
                            ChannelKey::new(r.transport, r.device_key.clone()).canonical() == *canon
                        })
                        .is_some_and(|r: &SelectedDeviceRef| {
                            r.adapter.as_deref().is_some_and(|a| a != bound_adapter)
                                || r.model.as_deref().is_some_and(|m| m != bound_model)
                                || match (&bound_serial, &r.serial) {
                                    (Some(a), Some(b)) => !a.eq_ignore_ascii_case(b),
                                    _ => false,
                                }
                        }),
                    _ => false,
                };
                let live_conflict = live_devices.get(canon).is_some_and(|d| {
                    d.adapter.as_deref().is_some_and(|a| a != bound_adapter)
                        || d.model.as_deref().is_some_and(|m| m != bound_model)
                        || match (&bound_serial, &d.serial) {
                            (Some(a), Some(b)) => !a.eq_ignore_ascii_case(b),
                            _ => false,
                        }
                });
                if !ref_conflict && !live_conflict {
                    ch.last_selected_ver = ch.last_selected_ver.max(v);
                    ch.cancel_ver = None;
                }
            }
        }

        // Phase 2: validate explicit cancellations.
        let mut seen_ids = BTreeSet::new();
        for c in &snap.pending_cancellations {
            let id = c.id.trim();
            let dk = c.device_key.trim();
            if id.is_empty() || dk.is_empty() || !seen_ids.insert(id.to_owned()) {
                continue;
            }
            if c.selection_version == 0 || c.selection_version > v {
                continue;
            }
            let canon = ChannelKey::new(c.transport, dk.to_owned()).canonical();
            if canon.device_key.is_empty() || selected.contains(&canon) {
                continue;
            }
            let mut matched_any_printer = false;
            let mut applied_any = false;
            for p in self.printers.values_mut() {
                if !p.alive || p.agent_id != agent_id {
                    continue;
                }
                if let Some(ch) = p.channels.get_mut(&canon) {
                    matched_any_printer = true;
                    if c.selection_version >= ch.last_selected_ver {
                        ch.cancel_ver = Some(c.selection_version);
                        applied_any = true;
                    }
                }
            }
            if applied_any
                || (!matched_any_printer
                    && prev_acked.contains(id)
                    && c.selection_version <= prev_v)
            {
                expected_acks.insert(id.to_owned());
            }
        }

        // Phase 3: immediate deletion when all persisted channels are cancelled and 0 unresolved jobs.
        for p in self.printers.values_mut() {
            if p.alive
                && p.agent_id == agent_id
                && p.all_channels_cancelled()
                && p.unresolved_jobs.is_empty()
            {
                p.alive = false;
            }
        }

        // Phase 4: advance agent version state.
        let a = self.agent_mut(agent_id);
        a.last_applied_version = v;
        a.last_selected = selected;
        a.acked_ids.extend(expected_acks.iter().cloned());
        expected_acks
    }
}

pub fn enqueue_native_job(srv: &AgentTestServer, printer: &Printer, seq: usize) -> Job {
    let mut printer = printer.clone();
    if printer.capabilities.get("model_code").is_none() {
        let cap = json!({
            "model_code": 0x70, "media_width_mm": 12, "media_type": 1,
            "error_1": 0, "error_2": 0, "state_type": 0, "phase_type": 0,
            "extended_error": 0, "country_code": 48, "battery_level": 4,
            "media_width_code": 12, "media_length_mm": 0, "mode": 0,
            "phase_number": 0, "notification_number": 0,
            "tape_color": 1, "text_color": 8, "raw_status_hex": "sm-synth"
        });
        let _ = srv.state.store.probe_result(
            &printer.id,
            &printer.config.target_fingerprint(),
            "ready",
            Some(cap),
            None,
        );
        printer = srv.state.store.printer(&printer.id).unwrap().unwrap();
    }
    let payload = format!("r4-sm-payload-{seq}").into_bytes();
    let job_id = format!("job-sm-{seq}-{}", uuid::Uuid::new_v4());
    let ts = now();
    let job = Job {
        id: job_id.clone(),
        printer_id: printer.id.clone(),
        name: format!("SM Job {seq}"),
        document_format: "application/vnd.lp-native".into(),
        copies: 1,
        status: "queued".into(),
        created_at: ts,
        updated_at: ts,
        remote_job_id: None,
        detail: None,
        payload_sha256: digest_hex(&payload),
        payload_bytes: payload.len(),
        target_fingerprint: printer.config.target_fingerprint(),
        native: Some(NativeJob {
            settings: PrintSettings::default(),
            source_pages: 1,
            output_pages: 1,
            codec_version: 1,
            media_signature: print_profiles::media_signature(&printer).unwrap(),
            assignment: None,
            batch: None,
            confirmed_pages: None,
            recovery: None,
            source_ref: None,
            tiled: false,
        }),
        recovery: None,
        priority: 0,
        queue_order: 0,
        batch_id: None,
    };
    srv.state
        .store
        .enqueue(job, &payload, &job_id, &printer.config.target_fingerprint())
        .unwrap()
        .unwrap()
        .0
}

pub fn drain_outbound(rx: &mut mpsc::UnboundedReceiver<OutboundFrame>) -> Vec<MessageBody> {
    let mut out = Vec::new();
    while let Ok(frame) = rx.try_recv() {
        if let OutboundFrame::Envelope(env) = frame {
            out.push(env.payload);
        }
    }
    out
}

pub fn transport_rank(t: TransportKind) -> u8 {
    match t {
        TransportKind::Usb => 0,
        TransportKind::BtClassic => 1,
        TransportKind::WifiDirect => 2,
        TransportKind::Ble => 3,
    }
}

pub fn build_snapshot_from_set(
    version: u64,
    selected: &BTreeSet<ChannelKey>,
    pending_cancellations: Vec<lp_agent_proto::SelectionCancellation>,
) -> AgentSelectionSnapshot {
    let selection = if selected.is_empty() {
        AgentSelectionState::Empty
    } else {
        AgentSelectionState::Known {
            selected_devices: selected
                .iter()
                .map(|ck| SelectedDeviceRef::new(ck.transport, ck.device_key.clone()))
                .collect(),
        }
    };
    AgentSelectionSnapshot {
        selection_version: version,
        selection,
        pending_cancellations,
    }
}

pub fn unknown_snapshot() -> AgentSelectionSnapshot {
    AgentSelectionSnapshot {
        selection_version: 0,
        selection: AgentSelectionState::Unknown,
        pending_cancellations: vec![],
    }
}

pub fn collect_acked_ids(frames: &[MessageBody], expected_ver: u64) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    for body in frames {
        if let MessageBody::PlatformCancellationAck(ack) = body {
            assert_eq!(
                ack.selection_version, expected_ver,
                "PlatformCancellationAck must echo exact snapshot selection_version"
            );
            ids.extend(ack.cancellation_ids.iter().cloned());
        }
    }
    ids
}

#[allow(clippy::too_many_arguments)]
pub async fn verify_step_invariants(
    srv: &AgentTestServer,
    model: &ReconcileModel,
    active_agent_id: &str,
    solo_canon: &ChannelKey,
    solo_hw: SoloHardware,
    out_rx: &mut mpsc::UnboundedReceiver<OutboundFrame>,
    sample: usize,
    step: usize,
    total_swaps_verified: &mut usize,
) {
    use label_printer_platform::agent::{
        channels::{channels_for_printer, resolve_channel},
        transport,
    };

    let db_all = srv.state.store.printers().unwrap();
    let db_by_id: BTreeMap<String, _> = db_all.into_iter().map(|p| (p.id.clone(), p)).collect();
    let expected_alive_count = model.printers.values().filter(|p| p.alive).count();
    assert_eq!(
        db_by_id.len(),
        expected_alive_count,
        "sample={sample} step={step}: DB printer count ({}) != independent model alive count ({expected_alive_count})",
        db_by_id.len()
    );

    for (pid, mp) in &model.printers {
        if !mp.alive {
            assert!(
                !db_by_id.contains_key(pid),
                "sample={sample} step={step}: model-deleted printer {pid} still exists in DB!"
            );
            continue;
        }
        let db_p = db_by_id.get(pid).unwrap_or_else(|| {
            panic!(
                "sample={sample} step={step}: alive model printer {pid} WRONGLY DELETED! channels={:?}, jobs={:?}",
                mp.channels, mp.unresolved_jobs
            )
        });
        if mp.had_preference {
            assert!(
                srv.state.store.print_preference(db_p).unwrap().is_some(),
                "sample={sample} step={step}: printer {pid} lost saved print_preference!"
            );
        }
        let actual_views = channels_for_printer(&srv.state, db_p);
        let actual_chs: BTreeSet<ChannelKey> = actual_views
            .iter()
            .map(|v| ChannelKey::new(v.transport, v.device_key.clone()).canonical())
            .collect();
        let expected_chs: BTreeSet<ChannelKey> = mp.channels.keys().cloned().collect();
        assert_eq!(
            actual_chs, expected_chs,
            "sample={sample} step={step}: persisted channels mismatch for {pid} (expected={expected_chs:?}, actual={actual_chs:?})"
        );

        if mp.agent_id == active_agent_id
            && mp.channels.contains_key(solo_canon)
            && solo_hw != SoloHardware::Original
            && model
                .agents
                .get(active_agent_id)
                .and_then(|a| a.live_devices.get(solo_canon))
                .is_some_and(|d| d.online)
        {
            assert!(
                actual_views.iter().all(|v| !v.online),
                "sample={sample} step={step}: Solo ({solo_hw:?}) MUST show online=false"
            );
            assert!(resolve_channel(&srv.state, db_p).is_err());
            let _ = drain_outbound(out_rx);
            assert!(transport::probe_printer(&srv.state, db_p).await.is_err());
            assert!(drain_outbound(out_rx).is_empty());
            *total_swaps_verified += 1;
        }
    }
}
