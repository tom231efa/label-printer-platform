//! Brother model definitions, protocol families, shared hardware series parameters, and
//! connection-independent recognition identifiers.
use super::transport::{
    BrotherAgentIdentifiers, BrotherBleIdentifier, BrotherBluetoothClassicIdentifier,
    BrotherStatusIdentifier, BrotherUsbIdentifier, Connections, WifiDirectIdentifier,
    WifiDirectPasswordPolicy, WifiDirectProtocol,
};
use anyhow::{Context, Result};
use serde::Serialize;

#[path = "brother_catalog.rs"]
mod catalog;
#[path = "brother_hardware.rs"]
mod hardware;
#[path = "brother_hardware_pt.rs"]
mod hardware_pt;

pub use catalog::{ALIASES, LISTED, MODELS};
pub use hardware::{
    D800, E310BT, E500, E510, E550, E800T, E920BT, H500, P710BT, P750WC, P900, P910BT,
};
pub use hardware_pt::{D410, D450, D600, D610BT, N25BT, P300BT, P320BT, PT9800};

/// Protocol sub-family determining which encoder module builds the wire stream.
/// Non-PT variants are reserved extension points for upcoming QL / TD / RJ / FBPL families.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum BrotherFamily {
    /// PT-P900 / D800 / E800 raster series (`brother_encoding.rs`).
    #[serde(rename = "pt-G-core")]
    PtGCore,
    /// PT-9800PCN 384-pin legacy raster series (`brother_codec_pt9800.rs`).
    #[serde(rename = "pt-G-9800")]
    PtG9800,
    /// PT-E550W / PT-P750W TIFF PackBits raster variant (`brother_codec_e550.rs`).
    #[serde(rename = "pt-G-e550")]
    PtGE550,
    /// PT-P910BT raster variant (`brother_codec_p910bt.rs`).
    #[serde(rename = "pt-G-p910bt")]
    PtGP910bt,
    /// PT-P710BT raster variant (`brother_codec_p710bt.rs`).
    #[serde(rename = "pt-G-p710bt")]
    PtGP710bt,
    /// PT-E310BT / PT-E510 / PT-E560BT raster variant (`brother_codec_e3e5.rs`).
    #[serde(rename = "pt-G-e3e5")]
    PtGE3e5,
    /// PT-D410 / PT-D460BT / PT-D610BT TIFF PackBits raster variant (`brother_codec_d410.rs`).
    #[serde(rename = "pt-G-d410")]
    PtGD410,
    /// PT-D450 / PT-D600 legacy TIFF PackBits raster variant (`brother_codec_d450.rs`).
    #[serde(rename = "pt-G-d450")]
    PtGD450,
    /// PT-H500 / PT-E500 / PT-P700 lowercase-`g` raster variant (`brother_codec_h500.rs`).
    #[serde(rename = "pt-g-h500")]
    PtGH500,
    /// PT-P300BT / PT-P320BT / PT-N25BT portable Bluetooth/BLE raster variant (`brother_codec_cube.rs`).
    #[serde(rename = "pt-bt-cube")]
    PtBtCube,
    /// Reserved extension point: QL series DK-roll raster (`ql-g`).
    #[serde(rename = "ql-g")]
    QlG,
    /// Next-generation QL2 series raster with BSON media chip (`ql2-bson`).
    #[serde(rename = "ql2-bson")]
    Ql2Bson,
    /// Reserved extension point: TD-2000 series raster (`td-g-2000`).
    #[serde(rename = "td-g-2000")]
    TdG2000,
    /// TD-4000 / TD-4100N legacy 300 dpi desktop thermal raster (`td-g-4000`).
    #[serde(rename = "td-g-4000")]
    TdG4000,
    /// Reserved extension point: TD-23xxD / TD-4xxxD series raster (`td-g-modern`).
    #[serde(rename = "td-g-modern")]
    TdGModern,
    /// Reserved extension point: RJ mobile series raster (`rj-g`).
    #[serde(rename = "rj-g")]
    RjG,
    /// Reserved extension point: TD-4T / TJ / RJ-x035B native FBPL (`fbpl-series43`).
    #[serde(rename = "fbpl-series43")]
    FbplSeries43,
    /// VC-500W full-color ZINK continuous roll (`vc-zink`).
    #[serde(rename = "vc-zink")]
    VcZink,
}

impl BrotherFamily {
    pub const fn id(self) -> &'static str {
        match self {
            Self::PtGCore => "pt-G-core",
            Self::PtG9800 => "pt-G-9800",
            Self::PtGE550 => "pt-G-e550",
            Self::PtGP910bt => "pt-G-p910bt",
            Self::PtGP710bt => "pt-G-p710bt",
            Self::PtGE3e5 => "pt-G-e3e5",
            Self::PtGD410 => "pt-G-d410",
            Self::PtGD450 => "pt-G-d450",
            Self::PtGH500 => "pt-g-h500",
            Self::PtBtCube => "pt-bt-cube",
            Self::QlG => "ql-g",
            Self::Ql2Bson => "ql2-bson",
            Self::TdG2000 => "td-g-2000",
            Self::TdG4000 => "td-g-4000",
            Self::TdGModern => "td-g-modern",
            Self::RjG => "rj-g",
            Self::FbplSeries43 => "fbpl-series43",
            Self::VcZink => "vc-zink",
        }
    }
}

/// Encoding of status byte 6 (battery/power source) in a 32-byte P-touch status block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatteryFormat {
    /// Byte 6 is reserved 0x00 (PT-E550W, PT-P750W, PT-P710BT, PT-H500/E500/P700).
    None,
    /// 0=Full, 1=Half, 2=Low, 3=NeedCharge, 4=AC adapter, 0xFF=Unknown (PT-P900/D800/E800).
    P900AcCode4,
    /// 0x20/22/23/24 (battery) and 0x30/32/33/34/37 (AC) (PT-P910BT).
    P910bt,
    /// 0x20..=0x24 (battery Lv4..NeedCharge) and 0x30..=0x34, 0x37 (AC) (PT-E310BT/E510/E560BT).
    E3e5,
}

/// Documented error bitmasks, extended error codes, and notification codes of a 32-byte status frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusMask {
    pub error_1_mask: u8,
    pub error_2_mask: u8,
    pub extended_errors: &'static [u8],
    pub notifications: &'static [u8],
}

/// What a Brother model reports and accepts.
#[derive(Debug, Clone)]
pub struct Brother {
    /// Byte 3 of the 32-byte status block (`0x30` for P-touch PT series).
    pub series_code: u8,
    /// Byte 4 of the 32-byte status block. Together with `series_code`, uniquely names a model.
    pub model_code: u8,
    /// Shared hardware platform label for grouping siblings in `/api/models`.
    pub hardware_group: &'static str,
    pub series: &'static Series,
    pub connections: Connections,
    pub agent_identifiers: BrotherAgentIdentifiers,
}

/// One way of feeding the tape: its resolution along the tape and the documented limits in its dots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Feed {
    pub dpi: u32,
    /// Smallest and largest margin on each end of a label.
    pub margin: (u16, u16),
    /// Shortest and longest label, both margins included.
    pub length: (u32, u32),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Series {
    pub name: &'static str,
    /// Protocol sub-family that determines which encoder module produces wire bytes.
    pub family: BrotherFamily,
    /// Resolution across the tape.
    pub head_dpi: u32,
    /// Bytes of one uncompressed raster line: the head's pins divided by eight.
    pub line_bytes: usize,
    /// Zero bytes that clear a half-received command before a job.
    pub invalidate_bytes: usize,
    /// Tape width in millimetres, printable pins, and the pins skipped before them in a raster line.
    /// Width 4 is the 3.5 mm tape: the status and the print information both name it 04h.
    pub tapes: &'static [(u8, u32, u32)],
    pub standard: Feed,
    /// High-resolution feed mode (`ESC i K` bit 6), where supported by the series.
    pub high_resolution: Option<Feed>,
    /// The draft bit of the advanced mode settings, where the series has one.
    pub high_speed: Option<Feed>,
    /// Print-quality priority flag supported by this series.
    pub high_quality: bool,
    /// Media kind the print information names for high-resolution and draft printing.
    pub fine_feed_kind: Option<u8>,
    /// Series has a dedicated HG laminated tape sensor (`media_type = 0x09`) required for
    /// high-speed and high-resolution printing and accepted for standard/half-cut printing.
    pub hg_tape: bool,
    /// The print information marks the last page with 2; otherwise only 0 and 1 are defined.
    pub marks_last_page: bool,
    /// Whether the hardware has an automatic full cutter (`ESC i M` bit 6).
    pub auto_cut: bool,
    /// Whether the hardware supports half-cutting (`ESC i K` bit 2) on laminated tape.
    pub half_cut: bool,
    /// Largest "cut each * labels" interval accepted by this series (0 when no auto-cutter;
    /// 1 when auto-cut per label only and `ESC i A` is omitted).
    pub cut_every_max: u8,
    /// Most copies of a label accepted in one job on this series.
    pub max_copies: u16,
    /// Status byte 6 reports AC mains power (value 4) required for high-res/high-speed printing.
    pub reports_power: bool,
    /// Format of status byte 6 (battery/AC reporting).
    pub battery_format: BatteryFormat,
    /// Documented error bitmasks and extended/notification codes for this series.
    pub status_mask: StatusMask,
    /// Fabric (04h), flexible ID (14h) and satin (15h) tapes are documented media of the series.
    pub fabric_and_satin: bool,
    /// Heat-shrink tubes supported on the series, keyed by status media type (11h = 2:1, 17h = 3:1).
    pub tubes: &'static [Tubes],
    /// Fixed-size FLe pre-cut die-cut flag medium (13h, 21 × 45 mm), where supported on the series.
    pub fle: Option<DieCutFlag>,
}

/// Heat-shrink tubes of one shrink ratio on a series, printed at the standard resolution only.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tubes {
    /// Status media type byte (11h = 2:1, 17h = 3:1).
    pub media_type: u8,
    /// Shrink ratio denominator (2 for 2:1, 3 for 3:1).
    pub ratio: u8,
    /// Status width code, tube width in millimetres, printable pins, pins skipped before them.
    pub sizes: &'static [(u8, f32, u32, u32)],
    /// Smallest margin on each end of a label, in dots.
    pub margin: u16,
    /// Shortest and longest label in dots, both margins included.
    pub length: (u32, u32),
}

impl Tubes {
    /// Physical tube width (mm), printable pins, and skipped pins for a status width code.
    pub fn size(&self, width_code: u8) -> Option<(f32, u32, u32)> {
        self.sizes
            .iter()
            .find(|size| size.0 == width_code)
            .map(|&(_, width_mm, pins, skipped)| (width_mm, pins, skipped))
    }
}

/// Fixed-size FLe die-cut flag medium (media type 13h), printed at the standard resolution only.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DieCutFlag {
    /// Status media type byte (13h).
    pub media_type: u8,
    /// Status width code (15h = 21 mm).
    pub width_code: u8,
    /// Status length code (2Dh = 45 mm).
    pub length_mm: u8,
    /// Printable pins across the label.
    pub printable_pins: u32,
    /// Pins skipped before the printable area in a raster line.
    pub skipped_pins: u32,
    /// Fixed printable length in raster lines.
    pub raster_lines: u32,
    /// Fixed feed margin on each end of a label, in dots.
    pub margin: u16,
}

impl Series {
    /// Printable pins of a tape width and the pins skipped before them.
    pub fn tape(&self, width_mm: u8) -> Result<(u32, u32)> {
        self.tapes
            .iter()
            .find(|(width, _, _)| *width == width_mm)
            .map(|&(_, pins, skipped)| (pins, skipped))
            .with_context(|| format!("{}不支持 {width_mm} mm 带宽", self.name))
    }

    /// Heat-shrink tube table of the series for a status media type (11h = 2:1, 17h = 3:1).
    pub fn tubes_for(&self, media_type: u8) -> Option<Tubes> {
        self.tubes
            .iter()
            .copied()
            .find(|tubes| tubes.media_type == media_type)
    }

    /// Printable pins of a heat-shrink tube by its media type and status width code, and skipped pins.
    pub fn tube(&self, media_type: u8, width_code: u8) -> Result<(u32, u32)> {
        self.tubes_for(media_type)
            .and_then(|tubes| tubes.size(width_code))
            .map(|(_, pins, skipped)| (pins, skipped))
            .with_context(|| format!("{}不支持该规格热缩管", self.name))
    }

    /// Printable pins of the FLe die-cut flag by its status width code, and skipped pins.
    pub fn fle_area(&self, width_code: u8) -> Result<(u32, u32)> {
        self.fle
            .filter(|fle| fle.width_code == width_code)
            .map(|fle| (fle.printable_pins, fle.skipped_pins))
            .with_context(|| format!("{}不支持 FLe 模切旗帜", self.name))
    }

    /// Whether a registered width code belongs to at least one supported medium of this series.
    pub fn supports_width(&self, width_code: u8) -> bool {
        self.tape(width_code).is_ok()
            || self
                .tubes
                .iter()
                .any(|tubes| tubes.size(width_code).is_some())
            || self.fle.is_some_and(|fle| fle.width_code == width_code)
            || (crate::protocol::brother::options::supports_pvc_tube_series(self)
                && crate::protocol::brother::options::pvc_tube_size(width_code).is_some())
    }

    /// Display label for a non-tape registered width code (e.g. FLe / HS 3:1 / PVC tube); None for plain tape.
    pub fn width_label(&self, width_code: u8) -> Option<String> {
        if self.tape(width_code).is_ok() {
            return None;
        }
        let mut tags = Vec::new();
        if self.fle.is_some_and(|fle| fle.width_code == width_code) {
            tags.push("FLe".to_owned());
        }
        for tubes in self.tubes {
            if tubes.size(width_code).is_some() {
                tags.push(format!("热缩管 {}:1", tubes.ratio));
            }
        }
        if crate::protocol::brother::options::supports_pvc_tube_series(self)
            && crate::protocol::brother::options::pvc_tube_size(width_code).is_some()
        {
            tags.push("PVC 套管".to_owned());
        }
        if tags.is_empty() {
            None
        } else {
            let mm = crate::models::width_mm("brother_raster", width_code);
            Some(format!("{mm}（{}）", tags.join(" / ")))
        }
    }

    /// The widest printable area of the series, in pins.
    pub fn widest(&self) -> u32 {
        let tape = self.tapes.iter().map(|tape| tape.1).max().unwrap_or(0);
        let tube = self
            .tubes
            .iter()
            .flat_map(|tubes| tubes.sizes.iter().map(|size| size.2))
            .max()
            .unwrap_or(0);
        let fle = self.fle.map_or(0, |fle| fle.printable_pins);
        tape.max(tube).max(fle)
    }
}

/// Options that name no series are those of the series verified on a device.
impl Default for &'static Series {
    fn default() -> Self {
        &P900
    }
}

/// Models the platform recognises but cannot print to natively yet.
#[derive(Debug)]
pub struct Listed {
    pub manufacturer: &'static str,
    pub names: &'static [&'static str],
    pub family: &'static str,
    /// Why there is no native connection, shown when such a device is found.
    pub note: &'static str,
    pub source: &'static str,
}
