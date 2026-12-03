//! Shared structured device state and print failure classification across native protocols.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusSeverity {
    Ok,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusIssue {
    pub code: String,
    pub label: String,
    pub severity: StatusSeverity,
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
}

impl StatusIssue {
    pub fn with_category(
        code: impl Into<String>,
        label: impl Into<String>,
        severity: StatusSeverity,
        action: impl Into<String>,
        category: &'static str,
    ) -> Self {
        Self {
            code: code.into(),
            label: label.into(),
            severity,
            action: action.into(),
            category: Some(category.to_owned()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceState {
    /// Coarse platform status used by queue/claim/API: "ready" | "busy" | "stopped" | "unknown".
    pub category: String,
    /// Concise Simplified Chinese status label (<= 20 chars) shown on status badges.
    pub label: String,
    pub severity: StatusSeverity,
    /// True whenever a new print job must not be dispatched right now.
    pub blocking: bool,
    /// True when the device is temporarily busy (cooling, feeding, printing, buffer full) and
    /// queued jobs should wait rather than fail.
    pub recoverable_busy: bool,
    /// Actionable issues for the `!` popover and tooltips. Empty when clean and ready.
    pub issues: Vec<StatusIssue>,
}

impl DeviceState {
    pub fn ready() -> Self {
        Self {
            category: "ready".into(),
            label: "就绪".into(),
            severity: StatusSeverity::Ok,
            blocking: false,
            recoverable_busy: false,
            issues: Vec::new(),
        }
    }

    pub fn short_error(&self) -> String {
        if let Some(issue) = self.issues.first() {
            issue.label.clone()
        } else {
            self.label.clone()
        }
    }
}

/// Optional fresh device status captured during a print attempt so the worker can refresh the
/// cached printer record when pre-write or mid-print checks see an explicit device fault.
#[derive(Debug, Clone)]
pub struct ObservedUpdate {
    pub status: String,
    pub capabilities: Value,
}

/// Typed failure separating confirmed pre-start rejections (safe to fail or wait without manual
/// review) from mid-print uncertainty (must enter `needs_review` and never auto-retry).
#[derive(Debug)]
pub enum PrintFailure {
    /// Confirmed that zero print bytes were written and command mode was not mutated.
    PreStart {
        message: String,
        busy: bool,
        observed: Option<ObservedUpdate>,
    },
    /// Mode switch or print data write already began; physical outcome is uncertain.
    Uncertain {
        message: String,
        confirmed_pages: usize,
        total_pages: usize,
        /// Exact upper bound on output pages whose bytes were written to the device before
        /// failure, when the protocol proves that later pages were never sent. `None` means the
        /// protocol cannot prove which pages were left unsent (return nothing automatically).
        transmitted_pages: Option<usize>,
        observed: Option<ObservedUpdate>,
    },
}

impl PrintFailure {
    pub fn pre_start(message: impl Into<String>, busy: bool) -> Self {
        Self::PreStart {
            message: message.into(),
            busy,
            observed: None,
        }
    }

    pub fn uncertain(
        message: impl Into<String>,
        confirmed_pages: usize,
        total_pages: usize,
    ) -> Self {
        Self::Uncertain {
            message: message.into(),
            confirmed_pages,
            total_pages,
            transmitted_pages: None,
            observed: None,
        }
    }

    pub fn with_transmitted(mut self, transmitted: usize) -> Self {
        if let Self::Uncertain {
            transmitted_pages,
            total_pages,
            ..
        } = &mut self
        {
            *transmitted_pages = Some(transmitted.min(*total_pages));
        }
        self
    }

    pub fn with_observed(mut self, observed: Option<ObservedUpdate>) -> Self {
        match &mut self {
            Self::PreStart { observed: slot, .. } | Self::Uncertain { observed: slot, .. } => {
                *slot = observed;
            }
        }
        self
    }

    pub fn find(error: &anyhow::Error) -> Option<&Self> {
        error.chain().find_map(|cause| cause.downcast_ref::<Self>())
    }
}

impl fmt::Display for PrintFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PreStart { message, .. } => f.write_str(message),
            Self::Uncertain {
                message,
                confirmed_pages,
                total_pages,
                ..
            } => {
                if *total_pages > 0 {
                    write!(
                        f,
                        "打印中断（{message}），已完 {confirmed_pages}/{total_pages} 张"
                    )
                } else {
                    write!(f, "打印中断（{message}），请现场核对")
                }
            }
        }
    }
}

impl std::error::Error for PrintFailure {}
