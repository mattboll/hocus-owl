//! Children this program did not start. A program run in another's place
//! (`execve`: the background process after an upgrade, the window run
//! again in its own) keeps the PID, and with it the children of the one
//! before: a window, a reader, a browser. Nothing in the new program
//! holds them, so each that ends would stay a zombie until this process
//! ends (#232). They are found once, at the start, before this program
//! starts any of its own, and a thread of their own waits for them: the
//! event loop never blocks on one.

use std::io;
use std::os::fd::{AsFd, OwnedFd};

use rustix::event::{PollFd, PollFlags, poll};
use rustix::process::{Pid, PidfdFlags, WaitId, WaitIdOptions, pidfd_open, waitid};

/// The children of this process now, by their PID, read from `/proc`:
/// every process whose parent is this one.
pub fn inherited() -> Vec<u32> {
    let me = std::process::id();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<u32>().ok())
        .filter(|&pid| parent(pid) == Some(me))
        .collect()
}

/// A process's parent, from its `stat`: its name, in parentheses, may
/// hold anything, so the fields are read after its last `)`.
fn parent(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (_, rest) = stat.rsplit_once(')')?;
    // The state, then the parent.
    rest.split_whitespace().nth(1)?.parse().ok()
}

/// Waits, on a thread of its own, for every child this process has now:
/// called at the start, before this program starts any.
pub fn reap_inherited() {
    let pids = inherited();
    if pids.is_empty() {
        return;
    }
    tracing::info!(
        children = pids.len(),
        "children of the program before, waited for"
    );
    let spawned = std::thread::Builder::new()
        .name("children".to_owned())
        .spawn(move || reap(pids));
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "the thread that waits for the children of the program before");
    }
}

/// Each of `pids` waited for once it ends, in whatever order: their
/// pidfds polled together.
fn reap(pids: Vec<u32>) {
    let mut open: Vec<(u32, OwnedFd)> = Vec::new();
    for pid in pids {
        let Some(raw) = i32::try_from(pid).ok().and_then(Pid::from_raw) else {
            continue;
        };
        // A zombie has one too.
        match pidfd_open(raw, PidfdFlags::empty()) {
            Ok(fd) => open.push((pid, fd)),
            Err(e) => {
                tracing::warn!(pid, error = %io::Error::from(e), "a child of the program before, not waited for");
            }
        }
    }
    while !open.is_empty() {
        let ready = {
            let mut fds: Vec<PollFd<'_>> = open
                .iter()
                .map(|(_, fd)| PollFd::new(fd, PollFlags::IN))
                .collect();
            match poll(&mut fds, None) {
                Ok(_) => {}
                Err(rustix::io::Errno::INTR) => continue,
                Err(e) => {
                    tracing::warn!(error = %io::Error::from(e), "polling the children of the program before");
                    return;
                }
            }
            fds.iter()
                .map(|fd| !fd.revents().is_empty())
                .collect::<Vec<bool>>()
        };
        let mut ready = ready.into_iter();
        open.retain(|(pid, fd)| {
            if !ready.next().unwrap_or(false) {
                return true;
            }
            match waitid(
                WaitId::PidFd(fd.as_fd()),
                WaitIdOptions::EXITED | WaitIdOptions::NOHANG,
            ) {
                Ok(Some(_)) | Err(_) => {
                    tracing::info!(pid, "a child of the program before ended");
                    false
                }
                // Readable, not yet waitable: polled again.
                Ok(None) => true,
            }
        });
    }
}
