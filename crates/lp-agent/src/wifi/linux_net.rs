//! Read-only Linux Netlink (`NETLINK_ROUTE` `RTM_GETROUTE`) route lookup for [`crate::wifi::linux`].
//!
//! Strictly read-only: only sends `RTM_GETROUTE` queries with bounded socket timeouts and reads
//! `/sys/class/net/*` via [`crate::wifi::linux::sysfs`]; never modifies kernel routes or links.

pub(crate) use crate::wifi::linux::sysfs::{
    LinuxSysfsNicEvidence, classify_sysfs_medium, is_known_wireless_sysfs,
    is_proven_physical_wired_ethernet, probe_sysfs_nic_evidence,
};
use crate::wifi::{
    UplinkHint, WifiError, WifiResult, is_local_or_loopback_ip, normalize_socket_addr,
};
use std::{
    collections::{HashMap, HashSet},
    ffi::{CStr, c_char},
    mem::{size_of, zeroed},
    net::{IpAddr, SocketAddr},
    os::fd::RawFd,
};

const NETLINK_IO_TIMEOUT_SECS: libc::time_t = 2;
const RT_TABLE_UNSPEC: u32 = 0;
const RT_TABLE_LOCAL_U32: u32 = libc::RT_TABLE_LOCAL as u32;

/// Linux UAPI `struct rtmsg` (`uapi/linux/rtnetlink.h`, 12 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct RtMsg {
    rtm_family: u8,
    rtm_dst_len: u8,
    rtm_src_len: u8,
    rtm_tos: u8,
    rtm_table: u8,
    rtm_protocol: u8,
    rtm_scope: u8,
    rtm_type: u8,
    rtm_flags: u32,
}

const _: () = assert!(size_of::<RtMsg>() == 12);

/// Result of resolving the live kernel route to one platform peer address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LinuxPeerRouteOutcome {
    /// Destination is loopback (`127.0.0.0/8`, `::1`), unspecified, or routed as `RTN_LOCAL`.
    LocalHost,
    /// Destination exits via a concrete outbound network interface.
    Interface {
        if_index: u32,
        if_name: Option<String>,
    },
    /// Kernel lookup failed or returned no usable outbound interface (fail closed -> `Unknown`).
    Unresolved,
}

/// One active kernel default route (`0.0.0.0/0` or `::/0`) returned by `RTM_GETROUTE` dump.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinuxDefaultRoute {
    pub family_v6: bool,
    pub if_index: u32,
    pub if_name: Option<String>,
    pub metric: u32,
    pub table: u32,
}

/// Combined live kernel route & sysfs physical-NIC snapshot used by Linux uplink classification.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LinuxLiveRouteSnapshot {
    pub peer_routes: Vec<LinuxPeerRouteOutcome>,
    pub default_routes: Vec<LinuxDefaultRoute>,
    pub sysfs_by_if: HashMap<String, LinuxSysfsNicEvidence>,
}

/// Returns the lowest-metric default-route interface set across IPv4 (`0.0.0.0/0`) and IPv6
/// (`::/0`) from kernel Netlink default routes.
pub(crate) fn lowest_metric_linux_default_routes(
    routes: &[LinuxDefaultRoute],
) -> Vec<&LinuxDefaultRoute> {
    let mut out = Vec::new();
    for family_v6 in [false, true] {
        let min_metric = routes
            .iter()
            .filter(|r| r.family_v6 == family_v6 && r.if_index != 0)
            .map(|r| r.metric)
            .min();
        if let Some(min_m) = min_metric {
            for r in routes
                .iter()
                .filter(|r| r.family_v6 == family_v6 && r.if_index != 0 && r.metric == min_m)
            {
                out.push(r);
            }
        }
    }
    out
}

/// Returns cached sysfs evidence for `ip_interface`/`interface`, probing `/sys/class/net` if absent.
pub(crate) fn lookup_sysfs_evidence(
    live_routes: &LinuxLiveRouteSnapshot,
    ip_interface: &str,
    interface: &str,
) -> Option<LinuxSysfsNicEvidence> {
    let target = if !ip_interface.is_empty() {
        ip_interface
    } else {
        interface
    };
    if target.is_empty() {
        return None;
    }
    Some(
        live_routes
            .sysfs_by_if
            .get(target)
            .cloned()
            .unwrap_or_else(|| probe_sysfs_nic_evidence(target)),
    )
}

struct OwnedNetlinkFd(RawFd);

impl Drop for OwnedNetlinkFd {
    fn drop(&mut self) {
        if self.0 >= 0 {
            // SAFETY: `self.0` is an exclusively owned file descriptor opened by `open_netlink_route`.
            unsafe {
                libc::close(self.0);
            }
            self.0 = -1;
        }
    }
}

fn open_netlink_route() -> WifiResult<OwnedNetlinkFd> {
    let fd = unsafe {
        libc::socket(
            libc::AF_NETLINK,
            libc::SOCK_DGRAM | libc::SOCK_CLOEXEC,
            libc::NETLINK_ROUTE,
        )
    };
    if fd < 0 {
        return Err(WifiError::Io(format!(
            "打开 Linux Netlink 路由套接字失败：{}",
            std::io::Error::last_os_error()
        )));
    }
    let guard = OwnedNetlinkFd(fd);

    let tv = libc::timeval {
        tv_sec: NETLINK_IO_TIMEOUT_SECS,
        tv_usec: 0,
    };
    unsafe {
        let _ = libc::setsockopt(
            guard.0,
            libc::SOL_SOCKET,
            libc::SO_RCVTIMEO,
            (&raw const tv).cast(),
            size_of::<libc::timeval>() as libc::socklen_t,
        );
        let _ = libc::setsockopt(
            guard.0,
            libc::SOL_SOCKET,
            libc::SO_SNDTIMEO,
            (&raw const tv).cast(),
            size_of::<libc::timeval>() as libc::socklen_t,
        );
    }

    let mut sa: libc::sockaddr_nl = unsafe { zeroed() };
    sa.nl_family = libc::AF_NETLINK as libc::sa_family_t;
    let rc = unsafe {
        libc::bind(
            guard.0,
            (&raw const sa).cast::<libc::sockaddr>(),
            size_of::<libc::sockaddr_nl>() as libc::socklen_t,
        )
    };
    if rc < 0 {
        return Err(WifiError::Io(format!(
            "绑定 Linux Netlink 路由套接字失败：{}",
            std::io::Error::last_os_error()
        )));
    }
    Ok(guard)
}

fn align4(len: usize) -> usize {
    (len + 3) & !3
}

fn push_rta(buf: &mut Vec<u8>, rta_type: u16, payload: &[u8]) {
    let rta_len = (size_of::<libc::rtattr>() + payload.len()) as u16;
    let hdr = libc::rtattr { rta_len, rta_type };
    let hdr_bytes = unsafe {
        std::slice::from_raw_parts((&raw const hdr).cast::<u8>(), size_of::<libc::rtattr>())
    };
    buf.extend_from_slice(hdr_bytes);
    buf.extend_from_slice(payload);
    let pad = align4(buf.len()) - buf.len();
    buf.resize(buf.len() + pad, 0);
}

fn send_netlink_request(fd: RawFd, req: &[u8]) -> WifiResult<()> {
    let mut dst: libc::sockaddr_nl = unsafe { zeroed() };
    dst.nl_family = libc::AF_NETLINK as libc::sa_family_t;
    let sent = unsafe {
        libc::sendto(
            fd,
            req.as_ptr().cast(),
            req.len(),
            0,
            (&raw const dst).cast::<libc::sockaddr>(),
            size_of::<libc::sockaddr_nl>() as libc::socklen_t,
        )
    };
    if sent < 0 || (sent as usize) != req.len() {
        return Err(WifiError::Io(format!(
            "发送 Linux Netlink 路由查询失败：{}",
            std::io::Error::last_os_error()
        )));
    }
    Ok(())
}

fn build_getroute_message(flags: u16, seq: u32, rtm: RtMsg, attrs: &[(u16, Vec<u8>)]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(64);
    buf.resize(size_of::<libc::nlmsghdr>(), 0);
    let rtm_bytes =
        unsafe { std::slice::from_raw_parts((&raw const rtm).cast::<u8>(), size_of::<RtMsg>()) };
    buf.extend_from_slice(rtm_bytes);
    for (rta_type, payload) in attrs {
        push_rta(&mut buf, *rta_type, payload);
    }
    let nlh = libc::nlmsghdr {
        nlmsg_len: buf.len() as u32,
        nlmsg_type: libc::RTM_GETROUTE,
        nlmsg_flags: flags,
        nlmsg_seq: seq,
        nlmsg_pid: 0,
    };
    let nlh_bytes = unsafe {
        std::slice::from_raw_parts((&raw const nlh).cast::<u8>(), size_of::<libc::nlmsghdr>())
    };
    buf[..size_of::<libc::nlmsghdr>()].copy_from_slice(nlh_bytes);
    buf
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedRouteMsg {
    rtm_family: u8,
    rtm_dst_len: u8,
    rtm_type: u8,
    table: u32,
    oif: Option<u32>,
    metric: u32,
}

fn parse_rtm_newroute_payload(payload: &[u8]) -> Option<ParsedRouteMsg> {
    if payload.len() < size_of::<RtMsg>() {
        return None;
    }
    let rtm: RtMsg = unsafe { std::ptr::read_unaligned(payload.as_ptr().cast::<RtMsg>()) };
    let mut table = u32::from(rtm.rtm_table);
    let mut oif: Option<u32> = None;
    let mut metric: u32 = 0;

    let mut offset = align4(size_of::<RtMsg>());
    while offset + size_of::<libc::rtattr>() <= payload.len() {
        let rta: libc::rtattr =
            unsafe { std::ptr::read_unaligned(payload[offset..].as_ptr().cast::<libc::rtattr>()) };
        let rta_len = rta.rta_len as usize;
        if rta_len < size_of::<libc::rtattr>() || offset + rta_len > payload.len() {
            break;
        }
        let val = &payload[offset + size_of::<libc::rtattr>()..offset + rta_len];
        match rta.rta_type {
            t if t == libc::RTA_OIF && val.len() >= 4 => {
                oif = Some(u32::from_ne_bytes(val[..4].try_into().ok()?));
            }
            t if t == libc::RTA_PRIORITY && val.len() >= 4 => {
                metric = u32::from_ne_bytes(val[..4].try_into().ok()?);
            }
            t if t == libc::RTA_TABLE && val.len() >= 4 => {
                table = u32::from_ne_bytes(val[..4].try_into().ok()?);
            }
            _ => {}
        }
        let step = align4(rta_len);
        if step == 0 {
            break;
        }
        offset = offset.saturating_add(step);
    }

    Some(ParsedRouteMsg {
        rtm_family: rtm.rtm_family,
        rtm_dst_len: rtm.rtm_dst_len,
        rtm_type: rtm.rtm_type,
        table,
        oif,
        metric,
    })
}

fn recv_netlink_routes(
    fd: RawFd,
    expected_seq: u32,
    expect_multipart: bool,
) -> WifiResult<Result<Vec<ParsedRouteMsg>, i32>> {
    let mut buf = vec![0u8; 16 * 1024];
    let mut routes = Vec::new();
    loop {
        let n = unsafe { libc::recv(fd, buf.as_mut_ptr().cast(), buf.len(), 0) };
        if n < 0 {
            return Err(WifiError::Io(format!(
                "接收 Linux Netlink 路由响应失败：{}",
                std::io::Error::last_os_error()
            )));
        }
        let data = &buf[..(n as usize)];
        let mut offset = 0usize;
        let mut saw_done = false;
        let mut saw_reply = false;
        while offset + size_of::<libc::nlmsghdr>() <= data.len() {
            let nlh: libc::nlmsghdr = unsafe {
                std::ptr::read_unaligned(data[offset..].as_ptr().cast::<libc::nlmsghdr>())
            };
            let msg_len = nlh.nlmsg_len as usize;
            if msg_len < size_of::<libc::nlmsghdr>() || offset + msg_len > data.len() {
                break;
            }
            let payload = &data[offset + size_of::<libc::nlmsghdr>()..offset + msg_len];
            if nlh.nlmsg_seq == expected_seq {
                if i32::from(nlh.nlmsg_type) == libc::NLMSG_DONE {
                    saw_done = true;
                    break;
                }
                if i32::from(nlh.nlmsg_type) == libc::NLMSG_ERROR {
                    if payload.len() >= 4 {
                        let code = i32::from_ne_bytes(payload[..4].try_into().unwrap_or([0; 4]));
                        if code != 0 {
                            return Ok(Err(-code));
                        }
                    }
                    saw_done = true;
                    break;
                }
                if nlh.nlmsg_type == libc::RTM_NEWROUTE
                    && let Some(parsed) = parse_rtm_newroute_payload(payload)
                {
                    routes.push(parsed);
                    saw_reply = true;
                }
            }
            let step = align4(msg_len);
            if step == 0 {
                break;
            }
            offset = offset.saturating_add(step);
        }
        if saw_done || (!expect_multipart && saw_reply) {
            return Ok(Ok(routes));
        }
    }
}

pub(crate) fn linux_if_indextoname(if_index: u32) -> Option<String> {
    if if_index == 0 {
        return None;
    }
    let mut name_buf = [0 as c_char; libc::IF_NAMESIZE];
    let ptr = unsafe { libc::if_indextoname(if_index, name_buf.as_mut_ptr()) };
    if ptr.is_null() {
        return None;
    }
    let name = unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned();
    (!name.is_empty()).then_some(name)
}

fn lookup_peer_route_once(
    fd: RawFd,
    seq: &mut u32,
    peer: SocketAddr,
    local_src: Option<IpAddr>,
) -> WifiResult<Result<LinuxPeerRouteOutcome, i32>> {
    *seq = seq.wrapping_add(1);
    let my_seq = *seq;

    let mut attrs: Vec<(u16, Vec<u8>)> = Vec::with_capacity(3);
    let (family, dst_len, scope_oif) = match peer {
        SocketAddr::V4(v4) => {
            attrs.push((libc::RTA_DST, v4.ip().octets().to_vec()));
            (libc::AF_INET as u8, 32u8, 0u32)
        }
        SocketAddr::V6(v6) => {
            attrs.push((libc::RTA_DST, v6.ip().octets().to_vec()));
            (libc::AF_INET6 as u8, 128u8, v6.scope_id())
        }
    };
    let mut src_len = 0u8;
    if let Some(src_ip) = local_src
        && !is_local_or_loopback_ip(src_ip)
    {
        match (peer, src_ip) {
            (SocketAddr::V4(_), IpAddr::V4(s4)) => {
                attrs.push((libc::RTA_SRC, s4.octets().to_vec()));
                src_len = 32;
            }
            (SocketAddr::V6(_), IpAddr::V6(s6)) => {
                attrs.push((libc::RTA_SRC, s6.octets().to_vec()));
                src_len = 128;
            }
            _ => {}
        }
    }
    if scope_oif != 0 {
        attrs.push((libc::RTA_OIF, scope_oif.to_ne_bytes().to_vec()));
    }

    let rtm = RtMsg {
        rtm_family: family,
        rtm_dst_len: dst_len,
        rtm_src_len: src_len,
        ..Default::default()
    };
    let req = build_getroute_message(libc::NLM_F_REQUEST as u16, my_seq, rtm, &attrs);
    send_netlink_request(fd, &req)?;

    match recv_netlink_routes(fd, my_seq, false)? {
        Ok(routes) => {
            let Some(first) = routes.first() else {
                return Ok(Ok(LinuxPeerRouteOutcome::Unresolved));
            };
            if first.rtm_type == libc::RTN_LOCAL {
                return Ok(Ok(LinuxPeerRouteOutcome::LocalHost));
            }
            match first.oif.filter(|&idx| idx != 0) {
                Some(if_index) => Ok(Ok(LinuxPeerRouteOutcome::Interface {
                    if_index,
                    if_name: linux_if_indextoname(if_index),
                })),
                None => Ok(Ok(LinuxPeerRouteOutcome::Unresolved)),
            }
        }
        Err(errno) => Ok(Err(errno)),
    }
}

/// Pure routing-lookup driver shared by live Netlink lookups and offline unit tests.
///
/// When a non-loopback same-family `local_src` is present, executes ONLY the sourced route query
/// and preserves failure as [`LinuxPeerRouteOutcome::Unresolved`] without ever falling back to an
/// unsourced lookup.
pub(crate) fn lookup_peer_route_with<F>(
    peer: SocketAddr,
    local_src: Option<IpAddr>,
    mut query_once: F,
) -> WifiResult<LinuxPeerRouteOutcome>
where
    F: FnMut(SocketAddr, Option<IpAddr>) -> WifiResult<Result<LinuxPeerRouteOutcome, i32>>,
{
    let norm = normalize_socket_addr(peer);
    if is_local_or_loopback_ip(norm.ip()) {
        return Ok(LinuxPeerRouteOutcome::LocalHost);
    }
    let usable_src = local_src
        .map(|ip| match ip {
            IpAddr::V6(v6) => v6
                .to_ipv4_mapped()
                .map(IpAddr::V4)
                .unwrap_or(IpAddr::V6(v6)),
            IpAddr::V4(v4) => IpAddr::V4(v4),
        })
        .filter(|src| !is_local_or_loopback_ip(*src) && src.is_ipv4() == norm.is_ipv4());
    match query_once(norm, usable_src)? {
        Ok(outcome) => Ok(outcome),
        Err(_) => Ok(LinuxPeerRouteOutcome::Unresolved),
    }
}

fn lookup_peer_route(
    fd: RawFd,
    seq: &mut u32,
    peer: SocketAddr,
    local_src: Option<IpAddr>,
) -> WifiResult<LinuxPeerRouteOutcome> {
    lookup_peer_route_with(peer, local_src, |dst, src| {
        lookup_peer_route_once(fd, seq, dst, src)
    })
}

fn dump_default_routes_for_family(
    fd: RawFd,
    seq: &mut u32,
    family: i32,
) -> WifiResult<Vec<LinuxDefaultRoute>> {
    *seq = seq.wrapping_add(1);
    let my_seq = *seq;
    let rtm = RtMsg {
        rtm_family: family as u8,
        ..Default::default()
    };
    let req = build_getroute_message(
        (libc::NLM_F_REQUEST | libc::NLM_F_DUMP) as u16,
        my_seq,
        rtm,
        &[],
    );
    send_netlink_request(fd, &req)?;
    let Ok(parsed) = recv_netlink_routes(fd, my_seq, true)? else {
        return Ok(Vec::new());
    };
    let family_v6 = family == libc::AF_INET6;
    let mut out = Vec::new();
    for r in parsed {
        if r.rtm_family != (family as u8)
            || r.rtm_dst_len != 0
            || r.rtm_type != libc::RTN_UNICAST
            || r.table == RT_TABLE_UNSPEC
            || r.table == RT_TABLE_LOCAL_U32
        {
            continue;
        }
        let Some(if_index) = r.oif.filter(|&idx| idx != 0) else {
            continue;
        };
        out.push(LinuxDefaultRoute {
            family_v6,
            if_index,
            if_name: linux_if_indextoname(if_index),
            metric: r.metric,
            table: r.table,
        });
    }
    Ok(out)
}

/// Queries live Linux kernel routes for all `hint` platform peer addresses plus IPv4/IPv6 default
/// routes, and collects read-only `/sys/class/net/<if_name>` physical hardware evidence.
pub(crate) fn query_linux_live_route_snapshot(
    hint: Option<&UplinkHint>,
) -> WifiResult<LinuxLiveRouteSnapshot> {
    let fd = open_netlink_route()?;
    let mut seq = 1u32;

    let local_src = hint
        .and_then(UplinkHint::effective_local_addr)
        .map(|sa| sa.ip());
    let peer_addrs = hint
        .map(UplinkHint::effective_peer_addrs)
        .unwrap_or_default();

    let mut peer_routes = Vec::with_capacity(peer_addrs.len());
    for peer in peer_addrs {
        peer_routes.push(lookup_peer_route(fd.0, &mut seq, peer, local_src)?);
    }

    let mut default_routes = dump_default_routes_for_family(fd.0, &mut seq, libc::AF_INET)?;
    default_routes.extend(dump_default_routes_for_family(
        fd.0,
        &mut seq,
        libc::AF_INET6,
    )?);

    let mut if_names = HashSet::new();
    for pr in &peer_routes {
        if let LinuxPeerRouteOutcome::Interface {
            if_name: Some(name),
            ..
        } = pr
        {
            if_names.insert(name.clone());
        }
    }
    for dr in &default_routes {
        if let Some(ref name) = dr.if_name {
            if_names.insert(name.clone());
        }
    }
    let mut sysfs_by_if = HashMap::with_capacity(if_names.len());
    for name in if_names {
        let ev = probe_sysfs_nic_evidence(&name);
        sysfs_by_if.insert(name, ev);
    }

    Ok(LinuxLiveRouteSnapshot {
        peer_routes,
        default_routes,
        sysfs_by_if,
    })
}

/// Enriches a cloned [`UplinkHint`] with any concrete outbound interface indices/names discovered
/// by live kernel route lookups (`peer_routes` and lowest-metric default routes) plus IPv6
/// `scope_id`, ensuring NetworkManager Wi-Fi protection guards also cover kernel-routed interfaces.
pub(crate) fn enrich_hint_with_live_routes(
    base: Option<&UplinkHint>,
    live_routes: &LinuxLiveRouteSnapshot,
) -> Option<UplinkHint> {
    let mut hint = base.cloned().unwrap_or_default();
    if let Some(SocketAddr::V6(v6)) = hint.effective_local_addr()
        && v6.scope_id() != 0
        && !hint.protected_if_indices.contains(&v6.scope_id())
    {
        hint.protected_if_indices.push(v6.scope_id());
    }
    for pr in &live_routes.peer_routes {
        if let LinuxPeerRouteOutcome::Interface { if_index, if_name } = pr {
            if *if_index != 0 && !hint.protected_if_indices.contains(if_index) {
                hint.protected_if_indices.push(*if_index);
            }
            if let Some(name) = if_name
                && !hint
                    .protected_nic_ids
                    .iter()
                    .any(|id| id.eq_ignore_ascii_case(name))
            {
                hint.protected_nic_ids.push(name.clone());
            }
        }
    }
    for dr in lowest_metric_linux_default_routes(&live_routes.default_routes) {
        if dr.if_index != 0 && !hint.protected_if_indices.contains(&dr.if_index) {
            hint.protected_if_indices.push(dr.if_index);
        }
        if let Some(ref name) = dr.if_name
            && !hint
                .protected_nic_ids
                .iter()
                .any(|id| id.eq_ignore_ascii_case(name))
        {
            hint.protected_nic_ids.push(name.clone());
        }
    }
    (!hint.is_empty()).then_some(hint)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    #[test]
    fn netlink_read_only_loopback_peer_returns_local_host() {
        let hint = UplinkHint {
            platform_peer_addrs: vec![
                SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 18088),
                SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 18088),
            ],
            ..UplinkHint::default()
        };
        let snap = query_linux_live_route_snapshot(Some(&hint))
            .expect("read-only netlink query must succeed");
        assert_eq!(
            snap.peer_routes,
            vec![
                LinuxPeerRouteOutcome::LocalHost,
                LinuxPeerRouteOutcome::LocalHost,
            ]
        );
    }
}
