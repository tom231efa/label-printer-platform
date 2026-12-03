pub mod agent;
pub mod api;
pub mod auth;
pub mod barcodes;
pub mod config;
pub mod data_export;
pub mod data_import;
pub mod design_match;
pub mod device_ops;
pub mod discovery;
pub mod drafts;
pub mod editor_api;
pub mod editor_assets;
pub mod editor_fonts;
pub mod editor_fonts_parse;
pub mod editor_library;
pub mod editor_store;
pub mod editor_store_color;
pub mod editor_store_objects;
pub mod editor_store_unified;
pub mod epson_half_cut_test;
pub mod epson_layout;
pub mod error;
pub mod error_meta;
pub mod imaging;
pub mod job_recovery;
pub mod label_import;
pub mod label_types;
pub mod licenses;
pub mod model;
pub mod models;
pub mod native_api;
pub mod native_color;
pub mod native_dispatch;
pub(crate) mod native_encoding_plan;
pub mod native_page_records;
pub mod native_payload;
pub(crate) mod native_plan_fingerprint;
pub mod native_pool;
pub(crate) mod native_pool_precut;
pub mod pdf_export;
pub mod polling;
pub mod print_automation;
pub mod print_configuration;
pub mod print_preferences;
pub mod print_profiles;
pub mod print_settings;
pub mod protocol;
pub mod queue_api;
pub mod scheduling;
pub mod scheduling_copies;
pub mod scheduling_split;
pub mod store;
pub mod supplies;
pub mod web_assets;
pub mod worker;

use config::Config;
use protocol::ipp::IppClient;
use std::collections::HashMap;
use std::sync::Arc;
use store::Store;
use tokio::sync::Mutex;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub store: Store,
    pub ipp: IppClient,
    pub processing: Arc<tokio::sync::Semaphore>,
    pub uploads: Arc<tokio::sync::Semaphore>,
    pub sessions: Arc<auth::Sessions>,
    pub polling: Arc<polling::Polling>,
    pub device_settings: Arc<device_ops::DeviceSettingsCache>,
    pub agents: Arc<agent::hub::AgentHub>,
    gates: Arc<Mutex<HashMap<String, Arc<Mutex<()>>>>>,
}

impl AppState {
    pub fn new(config: Config) -> anyhow::Result<Self> {
        Ok(Self {
            store: Store::open(&config.database)?,
            config: Arc::new(config),
            ipp: IppClient::new()?,
            processing: Arc::new(tokio::sync::Semaphore::new(2)),
            uploads: Arc::new(tokio::sync::Semaphore::new(2)),
            sessions: Arc::new(auth::Sessions::default()),
            polling: Arc::new(polling::Polling::default()),
            device_settings: Arc::new(device_ops::DeviceSettingsCache::default()),
            agents: Arc::new(agent::hub::AgentHub::default()),
            gates: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    pub async fn device_lock(&self, endpoint: &str) -> Arc<Mutex<()>> {
        let key = device_lock_key(endpoint);
        let mut gates = self.gates.lock().await;
        if let Some(gate) = gates.get(&key) {
            return gate.clone();
        }
        if gates.len() == gates.capacity() {
            // Reclaim idle keys before growing. Waiters and owned guards each hold an Arc.
            gates.retain(|_, gate| Arc::strong_count(gate) > 1);
        }
        gates.entry(key).or_default().clone()
    }
}

/// Normalizes an endpoint URL to its canonical host IP so multiple protocol registrations
/// pointing at the same physical printer (e.g. RAW + IPP) serialize transmissions and sessions.
pub fn device_lock_key(endpoint: &str) -> String {
    reqwest::Url::parse(endpoint)
        .ok()
        .and_then(|url| {
            url.host_str()?
                .trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .ok()
        })
        .map(|ip| ip.to_canonical().to_string())
        .unwrap_or_else(|| endpoint.to_owned())
}
