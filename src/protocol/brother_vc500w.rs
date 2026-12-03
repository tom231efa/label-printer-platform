//! Standalone protocol module for the Brother VC-500W full-color ZINK label printer.
//!
//! Layout:
//! - [`models`]: hardware profile, Wi-Fi/mDNS discovery metadata, and the 5 CZ continuous rolls.
//! - [`xml`]: wire XML command builders (`/config.xml`, `/status.xml`, `<print>`) and bounded
//!   response framing/parsing.
//! - [`config`]: pure `/config.xml` decoder and mode resolver.
//! - [`status`]: pure `/status.xml` decoder, loaded-roll matching, readiness evaluation, and
//!   two-phase completion tracking.
//! - [`geometry`]: dynamic anisotropic pixel geometry calculator matching official roll/margin rules.
//! - [`encoding`]: pure two-layer planner (`plan_job`) and full-color RGB24 encoder (`encode_job`).
//! - [`net`]: per-device serialized short-connection TCP 9100 probe, print, completion, recovery,
//!   and client-side cancellation transport.

#[path = "brother_vc500w_config.rs"]
pub mod config;
#[path = "brother_vc500w_encoding.rs"]
pub mod encoding;
#[path = "brother_vc500w_geometry.rs"]
pub mod geometry;
#[path = "brother_vc500w_io.rs"]
mod io;
#[path = "brother_vc500w_models.rs"]
pub mod models;
#[path = "brother_vc500w_net.rs"]
pub mod net;
#[path = "brother_vc500w_status.rs"]
pub mod status;
#[path = "brother_vc500w_xml.rs"]
pub mod xml;

pub use config::{
    Vc500wConfig, Vc500wMediaFeature, Vc500wMediaModeInfo, Vc500wResolvedMode, Vc500wWireCutMode,
    Vc500wWirePrintMode, parse_config_response, parse_config_xml,
};
pub use encoding::{
    MAX_JOB_UNIQUE_ENCODED_BYTES, MAX_SOURCE_IMAGE_BYTES, MAX_SOURCE_LABELS_PER_JOB,
    MAX_TOTAL_DISPATCHES, Vc500wEncodedJob, Vc500wEncodedPage, Vc500wImageInput, Vc500wPageInput,
    Vc500wPageSpec, Vc500wPlannedDispatch, Vc500wPlannedJob, Vc500wPlannedPage, Vc500wPrintOptions,
    encode_job, plan_job, prepare_raw_rgb,
};
pub use geometry::{
    MAX_DEVICE_DPI, MAX_ENCODED_PAGE_BYTES, MAX_OUTPUT_PIXELS_PER_PAGE, MAX_SOURCE_EDGE,
    MAX_SOURCE_PIXELS, Vc500wGeometry, Vc500wOrientation, compute_geometry,
    compute_geometry_with_bleed, validate_source_dimensions,
};
pub use models::{
    ROLL_WIDTHS_MM, ROLLS, VC_500W, VC500W_ADJUSTMENT_DIVISOR, VC500W_LOW_MEDIA_WARNING_INCHES,
    VC500W_MAX_ADJUSTMENT_STEP, VC500W_MAX_COPIES, VC500W_MAX_LENGTH_INCHES, VC500W_MAX_LENGTH_MM,
    VC500W_MDNS_NAME_FILTER, VC500W_MDNS_SERVICE, VC500W_MDNS_TIMEOUT_MS,
    VC500W_MIN_ADJUSTMENT_STEP, VC500W_MIN_COPIES, VC500W_TCP_PORT, VC500W_WIRELESS_DIRECT_IP,
    VC500W_WIRELESS_DIRECT_SSID_FILTER, Vc500wCapabilities, Vc500wDiscoveryMeta, Vc500wModel,
    Vc500wRoll, display_name_for_serial, find_roll_by_cassette_type, find_roll_by_media_id,
    find_roll_by_width_mm, matches_mdns_name, matches_model_name, matches_wireless_direct_ssid,
};
pub use net::{
    VC500W_WRITE_CHUNK_BYTES, Vc500wCancelToken, Vc500wLinkTimeouts, Vc500wPrintOutcome,
    Vc500wProbeSnapshot, print_encoded_job, print_job, print_job_with_expected_cassette, probe,
    probe_config, probe_status, validate_endpoint,
};
pub use status::{
    Vc500wCompletionStep, Vc500wCompletionTracker, Vc500wJobError, Vc500wJobStage,
    Vc500wLoadedRoll, Vc500wPrintPhase, Vc500wPrinterState, Vc500wRuntimeState, Vc500wStatus,
    Vc500wStatusSummary, check_ready, check_ready_for, classify_runtime_state, decode_loaded_roll,
    evaluate, parse_status_response, parse_status_xml, summarize,
};
pub use xml::{
    MAX_ACK_HEADER_BYTES, MAX_READ_PAYLOAD_BYTES, MAX_XML_DEPTH, MAX_XML_EVENTS,
    REQUEST_CONFIG_XML, REQUEST_STATUS_XML, Vc500wAck, Vc500wAckCode, Vc500wCutMode,
    Vc500wPrintCommandParams, Vc500wPrintMode, Vc500wReadFrame, adjustment_step_to_wire_float,
    build_print_command, build_read_config_command, build_read_status_command,
    format_adjustment_step, is_frame_separator, parse_ack_xml, split_read_response,
    validate_xml_text_bytes,
};

#[cfg(test)]
#[path = "brother_vc500w_encoding_tests.rs"]
mod encoding_tests;
#[cfg(test)]
#[path = "brother_vc500w_net_error_tests.rs"]
mod net_error_tests;
#[cfg(test)]
#[path = "brother_vc500w_net_sim.rs"]
mod net_sim;
#[cfg(test)]
#[path = "brother_vc500w_net_tests.rs"]
mod net_tests;
#[cfg(test)]
#[path = "brother_vc500w_status_tests.rs"]
mod status_tests;
#[cfg(test)]
#[path = "brother_vc500w_xml_tests.rs"]
mod xml_tests;
