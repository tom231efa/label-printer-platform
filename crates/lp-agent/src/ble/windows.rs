//! Windows Bluetooth Low Energy (BLE GATT) backend via WinRT (`windows` crate).
//!
//! Uses Microsoft's official WinRT APIs:
//! - `Windows.Devices.Enumeration.DeviceInformation` for enumerating paired BLE peripherals
//! - `Windows.Devices.Bluetooth.Advertisement.BluetoothLEAdvertisementWatcher` for bounded scans
//! - `Windows.Devices.Bluetooth.BluetoothLEDevice` + `GenericAttributeProfile::{GattSession,
//!   GattDeviceService, GattCharacteristic}` for GATT client communication and ATT MTU query
//!
//! Session 0 (`LocalSystem` service) note: Windows restricts WinRT Bluetooth APIs in some
//! Session 0 service configurations; errors are surfaced cleanly without crashing the agent.

use crate::ble::{
    BleBackend, BleCharProps, BleCharacteristicInfo, BleDeviceSummary, BleError, BleFuture,
    BleGattConnection, BleGattNotification, DEFAULT_BLE_MTU, format_bt_address_u64, normalize_uuid,
    parse_bt_address_u64, uuid_eq,
};
use lp_agent_proto::build_ble_device_key;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::mpsc;
use windows::{
    Devices::{
        Bluetooth::{
            Advertisement::{
                BluetoothLEAdvertisementReceivedEventArgs, BluetoothLEAdvertisementWatcher,
                BluetoothLEScanningMode,
            },
            BluetoothAdapter, BluetoothCacheMode, BluetoothConnectionStatus, BluetoothLEDevice,
            GenericAttributeProfile::{
                GattCharacteristic, GattCharacteristicProperties,
                GattClientCharacteristicConfigurationDescriptorValue, GattCommunicationStatus,
                GattDeviceService, GattSession, GattValueChangedEventArgs, GattWriteOption,
            },
        },
        Enumeration::DeviceInformation,
    },
    Foundation::TypedEventHandler,
    Storage::Streams::{DataReader, DataWriter},
    core::{GUID, HSTRING},
};

/// Conservative concurrent BLE connection budget on Windows WinRT Bluetooth stacks.
const WINDOWS_BLE_MAX_CONCURRENT: usize = 3;
const MAX_SCAN_DURATION: Duration = Duration::from_secs(5);
const NOTIFY_CHANNEL_CAPACITY: usize = 128;

/// Windows WinRT BLE GATT backend.
#[derive(Debug, Default)]
pub struct WindowsBleBackend;

impl WindowsBleBackend {
    pub fn new() -> Self {
        Self
    }
}

impl BleBackend for WindowsBleBackend {
    fn is_supported(&self) -> bool {
        true
    }

    fn has_enabled_adapter(&self) -> BleFuture<'_, bool> {
        Box::pin(async {
            tokio::task::spawn_blocking(has_enabled_adapter_blocking)
                .await
                .map_err(|e| BleError::Io(format!("检测蓝牙适配器任务异常: {e}")))?
        })
    }

    fn max_concurrent_connections(&self) -> usize {
        WINDOWS_BLE_MAX_CONCURRENT
    }

    fn enumerate_paired(&self) -> BleFuture<'_, Vec<BleDeviceSummary>> {
        Box::pin(async {
            tokio::task::spawn_blocking(enumerate_paired_blocking)
                .await
                .map_err(|e| BleError::Io(format!("枚举任务异常: {e}")))?
        })
    }

    fn scan_once(
        &self,
        service_uuids: &[String],
        duration: Duration,
    ) -> BleFuture<'_, Vec<BleDeviceSummary>> {
        let wanted: Vec<String> = service_uuids.iter().map(|u| normalize_uuid(u)).collect();
        let clamped = duration.min(MAX_SCAN_DURATION);
        Box::pin(async move {
            tokio::task::spawn_blocking(move || scan_once_blocking(&wanted, clamped))
                .await
                .map_err(|e| BleError::Io(format!("扫描任务异常: {e}")))?
        })
    }

    fn connect_gatt(
        &self,
        device_key: &str,
        timeout: Duration,
    ) -> BleFuture<'_, Box<dyn BleGattConnection>> {
        let key = device_key.to_owned();
        Box::pin(async move {
            let fut = tokio::task::spawn_blocking(move || connect_gatt_blocking(&key));
            let conn = tokio::time::timeout(timeout, fut)
                .await
                .map_err(|_| BleError::Timeout)?
                .map_err(|e| BleError::Io(format!("连接任务异常: {e}")))??;
            Ok(Box::new(conn) as Box<dyn BleGattConnection>)
        })
    }
}

fn map_win_err(err: windows::core::Error) -> BleError {
    let code = err.code().0 as u32;
    match code {
        0x8007_0005 => BleError::PermissionDenied(err.message()), // E_ACCESSDENIED
        0x8007_0490 | 0x8007_0002 => BleError::NotFound,          // ERROR_NOT_FOUND
        0x8007_05B4 => BleError::Timeout,                         // ERROR_TIMEOUT
        0x8007_048F => BleError::Detached,                        // ERROR_DEVICE_NOT_CONNECTED
        _ => BleError::Io(format!("WinRT 0x{code:08X}: {}", err.message())),
    }
}

fn parse_guid(uuid: &str) -> Result<GUID, BleError> {
    let clean: String = uuid
        .trim()
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect();
    if clean.len() != 32 {
        return Err(BleError::Io(format!("无效 UUID: {uuid}")));
    }
    let d1 =
        u32::from_str_radix(&clean[0..8], 16).map_err(|_| BleError::Io("UUID 解析失败".into()))?;
    let d2 =
        u16::from_str_radix(&clean[8..12], 16).map_err(|_| BleError::Io("UUID 解析失败".into()))?;
    let d3 = u16::from_str_radix(&clean[12..16], 16)
        .map_err(|_| BleError::Io("UUID 解析失败".into()))?;
    let mut d4 = [0u8; 8];
    for (i, slot) in d4.iter_mut().enumerate() {
        let start = 16 + i * 2;
        *slot = u8::from_str_radix(&clean[start..start + 2], 16)
            .map_err(|_| BleError::Io("UUID 解析失败".into()))?;
    }
    Ok(GUID::from_values(d1, d2, d3, d4))
}

fn format_guid(g: GUID) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        g.data1,
        g.data2,
        g.data3,
        g.data4[0],
        g.data4[1],
        g.data4[2],
        g.data4[3],
        g.data4[4],
        g.data4[5],
        g.data4[6],
        g.data4[7],
    )
}

fn adapter_is_ble_central_powered(adapter: &BluetoothAdapter) -> bool {
    use crate::bt::{WindowsRadioPowerState, is_windows_ble_powered};
    use windows::Devices::Radios::RadioState;

    let le_supported = adapter.IsLowEnergySupported().ok();
    let central_supported = adapter.IsCentralRoleSupported().ok();
    let radio_state = adapter
        .GetRadioAsync()
        .ok()
        .and_then(|r_op| r_op.join().ok())
        .and_then(|radio| radio.State().ok())
        .map(|st| match st {
            RadioState::On => WindowsRadioPowerState::On,
            RadioState::Off => WindowsRadioPowerState::Off,
            RadioState::Disabled => WindowsRadioPowerState::Disabled,
            _ => WindowsRadioPowerState::Unknown,
        });
    is_windows_ble_powered(radio_state, le_supported, central_supported)
}

fn has_enabled_adapter_blocking() -> Result<bool, BleError> {
    if let Ok(selector) = BluetoothAdapter::GetDeviceSelector()
        && let Ok(op) = DeviceInformation::FindAllAsyncAqsFilter(&selector)
        && let Ok(infos) = op.join()
    {
        for info in infos {
            if let Ok(id) = info.Id()
                && let Ok(a_op) = BluetoothAdapter::FromIdAsync(&id)
                && let Ok(adapter) = a_op.join()
                && adapter_is_ble_central_powered(&adapter)
            {
                return Ok(true);
            }
        }
    }
    if let Ok(op) = BluetoothAdapter::GetDefaultAsync()
        && let Ok(adapter) = op.join()
        && adapter_is_ble_central_powered(&adapter)
    {
        return Ok(true);
    }
    Ok(false)
}

fn enumerate_paired_blocking() -> Result<Vec<BleDeviceSummary>, BleError> {
    let selector =
        BluetoothLEDevice::GetDeviceSelectorFromPairingState(true).map_err(map_win_err)?;
    let list = DeviceInformation::FindAllAsyncAqsFilter(&selector)
        .map_err(map_win_err)?
        .join()
        .map_err(map_win_err)?;

    let mut out = Vec::new();
    let count = list.Size().unwrap_or(0);
    for idx in 0..count {
        let Ok(info) = list.GetAt(idx) else {
            continue;
        };
        let id = info.Id().ok().map(|s| s.to_string()).unwrap_or_default();
        let name = info
            .Name()
            .ok()
            .map(|s| s.to_string())
            .filter(|s| !s.trim().is_empty());

        let mut address: Option<String> = None;
        let mut connected = false;

        if !id.is_empty()
            && let Ok(op) = BluetoothLEDevice::FromIdAsync(&HSTRING::from(&id))
            && let Ok(dev) = op.join()
        {
            if let Ok(addr_u64) = dev.BluetoothAddress()
                && addr_u64 != 0
            {
                address = Some(format_bt_address_u64(addr_u64));
            }
            if let Ok(status) = dev.ConnectionStatus() {
                connected = status == BluetoothConnectionStatus::Connected;
            }
            let _ = dev.Close();
        }

        let Some(device_key) = build_ble_device_key(address.as_deref(), Some(&id)) else {
            continue;
        };
        out.push(BleDeviceSummary {
            device_key,
            address,
            name,
            paired: true,
            connected,
            service_uuids: Vec::new(),
            rssi: None,
        });
    }
    Ok(out)
}

fn scan_once_blocking(
    wanted_uuids: &[String],
    duration: Duration,
) -> Result<Vec<BleDeviceSummary>, BleError> {
    let watcher = BluetoothLEAdvertisementWatcher::new().map_err(map_win_err)?;
    let _ = watcher.SetScanningMode(BluetoothLEScanningMode::Active);

    let seen: Arc<Mutex<HashMap<u64, BleDeviceSummary>>> = Arc::new(Mutex::new(HashMap::new()));
    let seen_cb = Arc::clone(&seen);
    let handler = TypedEventHandler::<
        BluetoothLEAdvertisementWatcher,
        BluetoothLEAdvertisementReceivedEventArgs,
    >::new(move |_watcher, args| {
        if let Some(args) = args.as_ref() {
            let addr = args.BluetoothAddress().unwrap_or(0);
            if addr == 0 {
                return Ok(());
            }
            let rssi = args.RawSignalStrengthInDBm().ok();
            let mut local_name = None;
            let mut uuids = Vec::new();
            if let Ok(adv) = args.Advertisement() {
                if let Ok(n) = adv.LocalName() {
                    let s = n.to_string();
                    if !s.trim().is_empty() {
                        local_name = Some(s);
                    }
                }
                if let Ok(list) = adv.ServiceUuids() {
                    let len = list.Size().unwrap_or(0);
                    for i in 0..len {
                        if let Ok(g) = list.GetAt(i) {
                            uuids.push(format_guid(g));
                        }
                    }
                }
            }
            let addr_str = format_bt_address_u64(addr);
            if let Some(key) = build_ble_device_key(Some(&addr_str), None)
                && let Ok(mut map) = seen_cb.lock()
            {
                let entry = map.entry(addr).or_insert_with(|| BleDeviceSummary {
                    device_key: key,
                    address: Some(addr_str),
                    name: None,
                    paired: false,
                    connected: false,
                    service_uuids: Vec::new(),
                    rssi: None,
                });
                if local_name.is_some() {
                    entry.name = local_name;
                }
                if rssi.is_some() {
                    entry.rssi = rssi;
                }
                for u in uuids {
                    if !entry.service_uuids.iter().any(|e| uuid_eq(e, &u)) {
                        entry.service_uuids.push(u);
                    }
                }
            }
        }
        Ok(())
    });

    let token = watcher.Received(&handler).map_err(map_win_err)?;
    watcher.Start().map_err(map_win_err)?;
    std::thread::sleep(duration);
    let _ = watcher.Stop();
    let _ = watcher.RemoveReceived(token);

    let map = seen.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut results: Vec<BleDeviceSummary> = map
        .values()
        .filter(|dev| {
            wanted_uuids.is_empty()
                || dev
                    .service_uuids
                    .iter()
                    .any(|u| wanted_uuids.iter().any(|w| uuid_eq(u, w)))
                || dev.name.is_some()
        })
        .cloned()
        .collect();
    results.sort_by(|a, b| a.device_key.cmp(&b.device_key));
    Ok(results)
}

struct SubscribedChar {
    characteristic: GattCharacteristic,
    token: i64,
}

struct WindowsBleConnection {
    device: BluetoothLEDevice,
    session: Option<GattSession>,
    mtu: u16,
    services: HashMap<String, GattDeviceService>,
    characteristics: HashMap<String, GattCharacteristic>,
    subscriptions: HashMap<String, SubscribedChar>,
    notify_tx: mpsc::Sender<BleGattNotification>,
    notify_rx: mpsc::Receiver<BleGattNotification>,
}

// SAFETY: WinRT agile objects (`BluetoothLEDevice`, `GattSession`, `GattDeviceService`,
// `GattCharacteristic`) are marked `MarshalingType.Agile` / `ThreadingModel.Both` in the
// Windows SDK contracts and all operations are serialized through `&mut self`.
unsafe impl Send for WindowsBleConnection {}

fn connect_gatt_blocking(device_key: &str) -> Result<WindowsBleConnection, BleError> {
    let addr = parse_bt_address_u64(device_key).ok_or(BleError::NotFound)?;
    let device = BluetoothLEDevice::FromBluetoothAddressAsync(addr)
        .map_err(map_win_err)?
        .join()
        .map_err(map_win_err)?;

    let mut mtu = DEFAULT_BLE_MTU;
    let session = device
        .BluetoothDeviceId()
        .ok()
        .and_then(|dev_id| GattSession::FromDeviceIdAsync(&dev_id).ok())
        .and_then(|op| op.join().ok());
    if let Some(ref sess) = session
        && let Ok(pdu) = sess.MaxPduSize()
        && pdu >= DEFAULT_BLE_MTU
    {
        mtu = pdu;
    }

    let (notify_tx, notify_rx) = mpsc::channel(NOTIFY_CHANNEL_CAPACITY);
    Ok(WindowsBleConnection {
        device,
        session,
        mtu,
        services: HashMap::new(),
        characteristics: HashMap::new(),
        subscriptions: HashMap::new(),
        notify_tx,
        notify_rx,
    })
}

fn check_comm_status(
    status: GattCommunicationStatus,
    protocol_err: Option<u8>,
) -> Result<(), BleError> {
    if status == GattCommunicationStatus::Success {
        return Ok(());
    }
    if status == GattCommunicationStatus::AccessDenied {
        return Err(BleError::PairingRequired);
    }
    if status == GattCommunicationStatus::Unreachable {
        return Err(BleError::Detached);
    }
    if let Some(code) = protocol_err {
        return Err(BleError::GattStatus(code));
    }
    Err(BleError::Io(format!("GATT 通信状态错误 ({})", status.0)))
}

fn read_buffer_bytes(buf: &windows::Storage::Streams::IBuffer) -> Result<Vec<u8>, BleError> {
    let len = buf.Length().map_err(map_win_err)? as usize;
    if len == 0 {
        return Ok(Vec::new());
    }
    let reader = DataReader::FromBuffer(buf).map_err(map_win_err)?;
    let mut out = vec![0u8; len];
    reader.ReadBytes(&mut out).map_err(map_win_err)?;
    Ok(out)
}

impl BleGattConnection for WindowsBleConnection {
    fn mtu(&self) -> u16 {
        self.mtu
    }

    fn request_mtu(&mut self, _desired: u16, _timeout: Duration) -> BleFuture<'_, u16> {
        // Windows automatically negotiates ATT MTU and exposes the negotiated value on GattSession.
        if let Some(ref sess) = self.session
            && let Ok(pdu) = sess.MaxPduSize()
            && pdu >= DEFAULT_BLE_MTU
        {
            self.mtu = pdu;
        }
        let current = self.mtu;
        Box::pin(async move { Ok(current) })
    }

    fn discover_characteristics(
        &mut self,
        service_uuid: &str,
        timeout: Duration,
    ) -> BleFuture<'_, Vec<BleCharacteristicInfo>> {
        let svc_norm = normalize_uuid(service_uuid);
        let device = self.device.clone();
        Box::pin(async move {
            let guid = parse_guid(&svc_norm)?;
            let fut = tokio::task::spawn_blocking(move || {
                let svc_res = device
                    .GetGattServicesForUuidWithCacheModeAsync(guid, BluetoothCacheMode::Uncached)
                    .map_err(map_win_err)?
                    .join()
                    .map_err(map_win_err)?;
                let status = svc_res.Status().map_err(map_win_err)?;
                let proto_err = svc_res.ProtocolError().ok().and_then(|r| r.Value().ok());
                check_comm_status(status, proto_err)?;
                let svcs = svc_res.Services().map_err(map_win_err)?;
                if svcs.Size().unwrap_or(0) == 0 {
                    return Err(BleError::NotFound);
                }
                let svc = svcs.GetAt(0).map_err(map_win_err)?;
                let ch_res = svc
                    .GetCharacteristicsWithCacheModeAsync(BluetoothCacheMode::Uncached)
                    .map_err(map_win_err)?
                    .join()
                    .map_err(map_win_err)?;
                let ch_status = ch_res.Status().map_err(map_win_err)?;
                let ch_proto = ch_res.ProtocolError().ok().and_then(|r| r.Value().ok());
                check_comm_status(ch_status, ch_proto)?;
                let ch_list = ch_res.Characteristics().map_err(map_win_err)?;
                let count = ch_list.Size().unwrap_or(0);
                let mut pairs = Vec::with_capacity(count as usize);
                for idx in 0..count {
                    let ch = ch_list.GetAt(idx).map_err(map_win_err)?;
                    let uuid = format_guid(ch.Uuid().map_err(map_win_err)?);
                    let bits = ch
                        .CharacteristicProperties()
                        .unwrap_or(GattCharacteristicProperties::None)
                        .0;
                    let props = BleCharProps {
                        read: bits & GattCharacteristicProperties::Read.0 != 0,
                        write: bits & GattCharacteristicProperties::Write.0 != 0,
                        write_without_response: bits
                            & GattCharacteristicProperties::WriteWithoutResponse.0
                            != 0,
                        notify: bits & GattCharacteristicProperties::Notify.0 != 0,
                        indicate: bits & GattCharacteristicProperties::Indicate.0 != 0,
                    };
                    pairs.push((
                        BleCharacteristicInfo {
                            uuid: uuid.clone(),
                            properties: props,
                        },
                        ch,
                    ));
                }
                Ok::<_, BleError>((svc, pairs))
            });
            let (svc, pairs) = tokio::time::timeout(timeout, fut)
                .await
                .map_err(|_| BleError::Timeout)?
                .map_err(|e| BleError::Io(format!("发现特征任务异常: {e}")))??;
            self.services.insert(svc_norm, svc);
            let mut infos = Vec::with_capacity(pairs.len());
            for (info, ch) in pairs {
                self.characteristics.insert(info.uuid.clone(), ch);
                infos.push(info);
            }
            if let Some(ref sess) = self.session
                && let Ok(pdu) = sess.MaxPduSize()
                && pdu >= DEFAULT_BLE_MTU
            {
                self.mtu = pdu;
            }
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
            let ch = self
                .characteristics
                .get(&ch_norm)
                .cloned()
                .ok_or(BleError::NotFound)?;
            let tx = self.notify_tx.clone();
            let uuid_for_cb = ch_norm.clone();
            let ch_clone = ch.clone();
            let fut = tokio::task::spawn_blocking(move || {
                let handler =
                    TypedEventHandler::<GattCharacteristic, GattValueChangedEventArgs>::new(
                        move |_sender, args| {
                            if let Some(args) = args.as_ref()
                                && let Ok(buf) = args.CharacteristicValue()
                                && let Ok(data) = read_buffer_bytes(&buf)
                            {
                                let _ = tx.try_send(BleGattNotification {
                                    characteristic_uuid: uuid_for_cb.clone(),
                                    data,
                                });
                            }
                            Ok(())
                        },
                    );
                let token = ch_clone.ValueChanged(&handler).map_err(map_win_err)?;
                let write_res = ch_clone
                    .WriteClientCharacteristicConfigurationDescriptorWithResultAsync(
                        GattClientCharacteristicConfigurationDescriptorValue::Notify,
                    )
                    .map_err(map_win_err)?
                    .join()
                    .map_err(map_win_err)?;
                let status = write_res.Status().map_err(map_win_err)?;
                let proto = write_res.ProtocolError().ok().and_then(|r| r.Value().ok());
                if let Err(err) = check_comm_status(status, proto) {
                    let _ = ch_clone.RemoveValueChanged(token);
                    return Err(err);
                }
                Ok::<_, BleError>(token)
            });
            let token = tokio::time::timeout(timeout, fut)
                .await
                .map_err(|_| BleError::Timeout)?
                .map_err(|e| BleError::Io(format!("订阅通知任务异常: {e}")))??;
            self.subscriptions.insert(
                ch_norm,
                SubscribedChar {
                    characteristic: ch,
                    token,
                },
            );
            Ok(())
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
            let Some(sub) = self.subscriptions.remove(&ch_norm) else {
                return Ok(());
            };
            let fut = tokio::task::spawn_blocking(move || {
                let _ = sub.characteristic.RemoveValueChanged(sub.token);
                let _ = sub
                    .characteristic
                    .WriteClientCharacteristicConfigurationDescriptorWithResultAsync(
                        GattClientCharacteristicConfigurationDescriptorValue::None,
                    )
                    .and_then(|op| op.join());
            });
            let _ = tokio::time::timeout(timeout, fut).await;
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
            let ch = self
                .characteristics
                .get(&ch_norm)
                .cloned()
                .ok_or(BleError::NotFound)?;
            let fut = tokio::task::spawn_blocking(move || {
                let res = ch
                    .ReadValueWithCacheModeAsync(BluetoothCacheMode::Uncached)
                    .map_err(map_win_err)?
                    .join()
                    .map_err(map_win_err)?;
                let status = res.Status().map_err(map_win_err)?;
                let proto = res.ProtocolError().ok().and_then(|r| r.Value().ok());
                check_comm_status(status, proto)?;
                let buf = res.Value().map_err(map_win_err)?;
                read_buffer_bytes(&buf)
            });
            tokio::time::timeout(timeout, fut)
                .await
                .map_err(|_| BleError::Timeout)?
                .map_err(|e| BleError::Io(format!("读取特征任务异常: {e}")))?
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
            let ch = self
                .characteristics
                .get(&ch_norm)
                .cloned()
                .ok_or(BleError::NotFound)?;
            let fut = tokio::task::spawn_blocking(move || {
                let writer = DataWriter::new().map_err(map_win_err)?;
                writer.WriteBytes(&payload).map_err(map_win_err)?;
                let buf = writer.DetachBuffer().map_err(map_win_err)?;
                let option = if with_response {
                    GattWriteOption::WriteWithResponse
                } else {
                    GattWriteOption::WriteWithoutResponse
                };
                let res = ch
                    .WriteValueWithResultAndOptionAsync(&buf, option)
                    .map_err(map_win_err)?
                    .join()
                    .map_err(map_win_err)?;
                let status = res.Status().map_err(map_win_err)?;
                let proto = res.ProtocolError().ok().and_then(|r| r.Value().ok());
                check_comm_status(status, proto)
            });
            tokio::time::timeout(timeout, fut)
                .await
                .map_err(|_| BleError::Timeout)?
                .map_err(|e| BleError::Io(format!("写入特征任务异常: {e}")))?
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
            for (_k, sub) in self.subscriptions.drain() {
                let _ = sub.characteristic.RemoveValueChanged(sub.token);
            }
            self.characteristics.clear();
            for (_k, svc) in self.services.drain() {
                let _ = svc.Close();
            }
            if let Some(sess) = self.session.take() {
                let _ = sess.Close();
            }
            let _ = self.device.Close();
            Ok(())
        })
    }
}
