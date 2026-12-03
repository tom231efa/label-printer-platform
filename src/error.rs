use crate::{
    agent::concurrency::AgentBusyError,
    models,
    protocol::{
        device_state::PrintFailure,
        epson::{FeedError, SettingsError},
    },
};
use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;
use std::io::ErrorKind;

/// Explicit whitelist of non-error ASCII tokens permitted inside user-facing Chinese messages.
/// Model names and manufacturer names from `crate::models::all()` are additionally permitted.
const ALLOWED_ASCII_TOKENS: &[&str] = &[
    "mm",
    "cm",
    "m",
    "MB",
    "KB",
    "dpi",
    "IP",
    "IPP",
    "IPPS",
    "RAW",
    "USB",
    "BT",
    "BLE",
    "Wi-Fi",
    "SSID",
    "PIN",
    "URL",
    "PDF",
    "PNG",
    "JPEG",
    "JPG",
    "CSV",
    "XLS",
    "XLSX",
    "LBX",
    "JSON",
    "RGB",
    "PVC",
    "PET",
    "RFID",
    "ZINK",
    "DK",
    "TZe",
    "FLe",
    "HS",
    "SL",
    "QR",
    "ITF",
    "NW-7",
    "EAN",
    "UPC",
    "GS1",
    "GTIN",
    "PDF417",
    "AI",
    "HRI",
    "Brother",
    "Epson",
    "EPSON",
    "K-Sun",
    "P-touch",
    "LabelWorks",
    "WebSocket",
    "HTTP",
    "HTTPS",
    "ipp",
    "ipps",
    "Code",
    "DataBar",
    "Limited",
    "Micro",
    "Model",
    "MaxiCode",
    "MicroPDF417",
    "rMQR",
    "Shift_JIS",
    "ISO-8859-1",
    "Mod-43",
    "Mod-10",
    "Mod-16",
];

fn is_whitelisted_ascii_token(token: &str) -> bool {
    if ALLOWED_ASCII_TOKENS.contains(&token) {
        return true;
    }
    models::all().iter().any(|model| {
        model.name.eq_ignore_ascii_case(token) || model.manufacturer.eq_ignore_ascii_case(token)
    })
}

/// Codes rather than prose: a token carrying a digit (`0F`, `24mm`, `DK-22205`), an all-capitals
/// abbreviation, or at most two letters. Foreign prose is made of longer lower-case words.
fn is_code_like(token: &str) -> bool {
    let letters = token.bytes().filter(u8::is_ascii_alphabetic).count();
    letters <= 2
        || token.bytes().any(|b| b.is_ascii_digit())
        || !token.bytes().any(|b| b.is_ascii_lowercase())
}

/// Returns `true` when `text` contains a standalone `0x...` hexadecimal literal.
fn has_hex_literal(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i + 2 < bytes.len() {
        if bytes[i] == b'0'
            && (bytes[i + 1] == b'x' || bytes[i + 1] == b'X')
            && bytes[i + 2].is_ascii_hexdigit()
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
        {
            return true;
        }
        i += 1;
    }
    false
}

/// Returns `true` when `text` contains a numeric HTTP or status code (e.g. `异常状态 503`, `HTTP 503`,
/// `HTTP/1.1 302`, `status 503`) that must not leak into operator-facing messages.
fn has_http_or_status_number(text: &str) -> bool {
    if let Some((_, rest)) = text.split_once("异常状态") {
        let rest = rest.trim_start_matches(|c: char| {
            c.is_whitespace() || matches!(c, ':' | '：' | '(' | '（')
        });
        if rest.as_bytes().first().is_some_and(u8::is_ascii_digit) {
            return true;
        }
    }
    let lower = text.to_ascii_lowercase();
    for prefix in ["http/", "http ", "https ", "status ", "status:"] {
        let mut slice = lower.as_str();
        while let Some(pos) = slice.find(prefix) {
            let after = &slice[pos + prefix.len()..];
            let after = if prefix == "http/" {
                after
                    .trim_start_matches(|c: char| c.is_ascii_digit() || c == '.')
                    .trim_start()
            } else {
                after.trim_start()
            };
            let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
            if digits.len() == 3
                && let Ok(code) = digits.parse::<u16>()
                && (100..=599).contains(&code)
            {
                return true;
            }
            slice = after;
        }
    }
    false
}

/// Returns `true` when `text` contains raw protocol/OS status codes, error codes, or hex literals
/// that belong in backend logs rather than operator-facing UI copy.
fn contains_technical_code(text: &str) -> bool {
    if has_hex_literal(text) || has_http_or_status_number(text) {
        return true;
    }
    let lower = text.to_ascii_lowercase();
    if lower.contains("os error")
        || lower.contains("code=")
        || lower.contains("rc=")
        || lower.contains("errno")
        || lower.contains("status=")
        || lower.contains("hr=")
        || lower.contains("hresult")
    {
        return true;
    }
    text.contains("错误码")
        || text.contains("状态码")
        || text.contains("原因码")
        || text.contains("返回码")
        || text.contains("未知状态类型")
}

/// Returns `Some(trimmed)` only when `text` is a clean user-facing Chinese message that contains
/// no technical error/status codes, hex literals, or ASCII prose outside whitelisted terms.
pub fn clean_user_text(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty()
        || !trimmed
            .chars()
            .any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c))
    {
        return None;
    }
    if contains_technical_code(trimmed) {
        return None;
    }
    let bytes = trimmed.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphanumeric() {
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-' || bytes[i] == b'_')
            {
                i += 1;
            }
            let slice = &trimmed[start..i];
            if slice.bytes().any(|b| b.is_ascii_alphabetic()) {
                let is_scheme = matches!(slice, "http" | "https" | "ipp" | "ipps")
                    && trimmed[i..].starts_with("://");
                if !is_scheme && !is_code_like(slice) && !is_whitelisted_ascii_token(slice) {
                    return None;
                }
            }
        } else {
            i += 1;
        }
    }
    Some(trimmed.to_owned())
}

/// Maps raw technical/English or code-bearing error text into a short Simplified Chinese label.
pub fn classify_raw_text(text: &str) -> &'static str {
    let lower = text.to_ascii_lowercase();
    if text.contains("未知状态类型") || text.contains("未知状态") {
        return "未知状态";
    }
    if text.contains("无线认证失败") || text.contains("认证失败") {
        return "无线认证失败";
    }
    if lower.contains("timed out")
        || lower.contains("timeout")
        || lower.contains("deadline has elapsed")
        || text.contains("超时")
    {
        return "设备响应超时";
    }
    if lower.contains("unexpected eof")
        || lower.contains("early eof")
        || text.contains("连接已中断")
        || text.contains("连接中断")
    {
        return "设备连接中断";
    }
    if lower.contains("connection refused")
        || lower.contains("connection reset")
        || lower.contains("connection aborted")
        || lower.contains("network is unreachable")
        || lower.contains("host is unreachable")
        || lower.contains("broken pipe")
        || lower.contains("not connected")
        || text.contains("无法连接")
        || text.contains("连接失败")
        || text.contains("连接已断开")
        || text.contains("连接已终止")
    {
        return "无法连接设备";
    }
    if lower.contains("permission denied") || text.contains("无权访问") {
        return "无权访问设备";
    }
    if text.contains("设备拒绝请求") {
        return "设备拒绝请求";
    }
    if text.contains("设备响应缺少状态码")
        || text.contains("设备返回异常状态")
        || has_http_or_status_number(text)
    {
        return "设备返回异常";
    }
    if text.contains("网段") {
        return "网段格式不对";
    }
    "操作失败，请稍后重试"
}

/// Single source of truth for normalizing direct-connect and agent failure text before it reaches
/// job details, recovery responses, printer `last_error`, or API responses. Raw/technical strings
/// containing hex or status/error codes are logged to stderr and replaced with concise Chinese.
pub fn normalize_user_reason(raw: &str, context: &str, fallback: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return fallback.to_owned();
    }
    if let Some(clean) = clean_user_text(trimmed) {
        return clean;
    }
    eprintln!("{context}: raw failure reason normalized: {trimmed}");
    let mapped = classify_raw_text(trimmed);
    if mapped != "操作失败，请稍后重试" {
        return mapped.to_owned();
    }
    fallback.to_owned()
}

fn classify_error(error: &anyhow::Error, extra_text: Option<&str>) -> &'static str {
    for cause in error.chain() {
        if cause.is::<tokio::time::error::Elapsed>() {
            return "设备响应超时";
        }
        if let Some(io) = cause.downcast_ref::<std::io::Error>() {
            return match io.kind() {
                ErrorKind::TimedOut => "设备响应超时",
                ErrorKind::ConnectionRefused
                | ErrorKind::ConnectionReset
                | ErrorKind::ConnectionAborted
                | ErrorKind::NotConnected
                | ErrorKind::BrokenPipe
                | ErrorKind::HostUnreachable
                | ErrorKind::NetworkUnreachable
                | ErrorKind::AddrNotAvailable => "无法连接设备",
                ErrorKind::UnexpectedEof => "设备连接中断",
                ErrorKind::PermissionDenied => "无权访问设备",
                _ => "设备通信失败",
            };
        }
        if let Some(http) = cause.downcast_ref::<reqwest::Error>() {
            return if http.is_timeout() {
                "设备响应超时"
            } else if http.is_connect() {
                "无法连接设备"
            } else if http.status().is_some() {
                "设备返回异常"
            } else {
                "无法连接设备"
            };
        }
        if cause.is::<std::net::AddrParseError>() {
            return "设备地址格式错误";
        }
        if cause.is::<std::num::ParseIntError>() || cause.is::<std::num::ParseFloatError>() {
            return "参数格式无效";
        }
        if cause.is::<serde_json::Error>() {
            return "数据格式无效";
        }
        if cause.is::<rusqlite::Error>() {
            return "系统内部错误，请稍后重试";
        }
        if cause.is::<tokio::task::JoinError>() {
            return "操作异常中断";
        }
    }
    if let Some(raw) = extra_text {
        return classify_raw_text(raw);
    }
    classify_raw_text(&format!("{error:#}"))
}

/// Converts any internal error chain into a single concise Simplified Chinese message suitable
/// for API responses, printer `last_error`, job details, and user-facing audit records.
pub fn user_message(error: &anyhow::Error) -> String {
    if let Some(failure) = PrintFailure::find(error) {
        return match failure {
            PrintFailure::PreStart { message, .. } => normalize_user_reason(
                message,
                "print_pre_start",
                classify_error(error, Some(message)),
            ),
            PrintFailure::Uncertain {
                message,
                confirmed_pages,
                total_pages,
                ..
            } => {
                let reason = normalize_user_reason(
                    message,
                    "print_uncertain",
                    classify_error(error, Some(message)),
                );
                if *total_pages > 0 {
                    format!("打印中断（{reason}），已完 {confirmed_pages}/{total_pages} 张")
                } else {
                    format!("打印中断（{reason}），请现场核对")
                }
            }
        };
    }
    for cause in error.chain() {
        if cause.is::<AgentBusyError>() {
            return "代理繁忙".to_owned();
        }
        if let Some(feed) = cause.downcast_ref::<FeedError>() {
            return match feed {
                FeedError::CutProhibited(reason) => {
                    clean_user_text(reason).unwrap_or_else(|| "当前耗材不支持裁切".to_owned())
                }
                FeedError::Device(inner) => user_message(inner),
            };
        }
        if let Some(settings) = cause.downcast_ref::<SettingsError>() {
            return match settings {
                SettingsError::Unsupported(reason) | SettingsError::InvalidValue(reason) => {
                    clean_user_text(reason).unwrap_or_else(|| "参数无效".to_owned())
                }
                SettingsError::Device(inner) => user_message(inner),
                SettingsError::WriteFailed {
                    completed,
                    failed,
                    error: inner,
                    ..
                } => {
                    let reason = user_message(inner);
                    if completed.is_empty() {
                        reason
                    } else {
                        let done: Vec<String> = completed
                            .iter()
                            .map(|item| format!("{}={}", item.setting.label(), item.value))
                            .collect();
                        format!(
                            "已写入 {}，写入 {} 失败：{reason}，请刷新确认",
                            done.join("、"),
                            failed.label()
                        )
                    }
                }
            };
        }
    }
    for cause in error.chain() {
        let text = cause.to_string();
        if let Some(clean) = clean_user_text(&text) {
            return clean;
        }
    }
    classify_error(error, None).to_owned()
}

/// Logs the full error chain to stderr and returns its concise Simplified Chinese user message.
pub fn log_user_message(context: &str, error: &anyhow::Error) -> String {
    eprintln!("{context}: {error:#}");
    user_message(error)
}

/// Positional `(status, message)` pair exposed via `Deref` so existing `.0`/`.1` readers keep working.
pub struct AppErrorParts(pub StatusCode, pub String);

pub struct AppError {
    parts: AppErrorParts,
    category: Option<&'static str>,
}

impl std::ops::Deref for AppError {
    type Target = AppErrorParts;

    fn deref(&self) -> &Self::Target {
        &self.parts
    }
}

/// Tuple-style constructor preserved for call sites that do not supply an explicit category.
#[allow(non_snake_case)]
pub fn AppError(status: StatusCode, message: String) -> AppError {
    AppError {
        parts: AppErrorParts(status, message),
        category: None,
    }
}

impl AppError {
    pub fn with_category(
        status: StatusCode,
        message: impl Into<String>,
        category: &'static str,
    ) -> Self {
        Self {
            parts: AppErrorParts(status, message.into()),
            category: Some(category),
        }
    }
    pub fn bad(message: impl Into<String>) -> Self {
        AppError(StatusCode::BAD_REQUEST, message.into())
    }
    pub fn bad_err(context: &str, error: anyhow::Error) -> Self {
        Self::bad(log_user_message(context, &error))
    }
    pub fn conflict(message: impl Into<String>) -> Self {
        AppError(StatusCode::CONFLICT, message.into())
    }
    pub fn conflict_err(context: &str, error: anyhow::Error) -> Self {
        Self::conflict(log_user_message(context, &error))
    }
    pub fn missing() -> Self {
        AppError(StatusCode::NOT_FOUND, "对象不存在".into())
    }
}
impl From<anyhow::Error> for AppError {
    fn from(error: anyhow::Error) -> Self {
        eprintln!("request failed: {error:#}");
        Self::with_category(
            StatusCode::INTERNAL_SERVER_ERROR,
            "系统内部错误，请稍后重试",
            "server_internal",
        )
    }
}
impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let mut body = json!({
            "error": self.parts.1,
            "occurred_at": crate::error_meta::now_unix_seconds(),
        });
        if let Some(category) = self
            .category
            .or_else(|| crate::error_meta::infer_error_category(self.parts.0, &self.parts.1))
        {
            body["error_category"] = json!(category);
        }
        (self.parts.0, Json(body)).into_response()
    }
}
pub type ApiResult<T> = Result<T, AppError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_message_maps_raw_os_timeout_and_peer_english_to_short_chinese() {
        let refused = anyhow::Error::new(std::io::Error::new(
            ErrorKind::ConnectionRefused,
            "Connection refused (os error 111)",
        ));
        assert_eq!(user_message(&refused), "无法连接设备");

        let timed_out = anyhow::Error::new(std::io::Error::new(ErrorKind::TimedOut, "timed out"));
        assert_eq!(user_message(&timed_out), "设备响应超时");

        let peer = anyhow::anyhow!("设备拒绝请求：The printer or class does not exist.");
        assert_eq!(user_message(&peer), "设备拒绝请求");

        let uncertain = anyhow::Error::new(PrintFailure::uncertain(
            "Connection reset by peer (os error 104)",
            1,
            3,
        ));
        assert_eq!(
            user_message(&uncertain),
            "打印中断（无法连接设备），已完 1/3 张"
        );

        let wrapped = refused.context("发送数据失败");
        assert_eq!(user_message(&wrapped), "发送数据失败");
    }

    #[test]
    fn clean_user_text_preserves_whitelisted_models_and_units_only() {
        assert_eq!(
            clean_user_text("仅支持 6、12、24 mm 带宽").as_deref(),
            Some("仅支持 6、12、24 mm 带宽")
        );
        assert_eq!(
            clean_user_text("实际型号与登记型号 PT-P950NW 不符").as_deref(),
            Some("实际型号与登记型号 PT-P950NW 不符")
        );
        assert_eq!(
            clean_user_text("打印端口未开启，请访问 https://192.0.2.10 开启").as_deref(),
            Some("打印端口未开启，请访问 https://192.0.2.10 开启")
        );
        for kept in [
            "批次 0F 已就绪",
            "需要 24mm 色带，已装 12mm",
            "请装入 DK-22205",
            "分辨率 360dpi 不可用",
        ] {
            assert_eq!(clean_user_text(kept).as_deref(), Some(kept));
        }
        assert!(clean_user_text("打印失败：Printer busy").is_none());
        assert!(clean_user_text("Connection refused (os error 111)").is_none());
        assert!(clean_user_text("无法识别网段“abc”: invalid IPv4 address syntax").is_none());
        assert!(clean_user_text("设备拒绝请求：The printer or class does not exist.").is_none());
    }

    #[test]
    fn normalizes_hex_and_code_bearing_failure_reasons_without_leaking_codes() {
        assert!(clean_user_text("收到未知状态类型 0x7F").is_none());
        assert!(clean_user_text("无线认证失败（NM 原因码 7）").is_none());
        assert!(clean_user_text("打开服务失败（错误码 10060）").is_none());
        assert!(clean_user_text("BLE 写入失败 code=0x05").is_none());

        let unknown_state =
            anyhow::Error::new(PrintFailure::uncertain("收到未知状态类型 0x7F", 0, 1));
        let rendered = user_message(&unknown_state);
        assert_eq!(rendered, "打印中断（未知状态），已完 0/1 张");
        assert!(!rendered.contains("0x7F"));
        assert!(!rendered.contains("状态类型"));

        let nm_auth = anyhow::Error::new(PrintFailure::pre_start(
            "无线认证失败（NM 原因码 7）",
            false,
        ));
        let rendered_auth = user_message(&nm_auth);
        assert_eq!(rendered_auth, "无线认证失败");
        assert!(!rendered_auth.contains("原因码"));

        for raw in [
            "设备返回异常状态 503",
            "设备返回异常状态 302",
            "HTTP 503 Service Unavailable",
            "HTTP/1.1 502 Bad Gateway",
            "设备请求失败 status 500",
        ] {
            assert!(clean_user_text(raw).is_none(), "must reject {raw:?}");
            let normalized = normalize_user_reason(raw, "test.http_status", "设备返回异常");
            assert_eq!(normalized, "设备返回异常", "raw={raw:?}");
        }
        for safe in [
            "PNG 文件须在 8 MB 以内",
            "已完 1/3 张",
            "宽度需 6–50 mm",
            "分辨率 300 dpi",
        ] {
            assert_eq!(clean_user_text(safe).as_deref(), Some(safe));
        }
    }
}
