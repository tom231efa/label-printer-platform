//! Brother TD / RJ 127-byte additional media information block (`ESC i U w 01 <127B>`).
//!
//! Layout and millimetre-to-dot rounding follow official Brother Raster Command References
//! (`TD-2000` v1.01 p.28, `TD-2300D` v1.00 p.31, `TD-4000D` v1.03 p.34, `RJ` v1.06 p.13/38)
//! and confirmed official driver behavior.
use super::{
    models::{PaperTableId, TdModernSubseries, TdRjFamily, TdRjModel},
    papers::StandardPaper,
};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};

/// Five-byte prefix of the additional media information command (`ESC i U w 01`).
pub const MEDIA_COMMAND_PREFIX: [u8; 5] = [0x1B, 0x69, 0x55, 0x77, 0x01];

/// Length of the media payload in bytes.
pub const MEDIA_BLOCK_LEN: usize = 127;

/// Total length of the complete `ESC i U w 01 <127B>` command in bytes.
pub const MEDIA_COMMAND_LEN: usize = MEDIA_COMMAND_PREFIX.len() + MEDIA_BLOCK_LEN;

/// Fixed sensor identifier stored at byte 0 of the 127-byte media block.
pub const FIXED_SENSOR_ID: u8 = 0x3F;

/// Fixed 16-byte ASCII name field width (bytes 77..=92 metric, 93..=108 imperial).
const NAME_FIELD_LEN: usize = 16;

/// Media sensing mode encoded at byte 121 of the 127-byte media block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaSensorMode {
    /// Continuous receipt / tape / linerless roll (`0x00`).
    Continuous,
    /// Die-cut labels detected by transmissive gap sensor (`0x01`).
    DieCut,
    /// Black-mark media detected by reflective mark sensor (`0x02`).
    BlackMark,
}

impl MediaSensorMode {
    pub const fn to_byte(self) -> u8 {
        match self {
            Self::Continuous => 0x00,
            Self::DieCut => 0x01,
            Self::BlackMark => 0x02,
        }
    }

    pub const fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            0x00 => Some(Self::Continuous),
            0x01 => Some(Self::DieCut),
            0x02 => Some(Self::BlackMark),
            _ => None,
        }
    }

    /// Corresponding `ESC i z` media type byte (`0x0A` continuous, `0x0B` die-cut/marked).
    pub const fn esc_i_z_media_type(self) -> u8 {
        match self {
            Self::Continuous => 0x0A,
            Self::DieCut | Self::BlackMark => 0x0B,
        }
    }
}

/// Paper-parameter input for synthesizing a 127-byte media block from physical millimetre values.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MediaBlockParams {
    pub sensor_mode: MediaSensorMode,
    pub width_mm: f64,
    /// Must be `0.0` for `Continuous`; positive for `DieCut` / `BlackMark`.
    pub length_mm: f64,
    pub top_margin_mm: f64,
    pub bottom_margin_mm: f64,
    pub left_margin_mm: f64,
    pub right_margin_mm: f64,
    /// Gap between die-cut labels in mm (`0.0` for continuous / black-mark).
    pub gap_mm: f64,
    /// Black-mark vertical offset in mm (`0.0` for continuous / die-cut).
    pub mark_offset_mm: f64,
    /// Black-mark height in mm (`0.0` for continuous / die-cut).
    pub mark_height_mm: f64,
}

/// Decoded / structured representation of all documented fields of a 127-byte media block.
///
/// Encoding and parsing form a lossless inverse pair for all valid 127-byte blocks whose reserved
/// bytes are zero.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaInfoBlock {
    pub sensor_id: u8,
    pub energy_rank: u8,
    pub width_mm: u8,
    pub length_mm: u16,
    pub roll_width_mm: u8,
    pub pin_offset_left: u16,
    pub image_area_width_dots: u16,
    pub image_area_length_dots: u16,
    pub media_id: u16,
    pub metric_name: String,
    pub imperial_name: String,
    pub label_pitch_dots: u16,
    pub top_margin_dots: u16,
    pub mark_offset_dots: u16,
    pub mark_height_dots: u16,
    pub sensor_mode: MediaSensorMode,
    pub bottom_margin_dots: u16,
    /// Raw byte 124 (preserved for lossless round-trip; always `0` when synthesized).
    pub sensor_adjust_1: i8,
    /// Raw byte 125 (preserved for lossless round-trip; always `0` when synthesized).
    pub sensor_adjust_2: i8,
    /// Raw byte 12 (legacy `td-g-4000` head division parameter; `0` on other families).
    #[serde(default)]
    pub head_divide: u8,
    /// Raw bytes 113..=114 LE (legacy `td-g-4000` mark-no-check threshold; `0` on other families).
    #[serde(default)]
    pub mark_no_check_value: u16,
    /// True when wire byte 121 must be written as `0x00` (legacy `td-g-4000` format where die-cut
    /// sensing is signaled via length + pitch while byte 121 stays `0x00`).
    #[serde(default)]
    pub wire_sensor_mode_zero: bool,
}

/// Caller-supplied media description for encoding a TD / RJ print job.
#[derive(Debug, Clone, PartialEq)]
pub enum MediaInfoInput {
    /// Synthesize a 127-byte block from a built-in standard paper entry of the target model.
    StandardPaperId(u16),
    /// Synthesize a 127-byte block from custom physical millimetre dimensions.
    Custom(MediaBlockParams),
    /// Use an explicit 127-byte official media block directly (e.g. imported official media data).
    Raw127([u8; MEDIA_BLOCK_LEN]),
    /// Use an explicit 132-byte `ESC i U w 01 <127B>` command buffer directly.
    RawCommand132([u8; MEDIA_COMMAND_LEN]),
    /// Omit `ESC i U w 01` because identical media is already registered on the printer, using the
    /// specified printable geometry for `ESC i z` and raster alignment.
    OmitUnchanged {
        sensor_mode: MediaSensorMode,
        width_mm: u8,
        length_mm: u16,
        printable_pins: u16,
        pin_offset_right: u16,
    },
}

/// Confirmed default thermal energy rank (`block[1]`) from official driver behavior.
pub const fn default_energy_rank(model: &TdRjModel, sensor_mode: MediaSensorMode) -> Option<u8> {
    match (model.family, model.modern_subseries, model.resolution_dpi) {
        (TdRjFamily::TdG2000, _, 203 | 300) => match sensor_mode {
            MediaSensorMode::Continuous => Some(4),
            MediaSensorMode::DieCut | MediaSensorMode::BlackMark => Some(5),
        },
        (TdRjFamily::TdG2000, _, _) => None,
        (TdRjFamily::TdG4000, _, 300) => Some(2),
        (TdRjFamily::TdG4000, _, _) => None,
        (TdRjFamily::TdGModern, TdModernSubseries::Td23xx, 203 | 300) => Some(10),
        (
            TdRjFamily::TdGModern,
            TdModernSubseries::Td4xxxGen1 | TdModernSubseries::Td4xxxGen2,
            203,
        ) => Some(13),
        (
            TdRjFamily::TdGModern,
            TdModernSubseries::Td4xxxGen1 | TdModernSubseries::Td4xxxGen2,
            300,
        ) => Some(10),
        (TdRjFamily::TdGModern, _, _) => None,
        (TdRjFamily::RjG, _, 203) => {
            if matches!(model.paper_table, PaperTableId::Rj40xx) {
                match sensor_mode {
                    MediaSensorMode::Continuous => Some(3),
                    MediaSensorMode::DieCut | MediaSensorMode::BlackMark => Some(6),
                }
            } else {
                match sensor_mode {
                    MediaSensorMode::Continuous => Some(4),
                    MediaSensorMode::DieCut | MediaSensorMode::BlackMark => Some(7),
                }
            }
        }
        (TdRjFamily::RjG, _, _) => None,
    }
}

/// Exact decimal half-away-from-zero rounding division matching official driver behavior:
/// for `digits > 0`, adds/subtracts `5 * 10^(digits - 1)` before truncating division by `10^digits`.
pub fn round_decimal_div(value: i64, digits: u32) -> Result<i64> {
    if digits == 0 {
        return Ok(value);
    }
    let scale = 10_i64
        .checked_pow(digits)
        .ok_or_else(|| anyhow::anyhow!("纸张参数超出范围"))?;
    let half = scale / 2;
    let adjusted = if value >= 0 {
        value.checked_add(half)
    } else {
        value.checked_sub(half)
    }
    .ok_or_else(|| anyhow::anyhow!("纸张参数超出范围"))?;
    Ok(adjusted / scale)
}

fn mm_to_dots_3(mm: f64, dpi10: i64) -> Result<i64> {
    ensure!(mm.is_finite() && mm >= 0.0, "纸张边距无效");
    let raw = (1000.0 * mm * (dpi10 as f64) / 254.0) as i64;
    round_decimal_div(raw, 3)
}

fn check_sensor_mode_supported(model: &TdRjModel, mode: MediaSensorMode) -> Result<()> {
    match mode {
        MediaSensorMode::Continuous => {
            ensure!(model.capabilities.supports_continuous, "机型不支持连续纸")
        }
        MediaSensorMode::DieCut => {
            ensure!(model.capabilities.supports_die_cut, "机型不支持模切标签")
        }
        MediaSensorMode::BlackMark => {
            ensure!(model.capabilities.supports_black_mark, "机型不支持黑标纸")
        }
    }
    Ok(())
}

fn to_u16_checked(value: i64, msg: &str) -> Result<u16> {
    u16::try_from(value).map_err(|_| anyhow::anyhow!("{msg}"))
}

fn format_metric_name(width_mm: u8, length_mm: u16, continuous: bool) -> String {
    if continuous {
        format!("{width_mm}mm")
    } else {
        format!("{width_mm}mm x {length_mm}mm")
    }
}

fn format_imperial_name(width_mm: f64, length_mm: f64, continuous: bool) -> String {
    let w_in = width_mm / 25.4;
    if continuous {
        format!("{w_in:.1}\"")
    } else {
        let l_in = length_mm / 25.4;
        format!("{w_in:.1}\" x {l_in:.1}\"")
    }
}

fn strip_rd_prefix(name: &str) -> &str {
    name.strip_prefix("RD ").unwrap_or(name)
}

/// Synthesizes a 127-byte `MediaInfoBlock` from custom millimetre parameters for `model`.
///
/// Rejects models lacking a confirmed default energy rank, unsupported sensor modes, widths
/// exceeding the model maximum, or invalid margins.
pub fn build_media_block(model: &TdRjModel, params: &MediaBlockParams) -> Result<MediaInfoBlock> {
    check_sensor_mode_supported(model, params.sensor_mode)?;
    let Some(energy_rank) = default_energy_rank(model, params.sensor_mode) else {
        bail!("请先导入纸张文件");
    };
    ensure!(
        params.width_mm.is_finite()
            && params.width_mm >= 1.0
            && params.width_mm <= model.max_width_mm() + 0.05
            && params.width_mm <= 255.0,
        "纸张宽度超出机型范围"
    );
    ensure!(
        params.length_mm.is_finite() && params.length_mm >= 0.0 && params.length_mm <= 65535.0,
        "纸张长度无效"
    );
    let continuous = params.sensor_mode == MediaSensorMode::Continuous;
    if continuous {
        ensure!(params.length_mm == 0.0, "连续纸长度须为 0");
    } else {
        ensure!(params.length_mm >= 1.0, "标签长度须大于 0");
    }
    for value in [
        params.top_margin_mm,
        params.bottom_margin_mm,
        params.left_margin_mm,
        params.right_margin_mm,
        params.gap_mm,
        params.mark_offset_mm,
        params.mark_height_mm,
    ] {
        ensure!(value.is_finite() && value >= 0.0, "纸张参数不能为负");
    }

    let dpi10 = i64::from(model.resolution_dpi) * 10;
    let w_10 = (params.width_mm * 10.0) as i64;
    let l_10 = (params.length_mm * 10.0) as i64;

    let width_dots = round_decimal_div((w_10 * dpi10) / 254, 1)?;
    let length_dots = if continuous {
        0
    } else {
        round_decimal_div((l_10 * dpi10) / 254, 1)?
    };
    let top_margin_dots = mm_to_dots_3(params.top_margin_mm, dpi10)?;
    let bottom_margin_dots = mm_to_dots_3(params.bottom_margin_mm, dpi10)?;
    let left_margin_dots = mm_to_dots_3(params.left_margin_mm, dpi10)?;
    let right_margin_dots = mm_to_dots_3(params.right_margin_mm, dpi10)?;
    let gap_dots = mm_to_dots_3(params.gap_mm, dpi10)?;

    let (mark_offset_dots, mark_height_dots) = if params.sensor_mode == MediaSensorMode::BlackMark {
        (
            mm_to_dots_3(params.mark_offset_mm, dpi10)?,
            mm_to_dots_3(params.mark_height_mm, dpi10)?,
        )
    } else {
        (0, 0)
    };

    let image_width = width_dots - left_margin_dots - right_margin_dots;
    ensure!(
        image_width > 0 && image_width <= i64::from(model.head_pins),
        "可打印宽度超出打印头范围"
    );

    let image_length = if continuous {
        0
    } else {
        let len = length_dots - top_margin_dots - bottom_margin_dots;
        ensure!(len > 0, "可打印长度无效");
        len
    };

    let is_td4000 = model.family == TdRjFamily::TdG4000;
    let pin_offset_left = if is_td4000 {
        let right = if image_width + 56 <= i64::from(model.head_pins) {
            56
        } else {
            0
        };
        i64::from(model.head_pins) - image_width - right
    } else {
        let effective_w_raw =
            ((w_10 as f64 - 20.0 * params.left_margin_mm) * (dpi10 as f64) / 254.0) as i64;
        let effective_w_dots = round_decimal_div(effective_w_raw, 1)?;
        (i64::from(model.head_pins) - effective_w_dots) / 2
    };
    ensure!(
        pin_offset_left >= 0 && pin_offset_left + image_width <= i64::from(model.head_pins),
        "打印针偏移超出打印头范围"
    );

    let label_pitch_dots = match params.sensor_mode {
        MediaSensorMode::Continuous => 0,
        MediaSensorMode::DieCut => length_dots + gap_dots,
        MediaSensorMode::BlackMark => length_dots,
    };

    let width_mm_u8 = params.width_mm.trunc() as u8;
    let length_mm_u16 = if continuous {
        0
    } else {
        params.length_mm.trunc() as u16
    };
    let head_divide = if is_td4000 {
        if width_mm_u8 >= 76 {
            0x0A
        } else if !continuous {
            0x06
        } else {
            0x00
        }
    } else {
        0
    };
    let mark_no_check_value = if is_td4000 && !continuous { 210 } else { 0 };

    Ok(MediaInfoBlock {
        sensor_id: FIXED_SENSOR_ID,
        energy_rank,
        width_mm: width_mm_u8,
        length_mm: length_mm_u16,
        roll_width_mm: 0,
        pin_offset_left: to_u16_checked(pin_offset_left, "左偏移超出范围")?,
        image_area_width_dots: to_u16_checked(image_width, "可打印宽度超出范围")?,
        image_area_length_dots: to_u16_checked(image_length, "可打印长度超出范围")?,
        media_id: 0,
        metric_name: format_metric_name(width_mm_u8, length_mm_u16, continuous),
        imperial_name: format_imperial_name(params.width_mm, params.length_mm, continuous),
        label_pitch_dots: to_u16_checked(label_pitch_dots, "标签节距超出范围")?,
        top_margin_dots: to_u16_checked(top_margin_dots, "上边距超出范围")?,
        mark_offset_dots: to_u16_checked(mark_offset_dots, "黑标偏移超出范围")?,
        mark_height_dots: to_u16_checked(mark_height_dots, "黑标高度超出范围")?,
        sensor_mode: params.sensor_mode,
        bottom_margin_dots: to_u16_checked(bottom_margin_dots, "下边距超出范围")?,
        sensor_adjust_1: 0,
        sensor_adjust_2: 0,
        head_divide,
        mark_no_check_value,
        wire_sensor_mode_zero: is_td4000,
    })
}

/// Resolves the thermal energy rank for a built-in standard paper entry.
///
/// Uses the per-paper rank when recorded in the table; for `td-g-2000` 300 dpi, falls back to
/// confirmed official software values (paper 422 uses rank 4; remaining entries follow
/// `default_energy_rank`).
const fn standard_paper_energy_rank(model: &TdRjModel, paper: &StandardPaper) -> Option<u8> {
    if let Some(rank) = paper.energy_rank {
        return Some(rank);
    }
    if matches!(model.family, TdRjFamily::TdG2000) && model.resolution_dpi == 300 {
        if paper.paper_id == 422 {
            return Some(4);
        }
        return default_energy_rank(model, paper.sensor_mode);
    }
    None
}

/// Builds a 127-byte `MediaInfoBlock` from a built-in `StandardPaper` entry of `model`.
pub fn build_media_block_from_standard_paper(
    model: &TdRjModel,
    paper: &StandardPaper,
) -> Result<MediaInfoBlock> {
    check_sensor_mode_supported(model, paper.sensor_mode)?;
    let Some(energy_rank) = standard_paper_energy_rank(model, paper) else {
        bail!("请先导入纸张文件");
    };
    ensure!(
        u32::from(paper.pin_offset_left)
            + u32::from(paper.printable_pins)
            + u32::from(paper.pin_offset_right)
            == u32::from(model.head_pins),
        "纸张参数与打印头不匹配"
    );
    let width_mm = ((u32::from(paper.width_01mm) + 5) / 10) as u8;
    let length_mm = if paper.sensor_mode == MediaSensorMode::Continuous {
        0
    } else {
        ((u32::from(paper.length_01mm) + 5) / 10) as u16
    };
    Ok(MediaInfoBlock {
        sensor_id: FIXED_SENSOR_ID,
        energy_rank,
        width_mm,
        length_mm,
        roll_width_mm: paper.roll_width_mm,
        pin_offset_left: paper.pin_offset_left,
        image_area_width_dots: paper.printable_pins,
        image_area_length_dots: paper.printable_length_dots,
        media_id: paper.paper_id,
        metric_name: strip_rd_prefix(paper.name_mm).to_owned(),
        imperial_name: strip_rd_prefix(paper.name_inch).to_owned(),
        label_pitch_dots: paper.label_pitch_dots.unwrap_or(0),
        top_margin_dots: paper.top_margin_dots,
        mark_offset_dots: 0,
        mark_height_dots: 0,
        sensor_mode: paper.sensor_mode,
        bottom_margin_dots: paper.bottom_margin_dots,
        sensor_adjust_1: 0,
        sensor_adjust_2: 0,
        head_divide: paper.head_divide,
        mark_no_check_value: paper.mark_no_check_value,
        wire_sensor_mode_zero: model.family == TdRjFamily::TdG4000,
    })
}

fn write_ascii_field(dest: &mut [u8], text: &str, err_msg: &str) -> Result<()> {
    ensure!(text.is_ascii() && text.len() <= dest.len(), "{err_msg}");
    dest[..text.len()].copy_from_slice(text.as_bytes());
    Ok(())
}

fn read_ascii_field(src: &[u8]) -> Result<String> {
    let end = src.iter().position(|&b| b == 0).unwrap_or(src.len());
    ensure!(src[end..].iter().all(|&b| b == 0), "纸张名称格式无效");
    let slice = &src[..end];
    ensure!(
        slice.iter().all(|&b| (0x20..=0x7E).contains(&b)),
        "纸张名称含非法字符"
    );
    Ok(String::from_utf8(slice.to_vec())?)
}

/// Serializes a `MediaInfoBlock` into its exact 127-byte payload.
pub fn encode_media_block(block: &MediaInfoBlock) -> Result<[u8; MEDIA_BLOCK_LEN]> {
    ensure!(block.sensor_id == FIXED_SENSOR_ID, "纸张文件头无效");
    ensure!(block.width_mm > 0, "纸张宽度无效");
    ensure!(block.image_area_width_dots > 0, "可打印宽度无效");
    if block.sensor_mode == MediaSensorMode::Continuous {
        ensure!(
            block.length_mm == 0
                && block.image_area_length_dots == 0
                && block.label_pitch_dots == 0,
            "连续纸参数无效"
        );
    }

    let mut out = [0_u8; MEDIA_BLOCK_LEN];
    out[0] = block.sensor_id;
    out[1] = block.energy_rank;
    out[2] = block.width_mm;
    out[3..5].copy_from_slice(&block.length_mm.to_le_bytes());
    out[5] = block.roll_width_mm;
    out[6..8].copy_from_slice(&block.pin_offset_left.to_le_bytes());
    out[8..10].copy_from_slice(&block.image_area_width_dots.to_le_bytes());
    out[10..12].copy_from_slice(&block.image_area_length_dots.to_le_bytes());
    out[12] = block.head_divide;
    out[21..23].copy_from_slice(&block.media_id.to_le_bytes());
    write_ascii_field(
        &mut out[77..77 + NAME_FIELD_LEN],
        &block.metric_name,
        "公制纸张名称无效",
    )?;
    write_ascii_field(
        &mut out[93..93 + NAME_FIELD_LEN],
        &block.imperial_name,
        "英制纸张名称无效",
    )?;
    out[111..113].copy_from_slice(&block.label_pitch_dots.to_le_bytes());
    out[113..115].copy_from_slice(&block.mark_no_check_value.to_le_bytes());
    out[115..117].copy_from_slice(&block.top_margin_dots.to_le_bytes());
    out[117..119].copy_from_slice(&block.mark_offset_dots.to_le_bytes());
    out[119..121].copy_from_slice(&block.mark_height_dots.to_le_bytes());
    out[121] = if block.wire_sensor_mode_zero {
        0x00
    } else {
        block.sensor_mode.to_byte()
    };
    out[122..124].copy_from_slice(&block.bottom_margin_dots.to_le_bytes());
    out[124] = block.sensor_adjust_1 as u8;
    out[125] = block.sensor_adjust_2 as u8;
    Ok(out)
}

/// Serializes a `MediaInfoBlock` into the complete 132-byte `ESC i U w 01 <127B>` command.
pub fn encode_media_command(block: &MediaInfoBlock) -> Result<[u8; MEDIA_COMMAND_LEN]> {
    let payload = encode_media_block(block)?;
    let mut cmd = [0_u8; MEDIA_COMMAND_LEN];
    cmd[..MEDIA_COMMAND_PREFIX.len()].copy_from_slice(&MEDIA_COMMAND_PREFIX);
    cmd[MEDIA_COMMAND_PREFIX.len()..].copy_from_slice(&payload);
    Ok(cmd)
}

/// Parses and validates a 127-byte media information payload.
pub fn parse_media_block(bytes: &[u8]) -> Result<MediaInfoBlock> {
    ensure!(bytes.len() == MEDIA_BLOCK_LEN, "纸张文件长度无效");
    ensure!(bytes[0] == FIXED_SENSOR_ID, "纸张文件头无效");
    let raw_sensor_mode = MediaSensorMode::from_byte(bytes[121])
        .ok_or_else(|| anyhow::anyhow!("未知纸张感测模式"))?;
    let reserved_zero = bytes[13..21].iter().all(|&b| b == 0)
        && bytes[23..77].iter().all(|&b| b == 0)
        && bytes[109..111].iter().all(|&b| b == 0)
        && bytes[126] == 0;
    ensure!(reserved_zero, "纸张文件格式无效");

    let u16_le = |idx: usize| u16::from_le_bytes([bytes[idx], bytes[idx + 1]]);
    let width_mm = bytes[2];
    let length_mm = u16_le(3);
    let image_area_width_dots = u16_le(8);
    let image_area_length_dots = u16_le(10);
    let head_divide = bytes[12];
    let label_pitch_dots = u16_le(111);
    let mark_no_check_value = u16_le(113);
    ensure!(width_mm > 0, "纸张宽度无效");
    ensure!(image_area_width_dots > 0, "可打印宽度无效");

    let (sensor_mode, wire_sensor_mode_zero) = if raw_sensor_mode == MediaSensorMode::Continuous
        && length_mm > 0
        && label_pitch_dots > 0
    {
        (MediaSensorMode::DieCut, true)
    } else {
        (raw_sensor_mode, false)
    };
    if sensor_mode == MediaSensorMode::Continuous {
        ensure!(
            length_mm == 0 && image_area_length_dots == 0 && label_pitch_dots == 0,
            "连续纸参数无效"
        );
    }

    Ok(MediaInfoBlock {
        sensor_id: bytes[0],
        energy_rank: bytes[1],
        width_mm,
        length_mm,
        roll_width_mm: bytes[5],
        pin_offset_left: u16_le(6),
        image_area_width_dots,
        image_area_length_dots,
        media_id: u16_le(21),
        metric_name: read_ascii_field(&bytes[77..77 + NAME_FIELD_LEN])?,
        imperial_name: read_ascii_field(&bytes[93..93 + NAME_FIELD_LEN])?,
        label_pitch_dots,
        top_margin_dots: u16_le(115),
        mark_offset_dots: u16_le(117),
        mark_height_dots: u16_le(119),
        sensor_mode,
        bottom_margin_dots: u16_le(122),
        sensor_adjust_1: bytes[124] as i8,
        sensor_adjust_2: bytes[125] as i8,
        head_divide,
        mark_no_check_value,
        wire_sensor_mode_zero,
    })
}

/// Parses a complete 132-byte `ESC i U w 01 <127B>` command buffer.
pub fn parse_media_command(bytes: &[u8]) -> Result<MediaInfoBlock> {
    ensure!(
        bytes.len() == MEDIA_COMMAND_LEN
            && bytes[..MEDIA_COMMAND_PREFIX.len()] == MEDIA_COMMAND_PREFIX,
        "纸张文件头无效"
    );
    parse_media_block(&bytes[MEDIA_COMMAND_PREFIX.len()..])
}
