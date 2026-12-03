//! Strict positive post-activation isolation proof for Linux NetworkManager secondary Wi-Fi Direct
//! connections.
//!
//! Fails closed whenever required NetworkManager D-Bus properties (`Default`, `Default6`,
//! `IP4Config` DNS & route properties, or active `IP6Config` DNS & route properties) are missing
//! or malformed, or when any DNS server or default/split-default route is present on the secondary
//! adapter.

use crate::wifi::{
    WifiError, WifiResult,
    linux::{
        net::LinuxDefaultRoute,
        nm::{prop_bool, prop_str, prop_u32},
    },
};
use std::{
    collections::HashMap,
    net::{Ipv4Addr, Ipv6Addr},
};
use zbus::OwnedVariant;

/// One parsed IPv4 route entry from NetworkManager `IP4Config.RouteData` / `IP4Config.Routes`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxIp4RouteEntry {
    pub dest: String,
    pub prefix: u32,
}

/// One parsed IPv6 route entry from NetworkManager `IP6Config.RouteData` / `IP6Config.Routes`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxIp6RouteEntry {
    pub dest: String,
    pub prefix: u32,
}

/// Positive isolation evidence extracted from live NetworkManager D-Bus objects (`Connection.Active`,
/// `IP4Config`, and optional `IP6Config`) after activation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxActivationIsolationEvidence {
    pub default4: bool,
    pub default6: bool,
    pub ip4_nameservers: Vec<String>,
    pub ip4_routes: Vec<LinuxIp4RouteEntry>,
    pub ip6_nameservers: Vec<String>,
    pub ip6_routes: Vec<LinuxIp6RouteEntry>,
}

/// Strictly parses IPv4 DNS nameservers from `org.freedesktop.NetworkManager.IP4Config`.
///
/// Requires at least one of `NameserverData` (`aa{sv}`) or `Nameservers` (`au`) to be present AND
/// strictly well-typed; missing or malformed properties return `Err` instead of pretending DNS is
/// empty.
pub fn parse_ip4_nameservers_strict(
    props: &HashMap<String, OwnedVariant>,
) -> WifiResult<Vec<String>> {
    let mut saw_field = false;
    let mut out = Vec::new();

    if let Some(val) = props.get("NameserverData") {
        saw_field = true;
        let entries = Vec::<HashMap<String, OwnedVariant>>::try_from(val.clone())
            .map_err(|err| WifiError::Io(format!("IP4Config.NameserverData 类型无效：{err}")))?;
        for entry in entries {
            let Some(addr) = prop_str(&entry, "address").filter(|s| !s.trim().is_empty()) else {
                return Err(WifiError::Io(
                    "IP4Config.NameserverData 条目缺少 address，无法核实 DNS 隔离".into(),
                ));
            };
            if !out.contains(&addr) {
                out.push(addr);
            }
        }
    }

    if let Some(val) = props.get("Nameservers") {
        saw_field = true;
        let raw_ns = Vec::<u32>::try_from(val.clone())
            .map_err(|err| WifiError::Io(format!("IP4Config.Nameservers 类型无效：{err}")))?;
        for word in raw_ns {
            let ip = Ipv4Addr::from(word.to_ne_bytes());
            if !ip.is_unspecified() {
                let s = ip.to_string();
                if !out.contains(&s) {
                    out.push(s);
                }
            }
        }
    }

    if !saw_field {
        return Err(WifiError::Io(
            "IP4Config 缺少 NameserverData/Nameservers 属性，无法核实 DNS 隔离".into(),
        ));
    }
    Ok(out)
}

/// Strictly parses IPv4 routes from `org.freedesktop.NetworkManager.IP4Config` (`RouteData` /
/// `Routes`). Missing or malformed properties return `Err`.
pub fn parse_ip4_routes_strict(
    props: &HashMap<String, OwnedVariant>,
) -> WifiResult<Vec<LinuxIp4RouteEntry>> {
    let mut saw_field = false;
    let mut out = Vec::new();

    if let Some(val) = props.get("RouteData") {
        saw_field = true;
        let entries = Vec::<HashMap<String, OwnedVariant>>::try_from(val.clone())
            .map_err(|err| WifiError::Io(format!("IP4Config.RouteData 类型无效：{err}")))?;
        for entry in entries {
            let Some(dest) = prop_str(&entry, "dest").filter(|s| !s.trim().is_empty()) else {
                return Err(WifiError::Io(
                    "IP4Config.RouteData 条目缺少 dest，无法核实路由隔离".into(),
                ));
            };
            let Some(prefix) = prop_u32(&entry, "prefix") else {
                return Err(WifiError::Io(
                    "IP4Config.RouteData 条目缺少 prefix，无法核实路由隔离".into(),
                ));
            };
            let route = LinuxIp4RouteEntry { dest, prefix };
            if !out.contains(&route) {
                out.push(route);
            }
        }
    }

    if let Some(val) = props.get("Routes") {
        saw_field = true;
        let raw_routes = Vec::<Vec<u32>>::try_from(val.clone())
            .map_err(|err| WifiError::Io(format!("IP4Config.Routes 类型无效：{err}")))?;
        for tuple in raw_routes {
            if tuple.len() < 2 {
                return Err(WifiError::Io(
                    "IP4Config.Routes 条目字段不足，无法核实路由隔离".into(),
                ));
            }
            let dest = Ipv4Addr::from(tuple[0].to_ne_bytes()).to_string();
            let prefix = tuple[1];
            let route = LinuxIp4RouteEntry { dest, prefix };
            if !out.contains(&route) {
                out.push(route);
            }
        }
    }

    if !saw_field {
        return Err(WifiError::Io(
            "IP4Config 缺少 RouteData/Routes 属性，无法核实路由隔离".into(),
        ));
    }
    Ok(out)
}

/// Strictly parses IPv6 DNS nameservers and routes from `org.freedesktop.NetworkManager.IP6Config`.
/// Missing or malformed DNS/route properties return `Err`.
pub fn parse_ip6_isolation_strict(
    props: &HashMap<String, OwnedVariant>,
) -> WifiResult<(Vec<String>, Vec<LinuxIp6RouteEntry>)> {
    let mut saw_dns = false;
    let mut nameservers = Vec::new();
    if let Some(val) = props.get("Nameservers") {
        saw_dns = true;
        let raw_list = Vec::<Vec<u8>>::try_from(val.clone())
            .map_err(|err| WifiError::Io(format!("IP6Config.Nameservers 类型无效：{err}")))?;
        for octets in raw_list {
            let Ok(arr): Result<[u8; 16], _> = octets.try_into() else {
                return Err(WifiError::Io(
                    "IP6Config.Nameservers 地址长度无效，无法核实 IPv6 DNS 隔离".into(),
                ));
            };
            let ip = Ipv6Addr::from(arr);
            if !ip.is_unspecified() {
                let s = ip.to_string();
                if !nameservers.contains(&s) {
                    nameservers.push(s);
                }
            }
        }
    }
    if let Some(val) = props.get("NameserverData") {
        saw_dns = true;
        let entries = Vec::<HashMap<String, OwnedVariant>>::try_from(val.clone())
            .map_err(|err| WifiError::Io(format!("IP6Config.NameserverData 类型无效：{err}")))?;
        for entry in entries {
            let Some(addr) = prop_str(&entry, "address").filter(|s| !s.trim().is_empty()) else {
                return Err(WifiError::Io(
                    "IP6Config.NameserverData 条目缺少 address，无法核实 IPv6 DNS 隔离".into(),
                ));
            };
            if !nameservers.contains(&addr) {
                nameservers.push(addr);
            }
        }
    }
    if !saw_dns {
        return Err(WifiError::Io(
            "IP6Config 缺少 Nameservers/NameserverData 属性，无法核实 IPv6 DNS 隔离".into(),
        ));
    }

    let mut saw_routes = false;
    let mut routes = Vec::new();
    if let Some(val) = props.get("RouteData") {
        saw_routes = true;
        let entries = Vec::<HashMap<String, OwnedVariant>>::try_from(val.clone())
            .map_err(|err| WifiError::Io(format!("IP6Config.RouteData 类型无效：{err}")))?;
        for entry in entries {
            let Some(dest) = prop_str(&entry, "dest").filter(|s| !s.trim().is_empty()) else {
                return Err(WifiError::Io(
                    "IP6Config.RouteData 条目缺少 dest，无法核实 IPv6 路由隔离".into(),
                ));
            };
            let Some(prefix) = prop_u32(&entry, "prefix") else {
                return Err(WifiError::Io(
                    "IP6Config.RouteData 条目缺少 prefix，无法核实 IPv6 路由隔离".into(),
                ));
            };
            let route = LinuxIp6RouteEntry { dest, prefix };
            if !routes.contains(&route) {
                routes.push(route);
            }
        }
    }
    if let Some(val) = props.get("Routes") {
        saw_routes = true;
        let raw_routes = Vec::<(Vec<u8>, u32, Vec<u8>, u32)>::try_from(val.clone())
            .map_err(|err| WifiError::Io(format!("IP6Config.Routes 类型无效：{err}")))?;
        for (dest_bytes, prefix, _, _) in raw_routes {
            let Ok(arr): Result<[u8; 16], _> = dest_bytes.try_into() else {
                return Err(WifiError::Io(
                    "IP6Config.Routes 地址长度无效，无法核实 IPv6 路由隔离".into(),
                ));
            };
            let route = LinuxIp6RouteEntry {
                dest: Ipv6Addr::from(arr).to_string(),
                prefix,
            };
            if !routes.contains(&route) {
                routes.push(route);
            }
        }
    }
    if !saw_routes {
        return Err(WifiError::Io(
            "IP6Config 缺少 RouteData/Routes 属性，无法核实 IPv6 路由隔离".into(),
        ));
    }

    Ok((nameservers, routes))
}

/// Extracts complete positive isolation evidence from NetworkManager D-Bus property maps.
pub fn extract_linux_isolation_evidence(
    ac_props: &HashMap<String, OwnedVariant>,
    ip4_props: &HashMap<String, OwnedVariant>,
    ip6_props: Option<&HashMap<String, OwnedVariant>>,
) -> WifiResult<LinuxActivationIsolationEvidence> {
    let default4 = prop_bool(ac_props, "Default").ok_or_else(|| {
        WifiError::Io("激活连接缺少 Default 属性，无法核实默认路由隔离状态".into())
    })?;
    let default6 = prop_bool(ac_props, "Default6").ok_or_else(|| {
        WifiError::Io("激活连接缺少 Default6 属性，无法核实 IPv6 默认路由隔离状态".into())
    })?;
    let ip4_nameservers = parse_ip4_nameservers_strict(ip4_props)?;
    let ip4_routes = parse_ip4_routes_strict(ip4_props)?;
    let (ip6_nameservers, ip6_routes) = match ip6_props {
        Some(p6) => parse_ip6_isolation_strict(p6)?,
        None => (Vec::new(), Vec::new()),
    };
    Ok(LinuxActivationIsolationEvidence {
        default4,
        default6,
        ip4_nameservers,
        ip4_routes,
        ip6_nameservers,
        ip6_routes,
    })
}

fn is_v4_default_or_split_default(route: &LinuxIp4RouteEntry) -> bool {
    if route.prefix == 0 {
        return true;
    }
    if route.prefix == 1 {
        return matches!(
            route.dest.trim().parse::<Ipv4Addr>().ok(),
            Some(ip) if ip == Ipv4Addr::UNSPECIFIED || ip == Ipv4Addr::new(128, 0, 0, 0)
        );
    }
    false
}

fn is_v6_default_or_split_default(route: &LinuxIp6RouteEntry) -> bool {
    if route.prefix == 0 {
        return true;
    }
    if route.prefix == 1 {
        return matches!(
            route.dest.trim().parse::<Ipv6Addr>().ok(),
            Some(ip) if ip == Ipv6Addr::UNSPECIFIED || ip == Ipv6Addr::new(0x8000, 0, 0, 0, 0, 0, 0, 0)
        );
    }
    false
}

/// Verifies that positive isolation evidence proves NO default/split-default routes and NO DNS
/// nameservers exist on the activated secondary Wi-Fi Direct interface (both NM config and kernel
/// default routes when supplied).
pub(crate) fn verify_linux_isolation_evidence(
    ev: &LinuxActivationIsolationEvidence,
    dev_if_index: Option<u32>,
    kernel_default_routes: Option<&[LinuxDefaultRoute]>,
) -> WifiResult<()> {
    if ev.default4 || ev.default6 {
        return Err(WifiError::Io(
            "副网卡激活后仍承载默认路由，隔离未生效，已中止连接".into(),
        ));
    }
    if !ev.ip4_nameservers.is_empty() || !ev.ip6_nameservers.is_empty() {
        return Err(WifiError::Io(
            "副网卡激活后仍配置了 DNS 服务器，隔离未生效，已中止连接".into(),
        ));
    }
    if ev.ip4_routes.iter().any(is_v4_default_or_split_default) {
        return Err(WifiError::Io(
            "副网卡 IP4Config 存在默认或覆盖路由，隔离未生效，已中止连接".into(),
        ));
    }
    if ev.ip6_routes.iter().any(is_v6_default_or_split_default) {
        return Err(WifiError::Io(
            "副网卡 IP6Config 存在默认或覆盖路由，隔离未生效，已中止连接".into(),
        ));
    }
    if let (Some(idx), Some(routes)) = (dev_if_index, kernel_default_routes)
        && routes.iter().any(|r| r.if_index == idx)
    {
        return Err(WifiError::Io(
            "内核路由表检测到副网卡存在默认路由，隔离未生效，已中止连接".into(),
        ));
    }
    Ok(())
}
