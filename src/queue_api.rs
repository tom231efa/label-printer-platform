//! Queue routes inherit the root API's authentication and CSRF protection.
use crate::{
    AppState,
    agent::{channel_links, channels},
    error::{ApiResult, AppError},
    model::Page,
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::HeaderMap,
    response::Response,
    routing::{get, put},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/queue", get(queue))
        .route("/jobs/{id}/queue", put(move_job))
}
async fn queue(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(page): Query<Page>,
) -> ApiResult<Response> {
    let mut payload = state.store.queue(&page)?;
    if let Some(items) = payload["items"].as_array_mut()
        && !items.is_empty()
    {
        let printers: HashMap<String, _> = state
            .store
            .printers()?
            .into_iter()
            .map(|p| (p.id.clone(), p))
            .collect();
        let manual_links = channel_links::list_all_manual_links(&state.store)?;
        let identities = crate::agent::reconcile::list_all_printer_identities(&state.store)?;
        for item in items {
            if item["hold"]["code"].as_str() == Some("ready")
                && let Some(pid) = item["printer_id"].as_str()
                && let Some(printer) = printers.get(pid)
                && channels::is_printer_agent_busy(
                    &state,
                    printer,
                    manual_links.get(pid),
                    identities.get(pid),
                )
            {
                item["hold"]["code"] = json!("agent_busy");
                item["hold"]["printer_status"] = json!("agent_busy");
            }
        }
    }
    crate::api::json_etag(&headers, &payload)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveInput {
    priority: u8,
    before_job_id: Option<String>,
    expected_revision: i64,
}
async fn move_job(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<MoveInput>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        state
            .store
            .move_queued(
                &id,
                input.priority,
                input.before_job_id.as_deref(),
                input.expected_revision,
            )
            .map_err(|e| AppError::conflict(e.to_string()))?,
    ))
}
