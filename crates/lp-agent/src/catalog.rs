//! Embedded hardware whitelist catalog and runtime update store.

use anyhow::{Context, Result, bail, ensure};
use lp_agent_proto::{AgentCatalog, CatalogBleRule, CatalogBtClassicRule, CatalogWifiDirectRule};
use reqwest::Url;
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

const EMBEDDED_CATALOG_JSON: &str = include_str!("../data/catalog.json");
const MAX_REMOTE_CATALOG_BYTES: usize = 2 * 1024 * 1024;

/// Loads and validates the built-in catalog generated from the platform model table.
pub fn load_embedded_catalog() -> AgentCatalog {
    let catalog: AgentCatalog =
        serde_json::from_str(EMBEDDED_CATALOG_JSON).expect("embedded catalog JSON must be valid");
    catalog
        .verify_integrity()
        .expect("embedded catalog integrity check must pass");
    catalog
}

/// Thread-safe holder for the active whitelist catalog, supporting hot updates from the platform.
#[derive(Clone)]
pub struct CatalogStore {
    inner: Arc<RwLock<AgentCatalog>>,
    /// Embedded Bluetooth Classic rules kept as a fallback when a remote catalog sent by an older
    /// platform omits `bluetooth_classic` metadata entirely.
    fallback_bt_rules: Arc<HashMap<(String, String), CatalogBtClassicRule>>,
    /// Embedded BLE GATT rules kept as a fallback when a remote catalog sent by an older platform
    /// omits `ble` metadata entirely.
    fallback_ble_rules: Arc<HashMap<(String, String), CatalogBleRule>>,
    /// Embedded Wi-Fi Direct rules kept as a fallback when a remote catalog sent by an older
    /// platform omits `wifi_direct` metadata entirely.
    fallback_wifi_direct_rules: Arc<HashMap<(String, String), CatalogWifiDirectRule>>,
}

impl CatalogStore {
    pub fn embedded() -> Self {
        let catalog = load_embedded_catalog();
        let fallback_bt_rules = catalog
            .models
            .iter()
            .filter_map(|m| {
                m.bluetooth_classic
                    .clone()
                    .map(|bt| ((m.adapter.clone(), m.model.clone()), bt))
            })
            .collect();
        let fallback_ble_rules = catalog
            .models
            .iter()
            .filter_map(|m| {
                m.ble
                    .clone()
                    .map(|ble| ((m.adapter.clone(), m.model.clone()), ble))
            })
            .collect();
        let fallback_wifi_direct_rules = catalog
            .models
            .iter()
            .filter_map(|m| {
                m.wifi_direct
                    .clone()
                    .map(|wd| ((m.adapter.clone(), m.model.clone()), wd))
            })
            .collect();
        Self {
            inner: Arc::new(RwLock::new(catalog)),
            fallback_bt_rules: Arc::new(fallback_bt_rules),
            fallback_ble_rules: Arc::new(fallback_ble_rules),
            fallback_wifi_direct_rules: Arc::new(fallback_wifi_direct_rules),
        }
    }

    pub fn new(catalog: AgentCatalog) -> Self {
        Self {
            inner: Arc::new(RwLock::new(catalog)),
            fallback_bt_rules: Arc::new(HashMap::new()),
            fallback_ble_rules: Arc::new(HashMap::new()),
            fallback_wifi_direct_rules: Arc::new(HashMap::new()),
        }
    }

    pub fn current(&self) -> AgentCatalog {
        self.inner.read().expect("catalog lock poisoned").clone()
    }

    /// Returns the active catalog enriched with embedded Bluetooth Classic, BLE, and Wi-Fi Direct
    /// rules when the active remote catalog omits those rule sections entirely (older platform
    /// compatibility).
    pub fn current_for_discovery(&self) -> AgentCatalog {
        let mut catalog = self.current();
        if !self.fallback_bt_rules.is_empty()
            && catalog.models.iter().all(|m| m.bluetooth_classic.is_none())
        {
            for model in &mut catalog.models {
                if let Some(bt) = self
                    .fallback_bt_rules
                    .get(&(model.adapter.clone(), model.model.clone()))
                {
                    model.bluetooth_classic = Some(bt.clone());
                }
            }
        }
        if !self.fallback_ble_rules.is_empty() && catalog.models.iter().all(|m| m.ble.is_none()) {
            for model in &mut catalog.models {
                if let Some(ble) = self
                    .fallback_ble_rules
                    .get(&(model.adapter.clone(), model.model.clone()))
                {
                    model.ble = Some(ble.clone());
                }
            }
        }
        if !self.fallback_wifi_direct_rules.is_empty()
            && catalog.models.iter().all(|m| m.wifi_direct.is_none())
        {
            for model in &mut catalog.models {
                if let Some(wd) = self
                    .fallback_wifi_direct_rules
                    .get(&(model.adapter.clone(), model.model.clone()))
                {
                    model.wifi_direct = Some(wd.clone());
                }
            }
        }
        catalog
    }

    pub fn current_hash(&self) -> String {
        self.inner
            .read()
            .expect("catalog lock poisoned")
            .catalog_hash
            .clone()
    }

    /// Validates and replaces the active catalog. Refuses catalogs that fail integrity checks
    /// or attempt to expand beyond the hardcoded USB vendor boundary.
    pub fn apply_update(&self, catalog: AgentCatalog) -> Result<()> {
        catalog
            .verify_integrity()
            .map_err(|msg| anyhow::anyhow!("{msg}"))?;
        let mut guard = self.inner.write().expect("catalog lock poisoned");
        *guard = catalog;
        Ok(())
    }

    /// Fetches an updated whitelist catalog from `GET {server_base}/api/agent/catalog`
    /// and applies it if valid.
    pub async fn refresh_from_platform(
        &self,
        http: &reqwest::Client,
        server_base: &Url,
        agent_token: &str,
    ) -> Result<String> {
        let url = server_base
            .join("/api/agent/catalog")
            .context("清单地址无效")?;
        let resp = http
            .get(url)
            .bearer_auth(agent_token)
            .send()
            .await
            .context("拉取机型清单失败")?;
        if !resp.status().is_success() {
            bail!("拉取机型清单被拒绝");
        }
        let bytes = resp.bytes().await.context("读取机型清单失败")?;
        ensure!(
            bytes.len() <= MAX_REMOTE_CATALOG_BYTES,
            "机型清单超出大小限制"
        );
        let catalog: AgentCatalog = serde_json::from_slice(&bytes).context("解析机型清单失败")?;
        let hash = catalog.catalog_hash.clone();
        self.apply_update(catalog)?;
        Ok(hash)
    }
}
