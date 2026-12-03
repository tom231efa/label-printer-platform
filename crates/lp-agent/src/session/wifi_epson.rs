//! Epson LabelWorks (`epson_labelworks`) Wi-Fi Direct (Simple AP) executor:
//! UDP 9100 TPRT probe and NIC-bound TCP 9100 print job streaming.

#[path = "wifi_epson_ops.rs"]
mod ops;

pub(crate) use ops::{execute_epson_settings_wifi, execute_epson_tape_feed_wifi};

use crate::{
    channel::ChannelError,
    identify_wifi::refine_wifi_epson_by_model_str,
    session::{
        DeviceManager, SessionConfig, emit_progress, encode_b64,
        epson_common::{
            EpsonGroupCompletion, same_epson_media, validate_epson_groups, validate_epson_pre_start,
        },
        job_pre_start_err, job_uncertain, probe_err,
    },
    state::unix_now,
    wifi::{
        WifiLease,
        epson_tprt::{
            CMD_CLAIM_OWNERSHIP, CMD_CONFIRM_OWNERSHIP, CMD_RELEASE_OWNERSHIP, EPSON_TPRT_PORT,
            EpsonTprtClient, EpsonTprtError,
        },
        mdns::discover_printer_ip_via_mdns,
        net_socket::{
            connect_tcp_bound, is_loopback_test_lease, resolve_tcp_port, write_tcp_all_flushed,
        },
        permit::WifiPermitLease,
    },
};
use lp_agent_proto::{
    AgentCatalog, DeviceProbeResult, EpsonRawStatus, EpsonStatusLayoutKind, EpsonWifiDirectPlan,
    ErrorCode, JobDispatch, JobOutcome, JobPhase, JobProgress, JobResult,
    parse_epson_status_by_len,
};
use std::{net::Ipv4Addr, time::Duration};
use tokio::{sync::mpsc, time::Instant};

const MDNS_FALLBACK_TIMEOUT: Duration = Duration::from_secs(2);
const DEFAULT_WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// Resolves an Epson Simple AP printer IPv4 address from the Wi-Fi lease (falling back to
/// single-shot NIC-bound mDNS if DHCP server & gateway IPs are absent) and verifies TPRT CMD 5.
pub(super) async fn open_epson_tprt_for_lease(
    lease: &WifiLease,
    permit: &WifiPermitLease,
    fallback_ip: Option<Ipv4Addr>,
    udp_port: u16,
    udp_timeout: Duration,
) -> Result<(Ipv4Addr, EpsonTprtClient, String), EpsonTprtError> {
    permit
        .check()
        .map_err(|e| EpsonTprtError::Disconnected(e.to_string()))?;
    let mut candidates = lease.candidate_printer_ips(fallback_ip);
    let mut last_err = EpsonTprtError::Disconnected("未获取到打印机网络地址".into());

    for ip in &candidates {
        permit
            .check()
            .map_err(|e| EpsonTprtError::Disconnected(e.to_string()))?;
        match EpsonTprtClient::open_bound(lease, *ip, udp_port, udp_timeout, permit.clone()).await {
            Ok(client) => match client.name().await {
                Ok(model) => return Ok((*ip, client, model)),
                Err(err) => last_err = err,
            },
            Err(err) => last_err = err,
        }
    }

    permit
        .check()
        .map_err(|e| EpsonTprtError::Disconnected(e.to_string()))?;
    if !is_loopback_test_lease(lease)
        && let Some(mdns_ip) =
            discover_printer_ip_via_mdns(lease, MDNS_FALLBACK_TIMEOUT, permit).await
        && !candidates.contains(&mdns_ip)
    {
        candidates.push(mdns_ip);
        let client =
            EpsonTprtClient::open_bound(lease, mdns_ip, udp_port, udp_timeout, permit.clone())
                .await?;
        let model = client.name().await?;
        return Ok((mdns_ip, client, model));
    }

    Err(last_err)
}

pub(super) async fn read_epson_tprt_status(
    client: &EpsonTprtClient,
    status_length: u8,
) -> Result<(Vec<u8>, EpsonRawStatus), (ErrorCode, String, bool)> {
    let raw = client
        .raw_status(status_length)
        .await
        .map_err(|e| (e.to_error_code(), e.to_string(), e.is_link_broken()))?;
    let parsed = parse_epson_status_by_len(status_length, &raw)
        .map_err(|e| (ErrorCode::DeviceIoError, e.to_string(), false))?;
    Ok((raw, parsed))
}

fn epson_model_matches(catalog: &AgentCatalog, reported: &str, expected: &str) -> bool {
    if reported.eq_ignore_ascii_case(expected) {
        return true;
    }
    refine_wifi_epson_by_model_str(catalog, reported)
        .is_some_and(|m| m.model.eq_ignore_ascii_case(expected))
}

/// Executes a read-only Epson Simple AP probe over NIC-bound UDP 9100 TPRT (CMD 5 + CMD 1).
pub(crate) async fn probe_epson_wifi(
    lease: &WifiLease,
    permit: &WifiPermitLease,
    device_key: &str,
    catalog: &AgentCatalog,
    fallback_ip: Option<Ipv4Addr>,
    hint_status_length: Option<u8>,
    udp_timeout: Duration,
) -> DeviceProbeResult {
    let (_ip, client, reported_model) =
        match open_epson_tprt_for_lease(lease, permit, fallback_ip, EPSON_TPRT_PORT, udp_timeout)
            .await
        {
            Ok(v) => v,
            Err(err) => return probe_err(device_key, err.to_error_code(), err.to_string()),
        };

    let Some(matched) = refine_wifi_epson_by_model_str(catalog, &reported_model) else {
        return probe_err(
            device_key,
            ErrorCode::DeviceNotWhitelisted,
            format!("设备型号 {reported_model} 不在白名单内"),
        );
    };

    let status_length = matched
        .wifi_direct
        .as_ref()
        .and_then(|wd| wd.status_length)
        .or(hint_status_length)
        .or_else(|| matched.usb.as_ref().and_then(|u| u.status_length))
        .unwrap_or(20);
    let Some(layout) = EpsonStatusLayoutKind::from_length(status_length) else {
        return probe_err(device_key, ErrorCode::InvalidRequest, "不支持该状态长度");
    };

    let (raw, _status) = match read_epson_tprt_status(&client, status_length).await {
        Ok(res) => res,
        Err((code, msg, _)) => return probe_err(device_key, code, msg),
    };

    DeviceProbeResult {
        device_key: device_key.to_owned(),
        ok: true,
        error_code: None,
        error_message: None,
        raw_status_b64: Some(encode_b64(&raw)),
        raw_media_chip_b64: None,
        status_format: Some(layout.raw_format()),
        model_hint: Some(matched.model),
        series_code: None,
        model_code: None,
        editor_lite: false,
        observed_at: unix_now(),
    }
}

/// Executes an Epson LabelWorks Wi-Fi Direct print job over NIC-bound UDP 9100 TPRT + TCP 9100.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_epson_wifi_job(
    manager: &DeviceManager,
    lease: &WifiLease,
    permit: &WifiPermitLease,
    catalog: &AgentCatalog,
    fallback_ip: Option<Ipv4Addr>,
    dispatch: &JobDispatch,
    plan: &EpsonWifiDirectPlan,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
    link_broken: &mut bool,
) -> JobResult {
    if let Err(err) = permit.check() {
        *link_broken = true;
        return job_pre_start_err(dispatch, false, err.to_error_code(), err.to_string(), None);
    }
    if EpsonStatusLayoutKind::from_length(plan.status_length).is_none() {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::InvalidRequest,
            "无效的状态长度配置",
            None,
        );
    }
    if let Err((code, msg)) =
        validate_epson_groups(&plan.groups, dispatch.total_pages, payload.len())
    {
        return job_pre_start_err(dispatch, false, code, msg, None);
    }

    let cfg = manager.config();
    let udp_timeout = Duration::from_millis(plan.udp_timeout_ms.max(100));
    let connect_timeout = Duration::from_millis(plan.connect_timeout_ms.max(100));
    let port_ready_timeout = Duration::from_millis(plan.port_ready_timeout_ms.max(50));
    let completion_timeout = Duration::from_millis(plan.completion_timeout_ms.max(100));

    let (target_ip, client, reported_model) =
        match open_epson_tprt_for_lease(lease, permit, fallback_ip, plan.udp_port, udp_timeout)
            .await
        {
            Ok(v) => v,
            Err(err) => {
                if err.is_link_broken() {
                    *link_broken = true;
                }
                return job_pre_start_err(
                    dispatch,
                    err.is_busy(),
                    err.to_error_code(),
                    err.to_string(),
                    None,
                );
            }
        };

    if !epson_model_matches(catalog, &reported_model, &dispatch.model) {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::ModelMismatch,
            "设备型号与所选机型不符",
            None,
        );
    }

    let (pre_raw, pre_status) = match read_epson_tprt_status(&client, plan.status_length).await {
        Ok(res) => res,
        Err((code, msg, broken)) => {
            if broken {
                *link_broken = true;
            }
            return job_pre_start_err(dispatch, false, code, msg, None);
        }
    };
    if let Err((code, busy, msg)) =
        validate_epson_pre_start(&pre_status, dispatch.expected_media.as_ref())
    {
        return job_pre_start_err(dispatch, busy, code, msg, Some(&pre_raw));
    }

    let mut ownership_held = false;
    if plan.use_ownership_lock {
        if let Err(err) = client.ownership(CMD_CLAIM_OWNERSHIP).await {
            if err.is_link_broken() {
                *link_broken = true;
            }
            return job_pre_start_err(
                dispatch,
                err.is_busy(),
                err.to_error_code(),
                err.to_string(),
                Some(&pre_raw),
            );
        }
        ownership_held = true;
        if let Err(err) = client.ownership(CMD_CONFIRM_OWNERSHIP).await {
            let _ = client.ownership(CMD_RELEASE_OWNERSHIP).await;
            if err.is_link_broken() {
                *link_broken = true;
            }
            return job_pre_start_err(
                dispatch,
                err.is_busy(),
                err.to_error_code(),
                err.to_string(),
                Some(&pre_raw),
            );
        }
    }

    let tcp_port = resolve_tcp_port(lease, plan.tcp_port);
    let mut tcp = match connect_tcp_bound(lease, target_ip, tcp_port, connect_timeout, permit).await
    {
        Ok(stream) => stream,
        Err(err) => {
            if ownership_held {
                let _ = client.ownership(CMD_RELEASE_OWNERSHIP).await;
            }
            if matches!(err, ChannelError::Detached | ChannelError::Timeout) {
                *link_broken = true;
            }
            return job_pre_start_err(
                dispatch,
                err == ChannelError::Busy,
                err.to_error_code(),
                err.to_string(),
                Some(&pre_raw),
            );
        }
    };

    if let Err(err) = client
        .reset_and_wait_port(port_ready_timeout, cfg.epson_port_poll_interval)
        .await
    {
        drop(tcp);
        if ownership_held {
            let _ = client.ownership(CMD_RELEASE_OWNERSHIP).await;
        }
        if err.is_link_broken() {
            *link_broken = true;
        }
        return job_pre_start_err(
            dispatch,
            false,
            err.to_error_code(),
            err.to_string(),
            Some(&pre_raw),
        );
    }

    let (mut cur_raw, mut cur_status) =
        match read_epson_tprt_status(&client, plan.status_length).await {
            Ok(res) => res,
            Err((code, msg, broken)) => {
                drop(tcp);
                if ownership_held {
                    let _ = client.ownership(CMD_RELEASE_OWNERSHIP).await;
                }
                if broken {
                    *link_broken = true;
                }
                return job_pre_start_err(dispatch, false, code, msg, Some(&pre_raw));
            }
        };
    if let Err((code, busy, msg)) =
        validate_epson_pre_start(&cur_status, dispatch.expected_media.as_ref())
    {
        drop(tcp);
        if ownership_held {
            let _ = client.ownership(CMD_RELEASE_OWNERSHIP).await;
        }
        return job_pre_start_err(dispatch, busy, code, msg, Some(&cur_raw));
    }

    emit_progress(
        manager,
        progress_tx,
        dispatch,
        JobPhase::PreCheckPassed,
        0,
        0,
        Some(&cur_raw),
        None,
    );

    if let Err(err) = permit.check() {
        drop(tcp);
        *link_broken = true;
        return job_pre_start_err(
            dispatch,
            false,
            err.to_error_code(),
            err.to_string(),
            Some(&cur_raw),
        );
    }

    if let Err(err) = manager.journal().mark_writing_started(
        &dispatch.job_id,
        dispatch.transport,
        &dispatch.device_key,
        dispatch.total_pages,
    ) {
        drop(tcp);
        if ownership_held {
            let _ = client.ownership(CMD_RELEASE_OWNERSHIP).await;
        }
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::InternalError,
            err.to_string(),
            Some(&cur_raw),
        );
    }
    emit_progress(
        manager,
        progress_tx,
        dispatch,
        JobPhase::WritingStarted,
        0,
        1,
        None,
        None,
    );

    let chunk_size = plan.chunk_size.max(64);
    let mut confirmed_pages: usize = 0;

    for (index, group) in plan.groups.iter().enumerate() {
        if index > 0 {
            if ownership_held && let Err(err) = client.ownership(CMD_CONFIRM_OWNERSHIP).await {
                drop(tcp);
                let _ = client.ownership(CMD_RELEASE_OWNERSHIP).await;
                if err.is_link_broken() {
                    *link_broken = true;
                }
                return job_uncertain(
                    dispatch,
                    confirmed_pages,
                    confirmed_pages,
                    err.to_error_code(),
                    "打印期间失去设备占用",
                    Some(&cur_raw),
                );
            }
            if let Err(err) = client
                .reset_and_wait_port(port_ready_timeout, cfg.epson_port_poll_interval)
                .await
            {
                drop(tcp);
                if ownership_held {
                    let _ = client.ownership(CMD_RELEASE_OWNERSHIP).await;
                }
                if err.is_link_broken() {
                    *link_broken = true;
                }
                return job_uncertain(
                    dispatch,
                    confirmed_pages,
                    confirmed_pages,
                    err.to_error_code(),
                    err.to_string(),
                    Some(&cur_raw),
                );
            }
            let (raw_next, st_next) =
                match read_epson_tprt_status(&client, plan.status_length).await {
                    Ok(res) => res,
                    Err((code, msg, broken)) => {
                        drop(tcp);
                        if ownership_held {
                            let _ = client.ownership(CMD_RELEASE_OWNERSHIP).await;
                        }
                        if broken {
                            *link_broken = true;
                        }
                        return job_uncertain(
                            dispatch,
                            confirmed_pages,
                            confirmed_pages,
                            code,
                            msg,
                            Some(&cur_raw),
                        );
                    }
                };
            if !same_epson_media(&cur_status, &st_next) {
                drop(tcp);
                if ownership_held {
                    let _ = client.ownership(CMD_RELEASE_OWNERSHIP).await;
                }
                return job_uncertain(
                    dispatch,
                    confirmed_pages,
                    confirmed_pages,
                    ErrorCode::MediaChanged,
                    "打印期间耗材变化",
                    Some(&raw_next),
                );
            }
            if let Err((code, _, msg)) =
                validate_epson_pre_start(&st_next, dispatch.expected_media.as_ref())
            {
                drop(tcp);
                if ownership_held {
                    let _ = client.ownership(CMD_RELEASE_OWNERSHIP).await;
                }
                return job_uncertain(
                    dispatch,
                    confirmed_pages,
                    confirmed_pages,
                    code,
                    msg,
                    Some(&raw_next),
                );
            }
            cur_raw = raw_next;
            cur_status = st_next;
        }

        let group_pages = usize::from(group.expected_pages);
        let transmitted = confirmed_pages + group_pages;
        let baseline_pp = cur_status.completed_pages.unwrap_or(0);
        let group_bytes = &payload[group.offset..group.offset + group.len];

        for chunk in group_bytes.chunks(chunk_size) {
            if let Err(err) =
                write_tcp_all_flushed(&mut tcp, chunk, DEFAULT_WRITE_TIMEOUT, permit).await
            {
                drop(tcp);
                if ownership_held && permit.check().is_ok() {
                    let _ = client.ownership(CMD_RELEASE_OWNERSHIP).await;
                }
                if matches!(err, ChannelError::Detached | ChannelError::Timeout) {
                    *link_broken = true;
                }
                return job_uncertain(
                    dispatch,
                    confirmed_pages,
                    transmitted,
                    err.to_error_code(),
                    "发送打印数据失败",
                    Some(&cur_raw),
                );
            }
        }

        match wait_epson_wifi_group_completion(
            &client,
            permit,
            cfg,
            plan,
            group.expected_pages,
            baseline_pp,
            &cur_status,
            completion_timeout,
        )
        .await
        {
            Ok((raw, status)) => {
                cur_raw = raw;
                cur_status = status;
                confirmed_pages += group_pages;
                emit_progress(
                    manager,
                    progress_tx,
                    dispatch,
                    JobPhase::GroupConfirmed,
                    confirmed_pages,
                    transmitted,
                    Some(&cur_raw),
                    None,
                );
            }
            Err((code, msg, partial_confirmed, observed_raw, broken)) => {
                if let Some(raw) = observed_raw {
                    cur_raw = raw;
                }
                drop(tcp);
                if ownership_held {
                    let _ = client.ownership(CMD_RELEASE_OWNERSHIP).await;
                }
                if broken {
                    *link_broken = true;
                }
                return job_uncertain(
                    dispatch,
                    confirmed_pages + partial_confirmed,
                    transmitted,
                    code,
                    msg,
                    Some(&cur_raw),
                );
            }
        }
    }

    // Strictly close TCP data socket BEFORE releasing UDP ownership (CMD 3).
    drop(tcp);

    if ownership_held && let Err(err) = client.ownership(CMD_RELEASE_OWNERSHIP).await {
        if err.is_link_broken() {
            *link_broken = true;
        }
        return job_uncertain(
            dispatch,
            confirmed_pages,
            dispatch.total_pages,
            err.to_error_code(),
            format!("释放占锁失败：{err}"),
            Some(&cur_raw),
        );
    }

    JobResult {
        job_id: dispatch.job_id.clone(),
        device_key: dispatch.device_key.clone(),
        outcome: JobOutcome::Completed,
        busy: false,
        confirmed_pages,
        transmitted_pages: Some(dispatch.total_pages),
        total_pages: dispatch.total_pages,
        error_code: None,
        message: None,
        final_raw_status_b64: Some(encode_b64(&cur_raw)),
    }
}

#[allow(clippy::too_many_arguments)]
async fn wait_epson_wifi_group_completion(
    client: &EpsonTprtClient,
    permit: &WifiPermitLease,
    cfg: &SessionConfig,
    plan: &EpsonWifiDirectPlan,
    expected_pages: u16,
    baseline_pp: u16,
    baseline_media: &EpsonRawStatus,
    limit: Duration,
) -> Result<(Vec<u8>, EpsonRawStatus), (ErrorCode, String, usize, Option<Vec<u8>>, bool)> {
    let started = Instant::now();
    let deadline = started + limit;
    let mut tracker = EpsonGroupCompletion::new(plan.completion_mode, expected_pages, baseline_pp);
    let mut delay = cfg.epson_poll_steady;
    let mut prev_marker: Option<(u8, Option<u16>)> = None;
    let mut last_raw: Option<Vec<u8>> = None;

    loop {
        if let Err(err) = permit.check() {
            return Err((
                ErrorCode::DeviceDetached,
                format!("无线直连许可已撤销，请核对已出纸张数：{err}"),
                tracker.confirmed_pages(),
                last_raw,
                true,
            ));
        }
        if Instant::now() >= deadline {
            return Err((
                ErrorCode::DeviceTimeout,
                "等待打印完成超时".into(),
                tracker.confirmed_pages(),
                last_raw,
                false,
            ));
        }
        let (raw, status) = read_epson_tprt_status(client, plan.status_length)
            .await
            .map_err(|(code, msg, broken)| {
                (
                    code,
                    msg,
                    tracker.confirmed_pages(),
                    last_raw.clone(),
                    broken,
                )
            })?;
        last_raw = Some(raw.clone());

        match tracker.observe(&status) {
            Ok(true) => {
                if !same_epson_media(baseline_media, &status) {
                    return Err((
                        ErrorCode::MediaChanged,
                        "打印期间耗材变化".into(),
                        tracker.confirmed_pages(),
                        Some(raw),
                        false,
                    ));
                }
                return Ok((raw, status));
            }
            Ok(false) => {
                if !same_epson_media(baseline_media, &status) {
                    return Err((
                        ErrorCode::MediaChanged,
                        "打印期间耗材变化".into(),
                        tracker.confirmed_pages(),
                        Some(raw),
                        false,
                    ));
                }
            }
            Err((code, msg)) => {
                return Err((code, msg, tracker.confirmed_pages(), Some(raw), false));
            }
        }

        let marker = (status.status, status.completed_pages);
        let sleep_dur = if !tracker.saw_motion && started.elapsed() < cfg.epson_poll_start_window {
            cfg.epson_poll_fast
        } else {
            delay = if prev_marker == Some(marker) {
                (delay * 2).min(cfg.epson_poll_max)
            } else {
                cfg.epson_poll_steady
            };
            delay
        };
        prev_marker = Some(marker);
        let remaining = deadline.saturating_duration_since(Instant::now());
        if !remaining.is_zero()
            && let Err(err) = permit.sleep_guarded(sleep_dur.min(remaining)).await
        {
            return Err((
                ErrorCode::DeviceDetached,
                format!("无线直连许可已撤销，请核对已出纸张数：{err}"),
                tracker.confirmed_pages(),
                last_raw,
                true,
            ));
        }
    }
}
