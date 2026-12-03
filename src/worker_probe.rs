//! Device probing and observation builders for `worker`.
use crate::{
    AppState,
    model::{Printer, PrinterInput},
    protocol::{
        self, brother, brother_fbpl, brother_ql, brother_ql2, brother_tdrj, brother_vc500w,
        device_state::{DeviceState, StatusIssue, StatusSeverity},
        epson,
    },
};
use anyhow::{Context, Result};
use serde_json::{Value, json};
#[cfg(test)]
use {crate::protocol::snmp::Patience, std::net::SocketAddr};

pub(super) async fn inspect(state: &AppState, printer: &Printer) -> Result<(String, Value)> {
    let p = &printer.config;
    state.config.printer(p)?;
    if p.endpoint.starts_with("agent://") {
        return crate::agent::transport::probe_printer(state, printer).await;
    }
    match p.adapter.as_str() {
        "ipp" => {
            let cap = state.ipp.inspect(&p.endpoint).await?;
            let status = match cap.state {
                Some(3) => "ready",
                Some(4) => "busy",
                Some(5) => "stopped",
                _ => "unknown",
            };
            Ok((status.into(), serde_json::to_value(cap)?))
        }
        "brother_raster" => inspect_brother(printer).await,
        "brother_ql" => {
            let status = brother_ql::probe(&p.endpoint).await?;
            brother_ql_observation(p, status)
        }
        "brother_ql2" => inspect_brother_ql2(p).await,
        "brother_fbpl" => {
            let status = brother_fbpl::probe(&p.endpoint).await?;
            brother_fbpl_observation(p, status)
        }
        "brother_tdrj" => {
            let status = brother_tdrj::probe(&p.endpoint, None).await?;
            brother_tdrj_observation(p, status)
        }
        "brother_vc500w" => {
            let snapshot = brother_vc500w::probe(&p.endpoint).await.map_err(|err| {
                let refused = err.chain().any(|cause| {
                    cause
                        .downcast_ref::<std::io::Error>()
                        .is_some_and(|io| io.kind() == std::io::ErrorKind::ConnectionRefused)
                });
                if refused
                    && let Some(host) = reqwest::Url::parse(&p.endpoint)
                        .ok()
                        .and_then(|u| u.host_str().map(str::to_owned))
                {
                    anyhow::anyhow!("打印端口未开启，请访问 https://{host} 开启")
                } else {
                    err
                }
            })?;
            brother_vc500w_observation(p, snapshot)
        }
        "epson_labelworks" => {
            let status = epson::probe(&p.endpoint).await?;
            epson_observation(p, status)
        }
        "raw_tcp" => {
            let peer = protocol::connect(&p.endpoint).await?.peer_addr();
            let mut cap = json!({"document_formats":["application/octet-stream"],"confirmation":"transport_only"});
            // What the printer says about itself through the standard printer MIB is added for the
            // operator. A reachable port stays the only condition for sending an already encoded file.
            if let Ok(peer) = peer
                && let Some(Value::Object(reported)) =
                    protocol::printer_mib::observe(peer.ip()).await
            {
                for (key, value) in reported {
                    cap[key] = value;
                }
            }
            Ok(("port_ready".into(), cap))
        }
        _ => anyhow::bail!("不支持该接入方式"),
    }
}

fn apply_model_mismatch(device_state: &mut DeviceState, expected_model: &str) {
    device_state.issues.insert(
        0,
        StatusIssue::with_category(
            "model_mismatch",
            "型号不匹配",
            StatusSeverity::Error,
            format!("实际型号与登记型号 {expected_model} 不符"),
            "model_mismatch",
        ),
    );
    device_state.category = "stopped".into();
    device_state.label = "型号不匹配".into();
    device_state.severity = StatusSeverity::Error;
    device_state.blocking = true;
    device_state.recoverable_busy = false;
}

pub(crate) fn brother_ql_observation(
    p: &PrinterInput,
    status: brother_ql::QlStatus,
) -> Result<(String, Value)> {
    let ql = crate::models::find(&p.adapter, &p.model)
        .and_then(crate::models::Model::brother_ql)
        .context("不支持该机型")?;
    let summary = brother_ql::summarize(&status);
    let mut device_state = summary.device_state.clone();
    let same_model = status.series_code == ql.series_code && status.model_code == ql.model_code;
    if !same_model {
        apply_model_mismatch(&mut device_state, &p.model);
    }
    let two_color_detected = status.is_two_color_roll();
    let matched_media = summary
        .loaded_media
        .matched_code
        .as_deref()
        .and_then(|code| brother_ql::find_media(ql, code).ok());
    let mut loaded_media = serde_json::to_value(&summary.loaded_media)?;
    if let Some(m) = matched_media {
        loaded_media["shape"] = json!(m.shape);
        loaded_media["center_hole_no_print_mm"] =
            json!(brother_ql::media_center_hole_no_print_mm(m.code));
        loaded_media["two_color_capable"] =
            json!(m.two_color_capable && ql.options.two_color_black_red);
    } else {
        loaded_media["two_color_capable"] = json!(false);
    }
    loaded_media["two_color_detected"] = json!(two_color_detected);
    if two_color_detected {
        loaded_media["display_name"] = json!("连续卷 62 mm（黑红卷）");
    }
    let classification = device_state.category.clone();
    let mut cap = serde_json::to_value(&status)?;
    cap["source"] = json!("brother_ql_status");
    cap["model_name"] = json!(summary.model_name);
    cap["document_formats"] = if same_model {
        json!(["image/png"])
    } else {
        json!([])
    };
    cap["resolution_dpi"] = json!(ql.head_dpi);
    cap["loaded_media"] = loaded_media;
    cap["roll_media_kind"] = if two_color_detected {
        json!("dk_2251_bicolor")
    } else {
        json!("unknown")
    };
    cap["native_print_allowed"] = json!(same_model && summary.can_print);
    cap["device_state"] = serde_json::to_value(&device_state)?;
    Ok((classification, cap))
}

async fn inspect_brother_ql2(p: &PrinterInput) -> Result<(String, Value)> {
    let ql2 = crate::models::find(&p.adapter, &p.model)
        .and_then(crate::models::Model::brother_ql2)
        .context("不支持该机型")?;
    let (status, chip) = brother_ql2::probe_with_chip(&p.endpoint, ql2).await?;
    brother_ql2_observation(p, status, chip)
}

fn rgb_hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

pub(crate) fn brother_ql2_observation(
    p: &PrinterInput,
    status: brother_ql2::Ql2Status,
    chip: Option<brother_ql2::Ql2LoadedChipMedia>,
) -> Result<(String, Value)> {
    let ql2 = crate::models::find(&p.adapter, &p.model)
        .and_then(crate::models::Model::brother_ql2)
        .context("不支持该机型")?;
    let summary = brother_ql2::summarize_with_loaded_chip(&status, chip.as_ref());
    let mut device_state = summary.device_state.clone();
    let same_model = status.series_code == ql2.series_code && status.model_code == ql2.model_code;
    if !same_model {
        apply_model_mismatch(&mut device_state, &p.model);
    }
    let two_color_detected = summary.loaded_media.two_color_roll;
    let matched_media = summary
        .loaded_media
        .matched_code
        .as_deref()
        .and_then(|code| brother_ql2::find_media(ql2, code).ok());
    let chip_media = matched_media
        .is_none()
        .then(|| {
            chip.as_ref()
                .and_then(|c| brother_ql2::chip_media_for_status(&status, ql2, c).ok())
        })
        .flatten();
    let mut loaded_media = serde_json::to_value(&summary.loaded_media)?;
    if let Some(m) = matched_media {
        loaded_media["shape"] = json!(m.shape);
        loaded_media["two_color_capable"] =
            json!(m.two_color_capable && ql2.options.two_color_black_red);
    } else if let Some(m) = chip_media {
        loaded_media["shape"] = json!(m.shape);
        loaded_media["two_color_capable"] =
            json!(m.two_color_capable && ql2.options.two_color_black_red);
        loaded_media["chip_supported"] = json!(true);
    } else {
        loaded_media["two_color_capable"] = json!(false);
    }
    loaded_media["two_color_detected"] = json!(two_color_detected);
    loaded_media["remaining_percent"] = json!(summary.remaining_percent);
    if let Some(c) = &chip {
        if !c.display_name.trim().is_empty() {
            loaded_media["chip_name"] = json!(c.display_name.trim());
        }
        if c.total_length_mm > 0 {
            loaded_media["total_length_mm"] = json!(c.total_length_mm);
        }
        loaded_media["color_structure"] = json!(c.color_structure);
        loaded_media["background_rgb"] = json!(rgb_hex(c.background_color_rgb));
        loaded_media["text_rgb"] = json!(rgb_hex(c.text_color_1_rgb));
        if c.color_structure == brother_ql2::Ql2ChipColorStructure::BiColor {
            loaded_media["text2_rgb"] = json!(rgb_hex(c.text_color_2_rgb));
        }
    }
    let classification = device_state.category.clone();
    let mut cap = serde_json::to_value(&status)?;
    cap["source"] = json!("brother_ql2_status");
    cap["model_name"] = json!(summary.model_name);
    cap["document_formats"] = if same_model {
        json!(["image/png"])
    } else {
        json!([])
    };
    cap["resolution_dpi"] = json!(ql2.head_dpi);
    cap["supports_mode9"] = json!(summary.supports_mode9);
    cap["remaining_percent"] = json!(summary.remaining_percent);
    cap["loaded_media"] = loaded_media;
    if let Some(c) = chip {
        cap["media_chip"] = serde_json::to_value(&c)?;
    }
    cap["native_print_allowed"] = json!(same_model && summary.can_print);
    cap["device_state"] = serde_json::to_value(&device_state)?;
    Ok((classification, cap))
}

pub(crate) fn brother_fbpl_observation(
    p: &PrinterInput,
    probe: brother_fbpl::FbplProbeStatus,
) -> Result<(String, Value)> {
    let spec = crate::models::find(&p.adapter, &p.model)
        .and_then(crate::models::Model::brother_fbpl)
        .context("不支持该机型")?;
    let mut device_state = probe.device_state.clone();
    let mismatch =
        probe.reported_model.is_some() && probe.matched_model.as_deref() != Some(spec.name);
    if mismatch {
        apply_model_mismatch(&mut device_state, &p.model);
    }
    let classification = device_state.category.clone();
    let mut cap = serde_json::to_value(&probe)?;
    cap["document_formats"] = if !mismatch {
        json!(["image/png"])
    } else {
        json!([])
    };
    cap["resolution_dpi"] = json!(spec.resolution_dpi);
    cap["dots_per_mm"] = json!(spec.dots_per_mm);
    cap["native_print_allowed"] = json!(!mismatch && probe.can_print);
    cap["device_state"] = serde_json::to_value(&device_state)?;
    Ok((classification, cap))
}

pub(crate) fn brother_tdrj_observation(
    p: &PrinterInput,
    status: brother_tdrj::TdRjStatus,
) -> Result<(String, Value)> {
    let spec = crate::models::find(&p.adapter, &p.model)
        .and_then(crate::models::Model::brother_tdrj)
        .context("不支持该机型")?;
    let mut device_state = brother_tdrj::evaluate(&status);
    let same_model = status.series_code == spec.series_code && status.model_code == spec.model_code;
    if !same_model {
        apply_model_mismatch(&mut device_state, &p.model);
    }
    let matched_paper = (status.media_width_mm > 0).then(|| {
        brother_tdrj::papers_for_model(spec).iter().find(|paper| {
            let w = ((u32::from(paper.width_01mm) + 5) / 10) as u8;
            let l = ((u32::from(paper.length_01mm) + 5) / 10) as u8;
            paper.status_media_type == status.media_type_raw
                && w == status.media_width_mm
                && (status.media_kind == brother_tdrj::MediaKind::Continuous
                    || l == status.media_length_mm)
        })
    });
    let matched_paper = matched_paper.flatten();
    let kind = match status.media_kind {
        brother_tdrj::MediaKind::Continuous => "continuous",
        brother_tdrj::MediaKind::DieCut => "die_cut",
        brother_tdrj::MediaKind::Unspecified => "unspecified",
        brother_tdrj::MediaKind::Unknown(_) => "unknown",
    };
    let display_name = if let Some(paper) = matched_paper {
        Some(paper.name_mm.to_owned())
    } else if status.media_kind == brother_tdrj::MediaKind::Continuous && status.media_width_mm > 0
    {
        Some(format!("连续纸 {} mm", status.media_width_mm))
    } else if status.media_kind == brother_tdrj::MediaKind::DieCut
        && status.media_width_mm > 0
        && status.media_length_mm > 0
    {
        Some(format!(
            "标签 {}×{} mm",
            status.media_width_mm, status.media_length_mm
        ))
    } else {
        None
    };
    let loaded_media = json!({
        "kind": kind,
        "sensor_reported": false,
        "matched_paper_id": matched_paper.map(|paper| paper.paper_id),
        "matched_code": matched_paper.map(|paper| paper.paper_id.to_string()),
        "display_name": display_name,
        "width_mm": (status.media_width_mm > 0).then_some(status.media_width_mm),
        "length_mm": (status.media_length_mm > 0).then_some(status.media_length_mm),
    });
    let classification = device_state.category.clone();
    let mut cap = serde_json::to_value(&status)?;
    cap["source"] = json!("brother_tdrj_status");
    cap["document_formats"] = if same_model {
        json!(["image/png"])
    } else {
        json!([])
    };
    cap["resolution_dpi"] = json!(spec.resolution_dpi);
    cap["loaded_media"] = loaded_media;
    cap["native_print_allowed"] = json!(same_model && !device_state.blocking);
    cap["device_state"] = serde_json::to_value(&device_state)?;
    Ok((classification, cap))
}

pub(crate) fn brother_vc500w_observation(
    p: &PrinterInput,
    snapshot: brother_vc500w::Vc500wProbeSnapshot,
) -> Result<(String, Value)> {
    let mut device_state = snapshot.summary.device_state.clone();
    let same_model = brother_vc500w::matches_model_name(&snapshot.config.model_name)
        || brother_vc500w::matches_mdns_name(&snapshot.config.model_name);
    if !same_model {
        apply_model_mismatch(&mut device_state, &p.model);
    }
    let loaded = &snapshot.summary.loaded_roll;
    let roll = snapshot.config.loaded_roll();
    let mut loaded_roll = serde_json::to_value(loaded)?;
    loaded_roll["physical_width_mm"] = json!(roll.map(|r| r.physical_width_mm));
    let loaded_media = json!({
        "kind": if loaded.present { "continuous" } else { "no_media" },
        "matched_code": loaded.part_number,
        "cassette_type": loaded.cassette_type,
        "display_name": loaded.display_name,
        "width_mm": loaded.nominal_width_mm,
        "physical_width_mm": roll.map(|r| r.physical_width_mm),
        "remain_inches": loaded.remain_inches,
        "low_media_warning": loaded.low_media_warning,
        "present": loaded.present,
        "supported": loaded.supported,
    });
    let classification = device_state.category.clone();
    let mut cap = serde_json::to_value(&snapshot.status)?;
    cap["source"] = json!("brother_vc500w_xml");
    cap["model_name"] = json!(snapshot.config.model_name);
    cap["display_name"] = json!(snapshot.config.display_name());
    cap["config"] = serde_json::to_value(&snapshot.config)?;
    cap["document_formats"] = if same_model {
        json!(["image/png"])
    } else {
        json!([])
    };
    cap["crossweb_dpi"] = json!(snapshot.summary.crossweb_dpi);
    cap["resolution_dpi"] = json!(snapshot.summary.crossweb_dpi.unwrap_or(313));
    cap["modes"] = serde_json::to_value(&snapshot.summary.modes)?;
    cap["remain_inches"] = json!(snapshot.summary.remain_inches);
    cap["low_media_warning"] = json!(snapshot.summary.low_media_warning);
    cap["loaded_roll"] = loaded_roll;
    cap["loaded_media"] = loaded_media;
    cap["dynamic_geometry"] = json!(true);
    cap["color_capability"] = json!(crate::imaging::ColorCapability::FullColorRgb24);
    cap["native_print_allowed"] = json!(same_model && snapshot.summary.can_print);
    cap["device_state"] = serde_json::to_value(&device_state)?;
    Ok((classification, cap))
}

pub(crate) fn epson_observation(
    p: &PrinterInput,
    mut status: epson::EpsonStatus,
) -> Result<(String, Value)> {
    // Geometry follows the configured model, which is what jobs are prepared for.
    let model = epson::profile(&p.model)?;
    let width = p.media_width_mm.unwrap_or(0);
    let mut device_state = epson::status::evaluate(&status);
    let same_model = status.model == p.model;
    if !same_model {
        let msg = format!("实际型号与登记型号 {} 不符", p.model);
        status.warnings.push(msg.clone());
        device_state.issues.insert(
            0,
            StatusIssue::with_category(
                "model_mismatch",
                "型号不匹配",
                StatusSeverity::Error,
                msg,
                "model_mismatch",
            ),
        );
        device_state.category = "stopped".into();
        device_state.label = "型号不匹配".into();
        device_state.severity = StatusSeverity::Error;
        device_state.blocking = true;
        device_state.recoverable_busy = false;
    }
    let classification = device_state.category.clone();
    let native_allowed = same_model && status.validate_ready(width).is_ok();
    let mut cap = serde_json::to_value(&status)?;
    cap["source"] = json!("epson_lwprint_udp");
    cap["document_formats"] = json!(["image/png"]);
    cap["resolution_dpi"] = json!(model.resolution_dpi);
    cap["printable_height_points"] = json!(epson::printable_height(model, width)?);
    cap["min_length_dots"] = json!(1);
    cap["max_length_dots"] = json!(epson::max_length_dots(model));
    cap["native_print_allowed"] = json!(native_allowed);
    cap["device_state"] = serde_json::to_value(&device_state)?;
    Ok((classification, cap))
}

async fn inspect_brother(printer: &Printer) -> Result<(String, Value)> {
    let p = &printer.config;
    // The status page answers at once and is the only source that names the command mode, so it is
    // read first. For P-touch Template mode, we also read the SNMP 32-byte status block (matching
    // official Brother LAN behavior: SNMP answers in any command mode without opening TCP 9100),
    // falling back to width-only web status if SNMP is unavailable.
    let was_template = matches!(
        printer.capabilities["source"].as_str(),
        Some("brother_web" | "brother_web_snmp")
    ) && printer.capabilities["model_name"] == p.model
        && printer.capabilities["command_mode"] == "P-touch Template";
    let web = protocol::web_status::brother(&p.endpoint, p.web_url.as_deref(), &p.model).await;
    match &web {
        Ok(cap) if cap["command_mode"] == "P-touch Template" => {
            return match brother::probe_snmp_brief(&p.endpoint).await {
                Ok(status) => brother_web_snmp_observation(cap.clone(), status, p),
                Err(_) => Ok(brother_web_observation(cap.clone(), p)),
            };
        }
        // Another status source cannot tell whether the printer still is in Template mode, and a job
        // sent on that basis would leave the mode switched.
        Err(_) if was_template => anyhow::bail!("设备状态暂时不可读，请稍后重试"),
        _ => {}
    }
    // The full status block: from the SNMP agent, or from the print port of a two-way link.
    let status = match brother::probe(&p.endpoint).await {
        Ok(status) => status,
        Err(e) => {
            let short = crate::error::log_user_message(
                &format!("brother probe failed ({})", printer.id),
                &e,
            );
            let cap = web.with_context(|| format!("无法获取设备状态：{short}"))?;
            return Ok(brother_web_observation(cap, p));
        }
    };
    brother_status_observation(status, p)
}

/// Testable helper for Template-mode web + SNMP observation against an explicit SNMP agent address.
#[cfg(test)]
pub(crate) async fn inspect_brother_template_at(
    web_cap: Value,
    p: &PrinterInput,
    agent: SocketAddr,
) -> Result<(String, Value)> {
    match brother::probe_snmp_at(agent, Patience::BRIEF).await {
        Ok(status) => brother_web_snmp_observation(web_cap, status, p),
        Err(_) => Ok(brother_web_observation(web_cap, p)),
    }
}

pub(crate) fn brother_status_observation(
    status: brother::BrotherStatus,
    p: &PrinterInput,
) -> Result<(String, Value)> {
    let mut device_state = brother::status::evaluate(&status);
    let configured = crate::models::brother_by_status_codes(status.series_code, status.model_code)
        .is_some_and(|model| model.name == p.model);
    if !configured {
        device_state.issues.insert(
            0,
            StatusIssue::with_category(
                "model_mismatch",
                "型号不匹配",
                StatusSeverity::Error,
                format!("实际型号与登记型号 {} 不符", p.model),
                "model_mismatch",
            ),
        );
        device_state.category = "stopped".into();
        device_state.label = "型号不匹配".into();
        device_state.severity = StatusSeverity::Error;
        device_state.blocking = true;
        device_state.recoverable_busy = false;
    }
    let state = device_state.category.clone();
    let mut cap = serde_json::to_value(&status)?;
    // Only the configured model's own status makes the device a target for label images.
    cap["document_formats"] = if configured {
        json!(["image/png"])
    } else {
        json!([])
    };
    cap["resolution_dpi"] = json!(brother_head_dpi(p));
    cap["native_print_allowed"] = json!(
        configured
            && !device_state.blocking
            && brother::media::validate_native_media(&status, p.media_width_mm.unwrap_or(0))
                .is_ok()
    );
    cap["device_state"] = serde_json::to_value(&device_state)?;
    Ok((state, cap))
}

/// Merges a Template-mode status webpage observation with the SNMP 32-byte status block.
/// Keeps command-mode detection and Template→Raster→Template switching intact while supplying full
/// media type, width code, tape color, text color, power, and error details.
pub(crate) fn brother_web_snmp_observation(
    web_cap: Value,
    status: brother::BrotherStatus,
    p: &PrinterInput,
) -> Result<(String, Value)> {
    let mut device_state = brother::status::evaluate_merged(&status, &web_cap);
    let configured = crate::models::brother_by_status_codes(status.series_code, status.model_code)
        .is_some_and(|model| model.name == p.model);
    if !configured {
        device_state.issues.insert(
            0,
            StatusIssue::with_category(
                "model_mismatch",
                "型号不匹配",
                StatusSeverity::Error,
                format!("实际型号与登记型号 {} 不符", p.model),
                "model_mismatch",
            ),
        );
        device_state.category = "stopped".into();
        device_state.label = "型号不匹配".into();
        device_state.severity = StatusSeverity::Error;
        device_state.blocking = true;
        device_state.recoverable_busy = false;
    }
    let state = device_state.category.clone();
    let mut cap = serde_json::to_value(&status)?;
    cap["source"] = json!("brother_web_snmp");
    cap["model_name"] = web_cap["model_name"].clone();
    cap["device_status"] = web_cap["device_status"].clone();
    cap["command_mode"] = web_cap["command_mode"].clone();
    cap["web_media_status"] = web_cap["web_media_status"].clone();
    cap["web_media_label"] = web_cap["web_media_label"].clone();
    cap["width_mm"] = web_cap["width_mm"].clone();
    cap["document_formats"] = if configured {
        json!(["image/png"])
    } else {
        json!([])
    };
    cap["resolution_dpi"] = json!(brother_head_dpi(p));
    cap["native_print_allowed"] = json!(
        configured
            && !device_state.blocking
            && brother::media::validate_native_media(&status, p.media_width_mm.unwrap_or(0))
                .is_ok()
    );
    cap["can_switch_mode_for_print"] = json!(template_mode_eligible(&cap, p));
    cap["device_state"] = serde_json::to_value(&device_state)?;
    Ok((state, cap))
}

/// Resolution across the tape of the configured model's series.
fn brother_head_dpi(p: &PrinterInput) -> Option<u32> {
    crate::models::brother_series(&p.model).map(|series| series.head_dpi)
}

pub(crate) fn brother_web_observation(mut cap: Value, p: &PrinterInput) -> (String, Value) {
    let device_state = brother::status::evaluate_web(&cap);
    cap["document_formats"] = json!(["image/png"]);
    cap["resolution_dpi"] = json!(brother_head_dpi(p));
    cap["can_switch_mode_for_print"] = json!(template_mode_eligible(&cap, p));
    cap["device_state"] = serde_json::to_value(&device_state).unwrap_or(Value::Null);
    (device_state.category, cap)
}

pub(crate) fn template_mode_eligible(cap: &Value, p: &PrinterInput) -> bool {
    let base_ok = cap["model_name"] == p.model
        && cap["device_status"] == "READY"
        && cap["command_mode"] == "P-touch Template";
    if !base_ok {
        return false;
    }
    let web_empty = cap["web_media_status"]
        .as_str()
        .is_some_and(|s| s.eq_ignore_ascii_case("Empty"));
    match cap["source"].as_str() {
        Some("brother_web") => {
            !web_empty
                && p.media_width_mm.is_some_and(|width| {
                    brother::options::pvc_tube_size(width).is_none()
                        && cap["width_mm"].as_f64()
                            == Some(crate::models::width_mm(&p.adapter, width))
                })
        }
        Some("brother_web_snmp") => {
            let Ok(status) = serde_json::from_value::<brother::BrotherStatus>(cap.clone()) else {
                return false;
            };
            let configured_width = p.media_width_mm.unwrap_or(0);
            let pvc_configured = brother::options::supports_pvc_tube_model(&p.model)
                && brother::options::pvc_tube_size(configured_width).is_some();
            let tube_ready = brother::status::tube_bay_status(&status)
                .is_some_and(brother::status::TubeBayStatus::ready_for_pvc);
            let width_ok = if pvc_configured {
                (status.media_type == 0x12 && status.media_width_code == configured_width)
                    || tube_ready
            } else {
                !web_empty && p.media_width_mm == Some(status.media_width_code)
            };
            crate::models::brother_by_status_codes(status.series_code, status.model_code)
                .is_some_and(|model| model.name == p.model)
                && !brother::status::evaluate_merged(&status, cap).blocking
                && width_ok
        }
        _ => false,
    }
}

/// Merges an observed status update captured mid-print or pre-write into the existing capabilities
/// snapshot while preserving transport/web metadata such as `command_mode` and `resolution_dpi`.
pub(super) fn merge_observed_update(
    base: &Value,
    update: &protocol::device_state::ObservedUpdate,
) -> Value {
    let mut merged = base.clone();
    if !merged.is_object() {
        return update.capabilities.clone();
    }
    if let (Some(dst), Some(src)) = (merged.as_object_mut(), update.capabilities.as_object()) {
        for (key, value) in src {
            dst.insert(key.clone(), value.clone());
        }
        if dst.get("can_switch_mode_for_print").is_some() && update.status != "ready" {
            dst.insert("can_switch_mode_for_print".into(), json!(false));
        }
        if dst.get("native_print_allowed").is_some() && update.status != "ready" {
            dst.insert("native_print_allowed".into(), json!(false));
        }
    }
    merged
}

#[cfg(test)]
#[path = "worker_probe_tests.rs"]
mod tests;
