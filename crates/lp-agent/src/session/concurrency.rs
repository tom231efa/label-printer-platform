//! Agent-side runtime capability calculation, user override loading (CLI > env > config.json),
//! and non-blocking local concurrency enforcement.

use crate::{bt::BtAdapterInfo, wifi::uplink::WifiHostAssessment};
use anyhow::{Context, Result, bail};
use lp_agent_proto::{AdapterCapability, AgentCapabilities, TransportCapability, TransportKind};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::Path,
    sync::{Arc, Mutex},
};

/// Default total concurrent device operations across all transports on one agent host.
pub const DEFAULT_TOTAL_MAX_CONCURRENT: u32 = 8;
/// Default concurrent Bluetooth Classic operations per powered adapter.
pub const DEFAULT_BT_ADAPTER_MAX_CONCURRENT: u32 = 1;
/// Upper bound accepted for explicit user-supplied numeric concurrency limits.
const MAX_CONFIGURED_CONCURRENT: u64 = 1024;
/// Relative filename under `state_dir` holding optional local agent settings.
pub const CONFIG_FILE_NAME: &str = "config.json";

/// One configurable concurrency limit slot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LimitSetting {
    /// Inherit the next lower-precedence source or the runtime default.
    #[default]
    Inherit,
    /// Explicitly disable concurrency limiting for this scope (`None` on the wire).
    Unlimited,
    /// Explicitly cap concurrency to a positive integer (`>= 1`).
    Fixed(u32),
}

impl LimitSetting {
    pub fn override_over(self, fallback: Self) -> Self {
        match self {
            Self::Inherit => fallback,
            other => other,
        }
    }
}

/// Optional user overrides for agent concurrency limits (CLI > env > `{state_dir}/config.json`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ConcurrencyOverrides {
    pub total: LimitSetting,
    pub usb: LimitSetting,
    pub bt_classic: LimitSetting,
    pub ble: LimitSetting,
    pub wifi_direct: LimitSetting,
}

impl ConcurrencyOverrides {
    pub fn merge_over(self, fallback: Self) -> Self {
        Self {
            total: self.total.override_over(fallback.total),
            usb: self.usb.override_over(fallback.usb),
            bt_classic: self.bt_classic.override_over(fallback.bt_classic),
            ble: self.ble.override_over(fallback.ble),
            wifi_direct: self.wifi_direct.override_over(fallback.wifi_direct),
        }
    }

    /// Loads optional overrides from `{state_dir}/config.json` (missing file returns all `Inherit`).
    pub fn from_config_file(state_dir: &Path) -> Result<Self> {
        let path = state_dir.join(CONFIG_FILE_NAME);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => {
                return Err(err)
                    .with_context(|| format!("读取代理配置文件失败: {}", path.display()));
            }
        };
        let value: Value = serde_json::from_str(&text)
            .with_context(|| format!("解析代理配置文件失败: {}", path.display()))?;
        let Some(obj) = value.as_object() else {
            bail!("代理配置文件顶层必须是 JSON 对象");
        };
        Ok(Self {
            total: parse_json_limit(obj, "max_concurrent_total")?,
            usb: parse_json_limit(obj, "max_concurrent_usb")?,
            bt_classic: parse_json_limit(obj, "max_concurrent_bt")?,
            ble: parse_json_limit(obj, "max_concurrent_ble")?,
            wifi_direct: parse_json_limit(obj, "max_concurrent_wifi")?,
        })
    }

    /// Loads optional overrides from `LP_AGENT_MAX_CONCURRENT_*` environment variables.
    pub fn from_env() -> Result<Self> {
        Self::from_env_with(|name| std::env::var(name).ok())
    }

    fn from_env_with<F>(mut lookup: F) -> Result<Self>
    where
        F: FnMut(&str) -> Option<String>,
    {
        Ok(Self {
            total: parse_env_limit_with("LP_AGENT_MAX_CONCURRENT_TOTAL", &mut lookup)?,
            usb: parse_env_limit_with("LP_AGENT_MAX_CONCURRENT_USB", &mut lookup)?,
            bt_classic: parse_env_limit_with("LP_AGENT_MAX_CONCURRENT_BT", &mut lookup)?,
            ble: parse_env_limit_with("LP_AGENT_MAX_CONCURRENT_BLE", &mut lookup)?,
            wifi_direct: parse_env_limit_with("LP_AGENT_MAX_CONCURRENT_WIFI", &mut lookup)?,
        })
    }

    /// Resolves effective overrides in strict priority order: CLI > env > `{state_dir}/config.json`.
    ///
    /// If `{state_dir}/config.json` is corrupt or contains invalid values, logs a warning and falls
    /// back to default file overrides so agent startup and Wi-Fi leftover recovery are never blocked.
    pub fn load_effective(state_dir: &Path, cli: Self) -> Result<Self> {
        let file = match Self::from_config_file(state_dir) {
            Ok(file) => file,
            Err(err) => {
                crate::agent_warn!(
                    "state",
                    "读取代理配置文件失败，并发覆盖项回退默认配置 reason={err}"
                );
                Self::default()
            }
        };
        let env = Self::from_env()?;
        Ok(cli.merge_over(env.merge_over(file)))
    }
}

/// Parses a CLI / env concurrency limit value (`<positive int>` or `unlimited`).
pub fn parse_limit_str(raw: &str) -> Result<LimitSetting> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("并发上限不能为空");
    }
    if trimmed.eq_ignore_ascii_case("unlimited")
        || trimmed.eq_ignore_ascii_case("none")
        || trimmed.eq_ignore_ascii_case("inf")
    {
        return Ok(LimitSetting::Unlimited);
    }
    let parsed: u64 = trimmed
        .parse()
        .with_context(|| format!("并发上限无效：{trimmed}（请填写正整数或 unlimited）"))?;
    if parsed == 0 || parsed > MAX_CONFIGURED_CONCURRENT {
        bail!("并发上限须在 1 到 {MAX_CONFIGURED_CONCURRENT} 之间，或填写 unlimited");
    }
    Ok(LimitSetting::Fixed(parsed as u32))
}

fn parse_env_limit_with<F>(name: &str, lookup: &mut F) -> Result<LimitSetting>
where
    F: FnMut(&str) -> Option<String>,
{
    match lookup(name) {
        Some(raw) if !raw.trim().is_empty() => {
            parse_limit_str(&raw).with_context(|| format!("环境变量 {name} 无效"))
        }
        _ => Ok(LimitSetting::Inherit),
    }
}

fn parse_json_limit(obj: &serde_json::Map<String, Value>, key: &str) -> Result<LimitSetting> {
    let Some(val) = obj.get(key) else {
        return Ok(LimitSetting::Inherit);
    };
    match val {
        Value::Null => Ok(LimitSetting::Unlimited),
        Value::String(s) => parse_limit_str(s).with_context(|| format!("配置项 {key} 无效")),
        Value::Number(num) => {
            let Some(n) = num.as_u64() else {
                bail!("配置项 {key} 须为正整数或 null");
            };
            if n == 0 || n > MAX_CONFIGURED_CONCURRENT {
                bail!("配置项 {key} 须在 1 到 {MAX_CONFIGURED_CONCURRENT} 之间，或设为 null");
            }
            Ok(LimitSetting::Fixed(n as u32))
        }
        _ => bail!("配置项 {key} 须为正整数、\"unlimited\" 或 null"),
    }
}

/// Builds the runtime [`AgentCapabilities`] snapshot from supported transports, detected local
/// Bluetooth adapters, OS multi-radio policy, and user overrides.
pub fn build_capabilities(
    supported_transports: &[TransportKind],
    bt_adapters: &[BtAdapterInfo],
    overrides: &ConcurrencyOverrides,
    conservative_multi_bt_os: bool,
) -> AgentCapabilities {
    build_capabilities_with_wifi(
        supported_transports,
        bt_adapters,
        None,
        overrides,
        conservative_multi_bt_os,
    )
}

/// Builds the runtime [`AgentCapabilities`] snapshot including optional Wi-Fi Direct host status
/// and per-NIC concurrency slots (1 concurrent slot per eligible dedicated secondary Wi-Fi NIC).
pub fn build_capabilities_with_wifi(
    supported_transports: &[TransportKind],
    bt_adapters: &[BtAdapterInfo],
    wifi_assessment: Option<&WifiHostAssessment>,
    overrides: &ConcurrencyOverrides,
    conservative_multi_bt_os: bool,
) -> AgentCapabilities {
    let total_max_concurrent = match overrides.total {
        LimitSetting::Inherit => Some(DEFAULT_TOTAL_MAX_CONCURRENT),
        LimitSetting::Unlimited => None,
        LimitSetting::Fixed(n) => Some(n),
    };

    let mut transports = Vec::new();
    let mut added_wifi = false;
    for &transport in supported_transports {
        match transport {
            TransportKind::Usb => {
                let max_concurrent = match overrides.usb {
                    LimitSetting::Inherit | LimitSetting::Unlimited => None,
                    LimitSetting::Fixed(n) => Some(n),
                };
                transports.push(TransportCapability {
                    transport: TransportKind::Usb,
                    max_concurrent,
                    adapters: Vec::new(),
                });
            }
            TransportKind::BtClassic => {
                let mut powered: BTreeMap<&str, &BtAdapterInfo> = BTreeMap::new();
                for adapter in bt_adapters {
                    if adapter.powered {
                        powered
                            .entry(adapter.adapter_id.as_str())
                            .or_insert(adapter);
                    }
                }
                if powered.is_empty() && overrides.bt_classic == LimitSetting::Inherit {
                    continue;
                }
                let (max_concurrent, adapters) = match overrides.bt_classic {
                    LimitSetting::Inherit => {
                        let adapter_caps: Vec<AdapterCapability> = powered
                            .keys()
                            .map(|id| AdapterCapability {
                                adapter_id: (*id).to_owned(),
                                max_concurrent: Some(DEFAULT_BT_ADAPTER_MAX_CONCURRENT),
                            })
                            .collect();
                        let transport_cap = if conservative_multi_bt_os {
                            Some(DEFAULT_BT_ADAPTER_MAX_CONCURRENT)
                        } else {
                            let count = (adapter_caps.len() as u32).max(1);
                            Some(count.saturating_mul(DEFAULT_BT_ADAPTER_MAX_CONCURRENT))
                        };
                        (transport_cap, adapter_caps)
                    }
                    LimitSetting::Unlimited => {
                        let adapter_caps = powered
                            .keys()
                            .map(|id| AdapterCapability {
                                adapter_id: (*id).to_owned(),
                                max_concurrent: None,
                            })
                            .collect();
                        (None, adapter_caps)
                    }
                    LimitSetting::Fixed(n) => {
                        let adapter_caps = powered
                            .keys()
                            .map(|id| AdapterCapability {
                                adapter_id: (*id).to_owned(),
                                max_concurrent: None,
                            })
                            .collect();
                        (Some(n), adapter_caps)
                    }
                };
                transports.push(TransportCapability {
                    transport: TransportKind::BtClassic,
                    max_concurrent,
                    adapters,
                });
            }
            TransportKind::Ble => {
                let max_concurrent = match overrides.ble {
                    LimitSetting::Inherit => Some(DEFAULT_BT_ADAPTER_MAX_CONCURRENT),
                    LimitSetting::Unlimited => None,
                    LimitSetting::Fixed(n) => Some(n),
                };
                transports.push(TransportCapability {
                    transport: TransportKind::Ble,
                    max_concurrent,
                    adapters: Vec::new(),
                });
            }
            TransportKind::WifiDirect => {
                let wifi_override = match overrides.wifi_direct {
                    LimitSetting::Fixed(n) => Some(n),
                    LimitSetting::Inherit | LimitSetting::Unlimited => None,
                };
                if let Some(assessment) = wifi_assessment
                    && let Some(tcap) = assessment.transport_capability(wifi_override)
                {
                    transports.push(tcap);
                    added_wifi = true;
                }
            }
        }
    }

    if !added_wifi {
        let wifi_override = match overrides.wifi_direct {
            LimitSetting::Fixed(n) => Some(n),
            LimitSetting::Inherit | LimitSetting::Unlimited => None,
        };
        if let Some(assessment) = wifi_assessment
            && let Some(tcap) = assessment.transport_capability(wifi_override)
        {
            transports.push(tcap);
        }
    }

    AgentCapabilities {
        total_max_concurrent,
        transports,
        wifi_direct_status: wifi_assessment.map(|a| a.host_status),
    }
    .normalized()
}

struct LimiterState {
    caps: AgentCapabilities,
    active_total: u32,
    active_by_transport: HashMap<TransportKind, u32>,
    active_by_adapter: HashMap<(TransportKind, String), u32>,
}

/// Non-blocking local concurrency guard acting as the agent's last line of defense.
#[derive(Clone)]
pub(crate) struct ConcurrencyLimiter {
    inner: Arc<Mutex<LimiterState>>,
}

/// RAII permit representing one active local hardware operation.
pub(crate) struct ConcurrencyPermit {
    inner: Arc<Mutex<LimiterState>>,
    transport: TransportKind,
    adapter_id: Option<String>,
}

impl Drop for ConcurrencyPermit {
    fn drop(&mut self) {
        let mut st = self
            .inner
            .lock()
            .expect("concurrency limiter lock poisoned");
        st.active_total = st.active_total.saturating_sub(1);
        if let Some(cnt) = st.active_by_transport.get_mut(&self.transport) {
            *cnt = cnt.saturating_sub(1);
        }
        if let Some(adapter_id) = &self.adapter_id
            && let Some(cnt) = st
                .active_by_adapter
                .get_mut(&(self.transport, adapter_id.clone()))
        {
            *cnt = cnt.saturating_sub(1);
        }
    }
}

impl ConcurrencyLimiter {
    pub(crate) fn new(initial: AgentCapabilities) -> Self {
        Self {
            inner: Arc::new(Mutex::new(LimiterState {
                caps: initial.normalized(),
                active_total: 0,
                active_by_transport: HashMap::new(),
                active_by_adapter: HashMap::new(),
            })),
        }
    }

    /// Updates capabilities and returns `true` when the normalized capabilities changed.
    pub(crate) fn update_capabilities(&self, new_caps: AgentCapabilities) -> bool {
        let normalized = new_caps.normalized();
        let mut st = self
            .inner
            .lock()
            .expect("concurrency limiter lock poisoned");
        if st.caps == normalized {
            return false;
        }
        st.caps = normalized;
        true
    }

    pub(crate) fn current_capabilities(&self) -> AgentCapabilities {
        self.inner
            .lock()
            .expect("concurrency limiter lock poisoned")
            .caps
            .clone()
    }

    /// Fast non-mutating check indicating whether a slot is currently available.
    pub(crate) fn has_capacity(&self, transport: TransportKind, adapter_id: Option<&str>) -> bool {
        let st = self
            .inner
            .lock()
            .expect("concurrency limiter lock poisoned");
        Self::check_available(&st, transport, adapter_id).is_some()
    }

    /// Attempts to immediately reserve one local concurrency slot without blocking.
    pub(crate) fn try_acquire(
        &self,
        transport: TransportKind,
        adapter_id: Option<&str>,
    ) -> Option<ConcurrencyPermit> {
        let mut st = self
            .inner
            .lock()
            .expect("concurrency limiter lock poisoned");
        let resolved_adapter = Self::check_available(&st, transport, adapter_id)?;
        st.active_total += 1;
        *st.active_by_transport.entry(transport).or_insert(0) += 1;
        if let Some(ref id) = resolved_adapter {
            *st.active_by_adapter
                .entry((transport, id.clone()))
                .or_insert(0) += 1;
        }
        Some(ConcurrencyPermit {
            inner: self.inner.clone(),
            transport,
            adapter_id: resolved_adapter,
        })
    }

    /// Returns `Some(resolved_adapter_id)` when capacity is available, or `None` when full.
    fn check_available(
        st: &LimiterState,
        transport: TransportKind,
        adapter_id: Option<&str>,
    ) -> Option<Option<String>> {
        if let Some(total_limit) = st.caps.total_max_concurrent
            && st.active_total >= total_limit
        {
            return None;
        }
        let Some(tcap) = st.caps.transport(transport) else {
            return Some(adapter_id.map(str::to_owned));
        };
        if let Some(tlimit) = tcap.max_concurrent {
            let cur = st.active_by_transport.get(&transport).copied().unwrap_or(0);
            if cur >= tlimit {
                return None;
            }
        }
        let resolved_adapter = adapter_id.map(str::to_owned).or_else(|| {
            if tcap.adapters.len() == 1 {
                Some(tcap.adapters[0].adapter_id.clone())
            } else {
                None
            }
        });
        if let Some(ref id) = resolved_adapter
            && let Some(acap) = tcap.adapter(id)
            && let Some(alimit) = acap.max_concurrent
        {
            let cur = st
                .active_by_adapter
                .get(&(transport, id.clone()))
                .copied()
                .unwrap_or(0);
            if cur >= alimit {
                return None;
            }
        }
        Some(resolved_adapter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adapter(id: &str, powered: bool) -> BtAdapterInfo {
        BtAdapterInfo {
            adapter_id: id.to_owned(),
            address: None,
            powered,
        }
    }

    #[test]
    fn default_capabilities_follow_adapters_and_os_policy() {
        // Linux with 0 powered BT adapters -> USB unlimited, BT omitted, total=8.
        let caps0 = build_capabilities(
            &[TransportKind::Usb, TransportKind::BtClassic],
            &[adapter("hci0", false)],
            &ConcurrencyOverrides::default(),
            false,
        );
        assert_eq!(caps0.total_max_concurrent, Some(8));
        assert_eq!(caps0.transports.len(), 1);
        assert_eq!(caps0.transports[0].transport, TransportKind::Usb);
        assert_eq!(caps0.transports[0].max_concurrent, None);

        // Linux with 2 powered BT adapters -> total BT cap=2, hci0=1, hci1=1.
        let caps2 = build_capabilities(
            &[TransportKind::Usb, TransportKind::BtClassic],
            &[adapter("hci1", true), adapter("hci0", true)],
            &ConcurrencyOverrides::default(),
            false,
        );
        let bt = caps2.transport(TransportKind::BtClassic).unwrap();
        assert_eq!(bt.max_concurrent, Some(2));
        assert_eq!(bt.adapters.len(), 2);
        assert_eq!(bt.adapters[0].adapter_id, "hci0");
        assert_eq!(bt.adapters[0].max_concurrent, Some(1));
        assert_eq!(bt.adapters[1].adapter_id, "hci1");
        assert_eq!(bt.adapters[1].max_concurrent, Some(1));

        // Windows conservative policy with 2 radios -> total BT cap remains 1 unless overridden.
        let win2 = build_capabilities(
            &[TransportKind::Usb, TransportKind::BtClassic],
            &[adapter("radio-A", true), adapter("radio-B", true)],
            &ConcurrencyOverrides::default(),
            true,
        );
        let win_bt = win2.transport(TransportKind::BtClassic).unwrap();
        assert_eq!(win_bt.max_concurrent, Some(1));

        // Explicit user override lifts BT limit on Windows and disables total limit.
        let overridden = build_capabilities(
            &[TransportKind::Usb, TransportKind::BtClassic],
            &[adapter("radio-A", true), adapter("radio-B", true)],
            &ConcurrencyOverrides {
                total: LimitSetting::Unlimited,
                usb: LimitSetting::Fixed(2),
                bt_classic: LimitSetting::Fixed(3),
                ble: LimitSetting::Inherit,
                wifi_direct: LimitSetting::Inherit,
            },
            true,
        );
        assert_eq!(overridden.total_max_concurrent, None);
        assert_eq!(
            overridden
                .transport(TransportKind::Usb)
                .unwrap()
                .max_concurrent,
            Some(2)
        );
        assert_eq!(
            overridden
                .transport(TransportKind::BtClassic)
                .unwrap()
                .max_concurrent,
            Some(3)
        );
    }

    #[test]
    fn limiter_enforces_total_transport_and_per_adapter_caps() {
        let caps = build_capabilities(
            &[TransportKind::Usb, TransportKind::BtClassic],
            &[adapter("hci0", true), adapter("hci1", true)],
            &ConcurrencyOverrides {
                total: LimitSetting::Fixed(2),
                ..Default::default()
            },
            false,
        );
        let limiter = ConcurrencyLimiter::new(caps);

        let p0 = limiter
            .try_acquire(TransportKind::BtClassic, Some("hci0"))
            .expect("first hci0 slot");
        // Second on hci0 blocked by per-adapter limit 1.
        assert!(
            limiter
                .try_acquire(TransportKind::BtClassic, Some("hci0"))
                .is_none()
        );
        // hci1 is independent and allowed (total=2).
        let p1 = limiter
            .try_acquire(TransportKind::BtClassic, Some("hci1"))
            .expect("hci1 slot");
        // USB now blocked by total limit 2.
        assert!(limiter.try_acquire(TransportKind::Usb, None).is_none());

        drop(p0);
        // Now USB and hci0 are both available again.
        let _u = limiter
            .try_acquire(TransportKind::Usb, None)
            .expect("usb after release");
        drop(p1);
        assert!(limiter.has_capacity(TransportKind::BtClassic, Some("hci0")));
    }

    #[test]
    fn config_file_and_precedence_parse_cleanly() {
        let dir = std::env::temp_dir().join(format!("lp-agent-conc-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join(CONFIG_FILE_NAME),
            r#"{"max_concurrent_total": null, "max_concurrent_usb": 4, "max_concurrent_bt": "2"}"#,
        )
        .unwrap();

        let from_file = ConcurrencyOverrides::from_config_file(&dir).unwrap();
        assert_eq!(from_file.total, LimitSetting::Unlimited);
        assert_eq!(from_file.usb, LimitSetting::Fixed(4));
        assert_eq!(from_file.bt_classic, LimitSetting::Fixed(2));
        assert_eq!(from_file.ble, LimitSetting::Inherit);

        let cli = ConcurrencyOverrides {
            bt_classic: LimitSetting::Fixed(1),
            ..Default::default()
        };
        let merged = cli.merge_over(from_file);
        assert_eq!(merged.total, LimitSetting::Unlimited);
        assert_eq!(merged.usb, LimitSetting::Fixed(4));
        assert_eq!(merged.bt_classic, LimitSetting::Fixed(1));

        assert!(parse_limit_str("0").is_err());
        assert_eq!(
            parse_limit_str("UNLIMITED").unwrap(),
            LimitSetting::Unlimited
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn w10_wifi_direct_concurrency_override_precedence_and_nic_cap() {
        use lp_agent_proto::WifiDirectHostStatus;

        let dir = std::env::temp_dir().join(format!("lp-agent-w10-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(CONFIG_FILE_NAME), r#"{"max_concurrent_wifi": 1}"#).unwrap();

        let file = ConcurrencyOverrides::from_config_file(&dir).unwrap();
        assert_eq!(file.wifi_direct, LimitSetting::Fixed(1));

        let env = ConcurrencyOverrides::from_env_with(|k| {
            (k == "LP_AGENT_MAX_CONCURRENT_WIFI").then(|| "3".to_owned())
        })
        .unwrap();
        assert_eq!(env.wifi_direct, LimitSetting::Fixed(3));

        // Precedence: CLI > env > config.json.
        let cli_inherit = ConcurrencyOverrides::default();
        assert_eq!(
            cli_inherit.merge_over(env.merge_over(file)).wifi_direct,
            LimitSetting::Fixed(3)
        );
        let cli_explicit = ConcurrencyOverrides {
            wifi_direct: LimitSetting::Fixed(1),
            ..Default::default()
        };
        assert_eq!(
            cli_explicit.merge_over(env.merge_over(file)).wifi_direct,
            LimitSetting::Fixed(1)
        );

        let two_nics = WifiHostAssessment {
            primary_uplink: crate::wifi::PrimaryUplinkKind::Wired,
            host_status: WifiDirectHostStatus::Ready,
            interfaces: Vec::new(),
            eligible_nic_ids: vec!["wlan0".into(), "wlan1".into()],
            scan_restricted_by_location: false,
        };
        // Inherit -> 2 (natural NIC count).
        let caps_default = build_capabilities_with_wifi(
            &[TransportKind::Usb, TransportKind::WifiDirect],
            &[],
            Some(&two_nics),
            &ConcurrencyOverrides::default(),
            false,
        );
        assert_eq!(
            caps_default
                .transport(TransportKind::WifiDirect)
                .and_then(|t| t.max_concurrent),
            Some(2)
        );
        // Fixed(1) lowers cap below NIC count.
        let caps_one = build_capabilities_with_wifi(
            &[TransportKind::Usb, TransportKind::WifiDirect],
            &[],
            Some(&two_nics),
            &ConcurrencyOverrides {
                wifi_direct: LimitSetting::Fixed(1),
                ..Default::default()
            },
            false,
        );
        assert_eq!(
            caps_one
                .transport(TransportKind::WifiDirect)
                .and_then(|t| t.max_concurrent),
            Some(1)
        );
        // Fixed(5) and Unlimited are BOTH capped to actual eligible NIC count (2).
        for setting in [LimitSetting::Fixed(5), LimitSetting::Unlimited] {
            let caps_capped = build_capabilities_with_wifi(
                &[TransportKind::Usb, TransportKind::WifiDirect],
                &[],
                Some(&two_nics),
                &ConcurrencyOverrides {
                    wifi_direct: setting,
                    ..Default::default()
                },
                false,
            );
            assert_eq!(
                caps_capped
                    .transport(TransportKind::WifiDirect)
                    .and_then(|t| t.max_concurrent),
                Some(2),
                "wifi_direct override {setting:?} must not exceed eligible NIC count"
            );
        }
        // 0 eligible NICs -> WifiDirect transport stays absent even with Fixed(2).
        let zero_nics = WifiHostAssessment {
            primary_uplink: crate::wifi::PrimaryUplinkKind::Wired,
            host_status: WifiDirectHostStatus::NoDedicatedNic,
            interfaces: Vec::new(),
            eligible_nic_ids: Vec::new(),
            scan_restricted_by_location: false,
        };
        let caps_zero = build_capabilities_with_wifi(
            &[TransportKind::Usb, TransportKind::WifiDirect],
            &[],
            Some(&zero_nics),
            &ConcurrencyOverrides {
                wifi_direct: LimitSetting::Fixed(2),
                ..Default::default()
            },
            false,
        );
        assert!(caps_zero.transport(TransportKind::WifiDirect).is_none());

        let _ = fs::remove_dir_all(&dir);
    }
}
