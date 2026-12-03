//! Pure page-progress tracker for multi-page Brother QL2 (`ql2-bson`) print jobs.
//!
//! Tracks both bidirectional automatic notification sequences (`PhaseChange(Printing)` ->
//! `[Cooling / Peeling / Cutting]*` -> `PrintingCompleted` -> `PhaseChange(WaitingToReceive)`)
//! and SNMP polled cycles (activity -> error-free idle).
use super::status::{
    Ql2Notification, Ql2Phase, Ql2Status, Ql2StatusType, check_mid_print, check_mid_print_polled,
    evaluate,
};
use crate::protocol::device_state::DeviceState;
use serde::{Deserialize, Serialize};

/// Outcome of feeding one decoded QL2 status frame into [`Ql2PageProgress`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ql2PageEvent {
    InProgress,
    CoolingStarted,
    CoolingFinished,
    WaitingForUserAction,
    PageCompleted,
    Fault(DeviceState),
}

/// Pure page-progress tracker for multi-page QL2 print jobs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ql2PageProgress {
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

impl Ql2PageProgress {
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

    /// Processes one automatic status notification frame received over a bidirectional channel.
    ///
    /// A page is confirmed complete only after `PrintingCompleted` (`0x01`) followed by
    /// `PhaseChange(WaitingToReceive)` (`0x06`, phase `0x00/0x0000`).
    pub fn observe_notification(&mut self, status: &Ql2Status) -> Ql2PageEvent {
        if check_mid_print(status).is_err() {
            return Ql2PageEvent::Fault(evaluate(status));
        }
        match Ql2StatusType::from_byte(status.status_type) {
            Ql2StatusType::PhaseChange => {
                match Ql2Phase::from_bytes(status.phase_type, status.phase_number) {
                    Ql2Phase::Printing => {
                        self.phase_printing_seen = true;
                        Ql2PageEvent::InProgress
                    }
                    Ql2Phase::WaitingToReceive => {
                        if self.completed_frame_seen {
                            self.completed_pages = self.completed_pages.saturating_add(1);
                            self.current_page = None;
                            self.phase_printing_seen = false;
                            self.completed_frame_seen = false;
                            Ql2PageEvent::PageCompleted
                        } else {
                            Ql2PageEvent::InProgress
                        }
                    }
                    Ql2Phase::Unknown(_, _) => Ql2PageEvent::Fault(evaluate(status)),
                }
            }
            Ql2StatusType::PrintingCompleted => {
                self.completed_frame_seen = true;
                Ql2PageEvent::InProgress
            }
            Ql2StatusType::Notification => {
                match Ql2Notification::from_byte(status.notification_number) {
                    Ql2Notification::CoolingStarted => {
                        self.cooling = true;
                        Ql2PageEvent::CoolingStarted
                    }
                    Ql2Notification::CoolingFinished => {
                        self.cooling = false;
                        Ql2PageEvent::CoolingFinished
                    }
                    Ql2Notification::WaitingForPeeling
                    | Ql2Notification::WaitingForCutting
                    | Ql2Notification::PrinterPaused => Ql2PageEvent::WaitingForUserAction,
                    Ql2Notification::None
                    | Ql2Notification::CoverClosed
                    | Ql2Notification::PeelingFinished
                    | Ql2Notification::CuttingFinished => Ql2PageEvent::InProgress,
                    Ql2Notification::CoverOpened | Ql2Notification::Unknown(_) => {
                        Ql2PageEvent::Fault(evaluate(status))
                    }
                }
            }
            Ql2StatusType::ReplyToRequest => Ql2PageEvent::InProgress,
            Ql2StatusType::ErrorOccurred
            | Ql2StatusType::OffLine
            | Ql2StatusType::TurnedOff
            | Ql2StatusType::Unknown(_) => Ql2PageEvent::Fault(evaluate(status)),
        }
    }

    /// Processes one SNMP polled status block during a one-way network print job.
    ///
    /// Requires observing active printing/cooling/in-use/paused state followed by an error-free
    /// idle state before confirming page completion.
    pub fn observe_polled(&mut self, status: &Ql2Status) -> Ql2PageEvent {
        if check_mid_print_polled(status).is_err() {
            return Ql2PageEvent::Fault(evaluate(status));
        }
        let notif = Ql2Notification::from_byte(status.notification_number);
        let cooling = matches!(notif, Ql2Notification::CoolingStarted);
        let waiting_action = matches!(
            notif,
            Ql2Notification::WaitingForPeeling
                | Ql2Notification::WaitingForCutting
                | Ql2Notification::PrinterPaused
        );
        if cooling {
            self.cooling = true;
        } else if matches!(notif, Ql2Notification::CoolingFinished) {
            self.cooling = false;
        }
        let in_use = status.error_1 & 0x10 != 0;
        let buffer_full = status.error_2 & 0x02 != 0;
        let active = status.phase_type != 0
            || status.phase_number != 0
            || cooling
            || waiting_action
            || in_use
            || buffer_full;
        if active {
            self.phase_printing_seen = true;
            if cooling {
                Ql2PageEvent::CoolingStarted
            } else if waiting_action {
                Ql2PageEvent::WaitingForUserAction
            } else {
                Ql2PageEvent::InProgress
            }
        } else if self.phase_printing_seen {
            self.completed_pages = self.completed_pages.saturating_add(1);
            self.current_page = None;
            self.phase_printing_seen = false;
            self.completed_frame_seen = false;
            self.cooling = false;
            Ql2PageEvent::PageCompleted
        } else if matches!(notif, Ql2Notification::CoolingFinished) {
            Ql2PageEvent::CoolingFinished
        } else {
            Ql2PageEvent::InProgress
        }
    }
}
