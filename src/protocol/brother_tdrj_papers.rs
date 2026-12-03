//! Built-in standard paper tables for all 54 Brother TD / RJ models.
//!
//! Entries are sourced from official Brother paper definitions and Raster Command References;
//! every entry satisfies `pin_offset_left + printable_pins + pin_offset_right == head_pins`.
//! Virtual placeholder entries outside the physical print-head pin range are excluded.
use super::{
    media::MediaSensorMode,
    models::{PaperTableId, TdRjModel},
};
use serde::Serialize;

#[path = "brother_tdrj_papers_rj.rs"]
mod rj;
#[path = "brother_tdrj_papers_td2.rs"]
mod td2;
#[path = "brother_tdrj_papers_td4_203.rs"]
mod td4_203;
#[path = "brother_tdrj_papers_td4_300.rs"]
mod td4_300;

/// One standard Brother RD or linerless paper definition for a TD / RJ print head.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct StandardPaper {
    /// Official media identifier (matches `media_id` bytes 21..=22 in 127B blocks).
    pub paper_id: u16,
    pub name_mm: &'static str,
    pub name_inch: &'static str,
    pub sensor_mode: MediaSensorMode,
    /// Status-block media type code (`0x4A` continuous/linerless, `0x4B` die-cut).
    pub status_media_type: u8,
    /// Physical label width in tenths of a millimetre.
    pub width_01mm: u16,
    /// Physical label length in tenths of a millimetre (`0` for continuous).
    pub length_01mm: u16,
    pub paper_width_dots: u16,
    pub paper_length_dots: u16,
    /// Printable width across the head in pins (must match PNG height).
    pub printable_pins: u16,
    /// Printable length in raster lines (`0` for continuous).
    pub printable_length_dots: u16,
    pub pin_offset_left: u16,
    pub pin_offset_right: u16,
    pub top_margin_dots: u16,
    pub bottom_margin_dots: u16,
    /// Label pitch in dots for die-cut labels (`None` for continuous).
    pub label_pitch_dots: Option<u16>,
    /// Backing roll width in millimetres (byte 5 of 127B block).
    pub roll_width_mm: u8,
    /// Confirmed thermal energy rank (`None` for `td-g-2000` 300 dpi where unconfirmed).
    pub energy_rank: Option<u8>,
    /// Legacy `td-g-4000` head division parameter (byte 12 of 127B block; `0` on other families).
    pub head_divide: u8,
    /// Legacy `td-g-4000` mark-no-check threshold (bytes 113..=114 LE; `0` on other families).
    pub mark_no_check_value: u16,
}

#[allow(clippy::too_many_arguments)]
pub(super) const fn sp(
    paper_id: u16,
    name_mm: &'static str,
    name_inch: &'static str,
    status_media_type: u8,
    size_01mm: (u16, u16),
    paper_dots: (u16, u16),
    printable_dots: (u16, u16),
    pin_lr: (u16, u16),
    margin_y: u16,
    label_pitch_dots: Option<u16>,
    roll_width_mm: u8,
    energy_rank: Option<u8>,
) -> StandardPaper {
    sp_ext(
        paper_id,
        name_mm,
        name_inch,
        status_media_type,
        size_01mm,
        paper_dots,
        printable_dots,
        pin_lr,
        margin_y,
        label_pitch_dots,
        roll_width_mm,
        energy_rank,
        0,
        0,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) const fn sp_ext(
    paper_id: u16,
    name_mm: &'static str,
    name_inch: &'static str,
    status_media_type: u8,
    size_01mm: (u16, u16),
    paper_dots: (u16, u16),
    printable_dots: (u16, u16),
    pin_lr: (u16, u16),
    margin_y: u16,
    label_pitch_dots: Option<u16>,
    roll_width_mm: u8,
    energy_rank: Option<u8>,
    head_divide: u8,
    mark_no_check_value: u16,
) -> StandardPaper {
    let sensor_mode = if status_media_type == 0x4A {
        MediaSensorMode::Continuous
    } else {
        MediaSensorMode::DieCut
    };
    StandardPaper {
        paper_id,
        name_mm,
        name_inch,
        sensor_mode,
        status_media_type,
        width_01mm: size_01mm.0,
        length_01mm: size_01mm.1,
        paper_width_dots: paper_dots.0,
        paper_length_dots: paper_dots.1,
        printable_pins: printable_dots.0,
        printable_length_dots: printable_dots.1,
        pin_offset_left: pin_lr.0,
        pin_offset_right: pin_lr.1,
        top_margin_dots: margin_y,
        bottom_margin_dots: margin_y,
        label_pitch_dots,
        roll_width_mm,
        energy_rank,
        head_divide,
        mark_no_check_value,
    }
}

/// Returns the built-in standard paper table for `table`.
pub fn papers_for_table(table: PaperTableId) -> &'static [StandardPaper] {
    match table {
        PaperTableId::Td2000_203 => td2::TD2000_203,
        PaperTableId::Td2000_300 => td2::TD2000_300,
        PaperTableId::Td4000_300 => td4_300::TD4000_300,
        PaperTableId::Td23xx203 => td2::TD23XX_203,
        PaperTableId::Td23xx300 => td2::TD23XX_300,
        PaperTableId::Td23xxLinerless203 => td2::TD23XX_LINERLESS_203,
        PaperTableId::Td23xxLinerless300 => td2::TD23XX_LINERLESS_300,
        PaperTableId::Td4xxxGen1_203 => td4_203::TD4XXX_GEN1_203,
        PaperTableId::Td4xxxGen2_203 => td4_203::TD4XXX_GEN2_203,
        PaperTableId::Td4425Dnf203 => td4_203::TD4425DNF_203,
        PaperTableId::Td4xxxGen1_300 => td4_300::TD4XXX_GEN1_300,
        PaperTableId::Td4xxxGen2_300 => td4_300::TD4XXX_GEN2_300,
        PaperTableId::Td4555Dnwbf300 => td4_300::TD4555DNWBF_300,
        PaperTableId::Rj20xxReceipt => rj::RJ20XX_RECEIPT,
        PaperTableId::Rj21xxLabel => rj::RJ21XX_LABEL,
        PaperTableId::Rj3050 => rj::RJ3050,
        PaperTableId::Rj3150 => rj::RJ3150,
        PaperTableId::Rj32xx => rj::RJ32XX,
        PaperTableId::Rj40xx => rj::RJ40XX,
        PaperTableId::Rj42xxGen1 => rj::RJ42XX_GEN1,
        PaperTableId::Rj42xxGen2 => rj::RJ42XX_GEN2,
    }
}

/// Returns all built-in standard papers supported by `model`.
pub fn papers_for_model(model: &TdRjModel) -> &'static [StandardPaper] {
    papers_for_table(model.paper_table)
}

/// Looks up one built-in standard paper of `model` by official `paper_id`.
pub fn find_paper(model: &TdRjModel, paper_id: u16) -> Option<&'static StandardPaper> {
    papers_for_model(model)
        .iter()
        .find(|paper| paper.paper_id == paper_id)
}
