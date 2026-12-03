//! Explicit three-state local device selection protocol snapshot (`Known` / `Empty` / `Unknown`)
//! and single atomic versioned selection snapshot message (`agent.selection_snapshot`).

use crate::endpoint::TransportKind;
use serde::{Deserialize, Serialize};

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

/// Lightweight reference to one locally selected device reported by an agent inside
/// [`AgentSelectionSnapshot`], optionally carrying persisted hardware identity anchors so the
/// platform can detect identity mismatches even while the device is offline.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SelectedDeviceRef {
    pub transport: TransportKind,
    pub device_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial: Option<String>,
}

impl SelectedDeviceRef {
    /// Builds a minimal reference without optional identity anchors.
    pub fn new(transport: TransportKind, device_key: impl Into<String>) -> Self {
        Self {
            transport,
            device_key: device_key.into(),
            adapter: None,
            model: None,
            serial: None,
        }
    }
}

/// Explicit evidence that the operator deliberately cancelled reporting for a specific
/// `(transport, device_key)` in `lp-agent setup`.
///
/// Structural invariant:
/// - Created ONLY by an explicit user cancellation action in `lp-agent setup`.
/// - Stamped with the monotonic `selection_version` of the atomic commit that produced it.
/// - Persisted on the agent until the platform returns its `id` in [`PlatformCancellationAck`].
/// - Always delivered alongside the full selection list and `selection_version` inside
///   [`AgentSelectionSnapshot`]; the platform verifies ownership, channel registration, and
///   version ordering inside one SQLite transaction before persisting or deleting anything.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SelectionCancellation {
    pub id: String,
    pub transport: TransportKind,
    pub device_key: String,
    pub cancelled_at: i64,
    /// Selection version at which this explicit cancellation was committed on the agent.
    #[serde(default)]
    pub selection_version: u64,
}

/// Single atomic, versioned Agent -> Platform selection reconciliation snapshot.
///
/// Replaces split selection fields in `agent.hello`, `agent.inventory`, and standalone
/// cancellation frames so selected channels and explicit cancellations are always read under one
/// agent disk lock and applied in one platform SQLite transaction.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSelectionSnapshot {
    /// Monotonic selection version read from disk (`0` when selection state is [`AgentSelectionState::Unknown`]).
    #[serde(default)]
    pub selection_version: u64,
    /// Explicit three-state selection (`Known`, `Empty`, or `Unknown`).
    #[serde(default)]
    pub selection: AgentSelectionState,
    /// Explicit cancellation records still awaiting platform acknowledgement, read from the same
    /// on-disk snapshot as `selection`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending_cancellations: Vec<SelectionCancellation>,
}

/// Platform -> Agent acknowledgement confirming durable processing of explicit cancellation IDs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlatformCancellationAck {
    pub cancellation_ids: Vec<String>,
    /// Selection snapshot version at which these cancellations were durably applied.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub selection_version: u64,
}

/// Explicit three-state snapshot of the agent's local device selection sent inside
/// [`AgentSelectionSnapshot`].
///
/// Used ONLY for UI display and gating platform actions — NEVER as deletion evidence.
///
/// Structural invariant:
/// - Missing field, `null`, `{}`, legacy payloads without an explicit `"state"` discriminator,
///   contradictory payloads (`"empty"` with non-empty `selected_devices`, `"known"` with an empty
///   array or blank `device_key`), or malformed/unknown variants ALWAYS deserialize to
///   [`AgentSelectionState::Unknown`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum AgentSelectionState {
    /// Verified non-empty local selection list (including currently offline devices).
    Known {
        selected_devices: Vec<SelectedDeviceRef>,
    },
    /// Explicitly verified empty selection (0 devices selected by the operator).
    Empty,
    /// Selection is missing, corrupt, unreadable, contradictory, or came from an older agent
    /// without explicit three-state evidence.
    #[default]
    Unknown,
}

impl AgentSelectionState {
    /// Builds [`Self::Known`] when `selected_devices` is non-empty and all keys are non-blank,
    /// [`Self::Empty`] when `selected_devices` is empty, or [`Self::Unknown`] if any key is blank.
    pub fn from_selected(selected_devices: Vec<SelectedDeviceRef>) -> Self {
        if selected_devices.is_empty() {
            Self::Empty
        } else if selected_devices
            .iter()
            .any(|r| r.device_key.trim().is_empty())
        {
            Self::Unknown
        } else {
            Self::Known { selected_devices }
        }
    }

    /// Returns `true` when selection state is [`Self::Unknown`].
    pub const fn is_unknown(&self) -> bool {
        matches!(self, Self::Unknown)
    }

    /// Returns `true` when at least one device is explicitly selected.
    pub fn is_configured(&self) -> bool {
        matches!(self, Self::Known { selected_devices } if !selected_devices.is_empty())
    }

    /// Returns the explicit selected device list, or `None` when [`Self::Unknown`].
    pub fn selected_devices(&self) -> Option<&[SelectedDeviceRef]> {
        match self {
            Self::Known { selected_devices } => Some(selected_devices.as_slice()),
            Self::Empty => Some(&[]),
            Self::Unknown => None,
        }
    }
}

impl Serialize for AgentSelectionState {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        match self {
            Self::Known { selected_devices }
                if !selected_devices.is_empty()
                    && selected_devices
                        .iter()
                        .all(|r| !r.device_key.trim().is_empty()) =>
            {
                let mut map = serializer.serialize_map(Some(2))?;
                map.serialize_entry("state", "known")?;
                map.serialize_entry("selected_devices", selected_devices)?;
                map.end()
            }
            Self::Empty => {
                let mut map = serializer.serialize_map(Some(2))?;
                map.serialize_entry("state", "empty")?;
                map.serialize_entry("selected_devices", &[] as &[SelectedDeviceRef])?;
                map.end()
            }
            Self::Known { .. } | Self::Unknown => {
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry("state", "unknown")?;
                map.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for AgentSelectionState {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Option::<serde_json::Value>::deserialize(deserializer)?;
        let Some(serde_json::Value::Object(mut obj)) = value else {
            return Ok(Self::Unknown);
        };
        let Some(state) = obj.get("state").and_then(|v| v.as_str()) else {
            return Ok(Self::Unknown);
        };
        match state {
            "empty" => match obj.remove("selected_devices") {
                None | Some(serde_json::Value::Null) => Ok(Self::Empty),
                Some(serde_json::Value::Array(items)) if items.is_empty() => Ok(Self::Empty),
                Some(_) => Ok(Self::Unknown),
            },
            "known" => {
                let Some(raw_list) = obj.remove("selected_devices") else {
                    return Ok(Self::Unknown);
                };
                match serde_json::from_value::<Vec<SelectedDeviceRef>>(raw_list) {
                    Ok(list)
                        if !list.is_empty()
                            && list.iter().all(|r| !r.device_key.trim().is_empty()) =>
                    {
                        Ok(Self::Known {
                            selected_devices: list,
                        })
                    }
                    _ => Ok(Self::Unknown),
                }
            }
            _ => Ok(Self::Unknown),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_state_selection_roundtrips_and_fails_closed_to_unknown() {
        let known = AgentSelectionState::from_selected(vec![SelectedDeviceRef {
            transport: TransportKind::Usb,
            device_key: "04f9-2086-sn-A1".into(),
            adapter: Some("brother_usb".into()),
            model: Some("PT-P900W".into()),
            serial: Some("A1".into()),
        }]);
        let known_json = serde_json::to_string(&known).unwrap();
        assert!(known_json.contains(r#""state":"known""#));
        assert_eq!(
            serde_json::from_str::<AgentSelectionState>(&known_json).unwrap(),
            known
        );

        let empty = AgentSelectionState::Empty;
        let empty_json = serde_json::to_string(&empty).unwrap();
        assert!(empty_json.contains(r#""state":"empty""#));
        assert_eq!(
            serde_json::from_str::<AgentSelectionState>(&empty_json).unwrap(),
            AgentSelectionState::Empty
        );

        let unknown = AgentSelectionState::Unknown;
        let unknown_json = serde_json::to_string(&unknown).unwrap();
        assert!(unknown_json.contains(r#""state":"unknown""#));
        assert_eq!(
            serde_json::from_str::<AgentSelectionState>(&unknown_json).unwrap(),
            AgentSelectionState::Unknown
        );

        // Missing, null, empty object `{}`, legacy pre-three-state payload, contradictory payloads
        // (`empty` carrying devices, `known` with empty array, `known` with blank keys), malformed
        // `known`, and unknown discriminators MUST all deserialize to Unknown (never Empty).
        for payload in [
            r#"null"#,
            r#"{}"#,
            r#"{"unknown":false,"selected_devices":[]}"#,
            r#"{"unknown":false,"selected_devices":[{"transport":"usb","device_key":"k1"}]}"#,
            r#"{"state":"empty","selected_devices":[{"transport":"usb","device_key":"k1"}]}"#,
            r#"{"state":"empty","selected_devices":"bad"}"#,
            r#"{"state":"known"}"#,
            r#"{"state":"known","selected_devices":[]}"#,
            r#"{"state":"known","selected_devices":[{"transport":"usb","device_key":"   "}]}"#,
            r#"{"state":"known","selected_devices":[{"transport":"usb","device_key":"k1"},{"transport":"bt_classic","device_key":""}]}"#,
            r#"{"state":"known","selected_devices":"bad"}"#,
            r#"{"state":"future_variant"}"#,
            r#"123"#,
        ] {
            let parsed: AgentSelectionState = serde_json::from_str(payload).unwrap();
            assert_eq!(
                parsed,
                AgentSelectionState::Unknown,
                "payload {payload} must fail closed to Unknown"
            );
        }

        let snap_msg = AgentSelectionSnapshot {
            selection_version: 42,
            selection: known,
            pending_cancellations: vec![SelectionCancellation {
                id: "cancel-1".into(),
                transport: TransportKind::BtClassic,
                device_key: "aabbccddeeff".into(),
                cancelled_at: 1_796_000_000,
                selection_version: 42,
            }],
        };
        let snap_json = serde_json::to_string(&snap_msg).unwrap();
        assert_eq!(
            serde_json::from_str::<AgentSelectionSnapshot>(&snap_json).unwrap(),
            snap_msg
        );

        // Empty/missing snapshot object fails closed to version=0 + Unknown.
        let empty_snap: AgentSelectionSnapshot = serde_json::from_str("{}").unwrap();
        assert_eq!(empty_snap.selection_version, 0);
        assert_eq!(empty_snap.selection, AgentSelectionState::Unknown);
        assert!(empty_snap.pending_cancellations.is_empty());

        let ack_msg = PlatformCancellationAck {
            cancellation_ids: vec!["cancel-1".into()],
            selection_version: 42,
        };
        let ack_json = serde_json::to_string(&ack_msg).unwrap();
        assert_eq!(
            serde_json::from_str::<PlatformCancellationAck>(&ack_json).unwrap(),
            ack_msg
        );
    }
}
