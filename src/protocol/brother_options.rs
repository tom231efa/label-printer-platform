//! Per-job controls of the networked P-touch series; what differs between series comes from
//! the model table. No persistent printer setting is written.
use super::{BrotherStatus, media};
use crate::models::{self, Feed, Series};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

/// Raster line byte width of the dedicated 144-pin 360 dpi PVC tube thermal head.
pub const PVC_TUBE_LINE_BYTES: usize = 18;
/// Minimum and maximum feed margins (dots at 360 dpi) on each end of a PVC tube segment.
pub const PVC_TUBE_MIN_MARGIN_DOTS: u16 = 28;
pub const PVC_TUBE_MAX_MARGIN_DOTS: u16 = 694;
/// Minimum and maximum total segment lengths (10.0 mm ..= 100.0 mm at 360 dpi).
pub const PVC_TUBE_MIN_TOTAL_DOTS: u32 = 142;
pub const PVC_TUBE_MAX_TOTAL_DOTS: u32 = 1417;

/// Geometry of one PVC industrial tube diameter on the 144-pin 360 dpi tube print head.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PvcTubeSize {
    /// Status/config width code in 0.1 mm units (`25..=65` for 2.5–6.5 mm diameter).
    pub width_code: u8,
    /// Outer diameter in millimetres.
    pub diameter_mm: f32,
    /// Printable pins across the flattened tube.
    pub printable_pins: u32,
    /// Leading zero pins skipped before `y = 0` on the wire.
    pub skipped_pins: u32,
    /// Rounded flattened width in millimetres emitted in `ESC i z` byte `n3`.
    pub esc_i_z_width_mm: u8,
}

/// All seven official PVC tube diameters for `PT-E800T`, `PT-E800TK`, and `PT-E850TKW`.
pub const PVC_TUBE_SIZES: &[PvcTubeSize] = &[
    PvcTubeSize {
        width_code: 25,
        diameter_mm: 2.5,
        printable_pins: 30,
        skipped_pins: 87,
        esc_i_z_width_mm: 6,
    },
    PvcTubeSize {
        width_code: 30,
        diameter_mm: 3.0,
        printable_pins: 42,
        skipped_pins: 77,
        esc_i_z_width_mm: 6,
    },
    PvcTubeSize {
        width_code: 35,
        diameter_mm: 3.5,
        printable_pins: 48,
        skipped_pins: 70,
        esc_i_z_width_mm: 7,
    },
    PvcTubeSize {
        width_code: 40,
        diameter_mm: 4.0,
        printable_pins: 56,
        skipped_pins: 61,
        esc_i_z_width_mm: 8,
    },
    PvcTubeSize {
        width_code: 50,
        diameter_mm: 5.0,
        printable_pins: 68,
        skipped_pins: 48,
        esc_i_z_width_mm: 9,
    },
    PvcTubeSize {
        width_code: 60,
        diameter_mm: 6.0,
        printable_pins: 78,
        skipped_pins: 37,
        esc_i_z_width_mm: 11,
    },
    PvcTubeSize {
        width_code: 65,
        diameter_mm: 6.5,
        printable_pins: 86,
        skipped_pins: 29,
        esc_i_z_width_mm: 12,
    },
];

pub fn pvc_tube_size(width_code: u8) -> Option<PvcTubeSize> {
    PVC_TUBE_SIZES
        .iter()
        .copied()
        .find(|size| size.width_code == width_code)
}

pub fn pvc_tube_by_diameter(diameter_mm: f32) -> Option<PvcTubeSize> {
    PVC_TUBE_SIZES
        .iter()
        .copied()
        .find(|size| (size.diameter_mm - diameter_mm).abs() < 0.01)
}

pub fn pvc_min_length_dots(margin_dots: u16) -> u32 {
    PVC_TUBE_MIN_TOTAL_DOTS
        .saturating_sub(2 * u32::from(margin_dots))
        .max(1)
}

pub fn pvc_max_length_dots(margin_dots: u16) -> u32 {
    PVC_TUBE_MAX_TOTAL_DOTS.saturating_sub(2 * u32::from(margin_dots))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resolution {
    #[default]
    Standard,
    HighResolution,
    HighSpeed,
    HighQuality,
}

/// How a media type is printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handling {
    /// Continuous tape the device cuts: laminated, non-laminated and flexible ID.
    Tape,
    /// Fabric and satin tape: standard mode, no cutter, cut with scissors.
    Scissors,
    /// Heat-shrink tube (2:1 or 3:1): its own print area, standard mode, no cutter. HS 2:1 uses
    /// manual scissors cutting; HS 3:1 has no documented cutter rule so the platform conservatively
    /// applies no-cut as well.
    Tube,
    /// FLe pre-cut die-cut flag (13h, 21 × 45 mm): fixed 254 × 496 dots, fixed 70-dot margin,
    /// standard mode, auto-cut each label only.
    Flag,
    /// Self-laminating cable tape (16h, 24 / 36 mm): standard tape wire geometry, standard mode,
    /// full-cut / half-cut / chain / mirror / no-cut per series hardware.
    SelfLaminating,
    /// PVC industrial tube (12h, 2.5–6.5 mm): dedicated 144-pin 360 dpi tube print head on
    /// `PT-E800T` / `PT-E800TK` / `PT-E850TKW`, standard mode, no auto-cut, optional half-cut.
    PvcTube,
}

/// Whether a Brother PT series includes at least one model supporting self-laminating tape (16h).
pub fn supports_self_laminating_series(series: &Series) -> bool {
    [
        &models::brother::P900,
        &models::brother::D800,
        &models::brother::E800T,
        &models::brother::E920BT,
        &models::brother::E550,
        &models::brother::E510,
        &models::brother::E500,
    ]
    .into_iter()
    .any(|supported| supported == series)
        || models::brother_series("PT-E720BT").is_some_and(|e720| e720 == series)
}

/// Whether a specific Brother PT model supports self-laminating cable tape (16h) per official specs.
pub fn supports_self_laminating_model(model: &str) -> bool {
    matches!(
        model,
        "PT-P950NW"
            | "PT-P900W"
            | "PT-P900"
            | "PT-D800W"
            | "PT-E800W"
            | "PT-E850TKW"
            | "PT-E800T"
            | "PT-E800TK"
            | "PT-E920BT"
            | "PT-E550W"
            | "PT-E510"
            | "PT-E560BT"
            | "PT-E500"
            | "PT-E720BT"
    )
}

/// Whether a specific Brother PT model supports heat-shrink tube `kind` (`0x11` 2:1 or `0x17` 3:1).
pub fn supports_tube_model(model: &str, kind: u8) -> bool {
    models::brother_series(model).is_some_and(|series| series.tubes_for(kind).is_some())
}

/// Whether a Brother PT series carries the dedicated 144-pin PVC tube mechanism (`0x12`).
pub fn supports_pvc_tube_series(series: &Series) -> bool {
    series == &models::brother::E800T
}

/// Whether a specific Brother PT model supports PVC industrial tubes (`0x12`).
pub fn supports_pvc_tube_model(model: &str) -> bool {
    models::brother_series(model).is_some_and(supports_pvc_tube_series)
}

/// The modes other than standard need black print on laminated tape, and not the flexible FX tape.
pub fn allows_advanced_modes(status: &BrotherStatus) -> bool {
    status.media_type == 0x01
        && status.text_color == 0x08
        && !matches!(status.tape_color, 0x90 | 0x91)
}

/// Series-aware check for non-standard print modes: HG-tape series require physical HG tape
/// (`0x09`) because status color bytes are fixed zero; TZe series require black-on-laminated tape.
pub fn allows_advanced_modes_for(series: &Series, status: &BrotherStatus) -> bool {
    if series.hg_tape {
        status.media_type == 0x09
    } else {
        allows_advanced_modes(status)
    }
}

/// Whether `kind` permits half-cutting on `series` (laminated `0x01`, self-laminating `0x16` on
/// SL-capable series, PVC tube `0x12` on PVC-capable series, plus HG `0x09` on HG series).
pub fn supports_half_cut_media(series: &Series, kind: u8) -> bool {
    kind == 0x01
        || (kind == 0x16 && supports_self_laminating_series(series))
        || (kind == 0x12 && supports_pvc_tube_series(series))
        || (series.hg_tape && kind == 0x09)
}

/// How far the platform prints on a status media type of a series; None where it does not.
pub fn handling(series: &Series, kind: u8) -> Option<Handling> {
    match kind {
        0x01 | 0x03 => Some(Handling::Tape),
        0x09 if series.hg_tape => Some(Handling::Tape),
        0x14 if series.fabric_and_satin => Some(Handling::Tape),
        0x04 | 0x15 if series.fabric_and_satin => Some(Handling::Scissors),
        0x11 | 0x17 if series.tubes_for(kind).is_some() => Some(Handling::Tube),
        0x12 if supports_pvc_tube_series(series) => Some(Handling::PvcTube),
        0x13 if series.fle.is_some_and(|fle| fle.media_type == kind) => Some(Handling::Flag),
        0x16 if supports_self_laminating_series(series) => Some(Handling::SelfLaminating),
        _ => None,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PrintOptions {
    pub resolution: Resolution,
    pub auto_cut: bool,
    pub half_cut: bool,
    pub chain: bool,
    pub special_tape_no_cut: bool,
    /// Physical pages between cuts, within THIS job. Zero disables periodic cuts.
    pub cut_every: u8,
    /// Optional leading short group size (`1 <= F < cut_every`) so continuations keep periodic
    /// cuts in phase with the job they resume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut_first_group: Option<u8>,
    /// Feed-direction dots at the selected feed DPI, on each end of a label.
    pub margin_dots: u16,
    pub mirror: bool,
    /// Collated copies of the supplied page sequence. Callers that expand copies
    /// themselves must pass 1. This is not a persistent Template copies command.
    pub copies: u16,
    /// Optional exact status media-type requirement. Fabric/ribbon MUST be
    /// explicitly selected; an unrecognized cassette never falls back to TZe.
    pub expected_media_type: Option<u8>,
    /// The series the job is encoded for; the printer must report a model of it.
    #[serde(skip)]
    pub series: &'static Series,
}

impl Default for PrintOptions {
    fn default() -> Self {
        Self {
            resolution: Resolution::Standard,
            auto_cut: true,
            half_cut: false,
            chain: false,
            special_tape_no_cut: false,
            cut_every: 1,
            cut_first_group: None,
            margin_dots: 14,
            mirror: false,
            copies: 1,
            expected_media_type: None,
            series: Default::default(),
        }
    }
}

impl PrintOptions {
    /// Standard single-page settings for the head fitted to the configured model.
    pub(crate) fn for_model(model: &str) -> Result<Self> {
        let series = models::brother_series(model).context("不支持该机型")?;
        Ok(Self {
            auto_cut: series.auto_cut,
            cut_every: u8::from(series.auto_cut),
            series,
            ..Self::default()
        })
    }

    /// How the selected mode feeds the tape; an error where the series has no such mode.
    pub fn feed(&self) -> Result<Feed> {
        let series = self.series;
        match self.resolution {
            Resolution::Standard => Ok(series.standard),
            Resolution::HighResolution => series
                .high_resolution
                .with_context(|| format!("{}不支持高分辨率模式", series.name)),
            Resolution::HighSpeed => series
                .high_speed
                .with_context(|| format!("{}不支持高速模式", series.name)),
            Resolution::HighQuality => {
                ensure!(series.high_quality, "{}不支持高品质模式", series.name);
                Ok(series.standard)
            }
        }
    }

    /// The tube table of the series when the job is for a heat-shrink tube (2:1 or 3:1).
    fn tubes(&self) -> Option<models::brother::Tubes> {
        self.expected_media_type
            .and_then(|kind| self.series.tubes_for(kind))
    }

    /// The FLe die-cut flag table of the series when the job is for FLe 21 × 45 mm (13h).
    fn fle(&self) -> Option<models::brother::DieCutFlag> {
        self.series
            .fle
            .filter(|fle| self.expected_media_type == Some(fle.media_type))
    }

    /// Whether this job targets the dedicated 144-pin PVC industrial tube head (`0x12`).
    pub fn is_pvc_tube(&self) -> bool {
        self.expected_media_type == Some(0x12) && supports_pvc_tube_series(self.series)
    }

    /// Raster bytes per line for the active print head (`18` for PVC tube, else series tape head).
    pub(crate) fn line_bytes(&self) -> usize {
        if self.is_pvc_tube() {
            PVC_TUBE_LINE_BYTES
        } else {
            self.series.line_bytes
        }
    }

    /// `ESC i z` width byte `n3` (`esc_i_z_width_mm` for PVC tube, else `width` verbatim).
    pub(crate) fn print_width(&self, width: u8) -> Result<u8> {
        if self.is_pvc_tube() {
            Ok(pvc_tube_size(width)
                .context("不支持该 PVC 套管规格")?
                .esc_i_z_width_mm)
        } else {
            Ok(width)
        }
    }

    /// Printable pins of the medium the job is for and the pins skipped before them. `width` is the
    /// status width code, which for tape is its width in millimetres.
    pub fn area(&self, width: u8) -> Result<(u32, u32)> {
        if self.is_pvc_tube() {
            let size = pvc_tube_size(width).context("不支持该 PVC 套管规格")?;
            Ok((size.printable_pins, size.skipped_pins))
        } else if let Some(tubes) = self.tubes() {
            self.series.tube(tubes.media_type, width)
        } else if self.fle().is_some() {
            self.series.fle_area(width)
        } else if self.expected_media_type == Some(0x16) {
            ensure!(
                supports_self_laminating_series(self.series) && matches!(width, 24 | 36),
                "自覆膜带仅支持 24/36 mm"
            );
            self.series.tape(width)
        } else {
            self.series.tape(width)
        }
    }

    /// Smallest and largest margin on each end of a label, in dots of the selected feed.
    pub fn margin_limits(&self) -> Result<(u16, u16)> {
        if self.is_pvc_tube() {
            return Ok((PVC_TUBE_MIN_MARGIN_DOTS, PVC_TUBE_MAX_MARGIN_DOTS));
        }
        if let Some(fle) = self.fle() {
            return Ok((fle.margin, fle.margin));
        }
        let (minimum, maximum) = self.feed()?.margin;
        Ok((self.tubes().map_or(minimum, |tubes| tubes.margin), maximum))
    }

    /// Numerical limits for printable raster lines along tape feed. Continuous tape and tubes
    /// subtract both feed margins from the documented total label length; FLe returns its fixed
    /// printable length (496 dots).
    pub fn raster_limits(&self) -> Result<(u32, u32)> {
        self.validate()?;
        if self.is_pvc_tube() {
            return Ok((
                pvc_min_length_dots(self.margin_dots),
                pvc_max_length_dots(self.margin_dots),
            ));
        }
        if let Some(fle) = self.fle() {
            return Ok((fle.raster_lines, fle.raster_lines));
        }
        let (minimum, maximum) = match self.tubes() {
            Some(tubes) => tubes.length,
            None => self.feed()?.length,
        };
        Ok((minimum, maximum - 2 * u32::from(self.margin_dots)))
    }

    pub fn validate(&self) -> Result<()> {
        ensure!((1..=1000).contains(&self.copies), "份数须在 1 到 1000 之间");
        let (minimum, maximum) = self.margin_limits()?;
        crate::protocol::check_margin_dots(self.margin_dots, minimum, maximum, self.feed()?.dpi)?;
        ensure!(
            !self.auto_cut || self.series.auto_cut,
            "{}不支持自动切割",
            self.series.name
        );
        ensure!(
            !self.half_cut || self.series.half_cut,
            "{}不支持半切",
            self.series.name
        );
        let most = self.series.cut_every_max;
        if !self.series.auto_cut {
            ensure!(self.cut_every == 0, "{}不支持自动切割", self.series.name);
        } else if most <= 1 {
            ensure!(
                self.cut_every <= most && (!self.auto_cut || self.cut_every == 1),
                "{}不支持间隔切割",
                self.series.name
            );
        } else {
            ensure!(
                self.cut_every <= most && (!self.auto_cut || self.cut_every > 0),
                "间隔切割须在 1 到 {most} 张之间"
            );
        }
        if let Some(first) = self.cut_first_group {
            ensure!(
                self.auto_cut && self.cut_every > 1 && first >= 1 && first < self.cut_every,
                "首组切割张数须小于间隔张数且至少为 1"
            );
        }
        if self.special_tape_no_cut {
            ensure!(
                !self.auto_cut && !self.half_cut && !self.chain && self.cut_every == 0,
                "特殊色带（不剪切）须关切割和链式"
            );
        }
        if let Some(kind) = self.expected_media_type {
            ensure!(kind != 0x00, "未装标签带");
            if kind == 0x12 {
                ensure!(
                    supports_pvc_tube_series(self.series),
                    "该机型不支持 PVC 套管"
                );
            }
            let handling = handling(self.series, kind).context("不支持该耗材类型")?;
            match handling {
                Handling::Tape => {}
                Handling::SelfLaminating => {
                    ensure!(
                        self.resolution == Resolution::Standard,
                        "自覆膜带仅支持标准模式"
                    );
                }
                Handling::PvcTube => {
                    ensure!(
                        self.resolution == Resolution::Standard
                            && !self.auto_cut
                            && self.cut_every == 0
                            && !self.chain
                            && !self.special_tape_no_cut
                            && !self.mirror,
                        "PVC 套管不自动全切，可选半切"
                    );
                }
                Handling::Scissors | Handling::Tube => {
                    ensure!(
                        self.special_tape_no_cut && self.resolution == Resolution::Standard,
                        "该耗材仅支持标准模式和特殊色带（不剪切）"
                    );
                }
                Handling::Flag => {
                    // FLe pre-cut die-cut flags allow auto-cut per label only;
                    // half-cut, chain, special_tape_no_cut, cut_every != 1, and mirror are invalid.
                    ensure!(
                        self.resolution == Resolution::Standard
                            && self.auto_cut
                            && self.cut_every == 1
                            && !self.half_cut
                            && !self.chain
                            && !self.special_tape_no_cut
                            && !self.mirror,
                        "FLe 模切旗帜仅支持标准模式和全切"
                    );
                }
            }
            ensure!(
                !self.half_cut || supports_half_cut_media(self.series, kind),
                if self.series.hg_tape {
                    "仅覆膜带或 HG 标签带支持半切"
                } else {
                    "仅覆膜带支持半切"
                }
            );
            if self.series.hg_tape && self.resolution != Resolution::Standard {
                ensure!(kind == 0x09, "该打印模式仅支持 HG 标签带");
            }
        }
        Ok(())
    }

    pub fn validate_for_status(&self, status: &BrotherStatus, width: u8) -> Result<()> {
        self.validate()?;
        let model = models::brother_by_status_codes(status.series_code, status.model_code)
            .context("设备型号与所选系列不符")?;
        ensure!(
            model
                .brother()
                .is_some_and(|brother| brother.series == self.series),
            "设备型号与所选系列不符"
        );
        if self.is_pvc_tube() {
            pvc_tube_size(width).context("不支持该 PVC 套管规格")?;
            if status.media_type == 0x12 {
                ensure!(status.media_length_mm == 0, "PVC 套管不支持定长耗材");
                ensure!(status.media_width_code == width, "PVC 套管规格与配置不符");
                if let Some(bay) = super::status::tube_bay_status(status) {
                    ensure!(bay.tube_present(), "未装 PVC 套管");
                    ensure!(bay.ribbon_present(), "未装套管碳带");
                    ensure!(!bay.ribbon_depleted(), "套管碳带已用完");
                }
                media::check_printable_color(status)?;
            } else {
                let bay = super::status::tube_bay_status(status).context("装载耗材与所选不符")?;
                ensure!(bay.tube_present(), "未装 PVC 套管");
                ensure!(bay.ribbon_present(), "未装套管碳带");
                ensure!(!bay.ribbon_depleted(), "套管碳带已用完");
            }
            return Ok(());
        }
        ensure!(status.media_type != 0x00, "未装标签带");
        if let Some(expected) = self.expected_media_type {
            ensure!(status.media_type == expected, "装载耗材与所选不符");
        }
        match handling(self.series, status.media_type) {
            Some(Handling::Tape) | None => media::validate_native_media(status, width)?,
            Some(Handling::PvcTube) => bail!("请为 PVC 套管选择对应耗材类型"),
            Some(Handling::SelfLaminating) => {
                ensure!(
                    supports_self_laminating_model(model.name),
                    "该机型不支持自覆膜带"
                );
                ensure!(
                    self.expected_media_type == Some(0x16),
                    "请为自覆膜带选择对应耗材类型"
                );
                ensure!(status.media_length_mm == 0, "当前耗材仅支持连续带");
                ensure!(
                    status.media_width_code == width
                        && matches!(width, 24 | 36)
                        && self.series.tape(width).is_ok(),
                    "自覆膜带仅支持 24/36 mm"
                );
                media::check_printable_color(status)?;
            }
            Some(Handling::Flag) => {
                let fle = self.series.fle.context("该系列不支持 FLe 模切旗帜")?;
                ensure!(
                    self.expected_media_type == Some(fle.media_type),
                    "请为 FLe 模切旗帜选择对应耗材类型"
                );
                ensure!(
                    status.media_width_code == width
                        && width == fle.width_code
                        && status.media_length_mm == fle.length_mm,
                    "FLe 模切旗帜规格与设备不符"
                );
                media::check_printable_color(status)?;
            }
            Some(special) => {
                if special == Handling::Tube {
                    ensure!(
                        supports_tube_model(model.name, status.media_type),
                        "该机型不支持该热缩管"
                    );
                }
                ensure!(
                    self.expected_media_type == Some(status.media_type),
                    "请为当前耗材选择对应耗材类型"
                );
                ensure!(status.media_length_mm == 0, "当前耗材仅支持连续带");
                ensure!(
                    status.media_width_code == width
                        && match (special, status.media_type) {
                            (Handling::Tube, kind) => self.series.tube(kind, width).is_ok(),
                            (_, 0x04) => {
                                matches!(width, 12 | 18) && self.series.tape(width).is_ok()
                            }
                            (_, 0x15) => {
                                matches!(width, 12 | 24) && self.series.tape(width).is_ok()
                            }
                            _ => false,
                        },
                    "装载耗材规格不支持或与所选不符"
                );
                media::check_printable_color(status)?;
            }
        }
        ensure!(
            !self.half_cut || supports_half_cut_media(self.series, status.media_type),
            if self.series.hg_tape {
                "仅覆膜带或 HG 标签带支持半切"
            } else {
                "仅覆膜带支持半切"
            }
        );
        if self.resolution != Resolution::Standard {
            ensure!(
                allows_advanced_modes_for(self.series, status),
                if self.series.hg_tape {
                    "该打印模式仅支持 HG 标签带"
                } else {
                    "该打印模式仅支持黑字覆膜带"
                }
            );
        }
        if self.series.reports_power
            && matches!(
                self.resolution,
                Resolution::HighResolution | Resolution::HighSpeed
            )
        {
            ensure!(status.battery_level == 4, "该打印模式需接通交流电源");
        }
        Ok(())
    }

    pub(crate) fn various_mode(&self) -> u8 {
        (u8::from(self.auto_cut) * 0x40) | (u8::from(self.mirror) * 0x80)
    }

    pub(crate) fn advanced_mode(&self) -> u8 {
        u8::from(self.resolution == Resolution::HighSpeed)
            | (u8::from(self.half_cut) * 0x04)
            | (u8::from(!self.chain) * 0x08)
            | (u8::from(self.special_tape_no_cut) * 0x10)
            | (u8::from(self.resolution == Resolution::HighResolution) * 0x40)
    }

    /// ESC i z valid-flag byte (n1) and media-type byte (n2), per Raster Reference 1.02 p.33:
    /// `PI_KIND=0x02`, `PI_WIDTH=0x04`, `PI_LENGTH=0x08`, `PI_QUALITY=0x40`, `PI_RECOVER=0x80`.
    pub(crate) fn print_media(&self) -> (u8, u8) {
        let fine = matches!(
            self.resolution,
            Resolution::HighResolution | Resolution::HighSpeed
        );
        if let Some(fle) = self.fle() {
            // PI_RECOVER (0x80) | PI_LENGTH (0x08) | PI_WIDTH (0x04) | PI_KIND (0x02) = 0x8E;
            // n2 = 0x13 (FLe), n3 = 0x15 (21), n4 = 0x2D (45) from print_length().
            (0x8e, fle.media_type)
        } else if self.is_pvc_tube() {
            // PI_RECOVER (0x80) | PI_WIDTH (0x04) | PI_KIND (0x02) = 0x86; n2 = 0x12 (PVC tube).
            (0x86, 0x12)
        } else if let Some(tubes) = self.tubes() {
            // PI_RECOVER | PI_WIDTH | PI_KIND = 0x86; n2 = 0x11 (HS 2:1) or 0x17 (HS 3:1).
            (0x86, tubes.media_type)
        } else if let (true, Some(kind)) = (fine, self.series.fine_feed_kind) {
            (0x86, kind) // Valid material + width + bidirectional; laminated only.
        } else if self.resolution == Resolution::HighQuality {
            // Sets PI_QUALITY (0x40) for print-quality priority mode; Raster Reference 1.02 marks
            // this bit unused, so HighQuality is only enabled on series where the vendor supports it.
            (0xc4, 0x00)
        } else {
            (0x84, 0x00) // Standard continuous tape: width + bidirectional.
        }
    }

    /// ESC i z media-length byte (n4): 2Dh (45 mm) for FLe die-cut flag, 0 for continuous media.
    pub(crate) fn print_length(&self) -> u8 {
        self.fle().map_or(0, |fle| fle.length_mm)
    }

    /// Planned page-boundary actions, not measured cutter positions. The model's
    /// rev04 manual pp14–15 takes precedence over the conflicting generic FAQ.
    pub(crate) fn cut_plan(&self, count: usize) -> (Vec<bool>, Vec<bool>) {
        if self.is_pvc_tube() {
            return (vec![false; count], vec![self.half_cut; count]);
        }
        let first_group = self
            .cut_first_group
            .map(usize::from)
            .unwrap_or_else(|| usize::from(self.cut_every));
        let mut full = Vec::with_capacity(count);
        let mut half = Vec::with_capacity(count);
        for page in 1..=count {
            let delivered = page < count || !self.chain;
            let periodic = self.auto_cut
                && self.cut_every > 0
                && page >= first_group
                && (page - first_group).is_multiple_of(usize::from(self.cut_every));
            full.push(
                self.series.auto_cut
                    && !self.special_tape_no_cut
                    && delivered
                    && (periodic || (page == count && !self.chain)),
            );
            half.push(
                self.series.half_cut && !self.special_tape_no_cut && self.half_cut && delivered,
            );
        }
        (full, half)
    }
}
