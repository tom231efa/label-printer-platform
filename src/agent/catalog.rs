//! Real-time hardware whitelist catalog exporter for `GET /api/agent/catalog` and
//! `PlatformWelcome.catalog_hash`. The agent's embedded `catalog.json` is generated from
//! [`build_catalog`] by `crates/lp-agent/tests/catalog_sync.rs`.

use crate::{
    models::{self, Model, WifiDirectIdentifier, WifiDirectPasswordPolicy, WifiDirectProtocol},
    protocol::{
        brother_fbpl::FbplModelSpec, brother_ql::QlModel, brother_ql2::Ql2Model, brother_tdrj,
        brother_vc500w::Vc500wModel,
    },
};
use lp_agent_proto::{
    ALLOWED_USB_VENDORS, AgentCatalog, CatalogBleProtocol, CatalogBleRule, CatalogBtClassicRule,
    CatalogModel, CatalogUsbRule, CatalogWifiDirectRule, WifiDirectDefaultPasswordPolicy,
    WifiDirectNetProtocol,
};
use std::{collections::HashMap, sync::OnceLock};

fn push_unique_ci(list: &mut Vec<String>, candidate: &str) {
    let trimmed = candidate.trim();
    if !trimmed.is_empty() && !list.iter().any(|item| item.eq_ignore_ascii_case(trimmed)) {
        list.push(trimmed.to_owned());
    }
}

fn brother_usb_metadata(
    model: &Model,
    brother_pid_counts: &HashMap<u16, usize>,
) -> Option<CatalogUsbRule> {
    let brother = model.brother()?;
    let usb = brother.agent_identifiers.usb?;
    let pids = usb.pids.to_vec();
    let requires_disambiguation = pids.is_empty()
        || usb.pid_conflict_note.is_some()
        || pids
            .iter()
            .any(|pid| *pid == 0x2083 || brother_pid_counts.get(pid).copied().unwrap_or(0) > 1);
    let mut aliases = vec![model.name.to_owned()];
    if let Some(mdl) = usb.device_id_model {
        push_unique_ci(&mut aliases, mdl);
    }
    let editor_lite_pids = usb.editor_lite_pids.to_vec();
    Some(CatalogUsbRule {
        vid: usb.vid,
        pids,
        requires_disambiguation,
        device_id_models: aliases,
        hardware_ids: vec![],
        series_code: Some(brother.agent_identifiers.status.series_code),
        model_code: Some(brother.agent_identifiers.status.model_code),
        status_length: Some(32),
        invalidate_bytes: Some(brother.series.invalidate_bytes),
        uses_ownership_lock: false,
        has_page_counter: false,
        supports_device_settings: false,
        editor_lite_pids,
    })
}

fn brother_ql_usb_metadata(
    ql: &QlModel,
    brother_pid_counts: &HashMap<u16, usize>,
) -> Option<CatalogUsbRule> {
    if !ql.connections.usb {
        return None;
    }
    let usb = ql.agent_identifiers.usb?;
    let pids = vec![usb.pid];
    let requires_disambiguation = brother_pid_counts.get(&usb.pid).copied().unwrap_or(0) > 1;
    let mut aliases = vec![ql.name.to_owned()];
    for alias in ql.aliases {
        push_unique_ci(&mut aliases, alias);
    }
    push_unique_ci(&mut aliases, usb.device_id_model);
    Some(CatalogUsbRule {
        vid: usb.vid,
        pids,
        requires_disambiguation,
        device_id_models: aliases,
        hardware_ids: usb.hardware_id.into_iter().map(str::to_owned).collect(),
        series_code: Some(ql.series_code),
        model_code: Some(ql.model_code),
        status_length: Some(32),
        invalidate_bytes: Some(ql.protocol.invalidate_bytes),
        uses_ownership_lock: false,
        has_page_counter: false,
        supports_device_settings: false,
        editor_lite_pids: ql.transport.editor_lite_pids.to_vec(),
    })
}

fn brother_ql2_usb_metadata(
    ql2: &Ql2Model,
    brother_pid_counts: &HashMap<u16, usize>,
) -> Option<CatalogUsbRule> {
    if !ql2.connections.usb {
        return None;
    }
    let usb = ql2.agent_identifiers.usb?;
    let pids = usb.pids.to_vec();
    let requires_disambiguation = pids.is_empty()
        || usb.pid_conflict_note.is_some()
        || pids
            .iter()
            .any(|pid| brother_pid_counts.get(pid).copied().unwrap_or(0) > 1);
    let mut aliases = vec![ql2.name.to_owned()];
    push_unique_ci(&mut aliases, ql2.display_name);
    if let Some(mdl) = usb.device_id_model {
        push_unique_ci(&mut aliases, mdl);
    }
    Some(CatalogUsbRule {
        vid: usb.vid,
        pids,
        requires_disambiguation,
        device_id_models: aliases,
        hardware_ids: vec![],
        series_code: Some(ql2.series_code),
        model_code: Some(ql2.model_code),
        status_length: Some(32),
        invalidate_bytes: Some(ql2.protocol.invalidate_bytes),
        uses_ownership_lock: false,
        has_page_counter: false,
        supports_device_settings: false,
        editor_lite_pids: vec![],
    })
}

fn brother_tdrj_usb_metadata(
    tdrj: &brother_tdrj::TdRjModel,
    brother_pid_counts: &HashMap<u16, usize>,
) -> Option<CatalogUsbRule> {
    if !tdrj.connections.usb {
        return None;
    }
    let pids: Vec<u16> = tdrj.identifiers.usb.pid.into_iter().collect();
    let requires_disambiguation = pids.is_empty()
        || pids
            .iter()
            .any(|pid| brother_pid_counts.get(pid).copied().unwrap_or(0) > 1);
    let mut aliases = vec![tdrj.short_name.to_owned()];
    // Dual-DPI TD-23xxD models share a base IEEE-1284 model token without the DPI suffix
    // (e.g. "TD-2350D"); adding the shared base token to both variants lets USB identification
    // retain them as an ambiguous Candidate until `ESC i S` confirms `(series_code, model_code)`.
    for suffix in [" (203 dpi)", " (300 dpi)"] {
        if let Some(base) = tdrj.short_name.strip_suffix(suffix) {
            push_unique_ci(&mut aliases, base);
        }
    }
    for alias in brother_tdrj::all_aliases() {
        if alias.base_model.eq_ignore_ascii_case(tdrj.short_name) {
            push_unique_ci(&mut aliases, alias.short_name);
        }
    }
    Some(CatalogUsbRule {
        vid: tdrj.identifiers.usb.vid,
        pids,
        requires_disambiguation,
        device_id_models: aliases,
        hardware_ids: vec![],
        series_code: Some(tdrj.series_code),
        model_code: Some(tdrj.model_code),
        status_length: Some(32),
        invalidate_bytes: Some(tdrj.invalidate_bytes),
        uses_ownership_lock: false,
        has_page_counter: false,
        supports_device_settings: false,
        editor_lite_pids: vec![],
    })
}

fn brother_fbpl_usb_metadata(
    fbpl: &FbplModelSpec,
    brother_pid_counts: &HashMap<u16, usize>,
) -> Option<CatalogUsbRule> {
    if !fbpl.connections.usb {
        return None;
    }
    let pids: Vec<u16> = fbpl.identifiers.usb.pid.into_iter().collect();
    let requires_disambiguation = pids.is_empty()
        || pids
            .iter()
            .any(|pid| brother_pid_counts.get(pid).copied().unwrap_or(0) > 1);
    let mut aliases = vec![fbpl.identifiers.usb.model_token.to_owned()];
    push_unique_ci(&mut aliases, fbpl.name);
    push_unique_ci(&mut aliases, fbpl.catalog_name);
    Some(CatalogUsbRule {
        vid: fbpl.identifiers.usb.vid,
        pids,
        requires_disambiguation,
        device_id_models: aliases,
        hardware_ids: vec![],
        // FBPL does not speak 32-byte `ESC i S`; leave series/model codes unset so 32-byte
        // status refinement never maps a raster status code to an FBPL model.
        series_code: None,
        model_code: None,
        status_length: Some(8),
        invalidate_bytes: None,
        uses_ownership_lock: false,
        has_page_counter: false,
        supports_device_settings: false,
        editor_lite_pids: vec![],
    })
}

fn brother_vc500w_usb_metadata(
    vc: &Vc500wModel,
    brother_pid_counts: &HashMap<u16, usize>,
) -> Option<CatalogUsbRule> {
    if !vc.connections.usb {
        return None;
    }
    let usb = vc.agent_identifiers.usb?;
    let pids = vec![usb.pid];
    let requires_disambiguation = brother_pid_counts.get(&usb.pid).copied().unwrap_or(0) > 1;
    let mut aliases = vec![vc.name.to_owned()];
    push_unique_ci(&mut aliases, vc.display_name);
    push_unique_ci(&mut aliases, usb.device_id_model);
    Some(CatalogUsbRule {
        vid: usb.vid,
        pids,
        requires_disambiguation,
        device_id_models: aliases,
        hardware_ids: usb.hardware_id.into_iter().map(str::to_owned).collect(),
        // VC-500W speaks XML over USB, not 32-byte `ESC i S`.
        series_code: None,
        model_code: None,
        status_length: None,
        invalidate_bytes: None,
        uses_ownership_lock: false,
        has_page_counter: false,
        supports_device_settings: false,
        editor_lite_pids: vec![],
    })
}

fn brother_bt_classic_metadata(model: &Model) -> Option<CatalogBtClassicRule> {
    let brother = model.brother()?;
    let bt = brother.agent_identifiers.bluetooth_classic?;
    Some(CatalogBtClassicRule {
        spp_uuid: bt.spp_uuid.to_owned(),
        name_filters: bt.name_filters.iter().map(|s| (*s).to_owned()).collect(),
        status_command: bt.status_command.to_owned(),
        insecure_rfcomm: bt.insecure_rfcomm,
        series_code: Some(brother.agent_identifiers.status.series_code),
        model_code: Some(brother.agent_identifiers.status.model_code),
        invalidate_bytes: Some(brother.series.invalidate_bytes),
        has_page_counter: false,
    })
}

fn brother_ql_bt_classic_metadata(ql: &QlModel) -> Option<CatalogBtClassicRule> {
    if !ql.connections.bluetooth_classic {
        return None;
    }
    let bt = ql.agent_identifiers.bluetooth_classic?;
    Some(CatalogBtClassicRule {
        spp_uuid: bt.spp_uuid.to_owned(),
        name_filters: bt.name_filters.iter().map(|s| (*s).to_owned()).collect(),
        status_command: bt.status_command.to_owned(),
        insecure_rfcomm: false,
        series_code: Some(ql.series_code),
        model_code: Some(ql.model_code),
        invalidate_bytes: Some(ql.protocol.invalidate_bytes),
        has_page_counter: false,
    })
}

fn brother_ql2_bt_classic_metadata(ql2: &Ql2Model) -> Option<CatalogBtClassicRule> {
    if !ql2.connections.bluetooth_classic {
        return None;
    }
    let bt = ql2.agent_identifiers.bluetooth_classic?;
    Some(CatalogBtClassicRule {
        spp_uuid: bt.spp_uuid.to_owned(),
        name_filters: bt.name_filters.iter().map(|s| (*s).to_owned()).collect(),
        status_command: bt.status_command.to_owned(),
        insecure_rfcomm: bt.insecure_rfcomm,
        series_code: Some(ql2.series_code),
        model_code: Some(ql2.model_code),
        invalidate_bytes: Some(ql2.protocol.invalidate_bytes),
        has_page_counter: false,
    })
}

fn brother_tdrj_bt_classic_metadata(
    tdrj: &brother_tdrj::TdRjModel,
) -> Option<CatalogBtClassicRule> {
    if !tdrj.connections.bluetooth_classic {
        return None;
    }
    let bt = tdrj.identifiers.bluetooth_classic?;
    Some(CatalogBtClassicRule {
        spp_uuid: bt.spp_uuid.to_owned(),
        name_filters: vec![],
        status_command: "1B 69 53".to_owned(),
        insecure_rfcomm: false,
        series_code: Some(tdrj.series_code),
        model_code: Some(tdrj.model_code),
        invalidate_bytes: Some(tdrj.invalidate_bytes),
        has_page_counter: false,
    })
}

fn brother_fbpl_bt_classic_metadata(fbpl: &FbplModelSpec) -> Option<CatalogBtClassicRule> {
    if !fbpl.connections.bluetooth_classic {
        return None;
    }
    let bt = fbpl.identifiers.bluetooth_classic?;
    let mut name_filters: Vec<String> = bt.name_filters.iter().map(|s| (*s).to_owned()).collect();
    push_unique_ci(&mut name_filters, fbpl.identifiers.usb.model_token);
    push_unique_ci(&mut name_filters, fbpl.name);
    Some(CatalogBtClassicRule {
        spp_uuid: bt.spp_uuid.to_owned(),
        name_filters,
        status_command: bt.status_command.to_owned(),
        insecure_rfcomm: false,
        // FBPL does not speak 32-byte `ESC i S`.
        series_code: None,
        model_code: None,
        invalidate_bytes: None,
        has_page_counter: false,
    })
}

fn epson_bt_classic_metadata(model: &Model) -> Option<CatalogBtClassicRule> {
    let epson = model.epson()?;
    let bt = epson.agent_identifiers.bluetooth_classic?;
    Some(CatalogBtClassicRule {
        spp_uuid: bt.spp_uuid.to_owned(),
        name_filters: bt.name_filters.iter().map(|s| (*s).to_owned()).collect(),
        status_command: bt.status_command.to_owned(),
        insecure_rfcomm: false,
        series_code: None,
        model_code: None,
        invalidate_bytes: None,
        has_page_counter: bt.status_command.eq_ignore_ascii_case("I"),
    })
}

fn brother_ble_metadata(model: &Model) -> Option<CatalogBleRule> {
    let brother = model.brother()?;
    let ble = brother.agent_identifiers.ble?;
    Some(CatalogBleRule {
        protocol: CatalogBleProtocol::BrotherGatt,
        service_uuid: ble.service_uuid.to_owned(),
        tx_uuid: ble.tx_uuid.to_owned(),
        rx_uuid: ble.rx_uuid.to_owned(),
        write_notify_uuid: ble.write_notify_uuid.map(str::to_owned),
        notify_uuid: ble.notify_uuid.map(str::to_owned),
        flow_control_uuid: None,
        cccd_uuid: ble.cccd_uuid.map(str::to_owned),
        mtu_request: ble.mtu_request,
        name_filters: vec![model.name.to_owned()],
        local_name_pattern: ble.local_name_pattern.map(str::to_owned),
        status_command: Some("1B 69 53".to_owned()),
        series_code: Some(brother.agent_identifiers.status.series_code),
        model_code: Some(brother.agent_identifiers.status.model_code),
        status_length: Some(32),
        invalidate_bytes: Some(brother.series.invalidate_bytes),
        speed_type: None,
        has_page_counter: false,
    })
}

fn epson_ble_metadata(model: &Model) -> Option<CatalogBleRule> {
    let epson = model.epson()?;
    let ble = epson.agent_identifiers.ble?;
    let mut name_filters = vec![ble.name_filter.to_owned()];
    push_unique_ci(&mut name_filters, &format!("{}@", ble.name_filter));
    Some(CatalogBleRule {
        protocol: CatalogBleProtocol::EpsonDsps,
        service_uuid: ble.service_uuid.to_owned(),
        tx_uuid: ble.tx_uuid.to_owned(),
        rx_uuid: ble.rx_uuid.to_owned(),
        write_notify_uuid: None,
        notify_uuid: None,
        flow_control_uuid: Some(ble.flow_control_uuid.to_owned()),
        cccd_uuid: Some(ble.cccd_uuid.to_owned()),
        mtu_request: Some(247),
        name_filters,
        local_name_pattern: None,
        status_command: Some("I".to_owned()),
        series_code: None,
        model_code: None,
        status_length: Some(epson.status_length),
        invalidate_bytes: None,
        speed_type: Some(ble.speed_type),
        has_page_counter: matches!(epson.status_length, 20 | 22 | 78),
    })
}

#[derive(Default)]
struct WifiDirectExtras {
    series_code: Option<u8>,
    model_code: Option<u8>,
    status_length: Option<u8>,
    invalidate_bytes: Option<usize>,
    supports_tape_feed: bool,
    supports_device_settings: bool,
    supports_cancel: bool,
}

fn build_wifi_direct_rule(
    wd: WifiDirectIdentifier,
    extras: WifiDirectExtras,
) -> CatalogWifiDirectRule {
    CatalogWifiDirectRule {
        protocol: match wd.protocol {
            WifiDirectProtocol::BrotherSnmpTcp9100 => WifiDirectNetProtocol::BrotherSnmpTcp9100,
            WifiDirectProtocol::BrotherQl2SnmpTcp9100 => {
                WifiDirectNetProtocol::BrotherQl2SnmpTcp9100
            }
            WifiDirectProtocol::BrotherVc500wTcp9100 => WifiDirectNetProtocol::BrotherVc500wTcp9100,
            WifiDirectProtocol::EpsonTprtTcp9100 => WifiDirectNetProtocol::EpsonTprtTcp9100,
        },
        ssid_prefixes: wd.ssid_prefixes.iter().map(|s| (*s).to_owned()).collect(),
        ssid_model_tokens: wd
            .ssid_model_tokens
            .iter()
            .map(|s| (*s).to_owned())
            .collect(),
        default_password_policy: match wd.default_password_policy {
            WifiDirectPasswordPolicy::Open => WifiDirectDefaultPasswordPolicy::Open,
            WifiDirectPasswordPolicy::FixedOnce => WifiDirectDefaultPasswordPolicy::FixedOnce,
            WifiDirectPasswordPolicy::BrotherPrefixSerial5Once => {
                WifiDirectDefaultPasswordPolicy::BrotherPrefixSerial5Once
            }
            WifiDirectPasswordPolicy::UserRequired => WifiDirectDefaultPasswordPolicy::UserRequired,
        },
        default_password_hint: wd.default_password_hint.map(str::to_owned),
        fallback_ip: wd.fallback_ip,
        tcp_port: wd.tcp_port,
        series_code: extras.series_code,
        model_code: extras.model_code,
        status_length: extras.status_length,
        invalidate_bytes: extras.invalidate_bytes,
        supports_tape_feed: extras.supports_tape_feed,
        supports_device_settings: extras.supports_device_settings,
        supports_cancel: extras.supports_cancel,
    }
}

/// Builds the whitelist catalog from `models::all()`.
pub fn build_catalog() -> AgentCatalog {
    let mut epson_vid_pid_counts: HashMap<(u16, u16), usize> = HashMap::new();
    let mut brother_pid_counts: HashMap<u16, usize> = HashMap::new();
    for m in models::all() {
        if let Some(usb) = m.epson().and_then(|e| e.agent_identifiers.usb) {
            for &pid in usb.pids {
                *epson_vid_pid_counts.entry((usb.vid, pid)).or_insert(0) += 1;
            }
        }
        if let Some(usb) = m.brother().and_then(|b| b.agent_identifiers.usb) {
            for &pid in usb.pids {
                *brother_pid_counts.entry(pid).or_insert(0) += 1;
            }
        }
        if let Some(usb) = m.brother_ql().and_then(|ql| ql.agent_identifiers.usb) {
            *brother_pid_counts.entry(usb.pid).or_insert(0) += 1;
        }
        if let Some(usb) = m.brother_ql2().and_then(|ql2| ql2.agent_identifiers.usb) {
            for &pid in usb.pids {
                *brother_pid_counts.entry(pid).or_insert(0) += 1;
            }
        }
        if let Some(pid) = m.brother_tdrj().and_then(|t| t.identifiers.usb.pid) {
            *brother_pid_counts.entry(pid).or_insert(0) += 1;
        }
        if let Some(pid) = m.brother_fbpl().and_then(|f| f.identifiers.usb.pid) {
            *brother_pid_counts.entry(pid).or_insert(0) += 1;
        }
        if let Some(usb) = m.brother_vc500w().and_then(|vc| vc.agent_identifiers.usb) {
            *brother_pid_counts.entry(usb.pid).or_insert(0) += 1;
        }
    }

    let mut entries = Vec::with_capacity(models::all().len());
    for m in models::all() {
        if let Some(brother) = m.brother() {
            let wifi_direct = brother.agent_identifiers.wifi_direct.map(|wd| {
                build_wifi_direct_rule(
                    wd,
                    WifiDirectExtras {
                        series_code: Some(brother.agent_identifiers.status.series_code),
                        model_code: Some(brother.agent_identifiers.status.model_code),
                        status_length: Some(32),
                        invalidate_bytes: Some(brother.series.invalidate_bytes),
                        ..Default::default()
                    },
                )
            });
            entries.push(CatalogModel {
                adapter: m.adapter.to_owned(),
                manufacturer: m.manufacturer.to_owned(),
                model: m.name.to_owned(),
                protocol_family: Some(brother.series.family.id().to_owned()),
                requires_local_agent: !m.has_network(),
                usb: brother_usb_metadata(m, &brother_pid_counts),
                bluetooth_classic: brother_bt_classic_metadata(m),
                ble: brother_ble_metadata(m),
                wifi_direct,
            });
        } else if let Some(ql) = m.brother_ql() {
            let usb = brother_ql_usb_metadata(ql, &brother_pid_counts);
            let bt = brother_ql_bt_classic_metadata(ql);
            let wifi_direct = ql.agent_identifiers.wifi_direct.map(|wd| {
                build_wifi_direct_rule(
                    wd,
                    WifiDirectExtras {
                        series_code: Some(ql.series_code),
                        model_code: Some(ql.model_code),
                        status_length: Some(32),
                        invalidate_bytes: Some(ql.protocol.invalidate_bytes),
                        ..Default::default()
                    },
                )
            });
            if usb.is_some() || bt.is_some() || wifi_direct.is_some() {
                entries.push(CatalogModel {
                    adapter: m.adapter.to_owned(),
                    manufacturer: m.manufacturer.to_owned(),
                    model: m.name.to_owned(),
                    protocol_family: Some("ql-g".to_owned()),
                    requires_local_agent: !m.has_network(),
                    usb,
                    bluetooth_classic: bt,
                    ble: None,
                    wifi_direct,
                });
            }
        } else if let Some(ql2) = m.brother_ql2() {
            let usb = brother_ql2_usb_metadata(ql2, &brother_pid_counts);
            let bt = brother_ql2_bt_classic_metadata(ql2);
            let wifi_direct = ql2.agent_identifiers.wifi_direct.map(|wd| {
                build_wifi_direct_rule(
                    wd,
                    WifiDirectExtras {
                        series_code: Some(ql2.series_code),
                        model_code: Some(ql2.model_code),
                        status_length: Some(32),
                        invalidate_bytes: Some(ql2.protocol.invalidate_bytes),
                        supports_cancel: true,
                        ..Default::default()
                    },
                )
            });
            if usb.is_some() || bt.is_some() || wifi_direct.is_some() {
                entries.push(CatalogModel {
                    adapter: m.adapter.to_owned(),
                    manufacturer: m.manufacturer.to_owned(),
                    model: m.name.to_owned(),
                    protocol_family: Some("ql2-bson".to_owned()),
                    requires_local_agent: !m.has_network(),
                    usb,
                    bluetooth_classic: bt,
                    ble: None,
                    wifi_direct,
                });
            }
        } else if let Some(tdrj) = m.brother_tdrj() {
            let usb = brother_tdrj_usb_metadata(tdrj, &brother_pid_counts);
            let bt = brother_tdrj_bt_classic_metadata(tdrj);
            let wifi_direct = tdrj.identifiers.wifi_direct.map(|wd| {
                build_wifi_direct_rule(
                    wd,
                    WifiDirectExtras {
                        series_code: Some(tdrj.series_code),
                        model_code: Some(tdrj.model_code),
                        status_length: Some(32),
                        invalidate_bytes: Some(tdrj.invalidate_bytes),
                        ..Default::default()
                    },
                )
            });
            if usb.is_some() || bt.is_some() || wifi_direct.is_some() {
                entries.push(CatalogModel {
                    adapter: m.adapter.to_owned(),
                    manufacturer: m.manufacturer.to_owned(),
                    model: m.name.to_owned(),
                    protocol_family: Some(tdrj.family.id().to_owned()),
                    requires_local_agent: !m.has_network(),
                    usb,
                    bluetooth_classic: bt,
                    ble: None,
                    wifi_direct,
                });
            }
        } else if let Some(fbpl) = m.brother_fbpl() {
            let usb = brother_fbpl_usb_metadata(fbpl, &brother_pid_counts);
            let bt = brother_fbpl_bt_classic_metadata(fbpl);
            if usb.is_some() || bt.is_some() {
                entries.push(CatalogModel {
                    adapter: m.adapter.to_owned(),
                    manufacturer: m.manufacturer.to_owned(),
                    model: m.name.to_owned(),
                    protocol_family: Some("fbpl-series43".to_owned()),
                    requires_local_agent: !m.has_network(),
                    usb,
                    bluetooth_classic: bt,
                    ble: None,
                    wifi_direct: None,
                });
            }
        } else if let Some(vc) = m.brother_vc500w() {
            let usb = brother_vc500w_usb_metadata(vc, &brother_pid_counts);
            let wifi_direct = vc
                .agent_identifiers
                .wifi_direct
                .map(|wd| build_wifi_direct_rule(wd, WifiDirectExtras::default()));
            if usb.is_some() || wifi_direct.is_some() {
                entries.push(CatalogModel {
                    adapter: m.adapter.to_owned(),
                    manufacturer: m.manufacturer.to_owned(),
                    model: m.name.to_owned(),
                    protocol_family: Some("vc-zink".to_owned()),
                    requires_local_agent: !m.has_network(),
                    usb,
                    bluetooth_classic: None,
                    ble: None,
                    wifi_direct,
                });
            }
        } else if let Some(epson) = m.epson() {
            let usb = epson.agent_identifiers.usb.map(|id| {
                let pids = if id.pids.is_empty() {
                    vec![id.pid]
                } else {
                    id.pids.to_vec()
                };
                let shared = pids.iter().any(|&pid| {
                    epson_vid_pid_counts
                        .get(&(id.vid, pid))
                        .copied()
                        .unwrap_or(0)
                        > 1
                });
                let mut aliases = vec![id.device_id_model.to_owned()];
                if !aliases
                    .iter()
                    .any(|alias| alias.eq_ignore_ascii_case(m.name))
                {
                    aliases.push(m.name.to_owned());
                }
                let uses_lock = matches!(epson.status_length, 20 | 22 | 78);
                CatalogUsbRule {
                    vid: id.vid,
                    pids,
                    requires_disambiguation: shared,
                    device_id_models: aliases,
                    hardware_ids: id.hardware_id.into_iter().map(str::to_owned).collect(),
                    series_code: None,
                    model_code: None,
                    status_length: Some(epson.status_length),
                    invalidate_bytes: None,
                    uses_ownership_lock: uses_lock,
                    has_page_counter: uses_lock,
                    supports_device_settings: epson.supports_device_settings(),
                    editor_lite_pids: vec![],
                }
            });
            let wifi_direct = epson.agent_identifiers.wifi_direct.map(|wd| {
                build_wifi_direct_rule(
                    wd,
                    WifiDirectExtras {
                        status_length: Some(epson.status_length),
                        supports_tape_feed: true,
                        supports_device_settings: epson.supports_device_settings(),
                        ..Default::default()
                    },
                )
            });
            entries.push(CatalogModel {
                adapter: m.adapter.to_owned(),
                manufacturer: m.manufacturer.to_owned(),
                model: m.name.to_owned(),
                protocol_family: Some(epson.family.id().to_owned()),
                requires_local_agent: !m.has_network(),
                usb,
                bluetooth_classic: epson_bt_classic_metadata(m),
                ble: epson_ble_metadata(m),
                wifi_direct,
            });
        }
    }

    AgentCatalog {
        catalog_version: lp_agent_proto::catalog::CATALOG_SCHEMA_VERSION,
        catalog_hash: String::new(),
        allowed_vendors: ALLOWED_USB_VENDORS.to_vec(),
        models: entries,
    }
    .with_computed_hash()
}

/// Cached immutable catalog exported from the static model table.
pub fn current_catalog() -> &'static AgentCatalog {
    static CATALOG: OnceLock<AgentCatalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let cat = build_catalog();
        cat.verify_integrity()
            .expect("platform catalog integrity must pass");
        cat
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_catalog_is_valid_and_matches_agent_embedded_catalog() {
        let cat = current_catalog();
        assert!(cat.verify_integrity().is_ok());
        assert_eq!(cat.catalog_hash.len(), 64);
        assert!(cat.models.iter().filter(|m| m.usb.is_some()).count() >= 145);
        let embedded_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("crates/lp-agent/data/catalog.json");
        let raw = std::fs::read_to_string(embedded_path).expect("read embedded catalog");
        let embedded: AgentCatalog = serde_json::from_str(&raw).expect("parse embedded catalog");
        assert_eq!(cat.catalog_hash, embedded.catalog_hash);
    }
}
