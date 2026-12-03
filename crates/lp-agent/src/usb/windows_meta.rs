//! Windows SetupAPI metadata helpers for querying `SPDRP_BASE_CONTAINERID` and physical
//! `SPDRP_LOCATION_PATHS` on both USBPRINT interfaces and Brother Editor Lite removable drives.

use crate::usb::editor_lite_match::normalize_physical_usb_port;
use std::{
    ffi::OsString,
    mem::{size_of, zeroed},
    os::windows::ffi::OsStringExt,
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Devices::DeviceAndDriverInstallation::{
            CM_Get_Device_IDW, CM_Get_Parent, CR_SUCCESS, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT,
            HDEVINFO, SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W, SP_DEVINFO_DATA,
            SPDRP_BASE_CONTAINERID, SPDRP_LOCATION_PATHS, SetupDiDestroyDeviceInfoList,
            SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
            SetupDiGetDeviceRegistryPropertyW, SetupDiOpenDeviceInfoW,
        },
        Foundation::{
            CloseHandle, ERROR_NO_MORE_ITEMS, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
        },
        Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING},
        System::IO::DeviceIoControl,
    },
    core::GUID,
};

/// `GUID_DEVINTERFACE_DISK` (`{53f56307-b6bf-11d0-94f2-00a0c91efb8b}`).
const GUID_DEVINTERFACE_DISK: GUID = GUID::from_u128(0x53f56307_b6bf_11d0_94f2_00a0c91efb8b);

/// `IOCTL_STORAGE_GET_DEVICE_NUMBER` (`0x002D1080` = 2953344).
const IOCTL_STORAGE_GET_DEVICE_NUMBER: u32 = 2_953_344;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct StorageDeviceNumber {
    device_type: u32,
    device_number: u32,
    partition_number: u32,
}

struct DevInfoGuard(HDEVINFO);

impl Drop for DevInfoGuard {
    fn drop(&mut self) {
        if self.0 != 0 && self.0 != INVALID_HANDLE_VALUE as HDEVINFO {
            // SAFETY: Owned handle obtained from `SetupDiGetClassDevsW`.
            unsafe {
                SetupDiDestroyDeviceInfoList(self.0);
            }
        }
    }
}

struct HandleGuard(HANDLE);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            // SAFETY: Owned Win32 handle obtained from `CreateFileW`.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

/// Queries `(container_id, physical_usb_port)` for a SetupAPI devnode (`SP_DEVINFO_DATA`).
pub(super) fn query_devinfo_container_and_port(
    dev_info: HDEVINFO,
    dev_info_data: &SP_DEVINFO_DATA,
) -> (Option<String>, Option<String>) {
    let container_id = query_container_id(dev_info, dev_info_data);
    let port = query_registry_string_prop(dev_info, dev_info_data, SPDRP_LOCATION_PATHS)
        .and_then(|raw| normalize_physical_usb_port(&raw))
        .or_else(|| find_usb_ancestor_location_path(dev_info, dev_info_data.DevInst));
    (container_id, port)
}

/// Maps a mounted Windows drive letter (e.g. `'F'`) to its underlying physical disk devnode and
/// returns `(usb_serial, container_id, physical_usb_port)` if resolvable. Returns
/// `(None, None, None)` on any error so Editor Lite enumeration & matching fail closed instead of
/// using a volatile drive letter.
pub(super) fn query_drive_hardware_anchors(
    letter: char,
) -> (Option<String>, Option<String>, Option<String>) {
    let Some(target_dev_num) = query_storage_device_number(&format!(r"\\.\{letter}:")) else {
        return (None, None, None);
    };

    // SAFETY: Standard SetupAPI enumeration of present disk device interfaces.
    let dev_info = unsafe {
        SetupDiGetClassDevsW(
            &GUID_DEVINTERFACE_DISK,
            null(),
            null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    };
    if dev_info == 0 || dev_info == INVALID_HANDLE_VALUE as HDEVINFO {
        return (None, None, None);
    }
    let _guard = DevInfoGuard(dev_info);

    let mut index: u32 = 0;
    loop {
        let mut iface_data: SP_DEVICE_INTERFACE_DATA = unsafe { zeroed() };
        iface_data.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
        let ok = unsafe {
            SetupDiEnumDeviceInterfaces(
                dev_info,
                null(),
                &GUID_DEVINTERFACE_DISK,
                index,
                &mut iface_data,
            )
        };
        if ok == 0 {
            if unsafe { GetLastError() } == ERROR_NO_MORE_ITEMS {
                break;
            }
            break;
        }
        index += 1;

        let Some((disk_path, dev_data)) = get_interface_path_and_devinfo(dev_info, &mut iface_data)
        else {
            continue;
        };
        if query_storage_device_number(&disk_path) == Some(target_dev_num) {
            let (container_id, port) = query_devinfo_container_and_port(dev_info, &dev_data);
            let serial = find_usb_ancestor_serial(dev_data.DevInst);
            return (serial, container_id, port);
        }
    }
    (None, None, None)
}

fn find_usb_ancestor_serial(start_inst: u32) -> Option<String> {
    let mut current = start_inst;
    let mut id_buf = vec![0u16; 512];
    for _ in 0..5 {
        let mut parent: u32 = 0;
        let cr = unsafe { CM_Get_Parent(&mut parent, current, 0) };
        if cr != CR_SUCCESS || parent == 0 {
            break;
        }
        current = parent;
        if let Some(id_wide) = query_devinst_id(current, &mut id_buf) {
            let slice = &id_wide[..id_wide.len().saturating_sub(1)];
            let id_str = OsString::from_wide(slice).to_string_lossy().into_owned();
            if let Some(sn) = extract_usb_instance_serial(&id_str) {
                return Some(sn);
            }
        }
    }
    None
}

fn extract_usb_instance_serial(device_instance_id: &str) -> Option<String> {
    let upper = device_instance_id.to_ascii_uppercase();
    if !upper.starts_with("USB\\VID_") {
        return None;
    }
    let last = device_instance_id.rsplit('\\').next()?.trim();
    // Windows synthesizes `&`-delimited instance IDs (e.g. `6&1a2b3c4d&0&2`) when a USB device
    // lacks a hardware serial descriptor; only accept real serial numbers without `&`.
    if last.is_empty() || last.contains('&') {
        return None;
    }
    Some(last.to_owned())
}

fn query_storage_device_number(device_path: &str) -> Option<u32> {
    let wide = to_wide_nul(device_path);
    // SAFETY: Opening volume/disk with `dwDesiredAccess = 0` queries storage metadata without
    // requiring read/write locks on the filesystem.
    let raw = unsafe {
        CreateFileW(
            wide.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        )
    };
    if raw == INVALID_HANDLE_VALUE || raw.is_null() {
        return None;
    }
    let handle = HandleGuard(raw);
    let mut sdn = StorageDeviceNumber::default();
    let mut returned: u32 = 0;
    let ok = unsafe {
        DeviceIoControl(
            handle.0,
            IOCTL_STORAGE_GET_DEVICE_NUMBER,
            null(),
            0,
            (&raw mut sdn).cast(),
            size_of::<StorageDeviceNumber>() as u32,
            &mut returned,
            null_mut(),
        )
    };
    (ok != 0).then_some(sdn.device_number)
}

fn query_container_id(dev_info: HDEVINFO, dev_info_data: &SP_DEVINFO_DATA) -> Option<String> {
    let raw = query_registry_string_prop(dev_info, dev_info_data, SPDRP_BASE_CONTAINERID)?;
    let norm = raw.trim().trim_matches(['{', '}']).to_ascii_lowercase();
    (!norm.is_empty() && norm != "00000000-0000-0000-0000-000000000000").then_some(norm)
}

fn query_registry_string_prop(
    dev_info: HDEVINFO,
    dev_info_data: &SP_DEVINFO_DATA,
    property: u32,
) -> Option<String> {
    let mut required: u32 = 0;
    unsafe {
        SetupDiGetDeviceRegistryPropertyW(
            dev_info,
            dev_info_data,
            property,
            null_mut(),
            null_mut(),
            0,
            &mut required,
        );
    }
    if !(2..=8192).contains(&required) {
        return None;
    }
    let mut buf = vec![0u8; required as usize];
    let ok = unsafe {
        SetupDiGetDeviceRegistryPropertyW(
            dev_info,
            dev_info_data,
            property,
            null_mut(),
            buf.as_mut_ptr(),
            required,
            &mut required,
        )
    };
    if ok == 0 {
        return None;
    }
    let mut units = Vec::with_capacity(buf.len() / 2);
    for &[lo, hi] in buf.as_chunks::<2>().0 {
        let u = u16::from_le_bytes([lo, hi]);
        if u == 0 {
            break;
        }
        units.push(u);
    }
    let s = OsString::from_wide(&units).to_string_lossy().into_owned();
    let trimmed = s.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn find_usb_ancestor_location_path(dev_info: HDEVINFO, start_inst: u32) -> Option<String> {
    let mut current = start_inst;
    for _ in 0..5 {
        let mut parent: u32 = 0;
        let cr = unsafe { CM_Get_Parent(&mut parent, current, 0) };
        if cr != CR_SUCCESS || parent == 0 {
            break;
        }
        current = parent;

        let mut id_buf = vec![0u16; 512];
        let mut parent_data: SP_DEVINFO_DATA = unsafe { zeroed() };
        parent_data.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
        if let Some(id_wide) = query_devinst_id(current, &mut id_buf) {
            let opened = unsafe {
                SetupDiOpenDeviceInfoW(dev_info, id_wide.as_ptr(), null_mut(), 0, &mut parent_data)
            };
            if opened != 0
                && let Some(raw_loc) =
                    query_registry_string_prop(dev_info, &parent_data, SPDRP_LOCATION_PATHS)
                && raw_loc.to_ascii_uppercase().contains("#USB(")
            {
                return normalize_physical_usb_port(&raw_loc);
            }
        }
    }
    None
}

fn query_devinst_id(dev_inst: u32, buf: &mut [u16]) -> Option<&[u16]> {
    let cr = unsafe { CM_Get_Device_IDW(dev_inst, buf.as_mut_ptr(), buf.len() as u32, 0) };
    if cr != CR_SUCCESS {
        return None;
    }
    let nul_pos = buf.iter().position(|&c| c == 0)?;
    (nul_pos > 0).then_some(&buf[..=nul_pos])
}

/// Reads the device interface path AND associated `SP_DEVINFO_DATA` in a single SetupAPI call.
pub(super) fn get_interface_path_and_devinfo(
    dev_info: HDEVINFO,
    iface_data: &mut SP_DEVICE_INTERFACE_DATA,
) -> Option<(String, SP_DEVINFO_DATA)> {
    let mut required: u32 = 0;
    unsafe {
        SetupDiGetDeviceInterfaceDetailW(
            dev_info,
            iface_data,
            null_mut(),
            0,
            &mut required,
            null_mut(),
        );
    }
    if required < size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32 {
        return None;
    }
    let mut buf = vec![0u8; required as usize];
    let detail_ptr = buf.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
    let mut dev_data: SP_DEVINFO_DATA = unsafe { zeroed() };
    dev_data.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
    unsafe {
        (*detail_ptr).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        let ok = SetupDiGetDeviceInterfaceDetailW(
            dev_info,
            iface_data,
            detail_ptr,
            required,
            null_mut(),
            &mut dev_data,
        );
        if ok == 0 {
            return None;
        }
        let path_offset = std::mem::offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath);
        let wide_bytes = &buf[path_offset..];
        let mut units = Vec::with_capacity(wide_bytes.len() / 2);
        for &[lo, hi] in wide_bytes.as_chunks::<2>().0 {
            let unit = u16::from_le_bytes([lo, hi]);
            if unit == 0 {
                break;
            }
            units.push(unit);
        }
        let path = OsString::from_wide(&units).to_string_lossy().into_owned();
        Some((path, dev_data))
    }
}

fn to_wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
