//! XML command generation and bounded response framing/parsing for Brother VC-500W over TCP 9100.
//!
//! Only the commands actually transmitted by the official application for status/config queries
//! and `rawrgb` printing are generated here. Unexposed modes (`bw`), unexposed cut modes
//! (`none`/`default`), the unused JPEG+autofit branch, and device-mutating `<write>` operations
//! (Wi-Fi provisioning and firmware upload) are intentionally omitted.
use super::models::{
    VC500W_ADJUSTMENT_DIVISOR, VC500W_MAX_ADJUSTMENT_STEP, VC500W_MIN_ADJUSTMENT_STEP,
};
use anyhow::{Context, Result, bail, ensure};
use quick_xml::{Reader, events::Event};
use serde::{Deserialize, Serialize};

/// Exact 75-byte UTF-8 request sent by the official application to read `/config.xml`.
pub const REQUEST_CONFIG_XML: &[u8] =
    br#"<?xml version="1.0" encoding="UTF-8"?><read><path>/config.xml</path></read>"#;

/// Exact 76-byte UTF-8 request sent by the official application to read `/status.xml`.
/// Note the single literal space between `?>` and `<read>` matching official application behavior.
pub const REQUEST_STATUS_XML: &[u8] =
    br#"<?xml version="1.0" encoding="UTF-8"?> <read><path>/status.xml</path></read>"#;

/// Maximum accepted byte length of a `<status>...</status>` command ACK envelope.
pub const MAX_ACK_HEADER_BYTES: usize = 8 * 1024;
/// Maximum accepted byte length of an XML body following a `<read>` ACK (`<datasize>`).
pub const MAX_READ_PAYLOAD_BYTES: usize = 256 * 1024;
/// Maximum XML element nesting depth allowed while parsing device responses.
pub const MAX_XML_DEPTH: usize = 16;
/// Maximum XML events processed per document to prevent CPU exhaustion on malformed replies.
pub const MAX_XML_EVENTS: usize = 4_096;

/// Wire print quality modes exposed by the official application UI.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Vc500wPrintMode {
    /// Vivid color mode (`<mode>vivid</mode>`), default in the official application.
    #[default]
    Vivid,
    /// Standard / high-speed color mode (`<mode>color</mode>`).
    Standard,
}

impl Vc500wPrintMode {
    /// Wire value emitted inside `<mode>...</mode>`.
    pub const fn wire_value(self) -> &'static str {
        match self {
            Self::Vivid => "vivid",
            Self::Standard => "color",
        }
    }
}

/// Wire cut modes exposed by the official application UI.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Vc500wCutMode {
    /// Automatic full cut after printing (`<cutmode>full</cutmode>`), default in official UI.
    #[default]
    Full,
    /// Half cut / manual swipe-to-cut (`<cutmode>half</cutmode>`).
    Half,
}

impl Vc500wCutMode {
    /// Wire value emitted inside `<cutmode>...</cutmode>`.
    pub const fn wire_value(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Half => "half",
        }
    }
}

/// Parameters required to build one `<print>` XML control frame for `rawrgb` printing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Vc500wPrintCommandParams {
    pub mode: Vc500wPrintMode,
    /// Motor speed code taken directly from `/config.xml` for `mode`.
    pub speed: u32,
    /// Feed-direction lines per inch taken directly from `/config.xml` for `mode`.
    pub lpi: u32,
    /// Target cross-web pixel width (> 0).
    pub width: u32,
    /// Target feed-direction pixel height (> 0).
    pub height: u32,
    /// Exact payload length in bytes; must equal `width * height * 3`.
    pub data_size: usize,
    /// Effective cut mode for this physical label (non-last labels must pass `Half`).
    pub cut_mode: Vc500wCutMode,
    /// Brightness step in `-3..=3`.
    pub brightness_step: i8,
    /// Red balance step in `-3..=3`.
    pub red_step: i8,
    /// Green balance step in `-3..=3`.
    pub green_step: i8,
    /// Blue balance step in `-3..=3`.
    pub blue_step: i8,
}

/// Converts a UI adjustment step (`-3..=+3`) to the exact floating-point value (`step / 6.0`).
pub fn adjustment_step_to_wire_float(step: i8) -> Result<f32> {
    ensure!(
        (VC500W_MIN_ADJUSTMENT_STEP..=VC500W_MAX_ADJUSTMENT_STEP).contains(&step),
        "调节挡位须在 -3 到 3 之间"
    );
    Ok(f32::from(step) / VC500W_ADJUSTMENT_DIVISOR)
}

/// Formats a UI adjustment step (`-3..=+3`) using fixed ASCII decimal representation matching
/// the official application's two-decimal format without trailing zeros (`#.##`).
pub fn format_adjustment_step(step: i8) -> Result<&'static str> {
    match step {
        -3 => Ok("-0.5"),
        -2 => Ok("-0.33"),
        -1 => Ok("-0.17"),
        0 => Ok("0"),
        1 => Ok("0.17"),
        2 => Ok("0.33"),
        3 => Ok("0.5"),
        _ => bail!("调节挡位须在 -3 到 3 之间"),
    }
}

/// Builds the exact UTF-8 `/config.xml` read command bytes.
pub const fn build_read_config_command() -> &'static [u8] {
    REQUEST_CONFIG_XML
}

/// Builds the exact UTF-8 `/status.xml` read command bytes.
pub const fn build_read_status_command() -> &'static [u8] {
    REQUEST_STATUS_XML
}

/// Builds one `<print>` control XML string following the exact official tag order, line breaks,
/// ASCII formatting, and absence of a trailing newline after `</print>`.
pub fn build_print_command(params: &Vc500wPrintCommandParams) -> Result<String> {
    ensure!(params.width > 0 && params.height > 0, "图像尺寸无效");
    ensure!(params.lpi > 0, "设备未报告有效分辨率");
    let expected_bytes = usize::try_from(params.width)
        .ok()
        .and_then(|w| {
            usize::try_from(params.height)
                .ok()
                .and_then(|h| w.checked_mul(h))
        })
        .and_then(|px| px.checked_mul(3))
        .context("图像体积超出限制")?;
    ensure!(
        params.data_size > 0 && params.data_size == expected_bytes,
        "图像数据长度不符"
    );
    let brightness = format_adjustment_step(params.brightness_step)?;
    let red = format_adjustment_step(params.red_step)?;
    let green = format_adjustment_step(params.green_step)?;
    let blue = format_adjustment_step(params.blue_step)?;

    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <print>\n\
         <mode>{}</mode>\n\
         <speed>{}</speed>\n\
         <lpi>{}</lpi>\n\
         <width>{}</width>\n\
         <height>{}</height>\n\
         <dataformat>rawrgb</dataformat>\n\
         <datasize>{}</datasize>\n\
         <cutmode>{}</cutmode>\n\
         <brightness>{}</brightness>\n\
         <color_balance_red>{}</color_balance_red>\n\
         <color_balance_green>{}</color_balance_green>\n\
         <color_balance_blue>{}</color_balance_blue>\n\
         </print>",
        params.mode.wire_value(),
        params.speed,
        params.lpi,
        params.width,
        params.height,
        params.data_size,
        params.cut_mode.wire_value(),
        brightness,
        red,
        green,
        blue,
    ))
}

/// Decoded command acknowledgement code from `<status><code>...</code></status>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Vc500wAckCode {
    /// `0` — Command accepted / ready.
    Ready,
    /// `1` — Device busy; retryable on `<print>` header ACK.
    Busy,
    /// `2` — Temporary error.
    TemporaryError,
    /// `3` — Permanent error (on print ACK, official app checks `/config.xml` for missing roll).
    PermanentError,
    /// `4` or any unrecognized integer code.
    OtherError(i32),
}

impl Vc500wAckCode {
    pub const fn from_raw(code: i32) -> Self {
        match code {
            0 => Self::Ready,
            1 => Self::Busy,
            2 => Self::TemporaryError,
            3 => Self::PermanentError,
            other => Self::OtherError(other),
        }
    }

    pub const fn raw_code(self) -> i32 {
        match self {
            Self::Ready => 0,
            Self::Busy => 1,
            Self::TemporaryError => 2,
            Self::PermanentError => 3,
            Self::OtherError(code) => code,
        }
    }

    pub const fn is_ready(self) -> bool {
        matches!(self, Self::Ready)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Ready => "就绪",
            Self::Busy => "设备忙碌",
            Self::TemporaryError => "设备暂时不可用",
            Self::PermanentError => "设备拒绝执行请求",
            Self::OtherError(_) => "设备返回未知错误",
        }
    }
}

/// Parsed `<status>` acknowledgement header returned after `<read>` or `<print>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vc500wAck {
    pub code: Vc500wAckCode,
    pub comment: Option<String>,
    pub data_size: Option<usize>,
}

/// Framed `<read>` response split into its `<status>` ACK header, 1-byte separator, and XML body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vc500wReadFrame<'a> {
    pub ack: Vc500wAck,
    pub separator: u8,
    pub body: &'a [u8],
}

/// One parsed `(element_name, trimmed_text)` pair extracted from a well-formed XML document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct XmlField {
    pub name: String,
    pub value: String,
}

/// Returns whether a byte is an acceptable 1-byte framing separator between `</status>` and a
/// `<read>` XML payload (NUL `0x00` or ASCII whitespace).
pub const fn is_frame_separator(byte: u8) -> bool {
    matches!(byte, 0x00 | b'\n' | b'\r' | b' ' | b'\t')
}

/// Validates that raw bytes are valid UTF-8 and contain only legal XML 1.0 text characters
/// (rejects NUL, illegal C0 control codes, DEL, and Unicode non-characters).
pub fn validate_xml_text_bytes(bytes: &[u8], max_bytes: usize) -> Result<&str> {
    ensure!(!bytes.is_empty(), "设备响应不完整");
    ensure!(bytes.len() <= max_bytes, "设备响应超出长度限制");
    let text = std::str::from_utf8(bytes).map_err(|_| anyhow::anyhow!("设备响应包含非法字符"))?;
    for ch in text.chars() {
        ensure!(is_legal_xml_char(ch), "设备响应包含非法字符");
    }
    Ok(text)
}

const fn is_legal_xml_char(ch: char) -> bool {
    matches!(
        ch,
        '\t' | '\n' | '\r' | '\u{0020}'..='\u{007E}' | '\u{0080}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}'
    )
}

/// Parses a single XML document strictly, requiring `expected_root` as its sole root element,
/// enforcing depth/event limits, rejecting DTD/PI/illegal characters/unclosed tags, and returning
/// all non-empty leaf `(element, text)` entries in document order.
pub(crate) fn parse_xml_fields(
    bytes: &[u8],
    expected_root: &str,
    max_bytes: usize,
) -> Result<Vec<XmlField>> {
    let text = validate_xml_text_bytes(bytes, max_bytes)?;
    let mut reader = Reader::from_str(text);
    reader.config_mut().check_end_names = true;
    reader.config_mut().allow_unmatched_ends = false;

    let mut stack: Vec<(String, bool)> = Vec::new();
    let mut current_text = String::new();
    let mut fields = Vec::new();
    let mut root_seen = false;
    let mut events = 0_usize;

    loop {
        events += 1;
        ensure!(events <= MAX_XML_EVENTS, "设备响应超出长度限制");
        let event = reader
            .read_event()
            .map_err(|_| anyhow::anyhow!("设备响应格式异常"))?;
        match event {
            Event::Decl(_) | Event::Comment(_) => {}
            Event::DocType(_) | Event::PI(_) => bail!("设备响应包含非法字符"),
            Event::Start(start) => {
                let name = decode_tag_name(start.name().as_ref())?;
                if let Some(parent) = stack.last_mut() {
                    parent.1 = true;
                } else {
                    ensure!(!root_seen, "设备响应格式异常");
                    ensure!(name == expected_root, "设备响应包含未知元素");
                    root_seen = true;
                }
                ensure!(stack.len() < MAX_XML_DEPTH, "设备响应格式异常");
                stack.push((name, false));
                current_text.clear();
            }
            Event::Empty(empty) => {
                let name = decode_tag_name(empty.name().as_ref())?;
                if let Some(parent) = stack.last_mut() {
                    parent.1 = true;
                    ensure!(stack.len() < MAX_XML_DEPTH, "设备响应格式异常");
                    fields.push(XmlField {
                        name,
                        value: String::new(),
                    });
                } else {
                    ensure!(!root_seen, "设备响应格式异常");
                    ensure!(name == expected_root, "设备响应包含未知元素");
                    root_seen = true;
                }
            }
            Event::End(end) => {
                let end_name = decode_tag_name(end.name().as_ref())?;
                let Some((open_name, has_child)) = stack.pop() else {
                    bail!("设备响应格式异常");
                };
                ensure!(open_name == end_name, "设备响应格式异常");
                if !has_child && !stack.is_empty() {
                    fields.push(XmlField {
                        name: open_name,
                        value: current_text.trim().to_owned(),
                    });
                }
                current_text.clear();
            }
            Event::Text(value) => {
                let content = value.xml10_content();
                if stack.is_empty() {
                    ensure!(content.trim().is_empty(), "设备响应格式异常");
                } else {
                    current_text.push_str(content.as_ref());
                }
            }
            Event::CData(cdata) => {
                ensure!(!stack.is_empty(), "设备响应格式异常");
                let s: &str = cdata.as_ref();
                for ch in s.chars() {
                    ensure!(is_legal_xml_char(ch), "设备响应包含非法字符");
                }
                current_text.push_str(s);
            }
            Event::GeneralRef(entity) => {
                ensure!(!stack.is_empty(), "设备响应格式异常");
                if let Some(ch) = entity
                    .resolve_char_ref()
                    .map_err(|_| anyhow::anyhow!("设备响应包含非法字符"))?
                {
                    ensure!(is_legal_xml_char(ch), "设备响应包含非法字符");
                    current_text.push(ch);
                } else if let Some(resolved) =
                    quick_xml::escape::resolve_predefined_entity(entity.as_ref())
                {
                    current_text.push_str(resolved);
                } else {
                    bail!("设备响应包含非法字符");
                }
            }
            Event::Eof => break,
        }
    }

    ensure!(root_seen && stack.is_empty(), "设备响应不完整");
    Ok(fields)
}

fn decode_tag_name(raw: &str) -> Result<String> {
    ensure!(!raw.is_empty(), "设备响应格式异常");
    Ok(raw.to_owned())
}

pub(crate) fn parse_u32_field(raw: &str) -> Result<u32> {
    raw.parse::<u32>()
        .map_err(|_| anyhow::anyhow!("设备响应格式异常"))
}

pub(crate) fn parse_i32_field(raw: &str) -> Result<i32> {
    raw.parse::<i32>()
        .map_err(|_| anyhow::anyhow!("设备响应格式异常"))
}

pub(crate) fn parse_f32_field(raw: &str) -> Result<f32> {
    let parsed = raw
        .parse::<f32>()
        .map_err(|_| anyhow::anyhow!("设备响应格式异常"))?;
    ensure!(parsed.is_finite(), "设备响应格式异常");
    Ok(parsed)
}

/// Parses a `<status>` ACK XML envelope (`<code>`, optional `<comment>`, optional `<datasize>`).
///
/// Rejects unknown root elements, unknown child elements, missing/non-integer `<code>`,
/// invalid `<datasize>`, illegal characters, truncation, and oversized inputs.
pub fn parse_ack_xml(bytes: &[u8]) -> Result<Vc500wAck> {
    // Allow optional leading/trailing framing NUL/whitespace around a single standalone ACK frame,
    // while strictly forbidding NUL or control chars inside the XML itself.
    let trimmed = trim_outer_frame_bytes(bytes);
    let fields = parse_xml_fields(trimmed, "status", MAX_ACK_HEADER_BYTES)?;
    let mut code: Option<Vc500wAckCode> = None;
    let mut comment: Option<String> = None;
    let mut data_size: Option<usize> = None;

    for field in fields {
        match field.name.as_str() {
            "code" => {
                ensure!(code.is_none(), "设备响应格式异常");
                let raw = field
                    .value
                    .parse::<i32>()
                    .map_err(|_| anyhow::anyhow!("设备响应格式异常"))?;
                code = Some(Vc500wAckCode::from_raw(raw));
            }
            "comment" => {
                ensure!(comment.is_none(), "设备响应格式异常");
                if !field.value.is_empty() {
                    comment = Some(field.value);
                }
            }
            "datasize" => {
                ensure!(data_size.is_none(), "设备响应格式异常");
                let parsed = field
                    .value
                    .parse::<usize>()
                    .map_err(|_| anyhow::anyhow!("设备响应格式异常"))?;
                data_size = Some(parsed);
            }
            _ => bail!("设备响应包含未知元素"),
        }
    }

    let code = code.context("设备响应缺少状态码")?;
    Ok(Vc500wAck {
        code,
        comment,
        data_size,
    })
}

/// Locates the end offset (byte index right after `</status>`) in `buf` if present.
pub(crate) fn find_status_end(buf: &[u8]) -> Option<usize> {
    const TAG: &[u8] = b"</status>";
    buf.windows(TAG.len())
        .position(|window| window == TAG)
        .map(|pos| pos + TAG.len())
}

/// Splits a complete `<read>` response buffer into its `<status>` ACK header, the 1-byte
/// separator following `</status>`, and the exact `datasize`-byte XML payload.
///
/// Rejects:
/// - Missing or oversized `<status>...</status>` header
/// - Non-zero ACK `<code>` (returns error carrying the device ACK reason)
/// - Missing, zero, or oversized `<datasize>`
/// - Missing or invalid separator byte
/// - Truncated payload (`available < datasize`) or unexpected non-framing trailing bytes
pub fn split_read_response(bytes: &[u8]) -> Result<Vc500wReadFrame<'_>> {
    ensure!(!bytes.is_empty(), "设备响应不完整");
    let header_end = find_status_end(bytes).ok_or_else(|| {
        if bytes.len() > MAX_ACK_HEADER_BYTES {
            anyhow::anyhow!("设备响应超出长度限制")
        } else {
            anyhow::anyhow!("设备响应不完整")
        }
    })?;
    ensure!(header_end <= MAX_ACK_HEADER_BYTES, "设备响应超出长度限制");

    let ack = parse_ack_xml(&bytes[..header_end])?;
    ensure!(ack.code.is_ready(), "{}", ack.code.label());

    let data_size = ack.data_size.context("设备响应缺少数据长度")?;
    ensure!(data_size > 0, "设备响应数据长度无效");
    ensure!(data_size <= MAX_READ_PAYLOAD_BYTES, "设备响应超出长度限制");

    let rest = &bytes[header_end..];
    ensure!(!rest.is_empty(), "设备响应不完整");
    let separator = rest[0];
    ensure!(is_frame_separator(separator), "设备响应格式异常");

    let payload_and_tail = &rest[1..];
    ensure!(payload_and_tail.len() >= data_size, "设备响应不完整");
    let body = &payload_and_tail[..data_size];
    let tail = &payload_and_tail[data_size..];
    ensure!(
        tail.iter().all(|b| is_frame_separator(*b)),
        "设备响应长度与正文不符"
    );

    Ok(Vc500wReadFrame {
        ack,
        separator,
        body,
    })
}

fn trim_outer_frame_bytes(bytes: &[u8]) -> &[u8] {
    let start = bytes
        .iter()
        .position(|b| !is_frame_separator(*b))
        .unwrap_or(bytes.len());
    let end = bytes[start..]
        .iter()
        .rposition(|b| !is_frame_separator(*b))
        .map_or(start, |rel| start + rel + 1);
    &bytes[start..end]
}
