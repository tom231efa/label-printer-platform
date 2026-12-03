//! Linux Bluetooth Classic (SPP / RFCOMM) backend using pure-Rust `zbus` (BlueZ D-Bus
//! `ObjectManager.GetManagedObjects`) for paired device discovery and direct kernel `AF_BLUETOOTH`
//! L2CAP SDP + RFCOMM sockets (`libc`) with `tokio::io::unix::AsyncFd` for async non-blocking I/O.
//!
//! Avoids C library dependencies (`libdbus-1`) so `x86_64-unknown-linux-musl` and
//! `aarch64-unknown-linux-musl` static cross-compilation stays intact.

use crate::{
    bt::{
        BtAdapterInfo, BtClassicBackend, BtClassicDeviceSummary, BtConnectOptions, BtFuture,
        BtResult, bt_bytes_to_linux_bdaddr, format_bt_address, format_bt_device_key, is_spp_uuid,
        parse_bt_address, sdp,
    },
    channel::{ByteChannel, ChannelError, ChannelFuture, ChannelResult},
};
use std::{
    collections::HashMap,
    io,
    mem::size_of,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    time::Duration,
};
use tokio::{io::unix::AsyncFd, time::Instant};
use zbus::{Connection, OwnedObjectPath, fdo::ManagedObjects};

const DBUS_ENUMERATE_TIMEOUT: Duration = Duration::from_secs(5);
const BTPROTO_L2CAP: libc::c_int = 0;
const BTPROTO_RFCOMM: libc::c_int = 3;
const L2CAP_PSM_SDP: u16 = 0x0001;
const BDADDR_BREDR: u8 = 0x00;
const BT_SECURITY: libc::c_int = 4;
const BT_SECURITY_LOW: u8 = 1;
const BT_SECURITY_MEDIUM: u8 = 2;
const MAX_SDP_FRAGMENTS: usize = 8;
const SDP_RX_BUF_LEN: usize = 4096;

#[repr(C)]
struct SockAddrL2 {
    l2_family: libc::sa_family_t,
    l2_psm: u16,
    l2_bdaddr: [u8; 6],
    l2_cid: u16,
    l2_bdaddr_type: u8,
}

#[repr(C)]
struct SockAddrRc {
    rc_family: libc::sa_family_t,
    rc_bdaddr: [u8; 6],
    rc_channel: u8,
}

#[repr(C)]
struct BtSecurity {
    level: u8,
    key_size: u8,
}

/// Linux native Bluetooth Classic backend.
#[derive(Debug, Default)]
pub struct LinuxBtClassicBackend;

impl LinuxBtClassicBackend {
    pub fn new() -> Self {
        Self
    }
}

impl BtClassicBackend for LinuxBtClassicBackend {
    fn enumerate_adapters<'a>(&'a self) -> BtFuture<'a, BtResult<Vec<BtAdapterInfo>>> {
        Box::pin(async move {
            tokio::time::timeout(DBUS_ENUMERATE_TIMEOUT, enumerate_bluez_adapters())
                .await
                .map_err(|_| ChannelError::Timeout)?
        })
    }

    fn enumerate_paired<'a>(&'a self) -> BtFuture<'a, BtResult<Vec<BtClassicDeviceSummary>>> {
        Box::pin(async move {
            tokio::time::timeout(DBUS_ENUMERATE_TIMEOUT, enumerate_bluez_paired())
                .await
                .map_err(|_| ChannelError::Timeout)?
        })
    }

    fn connect<'a>(
        &'a self,
        device_key: &'a str,
        opts: BtConnectOptions,
    ) -> BtFuture<'a, BtResult<Box<dyn ByteChannel>>> {
        Box::pin(async move {
            let mac = parse_bt_address(device_key).ok_or(ChannelError::NotFound)?;
            let deadline = Instant::now() + opts.connect_timeout.max(Duration::from_millis(200));
            let channel = resolve_spp_rfcomm_channel(mac, deadline).await?;
            let stream = open_rfcomm_socket(mac, channel, opts.insecure_rfcomm, deadline).await?;
            Ok(Box::new(stream) as Box<dyn ByteChannel>)
        })
    }
}

async fn fetch_bluez_managed_objects() -> BtResult<Option<ManagedObjects>> {
    let conn = match Connection::system().await {
        Ok(conn) => conn,
        Err(err) => {
            if is_missing_dbus_or_bluez(&err) {
                return Ok(None);
            }
            return Err(map_zbus_error(err));
        }
    };

    let reply = match conn
        .call_method(
            Some("org.bluez"),
            "/",
            Some("org.freedesktop.DBus.ObjectManager"),
            "GetManagedObjects",
            &(),
        )
        .await
    {
        Ok(msg) => msg,
        Err(err) => {
            if is_missing_dbus_or_bluez(&err) {
                return Ok(None);
            }
            return Err(map_zbus_error(err));
        }
    };

    let objects: ManagedObjects = reply
        .body()
        .deserialize()
        .map_err(|err| ChannelError::Io(format!("解析蓝牙设备列表失败：{err}")))?;
    Ok(Some(objects))
}

fn adapter_id_from_object_path(path: &str) -> Option<String> {
    let seg = path.trim_end_matches('/').rsplit('/').next()?;
    (!seg.is_empty()).then(|| seg.to_owned())
}

async fn enumerate_bluez_adapters() -> BtResult<Vec<BtAdapterInfo>> {
    let Some(objects) = fetch_bluez_managed_objects().await? else {
        return Ok(Vec::new());
    };
    Ok(parse_bluez_adapters(objects))
}

fn parse_bluez_adapters(objects: ManagedObjects) -> Vec<BtAdapterInfo> {
    let mut adapters = Vec::new();
    for (path, mut ifaces) in objects {
        let Some(mut props) = ifaces.remove("org.bluez.Adapter1") else {
            continue;
        };
        let Some(adapter_id) = adapter_id_from_object_path(path.as_str()) else {
            continue;
        };
        let address = props
            .remove("Address")
            .and_then(|v| String::try_from(v).ok())
            .and_then(|raw| parse_bt_address(&raw))
            .map(format_bt_address);
        // Fail closed: only treat the adapter as powered when BlueZ positively reports Powered=true.
        let powered = props
            .remove("Powered")
            .and_then(|v| bool::try_from(v).ok())
            .unwrap_or(false);
        adapters.push(BtAdapterInfo {
            adapter_id,
            address,
            powered,
        });
    }
    adapters.sort_by(|a, b| a.adapter_id.cmp(&b.adapter_id));
    adapters
}

async fn enumerate_bluez_paired() -> BtResult<Vec<BtClassicDeviceSummary>> {
    let Some(objects) = fetch_bluez_managed_objects().await? else {
        return Ok(Vec::new());
    };

    let mut by_key: HashMap<String, BtClassicDeviceSummary> = HashMap::new();
    for (_path, mut ifaces) in objects {
        let Some(mut props) = ifaces.remove("org.bluez.Device1") else {
            continue;
        };
        let paired = props
            .remove("Paired")
            .and_then(|v| bool::try_from(v).ok())
            .unwrap_or(false);
        if !paired {
            continue;
        }
        let Some(raw_addr) = props
            .remove("Address")
            .and_then(|v| String::try_from(v).ok())
        else {
            continue;
        };
        let Some(mac_bytes) = parse_bt_address(&raw_addr) else {
            continue;
        };
        let adapter_id = props
            .remove("Adapter")
            .and_then(|v| OwnedObjectPath::try_from(v).ok())
            .and_then(|p| adapter_id_from_object_path(p.as_str()));
        let name = props
            .remove("Name")
            .and_then(|v| String::try_from(v).ok())
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                props
                    .remove("Alias")
                    .and_then(|v| String::try_from(v).ok())
                    .filter(|s| !s.trim().is_empty())
            });
        let connected = props
            .remove("Connected")
            .and_then(|v| bool::try_from(v).ok())
            .unwrap_or(false);
        let uuids = props
            .remove("UUIDs")
            .and_then(|v| Vec::<String>::try_from(v).ok())
            .unwrap_or_default();
        let has_spp = uuids.iter().any(|u| is_spp_uuid(u));
        let device_key = format_bt_device_key(mac_bytes);
        let summary = BtClassicDeviceSummary {
            device_key: device_key.clone(),
            address: format_bt_address(mac_bytes),
            adapter_id,
            name,
            paired: true,
            connected,
            has_spp,
            uuids,
        };
        match by_key.get(&device_key) {
            Some(existing) if existing.has_spp && !summary.has_spp => {}
            _ => {
                by_key.insert(device_key, summary);
            }
        }
    }

    let mut list: Vec<BtClassicDeviceSummary> = by_key.into_values().collect();
    list.sort_by(|a, b| a.device_key.cmp(&b.device_key));
    Ok(list)
}

fn is_missing_dbus_or_bluez(err: &zbus::Error) -> bool {
    match err {
        zbus::Error::InputOutput(io_err) => matches!(
            io_err.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
        ),
        zbus::Error::MethodError(name, _, _) => {
            let s = name.as_str();
            s == "org.freedesktop.DBus.Error.ServiceUnknown"
                || s == "org.freedesktop.DBus.Error.NameHasNoOwner"
        }
        _ => false,
    }
}

fn map_zbus_error(err: zbus::Error) -> ChannelError {
    match err {
        zbus::Error::MethodError(name, msg, _)
            if name.as_str() == "org.freedesktop.DBus.Error.AccessDenied" =>
        {
            let _ = msg;
            ChannelError::PermissionDenied
        }
        zbus::Error::InputOutput(io_err) if io_err.kind() == io::ErrorKind::PermissionDenied => {
            ChannelError::PermissionDenied
        }
        other => ChannelError::Io(format!("查询蓝牙服务失败：{other}")),
    }
}

async fn resolve_spp_rfcomm_channel(mac: [u8; 6], deadline: Instant) -> BtResult<u8> {
    let raw_fd = unsafe {
        libc::socket(
            libc::AF_BLUETOOTH,
            libc::SOCK_SEQPACKET | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
            BTPROTO_L2CAP,
        )
    };
    if raw_fd < 0 {
        return Err(map_errno(io::Error::last_os_error()));
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
    // SAFETY: `fd` is an exclusively owned non-blocking socket fd that remains open until `AsyncFd` drops.
    let async_fd = unsafe { AsyncFd::register(fd) }.map_err(|err| map_errno(err.into()))?;

    let addr = SockAddrL2 {
        l2_family: libc::AF_BLUETOOTH as libc::sa_family_t,
        l2_psm: L2CAP_PSM_SDP.to_le(),
        l2_bdaddr: bt_bytes_to_linux_bdaddr(mac),
        l2_cid: 0,
        l2_bdaddr_type: BDADDR_BREDR,
    };
    if !start_nonblocking_connect(
        async_fd.as_raw_fd(),
        (&raw const addr).cast::<libc::sockaddr>(),
        size_of::<SockAddrL2>() as libc::socklen_t,
        map_errno,
    )? {
        await_nonblocking_connect(&async_fd, deadline, map_errno).await?;
    }

    let mut assembled = Vec::new();
    let mut continuation: Vec<u8> = Vec::new();
    for tx_idx in 1..=MAX_SDP_FRAGMENTS {
        let tx_id = tx_idx as u16;
        let req = sdp::build_spp_channel_request(tx_id, &continuation)
            .ok_or_else(|| ChannelError::Io("构造 SDP 请求失败".into()))?;
        write_packet_with_deadline(&async_fd, &req, deadline).await?;
        let rsp = read_packet_with_deadline(&async_fd, SDP_RX_BUF_LEN, deadline).await?;
        let (chunk, next_cont) = sdp::parse_sdp_response_fragment(&rsp, tx_id)
            .map_err(|msg| ChannelError::Io(msg.to_owned()))?;
        assembled.extend_from_slice(&chunk);
        if next_cont.is_empty() {
            return sdp::extract_rfcomm_channel_from_attribute_lists(&assembled)
                .ok_or(ChannelError::Unsupported("设备未提供经典蓝牙串口服务"));
        }
        continuation = next_cont;
    }
    Err(ChannelError::Io("SDP 响应分片超出上限".into()))
}

async fn open_rfcomm_socket(
    mac: [u8; 6],
    channel: u8,
    insecure_rfcomm: bool,
    deadline: Instant,
) -> BtResult<LinuxRfcommChannel> {
    let raw_fd = unsafe {
        libc::socket(
            libc::AF_BLUETOOTH,
            libc::SOCK_STREAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
            BTPROTO_RFCOMM,
        )
    };
    if raw_fd < 0 {
        return Err(map_errno(io::Error::last_os_error()));
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };

    let sec = BtSecurity {
        level: if insecure_rfcomm {
            BT_SECURITY_LOW
        } else {
            BT_SECURITY_MEDIUM
        },
        key_size: 0,
    };
    let set_res = unsafe {
        libc::setsockopt(
            fd.as_raw_fd(),
            libc::SOL_BLUETOOTH,
            BT_SECURITY,
            (&raw const sec).cast::<libc::c_void>(),
            size_of::<BtSecurity>() as libc::socklen_t,
        )
    };
    if set_res < 0 {
        let err = io::Error::last_os_error();
        // Tolerate kernels/environments where BT_SECURITY is unsupported only if ENOPROTOOPT.
        if err.raw_os_error() != Some(libc::ENOPROTOOPT) {
            return Err(map_errno(err));
        }
    }

    // SAFETY: `fd` is an exclusively owned non-blocking socket fd that remains open until `AsyncFd` drops.
    let async_fd = unsafe { AsyncFd::register(fd) }.map_err(|err| map_errno(err.into()))?;
    let addr = SockAddrRc {
        rc_family: libc::AF_BLUETOOTH as libc::sa_family_t,
        rc_bdaddr: bt_bytes_to_linux_bdaddr(mac),
        rc_channel: channel,
    };
    if !start_nonblocking_connect(
        async_fd.as_raw_fd(),
        (&raw const addr).cast::<libc::sockaddr>(),
        size_of::<SockAddrRc>() as libc::socklen_t,
        map_rfcomm_connect_errno,
    )? {
        await_nonblocking_connect(&async_fd, deadline, map_rfcomm_connect_errno).await?;
    }

    Ok(LinuxRfcommChannel { fd: Some(async_fd) })
}

/// Initiates a non-blocking `connect(2)` call. Returns `Ok(true)` if connected immediately,
/// `Ok(false)` if `EINPROGRESS` requires awaiting writability.
fn start_nonblocking_connect(
    raw_fd: libc::c_int,
    addr: *const libc::sockaddr,
    addr_len: libc::socklen_t,
    mapper: fn(io::Error) -> ChannelError,
) -> BtResult<bool> {
    let rc = unsafe { libc::connect(raw_fd, addr, addr_len) };
    if rc == 0 {
        return Ok(true);
    }
    let err = io::Error::last_os_error();
    if err.raw_os_error() == Some(libc::EINPROGRESS) {
        Ok(false)
    } else {
        Err(mapper(err))
    }
}

async fn await_nonblocking_connect(
    async_fd: &AsyncFd<OwnedFd>,
    deadline: Instant,
    mapper: fn(io::Error) -> ChannelError,
) -> BtResult<()> {
    let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
        return Err(ChannelError::Timeout);
    };
    let mut guard = tokio::time::timeout(remaining, async_fd.writable())
        .await
        .map_err(|_| ChannelError::Timeout)?
        .map_err(mapper)?;
    guard.clear_ready();

    let mut so_err: libc::c_int = 0;
    let mut len = size_of::<libc::c_int>() as libc::socklen_t;
    let get_rc = unsafe {
        libc::getsockopt(
            async_fd.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_ERROR,
            (&raw mut so_err).cast::<libc::c_void>(),
            &raw mut len,
        )
    };
    if get_rc < 0 {
        return Err(mapper(io::Error::last_os_error()));
    }
    if so_err != 0 {
        return Err(mapper(io::Error::from_raw_os_error(so_err)));
    }
    Ok(())
}

async fn write_packet_with_deadline(
    async_fd: &AsyncFd<OwnedFd>,
    data: &[u8],
    deadline: Instant,
) -> BtResult<()> {
    let mut written = 0usize;
    while written < data.len() {
        let n = send_once_with_deadline(async_fd, &data[written..], deadline).await?;
        if n == 0 {
            return Err(ChannelError::ShortWrite {
                expected: data.len(),
                written,
            });
        }
        written += n;
    }
    Ok(())
}

async fn read_packet_with_deadline(
    async_fd: &AsyncFd<OwnedFd>,
    max_len: usize,
    deadline: Instant,
) -> BtResult<Vec<u8>> {
    let mut buf = vec![0u8; max_len];
    loop {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err(ChannelError::Timeout);
        };
        if remaining.is_zero() {
            return Err(ChannelError::Timeout);
        }
        let mut guard = tokio::time::timeout(remaining, async_fd.readable())
            .await
            .map_err(|_| ChannelError::Timeout)?
            .map_err(map_errno)?;
        let n = unsafe {
            libc::recv(
                async_fd.as_raw_fd(),
                buf.as_mut_ptr().cast::<libc::c_void>(),
                buf.len(),
                0,
            )
        };
        if n > 0 {
            buf.truncate(n as usize);
            return Ok(buf);
        }
        if n == 0 {
            return Err(ChannelError::Detached);
        }
        let err = io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::EINTR) {
            continue;
        }
        if err.raw_os_error() == Some(libc::EAGAIN) || err.raw_os_error() == Some(libc::EWOULDBLOCK)
        {
            guard.clear_ready();
            continue;
        }
        return Err(map_errno(err));
    }
}

async fn send_once_with_deadline(
    async_fd: &AsyncFd<OwnedFd>,
    data: &[u8],
    deadline: Instant,
) -> BtResult<usize> {
    loop {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err(ChannelError::Timeout);
        };
        if remaining.is_zero() {
            return Err(ChannelError::Timeout);
        }
        let mut guard = tokio::time::timeout(remaining, async_fd.writable())
            .await
            .map_err(|_| ChannelError::Timeout)?
            .map_err(map_errno)?;
        let n = unsafe {
            libc::send(
                async_fd.as_raw_fd(),
                data.as_ptr().cast::<libc::c_void>(),
                data.len(),
                libc::MSG_NOSIGNAL,
            )
        };
        if n >= 0 {
            return Ok(n as usize);
        }
        let err = io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::EINTR) {
            continue;
        }
        if err.raw_os_error() == Some(libc::EAGAIN) || err.raw_os_error() == Some(libc::EWOULDBLOCK)
        {
            guard.clear_ready();
            continue;
        }
        return Err(map_errno(err));
    }
}

/// Active Linux RFCOMM SPP connection wrapped in Tokio [`AsyncFd`].
struct LinuxRfcommChannel {
    fd: Option<AsyncFd<OwnedFd>>,
}

impl Drop for LinuxRfcommChannel {
    fn drop(&mut self) {
        if let Some(fd) = self.fd.take() {
            unsafe {
                libc::shutdown(fd.as_raw_fd(), libc::SHUT_RDWR);
            }
        }
    }
}

impl ByteChannel for LinuxRfcommChannel {
    fn read<'a>(
        &'a mut self,
        max_len: usize,
        timeout: Duration,
    ) -> ChannelFuture<'a, ChannelResult<Vec<u8>>> {
        Box::pin(async move {
            let Some(fd) = self.fd.as_ref() else {
                return Err(ChannelError::Detached);
            };
            let deadline = Instant::now() + timeout;
            read_packet_with_deadline(fd, max_len.max(1), deadline).await
        })
    }

    fn write<'a>(
        &'a mut self,
        data: &'a [u8],
        timeout: Duration,
    ) -> ChannelFuture<'a, ChannelResult<usize>> {
        Box::pin(async move {
            let Some(fd) = self.fd.as_ref() else {
                return Err(ChannelError::Detached);
            };
            if data.is_empty() {
                return Ok(0);
            }
            let deadline = Instant::now() + timeout;
            send_once_with_deadline(fd, data, deadline).await
        })
    }

    fn close<'a>(&'a mut self) -> ChannelFuture<'a, ChannelResult<()>> {
        Box::pin(async move {
            if let Some(fd) = self.fd.take() {
                unsafe {
                    libc::shutdown(fd.as_raw_fd(), libc::SHUT_RDWR);
                }
            }
            Ok(())
        })
    }
}

fn map_rfcomm_connect_errno(err: io::Error) -> ChannelError {
    match err.raw_os_error() {
        Some(libc::ECONNREFUSED | libc::ECONNRESET | libc::ECONNABORTED) => {
            ChannelError::ConnectRefused
        }
        _ => map_errno(err),
    }
}

fn map_errno(err: io::Error) -> ChannelError {
    match err.raw_os_error() {
        Some(
            libc::EHOSTDOWN
            | libc::EHOSTUNREACH
            | libc::ENETUNREACH
            | libc::ENETDOWN
            | libc::ECONNREFUSED
            | libc::ENODEV
            | libc::ENOTCONN
            | libc::ECONNRESET
            | libc::ECONNABORTED
            | libc::EPIPE
            | libc::ESHUTDOWN,
        ) => ChannelError::Detached,
        Some(libc::EBUSY | libc::EADDRINUSE) => ChannelError::Busy,
        Some(libc::ETIMEDOUT) => ChannelError::Timeout,
        Some(libc::EACCES | libc::EPERM) => ChannelError::PermissionDenied,
        Some(libc::ENOENT) => ChannelError::NotFound,
        Some(libc::EAFNOSUPPORT | libc::EPROTONOSUPPORT) => {
            ChannelError::Unsupported("系统内核未启用蓝牙协议栈")
        }
        _ => ChannelError::Io(format!("蓝牙通信失败：{err}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::{OwnedVariant, Variant, names::OwnedInterfaceName};

    fn adapter_entry(
        path: &str,
        powered: Option<OwnedVariant>,
        address: Option<&str>,
    ) -> (
        OwnedObjectPath,
        HashMap<OwnedInterfaceName, HashMap<String, OwnedVariant>>,
    ) {
        let mut props = HashMap::new();
        if let Some(p) = powered {
            props.insert("Powered".to_owned(), p);
        }
        if let Some(addr) = address {
            props.insert(
                "Address".to_owned(),
                Variant::from(addr).try_to_owned().unwrap(),
            );
        }
        let mut ifaces = HashMap::new();
        ifaces.insert(
            OwnedInterfaceName::try_from("org.bluez.Adapter1").unwrap(),
            props,
        );
        (OwnedObjectPath::try_from(path).unwrap(), ifaces)
    }

    #[test]
    fn linux_bt_adapter_missing_or_invalid_powered_fails_closed() {
        let mut objects: ManagedObjects = HashMap::new();
        let (p0, i0) = adapter_entry(
            "/org/bluez/hci0",
            Some(OwnedVariant::from(true)),
            Some("02:00:00:11:22:33"),
        );
        let (p1, i1) = adapter_entry("/org/bluez/hci1", None, Some("02:00:00:11:22:44"));
        let (p2, i2) = adapter_entry(
            "/org/bluez/hci2",
            Some(OwnedVariant::from(false)),
            Some("02:00:00:11:22:55"),
        );
        let (p3, i3) = adapter_entry(
            "/org/bluez/hci3",
            Some(Variant::from("true").try_to_owned().unwrap()),
            None,
        );
        objects.insert(p0, i0);
        objects.insert(p1, i1);
        objects.insert(p2, i2);
        objects.insert(p3, i3);

        let adapters = parse_bluez_adapters(objects);
        assert_eq!(adapters.len(), 4);
        assert_eq!(adapters[0].adapter_id, "hci0");
        assert!(adapters[0].powered);
        assert_eq!(adapters[1].adapter_id, "hci1");
        assert!(
            !adapters[1].powered,
            "missing Powered property must fail closed (powered=false)"
        );
        assert_eq!(adapters[2].adapter_id, "hci2");
        assert!(!adapters[2].powered);
        assert_eq!(adapters[3].adapter_id, "hci3");
        assert!(
            !adapters[3].powered,
            "non-bool Powered property must fail closed (powered=false)"
        );
    }
}
