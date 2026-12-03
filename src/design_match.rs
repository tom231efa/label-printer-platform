//! Choose a native printer for a millimetre-based design before rasterizing it.
#[path = "design_match_media.rs"]
mod media;

use crate::{
    AppState,
    editor_store::shape::validate_label_shape,
    error::{ApiResult, AppError},
    model::{Printer, now},
    models,
    print_configuration::ContentHints,
    print_profiles::{self, LabelShape, LabelShapeKind},
    print_settings::{CutMode, PrintMode, PrintSettings},
    scheduling::{self, QueueLoad},
};
use anyhow::{Context, Result, ensure};
use axum::{Json, Router, extract::State, routing::post};
use media::{
    Family, MatchColorMode, ResolveInput, check_color_match, check_shape_match,
    check_single_device_ready, effective_profile_shape, family_accepts_media,
    resolve_candidate_profile,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Requirements {
    length_mm: f64,
    height_mm: f64,
    #[serde(default)]
    feed_margin_mm: Option<f64>,
    tape_width_mm: Option<u8>,
    #[serde(default)]
    family: Option<Family>,
    #[serde(default)]
    media_shape: Option<LabelShapeKind>,
    #[serde(default)]
    label_shape: Option<LabelShape>,
    #[serde(default)]
    color_mode: Option<MatchColorMode>,
    #[serde(default)]
    require_rfid: bool,
    mode: Option<PrintMode>,
    cut_mode: Option<CutMode>,
    cut_every_n: Option<u16>,
    #[serde(default)]
    require_half_cut: bool,
    #[serde(default)]
    content: ContentHints,
}

impl Requirements {
    fn effective_family(&self) -> Family {
        if let Some(f) = self.family {
            return f;
        }
        if self.media_shape.is_some()
            || self.label_shape.is_some()
            || self.color_mode == Some(MatchColorMode::FullColor)
            || self.require_rfid
        {
            Family::Any
        } else {
            Family::Ordinary
        }
    }

    fn effective_shape_kind(&self) -> Option<LabelShapeKind> {
        self.label_shape
            .as_ref()
            .map(|s| s.kind)
            .or(self.media_shape)
    }
}

pub fn routes() -> Router<AppState> {
    Router::new().route("/print/match-design", post(match_design))
}

async fn match_design(
    State(state): State<AppState>,
    Json(input): Json<Requirements>,
) -> ApiResult<Json<Value>> {
    let bad = |e: anyhow::Error| AppError::bad(e.to_string());
    if !(1.0..=1000.0).contains(&input.length_mm)
        || !(1.0..=1000.0).contains(&input.height_mm)
        || input.tape_width_mm == Some(0)
    {
        return Err(AppError::bad("设计尺寸须在 1 到 1000 mm 内"));
    }
    if let Some(margin) = input.feed_margin_mm
        && (!margin.is_finite()
            || !(0.0..=500.0).contains(&margin)
            || 2.0 * margin >= input.length_mm)
    {
        return Err(AppError::bad("边距须小于长度一半且不超 500 mm"));
    }
    if let Some(shape) = &input.label_shape {
        validate_label_shape(shape).map_err(bad)?;
        if let Some(kind) = input.media_shape
            && kind != shape.kind
        {
            return Err(AppError::bad("标签外形参数冲突"));
        }
    }
    input.content.validate().map_err(bad)?;
    let cut = PrintSettings {
        cut_mode: input.cut_mode.unwrap_or_default(),
        cut_every_n: input.cut_every_n,
        ..Default::default()
    };
    cut.validate_shape().map_err(bad)?;
    let printers = state.store.printers()?;
    let loads = state.store.queue_loads()?;
    Ok(Json(candidates(&input, &printers, &loads, now())))
}

struct Match {
    printer: Value,
    rank: (u64, u64, u32, String),
}

fn one(
    input: &Requirements,
    printer: &Printer,
    loads: &BTreeMap<String, QueueLoad>,
    at: i64,
) -> Result<Match> {
    let adapter = printer.config.adapter.as_str();
    ensure!(models::is_native_adapter(adapter), "该设备不支持自动匹配");
    let signature =
        print_profiles::media_signature(printer)?.context("耗材状态不完整，请先同步设备")?;
    let family = input.effective_family();
    let requested_kind = input.effective_shape_kind();

    let is_tape_adapter = matches!(
        adapter,
        models::ADAPTER_BROTHER_RASTER | models::ADAPTER_EPSON_LABELWORKS
    );
    let configured_width = if is_tape_adapter {
        let w = print_profiles::width(printer)?;
        if let Some(required) = input.tape_width_mm {
            ensure!(w == required, "带宽不符（需要 {required} mm，当前 {w} mm）");
        }
        Some(w)
    } else {
        printer.config.media_width_mm
    };
    let media_code = printer.capabilities["media_type"].as_u64();
    if is_tape_adapter {
        ensure!(media_code.is_some(), "缺少当前耗材类型");
    }

    let resolve_req = ResolveInput {
        length_mm: input.length_mm,
        height_mm: input.height_mm,
        tape_width_mm: input.tape_width_mm,
        family,
        requested_kind,
        color_mode: input.color_mode,
        require_rfid: input.require_rfid,
        mode: input.mode,
        cut_mode: input.cut_mode,
        cut_every_n: input.cut_every_n,
        require_half_cut: input.require_half_cut,
        content: &input.content,
    };
    let (mut settings, mut profile) = resolve_candidate_profile(printer, &resolve_req)?;

    if !is_tape_adapter && let Some(required) = input.tape_width_mm {
        ensure!(
            (profile.tape_width_mm - f64::from(required)).abs() <= 0.6,
            "带宽不符（需要 {required} mm，当前 {:.1} mm）",
            profile.tape_width_mm
        );
    }

    let actual_shape = effective_profile_shape(&profile);
    ensure!(
        family_accepts_media(family, adapter, media_code, &actual_shape),
        "装载耗材与所选类别不符"
    );
    check_shape_match(
        family,
        requested_kind,
        input.label_shape.as_ref(),
        &actual_shape,
    )?;
    check_color_match(input.color_mode, adapter, &profile)?;

    let image_length_mm = if adapter == models::ADAPTER_BROTHER_RASTER
        && let Some(sym) = input.feed_margin_mm
    {
        // Brother adds 2 * device feed margin outside the raster image; clamp requested
        // symmetric margin into the mode's hardware bounds, then subtract both ends.
        let feed_dpi = f64::from(profile.feed_dpi);
        let dots = if profile.min_margin_dots < profile.max_margin_dots {
            (sym * feed_dpi / 25.4).round().clamp(
                f64::from(profile.min_margin_dots),
                f64::from(profile.max_margin_dots),
            ) as u16
        } else {
            profile.min_margin_dots
        };
        if dots != profile.margin_dots {
            settings.margin_mm = Some(f64::from(dots) * 25.4 / feed_dpi);
            (settings, profile) = print_profiles::resolve(printer, settings)?;
        }
        (input.length_mm - 2.0 * profile.actual_margin_mm).max(0.0)
    } else {
        input.length_mm
    };

    let (queue_pages, queued_jobs) = if models::supports_print_pool(adapter) {
        let cached = scheduling::evaluate(scheduling::EvaluationInput {
            reference: printer,
            settings: &settings,
            confirmed_signature: &signature,
            printers: std::slice::from_ref(printer),
            loads,
            frozen: None,
            strategy: scheduling::SchedulingStrategy::ModelAndMedia,
            at,
        })?;
        let observed = &cached.candidates[0];
        ensure!(observed.eligible, "{}", observed.reasons.join("；"));
        (observed.queue_pages, observed.queued_jobs)
    } else {
        check_single_device_ready(printer, &settings, loads, at)?
    };

    let (design_length, design_height) = if let Some(dpm) = profile.dots_per_mm {
        (
            (image_length_mm * f64::from(dpm)).round() as u32,
            (input.height_mm * f64::from(dpm)).round() as u32,
        )
    } else {
        (
            (image_length_mm / 25.4 * f64::from(profile.feed_dpi)).round() as u32,
            (input.height_mm / 25.4 * f64::from(profile.head_dpi)).round() as u32,
        )
    };
    ensure!(
        design_height <= profile.printable_height_points,
        "设计高度超出可打印高度"
    );
    let fixed_die_cut =
        profile.min_length_dots == profile.max_length_dots && profile.label_length_mm.is_some();
    let (length_dots, length_padding_dots) = if fixed_die_cut {
        ensure!(
            design_length >= 1 && design_length <= profile.max_length_dots,
            "设计长度超出支持范围"
        );
        (
            profile.min_length_dots,
            profile.min_length_dots - design_length,
        )
    } else {
        ensure!(
            (profile.min_length_dots..=profile.max_length_dots).contains(&design_length),
            "设计长度超出支持范围"
        );
        (design_length, 0)
    };

    let height_slack = profile.printable_height_points - design_height;
    let height_um =
        (f64::from(height_slack) * 25400.0 / f64::from(profile.head_dpi)).round() as u32;
    let length_um = if length_padding_dots > 0 {
        (f64::from(length_padding_dots) * 25400.0 / f64::from(profile.feed_dpi)).round() as u32
    } else {
        0
    };
    let unused_um = height_um.saturating_add(length_um);
    let reported_width_code =
        configured_width.unwrap_or_else(|| profile.tape_width_mm.round().clamp(1.0, 255.0) as u8);
    let reported_tape_mm = if is_tape_adapter {
        models::width_mm(adapter, reported_width_code)
    } else {
        profile.tape_width_mm
    };

    let row = json!({
        "printer_id": printer.id,
        "name": printer.config.name,
        "model": printer.config.model,
        "adapter": adapter,
        "eligible": true,
        "media_width_mm": reported_width_code,
        "tape_width_mm": reported_tape_mm,
        "media_type": media_code,
        "media_shape": actual_shape.kind.as_media_shape_str(),
        "label_shape": actual_shape,
        "color_capability": profile.color_capability,
        "media_signature": signature,
        "target_fingerprint": printer.config.target_fingerprint(),
        "settings": settings,
        "profile": profile,
        "length_dots": length_dots,
        "design_length_dots": design_length,
        "length_padding_dots": length_padding_dots,
        "design_height_dots": design_height,
        "bottom_padding_dots": height_slack,
        "queue_pages": queue_pages,
        "queued_jobs": queued_jobs,
        "reasons": []
    });
    Ok(Match {
        printer: row,
        rank: (queue_pages, queued_jobs, unused_um, printer.id.clone()),
    })
}

fn candidates(
    input: &Requirements,
    printers: &[Printer],
    loads: &BTreeMap<String, QueueLoad>,
    at: i64,
) -> Value {
    let mut allowed = Vec::new();
    let mut excluded = Vec::new();
    for p in printers {
        match one(input, p, loads, at) {
            Ok(candidate) => allowed.push(candidate),
            Err(error) => excluded.push(json!({
                "printer_id": p.id, "name": p.config.name, "model": p.config.model,
                "adapter": p.config.adapter,
                "eligible": false, "reasons": [error.to_string()]
            })),
        }
    }
    allowed.sort_by(|a, b| a.rank.cmp(&b.rank));
    let selected = allowed.first().map(|m| m.printer["printer_id"].clone());
    let rows = allowed
        .into_iter()
        .map(|m| m.printer)
        .chain(excluded)
        .collect::<Vec<_>>();
    json!({"selected_printer_id":selected,"candidates":rows})
}
