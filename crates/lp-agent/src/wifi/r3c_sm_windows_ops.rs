//! Injectable `WindowsConnectOps` and `WindowsNicOps` implementations for the randomized
//! Windows NIC safety state machine fixture.

use super::{IsolationFault, NIC1_GUID, NIC2_GUID, NicLiveState, SimWindowsBackend};
use crate::wifi::{
    UplinkHint, WifiError, WifiLease, WifiResult,
    permit::WifiWritePermit,
    windows_connect_flow::{WindowsConnectOps, WindowsDhcpPollResult},
    windows_ip::{
        WindowsDnsSnapshot, WindowsIpInterfaceSnapshot, WindowsNicRestoreEntry,
        guard::{
            UplinkProtectionSnapshot, WindowsLiveAssociation, WindowsNicOps,
            WindowsRestoreOpOutcome,
        },
    },
};
use std::{net::Ipv4Addr, sync::Mutex, time::Duration};

pub(super) struct SimWinConnectOps {
    pub(super) backend: SimWindowsBackend,
    pub(super) nic_id: String,
    pub(super) profile_name: String,
    pub(super) ssid: String,
    pub(super) bssid: String,
    pub(super) fault: IsolationFault,
    pub(super) isolated_ip: Mutex<bool>,
    pub(super) isolated_dns: Mutex<bool>,
    pub(super) after_dhcp: Mutex<bool>,
}

impl WindowsConnectOps for SimWinConnectOps {
    fn snapshot_uplink(&self, hint: &UplinkHint) -> WifiResult<UplinkProtectionSnapshot> {
        let st = self.backend.state.lock().unwrap();
        let leak_nic = (*self.after_dhcp.lock().unwrap()
            && self.fault == IsolationFault::Ipv6DefaultRouteLeak)
            .then_some(self.nic_id.as_str());
        Ok(SimWindowsBackend::build_uplink_snapshot(
            &st, hint, leak_nic,
        ))
    }

    fn capture_baseline_and_record(&self, canonical: &str, if_index: u32) -> WifiResult<bool> {
        match self.fault {
            IsolationFault::MissingDnsBaseline => Ok(false),
            IsolationFault::BaselineError => {
                Err(WifiError::Io("GetInterfaceDnsSettings failed".into()))
            }
            _ => {
                self.backend
                    .restore_store
                    .record_if_absent(WindowsNicRestoreEntry {
                        nic_id: canonical.to_owned(),
                        if_index: Some(if_index),
                        ip_interface: WindowsIpInterfaceSnapshot {
                            use_automatic_metric: true,
                            metric: 35,
                            disable_default_routes: false,
                        },
                        dns: Some(WindowsDnsSnapshot {
                            domain: None,
                            name_server: Some(String::new()),
                            search_list: None,
                            registration_enabled: 1,
                            register_adapter_name: 0,
                            enable_llmnr: 1,
                            query_adapter_name: 1,
                            profile_name_server: None,
                        }),
                        profile_name: Some(self.profile_name.clone()),
                        ssid: Some(self.ssid.clone()),
                        bssid: Some(self.bssid.clone()),
                        restore_state: Default::default(),
                        captured_at: 1_750_000_000,
                    })
                    .map_err(|e| WifiError::Io(e.to_string()))?;
                Ok(true)
            }
        }
    }

    fn apply_ip_isolation(&self, _if_index: u32, permit: &dyn WifiWritePermit) -> WifiResult<()> {
        self.backend
            .record_write_and_check_permit("apply_ip_isolation", &self.nic_id, permit);
        permit.check()?;
        if self.fault == IsolationFault::ApplyIpError {
            return Err(WifiError::Io("SetIpInterfaceEntry failed".into()));
        }
        *self.isolated_ip.lock().unwrap() = true;
        Ok(())
    }

    fn apply_dns_isolation(
        &self,
        _canonical: &str,
        permit: &dyn WifiWritePermit,
    ) -> WifiResult<()> {
        self.backend
            .record_write_and_check_permit("apply_dns_isolation", &self.nic_id, permit);
        permit.check()?;
        if self.fault == IsolationFault::ApplyDnsError {
            return Err(WifiError::Io("SetInterfaceDnsSettings failed".into()));
        }
        *self.isolated_dns.lock().unwrap() = true;
        Ok(())
    }

    fn wlan_connect(
        &self,
        _canonical: &str,
        _ssid: &str,
        _desired_bssid: Option<[u8; 6]>,
        permit: &dyn WifiWritePermit,
    ) -> WifiResult<()> {
        self.backend
            .record_write_and_check_permit("wlan_connect", &self.nic_id, permit);
        permit.check()?;
        let ip = if self.nic_id == NIC1_GUID {
            Ipv4Addr::new(192, 0, 2, 11)
        } else {
            Ipv4Addr::new(192, 0, 2, 12)
        };
        self.backend.state.lock().unwrap().nics.insert(
            self.nic_id.clone(),
            NicLiveState::AgentAssociated {
                profile: self.profile_name.clone(),
                ssid: self.ssid.clone(),
                bssid: self.bssid.clone(),
                ip,
                isolated_ip: *self.isolated_ip.lock().unwrap(),
                isolated_dns: *self.isolated_dns.lock().unwrap(),
                deleted_default_routes: false,
                reapplied_dns: false,
                ipv6_leak: self.fault == IsolationFault::Ipv6DefaultRouteLeak,
            },
        );
        Ok(())
    }

    fn poll_acm_slice(&self, _slice: Duration) -> WifiResult<Option<()>> {
        Ok(Some(()))
    }

    fn acm_timeout_error(&self, ssid: &str) -> WifiError {
        WifiError::Timeout(ssid.to_owned())
    }

    fn disable_background_scan(
        &self,
        _canonical: &str,
        permit: &dyn WifiWritePermit,
    ) -> WifiResult<()> {
        self.backend
            .record_write_and_check_permit("disable_bg_scan", &self.nic_id, permit);
        permit.check()
    }

    fn poll_dhcp_lease(
        &self,
        canonical: &str,
        if_index: u32,
        friendly_name: &str,
        ssid: &str,
        bssid: Option<String>,
    ) -> WifiResult<Option<WindowsDhcpPollResult>> {
        *self.after_dhcp.lock().unwrap() = true;
        let ip = if self.nic_id == NIC1_GUID {
            Ipv4Addr::new(192, 0, 2, 11)
        } else {
            Ipv4Addr::new(192, 0, 2, 12)
        };
        Ok(Some(WindowsDhcpPollResult {
            lease: WifiLease {
                nic_id: canonical.to_owned(),
                interface_name: Some(friendly_name.to_owned()),
                if_index: Some(if_index),
                ssid: ssid.to_owned(),
                bssid,
                local_ip: ip,
                prefix_len: 24,
                dhcp_server_ip: Some(Ipv4Addr::new(192, 0, 2, 1)),
                gateway_ip: Some(Ipv4Addr::new(192, 0, 2, 1)),
                mock_endpoints: None,
            },
            has_dns_servers: true,
        }))
    }

    fn delete_default_routes(
        &self,
        _if_index: u32,
        permit: &dyn WifiWritePermit,
    ) -> WifiResult<usize> {
        self.backend
            .record_write_and_check_permit("delete_default_routes", &self.nic_id, permit);
        permit.check()?;
        if self.fault == IsolationFault::DeleteDefaultRoutesError {
            return Err(WifiError::Io("DeleteIpForwardEntry2 failed".into()));
        }
        if let Some(NicLiveState::AgentAssociated {
            deleted_default_routes,
            ..
        }) = self
            .backend
            .state
            .lock()
            .unwrap()
            .nics
            .get_mut(&self.nic_id)
        {
            *deleted_default_routes = true;
        }
        Ok(1)
    }

    fn reapply_dns_after_dhcp(
        &self,
        _canonical: &str,
        permit: &dyn WifiWritePermit,
    ) -> WifiResult<()> {
        self.backend
            .record_write_and_check_permit("reapply_dns_after_dhcp", &self.nic_id, permit);
        permit.check()?;
        if self.fault == IsolationFault::ReapplyDnsError {
            return Err(WifiError::Io(
                "SetInterfaceDnsSettings(post-dhcp) failed".into(),
            ));
        }
        if let Some(NicLiveState::AgentAssociated { reapplied_dns, .. }) = self
            .backend
            .state
            .lock()
            .unwrap()
            .nics
            .get_mut(&self.nic_id)
        {
            *reapplied_dns = true;
        }
        Ok(())
    }

    fn sleep_slice(&self, _slice: Duration) {}
}

pub(super) struct SimWinCleanupOps<'a> {
    pub(super) backend: &'a SimWindowsBackend,
    pub(super) permit: &'a dyn WifiWritePermit,
}

impl WindowsNicOps for SimWinCleanupOps<'_> {
    fn snapshot_uplink(&self, hint: &UplinkHint) -> WifiResult<UplinkProtectionSnapshot> {
        let st = self.backend.state.lock().unwrap();
        Ok(SimWindowsBackend::build_uplink_snapshot(&st, hint, None))
    }

    fn query_current_association(&self, canonical_nic: &str) -> WindowsLiveAssociation {
        match self.backend.state.lock().unwrap().nics.get(canonical_nic) {
            Some(NicLiveState::AgentAssociated {
                profile,
                ssid,
                bssid,
                ..
            }) => WindowsLiveAssociation::Associated {
                is_temporary_profile: true,
                profile_name: profile.clone(),
                ssid: ssid.clone(),
                bssid: Some(bssid.clone()),
            },
            Some(NicLiveState::UserAssociated { ssid, .. }) => WindowsLiveAssociation::Associated {
                is_temporary_profile: false,
                profile_name: format!("UserProfile-{ssid}"),
                ssid: ssid.clone(),
                bssid: Some("02:00:00:FF:FF:01".into()),
            },
            _ => WindowsLiveAssociation::Disconnected,
        }
    }

    fn disconnect_wlan(&self, canonical_nic: &str) -> WifiResult<()> {
        self.backend
            .record_write_and_check_permit("disconnect_wlan", canonical_nic, self.permit);
        self.permit.check()?;
        let mut st = self.backend.state.lock().unwrap();
        if !matches!(
            st.nics.get(canonical_nic),
            Some(NicLiveState::UserAssociated { .. })
        ) {
            st.nics
                .insert(canonical_nic.to_owned(), NicLiveState::Disconnected);
        }
        Ok(())
    }

    fn delete_default_routes(&self, if_index: u32) {
        let nic = if if_index == 21 { NIC1_GUID } else { NIC2_GUID };
        self.backend.record_write_and_check_permit(
            "cleanup_delete_default_routes",
            nic,
            self.permit,
        );
    }

    fn restore_ip(
        &self,
        _if_index: u32,
        canonical_nic: &str,
        _settings: &WindowsIpInterfaceSnapshot,
    ) -> WindowsRestoreOpOutcome {
        self.backend
            .record_write_and_check_permit("restore_ip", canonical_nic, self.permit);
        WindowsRestoreOpOutcome::Applied
    }

    fn restore_dns(
        &self,
        canonical_nic: &str,
        _settings: &WindowsDnsSnapshot,
    ) -> WindowsRestoreOpOutcome {
        self.backend
            .record_write_and_check_permit("restore_dns", canonical_nic, self.permit);
        WindowsRestoreOpOutcome::Applied
    }
}
