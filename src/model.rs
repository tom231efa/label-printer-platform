use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub const MAX_PAYLOAD: usize = 10 * 1024 * 1024;

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PrinterInput {
    pub name: String,
    pub manufacturer: String,
    pub model: String,
    #[serde(default)]
    pub location: String,
    pub adapter: String,
    pub endpoint: String,
    pub web_url: Option<String>,
    pub media_width_mm: Option<u8>,
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

impl PrinterInput {
    pub fn target_fingerprint(&self) -> String {
        let value =
            serde_json::json!([self.endpoint, self.adapter, self.model, self.media_width_mm]);
        digest_hex(value.to_string().as_bytes())
    }
}

pub fn digest_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Printer {
    pub id: String,
    #[serde(flatten)]
    pub config: PrinterInput,
    pub capabilities: Value,
    pub status: String,
    pub last_seen: Option<i64>,
    pub last_error: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Job {
    pub id: String,
    pub printer_id: String,
    pub name: String,
    pub document_format: String,
    pub copies: i32,
    pub status: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub remote_job_id: Option<i32>,
    pub detail: Option<String>,
    pub payload_sha256: String,
    pub payload_bytes: usize,
    #[serde(default)]
    pub target_fingerprint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native: Option<crate::print_settings::NativeJob>,
    /// Manual handling of jobs without native print metadata.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<crate::print_settings::JobRecovery>,
    #[serde(default = "default_priority")]
    pub priority: u8,
    #[serde(default)]
    pub queue_order: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch_id: Option<String>,
}

impl Job {
    pub(crate) fn recovery(&self) -> Option<&crate::print_settings::JobRecovery> {
        self.native
            .as_ref()
            .and_then(|n| n.recovery.as_ref())
            .or(self.recovery.as_ref())
    }

    pub(crate) fn recovery_mut(&mut self) -> &mut crate::print_settings::JobRecovery {
        match self.native.as_mut() {
            Some(native) => native.recovery.get_or_insert_default(),
            None => self.recovery.get_or_insert_default(),
        }
    }

    pub(crate) fn confirmed_pages(&self) -> Option<usize> {
        self.recovery()
            .and_then(|r| r.confirmed_completed_pages)
            .or_else(|| self.native.as_ref().and_then(|n| n.confirmed_pages))
    }
}

pub fn default_priority() -> u8 {
    50
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateJob {
    pub printer_id: String,
    pub name: String,
    pub document_format: String,
    pub copies: i32,
    pub payload_base64: String,
    pub idempotency_key: String,
}

#[derive(Deserialize, Default)]
pub struct Page {
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    pub status: Option<String>,
}

impl Page {
    pub fn bounds(&self) -> (usize, usize) {
        (
            self.limit.unwrap_or(50).clamp(1, 200),
            self.offset.unwrap_or(0).min(1_000_000),
        )
    }

    /// `status` parsed as one status or a comma-separated group.
    pub fn status_names(&self) -> Vec<&str> {
        let Some(raw) = self.status.as_deref() else {
            return Vec::new();
        };
        raw.split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .collect()
    }

    /// `status` is one status or a comma-separated group, passed to SQLite as a JSON array.
    pub fn status_filter(&self) -> Option<String> {
        let names = self.status_names();
        (!names.is_empty()).then(|| serde_json::json!(names).to_string())
    }
}

pub fn unresolved(status: &str) -> bool {
    matches!(
        status,
        "queued"
            | "sending"
            | "submitted"
            | "cancel_requested"
            | "needs_review"
            | "submitted_unconfirmed"
    )
}

/// Maps internal printer status codes to user-facing Simplified Chinese labels.
pub fn printer_status_zh(status: &str) -> &'static str {
    match status {
        "ready" | "port_ready" => "就绪",
        "busy" => "忙碌",
        "stopped" => "停机",
        "offline" => "离线",
        _ => "状态未知",
    }
}
