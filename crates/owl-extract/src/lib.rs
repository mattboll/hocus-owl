//! An attachment's text (copy.md, section 8; decision 0004; CONT-56; spike
//! 10). Office files and PDFs are hostile input: their parsers panic,
//! recurse and swallow memory, so they run in `hocus-owl-extract`, a worker
//! process of their own, one decoded part on its standard input, the text
//! on its standard output. [`extract`] runs it under spike 10's limits: an
//! address space of 1 GiB, 10 s of CPU, 15 s of wall clock, no file
//! written, no core, an empty environment, the lowest priority; the
//! worker then confines itself before reading a byte (owl-confine: a
//! root holding the time-zone database only, else Landlock; no socket,
//! no network) and says how on its
//! first line, `confined WORDS`. The parent reads at most 2 MB back.
//! Whatever the worker does, only it dies, and the answer is the
//! attachment's status.
//!
//! Spike 10's `extract` and `bombs`, reread and ported: the limits, the
//! zip checks before any entry is read, `take(limit + 1)` on what is read,
//! and images never decoded hold; the file is now given on standard input
//! rather than by path, the kind told by the parent and checked against
//! the bytes, and the worker answers one status word the parent parses.

// A calendar part's events: run by the worker, never in the parent.
pub mod calendar;
use std::io;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

/// The program's name, beside the background process's.
pub const PROGRAM: &str = "hocus-owl-extract";

/// A part larger than this is not read: `too_large`.
pub const MAX_IN: usize = 50 << 20;

/// The most text kept of an attachment.
pub const MAX_OUT: usize = 2 << 20;

/// Room for a line before the text: the confinement's, the status.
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

/// What the worker reads of a calendar part (gmail-misses.md section
/// 6.3): its events, and the words of them to index.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Calendar {
    pub text: String,
    pub events: Vec<owl_types::invitation::Invitation>,
}

/// What became of an attachment's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Its text, at most [`MAX_OUT`] bytes; it may be empty.
    Text(String),
    /// A calendar part: its events, and its words to index.
    Calendar(Calendar),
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

/// The worker's first line: this word, then its [`owl_confine::Layer`]'s.
pub const CONFINED: &str = "confined";

/// The status words between the worker and its parent: the first line of
/// the worker's answer is one of them, then a space and why, for the logs
/// (never a word of the file); after `text`, the text follows.
pub mod status {
    pub const TEXT: &str = "text";
    /// Then a [`super::Calendar`] as JSON.
    pub const CALENDAR: &str = "calendar";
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
    let mut args = vec!["--type".to_owned(), hint.mime_type.clone()];
    if let Some(ext) = &hint.extension {
        args.extend(["--ext".to_owned(), ext.clone()]);
    }
    let mut child = confined(program, &args, limits, limits.cpu_secs + 1).spawn()?;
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
            let mut stdout = stdout.take((2 * STATUS_LINE + MAX_OUT) as u64 + 1);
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

/// The worker's command, confined under `limits` between fork and exec.
fn confined(program: &Path, args: &[String], limits: &Limits, cpu_hard: u64) -> Command {
    let mut command = Command::new(program);
    command
        .args(args)
        .env_clear()
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let limits = *limits;
    // SAFETY: between fork and exec only async-signal-safe calls are
    // made (setrlimit, setpriority, prctl), on values copied before the
    // fork; nothing allocates or takes a lock.
    unsafe {
        command.pre_exec(move || confine(&limits, cpu_hard));
    }
    command
}

/// The argument that makes the program serve attachments in turn.
pub const SERVE: &str = "--serve";

/// The most attachments one serving worker reads before a fresh one takes
/// over: what a parser leaks stays bounded, and so does the hard limit on
/// its CPU time.
pub const SERVED: u64 = 64;

/// A worker that reads attachments in turn (smoothness.md, section 2.3):
/// started at the first, kept while more come, ended by [`Worker::end`]
/// when the queue is idle, or by its drop. Each attachment has the one-shot
/// worker's limits: the address space, [`Limits::cpu_secs`] of CPU of its
/// own (the worker moves its soft limit before each, never past the hard
/// one, [`SERVED`] times that), the wall clock. A worker that died, timed
/// out or answered nonsense is replaced at the next attachment.
///
/// To the worker, one line `LEN TYPE EXT` (`-` for no extension) then the
/// part's `LEN` bytes; back, one line `WORD LEN WHY` then the text's `LEN`
/// bytes.
pub struct Worker {
    program: PathBuf,
    limits: Limits,
    running: Option<Running>,
}

struct Running {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    served: u64,
}

impl Worker {
    pub fn new(program: &Path, limits: Limits) -> Worker {
        Worker {
            program: program.to_owned(),
            limits,
            running: None,
        }
    }

    /// The running worker's process id, if one runs.
    pub fn pid(&self) -> Option<u32> {
        self.running.as_ref().and_then(|r| r.child.id())
    }

    /// Reads `part`'s text, as [`extract`] does. An error is the worker's
    /// not starting, never the file's doing.
    pub async fn extract(&mut self, part: &[u8], hint: &Hint) -> io::Result<Outcome> {
        if part.len() > MAX_IN {
            return Ok(Outcome::TooLarge);
        }
        if self.running.as_ref().is_some_and(|r| r.served >= SERVED) {
            self.end().await;
        }
        let mut running = match self.running.take() {
            Some(running) => running,
            None => self.start()?,
        };
        running.served += 1;
        let header = format!(
            "{} {} {}\n",
            part.len(),
            hint.mime_type,
            hint.extension.as_deref().unwrap_or("-")
        );
        let fresh = running.served == 1;
        let talked = tokio::time::timeout(self.limits.wall, async {
            if fresh && !first_line(&mut running.stdout).await? {
                return Ok(None);
            }
            running.stdin.write_all(header.as_bytes()).await?;
            running.stdin.write_all(part).await?;
            running.stdin.flush().await?;
            answer(&mut running.stdout).await
        })
        .await;
        match talked {
            Ok(Ok(Some(outcome))) => {
                self.running = Some(running);
                Ok(outcome)
            }
            // Gone, or nonsense: what its end says.
            Ok(Ok(None) | Err(_)) => {
                let Running {
                    mut child, stdin, ..
                } = running;
                drop(stdin);
                match tokio::time::timeout(Duration::from_secs(2), child.wait()).await {
                    Ok(Ok(status)) => Ok(died(status).unwrap_or(Outcome::WorkerDied)),
                    _ => {
                        let _ = child.kill().await;
                        Ok(Outcome::WorkerDied)
                    }
                }
            }
            Err(_) => {
                // Our own child, by its handle: never a pattern.
                let _ = running.child.kill().await;
                Ok(Outcome::TimedOut)
            }
        }
    }

    /// Ends the running worker, if one runs: its input closed, it leaves;
    /// one that does not within a second is killed.
    pub async fn end(&mut self) {
        if let Some(Running {
            mut child, stdin, ..
        }) = self.running.take()
        {
            drop(stdin);
            let left = tokio::time::timeout(Duration::from_secs(1), child.wait()).await;
            if !matches!(left, Ok(Ok(_))) {
                let _ = child.kill().await;
            }
        }
    }

    fn start(&self) -> io::Result<Running> {
        let cpu_hard = self.limits.cpu_secs.saturating_mul(SERVED) + 1;
        let mut child =
            confined(&self.program, &[SERVE.to_owned()], &self.limits, cpu_hard).spawn()?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(io::Error::other("the worker's pipes are missing"));
        };
        Ok(Running {
            child,
            stdin,
            stdout: BufReader::new(stdout),
            served: 0,
        })
    }
}

/// A fresh serving worker's first line, its confinement: false when it
/// ended or said nonsense.
async fn first_line(stdout: &mut BufReader<ChildStdout>) -> io::Result<bool> {
    let mut line = Vec::new();
    (&mut *stdout)
        .take(STATUS_LINE as u64)
        .read_until(b'\n', &mut line)
        .await?;
    Ok(line.pop() == Some(b'\n') && confinement(&line).is_some())
}

/// A serving worker's answer to one part; `None` when it ended or answered
/// nonsense.
async fn answer(stdout: &mut BufReader<ChildStdout>) -> io::Result<Option<Outcome>> {
    let mut line = Vec::new();
    (&mut *stdout)
        .take(STATUS_LINE as u64)
        .read_until(b'\n', &mut line)
        .await?;
    if line.pop() != Some(b'\n') {
        return Ok(None);
    }
    let line = String::from_utf8_lossy(&line);
    let mut fields = line.splitn(3, ' ');
    let word = fields.next().unwrap_or("");
    let Some(len) = fields
        .next()
        .and_then(|l| l.parse::<usize>().ok())
        .filter(|&l| l <= MAX_OUT)
    else {
        return Ok(None);
    };
    let why = fields.next().unwrap_or("");
    heard(word, why);
    let mut text = vec![0; len];
    stdout.read_exact(&mut text).await?;
    Ok(match word {
        status::TEXT => Some(Outcome::Text(capped(
            String::from_utf8_lossy(&text).into_owned(),
        ))),
        status::CALENDAR => serde_json::from_slice(&text).ok().map(Outcome::Calendar),
        status::NONE => Some(Outcome::NoText),
        status::TOO_LARGE => Some(Outcome::TooLarge),
        status::BOMB => Some(Outcome::Bomb),
        _ => None,
    })
}

/// What a worker's end says of it, when a signal or a failure ended it.
fn died(status: ExitStatus) -> Option<Outcome> {
    match status.signal() {
        Some(libc::SIGXCPU | libc::SIGKILL) => Some(Outcome::TimedOut),
        Some(_) => Some(Outcome::WorkerDied),
        None if !status.success() => Some(Outcome::WorkerDied),
        None => None,
    }
}

/// The child's own limits, set between fork and exec; `cpu_hard`, the
/// CPU seconds at which it is killed whatever it did to its soft limit.
fn confine(limits: &Limits, cpu_hard: u64) -> io::Result<()> {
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
    // SIGXCPU at the soft limit; SIGKILL at the hard one.
    set(libc::RLIMIT_CPU, limits.cpu_secs, cpu_hard)?;
    set(libc::RLIMIT_CORE, 0, 0)?;
    // It writes no file; its pipes are not files.
    set(libc::RLIMIT_FSIZE, 0, 0)?;
    set(libc::RLIMIT_NOFILE, 16, 16)?;
    // SAFETY: a plain system call on the calling process, no pointer kept.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 19);
    }
    sealed()
}

/// The child bound to its parent's life, no privilege to gain. Its
/// namespaces it enters itself, after exec (owl-confine): entered here,
/// they would leave it no capability to build its root with.
#[cfg(target_os = "linux")]
fn sealed() -> io::Result<()> {
    // SAFETY: plain system calls on the calling process, no pointer kept.
    unsafe {
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
        libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
    }
    Ok(())
}

/// Reads the worker's first line, its confinement, and tells the logs
/// once a process when it is less than an empty root. `None` when the
/// line is missing or nonsense.
fn confinement(line: &[u8]) -> Option<owl_confine::Layer> {
    let line = std::str::from_utf8(line).ok()?;
    let layer = owl_confine::Layer::parse(line.strip_prefix(CONFINED)?.strip_prefix(' ')?)?;
    static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if layer != owl_confine::Layer::EmptyRoot
        && !SAID.swap(true, std::sync::atomic::Ordering::Relaxed)
    {
        match layer {
            owl_confine::Layer::Landlock { errno, abi } => tracing::info!(
                errno,
                abi,
                "the system refuses the extractor namespaces of its own: Landlock and seccomp \
                 confine it instead"
            ),
            _ => tracing::warn!(
                confinement = layer.words(),
                "the system refuses the extractor its confinement: it reads attachments with \
                 the user's files in reach, its limits and checks only"
            ),
        }
    }
    Some(layer)
}

/// No namespaces elsewhere: the worker does not start until that system
/// has a sandbox of its own (decision 0003 section 6; macOS's
/// `sandbox_init`, docs/spikes/14-macos.md).
#[cfg(not(target_os = "linux"))]
fn sealed() -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// The worker's answer as a status.
fn outcome(answer: &[u8], status: ExitStatus) -> Outcome {
    if let Some(died) = died(status) {
        return died;
    }
    let Some((first, answer)) = split_line(answer) else {
        return Outcome::WorkerDied;
    };
    if confinement(first).is_none() {
        return Outcome::WorkerDied;
    }
    let (line, rest) = split_line(answer).unwrap_or((answer, &[][..]));
    let line = String::from_utf8_lossy(line);
    let (word, why) = line.split_once(' ').unwrap_or((&line, ""));
    heard(word, why);
    match word {
        status::TEXT => Outcome::Text(capped(String::from_utf8_lossy(rest).into_owned())),
        status::CALENDAR => serde_json::from_slice(rest)
            .map(Outcome::Calendar)
            .unwrap_or(Outcome::WorkerDied),
        status::NONE => Outcome::NoText,
        status::TOO_LARGE => Outcome::TooLarge,
        status::BOMB => Outcome::Bomb,
        _ => Outcome::WorkerDied,
    }
}

/// A worker's why, for the logs. A calendar's is a missing time-zone
/// database: its events' times then float or come from the calendar
/// itself, which the user sees, so it is a warning.
fn heard(word: &str, why: &str) {
    if why.is_empty() {
        return;
    }
    if word == status::CALENDAR {
        tracing::warn!(why, "a calendar part read without the system's time zones");
    } else {
        tracing::debug!(status = word, why, "the worker answered");
    }
}

/// The first line, without its end, and what follows.
fn split_line(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let mut parts = bytes.splitn(2, |&b| b == b'\n');
    Some((parts.next()?, parts.next()?))
}

/// At most [`MAX_OUT`] bytes, cut at a character's edge.
pub fn capped(text: String) -> String {
    capped_to(text, MAX_OUT)
}

/// `text` cut to at most `max` bytes, on a character's boundary.
pub fn capped_to(mut text: String, max: usize) -> String {
    if text.len() > max {
        let mut end = max;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    text
}
