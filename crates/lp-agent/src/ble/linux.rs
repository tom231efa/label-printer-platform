//! Linux Bluetooth Low Energy (BLE GATT) backend using pure-Rust `zbus` over BlueZ D-Bus.
//!
//! Uses only BlueZ D-Bus APIs (`org.freedesktop.DBus.ObjectManager`, `org.bluez.Adapter1`,
//! `org.bluez.Device1`, `org.bluez.GattService1`, `org.bluez.GattCharacteristic1`, and
//! `org.freedesktop.DBus.Properties`) so `x86_64-unknown-linux-musl` and
//! `aarch64-unknown-linux-musl` static builds remain free of C library dependencies.

use crate::ble::{
    BleBackend, BleCharProps, BleCharacteristicInfo, BleDeviceSummary, BleError, BleFuture,
    BleGattConnection, BleGattNotification, DEFAULT_BLE_MTU, normalize_uuid, uuid_eq,
};
use futures_util::StreamExt;
use lp_agent_proto::build_ble_device_key;
use std::{collections::HashMap, time::Duration};
use tokio::{sync::mpsc, task::JoinHandle, time::Instant};
use zbus::{
    Connection, MatchRule, MessageStream, OwnedObjectPath, OwnedVariant, Variant,
    fdo::ManagedObjects, message::Type as MessageType,
};

/// Conservative concurrent BLE GATT connection cap for Linux BlueZ controllers (especially SBCs).
const LINUX_BLE_MAX_CONCURRENT: usize = 3;
const DBUS_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_SCAN_DURATION: Duration = Duration::from_secs(5);
const NOTIFY_CHANNEL_CAPACITY: usize = 128;

/// Linux native BLE GATT backend over BlueZ D-Bus.
#[derive(Debug, Default)]
pub struct LinuxBleBackend;

impl LinuxBleBackend {
    pub fn new() -> Self {
        Self
    }
}

impl BleBackend for LinuxBleBackend {
    fn is_supported(&self) -> bool {
        true
    }

    fn has_enabled_adapter(&self) -> BleFuture<'_, bool> {
        Box::pin(async {
            tokio::time::timeout(DBUS_TIMEOUT, has_powered_bluez_adapter())
                .await
                .map_err(|_| BleError::Timeout)?
        })
    }

    fn max_concurrent_connections(&self) -> usize {
        LINUX_BLE_MAX_CONCURRENT
    }

    fn enumerate_paired(&self) -> BleFuture<'_, Vec<BleDeviceSummary>> {
        Box::pin(async {
            tokio::time::timeout(DBUS_TIMEOUT, enumerate_bluez_ble(true))
                .await
                .map_err(|_| BleError::Timeout)?
        })
    }

    fn scan_once(
        &self,
        service_uuids: &[String],
        duration: Duration,
    ) -> BleFuture<'_, Vec<BleDeviceSummary>> {
        let wanted: Vec<String> = service_uuids.iter().map(|u| normalize_uuid(u)).collect();
        let clamped = duration.min(MAX_SCAN_DURATION);
        Box::pin(async move { scan_bluez_le(&wanted, clamped).await })
    }

    fn connect_gatt(
        &self,
        device_key: &str,
        timeout: Duration,
    ) -> BleFuture<'_, Box<dyn BleGattConnection>> {
        let key = device_key.to_owned();
        Box::pin(async move {
            let conn = connect_bluez_gatt(&key, timeout).await?;
            Ok(Box::new(conn) as Box<dyn BleGattConnection>)
        })
    }
}

async fn get_managed_objects(conn: &Connection) -> Result<ManagedObjects, BleError> {
    let reply = conn
        .call_method(
            Some("org.bluez"),
            "/",
            Some("org.freedesktop.DBus.ObjectManager"),
            "GetManagedObjects",
            &(),
        )
        .await
        .map_err(map_zbus_error)?;
    reply
        .body()
        .deserialize()
        .map_err(|err| BleError::Io(format!("解析 BlueZ 对象树失败：{err}")))
}

async fn open_system_bus() -> Result<Connection, BleError> {
    Connection::system().await.map_err(map_zbus_error)
}

async fn has_powered_bluez_adapter() -> Result<bool, BleError> {
    let conn = match open_system_bus().await {
        Ok(c) => c,
        Err(BleError::AdapterUnavailable(_)) => return Ok(false),
        Err(err) => return Err(err),
    };
    let objects = match get_managed_objects(&conn).await {
        Ok(o) => o,
        Err(BleError::AdapterUnavailable(_)) => return Ok(false),
        Err(err) => return Err(err),
    };
    Ok(find_powered_adapter_path(&objects).is_some())
}

async fn enumerate_bluez_ble(paired_only: bool) -> Result<Vec<BleDeviceSummary>, BleError> {
    let conn = match open_system_bus().await {
        Ok(c) => c,
        Err(BleError::AdapterUnavailable(_)) => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let objects = match get_managed_objects(&conn).await {
        Ok(o) => o,
        Err(BleError::AdapterUnavailable(_)) => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    Ok(extract_ble_devices(&objects, paired_only))
}

fn extract_ble_devices(objects: &ManagedObjects, paired_only: bool) -> Vec<BleDeviceSummary> {
    let mut by_key: HashMap<String, BleDeviceSummary> = HashMap::new();
    for (path, ifaces) in objects {
        let Some(props) = ifaces.get("org.bluez.Device1") else {
            continue;
        };
        let paired = prop_bool(props, "Paired").unwrap_or(false);
        if paired_only && !paired {
            continue;
        }
        let address = prop_str(props, "Address");
        let Some(device_key) = build_ble_device_key(address.as_deref(), Some(path.as_str())) else {
            continue;
        };
        let name = prop_str(props, "Name")
            .filter(|s| !s.trim().is_empty())
            .or_else(|| prop_str(props, "Alias").filter(|s| !s.trim().is_empty()));
        let connected = prop_bool(props, "Connected").unwrap_or(false);
        let service_uuids = prop_str_list(props, "UUIDs")
            .into_iter()
            .map(|u| normalize_uuid(&u))
            .collect();
        let rssi = prop_i16(props, "RSSI");

        let summary = BleDeviceSummary {
            device_key: device_key.clone(),
            address,
            name,
            paired,
            connected,
            service_uuids,
            rssi,
        };
        by_key
            .entry(device_key)
            .and_modify(|existing| {
                existing.paired |= summary.paired;
                existing.connected |= summary.connected;
                if existing.name.is_none() {
                    existing.name = summary.name.clone();
                }
                if existing.rssi.is_none() {
                    existing.rssi = summary.rssi;
                }
                for u in &summary.service_uuids {
                    if !existing.service_uuids.iter().any(|e| uuid_eq(e, u)) {
                        existing.service_uuids.push(u.clone());
                    }
                }
            })
            .or_insert(summary);
    }
    let mut list: Vec<BleDeviceSummary> = by_key.into_values().collect();
    list.sort_by(|a, b| a.device_key.cmp(&b.device_key));
    list
}

/// Pure evaluator deciding whether a BlueZ adapter is BOTH powered on AND positively confirmed to
/// support BLE central (GATT client) operations.
///
/// - Fails closed (`false`) if `Powered != Some(true)`.
/// - Requires BlueZ `Roles` to positively include `"central"` or `"central-peripheral"`.
/// - Missing `Roles` fails closed (`false`): neither `org.bluez.GattManager1` (local GATT server
///   registration) nor `org.bluez.LEAdvertisingManager1` (peripheral advertising) proves BLE
///   central capability.
fn adapter_supports_ble_central(powered: Option<bool>, roles: Option<&[String]>) -> bool {
    if powered != Some(true) {
        return false;
    }
    let Some(role_list) = roles else {
        return false;
    };
    role_list.iter().any(|r| {
        let lower = r.trim().to_ascii_lowercase();
        lower == "central" || lower == "central-peripheral"
    })
}

fn find_powered_adapter_path(objects: &ManagedObjects) -> Option<OwnedObjectPath> {
    for (path, ifaces) in objects {
        let Some(props) = ifaces.get("org.bluez.Adapter1") else {
            continue;
        };
        let powered = prop_bool(props, "Powered");
        let roles = props
            .get("Roles")
            .and_then(|v| Vec::<String>::try_from(v.clone()).ok());
        if adapter_supports_ble_central(powered, roles.as_deref()) {
            return Some(path.clone());
        }
    }
    None
}

async fn scan_bluez_le(
    wanted_uuids: &[String],
    duration: Duration,
) -> Result<Vec<BleDeviceSummary>, BleError> {
    let conn = open_system_bus().await?;
    let objects = get_managed_objects(&conn).await?;
    let Some(adapter_path) = find_powered_adapter_path(&objects) else {
        return Err(BleError::AdapterUnavailable(
            "未找到已开启的蓝牙适配器".into(),
        ));
    };

    let mut filter: HashMap<&str, Variant<'_>> = HashMap::new();
    filter.insert("Transport", Variant::from("le"));
    if !wanted_uuids.is_empty() {
        let uuids: Vec<&str> = wanted_uuids.iter().map(String::as_str).collect();
        filter.insert("UUIDs", Variant::from(uuids));
    }

    // BlueZ unions filters across clients; always re-filter in application code.
    let _ = conn
        .call_method(
            Some("org.bluez"),
            adapter_path.as_str(),
            Some("org.bluez.Adapter1"),
            "SetDiscoveryFilter",
            &(filter,),
        )
        .await;

    let started = conn
        .call_method(
            Some("org.bluez"),
            adapter_path.as_str(),
            Some("org.bluez.Adapter1"),
            "StartDiscovery",
            &(),
        )
        .await;
    let we_started = match started {
        Ok(_) => true,
        Err(err) if err.to_string().contains("InProgress") => false,
        Err(err) => return Err(map_zbus_error(err)),
    };

    tokio::time::sleep(duration).await;

    if we_started {
        let _ = conn
            .call_method(
                Some("org.bluez"),
                adapter_path.as_str(),
                Some("org.bluez.Adapter1"),
                "StopDiscovery",
                &(),
            )
            .await;
    }

    let updated = get_managed_objects(&conn).await?;
    let all = extract_ble_devices(&updated, false);
    Ok(all
        .into_iter()
        .filter(|d| {
            wanted_uuids.is_empty()
                || d.service_uuids
                    .iter()
                    .any(|u| wanted_uuids.iter().any(|w| uuid_eq(u, w)))
                || d.name.is_some()
        })
        .collect())
}

struct BluezCharEntry {
    path: OwnedObjectPath,
    mtu: u16,
}

struct LinuxBleConnection {
    conn: Connection,
    device_path: OwnedObjectPath,
    mtu: u16,
    chars: HashMap<String, BluezCharEntry>,
    notify_tasks: HashMap<String, JoinHandle<()>>,
    notify_tx: mpsc::Sender<BleGattNotification>,
    notify_rx: mpsc::Receiver<BleGattNotification>,
}

async fn connect_bluez_gatt(
    device_key: &str,
    timeout: Duration,
) -> Result<LinuxBleConnection, BleError> {
    let deadline = Instant::now() + timeout;
    let conn = open_system_bus().await?;
    let objects = get_managed_objects(&conn).await?;

    let mut target_path: Option<(OwnedObjectPath, bool, bool)> = None;
    for (path, ifaces) in &objects {
        let Some(props) = ifaces.get("org.bluez.Device1") else {
            continue;
        };
        let address = prop_str(props, "Address");
        let Some(key) = build_ble_device_key(address.as_deref(), Some(path.as_str())) else {
            continue;
        };
        if key.eq_ignore_ascii_case(device_key) {
            let connected = prop_bool(props, "Connected").unwrap_or(false);
            let resolved = prop_bool(props, "ServicesResolved").unwrap_or(false);
            target_path = Some((path.clone(), connected, resolved));
            break;
        }
    }
    let Some((device_path, connected, services_resolved)) = target_path else {
        return Err(BleError::NotFound);
    };

    if !connected {
        let rem = deadline
            .checked_duration_since(Instant::now())
            .ok_or(BleError::Timeout)?;
        tokio::time::timeout(
            rem,
            conn.call_method(
                Some("org.bluez"),
                device_path.as_str(),
                Some("org.bluez.Device1"),
                "Connect",
                &(),
            ),
        )
        .await
        .map_err(|_| BleError::Timeout)?
        .map_err(map_zbus_error)?;
    }

    if !services_resolved {
        loop {
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                let _ = disconnect_bluez_device(&conn, &device_path).await;
                return Err(BleError::Timeout);
            };
            if rem.is_zero() {
                let _ = disconnect_bluez_device(&conn, &device_path).await;
                return Err(BleError::Timeout);
            }
            if let Ok(reply) = conn
                .call_method(
                    Some("org.bluez"),
                    device_path.as_str(),
                    Some("org.freedesktop.DBus.Properties"),
                    "Get",
                    &("org.bluez.Device1", "ServicesResolved"),
                )
                .await
                && let Ok(val) = reply.body().deserialize::<OwnedVariant>()
                && bool::try_from(val).unwrap_or(false)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50).min(rem)).await;
        }
    }

    let (notify_tx, notify_rx) = mpsc::channel(NOTIFY_CHANNEL_CAPACITY);
    Ok(LinuxBleConnection {
        conn,
        device_path,
        mtu: DEFAULT_BLE_MTU,
        chars: HashMap::new(),
        notify_tasks: HashMap::new(),
        notify_tx,
        notify_rx,
    })
}

async fn disconnect_bluez_device(conn: &Connection, device_path: &OwnedObjectPath) {
    let _ = tokio::time::timeout(
        Duration::from_secs(2),
        conn.call_method(
            Some("org.bluez"),
            device_path.as_str(),
            Some("org.bluez.Device1"),
            "Disconnect",
            &(),
        ),
    )
    .await;
}

impl BleGattConnection for LinuxBleConnection {
    fn mtu(&self) -> u16 {
        self.mtu
    }

    fn request_mtu(&mut self, _desired: u16, _timeout: Duration) -> BleFuture<'_, u16> {
        let current = self.mtu;
        Box::pin(async move { Ok(current) })
    }

    fn discover_characteristics(
        &mut self,
        service_uuid: &str,
        timeout: Duration,
    ) -> BleFuture<'_, Vec<BleCharacteristicInfo>> {
        let target_svc = normalize_uuid(service_uuid);
        Box::pin(async move {
            let objects = tokio::time::timeout(timeout, get_managed_objects(&self.conn))
                .await
                .map_err(|_| BleError::Timeout)??;
            let dev_prefix = format!("{}/", self.device_path.as_str());

            let mut matching_service_paths = Vec::new();
            for (path, ifaces) in &objects {
                if !path.as_str().starts_with(&dev_prefix) {
                    continue;
                }
                if let Some(svc_props) = ifaces.get("org.bluez.GattService1")
                    && prop_str(svc_props, "UUID").is_some_and(|u| uuid_eq(&u, &target_svc))
                {
                    matching_service_paths.push(format!("{}/", path.as_str()));
                }
            }
            if matching_service_paths.is_empty() {
                return Err(BleError::NotFound);
            }

            let mut infos = Vec::new();
            let mut max_mtu = self.mtu;
            for (path, ifaces) in &objects {
                if !matching_service_paths
                    .iter()
                    .any(|p| path.as_str().starts_with(p))
                {
                    continue;
                }
                let Some(ch_props) = ifaces.get("org.bluez.GattCharacteristic1") else {
                    continue;
                };
                let Some(uuid) = prop_str(ch_props, "UUID").map(|u| normalize_uuid(&u)) else {
                    continue;
                };
                let flags = prop_str_list(ch_props, "Flags");
                let props = BleCharProps {
                    read: flags.iter().any(|f| f == "read"),
                    write: flags.iter().any(|f| f == "write"),
                    write_without_response: flags.iter().any(|f| f == "write-without-response"),
                    notify: flags.iter().any(|f| f == "notify"),
                    indicate: flags.iter().any(|f| f == "indicate"),
                };
                let ch_mtu = prop_u16(ch_props, "MTU")
                    .filter(|&m| m >= DEFAULT_BLE_MTU)
                    .unwrap_or(DEFAULT_BLE_MTU);
                max_mtu = max_mtu.max(ch_mtu);
                self.chars.insert(
                    uuid.clone(),
                    BluezCharEntry {
                        path: path.clone(),
                        mtu: ch_mtu,
                    },
                );
                infos.push(BleCharacteristicInfo {
                    uuid,
                    properties: props,
                });
            }
            self.mtu = max_mtu;
            Ok(infos)
        })
    }

    fn enable_notify(
        &mut self,
        _service_uuid: &str,
        char_uuid: &str,
        _cccd_uuid: Option<&str>,
        timeout: Duration,
    ) -> BleFuture<'_, ()> {
        let ch_norm = normalize_uuid(char_uuid);
        Box::pin(async move {
            let entry = self.chars.get(&ch_norm).ok_or(BleError::NotFound)?;
            let char_path = entry.path.clone();

            let rule = MatchRule::builder()
                .msg_type(MessageType::Signal)
                .interface("org.freedesktop.DBus.Properties")
                .member("PropertiesChanged")
                .path(char_path.as_str())
                .build()
                .map_err(map_zbus_error)?;
            let mut stream = MessageStream::for_match_rule(
                rule,
                &self.conn,
                std::num::NonZeroUsize::new(NOTIFY_CHANNEL_CAPACITY),
            )
            .await
            .map_err(map_zbus_error)?;

            let tx = self.notify_tx.clone();
            let uuid_owned = ch_norm.clone();
            let task = tokio::spawn(async move {
                while let Some(Ok(msg)) = stream.next().await {
                    let Ok((iface, changed, _invalidated)) =
                        msg.body()
                            .deserialize::<(String, HashMap<String, OwnedVariant>, Vec<String>)>()
                    else {
                        continue;
                    };
                    if iface != "org.bluez.GattCharacteristic1" {
                        continue;
                    }
                    if let Some(val) = changed.get("Value")
                        && let Ok(bytes) = Vec::<u8>::try_from(val.clone())
                    {
                        let _ = tx
                            .send(BleGattNotification {
                                characteristic_uuid: uuid_owned.clone(),
                                data: bytes,
                            })
                            .await;
                    }
                }
            });

            let res = tokio::time::timeout(
                timeout,
                self.conn.call_method(
                    Some("org.bluez"),
                    char_path.as_str(),
                    Some("org.bluez.GattCharacteristic1"),
                    "StartNotify",
                    &(),
                ),
            )
            .await;
            match res {
                Ok(Ok(_)) => {
                    if let Some(prev) = self.notify_tasks.insert(ch_norm, task) {
                        prev.abort();
                    }
                    Ok(())
                }
                Ok(Err(err)) => {
                    task.abort();
                    Err(map_zbus_error(err))
                }
                Err(_) => {
                    task.abort();
                    Err(BleError::Timeout)
                }
            }
        })
    }

    fn disable_notify(
        &mut self,
        _service_uuid: &str,
        char_uuid: &str,
        _cccd_uuid: Option<&str>,
        timeout: Duration,
    ) -> BleFuture<'_, ()> {
        let ch_norm = normalize_uuid(char_uuid);
        Box::pin(async move {
            if let Some(task) = self.notify_tasks.remove(&ch_norm) {
                task.abort();
            }
            if let Some(entry) = self.chars.get(&ch_norm) {
                let _ = tokio::time::timeout(
                    timeout,
                    self.conn.call_method(
                        Some("org.bluez"),
                        entry.path.as_str(),
                        Some("org.bluez.GattCharacteristic1"),
                        "StopNotify",
                        &(),
                    ),
                )
                .await;
            }
            Ok(())
        })
    }

    fn read_characteristic(
        &mut self,
        _service_uuid: &str,
        char_uuid: &str,
        timeout: Duration,
    ) -> BleFuture<'_, Vec<u8>> {
        let ch_norm = normalize_uuid(char_uuid);
        Box::pin(async move {
            let entry = self.chars.get(&ch_norm).ok_or(BleError::NotFound)?;
            let opts: HashMap<&str, Variant<'_>> = HashMap::new();
            let reply = tokio::time::timeout(
                timeout,
                self.conn.call_method(
                    Some("org.bluez"),
                    entry.path.as_str(),
                    Some("org.bluez.GattCharacteristic1"),
                    "ReadValue",
                    &(opts,),
                ),
            )
            .await
            .map_err(|_| BleError::Timeout)?
            .map_err(map_zbus_error)?;
            reply
                .body()
                .deserialize::<Vec<u8>>()
                .map_err(|err| BleError::Io(format!("解析 GATT 读取响应失败：{err}")))
        })
    }

    fn write_characteristic(
        &mut self,
        _service_uuid: &str,
        char_uuid: &str,
        data: &[u8],
        with_response: bool,
        timeout: Duration,
    ) -> BleFuture<'_, ()> {
        let ch_norm = normalize_uuid(char_uuid);
        let payload = data.to_vec();
        Box::pin(async move {
            let entry = self.chars.get(&ch_norm).ok_or(BleError::NotFound)?;
            let _ = entry.mtu;
            let mut opts: HashMap<&str, Variant<'_>> = HashMap::new();
            opts.insert(
                "type",
                Variant::from(if with_response { "request" } else { "command" }),
            );
            tokio::time::timeout(
                timeout,
                self.conn.call_method(
                    Some("org.bluez"),
                    entry.path.as_str(),
                    Some("org.bluez.GattCharacteristic1"),
                    "WriteValue",
                    &(payload, opts),
                ),
            )
            .await
            .map_err(|_| BleError::Timeout)?
            .map_err(map_zbus_error)?;
            Ok(())
        })
    }

    fn recv_notification(&mut self, timeout: Duration) -> BleFuture<'_, BleGattNotification> {
        Box::pin(async move {
            if timeout.is_zero() {
                return match self.notify_rx.try_recv() {
                    Ok(notif) => Ok(notif),
                    Err(mpsc::error::TryRecvError::Empty) => Err(BleError::Timeout),
                    Err(mpsc::error::TryRecvError::Disconnected) => Err(BleError::Detached),
                };
            }
            match tokio::time::timeout(timeout, self.notify_rx.recv()).await {
                Ok(Some(notif)) => Ok(notif),
                Ok(None) => Err(BleError::Detached),
                Err(_) => Err(BleError::Timeout),
            }
        })
    }

    fn disconnect(&mut self) -> BleFuture<'_, ()> {
        Box::pin(async move {
            for (_, task) in self.notify_tasks.drain() {
                task.abort();
            }
            disconnect_bluez_device(&self.conn, &self.device_path).await;
            Ok(())
        })
    }
}

fn prop_str(props: &HashMap<String, OwnedVariant>, key: &str) -> Option<String> {
    props
        .get(key)
        .and_then(|v| String::try_from(v.clone()).ok())
}

fn prop_bool(props: &HashMap<String, OwnedVariant>, key: &str) -> Option<bool> {
    props.get(key).and_then(|v| bool::try_from(v.clone()).ok())
}

fn prop_i16(props: &HashMap<String, OwnedVariant>, key: &str) -> Option<i16> {
    props.get(key).and_then(|v| i16::try_from(v.clone()).ok())
}

fn prop_u16(props: &HashMap<String, OwnedVariant>, key: &str) -> Option<u16> {
    props.get(key).and_then(|v| u16::try_from(v.clone()).ok())
}

fn prop_str_list(props: &HashMap<String, OwnedVariant>, key: &str) -> Vec<String> {
    props
        .get(key)
        .and_then(|v| Vec::<String>::try_from(v.clone()).ok())
        .unwrap_or_default()
}

fn map_zbus_error(err: zbus::Error) -> BleError {
    let text = err.to_string();
    let lower = text.to_ascii_lowercase();
    if lower.contains("serviceunknown")
        || lower.contains("namehasnoowner")
        || lower.contains("no such file or directory")
        || lower.contains("not ready")
    {
        return BleError::AdapterUnavailable("BlueZ 服务不可用".into());
    }
    if lower.contains("accessdenied") || lower.contains("notpermitted") {
        return BleError::PermissionDenied("缺少 BlueZ D-Bus 访问权限".into());
    }
    if lower.contains("authentication") || lower.contains("insufficient") {
        return BleError::PairingRequired;
    }
    if lower.contains("0x80") || lower.contains("att error: 0x80") || lower.contains("code 128") {
        return BleError::GattStatus(0x80);
    }
    if lower.contains("notconnected") || lower.contains("disconnected") {
        return BleError::Detached;
    }
    if lower.contains("inprogress") || lower.contains("busy") {
        return BleError::Busy;
    }
    BleError::Io(text)
}

#[cfg(test)]
#[path = "linux_tests.rs"]
mod tests;
