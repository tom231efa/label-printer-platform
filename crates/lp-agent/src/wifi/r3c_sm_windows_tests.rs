//! Fixed-seed randomized stateful property test for Windows NIC safety invariants (a)-(e).

#[path = "r3c_sm_windows_fixture.rs"]
mod fixture;

use self::fixture::{
    ETH_GUID, IsolationFault, NIC1_GUID, NIC2_GUID, NICS, NicLiveState, SimWindowsBackend,
    WinUplinkMode,
};
use crate::wifi::{
    Ipv4Cidr, UplinkHint, WifiCleanupStatus,
    pool::{
        PoolSlotSummary, WifiAcquirePurpose, WifiAcquireRequest, WifiConnectionPool, WifiLeaseGuard,
    },
    secrets::WifiSecretStore,
    uplink::WifiDirectConfig,
};
use lp_agent_proto::WifiSecurityKind;
use std::{
    fs,
    net::Ipv4Addr,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::Notify;

const WIN_SM_SEED: u64 = 0x5233_4357_494E_534D;
const WIN_SM_SEQUENCES: usize = 48;
const WIN_SM_STEPS_PER_SEQ: usize = 26;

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

fn peer_hint_for(mode: usize) -> UplinkHint {
    match mode {
        0 => UplinkHint::local_platform(),
        1 => UplinkHint {
            platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 10)),
            platform_peer_ip: Some(Ipv4Addr::new(203, 0, 113, 1)),
            protected_nic_ids: vec![ETH_GUID.into()],
            protected_if_indices: vec![10],
            uplink_ipv4_subnets: vec![Ipv4Cidr::new(Ipv4Addr::new(203, 0, 113, 10), 24)],
            uplink_ipv4_addrs: vec![Ipv4Addr::new(203, 0, 113, 10)],
            ..UplinkHint::default()
        },
        2 => UplinkHint {
            platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 10)),
            platform_peer_ip: Some(Ipv4Addr::new(198, 51, 100, 9)),
            protected_nic_ids: vec![ETH_GUID.into()],
            protected_if_indices: vec![10],
            uplink_ipv4_subnets: vec![Ipv4Cidr::new(Ipv4Addr::new(203, 0, 113, 10), 24)],
            uplink_ipv4_addrs: vec![Ipv4Addr::new(203, 0, 113, 10)],
            ..UplinkHint::default()
        },
        _ => UplinkHint::default(),
    }
}

fn make_pool(backend: Arc<SimWindowsBackend>, hint: UplinkHint) -> WifiConnectionPool {
    WifiConnectionPool::new(
        backend,
        Arc::new(WifiSecretStore::in_memory()),
        WifiDirectConfig {
            idle_timeout: Duration::from_secs(60),
            scan_interval: Duration::from_secs(60),
            connect_timeout: Duration::from_secs(2),
            scan_timeout: Duration::from_secs(2),
            offline_miss_threshold: 2,
            uplink_policy: Default::default(),
        },
        hint,
    )
}

fn assert_win_invariants(
    seq: usize,
    step: usize,
    backend: &SimWindowsBackend,
    pool: &WifiConnectionPool,
) {
    let violations = backend.state.lock().unwrap().violations.clone();
    assert!(
        violations.is_empty(),
        "seq={seq} step={step} violated Windows safety invariants: {violations:?}"
    );
    let slots = pool.slot_summaries();
    let restore_entries = backend.restore_store.load().unwrap_or_default().entries;
    for (nic_id, state) in &backend.state.lock().unwrap().nics {
        if let NicLiveState::AgentAssociated {
            isolated_ip,
            isolated_dns,
            deleted_default_routes,
            reapplied_dns,
            ipv6_leak,
            ..
        } = state
        {
            assert!(
                restore_entries.contains_key(nic_id),
                "seq={seq} step={step} invariant(h): active agent-isolated NIC {nic_id} lost its restore entry!"
            );
            let usable = slots.iter().any(|(n, s)| {
                n == nic_id
                    && matches!(
                        s,
                        PoolSlotSummary::ActiveBusy { .. } | PoolSlotSummary::StickyIdle { .. }
                    )
            });
            if usable {
                assert!(
                    *isolated_ip
                        && *isolated_dns
                        && *deleted_default_routes
                        && *reapplied_dns
                        && !*ipv6_leak,
                    "seq={seq} step={step} invariant(c): usable lease on {nic_id} missing isolation!"
                );
            }
        }
    }
}

#[tokio::test]
async fn r3c_sm_windows_nic_safety_property() {
    let mut rng = Rng(WIN_SM_SEED);
    let mut total_steps = 0usize;
    let mut total_writes = 0usize;

    for seq in 0..WIN_SM_SEQUENCES {
        let dir =
            std::env::temp_dir().join(format!("lp-r3c-sm-win-{seq}-{}", uuid::Uuid::new_v4()));
        let expected_epoch = Arc::new(AtomicU64::new(1));
        let backend = Arc::new(SimWindowsBackend::new(dir.clone(), expected_epoch.clone()));
        let mut cur_mode = 1usize;
        let mut pool = make_pool(backend.clone(), peer_hint_for(cur_mode));
        let _ = pool.assess_host().await;
        expected_epoch.store(pool.current_peer_epoch(), Ordering::Release);

        let mut held_guards: Vec<WifiLeaseGuard> = Vec::new();

        for step in 0..WIN_SM_STEPS_PER_SEQ {
            total_steps += 1;
            match rng.next_usize(10) {
                0 => {
                    let next_mode = rng.next_usize(4);
                    let next_hint = peer_hint_for(next_mode);
                    let changed = cur_mode != next_mode;
                    pool.set_uplink_hint(next_hint);
                    cur_mode = next_mode;
                    if changed {
                        expected_epoch.fetch_add(1, Ordering::AcqRel);
                    }
                }
                1 => {
                    let mode = match rng.next_usize(4) {
                        0 => WinUplinkMode::Wired,
                        1 => WinUplinkMode::Wireless,
                        2 => WinUplinkMode::Unknown,
                        _ => WinUplinkMode::InspectTimeout,
                    };
                    backend.state.lock().unwrap().uplink_mode = mode;
                    let _ = pool.assess_host().await;
                }
                2 => {
                    let fault = match rng.next_usize(10) {
                        0 => IsolationFault::MissingDnsBaseline,
                        1 => IsolationFault::BaselineError,
                        2 => IsolationFault::ApplyIpError,
                        3 => IsolationFault::ApplyDnsError,
                        4 => IsolationFault::DeleteDefaultRoutesError,
                        5 => IsolationFault::Ipv6DefaultRouteLeak,
                        6 => IsolationFault::ReapplyDnsError,
                        _ => IsolationFault::None,
                    };
                    backend.state.lock().unwrap().next_fault = fault;
                    let dev_idx = rng.next_usize(2);
                    let dev_key = if dev_idx == 0 {
                        "dev-win-a"
                    } else {
                        "dev-win-b"
                    };
                    let ssid = if dev_idx == 0 {
                        "Brother VC-500W 1001"
                    } else {
                        "Brother VC-500W 1002"
                    };
                    let bssid = if dev_idx == 0 {
                        "02:00:00:02:00:01"
                    } else {
                        "02:00:00:02:00:02"
                    };
                    match pool
                        .acquire(WifiAcquireRequest {
                            device_key: dev_key,
                            ssid,
                            bssid: Some(bssid),
                            security: WifiSecurityKind::Open,
                            catalog_rule: None,
                            explicit_passphrase: None,
                            purpose: WifiAcquirePurpose::InteractiveOp,
                            connect_timeout: None,
                        })
                        .await
                    {
                        Ok(guard) => {
                            let nic_id = guard.lease().nic_id.clone();
                            if let Some(NicLiveState::AgentAssociated {
                                isolated_ip,
                                isolated_dns,
                                deleted_default_routes,
                                reapplied_dns,
                                ipv6_leak,
                                ..
                            }) = backend.state.lock().unwrap().nics.get(&nic_id)
                            {
                                assert!(
                                    *isolated_ip
                                        && *isolated_dns
                                        && *deleted_default_routes
                                        && *reapplied_dns
                                        && !*ipv6_leak,
                                    "seq={seq} step={step} invariant(c): connect Ok with partial isolation"
                                );
                            }
                            if rng.next_usize(2) == 0 {
                                held_guards.push(guard);
                            } else {
                                guard.finish().await;
                            }
                        }
                        Err(_) => {
                            let _ = pool.retry_dirty_cleanups_now().await;
                        }
                    }
                    backend.state.lock().unwrap().next_fault = IsolationFault::None;
                }
                3 => {
                    let started = Arc::new(Notify::new());
                    let release = Arc::new(Notify::new());
                    backend.state.lock().unwrap().connect_gate =
                        Some((started.clone(), release.clone()));
                    let pool_c = pool.clone();
                    let req_fut = tokio::spawn(async move {
                        pool_c
                            .acquire(WifiAcquireRequest {
                                device_key: "dev-win-cancel",
                                ssid: "Brother VC-500W 1099",
                                bssid: Some("02:00:00:02:00:99"),
                                security: WifiSecurityKind::Open,
                                catalog_rule: None,
                                explicit_passphrase: None,
                                purpose: WifiAcquirePurpose::InteractiveOp,
                                connect_timeout: None,
                            })
                            .await
                    });
                    if tokio::time::timeout(Duration::from_millis(20), started.notified())
                        .await
                        .is_ok()
                    {
                        if rng.next_usize(2) == 0 {
                            req_fut.abort();
                        } else {
                            let next_mode = 3usize;
                            let next_hint = peer_hint_for(next_mode);
                            let changed = cur_mode != next_mode;
                            pool.set_uplink_hint(next_hint);
                            cur_mode = next_mode;
                            if changed {
                                expected_epoch.fetch_add(1, Ordering::AcqRel);
                            }
                        }
                    }
                    release.notify_waiters();
                    let _ = req_fut.await;
                    backend.state.lock().unwrap().connect_gate = None;
                    let _ = pool.retry_dirty_cleanups_now().await;
                }
                4 => {
                    if let Some(guard) = held_guards.pop() {
                        drop(guard);
                        tokio::task::yield_now().await;
                        let _ = pool.retry_dirty_cleanups_now().await;
                    }
                }
                5 => {
                    let nic = NICS[rng.next_usize(2)];
                    if rng.next_usize(3) == 0 {
                        backend.clear_user_takeover(nic);
                    } else {
                        backend.simulate_user_takeover(nic, "UserHomeWiFi");
                    }
                }
                6 => {
                    let (p1, p2) = (pool.clone(), pool.clone());
                    let (r1, r2) = tokio::join!(
                        p1.acquire(WifiAcquireRequest {
                            device_key: "dev-win-a",
                            ssid: "Brother VC-500W 1001",
                            bssid: Some("02:00:00:02:00:01"),
                            security: WifiSecurityKind::Open,
                            catalog_rule: None,
                            explicit_passphrase: None,
                            purpose: WifiAcquirePurpose::InteractiveOp,
                            connect_timeout: None,
                        }),
                        p2.acquire(WifiAcquireRequest {
                            device_key: "dev-win-b",
                            ssid: "Brother VC-500W 1002",
                            bssid: Some("02:00:00:02:00:02"),
                            security: WifiSecurityKind::Open,
                            catalog_rule: None,
                            explicit_passphrase: None,
                            purpose: WifiAcquirePurpose::InteractiveOp,
                            connect_timeout: None,
                        })
                    );
                    if let Ok(g1) = r1 {
                        held_guards.push(g1);
                    }
                    if let Ok(g2) = r2 {
                        held_guards.push(g2);
                    }
                }
                7 => {
                    // Simulated process crash & restart recovery
                    held_guards.clear();
                    tokio::task::yield_now().await;
                    pool = make_pool(backend.clone(), peer_hint_for(cur_mode));
                    expected_epoch.store(pool.current_peer_epoch(), Ordering::Release);
                    let _ = pool.assess_host().await;
                    let rec_status = pool.recover_on_startup_status().await;
                    let store_after = backend.restore_store.load().unwrap_or_default().entries;
                    let remaining_dirty = pool
                        .slot_summaries()
                        .into_iter()
                        .any(|(_, s)| matches!(s, PoolSlotSummary::DirtyUncleaned { .. }));
                    if !store_after.is_empty() || remaining_dirty {
                        assert!(
                            !matches!(rec_status, WifiCleanupStatus::Cleaned),
                            "seq={seq} step={step} invariant(e): recover reported Cleaned with {} leftover entries",
                            store_after.len()
                        );
                    }
                }
                8 => {
                    for g in held_guards.drain(..) {
                        g.finish().await;
                    }
                    let status = pool.disconnect_all_and_restore_status().await;
                    let store_entries = backend.restore_store.load().unwrap_or_default().entries;
                    let any_dirty_or_open = pool.slot_summaries().into_iter().any(|(_, s)| {
                        matches!(
                            s,
                            PoolSlotSummary::DirtyUncleaned { .. }
                                | PoolSlotSummary::ActiveBusy { .. }
                                | PoolSlotSummary::StickyIdle { .. }
                        )
                    });
                    if any_dirty_or_open {
                        assert!(
                            !matches!(status, WifiCleanupStatus::Cleaned),
                            "seq={seq} step={step} invariant(e): shutdown reported Cleaned with dirty/open slots"
                        );
                    } else if matches!(status, WifiCleanupStatus::Cleaned) {
                        assert_eq!(
                            store_entries.len(),
                            backend.live_agent_connected_count(),
                            "seq={seq} step={step} invariant(d): restore store count mismatch after Cleaned shutdown"
                        );
                    }
                }
                _ => {
                    backend.state.lock().unwrap().uplink_mode = WinUplinkMode::Wired;
                    let wired_mode = 1usize;
                    let wired_hint = peer_hint_for(wired_mode);
                    let changed = cur_mode != wired_mode;
                    pool.set_uplink_hint(wired_hint);
                    cur_mode = wired_mode;
                    if changed {
                        expected_epoch.fetch_add(1, Ordering::AcqRel);
                    }
                    let _ = pool.assess_host().await;
                    let _ = pool.retry_dirty_cleanups_now().await;
                    let rec_status = pool.try_recover_leftover_state_status().await;
                    if matches!(rec_status, WifiCleanupStatus::Cleaned) {
                        let store_count = backend
                            .restore_store
                            .load()
                            .unwrap_or_default()
                            .entries
                            .len();
                        let live_agent = backend.live_agent_connected_count();
                        assert_eq!(
                            store_count, live_agent,
                            "seq={seq} step={step} invariant(d): restore entries ({store_count}) != live agent connections ({live_agent})"
                        );
                    }
                }
            }

            assert_win_invariants(seq, step, &backend, &pool);
        }

        for g in held_guards.drain(..) {
            g.finish().await;
        }
        backend.state.lock().unwrap().uplink_mode = WinUplinkMode::Wired;
        backend.clear_user_takeover(NIC1_GUID);
        backend.clear_user_takeover(NIC2_GUID);
        if cur_mode != 1 {
            pool.set_uplink_hint(peer_hint_for(1));
            expected_epoch.fetch_add(1, Ordering::AcqRel);
        }
        let _ = pool.assess_host().await;
        let _ = pool.try_recover_leftover_state_status().await;
        let final_status = pool.disconnect_all_and_restore_status().await;
        assert_eq!(
            final_status,
            WifiCleanupStatus::Cleaned,
            "seq={seq}: final wired shutdown must clean completely"
        );
        assert_eq!(
            backend
                .restore_store
                .load()
                .unwrap_or_default()
                .entries
                .len(),
            0,
            "seq={seq} invariant(d): zero restore entries must remain after full clean shutdown"
        );
        assert_win_invariants(seq, WIN_SM_STEPS_PER_SEQ, &backend, &pool);
        total_writes += backend.state.lock().unwrap().total_writes;
        let _ = fs::remove_dir_all(&dir);
    }

    assert_eq!(total_steps, WIN_SM_SEQUENCES * WIN_SM_STEPS_PER_SEQ);
    assert!(
        total_writes > 50,
        "expected substantial real guarded Windows writes, got {total_writes}"
    );
}
