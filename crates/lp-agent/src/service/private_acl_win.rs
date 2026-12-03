//! Win32 handle-based security descriptor inspection (`GetSecurityInfo` / `SetSecurityInfo`),
//! ancestor reparse-point rejection (`FILE_FLAG_OPEN_REPARSE_POINT` + `GetFileInformationByHandle`),
//! and exact full-replacement DACL enforcement for agent state directories and private files.

use super::{
    PrivateTargetKind, WindowsAceEntry, WindowsAceType, WindowsAclOps, WindowsSecuritySnapshot,
    WindowsSidKind, ensure_windows_private_acl_with, verify_ancestors_no_reparse_with,
    verify_windows_security_snapshot,
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs::{self, File},
    io::Read,
    mem::size_of,
    os::windows::io::FromRawHandle,
    path::Path,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND,
        ERROR_SUCCESS, GetLastError, HANDLE, INVALID_HANDLE_VALUE, LocalFree,
    },
    Security::{
        ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, ACL_REVISION, ACL_SIZE_INFORMATION,
        AclSizeInformation, AddAccessAllowedAceEx, AllocateAndInitializeSid,
        Authorization::{GetSecurityInfo, SE_FILE_OBJECT, SetSecurityInfo},
        CONTAINER_INHERIT_ACE, DACL_SECURITY_INFORMATION, EqualSid, FreeSid, GetAce,
        GetAclInformation, GetSecurityDescriptorControl, InitializeAcl,
        InitializeSecurityDescriptor, OBJECT_INHERIT_ACE, OWNER_SECURITY_INFORMATION,
        PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SE_DACL_PRESENT,
        SE_DACL_PROTECTED, SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR, SECURITY_NT_AUTHORITY,
        SetSecurityDescriptorControl, SetSecurityDescriptorDacl,
    },
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, CreateDirectoryW, CreateFileW, DELETE, FILE_ALL_ACCESS,
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileDispositionInfo,
        GetFileInformationByHandle, OPEN_EXISTING, READ_CONTROL, SetFileInformationByHandle,
        WRITE_DAC, WRITE_OWNER,
    },
    System::SystemServices::{
        ACCESS_ALLOWED_ACE_TYPE, DOMAIN_ALIAS_RID_ADMINS, SECURITY_BUILTIN_DOMAIN_RID,
        SECURITY_LOCAL_SYSTEM_RID,
    },
};

const SECURITY_DESCRIPTOR_REVISION: u32 = 1;
const SHARE_ALL: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;

pub(super) struct Win32AclOps;

struct OwnedSid(PSID);

impl Drop for OwnedSid {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was allocated by `AllocateAndInitializeSid`.
            unsafe {
                FreeSid(self.0);
            }
        }
    }
}

struct OwnedHandle(HANDLE);

impl OwnedHandle {
    fn raw(&self) -> HANDLE {
        self.0
    }

    fn into_raw(self) -> HANDLE {
        let raw = self.0;
        std::mem::forget(self);
        raw
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            // SAFETY: Owned Win32 handle obtained from `CreateFileW`.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

struct LocalSdGuard(PSECURITY_DESCRIPTOR);

impl Drop for LocalSdGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Allocated by `GetSecurityInfo` via `LocalAlloc`.
            unsafe {
                LocalFree(self.0.cast());
            }
        }
    }
}

fn alloc_system_sid() -> Result<OwnedSid> {
    let mut sid: PSID = null_mut();
    let ok = unsafe {
        AllocateAndInitializeSid(
            &SECURITY_NT_AUTHORITY,
            1,
            SECURITY_LOCAL_SYSTEM_RID as u32,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            &mut sid,
        )
    };
    if ok == 0 || sid.is_null() {
        bail!("构造 SYSTEM SID 失败（错误码 {}）", unsafe {
            GetLastError()
        });
    }
    Ok(OwnedSid(sid))
}

fn alloc_admins_sid() -> Result<OwnedSid> {
    let mut sid: PSID = null_mut();
    let ok = unsafe {
        AllocateAndInitializeSid(
            &SECURITY_NT_AUTHORITY,
            2,
            SECURITY_BUILTIN_DOMAIN_RID as u32,
            DOMAIN_ALIAS_RID_ADMINS as u32,
            0,
            0,
            0,
            0,
            0,
            0,
            &mut sid,
        )
    };
    if ok == 0 || sid.is_null() {
        bail!("构造 Administrators SID 失败（错误码 {}）", unsafe {
            GetLastError()
        });
    }
    Ok(OwnedSid(sid))
}

fn classify_sid(sid: PSID, system: &OwnedSid, admins: &OwnedSid) -> WindowsSidKind {
    if sid.is_null() {
        return WindowsSidKind::Other;
    }
    unsafe {
        if EqualSid(sid, system.0) != 0 {
            WindowsSidKind::LocalSystem
        } else if EqualSid(sid, admins.0) != 0 {
            WindowsSidKind::BuiltinAdmins
        } else {
            WindowsSidKind::Other
        }
    }
}

fn to_wide_nul(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn query_handle_attributes(handle: HANDLE) -> Result<u32> {
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(handle, &mut info) } == 0 {
        bail!("读取句柄文件属性失败（错误码 {}）", unsafe {
            GetLastError()
        });
    }
    Ok(info.dwFileAttributes)
}

fn open_handle_no_reparse(
    path: &Path,
    access: u32,
    expected_kind: PrivateTargetKind,
) -> Result<OwnedHandle> {
    let wide = to_wide_nul(path);
    let mut flags = FILE_FLAG_OPEN_REPARSE_POINT;
    if expected_kind == PrivateTargetKind::Directory {
        flags |= FILE_FLAG_BACKUP_SEMANTICS;
    }
    // SAFETY: `wide` is a valid NUL-terminated UTF-16 path.
    let raw = unsafe {
        CreateFileW(
            wide.as_ptr(),
            access,
            SHARE_ALL,
            null(),
            OPEN_EXISTING,
            flags,
            null_mut(),
        )
    };
    if raw.is_null() || raw == INVALID_HANDLE_VALUE {
        bail!(
            "打开安全句柄失败: {}（错误码 {}）",
            path.display(),
            unsafe { GetLastError() }
        );
    }
    let handle = OwnedHandle(raw);
    let attrs = query_handle_attributes(handle.raw())?;
    ensure!(
        (attrs & FILE_ATTRIBUTE_REPARSE_POINT) == 0,
        "拒绝重解析点或符号链接: {}",
        path.display()
    );
    let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;
    match expected_kind {
        PrivateTargetKind::Directory => ensure!(is_dir, "路径不是目录: {}", path.display()),
        PrivateTargetKind::File => ensure!(!is_dir, "路径不是常规文件: {}", path.display()),
    }
    Ok(handle)
}

/// Verifies that every non-root ancestor directory of `path` is a real directory and NOT a
/// reparse point (junction, symlink, mount point).
fn verify_ancestors_no_reparse(path: &Path) -> Result<()> {
    verify_ancestors_no_reparse_with(path, |ancestor| {
        let _handle = open_handle_no_reparse(ancestor, 0, PrivateTargetKind::Directory)?;
        Ok(())
    })
}

fn build_exact_acl_buffer(
    kind: PrivateTargetKind,
    system: &OwnedSid,
    admins: &OwnedSid,
) -> Result<Vec<u64>> {
    let mut buf = vec![0u64; 64];
    let acl_len = (buf.len() * size_of::<u64>()) as u32;
    let acl_ptr = buf.as_mut_ptr().cast::<ACL>();
    let ace_flags = match kind {
        PrivateTargetKind::Directory => OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE,
        PrivateTargetKind::File => 0,
    };
    unsafe {
        if InitializeAcl(acl_ptr, acl_len, ACL_REVISION) == 0 {
            bail!("初始化访问控制表失败（错误码 {}）", GetLastError());
        }
        if AddAccessAllowedAceEx(acl_ptr, ACL_REVISION, ace_flags, FILE_ALL_ACCESS, system.0) == 0 {
            bail!("添加 SYSTEM 授权失败（错误码 {}）", GetLastError());
        }
        if AddAccessAllowedAceEx(acl_ptr, ACL_REVISION, ace_flags, FILE_ALL_ACCESS, admins.0) == 0 {
            bail!("添加 Administrators 授权失败（错误码 {}）", GetLastError());
        }
    }
    Ok(buf)
}

fn inspect_handle(handle: HANDLE) -> Result<WindowsSecuritySnapshot> {
    let system = alloc_system_sid()?;
    let admins = alloc_admins_sid()?;
    let mut owner_sid: PSID = null_mut();
    let mut dacl_ptr: *mut ACL = null_mut();
    let mut sd_ptr: PSECURITY_DESCRIPTOR = null_mut();

    // SAFETY: `handle` is an open file/directory handle with `READ_CONTROL`.
    let rc = unsafe {
        GetSecurityInfo(
            handle,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &raw mut owner_sid,
            null_mut(),
            &raw mut dacl_ptr,
            null_mut(),
            &raw mut sd_ptr,
        )
    };
    if rc != ERROR_SUCCESS || sd_ptr.is_null() {
        bail!("按句柄读取安全描述符失败（错误码 {rc}）");
    }
    let _sd_guard = LocalSdGuard(sd_ptr);

    let owner = classify_sid(owner_sid, &system, &admins);
    let mut control: u16 = 0;
    let mut revision: u32 = 0;
    if unsafe { GetSecurityDescriptorControl(sd_ptr, &raw mut control, &raw mut revision) } == 0 {
        bail!("读取安全描述符控制位失败（错误码 {}）", unsafe {
            GetLastError()
        });
    }
    let dacl_protected = (control & SE_DACL_PROTECTED) != 0;
    let dacl_present = (control & SE_DACL_PRESENT) != 0 && !dacl_ptr.is_null();

    let mut aces = Vec::new();
    if dacl_present {
        let mut size_info = ACL_SIZE_INFORMATION {
            AceCount: 0,
            AclBytesInUse: 0,
            AclBytesFree: 0,
        };
        if unsafe {
            GetAclInformation(
                dacl_ptr,
                (&raw mut size_info).cast(),
                size_of::<ACL_SIZE_INFORMATION>() as u32,
                AclSizeInformation,
            )
        } == 0
        {
            bail!("读取 DACL 项数失败（错误码 {}）", unsafe {
                GetLastError()
            });
        }
        for idx in 0..size_info.AceCount {
            let mut raw_ace: *mut core::ffi::c_void = null_mut();
            if unsafe { GetAce(dacl_ptr, idx, &raw mut raw_ace) } == 0 || raw_ace.is_null() {
                bail!("读取 DACL 项失败（错误码 {}）", unsafe {
                    GetLastError()
                });
            }
            let header = unsafe { *(raw_ace.cast::<ACE_HEADER>()) };
            if u32::from(header.AceType) == ACCESS_ALLOWED_ACE_TYPE {
                let allowed = raw_ace.cast::<ACCESS_ALLOWED_ACE>();
                let mask = unsafe { (*allowed).Mask };
                let sid_ptr = unsafe { (&raw mut (*allowed).SidStart).cast::<core::ffi::c_void>() };
                let sid = classify_sid(sid_ptr, &system, &admins);
                aces.push(WindowsAceEntry {
                    ace_type: WindowsAceType::AccessAllowed,
                    sid,
                    mask,
                    flags: header.AceFlags,
                });
            } else {
                aces.push(WindowsAceEntry {
                    ace_type: WindowsAceType::Other(header.AceType),
                    sid: WindowsSidKind::Other,
                    mask: 0,
                    flags: header.AceFlags,
                });
            }
        }
    }

    Ok(WindowsSecuritySnapshot {
        owner,
        dacl_present,
        dacl_protected,
        aces,
    })
}

fn replace_exact_acl_on_handle(handle: HANDLE, kind: PrivateTargetKind) -> Result<()> {
    let system = alloc_system_sid()?;
    let admins = alloc_admins_sid()?;
    let acl_buf = build_exact_acl_buffer(kind, &system, &admins)?;
    let acl_ptr = acl_buf.as_ptr().cast::<ACL>();

    // SAFETY: `handle` has `WRITE_DAC`, `acl_buf` stays alive through `SetSecurityInfo`.
    let rc = unsafe {
        SetSecurityInfo(
            handle,
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            acl_ptr,
            null_mut(),
        )
    };
    if rc != ERROR_SUCCESS {
        bail!("按句柄整体替换访问控制表失败（错误码 {rc}）");
    }

    let owner_ok = inspect_handle(handle).is_ok_and(|snap| {
        matches!(
            snap.owner,
            WindowsSidKind::LocalSystem | WindowsSidKind::BuiltinAdmins
        )
    });
    if !owner_ok {
        // SAFETY: `handle` has `WRITE_OWNER`; `admins.0` is a valid Administrators SID.
        let owner_rc = unsafe {
            SetSecurityInfo(
                handle,
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION,
                admins.0,
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        if owner_rc != ERROR_SUCCESS {
            bail!("按句柄修复属主为管理员组失败（错误码 {owner_rc}）");
        }
    }
    Ok(())
}

/// Creates `dir` (and parents if absent) after ensuring existing ancestor directories are not
/// reparse points, applying an exact protected two-entry DACL immediately via `CreateDirectoryW`.
pub(super) fn create_private_dir_all(dir: &Path) -> Result<()> {
    if let Some(parent) = dir.parent()
        && !parent.as_os_str().is_empty()
    {
        if !parent.exists() {
            fs::create_dir_all(parent)
                .with_context(|| format!("创建父目录失败: {}", parent.display()))?;
        }
        verify_ancestors_no_reparse(dir)?;
    }
    let system = alloc_system_sid()?;
    let admins = alloc_admins_sid()?;
    let mut acl_buf = build_exact_acl_buffer(PrivateTargetKind::Directory, &system, &admins)?;
    let mut sd: SECURITY_DESCRIPTOR = unsafe { std::mem::zeroed() };
    unsafe {
        if InitializeSecurityDescriptor((&raw mut sd).cast(), SECURITY_DESCRIPTOR_REVISION) == 0
            || SetSecurityDescriptorDacl(
                (&raw mut sd).cast(),
                1,
                acl_buf.as_mut_ptr().cast::<ACL>(),
                0,
            ) == 0
            || SetSecurityDescriptorControl(
                (&raw mut sd).cast(),
                SE_DACL_PROTECTED,
                SE_DACL_PROTECTED,
            ) == 0
        {
            bail!("构造私有目录安全描述符失败（错误码 {}）", GetLastError());
        }
        let sa = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: (&raw mut sd).cast(),
            bInheritHandle: 0,
        };
        let wide = to_wide_nul(dir);
        if CreateDirectoryW(wide.as_ptr(), &raw const sa) == 0 {
            let err = GetLastError();
            if err != ERROR_ALREADY_EXISTS {
                bail!("创建私有目录失败: {}（错误码 {err}）", dir.display());
            }
        }
    }
    Ok(())
}

/// Reads a private file directly from a single handle verified to have no ancestor reparse points,
/// not be a reparse point itself, and pass strict DACL/owner checks.
pub(super) fn read_verified_private_file_win(path: &Path) -> Result<Vec<u8>> {
    let parent = path.parent().context("私有文件路径无效")?;
    ensure_windows_private_acl_with(&Win32AclOps, parent, PrivateTargetKind::Directory)?;
    verify_ancestors_no_reparse(path)?;

    let handle = open_handle_no_reparse(
        path,
        FILE_GENERIC_READ | READ_CONTROL,
        PrivateTargetKind::File,
    )?;
    let snap = inspect_handle(handle.raw())?;
    if verify_windows_security_snapshot(&snap, PrivateTargetKind::File).is_err() {
        // Attempt in-place handle-based ACL replacement, then re-verify on the live read handle.
        let write_handle = open_handle_no_reparse(
            path,
            READ_CONTROL | WRITE_DAC | WRITE_OWNER,
            PrivateTargetKind::File,
        )?;
        replace_exact_acl_on_handle(write_handle.raw(), PrivateTargetKind::File)?;
        let recheck = inspect_handle(handle.raw())?;
        if let Err(reason) = verify_windows_security_snapshot(&recheck, PrivateTargetKind::File) {
            bail!("文件访问控制不符合要求（{reason}）");
        }
    }

    // SAFETY: Ownership of `handle` transfers directly to `std::fs::File`; reading happens on the
    // exact verified handle with zero path TOCTOU window.
    let mut file = unsafe { File::from_raw_handle(handle.into_raw() as _) };
    let mut buf = Vec::new();
    file.read_to_end(&mut buf)
        .with_context(|| format!("按句柄读取私有文件失败: {}", path.display()))?;
    Ok(buf)
}

/// Deletes a private file strictly via handle (`FileDispositionInfo`) ONLY after verifying parent
/// directory and target file handles are not reparse points and satisfy strict DACL/owner rules.
pub(super) fn remove_verified_private_file_win(path: &Path) -> Result<bool> {
    let parent = path.parent().context("私有文件路径无效")?;
    if !parent.exists() {
        return Ok(false);
    }
    ensure_windows_private_acl_with(&Win32AclOps, parent, PrivateTargetKind::Directory)?;
    verify_ancestors_no_reparse(path)?;

    let wide = to_wide_nul(path);
    let raw = unsafe {
        CreateFileW(
            wide.as_ptr(),
            DELETE | READ_CONTROL,
            SHARE_ALL,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_OPEN_REPARSE_POINT,
            null_mut(),
        )
    };
    if raw.is_null() || raw == INVALID_HANDLE_VALUE {
        let code = unsafe { GetLastError() };
        if code == ERROR_FILE_NOT_FOUND || code == ERROR_PATH_NOT_FOUND {
            return Ok(false);
        }
        bail!(
            "打开待删除私有文件句柄失败: {}（错误码 {code}）",
            path.display()
        );
    }
    let handle = OwnedHandle(raw);
    let attrs = query_handle_attributes(handle.raw())?;
    ensure!(
        (attrs & FILE_ATTRIBUTE_REPARSE_POINT) == 0 && (attrs & FILE_ATTRIBUTE_DIRECTORY) == 0,
        "待删除私有文件为重解析点或目录，拒绝删除"
    );
    let snap = inspect_handle(handle.raw())?;
    if let Err(reason) = verify_windows_security_snapshot(&snap, PrivateTargetKind::File) {
        bail!("私有文件访问控制不符合要求（{reason}），拒绝删除");
    }
    let disp = FILE_DISPOSITION_INFO { DeleteFile: true };
    if unsafe {
        SetFileInformationByHandle(
            handle.raw(),
            FileDispositionInfo,
            (&raw const disp).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    } == 0
    {
        bail!("按句柄删除私有文件失败（错误码 {}）", unsafe {
            GetLastError()
        });
    }
    Ok(true)
}

impl WindowsAclOps for Win32AclOps {
    fn inspect(&self, path: &Path) -> Result<WindowsSecuritySnapshot> {
        verify_ancestors_no_reparse(path)?;
        let kind = if fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()) {
            PrivateTargetKind::Directory
        } else {
            PrivateTargetKind::File
        };
        let handle = open_handle_no_reparse(path, READ_CONTROL, kind)?;
        inspect_handle(handle.raw())
    }

    fn replace_exact_acl(&self, path: &Path, kind: PrivateTargetKind) -> Result<()> {
        verify_ancestors_no_reparse(path)?;
        let handle = open_handle_no_reparse(path, READ_CONTROL | WRITE_DAC | WRITE_OWNER, kind)?;
        replace_exact_acl_on_handle(handle.raw(), kind)
    }
}
