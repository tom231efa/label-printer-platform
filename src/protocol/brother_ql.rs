//! Standalone protocol module for Brother QL (`ql-g`) label printers:
//! `QL-600`, `QL-800`, `QL-810W`, `QL-820NWB`, `QL-1100`, `QL-1110NWB`, `QL-1115NWB` and their
//! confirmed regional aliases (`QL-810Wc`, `QL-820NWBc`, `QL-1100c`, `QL-1110NWBc`).
//!
//! Layout:
//! - [`models`]: per-model hardware, connection, USB/Bluetooth identifier, and protocol tables.
//! - [`media`]: DK continuous-roll and die-cut label geometry and pin-offset tables.
//! - [`encoding`]: pure planning (`plan_job`) and wire encoding (`encode_job`, PackBits, two-color).
//! - [`status`]: pure 32-byte status frame decoding, media/error evaluation, and page tracking.
//! - [`net`]: network transport (TCP 9100 + SNMP / two-way TCP) for networked QL models.
//!
//! USB and Bluetooth Classic SPP transports are intentionally omitted here and documented in
//! [`net`] for future local-agent integration. Next-generation QL (`ql2-bson`) models are out of
//! scope.

#[path = "brother_ql_encoding.rs"]
pub mod encoding;
#[path = "brother_ql_media.rs"]
pub mod media;
#[path = "brother_ql_models.rs"]
pub mod models;
#[path = "brother_ql_net.rs"]
pub mod net;
#[path = "brother_ql_progress.rs"]
mod progress;
#[path = "brother_ql_status.rs"]
pub mod status;

pub use encoding::{
    MAX_ENCODED_BYTES, MAX_JOB_PAGES, MAX_SOURCE_BYTES, QlCompression, QlEncodedJob, QlPlannedJob,
    QlPrintOptions, QlResolution, build_print_info, classify_two_color_pixel, encode_job,
    packbits_encode, plan_job,
};
pub use media::{
    MEDIA_720, MEDIA_1296, QlMedia, QlMediaKind, QlMediaShape, find_by_status, find_continuous,
    find_media, media_kind_name, supported_media,
};
pub use models::{
    ALIASES, BROTHER_BT_SPP_UUID, BROTHER_SNMP_STATUS_OID, BROTHER_USB_VID, MODELS, QL_580N,
    QL_600, QL_700, QL_710W, QL_720NW, QL_800, QL_810W, QL_820NWB, QL_1060N, QL_1100, QL_1110NWB,
    QL_1115NWB, QL_SERIES_CODE, QL_TCP_PORT, QlAlias, QlFeedLimits, QlMediaSupport, QlModel,
    QlOptionCapabilities, QlProtocolCapabilities, QlTransportMeta, find_by_code, find_by_name,
    find_by_usb_pid,
};
pub use net::{
    QlLinkTimeouts, QlPrintOutcome, print_job, print_job_with_expected_media, probe,
    probe_snmp_brief,
};
pub use status::{
    QlLoadedMedia, QlLoadedMediaKind, QlNotification, QlPageEvent, QlPageProgress, QlPhase,
    QlStatus, QlStatusError, QlStatusSummary, QlStatusType, check_mid_print, check_ready,
    check_ready_for, decode_errors, decode_loaded_media, evaluate, is_dt_status_code, parse_status,
    parse_status_slice, summarize,
};

/// Canonical user-facing display name for a Brother QL medium.
/// Ordinary rectangular die-cut labels keep the `"模切标签 "` prefix; round labels already
/// describe their shape in `media.name` (`"12 mm 圆形"` / `"24 mm 圆形"` / `"58 mm 圆形"`).
pub fn media_display_name(media: &QlMedia) -> String {
    if media.kind == QlMediaKind::DieCut && media.shape != QlMediaShape::Rectangular {
        media.name.to_owned()
    } else {
        format!("{} {}", media.kind.label(), media.name)
    }
}

/// Center-hole non-printable diameter (mm) for Brother QL optical-disc round labels (`58dia`).
pub fn media_center_hole_no_print_mm(code: &str) -> Option<f64> {
    (code == "58dia").then_some(22.0)
}

#[cfg(test)]
#[path = "brother_ql_encoding_tests.rs"]
mod encoding_tests;
#[cfg(test)]
#[path = "brother_ql_net_tests.rs"]
mod net_tests;
#[cfg(test)]
#[path = "brother_ql_status_tests.rs"]
mod status_tests;
