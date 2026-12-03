//! Platform credential protection (Windows DPAPI / Unix `0600`), volatile zeroization, and
//! atomic private-file I/O helpers for [`crate::wifi::secrets::WifiSecretStore`].

use crate::service::private_acl;
use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{Ordering, compiler_fence},
};

#[cfg(windows)]
const STORAGE_SCHEME_DPAPI: &str = "dpapi_local_machine";
#[cfg(not(windows))]
const STORAGE_SCHEME_UNIX_0600: &str = "plain_mode_0600";

/// Volatile-zeroed byte buffer used for intermediate plaintext/serialized credential bytes.
pub(super) struct ZeroizingBytes(Vec<u8>);

impl ZeroizingBytes {
    pub(super) fn new(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    pub(super) fn as_slice(&self) -> &[u8] {
        &self.0
    }
}

impl Drop for ZeroizingBytes {
    fn drop(&mut self) {
        zero_bytes(&mut self.0);
    }
}

pub(super) fn zero_bytes(bytes: &mut [u8]) {
    for byte in bytes.iter_mut() {
        // SAFETY: `byte` is a valid mutable reference to an initialized `u8`.
        unsafe {
            std::ptr::write_volatile(byte, 0);
        }
    }
    compiler_fence(Ordering::SeqCst);
}

#[cfg(not(windows))]
pub(super) fn protect_passphrase(plaintext: &[u8]) -> Result<(&'static str, String)> {
    Ok((STORAGE_SCHEME_UNIX_0600, BASE64.encode(plaintext)))
}

#[cfg(not(windows))]
pub(super) fn unprotect_passphrase(scheme: &str, ciphertext_b64: &str) -> Result<ZeroizingBytes> {
    ensure!(
        scheme == STORAGE_SCHEME_UNIX_0600,
        "不支持的无线直连凭据保护格式: {scheme}"
    );
    let raw = BASE64
        .decode(ciphertext_b64.trim())
        .context("解码无线直连凭据失败")?;
    Ok(ZeroizingBytes::new(raw))
}

#[cfg(windows)]
mod dpapi {
    use super::*;
    use anyhow::bail;
    use windows_sys::Win32::{
        Foundation::{GetLastError, LocalFree},
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_LOCAL_MACHINE, CRYPTPROTECT_UI_FORBIDDEN,
            CryptProtectData, CryptUnprotectData,
        },
    };

    const ENTROPY_TAG: &[u8] = b"lp-agent-wifi-direct-v1";

    pub(super) fn protect(plaintext: &[u8]) -> Result<(&'static str, String)> {
        let len = u32::try_from(plaintext.len()).context("凭据长度超出限制")?;
        let mut input = ZeroizingBytes::new(plaintext.to_vec());
        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: len,
            pbData: input.0.as_mut_ptr(),
        };
        let mut entropy = ENTROPY_TAG.to_vec();
        let entropy_blob = CRYPT_INTEGER_BLOB {
            cbData: entropy.len() as u32,
            pbData: entropy.as_mut_ptr(),
        };
        let mut out_blob = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        };

        // SAFETY: All pointers reference valid buffers for the duration of the FFI call.
        // Local-machine DPAPI allows credentials saved by an Administrator during `lp-agent setup`
        // to be read by the `LocalSystem` background service while the directory ACL restricts
        // access exclusively to SYSTEM and Administrators.
        let ok = unsafe {
            CryptProtectData(
                &in_blob,
                std::ptr::null(),
                &entropy_blob,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_LOCAL_MACHINE | CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 {
            let code = unsafe { GetLastError() };
            bail!("Windows DPAPI 加密无线直连凭据失败 (code={code})");
        }
        // SAFETY: On success `out_blob` owns `cbData` bytes allocated via `LocalAlloc`.
        let encoded = unsafe {
            let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
            let b64 = BASE64.encode(slice);
            LocalFree(out_blob.pbData.cast());
            b64
        };
        Ok((STORAGE_SCHEME_DPAPI, encoded))
    }

    pub(super) fn unprotect(scheme: &str, ciphertext_b64: &str) -> Result<ZeroizingBytes> {
        ensure!(
            scheme == STORAGE_SCHEME_DPAPI,
            "不支持的无线直连凭据保护格式: {scheme}"
        );
        let mut cipher = BASE64
            .decode(ciphertext_b64.trim())
            .context("解码无线直连加密凭据失败")?;
        let len = u32::try_from(cipher.len()).context("加密凭据长度超出限制")?;
        let in_blob = CRYPT_INTEGER_BLOB {
            cbData: len,
            pbData: cipher.as_mut_ptr(),
        };
        let mut entropy = ENTROPY_TAG.to_vec();
        let entropy_blob = CRYPT_INTEGER_BLOB {
            cbData: entropy.len() as u32,
            pbData: entropy.as_mut_ptr(),
        };
        let mut out_blob = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        };

        // SAFETY: All pointers reference valid buffers for the duration of the FFI call.
        let ok = unsafe {
            CryptUnprotectData(
                &in_blob,
                std::ptr::null_mut(),
                &entropy_blob,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out_blob,
            )
        };
        if ok == 0 {
            let code = unsafe { GetLastError() };
            bail!("Windows DPAPI 解密无线直连凭据失败 (code={code})");
        }
        // SAFETY: On success `out_blob` owns `cbData` bytes allocated via `LocalAlloc`.
        // Copy into `ZeroizingBytes`, zero the OS buffer, then free it via `LocalFree`.
        let plain = unsafe {
            let slice = std::slice::from_raw_parts_mut(out_blob.pbData, out_blob.cbData as usize);
            let copy = slice.to_vec();
            zero_bytes(slice);
            LocalFree(out_blob.pbData.cast());
            copy
        };
        Ok(ZeroizingBytes::new(plain))
    }
}

#[cfg(windows)]
pub(super) fn protect_passphrase(plaintext: &[u8]) -> Result<(&'static str, String)> {
    dpapi::protect(plaintext)
}

#[cfg(windows)]
pub(super) fn unprotect_passphrase(scheme: &str, ciphertext_b64: &str) -> Result<ZeroizingBytes> {
    dpapi::unprotect(scheme, ciphertext_b64)
}

pub(super) fn write_private_secret_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    private_acl::write_private_file_atomic(path, bytes)
}

pub(super) fn read_verified_private_secret_file(path: &Path) -> Result<ZeroizingBytes> {
    let raw = private_acl::read_verified_private_file(path)?;
    Ok(ZeroizingBytes::new(raw))
}

pub(super) fn remove_verified_private_secret_file(path: &Path) -> Result<bool> {
    private_acl::remove_verified_private_file(path)
}

/// Renames a corrupt `wifi_secrets.json` aside with a Unix timestamp suffix in the same private
/// directory, preserving its original file permissions/ACLs without relaxing access controls.
pub(super) fn quarantine_corrupt_secret_file(path: &Path) -> Result<PathBuf> {
    let parent = path.parent().context("无线直连凭据文件路径无效")?;
    let base_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("wifi_secrets.json");
    let ts = crate::state::unix_now();
    let mut candidate = parent.join(format!("{base_name}.corrupt.{ts}"));
    if fs::symlink_metadata(&candidate).is_ok() {
        for seq in 1u32..=1000 {
            let next = parent.join(format!("{base_name}.corrupt.{ts}-{seq}"));
            if fs::symlink_metadata(&next).is_err() {
                candidate = next;
                break;
            }
        }
        if fs::symlink_metadata(&candidate).is_ok() {
            candidate = parent.join(format!("{base_name}.corrupt.{ts}-{}", uuid::Uuid::new_v4()));
        }
    }
    fs::rename(path, &candidate)
        .with_context(|| format!("隔离损坏的无线直连凭据文件失败: {}", candidate.display()))?;
    Ok(candidate)
}
