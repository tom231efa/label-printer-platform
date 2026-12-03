//! Media family, shape, color capability, and per-adapter configuration helpers for `design_match`.
use crate::{
    imaging::ColorCapability,
    model::Printer,
    models::{self, Model},
    print_configuration::{self, ContentHints},
    print_profiles::{self, CenterHole, LabelShape, LabelShapeKind, PrintProfile},
    print_settings::{CutMode, PrintMode, PrintSettings},
    protocol::brother_tdrj::{self, MediaSensorMode},
    scheduling::{self, QueueLoad},
};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Family {
    Any,
    #[default]
    Ordinary,
    Ribbon,
    IronOn,
    Tube,
    Flag,
    SelfLaminating,
    Folder,
    DieCut,
    Transfer,
    Magnetic,
    ColorZink,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum MatchColorMode {
    Monochrome,
    BicolorBlackRed,
    FullColor,
}

/// Resolves a `PrintProfile`'s effective [`LabelShape`], falling back to `media_shape` and
/// `center_hole_no_print_mm` when `label_shape` is absent.
pub(super) fn effective_profile_shape(profile: &PrintProfile) -> LabelShape {
    if let Some(shape) = &profile.label_shape {
        return shape.clone();
    }
    let kind = profile
        .media_shape
        .as_deref()
        .and_then(parse_media_shape_str)
        .unwrap_or(LabelShapeKind::Continuous);
    let mut shape = LabelShape::new(kind);
    if let Some(dia) = profile.center_hole_no_print_mm
        && dia.is_finite()
        && dia > 0.0
    {
        shape.center_hole = Some(CenterHole::centered(dia));
    }
    shape
}

fn parse_media_shape_str(raw: &str) -> Option<LabelShapeKind> {
    let norm = raw.trim().to_ascii_lowercase();
    let canonical = if norm == "rectangle" {
        "rectangular"
    } else {
        norm.as_str()
    };
    serde_json::from_value(serde_json::Value::String(canonical.to_owned())).ok()
}

pub(super) fn family_accepts_media(
    family: Family,
    adapter: &str,
    code: Option<u64>,
    actual_shape: &LabelShape,
) -> bool {
    match family {
        Family::Any => !matches!(
            (adapter, code),
            ("brother_raster", Some(0x00 | 0xFF | 0xF0 | 0xF1) | None)
                | ("epson_labelworks", Some(144) | None)
        ),
        Family::Ordinary => match adapter {
            "brother_raster" => matches!(code, Some(0x01 | 0x03 | 0x09 | 0x14)),
            "epson_labelworks" => matches!(code, Some(0 | 80 | 81 | 83 | 128 | 145 | 148 | 149)),
            _ => true,
        },
        Family::Ribbon => matches!(
            (adapter, code),
            ("brother_raster", Some(0x15)) | ("epson_labelworks", Some(146))
        ),
        Family::IronOn => matches!(
            (adapter, code),
            ("brother_raster", Some(0x04)) | ("epson_labelworks", Some(150))
        ),
        Family::Tube => {
            actual_shape.kind == LabelShapeKind::Tube
                || matches!(
                    (adapter, code),
                    ("brother_raster", Some(0x11 | 0x17))
                        | ("epson_labelworks", Some(82 | 112..=118))
                )
        }
        Family::Flag => {
            actual_shape.kind == LabelShapeKind::Flag
                || matches!((adapter, code), ("brother_raster", Some(0x13)))
        }
        Family::SelfLaminating => {
            actual_shape.kind == LabelShapeKind::SelfLaminating
                || matches!(
                    (adapter, code),
                    ("brother_raster", Some(0x16)) | ("epson_labelworks", Some(16))
                )
        }
        Family::Folder => {
            actual_shape.kind == LabelShapeKind::Folder
                || matches!((adapter, code), ("epson_labelworks", Some(17)))
        }
        Family::DieCut => actual_shape.kind != LabelShapeKind::Continuous,
        Family::Transfer => matches!((adapter, code), ("epson_labelworks", Some(1))),
        Family::Magnetic => matches!((adapter, code), ("epson_labelworks", Some(147))),
        Family::ColorZink => adapter == models::ADAPTER_BROTHER_VC500W,
    }
}

pub(super) fn check_shape_match(
    family: Family,
    requested_kind: Option<LabelShapeKind>,
    requested_shape: Option<&LabelShape>,
    actual: &LabelShape,
) -> Result<()> {
    if let Some(req_k) = requested_kind {
        ensure!(actual.kind == req_k, "装载耗材外形不符");
        if let Some(req_s) = requested_shape {
            if let Some(req_hole) = &req_s.center_hole {
                let actual_hole = actual.center_hole.as_ref().context("当前圆标不含中心孔")?;
                ensure!(
                    (actual_hole.diameter_mm - req_hole.diameter_mm).abs() <= 1.0,
                    "中心孔规格不符"
                );
            } else if req_k == LabelShapeKind::Round {
                ensure!(actual.center_hole.is_none(), "当前圆标含中心孔");
            }
        }
    } else if family == Family::Ordinary {
        let standard_kind = matches!(
            actual.kind,
            LabelShapeKind::Continuous
                | LabelShapeKind::Rectangular
                | LabelShapeKind::RoundedRectangle
        );
        ensure!(
            standard_kind && actual.center_hole.is_none(),
            "装载耗材为特殊外形，请指定外形"
        );
    }
    Ok(())
}

pub(super) fn check_color_match(
    requested: Option<MatchColorMode>,
    adapter: &str,
    profile: &PrintProfile,
) -> Result<()> {
    match requested {
        Some(MatchColorMode::FullColor) => {
            ensure!(
                profile.color_capability == ColorCapability::FullColorRgb24,
                "当前设备不支持彩色打印"
            );
        }
        Some(MatchColorMode::BicolorBlackRed) => {
            ensure!(
                profile.color_capability == ColorCapability::BiColorBlackRed,
                "当前设备不支持黑红打印"
            );
        }
        Some(MatchColorMode::Monochrome) => {
            ensure!(
                adapter != models::ADAPTER_BROTHER_VC500W
                    && profile.color_capability != ColorCapability::FullColorRgb24,
                "黑白设计不匹配彩色卷"
            );
        }
        None => {}
    }
    Ok(())
}

/// Checks runtime readiness and media validity for non-pool native adapters (`brother_ql`,
/// `brother_ql2`, `brother_tdrj`, `brother_fbpl`, `brother_vc500w`), returning `(queue_pages, queued_jobs)`.
pub(super) fn check_single_device_ready(
    printer: &Printer,
    settings: &PrintSettings,
    loads: &BTreeMap<String, QueueLoad>,
    at: i64,
) -> Result<(u64, u64)> {
    ensure!(printer.config.enabled, "已停用");
    let blocking = printer.capabilities["device_state"]["blocking"] == true;
    if printer.status != "ready" || blocking {
        if let Some(label) = printer.capabilities["device_state"]["label"]
            .as_str()
            .filter(|s| !s.is_empty() && *s != "就绪")
        {
            bail!("{label}");
        }
        let fallback = match printer.status.as_str() {
            "offline" => "离线",
            "stopped" => "停机",
            "busy" => "忙碌",
            "unknown" if printer.last_seen.is_none() => "请先同步",
            _ => "未就绪",
        };
        bail!("{fallback}");
    }
    ensure!(printer.last_error.is_none(), "同步失败");
    let load = loads.get(&printer.id).cloned().unwrap_or_default();
    ensure!(load.unsettled_jobs == 0, "存在未决任务");
    let seen = printer.last_seen.context("请先同步")?;
    ensure!(
        (0..=scheduling::MAX_STATUS_AGE_SECONDS).contains(&at.saturating_sub(seen)),
        "状态已过期"
    );
    print_profiles::validate_media(printer, settings)?;
    Ok((load.queue_pages, load.queued_jobs))
}

pub(super) struct ResolveInput<'a> {
    pub(super) length_mm: f64,
    pub(super) height_mm: f64,
    pub(super) tape_width_mm: Option<u8>,
    pub(super) family: Family,
    pub(super) requested_kind: Option<LabelShapeKind>,
    pub(super) color_mode: Option<MatchColorMode>,
    pub(super) require_rfid: bool,
    pub(super) mode: Option<PrintMode>,
    pub(super) cut_mode: Option<CutMode>,
    pub(super) cut_every_n: Option<u16>,
    pub(super) require_half_cut: bool,
    pub(super) content: &'a ContentHints,
}

fn apply_common_overrides(settings: &mut PrintSettings, req: &ResolveInput<'_>) {
    if let Some(mode) = req.mode.filter(|m| *m != PrintMode::Default) {
        settings.mode = mode;
    }
    if let Some(cut) = req.cut_mode {
        settings.cut_mode = cut;
        settings.cut_every_n = req.cut_every_n;
        if cut == CutMode::None {
            settings.cut_at_end = None;
        } else if cut == CutMode::AfterJob && settings.cut_at_end == Some(false) {
            settings.cut_at_end = Some(true);
        }
    }
    if req.require_half_cut {
        settings.half_cut = true;
    }
}

/// Resolves adapter-specific settings and `PrintProfile` for one candidate printer.
pub(super) fn resolve_candidate_profile(
    printer: &Printer,
    req: &ResolveInput<'_>,
) -> Result<(PrintSettings, PrintProfile)> {
    let adapter = printer.config.adapter.as_str();
    if req.require_rfid && adapter != models::ADAPTER_BROTHER_FBPL {
        bail!("该机型不支持 RFID 标签");
    }
    let proposed = print_configuration::proposal(printer, "device", None, None, req.content)?;
    ensure!(proposed["apply_allowed"] == true, "耗材与设备设置存在冲突");
    let mut settings: PrintSettings =
        serde_json::from_value(proposed["proposed_settings"].clone())?;

    match adapter {
        models::ADAPTER_BROTHER_QL | models::ADAPTER_BROTHER_QL2 => {
            apply_common_overrides(&mut settings, req);
            if req.color_mode == Some(MatchColorMode::BicolorBlackRed) {
                settings.two_color = Some(true);
            }
            print_profiles::resolve(printer, settings)
        }
        models::ADAPTER_BROTHER_FBPL => resolve_fbpl(printer, settings, req),
        models::ADAPTER_BROTHER_TDRJ => resolve_tdrj(printer, settings, req),
        _ => {
            apply_common_overrides(&mut settings, req);
            print_profiles::resolve(printer, settings)
        }
    }
}

fn resolve_fbpl(
    printer: &Printer,
    mut settings: PrintSettings,
    req: &ResolveInput<'_>,
) -> Result<(PrintSettings, PrintProfile)> {
    let spec = models::find(&printer.config.adapter, &printer.config.model)
        .and_then(Model::brother_fbpl)
        .context("不支持该机型")?;
    if req.require_rfid {
        ensure!(spec.hardware.rfid, "该机型不支持 RFID 标签");
        settings.rfid_media = Some(true);
    }
    if let Some(mode) = req.mode.filter(|m| *m != PrintMode::Default) {
        settings.mode = mode;
    }
    let label_w = req.tape_width_mm.map(f64::from).unwrap_or(req.height_mm);
    settings.label_width_mm = Some(label_w);
    settings.label_length_mm = Some(req.length_mm);

    let desired_sense = match req.requested_kind {
        Some(LabelShapeKind::Continuous) => Some("continuous"),
        Some(LabelShapeKind::HangTag) => {
            if spec.hardware.black_mark_sensor {
                Some("black_mark")
            } else {
                Some("gap")
            }
        }
        Some(_) => {
            if spec.hardware.standard_gap_sensor {
                Some("gap")
            } else if spec.hardware.black_mark_sensor {
                Some("black_mark")
            } else {
                None
            }
        }
        None if req.require_rfid || req.family == Family::DieCut => {
            if spec.hardware.standard_gap_sensor {
                Some("gap")
            } else {
                Some("black_mark")
            }
        }
        None => None,
    };
    if let Some(sense) = desired_sense {
        settings.media_sense = Some(sense.into());
        if sense == "continuous" {
            settings.gap_mm = None;
            settings.gap_offset_mm = None;
        } else {
            settings.gap_mm.get_or_insert(3.0);
            settings.gap_offset_mm.get_or_insert(0.0);
        }
    }
    if req.require_half_cut {
        settings.post_print = Some("partial_cutter".into());
        settings.cut_mode = req.cut_mode.unwrap_or(CutMode::EachLabel);
        settings.cut_every_n = req.cut_every_n;
        settings.backfeed_after_cut = None;
    } else if let Some(cut) = req.cut_mode {
        settings.cut_mode = cut;
        settings.cut_every_n = req.cut_every_n;
        if cut != CutMode::None {
            settings.post_print = Some("full_cutter".into());
        } else if matches!(
            settings.post_print.as_deref(),
            Some("full_cutter" | "partial_cutter")
        ) {
            settings.post_print = Some("tear_on".into());
            settings.backfeed_after_cut = None;
        }
    }
    if req.require_rfid {
        settings.post_print = Some("tear_on".into());
        settings.cut_mode = CutMode::None;
        settings.cut_every_n = None;
        settings.backfeed_after_cut = None;
    }
    print_profiles::resolve(printer, settings)
}

fn tdrj_profile_fits(profile: &PrintProfile, req: &ResolveInput<'_>) -> bool {
    if let Some(tw) = req.tape_width_mm
        && (profile.tape_width_mm - f64::from(tw)).abs() > 0.6
    {
        return false;
    }
    let actual = effective_profile_shape(profile);
    if check_shape_match(req.family, req.requested_kind, None, &actual).is_err() {
        return false;
    }
    let h_dots = (req.height_mm / 25.4 * f64::from(profile.head_dpi)).round() as u32;
    let l_dots = (req.length_mm / 25.4 * f64::from(profile.feed_dpi)).round() as u32;
    if h_dots > profile.printable_height_points {
        return false;
    }
    if profile.min_length_dots == profile.max_length_dots && profile.label_length_mm.is_some() {
        l_dots >= 1 && l_dots <= profile.max_length_dots
    } else {
        (profile.min_length_dots..=profile.max_length_dots).contains(&l_dots)
    }
}

fn resolve_tdrj(
    printer: &Printer,
    mut base: PrintSettings,
    req: &ResolveInput<'_>,
) -> Result<(PrintSettings, PrintProfile)> {
    apply_common_overrides(&mut base, req);
    let model = models::find(&printer.config.adapter, &printer.config.model)
        .and_then(Model::brother_tdrj)
        .context("不支持该机型")?;
    if let Ok((s, p)) = print_profiles::resolve(printer, base.clone())
        && tdrj_profile_fits(&p, req)
    {
        return Ok((s, p));
    }
    let want_sense = match req.requested_kind {
        Some(LabelShapeKind::Continuous) => Some(MediaSensorMode::Continuous),
        Some(LabelShapeKind::HangTag) => Some(MediaSensorMode::BlackMark),
        Some(_) => Some(MediaSensorMode::DieCut),
        None if req.family == Family::DieCut => Some(MediaSensorMode::DieCut),
        None => None,
    };
    // Try standard registered papers sorted by tightest cross width.
    let mut papers: Vec<_> = brother_tdrj::papers_for_model(model).iter().collect();
    papers.sort_by_key(|p| (p.width_01mm, p.length_01mm));
    for paper in papers {
        if let Some(sense) = want_sense
            && paper.sensor_mode != sense
        {
            continue;
        }
        let mut cand = base.clone();
        cand.media_code = Some(paper.paper_id.to_string());
        cand.label_width_mm = None;
        cand.label_length_mm = None;
        cand.media_sense = None;
        cand.gap_mm = None;
        cand.gap_offset_mm = None;
        cand.media_block_base64 = None;
        cand.margin_mm = None;
        if let Ok((s, p)) = print_profiles::resolve(printer, cand)
            && tdrj_profile_fits(&p, req)
        {
            return Ok((s, p));
        }
    }
    // Fall back to synthesized custom media when supported by this model.
    if models::brother_tdrj_catalog::supports_media_synthesis(model) {
        let sense_str = match want_sense {
            Some(MediaSensorMode::DieCut) => "gap",
            Some(MediaSensorMode::BlackMark) => "black_mark",
            _ => "continuous",
        };
        let mut cand = base.clone();
        cand.media_code = Some("custom".into());
        cand.media_block_base64 = None;
        cand.media_sense = Some(sense_str.into());
        let width_mm = req
            .tape_width_mm
            .map(f64::from)
            .unwrap_or_else(|| (req.height_mm + 3.0).min(model.max_width_mm()));
        cand.label_width_mm = Some(width_mm);
        cand.label_length_mm = None;
        cand.gap_mm = None;
        cand.gap_offset_mm = None;
        if sense_str != "continuous" {
            cand.label_length_mm = Some((req.length_mm + 6.0).min(1000.0));
            cand.gap_mm = Some(3.0);
        }
        cand.margin_mm = None;
        if let Ok((s, p)) = print_profiles::resolve(printer, cand)
            && tdrj_profile_fits(&p, req)
        {
            return Ok((s, p));
        }
    }
    print_profiles::resolve(printer, base)
}
