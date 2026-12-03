//! Runtime concurrency capability declarations shared between the local agent and platform.

use crate::endpoint::TransportKind;
use serde::{Deserialize, Serialize};

/// Per-adapter concurrency limit within a transport (for example a Linux BlueZ `hci0` adapter).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterCapability {
    pub adapter_id: String,
    /// Maximum concurrent device operations allowed on this adapter (`None` = unlimited).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_concurrent: Option<u32>,
}

/// Concurrency capability for one physical transport on an agent host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransportCapability {
    pub transport: TransportKind,
    /// Maximum concurrent device operations across this transport (`None` = unlimited).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_concurrent: Option<u32>,
    /// Optional per-adapter sub-limits (for example per Bluetooth HCI adapter).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub adapters: Vec<AdapterCapability>,
}

impl TransportCapability {
    /// Looks up a declared adapter capability by its identifier.
    pub fn adapter(&self, adapter_id: &str) -> Option<&AdapterCapability> {
        self.adapters.iter().find(|a| a.adapter_id == adapter_id)
    }

    /// Returns the tightest limit for `(transport, adapter_id)` within this transport.
    pub fn effective_limit(&self, adapter_id: Option<&str>) -> Option<u32> {
        let adapter_limit = adapter_id
            .and_then(|id| self.adapter(id))
            .and_then(|a| a.max_concurrent);
        min_opt_u32(self.max_concurrent, adapter_limit)
    }
}

/// Host-level diagnostic status for Wi-Fi Direct capability on the agent machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WifiDirectHostStatus {
    /// At least one dedicated secondary Wi-Fi adapter is available.
    Ready,
    /// No dedicated secondary Wi-Fi adapter exists (none present or only the primary uplink).
    NoDedicatedNic,
    /// Secondary Wi-Fi adapter(s) are currently connected to user-managed networks.
    UserWifiBusy,
    /// OS location privacy policy blocked Wi-Fi scanning/querying.
    LocationPermissionDenied,
    /// Agent lacks OS network-control permission (for example Linux polkit denial).
    PermissionDenied,
    /// Linux host does not have NetworkManager available.
    NmUnavailable,
    /// Host connects to the platform over wireless uplink; Wi-Fi Direct is disabled.
    WirelessUplinkDisabled,
    /// Host uplink medium could not be reliably verified (fail closed); Wi-Fi Direct is disabled.
    UplinkUnknown,
    /// Operating system is not supported for Wi-Fi Direct.
    Unsupported,
}

/// Full runtime concurrency capabilities reported by an agent in `agent.hello` and
/// `agent.capabilities` frames.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCapabilities {
    /// Maximum concurrent device operations across all transports combined (`None` = unlimited).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_max_concurrent: Option<u32>,
    /// Per-transport concurrency declarations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transports: Vec<TransportCapability>,
    /// Optional host-level diagnostic status for Wi-Fi Direct.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wifi_direct_status: Option<WifiDirectHostStatus>,
}

impl AgentCapabilities {
    /// Looks up the capability entry for `transport`, if declared.
    pub fn transport(&self, transport: TransportKind) -> Option<&TransportCapability> {
        self.transports.iter().find(|t| t.transport == transport)
    }

    /// Looks up a declared adapter capability for `(transport, adapter_id)`.
    pub fn adapter(
        &self,
        transport: TransportKind,
        adapter_id: &str,
    ) -> Option<&AdapterCapability> {
        self.transport(transport)?.adapter(adapter_id)
    }

    /// Returns the tightest finite limit applicable to `(transport, adapter_id)` (`None` = unlimited).
    pub fn effective_limit(
        &self,
        transport: TransportKind,
        adapter_id: Option<&str>,
    ) -> Option<u32> {
        let transport_limit = self
            .transport(transport)
            .and_then(|t| t.effective_limit(adapter_id));
        min_opt_u32(self.total_max_concurrent, transport_limit)
    }

    /// Returns a canonically sorted copy for deterministic equality checks and serialization.
    pub fn normalized(mut self) -> Self {
        for t in &mut self.transports {
            t.adapters.sort_by(|a, b| a.adapter_id.cmp(&b.adapter_id));
        }
        self.transports.sort_by_key(|t| t.transport);
        self
    }
}

fn min_opt_u32(a: Option<u32>, b: Option<u32>) -> Option<u32> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capabilities_effective_limits_and_normalization() {
        let caps = AgentCapabilities {
            total_max_concurrent: Some(8),
            transports: vec![
                TransportCapability {
                    transport: TransportKind::BtClassic,
                    max_concurrent: Some(2),
                    adapters: vec![
                        AdapterCapability {
                            adapter_id: "hci1".into(),
                            max_concurrent: Some(1),
                        },
                        AdapterCapability {
                            adapter_id: "hci0".into(),
                            max_concurrent: Some(1),
                        },
                    ],
                },
                TransportCapability {
                    transport: TransportKind::Usb,
                    max_concurrent: None,
                    adapters: Vec::new(),
                },
            ],
            wifi_direct_status: None,
        }
        .normalized();

        assert_eq!(caps.transports[0].transport, TransportKind::Usb);
        assert_eq!(caps.transports[1].transport, TransportKind::BtClassic);
        assert_eq!(caps.transports[1].adapters[0].adapter_id, "hci0");
        assert_eq!(caps.transports[1].adapters[1].adapter_id, "hci1");

        assert_eq!(caps.effective_limit(TransportKind::Usb, None), Some(8));
        assert_eq!(
            caps.effective_limit(TransportKind::BtClassic, None),
            Some(2)
        );
        assert_eq!(
            caps.effective_limit(TransportKind::BtClassic, Some("hci0")),
            Some(1)
        );

        let unlimited = AgentCapabilities::default();
        assert_eq!(unlimited.effective_limit(TransportKind::Usb, None), None);
        assert_eq!(unlimited.wifi_direct_status, None);
        assert!(
            !serde_json::to_string(&unlimited)
                .unwrap()
                .contains("wifi_direct_status")
        );
    }

    #[test]
    fn capabilities_wifi_direct_status_roundtrip_and_compat() {
        let caps = AgentCapabilities {
            total_max_concurrent: Some(8),
            transports: vec![TransportCapability {
                transport: TransportKind::WifiDirect,
                max_concurrent: Some(1),
                adapters: vec![AdapterCapability {
                    adapter_id: "wifi:wlan1".into(),
                    max_concurrent: Some(1),
                }],
            }],
            wifi_direct_status: Some(WifiDirectHostStatus::Ready),
        };
        let json = serde_json::to_string(&caps).unwrap();
        assert!(json.contains("\"transport\":\"wifi_direct\""));
        assert!(json.contains("\"wifi_direct_status\":\"ready\""));
        let decoded: AgentCapabilities = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, caps);
        assert_eq!(
            decoded.effective_limit(TransportKind::WifiDirect, Some("wifi:wlan1")),
            Some(1)
        );

        // Old agent JSON omitting `wifi_direct_status` decodes cleanly.
        let legacy: AgentCapabilities =
            serde_json::from_str(r#"{"total_max_concurrent":8,"transports":[]}"#).unwrap();
        assert_eq!(legacy.wifi_direct_status, None);

        for (variant, expected) in [
            (WifiDirectHostStatus::Ready, "\"ready\""),
            (WifiDirectHostStatus::NoDedicatedNic, "\"no_dedicated_nic\""),
            (WifiDirectHostStatus::UserWifiBusy, "\"user_wifi_busy\""),
            (
                WifiDirectHostStatus::LocationPermissionDenied,
                "\"location_permission_denied\"",
            ),
            (
                WifiDirectHostStatus::PermissionDenied,
                "\"permission_denied\"",
            ),
            (WifiDirectHostStatus::NmUnavailable, "\"nm_unavailable\""),
            (
                WifiDirectHostStatus::WirelessUplinkDisabled,
                "\"wireless_uplink_disabled\"",
            ),
            (WifiDirectHostStatus::UplinkUnknown, "\"uplink_unknown\""),
            (WifiDirectHostStatus::Unsupported, "\"unsupported\""),
        ] {
            let s = serde_json::to_string(&variant).unwrap();
            assert_eq!(s, expected);
            assert_eq!(
                serde_json::from_str::<WifiDirectHostStatus>(&s).unwrap(),
                variant
            );
        }
    }

    #[test]
    fn capabilities_and_agent_busy_backward_compat_roundtrip() {
        use crate::{AgentHello, Envelope, ErrorCode, MessageBody, ReportedDevice};

        let caps = AgentCapabilities {
            total_max_concurrent: Some(8),
            transports: vec![TransportCapability {
                transport: TransportKind::BtClassic,
                max_concurrent: Some(1),
                adapters: vec![AdapterCapability {
                    adapter_id: "hci0".into(),
                    max_concurrent: Some(1),
                }],
            }],
            wifi_direct_status: None,
        };
        let env = Envelope::new(None, 1_796_000_020, MessageBody::AgentCapabilities(caps));
        let json_s = serde_json::to_string(&env).unwrap();
        let val: serde_json::Value = serde_json::from_str(&json_s).unwrap();
        assert_eq!(val["type"], "agent.capabilities");
        assert_eq!(serde_json::from_str::<Envelope>(&json_s).unwrap(), env);
        assert_eq!(
            serde_json::to_value(ErrorCode::AgentBusy).unwrap(),
            "agent_busy"
        );
        assert_eq!(
            serde_json::to_value(ErrorCode::DeviceNotSelected).unwrap(),
            "device_not_selected"
        );

        let legacy_hello: AgentHello = serde_json::from_str(
            r#"{"protocol_version":1,"min_protocol_version":1,"agent_version":"0.1.0","os":"linux","arch":"x86_64","hostname":"old","transports":["usb"],"active_jobs":[{"job_id":"j1","device_key":"k1","phase":"writing_started","confirmed_pages":0,"transmitted_pages":1,"total_pages":1}]}"#,
        )
        .unwrap();
        assert_eq!(legacy_hello.capabilities, None);
        assert_eq!(legacy_hello.active_jobs[0].transport, None);
        assert_eq!(legacy_hello.active_jobs[0].adapter_id, None);
        let legacy_dev: ReportedDevice = serde_json::from_str(
            r#"{"device_key":"020000000001","transport":"bt_classic","online":true,"identification_confidence":"confirmed"}"#,
        )
        .unwrap();
        assert_eq!(legacy_dev.adapter_id, None);
    }
}
