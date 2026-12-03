//! Fixed-seed randomized stateful property test for Linux NIC safety invariants (a)-(e).

#[path = "r3c_sm_linux_fixture.rs"]
mod fixture;

use self::fixture::{LINUX_NICS, LinuxIsoFault, LinuxNicLive, LinuxUplinkMode, SimLinuxBackend};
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
    net::Ipv4Addr,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::Notify;

const LINUX_SM_SEED: u64 = 0x5233_434C_494E_534D;
const LINUX_SM_SEQUENCES: usize = 48;
const LINUX_SM_STEPS_PER_SEQ: usize = 26;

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

fn linux_peer_hint_for(mode: usize) -> UplinkHint {
    match mode {
        0 => UplinkHint::local_platform(),
        1 => UplinkHint {
            platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 10)),
            platform_peer_ip: Some(Ipv4Addr::new(203, 0, 113, 1)),
            protected_nic_ids: vec!["eth0".into()],
            protected_if_indices: vec![1],
            uplink_ipv4_subnets: vec![Ipv4Cidr::new(Ipv4Addr::new(203, 0, 113, 10), 24)],
            uplink_ipv4_addrs: vec![Ipv4Addr::new(203, 0, 113, 10)],
            ..UplinkHint::default()
        },
        2 => UplinkHint {
            platform_local_ip: Some(Ipv4Addr::new(203, 0, 113, 10)),
            platform_peer_ip: Some(Ipv4Addr::new(198, 51, 100, 9)),
            protected_nic_ids: vec!["eth0".into()],
            protected_if_indices: vec![1],
            uplink_ipv4_subnets: vec![Ipv4Cidr::new(Ipv4Addr::new(203, 0, 113, 10), 24)],
            uplink_ipv4_addrs: vec![Ipv4Addr::new(203, 0, 113, 10)],
            ..UplinkHint::default()
        },
        _ => UplinkHint::default(),
    }
}

fn make_linux_pool(backend: Arc<SimLinuxBackend>, hint: UplinkHint) -> WifiConnectionPool {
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

fn assert_linux_invariants(
    seq: usize,
    step: usize,
    backend: &SimLinuxBackend,
    pool: &WifiConnectionPool,
) {
    let slots = pool.slot_summaries();
    let st = backend.state.lock().unwrap();
    assert!(
        st.violations.is_empty(),
        "seq={seq} step={step} violated Linux safety invariants: {:?}",
        st.violations
    );
    for (nic_id, live) in &st.nics {
        if let LinuxNicLive::AgentConnected {
            default4,
            default6,
            dns_servers,
            ..
        } = live
        {
            let usable = slots.iter().any(|(n, s)| {
                n == nic_id
                    && matches!(
                        s,
                        PoolSlotSummary::ActiveBusy { .. } | PoolSlotSummary::StickyIdle { .. }
                    )
            });
            if usable {
                assert!(
                    !*default4 && !*default6 && dns_servers.is_empty(),
                    "seq={seq} step={step} invariant(c): usable Linux lease on {nic_id} leaked route/DNS"
                );
            }
        }
    }
    let live_agent_nics = st
        .nics
        .values()
        .filter(|l| matches!(l, LinuxNicLive::AgentConnected { .. }))
        .count();
    assert_eq!(
        st.nm_active_agent.len(),
        live_agent_nics,
        "seq={seq} step={step} invariant(d): active agent NM records mismatch"
    );
}

#[tokio::test]
async fn r3c_sm_linux_nic_safety_property() {
    let mut rng = Rng(LINUX_SM_SEED);
    let mut total_steps = 0usize;
    let mut total_writes = 0usize;

    for seq in 0..LINUX_SM_SEQUENCES {
        let expected_epoch = Arc::new(AtomicU64::new(1));
        let backend = Arc::new(SimLinuxBackend::new(expected_epoch.clone()));
        let mut cur_mode = 1usize;
        let mut pool = make_linux_pool(backend.clone(), linux_peer_hint_for(cur_mode));
        let _ = pool.assess_host().await;
        expected_epoch.store(pool.current_peer_epoch(), Ordering::Release);

        let mut held_guards: Vec<WifiLeaseGuard> = Vec::new();

        for step in 0..LINUX_SM_STEPS_PER_SEQ {
            total_steps += 1;
            match rng.next_usize(10) {
                0 => {
                    let next_mode = rng.next_usize(4);
                    let next_hint = linux_peer_hint_for(next_mode);
                    let changed = cur_mode != next_mode;
                    pool.set_uplink_hint(next_hint);
                    cur_mode = next_mode;
                    if changed {
                        expected_epoch.fetch_add(1, Ordering::AcqRel);
                    }
                }
                1 => {
                    let mode = match rng.next_usize(4) {
                        0 => LinuxUplinkMode::Wired,
                        1 => LinuxUplinkMode::Wireless,
                        2 => LinuxUplinkMode::Unknown,
                        _ => LinuxUplinkMode::NmUnavailable,
                    };
                    backend.state.lock().unwrap().uplink_mode = mode;
                    let _ = pool.assess_host().await;
                }
                2 => {
                    let fault = match rng.next_usize(7) {
                        0 => LinuxIsoFault::Default4Leak,
                        1 => LinuxIsoFault::Default6Leak,
                        2 => LinuxIsoFault::DnsLeak,
                        _ => LinuxIsoFault::None,
                    };
                    backend.state.lock().unwrap().next_fault = fault;
                    let idx = rng.next_usize(2);
                    let dev_key = if idx == 0 { "dev-lin-a" } else { "dev-lin-b" };
                    let ssid = if idx == 0 {
                        "Brother VC-500W 2001"
                    } else {
                        "Brother VC-500W 2002"
                    };
                    let bssid = if idx == 0 {
                        "02:00:00:03:00:01"
                    } else {
                        "02:00:00:03:00:02"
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
                    backend.state.lock().unwrap().next_fault = LinuxIsoFault::None;
                }
                3 => {
                    let started = Arc::new(Notify::new());
                    let release = Arc::new(Notify::new());
                    backend.state.lock().unwrap().connect_gate =
                        Some((started.clone(), release.clone()));
                    let pool_c = pool.clone();
                    let fut = tokio::spawn(async move {
                        pool_c
                            .acquire(WifiAcquireRequest {
                                device_key: "dev-lin-cancel",
                                ssid: "Brother VC-500W 2099",
                                bssid: Some("02:00:00:03:00:99"),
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
                            fut.abort();
                        } else {
                            let next_mode = 3usize;
                            let next_hint = linux_peer_hint_for(next_mode);
                            let changed = cur_mode != next_mode;
                            pool.set_uplink_hint(next_hint);
                            cur_mode = next_mode;
                            if changed {
                                expected_epoch.fetch_add(1, Ordering::AcqRel);
                            }
                        }
                    }
                    release.notify_waiters();
                    let _ = fut.await;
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
                    let nic = LINUX_NICS[rng.next_usize(2)];
                    if rng.next_usize(3) == 0 {
                        backend.clear_user_takeover(nic);
                    } else {
                        backend.simulate_user_takeover(nic, "UserCafeWiFi");
                    }
                }
                6 => {
                    let (p1, p2) = (pool.clone(), pool.clone());
                    let (r1, r2) = tokio::join!(
                        p1.acquire(WifiAcquireRequest {
                            device_key: "dev-lin-a",
                            ssid: "Brother VC-500W 2001",
                            bssid: Some("02:00:00:03:00:01"),
                            security: WifiSecurityKind::Open,
                            catalog_rule: None,
                            explicit_passphrase: None,
                            purpose: WifiAcquirePurpose::InteractiveOp,
                            connect_timeout: None,
                        }),
                        p2.acquire(WifiAcquireRequest {
                            device_key: "dev-lin-b",
                            ssid: "Brother VC-500W 2002",
                            bssid: Some("02:00:00:03:00:02"),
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
                    held_guards.clear();
                    tokio::task::yield_now().await;
                    backend.reset_process_memory_keeping_nm();
                    pool = make_linux_pool(backend.clone(), linux_peer_hint_for(cur_mode));
                    expected_epoch.store(pool.current_peer_epoch(), Ordering::Release);
                    let _ = pool.assess_host().await;
                    let rec_status = pool.recover_on_startup_status().await;
                    let remaining_nm = backend.state.lock().unwrap().nm_active_agent.len();
                    if remaining_nm > 0 {
                        assert!(
                            !matches!(rec_status, WifiCleanupStatus::Cleaned),
                            "seq={seq} step={step} invariant(e): Linux recover returned Cleaned with {remaining_nm} leftover NM connections"
                        );
                    }
                }
                8 => {
                    for g in held_guards.drain(..) {
                        g.finish().await;
                    }
                    let status = pool.disconnect_all_and_restore_status().await;
                    let dirty_or_open = pool.slot_summaries().into_iter().any(|(_, s)| {
                        matches!(
                            s,
                            PoolSlotSummary::DirtyUncleaned { .. }
                                | PoolSlotSummary::ActiveBusy { .. }
                                | PoolSlotSummary::StickyIdle { .. }
                        )
                    });
                    if dirty_or_open {
                        assert!(
                            !matches!(status, WifiCleanupStatus::Cleaned),
                            "seq={seq} step={step} invariant(e): Linux shutdown returned Cleaned with dirty slots"
                        );
                    }
                }
                _ => {
                    backend.state.lock().unwrap().uplink_mode = LinuxUplinkMode::Wired;
                    let wired_mode = 1usize;
                    let wired_hint = linux_peer_hint_for(wired_mode);
                    let changed = cur_mode != wired_mode;
                    pool.set_uplink_hint(wired_hint);
                    cur_mode = wired_mode;
                    if changed {
                        expected_epoch.fetch_add(1, Ordering::AcqRel);
                    }
                    let _ = pool.assess_host().await;
                    let _ = pool.retry_dirty_cleanups_now().await;
                    let _ = pool.try_recover_leftover_state_status().await;
                }
            }

            assert_linux_invariants(seq, step, &backend, &pool);
        }

        for g in held_guards.drain(..) {
            g.finish().await;
        }
        backend.state.lock().unwrap().uplink_mode = LinuxUplinkMode::Wired;
        backend.clear_user_takeover("wlan1");
        backend.clear_user_takeover("wlan2");
        if cur_mode != 1 {
            pool.set_uplink_hint(linux_peer_hint_for(1));
            expected_epoch.fetch_add(1, Ordering::AcqRel);
        }
        let _ = pool.assess_host().await;
        let _ = pool.try_recover_leftover_state_status().await;
        let final_status = pool.disconnect_all_and_restore_status().await;
        assert_eq!(
            final_status,
            WifiCleanupStatus::Cleaned,
            "seq={seq}: final Linux wired shutdown must reclaim own activations and clean completely"
        );
        assert_eq!(
            backend.state.lock().unwrap().nm_active_agent.len(),
            0,
            "seq={seq}: zero leftover NM connections must remain after clean shutdown"
        );
        assert_linux_invariants(seq, LINUX_SM_STEPS_PER_SEQ, &backend, &pool);
        total_writes += backend.state.lock().unwrap().total_writes;
    }

    assert_eq!(total_steps, LINUX_SM_SEQUENCES * LINUX_SM_STEPS_PER_SEQ);
    assert!(
        total_writes > 50,
        "expected substantial real guarded Linux writes, got {total_writes}"
    );
}
