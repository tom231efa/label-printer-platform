use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::time::Duration;

/// The status page of a networked P-touch, as observed on the PT-P950NW. GET only, no
/// cookies/auth/configuration writes. `model` is the configured model the page must name.
pub async fn brother(endpoint: &str, web_url: Option<&str>, model: &str) -> Result<Value> {
    let target = reqwest::Url::parse(endpoint)?;
    let host = target.host().context("设备地址缺少 IP")?;
    let mut url = reqwest::Url::parse(&format!("http://{host}/general/status.html"))?;
    if let Some(configured) = web_url {
        let configured = reqwest::Url::parse(configured)?;
        ensure!(
            configured.host_str() == target.host_str()
                && matches!(configured.scheme(), "http" | "https")
                && configured.username().is_empty()
                && configured.password().is_none(),
            "状态地址须与设备同 IP"
        );
        url.set_scheme(configured.scheme())
            .map_err(|_| anyhow::anyhow!("状态地址协议无效"))?;
        url.set_port(configured.port())
            .map_err(|_| anyhow::anyhow!("状态地址端口无效"))?;
    }
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(Duration::from_secs(4))
        .build()?;
    let mut response = client.get(url).send().await?.error_for_status()?;
    ensure!(response.status().is_success(), "读取设备状态失败");
    ensure!(
        response.content_length().is_none_or(|n| n <= 64 * 1024),
        "设备状态响应过大"
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(bytes.len() + chunk.len() <= 64 * 1024, "设备状态响应过大");
        bytes.extend_from_slice(&chunk);
    }
    // Never retain raw HTML: it may contain a vendor login form's CSRF nonce.
    super::brother::media::web_status(
        std::str::from_utf8(&bytes).context("设备状态格式无效")?,
        model,
    )
}
