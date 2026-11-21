//! An attachment's text (copy.md, section 8; decision 0004; CONT-56; spike
//! 10). Office files and PDFs are hostile input: their parsers panic,
//! recurse and swallow memory, so they run in `hocus-owl-extract`, a worker
//! process of their own, one decoded part on its standard input, the text
//! on its standard output. [`extract`] runs it under spike 10's limits: an
//! address space of 1 GiB, 10 s of CPU, 15 s of wall clock, no file
//! written, no core, an empty environment, the lowest priority, no network
//! (a namespace of its own where the system allows one), and reads at
//! most 2 MB back. Whatever the worker does, only it dies, and the answer
//! is the attachment's status.
//!
//! Spike 10's `extract` and `bombs`, reread and ported: the limits, the
//! zip checks before any entry is read, `take(limit + 1)` on what is read,
//! and images never decoded hold; the file is now given on standard input
//! rather than by path, the kind told by the parent and checked against
//! the bytes, and the worker answers one status word the parent parses.

use std::io;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

/// The program's name, beside the background process's.
pub const PROGRAM: &str = "hocus-owl-extract";

/// A part larger than this is not read: `too_large`.
pub const MAX_IN: usize = 50 << 20;

/// The most text kept of an attachment.
pub const MAX_OUT: usize = 2 << 20;

/// Room for the status line before the text.
const STATUS_LINE: usize = 256;

/// The worker's limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// `RLIMIT_AS`, bytes.
    pub address_space: u64,
    /// `RLIMIT_CPU`, seconds.
    pub cpu_secs: u64,
    /// Then it is killed.
    pub wall: Duration,
}

impl Default for Limits {
    /// Spike 10's.
    fn default() -> Self {
        Limits {
            address_space: 1 << 30,
            cpu_secs: 10,
            wall: Duration::from_secs(15),
        }
    }
}

/// What the parent tells the worker of the part: its MIME type and its
/// name's extension, never the name itself (another user's `ps` shows a
/// command line).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hint {
    pub mime_type: String,
    pub extension: Option<String>,
}

impl Hint {
    /// From the attachment's type and name.
    pub fn new(mime_type: &str, name: Option<&str>) -> Hint {
        let extension = name
            .and_then(|n| n.rsplit_once('.'))
            .map(|(_, ext)| ext.to_ascii_lowercase())
            .filter(|ext| {
                (1..=8).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_alphanumeric())
            });
        let mime_type = mime_type
            .trim()
            .to_ascii_lowercase()
            .chars()
            .filter(|c| c.is_ascii_graphic())
            .take(100)
            .collect();
        Hint {
            mime_type,
            extension,
        }
    }
}

/// What became of an attachment's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Its text, at most [`MAX_OUT`] bytes; it may be empty.
    Text(String),
    /// A kind with no text here: an image (never decoded), a legacy or
    /// encrypted file, a kind the worker does not read, or a file it could
    /// not make sense of.
    NoText,
    /// Over [`MAX_IN`].
    TooLarge,
    /// An archive past the zip checks.
    Bomb,
    /// The worker crashed, ran out of memory, or answered nonsense.
    WorkerDied,
    /// Past its CPU time or its wall clock.
    TimedOut,
}

/// The status words between the worker and its parent: the first line of
/// the worker's answer is one of them, then a space and why, for the logs
/// (never a word of the file); after `text`, the text follows.
pub mod status {
    pub const TEXT: &str = "text";
    pub const NONE: &str = "none";
    pub const TOO_LARGE: &str = "too_large";
    pub const BOMB: &str = "bomb";
}

/// Reads `part`'s text with the worker at `program`, under `limits`. An
/// error is the worker's not starting, never the file's doing.
pub async fn extract(
    program: &Path,
    part: &[u8],
    hint: &Hint,
    limits: &Limits,
) -> io::Result<Outcome> {
    if part.len() > MAX_IN {
        return Ok(Outcome::TooLarge);
    }
    let mut command = Command::new(program);
    command.arg("--type").arg(&hint.mime_type);
    if let Some(ext) = &hint.extension {
        command.arg("--ext").arg(ext);
    }
    command
        .env_clear()
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let limits_now = *limits;
    // SAFETY: between fork and exec only async-signal-safe calls are
    // made (setrlimit, setpriority, prctl, unshare), on values copied
    // before the fork; nothing allocates or takes a lock.
    unsafe {
        command.pre_exec(move || confine(&limits_now));
    }
    let mut child = command.spawn()?;
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(io::Error::other("the worker's pipes are missing"));
    };
    let talk = async {
        let write = async {
            // A worker that stops reading (it refused the file) closes
            // the pipe: not an error here.
            let _ = stdin.write_all(part).await;
            drop(stdin);
        };
        let read = async {
            let mut answer = Vec::new();
            let mut stdout = stdout.take((STATUS_LINE + MAX_OUT) as u64 + 1);
            let read = stdout.read_to_end(&mut answer).await;
            // Closed now: a worker writing past the cap stops, rather
            // than waiting for the wall clock.
            drop(stdout);
            read.map(|_| answer)
        };
        let ((), answer) = tokio::join!(write, read);
        let status = child.wait().await;
        (answer, status)
    };
    let talked = tokio::time::timeout(limits.wall, talk).await;
    match talked {
        Ok((answer, status)) => Ok(outcome(&answer?, status?)),
        Err(_) => {
            // Our own child, by its handle: never a pattern.
            let _ = child.kill().await;
            Ok(Outcome::TimedOut)
        }
    }
}

/// The child's own limits, set between fork and exec.
fn confine(limits: &Limits) -> io::Result<()> {
    let set = |resource, soft: u64, hard: u64| {
        let limit = libc::rlimit {
            rlim_cur: soft,
            rlim_max: hard,
        };
        // SAFETY: setrlimit reads the struct it is given, nothing else.
        if unsafe { libc::setrlimit(resource, &limit) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    };
    set(libc::RLIMIT_AS, limits.address_space, limits.address_space)?;
    // SIGXCPU at the soft limit, SIGKILL a second later.
    set(libc::RLIMIT_CPU, limits.cpu_secs, limits.cpu_secs + 1)?;
    set(libc::RLIMIT_CORE, 0, 0)?;
    // It writes no file; its pipes are not files.
    set(libc::RLIMIT_FSIZE, 0, 0)?;
    set(libc::RLIMIT_NOFILE, 16, 16)?;
    // SAFETY: plain system calls on the calling process, no pointer kept.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 19);
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
        libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
        // No network: a namespace of its own, where unprivileged ones are
        // allowed. Refused, it has none to use anyway.
        libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNET);
    }
    Ok(())
}

/// The worker's answer as a status.
fn outcome(answer: &[u8], status: ExitStatus) -> Outcome {
    match status.signal() {
        Some(libc::SIGXCPU | libc::SIGKILL) => return Outcome::TimedOut,
        Some(_) => return Outcome::WorkerDied,
        None if !status.success() => return Outcome::WorkerDied,
        None => {}
    }
    let (line, rest) = match answer.iter().position(|&b| b == b'\n') {
        Some(end) => (&answer[..end], &answer[end + 1..]),
        None => (answer, &[][..]),
    };
    let line = String::from_utf8_lossy(line);
    let (word, why) = line.split_once(' ').unwrap_or((&line, ""));
    if !why.is_empty() {
        tracing::debug!(status = word, why, "the worker answered");
    }
    match word {
        status::TEXT => Outcome::Text(capped(String::from_utf8_lossy(rest).into_owned())),
        status::NONE => Outcome::NoText,
        status::TOO_LARGE => Outcome::TooLarge,
        status::BOMB => Outcome::Bomb,
        _ => Outcome::WorkerDied,
    }
}

/// At most [`MAX_OUT`] bytes, cut at a character's edge.
pub fn capped(mut text: String) -> String {
    if text.len() > MAX_OUT {
        let mut end = MAX_OUT;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    text
}
