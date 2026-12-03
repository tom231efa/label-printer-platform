//! Standalone protocol module for Brother next-generation QL2 (`ql2-bson`) label printers:
//! `QL-2010`, `QL-2110`, `QL-2140NW`, `QL-2150NWB`, `QL-4110`, and `QL-4150NWB`.
//!
//! Layout:
//! - [`models`]: per-model hardware, connection, USB/Bluetooth/BLE/SNMP identifiers, and
//!   protocol capability profiles.
//! - [`media`]: left-aligned single-pass continuous and die-cut/specialty media catalog.
//! - [`chip`]: DC1 + BSON + 42-field 141-byte v1 media-chip codec and summary.
//! - [`mode9`]: pure TIFF PackBits (`M 02`) and Mode 9 delta-row (`M 06`) raster compression.
//! - [`encoding`]: bounded two-layer PNG-to-raster job planner and wire encoder.
//! - [`status`]: pure 32-byte status frame decoding, extended error/notification evaluation,
//!   remaining-roll calculation, media matching, and page progress tracking.
//! - [`net`]: wired LAN / Wi-Fi print, probe, SNMP media-chip query, and cancel link for
//!   networked QL2 models (`QL-2140NW`, `QL-2150NWB`, `QL-4150NWB`).

#[path = "brother_ql2_chip.rs"]
pub mod chip;
#[path = "brother_ql2_encoding.rs"]
pub mod encoding;
#[path = "brother_ql2_media.rs"]
pub mod media;
#[path = "brother_ql2_media_table.rs"]
mod media_table;
#[path = "brother_ql2_mode9.rs"]
pub mod mode9;
#[path = "brother_ql2_models.rs"]
pub mod models;
#[path = "brother_ql2_net.rs"]
pub mod net;
#[path = "brother_ql2_progress.rs"]
mod progress;
#[path = "brother_ql2_snmp.rs"]
mod snmp_long;
#[path = "brother_ql2_status.rs"]
pub mod status;
#[path = "brother_ql2_status_types.rs"]
mod status_types;

pub use chip::{
    BSON_DOCUMENT_LEN, DC1_CMD1, DC1_CMD2, DC1_HEADER_LEN, DC1_RESPONSE_LEN, DC1_RESULT_ERROR,
    DC1_RESULT_OK, MEDIA_CHIP_REQUEST, Ql2ChipColorStructure, Ql2ChipGeometryDots, Ql2ChipShape,
    Ql2Dc1Header, Ql2Dc1Result, Ql2LoadedChipMedia, Ql2MediaChipV1, SNMP_MEDIA_CHIP_OID,
    V1_BINARY_LEN, decode_bson_media_chip, decode_dc1_response, encode_bson_media_chip,
    encode_dc1_response, parse_dc1_header,
};
pub use encoding::{
    CUSTOM_RECORD_MAX_BYTES, DENSITY_PRINTER_DEFAULT, MAX_ENCODED_BYTES, MAX_JOB_PAGES,
    MAX_SOURCE_BYTES, Ql2Compression, Ql2EncodedJob, Ql2PlannedJob, Ql2PrintOptions, Ql2Resolution,
    build_print_info, cancel_command, encode_density_byte, encode_job, plan_job,
};
pub use media::{
    MEDIA_720, MEDIA_1280, Ql2Media, Ql2MediaKind, Ql2MediaShape, find_by_id, find_by_status,
    find_continuous, find_media, from_chip, media_kind_name, supported_media,
};
pub use mode9::{
    MODE9_BLANK_LINE, MODE9_CHUNK_HEADER_LEN, MODE9_IDENTICAL_LINE, Mode9StreamWriter,
    encode_mode9_line, encode_mode9_lines, mode9_fallback_line_len, mode9_line_max_bytes,
    mode9_page_max_bytes, packbits_encode, packbits_max_len, write_tiff_bicolor_line,
    write_tiff_mono_line,
};
pub use models::{
    BROTHER_BT_SPP_UUID, BROTHER_SNMP_MEDIA_CHIP_OID, BROTHER_SNMP_MEDIA_CHIP_OID_STR,
    BROTHER_SNMP_STATUS_OID, BROTHER_SNMP_STATUS_OID_STR, BROTHER_USB_VID, HR_PRINTER_STATUS_OID,
    MODELS, QL_2010, QL_2110, QL_2140NW, QL_2150NWB, QL_4110, QL_4150NWB, QL2_BLE_AUX_E3_UUID,
    QL2_BLE_AUX_E4_UUID, QL2_BLE_RX_UUID, QL2_BLE_SERVICE_UUID, QL2_BLE_TX_UUID,
    QL2_INVALIDATE_BYTES, QL2_PROTOCOL_VERSION, QL2_SERIES_CODE, QL2_TCP_PORT,
    Ql2CutterCapabilities, Ql2FeedLimits, Ql2HeadAlignment, Ql2MediaSupport, Ql2Model,
    Ql2OptionCapabilities, Ql2ProtocolCapabilities, Ql2TransportMeta, find_by_code, find_by_name,
    find_by_usb_pid,
};
pub use net::{
    Ql2LinkTimeouts, Ql2PrintOutcome, cancel_job, print_job, print_job_auto_with_expected_media,
    print_job_with_expected_media, probe, probe_loaded_chip_media, probe_media_chip,
    probe_snmp_brief, probe_with_chip,
};
pub use status::{
    Ql2ExtendedError, Ql2LoadedMedia, Ql2LoadedMediaKind, Ql2Notification, Ql2PageEvent,
    Ql2PageProgress, Ql2Phase, Ql2Status, Ql2StatusError, Ql2StatusSummary, Ql2StatusType,
    REMAINING_LEVEL_MIN_VALID, check_mid_print, check_mid_print_polled, check_ready,
    check_ready_for, chip_media_for_status, decode_errors, decode_loaded_media,
    decode_loaded_media_with_chip, evaluate, evaluate_for_media, evaluate_with_chip,
    is_confirmed_two_color_roll, parse_status, parse_status_slice, summarize, summarize_for_media,
    summarize_with_chip, summarize_with_loaded_chip,
};

#[cfg(test)]
#[path = "brother_ql2_bicolor_tests.rs"]
mod bicolor_tests;
#[cfg(test)]
#[path = "brother_ql2_chip_tests.rs"]
mod chip_tests;
#[cfg(test)]
#[path = "brother_ql2_encoding_tests.rs"]
mod encoding_tests;
#[cfg(test)]
#[path = "brother_ql2_net_tests.rs"]
mod net_tests;
#[cfg(test)]
#[path = "brother_ql2_status_tests.rs"]
mod status_tests;
