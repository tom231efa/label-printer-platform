//! Pure `/config.xml` decoder and mode resolver for Brother VC-500W.
//!
//! Zero socket or I/O dependencies. Extracts all device configuration fields read by the official
//! application: identity, cross-web resolution, media modes `(mode, speed, lpi)`, loaded cassette
//! metadata, cutter defaults, and color balance defaults.
use super::{
    models::{Vc500wRoll, display_name_for_serial, find_roll_by_cassette_type},
    xml::{
        MAX_READ_PAYLOAD_BYTES, Vc500wPrintMode, parse_f32_field, parse_i32_field, parse_u32_field,
        parse_xml_fields, split_read_response,
    },
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

const MAX_RECORDED_UNKNOWN_FIELDS: usize = 64;

/// All `<cutmode>` values parsed from `/config.xml`.
///
/// Only `Full` and `Half` are exposed for printing (`Vc500wCutMode`); `Default` and `None` are
/// decoded read-only when reported by the device configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Vc500wWireCutMode {
    Default,
    Full,
    Half,
    None,
    Unknown(String),
}

impl Vc500wWireCutMode {
    pub fn parse(raw: &str) -> Self {
        if raw.eq_ignore_ascii_case("default") {
            Self::Default
        } else if raw.eq_ignore_ascii_case("full") {
            Self::Full
        } else if raw.eq_ignore_ascii_case("half") {
            Self::Half
        } else if raw.eq_ignore_ascii_case("none") {
            Self::None
        } else {
            Self::Unknown(raw.to_owned())
        }
    }
}

/// All `<mode>` values parsed from `/config.xml` `<mediaModes>` entries.
///
/// Only `Vivid` and `Standard` (`"color"`) are exposed for printing; `Bw` (`"bw"`) is decoded
/// read-only and remains closed for printing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Vc500wWirePrintMode {
    Vivid,
    Standard,
    Bw,
    Unknown(String),
}

impl Vc500wWirePrintMode {
    pub fn parse(raw: &str) -> Self {
        if raw.eq_ignore_ascii_case("vivid") {
            Self::Vivid
        } else if raw.eq_ignore_ascii_case("color") {
            Self::Standard
        } else if raw.eq_ignore_ascii_case("bw") {
            Self::Bw
        } else {
            Self::Unknown(raw.to_owned())
        }
    }

    pub const fn as_supported_print_mode(&self) -> Option<Vc500wPrintMode> {
        match self {
            Self::Vivid => Some(Vc500wPrintMode::Vivid),
            Self::Standard => Some(Vc500wPrintMode::Standard),
            Self::Bw | Self::Unknown(_) => None,
        }
    }
}

/// One `(mode, speed, lpi)` entry read from `/config.xml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vc500wMediaModeInfo {
    pub mode: Vc500wWirePrintMode,
    pub speed: Option<u32>,
    pub lpi: Option<u32>,
}

/// Resolved printable mode parameters taken from `/config.xml` and echoed back in `<print>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vc500wResolvedMode {
    pub mode: Vc500wPrintMode,
    pub speed: u32,
    pub lpi: u32,
}

/// Loaded roll metadata read from `/config.xml`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Vc500wMediaFeature {
    pub cassette_type: Option<String>,
    pub cassette_sn: Option<String>,
    pub width_inches: Option<f32>,
    pub media_id: String,
    pub media_length_initial: Option<u32>,
    pub tape_lane_id: String,
    pub adhesive: String,
    pub topcoat: String,
}

/// Parsed fields of `/config.xml` read by the official application.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Vc500wConfig {
    pub model_name: String,
    pub serial_number: String,
    pub fw_version_number: String,
    pub wlan0_mac_address: String,
    pub crossweb_dpi: u32,
    pub max_print_size: Option<u32>,
    pub idle_off_timeout: Option<u32>,
    pub user_speed: String,
    pub tab_length_mm: Option<i32>,
    pub tracking_width_offset: Option<i32>,
    pub fullcut_trim: Option<i32>,
    pub kisscut_trim_lead: Option<i32>,
    pub kisscut_trim_trail: Option<i32>,
    pub cut_mode: Option<Vc500wWireCutMode>,
    pub brightness: Option<f32>,
    pub color_balance_red: Option<f32>,
    pub color_balance_green: Option<f32>,
    pub color_balance_blue: Option<f32>,
    pub media_feature: Vc500wMediaFeature,
    pub media_modes: Vec<Vc500wMediaModeInfo>,
    /// Extra unrecognized XML leaf element names safely skipped during parsing.
    pub unknown_elements: Vec<String>,
}

impl Vc500wConfig {
    /// Matches the loaded `<cassette_type>` against the 5 known CZ rolls.
    pub fn loaded_roll(&self) -> Option<&'static Vc500wRoll> {
        self.media_feature
            .cassette_type
            .as_deref()
            .and_then(find_roll_by_cassette_type)
    }

    /// Official display name built from the last 4 characters of `serial_number`.
    pub fn display_name(&self) -> String {
        display_name_for_serial(&self.serial_number)
    }

    /// Resolves `(mode, speed, lpi)` for a requested print mode following official application
    /// fallback rules: exact match first, otherwise the first reported entry if it is an open
    /// color mode with valid `speed` and `lpi > 0`.
    pub fn resolve_mode(&self, requested: Vc500wPrintMode) -> Result<Vc500wResolvedMode> {
        let exact = self
            .media_modes
            .iter()
            .find(|entry| entry.mode.as_supported_print_mode() == Some(requested));
        let candidate = exact.or_else(|| self.media_modes.first());
        let entry = candidate.context("设备未报告可用打印模式")?;
        let mode = entry
            .mode
            .as_supported_print_mode()
            .context("设备未报告可用打印模式")?;
        let speed = entry.speed.context("设备未报告有效打印速度")?;
        let lpi = entry
            .lpi
            .filter(|&v| v > 0)
            .context("设备未报告有效分辨率")?;
        Ok(Vc500wResolvedMode { mode, speed, lpi })
    }
}

/// Parses a complete framed `<read>` response for `/config.xml` (ACK header + separator + body).
pub fn parse_config_response(framed_bytes: &[u8]) -> Result<Vc500wConfig> {
    let frame = split_read_response(framed_bytes)?;
    parse_config_xml(frame.body)
}

/// Parses raw `/config.xml` body bytes (must have root `<config>`).
pub fn parse_config_xml(xml_bytes: &[u8]) -> Result<Vc500wConfig> {
    let fields = parse_xml_fields(xml_bytes, "config", MAX_READ_PAYLOAD_BYTES)?;
    let mut cfg = Vc500wConfig::default();
    let mut recognized_count = 0_usize;

    for field in fields {
        let mut known = true;
        let val = field.value.as_str();
        match field.name.as_str() {
            "model_name" => cfg.model_name = field.value,
            "serial_number" => cfg.serial_number = field.value,
            "fw_version_number" => cfg.fw_version_number = field.value,
            "wlan0_mac_address" => cfg.wlan0_mac_address = field.value,
            "crossweb_dpi" if !val.is_empty() => cfg.crossweb_dpi = parse_u32_field(val)?,
            "maxprintsize" if !val.is_empty() => {
                cfg.max_print_size = Some(parse_u32_field(val)?);
            }
            "idle_off_timeout" if !val.is_empty() => {
                cfg.idle_off_timeout = Some(parse_u32_field(val)?);
            }
            "user_speed" => cfg.user_speed = field.value,
            "tab_length_mm" if !val.is_empty() => {
                cfg.tab_length_mm = Some(parse_i32_field(val)?);
            }
            "tracking_width_offset" if !val.is_empty() => {
                cfg.tracking_width_offset = Some(parse_i32_field(val)?);
            }
            "fullcut_trim" if !val.is_empty() => cfg.fullcut_trim = Some(parse_i32_field(val)?),
            "kisscut_trim_lead" if !val.is_empty() => {
                cfg.kisscut_trim_lead = Some(parse_i32_field(val)?);
            }
            "kisscut_trim_trail" if !val.is_empty() => {
                cfg.kisscut_trim_trail = Some(parse_i32_field(val)?);
            }
            "cutmode" if !val.is_empty() => cfg.cut_mode = Some(Vc500wWireCutMode::parse(val)),
            "brightness" if !val.is_empty() => cfg.brightness = Some(parse_f32_field(val)?),
            "color_balance_red" if !val.is_empty() => {
                cfg.color_balance_red = Some(parse_f32_field(val)?);
            }
            "color_balance_green" if !val.is_empty() => {
                cfg.color_balance_green = Some(parse_f32_field(val)?);
            }
            "color_balance_blue" if !val.is_empty() => {
                cfg.color_balance_blue = Some(parse_f32_field(val)?);
            }
            "cassette_type" => {
                cfg.media_feature.cassette_type = (!val.is_empty()).then_some(field.value);
            }
            "cassette_sn" => {
                cfg.media_feature.cassette_sn = (!val.is_empty()).then_some(field.value);
            }
            "width_inches" if !val.is_empty() => {
                let width = parse_f32_field(val)?;
                ensure!(width >= 0.0, "设备配置响应无效");
                cfg.media_feature.width_inches = Some(width);
            }
            "media_id" => cfg.media_feature.media_id = field.value,
            "media_length_initial" if !val.is_empty() => {
                cfg.media_feature.media_length_initial = Some(parse_u32_field(val)?);
            }
            "tape_lane_id" => cfg.media_feature.tape_lane_id = field.value,
            "adhesive" => cfg.media_feature.adhesive = field.value,
            "topcoat" => cfg.media_feature.topcoat = field.value,
            "mode" if !val.is_empty() => {
                cfg.media_modes.push(Vc500wMediaModeInfo {
                    mode: Vc500wWirePrintMode::parse(val),
                    speed: None,
                    lpi: None,
                });
            }
            "speed" if !val.is_empty() => {
                let speed = parse_u32_field(val)?;
                if let Some(current) = cfg.media_modes.last_mut() {
                    current.speed = Some(speed);
                }
            }
            "lpi" if !val.is_empty() => {
                let lpi = parse_u32_field(val)?;
                if let Some(current) = cfg.media_modes.last_mut() {
                    current.lpi = Some(lpi);
                }
            }
            "crossweb_dpi"
            | "maxprintsize"
            | "idle_off_timeout"
            | "tab_length_mm"
            | "tracking_width_offset"
            | "fullcut_trim"
            | "kisscut_trim_lead"
            | "kisscut_trim_trail"
            | "cutmode"
            | "brightness"
            | "color_balance_red"
            | "color_balance_green"
            | "color_balance_blue"
            | "width_inches"
            | "media_length_initial"
            | "mode"
            | "speed"
            | "lpi" => {}
            _ => {
                known = false;
                if cfg.unknown_elements.len() < MAX_RECORDED_UNKNOWN_FIELDS {
                    cfg.unknown_elements.push(field.name);
                }
            }
        }
        if known {
            recognized_count += 1;
        }
    }

    ensure!(recognized_count > 0, "设备配置响应无效");
    Ok(cfg)
}
