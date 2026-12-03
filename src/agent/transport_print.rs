//! Platform-to-agent print job execution layer: Brother/Epson dispatch construction and
//! irreversible write-boundary enforcement with progress tracking.

use super::{families, wifi};
use crate::{
    AppState,
    agent::{
        channels::{self, ResolvedChannel},
        concurrency::{AgentBusyError, AgentSlotGuard},
        hub::JobChannelEvent,
        store::{self as agent_store},
        transport::{decode_observed_update, short_error_text, wifi_host_status_for},
    },
    model::{Job, Printer, digest_hex},
    models, native_payload,
    polling::observation_key,
    print_profiles,
    print_settings::output_order,
    protocol::{
        brother,
        device_state::PrintFailure,
        epson::{self, options::EpsonOptions},
    },
};
use anyhow::Result;
use lp_agent_proto::{
    BrotherBlePlan, BrotherBtClassicPlan, BrotherNotifyMode, BrotherUsbPlan, ByteRange,
    EpsonBlePlan, EpsonBtClassicPlan, EpsonBtStatusProtocol, EpsonCompletionMode, EpsonGroupPlan,
    EpsonUsbPlan, ErrorCode, ExpectedBrotherMedia, ExpectedEpsonMedia, ExpectedMedia, JobDispatch,
    JobOutcome, JobPhase, MAX_PAYLOAD_BYTES, MessageBody, TransportKind, TransportPlan,
};
use std::{collections::BTreeMap, time::Duration};

/// Dispatches a queued native multi-page job through a local agent.
pub async fn print_native(
    state: &AppState,
    printer: &Printer,
    job: &Job,
    payload: &[u8],
) -> Result<()> {
    let mut none = None;
    print_native_with_slot(state, printer, job, payload, &mut none).await
}

/// Dispatches a queued native multi-page job through a local agent while holding a pre-acquired
/// concurrency slot guard (which is detached on wait timeout if the WebSocket stays connected).
pub async fn print_native_with_slot(
    state: &AppState,
    printer: &Printer,
    job: &Job,
    payload: &[u8],
    slot_guard: &mut Option<AgentSlotGuard>,
) -> Result<()> {
    let native = job
        .native
        .as_ref()
        .ok_or_else(|| anyhow::Error::new(PrintFailure::pre_start("任务数据不完整", false)))?;
    let mut settings = native.settings.clone();
    print_profiles::adapt_for_queued(printer, &mut settings);
    let capability = crate::imaging::job_color_capability(printer, &settings);
    let source = native_payload::unpack_for_capability(payload, capability)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    let copies = u16::try_from(job.copies)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    let order = output_order(source.len(), copies, &settings)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    let pages: Vec<&[u8]> = order.iter().map(|&i| source[i]).collect();

    let channel = channels::resolve_channel(state, printer)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;

    let (blob, total_pages, expected_media, plan) = match printer.config.adapter.as_str() {
        models::ADAPTER_BROTHER_RASTER => {
            let width = print_profiles::width(printer)
                .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
            let options = print_profiles::brother_options(&settings, printer)
                .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
            build_brother_dispatch(printer, channel.transport, &pages, width, &options)?
        }
        models::ADAPTER_BROTHER_QL2 => crate::agent::brother_ql2::build_dispatch(
            printer,
            channel.transport,
            &pages,
            &settings,
        )?,
        models::ADAPTER_EPSON_LABELWORKS => {
            let width = print_profiles::width(printer)
                .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
            let options = print_profiles::epson_options(&printer.config.model, &settings)
                .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
            build_epson_dispatch(printer, channel.transport, &pages, width, &options)?
        }
        models::ADAPTER_BROTHER_QL => {
            families::build_brother_ql_dispatch(printer, channel.transport, &pages, &settings)?
        }
        models::ADAPTER_BROTHER_TDRJ => {
            families::build_brother_tdrj_dispatch(printer, channel.transport, &pages, &settings)?
        }
        models::ADAPTER_BROTHER_FBPL => families::build_brother_fbpl_dispatch(
            printer,
            channel.transport,
            &source,
            copies,
            &settings,
        )?,
        models::ADAPTER_BROTHER_VC500W => crate::agent::brother_vc500w::build_dispatch(
            printer,
            channel.transport,
            &source,
            copies,
            &order,
            &settings,
        )?,
        _ => {
            return Err(anyhow::Error::new(PrintFailure::pre_start(
                "该系列暂不支持经代理打印",
                false,
            )));
        }
    };

    execute_agent_dispatch(
        state,
        printer,
        channel,
        job,
        blob,
        total_pages,
        expected_media,
        plan,
        slot_guard,
    )
    .await
}

/// Dispatches a legacy single-PNG job (`POST /api/jobs`) through a local agent.
pub async fn print_legacy(
    state: &AppState,
    printer: &Printer,
    job: &Job,
    payload: &[u8],
) -> Result<()> {
    let mut none = None;
    print_legacy_with_slot(state, printer, job, payload, &mut none).await
}

/// Dispatches a legacy single-PNG job through a local agent while holding a concurrency slot guard.
pub async fn print_legacy_with_slot(
    state: &AppState,
    printer: &Printer,
    job: &Job,
    payload: &[u8],
    slot_guard: &mut Option<AgentSlotGuard>,
) -> Result<()> {
    let channel = channels::resolve_channel(state, printer)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    let width = printer.config.media_width_mm.unwrap_or(0);
    let (blob, total_pages, expected_media, plan) = match printer.config.adapter.as_str() {
        models::ADAPTER_BROTHER_RASTER => {
            let options = brother::options::PrintOptions::for_model(&printer.config.model)
                .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
            build_brother_dispatch(printer, channel.transport, &[payload], width, &options)?
        }
        models::ADAPTER_EPSON_LABELWORKS => {
            let options = EpsonOptions::default();
            build_epson_dispatch(printer, channel.transport, &[payload], width, &options)?
        }
        models::ADAPTER_BROTHER_QL
        | models::ADAPTER_BROTHER_QL2
        | models::ADAPTER_BROTHER_FBPL
        | models::ADAPTER_BROTHER_TDRJ
        | models::ADAPTER_BROTHER_VC500W => {
            return Err(anyhow::Error::new(PrintFailure::pre_start(
                "请通过编辑或快速打印提交",
                false,
            )));
        }
        _ => {
            return Err(anyhow::Error::new(PrintFailure::pre_start(
                "该系列暂不支持经代理打印",
                false,
            )));
        }
    };
    execute_agent_dispatch(
        state,
        printer,
        channel,
        job,
        blob,
        total_pages,
        expected_media,
        plan,
        slot_guard,
    )
    .await
}

fn build_brother_dispatch(
    printer: &Printer,
    transport: TransportKind,
    pages: &[&[u8]],
    width: u8,
    options: &brother::options::PrintOptions,
) -> Result<(Vec<u8>, usize, Option<ExpectedMedia>, TransportPlan)> {
    let expected: brother::BrotherStatus = serde_json::from_value(printer.capabilities.clone())
        .map_err(|_| anyhow::Error::new(PrintFailure::pre_start("请先同步设备状态", false)))?;
    brother::status::check_ready(&expected)
        .and_then(|()| options.validate_for_status(&expected, width))
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;

    let encoded = brother::encode_job(pages, width, options)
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
    let expected_media = Some(ExpectedMedia::Brother(ExpectedBrotherMedia {
        model_code: expected.model_code,
        media_type: expected.media_type,
        media_width_code: expected.media_width_code,
        media_length_mm: expected.media_length_mm,
        tape_color: expected.tape_color,
        text_color: expected.text_color,
    }));
    let plan = match transport {
        TransportKind::Usb => TransportPlan::BrotherUsb(BrotherUsbPlan {
            pages: ranges,
            chunk_size: 10_000,
            invalidate_bytes: options.series.invalidate_bytes,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            status_timeout_ms: 15_000,
            print_timeout_ms: 150_000,
        }),
        TransportKind::BtClassic => {
            let insecure_rfcomm = models::find(&printer.config.adapter, &printer.config.model)
                .and_then(|m| m.brother())
                .and_then(|b| b.agent_identifiers.bluetooth_classic)
                .is_some_and(|bt| bt.insecure_rfcomm);
            TransportPlan::BrotherBtClassic(BrotherBtClassicPlan {
                pages: ranges,
                chunk_size: 1_000,
                invalidate_bytes: options.series.invalidate_bytes,
                insecure_rfcomm,
                send_auto_status_enable: false,
                switch_to_mode_byte: None,
                restore_mode_byte: None,
                notify_mode: BrotherNotifyMode::ThreeFramePerPage,
                post_connect_delay_ms: 100,
                pre_close_delay_ms: 200,
                status_timeout_ms: 15_000,
                print_timeout_ms: 150_000,
            })
        }
        TransportKind::Ble => {
            let mtu_request = models::find(&printer.config.adapter, &printer.config.model)
                .and_then(|m| m.brother())
                .and_then(|b| b.agent_identifiers.ble)
                .and_then(|ble| ble.mtu_request)
                .unwrap_or(512);
            TransportPlan::BrotherBle(BrotherBlePlan {
                pages: ranges,
                chunk_size: 4_096,
                invalidate_bytes: options.series.invalidate_bytes,
                mtu_request,
                send_auto_status_enable: false,
                switch_to_mode_byte: None,
                restore_mode_byte: None,
                notify_mode: BrotherNotifyMode::ThreeFramePerPage,
                status_timeout_ms: 15_000,
                print_timeout_ms: 150_000,
            })
        }
        TransportKind::WifiDirect => {
            wifi::brother_wifi_direct_plan(printer, ranges, options.series.invalidate_bytes)
        }
    };
    Ok((blob, total_pages, expected_media, plan))
}

fn epson_agent_media_keys(status_length: u8) -> &'static [&'static str] {
    match status_length {
        8 => &[],
        12 => &["TO", "IR"],
        20 => &["TO", "IR", "TC", "RC"],
        22 => &["TS", "T8S", "T8O", "T8T"],
        78 => &[
            "T8O", "TS", "TO", "T8S", "T8T", "T8B", "IR", "TC", "RC", "TWS", "BR", "BTW", "BTK",
        ],
        _ => &[],
    }
}

fn epson_bt_status_protocol(model_name: &str) -> Result<EpsonBtStatusProtocol> {
    let bt = models::find(models::ADAPTER_EPSON_LABELWORKS, model_name)
        .and_then(|m| m.epson())
        .and_then(|e| e.agent_identifiers.bluetooth_classic)
        .ok_or_else(|| {
            anyhow::Error::new(PrintFailure::pre_start("该机型不支持蓝牙打印", false))
        })?;
    if bt.status_command.eq_ignore_ascii_case("I") {
        Ok(EpsonBtStatusProtocol::Gen2I)
    } else if bt.status_command.eq_ignore_ascii_case("Q") {
        Ok(EpsonBtStatusProtocol::Gen1Q)
    } else {
        Err(anyhow::Error::new(PrintFailure::pre_start(
            "不支持该蓝牙状态格式",
            false,
        )))
    }
}

fn build_epson_dispatch(
    printer: &Printer,
    transport: TransportKind,
    pages: &[&[u8]],
    width: u8,
    options: &EpsonOptions,
) -> Result<(Vec<u8>, usize, Option<ExpectedMedia>, TransportPlan)> {
    let profile = epson::profile(&printer.config.model)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    let expected: epson::EpsonStatus = serde_json::from_value(printer.capabilities.clone())
        .map_err(|_| anyhow::Error::new(PrintFailure::pre_start("请先同步设备状态", false)))?;
    expected
        .validate_ready_with_options(width, options)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;

    let encoded =
        epson::encode_pages_with_status(&printer.config.model, pages, width, 1, options, &expected)
            .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;
    let total_pages = usize::from(encoded.total_pages);
    let mut blob = Vec::new();
    let mut groups = Vec::with_capacity(encoded.groups.len());
    for g in encoded.groups {
        let offset = blob.len();
        let len = g.data.len();
        blob.extend_from_slice(&g.data);
        groups.push(EpsonGroupPlan {
            offset,
            len,
            expected_pages: g.expected_pages,
        });
    }
    if blob.len() > MAX_PAYLOAD_BYTES {
        return Err(anyhow::Error::new(PrintFailure::pre_start(
            "打印数据超过 10 MB",
            false,
        )));
    }

    let (media_keys, plan) = match transport {
        TransportKind::Usb => {
            let uses_lock = matches!(profile.status_length, 20 | 22 | 78);
            (
                epson_agent_media_keys(profile.status_length),
                TransportPlan::EpsonUsb(EpsonUsbPlan {
                    groups,
                    chunk_size: 8_192,
                    status_length: profile.status_length,
                    use_ownership_lock: uses_lock,
                    completion_mode: if uses_lock {
                        EpsonCompletionMode::PageCounter
                    } else {
                        EpsonCompletionMode::StatusMotionOnly
                    },
                    ep0_recipient: None,
                    port_ready_timeout_ms: 10_000,
                    completion_timeout_ms: 120_000,
                }),
            )
        }
        TransportKind::BtClassic => {
            let status_protocol = epson_bt_status_protocol(&printer.config.model)?;
            let (keys, completion_mode): (&[&str], EpsonCompletionMode) = match status_protocol {
                EpsonBtStatusProtocol::Gen1Q => (&[], EpsonCompletionMode::StatusMotionOnly),
                EpsonBtStatusProtocol::Gen2I => {
                    (epson_agent_media_keys(78), EpsonCompletionMode::PageCounter)
                }
            };
            (
                keys,
                TransportPlan::EpsonBtClassic(EpsonBtClassicPlan {
                    groups,
                    chunk_size: 1_024,
                    status_protocol,
                    completion_mode,
                    post_connect_delay_ms: 100,
                    pre_close_delay_ms: 200,
                    status_timeout_ms: 10_000,
                    completion_timeout_ms: 120_000,
                }),
            )
        }
        TransportKind::Ble => {
            let ble = models::find(models::ADAPTER_EPSON_LABELWORKS, &printer.config.model)
                .and_then(|m| m.epson())
                .and_then(|e| e.agent_identifiers.ble)
                .ok_or_else(|| {
                    anyhow::Error::new(PrintFailure::pre_start("该机型不支持低功耗蓝牙打印", false))
                })?;
            let completion_mode = if matches!(profile.status_length, 20 | 22 | 78) {
                EpsonCompletionMode::PageCounter
            } else {
                EpsonCompletionMode::StatusMotionOnly
            };
            (
                epson_agent_media_keys(profile.status_length),
                TransportPlan::EpsonBle(EpsonBlePlan {
                    groups,
                    chunk_size: 1_024,
                    mtu_request: 247,
                    speed_type: ble.speed_type,
                    completion_mode,
                    status_timeout_ms: 10_000,
                    completion_timeout_ms: 120_000,
                }),
            )
        }
        TransportKind::WifiDirect => (
            epson_agent_media_keys(profile.status_length),
            wifi::epson_wifi_direct_plan(&printer.config.model, groups, profile.status_length),
        ),
    };

    let mut raw_fields = BTreeMap::new();
    for key in media_keys {
        if let Some(&val) = expected.raw_fields.get(*key) {
            raw_fields.insert((*key).to_owned(), val);
        }
    }
    let expected_media = Some(ExpectedMedia::Epson(ExpectedEpsonMedia {
        media_width_code: expected.media_width_code,
        media_type: expected.media_type,
        raw_fields,
    }));
    Ok((blob, total_pages, expected_media, plan))
}

#[allow(clippy::too_many_arguments)]
async fn execute_agent_dispatch(
    state: &AppState,
    printer: &Printer,
    channel: ResolvedChannel,
    job: &Job,
    blob: Vec<u8>,
    total_pages: usize,
    expected_media: Option<ExpectedMedia>,
    transport_plan: TransportPlan,
    slot_guard: &mut Option<AgentSlotGuard>,
) -> Result<()> {
    let payload_sha256 = digest_hex(&blob);
    let payload_bytes = blob.len();
    let ticket = state
        .agents
        .issue_payload_ticket(&channel.agent_id, &job.id, blob)
        .map_err(|e| anyhow::Error::new(PrintFailure::pre_start(e.to_string(), false)))?;

    let dispatch = JobDispatch {
        job_id: job.id.clone(),
        device_key: channel.device_key.clone(),
        transport: channel.transport,
        adapter: printer.config.adapter.clone(),
        model: printer.config.model.clone(),
        payload_url: format!("/api/agent/jobs/{}/payload", job.id),
        payload_ticket: ticket.clone(),
        payload_sha256,
        payload_bytes,
        total_pages,
        expected_media,
        transport_plan,
    };

    let mut rx = match state.agents.dispatch_job(
        &channel,
        &printer.id,
        &job.id,
        MessageBody::JobDispatch(dispatch),
    ) {
        Ok(rx) => rx,
        Err(err) => {
            state.agents.revoke_payload_ticket(&ticket);
            return Err(anyhow::Error::new(PrintFailure::pre_start(
                err.to_string(),
                false,
            )));
        }
    };

    let mut writing_started = false;
    let mut confirmed_pages = 0usize;
    let wait_budget = Duration::from_secs(180 + 60 * (total_pages.min(20) as u64));
    let deadline = tokio::time::Instant::now() + wait_budget;

    loop {
        let Some(remaining) = deadline.checked_duration_since(tokio::time::Instant::now()) else {
            state.agents.unregister_job(&job.id);
            state.agents.revoke_payload_ticket(&ticket);
            if state.agents.is_online(&channel.agent_id)
                && let Some(guard) = slot_guard.take()
            {
                guard.detach_as_inflight(
                    job.id.clone(),
                    Some(printer.id.clone()),
                    channel.device_key.clone(),
                    channel.transport,
                    channel.adapter_id.clone(),
                );
            }
            return Err(anyhow::Error::new(PrintFailure::uncertain(
                "等待代理完成打印超时",
                confirmed_pages,
                total_pages,
            )));
        };

        match tokio::time::timeout(remaining, rx.recv()).await {
            Ok(Some(JobChannelEvent::Progress(prog))) => {
                if matches!(
                    prog.phase,
                    JobPhase::WritingStarted
                        | JobPhase::PageConfirmed
                        | JobPhase::GroupConfirmed
                        | JobPhase::WaitingHardware
                ) {
                    writing_started = true;
                }
                confirmed_pages = confirmed_pages.max(prog.confirmed_pages.min(total_pages));
                let detail = match prog.phase {
                    JobPhase::PayloadFetched => "代理已获取打印数据".to_owned(),
                    JobPhase::PreCheckPassed => "设备前检通过".to_owned(),
                    JobPhase::WritingStarted => format!("正在打印（0/{total_pages} 张）"),
                    JobPhase::PageConfirmed | JobPhase::GroupConfirmed => {
                        format!("正在打印（{confirmed_pages}/{total_pages} 张）")
                    }
                    JobPhase::WaitingHardware => {
                        format!("等待设备就绪（{confirmed_pages}/{total_pages} 张）")
                    }
                };
                let _ = agent_store::update_sending_progress(&state.store, &job.id, &detail);
            }
            Ok(Some(JobChannelEvent::Result(res))) => {
                state.agents.revoke_payload_ticket(&ticket);
                let preserve_model_hint = res.error_code != Some(ErrorCode::ModelMismatch);
                let observed = res.final_raw_status_b64.as_deref().and_then(|b64| {
                    decode_observed_update(printer, channel.transport, b64, preserve_model_hint)
                });
                match res.outcome {
                    JobOutcome::Completed => {
                        if res.confirmed_pages != total_pages {
                            return Err(anyhow::Error::new(
                                PrintFailure::uncertain(
                                    "确认张数与任务不符",
                                    res.confirmed_pages.min(total_pages),
                                    total_pages,
                                )
                                .with_observed(observed),
                            ));
                        }
                        if let Some(ref obs) = observed {
                            let _ = state.store.record_poll_observation(
                                printer,
                                &obs.status,
                                Some(obs.capabilities.clone()),
                                None,
                            );
                            state.polling.record_activity(
                                &printer.config.endpoint,
                                &observation_key(printer),
                                true,
                            );
                        }
                        return Ok(());
                    }
                    JobOutcome::PreStartFailed => {
                        if !writing_started && res.error_code == Some(ErrorCode::AgentBusy) {
                            return Err(anyhow::Error::new(AgentBusyError));
                        }
                        let msg = short_error_text(
                            res.error_code,
                            res.message.as_deref(),
                            wifi_host_status_for(state, &channel.agent_id, channel.transport),
                        );
                        if writing_started {
                            return Err(anyhow::Error::new(
                                PrintFailure::uncertain(msg, confirmed_pages, total_pages)
                                    .with_observed(observed),
                            ));
                        }
                        return Err(anyhow::Error::new(
                            PrintFailure::pre_start(msg, res.busy).with_observed(observed),
                        ));
                    }
                    JobOutcome::Uncertain => {
                        let msg = short_error_text(
                            res.error_code,
                            res.message.as_deref(),
                            wifi_host_status_for(state, &channel.agent_id, channel.transport),
                        );
                        let mut failure = PrintFailure::uncertain(
                            msg,
                            res.confirmed_pages.min(total_pages),
                            total_pages,
                        )
                        .with_observed(observed);
                        if let Some(tx_pages) = res.transmitted_pages {
                            failure = failure.with_transmitted(tx_pages);
                        }
                        return Err(anyhow::Error::new(failure));
                    }
                }
            }
            Ok(Some(JobChannelEvent::Disconnected)) | Ok(None) => {
                state.agents.unregister_job(&job.id);
                state.agents.revoke_payload_ticket(&ticket);
                // Irreversible boundary: never auto-resend after `job.dispatch` was transmitted,
                // and leave `transmitted_pages = None` because the disconnected agent may still
                // finish printing the local payload.
                return Err(anyhow::Error::new(PrintFailure::uncertain(
                    "代理连接中断",
                    confirmed_pages,
                    total_pages,
                )));
            }
            Err(_) => {
                state.agents.unregister_job(&job.id);
                state.agents.revoke_payload_ticket(&ticket);
                if state.agents.is_online(&channel.agent_id)
                    && let Some(guard) = slot_guard.take()
                {
                    guard.detach_as_inflight(
                        job.id.clone(),
                        Some(printer.id.clone()),
                        channel.device_key.clone(),
                        channel.transport,
                        channel.adapter_id.clone(),
                    );
                }
                return Err(anyhow::Error::new(PrintFailure::uncertain(
                    "等待代理完成打印超时",
                    confirmed_pages,
                    total_pages,
                )));
            }
        }
    }
}

#[cfg(test)]
mod precut_parity_tests {
    use super::*;
    use crate::model::PrinterInput;
    use crate::protocol::epson::options::{CutMode, Speed};
    use image::{DynamicImage, GrayImage, ImageFormat, Luma};
    use std::io::Cursor;

    fn solid_png(w: u32, h: u32) -> Vec<u8> {
        let img = GrayImage::from_pixel(w, h, Luma([0]));
        let mut out = Cursor::new(Vec::new());
        DynamicImage::ImageLuma8(img)
            .write_to(&mut out, ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    fn extract_groups(plan: &TransportPlan) -> &[EpsonGroupPlan] {
        match plan {
            TransportPlan::EpsonUsb(p) => &p.groups,
            TransportPlan::EpsonBtClassic(p) => &p.groups,
            TransportPlan::EpsonBle(p) => &p.groups,
            TransportPlan::EpsonWifiDirect(p) => &p.groups,
            other => panic!("unexpected plan: {other:?}"),
        }
    }

    #[test]
    fn epson_agent_transports_match_lan_bytes_with_pre_print_cut_off() {
        let mut raw78 = [0u8; 78];
        raw78[0] = 78;
        raw78[3] = 5;
        let status_z5 = epson::parse_status_20_78("LW-Z5000", &raw78).unwrap();
        let status_c610 = epson::parse_status_20_78("LW-C610", &raw78).unwrap();
        let mut raw22 = [0u8; 22];
        raw22[0] = 22;
        raw22[6] = 5;
        let status_c630 = epson::parse_status_22b("LW-C630", &raw22).unwrap();
        let mut raw20 = [0u8; 20];
        raw20[0] = 20;
        raw20[3] = 5;
        let status_1000p = epson::parse_status_20_78("LW-1000P", &raw20).unwrap();

        let cases = [
            ("LW-Z5000", TransportKind::Usb, status_z5.clone()),
            ("LW-Z5000", TransportKind::WifiDirect, status_z5),
            ("LW-C630", TransportKind::Ble, status_c630.clone()),
            ("LW-C630", TransportKind::Usb, status_c630),
            ("LW-C610", TransportKind::BtClassic, status_c610),
            ("LW-1000P", TransportKind::Usb, status_1000p),
        ];

        for (model, transport, status) in cases {
            let prof = epson::profile(model).unwrap();
            let h = epson::printable_height(prof, 24).unwrap();
            let p1 = solid_png(80, h);
            let p2 = solid_png(96, h);
            let pages: Vec<&[u8]> = vec![&p1, &p2, &p1];
            let opts = EpsonOptions {
                speed: Speed::High,
                cut_mode: CutMode::EveryN,
                cut_every_n: Some(2),
                pre_print_cut: false,
                ..Default::default()
            };
            let lan =
                epson::encode_pages_with_status(model, &pages, 24, 1, &opts, &status).unwrap();
            let printer = Printer {
                id: format!("agent-{model}"),
                config: PrinterInput {
                    name: model.into(),
                    manufacturer: "Epson".into(),
                    model: model.into(),
                    location: "test".into(),
                    adapter: models::ADAPTER_EPSON_LABELWORKS.into(),
                    endpoint: "agent://a1/usb/d1".into(),
                    web_url: None,
                    media_width_mm: Some(24),
                    enabled: true,
                },
                capabilities: serde_json::to_value(&status).unwrap(),
                status: "ready".into(),
                last_seen: Some(1),
                last_error: None,
                created_at: 1,
            };
            let (blob, total_pages, _, plan) =
                build_epson_dispatch(&printer, transport, &pages, 24, &opts).unwrap();
            assert_eq!(total_pages, usize::from(lan.total_pages));
            let groups = extract_groups(&plan);
            assert_eq!(groups.len(), lan.groups.len(), "{model} {transport:?}");
            for (ag, lg) in groups.iter().zip(&lan.groups) {
                assert_eq!(ag.expected_pages, lg.expected_pages);
                assert_eq!(&blob[ag.offset..ag.offset + ag.len], lg.data.as_slice());
            }
        }
    }
}
