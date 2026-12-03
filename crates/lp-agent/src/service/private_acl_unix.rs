//! Unix/Linux handle-based (`openat`/`O_NOFOLLOW`/`fstat`/`fchmod`/`fchown`/`renameat`/`unlinkat`)
//! private state directory & file hardening.

use super::*;
use crate::service::{
    default_service_state_dir,
    linux::{LINUX_SERVICE_USER, LINUX_USB_GROUP},
};
#[cfg(not(target_os = "linux"))]
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::{
    fs::File,
    io::{Read, Write},
};

#[cfg(not(target_os = "linux"))]
fn meta_to_entry(meta: &fs::Metadata) -> UnixEntryMeta {
    UnixEntryMeta {
        is_symlink: meta.file_type().is_symlink(),
        is_dir: meta.is_dir(),
        is_file: meta.is_file(),
        mode: meta.permissions().mode(),
        uid: meta.uid(),
    }
}

fn resolve_service_ids() -> (Option<u32>, Option<u32>) {
    let uid = fs::read_to_string("/etc/passwd")
        .ok()
        .and_then(|s| parse_passwd_uid(&s, LINUX_SERVICE_USER));
    let gid = fs::read_to_string("/etc/group")
        .ok()
        .and_then(|s| parse_group_gid(&s, LINUX_USB_GROUP));
    (uid, gid)
}

fn current_euid() -> u32 {
    #[cfg(target_os = "linux")]
    {
        crate::service::linux::current_euid().unwrap_or_else(|| unsafe { libc::geteuid() })
    }
    #[cfg(not(target_os = "linux"))]
    {
        0
    }
}

fn build_context(state_dir: &Path, dir_uid: Option<u32>) -> UnixOwnershipContext {
    let (service_uid, service_gid) = resolve_service_ids();
    let default_svc = default_service_state_dir();
    let is_service_state_dir =
        state_dir == default_svc || service_uid.is_some_and(|svc_uid| dir_uid == Some(svc_uid));
    UnixOwnershipContext {
        current_euid: current_euid(),
        service_uid,
        service_gid,
        is_service_state_dir,
    }
}

#[cfg(target_os = "linux")]
mod linux_fd {
    use super::*;
    use std::{
        ffi::CString,
        os::{
            fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
            unix::ffi::OsStrExt,
        },
    };

    fn path_cstring(path: &Path) -> Result<CString> {
        CString::new(path.as_os_str().as_bytes()).context("路径包含非法空字节")
    }

    fn name_cstring(path: &Path) -> Result<CString> {
        let name = path.file_name().context("私有文件路径缺少文件名")?;
        CString::new(name.as_bytes()).context("文件名包含非法空字节")
    }

    fn fstat_entry(fd: RawFd) -> Result<UnixEntryMeta> {
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        // SAFETY: `fd` is a live file descriptor and `st` is valid writable memory.
        if unsafe { libc::fstat(fd, &mut st) } != 0 {
            return Err(std::io::Error::last_os_error()).context("fstat 读取文件属性失败");
        }
        let file_type = st.st_mode & libc::S_IFMT;
        Ok(UnixEntryMeta {
            is_symlink: file_type == libc::S_IFLNK,
            is_dir: file_type == libc::S_IFDIR,
            is_file: file_type == libc::S_IFREG,
            mode: st.st_mode,
            uid: st.st_uid,
        })
    }

    fn open_dir_nofollow(dir: &Path) -> Result<OwnedFd> {
        let c_dir = path_cstring(dir)?;
        let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        // SAFETY: `c_dir` is a valid NUL-terminated path.
        let fd = unsafe { libc::open(c_dir.as_ptr(), flags) };
        if fd < 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::ELOOP) || err.raw_os_error() == Some(libc::ENOTDIR)
            {
                bail!("状态目录路径无效或为符号链接: {}", dir.display());
            }
            return Err(err).with_context(|| format!("打开状态目录失败: {}", dir.display()));
        }
        // SAFETY: `fd` is a newly opened descriptor owned exclusively by `OwnedFd`.
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }

    fn openat_file_nofollow(
        dir_fd: RawFd,
        name: &CString,
        flags: libc::c_int,
    ) -> std::io::Result<OwnedFd> {
        let full_flags = flags | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        // SAFETY: `dir_fd` is a valid directory fd and `name` is a valid NUL-terminated filename.
        let fd = unsafe { libc::openat(dir_fd, name.as_ptr(), full_flags, 0o600 as libc::c_uint) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: `fd` is a newly opened descriptor owned exclusively by `OwnedFd`.
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }

    fn fchown_to_service_if_root(fd: RawFd, ctx: UnixOwnershipContext, label: &Path) -> Result<()> {
        if ctx.current_euid != 0 || !ctx.is_service_state_dir {
            return Ok(());
        }
        let (Some(uid), Some(gid)) = (ctx.service_uid, ctx.service_gid) else {
            return Ok(());
        };
        // SAFETY: `fd` is a valid open descriptor.
        if unsafe { libc::fchown(fd, uid, gid) } != 0 {
            let err = std::io::Error::last_os_error();
            bail!("设置服务账户属主失败: {} ({err})", label.display());
        }
        Ok(())
    }

    fn fchmod_checked(fd: RawFd, mode: libc::mode_t, label: &Path) -> Result<()> {
        // SAFETY: `fd` is a valid open descriptor.
        if unsafe { libc::fchmod(fd, mode) } != 0 {
            let err = std::io::Error::last_os_error();
            bail!(
                "设置权限 {:04o} 失败: {} ({err})",
                mode & 0o777,
                label.display()
            );
        }
        Ok(())
    }

    fn fsync_fd(fd: RawFd) {
        // SAFETY: Best-effort fsync on a valid open directory fd.
        let _ = unsafe { libc::fsync(fd) };
    }

    fn verify_dir_fd(dir: &Path, dir_fd: RawFd) -> Result<UnixOwnershipContext> {
        let entry = fstat_entry(dir_fd)?;
        let ctx = build_context(dir, Some(entry.uid));
        if let Err(reason) = verify_unix_private_entry(entry, PrivateTargetKind::Directory, ctx) {
            agent_error!(
                "acl",
                "状态目录权限或属主不安全 path={} reason={reason}",
                dir.display()
            );
            bail!("状态目录{reason}，请设为 0700");
        }
        Ok(ctx)
    }

    fn verify_file_fd(path: &Path, file_fd: RawFd, ctx: UnixOwnershipContext) -> Result<()> {
        let entry = fstat_entry(file_fd)?;
        if let Err(reason) = verify_unix_private_entry(entry, PrivateTargetKind::File, ctx) {
            agent_error!(
                "acl",
                "私有文件权限或属主不安全 path={} reason={reason}",
                path.display()
            );
            bail!("文件{reason}，请设为 0600");
        }
        Ok(())
    }

    pub(super) fn ensure_private_dir(dir: &Path) -> Result<()> {
        let dir_fd = open_dir_nofollow(dir)?;
        let entry = fstat_entry(dir_fd.as_raw_fd())?;
        let ctx = build_context(dir, Some(entry.uid));
        if (entry.mode & 0o777) != 0o700 {
            fchmod_checked(dir_fd.as_raw_fd(), 0o700, dir)?;
        }
        fchown_to_service_if_root(dir_fd.as_raw_fd(), ctx, dir)?;
        let _ = verify_dir_fd(dir, dir_fd.as_raw_fd())?;
        Ok(())
    }

    pub(super) fn verify_private_file(path: &Path) -> Result<()> {
        let parent = path.parent().context("私有文件路径无效")?;
        let name = name_cstring(path)?;
        let dir_fd = open_dir_nofollow(parent)?;
        let ctx = verify_dir_fd(parent, dir_fd.as_raw_fd())?;
        let file_fd = openat_file_nofollow(dir_fd.as_raw_fd(), &name, libc::O_RDONLY)
            .map_err(|err| map_openat_err(path, err))?;
        verify_file_fd(path, file_fd.as_raw_fd(), ctx)
    }

    pub(super) fn read_verified_private_file(path: &Path) -> Result<Vec<u8>> {
        let parent = path.parent().context("私有文件路径无效")?;
        let name = name_cstring(path)?;
        let dir_fd = open_dir_nofollow(parent)?;
        let ctx = verify_dir_fd(parent, dir_fd.as_raw_fd())?;
        let file_fd = openat_file_nofollow(dir_fd.as_raw_fd(), &name, libc::O_RDONLY)
            .map_err(|err| map_openat_err(path, err))?;
        verify_file_fd(path, file_fd.as_raw_fd(), ctx)?;
        let mut file = File::from(file_fd);
        let mut buf = Vec::new();
        file.read_to_end(&mut buf)
            .with_context(|| format!("读取私有文件失败: {}", path.display()))?;
        Ok(buf)
    }

    pub(super) fn tighten_new_file(path: &Path, state_dir: &Path) -> Result<()> {
        let name = name_cstring(path)?;
        let dir_fd = open_dir_nofollow(state_dir)?;
        let dir_entry = fstat_entry(dir_fd.as_raw_fd())?;
        let ctx = build_context(state_dir, Some(dir_entry.uid));
        let file_fd = openat_file_nofollow(dir_fd.as_raw_fd(), &name, libc::O_RDONLY)
            .map_err(|err| map_openat_err(path, err))?;
        fchmod_checked(file_fd.as_raw_fd(), 0o600, path)?;
        fchown_to_service_if_root(file_fd.as_raw_fd(), ctx, path)?;
        verify_file_fd(path, file_fd.as_raw_fd(), ctx)
    }

    pub(super) fn write_private_file_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
        let parent = path.parent().context("私有文件路径无效")?;
        let target_name = name_cstring(path)?;

        // Ensure parent dir exists and verify/tighten it via fd.
        if fs::symlink_metadata(parent).is_err() {
            fs::create_dir_all(parent)
                .with_context(|| format!("创建状态目录失败: {}", parent.display()))?;
        }
        let dir_fd = open_dir_nofollow(parent)?;
        let ctx = match openat_file_nofollow(dir_fd.as_raw_fd(), &target_name, libc::O_RDONLY) {
            Ok(existing_fd) => {
                // Existing target file: verify parent dir AND existing file strictly (never silently
                // overwrite an insecure 0644/symlink file).
                let ctx = verify_dir_fd(parent, dir_fd.as_raw_fd())?;
                verify_file_fd(path, existing_fd.as_raw_fd(), ctx)?;
                ctx
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                // Target absent: tighten parent dir to 0700 (covers `--no-service` first write).
                let entry = fstat_entry(dir_fd.as_raw_fd())?;
                let ctx = build_context(parent, Some(entry.uid));
                if (entry.mode & 0o777) != 0o700 {
                    fchmod_checked(dir_fd.as_raw_fd(), 0o700, parent)?;
                }
                fchown_to_service_if_root(dir_fd.as_raw_fd(), ctx, parent)?;
                verify_dir_fd(parent, dir_fd.as_raw_fd())?
            }
            Err(err) => return Err(map_openat_err(path, err)),
        };

        let tmp_str = format!(
            ".{}.tmp-{}",
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("private"),
            uuid::Uuid::new_v4()
        );
        let tmp_name = CString::new(tmp_str.as_bytes()).context("临时文件名无效")?;
        let tmp_fd = openat_file_nofollow(
            dir_fd.as_raw_fd(),
            &tmp_name,
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL,
        )
        .context("创建临时私有文件失败")?;

        let cleanup_tmp = |dfd: RawFd, name: &CString| {
            // SAFETY: Best-effort cleanup of temp file inside verified dir fd.
            let _ = unsafe { libc::unlinkat(dfd, name.as_ptr(), 0) };
        };

        let prepare_res = (|| -> Result<()> {
            fchmod_checked(tmp_fd.as_raw_fd(), 0o600, path)?;
            fchown_to_service_if_root(tmp_fd.as_raw_fd(), ctx, path)?;
            verify_file_fd(path, tmp_fd.as_raw_fd(), ctx)?;
            let mut file = File::from(tmp_fd);
            file.write_all(bytes).context("写入临时私有文件失败")?;
            file.sync_all().context("刷新临时私有文件失败")?;
            Ok(())
        })();
        if let Err(err) = prepare_res {
            cleanup_tmp(dir_fd.as_raw_fd(), &tmp_name);
            return Err(err);
        }

        // SAFETY: Both descriptors and NUL-terminated names are valid within the same verified dir.
        if unsafe {
            libc::renameat(
                dir_fd.as_raw_fd(),
                tmp_name.as_ptr(),
                dir_fd.as_raw_fd(),
                target_name.as_ptr(),
            )
        } != 0
        {
            let err = std::io::Error::last_os_error();
            cleanup_tmp(dir_fd.as_raw_fd(), &tmp_name);
            return Err(err).context("替换私有文件失败");
        }
        fsync_fd(dir_fd.as_raw_fd());

        let post_fd = openat_file_nofollow(dir_fd.as_raw_fd(), &target_name, libc::O_RDONLY)
            .map_err(|err| map_openat_err(path, err))?;
        verify_file_fd(path, post_fd.as_raw_fd(), ctx)?;
        Ok(())
    }

    pub(super) fn remove_verified_private_file(path: &Path) -> Result<bool> {
        let parent = path.parent().context("私有文件路径无效")?;
        if fs::symlink_metadata(parent).is_err() {
            return Ok(false);
        }
        let name = name_cstring(path)?;
        let dir_fd = open_dir_nofollow(parent)?;
        let ctx = verify_dir_fd(parent, dir_fd.as_raw_fd())?;
        let file_fd = match openat_file_nofollow(dir_fd.as_raw_fd(), &name, libc::O_RDONLY) {
            Ok(fd) => fd,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(err) => return Err(map_openat_err(path, err)),
        };
        verify_file_fd(path, file_fd.as_raw_fd(), ctx)?;
        drop(file_fd);
        // SAFETY: Verified dir fd and NUL-terminated filename.
        if unsafe { libc::unlinkat(dir_fd.as_raw_fd(), name.as_ptr(), 0) } != 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::NotFound {
                return Ok(false);
            }
            return Err(err).with_context(|| format!("删除私有文件失败: {}", path.display()));
        }
        fsync_fd(dir_fd.as_raw_fd());
        Ok(true)
    }

    fn map_openat_err(path: &Path, err: std::io::Error) -> anyhow::Error {
        if err.raw_os_error() == Some(libc::ELOOP) {
            anyhow::anyhow!("文件拒绝符号链接: {}", path.display())
        } else {
            anyhow::Error::new(err).context(format!("打开私有文件失败: {}", path.display()))
        }
    }
}

pub(super) fn ensure_private_dir_unix(dir: &Path) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        linux_fd::ensure_private_dir(dir)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let meta = fs::symlink_metadata(dir)
            .with_context(|| format!("读取状态目录属性失败: {}", dir.display()))?;
        let ctx = build_context(dir, Some(meta.uid()));
        if (meta.permissions().mode() & 0o777) != 0o700 {
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
                .with_context(|| format!("设置状态目录权限 0700 失败: {}", dir.display()))?;
        }
        let verified = fs::symlink_metadata(dir)
            .with_context(|| format!("复核状态目录属性失败: {}", dir.display()))?;
        if let Err(reason) =
            verify_unix_private_entry(meta_to_entry(&verified), PrivateTargetKind::Directory, ctx)
        {
            bail!("状态目录{reason}，请设为 0700");
        }
        Ok(())
    }
}

pub(super) fn verify_private_file_unix(path: &Path) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        linux_fd::verify_private_file(path)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let parent = path.parent().context("私有文件路径无效")?;
        let parent_meta = fs::symlink_metadata(parent).context("读取状态目录属性失败")?;
        let file_meta = fs::symlink_metadata(path).context("读取私有文件属性失败")?;
        let ctx = build_context(parent, Some(parent_meta.uid()));
        if let Err(reason) = verify_unix_private_entry(
            meta_to_entry(&parent_meta),
            PrivateTargetKind::Directory,
            ctx,
        ) {
            bail!("状态目录{reason}，请设为 0700");
        }
        if let Err(reason) =
            verify_unix_private_entry(meta_to_entry(&file_meta), PrivateTargetKind::File, ctx)
        {
            bail!("文件{reason}，请设为 0600");
        }
        Ok(())
    }
}

pub(super) fn read_verified_private_file_unix(path: &Path) -> Result<Vec<u8>> {
    #[cfg(target_os = "linux")]
    {
        linux_fd::read_verified_private_file(path)
    }
    #[cfg(not(target_os = "linux"))]
    {
        verify_private_file_unix(path)?;
        let mut buf = Vec::new();
        File::open(path)?.read_to_end(&mut buf)?;
        Ok(buf)
    }
}

pub(super) fn tighten_new_file_unix(path: &Path, state_dir: &Path) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        linux_fd::tighten_new_file(path, state_dir)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let dir_uid = fs::symlink_metadata(state_dir).ok().map(|m| m.uid());
        let ctx = build_context(state_dir, dir_uid);
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .with_context(|| format!("设置文件权限 0600 失败: {}", path.display()))?;
        let meta = fs::symlink_metadata(path)
            .with_context(|| format!("复核私有文件属性失败: {}", path.display()))?;
        if let Err(reason) =
            verify_unix_private_entry(meta_to_entry(&meta), PrivateTargetKind::File, ctx)
        {
            bail!("文件{reason}，请设为 0600");
        }
        Ok(())
    }
}

pub(super) fn write_private_file_atomic_unix(path: &Path, bytes: &[u8]) -> Result<()> {
    #[cfg(target_os = "linux")]
    {
        linux_fd::write_private_file_atomic(path, bytes)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let parent = path.parent().context("私有文件路径无效")?;
        if fs::symlink_metadata(path).is_ok() {
            verify_private_file_unix(path)?;
        } else {
            ensure_private_dir_unix(parent)?;
        }
        let tmp = parent.join(format!(".private.tmp-{}", uuid::Uuid::new_v4()));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
        let mut file = opts.open(&tmp).context("创建私有文件失败")?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        tighten_new_file_unix(&tmp, parent)?;
        fs::rename(&tmp, path).context("替换私有文件失败")?;
        verify_private_file_unix(path)
    }
}

pub(super) fn remove_verified_private_file_unix(path: &Path) -> Result<bool> {
    #[cfg(target_os = "linux")]
    {
        linux_fd::remove_verified_private_file(path)
    }
    #[cfg(not(target_os = "linux"))]
    {
        if fs::symlink_metadata(path).is_err() {
            return Ok(false);
        }
        verify_private_file_unix(path)?;
        fs::remove_file(path)?;
        Ok(true)
    }
}
