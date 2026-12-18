//! The probe the workers' tests run: the worker confines itself as it does
//! to serve, then tries what a compromised one would, and says what
//! happened. It serves nothing and reads no input.
//!
//! WORKER --confinement-probe (namespaces|fallback) FILE SOCKET NAME
//!
//! One line each: `layer WORDS`, `read R` (FILE), `connect R` (the Unix
//! socket at SOCKET), `abstract R` (the abstract one named NAME), `socket
//! R` (a new TCP socket), `root ENTRIES` (what `/` holds, comma
//! separated); R is `ok` or `errno N`. The worker's own lines follow.

use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

use crate::{enter, enter_fallback};

/// The probe's first argument.
pub const PROBE: &str = "--confinement-probe";

/// Runs the probe on the arguments after [`PROBE`], with the worker's
/// `read_only` folders; `more` gives the worker's own lines, confined.
pub fn probe(
    mut args: impl Iterator<Item = String>,
    read_only: &[&str],
    more: impl FnOnce() -> Vec<String>,
) -> ExitCode {
    let (Some(how), Some(file), Some(socket), Some(name), None) = (
        args.next(),
        args.next(),
        args.next(),
        args.next(),
        args.next(),
    ) else {
        return ExitCode::from(2);
    };
    let layer = match how.as_str() {
        "namespaces" => enter(read_only),
        "fallback" => enter_fallback(read_only),
        _ => return ExitCode::from(2),
    };
    let mut lines = vec![
        format!("layer {}", layer.words()),
        format!("read {}", tried(std::fs::read(&file).map(drop))),
        format!("connect {}", tried(UnixStream::connect(&socket).map(drop))),
        format!("abstract {}", tried(connect_abstract(&name))),
        format!("socket {}", tried(tcp_socket())),
        format!("root {}", root()),
    ];
    lines.extend(more());
    let mut out = io::stdout().lock();
    let written = lines
        .iter()
        .try_for_each(|line| writeln!(out, "{line}"))
        .and_then(|()| out.flush());
    if written.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn tried(result: io::Result<()>) -> String {
    match result {
        Ok(()) => "ok".to_owned(),
        Err(error) => format!("errno {}", error.raw_os_error().unwrap_or(0)),
    }
}

#[cfg(target_os = "linux")]
fn connect_abstract(name: &str) -> io::Result<()> {
    use std::os::linux::net::SocketAddrExt;
    let address = std::os::unix::net::SocketAddr::from_abstract_name(name.as_bytes())?;
    UnixStream::connect_addr(&address).map(drop)
}

#[cfg(not(target_os = "linux"))]
fn connect_abstract(_name: &str) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// A socket of the network's, not connected anywhere: making one is
/// already refused.
fn tcp_socket() -> io::Result<()> {
    // SAFETY: a system call with constant arguments, no pointer; the
    // descriptor it may return is closed at once.
    let fd = unsafe { libc::socket(libc::AF_INET, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the descriptor just opened, owned by nothing else.
    unsafe {
        libc::close(fd);
    }
    Ok(())
}

fn root() -> String {
    match std::fs::read_dir("/") {
        Ok(entries) => {
            let mut names: Vec<String> = entries
                .filter_map(|e| Some(e.ok()?.file_name().to_string_lossy().into_owned()))
                .collect();
            names.sort();
            names.join(",")
        }
        Err(error) => format!("errno {}", error.raw_os_error().unwrap_or(0)),
    }
}
