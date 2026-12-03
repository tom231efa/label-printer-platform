use super::*;
use crate::wifi::{WifiInterfaceInfo, WifiLinkState};
use std::time::Duration;

fn wired_assessment(nics: &[&str]) -> WifiHostAssessment {
    WifiHostAssessment {
        primary_uplink: PrimaryUplinkKind::Wired,
        host_status: if nics.is_empty() {
            WifiDirectHostStatus::NoDedicatedNic
        } else {
            WifiDirectHostStatus::Ready
        },
        interfaces: nics
            .iter()
            .map(|id| WifiInterfaceInfo {
                nic_id: (*id).to_owned(),
                display_name: (*id).to_owned(),
                if_index: Some(2),
                mac_address: None,
                is_physical_wifi: true,
                powered: true,
                is_primary_uplink: false,
                link_state: WifiLinkState::Disconnected,
                current_ssid: None,
                ipv4_addrs: Vec::new(),
                role: WifiNicRole::Eligible,
            })
            .collect(),
        eligible_nic_ids: nics.iter().map(|s| (*s).to_owned()).collect(),
        scan_restricted_by_location: false,
    }
}

fn wireless_assessment(protected_nic: &str) -> WifiHostAssessment {
    WifiHostAssessment {
        primary_uplink: PrimaryUplinkKind::Wireless,
        host_status: WifiDirectHostStatus::WirelessUplinkDisabled,
        interfaces: vec![WifiInterfaceInfo {
            nic_id: protected_nic.to_owned(),
            display_name: protected_nic.to_owned(),
            if_index: Some(1),
            mac_address: None,
            is_physical_wifi: true,
            powered: true,
            is_primary_uplink: true,
            link_state: WifiLinkState::Connected,
            current_ssid: Some("OfficeWiFi".into()),
            ipv4_addrs: Vec::new(),
            role: WifiNicRole::UplinkProtected,
        }],
        eligible_nic_ids: Vec::new(),
        scan_restricted_by_location: false,
    }
}

#[tokio::test]
async fn permit_starts_closed_and_expires_after_ttl() {
    let auth = WifiPermitAuthority::new_for_tests(WifiPermitConfig {
        check_interval: Duration::from_millis(20),
        evidence_ttl: Duration::from_millis(60),
        inspect_timeout: Duration::from_millis(50),
    });
    assert!(auth.issue_nic_handle_for_tests("wlan0").is_err());

    let now = Instant::now();
    let (snap, _) = auth.update_from_assessment_for_tests(wired_assessment(&["wlan0"]), now);
    assert!(snap.allowed);
    assert_eq!(snap.generation, 1);

    let handle = auth.issue_nic_handle_for_tests("wlan0").unwrap();
    assert!(handle.check().is_ok());

    let (snap2, invalidated) =
        auth.update_from_assessment_for_tests(wired_assessment(&["wlan0"]), Instant::now());
    assert!(!invalidated);
    assert_eq!(snap2.generation, 1);
    assert!(handle.check().is_ok());

    let err = tokio::time::timeout(Duration::from_millis(300), handle.wait_revoked())
        .await
        .expect("TTL expiration must trigger wait_revoked");
    assert_eq!(err, WifiError::UplinkUnknown);
    assert!(handle.check().is_err());
}

#[tokio::test]
async fn permit_revocation_and_flap_permanently_invalidates_old_generation() {
    let auth = WifiPermitAuthority::new_for_tests(WifiPermitConfig::default());
    let _ = auth.update_from_assessment_for_tests(wired_assessment(&["wlan0"]), Instant::now());
    let old_handle = auth.issue_nic_handle_for_tests("wlan0").unwrap();
    assert_eq!(old_handle.generation(), 1);

    let revoked =
        auth.revoke_on_error_for_tests(WifiError::Timeout("timeout".into()), Instant::now());
    assert!(!revoked.allowed);
    assert_eq!(revoked.generation, 2);
    assert_eq!(revoked.host_status, WifiDirectHostStatus::UplinkUnknown);
    assert!(old_handle.check().is_err());

    let regranted = auth
        .update_from_assessment_for_tests(wired_assessment(&["wlan0"]), Instant::now())
        .0;
    assert!(regranted.allowed);
    assert_eq!(regranted.generation, 3);
    assert!(old_handle.check().is_err());

    let new_handle = auth.issue_nic_handle_for_tests("wlan0").unwrap();
    assert_eq!(new_handle.generation(), 3);
    assert!(new_handle.check().is_ok());
}

#[tokio::test]
async fn permit_order_seq_and_peer_epoch_discard_stale_checks() {
    let auth = WifiPermitAuthority::new_for_tests(WifiPermitConfig::default());
    let t1 = auth.begin_check_for_tests();
    let t2 = auth.begin_check_for_tests();
    assert!(t2.seq > t1.seq);
    assert_eq!(t1.peer_epoch, t2.peer_epoch);

    // t2 finishes first with Wireless -> applied.
    let res2 = auth.update_from_assessment_ordered_for_tests(
        t2,
        wireless_assessment("wlan0"),
        Instant::now(),
    );
    assert!(matches!(res2, PermitApplyOutcome::Applied { .. }));
    assert!(!auth.snapshot().allowed);

    // Older t1 finishes later with Wired -> MUST be discarded!
    let res1 = auth.update_from_assessment_ordered_for_tests(
        t1,
        wired_assessment(&["wlan0"]),
        Instant::now(),
    );
    assert!(matches!(res1, PermitApplyOutcome::StaleDiscarded(_)));
    assert!(!auth.snapshot().allowed);
    assert_eq!(auth.snapshot().primary_uplink, PrimaryUplinkKind::Wireless);

    // Start t3 under epoch 1, then change peer epoch -> t3 must be discarded!
    let t3 = auth.begin_check_for_tests();
    let new_epoch = auth.on_uplink_hint_changed_for_tests();
    assert!(new_epoch > t3.peer_epoch);
    let res3 = auth.update_from_assessment_ordered_for_tests(
        t3,
        wired_assessment(&["wlan0"]),
        Instant::now(),
    );
    assert!(matches!(res3, PermitApplyOutcome::StaleDiscarded(_)));
    assert!(!auth.snapshot().allowed);

    // New check t4 under new epoch succeeds.
    let t4 = auth.begin_check_for_tests();
    assert_eq!(t4.peer_epoch, new_epoch);
    let res4 = auth.update_from_assessment_ordered_for_tests(
        t4,
        wired_assessment(&["wlan0"]),
        Instant::now(),
    );
    assert!(matches!(res4, PermitApplyOutcome::Applied { .. }));
    assert!(auth.snapshot().allowed);
}

#[tokio::test]
async fn cancel_on_drop_immediately_invalidates_derived_permit_without_changing_parent() {
    let auth = WifiPermitAuthority::new_for_tests(WifiPermitConfig::default());
    let _ = auth.update_from_assessment_for_tests(wired_assessment(&["wlan0"]), Instant::now());
    let parent = auth.issue_nic_handle_for_tests("wlan0").unwrap();
    let (child, cancel_guard) = parent.with_cancel_on_drop();
    assert!(child.check().is_ok());
    assert!(!child.is_cancelled());

    drop(cancel_guard);
    assert!(child.is_cancelled());
    assert!(child.check().is_err());
    assert!(parent.check().is_ok());

    let err = tokio::time::timeout(Duration::from_millis(100), child.wait_revoked())
        .await
        .expect("cancelled child permit must immediately wake wait_revoked");
    assert!(matches!(err, WifiError::Disconnected(_)));
}
