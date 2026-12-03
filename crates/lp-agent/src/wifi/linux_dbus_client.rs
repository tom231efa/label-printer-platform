//! Thin NetworkManager D-Bus + Linux kernel route/ifindex transport abstraction (`NmDbusClient`)
//! so `LinuxWifiDirectBackend` executes its full production state machine both on real Linux
//! NetworkManager D-Bus (`SystemNmDbusClient`) and against simulated D-Bus responses in tests.

use crate::{
    agent_info,
    wifi::{
        UplinkHint, WifiError, WifiFuture, WifiResult,
        linux::{
            dbus::{DBUS_CALL_TIMEOUT, SIGNAL_QUEUE_CAPACITY, linux_if_nametoindex},
            net::{LinuxLiveRouteSnapshot, query_linux_live_route_snapshot},
            nm::{
                DBUS_IFACE_PROPERTIES, NM_BUS_NAME, NM_IFACE_ACTIVE_CONN, NM_IFACE_DEVICE,
                NM_IFACE_DEVICE_WIRELESS, NM_IFACE_MANAGER, NM_IFACE_SETTINGS,
                NM_IFACE_SETTINGS_CONN, NM_OBJECT_PATH, NM_SETTINGS_PATH, NmConnectionSettings,
                NmOptionMap, is_scan_rate_limited_error, map_nm_dbus_error, prop_i64,
            },
        },
        permit::WifiPermitLease,
    },
};
use futures_util::StreamExt;
use std::{
    collections::HashMap,
    num::NonZeroUsize,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::time::Instant;
use zbus::{
    Connection, MatchRule, MessageStream, ObjectPath, OwnedObjectPath, OwnedVariant, Variant,
    message::Type as MessageType,
};

/// One NetworkManager activation-relevant D-Bus signal event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NmActivationSignal {
    DeviceStateChanged {
        new_state: u32,
        old_state: u32,
        reason: u32,
    },
    ActiveConnStateChanged {
        state: u32,
        reason: u32,
    },
}

/// Async stream of NetworkManager D-Bus signals during connection activation.
pub(crate) trait NmSignalStream: Send {
    fn next_signal(&mut self) -> WifiFuture<'_, Option<NmActivationSignal>>;
}

/// Pure OS/D-Bus transport interface for NetworkManager and Linux Netlink queries.
/// Contains zero policy/guard decisions — every safety guard lives in `linux*.rs`.
pub(crate) trait NmDbusClient: Send + Sync {
    fn get_all_props<'a>(
        &'a self,
        path: &'a str,
        iface: &'a str,
    ) -> WifiFuture<'a, WifiResult<HashMap<String, OwnedVariant>>>;

    fn get_prop<'a>(
        &'a self,
        path: &'a str,
        iface: &'a str,
        prop: &'a str,
    ) -> WifiFuture<'a, WifiResult<OwnedVariant>>;

    fn get_devices(&self) -> WifiFuture<'_, WifiResult<Vec<OwnedObjectPath>>>;

    fn list_settings_connections(&self) -> WifiFuture<'_, WifiResult<Vec<OwnedObjectPath>>>;

    fn get_connection_settings<'a>(
        &'a self,
        settings_path: &'a str,
    ) -> WifiFuture<'a, WifiResult<NmConnectionSettings>>;

    /// Requests a scan on `dev_path`. Returns `Ok(true)` if started, `Ok(false)` if rate-limited.
    fn request_scan<'a>(&'a self, dev_path: &'a str) -> WifiFuture<'a, WifiResult<bool>>;

    fn wait_scan_completed<'a>(
        &'a self,
        dev_path: &'a str,
        initial_last_scan: i64,
        timeout: Duration,
        permit: &'a WifiPermitLease,
    ) -> WifiFuture<'a, WifiResult<()>>;

    fn get_all_access_points<'a>(
        &'a self,
        dev_path: &'a str,
    ) -> WifiFuture<'a, WifiResult<Vec<OwnedObjectPath>>>;

    /// Subscribes to `Device.StateChanged` BEFORE `AddAndActivateConnection2` so fast failures are
    /// never missed, then attaches `ActiveConnection.StateChanged` once the path is known.
    fn subscribe_device_state_changed<'a>(
        &'a self,
        dev_path: &'a str,
        ssid_hint: &'a str,
    ) -> WifiFuture<'a, WifiResult<Box<dyn NmSignalStream>>>;

    fn subscribe_active_conn_state_changed<'a>(
        &'a self,
        active_conn_path: &'a str,
    ) -> WifiFuture<'a, Option<Box<dyn NmSignalStream>>>;

    fn add_and_activate_connection2<'a>(
        &'a self,
        settings: NmConnectionSettings,
        dev_path: &'a str,
        options: NmOptionMap,
        ssid_hint: &'a str,
    ) -> WifiFuture<'a, WifiResult<(OwnedObjectPath, OwnedObjectPath)>>;

    fn deactivate_connection<'a>(
        &'a self,
        active_conn_path: &'a str,
    ) -> WifiFuture<'a, WifiResult<()>>;

    fn delete_settings_connection<'a>(
        &'a self,
        settings_path: &'a str,
    ) -> WifiFuture<'a, WifiResult<()>>;

    fn query_live_route_snapshot(
        &self,
        uplink_hint: Option<UplinkHint>,
    ) -> WifiFuture<'_, WifiResult<LinuxLiveRouteSnapshot>>;

    fn if_nametoindex(&self, if_name: &str) -> Option<u32>;
}

struct ZbusDeviceSignalStream(MessageStream);

impl NmSignalStream for ZbusDeviceSignalStream {
    fn next_signal(&mut self) -> WifiFuture<'_, Option<NmActivationSignal>> {
        Box::pin(async move {
            loop {
                let msg = self.0.next().await?;
                let Ok(msg) = msg else {
                    continue;
                };
                if let Ok((new_state, old_state, reason)) =
                    msg.body().deserialize::<(u32, u32, u32)>()
                {
                    return Some(NmActivationSignal::DeviceStateChanged {
                        new_state,
                        old_state,
                        reason,
                    });
                }
            }
        })
    }
}

struct ZbusActiveConnSignalStream(MessageStream);

impl NmSignalStream for ZbusActiveConnSignalStream {
    fn next_signal(&mut self) -> WifiFuture<'_, Option<NmActivationSignal>> {
        Box::pin(async move {
            loop {
                let msg = self.0.next().await?;
                let Ok(msg) = msg else {
                    continue;
                };
                if let Ok((state, reason)) = msg.body().deserialize::<(u32, u32)>() {
                    return Some(NmActivationSignal::ActiveConnStateChanged { state, reason });
                }
            }
        })
    }
}

/// Production NetworkManager client talking to the real Linux system D-Bus and Netlink.
#[derive(Default)]
pub(crate) struct SystemNmDbusClient {
    bus: tokio::sync::Mutex<Option<Connection>>,
    nm_unavailable_logged: AtomicBool,
}

impl SystemNmDbusClient {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    async fn connect_bus(&self) -> WifiResult<Connection> {
        let mut guard = self.bus.lock().await;
        if let Some(conn) = guard.as_ref()
            && !conn.is_closed()
        {
            return Ok(conn.clone());
        }
        *guard = None;
        let conn = tokio::time::timeout(DBUS_CALL_TIMEOUT, Connection::system())
            .await
            .map_err(|_| WifiError::NmUnavailable("连接系统 D-Bus 超时".into()))?
            .map_err(|err| self.map_error(err, None))?;
        *guard = Some(conn.clone());
        Ok(conn)
    }

    async fn reset_bus_if_needed(&self, conn: &Connection, err: &WifiError) {
        if conn.is_closed() || matches!(err, WifiError::NmUnavailable(_)) {
            let mut guard = self.bus.lock().await;
            if guard.as_ref().is_some_and(|c| c.is_closed())
                || matches!(err, WifiError::NmUnavailable(_))
            {
                *guard = None;
            }
        }
    }

    fn note_nm_available(&self) {
        self.nm_unavailable_logged.store(false, Ordering::Relaxed);
    }

    fn map_error(&self, err: zbus::Error, ssid_hint: Option<&str>) -> WifiError {
        let mapped = map_nm_dbus_error(&err.to_string(), ssid_hint);
        if matches!(mapped, WifiError::NmUnavailable(_))
            && !self.nm_unavailable_logged.swap(true, Ordering::Relaxed)
        {
            agent_info!(
                "wifi",
                "未检测到运行中的 NetworkManager 或系统总线，无线直连暂不可用（仅支持 NetworkManager）"
            );
        }
        mapped
    }
}

impl NmDbusClient for SystemNmDbusClient {
    fn get_all_props<'a>(
        &'a self,
        path: &'a str,
        iface: &'a str,
    ) -> WifiFuture<'a, WifiResult<HashMap<String, OwnedVariant>>> {
        Box::pin(async move {
            let conn = self.connect_bus().await?;
            let reply = tokio::time::timeout(
                DBUS_CALL_TIMEOUT,
                conn.call_method(
                    Some(NM_BUS_NAME),
                    path,
                    Some(DBUS_IFACE_PROPERTIES),
                    "GetAll",
                    &(iface,),
                ),
            )
            .await
            .map_err(|_| WifiError::Timeout("D-Bus GetAll 超时".into()))?
            .map_err(|err| self.map_error(err, None));
            let reply = match reply {
                Ok(r) => {
                    if path == NM_OBJECT_PATH && iface == NM_IFACE_MANAGER {
                        self.note_nm_available();
                    }
                    r
                }
                Err(mapped) => {
                    self.reset_bus_if_needed(&conn, &mapped).await;
                    return Err(mapped);
                }
            };
            reply
                .body()
                .deserialize()
                .map_err(|err| WifiError::Io(format!("解析 D-Bus GetAll 响应失败：{err}")))
        })
    }

    fn get_prop<'a>(
        &'a self,
        path: &'a str,
        iface: &'a str,
        prop: &'a str,
    ) -> WifiFuture<'a, WifiResult<OwnedVariant>> {
        Box::pin(async move {
            let conn = self.connect_bus().await?;
            let reply = tokio::time::timeout(
                DBUS_CALL_TIMEOUT,
                conn.call_method(
                    Some(NM_BUS_NAME),
                    path,
                    Some(DBUS_IFACE_PROPERTIES),
                    "Get",
                    &(iface, prop),
                ),
            )
            .await
            .map_err(|_| WifiError::Timeout("D-Bus Get 超时".into()))?
            .map_err(|err| self.map_error(err, None));
            let reply = match reply {
                Ok(r) => r,
                Err(mapped) => {
                    self.reset_bus_if_needed(&conn, &mapped).await;
                    return Err(mapped);
                }
            };
            reply
                .body()
                .deserialize()
                .map_err(|err| WifiError::Io(format!("解析 D-Bus Get 响应失败：{err}")))
        })
    }

    fn get_devices(&self) -> WifiFuture<'_, WifiResult<Vec<OwnedObjectPath>>> {
        Box::pin(async move {
            let conn = self.connect_bus().await?;
            let reply = tokio::time::timeout(
                DBUS_CALL_TIMEOUT,
                conn.call_method(
                    Some(NM_BUS_NAME),
                    NM_OBJECT_PATH,
                    Some(NM_IFACE_MANAGER),
                    "GetDevices",
                    &(),
                ),
            )
            .await
            .map_err(|_| WifiError::Timeout("列举 NetworkManager 设备超时".into()))?
            .map_err(|err| self.map_error(err, None))?;
            reply
                .body()
                .deserialize()
                .map_err(|err| WifiError::Io(format!("解析设备列表失败：{err}")))
        })
    }

    fn list_settings_connections(&self) -> WifiFuture<'_, WifiResult<Vec<OwnedObjectPath>>> {
        Box::pin(async move {
            let conn = self.connect_bus().await?;
            let reply = tokio::time::timeout(
                DBUS_CALL_TIMEOUT,
                conn.call_method(
                    Some(NM_BUS_NAME),
                    NM_SETTINGS_PATH,
                    Some(NM_IFACE_SETTINGS),
                    "ListConnections",
                    &(),
                ),
            )
            .await
            .map_err(|_| WifiError::Timeout("列举 NetworkManager 临时配置超时".into()))?
            .map_err(|err| self.map_error(err, None))?;
            reply
                .body()
                .deserialize()
                .map_err(|err| WifiError::Io(format!("解析 NetworkManager 配置列表失败：{err}")))
        })
    }

    fn get_connection_settings<'a>(
        &'a self,
        settings_path: &'a str,
    ) -> WifiFuture<'a, WifiResult<NmConnectionSettings>> {
        Box::pin(async move {
            let conn = self.connect_bus().await?;
            let reply = tokio::time::timeout(
                DBUS_CALL_TIMEOUT,
                conn.call_method(
                    Some(NM_BUS_NAME),
                    settings_path,
                    Some(NM_IFACE_SETTINGS_CONN),
                    "GetSettings",
                    &(),
                ),
            )
            .await
            .map_err(|_| WifiError::Timeout("读取临时配置内容超时".into()))?
            .map_err(|err| WifiError::Io(err.to_string()))?;
            reply
                .body()
                .deserialize()
                .map_err(|err| WifiError::Io(format!("解析临时配置内容失败：{err}")))
        })
    }

    fn request_scan<'a>(&'a self, dev_path: &'a str) -> WifiFuture<'a, WifiResult<bool>> {
        Box::pin(async move {
            let conn = self.connect_bus().await?;
            let opts: HashMap<&str, Variant<'_>> = HashMap::new();
            match tokio::time::timeout(
                DBUS_CALL_TIMEOUT,
                conn.call_method(
                    Some(NM_BUS_NAME),
                    dev_path,
                    Some(NM_IFACE_DEVICE_WIRELESS),
                    "RequestScan",
                    &(opts,),
                ),
            )
            .await
            {
                Ok(Ok(_)) => Ok(true),
                Ok(Err(err)) => {
                    if is_scan_rate_limited_error(&err.to_string()) {
                        Ok(false)
                    } else {
                        let mapped = self.map_error(err, None);
                        self.reset_bus_if_needed(&conn, &mapped).await;
                        Err(mapped)
                    }
                }
                Err(_) => Err(WifiError::Timeout("发起无线扫描超时".into())),
            }
        })
    }

    fn wait_scan_completed<'a>(
        &'a self,
        dev_path: &'a str,
        initial_last_scan: i64,
        timeout: Duration,
        permit: &'a WifiPermitLease,
    ) -> WifiFuture<'a, WifiResult<()>> {
        Box::pin(async move {
            if timeout.is_zero() {
                return Ok(());
            }
            let conn = self.connect_bus().await?;
            let prop_rule = MatchRule::builder()
                .msg_type(MessageType::Signal)
                .interface(DBUS_IFACE_PROPERTIES)
                .member("PropertiesChanged")
                .path(dev_path)
                .build()
                .map_err(|err| self.map_error(err, None))?;
            let mut stream = MessageStream::for_match_rule(
                prop_rule,
                &conn,
                NonZeroUsize::new(SIGNAL_QUEUE_CAPACITY),
            )
            .await
            .map_err(|err| self.map_error(err, None))?;

            let deadline = Instant::now() + timeout;
            while let Some(rem) = deadline.checked_duration_since(Instant::now()) {
                permit.check()?;
                if rem.is_zero() {
                    break;
                }
                tokio::select! {
                    biased;
                    err = permit.wait_revoked() => return Err(err),
                    res = tokio::time::timeout(rem, stream.next()) => match res {
                        Ok(Some(Ok(msg))) => {
                            let Ok((iface, changed, _)) = msg.body().deserialize::<(
                                String,
                                HashMap<String, OwnedVariant>,
                                Vec<String>,
                            )>() else {
                                continue;
                            };
                            if iface == NM_IFACE_DEVICE_WIRELESS
                                && let Some(ts) = prop_i64(&changed, "LastScan")
                                && ts != initial_last_scan
                            {
                                break;
                            }
                        }
                        Ok(Some(Err(_))) | Ok(None) | Err(_) => break,
                    }
                }
            }
            Ok(())
        })
    }

    fn get_all_access_points<'a>(
        &'a self,
        dev_path: &'a str,
    ) -> WifiFuture<'a, WifiResult<Vec<OwnedObjectPath>>> {
        Box::pin(async move {
            let conn = self.connect_bus().await?;
            let reply = tokio::time::timeout(
                DBUS_CALL_TIMEOUT,
                conn.call_method(
                    Some(NM_BUS_NAME),
                    dev_path,
                    Some(NM_IFACE_DEVICE_WIRELESS),
                    "GetAllAccessPoints",
                    &(),
                ),
            )
            .await
            .map_err(|_| WifiError::Timeout("读取扫描结果超时".into()))?
            .map_err(|err| self.map_error(err, None))?;
            reply
                .body()
                .deserialize()
                .map_err(|err| WifiError::Io(format!("解析扫描接入点列表失败：{err}")))
        })
    }

    fn subscribe_device_state_changed<'a>(
        &'a self,
        dev_path: &'a str,
        ssid_hint: &'a str,
    ) -> WifiFuture<'a, WifiResult<Box<dyn NmSignalStream>>> {
        Box::pin(async move {
            let conn = self.connect_bus().await?;
            let rule = MatchRule::builder()
                .msg_type(MessageType::Signal)
                .interface(NM_IFACE_DEVICE)
                .member("StateChanged")
                .path(dev_path)
                .build()
                .map_err(|err| self.map_error(err, Some(ssid_hint)))?;
            let stream = MessageStream::for_match_rule(
                rule,
                &conn,
                NonZeroUsize::new(SIGNAL_QUEUE_CAPACITY),
            )
            .await
            .map_err(|err| self.map_error(err, Some(ssid_hint)))?;
            Ok(Box::new(ZbusDeviceSignalStream(stream)) as Box<dyn NmSignalStream>)
        })
    }

    fn subscribe_active_conn_state_changed<'a>(
        &'a self,
        active_conn_path: &'a str,
    ) -> WifiFuture<'a, Option<Box<dyn NmSignalStream>>> {
        Box::pin(async move {
            let conn = self.connect_bus().await.ok()?;
            let rule = MatchRule::builder()
                .msg_type(MessageType::Signal)
                .interface(NM_IFACE_ACTIVE_CONN)
                .member("StateChanged")
                .path(active_conn_path)
                .build()
                .ok()?;
            let stream = MessageStream::for_match_rule(
                rule,
                &conn,
                NonZeroUsize::new(SIGNAL_QUEUE_CAPACITY),
            )
            .await
            .ok()?;
            Some(Box::new(ZbusActiveConnSignalStream(stream)) as Box<dyn NmSignalStream>)
        })
    }

    fn add_and_activate_connection2<'a>(
        &'a self,
        settings: NmConnectionSettings,
        dev_path: &'a str,
        options: NmOptionMap,
        ssid_hint: &'a str,
    ) -> WifiFuture<'a, WifiResult<(OwnedObjectPath, OwnedObjectPath)>> {
        Box::pin(async move {
            let conn = self.connect_bus().await?;
            let dev_obj = ObjectPath::try_from(dev_path)
                .map_err(|err| WifiError::Io(format!("设备对象路径无效：{err}")))?;
            let specific_object = ObjectPath::from_static_str_unchecked("/");
            let reply = match tokio::time::timeout(
                DBUS_CALL_TIMEOUT,
                conn.call_method(
                    Some(NM_BUS_NAME),
                    NM_OBJECT_PATH,
                    Some(NM_IFACE_MANAGER),
                    "AddAndActivateConnection2",
                    &(settings, dev_obj, specific_object, options),
                ),
            )
            .await
            {
                Ok(Ok(reply)) => reply,
                Ok(Err(err)) => {
                    let mapped = self.map_error(err, Some(ssid_hint));
                    self.reset_bus_if_needed(&conn, &mapped).await;
                    return Err(mapped);
                }
                Err(_) => {
                    return Err(WifiError::Timeout(
                        "请求 NetworkManager 建立直连超时".into(),
                    ));
                }
            };
            let (settings_path, active_conn_path, _extra): (
                OwnedObjectPath,
                OwnedObjectPath,
                HashMap<String, OwnedVariant>,
            ) = reply
                .body()
                .deserialize()
                .map_err(|err| WifiError::Io(format!("解析激活连接响应失败：{err}")))?;
            Ok((settings_path, active_conn_path))
        })
    }

    fn deactivate_connection<'a>(
        &'a self,
        active_conn_path: &'a str,
    ) -> WifiFuture<'a, WifiResult<()>> {
        Box::pin(async move {
            let conn = self.connect_bus().await?;
            let ac_obj = ObjectPath::try_from(active_conn_path)
                .map_err(|err| WifiError::Io(format!("活动连接对象路径无效：{err}")))?;
            match tokio::time::timeout(
                DBUS_CALL_TIMEOUT,
                conn.call_method(
                    Some(NM_BUS_NAME),
                    NM_OBJECT_PATH,
                    Some(NM_IFACE_MANAGER),
                    "DeactivateConnection",
                    &(ac_obj,),
                ),
            )
            .await
            {
                Ok(Ok(_)) => Ok(()),
                Ok(Err(err)) => Err(WifiError::Io(err.to_string())),
                Err(_) => Err(WifiError::Timeout(
                    "停用 NetworkManager 临时连接超时".into(),
                )),
            }
        })
    }

    fn delete_settings_connection<'a>(
        &'a self,
        settings_path: &'a str,
    ) -> WifiFuture<'a, WifiResult<()>> {
        Box::pin(async move {
            let conn = self.connect_bus().await?;
            match tokio::time::timeout(
                DBUS_CALL_TIMEOUT,
                conn.call_method(
                    Some(NM_BUS_NAME),
                    settings_path,
                    Some(NM_IFACE_SETTINGS_CONN),
                    "Delete",
                    &(),
                ),
            )
            .await
            {
                Ok(Ok(_)) => Ok(()),
                Ok(Err(err)) => Err(WifiError::Io(err.to_string())),
                Err(_) => Err(WifiError::Timeout("删除临时无线配置超时".into())),
            }
        })
    }

    fn query_live_route_snapshot(
        &self,
        uplink_hint: Option<UplinkHint>,
    ) -> WifiFuture<'_, WifiResult<LinuxLiveRouteSnapshot>> {
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                query_linux_live_route_snapshot(uplink_hint.as_ref())
            })
            .await
            .map_err(|err| WifiError::Io(format!("查询 Linux 路由表线程异常：{err}")))?
        })
    }

    fn if_nametoindex(&self, if_name: &str) -> Option<u32> {
        linux_if_nametoindex(if_name)
    }
}
