//! Request DTOs, input validation, static SSID catalog inference, and concise Chinese error
//! mapping for the Wi-Fi Direct admin HTTP endpoints.

use crate::{
    AppState,
    agent::{
        catalog, is_agent_wifi_direct_model, store as agent_store, transport,
        wifi_direct_identifier,
    },
    error::{ApiResult, AppError},
    models::{self, Model, WifiDirectPasswordPolicy},
};
use axum::body::Bytes;
use lp_agent_proto::{ErrorCode, SecretPassphrase, WifiDirectHostStatus};
use serde::{Deserialize, de::DeserializeOwned};

const MAX_SSID_BYTES: usize = 32;
const MIN_WPA2_PASSPHRASE_BYTES: usize = 8;
const MAX_WPA2_PASSPHRASE_BYTES: usize = 63;

const fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SetWifiCredentialInput {
    #[serde(default)]
    pub device_key: Option<String>,
    #[serde(default)]
    pub bssid: Option<String>,
    #[serde(default)]
    pub ssid: Option<String>,
    #[serde(default)]
    pub password: SecretPassphrase,
    #[serde(default)]
    pub adapter: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default = "default_true")]
    pub verify: bool,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct WifiScanInput {
    pub include_unrecognized: bool,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct WifiDisconnectInput {
    pub device_key: Option<String>,
    pub adapter_id: Option<String>,
    pub ssid: Option<String>,
}

pub(super) fn parse_optional_json<T: Default + DeserializeOwned>(bytes: &Bytes) -> ApiResult<T> {
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Ok(T::default());
    }
    serde_json::from_slice(bytes).map_err(|_| AppError::bad("参数格式无效"))
}

pub(super) fn require_wifi_direct_agent(s: &AppState, agent_id: &str) -> ApiResult<u64> {
    agent_store::ensure_agent_active(&s.store, agent_id).map_err(|_| AppError::missing())?;
    let conn_id = s
        .agents
        .session_conn_id(agent_id)
        .ok_or_else(|| AppError::conflict("代理离线"))?;
    if !s.agents.supports_wifi_direct(agent_id) {
        return Err(AppError::conflict("该代理不支持无线直连"));
    }
    Ok(conn_id)
}

pub(super) fn validate_ssid(raw: &str) -> ApiResult<String> {
    if raw.trim().is_empty() {
        return Err(AppError::bad("无线网络名称不能为空"));
    }
    if raw.len() > MAX_SSID_BYTES || raw.chars().any(char::is_control) {
        return Err(AppError::bad("无线网络名称无效"));
    }
    Ok(raw.to_owned())
}

pub(super) fn validate_optional_bssid(raw: Option<&str>) -> ApiResult<Option<String>> {
    let Some(trimmed) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if trimmed.len() > 32 || trimmed.chars().any(char::is_control) {
        return Err(AppError::bad("设备标识无效"));
    }
    Ok(Some(trimmed.to_owned()))
}

pub(super) fn validate_passphrase_format(password: &SecretPassphrase) -> ApiResult<()> {
    if password.is_empty() {
        return Ok(());
    }
    let s = password.as_str();
    let valid_len = (MIN_WPA2_PASSPHRASE_BYTES..=MAX_WPA2_PASSPHRASE_BYTES).contains(&s.len());
    let printable_ascii = s.bytes().all(|b| (0x20..=0x7E).contains(&b));
    if !valid_len || !printable_ascii {
        return Err(AppError::bad("密码需为 8 至 63 位"));
    }
    Ok(())
}

pub(super) fn validate_explicit_model(
    adapter: Option<&str>,
    model: Option<&str>,
) -> ApiResult<Option<&'static Model>> {
    let a = adapter.map(str::trim).filter(|s| !s.is_empty());
    let m = model.map(str::trim).filter(|s| !s.is_empty());
    match (a, m) {
        (None, None) => Ok(None),
        (Some(adapter_name), Some(model_name)) => {
            let found = models::find(adapter_name, model_name)
                .filter(|entry| is_agent_wifi_direct_model(entry))
                .ok_or_else(|| AppError::bad("该机型不支持无线直连"))?;
            Ok(Some(found))
        }
        _ => Err(AppError::bad("请选择设备型号")),
    }
}

fn ssid_match_specificity(
    rule: &lp_agent_proto::CatalogWifiDirectRule,
    ssid: &str,
) -> (usize, bool) {
    let lower = ssid.to_ascii_lowercase();
    let mut best: (usize, bool) = (0, false);

    if !rule.ssid_model_tokens.is_empty() {
        for token in &rule.ssid_model_tokens {
            if token.is_empty() {
                continue;
            }
            let needle = token.to_ascii_lowercase();
            let mut search_from = 0usize;
            while let Some(rel) = lower[search_from..].find(&needle) {
                let start = search_from + rel;
                let end = start + needle.len();
                let before_ok = start == 0 || !lower.as_bytes()[start - 1].is_ascii_alphanumeric();
                let after_ok = end == lower.len() || !lower.as_bytes()[end].is_ascii_alphanumeric();
                let score = (needle.len(), before_ok && after_ok);
                if score > best {
                    best = score;
                }
                let step = lower[start..].chars().next().map_or(1, char::len_utf8);
                search_from = start + step;
            }
        }
        return best;
    }

    for prefix in &rule.ssid_prefixes {
        if !prefix.is_empty() && lower.starts_with(&prefix.to_ascii_lowercase()) {
            let score = (prefix.len(), true);
            if score > best {
                best = score;
            }
        }
    }
    best
}

/// Returns the most specific matching Wi-Fi Direct catalog model(s) for `ssid`, matching the
/// agent-side longest-token / boundary specificity ranking.
pub(super) fn infer_candidates_from_ssid(ssid: &str) -> Vec<&'static lp_agent_proto::CatalogModel> {
    let trimmed = ssid.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let mut best_score: Option<(usize, bool)> = None;
    let mut best_models: Vec<&'static lp_agent_proto::CatalogModel> = Vec::new();
    for entry in &catalog::current_catalog().models {
        let Some(rule) = entry.wifi_direct.as_ref() else {
            continue;
        };
        if !rule.matches_ssid(trimmed) {
            continue;
        }
        let score = ssid_match_specificity(rule, trimmed);
        match best_score {
            None => {
                best_score = Some(score);
                best_models.push(entry);
            }
            Some(cur) if score > cur => {
                best_score = Some(score);
                best_models.clear();
                best_models.push(entry);
            }
            Some(cur) if score == cur => {
                best_models.push(entry);
            }
            Some(_) => {}
        }
    }
    best_models
}

/// Infers `(adapter, optional_model, matched_catalog)` from a known SSID via the static catalog.
pub(super) fn infer_from_ssid(ssid: &str) -> (Option<String>, Option<&'static Model>, bool) {
    let matches = infer_candidates_from_ssid(ssid);
    if matches.is_empty() {
        return (None, None, false);
    }
    if matches.len() == 1 {
        let m = models::find(&matches[0].adapter, &matches[0].model)
            .filter(|entry| is_agent_wifi_direct_model(entry));
        return (Some(matches[0].adapter.clone()), m, true);
    }
    let first_adapter = matches[0].adapter.as_str();
    let same_adapter = matches.iter().all(|m| m.adapter == first_adapter);
    if same_adapter {
        (Some(first_adapter.to_owned()), None, true)
    } else {
        (None, None, true)
    }
}

/// Returns whether an empty passphrase is permitted for `model` on `ssid` when no live session
/// credential state is available yet (open AP or model with a derivable official default).
pub(super) fn allows_empty_password_for_model(model: Option<&'static Model>, ssid: &str) -> bool {
    let Some(m) = model else {
        return false;
    };
    let Some(wd) = wifi_direct_identifier(m) else {
        return false;
    };
    match wd.default_password_policy {
        WifiDirectPasswordPolicy::Open | WifiDirectPasswordPolicy::FixedOnce => true,
        WifiDirectPasswordPolicy::BrotherPrefixSerial5Once => catalog::current_catalog()
            .models
            .iter()
            .find(|entry| entry.adapter == m.adapter && entry.model == m.name)
            .and_then(|entry| entry.wifi_direct.as_ref())
            .is_some_and(|rule| rule.documented_default_passphrase(ssid).is_some()),
        WifiDirectPasswordPolicy::UserRequired => false,
    }
}

pub(super) fn resolve_verified_model(
    adapter_hint: Option<&str>,
    verified_model: Option<&str>,
    fallback: Option<&'static Model>,
) -> Option<&'static Model> {
    if let Some(name) = verified_model.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(adapter) = adapter_hint
            && let Some(m) =
                models::find(adapter, name).filter(|entry| is_agent_wifi_direct_model(entry))
        {
            return Some(m);
        }
        if let Some(m) = models::all().iter().find(|entry| {
            entry.name.eq_ignore_ascii_case(name) && is_agent_wifi_direct_model(entry)
        }) {
            return Some(m);
        }
    }
    fallback
}

pub(super) fn map_wifi_rpc_error(
    code: Option<ErrorCode>,
    host_status: Option<WifiDirectHostStatus>,
) -> AppError {
    if let Some(text) = transport::wifi_direct_error_text(code, host_status) {
        return AppError::conflict(text);
    }
    let text = match code {
        Some(ErrorCode::DeviceBusyPrinting) => "设备正在打印",
        Some(ErrorCode::DeviceBusyExternal) => "设备忙碌",
        Some(ErrorCode::AgentBusy) => "代理繁忙",
        Some(ErrorCode::DeviceTimeout) => "连接设备超时",
        Some(ErrorCode::DeviceNotFound | ErrorCode::DeviceDetached) => "设备未连接",
        Some(ErrorCode::DeviceNotSelected) => "设备未选中",
        Some(ErrorCode::ModelMismatch) => "设备型号不匹配",
        Some(ErrorCode::UnsupportedOperation) => "该设备不支持此操作",
        Some(ErrorCode::InvalidRequest) => "参数格式无效",
        _ => "代理执行失败",
    };
    AppError::conflict(text)
}

pub(super) fn map_transport_err(err: anyhow::Error) -> AppError {
    let text = err.to_string();
    if text.contains("离线") {
        AppError::conflict("代理离线")
    } else if text.contains("断开") {
        AppError::conflict("代理已断开")
    } else if text.contains("超时") {
        AppError::conflict("连接设备超时")
    } else {
        AppError::conflict("代理执行失败")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn w16_infer_from_ssid_prefers_longest_specific_match() {
        // Unique suffix models vs their short-name counterparts.
        for (ssid, expected_adapter, expected_model) in [
            ("DIRECT-12345_RJ-3050", "brother_tdrj", "RJ-3050"),
            ("DIRECT-12345_RJ-3050Ai", "brother_tdrj", "RJ-3050Ai"),
            ("direct-12345_rj-3050ai", "brother_tdrj", "RJ-3050Ai"),
            ("DIRECT-12345_RJ-3150", "brother_tdrj", "RJ-3150"),
            ("DIRECT-12345_RJ-3150Ai", "brother_tdrj", "RJ-3150Ai"),
            ("DIRECT-12345_TD-4555DNWB", "brother_tdrj", "TD-4555DNWB"),
            ("DIRECT-12345_TD-4555DNWBF", "brother_tdrj", "TD-4555DNWBF"),
            ("Brother VC-500W 1234", "brother_vc500w", "VC-500W"),
            ("DIRECT-Brother VC-500W 5678", "brother_vc500w", "VC-500W"),
            ("DIRECT-LW-1000P0001", "epson_labelworks", "LW-1000P"),
            ("DIRECT-12345_QL-810W", "brother_ql", "QL-810W"),
            ("DIRECT-12345_PT-P950NW", "brother_raster", "PT-P950NW"),
        ] {
            let candidates: Vec<&str> = infer_candidates_from_ssid(ssid)
                .into_iter()
                .map(|m| m.model.as_str())
                .collect();
            assert_eq!(candidates, vec![expected_model], "candidates for {ssid}");
            let (adapter, model, matched) = infer_from_ssid(ssid);
            assert!(matched, "expected catalog match for {ssid}");
            assert_eq!(adapter.as_deref(), Some(expected_adapter), "{ssid}");
            assert_eq!(
                model.map(|m| m.name),
                Some(expected_model),
                "expected unique model {expected_model} for {ssid}"
            );
        }

        // Multi-DPI TD-2350 variants must keep only their exact suffix pair (never shorter prefix).
        for (ssid, expected_candidates) in [
            (
                "DIRECT-12345_TD-2350D",
                vec!["TD-2350D (203 dpi)", "TD-2350D (300 dpi)"],
            ),
            (
                "DIRECT-12345_TD-2350DF",
                vec!["TD-2350DF (203 dpi)", "TD-2350DF (300 dpi)"],
            ),
            (
                "DIRECT-12345_TD-2350DSA",
                vec!["TD-2350DSA (203 dpi)", "TD-2350DSA (300 dpi)"],
            ),
            (
                "DIRECT-12345_TD-2350DFSA",
                vec!["TD-2350DFSA (203 dpi)", "TD-2350DFSA (300 dpi)"],
            ),
        ] {
            let candidates: Vec<&str> = infer_candidates_from_ssid(ssid)
                .into_iter()
                .map(|m| m.model.as_str())
                .collect();
            assert_eq!(candidates, expected_candidates, "{ssid}");
            let (adapter, model, matched) = infer_from_ssid(ssid);
            assert!(matched, "{ssid}");
            assert_eq!(adapter.as_deref(), Some("brother_tdrj"), "{ssid}");
            assert!(model.is_none(), "{ssid}");
        }

        let (adapter, model, matched) = infer_from_ssid("OfficeCustomAP");
        assert!(!matched);
        assert!(adapter.is_none());
        assert!(model.is_none());
        assert!(infer_candidates_from_ssid("OfficeCustomAP").is_empty());
    }

    #[test]
    fn w12_error_text_matrix_for_all_codes_and_host_statuses() {
        use ErrorCode as E;
        use WifiDirectHostStatus as H;

        let host_statuses: [Option<H>; 10] = [
            None,
            Some(H::Ready),
            Some(H::NoDedicatedNic),
            Some(H::UserWifiBusy),
            Some(H::LocationPermissionDenied),
            Some(H::PermissionDenied),
            Some(H::NmUnavailable),
            Some(H::WirelessUplinkDisabled),
            Some(H::UplinkUnknown),
            Some(H::Unsupported),
        ];

        // Columns match `host_statuses` in exact order:
        // [None, Ready, NoDedicatedNic, UserWifiBusy, LocationPermissionDenied, PermissionDenied, NmUnavailable, WirelessUplinkDisabled, UplinkUnknown, Unsupported]
        let matrix: &[(Option<E>, [&str; 10])] = &[
            (
                None,
                [
                    "代理执行失败",
                    "代理执行失败",
                    "直连需独立无线网卡",
                    "无线网卡已被占用",
                    "需开启系统位置权限",
                    "代理缺少网络权限",
                    "该代理不支持无线直连",
                    "仅无线上网，直连已关闭",
                    "无法确认联网方式",
                    "该代理不支持无线直连",
                ],
            ),
            (Some(E::WifiAuthFailed), ["连接密码错误"; 10]),
            (
                Some(E::WifiNoDedicatedNic),
                [
                    "直连需独立无线网卡",
                    "直连需独立无线网卡",
                    "直连需独立无线网卡",
                    "无线网卡已被占用",
                    "直连需独立无线网卡",
                    "直连需独立无线网卡",
                    "直连需独立无线网卡",
                    "仅无线上网，直连已关闭",
                    "无法确认联网方式",
                    "直连需独立无线网卡",
                ],
            ),
            (
                Some(E::WifiPermissionDenied),
                [
                    "代理缺少网络权限",
                    "代理缺少网络权限",
                    "代理缺少网络权限",
                    "代理缺少网络权限",
                    "需开启系统位置权限",
                    "代理缺少网络权限",
                    "代理缺少网络权限",
                    "代理缺少网络权限",
                    "代理缺少网络权限",
                    "代理缺少网络权限",
                ],
            ),
            (Some(E::WifiSubnetConflict), ["网络地址冲突"; 10]),
            (Some(E::DeviceBusyPrinting), ["设备正在打印"; 10]),
            (Some(E::DeviceBusyExternal), ["设备忙碌"; 10]),
            (Some(E::AgentBusy), ["代理繁忙"; 10]),
            (Some(E::DeviceTimeout), ["连接设备超时"; 10]),
            (Some(E::DeviceNotFound), ["设备未连接"; 10]),
            (Some(E::DeviceDetached), ["设备未连接"; 10]),
            (Some(E::DeviceNotSelected), ["设备未选中"; 10]),
            (Some(E::ModelMismatch), ["设备型号不匹配"; 10]),
            (Some(E::UnsupportedOperation), ["该设备不支持此操作"; 10]),
            (Some(E::InvalidRequest), ["参数格式无效"; 10]),
            (Some(E::ProtocolUnsupported), ["代理执行失败"; 10]),
            (Some(E::Unauthorized), ["代理执行失败"; 10]),
            (Some(E::DeviceNotWhitelisted), ["代理执行失败"; 10]),
            (Some(E::DeviceIoError), ["代理执行失败"; 10]),
            (Some(E::DeviceErrorState), ["代理执行失败"; 10]),
            (Some(E::MediaChanged), ["代理执行失败"; 10]),
            (Some(E::PayloadInvalid), ["代理执行失败"; 10]),
            (Some(E::PayloadTooLarge), ["代理执行失败"; 10]),
            (Some(E::PayloadChecksumMismatch), ["代理执行失败"; 10]),
            (Some(E::EditorLiteActive), ["代理执行失败"; 10]),
            (Some(E::InternalError), ["代理执行失败"; 10]),
            (Some(E::AgentRemoved), ["代理执行失败"; 10]),
        ];

        for &(code, expected_row) in matrix {
            for (idx, &host_status) in host_statuses.iter().enumerate() {
                let err = map_wifi_rpc_error(code, host_status);
                assert_eq!(
                    err.0,
                    axum::http::StatusCode::CONFLICT,
                    "code={code:?}, host_status={host_status:?}"
                );
                assert_eq!(
                    err.1, expected_row[idx],
                    "code={code:?}, host_status={host_status:?}"
                );
                // Ensure every user-facing error message stays concise (<= 15 chars).
                assert!(err.1.chars().count() <= 15, "message too long: {}", err.1);
            }
        }
    }

    #[test]
    fn r3c_must7_validate_ssid_preserves_outer_spaces_and_distinct_keys() {
        let variants = [
            "DIRECT-12345_QL-810W",
            " DIRECT-12345_QL-810W",
            "DIRECT-12345_QL-810W ",
        ];
        let mut keys = std::collections::HashSet::new();
        for &raw in &variants {
            let validated = validate_ssid(raw)
                .ok()
                .expect("valid raw SSID with outer spaces");
            assert_eq!(validated, raw, "validate_ssid must NOT trim outer spaces");
            let key = lp_agent_proto::build_wifi_direct_device_key(None, &validated)
                .expect("device key must derive");
            assert!(
                keys.insert(key),
                "distinct raw SSIDs must yield distinct keys"
            );
        }
        assert_eq!(keys.len(), 3);

        assert!(
            validate_ssid("   ").is_err(),
            "whitespace-only SSID must fail"
        );
        let too_long = format!(" {} ", "A".repeat(31));
        assert_eq!(too_long.len(), 33);
        assert!(
            validate_ssid(&too_long).is_err(),
            "33-byte raw SSID including outer spaces must fail"
        );
    }
}
