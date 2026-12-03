//! Standalone native FBPL protocol module for Brother Series 0x43 label printers
//! (TD-4T, TJ, and RJ-2035B / RJ-2055WB / RJ-3035B / RJ-3055WB; 23 models total).
//!
//! Covers:
//! - `models`: 23-model parameter catalog, sensor/speed/option capabilities, identifiers, and
//!   FBPL Command Reference v14 Appendix A command support matrix.
//! - `options`: per-job FBPL options and capability validation.
//! - `encoding`: pure two-layer (`plan_job` + `encode_job`) monochrome bitmap encoder with
//!   FBPL inverted polarity (`0` = black dot, `1` = white dot, MSB-first).
//! - `status`: pure decoders for `<ESC>!?`, `<ESC>!S`, `~!T`, and SNMP OID
//!   `1.3.6.1.4.1.2435.2.6.3.3311.3`.
//! - `transport`: bidirectional TCP 9100 print and status link plus read-only SNMP probe.
//!
//! Native FBPL only; ZPL II, EPL, DPL, CPCL, and ESC/POS emulations are intentionally omitted.

#[path = "brother_fbpl_encoding.rs"]
pub mod encoding;
#[path = "brother_fbpl_models.rs"]
pub mod models;
#[path = "brother_fbpl_options.rs"]
pub mod options;
#[path = "brother_fbpl_status.rs"]
pub mod status;
#[path = "brother_fbpl_transport.rs"]
pub mod transport;

pub use encoding::{
    FbplEncodedJob, FbplPlannedJob, FbplRawBitmap, MAX_ENCODED_BYTES, MAX_JOB_PAGES,
    MAX_SOURCE_BYTES, build_job_header, encode_job, encode_raw_bitmap_job, invert_1bpp_to_fbpl,
    pack_bitmap_inverted, plan_job,
};
pub use models::{
    BLE_GROUP_B_FROM_PRINTER_UUID, BLE_GROUP_B_SERVICE_UUID, BLE_GROUP_B_TO_PRINTER_UUID,
    BLE_SWITCH_RJ_BT_ONLY, BLE_SWITCH_WIFI_BT, BROTHER_USB_VID, CLASSIC_SPP_UUID, FBPL_SERIES_CODE,
    FbplAppendixGroup, FbplBleIdentifier, FbplCommandSupport, FbplConnectionExtras,
    FbplHardwareOptions, FbplIdentifiers, FbplModelSpec, FbplSpeed, FbplUsbIdentifier, MODELS,
    SNMP_FBPL_MILEAGE_OID, SNMP_FBPL_STATUS_OID, find_model, identify_model,
};
pub use options::{
    FbplCutSchedule, FbplDirection, FbplLabelSize, FbplLength, FbplMediaMode, FbplOptions,
    FbplPostPrint, FbplPrintQuality, FbplThermalMode, MAX_COPIES, MAX_GAP_OR_BLINE_001MM,
    MIN_LABEL_WIDTH_001MM,
};
pub use status::{
    CMD_CANCEL_ALL, CMD_CANCEL_PAUSE, CMD_MODEL_INQUIRY, CMD_PAUSE, CMD_RESTART,
    CMD_STATUS_EXTENDED, CMD_STATUS_IMMEDIATE, FbplConsumableLevel, FbplConsumableState,
    FbplExtendedStatus, FbplImmediateStatus, FbplMessageState, FbplProbeStatus, FbplStatusSource,
    SNMP_MILEAGE_OBJECT, SNMP_MODEL_OBJECT, SNMP_STATUS_OBJECT, decode_snmp_status_value,
    parse_model_response,
};
pub use transport::{
    FbplPrintReceipt, FbplTransportTimeouts, poll_completion_snmp, print_job, print_raw_bitmap_job,
    probe, probe_model, probe_snmp, probe_tcp, request_extended_status, request_immediate_status,
    request_model_name,
};

#[cfg(test)]
#[path = "brother_fbpl_encoding_tests.rs"]
mod encoding_tests;
#[cfg(test)]
#[path = "brother_fbpl_link_tests.rs"]
mod link_tests;
#[cfg(test)]
#[path = "brother_fbpl_models_tests.rs"]
mod models_tests;
#[cfg(test)]
#[path = "brother_fbpl_status_tests.rs"]
mod status_tests;
