use anyhow::{Context, Result, bail, ensure};
use lp_agent_proto::{AgentEndpoint, TransportKind};
use reqwest::Url;
use std::{
    fmt,
    net::{IpAddr, Ipv4Addr},
    path::PathBuf,
};

#[path = "config_proxies.rs"]
mod proxies;
pub use proxies::{ENV_TRUSTED_PROXIES, IpCidr, TrustedProxies};

/// Parsed target of a printer endpoint: either a private LAN URL or a local-agent URI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EndpointTarget {
    Network(Url),
    Agent(AgentEndpoint),
}

impl fmt::Display for EndpointTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network(url) => write!(f, "{url}"),
            Self::Agent(ep) => write!(f, "{ep}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortRange {
    pub start: u16,
    pub end: u16,
}

impl PortRange {
    pub const fn single(port: u16) -> Self {
        Self {
            start: port,
            end: port,
        }
    }

    pub const fn range(start: u16, end: u16) -> Self {
        Self { start, end }
    }

    pub const fn contains(self, port: u16) -> bool {
        port >= self.start && port <= self.end
    }
}

pub const DEFAULT_JOB_PAYLOAD_RETENTION_DAYS: u32 = 30;
pub const DEFAULT_AUDIT_RETENTION_DAYS: u32 = 180;
pub const MAX_RETENTION_DAYS: u32 = 36_500;

#[derive(Clone)]
pub struct Config {
    pub listen: String,
    pub database: PathBuf,
    pub token: String,
    pub allow_loopback: bool,
    /// Explicit opt-in: browser sessions over plain HTTP from other hosts.
    pub allow_http_login: bool,
    pub workers: usize,
    pub public_origin: Option<String>,
    /// Additional target ports explicitly allowed by `LP_ALLOWED_PORTS` beyond default print ports.
    pub allowed_ports: Vec<PortRange>,
    /// Retention period in days for expired finished job payloads (`0` disables cleanup).
    pub job_payload_retention_days: u32,
    /// Retention period in days for audit log entries (`0` disables cleanup).
    pub audit_retention_days: u32,
}

impl Config {
    pub fn load() -> Result<Self> {
        let token_file = std::env::var("LP_ADMIN_TOKEN_FILE")
            .context("请配置 LP_ADMIN_TOKEN_FILE，管理员访问密钥不提供默认值")?;
        let token = std::fs::read_to_string(token_file)
            .context("无法读取管理员密钥文件")?
            .trim()
            .to_owned();
        ensure!(
            token.len() >= 32 && token.len() <= 256 && token.bytes().all(|b| b.is_ascii_graphic()),
            "管理员密钥须为 32 到 256 位可见字符"
        );
        let workers = std::env::var("LP_WORKERS")
            .unwrap_or_else(|_| "4".into())
            .parse::<usize>()?;
        ensure!((1..=16).contains(&workers), "LP_WORKERS必须为1–16");
        let public_origin =
            Self::optional_web_origin(std::env::var("LP_PUBLIC_ORIGIN").ok().as_deref())?;
        let allowed_ports =
            Self::parse_allowed_ports(std::env::var("LP_ALLOWED_PORTS").ok().as_deref())?;
        let job_payload_retention_days = Self::parse_retention_days(
            "LP_JOB_PAYLOAD_RETENTION_DAYS",
            std::env::var("LP_JOB_PAYLOAD_RETENTION_DAYS")
                .ok()
                .as_deref(),
            DEFAULT_JOB_PAYLOAD_RETENTION_DAYS,
        )?;
        let audit_retention_days = Self::parse_retention_days(
            "LP_AUDIT_RETENTION_DAYS",
            std::env::var("LP_AUDIT_RETENTION_DAYS").ok().as_deref(),
            DEFAULT_AUDIT_RETENTION_DAYS,
        )?;
        let _ = Self::load_trusted_proxies()?;
        Ok(Self {
            listen: std::env::var("LP_LISTEN").unwrap_or_else(|_| "127.0.0.1:8080".into()),
            database: std::env::var("LP_DATABASE")
                .unwrap_or_else(|_| "work/platform.db".into())
                .into(),
            token,
            allow_loopback: std::env::var("LP_ALLOW_LOOPBACK").is_ok_and(|x| x == "1"),
            allow_http_login: std::env::var("LP_ALLOW_HTTP_LOGIN").is_ok_and(|x| x == "1"),
            workers,
            public_origin,
            allowed_ports,
            job_payload_retention_days,
            audit_retention_days,
        })
    }

    /// Parses optional `LP_TRUSTED_PROXIES` (comma-separated IPs or CIDRs; empty trusts none).
    pub fn parse_trusted_proxies(value: Option<&str>) -> Result<TrustedProxies> {
        TrustedProxies::parse(value)
    }

    /// Loads `LP_TRUSTED_PROXIES` from the environment.
    pub fn load_trusted_proxies() -> Result<TrustedProxies> {
        TrustedProxies::load()
    }

    /// Parses a retention setting in days (`0` disables cleanup; empty/whitespace uses `default`).
    pub fn parse_retention_days(name: &str, value: Option<&str>, default: u32) -> Result<u32> {
        let Some(raw) = value.map(str::trim).filter(|v| !v.is_empty()) else {
            return Ok(default);
        };
        let days: u32 = raw
            .parse()
            .with_context(|| format!("{name}须为 0–{MAX_RETENTION_DAYS} 的整数"))?;
        ensure!(
            days <= MAX_RETENTION_DAYS,
            "{name}须为 0–{MAX_RETENTION_DAYS} 的整数"
        );
        Ok(days)
    }

    /// Parses optional `LP_ALLOWED_PORTS` (comma-separated `port` or `start-end`, 1..=65535).
    pub fn parse_allowed_ports(value: Option<&str>) -> Result<Vec<PortRange>> {
        let Some(raw) = value.map(str::trim).filter(|v| !v.is_empty()) else {
            return Ok(Vec::new());
        };
        let mut ranges = Vec::new();
        for part in raw.split(',') {
            let token = part.trim();
            ensure!(
                !token.is_empty() && ranges.len() < 64,
                "LP_ALLOWED_PORTS 格式无效，请填写 1–65535 端口或范围"
            );
            let range = if let Some((start, end)) = token.split_once('-') {
                let start: u16 = start
                    .trim()
                    .parse()
                    .context("LP_ALLOWED_PORTS 格式无效，请填写 1–65535 端口或范围")?;
                let end: u16 = end
                    .trim()
                    .parse()
                    .context("LP_ALLOWED_PORTS 格式无效，请填写 1–65535 端口或范围")?;
                ensure!(
                    start >= 1 && start <= end,
                    "LP_ALLOWED_PORTS 格式无效，请填写 1–65535 端口或范围"
                );
                PortRange::range(start, end)
            } else {
                let port: u16 = token
                    .parse()
                    .context("LP_ALLOWED_PORTS 格式无效，请填写 1–65535 端口或范围")?;
                ensure!(
                    port >= 1,
                    "LP_ALLOWED_PORTS 格式无效，请填写 1–65535 端口或范围"
                );
                PortRange::single(port)
            };
            ranges.push(range);
        }
        Ok(ranges)
    }

    fn extra_port_allowed(&self, port: u16) -> bool {
        self.allowed_ports.iter().any(|range| range.contains(port))
    }

    /// Default printing ports match what the codebase's adapters actually use:
    /// TCP 9100 for RAW/Brother/Epson, 631 for IPP, and 631/443 for IPPS.
    pub fn port_allowed(&self, adapter: &str, scheme: &str, port: u16) -> bool {
        if port == 0 {
            return false;
        }
        match adapter {
            "epson_labelworks" => port == 9100,
            "raw_tcp" => port == 9100 || self.extra_port_allowed(port),
            a if crate::models::is_native_adapter(a) => {
                port == 9100 || self.extra_port_allowed(port)
            }
            "ipp" => {
                let default_ok = match scheme {
                    "ipp" => port == 631,
                    "ipps" => matches!(port, 631 | 443),
                    _ => false,
                };
                default_ok || self.extra_port_allowed(port)
            }
            _ => false,
        }
    }

    fn web_port_allowed(&self, scheme: &str, port: u16) -> bool {
        let default_ok = match scheme {
            "http" => port == 80,
            "https" => port == 443,
            _ => false,
        };
        default_ok || self.extra_port_allowed(port)
    }

    /// Parses an optional `LP_PUBLIC_ORIGIN`, treating empty or whitespace-only values as unset.
    pub fn optional_web_origin(value: Option<&str>) -> Result<Option<String>> {
        match value.map(str::trim).filter(|v| !v.is_empty()) {
            Some(origin) => Self::web_origin(origin).map(Some),
            None => Ok(None),
        }
    }

    pub fn web_origin(value: &str) -> Result<String> {
        let url = Url::parse(value).context("LP_PUBLIC_ORIGIN必须是完整的HTTPS站点地址")?;
        ensure!(
            url.scheme() == "https"
                && url.host_str().is_some()
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
                && url.path() == "/",
            "LP_PUBLIC_ORIGIN只接受HTTPS源地址，不含凭据、路径、查询或片段"
        );
        Ok(url.origin().ascii_serialization())
    }

    pub fn endpoint(&self, input: &str, adapter: &str) -> Result<Url> {
        let mut url = Url::parse(input).context("请输入完整的设备地址")?;
        ensure!(
            url.username().is_empty()
                && url.password().is_none()
                && url.fragment().is_none()
                && url.query().is_none(),
            "设备地址不能含凭据或参数"
        );
        let host = url
            .host_str()
            .context("设备地址缺少 IP")?
            .trim_matches(['[', ']']);
        let ip = host
            .parse::<IpAddr>()
            .context("设备地址须为 IP，不能用域名")?;
        ensure!(self.allowed(ip), "地址不在允许的内网范围内");
        match adapter {
            "ipp" => {
                ensure!(
                    matches!(url.scheme(), "ipp" | "ipps"),
                    "IPP 地址须以 ipp:// 或 ipps:// 开头"
                );
                ensure!(
                    !url.path().is_empty() && url.path() != "/",
                    "请填写完整的 IPP 打印路径"
                );
                ensure!(url.port() != Some(0), "端口不能为 0");
                let port = url.port().unwrap_or(631);
                ensure!(
                    self.port_allowed(adapter, url.scheme(), port),
                    "该端口不在允许范围内"
                );
                url.set_port(Some(port))
                    .map_err(|_| anyhow::anyhow!("IPP 端口无效"))?;
            }
            "raw_tcp" | "epson_labelworks" => {
                let port = url
                    .port()
                    .filter(|&p| p > 0)
                    .filter(|_| url.scheme() == "tcp")
                    .context("地址格式无效")?;
                ensure!(
                    url.path().is_empty() || url.path() == "/",
                    "设备地址不能包含路径"
                );
                url.set_path("");
                if adapter == "epson_labelworks" {
                    ensure!(ip.is_ipv4() && port == 9100, "请填写正确的设备地址");
                } else {
                    ensure!(
                        self.port_allowed(adapter, url.scheme(), port),
                        "该端口不在允许范围内"
                    );
                }
            }
            a if crate::models::is_native_adapter(a) => {
                let port = url
                    .port()
                    .filter(|&p| p > 0)
                    .filter(|_| url.scheme() == "tcp")
                    .context("地址格式无效")?;
                ensure!(
                    url.path().is_empty() || url.path() == "/",
                    "设备地址不能包含路径"
                );
                url.set_path("");
                ensure!(
                    self.port_allowed(adapter, url.scheme(), port),
                    "该端口不在允许范围内"
                );
            }
            _ => bail!("不支持该接入方式"),
        }
        Ok(url)
    }

    /// Whether the platform may talk to this address: private LAN ranges only;
    /// loopback, link-local, IPv4-mapped IPv6, and cloud metadata endpoints are rejected by default.
    pub fn allowed(&self, ip: IpAddr) -> bool {
        if is_cloud_metadata(ip) {
            return false;
        }
        if ip.is_loopback() {
            return self.allow_loopback;
        }
        match ip {
            IpAddr::V4(v) => {
                !v.is_link_local()
                    && !v.is_unspecified()
                    && !v.is_multicast()
                    && !v.is_broadcast()
                    && v.is_private()
            }
            IpAddr::V6(v) => {
                v.to_ipv4_mapped().is_none()
                    && !v.is_unicast_link_local()
                    && !v.is_unspecified()
                    && !v.is_multicast()
                    && (v.segments()[0] & 0xfe00) == 0xfc00
            }
        }
    }

    /// Validates a printer endpoint that may be either a LAN address or an `agent://` URI
    /// (USB, Bluetooth Classic, BLE, or Wi-Fi Direct).
    pub fn endpoint_target(&self, input: &str, adapter: &str) -> Result<EndpointTarget> {
        if input.starts_with("agent://") {
            let parsed: AgentEndpoint = input.parse().map_err(|e| {
                eprintln!("invalid agent endpoint ({input}): {e}");
                anyhow::anyhow!("代理设备地址无效")
            })?;
            ensure!(
                matches!(
                    parsed.transport,
                    TransportKind::Usb
                        | TransportKind::BtClassic
                        | TransportKind::Ble
                        | TransportKind::WifiDirect
                ),
                "暂不支持该代理连接方式"
            );
            ensure!(
                matches!(
                    adapter,
                    "brother_raster"
                        | "epson_labelworks"
                        | "brother_ql"
                        | "brother_ql2"
                        | "brother_fbpl"
                        | "brother_tdrj"
                        | "brother_vc500w"
                ),
                "该系列暂不支持经代理接入"
            );
            return Ok(EndpointTarget::Agent(parsed));
        }
        Ok(EndpointTarget::Network(self.endpoint(input, adapter)?))
    }

    pub fn printer(&self, p: &crate::model::PrinterInput) -> Result<()> {
        for (label, value, max) in [
            ("名称", &p.name, 120),
            ("厂商", &p.manufacturer, 80),
            ("型号", &p.model, 120),
            ("位置", &p.location, 200),
        ] {
            ensure!(
                value.len() <= max && !value.chars().any(char::is_control),
                "{label}过长或包含控制字符"
            );
        }
        ensure!(!p.name.trim().is_empty(), "设备名称不能为空");
        let target = self.endpoint_target(&p.endpoint, &p.adapter)?;
        match target {
            EndpointTarget::Network(endpoint) => {
                if crate::models::is_native_adapter(&p.adapter) {
                    let model = crate::models::find(&p.adapter, &p.model)
                        .context("暂不支持该型号，请改用 IPP 或 RAW")?;
                    ensure!(model.has_network(), "该机型需通过代理接入");
                    model.validate_configured_width(p.media_width_mm)?;
                }
                if let Some(web) = &p.web_url {
                    let url = Url::parse(web).context("管理地址无效")?;
                    ensure!(
                        matches!(url.scheme(), "http" | "https")
                            && url.host_str() == endpoint.host_str()
                            && url.username().is_empty()
                            && url.password().is_none()
                            && url.fragment().is_none(),
                        "管理地址须与设备同 IP 且不含凭据"
                    );
                    let web_port = url.port_or_known_default().context("管理地址端口无效")?;
                    ensure!(
                        self.web_port_allowed(url.scheme(), web_port),
                        "管理地址端口不在允许范围内"
                    );
                }
            }
            EndpointTarget::Agent(ep) => {
                let model = crate::models::find(&p.adapter, &p.model).context("暂不支持该型号")?;
                ensure!(
                    crate::agent::is_agent_model_for_transport(model, ep.transport),
                    "该机型不支持此代理连接方式"
                );
                model.validate_configured_width(p.media_width_mm)?;
                ensure!(p.web_url.is_none(), "代理设备不支持管理地址");
            }
        }
        Ok(())
    }
}

fn is_cloud_metadata(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            v == Ipv4Addr::new(169, 254, 169, 254)
                || v == Ipv4Addr::new(169, 254, 170, 2)
                || v == Ipv4Addr::new(169, 254, 169, 123)
                || v == Ipv4Addr::new(100, 100, 100, 200)
                || v == Ipv4Addr::new(192, 0, 0, 192)
        }
        IpAddr::V6(v) => {
            // AWS EC2 IPv6 instance metadata / internal services (fd00:ec2::/32).
            let s = v.segments();
            (s[0] == 0xfd00 && s[1] == 0x0ec2)
                || v.to_ipv4_mapped()
                    .is_some_and(|v4| is_cloud_metadata(IpAddr::V4(v4)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    pub fn config() -> Config {
        Config {
            listen: "127.0.0.1:0".into(),
            database: ":memory:".into(),
            token: "x".repeat(40),
            allow_loopback: false,
            allow_http_login: false,
            workers: 2,
            public_origin: None,
            allowed_ports: Vec::new(),
            job_payload_retention_days: DEFAULT_JOB_PAYLOAD_RETENTION_DAYS,
            audit_retention_days: DEFAULT_AUDIT_RETENTION_DAYS,
        }
    }
    #[test]
    fn endpoint_policy_blocks_metadata_dns_credentials_and_injected_schemes() {
        let c = config();
        for url in [
            "ipp://169.254.169.254/print",
            "ipp://169.254.170.2/print",
            "ipp://169.254.1.10/print",
            "ipp://100.100.100.200/print",
            "ipp://192.0.0.192/print",
            "ipp://[fd00:ec2::254]/print",
            "ipp://[fe80::1]/print",
            "ipp://127.0.0.1/print",
            "ipp://[::1]/print",
            "ipp://example.com/print",
            "ipp://user:pass@10.1.1.2/print",
            "http://10.1.1.2/print",
            "ipp://[::ffff:127.0.0.1]/print",
            "ipp://[::ffff:10.1.1.2]/print",
            "ipp://[::ffff:169.254.169.254]/print",
        ] {
            assert!(c.endpoint(url, "ipp").is_err(), "{url}");
        }
        assert!(c.endpoint("ipp://192.168.10.2/ipp/print", "ipp").is_ok());
        assert!(c.endpoint("ipps://[fd00::1]:631/ipp/print", "ipp").is_ok());
        assert!(
            c.endpoint("ipps://192.168.10.2:443/ipp/print", "ipp")
                .is_ok()
        );
        assert!(c.endpoint("tcp://10.1.1.2:9100", "raw_tcp").is_ok());
        assert!(c.endpoint("tcp://10.1.1.2:9100", "brother_raster").is_ok());
        assert!(
            c.endpoint("tcp://10.1.1.2:9100", "epson_labelworks")
                .is_ok()
        );
        assert!(c.endpoint("tcp://10.1.1.2", "raw_tcp").is_err());
    }

    #[test]
    fn endpoint_policy_restricts_ports_by_default_and_honors_explicit_overrides() {
        let c = config();
        for (adapter, url) in [
            ("raw_tcp", "tcp://10.1.1.2:22"),
            ("raw_tcp", "tcp://10.1.1.2:6379"),
            ("raw_tcp", "tcp://10.1.1.2:8080"),
            ("raw_tcp", "tcp://10.1.1.2:9101"),
            ("brother_raster", "tcp://10.1.1.2:9101"),
            ("ipp", "ipp://10.1.1.2:80/ipp/print"),
            ("ipp", "ipp://10.1.1.2:443/ipp/print"),
            ("ipp", "ipp://10.1.1.2:8080/ipp/print"),
            ("ipp", "ipps://10.1.1.2:8443/ipp/print"),
        ] {
            let err = c.endpoint(url, adapter).unwrap_err();
            assert!(err.to_string().contains("端口"), "{adapter} {url}: {err}");
        }

        let mut relaxed = config();
        relaxed.allowed_ports = Config::parse_allowed_ports(Some("9101-9103, 8631, 8080")).unwrap();
        assert!(relaxed.endpoint("tcp://10.1.1.2:9101", "raw_tcp").is_ok());
        assert!(relaxed.endpoint("tcp://10.1.1.2:9103", "raw_tcp").is_ok());
        assert!(relaxed.endpoint("tcp://10.1.1.2:9104", "raw_tcp").is_err());
        assert!(
            relaxed
                .endpoint("ipp://10.1.1.2:8631/ipp/print", "ipp")
                .is_ok()
        );
        assert!(relaxed.endpoint("tcp://10.1.1.2:22", "raw_tcp").is_err());
        // Epson native protocol uses fixed UDP/TCP 9100 regardless of extra port overrides.
        assert!(
            relaxed
                .endpoint("tcp://10.1.1.2:9101", "epson_labelworks")
                .is_err()
        );

        for bad in ["0", "9105-9101", "abc", "9101,,9102", "9101-99999", "-1"] {
            assert!(Config::parse_allowed_ports(Some(bad)).is_err(), "{bad}");
        }
        assert!(Config::parse_allowed_ports(None).unwrap().is_empty());
        assert!(Config::parse_allowed_ports(Some("  ")).unwrap().is_empty());
    }

    #[test]
    fn optional_web_origin_treats_empty_and_whitespace_as_unset() {
        assert_eq!(Config::optional_web_origin(None).unwrap(), None);
        assert_eq!(Config::optional_web_origin(Some("")).unwrap(), None);
        assert_eq!(Config::optional_web_origin(Some("   \t\n ")).unwrap(), None);
        assert_eq!(
            Config::optional_web_origin(Some("  https://labels.example.test/  ")).unwrap(),
            Some("https://labels.example.test".into())
        );
        assert!(Config::optional_web_origin(Some("http://labels.example.test")).is_err());
    }

    #[test]
    fn retention_days_parsing_supports_defaults_disable_and_rejects_invalid_values() {
        assert_eq!(
            Config::parse_retention_days("LP_JOB_PAYLOAD_RETENTION_DAYS", None, 30).unwrap(),
            30
        );
        assert_eq!(
            Config::parse_retention_days("LP_JOB_PAYLOAD_RETENTION_DAYS", Some("  "), 30).unwrap(),
            30
        );
        assert_eq!(
            Config::parse_retention_days("LP_JOB_PAYLOAD_RETENTION_DAYS", Some("0"), 30).unwrap(),
            0
        );
        assert_eq!(
            Config::parse_retention_days("LP_AUDIT_RETENTION_DAYS", Some("365"), 180).unwrap(),
            365
        );
        assert_eq!(
            Config::parse_retention_days("LP_AUDIT_RETENTION_DAYS", Some("36500"), 180).unwrap(),
            36_500
        );
        for bad in ["-1", "abc", "36501", "30d", "1.5"] {
            assert!(
                Config::parse_retention_days("LP_AUDIT_RETENTION_DAYS", Some(bad), 180).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn endpoint_target_accepts_wifi_direct_for_supported_models_only() {
        let c = config();
        let target = c
            .endpoint_target("agent://ag_wd/wifi_direct/020000112233", "brother_ql")
            .unwrap();
        assert_eq!(target.to_string(), "agent://ag_wd/wifi_direct/020000112233");
        let ok_printer = crate::model::PrinterInput {
            name: "QL-810W-WD".into(),
            manufacturer: "Brother".into(),
            model: "QL-810W".into(),
            location: String::new(),
            adapter: "brother_ql".into(),
            endpoint: "agent://ag_wd/wifi_direct/020000112233".into(),
            web_url: None,
            media_width_mm: Some(62),
            enabled: true,
        };
        assert!(c.printer(&ok_printer).is_ok());

        let bad_fbpl = crate::model::PrinterInput {
            name: "TD-4650-WD".into(),
            manufacturer: "Brother".into(),
            model: "TD-4650TNWB".into(),
            location: String::new(),
            adapter: "brother_fbpl".into(),
            endpoint: "agent://ag_wd/wifi_direct/020000112244".into(),
            web_url: None,
            media_width_mm: None,
            enabled: true,
        };
        assert!(c.printer(&bad_fbpl).is_err());
    }
}
