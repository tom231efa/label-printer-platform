//! Pure page-progress tracker for multi-page Brother QL (`ql-g`) print jobs.
//!
//! Tracks both bidirectional automatic notification sequences (`PhaseChange(Printing)` ->
//! `PrintingCompleted` -> `PhaseChange(WaitingToReceive)`) and SNMP polled cycles (activity ->
//! error-free idle), answering "which page is currently printing".
use super::status::{
    QlNotification, QlPhase, QlStatus, QlStatusType, check_mid_print, check_mid_print_polled,
    evaluate,
};
use crate::protocol::device_state::DeviceState;
use serde::{Deserialize, Serialize};

/// Outcome of feeding one decoded status frame into [`QlPageProgress`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QlPageEvent {
    InProgress,
    CoolingStarted,
    CoolingFinished,
    PageCompleted,
    Fault(DeviceState),
}

/// Pure page-progress tracker for multi-page QL print jobs (answers "which page is printing").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QlPageProgress {
    pub total_pages: usize,
    pub completed_pages: usize,
    /// 1-based page number currently being printed, or `None` when idle or finished.
    pub current_page: Option<usize>,
    /// Whether `PhaseChange(Printing)` (or polled active state) was observed for the current page.
    pub phase_printing_seen: bool,
    /// Whether `PrintingCompleted` (`0x01`) was observed for the current page.
    pub completed_frame_seen: bool,
    /// Whether the print head is currently cooling (`0x03` received without `0x04`).
    pub cooling: bool,
}

impl QlPageProgress {
    pub const fn new(total_pages: usize) -> Self {
        Self {
            total_pages,
            completed_pages: 0,
            current_page: None,
            phase_printing_seen: false,
            completed_frame_seen: false,
            cooling: false,
        }
    }

    /// Marks the start of sending and monitoring 1-based page `page`.
    pub fn begin_page(&mut self, page: usize) {
        self.current_page = Some(page);
        self.phase_printing_seen = false;
        self.completed_frame_seen = false;
    }

    /// Processes one automatic status notification frame received during a bidirectional print job.
    ///
    /// A page is considered complete only after receiving `PrintingCompleted` (`0x01`) followed by
    /// `PhaseChange(WaitingToReceive)` (`0x06`, phase `0x00/0x0000`), matching the official QL
    /// flow charts (§5.1 / §5.6).
    pub fn observe_notification(&mut self, status: &QlStatus) -> QlPageEvent {
        if check_mid_print(status).is_err() {
            return QlPageEvent::Fault(evaluate(status));
        }
        match QlStatusType::from_byte(status.status_type) {
            QlStatusType::PhaseChange => {
                match QlPhase::from_bytes(status.phase_type, status.phase_number) {
                    QlPhase::Printing => {
                        self.phase_printing_seen = true;
                        QlPageEvent::InProgress
                    }
                    QlPhase::WaitingToReceive => {
                        if self.completed_frame_seen {
                            self.completed_pages = self.completed_pages.saturating_add(1);
                            self.current_page = None;
                            self.phase_printing_seen = false;
                            self.completed_frame_seen = false;
                            QlPageEvent::PageCompleted
                        } else {
                            QlPageEvent::InProgress
                        }
                    }
                    QlPhase::Unknown(_, _) => QlPageEvent::Fault(evaluate(status)),
                }
            }
            QlStatusType::PrintingCompleted => {
                self.completed_frame_seen = true;
                QlPageEvent::InProgress
            }
            QlStatusType::Notification => {
                match QlNotification::from_byte(status.notification_number) {
                    QlNotification::CoolingStarted => {
                        self.cooling = true;
                        QlPageEvent::CoolingStarted
                    }
                    QlNotification::CoolingFinished => {
                        self.cooling = false;
                        QlPageEvent::CoolingFinished
                    }
                    QlNotification::None => QlPageEvent::InProgress,
                    QlNotification::Unknown(_) => QlPageEvent::Fault(evaluate(status)),
                }
            }
            QlStatusType::ReplyToRequest => QlPageEvent::InProgress,
            QlStatusType::ErrorOccurred | QlStatusType::TurnedOff | QlStatusType::Unknown(_) => {
                QlPageEvent::Fault(evaluate(status))
            }
        }
    }

    /// Processes one SNMP polled status block during a one-way network print job.
    ///
    /// Requires observing active printing/cooling/in-use state followed by an error-free idle
    /// state before confirming page completion.
    pub fn observe_polled(&mut self, status: &QlStatus) -> QlPageEvent {
        if check_mid_print_polled(status).is_err() {
            return QlPageEvent::Fault(evaluate(status));
        }
        let notif = QlNotification::from_byte(status.notification_number);
        let cooling = matches!(notif, QlNotification::CoolingStarted);
        if cooling {
            self.cooling = true;
        } else if matches!(notif, QlNotification::CoolingFinished) {
            self.cooling = false;
        }
        let in_use = status.error_1 & 0x10 != 0;
        let buffer_full = status.error_2 & 0x02 != 0;
        let active =
            status.phase_type != 0 || status.phase_number != 0 || cooling || in_use || buffer_full;
        if active {
            self.phase_printing_seen = true;
            if cooling {
                QlPageEvent::CoolingStarted
            } else {
                QlPageEvent::InProgress
            }
        } else if self.phase_printing_seen {
            self.completed_pages = self.completed_pages.saturating_add(1);
            self.current_page = None;
            self.phase_printing_seen = false;
            self.completed_frame_seen = false;
            self.cooling = false;
            QlPageEvent::PageCompleted
        } else if matches!(notif, QlNotification::CoolingFinished) {
            QlPageEvent::CoolingFinished
        } else {
            QlPageEvent::InProgress
        }
    }
}
