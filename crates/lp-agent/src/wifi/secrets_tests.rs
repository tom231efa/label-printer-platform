use super::*;
use crate::wifi::WifiError;
use lp_agent_proto::{
    CatalogWifiDirectRule, DEFAULT_WIFI_DIRECT_TCP_PORT, WifiCredentialState,
    WifiDirectDefaultPasswordPolicy, WifiDirectNetProtocol, WifiSecurityKind,
};

fn temp_secret_dir(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("lp-agent-wd-sec-{tag}-{}", uuid::Uuid::new_v4()))
}

fn rule_with_policy(
    policy: WifiDirectDefaultPasswordPolicy,
    hint: Option<&str>,
) -> CatalogWifiDirectRule {
    CatalogWifiDirectRule {
        protocol: WifiDirectNetProtocol::BrotherSnmpTcp9100,
        ssid_prefixes: vec!["DIRECT-".into()],
        ssid_model_tokens: vec!["QL-810W".into()],
        default_password_policy: policy,
        default_password_hint: hint.map(str::to_owned),
        fallback_ip: None,
        tcp_port: DEFAULT_WIFI_DIRECT_TCP_PORT,
        series_code: Some(0x34),
        model_code: Some(0x39),
        status_length: Some(32),
        invalidate_bytes: None,
        supports_tape_feed: false,
        supports_device_settings: false,
        supports_cancel: false,
    }
}

#[test]
fn secret_store_persists_redacts_debug_enforces_mode_and_deletes_when_empty() {
    let dir = temp_secret_dir("persist");
    let store = WifiSecretStore::open(&dir).unwrap();
    let pw = SecretPassphrase::new("synthetic-wd-pass-9876");

    store
        .set("020000112233", "DIRECT-12345_QL-810W", pw)
        .unwrap();
    assert!(store.has("020000112233"));
    assert_eq!(store.list_device_keys(), vec!["020000112233".to_owned()]);

    let store_dbg = format!("{store:?}");
    assert!(!store_dbg.contains("synthetic-wd-pass-9876"));

    let loaded = store.get("020000112233").unwrap().unwrap();
    assert_eq!(loaded.passphrase.as_str(), "synthetic-wd-pass-9876");
    let entry_dbg = format!("{loaded:?}");
    assert!(entry_dbg.contains("[REDACTED]"));
    assert!(!entry_dbg.contains("synthetic-wd-pass-9876"));

    // Reopen from disk and confirm persistence + permissions.
    let reopened = WifiSecretStore::open(&dir).unwrap();
    assert_eq!(
        reopened
            .get("020000112233")
            .unwrap()
            .unwrap()
            .passphrase
            .as_str(),
        "synthetic-wd-pass-9876"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file_path = dir.join(WIFI_SECRETS_FILE);
        let dir_mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        let file_mode = fs::metadata(&file_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(file_mode, 0o600);

        // Overly permissive mode must be rejected on open.
        fs::set_permissions(&file_path, fs::Permissions::from_mode(0o644)).unwrap();
        let err = WifiSecretStore::open(&dir).unwrap_err();
        assert!(err.to_string().contains("权限过宽"));
        fs::set_permissions(&file_path, fs::Permissions::from_mode(0o600)).unwrap();

        // Symlink must be rejected on open.
        let link_dir = temp_secret_dir("symlink");
        fs::create_dir_all(&link_dir).unwrap();
        std::os::unix::fs::symlink(&file_path, link_dir.join(WIFI_SECRETS_FILE)).unwrap();
        assert!(WifiSecretStore::open(&link_dir).is_err());
        let _ = fs::remove_dir_all(&link_dir);
    }

    // Removing the last entry removes the file from disk completely.
    assert!(reopened.remove("020000112233").unwrap());
    assert!(!reopened.has("020000112233"));
    assert!(!dir.join(WIFI_SECRETS_FILE).exists());
    assert!(!reopened.remove("020000112233").unwrap());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn secret_store_rejects_empty_or_control_passphrases() {
    let store = WifiSecretStore::in_memory();
    assert!(
        store
            .set(
                "020000112233",
                "DIRECT-12345_QL-810W",
                SecretPassphrase::new("")
            )
            .is_err()
    );
    assert!(
        store
            .set(
                "020000112233",
                "DIRECT-12345_QL-810W",
                SecretPassphrase::new("bad\npass")
            )
            .is_err()
    );
}

#[test]
fn default_password_policy_allows_only_one_attempt_and_stops_on_failure() {
    let secrets = WifiSecretStore::in_memory();
    let tracker = WifiAuthTracker::new();
    let ql_rule = rule_with_policy(
        WifiDirectDefaultPasswordPolicy::BrotherPrefixSerial5Once,
        Some("810"),
    );
    let key = "020000112233";
    let ssid = "DIRECT-12345_QL-810W";

    assert_eq!(
        compute_credential_state(
            key,
            ssid,
            Some(&ql_rule),
            WifiSecurityKind::Wpa2Psk,
            &secrets,
            &tracker
        ),
        WifiCredentialState::FactoryDefaultAvailable
    );
    let first = resolve_passphrase(
        key,
        ssid,
        Some(&ql_rule),
        WifiSecurityKind::Wpa2Psk,
        &secrets,
        &tracker,
    )
    .unwrap();
    assert!(first.is_documented_default());
    assert_eq!(first.passphrase().unwrap().as_str(), "81012345");
    assert!(!format!("{first:?}").contains("81012345"));

    // After the single factory-default attempt fails, state becomes AuthFailed and further
    // resolution refuses to retry the default passphrase.
    tracker.record_auth_failed(key, true);
    assert_eq!(
        compute_credential_state(
            key,
            ssid,
            Some(&ql_rule),
            WifiSecurityKind::Wpa2Psk,
            &secrets,
            &tracker
        ),
        WifiCredentialState::AuthFailed
    );
    assert!(matches!(
        resolve_passphrase(
            key,
            ssid,
            Some(&ql_rule),
            WifiSecurityKind::Wpa2Psk,
            &secrets,
            &tracker
        ),
        Err(WifiError::AuthFailed(_))
    ));

    // Once the administrator supplies a password, it switches to Configured.
    secrets
        .set(key, ssid, SecretPassphrase::new("synthetic-wdp-88"))
        .unwrap();
    tracker.on_credential_set(key);
    assert_eq!(
        compute_credential_state(
            key,
            ssid,
            Some(&ql_rule),
            WifiSecurityKind::Wpa2Psk,
            &secrets,
            &tracker
        ),
        WifiCredentialState::Configured
    );
    let configured = resolve_passphrase(
        key,
        ssid,
        Some(&ql_rule),
        WifiSecurityKind::Wpa2Psk,
        &secrets,
        &tracker,
    )
    .unwrap();
    assert!(!configured.is_documented_default());
    assert_eq!(
        configured.passphrase().unwrap().as_str(),
        "synthetic-wdp-88"
    );

    // Clearing the user password does NOT re-enable the already-exhausted factory default.
    secrets.remove(key).unwrap();
    tracker.on_credential_cleared(key);
    assert_eq!(
        compute_credential_state(
            key,
            ssid,
            Some(&ql_rule),
            WifiSecurityKind::Wpa2Psk,
            &secrets,
            &tracker
        ),
        WifiCredentialState::AuthFailed
    );
    assert!(matches!(
        resolve_passphrase(
            key,
            ssid,
            Some(&ql_rule),
            WifiSecurityKind::Wpa2Psk,
            &secrets,
            &tracker
        ),
        Err(WifiError::AuthFailed(_))
    ));
}

#[test]
fn open_and_user_required_policies_resolve_as_expected() {
    let secrets = WifiSecretStore::in_memory();
    let tracker = WifiAuthTracker::new();

    let open_rule = rule_with_policy(WifiDirectDefaultPasswordPolicy::Open, None);
    assert_eq!(
        compute_credential_state(
            "020000112201",
            "Brother VC-500W 1234",
            Some(&open_rule),
            WifiSecurityKind::Open,
            &secrets,
            &tracker
        ),
        WifiCredentialState::NotRequired
    );
    assert_eq!(
        resolve_passphrase(
            "020000112201",
            "Brother VC-500W 1234",
            Some(&open_rule),
            WifiSecurityKind::Open,
            &secrets,
            &tracker
        )
        .unwrap(),
        PassphraseSource::Open
    );

    let wdp_rule = rule_with_policy(WifiDirectDefaultPasswordPolicy::UserRequired, None);
    assert_eq!(
        compute_credential_state(
            "020000112202",
            "DIRECT-12345_TD-2350D",
            Some(&wdp_rule),
            WifiSecurityKind::Wpa2Psk,
            &secrets,
            &tracker
        ),
        WifiCredentialState::Required
    );
    assert_eq!(
        resolve_passphrase(
            "020000112202",
            "DIRECT-12345_TD-2350D",
            Some(&wdp_rule),
            WifiSecurityKind::Wpa2Psk,
            &secrets,
            &tracker
        ),
        Err(WifiError::CredentialRequired)
    );
}

#[test]
fn zero_bytes_clears_buffer_contents() {
    let mut buf = b"synthetic-secret-mem".to_vec();
    zero_bytes(&mut buf);
    assert!(buf.iter().all(|&b| b == 0));
}

#[test]
fn legacy_v1_secret_file_is_rejected_and_quarantined() {
    let dir = temp_secret_dir("legacy-v1-dropped");
    fs::create_dir_all(&dir).unwrap();
    let file_path = dir.join(WIFI_SECRETS_FILE);
    let (scheme, ciphertext_b64) = protect_passphrase(b"synthetic-legacy-pw").unwrap();
    let legacy = serde_json::json!({
        "version": 1,
        "entries": {
            "020000112244": {
                "ssid": "OfficeLegacyPrinterAP",
                "scheme": scheme,
                "ciphertext_b64": ciphertext_b64,
                "updated_at": 1_700_000_000i64
            }
        }
    });
    fs::write(&file_path, serde_json::to_vec_pretty(&legacy).unwrap()).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(&file_path, fs::Permissions::from_mode(0o600)).unwrap();
    }

    let store = WifiSecretStore::open(&dir).expect("legacy v1 must be quarantined and open empty");
    assert!(store.get("020000112244").unwrap().is_none());
    assert!(store.list_device_keys().is_empty());
    assert!(store.list_persisted_devices().is_empty());
    assert!(!file_path.exists(), "legacy v1 file must be quarantined");

    let quarantined_count = fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("wifi_secrets.json.corrupt."))
        })
        .count();
    assert_eq!(quarantined_count, 1);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn corrupt_secret_file_is_quarantined_preserving_mode_and_starts_empty() {
    let dir = temp_secret_dir("corrupt-quarantine");
    fs::create_dir_all(&dir).unwrap();
    let file_path = dir.join(WIFI_SECRETS_FILE);
    fs::write(&file_path, b"{not-valid-json").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(&file_path, fs::Permissions::from_mode(0o600)).unwrap();
    }

    let store = WifiSecretStore::open(&dir).expect("corrupt secret file must quarantine and open");
    assert!(store.list_device_keys().is_empty());
    assert!(store.list_persisted_devices().is_empty());
    assert!(
        !file_path.exists(),
        "corrupt original file should have been renamed away"
    );

    let quarantined: Vec<PathBuf> = fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("wifi_secrets.json.corrupt."))
        })
        .collect();
    assert_eq!(
        quarantined.len(),
        1,
        "expected one timestamped quarantine file"
    );
    assert_eq!(fs::read(&quarantined[0]).unwrap(), b"{not-valid-json");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&quarantined[0]).unwrap().permissions().mode() & 0o777;
        assert_eq!(
            mode, 0o600,
            "quarantined file permissions must not be relaxed"
        );
    }

    // Saving a fresh credential afterwards writes a clean v2 file.
    store
        .set(
            "020000112299",
            "DIRECT-9999_PT-P950NW",
            SecretPassphrase::new("synthetic-fresh-pw"),
        )
        .unwrap();
    let reopened = WifiSecretStore::open(&dir).unwrap();
    assert_eq!(
        reopened
            .get("020000112299")
            .unwrap()
            .unwrap()
            .passphrase
            .as_str(),
        "synthetic-fresh-pw"
    );

    // Unsupported schema version is also quarantined instead of disabling Wi-Fi Direct.
    fs::write(&file_path, br#"{"version":99,"entries":{}}"#).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&file_path, fs::Permissions::from_mode(0o600)).unwrap();
    }
    let reopened_empty = WifiSecretStore::open(&dir).expect("unsupported version must quarantine");
    assert!(reopened_empty.list_device_keys().is_empty());
    let quarantined_count = fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("wifi_secrets.json.corrupt."))
        })
        .count();
    assert_eq!(quarantined_count, 2);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn b6_resolve_passphrase_rejects_old_secret_when_ssid_changes_for_same_device_key() {
    let dir = temp_secret_dir("ssid-binding");
    let store = WifiSecretStore::open(&dir).unwrap();
    let tracker = WifiAuthTracker::new();
    let rule = rule_with_policy(WifiDirectDefaultPasswordPolicy::UserRequired, None);

    store
        .set(
            "020000112233",
            "DIRECT-ORIG_QL-810W",
            SecretPassphrase::new("orig-secret-pass"),
        )
        .unwrap();

    // Same device_key with original SSID returns Configured & stored passphrase.
    assert_eq!(
        compute_credential_state(
            "020000112233",
            "DIRECT-ORIG_QL-810W",
            Some(&rule),
            WifiSecurityKind::Wpa2Psk,
            &store,
            &tracker,
        ),
        WifiCredentialState::Configured
    );

    // Same device_key broadcasting a DIFFERENT SSID (including whitespace difference) must NOT
    // receive the old passphrase.
    for other_ssid in [
        "DIRECT-SPOOF_QL-810W",
        " DIRECT-ORIG_QL-810W",
        "DIRECT-ORIG_QL-810W ",
    ] {
        assert_eq!(
            compute_credential_state(
                "020000112233",
                other_ssid,
                Some(&rule),
                WifiSecurityKind::Wpa2Psk,
                &store,
                &tracker,
            ),
            WifiCredentialState::Required,
            "changed SSID {other_ssid:?} must not show Configured for old passphrase"
        );
        let res = resolve_passphrase(
            "020000112233",
            other_ssid,
            Some(&rule),
            WifiSecurityKind::Wpa2Psk,
            &store,
            &tracker,
        );
        assert!(
            matches!(res, Err(WifiError::CredentialRequired)),
            "changed SSID {other_ssid:?} must NOT reuse old passphrase, got {res:?}"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn b7_two_writers_each_add_credential_both_persist() {
    let dir = temp_secret_dir("two-writers");
    let writer_a = WifiSecretStore::open(&dir).unwrap();
    let writer_b = WifiSecretStore::open(&dir).unwrap();

    writer_a
        .set(
            "020000111111",
            "DIRECT-AAA_QL-810W",
            SecretPassphrase::new("pass-aaa-111"),
        )
        .unwrap();
    writer_b
        .set(
            "020000222222",
            "DIRECT-BBB_QL-810W",
            SecretPassphrase::new("pass-bbb-222"),
        )
        .unwrap();

    let reopened = WifiSecretStore::open(&dir).unwrap();
    assert_eq!(
        reopened
            .get_for_ssid("020000111111", "DIRECT-AAA_QL-810W")
            .unwrap()
            .map(|s| s.passphrase.as_str().to_owned())
            .as_deref(),
        Some("pass-aaa-111"),
        "writer B must not clobber writer A's entry"
    );
    assert_eq!(
        reopened
            .get_for_ssid("020000222222", "DIRECT-BBB_QL-810W")
            .unwrap()
            .map(|s| s.passphrase.as_str().to_owned())
            .as_deref(),
        Some("pass-bbb-222"),
        "writer B's entry must persist"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn b7_removing_secret_file_prevents_stale_store_from_returning_cached_passphrase() {
    let dir = temp_secret_dir("removed-file");
    let store = WifiSecretStore::open(&dir).unwrap();
    store
        .set(
            "020000333333",
            "DIRECT-CCC_QL-810W",
            SecretPassphrase::new("pass-ccc-333"),
        )
        .unwrap();
    assert!(store.get("020000333333").unwrap().is_some());

    // Move secret file away externally.
    fs::rename(dir.join(WIFI_SECRETS_FILE), dir.join("moved_away.json")).unwrap();
    assert_eq!(
        store.get("020000333333").unwrap(),
        None,
        "stale store must not return cached passphrase after file is removed"
    );
    assert!(!store.has("020000333333"));
    assert!(!store.has_for_ssid("020000333333", "DIRECT-CCC_QL-810W"));
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn b7_removing_last_entry_fails_without_deleting_when_file_mode_is_0644() {
    use std::os::unix::fs::PermissionsExt;

    let dir = temp_secret_dir("remove-wide");
    let store = WifiSecretStore::open(&dir).unwrap();
    store
        .set(
            "020000444444",
            "DIRECT-DDD_QL-810W",
            SecretPassphrase::new("pass-ddd-444"),
        )
        .unwrap();
    let file_path = dir.join(WIFI_SECRETS_FILE);
    fs::set_permissions(&file_path, fs::Permissions::from_mode(0o644)).unwrap();

    let res = store.remove("020000444444");
    assert!(
        res.is_err(),
        "removing last credential from 0644 secret file must fail, got {res:?}"
    );
    assert!(
        file_path.exists(),
        "0644 secret file must NOT be deleted when permission check fails"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn r3c_must4_open_rereads_under_lock_before_quarantining_repaired_file() {
    for round in 0..5 {
        let dir = temp_secret_dir(&format!("reread-lock-{round}"));
        fs::create_dir_all(&dir).unwrap();
        let file_path = dir.join(WIFI_SECRETS_FILE);
        fs::write(&file_path, b"{truncated-corrupt-json").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
            fs::set_permissions(&file_path, fs::Permissions::from_mode(0o600)).unwrap();
        }

        // Hold StateMutationLock so opener reads the initial corrupt bytes and then blocks on the
        // lock while the concurrent writer repairs `wifi_secrets.json`.
        let lock = StateMutationLock::acquire(&dir).unwrap();
        let dir_for_opener = dir.clone();
        let opener = std::thread::spawn(move || WifiSecretStore::open(&dir_for_opener));

        // Give opener time to finish the unlocked first read and wait on StateMutationLock.
        std::thread::sleep(std::time::Duration::from_millis(40));

        let (scheme, ciphertext_b64) = protect_passphrase(b"repaired-secret-pass-42").unwrap();
        let mut entries = BTreeMap::new();
        entries.insert(
            "020000556677".to_owned(),
            PersistedSecretEntry {
                ssid: "DIRECT-55667_QL-810W".to_owned(),
                scheme: scheme.to_owned(),
                ciphertext_b64,
                updated_at: 1_750_000_000,
                identity: WifiDeviceIdentity::default(),
            },
        );
        let valid_doc = PersistedSecretsFile {
            version: SECRETS_SCHEMA_VERSION,
            entries,
            devices: BTreeMap::new(),
        };
        let bytes = serde_json::to_vec_pretty(&valid_doc).unwrap();
        write_private_secret_atomic(&file_path, &bytes).unwrap();
        drop(lock);

        let opened = opener
            .join()
            .expect("opener thread must not panic")
            .expect("repaired file must open cleanly without quarantine");
        assert_eq!(
            opened.list_device_keys(),
            vec!["020000556677".to_owned()],
            "round {round}: repaired secret must remain active"
        );
        assert_eq!(
            opened
                .get("020000556677")
                .unwrap()
                .unwrap()
                .passphrase
                .as_str(),
            "repaired-secret-pass-42"
        );
        let corrupt_files = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("wifi_secrets.json.corrupt."))
            })
            .count();
        assert_eq!(
            corrupt_files, 0,
            "round {round}: concurrently repaired secret file MUST NOT be quarantined"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
