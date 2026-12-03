//! Explicit unsupported-platform stub for Wi-Fi Direct (SoftAP).

use crate::wifi::{
    UplinkHint, WifiConnectRequest, WifiDirectBackend, WifiDisconnectOutcome, WifiError,
    WifiFuture, WifiHostSnapshot, WifiInterfaceStatus, WifiLease, WifiResult,
    permit::{WifiCleanupPermit, WifiPermitLease, WifiRecoveryPermit},
    pool::PoolWriteCap,
};
use lp_agent_proto::ScannedWifiAp;
use std::time::Duration;

/// Stub backend used on operating systems without a native Wi-Fi Direct implementation
/// (for example macOS, or hosts before native OS backends are wired in).
#[derive(Debug, Default, Clone, Copy)]
pub struct UnsupportedWifiDirectBackend;

impl WifiDirectBackend for UnsupportedWifiDirectBackend {
    fn is_supported(&self) -> bool {
        false
    }

    fn inspect_host<'a>(
        &'a self,
        _uplink_hint: UplinkHint,
    ) -> WifiFuture<'a, WifiResult<WifiHostSnapshot>> {
        Box::pin(async { Err(WifiError::NotSupported) })
    }

    fn scan<'a>(
        &'a self,
        _nic_id: &'a str,
        _timeout: Duration,
        _permit: &'a WifiPermitLease,
        _cap: PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<Vec<ScannedWifiAp>>> {
        Box::pin(async { Err(WifiError::NotSupported) })
    }

    fn connect<'a>(
        &'a self,
        _req: WifiConnectRequest<'a>,
        _permit: &'a WifiPermitLease,
        _cap: PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<WifiLease>> {
        Box::pin(async { Err(WifiError::NotSupported) })
    }

    fn disconnect<'a>(
        &'a self,
        _nic_id: &'a str,
        _permit: &'a WifiCleanupPermit,
        _cap: PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<WifiDisconnectOutcome>> {
        Box::pin(async { Err(WifiError::NotSupported) })
    }

    fn query_status<'a>(
        &'a self,
        _nic_id: &'a str,
    ) -> WifiFuture<'a, WifiResult<WifiInterfaceStatus>> {
        Box::pin(async { Err(WifiError::NotSupported) })
    }

    fn recover_leftover_state<'a>(
        &'a self,
        _permit: &'a WifiRecoveryPermit,
        _cap: PoolWriteCap,
    ) -> WifiFuture<'a, WifiResult<()>> {
        Box::pin(async { Ok(()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wifi::{
        pool::{WifiAcquirePurpose, WifiAcquireRequest, WifiConnectionPool},
        secrets::WifiSecretStore,
        uplink::WifiDirectConfig,
    };
    use lp_agent_proto::{WifiDirectHostStatus, WifiSecurityKind};
    use std::sync::Arc;

    #[tokio::test]
    async fn unsupported_backend_via_pool_rejects_writes_and_allows_noop_recovery() {
        let backend = Arc::new(UnsupportedWifiDirectBackend);
        assert!(!backend.is_supported());
        assert_eq!(
            backend.list_interfaces(UplinkHint::default()).await,
            Err(WifiError::NotSupported)
        );
        assert_eq!(
            backend.query_status("wlan1").await,
            Err(WifiError::NotSupported)
        );

        let pool = WifiConnectionPool::new(
            backend,
            Arc::new(WifiSecretStore::in_memory()),
            WifiDirectConfig::default(),
            UplinkHint::default(),
        );
        let assessment = pool.assess_host().await.unwrap();
        assert_eq!(assessment.host_status, WifiDirectHostStatus::Unsupported);
        assert_eq!(pool.scan().await, Err(WifiError::NotSupported));
        let req = WifiAcquireRequest {
            device_key: "020000000001",
            ssid: "DIRECT-12345_QL-810W",
            bssid: None,
            security: WifiSecurityKind::Wpa2Psk,
            catalog_rule: None,
            explicit_passphrase: None,
            purpose: WifiAcquirePurpose::InteractiveOp,
            connect_timeout: Some(Duration::from_secs(1)),
        };
        assert_eq!(pool.acquire(req).await.err(), Some(WifiError::NotSupported));
        assert_eq!(pool.recover_on_startup().await, Ok(()));
    }
}
