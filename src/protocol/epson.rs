//! Epson LabelWorks models of the model table.
//! UDP 9100 TPRT control/status, TCP 9100 raster; socket writes are not completion.
use crate::models::{self, Epson, Model};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{net::UdpSocket, time::timeout};

#[path = "epson_options.rs"]
pub mod options;
pub use options::{
    EncodedGroup, EncodedJob, PlannedJob, encode_pages, encode_pages_with_status, plan_pages,
    plan_pages_with_leading, plan_pages_with_status, plan_pages_with_status_and_leading,
};
use options::{EpsonOptions, MediaConstraints};
#[path = "epson_feed.rs"]
mod feed;
#[path = "epson_frames.rs"]
pub mod frames;
pub use feed::{FeedError, FeedOutcome, tape_feed};
#[path = "epson_settings.rs"]
mod settings;
pub use settings::{
    DeviceSettings, ReadSettingsOutcome, SettingWriteResult, SettingsError, WriteSettingsOutcome,
    read_settings, write_setting, write_settings,
};
#[path = "epson_status.rs"]
pub mod status;
#[path = "epson_status_decode.rs"]
pub mod status_decode;
pub use status_decode::{
    bdc_st2_frame_len, parse_status_8b, parse_status_12b, parse_status_20_78, parse_status_22b,
    parse_status_ascii_bdc_st, parse_status_bdc_st2, parse_status_for_model,
};
#[path = "epson_transfer.rs"]
mod transfer;
use super::device_state::{ObservedUpdate, PrintFailure};
use transfer::print_owned;

const IO_TIMEOUT: Duration = Duration::from_secs(3);
const COMPLETION_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_PNG_BYTES: usize = 8 * 1024 * 1024;
const MAX_LENGTH_MM: u32 = 1000; // Platform limit, no truncation.
const ADAPTER: &str = "epson_labelworks";
const JOB_PREFIX: &[u8] = b"\x1b{\x03@@}\x1b{\x07{\x00\x00ST\x22}";
const PRINT_END: &[u8] = b"\x1b{\x03@@}";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EpsonStatus {
    pub model: String,
    pub media_width_mm: Option<u8>,
    pub media_width_code: u8,
    pub media_type: u8,
    pub media_type_name: String,
    pub status: u8,
    pub error: u8,
    pub error_remain: u8,
    pub completed_pages: u16,
    pub printing_page: u16,
    pub job_id: u8,
    pub tape_color: u8,
    pub ribbon_color: u8,
    pub is_big_roll: bool,
    pub receive_buffer_bytes: u32,
    pub warning_code: u8,
    pub raw_fields: BTreeMap<String, u32>,
    pub warnings: Vec<String>,
}

impl EpsonStatus {
    /// ST/ER/ER2/WA classification from the single unified Epson status table.
    pub fn classification(&self) -> &'static str {
        status::classification(self)
    }

    /// Legacy defaults are frozen: this does not silently adopt cartridge recommendations.
    pub fn validate_ready(&self, tape_width_mm: u8) -> Result<()> {
        self.validate_ready_with_options(tape_width_mm, &EpsonOptions::default())
    }

    pub fn media_constraints(&self) -> Result<MediaConstraints> {
        MediaConstraints::from_status(self)
    }

    pub fn recommended_options(&self) -> Result<EpsonOptions> {
        EpsonOptions::from_media(self)
    }

    pub fn validate_ready_with_options(
        &self,
        tape_width_mm: u8,
        options: &EpsonOptions,
    ) -> Result<()> {
        let profile = profile(&self.model)?;
        options.validate_model(profile)?;
        status::check_ready(self)?;
        self.validate_width(tape_width_mm)?;
        options.validate_media(self)
    }

    pub(crate) fn validate_width(&self, tape_width_mm: u8) -> Result<()> {
        ensure!(
            self.media_width_mm == Some(tape_width_mm),
            "装载带宽与任务不符"
        );
        let model = profile(&self.model)?;
        let code_ok = if model.family == crate::models::EpsonFamily::L2Pro100_12b {
            matches!(self.media_width_code, 0x21..=0x23)
        } else {
            matches!(self.media_width_code, 1..=7 | 11 | 0x51..=0x57 | 0x5b)
        };
        ensure!(code_ok, "不支持当前带宽");
        printable_height(model, tape_width_mm)?;
        Ok(())
    }
}

fn entry(model: &str) -> Result<(&'static Model, &'static Epson)> {
    models::find(ADAPTER, model)
        .and_then(|entry| Some((entry, entry.epson()?)))
        .with_context(|| format!("不支持机型 {model}"))
}

/// The protocol parameters of a model of the table.
pub fn profile(model: &str) -> Result<&'static Epson> {
    Ok(entry(model)?.1)
}

fn address(endpoint: &str) -> Result<SocketAddr> {
    let url = reqwest::Url::parse(endpoint).context("设备地址格式错误")?;
    ensure!(
        url.scheme() == "tcp" && url.port() == Some(9100),
        "设备地址格式无效"
    );
    ensure!(
        url.username().is_empty() && url.password().is_none(),
        "设备地址不支持账号密码"
    );
    ensure!(
        (url.path().is_empty() || url.path() == "/")
            && url.query().is_none()
            && url.fragment().is_none(),
        "设备地址不能包含路径或参数"
    );
    let ip: Ipv4Addr = url
        .host_str()
        .context("设备地址缺少主机")?
        .parse()
        .context("请填写正确的设备地址")?;
    Ok(SocketAddr::V4(SocketAddrV4::new(ip, 9100)))
}

fn request(command: u32, id: [u8; 8]) -> [u8; 32] {
    let mut packet = [0; 32];
    packet[..4].copy_from_slice(b"TPRT");
    packet[8..12].copy_from_slice(&1_u32.to_be_bytes());
    packet[12..16].copy_from_slice(&32_u32.to_be_bytes());
    packet[16..20].copy_from_slice(&command.to_be_bytes());
    packet[24..32].copy_from_slice(&id);
    packet
}

fn response<'a>(packet: &'a [u8], command: u32, id: &[u8; 8], size: usize) -> Result<&'a [u8]> {
    ensure!(packet.len() == 32 + size, "设备响应长度异常");
    ensure!(&packet[..8] == b"tprt\0\0\0\0", "设备响应无效");
    ensure!(
        packet[8..12] == 1_u32.to_be_bytes() && packet[12..16] == 32_u32.to_be_bytes(),
        "设备响应格式不支持"
    );
    ensure!(packet[16..20] == command.to_be_bytes(), "设备响应不匹配");
    ensure!(
        packet[20..24] == (size as u32).to_be_bytes(),
        "设备响应长度异常"
    );
    ensure!(&packet[24..32] == id, "设备响应不匹配");
    Ok(&packet[32..])
}

struct Session {
    socket: UdpSocket,
    target: SocketAddr,
    id: [u8; 8],
}

impl Session {
    async fn open(target: SocketAddr) -> Result<Self> {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
            .await
            .context("无法连接设备")?;
        timeout(IO_TIMEOUT, socket.connect(target))
            .await
            .context("连接设备超时")?
            .context("无法连接设备")?;
        let SocketAddr::V4(local) = socket.local_addr().context("无法连接设备")? else {
            bail!("请填写正确的设备地址")
        };
        let mut id = [0; 8];
        id[..4].copy_from_slice(&local.ip().octets());
        // SDK uses local milliseconds since midnight; only the echoed identifier is semantic.
        let millis = (SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .context("系统时钟异常")?
            .as_millis()
            % 86_400_000) as u32;
        id[4..].copy_from_slice(&millis.to_be_bytes());
        Ok(Self { socket, target, id })
    }

    async fn query(&self, command: u32, size: usize) -> Result<Vec<u8>> {
        timeout(IO_TIMEOUT, async {
            let packet = request(command, self.id);
            ensure!(
                self.socket.send(&packet).await.context("无法连接设备")? == packet.len(),
                "发送请求失败"
            );
            let mut data = [0; 256];
            let count = self.socket.recv(&mut data).await.context("无法连接设备")?;
            Ok(response(&data[..count], command, &self.id, size)?.to_vec())
        })
        .await
        .context("设备响应超时")?
    }

    /// The model the device reports, without the vendor prefix.
    async fn name(&self) -> Result<String> {
        let data = self.query(5, 64).await?;
        let end = data[..32].iter().position(|b| *b == 0).unwrap_or(32);
        let text = std::str::from_utf8(&data[..end])
            .context("无法识别设备型号")?
            .trim();
        ensure!(
            !text.is_empty() && !text.chars().any(char::is_control),
            "无法识别设备型号"
        );
        // The second 32 bytes contain the configured device name; do not retain it.
        Ok(text.strip_prefix("EPSON ").unwrap_or(text).to_owned())
    }

    async fn status(&self, model: &str) -> Result<EpsonStatus> {
        let length = usize::from(profile(model)?.status_length);
        parse_status(model, &self.query(1, length).await?)
    }

    async fn ownership(&self, command: u32) -> Result<()> {
        let reply = self.query(command, 3).await?;
        ensure!(reply[1] == 0, "设备正被占用");
        Ok(())
    }
}

/// The model a LabelWorks printer reports, whether or not it has a native profile. Read-only: one
/// unicast UDP request, used to recognise devices while searching an address range.
pub async fn reported_model(target: SocketAddr, wait: Duration) -> Result<String> {
    timeout(wait, async { Session::open(target).await?.name().await })
        .await
        .context("设备无响应")?
}

/// Read-only: two unicast UDP requests, model and status, no reservation/reset/printing.
/// Caller must apply the configured IP allowlist and hold its per-device lock.
pub async fn probe(endpoint: &str) -> Result<EpsonStatus> {
    let session = Session::open(address(endpoint)?).await?;
    // The status length depends on the model, so the model is asked first.
    let model = session.name().await?;
    session.status(&model).await
}

fn width_mm(code: u8) -> Option<u8> {
    match code {
        1 | 0x51 => Some(6),
        2 | 0x52 => Some(9),
        3 | 0x53 => Some(12),
        4 | 0x54 => Some(18),
        5 | 0x55 | 0x11 | 0x22 => Some(24),
        6 | 0x56 | 0x12 => Some(36),
        7 | 0x57 | 0x21 => Some(50),
        11 | 0x5b => Some(4),
        0x23 => Some(100),
        _ => None,
    }
}

pub(crate) fn media_name(code: u8) -> Option<&'static str> {
    Some(match code {
        0 => "常规标签带",
        1 => "转印带",
        16 => "线缆标签带",
        17 => "索引标签带",
        64 => "盲文标签带",
        80 => "烯烃标签带",
        81 => "热敏纸",
        82 => "套管",
        83 => "PET 标签带",
        84 => "模切标签 1",
        85 => "模切标签 2",
        86 => "模切标签 3",
        87 => "模切标签 4",
        88 => "模切标签 5",
        96 => "圆形模切标签",
        97 => "椭圆模切标签",
        98 => "圆角模切标签",
        112 => "热缩管",
        113 => "热缩管 Ø3",
        114 => "热缩管 Ø5",
        115 => "热缩管 Ø6",
        116 => "热缩管 Ø10/11",
        117 => "热缩管 Ø14",
        118 => "热缩管 Ø21",
        128 => "乙烯基标签带",
        144 => "清洁带",
        145 => "设备管理标签带",
        146 => "缎带",
        147 => "磁性标签带",
        148 => "夜光标签带",
        149 => "优质纸质带",
        150 => "烫印带",
        151 => "大卷模切标签",
        _ => return None,
    })
}

/// A 20-byte status is the head of the 78-byte layout. Fields beyond a short status are left out of
/// `raw_fields`; their typed copies read 0 and are never taken as the cartridge allowing anything.
fn parse_status(model: &str, data: &[u8]) -> Result<EpsonStatus> {
    status_decode::parse_status_20_78(model, data)
}

pub fn printable_height(profile: &Epson, tape_width_mm: u8) -> Result<u32> {
    profile.printable_height(tape_width_mm).with_context(|| {
        let widths: Vec<String> = profile
            .printable_dots
            .iter()
            .map(|(width, _)| width.to_string())
            .collect();
        format!("该机型仅支持 {} mm 带宽", widths.join("、"))
    })
}

/// The longest image the platform accepts, in dots along the feed direction.
pub fn max_length_dots(profile: &Epson) -> u32 {
    MAX_LENGTH_MM * u32::from(profile.resolution_dpi) * 10 / 254
}

/// Backward-compatible one-page/default-settings encoder; advanced jobs use encode_pages.
pub fn encode_png(model: &str, payload: &[u8], tape_width_mm: u8) -> Result<Vec<u8>> {
    let mut encoded = encode_pages(
        model,
        &[payload],
        tape_width_mm,
        1,
        &EpsonOptions::default(),
    )?;
    Ok(encoded.groups.remove(0).data)
}

/// Counts the pages of one group from the reading taken before its data was sent. The device keeps its
/// page counter after a job and across the 0x101 initialization, so the counter is never assumed to be 0.
struct Completion {
    saw_motion: bool,
    expected_pages: u16,
    /// Counter value this group counts from: the baseline, or 0 once the counter restarted for this group.
    origin: u16,
    last_pages: u16,
}
impl Default for Completion {
    fn default() -> Self {
        Self::new(1, 0)
    }
}
impl Completion {
    fn new(expected_pages: u16, baseline: u16) -> Self {
        Self {
            saw_motion: false,
            expected_pages,
            origin: baseline,
            last_pages: baseline,
        }
    }
    pub(super) fn confirmed_pages(&self) -> usize {
        if self.saw_motion {
            usize::from(self.last_pages.saturating_sub(self.origin))
        } else {
            0
        }
    }
    fn observe(&mut self, status: &EpsonStatus) -> Result<bool> {
        status::check_mid_operation(status, false)?;
        if status.completed_pages < self.origin {
            // A counter that restarts with the new job falls below the baseline once, before any page of
            // this group was counted. A fall after counted progress fits neither way of counting.
            ensure!(self.last_pages == self.origin, "打印计数异常，请现场核对");
            self.origin = 0;
            self.last_pages = 0;
        }
        let printed = status.completed_pages - self.origin;
        ensure!(
            printed <= self.expected_pages,
            "打印计数超出预期，请现场核对"
        );
        if matches!(status.status, 1 | 2) {
            self.saw_motion = true;
        }
        if self.saw_motion {
            status::check_mid_operation(status, true)?;
            ensure!(
                status.completed_pages >= self.last_pages,
                "打印计数异常，请现场核对"
            );
            self.last_pages = status.completed_pages;
        }
        // Official software maps PP to copies/pages. One native group is counted in full.
        Ok(self.saw_motion && status.status == 0 && printed == self.expected_pages)
    }
}

pub(super) fn observed_update(status: &EpsonStatus) -> Option<ObservedUpdate> {
    let eval = status::evaluate(status);
    let mut cap = serde_json::to_value(status).ok()?;
    cap["device_state"] = serde_json::to_value(&eval).ok()?;
    Some(ObservedUpdate {
        status: eval.category,
        capabilities: cap,
    })
}

pub(super) fn pre_start_from_status(status: &EpsonStatus, error: anyhow::Error) -> anyhow::Error {
    let eval = status::evaluate(status);
    anyhow::Error::new(
        PrintFailure::pre_start(error.to_string(), eval.recoverable_busy)
            .with_observed(observed_update(status)),
    )
}

/// Frozen raw status keys hashed into `media_signature` for the five original networked Epson
/// models (`LW-Z5000`, `LW-Z5010`, `LW-1000P`, `OK1000P`, `LW-PX800`). Order is load-bearing.
pub(crate) const LEGACY_MEDIA_RAW_KEYS: &[&str] = &["T8O", "TS", "TO", "T8S", "T8T", "T8B"];

/// Additional raw status keys distinguishing loaded consumables on newer local-agent sub-families
/// (including Pro100 `IR` ink ribbon and `PRO_OPT` pre-cut bits) and checked by `same_media`.
pub(crate) const EXTRA_MEDIA_RAW_KEYS: &[&str] =
    &["IR", "TC", "RC", "TWS", "BR", "BTW", "BTK", "PRO_OPT"];

pub(super) fn same_media(expected: &EpsonStatus, actual: &EpsonStatus) -> Result<()> {
    ensure!(
        expected.model == actual.model
            && expected.media_width_code == actual.media_width_code
            && expected.media_type == actual.media_type,
        "装载耗材已变化，请重新预览"
    );
    for key in LEGACY_MEDIA_RAW_KEYS
        .iter()
        .chain(EXTRA_MEDIA_RAW_KEYS.iter())
    {
        ensure!(
            expected.raw_fields.get(*key) == actual.raw_fields.get(*key),
            "装载耗材已变化，请重新预览"
        );
    }
    Ok(())
}

/// Legacy wrapper keeps fixed defaults. Non-default media recommendations require a new preview,
/// and explicit cutter prohibitions cannot be bypassed by the recommendation acknowledgement.
pub async fn print(endpoint: &str, model: &str, payload: &[u8], tape_width_mm: u8) -> Result<()> {
    print_pages(
        endpoint,
        model,
        &[payload],
        tape_width_mm,
        1,
        &EpsonOptions::default(),
    )
    .await
}

/// One ownership session and one TCP connection for all ordered pages/copies/groups.
/// Caller holds the endpoint lock. Any partial/error outcome becomes needs_review, never auto-retry.
/// Callers that expanded copies/order in their immutable job plan pass copies=1 and reverse_order=false.
/// `model` is the configured model the job was prepared for.
pub async fn print_pages(
    endpoint: &str,
    model: &str,
    pages: &[&[u8]],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
) -> Result<()> {
    print_pages_at(
        address(endpoint)?,
        model,
        pages,
        tape_width_mm,
        copies,
        options,
        None,
    )
    .await
}

/// The caller supplies the material snapshot whose frozen signature was already checked.
/// Recompare at the protocol's first actual probe, before reservation or any TCP print bytes.
pub async fn print_pages_with_expected_media(
    endpoint: &str,
    model: &str,
    pages: &[&[u8]],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
    expected: &EpsonStatus,
) -> Result<()> {
    print_pages_at(
        address(endpoint)?,
        model,
        pages,
        tape_width_mm,
        copies,
        options,
        Some(expected),
    )
    .await
}

async fn print_pages_at(
    target: SocketAddr,
    model: &str,
    pages: &[&[u8]],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
    expected: Option<&EpsonStatus>,
) -> Result<()> {
    let model_profile = profile(model)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    options
        .validate(copies, pages.len())
        .and_then(|_| options.validate_model(model_profile))
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    let session = Session::open(target)
        .await
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    // The job was encoded for the configured model. Another device at this address gets no print data.
    let reported = session
        .name()
        .await
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    if reported != model {
        return Err(anyhow::Error::new(PrintFailure::pre_start(
            "设备型号与所选机型不符，未发送",
            false,
        )));
    }
    let media = session
        .status(model)
        .await
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    if let Some(expected) = expected
        && let Err(err) = same_media(expected, &media)
    {
        return Err(pre_start_from_status(&media, err));
    }
    if let Err(err) = media.validate_ready_with_options(tape_width_mm, options) {
        return Err(pre_start_from_status(&media, err));
    }
    let media_snapshot = expected.unwrap_or(&media);
    let encoded =
        encode_pages_with_status(model, pages, tape_width_mm, copies, options, media_snapshot)
            .map_err(|e| pre_start_from_status(&media, e))?;
    if let Err(err) = session.ownership(2).await.context("设备当前被占用") {
        return Err(anyhow::Error::new(PrintFailure::pre_start(
            err.to_string(),
            true,
        )));
    }
    let result = print_owned(&session, &encoded, tape_width_mm, options, media_snapshot).await;
    let release = session.ownership(3).await.context("释放设备占用失败");
    match (result, release) {
        (Err(error), _) => Err(error),
        (Ok(()), Err(error)) => {
            let pages = usize::from(encoded.total_pages);
            Err(PrintFailure::uncertain(error.to_string(), pages, pages)
                .with_transmitted(pages)
                .into())
        }
        (Ok(()), Ok(())) => Ok(()),
    }
}

#[cfg(test)]
#[path = "epson_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "epson_driver_tests.rs"]
mod driver_tests;

#[cfg(test)]
#[path = "epson_models_tests.rs"]
mod models_tests;

#[cfg(test)]
#[path = "epson_lan_tests.rs"]
mod lan_tests;
