//! Independent-model randomized state-machine verification for platform reconciliation,
//! versioned atomic selection snapshots, dedicated identity/channel tables, immediate deferred
//! deletion on terminal jobs, and positive-evidence identity routing.
//!
//! Fixed seed: `0x5234_5245_434F_4E01` (`12` episodes x `40` steps = `480` total steps).
//!
//! Zero DB peeking: all expected printer existence, channel sets, cancellation states, and ACK
//! sets are computed exclusively by the independent in-memory `ReconcileModel`.

#[path = "common/agent_harness.rs"]
mod harness;
#[path = "common/reconcile_sm_helpers.rs"]
mod sm_helpers;

use harness::AgentTestServer;
use label_printer_platform::{
    agent::{
        channels::{ChannelKey, resolve_channel},
        hub::AgentHub,
    },
    model::now,
};
use lp_agent_proto::{
    AgentDeviceEvent, AgentInventory, AgentSelectionSnapshot, AgentSelectionState, DeviceEventKind,
    DeviceProbeRequest, MessageBody, ReportedDevice, SelectionCancellation, TransportKind,
};
use reqwest::{Method, StatusCode};
use serde_json::json;
use sm_helpers::{
    BT_DUAL_KEY, BT_MAN_KEY, ModelChannel, ReconcileModel, SoloHardware, SplitMix64, USB_DUAL_KEY,
    USB_MAN_KEY, USB_SOLO_KEY, all_channel_specs, build_snapshot_from_set, collect_acked_ids,
    device_for_channel, drain_outbound, enqueue_native_job, transport_rank, unknown_snapshot,
    verify_step_invariants,
};
use std::{collections::BTreeSet, time::Duration};
use tokio::sync::mpsc;

const SM_SEED: u64 = 0x5234_5245_434F_4E01;
const SM_SAMPLES: usize = 12;
const SM_STEPS_PER_SAMPLE: usize = 40;

#[tokio::test]
async fn r3_platform_reconcile_randomized_state_machine() {
    let mut rng = SplitMix64(SM_SEED);
    let mut total_steps = 0usize;
    let mut total_cancellations = 0usize;
    let mut total_channel_toggles = 0usize;
    let mut total_stale_snapshots = 0usize;
    let mut total_stale_cap_writebacks = 0usize;
    let mut total_swaps_verified = 0usize;
    let mut total_stale_route_rejects = 0usize;
    let mut total_deferred_deletions = 0usize;
    let mut total_manual_links = 0usize;
    let mut total_auto_merges = 0usize;

    for sample in 0..SM_SAMPLES {
        let srv = AgentTestServer::start(false).await;
        let (_, code) = srv.issue_pair_code().await;
        let primary_agent = srv.enroll(&code, &format!("sm-host-{sample}")).await;
        let mut active_agent_id = primary_agent.agent_id.clone();

        let (tx0, mut out_rx) = mpsc::unbounded_channel();
        let mut conn_id: Option<u64> =
            Some(srv.state.agents.register_session(&active_agent_id, tx0));
        let mut model = ReconcileModel::default();
        let mut solo_hw = SoloHardware::Original;
        let mut job_seq = 0usize;
        let mut cancel_seq = 0usize;

        for step in 0..SM_STEPS_PER_SAMPLE {
            total_steps += 1;

            // Keep solo hardware Original whenever no alive Solo printer exists on active agent.
            let solo_canon = ChannelKey::new(TransportKind::Usb, USB_SOLO_KEY).canonical();
            let solo_alive_on_active = model.printers.values().any(|p| {
                p.alive && p.agent_id == active_agent_id && p.channels.contains_key(&solo_canon)
            });
            if !solo_alive_on_active {
                solo_hw = SoloHardware::Original;
            }

            let action = rng.usize(11);
            match action {
                // 0: Disconnect & reconnect in real protocol order:
                //    register_session -> AgentSelectionSnapshot -> AgentInventory.
                0 => {
                    if let Some(cid) = conn_id.take() {
                        srv.state.agents.unregister_session(&active_agent_id, cid);
                    }
                    model.agent_mut(&active_agent_id).live_devices.clear();
                    let (tx, rx) = mpsc::unbounded_channel();
                    out_rx = rx;
                    let cid = srv.state.agents.register_session(&active_agent_id, tx);
                    conn_id = Some(cid);

                    // Replay current version (idempotent duplicate) or Unknown snapshot on reconnect.
                    let (cur_v, cur_sel) = {
                        let a = model.agent_mut(&active_agent_id);
                        (a.last_applied_version, a.last_selected.clone())
                    };
                    let snap = if cur_v > 0 && rng.bool() {
                        build_snapshot_from_set(cur_v, &cur_sel, vec![])
                    } else {
                        unknown_snapshot()
                    };
                    let _ = drain_outbound(&mut out_rx);
                    let expected_acks = model.apply_selection_snapshot(&active_agent_id, &snap);
                    AgentHub::apply_selection_snapshot(&srv.state, &active_agent_id, cid, snap);
                    let frames = drain_outbound(&mut out_rx);
                    assert_eq!(
                        collect_acked_ids(&frames, cur_v),
                        expected_acks,
                        "sample={sample} step={step}: reconnect snapshot ack mismatch"
                    );
                }

                // 1: Channel toggle (USB <-> BT on Dual) in ONE versioned atomic snapshot:
                //    select one channel + cancel the other in the same version `v`.
                //    Printer ID and saved print_preference MUST survive unchanged!
                1 => {
                    if let Some(cid) = conn_id {
                        let usb_dual =
                            ChannelKey::new(TransportKind::Usb, USB_DUAL_KEY).canonical();
                        let bt_dual =
                            ChannelKey::new(TransportKind::BtClassic, BT_DUAL_KEY).canonical();
                        let dual_pid = model
                            .printers
                            .iter()
                            .find(|(_, p)| {
                                p.alive
                                    && p.agent_id == active_agent_id
                                    && p.channels.contains_key(&usb_dual)
                                    && p.channels.contains_key(&bt_dual)
                            })
                            .map(|(id, _)| id.clone());
                        if let Some(pid) = dual_pid {
                            let (next_v, mut sel_set) = {
                                let a = model.agent_mut(&active_agent_id);
                                a.next_version = a.next_version.max(a.last_applied_version) + 1;
                                (a.next_version, a.last_selected.clone())
                            };
                            let (keep_ck, cancel_ck) = if rng.bool() {
                                (bt_dual.clone(), usb_dual.clone())
                            } else {
                                (usb_dual.clone(), bt_dual.clone())
                            };
                            sel_set.insert(keep_ck.clone());
                            sel_set.remove(&cancel_ck);
                            cancel_seq += 1;
                            let cid_str = format!("sm-toggle-{sample}-{step}-{cancel_seq}");
                            let snap = build_snapshot_from_set(
                                next_v,
                                &sel_set,
                                vec![SelectionCancellation {
                                    id: cid_str,
                                    transport: cancel_ck.transport,
                                    device_key: cancel_ck.device_key.clone(),
                                    selection_version: next_v,
                                    cancelled_at: now(),
                                }],
                            );
                            let _ = drain_outbound(&mut out_rx);
                            let expected_acks =
                                model.apply_selection_snapshot(&active_agent_id, &snap);
                            AgentHub::apply_selection_snapshot(
                                &srv.state,
                                &active_agent_id,
                                cid,
                                snap,
                            );
                            let frames = drain_outbound(&mut out_rx);
                            assert_eq!(
                                collect_acked_ids(&frames, next_v),
                                expected_acks,
                                "sample={sample} step={step}: channel toggle ack mismatch"
                            );
                            assert!(
                                model.printers[&pid].alive,
                                "sample={sample} step={step}: channel toggle must keep Dual alive"
                            );
                            total_channel_toggles += 1;
                            total_cancellations += 1;
                        }
                    }
                }

                // 2: Full AgentInventory update (online/offline subset of devices).
                2 => {
                    if let Some(cid) = conn_id {
                        let mut devs: Vec<ReportedDevice> = Vec::new();
                        for ck in &all_channel_specs() {
                            if rng.bool() {
                                let hw = if ck.canonical() == solo_canon && !solo_alive_on_active {
                                    SoloHardware::Original
                                } else {
                                    solo_hw
                                };
                                devs.push(device_for_channel(ck, rng.bool(), hw));
                            }
                        }
                        let mut sorted = devs.clone();
                        sorted.sort_by(|a, b| {
                            transport_rank(a.transport)
                                .cmp(&transport_rank(b.transport))
                                .then_with(|| a.device_key.cmp(&b.device_key))
                        });
                        AgentHub::apply_inventory(
                            &srv.state,
                            &active_agent_id,
                            cid,
                            AgentInventory {
                                devices: devs.clone(),
                            },
                        );
                        {
                            let a = model.agent_mut(&active_agent_id);
                            a.live_devices.clear();
                            for d in &devs {
                                a.live_devices
                                    .insert(ChannelKey::from_reported(d).canonical(), d.clone());
                            }
                        }
                        for d in &sorted {
                            model.apply_reported_device(
                                &srv,
                                &active_agent_id,
                                d,
                                &mut total_auto_merges,
                            );
                        }
                        // Check BT->USB primary endpoint migration & deferred deletion of offline
                        // all-cancelled printers during inventory.
                        let present: BTreeSet<ChannelKey> = devs
                            .iter()
                            .map(|d| ChannelKey::from_reported(d).canonical())
                            .collect();
                        let live_map = model.agent_mut(&active_agent_id).live_devices.clone();
                        for p in model.printers.values_mut() {
                            if !p.alive || p.agent_id != active_agent_id {
                                continue;
                            }
                            let any_online = p.channels.keys().any(|ck| {
                                live_map
                                    .get(ck)
                                    .is_some_and(|d| p.matches_reported_positively(d))
                            });
                            if any_online {
                                if matches!(
                                    p.primary_key.transport,
                                    TransportKind::BtClassic | TransportKind::Ble
                                ) && !present.contains(&p.primary_key)
                                    && let Some(usb_ck) = p
                                        .channels
                                        .keys()
                                        .find(|k| {
                                            k.transport == TransportKind::Usb
                                                && live_map.get(*k).is_some_and(|d| {
                                                    p.matches_reported_positively(d)
                                                })
                                        })
                                        .cloned()
                                {
                                    p.primary_key = usb_ck;
                                }
                            } else if p.all_channels_cancelled() && p.unresolved_jobs.is_empty() {
                                p.alive = false;
                            }
                        }
                        let _ = drain_outbound(&mut out_rx);
                    }
                }

                // 3: Late / stale snapshot (`v < last_applied_version`) OR malformed / `Unknown`
                //    snapshot containing cancellations for alive printers -> MUST BE TOTAL NO-OP!
                3 => {
                    if let Some(cid) = conn_id {
                        let cur_v = model.agent_mut(&active_agent_id).last_applied_version;
                        let alive_chs: Vec<ChannelKey> = model
                            .printers
                            .values()
                            .filter(|p| p.alive && p.agent_id == active_agent_id)
                            .flat_map(|p| p.channels.keys().cloned())
                            .collect();
                        let stale_cancels: Vec<SelectionCancellation> = alive_chs
                            .iter()
                            .take(2)
                            .enumerate()
                            .map(|(i, ck)| SelectionCancellation {
                                id: format!("sm-stale-{sample}-{step}-{i}"),
                                transport: ck.transport,
                                device_key: ck.device_key.clone(),
                                selection_version: cur_v.saturating_sub(1).max(1),
                                cancelled_at: now(),
                            })
                            .collect();
                        let snap = if cur_v > 1 && rng.bool() {
                            // Strictly older version `cur_v - 1` with Empty + cancellations!
                            AgentSelectionSnapshot {
                                selection_version: cur_v - 1,
                                selection: AgentSelectionState::Empty,
                                pending_cancellations: stale_cancels,
                            }
                        } else if rng.bool() {
                            // `selection_version == 0` -> fail closed NO-OP!
                            AgentSelectionSnapshot {
                                selection_version: 0,
                                selection: AgentSelectionState::Empty,
                                pending_cancellations: stale_cancels,
                            }
                        } else {
                            // `Unknown` with non-zero version & cancellations -> fail closed NO-OP!
                            AgentSelectionSnapshot {
                                selection_version: cur_v + 99,
                                selection: AgentSelectionState::Unknown,
                                pending_cancellations: stale_cancels,
                            }
                        };
                        let _ = drain_outbound(&mut out_rx);
                        let expected_acks = model.apply_selection_snapshot(&active_agent_id, &snap);
                        assert!(expected_acks.is_empty());
                        AgentHub::apply_selection_snapshot(&srv.state, &active_agent_id, cid, snap);
                        let frames = drain_outbound(&mut out_rx);
                        assert!(
                            frames
                                .iter()
                                .all(|b| !matches!(b, MessageBody::PlatformCancellationAck(_))),
                            "sample={sample} step={step}: stale/Unknown/v0 snapshot must emit ZERO acks: {frames:?}"
                        );
                        total_stale_snapshots += 1;
                    }
                }

                // 4: Valid versioned snapshot with explicit cancellations (biased toward cancelling
                //    ALL channels of a busy printer + mixing forged/unregistered/obsolete entries).
                4 => {
                    if let Some(cid) = conn_id {
                        let mut busy_printers: Vec<_> = model
                            .printers
                            .values()
                            .filter(|p| {
                                p.alive
                                    && p.agent_id == active_agent_id
                                    && !p.unresolved_jobs.is_empty()
                                    && !p.all_channels_cancelled()
                            })
                            .collect();
                        busy_printers.sort_by(|a, b| a.primary_key.cmp(&b.primary_key));
                        let busy_channels: Vec<ChannelKey> = busy_printers
                            .first()
                            .map(|p| p.channels.keys().cloned().collect())
                            .unwrap_or_default();
                        let targets: Vec<ChannelKey> = if !busy_channels.is_empty() {
                            busy_channels
                        } else {
                            let specs = all_channel_specs();
                            vec![specs[rng.usize(specs.len())].canonical()]
                        };
                        let (next_v, mut sel_set) = {
                            let a = model.agent_mut(&active_agent_id);
                            a.next_version = a.next_version.max(a.last_applied_version) + 1;
                            (a.next_version, a.last_selected.clone())
                        };
                        let mut records = Vec::new();
                        for ck in &targets {
                            sel_set.remove(ck);
                            cancel_seq += 1;
                            records.push(SelectionCancellation {
                                id: format!("sm-cancel-{sample}-{step}-{cancel_seq}"),
                                transport: ck.transport,
                                device_key: ck.device_key.clone(),
                                selection_version: next_v,
                                cancelled_at: now(),
                            });
                        }
                        // Mix in forged unregistered + future-version cancellations that MUST NOT be acked!
                        records.push(SelectionCancellation {
                            id: format!("sm-forged-unreg-{sample}-{step}"),
                            transport: TransportKind::Usb,
                            device_key: "04f9-2086-sn-NEVEREXISTED".into(),
                            selection_version: next_v,
                            cancelled_at: now(),
                        });
                        records.push(SelectionCancellation {
                            id: format!("sm-forged-future-{sample}-{step}"),
                            transport: TransportKind::Usb,
                            device_key: USB_DUAL_KEY.into(),
                            selection_version: next_v + 10,
                            cancelled_at: now(),
                        });
                        let snap = build_snapshot_from_set(next_v, &sel_set, records);
                        let _ = drain_outbound(&mut out_rx);
                        let expected_acks = model.apply_selection_snapshot(&active_agent_id, &snap);
                        AgentHub::apply_selection_snapshot(&srv.state, &active_agent_id, cid, snap);
                        let frames = drain_outbound(&mut out_rx);
                        let actual_acks = collect_acked_ids(&frames, next_v);
                        assert_eq!(
                            actual_acks, expected_acks,
                            "sample={sample} step={step}: snapshot ACK set mismatch (expected={expected_acks:?}, actual={actual_acks:?})"
                        );
                        total_cancellations += targets.len();
                    }
                }

                // 5: Manual channel link or unlink for USB_MAN + BT_MAN.
                5 => {
                    let usb_man_ck = ChannelKey::new(TransportKind::Usb, USB_MAN_KEY).canonical();
                    let bt_man_ck =
                        ChannelKey::new(TransportKind::BtClassic, BT_MAN_KEY).canonical();
                    let linked_usb_id = model
                        .printers
                        .iter()
                        .find(|(_, p)| {
                            p.alive && p.agent_id == active_agent_id && p.manual_linked_bt.is_some()
                        })
                        .map(|(id, _)| id.clone());
                    if let Some(usb_pid) = linked_usb_id {
                        let p_model = &model.printers[&usb_pid];
                        let usb_cancelled = p_model
                            .channels
                            .get(&usb_man_ck)
                            .is_some_and(ModelChannel::is_cancelled);
                        if p_model.unresolved_jobs.is_empty() && !usb_cancelled {
                            let (code, body) = srv
                                .admin(
                                    Method::DELETE,
                                    format!("/api/printers/{usb_pid}/channel-link"),
                                    None,
                                )
                                .await;
                            if code == StatusCode::OK {
                                if let Some(u) = model.printers.get_mut(&usb_pid) {
                                    u.channels.remove(&bt_man_ck);
                                    u.manual_linked_bt = None;
                                }
                                if let Some(bt_dev) = model
                                    .agent_mut(&active_agent_id)
                                    .live_devices
                                    .get(&bt_man_ck)
                                    .cloned()
                                    && bt_dev.online
                                {
                                    model.apply_reported_device(
                                        &srv,
                                        &active_agent_id,
                                        &bt_dev,
                                        &mut total_auto_merges,
                                    );
                                }
                            } else {
                                assert_eq!(
                                    body["error_category"], "device_busy",
                                    "sample={sample} step={step}: unexpected unlink error ({code}): {body}"
                                );
                            }
                        }
                    } else {
                        let usb_id = model
                            .printers
                            .iter()
                            .find(|(_, p)| {
                                p.alive
                                    && p.agent_id == active_agent_id
                                    && p.primary_key == usb_man_ck
                                    && p.channels.len() == 1
                                    && p.unresolved_jobs.is_empty()
                            })
                            .map(|(id, _)| id.clone());
                        let bt_id = model
                            .printers
                            .iter()
                            .find(|(_, p)| {
                                p.alive
                                    && p.agent_id == active_agent_id
                                    && p.primary_key == bt_man_ck
                                    && p.channels.len() == 1
                                    && p.unresolved_jobs.is_empty()
                            })
                            .map(|(id, _)| id.clone());
                        if let (Some(u_id), Some(b_id)) = (usb_id, bt_id) {
                            let (code, body) = srv
                                .admin(
                                    Method::POST,
                                    format!("/api/printers/{u_id}/channel-link"),
                                    Some(json!({ "target_printer_id": b_id })),
                                )
                                .await;
                            if code == StatusCode::OK {
                                let bt_copy = model.printers[&b_id].clone();
                                model.printers.get_mut(&b_id).unwrap().alive = false;
                                let u = model.printers.get_mut(&u_id).unwrap();
                                if let Some(bt_ch) = bt_copy.channels.get(&bt_man_ck) {
                                    u.channels.insert(bt_man_ck.clone(), bt_ch.clone());
                                }
                                u.unresolved_jobs.extend(bt_copy.unresolved_jobs);
                                u.had_preference |= bt_copy.had_preference;
                                u.manual_linked_bt = Some(bt_man_ck);
                                total_manual_links += 1;
                            } else {
                                assert_eq!(
                                    body["error_category"], "device_busy",
                                    "sample={sample} step={step}: unexpected link error ({code}): {body}"
                                );
                            }
                        }
                    }
                }

                // 6: Enqueue native job on an alive printer (deterministic sort by primary_key).
                6 => {
                    let mut alive_ids: Vec<(ChannelKey, String)> = model
                        .printers
                        .iter()
                        .filter(|(_, p)| p.alive)
                        .map(|(id, p)| (p.primary_key.clone(), id.clone()))
                        .collect();
                    alive_ids.sort();
                    if !alive_ids.is_empty() {
                        let (_, pid) = &alive_ids[rng.usize(alive_ids.len())];
                        let db_p = srv.state.store.printer(pid).unwrap().unwrap();
                        job_seq += 1;
                        let job = enqueue_native_job(&srv, &db_p, job_seq);
                        model
                            .printers
                            .get_mut(pid)
                            .unwrap()
                            .unresolved_jobs
                            .insert(job.id);
                    }
                }

                // 7: Transition one unresolved job to terminal -> immediate deferred deletion!
                7 => {
                    let mut cancelled_cands: Vec<(ChannelKey, String, String)> = Vec::new();
                    let mut other_cands: Vec<(ChannelKey, String, String)> = Vec::new();
                    for (pid, p) in &model.printers {
                        if !p.alive || p.unresolved_jobs.is_empty() {
                            continue;
                        }
                        let dst = if p.all_channels_cancelled() {
                            &mut cancelled_cands
                        } else {
                            &mut other_cands
                        };
                        for jid in &p.unresolved_jobs {
                            dst.push((p.primary_key.clone(), pid.clone(), jid.clone()));
                        }
                    }
                    cancelled_cands.sort();
                    other_cands.sort();
                    let candidates = if !cancelled_cands.is_empty() {
                        cancelled_cands
                    } else {
                        other_cands
                    };
                    if !candidates.is_empty() {
                        let (_, pid, jid) = &candidates[rng.usize(candidates.len())];
                        let terminal = match rng.usize(3) {
                            0 => "completed",
                            1 => "failed",
                            _ => "canceled",
                        };
                        let res = srv
                            .state
                            .store
                            .transition(
                                jid,
                                &["queued", "sending", "waiting"],
                                terminal,
                                None,
                                "sm-terminal",
                                "job.sm_terminal",
                            )
                            .unwrap();
                        assert!(res.is_some());
                        let p = model.printers.get_mut(pid).unwrap();
                        p.unresolved_jobs.remove(jid);
                        if terminal == "completed" {
                            p.had_preference = true;
                        }
                        if p.all_channels_cancelled() && p.unresolved_jobs.is_empty() {
                            p.alive = false;
                            total_deferred_deletions += 1;
                        }
                    }
                }

                // 8: Blocker 2 stress — stale worker `probe_result` capabilities writeback OR
                //    normal `replace_printer` rename MUST NOT alter dedicated identity/channel tables!
                8 => {
                    let alive_ids: Vec<String> = model
                        .printers
                        .iter()
                        .filter(|(_, p)| p.alive)
                        .map(|(id, _)| id.clone())
                        .collect();
                    if !alive_ids.is_empty() {
                        let pid = &alive_ids[rng.usize(alive_ids.len())];
                        let db_p = srv.state.store.printer(pid).unwrap().unwrap();
                        if rng.bool() {
                            // Stale capabilities JSON (even trying to inject bogus agent_identity!)
                            let stale_cap = json!({
                                "media_width_mm": 12,
                                "source": "brother_agent_usb",
                                "agent_identity": { "channels": [], "serial": "POISON" }
                            });
                            let _ = srv.state.store.probe_result(
                                &db_p.id,
                                &db_p.config.target_fingerprint(),
                                "ready",
                                Some(stale_cap),
                                None,
                            );
                        } else {
                            let mut cfg = db_p.config.clone();
                            cfg.name = format!("Renamed-{sample}-{step}");
                            let _ = srv.state.store.replace_printer(&db_p.id, cfg).unwrap();
                        }
                        total_stale_cap_writebacks += 1;
                    }
                }

                // 9: Blocker 3 stress — hardware swap or missing evidence on path-keyed Solo USB!
                //    Captures a pre-swap ResolvedChannel when available and proves send_printer_request
                //    rejects the stale route inside the send lock with ZERO outbound frames!
                9 => {
                    if let Some(cid) = conn_id {
                        let solo_pid = model
                            .printers
                            .iter()
                            .find(|(_, p)| {
                                p.alive
                                    && p.agent_id == active_agent_id
                                    && p.channels.contains_key(&solo_canon)
                            })
                            .map(|(id, _)| id.clone());
                        let pre_swap_route = solo_pid.as_deref().and_then(|pid| {
                            let db_p = srv.state.store.printer(pid).unwrap()?;
                            resolve_channel(&srv.state, &db_p).ok()
                        });
                        solo_hw = if solo_pid.is_some() {
                            match rng.usize(5) {
                                0 => SoloHardware::SwappedSerial,
                                1 => SoloHardware::MissingSerial,
                                2 => SoloHardware::SwappedModel,
                                3 => SoloHardware::MissingAdapter,
                                _ => SoloHardware::Original,
                            }
                        } else {
                            SoloHardware::Original
                        };
                        let dev = device_for_channel(&solo_canon, true, solo_hw);
                        AgentHub::apply_device_event(
                            &srv.state,
                            &active_agent_id,
                            cid,
                            AgentDeviceEvent {
                                kind: DeviceEventKind::Updated,
                                device_key: USB_SOLO_KEY.into(),
                                transport: TransportKind::Usb,
                                device: Some(dev.clone()),
                            },
                        );
                        model
                            .agent_mut(&active_agent_id)
                            .live_devices
                            .insert(solo_canon.clone(), dev.clone());
                        model.apply_reported_device(
                            &srv,
                            &active_agent_id,
                            &dev,
                            &mut total_auto_merges,
                        );
                        let _ = drain_outbound(&mut out_rx);

                        if let Some(stale_route) = pre_swap_route {
                            let err = srv
                                .state
                                .agents
                                .send_printer_request(
                                    &stale_route,
                                    MessageBody::DeviceProbe(DeviceProbeRequest {
                                        device_key: USB_SOLO_KEY.into(),
                                        transport: TransportKind::Usb,
                                        adapter: Some("brother_raster".into()),
                                        model: Some("PT-P950NW".into()),
                                        timeout_ms: Some(250),
                                        no_connect: false,
                                    }),
                                    Duration::from_millis(250),
                                )
                                .await
                                .expect_err(
                                    "same-session device update MUST invalidate prior ResolvedChannel",
                                );
                            assert!(
                                err.to_string().contains("变化")
                                    || err.to_string().contains("离线"),
                                "unexpected stale route error: {err}"
                            );
                            assert!(
                                drain_outbound(&mut out_rx).is_empty(),
                                "ZERO RPC frames may be emitted on stale ResolvedChannel"
                            );
                            total_stale_route_rejects += 1;
                        }
                    }
                }

                // 10: Agent reinstall (brand-new agent_id isolated from prior agent).
                _ => {
                    if let Some(cid) = conn_id.take() {
                        srv.state.agents.unregister_session(&active_agent_id, cid);
                    }
                    model.agent_mut(&active_agent_id).live_devices.clear();
                    let (_, new_code) = srv.issue_pair_code().await;
                    let new_agent = srv
                        .enroll(&new_code, &format!("sm-reinstall-{sample}-{step}"))
                        .await;
                    active_agent_id = new_agent.agent_id;
                    let (tx, rx) = mpsc::unbounded_channel();
                    out_rx = rx;
                    conn_id = Some(srv.state.agents.register_session(&active_agent_id, tx));
                    solo_hw = SoloHardware::Original;
                }
            }

            verify_step_invariants(
                &srv,
                &model,
                &active_agent_id,
                &solo_canon,
                solo_hw,
                &mut out_rx,
                sample,
                step,
                &mut total_swaps_verified,
            )
            .await;
        }
    }

    assert_eq!(total_steps, SM_SAMPLES * SM_STEPS_PER_SAMPLE);
    assert!(
        total_cancellations >= 15,
        "cancellations={total_cancellations}"
    );
    assert!(
        total_channel_toggles >= 3,
        "toggles={total_channel_toggles}"
    );
    assert!(
        total_stale_snapshots >= 10,
        "stale_snaps={total_stale_snapshots}"
    );
    assert!(
        total_stale_cap_writebacks >= 10,
        "stale_caps={total_stale_cap_writebacks}"
    );
    assert!(
        total_deferred_deletions >= 1,
        "deferred={total_deferred_deletions}"
    );
    assert!(total_manual_links >= 1, "manual_links={total_manual_links}");
    assert!(total_auto_merges >= 3, "auto_merges={total_auto_merges}");
    assert!(total_swaps_verified >= 5, "swaps={total_swaps_verified}");
    assert!(
        total_stale_route_rejects >= 3,
        "stale_routes={total_stale_route_rejects}"
    );
    eprintln!(
        "[r4_platform_reconcile_sm] seed=0x{SM_SEED:016X} samples={SM_SAMPLES} steps={total_steps} cancellations={total_cancellations} toggles={total_channel_toggles} stale_snaps={total_stale_snapshots} stale_caps={total_stale_cap_writebacks} deferred={total_deferred_deletions} manual_links={total_manual_links} auto_merges={total_auto_merges} swaps={total_swaps_verified} stale_routes={total_stale_route_rejects}"
    );
}
