//! Platform-owned print settings. Vendor bytes are defined only in protocol modules.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrintMode {
    #[default]
    Default,
    Standard,
    HighResolution,
    Fast,
    Medium,
    Slow,
    HighQuality,
    Vivid,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CutMode {
    #[default]
    EachLabel,
    AfterJob,
    EveryN,
    None,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PrintSettings {
    pub mode: PrintMode,
    pub density: Option<i8>,
    pub cut_mode: CutMode,
    pub cut_every_n: Option<u16>,
    /// Optional leading short group size (`1 <= F < cut_every_n`) used by continuations of
    /// `CutMode::EveryN` jobs so their cuts stay in phase with the original job.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut_first_group_n: Option<u16>,
    pub half_cut: bool,
    pub half_cut_continuous: bool,
    pub half_cut_error_detection: bool,
    pub drop_stop: bool,
    pub chain_print: bool,
    pub special_tape_no_cut: bool,
    pub margin_mm: Option<f64>,
    pub mirror: bool,
    pub reverse_order: bool,
    pub collate: bool,
    pub expected_media_type: Option<u8>,
    pub acknowledge_media_recommendations: bool,
    /// Brother QL canonical DK media code (e.g. `"62"`, `"29x90"`, `"58dia"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_code: Option<String>,
    /// Brother QL `ESC i K` bit 3 (cut at end of job).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut_at_end: Option<bool>,
    /// Brother FBPL label width across print head in millimetres (`SIZE w`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_width_mm: Option<f64>,
    /// Brother FBPL label length along feed direction in millimetres (`SIZE h`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_length_mm: Option<f64>,
    /// Brother FBPL media sensing mode (`"continuous" | "gap" | "black_mark"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_sense: Option<String>,
    /// Brother FBPL gap height or black-mark height in millimetres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap_mm: Option<f64>,
    /// Brother FBPL gap or black-mark offset in millimetres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap_offset_mm: Option<f64>,
    /// Brother FBPL speed token in IPS (e.g. `"1.5"`, `"4"`, `"10"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed_ips: Option<String>,
    /// Brother FBPL 180-degree feed rotation (`DIRECTION 1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotate_180: Option<bool>,
    /// Brother FBPL thermal transfer mode (`"direct_thermal" | "thermal_transfer"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thermal_mode: Option<String>,
    /// Brother FBPL post-print handling (`"tear_on" | "tear_off" | "peel" | "full_cutter" | "partial_cutter"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_print: Option<String>,
    /// Brother FBPL `SET BACK ON/OFF` after full cut.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backfeed_after_cut: Option<bool>,
    /// Brother FBPL RJ print quality (`"draft" | "standard" | "optimum"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fbpl_quality: Option<String>,
    /// Brother FBPL RFID media flag (disables cutter and peeler on `*R` models).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rfid_media: Option<bool>,
    /// Brother TD / RJ hardware peeler (`ESC i M` bit 4, mutually exclusive with auto-cut).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peeler: Option<bool>,
    /// Brother TD / RJ post-page wait time in seconds (`0.0..=25.5`, step `0.1`, `ESC i w`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_sec: Option<f64>,
    /// Brother TD / RJ imported official 127-byte media block or 132-byte `ESC i U w 01` command
    /// encoded in standard Base64 (required for `td-g-2000` 300 dpi models).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_block_base64: Option<String>,
    /// Brother QL-8xx black/red two-color mode (`ESC i K` bit 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub two_color: Option<bool>,
    /// Full-color print brightness adjustment step (`-3..=3`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brightness: Option<i8>,
    /// Full-color print RGB color balance steps (`[r, g, b]`, each in `-3..=3`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_balance: Option<[i8; 3]>,
    /// Brother QL-8xx black/red dithering preference (`false` = threshold, `true` = dither).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bicolor_dither: Option<bool>,
    /// Brother QL2 optional custom record (`ESC i DC1 S d 01`, max 64 UTF-8 bytes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_record: Option<String>,
    /// Epson die-cut label alignment offset along tape width direction (`-5..=5`, integer steps).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub die_cut_width_offset: Option<i8>,
    /// Epson die-cut label alignment offset along tape length direction (`-5..=5`, integer steps).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub die_cut_length_offset: Option<i8>,
    /// Epson LabelWorks only: whether to allow the firmware pre-print leading-tape cut (`None` /
    /// `Some(true)` = default baseline behavior; `Some(false)` = suppress the leading cut by
    /// padding leading blank columns to at least the model's head-to-cutter distance).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_print_cut: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BatchSegment {
    pub batch_id: String,
    pub segment_index: usize,
    pub total_segments: usize,
    /// 1-based inclusive start page in the parent batch's output order.
    pub page_start: usize,
    /// 1-based inclusive end page in the parent batch's output order.
    pub page_end: usize,
    pub batch_total_pages: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct JobRecovery {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resumed_from_job_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resumed_from_page: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handled_action: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handled_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continuation_job_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub continuation_job_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed_completed_pages: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handled_idempotency_key: Option<String>,
}

fn deserialize_optional_editor_kind<'de, D>(
    deserializer: D,
) -> std::result::Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<String>::deserialize(deserializer)?;
    if let Some(ref kind) = value {
        crate::editor_store_color::EditorKind::parse(kind)
            .map_err(|_| serde::de::Error::custom("编辑器类型无效"))?;
    }
    Ok(value)
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct JobSourceRef {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_kind: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_optional_editor_kind"
    )]
    pub editor_kind: Option<String>,
}

/// Stored native print metadata. Intentionally allows unknown fields so rows saved before
/// removed fields (such as legacy `required_stock`) still deserialize cleanly.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativeJob {
    pub settings: PrintSettings,
    pub source_pages: usize,
    pub output_pages: usize,
    pub codec_version: u8,
    pub media_signature: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignment: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch: Option<BatchSegment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed_pages: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<JobRecovery>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_ref: Option<JobSourceRef>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tiled: bool,
}

impl PrintSettings {
    pub fn validate_shape(&self) -> Result<()> {
        if let Some(value) = self.density {
            ensure!((-5..=15).contains(&value), "浓度超出范围");
        }
        if let Some(value) = self.margin_mm {
            ensure!(
                value.is_finite() && (0.0..=127.0).contains(&value),
                "设备边距须在 0 到 127 mm 之间"
            );
        }
        if let Some(code) = self.media_code.as_deref() {
            ensure!(
                !code.trim().is_empty()
                    && code.len() <= 32
                    && code.bytes().all(|b| b.is_ascii_graphic()),
                "标签规格标识无效"
            );
        }
        if let Some(w) = self.label_width_mm {
            ensure!(
                w.is_finite() && (1.0..=1000.0).contains(&w),
                "标签宽度须在 1–1000 mm"
            );
        }
        if let Some(l) = self.label_length_mm {
            ensure!(
                l.is_finite() && (1.0..=3000.0).contains(&l),
                "标签长度须在 1–3000 mm"
            );
        }
        if let Some(sense) = self.media_sense.as_deref() {
            ensure!(
                matches!(sense, "continuous" | "gap" | "black_mark"),
                "纸张感测方式无效"
            );
        }
        if let Some(gap) = self.gap_mm {
            ensure!(
                gap.is_finite() && (0.0..=25.4).contains(&gap),
                "间隙黑标须在 0–25.4 mm"
            );
        }
        if let Some(offset) = self.gap_offset_mm {
            ensure!(
                offset.is_finite() && (0.0..=3000.0).contains(&offset),
                "偏移须在 0 到 3000 mm 之间"
            );
        }
        if let Some(speed) = self.speed_ips.as_deref() {
            ensure!(
                matches!(
                    speed,
                    "1" | "1.5"
                        | "2"
                        | "3"
                        | "4"
                        | "5"
                        | "6"
                        | "7"
                        | "8"
                        | "9"
                        | "10"
                        | "11"
                        | "12"
                        | "13"
                        | "14"
                ),
                "打印速度档位无效"
            );
        }
        if let Some(mode) = self.thermal_mode.as_deref() {
            ensure!(
                matches!(mode, "direct_thermal" | "thermal_transfer"),
                "热敏方式无效"
            );
        }
        if let Some(post) = self.post_print.as_deref() {
            ensure!(
                matches!(
                    post,
                    "tear_on" | "tear_off" | "peel" | "full_cutter" | "partial_cutter"
                ),
                "出纸处理方式无效"
            );
        }
        if let Some(q) = self.fbpl_quality.as_deref() {
            ensure!(
                matches!(q, "draft" | "standard" | "optimum"),
                "打印品质选项无效"
            );
        }
        if let Some(wait) = self.wait_sec {
            ensure!(
                wait.is_finite() && (0.0..=25.5).contains(&wait),
                "张间等待须在 0 到 25.5 秒之间"
            );
        }
        if let Some(raw) = self.media_block_base64.as_deref() {
            let trimmed = raw.trim();
            ensure!(
                !trimmed.is_empty() && trimmed.len() <= 256,
                "纸张文件格式无效"
            );
        }
        if let Some(b) = self.brightness {
            ensure!((-3..=3).contains(&b), "亮度须在 -3 到 3 之间");
        }
        if let Some(cb) = self.color_balance {
            ensure!(
                cb.iter().all(|v| (-3..=3).contains(v)),
                "色彩平衡须在 -3 到 3 之间"
            );
        }
        if let Some(record) = self.custom_record.as_deref() {
            ensure!(
                record.len() <= 64 && !record.chars().any(char::is_control),
                "自定义记录过长或含无效字符"
            );
        }
        if let Some(offset) = self.die_cut_width_offset {
            ensure!((-5..=5).contains(&offset), "模切对齐偏移须在 -5 到 5 之间");
        }
        if let Some(offset) = self.die_cut_length_offset {
            ensure!((-5..=5).contains(&offset), "模切对齐偏移须在 -5 到 5 之间");
        }
        match self.cut_mode {
            CutMode::EveryN => {
                let Some(n) = self.cut_every_n.filter(|v| (1..=1000).contains(v)) else {
                    anyhow::bail!("间隔切割须在 1 到 1000 张之间");
                };
                if let Some(first) = self.cut_first_group_n {
                    ensure!(
                        first >= 1 && first < n,
                        "首组切割张数须小于间隔张数且至少为 1"
                    );
                }
            }
            _ => {
                ensure!(self.cut_every_n.is_none(), "仅间隔切割可设置间隔张数");
                ensure!(
                    self.cut_first_group_n.is_none(),
                    "仅间隔切割可设置首组切割张数"
                );
            }
        }
        Ok(())
    }

    /// Whether full-color-only print options (VC-500W vivid/brightness/color_balance) are set.
    /// Explicit zero defaults (`brightness: Some(0)`, `color_balance: Some([0, 0, 0])`) count as unset.
    pub fn has_full_color_options(&self) -> bool {
        self.mode == PrintMode::Vivid
            || self.brightness.is_some_and(|v| v != 0)
            || self.color_balance.is_some_and(|cb| cb != [0, 0, 0])
    }

    /// Whether black/red two-color options (QL-8xx DK-2251) are set.
    /// Explicit `Some(false)` values count as off/unset.
    pub fn has_bicolor_options(&self) -> bool {
        self.two_color == Some(true) || self.bicolor_dither == Some(true)
    }

    /// Rejects any full-color or two-color print options on monochrome-only adapters.
    pub fn ensure_monochrome_only(&self) -> Result<()> {
        ensure!(!self.has_full_color_options(), "当前机型不支持彩色打印设置");
        ensure!(!self.has_bicolor_options(), "当前机型不支持黑红打印设置");
        Ok(())
    }

    /// Clears color-specific optional fields when carrying settings over to a monochrome printer.
    pub fn clear_color_options(&mut self) {
        self.two_color = None;
        self.brightness = None;
        self.color_balance = None;
        self.bicolor_dither = None;
    }
}

/// Computes the leading short group size (`cut_first_group_n`) for a continuation starting at
/// 1-based `resume_from` within `orig`, or at 1-based `segment_pos` within the original segment
/// when the continuation runs with a different `cut_every_n`.
pub fn continuation_cut_first_group(
    orig: &PrintSettings,
    target: &PrintSettings,
    resume_from: usize,
    segment_pos: usize,
) -> Option<u16> {
    if target.cut_mode != CutMode::EveryN || resume_from == 0 {
        return None;
    }
    let n = target.cut_every_n?;
    if n <= 1 {
        return None;
    }
    let n_usize = usize::from(n);
    let rem = if orig.cut_mode == CutMode::EveryN && orig.cut_every_n == Some(n) {
        let orig_first = orig
            .cut_first_group_n
            .filter(|&f| f >= 1 && f < n)
            .map_or(n_usize, usize::from);
        (orig_first + n_usize - (resume_from % n_usize)) % n_usize
    } else {
        let pos = segment_pos.max(1);
        (n_usize - (pos % n_usize)) % n_usize
    };
    let dist = (rem + 1) as u16;
    (dist < n).then_some(dist)
}

/// Indices refer to unique source pages. Expansion never clones image bytes.
pub fn output_order(
    source_pages: usize,
    copies: u16,
    settings: &PrintSettings,
) -> Result<Vec<usize>> {
    ensure!((1..=100).contains(&source_pages), "单次最多 100 张标签");
    ensure!((1..=1000).contains(&copies), "份数须在 1 到 1000 之间");
    let total = source_pages
        .checked_mul(usize::from(copies))
        .filter(|n| *n <= 1000)
        .ok_or_else(|| anyhow::anyhow!("总张数不能超过 1000 张"))?;
    let mut sources: Vec<_> = (0..source_pages).collect();
    if settings.reverse_order {
        sources.reverse();
    }
    let mut order = Vec::with_capacity(total);
    if settings.collate {
        for _ in 0..copies {
            order.extend_from_slice(&sources);
        }
    } else {
        for source in sources {
            order.extend(std::iter::repeat_n(source, usize::from(copies)));
        }
    }
    Ok(order)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn physical_order_distinguishes_collated_copies_reverse_and_limits() {
        let mut settings = PrintSettings::default();
        assert_eq!(
            output_order(2, 3, &settings).unwrap(),
            vec![0, 0, 0, 1, 1, 1]
        );
        settings.collate = true;
        assert_eq!(
            output_order(2, 3, &settings).unwrap(),
            vec![0, 1, 0, 1, 0, 1]
        );
        settings.reverse_order = true;
        assert_eq!(
            output_order(2, 3, &settings).unwrap(),
            vec![1, 0, 1, 0, 1, 0]
        );
        assert!(output_order(100, 11, &settings).is_err());
        assert!(output_order(0, 1, &settings).is_err());
        assert!(output_order(1, 0, &settings).is_err());
    }
    #[test]
    fn settings_reject_unknown_fields_and_ambiguous_cut_intervals() {
        assert!(serde_json::from_str::<PrintSettings>(r#"{"cut_mod":"none"}"#).is_err());
        let mut settings = PrintSettings {
            cut_every_n: Some(3),
            ..Default::default()
        };
        assert!(settings.validate_shape().is_err());
        settings.cut_mode = CutMode::EveryN;
        settings.validate_shape().unwrap();
        settings.cut_first_group_n = Some(2);
        settings.validate_shape().unwrap();
        settings.cut_first_group_n = Some(0);
        assert!(settings.validate_shape().is_err());
        settings.cut_first_group_n = Some(3);
        assert!(settings.validate_shape().is_err());
        settings.cut_first_group_n = Some(4);
        assert!(settings.validate_shape().is_err());
        settings.cut_first_group_n = Some(1);
        settings.cut_mode = CutMode::EachLabel;
        settings.cut_every_n = None;
        assert!(settings.validate_shape().is_err());
        settings.cut_first_group_n = None;
        settings.margin_mm = Some(f64::NAN);
        assert!(settings.validate_shape().is_err());
        // Legacy stored rows without cut_first_group_n deserialize cleanly as None.
        let legacy: PrintSettings =
            serde_json::from_str(r#"{"cut_mode":"every_n","cut_every_n":3}"#).unwrap();
        assert_eq!(legacy.cut_first_group_n, None);
        assert!(
            !serde_json::to_string(&legacy)
                .unwrap()
                .contains("cut_first_group_n")
        );
    }

    #[test]
    fn continuation_cut_first_group_preserves_phase_across_chains_and_differing_n() {
        let orig = PrintSettings {
            cut_mode: CutMode::EveryN,
            cut_every_n: Some(3),
            ..Default::default()
        };
        // Every 3, interrupted after 4, continued from 5 -> first cut after cont page 2 (= orig 6).
        assert_eq!(continuation_cut_first_group(&orig, &orig, 5, 5), Some(2));
        // Explicit earlier start pages on original job.
        assert_eq!(continuation_cut_first_group(&orig, &orig, 1, 1), None);
        assert_eq!(continuation_cut_first_group(&orig, &orig, 2, 2), Some(2));
        assert_eq!(continuation_cut_first_group(&orig, &orig, 3, 3), Some(1));
        assert_eq!(continuation_cut_first_group(&orig, &orig, 4, 4), None);

        // Continuation of the first continuation (cut_first_group_n = Some(2), pages 5..=10).
        let cont1 = PrintSettings {
            cut_first_group_n: Some(2),
            ..orig.clone()
        };
        assert_eq!(continuation_cut_first_group(&cont1, &orig, 1, 5), Some(2));
        assert_eq!(continuation_cut_first_group(&cont1, &orig, 2, 6), Some(1));
        assert_eq!(continuation_cut_first_group(&cont1, &orig, 3, 7), None);
        assert_eq!(continuation_cut_first_group(&cont1, &orig, 4, 8), Some(2));

        // Differing target N=2 positioned by 1-based place in the original segment.
        let target_n2 = PrintSettings {
            cut_mode: CutMode::EveryN,
            cut_every_n: Some(2),
            ..Default::default()
        };
        assert_eq!(
            continuation_cut_first_group(&orig, &target_n2, 2, 2),
            Some(1)
        );
        assert_eq!(continuation_cut_first_group(&orig, &target_n2, 3, 3), None);
        assert_eq!(
            continuation_cut_first_group(&cont1, &target_n2, 3, 4),
            Some(1)
        );

        // Non-EveryN or N=1 never yields a leading short group.
        let each = PrintSettings::default();
        assert_eq!(continuation_cut_first_group(&orig, &each, 5, 5), None);
        let n1 = PrintSettings {
            cut_mode: CutMode::EveryN,
            cut_every_n: Some(1),
            ..Default::default()
        };
        assert_eq!(continuation_cut_first_group(&n1, &n1, 5, 5), None);
    }

    #[test]
    fn legacy_native_job_ignores_removed_required_stock_field() {
        let raw = serde_json::json!({
            "settings": PrintSettings::default(),
            "source_pages": 2,
            "output_pages": 2,
            "codec_version": 1,
            "media_signature": "sig-legacy",
            "required_stock": {
                "sku": "LK-4KBK",
                "pattern": "ribbon",
                "preprinted": true
            }
        });
        let job: NativeJob =
            serde_json::from_value(raw).expect("legacy NativeJob with required_stock must load");
        assert_eq!(job.source_pages, 2);
        assert_eq!(job.output_pages, 2);
        assert_eq!(job.media_signature.as_deref(), Some("sig-legacy"));
        let roundtrip = serde_json::to_value(&job).unwrap();
        assert!(roundtrip.get("required_stock").is_none());
    }

    #[test]
    fn die_cut_alignment_offsets_are_optional_compatible_and_bounded() {
        let legacy: PrintSettings = serde_json::from_str(r#"{"mode":"fast"}"#).unwrap();
        assert_eq!(legacy.die_cut_width_offset, None);
        assert_eq!(legacy.die_cut_length_offset, None);
        let serialized = serde_json::to_string(&legacy).unwrap();
        assert!(!serialized.contains("die_cut_width_offset"));
        assert!(!serialized.contains("die_cut_length_offset"));

        for valid in [-5i8, 0, 5] {
            let s = PrintSettings {
                die_cut_width_offset: Some(valid),
                die_cut_length_offset: Some(-valid),
                ..Default::default()
            };
            s.validate_shape().unwrap();
        }
        for invalid in [-6i8, 6] {
            assert!(
                PrintSettings {
                    die_cut_width_offset: Some(invalid),
                    ..Default::default()
                }
                .validate_shape()
                .is_err()
            );
            assert!(
                PrintSettings {
                    die_cut_length_offset: Some(invalid),
                    ..Default::default()
                }
                .validate_shape()
                .is_err()
            );
        }
    }
}
