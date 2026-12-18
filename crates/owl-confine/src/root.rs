//! The empty root: user, network and mount namespaces of the process's
//! own, a tmpfs made its root, the named folders bound read-only in it,
//! the old root detached, every capability dropped. Learnt from
//! bubblewrap's documentation and the kernel's manual pages (pivot_root(2)
//! gives the `pivot_root(".", ".")` step); no code copied.

use std::ffi::CString;
use std::io;
use std::path::Path;

/// Where the new root is built: a folder every system has, hidden in this
/// mount namespace only.
const STAGE: &str = "/tmp";

/// The tmpfs: a few folders, no file.
const STAGE_OPTIONS: &str = "mode=0755,size=64k,nr_inodes=64";

/// Read-only, and nothing on it runs or grants anything.
const SEALED: libc::c_ulong = libc::MS_REMOUNT
    | libc::MS_BIND
    | libc::MS_RDONLY
    | libc::MS_NOSUID
    | libc::MS_NODEV
    | libc::MS_NOEXEC;

pub(crate) fn enter(read_only: &[&str]) -> io::Result<()> {
    // SAFETY: plain system calls on the calling process, no pointer.
    let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
    // SAFETY: a system call on the calling process, no pointer passed.
    check(unsafe { libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNET | libc::CLONE_NEWNS) })?;
    // Its own ids inside: an ordinary user once the capabilities are gone.
    std::fs::write("/proc/self/setgroups", "deny")?;
    std::fs::write("/proc/self/uid_map", format!("{uid} {uid} 1"))?;
    std::fs::write("/proc/self/gid_map", format!("{gid} {gid} 1"))?;
    // Nothing done here reaches the parent's mounts.
    mount(None, "/", None, libc::MS_REC | libc::MS_PRIVATE, None)?;
    mount(
        Some("tmpfs"),
        STAGE,
        Some("tmpfs"),
        libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC,
        Some(STAGE_OPTIONS),
    )?;
    for path in read_only {
        // A folder the system does not have is left out; a file is not
        // what this binds.
        if !Path::new(path).is_dir() || !path.starts_with('/') {
            continue;
        }
        let target = format!("{STAGE}{path}");
        std::fs::create_dir_all(&target)?;
        mount(
            Some(path),
            &target,
            None,
            libc::MS_BIND | libc::MS_REC,
            None,
        )?;
        // The access-time flags are kept as they are: a remount that names
        // none keeps them (a namespace may not change locked ones).
        mount(None, &target, None, SEALED, None)?;
    }
    std::env::set_current_dir(STAGE)?;
    let here = c_path(".")?;
    // SAFETY: both pointers are the same valid C string, read by the
    // kernel during the call only.
    check(unsafe { libc::syscall(libc::SYS_pivot_root, here.as_ptr(), here.as_ptr()) } as i32)?;
    // The old root, stacked on the new one by that call, goes.
    // SAFETY: a valid C string, read during the call only.
    check(unsafe { libc::umount2(here.as_ptr(), libc::MNT_DETACH) })?;
    std::env::set_current_dir("/")?;
    mount(None, "/", None, SEALED, None)?;
    drop_capabilities()
}

/// No capability left in the namespace: nothing mounted or unmounted
/// again, the root stays as built.
fn drop_capabilities() -> io::Result<()> {
    #[repr(C)]
    struct Header {
        version: u32,
        pid: libc::c_int,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Data {
        effective: u32,
        permitted: u32,
        inheritable: u32,
    }
    // _LINUX_CAPABILITY_VERSION_3: two data structs, 64 capabilities.
    let header = Header {
        version: 0x2008_0522,
        pid: 0,
    };
    let data = [Data::default(); 2];
    // SAFETY: capset reads one header and the two data structs it is
    // given, which live through the call.
    check(unsafe { libc::syscall(libc::SYS_capset, &header, data.as_ptr()) } as i32)
}

fn mount(
    source: Option<&str>,
    target: &str,
    kind: Option<&str>,
    flags: libc::c_ulong,
    options: Option<&str>,
) -> io::Result<()> {
    let source = source.map(c_path).transpose()?;
    let target = c_path(target)?;
    let kind = kind.map(c_path).transpose()?;
    let options = options.map(c_path).transpose()?;
    let ptr = |s: &Option<CString>| s.as_ref().map_or(std::ptr::null(), |s| s.as_ptr());
    // SAFETY: each pointer is null or a valid C string that lives through
    // the call; the kernel reads them during the call only.
    check(unsafe {
        libc::mount(
            ptr(&source),
            target.as_ptr(),
            ptr(&kind),
            flags,
            ptr(&options).cast(),
        )
    })
}

fn c_path(path: &str) -> io::Result<CString> {
    CString::new(path).map_err(|_| io::ErrorKind::InvalidInput.into())
}

fn check(returned: libc::c_int) -> io::Result<()> {
    if returned < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
