use super::*;
use crate::service::{
    linux::{
        LINUX_SERVICE_UNIT_NAME, LINUX_UNINSTALL_PATH_NAME, LinuxPaths, build_install_plan,
        build_uninstall_plan, embedded_dbus_policy, embedded_polkit_rules, embedded_udev_rules,
        execute_install_plan, execute_uninstall_plan, parse_euid_from_proc_status,
        render_service_unit, render_uninstall_path_unit, render_uninstall_service_unit,
    },
    windows::{
        SID_BUILTIN_ADMINS, SID_LOCAL_SYSTEM, WindowsPaths,
        build_install_plan as build_win_install_plan,
        build_uninstall_plan as build_win_uninstall_plan, format_service_command_line,
    },
};
use std::sync::Mutex;

#[derive(Default)]
struct RecordingRunner {
    commands: Mutex<Vec<CommandSpec>>,
}

impl CommandRunner for RecordingRunner {
    fn run(&self, spec: &CommandSpec) -> Result<()> {
        self.commands.lock().unwrap().push(spec.clone());
        Ok(())
    }
}

#[test]
fn privilege_guard_and_proc_status_euid_parsing() {
    assert!(ensure_privileged(true).is_ok());
    let err = ensure_privileged(false).unwrap_err();
    assert!(err.to_string().contains("管理员权限"));

    let root_status = "Name:\tlp-agent\nUid:\t1000\t0\t0\t0\nGid:\t1000\t0\t0\t0\n";
    assert_eq!(parse_euid_from_proc_status(root_status), Some(0));

    let user_status = "Name:\tlp-agent\nUid:\t1000\t1000\t1000\t1000\n";
    assert_eq!(parse_euid_from_proc_status(user_status), Some(1000));
    assert_eq!(parse_euid_from_proc_status("Name:\tfoo\n"), None);
}

#[test]
fn should_skip_enroll_is_idempotent_only_for_matching_server() {
    let creds = StoredCredentials {
        server_url: "http://192.168.1.10:18088/".into(),
        agent_id: "ag_01".into(),
        agent_token: "tok".into(),
        ws_path: Some("/api/agent/ws".into()),
        ca_cert_path: None,
        allow_insecure_lan: false,
    };

    let same = parse_server_url_syntax("http://192.168.1.10:18088").unwrap();
    let diff_port = parse_server_url_syntax("http://192.168.1.10:18089").unwrap();
    let diff_host = parse_server_url_syntax("http://192.168.1.20:18088").unwrap();
    let diff_scheme = parse_server_url_syntax("https://192.168.1.10:18088").unwrap();

    assert!(should_skip_enroll(Some(&creds), &same));
    assert!(!should_skip_enroll(None, &same));
    assert!(!should_skip_enroll(Some(&creds), &diff_port));
    assert!(!should_skip_enroll(Some(&creds), &diff_host));
    assert!(!should_skip_enroll(Some(&creds), &diff_scheme));
}

#[test]
fn linux_rendered_units_match_deploy_template_and_hardening_invariants() {
    let deploy_unit = include_str!("../../deploy/lp-agent.service");
    let rendered = render_service_unit(
        Path::new("/usr/local/bin/lp-agent"),
        Path::new("/var/lib/lp-agent"),
    );
    assert_eq!(rendered, deploy_unit);

    let path_unit = render_uninstall_path_unit(Path::new("/var/lib/lp-agent"));
    assert!(path_unit.contains("PathExists=/var/lib/lp-agent/.uninstall-requested"));

    let svc_unit = render_uninstall_service_unit(
        Path::new("/usr/local/bin/lp-agent"),
        Path::new("/var/lib/lp-agent"),
    );
    assert!(svc_unit.contains("Type=oneshot"));
    assert!(svc_unit.contains(
        "ExecStart=/usr/local/bin/lp-agent uninstall --state-dir /var/lib/lp-agent --from-service"
    ));

    let rules = embedded_udev_rules();
    assert!(rules.contains("ATTR{idVendor}==\"04f9\""));
    assert!(rules.contains("ATTR{idVendor}==\"04b8\", ATTR{idProduct}==\"0705\""));
    assert!(rules.contains("ATTR{idVendor}==\"04b8\", ATTR{idProduct}==\"0704\""));
    assert!(rules.contains("ATTR{idVendor}==\"144d\""));

    // Bluetooth policy grants least-privilege BlueZ ObjectManager, bounded LE discovery, and GATT
    // characteristic I/O to lp-agent without pairing-agent or adapter-admin privileges.
    let dbus_policy = embedded_dbus_policy();
    assert!(dbus_policy.contains("user=\"lp-agent\""));
    assert!(dbus_policy.contains("send_destination=\"org.bluez\""));
    assert!(dbus_policy.contains("GetManagedObjects"));
    assert!(dbus_policy.contains("org.bluez.GattCharacteristic1"));
    assert!(dbus_policy.contains("WriteValue"));
    assert!(dbus_policy.contains("StartNotify"));
    assert!(!dbus_policy.contains("AgentManager1"));
    assert!(!dbus_policy.contains("send_member=\"Pair\""));
    assert!(
        rendered
            .lines()
            .any(|line| line
                == "After=network-online.target bluetooth.target NetworkManager.service"),
        "lp-agent.service must order startup after NetworkManager.service"
    );
    for line in rendered.lines() {
        if line.starts_with("Wants=")
            || line.starts_with("Requires=")
            || line.starts_with("BindsTo=")
            || line.starts_with("PartOf=")
        {
            assert!(
                !line.contains("NetworkManager"),
                "NetworkManager must be ordering-only (After=), not a dependency: {line}"
            );
        }
    }
    assert!(!rendered.contains("SupplementaryGroups=bluetooth"));

    // NetworkManager polkit rule grants least-privilege Wi-Fi Direct operations solely to
    // lp-agent without radio toggles, hostname/global-DNS edits, reload, or hotspot sharing.
    let polkit_rules = embedded_polkit_rules();
    assert!(polkit_rules.contains("subject.user !== \"lp-agent\""));
    assert!(polkit_rules.contains("\"org.freedesktop.NetworkManager.network-control\""));
    assert!(polkit_rules.contains("\"org.freedesktop.NetworkManager.wifi.scan\""));
    assert!(polkit_rules.contains("\"org.freedesktop.NetworkManager.settings.modify.system\""));
    assert!(polkit_rules.contains("polkit.Result.YES"));
    assert!(!polkit_rules.contains("enable-disable-network"));
    assert!(!polkit_rules.contains("enable-disable-wifi"));
    assert!(!polkit_rules.contains("settings.modify.hostname"));
    assert!(!polkit_rules.contains("settings.modify.global-dns"));
    assert!(!polkit_rules.contains("wifi.share"));
    assert!(!polkit_rules.contains(".reload"));
}

#[test]
fn linux_install_reinstall_and_uninstall_plans_execute_cleanly_under_temp_root() {
    let root = std::env::temp_dir().join(format!("lp-agent-linux-svc-{}", uuid::Uuid::new_v4()));
    let fake_exe = root.join("downloads/lp-agent-linux-x86_64");
    fs::create_dir_all(fake_exe.parent().unwrap()).unwrap();
    fs::write(&fake_exe, b"fake-elf-v1").unwrap();

    let paths = LinuxPaths::under_root(&root, Path::new("/var/lib/lp-agent"));

    // 1. Fresh install on a USB-only host (no bluetooth group): writes units, udev, and dbus
    //    policy without requiring a nonexistent bluetooth group.
    let fresh_plan = build_install_plan(
        &paths,
        &fake_exe,
        false,
        false,
        false,
        false,
        "/usr/sbin/nologin",
    );
    assert_eq!(
        fresh_plan.copy_binary,
        Some((fake_exe.clone(), paths.binary_path.clone()))
    );
    assert_eq!(fresh_plan.files.len(), 6);
    assert!(
        fresh_plan
            .commands
            .iter()
            .any(|c| c.program == "groupadd" && c.args == ["--system", "lp"])
    );
    assert!(
        fresh_plan
            .commands
            .iter()
            .any(|c| c.program == "useradd" && c.args.contains(&"lp-agent".to_owned()))
    );
    assert!(!fresh_plan.commands.iter().any(|c| c.program == "usermod"));
    assert!(fresh_plan.commands.iter().any(|c| {
        c.program == "systemctl" && c.args == ["enable", "--now", LINUX_SERVICE_UNIT_NAME]
    }));

    let runner = RecordingRunner::default();
    execute_install_plan(&fresh_plan, &runner).unwrap();
    assert_eq!(fs::read(&paths.binary_path).unwrap(), b"fake-elf-v1");
    assert!(paths.service_unit.is_file());
    assert!(paths.uninstall_path_unit.is_file());
    assert!(paths.uninstall_service_unit.is_file());
    assert!(paths.udev_rules.is_file());
    assert!(paths.dbus_policy.is_file());
    assert!(paths.polkit_rules.is_file());
    assert_eq!(
        fs::read_to_string(&paths.polkit_rules).unwrap(),
        embedded_polkit_rules()
    );
    assert!(paths.state_dir.is_dir());

    // Simulate stored credentials, journal, and rotated logs inside state_dir.
    let store = StateStore::new(&paths.state_dir);
    store
        .save_credentials(&StoredCredentials {
            server_url: "http://192.168.1.10:18088/".into(),
            agent_id: "ag_test".into(),
            agent_token: "secret-tok".into(),
            ws_path: None,
            ca_cert_path: None,
            allow_insecure_lan: false,
        })
        .unwrap();
    fs::write(paths.state_dir.join("agent.log"), b"active log\n").unwrap();
    fs::write(paths.state_dir.join("agent.log.1"), b"archive 1\n").unwrap();
    fs::write(paths.state_dir.join("agent.log.2"), b"archive 2\n").unwrap();
    fs::write(
        paths
            .state_dir
            .join(crate::wifi::secrets::WIFI_SECRETS_FILE),
        b"{\"version\":1}\n",
    )
    .unwrap();
    fs::write(
        paths.state_dir.join(format!(
            ".{}.tmp-9999",
            crate::wifi::secrets::WIFI_SECRETS_FILE
        )),
        b"partial",
    )
    .unwrap();
    fs::write(
        paths
            .state_dir
            .join(crate::wifi::windows_ip::WIFI_NIC_RESTORE_FILE),
        b"{\"version\":1,\"entries\":{}}\n",
    )
    .unwrap();

    // 2. Idempotent reinstall on a host with bluetooth group: adds lp-agent to bluetooth group
    //    best-effort, skips groupadd/useradd, upgrades binary, uses `restart`.
    fs::write(&fake_exe, b"fake-elf-v2").unwrap();
    let upgrade_plan = build_install_plan(
        &paths,
        &fake_exe,
        true,
        true,
        true,
        true,
        "/usr/sbin/nologin",
    );
    assert!(!upgrade_plan.commands.iter().any(|c| c.program == "useradd"));
    assert!(upgrade_plan.commands.iter().any(|c| {
        c.program == "usermod" && c.args == ["-aG", "bluetooth", "lp-agent"] && c.ignore_failure
    }));
    assert!(
        upgrade_plan.commands.iter().any(|c| {
            c.program == "systemctl" && c.args == ["restart", LINUX_SERVICE_UNIT_NAME]
        })
    );
    execute_install_plan(&upgrade_plan, &runner).unwrap();
    assert_eq!(fs::read(&paths.binary_path).unwrap(), b"fake-elf-v2");
    // Existing credentials must survive upgrade untouched.
    assert_eq!(
        store.load_credentials().unwrap().unwrap().agent_id,
        "ag_test"
    );

    // 3. Reinstall when already running from installed binary skips self-copy.
    let self_plan = build_install_plan(
        &paths,
        &paths.binary_path,
        true,
        true,
        false,
        true,
        "/usr/sbin/nologin",
    );
    assert!(self_plan.copy_binary.is_none());

    // 4. Uninstall plan: disables path + service units, deletes all files (including dbus policy)
    //    and state dir, reloads udev + dbus + systemd.
    let uninstall_plan = build_uninstall_plan(&paths);
    assert_eq!(uninstall_plan.pre_remove_commands.len(), 2);
    assert_eq!(
        uninstall_plan.pre_remove_commands[0].args,
        ["disable", "--now", LINUX_UNINSTALL_PATH_NAME]
    );
    assert_eq!(
        uninstall_plan.pre_remove_commands[1].args,
        ["disable", "--now", LINUX_SERVICE_UNIT_NAME]
    );

    let uninst_runner = RecordingRunner::default();
    execute_uninstall_plan(&uninstall_plan, &uninst_runner).unwrap();
    assert!(!paths.binary_path.exists());
    assert!(!paths.service_unit.exists());
    assert!(!paths.uninstall_path_unit.exists());
    assert!(!paths.uninstall_service_unit.exists());
    assert!(!paths.udev_rules.exists());
    assert!(!paths.dbus_policy.exists());
    assert!(!paths.polkit_rules.exists());
    assert!(!paths.state_dir.exists());
    assert!(!paths.state_dir.join("agent.log").exists());
    assert!(!paths.state_dir.join("agent.log.1").exists());
    assert!(!paths.state_dir.join("agent.log.2").exists());

    let recorded = uninst_runner.commands.lock().unwrap();
    assert!(
        recorded
            .iter()
            .any(|c| c.program == "udevadm" && c.args == ["control", "--reload-rules"])
    );
    assert!(
        recorded
            .iter()
            .any(|c| c.program == "systemctl" && c.args == ["reload", "dbus"])
    );
    assert!(
        recorded
            .iter()
            .any(|c| c.program == "systemctl" && c.args == ["daemon-reload"])
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn windows_install_reinstall_and_uninstall_plans_have_expected_paths_acl_and_flags() {
    let paths = WindowsPaths {
        install_dir: PathBuf::from(r"C:\Program Files\lp-agent"),
        binary_path: PathBuf::from(r"C:\Program Files\lp-agent\lp-agent.exe"),
        state_dir: PathBuf::from(r"C:\ProgramData\lp-agent"),
        temp_dir: PathBuf::from(r"C:\Windows\Temp"),
    };
    let downloaded = PathBuf::from(r"C:\Temp\lp-agent-windows-x86_64.exe");

    let fresh = build_win_install_plan(&paths, &downloaded, false);
    assert!(!fresh.stop_existing_service);
    assert_eq!(
        fresh.copy_binary,
        Some((downloaded.clone(), paths.binary_path.clone()))
    );
    assert_eq!(fresh.service.name, SERVICE_NAME);
    assert!(
        !fresh.service.description.contains("USB bridge"),
        "Windows service description must not describe lp-agent as USB-only"
    );
    assert!(fresh.service.description.contains("USB"));
    assert!(fresh.service.description.contains("Bluetooth"));
    assert!(fresh.service.description.contains("Wi-Fi Direct"));
    assert_eq!(
        fresh.service.binary_command_line,
        format_service_command_line(&paths.binary_path, &paths.state_dir)
    );
    assert_eq!(
        fresh.service.binary_command_line,
        r#""C:\Program Files\lp-agent\lp-agent.exe" run --service --state-dir "C:\ProgramData\lp-agent""#
    );
    // State directory ACL must use exact full-replacement protected DACL restricted strictly to
    // SYSTEM and BUILTIN\Administrators (never incremental `icacls /grant:r`).
    assert!(fresh.state_dir_acl.protected_dacl);
    assert!(fresh.state_dir_acl.full_replacement);
    assert_eq!(
        fresh.state_dir_acl.allowed_sids,
        vec![SID_LOCAL_SYSTEM.to_owned(), SID_BUILTIN_ADMINS.to_owned()]
    );

    // Reinstall stops existing service first; running from installed binary skips self-copy.
    let upgrade = build_win_install_plan(&paths, &downloaded, true);
    assert!(upgrade.stop_existing_service);
    let self_upgrade = build_win_install_plan(&paths, &paths.binary_path, true);
    assert!(self_upgrade.copy_binary.is_none());

    // CLI uninstall stops & deletes service; in-service remote uninstall skips self-stop.
    let cli_uninst = build_win_uninstall_plan(&paths, false);
    assert!(cli_uninst.stop_service);
    assert!(cli_uninst.delete_service);
    assert_eq!(cli_uninst.deferred_delete_temp_dir, paths.temp_dir);

    let remote_uninst = build_win_uninstall_plan(&paths, true);
    assert!(!remote_uninst.stop_service);
    assert!(remote_uninst.delete_service);
}

#[test]
fn clear_local_state_files_removes_credentials_and_journal() {
    let dir = std::env::temp_dir().join(format!("lp-agent-clear-{}", uuid::Uuid::new_v4()));
    let store = StateStore::new(&dir);
    store
        .save_credentials(&StoredCredentials {
            server_url: "http://127.0.0.1:18088/".into(),
            agent_id: "ag_clear".into(),
            agent_token: "secret".into(),
            ws_path: None,
            ca_cert_path: None,
            allow_insecure_lan: false,
        })
        .unwrap();
    let journal = store.open_journal().unwrap();
    journal
        .mark_writing_started("j1", lp_agent_proto::TransportKind::Usb, "dev-1", 1)
        .unwrap();
    fs::write(dir.join("agent.log"), b"log line\n").unwrap();
    fs::write(dir.join("agent.log.1"), b"old log 1\n").unwrap();
    fs::write(dir.join("agent.log.2"), b"old log 2\n").unwrap();
    assert!(store.credentials_path().exists());
    assert!(store.journal_path().exists());
    assert!(dir.join("agent.log").exists());
    assert!(dir.join("agent.log.1").exists());
    assert!(dir.join("agent.log.2").exists());

    clear_local_state_files(&dir);
    assert!(!store.credentials_path().exists());
    assert!(!store.journal_path().exists());
    assert!(!dir.join("agent.log").exists());
    assert!(!dir.join("agent.log.1").exists());
    assert!(!dir.join("agent.log.2").exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn clear_local_state_files_removes_wifi_files_and_temps_so_state_dir_can_be_removed() {
    use crate::wifi::{
        secrets::WIFI_SECRETS_FILE,
        windows_ip::{WIFI_NIC_RESTORE_CORRUPT_INFIX, WIFI_NIC_RESTORE_FILE},
    };

    let dir = std::env::temp_dir().join(format!("lp-agent-clear-wifi-{}", uuid::Uuid::new_v4()));
    let store = StateStore::new(&dir);
    store
        .save_credentials(&StoredCredentials {
            server_url: "http://127.0.0.1:18088/".into(),
            agent_id: "ag_clear_wifi".into(),
            agent_token: "synthetic-token".into(),
            ws_path: None,
            ca_cert_path: None,
            allow_insecure_lan: false,
        })
        .unwrap();
    let journal = store.open_journal().unwrap();
    journal
        .mark_writing_started("j1", lp_agent_proto::TransportKind::Usb, "dev-1", 1)
        .unwrap();

    let creds_name = store
        .credentials_path()
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    let journal_name = store
        .journal_path()
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();

    let extra_files = [
        dir.join("agent.log"),
        dir.join("agent.log.1"),
        dir.join(format!(".{creds_name}.tmp-1111")),
        dir.join(format!(".{journal_name}.tmp-2222")),
        dir.join(WIFI_SECRETS_FILE),
        dir.join(format!(".{WIFI_SECRETS_FILE}.tmp-3333")),
        dir.join(format!(
            "{WIFI_SECRETS_FILE}{WIFI_NIC_RESTORE_CORRUPT_INFIX}1700000001"
        )),
        dir.join(WIFI_NIC_RESTORE_FILE),
        dir.join(format!(".{WIFI_NIC_RESTORE_FILE}.tmp-4444")),
        dir.join(format!(
            "{WIFI_NIC_RESTORE_FILE}{WIFI_NIC_RESTORE_CORRUPT_INFIX}1700000002"
        )),
        dir.join(UNINSTALL_TRIGGER_FILE),
    ];
    for path in &extra_files {
        fs::write(path, b"synthetic-state-fixture").unwrap();
        assert!(path.exists(), "fixture missing: {}", path.display());
    }

    clear_local_state_files(&dir);

    assert!(!store.credentials_path().exists());
    assert!(!store.journal_path().exists());
    for path in &extra_files {
        assert!(
            !path.exists(),
            "expected uninstall cleanup to remove {}",
            path.display()
        );
    }
    fs::remove_dir(&dir).expect("empty state_dir must be removable after local state cleanup");
    assert!(!dir.exists());
}

struct MockUninstallWifiBackend {
    state_dir: PathBuf,
    fail_with: Option<WifiError>,
    observed_files_present_on_recover: Mutex<Vec<(bool, bool)>>,
}

impl WifiDirectBackend for MockUninstallWifiBackend {
    fn is_supported(&self) -> bool {
        true
    }

    fn inspect_host<'a>(
        &'a self,
        _uplink_hint: crate::wifi::UplinkHint,
    ) -> crate::wifi::WifiFuture<'a, WifiResult<crate::wifi::WifiHostSnapshot>> {
        Box::pin(async {
            Ok(crate::wifi::WifiHostSnapshot {
                primary_uplink: crate::wifi::PrimaryUplinkKind::Wired,
                interfaces: Vec::new(),
            })
        })
    }

    fn scan<'a>(
        &'a self,
        _nic_id: &'a str,
        _timeout: Duration,
        _permit: &'a crate::wifi::permit::WifiPermitLease,
        _cap: crate::wifi::pool::PoolWriteCap,
    ) -> crate::wifi::WifiFuture<'a, WifiResult<Vec<lp_agent_proto::ScannedWifiAp>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn connect<'a>(
        &'a self,
        _req: crate::wifi::WifiConnectRequest<'a>,
        _permit: &'a crate::wifi::permit::WifiPermitLease,
        _cap: crate::wifi::pool::PoolWriteCap,
    ) -> crate::wifi::WifiFuture<'a, WifiResult<crate::wifi::WifiLease>> {
        Box::pin(async { Err(WifiError::NotSupported) })
    }

    fn disconnect<'a>(
        &'a self,
        _nic_id: &'a str,
        _permit: &'a crate::wifi::permit::WifiCleanupPermit,
        _cap: crate::wifi::pool::PoolWriteCap,
    ) -> crate::wifi::WifiFuture<'a, WifiResult<crate::wifi::WifiDisconnectOutcome>> {
        Box::pin(async { Ok(crate::wifi::WifiDisconnectOutcome::Cleaned) })
    }

    fn query_status<'a>(
        &'a self,
        _nic_id: &'a str,
    ) -> crate::wifi::WifiFuture<'a, WifiResult<crate::wifi::WifiInterfaceStatus>> {
        Box::pin(async { Err(WifiError::NotSupported) })
    }

    fn recover_leftover_state<'a>(
        &'a self,
        permit: &'a crate::wifi::permit::WifiRecoveryPermit,
        _cap: crate::wifi::pool::PoolWriteCap,
    ) -> crate::wifi::WifiFuture<'a, WifiResult<()>> {
        let permit_res = permit.check();
        let secrets_present = self.state_dir.join(WIFI_SECRETS_FILE).exists();
        let restore_present = self.state_dir.join(WIFI_NIC_RESTORE_FILE).exists();
        self.observed_files_present_on_recover
            .lock()
            .unwrap()
            .push((secrets_present, restore_present));
        let outcome = match (permit_res, &self.fail_with) {
            (Err(err), _) => Err(err),
            (Ok(()), Some(err)) => Err(err.clone()),
            (Ok(()), None) => Ok(()),
        };
        Box::pin(async move { outcome })
    }
}

#[tokio::test]
async fn uninstall_recovers_wifi_before_deleting_files_and_preserves_restore_on_fail_closed() {
    // 1. Recovery succeeds: recover_leftover_state runs BEFORE files are deleted, all managed
    //    files (including Wi-Fi secrets, restore snapshot, and temp files) are deleted one by one,
    //    and fs::remove_dir succeeds.
    let ok_dir = std::env::temp_dir().join(format!("lp-agent-uninst-ok-{}", uuid::Uuid::new_v4()));
    let ok_store = StateStore::new(&ok_dir);
    ok_store
        .save_credentials(&StoredCredentials {
            server_url: "http://127.0.0.1:18088/".into(),
            agent_id: "ag_uninst_ok".into(),
            agent_token: "synthetic-token".into(),
            ws_path: None,
            ca_cert_path: None,
            allow_insecure_lan: false,
        })
        .unwrap();
    fs::write(ok_dir.join(WIFI_SECRETS_FILE), b"{\"version\":1}").unwrap();
    fs::write(
        ok_dir.join(format!(".{WIFI_SECRETS_FILE}.tmp-a1")),
        b"partial",
    )
    .unwrap();
    fs::write(ok_dir.join(WIFI_NIC_RESTORE_FILE), b"{\"version\":1}").unwrap();
    fs::write(
        ok_dir.join(format!(".{WIFI_NIC_RESTORE_FILE}.tmp-b2")),
        b"partial",
    )
    .unwrap();
    fs::write(ok_dir.join("agent.log"), b"log\n").unwrap();

    let ok_backend = std::sync::Arc::new(MockUninstallWifiBackend {
        state_dir: ok_dir.clone(),
        fail_with: None,
        observed_files_present_on_recover: Mutex::new(Vec::new()),
    });
    recover_wifi_and_clear_local_state_with(&ok_dir, std::sync::Arc::clone(&ok_backend) as _)
        .unwrap();
    assert_eq!(
        *ok_backend.observed_files_present_on_recover.lock().unwrap(),
        vec![(true, true)],
        "Wi-Fi recovery must execute before deleting restore/secret files"
    );
    assert!(!ok_store.credentials_path().exists());
    assert!(!ok_dir.join(WIFI_SECRETS_FILE).exists());
    assert!(!ok_dir.join(WIFI_NIC_RESTORE_FILE).exists());
    fs::remove_dir(&ok_dir).expect("empty state_dir must be removable after successful recovery");

    // 2. Recovery fails closed (W-01): Wi-Fi secrets, credentials, logs, and temp files are still
    //    deleted, while WIFI_NIC_RESTORE_FILE is preserved and Linux uninstall plan keeps it
    //    intact instead of recursively wiping state_dir.
    let root = std::env::temp_dir().join(format!("lp-agent-uninst-fc-{}", uuid::Uuid::new_v4()));
    let paths = LinuxPaths::under_root(&root, Path::new("/var/lib/lp-agent"));
    fs::create_dir_all(&paths.state_dir).unwrap();
    let fc_store = StateStore::new(&paths.state_dir);
    fc_store
        .save_credentials(&StoredCredentials {
            server_url: "http://127.0.0.1:18088/".into(),
            agent_id: "ag_uninst_fc".into(),
            agent_token: "synthetic-token".into(),
            ws_path: None,
            ca_cert_path: None,
            allow_insecure_lan: false,
        })
        .unwrap();
    let secrets_path = paths.state_dir.join(WIFI_SECRETS_FILE);
    let secrets_tmp = paths.state_dir.join(format!(".{WIFI_SECRETS_FILE}.tmp-c3"));
    let restore_path = paths.state_dir.join(WIFI_NIC_RESTORE_FILE);
    let restore_tmp = paths
        .state_dir
        .join(format!(".{WIFI_NIC_RESTORE_FILE}.tmp-d4"));
    fs::write(&secrets_path, b"{\"version\":1}").unwrap();
    fs::write(&secrets_tmp, b"partial").unwrap();
    fs::write(&restore_path, b"{\"version\":1,\"entries\":{\"nic\":{}}}").unwrap();
    fs::write(&restore_tmp, b"partial").unwrap();

    let fc_backend = std::sync::Arc::new(MockUninstallWifiBackend {
        state_dir: paths.state_dir.clone(),
        fail_with: Some(WifiError::Io("主上行保护快照失败".into())),
        observed_files_present_on_recover: Mutex::new(Vec::new()),
    });
    let plan = build_uninstall_plan(&paths);
    let runner = RecordingRunner::default();
    crate::service::linux::execute_uninstall_plan_with_cleanup(&plan, &runner, |dir| {
        recover_wifi_and_clear_local_state_with(dir, std::sync::Arc::clone(&fc_backend) as _)
            .is_err()
    })
    .unwrap();

    assert_eq!(
        *fc_backend.observed_files_present_on_recover.lock().unwrap(),
        vec![(true, true)]
    );
    assert!(!fc_store.credentials_path().exists());
    assert!(!secrets_path.exists(), "Wi-Fi secrets must never remain");
    assert!(!secrets_tmp.exists(), "half-written secrets temp must go");
    assert!(!restore_tmp.exists(), "half-written restore temp must go");
    assert!(
        restore_path.exists(),
        "WIFI_NIC_RESTORE_FILE must be preserved when W-01 fails closed"
    );
    assert!(
        runner
            .commands
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.program == "systemctl" && c.args == ["daemon-reload"])
    );
    let _ = fs::remove_dir_all(&root);
}
