//! Single source of truth for per-adapter / per-model / per-media `PrintSettings` option support,
//! unified "effectively unset" predicates, direct-submission rejection, and internal adaptation.
use crate::{
    model::Printer,
    print_settings::{CutMode, PrintMode, PrintSettings},
};
use anyhow::{Result, bail};

/// Every toggleable or optional field in [`PrintSettings`] whose support depends on printer
/// family, model hardware, or loaded media.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PrintOptionField {
    Density = 0,
    CutEveryN = 1,
    CutFirstGroupN = 2,
    HalfCut = 3,
    ContinuousHalfCut = 4,
    HalfCutErrorDetection = 5,
    DropStop = 6,
    ChainPrint = 7,
    SpecialTapeNoCut = 8,
    MarginMm = 9,
    Mirror = 10,
    ReverseOrder = 11,
    ExpectedMediaType = 12,
    AcknowledgeMediaRecommendations = 13,
    MediaCode = 14,
    CutAtEnd = 15,
    LabelWidthMm = 16,
    LabelLengthMm = 17,
    MediaSense = 18,
    GapMm = 19,
    GapOffsetMm = 20,
    SpeedIps = 21,
    Rotate180 = 22,
    ThermalMode = 23,
    PostPrint = 24,
    BackfeedAfterCut = 25,
    FbplQuality = 26,
    RfidMedia = 27,
    Peeler = 28,
    WaitSec = 29,
    MediaBlockBase64 = 30,
    TwoColor = 31,
    BicolorDither = 32,
    Brightness = 33,
    ColorBalance = 34,
    CustomRecord = 35,
    DieCutWidthOffset = 36,
    DieCutLengthOffset = 37,
    PrePrintCut = 38,
}

impl PrintOptionField {
    pub const ALL: [Self; 39] = [
        Self::Density,
        Self::CutEveryN,
        Self::CutFirstGroupN,
        Self::HalfCut,
        Self::ContinuousHalfCut,
        Self::HalfCutErrorDetection,
        Self::DropStop,
        Self::ChainPrint,
        Self::SpecialTapeNoCut,
        Self::MarginMm,
        Self::Mirror,
        Self::ReverseOrder,
        Self::ExpectedMediaType,
        Self::AcknowledgeMediaRecommendations,
        Self::MediaCode,
        Self::CutAtEnd,
        Self::LabelWidthMm,
        Self::LabelLengthMm,
        Self::MediaSense,
        Self::GapMm,
        Self::GapOffsetMm,
        Self::SpeedIps,
        Self::Rotate180,
        Self::ThermalMode,
        Self::PostPrint,
        Self::BackfeedAfterCut,
        Self::FbplQuality,
        Self::RfidMedia,
        Self::Peeler,
        Self::WaitSec,
        Self::MediaBlockBase64,
        Self::TwoColor,
        Self::BicolorDither,
        Self::Brightness,
        Self::ColorBalance,
        Self::CustomRecord,
        Self::DieCutWidthOffset,
        Self::DieCutLengthOffset,
        Self::PrePrintCut,
    ];

    const fn bit(self) -> u64 {
        1_u64 << (self as u8)
    }

    /// Short user-facing Chinese error returned when a direct submission sets this field on a
    /// printer or media that does not support it.
    pub const fn unsupported_error(self) -> &'static str {
        match self {
            Self::Density => "该机型不支持独立浓度",
            Self::CutEveryN => "该机型不支持间隔切割",
            Self::CutFirstGroupN => "该机型不支持续打切割",
            Self::HalfCut => "该机型不支持半切",
            Self::ContinuousHalfCut => "该机型不支持连续半切",
            Self::HalfCutErrorDetection => "该机型不支持半切异常检测",
            Self::DropStop => "该机型不支持智能感应裁切",
            Self::ChainPrint => "该机型不支持链式打印",
            Self::SpecialTapeNoCut => "该机型不支持特殊色带（不剪切）",
            Self::MarginMm => "边距请在布局中设置",
            Self::Mirror => "该机型不支持镜像打印",
            Self::ReverseOrder => "该机型不支持逆序打印",
            Self::ExpectedMediaType => "该机型不支持手选耗材",
            Self::AcknowledgeMediaRecommendations => "当前耗材无额外要求，无需确认",
            Self::MediaCode => "该机型不支持标签规格",
            Self::CutAtEnd => "该机型不支持结束后切断",
            Self::LabelWidthMm => "该机型不支持自定义宽度",
            Self::LabelLengthMm => "该机型不支持自定义长度",
            Self::MediaSense => "该机型不支持纸张感测",
            Self::GapMm => "该机型不支持间隙黑标",
            Self::GapOffsetMm => "该机型不支持感测偏移",
            Self::SpeedIps => "该机型不支持速度档位",
            Self::Rotate180 => "该机型不支持旋转打印",
            Self::ThermalMode => "该机型不支持热转印",
            Self::PostPrint => "该机型不支持出纸处理",
            Self::BackfeedAfterCut => "该机型不支持切后回退",
            Self::FbplQuality => "该机型不支持打印品质",
            Self::RfidMedia => "该机型不支持 RFID",
            Self::Peeler => "该机型不支持剥离器",
            Self::WaitSec => "该机型不支持张间等待",
            Self::MediaBlockBase64 => "该机型不支持纸张文件",
            Self::TwoColor => "该机型不支持黑红打印",
            Self::BicolorDither => "该机型不支持黑红抖动",
            Self::Brightness => "该机型不支持亮度调节",
            Self::ColorBalance => "该机型不支持色彩平衡",
            Self::CustomRecord => "该机型不支持自定义记录",
            Self::DieCutWidthOffset | Self::DieCutLengthOffset => "该机型不支持模切对齐",
            Self::PrePrintCut => "该机型不支持打印前裁切",
        }
    }
}

/// Unified predicate for whether `field` in `settings` is effectively unset ("关闭 / 默认 / 空").
///
/// Explicit off/default/empty values (such as `half_cut: false`, `two_color: Some(false)`,
/// `margin_mm: Some(0.0)`, `die_cut_width_offset: Some(0)`, `brightness: Some(0)`,
/// `color_balance: Some([0, 0, 0])`, `custom_record: Some("")`) count as unset and are never
/// rejected as unsupported options.
pub fn is_effectively_unset(settings: &PrintSettings, field: PrintOptionField) -> bool {
    match field {
        PrintOptionField::Density => settings.density.is_none(),
        PrintOptionField::CutEveryN => settings.cut_every_n.is_none(),
        PrintOptionField::CutFirstGroupN => settings.cut_first_group_n.is_none(),
        PrintOptionField::HalfCut => !settings.half_cut,
        PrintOptionField::ContinuousHalfCut => !settings.half_cut_continuous,
        PrintOptionField::HalfCutErrorDetection => !settings.half_cut_error_detection,
        PrintOptionField::DropStop => !settings.drop_stop,
        PrintOptionField::ChainPrint => !settings.chain_print,
        PrintOptionField::SpecialTapeNoCut => !settings.special_tape_no_cut,
        PrintOptionField::MarginMm => settings.margin_mm.is_none_or(|v| v == 0.0),
        PrintOptionField::Mirror => !settings.mirror,
        PrintOptionField::ReverseOrder => !settings.reverse_order,
        PrintOptionField::ExpectedMediaType => settings.expected_media_type.is_none(),
        PrintOptionField::AcknowledgeMediaRecommendations => {
            !settings.acknowledge_media_recommendations
        }
        PrintOptionField::MediaCode => settings
            .media_code
            .as_deref()
            .is_none_or(|v| v.trim().is_empty()),
        PrintOptionField::CutAtEnd => matches!(settings.cut_at_end, None | Some(false)),
        PrintOptionField::LabelWidthMm => settings.label_width_mm.is_none(),
        PrintOptionField::LabelLengthMm => settings.label_length_mm.is_none(),
        PrintOptionField::MediaSense => settings
            .media_sense
            .as_deref()
            .is_none_or(|v| v.trim().is_empty()),
        PrintOptionField::GapMm => settings.gap_mm.is_none_or(|v| v == 0.0),
        PrintOptionField::GapOffsetMm => settings.gap_offset_mm.is_none_or(|v| v == 0.0),
        PrintOptionField::SpeedIps => settings
            .speed_ips
            .as_deref()
            .is_none_or(|v| v.trim().is_empty()),
        PrintOptionField::Rotate180 => matches!(settings.rotate_180, None | Some(false)),
        PrintOptionField::ThermalMode => settings
            .thermal_mode
            .as_deref()
            .is_none_or(|v| v.trim().is_empty()),
        PrintOptionField::PostPrint => settings
            .post_print
            .as_deref()
            .is_none_or(|v| v.trim().is_empty()),
        PrintOptionField::BackfeedAfterCut => {
            matches!(settings.backfeed_after_cut, None | Some(false))
        }
        PrintOptionField::FbplQuality => settings
            .fbpl_quality
            .as_deref()
            .is_none_or(|v| v.trim().is_empty()),
        PrintOptionField::RfidMedia => matches!(settings.rfid_media, None | Some(false)),
        PrintOptionField::Peeler => matches!(settings.peeler, None | Some(false)),
        PrintOptionField::WaitSec => settings.wait_sec.is_none_or(|v| v == 0.0),
        PrintOptionField::MediaBlockBase64 => settings
            .media_block_base64
            .as_deref()
            .is_none_or(|v| v.trim().is_empty()),
        PrintOptionField::TwoColor => matches!(settings.two_color, None | Some(false)),
        PrintOptionField::BicolorDither => matches!(settings.bicolor_dither, None | Some(false)),
        PrintOptionField::Brightness => matches!(settings.brightness, None | Some(0)),
        PrintOptionField::ColorBalance => {
            matches!(settings.color_balance, None | Some([0, 0, 0]))
        }
        PrintOptionField::CustomRecord => {
            settings.custom_record.as_deref().is_none_or(str::is_empty)
        }
        PrintOptionField::DieCutWidthOffset => {
            matches!(settings.die_cut_width_offset, None | Some(0))
        }
        PrintOptionField::DieCutLengthOffset => {
            matches!(settings.die_cut_length_offset, None | Some(0))
        }
        PrintOptionField::PrePrintCut => settings.pre_print_cut.is_none(),
    }
}

/// Negation of [`is_effectively_unset`]: true when `field` carries an active non-default value.
pub fn is_effectively_set(settings: &PrintSettings, field: PrintOptionField) -> bool {
    !is_effectively_unset(settings, field)
}

/// Clears `field` back to its canonical unset (`None` / `false`) representation.
pub fn clear_field(settings: &mut PrintSettings, field: PrintOptionField) {
    match field {
        PrintOptionField::Density => settings.density = None,
        PrintOptionField::CutEveryN => settings.cut_every_n = None,
        PrintOptionField::CutFirstGroupN => settings.cut_first_group_n = None,
        PrintOptionField::HalfCut => settings.half_cut = false,
        PrintOptionField::ContinuousHalfCut => settings.half_cut_continuous = false,
        PrintOptionField::HalfCutErrorDetection => settings.half_cut_error_detection = false,
        PrintOptionField::DropStop => settings.drop_stop = false,
        PrintOptionField::ChainPrint => settings.chain_print = false,
        PrintOptionField::SpecialTapeNoCut => settings.special_tape_no_cut = false,
        PrintOptionField::MarginMm => settings.margin_mm = None,
        PrintOptionField::Mirror => settings.mirror = false,
        PrintOptionField::ReverseOrder => settings.reverse_order = false,
        PrintOptionField::ExpectedMediaType => settings.expected_media_type = None,
        PrintOptionField::AcknowledgeMediaRecommendations => {
            settings.acknowledge_media_recommendations = false;
        }
        PrintOptionField::MediaCode => settings.media_code = None,
        PrintOptionField::CutAtEnd => settings.cut_at_end = None,
        PrintOptionField::LabelWidthMm => settings.label_width_mm = None,
        PrintOptionField::LabelLengthMm => settings.label_length_mm = None,
        PrintOptionField::MediaSense => settings.media_sense = None,
        PrintOptionField::GapMm => settings.gap_mm = None,
        PrintOptionField::GapOffsetMm => settings.gap_offset_mm = None,
        PrintOptionField::SpeedIps => settings.speed_ips = None,
        PrintOptionField::Rotate180 => settings.rotate_180 = None,
        PrintOptionField::ThermalMode => settings.thermal_mode = None,
        PrintOptionField::PostPrint => settings.post_print = None,
        PrintOptionField::BackfeedAfterCut => settings.backfeed_after_cut = None,
        PrintOptionField::FbplQuality => settings.fbpl_quality = None,
        PrintOptionField::RfidMedia => settings.rfid_media = None,
        PrintOptionField::Peeler => settings.peeler = None,
        PrintOptionField::WaitSec => settings.wait_sec = None,
        PrintOptionField::MediaBlockBase64 => settings.media_block_base64 = None,
        PrintOptionField::TwoColor => settings.two_color = None,
        PrintOptionField::BicolorDither => settings.bicolor_dither = None,
        PrintOptionField::Brightness => settings.brightness = None,
        PrintOptionField::ColorBalance => settings.color_balance = None,
        PrintOptionField::CustomRecord => settings.custom_record = None,
        PrintOptionField::DieCutWidthOffset => settings.die_cut_width_offset = None,
        PrintOptionField::DieCutLengthOffset => settings.die_cut_length_offset = None,
        PrintOptionField::PrePrintCut => settings.pre_print_cut = None,
    }
}

/// Bitset of [`PrintOptionField`]s supported by a printer/model/media context.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OptionSupport {
    bits: u64,
}

impl OptionSupport {
    pub const fn empty() -> Self {
        Self { bits: 0 }
    }

    pub fn from_fields(fields: &[PrintOptionField]) -> Self {
        let mut s = Self::empty();
        for &f in fields {
            s.allow(f);
        }
        s
    }

    pub fn allow(&mut self, field: PrintOptionField) {
        self.bits |= field.bit();
    }

    pub fn disallow(&mut self, field: PrintOptionField) {
        self.bits &= !field.bit();
    }

    pub fn set(&mut self, field: PrintOptionField, supported: bool) {
        if supported {
            self.allow(field);
        } else {
            self.disallow(field);
        }
    }

    pub const fn supports(&self, field: PrintOptionField) -> bool {
        (self.bits & field.bit()) != 0
    }

    /// Rejects any unsupported field carrying a non-unset value.
    pub fn validate_unsupported(&self, settings: &PrintSettings) -> Result<()> {
        for field in PrintOptionField::ALL {
            if !self.supports(field) && is_effectively_set(settings, field) {
                bail!("{}", field.unsupported_error());
            }
        }
        Ok(())
    }

    /// Normalizes explicit off/default/empty values on unsupported fields back to `None`/`false`
    /// without touching non-unset values (call after [`Self::validate_unsupported`]).
    pub fn normalize_unset_unsupported(&self, settings: &mut PrintSettings) {
        for field in PrintOptionField::ALL {
            if !self.supports(field) && is_effectively_unset(settings, field) {
                clear_field(settings, field);
            }
        }
    }

    /// Clears every unsupported field unconditionally (used only on internal adaptation paths).
    pub fn clear_unsupported(&self, settings: &mut PrintSettings) {
        for field in PrintOptionField::ALL {
            if !self.supports(field) {
                clear_field(settings, field);
            }
        }
    }
}

/// Adapter-family union of fields that at least one model in `adapter` supports.
/// Used by [`crate::print_profiles::drop_foreign_options`] so family-level foreign-option cleanup
/// never drifts from per-family support definitions.
pub fn family_support(adapter: &str) -> OptionSupport {
    use PrintOptionField::*;
    match adapter {
        "brother_raster" => OptionSupport::from_fields(&[
            CutEveryN,
            CutFirstGroupN,
            HalfCut,
            ChainPrint,
            SpecialTapeNoCut,
            MarginMm,
            Mirror,
            ReverseOrder,
            ExpectedMediaType,
        ]),
        "epson_labelworks" => OptionSupport::from_fields(&[
            Density,
            CutEveryN,
            CutFirstGroupN,
            HalfCut,
            ContinuousHalfCut,
            HalfCutErrorDetection,
            DropStop,
            Mirror,
            ReverseOrder,
            ExpectedMediaType,
            AcknowledgeMediaRecommendations,
            DieCutWidthOffset,
            DieCutLengthOffset,
            PrePrintCut,
        ]),
        "brother_ql" => OptionSupport::from_fields(&[
            CutEveryN,
            MarginMm,
            Mirror,
            ReverseOrder,
            MediaCode,
            CutAtEnd,
            TwoColor,
            BicolorDither,
        ]),
        "brother_ql2" => OptionSupport::from_fields(&[
            Density,
            CutEveryN,
            MarginMm,
            Mirror,
            ReverseOrder,
            MediaCode,
            CutAtEnd,
            TwoColor,
            BicolorDither,
            CustomRecord,
        ]),
        "brother_fbpl" => OptionSupport::from_fields(&[
            Density,
            CutEveryN,
            Mirror,
            ReverseOrder,
            LabelWidthMm,
            LabelLengthMm,
            MediaSense,
            GapMm,
            GapOffsetMm,
            SpeedIps,
            Rotate180,
            ThermalMode,
            PostPrint,
            BackfeedAfterCut,
            FbplQuality,
            RfidMedia,
        ]),
        "brother_tdrj" => OptionSupport::from_fields(&[
            CutEveryN,
            MarginMm,
            Mirror,
            ReverseOrder,
            MediaCode,
            CutAtEnd,
            LabelWidthMm,
            LabelLengthMm,
            MediaSense,
            GapMm,
            GapOffsetMm,
            Rotate180,
            Peeler,
            WaitSec,
            MediaBlockBase64,
        ]),
        "brother_vc500w" => OptionSupport::from_fields(&[HalfCut, Brightness, ColorBalance]),
        _ => OptionSupport::empty(),
    }
}

/// Drops fields foreign to `adapter` (preserving fields belonging to `adapter` itself).
pub fn drop_foreign_for_adapter(adapter: &str, settings: &mut PrintSettings) {
    let support = family_support(adapter);
    if support.bits == 0 {
        return;
    }
    support.clear_unsupported(settings);
    if adapter != "brother_vc500w" && settings.mode == PrintMode::Vivid {
        settings.mode = PrintMode::Default;
    }
}

/// Internal adaptation for legacy queued jobs and model-level rerouting: clears fields unsupported
/// by `printer`'s adapter/model without weakening loaded-media safety checks (such as half-cut on
/// non-laminated tape or cutter prohibitions on ribbon).
pub fn adapt_for_model(printer: &Printer, settings: &mut PrintSettings) {
    drop_foreign_for_adapter(&printer.config.adapter, settings);
    if let Ok(support) = super::model_option_support(printer) {
        support.clear_unsupported(settings);
    }
    settle_model_invariants(printer, settings);
}

/// Internal adaptation for legacy queued jobs before sending: clears foreign/model-unsupported
/// options without weakening loaded-media safety checks, while preserving `margin_mm` on Epson so
/// frozen queued Epson jobs with non-zero `margin_mm` still fail preflight without mutation.
pub fn adapt_for_queued(printer: &Printer, settings: &mut PrintSettings) {
    let preserved_epson_margin = (printer.config.adapter == "epson_labelworks")
        .then_some(settings.margin_mm)
        .flatten();
    adapt_for_model(printer, settings);
    if let Some(mm) = preserved_epson_margin {
        settings.margin_mm = Some(mm);
    }
}

/// Internal adaptation for stored preferences (`printer_print_preferences`) and carried defaults:
/// clears both model-unsupported and currently-loaded-media-unsupported options so historical
/// preferences never cause the next print to be rejected.
pub fn adapt_for_printer(printer: &Printer, settings: &mut PrintSettings) {
    adapt_for_model(printer, settings);
    if let Ok(support) = super::effective_option_support(printer, settings) {
        support.clear_unsupported(settings);
    }
    settle_printer_invariants(printer, settings);
}

fn settle_model_invariants(printer: &Printer, settings: &mut PrintSettings) {
    match printer.config.adapter.as_str() {
        "brother_raster" => {
            if let Some(series) = crate::models::brother_series(&printer.config.model) {
                if !series.auto_cut {
                    settings.cut_mode = CutMode::None;
                    settings.cut_every_n = None;
                    settings.cut_first_group_n = None;
                    settings.half_cut = false;
                } else if series.cut_every_max <= 1 && settings.cut_mode == CutMode::EveryN {
                    settings.cut_mode = CutMode::EachLabel;
                    settings.cut_every_n = None;
                    settings.cut_first_group_n = None;
                }
            }
        }
        "brother_vc500w" => {
            settings.collate = true;
            settings.cut_mode = CutMode::EachLabel;
            settings.cut_every_n = None;
            if !matches!(settings.mode, PrintMode::Vivid | PrintMode::Standard) {
                settings.mode = PrintMode::Vivid;
            }
        }
        "brother_fbpl" => {
            if let Some(spec) = crate::models::find(&printer.config.adapter, &printer.config.model)
                .and_then(crate::models::Model::brother_fbpl)
            {
                if settings.media_sense.as_deref() == Some("gap")
                    && !spec.hardware.standard_gap_sensor
                {
                    settings.media_sense = Some("continuous".into());
                }
                let bad_post = match settings.post_print.as_deref() {
                    Some("peel") => !spec.hardware.optional_peeler,
                    Some("full_cutter") => !spec.hardware.optional_cutter,
                    Some("partial_cutter") => !spec.hardware.optional_partial_cutter,
                    _ => false,
                };
                if bad_post {
                    settings.post_print = Some("tear_on".into());
                }
            }
            if settings.media_sense.as_deref() == Some("continuous") {
                settings.gap_mm = None;
                settings.gap_offset_mm = None;
            }
            if !matches!(
                settings.post_print.as_deref(),
                Some("full_cutter" | "partial_cutter")
            ) {
                settings.cut_mode = CutMode::None;
                settings.cut_every_n = None;
                settings.backfeed_after_cut = None;
            } else if settings.post_print.as_deref() != Some("full_cutter") {
                settings.backfeed_after_cut = None;
            }
        }
        "brother_tdrj" => {
            if let Some(model) = crate::models::find(&printer.config.adapter, &printer.config.model)
                .and_then(crate::models::Model::brother_tdrj)
            {
                if !model.capabilities.supports_auto_cut {
                    settings.cut_mode = CutMode::None;
                    settings.cut_every_n = None;
                    settings.cut_at_end = None;
                } else {
                    if settings.cut_mode == CutMode::AfterJob {
                        settings.cut_mode = CutMode::EachLabel;
                    }
                    if settings.cut_mode == CutMode::EveryN
                        && !model.capabilities.supports_cut_every_n
                    {
                        settings.cut_mode = CutMode::EachLabel;
                        settings.cut_every_n = None;
                    }
                }
                if settings.peeler == Some(true) && settings.cut_mode != CutMode::None {
                    settings.peeler = Some(false);
                }
            }
            match settings.media_code.as_deref() {
                Some("custom") => {
                    settings.media_block_base64 = None;
                    match settings.media_sense.as_deref() {
                        Some("gap") => settings.gap_offset_mm = None,
                        Some("black_mark") => {}
                        _ => {
                            settings.label_length_mm = None;
                            settings.gap_mm = None;
                            settings.gap_offset_mm = None;
                        }
                    }
                }
                Some("raw") => {
                    settings.label_width_mm = None;
                    settings.label_length_mm = None;
                    settings.media_sense = None;
                    settings.gap_mm = None;
                    settings.gap_offset_mm = None;
                }
                Some(_) => {
                    settings.label_width_mm = None;
                    settings.label_length_mm = None;
                    settings.media_sense = None;
                    settings.gap_mm = None;
                    settings.gap_offset_mm = None;
                    settings.media_block_base64 = None;
                }
                None => {}
            }
            if settings.cut_mode == CutMode::None {
                settings.cut_at_end = None;
            }
        }
        "brother_ql2" => {
            if settings.cut_mode == CutMode::None && settings.cut_at_end == Some(true) {
                settings.cut_at_end = Some(false);
            }
            if let Ok(ql2) = crate::models::find(&printer.config.adapter, &printer.config.model)
                .and_then(crate::models::Model::brother_ql2)
                .ok_or(())
                && !ql2.cutter.auto_cut
            {
                settings.cut_mode = CutMode::None;
                settings.cut_every_n = None;
                settings.cut_at_end = None;
            }
        }
        _ => {}
    }
}

fn settle_printer_invariants(printer: &Printer, settings: &mut PrintSettings) {
    if settings.cut_mode != CutMode::EveryN {
        settings.cut_every_n = None;
        settings.cut_first_group_n = None;
    }
    match printer.config.adapter.as_str() {
        "brother_ql" | "brother_ql2" => {
            if settings.cut_mode == CutMode::AfterJob && settings.cut_at_end == Some(false) {
                settings.cut_at_end = Some(true);
            } else if settings.cut_mode == CutMode::None && settings.cut_at_end == Some(true) {
                settings.cut_at_end = Some(false);
            }
            if settings.two_color == Some(true) && settings.mode != PrintMode::Standard {
                settings.mode = PrintMode::Standard;
            }
        }
        "epson_labelworks" => {
            if !settings.half_cut {
                settings.half_cut_continuous = false;
            }
            if settings.drop_stop && (settings.cut_mode != CutMode::EachLabel || settings.half_cut)
            {
                settings.drop_stop = false;
            }
            if settings.cut_mode == CutMode::None && settings.pre_print_cut.is_some() {
                settings.pre_print_cut = None;
            }
        }
        "brother_raster" => {
            if settings.special_tape_no_cut && settings.cut_mode != CutMode::None {
                settings.special_tape_no_cut = false;
            }
            if settings.chain_print && settings.cut_mode == CutMode::AfterJob {
                settings.chain_print = false;
            }
            if settings.cut_mode == CutMode::None
                && !settings.chain_print
                && settings.half_cut
                && settings.expected_media_type != Some(0x12)
            {
                settings.half_cut = false;
            }
        }
        _ => {}
    }
}
