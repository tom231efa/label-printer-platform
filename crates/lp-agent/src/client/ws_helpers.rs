//! WebSocket framing, welcome handshake, HTTP upgrade rejection inspection, and dispatched job runner.

use crate::{
    agent_info, agent_warn,
    client::{
        ClientStopReason, SessionEnd, download_job_payload, session::InboundControl,
        transport::validate_plain_http_async,
    },
    session::DeviceManager,
    state::unix_now,
    usb::UsbHotplugEvent,
};
use anyhow::{Context, Result};
use futures_util::{SinkExt, StreamExt};
use lp_agent_proto::{
    AgentDeviceEvent, AgentInventory, DeviceEventKind, Envelope, ErrorCode, JobDispatch,
    JobOutcome, JobPhase, JobProgress, JobResult, MessageBody, ReportedDevice, TransportKind,
    WS_SUBPROTOCOL, WifiClearCredentialResult, WifiDisconnectResult, WifiScanResult,
    WifiSetCredentialResult,
};
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream,
    tungstenite::{Error as WsError, Message, client::IntoClientRequest, http::HeaderValue},
};
use url::Url;

fn pre_start_result(
    dispatch: &JobDispatch,
    busy: bool,
    code: ErrorCode,
    message: String,
) -> JobResult {
    JobResult {
        job_id: dispatch.job_id.clone(),
        device_key: dispatch.device_key.clone(),
        outcome: JobOutcome::PreStartFailed,
        busy,
        confirmed_pages: 0,
        transmitted_pages: Some(0),
        total_pages: dispatch.total_pages,
        error_code: Some(code),
        message: Some(message),
        final_raw_status_b64: None,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_dispatched_job(
    manager: DeviceManager,
    http: reqwest::Client,
    server_base: Url,
    allow_insecure_lan: bool,
    token: String,
    payload_timeout: Duration,
    uninstalling: Arc<AtomicBool>,
    stopping: Arc<AtomicBool>,
    req_id: Option<String>,
    dispatch: JobDispatch,
    out_tx: mpsc::UnboundedSender<Envelope>,
) {
    agent_info!(
        "job",
        "收到平台作业派发 job_id={} device={} transport={} model={} adapter={} total_pages={} payload_bytes={}",
        dispatch.job_id,
        dispatch.device_key,
        dispatch.transport,
        dispatch.model,
        dispatch.adapter,
        dispatch.total_pages,
        dispatch.payload_bytes
    );
    if uninstalling.load(Ordering::Acquire) {
        agent_warn!(
            "job",
            "拒绝作业（代理正在卸载） job_id={} outcome=pre_start_failed error_code=agent_removed",
            dispatch.job_id
        );
        let result = pre_start_result(
            &dispatch,
            false,
            ErrorCode::AgentRemoved,
            "代理正在卸载".into(),
        );
        let _ = out_tx.send(Envelope::new(
            req_id,
            unix_now(),
            MessageBody::JobResult(result),
        ));
        return;
    }
    if stopping.load(Ordering::Acquire) || manager.is_setup_draining() {
        agent_warn!(
            "job",
            "拒绝作业（代理正在停止或等待配置暂停） job_id={} outcome=pre_start_failed error_code=agent_busy",
            dispatch.job_id
        );
        let result = pre_start_result(&dispatch, true, ErrorCode::AgentBusy, "代理正在停止".into());
        let _ = out_tx.send(Envelope::new(
            req_id,
            unix_now(),
            MessageBody::JobResult(result),
        ));
        return;
    }

    if !manager.check_device_selected("job.dispatch", dispatch.transport, &dispatch.device_key) {
        let result = pre_start_result(
            &dispatch,
            false,
            ErrorCode::DeviceNotSelected,
            "设备未选中".into(),
        );
        let _ = out_tx.send(Envelope::new(
            req_id,
            unix_now(),
            MessageBody::JobResult(result),
        ));
        return;
    }

    if !manager.is_device_busy_printing(dispatch.transport, &dispatch.device_key)
        && !manager.has_concurrency_capacity(dispatch.transport, &dispatch.device_key)
    {
        agent_warn!(
            "job",
            "拒绝作业（代理并发已满） job_id={} device={} transport={} outcome=pre_start_failed error_code=agent_busy",
            dispatch.job_id,
            dispatch.device_key,
            dispatch.transport
        );
        let result = pre_start_result(&dispatch, true, ErrorCode::AgentBusy, "代理繁忙".into());
        let _ = out_tx.send(Envelope::new(
            req_id,
            unix_now(),
            MessageBody::JobResult(result),
        ));
        return;
    }

    if let Err(err) = validate_plain_http_async(&server_base, allow_insecure_lan).await {
        agent_warn!(
            "job",
            "作业载荷下载前地址校验失败 job_id={} outcome=pre_start_failed error_code=payload_invalid reason={err}",
            dispatch.job_id
        );
        let result = pre_start_result(&dispatch, false, ErrorCode::PayloadInvalid, err.to_string());
        let _ = out_tx.send(Envelope::new(
            req_id,
            unix_now(),
            MessageBody::JobResult(result),
        ));
        return;
    }

    let payload = match download_job_payload(
        &http,
        &server_base,
        &token,
        &dispatch,
        payload_timeout,
    )
    .await
    {
        Ok(bytes) => {
            agent_info!(
                "job",
                "作业载荷下载完成 job_id={} bytes={}",
                dispatch.job_id,
                bytes.len()
            );
            bytes
        }
        Err((code, msg)) => {
            agent_warn!(
                "job",
                "作业载荷下载失败 job_id={} outcome=pre_start_failed error_code={code:?} reason={msg}",
                dispatch.job_id
            );
            let result = pre_start_result(&dispatch, false, code, msg);
            let _ = out_tx.send(Envelope::new(
                req_id,
                unix_now(),
                MessageBody::JobResult(result),
            ));
            return;
        }
    };

    let _ = out_tx.send(Envelope::new(
        None,
        unix_now(),
        MessageBody::JobProgress(JobProgress {
            job_id: dispatch.job_id.clone(),
            device_key: dispatch.device_key.clone(),
            phase: JobPhase::PayloadFetched,
            confirmed_pages: 0,
            transmitted_pages: 0,
            total_pages: dispatch.total_pages,
            raw_status_b64: None,
            detail: None,
        }),
    ));

    if uninstalling.load(Ordering::Acquire) {
        let result = pre_start_result(
            &dispatch,
            false,
            ErrorCode::AgentRemoved,
            "代理正在卸载".into(),
        );
        let _ = out_tx.send(Envelope::new(
            req_id,
            unix_now(),
            MessageBody::JobResult(result),
        ));
        return;
    }
    if stopping.load(Ordering::Acquire) || manager.is_setup_draining() {
        let result = pre_start_result(&dispatch, true, ErrorCode::AgentBusy, "代理正在停止".into());
        let _ = out_tx.send(Envelope::new(
            req_id,
            unix_now(),
            MessageBody::JobResult(result),
        ));
        return;
    }

    let (ptx, mut prx) = mpsc::unbounded_channel();
    let out_for_progress = out_tx.clone();
    let forward_task = tokio::spawn(async move {
        while let Some(progress) = prx.recv().await {
            let _ = out_for_progress.send(Envelope::new(
                None,
                unix_now(),
                MessageBody::JobProgress(progress),
            ));
        }
    });

    let result = manager.execute_job(&dispatch, &payload, Some(ptx)).await;
    let _ = forward_task.await;
    let _ = out_tx.send(Envelope::new(
        req_id,
        unix_now(),
        MessageBody::JobResult(result),
    ));
    if dispatch.transport == TransportKind::WifiDirect {
        emit_wifi_device_update(
            &manager,
            manager.is_wifi_feature_active(),
            &dispatch.device_key,
            &out_tx,
        )
        .await;
    }
}

pub(super) fn build_ws_request(
    ws_url: &Url,
    agent_token: &str,
) -> Result<tokio_tungstenite::tungstenite::handshake::client::Request> {
    let mut req = ws_url
        .as_str()
        .into_client_request()
        .context("构造 WebSocket 请求失败")?;
    let auth =
        HeaderValue::from_str(&format!("Bearer {agent_token}")).context("代理令牌格式无效")?;
    req.headers_mut().insert("Authorization", auth);
    req.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        HeaderValue::from_static(WS_SUBPROTOCOL),
    );
    Ok(req)
}

pub(super) async fn send_envelope<S>(sink: &mut S, env: &Envelope) -> Result<()>
where
    S: futures_util::Sink<Message, Error = WsError> + Unpin,
{
    let text = serde_json::to_string(env).context("序列化消息失败")?;
    sink.send(Message::Text(text.into()))
        .await
        .context("发送消息失败")
}

pub(super) async fn receive_welcome<S>(
    stream: &mut S,
) -> Result<lp_agent_proto::PlatformWelcome, SessionEnd>
where
    S: futures_util::Stream<Item = Result<Message, WsError>> + Unpin,
{
    while let Some(frame) = stream.next().await {
        match frame {
            Ok(Message::Text(text)) => {
                let env: Envelope = serde_json::from_str(text.as_str()).map_err(|err| {
                    SessionEnd::Disconnected {
                        had_welcome: false,
                        reason: format!("握手响应解析失败: {err}"),
                    }
                })?;
                match env.payload {
                    MessageBody::PlatformWelcome(welcome) => return Ok(welcome),
                    MessageBody::Error(err) => {
                        return Err(match err.code {
                            ErrorCode::ProtocolUnsupported => SessionEnd::Fatal {
                                reason: ClientStopReason::ProtocolUnsupported(err.message),
                                drained: false,
                                wifi_cleanup: None,
                            },
                            ErrorCode::Unauthorized => SessionEnd::Fatal {
                                reason: ClientStopReason::Unauthorized(err.message),
                                drained: false,
                                wifi_cleanup: None,
                            },
                            ErrorCode::AgentRemoved => SessionEnd::Fatal {
                                reason: ClientStopReason::UninstallRequested(err.message),
                                drained: false,
                                wifi_cleanup: None,
                            },
                            code => SessionEnd::Disconnected {
                                had_welcome: false,
                                reason: format!("握手收到错误帧 ({code:?}): {}", err.message),
                            },
                        });
                    }
                    _ => continue,
                }
            }
            Ok(Message::Ping(_)) | Ok(Message::Pong(_)) => continue,
            Ok(Message::Close(frame)) => {
                return Err(SessionEnd::Disconnected {
                    had_welcome: false,
                    reason: format!("握手期间对端关闭连接 ({frame:?})"),
                });
            }
            Err(err) => {
                return Err(SessionEnd::Disconnected {
                    had_welcome: false,
                    reason: format!("握手期间读取异常: {err}"),
                });
            }
            _ => continue,
        }
    }
    Err(SessionEnd::Disconnected {
        had_welcome: false,
        reason: "握手期间连接意外关闭".into(),
    })
}

pub(super) async fn recv_hotplug(
    rx: &mut Option<mpsc::UnboundedReceiver<UsbHotplugEvent>>,
) -> Option<UsbHotplugEvent> {
    match rx {
        Some(channel) => channel.recv().await,
        None => std::future::pending().await,
    }
}

pub(super) async fn recv_wifi_disconnect(
    rx: &mut Option<tokio::sync::broadcast::Receiver<String>>,
) -> Result<String, tokio::sync::broadcast::error::RecvError> {
    match rx {
        Some(channel) => channel.recv().await,
        None => std::future::pending().await,
    }
}

pub(super) fn is_http_agent_removed(
    resp: &tokio_tungstenite::tungstenite::handshake::client::Response,
) -> bool {
    if resp
        .headers()
        .get("x-agent-error")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("agent_removed"))
    {
        return true;
    }
    let Some(body) = resp.body().as_deref() else {
        return false;
    };
    if let Ok(val) = serde_json::from_slice::<serde_json::Value>(body) {
        for key in ["code", "error_code", "error"] {
            if val
                .get(key)
                .and_then(|v| v.as_str())
                .is_some_and(|s| s == "agent_removed")
            {
                return true;
            }
        }
    }
    false
}

pub(super) async fn wait_bt_poll_tick(interval: &mut Option<tokio::time::Interval>) {
    match interval {
        Some(iv) => {
            iv.tick().await;
        }
        None => std::future::pending::<()>().await,
    }
}

pub(super) async fn recv_catalog_refresh(
    rx: &mut Option<oneshot::Receiver<String>>,
) -> Option<String> {
    let Some(channel) = rx.as_mut() else {
        return std::future::pending().await;
    };
    let res = channel.await.ok();
    *rx = None;
    res
}

pub(super) fn extract_ws_uplink_addrs(
    ws: &WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>,
) -> (Option<SocketAddr>, Option<SocketAddr>) {
    let tcp = ws.get_ref().get_ref();
    let local = tcp
        .local_addr()
        .ok()
        .map(crate::wifi::normalize_socket_addr);
    let peer = tcp.peer_addr().ok().map(crate::wifi::normalize_socket_addr);
    (local, peer)
}

pub(super) async fn collect_wireless_devices(
    manager: &DeviceManager,
    wifi_enabled: bool,
) -> HashMap<(TransportKind, String), ReportedDevice> {
    let mut raw = Vec::new();
    for d in manager.list_bt_devices().await {
        raw.push(d.to_reported_device());
    }
    for d in manager.list_ble_devices().await {
        raw.push(d.to_reported_device());
    }
    if wifi_enabled {
        raw.extend(manager.list_wifi_devices().await);
    }
    manager
        .filter_reported_devices(raw)
        .into_iter()
        .map(|rep| ((rep.transport, rep.device_key.clone()), rep))
        .collect()
}

pub(super) fn wireless_devices_from_inventory(
    inv: &AgentInventory,
) -> HashMap<(TransportKind, String), ReportedDevice> {
    inv.devices
        .iter()
        .filter(|dev| {
            matches!(
                dev.transport,
                TransportKind::BtClassic | TransportKind::Ble | TransportKind::WifiDirect
            )
        })
        .map(|dev| ((dev.transport, dev.device_key.clone()), dev.clone()))
        .collect()
}

pub(super) fn handle_extra_inbound(
    manager: &DeviceManager,
    wifi_enabled: bool,
    req_id: Option<String>,
    body: MessageBody,
    out_tx: &mpsc::UnboundedSender<Envelope>,
) -> InboundControl {
    match body {
        MessageBody::DeviceCancel(req) => {
            let manager = manager.clone();
            let tx = out_tx.clone();
            tokio::spawn(async move {
                let result = manager.cancel_device(&req).await;
                let _ = tx.send(Envelope::new(
                    req_id,
                    unix_now(),
                    MessageBody::DeviceCancelResult(result),
                ));
                if req.transport == TransportKind::WifiDirect {
                    emit_wifi_device_update(&manager, wifi_enabled, &req.device_key, &tx).await;
                }
            });
        }
        MessageBody::WifiSetCredential(req) => {
            let manager = manager.clone();
            let tx = out_tx.clone();
            tokio::spawn(async move {
                let result = if wifi_enabled {
                    manager.wifi_set_credential(&req).await
                } else {
                    WifiSetCredentialResult {
                        device_key: req.device_key.clone(),
                        ok: false,
                        credential_state: None,
                        verified_model: None,
                        verified_serial: None,
                        error_code: Some(ErrorCode::UnsupportedOperation),
                        error_message: Some("当前会话未启用无线直连".into()),
                    }
                };
                let ok = result.ok;
                let _ = tx.send(Envelope::new(
                    req_id,
                    unix_now(),
                    MessageBody::WifiSetCredentialResult(result),
                ));
                if ok {
                    let devices = manager.list_wifi_devices().await;
                    if let Some(dev) = devices.into_iter().find(|d| d.device_key == req.device_key)
                    {
                        let _ = tx.send(Envelope::new(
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
            });
        }
        MessageBody::WifiClearCredential(req) => {
            let manager = manager.clone();
            let tx = out_tx.clone();
            tokio::spawn(async move {
                let result = if wifi_enabled {
                    manager.wifi_clear_credential(&req).await
                } else {
                    WifiClearCredentialResult {
                        device_key: req.device_key.clone(),
                        ok: false,
                        error_code: Some(ErrorCode::UnsupportedOperation),
                        error_message: Some("当前会话未启用无线直连".into()),
                    }
                };
                let ok = result.ok;
                let _ = tx.send(Envelope::new(
                    req_id,
                    unix_now(),
                    MessageBody::WifiClearCredentialResult(result),
                ));
                if ok {
                    let devices = manager.list_wifi_devices().await;
                    let ev = match devices.into_iter().find(|d| d.device_key == req.device_key) {
                        Some(dev) => AgentDeviceEvent {
                            kind: DeviceEventKind::Updated,
                            device_key: dev.device_key.clone(),
                            transport: TransportKind::WifiDirect,
                            device: Some(dev),
                        },
                        None => AgentDeviceEvent {
                            kind: DeviceEventKind::Detached,
                            device_key: req.device_key.clone(),
                            transport: TransportKind::WifiDirect,
                            device: None,
                        },
                    };
                    let _ = tx.send(Envelope::new(
                        None,
                        unix_now(),
                        MessageBody::AgentDeviceEvent(ev),
                    ));
                }
            });
        }
        MessageBody::WifiScan(req) => {
            let manager = manager.clone();
            let tx = out_tx.clone();
            tokio::spawn(async move {
                let result = if wifi_enabled {
                    manager.wifi_scan(&req).await
                } else {
                    WifiScanResult {
                        ok: false,
                        devices: Vec::new(),
                        unrecognized_ssids: Vec::new(),
                        host_status: None,
                        error_code: Some(ErrorCode::UnsupportedOperation),
                        error_message: Some("当前会话未启用无线直连".into()),
                    }
                };
                let _ = tx.send(Envelope::new(
                    req_id,
                    unix_now(),
                    MessageBody::WifiScanResult(result),
                ));
                if wifi_enabled {
                    let (caps, changed) = manager.refresh_capabilities().await;
                    if changed {
                        let _ = tx.send(Envelope::new(
                            None,
                            unix_now(),
                            MessageBody::AgentCapabilities(caps),
                        ));
                    }
                }
            });
        }
        MessageBody::WifiDisconnect(req) => {
            let manager = manager.clone();
            let tx = out_tx.clone();
            tokio::spawn(async move {
                let result = if wifi_enabled {
                    manager.wifi_disconnect(&req).await
                } else {
                    WifiDisconnectResult {
                        ok: false,
                        error_code: Some(ErrorCode::UnsupportedOperation),
                        error_message: Some("当前会话未启用无线直连".into()),
                    }
                };
                let ok = result.ok;
                let _ = tx.send(Envelope::new(
                    req_id,
                    unix_now(),
                    MessageBody::WifiDisconnectResult(result),
                ));
                if ok {
                    let devices = manager.list_wifi_devices().await;
                    let req_key = req.device_key.trim();
                    for dev in devices {
                        if dev.device_key == req_key {
                            let _ = tx.send(Envelope::new(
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
                }
            });
        }
        _ => {}
    }
    InboundControl::Continue
}

pub(super) async fn emit_wifi_device_update(
    manager: &DeviceManager,
    wifi_enabled: bool,
    device_key: &str,
    out_tx: &mpsc::UnboundedSender<Envelope>,
) {
    if !wifi_enabled {
        return;
    }
    let devices = manager.list_wifi_devices().await;
    if let Some(dev) = devices.into_iter().find(|d| d.device_key == device_key) {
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

pub(super) fn diff_wireless_devices(
    previous: &HashMap<(TransportKind, String), ReportedDevice>,
    current: &HashMap<(TransportKind, String), ReportedDevice>,
) -> Vec<AgentDeviceEvent> {
    let mut events = Vec::new();
    let mut removed: Vec<&(TransportKind, String)> = previous
        .keys()
        .filter(|k| !current.contains_key(*k))
        .collect();
    removed.sort();
    for (transport, key) in removed {
        events.push(AgentDeviceEvent {
            kind: DeviceEventKind::Detached,
            device_key: key.clone(),
            transport: *transport,
            device: None,
        });
    }

    let mut present: Vec<(&(TransportKind, String), &ReportedDevice)> = current.iter().collect();
    present.sort_by_key(|(k, _)| *k);
    for (k @ (transport, key), dev) in present {
        match previous.get(k) {
            None => events.push(AgentDeviceEvent {
                kind: DeviceEventKind::Attached,
                device_key: key.clone(),
                transport: *transport,
                device: Some(dev.clone()),
            }),
            Some(old) if old != dev => events.push(AgentDeviceEvent {
                kind: DeviceEventKind::Updated,
                device_key: key.clone(),
                transport: *transport,
                device: Some(dev.clone()),
            }),
            Some(_) => {}
        }
    }
    events
}

/// Drains any in-flight print writes and flushes queued outbound envelopes onto `ws_sink` under
/// one shared deadline (`client::shutdown`).
#[cfg_attr(not(test), allow(dead_code))]
pub(super) async fn drain_active_writes_and_flush<S>(
    manager: &DeviceManager,
    timeout: Duration,
    out_rx: &mut mpsc::UnboundedReceiver<Envelope>,
    ws_sink: &mut S,
) -> bool
where
    S: SinkExt<Message, Error = WsError> + Unpin,
{
    crate::client::shutdown::drain_active_writes_and_flush(manager, timeout, out_rx, ws_sink).await
}
