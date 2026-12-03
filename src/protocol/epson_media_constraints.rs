//! Epson cartridge media constraints and material-support table derived from device status.
use super::{
    EpsonStatus, HALF_CUT_36MM_TO_REASON, MAGNETIC_CUT_REASON, SCISSORS_REASON, Speed,
    TRANSFER_MIRROR_REASON, UNREADABLE_LIMITS, codec, codec_l2, half_cut_forbidden_36mm_to,
    supported_widths_for_media,
};
use crate::models::{Epson, EpsonFamily, Model};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecommendedSettings {
    pub speed: Speed,
    pub density: i8,
    pub mirror: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaConstraints {
    /// False when the model's status has no cartridge option bytes. Then no cut prohibition or
    /// suggested setting of the loaded tape is known: the cut flags below only reflect the scissors
    /// rule, the suggested settings are the platform defaults and `raw_tape_options` is absent.
    pub limits_readable: bool,
    pub manual_cut_only: bool,
    pub full_cut_allowed: bool,
    pub half_cut_allowed: bool,
    pub winder_allowed: bool,
    pub magnetic: bool,
    pub big_roll: bool,
    pub recommended_settings: RecommendedSettings,
    pub raw_tape_options: Option<u8>,
    pub automatic_pattern_identification: bool,
    pub native_material_supported: bool,
    pub material_support: Vec<MediaSupport>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaSupport {
    pub code: u8,
    pub name: String,
    pub native_print_enabled: bool,
    pub native_widths_mm: Vec<u8>,
    pub evidence: String,
}

fn material_support(model: &Model, profile: &Epson) -> Vec<MediaSupport> {
    [
        0, 1, 16, 17, 64, 80, 81, 82, 83, 84, 85, 86, 87, 88, 96, 97, 98, 112, 113, 114, 115, 116,
        117, 118, 128, 144, 145, 146, 147, 148, 149, 150, 151,
    ]
    .into_iter()
    .map(|code| {
        let widths = supported_widths_for_media(model, profile, code);
        let enabled = !widths.is_empty();
        MediaSupport {
            code,
            name: super::super::media_name(code).unwrap_or("未知").into(),
            native_print_enabled: enabled,
            native_widths_mm: widths,
            evidence: super::super::frames::media_evidence(code, enabled).into(),
        }
    })
    .collect()
}

/// Tape this wide starts at low speed. It is a default, not a cartridge rule: the operator may
/// pick another speed without acknowledging anything.
pub(crate) const LOW_SPEED_FROM_WIDTH_MM: u8 = 36;

fn default_speed(status: &EpsonStatus, cartridge: Speed) -> Speed {
    if status
        .media_width_mm
        .is_some_and(|mm| mm >= LOW_SPEED_FROM_WIDTH_MM)
    {
        Speed::Low
    } else {
        cartridge
    }
}

/// Returns `true` when the status reports an installed big-roll supply (`BR != 0` or `TS` bit 4).
pub fn is_big_roll_present(status: &EpsonStatus) -> bool {
    status.is_big_roll
        || status
            .raw_fields
            .get("TS")
            .is_some_and(|switches| switches & 0x10 != 0)
}

/// Single media-support predicate shared by print validation, status decode, and `DeviceState`:
/// returns `true` iff a big roll is installed AND this model/supply is NOT supported for printing.
pub fn is_unsupported_big_roll(status: &EpsonStatus) -> bool {
    if !is_big_roll_present(status) {
        return false;
    }
    let Ok((_, profile)) = super::super::entry(&status.model) else {
        return true;
    };
    if !profile.extended_status {
        return true;
    }
    codec::big_roll_spec_from_status(status).is_none()
}

impl MediaConstraints {
    pub fn from_status(status: &EpsonStatus) -> Result<Self> {
        let (model, profile) = super::super::entry(&status.model)?;
        let manual_cut_only = matches!(status.media_type, 146 | 150);
        let half_cut_36mm_to = half_cut_forbidden_36mm_to(status);
        let pro100_precut = profile.status_layout == crate::models::EpsonStatusLayout::Binary12
            && status
                .raw_fields
                .get("PRO_OPT")
                .is_some_and(|value| value & 0x80 != 0);
        let media_forbids_half_cut = matches!(
            status.media_type,
            1 | 16 | 82 | 84..=88 | 96..=98 | 112..=118 | 146 | 147 | 149 | 150 | 151
        ) || pro100_precut;
        let allowed_widths = supported_widths_for_media(model, profile, status.media_type);
        let width_ok = status
            .media_width_mm
            .is_some_and(|w| allowed_widths.contains(&w));
        let mut warnings = Vec::new();
        if !profile.extended_status {
            let ts_magnetic = if profile.status_has_ts() {
                let switches = status
                    .raw_fields
                    .get("TS")
                    .copied()
                    .and_then(|n| u8::try_from(n).ok())
                    .context("读取耗材信息失败")?;
                switches & 0x20 != 0
            } else {
                false
            };
            let big_roll = is_big_roll_present(status);
            let magnetic = status.media_type == 147 || ts_magnetic;
            let (t8o_no_full_cut, t8o_no_half_cut) = if profile.status_has_t8o_safety() {
                let t8o = status
                    .raw_fields
                    .get("T8O")
                    .copied()
                    .and_then(|n| u8::try_from(n).ok())
                    .context("读取耗材信息失败")?;
                ensure!(t8o & 0x80 == 0, "当前耗材信息无法识别");
                (t8o & 0x20 != 0, t8o & 0x10 != 0)
            } else {
                (false, false)
            };
            warnings.push(UNREADABLE_LIMITS.to_owned());
            if manual_cut_only {
                warnings.push(SCISSORS_REASON.into());
            }
            if magnetic {
                warnings.push(MAGNETIC_CUT_REASON.into());
            }
            if status.media_type == 1 {
                warnings.push(TRANSFER_MIRROR_REASON.into());
            }
            if half_cut_36mm_to {
                warnings.push(HALF_CUT_36MM_TO_REASON.into());
            }
            let native_ok = if big_roll {
                false
            } else if profile.family == EpsonFamily::L2Pro100_12b {
                status.media_width_mm.is_some_and(|w| {
                    codec_l2::media_spec(w, status.media_type, pro100_precut).is_ok()
                })
            } else {
                width_ok
            };
            return Ok(Self {
                limits_readable: false,
                manual_cut_only,
                full_cut_allowed: !manual_cut_only && !magnetic && !t8o_no_full_cut,
                half_cut_allowed: profile.half_cut
                    && !manual_cut_only
                    && !magnetic
                    && !media_forbids_half_cut
                    && !t8o_no_half_cut
                    && !half_cut_36mm_to,
                winder_allowed: false,
                magnetic,
                big_roll,
                recommended_settings: RecommendedSettings {
                    speed: if profile.supports_low_speed() {
                        default_speed(status, Speed::High)
                    } else {
                        Speed::High
                    },
                    density: 0,
                    mirror: status.media_type == 1,
                },
                raw_tape_options: None,
                automatic_pattern_identification: false,
                native_material_supported: native_ok,
                material_support: material_support(model, profile),
                warnings,
            });
        }
        let field = |key: &str| -> Result<u8> {
            status
                .raw_fields
                .get(key)
                .copied()
                .and_then(|n| u8::try_from(n).ok())
                .context("读取耗材信息失败")
        };
        let switches = field("TS")?;
        let magnetic = status.media_type == 147 || switches & 0x20 != 0;
        let big_roll = is_big_roll_present(status);
        if let Some(spec) = codec::big_roll_spec_from_status(status) {
            let bo = status.raw_fields.get("BO").copied().unwrap_or(0) as u8;
            let bps = status.raw_fields.get("BPS").copied().unwrap_or(2) as u8;
            let bpd = (status.raw_fields.get("BPD").copied().unwrap_or(0) as i8).clamp(-5, 5);
            let bo_speed = match bps {
                0 => Speed::Low,
                1 => Speed::Middle,
                _ => Speed::High,
            };
            let mut synth_bits = 0u8;
            if bo & 0x08 != 0 {
                synth_bits |= 0x02;
            }
            if bps == 0 {
                synth_bits |= 0x04;
            } else if bps == 1 {
                synth_bits |= 0x40;
            }
            if bpd != 0 {
                synth_bits |= 0x08;
            }
            if !spec.each_label_cut_allowed {
                warnings.push("该模切规格仅支持结束后切断或不切割".into());
            }
            return Ok(Self {
                limits_readable: true,
                manual_cut_only: false,
                full_cut_allowed: bo & 0x04 == 0,
                half_cut_allowed: false,
                winder_allowed: bo & 0x01 == 0,
                magnetic: false,
                big_roll: true,
                recommended_settings: RecommendedSettings {
                    speed: default_speed(status, bo_speed),
                    density: bpd,
                    mirror: bo & 0x08 != 0,
                },
                raw_tape_options: Some(synth_bits),
                automatic_pattern_identification: false,
                native_material_supported: true,
                material_support: material_support(model, profile),
                warnings,
            });
        }
        let value = field("T8O")?;
        ensure!(value & 0x80 == 0, "当前耗材信息无法识别");
        let speed = if value & 4 != 0 {
            Speed::Low
        } else if value & 64 != 0 {
            Speed::Middle
        } else {
            Speed::High
        };
        if manual_cut_only {
            warnings.push(SCISSORS_REASON.into());
        }
        if magnetic {
            warnings.push(MAGNETIC_CUT_REASON.into());
        }
        if status.media_type == 1 {
            warnings.push(TRANSFER_MIRROR_REASON.into());
        }
        if half_cut_36mm_to {
            warnings.push(HALF_CUT_36MM_TO_REASON.into());
        }
        Ok(Self {
            limits_readable: true,
            manual_cut_only,
            full_cut_allowed: !manual_cut_only && !magnetic && value & 32 == 0,
            half_cut_allowed: !manual_cut_only
                && !magnetic
                && !media_forbids_half_cut
                && value & 16 == 0
                && !half_cut_36mm_to,
            winder_allowed: value & 1 == 0,
            magnetic,
            big_roll,
            recommended_settings: RecommendedSettings {
                speed: default_speed(status, speed),
                density: if value & 8 != 0 { 3 } else { 0 },
                mirror: value & 2 != 0 || status.media_type == 1,
            },
            raw_tape_options: Some(value),
            automatic_pattern_identification: false,
            native_material_supported: !big_roll && width_ok && status.media_type != 151,
            material_support: material_support(model, profile),
            warnings,
        })
    }

    /// The cartridge option bits that suggest a setting; none when the status does not carry them.
    pub fn suggestion_bits(&self) -> u8 {
        self.raw_tape_options.unwrap_or(0)
    }
}
