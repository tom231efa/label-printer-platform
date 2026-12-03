//! Interactive and scripted CLI setup wizard (`lp-agent setup`).
//!
//! Guides the operator through:
//! 1. Pairing with the platform (or reusing existing credentials on re-run)
//! 2. Checking available transports (with G3 wired+Wi-Fi gate for Wi-Fi Direct)
//! 3. Discovering printers and listing recognized models before unrecognized ones
//! 4. Selecting printers to report (multi-select, `all`, single-device Enter default, or CLI flags)
//!    and collecting Wi-Fi Direct passphrases without echo (stored locally only)
//! 5. Persisting `{state_dir}/selected_devices.json`, installing/starting the background service,
//!    and printing a one-line summary.

#[path = "setup_format.rs"]
mod format;
#[path = "setup_prompt.rs"]
mod prompt;
#[path = "setup_wifi_add.rs"]
mod wifi_add;

pub(crate) use prompt::ExplicitCancellationBatch;
#[cfg(test)]
pub(crate) use prompt::parse_selection_input;
pub use wifi_add::WIFI_PASSWORD_ENV;

use self::{
    format::print_device_list,
    prompt::{
        SelectionOutcome, choose_devices, collect_offline_selected_entries,
        collect_staged_wifi_credentials, derive_uplink_hint_for_server,
        partition_discovered_devices, prompt_required_line, prompt_required_secret,
        wifi_unavailable_notice,
    },
    wifi_add::{can_add_wifi_by_ssid, prompt_add_wifi_by_ssid, scripted_add_wifi_by_ssid},
};
use crate::{
    agent_error, agent_info, agent_warn,
    ble::BleBackend,
    bt::BtClassicBackend,
    catalog::CatalogStore,
    cli::{
        setup_io::SetupIo,
        setup_service::{
            SetupServiceController, handle_stale_pause_before_setup,
            pause_running_service_if_needed,
        },
    },
    client::{enroll_agent, transport::normalize_server_url_async},
    logging::{self, FileSinkGuard},
    runtime_status,
    selection::{SelectedDevicesStore, canonical_selection_key},
    service::{resolve_pair_code, should_skip_enroll},
    session::{DeviceManager, SessionConfig},
    state::{StateStore, StoredCredentials, WriteJournal},
    usb::UsbBackend,
    wifi::{UplinkHint, WifiDirectBackend, secrets::StagedWifiSecretUpdate},
};
use anyhow::{Result, bail};
use lp_agent_proto::{
    ReportedDevice, SecretPassphrase, TransportKind, WifiDirectHostStatus, WifiScanRequest,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

/// Options for `lp-agent setup`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SetupOptions {
    pub server: Option<String>,
    pub code: Option<String>,
    pub state_dir: PathBuf,
    pub ca_cert: Option<PathBuf>,
    pub allow_insecure_lan: bool,
    pub select_all: bool,
    pub select: Vec<String>,
    pub deselect: Vec<String>,
    pub replace_selection: bool,
    pub add_wifi_ssid: Option<String>,
    pub add_wifi_model: Option<String>,
    pub stop_service: bool,
    pub no_service: bool,
}

/// Hardware/transport backends injected into [`run_setup_with`].
pub struct SetupContext {
    pub usb: Arc<dyn UsbBackend>,
    pub bt: Arc<dyn BtClassicBackend>,
    pub ble: Arc<dyn BleBackend>,
    pub wifi: Arc<dyn WifiDirectBackend>,
    /// Optional explicit uplink hint (used by deterministic tests / mock fixtures).
    pub wifi_uplink_hint: Option<UplinkHint>,
}

/// Runs the setup wizard using injectable I/O, service controller, and transport backends.
pub async fn run_setup_with(
    opts: SetupOptions,
    ctx: SetupContext,
    io: &mut dyn SetupIo,
    svc: &dyn SetupServiceController,
) -> Result<()> {
    if !opts.no_service {
        svc.ensure_privileged()?;
    }

    // Acquire an exclusive non-blocking process lock for the ENTIRE setup run BEFORE touching
    // logging, stale recovery markers, service state, or hardware discovery.
    let Some(setup_lock) = runtime_status::SetupProcessLock::try_acquire(&opts.state_dir)? else {
        bail!("已有配置引导运行中");
    };

    let _log_guard = FileSinkGuard::new(logging::init_global_file_logger(&opts.state_dir, false));
    agent_info!(
        "setup",
        "开始运行代理配置引导 version={} state_dir={} no_service={} is_tty={}",
        env!("CARGO_PKG_VERSION"),
        opts.state_dir.display(),
        opts.no_service,
        io.is_tty()
    );

    // Resolve the actual background service state directory (which may differ from `opts.state_dir`
    // under `--no-service` or a custom `--state-dir` install) so draining/pause markers and
    // active-print checks always coordinate with the real running service.
    let service_dir = svc
        .service_state_dir()
        .unwrap_or_else(|| opts.state_dir.clone());

    // Step 0: Recover or adopt any stale `.setup-paused-service` marker left behind by a crashed
    // setup run (including under `--no-service`).
    let adopted_guard = handle_stale_pause_before_setup(
        &service_dir,
        &opts.state_dir,
        opts.stop_service,
        svc,
        &setup_lock,
    )?;

    // Step 1: Pair with platform or reuse existing credentials.
    let creds = match ensure_enrolled(&opts, io).await {
        Ok(creds) => creds,
        Err(err) => {
            if let Some(mut guard) = adopted_guard
                && let Err(restore_err) = guard.restore_now()
            {
                agent_error!(
                    "setup",
                    "配对失败且恢复原服务失败 body={err} restore={restore_err}"
                );
                bail!("配置中断，恢复后台服务失败");
            }
            return Err(err);
        }
    };

    // Step 2: Check running service (INCLUDING under `--no-service`); require explicit
    // confirmation (or `--stop-service` in non-interactive mode), positively verify that active
    // prints in the ACTUAL service state directory have drained to 0, and pause the service.
    let mut pause_guard = if let Some(guard) = adopted_guard {
        guard
    } else {
        match pause_running_service_if_needed(
            &opts.state_dir,
            &service_dir,
            opts.stop_service,
            io,
            svc,
            &setup_lock,
        )
        .await?
        {
            Some(guard) => guard,
            None => return Ok(()),
        }
    };
    if pause_guard.was_running() {
        io.write_line("已暂停后台服务，正在搜索设备");
    } else {
        io.write_line("正在搜索设备...");
    }

    let (selected_count, wifi_cleanup) =
        match run_setup_discovery_and_commit(&opts, ctx, &creds, io).await {
            Ok(res) => res,
            Err(body_err) => {
                if let Err(restore_err) = pause_guard.restore_now() {
                    agent_error!(
                        "setup",
                        "配置引导失败且恢复原服务失败 body={body_err} restore={restore_err}"
                    );
                    let combined = format!("{body_err}；{restore_err}");
                    if combined.chars().count() <= 20 {
                        bail!("{combined}");
                    }
                    bail!("配置中断，恢复后台服务失败");
                }
                return Err(body_err);
            }
        };

    if opts.no_service {
        if pause_guard.was_running() {
            pause_guard.restore_now()?;
        }
        let summary = format_setup_completion_summary(selected_count, true);
        io.write_line(&summary);
        report_setup_wifi_cleanup(io, &wifi_cleanup, selected_count, true);
        return Ok(());
    }

    if let Err(err) = svc.install_and_start(&opts.state_dir) {
        agent_error!("setup", "安装或启动后台服务失败 reason={err}");
        if pause_guard.was_running()
            && let Err(restore_err) = pause_guard.restore_now()
        {
            agent_error!(
                "setup",
                "安装启动失败且恢复原服务失败 restore={restore_err}"
            );
            bail!("启动失败，恢复后台服务失败");
        }
        bail!("启动后台服务失败，请查看日志");
    }
    pause_guard.disarm_after_start();

    let summary = format_setup_completion_summary(selected_count, false);
    io.write_line(&summary);
    report_setup_wifi_cleanup(io, &wifi_cleanup, selected_count, false);
    Ok(())
}

fn report_setup_wifi_cleanup(
    io: &mut dyn SetupIo,
    status: &crate::wifi::WifiCleanupStatus,
    selected_count: usize,
    no_service: bool,
) {
    let service = if no_service { "none" } else { "started" };
    match status {
        crate::wifi::WifiCleanupStatus::Cleaned => {
            agent_info!(
                "setup",
                "配置引导完成 selected={selected_count} service={service} wifi_cleanup=cleaned"
            );
        }
        crate::wifi::WifiCleanupStatus::PendingCleanup { reason } => {
            io.write_line("无线连接未还原，稍后自动重试");
            agent_warn!(
                "setup",
                "配置引导已保存但无线直连清理保留待清理 selected={selected_count} service={service} wifi_cleanup=pending_cleanup reason={reason}"
            );
        }
        crate::wifi::WifiCleanupStatus::Failed { reason } => {
            io.write_line("无线连接还原失败，请查看日志");
            agent_warn!(
                "setup",
                "配置引导已保存但无线直连清理失败 selected={selected_count} service={service} wifi_cleanup=failed reason={reason}"
            );
        }
    }
}

pub(crate) fn format_setup_completion_summary(selected_count: usize, no_service: bool) -> String {
    match (no_service, selected_count > 0) {
        (true, true) => format!("配置完成，已选 {selected_count} 台设备"),
        (true, false) => "配置完成，未选设备".into(),
        (false, true) => format!("配置完成，已选 {selected_count} 台，服务已启动"),
        (false, false) => "配置完成，未选设备，服务已启动".into(),
    }
}

async fn run_setup_discovery_and_commit(
    opts: &SetupOptions,
    ctx: SetupContext,
    creds: &StoredCredentials,
    io: &mut dyn SetupIo,
) -> Result<(usize, crate::wifi::WifiCleanupStatus)> {
    // Build unfiltered local DeviceManager for discovery and Wi-Fi Direct credential checks.
    // Fail closed if an existing wifi_secrets.json or state directory fails security verification.
    let mgr = DeviceManager::new(
        ctx.usb,
        CatalogStore::embedded(),
        Arc::new(WriteJournal::in_memory()),
        SessionConfig::default(),
    )
    .with_bluetooth(ctx.bt)
    .with_ble(ctx.ble)
    .with_wifi_state_dir_checked(ctx.wifi, &opts.state_dir)
    .map_err(|err| {
        agent_error!("setup", "无线直连凭据库安全校验失败 reason={err}");
        anyhow::anyhow!("凭据文件权限不安全，请查看日志")
    })?;
    mgr.set_wifi_feature_active(true);
    let hint = ctx
        .wifi_uplink_hint
        .unwrap_or_else(|| derive_uplink_hint_for_server(&creds.server_url));
    mgr.set_wifi_uplink_hint(hint);

    // Run the exact same independent periodic uplink monitor as the background service for the
    // entire setup session (startup recovery, discovery, interactive/scripted add-by-SSID, commit,
    // and final Wi-Fi teardown), strictly inside `SetupProcessLock`.
    let uplink_monitor =
        mgr.spawn_wifi_uplink_monitor(crate::wifi::permit::DEFAULT_UPLINK_CHECK_INTERVAL);

    let res: Result<usize> = async {
        mgr.recover_wifi_on_startup().await;

        // Step 2 & 3: Check transports (including G3 Wi-Fi Direct gate) and discover printers.
        let (prev_store, corrupt_sel) = SelectedDevicesStore::open_for_setup(&opts.state_dir)
            .map_err(|err| {
                agent_error!("setup", "设备选择文件安全校验失败 reason={err}");
                anyhow::anyhow!("选择文件权限异常")
            })?;
        if corrupt_sel {
            io.write_line("选择文件损坏，请重选");
        }
        let (mut discovered, wifi_host_status) = check_transports_and_discover(&mgr, io).await;
        let can_add_wifi = can_add_wifi_by_ssid(wifi_host_status);
        let mut pre_staged_wifi: HashMap<String, StagedWifiSecretUpdate> = HashMap::new();
        let mut extra_selected_keys: Vec<String> = Vec::new();

        if let Some(ref ssid) = opts.add_wifi_ssid {
            let verified = scripted_add_wifi_by_ssid(
                &mgr,
                wifi_host_status,
                ssid,
                opts.add_wifi_model.as_deref(),
            )
            .await?;
            let canon =
                canonical_selection_key(TransportKind::WifiDirect, &verified.reported.device_key);
            upsert_discovered_device(&mut discovered, verified.reported.clone());
            pre_staged_wifi.insert(canon, verified.staged_update);
            extra_selected_keys.push(verified.reported.device_key);
        }

        let selection_outcome = loop {
            let (recognized, unrecognized) = partition_discovered_devices(discovered.clone());
            let ordered: Vec<ReportedDevice> = recognized
                .iter()
                .chain(unrecognized.iter())
                .cloned()
                .collect();
            let offline_selected = collect_offline_selected_entries(&ordered, &prev_store);

            if !ordered.is_empty() || !offline_selected.is_empty() {
                print_device_list(
                    &recognized,
                    &unrecognized,
                    &offline_selected,
                    &prev_store,
                    io,
                );
            }

            // Step 4: Choose devices (or enter `n` to add a Wi-Fi Direct printer by SSID).
            match choose_devices(
                opts,
                &ordered,
                &offline_selected,
                &prev_store,
                &extra_selected_keys,
                can_add_wifi,
                io,
            )? {
                SelectionOutcome::RequestAddWifiBySsid => {
                    if let Some(verified) = prompt_add_wifi_by_ssid(&mgr, io).await? {
                        let canon = canonical_selection_key(
                            TransportKind::WifiDirect,
                            &verified.reported.device_key,
                        );
                        upsert_discovered_device(&mut discovered, verified.reported.clone());
                        pre_staged_wifi.insert(canon, verified.staged_update);
                        if !extra_selected_keys.iter().any(|k| {
                            canonical_selection_key(TransportKind::WifiDirect, k)
                                == canonical_selection_key(
                                    TransportKind::WifiDirect,
                                    &verified.reported.device_key,
                                )
                        }) {
                            extra_selected_keys.push(verified.reported.device_key);
                        }
                    }
                }
                outcome => break outcome,
            }
        };

        let pre_staged_keys: HashSet<String> = pre_staged_wifi.keys().cloned().collect();
        let mut staged_wifi = match selection_outcome {
            SelectionOutcome::Update {
                ref online_chosen, ..
            } => {
                let interactive_pw = io.is_tty()
                    && !opts.select_all
                    && opts.select.is_empty()
                    && opts.deselect.is_empty()
                    && opts.add_wifi_ssid.is_none();
                collect_staged_wifi_credentials(
                    online_chosen,
                    interactive_pw,
                    &pre_staged_keys,
                    io,
                )?
            }
            SelectionOutcome::KeepExisting | SelectionOutcome::RequestAddWifiBySsid => Vec::new(),
        };
        if let SelectionOutcome::Update { ref entries, .. } = selection_outcome {
            let final_wifi_keys: HashSet<String> = entries
                .iter()
                .filter(|e| e.transport == TransportKind::WifiDirect)
                .map(|e| canonical_selection_key(TransportKind::WifiDirect, &e.device_key))
                .collect();
            for (canon, update) in pre_staged_wifi {
                if final_wifi_keys.contains(&canon) {
                    staged_wifi.push(update);
                }
            }
        }

        // Step 5: Harden state directory and atomically commit staged Wi-Fi secrets + selection (with
        // rollback on partial failure), ensuring any temporary Wi-Fi verification links are torn down.
        commit_staged_setup_changes(
            &opts.state_dir,
            &mgr,
            selection_outcome,
            &staged_wifi,
            &prev_store,
        )
    }
    .await;

    let wifi_cleanup = mgr.shutdown_wifi().await;
    if let Some(monitor) = uplink_monitor {
        monitor.stop().await;
    }
    res.map(|count| (count, wifi_cleanup))
}

fn upsert_discovered_device(discovered: &mut Vec<ReportedDevice>, dev: ReportedDevice) {
    let target = (
        dev.transport,
        canonical_selection_key(dev.transport, &dev.device_key),
    );
    if let Some(existing) = discovered.iter_mut().find(|d| {
        (
            d.transport,
            canonical_selection_key(d.transport, &d.device_key),
        ) == target
    }) {
        *existing = dev;
    } else {
        discovered.push(dev);
    }
}

fn commit_staged_setup_changes(
    state_dir: &Path,
    mgr: &DeviceManager,
    selection_outcome: SelectionOutcome,
    staged_wifi: &[StagedWifiSecretUpdate],
    prev_store: &SelectedDevicesStore,
) -> Result<usize> {
    let (entries, explicit_cancellations) = match selection_outcome {
        SelectionOutcome::Update {
            entries,
            explicit_cancellations,
            ..
        } => (Some(entries), explicit_cancellations),
        SelectionOutcome::KeepExisting | SelectionOutcome::RequestAddWifiBySsid => {
            (None, ExplicitCancellationBatch::empty())
        }
    };

    if entries.is_none() && staged_wifi.is_empty() {
        return Ok(prev_store.entries().len());
    }

    crate::state_commit::commit_setup_state(
        state_dir,
        prev_store,
        entries,
        explicit_cancellations,
        mgr.wifi_pool().secrets(),
        staged_wifi,
    )
    .map_err(|err| {
        agent_error!("setup", "原子提交配置状态失败 reason={err}");
        let msg = err.to_string();
        if msg.contains("权限") || msg.contains("符号链接") || msg.contains("访问控制") {
            anyhow::anyhow!("文件权限不安全，请查日志")
        } else if msg.contains("已被其他进程") {
            anyhow::anyhow!("配置已被其他进程更新")
        } else {
            anyhow::anyhow!("保存配置失败，请查日志")
        }
    })
}

async fn ensure_enrolled(opts: &SetupOptions, io: &mut dyn SetupIo) -> Result<StoredCredentials> {
    let store = StateStore::new(&opts.state_dir);
    let existing = match store.load_credentials() {
        Ok(creds) => creds,
        Err(err) => {
            agent_error!("setup", "读取已有平台凭据失败 reason={err}");
            bail!("凭据文件权限不安全，请查看日志");
        }
    };

    if let Some(ref creds) = existing {
        match opts
            .server
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            None => {
                agent_info!(
                    "setup",
                    "检测到已有凭据，跳过配对 agent_id={} server={}",
                    creds.agent_id,
                    creds.server_url
                );
                io.write_line("已连接平台，调整上报设备");
                return Ok(creds.clone());
            }
            Some(cli_server) => {
                let normalized = normalize_server_url_async(cli_server, opts.allow_insecure_lan)
                    .await
                    .map_err(|err| {
                        agent_error!("setup", "平台地址校验失败 reason={err}");
                        err
                    })?;
                if should_skip_enroll(Some(creds), &normalized) {
                    agent_info!(
                        "setup",
                        "沿用已有登记 agent_id={} server={normalized}",
                        creds.agent_id
                    );
                    io.write_line("已连接平台，调整上报设备");
                    return Ok(creds.clone());
                }
            }
        }
    }

    let server_raw = match opts
        .server
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(s) => s.to_owned(),
        None if io.is_tty() => prompt_required_line(io, "平台地址：")?,
        None => bail!("请指定平台地址"),
    };
    let normalized = normalize_server_url_async(&server_raw, opts.allow_insecure_lan)
        .await
        .map_err(|err| {
            agent_error!("setup", "平台地址校验失败 reason={err}");
            err
        })?;

    if let Some(ref creds) = existing
        && should_skip_enroll(Some(creds), &normalized)
    {
        agent_info!("setup", "沿用已有登记 agent_id={}", creds.agent_id);
        io.write_line("已连接平台，调整上报设备");
        return Ok(creds.clone());
    }

    let code = match resolve_pair_code(opts.code.as_deref()) {
        Some(c) => c,
        None if io.is_tty() => prompt_required_secret(io, "配对码：")?,
        None => bail!("请指定配对码"),
    };
    let code = SecretPassphrase::new(code);

    let creds = enroll_agent(
        normalized.as_str(),
        code.as_str(),
        opts.ca_cert.as_deref(),
        opts.allow_insecure_lan,
        &store,
    )
    .await
    .map_err(|err| {
        agent_error!("setup", "配对登记失败 server={normalized} reason={err}");
        anyhow::anyhow!("配对失败，请核对地址与配对码")
    })?;
    drop(code);

    io.write_line("配对成功");
    Ok(creds)
}

async fn check_transports_and_discover(
    mgr: &DeviceManager,
    io: &mut dyn SetupIo,
) -> (Vec<ReportedDevice>, Option<WifiDirectHostStatus>) {
    let mut available: Vec<&'static str> = Vec::new();
    let mut unavailable: Vec<&'static str> = Vec::new();
    let mut discovered: Vec<ReportedDevice> = Vec::new();

    match mgr.list_devices().await {
        Ok(devs) => {
            available.push("USB");
            for dev in devs {
                discovered.push(dev.to_reported_device(true));
            }
        }
        Err(err) => {
            agent_warn!("setup", "USB 设备枚举失败 reason={err}");
            unavailable.push("USB");
        }
    }

    if mgr.has_bluetooth() {
        match mgr.bt_backend().enumerate_adapters().await {
            Ok(adapters) if adapters.iter().any(|a| a.powered) => {
                available.push("经典蓝牙");
                for bt_dev in mgr.list_bt_devices().await {
                    discovered.push(bt_dev.to_reported_device());
                }
            }
            Ok(_) => {
                agent_info!("setup", "未检测到已开启的经典蓝牙适配器");
                unavailable.push("经典蓝牙");
            }
            Err(err) => {
                agent_warn!("setup", "检查经典蓝牙适配器失败 reason={err}");
                unavailable.push("经典蓝牙");
            }
        }
    } else {
        unavailable.push("经典蓝牙");
    }

    if mgr.has_ble() {
        match mgr.ble_backend().has_enabled_adapter().await {
            Ok(true) => {
                available.push("低功耗蓝牙");
                for ble_dev in mgr.list_ble_devices().await {
                    discovered.push(ble_dev.to_reported_device());
                }
            }
            Ok(false) => {
                agent_info!("setup", "未检测到已开启的低功耗蓝牙适配器");
                unavailable.push("低功耗蓝牙");
            }
            Err(err) => {
                agent_warn!("setup", "检查低功耗蓝牙适配器失败 reason={err}");
                unavailable.push("低功耗蓝牙");
            }
        }
    } else {
        unavailable.push("低功耗蓝牙");
    }

    let mut wifi_note: Option<&'static str> = None;
    let mut wifi_host_status: Option<WifiDirectHostStatus> = None;
    if mgr.has_wifi_direct() {
        let status = match mgr.wifi_pool().assess_host().await {
            Ok(a) => Some(a.host_status),
            Err(err) => {
                agent_warn!("setup", "评估无线直连状态失败 reason={err}");
                err.to_host_status()
            }
        };
        wifi_host_status = status;
        match status {
            Some(WifiDirectHostStatus::Ready) => {
                available.push("无线直连");
                let scan = mgr
                    .wifi_scan(&WifiScanRequest {
                        include_unrecognized: false,
                    })
                    .await;
                if scan.ok {
                    discovered.extend(scan.devices);
                } else {
                    agent_warn!(
                        "setup",
                        "引导期无线直连扫描失败 code={:?} msg={:?}",
                        scan.error_code,
                        scan.error_message
                    );
                    if let Some(s) = scan.host_status {
                        wifi_host_status = Some(s);
                    }
                    if let Some(note) = scan.host_status.and_then(wifi_unavailable_notice) {
                        wifi_note = Some(note);
                    }
                }
            }
            Some(other) => {
                if let Some(note) = wifi_unavailable_notice(other) {
                    wifi_note = Some(note);
                } else {
                    unavailable.push("无线直连");
                }
            }
            None => {
                wifi_note = Some("无线直连：无法确认联网方式");
            }
        }
    } else {
        unavailable.push("无线直连");
    }

    if !available.is_empty() {
        io.write_line(&format!("可用接入：{}", available.join("、")));
    }
    if let Some(note) = wifi_note {
        io.write_line(note);
    }
    if !unavailable.is_empty() {
        io.write_line(&format!("不可用：{}", unavailable.join("、")));
    }

    (discovered, wifi_host_status)
}

#[cfg(test)]
#[path = "setup_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "setup_security_tests.rs"]
mod security_tests;

#[cfg(test)]
#[path = "setup_b9_tests.rs"]
mod b9_tests;

#[cfg(test)]
#[path = "setup_b8_tests.rs"]
mod b8_tests;

#[cfg(test)]
#[path = "setup_b10_tests.rs"]
mod b10_tests;

#[cfg(test)]
#[path = "setup_wifi_permit_tests.rs"]
mod wifi_permit_tests;

#[cfg(test)]
#[path = "setup_r3b_recheck_tests.rs"]
mod r3b_recheck_tests;

#[cfg(test)]
#[path = "setup_r3_tests.rs"]
mod r3_tests;

#[cfg(test)]
#[path = "setup_r3_state_machine_tests.rs"]
mod r3_state_machine_tests;
