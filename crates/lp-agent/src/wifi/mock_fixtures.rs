//! Simulated NIC, AP, and event fixtures used by [`crate::wifi::mock::MockWifiDirectBackend`].

use crate::wifi::{
    Ipv4Cidr, MockWifiEndpoints, WifiError, WifiInterfaceInfo, WifiLease, WifiLinkState,
    WifiNicRole,
};
use lp_agent_proto::{ScannedWifiAp, WifiSecurityKind};
use std::{fmt, net::Ipv4Addr, time::Duration};

pub(super) fn mock_bssid_eq(a: Option<&str>, b: Option<&str>) -> bool {
    let norm = |raw: &str| -> String {
        raw.bytes()
            .filter(|ch| ch.is_ascii_hexdigit())
            .map(|ch| (ch as char).to_ascii_lowercase())
            .collect()
    };
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => norm(x) == norm(y),
        _ => false,
    }
}

/// Recorded mock backend call or fault event. Never contains any Wi-Fi passphrase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MockWifiEvent {
    ListInterfaces,
    Scan {
        nic_id: String,
    },
    ConnectAttempt {
        nic_id: String,
        ssid: String,
        has_passphrase: bool,
    },
    ConnectSucceeded {
        nic_id: String,
        ssid: String,
    },
    ConnectFailed {
        nic_id: String,
        ssid: String,
        error: WifiError,
    },
    Disconnect {
        nic_id: String,
    },
    DisconnectSkippedSuperseded {
        nic_id: String,
        current_ssid: Option<String>,
    },
    QueryStatus {
        nic_id: String,
    },
    SimulatedDisconnect {
        nic_id: String,
    },
    RecoverLeftoverState,
}

/// Simulated 802.11 network interface inside [`crate::wifi::mock::MockWifiDirectBackend`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MockWifiNic {
    pub nic_id: String,
    pub display_name: String,
    pub if_index: u32,
    pub mac_address: String,
    pub is_physical_wifi: bool,
    pub powered: bool,
    pub is_primary_uplink: bool,
    pub link_state: WifiLinkState,
    pub current_ssid: Option<String>,
    pub ipv4_addrs: Vec<Ipv4Cidr>,
    /// True while OS default-route isolation is applied for a SoftAP connection.
    pub route_isolated: bool,
    /// True while OS DNS isolation is applied for a SoftAP connection.
    pub dns_isolated: bool,
    /// Any permanent OS Wi-Fi profiles added (must always stay empty).
    pub persisted_profiles_added: Vec<String>,
    /// Simulates leftover NIC isolation state left behind after an unclean process exit.
    pub leftover_dirty_state: bool,
    /// Set to `true` if `scan`, `connect`, or `disconnect` was ever invoked on this NIC.
    pub touched_by_agent: bool,
    /// Active lease when connected via `connect()`.
    pub active_lease: Option<WifiLease>,
    /// True ONLY when the current live association on this NIC was created by this agent.
    pub connection_owned_by_agent: bool,
    /// Simulated OS-level association token (agent connection ID vs user profile token).
    pub active_connection_token: Option<String>,
}

impl MockWifiNic {
    /// Creates an unconnected, powered physical secondary Wi-Fi adapter (`wlan<index>`).
    pub fn secondary(index: u8) -> Self {
        Self {
            nic_id: format!("wlan{index}"),
            display_name: format!("Mock Secondary Wi-Fi Adapter #{index}"),
            if_index: 20 + u32::from(index),
            mac_address: format!("02:00:00:01:00:{index:02X}"),
            is_physical_wifi: true,
            powered: true,
            is_primary_uplink: false,
            link_state: WifiLinkState::Disconnected,
            current_ssid: None,
            ipv4_addrs: Vec::new(),
            route_isolated: false,
            dns_isolated: false,
            persisted_profiles_added: Vec::new(),
            leftover_dirty_state: false,
            touched_by_agent: false,
            active_lease: None,
            connection_owned_by_agent: false,
            active_connection_token: None,
        }
    }

    /// Creates a primary uplink Wi-Fi adapter carrying the platform connection.
    pub fn primary_wifi_uplink(index: u8, ssid: &str, ip: Ipv4Addr) -> Self {
        Self {
            nic_id: format!("wlan{index}"),
            display_name: format!("Mock Primary Uplink Wi-Fi #{index}"),
            if_index: 10 + u32::from(index),
            mac_address: format!("02:00:00:00:00:{index:02X}"),
            is_physical_wifi: true,
            powered: true,
            is_primary_uplink: true,
            link_state: WifiLinkState::Connected,
            current_ssid: Some(ssid.to_owned()),
            ipv4_addrs: vec![Ipv4Cidr::new(ip, 24)],
            route_isolated: false,
            dns_isolated: false,
            persisted_profiles_added: Vec::new(),
            leftover_dirty_state: false,
            touched_by_agent: false,
            active_lease: None,
            connection_owned_by_agent: false,
            active_connection_token: Some(format!("user-primary-{ssid}")),
        }
    }

    /// Creates a secondary Wi-Fi adapter currently connected to a user-managed network.
    pub fn user_occupied_secondary(index: u8, ssid: Option<&str>, ip: Ipv4Addr) -> Self {
        let mut nic = Self::secondary(index);
        nic.link_state = WifiLinkState::Connected;
        nic.current_ssid = ssid.map(str::to_owned);
        nic.ipv4_addrs = vec![Ipv4Cidr::new(ip, 24)];
        nic.connection_owned_by_agent = false;
        nic.active_connection_token = Some(format!("user-conn-{}", ssid.unwrap_or("hidden")));
        nic
    }

    /// Creates a virtual Wi-Fi adapter (must be ignored by uplink classification).
    pub fn virtual_adapter(nic_id: &str, display_name: &str) -> Self {
        Self {
            nic_id: nic_id.to_owned(),
            display_name: display_name.to_owned(),
            if_index: 99,
            mac_address: "02:00:00:FF:00:01".into(),
            is_physical_wifi: false,
            powered: true,
            is_primary_uplink: false,
            link_state: WifiLinkState::Disconnected,
            current_ssid: None,
            ipv4_addrs: Vec::new(),
            route_isolated: false,
            dns_isolated: false,
            persisted_profiles_added: Vec::new(),
            leftover_dirty_state: false,
            touched_by_agent: false,
            active_lease: None,
            connection_owned_by_agent: false,
            active_connection_token: None,
        }
    }

    /// Returns `true` when no route/DNS isolation, leftover state, or persistent profile remains.
    pub fn is_clean(&self) -> bool {
        !self.route_isolated
            && !self.dns_isolated
            && !self.leftover_dirty_state
            && self.persisted_profiles_added.is_empty()
    }

    /// Returns `true` ONLY when this mock NIC is still live-associated with the agent's own
    /// SoftAP lease (detecting external user takeovers even when tests mutate `current_ssid` or
    /// `active_lease` directly).
    pub(super) fn is_live_agent_association(&self) -> bool {
        self.link_state == WifiLinkState::Connected
            && self.connection_owned_by_agent
            && self
                .active_lease
                .as_ref()
                .is_some_and(|lease| self.current_ssid.as_deref() == Some(lease.ssid.as_str()))
    }

    pub(super) fn to_interface_info(&self) -> WifiInterfaceInfo {
        WifiInterfaceInfo {
            nic_id: self.nic_id.clone(),
            display_name: self.display_name.clone(),
            if_index: Some(self.if_index),
            mac_address: Some(self.mac_address.clone()),
            is_physical_wifi: self.is_physical_wifi,
            powered: self.powered,
            is_primary_uplink: self.is_primary_uplink,
            link_state: self.link_state,
            current_ssid: self.current_ssid.clone(),
            ipv4_addrs: self.ipv4_addrs.clone(),
            role: if !self.is_physical_wifi {
                WifiNicRole::VirtualIgnored
            } else if self.is_primary_uplink {
                WifiNicRole::UplinkProtected
            } else if !self.powered {
                WifiNicRole::PoweredOff
            } else if self.link_state == WifiLinkState::Connected
                && !self.is_live_agent_association()
            {
                WifiNicRole::BusyUserWifi
            } else {
                WifiNicRole::Eligible
            },
        }
    }
}

/// Simulated printer SoftAP or third-party wireless AP inside
/// [`crate::wifi::mock::MockWifiDirectBackend`].
#[derive(Clone)]
pub struct MockWifiAp {
    pub ssid: String,
    pub bssid: Option<String>,
    pub signal_percent: Option<u8>,
    pub security: WifiSecurityKind,
    /// When `false`, excluded from `scan()` results while still reachable via direct SSID connect.
    pub visible_in_scan: bool,
    /// Expected synthetic WPA2-PSK passphrase (`None` for open APs). Always redacted in `Debug`.
    pub expected_passphrase: Option<String>,
    /// Local IPv4 address handed to the secondary NIC upon DHCP completion.
    pub assigned_local_ip: Ipv4Addr,
    pub prefix_len: u8,
    /// Printer IPv4 returned as DHCP server address.
    pub dhcp_server_ip: Option<Ipv4Addr>,
    /// Optional AP gateway IPv4.
    pub gateway_ip: Option<Ipv4Addr>,
    /// Optional loopback port overrides for end-to-end integration tests.
    pub mock_endpoints: Option<MockWifiEndpoints>,
    /// Permanent connect error injected whenever connecting to this AP.
    pub connect_error: Option<WifiError>,
    /// Number of initial transient connect failures before succeeding.
    pub connect_failures_remaining: u32,
    /// Error returned for each transient connect failure (defaults to `WifiError::Timeout`).
    pub transient_connect_error: Option<WifiError>,
    /// Optional simulated association + DHCP delay (uses `tokio::time::sleep`).
    pub connect_delay: Duration,
}

impl fmt::Debug for MockWifiAp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MockWifiAp")
            .field("ssid", &self.ssid)
            .field("bssid", &self.bssid)
            .field("signal_percent", &self.signal_percent)
            .field("security", &self.security)
            .field("visible_in_scan", &self.visible_in_scan)
            .field(
                "expected_passphrase",
                &self.expected_passphrase.as_ref().map(|_| "[REDACTED]"),
            )
            .field("assigned_local_ip", &self.assigned_local_ip)
            .field("dhcp_server_ip", &self.dhcp_server_ip)
            .finish()
    }
}

impl MockWifiAp {
    fn synthetic_bssid(index: u8) -> String {
        format!("02:00:00:02:00:{index:02X}")
    }

    fn base(
        index: u8,
        ssid: impl Into<String>,
        security: WifiSecurityKind,
        expected_passphrase: Option<String>,
    ) -> Self {
        Self {
            ssid: ssid.into(),
            bssid: Some(Self::synthetic_bssid(index)),
            signal_percent: Some(84),
            security,
            visible_in_scan: true,
            expected_passphrase,
            assigned_local_ip: Ipv4Addr::new(198, 51, 100, 20u8.saturating_add(index)),
            prefix_len: 24,
            dhcp_server_ip: Some(Ipv4Addr::new(198, 51, 100, 1)),
            gateway_ip: Some(Ipv4Addr::new(198, 51, 100, 1)),
            mock_endpoints: None,
            connect_error: None,
            connect_failures_remaining: 0,
            transient_connect_error: None,
            connect_delay: Duration::ZERO,
        }
    }

    /// Brother QL-810W SoftAP (`DIRECT-<serial5>_QL-810W`) with documented formula default `810<serial5>`.
    pub fn brother_ql810w(index: u8, serial5: &str) -> Self {
        Self::base(
            index,
            format!("DIRECT-{serial5}_QL-810W"),
            WifiSecurityKind::Wpa2Psk,
            Some(format!("810{serial5}")),
        )
    }

    /// Brother PT-P950NW SoftAP (`DIRECT-<serial5>_PT-P950NW`) with documented fixed default `00000000`.
    pub fn brother_pt_p950nw(index: u8, serial5: &str) -> Self {
        Self::base(
            index,
            format!("DIRECT-{serial5}_PT-P950NW"),
            WifiSecurityKind::Wpa2Psk,
            Some("00000000".into()),
        )
    }

    /// Brother TD-2350D SoftAP (`DIRECT-<serial5>_TD-2350D`) requiring a per-unit synthetic passphrase.
    pub fn brother_td2350d(index: u8, serial5: &str, passphrase: &str) -> Self {
        Self::base(
            index,
            format!("DIRECT-{serial5}_TD-2350D"),
            WifiSecurityKind::Wpa2Psk,
            Some(passphrase.to_owned()),
        )
    }

    /// Brother VC-500W open SoftAP (`Brother VC-500W <suffix4>`).
    pub fn brother_vc500w(index: u8, suffix4: &str) -> Self {
        Self::base(
            index,
            format!("Brother VC-500W {suffix4}"),
            WifiSecurityKind::Open,
            None,
        )
    }

    /// Epson LW-Z5000 Simple AP (`DIRECT-LW-Z5000<suffix>`) with documented fixed default `12345678`.
    pub fn epson_lw_z5000(index: u8, suffix: &str) -> Self {
        Self::base(
            index,
            format!("DIRECT-LW-Z5000{suffix}"),
            WifiSecurityKind::Wpa2Psk,
            Some("12345678".into()),
        )
    }

    /// Non-printer router/hotspot AP used to verify whitelist rejection.
    pub fn router(index: u8, ssid: &str) -> Self {
        Self::base(
            index,
            ssid,
            WifiSecurityKind::Wpa2Psk,
            Some("router-test-pass".into()),
        )
    }

    /// Custom/arbitrary AP for testing renamed SSIDs or hidden APs.
    pub fn custom(
        index: u8,
        ssid: &str,
        security: WifiSecurityKind,
        passphrase: Option<&str>,
    ) -> Self {
        Self::base(index, ssid, security, passphrase.map(str::to_owned))
    }

    /// Overrides the expected WPA2 passphrase (for example to simulate a new-batch printer with a
    /// non-default per-unit passphrase).
    pub fn with_passphrase(mut self, passphrase: &str) -> Self {
        self.expected_passphrase = Some(passphrase.to_owned());
        self
    }

    /// Configures loopback `127.0.0.1` coordinates and optional port overrides for in-process mock
    /// printer integration tests.
    pub fn with_loopback_endpoints(
        mut self,
        tcp_port: Option<u16>,
        udp_port: Option<u16>,
        snmp_port: Option<u16>,
    ) -> Self {
        self.assigned_local_ip = Ipv4Addr::LOCALHOST;
        self.prefix_len = 8;
        self.dhcp_server_ip = Some(Ipv4Addr::LOCALHOST);
        self.gateway_ip = Some(Ipv4Addr::LOCALHOST);
        self.mock_endpoints = Some(MockWifiEndpoints {
            tcp_port,
            udp_port,
            snmp_port,
        });
        self
    }

    pub(super) fn to_scanned_ap(&self) -> ScannedWifiAp {
        ScannedWifiAp {
            ssid: self.ssid.clone(),
            bssid: self.bssid.clone(),
            signal_percent: self.signal_percent,
            security: self.security,
        }
    }
}
