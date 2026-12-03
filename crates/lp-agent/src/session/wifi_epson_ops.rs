//! Epson LabelWorks Wi-Fi Direct maintenance executors: tape feed (`+`) and persistent device
//! settings (`U`/`f`/`w`/`CF;`/`CR;`) over NIC-bound UDP 9100 TPRT + TCP 9100.

use crate::{
    channel::ChannelError,
    session::{
        DeviceManager, encode_b64, settings_err, tape_feed_err,
        wifi_epson::{open_epson_tprt_for_lease, read_epson_tprt_status},
    },
    wifi::{
        WifiLease,
        epson_tprt::{
            CMD_CLAIM_OWNERSHIP, CMD_CONFIRM_OWNERSHIP, CMD_RELEASE_OWNERSHIP, EPSON_TPRT_PORT,
            EpsonTprtClient,
        },
        net_socket::{
            connect_tcp_bound, read_tcp_permitted, resolve_tcp_port, write_tcp_all_flushed,
        },
        permit::WifiPermitLease,
    },
};
use lp_agent_proto::{
    DeviceSettingsOp, DeviceSettingsRequest, DeviceSettingsResult, DeviceTapeFeedRequest,
    DeviceTapeFeedResult, EpsonRawStatus, EpsonStatusLayoutKind, ErrorCode, SettingValue,
    SettingWriteOutcome,
};
use std::{net::Ipv4Addr, time::Duration};
use tokio::{net::TcpStream, time::Instant};

const OPERATION_SEND: [u8; 7] = *b"\x1b{\x04+\x00+}";
const OPERATION_SEND_AND_CUT: [u8; 7] = *b"\x1b{\x04+\x01,}";
const SETTING_SESSION_START: [u8; 7] = [0x1B, b'{', 0x04, b'U', 0x01, 0x56, b'}'];
const SETTING_SESSION_END: [u8; 7] = [0x1B, b'{', 0x04, b'U', 0x00, 0x55, b'}'];
const SETTING_WRITE_PREFIX: [u8; 6] = [0x1B, b'{', 0x03, b'w', b'w', b'}'];
const MAX_SETTING_REPLY_BODY: usize = 0x100;
const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

const fn allowed_setting_max(item_id: u16) -> Option<u8> {
    match item_id {
        0x1011 => Some(6), // Half-cut depth (0..=6)
        0x1009 => Some(3), // Auto power-off timer (0..=3)
        _ => None,
    }
}

/// Executes an Epson Wi-Fi Direct tape feed / feed-and-cut maintenance request.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_epson_tape_feed_wifi(
    manager: &DeviceManager,
    lease: &WifiLease,
    permit: &WifiPermitLease,
    fallback_ip: Option<Ipv4Addr>,
    tcp_port: u16,
    req: &DeviceTapeFeedRequest,
    link_broken: &mut bool,
) -> DeviceTapeFeedResult {
    if let Err(err) = permit.check() {
        *link_broken = true;
        return tape_feed_err(&req.device_key, err.to_error_code(), err.to_string());
    }
    if EpsonStatusLayoutKind::from_length(req.status_length).is_none() {
        return tape_feed_err(
            &req.device_key,
            ErrorCode::InvalidRequest,
            "无效的状态长度配置",
        );
    }
    let cfg = manager.config();
    let io_timeout = cfg.default_probe_timeout;

    let (target_ip, client, _model) =
        match open_epson_tprt_for_lease(lease, permit, fallback_ip, EPSON_TPRT_PORT, io_timeout)
            .await
        {
            Ok(v) => v,
            Err(err) => {
                if err.is_link_broken() {
                    *link_broken = true;
                }
                return tape_feed_err(&req.device_key, err.to_error_code(), err.to_string());
            }
        };

    let (raw, initial) = match read_epson_tprt_status(&client, req.status_length).await {
        Ok(res) => res,
        Err((code, msg, broken)) => {
            if broken {
                *link_broken = true;
            }
            return tape_feed_err(&req.device_key, code, msg);
        }
    };
    if let Err((code, msg)) = validate_feed_status(&initial, req.cut) {
        return DeviceTapeFeedResult {
            device_key: req.device_key.clone(),
            ok: false,
            error_code: Some(code),
            error_message: Some(msg.into()),
            final_raw_status_b64: Some(encode_b64(&raw)),
        };
    }

    let mut ownership_held = false;
    if req.use_ownership_lock {
        if let Err(err) = client.ownership(CMD_CLAIM_OWNERSHIP).await {
            return tape_feed_err(&req.device_key, err.to_error_code(), err.to_string());
        }
        ownership_held = true;
        if let Err(err) = client.ownership(CMD_CONFIRM_OWNERSHIP).await {
            let _ = client.ownership(CMD_RELEASE_OWNERSHIP).await;
            return tape_feed_err(&req.device_key, err.to_error_code(), err.to_string());
        }
    }

    let body_res: Result<Vec<u8>, (ErrorCode, String, bool)> = async {
        let mut tcp = connect_tcp_bound(
            lease,
            target_ip,
            resolve_tcp_port(lease, tcp_port),
            DEFAULT_CONNECT_TIMEOUT,
            permit,
        )
        .await
        .map_err(|e| {
            (
                e.to_error_code(),
                e.to_string(),
                matches!(e, ChannelError::Detached | ChannelError::Timeout),
            )
        })?;

        client
            .reset_and_wait_port(Duration::from_secs(10), cfg.epson_port_poll_interval)
            .await
            .map_err(|e| (e.to_error_code(), e.to_string(), e.is_link_broken()))?;

        let (_, before) = read_epson_tprt_status(&client, req.status_length).await?;
        validate_feed_status(&before, req.cut).map_err(|(c, m)| (c, m.to_owned(), false))?;

        let cmd = if req.cut {
            &OPERATION_SEND_AND_CUT
        } else {
            &OPERATION_SEND
        };
        write_tcp_all_flushed(&mut tcp, cmd, io_timeout, permit)
            .await
            .map_err(|e| {
                (
                    e.to_error_code(),
                    e.to_string(),
                    matches!(e, ChannelError::Detached | ChannelError::Timeout),
                )
            })?;

        let deadline = Instant::now() + cfg.epson_feed_timeout;
        let mut saw_motion = false;
        let final_raw = loop {
            if let Err(err) = permit.check() {
                return Err((ErrorCode::DeviceDetached, err.to_string(), true));
            }
            if Instant::now() >= deadline {
                return Err((ErrorCode::DeviceTimeout, "进带确认超时".into(), false));
            }
            let (raw_now, st) = read_epson_tprt_status(&client, req.status_length).await?;
            if st.has_error() {
                return Err((
                    ErrorCode::DeviceErrorState,
                    "进带期间设备异常".into(),
                    false,
                ));
            }
            if st.is_feed_moving() {
                saw_motion = true;
            }
            if saw_motion && st.is_idle() {
                break raw_now;
            }
            permit
                .sleep_guarded(cfg.epson_poll_fast)
                .await
                .map_err(|e| (ErrorCode::DeviceDetached, e.to_string(), true))?;
        };
        drop(tcp);
        Ok(final_raw)
    }
    .await;

    let release_res = if ownership_held {
        client.ownership(CMD_RELEASE_OWNERSHIP).await
    } else {
        Ok(())
    };

    match (body_res, release_res) {
        (Ok(final_raw), Ok(())) => DeviceTapeFeedResult {
            device_key: req.device_key.clone(),
            ok: true,
            error_code: None,
            error_message: None,
            final_raw_status_b64: Some(encode_b64(&final_raw)),
        },
        (Err((code, msg, broken)), _) => {
            if broken {
                *link_broken = true;
            }
            tape_feed_err(&req.device_key, code, msg)
        }
        (Ok(_), Err(err)) => {
            if err.is_link_broken() {
                *link_broken = true;
            }
            tape_feed_err(
                &req.device_key,
                err.to_error_code(),
                format!("释放占锁失败：{err}"),
            )
        }
    }
}

/// Executes an Epson Wi-Fi Direct persistent device-settings read/write (`U`/`f`/`w`/`CF;`/`CR;`).
/// Follows platform `epson_settings.rs`: NO `0x101`/`0x100` port reset and NO UDP CMD 4.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_epson_settings_wifi(
    manager: &DeviceManager,
    lease: &WifiLease,
    permit: &WifiPermitLease,
    fallback_ip: Option<Ipv4Addr>,
    tcp_port: u16,
    req: &DeviceSettingsRequest,
    link_broken: &mut bool,
) -> DeviceSettingsResult {
    if let Err(err) = permit.check() {
        *link_broken = true;
        return settings_err(&req.device_key, err.to_error_code(), err.to_string());
    }
    if EpsonStatusLayoutKind::from_length(req.status_length).is_none() {
        return settings_err(
            &req.device_key,
            ErrorCode::InvalidRequest,
            "无效的状态长度配置",
        );
    }
    if let Err((code, msg)) = validate_settings_op(&req.op) {
        return settings_err(&req.device_key, code, msg);
    }

    let cfg = manager.config();
    let io_timeout = cfg.epson_settings_io_timeout;

    let (target_ip, client, _model) =
        match open_epson_tprt_for_lease(lease, permit, fallback_ip, EPSON_TPRT_PORT, io_timeout)
            .await
        {
            Ok(v) => v,
            Err(err) => {
                if err.is_link_broken() {
                    *link_broken = true;
                }
                return settings_err(&req.device_key, err.to_error_code(), err.to_string());
            }
        };

    let (_, initial) = match read_epson_tprt_status(&client, req.status_length).await {
        Ok(res) => res,
        Err((code, msg, broken)) => {
            if broken {
                *link_broken = true;
            }
            return settings_err(&req.device_key, code, msg);
        }
    };
    if initial.has_error() {
        return settings_err(
            &req.device_key,
            ErrorCode::DeviceErrorState,
            "设备处于异常状态",
        );
    }
    if initial.is_busy() {
        return settings_err(&req.device_key, ErrorCode::DeviceBusyExternal, "设备忙碌");
    }

    let mut ownership_held = false;
    if req.use_ownership_lock {
        if let Err(err) = client.ownership(CMD_CLAIM_OWNERSHIP).await {
            return settings_err(&req.device_key, err.to_error_code(), err.to_string());
        }
        ownership_held = true;
    }

    let mut tcp = match connect_tcp_bound(
        lease,
        target_ip,
        resolve_tcp_port(lease, tcp_port),
        DEFAULT_CONNECT_TIMEOUT,
        permit,
    )
    .await
    {
        Ok(s) => s,
        Err(err) => {
            if ownership_held && permit.check().is_ok() {
                let _ = client.ownership(CMD_RELEASE_OWNERSHIP).await;
            }
            if matches!(err, ChannelError::Detached | ChannelError::Timeout) {
                *link_broken = true;
            }
            return settings_err(&req.device_key, err.to_error_code(), err.to_string());
        }
    };

    let mut read_buf = Vec::with_capacity(512);
    let mut values = Vec::new();
    let mut writes = Vec::new();

    let session_body: Result<(), (ErrorCode, String, bool)> = async {
        write_tcp_all_flushed(&mut tcp, &SETTING_SESSION_START, io_timeout, permit)
            .await
            .map_err(|e| {
                (
                    e.to_error_code(),
                    e.to_string(),
                    matches!(e, ChannelError::Detached | ChannelError::Timeout),
                )
            })?;

        match &req.op {
            DeviceSettingsOp::Read { items } => {
                for &item_id in items {
                    let val = exchange_setting_read_tcp(
                        &mut tcp,
                        &mut read_buf,
                        item_id,
                        io_timeout,
                        permit,
                    )
                    .await?;
                    values.push(SettingValue {
                        item_id,
                        value: val,
                    });
                }
            }
            DeviceSettingsOp::Write { changes } => {
                for ch in changes {
                    let prev = exchange_setting_read_tcp(
                        &mut tcp,
                        &mut read_buf,
                        ch.item_id,
                        io_timeout,
                        permit,
                    )
                    .await?;
                    exchange_setting_write_tcp(
                        &mut tcp,
                        &mut read_buf,
                        ch.item_id,
                        ch.value,
                        io_timeout,
                        permit,
                    )
                    .await?;
                    let readback = exchange_setting_read_tcp(
                        &mut tcp,
                        &mut read_buf,
                        ch.item_id,
                        io_timeout,
                        permit,
                    )
                    .await?;
                    writes.push(SettingWriteOutcome {
                        item_id: ch.item_id,
                        previous: Some(prev),
                        requested: ch.value,
                        value: readback,
                    });
                }
            }
        }
        Ok(())
    }
    .await;

    let end_res = write_tcp_all_flushed(&mut tcp, &SETTING_SESSION_END, io_timeout, permit)
        .await
        .map_err(|e| (e.to_error_code(), e.to_string()));
    let idle_res = if end_res.is_ok() {
        wait_epson_tprt_idle(
            &client,
            permit,
            req.status_length,
            cfg.epson_settings_idle_timeout,
            cfg.epson_poll_fast,
        )
        .await
    } else {
        Err((ErrorCode::DeviceIoError, "结束设置会话失败".into(), false))
    };

    // Always close TCP stream before releasing UDP ownership (CMD 3).
    drop(tcp);

    let release_res = if ownership_held {
        client.ownership(CMD_RELEASE_OWNERSHIP).await
    } else {
        Ok(())
    };

    if let Err((code, msg, broken)) = session_body {
        if broken {
            *link_broken = true;
        }
        return DeviceSettingsResult {
            device_key: req.device_key.clone(),
            ok: false,
            error_code: Some(code),
            error_message: Some(msg),
            values,
            writes,
            final_raw_status_b64: idle_res.ok().as_deref().map(encode_b64),
        };
    }
    if let Err((code, msg)) = end_res {
        return settings_err(&req.device_key, code, msg);
    }
    let final_raw = match idle_res {
        Ok(raw) => raw,
        Err((code, msg, broken)) => {
            if broken {
                *link_broken = true;
            }
            return settings_err(&req.device_key, code, msg);
        }
    };
    if let Err(err) = release_res {
        return settings_err(
            &req.device_key,
            err.to_error_code(),
            format!("释放占锁失败：{err}"),
        );
    }

    DeviceSettingsResult {
        device_key: req.device_key.clone(),
        ok: true,
        error_code: None,
        error_message: None,
        values,
        writes,
        final_raw_status_b64: Some(encode_b64(&final_raw)),
    }
}

async fn wait_epson_tprt_idle(
    client: &EpsonTprtClient,
    permit: &WifiPermitLease,
    status_length: u8,
    limit: Duration,
    poll_interval: Duration,
) -> Result<Vec<u8>, (ErrorCode, String, bool)> {
    let deadline = Instant::now() + limit;
    loop {
        if let Err(err) = permit.check() {
            return Err((ErrorCode::DeviceDetached, err.to_string(), true));
        }
        let (raw, status) = read_epson_tprt_status(client, status_length).await?;
        if status.has_error() {
            return Err((ErrorCode::DeviceErrorState, "设置后设备异常".into(), false));
        }
        if status.is_idle() {
            return Ok(raw);
        }
        if Instant::now() >= deadline {
            return Err((ErrorCode::DeviceTimeout, "等待设备空闲超时".into(), false));
        }
        permit
            .sleep_guarded(poll_interval)
            .await
            .map_err(|e| (ErrorCode::DeviceDetached, e.to_string(), true))?;
    }
}

fn validate_feed_status(
    status: &EpsonRawStatus,
    cut: bool,
) -> Result<(), (ErrorCode, &'static str)> {
    if status.has_error() {
        return Err((ErrorCode::DeviceErrorState, "设备处于异常状态"));
    }
    if status.is_busy() {
        return Err((ErrorCode::DeviceBusyExternal, "设备忙碌"));
    }
    if status.media_width_code == 0 {
        return Err((ErrorCode::DeviceErrorState, "未装标签带"));
    }
    if cut {
        let t8o = status.raw_fields.get("T8O").copied().unwrap_or(0);
        if matches!(status.media_type, 146 | 147 | 150) || (t8o & 0x20 != 0) {
            return Err((ErrorCode::UnsupportedOperation, "当前耗材禁止自动裁切"));
        }
    }
    Ok(())
}

fn validate_settings_op(op: &DeviceSettingsOp) -> Result<(), (ErrorCode, &'static str)> {
    match op {
        DeviceSettingsOp::Read { items } => {
            if items.is_empty() {
                return Err((ErrorCode::InvalidRequest, "未指定设置项"));
            }
            for &id in items {
                if allowed_setting_max(id).is_none() {
                    return Err((ErrorCode::UnsupportedOperation, "不支持该设置项"));
                }
            }
            Ok(())
        }
        DeviceSettingsOp::Write { changes } => {
            if changes.is_empty() {
                return Err((ErrorCode::InvalidRequest, "未指定写入项"));
            }
            for ch in changes {
                let Some(max) = allowed_setting_max(ch.item_id) else {
                    return Err((ErrorCode::UnsupportedOperation, "不支持该设置项"));
                };
                if ch.value > max {
                    return Err((ErrorCode::InvalidRequest, "设置值超出范围"));
                }
            }
            Ok(())
        }
    }
}

async fn exchange_setting_read_tcp(
    tcp: &mut TcpStream,
    buf: &mut Vec<u8>,
    item_id: u16,
    limit: Duration,
    permit: &WifiPermitLease,
) -> Result<u8, (ErrorCode, String, bool)> {
    let req = encode_setting_read(item_id);
    write_tcp_all_flushed(tcp, &req, limit, permit)
        .await
        .map_err(|e| {
            (
                e.to_error_code(),
                e.to_string(),
                matches!(e, ChannelError::Detached | ChannelError::Timeout),
            )
        })?;
    let frame = read_tcp_setting_frame(tcp, buf, b"CF;", limit, permit).await?;
    decode_setting_read_reply(item_id, &frame).map_err(|(c, m)| (c, m, false))
}

async fn exchange_setting_write_tcp(
    tcp: &mut TcpStream,
    buf: &mut Vec<u8>,
    item_id: u16,
    value: u8,
    limit: Duration,
    permit: &WifiPermitLease,
) -> Result<(), (ErrorCode, String, bool)> {
    let record = encode_setting_write_record(item_id, value);
    write_tcp_all_flushed(tcp, &SETTING_WRITE_PREFIX, limit, permit)
        .await
        .map_err(|e| {
            (
                e.to_error_code(),
                e.to_string(),
                matches!(e, ChannelError::Detached | ChannelError::Timeout),
            )
        })?;
    write_tcp_all_flushed(tcp, &record, limit, permit)
        .await
        .map_err(|e| {
            (
                e.to_error_code(),
                e.to_string(),
                matches!(e, ChannelError::Detached | ChannelError::Timeout),
            )
        })?;
    let frame = read_tcp_setting_frame(tcp, buf, b"CR;", limit, permit).await?;
    decode_setting_write_reply(item_id, &frame).map_err(|(c, m)| (c, m, false))
}

async fn read_tcp_setting_frame(
    tcp: &mut TcpStream,
    buf: &mut Vec<u8>,
    expected_prefix: &[u8; 3],
    limit: Duration,
    permit: &WifiPermitLease,
) -> Result<Vec<u8>, (ErrorCode, String, bool)> {
    let deadline = Instant::now() + limit;
    let mut scratch = [0u8; 512];
    loop {
        if let Err(err) = permit.check() {
            return Err((ErrorCode::DeviceDetached, err.to_string(), true));
        }
        if buf.len() >= 5 {
            if &buf[..3] != expected_prefix {
                return Err((
                    ErrorCode::DeviceIoError,
                    "设备设置响应格式异常".into(),
                    false,
                ));
            }
            let body_len = usize::from(u16::from_le_bytes([buf[3], buf[4]]));
            if !(1..=MAX_SETTING_REPLY_BODY).contains(&body_len) {
                return Err((
                    ErrorCode::DeviceIoError,
                    "设备设置响应长度异常".into(),
                    false,
                ));
            }
            let frame_len = 5 + body_len;
            if buf.len() >= frame_len {
                return Ok(buf.drain(..frame_len).collect());
            }
        }
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err((ErrorCode::DeviceTimeout, "读取设备设置超时".into(), false));
        };
        let n = read_tcp_permitted(tcp, &mut scratch, remaining, permit)
            .await
            .map_err(|ce| {
                (
                    ce.to_error_code(),
                    ce.to_string(),
                    matches!(ce, ChannelError::Detached | ChannelError::Timeout),
                )
            })?;
        buf.extend_from_slice(&scratch[..n]);
    }
}

fn record_checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0_u8, |sum, b| sum.wrapping_add(*b))
}

fn encode_setting_read(item_id: u16) -> [u8; 8] {
    let [lo, hi] = item_id.to_le_bytes();
    let cksum = b'f'.wrapping_add(lo).wrapping_add(hi);
    [0x1B, b'{', 0x05, b'f', lo, hi, cksum, b'}']
}

fn encode_setting_write_record(item_id: u16, value: u8) -> [u8; 12] {
    let [lo, hi] = item_id.to_le_bytes();
    let mut rec = [
        b'C', b'F', b';', 0x07, 0x00, b';', lo, hi, b';', value, b';', 0,
    ];
    rec[11] = record_checksum(&rec[5..11]);
    rec
}

fn decode_setting_read_reply(item_id: u16, frame: &[u8]) -> Result<u8, (ErrorCode, String)> {
    if frame.len() != 12
        || &frame[..3] != b"CF;"
        || u16::from_le_bytes([frame[3], frame[4]]) != 7
        || frame[5] != b';'
        || frame[8] != b';'
        || frame[10] != b';'
    {
        return Err((ErrorCode::DeviceIoError, "设备设置响应格式异常".into()));
    }
    if frame[11] != record_checksum(&frame[5..11]) {
        return Err((ErrorCode::DeviceIoError, "设备设置响应校验失败".into()));
    }
    if u16::from_le_bytes([frame[6], frame[7]]) != item_id {
        return Err((ErrorCode::DeviceIoError, "设备设置响应项不匹配".into()));
    }
    let val = frame[9];
    if allowed_setting_max(item_id).is_none_or(|max| val > max) {
        return Err((ErrorCode::DeviceIoError, "设备设置返回值超范围".into()));
    }
    Ok(val)
}

fn decode_setting_write_reply(item_id: u16, frame: &[u8]) -> Result<(), (ErrorCode, String)> {
    if frame.len() != 13
        || &frame[..3] != b"CR;"
        || u16::from_le_bytes([frame[3], frame[4]]) != 8
        || frame[5] != b';'
        || frame[8] != b';'
        || frame[11] != b';'
    {
        return Err((ErrorCode::DeviceIoError, "设备设置响应格式异常".into()));
    }
    if frame[12] != record_checksum(&frame[5..12]) {
        return Err((ErrorCode::DeviceIoError, "设备设置响应校验失败".into()));
    }
    if u16::from_le_bytes([frame[6], frame[7]]) != item_id {
        return Err((ErrorCode::DeviceIoError, "设备设置响应项不匹配".into()));
    }
    if u16::from_le_bytes([frame[9], frame[10]]) != 0 {
        return Err((ErrorCode::DeviceErrorState, "设备拒绝写入设置".into()));
    }
    Ok(())
}
