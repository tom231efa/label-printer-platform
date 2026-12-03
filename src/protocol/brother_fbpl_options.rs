//! Print options, media specifications, and model-capability validation for Brother FBPL jobs.
//!
//! Persistent printer settings (`DIRECTION`, `SET CUTTER`, `SET PARTIAL_CUTTER`, `SET PEEL`,
//! `SET TEAR`) are emitted explicitly in every job header so no job depends on prior device NVRAM
//! state (FBPL Command Reference v14, pp. 15, 192-194, 199, 201).

use super::models::{FbplModelSpec, FbplSpeed};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};

/// Platform ceiling on copies per FBPL job (hardware `PRINT` accepts up to 999,999,999).
pub const MAX_COPIES: u16 = 1000;
/// Maximum gap or black-mark height confirmed across all 23 models (1 inch = 25.4 mm; FBPL v14 pp. 6, 11).
pub const MAX_GAP_OR_BLINE_001MM: u32 = 2540;
/// Minimum non-zero label width accepted by the encoder (1.00 mm).
pub const MIN_LABEL_WIDTH_001MM: u32 = 100;

/// Exact fixed-point dimension formatted without floating-point rounding drift.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "unit", content = "value", rename_all = "snake_case")]
pub enum FbplLength {
    /// Millimetres in 0.01 mm units (for example, `5080` = `50.8 mm`, `300` = `3 mm`).
    MmHundredths(u32),
    /// Inches in 0.01 in units (for example, `400` = `4`, `12` = `0.12`).
    InchHundredths(u32),
}

impl FbplLength {
    /// Constructs a metric length from whole millimetres.
    pub const fn mm(mm: u32) -> Self {
        Self::MmHundredths(mm * 100)
    }

    /// Constructs a metric length from tenths of a millimetre (for example, `1057` -> `105.7 mm`).
    pub const fn mm_tenths(tenths: u32) -> Self {
        Self::MmHundredths(tenths * 10)
    }

    /// Constructs an imperial length from hundredths of an inch (for example, `400` -> `4` in).
    pub const fn inches_hundredths(hundredths: u32) -> Self {
        Self::InchHundredths(hundredths)
    }

    /// Converts to 0.01 mm units (exact for metric; rounded to nearest 0.01 mm for inches).
    pub const fn to_mm_hundredths(self) -> u32 {
        match self {
            Self::MmHundredths(v) => v,
            Self::InchHundredths(v) => (v * 254 + 5) / 10,
        }
    }

    /// Formats the FBPL numeric token including required metric space before `mm`
    /// (FBPL Command Reference v14, pp. 5-6, 11).
    pub fn format_fbpl(self) -> String {
        match self {
            Self::MmHundredths(v) => format!("{} mm", format_hundredths(v)),
            Self::InchHundredths(v) => format_hundredths(v),
        }
    }
}

fn format_hundredths(value: u32) -> String {
    let whole = value / 100;
    let frac = value % 100;
    if frac == 0 {
        whole.to_string()
    } else if frac.is_multiple_of(10) {
        format!("{whole}.{}", frac / 10)
    } else {
        format!("{whole}.{frac:02}")
    }
}

/// Label media dimensions for `SIZE w,h`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FbplLabelSize {
    pub width: FbplLength,
    pub length: FbplLength,
}

impl FbplLabelSize {
    /// Creates a metric label size from whole millimetres.
    pub const fn mm(width_mm: u32, length_mm: u32) -> Self {
        Self {
            width: FbplLength::mm(width_mm),
            length: FbplLength::mm(length_mm),
        }
    }

    /// Creates a metric label size from 0.01 mm units.
    pub const fn mm_hundredths(width_001mm: u32, length_001mm: u32) -> Self {
        Self {
            width: FbplLength::MmHundredths(width_001mm),
            length: FbplLength::MmHundredths(length_001mm),
        }
    }

    /// Creates an inch label size from 0.01 inch units.
    pub const fn inches_hundredths(width_001in: u32, length_001in: u32) -> Self {
        Self {
            width: FbplLength::InchHundredths(width_001in),
            length: FbplLength::InchHundredths(length_001in),
        }
    }

    /// Label width in dots using FBPL dot pitch (FBPL Command Reference v14, p. 3).
    pub const fn width_dots(self, spec: &FbplModelSpec) -> u32 {
        match self.width {
            FbplLength::MmHundredths(v) => spec.mm_hundredths_to_dots(v),
            FbplLength::InchHundredths(v) => (v * spec.resolution_dpi as u32) / 100,
        }
    }

    /// Label length in dots using FBPL dot pitch (FBPL Command Reference v14, p. 3).
    pub const fn length_dots(self, spec: &FbplModelSpec) -> u32 {
        match self.length {
            FbplLength::MmHundredths(v) => spec.mm_hundredths_to_dots(v),
            FbplLength::InchHundredths(v) => (v * spec.resolution_dpi as u32) / 100,
        }
    }
}

/// Media sensing mode (`GAP` / `BLINE` / `GAP 0,0`; FBPL Command Reference v14, pp. 6-7, 11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FbplMediaMode {
    /// Continuous roll (`GAP 0,0`).
    Continuous,
    /// Die-cut labels separated by a transmissive gap (`GAP m,n`).
    Gap { gap: FbplLength, offset: FbplLength },
    /// Labels separated by a reflective black mark (`BLINE m,n`).
    BlackMark {
        height: FbplLength,
        offset: FbplLength,
    },
}

/// Print feed orientation (`DIRECTION n[,m]`; FBPL Command Reference v14, p. 15).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FbplDirection {
    /// `DIRECTION 0,{mirror}`
    #[default]
    Normal,
    /// `DIRECTION 1,{mirror}` (180 degrees)
    Rotated180,
}

impl FbplDirection {
    pub const fn code(self) -> u8 {
        match self {
            Self::Normal => 0,
            Self::Rotated180 => 1,
        }
    }
}

/// Direct thermal vs. thermal transfer selection (`SET RIBBON`; FBPL Command Reference v14, p. 207).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FbplThermalMode {
    /// Direct thermal printing (no ribbon; emits `SET RIBBON OFF` on dual-mode printers).
    #[default]
    DirectThermal,
    /// Thermal transfer printing with ribbon (emits `SET RIBBON ON`; rejected on direct-thermal-only models).
    ThermalTransfer,
}

/// Cutter schedule for `SET CUTTER` and `SET PARTIAL_CUTTER` (FBPL Command Reference v14, pp. 192-193).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "pieces", rename_all = "snake_case")]
pub enum FbplCutSchedule {
    /// Cut after every printed label (`SET CUTTER 1`).
    EachLabel,
    /// Cut once at the end of a single `PRINT` batch (`SET CUTTER BATCH`).
    AfterBatch,
    /// Cut once after every `n` labels (`1 <= n <= 65535`) within a single `PRINT` batch.
    EveryN(u16),
}

impl FbplCutSchedule {
    pub fn format_fbpl(self) -> String {
        match self {
            Self::EachLabel => "1".to_owned(),
            Self::AfterBatch => "BATCH".to_owned(),
            Self::EveryN(n) => n.to_string(),
        }
    }
}

/// Post-print hardware handling (`SET TEAR` / `SET PEEL` / `SET CUTTER` / `SET PARTIAL_CUTTER`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum FbplPostPrint {
    /// Feed finished label to tear-off bar (`SET TEAR ON`; disables cutter and peeler on TD-4T/TJ).
    #[default]
    TearOn,
    /// Stop at print head without feeding to tear bar (`SET TEAR OFF`).
    TearOff,
    /// Self-peeling mode (`SET PEEL ON`; requires optional peeler on TD-4T/TJ, unsupported on RJ).
    Peel,
    /// Full cutter (`SET CUTTER ...`; requires optional cutter on TD-4T/TJ, unsupported on RJ).
    FullCutter {
        schedule: FbplCutSchedule,
        /// Optional `SET BACK ON/OFF` emitted right after `SET CUTTER` (FBPL v14 p. 194).
        backfeed_after_cut: Option<bool>,
    },
    /// Partial cutter (`SET PARTIAL_CUTTER ...`; confirmed on TD-4T series only per Appendix A p. 297).
    PartialCutter { schedule: FbplCutSchedule },
}

/// Print quality mode confirmed only for RJ-2035B/2055WB/3035B/3055WB (FBPL v14 p. 272).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FbplPrintQuality {
    Draft,
    Standard,
    Optimum,
}

impl FbplPrintQuality {
    pub const fn as_fbpl_str(self) -> &'static str {
        match self {
            Self::Draft => "DRAFT",
            Self::Standard => "STANDARD",
            Self::Optimum => "OPTIMUM",
        }
    }
}

/// Per-job FBPL printing options.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FbplOptions {
    pub label_size: FbplLabelSize,
    pub media_mode: FbplMediaMode,
    /// Print speed in IPS; `None` selects the model default (`4 ips`).
    pub speed: Option<FbplSpeed>,
    /// Print darkness `0..=15` (default `8`, FBPL v14 p. 14).
    pub density: u8,
    pub direction: FbplDirection,
    pub mirror: bool,
    /// Coordinate origin (`REFERENCE x,y` in dots; default `(0, 0)`).
    pub reference: (u32, u32),
    /// Top-left placement (`X,Y` in dots) of each `BITMAP` inside the label canvas.
    pub bitmap_origin: (u32, u32),
    pub thermal_mode: FbplThermalMode,
    pub post_print: FbplPostPrint,
    /// Optional mobile print quality (`SET PRINTQUALITY`, RJ-x035B/x055WB only).
    pub print_quality: Option<FbplPrintQuality>,
    /// Number of copies (`1..=1000`).
    pub copies: u16,
    /// When `pages.len() > 1` and `copies > 1`:
    /// - `false` (default): uncollated (`A,A, B,B`) via native `PRINT 1,{copies}` per page.
    /// - `true`: collated (`A,B, A,B`) by repeating the page sequence `copies` times.
    pub collate: bool,
    /// Marks that the loaded roll contains RFID tags (disallows cutter and peeler per Appendix A).
    pub rfid_media: bool,
}

impl FbplOptions {
    /// Creates sensible default options for a given label size and continuous/gap/black-mark mode.
    pub const fn new(label_size: FbplLabelSize, media_mode: FbplMediaMode) -> Self {
        Self {
            label_size,
            media_mode,
            speed: None,
            density: 8,
            direction: FbplDirection::Normal,
            mirror: false,
            reference: (0, 0),
            bitmap_origin: (0, 0),
            thermal_mode: FbplThermalMode::DirectThermal,
            post_print: FbplPostPrint::TearOn,
            print_quality: None,
            copies: 1,
            collate: false,
            rfid_media: false,
        }
    }

    /// Resolves the print speed for `spec`, validating against the official SPEED table.
    pub fn resolved_speed(&self, spec: &FbplModelSpec) -> Result<FbplSpeed> {
        let speed = self.speed.unwrap_or(spec.default_speed);
        ensure!(spec.supports_speed(speed), "该机型不支持此打印速度");
        Ok(speed)
    }

    /// Validates all option fields against `spec` and the planned number of `PRINT` commands.
    pub fn validate(&self, spec: &FbplModelSpec, print_commands: usize) -> Result<()> {
        ensure!((1..=MAX_COPIES).contains(&self.copies), "份数须在1到1000内");
        ensure!(
            self.density >= spec.density_range.0 && self.density <= spec.density_range.1,
            "打印浓度须在0到15内"
        );
        let _ = self.resolved_speed(spec)?;

        // Label width and length validation (strictly respecting confirmed ceilings).
        let width_001mm = self.label_size.width.to_mm_hundredths();
        let length_001mm = self.label_size.length.to_mm_hundredths();
        ensure!(width_001mm >= MIN_LABEL_WIDTH_001MM, "标签宽度超出范围");
        if width_001mm > spec.confirmed_width_ceiling_001mm {
            if spec.max_print_width_001mm.is_none() {
                bail!("超已确认打印宽度");
            }
            bail!("标签宽度超出范围");
        }
        ensure!(
            length_001mm >= spec.min_length_001mm && length_001mm <= spec.max_length_001mm,
            "标签长度超出范围"
        );
        ensure!(
            self.label_size.width_dots(spec) > 0 && self.label_size.length_dots(spec) > 0,
            "标签尺寸超出范围"
        );

        // Media sensor validation.
        match self.media_mode {
            FbplMediaMode::Continuous => {}
            FbplMediaMode::Gap { gap, offset } => {
                ensure!(spec.hardware.standard_gap_sensor, "该机型无间隙传感器");
                let gap_001mm = gap.to_mm_hundredths();
                let off_001mm = offset.to_mm_hundredths();
                ensure!(
                    gap_001mm > 0 && gap_001mm <= MAX_GAP_OR_BLINE_001MM,
                    "间隙尺寸超出范围"
                );
                ensure!(off_001mm <= length_001mm, "偏移超出标签长度");
            }
            FbplMediaMode::BlackMark { height, offset } => {
                ensure!(spec.hardware.black_mark_sensor, "该机型无黑标传感器");
                let mark_001mm = height.to_mm_hundredths();
                let off_001mm = offset.to_mm_hundredths();
                ensure!(
                    mark_001mm > 0 && mark_001mm <= MAX_GAP_OR_BLINE_001MM,
                    "黑标尺寸超出范围"
                );
                ensure!(off_001mm <= length_001mm, "偏移超出标签长度");
            }
        }

        // Thermal transfer validation.
        if self.thermal_mode == FbplThermalMode::ThermalTransfer {
            ensure!(spec.hardware.thermal_transfer, "该机型不支持热转印");
        }

        // RFID media flag validation.
        if self.rfid_media {
            ensure!(spec.hardware.rfid, "该机型不支持RFID");
        }

        // Print quality (mobile RJ-x035B/x055WB only).
        if self.print_quality.is_some() {
            ensure!(spec.commands.set_printquality, "该机型不支持打印品质设置");
        }

        // Post-print cutter / peeler / tear validation.
        match self.post_print {
            FbplPostPrint::TearOn | FbplPostPrint::TearOff => {
                ensure!(spec.hardware.tear_off, "该机型不支持撕纸设置");
            }
            FbplPostPrint::Peel => {
                ensure!(spec.hardware.optional_peeler, "该机型不支持剥离");
                ensure!(!self.rfid_media, "RFID 标签禁用剥离");
            }
            FbplPostPrint::FullCutter {
                schedule,
                backfeed_after_cut,
            } => {
                ensure!(spec.hardware.optional_cutter, "该机型不支持切刀");
                ensure!(!self.rfid_media, "RFID 标签禁用切刀");
                if backfeed_after_cut.is_some() {
                    ensure!(spec.hardware.backfeed_control, "该机型不支持回退控制");
                }
                validate_cut_schedule(schedule, print_commands)?;
            }
            FbplPostPrint::PartialCutter { schedule } => {
                ensure!(spec.hardware.optional_partial_cutter, "该机型不支持半切");
                ensure!(!self.rfid_media, "RFID 标签禁用切刀");
                validate_cut_schedule(schedule, print_commands)?;
            }
        }

        Ok(())
    }
}

fn validate_cut_schedule(schedule: FbplCutSchedule, print_commands: usize) -> Result<()> {
    match schedule {
        FbplCutSchedule::EachLabel => Ok(()),
        FbplCutSchedule::AfterBatch => {
            ensure!(print_commands <= 1, "多张不支持任务末切刀");
            Ok(())
        }
        FbplCutSchedule::EveryN(n) => {
            ensure!(n >= 1, "间隔切割张数无效");
            if n > 1 {
                ensure!(print_commands <= 1, "多张不支持间隔切割");
            }
            Ok(())
        }
    }
}
