//! Platform long-connection client (`agent-ws/v1`): one-time pair-code enrollment, handshake and
//! protocol negotiation, heartbeat/idle timeout, exponential reconnect backoff, hotplug inventory
//! reporting, command dispatch, and same-origin ticketed payload downloads with SHA-256 validation.

pub mod http;
mod session;
mod session_inbound;
mod shutdown;
pub mod transport;
pub(crate) mod wifi_bg;
mod ws_helpers;

pub use http::{download_job_payload, enroll_agent};

#[cfg(test)]
use crate::state::unix_now;
use crate::{
    agent_error, agent_info, agent_warn, session::DeviceManager, state::StoredCredentials,
    wifi::WifiCleanupStatus,
};
use anyhow::{Result, ensure};
#[cfg(test)]
use futures_util::{SinkExt, StreamExt};
#[cfg(test)]
use lp_agent_proto::{
    DeviceEventKind, Envelope, ErrorCode, JobDispatch, JobOutcome, JobPhase, MessageBody,
    PROTOCOL_VERSION, TransportKind, WS_SUBPROTOCOL,
};
use std::{
    fmt,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::watch;
#[cfg(test)]
use tokio::{sync::mpsc, time::Instant};
use tokio_tungstenite::Connector;
#[cfg(test)]
use tokio_tungstenite::tungstenite::{
    Message,
    http::{HeaderValue, StatusCode},
};
#[cfg(test)]
use transport::normalize_server_url;
use transport::{
    BackoffSchedule, build_http_client, build_ws_connector, build_ws_url, default_hostname,
    validate_server_url_for_runtime,
};
use url::Url;

const AGENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Runtime configuration for [`PlatformClient`]. Redacts `agent_token` in `Debug`.
#[derive(Clone)]
pub struct ClientConfig {
    pub server_url: String,
    pub ws_path: Option<String>,
    pub agent_id: String,
    pub agent_token: String,
    pub ca_cert_path: Option<PathBuf>,
    pub allow_insecure_lan: bool,
    pub hostname: String,
    pub handshake_timeout: Duration,
    pub payload_timeout: Duration,
    pub backoff_base: Duration,
    pub backoff_cap: Duration,
    pub heartbeat_override: Option<Duration>,
    pub idle_timeout_override: Option<Duration>,
    pub uninstall_drain_timeout: Duration,
    /// Periodic paired Bluetooth Classic re-enumeration interval.
    pub bt_poll_interval: Duration,
    /// Periodic read-only uplink medium check interval for Wi-Fi Direct LAN+WLAN gating.
    pub wifi_uplink_check_interval: Duration,
}

impl ClientConfig {
    pub fn from_credentials(creds: StoredCredentials) -> Self {
        Self {
            server_url: creds.server_url,
            ws_path: creds.ws_path,
            agent_id: creds.agent_id,
            agent_token: creds.agent_token,
            ca_cert_path: creds.ca_cert_path,
            allow_insecure_lan: creds.allow_insecure_lan,
            hostname: default_hostname(),
            handshake_timeout: Duration::from_secs(10),
            payload_timeout: Duration::from_secs(60),
            backoff_base: Duration::from_secs(1),
            backoff_cap: Duration::from_secs(30),
            heartbeat_override: None,
            idle_timeout_override: None,
            uninstall_drain_timeout: Duration::from_secs(180),
            bt_poll_interval: Duration::from_secs(15),
            wifi_uplink_check_interval: Duration::from_secs(5),
        }
    }
}

impl fmt::Debug for ClientConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClientConfig")
            .field("server_url", &self.server_url)
            .field("ws_path", &self.ws_path)
            .field("agent_id", &self.agent_id)
            .field("agent_token", &"[REDACTED]")
            .field("ca_cert_path", &self.ca_cert_path)
            .field("allow_insecure_lan", &self.allow_insecure_lan)
            .field("hostname", &self.hostname)
            .finish()
    }
}

/// Terminal stop reason returned by [`PlatformClient::run`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientStopReason {
    Shutdown,
    Unauthorized(String),
    ProtocolUnsupported(String),
    UninstallRequested(String),
}

/// Terminal stop outcome returned by [`PlatformClient::run_with_outcome`], pairing the stop
/// reason with the exact three-state [`WifiCleanupStatus`] from shutdown teardown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientStopOutcome {
    pub reason: ClientStopReason,
    pub wifi_cleanup: WifiCleanupStatus,
}

pub(super) enum SessionEnd {
    /// Session already completed draining + `shutdown_wifi()` under the single `ShutdownBudget`.
    Shutdown {
        wifi_cleanup: WifiCleanupStatus,
    },
    /// Fatal stop. When `drained == true`, the session already drained active writes and ran
    /// `shutdown_wifi()` under the single `ShutdownBudget`, so the outer loop MUST NOT wait again.
    Fatal {
        reason: ClientStopReason,
        drained: bool,
        wifi_cleanup: Option<WifiCleanupStatus>,
    },
    Disconnected {
        had_welcome: bool,
        reason: String,
    },
}

/// Persistent outbound WebSocket client bridging local USB devices to the management platform.
pub struct PlatformClient {
    config: ClientConfig,
    server_base: Url,
    ws_url: Url,
    http: reqwest::Client,
    ws_connector: Connector,
    manager: DeviceManager,
    uninstalling: Arc<AtomicBool>,
    stopping: Arc<AtomicBool>,
    last_wifi_cleanup: Mutex<WifiCleanupStatus>,
}

impl PlatformClient {
    pub fn new(config: ClientConfig, manager: DeviceManager) -> Result<Self> {
        ensure!(!config.agent_token.trim().is_empty(), "缺少代理令牌");
        let server_base =
            validate_server_url_for_runtime(&config.server_url, config.allow_insecure_lan)?;
        let ws_url = build_ws_url(&server_base, config.ws_path.as_deref())?;
        let http = build_http_client(config.ca_cert_path.as_deref())?;
        let ws_connector = build_ws_connector(config.ca_cert_path.as_deref())?;
        Ok(Self {
            config,
            server_base,
            ws_url,
            http,
            ws_connector,
            manager,
            uninstalling: Arc::new(AtomicBool::new(false)),
            stopping: Arc::new(AtomicBool::new(false)),
            last_wifi_cleanup: Mutex::new(WifiCleanupStatus::Cleaned),
        })
    }

    /// Returns the three-state Wi-Fi Direct cleanup status observed on the most recent shutdown.
    pub fn last_wifi_cleanup_status(&self) -> WifiCleanupStatus {
        self.last_wifi_cleanup
            .lock()
            .expect("last_wifi_cleanup lock poisoned")
            .clone()
    }

    fn record_wifi_cleanup(&self, status: &WifiCleanupStatus) {
        *self
            .last_wifi_cleanup
            .lock()
            .expect("last_wifi_cleanup lock poisoned") = status.clone();
    }

    pub(super) async fn shutdown_without_ws(&self, stage: &str) -> SessionEnd {
        let budget = shutdown::ShutdownBudget::new(self.config.uninstall_drain_timeout);
        let outcome =
            shutdown::drain_without_ws(&self.manager, &self.stopping, &budget, stage).await;
        SessionEnd::Shutdown {
            wifi_cleanup: outcome.wifi_cleanup,
        }
    }

    pub(super) async fn shutdown_with_ws<S>(
        &self,
        bg_wifi: Option<&mut wifi_bg::WifiBackgroundController>,
        out_rx: &mut tokio::sync::mpsc::UnboundedReceiver<lp_agent_proto::Envelope>,
        ws_sink: &mut S,
        stage: &str,
    ) -> SessionEnd
    where
        S: futures_util::SinkExt<
                tokio_tungstenite::tungstenite::Message,
                Error = tokio_tungstenite::tungstenite::Error,
            > + Unpin,
    {
        let budget = shutdown::ShutdownBudget::new(self.config.uninstall_drain_timeout);
        let outcome = shutdown::finish_ws_shutdown(
            &self.manager,
            &self.stopping,
            bg_wifi,
            out_rx,
            ws_sink,
            &budget,
            stage,
        )
        .await;
        SessionEnd::Shutdown {
            wifi_cleanup: outcome.wifi_cleanup,
        }
    }

    /// Runs the persistent connection loop with exponential backoff until shutdown or fatal stop.
    pub async fn run(&self, shutdown: watch::Receiver<bool>) -> Result<ClientStopReason> {
        self.run_with_outcome(shutdown).await.map(|o| o.reason)
    }

    /// Runs the persistent connection loop and returns both the [`ClientStopReason`] and the exact
    /// three-state [`WifiCleanupStatus`] from shutdown teardown (preserving the strict order:
    /// active-write drain -> `shutdown_wifi()` -> `monitor.stop()`).
    pub async fn run_with_outcome(
        &self,
        mut shutdown: watch::Receiver<bool>,
    ) -> Result<ClientStopOutcome> {
        // If no uplink hint was pre-seeded (normal production startup), resolve all platform server
        // addresses (IPv4 + IPv6) before starting the independent uplink monitor so pre-WS checks
        // evaluate the real platform peer routes instead of running blind.
        if self.manager.has_wifi_direct() && self.manager.wifi_pool().uplink_hint().is_empty() {
            let server_url = self.server_base.to_string();
            let hint_fut = tokio::task::spawn_blocking(move || {
                crate::wifi::uplink::derive_uplink_hint_for_server(&server_url)
            });
            match shutdown::run_or_shutdown(&mut shutdown, hint_fut).await {
                Some(res) => self.manager.set_wifi_uplink_hint(res.unwrap_or_default()),
                None => {
                    let budget = shutdown::ShutdownBudget::new(self.config.uninstall_drain_timeout);
                    let outcome = shutdown::drain_without_ws(
                        &self.manager,
                        &self.stopping,
                        &budget,
                        "uplink_hint",
                    )
                    .await;
                    self.record_wifi_cleanup(&outcome.wifi_cleanup);
                    self.manager.clear_runtime_status();
                    return Ok(ClientStopOutcome {
                        reason: ClientStopReason::Shutdown,
                        wifi_cleanup: outcome.wifi_cleanup,
                    });
                }
            }
        }
        // Start the process-level Wi-Fi uplink monitor BEFORE attempting platform WS connection
        // so permit checks, TTL enforcement, and teardown continue across WS drops, reconnect
        // backoffs, slow device enumeration, and graceful shutdown drain. It is stopped only
        // below via `monitor.stop().await` after in-flight writes have drained and `shutdown_wifi`
        // has finished.
        let wifi_monitor = self
            .manager
            .spawn_wifi_uplink_monitor(self.config.wifi_uplink_check_interval);
        let mut backoff =
            BackoffSchedule::custom(self.config.backoff_base, self.config.backoff_cap);

        let (stop_reason, wifi_cleanup) = loop {
            if *shutdown.borrow() {
                let budget = shutdown::ShutdownBudget::new(self.config.uninstall_drain_timeout);
                let outcome = shutdown::drain_without_ws(
                    &self.manager,
                    &self.stopping,
                    &budget,
                    "loop_entry",
                )
                .await;
                break (ClientStopReason::Shutdown, outcome.wifi_cleanup);
            }
            match self
                .run_single_session(&mut shutdown, wifi_monitor.as_ref())
                .await
            {
                SessionEnd::Shutdown { wifi_cleanup } => {
                    if wifi_cleanup.is_cleaned() {
                        agent_info!("client", "收到停止信号，退出连接循环 wifi_cleanup=cleaned");
                    } else {
                        agent_warn!(
                            "client",
                            "收到停止信号，退出连接循环但无线直连清理未完成 wifi_cleanup={} reason={}",
                            wifi_cleanup.status_tag(),
                            wifi_cleanup.reason().unwrap_or("")
                        );
                    }
                    break (ClientStopReason::Shutdown, wifi_cleanup);
                }
                SessionEnd::Fatal {
                    reason: ClientStopReason::UninstallRequested(msg),
                    drained,
                    wifi_cleanup,
                } => {
                    self.uninstalling.store(true, Ordering::Release);
                    let in_flight = self.manager.active_write_count();
                    agent_info!(
                        "uninstall",
                        "触发远程卸载 reason={msg} active_writes={in_flight} drain_timeout_secs={}",
                        self.config.uninstall_drain_timeout.as_secs()
                    );
                    let cleanup = if !drained {
                        let budget =
                            shutdown::ShutdownBudget::new(self.config.uninstall_drain_timeout);
                        let outcome = shutdown::drain_without_ws(
                            &self.manager,
                            &self.stopping,
                            &budget,
                            "uninstall",
                        )
                        .await;
                        agent_info!(
                            "uninstall",
                            "在途打印写入等待结束 drained={} wifi_cleanup={}",
                            outcome.drained,
                            outcome.wifi_cleanup.status_tag()
                        );
                        outcome.wifi_cleanup
                    } else {
                        wifi_cleanup.unwrap_or(WifiCleanupStatus::Cleaned)
                    };
                    break (ClientStopReason::UninstallRequested(msg), cleanup);
                }
                SessionEnd::Fatal {
                    reason,
                    drained,
                    wifi_cleanup,
                } => {
                    agent_error!("client", "平台连接终止（不再重连） reason={reason:?}");
                    let cleanup = if !drained {
                        let budget =
                            shutdown::ShutdownBudget::new(self.config.uninstall_drain_timeout);
                        shutdown::drain_without_ws(
                            &self.manager,
                            &self.stopping,
                            &budget,
                            "fatal_stop",
                        )
                        .await
                        .wifi_cleanup
                    } else {
                        wifi_cleanup.unwrap_or(WifiCleanupStatus::Cleaned)
                    };
                    break (reason, cleanup);
                }
                SessionEnd::Disconnected {
                    had_welcome,
                    reason,
                } => {
                    if had_welcome {
                        backoff.reset();
                    }
                    let delay = backoff.next_delay();
                    agent_warn!(
                        "client",
                        "平台连接断开 server={} had_welcome={had_welcome} reason={reason} reconnect_in_ms={}",
                        self.server_base,
                        delay.as_millis()
                    );
                    tokio::select! {
                        _ = tokio::time::sleep(delay) => {}
                        _ = shutdown.changed() => {
                            if *shutdown.borrow() {
                                let budget = shutdown::ShutdownBudget::new(
                                    self.config.uninstall_drain_timeout,
                                );
                                let outcome = shutdown::drain_without_ws(
                                    &self.manager,
                                    &self.stopping,
                                    &budget,
                                    "reconnect_backoff",
                                )
                                .await;
                                break (ClientStopReason::Shutdown, outcome.wifi_cleanup);
                            }
                        }
                    }
                }
            }
        };

        self.record_wifi_cleanup(&wifi_cleanup);
        if let Some(monitor) = wifi_monitor {
            monitor.stop().await;
        }
        self.manager.clear_runtime_status();
        Ok(ClientStopOutcome {
            reason: stop_reason,
            wifi_cleanup,
        })
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

#[cfg(test)]
#[path = "uninstall_tests.rs"]
mod uninstall_tests;

#[cfg(test)]
#[path = "shutdown_tests.rs"]
mod shutdown_tests;

#[cfg(test)]
#[path = "bt_tests.rs"]
mod bt_tests;
