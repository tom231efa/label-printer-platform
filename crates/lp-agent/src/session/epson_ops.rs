//! Epson LabelWorks USB maintenance operations: tape feed (`+`) and persistent device settings
//! (`U`/`f`/`w`/`CF;`/`CR;` over Bulk OUT/IN with 4096-byte read buffer reassembly).

use crate::{
    session::{
        DeviceManager, encode_b64,
        epson::{epson_ownership, read_epson_status, soft_reset_and_wait_port},
        map_usb_error, settings_err, tape_feed_err,
    },
    usb::{UsbDeviceHandle, bulk_write_all},
};
use lp_agent_proto::{
    DeviceSettingsOp, DeviceSettingsRequest, DeviceSettingsResult, DeviceTapeFeedRequest,
    DeviceTapeFeedResult, EpsonEp0Recipient, EpsonRawStatus, EpsonStatusLayoutKind, ErrorCode,
    SettingValue, SettingWriteOutcome,
};
use std::time::Duration;
use tokio::time::Instant;

const OPERATION_SEND: [u8; 7] = *b"\x1b{\x04+\x00+}";
const OPERATION_SEND_AND_CUT: [u8; 7] = *b"\x1b{\x04+\x01,}";
const SETTING_SESSION_START: [u8; 7] = [0x1B, b'{', 0x04, b'U', 0x01, 0x56, b'}'];
const SETTING_SESSION_END: [u8; 7] = [0x1B, b'{', 0x04, b'U', 0x00, 0x55, b'}'];
const SETTING_WRITE_PREFIX: [u8; 6] = [0x1B, b'{', 0x03, b'w', b'w', b'}'];
const SETTINGS_BULK_READ_BUF: usize = 4096;
const MAX_SETTING_REPLY_BODY: usize = 0x100;

/// Allowlisted Epson persistent setting items (`item_id -> inclusive max wire value`).
const fn allowed_setting_max(item_id: u16) -> Option<u8> {
    match item_id {
        0x1011 => Some(6), // Half-cut depth (0..=6)
        0x1009 => Some(3), // Auto power-off timer (0..=3)
        _ => None,
    }
}

pub(crate) async fn execute_tape_feed(
    manager: &DeviceManager,
    req: &DeviceTapeFeedRequest,
) -> DeviceTapeFeedResult {
    if EpsonStatusLayoutKind::from_length(req.status_length).is_none() {
        return tape_feed_err(
            &req.device_key,
            ErrorCode::InvalidRequest,
            "无效的状态长度配置",
        );
    }
    let mut handle = match manager.backend().open_exclusive(&req.device_key).await {
        Ok(h) => h,
        Err(err) => return tape_feed_err(&req.device_key, map_usb_error(&err), err.to_string()),
    };
    let result = execute_tape_feed_open(manager, handle.as_mut(), req).await;
    let _ = handle.close().await;
    result
}

async fn execute_tape_feed_open(
    manager: &DeviceManager,
    handle: &mut dyn UsbDeviceHandle,
    req: &DeviceTapeFeedRequest,
) -> DeviceTapeFeedResult {
    let cfg = manager.config();
    let recipient = req.ep0_recipient.unwrap_or(cfg.default_ep0_recipient);
    let timeout = cfg.default_probe_timeout;

    let (raw, initial) =
        match read_epson_status(handle, req.status_length, recipient, timeout).await {
            Ok(res) => res,
            Err((code, msg)) => return tape_feed_err(&req.device_key, code, msg),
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
        if let Err((code, msg, _)) = epson_ownership(handle, 0x02, recipient, timeout).await {
            return tape_feed_err(&req.device_key, code, msg);
        }
        ownership_held = true;
        if let Err((code, msg, _)) = epson_ownership(handle, 0x04, recipient, timeout).await {
            let _ = epson_ownership(handle, 0x03, recipient, timeout).await;
            return tape_feed_err(&req.device_key, code, msg);
        }
    }

    let body_res: Result<Vec<u8>, (ErrorCode, String)> = async {
        soft_reset_and_wait_port(
            handle,
            Duration::from_secs(10),
            cfg.epson_port_poll_interval,
        )
        .await
        .map_err(|e| (map_usb_error(&e), e.to_string()))?;

        let (_, before) = read_epson_status(handle, req.status_length, recipient, timeout).await?;
        validate_feed_status(&before, req.cut).map_err(|(c, m)| (c, m.to_owned()))?;

        let cmd = if req.cut {
            &OPERATION_SEND_AND_CUT
        } else {
            &OPERATION_SEND
        };
        bulk_write_all(handle, cmd, timeout)
            .await
            .map_err(|e| (map_usb_error(&e), e.to_string()))?;

        let deadline = Instant::now() + cfg.epson_feed_timeout;
        let mut saw_motion = false;
        loop {
            if Instant::now() >= deadline {
                return Err((ErrorCode::DeviceTimeout, "进带确认超时".into()));
            }
            let (raw_now, st) =
                read_epson_status(handle, req.status_length, recipient, timeout).await?;
            if st.has_error() {
                return Err((ErrorCode::DeviceErrorState, "进带期间设备异常".into()));
            }
            if st.is_feed_moving() {
                saw_motion = true;
            }
            if saw_motion && st.is_idle() {
                return Ok(raw_now);
            }
            tokio::time::sleep(cfg.epson_poll_fast).await;
        }
    }
    .await;

    let release_res = if ownership_held {
        epson_ownership(handle, 0x03, recipient, timeout).await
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
        (Err((code, msg)), _) => tape_feed_err(&req.device_key, code, msg),
        (Ok(_), Err((code, msg, _))) => {
            tape_feed_err(&req.device_key, code, format!("释放占锁失败：{msg}"))
        }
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

pub(crate) async fn execute_device_settings(
    manager: &DeviceManager,
    req: &DeviceSettingsRequest,
) -> DeviceSettingsResult {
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

    let mut handle = match manager.backend().open_exclusive(&req.device_key).await {
        Ok(h) => h,
        Err(err) => return settings_err(&req.device_key, map_usb_error(&err), err.to_string()),
    };
    let result = execute_device_settings_open(manager, handle.as_mut(), req).await;
    let _ = handle.close().await;
    result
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

async fn execute_device_settings_open(
    manager: &DeviceManager,
    handle: &mut dyn UsbDeviceHandle,
    req: &DeviceSettingsRequest,
) -> DeviceSettingsResult {
    let cfg = manager.config();
    let recipient = req.ep0_recipient.unwrap_or(cfg.default_ep0_recipient);
    let io_timeout = cfg.epson_settings_io_timeout;

    let (_, initial) =
        match read_epson_status(handle, req.status_length, recipient, io_timeout).await {
            Ok(res) => res,
            Err((code, msg)) => return settings_err(&req.device_key, code, msg),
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
        if let Err((code, msg, _)) = epson_ownership(handle, 0x02, recipient, io_timeout).await {
            return settings_err(&req.device_key, code, msg);
        }
        ownership_held = true;
    }

    let mut read_buf = Vec::with_capacity(SETTINGS_BULK_READ_BUF);
    let mut values = Vec::new();
    let mut writes = Vec::new();

    let session_body: Result<(), (ErrorCode, String)> = async {
        bulk_write_all(handle, &SETTING_SESSION_START, io_timeout)
            .await
            .map_err(|e| (map_usb_error(&e), e.to_string()))?;

        match &req.op {
            DeviceSettingsOp::Read { items } => {
                for &item_id in items {
                    let val =
                        exchange_setting_read(handle, &mut read_buf, item_id, io_timeout).await?;
                    values.push(SettingValue {
                        item_id,
                        value: val,
                    });
                }
            }
            DeviceSettingsOp::Write { changes } => {
                for ch in changes {
                    let prev = exchange_setting_read(handle, &mut read_buf, ch.item_id, io_timeout)
                        .await?;
                    exchange_setting_write(handle, &mut read_buf, ch.item_id, ch.value, io_timeout)
                        .await?;
                    let readback =
                        exchange_setting_read(handle, &mut read_buf, ch.item_id, io_timeout)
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

    let end_res = bulk_write_all(handle, &SETTING_SESSION_END, io_timeout)
        .await
        .map_err(|e| (map_usb_error(&e), e.to_string()));
    let idle_res = if end_res.is_ok() {
        wait_epson_idle(
            handle,
            req.status_length,
            recipient,
            cfg.epson_settings_idle_timeout,
            cfg.epson_poll_fast,
            io_timeout,
        )
        .await
    } else {
        Err((ErrorCode::DeviceIoError, "结束设置会话失败".into()))
    };

    let release_res = if ownership_held {
        epson_ownership(handle, 0x03, recipient, io_timeout).await
    } else {
        Ok(())
    };

    if let Err((code, msg)) = session_body {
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
        Err((code, msg)) => return settings_err(&req.device_key, code, msg),
    };
    if let Err((code, msg, _)) = release_res {
        return settings_err(&req.device_key, code, format!("释放占锁失败：{msg}"));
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

async fn wait_epson_idle(
    handle: &mut dyn UsbDeviceHandle,
    status_length: u8,
    recipient: EpsonEp0Recipient,
    timeout: Duration,
    poll_interval: Duration,
    io_timeout: Duration,
) -> Result<Vec<u8>, (ErrorCode, String)> {
    let deadline = Instant::now() + timeout;
    loop {
        let (raw, status) = read_epson_status(handle, status_length, recipient, io_timeout).await?;
        if status.has_error() {
            return Err((ErrorCode::DeviceErrorState, "设置后设备异常".into()));
        }
        if status.is_idle() {
            return Ok(raw);
        }
        if Instant::now() >= deadline {
            return Err((ErrorCode::DeviceTimeout, "等待设备空闲超时".into()));
        }
        tokio::time::sleep(poll_interval).await;
    }
}

async fn exchange_setting_read(
    handle: &mut dyn UsbDeviceHandle,
    read_buf: &mut Vec<u8>,
    item_id: u16,
    timeout: Duration,
) -> Result<u8, (ErrorCode, String)> {
    let req = encode_setting_read(item_id);
    bulk_write_all(handle, &req, timeout)
        .await
        .map_err(|e| (map_usb_error(&e), e.to_string()))?;
    let frame = read_bulk_setting_frame(handle, read_buf, b"CF;", timeout).await?;
    decode_setting_read_reply(item_id, &frame)
}

async fn exchange_setting_write(
    handle: &mut dyn UsbDeviceHandle,
    read_buf: &mut Vec<u8>,
    item_id: u16,
    value: u8,
    timeout: Duration,
) -> Result<(), (ErrorCode, String)> {
    let record = encode_setting_write_record(item_id, value);
    bulk_write_all(handle, &SETTING_WRITE_PREFIX, timeout)
        .await
        .map_err(|e| (map_usb_error(&e), e.to_string()))?;
    bulk_write_all(handle, &record, timeout)
        .await
        .map_err(|e| (map_usb_error(&e), e.to_string()))?;
    let frame = read_bulk_setting_frame(handle, read_buf, b"CR;", timeout).await?;
    decode_setting_write_reply(item_id, &frame)
}

async fn read_bulk_setting_frame(
    handle: &mut dyn UsbDeviceHandle,
    buf: &mut Vec<u8>,
    expected_prefix: &[u8; 3],
    timeout: Duration,
) -> Result<Vec<u8>, (ErrorCode, String)> {
    let deadline = Instant::now() + timeout;
    loop {
        if buf.len() >= 5 {
            if &buf[..3] != expected_prefix {
                return Err((ErrorCode::DeviceIoError, "设备设置响应格式异常".into()));
            }
            let body_len = usize::from(u16::from_le_bytes([buf[3], buf[4]]));
            if !(1..=MAX_SETTING_REPLY_BODY).contains(&body_len) {
                return Err((ErrorCode::DeviceIoError, "设备设置响应长度异常".into()));
            }
            let frame_len = 5 + body_len;
            if buf.len() >= frame_len {
                let frame = buf.drain(..frame_len).collect();
                return Ok(frame);
            }
        }
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err((ErrorCode::DeviceTimeout, "读取设备设置超时".into()));
        };
        let chunk = handle
            .bulk_read(SETTINGS_BULK_READ_BUF, remaining)
            .await
            .map_err(|e| (map_usb_error(&e), e.to_string()))?;
        if !chunk.is_empty() {
            buf.extend_from_slice(&chunk);
        }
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
    let res = u16::from_le_bytes([frame[9], frame[10]]);
    if res != 0 {
        return Err((ErrorCode::DeviceErrorState, "设备拒绝写入设置".into()));
    }
    Ok(())
}
