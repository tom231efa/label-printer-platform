//! Same-session native multi-page jobs, with settings and preview frozen together.
use crate::{
    AppState,
    editor_api::{UploadPermit, blocking_with_upload},
    error::{ApiResult, AppError},
    model::{Job, Printer, digest_hex, now},
    native_color::{decode_pages_for_capability, validate_and_prepare_page},
    native_page_records::{PageRecordEncodeRequest, encode_adapter_records},
    native_payload,
    native_pool::{extra_variants_fingerprint, profile_snapshot, validate_extra_variants},
    print_profiles,
    print_settings::{NativeJob, PrintMode, PrintSettings, output_order},
    protocol::page_record::{EffectivePagePreview, EncodedPageRecord},
};
use anyhow::{Result, ensure};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[path = "native_preview.rs"]
mod preview;

pub fn routes() -> Router<AppState> {
    Router::new().route("/printers/{id}/print-capabilities", get(capabilities))
}

pub fn heavy_routes() -> Router<AppState> {
    Router::new()
        .route("/print/preview", post(preview::preview))
        .route("/jobs/native", post(create))
}
pub(super) fn bad(e: impl std::fmt::Display) -> AppError {
    AppError::bad(e.to_string())
}

fn map_pool_err(e: anyhow::Error) -> AppError {
    if e.downcast_ref::<crate::native_plan_fingerprint::PlanChangedError>()
        .is_some()
    {
        AppError::with_category(
            StatusCode::CONFLICT,
            e.to_string(),
            crate::native_plan_fingerprint::PLAN_CHANGED_CATEGORY,
        )
    } else if e
        .downcast_ref::<crate::native_pool_precut::PrecheckError>()
        .is_some()
    {
        AppError::bad(e.to_string())
    } else {
        AppError::conflict(e.to_string())
    }
}

fn plan_changed_app_err() -> AppError {
    AppError::with_category(
        StatusCode::CONFLICT,
        crate::native_plan_fingerprint::PLAN_CHANGED_MESSAGE,
        crate::native_plan_fingerprint::PLAN_CHANGED_CATEGORY,
    )
}
pub(super) fn one() -> u16 {
    1
}
#[derive(Debug, Default, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum DispatchMode {
    #[default]
    Fixed,
    Pool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NativeInput {
    printer_id: String,
    name: String,
    pages_base64: Vec<String>,
    #[serde(default = "one")]
    copies: u16,
    settings: PrintSettings,
    media_signature: Option<String>,
    target_fingerprint: Option<String>,
    idempotency_key: String,
    #[serde(default)]
    dispatch_mode: DispatchMode,
    #[serde(default)]
    candidate_targets: Vec<crate::scheduling::Target>,
    #[serde(default = "crate::model::default_priority")]
    priority: u8,
    #[serde(default)]
    scheduling_strategy: Option<String>,
    #[serde(default)]
    variants: Vec<crate::native_pool::VariantInput>,
    #[serde(default)]
    split: bool,
    #[serde(default)]
    source_ref: Option<crate::print_settings::JobSourceRef>,
    #[serde(default)]
    tiled: bool,
    #[serde(default)]
    plan_fingerprint: Option<String>,
}

pub(super) fn parse_strategy(
    requested: Option<&str>,
) -> ApiResult<Option<crate::scheduling::SchedulingStrategy>> {
    requested
        .map(|raw| {
            crate::scheduling::SchedulingStrategy::parse(raw)
                .ok_or_else(|| AppError::bad("调度策略无效"))
        })
        .transpose()
}

pub(crate) fn ensure_fixed_ready(printer: &Printer) -> Result<()> {
    ensure!(printer.config.enabled, "目标设备已停用");
    if printer.status != "ready" || printer.last_error.is_some() {
        if let Some(label) = printer.capabilities["device_state"]["label"]
            .as_str()
            .filter(|s| !s.is_empty() && *s != "就绪")
        {
            anyhow::bail!("{label}");
        }
        anyhow::bail!("目标设备未就绪，请先同步");
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub(crate) struct Plan {
    pub(crate) settings: PrintSettings,
    pub(crate) profile: print_profiles::PrintProfile,
    pub(crate) order: Vec<usize>,
    pub(crate) cut_after: Vec<bool>,
    pub(crate) half_cut_after: Vec<Option<bool>>,
    pub(crate) leading_pad_dots: Vec<u32>,
    pub(crate) pre_print_cut_before: Vec<bool>,
    pub(crate) encoded_bytes: usize,
    pub(crate) page_lengths_mm: Option<Vec<f64>>,
    pub(crate) page_feed_lengths_mm: Option<Vec<f64>>,
    pub(crate) page_records: Vec<EncodedPageRecord>,
    pub(crate) warnings: Vec<String>,
    pub(crate) page_dims: Vec<(u32, u32)>,
    pub(crate) effective_previews: Option<Vec<EffectivePagePreview>>,
}

type PreparedSourcePages = (PrintSettings, print_profiles::PrintProfile, Vec<(u32, u32)>);

fn prepare_source_pages(
    printer: &Printer,
    pages: &[Vec<u8>],
    settings: PrintSettings,
) -> Result<PreparedSourcePages> {
    let (settings, profile) = print_profiles::resolve(printer, settings)?;
    let mut page_dims = Vec::with_capacity(pages.len());
    // Decode and validate each source PNG once against the color/binary pixel contract.
    // Confirmation preview pixels are generated strictly by the protocol encoder pass.
    for page in pages {
        let (width, height, _) = validate_and_prepare_page(
            page,
            &profile,
            profile.color_capability,
            false,
            false,
            false,
        )?;
        page_dims.push((width, height));
    }
    Ok((settings, profile, page_dims))
}

fn plan_from_encoded(
    settings: PrintSettings,
    profile: print_profiles::PrintProfile,
    order: Vec<usize>,
    page_dims: Vec<(u32, u32)>,
    encoded: crate::protocol::page_record::EncodedAdapterOutput,
) -> Result<Plan> {
    let cut_after = encoded.cut_after();
    let half_cut_after = encoded.half_cut_after();
    let leading_pad_dots = encoded.leading_pad_dots();
    let pre_print_cut_before = encoded.pre_print_cut_before();
    let page_lengths_mm = encoded.page_lengths_mm();
    let page_feed_lengths_mm = encoded.feed_lengths_mm();
    ensure!(
        cut_after.len() == order.len()
            && half_cut_after.len() == order.len()
            && leading_pad_dots.len() == order.len()
            && pre_print_cut_before.len() == order.len(),
        "切割设置异常，无法创建任务"
    );
    Ok(Plan {
        settings,
        profile,
        order,
        cut_after,
        half_cut_after,
        leading_pad_dots,
        pre_print_cut_before,
        encoded_bytes: encoded.encoded_bytes,
        page_lengths_mm: Some(page_lengths_mm),
        page_feed_lengths_mm: Some(page_feed_lengths_mm),
        page_records: encoded.page_records,
        warnings: encoded.warnings,
        page_dims,
        effective_previews: encoded.effective_previews,
    })
}

pub(crate) fn plan(
    printer: &Printer,
    pages: &[Vec<u8>],
    copies: u16,
    settings: PrintSettings,
) -> Result<Plan> {
    plan_with_preview(printer, pages, copies, settings, false)
}

pub(crate) fn plan_with_preview(
    printer: &Printer,
    pages: &[Vec<u8>],
    copies: u16,
    settings: PrintSettings,
    with_preview: bool,
) -> Result<Plan> {
    let (settings, profile, page_dims) = prepare_source_pages(printer, pages, settings)?;
    let most = print_profiles::copies_max(printer);
    ensure!(copies <= most, "该机型单次最多打印 {most} 份");
    let order = output_order(pages.len(), copies, &settings)?;
    let encoded = encode_adapter_records(&PageRecordEncodeRequest {
        printer,
        source_pages: pages,
        order: &order,
        copies,
        settings: &settings,
        with_preview_pngs: with_preview,
    })?;
    plan_from_encoded(settings, profile, order, page_dims, encoded)
}

/// Validates source PNGs and resolves settings/profile for a print pool without rejecting a
/// whole batch merely because the combined batch exceeds 64 MB or `copies_max` before splitting.
/// Every surviving device or segment is still strictly validated by the pool planner.
pub(crate) fn plan_for_pool_with_preview(
    printer: &Printer,
    pages: &[Vec<u8>],
    copies: u16,
    settings: PrintSettings,
    with_preview: bool,
) -> Result<Plan> {
    let (settings, profile, page_dims) = prepare_source_pages(printer, pages, settings)?;
    let full_order = output_order(pages.len(), copies, &settings)?;
    let most = print_profiles::copies_max(printer);
    if copies <= most {
        match encode_adapter_records(&PageRecordEncodeRequest {
            printer,
            source_pages: pages,
            order: &full_order,
            copies,
            settings: &settings,
            with_preview_pngs: with_preview,
        }) {
            Ok(encoded) => {
                return plan_from_encoded(settings, profile, full_order, page_dims, encoded);
            }
            Err(err) => {
                let msg = err.to_string();
                let is_batch_overflow =
                    msg.contains("打印数据超过 64 MB") || msg.contains("打印数据超出上限");
                if !is_batch_overflow {
                    return Err(err);
                }
            }
        }
    }
    let mut warnings = Vec::new();
    let mut previews = with_preview.then(|| Vec::with_capacity(pages.len()));
    let first_source = full_order.first().copied().unwrap_or(0);
    for idx in 0..pages.len() {
        let mut one_settings = settings.clone();
        if printer.config.adapter == crate::models::ADAPTER_EPSON_LABELWORKS && idx != first_source
        {
            one_settings.pre_print_cut = Some(true);
        }
        let one = encode_adapter_records(&PageRecordEncodeRequest {
            printer,
            source_pages: pages,
            order: &[idx],
            copies: 1,
            settings: &one_settings,
            with_preview_pngs: with_preview,
        })?;
        if idx == 0 {
            warnings = one.warnings;
        }
        if let (Some(out), Some(mut one_previews)) = (previews.as_mut(), one.effective_previews)
            && let Some(preview) = one_previews.pop()
        {
            out.push(preview);
        }
    }
    let total = full_order.len();
    Ok(Plan {
        settings,
        profile,
        order: full_order,
        cut_after: vec![false; total],
        half_cut_after: vec![None; total],
        leading_pad_dots: vec![0; total],
        pre_print_cut_before: vec![false; total],
        encoded_bytes: 0,
        page_lengths_mm: None,
        page_feed_lengths_mm: None,
        page_records: Vec::new(),
        warnings,
        page_dims,
        effective_previews: previews,
    })
}

async fn capabilities(State(s): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let p = s.store.printer(&id)?.ok_or_else(AppError::missing)?;
    s.config.printer(&p.config).map_err(bad)?;
    let mut value = print_profiles::capabilities(&p).map_err(bad)?;
    value["polling"] = serde_json::to_value(s.polling.snapshot_for(&p)).map_err(bad)?;
    if let Some((preference, at)) = s.store.print_preference(&p)? {
        value["last_used_settings"] = serde_json::to_value(preference.settings).map_err(bad)?;
        value["last_used_at"] = json!(at);
    } else {
        value["last_used_settings"] = Value::Null;
        value["last_used_at"] = Value::Null;
    }
    Ok(Json(value))
}
async fn create(
    State(s): State<AppState>,
    upload: UploadPermit,
    Json(input): Json<NativeInput>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let state = s.clone();
    blocking_with_upload(&s, upload, move || {
        if input.name.trim().is_empty()
            || input.name.len() > 200
            || input.name.chars().any(char::is_control)
        {
            return Err(AppError::bad("任务名称无效"));
        }
        if !(8..=128).contains(&input.idempotency_key.len())
            || !input
                .idempotency_key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(AppError::bad("请求编号无效"));
        }
        if input.settings.mode == PrintMode::Default {
            return Err(AppError::bad("请先预览并确认打印模式"));
        }
        if input.priority > 100 || input.candidate_targets.len() > 16 {
            return Err(AppError::bad("优先级须为 0–100，最多 16 台"));
        }
        if (input.dispatch_mode == DispatchMode::Fixed && !input.candidate_targets.is_empty())
            || (input.dispatch_mode == DispatchMode::Pool && input.candidate_targets.is_empty())
        {
            return Err(AppError::bad("目标设备与候选设备配置不匹配"));
        }
        let explicit_strategy = parse_strategy(input.scheduling_strategy.as_deref())?;
        if !input.variants.is_empty() && input.dispatch_mode != DispatchMode::Pool {
            return Err(AppError::bad("固定目标不支持多机型配置"));
        }
        if input.split && input.dispatch_mode != DispatchMode::Pool {
            return Err(AppError::bad("固定目标不支持多机拆分"));
        }
        let capability = state
            .store
            .printer(&input.printer_id)?
            .map_or(crate::imaging::ColorCapability::Monochrome1Bit, |pr| {
                crate::imaging::job_color_capability(&pr, &input.settings)
            });
        let (pages, primary_bytes) =
            decode_pages_for_capability(input.pages_base64, 0, capability).map_err(bad)?;
        let payload = native_payload::pack_for_capability(&pages, capability).map_err(bad)?;
        let hash = digest_hex(&payload);
        // Fingerprint the exact frozen client request before any live-state normalization.
        let mut fingerprint = digest_hex(
            &serde_json::to_vec(&(
                &input.printer_id,
                &input.name,
                input.copies,
                &hash,
                &input.settings,
                &input.media_signature,
                input.dispatch_mode,
                &input.candidate_targets,
                input.priority,
            ))
            .map_err(bad)?,
        );
        if let Some(target) = &input.target_fingerprint {
            fingerprint = digest_hex(
                &serde_json::to_vec(&("preview-target-v1", &fingerprint, target)).map_err(bad)?,
            );
        }
        if let Some(strategy) = explicit_strategy {
            fingerprint = digest_hex(
                &serde_json::to_vec(&("scheduling-strategy-v1", &fingerprint, strategy))
                    .map_err(bad)?,
            );
        }
        if !input.variants.is_empty() || input.split {
            fingerprint = extra_variants_fingerprint(&fingerprint, input.split, &input.variants)
                .map_err(bad)?;
        }
        if let Some(source_ref) = &input.source_ref {
            fingerprint = digest_hex(
                &serde_json::to_vec(&("source-ref-v1", &fingerprint, source_ref)).map_err(bad)?,
            );
        }
        if input.tiled {
            fingerprint =
                digest_hex(&serde_json::to_vec(&("tiled-v1", &fingerprint, true)).map_err(bad)?);
        }
        let expected_plan_fp = input
            .plan_fingerprint
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        if let Some(ref pfp) = expected_plan_fp {
            fingerprint =
                digest_hex(&serde_json::to_vec(&("plan-fp-v1", &fingerprint, pfp)).map_err(bad)?);
        }
        if input.dispatch_mode == DispatchMode::Pool {
            if let Some(existing) = state
                .store
                .idempotent_split(&input.idempotency_key, &fingerprint)
                .map_err(map_pool_err)?
            {
                let mut body = json!({
                    "job": existing.jobs.first(),
                    "created": false,
                });
                if existing.batch.is_some() || existing.jobs.len() > 1 {
                    body["jobs"] = serde_json::to_value(&existing.jobs).map_err(bad)?;
                    body["batch"] = serde_json::to_value(&existing.batch).map_err(bad)?;
                }
                return Ok((StatusCode::OK, Json(body)));
            }
        } else if let Some(existing) = state
            .store
            .idempotent_job(&input.idempotency_key, &fingerprint)
            .map_err(map_pool_err)?
        {
            return Ok((
                StatusCode::OK,
                Json(json!({"job":existing,"created":false})),
            ));
        }
        let strategy = match explicit_strategy {
            Some(value) => value,
            None => state.store.scheduling_strategy()?,
        };
        if !input.variants.is_empty()
            && strategy != crate::scheduling::SchedulingStrategy::WidthAndColor
        {
            return Err(AppError::bad("多机型打印须选宽度与颜色一致"));
        }
        let p = state
            .store
            .printer(&input.printer_id)?
            .ok_or_else(AppError::missing)?;
        state.config.printer(&p.config).map_err(bad)?;
        if input.target_fingerprint.as_deref() != Some(&p.config.target_fingerprint()) {
            return Err(if expected_plan_fp.is_some() {
                plan_changed_app_err()
            } else {
                AppError::conflict("设备配置已变化，请重新预览")
            });
        }
        if input.dispatch_mode == DispatchMode::Pool
            && !crate::models::supports_print_pool(&p.config.adapter)
        {
            return Err(AppError::bad("该机型暂不支持打印池"));
        }
        if let Err(err) =
            print_profiles::validate_media_signature(&p, input.media_signature.as_deref())
        {
            return Err(if expected_plan_fp.is_some() {
                plan_changed_app_err()
            } else {
                map_pool_err(err)
            });
        }
        if input.dispatch_mode == DispatchMode::Fixed
            && let Err(err) = ensure_fixed_ready(&p)
        {
            return Err(if expected_plan_fp.is_some() {
                plan_changed_app_err()
            } else {
                bad(err)
            });
        }
        let plan = if input.dispatch_mode == DispatchMode::Pool {
            plan_for_pool_with_preview(&p, &pages, input.copies, input.settings, false)
        } else {
            plan(&p, &pages, input.copies, input.settings)
        }
        .map_err(bad)?;
        if input.tiled {
            print_profiles::validate_tiling(&p, &plan.settings).map_err(bad)?;
        }
        let validated_variants = if input.variants.is_empty() {
            Vec::new()
        } else {
            validate_extra_variants(
                &state,
                primary_bytes,
                pages.len(),
                input.copies,
                input.variants,
                false,
            )
            .map_err(|err| {
                if expected_plan_fp.is_some() {
                    plan_changed_app_err()
                } else {
                    bad(err)
                }
            })?
            .valid
        };
        if input.dispatch_mode == DispatchMode::Pool && (input.split || input.copies > 1) {
            crate::native_pool::validate_split_order(&validated_variants, &plan.order)
                .map_err(bad)?;
        }
        let fixed_assignment = if input.dispatch_mode == DispatchMode::Fixed {
            Some(json!({
                "dispatch_mode": "fixed",
                "scheduling_strategy": strategy,
                "snapshot": profile_snapshot(&p, &plan.profile, strategy),
            }))
        } else {
            None
        };
        let native = NativeJob {
            settings: plan.settings,
            source_pages: pages.len(),
            output_pages: plan.order.len(),
            codec_version: 1,
            media_signature: input.media_signature,
            assignment: fixed_assignment,
            batch: None,
            confirmed_pages: None,
            recovery: None,
            source_ref: input.source_ref,
            tiled: input.tiled,
        };
        if input.dispatch_mode == DispatchMode::Fixed && expected_plan_fp.is_none() {
            crate::native_encoding_plan::validate_records_printable_area(&plan.page_records)
                .map_err(bad)?;
            print_profiles::validate_media(&p, &native.settings).map_err(bad)?;
            crate::native_encoding_plan::validate_channel_budget(&p, plan.encoded_bytes)
                .map_err(bad)?;
        }
        let time = now();
        let job = Job {
            id: uuid::Uuid::new_v4().to_string(),
            printer_id: p.id.clone(),
            name: input.name,
            document_format: native_payload::MIME.into(),
            copies: i32::from(input.copies),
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
            priority: input.priority,
            queue_order: 0,
            batch_id: None,
        };
        if input.dispatch_mode == DispatchMode::Pool
            && (input.copies > 1 || input.split || !validated_variants.is_empty())
        {
            let cap_snap = crate::agent::pool_capacity::PoolCapacitySnapshot::capture_all(&state);
            let req = crate::store::SplitEnqueueRequest {
                job_template: job,
                primary_pages: pages,
                primary_payload: payload,
                primary_profile: plan.profile,
                variants: validated_variants,
                idempotency_key: input.idempotency_key,
                fingerprint,
                targets: input.candidate_targets,
                strategy,
                split: input.copies == 1 && input.split,
                expected_plan_fingerprint: expected_plan_fp,
            };
            let result = if input.copies > 1 {
                state
                    .store
                    .enqueue_native_pool_dynamic_with_capacity(req, Some(&cap_snap))
            } else {
                state
                    .store
                    .enqueue_native_pool_split_with_capacity(req, Some(&cap_snap))
            }
            .map_err(map_pool_err)?
            .ok_or_else(|| AppError::conflict("重复请求与原内容不一致"))?;
            let code = if result.created {
                StatusCode::CREATED
            } else {
                StatusCode::OK
            };
            let mut body = json!({
                "job": result.jobs.first(),
                "created": result.created,
                "scheduling": result.scheduling,
            });
            if result.batch.is_some() || result.jobs.len() > 1 {
                body["jobs"] = serde_json::to_value(&result.jobs).map_err(bad)?;
                body["batch"] = serde_json::to_value(&result.batch).map_err(bad)?;
                if let Some(split_plan) = &result.split_plan {
                    body["split_plan"] = serde_json::to_value(split_plan).map_err(bad)?;
                }
            }
            return Ok((code, Json(body)));
        }
        let (job, created, scheduling) = if input.dispatch_mode == DispatchMode::Pool {
            let cap_snap = crate::agent::pool_capacity::PoolCapacitySnapshot::capture_all(&state);
            let result = state
                .store
                .enqueue_native_pool_verified(
                    job,
                    &payload,
                    &input.idempotency_key,
                    &fingerprint,
                    &input.candidate_targets,
                    strategy,
                    Some(&cap_snap),
                    expected_plan_fp.as_deref(),
                )
                .map_err(map_pool_err)?
                .ok_or_else(|| AppError::conflict("重复请求与原内容不一致"))?;
            (
                result.job,
                result.created,
                serde_json::to_value(result.scheduling).map_err(bad)?,
            )
        } else {
            let (job, created) = state
                .store
                .enqueue_native_fixed(
                    job,
                    &pages,
                    &payload,
                    &input.idempotency_key,
                    &fingerprint,
                    expected_plan_fp.as_deref(),
                )
                .map_err(map_pool_err)?
                .ok_or_else(|| AppError::conflict("重复请求与原内容不一致"))?;
            (job, created, Value::Null)
        };
        Ok((
            if created {
                StatusCode::CREATED
            } else {
                StatusCode::OK
            },
            Json(json!({"job":job,"created":created,"scheduling":scheduling})),
        ))
    })
    .await
}

/// Called under the endpoint lock after a fresh probe and again by the protocol.
pub fn validate_queued(printer: &Printer, job: &Job, payload: &[u8]) -> Result<()> {
    let native = job
        .native
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("任务数据不完整"))?;
    ensure!(
        native.codec_version == 1 && job.document_format == native_payload::MIME,
        "任务格式版本不支持"
    );
    let mut settings = native.settings.clone();
    print_profiles::adapt_for_queued(printer, &mut settings);
    let capability = crate::imaging::job_color_capability(printer, &settings);
    let pages = native_payload::unpack_for_capability(payload, capability)?;
    let order = output_order(pages.len(), u16::try_from(job.copies)?, &settings)?;
    ensure!(
        pages.len() == native.source_pages && order.len() == native.output_pages,
        "任务张数异常"
    );
    print_profiles::validate_media_signature(printer, native.media_signature.as_deref())?;
    print_profiles::validate_media(printer, &settings)?;
    if native.tiled {
        print_profiles::validate_tiling(printer, &settings)?;
    }
    Ok(())
}

pub async fn print_queued(
    printer: &Printer,
    job: &Job,
    payload: &[u8],
    from_template: bool,
) -> Result<()> {
    let native = job
        .native
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("任务数据不完整"))?;
    let mut settings = native.settings.clone();
    print_profiles::adapt_for_queued(printer, &mut settings);
    let capability = crate::imaging::job_color_capability(printer, &settings);
    let source = native_payload::unpack_for_capability(payload, capability)?;
    let copies = u16::try_from(job.copies)?;
    let order = output_order(source.len(), copies, &settings)?;
    crate::native_dispatch::print_adapter(
        printer,
        &source,
        &order,
        copies,
        &settings,
        from_template,
    )
    .await
}
