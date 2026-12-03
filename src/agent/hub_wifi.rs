//! Wi-Fi Direct runtime session state helpers on [`AgentHub`]: feature negotiation queries,
//! host diagnostic status tracking, and in-memory connection / credential-state updates.

use crate::agent::{
    channels::ChannelKey,
    hub::{AgentHub, LiveSession},
};
use lp_agent_proto::{
    PROTOCOL_FEATURE_WIFI_DIRECT, TransportKind, WifiCredentialState, WifiDirectHostStatus,
};

fn normalize_adapter_id(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim).filter(|s| !s.is_empty())
}

fn same_wifi_direct_adapter(
    target_adapter_id: Option<&str>,
    other_adapter_id: Option<&str>,
    single_nic: bool,
) -> bool {
    match (
        normalize_adapter_id(target_adapter_id),
        normalize_adapter_id(other_adapter_id),
    ) {
        (Some(a), Some(b)) => a == b,
        (None, None) => true,
        (Some(_), None) | (None, Some(_)) => single_nic,
    }
}

impl AgentHub {
    /// Records negotiated session features and initial Wi-Fi Direct host status during handshake.
    pub fn set_session_wifi_state(
        &self,
        agent_id: &str,
        conn_id: u64,
        features: Vec<String>,
        wifi_direct_status: Option<WifiDirectHostStatus>,
    ) {
        let mut sessions = self.sessions.lock().expect("sessions lock");
        if let Some(session) = sessions.get_mut(agent_id)
            && session.conn_id == conn_id
        {
            session.negotiated_features = features;
            session.wifi_direct_status = wifi_direct_status;
        }
    }

    /// Updates the session's cached UI display selection state (initialized from persisted
    /// `agent_reconcile_state` on handshake and updated by `reconcile_selection_snapshot`).
    pub(crate) fn set_session_selection_state(
        &self,
        agent_id: &str,
        conn_id: u64,
        next_state: crate::agent::hub::SessionSelectionState,
    ) {
        let mut sessions = self.sessions.lock().expect("sessions lock");
        if let Some(session) = sessions.get_mut(agent_id)
            && session.conn_id == conn_id
        {
            session.selection_configured = next_state.is_configured();
            session.selection_state = next_state;
        }
    }

    /// Returns whether the currently connected session for `agent_id` negotiated `wifi_direct`.
    pub fn supports_wifi_direct(&self, agent_id: &str) -> bool {
        let sessions = self.sessions.lock().expect("sessions lock");
        sessions.get(agent_id).is_some_and(|s| {
            s.negotiated_features
                .iter()
                .any(|f| f == PROTOCOL_FEATURE_WIFI_DIRECT)
        })
    }

    /// Returns the latest Wi-Fi Direct host-level diagnostic status reported by `agent_id`.
    pub fn wifi_direct_status(&self, agent_id: &str) -> Option<WifiDirectHostStatus> {
        let from_session = {
            let sessions = self.sessions.lock().expect("sessions lock");
            sessions.get(agent_id).and_then(|s| s.wifi_direct_status)
        };
        from_session.or_else(|| {
            self.concurrency
                .capabilities(agent_id)
                .and_then(|c| c.wifi_direct_status)
        })
    }

    /// Updates the cached Wi-Fi Direct host-level diagnostic status for an online session.
    pub fn set_wifi_direct_status(&self, agent_id: &str, status: Option<WifiDirectHostStatus>) {
        let Some(status) = status else {
            return;
        };
        let mut sessions = self.sessions.lock().expect("sessions lock");
        if let Some(session) = sessions.get_mut(agent_id) {
            session.wifi_direct_status = Some(status);
        }
    }

    /// Returns whether the specified Wi-Fi Direct device is currently reported as associated
    /// (`wifi_direct.connected == true`) on a dedicated secondary adapter of `agent_id`.
    pub fn is_wifi_direct_connected(&self, agent_id: &str, device_key: &str) -> bool {
        let sessions = self.sessions.lock().expect("sessions lock");
        let key = ChannelKey::new(TransportKind::WifiDirect, device_key);
        sessions
            .get(agent_id)
            .and_then(|s| s.devices.get(&key))
            .filter(|d| d.online)
            .and_then(|d| d.wifi_direct.as_ref())
            .is_some_and(|wd| wd.connected)
    }

    /// Returns whether `agent_id` advertises at most one dedicated Wi-Fi Direct secondary NIC.
    pub(crate) fn is_single_wifi_direct_nic(&self, agent_id: &str) -> bool {
        self.concurrency.capabilities(agent_id).is_some_and(|caps| {
            caps.transports
                .iter()
                .find(|t| t.transport == TransportKind::WifiDirect)
                .is_some_and(|t| {
                    t.adapters.len() == 1 || (t.adapters.is_empty() && t.max_concurrent == Some(1))
                })
        })
    }

    /// Marks every other Wi-Fi Direct device in `session` sharing the same secondary NIC as
    /// disconnected (`connected = false`). When both `adapter_id`s are empty, the agent is
    /// treated as having a single Wi-Fi Direct NIC.
    pub(crate) fn clear_other_wifi_direct_connected_in_session(
        session: &mut LiveSession,
        keep_device_key: &str,
        adapter_id: Option<&str>,
        single_nic: bool,
    ) {
        let mut touched = Vec::new();
        for (other_key, other_dev) in &mut session.devices {
            if other_key.transport != TransportKind::WifiDirect
                || other_key.device_key == keep_device_key
            {
                continue;
            }
            if !same_wifi_direct_adapter(adapter_id, other_dev.adapter_id.as_deref(), single_nic) {
                continue;
            }
            if let Some(meta) = other_dev.wifi_direct.as_mut()
                && meta.connected
            {
                meta.connected = false;
                touched.push(other_key.clone());
            }
        }
        for key in touched {
            session.touch_device_version(&key);
        }
    }

    /// Updates a reported Wi-Fi Direct device's credential state (and optionally `connected`)
    /// in the live session after a credential RPC finishes.
    pub fn update_wifi_direct_credential_state(
        &self,
        agent_id: &str,
        device_key: &str,
        credential_state: WifiCredentialState,
        connected: Option<bool>,
    ) {
        let single_nic = self.is_single_wifi_direct_nic(agent_id);
        let mut sessions = self.sessions.lock().expect("sessions lock");
        let key = ChannelKey::new(TransportKind::WifiDirect, device_key);
        let Some(session) = sessions.get_mut(agent_id) else {
            return;
        };
        let target_adapter_id = if let Some(dev) = session.devices.get_mut(&key)
            && let Some(meta) = dev.wifi_direct.as_mut()
        {
            meta.credential_state = credential_state;
            if let Some(c) = connected {
                meta.connected = c;
            }
            Some(dev.adapter_id.clone())
        } else {
            None
        };
        if target_adapter_id.is_some() {
            session.touch_device_version(&key);
        }
        if connected == Some(true)
            && let Some(aid) = target_adapter_id
        {
            Self::clear_other_wifi_direct_connected_in_session(
                session,
                device_key,
                aid.as_deref(),
                single_nic,
            );
        }
    }

    /// Marks matching Wi-Fi Direct devices in the live session as disconnected (`connected = false`).
    pub fn mark_wifi_direct_disconnected(
        &self,
        agent_id: &str,
        device_key: Option<&str>,
        adapter_id: Option<&str>,
    ) {
        let mut sessions = self.sessions.lock().expect("sessions lock");
        let Some(session) = sessions.get_mut(agent_id) else {
            return;
        };
        let mut touched = Vec::new();
        for (key, dev) in &mut session.devices {
            if key.transport != TransportKind::WifiDirect {
                continue;
            }
            if let Some(dk) = device_key
                && key.device_key != dk
            {
                continue;
            }
            if let Some(aid) = adapter_id
                && dev.adapter_id.as_deref() != Some(aid)
            {
                continue;
            }
            if let Some(meta) = dev.wifi_direct.as_mut()
                && meta.connected
            {
                meta.connected = false;
                touched.push(key.clone());
            }
        }
        for key in touched {
            session.touch_device_version(&key);
        }
    }

    /// Returns the live connection ID of an online agent, if connected.
    pub(crate) fn session_conn_id(&self, agent_id: &str) -> Option<u64> {
        self.sessions
            .lock()
            .expect("sessions lock")
            .get(agent_id)
            .map(|s| s.conn_id)
    }
}
