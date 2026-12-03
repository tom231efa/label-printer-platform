//! Wi-Fi Direct credential set/clear and disconnect RPC handlers.

use super::helpers::build_or_update_candidate_device;
use crate::{
    agent_info, agent_warn,
    session::{
        DeviceManager,
        wifi_identity_commit::{
            WifiIdentityCommitRequest, check_existing_wifi_anchors_for_setup,
            commit_verified_wifi_identity,
        },
        wifi_ops::{identity_from_identified, run_protocol_probe_on_lease},
    },
    wifi::{
        WifiError,
        pool::{WifiAcquirePurpose, WifiAcquireRequest},
    },
};
use lp_agent_proto::{
    ErrorCode, TransportKind, WifiClearCredentialRequest, WifiClearCredentialResult,
    WifiCredentialState, WifiDisconnectRequest, WifiDisconnectResult, WifiSecurityKind,
    WifiSetCredentialRequest, WifiSetCredentialResult,
};

/// Handles `wifi.set_credential`: optionally connects and verifies model + serial live over the
/// SoftAP link before persisting the passphrase locally in `WifiSecretStore`.
pub(crate) async fn set_wifi_credential(
    manager: &DeviceManager,
    req: &WifiSetCredentialRequest,
) -> WifiSetCredentialResult {
    let device_key = req.device_key.trim();
    let ssid = req.ssid.as_str();
    if device_key.is_empty() || ssid.trim().is_empty() {
        return WifiSetCredentialResult {
            device_key: req.device_key.clone(),
            ok: false,
            credential_state: None,
            verified_model: None,
            verified_serial: None,
            error_code: Some(ErrorCode::InvalidRequest),
            error_message: Some("设备标识和无线网络名称不能为空".into()),
        };
    }
    if !manager.has_wifi_direct() {
        return WifiSetCredentialResult {
            device_key: device_key.to_owned(),
            ok: false,
            credential_state: None,
            verified_model: None,
            verified_serial: None,
            error_code: Some(ErrorCode::UnsupportedOperation),
            error_message: Some("当前系统暂不支持无线直连".into()),
        };
    }
    if !manager.check_device_selected("wifi.set_credential", TransportKind::WifiDirect, device_key)
    {
        return WifiSetCredentialResult {
            device_key: device_key.to_owned(),
            ok: false,
            credential_state: None,
            verified_model: None,
            verified_serial: None,
            error_code: Some(ErrorCode::DeviceNotSelected),
            error_message: Some("设备未选中".into()),
        };
    }
    if let Err((code, msg)) =
        manager.verify_wifi_identity_binding("wifi.set_credential", device_key, ssid, true)
    {
        return WifiSetCredentialResult {
            device_key: device_key.to_owned(),
            ok: false,
            credential_state: None,
            verified_model: None,
            verified_serial: None,
            error_code: Some(code),
            error_message: Some(msg),
        };
    }

    let catalog = manager.catalog().current();
    let pool = manager.wifi_pool();
    if let Err(err) = pool.secrets().ensure_writable() {
        return WifiSetCredentialResult {
            device_key: device_key.to_owned(),
            ok: false,
            credential_state: None,
            verified_model: None,
            verified_serial: None,
            error_code: Some(ErrorCode::InternalError),
            error_message: Some(err.to_string()),
        };
    }
    let initial_security = if req.password.is_empty() {
        WifiSecurityKind::Unknown
    } else {
        WifiSecurityKind::Wpa2Psk
    };
    let mut candidate =
        match build_or_update_candidate_device(manager, &catalog, req, initial_security) {
            Ok(dev) => dev,
            Err((code, msg)) => {
                return WifiSetCredentialResult {
                    device_key: device_key.to_owned(),
                    ok: false,
                    credential_state: None,
                    verified_model: None,
                    verified_serial: None,
                    error_code: Some(code),
                    error_message: Some(msg),
                };
            }
        };
    if candidate.security == WifiSecurityKind::Unknown {
        candidate.security = match candidate.wifi_rule() {
            Some(r) if !r.requires_passphrase() => WifiSecurityKind::Open,
            Some(_) => WifiSecurityKind::Wpa2Psk,
            None => WifiSecurityKind::Open,
        };
    }

    let explicit_pass = (!req.password.is_empty()).then_some(&req.password);

    if req.verify {
        let acquire_security = if explicit_pass.is_some() {
            WifiSecurityKind::Wpa2Psk
        } else {
            candidate.security
        };
        let bssid_attempts: Vec<Option<String>> = if candidate.bssid.is_some() {
            vec![candidate.bssid.clone()]
        } else {
            let pending = manager
                .wifi_state()
                .lock()
                .expect("wifi state lock poisoned")
                .pending_bssid_candidates(device_key);
            if pending.is_empty() {
                vec![None]
            } else {
                pending.into_iter().map(Some).collect()
            }
        };
        let total_attempts = bssid_attempts.len();
        let mut last_err: Option<(ErrorCode, String, Option<WifiCredentialState>)> = None;

        for (idx, try_bssid) in bssid_attempts.into_iter().enumerate() {
            let is_last = idx + 1 >= total_attempts;
            let mut guard = match crate::session::wifi_verify::acquire_with_permit_cancellation(
                pool,
                WifiAcquireRequest {
                    device_key,
                    ssid,
                    bssid: try_bssid.as_deref(),
                    security: acquire_security,
                    catalog_rule: candidate.wifi_rule(),
                    explicit_passphrase: explicit_pass,
                    purpose: WifiAcquirePurpose::InteractiveOp,
                    connect_timeout: None,
                },
            )
            .await
            {
                Ok(g) => g,
                Err(err) => {
                    let cred_state = if matches!(err, WifiError::AuthFailed(_)) {
                        WifiCredentialState::AuthFailed
                    } else {
                        pool.credential_state(
                            device_key,
                            ssid,
                            candidate.wifi_rule(),
                            acquire_security,
                        )
                    };
                    if is_last || !matches!(err, WifiError::SsidNotFound(_)) {
                        return WifiSetCredentialResult {
                            device_key: device_key.to_owned(),
                            ok: false,
                            credential_state: Some(cred_state),
                            verified_model: None,
                            verified_serial: None,
                            error_code: Some(err.to_error_code()),
                            error_message: Some(err.to_string()),
                        };
                    }
                    last_err = Some((err.to_error_code(), err.to_string(), Some(cred_state)));
                    continue;
                }
            };

            let lease_bssid = guard.lease().bssid.clone();
            let slot = manager.slot_for(TransportKind::WifiDirect, device_key);
            let (probe_res, live_serial) = run_protocol_probe_on_lease(
                manager,
                guard.lease(),
                guard.permit(),
                &candidate,
                &catalog,
                &slot,
                None,
                manager.config().default_probe_timeout,
            )
            .await;
            let verify_permit = guard.permit().clone();
            let pre_check_mismatch = if probe_res.ok {
                let mut pre_id = identity_from_identified(&candidate);
                if pre_id.bssid.is_none() {
                    pre_id.bssid = lease_bssid.clone();
                }
                if let Some(ref hint) = probe_res.model_hint {
                    pre_id.model = Some(hint.clone());
                }
                pre_id.serial = live_serial.clone();
                pre_id.confirmed = true;
                check_existing_wifi_anchors_for_setup(manager, device_key, ssid, &pre_id).is_err()
            } else {
                false
            };
            if verify_permit.check().is_err()
                || pre_check_mismatch
                || (!probe_res.ok && probe_res.error_code == Some(ErrorCode::DeviceDetached))
            {
                guard.mark_link_broken();
            }
            let finish_res = guard.finish_checked().await;

            if let Err(err) = verify_permit.check().and(finish_res) {
                let cred_state = pool.credential_state(
                    device_key,
                    ssid,
                    candidate.wifi_rule(),
                    acquire_security,
                );
                return WifiSetCredentialResult {
                    device_key: device_key.to_owned(),
                    ok: false,
                    credential_state: Some(cred_state),
                    verified_model: None,
                    verified_serial: None,
                    error_code: Some(err.to_error_code()),
                    error_message: Some(err.to_string()),
                };
            }

            if !probe_res.ok {
                let cred_state = pool.credential_state(
                    device_key,
                    ssid,
                    candidate.wifi_rule(),
                    acquire_security,
                );
                last_err = Some((
                    probe_res.error_code.unwrap_or(ErrorCode::DeviceIoError),
                    probe_res
                        .error_message
                        .unwrap_or_else(|| "设备通信验证失败".into()),
                    Some(cred_state),
                ));
                if !is_last {
                    continue;
                }
                break;
            }

            let mut prospective = candidate.clone();
            let raw_model_hint = probe_res.model_hint.clone();
            let resolved_model = raw_model_hint
                .clone()
                .or_else(|| prospective.catalog_model.as_ref().map(|m| m.model.clone()));
            let resolved_serial = live_serial.clone().or_else(|| prospective.serial.clone());
            if prospective.bssid.is_none() && lease_bssid.is_some() {
                prospective.bssid = lease_bssid.clone();
            }
            if let Some(ref hint) = resolved_model
                && let Some(model) = catalog
                    .models
                    .iter()
                    .find(|m| m.wifi_direct.is_some() && m.model.eq_ignore_ascii_case(hint))
                    .cloned()
            {
                prospective = prospective.with_confirmed_model(model, resolved_serial.clone());
            } else if let Some(ref sn) = resolved_serial {
                prospective.serial = Some(sn.clone());
            }

            let mut identity = identity_from_identified(&prospective);
            if let Some(hint) = raw_model_hint {
                identity.model = Some(hint);
            }
            // Use live probed serial directly so anchor checks catch mismatches or missing serial
            // proof when binding a new BSSID without being masked by cached candidate fields.
            identity.serial = live_serial.clone();

            match commit_verified_wifi_identity(
                manager,
                WifiIdentityCommitRequest {
                    device_key,
                    ssid,
                    passphrase: (!req.password.is_empty()).then(|| req.password.clone()),
                    identity,
                    only_if_secret_present: false,
                    require_serial_proof_for_new_bssid: true,
                },
            ) {
                Ok(()) => {
                    let final_state = pool.credential_state(
                        device_key,
                        ssid,
                        prospective.wifi_rule(),
                        prospective.security,
                    );
                    {
                        let mut st = manager
                            .wifi_state()
                            .lock()
                            .expect("wifi state lock poisoned");
                        let verified_bssid = prospective.bssid.clone();
                        st.upsert_device(prospective, false, true);
                        st.record_live_verification(
                            crate::session::wifi_ops::LiveWifiVerificationProof::from_verified_live_probe(
                                device_key,
                                ssid,
                                verified_bssid,
                            ),
                        );
                    }
                    agent_info!(
                        "wifi",
                        "无线直连凭据已更新 device={} ssid={} verified=true model={} serial={}",
                        device_key,
                        ssid,
                        resolved_model.as_deref().unwrap_or("-"),
                        resolved_serial.as_deref().unwrap_or("-")
                    );
                    return WifiSetCredentialResult {
                        device_key: device_key.to_owned(),
                        ok: true,
                        credential_state: Some(final_state),
                        verified_model: resolved_model,
                        verified_serial: resolved_serial,
                        error_code: None,
                        error_message: None,
                    };
                }
                Err((ErrorCode::ModelMismatch, msg)) => {
                    let _ = pool.disconnect(Some(device_key), None).await;
                    agent_warn!(
                        "wifi",
                        "无线直连验证身份与记录冲突，拒绝保存凭据 device={} ssid={}",
                        device_key,
                        ssid
                    );
                    if candidate.bssid.is_none()
                        && let Some(bad_bssid) = try_bssid.as_deref().or(lease_bssid.as_deref())
                    {
                        manager
                            .wifi_state()
                            .lock()
                            .expect("wifi state lock poisoned")
                            .mark_bssid_candidate_rejected(device_key, bad_bssid);
                    }
                    let cred_state = pool.credential_state(
                        device_key,
                        ssid,
                        candidate.wifi_rule(),
                        acquire_security,
                    );
                    last_err = Some((ErrorCode::ModelMismatch, msg, Some(cred_state)));
                    if !is_last {
                        continue;
                    }
                    break;
                }
                Err((code, msg)) => {
                    agent_warn!(
                        "wifi",
                        "持久化无线直连凭据与身份失败 device={} reason={msg}",
                        device_key
                    );
                    return WifiSetCredentialResult {
                        device_key: device_key.to_owned(),
                        ok: false,
                        credential_state: None,
                        verified_model: None,
                        verified_serial: None,
                        error_code: Some(code),
                        error_message: Some(msg),
                    };
                }
            }
        }

        let (code, msg, cred_state) = last_err.unwrap_or_else(|| {
            (
                ErrorCode::DeviceIoError,
                "设备通信验证失败".into(),
                Some(pool.credential_state(
                    device_key,
                    ssid,
                    candidate.wifi_rule(),
                    acquire_security,
                )),
            )
        });
        if code == ErrorCode::ModelMismatch {
            manager
                .wifi_state()
                .lock()
                .expect("wifi state lock poisoned")
                .downgrade_to_unconfirmed(device_key);
        }
        return WifiSetCredentialResult {
            device_key: device_key.to_owned(),
            ok: false,
            credential_state: cred_state,
            verified_model: None,
            verified_serial: None,
            error_code: Some(code),
            error_message: Some(msg),
        };
    }

    let verified_model = candidate.catalog_model.as_ref().map(|m| m.model.clone());
    let verified_serial = candidate.serial.clone();
    let mut identity = identity_from_identified(&candidate);
    identity.confirmed = false;
    if let Err((code, msg)) = commit_verified_wifi_identity(
        manager,
        WifiIdentityCommitRequest {
            device_key,
            ssid,
            passphrase: (!req.password.is_empty()).then(|| req.password.clone()),
            identity,
            only_if_secret_present: false,
            require_serial_proof_for_new_bssid: false,
        },
    ) {
        agent_warn!(
            "wifi",
            "持久化无线直连凭据与身份失败 device={} reason={msg}",
            device_key
        );
        if code == ErrorCode::ModelMismatch {
            manager
                .wifi_state()
                .lock()
                .expect("wifi state lock poisoned")
                .downgrade_to_unconfirmed(device_key);
        }
        return WifiSetCredentialResult {
            device_key: device_key.to_owned(),
            ok: false,
            credential_state: None,
            verified_model: None,
            verified_serial: None,
            error_code: Some(code),
            error_message: Some(msg),
        };
    }

    let final_state =
        pool.credential_state(device_key, ssid, candidate.wifi_rule(), candidate.security);
    {
        let mut st = manager
            .wifi_state()
            .lock()
            .expect("wifi state lock poisoned");
        st.upsert_device(candidate, false, true);
        st.note_credential_updated_without_live_verify(device_key);
    }

    agent_info!(
        "wifi",
        "无线直连凭据已更新 device={} ssid={} verified=false model={} serial={}",
        device_key,
        ssid,
        verified_model.as_deref().unwrap_or("-"),
        verified_serial.as_deref().unwrap_or("-")
    );

    WifiSetCredentialResult {
        device_key: device_key.to_owned(),
        ok: true,
        credential_state: Some(final_state),
        verified_model,
        verified_serial,
        error_code: None,
        error_message: None,
    }
}

/// Handles `wifi.clear_credential`: requires both `device_key` and `ssid`, verifies identity
/// binding, disconnects any matching sticky association (refusing if actively printing), and
/// deletes the locally stored passphrase.
pub(crate) async fn clear_wifi_credential(
    manager: &DeviceManager,
    req: &WifiClearCredentialRequest,
) -> WifiClearCredentialResult {
    let device_key = req.device_key.trim();
    let ssid = req.ssid.as_str();
    if device_key.is_empty() || ssid.trim().is_empty() {
        return WifiClearCredentialResult {
            device_key: req.device_key.clone(),
            ok: false,
            error_code: Some(ErrorCode::InvalidRequest),
            error_message: Some("设备标识和无线网络名称不能为空".into()),
        };
    }
    if !manager.has_wifi_direct() {
        return WifiClearCredentialResult {
            device_key: device_key.to_owned(),
            ok: false,
            error_code: Some(ErrorCode::UnsupportedOperation),
            error_message: Some("当前系统暂不支持无线直连".into()),
        };
    }
    if !manager.check_device_selected(
        "wifi.clear_credential",
        TransportKind::WifiDirect,
        device_key,
    ) {
        return WifiClearCredentialResult {
            device_key: device_key.to_owned(),
            ok: false,
            error_code: Some(ErrorCode::DeviceNotSelected),
            error_message: Some("设备未选中".into()),
        };
    }
    if let Err((code, msg)) =
        manager.verify_wifi_identity_binding("wifi.clear_credential", device_key, ssid, true)
    {
        return WifiClearCredentialResult {
            device_key: device_key.to_owned(),
            ok: false,
            error_code: Some(code),
            error_message: Some(msg),
        };
    }

    let slot = manager.slot_for(TransportKind::WifiDirect, device_key);
    let Ok(_guard) = slot.lock.try_lock() else {
        return WifiClearCredentialResult {
            device_key: device_key.to_owned(),
            ok: false,
            error_code: Some(ErrorCode::DeviceBusyPrinting),
            error_message: Some("设备正在执行任务".into()),
        };
    };

    match manager
        .wifi_pool()
        .clear_credential_matching_ssid(device_key, ssid)
        .await
    {
        Ok(_) => {
            manager
                .wifi_state()
                .lock()
                .expect("wifi state lock poisoned")
                .unmark_registered(device_key);
            WifiClearCredentialResult {
                device_key: device_key.to_owned(),
                ok: true,
                error_code: None,
                error_message: None,
            }
        }
        Err(err) => WifiClearCredentialResult {
            device_key: device_key.to_owned(),
            ok: false,
            error_code: Some(err.to_error_code()),
            error_message: Some(err.to_string()),
        },
    }
}

/// Handles `wifi.disconnect`: requires both `device_key` and `ssid`, verifies selection and
/// identity binding, and releases matching sticky-idle connection(s), refusing if printing.
pub(crate) async fn disconnect_wifi(
    manager: &DeviceManager,
    req: &WifiDisconnectRequest,
) -> WifiDisconnectResult {
    let key = req.device_key.trim();
    let ssid = req.ssid.as_str();
    if key.is_empty() || ssid.trim().is_empty() {
        return WifiDisconnectResult {
            ok: false,
            error_code: Some(ErrorCode::InvalidRequest),
            error_message: Some("设备标识和无线网络名称不能为空".into()),
        };
    }
    if !manager.has_wifi_direct() {
        return WifiDisconnectResult {
            ok: false,
            error_code: Some(ErrorCode::UnsupportedOperation),
            error_message: Some("当前系统暂不支持无线直连".into()),
        };
    }
    if !manager.check_device_selected("wifi.disconnect", TransportKind::WifiDirect, key) {
        return WifiDisconnectResult {
            ok: false,
            error_code: Some(ErrorCode::DeviceNotSelected),
            error_message: Some("设备未选中".into()),
        };
    }
    if let Err((code, msg)) =
        manager.verify_wifi_identity_binding("wifi.disconnect", key, ssid, true)
    {
        return WifiDisconnectResult {
            ok: false,
            error_code: Some(code),
            error_message: Some(msg),
        };
    }

    match manager
        .wifi_pool()
        .disconnect_matching_ssid(key, req.adapter_id.as_deref(), ssid)
        .await
    {
        Ok(_) => WifiDisconnectResult {
            ok: true,
            error_code: None,
            error_message: None,
        },
        Err(err) => WifiDisconnectResult {
            ok: false,
            error_code: Some(err.to_error_code()),
            error_message: Some(err.to_string()),
        },
    }
}
