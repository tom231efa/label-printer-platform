//! Compile-time feature-gated (`mock-wifi-cli`) JSON fixture loader for attaching
//! [`crate::wifi::mock::MockWifiDirectBackend`] to the real `lp-agent` binary in automated
//! hardware-free integration tests.
//!
//! This module is NOT compiled into default/release builds (`default = []`).

use crate::wifi::{
    Ipv4Cidr, PrimaryUplinkKind, UplinkHint, WifiLinkState,
    mock::{MockWifiAp, MockWifiDirectBackend, MockWifiNic},
};
use anyhow::{Context, Result, bail, ensure};
use lp_agent_proto::WifiSecurityKind;
use serde::Deserialize;
use std::{fs, net::Ipv4Addr, path::Path};

/// Environment variable specifying the JSON fixture path when built with `--features mock-wifi-cli`.
pub const MOCK_WIFI_FIXTURE_ENV: &str = "LP_AGENT_MOCK_WIFI_FIXTURE";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FixtureFile {
    #[serde(default = "default_true")]
    supported: bool,
    #[serde(default)]
    primary_uplink: Option<PrimaryUplinkKind>,
    #[serde(default)]
    uplink_hint: Option<FixtureUplinkHint>,
    #[serde(default)]
    nics: Vec<FixtureNic>,
    #[serde(default)]
    aps: Vec<FixtureAp>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FixtureUplinkHint {
    #[serde(default)]
    platform_local_ip: Option<Ipv4Addr>,
    #[serde(default)]
    platform_peer_ip: Option<Ipv4Addr>,
    #[serde(default)]
    protected_nic_ids: Vec<String>,
    #[serde(default)]
    protected_if_indices: Vec<u32>,
    #[serde(default)]
    uplink_ipv4_addrs: Vec<Ipv4Addr>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FixtureNic {
    nic_id: String,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    if_index: Option<u32>,
    #[serde(default)]
    mac_address: Option<String>,
    #[serde(default = "default_true")]
    is_physical_wifi: bool,
    #[serde(default = "default_true")]
    powered: bool,
    #[serde(default)]
    is_primary_uplink: bool,
    #[serde(default)]
    link_state: Option<String>,
    #[serde(default)]
    current_ssid: Option<String>,
    #[serde(default)]
    ipv4_addrs: Vec<Ipv4Addr>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FixtureAp {
    ssid: String,
    #[serde(default)]
    bssid: Option<String>,
    #[serde(default)]
    signal_percent: Option<u8>,
    #[serde(default)]
    security: Option<String>,
    #[serde(default = "default_true")]
    visible_in_scan: bool,
    #[serde(default)]
    passphrase: Option<String>,
    #[serde(default)]
    tcp_port: Option<u16>,
    #[serde(default)]
    udp_port: Option<u16>,
    #[serde(default)]
    snmp_port: Option<u16>,
}

const fn default_true() -> bool {
    true
}

/// Loads a [`MockWifiDirectBackend`] and [`UplinkHint`] from a JSON fixture file.
pub fn load_mock_wifi_fixture_from_path(
    path: &Path,
) -> Result<(MockWifiDirectBackend, UplinkHint)> {
    let raw = fs::read_to_string(path)
        .with_context(|| format!("读取模拟无线夹具文件失败: {}", path.display()))?;
    let fixture: FixtureFile = serde_json::from_str(&raw)
        .with_context(|| format!("解析模拟无线夹具文件失败: {}", path.display()))?;

    let backend = MockWifiDirectBackend::new();
    backend.set_supported(fixture.supported);
    if let Some(kind) = fixture.primary_uplink {
        backend.set_primary_uplink(kind);
    }

    for (idx, nic) in fixture.nics.into_iter().enumerate() {
        ensure!(!nic.nic_id.trim().is_empty(), "模拟网卡 nic_id 不能为空");
        let idx_u8 = u8::try_from(idx).unwrap_or(u8::MAX);
        let mut built = MockWifiNic::secondary(idx_u8);
        built.nic_id = nic.nic_id.trim().to_owned();
        if let Some(name) = nic.display_name {
            built.display_name = name;
        }
        if let Some(if_idx) = nic.if_index {
            built.if_index = if_idx;
        }
        if let Some(mac) = nic.mac_address {
            built.mac_address = mac;
        }
        built.is_physical_wifi = nic.is_physical_wifi;
        built.powered = nic.powered;
        built.is_primary_uplink = nic.is_primary_uplink;
        built.link_state = parse_link_state(nic.link_state.as_deref())?;
        built.current_ssid = nic.current_ssid;
        built.ipv4_addrs = nic
            .ipv4_addrs
            .into_iter()
            .map(|ip| Ipv4Cidr::new(ip, 24))
            .collect();
        backend.add_nic(built);
    }

    for (idx, ap) in fixture.aps.into_iter().enumerate() {
        ensure!(!ap.ssid.trim().is_empty(), "模拟网络 ssid 不能为空");
        let idx_u8 = u8::try_from(idx.saturating_add(1)).unwrap_or(u8::MAX);
        let security = parse_security(ap.security.as_deref())?;
        let mut built = MockWifiAp::custom(idx_u8, &ap.ssid, security, ap.passphrase.as_deref());
        if let Some(bssid) = ap.bssid {
            built.bssid = Some(bssid);
        }
        if let Some(sig) = ap.signal_percent {
            built.signal_percent = Some(sig);
        }
        built.visible_in_scan = ap.visible_in_scan;
        if ap.tcp_port.is_some() || ap.udp_port.is_some() || ap.snmp_port.is_some() {
            built = built.with_loopback_endpoints(ap.tcp_port, ap.udp_port, ap.snmp_port);
        }
        backend.add_ap(built);
    }

    let hint = match fixture.uplink_hint {
        Some(h) => {
            let uplink_ipv4_subnets = h
                .uplink_ipv4_addrs
                .iter()
                .map(|&ip| Ipv4Cidr::new(ip, 24))
                .collect();
            UplinkHint {
                platform_local_ip: h.platform_local_ip,
                platform_peer_ip: h.platform_peer_ip,
                protected_nic_ids: h.protected_nic_ids,
                protected_if_indices: h.protected_if_indices,
                uplink_ipv4_subnets,
                uplink_ipv4_addrs: h.uplink_ipv4_addrs,
                ..UplinkHint::default()
            }
        }
        None => UplinkHint::default(),
    };

    Ok((backend, hint))
}

fn parse_link_state(raw: Option<&str>) -> Result<WifiLinkState> {
    match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        None | Some("disconnected") => Ok(WifiLinkState::Disconnected),
        Some("connecting") => Ok(WifiLinkState::Connecting),
        Some("connected") => Ok(WifiLinkState::Connected),
        Some("unavailable") => Ok(WifiLinkState::Unavailable),
        Some(other) => bail!("不支持的模拟网卡状态: {other}"),
    }
}

fn parse_security(raw: Option<&str>) -> Result<WifiSecurityKind> {
    match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        None | Some("wpa2_psk") | Some("wpa2") => Ok(WifiSecurityKind::Wpa2Psk),
        Some("open") => Ok(WifiSecurityKind::Open),
        Some("unknown") => Ok(WifiSecurityKind::Unknown),
        Some(other) => bail!("不支持的模拟无线加密类型: {other}"),
    }
}
