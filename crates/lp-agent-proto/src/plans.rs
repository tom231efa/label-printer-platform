//! Per-vendor transport execution plans and frozen expected-media snapshots attached to
//! [`crate::messages::JobDispatch`].

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[path = "plans_wifi.rs"]
mod plans_wifi;

pub use plans_wifi::{
    BrotherQl2WifiDirectPlan, BrotherQlWifiDirectPlan, BrotherTdRjWifiDirectPlan,
    BrotherWifiDirectPlan, EpsonWifiDirectPlan,
};

/// Byte slice within a downloaded job payload blob.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ByteRange {
    pub offset: usize,
    pub len: usize,
}

/// Brother notification waiting strategy on USB / Bluetooth Classic bidirectional channels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrotherNotifyMode {
    /// Wait for the documented 3-frame sequence per page (`0x06` Printing -> `0x01` Completed ->
    /// `0x06` Waiting), stopping immediately on `0x02` Error or `0x04` Turned Off.
    #[default]
    ThreeFramePerPage,
    /// Tolerate devices that emit `0x06` Waiting between intermediate pages and `0x01` Completed
    /// only on the final page.
    LastPageCompleted,
}

/// Brother P-touch (`brother_raster`) USB transfer execution plan supplied by the platform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrotherUsbPlan {
    pub pages: Vec<ByteRange>,
    #[serde(default = "default_brother_chunk_size")]
    pub chunk_size: usize,
    #[serde(default = "default_brother_invalidate")]
    pub invalidate_bytes: usize,
    #[serde(default)]
    pub send_auto_status_enable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch_to_mode_byte: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_mode_byte: Option<u8>,
    #[serde(default)]
    pub notify_mode: BrotherNotifyMode,
    #[serde(default = "default_brother_status_timeout_ms")]
    pub status_timeout_ms: u64,
    #[serde(default = "default_brother_print_timeout_ms")]
    pub print_timeout_ms: u64,
}

/// Brother QL (`brother_ql` / `ql-g`) USB transfer execution plan supplied by the platform.
///
/// The platform encoder embeds per-model `invalidate_bytes`, `ESC @`, `ESC i a 01`, optional
/// `ESC i ! 00` (omitted on `QL-600`), and `QL-600`'s trailing `ESC i a FF` directly into `pages`.
/// Optional command hooks here default to no-op and are sent only when explicitly requested.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrotherQlUsbPlan {
    pub pages: Vec<ByteRange>,
    #[serde(default = "default_brother_chunk_size")]
    pub chunk_size: usize,
    #[serde(default)]
    pub send_auto_status_enable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch_to_mode_byte: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_mode_byte: Option<u8>,
    #[serde(default)]
    pub notify_mode: BrotherNotifyMode,
    #[serde(default = "default_brother_status_timeout_ms")]
    pub status_timeout_ms: u64,
    #[serde(default = "default_brother_print_timeout_ms")]
    pub print_timeout_ms: u64,
}

/// Brother next-generation QL2 (`brother_ql2` / `ql2-bson`) USB transfer execution plan supplied
/// by the platform.
///
/// The platform encoder embeds the 661-byte invalidate prefix, `ESC @`, `ESC i ! 00` automatic
/// status notification enable, media/option commands, and Mode 9 / TIFF raster pages directly into
/// `pages`. The agent writes each page in 10 KiB chunks and tracks bidirectional notifications
/// without ever sending `ESC i S` during printing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrotherQl2UsbPlan {
    pub pages: Vec<ByteRange>,
    #[serde(default = "default_brother_ql2_chunk_size")]
    pub chunk_size: usize,
    #[serde(default)]
    pub notify_mode: BrotherNotifyMode,
    #[serde(default = "default_brother_ql2_status_timeout_ms")]
    pub status_timeout_ms: u64,
    #[serde(default = "default_brother_ql2_write_timeout_ms")]
    pub write_timeout_ms: u64,
    #[serde(default = "default_brother_print_timeout_ms")]
    pub print_timeout_ms: u64,
}

/// Brother TD / RJ (`brother_tdrj` / `td-g-2000`, `td-g-modern`, `rj-g`) USB transfer execution
/// plan supplied by the platform.
///
/// Each entry in `pages` is one encoded page ending with `0x0C` or `0x1A`. When present,
/// `job_trailer` (for example `1B 69 61 FF` on `td-g-modern` and `rj-g`) — or the fallback
/// `restore_mode_byte` when `job_trailer` is `None` — is written strictly after all pages are
/// confirmed complete.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrotherTdRjUsbPlan {
    pub pages: Vec<ByteRange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_trailer: Option<ByteRange>,
    #[serde(default = "default_brother_chunk_size")]
    pub chunk_size: usize,
    #[serde(default)]
    pub send_auto_status_enable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch_to_mode_byte: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_mode_byte: Option<u8>,
    #[serde(default)]
    pub notify_mode: BrotherNotifyMode,
    #[serde(default = "default_brother_status_timeout_ms")]
    pub status_timeout_ms: u64,
    #[serde(default = "default_brother_print_timeout_ms")]
    pub print_timeout_ms: u64,
}

/// Brother Series `0x43` FBPL (`brother_fbpl` / `fbpl-series43`) USB transfer execution plan
/// supplied by the platform.
///
/// The complete FBPL command and bitmap stream is transmitted as one payload (`data` slice, or the
/// entire downloaded payload when `None`), followed by `<ESC>!S` polling until the printer
/// transitions through an active state back to an error-free `Normal` state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrotherFbplUsbPlan {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<ByteRange>,
    #[serde(default = "default_brother_chunk_size")]
    pub chunk_size: usize,
    /// When true and the printer is ready, queries `~!T\r\n` before printing if the device model
    /// has not already been confirmed via USB `MDL:` / product string.
    #[serde(default = "default_true")]
    pub verify_model_on_precheck: bool,
    #[serde(default = "default_fbpl_status_timeout_ms")]
    pub status_timeout_ms: u64,
    #[serde(default = "default_fbpl_write_timeout_ms")]
    pub write_timeout_ms: u64,
    #[serde(default = "default_fbpl_completion_timeout_ms")]
    pub completion_timeout_ms: u64,
}

pub(crate) const fn default_true() -> bool {
    true
}
pub(crate) const fn default_brother_chunk_size() -> usize {
    10_000
}
pub(crate) const fn default_brother_ql2_chunk_size() -> usize {
    10_240
}
pub(crate) const fn default_brother_ql2_status_timeout_ms() -> u64 {
    10_000
}
pub(crate) const fn default_brother_ql2_write_timeout_ms() -> u64 {
    60_000
}
pub(crate) const fn default_brother_invalidate() -> usize {
    200
}
pub(crate) const fn default_brother_status_timeout_ms() -> u64 {
    15_000
}
pub(crate) const fn default_brother_print_timeout_ms() -> u64 {
    150_000
}
const fn default_fbpl_status_timeout_ms() -> u64 {
    5_000
}
const fn default_fbpl_write_timeout_ms() -> u64 {
    30_000
}
const fn default_fbpl_completion_timeout_ms() -> u64 {
    120_000
}

/// One encoded Epson print group inside the downloaded job payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpsonGroupPlan {
    pub offset: usize,
    pub len: usize,
    pub expected_pages: u16,
}

/// Completion detection mode for Epson USB models.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EpsonCompletionMode {
    /// Models with `PP` page counter (20B / 22B / 78B status).
    PageCounter,
    /// Models without `PP` page counter (8B / 12B status): require motion (`ST in {1,2}`) -> idle.
    StatusMotionOnly,
}

/// Configurable USB EP0 recipient bit for Epson vendor control requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EpsonEp0Recipient {
    /// `bmRequestType = 0xC1` (Vendor IN, Interface). Default supported by community captures.
    #[default]
    Interface,
    /// `bmRequestType = 0xC0` (Vendor IN, Device). Fallback option for real-device tuning.
    Device,
}

impl EpsonEp0Recipient {
    pub const fn bm_request_type_in(self) -> u8 {
        match self {
            Self::Interface => 0xC1,
            Self::Device => 0xC0,
        }
    }
}

/// Epson USB transfer execution plan supplied by the platform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpsonUsbPlan {
    pub groups: Vec<EpsonGroupPlan>,
    #[serde(default = "default_epson_chunk_size")]
    pub chunk_size: usize,
    pub status_length: u8,
    pub use_ownership_lock: bool,
    pub completion_mode: EpsonCompletionMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ep0_recipient: Option<EpsonEp0Recipient>,
    #[serde(default = "default_epson_port_ready_timeout_ms")]
    pub port_ready_timeout_ms: u64,
    #[serde(default = "default_epson_completion_timeout_ms")]
    pub completion_timeout_ms: u64,
}

pub(crate) const fn default_epson_chunk_size() -> usize {
    8_192
}
pub(crate) const fn default_epson_port_ready_timeout_ms() -> u64 {
    10_000
}
pub(crate) const fn default_epson_completion_timeout_ms() -> u64 {
    120_000
}
const fn default_brother_bt_chunk_size() -> usize {
    1_000
}
const fn default_epson_bt_chunk_size() -> usize {
    1_024
}
const fn default_bt_post_connect_delay_ms() -> u64 {
    100
}
const fn default_bt_pre_close_delay_ms() -> u64 {
    200
}
const fn default_epson_bt_status_timeout_ms() -> u64 {
    10_000
}
const fn default_brother_ble_chunk_size() -> usize {
    4_052
}
const fn default_brother_ble_mtu_request() -> u16 {
    512
}
const fn default_epson_ble_chunk_size() -> usize {
    1_024
}
const fn default_epson_ble_mtu_request() -> u16 {
    247
}

/// Brother Bluetooth Classic (SPP / RFCOMM) transfer execution plan supplied by the platform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrotherBtClassicPlan {
    pub pages: Vec<ByteRange>,
    #[serde(default = "default_brother_bt_chunk_size")]
    pub chunk_size: usize,
    #[serde(default = "default_brother_invalidate")]
    pub invalidate_bytes: usize,
    #[serde(default)]
    pub insecure_rfcomm: bool,
    #[serde(default)]
    pub send_auto_status_enable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch_to_mode_byte: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_mode_byte: Option<u8>,
    #[serde(default)]
    pub notify_mode: BrotherNotifyMode,
    #[serde(default = "default_bt_post_connect_delay_ms")]
    pub post_connect_delay_ms: u64,
    #[serde(default = "default_bt_pre_close_delay_ms")]
    pub pre_close_delay_ms: u64,
    #[serde(default = "default_brother_status_timeout_ms")]
    pub status_timeout_ms: u64,
    #[serde(default = "default_brother_print_timeout_ms")]
    pub print_timeout_ms: u64,
}

/// In-band status query protocol used by Epson Bluetooth Classic printers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EpsonBtStatusProtocol {
    /// Generation 1 (`LW-600P` / `LW-PX400` / `OK600P` / `LW-C410` / `LW-Z710`):
    /// in-band `Q` command returning fixed 64-byte ASCII `@BDC ST...0xFF` frames without `PP`.
    Gen1Q,
    /// Generation 2 (`LW-C610`):
    /// in-band `I` command returning `@BDC ST2\r\n` + LE16 length frames wrapping 78-byte binary
    /// status with `PP` page counter.
    Gen2I,
}

/// Epson Bluetooth Classic (SPP / RFCOMM) transfer execution plan supplied by the platform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpsonBtClassicPlan {
    pub groups: Vec<EpsonGroupPlan>,
    #[serde(default = "default_epson_bt_chunk_size")]
    pub chunk_size: usize,
    pub status_protocol: EpsonBtStatusProtocol,
    pub completion_mode: EpsonCompletionMode,
    #[serde(default = "default_bt_post_connect_delay_ms")]
    pub post_connect_delay_ms: u64,
    #[serde(default = "default_bt_pre_close_delay_ms")]
    pub pre_close_delay_ms: u64,
    #[serde(default = "default_epson_bt_status_timeout_ms")]
    pub status_timeout_ms: u64,
    #[serde(default = "default_epson_completion_timeout_ms")]
    pub completion_timeout_ms: u64,
}

/// Brother BLE GATT transfer execution plan supplied by the platform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrotherBlePlan {
    pub pages: Vec<ByteRange>,
    #[serde(default = "default_brother_ble_chunk_size")]
    pub chunk_size: usize,
    #[serde(default = "default_brother_invalidate")]
    pub invalidate_bytes: usize,
    #[serde(default = "default_brother_ble_mtu_request")]
    pub mtu_request: u16,
    #[serde(default)]
    pub send_auto_status_enable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch_to_mode_byte: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_mode_byte: Option<u8>,
    #[serde(default)]
    pub notify_mode: BrotherNotifyMode,
    #[serde(default = "default_brother_status_timeout_ms")]
    pub status_timeout_ms: u64,
    #[serde(default = "default_brother_print_timeout_ms")]
    pub print_timeout_ms: u64,
}

/// Epson Dialog SPS (DSPS) BLE GATT transfer execution plan supplied by the platform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpsonBlePlan {
    pub groups: Vec<EpsonGroupPlan>,
    #[serde(default = "default_epson_ble_chunk_size")]
    pub chunk_size: usize,
    #[serde(default = "default_epson_ble_mtu_request")]
    pub mtu_request: u16,
    #[serde(default)]
    pub speed_type: u8,
    pub completion_mode: EpsonCompletionMode,
    #[serde(default = "default_epson_bt_status_timeout_ms")]
    pub status_timeout_ms: u64,
    #[serde(default = "default_epson_completion_timeout_ms")]
    pub completion_timeout_ms: u64,
}

/// One physical `<print>` label dispatch inside a Brother VC-500W USB job payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrotherVc500wDispatchPlan {
    pub xml_command: ByteRange,
    pub raw_rgb: ByteRange,
}

/// Brother VC-500W (`vc-zink`) USB transfer execution plan supplied by the platform.
///
/// Unique `<print>` XML control frames and raw RGB24 buffers live inside the downloaded job
/// payload blob and are referenced by `dispatches` so multi-copy jobs reuse the same RGB24 slice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrotherVc500wUsbPlan {
    pub dispatches: Vec<BrotherVc500wDispatchPlan>,
    #[serde(default = "default_vc500w_chunk_size")]
    pub chunk_size: usize,
    #[serde(default = "default_vc500w_ack_timeout_ms")]
    pub read_ack_timeout_ms: u64,
    #[serde(default = "default_vc500w_data_ack_timeout_ms")]
    pub data_ack_timeout_ms: u64,
    #[serde(default = "default_vc500w_write_timeout_ms")]
    pub write_timeout_ms: u64,
    #[serde(default = "default_vc500w_completion_timeout_ms")]
    pub completion_timeout_ms: u64,
    #[serde(default = "default_vc500w_busy_retries")]
    pub busy_send_retries: usize,
}

const fn default_vc500w_chunk_size() -> usize {
    4_096
}
const fn default_vc500w_ack_timeout_ms() -> u64 {
    5_000
}
const fn default_vc500w_data_ack_timeout_ms() -> u64 {
    30_000
}
const fn default_vc500w_write_timeout_ms() -> u64 {
    30_000
}
const fn default_vc500w_completion_timeout_ms() -> u64 {
    300_000
}
const fn default_vc500w_busy_retries() -> usize {
    10
}

/// Per-vendor transport execution plan attached to [`crate::messages::JobDispatch`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TransportPlan {
    BrotherUsb(BrotherUsbPlan),
    EpsonUsb(EpsonUsbPlan),
    BrotherBtClassic(BrotherBtClassicPlan),
    EpsonBtClassic(EpsonBtClassicPlan),
    BrotherBle(BrotherBlePlan),
    EpsonBle(EpsonBlePlan),
    BrotherQlUsb(BrotherQlUsbPlan),
    BrotherQl2Usb(BrotherQl2UsbPlan),
    BrotherTdRjUsb(BrotherTdRjUsbPlan),
    BrotherFbplUsb(BrotherFbplUsbPlan),
    BrotherQlBtClassic(BrotherQlUsbPlan),
    BrotherQl2BtClassic(BrotherQl2UsbPlan),
    BrotherTdRjBtClassic(BrotherTdRjUsbPlan),
    BrotherFbplBtClassic(BrotherFbplUsbPlan),
    BrotherVc500wUsb(BrotherVc500wUsbPlan),
    BrotherWifiDirect(BrotherWifiDirectPlan),
    BrotherQlWifiDirect(BrotherQlWifiDirectPlan),
    BrotherQl2WifiDirect(BrotherQl2WifiDirectPlan),
    BrotherTdRjWifiDirect(BrotherTdRjWifiDirectPlan),
    BrotherVc500wWifiDirect(BrotherVc500wUsbPlan),
    EpsonWifiDirect(EpsonWifiDirectPlan),
}

/// Expected Brother P-touch media fields verified immediately before writing byte 0.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpectedBrotherMedia {
    pub model_code: u8,
    pub media_type: u8,
    pub media_width_code: u8,
    pub media_length_mm: u8,
    pub tape_color: u8,
    pub text_color: u8,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Expected Brother QL (`ql-g`) loaded DK roll fields verified immediately before writing byte 0.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpectedBrotherQlMedia {
    pub series_code: u8,
    pub model_code: u8,
    /// Raw or normalized media type (`0x0A`/`0x4A` continuous, `0x0B`/`0x4B` die-cut).
    pub media_type: u8,
    pub media_width_code: u8,
    pub media_length_code: u8,
    /// When true, status byte 25 bit 7 (`0x80`) must still report a hardware-detected two-color
    /// roll before writing byte 0. Stays `false` when two-color printing relies on manual
    /// operator confirmation on firmware that leaves byte 25 clear.
    #[serde(default, skip_serializing_if = "is_false")]
    pub require_two_color_detected: bool,
}

/// Expected Brother QL2 (`ql2-bson`) loaded roll and capability snapshot verified immediately
/// before writing byte 0.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpectedBrotherQl2Media {
    pub series_code: u8,
    pub model_code: u8,
    /// Raw or normalized media type (`0x0A`/`0x4A` continuous, `0x0B`/`0x4B` die-cut).
    pub media_type: u8,
    pub media_width_code: u8,
    pub media_length_code: u8,
    /// When true, the loaded roll must support two-color printing (`0x81`, or unspecified `0x00`).
    #[serde(default)]
    pub require_two_color: bool,
    /// When true, status byte 15 bit 0 must still report Mode 9 compression support.
    #[serde(default)]
    pub require_mode9: bool,
    /// Optional frozen byte 25 (`color_mode_code`: `0x81` black/red, `0x01` monochrome, `0x00`
    /// unspecified) verified pre-start when present so `0x81 -> 0x00` roll swaps are also caught.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_color_mode_code: Option<u8>,
}

/// Expected Brother TD / RJ identity verified immediately before writing byte 0.
///
/// TD / RJ hardware has no physical media sensor, so only `(series_code, model_code)` is checked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpectedBrotherTdRjMedia {
    pub series_code: u8,
    pub model_code: u8,
}

/// Expected Epson media fields verified immediately before writing byte 0.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpectedEpsonMedia {
    pub media_width_code: u8,
    pub media_type: u8,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub raw_fields: BTreeMap<String, u32>,
}

/// Expected Brother VC-500W loaded cassette verified immediately before writing byte 0.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpectedBrotherVc500wMedia {
    pub cassette_type: String,
}

/// Expected loaded media snapshot frozen by the platform before dispatch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "vendor", rename_all = "snake_case")]
pub enum ExpectedMedia {
    Brother(ExpectedBrotherMedia),
    Epson(ExpectedEpsonMedia),
    BrotherQl(ExpectedBrotherQlMedia),
    BrotherQl2(ExpectedBrotherQl2Media),
    BrotherTdRj(ExpectedBrotherTdRjMedia),
    BrotherVc500w(ExpectedBrotherVc500wMedia),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ble_plans_roundtrip_and_apply_defaults() {
        let brother_plan = TransportPlan::BrotherBle(BrotherBlePlan {
            pages: vec![ByteRange { offset: 0, len: 64 }],
            chunk_size: default_brother_ble_chunk_size(),
            invalidate_bytes: 100,
            mtu_request: 512,
            send_auto_status_enable: false,
            switch_to_mode_byte: None,
            restore_mode_byte: None,
            notify_mode: BrotherNotifyMode::ThreeFramePerPage,
            status_timeout_ms: 15_000,
            print_timeout_ms: 150_000,
        });
        let b_json = serde_json::to_string(&brother_plan).unwrap();
        assert!(b_json.contains("\"kind\":\"brother_ble\""));
        assert_eq!(
            serde_json::from_str::<TransportPlan>(&b_json).unwrap(),
            brother_plan
        );

        // Minimal JSON relies on defaults cleanly for forward/backward compatibility.
        let minimal_brother: TransportPlan =
            serde_json::from_str(r#"{"kind":"brother_ble","pages":[{"offset":0,"len":16}]}"#)
                .unwrap();
        match minimal_brother {
            TransportPlan::BrotherBle(p) => {
                assert_eq!(p.mtu_request, 512);
                assert_eq!(p.status_timeout_ms, 15_000);
                assert_eq!(p.print_timeout_ms, 150_000);
            }
            other => panic!("unexpected plan: {other:?}"),
        }

        let epson_plan = TransportPlan::EpsonBle(EpsonBlePlan {
            groups: vec![EpsonGroupPlan {
                offset: 0,
                len: 128,
                expected_pages: 1,
            }],
            chunk_size: 1_024,
            mtu_request: 247,
            speed_type: 1,
            completion_mode: EpsonCompletionMode::PageCounter,
            status_timeout_ms: 10_000,
            completion_timeout_ms: 120_000,
        });
        let e_json = serde_json::to_string(&epson_plan).unwrap();
        assert!(e_json.contains("\"kind\":\"epson_ble\""));
        assert_eq!(
            serde_json::from_str::<TransportPlan>(&e_json).unwrap(),
            epson_plan
        );
    }
}
