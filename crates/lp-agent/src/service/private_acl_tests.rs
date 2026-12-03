//! Cross-platform unit tests for Windows exact DACL verification/repair and Unix mode/owner
//! verification (`private_acl`).

use super::*;
use std::{collections::HashMap, path::PathBuf, sync::Mutex};

fn exact_windows_snapshot(
    kind: PrivateTargetKind,
    owner: WindowsSidKind,
) -> WindowsSecuritySnapshot {
    let flags = match kind {
        PrivateTargetKind::Directory => WIN_DIR_INHERIT_FLAGS,
        PrivateTargetKind::File => 0,
    };
    WindowsSecuritySnapshot {
        owner,
        dacl_present: true,
        dacl_protected: true,
        aces: vec![
            WindowsAceEntry {
                ace_type: WindowsAceType::AccessAllowed,
                sid: WindowsSidKind::LocalSystem,
                mask: WIN_FILE_ALL_ACCESS,
                flags,
            },
            WindowsAceEntry {
                ace_type: WindowsAceType::AccessAllowed,
                sid: WindowsSidKind::BuiltinAdmins,
                mask: WIN_FILE_ALL_ACCESS,
                flags,
            },
        ],
    }
}

struct MockWindowsAclOps {
    snaps: Mutex<HashMap<PathBuf, WindowsSecuritySnapshot>>,
    fail_replace: bool,
    leave_broken_after_replace: bool,
    replace_calls: Mutex<Vec<(PathBuf, PrivateTargetKind)>>,
}

impl MockWindowsAclOps {
    fn new(entries: impl IntoIterator<Item = (PathBuf, WindowsSecuritySnapshot)>) -> Self {
        Self {
            snaps: Mutex::new(entries.into_iter().collect()),
            fail_replace: false,
            leave_broken_after_replace: false,
            replace_calls: Mutex::new(Vec::new()),
        }
    }
}

impl WindowsAclOps for MockWindowsAclOps {
    fn inspect(&self, path: &Path) -> Result<WindowsSecuritySnapshot> {
        self.snaps
            .lock()
            .unwrap()
            .get(path)
            .cloned()
            .context("path not found in mock ACL table")
    }

    fn replace_exact_acl(&self, path: &Path, kind: PrivateTargetKind) -> Result<()> {
        self.replace_calls
            .lock()
            .unwrap()
            .push((path.to_path_buf(), kind));
        if self.fail_replace {
            bail!("mock access denied");
        }
        if !self.leave_broken_after_replace {
            self.snaps.lock().unwrap().insert(
                path.to_path_buf(),
                exact_windows_snapshot(kind, WindowsSidKind::BuiltinAdmins),
            );
        }
        Ok(())
    }
}

#[test]
fn windows_acl_verifier_accepts_only_exact_two_ace_protected_dacl() {
    let good_dir =
        exact_windows_snapshot(PrivateTargetKind::Directory, WindowsSidKind::LocalSystem);
    assert!(verify_windows_security_snapshot(&good_dir, PrivateTargetKind::Directory).is_ok());

    let good_file = exact_windows_snapshot(PrivateTargetKind::File, WindowsSidKind::BuiltinAdmins);
    assert!(verify_windows_security_snapshot(&good_file, PrivateTargetKind::File).is_ok());

    // Extra explicit ACE for a non-admin principal (what `icacls /grant:r` failed to remove).
    let mut with_extra_user = good_dir.clone();
    with_extra_user.aces.push(WindowsAceEntry {
        ace_type: WindowsAceType::AccessAllowed,
        sid: WindowsSidKind::Other,
        mask: WIN_FILE_ALL_ACCESS,
        flags: WIN_DIR_INHERIT_FLAGS,
    });
    assert_eq!(
        verify_windows_security_snapshot(&with_extra_user, PrivateTargetKind::Directory),
        Err(WindowsAclViolation::WrongAceCount(3))
    );

    // Exactly 2 ACEs, but one belongs to Users/Everyone instead of Admins.
    let mut wrong_principal = good_file.clone();
    wrong_principal.aces[1].sid = WindowsSidKind::Other;
    assert_eq!(
        verify_windows_security_snapshot(&wrong_principal, PrivateTargetKind::File),
        Err(WindowsAclViolation::UnexpectedPrincipal)
    );

    // Inheritance still enabled (not protected) or inherited ACE present.
    let mut unprotected = good_dir.clone();
    unprotected.dacl_protected = false;
    assert_eq!(
        verify_windows_security_snapshot(&unprotected, PrivateTargetKind::Directory),
        Err(WindowsAclViolation::DaclNotProtected)
    );

    let mut inherited_ace = good_file.clone();
    inherited_ace.aces[0].flags = WIN_INHERITED_ACE;
    assert_eq!(
        verify_windows_security_snapshot(&inherited_ace, PrivateTargetKind::File),
        Err(WindowsAclViolation::InheritedAcePresent)
    );

    // Owner is a non-admin local user.
    let mut bad_owner = good_file.clone();
    bad_owner.owner = WindowsSidKind::Other;
    assert_eq!(
        verify_windows_security_snapshot(&bad_owner, PrivateTargetKind::File),
        Err(WindowsAclViolation::InvalidOwner)
    );

    // Missing (NULL) DACL grants Everyone full control -> must fail.
    let mut null_dacl = good_dir.clone();
    null_dacl.dacl_present = false;
    assert_eq!(
        verify_windows_security_snapshot(&null_dacl, PrivateTargetKind::Directory),
        Err(WindowsAclViolation::MissingDacl)
    );

    // Duplicate SYSTEM ACE without Administrators -> must fail.
    let mut dup_system = good_file.clone();
    dup_system.aces[1].sid = WindowsSidKind::LocalSystem;
    assert_eq!(
        verify_windows_security_snapshot(&dup_system, PrivateTargetKind::File),
        Err(WindowsAclViolation::MissingRequiredPrincipal)
    );

    // Deny ACE or non-full-control mask -> must fail.
    let mut deny_ace = good_file.clone();
    deny_ace.aces[0].ace_type = WindowsAceType::Other(1);
    assert_eq!(
        verify_windows_security_snapshot(&deny_ace, PrivateTargetKind::File),
        Err(WindowsAclViolation::UnexpectedAceType(1))
    );

    let mut read_only_mask = good_file;
    read_only_mask.aces[1].mask = 0x0012_0089;
    assert_eq!(
        verify_windows_security_snapshot(&read_only_mask, PrivateTargetKind::File),
        Err(WindowsAclViolation::WrongAccessMask(0x0012_0089))
    );
}

#[test]
fn windows_acl_repair_replaces_wide_existing_dir_and_rejects_unfixable_paths() {
    let dir = PathBuf::from(r"C:\ProgramData\lp-agent");
    let mut wide_dir = exact_windows_snapshot(PrivateTargetKind::Directory, WindowsSidKind::Other);
    wide_dir.dacl_protected = false;
    wide_dir.aces.push(WindowsAceEntry {
        ace_type: WindowsAceType::AccessAllowed,
        sid: WindowsSidKind::Other,
        mask: WIN_FILE_ALL_ACCESS,
        flags: WIN_DIR_INHERIT_FLAGS,
    });

    // 1. Pre-existing wider directory gets repaired by full replacement and then re-verified.
    let ops = MockWindowsAclOps::new([(dir.clone(), wide_dir.clone())]);
    ensure_windows_private_acl_with(&ops, &dir, PrivateTargetKind::Directory).unwrap();
    assert_eq!(
        *ops.replace_calls.lock().unwrap(),
        vec![(dir.clone(), PrivateTargetKind::Directory)]
    );
    // Second check sees compliant DACL and performs no redundant replacement.
    ensure_windows_private_acl_with(&ops, &dir, PrivateTargetKind::Directory).unwrap();
    assert_eq!(ops.replace_calls.lock().unwrap().len(), 1);

    // 2. Unfixable permission (e.g. non-admin user) must reject instead of continuing.
    let mut unfixable = MockWindowsAclOps::new([(dir.clone(), wide_dir.clone())]);
    unfixable.fail_replace = true;
    let err = ensure_windows_private_acl_with(&unfixable, &dir, PrivateTargetKind::Directory)
        .unwrap_err();
    assert!(err.to_string().contains("权限不安全"), "err={err}");

    // 3. Replacement returns Ok but post-check still sees non-compliant ACL -> must reject.
    let mut silent_noop = MockWindowsAclOps::new([(dir.clone(), wide_dir)]);
    silent_noop.leave_broken_after_replace = true;
    let err = ensure_windows_private_acl_with(&silent_noop, &dir, PrivateTargetKind::Directory)
        .unwrap_err();
    assert!(err.to_string().contains("权限不安全"), "err={err}");
}

#[test]
fn unix_verifier_enforces_mode_symlink_and_service_ownership() {
    let svc_ctx = UnixOwnershipContext {
        current_euid: 998,
        service_uid: Some(998),
        service_gid: Some(7),
        is_service_state_dir: true,
    };
    let good_dir = UnixEntryMeta {
        is_symlink: false,
        is_dir: true,
        is_file: false,
        mode: 0o040700,
        uid: 998,
    };
    assert!(verify_unix_private_entry(good_dir, PrivateTargetKind::Directory, svc_ctx).is_ok());

    let root_owned_file = UnixEntryMeta {
        is_symlink: false,
        is_dir: false,
        is_file: true,
        mode: 0o100600,
        uid: 0,
    };
    // Service process (uid=998) rejects root-owned secret/selection files!
    assert_eq!(
        verify_unix_private_entry(root_owned_file, PrivateTargetKind::File, svc_ctx),
        Err(UnixPermViolation::InvalidOwner { actual_uid: 0 })
    );

    // Root running setup on service dir accepts root or service_uid, rejects arbitrary uid=1000.
    let root_ctx = UnixOwnershipContext {
        current_euid: 0,
        service_uid: Some(998),
        service_gid: Some(7),
        is_service_state_dir: true,
    };
    assert!(verify_unix_private_entry(root_owned_file, PrivateTargetKind::File, root_ctx).is_ok());
    let foreign_file = UnixEntryMeta {
        uid: 1000,
        ..root_owned_file
    };
    assert_eq!(
        verify_unix_private_entry(foreign_file, PrivateTargetKind::File, root_ctx),
        Err(UnixPermViolation::InvalidOwner { actual_uid: 1000 })
    );

    // Overly wide modes (`0755` dir, `0666`/`0644` file) and symlinks are always rejected.
    let wide_dir = UnixEntryMeta {
        mode: 0o040755,
        ..good_dir
    };
    assert_eq!(
        verify_unix_private_entry(wide_dir, PrivateTargetKind::Directory, svc_ctx),
        Err(UnixPermViolation::ModeTooWide(0o755))
    );
    let wide_file = UnixEntryMeta {
        is_symlink: false,
        is_dir: false,
        is_file: true,
        mode: 0o100666,
        uid: 998,
    };
    assert_eq!(
        verify_unix_private_entry(wide_file, PrivateTargetKind::File, svc_ctx),
        Err(UnixPermViolation::ModeTooWide(0o666))
    );
    let link = UnixEntryMeta {
        is_symlink: true,
        ..wide_file
    };
    assert_eq!(
        verify_unix_private_entry(link, PrivateTargetKind::File, svc_ctx),
        Err(UnixPermViolation::SymlinkRejected)
    );

    // `/etc/passwd` and `/etc/group` parsers.
    let passwd =
        "root:x:0:0:root:/root:/bin/bash\nlp-agent:x:998:7::/nonexistent:/usr/sbin/nologin\n";
    assert_eq!(parse_passwd_uid(passwd, "lp-agent"), Some(998));
    assert_eq!(parse_passwd_uid(passwd, "missing"), None);
    let group = "root:x:0:\nlp:x:7:lp-agent\n";
    assert_eq!(parse_group_gid(group, "lp"), Some(7));
    assert_eq!(parse_group_gid(group, "missing"), None);
}

#[test]
fn b7_ancestor_reparse_verifier_walks_all_ancestors_and_stops_on_reparse_point() {
    let target = Path::new("/var/lib/lp-agent/wifi_secrets.json");
    let ancestors = ancestor_paths_to_check(target);
    assert_eq!(
        ancestors,
        vec![
            PathBuf::from("/var"),
            PathBuf::from("/var/lib"),
            PathBuf::from("/var/lib/lp-agent"),
        ]
    );

    let mut visited = Vec::new();
    let err = verify_ancestors_no_reparse_with(target, |p| {
        visited.push(p.to_path_buf());
        if p == Path::new("/var/lib") {
            bail!("reparse point detected: {}", p.display());
        }
        Ok(())
    })
    .unwrap_err();
    assert!(err.to_string().contains("reparse point"));
    assert_eq!(
        visited,
        vec![PathBuf::from("/var"), PathBuf::from("/var/lib")],
        "must stop at the first reparse-point ancestor"
    );
}

#[cfg(unix)]
#[test]
fn b7_unix_handle_read_and_remove_reject_symlinks_and_wide_mode_without_deleting() {
    use std::os::unix::fs::PermissionsExt;

    let dir = std::env::temp_dir().join(format!("lp-agent-b7-acl-{}", uuid::Uuid::new_v4()));
    ensure_private_state_dir(&dir).unwrap();
    let file = dir.join("secret.json");
    write_private_file_atomic(&file, br#"{"ok":true}"#).unwrap();

    // Valid 0600 file reads via handle cleanly.
    assert_eq!(
        read_verified_private_file(&file).unwrap(),
        br#"{"ok":true}"#
    );

    // 0644 file is rejected for both handle-read and handle-remove, and NOT deleted.
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(read_verified_private_file(&file).is_err());
    assert!(remove_verified_private_file(&file).is_err());
    assert!(
        file.exists(),
        "0644 file must remain intact on rejected delete"
    );

    // Symlink in private directory is rejected for both handle-read and handle-remove, and NOT deleted.
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    let link = dir.join("link.json");
    std::os::unix::fs::symlink(&file, &link).unwrap();
    assert!(read_verified_private_file(&link).is_err());
    assert!(remove_verified_private_file(&link).is_err());
    assert!(
        fs::symlink_metadata(&link).is_ok(),
        "symlink must not be unlinked"
    );

    // Valid 0600 file deletes cleanly via unlinkat and returns Ok(true), then Ok(false).
    assert!(remove_verified_private_file(&file).unwrap());
    assert!(!file.exists());
    assert!(!remove_verified_private_file(&file).unwrap());

    let _ = fs::remove_dir_all(&dir);
}
