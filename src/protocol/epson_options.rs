//! LW-Print SDK 1.8.0 options and material constraints.
use super::EpsonStatus;
use crate::models::{Epson, EpsonFamily, EpsonSpeedSupport};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

#[path = "epson_codec.rs"]
mod codec;
#[path = "epson_codec_20b_nospeed.rs"]
pub mod codec_20b_nospeed;
#[path = "epson_codec_l1.rs"]
pub mod codec_l1;
#[path = "epson_codec_l2.rs"]
pub mod codec_l2;
#[path = "epson_codec_l5.rs"]
pub mod codec_l5;
#[path = "epson_codec_z900.rs"]
pub mod codec_z900;
#[path = "epson_media_constraints.rs"]
mod media_constraints;
#[path = "epson_precut.rs"]
pub mod precut;
pub use codec::{BigRollDieCutSpec, PlannedJob, big_roll_die_cut_spec, big_roll_spec_from_status};
pub use codec_l2::Pro100MediaSpec;
pub use codec_z900::Z900DieCutSpec;
pub(crate) use media_constraints::LOW_SPEED_FROM_WIDTH_MM;
pub use media_constraints::{
    MediaConstraints, MediaSupport, RecommendedSettings, is_big_roll_present,
    is_unsupported_big_roll,
};

/// Dispatches page planning to the sub-family encoder for `model`.
/// Level 3 and Level 4 models route directly to the untouched baseline codec.
pub fn plan_pages(
    model: &str,
    pages: &[(u32, u32, usize)],
    order: &[usize],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
) -> Result<PlannedJob> {
    plan_pages_with_leading(model, pages, order, tape_width_mm, copies, options, None)
}

/// Dispatches page planning with optional per-source-page leading blank counts (in send order)
/// so `encoded_bytes` and `leading_pad_dots` match `encode_pages` exactly when `pre_print_cut`
/// is disabled.
pub fn plan_pages_with_leading(
    model: &str,
    pages: &[(u32, u32, usize)],
    order: &[usize],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
    leading_blanks: Option<&[u32]>,
) -> Result<PlannedJob> {
    match super::profile(model)?.family {
        EpsonFamily::L4_78b | EpsonFamily::L3_20b => codec::plan_pages_with_leading(
            model,
            pages,
            order,
            tape_width_mm,
            copies,
            options,
            leading_blanks,
        ),
        EpsonFamily::Usb20bZ900 => codec_z900::plan_pages_with_leading(
            model,
            pages,
            order,
            tape_width_mm,
            copies,
            options,
            leading_blanks,
        ),
        EpsonFamily::L1_8b => codec_l1::plan_pages_with_leading(
            model,
            pages,
            order,
            tape_width_mm,
            copies,
            options,
            leading_blanks,
        ),
        EpsonFamily::Usb20bNoSpeed => codec_20b_nospeed::plan_pages_with_leading(
            model,
            pages,
            order,
            tape_width_mm,
            copies,
            options,
            leading_blanks,
        ),
        EpsonFamily::L5Bt2Ble => codec_l5::plan_pages_with_leading(
            model,
            pages,
            order,
            tape_width_mm,
            copies,
            options,
            leading_blanks,
        ),
        EpsonFamily::L2Pro100_12b => codec_l2::plan_pages_with_leading(
            model,
            pages,
            order,
            tape_width_mm,
            copies,
            options,
            leading_blanks,
        ),
    }
}

/// Unified page planning entry that accepts the current device status (required for Pro100 pre-cut
/// and LW-Z5000/Z5010 big-roll die-cut wire geometry).
pub fn plan_pages_with_status(
    model: &str,
    pages: &[(u32, u32, usize)],
    order: &[usize],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
    status: &EpsonStatus,
) -> Result<PlannedJob> {
    plan_pages_with_status_and_leading(
        model,
        pages,
        order,
        tape_width_mm,
        copies,
        options,
        status,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn plan_pages_with_status_and_leading(
    model: &str,
    pages: &[(u32, u32, usize)],
    order: &[usize],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
    status: &EpsonStatus,
    leading_blanks: Option<&[u32]>,
) -> Result<PlannedJob> {
    match super::profile(model)?.family {
        EpsonFamily::L4_78b | EpsonFamily::L3_20b => codec::plan_pages_with_status_and_leading(
            model,
            pages,
            order,
            tape_width_mm,
            copies,
            options,
            status,
            leading_blanks,
        ),
        EpsonFamily::Usb20bZ900 => codec_z900::plan_pages_with_media_and_leading(
            model,
            pages,
            order,
            tape_width_mm,
            copies,
            options,
            status.media_type,
            leading_blanks,
        ),
        EpsonFamily::L2Pro100_12b => {
            let pro_opt_precut = status
                .raw_fields
                .get("PRO_OPT")
                .is_some_and(|v| v & 0x80 != 0);
            codec_l2::plan_pages_with_media_and_leading(
                model,
                pages,
                order,
                tape_width_mm,
                copies,
                options,
                status.media_type,
                pro_opt_precut,
                leading_blanks,
            )
        }
        _ => plan_pages_with_leading(
            model,
            pages,
            order,
            tape_width_mm,
            copies,
            options,
            leading_blanks,
        ),
    }
}

/// Dispatches page encoding to the sub-family encoder for `model`.
/// Level 3 and Level 4 models route directly to the untouched baseline codec.
/// Wide-format `L2Pro100_12b` models require [`encode_pages_with_status`] so `TR`/`IR` are never dropped.
pub fn encode_pages(
    model: &str,
    pages: &[&[u8]],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
) -> Result<EncodedJob> {
    let encode = match super::profile(model)?.family {
        EpsonFamily::L4_78b | EpsonFamily::L3_20b => codec::encode_pages,
        EpsonFamily::Usb20bZ900 => codec_z900::encode_pages,
        EpsonFamily::L1_8b => codec_l1::encode_pages,
        EpsonFamily::Usb20bNoSpeed => codec_20b_nospeed::encode_pages,
        EpsonFamily::L5Bt2Ble => codec_l5::encode_pages,
        EpsonFamily::L2Pro100_12b => bail!("该机型编码须传入当前设备状态"),
    };
    encode(model, pages, tape_width_mm, copies, options)
}

/// Unified page encoding entry that accepts the current device status.
/// Required for `L2Pro100_12b` (`TR`/`IR`/`PRO_OPT`), `L4_78b` big-roll die-cut (`TR=151`/`BTK`),
/// `Usb20bZ900` 36 mm die-cut (`TR=96..=98`), and `TR=16` self-laminating clear-zone masking.
pub fn encode_pages_with_status(
    model: &str,
    pages: &[&[u8]],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
    status: &EpsonStatus,
) -> Result<EncodedJob> {
    encode_pages_with_status_options(model, pages, tape_width_mm, copies, options, status, false)
}

/// Like [`encode_pages_with_status`], optionally rendering per-source effective preview PNGs in
/// the exact same encoding pass.
pub(crate) fn encode_pages_with_status_options(
    model: &str,
    pages: &[&[u8]],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
    status: &EpsonStatus,
    capture_previews: bool,
) -> Result<EncodedJob> {
    match super::profile(model)?.family {
        EpsonFamily::L2Pro100_12b => {
            ensure!(status.model == model, "设备状态与所选机型不符");
            let expected_tw = codec_l2::tape_width_code(tape_width_mm)?;
            ensure!(
                status.media_width_mm == Some(tape_width_mm)
                    && status.media_width_code == expected_tw,
                "装载带宽与任务不符"
            );
            let ink_ribbon = status
                .raw_fields
                .get("IR")
                .copied()
                .and_then(|value| u8::try_from(value).ok())
                .context("缺少耗材信息")?;
            let pro_opt_precut = status
                .raw_fields
                .get("PRO_OPT")
                .is_some_and(|v| v & 0x80 != 0);
            codec_l2::encode_pages_with_media_options(
                model,
                pages,
                tape_width_mm,
                copies,
                options,
                status.media_type,
                ink_ribbon,
                pro_opt_precut,
                capture_previews,
            )
        }
        EpsonFamily::L4_78b | EpsonFamily::L3_20b => codec::encode_pages_with_status_options(
            model,
            pages,
            tape_width_mm,
            copies,
            options,
            status,
            capture_previews,
        ),
        family @ (EpsonFamily::Usb20bZ900
        | EpsonFamily::L1_8b
        | EpsonFamily::L5Bt2Ble
        | EpsonFamily::Usb20bNoSpeed) => {
            let encode = match family {
                EpsonFamily::Usb20bZ900 => codec_z900::encode_pages_with_media_options,
                EpsonFamily::L1_8b => codec_l1::encode_pages_with_media_options,
                EpsonFamily::L5Bt2Ble => codec_l5::encode_pages_with_media_options,
                EpsonFamily::Usb20bNoSpeed => codec_20b_nospeed::encode_pages_with_media_options,
                _ => unreachable!(),
            };
            encode(
                model,
                pages,
                tape_width_mm,
                copies,
                options,
                status.media_type,
                capture_previews,
            )
        }
    }
}

/// Like [`encode_pages`], optionally rendering per-source effective preview PNGs in the exact
/// same encoding pass.
pub(crate) fn encode_pages_options(
    model: &str,
    pages: &[&[u8]],
    tape_width_mm: u8,
    copies: u16,
    options: &EpsonOptions,
    capture_previews: bool,
) -> Result<EncodedJob> {
    let media_type = options.expected_media_type.unwrap_or(0);
    match super::profile(model)?.family {
        EpsonFamily::L4_78b | EpsonFamily::L3_20b => codec::encode_pages_options(
            model,
            pages,
            tape_width_mm,
            copies,
            options,
            capture_previews,
        ),
        EpsonFamily::Usb20bZ900 => codec_z900::encode_pages_with_media_options(
            model,
            pages,
            tape_width_mm,
            copies,
            options,
            media_type,
            capture_previews,
        ),
        EpsonFamily::L1_8b => codec_l1::encode_pages_with_media_options(
            model,
            pages,
            tape_width_mm,
            copies,
            options,
            media_type,
            capture_previews,
        ),
        EpsonFamily::Usb20bNoSpeed => codec_20b_nospeed::encode_pages_with_media_options(
            model,
            pages,
            tape_width_mm,
            copies,
            options,
            media_type,
            capture_previews,
        ),
        EpsonFamily::L5Bt2Ble => codec_l5::encode_pages_with_media_options(
            model,
            pages,
            tape_width_mm,
            copies,
            options,
            media_type,
            capture_previews,
        ),
        EpsonFamily::L2Pro100_12b => bail!("该机型编码须传入当前设备状态"),
    }
}

pub const MAX_OUTPUT_PAGES: usize = 1000;
pub const MAX_INPUT_BYTES: usize = 20 * 1024 * 1024;
pub const MAX_ENCODED_BYTES: usize = 64 * 1024 * 1024;
pub const SCISSORS_REASON: &str = "缎带与烫印带请用剪刀裁切";
pub const SCISSORS_EVIDENCE: &str = "官方耗材说明";
pub const MAGNETIC_CUT_REASON: &str = "磁性标签带请手动裁切，关闭全切和半切";
pub const TRANSFER_MIRROR_REASON: &str = "转印带需开启镜像打印";
pub const HALF_CUT_36MM_TO_REASON: &str = "36 mm 标签带不支持半切";
pub const HALF_CUT_36MM_TO_EVIDENCE: &str = "";
pub const UNREADABLE_LIMITS: &str = "耗材限制未知，请按带盒说明设置";

/// Whether the loaded media on `profile` supports user-adjustable die-cut label alignment (`l`).
pub fn supports_die_cut_alignment(profile: &Epson, status: &EpsonStatus) -> bool {
    match profile.family {
        EpsonFamily::L4_78b => big_roll_spec_from_status(status).is_some(),
        EpsonFamily::Usb20bZ900 => status
            .media_width_mm
            .is_some_and(|w| codec_z900::die_cut_spec(w, status.media_type).is_some()),
        _ => false,
    }
}

/// On 36 mm tape (TW == 6) with status byte TO bit 0x80 set, half-cut is disallowed.
/// The platform refuses half-cut rather than silently rewriting the job's C command.
pub(crate) fn half_cut_forbidden_36mm_to(status: &EpsonStatus) -> bool {
    (status.media_width_code == 6 || status.media_width_mm == Some(36))
        && status
            .raw_fields
            .get("TO")
            .is_some_and(|value| value & 0x80 != 0)
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Speed {
    #[default]
    High,
    Middle,
    Low,
}
impl Speed {
    pub fn wire_value(self) -> u8 {
        match self {
            Self::High => 0,
            Self::Low => 1,
            Self::Middle => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CutMode {
    #[default]
    EachLabel,
    AfterJob,
    None,
    EveryN,
}

fn is_zero_i8(v: &i8) -> bool {
    *v == 0
}

fn default_pre_print_cut() -> bool {
    true
}

fn is_true(v: &bool) -> bool {
    *v
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct EpsonOptions {
    pub speed: Speed,
    pub density: i8,
    pub cut_mode: CutMode,
    pub cut_every_n: Option<u16>,
    /// Optional leading short group size (`1 <= F < cut_every_n`) used by continuations so
    /// periodic cut boundaries stay in phase with the original job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut_first_group_n: Option<u16>,
    pub half_cut: bool,
    pub half_cut_continuous: bool,
    /// Half-cut error / full-cut detection ("半切异常（全切检测）"), native command v=0/1.
    /// Independent of continuous half-cut (X); false is this platform's default.
    pub half_cut_error_detection: bool,
    /// Drop stop ("智能感应裁切") on LW-Z5000 / LW-Z5010, native command Y=0/1.
    /// Only valid with CutMode::EachLabel and half_cut=false, and disabled when a winder is fitted.
    pub drop_stop: bool,
    /// Pre-print leading-tape cut toggle (`true` = official default; `false` = pad leading blank
    /// margin on the first label of every native group to at least head-to-cutter distance while
    /// keeping the official 5 `C` command combinations unchanged).
    #[serde(default = "default_pre_print_cut", skip_serializing_if = "is_true")]
    pub pre_print_cut: bool,
    /// Software horizontal mirror before SDK's 90-degree raster rotation.
    pub mirror: bool,
    /// Reverses source-page order within each copy; callers with preordered pages keep false.
    pub reverse_order: bool,
    /// Explicit acknowledgement of a difference from a nonzero cartridge recommendation.
    /// Never overrides a cutter prohibition or an unsupported material.
    pub acknowledge_media_recommendations: bool,
    /// Die-cut cross-axis alignment offset (`-5..=5`), emitted in job command `l`.
    #[serde(default, skip_serializing_if = "is_zero_i8")]
    pub die_cut_width_offset: i8,
    /// Die-cut feed-axis alignment offset (`-5..=5`), emitted in job command `l`.
    #[serde(default, skip_serializing_if = "is_zero_i8")]
    pub die_cut_length_offset: i8,
    /// Optional media type (`TR`) hint for planning fixed-size or special-width media.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_media_type: Option<u8>,
}

impl Default for EpsonOptions {
    fn default() -> Self {
        Self {
            speed: Speed::default(),
            density: 0,
            cut_mode: CutMode::default(),
            cut_every_n: None,
            cut_first_group_n: None,
            half_cut: false,
            half_cut_continuous: false,
            half_cut_error_detection: false,
            drop_stop: false,
            pre_print_cut: true,
            mirror: false,
            reverse_order: false,
            acknowledge_media_recommendations: false,
            die_cut_width_offset: 0,
            die_cut_length_offset: 0,
            expected_media_type: None,
        }
    }
}

/// Cut modes permitted for the current Epson media constraints and big-roll spec.
/// Official driver behavior restricts short big-roll die-cut (`BTK=100/101`) to
/// after-job or no cut; `EveryN` is disallowed alongside `EachLabel`.
pub fn allowed_cut_modes(
    constraints: &MediaConstraints,
    big_roll_spec: Option<BigRollDieCutSpec>,
) -> &'static [CutMode] {
    if !constraints.full_cut_allowed {
        &[CutMode::None]
    } else if big_roll_spec.is_some_and(|spec| !spec.each_label_cut_allowed) {
        &[CutMode::AfterJob, CutMode::None]
    } else {
        &[
            CutMode::EachLabel,
            CutMode::AfterJob,
            CutMode::EveryN,
            CutMode::None,
        ]
    }
}

/// Whether half-cut error (full-cut) detection (`v` command) is permitted for `profile`
/// under the loaded media constraints.
pub const fn supports_half_cut_error_detection(
    profile: &Epson,
    constraints: &MediaConstraints,
) -> bool {
    profile.half_cut_error_detection && constraints.half_cut_allowed && constraints.full_cut_allowed
}

pub(crate) use super::frames::{command, supported_widths_for_media};

impl EpsonOptions {
    pub fn validate(&self, copies: u16, input_pages: usize) -> Result<usize> {
        ensure!((1..=99).contains(&copies), "份数须在 1 到 99 之间");
        ensure!(
            (1..=MAX_OUTPUT_PAGES).contains(&input_pages),
            "打印须在 1 到 1000 张内"
        );
        let total = input_pages
            .checked_mul(usize::from(copies))
            .context("打印张数超出上限")?;
        ensure!(total <= MAX_OUTPUT_PAGES, "总张数须在 1000 张以内");
        ensure!((-5..=5).contains(&self.density), "浓度须在 -5 到 5 之间");
        ensure!(
            (-5..=5).contains(&self.die_cut_width_offset)
                && (-5..=5).contains(&self.die_cut_length_offset),
            "模切对齐偏移须在 -5 到 5 之间"
        );
        match self.cut_mode {
            CutMode::EveryN => {
                let Some(n) = self.cut_every_n.filter(|n| (1..=1000).contains(n)) else {
                    bail!("间隔切割须在 1 到 1000 张之间");
                };
                if let Some(first) = self.cut_first_group_n {
                    ensure!(
                        first >= 1 && first < n,
                        "首组切割张数须小于间隔张数且至少为 1"
                    );
                }
                ensure!(!self.half_cut, "间隔切割不支持同时半切");
            }
            _ => {
                ensure!(self.cut_every_n.is_none(), "仅间隔切割可设置间隔张数");
                ensure!(
                    self.cut_first_group_n.is_none(),
                    "仅间隔切割可设置首组切割张数"
                );
            }
        }
        ensure!(
            self.cut_mode != CutMode::None || !self.half_cut,
            "不切割时不能开启半切"
        );
        ensure!(
            self.pre_print_cut || self.cut_mode != CutMode::None,
            "不切割时不支持关闭打印前裁切"
        );
        ensure!(
            !self.half_cut_continuous || self.half_cut,
            "连续半切须先开启半切"
        );
        ensure!(
            !self.drop_stop || (self.cut_mode == CutMode::EachLabel && !self.half_cut),
            "智能感应裁切仅支持全切且不半切"
        );
        Ok(total)
    }

    /// A setting the model's command set cannot express is refused, never dropped or approximated.
    pub fn validate_model(&self, profile: &Epson) -> Result<()> {
        match profile.speed_support {
            EpsonSpeedSupport::HighLowMedium => {}
            EpsonSpeedSupport::HighLow => {
                ensure!(self.speed != Speed::Middle, "该机型不支持中速");
            }
            EpsonSpeedSupport::Fixed => {
                ensure!(self.speed != Speed::Middle, "该机型不支持中速");
                ensure!(self.speed != Speed::Low, "该机型不支持低速");
            }
        }
        ensure!(!self.half_cut || profile.half_cut, "该机型不支持半切");
        ensure!(
            !self.half_cut_continuous || profile.continuous_half_cut,
            "该机型不支持连续半切"
        );
        ensure!(
            !self.half_cut_error_detection || profile.half_cut_error_detection,
            "该机型不支持半切异常检测"
        );
        ensure!(
            !self.drop_stop || profile.drop_stop,
            "该机型不支持智能感应裁切"
        );
        let has_align = self.die_cut_width_offset != 0 || self.die_cut_length_offset != 0;
        ensure!(
            !has_align
                || matches!(
                    profile.family,
                    EpsonFamily::L4_78b | EpsonFamily::Usb20bZ900
                ),
            "该机型不支持模切标签对齐"
        );
        Ok(())
    }

    pub fn from_media(status: &EpsonStatus) -> Result<Self> {
        let constraints = MediaConstraints::from_status(status)?;
        let cut_mode = allowed_cut_modes(&constraints, codec::big_roll_spec_from_status(status))[0];
        let suggested = constraints.recommended_settings;
        Ok(Self {
            cut_mode,
            speed: suggested.speed,
            density: suggested.density,
            mirror: suggested.mirror,
            ..Self::default()
        })
    }

    pub fn validate_media(&self, status: &EpsonStatus) -> Result<()> {
        self.validate_media_rules(status, &MediaConstraints::from_status(status)?)
    }

    pub(crate) fn validate_media_rules(
        &self,
        status: &EpsonStatus,
        constraints: &MediaConstraints,
    ) -> Result<()> {
        self.validate(1, 1)?;
        let big_roll_spec = codec::big_roll_spec_from_status(status);
        ensure!(!is_unsupported_big_roll(status), "暂不支持非模切大卷耗材");
        // A Normal class is not a claim about background artwork or substrate composition.
        ensure!(
            constraints.native_material_supported,
            "当前耗材暂不支持打印"
        );
        if constraints.manual_cut_only {
            ensure!(
                self.cut_mode == CutMode::None && !self.half_cut && !self.half_cut_continuous,
                "{SCISSORS_REASON}"
            );
        }
        if constraints.magnetic {
            ensure!(
                self.cut_mode == CutMode::None && !self.half_cut && !self.half_cut_continuous,
                "{MAGNETIC_CUT_REASON}"
            );
        }
        let allowed_cuts = allowed_cut_modes(constraints, big_roll_spec);
        if !allowed_cuts.contains(&self.cut_mode) {
            if !constraints.full_cut_allowed {
                bail!("当前耗材不支持全切");
            }
            bail!("该模切仅支持结束后切断或不切割");
        }
        let (_, profile) = super::entry(&status.model)?;
        self.validate_model(profile)?;
        if self.die_cut_width_offset != 0 || self.die_cut_length_offset != 0 {
            ensure!(
                supports_die_cut_alignment(profile, status),
                "当前耗材不支持模切标签对齐"
            );
        }
        if !self.pre_print_cut {
            ensure!(constraints.full_cut_allowed, "当前耗材不支持裁切");
            let width_mm = status.media_width_mm.unwrap_or(0);
            ensure!(
                !precut::is_fixed_length_media(profile, width_mm, status.media_type, Some(status)),
                "模切耗材不支持关闭打印前裁切"
            );
        }
        if self.half_cut && half_cut_forbidden_36mm_to(status) {
            bail!("{HALF_CUT_36MM_TO_REASON}");
        }
        let to_ok = if profile.status_has_to() {
            status
                .raw_fields
                .get("TO")
                .is_some_and(|value| value & 0x80 == 0)
        } else {
            status
                .raw_fields
                .get("TO")
                .is_none_or(|value| value & 0x80 == 0)
        };
        ensure!(to_ok, "请在设备上确认带宽后再打印");
        if self.half_cut {
            ensure!(constraints.half_cut_allowed, "当前耗材不支持半切");
        }
        if self.half_cut_error_detection {
            ensure!(
                supports_half_cut_error_detection(profile, constraints),
                "当前耗材不支持半切异常检测"
            );
        }
        if status.raw_fields.get("TWS") == Some(&1) {
            ensure!(!self.drop_stop, "已装复卷机，不能开启智能感应裁切");
            ensure!(constraints.winder_allowed, "当前耗材不支持复卷机");
        }
        let raw = constraints.suggestion_bits();
        let suggested = &constraints.recommended_settings;
        let mirror_suggested = (raw & 2) != 0 || status.media_type == 1;
        let differs = ((raw & (4 | 64)) != 0 && self.speed != suggested.speed)
            || (raw & 8 != 0 && self.density != suggested.density)
            || (mirror_suggested && self.mirror != suggested.mirror);
        ensure!(
            !differs || self.acknowledge_media_recommendations,
            "设置与耗材要求不同，请先确认"
        );
        Ok(())
    }

    pub(crate) fn sdk_cut_parameters(&self) -> [u8; 4] {
        // Cut command 'C' parameters matching LW-Print SDK 1.8.0.
        match (self.cut_mode, self.half_cut) {
            (CutMode::EachLabel, false) => [1, 1, 1, 1],
            (CutMode::EachLabel, true) => [2, 2, 1, 1],
            (CutMode::AfterJob | CutMode::EveryN, false) => [1, 0, 1, 1],
            (CutMode::AfterJob, true) => [2, 0, 1, 1],
            (CutMode::None, _) => [0, 0, 0, 0],
            (CutMode::EveryN, true) => unreachable!("validated unsupported combination"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct EncodedGroup {
    pub data: Vec<u8>,
    pub expected_pages: u16,
    pub page_indices: Vec<usize>,
}

#[derive(Debug, Clone)]
pub struct EncodedJob {
    pub groups: Vec<EncodedGroup>,
    pub total_pages: u16,
    pub encoded_bytes: usize,
    /// Planned full-cut boundaries per output page from the selected cut strategy.
    pub cut_after: Vec<bool>,
    /// None means half-cut is requested, but exact physical placement is not documented/calibrated.
    pub half_cut_after: Vec<Option<bool>>,
    pub half_cut_requested: bool,
    /// Extra leading all-white columns prepended to each output page when `pre_print_cut` is off.
    pub leading_pad_dots: Vec<u32>,
    /// Whether the firmware will perform a pre-print leading-tape cut before each output page.
    pub pre_print_cut_before: Vec<bool>,
    /// Authoritative per-page output records emitted in the same pass as wire bytes.
    pub page_records: Vec<crate::protocol::page_record::EncodedPageRecord>,
    /// Per-source effective preview PNGs (populated only when requested).
    pub source_previews: Vec<crate::protocol::page_record::EffectivePagePreview>,
    pub warnings: Vec<String>,
}
