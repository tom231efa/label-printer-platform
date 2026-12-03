//! HTTP routes for manual job recovery (retry, switch printer, abandon) and split-batch details.
use crate::{
    AppState,
    editor_api::blocking,
    editor_store::{EditorKind, ResourceKind},
    error::{ApiResult, AppError},
    print_settings::JobSourceRef,
    store::{RecoverRequest, Store, validate_recover_request},
};
use anyhow::Result;
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Default, Deserialize)]
struct RecoveryOptionsQuery {
    #[serde(default)]
    resume_from_page: Option<usize>,
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/jobs/{id}/recovery", get(recovery_options))
        .route("/jobs/{id}/recover", post(recover))
        .route("/batches/{id}", get(batch_detail))
        .route("/batches/{id}/cancel", post(cancel_batch))
}

fn infer_editor_kind_from_source_kind(source_kind: Option<&str>) -> Option<EditorKind> {
    match source_kind {
        Some("unified" | "unified_editor") => Some(EditorKind::Unified),
        Some("color" | "color_editor") => Some(EditorKind::Color),
        Some("mono" | "mono_editor" | "editor") => Some(EditorKind::Mono),
        _ => None,
    }
}

/// Resolves the live `editor_kind` (`mono` / `color` / `unified`) for a job's recovery source
/// reference so historical `mono`/`color` snapshots, upgraded templates, and new `unified`
/// snapshots all expose a consistent recovery target while leaving non-editor sources untouched.
pub(crate) fn resolve_source_ref_editor_kind(
    store: &Store,
    source_ref: &JobSourceRef,
) -> Result<Option<EditorKind>> {
    let draft_id = source_ref
        .draft_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(id) = draft_id
        && let Some(kind) = store.draft_editor_kind(id)?
    {
        return Ok(Some(kind));
    }
    let template_id = source_ref
        .template_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(id) = template_id
        && let Some(kind) = store.resource_editor_kind(ResourceKind::Template, id)?
    {
        return Ok(Some(kind));
    }
    if let Some(explicit) = source_ref.editor_kind.as_deref()
        && let Ok(kind) = EditorKind::parse(explicit)
    {
        return Ok(Some(kind));
    }
    if let Some(inferred) = infer_editor_kind_from_source_kind(source_ref.source_kind.as_deref()) {
        return Ok(Some(inferred));
    }
    if draft_id.is_some() || template_id.is_some() {
        return Ok(Some(EditorKind::Mono));
    }
    Ok(None)
}

async fn recovery_options(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<RecoveryOptionsQuery>,
) -> ApiResult<Json<Value>> {
    if query.resume_from_page == Some(0) {
        return Err(AppError::bad("续打起始张无效"));
    }
    let resume_from_page = query.resume_from_page;
    let s = state.clone();
    blocking(&state, move || {
        let mut options = s
            .store
            .recovery_options(&id, resume_from_page, &s.config)
            .map_err(|e| AppError::bad_err("recovery options invalid", e))?
            .ok_or_else(AppError::missing)?;
        if let Some(ref mut source_ref) = options.source_ref {
            source_ref.editor_kind = resolve_source_ref_editor_kind(&s.store, source_ref)?
                .map(|kind| kind.as_str().to_owned());
        }
        Ok(Json(
            serde_json::to_value(options).map_err(anyhow::Error::from)?,
        ))
    })
    .await
}

async fn recover(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<RecoverRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    validate_recover_request(&input)
        .map_err(|e| AppError::bad_err("recover request invalid", e))?;
    let s = state.clone();
    blocking(&state, move || {
        let outcome = s
            .store
            .recover_job(&id, input, &s.config)
            .map_err(|e| AppError::conflict_err("recover job failed", e))?
            .ok_or_else(AppError::missing)?;
        let code = if outcome.created {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        };
        Ok((
            code,
            Json(serde_json::to_value(outcome).map_err(anyhow::Error::from)?),
        ))
    })
    .await
}

async fn batch_detail(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let (batch, jobs) = state
        .store
        .batch_detail(&id)?
        .ok_or_else(AppError::missing)?;
    Ok(Json(json!({"batch": batch, "jobs": jobs})))
}

async fn cancel_batch(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let s = state.clone();
    blocking(&state, move || {
        let (batch, jobs) = s.store.cancel_batch(&id)?.ok_or_else(AppError::missing)?;
        Ok(Json(json!({"batch": batch, "jobs": jobs})))
    })
    .await
}
