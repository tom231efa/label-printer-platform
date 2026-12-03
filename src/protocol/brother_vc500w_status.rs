//! Pure `/status.xml` decoder, loaded-roll matcher, readiness/error evaluation, and two-phase
//! print completion state machine for Brother VC-500W.
//!
//! Zero socket or I/O dependencies. All status enums, readiness rules, and stale-`SUCCESS`
//! prevention follow official application behavior.
pub use super::config::{
    Vc500wConfig, Vc500wMediaFeature, Vc500wMediaModeInfo, Vc500wResolvedMode, Vc500wWireCutMode,
    Vc500wWirePrintMode, parse_config_response, parse_config_xml,
};
use super::{
    models::{VC500W_LOW_MEDIA_WARNING_INCHES, Vc500wRoll, find_roll_by_cassette_type},
    xml::{
        MAX_READ_PAYLOAD_BYTES, parse_f32_field, parse_u32_field, parse_xml_fields,
        split_read_response,
    },
};
use crate::protocol::device_state::{DeviceState, StatusIssue, StatusSeverity};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

const MAX_RECORDED_UNKNOWN_FIELDS: usize = 64;

/// Top-level `<print_state>` values parsed from `/status.xml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Vc500wPrinterState {
    NoInit,
    Idle,
    Busy,
    Error,
    PowerOff,
    Reboot,
    Unknown(String),
}

impl Vc500wPrinterState {
    pub fn parse(raw: &str) -> Self {
        match raw {
            "NO_INIT" => Self::NoInit,
            "IDLE" => Self::Idle,
            "BUSY" => Self::Busy,
            "ERROR" => Self::Error,
            "POWEROFF" => Self::PowerOff,
            "REBOOT" => Self::Reboot,
            other => Self::Unknown(other.to_owned()),
        }
    }
}

/// Job stage values parsed from `<print_job_stage>` in `/status.xml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Vc500wJobStage {
    PreparingPrint,
    Printing,
    Idle,
    ReadyForPrint,
    Preheating,
    Cooldown,
    ReadyForCut,
    Success,
    Cleaning,
    Unknown(String),
}

impl Vc500wJobStage {
    pub fn parse(raw: &str) -> Self {
        match raw {
            "PREPARING PRINT" => Self::PreparingPrint,
            "PRINTING" => Self::Printing,
            "IDLE" => Self::Idle,
            "READY FOR PRINT" => Self::ReadyForPrint,
            "PREHEATING" => Self::Preheating,
            "COOLDOWN" => Self::Cooldown,
            "READY_FOR_CUT" => Self::ReadyForCut,
            "SUCCESS" => Self::Success,
            "CLEANING" => Self::Cleaning,
            other => Self::Unknown(other.to_owned()),
        }
    }
}

/// Job error values parsed from `<print_job_error>` in `/status.xml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Vc500wJobError {
    Unknown(String),
    None,
    NoMedia,
    Jam,
    EjectJam,
    DoorOpen,
    BadCassette,
    SequenceError,
}

impl Vc500wJobError {
    pub fn parse(raw: &str) -> Self {
        match raw {
            "NONE" => Self::None,
            "NO MEDIA" => Self::NoMedia,
            "JAM" => Self::Jam,
            "EJECT JAM" => Self::EjectJam,
            "DOOR OPEN" => Self::DoorOpen,
            "BAD CASSETTE" => Self::BadCassette,
            "SEQUENCE ERROR" => Self::SequenceError,
            other => Self::Unknown(other.to_owned()),
        }
    }
}

/// Parsed fields of `/status.xml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Vc500wStatus {
    pub state: Vc500wPrinterState,
    pub job_stage: Vc500wJobStage,
    pub job_error: Vc500wJobError,
    /// Estimated remaining roll length in inches (soft warning only; never hard-blocks printing).
    pub remain_inches: Option<f32>,
    pub print_line: Option<u32>,
    pub print_num: Option<u32>,
    /// Extra unrecognized XML leaf element names safely skipped during parsing.
    pub unknown_elements: Vec<String>,
}

impl Default for Vc500wStatus {
    fn default() -> Self {
        Self {
            state: Vc500wPrinterState::Unknown("UNKNOWN".to_owned()),
            job_stage: Vc500wJobStage::Unknown("UNKNOWN".to_owned()),
            job_error: Vc500wJobError::Unknown("UNKNOWN".to_owned()),
            remain_inches: None,
            print_line: None,
            print_num: None,
            unknown_elements: Vec::new(),
        }
    }
}

impl Vc500wStatus {
    /// Exact readiness formula from official application behavior:
    /// `print_state == IDLE && (print_job_stage == SUCCESS || print_job_stage == READY FOR PRINT)`.
    pub const fn is_ready_to_print(&self) -> bool {
        matches!(self.state, Vc500wPrinterState::Idle)
            && matches!(
                self.job_stage,
                Vc500wJobStage::Success | Vc500wJobStage::ReadyForPrint
            )
    }

    /// True when `<remain>` is present and at or below the official 1-inch warning threshold.
    pub fn is_low_media(&self) -> bool {
        self.remain_inches
            .is_some_and(|remain| remain <= VC500W_LOW_MEDIA_WARNING_INCHES)
    }
}

/// Official runtime classification derived from `/status.xml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Vc500wRuntimeState {
    Unknown,
    Idle,
    Busy,
    Printing,
    Success,
    ReadyForCut,
    Cleaning,
    Preheating,
    Cooldown,
    PowerOff,
    Reboot,
    NoInit,
    NoMedia,
    Jam,
    EjectJam,
    DoorOpen,
    BadCassette,
    SequenceError,
    OtherError,
}

impl Vc500wRuntimeState {
    /// Mirrors the official non-error predicate for completion polling:
    /// `Unknown | Idle | Busy | Printing | Success | ReadyForCut`.
    pub const fn is_non_error(self) -> bool {
        matches!(
            self,
            Self::Unknown
                | Self::Idle
                | Self::Busy
                | Self::Printing
                | Self::Success
                | Self::ReadyForCut
        )
    }

    /// Fatal device error that aborts immediately without entering recovery wait.
    ///
    /// Note: per official application behavior, `DOOR OPEN` falls into the fatal branch and
    /// aborts rather than waiting in the 300 s recovery loop; we preserve its distinct variant
    /// so user-facing diagnostics clearly report "舱盖未关".
    pub const fn is_fatal_error(self) -> bool {
        matches!(self, Self::OtherError | Self::DoorOpen)
    }

    /// Concise Simplified Chinese user-facing status/error label (<= 15 chars).
    pub const fn label(self) -> &'static str {
        match self {
            Self::Idle | Self::Success => "就绪",
            Self::Busy => "设备忙碌",
            Self::Printing => "打印中",
            Self::ReadyForCut => "请滑动切刀裁切",
            Self::Cleaning => "设备清洁中",
            Self::Preheating => "设备预热中",
            Self::Cooldown => "冷却中",
            Self::PowerOff => "设备已关机",
            Self::Reboot => "设备重启中",
            Self::NoInit => "设备初始化中",
            Self::NoMedia => "未装标签卷",
            Self::Jam => "标签卡纸",
            Self::EjectJam => "出纸口卡纸",
            Self::DoorOpen => "舱盖未关",
            Self::BadCassette => "无法识别标签卷",
            Self::SequenceError => "请等待当前操作完成",
            Self::OtherError => "设备报错，无法打印",
            Self::Unknown => "设备状态未知",
        }
    }
}

/// Decoded description of the currently loaded CZ roll (combines `/config.xml` and `/status.xml`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Vc500wLoadedRoll {
    pub cassette_type: Option<String>,
    pub part_number: Option<String>,
    pub nominal_width_mm: Option<u8>,
    pub inch_value: Option<f32>,
    pub reported_width_inches: Option<f32>,
    pub cassette_sn: Option<String>,
    pub media_id: Option<String>,
    /// First 9 characters of `media_id`, matching official cassette history tracking.
    pub media_id_prefix: Option<String>,
    pub media_length_initial: Option<u32>,
    pub remain_inches: Option<f32>,
    pub low_media_warning: bool,
    pub present: bool,
    pub supported: bool,
    pub display_name: String,
}

/// Combined answer to "what roll is loaded, can it print right now, and what error occurred".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Vc500wStatusSummary {
    pub loaded_roll: Vc500wLoadedRoll,
    pub can_print: bool,
    pub runtime_state: Vc500wRuntimeState,
    pub device_state: DeviceState,
    pub crossweb_dpi: Option<u32>,
    pub modes: Vec<Vc500wMediaModeInfo>,
    pub remain_inches: Option<f32>,
    pub low_media_warning: bool,
}

/// Parses a complete framed `<read>` response for `/status.xml` (ACK header + separator + body).
pub fn parse_status_response(framed_bytes: &[u8]) -> Result<Vc500wStatus> {
    let frame = split_read_response(framed_bytes)?;
    parse_status_xml(frame.body)
}

/// Parses raw `/status.xml` body bytes (must have root `<status>`).
pub fn parse_status_xml(xml_bytes: &[u8]) -> Result<Vc500wStatus> {
    let fields = parse_xml_fields(xml_bytes, "status", MAX_READ_PAYLOAD_BYTES)?;
    let mut status = Vc500wStatus::default();
    let mut recognized_count = 0_usize;

    for field in fields {
        let mut known = true;
        let val = field.value.as_str();
        match field.name.as_str() {
            "print_state" if !val.is_empty() => status.state = Vc500wPrinterState::parse(val),
            "print_job_stage" if !val.is_empty() => {
                status.job_stage = Vc500wJobStage::parse(val);
            }
            "print_job_error" if !val.is_empty() => {
                status.job_error = Vc500wJobError::parse(val);
            }
            "remain" if !val.is_empty() => {
                let remain = parse_f32_field(val)?;
                ensure!(remain >= 0.0, "设备状态响应无效");
                status.remain_inches = Some(remain);
            }
            "print_line" if !val.is_empty() => status.print_line = Some(parse_u32_field(val)?),
            "print_num" if !val.is_empty() => status.print_num = Some(parse_u32_field(val)?),
            "print_state" | "print_job_stage" | "print_job_error" | "remain" | "print_line"
            | "print_num" => {}
            _ => {
                known = false;
                if status.unknown_elements.len() < MAX_RECORDED_UNKNOWN_FIELDS {
                    status.unknown_elements.push(field.name);
                }
            }
        }
        if known {
            recognized_count += 1;
        }
    }

    ensure!(recognized_count > 0, "设备状态响应无效");
    Ok(status)
}

/// Classifies `/status.xml` into a single runtime state following official status rules.
pub fn classify_runtime_state(status: &Vc500wStatus) -> Vc500wRuntimeState {
    match status.state {
        Vc500wPrinterState::PowerOff => Vc500wRuntimeState::PowerOff,
        Vc500wPrinterState::Reboot => Vc500wRuntimeState::Reboot,
        Vc500wPrinterState::NoInit => Vc500wRuntimeState::NoInit,
        Vc500wPrinterState::Error => match status.job_error {
            Vc500wJobError::NoMedia => Vc500wRuntimeState::NoMedia,
            Vc500wJobError::Jam => Vc500wRuntimeState::Jam,
            Vc500wJobError::EjectJam => Vc500wRuntimeState::EjectJam,
            Vc500wJobError::DoorOpen => Vc500wRuntimeState::DoorOpen,
            Vc500wJobError::BadCassette => Vc500wRuntimeState::BadCassette,
            Vc500wJobError::SequenceError => Vc500wRuntimeState::SequenceError,
            Vc500wJobError::None | Vc500wJobError::Unknown(_) => Vc500wRuntimeState::OtherError,
        },
        Vc500wPrinterState::Idle | Vc500wPrinterState::Busy => match status.job_stage {
            Vc500wJobStage::Preheating => Vc500wRuntimeState::Preheating,
            Vc500wJobStage::Cooldown => Vc500wRuntimeState::Cooldown,
            Vc500wJobStage::ReadyForCut => Vc500wRuntimeState::ReadyForCut,
            Vc500wJobStage::Printing => Vc500wRuntimeState::Printing,
            Vc500wJobStage::Success => Vc500wRuntimeState::Success,
            Vc500wJobStage::Cleaning => Vc500wRuntimeState::Cleaning,
            Vc500wJobStage::Idle => {
                if matches!(status.state, Vc500wPrinterState::Idle) {
                    // Official app maps IDLE + IDLE directly to NoMedia.
                    Vc500wRuntimeState::NoMedia
                } else {
                    Vc500wRuntimeState::Busy
                }
            }
            Vc500wJobStage::PreparingPrint
            | Vc500wJobStage::ReadyForPrint
            | Vc500wJobStage::Unknown(_) => {
                if matches!(status.state, Vc500wPrinterState::Idle) {
                    Vc500wRuntimeState::Idle
                } else {
                    Vc500wRuntimeState::Busy
                }
            }
        },
        Vc500wPrinterState::Unknown(_) => Vc500wRuntimeState::Unknown,
    }
}

/// Decodes loaded roll details from `/config.xml` and optional `/status.xml`.
pub fn decode_loaded_roll(
    config: Option<&Vc500wConfig>,
    status: Option<&Vc500wStatus>,
) -> Vc500wLoadedRoll {
    let remain_inches = status.and_then(|s| s.remain_inches);
    let low_media_warning = status.is_some_and(Vc500wStatus::is_low_media);
    let Some(cfg) = config else {
        return Vc500wLoadedRoll {
            cassette_type: None,
            part_number: None,
            nominal_width_mm: None,
            inch_value: None,
            reported_width_inches: None,
            cassette_sn: None,
            media_id: None,
            media_id_prefix: None,
            media_length_initial: None,
            remain_inches,
            low_media_warning,
            present: false,
            supported: false,
            display_name: "未知标签卷".to_owned(),
        };
    };

    let media = &cfg.media_feature;
    let cassette_type = media
        .cassette_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let media_id = (!media.media_id.trim().is_empty()).then(|| media.media_id.clone());
    let media_id_prefix = media_id.as_deref().map(|id| id.chars().take(9).collect());

    let Some(raw_type) = cassette_type.as_deref() else {
        return Vc500wLoadedRoll {
            cassette_type: None,
            part_number: None,
            nominal_width_mm: None,
            inch_value: None,
            reported_width_inches: media.width_inches,
            cassette_sn: media.cassette_sn.clone(),
            media_id,
            media_id_prefix,
            media_length_initial: media.media_length_initial,
            remain_inches,
            low_media_warning,
            present: false,
            supported: false,
            display_name: "未装标签卷".to_owned(),
        };
    };

    if let Some(roll) = find_roll_by_cassette_type(raw_type) {
        Vc500wLoadedRoll {
            cassette_type: Some(raw_type.to_owned()),
            part_number: Some(roll.part_number.to_owned()),
            nominal_width_mm: Some(roll.nominal_width_mm),
            inch_value: Some(roll.inch_value),
            reported_width_inches: media.width_inches,
            cassette_sn: media.cassette_sn.clone(),
            media_id,
            media_id_prefix,
            media_length_initial: media.media_length_initial,
            remain_inches,
            low_media_warning,
            present: true,
            supported: true,
            display_name: roll.display_name(),
        }
    } else {
        Vc500wLoadedRoll {
            cassette_type: Some(raw_type.to_owned()),
            part_number: None,
            nominal_width_mm: None,
            inch_value: None,
            reported_width_inches: media.width_inches,
            cassette_sn: media.cassette_sn.clone(),
            media_id,
            media_id_prefix,
            media_length_initial: media.media_length_initial,
            remain_inches,
            low_media_warning,
            present: true,
            supported: false,
            display_name: "不支持的标签卷规格".to_owned(),
        }
    }
}

/// Evaluates `/status.xml` (and optional `/config.xml`) into the platform's [`DeviceState`].
pub fn evaluate(status: &Vc500wStatus, config: Option<&Vc500wConfig>) -> DeviceState {
    let runtime = classify_runtime_state(status);

    match runtime {
        Vc500wRuntimeState::PowerOff => {
            return stopped_state("power_off", "设备已关机", "请开启设备电源", "power_off");
        }
        Vc500wRuntimeState::NoMedia => {
            return stopped_state("no_media", "未装标签卷", "请装入标签卷", "no_media");
        }
        Vc500wRuntimeState::Jam => {
            return stopped_state("jam", "标签卡纸", "请清理卡住的标签", "paper_jam");
        }
        Vc500wRuntimeState::EjectJam => {
            return stopped_state("eject_jam", "出纸口卡纸", "请取出出纸口标签", "paper_jam");
        }
        Vc500wRuntimeState::DoorOpen => {
            return stopped_state("door_open", "舱盖未关", "请关好舱盖", "cover_open");
        }
        Vc500wRuntimeState::BadCassette => {
            return stopped_state(
                "bad_cassette",
                "无法识别标签卷",
                "请重新安装原装标签卷",
                "media_mismatch",
            );
        }
        Vc500wRuntimeState::SequenceError => {
            return busy_state(
                "sequence_error",
                "请等待当前操作完成",
                "请等待设备完成当前任务",
                "device_busy",
            );
        }
        Vc500wRuntimeState::OtherError => {
            return stopped_state(
                "device_error",
                "设备报错，无法打印",
                "请检查设备状态",
                "hardware_fault",
            );
        }
        Vc500wRuntimeState::Cleaning => {
            return busy_state("cleaning", "设备清洁中", "请等待清洁完成", "device_busy");
        }
        Vc500wRuntimeState::Preheating => {
            return busy_state("preheating", "设备预热中", "请等待设备预热", "device_busy");
        }
        Vc500wRuntimeState::Cooldown => {
            return busy_state("cooldown", "冷却中", "请等待打印头冷却", "overheat");
        }
        Vc500wRuntimeState::ReadyForCut => {
            return busy_state(
                "ready_for_cut",
                "请滑动切刀裁切",
                "请滑动机身切刀面板裁切标签",
                "device_wait_action",
            );
        }
        Vc500wRuntimeState::Printing => {
            return busy_state(
                "printing",
                "打印中",
                "请等待当前标签打印完成",
                "device_busy",
            );
        }
        Vc500wRuntimeState::Busy => {
            let label = if status.job_stage == Vc500wJobStage::PreparingPrint {
                "正在准备打印"
            } else {
                "设备忙碌"
            };
            return busy_state("busy", label, "请等待设备空闲", "device_busy");
        }
        Vc500wRuntimeState::Reboot => {
            return busy_state("reboot", "设备重启中", "请等待设备重启完成", "device_busy");
        }
        Vc500wRuntimeState::NoInit => {
            return busy_state(
                "no_init",
                "设备初始化中",
                "请等待设备初始化完成",
                "device_busy",
            );
        }
        Vc500wRuntimeState::Unknown => {
            eprintln!("brother_vc500w unknown print_state: {:?}", status.state);
            return unknown_state(
                "status_unknown",
                "设备状态未知",
                "请检查设备连接",
                "unknown_state",
            );
        }
        Vc500wRuntimeState::Idle | Vc500wRuntimeState::Success => {
            if !status.is_ready_to_print() {
                if status.job_stage == Vc500wJobStage::PreparingPrint {
                    return busy_state(
                        "preparing_print",
                        "正在准备打印",
                        "请等待设备完成准备",
                        "device_busy",
                    );
                }
                eprintln!("brother_vc500w unknown job_stage: {:?}", status.job_stage);
                return unknown_state(
                    "stage_unknown",
                    "设备状态未知",
                    "请检查设备状态",
                    "unknown_state",
                );
            }
        }
    }

    // Status is IDLE + (SUCCESS | READY FOR PRINT); cross-check cassette presence in /config.xml.
    if let Some(cfg) = config {
        let roll = decode_loaded_roll(Some(cfg), Some(status));
        if !roll.present {
            return stopped_state("no_media", "未装标签卷", "请装入标签卷", "no_media");
        }
        if !roll.supported {
            return stopped_state(
                "unsupported_roll",
                "不支持的标签卷规格",
                "请更换支持的标签卷",
                "media_mismatch",
            );
        }
    }

    // Low remaining length is a soft warning only — never blocks printing.
    if status.is_low_media() {
        return DeviceState {
            category: "ready".to_owned(),
            label: "就绪".to_owned(),
            severity: StatusSeverity::Warn,
            blocking: false,
            recoverable_busy: false,
            issues: vec![StatusIssue::with_category(
                "low_media",
                "剩余耗材不足",
                StatusSeverity::Warn,
                "余量低，请备卷",
                "media_low",
            )],
        };
    }

    DeviceState::ready()
}

/// Produces a complete status summary answering what roll is loaded, whether printing can start,
/// and what error or warning applies.
pub fn summarize(status: &Vc500wStatus, config: Option<&Vc500wConfig>) -> Vc500wStatusSummary {
    let loaded_roll = decode_loaded_roll(config, Some(status));
    let runtime_state = classify_runtime_state(status);
    let device_state = evaluate(status, config);
    let can_print = !device_state.blocking && status.is_ready_to_print();
    Vc500wStatusSummary {
        loaded_roll,
        can_print,
        runtime_state,
        device_state,
        crossweb_dpi: config.and_then(|c| (c.crossweb_dpi > 0).then_some(c.crossweb_dpi)),
        modes: config.map_or_else(Vec::new, |c| c.media_modes.clone()),
        remain_inches: status.remain_inches,
        low_media_warning: status.is_low_media(),
    }
}

/// Checks whether the printer is immediately ready to accept a print job.
pub fn check_ready(status: &Vc500wStatus, config: Option<&Vc500wConfig>) -> Result<()> {
    let state = evaluate(status, config);
    ensure!(!state.blocking, "{}", state.short_error());
    Ok(())
}

/// Checks whether the printer is ready and loaded with `expected_roll`.
pub fn check_ready_for(
    status: &Vc500wStatus,
    config: &Vc500wConfig,
    expected_roll: &Vc500wRoll,
) -> Result<()> {
    check_ready(status, Some(config))?;
    let loaded = config.loaded_roll().context("未装标签卷")?;
    ensure!(
        loaded.cassette_type == expected_roll.cassette_type,
        "装载标签卷与所选宽度不符"
    );
    Ok(())
}

/// Two-phase completion state tracked after sending one physical label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vc500wPrintPhase {
    /// Before the current label's pixel payload has been acknowledged.
    Idle,
    /// Pixel payload sent and second `<code>0</code>` ACK received; must observe
    /// `PREPARING PRINT` or `PRINTING` before accepting `SUCCESS` / `READY_FOR_CUT`.
    DataSent,
    /// Active printing (`PREPARING PRINT` or `PRINTING`) observed for the current label.
    Printing,
}

/// Decision emitted by [`Vc500wCompletionTracker::observe`] for one `/status.xml` poll.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vc500wCompletionStep {
    /// Continue polling at completion cadence.
    Continue,
    /// Current physical label is confirmed complete.
    Completed,
    /// Printer returned to `READY FOR PRINT` before confirming completion.
    ReturnedToReadyForPrint,
    /// Recoverable error or thermal/media wait condition encountered.
    RecoverableError(Vc500wRuntimeState),
    /// Fatal error (`OtherError` / `DoorOpen`); abort immediately.
    FatalError(Vc500wRuntimeState),
}

/// Pure two-phase completion tracker matching official application behavior to prevent a stale
/// `SUCCESS` from the previous label from being misread as completion of the current label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Vc500wCompletionTracker {
    pub phase: Vc500wPrintPhase,
}

impl Default for Vc500wCompletionTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl Vc500wCompletionTracker {
    pub const fn new() -> Self {
        Self {
            phase: Vc500wPrintPhase::Idle,
        }
    }

    /// Marks that the current label's `<print>` XML + RGB payload received its second `<code>0</code>` ACK.
    pub fn mark_data_sent(&mut self) {
        self.phase = Vc500wPrintPhase::DataSent;
    }

    /// Advances `DataSent -> Printing` if active printing is observed during error recovery polling.
    pub fn observe_during_recovery(&mut self, status: &Vc500wStatus) -> Vc500wRuntimeState {
        let runtime = classify_runtime_state(status);
        if self.phase == Vc500wPrintPhase::DataSent
            && (runtime == Vc500wRuntimeState::Printing
                || status.job_stage == Vc500wJobStage::PreparingPrint)
        {
            self.phase = Vc500wPrintPhase::Printing;
        }
        runtime
    }

    /// Processes one `/status.xml` sample during post-send completion polling.
    pub fn observe(
        &mut self,
        status: &Vc500wStatus,
        from_error_resolve: bool,
    ) -> Vc500wCompletionStep {
        let runtime = classify_runtime_state(status);
        if runtime.is_fatal_error() {
            return Vc500wCompletionStep::FatalError(runtime);
        }
        if !runtime.is_non_error() {
            return Vc500wCompletionStep::RecoverableError(runtime);
        }
        if status.job_stage == Vc500wJobStage::ReadyForPrint {
            return Vc500wCompletionStep::ReturnedToReadyForPrint;
        }
        if self.phase == Vc500wPrintPhase::DataSent
            && (runtime == Vc500wRuntimeState::Printing
                || status.job_stage == Vc500wJobStage::PreparingPrint)
        {
            self.phase = Vc500wPrintPhase::Printing;
            return Vc500wCompletionStep::Continue;
        }
        if (self.phase == Vc500wPrintPhase::Printing || from_error_resolve)
            && matches!(
                runtime,
                Vc500wRuntimeState::Success | Vc500wRuntimeState::ReadyForCut
            )
        {
            return Vc500wCompletionStep::Completed;
        }
        Vc500wCompletionStep::Continue
    }
}

fn stopped_state(code: &str, label: &str, action: &str, category: &'static str) -> DeviceState {
    DeviceState {
        category: "stopped".to_owned(),
        label: label.to_owned(),
        severity: StatusSeverity::Error,
        blocking: true,
        recoverable_busy: false,
        issues: vec![StatusIssue::with_category(
            code,
            label,
            StatusSeverity::Error,
            action,
            category,
        )],
    }
}

fn busy_state(code: &str, label: &str, action: &str, category: &'static str) -> DeviceState {
    DeviceState {
        category: "busy".to_owned(),
        label: label.to_owned(),
        severity: StatusSeverity::Info,
        blocking: true,
        recoverable_busy: true,
        issues: vec![StatusIssue::with_category(
            code,
            label,
            StatusSeverity::Info,
            action,
            category,
        )],
    }
}

fn unknown_state(code: &str, label: &str, action: &str, category: &'static str) -> DeviceState {
    DeviceState {
        category: "unknown".to_owned(),
        label: label.to_owned(),
        severity: StatusSeverity::Warn,
        blocking: true,
        recoverable_busy: false,
        issues: vec![StatusIssue::with_category(
            code,
            label,
            StatusSeverity::Warn,
            action,
            category,
        )],
    }
}
