//! Lightweight zero-dependency parser for Brother VC-500W (`vc-zink`) XML ACK, `/config.xml`,
//! and `/status.xml` frames.
//!
//! Used by the local agent for USB pre-check, ACK parsing, and two-phase completion polling while
//! returning untouched raw XML payloads (`<config_xml>\0<status_xml>` or `<status_xml>`) to the
//! platform for full decoding.

use crate::status::StatusParseError;

/// Exact UTF-8 request sent to read `/config.xml`.
pub const VC500W_REQUEST_CONFIG_XML: &[u8] =
    br#"<?xml version="1.0" encoding="UTF-8"?><read><path>/config.xml</path></read>"#;

/// Exact UTF-8 request sent to read `/status.xml` (includes single space before `<read>`).
pub const VC500W_REQUEST_STATUS_XML: &[u8] =
    br#"<?xml version="1.0" encoding="UTF-8"?> <read><path>/status.xml</path></read>"#;

/// Maximum accepted byte length of a `<status>...</status>` ACK envelope.
pub const VC500W_MAX_ACK_HEADER_BYTES: usize = 8 * 1024;
/// Maximum accepted byte length of an XML body returned after a `<read>` ACK.
pub const VC500W_MAX_READ_PAYLOAD_BYTES: usize = 256 * 1024;

/// Decoded `<status>` command acknowledgement header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Vc500wRawAck {
    pub code: i32,
    pub data_size: Option<usize>,
}

impl Vc500wRawAck {
    pub const fn is_ready(self) -> bool {
        self.code == 0
    }

    pub const fn is_busy(self) -> bool {
        self.code == 1
    }

    pub const fn short_error(self) -> &'static str {
        match self.code {
            0 => "就绪",
            1 => "设备忙碌",
            2 => "设备暂时不可用",
            3 => "设备拒绝执行请求",
            _ => "设备返回未知错误",
        }
    }
}

/// Summary fields extracted from `/config.xml` by the local agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vc500wRawConfig {
    pub model_name: String,
    pub serial_number: Option<String>,
    pub cassette_type: Option<String>,
}

/// Summary fields extracted from `/status.xml` by the local agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vc500wRawStatus {
    pub print_state: String,
    pub job_stage: String,
    pub job_error: String,
}

impl Vc500wRawStatus {
    /// True when the printer is idle and ready to accept a `<print>` command.
    pub fn is_ready_to_print(&self) -> bool {
        self.print_state == "IDLE"
            && matches!(self.job_stage.as_str(), "SUCCESS" | "READY FOR PRINT")
            && (self.job_error.is_empty() || self.job_error == "NONE")
    }

    /// True when active printing (`PREPARING PRINT` or `PRINTING`) is observed.
    pub fn is_active_printing(&self) -> bool {
        matches!(self.print_state.as_str(), "IDLE" | "BUSY")
            && matches!(self.job_stage.as_str(), "PREPARING PRINT" | "PRINTING")
    }

    /// True when a print dispatch has reached `SUCCESS` or `READY_FOR_CUT` without error.
    pub fn is_completed_stage(&self) -> bool {
        matches!(self.print_state.as_str(), "IDLE" | "BUSY")
            && matches!(self.job_stage.as_str(), "SUCCESS" | "READY_FOR_CUT")
    }

    /// True when the printer reverted to `READY FOR PRINT` without reaching completion.
    pub fn is_returned_ready_for_print(&self) -> bool {
        self.job_stage == "READY FOR PRINT"
    }

    /// True when pre-print is blocked by a transient busy/warming/cooling/cut-wait state.
    pub fn is_recoverable_busy(&self) -> bool {
        match self.print_state.as_str() {
            "REBOOT" | "NO_INIT" => true,
            "ERROR" => self.job_error == "SEQUENCE ERROR",
            "BUSY" => !matches!(self.job_stage.as_str(), "SUCCESS"),
            "IDLE" => matches!(
                self.job_stage.as_str(),
                "PREPARING PRINT"
                    | "PRINTING"
                    | "PREHEATING"
                    | "COOLDOWN"
                    | "READY_FOR_CUT"
                    | "CLEANING"
            ),
            _ => false,
        }
    }

    /// True when a mid-print poll observes a hardware error, power loss, missing roll, or
    /// thermal/cleaning interruption.
    pub fn is_mid_print_error(&self) -> bool {
        match self.print_state.as_str() {
            "POWEROFF" | "REBOOT" | "NO_INIT" | "ERROR" => true,
            "IDLE" => matches!(
                self.job_stage.as_str(),
                "IDLE" | "PREHEATING" | "COOLDOWN" | "CLEANING"
            ),
            "BUSY" => matches!(
                self.job_stage.as_str(),
                "PREHEATING" | "COOLDOWN" | "CLEANING"
            ),
            _ => false,
        }
    }

    /// Concise Simplified Chinese error/state label matching platform status diagnostics.
    pub fn short_error(&self) -> &'static str {
        match self.print_state.as_str() {
            "POWEROFF" => "设备已关机",
            "REBOOT" => "设备重启中",
            "NO_INIT" => "设备初始化中",
            "ERROR" => match self.job_error.as_str() {
                "NO MEDIA" => "未装标签卷",
                "JAM" => "标签卡纸",
                "EJECT JAM" => "出纸口卡纸",
                "DOOR OPEN" => "舱盖未关",
                "BAD CASSETTE" => "无法识别标签卷",
                "SEQUENCE ERROR" => "请等待当前操作完成",
                _ => "设备报错，无法打印",
            },
            "IDLE" | "BUSY" => match self.job_stage.as_str() {
                "PREHEATING" => "设备预热中",
                "COOLDOWN" => "冷却中",
                "READY_FOR_CUT" => "请滑动切刀裁切",
                "PRINTING" => "打印中",
                "PREPARING PRINT" => "正在准备打印",
                "CLEANING" => "设备清洁中",
                "IDLE" if self.print_state == "IDLE" => "未装标签卷",
                _ if self.print_state == "BUSY" => "设备忙碌",
                _ => "设备未就绪",
            },
            _ => "设备状态未知",
        }
    }
}

/// Returns whether a byte is a valid 1-byte framing separator after `</status>`.
pub const fn vc500w_is_frame_separator(byte: u8) -> bool {
    matches!(byte, 0x00 | b'\n' | b'\r' | b' ' | b'\t')
}

/// Locates the end offset right after `</status>` in `buf`.
pub fn vc500w_find_status_end(buf: &[u8]) -> Option<usize> {
    const TAG: &[u8] = b"</status>";
    buf.windows(TAG.len())
        .position(|w| w == TAG)
        .map(|pos| pos + TAG.len())
}

/// Checks whether a reported model string refers to Brother VC-500W.
pub fn vc500w_matches_model_name(reported: &str) -> bool {
    let trimmed = reported.trim();
    let bare = trimmed
        .get(..7)
        .filter(|prefix| prefix.eq_ignore_ascii_case("Brother"))
        .map_or(trimmed, |_| trimmed[7..].trim_start());
    bare.eq_ignore_ascii_case("VC-500W")
}

/// Parses a `<status>...</status>` command ACK envelope.
pub fn parse_vc500w_ack(bytes: &[u8]) -> Result<Vc500wRawAck, StatusParseError> {
    let trimmed = trim_outer_separators(bytes);
    let text = validate_utf8_xml(trimmed, VC500W_MAX_ACK_HEADER_BYTES)?;
    if !has_root_tag(text, "status") {
        return Err(StatusParseError::InvalidHeader);
    }
    let code_str = extract_xml_leaf(text, "code").ok_or(StatusParseError::InvalidHeader)?;
    let code = code_str
        .parse::<i32>()
        .map_err(|_| StatusParseError::InvalidHeader)?;
    let data_size = match extract_xml_leaf(text, "datasize") {
        Some(raw) if !raw.is_empty() => Some(
            raw.parse::<usize>()
                .map_err(|_| StatusParseError::InvalidHeader)?,
        ),
        _ => None,
    };
    Ok(Vc500wRawAck { code, data_size })
}

/// Parses summary fields (`model_name`, `serial_number`, `cassette_type`) from `/config.xml`
/// body bytes.
pub fn parse_vc500w_config_summary(bytes: &[u8]) -> Result<Vc500wRawConfig, StatusParseError> {
    let text = validate_utf8_xml(bytes, VC500W_MAX_READ_PAYLOAD_BYTES)?;
    if !has_root_tag(text, "config") {
        return Err(StatusParseError::InvalidHeader);
    }
    let model_name = extract_xml_leaf(text, "model_name")
        .unwrap_or("")
        .to_owned();
    let serial_number = extract_xml_leaf(text, "serial_number")
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let cassette_type = extract_xml_leaf(text, "cassette_type")
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    if model_name.is_empty() && cassette_type.is_none() {
        return Err(StatusParseError::InvalidHeader);
    }
    Ok(Vc500wRawConfig {
        model_name,
        serial_number,
        cassette_type,
    })
}

/// Parses summary fields (`print_state`, `print_job_stage`, `print_job_error`) from `/status.xml`.
pub fn parse_vc500w_status_summary(bytes: &[u8]) -> Result<Vc500wRawStatus, StatusParseError> {
    let text = validate_utf8_xml(bytes, VC500W_MAX_READ_PAYLOAD_BYTES)?;
    if !has_root_tag(text, "status") {
        return Err(StatusParseError::InvalidHeader);
    }
    let print_state = extract_xml_leaf(text, "print_state");
    let job_stage = extract_xml_leaf(text, "print_job_stage");
    let job_error = extract_xml_leaf(text, "print_job_error");
    if print_state.is_none() && job_stage.is_none() && job_error.is_none() {
        return Err(StatusParseError::InvalidHeader);
    }
    Ok(Vc500wRawStatus {
        print_state: print_state.unwrap_or("").to_owned(),
        job_stage: job_stage.unwrap_or("").to_owned(),
        job_error: job_error.unwrap_or("").to_owned(),
    })
}

fn trim_outer_separators(bytes: &[u8]) -> &[u8] {
    let start = bytes
        .iter()
        .position(|b| !vc500w_is_frame_separator(*b))
        .unwrap_or(bytes.len());
    let end = bytes[start..]
        .iter()
        .rposition(|b| !vc500w_is_frame_separator(*b))
        .map_or(start, |rel| start + rel + 1);
    &bytes[start..end]
}

fn validate_utf8_xml(bytes: &[u8], max_bytes: usize) -> Result<&str, StatusParseError> {
    if bytes.is_empty() || bytes.len() > max_bytes {
        return Err(StatusParseError::InvalidLength);
    }
    if bytes.contains(&0x00) {
        return Err(StatusParseError::InvalidHeader);
    }
    std::str::from_utf8(bytes).map_err(|_| StatusParseError::InvalidHeader)
}

fn has_root_tag(text: &str, root: &str) -> bool {
    let close = format!("</{root}>");
    if !text.contains(&close) {
        return false;
    }
    let open = format!("<{root}");
    let mut rest = text;
    while let Some(pos) = rest.find(&open) {
        let after = &rest[pos + open.len()..];
        if after
            .as_bytes()
            .first()
            .is_some_and(|&b| b == b'>' || b.is_ascii_whitespace())
        {
            return true;
        }
        rest = after;
    }
    false
}

fn extract_xml_leaf<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut search = text;
    while let Some(pos) = search.find(&open) {
        let after_name = &search[pos + open.len()..];
        let &next = after_name.as_bytes().first()?;
        if next != b'>' && next != b'/' && !next.is_ascii_whitespace() {
            search = after_name;
            continue;
        }
        let gt_pos = after_name.find('>')?;
        let tag_tail = after_name[..gt_pos].trim_end();
        if tag_tail.ends_with('/') {
            return Some("");
        }
        let body = &after_name[gt_pos + 1..];
        let end_pos = body.find(&close)?;
        return Some(body[..end_pos].trim());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vc500w_ack_config_and_status_summaries() {
        let ack = parse_vc500w_ack(
            b"\0<?xml version=\"1.0\"?><status><code>0</code><datasize>128</datasize></status>\n",
        )
        .unwrap();
        assert!(ack.is_ready());
        assert_eq!(ack.data_size, Some(128));

        let busy = parse_vc500w_ack(b"<status><code>1</code></status>").unwrap();
        assert!(busy.is_busy());
        assert_eq!(busy.data_size, None);

        let cfg = parse_vc500w_config_summary(
            br#"<?xml version="1.0"?><config><model_name>Brother VC-500W</model_name><serial_number>SIM000123456</serial_number><cassette_type>2</cassette_type></config>"#,
        )
        .unwrap();
        assert!(vc500w_matches_model_name(&cfg.model_name));
        assert_eq!(cfg.serial_number.as_deref(), Some("SIM000123456"));
        assert_eq!(cfg.cassette_type.as_deref(), Some("2"));

        let empty_cfg = parse_vc500w_config_summary(
            br#"<config><model_name>VC-500W</model_name><serial_number/><cassette_type/></config>"#,
        )
        .unwrap();
        assert!(vc500w_matches_model_name(&empty_cfg.model_name));
        assert_eq!(empty_cfg.serial_number, None);
        assert_eq!(empty_cfg.cassette_type, None);

        let ready = parse_vc500w_status_summary(
            br#"<status><print_state>IDLE</print_state><print_job_stage>READY FOR PRINT</print_job_stage><print_job_error>NONE</print_job_error></status>"#,
        )
        .unwrap();
        assert!(ready.is_ready_to_print());
        assert!(!ready.is_mid_print_error());

        let printing = parse_vc500w_status_summary(
            br#"<status><print_state>BUSY</print_state><print_job_stage>PRINTING</print_job_stage><print_job_error>NONE</print_job_error></status>"#,
        )
        .unwrap();
        assert!(printing.is_active_printing());
        assert!(printing.is_recoverable_busy());
        assert!(!printing.is_mid_print_error());

        let door = parse_vc500w_status_summary(
            br#"<status><print_state>ERROR</print_state><print_job_stage>IDLE</print_job_stage><print_job_error>DOOR OPEN</print_job_error></status>"#,
        )
        .unwrap();
        assert!(door.is_mid_print_error());
        assert_eq!(door.short_error(), "舱盖未关");

        assert!(parse_vc500w_ack(b"<other><code>0</code></other>").is_err());
        assert!(parse_vc500w_status_summary(b"<status>\0</status>").is_err());
    }
}
