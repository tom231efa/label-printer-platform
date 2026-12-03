//! Standalone Brother TD / RJ thermal raster protocol module covering 54 models and 3 confirmed
//! regional aliases across three protocol families:
//!
//! - `td-g-2000` (8 models + `TD-2020A`): `TD-2020 / 2030A / 2120N / 2125N / 2125NWB / 2130N /
//!   2135N / 2135NWB`
//! - `td-g-modern` (30 models + `TD-4420DNFC`, `TD-4550DNWBFC`): 16 `TD-23xxD` models and 14
//!   `TD-4xxxD` models
//! - `rj-g` (16 models): `RJ-2xxx / RJ-3150(Ai) / RJ-32xx / RJ-42xx`
//!
//! ## Transport Differences (USB / Bluetooth Classic / BLE / Network)
//!
//! This module implements the networked TCP 9100 + SNMP (`1.3.6.1.4.1.2435.3.3.9.1.6.1.0`) link
//! in [`link`]. Non-network transports are intentionally left to a future local agent, which
//! reuses the pure encoders and status decoder here with the following official transport rules:
//!
//! - **Wired LAN / Wi-Fi (implemented in [`link`])**: raw TCP 9100 carries print data one-way on
//!   standard network interfaces while SNMP UDP 161 returns the 32-byte status block in any
//!   command mode. Bidirectional TCP peers fall back to pre-print `ESC i S` plus printer-pushed
//!   32-byte notifications; `ESC i S` is never sent while a page is printing.
//! - **USB (local agent)**: USB Printer class (`0x07`) bulk OUT/IN using `VID = 0x04F9` (explicit
//!   PID on `td-g-2000`; IEEE-1284 `MDL:` + 32-byte status series/model code on `td-g-modern` and
//!   `rj-g`). Send `ESC i S` once before print data, then stream pages and read 32-byte
//!   notifications (`0x06` Printing -> `0x01` Completed -> `0x06` Waiting). On `td-g-modern` and
//!   `RJ-32xx`, explicitly emit `ESC i ! 00`; on `RJ-32xx/42xx`, keep `ESC i z` `n1 & 0x80 == 0`;
//!   finish with `ESC i a FF` on `td-g-modern` and `rj-g`. Note that `td-g-2000` prints
//!   concurrently over USB when uncompressed (`M 00`), whereas `td-g-modern` uses buffered
//!   printing only.
//! - **Bluetooth Classic (local agent)**: RFCOMM SPP (`00001101-0000-1000-8000-00805F9B34FB`)
//!   carrying the identical bidirectional raster stream; TIFF PackBits (`M 02`) is strongly
//!   recommended for throughput.
//! - **Bluetooth Low Energy / BLE Group A (local agent)**: supported on 22 models (`TD-2125NWB`,
//!   `TD-2135NWB`, `TD-2350*`, `TD-4455DNWB`, `TD-4550DNWB(FC)`, `TD-4555DNWB(F)`, `RJ-32xx`,
//!   `RJ-42xx`) via service `a76eb9e0-f3ac-4990-84cf-3a94d2426b2b`, Write characteristic
//!   `a76eb9e2-f3ac-4990-84cf-3a94d2426b2b`, and Notify/Read characteristic
//!   `a76eb9e1-f3ac-4990-84cf-3a94d2426b2b`, carrying the same raster commands and 32-byte status
//!   notifications segmented to negotiated ATT MTU.
use anyhow::Result;

#[path = "brother_tdrj_codec_rj.rs"]
pub mod codec_rj;
#[path = "brother_tdrj_codec_td2000.rs"]
pub mod codec_td2000;
#[path = "brother_tdrj_codec_td4000.rs"]
pub mod codec_td4000;
#[path = "brother_tdrj_codec_tdmodern.rs"]
pub mod codec_tdmodern;
#[path = "brother_tdrj_link.rs"]
pub mod link;
#[path = "brother_tdrj_media.rs"]
pub mod media;
#[path = "brother_tdrj_models.rs"]
pub mod models;
#[path = "brother_tdrj_papers.rs"]
pub mod papers;
#[path = "brother_tdrj_raster.rs"]
pub mod raster;
#[path = "brother_tdrj_status.rs"]
pub mod status;

pub use link::{LinkTimeouts, STATUS_OBJECT, print_encoded_job_at, print_job, probe, probe_at};
pub use media::{
    FIXED_SENSOR_ID, MEDIA_BLOCK_LEN, MEDIA_COMMAND_LEN, MEDIA_COMMAND_PREFIX, MediaBlockParams,
    MediaInfoBlock, MediaInfoInput, MediaSensorMode, build_media_block,
    build_media_block_from_standard_paper, default_energy_rank, encode_media_block,
    encode_media_command, parse_media_block, parse_media_command, round_decimal_div,
};
pub use models::{
    ALIASES, AutoStatusModeSupport, BLE_GROUP_A, BLE_GROUP_A_FROM_PRINTER_UUID,
    BLE_GROUP_A_SERVICE_UUID, BLE_GROUP_A_TO_PRINTER_UUID, BROTHER_USB_VID, BT_CLASSIC_SPP,
    BT_CLASSIC_SPP_UUID, BatteryFormat, BrotherBleIdentifier, BrotherBtClassicIdentifier,
    BrotherUsbIdentifier, CancelCommand, NETWORK_PRINT_PORT, OptionalConnections, PaperTableId,
    RJ_MODELS, TD_MODERN_MODELS, TD2000_MODELS, TD4000_MODELS, TdModernSubseries, TdRjAlias,
    TdRjCapabilities, TdRjFamily, TdRjIdentifiers, TdRjLimits, TdRjModel, all_aliases, all_models,
    find_alias, find_by_status_code, find_model,
};
pub use papers::{StandardPaper, find_paper, papers_for_model, papers_for_table};
pub(crate) use raster::cut_plan;
pub use raster::{
    AutoStatusMode, CompressionMode, EncodedJob, MAX_ENCODED_BYTES, MAX_JOB_PAGES,
    MAX_SOURCE_BYTES, PlannedJob, ResolvedMedia, TdRjPrintOptions, compress_packbits,
    resolve_media,
};
pub use status::{
    BatteryLevel, BatteryStatus, ErrorDescription, MediaKind, STATUS_FRAME_LEN, TdRjStatus,
    check_mid_print, check_ready, decode_battery, describe_errors, evaluate, notification_name,
    parse_status, phase_name, status_type_name,
};

/// Unified planning entry point dispatching to the target model's protocol family encoder.
pub fn plan_job(
    model: &TdRjModel,
    pages: &[(u32, u32, usize)],
    order: &[usize],
    options: &TdRjPrintOptions,
) -> Result<PlannedJob> {
    match model.family {
        TdRjFamily::TdG2000 => codec_td2000::plan_job(model, pages, order, options),
        TdRjFamily::TdG4000 => codec_td4000::plan_job(model, pages, order, options),
        TdRjFamily::TdGModern => codec_tdmodern::plan_job(model, pages, order, options),
        TdRjFamily::RjG => codec_rj::plan_job(model, pages, order, options),
    }
}

/// Unified encoding entry point dispatching to the target model's protocol family encoder.
pub fn encode_job(
    model: &TdRjModel,
    payloads: &[&[u8]],
    options: &TdRjPrintOptions,
) -> Result<EncodedJob> {
    encode_job_with_options(model, payloads, options, false)
}

pub(crate) fn encode_job_with_options(
    model: &TdRjModel,
    payloads: &[&[u8]],
    options: &TdRjPrintOptions,
    capture_previews: bool,
) -> Result<EncodedJob> {
    match model.family {
        TdRjFamily::TdG2000 => {
            codec_td2000::encode_job_with_options(model, payloads, options, capture_previews)
        }
        TdRjFamily::TdG4000 => {
            codec_td4000::encode_job_with_options(model, payloads, options, capture_previews)
        }
        TdRjFamily::TdGModern => {
            codec_tdmodern::encode_job_with_options(model, payloads, options, capture_previews)
        }
        TdRjFamily::RjG => {
            codec_rj::encode_job_with_options(model, payloads, options, capture_previews)
        }
    }
}

/// Returns the confirmed job-cancel byte sequence for `model` (`ESC i CAN` or `ESC @`).
pub const fn cancel_command(model: &TdRjModel) -> &'static [u8] {
    model.capabilities.cancel_command.bytes()
}

#[cfg(test)]
#[path = "brother_tdrj_codec_tests.rs"]
mod codec_tests;
#[cfg(test)]
#[path = "brother_tdrj_link_tests.rs"]
mod link_tests;
#[cfg(test)]
#[path = "brother_tdrj_media_tests.rs"]
mod media_tests;
#[cfg(test)]
#[path = "brother_tdrj_status_tests.rs"]
mod status_tests;
