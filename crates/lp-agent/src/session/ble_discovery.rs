//! BLE GATT paired-device enumeration, bounded service-filtered scanning, Epson DSPS reachability
//! verification, and Brother `ESC i S` authoritative model confirmation.

use crate::{
    agent_info, agent_warn,
    ble::{
        BleDeviceSummary,
        brother_gatt::{BrotherBleChannel, BrotherBleGattConfig},
        epson_dsps::{EpsonDspsChannel, EpsonDspsConfig},
        normalize_uuid,
    },
    identify::refine_brother_ble_by_status,
    identify_ble::{
        BlePreFilterMatch, IdentifiedBleDevice, brother_ble_default_rule,
        catalog_ble_service_uuids, diagnose_ble_device, prefilter_ble_device,
    },
    session::{DeviceManager, brother, epson_bt},
};
use lp_agent_proto::{
    CatalogModel, EpsonBtStatusProtocol, ErrorCode, IdentificationConfidence, TransportKind,
};
use std::{
    collections::{HashMap, HashSet},
    sync::atomic::Ordering,
};
use tokio::time::Instant;

/// Cached BLE identity / reachability state for paired printers.
#[derive(Debug, Clone)]
pub(crate) enum CachedBleIdentity {
    /// Brother BLE printer confirmed via `ESC i S` 32-byte status `(series_code, model_code)`.
    Confirmed(Box<CatalogModel>),
    /// Brother BLE device whose `ESC i S` model is not in the BLE whitelist.
    Rejected { series_code: u8, model_code: u8 },
    /// Epson DSPS BLE printer confirmed reachable via read-only `I 00 00`.
    EpsonReachable,
    /// Temporary failure (powered off / out of range / pairing required / busy / timeout).
    UnavailableUntil(Instant),
}

/// Cooldown-gated cache of recent bounded BLE active-scan advertisements.
#[derive(Debug, Default)]
pub(crate) struct BleScanState {
    pub(crate) last_scan_at: Option<Instant>,
    pub(crate) scanned: HashMap<String, (BleDeviceSummary, Instant)>,
}

pub(crate) fn new_ble_cache() -> HashMap<String, CachedBleIdentity> {
    HashMap::new()
}

pub(crate) fn new_ble_scan_state() -> BleScanState {
    BleScanState::default()
}

/// Enumerates paired BLE devices plus bounded, cooldown-gated, service-filtered active scan
/// results (skipped whenever any BLE device is actively printing).
pub(crate) async fn list_ble_devices(manager: &DeviceManager) -> Vec<IdentifiedBleDevice> {
    if !manager.ble_backend().is_supported() {
        return Vec::new();
    }

    let paired = match manager.ble_backend().enumerate_paired().await {
        Ok(list) => list,
        Err(err) => {
            manager
                .discovery_log()
                .lock()
                .expect("discovery log lock poisoned")
                .record_ble_error(&err.to_string());
            return Vec::new();
        }
    };

    let catalog = manager.catalog().current_for_discovery();
    let service_uuids = catalog_ble_service_uuids(&catalog);

    // Bounded active scan: only when cooldown elapsed AND no BLE slot is currently printing.
    let should_scan = !service_uuids.is_empty() && !manager.any_ble_slot_busy_printing() && {
        let guard = manager
            .ble_scan_state()
            .lock()
            .expect("ble scan state lock poisoned");
        guard
            .last_scan_at
            .is_none_or(|t| t.elapsed() >= manager.config().ble_scan_interval)
    };

    if should_scan {
        match manager
            .ble_backend()
            .scan_once(&service_uuids, manager.config().ble_scan_duration)
            .await
        {
            Ok(found) => {
                let now = Instant::now();
                let mut guard = manager
                    .ble_scan_state()
                    .lock()
                    .expect("ble scan state lock poisoned");
                guard.last_scan_at = Some(now);
                for dev in found {
                    guard.scanned.insert(dev.device_key.clone(), (dev, now));
                }
            }
            Err(err) => {
                let mut guard = manager
                    .ble_scan_state()
                    .lock()
                    .expect("ble scan state lock poisoned");
                guard.last_scan_at = Some(Instant::now());
                agent_warn!("ble", "BLE 受控扫描失败 reason={err}");
            }
        }
    }

    let fresh_scanned: Vec<BleDeviceSummary> = {
        let ttl = manager.config().ble_scan_ttl;
        let mut guard = manager
            .ble_scan_state()
            .lock()
            .expect("ble scan state lock poisoned");
        guard.scanned.retain(|_, (_, seen)| seen.elapsed() < ttl);
        guard.scanned.values().map(|(d, _)| d.clone()).collect()
    };

    let merged = merge_ble_summaries(paired, fresh_scanned);
    let active_keys: HashSet<&str> = merged.iter().map(|d| d.device_key.as_str()).collect();
    {
        let mut cache = manager
            .ble_cache()
            .lock()
            .expect("ble identity cache lock poisoned");
        cache.retain(|k, _| active_keys.contains(k.as_str()));
    }

    let mut results = Vec::new();
    let mut rejected = Vec::new();

    for summary in &merged {
        let matched = match diagnose_ble_device(&catalog, summary) {
            Ok(m) => m,
            Err(reason) => {
                rejected.push((summary, reason.to_string()));
                continue;
            }
        };
        match matched {
            BlePreFilterMatch::EpsonConfirmed(mut dev) => {
                if dev.summary.paired {
                    resolve_epson_ble_reachability(manager, &mut dev).await;
                } else {
                    // Unpaired scanned devices are not auto-connected in background discovery.
                    dev.online = false;
                }
                results.push(dev);
            }
            BlePreFilterMatch::BrotherCandidate(mut dev) => {
                if !dev.summary.paired {
                    // Brother BLE requires OS bonding (`E2 forcePairing`); never pop pairing UI.
                    dev.online = false;
                    results.push(dev);
                    continue;
                }
                let cached = manager
                    .ble_cache()
                    .lock()
                    .expect("ble identity cache lock poisoned")
                    .get(&summary.device_key)
                    .cloned();
                match cached {
                    Some(CachedBleIdentity::Confirmed(model)) => {
                        apply_brother_ble_confirmed(&mut dev, *model);
                        results.push(dev);
                    }
                    Some(CachedBleIdentity::Rejected {
                        series_code,
                        model_code,
                    }) => {
                        rejected.push((
                            summary,
                            format!(
                                "Brother BLE 状态型号不在白名单内 (series=0x{series_code:02x} model=0x{model_code:02x})"
                            ),
                        ));
                    }
                    Some(CachedBleIdentity::UnavailableUntil(until)) if Instant::now() < until => {
                        dev.online = false;
                        results.push(dev);
                    }
                    _ => match refine_brother_ble_on_demand(manager, &dev).await {
                        BrotherBleRefineOutcome::Confirmed(model) => {
                            agent_info!(
                                "ble",
                                "Brother BLE 机型已确认 key={} model={}",
                                summary.device_key,
                                model.model
                            );
                            manager
                                .ble_cache()
                                .lock()
                                .expect("ble identity cache lock poisoned")
                                .insert(
                                    summary.device_key.clone(),
                                    CachedBleIdentity::Confirmed(model.clone()),
                                );
                            apply_brother_ble_confirmed(&mut dev, *model);
                            results.push(dev);
                        }
                        BrotherBleRefineOutcome::Rejected {
                            series_code,
                            model_code,
                        } => {
                            manager
                                .ble_cache()
                                .lock()
                                .expect("ble identity cache lock poisoned")
                                .insert(
                                    summary.device_key.clone(),
                                    CachedBleIdentity::Rejected {
                                        series_code,
                                        model_code,
                                    },
                                );
                            rejected.push((
                                summary,
                                format!(
                                    "Brother BLE 状态型号不在白名单内 (series=0x{series_code:02x} model=0x{model_code:02x})"
                                ),
                            ));
                        }
                        BrotherBleRefineOutcome::Unavailable(reason) => {
                            agent_warn!(
                                "ble",
                                "Brother BLE 候选设备探测暂不可达 key={} reason={reason}",
                                summary.device_key
                            );
                            let until = Instant::now() + manager.config().ble_probe_cooldown;
                            manager
                                .ble_cache()
                                .lock()
                                .expect("ble identity cache lock poisoned")
                                .insert(
                                    summary.device_key.clone(),
                                    CachedBleIdentity::UnavailableUntil(until),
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
        .record_ble_scan(&results, &rejected);
    results
}

fn merge_ble_summaries(
    paired: Vec<BleDeviceSummary>,
    scanned: Vec<BleDeviceSummary>,
) -> Vec<BleDeviceSummary> {
    let mut by_key: HashMap<String, BleDeviceSummary> = HashMap::new();
    for dev in paired {
        by_key.insert(dev.device_key.clone(), dev);
    }
    for adv in scanned {
        by_key
            .entry(adv.device_key.clone())
            .and_modify(|existing| {
                if existing.address.is_none() {
                    existing.address = adv.address.clone();
                }
                if existing.name.as_deref().is_none_or(|n| n.trim().is_empty()) {
                    existing.name = adv.name.clone();
                }
                existing.connected |= adv.connected;
                if adv.rssi.is_some() {
                    existing.rssi = adv.rssi;
                }
                for uuid in &adv.service_uuids {
                    let norm = normalize_uuid(uuid);
                    if !existing
                        .service_uuids
                        .iter()
                        .any(|u| u.eq_ignore_ascii_case(&norm))
                    {
                        existing.service_uuids.push(norm);
                    }
                }
            })
            .or_insert(adv);
    }
    let mut out: Vec<BleDeviceSummary> = by_key.into_values().collect();
    out.sort_by(|a, b| a.device_key.cmp(&b.device_key));
    out
}

enum BrotherBleRefineOutcome {
    Confirmed(Box<CatalogModel>),
    Rejected { series_code: u8, model_code: u8 },
    Unavailable(String),
}

enum EpsonBleReachabilityOutcome {
    Reachable,
    BusyLocal,
    Unavailable(String),
}

async fn resolve_epson_ble_reachability(manager: &DeviceManager, dev: &mut IdentifiedBleDevice) {
    if dev.summary.connected {
        let mut cache = manager
            .ble_cache()
            .lock()
            .expect("ble identity cache lock poisoned");
        if matches!(
            cache.get(&dev.summary.device_key),
            Some(CachedBleIdentity::UnavailableUntil(_))
        ) {
            cache.remove(&dev.summary.device_key);
        }
        dev.online = true;
        return;
    }
    let cached = manager
        .ble_cache()
        .lock()
        .expect("ble identity cache lock poisoned")
        .get(&dev.summary.device_key)
        .cloned();
    match cached {
        Some(CachedBleIdentity::EpsonReachable) => {
            dev.online = true;
            return;
        }
        Some(CachedBleIdentity::UnavailableUntil(until)) if Instant::now() < until => {
            dev.online = false;
            return;
        }
        _ => {}
    }

    match check_epson_ble_reachability_once(manager, dev).await {
        EpsonBleReachabilityOutcome::Reachable => {
            agent_info!(
                "ble",
                "Epson BLE 设备可达确认 key={} model={}",
                dev.summary.device_key,
                dev.catalog_model
                    .as_ref()
                    .map(|m| m.model.as_str())
                    .unwrap_or("-")
            );
            mark_epson_ble_reachable(manager, &dev.summary.device_key);
            dev.online = true;
        }
        EpsonBleReachabilityOutcome::BusyLocal => {
            dev.online = false;
        }
        EpsonBleReachabilityOutcome::Unavailable(reason) => {
            agent_warn!(
                "ble",
                "Epson BLE 设备暂不可达 key={} reason={reason}",
                dev.summary.device_key
            );
            mark_epson_ble_unavailable(manager, &dev.summary.device_key);
            dev.online = false;
        }
    }
}

async fn check_epson_ble_reachability_once(
    manager: &DeviceManager,
    dev: &IdentifiedBleDevice,
) -> EpsonBleReachabilityOutcome {
    let slot = manager.slot_for(TransportKind::Ble, &dev.summary.device_key);
    if slot.busy_printing.load(Ordering::Acquire) {
        return EpsonBleReachabilityOutcome::Reachable;
    }
    let Ok(_guard) = slot.lock.try_lock() else {
        return EpsonBleReachabilityOutcome::BusyLocal;
    };

    let Some(rule) = dev.ble_rule() else {
        return EpsonBleReachabilityOutcome::Unavailable("机型缺少 BLE 服务配置".into());
    };
    let mut cfg = match EpsonDspsConfig::from_rule(rule) {
        Ok(cfg) => cfg,
        Err(err) => return EpsonBleReachabilityOutcome::Unavailable(err.to_string()),
    };
    cfg.connect_timeout = manager.config().ble_connect_timeout;
    if manager.config().ble_fast_protocol {
        cfg = cfg.fast_for_tests();
    }

    let mut channel =
        match EpsonDspsChannel::open(manager.ble_backend().as_ref(), &dev.summary.device_key, cfg)
            .await
        {
            Ok(ch) => ch,
            Err(err) => return EpsonBleReachabilityOutcome::Unavailable(err.to_string()),
        };

    let res = epson_bt::query_epson_bt_status_readonly(
        &mut channel,
        EpsonBtStatusProtocol::Gen2I,
        manager.config().default_probe_timeout,
        manager.config().bt_status_drain_timeout,
    )
    .await;
    let _ = crate::channel::ByteChannel::close(&mut channel).await;

    match res {
        Ok(_) => EpsonBleReachabilityOutcome::Reachable,
        Err(err) => EpsonBleReachabilityOutcome::Unavailable(err.to_string()),
    }
}

async fn refine_brother_ble_on_demand(
    manager: &DeviceManager,
    dev: &IdentifiedBleDevice,
) -> BrotherBleRefineOutcome {
    let slot = manager.slot_for(TransportKind::Ble, &dev.summary.device_key);
    if slot.busy_printing.load(Ordering::Acquire) {
        return BrotherBleRefineOutcome::Unavailable("设备正在打印".into());
    }
    let Ok(_guard) = slot.lock.try_lock() else {
        return BrotherBleRefineOutcome::Unavailable("设备忙碌".into());
    };

    let catalog = manager.catalog().current_for_discovery();
    let Some(rule) = dev
        .ble_rule()
        .or_else(|| brother_ble_default_rule(&catalog))
    else {
        return BrotherBleRefineOutcome::Unavailable("目录缺少 Brother BLE 服务配置".into());
    };
    let mut cfg = BrotherBleGattConfig::from_rule(rule)
        .with_connect_timeout(manager.config().ble_connect_timeout);
    if manager.config().ble_fast_protocol {
        cfg = cfg.fast_for_tests();
    }

    let mut channel =
        match BrotherBleChannel::open(manager.ble_backend().as_ref(), &dev.summary.device_key, cfg)
            .await
        {
            Ok(ch) => ch,
            Err(err) => return BrotherBleRefineOutcome::Unavailable(err.to_string()),
        };

    let probe_res = brother::query_status_readonly(
        &mut channel,
        &slot,
        manager.config().default_probe_timeout,
        manager.config().bt_status_drain_timeout,
    )
    .await;
    let _ = crate::channel::ByteChannel::close(&mut channel).await;

    match probe_res {
        Ok((_frame, status)) => {
            match refine_brother_ble_by_status(&catalog, status.series_code, status.model_code) {
                Some(model) => BrotherBleRefineOutcome::Confirmed(Box::new(model)),
                None => BrotherBleRefineOutcome::Rejected {
                    series_code: status.series_code,
                    model_code: status.model_code,
                },
            }
        }
        Err(err) => BrotherBleRefineOutcome::Unavailable(err.to_string()),
    }
}

pub(crate) fn mark_epson_ble_reachable(manager: &DeviceManager, device_key: &str) {
    manager
        .ble_cache()
        .lock()
        .expect("ble identity cache lock poisoned")
        .insert(device_key.to_owned(), CachedBleIdentity::EpsonReachable);
}

pub(crate) fn mark_epson_ble_unavailable(manager: &DeviceManager, device_key: &str) {
    let until = Instant::now() + manager.config().ble_probe_cooldown;
    manager
        .ble_cache()
        .lock()
        .expect("ble identity cache lock poisoned")
        .insert(
            device_key.to_owned(),
            CachedBleIdentity::UnavailableUntil(until),
        );
}

pub(crate) fn apply_brother_ble_confirmed(dev: &mut IdentifiedBleDevice, model: CatalogModel) {
    dev.manufacturer = model.manufacturer.clone();
    dev.adapter = model.adapter.clone();
    dev.catalog_model = Some(model);
    dev.confidence = IdentificationConfidence::Confirmed;
    dev.online = true;
}

/// Finds a paired or recently scanned & whitelisted BLE device without triggering a new scan
/// unless the device is not yet in paired/cached results.
pub(crate) async fn find_ble_device(
    manager: &DeviceManager,
    device_key: &str,
) -> Result<IdentifiedBleDevice, (ErrorCode, String)> {
    if !manager.ble_backend().is_supported() {
        return Err((
            ErrorCode::UnsupportedOperation,
            "当前系统暂不支持低功耗蓝牙".into(),
        ));
    }
    let paired = manager
        .ble_backend()
        .enumerate_paired()
        .await
        .map_err(|e| (e.to_error_code(), e.to_string()))?;
    let cached_scan: Vec<BleDeviceSummary> = {
        let ttl = manager.config().ble_scan_ttl;
        let mut guard = manager
            .ble_scan_state()
            .lock()
            .expect("ble scan state lock poisoned");
        guard.scanned.retain(|_, (_, seen)| seen.elapsed() < ttl);
        guard.scanned.values().map(|(d, _)| d.clone()).collect()
    };
    let merged = merge_ble_summaries(paired, cached_scan);
    let summary = merged
        .into_iter()
        .find(|d| d.device_key.eq_ignore_ascii_case(device_key))
        .ok_or_else(|| (ErrorCode::DeviceNotFound, "未找到低功耗蓝牙设备".into()))?;
    let catalog = manager.catalog().current_for_discovery();
    let dev = match prefilter_ble_device(&catalog, &summary) {
        Some(BlePreFilterMatch::EpsonConfirmed(dev)) => dev,
        Some(BlePreFilterMatch::BrotherCandidate(mut dev)) => {
            let cached = manager
                .ble_cache()
                .lock()
                .expect("ble identity cache lock poisoned")
                .get(&summary.device_key)
                .cloned();
            match cached {
                Some(CachedBleIdentity::Confirmed(model)) => {
                    apply_brother_ble_confirmed(&mut dev, *model);
                    dev
                }
                Some(CachedBleIdentity::Rejected { .. }) => {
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
                "该低功耗蓝牙设备不在白名单内".into(),
            ));
        }
    };
    manager.check_reported_device_identity("ble", &dev.to_reported_device())?;
    Ok(dev)
}
