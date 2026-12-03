//! Shared 32-byte Brother raster `ByteChannel` primitives reused by P-touch (`brother.rs`),
//! QL (`brother_ql.rs`), and TD / RJ (`brother_tdrj.rs`) sessions.

use crate::{
    channel::{ByteChannel, ChannelError, ChannelResult, write_all},
    identify::{
        refine_brother_ble_by_status, refine_brother_bt_by_status, refine_brother_usb_by_status,
    },
    identify_wifi::refine_wifi_brother_by_status,
    session::{DeviceSlot, encode_b64, probe_err},
    state::unix_now,
};
use lp_agent_proto::{
    AgentCatalog, BrotherRawStatus, ByteRange, DeviceProbeResult, ErrorCode, RawStatusFormat,
    TransportKind, parse_brother_status,
};
use std::{sync::atomic::Ordering, time::Duration};
use tokio::time::Instant;

pub(crate) const STATUS_REQUEST: [u8; 3] = [0x1B, 0x69, 0x53];
pub(crate) const AUTO_STATUS_ENABLE: [u8; 4] = [0x1B, 0x69, 0x21, 0x00];
pub(crate) const FRAME_LEN: usize = 32;
pub(crate) const CHANNEL_READ_SIZE: usize = 64;
const MAX_STALE_DRAIN_READS: usize = 8;
const MAX_UNANSWERED_TRACKED: usize = 8;

/// Buffered reader for 32-byte Brother status frames over any [`ByteChannel`].
///
/// Handles split transfers, coalesced sticky frames, ZLP reads, and resynchronizes on the
/// `80 20 42` frame magic header.
pub(crate) struct BrotherFrameReader {
    buf: Vec<u8>,
}

impl BrotherFrameReader {
    pub(crate) fn new() -> Self {
        Self {
            buf: Vec::with_capacity(CHANNEL_READ_SIZE * 2),
        }
    }

    /// Drains any stale packets already queued in the receive FIFO before sending `ESC i S`.
    pub(crate) async fn drain_stale(
        &mut self,
        channel: &mut dyn ByteChannel,
        drain_timeout: Duration,
    ) {
        self.buf.clear();
        if drain_timeout.is_zero() {
            return;
        }
        for _ in 0..MAX_STALE_DRAIN_READS {
            match channel.read(CHANNEL_READ_SIZE, drain_timeout).await {
                Ok(chunk) if !chunk.is_empty() => continue,
                Ok(_) | Err(ChannelError::Timeout) => break,
                Err(_) => break,
            }
        }
    }

    /// Reads the next valid 32-byte Brother status frame before `deadline`.
    pub(crate) async fn next_frame(
        &mut self,
        channel: &mut dyn ByteChannel,
        deadline: Instant,
    ) -> ChannelResult<([u8; FRAME_LEN], BrotherRawStatus)> {
        loop {
            if let Some(frame) = self.extract_frame() {
                return Ok(frame);
            }
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return Err(ChannelError::Timeout);
            };
            if remaining.is_zero() {
                return Err(ChannelError::Timeout);
            }
            let chunk = channel.read(CHANNEL_READ_SIZE, remaining).await?;
            if !chunk.is_empty() {
                self.buf.extend_from_slice(&chunk);
            }
        }
    }

    /// Attempts to read one additional valid frame within a short non-blocking drain window.
    pub(crate) async fn try_next_frame(
        &mut self,
        channel: &mut dyn ByteChannel,
        timeout: Duration,
    ) -> Option<([u8; FRAME_LEN], BrotherRawStatus)> {
        if let Some(frame) = self.extract_frame() {
            return Some(frame);
        }
        if timeout.is_zero() {
            return None;
        }
        let chunk = channel.read(CHANNEL_READ_SIZE, timeout).await.ok()?;
        if chunk.is_empty() {
            return None;
        }
        self.buf.extend_from_slice(&chunk);
        self.extract_frame()
    }

    fn extract_frame(&mut self) -> Option<([u8; FRAME_LEN], BrotherRawStatus)> {
        while self.buf.len() >= FRAME_LEN {
            if self.buf[0] == 0x80 && self.buf[1] == 0x20 && self.buf[2] == 0x42 {
                let candidate: [u8; FRAME_LEN] = self.buf[..FRAME_LEN].try_into().ok()?;
                if let Ok(parsed) = parse_brother_status(&candidate) {
                    self.buf.drain(..FRAME_LEN);
                    return Some((candidate, parsed));
                }
            }
            // Resynchronize to the next magic header byte.
            if let Some(next_pos) = self.buf[1..].iter().position(|&b| b == 0x80) {
                self.buf.drain(..=next_pos);
            } else {
                self.buf.clear();
                return None;
            }
        }
        None
    }
}

/// Issues a read-only `ESC i S` request, discarding stale pre-existing or backlogged replies.
pub(crate) async fn query_status_readonly(
    channel: &mut dyn ByteChannel,
    slot: &DeviceSlot,
    timeout: Duration,
    drain_timeout: Duration,
) -> ChannelResult<([u8; FRAME_LEN], BrotherRawStatus)> {
    let mut reader = BrotherFrameReader::new();
    reader.drain_stale(channel, drain_timeout).await;

    let deadline = Instant::now() + timeout;
    write_all(channel, &STATUS_REQUEST, timeout).await?;

    let mut latest_reply: Option<([u8; FRAME_LEN], BrotherRawStatus)> = None;
    for _ in 0..32 {
        match reader.next_frame(channel, deadline).await {
            Ok((frame, status)) => {
                // Skip leftover non-reply frames (e.g. phase change / completion from prior job).
                if status.state_type != 0x00 {
                    continue;
                }
                latest_reply = Some((frame, status));
                break;
            }
            Err(ChannelError::Timeout) => {
                let prev = slot.unanswered_status.load(Ordering::Relaxed);
                if prev < MAX_UNANSWERED_TRACKED {
                    slot.unanswered_status.store(prev + 1, Ordering::Relaxed);
                }
                return Err(ChannelError::Timeout);
            }
            Err(err) => return Err(err),
        }
    }

    let Some(mut freshest) = latest_reply else {
        return Err(ChannelError::Timeout);
    };

    // If earlier `ESC i S` queries timed out while the printer was in an error state, the printer
    // may flush queued stale `state_type == 0x00` replies in a burst. Drain them and keep the last.
    let backlogged = slot.unanswered_status.swap(0, Ordering::AcqRel);
    if backlogged > 0 {
        for _ in 0..(backlogged + 2) {
            match reader.try_next_frame(channel, drain_timeout).await {
                Some((frame, status)) if status.state_type == 0x00 => {
                    freshest = (frame, status);
                }
                Some(_) => continue,
                None => break,
            }
        }
    }

    Ok(freshest)
}

/// Probes any 32-byte Brother device (`PT`, `QL`, `TD`, `RJ`) over a [`ByteChannel`].
///
/// Restricts catalog refinement to the requested [`TransportKind`] so Bluetooth Classic probing
/// only accepts Bluetooth-enabled models while USB probing resolves all 32-byte USB families.
pub(crate) async fn probe_brother_32b_channel(
    channel: &mut dyn ByteChannel,
    device_key: &str,
    catalog: &AgentCatalog,
    slot: &DeviceSlot,
    transport: TransportKind,
    timeout: Duration,
    drain_timeout: Duration,
) -> DeviceProbeResult {
    let (frame, status) = match query_status_readonly(channel, slot, timeout, drain_timeout).await {
        Ok(res) => res,
        Err(err) => return probe_err(device_key, err.to_error_code(), err.to_string()),
    };

    let matched = match transport {
        TransportKind::Usb => {
            refine_brother_usb_by_status(catalog, status.series_code, status.model_code)
        }
        TransportKind::BtClassic => {
            refine_brother_bt_by_status(catalog, status.series_code, status.model_code)
        }
        TransportKind::Ble => {
            refine_brother_ble_by_status(catalog, status.series_code, status.model_code)
        }
        TransportKind::WifiDirect => {
            refine_wifi_brother_by_status(catalog, status.series_code, status.model_code)
        }
    };
    let Some(model) = matched else {
        return DeviceProbeResult {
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
        };
    };

    DeviceProbeResult {
        device_key: device_key.to_owned(),
        ok: true,
        error_code: None,
        error_message: None,
        raw_status_b64: Some(encode_b64(&frame)),
        raw_media_chip_b64: None,
        status_format: Some(RawStatusFormat::Brother32b),
        model_hint: Some(model.model),
        series_code: Some(status.series_code),
        model_code: Some(status.model_code),
        editor_lite: false,
        observed_at: unix_now(),
    }
}

/// Validates page byte ranges against `total_pages` and `payload_len` before writing byte 0.
pub(crate) fn validate_brother_pages(
    pages: &[ByteRange],
    total_pages: usize,
    payload_len: usize,
) -> Result<(), (ErrorCode, &'static str)> {
    if pages.is_empty() || pages.len() != total_pages {
        return Err((ErrorCode::InvalidRequest, "打印计划与总张数不符"));
    }
    for range in pages {
        if range.len == 0
            || range
                .offset
                .checked_add(range.len)
                .is_none_or(|end| end > payload_len)
        {
            return Err((ErrorCode::PayloadInvalid, "打印数据范围无效"));
        }
    }
    Ok(())
}

/// Validates a single optional byte range (such as `job_trailer` or FBPL `data`).
pub(crate) fn validate_optional_range(
    range: Option<ByteRange>,
    payload_len: usize,
) -> Result<(), (ErrorCode, &'static str)> {
    if let Some(r) = range
        && (r.len == 0
            || r.offset
                .checked_add(r.len)
                .is_none_or(|end| end > payload_len))
    {
        return Err((ErrorCode::PayloadInvalid, "打印数据范围无效"));
    }
    Ok(())
}

/// Returns `true` when an encoded Brother P-touch page header selects PVC industrial tube media
/// (`ESC i z <valid> 0x12 ...` with `PI_KIND = 0x02` set).
pub(crate) fn brother_page_is_pvc_tube(page: &[u8]) -> bool {
    let mut pos = page.iter().take_while(|&&b| b == 0x00).count();
    if page.get(pos..pos + 2) == Some(&[0x1B, 0x40]) {
        pos += 2;
    }
    if page.get(pos..pos + 3) == Some(&[0x1B, 0x69, 0x61]) && pos + 4 <= page.len() {
        pos += 4;
    }
    if page.get(pos..pos + 3) == Some(&[0x1B, 0x69, 0x21]) && pos + 4 <= page.len() {
        pos += 4;
    }
    matches!(
        page.get(pos..pos + 5),
        Some(&[0x1B, 0x69, 0x7A, valid, 0x12]) if valid & 0x02 != 0
    )
}

/// Returns `true` when a Brother P-touch job's first encoded page targets PVC industrial tube.
pub(crate) fn brother_job_is_pvc_tube(pages: &[ByteRange], payload: &[u8]) -> bool {
    pages
        .first()
        .and_then(|r| payload.get(r.offset..r.offset.checked_add(r.len)?))
        .is_some_and(brother_page_is_pvc_tube)
}

/// Verifies a Brother P-touch completion frame against the starting status frame, using byte 10
/// of the starting status (not the PVC tube diameter) and re-checking tube-bay readiness for PVC
/// tube jobs — matching LAN direct completion rules.
pub(crate) fn check_brother_pt_completion(
    pre_status: &BrotherRawStatus,
    done_status: &BrotherRawStatus,
    is_pvc_tube_job: bool,
) -> Result<(), (ErrorCode, &'static str)> {
    if done_status.media_width_code != pre_status.media_width_code {
        return Err((ErrorCode::MediaChanged, "打印期间带宽变化"));
    }
    if !pre_status.same_pt_media(done_status) {
        let err = if done_status.media_type == 0x00 {
            (ErrorCode::DeviceErrorState, "未装标签带")
        } else {
            (ErrorCode::MediaChanged, "装载耗材已变化")
        };
        return Err(err);
    }
    if let Some(msg) = done_status.pt_media_precheck_error(is_pvc_tube_job) {
        return Err((ErrorCode::DeviceErrorState, msg));
    }
    Ok(())
}

/// Writes `bytes` in bounded chunks over `channel`.
pub(crate) async fn write_chunked(
    channel: &mut dyn ByteChannel,
    bytes: &[u8],
    chunk_size: usize,
    timeout: Duration,
) -> ChannelResult<()> {
    let step = chunk_size.max(64);
    for chunk in bytes.chunks(step) {
        write_all(channel, chunk, timeout).await?;
    }
    Ok(())
}

/// Sends optional command-mode switch (`ESC i a <mode>`) and automatic status enable
/// (`ESC i ! 00`) immediately after marking writing started.
pub(crate) async fn send_optional_pre_commands(
    channel: &mut dyn ByteChannel,
    switch_to_mode_byte: Option<u8>,
    send_auto_status_enable: bool,
    timeout: Duration,
) -> Result<(), (ErrorCode, &'static str)> {
    if let Some(mode) = switch_to_mode_byte {
        let cmd = [0x1B, 0x69, 0x61, mode];
        write_all(channel, &cmd, timeout)
            .await
            .map_err(|err| (err.to_error_code(), "切换打印模式失败"))?;
    }
    if send_auto_status_enable {
        write_all(channel, &AUTO_STATUS_ENABLE, timeout)
            .await
            .map_err(|err| (err.to_error_code(), "开启状态通知失败"))?;
    }
    Ok(())
}

/// Sends optional post-job trailer bytes (or fallback `ESC i a <restore_mode_byte>`) strictly
/// after all pages have been confirmed complete.
pub(crate) async fn send_optional_trailer(
    channel: &mut dyn ByteChannel,
    trailer_bytes: Option<&[u8]>,
    restore_mode_byte: Option<u8>,
    timeout: Duration,
) -> Result<(), (ErrorCode, &'static str)> {
    if let Some(bytes) = trailer_bytes {
        write_all(channel, bytes, timeout)
            .await
            .map_err(|err| (err.to_error_code(), "恢复设备模式失败"))?;
    } else if let Some(mode) = restore_mode_byte {
        let cmd = [0x1B, 0x69, 0x61, mode];
        write_all(channel, &cmd, timeout)
            .await
            .map_err(|err| (err.to_error_code(), "恢复设备模式失败"))?;
    }
    Ok(())
}
