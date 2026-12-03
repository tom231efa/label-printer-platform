//! Windows Bluetooth Classic (SPP / RFCOMM) backend using Win32 Bluetooth APIs
//! (`bluetoothapis.dll`) for paired device discovery and Winsock2 `AF_BTH` (`ws2_32.dll`) for
//! non-blocking timeout-bounded RFCOMM connections.

use crate::{
    bt::{
        BtAdapterInfo, BtClassicBackend, BtClassicDeviceSummary, BtConnectOptions, BtFuture,
        BtResult, WindowsBtAdapterEvidence, WindowsRadioPowerState, bt_bytes_from_windows_u64,
        bt_bytes_to_windows_u64, format_bt_address, format_bt_device_key, parse_bt_address,
        resolve_windows_radio_classic_powered,
    },
    channel::{ByteChannel, ChannelError, ChannelFuture, ChannelResult},
};
use std::{
    collections::HashMap,
    mem::size_of,
    ptr::null_mut,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use tokio::time::Instant;
use windows_sys::{
    Win32::{
        Devices::Bluetooth::{
            AF_BTH, BLUETOOTH_DEVICE_INFO, BLUETOOTH_DEVICE_SEARCH_PARAMS,
            BLUETOOTH_FIND_RADIO_PARAMS, BLUETOOTH_RADIO_INFO, BTHPROTO_RFCOMM,
            BluetoothEnumerateInstalledServices, BluetoothFindDeviceClose,
            BluetoothFindFirstDevice, BluetoothFindFirstRadio, BluetoothFindNextDevice,
            BluetoothFindNextRadio, BluetoothFindRadioClose, BluetoothGetRadioInfo,
            HBLUETOOTH_DEVICE_FIND, HBLUETOOTH_RADIO_FIND, SO_BTH_AUTHENTICATE, SOCKADDR_BTH,
            SOL_RFCOMM,
        },
        Foundation::{
            CloseHandle, ERROR_ACCESS_DENIED, ERROR_DEVICE_NOT_CONNECTED, ERROR_FILE_NOT_FOUND,
            ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, GetLastError, HANDLE,
        },
        Networking::WinSock::{
            FD_SET, FIONBIO, INVALID_SOCKET, SO_ERROR, SOCK_STREAM, SOCKADDR, SOCKET, SOCKET_ERROR,
            SOL_SOCKET, TIMEVAL, WSADATA, WSAEACCES, WSAEADDRINUSE, WSAECONNABORTED,
            WSAECONNREFUSED, WSAECONNRESET, WSAEHOSTDOWN, WSAEHOSTUNREACH, WSAEINPROGRESS,
            WSAENETDOWN, WSAENETUNREACH, WSAESHUTDOWN, WSAETIMEDOUT, WSAEWOULDBLOCK,
            WSAGetLastError, WSAStartup, closesocket, connect, getsockopt, ioctlsocket, recv,
            select, send, setsockopt, socket,
        },
    },
    core::GUID,
};

/// Standard Bluetooth Classic Serial Port Profile GUID (`{00001101-0000-1000-8000-00805F9B34FB}`).
const SPP_GUID: GUID = GUID::from_u128(0x0000_1101_0000_1000_8000_0080_5F9B_34FB);

static WINSOCK_INIT: OnceLock<Result<(), i32>> = OnceLock::new();

fn ensure_winsock() -> BtResult<()> {
    match *WINSOCK_INIT.get_or_init(|| {
        let mut data: WSADATA = unsafe { core::mem::zeroed() };
        let rc = unsafe { WSAStartup(0x0202, &raw mut data) };
        if rc == 0 { Ok(()) } else { Err(rc) }
    }) {
        Ok(()) => Ok(()),
        Err(code) => Err(map_wsa_error(code)),
    }
}

struct RadioFindHandle(HBLUETOOTH_RADIO_FIND);

impl Drop for RadioFindHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                BluetoothFindRadioClose(self.0);
            }
        }
    }
}

struct OwnedRadioHandle(HANDLE);

impl Drop for OwnedRadioHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

struct DeviceFindHandle(HBLUETOOTH_DEVICE_FIND);

impl Drop for DeviceFindHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                BluetoothFindDeviceClose(self.0);
            }
        }
    }
}

struct OwnedWinSocket(SOCKET);

impl Drop for OwnedWinSocket {
    fn drop(&mut self) {
        if self.0 != INVALID_SOCKET {
            unsafe {
                closesocket(self.0);
            }
            self.0 = INVALID_SOCKET;
        }
    }
}

/// Windows native Bluetooth Classic backend.
#[derive(Debug, Default)]
pub struct WindowsBtClassicBackend;

impl WindowsBtClassicBackend {
    pub fn new() -> Self {
        Self
    }
}

impl BtClassicBackend for WindowsBtClassicBackend {
    fn enumerate_adapters<'a>(&'a self) -> BtFuture<'a, BtResult<Vec<BtAdapterInfo>>> {
        Box::pin(async move {
            tokio::task::spawn_blocking(enumerate_windows_adapters)
                .await
                .map_err(|_| ChannelError::Io("蓝牙适配器枚举线程异常中止".into()))?
        })
    }

    fn enumerate_paired<'a>(&'a self) -> BtFuture<'a, BtResult<Vec<BtClassicDeviceSummary>>> {
        Box::pin(async move {
            tokio::task::spawn_blocking(enumerate_windows_paired)
                .await
                .map_err(|_| ChannelError::Io("蓝牙枚举线程异常中止".into()))?
        })
    }

    fn connect<'a>(
        &'a self,
        device_key: &'a str,
        opts: BtConnectOptions,
    ) -> BtFuture<'a, BtResult<Box<dyn ByteChannel>>> {
        let key = device_key.to_owned();
        Box::pin(async move {
            let mac = parse_bt_address(&key).ok_or(ChannelError::NotFound)?;
            let sock = tokio::task::spawn_blocking(move || connect_rfcomm_blocking(mac, opts))
                .await
                .map_err(|_| ChannelError::Io("蓝牙连接线程异常中止".into()))??;
            Ok(Box::new(WindowsRfcommChannel {
                socket: Arc::new(Mutex::new(Some(sock))),
            }) as Box<dyn ByteChannel>)
        })
    }
}

/// Extracts radio power state and Classic BT capability for a single WinRT `BluetoothAdapter`.
fn inspect_winrt_adapter_evidence(
    adapter: &windows::Devices::Bluetooth::BluetoothAdapter,
) -> Option<(u64, WindowsBtAdapterEvidence)> {
    use windows::Devices::Radios::RadioState;

    let addr = adapter.BluetoothAddress().ok().filter(|&a| a != 0)?;
    let classic_supported = adapter.IsClassicSupported().ok();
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
    Some((
        addr,
        WindowsBtAdapterEvidence {
            radio_state,
            classic_supported,
        },
    ))
}

/// Queries per-adapter Windows Bluetooth radio switch state & Classic capability via WinRT,
/// keyed strictly by each adapter's own non-zero `BluetoothAddress`.
///
/// Fails closed (omits any adapter whose address, capability, or radio state cannot be verified)
/// so an unreadable or address-less default adapter is never smeared onto unrelated radios.
fn query_windows_adapter_power_map() -> HashMap<u64, WindowsBtAdapterEvidence> {
    use windows::Devices::{Bluetooth::BluetoothAdapter, Enumeration::DeviceInformation};

    let mut by_addr: HashMap<u64, WindowsBtAdapterEvidence> = HashMap::new();
    if let Ok(selector) = BluetoothAdapter::GetDeviceSelector()
        && let Ok(op) = DeviceInformation::FindAllAsyncAqsFilter(&selector)
        && let Ok(infos) = op.join()
    {
        for info in infos {
            if let Ok(id) = info.Id()
                && let Ok(a_op) = BluetoothAdapter::FromIdAsync(&id)
                && let Ok(adapter) = a_op.join()
                && let Some((addr, ev)) = inspect_winrt_adapter_evidence(&adapter)
            {
                by_addr.insert(addr, ev);
            }
        }
    }
    if let Ok(op) = BluetoothAdapter::GetDefaultAsync()
        && let Ok(adapter) = op.join()
        && let Some((addr, ev)) = inspect_winrt_adapter_evidence(&adapter)
    {
        by_addr.entry(addr).or_insert(ev);
    }
    by_addr
}

fn open_windows_radios() -> BtResult<Vec<(OwnedRadioHandle, BtAdapterInfo)>> {
    let params = BLUETOOTH_FIND_RADIO_PARAMS {
        dwSize: size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32,
    };
    let mut radio: HANDLE = null_mut();
    let find = unsafe { BluetoothFindFirstRadio(&raw const params, &raw mut radio) };
    if find.is_null() {
        let err = unsafe { GetLastError() };
        return match err {
            ERROR_NO_MORE_ITEMS | ERROR_FILE_NOT_FOUND | ERROR_DEVICE_NOT_CONNECTED => {
                Ok(Vec::new())
            }
            ERROR_ACCESS_DENIED => Err(ChannelError::PermissionDenied),
            other => Err(ChannelError::Io(format!(
                "枚举蓝牙适配器失败（错误码 {other}）"
            ))),
        };
    }
    let _find_guard = RadioFindHandle(find);
    let adapter_evidence = query_windows_adapter_power_map();

    let mut radios = Vec::new();
    let mut idx = 0usize;
    loop {
        let handle = OwnedRadioHandle(radio);
        let mut info = BLUETOOTH_RADIO_INFO {
            dwSize: size_of::<BLUETOOTH_RADIO_INFO>() as u32,
            ..Default::default()
        };
        let rc = unsafe { BluetoothGetRadioInfo(handle.0, &raw mut info) };
        let (adapter_id, address, addr_u64) = if rc == ERROR_SUCCESS {
            let addr_u64 = unsafe { info.address.Anonymous.ullLong };
            let mac = bt_bytes_from_windows_u64(addr_u64);
            (
                format!("radio-{}", format_bt_device_key(mac)),
                Some(format_bt_address(mac)),
                Some(addr_u64),
            )
        } else {
            (format!("radio-{idx}"), None, None)
        };
        // Only mark `powered = true` when WinRT positively confirms `RadioState::On` AND
        // `IsClassicSupported() == true` for THIS exact adapter's non-zero Bluetooth address.
        let powered = rc == ERROR_SUCCESS
            && resolve_windows_radio_classic_powered(addr_u64, &adapter_evidence);
        radios.push((
            handle,
            BtAdapterInfo {
                adapter_id,
                address,
                powered,
            },
        ));
        idx += 1;
        radio = null_mut();
        if unsafe { BluetoothFindNextRadio(find, &raw mut radio) } == 0 {
            break;
        }
    }
    radios.sort_by(|a, b| a.1.adapter_id.cmp(&b.1.adapter_id));
    Ok(radios)
}

fn enumerate_windows_adapters() -> BtResult<Vec<BtAdapterInfo>> {
    Ok(open_windows_radios()?
        .into_iter()
        .map(|(_, info)| info)
        .collect())
}

fn enumerate_windows_paired() -> BtResult<Vec<BtClassicDeviceSummary>> {
    let radios = open_windows_radios().unwrap_or_default();
    let mut by_key: HashMap<String, BtClassicDeviceSummary> = HashMap::new();
    if radios.is_empty() {
        collect_windows_paired_for_radio(null_mut(), None, &mut by_key)?;
    } else {
        for (handle, adapter) in &radios {
            collect_windows_paired_for_radio(handle.0, Some(&adapter.adapter_id), &mut by_key)?;
        }
    }

    let mut list: Vec<BtClassicDeviceSummary> = by_key.into_values().collect();
    list.sort_by(|a, b| a.device_key.cmp(&b.device_key));
    Ok(list)
}

fn collect_windows_paired_for_radio(
    radio: HANDLE,
    adapter_id: Option<&str>,
    by_key: &mut HashMap<String, BtClassicDeviceSummary>,
) -> BtResult<()> {
    let params = BLUETOOTH_DEVICE_SEARCH_PARAMS {
        dwSize: size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
        fReturnAuthenticated: 1,
        fReturnRemembered: 1,
        fReturnUnknown: 0,
        fReturnConnected: 1,
        fIssueInquiry: 0,
        cTimeoutMultiplier: 0,
        hRadio: radio,
    };
    let mut info = BLUETOOTH_DEVICE_INFO {
        dwSize: size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
        ..Default::default()
    };

    let find = unsafe { BluetoothFindFirstDevice(&raw const params, &raw mut info) };
    if find.is_null() {
        let err = unsafe { GetLastError() };
        return match err {
            ERROR_NO_MORE_ITEMS | ERROR_FILE_NOT_FOUND | ERROR_DEVICE_NOT_CONNECTED => Ok(()),
            ERROR_ACCESS_DENIED => Err(ChannelError::PermissionDenied),
            other => Err(ChannelError::Io(format!(
                "枚举蓝牙设备失败（错误码 {other}）"
            ))),
        };
    }
    let _guard = DeviceFindHandle(find);

    loop {
        if info.fAuthenticated != 0 {
            let addr_u64 = unsafe { info.Address.Anonymous.ullLong };
            let mac = bt_bytes_from_windows_u64(addr_u64);
            let device_key = format_bt_device_key(mac);
            let name = decode_wide_cstr(&info.szName);
            let services = enumerate_installed_services(radio, &info);
            let has_spp = services.iter().any(|g| guid_eq(g, &SPP_GUID));
            let uuids = services.into_iter().map(format_guid).collect();
            let summary = BtClassicDeviceSummary {
                device_key: device_key.clone(),
                address: format_bt_address(mac),
                adapter_id: adapter_id.map(str::to_owned),
                name,
                paired: true,
                connected: info.fConnected != 0,
                has_spp,
                uuids,
            };
            by_key.insert(device_key, summary);
        }

        info = BLUETOOTH_DEVICE_INFO {
            dwSize: size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
            ..Default::default()
        };
        let next = unsafe { BluetoothFindNextDevice(find, &raw mut info) };
        if next == 0 {
            break;
        }
    }
    Ok(())
}

fn enumerate_installed_services(radio: HANDLE, info: &BLUETOOTH_DEVICE_INFO) -> Vec<GUID> {
    let mut guids = vec![GUID::from_u128(0); 16];
    let mut count = guids.len() as u32;
    let rc = unsafe {
        BluetoothEnumerateInstalledServices(radio, info, &raw mut count, guids.as_mut_ptr())
    };
    if rc == ERROR_MORE_DATA && count > 0 {
        guids.resize(count as usize, GUID::from_u128(0));
        let rc2 = unsafe {
            BluetoothEnumerateInstalledServices(radio, info, &raw mut count, guids.as_mut_ptr())
        };
        if rc2 != ERROR_SUCCESS {
            return Vec::new();
        }
    } else if rc != ERROR_SUCCESS {
        return Vec::new();
    }
    guids.truncate(count as usize);
    guids
}

fn connect_rfcomm_blocking(mac: [u8; 6], opts: BtConnectOptions) -> BtResult<OwnedWinSocket> {
    ensure_winsock()?;

    let raw = unsafe { socket(i32::from(AF_BTH), SOCK_STREAM, BTHPROTO_RFCOMM as i32) };
    if raw == INVALID_SOCKET {
        return Err(map_wsa_error(unsafe { WSAGetLastError() }));
    }
    let sock = OwnedWinSocket(raw);

    // Match Brother/Epson security requirement: request authentication on standard models,
    // leave authentication off for insecure-RFCOMM models (e.g. PT-P300BT / PT-P710BT / PT-P715eBT).
    let auth_flag: u32 = u32::from(!opts.insecure_rfcomm);
    let _ = unsafe {
        setsockopt(
            sock.0,
            SOL_RFCOMM as i32,
            SO_BTH_AUTHENTICATE as i32,
            (&raw const auth_flag).cast(),
            size_of::<u32>() as i32,
        )
    };

    let mut nonblocking: u32 = 1;
    if unsafe { ioctlsocket(sock.0, FIONBIO, &raw mut nonblocking) } == SOCKET_ERROR {
        return Err(map_wsa_error(unsafe { WSAGetLastError() }));
    }

    let addr = SOCKADDR_BTH {
        addressFamily: AF_BTH,
        btAddr: bt_bytes_to_windows_u64(mac),
        serviceClassId: SPP_GUID,
        port: 0,
    };
    let rc = unsafe {
        connect(
            sock.0,
            (&raw const addr).cast::<SOCKADDR>(),
            size_of::<SOCKADDR_BTH>() as i32,
        )
    };
    if rc == 0 {
        return Ok(sock);
    }

    let wsa_err = unsafe { WSAGetLastError() };
    if wsa_err != WSAEWOULDBLOCK && wsa_err != WSAEINPROGRESS {
        return Err(map_wsa_connect_error(wsa_err));
    }

    let timeout = opts.connect_timeout.max(Duration::from_millis(200));
    let mut write_set = make_fd_set(sock.0);
    let mut except_set = make_fd_set(sock.0);
    let tv = duration_to_timeval(timeout);
    let ready = unsafe {
        select(
            0,
            null_mut(),
            &raw mut write_set,
            &raw mut except_set,
            &raw const tv,
        )
    };
    if ready == 0 {
        return Err(ChannelError::Timeout);
    }
    if ready == SOCKET_ERROR {
        return Err(map_wsa_connect_error(unsafe { WSAGetLastError() }));
    }

    let mut so_err: i32 = 0;
    let mut opt_len = size_of::<i32>() as i32;
    if unsafe {
        getsockopt(
            sock.0,
            SOL_SOCKET,
            SO_ERROR,
            (&raw mut so_err).cast(),
            &raw mut opt_len,
        )
    } == SOCKET_ERROR
    {
        return Err(map_wsa_connect_error(unsafe { WSAGetLastError() }));
    }
    if so_err != 0 {
        return Err(map_wsa_connect_error(so_err));
    }
    if except_set.fd_count > 0 && write_set.fd_count == 0 {
        return Err(ChannelError::Detached);
    }

    Ok(sock)
}

/// Active Windows Winsock2 `AF_BTH` RFCOMM channel with non-blocking timeout-bounded I/O.
struct WindowsRfcommChannel {
    socket: Arc<Mutex<Option<OwnedWinSocket>>>,
}

impl ByteChannel for WindowsRfcommChannel {
    fn read<'a>(
        &'a mut self,
        max_len: usize,
        timeout: Duration,
    ) -> ChannelFuture<'a, ChannelResult<Vec<u8>>> {
        let holder = self.socket.clone();
        let len = max_len.clamp(1, i32::MAX as usize);
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                let guard = holder.lock().expect("bt socket lock poisoned");
                let Some(sock) = guard.as_ref() else {
                    return Err(ChannelError::Detached);
                };
                let deadline = Instant::now() + timeout;
                let mut buf = vec![0u8; len];
                loop {
                    let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                        return Err(ChannelError::Timeout);
                    };
                    if remaining.is_zero() {
                        return Err(ChannelError::Timeout);
                    }
                    let mut read_set = make_fd_set(sock.0);
                    let tv = duration_to_timeval(remaining);
                    let ready = unsafe {
                        select(0, &raw mut read_set, null_mut(), null_mut(), &raw const tv)
                    };
                    if ready == 0 {
                        return Err(ChannelError::Timeout);
                    }
                    if ready == SOCKET_ERROR {
                        return Err(map_wsa_error(unsafe { WSAGetLastError() }));
                    }
                    let n = unsafe { recv(sock.0, buf.as_mut_ptr().cast(), buf.len() as i32, 0) };
                    if n > 0 {
                        buf.truncate(n as usize);
                        return Ok(buf);
                    }
                    if n == 0 {
                        return Err(ChannelError::Detached);
                    }
                    let err = unsafe { WSAGetLastError() };
                    if err == WSAEWOULDBLOCK {
                        continue;
                    }
                    return Err(map_wsa_error(err));
                }
            })
            .await
            .map_err(|_| ChannelError::Io("蓝牙读取线程异常中止".into()))?
        })
    }

    fn write<'a>(
        &'a mut self,
        data: &'a [u8],
        timeout: Duration,
    ) -> ChannelFuture<'a, ChannelResult<usize>> {
        let holder = self.socket.clone();
        let payload = data.to_vec();
        Box::pin(async move {
            if payload.is_empty() {
                return Ok(0);
            }
            tokio::task::spawn_blocking(move || {
                let guard = holder.lock().expect("bt socket lock poisoned");
                let Some(sock) = guard.as_ref() else {
                    return Err(ChannelError::Detached);
                };
                let deadline = Instant::now() + timeout;
                loop {
                    let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                        return Err(ChannelError::Timeout);
                    };
                    if remaining.is_zero() {
                        return Err(ChannelError::Timeout);
                    }
                    let mut write_set = make_fd_set(sock.0);
                    let tv = duration_to_timeval(remaining);
                    let ready = unsafe {
                        select(0, null_mut(), &raw mut write_set, null_mut(), &raw const tv)
                    };
                    if ready == 0 {
                        return Err(ChannelError::Timeout);
                    }
                    if ready == SOCKET_ERROR {
                        return Err(map_wsa_error(unsafe { WSAGetLastError() }));
                    }
                    let n = unsafe {
                        send(
                            sock.0,
                            payload.as_ptr().cast(),
                            payload.len().min(i32::MAX as usize) as i32,
                            0,
                        )
                    };
                    if n >= 0 {
                        return Ok(n as usize);
                    }
                    let err = unsafe { WSAGetLastError() };
                    if err == WSAEWOULDBLOCK {
                        continue;
                    }
                    return Err(map_wsa_error(err));
                }
            })
            .await
            .map_err(|_| ChannelError::Io("蓝牙写入线程异常中止".into()))?
        })
    }

    fn close<'a>(&'a mut self) -> ChannelFuture<'a, ChannelResult<()>> {
        let holder = self.socket.clone();
        Box::pin(async move {
            if let Ok(mut guard) = holder.lock() {
                let _ = guard.take();
            }
            Ok(())
        })
    }
}

fn make_fd_set(sock: SOCKET) -> FD_SET {
    let mut set = FD_SET {
        fd_count: 1,
        ..Default::default()
    };
    set.fd_array[0] = sock;
    set
}

fn duration_to_timeval(dur: Duration) -> TIMEVAL {
    TIMEVAL {
        tv_sec: dur.as_secs().min(i32::MAX as u64) as i32,
        tv_usec: dur.subsec_micros() as i32,
    }
}

fn decode_wide_cstr(buf: &[u16]) -> Option<String> {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let text = String::from_utf16_lossy(&buf[..end]).trim().to_owned();
    if text.is_empty() { None } else { Some(text) }
}

fn guid_eq(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

fn format_guid(g: GUID) -> String {
    format!(
        "{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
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

fn map_wsa_connect_error(code: i32) -> ChannelError {
    match code {
        WSAECONNREFUSED | WSAECONNRESET | WSAECONNABORTED => ChannelError::ConnectRefused,
        _ => map_wsa_error(code),
    }
}

fn map_wsa_error(code: i32) -> ChannelError {
    match code {
        WSAEHOSTDOWN | WSAEHOSTUNREACH | WSAENETUNREACH | WSAENETDOWN | WSAECONNREFUSED
        | WSAECONNRESET | WSAECONNABORTED | WSAESHUTDOWN => ChannelError::Detached,
        WSAETIMEDOUT => ChannelError::Timeout,
        WSAEACCES => ChannelError::PermissionDenied,
        WSAEADDRINUSE => ChannelError::Busy,
        other => ChannelError::Io(format!("Windows 蓝牙通信失败（错误码 {other}）")),
    }
}
