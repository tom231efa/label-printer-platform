//! URL policy, TLS root configuration (native roots + optional custom CA), and reconnect backoff.

use anyhow::{Context, Result, bail, ensure};
use rustls::{ClientConfig, RootCertStore};
use rustls_pki_types::{CertificateDer, pem::PemObject};
use std::{
    fs,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs},
    path::Path,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio_tungstenite::Connector;
use url::Url;

const DEFAULT_WS_PATH: &str = "/api/agent/ws";
const BACKOFF_STEPS_SECS: &[u64] = &[1, 2, 4, 8, 16, 30];

/// Syntactic decision for allowing plain `http://` without `--allow-insecure-lan`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlainHttpHostDecision {
    /// Loopback (`localhost`, `127.0.0.0/8`, `::1`), RFC 1918 private, RFC 4193 ULA, or link-local IP.
    Allowed,
    /// Hostname that must be resolved via DNS and verified to map exclusively to local/private IPs.
    NeedsDnsCheck,
    /// Public, unspecified, multicast, or shared-address IP literal that requires HTTPS.
    Rejected,
}

/// Parses and validates basic platform URL syntax (scheme, no userinfo/query/fragment, host present).
pub fn parse_server_url_syntax(raw: &str) -> Result<Url> {
    let mut url = Url::parse(raw.trim()).context("平台地址格式无效")?;
    ensure!(
        matches!(url.scheme(), "https" | "http"),
        "平台地址须使用 https 或 http"
    );
    ensure!(
        url.username().is_empty() && url.password().is_none(),
        "平台地址不能包含账号密码"
    );
    ensure!(
        url.query().is_none() && url.fragment().is_none(),
        "平台地址不能包含参数或片段"
    );
    ensure!(url.host_str().is_some(), "平台地址缺少主机名");
    if url.path().is_empty() {
        url.set_path("/");
    }
    Ok(url)
}

/// Validates and normalizes a platform base URL using the system resolver for plain-HTTP hostnames.
///
/// Automatically allows `http://` for loopback, RFC 1918 private IPv4, RFC 4193 IPv6 ULA,
/// link-local IPv4/IPv6 addresses, and domain names whose resolved IPs are exclusively in those
/// ranges. Public addresses still require `https://` unless `allow_insecure_lan` is explicitly set.
pub fn normalize_server_url(raw: &str, allow_insecure_lan: bool) -> Result<Url> {
    normalize_server_url_with_resolver(raw, allow_insecure_lan, resolve_host_blocking)
}

/// Validates and normalizes a platform base URL with an injectable DNS resolver (for deterministic tests).
pub fn normalize_server_url_with_resolver<F>(
    raw: &str,
    allow_insecure_lan: bool,
    resolve: F,
) -> Result<Url>
where
    F: FnOnce(&str, u16) -> Result<Vec<IpAddr>>,
{
    let url = parse_server_url_syntax(raw)?;
    if url.scheme() == "http" && !allow_insecure_lan {
        let host = url.host_str().context("平台地址缺少主机名")?;
        match classify_plain_http_host(host) {
            PlainHttpHostDecision::Allowed => {}
            PlainHttpHostDecision::Rejected => bail!("公网地址必须使用 HTTPS"),
            PlainHttpHostDecision::NeedsDnsCheck => {
                let port = url.port_or_known_default().unwrap_or(80);
                let ips = resolve(host, port).context("无法解析平台地址，公网地址请使用 HTTPS")?;
                ensure!(are_all_private_or_loopback(&ips), "公网地址必须使用 HTTPS");
            }
        }
    }
    Ok(url)
}

/// Async counterpart of [`normalize_server_url`] using `tokio::net::lookup_host`.
pub async fn normalize_server_url_async(raw: &str, allow_insecure_lan: bool) -> Result<Url> {
    let url = parse_server_url_syntax(raw)?;
    validate_plain_http_async(&url, allow_insecure_lan).await?;
    Ok(url)
}

/// Validates URL syntax and rejects non-private IP literals immediately at runtime startup, while
/// deferring domain-name DNS verification to each connection attempt so boot-time DNS delays do not
/// crash the background service.
pub fn validate_server_url_for_runtime(raw: &str, allow_insecure_lan: bool) -> Result<Url> {
    let url = parse_server_url_syntax(raw)?;
    if url.scheme() == "http" && !allow_insecure_lan {
        let host = url.host_str().context("平台地址缺少主机名")?;
        if matches!(
            classify_plain_http_host(host),
            PlainHttpHostDecision::Rejected
        ) {
            bail!("公网地址必须使用 HTTPS");
        }
    }
    Ok(url)
}

/// Verifies that a parsed server URL is permitted to use plain `http://` right before dialing or
/// sending credentials. Fails closed if DNS resolution fails or returns any non-private IP.
pub async fn validate_plain_http_async(url: &Url, allow_insecure_lan: bool) -> Result<()> {
    if url.scheme() != "http" || allow_insecure_lan {
        return Ok(());
    }
    let host = url.host_str().context("平台地址缺少主机名")?;
    match classify_plain_http_host(host) {
        PlainHttpHostDecision::Allowed => Ok(()),
        PlainHttpHostDecision::Rejected => bail!("公网地址必须使用 HTTPS"),
        PlainHttpHostDecision::NeedsDnsCheck => {
            let port = url.port_or_known_default().unwrap_or(80);
            let addrs = tokio::net::lookup_host((host, port))
                .await
                .context("无法解析平台地址，公网地址请使用 HTTPS")?;
            let ips: Vec<IpAddr> = addrs.map(|a| a.ip()).collect();
            ensure!(are_all_private_or_loopback(&ips), "公网地址必须使用 HTTPS");
            Ok(())
        }
    }
}

/// Classifies a URL host for plain-HTTP eligibility before DNS resolution.
pub fn classify_plain_http_host(host: &str) -> PlainHttpHostDecision {
    let trimmed = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.');
    if trimmed.is_empty() {
        return PlainHttpHostDecision::Rejected;
    }
    if trimmed.eq_ignore_ascii_case("localhost") {
        return PlainHttpHostDecision::Allowed;
    }
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        return if is_private_or_loopback_ip(ip) {
            PlainHttpHostDecision::Allowed
        } else {
            PlainHttpHostDecision::Rejected
        };
    }
    PlainHttpHostDecision::NeedsDnsCheck
}

/// Returns `true` only when `ips` is non-empty and every IP is loopback, private, or link-local.
pub fn are_all_private_or_loopback(ips: &[IpAddr]) -> bool {
    !ips.is_empty() && ips.iter().all(|&ip| is_private_or_loopback_ip(ip))
}

/// Checks whether an IP address belongs to loopback, RFC 1918 private, RFC 4193 IPv6 ULA,
/// or link-local ranges (unwrapping IPv4-mapped IPv6 addresses).
pub fn is_private_or_loopback_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_private_or_loopback_ipv4(v4),
        IpAddr::V6(v6) => is_private_or_loopback_ipv6(v6),
    }
}

fn is_private_or_loopback_ipv4(ip: Ipv4Addr) -> bool {
    ip.is_loopback() || ip.is_private() || ip.is_link_local()
}

fn is_private_or_loopback_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_private_or_loopback_ipv4(v4);
    }
    let seg0 = ip.segments()[0];
    let is_ula = (seg0 & 0xfe00) == 0xfc00; // fc00::/7 (RFC 4193)
    let is_link_local = (seg0 & 0xffc0) == 0xfe80; // fe80::/10 (RFC 4291)
    ip.is_loopback() || is_ula || is_link_local
}

fn resolve_host_blocking(host: &str, port: u16) -> Result<Vec<IpAddr>> {
    let addrs = (host, port)
        .to_socket_addrs()
        .context("DNS 解析平台地址失败")?;
    Ok(addrs.map(|a| a.ip()).collect())
}

/// Checks whether a URL host refers strictly to the local loopback interface.
pub fn is_loopback_host(host: &str) -> bool {
    let trimmed = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.');
    if trimmed.eq_ignore_ascii_case("localhost") {
        return true;
    }
    trimmed.parse::<IpAddr>().is_ok_and(|ip| match ip {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => {
            v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
    })
}

/// Converts a validated HTTP(S) platform base URL + relative WS path into a WS(S) URL.
pub fn build_ws_url(server_base: &Url, ws_path: Option<&str>) -> Result<Url> {
    let path = ws_path
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .unwrap_or(DEFAULT_WS_PATH);
    ensure!(
        path.starts_with('/') && !path.starts_with("//") && !path.contains("://"),
        "WebSocket 路径无效"
    );
    let mut ws = server_base.join(path).context("构造 WebSocket 地址失败")?;
    let scheme = match server_base.scheme() {
        "https" => "wss",
        "http" => "ws",
        _ => bail!("不支持的平台协议"),
    };
    ws.set_scheme(scheme)
        .map_err(|_| anyhow::anyhow!("设置 WebSocket 协议失败"))?;
    Ok(ws)
}

/// Resolves a platform-supplied relative or absolute URL while strictly enforcing same-origin.
pub fn resolve_same_origin_url(server_base: &Url, target: &str) -> Result<Url> {
    let trimmed = target.trim();
    ensure!(!trimmed.is_empty(), "下载地址为空");
    let resolved = if trimmed.starts_with('/') && !trimmed.starts_with("//") {
        server_base.join(trimmed).context("载荷地址无效")?
    } else {
        Url::parse(trimmed).context("载荷地址无效")?
    };
    ensure!(
        resolved.scheme() == server_base.scheme()
            && resolved.host_str() == server_base.host_str()
            && resolved.port_or_known_default() == server_base.port_or_known_default(),
        "拒绝跨源载荷地址"
    );
    ensure!(
        resolved.username().is_empty() && resolved.password().is_none(),
        "载荷地址不能包含账号密码"
    );
    Ok(resolved)
}

/// Builds a `reqwest::Client` using `rustls` with system root certs and optional custom CA PEM.
/// Never skips TLS verification and disables redirects to prevent credential leakage.
pub fn build_http_client(ca_cert_path: Option<&Path>) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none());

    if let Some(path) = ca_cert_path {
        let pem =
            fs::read(path).with_context(|| format!("读取 CA 证书失败: {}", path.display()))?;
        let certs = reqwest::Certificate::from_pem_bundle(&pem).context("解析 CA 证书失败")?;
        ensure!(!certs.is_empty(), "CA 证书文件为空");
        for cert in certs {
            builder = builder.add_root_certificate(cert);
        }
    }
    builder.build().context("初始化 HTTP 客户端失败")
}

/// Builds a `tokio-tungstenite` `rustls` TLS connector honoring native roots + optional custom CA.
pub fn build_ws_connector(ca_cert_path: Option<&Path>) -> Result<Connector> {
    let mut roots = RootCertStore::empty();
    let native = rustls_native_certs::load_native_certs();
    for cert in native.certs {
        let _ = roots.add(cert);
    }
    if let Some(path) = ca_cert_path {
        let pem =
            fs::read(path).with_context(|| format!("读取 CA 证书失败: {}", path.display()))?;
        let mut added = 0usize;
        for item in CertificateDer::pem_slice_iter(&pem) {
            let der = item.context("解析 CA 证书失败")?;
            roots.add(der).context("加载 CA 证书失败")?;
            added += 1;
        }
        ensure!(added > 0, "CA 证书文件为空");
    }
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .context("初始化 TLS 协议版本失败")?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Connector::Rustls(Arc::new(config)))
}

/// Exponential reconnect backoff (`1s -> 2s -> 4s -> 8s -> 16s -> 30s`) with `0..=20%` jitter.
#[derive(Debug, Clone)]
pub struct BackoffSchedule {
    attempt: usize,
    base: Duration,
    cap: Duration,
}

impl BackoffSchedule {
    pub fn standard() -> Self {
        Self {
            attempt: 0,
            base: Duration::from_secs(1),
            cap: Duration::from_secs(30),
        }
    }

    pub fn custom(base: Duration, cap: Duration) -> Self {
        Self {
            attempt: 0,
            base,
            cap: cap.max(base),
        }
    }

    pub fn reset(&mut self) {
        self.attempt = 0;
    }

    pub fn next_delay(&mut self) -> Duration {
        let raw = if self.base == Duration::from_secs(1) && self.cap == Duration::from_secs(30) {
            let secs = BACKOFF_STEPS_SECS
                .get(self.attempt)
                .copied()
                .unwrap_or(*BACKOFF_STEPS_SECS.last().unwrap());
            Duration::from_secs(secs)
        } else {
            let factor = 1u32.checked_shl(self.attempt.min(5) as u32).unwrap_or(32);
            self.base.saturating_mul(factor).min(self.cap)
        };
        self.attempt = self.attempt.saturating_add(1);
        add_jitter(raw)
    }
}

fn add_jitter(base: Duration) -> Duration {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let extra_pct = u64::from(nanos % 21); // 0..=20%
    let base_ms = base.as_millis() as u64;
    let extra_ms = base_ms.saturating_mul(extra_pct) / 100;
    Duration::from_millis(base_ms.saturating_add(extra_ms))
}

/// Detects the local host name without adding extra OS-specific crate dependencies.
pub fn default_hostname() -> String {
    for key in ["HOSTNAME", "COMPUTERNAME"] {
        if let Ok(val) = std::env::var(key)
            && !val.trim().is_empty()
        {
            return val.trim().to_owned();
        }
    }
    #[cfg(unix)]
    if let Ok(raw) = fs::read_to_string("/etc/hostname")
        && !raw.trim().is_empty()
    {
        return raw.trim().to_owned();
    }
    "unknown-host".to_owned()
}

#[cfg(test)]
#[path = "transport_tests.rs"]
mod tests;
