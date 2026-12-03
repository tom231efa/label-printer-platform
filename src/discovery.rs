//! Finds printers in an address range and proposes how to connect each one.
//!
//! Every address is asked what it is, read-only: the standard printer MIB over SNMP and the Epson
//! LabelWorks identity query over UDP. A model in the model table gets its native connection. Anything
//! else is offered through IPP when the standard `/ipp/print` path answers, or as a RAW port.
use crate::{
    AppState,
    config::Config,
    error::{ApiResult, AppError},
    models::{self, Proof},
    protocol::{
        brother_fbpl, brother_ql, brother_vc500w, epson, ipp::IppClient, printer_mib, snmp,
    },
};
use anyhow::{Context, Result, bail, ensure};
use axum::{Json, Router, extract::State, http::HeaderMap, routing::get};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    borrow::Cow,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{Arc, OnceLock},
    time::Duration,
};

#[path = "discovery_mdns.rs"]
pub mod mdns;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::Semaphore,
    task::JoinSet,
    time::timeout,
};

/// Most addresses one search may cover.
pub const LIMIT: usize = 1024;
const PARALLEL: usize = 64;
const ANSWER: Duration = Duration::from_millis(700);
const CONNECT: Duration = Duration::from_millis(600);
const IPP_ANSWER: Duration = Duration::from_secs(4);
/// The path every IPP Everywhere printer serves (PWG 5100.14).
const IPP_PATH: &str = "/ipp/print";

#[derive(Clone, Copy)]
pub struct Ports {
    pub snmp: u16,
    /// RAW printing over TCP and the Epson LabelWorks queries over UDP share this number.
    pub raw: u16,
    pub ipp: u16,
}
impl Default for Ports {
    fn default() -> Self {
        Self {
            snmp: snmp::PORT,
            raw: 9100,
            ipp: 631,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Found {
    pub address: Ipv4Addr,
    /// What the device calls itself.
    pub reported: Option<String>,
    pub manufacturer: String,
    pub model: String,
    /// None when the device answered but offers nothing this platform can print through.
    pub adapter: Option<&'static str>,
    pub endpoint: Option<String>,
    pub media_width_mm: Option<u8>,
    /// `device`, `official`: a model-table entry and its proof. `standard`: IPP. `raw`: an identified
    /// printer with a RAW port. `unidentified`: an open RAW port and nothing else.
    pub support: &'static str,
    pub note: Cow<'static, str>,
}

/// The addresses of `a.b.c.d/nn`, `a.b.c.d-e` and single addresses, separated by commas or spaces.
pub fn addresses(range: &str, config: &Config) -> Result<Vec<Ipv4Addr>> {
    let mut all = Vec::new();
    for part in range
        .split(|c: char| c == ',' || c == '，' || c == ';' || c.is_whitespace())
        .filter(|part| !part.is_empty())
    {
        let (first, last) = span(part)?;
        ensure!(
            usize::try_from(last - first).is_ok_and(|more| all.len() + more < LIMIT),
            "一次最多查找 {LIMIT} 个地址"
        );
        all.extend((first..=last).map(Ipv4Addr::from));
    }
    ensure!(!all.is_empty(), "请填写网段，例如 192.168.1.0/24");
    all.sort_unstable();
    all.dedup();
    ensure!(
        all.iter().all(|ip| config.allowed(IpAddr::V4(*ip))),
        "仅支持查找内网地址"
    );
    Ok(all)
}

/// First and last host of one part of a range.
fn span(part: &str) -> Result<(u32, u32)> {
    if let Some((base, prefix)) = part.split_once('/') {
        let base = u32::from(base.parse::<Ipv4Addr>().context("网段格式不对")?);
        let prefix: u32 = prefix.parse().context("网段格式不对")?;
        ensure!(prefix <= 32, "前缀长度无效");
        let size = 1_u64 << (32 - prefix);
        ensure!(size <= LIMIT as u64, "网段过大");
        let network = base & !((size - 1) as u32);
        let last = network + (size - 1) as u32;
        // The network and broadcast addresses of a subnet are not hosts.
        return Ok(if size > 2 {
            (network + 1, last - 1)
        } else {
            (network, last)
        });
    }
    if let Some((first, last)) = part.split_once('-') {
        let first: Ipv4Addr = first.parse().context("网段格式不对")?;
        let last = match last.parse::<u8>() {
            Ok(octet) => {
                let [a, b, c, _] = first.octets();
                Ipv4Addr::new(a, b, c, octet)
            }
            Err(_) => last.parse().context("网段格式不对")?,
        };
        ensure!(first <= last, "起始地址大于结束地址");
        return Ok((first.into(), last.into()));
    }
    let single = u32::from(part.parse::<Ipv4Addr>().context("网段格式不对")?);
    Ok((single, single))
}

async fn open(ip: Ipv4Addr, port: u16) -> bool {
    matches!(
        timeout(CONNECT, TcpStream::connect((ip, port))).await,
        Ok(Ok(_))
    )
}

/// "Brother PT-P950NW" → ("Brother", "PT-P950NW").
pub(crate) fn make_and_model(text: &str) -> (String, String) {
    match text.split_once(' ') {
        Some((make, model)) => (make.to_owned(), model.trim().to_owned()),
        None => (String::new(), text.to_owned()),
    }
}

fn native(ip: Ipv4Addr, reported: String, model: &'static models::Model) -> Found {
    if !model.has_network() {
        return Found {
            address: ip,
            reported: Some(reported),
            manufacturer: model.manufacturer.to_owned(),
            model: model.name.to_owned(),
            adapter: None,
            endpoint: None,
            media_width_mm: None,
            support: "local_agent",
            note: Cow::Borrowed("需通过代理接入"),
        };
    }
    Found {
        address: ip,
        reported: Some(reported),
        manufacturer: model.manufacturer.to_owned(),
        model: model.name.to_owned(),
        adapter: Some(model.adapter),
        endpoint: Some(format!("tcp://{ip}:{}", model.port)),
        media_width_mm: (model.default_width > 0).then_some(model.default_width),
        support: match model.proof {
            Proof::Device => "device",
            Proof::Official => "official",
        },
        note: Cow::Borrowed(match model.proof {
            Proof::Device | Proof::Official => "已支持直连",
        }),
    }
}

/// Queries Brother's read-only OEM SNMP 32-byte status OID to resolve exact `(series, model)`
/// codes (including dual-DPI TD-23xxD variants whose Printer MIB omits DPI) without touching TCP.
async fn identify_brother_oem_snmp(
    ip: Ipv4Addr,
    ports: Ports,
) -> Option<(String, &'static models::Model)> {
    let quick_snmp = snmp::Patience {
        attempts: 1,
        wait: Duration::from_millis(200),
    };
    if let Ok(snmp::Value::Bytes(block)) = snmp::get(
        SocketAddr::new(ip.into(), ports.snmp),
        &brother_ql::BROTHER_SNMP_STATUS_OID,
        quick_snmp,
    )
    .await
        && block.len() == 32
        && block[..3] == [0x80, 0x20, 0x42]
        && let Some(model) = models::brother_by_status_codes(block[3], block[4])
    {
        return Some((format!("Brother {}", model.name), model));
    }
    None
}

/// Read-only TCP 9100 `ESC i S` 32-byte raster status fallback for SNMP-less Brother raster models.
async fn identify_brother_raster_tcp(
    ip: Ipv4Addr,
    ports: Ports,
) -> Option<(String, &'static models::Model)> {
    let mut stream = timeout(CONNECT, TcpStream::connect((ip, ports.raw)))
        .await
        .ok()?
        .ok()?;
    let block = timeout(Duration::from_millis(250), async {
        stream.write_all(&[0x1B, 0x69, 0x53]).await.ok()?;
        let mut frame = [0_u8; 32];
        stream.read_exact(&mut frame).await.ok()?;
        Some(frame)
    })
    .await
    .ok()??;
    if block[..3] != [0x80, 0x20, 0x42] {
        return None;
    }
    let model = models::brother_by_status_codes(block[3], block[4])?;
    Some((format!("Brother {}", model.name), model))
}

/// Read-only TCP 9100 `/config.xml` probe for Brother VC-500W.
async fn identify_brother_vc500w_tcp(
    ip: Ipv4Addr,
    ports: Ports,
) -> Option<(String, &'static models::Model)> {
    let quick = brother_vc500w::Vc500wLinkTimeouts {
        connect: CONNECT,
        read_ack: Duration::from_millis(500),
        write_chunk: Duration::from_millis(500),
        ..brother_vc500w::Vc500wLinkTimeouts::DEFAULT
    };
    let cfg = brother_vc500w::net::probe_config_at(SocketAddr::new(ip.into(), ports.raw), quick)
        .await
        .ok()?;
    let matched = brother_vc500w::matches_model_name(&cfg.model_name)
        || brother_vc500w::matches_mdns_name(&cfg.model_name);
    if !matched {
        return None;
    }
    let model = models::find(models::ADAPTER_BROTHER_VC500W, brother_vc500w::VC_500W.name)?;
    Some((cfg.display_name(), model))
}

/// Best-effort read-only identification for SNMP-less or ambiguous Brother devices whose TCP 9100
/// port is open: checks Brother OEM SNMP status block (when requested), then FBPL `<ESC>!S` + `~!T`,
/// then a fresh-connection raster `ESC i S` status read, then VC-500W `/config.xml`.
async fn identify_brother_fallback(
    ip: Ipv4Addr,
    ports: Ports,
    try_snmp: bool,
) -> Option<(String, &'static models::Model)> {
    if try_snmp && let Some(found) = identify_brother_oem_snmp(ip, ports).await {
        return Some(found);
    }
    if let Ok(Ok(mut stream)) = timeout(CONNECT, TcpStream::connect((ip, ports.raw))).await
        && let Ok(status) =
            brother_fbpl::request_extended_status(&mut stream, Duration::from_millis(250)).await
        && status.can_print()
        && let Ok((reported, matched)) =
            brother_fbpl::request_model_name(&mut stream, Duration::from_millis(400)).await
        && let Some(model) = matched
            .and_then(|spec| models::find(models::ADAPTER_BROTHER_FBPL, spec.name))
            .or_else(|| models::identify(&reported))
    {
        return Some((reported, model));
    }
    if let Some(found) = identify_brother_raster_tcp(ip, ports).await {
        return Some(found);
    }
    identify_brother_vc500w_tcp(ip, ports).await
}

fn is_ambiguous_brother_name(described: Option<&str>) -> bool {
    described.is_some_and(|text| {
        text.trim()
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("Brother"))
            && models::listed(text).is_none()
    })
}

async fn examine(ip: Ipv4Addr, ports: Ports, ipp: IppClient) -> Option<Found> {
    let (described, labelworks) = tokio::join!(
        printer_mib::model(SocketAddr::new(ip.into(), ports.snmp)),
        epson::reported_model(SocketAddr::new(ip.into(), ports.raw), ANSWER),
    );
    if let Ok(name) = labelworks {
        let reported = format!("EPSON {name}");
        return Some(match models::identify(&reported) {
            Some(model) => native(ip, reported, model),
            None => Found {
                address: ip,
                reported: Some(reported),
                manufacturer: "Epson".into(),
                model: name,
                adapter: None,
                endpoint: None,
                media_width_mm: None,
                support: "unidentified",
                note: Cow::Borrowed("型号暂不支持直连"),
            },
        });
    }
    if let Some(model) = described.as_deref().and_then(models::identify) {
        return Some(native(ip, described?, model));
    }
    let ambiguous_brother = is_ambiguous_brother_name(described.as_deref());
    if ambiguous_brother && let Some((reported, model)) = identify_brother_oem_snmp(ip, ports).await
    {
        return Some(native(ip, described.unwrap_or(reported), model));
    }
    // Print ports are only touched for devices that did not identify themselves as a known model.
    let (has_ipp, has_raw) = tokio::join!(open(ip, ports.ipp), open(ip, ports.raw));
    if has_ipp {
        let endpoint = format!("ipp://{ip}:{}{IPP_PATH}", ports.ipp);
        if let Ok(Ok(found)) = timeout(IPP_ANSWER, ipp.inspect(&endpoint)).await {
            let reported = found.make_and_model.or(described);
            let (manufacturer, model) = make_and_model(reported.as_deref().unwrap_or_default());
            return Some(Found {
                address: ip,
                reported,
                manufacturer,
                model,
                adapter: Some("ipp"),
                endpoint: Some(endpoint),
                media_width_mm: None,
                support: "standard",
                note: Cow::Borrowed("标准 IPP 接入"),
            });
        }
    }
    if has_raw
        && (described.is_none() || ambiguous_brother)
        && let Some((reported, model)) =
            identify_brother_fallback(ip, ports, described.is_none()).await
    {
        return Some(native(ip, described.unwrap_or(reported), model));
    }
    let (manufacturer, model) = make_and_model(described.as_deref().unwrap_or_default());
    // A catalogued model explains why it is offered as RAW only.
    let catalogued = described.as_deref().and_then(models::listed);
    let found = |adapter, endpoint, support, note: &'static str| Found {
        address: ip,
        reported: described.clone(),
        manufacturer: manufacturer.clone(),
        model: model.clone(),
        adapter,
        endpoint,
        media_width_mm: None,
        support,
        note: Cow::Borrowed(catalogued.map_or(note, |group| group.note)),
    };
    let raw = || Some(format!("tcp://{ip}:{}", ports.raw));
    match (has_raw, described.is_some()) {
        (true, true) => Some(found(
            Some("raw_tcp"),
            raw(),
            "raw",
            "RAW 接入：仅发送已编码文件",
        )),
        (true, false) => Some(found(
            Some("raw_tcp"),
            raw(),
            "unidentified",
            "端口开放但型号未知，请确认后添加",
        )),
        (false, true) => Some(found(None, None, "unidentified", "未检测到打印端口")),
        (false, false) => None,
    }
}

/// Merges mDNS VC-500W hits scoped to `targets`: upgrades entries or adds a port-9100 EWS hint
/// when mDNS advertised a VC-500W whose TCP 9100 port is currently closed.
pub(crate) async fn merge_mdns_vc500w_hits(
    found: &mut Vec<Found>,
    targets: &[Ipv4Addr],
    hits: Vec<mdns::MdnsVc500wHit>,
    ports: Ports,
) {
    let Some(vc_model) = models::find(models::ADAPTER_BROTHER_VC500W, brother_vc500w::VC_500W.name)
    else {
        return;
    };
    for hit in hits {
        if !targets.contains(&hit.address) {
            continue;
        }
        if found
            .iter()
            .any(|item| item.address == hit.address && item.adapter == Some(vc_model.adapter))
        {
            continue;
        }
        let item = if let Some((reported, model)) =
            identify_brother_vc500w_tcp(hit.address, ports).await
        {
            native(hit.address, reported, model)
        } else {
            Found {
                address: hit.address,
                reported: Some(hit.reported),
                manufacturer: vc_model.manufacturer.to_owned(),
                model: vc_model.name.to_owned(),
                adapter: None,
                endpoint: None,
                media_width_mm: None,
                support: "unidentified",
                note: Cow::Owned(format!(
                    "打印端口未开启，请访问 https://{} 开启",
                    hit.address
                )),
            }
        };
        if let Some(slot) = found
            .iter_mut()
            .find(|existing| existing.address == hit.address)
        {
            *slot = item;
        } else {
            found.push(item);
        }
    }
}

/// Probes a single LAN address read-only using the same identification pipeline as `scan`.
pub async fn identify(ip: Ipv4Addr, ports: Ports, ipp: &IppClient) -> Option<Found> {
    examine(ip, ports, ipp.clone()).await
}

/// Optional user overrides supplied alongside an address for auto-detected printer creation.
pub struct AutoPrinterOverrides<'a> {
    pub raw_target: &'a str,
    pub name: &'a str,
    pub location: &'a str,
    pub web_url: Option<String>,
    pub media_width_mm: Option<u8>,
    pub enabled: bool,
}

fn parse_auto_address(state: &AppState, raw: &str) -> ApiResult<(IpAddr, Option<u16>)> {
    if raw.contains("://") {
        let url = reqwest::Url::parse(raw).map_err(|_| AppError::bad("请填写有效的设备地址"))?;
        if !matches!(url.scheme(), "tcp" | "ipp" | "ipps") {
            return Err(AppError::bad("请填写设备 IP 地址"));
        }
        if !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(AppError::bad("设备地址不能含凭据或参数"));
        }
        if !url.path().is_empty() && url.path() != "/" {
            return Err(AppError::bad("设备地址不能包含路径"));
        }
        let host = url
            .host_str()
            .ok_or_else(|| AppError::bad("设备地址缺少 IP"))?
            .trim_matches(['[', ']']);
        let ip = host
            .parse::<IpAddr>()
            .map_err(|_| AppError::bad("设备地址须为 IP，不能用域名"))?;
        let port = if url.scheme() == "tcp" {
            if let Some(port) = url.port() {
                if !state.config.port_allowed("raw_tcp", "tcp", port) {
                    return Err(AppError::bad("该端口不在允许范围内"));
                }
                Some(port)
            } else {
                None
            }
        } else {
            None
        };
        return Ok((ip, port));
    }
    if let Ok(ip) = raw.trim_matches(['[', ']']).parse::<IpAddr>() {
        return Ok((ip, None));
    }
    if let Ok(sock) = raw.parse::<std::net::SocketAddrV4>() {
        let port = sock.port();
        if !state.config.port_allowed("raw_tcp", "tcp", port) {
            return Err(AppError::bad("该端口不在允许范围内"));
        }
        return Ok((IpAddr::V4(*sock.ip()), Some(port)));
    }
    Err(AppError::bad("设备地址须为 IP，不能用域名"))
}

fn auto_printer_name(custom: &str, model: &str, adapter: &str, host: &str) -> String {
    if !custom.trim().is_empty() {
        return custom.trim().to_owned();
    }
    let label = if !model.is_empty() {
        model
    } else if adapter == "ipp" {
        "IPP"
    } else {
        "RAW"
    };
    format!("{label} {host}").trim().to_owned()
}

/// Identifies a LAN printer from an address (or IPP URL) and builds a validated `PrinterInput`.
pub async fn resolve_auto_printer(
    state: &AppState,
    input: AutoPrinterOverrides<'_>,
) -> ApiResult<crate::model::PrinterInput> {
    let raw_target = input.raw_target.trim();
    if raw_target.is_empty() {
        return Err(AppError::bad("请填写 IP 地址"));
    }
    if raw_target.starts_with("agent://") {
        return Err(AppError::bad("代理设备不支持自动识别"));
    }
    for (label, value, max) in [("名称", input.name, 120), ("位置", input.location, 200)] {
        if value.len() > max || value.chars().any(char::is_control) {
            return Err(AppError::bad(format!("{label}过长或包含控制字符")));
        }
    }
    if (raw_target.starts_with("ipp://") || raw_target.starts_with("ipps://"))
        && let Ok(parsed) = reqwest::Url::parse(raw_target)
        && !parsed.path().is_empty()
        && parsed.path() != "/"
    {
        let endpoint = state
            .config
            .endpoint(raw_target, "ipp")
            .map_err(|e| AppError::bad_err("auto printer invalid ipp endpoint", e))?;
        let inspected = timeout(IPP_ANSWER, state.ipp.inspect(endpoint.as_str()))
            .await
            .map_err(|_| AppError::conflict("设备无响应，请检查地址或手动选择"))?
            .map_err(|e| {
                let _ = crate::error::log_user_message("auto printer ipp inspect failed", &e);
                AppError::conflict("设备无响应，请检查地址或手动选择")
            })?;
        let (manufacturer, model) =
            make_and_model(inspected.make_and_model.as_deref().unwrap_or_default());
        let host = endpoint
            .host_str()
            .unwrap_or_default()
            .trim_matches(['[', ']']);
        return Ok(crate::model::PrinterInput {
            name: auto_printer_name(input.name, &model, "ipp", host),
            manufacturer,
            model,
            location: input.location.trim().to_owned(),
            adapter: "ipp".into(),
            endpoint: endpoint.to_string(),
            web_url: input.web_url,
            media_width_mm: None,
            enabled: input.enabled,
        });
    }
    let (ip, custom_port) = parse_auto_address(state, raw_target)?;
    if !state.config.allowed(ip) {
        return Err(AppError::bad("地址不在允许的内网范围内"));
    }
    let IpAddr::V4(v4) = ip else {
        return Err(AppError::conflict("未识别机型，请手动选择类型"));
    };
    let mut ports = Ports::default();
    if let Some(port) = custom_port {
        ports.raw = port;
    }
    let found = identify(v4, ports, &state.ipp)
        .await
        .ok_or_else(|| AppError::conflict("设备无响应，请检查地址或手动选择"))?;
    if found.support == "local_agent" {
        return Err(AppError::bad("该机型需通过代理接入"));
    }
    let (Some(adapter), Some(endpoint)) = (found.adapter, found.endpoint) else {
        return Err(AppError::conflict("未识别机型，请手动选择类型"));
    };
    if found.support == "unidentified" {
        return Err(AppError::conflict("未识别机型，请手动选择类型"));
    }
    Ok(crate::model::PrinterInput {
        name: auto_printer_name(
            input.name,
            &found.model,
            adapter,
            &found.address.to_string(),
        ),
        manufacturer: found.manufacturer,
        model: found.model,
        location: input.location.trim().to_owned(),
        adapter: adapter.to_owned(),
        endpoint,
        web_url: input.web_url,
        media_width_mm: input.media_width_mm.or(found.media_width_mm),
        enabled: input.enabled,
    })
}

/// Examines every address, a bounded number at a time, and returns what answered in address order.
pub async fn scan(addresses: Vec<Ipv4Addr>, ports: Ports, ipp: &IppClient) -> Vec<Found> {
    let mdns_future = async {
        if ports.raw == brother_vc500w::VC500W_TCP_PORT
            && addresses.iter().any(|ip| !ip.is_loopback())
        {
            mdns::browse_vc500w().await
        } else {
            Vec::new()
        }
    };
    let scan_future = async {
        let limit = Arc::new(Semaphore::new(PARALLEL));
        let mut tasks = JoinSet::new();
        for &ip in &addresses {
            let (limit, ipp) = (limit.clone(), ipp.clone());
            tasks.spawn(async move {
                let _slot = limit.acquire().await.ok()?;
                examine(ip, ports, ipp).await
            });
        }
        tasks
            .join_all()
            .await
            .into_iter()
            .flatten()
            .collect::<Vec<Found>>()
    };
    let (mut found, mdns_hits) = tokio::join!(scan_future, mdns_future);
    if !mdns_hits.is_empty() {
        merge_mdns_vc500w_hits(&mut found, &addresses, mdns_hits, ports).await;
    }
    found.sort_unstable_by_key(|item| item.address);
    found
}

/// The /24 networks worth offering: those of the configured printers, then the server's own
/// (not in a container, where that is the container network).
pub async fn suggestions(config: &Config, endpoints: &[String]) -> Vec<String> {
    let mut hosts: Vec<Ipv4Addr> = endpoints.iter().filter_map(|e| host(e)).collect();
    if !in_container()
        && let Some(own) = own_address().await
    {
        hosts.push(own);
    }
    let mut ranges = Vec::new();
    for ip in hosts {
        let [a, b, c, _] = ip.octets();
        let range = format!("{a}.{b}.{c}.0/24");
        if config.allowed(IpAddr::V4(ip)) && !ip.is_loopback() && !ranges.contains(&range) {
            ranges.push(range);
        }
    }
    ranges
}

/// Inside a container the server's own address is on the container network, never the printers'.
fn in_container() -> bool {
    ["/.dockerenv", "/run/.containerenv"]
        .iter()
        .any(|marker| std::path::Path::new(marker).exists())
}

/// The IPv4 host of a printer endpoint.
pub fn host(endpoint: &str) -> Option<Ipv4Addr> {
    reqwest::Url::parse(endpoint).ok()?.host_str()?.parse().ok()
}

/// The address this server would use towards the LAN. Connecting a datagram socket sends nothing.
async fn own_address() -> Option<Ipv4Addr> {
    let socket = tokio::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .await
        .ok()?;
    socket
        .connect((Ipv4Addr::new(192, 0, 2, 1), 9))
        .await
        .ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) => Some(ip),
        IpAddr::V6(_) => None,
    }
}

/// One search at a time: a second one would only double the traffic to the same devices.
pub fn exclusive() -> Result<tokio::sync::MutexGuard<'static, ()>> {
    static BUSY: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    match BUSY.try_lock() {
        Ok(guard) => Ok(guard),
        Err(_) => bail!("正在查找设备，请稍候"),
    }
}

fn cached_models() -> &'static crate::web_assets::CachedJson {
    static CACHE: OnceLock<crate::web_assets::CachedJson> = OnceLock::new();
    CACHE.get_or_init(|| crate::web_assets::CachedJson::from_value(&models::table()))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/models",
            get(|headers: HeaderMap| async move { cached_models().response(&headers) }),
        )
        .route("/discovery", get(ranges).post(search))
}

fn endpoints(state: &AppState) -> Result<Vec<(String, String, Option<Ipv4Addr>)>> {
    Ok(state
        .store
        .printers()?
        .into_iter()
        .map(|p| {
            let address = host(&p.config.endpoint);
            (p.id, p.config.name, address)
        })
        .collect())
}

async fn ranges(State(state): State<AppState>) -> ApiResult<Json<Value>> {
    let known: Vec<String> = state
        .store
        .printers()?
        .into_iter()
        .map(|p| p.config.endpoint)
        .collect();
    Ok(Json(json!({
        "ranges": suggestions(&state.config, &known).await,
        "limit": LIMIT,
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Search {
    range: String,
}

async fn search(
    State(state): State<AppState>,
    Json(input): Json<Search>,
) -> ApiResult<Json<Value>> {
    let targets = addresses(&input.range, &state.config)
        .map_err(|e| AppError::bad_err("discovery range rejected", e))?;
    let _busy = exclusive().map_err(|e| AppError::conflict_err("discovery busy", e))?;
    let (scanned, started) = (targets.len(), std::time::Instant::now());
    let found = scan(targets, Ports::default(), &state.ipp).await;
    let known = endpoints(&state)?;
    let devices: Vec<Value> = found
        .into_iter()
        .map(|mut item| {
            if let (Some(adapter), Some(endpoint)) = (item.adapter, item.endpoint.as_deref())
                && state.config.endpoint(endpoint, adapter).is_err()
            {
                item.adapter = None;
                item.endpoint = None;
            }
            let existing = known
                .iter()
                .find(|(_, _, address)| *address == Some(item.address));
            let mut value = serde_json::to_value(&item).unwrap_or_default();
            value["existing"] = match existing {
                Some((id, name, _)) => json!({"id": id, "name": name}),
                None => Value::Null,
            };
            value
        })
        .collect();
    Ok(Json(json!({
        "scanned": scanned,
        "elapsed_ms": started.elapsed().as_millis() as u64,
        "devices": devices,
    })))
}

#[cfg(test)]
#[path = "discovery_tests.rs"]
mod tests;
