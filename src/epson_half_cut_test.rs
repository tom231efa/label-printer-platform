//! Epson half-cut depth test-print endpoint (`POST /api/printers/{id}/half-cut-test`).
//!
//! Enqueues a single-page native print job with `CutMode::EachLabel` and `half_cut = true`
//! through the existing print queue so the operator can inspect the saved half-cut depth.
use crate::{
    AppState,
    error::{ApiResult, AppError},
    model::{Job, Printer, digest_hex, now},
    models, native_api, native_payload, native_pool, print_profiles,
    print_settings::{CutMode, JobSourceRef, NativeJob, PrintMode, PrintSettings},
    protocol::epson,
};
use anyhow::{Context, Result, ensure};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use image::{DynamicImage, GrayImage, ImageFormat, Luma};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::Cursor;

/// Official LW-Z5000 test-print label length (`L = 277` dots at 300 dpi ≈ 23.45 mm).
const TEST_LABEL_LENGTH_MM: f64 = 23.45;
const MIN_TEST_LENGTH_DOTS: u32 = 40;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HalfCutTestInput {
    pub idempotency_key: Option<String>,
}

/// Generates an original 1-bit monochrome (L8 0/255) test-label PNG sized to the loaded tape's
/// exact printable height and `TEST_LABEL_LENGTH_MM` feed length at `dpi`.
pub fn build_test_label_png(dpi: u16, height_dots: u32) -> Result<Vec<u8>> {
    ensure!(dpi > 0 && height_dots >= 8, "试印标签尺寸无效");
    let width =
        ((TEST_LABEL_LENGTH_MM * f64::from(dpi) / 25.4).round() as u32).max(MIN_TEST_LENGTH_DOTS);
    let mut img = GrayImage::from_pixel(width, height_dots, Luma([255]));

    let pad_y = (height_dots / 10).clamp(2, 8);
    let pad_x = (width / 16).clamp(6, 18);
    let stroke = (height_dots / 48).clamp(1, 3);
    let x0 = pad_x.min(width / 4);
    let x1 = width.saturating_sub(1 + x0);
    let y0 = pad_y.min(height_dots / 4);
    let y1 = height_dots.saturating_sub(1 + y0);

    let mut fill_rect = |rx0: u32, ry0: u32, rx1: u32, ry1: u32| {
        for y in ry0..=ry1.min(height_dots - 1) {
            for x in rx0..=rx1.min(width - 1) {
                img.put_pixel(x, y, Luma([0]));
            }
        }
    };

    // Outer reference frame so cut alignment and print density are easy to inspect.
    if x1 > x0 && y1 > y0 {
        fill_rect(x0, y0, x1, y0 + stroke - 1);
        fill_rect(x0, y1.saturating_sub(stroke - 1), x1, y1);
        fill_rect(x0, y0, x0 + stroke - 1, y1);
        fill_rect(x1.saturating_sub(stroke - 1), y0, x1, y1);
    }

    // Center alignment band and periodic vertical reference ticks along the feed axis.
    let mid_y = height_dots / 2;
    let bar_half = (stroke / 2).max(1);
    let inner_x0 = (x0 + stroke * 3).min(x1);
    let inner_x1 = x1.saturating_sub(stroke * 3).max(inner_x0);
    if inner_x1 > inner_x0 + 8 {
        fill_rect(
            inner_x0,
            mid_y.saturating_sub(bar_half),
            inner_x1,
            mid_y + bar_half,
        );
        let tick_span = ((y1 - y0) / 4).max(3);
        let step = ((inner_x1 - inner_x0) / 4).max(8);
        let mut tx = inner_x0 + step;
        while tx + stroke < inner_x1 {
            fill_rect(
                tx,
                mid_y.saturating_sub(tick_span),
                tx + stroke - 1,
                mid_y + tick_span,
            );
            tx += step;
        }
    }

    let mut bytes = Vec::new();
    DynamicImage::ImageLuma8(img)
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .context("生成试印图像失败")?;
    Ok(bytes)
}

fn speed_to_print_mode(profile: &models::Epson, speed: epson::options::Speed) -> PrintMode {
    if !profile.supports_low_speed() {
        return PrintMode::Standard;
    }
    match speed {
        epson::options::Speed::High => PrintMode::Fast,
        epson::options::Speed::Middle if profile.middle_speed => PrintMode::Medium,
        epson::options::Speed::Middle => PrintMode::Fast,
        epson::options::Speed::Low => PrintMode::Slow,
    }
}

fn bad(err: impl std::fmt::Display) -> AppError {
    AppError::bad(err.to_string())
}

fn enqueue_half_cut_test(
    state: &AppState,
    printer_id: &str,
    input: HalfCutTestInput,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let p: Printer = state
        .store
        .printer(printer_id)?
        .ok_or_else(AppError::missing)?;
    if p.config.adapter != "epson_labelworks" {
        return Err(AppError::bad("该机型不支持此功能"));
    }
    state.config.printer(&p.config).map_err(bad)?;
    if !p.config.enabled {
        return Err(AppError::bad("目标设备已停用"));
    }
    let profile = models::find(&p.config.adapter, &p.config.model)
        .and_then(models::Model::epson)
        .ok_or_else(|| AppError::bad("该机型不支持半切试印"))?;
    if !profile.half_cut || !profile.device_setting_half_cut_depth {
        return Err(AppError::bad("该机型不支持半切试印"));
    }
    if p.status != "ready" || p.last_error.is_some() {
        return Err(AppError::bad("目标设备未就绪，请先同步"));
    }
    let status: epson::EpsonStatus = serde_json::from_value(p.capabilities.clone())
        .map_err(|_| AppError::bad("缺少设备状态，请先同步"))?;
    if status.model != p.config.model {
        return Err(AppError::bad("设备型号与登记机型不符"));
    }
    epson::status::check_ready(&status).map_err(bad)?;
    let width_mm = print_profiles::width(&p).map_err(bad)?;
    status.validate_width(width_mm).map_err(bad)?;

    let constraints = epson::options::MediaConstraints::from_status(&status).map_err(bad)?;
    let mut epson_opts = epson::options::EpsonOptions::from_media(&status).map_err(bad)?;
    epson_opts.cut_mode = epson::options::CutMode::EachLabel;
    epson_opts.half_cut = true;
    epson_opts.half_cut_continuous = false;
    epson_opts.drop_stop = false;
    epson_opts
        .validate_media_rules(&status, &constraints)
        .map_err(bad)?;

    let height_dots = epson::printable_height(profile, width_mm).map_err(bad)?;
    let png = build_test_label_png(profile.resolution_dpi, height_dots).map_err(bad)?;
    let pages = vec![png];

    let settings = PrintSettings {
        mode: speed_to_print_mode(profile, epson_opts.speed),
        density: Some(epson_opts.density),
        cut_mode: CutMode::EachLabel,
        half_cut: true,
        mirror: epson_opts.mirror,
        expected_media_type: Some(status.media_type),
        ..Default::default()
    };
    let plan = native_api::plan(&p, &pages, 1, settings).map_err(bad)?;
    print_profiles::validate_media(&p, &plan.settings).map_err(bad)?;

    let payload = native_payload::pack(&pages).map_err(bad)?;
    let hash = digest_hex(&payload);
    let media_signature = print_profiles::media_signature(&p).map_err(bad)?;
    let idempotency_key = match input.idempotency_key {
        Some(key) => {
            if !(8..=128).contains(&key.len())
                || !key
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                return Err(AppError::bad("请求编号无效"));
            }
            key
        }
        None => format!("hct-{}", uuid::Uuid::new_v4()),
    };
    let fingerprint = digest_hex(
        &serde_json::to_vec(&(
            "half-cut-test-v1",
            &p.id,
            &hash,
            &plan.settings,
            &media_signature,
        ))
        .map_err(bad)?,
    );
    let strategy = state.store.scheduling_strategy()?;
    let native = NativeJob {
        settings: plan.settings,
        source_pages: 1,
        output_pages: 1,
        codec_version: 1,
        media_signature,
        assignment: Some(json!({
            "dispatch_mode": "fixed",
            "scheduling_strategy": strategy,
            "snapshot": native_pool::profile_snapshot(&p, &plan.profile, strategy),
        })),
        batch: None,
        confirmed_pages: None,
        recovery: None,
        source_ref: Some(JobSourceRef {
            template_id: None,
            draft_id: None,
            source_kind: Some("half_cut_test".into()),
            editor_kind: None,
        }),
        tiled: false,
    };
    let time = now();
    let job = Job {
        id: uuid::Uuid::new_v4().to_string(),
        printer_id: p.id.clone(),
        name: "半切试印".into(),
        document_format: native_payload::MIME.into(),
        copies: 1,
        status: "queued".into(),
        created_at: time,
        updated_at: time,
        remote_job_id: None,
        detail: None,
        payload_sha256: hash,
        payload_bytes: payload.len(),
        target_fingerprint: p.config.target_fingerprint(),
        recovery: None,
        native: Some(native),
        priority: crate::model::default_priority(),
        queue_order: 0,
        batch_id: None,
    };
    let (queued, created) = state
        .store
        .enqueue(job, &payload, &idempotency_key, &fingerprint)
        .map_err(|e| AppError::conflict(e.to_string()))?
        .ok_or_else(|| AppError::conflict("重复请求与原内容不一致"))?;
    if created {
        let _ = state.store.record_audit(
            "printer.half_cut_test",
            &p.id,
            &format!("{}：已加入半切试印任务", p.config.name),
        );
    }
    Ok((
        if created {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        Json(json!({ "job": queued, "created": created })),
    ))
}

pub async fn half_cut_test(
    State(s): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<HalfCutTestInput>>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let input = body.map(|Json(v)| v).unwrap_or_default();
    let state = s.clone();
    tokio::task::spawn_blocking(move || enqueue_half_cut_test(&state, &id, input))
        .await
        .map_err(|e| AppError::conflict(format!("试印任务异常：{e}")))?
}
