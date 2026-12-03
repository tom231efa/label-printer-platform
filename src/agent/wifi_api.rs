//! Authenticated admin HTTP endpoints for managing local-agent Wi-Fi Direct (SoftAP) devices:
//! setting/clearing credentials (passphrase forwarded over authenticated agent WebSocket only,
//! never stored in SQLite, audit logs, or responses), on-demand scanning, and disconnecting idle
//! sticky links.

#[path = "wifi_api_helpers.rs"]
mod helpers;

use self::helpers::{
    SetWifiCredentialInput, WifiDisconnectInput, WifiScanInput, allows_empty_password_for_model,
    infer_from_ssid, map_transport_err, map_wifi_rpc_error, parse_optional_json,
    require_wifi_direct_agent, resolve_verified_model, validate_explicit_model,
    validate_optional_bssid, validate_passphrase_format, validate_ssid,
};
use crate::{
    AppState,
    agent::{
        channels, is_agent_wifi_direct_model, reconcile, store as agent_store,
        wifi_direct_identifier,
    },
    error::{ApiResult, AppError},
    models::{self, Model, WifiDirectPasswordPolicy},
};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, post},
};
use lp_agent_proto::{
    AgentEndpoint, IdentificationConfidence, MessageBody, ReportedDevice, SecretPassphrase,
    TransportKind, WifiClearCredentialRequest, WifiCredentialState, WifiDirectDeviceMeta,
    WifiDisconnectRequest, WifiScanRequest, WifiSecurityKind, WifiSetCredentialRequest,
    build_wifi_direct_device_key,
};
use serde_json::{Value, json};
use std::{collections::HashSet, time::Duration};

const WIFI_CREDENTIAL_VERIFY_TIMEOUT: Duration = Duration::from_secs(35);
const WIFI_CREDENTIAL_SAVE_TIMEOUT: Duration = Duration::from_secs(15);
const WIFI_SCAN_RPC_TIMEOUT: Duration = Duration::from_secs(20);
const WIFI_CONTROL_RPC_TIMEOUT: Duration = Duration::from_secs(15);

/// Admin Wi-Fi Direct routes mounted under the authenticated `/api` router.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/agents/{id}/wifi-direct/credential",
            post(set_wifi_credential),
        )
        .route(
            "/agents/{id}/wifi-direct/credential/{device_key}",
            delete(clear_wifi_credential),
        )
        .route("/agents/{id}/wifi-direct/scan", post(scan_wifi_direct))
        .route(
            "/agents/{id}/wifi-direct/disconnect",
            post(disconnect_wifi_direct),
        )
}

struct CredentialSubmitParams {
    agent_id: String,
    conn_id: u64,
    device_key: String,
    ssid: String,
    bssid: Option<String>,
    password: SecretPassphrase,
    adapter: Option<String>,
    model_hint: Option<&'static Model>,
    verify: bool,
    custom_ssid: bool,
}

async fn submit_wifi_credential(
    s: &AppState,
    params: CredentialSubmitParams,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let existing = s.agents.reported_device(
        &params.agent_id,
        TransportKind::WifiDirect,
        &params.device_key,
    );
    let existing_adapter_id = existing.as_ref().and_then(|d| d.adapter_id.clone());
    // Snapshot registered printer IDs before verification so concurrent AgentDeviceEvent::Updated
    // auto-registration cannot flip a first-time registration from 201 Created to 200 OK.
    let pre_existing_printer_ids: HashSet<String> = if params.verify {
        agent_store::printers_for_agent(&s.store, &params.agent_id)
            .unwrap_or_default()
            .into_iter()
            .map(|p| p.id)
            .collect()
    } else {
        HashSet::new()
    };
    let _slot_guard = if params.verify {
        s.agents
            .acquire_manual_op_slot(
                &params.agent_id,
                None,
                &params.device_key,
                TransportKind::WifiDirect,
                existing_adapter_id.as_deref(),
            )
            .await
            .map_err(|_| AppError::conflict("代理繁忙"))?
    } else {
        None
    };

    let req = WifiSetCredentialRequest {
        device_key: params.device_key.clone(),
        ssid: params.ssid.clone(),
        password: params.password,
        adapter: params.adapter.clone(),
        model: params.model_hint.map(|m| m.name.to_owned()),
        verify: params.verify,
    };
    let timeout = if params.verify {
        WIFI_CREDENTIAL_VERIFY_TIMEOUT
    } else {
        WIFI_CREDENTIAL_SAVE_TIMEOUT
    };
    let reply = s
        .agents
        .send_request(
            &params.agent_id,
            MessageBody::WifiSetCredential(req),
            timeout,
        )
        .await
        .map_err(map_transport_err)?;

    let res = match reply {
        MessageBody::WifiSetCredentialResult(r) => r,
        MessageBody::Error(e) => {
            return Err(map_wifi_rpc_error(
                Some(e.code),
                s.agents.wifi_direct_status(&params.agent_id),
            ));
        }
        _ => return Err(AppError::conflict("代理响应无效")),
    };

    let effective_key = {
        let candidate = res.device_key.trim();
        if !candidate.is_empty()
            && AgentEndpoint::new(&params.agent_id, TransportKind::WifiDirect, candidate).is_ok()
        {
            candidate.to_owned()
        } else {
            params.device_key.clone()
        }
    };

    if !res.ok {
        if let Some(cred_state) = res.credential_state {
            s.agents.update_wifi_direct_credential_state(
                &params.agent_id,
                &effective_key,
                cred_state,
                Some(false),
            );
        }
        return Err(map_wifi_rpc_error(
            res.error_code,
            s.agents.wifi_direct_status(&params.agent_id),
        ));
    }

    let _ = s.store.record_audit(
        "agent.wifi_credential_set",
        &params.agent_id,
        &format!("配置无线直连密码（{effective_key}）"),
    );
    if let Some(cred_state) = res.credential_state {
        s.agents.update_wifi_direct_credential_state(
            &params.agent_id,
            &effective_key,
            cred_state,
            params.verify.then_some(true),
        );
    }

    let mut created_new = false;
    let mut printer_view = Value::Null;
    if params.verify
        && let Some(confirmed_model) = resolve_verified_model(
            params.adapter.as_deref(),
            res.verified_model.as_deref(),
            params.model_hint,
        )
    {
        let latest_existing = s
            .agents
            .reported_device(&params.agent_id, TransportKind::WifiDirect, &effective_key)
            .or(existing);
        let latest_adapter_id = latest_existing
            .as_ref()
            .and_then(|d| d.adapter_id.as_deref())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
            .or(existing_adapter_id);
        let existing_meta = latest_existing
            .as_ref()
            .and_then(|d| d.wifi_direct.as_ref());
        let security = existing_meta.map(|m| m.security).unwrap_or_else(|| {
            if wifi_direct_identifier(confirmed_model)
                .is_some_and(|w| w.default_password_policy == WifiDirectPasswordPolicy::Open)
            {
                WifiSecurityKind::Open
            } else {
                WifiSecurityKind::Wpa2Psk
            }
        });
        let cred_state = res.credential_state.unwrap_or_else(|| {
            if security == WifiSecurityKind::Open {
                WifiCredentialState::NotRequired
            } else {
                WifiCredentialState::Configured
            }
        });
        let verified_dev = ReportedDevice {
            device_key: effective_key.clone(),
            transport: TransportKind::WifiDirect,
            online: true,
            vid: None,
            pid: None,
            ieee1284_mfg: None,
            ieee1284_mdl: None,
            serial: res
                .verified_serial
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
                .or_else(|| latest_existing.as_ref().and_then(|d| d.serial.clone())),
            port_path: None,
            adapter_id: latest_adapter_id,
            location_warning: None,
            manufacturer: Some(confirmed_model.manufacturer.to_owned()),
            model: Some(confirmed_model.name.to_owned()),
            adapter: Some(confirmed_model.adapter.to_owned()),
            protocol_family: latest_existing
                .as_ref()
                .and_then(|d| d.protocol_family.clone()),
            editor_lite: false,
            identification_confidence: IdentificationConfidence::Confirmed,
            wifi_direct: Some(WifiDirectDeviceMeta {
                ssid: params.ssid,
                bssid: params
                    .bssid
                    .or_else(|| existing_meta.and_then(|m| m.bssid.clone())),
                signal_percent: existing_meta.and_then(|m| m.signal_percent),
                security,
                credential_state: cred_state,
                connected: true,
                custom_ssid: params.custom_ssid || existing_meta.is_some_and(|m| m.custom_ssid),
            }),
        };
        if let Some((printer, created)) = reconcile::reconcile_verified_wifi_direct(
            s,
            &params.agent_id,
            params.conn_id,
            verified_dev,
        ) {
            created_new = created || !pre_existing_printer_ids.contains(&printer.id);
            let latest = s.store.printer(&printer.id)?.unwrap_or(printer);
            printer_view =
                channels::enrich_printer_view(s, &latest, crate::supplies::with_look(&latest));
        }
    }

    let status = if created_new {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((
        status,
        Json(json!({
            "ok": true,
            "device_key": effective_key,
            "credential_state": res.credential_state,
            "verified_model": res.verified_model,
            "verified_serial": res.verified_serial,
            "created": created_new,
            "printer": printer_view,
        })),
    ))
}

async fn set_wifi_credential(
    State(s): State<AppState>,
    Path(agent_id): Path<String>,
    Json(input): Json<SetWifiCredentialInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let conn_id = require_wifi_direct_agent(&s, &agent_id)?;
    validate_passphrase_format(&input.password)?;
    let bssid = validate_optional_bssid(input.bssid.as_deref())?;
    let explicit_model = validate_explicit_model(input.adapter.as_deref(), input.model.as_deref())?;

    let existing_by_key = match input
        .device_key
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty())
    {
        Some(key) => {
            AgentEndpoint::new(&agent_id, TransportKind::WifiDirect, key)
                .map_err(|_| AppError::bad("设备标识无效"))?;
            Some((
                key.to_owned(),
                s.agents
                    .reported_device(&agent_id, TransportKind::WifiDirect, key),
            ))
        }
        None => None,
    };

    let ssid = match input.ssid.as_deref() {
        Some(raw) => validate_ssid(raw)?,
        None => {
            let from_session = existing_by_key
                .as_ref()
                .and_then(|(_, dev)| dev.as_ref())
                .and_then(|d| d.wifi_direct.as_ref())
                .map(|wd| wd.ssid.as_str())
                .ok_or_else(|| AppError::bad("无线网络名称不能为空"))?;
            validate_ssid(from_session)?
        }
    };

    let (device_key, existing_dev) = match existing_by_key {
        Some((k, dev)) => (k, dev),
        None => {
            let derived = build_wifi_direct_device_key(bssid.as_deref(), &ssid)
                .ok_or_else(|| AppError::bad("无线网络名称无效"))?;
            AgentEndpoint::new(&agent_id, TransportKind::WifiDirect, &derived)
                .map_err(|_| AppError::bad("设备标识无效"))?;
            let dev = s
                .agents
                .reported_device(&agent_id, TransportKind::WifiDirect, &derived);
            (derived, dev)
        }
    };

    let (inferred_adapter, inferred_model, matched_catalog) = infer_from_ssid(&ssid);
    let session_model = existing_dev
        .as_ref()
        .and_then(|d| d.adapter.as_deref().zip(d.model.as_deref()))
        .and_then(|(a, m)| models::find(a, m))
        .filter(|m| is_agent_wifi_direct_model(m));
    let model_hint = explicit_model.or(session_model).or(inferred_model);
    let adapter = model_hint
        .map(|m| m.adapter.to_owned())
        .or_else(|| existing_dev.as_ref().and_then(|d| d.adapter.clone()))
        .or(inferred_adapter);

    let allow_empty_password = match existing_dev
        .as_ref()
        .and_then(|d| d.wifi_direct.as_ref())
        .map(|wd| wd.credential_state)
    {
        Some(WifiCredentialState::NotRequired | WifiCredentialState::FactoryDefaultAvailable) => {
            true
        }
        Some(
            WifiCredentialState::Required
            | WifiCredentialState::AuthFailed
            | WifiCredentialState::Configured,
        ) => false,
        None => allows_empty_password_for_model(model_hint, &ssid),
    };
    if input.password.is_empty() && !allow_empty_password {
        return Err(AppError::bad("请输入设备连接密码"));
    }

    submit_wifi_credential(
        &s,
        CredentialSubmitParams {
            agent_id,
            conn_id,
            device_key,
            ssid,
            bssid,
            password: input.password,
            adapter,
            model_hint,
            verify: input.verify,
            custom_ssid: !matched_catalog,
        },
    )
    .await
}

async fn clear_wifi_credential(
    State(s): State<AppState>,
    Path((agent_id, raw_device_key)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let _conn_id = require_wifi_direct_agent(&s, &agent_id)?;
    let device_key = raw_device_key.trim().to_owned();
    AgentEndpoint::new(&agent_id, TransportKind::WifiDirect, &device_key)
        .map_err(|_| AppError::bad("设备标识无效"))?;

    let known_ssid = s
        .agents
        .reported_device(&agent_id, TransportKind::WifiDirect, &device_key)
        .and_then(|d| d.wifi_direct.map(|wd| wd.ssid))
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| AppError::bad("缺少设备无线网络名称"))?;
    let reply = s
        .agents
        .send_request(
            &agent_id,
            MessageBody::WifiClearCredential(WifiClearCredentialRequest {
                device_key: device_key.clone(),
                ssid: known_ssid,
            }),
            WIFI_CONTROL_RPC_TIMEOUT,
        )
        .await
        .map_err(map_transport_err)?;

    let res = match reply {
        MessageBody::WifiClearCredentialResult(r) => r,
        MessageBody::Error(e) => {
            return Err(map_wifi_rpc_error(
                Some(e.code),
                s.agents.wifi_direct_status(&agent_id),
            ));
        }
        _ => return Err(AppError::conflict("代理响应无效")),
    };
    if !res.ok {
        return Err(map_wifi_rpc_error(
            res.error_code,
            s.agents.wifi_direct_status(&agent_id),
        ));
    }

    let next_state = s
        .agents
        .reported_device(&agent_id, TransportKind::WifiDirect, &device_key)
        .and_then(|d| d.adapter.zip(d.model))
        .and_then(|(a, m)| models::find(&a, &m))
        .and_then(wifi_direct_identifier)
        .map(|wd| match wd.default_password_policy {
            WifiDirectPasswordPolicy::Open => WifiCredentialState::NotRequired,
            WifiDirectPasswordPolicy::FixedOnce
            | WifiDirectPasswordPolicy::BrotherPrefixSerial5Once => {
                WifiCredentialState::FactoryDefaultAvailable
            }
            WifiDirectPasswordPolicy::UserRequired => WifiCredentialState::Required,
        })
        .unwrap_or(WifiCredentialState::Required);
    s.agents
        .update_wifi_direct_credential_state(&agent_id, &device_key, next_state, Some(false));
    let _ = s.store.record_audit(
        "agent.wifi_credential_cleared",
        &agent_id,
        &format!("清除无线直连密码（{device_key}）"),
    );
    Ok(Json(json!({
        "ok": true,
        "device_key": device_key,
    })))
}

async fn scan_wifi_direct(
    State(s): State<AppState>,
    Path(agent_id): Path<String>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let conn_id = require_wifi_direct_agent(&s, &agent_id)?;
    let input: WifiScanInput = parse_optional_json(&body)?;

    let _slot_guard = s
        .agents
        .acquire_manual_op_slot(
            &agent_id,
            None,
            "wifi-scan",
            TransportKind::WifiDirect,
            None,
        )
        .await
        .map_err(|_| AppError::conflict("代理繁忙"))?;

    let reply = s
        .agents
        .send_request(
            &agent_id,
            MessageBody::WifiScan(WifiScanRequest {
                include_unrecognized: input.include_unrecognized,
            }),
            WIFI_SCAN_RPC_TIMEOUT,
        )
        .await
        .map_err(map_transport_err)?;

    let res = match reply {
        MessageBody::WifiScanResult(r) => r,
        MessageBody::Error(e) => {
            return Err(map_wifi_rpc_error(
                Some(e.code),
                s.agents.wifi_direct_status(&agent_id),
            ));
        }
        _ => return Err(AppError::conflict("代理响应无效")),
    };

    s.agents.set_wifi_direct_status(&agent_id, res.host_status);
    if !res.ok {
        return Err(map_wifi_rpc_error(res.error_code, res.host_status));
    }

    reconcile::reconcile_wifi_direct_scan(&s, &agent_id, conn_id, &res.devices);
    Ok(Json(json!({
        "ok": true,
        "host_status": res.host_status,
        "devices": res.devices,
        "unrecognized_ssids": res.unrecognized_ssids,
    })))
}

async fn disconnect_wifi_direct(
    State(s): State<AppState>,
    Path(agent_id): Path<String>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let _conn_id = require_wifi_direct_agent(&s, &agent_id)?;
    let input: WifiDisconnectInput = parse_optional_json(&body)?;

    let device_key = input
        .device_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::bad("缺少设备标识"))?
        .to_owned();
    AgentEndpoint::new(&agent_id, TransportKind::WifiDirect, &device_key)
        .map_err(|_| AppError::bad("设备标识无效"))?;
    let adapter_id = match input
        .adapter_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(aid) => {
            if aid.len() > 128 || aid.chars().any(char::is_control) {
                return Err(AppError::bad("参数格式无效"));
            }
            Some(aid.to_owned())
        }
        None => None,
    };

    let known_ssid = input
        .ssid
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .or_else(|| {
            s.agents
                .reported_device(&agent_id, TransportKind::WifiDirect, &device_key)
                .and_then(|d| d.wifi_direct.map(|wd| wd.ssid))
                .filter(|s| !s.trim().is_empty())
        })
        .ok_or_else(|| AppError::bad("缺少设备无线网络名称"))?;
    let reply = s
        .agents
        .send_request(
            &agent_id,
            MessageBody::WifiDisconnect(WifiDisconnectRequest {
                device_key: device_key.clone(),
                adapter_id: adapter_id.clone(),
                ssid: known_ssid,
            }),
            WIFI_CONTROL_RPC_TIMEOUT,
        )
        .await
        .map_err(map_transport_err)?;

    let res = match reply {
        MessageBody::WifiDisconnectResult(r) => r,
        MessageBody::Error(e) => {
            return Err(map_wifi_rpc_error(
                Some(e.code),
                s.agents.wifi_direct_status(&agent_id),
            ));
        }
        _ => return Err(AppError::conflict("代理响应无效")),
    };
    if !res.ok {
        return Err(map_wifi_rpc_error(
            res.error_code,
            s.agents.wifi_direct_status(&agent_id),
        ));
    }

    s.agents
        .mark_wifi_direct_disconnected(&agent_id, Some(&device_key), adapter_id.as_deref());
    let _ = s.store.record_audit(
        "agent.wifi_disconnected",
        &agent_id,
        &format!("断开无线直连（{device_key}）"),
    );
    Ok(Json(json!({ "ok": true })))
}
