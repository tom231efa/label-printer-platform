//! Transport-independent Epson LabelWorks job validation and group completion tracking shared
//! between USB and Bluetooth Classic sessions.

use lp_agent_proto::{
    EpsonCompletionMode, EpsonGroupPlan, EpsonRawStatus, ErrorCode, ExpectedMedia,
};

/// Group completion tracker matching platform `epson.rs::Completion` plus `StatusMotionOnly`
/// for models that do not report `PP` (USB 8B/12B and BT Classic Gen1 `Q` 64B ASCII).
pub(crate) struct EpsonGroupCompletion {
    mode: EpsonCompletionMode,
    expected_pages: u16,
    pub(crate) saw_motion: bool,
    origin: u16,
    last_pages: u16,
}

impl EpsonGroupCompletion {
    pub(crate) fn new(mode: EpsonCompletionMode, expected_pages: u16, baseline_pp: u16) -> Self {
        Self {
            mode,
            expected_pages,
            saw_motion: false,
            origin: baseline_pp,
            last_pages: baseline_pp,
        }
    }

    pub(crate) fn confirmed_pages(&self) -> usize {
        match self.mode {
            EpsonCompletionMode::PageCounter => {
                if self.saw_motion {
                    usize::from(self.last_pages.saturating_sub(self.origin))
                } else {
                    0
                }
            }
            EpsonCompletionMode::StatusMotionOnly => 0,
        }
    }

    pub(crate) fn observe(&mut self, status: &EpsonRawStatus) -> Result<bool, (ErrorCode, String)> {
        if status.has_error() {
            return Err((ErrorCode::DeviceErrorState, "打印期间设备异常".into()));
        }
        match self.mode {
            EpsonCompletionMode::PageCounter => {
                let pp = status
                    .completed_pages
                    .ok_or_else(|| (ErrorCode::DeviceIoError, "状态缺少张计数".into()))?;
                if pp < self.origin {
                    if self.last_pages != self.origin {
                        return Err((ErrorCode::DeviceIoError, "打印计数异常".into()));
                    }
                    self.origin = 0;
                    self.last_pages = 0;
                }
                let printed = pp - self.origin;
                if printed > self.expected_pages {
                    return Err((ErrorCode::DeviceIoError, "打印计数超出预期".into()));
                }
                if status.is_moving() {
                    self.saw_motion = true;
                }
                if self.saw_motion {
                    if pp < self.last_pages {
                        return Err((ErrorCode::DeviceIoError, "打印计数异常".into()));
                    }
                    self.last_pages = pp;
                }
                Ok(self.saw_motion && status.is_idle() && printed == self.expected_pages)
            }
            EpsonCompletionMode::StatusMotionOnly => {
                if status.is_moving() {
                    self.saw_motion = true;
                }
                Ok(self.saw_motion && status.is_idle())
            }
        }
    }
}

/// Validates Epson group byte ranges and page counts before opening the device.
pub(crate) fn validate_epson_groups(
    groups: &[EpsonGroupPlan],
    total_pages: usize,
    payload_len: usize,
) -> Result<(), (ErrorCode, &'static str)> {
    if groups.is_empty() {
        return Err((ErrorCode::InvalidRequest, "打印组为空"));
    }
    let planned_pages: usize = groups.iter().map(|g| usize::from(g.expected_pages)).sum();
    if planned_pages != total_pages {
        return Err((ErrorCode::InvalidRequest, "打印组张数与总张数不符"));
    }
    for g in groups {
        if g.len == 0
            || g.expected_pages == 0
            || g.offset
                .checked_add(g.len)
                .is_none_or(|end| end > payload_len)
        {
            return Err((ErrorCode::PayloadInvalid, "打印组数据范围无效"));
        }
    }
    Ok(())
}

/// Validates pre-start hardware readiness and frozen expected media before sending print data.
pub(crate) fn validate_epson_pre_start(
    status: &EpsonRawStatus,
    expected: Option<&ExpectedMedia>,
) -> Result<(), (ErrorCode, bool, &'static str)> {
    if status.has_error() {
        return Err((ErrorCode::DeviceErrorState, false, "设备处于异常状态"));
    }
    if status.is_busy() {
        return Err((ErrorCode::DeviceBusyExternal, true, "设备忙碌"));
    }
    if status.media_width_code == 0 {
        return Err((ErrorCode::DeviceErrorState, false, "未装标签带"));
    }
    if let Some(ExpectedMedia::Epson(exp)) = expected
        && !status.matches_expected_media(exp)
    {
        return Err((ErrorCode::MediaChanged, false, "装载耗材已变化"));
    }
    Ok(())
}

pub(crate) fn same_epson_media(a: &EpsonRawStatus, b: &EpsonRawStatus) -> bool {
    a.media_width_code == b.media_width_code && a.media_type == b.media_type
}
