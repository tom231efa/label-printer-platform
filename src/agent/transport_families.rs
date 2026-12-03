//! Local-agent USB probing, FBPL candidate auto-confirmation, and print dispatch builders for
//! previous-gen Brother QL (`brother_ql`), Brother TD / RJ (`brother_tdrj`), and Brother FBPL
//! (`brother_fbpl`).

use super::wifi;
use crate::{
    AppState,
    agent::{
        auto_printer_name, channels, is_agent_usb_model,
        store::{self as agent_store},
        transport::PROBE_RPC_TIMEOUT,
    },
    model::{Printer, PrinterInput},
    models::{self, Model},
    polling::observation_key,
    print_profiles,
    print_settings::PrintSettings,
    protocol::{brother_fbpl, brother_ql, brother_tdrj, device_state::PrintFailure},
    worker,
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use lp_agent_proto::{
    AgentEndpoint, BrotherFbplUsbPlan, BrotherNotifyMode, BrotherQlUsbPlan, BrotherTdRjUsbPlan,
    ByteRange, DeviceProbeRequest, ExpectedBrotherQlMedia, ExpectedBrotherTdRjMedia, ExpectedMedia,
    MAX_PAYLOAD_BYTES, MessageBody, RawStatusFormat, TransportKind, TransportPlan,
};
use serde_json::{Value, json};

/// Default configured `media_width_mm` for an auto- or manually-registered agent printer.
///
/// Brother PT, Epson LabelWorks, and Brother QL expose a non-empty `widths` table; Brother TD / RJ
/// and Brother FBPL configure paper size per job and must keep `media_width_mm = None`.
pub(crate) fn default_media_width(model: &Model) -> Option<u8> {
    (!model.widths.is_empty()).then_some(model.default_width)
}

/// Decodes raw agent USB, Bluetooth Classic, or Wi-Fi Direct status bytes for `brother_ql`,
/// `brother_tdrj`, and `brother_fbpl` (USB / Bluetooth Classic only) into the same
/// `(status_category, capabilities)` shape used by LAN probing.
pub(crate) fn decode_family_probe_observation(
    p: &PrinterInput,
    transport: TransportKind,
    raw: &[u8],
    status_format: Option<RawStatusFormat>,
    model_hint: Option<&str>,
) -> Result<(String, Value)> {
    ensure!(
        matches!(
            transport,
            TransportKind::Usb | TransportKind::BtClassic | TransportKind::WifiDirect
        ),
        "暂不支持该代理连接方式"
    );
    match p.adapter.as_str() {
        models::ADAPTER_BROTHER_QL => {
            if let Some(fmt) = status_format {
                ensure!(fmt == RawStatusFormat::Brother32b, "设备状态格式不匹配");
            }
            let status = brother_ql::parse_status_slice(raw)?;
            let (cat, mut cap) = worker::brother_ql_observation(p, status)?;
            cap["source"] = json!(match transport {
                TransportKind::BtClassic => "brother_ql_agent_bt",
                TransportKind::WifiDirect => "brother_ql_status",
                _ => "brother_ql_agent_usb",
            });
            Ok((cat, cap))
        }
        models::ADAPTER_BROTHER_TDRJ => {
            if let Some(fmt) = status_format {
                ensure!(fmt == RawStatusFormat::Brother32b, "设备状态格式不匹配");
            }
            let status = brother_tdrj::parse_status(raw)?;
            let (cat, mut cap) = worker::brother_tdrj_observation(p, status)?;
            cap["source"] = json!(match transport {
                TransportKind::BtClassic => "brother_tdrj_agent_bt",
                TransportKind::WifiDirect => "brother_tdrj_status",
                _ => "brother_tdrj_agent_usb",
            });
            Ok((cat, cap))
        }
        models::ADAPTER_BROTHER_FBPL => {
            ensure!(
                matches!(transport, TransportKind::Usb | TransportKind::BtClassic),
                "暂不支持该代理连接方式"
            );
            if let Some(fmt) = status_format {
                ensure!(fmt == RawStatusFormat::BrotherFbpl8b, "设备状态格式不匹配");
            }
            let ext = brother_fbpl::FbplExtendedStatus::decode(raw)?;
            let reported = model_hint
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let mut probe = brother_fbpl::FbplProbeStatus::from_extended(ext, reported);
            probe.source = match transport {
                TransportKind::BtClassic => brother_fbpl::FbplStatusSource::AgentBt,
                _ => brother_fbpl::FbplStatusSource::AgentUsb,
            };
            worker::brother_fbpl_observation(p, probe)
        }
        _ => bail!("该系列暂不支持经代理接入"),
    }
}

/// Extracts an auto-alignable continuous roll width from decoded family capabilities, if applicable.
pub(crate) fn reported_family_width(adapter: &str, cap: &Value) -> Option<u8> {
    match adapter {
        models::ADAPTER_BROTHER_QL => (cap["loaded_media"]["kind"] == "continuous")
            .then(|| cap["loaded_media"]["width_code"].as_u64())
            .flatten()
            .and_then(|v| u8::try_from(v).ok()),
        _ => None,
    }
}

/// Actively probes a USB Brother FBPL candidate (`adapter == "brother_fbpl"`, confidence not yet
/// `Confirmed`) with `adapter: Some("brother_fbpl")` so the agent executes `<ESC>!S` + `~!T\r\n`,
/// then auto-registers and records the initial observation without requiring operator confirmation.
///
/// Bound to `(conn_id, identity_version)` via [`PreRegCandidateToken`] so any mid-flight device
/// change or reconnect aborts before sending or registering.
pub(crate) async fn auto_probe_fbpl_candidate(
    state: &AppState,
    agent_id: &str,
    token: crate::agent::hub::PreRegCandidateToken,
    model_hint: Option<&str>,
) -> Result<Option<Printer>> {
    let device_key = token.device_key().to_owned();
    if !state.agents.prereg_token_still_valid(&token) {
        return Ok(None);
    }
    let Ok(_slot_guard) = state
        .agents
        .acquire_auto_probe_slot(
            agent_id,
            None,
            &device_key,
            TransportKind::Usb,
            None,
            crate::agent::concurrency::DEFAULT_AUTO_PROBE_WAIT,
            || {
                let waiting =
                    crate::agent::transport::waiting_print_channels_for_agent(state, agent_id);
                state.agents.waiting_print_jobs_compete(
                    agent_id,
                    TransportKind::Usb,
                    None,
                    &waiting,
                )
            },
        )
        .await
    else {
        return Ok(None);
    };
    let req = DeviceProbeRequest {
        device_key: device_key.clone(),
        transport: TransportKind::Usb,
        adapter: Some(models::ADAPTER_BROTHER_FBPL.into()),
        model: model_hint
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        timeout_ms: Some(15_000),
        no_connect: false,
    };
    let reply = state
        .agents
        .send_prereg_request(&token, MessageBody::DeviceProbe(req), PROBE_RPC_TIMEOUT)
        .await?;
    let MessageBody::DeviceProbeResult(res) = reply else {
        return Ok(None);
    };
    if !res.ok || !state.agents.prereg_token_still_valid(&token) {
        return Ok(None);
    }
    let resolved = res
        .model_hint
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|hint| {
            models::find(models::ADAPTER_BROTHER_FBPL, hint).or_else(|| {
                brother_fbpl::identify_model(hint)
                    .and_then(|spec| models::find(models::ADAPTER_BROTHER_FBPL, spec.name))
            })
        })
        .filter(|m| is_agent_usb_model(m));
    let Some(model) = resolved else {
        return Ok(None);
    };
    let endpoint = AgentEndpoint::new(agent_id, TransportKind::Usb, &device_key)
        .map_err(|e| anyhow::anyhow!("代理设备地址无效：{e}"))?;
    let input = PrinterInput {
        name: auto_printer_name(model.name, &device_key),
        manufacturer: model.manufacturer.to_owned(),
        model: model.name.to_owned(),
        location: String::new(),
        adapter: model.adapter.to_owned(),
        endpoint: endpoint.to_string(),
        web_url: None,
        media_width_mm: default_media_width(model),
        enabled: true,
    };
    if state.config.printer(&input).is_err() {
        return Ok(None);
    }
    // Re-verify session + exact candidate device identity_version before mutating bindings.
    if !state.agents.prereg_token_still_valid(&token) {
        return Ok(None);
    }
    let (printer, _created) = agent_store::auto_register_printer(&state.store, input)?;
    if let Some(sn) = channels::bind_registered_channel(
        &state.agents,
        agent_id,
        TransportKind::Usb,
        &device_key,
        &printer.id,
    ) {
        let _ = agent_store::record_printer_agent_serial(&state.store, &printer.id, Some(&sn));
    }
    if let Some(b64) = res.raw_status_b64.as_deref()
        && let Ok(raw) = STANDARD.decode(b64)
        && let Ok((status_name, cap)) = decode_family_probe_observation(
            &printer.config,
            TransportKind::Usb,
            &raw,
            res.status_format,
            res.model_hint.as_deref(),
        )
    {
        let _ = state
            .store
            .record_poll_observation(&printer, &status_name, Some(cap), None);
        state
            .polling
            .record_activity(&printer.config.endpoint, &observation_key(&printer), true);
    }
    Ok(Some(printer))
}

/// Builds payload blob, frozen DK media check, and `BrotherQlUsb` / `BrotherQlBtClassic` /
/// `BrotherQlWifiDirect` plan for a queued QL native job.
pub(crate) fn build_brother_ql_dispatch(
    printer: &Printer,
    transport: TransportKind,
    pages: &[&[u8]],
    settings: &PrintSettings,
) -> Result<(Vec<u8>, usize, Option<ExpectedMedia>, TransportPlan)> {
    if !matches!(
        transport,
        TransportKind::Usb | TransportKind::BtClassic | TransportKind::WifiDirect
    ) {
        return Err(anyhow::Error::new(PrintFailure::pre_start(
            "暂不支持该代理连接方式",
            false,
        )));
    }
    let ql = models::find(&printer.config.adapter, &printer.config.model)
        .and_then(Model::brother_ql)
        .ok_or_else(|| anyhow::Error::new(PrintFailure::pre_start("不支持该机型", false)))?;
    let (media, mut options) = print_profiles::ql_options(settings, printer)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    options.auto_status_notify = true;
    options.copies = 1;

    let expected: brother_ql::QlStatus = serde_json::from_value(printer.capabilities.clone())
        .map_err(|_| anyhow::Error::new(PrintFailure::pre_start("请先同步设备状态", false)))?;
    if let Err(err) = brother_ql::check_ready_for(&expected, ql, media) {
        let busy = brother_ql::evaluate(&expected).recoverable_busy;
        return Err(anyhow::Error::new(PrintFailure::pre_start(
            err.to_string(),
            busy,
        )));
    }

    let encoded = brother_ql::encode_job(ql, pages, media, &options)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    let total_pages = encoded.pages.len();
    let mut blob = Vec::with_capacity(encoded.encoded_bytes);
    let mut ranges = Vec::with_capacity(total_pages);
    for page in encoded.pages {
        let offset = blob.len();
        let len = page.len();
        blob.extend_from_slice(&page);
        ranges.push(ByteRange { offset, len });
    }
    if blob.len() > MAX_PAYLOAD_BYTES {
        return Err(anyhow::Error::new(PrintFailure::pre_start(
            "打印数据超过 10 MB",
            false,
        )));
    }
    let expected_media = Some(ExpectedMedia::BrotherQl(ExpectedBrotherQlMedia {
        series_code: ql.series_code,
        model_code: ql.model_code,
        media_type: expected.media_type,
        media_width_code: expected.media_width_code,
        media_length_code: expected.media_length_code,
        require_two_color_detected: options.two_color && expected.is_two_color_roll(),
    }));
    let plan = match transport {
        TransportKind::WifiDirect => wifi::brother_ql_wifi_direct_plan(ql, ranges),
        TransportKind::BtClassic => TransportPlan::BrotherQlBtClassic(BrotherQlUsbPlan {
            pages: ranges,
            chunk_size: 1_000,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            status_timeout_ms: 15_000,
            print_timeout_ms: 150_000,
        }),
        _ => TransportPlan::BrotherQlUsb(BrotherQlUsbPlan {
            pages: ranges,
            chunk_size: 10_000,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            status_timeout_ms: 15_000,
            print_timeout_ms: 150_000,
        }),
    };
    Ok((blob, total_pages, expected_media, plan))
}

/// Builds payload blob (pages + optional `job_trailer`), model identity expectation, and
/// `BrotherTdRjUsb` / `BrotherTdRjBtClassic` / `BrotherTdRjWifiDirect` plan for a queued TD / RJ
/// native job.
pub(crate) fn build_brother_tdrj_dispatch(
    printer: &Printer,
    transport: TransportKind,
    pages: &[&[u8]],
    settings: &PrintSettings,
) -> Result<(Vec<u8>, usize, Option<ExpectedMedia>, TransportPlan)> {
    if !matches!(
        transport,
        TransportKind::Usb | TransportKind::BtClassic | TransportKind::WifiDirect
    ) {
        return Err(anyhow::Error::new(PrintFailure::pre_start(
            "暂不支持该代理连接方式",
            false,
        )));
    }
    let model = models::find(&printer.config.adapter, &printer.config.model)
        .and_then(Model::brother_tdrj)
        .ok_or_else(|| anyhow::Error::new(PrintFailure::pre_start("不支持该机型", false)))?;
    let (_resolved, mut options) = print_profiles::tdrj_options(settings, printer)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    options.auto_status = None;
    options.copies = 1;

    let expected: brother_tdrj::TdRjStatus =
        serde_json::from_value(printer.capabilities.clone())
            .map_err(|_| anyhow::Error::new(PrintFailure::pre_start("请先同步设备状态", false)))?;
    if expected.series_code != model.series_code || expected.model_code != model.model_code {
        return Err(anyhow::Error::new(PrintFailure::pre_start(
            "设备型号与登记机型不符",
            false,
        )));
    }
    brother_tdrj::check_ready(&expected)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;

    let encoded = brother_tdrj::encode_job(model, pages, &options)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    let total_pages = encoded.pages.len();
    let mut blob = Vec::with_capacity(encoded.encoded_bytes);
    let mut ranges = Vec::with_capacity(total_pages);
    for page in encoded.pages {
        let offset = blob.len();
        let len = page.len();
        blob.extend_from_slice(&page);
        ranges.push(ByteRange { offset, len });
    }
    let job_trailer = if encoded.job_trailer.is_empty() {
        None
    } else {
        let offset = blob.len();
        let len = encoded.job_trailer.len();
        blob.extend_from_slice(&encoded.job_trailer);
        Some(ByteRange { offset, len })
    };
    if blob.len() > MAX_PAYLOAD_BYTES {
        return Err(anyhow::Error::new(PrintFailure::pre_start(
            "打印数据超过 10 MB",
            false,
        )));
    }
    let expected_media = Some(ExpectedMedia::BrotherTdRj(ExpectedBrotherTdRjMedia {
        series_code: model.series_code,
        model_code: model.model_code,
    }));
    let plan = match transport {
        TransportKind::WifiDirect => {
            wifi::brother_tdrj_wifi_direct_plan(model, ranges, job_trailer)
        }
        TransportKind::BtClassic => TransportPlan::BrotherTdRjBtClassic(BrotherTdRjUsbPlan {
            pages: ranges,
            job_trailer,
            chunk_size: 1_000,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            status_timeout_ms: 15_000,
            print_timeout_ms: 150_000,
        }),
        _ => TransportPlan::BrotherTdRjUsb(BrotherTdRjUsbPlan {
            pages: ranges,
            job_trailer,
            chunk_size: 10_000,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            status_timeout_ms: 15_000,
            print_timeout_ms: 150_000,
        }),
    };
    Ok((blob, total_pages, expected_media, plan))
}

/// Builds the complete FBPL command/bitmap payload and `BrotherFbplUsb` / `BrotherFbplBtClassic`
/// plan for a queued FBPL native job, preserving `PRINT 1,N` batch-copy encoding identically to
/// LAN dispatch.
pub(crate) fn build_brother_fbpl_dispatch(
    printer: &Printer,
    transport: TransportKind,
    source: &[&[u8]],
    copies: u16,
    settings: &PrintSettings,
) -> Result<(Vec<u8>, usize, Option<ExpectedMedia>, TransportPlan)> {
    if !matches!(transport, TransportKind::Usb | TransportKind::BtClassic) {
        return Err(anyhow::Error::new(PrintFailure::pre_start(
            "暂不支持该代理连接方式",
            false,
        )));
    }
    let probe: brother_fbpl::FbplProbeStatus = serde_json::from_value(printer.capabilities.clone())
        .map_err(|_| anyhow::Error::new(PrintFailure::pre_start("请先同步设备状态", false)))?;
    let spec = models::find(&printer.config.adapter, &printer.config.model)
        .and_then(Model::brother_fbpl)
        .context("不支持该机型")
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    if probe.reported_model.is_some() && probe.matched_model.as_deref() != Some(spec.name) {
        return Err(anyhow::Error::new(PrintFailure::pre_start(
            "设备型号与登记机型不符",
            false,
        )));
    }
    if probe.device_state.blocking {
        return Err(anyhow::Error::new(PrintFailure::pre_start(
            probe.device_state.label,
            probe.device_state.recoverable_busy,
        )));
    }

    let mut options = print_profiles::fbpl_options(settings, printer)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    options.copies = copies;
    options.collate = settings.collate;
    let mut source_order: Vec<usize> = (0..source.len()).collect();
    if settings.reverse_order {
        source_order.reverse();
    }
    let ordered_pages: Vec<&[u8]> = source_order.iter().map(|&i| source[i]).collect();

    let encoded = brother_fbpl::encode_job(&printer.config.model, &ordered_pages, &options)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    if encoded.bytes.len() > MAX_PAYLOAD_BYTES {
        return Err(anyhow::Error::new(PrintFailure::pre_start(
            "打印数据超过 10 MB",
            false,
        )));
    }
    let inner = BrotherFbplUsbPlan {
        data: None,
        chunk_size: if transport == TransportKind::BtClassic {
            1_000
        } else {
            10_000
        },
        verify_model_on_precheck: true,
        status_timeout_ms: 5_000,
        write_timeout_ms: 30_000,
        completion_timeout_ms: 120_000,
    };
    let plan = match transport {
        TransportKind::BtClassic => TransportPlan::BrotherFbplBtClassic(inner),
        _ => TransportPlan::BrotherFbplUsb(inner),
    };
    Ok((encoded.bytes, encoded.total_labels, None, plan))
}

/// Resolves the auto-alignment width code reported by a `brother_raster` status snapshot.
///
/// PVC diameter codes (`25..=65`) are accepted only when the device explicitly reports media type
/// `0x12` on a PVC-capable model, and a dual-bay PVC printer configured with a PVC diameter code
/// is not overwritten by the tape slot's width while the tube bay is ready.
pub(crate) fn brother_reported_align_width(config: &PrinterInput, cap: &Value) -> Option<u8> {
    use crate::protocol::brother::{BrotherStatus, options, status};
    let w = cap["media_width_code"]
        .as_u64()
        .and_then(|v| u8::try_from(v).ok())?;
    let media_type = cap["media_type"]
        .as_u64()
        .and_then(|v| u8::try_from(v).ok());
    let pvc_model = options::supports_pvc_tube_model(&config.model);
    if options::pvc_tube_size(w).is_some() {
        return (pvc_model && media_type == Some(0x12)).then_some(w);
    }
    let configured_pvc = pvc_model
        && config
            .media_width_mm
            .is_some_and(|cw| options::pvc_tube_size(cw).is_some());
    if configured_pvc
        && media_type != Some(0x12)
        && serde_json::from_value::<BrotherStatus>(cap.clone())
            .ok()
            .and_then(|s| status::tube_bay_status(&s))
            .is_some_and(status::TubeBayStatus::ready_for_pvc)
    {
        return None;
    }
    Some(w)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::brother::parse_status;

    fn brother_input(model: &str, width: u8) -> PrinterInput {
        PrinterInput {
            name: model.into(),
            manufacturer: "Brother".into(),
            model: model.into(),
            location: String::new(),
            adapter: models::ADAPTER_BROTHER_RASTER.into(),
            endpoint: "agent://a1/usb/1".into(),
            web_url: None,
            media_width_mm: Some(width),
            enabled: true,
        }
    }

    fn e850_cap(media_type: u8, width_code: u8, tube_code: u8, ribbon_code: u8) -> Value {
        let mut frame = [0_u8; 32];
        frame[0..6].copy_from_slice(&[0x80, 0x20, 0x42, 0x30, 0x6D, 0x30]);
        frame[10] = width_code;
        frame[11] = media_type;
        frame[26] = 0x08;
        frame[27] = tube_code;
        frame[28] = ribbon_code;
        frame[29] = 0x00;
        let status = parse_status(&frame).unwrap();
        serde_json::to_value(&status).unwrap()
    }

    #[test]
    fn brother_align_width_handles_pvc_codes_and_dual_bay_preservation() {
        // Explicit 0x12 PVC status aligns on PT-E850TKW / PT-E800T / PT-E800TK.
        let cap_pvc = e850_cap(0x12, 35, 1, 1);
        assert_eq!(
            brother_reported_align_width(&brother_input("PT-E850TKW", 24), &cap_pvc),
            Some(35)
        );
        assert_eq!(
            brother_reported_align_width(&brother_input("PT-E800T", 24), &cap_pvc),
            Some(35)
        );
        assert_eq!(
            brother_reported_align_width(&brother_input("PT-E800TK", 24), &cap_pvc),
            Some(35)
        );
        // Non-PVC models never align to PVC codes, and non-0x12 frames never align to PVC codes.
        assert_eq!(
            brother_reported_align_width(&brother_input("PT-P950NW", 24), &cap_pvc),
            None
        );
        assert_eq!(
            brother_reported_align_width(
                &brother_input("PT-E850TKW", 24),
                &e850_cap(0x01, 35, 1, 1)
            ),
            None
        );
        // Dual-bay configured with PVC diameter code keeps it when tape bay holds TZe 24 and tube bay is ready.
        assert_eq!(
            brother_reported_align_width(
                &brother_input("PT-E850TKW", 35),
                &e850_cap(0x01, 24, 1, 1)
            ),
            None
        );
        // If tube bay is empty while tape bay has TZe 24, alignment updates to 24.
        assert_eq!(
            brother_reported_align_width(
                &brother_input("PT-E850TKW", 35),
                &e850_cap(0x01, 24, 0, 0)
            ),
            Some(24)
        );
    }
}
