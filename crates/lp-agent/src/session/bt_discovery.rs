//! Bluetooth Classic (SPP / RFCOMM) paired-device enumeration, Epson reachability verification,
//! Brother `ESC i S` on-demand model confirmation, and bounded RFCOMM security fallback.

use crate::{
    agent_info, agent_warn,
    bt::BtConnectOptions,
    channel::{ByteChannel, ChannelError},
    identify::{refine_brother_by_status, refine_brother_fbpl_bt_by_model_str},
    identify_bt::{
        BtPreFilterMatch, IdentifiedBtDevice, diagnose_bt_classic_device,
        prefilter_bt_classic_device,
    },
    session::{DeviceManager, brother, brother_fbpl, epson_bt},
};
use lp_agent_proto::{CatalogModel, ErrorCode, IdentificationConfidence, TransportKind};
use std::{
    collections::{HashMap, HashSet},
    sync::atomic::Ordering,
    time::Duration,
};
use tokio::time::Instant;

/// Cached Bluetooth Classic identity / reachability result for paired printers.
#[derive(Debug, Clone)]
pub(crate) enum CachedBtIdentity {
    /// Brother device confirmed via `ESC i S` 32-byte status `(series_code, model_code)`.
    Confirmed(Box<CatalogModel>),
    /// Brother device confirmed via `ESC i S` to be non-whitelisted; excluded until catalog/pairing changes.
    Rejected { series_code: u8, model_code: u8 },
    /// Epson device confirmed reachable via read-only `Q`/`I` status check; avoids re-connecting on polls.
    EpsonReachable,
    /// Temporary failure (powered off / out of range / busy / timeout) — avoid spamming connects.
    UnavailableUntil(Instant),
}

/// Helper to create an empty cache map (used by [`DeviceManager`] initialization).
pub(crate) fn new_bt_cache() -> HashMap<String, CachedBtIdentity> {
    HashMap::new()
}

/// Enumerates paired Bluetooth Classic devices, applying whitelist pre-filtering, Epson
/// reachability verification, and on-demand Brother `ESC i S` authoritative identification with
/// per-device caching and cooldown.
pub(crate) async fn list_bt_devices(manager: &DeviceManager) -> Vec<IdentifiedBtDevice> {
    if !manager.bt_backend().is_supported() {
        return Vec::new();
    }
    let paired = match manager.bt_backend().enumerate_paired().await {
        Ok(list) => list,
        Err(err) => {
            manager
                .discovery_log()
                .lock()
                .expect("discovery log lock poisoned")
                .record_bt_error(&err.to_string());
            return Vec::new();
        }
    };
    manager.record_bt_device_adapters(&paired);

    // Prune cached identities/reachability entries for devices that are no longer paired.
    let active_keys: HashSet<&str> = paired.iter().map(|d| d.device_key.as_str()).collect();
    {
        let mut cache = manager
            .bt_cache()
            .lock()
            .expect("bt identity cache lock poisoned");
        cache.retain(|k, _| active_keys.contains(k.as_str()));
    }

    let catalog = manager.catalog().current_for_discovery();
    let mut results = Vec::new();
    let mut rejected = Vec::new();

    for summary in &paired {
        let matched = match diagnose_bt_classic_device(&catalog, summary) {
            Ok(m) => m,
            Err(reason) => {
                rejected.push((summary, reason.to_string()));
                continue;
            }
        };
        match matched {
            BtPreFilterMatch::EpsonConfirmed(mut dev) => {
                resolve_epson_bt_reachability(manager, &mut dev).await;
                results.push(dev);
            }
            BtPreFilterMatch::BrotherCandidate(mut dev) => {
                let cached = manager
                    .bt_cache()
                    .lock()
                    .expect("bt identity cache lock poisoned")
                    .get(&summary.device_key)
                    .cloned();
                match cached {
                    Some(CachedBtIdentity::Confirmed(model)) => {
                        apply_brother_confirmed(&mut dev, *model);
                        results.push(dev);
                    }
                    Some(CachedBtIdentity::Rejected {
                        series_code,
                        model_code,
                    }) => {
                        rejected.push((
                            summary,
                            format!(
                                "Brother 状态型号不在白名单内 (series=0x{series_code:02x} model=0x{model_code:02x})"
                            ),
                        ));
                    }
                    Some(CachedBtIdentity::UnavailableUntil(until)) if Instant::now() < until => {
                        dev.online = false;
                        results.push(dev);
                    }
                    _ => match refine_brother_bt_on_demand(manager, &dev).await {
                        BrotherRefineOutcome::Confirmed(model) => {
                            agent_info!(
                                "bt",
                                "Brother 蓝牙机型已确认 key={} model={}",
                                summary.device_key,
                                model.model
                            );
                            manager
                                .bt_cache()
                                .lock()
                                .expect("bt identity cache lock poisoned")
                                .insert(
                                    summary.device_key.clone(),
                                    CachedBtIdentity::Confirmed(model.clone()),
                                );
                            apply_brother_confirmed(&mut dev, *model);
                            results.push(dev);
                        }
                        BrotherRefineOutcome::Rejected {
                            series_code,
                            model_code,
                        } => {
                            manager
                                .bt_cache()
                                .lock()
                                .expect("bt identity cache lock poisoned")
                                .insert(
                                    summary.device_key.clone(),
                                    CachedBtIdentity::Rejected {
                                        series_code,
                                        model_code,
                                    },
                                );
                            rejected.push((
                                summary,
                                format!(
                                    "Brother 状态型号不在白名单内 (series=0x{series_code:02x} model=0x{model_code:02x})"
                                ),
                            ));
                        }
                        BrotherRefineOutcome::BusyLocal => {
                            dev.online = false;
                            results.push(dev);
                        }
                        BrotherRefineOutcome::Unavailable(reason) => {
                            agent_warn!(
                                "bt",
                                "Brother 蓝牙候选设备探测暂不可达 key={} reason={reason}",
                                summary.device_key
                            );
                            let until = Instant::now() + manager.config().bt_probe_cooldown;
                            manager
                                .bt_cache()
                                .lock()
                                .expect("bt identity cache lock poisoned")
                                .insert(
                                    summary.device_key.clone(),
                                    CachedBtIdentity::UnavailableUntil(until),
                                );
                            dev.online = false;
                            results.push(dev);
                        }
                    },
                }
            }
        }
    }

    results.sort_by(|a, b| a.summary.device_key.cmp(&b.summary.device_key));
    manager
        .discovery_log()
        .lock()
        .expect("discovery log lock poisoned")
        .record_bt_scan(&results, &rejected);
    results
}

enum BrotherRefineOutcome {
    Confirmed(Box<CatalogModel>),
    Rejected { series_code: u8, model_code: u8 },
    BusyLocal,
    Unavailable(String),
}

enum EpsonReachabilityOutcome {
    Reachable,
    BusyLocal,
    Unavailable(String),
}

/// Resolves actual reachability for a paired Epson Bluetooth Classic printer without polling
/// already-confirmed devices repeatedly:
/// - If OS metadata reports an active ACL link (`connected == true`), report `online: true`
///   without opening a competing RFCOMM socket and clear any stale cooldown entry.
/// - Otherwise consult `bt_cache` (`EpsonReachable` -> `online: true`, `UnavailableUntil` ->
///   `online: false` until cooldown expires).
/// - On first discovery or after cooldown, perform one bounded read-only `Q 00 00` / `I 00 00`
///   query (never `!` soft reset) and close RFCOMM immediately.
async fn resolve_epson_bt_reachability(manager: &DeviceManager, dev: &mut IdentifiedBtDevice) {
    if dev.summary.connected {
        let mut cache = manager
            .bt_cache()
            .lock()
            .expect("bt identity cache lock poisoned");
        if matches!(
            cache.get(&dev.summary.device_key),
            Some(CachedBtIdentity::UnavailableUntil(_))
        ) {
            cache.remove(&dev.summary.device_key);
        }
        dev.online = true;
        return;
    }
    let cached = manager
        .bt_cache()
        .lock()
        .expect("bt identity cache lock poisoned")
        .get(&dev.summary.device_key)
        .cloned();
    match cached {
        Some(CachedBtIdentity::EpsonReachable) => {
            dev.online = true;
            return;
        }
        Some(CachedBtIdentity::UnavailableUntil(until)) if Instant::now() < until => {
            dev.online = false;
            return;
        }
        _ => {}
    }

    match check_epson_bt_reachability_once(manager, dev).await {
        EpsonReachabilityOutcome::Reachable => {
            agent_info!(
                "bt",
                "Epson 蓝牙设备可达确认 key={} model={}",
                dev.summary.device_key,
                dev.catalog_model
                    .as_ref()
                    .map(|m| m.model.as_str())
                    .unwrap_or("-")
            );
            mark_epson_bt_reachable(manager, &dev.summary.device_key);
            dev.online = true;
        }
        EpsonReachabilityOutcome::BusyLocal => {
            dev.online = false;
        }
        EpsonReachabilityOutcome::Unavailable(reason) => {
            agent_warn!(
                "bt",
                "Epson 蓝牙设备暂不可达 key={} reason={reason}",
                dev.summary.device_key
            );
            mark_epson_bt_unavailable(manager, &dev.summary.device_key);
            dev.online = false;
        }
    }
}

async fn check_epson_bt_reachability_once(
    manager: &DeviceManager,
    dev: &IdentifiedBtDevice,
) -> EpsonReachabilityOutcome {
    let slot = manager.slot_for(TransportKind::BtClassic, &dev.summary.device_key);
    if slot.busy_printing.load(Ordering::Acquire) {
        return EpsonReachabilityOutcome::Reachable;
    }
    let Ok(_guard) = slot.lock.try_lock() else {
        return EpsonReachabilityOutcome::BusyLocal;
    };
    let Some(_conc_permit) = manager.try_acquire_concurrency_for_adapter(
        TransportKind::BtClassic,
        dev.summary.adapter_id.as_deref(),
    ) else {
        return EpsonReachabilityOutcome::BusyLocal;
    };

    let Some(protocol) = dev.epson_status_protocol() else {
        return EpsonReachabilityOutcome::Unavailable("机型缺少蓝牙状态协议配置".into());
    };
    let opts = BtConnectOptions {
        insecure_rfcomm: dev.insecure_rfcomm,
        connect_timeout: manager.config().bt_connect_timeout,
    };
    let mut channel = match manager
        .bt_backend()
        .connect(&dev.summary.device_key, opts)
        .await
    {
        Ok(ch) => ch,
        Err(err) => return EpsonReachabilityOutcome::Unavailable(err.to_string()),
    };

    let res = epson_bt::query_epson_bt_status_readonly(
        channel.as_mut(),
        protocol,
        manager.config().default_probe_timeout,
        manager.config().bt_status_drain_timeout,
    )
    .await;
    let _ = channel.close().await;

    match res {
        Ok(_) => EpsonReachabilityOutcome::Reachable,
        Err(err) => EpsonReachabilityOutcome::Unavailable(err.to_string()),
    }
}

pub(crate) fn mark_epson_bt_reachable(manager: &DeviceManager, device_key: &str) {
    manager
        .bt_cache()
        .lock()
        .expect("bt identity cache lock poisoned")
        .insert(device_key.to_owned(), CachedBtIdentity::EpsonReachable);
}

pub(crate) fn mark_epson_bt_unavailable(manager: &DeviceManager, device_key: &str) {
    let until = Instant::now() + manager.config().bt_probe_cooldown;
    manager
        .bt_cache()
        .lock()
        .expect("bt identity cache lock poisoned")
        .insert(
            device_key.to_owned(),
            CachedBtIdentity::UnavailableUntil(until),
        );
}

fn apply_brother_confirmed(dev: &mut IdentifiedBtDevice, model: CatalogModel) {
    dev.insecure_rfcomm = model
        .bluetooth_classic
        .as_ref()
        .is_some_and(|bt| bt.insecure_rfcomm);
    dev.manufacturer = model.manufacturer.clone();
    dev.adapter = model.adapter.clone();
    dev.catalog_model = Some(model);
    dev.confidence = IdentificationConfidence::Confirmed;
    dev.online = true;
}

fn should_retry_opposite_rfcomm_security(err: &ChannelError) -> bool {
    matches!(
        err,
        ChannelError::ConnectRefused | ChannelError::PermissionDenied | ChannelError::Io(_)
    )
}

/// Connects to a Brother Bluetooth Classic printer, falling back at most once to the opposite
/// RFCOMM security mode (`!preferred`) when the model has not yet been confirmed via `ESC i S`
/// and the initial attempt fails with a connection/security rejection (e.g. renamed BT device).
/// Unreachable/powered-off (`Detached`), `Timeout`, `Busy`, `NotFound`, and `Unsupported` errors
/// never retry so idle or powered-off devices are not paged repeatedly.
pub(crate) async fn connect_brother_bt(
    manager: &DeviceManager,
    dev: &IdentifiedBtDevice,
    connect_timeout: Duration,
    allow_security_fallback: bool,
) -> Result<Box<dyn ByteChannel>, ChannelError> {
    let preferred = dev.insecure_rfcomm;
    let first_opts = BtConnectOptions {
        insecure_rfcomm: preferred,
        connect_timeout,
    };
    match manager
        .bt_backend()
        .connect(&dev.summary.device_key, first_opts)
        .await
    {
        Ok(ch) => Ok(ch),
        Err(first_err)
            if allow_security_fallback && should_retry_opposite_rfcomm_security(&first_err) =>
        {
            let fallback_insecure = !preferred;
            agent_info!(
                "bt",
                "Brother 蓝牙未确认机型初次建连失败，切换安全模式重试一次 key={} first_insecure={preferred} retry_insecure={fallback_insecure} reason={first_err}",
                dev.summary.device_key
            );
            let retry_opts = BtConnectOptions {
                insecure_rfcomm: fallback_insecure,
                connect_timeout,
            };
            manager
                .bt_backend()
                .connect(&dev.summary.device_key, retry_opts)
                .await
        }
        Err(err) => Err(err),
    }
}

/// Performs a single bounded `ESC i S` probe on a paired Brother BT candidate, respecting the
/// per-device slot lock and immediately closing the RFCOMM link afterwards.
async fn refine_brother_bt_on_demand(
    manager: &DeviceManager,
    dev: &IdentifiedBtDevice,
) -> BrotherRefineOutcome {
    let slot = manager.slot_for(TransportKind::BtClassic, &dev.summary.device_key);
    if slot.busy_printing.load(Ordering::Acquire) {
        return BrotherRefineOutcome::BusyLocal;
    }
    let Ok(_guard) = slot.lock.try_lock() else {
        return BrotherRefineOutcome::BusyLocal;
    };
    let Some(_conc_permit) = manager.try_acquire_concurrency_for_adapter(
        TransportKind::BtClassic,
        dev.summary.adapter_id.as_deref(),
    ) else {
        return BrotherRefineOutcome::BusyLocal;
    };

    let mut channel = match connect_brother_bt(
        manager,
        dev,
        manager.config().bt_connect_timeout,
        dev.catalog_model.is_none(),
    )
    .await
    {
        Ok(ch) => ch,
        Err(err) => return BrotherRefineOutcome::Unavailable(err.to_string()),
    };

    let catalog = manager.catalog().current_for_discovery();
    if dev.adapter == "brother_fbpl" {
        let fallback_hint = dev
            .summary
            .name
            .as_deref()
            .and_then(|name| refine_brother_fbpl_bt_by_model_str(&catalog, name))
            .map(|m| m.model);
        let probe_res = brother_fbpl::probe_brother_fbpl_channel(
            channel.as_mut(),
            &dev.summary.device_key,
            &catalog,
            fallback_hint,
            manager.config().default_probe_timeout,
            manager.config().bt_status_drain_timeout,
        )
        .await;
        let _ = channel.close().await;
        return if probe_res.ok {
            match probe_res
                .model_hint
                .as_deref()
                .and_then(|hint| refine_brother_fbpl_bt_by_model_str(&catalog, hint))
            {
                Some(model) => BrotherRefineOutcome::Confirmed(Box::new(model)),
                None => BrotherRefineOutcome::Rejected {
                    series_code: 0x43,
                    model_code: 0x00,
                },
            }
        } else if probe_res.error_code == Some(ErrorCode::DeviceNotWhitelisted) {
            BrotherRefineOutcome::Rejected {
                series_code: 0x43,
                model_code: 0x00,
            }
        } else {
            BrotherRefineOutcome::Unavailable(
                probe_res
                    .error_message
                    .unwrap_or_else(|| "FBPL 蓝牙探测失败".into()),
            )
        };
    }

    let probe_res = brother::query_status_readonly(
        channel.as_mut(),
        &slot,
        manager.config().default_probe_timeout,
        manager.config().bt_status_drain_timeout,
    )
    .await;
    let _ = channel.close().await;

    match probe_res {
        Ok((_frame, status)) => {
            match refine_brother_by_status(&catalog, status.series_code, status.model_code) {
                Some(model) if model.bluetooth_classic.is_some() => {
                    BrotherRefineOutcome::Confirmed(Box::new(model))
                }
                _ => BrotherRefineOutcome::Rejected {
                    series_code: status.series_code,
                    model_code: status.model_code,
                },
            }
        }
        Err(err) => BrotherRefineOutcome::Unavailable(err.to_string()),
    }
}

/// Finds a paired & pre-filter-whitelisted Bluetooth Classic device without re-triggering
/// discovery probes for unrelated devices.
pub(crate) async fn find_paired_bt_device(
    manager: &DeviceManager,
    device_key: &str,
) -> Result<IdentifiedBtDevice, (ErrorCode, String)> {
    if !manager.bt_backend().is_supported() {
        return Err((
            ErrorCode::UnsupportedOperation,
            "当前系统不支持经典蓝牙".into(),
        ));
    }
    let paired = manager
        .bt_backend()
        .enumerate_paired()
        .await
        .map_err(|e| (e.to_error_code(), e.to_string()))?;
    manager.record_bt_device_adapters(&paired);
    let summary = paired
        .into_iter()
        .find(|d| d.device_key.eq_ignore_ascii_case(device_key))
        .ok_or_else(|| (ErrorCode::DeviceNotFound, "未找到已配对的蓝牙设备".into()))?;
    let catalog = manager.catalog().current_for_discovery();
    let dev = match prefilter_bt_classic_device(&catalog, &summary) {
        Some(BtPreFilterMatch::EpsonConfirmed(dev)) => dev,
        Some(BtPreFilterMatch::BrotherCandidate(mut dev)) => {
            let cached = manager
                .bt_cache()
                .lock()
                .expect("bt identity cache lock poisoned")
                .get(&summary.device_key)
                .cloned();
            match cached {
                Some(CachedBtIdentity::Confirmed(model)) => {
                    apply_brother_confirmed(&mut dev, *model);
                    dev
                }
                Some(CachedBtIdentity::Rejected { .. }) => {
                    return Err((
                        ErrorCode::DeviceNotWhitelisted,
                        "设备型号不在白名单内".into(),
                    ));
                }
                _ => dev,
            }
        }
        None => {
            return Err((
                ErrorCode::DeviceNotWhitelisted,
                "该蓝牙设备不在白名单内".into(),
            ));
        }
    };
    manager.check_reported_device_identity("bt_classic", &dev.to_reported_device())?;
    Ok(dev)
}
