//! Read-only, evidence-backed proposals. No probe, persistent mutation or print.
use crate::{
    AppState,
    error::{ApiResult, AppError},
    model::Printer,
    print_automation,
    print_settings::{PrintMode, PrintSettings},
};
use anyhow::{Result, ensure};
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::post,
};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ContentHints {
    pub bitmap_images: u16,
    pub solid_fills: u16,
    pub limited_barcodes: u16,
}
impl ContentHints {
    pub(crate) fn validate(&self) -> Result<()> {
        ensure!(
            self.bitmap_images <= 200 && self.solid_fills <= 200 && self.limited_barcodes <= 200,
            "内容计数须在 0 到 200 之间"
        );
        Ok(())
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigureInput {
    source: String,
    settings: Option<PrintSettings>,
    #[serde(default)]
    content: ContentHints,
}
pub fn routes() -> Router<AppState> {
    Router::new().route("/printers/{id}/print-configuration", post(configure))
}
async fn configure(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(input): Json<ConfigureInput>,
) -> ApiResult<Json<Value>> {
    let printer = state.store.printer(&id)?.ok_or_else(AppError::missing)?;
    state
        .config
        .printer(&printer.config)
        .map_err(|e| AppError::bad(e.to_string()))?;
    let last_used = state
        .store
        .print_preference(&printer)?
        .map(|(p, _)| p.settings);
    let result = proposal(
        &printer,
        &input.source,
        input.settings,
        last_used,
        &input.content,
    )
    .map_err(|e| AppError::bad(e.to_string()))?;
    Ok(Json(result))
}

pub fn proposal(
    printer: &Printer,
    source: &str,
    current: Option<PrintSettings>,
    last_used: Option<PrintSettings>,
    content: &ContentHints,
) -> Result<Value> {
    content.validate()?;
    let mut result = print_automation::configure(printer, source, current.clone(), last_used)?;
    let mut proposed: PrintSettings = serde_json::from_value(result["proposed_settings"].clone())?;
    if printer.config.adapter != "epson_labelworks" {
        return Ok(result);
    }
    let epson_model = crate::protocol::epson::profile(&printer.config.model)?;
    if !epson_model.supports_low_speed() {
        return Ok(result);
    }
    // Content-based speed limits for Epson LabelWorks (images/solid fills -> Low; 1D barcodes -> Medium).
    // The content is declared by the editor, not inferred from opaque PNG pixels.
    let (mode, reason) = if content.bitmap_images > 0 || content.solid_fills > 0 {
        (PrintMode::Slow, "含图片或实心填充，已改低速")
    } else if content.limited_barcodes > 0 && proposed.mode == PrintMode::Fast {
        if epson_model.middle_speed {
            (PrintMode::Medium, "包含一维条码，已自动改为中速")
        } else {
            (PrintMode::Slow, "含一维条码，已改低速")
        }
    } else {
        return Ok(result);
    };
    if proposed.mode == mode {
        return Ok(result);
    }
    proposed.mode = mode;
    let before = current
        .as_ref()
        .map(|s| json!(s.mode))
        .unwrap_or(Value::Null);
    let changes = result["changes"]
        .as_array_mut()
        .expect("proposal changes array");
    changes.retain(|entry| entry["field"] != "mode");
    if before != json!(mode) {
        changes.push(
            json!({"field":"mode","from":before,"to":mode,"reason":reason,
            "evidence":"内容限速规则"}),
        );
    }
    result["proposed_settings"] = serde_json::to_value(proposed)?;
    result["warnings"]
        .as_array_mut()
        .expect("proposal warnings array")
        .push(json!(reason));
    Ok(result)
}
