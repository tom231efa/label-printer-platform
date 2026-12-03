//! Device grouping, concise display formatting, interactive selection parsing, Wi-Fi Direct
//! passphrase prompts, and platform-route uplink probing for `lp-agent setup`.

use crate::{
    agent_warn,
    cli::{setup::SetupOptions, setup_io::SetupIo},
    selection::{SelectedDeviceEntry, SelectedDevicesStore, canonical_selection_key},
    wifi::{
        UplinkHint,
        secrets::{StagedWifiSecretUpdate, WifiDeviceIdentity},
    },
};
use anyhow::{Result, bail};
use lp_agent_proto::{
    IdentificationConfidence, ReportedDevice, SecretPassphrase, SelectionCancellation,
    TransportKind, WifiCredentialState, WifiDirectHostStatus, WifiSecurityKind,
};
use std::collections::HashSet;

const MIN_WIFI_PASSPHRASE_LEN: usize = 8;
const MAX_WIFI_PASSPHRASE_LEN: usize = 63;

/// Unforgeable batch of explicit cancellation records produced ONLY by deliberate user deselection
/// in `lp-agent setup`.
///
/// The inner `Vec` is private to this module; external modules can only construct an empty batch
/// via [`Self::empty`], ensuring no non-setup path can ever fabricate cancellation evidence.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ExplicitCancellationBatch(Vec<SelectionCancellation>);

impl ExplicitCancellationBatch {
    /// Returns an empty batch carrying zero cancellation records.
    pub(crate) fn empty() -> Self {
        Self(Vec::new())
    }

    pub(crate) fn into_records(self) -> Vec<SelectionCancellation> {
        self.0
    }

    fn issue_for_removed_entries(
        previous: &[SelectedDeviceEntry],
        next: &[SelectedDeviceEntry],
    ) -> Self {
        let next_keys: HashSet<(TransportKind, String)> = next
            .iter()
            .map(|e| {
                (
                    e.transport,
                    canonical_selection_key(e.transport, &e.device_key),
                )
            })
            .collect();
        let now = crate::state::unix_now();
        let mut records = Vec::new();
        for prev in previous {
            let key = (
                prev.transport,
                canonical_selection_key(prev.transport, &prev.device_key),
            );
            if !key.1.is_empty() && !next_keys.contains(&key) {
                records.push(SelectionCancellation {
                    id: uuid::Uuid::new_v4().to_string(),
                    transport: prev.transport,
                    device_key: prev.device_key.clone(),
                    cancelled_at: now,
                    selection_version: 0,
                });
            }
        }
        Self(records)
    }
}

pub(super) enum SelectionOutcome {
    Update {
        entries: Vec<SelectedDeviceEntry>,
        online_chosen: Vec<ReportedDevice>,
        explicit_cancellations: ExplicitCancellationBatch,
    },
    KeepExisting,
    RequestAddWifiBySsid,
}

fn finalize_selection_update(
    prev_store: &SelectedDevicesStore,
    entries: Vec<SelectedDeviceEntry>,
    online_chosen: Vec<ReportedDevice>,
) -> SelectionOutcome {
    // When selection state is Unknown (missing or corrupt file), choosing nothing MUST keep the
    // state Unknown rather than fabricating an explicit Empty selection.
    if prev_store.is_selection_unknown() && entries.is_empty() {
        return SelectionOutcome::KeepExisting;
    }
    let explicit_cancellations = if prev_store.is_selection_unknown() {
        ExplicitCancellationBatch::empty()
    } else {
        ExplicitCancellationBatch::issue_for_removed_entries(&prev_store.entries(), &entries)
    };
    SelectionOutcome::Update {
        entries,
        online_chosen,
        explicit_cancellations,
    }
}

#[derive(Debug, Clone)]
enum SetupListItem {
    Online(Box<ReportedDevice>),
    OfflineSelected(Box<SelectedDeviceEntry>),
}

pub(super) fn collect_offline_selected_entries(
    ordered_online: &[ReportedDevice],
    prev_store: &SelectedDevicesStore,
) -> Vec<SelectedDeviceEntry> {
    // An existing selected entry is considered online ONLY when an online discovered device
    // matches BOTH its `(transport, canonical_key)` AND its persisted identity anchors. If a
    // different physical device appears on the same key, it is treated as a new unregistered
    // device while the original entry stays here under "离线已选" with its saved identity intact.
    let mut offline: Vec<SelectedDeviceEntry> = prev_store
        .entries()
        .into_iter()
        .filter(|e| !ordered_online.iter().any(|dev| e.matches_reported(dev)))
        .collect();
    offline.sort_by(|a, b| {
        a.transport
            .cmp(&b.transport)
            .then_with(|| a.device_key.cmp(&b.device_key))
    });
    offline
}

pub(super) fn wifi_unavailable_notice(status: WifiDirectHostStatus) -> Option<&'static str> {
    match status {
        WifiDirectHostStatus::Ready => None,
        WifiDirectHostStatus::WirelessUplinkDisabled => Some("无线直连：仅无线上网，已关闭"),
        WifiDirectHostStatus::UplinkUnknown => Some("无线直连：无法确认联网方式"),
        WifiDirectHostStatus::NoDedicatedNic => Some("无线直连：无独立无线网卡"),
        WifiDirectHostStatus::UserWifiBusy => Some("无线直连：无线网卡已被占用"),
        WifiDirectHostStatus::LocationPermissionDenied => Some("无线直连：需开启系统位置权限"),
        WifiDirectHostStatus::PermissionDenied => Some("无线直连：缺少网络权限"),
        WifiDirectHostStatus::NmUnavailable | WifiDirectHostStatus::Unsupported => None,
    }
}

pub(super) fn partition_discovered_devices(
    devices: Vec<ReportedDevice>,
) -> (Vec<ReportedDevice>, Vec<ReportedDevice>) {
    let mut recognized = Vec::new();
    let mut unrecognized = Vec::new();
    for dev in devices {
        if dev.model.as_deref().is_some_and(|m| !m.trim().is_empty()) {
            recognized.push(dev);
        } else {
            unrecognized.push(dev);
        }
    }
    let sort_fn = |a: &ReportedDevice, b: &ReportedDevice| {
        a.transport
            .cmp(&b.transport)
            .then_with(|| a.model.cmp(&b.model))
            .then_with(|| a.device_key.cmp(&b.device_key))
    };
    recognized.sort_by(sort_fn);
    unrecognized.sort_by(sort_fn);
    (recognized, unrecognized)
}

pub(super) fn choose_devices(
    opts: &SetupOptions,
    ordered: &[ReportedDevice],
    offline_selected: &[SelectedDeviceEntry],
    prev_store: &SelectedDevicesStore,
    extra_selected_keys: &[String],
    can_add_wifi: bool,
    io: &mut dyn SetupIo,
) -> Result<SelectionOutcome> {
    if opts.select_all
        || !opts.select.is_empty()
        || !opts.deselect.is_empty()
        || opts.add_wifi_ssid.is_some()
    {
        return apply_scripted_selection(
            opts,
            ordered,
            offline_selected,
            prev_store,
            extra_selected_keys,
        );
    }

    if !io.is_tty() {
        io.write_line("请运行 lp-agent setup");
        agent_warn!("setup", "标准输入非交互终端且未传选择参数，跳过设备选择");
        return Ok(SelectionOutcome::KeepExisting);
    }

    let items: Vec<SetupListItem> = ordered
        .iter()
        .cloned()
        .map(|dev| SetupListItem::Online(Box::new(dev)))
        .chain(
            offline_selected
                .iter()
                .cloned()
                .map(|entry| SetupListItem::OfflineSelected(Box::new(entry))),
        )
        .collect();

    if items.is_empty() {
        if can_add_wifi {
            loop {
                io.write_prompt("无设备，n添加，回车跳过：");
                let Some(line) = io.read_line()? else {
                    bail!("已取消配置");
                };
                let t = line.trim();
                if t.is_empty() {
                    return Ok(SelectionOutcome::KeepExisting);
                }
                if t.eq_ignore_ascii_case("n") {
                    return Ok(SelectionOutcome::RequestAddWifiBySsid);
                }
                io.write_line("输入无效，请重试");
            }
        }
        io.write_line("未发现设备，稍后可重跑引导");
        return Ok(SelectionOutcome::KeepExisting);
    }

    if can_add_wifi {
        io.write_line("输 n 按名称添加无线直连");
    }

    // Re-running with an existing selection or after adding via `n`: pressing Enter preserves
    // current selection (including offline selected devices) plus any newly added devices.
    if prev_store.has_selected_devices() || !extra_selected_keys.is_empty() {
        let prompt = if can_add_wifi {
            "回车确认，输编号/n，0不选："
        } else {
            "回车保持，输编号重选，0不选："
        };
        loop {
            io.write_prompt(prompt);
            let Some(line) = io.read_line()? else {
                bail!("已取消配置");
            };
            let trimmed = line.trim();
            if can_add_wifi && trimmed.eq_ignore_ascii_case("n") {
                return Ok(SelectionOutcome::RequestAddWifiBySsid);
            }
            if trimmed.is_empty() {
                if extra_selected_keys.is_empty() {
                    return Ok(SelectionOutcome::KeepExisting);
                }
                return Ok(merge_existing_and_extra_keys(
                    ordered,
                    prev_store,
                    extra_selected_keys,
                ));
            }
            match parse_selection_input(trimmed, items.len(), false) {
                Ok(indices) => return Ok(build_selection_outcome(prev_store, &items, &indices)),
                Err(()) => io.write_line("输入无效，请重试"),
            }
        }
    }

    if items.len() == 1 {
        loop {
            io.write_prompt("回车选中，输入 0 不选：");
            let Some(line) = io.read_line()? else {
                bail!("已取消配置");
            };
            let trimmed = line.trim();
            if can_add_wifi && trimmed.eq_ignore_ascii_case("n") {
                return Ok(SelectionOutcome::RequestAddWifiBySsid);
            }
            match parse_selection_input(trimmed, 1, true) {
                Ok(indices) => return Ok(build_selection_outcome(prev_store, &items, &indices)),
                Err(()) => io.write_line("输入无效，请重试"),
            }
        }
    }

    loop {
        io.write_prompt("输编号（如1,3/all，0不选）：");
        let Some(line) = io.read_line()? else {
            bail!("已取消配置");
        };
        let trimmed = line.trim();
        if can_add_wifi && trimmed.eq_ignore_ascii_case("n") {
            return Ok(SelectionOutcome::RequestAddWifiBySsid);
        }
        match parse_selection_input(trimmed, items.len(), false) {
            Ok(indices) => return Ok(build_selection_outcome(prev_store, &items, &indices)),
            Err(()) => io.write_line("输入无效，请重试"),
        }
    }
}

fn merge_existing_and_extra_keys(
    ordered: &[ReportedDevice],
    prev_store: &SelectedDevicesStore,
    extra_keys: &[String],
) -> SelectionOutcome {
    let mut entries = Vec::new();
    let mut online_chosen = Vec::new();
    let mut seen: HashSet<(TransportKind, String)> = HashSet::new();
    // Preserve every untouched existing selection entry field-for-field without overwriting its
    // saved identity anchors.
    for entry in prev_store.entries() {
        let canon = (
            entry.transport,
            canonical_selection_key(entry.transport, &entry.device_key),
        );
        if seen.insert(canon) {
            entries.push(entry);
        }
    }
    for key in extra_keys {
        if let Some(dev) = ordered.iter().find(|d| {
            canonical_selection_key(d.transport, &d.device_key)
                == canonical_selection_key(d.transport, key)
        }) {
            let canon = (
                dev.transport,
                canonical_selection_key(dev.transport, &dev.device_key),
            );
            if seen.insert(canon) {
                entries.push(SelectedDeviceEntry::from_reported(dev));
                online_chosen.push(dev.clone());
            }
        }
    }
    finalize_selection_update(prev_store, entries, online_chosen)
}

fn build_selection_outcome(
    prev_store: &SelectedDevicesStore,
    items: &[SetupListItem],
    indices: &[usize],
) -> SelectionOutcome {
    let mut entries = Vec::with_capacity(indices.len());
    let mut online_chosen = Vec::new();
    let mut seen: HashSet<(TransportKind, String)> = HashSet::new();
    let prev_entries = prev_store.entries();

    // Retain explicitly chosen offline entries FIRST so selecting `all` when a swapped device
    // shares a key with an offline selected entry never silently overwrites the original identity.
    for &i in indices {
        if let SetupListItem::OfflineSelected(entry) = &items[i] {
            let canon = (
                entry.transport,
                canonical_selection_key(entry.transport, &entry.device_key),
            );
            if seen.insert(canon) {
                entries.push((**entry).clone());
            }
        }
    }
    for &i in indices {
        if let SetupListItem::Online(dev) = &items[i] {
            let canon = (
                dev.transport,
                canonical_selection_key(dev.transport, &dev.device_key),
            );
            if seen.insert(canon.clone()) {
                let entry = prev_entries
                    .iter()
                    .find(|e| {
                        (
                            e.transport,
                            canonical_selection_key(e.transport, &e.device_key),
                        ) == canon
                            && e.matches_reported(dev)
                    })
                    .cloned()
                    .unwrap_or_else(|| SelectedDeviceEntry::from_reported(dev));
                entries.push(entry);
                online_chosen.push((**dev).clone());
            }
        }
    }
    finalize_selection_update(prev_store, entries, online_chosen)
}

fn apply_scripted_selection(
    opts: &SetupOptions,
    ordered: &[ReportedDevice],
    offline_selected: &[SelectedDeviceEntry],
    prev_store: &SelectedDevicesStore,
    extra_selected_keys: &[String],
) -> Result<SelectionOutcome> {
    let mut entries: Vec<SelectedDeviceEntry> = Vec::new();
    let mut online_chosen: Vec<ReportedDevice> = Vec::new();
    let mut seen: HashSet<(TransportKind, String)> = HashSet::new();

    let push_online = |dev: &ReportedDevice,
                       entries: &mut Vec<SelectedDeviceEntry>,
                       online_chosen: &mut Vec<ReportedDevice>,
                       seen: &mut HashSet<(TransportKind, String)>| {
        let canon = (
            dev.transport,
            canonical_selection_key(dev.transport, &dev.device_key),
        );
        if seen.insert(canon) {
            entries.push(SelectedDeviceEntry::from_reported(dev));
            online_chosen.push(dev.clone());
        }
    };

    let push_entry = |entry: &SelectedDeviceEntry,
                      entries: &mut Vec<SelectedDeviceEntry>,
                      seen: &mut HashSet<(TransportKind, String)>| {
        let canon = (
            entry.transport,
            canonical_selection_key(entry.transport, &entry.device_key),
        );
        if seen.insert(canon) {
            entries.push(entry.clone());
        }
    };

    if opts.select_all {
        if !opts.replace_selection {
            for entry in prev_store.entries() {
                push_entry(&entry, &mut entries, &mut seen);
            }
        }
        for dev in ordered {
            push_online(dev, &mut entries, &mut online_chosen, &mut seen);
        }
    } else if !opts.select.is_empty() || !extra_selected_keys.is_empty() {
        // Default incremental mode preserves previously selected (online & offline) entries
        // field-for-field unchanged unless `--replace-selection` is passed explicitly.
        if !opts.replace_selection {
            for entry in prev_store.entries() {
                push_entry(&entry, &mut entries, &mut seen);
            }
        }
        for raw_key in opts.select.iter().chain(extra_selected_keys.iter()) {
            let trimmed = raw_key.trim();
            if trimmed.is_empty() {
                continue;
            }
            let (wanted_transport, bare_key) = parse_transport_qualified_key(trimmed);
            let matched_online: Vec<&ReportedDevice> = ordered
                .iter()
                .filter(|dev| {
                    wanted_transport.is_none_or(|t| dev.transport == t)
                        && canonical_selection_key(dev.transport, &dev.device_key)
                            == canonical_selection_key(dev.transport, bare_key)
                })
                .collect();
            if matched_online.len() > 1 {
                agent_warn!(
                    "setup",
                    "选择命中多个传输方式的同键设备，拒绝歧义选择 key={trimmed}"
                );
                bail!("匹配多条设备，请指定传输方式");
            }
            if let Some(dev) = matched_online.first().copied() {
                let canon = (
                    dev.transport,
                    canonical_selection_key(dev.transport, &dev.device_key),
                );
                if seen.contains(&canon) {
                    let compatible = entries.iter().any(|e| {
                        (
                            e.transport,
                            canonical_selection_key(e.transport, &e.device_key),
                        ) == canon
                            && e.matches_reported(dev)
                    });
                    if !compatible {
                        agent_warn!(
                            "setup",
                            "拒绝在增量选择中用不同身份设备覆盖已有条目 key={trimmed}"
                        );
                        bail!("同键设备身份冲突，请先取消旧设备");
                    }
                    online_chosen.push(dev.clone());
                } else {
                    push_online(dev, &mut entries, &mut online_chosen, &mut seen);
                }
            } else {
                let matched_offline: Vec<&SelectedDeviceEntry> = offline_selected
                    .iter()
                    .filter(|entry| {
                        wanted_transport.is_none_or(|t| entry.transport == t)
                            && canonical_selection_key(entry.transport, &entry.device_key)
                                == canonical_selection_key(entry.transport, bare_key)
                    })
                    .collect();
                if matched_offline.len() > 1 {
                    agent_warn!(
                        "setup",
                        "选择命中多个传输方式的离线同键设备，拒绝歧义选择 key={trimmed}"
                    );
                    bail!("匹配多条设备，请指定传输方式");
                }
                if let Some(entry) = matched_offline.first().copied() {
                    push_entry(entry, &mut entries, &mut seen);
                } else {
                    agent_warn!("setup", "参数指定的设备未在发现列表中 key={trimmed}");
                    bail!("未找到指定设备");
                }
            }
        }
    } else {
        // Only `--deselect` was supplied: preserve all existing entries field-for-field unchanged,
        // then remove only the explicitly named keys below.
        for entry in prev_store.entries() {
            push_entry(&entry, &mut entries, &mut seen);
        }
    }

    for raw_key in &opts.deselect {
        let trimmed = raw_key.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (wanted_transport, bare_key) = parse_transport_qualified_key(trimmed);
        let matched_transports: Vec<TransportKind> = entries
            .iter()
            .filter(|entry| {
                wanted_transport.is_none_or(|t| entry.transport == t)
                    && canonical_selection_key(entry.transport, &entry.device_key)
                        == canonical_selection_key(entry.transport, bare_key)
            })
            .map(|entry| entry.transport)
            .collect();
        if matched_transports.is_empty() {
            agent_warn!("setup", "取消选择的设备不在已选列表中 key={trimmed}");
            bail!("未找到指定设备");
        }
        if matched_transports.len() > 1 {
            agent_warn!(
                "setup",
                "取消选择命中多个传输方式的同键设备，拒绝批量删除 key={trimmed} transports={matched_transports:?}"
            );
            bail!("匹配多条设备，请指定传输方式");
        }
        let target_transport = matched_transports[0];
        entries.retain(|entry| {
            !(entry.transport == target_transport
                && canonical_selection_key(entry.transport, &entry.device_key)
                    == canonical_selection_key(entry.transport, bare_key))
        });
        online_chosen.retain(|dev| {
            !(dev.transport == target_transport
                && canonical_selection_key(dev.transport, &dev.device_key)
                    == canonical_selection_key(dev.transport, bare_key))
        });
    }

    Ok(finalize_selection_update(
        prev_store,
        entries,
        online_chosen,
    ))
}

/// Parses an optional `<transport>:<device_key>` selector (`usb:`, `bt_classic:`, `bt:`, `ble:`,
/// `wifi_direct:`, `wifi:`) used by `--select` and `--deselect`.
fn parse_transport_qualified_key(raw: &str) -> (Option<TransportKind>, &str) {
    let trimmed = raw.trim();
    if let Some((prefix, rest)) = trimmed.split_once(':') {
        let rest = rest.trim();
        if !rest.is_empty() {
            let transport = match prefix.trim().to_ascii_lowercase().as_str() {
                "usb" => Some(TransportKind::Usb),
                "bt_classic" | "bt" => Some(TransportKind::BtClassic),
                "ble" => Some(TransportKind::Ble),
                "wifi_direct" | "wifi" => Some(TransportKind::WifiDirect),
                _ => None,
            };
            if transport.is_some() {
                return (transport, rest);
            }
        }
    }
    (None, trimmed)
}

/// Parses interactive selection input into deduplicated 0-based device indices.
pub(crate) fn parse_selection_input(
    raw: &str,
    total: usize,
    empty_selects_first: bool,
) -> std::result::Result<Vec<usize>, ()> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return if empty_selects_first && total == 1 {
            Ok(vec![0])
        } else {
            Err(())
        };
    }
    let lower = trimmed.to_ascii_lowercase();
    if matches!(lower.as_str(), "all" | "*" | "全部" | "全选") {
        return Ok((0..total).collect());
    }
    if matches!(lower.as_str(), "0" | "none" | "无" | "不选") {
        return Ok(Vec::new());
    }

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for token in
        trimmed.split(|c: char| matches!(c, ',' | '，' | '、' | ';' | '；') || c.is_whitespace())
    {
        let tok = token.trim();
        if tok.is_empty() {
            continue;
        }
        if let Some((start_s, end_s)) = tok.split_once('-') {
            let start: usize = start_s.trim().parse().map_err(|_| ())?;
            let end: usize = end_s.trim().parse().map_err(|_| ())?;
            if start == 0 || end == 0 || start > end || end > total {
                return Err(());
            }
            for n in start..=end {
                if seen.insert(n - 1) {
                    out.push(n - 1);
                }
            }
        } else {
            let n: usize = tok.parse().map_err(|_| ())?;
            if n == 0 || n > total {
                return Err(());
            }
            if seen.insert(n - 1) {
                out.push(n - 1);
            }
        }
    }
    if out.is_empty() { Err(()) } else { Ok(out) }
}

pub(super) fn collect_staged_wifi_credentials(
    chosen: &[ReportedDevice],
    interactive: bool,
    pre_staged_keys: &HashSet<String>,
    io: &mut dyn SetupIo,
) -> Result<Vec<StagedWifiSecretUpdate>> {
    let mut staged = Vec::new();
    for dev in chosen {
        if dev.transport != TransportKind::WifiDirect {
            continue;
        }
        if pre_staged_keys.contains(&canonical_selection_key(
            TransportKind::WifiDirect,
            &dev.device_key,
        )) {
            continue;
        }
        let Some(wd) = dev.wifi_direct.as_ref() else {
            continue;
        };
        let identity = WifiDeviceIdentity {
            adapter: dev.adapter.clone(),
            model: dev.model.clone(),
            serial: dev.serial.clone(),
            custom_ssid: wd.custom_ssid,
            bssid: wd.bssid.clone(),
            security: Some(wd.security),
            confirmed: dev.identification_confidence == IdentificationConfidence::Confirmed,
        };
        let label =
            super::format::sanitize_terminal_text(dev.model.as_deref().unwrap_or(wd.ssid.as_str()));

        if wd.credential_state == WifiCredentialState::NotRequired
            || wd.security == WifiSecurityKind::Open
        {
            staged.push(StagedWifiSecretUpdate::UpsertIdentity {
                device_key: dev.device_key.clone(),
                ssid: wd.ssid.clone(),
                identity,
            });
            continue;
        }

        if !interactive {
            if wd.credential_state != WifiCredentialState::Configured {
                staged.push(StagedWifiSecretUpdate::UpsertIdentity {
                    device_key: dev.device_key.clone(),
                    ssid: wd.ssid.clone(),
                    identity,
                });
            }
            continue;
        }

        io.write_line(&format!("设备：{label}"));
        let prompt = match wd.credential_state {
            WifiCredentialState::Configured => "密码（回车保留）：",
            WifiCredentialState::FactoryDefaultAvailable => "密码（回车试默认）：",
            WifiCredentialState::Required | WifiCredentialState::AuthFailed => {
                "密码（回车稍后填）："
            }
            WifiCredentialState::NotRequired => unreachable!(),
        };

        loop {
            io.write_prompt(prompt);
            let Some(raw_pw) = io.read_secret()? else {
                bail!("已取消配置");
            };
            let pass = SecretPassphrase::new(raw_pw);
            if pass.is_empty() {
                if wd.credential_state != WifiCredentialState::Configured {
                    staged.push(StagedWifiSecretUpdate::UpsertIdentity {
                        device_key: dev.device_key.clone(),
                        ssid: wd.ssid.clone(),
                        identity: identity.clone(),
                    });
                }
                break;
            }
            if !is_valid_wifi_passphrase(pass.as_str()) {
                io.write_line("密码需为 8 至 63 位");
                continue;
            }
            staged.push(StagedWifiSecretUpdate::SetCredential {
                device_key: dev.device_key.clone(),
                ssid: wd.ssid.clone(),
                passphrase: pass,
                identity: identity.clone(),
            });
            break;
        }
    }
    Ok(staged)
}

fn is_valid_wifi_passphrase(s: &str) -> bool {
    let len = s.len();
    (MIN_WIFI_PASSPHRASE_LEN..=MAX_WIFI_PASSPHRASE_LEN).contains(&len)
        && s.bytes().all(|b| (0x20..=0x7E).contains(&b))
}

pub(super) fn prompt_required_line(io: &mut dyn SetupIo, prompt: &str) -> Result<String> {
    loop {
        io.write_prompt(prompt);
        let Some(line) = io.read_line()? else {
            bail!("已取消配置");
        };
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            return Ok(trimmed.to_owned());
        }
        io.write_line("输入不能为空");
    }
}

pub(super) fn prompt_required_secret(io: &mut dyn SetupIo, prompt: &str) -> Result<String> {
    loop {
        io.write_prompt(prompt);
        let Some(line) = io.read_secret()? else {
            bail!("已取消配置");
        };
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            return Ok(trimmed.to_owned());
        }
        io.write_line("输入不能为空");
    }
}

/// Resolves all platform server peer addresses (IPv4 and IPv6) to populate [`UplinkHint`] before
/// running G3 Wi-Fi Direct host checks during setup.
pub(super) fn derive_uplink_hint_for_server(server_url: &str) -> UplinkHint {
    crate::wifi::uplink::derive_uplink_hint_for_server(server_url)
}
