//! Brother 32-byte Wi-Fi Direct network executors (`brother_raster`, `brother_ql`, `brother_ql2`,
//! `brother_tdrj`): probing, cancel, SNMP-vs-TCP mode selection, and two-way TCP fallback.

#[path = "wifi_brother_snmp.rs"]
mod snmp_oneway;

use crate::{
    channel::{ByteChannel, ChannelError},
    identify_wifi::refine_wifi_brother_by_status,
    session::{
        DeviceManager, DeviceSlot,
        brother::{BrotherJobParams, execute_brother_job_on_channel},
        brother_common::{
            probe_brother_32b_channel, validate_brother_pages, validate_optional_range,
        },
        brother_ql::{BrotherQlJobParams, execute_brother_ql_job_on_channel},
        brother_ql2::{
            BrotherQl2JobParams, attach_media_chip_to_probe_channel, cancel_brother_ql2_channel,
            execute_brother_ql2_job_on_channel,
        },
        brother_tdrj::{BrotherTdRjJobParams, execute_brother_tdrj_job_on_channel},
        cancel_err, encode_b64, job_pre_start_err, probe_err,
    },
    state::unix_now,
    wifi::{
        WifiLease,
        mdns::discover_printer_ip_via_mdns,
        net_socket::{TcpByteChannel, connect_tcp_bound, is_loopback_test_lease, resolve_tcp_port},
        permit::WifiPermitLease,
        snmp::{
            SnmpPatience, query_brother_ql2_media_chip_snmp, query_brother_serial_snmp,
            query_brother_status_snmp, wrap_ql2_bson_as_dc1,
        },
    },
};
use lp_agent_proto::{
    AgentCatalog, BrotherQl2WifiDirectPlan, BrotherQlWifiDirectPlan, BrotherTdRjWifiDirectPlan,
    BrotherWifiDirectPlan, DeviceCancelResult, DeviceProbeResult, ErrorCode, JobDispatch,
    JobOutcome, JobProgress, JobResult, QL2_SERIES_CODE, RawStatusFormat, TransportKind,
    parse_brother_status,
};
use snmp_oneway::{
    BrotherWifiFamily, BrotherWifiJobConfig, execute_brother_snmp_oneway,
    validate_expected_media_variant,
};
use std::{borrow::Cow, net::Ipv4Addr, time::Duration};
use tokio::{net::TcpStream, sync::mpsc};

const MDNS_FALLBACK_TIMEOUT: Duration = Duration::from_secs(2);

/// Patches the `ESC i ! <flag>` (`1B 69 21 00|01`) automatic status notification byte inside a
/// Brother QL / QL2 encoded page header without ever touching raster payload bytes.
pub(crate) fn patch_brother_auto_status_notify(page: &[u8], notify: bool) -> Cow<'_, [u8]> {
    let leading_zeros = page.iter().take_while(|&&b| b == 0x00).count();
    let mut pos = leading_zeros;
    if page.get(pos..pos + 2) == Some(&[0x1B, 0x40]) {
        pos += 2;
    }
    if page.get(pos..pos + 3) == Some(&[0x1B, 0x69, 0x61]) && pos + 4 <= page.len() {
        pos += 4;
    }
    if page.get(pos..pos + 3) == Some(&[0x1B, 0x69, 0x21]) && pos + 4 <= page.len() {
        let wanted = u8::from(!notify);
        if page[pos + 3] != wanted {
            let mut patched = page.to_vec();
            patched[pos + 3] = wanted;
            return Cow::Owned(patched);
        }
    }
    Cow::Borrowed(page)
}

async fn resolve_candidates(
    lease: &WifiLease,
    fallback_ip: Option<Ipv4Addr>,
    permit: &WifiPermitLease,
) -> Vec<Ipv4Addr> {
    if permit.is_revoked() {
        return Vec::new();
    }
    let mut ips = lease.candidate_printer_ips(fallback_ip);
    if ips.is_empty()
        && !is_loopback_test_lease(lease)
        && let Some(mdns_ip) =
            discover_printer_ip_via_mdns(lease, MDNS_FALLBACK_TIMEOUT, permit).await
    {
        ips.push(mdns_ip);
    }
    ips
}

/// Read-only probe for any 32-byte Brother Wi-Fi Direct family (`PT`, `QL`, `QL2`, `TD/RJ`).
/// Returns `(DeviceProbeResult, verified_serial)`.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn probe_brother_32b_wifi(
    lease: &WifiLease,
    permit: &WifiPermitLease,
    device_key: &str,
    catalog: &AgentCatalog,
    slot: &DeviceSlot,
    fallback_ip: Option<Ipv4Addr>,
    tcp_port: u16,
    prefer_snmp: bool,
    is_ql2_hint: bool,
    timeout: Duration,
    drain_timeout: Duration,
) -> (DeviceProbeResult, Option<String>) {
    if let Err(err) = permit.check() {
        return (
            probe_err(device_key, err.to_error_code(), err.to_string()),
            None,
        );
    }
    let candidates = resolve_candidates(lease, fallback_ip, permit).await;
    if let Err(err) = permit.check() {
        return (
            probe_err(device_key, err.to_error_code(), err.to_string()),
            None,
        );
    }
    if candidates.is_empty() {
        return (
            probe_err(
                device_key,
                ErrorCode::DeviceDetached,
                "未获取到打印机网络地址",
            ),
            None,
        );
    }

    let snmp_patience = SnmpPatience {
        attempts: 1,
        wait: timeout.min(SnmpPatience::BRIEF.wait),
    };

    if prefer_snmp {
        for &ip in &candidates {
            if let Err(err) = permit.check() {
                return (
                    probe_err(device_key, err.to_error_code(), err.to_string()),
                    None,
                );
            }
            if let Ok(frame) = query_brother_status_snmp(lease, ip, snmp_patience, permit).await {
                let status = match parse_brother_status(&frame) {
                    Ok(st) => st,
                    Err(_) => {
                        return (
                            probe_err(device_key, ErrorCode::DeviceIoError, "设备状态数据无效"),
                            None,
                        );
                    }
                };
                if status.series_code == QL2_SERIES_CODE && status.country_code != 0x30 {
                    return (
                        probe_err(device_key, ErrorCode::DeviceIoError, "设备状态数据无效"),
                        None,
                    );
                }
                let serial = query_brother_serial_snmp(lease, ip, snmp_patience, permit).await;
                let Some(model) =
                    refine_wifi_brother_by_status(catalog, status.series_code, status.model_code)
                else {
                    return (
                        DeviceProbeResult {
                            device_key: device_key.to_owned(),
                            ok: false,
                            error_code: Some(ErrorCode::DeviceNotWhitelisted),
                            error_message: Some("设备型号不在白名单内".into()),
                            raw_status_b64: Some(encode_b64(&frame)),
                            raw_media_chip_b64: None,
                            status_format: Some(RawStatusFormat::Brother32b),
                            model_hint: None,
                            series_code: Some(status.series_code),
                            model_code: Some(status.model_code),
                            editor_lite: false,
                            observed_at: unix_now(),
                        },
                        serial,
                    );
                };

                let raw_media_chip_b64 = if status.series_code == QL2_SERIES_CODE
                    && status.media_type != 0x00
                    && !status.has_ql2_fatal_error()
                    && !status.is_ql2_busy()
                {
                    query_brother_ql2_media_chip_snmp(lease, ip, snmp_patience, permit)
                        .await
                        .ok()
                        .and_then(|bson| wrap_ql2_bson_as_dc1(&bson))
                        .map(|dc1| encode_b64(&dc1))
                } else {
                    None
                };
                if let Err(err) = permit.check() {
                    return (
                        probe_err(device_key, err.to_error_code(), err.to_string()),
                        None,
                    );
                }

                return (
                    DeviceProbeResult {
                        device_key: device_key.to_owned(),
                        ok: true,
                        error_code: None,
                        error_message: None,
                        raw_status_b64: Some(encode_b64(&frame)),
                        raw_media_chip_b64,
                        status_format: Some(RawStatusFormat::Brother32b),
                        model_hint: Some(model.model),
                        series_code: Some(status.series_code),
                        model_code: Some(status.model_code),
                        editor_lite: false,
                        observed_at: unix_now(),
                    },
                    serial,
                );
            }
        }
    }

    if let Err(err) = permit.check() {
        return (
            probe_err(device_key, err.to_error_code(), err.to_string()),
            None,
        );
    }

    // Two-way TCP 9100 fallback when SNMP is disabled or unreachable.
    let port = resolve_tcp_port(lease, tcp_port);
    let connect_timeout = timeout.min(Duration::from_secs(5));
    let mut last_err = ChannelError::Detached;
    for &ip in &candidates {
        if let Err(err) = permit.check() {
            return (
                probe_err(device_key, err.to_error_code(), err.to_string()),
                None,
            );
        }
        match connect_tcp_bound(lease, ip, port, connect_timeout, permit).await {
            Ok(stream) => {
                let mut channel = TcpByteChannel::new(stream, permit.clone());
                let mut res = probe_brother_32b_channel(
                    &mut channel,
                    device_key,
                    catalog,
                    slot,
                    TransportKind::WifiDirect,
                    timeout,
                    drain_timeout,
                )
                .await;
                if res.ok && (is_ql2_hint || res.series_code == Some(QL2_SERIES_CODE)) {
                    attach_media_chip_to_probe_channel(&mut channel, &mut res, timeout).await;
                }
                let _ = channel.close().await;
                return (res, None);
            }
            Err(err) => last_err = err,
        }
    }

    (
        probe_err(device_key, last_err.to_error_code(), last_err.to_string()),
        None,
    )
}

/// Sends Brother QL2's cancel sequence (`661 * 0x00 + 1B 69 18`) over NIC-bound TCP 9100.
pub(crate) async fn cancel_brother_ql2_wifi(
    lease: &WifiLease,
    permit: &WifiPermitLease,
    device_key: &str,
    fallback_ip: Option<Ipv4Addr>,
    tcp_port: u16,
    limit: Duration,
    link_broken: &mut bool,
) -> DeviceCancelResult {
    if let Err(err) = permit.check() {
        *link_broken = true;
        return cancel_err(device_key, err.to_error_code(), err.to_string());
    }
    let candidates = resolve_candidates(lease, fallback_ip, permit).await;
    if candidates.is_empty() {
        *link_broken = true;
        return cancel_err(
            device_key,
            ErrorCode::DeviceDetached,
            "未获取到打印机网络地址",
        );
    }
    let port = resolve_tcp_port(lease, tcp_port);
    let connect_timeout = limit.min(Duration::from_secs(5));
    let mut last_err = ChannelError::Detached;
    for &ip in &candidates {
        if let Err(err) = permit.check() {
            *link_broken = true;
            return cancel_err(device_key, err.to_error_code(), err.to_string());
        }
        match connect_tcp_bound(lease, ip, port, connect_timeout, permit).await {
            Ok(stream) => {
                let mut ch = TcpByteChannel::new(stream, permit.clone());
                let res = cancel_brother_ql2_channel(&mut ch, device_key, limit).await;
                let _ = ch.close().await;
                if !res.ok && res.error_code == Some(ErrorCode::DeviceDetached) {
                    *link_broken = true;
                }
                return res;
            }
            Err(err) => last_err = err,
        }
    }
    if matches!(last_err, ChannelError::Detached | ChannelError::Timeout) {
        *link_broken = true;
    }
    cancel_err(device_key, last_err.to_error_code(), last_err.to_string())
}

const fn clamped_timeout_ms(ms: u64) -> Duration {
    Duration::from_millis(if ms < 100 { 100 } else { ms })
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_brother_pt_wifi_job(
    manager: &DeviceManager,
    lease: &WifiLease,
    permit: &WifiPermitLease,
    slot: &DeviceSlot,
    catalog: &AgentCatalog,
    fallback_ip: Option<Ipv4Addr>,
    dispatch: &JobDispatch,
    plan: &BrotherWifiDirectPlan,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
    link_broken: &mut bool,
) -> JobResult {
    let cfg = BrotherWifiJobConfig {
        family: BrotherWifiFamily::Pt,
        pages: &plan.pages,
        job_trailer: None,
        tcp_port: plan.tcp_port,
        prefer_snmp: plan.prefer_snmp,
        chunk_size: plan.chunk_size,
        send_auto_status_enable: plan.send_auto_status_enable,
        switch_to_mode_byte: plan.switch_to_mode_byte,
        restore_mode_byte: plan.restore_mode_byte,
        notify_mode: plan.notify_mode,
        connect_timeout: clamped_timeout_ms(plan.connect_timeout_ms),
        snmp_patience: SnmpPatience::from_timeout_ms(plan.snmp_timeout_ms, 2),
        status_timeout_ms: plan.status_timeout_ms,
        write_timeout: clamped_timeout_ms(plan.write_timeout_ms),
        print_timeout: clamped_timeout_ms(plan.print_timeout_ms),
        write_timeout_ms: plan.write_timeout_ms,
        print_timeout_ms: plan.print_timeout_ms,
    };
    execute_brother_32b_wifi_job(
        manager,
        lease,
        permit,
        slot,
        catalog,
        fallback_ip,
        dispatch,
        &cfg,
        payload,
        progress_tx,
        link_broken,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_brother_ql_wifi_job(
    manager: &DeviceManager,
    lease: &WifiLease,
    permit: &WifiPermitLease,
    slot: &DeviceSlot,
    catalog: &AgentCatalog,
    fallback_ip: Option<Ipv4Addr>,
    dispatch: &JobDispatch,
    plan: &BrotherQlWifiDirectPlan,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
    link_broken: &mut bool,
) -> JobResult {
    let cfg = BrotherWifiJobConfig {
        family: BrotherWifiFamily::Ql,
        pages: &plan.pages,
        job_trailer: None,
        tcp_port: plan.tcp_port,
        prefer_snmp: plan.prefer_snmp,
        chunk_size: plan.chunk_size,
        send_auto_status_enable: plan.send_auto_status_enable,
        switch_to_mode_byte: plan.switch_to_mode_byte,
        restore_mode_byte: plan.restore_mode_byte,
        notify_mode: plan.notify_mode,
        connect_timeout: clamped_timeout_ms(plan.connect_timeout_ms),
        snmp_patience: SnmpPatience::from_timeout_ms(plan.snmp_timeout_ms, 2),
        status_timeout_ms: plan.status_timeout_ms,
        write_timeout: clamped_timeout_ms(plan.write_timeout_ms),
        print_timeout: clamped_timeout_ms(plan.print_timeout_ms),
        write_timeout_ms: plan.write_timeout_ms,
        print_timeout_ms: plan.print_timeout_ms,
    };
    execute_brother_32b_wifi_job(
        manager,
        lease,
        permit,
        slot,
        catalog,
        fallback_ip,
        dispatch,
        &cfg,
        payload,
        progress_tx,
        link_broken,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_brother_ql2_wifi_job(
    manager: &DeviceManager,
    lease: &WifiLease,
    permit: &WifiPermitLease,
    slot: &DeviceSlot,
    catalog: &AgentCatalog,
    fallback_ip: Option<Ipv4Addr>,
    dispatch: &JobDispatch,
    plan: &BrotherQl2WifiDirectPlan,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
    link_broken: &mut bool,
) -> JobResult {
    let cfg = BrotherWifiJobConfig {
        family: BrotherWifiFamily::Ql2,
        pages: &plan.pages,
        job_trailer: None,
        tcp_port: plan.tcp_port,
        prefer_snmp: plan.prefer_snmp,
        chunk_size: plan.chunk_size,
        send_auto_status_enable: false,
        switch_to_mode_byte: None,
        restore_mode_byte: None,
        notify_mode: plan.notify_mode,
        connect_timeout: clamped_timeout_ms(plan.connect_timeout_ms),
        snmp_patience: SnmpPatience::from_timeout_ms(plan.snmp_timeout_ms, 2),
        status_timeout_ms: plan.status_timeout_ms,
        write_timeout: clamped_timeout_ms(plan.write_timeout_ms),
        print_timeout: clamped_timeout_ms(plan.print_timeout_ms),
        write_timeout_ms: plan.write_timeout_ms,
        print_timeout_ms: plan.print_timeout_ms,
    };
    execute_brother_32b_wifi_job(
        manager,
        lease,
        permit,
        slot,
        catalog,
        fallback_ip,
        dispatch,
        &cfg,
        payload,
        progress_tx,
        link_broken,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_brother_tdrj_wifi_job(
    manager: &DeviceManager,
    lease: &WifiLease,
    permit: &WifiPermitLease,
    slot: &DeviceSlot,
    catalog: &AgentCatalog,
    fallback_ip: Option<Ipv4Addr>,
    dispatch: &JobDispatch,
    plan: &BrotherTdRjWifiDirectPlan,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
    link_broken: &mut bool,
) -> JobResult {
    let cfg = BrotherWifiJobConfig {
        family: BrotherWifiFamily::TdRj,
        pages: &plan.pages,
        job_trailer: plan.job_trailer,
        tcp_port: plan.tcp_port,
        prefer_snmp: plan.prefer_snmp,
        chunk_size: plan.chunk_size,
        send_auto_status_enable: plan.send_auto_status_enable,
        switch_to_mode_byte: plan.switch_to_mode_byte,
        restore_mode_byte: plan.restore_mode_byte,
        notify_mode: plan.notify_mode,
        connect_timeout: clamped_timeout_ms(plan.connect_timeout_ms),
        snmp_patience: SnmpPatience::from_timeout_ms(plan.snmp_timeout_ms, 2),
        status_timeout_ms: plan.status_timeout_ms,
        write_timeout: clamped_timeout_ms(plan.write_timeout_ms),
        print_timeout: clamped_timeout_ms(plan.print_timeout_ms),
        write_timeout_ms: plan.write_timeout_ms,
        print_timeout_ms: plan.print_timeout_ms,
    };
    execute_brother_32b_wifi_job(
        manager,
        lease,
        permit,
        slot,
        catalog,
        fallback_ip,
        dispatch,
        &cfg,
        payload,
        progress_tx,
        link_broken,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn execute_brother_32b_wifi_job(
    manager: &DeviceManager,
    lease: &WifiLease,
    permit: &WifiPermitLease,
    slot: &DeviceSlot,
    catalog: &AgentCatalog,
    fallback_ip: Option<Ipv4Addr>,
    dispatch: &JobDispatch,
    cfg: &BrotherWifiJobConfig<'_>,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
    link_broken: &mut bool,
) -> JobResult {
    if let Err(err) = permit.check() {
        *link_broken = true;
        return job_pre_start_err(dispatch, false, err.to_error_code(), err.to_string(), None);
    }
    if let Err((code, msg)) = validate_brother_pages(cfg.pages, dispatch.total_pages, payload.len())
    {
        return job_pre_start_err(dispatch, false, code, msg, None);
    }
    if let Err((code, msg)) = validate_optional_range(cfg.job_trailer, payload.len()) {
        return job_pre_start_err(dispatch, false, code, msg, None);
    }
    if let Err((code, msg)) = validate_expected_media_variant(cfg.family, &dispatch.expected_media)
    {
        return job_pre_start_err(dispatch, false, code, msg, None);
    }

    let candidates = resolve_candidates(lease, fallback_ip, permit).await;
    if let Err(err) = permit.check() {
        *link_broken = true;
        return job_pre_start_err(dispatch, false, err.to_error_code(), err.to_string(), None);
    }
    if candidates.is_empty() {
        *link_broken = true;
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::DeviceDetached,
            "未获取到打印机网络地址",
            None,
        );
    }

    let port = resolve_tcp_port(lease, cfg.tcp_port);
    let mut connected: Option<(Ipv4Addr, TcpStream)> = None;
    let mut last_err = ChannelError::Detached;
    for &ip in &candidates {
        if let Err(err) = permit.check() {
            *link_broken = true;
            return job_pre_start_err(dispatch, false, err.to_error_code(), err.to_string(), None);
        }
        match connect_tcp_bound(lease, ip, port, cfg.connect_timeout, permit).await {
            Ok(stream) => {
                connected = Some((ip, stream));
                break;
            }
            Err(err) => last_err = err,
        }
    }
    let Some((target_ip, stream)) = connected else {
        if matches!(last_err, ChannelError::Detached | ChannelError::Timeout) {
            *link_broken = true;
        }
        return job_pre_start_err(
            dispatch,
            last_err == ChannelError::Busy,
            last_err.to_error_code(),
            last_err.to_string(),
            None,
        );
    };

    let initial_snmp = if cfg.prefer_snmp {
        query_brother_status_snmp(lease, target_ip, cfg.snmp_patience, permit)
            .await
            .ok()
    } else {
        None
    };

    if let Err(err) = permit.check() {
        *link_broken = true;
        return job_pre_start_err(dispatch, false, err.to_error_code(), err.to_string(), None);
    }

    if let Some(pre_frame) = initial_snmp {
        return execute_brother_snmp_oneway(
            manager,
            lease,
            permit,
            target_ip,
            stream,
            catalog,
            dispatch,
            cfg,
            pre_frame,
            payload,
            progress_tx,
            link_broken,
        )
        .await;
    }

    // Two-way TCP 9100 fallback reusing the shared `ByteChannel` executors.
    let mut channel = TcpByteChannel::new(stream, permit.clone());
    let result = match cfg.family {
        BrotherWifiFamily::Pt => {
            execute_brother_job_on_channel(
                manager,
                &mut channel,
                slot,
                catalog,
                dispatch,
                BrotherJobParams {
                    pages: cfg.pages,
                    chunk_size: cfg.chunk_size,
                    send_auto_status_enable: cfg.send_auto_status_enable,
                    switch_to_mode_byte: cfg.switch_to_mode_byte,
                    restore_mode_byte: cfg.restore_mode_byte,
                    notify_mode: cfg.notify_mode,
                    status_timeout_ms: cfg.status_timeout_ms,
                    print_timeout_ms: cfg.print_timeout_ms,
                    post_connect_delay: Duration::ZERO,
                    pre_close_delay: Duration::ZERO,
                    trailing_waiting_grace: Some(Duration::from_millis(200)),
                },
                payload,
                progress_tx,
            )
            .await
        }
        BrotherWifiFamily::Ql => {
            execute_brother_ql_job_on_channel(
                manager,
                &mut channel,
                slot,
                catalog,
                dispatch,
                BrotherQlJobParams {
                    pages: cfg.pages,
                    chunk_size: cfg.chunk_size,
                    send_auto_status_enable: cfg.send_auto_status_enable,
                    switch_to_mode_byte: cfg.switch_to_mode_byte,
                    restore_mode_byte: cfg.restore_mode_byte,
                    notify_mode: cfg.notify_mode,
                    status_timeout_ms: cfg.status_timeout_ms,
                    print_timeout_ms: cfg.print_timeout_ms,
                },
                payload,
                progress_tx,
            )
            .await
        }
        BrotherWifiFamily::Ql2 => {
            execute_brother_ql2_job_on_channel(
                manager,
                &mut channel,
                slot,
                catalog,
                dispatch,
                BrotherQl2JobParams {
                    pages: cfg.pages,
                    chunk_size: cfg.chunk_size,
                    notify_mode: cfg.notify_mode,
                    status_timeout_ms: cfg.status_timeout_ms,
                    write_timeout_ms: cfg.write_timeout_ms,
                    print_timeout_ms: cfg.print_timeout_ms,
                },
                payload,
                progress_tx,
            )
            .await
        }
        BrotherWifiFamily::TdRj => {
            execute_brother_tdrj_job_on_channel(
                manager,
                &mut channel,
                slot,
                catalog,
                dispatch,
                BrotherTdRjJobParams {
                    pages: cfg.pages,
                    job_trailer: cfg.job_trailer,
                    chunk_size: cfg.chunk_size,
                    send_auto_status_enable: cfg.send_auto_status_enable,
                    switch_to_mode_byte: cfg.switch_to_mode_byte,
                    restore_mode_byte: cfg.restore_mode_byte,
                    notify_mode: cfg.notify_mode,
                    status_timeout_ms: cfg.status_timeout_ms,
                    print_timeout_ms: cfg.print_timeout_ms,
                },
                payload,
                progress_tx,
            )
            .await
        }
    };
    let _ = channel.close().await;
    if result.outcome != JobOutcome::Completed
        && matches!(
            result.error_code,
            Some(ErrorCode::DeviceDetached | ErrorCode::DeviceTimeout | ErrorCode::DeviceIoError)
        )
    {
        *link_broken = true;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patches_esc_i_bang_flag_on_page0_and_subsequent_pages() {
        let mut page0 = vec![0x00u8; 400];
        page0.extend_from_slice(&[
            0x1B, 0x40, 0x1B, 0x69, 0x61, 0x01, 0x1B, 0x69, 0x21, 0x00, 0x1A,
        ]);
        let patched = patch_brother_auto_status_notify(&page0, false);
        assert_eq!(patched[409], 0x01);
        let restored = patch_brother_auto_status_notify(&patched, true);
        assert_eq!(restored[409], 0x00);

        let page1 = [0x1B, 0x69, 0x61, 0x01, 0x1B, 0x69, 0x21, 0x00, 0x1A];
        let patched1 = patch_brother_auto_status_notify(&page1, false);
        assert_eq!(patched1[7], 0x01);

        let plain = [0x1B, 0x40, 0x1B, 0x69, 0x7A, 0x00];
        assert!(matches!(
            patch_brother_auto_status_notify(&plain, false),
            Cow::Borrowed(_)
        ));
    }
}
