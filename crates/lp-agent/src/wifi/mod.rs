//! Wi-Fi Direct (SoftAP) transport abstraction, primary uplink protection, connection pooling,
//! local credential storage, native OS backends, unsupported-platform fallback, and deterministic
//! mock backend.
//!
//! [`default_wifi_backend`] returns the native Windows (`windows::WindowsWifiDirectBackend`,
//! backed by `wlanapi`/`iphlpapi`) or Linux (`linux::LinuxWifiDirectBackend`, backed by
//! NetworkManager D-Bus) implementation on supported operating systems, and falls back to
//! [`unsupported::UnsupportedWifiDirectBackend`] on other platforms.

#[path = "cleanup_types.rs"]
mod cleanup_types;
pub use cleanup_types::{WifiCleanupStatus, WifiDisconnectOutcome};

pub mod epson_tprt;
#[cfg(target_os = "linux")]
pub mod linux;
pub mod mdns;
pub mod mock;
pub mod monitor;
pub mod net_socket;
pub mod permit;
pub mod pool;
pub mod secrets;
pub mod snmp;
pub mod unsupported;
pub mod uplink;
#[cfg(windows)]
pub mod windows;
#[cfg(any(windows, test))]
pub(crate) mod windows_connect_flow;
pub mod windows_ip;
#[cfg(windows)]
pub(crate) mod windows_ip_native;
pub mod windows_profile;
#[cfg(windows)]
pub(crate) mod windows_wlan_native;
#[cfg(windows)]
pub(crate) mod windows_wlan_ops;

use crate::channel::ChannelError;
use lp_agent_proto::{
    ErrorCode, ScannedWifiAp, SecretPassphrase, WifiDirectHostStatus, WifiSecurityKind,
};
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    future::Future,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4},
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};
use thiserror::Error;

/// Boxed `Send` future returned by async [`WifiDirectBackend`] methods.
pub type WifiFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Result alias for Wi-Fi Direct backend and pool operations.
pub type WifiResult<T> = Result<T, WifiError>;

/// Default sticky idle keep-alive timeout before disconnecting a secondary Wi-Fi adapter (90 s).
pub const DEFAULT_WIFI_IDLE_TIMEOUT: Duration = Duration::from_secs(90);
/// Minimum configurable sticky idle timeout (30 s).
pub const MIN_WIFI_IDLE_TIMEOUT_SECS: u64 = 30;
/// Maximum configurable sticky idle timeout (600 s).
pub const MAX_WIFI_IDLE_TIMEOUT_SECS: u64 = 600;
/// Default periodic Wi-Fi Direct scan interval when secondary adapters are idle (60 s).
pub const DEFAULT_WIFI_SCAN_INTERVAL: Duration = Duration::from_secs(60);
/// Default bounded scan timeout for one OS scan request (6 s).
pub const DEFAULT_WIFI_SCAN_TIMEOUT: Duration = Duration::from_secs(6);
/// Default overall budget for SoftAP association + DHCP lease acquisition (25 s).
pub const DEFAULT_WIFI_CONNECT_TIMEOUT: Duration = Duration::from_secs(25);
/// Default consecutive missed scans before marking a Wi-Fi Direct printer offline.
pub const DEFAULT_WIFI_OFFLINE_MISS_THRESHOLD: u32 = 2;

/// Errors returned by Wi-Fi Direct OS backends, uplink protection, credential resolution, and
/// connection pooling. Error text must never include Wi-Fi passphrases.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum WifiError {
    #[error("当前系统暂不支持无线直连")]
    NotSupported,
    #[error("仅无线上网，无线直连已关闭")]
    WirelessUplinkDisabled,
    #[error("无法确认联网方式，无线直连已关闭")]
    UplinkUnknown,
    #[error("直连需独立无线网卡")]
    NoDedicatedNic,
    #[error("无线网卡已被占用")]
    UserWifiBusy,
    #[error("需开启系统位置权限：{0}")]
    LocationPermissionDenied(String),
    #[error("代理缺少网络权限：{0}")]
    PermissionDenied(String),
    #[error("系统网络管理服务不可用：{0}")]
    NmUnavailable(String),
    #[error("未找到无线网卡：{0}")]
    NicNotFound(String),
    #[error("无线网卡正忙：{0}")]
    NicBusy(String),
    #[error("设备正在打印")]
    DeviceBusyPrinting,
    #[error("无线直连尚未建立连接")]
    NotConnected,
    #[error("未找到目标无线网络：{0}")]
    SsidNotFound(String),
    #[error("连接密码错误：{0}")]
    AuthFailed(String),
    #[error("请输入设备连接密码")]
    CredentialRequired,
    #[error("连接设备超时：{0}")]
    Timeout(String),
    #[error("获取设备地址超时：{0}")]
    DhcpFailed(String),
    #[error("无线直连连接已断开：{0}")]
    Disconnected(String),
    #[error("网络地址冲突：{0}")]
    SubnetConflict(String),
    #[error("无线直连通信错误：{0}")]
    Io(String),
}

impl WifiError {
    /// Maps a Wi-Fi Direct error to the canonical `agent-ws/v1` [`ErrorCode`].
    pub fn to_error_code(&self) -> ErrorCode {
        match self {
            Self::NotSupported | Self::NmUnavailable(_) => ErrorCode::UnsupportedOperation,
            Self::WirelessUplinkDisabled
            | Self::UplinkUnknown
            | Self::NoDedicatedNic
            | Self::UserWifiBusy => ErrorCode::WifiNoDedicatedNic,
            Self::LocationPermissionDenied(_) | Self::PermissionDenied(_) => {
                ErrorCode::WifiPermissionDenied
            }
            Self::NicNotFound(_) | Self::SsidNotFound(_) => ErrorCode::DeviceNotFound,
            Self::NicBusy(_) => ErrorCode::AgentBusy,
            Self::DeviceBusyPrinting => ErrorCode::DeviceBusyPrinting,
            Self::NotConnected | Self::Disconnected(_) => ErrorCode::DeviceDetached,
            Self::AuthFailed(_) | Self::CredentialRequired => ErrorCode::WifiAuthFailed,
            Self::Timeout(_) | Self::DhcpFailed(_) => ErrorCode::DeviceTimeout,
            Self::SubnetConflict(_) => ErrorCode::WifiSubnetConflict,
            Self::Io(_) => ErrorCode::DeviceIoError,
        }
    }

    /// Maps a Wi-Fi Direct error to a transport-independent [`ChannelError`].
    pub fn to_channel_error(&self) -> ChannelError {
        match self {
            Self::NotSupported => ChannelError::Unsupported("当前系统暂不支持无线直连"),
            Self::WirelessUplinkDisabled => ChannelError::Unsupported("仅无线上网，无线直连已关闭"),
            Self::UplinkUnknown => ChannelError::Unsupported("无法确认联网方式，无线直连已关闭"),
            Self::NoDedicatedNic => ChannelError::Unsupported("直连需独立无线网卡"),
            Self::UserWifiBusy => ChannelError::Busy,
            Self::LocationPermissionDenied(_) | Self::PermissionDenied(_) => {
                ChannelError::PermissionDenied
            }
            Self::NmUnavailable(msg) => ChannelError::Io(msg.clone()),
            Self::NicNotFound(_) | Self::SsidNotFound(_) => ChannelError::NotFound,
            Self::NicBusy(_) | Self::DeviceBusyPrinting => ChannelError::Busy,
            Self::NotConnected | Self::Disconnected(_) => ChannelError::Detached,
            Self::AuthFailed(_) | Self::CredentialRequired => ChannelError::ConnectRefused,
            Self::Timeout(_) | Self::DhcpFailed(_) => ChannelError::Timeout,
            Self::SubnetConflict(msg) | Self::Io(msg) => ChannelError::Io(msg.clone()),
        }
    }

    /// Maps host-blocking backend errors to a [`WifiDirectHostStatus`], if applicable.
    pub fn to_host_status(&self) -> Option<WifiDirectHostStatus> {
        match self {
            Self::NotSupported => Some(WifiDirectHostStatus::Unsupported),
            Self::WirelessUplinkDisabled => Some(WifiDirectHostStatus::WirelessUplinkDisabled),
            Self::UplinkUnknown => Some(WifiDirectHostStatus::UplinkUnknown),
            Self::NoDedicatedNic => Some(WifiDirectHostStatus::NoDedicatedNic),
            Self::UserWifiBusy => Some(WifiDirectHostStatus::UserWifiBusy),
            Self::LocationPermissionDenied(_) => {
                Some(WifiDirectHostStatus::LocationPermissionDenied)
            }
            Self::PermissionDenied(_) => Some(WifiDirectHostStatus::PermissionDenied),
            Self::NmUnavailable(_) => Some(WifiDirectHostStatus::NmUnavailable),
            _ => None,
        }
    }
}

/// IPv4 address + CIDR prefix length used for primary uplink protection and subnet-conflict checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Ipv4Cidr {
    pub addr: Ipv4Addr,
    pub prefix_len: u8,
}

impl Ipv4Cidr {
    /// Creates an [`Ipv4Cidr`], clamping `prefix_len` to `0..=32`.
    pub const fn new(addr: Ipv4Addr, prefix_len: u8) -> Self {
        Self {
            addr,
            prefix_len: if prefix_len > 32 { 32 } else { prefix_len },
        }
    }

    /// Returns the subnet mask as a host-order `u32`.
    pub const fn mask_u32(self) -> u32 {
        if self.prefix_len == 0 {
            0
        } else {
            u32::MAX << (32 - self.prefix_len)
        }
    }

    /// Returns the network base address as a host-order `u32`.
    pub const fn network_u32(self) -> u32 {
        u32::from_be_bytes(self.addr.octets()) & self.mask_u32()
    }

    /// Returns `true` when `ip` lies inside this CIDR block.
    pub const fn contains(self, ip: Ipv4Addr) -> bool {
        (u32::from_be_bytes(ip.octets()) & self.mask_u32()) == self.network_u32()
    }

    /// Returns `true` when `self` and `other` share at least one IPv4 address.
    pub const fn overlaps(self, other: Self) -> bool {
        let min_prefix = if self.prefix_len < other.prefix_len {
            self.prefix_len
        } else {
            other.prefix_len
        };
        let mask = if min_prefix == 0 {
            0
        } else {
            u32::MAX << (32 - min_prefix)
        };
        let a = u32::from_be_bytes(self.addr.octets()) & mask;
        let b = u32::from_be_bytes(other.addr.octets()) & mask;
        a == b
    }
}

/// Classification of how the management platform server peer address is currently known.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum PlatformPeerState {
    /// Platform peer address is unknown, failed DNS/URL resolution, or empty.
    /// Must fail closed as [`PrimaryUplinkKind::Unknown`] rather than falling back to default routes.
    #[default]
    Unknown,
    /// Platform peer is positively proven to be local/loopback (same machine as the agent), so
    /// host default internet routes determine whether the host is on wired Ethernet.
    LocalHost,
    /// One or more external platform peer addresses were resolved or connected via live WebSocket.
    Resolved,
}

/// Primary uplink hints gathered from the live platform WebSocket socket and OS routing table.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UplinkHint {
    /// Explicit peer-resolution state (`Unknown` by default so unresolved DNS never falls back to
    /// default wired routes).
    pub peer_state: PlatformPeerState,
    /// Local IPv4 address of the active platform WebSocket TCP connection, when IPv4.
    pub platform_local_ip: Option<Ipv4Addr>,
    /// Peer IPv4 address of the platform server, when resolved to a single IPv4 peer.
    pub platform_peer_ip: Option<Ipv4Addr>,
    /// Local socket address of the live platform connection (preserves IPv4, IPv6, and scope_id).
    pub platform_local_addr: Option<SocketAddr>,
    /// Peer socket address(es) of the platform server: 1 live peer when connected via WS, or all
    /// resolved IPv4/IPv6 addresses during pre-connection setup (preserves family and scope_id).
    pub platform_peer_addrs: Vec<SocketAddr>,
    /// Interface IDs or OS names known to carry the primary uplink / platform connection.
    pub protected_nic_ids: Vec<String>,
    /// OS interface indices (`if_index`) known to carry the platform route or lowest-metric default route.
    pub protected_if_indices: Vec<u32>,
    /// IPv4 CIDR subnets currently assigned to the primary uplink interface(s).
    pub uplink_ipv4_subnets: Vec<Ipv4Cidr>,
    /// Exact local IPv4 addresses assigned to the primary uplink interface(s).
    pub uplink_ipv4_addrs: Vec<Ipv4Addr>,
    /// Exact non-loopback local IPv6 addresses assigned to the primary uplink interface(s).
    pub uplink_ipv6_addrs: Vec<Ipv6Addr>,
}

/// Normalizes IPv4-mapped IPv6 socket addresses (`::ffff:a.b.c.d`) to native `SocketAddr::V4`
/// while preserving native IPv6 addresses and their `scope_id`.
pub fn normalize_socket_addr(addr: SocketAddr) -> SocketAddr {
    match addr {
        SocketAddr::V4(_) => addr,
        SocketAddr::V6(v6) => match v6.ip().to_ipv4_mapped() {
            Some(v4) => SocketAddr::V4(SocketAddrV4::new(v4, v6.port())),
            None => SocketAddr::V6(v6),
        },
    }
}

/// Returns `true` when `ip` is loopback (`127.0.0.0/8`, `::1`) or unspecified (`0.0.0.0`, `::`).
pub fn is_local_or_loopback_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_unspecified(),
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || v6
                    .to_ipv4_mapped()
                    .is_some_and(|v4| v4.is_loopback() || v4.is_unspecified())
        }
    }
}

impl UplinkHint {
    /// Constructs an [`UplinkHint`] explicitly marking the platform peer as proven local/loopback
    /// (test-only helper; production callers MUST derive peer state from an actual server URL or
    /// live WebSocket peer address via `uplink::derive_uplink_hint_*`).
    #[cfg(test)]
    pub fn local_platform() -> Self {
        Self {
            peer_state: PlatformPeerState::LocalHost,
            ..Self::default()
        }
    }

    /// Returns the effective [`PlatformPeerState`], inferring `LocalHost` or `Resolved` when
    /// `peer_state` was left at default `Unknown` on a struct populated with explicit peer addrs.
    pub fn effective_peer_state(&self) -> PlatformPeerState {
        if self.peer_state != PlatformPeerState::Unknown {
            return self.peer_state;
        }
        let peers = self.effective_peer_addrs();
        if peers.is_empty() {
            PlatformPeerState::Unknown
        } else if peers.iter().all(|sa| is_local_or_loopback_ip(sa.ip())) {
            PlatformPeerState::LocalHost
        } else {
            PlatformPeerState::Resolved
        }
    }

    /// Returns `true` when this hint carries no peer state, primary-uplink identifiers, routes,
    /// or IP addresses.
    pub fn is_empty(&self) -> bool {
        self.peer_state == PlatformPeerState::Unknown
            && self.platform_local_ip.is_none()
            && self.platform_peer_ip.is_none()
            && self.platform_local_addr.is_none()
            && self.platform_peer_addrs.is_empty()
            && self.protected_nic_ids.iter().all(|id| id.trim().is_empty())
            && self.protected_if_indices.iter().all(|&idx| idx == 0)
            && self.uplink_ipv4_addrs.is_empty()
            && self.uplink_ipv4_subnets.is_empty()
            && self.uplink_ipv6_addrs.is_empty()
    }

    /// Returns `true` when this hint carries at least one concrete non-loopback interface
    /// identifier (NIC ID, non-zero `if_index`, or non-loopback/non-unspecified IPv4/IPv6 address
    /// or non-zero IPv6 `scope_id`) capable of matching a specific primary-uplink adapter.
    pub fn identifies_interface(&self) -> bool {
        let local_addr_identifies = self.platform_local_addr.is_some_and(|addr| match addr {
            SocketAddr::V4(v4) => !v4.ip().is_unspecified() && !v4.ip().is_loopback(),
            SocketAddr::V6(v6) => {
                v6.scope_id() != 0 || !is_local_or_loopback_ip(IpAddr::V6(*v6.ip()))
            }
        });
        self.protected_nic_ids
            .iter()
            .any(|id| !id.trim().is_empty())
            || self.protected_if_indices.iter().any(|&idx| idx != 0)
            || self
                .platform_local_ip
                .is_some_and(|ip| !ip.is_unspecified() && !ip.is_loopback())
            || local_addr_identifies
            || self
                .uplink_ipv4_addrs
                .iter()
                .any(|ip| !ip.is_unspecified() && !ip.is_loopback())
            || self
                .uplink_ipv6_addrs
                .iter()
                .any(|ip| !is_local_or_loopback_ip(IpAddr::V6(*ip)))
    }

    /// Returns the effective local platform socket address (preserving IPv6 + `scope_id`),
    /// falling back to legacy `platform_local_ip` when `platform_local_addr` is unset.
    pub fn effective_local_addr(&self) -> Option<SocketAddr> {
        self.platform_local_addr
            .map(normalize_socket_addr)
            .or_else(|| {
                self.platform_local_ip
                    .map(|v4| SocketAddr::new(IpAddr::V4(v4), 0))
            })
    }

    /// Returns all effective platform peer socket addresses (preserving IPv4, IPv6, and
    /// `scope_id`), falling back to legacy `platform_peer_ip` when `platform_peer_addrs` is empty.
    pub fn effective_peer_addrs(&self) -> Vec<SocketAddr> {
        if !self.platform_peer_addrs.is_empty() {
            return self
                .platform_peer_addrs
                .iter()
                .copied()
                .map(normalize_socket_addr)
                .collect();
        }
        self.platform_peer_ip
            .map(|v4| vec![SocketAddr::new(IpAddr::V4(v4), 0)])
            .unwrap_or_default()
    }

    /// Returns `true` when `self` and `other` describe the exact same routing/uplink premise
    /// (same `peer_state`, same local IP + IPv6 `scope_id`, same peer IP(s) + `scope_id`, and
    /// same protected NICs/indices/uplink addresses), ignoring ephemeral TCP port numbers that
    /// change on a normal WebSocket reconnect to the same server over the same interface.
    pub fn same_routing_premise(&self, other: &Self) -> bool {
        fn routing_key(addr: SocketAddr) -> (IpAddr, u32) {
            match normalize_socket_addr(addr) {
                SocketAddr::V4(v4) => (IpAddr::V4(*v4.ip()), 0),
                SocketAddr::V6(v6) => (IpAddr::V6(*v6.ip()), v6.scope_id()),
            }
        }
        let peers_a: Vec<_> = self
            .effective_peer_addrs()
            .into_iter()
            .map(routing_key)
            .collect();
        let peers_b: Vec<_> = other
            .effective_peer_addrs()
            .into_iter()
            .map(routing_key)
            .collect();
        self.effective_peer_state() == other.effective_peer_state()
            && self.effective_local_addr().map(routing_key)
                == other.effective_local_addr().map(routing_key)
            && peers_a == peers_b
            && self.protected_nic_ids == other.protected_nic_ids
            && self.protected_if_indices == other.protected_if_indices
            && self.uplink_ipv4_subnets == other.uplink_ipv4_subnets
            && self.uplink_ipv4_addrs == other.uplink_ipv4_addrs
            && self.uplink_ipv6_addrs == other.uplink_ipv6_addrs
    }
}

/// Returns `true` when `hint` carries no primary-uplink identifiers, routes, or IP addresses.
pub fn is_uplink_hint_empty(hint: &UplinkHint) -> bool {
    hint.is_empty()
}

/// Remembers the most recent non-empty [`UplinkHint`] across operations so `scan`, `disconnect`,
/// `recover`, and read-only probes reuse live platform connection hints instead of dropping back
/// to an empty hint during WebSocket reconnects or callers that omit hints.
#[derive(Debug, Default, Clone)]
pub struct UplinkHintCache {
    latest: Arc<Mutex<Option<UplinkHint>>>,
}

impl UplinkHintCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Unconditionally replaces the cached hint with the authoritative pool hint (including
    /// `PlatformPeerState::Unknown`), so a failed DNS refresh never reuses a stale `Resolved` peer.
    pub fn replace(&self, hint: &UplinkHint) {
        *self.latest.lock().expect("uplink hint cache lock poisoned") = Some(hint.clone());
    }

    /// Updates the cached hint when `hint` is non-empty.
    pub fn remember(&self, hint: &UplinkHint) {
        if !hint.is_empty() {
            *self.latest.lock().expect("uplink hint cache lock poisoned") = Some(hint.clone());
        }
    }

    /// Resolves the effective hint as `Option<UplinkHint>`, updating the cache when `incoming` is
    /// non-empty, otherwise reusing the last remembered hint (or `None` if never populated).
    pub fn effective_opt(&self, incoming: Option<&UplinkHint>) -> Option<UplinkHint> {
        let mut guard = self.latest.lock().expect("uplink hint cache lock poisoned");
        if let Some(hint) = incoming
            && !hint.is_empty()
        {
            *guard = Some(hint.clone());
            return Some(hint.clone());
        }
        guard.clone()
    }

    /// Resolves the effective hint for an operation, updating the cache when `incoming` is
    /// non-empty, otherwise reusing the last remembered hint (or `UplinkHint::default()`).
    pub fn effective(&self, incoming: Option<&UplinkHint>) -> UplinkHint {
        self.effective_opt(incoming).unwrap_or_default()
    }
}

/// Medium carrying the host's primary uplink to the management platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrimaryUplinkKind {
    /// Confirmed wired Ethernet uplink (LAN + WLAN host: Wi-Fi Direct permitted on secondary NIC).
    Wired,
    /// Confirmed wireless uplink (pure-WLAN host: Wi-Fi Direct disabled regardless of NIC count).
    Wireless,
    /// Could not reliably determine uplink medium (fail closed: Wi-Fi Direct disabled).
    Unknown,
}

/// Combined read-only host network snapshot returned by [`WifiDirectBackend::inspect_host`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WifiHostSnapshot {
    pub primary_uplink: PrimaryUplinkKind,
    pub interfaces: Vec<WifiInterfaceInfo>,
}

/// Live link state of a Wi-Fi adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WifiLinkState {
    /// Radio is enabled and not associated with any AP.
    Disconnected,
    /// Association or DHCP lease acquisition is currently in progress.
    Connecting,
    /// Associated with an AP (either agent-managed or user-managed).
    Connected,
    /// Adapter is powered off, disabled, or removed.
    Unavailable,
}

/// Authoritative eligibility role assigned to each enumerated 802.11 adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WifiNicRole {
    /// Dedicated secondary Wi-Fi adapter eligible for Wi-Fi Direct operations.
    Eligible,
    /// Primary uplink carrying the platform connection or system default route (never touched).
    UplinkProtected,
    /// Secondary Wi-Fi adapter currently connected to a user-managed network (not preempted by default).
    BusyUserWifi,
    /// Radio is powered off or disabled.
    PoweredOff,
    /// Virtual / non-physical interface (e.g. virtual adapter, VPN/TAP), ignored.
    VirtualIgnored,
    /// Excluded because an explicit interface allowlist is configured and omits this adapter.
    NotInAllowlist,
}

/// OS-independent metadata for one local 802.11 Wi-Fi adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WifiInterfaceInfo {
    /// Stable OS adapter identifier (Windows GUID string or Linux interface name like `wlan1`).
    pub nic_id: String,
    /// Human-readable adapter description for diagnostics/logs.
    pub display_name: String,
    /// OS IPv4 interface index (`if_index`), when available.
    pub if_index: Option<u32>,
    /// Hardware MAC address (`02:00:00:...`), when available.
    pub mac_address: Option<String>,
    /// Whether this interface is a physical STA Wi-Fi NIC (false for virtual/VPN/P2P adapters).
    pub is_physical_wifi: bool,
    /// Whether the radio is currently powered on / enabled.
    pub powered: bool,
    /// Whether the OS backend itself identified this NIC as the primary uplink / default route.
    pub is_primary_uplink: bool,
    /// Live association state reported by the OS.
    pub link_state: WifiLinkState,
    /// Currently associated SSID, if reported (may be `None` when OS location privacy blocks SSID query).
    pub current_ssid: Option<String>,
    /// IPv4 addresses/subnets currently assigned to this adapter.
    pub ipv4_addrs: Vec<Ipv4Cidr>,
    /// Current classification role (re-evaluated authoritatively by [`uplink::assess_interfaces`]).
    pub role: WifiNicRole,
}

/// Optional loopback port overrides populated only by [`mock::MockWifiDirectBackend`] for
/// end-to-end integration tests with in-process mock printers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MockWifiEndpoints {
    pub tcp_port: Option<u16>,
    pub udp_port: Option<u16>,
    pub snmp_port: Option<u16>,
}

/// Active bound network coordinates returned by [`WifiDirectBackend::connect`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WifiLease {
    /// Secondary NIC identifier holding this SoftAP association.
    pub nic_id: String,
    /// OS interface name (e.g. `"wlan1"` for Linux `SO_BINDTODEVICE`), when applicable.
    pub interface_name: Option<String>,
    /// OS interface index (`if_index`, used on Windows for `IP_UNICAST_IF`), when available.
    pub if_index: Option<u32>,
    /// Associated printer SoftAP SSID.
    pub ssid: String,
    /// Associated AP BSSID, when reported by the OS/driver.
    pub bssid: Option<String>,
    /// Local IPv4 address assigned to this secondary NIC via DHCP.
    pub local_ip: Ipv4Addr,
    /// IPv4 prefix length of the lease subnet (for example `24`).
    pub prefix_len: u8,
    /// Printer IPv4 address reported as DHCP server (`Dhcpv4Server` / `dhcp_server_identifier`).
    pub dhcp_server_ip: Option<Ipv4Addr>,
    /// Optional AP gateway IPv4 address (fallback when DHCP server IP is absent).
    pub gateway_ip: Option<Ipv4Addr>,
    /// Optional loopback port overrides used solely by the mock backend in tests.
    pub mock_endpoints: Option<MockWifiEndpoints>,
}

impl WifiLease {
    /// Returns the local IPv4 lease as an [`Ipv4Cidr`].
    pub const fn local_cidr(&self) -> Ipv4Cidr {
        Ipv4Cidr::new(self.local_ip, self.prefix_len)
    }

    /// Returns candidate printer IPv4 addresses in priority order:
    /// 1. DHCP server IP, 2. AP gateway IP, 3. optional documented model fallback IP.
    ///
    /// Deduplicates candidates and skips unspecified (`0.0.0.0`) addresses.
    pub fn candidate_printer_ips(&self, fallback_ip: Option<Ipv4Addr>) -> Vec<Ipv4Addr> {
        let mut out = Vec::with_capacity(3);
        for candidate in [self.dhcp_server_ip, self.gateway_ip, fallback_ip]
            .into_iter()
            .flatten()
        {
            if !candidate.is_unspecified() && !out.contains(&candidate) {
                out.push(candidate);
            }
        }
        out
    }
}

/// Live status snapshot of a single Wi-Fi adapter returned by [`WifiDirectBackend::query_status`].
///
/// Implementations must not depend on location-gated scan APIs to determine link state or IPv4 lease.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WifiInterfaceStatus {
    pub nic_id: String,
    pub state: WifiLinkState,
    pub lease: Option<WifiLease>,
}

/// Parameters passed to [`WifiDirectBackend::connect`] to associate a secondary NIC with a printer
/// SoftAP by known SSID (never requiring a prior scan).
pub struct WifiConnectRequest<'a> {
    pub nic_id: &'a str,
    pub ssid: &'a str,
    pub bssid: Option<&'a str>,
    pub security: WifiSecurityKind,
    /// WPA2-PSK passphrase (`None` for open SoftAPs). Always redacted in `Debug`.
    pub passphrase: Option<&'a SecretPassphrase>,
    pub timeout: Duration,
    pub uplink_hint: &'a UplinkHint,
}

impl fmt::Debug for WifiConnectRequest<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WifiConnectRequest")
            .field("nic_id", &self.nic_id)
            .field("ssid", &self.ssid)
            .field("bssid", &self.bssid)
            .field("security", &self.security)
            .field("passphrase", &self.passphrase.map(|_| "[REDACTED]"))
            .field("timeout", &self.timeout)
            .finish()
    }
}

/// Injectable platform abstraction for Wi-Fi Direct (SoftAP) secondary-NIC control.
///
/// Implementations must:
/// - Never modify, scan (for Wi-Fi Direct), or disconnect the primary uplink NIC.
/// - Never persist permanent OS Wi-Fi profiles (use temporary/volatile profiles only).
/// - Isolate default routes and DNS on the secondary NIC while associated, and restore original OS
///   settings on disconnect, connect failure, or startup recovery.
/// - Support direct connection by known SSID even when OS location privacy blocks [`Self::scan`].
pub trait WifiDirectBackend: Send + Sync {
    /// Returns `true` when Wi-Fi Direct is implemented on this target OS / host.
    fn is_supported(&self) -> bool;

    /// Inspects both the host primary uplink medium (`Wired` / `Wireless` / `Unknown`) and local
    /// 802.11 adapters without altering connection state or invoking scan APIs.
    fn inspect_host<'a>(
        &'a self,
        uplink_hint: UplinkHint,
    ) -> WifiFuture<'a, WifiResult<WifiHostSnapshot>>;

    /// Enumerates local 802.11 adapters without altering connection state or invoking scan APIs.
    fn list_interfaces<'a>(
        &'a self,
        uplink_hint: UplinkHint,
    ) -> WifiFuture<'a, WifiResult<Vec<WifiInterfaceInfo>>> {
        Box::pin(async move { Ok(self.inspect_host(uplink_hint).await?.interfaces) })
    }

    /// Runs a bounded Wi-Fi scan on an eligible idle secondary NIC.
    ///
    /// Requires a live [`permit::WifiPermitLease`] and [`pool::PoolWriteCap`] (mintable only inside
    /// `crate::wifi::pool`) and checks `permit.check()` before every OS write.
    fn scan<'a>(
        &'a self,
        nic_id: &'a str,
        timeout: Duration,
        permit: &'a permit::WifiPermitLease,
        cap: pool::PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<Vec<ScannedWifiAp>>>;

    /// Associates `req.nic_id` with `req.ssid` using a volatile/temporary profile with OS route and
    /// DNS isolation, waits for an IPv4 DHCP lease, and returns the bound [`WifiLease`].
    ///
    /// Requires a live [`permit::WifiPermitLease`] and [`pool::PoolWriteCap`]; checks
    /// `permit.check()` before every OS mutation step.
    fn connect<'a>(
        &'a self,
        req: WifiConnectRequest<'a>,
        permit: &'a permit::WifiPermitLease,
        cap: pool::PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<WifiLease>>;

    /// Disconnects `nic_id` and restores its original OS route, metric, and DNS settings ONLY
    /// after verifying live OS association still belongs to this agent.
    ///
    /// Requires a [`permit::WifiCleanupPermit`] (backed by fresh protection evidence and an
    /// agent-established secondary-link record) and [`pool::PoolWriteCap`].
    fn disconnect<'a>(
        &'a self,
        nic_id: &'a str,
        permit: &'a permit::WifiCleanupPermit,
        cap: pool::PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<WifiDisconnectOutcome>>;

    /// Queries the live link and IPv4 lease state of `nic_id` without invoking location-gated scan APIs.
    fn query_status<'a>(
        &'a self,
        nic_id: &'a str,
    ) -> WifiFuture<'a, WifiResult<WifiInterfaceStatus>>;

    /// Startup/shutdown recovery hook that cleans up any leftover OS NIC isolation state from a
    /// prior crash.
    ///
    /// Requires a [`permit::WifiRecoveryPermit`] (fresh wired protection evidence) and
    /// [`pool::PoolWriteCap`]. Must return `Err` if any leftover record/connection is skipped or
    /// fails so upper layers preserve retry state and recovery files.
    fn recover_leftover_state<'a>(
        &'a self,
        permit: &'a permit::WifiRecoveryPermit,
        cap: pool::PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<()>>;

    /// Configures the state directory used for persisted NIC recovery records (relevant on Windows
    /// where `wifi_nic_restore.json` lives inside the run's `state_dir`).
    fn configure_state_dir(&self, _state_dir: &std::path::Path) {}
}

/// Returns `true` when this binary includes a native OS Wi-Fi Direct backend.
pub const fn wifi_direct_supported() -> bool {
    cfg!(any(windows, target_os = "linux"))
}

/// Instantiates the default Wi-Fi Direct backend for the current target operating system.
pub fn default_wifi_backend() -> Arc<dyn WifiDirectBackend> {
    #[cfg(windows)]
    {
        Arc::new(windows::WindowsWifiDirectBackend::default())
    }
    #[cfg(target_os = "linux")]
    {
        Arc::new(linux::LinuxWifiDirectBackend::new())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Arc::new(unsupported::UnsupportedWifiDirectBackend)
    }
}

/// Instantiates the default Wi-Fi Direct backend bound explicitly to `state_dir`.
pub fn default_wifi_backend_for_state_dir(
    state_dir: &std::path::Path,
) -> Arc<dyn WifiDirectBackend> {
    #[cfg(windows)]
    {
        Arc::new(windows::WindowsWifiDirectBackend::new(
            state_dir.to_path_buf(),
        ))
    }
    #[cfg(target_os = "linux")]
    {
        let _ = state_dir;
        Arc::new(linux::LinuxWifiDirectBackend::new())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = state_dir;
        Arc::new(unsupported::UnsupportedWifiDirectBackend)
    }
}

#[cfg(test)]
#[path = "r3c_tests.rs"]
mod r3c_tests;

#[cfg(test)]
#[path = "r3b_topology_tests.rs"]
mod r3b_topology_tests;

#[cfg(test)]
#[path = "r3b_wifi_recheck_tests.rs"]
mod r3b_tests;

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
