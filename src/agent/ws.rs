//! RFC 6455 WebSocket upgrade and `agent-ws/v1` long-connection session loop.
//!
//! Uses workspace-locked `hyper`, `hyper-util`, `tokio-tungstenite` and `futures-util` so the
//! server speaks standard WebSocket on `GET /api/agent/ws` with zero extra crate downloads.

use crate::{
    AppState,
    agent::{
        catalog, channel_links,
        hub::{AgentHub, OutboundFrame},
        store::{self as agent_store, TokenCheck},
    },
    model::now,
};
use axum::{
    Json,
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use futures_util::{SinkExt, StreamExt};
use hyper_util::rt::TokioIo;
use lp_agent_proto::{
    AgentEndpoint, Envelope, ErrorCode, MIN_PROTOCOL_VERSION, MessageBody,
    PROTOCOL_FEATURE_WIFI_DIRECT, PROTOCOL_VERSION, PlatformWelcome, ProtocolErrorFrame,
    RecentJobOutcome, TransportKind, WS_SUBPROTOCOL, negotiate_version,
};
use serde_json::json;
use std::{collections::HashMap, time::Duration};
use tokio::{sync::mpsc, time::Instant};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message,
        handshake::derive_accept_key,
        protocol::{Role, WebSocketConfig},
    },
};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const REMOVED_READ_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_WS_MESSAGE_BYTES: usize = 1024 * 1024;
const MAX_WS_FRAME_BYTES: usize = 1024 * 1024;
const DB_TOUCH_INTERVAL_SECS: i64 = 15;

type ServerWs = WebSocketStream<TokioIo<hyper::upgrade::Upgraded>>;

/// Extracts the bearer token from `Authorization: Bearer <token>`.
pub(crate) fn extract_bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

fn header_contains_token(headers: &HeaderMap, name: header::HeaderName, expected: &str) -> bool {
    headers.get_all(name).iter().any(|val| {
        val.to_str().ok().is_some_and(|s| {
            s.split(',')
                .any(|part| part.trim().eq_ignore_ascii_case(expected))
        })
    })
}

fn validate_upgrade_headers(
    headers: &HeaderMap,
) -> Result<(String, Option<&'static str>), Box<Response>> {
    if !header_contains_token(headers, header::UPGRADE, "websocket")
        || !header_contains_token(headers, header::CONNECTION, "upgrade")
    {
        return Err(Box::new(
            (
                StatusCode::UPGRADE_REQUIRED,
                Json(json!({"error": "需要 WebSocket 升级请求"})),
            )
                .into_response(),
        ));
    }
    let version_ok = headers
        .get(header::SEC_WEBSOCKET_VERSION)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim() == "13");
    if !version_ok {
        return Err(Box::new(
            (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": "不支持的 WebSocket 版本"})),
            )
                .into_response(),
        ));
    }
    let Some(key) = headers
        .get(header::SEC_WEBSOCKET_KEY)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty())
    else {
        return Err(Box::new(
            (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": "缺少 WebSocket 握手密钥"})),
            )
                .into_response(),
        ));
    };

    let mut requested_any = false;
    let mut matched_subprotocol = None;
    for value in headers.get_all(header::SEC_WEBSOCKET_PROTOCOL) {
        if let Ok(text) = value.to_str() {
            for proto in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
                requested_any = true;
                if proto == WS_SUBPROTOCOL {
                    matched_subprotocol = Some(WS_SUBPROTOCOL);
                }
            }
        }
    }
    if requested_any && matched_subprotocol.is_none() {
        return Err(Box::new(
            (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": "不支持的代理协议版本"})),
            )
                .into_response(),
        ));
    }

    Ok((derive_accept_key(key.as_bytes()), matched_subprotocol))
}

/// Axum handler for `GET /api/agent/ws`.
pub async fn ws_handler(State(state): State<AppState>, request: Request) -> Response {
    let Some(token) = extract_bearer(request.headers()) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "缺少代理令牌"})),
        )
            .into_response();
    };

    let auth = match agent_store::verify_agent_token(&state.store, token) {
        Ok(check) => check,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "令牌校验失败"})),
            )
                .into_response();
        }
    };

    if matches!(auth, TokenCheck::Unknown) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": "代理令牌无效"})),
        )
            .into_response();
    }

    let (accept_key, subprotocol) = match validate_upgrade_headers(request.headers()) {
        Ok(v) => v,
        Err(resp) => return *resp,
    };

    let on_upgrade = hyper::upgrade::on(request);
    let state_clone = state.clone();
    tokio::spawn(async move {
        let Ok(upgraded) = on_upgrade.await else {
            return;
        };
        let mut ws_cfg = WebSocketConfig::default();
        ws_cfg.max_message_size = Some(MAX_WS_MESSAGE_BYTES);
        ws_cfg.max_frame_size = Some(MAX_WS_FRAME_BYTES);
        let ws =
            WebSocketStream::from_raw_socket(TokioIo::new(upgraded), Role::Server, Some(ws_cfg))
                .await;
        match auth {
            TokenCheck::Removed { .. } => {
                serve_removed_agent(ws).await;
            }
            TokenCheck::Active(record) => {
                serve_active_agent(state_clone, record.agent_id, ws).await;
            }
            TokenCheck::Unknown => {}
        }
    });

    let mut resp = StatusCode::SWITCHING_PROTOCOLS.into_response();
    let headers = resp.headers_mut();
    headers.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
    headers.insert(header::CONNECTION, HeaderValue::from_static("Upgrade"));
    if let Ok(val) = HeaderValue::from_str(&accept_key) {
        headers.insert(header::SEC_WEBSOCKET_ACCEPT, val);
    }
    if let Some(proto) = subprotocol {
        headers.insert(
            header::SEC_WEBSOCKET_PROTOCOL,
            HeaderValue::from_static(proto),
        );
    }
    resp
}

async fn send_envelope(
    sink: &mut futures_util::stream::SplitSink<ServerWs, Message>,
    env: &Envelope,
) -> Result<(), ()> {
    let text = serde_json::to_string(env).map_err(|_| ())?;
    sink.send(Message::Text(text.into())).await.map_err(|_| ())
}

/// Tombstone handler: sends `ErrorCode::AgentRemoved` so a removed agent self-uninstalls.
async fn serve_removed_agent(ws: ServerWs) {
    let (mut sink, mut rx) = ws.split();
    let req_id = match tokio::time::timeout(REMOVED_READ_TIMEOUT, rx.next()).await {
        Ok(Some(Ok(Message::Text(text)))) => serde_json::from_str::<Envelope>(text.as_str())
            .ok()
            .and_then(|e| e.req_id),
        _ => None,
    };
    let err_env = Envelope::new(
        req_id,
        now(),
        MessageBody::Error(ProtocolErrorFrame {
            code: ErrorCode::AgentRemoved,
            message: "代理已删除".into(),
            retryable: false,
        }),
    );
    let _ = send_envelope(&mut sink, &err_env).await;
    let _ = sink.send(Message::Close(None)).await;
}

async fn serve_active_agent(state: AppState, agent_id: String, ws: ServerWs) {
    let (mut sink, mut rx) = ws.split();

    // 1. Wait for `agent.hello` within handshake timeout.
    let hello_env = match tokio::time::timeout(HANDSHAKE_TIMEOUT, next_text_envelope(&mut rx)).await
    {
        Ok(Ok(Some(env))) => env,
        _ => {
            let _ = sink.send(Message::Close(None)).await;
            return;
        }
    };
    let (hello_req_id, hello) = match hello_env.payload {
        MessageBody::AgentHello(h) => (hello_env.req_id, h),
        _ => {
            let err = Envelope::new(
                hello_env.req_id,
                now(),
                MessageBody::Error(ProtocolErrorFrame {
                    code: ErrorCode::InvalidRequest,
                    message: "握手消息无效".into(),
                    retryable: false,
                }),
            );
            let _ = send_envelope(&mut sink, &err).await;
            let _ = sink.send(Message::Close(None)).await;
            return;
        }
    };

    // 2. Version negotiation.
    let negotiated = match negotiate_version(
        hello.min_protocol_version,
        hello.protocol_version,
        MIN_PROTOCOL_VERSION,
        PROTOCOL_VERSION,
    ) {
        Ok(ver) => ver,
        Err(code) => {
            let err = Envelope::new(
                hello_req_id,
                now(),
                MessageBody::Error(ProtocolErrorFrame {
                    code,
                    message: "协议版本不兼容".into(),
                    retryable: false,
                }),
            );
            let _ = send_envelope(&mut sink, &err).await;
            let _ = sink.send(Message::Close(None)).await;
            return;
        }
    };

    // 3. Persist metadata (never overwriting a custom display name).
    match agent_store::update_agent_hello(&state.store, &agent_id, &hello) {
        Ok(Some(_)) => {}
        Ok(None) => {
            let err = Envelope::new(
                hello_req_id,
                now(),
                MessageBody::Error(ProtocolErrorFrame {
                    code: ErrorCode::AgentRemoved,
                    message: "代理已删除".into(),
                    retryable: false,
                }),
            );
            let _ = send_envelope(&mut sink, &err).await;
            let _ = sink.send(Message::Close(None)).await;
            return;
        }
        Err(_) => {
            let _ = sink.send(Message::Close(None)).await;
            return;
        }
    }

    // 4. Register live session + concurrency state and send `platform.welcome`.
    let inferred = infer_agent_device_transports(&state, &agent_id);
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<OutboundFrame>();
    let conn_id = state.agents.register_session(&agent_id, out_tx);
    let mut negotiated_features = Vec::new();
    if hello.supports_feature(PROTOCOL_FEATURE_WIFI_DIRECT) {
        negotiated_features.push(PROTOCOL_FEATURE_WIFI_DIRECT.to_owned());
    }
    state.agents.set_session_wifi_state(
        &agent_id,
        conn_id,
        negotiated_features.clone(),
        hello
            .capabilities
            .as_ref()
            .and_then(|c| c.wifi_direct_status),
    );
    let persisted_selection =
        crate::agent::reconcile::read_agent_reconcile_selection(&state.store, &agent_id);
    state
        .agents
        .set_session_selection_state(&agent_id, conn_id, persisted_selection);
    state.agents.register_concurrency_state(
        &agent_id,
        conn_id,
        hello.capabilities.clone(),
        &hello.active_jobs,
        &inferred,
    );

    let timing = state.agents.timing();
    let welcome = Envelope::new(
        hello_req_id,
        now(),
        MessageBody::PlatformWelcome(PlatformWelcome {
            negotiated_version: negotiated,
            agent_id: agent_id.clone(),
            heartbeat_secs: timing.heartbeat_secs,
            idle_timeout_secs: timing.idle_timeout_secs,
            catalog_hash: catalog::current_catalog().catalog_hash.clone(),
            min_recommended_agent_version: None,
            latest_agent_version: None,
            features: negotiated_features,
        }),
    );
    if send_envelope(&mut sink, &welcome).await.is_err() {
        cleanup_disconnect(&state, &agent_id, conn_id);
        return;
    }

    // 5. Reconcile any post-disconnect outcomes reported by the agent.
    for outcome in &hello.recent_outcomes {
        let _ = agent_store::record_reconnected_job_outcome(&state.store, &agent_id, outcome);
    }

    let heartbeat = timing
        .heartbeat_override
        .unwrap_or_else(|| Duration::from_secs(timing.heartbeat_secs.max(1)));
    let idle_timeout = timing
        .idle_timeout_override
        .unwrap_or_else(|| Duration::from_secs(timing.idle_timeout_secs.max(2)));
    let mut hb_interval = tokio::time::interval(heartbeat);
    hb_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    hb_interval.tick().await; // consume initial tick

    let mut last_rx = Instant::now();
    let mut last_db_touch = now();

    loop {
        tokio::select! {
            outbound = out_rx.recv() => {
                match outbound {
                    Some(OutboundFrame::Envelope(env)) => {
                        if send_envelope(&mut sink, &env).await.is_err() {
                            break;
                        }
                    }
                    Some(OutboundFrame::Close) | None => {
                        let _ = sink.send(Message::Close(None)).await;
                        break;
                    }
                }
            }
            _ = hb_interval.tick() => {
                if last_rx.elapsed() >= idle_timeout {
                    let _ = sink.send(Message::Close(None)).await;
                    break;
                }
                if sink.send(Message::Ping(Default::default())).await.is_err() {
                    break;
                }
            }
            inbound = rx.next() => {
                match inbound {
                    Some(Ok(Message::Text(text))) => {
                        last_rx = Instant::now();
                        record_activity(&state, &agent_id, conn_id, &mut last_db_touch);
                        match serde_json::from_str::<Envelope>(text.as_str()) {
                            Ok(env) => handle_inbound_envelope(&state, &agent_id, conn_id, env),
                            Err(_) => {
                                let err = Envelope::new(
                                    None,
                                    now(),
                                    MessageBody::Error(ProtocolErrorFrame {
                                        code: ErrorCode::InvalidRequest,
                                        message: "消息格式无效".into(),
                                        retryable: false,
                                    }),
                                );
                                let _ = send_envelope(&mut sink, &err).await;
                            }
                        }
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        last_rx = Instant::now();
                        record_activity(&state, &agent_id, conn_id, &mut last_db_touch);
                        if sink.send(Message::Pong(payload)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Pong(_))) | Some(Ok(Message::Binary(_))) => {
                        last_rx = Instant::now();
                        record_activity(&state, &agent_id, conn_id, &mut last_db_touch);
                    }
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => {
                        break;
                    }
                    Some(Ok(Message::Frame(_))) => {}
                }
            }
        }
    }

    cleanup_disconnect(&state, &agent_id, conn_id);
}

fn record_activity(state: &AppState, agent_id: &str, conn_id: u64, last_db_touch: &mut i64) {
    state.agents.touch_session(agent_id, conn_id);
    let ts = now();
    if ts - *last_db_touch >= DB_TOUCH_INTERVAL_SECS {
        *last_db_touch = ts;
        let _ = agent_store::touch_agent_seen(&state.store, agent_id);
    }
}

fn cleanup_disconnect(state: &AppState, agent_id: &str, conn_id: u64) {
    let went_offline = state.agents.unregister_session(agent_id, conn_id);
    if went_offline {
        let _ = agent_store::touch_agent_seen(&state.store, agent_id);
        let _ = agent_store::mark_agent_printers_offline(&state.store, agent_id, "代理已离线");
    }
}

fn infer_agent_device_transports(
    state: &AppState,
    agent_id: &str,
) -> HashMap<String, (Option<String>, Option<TransportKind>)> {
    let mut map = HashMap::new();
    if let Ok(printers) = agent_store::printers_for_agent(&state.store, agent_id) {
        for p in printers {
            if let Ok(ep) = p.config.endpoint.parse::<AgentEndpoint>() {
                map.insert(
                    ep.device_key.clone(),
                    (Some(p.id.clone()), Some(ep.transport)),
                );
                map.insert(
                    ep.device_key.to_ascii_uppercase(),
                    (Some(p.id), Some(ep.transport)),
                );
            }
        }
    }
    if let Ok(manual_bt) = channel_links::manual_bt_map_for_agent(&state.store, agent_id) {
        for (bt_key, pid) in manual_bt {
            map.entry(bt_key.clone())
                .or_insert_with(|| (Some(pid.clone()), Some(TransportKind::BtClassic)));
            map.entry(bt_key.to_ascii_uppercase())
                .or_insert_with(|| (Some(pid), Some(TransportKind::BtClassic)));
        }
    }
    map
}

fn handle_inbound_envelope(state: &AppState, agent_id: &str, conn_id: u64, env: Envelope) {
    let req_id = env.req_id;
    match env.payload {
        MessageBody::AgentInventory(inv) => {
            AgentHub::apply_inventory(state, agent_id, conn_id, inv);
        }
        MessageBody::AgentSelectionSnapshot(snap) => {
            AgentHub::apply_selection_snapshot(state, agent_id, conn_id, snap);
        }
        MessageBody::AgentDeviceEvent(ev) => {
            AgentHub::apply_device_event(state, agent_id, conn_id, ev);
        }
        MessageBody::AgentCapabilities(caps) => {
            state.agents.update_capabilities(agent_id, conn_id, caps);
        }
        MessageBody::JobProgress(progress) => {
            state.agents.deliver_job_progress(progress);
        }
        MessageBody::JobResult(result) => {
            let outcome_fallback = RecentJobOutcome {
                job_id: result.job_id.clone(),
                transport: None,
                device_key: result.device_key.clone(),
                outcome: result.outcome,
                confirmed_pages: result.confirmed_pages,
                transmitted_pages: result.transmitted_pages,
                total_pages: result.total_pages,
                message: result.message.clone(),
                final_raw_status_b64: result.final_raw_status_b64.clone(),
                finished_at: now(),
            };
            if state.agents.deliver_job_result(agent_id, result) {
                let _ = agent_store::record_reconnected_job_outcome(
                    &state.store,
                    agent_id,
                    &outcome_fallback,
                );
            }
        }
        body @ (MessageBody::DeviceProbeResult(_)
        | MessageBody::DeviceTapeFeedResult(_)
        | MessageBody::DeviceSettingsResult(_)
        | MessageBody::DeviceSwitchEditorLiteResult(_)
        | MessageBody::DeviceCancelResult(_)
        | MessageBody::AgentUninstallResult(_)
        | MessageBody::WifiSetCredentialResult(_)
        | MessageBody::WifiClearCredentialResult(_)
        | MessageBody::WifiScanResult(_)
        | MessageBody::WifiDisconnectResult(_)
        | MessageBody::Error(_)) => {
            state.agents.deliver_response(req_id.as_deref(), body);
        }
        _ => {}
    }
}

async fn next_text_envelope(
    rx: &mut futures_util::stream::SplitStream<ServerWs>,
) -> Result<Option<Envelope>, ()> {
    while let Some(frame) = rx.next().await {
        match frame {
            Ok(Message::Text(text)) => {
                let env = serde_json::from_str::<Envelope>(text.as_str()).map_err(|_| ())?;
                return Ok(Some(env));
            }
            Ok(Message::Ping(_)) | Ok(Message::Pong(_)) | Ok(Message::Frame(_)) => continue,
            Ok(Message::Close(_)) | Err(_) => return Ok(None),
            Ok(Message::Binary(_)) => return Err(()),
        }
    }
    Ok(None)
}
