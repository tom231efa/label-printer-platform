//! Interactive (`n`) and scripted (`--add-wifi-ssid`) Wi-Fi Direct SSID entry and live
//! verification for `lp-agent setup`.
//!
//! Covers renamed/hidden Wi-Fi Direct printers and Windows systems where location privacy blocks
//! Wi-Fi scanning (`LocationPermissionDenied`) while still enforcing the G3 wired-uplink gate and
//! atomic setup commit (zero disk writes until all prompts finish).

use super::prompt::wifi_unavailable_notice;
use crate::{
    agent_info, agent_warn,
    cli::setup_io::SetupIo,
    identify_wifi::{catalog_wifi_direct_models, identify_wifi_by_ssid},
    session::{DeviceManager, VerifiedWifiSetupDevice},
};
use anyhow::{Result, bail};
use lp_agent_proto::{
    CatalogModel, SecretPassphrase, WifiDirectDefaultPasswordPolicy, WifiDirectHostStatus,
    WifiSecurityKind,
};

/// Environment variable providing the Wi-Fi Direct passphrase for scripted `--add-wifi-ssid`.
pub const WIFI_PASSWORD_ENV: &str = "LP_AGENT_WIFI_PASSWORD";

const MIN_WIFI_PASSPHRASE_LEN: usize = 8;
const MAX_WIFI_PASSPHRASE_LEN: usize = 63;

/// Returns `true` when adding a Wi-Fi Direct printer by known SSID is permitted on this host
/// (`Ready` or `LocationPermissionDenied`; blocked under pure wireless or unknown uplink).
pub(super) fn can_add_wifi_by_ssid(status: Option<WifiDirectHostStatus>) -> bool {
    matches!(
        status,
        Some(WifiDirectHostStatus::Ready | WifiDirectHostStatus::LocationPermissionDenied)
    )
}

/// Validates a WPA2-PSK ASCII passphrase (8..=63 printable ASCII characters).
fn is_valid_wpa_passphrase(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    bytes.len() >= MIN_WIFI_PASSPHRASE_LEN
        && bytes.len() <= MAX_WIFI_PASSPHRASE_LEN
        && bytes.iter().all(|b| (0x20..=0x7E).contains(b))
}

/// Maps an internal Wi-Fi Direct verification error to a concise user-facing reason (<= 20 chars),
/// keeping underlying technical details in the log file only.
pub(crate) fn concise_wifi_verify_error(err: &anyhow::Error) -> &'static str {
    let raw = err.to_string();
    let lower = raw.to_ascii_lowercase();
    if raw.contains("密码")
        || raw.contains("认证")
        || lower.contains("auth")
        || lower.contains("passphrase")
        || lower.contains("credential")
    {
        return "验证失败：密码错误";
    }
    if raw.contains("仅无线")
        || raw.contains("纯无线")
        || raw.contains("联网方式")
        || raw.contains("许可")
        || raw.contains("撤销")
        || raw.contains("无独立")
        || lower.contains("uplink")
    {
        return "验证失败：当前不可直连";
    }
    if raw.contains("超时") || lower.contains("timeout") || lower.contains("timed out") {
        return "验证失败：连接超时";
    }
    if raw.contains("未找到")
        || raw.contains("未发现")
        || raw.contains("找不到")
        || lower.contains("not found")
    {
        return "验证失败：未找到设备";
    }
    if raw.contains("身份") || raw.contains("序列号") || raw.contains("与记录不符") {
        return "验证失败：设备身份不符";
    }
    if raw.contains("机型")
        || raw.contains("白名单")
        || raw.contains("不匹配")
        || lower.contains("model")
    {
        return "验证失败：机型不符";
    }
    if raw.contains("权限") || lower.contains("permission") || lower.contains("denied") {
        return "验证失败：缺少权限";
    }
    if raw.contains("忙") || raw.contains("占用") || lower.contains("busy") {
        return "验证失败：设备或网卡忙";
    }
    "验证失败，请查日志"
}

/// Interactive flow triggered by typing `n` in `lp-agent setup`: refreshes uplink evidence and
/// checks the revocable Wi-Fi Direct permit, then prompts for SSID, resolves or selects a catalog
/// model, collects password without echo, and performs permit-gated connect + protocol probe
/// without writing `wifi_secrets.json` prematurely.
pub(super) async fn prompt_add_wifi_by_ssid(
    mgr: &DeviceManager,
    io: &mut dyn SetupIo,
) -> Result<Option<VerifiedWifiSetupDevice>> {
    let fresh_status = mgr
        .wifi_pool()
        .assess_host()
        .await
        .ok()
        .map(|a| a.host_status);
    let permit_active = mgr
        .wifi_pool()
        .permit_snapshot()
        .is_active_at(tokio::time::Instant::now());
    if !can_add_wifi_by_ssid(fresh_status) || !permit_active {
        if let Some(note) = fresh_status.and_then(wifi_unavailable_notice) {
            io.write_line(note);
        } else {
            io.write_line("无线直连当前不可用");
        }
        return Ok(None);
    }

    let ssid = loop {
        io.write_prompt("无线名称（回车返回）：");
        let Some(raw) = io.read_line()? else {
            bail!("已取消配置");
        };
        if raw.trim().is_empty() {
            return Ok(None);
        }
        if raw.len() <= 32 && !raw.chars().any(char::is_control) {
            break raw;
        }
        io.write_line("无线名称无效，请重试");
    };

    let catalog = mgr.catalog().current();
    let model: CatalogModel =
        match identify_wifi_by_ssid(&catalog, &ssid, None, WifiSecurityKind::Wpa2Psk) {
            Ok(dev) if dev.catalog_model.is_some() => {
                let matched = dev.catalog_model.expect("checked is_some");
                io.write_line(&format!(
                    "识别机型：{} {}",
                    matched.manufacturer, matched.model
                ));
                matched
            }
            _ => match prompt_wifi_model_choice(&catalog, io)? {
                Some(chosen) => chosen,
                None => return Ok(None),
            },
        };

    let passphrase = prompt_wifi_password_for_model(&model, &ssid, io)?;

    io.write_line("正在连接验证...");
    match mgr
        .verify_wifi_device_without_saving(&ssid, Some(&model.model), passphrase.as_ref())
        .await
    {
        Ok(verified) => {
            let label = verified.reported.model.as_deref().unwrap_or(&model.model);
            io.write_line("验证成功");
            agent_info!(
                "setup",
                "按名称添加无线直连设备验证成功 device={} model={label}",
                verified.reported.device_key
            );
            Ok(Some(verified))
        }
        Err(err) => {
            agent_warn!("setup", "按名称验证无线直连设备失败 reason={err}");
            io.write_line(concise_wifi_verify_error(&err));
            Ok(None)
        }
    }
}

/// Non-interactive / scripted flow for `--add-wifi-ssid` + optional `--add-wifi-model`, reading
/// optional passphrase from `LP_AGENT_WIFI_PASSWORD`.
pub(super) async fn scripted_add_wifi_by_ssid(
    mgr: &DeviceManager,
    host_status: Option<WifiDirectHostStatus>,
    ssid: &str,
    model_hint: Option<&str>,
) -> Result<VerifiedWifiSetupDevice> {
    let fresh_status = mgr
        .wifi_pool()
        .assess_host()
        .await
        .ok()
        .map(|a| a.host_status)
        .or(host_status);
    let permit_active = mgr
        .wifi_pool()
        .permit_snapshot()
        .is_active_at(tokio::time::Instant::now());
    if !can_add_wifi_by_ssid(fresh_status) || !permit_active {
        if let Some(note) = fresh_status.and_then(wifi_unavailable_notice) {
            bail!("{note}");
        }
        bail!("无线直连当前不可用");
    }
    if ssid.trim().is_empty() || ssid.len() > 32 || ssid.chars().any(char::is_control) {
        bail!("无线名称无效");
    }
    let passphrase = std::env::var(WIFI_PASSWORD_ENV)
        .ok()
        .filter(|s| !s.is_empty())
        .map(SecretPassphrase::new);
    if let Some(ref pass) = passphrase
        && !is_valid_wpa_passphrase(pass.as_str())
    {
        bail!("密码需为 8 至 63 位");
    }
    let verified = mgr
        .verify_wifi_device_without_saving(ssid, model_hint, passphrase.as_ref())
        .await
        .map_err(|err| {
            agent_warn!("setup", "命令行按名称验证无线直连设备失败 reason={err}");
            anyhow::anyhow!("{}", concise_wifi_verify_error(&err))
        })?;
    agent_info!(
        "setup",
        "命令行按名称添加无线直连设备验证成功 device={} model={:?}",
        verified.reported.device_key,
        verified.reported.model
    );
    Ok(verified)
}

fn prompt_wifi_model_choice(
    catalog: &lp_agent_proto::AgentCatalog,
    io: &mut dyn SetupIo,
) -> Result<Option<CatalogModel>> {
    let mut models: Vec<&CatalogModel> = catalog_wifi_direct_models(catalog);
    models.sort_by(|a, b| {
        a.manufacturer
            .cmp(&b.manufacturer)
            .then_with(|| a.model.cmp(&b.model))
    });
    if models.is_empty() {
        io.write_line("未找到支持的无线直连机型");
        return Ok(None);
    }
    io.write_line("支持无线直连的机型：");
    for (idx, m) in models.iter().enumerate() {
        io.write_line(&format!("  {}. {} {}", idx + 1, m.manufacturer, m.model));
    }
    loop {
        io.write_prompt("选择机型编号（回车返回）：");
        let Some(raw) = io.read_line()? else {
            bail!("已取消配置");
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        if let Ok(num) = trimmed.parse::<usize>()
            && (1..=models.len()).contains(&num)
        {
            return Ok(Some(models[num - 1].clone()));
        }
        io.write_line("输入无效，请重试");
    }
}

fn prompt_wifi_password_for_model(
    model: &CatalogModel,
    ssid: &str,
    io: &mut dyn SetupIo,
) -> Result<Option<SecretPassphrase>> {
    let Some(rule) = model.wifi_direct.as_ref() else {
        return Ok(None);
    };
    if rule.default_password_policy == WifiDirectDefaultPasswordPolicy::Open {
        return Ok(None);
    }
    let has_default = rule.documented_default_passphrase(ssid).is_some();
    let prompt = if has_default {
        "密码（回车用默认）："
    } else {
        "密码（8-63位）："
    };
    loop {
        io.write_prompt(prompt);
        let Some(raw) = io.read_secret()? else {
            bail!("已取消配置");
        };
        if raw.is_empty() {
            if has_default {
                return Ok(None);
            }
            io.write_line("请输入 8 至 63 位密码");
            continue;
        }
        if is_valid_wpa_passphrase(&raw) {
            return Ok(Some(SecretPassphrase::new(raw)));
        }
        io.write_line("密码需为 8 至 63 位");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_wifi_verify_errors_map_to_concise_messages_without_exposing_raw_details() {
        let cases = [
            (
                anyhow::anyhow!("WPA2 认证失败: nl80211 status=15 on wlan1"),
                "验证失败：密码错误",
            ),
            (
                anyhow::anyhow!("TCP connect 192.0.2.1:9100 timed out after 8000ms"),
                "验证失败：连接超时",
            ),
            (
                anyhow::anyhow!("AP SSID not found in scan buffer"),
                "验证失败：未找到设备",
            ),
            (
                anyhow::anyhow!("纯无线环境已撤销直连许可"),
                "验证失败：当前不可直连",
            ),
            (
                anyhow::anyhow!("probe 返回机型不匹配 expected=QL-810W got=PT-P950NW"),
                "验证失败：机型不符",
            ),
            (
                anyhow::anyhow!("D-Bus AccessDenied org.freedesktop.NetworkManager"),
                "验证失败：缺少权限",
            ),
            (
                anyhow::anyhow!("interface wlan1 busy"),
                "验证失败：设备或网卡忙",
            ),
            (
                anyhow::anyhow!("unexpected ioctl errno 19 on /dev/net"),
                "验证失败，请查日志",
            ),
        ];
        for (raw_err, expected) in cases {
            let mapped = concise_wifi_verify_error(&raw_err);
            assert_eq!(mapped, expected);
            assert!(
                mapped.chars().count() <= 20,
                "mapped message too long: {mapped}"
            );
            assert!(!mapped.contains("192.0.2"), "must not leak IP");
            assert!(!mapped.contains("9100"), "must not leak port");
            assert!(!mapped.contains("wlan1"), "must not leak NIC name");
            assert!(!mapped.contains("ioctl"), "must not leak kernel detail");
        }
    }
}
