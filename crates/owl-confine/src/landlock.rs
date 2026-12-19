//! Landlock, where the namespaces are refused: every file-system right the
//! kernel knows is handled, only reading allowed beneath the named
//! folders; TCP and UDP handled with no port allowed, abstract Unix
//! sockets and signals scoped, as far as the kernel's ABI goes. From the
//! kernel's `linux/landlock.h`; no crate (none knew ABI 9's right yet).

use std::fs::OpenOptions;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;

const CREATE_RULESET_VERSION: libc::c_uint = 1 << 0;
const RULE_PATH_BENEATH: libc::c_uint = 1;

const ACCESS_FS_READ_FILE: u64 = 1 << 2;
const ACCESS_FS_READ_DIR: u64 = 1 << 3;

#[repr(C)]
struct RulesetAttr {
    handled_access_fs: u64,
    handled_access_net: u64,
    scoped: u64,
}

#[repr(C, packed)]
struct PathBeneathAttr {
    allowed_access: u64,
    parent_fd: i32,
}

/// The file-system rights of ABI `abi`: EXECUTE to MAKE_SYM (1), REFER
/// (2), TRUNCATE (3), IOCTL_DEV (5), RESOLVE_UNIX (9).
fn handled_fs(abi: u32) -> u64 {
    let mut rights = (1 << 13) - 1;
    for (since, right) in [(2, 13), (3, 14), (5, 15), (9, 16)] {
        if abi >= since {
            rights |= 1 << right;
        }
    }
    rights
}

/// TCP's bind and connect (4), UDP's (10).
fn handled_net(abi: u32) -> u64 {
    match abi {
        10.. => 0b1111,
        4.. => 0b0011,
        _ => 0,
    }
}

/// Abstract Unix sockets and signals (6).
fn scoped(abi: u32) -> u64 {
    if abi >= 6 { 0b11 } else { 0 }
}

/// Restricts the calling process; its ABI version.
pub(crate) fn restrict(read_only: &[&str]) -> io::Result<u32> {
    // SAFETY: the version query passes no struct (null, size 0).
    let abi = unsafe {
        libc::syscall(
            libc::SYS_landlock_create_ruleset,
            std::ptr::null::<RulesetAttr>(),
            0usize,
            CREATE_RULESET_VERSION,
        )
    };
    if abi < 1 {
        return Err(io::Error::last_os_error());
    }
    let abi = abi as u32;
    let attr = RulesetAttr {
        handled_access_fs: handled_fs(abi),
        handled_access_net: handled_net(abi),
        scoped: scoped(abi),
    };
    // SAFETY: the struct lives through the call and its size is given;
    // a kernel that knows a shorter one accepts the zeroes past it.
    let fd = unsafe {
        libc::syscall(
            libc::SYS_landlock_create_ruleset,
            &attr,
            size_of::<RulesetAttr>(),
            0 as libc::c_uint,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a file descriptor the kernel just opened for this process,
    // owned by nothing else.
    let ruleset = unsafe { OwnedFd::from_raw_fd(fd as i32) };
    for path in read_only {
        // What the system does not have is left out; a file has no
        // folder's right.
        let Ok(folder) = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_PATH | libc::O_CLOEXEC)
            .open(path)
        else {
            continue;
        };
        let is_dir = folder.metadata().is_ok_and(|m| m.is_dir());
        let rule = PathBeneathAttr {
            allowed_access: if is_dir {
                ACCESS_FS_READ_FILE | ACCESS_FS_READ_DIR
            } else {
                ACCESS_FS_READ_FILE
            },
            parent_fd: folder.as_raw_fd(),
        };
        // SAFETY: the rule lives through the call; both descriptors are
        // open.
        let added = unsafe {
            libc::syscall(
                libc::SYS_landlock_add_rule,
                ruleset.as_raw_fd(),
                RULE_PATH_BENEATH,
                &rule,
                0 as libc::c_uint,
            )
        };
        if added < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    // SAFETY: an open ruleset descriptor, no pointer.
    let restricted = unsafe {
        libc::syscall(
            libc::SYS_landlock_restrict_self,
            ruleset.as_raw_fd(),
            0 as libc::c_uint,
        )
    };
    if restricted < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(abi)
}
