//! Brother TD / RJ media selection, 127-byte custom media synthesis parameters, and Base64
//! official media block decoding.
use crate::{
    model::Printer,
    models::brother_tdrj_catalog,
    print_settings::PrintSettings,
    protocol::brother_tdrj::{
        self, MEDIA_BLOCK_LEN, MEDIA_COMMAND_LEN, MediaBlockParams, MediaInfoInput,
        MediaSensorMode, StandardPaper, TdRjModel,
    },
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};

const CUSTOM_SIDE_MARGIN_DEFAULT_MM: f64 = 1.5;
const CUSTOM_TOP_BOTTOM_MARGIN_MM: f64 = 3.0;
const CUSTOM_MAX_LENGTH_CEILING_MM: f64 = 3000.0;

#[derive(Clone, Copy)]
pub(super) enum MediaSource {
    Standard(&'static StandardPaper),
    Custom {
        width_mm: f64,
        length_mm: Option<f64>,
    },
    Raw,
}

pub(super) fn supports_media_synthesis(model: &TdRjModel) -> bool {
    brother_tdrj_catalog::supports_media_synthesis(model)
}

/// Picks the default standard paper for `printer`: prefers the last host-registered matching
/// paper echoed by device status, otherwise the widest continuous paper in the model's table.
pub(super) fn default_paper(printer: &Printer, model: &TdRjModel) -> &'static StandardPaper {
    if let Some(id) = printer.capabilities["loaded_media"]["matched_paper_id"]
        .as_u64()
        .and_then(|v| u16::try_from(v).ok())
        && let Some(paper) = brother_tdrj::find_paper(model, id)
    {
        return paper;
    }
    let papers = brother_tdrj::papers_for_model(model);
    papers
        .iter()
        .filter(|p| p.sensor_mode == MediaSensorMode::Continuous)
        .max_by_key(|p| p.width_01mm)
        .unwrap_or(&papers[0])
}

/// Computes symmetric left/right margin in mm for custom TD / RJ paper widths.
///
/// Uses 1.5 mm by default and raises it in 0.1 mm steps when `width_mm` exceeds the physical
/// print-head width (`head_pins * 25.4 / dpi`), so every width up to `model.max_width_mm()` fits
/// within `head_pins` and `pin_offset_left >= 0`.
pub(super) fn custom_side_margin_mm(model: &TdRjModel, width_mm: f64) -> f64 {
    let dpi10 = i64::from(model.resolution_dpi) * 10;
    let head_pins = i64::from(model.head_pins);
    let head_mm = f64::from(model.head_pins) * 25.4 / f64::from(model.resolution_dpi);
    let floor_mm = ((width_mm - head_mm) / 2.0).max(0.0);
    let mut side = ((floor_mm * 10.0).ceil() / 10.0).max(CUSTOM_SIDE_MARGIN_DEFAULT_MM);
    let w_10 = (width_mm * 10.0) as i64;
    let Ok(width_dots) = brother_tdrj::round_decimal_div((w_10 * dpi10) / 254, 1) else {
        return side;
    };
    for _ in 0..20 {
        let side_raw = (1000.0 * side * (dpi10 as f64) / 254.0) as i64;
        let Ok(side_dots) = brother_tdrj::round_decimal_div(side_raw, 3) else {
            break;
        };
        let image_width = width_dots - 2 * side_dots;
        let eff_raw = ((w_10 as f64 - 20.0 * side) * (dpi10 as f64) / 254.0) as i64;
        let Ok(eff_dots) = brother_tdrj::round_decimal_div(eff_raw, 1) else {
            break;
        };
        let pin_offset_left = (head_pins - eff_dots) / 2;
        if image_width > 0
            && image_width <= head_pins
            && pin_offset_left >= 0
            && pin_offset_left + image_width <= head_pins
        {
            break;
        }
        side = ((side * 10.0).round() + 1.0) / 10.0;
    }
    side
}

pub(super) fn min_custom_length_mm(model: &TdRjModel) -> f64 {
    let min_printable_mm =
        f64::from(model.limits.min_raster_lines) * 25.4 / f64::from(model.resolution_dpi);
    let total = min_printable_mm + 2.0 * CUSTOM_TOP_BOTTOM_MARGIN_MM;
    ((total * 10.0).ceil() / 10.0).max(12.0)
}

/// Maximum custom fixed label length in mm derived from the model's raster-line limit
/// (1000 mm on compact models, up to 3000 mm on 4-inch and modern desktop models).
pub(super) fn max_custom_length_mm(model: &TdRjModel) -> f64 {
    (f64::from(model.limits.max_raster_lines) * 25.4 / f64::from(model.resolution_dpi))
        .round()
        .min(CUSTOM_MAX_LENGTH_CEILING_MM)
}

pub(super) fn decode_media_block_b64(raw: &str) -> Result<MediaInfoInput> {
    let bytes = STANDARD.decode(raw.trim()).context("纸张文件无法读取")?;
    if bytes.len() == MEDIA_BLOCK_LEN {
        let arr: [u8; MEDIA_BLOCK_LEN] = bytes.try_into().expect("checked 127 bytes");
        brother_tdrj::parse_media_block(&arr)?;
        Ok(MediaInfoInput::Raw127(arr))
    } else if bytes.len() == MEDIA_COMMAND_LEN {
        let arr: [u8; MEDIA_COMMAND_LEN] = bytes.try_into().expect("checked 132 bytes");
        brother_tdrj::parse_media_command(&arr)?;
        Ok(MediaInfoInput::RawCommand132(arr))
    } else {
        bail!("纸张文件格式无效")
    }
}

pub(super) fn build_media_input(
    printer: &Printer,
    model: &TdRjModel,
    settings: &PrintSettings,
) -> Result<(MediaInfoInput, MediaSource)> {
    let code = settings.media_code.as_deref();
    let has_raw = settings
        .media_block_base64
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    let has_custom_fields = settings.label_width_mm.is_some()
        || settings.label_length_mm.is_some()
        || settings.media_sense.is_some()
        || settings.gap_mm.is_some_and(|v| v != 0.0)
        || settings.gap_offset_mm.is_some_and(|v| v != 0.0);

    let mode = match code {
        Some("raw") => "raw",
        Some("custom") => "custom",
        Some(_) => "standard",
        None if has_raw => "raw",
        None if has_custom_fields => "custom",
        None => "standard",
    };

    match mode {
        "raw" => {
            ensure!(!has_custom_fields, "导入纸张文件时不可设自定义尺寸");
            let raw = settings
                .media_block_base64
                .as_deref()
                .context("请先导入纸张文件")?;
            Ok((decode_media_block_b64(raw)?, MediaSource::Raw))
        }
        "custom" => {
            ensure!(!has_raw, "自定义尺寸不可附带纸张文件");
            let sense = settings.media_sense.as_deref().unwrap_or("continuous");
            let sensor_mode = match sense {
                "continuous" => MediaSensorMode::Continuous,
                "gap" => MediaSensorMode::DieCut,
                "black_mark" => MediaSensorMode::BlackMark,
                _ => bail!("纸张感测方式无效"),
            };
            let width_mm = settings.label_width_mm.context("自定义纸张缺少标签宽度")?;
            let side = custom_side_margin_mm(model, width_mm);
            let (length_mm, top_bottom, gap_mm, mark_height_mm, mark_offset_mm) = match sensor_mode
            {
                MediaSensorMode::Continuous => {
                    ensure!(settings.label_length_mm.is_none(), "连续纸无需设置标签长度");
                    ensure!(
                        settings.gap_mm.is_none_or(|v| v == 0.0),
                        "连续纸无需设置间隙或黑标高度"
                    );
                    ensure!(
                        settings.gap_offset_mm.is_none_or(|v| v == 0.0),
                        "连续纸无需设置偏移"
                    );
                    (0.0, 0.0, 0.0, 0.0, 0.0)
                }
                MediaSensorMode::DieCut => {
                    let len = settings.label_length_mm.context("模切标签缺少标签长度")?;
                    ensure!(len <= max_custom_length_mm(model), "标签长度超出机型上限");
                    ensure!(
                        settings.gap_offset_mm.is_none_or(|v| v == 0.0),
                        "模切标签无需设置黑标偏移"
                    );
                    (
                        len,
                        CUSTOM_TOP_BOTTOM_MARGIN_MM,
                        settings.gap_mm.unwrap_or(3.0),
                        0.0,
                        0.0,
                    )
                }
                MediaSensorMode::BlackMark => {
                    let len = settings.label_length_mm.context("黑标标签缺少标签长度")?;
                    ensure!(len <= max_custom_length_mm(model), "标签长度超出机型上限");
                    (
                        len,
                        CUSTOM_TOP_BOTTOM_MARGIN_MM,
                        0.0,
                        settings.gap_mm.unwrap_or(3.0),
                        settings.gap_offset_mm.unwrap_or(0.0),
                    )
                }
            };
            let params = MediaBlockParams {
                sensor_mode,
                width_mm,
                length_mm,
                top_margin_mm: top_bottom,
                bottom_margin_mm: top_bottom,
                left_margin_mm: side,
                right_margin_mm: side,
                gap_mm,
                mark_offset_mm,
                mark_height_mm,
            };
            Ok((
                MediaInfoInput::Custom(params),
                MediaSource::Custom {
                    width_mm,
                    length_mm: (sensor_mode != MediaSensorMode::Continuous).then_some(length_mm),
                },
            ))
        }
        _ => {
            ensure!(!has_raw, "标准纸张不可附带纸张文件");
            ensure!(!has_custom_fields, "标准纸张不可同时设置自定义尺寸参数");
            let paper = if let Some(raw_code) = code {
                let id: u16 = raw_code.parse().context("标准纸张编号无效")?;
                brother_tdrj::find_paper(model, id).context("该机型不支持所选标准纸张")?
            } else {
                default_paper(printer, model)
            };
            Ok((
                MediaInfoInput::StandardPaperId(paper.paper_id),
                MediaSource::Standard(paper),
            ))
        }
    }
}
