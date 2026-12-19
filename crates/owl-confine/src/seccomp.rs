//! No socket: a seccomp filter answers `socket` and `socketpair` with
//! EPERM. The workers talk to their parent on pipes they were started
//! with; a socket of any family, Unix or network, is none of theirs. A
//! system call of another ABI (32-bit, x32) is refused whole.

use std::io;

/// The architecture seccomp reports for this build's system calls
/// (`AUDIT_ARCH_*`, linux/audit.h).
#[cfg(target_arch = "x86_64")]
const ARCH: u32 = 0xC000_003E;
#[cfg(target_arch = "aarch64")]
const ARCH: u32 = 0xC000_00B7;

/// x32's system calls carry this bit.
const X32: u32 = 0x4000_0000;

/// `struct seccomp_data`: the call's number, then its architecture.
const NR: u32 = 0;
const ARCH_OFFSET: u32 = 4;

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
pub(crate) fn no_sockets() -> io::Result<()> {
    let refuse = libc::SECCOMP_RET_ERRNO | (libc::EPERM as u32 & libc::SECCOMP_RET_DATA);
    let allow = libc::SECCOMP_RET_ALLOW;
    let load = |offset| statement(libc::BPF_LD | libc::BPF_W | libc::BPF_ABS, offset);
    let ret = |value| statement(libc::BPF_RET | libc::BPF_K, value);
    // A jump to the next statement when equal (or at least), past it when
    // not: the next is a refusal.
    let unless = |op, value| jump(libc::BPF_JMP | op | libc::BPF_K, value, 0, 1);
    let filter = [
        load(ARCH_OFFSET),
        jump(libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K, ARCH, 1, 0),
        ret(refuse),
        load(NR),
        unless(libc::BPF_JGE, X32),
        ret(refuse),
        unless(libc::BPF_JEQ, libc::SYS_socket as u32),
        ret(refuse),
        unless(libc::BPF_JEQ, libc::SYS_socketpair as u32),
        ret(refuse),
        ret(allow),
    ];
    let program = libc::sock_fprog {
        len: filter.len() as u16,
        filter: filter.as_ptr().cast_mut(),
    };
    // SAFETY: the program and its filter live through the call; the
    // kernel copies them. no_new_privs is set (lib.rs, `confine`).
    let set = unsafe {
        libc::prctl(
            libc::PR_SET_SECCOMP,
            libc::SECCOMP_MODE_FILTER,
            &program as *const libc::sock_fprog,
        )
    };
    if set != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Another architecture has no filter here yet: the sockets are left to
/// the namespaces or to Landlock's ABI 9.
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
pub(crate) fn no_sockets() -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

fn statement(code: u32, k: u32) -> libc::sock_filter {
    libc::sock_filter {
        code: code as u16,
        jt: 0,
        jf: 0,
        k,
    }
}

fn jump(code: u32, k: u32, jt: u8, jf: u8) -> libc::sock_filter {
    libc::sock_filter {
        code: code as u16,
        jt,
        jf,
        k,
    }
}
