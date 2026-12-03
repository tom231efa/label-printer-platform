//! Strict cross-platform protection for agent state directories and private files
//! (`credentials.json`, `wifi_secrets.json`, `selected_devices.json`, `write_journal.json`).
//!
//! - **Windows**: Uses native handle-based Win32 security APIs (`GetSecurityInfo` /
//!   `SetSecurityInfo` + `FILE_FLAG_OPEN_REPARSE_POINT` ancestor & target checks) to inspect and
//!   atomically replace the full DACL with **exact** two-entry non-inherited access (`SYSTEM` +
//!   `BUILTIN\Administrators`, Full Control) and verified ownership (`SYSTEM` or `Administrators`).
//!   Never appends/edits ACEs incrementally.
//! - **Unix / Linux**: Uses handle/dirfd-based `openat(O_NOFOLLOW)` + `fstat`/`fchmod`/`fchown`/
//!   `renameat`/`unlinkat` to enforce `0700` directories, `0600` regular non-symlink files, and
//!   valid ownership (the `lp-agent` service account for service state directories, handing off
//!   root writes to `lp-agent:lp` before atomic rename).

use crate::{agent_error, agent_warn};
use anyhow::{Context, Result, bail, ensure};
use std::{fmt, fs, path::Path};
#[cfg(not(unix))]
use std::{
    fs::{File, OpenOptions},
    io::Write,
};

/// Win32 `FILE_ALL_ACCESS` bitmask (`0x001F01FF`).
pub const WIN_FILE_ALL_ACCESS: u32 = 0x001F_01FF;
/// Win32 `GENERIC_ALL` bitmask (`0x10000000`).
pub const WIN_GENERIC_ALL: u32 = 0x1000_0000;
/// Win32 `OBJECT_INHERIT_ACE` flag (`0x01`).
pub const WIN_OBJECT_INHERIT_ACE: u8 = 0x01;
/// Win32 `CONTAINER_INHERIT_ACE` flag (`0x02`).
pub const WIN_CONTAINER_INHERIT_ACE: u8 = 0x02;
/// Win32 `INHERITED_ACE` flag (`0x10`).
pub const WIN_INHERITED_ACE: u8 = 0x10;
/// Directory inheritance mask `(OI)(CI)`.
pub const WIN_DIR_INHERIT_FLAGS: u8 = WIN_OBJECT_INHERIT_ACE | WIN_CONTAINER_INHERIT_ACE;

/// Target filesystem object kind for private ACL/permission verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivateTargetKind {
    Directory,
    File,
}

/// Canonical SID category checked on Windows private paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WindowsSidKind {
    LocalSystem,
    BuiltinAdmins,
    Other,
}

/// ACE type classification extracted from a Windows DACL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsAceType {
    AccessAllowed,
    Other(u8),
}

/// Single parsed Windows DACL entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsAceEntry {
    pub ace_type: WindowsAceType,
    pub sid: WindowsSidKind,
    pub mask: u32,
    pub flags: u8,
}

/// Pure representation of a Windows path's owner and DACL, testable on Linux.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsSecuritySnapshot {
    pub owner: WindowsSidKind,
    pub dacl_present: bool,
    pub dacl_protected: bool,
    pub aces: Vec<WindowsAceEntry>,
}

/// Concrete reason why a Windows private directory/file failed ACL verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowsAclViolation {
    InvalidOwner,
    MissingDacl,
    DaclNotProtected,
    WrongAceCount(usize),
    UnexpectedAceType(u8),
    InheritedAcePresent,
    UnexpectedPrincipal,
    WrongAccessMask(u32),
    WrongInheritanceFlags(u8),
    MissingRequiredPrincipal,
}

impl fmt::Display for WindowsAclViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidOwner => write!(f, "属主不是系统账户或管理员组"),
            Self::MissingDacl => write!(f, "缺少访问控制表"),
            Self::DaclNotProtected => write!(f, "未禁用父目录权限继承"),
            Self::WrongAceCount(n) => write!(f, "访问控制项数量异常({n})"),
            Self::UnexpectedAceType(ty) => write!(f, "存在非允许类型控制项({ty})"),
            Self::InheritedAcePresent => write!(f, "存在继承来的访问控制项"),
            Self::UnexpectedPrincipal => write!(f, "存在额外主体的显式授权"),
            Self::WrongAccessMask(mask) => write!(f, "访问控制掩码非完全控制(0x{mask:08x})"),
            Self::WrongInheritanceFlags(flags) => write!(f, "继承标志不符(0x{flags:02x})"),
            Self::MissingRequiredPrincipal => write!(f, "未同时包含系统账户与管理员组"),
        }
    }
}

/// Pure exact-match verifier for Windows private directories and files.
///
/// Requires:
/// - Owner is `SYSTEM` or `BUILTIN\Administrators`
/// - DACL is present and protected (`SE_DACL_PROTECTED`)
/// - Exactly 2 non-inherited `ACCESS_ALLOWED` ACEs: one for `SYSTEM` and one for
///   `BUILTIN\Administrators`, each granting full control (`FILE_ALL_ACCESS`) with exact flags
///   (`(OI)(CI)` for directories, `0` for files).
pub fn verify_windows_security_snapshot(
    snap: &WindowsSecuritySnapshot,
    kind: PrivateTargetKind,
) -> std::result::Result<(), WindowsAclViolation> {
    if !matches!(
        snap.owner,
        WindowsSidKind::LocalSystem | WindowsSidKind::BuiltinAdmins
    ) {
        return Err(WindowsAclViolation::InvalidOwner);
    }
    if !snap.dacl_present {
        return Err(WindowsAclViolation::MissingDacl);
    }
    if !snap.dacl_protected {
        return Err(WindowsAclViolation::DaclNotProtected);
    }
    if snap.aces.len() != 2 {
        return Err(WindowsAclViolation::WrongAceCount(snap.aces.len()));
    }

    let expected_flags = match kind {
        PrivateTargetKind::Directory => WIN_DIR_INHERIT_FLAGS,
        PrivateTargetKind::File => 0,
    };
    let mut has_system = false;
    let mut has_admins = false;

    for ace in &snap.aces {
        match ace.ace_type {
            WindowsAceType::AccessAllowed => {}
            WindowsAceType::Other(ty) => return Err(WindowsAclViolation::UnexpectedAceType(ty)),
        }
        if ace.flags & WIN_INHERITED_ACE != 0 {
            return Err(WindowsAclViolation::InheritedAcePresent);
        }
        if ace.flags != expected_flags {
            return Err(WindowsAclViolation::WrongInheritanceFlags(ace.flags));
        }
        if ace.mask != WIN_FILE_ALL_ACCESS && ace.mask != (WIN_FILE_ALL_ACCESS | WIN_GENERIC_ALL) {
            return Err(WindowsAclViolation::WrongAccessMask(ace.mask));
        }
        match ace.sid {
            WindowsSidKind::LocalSystem => has_system = true,
            WindowsSidKind::BuiltinAdmins => has_admins = true,
            WindowsSidKind::Other => return Err(WindowsAclViolation::UnexpectedPrincipal),
        }
    }

    if !has_system || !has_admins {
        return Err(WindowsAclViolation::MissingRequiredPrincipal);
    }
    Ok(())
}

/// Injectable Windows security inspection and full-replacement interface for cross-platform tests.
pub trait WindowsAclOps {
    fn inspect(&self, path: &Path) -> Result<WindowsSecuritySnapshot>;
    fn replace_exact_acl(&self, path: &Path, kind: PrivateTargetKind) -> Result<()>;
}

/// Verifies a Windows private path's DACL & owner; if non-compliant, attempts a full DACL/owner
/// replacement and re-verifies. Rejects access if repair or re-verification fails.
pub fn ensure_windows_private_acl_with(
    ops: &dyn WindowsAclOps,
    path: &Path,
    kind: PrivateTargetKind,
) -> Result<()> {
    match ops.inspect(path) {
        Ok(snap) => match verify_windows_security_snapshot(&snap, kind) {
            Ok(()) => return Ok(()),
            Err(reason) => {
                agent_warn!(
                    "acl",
                    "Windows 访问控制不符，尝试整体替换修复 path={} kind={kind:?} reason={reason}",
                    path.display()
                );
            }
        },
        Err(err) => {
            agent_warn!(
                "acl",
                "读取 Windows 访问控制失败，尝试整体替换修复 path={} kind={kind:?} reason={err}",
                path.display()
            );
        }
    }

    if let Err(err) = ops.replace_exact_acl(path, kind) {
        agent_error!(
            "acl",
            "修复 Windows 访问控制失败，拒绝读写 path={} kind={kind:?} reason={err}",
            path.display()
        );
        bail!("目录或文件权限不安全");
    }

    let after = match ops.inspect(path) {
        Ok(snap) => snap,
        Err(err) => {
            agent_error!(
                "acl",
                "修复后复核 Windows 访问控制失败，拒绝读写 path={} kind={kind:?} reason={err}",
                path.display()
            );
            bail!("目录或文件权限不安全");
        }
    };
    if let Err(reason) = verify_windows_security_snapshot(&after, kind) {
        agent_error!(
            "acl",
            "修复后 Windows 访问控制仍不安全，拒绝读写 path={} kind={kind:?} reason={reason}",
            path.display()
        );
        bail!("目录或文件权限不安全");
    }
    Ok(())
}

/// Pure Unix ownership context for validating private state directories and files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnixOwnershipContext {
    pub current_euid: u32,
    pub service_uid: Option<u32>,
    pub service_gid: Option<u32>,
    pub is_service_state_dir: bool,
}

/// Pure filesystem metadata snapshot for Unix permission & ownership validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnixEntryMeta {
    pub is_symlink: bool,
    pub is_dir: bool,
    pub is_file: bool,
    pub mode: u32,
    pub uid: u32,
}

/// Concrete reason why a Unix private directory/file failed validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnixPermViolation {
    SymlinkRejected,
    WrongEntryKind,
    ModeTooWide(u32),
    InvalidOwner { actual_uid: u32 },
}

impl fmt::Display for UnixPermViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SymlinkRejected => write!(f, "拒绝符号链接"),
            Self::WrongEntryKind => write!(f, "文件类型无效"),
            Self::ModeTooWide(mode) => write!(f, "权限过宽（当前 {:04o}）", mode & 0o777),
            Self::InvalidOwner { actual_uid } => write!(f, "属主不符（uid={actual_uid}）"),
        }
    }
}

/// Pure verifier for Unix private directories (`0700`) and files (`0600`, no group/other/exec bits)
/// plus expected ownership.
pub fn verify_unix_private_entry(
    meta: UnixEntryMeta,
    kind: PrivateTargetKind,
    ctx: UnixOwnershipContext,
) -> std::result::Result<(), UnixPermViolation> {
    if meta.is_symlink {
        return Err(UnixPermViolation::SymlinkRejected);
    }
    let perms = meta.mode & 0o777;
    match kind {
        PrivateTargetKind::Directory => {
            if !meta.is_dir {
                return Err(UnixPermViolation::WrongEntryKind);
            }
            if perms != 0o700 {
                return Err(UnixPermViolation::ModeTooWide(perms));
            }
        }
        PrivateTargetKind::File => {
            if !meta.is_file {
                return Err(UnixPermViolation::WrongEntryKind);
            }
            if perms & 0o177 != 0 {
                return Err(UnixPermViolation::ModeTooWide(perms));
            }
        }
    }

    let owner_ok = if ctx.is_service_state_dir {
        match ctx.service_uid {
            Some(svc_uid) if ctx.current_euid == 0 => meta.uid == svc_uid || meta.uid == 0,
            Some(svc_uid) => meta.uid == svc_uid,
            None => meta.uid == ctx.current_euid,
        }
    } else if ctx.current_euid == 0 {
        meta.uid == 0 || ctx.service_uid.is_some_and(|svc_uid| meta.uid == svc_uid)
    } else {
        meta.uid == ctx.current_euid
    };
    if !owner_ok {
        return Err(UnixPermViolation::InvalidOwner {
            actual_uid: meta.uid,
        });
    }
    Ok(())
}

/// Parses a user's UID from `/etc/passwd` contents.
pub fn parse_passwd_uid(contents: &str, username: &str) -> Option<u32> {
    for line in contents.lines() {
        let mut fields = line.split(':');
        let name = fields.next()?;
        if name == username {
            let _pw = fields.next()?;
            return fields.next()?.parse::<u32>().ok();
        }
    }
    None
}

/// Parses a group's GID from `/etc/group` contents.
pub fn parse_group_gid(contents: &str, group_name: &str) -> Option<u32> {
    for line in contents.lines() {
        let mut fields = line.split(':');
        let name = fields.next()?;
        if name == group_name {
            let _pw = fields.next()?;
            return fields.next()?.parse::<u32>().ok();
        }
    }
    None
}

/// Returns every non-root ancestor directory of `path` in top-down order so callers can inspect
/// each component for reparse points / symlinks before touching `path`.
pub fn ancestor_paths_to_check(path: &Path) -> Vec<std::path::PathBuf> {
    use std::path::{Component, PathBuf};

    let mut out = Vec::new();
    let mut cur = PathBuf::new();
    let Some(parent) = path.parent() else {
        return out;
    };
    for comp in parent.components() {
        cur.push(comp.as_os_str());
        if matches!(comp, Component::Normal(_)) {
            out.push(cur.clone());
        }
    }
    out
}

/// Runs `check_ancestor` on every non-root ancestor directory of `path`, failing closed on the
/// first reparse point / symlink / non-directory ancestor.
pub fn verify_ancestors_no_reparse_with<F>(path: &Path, mut check_ancestor: F) -> Result<()>
where
    F: FnMut(&Path) -> Result<()>,
{
    for ancestor in ancestor_paths_to_check(path) {
        check_ancestor(&ancestor)?;
    }
    Ok(())
}

/// Ensures `dir` exists and obeys strict private directory permissions/ACL and ownership.
///
/// Safe to call before the very first credential or selection write, including `--no-service` and
/// pre-existing wider-permission directories (repairs to `0700` via fd on Unix or exact two-ACE
/// protected DACL via handle on Windows, failing closed if repair or re-verification fails).
pub fn ensure_private_state_dir(dir: &Path) -> Result<()> {
    if let Ok(meta) = fs::symlink_metadata(dir) {
        ensure!(
            !meta.file_type().is_symlink() && meta.is_dir(),
            "状态目录路径无效或为符号链接"
        );
    } else {
        #[cfg(windows)]
        {
            win32_acl::create_private_dir_all(dir)?;
        }
        #[cfg(not(windows))]
        {
            fs::create_dir_all(dir)
                .with_context(|| format!("创建状态目录失败: {}", dir.display()))?;
        }
    }

    #[cfg(windows)]
    {
        ensure_windows_private_acl_with(&win32_acl::Win32AclOps, dir, PrivateTargetKind::Directory)
    }
    #[cfg(unix)]
    {
        unix_acl::ensure_private_dir_unix(dir)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = dir;
        Ok(())
    }
}

/// Verifies both the parent state directory and an existing private file via open handles before
/// accessing or replacing it.
pub fn verify_private_state_file(path: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        let parent = path.parent().context("私有文件路径无效")?;
        ensure_windows_private_acl_with(
            &win32_acl::Win32AclOps,
            parent,
            PrivateTargetKind::Directory,
        )?;
        ensure_windows_private_acl_with(&win32_acl::Win32AclOps, path, PrivateTargetKind::File)?;
        Ok(())
    }
    #[cfg(unix)]
    {
        unix_acl::verify_private_file_unix(path)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = path;
        Ok(())
    }
}

/// Reads a private file directly from a handle/fd verified against symlinks, reparse points,
/// permissions/ACL, and ownership, avoiding check-then-read path races.
pub fn read_verified_private_file(path: &Path) -> Result<Vec<u8>> {
    #[cfg(windows)]
    {
        win32_acl::read_verified_private_file_win(path)
    }
    #[cfg(unix)]
    {
        unix_acl::read_verified_private_file_unix(path)
    }
    #[cfg(not(any(windows, unix)))]
    {
        fs::read(path).context("读取私有文件失败")
    }
}

/// Removes an existing private file ONLY after verifying its parent directory and file handle
/// permissions/ACL/ownership and non-symlink/non-reparse status.
///
/// Returns `Ok(false)` when the file does not exist, `Ok(true)` when verified and deleted, or
/// `Err` without deleting when verification fails (e.g. a `0644` file or symlink).
pub fn remove_verified_private_file(path: &Path) -> Result<bool> {
    #[cfg(windows)]
    {
        win32_acl::remove_verified_private_file_win(path)
    }
    #[cfg(unix)]
    {
        unix_acl::remove_verified_private_file_unix(path)
    }
    #[cfg(not(any(windows, unix)))]
    {
        match fs::remove_file(path) {
            Ok(()) => Ok(true),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(err) => Err(err.into()),
        }
    }
}

/// Ensures a newly created private file has strict permissions/ACL and ownership before replacing
/// the live target file.
pub fn tighten_new_private_file(path: &Path, state_dir: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        let _ = state_dir;
        ensure_windows_private_acl_with(&win32_acl::Win32AclOps, path, PrivateTargetKind::File)
    }
    #[cfg(unix)]
    {
        unix_acl::tighten_new_file_unix(path, state_dir)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (path, state_dir);
        Ok(())
    }
}

/// Atomically writes a private file after ensuring directory and existing-file protection,
/// tightening the temporary file's ACL/mode/ownership via handle/fd before atomic replacement,
/// and re-verifying after.
pub fn write_private_file_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    #[cfg(unix)]
    {
        unix_acl::write_private_file_atomic_unix(path, bytes)
    }
    #[cfg(not(unix))]
    {
        let parent = path.parent().context("私有文件路径无效")?;
        if fs::symlink_metadata(path).is_ok() {
            verify_private_state_file(path)?;
        } else {
            ensure_private_state_dir(parent)?;
        }

        let tmp = parent.join(format!(
            ".{}.tmp-{}",
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("private"),
            uuid::Uuid::new_v4()
        ));
        let mut file = open_private_new(&tmp)?;
        let write_res = file
            .write_all(bytes)
            .and_then(|()| file.sync_all())
            .context("写入临时私有文件失败");
        drop(file);
        if let Err(err) = write_res {
            let _ = fs::remove_file(&tmp);
            return Err(err);
        }
        if let Err(err) = tighten_new_private_file(&tmp, parent) {
            let _ = fs::remove_file(&tmp);
            return Err(err);
        }
        if let Err(err) = fs::rename(&tmp, path) {
            let _ = fs::remove_file(&tmp);
            return Err(err).context("替换私有文件失败");
        }
        verify_private_state_file(path)?;
        Ok(())
    }
}

/// Hardens an existing state directory and all known private files under it during service install.
pub fn harden_state_dir_and_known_files(state_dir: &Path) -> Result<()> {
    ensure_private_state_dir(state_dir)?;
    for name in [
        "credentials.json",
        crate::wifi::secrets::WIFI_SECRETS_FILE,
        crate::selection::SELECTED_DEVICES_FILE,
        "write_journal.json",
        crate::state_commit::SETUP_COMMIT_JOURNAL_FILE,
    ] {
        let path = state_dir.join(name);
        if fs::symlink_metadata(&path).is_ok() {
            #[cfg(windows)]
            {
                ensure_windows_private_acl_with(
                    &win32_acl::Win32AclOps,
                    &path,
                    PrivateTargetKind::File,
                )?;
            }
            #[cfg(unix)]
            {
                unix_acl::tighten_new_file_unix(&path, state_dir)?;
            }
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn open_private_new(path: &Path) -> Result<File> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    opts.open(path).context("创建私有文件失败")
}

#[cfg(unix)]
#[path = "private_acl_unix.rs"]
mod unix_acl;

#[cfg(windows)]
#[path = "private_acl_win.rs"]
mod win32_acl;

#[cfg(test)]
#[path = "private_acl_tests.rs"]
mod tests;
