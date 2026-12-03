//! Single WebSocket session lifecycle for [`PlatformClient`]: dial, handshake, catalog refresh,
//! periodic Bluetooth Classic polling, USB hotplug forwarding, and inbound command dispatch.

use crate::{
    agent_info,
    client::{
        AGENT_VERSION, ClientStopReason, PlatformClient, SessionEnd,
        session_inbound::{load_selection_snapshot_async, sync_selection_snapshot_if_changed},
        shutdown::{
            ShutdownBudget, drain_without_ws, finish_ws_shutdown, finish_ws_uninstall,
            run_or_shutdown,
        },
        wifi_bg::{
            BgWifiEvent, WifiBackgroundController, is_wifi_uplink_disabled, wait_optional_deadline,
            wait_wifi_permit_change,
        },
        ws_helpers::{
            collect_wireless_devices, diff_wireless_devices, extract_ws_uplink_addrs,
            receive_welcome, recv_catalog_refresh, recv_hotplug, recv_wifi_disconnect,
            send_envelope, wait_bt_poll_tick, wireless_devices_from_inventory,
        },
    },
    state::unix_now,
};
use futures_util::{SinkExt, StreamExt};
use lp_agent_proto::{
    AgentDeviceEvent, AgentHello, DeviceEventKind, Envelope, MIN_PROTOCOL_VERSION, MessageBody,
    PROTOCOL_FEATURE_WIFI_DIRECT, PROTOCOL_VERSION, ReportedDevice, TransportKind,
    negotiate_version,
};
use std::{
    collections::HashMap,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};
use tokio::{
    sync::{Notify, mpsc, watch},
    time::Instant,
};
use tokio_tungstenite::tungstenite::Message;

pub(super) enum InboundControl {
    Continue,
    AcceptUninstall { req_id: Option<String> },
    Stop(SessionEnd),
}

impl PlatformClient {
    pub(super) async fn run_single_session(
        &self,
        shutdown: &mut watch::Receiver<bool>,
        wifi_monitor: Option<&crate::wifi::monitor::WifiUplinkMonitor>,
    ) -> SessionEnd {
        let ws_stream = match self.dial_platform_ws(shutdown).await {
            Ok(stream) => stream,
            Err(end) => return end,
        };

        // Record live platform WS local/peer socket addresses (preserving IPv6 + scope_id) for
        // primary-uplink NIC protection and immediately refresh permit + deferred leftover recovery.
        let (ws_local_addr, ws_peer_addr) = extract_ws_uplink_addrs(&ws_stream);
        self.manager
            .update_wifi_ws_uplink_addrs(ws_local_addr, ws_peer_addr);
        if let Some(monitor) = wifi_monitor {
            monitor.trigger_refresh();
        }
        if self.manager.has_wifi_direct()
            && run_or_shutdown(shutdown, self.manager.recover_wifi_on_startup())
                .await
                .is_none()
        {
            return self.shutdown_without_ws("startup_wifi_recover").await;
        }

        let (mut ws_sink, mut ws_rx) = ws_stream.split();

        // 1. Refresh on-disk selection under StateMutationLock (so AgentHello history redaction
        // sees the latest disk state), refresh baseline capabilities, and send `agent.hello`.
        if run_or_shutdown(shutdown, load_selection_snapshot_async(&self.manager))
            .await
            .is_none()
        {
            return self.shutdown_without_ws("initial_selection").await;
        }
        let Some((initial_caps, _)) =
            run_or_shutdown(shutdown, self.manager.refresh_capabilities_without_wifi()).await
        else {
            return self.shutdown_without_ws("initial_caps").await;
        };
        let mut last_sent_caps = initial_caps.clone();
        let supported_features = if self.manager.has_wifi_direct() {
            vec![PROTOCOL_FEATURE_WIFI_DIRECT.to_owned()]
        } else {
            Vec::new()
        };
        let hello = Envelope::new(
            Some(uuid::Uuid::new_v4().to_string()),
            unix_now(),
            MessageBody::AgentHello(AgentHello {
                protocol_version: PROTOCOL_VERSION,
                min_protocol_version: MIN_PROTOCOL_VERSION,
                agent_version: AGENT_VERSION.to_owned(),
                os: std::env::consts::OS.to_owned(),
                arch: std::env::consts::ARCH.to_owned(),
                hostname: self.config.hostname.clone(),
                transports: self.manager.supported_transports(),
                catalog_hash: Some(self.manager.catalog().current_hash()),
                active_jobs: self.manager.active_job_snapshots(),
                recent_outcomes: self.manager.recent_job_outcomes(),
                capabilities: Some(initial_caps),
                supported_features,
            }),
        );
        let hello_send = tokio::select! {
            res = send_envelope(&mut ws_sink, &hello) => res,
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    return self.shutdown_without_ws("send_hello").await;
                }
                return SessionEnd::Disconnected {
                    had_welcome: false,
                    reason: "发送 agent.hello 前被中断".into(),
                };
            }
        };
        if let Err(err) = hello_send {
            return SessionEnd::Disconnected {
                had_welcome: false,
                reason: format!("发送 agent.hello 失败: {err}"),
            };
        }

        // 2. Receive `platform.welcome` (or fatal error) within handshake timeout.
        let welcome = tokio::select! {
            res = tokio::time::timeout(self.config.handshake_timeout, receive_welcome(&mut ws_rx)) => {
                match res {
                    Ok(Ok(w)) => w,
                    Ok(Err(SessionEnd::Fatal { reason, .. })) => {
                        if matches!(reason, ClientStopReason::UninstallRequested(_)) {
                            self.uninstalling.store(true, Ordering::Release);
                        }
                        let budget = ShutdownBudget::new(self.config.uninstall_drain_timeout);
                        let close_rem = Duration::from_millis(200).min(budget.remaining());
                        let _ = tokio::time::timeout(close_rem, ws_sink.send(Message::Close(None))).await;
                        let outcome = drain_without_ws(&self.manager, &self.stopping, &budget, "welcome_fatal").await;
                        return SessionEnd::Fatal {
                            reason,
                            drained: true,
                            wifi_cleanup: Some(outcome.wifi_cleanup),
                        };
                    }
                    Ok(Err(other)) => {
                        let _ = tokio::time::timeout(Duration::from_millis(200), ws_sink.send(Message::Close(None))).await;
                        return other;
                    }
                    Err(_) => {
                        let _ = tokio::time::timeout(Duration::from_millis(200), ws_sink.send(Message::Close(None))).await;
                        return SessionEnd::Disconnected {
                            had_welcome: false,
                            reason: "等待 platform.welcome 超时".into(),
                        };
                    }
                }
            }
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    let budget = ShutdownBudget::new(self.config.uninstall_drain_timeout);
                    let close_rem = Duration::from_millis(200).min(budget.remaining());
                    let _ = tokio::time::timeout(close_rem, ws_sink.send(Message::Close(None))).await;
                    let outcome = drain_without_ws(&self.manager, &self.stopping, &budget, "wait_welcome").await;
                    return SessionEnd::Shutdown { wifi_cleanup: outcome.wifi_cleanup };
                }
                return SessionEnd::Disconnected {
                    had_welcome: false,
                    reason: "等待 platform.welcome 前被中断".into(),
                };
            }
        };

        if negotiate_version(
            MIN_PROTOCOL_VERSION,
            PROTOCOL_VERSION,
            welcome.negotiated_version,
            welcome.negotiated_version,
        )
        .is_err()
        {
            let budget = ShutdownBudget::new(self.config.uninstall_drain_timeout);
            let close_rem = Duration::from_millis(200).min(budget.remaining());
            let _ = tokio::time::timeout(close_rem, ws_sink.send(Message::Close(None))).await;
            let outcome =
                drain_without_ws(&self.manager, &self.stopping, &budget, "proto_unsupported").await;
            return SessionEnd::Fatal {
                reason: ClientStopReason::ProtocolUnsupported("平台协议版本不兼容".into()),
                drained: true,
                wifi_cleanup: Some(outcome.wifi_cleanup),
            };
        }

        let wifi_enabled =
            self.manager.has_wifi_direct() && welcome.has_feature(PROTOCOL_FEATURE_WIFI_DIRECT);
        self.manager.set_wifi_feature_active(wifi_enabled);

        agent_info!(
            "client",
            "已连接平台 server={} agent_id={} protocol=v{} wifi_direct={} heartbeat_secs={} idle_timeout_secs={}",
            self.server_base,
            welcome.agent_id,
            welcome.negotiated_version,
            wifi_enabled,
            welcome.heartbeat_secs,
            welcome.idle_timeout_secs
        );

        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Envelope>();

        if wifi_enabled {
            let Some((wifi_caps, _)) =
                run_or_shutdown(shutdown, self.manager.refresh_capabilities()).await
            else {
                return self
                    .shutdown_with_ws(None, &mut out_rx, &mut ws_sink, "post_welcome_caps")
                    .await;
            };
            if wifi_caps != last_sent_caps {
                last_sent_caps = wifi_caps.clone();
                let _ = out_tx.send(Envelope::new(
                    None,
                    unix_now(),
                    MessageBody::AgentCapabilities(wifi_caps),
                ));
            }
        }

        // Refresh catalog asynchronously if platform hash changed; route completion back through
        // the session loop so `known_bt_devices` stays synchronized with the refreshed inventory.
        let mut catalog_refresh_rx = self.spawn_catalog_refresh_if_needed(&welcome.catalog_hash);

        // 2b. Read a single authoritative versioned selection snapshot under lock and send it
        // BEFORE `agent.inventory` so the platform reconciles selection + cancellations in one tx.
        let Some(init_snap) =
            run_or_shutdown(shutdown, load_selection_snapshot_async(&self.manager)).await
        else {
            return self
                .shutdown_with_ws(None, &mut out_rx, &mut ws_sink, "initial_selection_snap")
                .await;
        };
        let mut last_sent_selection_version = init_snap.selection_version;
        let _ = out_tx.send(Envelope::new(
            None,
            unix_now(),
            MessageBody::AgentSelectionSnapshot(init_snap),
        ));
        let selection_sync_notify = Arc::new(Notify::new());

        // 3. Push initial whitelisted USB + Bluetooth Classic + BLE inventory (shutdown-bounded so
        // a blocked BT/BLE enumeration is abandoned immediately within the shutdown budget).
        let mut known_wireless: HashMap<(TransportKind, String), ReportedDevice> = HashMap::new();
        let Some(init_inv) = run_or_shutdown(shutdown, self.manager.inventory()).await else {
            return self
                .shutdown_with_ws(None, &mut out_rx, &mut ws_sink, "initial_inventory")
                .await;
        };
        if let Ok(inv) = init_inv {
            known_wireless = wireless_devices_from_inventory(&inv);
            let _ = out_tx.send(Envelope::new(
                None,
                unix_now(),
                MessageBody::AgentInventory(inv),
            ));
        }

        // Subscribe to local USB hotplug and asynchronous Wi-Fi Direct disconnect events.
        let mut hotplug_rx = self.manager.backend().subscribe_hotplug().ok();
        let mut wifi_disconnect_rx =
            wifi_enabled.then(|| self.manager.wifi_pool().subscribe_disconnects());

        let heartbeat = self
            .config
            .heartbeat_override
            .unwrap_or_else(|| Duration::from_secs(welcome.heartbeat_secs.clamp(5, 120)));
        let idle_timeout = self
            .config
            .idle_timeout_override
            .unwrap_or_else(|| Duration::from_secs(welcome.idle_timeout_secs.max(10)));
        let mut hb_interval = tokio::time::interval(heartbeat);
        hb_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        hb_interval.tick().await; // consume initial immediate tick

        let mut bt_poll_interval = if self.manager.has_bluetooth() || self.manager.has_ble() {
            let mut iv =
                tokio::time::interval(self.config.bt_poll_interval.max(Duration::from_millis(20)));
            iv.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            iv.tick().await; // consume initial immediate tick
            Some(iv)
        } else {
            None
        };

        let mut wifi_scan_interval = if wifi_enabled {
            let period = self
                .manager
                .wifi_pool()
                .config()
                .scan_interval
                .max(Duration::from_millis(50));
            let mut iv = tokio::time::interval(period);
            iv.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            iv.tick().await; // consume initial immediate tick
            Some(iv)
        } else {
            None
        };

        let mut wifi_permit_rx = if wifi_enabled {
            let mut rx = self.manager.wifi_pool().subscribe_permit();
            // Mark current snapshot as seen; future independent monitor updates wake immediately.
            let _ = rx.borrow_and_update();
            Some(rx)
        } else {
            None
        };

        let initial_permit_active = wifi_enabled
            && self
                .manager
                .wifi_pool()
                .permit_snapshot()
                .is_active_at(Instant::now());
        let mut bg_wifi = WifiBackgroundController::new(initial_permit_active);
        if wifi_enabled
            && self.manager.should_run_bg_wifi_scan()
            && !is_wifi_uplink_disabled(last_sent_caps.wifi_direct_status)
            && !bg_wifi.trigger_scan(self.manager.clone())
        {
            bg_wifi.trigger_verify_from_known(self.manager.clone(), &known_wireless);
        }

        let mut last_rx = Instant::now();

        macro_rules! or_shutdown {
            ($fut:expr, $stage:expr) => {
                match run_or_shutdown(shutdown, $fut).await {
                    Some(val) => val,
                    None => {
                        return self
                            .shutdown_with_ws(Some(&mut bg_wifi), &mut out_rx, &mut ws_sink, $stage)
                            .await;
                    }
                }
            };
        }

        loop {
            let next_verify_retry =
                if wifi_enabled && !is_wifi_uplink_disabled(last_sent_caps.wifi_direct_status) {
                    bg_wifi.next_retry_deadline_for(&self.manager, &known_wireless)
                } else {
                    None
                };
            tokio::select! {
                _ = shutdown.changed() => {
                    if *shutdown.borrow() {
                        return self
                            .shutdown_with_ws(
                                Some(&mut bg_wifi),
                                &mut out_rx,
                                &mut ws_sink,
                                "active_loop",
                            )
                            .await;
                    }
                }
                maybe_out = out_rx.recv() => {
                    let Some(env) = maybe_out else {
                        return SessionEnd::Disconnected {
                            had_welcome: true,
                            reason: "发送队列已关闭".into(),
                        };
                    };
                    if let Err(err) = or_shutdown!(send_envelope(&mut ws_sink, &env), "send_out") {
                        return SessionEnd::Disconnected {
                            had_welcome: true,
                            reason: format!("发送消息失败: {err}"),
                        };
                    }
                }
                _ = hb_interval.tick() => {
                    self.manager.refresh_runtime_status();
                    or_shutdown!(
                        sync_selection_snapshot_if_changed(
                            &self.manager,
                            &mut last_sent_selection_version,
                            &mut known_wireless,
                            &out_tx,
                        ),
                        "hb_selection_sync"
                    );
                    if last_rx.elapsed() >= idle_timeout {
                        let _ = tokio::time::timeout(
                            Duration::from_millis(200),
                            ws_sink.send(Message::Close(None)),
                        )
                        .await;
                        return SessionEnd::Disconnected {
                            had_welcome: true,
                            reason: format!("心跳空闲超时（{}s）", idle_timeout.as_secs()),
                        };
                    }
                    if let Err(err) =
                        or_shutdown!(ws_sink.send(Message::Ping(Default::default())), "send_ping")
                    {
                        return SessionEnd::Disconnected {
                            had_welcome: true,
                            reason: format!("发送心跳 Ping 失败: {err}"),
                        };
                    }
                }
                maybe_refreshed = recv_catalog_refresh(&mut catalog_refresh_rx) => {
                    if maybe_refreshed.is_some() {
                        self.manager.clear_bt_identity_cache();
                        self.manager.clear_ble_identity_cache();
                        self.manager.clear_wifi_identity_cache();
                        if let Ok(inv) = or_shutdown!(self.manager.inventory(), "catalog_inventory")
                        {
                            known_wireless = wireless_devices_from_inventory(&inv);
                            let _ = out_tx.send(Envelope::new(
                                None,
                                unix_now(),
                                MessageBody::AgentInventory(inv),
                            ));
                        }
                    }
                }
                _ = selection_sync_notify.notified() => {
                    or_shutdown!(
                        sync_selection_snapshot_if_changed(
                            &self.manager,
                            &mut last_sent_selection_version,
                            &mut known_wireless,
                            &out_tx,
                        ),
                        "notify_selection_sync"
                    );
                }
                _ = wait_bt_poll_tick(&mut bt_poll_interval), if catalog_refresh_rx.is_none() => {
                    or_shutdown!(
                        sync_selection_snapshot_if_changed(
                            &self.manager,
                            &mut last_sent_selection_version,
                            &mut known_wireless,
                            &out_tx,
                        ),
                        "poll_selection_sync"
                    );
                    let (new_caps, _) =
                        or_shutdown!(self.manager.refresh_capabilities(), "bt_poll_caps");
                    if new_caps != last_sent_caps {
                        last_sent_caps = new_caps.clone();
                        let _ = out_tx.send(Envelope::new(
                            None,
                            unix_now(),
                            MessageBody::AgentCapabilities(new_caps),
                        ));
                    }
                    let current_wireless = or_shutdown!(
                        collect_wireless_devices(&self.manager, wifi_enabled),
                        "bt_poll_devices"
                    );
                    for ev in diff_wireless_devices(&known_wireless, &current_wireless) {
                        let _ = out_tx.send(Envelope::new(None, unix_now(), MessageBody::AgentDeviceEvent(ev)));
                    }
                    known_wireless = current_wireless;
                }
                _ = wait_bt_poll_tick(&mut wifi_scan_interval) => {
                    if self.manager.should_run_bg_wifi_scan()
                        && !is_wifi_uplink_disabled(last_sent_caps.wifi_direct_status)
                        && !bg_wifi.trigger_scan(self.manager.clone())
                    {
                        bg_wifi.trigger_verify_from_known(self.manager.clone(), &known_wireless);
                    }
                }
                _ = wait_optional_deadline(next_verify_retry) => {
                    if wifi_enabled
                        && !is_wifi_uplink_disabled(last_sent_caps.wifi_direct_status)
                    {
                        bg_wifi.trigger_verify_from_known(self.manager.clone(), &known_wireless);
                    }
                }
                changed = wait_wifi_permit_change(&mut wifi_permit_rx) => {
                    if changed {
                        or_shutdown!(
                            bg_wifi.reconcile_permit_update(
                                &self.manager,
                                &mut last_sent_caps,
                                &mut known_wireless,
                                &out_tx,
                            ),
                            "wifi_permit_update"
                        );
                    }
                }
                maybe_wifi_ev = bg_wifi.recv() => {
                    match maybe_wifi_ev {
                        Some(BgWifiEvent::ScanFinished) => {
                            let (new_caps, _) =
                                or_shutdown!(self.manager.refresh_capabilities(), "wifi_scan_caps");
                            if new_caps != last_sent_caps {
                                last_sent_caps = new_caps.clone();
                                let _ = out_tx.send(Envelope::new(
                                    None,
                                    unix_now(),
                                    MessageBody::AgentCapabilities(new_caps),
                                ));
                            }
                            let current_wireless = or_shutdown!(
                                collect_wireless_devices(&self.manager, wifi_enabled),
                                "wifi_scan_devices"
                            );
                            for ev in diff_wireless_devices(&known_wireless, &current_wireless) {
                                let _ = out_tx.send(Envelope::new(
                                    None,
                                    unix_now(),
                                    MessageBody::AgentDeviceEvent(ev),
                                ));
                            }
                            known_wireless = current_wireless;
                            if wifi_enabled
                                && !is_wifi_uplink_disabled(last_sent_caps.wifi_direct_status)
                            {
                                bg_wifi.trigger_verify_from_known(
                                    self.manager.clone(),
                                    &known_wireless,
                                );
                            }
                        }
                        Some(BgWifiEvent::Verified(dev)) => {
                            let dev = *dev;
                            known_wireless.insert(
                                (TransportKind::WifiDirect, dev.device_key.clone()),
                                dev.clone(),
                            );
                            let _ = out_tx.send(Envelope::new(
                                None,
                                unix_now(),
                                MessageBody::AgentDeviceEvent(
                                    WifiBackgroundController::to_update_event(dev),
                                ),
                            ));
                        }
                        Some(BgWifiEvent::VerifyBatchFinished) | None => {}
                    }
                }
                maybe_hp = recv_hotplug(&mut hotplug_rx) => {
                    if let Some(ev) = maybe_hp
                        && let Some(msg) = self.manager.hotplug_to_reported_event(ev)
                    {
                        let _ = out_tx.send(Envelope::new(
                            None,
                            unix_now(),
                            MessageBody::AgentDeviceEvent(msg),
                        ));
                    }
                }
                wifi_disc = recv_wifi_disconnect(&mut wifi_disconnect_rx) => {
                    match wifi_disc {
                        Ok(device_key) => {
                            if let Some(dev) = self.manager.reported_wifi_device_cached(&device_key) {
                                known_wireless.insert(
                                    (TransportKind::WifiDirect, dev.device_key.clone()),
                                    dev.clone(),
                                );
                                let _ = out_tx.send(Envelope::new(
                                    None,
                                    unix_now(),
                                    MessageBody::AgentDeviceEvent(AgentDeviceEvent {
                                        kind: DeviceEventKind::Updated,
                                        device_key: dev.device_key.clone(),
                                        transport: TransportKind::WifiDirect,
                                        device: Some(dev),
                                    }),
                                ));
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                            let current_wireless = or_shutdown!(
                                collect_wireless_devices(&self.manager, wifi_enabled),
                                "wifi_lagged_devices"
                            );
                            for ev in diff_wireless_devices(&known_wireless, &current_wireless) {
                                let _ = out_tx.send(Envelope::new(
                                    None,
                                    unix_now(),
                                    MessageBody::AgentDeviceEvent(ev),
                                ));
                            }
                            known_wireless = current_wireless;
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                            wifi_disconnect_rx = None;
                        }
                    }
                }
                maybe_in = ws_rx.next() => {
                    match maybe_in {
                        Some(Ok(Message::Text(text))) => {
                            last_rx = Instant::now();
                            if let Ok(env) = serde_json::from_str::<Envelope>(text.as_str()) {
                                match self.handle_inbound(
                                    env,
                                    wifi_enabled,
                                    &out_tx,
                                    &selection_sync_notify,
                                ) {
                                    InboundControl::Continue => {}
                                    InboundControl::AcceptUninstall { req_id } => {
                                        let budget = ShutdownBudget::new(
                                            self.config.uninstall_drain_timeout,
                                        );
                                        let outcome = finish_ws_uninstall(
                                            &self.manager,
                                            &self.uninstalling,
                                            &self.stopping,
                                            &mut bg_wifi,
                                            &mut ws_sink,
                                            &mut ws_rx,
                                            req_id,
                                            &budget,
                                        )
                                        .await;
                                        return SessionEnd::Fatal {
                                            reason: ClientStopReason::UninstallRequested(
                                                "收到平台远程卸载指令".into(),
                                            ),
                                            drained: true,
                                            wifi_cleanup: Some(outcome.wifi_cleanup),
                                        };
                                    }
                                    InboundControl::Stop(SessionEnd::Fatal { reason, .. }) => {
                                        if matches!(reason, ClientStopReason::UninstallRequested(_))
                                        {
                                            self.uninstalling.store(true, Ordering::Release);
                                        }
                                        let budget = ShutdownBudget::new(
                                            self.config.uninstall_drain_timeout,
                                        );
                                        let outcome = finish_ws_shutdown(
                                            &self.manager,
                                            &self.stopping,
                                            Some(&mut bg_wifi),
                                            &mut out_rx,
                                            &mut ws_sink,
                                            &budget,
                                            "inbound_fatal",
                                        )
                                        .await;
                                        return SessionEnd::Fatal {
                                            reason,
                                            drained: true,
                                            wifi_cleanup: Some(outcome.wifi_cleanup),
                                        };
                                    }
                                    InboundControl::Stop(other) => return other,
                                }
                            }
                        }
                        Some(Ok(Message::Ping(payload))) => {
                            last_rx = Instant::now();
                            if let Err(err) =
                                or_shutdown!(ws_sink.send(Message::Pong(payload)), "send_pong")
                            {
                                return SessionEnd::Disconnected {
                                    had_welcome: true,
                                    reason: format!("回复 Pong 失败: {err}"),
                                };
                            }
                        }
                        Some(Ok(Message::Pong(_))) | Some(Ok(Message::Binary(_))) => {
                            last_rx = Instant::now();
                        }
                        Some(Ok(Message::Close(frame))) => {
                            return SessionEnd::Disconnected {
                                had_welcome: true,
                                reason: format!("对端关闭连接 ({frame:?})"),
                            };
                        }
                        Some(Err(err)) => {
                            return SessionEnd::Disconnected {
                                had_welcome: true,
                                reason: format!("读取连接异常: {err}"),
                            };
                        }
                        None => {
                            return SessionEnd::Disconnected {
                                had_welcome: true,
                                reason: "连接流已结束".into(),
                            };
                        }
                        Some(Ok(Message::Frame(_))) => {}
                    }
                }
            }
        }
    }
}
