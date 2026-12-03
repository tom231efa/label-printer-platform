//! Live Wi-Fi Direct verification helpers shared by:
//! - B10 (`lp-agent setup` adding a Wi-Fi Direct printer by SSID): verifies connect + protocol
//!   probe WITHOUT writing `wifi_secrets.json` prematurely, returning a confirmed `ReportedDevice`
//!   plus a [`StagedWifiSecretUpdate`] for atomic commit.
//! - S4 (background daemon auto-verify): automatically verifies selected `Candidate` Wi-Fi Direct
//!   printers that already have a usable credential (saved password, open AP, or documented default
//!   password) so the platform auto-registers them without extra clicks on the Web UI.
//!
//! Both paths are strictly gated by the single revocable [`crate::wifi::permit::WifiPermitAuthority`]:
//! fresh uplink evidence and a revocable permit are required before touching any NIC (including when
//! scanning is blocked by `LocationPermissionDenied`), any mid-connect or mid-probe permit
//! revocation aborts immediately and runs guarded NIC cleanup, and neither path ever persists
//! identity or returns success after revocation.

use super::{
    wifi_identity_commit::{
        WifiIdentityCommitRequest, check_existing_wifi_anchors_for_setup,
        commit_verified_wifi_identity,
    },
    wifi_ops::{LiveWifiVerificationProof, run_protocol_probe_on_lease},
};
use crate::{
    agent_info, agent_warn,
    identify_wifi::{IdentifiedWifiDevice, build_custom_wifi_device, identify_wifi_by_ssid},
    session::DeviceManager,
    wifi::{
        WifiError,
        pool::{WifiAcquirePurpose, WifiAcquireRequest, WifiConnectionPool, WifiLeaseGuard},
        secrets::{StagedWifiSecretUpdate, WifiDeviceIdentity},
    },
};
use anyhow::{Result, bail};
use lp_agent_proto::{
    ErrorCode, IdentificationConfidence, ReportedDevice, ScannedWifiAp, SecretPassphrase,
    TransportKind, WifiCredentialState, WifiSecurityKind,
};

fn identity_from_identified(dev: &IdentifiedWifiDevice) -> WifiDeviceIdentity {
    WifiDeviceIdentity {
        adapter: Some(dev.adapter.clone()),
        model: dev.catalog_model.as_ref().map(|m| m.model.clone()),
        serial: dev.serial.clone(),
        custom_ssid: dev.custom_ssid,
        bssid: dev.bssid.clone(),
        security: Some(dev.security),
        confirmed: dev.confidence == IdentificationConfidence::Confirmed,
    }
}

/// Result of a live verify-only SSID check performed during `lp-agent setup`.
pub struct VerifiedWifiSetupDevice {
    pub reported: ReportedDevice,
    pub staged_update: StagedWifiSecretUpdate,
}

/// Outcome of one background auto-verification attempt for a selected Wi-Fi Direct candidate.
#[derive(Debug, Clone)]
pub enum AutoVerifyOutcome {
    /// Live connect + protocol probe succeeded and upgraded the device to `Confirmed`.
    Confirmed(ReportedDevice),
    /// Connecting failed authentication; caller should surface `AuthFailed` and pause until
    /// password or network identity changes.
    AuthFailed(ReportedDevice),
    /// Host uplink permit was unavailable or revoked mid-flight; caller must stop and wait for
    /// permit restoration before retrying (without advancing retry backoff).
    PermitRevoked,
    /// Transient failure (device lock busy, NIC busy, connect/DHCP timeout, generic probe or
    /// teardown error); caller should retry with bounded exponential backoff.
    RetryableFailure,
    /// Candidate is currently ineligible (unselected, already confirmed, no catalog model, or no
    /// usable credential).
    Ineligible,
}

fn is_permit_revocation_error(err: &WifiError) -> bool {
    matches!(
        err,
        WifiError::NotSupported
            | WifiError::WirelessUplinkDisabled
            | WifiError::UplinkUnknown
            | WifiError::NoDedicatedNic
            | WifiError::UserWifiBusy
            | WifiError::PermissionDenied(_)
            | WifiError::LocationPermissionDenied(_)
    )
}

/// Refreshes uplink evidence, acquires a revocable general permit BEFORE any NIC write, and runs
/// `pool.acquire(...)` concurrently with `wait_revoked()` so mid-connect permit revocation aborts
/// immediately and performs guarded cleanup of any abandoned secondary NIC.
pub(super) async fn acquire_with_permit_cancellation(
    pool: &WifiConnectionPool,
    req: WifiAcquireRequest<'_>,
) -> Result<WifiLeaseGuard, WifiError> {
    let _ = pool.assess_host().await?;
    let pre_permit = pool.issue_general_permit()?;
    let res = {
        let acquire_fut = pool.acquire(req);
        tokio::pin!(acquire_fut);
        tokio::select! {
            biased;
            err = pre_permit.wait_revoked() => Err(err),
            out = &mut acquire_fut => out,
        }
    };
    if res.is_err() && pre_permit.is_revoked() {
        let _ = pool.retry_dirty_cleanups_now().await;
    }
    res
}

impl DeviceManager {
    /// Connects to a Wi-Fi Direct printer by SSID, runs a live protocol probe to confirm model and
    /// serial number, and returns both the confirmed [`ReportedDevice`] and a
    /// [`StagedWifiSecretUpdate`] WITHOUT writing `wifi_secrets.json` to disk.
    pub async fn verify_wifi_device_without_saving(
        &self,
        ssid: &str,
        model_hint: Option<&str>,
        passphrase: Option<&SecretPassphrase>,
    ) -> Result<VerifiedWifiSetupDevice> {
        if ssid.trim().is_empty() || ssid.len() > 32 || ssid.chars().any(char::is_control) {
            bail!("无线名称无效");
        }
        if !self.has_wifi_direct() {
            bail!("当前系统暂不支持无线直连");
        }

        let catalog = self.catalog().current();
        let initial_security = if passphrase.is_some_and(|p| !p.is_empty()) {
            WifiSecurityKind::Wpa2Psk
        } else {
            WifiSecurityKind::Unknown
        };

        let mut candidate = if let Some(hint) = model_hint.map(str::trim).filter(|s| !s.is_empty())
        {
            let matched_model = catalog
                .models
                .iter()
                .find(|m| m.wifi_direct.is_some() && m.model.eq_ignore_ascii_case(hint))
                .ok_or_else(|| anyhow::anyhow!("不支持该无线直连机型：{hint}"))?;
            let ap = ScannedWifiAp {
                ssid: ssid.to_owned(),
                bssid: None,
                signal_percent: None,
                security: initial_security,
            };
            let mut dev = build_custom_wifi_device(
                &catalog,
                &ap,
                Some(&matched_model.adapter),
                Some(&matched_model.model),
            )
            .ok_or_else(|| anyhow::anyhow!("无法构造无线直连设备信息"))?;
            if let Ok(by_ssid) = identify_wifi_by_ssid(&catalog, ssid, None, initial_security)
                && by_ssid
                    .catalog_model
                    .as_ref()
                    .is_some_and(|m| m.model.eq_ignore_ascii_case(&matched_model.model))
            {
                dev.custom_ssid = false;
            }
            dev
        } else {
            match identify_wifi_by_ssid(&catalog, ssid, None, initial_security) {
                Ok(dev) if dev.catalog_model.is_some() => dev,
                Ok(_) => bail!("无法从名称唯一确定机型，请指定机型"),
                Err(_) => bail!("未从名称识别到机型，请指定机型"),
            }
        };

        if candidate.security == WifiSecurityKind::Unknown {
            candidate.security = match candidate.wifi_rule() {
                Some(r) if !r.requires_passphrase() => WifiSecurityKind::Open,
                Some(_) => WifiSecurityKind::Wpa2Psk,
                None => WifiSecurityKind::Open,
            };
        }

        let explicit_pass = passphrase.filter(|p| !p.is_empty());
        let acquire_security = if explicit_pass.is_some() {
            WifiSecurityKind::Wpa2Psk
        } else {
            candidate.security
        };

        let pool = self.wifi_pool();
        let mut guard = acquire_with_permit_cancellation(
            pool,
            WifiAcquireRequest {
                device_key: &candidate.device_key,
                ssid,
                bssid: candidate.bssid.as_deref(),
                security: acquire_security,
                catalog_rule: candidate.wifi_rule(),
                explicit_passphrase: explicit_pass,
                purpose: WifiAcquirePurpose::InteractiveOp,
                connect_timeout: None,
            },
        )
        .await
        .map_err(|err| anyhow::anyhow!("{err}"))?;

        let lease_bssid = guard.lease().bssid.clone();
        let slot = self.slot_for(TransportKind::WifiDirect, &candidate.device_key);
        let (probe_res, serial) = run_protocol_probe_on_lease(
            self,
            guard.lease(),
            guard.permit(),
            &candidate,
            &catalog,
            &slot,
            None,
            self.config().default_probe_timeout,
        )
        .await;
        // Complete teardown BEFORE re-checking permit generation so any revocation occurring after
        // the probe or during disconnect prevents reporting success or staging credentials.
        let verify_permit = guard.permit().clone();
        guard.mark_link_broken();
        let disconnect_res = guard.finish_checked().await;

        if let Err(err) = verify_permit.check() {
            bail!("{err}");
        }
        if let Err(err) = disconnect_res {
            bail!("{err}");
        }
        if !probe_res.ok {
            let reason = probe_res
                .error_message
                .unwrap_or_else(|| "设备通信验证失败".into());
            bail!("{reason}");
        }

        let raw_model_hint = probe_res.model_hint.clone();
        let verified_model_name = raw_model_hint
            .clone()
            .or_else(|| candidate.catalog_model.as_ref().map(|m| m.model.clone()));
        let verified_serial = serial.clone().or_else(|| candidate.serial.clone());
        if candidate.bssid.is_none() && lease_bssid.is_some() {
            candidate.bssid = lease_bssid;
        }
        if let Some(ref hint) = raw_model_hint {
            let Some(model) = catalog
                .models
                .iter()
                .find(|m| m.wifi_direct.is_some() && m.model.eq_ignore_ascii_case(hint))
                .cloned()
            else {
                bail!("设备身份与记录不符");
            };
            candidate = candidate.with_confirmed_model(model, verified_serial);
        } else if let Some(ref hint) = verified_model_name
            && let Some(model) = catalog
                .models
                .iter()
                .find(|m| m.wifi_direct.is_some() && m.model.eq_ignore_ascii_case(hint))
                .cloned()
        {
            candidate = candidate.with_confirmed_model(model, verified_serial);
        } else if let Some(model) = candidate.catalog_model.clone() {
            candidate = candidate.with_confirmed_model(model, verified_serial);
        } else {
            bail!("无法确认打印机机型");
        }

        let mut check_identity = identity_from_identified(&candidate);
        check_identity.serial = serial;
        if let Err((_, msg)) = check_existing_wifi_anchors_for_setup(
            self,
            &candidate.device_key,
            &candidate.ssid,
            &check_identity,
        ) {
            bail!("{msg}");
        }

        let cred_state = if explicit_pass.is_some() {
            WifiCredentialState::Configured
        } else if candidate.security == WifiSecurityKind::Open {
            WifiCredentialState::NotRequired
        } else {
            WifiCredentialState::FactoryDefaultAvailable
        };
        let reported = candidate.to_reported_device(true, false, None, cred_state);
        let identity = identity_from_identified(&candidate);
        let staged_update = match explicit_pass {
            Some(pass) => StagedWifiSecretUpdate::SetCredential {
                device_key: candidate.device_key.clone(),
                ssid: candidate.ssid.clone(),
                passphrase: pass.clone(),
                identity,
            },
            None => StagedWifiSecretUpdate::UpsertIdentity {
                device_key: candidate.device_key.clone(),
                ssid: candidate.ssid.clone(),
                identity,
            },
        };
        Ok(VerifiedWifiSetupDevice {
            reported,
            staged_update,
        })
    }

    /// Background auto-verification for a selected `Candidate` (or unbound `bssid == None`
    /// awaiting first-time BSSID confirmation) Wi-Fi Direct printer whose password is already
    /// usable (saved in `wifi_secrets.json`, open AP, or factory default available).
    ///
    /// Acquires and enforces the single revocable Wi-Fi Direct permit before connecting and
    /// throughout protocol probing, aborting and tearing down immediately on revocation.
    pub async fn auto_verify_selected_wifi_candidate(&self, device_key: &str) -> AutoVerifyOutcome {
        if !self.has_wifi_direct()
            || !self.is_selection_enforced()
            || !self.is_device_selected(TransportKind::WifiDirect, device_key)
        {
            return AutoVerifyOutcome::Ineligible;
        }
        let (candidate, pending_bssids, awaiting_live, pending_name_only) = {
            let state = self.wifi_state().lock().expect("wifi state lock poisoned");
            (
                state.get_identified(device_key),
                state.pending_bssid_candidates(device_key),
                state.is_awaiting_live_verification(device_key),
                state.has_pending_name_only_verification(device_key),
            )
        };
        let Some(candidate) = candidate else {
            return AutoVerifyOutcome::Ineligible;
        };
        if candidate.catalog_model.is_none() {
            return AutoVerifyOutcome::Ineligible;
        }
        if awaiting_live && pending_bssids.is_empty() && !pending_name_only {
            // All scanned candidates for this entry have already been rejected on anchor mismatch;
            // stay ineligible until a new BSSID appears in a future scan or credentials change.
            return AutoVerifyOutcome::Ineligible;
        }
        if candidate.confidence == IdentificationConfidence::Confirmed
            && pending_bssids.is_empty()
            && !pending_name_only
        {
            return AutoVerifyOutcome::Ineligible;
        }
        let pool = self.wifi_pool();
        let before_cred = pool.credential_state(
            &candidate.device_key,
            &candidate.ssid,
            candidate.wifi_rule(),
            candidate.security,
        );
        if !matches!(
            before_cred,
            WifiCredentialState::Configured
                | WifiCredentialState::NotRequired
                | WifiCredentialState::FactoryDefaultAvailable
        ) {
            return AutoVerifyOutcome::Ineligible;
        }

        let slot = self.slot_for(TransportKind::WifiDirect, &candidate.device_key);
        let Ok(_lock_guard) = slot.lock.try_lock() else {
            return AutoVerifyOutcome::RetryableFailure;
        };

        let attempt_bssids: Vec<Option<String>> = if !pending_bssids.is_empty() {
            pending_bssids.into_iter().map(Some).collect()
        } else {
            vec![candidate.bssid.clone()]
        };

        let mut saw_retryable = false;
        let mut saw_auth_failed = false;
        let mut saw_mismatch = false;

        for try_bssid in attempt_bssids {
            let mut guard = match acquire_with_permit_cancellation(
                pool,
                WifiAcquireRequest {
                    device_key: &candidate.device_key,
                    ssid: &candidate.ssid,
                    bssid: try_bssid.as_deref(),
                    security: candidate.security,
                    catalog_rule: candidate.wifi_rule(),
                    explicit_passphrase: None,
                    purpose: WifiAcquirePurpose::InteractiveOp,
                    connect_timeout: None,
                },
            )
            .await
            {
                Ok(g) => g,
                Err(err) => {
                    agent_warn!(
                        "wifi",
                        "后台自动验证无线直连设备失败 device={} ssid={} reason={err}",
                        candidate.device_key,
                        candidate.ssid
                    );
                    if matches!(err, WifiError::AuthFailed(_)) {
                        saw_auth_failed = true;
                        continue;
                    }
                    if is_permit_revocation_error(&err)
                        || !pool
                            .permit_snapshot()
                            .is_active_at(tokio::time::Instant::now())
                    {
                        return AutoVerifyOutcome::PermitRevoked;
                    }
                    saw_retryable = true;
                    continue;
                }
            };

            let lease_bssid = guard.lease().bssid.clone();
            let catalog = self.catalog().current();
            let (probe_res, live_serial) = run_protocol_probe_on_lease(
                self,
                guard.lease(),
                guard.permit(),
                &candidate,
                &catalog,
                &slot,
                None,
                self.config().default_probe_timeout,
            )
            .await;
            // Complete disconnect BEFORE checking permit generation and before confirming/saving
            // identity, so revocation during teardown never confirms or persists a candidate.
            let verify_permit = guard.permit().clone();
            guard.mark_link_broken();
            let disconnect_res = guard.finish_checked().await;

            if let Err(err) = verify_permit.check() {
                agent_warn!(
                    "wifi",
                    "后台自动验证因许可撤销已中止 device={} reason={err}",
                    candidate.device_key
                );
                return AutoVerifyOutcome::PermitRevoked;
            }
            if let Err(err) = disconnect_res {
                agent_warn!(
                    "wifi",
                    "后台自动验证断开直连未完成，暂不确认 device={} reason={err}",
                    candidate.device_key
                );
                if is_permit_revocation_error(&err) {
                    return AutoVerifyOutcome::PermitRevoked;
                }
                saw_retryable = true;
                continue;
            }

            if !probe_res.ok {
                agent_warn!(
                    "wifi",
                    "后台自动验证协议探测未通过 device={} code={:?}",
                    candidate.device_key,
                    probe_res.error_code
                );
                if matches!(
                    probe_res.error_code,
                    Some(ErrorCode::WifiNoDedicatedNic | ErrorCode::WifiPermissionDenied)
                ) || !pool
                    .permit_snapshot()
                    .is_active_at(tokio::time::Instant::now())
                {
                    return AutoVerifyOutcome::PermitRevoked;
                }
                saw_retryable = true;
                continue;
            }

            let mut prospective = candidate.clone();
            if prospective.bssid.is_none() && lease_bssid.is_some() {
                prospective.bssid = lease_bssid.clone();
            }
            let raw_model_hint = probe_res.model_hint.clone();
            let verified_model = raw_model_hint
                .clone()
                .or_else(|| prospective.catalog_model.as_ref().map(|m| m.model.clone()));
            let verified_serial = live_serial.clone().or_else(|| prospective.serial.clone());
            let confirmed = if let Some(ref hint) = raw_model_hint {
                let Some(model) = catalog
                    .models
                    .iter()
                    .find(|m| m.wifi_direct.is_some() && m.model.eq_ignore_ascii_case(hint))
                    .cloned()
                else {
                    saw_mismatch = true;
                    if candidate.bssid.is_none()
                        && let Some(bad) = try_bssid.as_deref().or(lease_bssid.as_deref())
                    {
                        self.wifi_state()
                            .lock()
                            .expect("wifi state lock poisoned")
                            .mark_bssid_candidate_rejected(&candidate.device_key, bad);
                    } else if pending_name_only && try_bssid.is_none() && lease_bssid.is_none() {
                        self.wifi_state()
                            .lock()
                            .expect("wifi state lock poisoned")
                            .mark_name_only_verification_rejected(&candidate.device_key);
                    }
                    continue;
                };
                prospective.with_confirmed_model(model, verified_serial)
            } else if let Some(ref hint) = verified_model
                && let Some(model) = catalog
                    .models
                    .iter()
                    .find(|m| m.wifi_direct.is_some() && m.model.eq_ignore_ascii_case(hint))
                    .cloned()
            {
                prospective.with_confirmed_model(model, verified_serial)
            } else {
                let Some(model) = prospective.catalog_model.clone() else {
                    return AutoVerifyOutcome::Ineligible;
                };
                prospective.with_confirmed_model(model, verified_serial)
            };

            if verify_permit.check().is_err() {
                return AutoVerifyOutcome::PermitRevoked;
            }

            let mut identity = identity_from_identified(&confirmed);
            identity.serial = live_serial.clone();
            match commit_verified_wifi_identity(
                self,
                WifiIdentityCommitRequest {
                    device_key: &confirmed.device_key,
                    ssid: &confirmed.ssid,
                    passphrase: None,
                    identity,
                    only_if_secret_present: false,
                    require_serial_proof_for_new_bssid: true,
                },
            ) {
                Ok(()) => {
                    {
                        let mut state = self.wifi_state().lock().expect("wifi state lock poisoned");
                        state.upsert_device(confirmed.clone(), true, true);
                        state.record_live_verification(
                            LiveWifiVerificationProof::from_verified_live_probe(
                                &confirmed.device_key,
                                &confirmed.ssid,
                                confirmed.bssid.clone(),
                            ),
                        );
                    }
                    agent_info!(
                        "wifi",
                        "后台自动验证无线直连设备成功 device={} model={:?}",
                        confirmed.device_key,
                        confirmed.catalog_model.as_ref().map(|m| &m.model)
                    );
                    return match self.reported_wifi_device_cached(device_key) {
                        Some(dev) => AutoVerifyOutcome::Confirmed(dev),
                        None => AutoVerifyOutcome::Ineligible,
                    };
                }
                Err((ErrorCode::ModelMismatch, reason)) => {
                    saw_mismatch = true;
                    agent_warn!(
                        "wifi",
                        "后台自动验证身份与本地记录冲突，拒绝写入 device={} reason={reason}",
                        confirmed.device_key
                    );
                    if candidate.bssid.is_none()
                        && let Some(bad) = try_bssid.as_deref().or(lease_bssid.as_deref())
                    {
                        self.wifi_state()
                            .lock()
                            .expect("wifi state lock poisoned")
                            .mark_bssid_candidate_rejected(&candidate.device_key, bad);
                    } else if pending_name_only && try_bssid.is_none() && lease_bssid.is_none() {
                        self.wifi_state()
                            .lock()
                            .expect("wifi state lock poisoned")
                            .mark_name_only_verification_rejected(&candidate.device_key);
                    }
                    continue;
                }
                Err((ErrorCode::DeviceNotSelected, _)) => {
                    return AutoVerifyOutcome::Ineligible;
                }
                Err((_, reason)) => {
                    agent_warn!(
                        "wifi",
                        "自动验证后原子保存无线直连设备身份失败 device={} reason={reason}",
                        confirmed.device_key
                    );
                    saw_retryable = true;
                    continue;
                }
            }
        }

        if saw_mismatch {
            self.wifi_state()
                .lock()
                .expect("wifi state lock poisoned")
                .downgrade_to_unconfirmed(device_key);
        }
        if saw_auth_failed && !saw_retryable {
            return match self.reported_wifi_device_cached(device_key) {
                Some(dev) => AutoVerifyOutcome::AuthFailed(dev),
                None => AutoVerifyOutcome::RetryableFailure,
            };
        }
        if saw_retryable {
            AutoVerifyOutcome::RetryableFailure
        } else {
            AutoVerifyOutcome::Ineligible
        }
    }
}
