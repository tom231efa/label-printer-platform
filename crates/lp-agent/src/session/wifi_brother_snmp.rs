//! One-way TCP 9100 + SNMPv1 polling execution and pre-start validation for Brother 32-byte
//! Wi-Fi Direct printer families (`PT`, `QL`, `QL2`, `TD/RJ`).

use crate::{
    channel::ChannelError,
    identify::refine_brother_by_status,
    session::{
        DeviceManager,
        brother_common::{FRAME_LEN, brother_job_is_pvc_tube, check_brother_pt_completion},
        emit_progress, encode_b64, job_pre_start_err, job_uncertain,
        wifi_brother::patch_brother_auto_status_notify,
    },
    wifi::{
        WifiLease,
        net_socket::write_tcp_all_flushed,
        permit::WifiPermitLease,
        snmp::{SnmpPatience, query_brother_status_snmp},
    },
};
use lp_agent_proto::{
    AgentCatalog, BrotherNotifyMode, BrotherRawStatus, ByteRange, ErrorCode, ExpectedMedia,
    JobDispatch, JobOutcome, JobPhase, JobProgress, JobResult, QL2_SERIES_CODE,
    parse_brother_status,
};
use std::{borrow::Cow, net::Ipv4Addr, time::Duration};
use tokio::{net::TcpStream, sync::mpsc, time::Instant};

const QL_SERIES_CODE: u8 = 0x34;
const TD_SERIES_CODE: u8 = 0x35;
const RJ_SERIES_CODE: u8 = 0x37;
const SNMP_POLL_START: Duration = Duration::from_millis(100);
const SNMP_POLL_STEADY: Duration = Duration::from_millis(300);
const SNMP_POLL_START_WINDOW: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BrotherWifiFamily {
    Pt,
    Ql,
    Ql2,
    TdRj,
}

pub(super) struct BrotherWifiJobConfig<'a> {
    pub(super) family: BrotherWifiFamily,
    pub(super) pages: &'a [ByteRange],
    pub(super) job_trailer: Option<ByteRange>,
    pub(super) tcp_port: u16,
    pub(super) prefer_snmp: bool,
    pub(super) chunk_size: usize,
    pub(super) send_auto_status_enable: bool,
    pub(super) switch_to_mode_byte: Option<u8>,
    pub(super) restore_mode_byte: Option<u8>,
    pub(super) notify_mode: BrotherNotifyMode,
    pub(super) connect_timeout: Duration,
    pub(super) snmp_patience: SnmpPatience,
    pub(super) status_timeout_ms: u64,
    pub(super) write_timeout: Duration,
    pub(super) print_timeout: Duration,
    pub(super) write_timeout_ms: u64,
    pub(super) print_timeout_ms: u64,
}

pub(super) fn validate_expected_media_variant(
    family: BrotherWifiFamily,
    expected: &Option<ExpectedMedia>,
) -> Result<(), (ErrorCode, &'static str)> {
    let ok = matches!(
        (family, expected),
        (_, None)
            | (BrotherWifiFamily::Pt, Some(ExpectedMedia::Brother(_)))
            | (BrotherWifiFamily::Ql, Some(ExpectedMedia::BrotherQl(_)))
            | (BrotherWifiFamily::Ql2, Some(ExpectedMedia::BrotherQl2(_)))
            | (BrotherWifiFamily::TdRj, Some(ExpectedMedia::BrotherTdRj(_)))
    );
    if ok {
        Ok(())
    } else {
        Err((ErrorCode::InvalidRequest, "期望耗材格式不符"))
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn execute_brother_snmp_oneway(
    manager: &DeviceManager,
    lease: &WifiLease,
    permit: &WifiPermitLease,
    target_ip: Ipv4Addr,
    mut tcp: TcpStream,
    catalog: &AgentCatalog,
    dispatch: &JobDispatch,
    cfg: &BrotherWifiJobConfig<'_>,
    pre_frame: [u8; FRAME_LEN],
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
    link_broken: &mut bool,
) -> JobResult {
    if let Err(err) = permit.check() {
        *link_broken = true;
        return job_pre_start_err(
            dispatch,
            false,
            err.to_error_code(),
            err.to_string(),
            Some(&pre_frame),
        );
    }
    let pre_status = match parse_brother_status(&pre_frame) {
        Ok(st) => st,
        Err(_) => {
            return job_pre_start_err(
                dispatch,
                false,
                ErrorCode::DeviceIoError,
                "设备状态数据无效",
                Some(&pre_frame),
            );
        }
    };

    let is_pvc_tube_job =
        cfg.family == BrotherWifiFamily::Pt && brother_job_is_pvc_tube(cfg.pages, payload);
    if let Err((busy, code, msg)) =
        validate_family_pre_start(cfg.family, &pre_status, catalog, dispatch, is_pvc_tube_job)
    {
        return job_pre_start_err(dispatch, busy, code, msg, Some(&pre_frame));
    }

    emit_progress(
        manager,
        progress_tx,
        dispatch,
        JobPhase::PreCheckPassed,
        0,
        0,
        Some(&pre_frame),
        None,
    );

    if let Err(err) = permit.check() {
        *link_broken = true;
        return job_pre_start_err(
            dispatch,
            false,
            err.to_error_code(),
            err.to_string(),
            Some(&pre_frame),
        );
    }
    if let Err(err) = manager.journal().mark_writing_started(
        &dispatch.job_id,
        dispatch.transport,
        &dispatch.device_key,
        dispatch.total_pages,
    ) {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::InternalError,
            err.to_string(),
            Some(&pre_frame),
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

    let mut confirmed_pages = 0usize;
    let mut last_frame = pre_frame;

    // Optional command mode switch (never send `ESC i ! 00` on one-way SNMP sockets).
    if let Some(mode) = cfg.switch_to_mode_byte {
        let cmd = [0x1B, 0x69, 0x61, mode];
        if let Err(err) = write_tcp_all_flushed(&mut tcp, &cmd, cfg.write_timeout, permit).await {
            if matches!(err, ChannelError::Detached | ChannelError::Timeout) {
                *link_broken = true;
            }
            return job_uncertain(
                dispatch,
                0,
                1,
                err.to_error_code(),
                "切换打印模式失败",
                Some(&last_frame),
            );
        }
    }

    let total_pages = cfg.pages.len();
    let chunk_size = cfg.chunk_size.max(64);
    for (idx, range) in cfg.pages.iter().enumerate() {
        let transmitted = idx + 1;
        if let Err(err) = permit.check() {
            *link_broken = true;
            return job_uncertain(
                dispatch,
                confirmed_pages,
                confirmed_pages.max(idx),
                ErrorCode::DeviceDetached,
                format!("无线直连许可已撤销，已停止继续打印：{err}"),
                Some(&last_frame),
            );
        }
        let raw_page = &payload[range.offset..range.offset + range.len];
        let page_bytes = match cfg.family {
            BrotherWifiFamily::Ql | BrotherWifiFamily::Ql2 => {
                patch_brother_auto_status_notify(raw_page, false)
            }
            BrotherWifiFamily::Pt | BrotherWifiFamily::TdRj => Cow::Borrowed(raw_page),
        };

        for chunk in page_bytes.chunks(chunk_size) {
            if let Err(err) =
                write_tcp_all_flushed(&mut tcp, chunk, cfg.write_timeout, permit).await
            {
                if matches!(err, ChannelError::Detached | ChannelError::Timeout) {
                    *link_broken = true;
                }
                return job_uncertain(
                    dispatch,
                    confirmed_pages,
                    transmitted,
                    err.to_error_code(),
                    format!("第 {transmitted}/{total_pages} 张发送失败"),
                    Some(&last_frame),
                );
            }
        }

        match wait_brother_snmp_page_completion(
            manager,
            lease,
            permit,
            target_ip,
            dispatch,
            cfg.family,
            &pre_status,
            is_pvc_tube_job,
            cfg.snmp_patience,
            cfg.print_timeout,
            confirmed_pages,
            transmitted,
            progress_tx,
        )
        .await
        {
            Ok(done_frame) => {
                confirmed_pages = transmitted;
                last_frame = done_frame;
                emit_progress(
                    manager,
                    progress_tx,
                    dispatch,
                    JobPhase::PageConfirmed,
                    confirmed_pages,
                    transmitted,
                    Some(&done_frame),
                    None,
                );
            }
            Err((code, msg, observed, broken)) => {
                if let Some(frame) = observed {
                    last_frame = frame;
                }
                if broken {
                    *link_broken = true;
                }
                return job_uncertain(
                    dispatch,
                    confirmed_pages,
                    transmitted,
                    code,
                    msg,
                    Some(&last_frame),
                );
            }
        }
    }

    let trailer = cfg
        .job_trailer
        .map(|r| &payload[r.offset..r.offset + r.len]);
    if let Some(bytes) = trailer {
        if let Err(err) = write_tcp_all_flushed(&mut tcp, bytes, cfg.write_timeout, permit).await {
            if matches!(err, ChannelError::Detached | ChannelError::Timeout) {
                *link_broken = true;
            }
            return job_uncertain(
                dispatch,
                confirmed_pages,
                total_pages,
                err.to_error_code(),
                "恢复设备模式失败",
                Some(&last_frame),
            );
        }
    } else if let Some(mode) = cfg.restore_mode_byte {
        let cmd = [0x1B, 0x69, 0x61, mode];
        if let Err(err) = write_tcp_all_flushed(&mut tcp, &cmd, cfg.write_timeout, permit).await {
            if matches!(err, ChannelError::Detached | ChannelError::Timeout) {
                *link_broken = true;
            }
            return job_uncertain(
                dispatch,
                confirmed_pages,
                total_pages,
                err.to_error_code(),
                "恢复设备模式失败",
                Some(&last_frame),
            );
        }
    }

    drop(tcp);

    JobResult {
        job_id: dispatch.job_id.clone(),
        device_key: dispatch.device_key.clone(),
        outcome: JobOutcome::Completed,
        busy: false,
        confirmed_pages,
        transmitted_pages: Some(total_pages),
        total_pages,
        error_code: None,
        message: None,
        final_raw_status_b64: Some(encode_b64(&last_frame)),
    }
}

#[allow(clippy::too_many_arguments)]
async fn wait_brother_snmp_page_completion(
    manager: &DeviceManager,
    lease: &WifiLease,
    permit: &WifiPermitLease,
    target_ip: Ipv4Addr,
    dispatch: &JobDispatch,
    family: BrotherWifiFamily,
    pre_status: &BrotherRawStatus,
    is_pvc_tube_job: bool,
    snmp_patience: SnmpPatience,
    limit: Duration,
    confirmed_pages: usize,
    transmitted_pages: usize,
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
) -> Result<[u8; FRAME_LEN], (ErrorCode, String, Option<[u8; FRAME_LEN]>, bool)> {
    let started = Instant::now();
    let deadline = started + limit;
    let mut saw_active = false;
    let mut last_frame: Option<[u8; FRAME_LEN]> = None;

    loop {
        if let Err(err) = permit.check() {
            return Err((
                ErrorCode::DeviceDetached,
                format!("无线直连许可已撤销，请核对已出纸张数：{err}"),
                last_frame,
                true,
            ));
        }
        if Instant::now() >= deadline {
            return Err((
                ErrorCode::DeviceTimeout,
                "等待打印完成超时".into(),
                last_frame,
                false,
            ));
        }

        let frame = query_brother_status_snmp(lease, target_ip, snmp_patience, permit)
            .await
            .map_err(|err| (ErrorCode::DeviceDetached, err.to_string(), last_frame, true))?;
        let status = parse_brother_status(&frame).map_err(|_| {
            (
                ErrorCode::DeviceIoError,
                "设备状态数据无效".into(),
                Some(frame),
                false,
            )
        })?;
        last_frame = Some(frame);

        if status.series_code != pre_status.series_code
            || status.model_code != pre_status.model_code
        {
            return Err((
                ErrorCode::ModelMismatch,
                "打印期间设备型号变化".into(),
                Some(frame),
                false,
            ));
        }
        if matches!(family, BrotherWifiFamily::Ql | BrotherWifiFamily::Ql2)
            && status.country_code != 0x30
        {
            return Err((
                ErrorCode::DeviceIoError,
                "设备状态数据无效".into(),
                Some(frame),
                false,
            ));
        }

        let fatal = match family {
            BrotherWifiFamily::Pt => status.has_error(),
            BrotherWifiFamily::Ql => status.has_ql_fatal_error(),
            BrotherWifiFamily::Ql2 => status.has_ql2_fatal_error(),
            BrotherWifiFamily::TdRj => status.has_tdrj_fatal_error(),
        };
        if fatal {
            let msg = if status.is_cover_open() || status.notification_number == 0x01 {
                "打印期间舱盖打开"
            } else if status.state_type == 0x04 || status.error_1 & 0x20 != 0 {
                "打印期间设备关机"
            } else {
                "打印期间设备报错"
            };
            return Err((ErrorCode::DeviceErrorState, msg.into(), Some(frame), false));
        }

        let cooling = status.notification_number == 0x03;
        let waiting_action = match family {
            BrotherWifiFamily::Ql2 => matches!(status.notification_number, 0x05 | 0x07 | 0x0B),
            BrotherWifiFamily::TdRj => matches!(status.notification_number, 0x05 | 0x07),
            BrotherWifiFamily::Pt | BrotherWifiFamily::Ql => false,
        };
        let in_use = matches!(family, BrotherWifiFamily::Ql | BrotherWifiFamily::Ql2)
            && (status.error_1 & 0x10 != 0);
        let buffer_full = matches!(family, BrotherWifiFamily::Ql | BrotherWifiFamily::Ql2)
            && (status.error_2 & 0x02 != 0);
        let active = status.phase_type != 0
            || status.phase_number != 0
            || cooling
            || waiting_action
            || in_use
            || buffer_full;

        if active {
            saw_active = true;
            if cooling || waiting_action {
                emit_progress(
                    manager,
                    progress_tx,
                    dispatch,
                    JobPhase::WaitingHardware,
                    confirmed_pages,
                    transmitted_pages,
                    Some(&frame),
                    None,
                );
            }
        } else if saw_active {
            match family {
                BrotherWifiFamily::Pt => {
                    if let Err((code, msg)) =
                        check_brother_pt_completion(pre_status, &status, is_pvc_tube_job)
                    {
                        return Err((code, msg.into(), Some(frame), false));
                    }
                }
                BrotherWifiFamily::Ql => {
                    if !pre_status.same_ql_media(&status) {
                        let (code, msg) = if status.media_type == 0x00 {
                            (ErrorCode::DeviceErrorState, "未装标签卷")
                        } else {
                            (ErrorCode::MediaChanged, "装载耗材已变化")
                        };
                        return Err((code, msg.into(), Some(frame), false));
                    }
                }
                BrotherWifiFamily::Ql2 => {
                    if !pre_status.same_ql2_media(&status) {
                        let (code, msg) = if status.media_type == 0x00 {
                            (ErrorCode::DeviceErrorState, "未装标签卷")
                        } else {
                            (ErrorCode::MediaChanged, "装载耗材已变化")
                        };
                        return Err((code, msg.into(), Some(frame), false));
                    }
                }
                BrotherWifiFamily::TdRj => {}
            }
            if let Err(err) = permit.check() {
                return Err((
                    ErrorCode::DeviceDetached,
                    format!("无线直连许可已撤销，请核对已出纸张数：{err}"),
                    Some(frame),
                    true,
                ));
            }
            return Ok(frame);
        }

        let step = if !saw_active && started.elapsed() < SNMP_POLL_START_WINDOW {
            SNMP_POLL_START
        } else {
            SNMP_POLL_STEADY
        };
        let remaining = deadline.saturating_duration_since(Instant::now());
        if !remaining.is_zero()
            && let Err(err) = permit.sleep_guarded(step.min(remaining)).await
        {
            return Err((
                ErrorCode::DeviceDetached,
                format!("无线直连许可已撤销，请核对已出纸张数：{err}"),
                last_frame,
                true,
            ));
        }
    }
}

fn validate_family_pre_start(
    family: BrotherWifiFamily,
    status: &BrotherRawStatus,
    catalog: &AgentCatalog,
    dispatch: &JobDispatch,
    is_pvc_tube_job: bool,
) -> Result<(), (bool, ErrorCode, &'static str)> {
    match family {
        BrotherWifiFamily::Pt => {
            match refine_brother_by_status(catalog, status.series_code, status.model_code) {
                Some(m)
                    if m.adapter == "brother_raster"
                        && m.model.eq_ignore_ascii_case(&dispatch.model) => {}
                _ => return Err((false, ErrorCode::ModelMismatch, "设备型号与所选机型不符")),
            }
            if status.has_error() {
                return Err((false, ErrorCode::DeviceErrorState, "设备处于异常状态"));
            }
            if status.is_busy_phase() {
                return Err((true, ErrorCode::DeviceBusyExternal, "设备忙碌"));
            }
            if let Some(msg) = status.pt_media_precheck_error(is_pvc_tube_job) {
                return Err((false, ErrorCode::DeviceErrorState, msg));
            }
            if let Some(ExpectedMedia::Brother(exp)) = &dispatch.expected_media
                && !status.matches_expected_media(exp)
            {
                return Err((false, ErrorCode::MediaChanged, "装载耗材已变化"));
            }
            Ok(())
        }
        BrotherWifiFamily::Ql => {
            if status.series_code != QL_SERIES_CODE {
                return Err((false, ErrorCode::ModelMismatch, "设备型号与所选机型不符"));
            }
            if status.country_code != 0x30 {
                return Err((false, ErrorCode::DeviceIoError, "设备状态数据无效"));
            }
            match refine_brother_by_status(catalog, status.series_code, status.model_code) {
                Some(m)
                    if m.adapter == "brother_ql"
                        && m.model.eq_ignore_ascii_case(&dispatch.model) => {}
                _ => return Err((false, ErrorCode::ModelMismatch, "设备型号与所选机型不符")),
            }
            if status.has_ql_fatal_error() {
                return Err((false, ErrorCode::DeviceErrorState, "设备处于异常状态"));
            }
            if status.is_ql_busy() {
                return Err((true, ErrorCode::DeviceBusyExternal, "设备忙碌"));
            }
            if status.media_type == 0x00 {
                return Err((false, ErrorCode::DeviceErrorState, "未装标签卷"));
            }
            match status.ql_media_kind() {
                None => return Err((false, ErrorCode::DeviceErrorState, "未识别标签卷")),
                Some(kind) if kind.is_dt() && !status.ql_supports_dt_media() => {
                    return Err((false, ErrorCode::DeviceErrorState, "不支持该标签规格"));
                }
                Some(_) => {}
            }
            if let Some(ExpectedMedia::BrotherQl(exp)) = &dispatch.expected_media {
                if !status.matches_expected_ql_roll(exp) {
                    return Err((false, ErrorCode::MediaChanged, "装载耗材已变化"));
                }
                if exp.require_two_color_detected && !status.ql_is_two_color_roll() {
                    return Err((false, ErrorCode::MediaChanged, "未装黑红卷"));
                }
            }
            Ok(())
        }
        BrotherWifiFamily::Ql2 => {
            if status.series_code != QL2_SERIES_CODE {
                return Err((false, ErrorCode::ModelMismatch, "设备型号与所选机型不符"));
            }
            if status.country_code != 0x30 {
                return Err((false, ErrorCode::DeviceIoError, "设备状态数据无效"));
            }
            match refine_brother_by_status(catalog, status.series_code, status.model_code) {
                Some(m)
                    if m.adapter == "brother_ql2"
                        && m.model.eq_ignore_ascii_case(&dispatch.model) => {}
                _ => return Err((false, ErrorCode::ModelMismatch, "设备型号与所选机型不符")),
            }
            if status.has_ql2_fatal_error() {
                return Err((false, ErrorCode::DeviceErrorState, "设备处于异常状态"));
            }
            if status.is_ql2_busy() {
                return Err((true, ErrorCode::DeviceBusyExternal, "设备忙碌"));
            }
            if status.media_type == 0x00 {
                return Err((false, ErrorCode::DeviceErrorState, "未装标签卷"));
            }
            if status.ql2_media_kind().is_none() {
                return Err((false, ErrorCode::DeviceErrorState, "未识别标签卷"));
            }
            if let Some(ExpectedMedia::BrotherQl2(exp)) = &dispatch.expected_media {
                if !status.matches_expected_ql2_roll(exp) {
                    return Err((false, ErrorCode::MediaChanged, "装载耗材已变化"));
                }
                if exp.require_two_color
                    && status.text_color != 0x00
                    && !status.ql2_is_two_color_roll()
                {
                    return Err((false, ErrorCode::MediaChanged, "未装黑红卷"));
                }
                if let Some(expected_color) = exp.expected_color_mode_code
                    && status.text_color != expected_color
                {
                    return Err((false, ErrorCode::MediaChanged, "装载耗材已变化"));
                }
                if exp.require_mode9 && !status.ql2_supports_mode9() {
                    return Err((false, ErrorCode::DeviceErrorState, "设备不支持当前压缩模式"));
                }
            }
            Ok(())
        }
        BrotherWifiFamily::TdRj => {
            if !matches!(status.series_code, TD_SERIES_CODE | RJ_SERIES_CODE) {
                return Err((false, ErrorCode::ModelMismatch, "设备型号与所选机型不符"));
            }
            let matched =
                match refine_brother_by_status(catalog, status.series_code, status.model_code) {
                    Some(m)
                        if m.adapter == "brother_tdrj"
                            && m.model.eq_ignore_ascii_case(&dispatch.model) =>
                    {
                        m
                    }
                    _ => return Err((false, ErrorCode::ModelMismatch, "设备型号与所选机型不符")),
                };
            let valid_country = status.country_code == 0x30
                || (matched.protocol_family.as_deref() == Some("td-g-modern")
                    && matches!(status.country_code, 0x31 | 0x32));
            if !valid_country {
                return Err((false, ErrorCode::DeviceIoError, "设备状态数据无效"));
            }
            if let Some(ExpectedMedia::BrotherTdRj(exp)) = &dispatch.expected_media
                && !status.matches_expected_tdrj(exp)
            {
                return Err((false, ErrorCode::ModelMismatch, "设备型号与所选机型不符"));
            }
            if status.has_tdrj_fatal_error() {
                return Err((false, ErrorCode::DeviceErrorState, "设备处于异常状态"));
            }
            if status.is_tdrj_busy() {
                return Err((true, ErrorCode::DeviceBusyExternal, "设备忙碌"));
            }
            Ok(())
        }
    }
}
