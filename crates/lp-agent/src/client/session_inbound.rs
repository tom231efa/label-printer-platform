//! Inbound platform WebSocket command dispatch for [`PlatformClient`].

use crate::{
    agent_info, agent_warn,
    client::{
        ClientStopReason, PlatformClient, SessionEnd,
        session::InboundControl,
        shutdown::{ShutdownBudget, drain_without_ws},
        transport::validate_plain_http_async,
        ws_helpers::{
            build_ws_request, emit_wifi_device_update, handle_extra_inbound, is_http_agent_removed,
            run_dispatched_job, wireless_devices_from_inventory,
        },
    },
    session::DeviceManager,
    state::unix_now,
};
use lp_agent_proto::{
    AgentSelectionSnapshot, Envelope, ErrorCode, MessageBody, ReportedDevice, TransportKind,
};
use std::{
    collections::HashMap,
    sync::{Arc, atomic::Ordering},
};
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio_tungstenite::{
    Connector, MaybeTlsStream, WebSocketStream, connect_async_tls_with_config,
    tungstenite::{Error as WsError, http::StatusCode},
};

pub(super) type ClientWsStream = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

/// Reads the authoritative on-disk selection snapshot off the async runtime thread.
pub(super) async fn load_selection_snapshot_async(
    manager: &DeviceManager,
) -> AgentSelectionSnapshot {
    let mgr = manager.clone();
    tokio::task::spawn_blocking(move || mgr.load_selection_snapshot())
        .await
        .unwrap_or_default()
}

/// Checks whether the on-disk selection snapshot version changed since `last_sent_version`; when it
/// changed (for example after `lp-agent setup` or an Editor Lite key transition), pushes the fresh
/// `agent.selection_snapshot` followed by a refreshed `agent.inventory` so a running instance
/// immediately reflects the new on-disk state and never re-emits stale cancellations.
pub(super) async fn sync_selection_snapshot_if_changed(
    manager: &DeviceManager,
    last_sent_version: &mut u64,
    known_wireless: &mut HashMap<(TransportKind, String), ReportedDevice>,
    out_tx: &mpsc::UnboundedSender<Envelope>,
) {
    let prev = *last_sent_version;
    let mgr = manager.clone();
    let changed = tokio::task::spawn_blocking(move || mgr.reload_selection_if_changed(prev))
        .await
        .ok()
        .flatten();
    let Some(snap) = changed else {
        return;
    };
    *last_sent_version = snap.selection_version;
    let _ = out_tx.send(Envelope::new(
        None,
        unix_now(),
        MessageBody::AgentSelectionSnapshot(snap),
    ));
    if let Ok(inv) = manager.inventory().await {
        *known_wireless = wireless_devices_from_inventory(&inv);
        let _ = out_tx.send(Envelope::new(
            None,
            unix_now(),
            MessageBody::AgentInventory(inv),
        ));
    }
}

impl PlatformClient {
    pub(super) async fn dial_platform_ws(
        &self,
        shutdown: &mut watch::Receiver<bool>,
    ) -> Result<ClientWsStream, SessionEnd> {
        let policy_fut =
            validate_plain_http_async(&self.server_base, self.config.allow_insecure_lan);
        let policy_res = tokio::select! {
            res = tokio::time::timeout(self.config.handshake_timeout, policy_fut) => {
                match res {
                    Ok(Ok(())) => Ok(()),
                    Ok(Err(err)) => Err(format!("地址策略校验失败: {err}")),
                    Err(_) => Err("地址策略校验超时".into()),
                }
            }
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    return Err(self.shutdown_without_ws("policy_check").await);
                }
                Err("状态变更中断校验".into())
            }
        };
        if let Err(reason) = policy_res {
            return Err(SessionEnd::Disconnected {
                had_welcome: false,
                reason,
            });
        }

        let req = build_ws_request(&self.ws_url, &self.config.agent_token).map_err(|err| {
            SessionEnd::Fatal {
                reason: ClientStopReason::Unauthorized(err.to_string()),
                drained: false,
                wifi_cleanup: None,
            }
        })?;

        let connector = if self.ws_url.scheme() == "wss" {
            Some(self.ws_connector.clone())
        } else {
            Some(Connector::Plain)
        };

        agent_info!(
            "client",
            "正在连接平台 server={} agent_id={}",
            self.server_base,
            self.config.agent_id
        );
        let connect_fut = connect_async_tls_with_config(req, None, false, connector);
        tokio::select! {
            res = tokio::time::timeout(self.config.handshake_timeout, connect_fut) => {
                match res {
                    Ok(Ok((stream, _resp))) => Ok(stream),
                    Ok(Err(WsError::Http(resp))) if is_http_agent_removed(&resp) => {
                        self.uninstalling.store(true, Ordering::Release);
                        let budget = ShutdownBudget::new(self.config.uninstall_drain_timeout);
                        let outcome = drain_without_ws(
                            &self.manager,
                            &self.stopping,
                            &budget,
                            "http_agent_removed",
                        )
                        .await;
                        Err(SessionEnd::Fatal {
                            reason: ClientStopReason::UninstallRequested("平台已删除该代理".into()),
                            drained: true,
                            wifi_cleanup: Some(outcome.wifi_cleanup),
                        })
                    }
                    Ok(Err(WsError::Http(resp)))
                        if matches!(resp.status(), StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) =>
                    {
                        Err(SessionEnd::Fatal {
                            reason: ClientStopReason::Unauthorized("代理令牌无效或已吊销".into()),
                            drained: false,
                            wifi_cleanup: None,
                        })
                    }
                    Ok(Err(WsError::Http(resp))) => Err(SessionEnd::Disconnected {
                        had_welcome: false,
                        reason: format!("WebSocket 握手被拒绝 (HTTP {})", resp.status().as_u16()),
                    }),
                    Ok(Err(err)) => Err(SessionEnd::Disconnected {
                        had_welcome: false,
                        reason: format!("连接失败: {err}"),
                    }),
                    Err(_) => Err(SessionEnd::Disconnected {
                        had_welcome: false,
                        reason: "连接平台超时".into(),
                    }),
                }
            }
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    return Err(self.shutdown_without_ws("ws_connect").await);
                }
                Err(SessionEnd::Disconnected {
                    had_welcome: false,
                    reason: "连接前被中断".into(),
                })
            }
        }
    }

    pub(super) fn spawn_catalog_refresh_if_needed(
        &self,
        platform_hash: &str,
    ) -> Option<oneshot::Receiver<String>> {
        if platform_hash.is_empty() || platform_hash == self.manager.catalog().current_hash() {
            return None;
        }
        let (refresh_tx, refresh_rx) = oneshot::channel::<String>();
        let catalog = self.manager.catalog().clone();
        let http = self.http.clone();
        let server_base = self.server_base.clone();
        let allow_insecure_lan = self.config.allow_insecure_lan;
        let token = self.config.agent_token.clone();
        tokio::spawn(async move {
            if let Err(err) = validate_plain_http_async(&server_base, allow_insecure_lan).await {
                agent_warn!("client", "拉取机型清单前地址校验失败 reason={err}");
                return;
            }
            match catalog
                .refresh_from_platform(&http, &server_base, &token)
                .await
            {
                Ok(hash) => {
                    agent_info!("client", "机型清单已更新 hash={hash}");
                    let _ = refresh_tx.send(hash);
                }
                Err(err) => {
                    agent_warn!("client", "拉取机型清单失败 reason={err}");
                }
            }
        });
        Some(refresh_rx)
    }

    pub(super) fn handle_inbound(
        &self,
        env: Envelope,
        wifi_enabled: bool,
        out_tx: &mpsc::UnboundedSender<Envelope>,
        selection_sync_notify: &Arc<Notify>,
    ) -> InboundControl {
        let req_id = env.req_id;
        match env.payload {
            MessageBody::PlatformCancellationAck(ack) => {
                let manager = self.manager.clone();
                tokio::task::spawn_blocking(move || {
                    manager.acknowledge_selection_cancellations(&ack.cancellation_ids);
                });
                InboundControl::Continue
            }
            MessageBody::AgentUninstall(_) => InboundControl::AcceptUninstall { req_id },
            MessageBody::Error(err) => match err.code {
                ErrorCode::ProtocolUnsupported => InboundControl::Stop(SessionEnd::Fatal {
                    reason: ClientStopReason::ProtocolUnsupported(err.message),
                    drained: false,
                    wifi_cleanup: None,
                }),
                ErrorCode::Unauthorized => InboundControl::Stop(SessionEnd::Fatal {
                    reason: ClientStopReason::Unauthorized(err.message),
                    drained: false,
                    wifi_cleanup: None,
                }),
                ErrorCode::AgentRemoved => InboundControl::Stop(SessionEnd::Fatal {
                    reason: ClientStopReason::UninstallRequested(err.message),
                    drained: false,
                    wifi_cleanup: None,
                }),
                _ => InboundControl::Continue,
            },
            MessageBody::DeviceProbe(req) => {
                let manager = self.manager.clone();
                let tx = out_tx.clone();
                tokio::spawn(async move {
                    let result = manager.probe(&req).await;
                    let _ = tx.send(Envelope::new(
                        req_id,
                        unix_now(),
                        MessageBody::DeviceProbeResult(result),
                    ));
                    if req.transport == TransportKind::WifiDirect {
                        emit_wifi_device_update(&manager, wifi_enabled, &req.device_key, &tx).await;
                    }
                });
                InboundControl::Continue
            }
            MessageBody::JobDispatch(dispatch) => {
                let manager = self.manager.clone();
                let http = self.http.clone();
                let server_base = self.server_base.clone();
                let allow_insecure_lan = self.config.allow_insecure_lan;
                let token = self.config.agent_token.clone();
                let payload_timeout = self.config.payload_timeout;
                let uninstalling = self.uninstalling.clone();
                let stopping = self.stopping.clone();
                let tx = out_tx.clone();
                tokio::spawn(async move {
                    run_dispatched_job(
                        manager,
                        http,
                        server_base,
                        allow_insecure_lan,
                        token,
                        payload_timeout,
                        uninstalling,
                        stopping,
                        req_id,
                        dispatch,
                        tx,
                    )
                    .await;
                });
                InboundControl::Continue
            }
            MessageBody::DeviceTapeFeed(req) => {
                let manager = self.manager.clone();
                let tx = out_tx.clone();
                tokio::spawn(async move {
                    let result = manager.tape_feed(&req).await;
                    let _ = tx.send(Envelope::new(
                        req_id,
                        unix_now(),
                        MessageBody::DeviceTapeFeedResult(result),
                    ));
                    if req.transport == TransportKind::WifiDirect {
                        emit_wifi_device_update(&manager, wifi_enabled, &req.device_key, &tx).await;
                    }
                });
                InboundControl::Continue
            }
            MessageBody::DeviceSettings(req) => {
                let manager = self.manager.clone();
                let tx = out_tx.clone();
                tokio::spawn(async move {
                    let result = manager.device_settings(&req).await;
                    let _ = tx.send(Envelope::new(
                        req_id,
                        unix_now(),
                        MessageBody::DeviceSettingsResult(result),
                    ));
                    if req.transport == TransportKind::WifiDirect {
                        emit_wifi_device_update(&manager, wifi_enabled, &req.device_key, &tx).await;
                    }
                });
                InboundControl::Continue
            }
            MessageBody::DeviceSwitchEditorLite(req) => {
                let manager = self.manager.clone();
                let tx = out_tx.clone();
                let sync_notify = selection_sync_notify.clone();
                tokio::spawn(async move {
                    let result = manager.switch_editor_lite(&req).await;
                    let switched_ok = result.ok;
                    let _ = tx.send(Envelope::new(
                        req_id,
                        unix_now(),
                        MessageBody::DeviceSwitchEditorLiteResult(result),
                    ));
                    if switched_ok {
                        sync_notify.notify_one();
                    }
                });
                InboundControl::Continue
            }
            other => handle_extra_inbound(&self.manager, wifi_enabled, req_id, other, out_tx),
        }
    }
}
