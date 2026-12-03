//! Bluetooth Classic (SPP / RFCOMM) job execution helpers for Brother QL (`ql-g`), QL2
//! (`ql2-bson`), TD / RJ (`brother_tdrj`), and FBPL (`brother_fbpl`) extracted from [`super`].

use crate::{
    channel::{ByteChannel, ChannelError},
    identify::is_brother_bt_adapter,
    identify_bt::IdentifiedBtDevice,
    session::{
        DeviceManager, DeviceSlot,
        brother_common::{validate_brother_pages, validate_optional_range},
        brother_fbpl, brother_ql, brother_ql2, brother_tdrj,
        bt_ops::discovery::connect_brother_bt,
        job_pre_start_err,
    },
};
use lp_agent_proto::{
    AgentCatalog, BrotherFbplUsbPlan, BrotherQl2UsbPlan, BrotherQlUsbPlan, BrotherTdRjUsbPlan,
    ErrorCode, ExpectedMedia, IdentificationConfidence, JobDispatch, JobProgress, JobResult,
};
use tokio::sync::mpsc;

async fn open_brother_bt_channel(
    manager: &DeviceManager,
    dev: &IdentifiedBtDevice,
    dispatch: &JobDispatch,
) -> Result<Box<dyn ByteChannel>, Box<JobResult>> {
    connect_brother_bt(
        manager,
        dev,
        manager.config().bt_connect_timeout,
        dev.catalog_model.is_none(),
    )
    .await
    .map_err(|err| {
        Box::new(job_pre_start_err(
            dispatch,
            err == ChannelError::Busy,
            err.to_error_code(),
            err.to_string(),
            None,
        ))
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn execute_brother_ql_bt_job(
    manager: &DeviceManager,
    slot: &DeviceSlot,
    catalog: &AgentCatalog,
    dev: &IdentifiedBtDevice,
    dispatch: &JobDispatch,
    plan: &BrotherQlUsbPlan,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
) -> JobResult {
    if !is_brother_bt_adapter(&dev.adapter) || dev.adapter == "brother_fbpl" {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::ModelMismatch,
            "设备厂商与任务不符",
            None,
        );
    }
    let params = brother_ql::BrotherQlJobParams::from(plan);
    if let Err((code, msg)) =
        validate_brother_pages(params.pages, dispatch.total_pages, payload.len())
    {
        return job_pre_start_err(dispatch, false, code, msg, None);
    }
    if matches!(
        &dispatch.expected_media,
        Some(
            ExpectedMedia::Brother(_)
                | ExpectedMedia::Epson(_)
                | ExpectedMedia::BrotherQl2(_)
                | ExpectedMedia::BrotherTdRj(_)
                | ExpectedMedia::BrotherVc500w(_)
        )
    ) {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::InvalidRequest,
            "期望耗材格式不符",
            None,
        );
    }
    let mut channel = match open_brother_bt_channel(manager, dev, dispatch).await {
        Ok(ch) => ch,
        Err(res) => return *res,
    };
    let result = brother_ql::execute_brother_ql_job_on_channel(
        manager,
        channel.as_mut(),
        slot,
        catalog,
        dispatch,
        params,
        payload,
        progress_tx,
    )
    .await;
    let _ = channel.close().await;
    result
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn execute_brother_ql2_bt_job(
    manager: &DeviceManager,
    slot: &DeviceSlot,
    catalog: &AgentCatalog,
    dev: &IdentifiedBtDevice,
    dispatch: &JobDispatch,
    plan: &BrotherQl2UsbPlan,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
) -> JobResult {
    if !is_brother_bt_adapter(&dev.adapter) || dev.adapter == "brother_fbpl" {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::ModelMismatch,
            "设备厂商与任务不符",
            None,
        );
    }
    let params = brother_ql2::BrotherQl2JobParams::from(plan);
    if let Err((code, msg)) =
        validate_brother_pages(params.pages, dispatch.total_pages, payload.len())
    {
        return job_pre_start_err(dispatch, false, code, msg, None);
    }
    if matches!(
        &dispatch.expected_media,
        Some(
            ExpectedMedia::Brother(_)
                | ExpectedMedia::Epson(_)
                | ExpectedMedia::BrotherQl(_)
                | ExpectedMedia::BrotherTdRj(_)
                | ExpectedMedia::BrotherVc500w(_)
        )
    ) {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::InvalidRequest,
            "期望耗材格式不符",
            None,
        );
    }
    let mut channel = match open_brother_bt_channel(manager, dev, dispatch).await {
        Ok(ch) => ch,
        Err(res) => return *res,
    };
    let result = brother_ql2::execute_brother_ql2_job_on_channel(
        manager,
        channel.as_mut(),
        slot,
        catalog,
        dispatch,
        params,
        payload,
        progress_tx,
    )
    .await;
    let _ = channel.close().await;
    result
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn execute_brother_tdrj_bt_job(
    manager: &DeviceManager,
    slot: &DeviceSlot,
    catalog: &AgentCatalog,
    dev: &IdentifiedBtDevice,
    dispatch: &JobDispatch,
    plan: &BrotherTdRjUsbPlan,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
) -> JobResult {
    if !is_brother_bt_adapter(&dev.adapter) || dev.adapter == "brother_fbpl" {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::ModelMismatch,
            "设备厂商与任务不符",
            None,
        );
    }
    let params = brother_tdrj::BrotherTdRjJobParams::from(plan);
    if let Err((code, msg)) =
        validate_brother_pages(params.pages, dispatch.total_pages, payload.len())
    {
        return job_pre_start_err(dispatch, false, code, msg, None);
    }
    if let Err((code, msg)) = validate_optional_range(params.job_trailer, payload.len()) {
        return job_pre_start_err(dispatch, false, code, msg, None);
    }
    if matches!(
        &dispatch.expected_media,
        Some(
            ExpectedMedia::Brother(_)
                | ExpectedMedia::Epson(_)
                | ExpectedMedia::BrotherQl(_)
                | ExpectedMedia::BrotherQl2(_)
                | ExpectedMedia::BrotherVc500w(_)
        )
    ) {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::InvalidRequest,
            "期望耗材格式不符",
            None,
        );
    }
    let mut channel = match open_brother_bt_channel(manager, dev, dispatch).await {
        Ok(ch) => ch,
        Err(res) => return *res,
    };
    let result = brother_tdrj::execute_brother_tdrj_job_on_channel(
        manager,
        channel.as_mut(),
        slot,
        catalog,
        dispatch,
        params,
        payload,
        progress_tx,
    )
    .await;
    let _ = channel.close().await;
    result
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn execute_brother_fbpl_bt_job(
    manager: &DeviceManager,
    catalog: &AgentCatalog,
    dev: &IdentifiedBtDevice,
    dispatch: &JobDispatch,
    plan: &BrotherFbplUsbPlan,
    payload: &[u8],
    progress_tx: Option<&mpsc::UnboundedSender<JobProgress>>,
) -> JobResult {
    if !is_brother_bt_adapter(&dev.adapter) {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::ModelMismatch,
            "设备厂商与任务不符",
            None,
        );
    }
    if dispatch.total_pages == 0 {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::InvalidRequest,
            "打印张数无效",
            None,
        );
    }
    if payload.is_empty() {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::PayloadInvalid,
            "打印数据为空",
            None,
        );
    }
    if let Err((code, msg)) = validate_optional_range(plan.data, payload.len()) {
        return job_pre_start_err(dispatch, false, code, msg, None);
    }
    if dispatch.expected_media.is_some() {
        return job_pre_start_err(
            dispatch,
            false,
            ErrorCode::InvalidRequest,
            "期望耗材格式不符",
            None,
        );
    }
    let model_confirmed = if dev.confidence == IdentificationConfidence::Confirmed
        && let Some(model) = &dev.catalog_model
    {
        if model.adapter != "brother_fbpl" || !model.model.eq_ignore_ascii_case(&dispatch.model) {
            return job_pre_start_err(
                dispatch,
                false,
                ErrorCode::ModelMismatch,
                "设备型号与所选机型不符",
                None,
            );
        }
        true
    } else {
        false
    };
    let mut channel = match open_brother_bt_channel(manager, dev, dispatch).await {
        Ok(ch) => ch,
        Err(res) => return *res,
    };
    let params = brother_fbpl::BrotherFbplJobParams::from(plan);
    let result = brother_fbpl::execute_brother_fbpl_job_on_channel(
        manager,
        channel.as_mut(),
        catalog,
        dispatch,
        params,
        model_confirmed,
        payload,
        progress_tx,
    )
    .await;
    let _ = channel.close().await;
    result
}
