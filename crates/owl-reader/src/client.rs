//! Running the reader: the window starts `hocus-owl-reader` for its life,
//! and again if it dies (section 6). Its limits are set here, between fork
//! and exec: an environment of [`FONT_ENV`] only, `RLIMIT_AS` 2 GiB, no
//! file written, no core, the parent-death signal, only its pipes. The
//! reader confines itself, first thing, and says in `ready` how.

use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::process::Stdio;

use tokio::io::{AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

use crate::protocol::{self, Event, Isolation, Request};

/// The program's name, beside the window's.
pub const PROGRAM: &str = "hocus-owl-reader";

/// Its address space.
pub const ADDRESS_SPACE: u64 = 2 << 30;

/// The variables the reader is given, for fontconfig and its confinement
/// to find the user's fonts (`engine/font_files.rs`): paths, no secret.
pub const FONT_ENV: [&str; 4] = ["HOME", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME"];

/// [`FONT_ENV`]'s variables that `lookup` has.
pub fn font_env(lookup: impl Fn(&str) -> Option<OsString>) -> Vec<(String, OsString)> {
    FONT_ENV
        .iter()
        .filter_map(|name| Some(((*name).to_owned(), lookup(name)?)))
        .collect()
}

/// A running reader.
pub struct Reader {
    child: Child,
    requests: Requests,
    events: Events,
    isolation: Isolation,
}

/// The requests' half.
pub struct Requests {
    input: ChildStdin,
}

/// The events' half.
pub struct Events {
    output: BufReader<ChildStdout>,
}

impl Reader {
    /// Starts the reader at `program` and waits for its `ready`: the
    /// system's fonts only.
    pub async fn start(program: &Path) -> io::Result<Reader> {
        Reader::start_with(program, &[]).await
    }

    /// Starts the reader with `env` (from [`font_env`]): the user's fonts
    /// too.
    pub async fn start_with(program: &Path, env: &[(String, OsString)]) -> io::Result<Reader> {
        let mut command = Command::new(program);
        command
            .env_clear()
            .envs(
                env.iter()
                    .filter(|(name, _)| FONT_ENV.contains(&name.as_str()))
                    .map(|(name, value)| (name, value)),
            )
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        // SAFETY: between fork and exec only async-signal-safe calls are
        // made (setrlimit, prctl), on constants; nothing allocates or takes
        // a lock.
        unsafe {
            command.pre_exec(confine);
        }
        let mut child = command.spawn()?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(io::Error::other("the reader's pipes are missing"));
        };
        let mut events = Events {
            output: BufReader::new(output),
        };
        let isolation = match events.next().await? {
            Event::Ready { isolation } => isolation,
            other => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("the reader began with {other:?}"),
                ));
            }
        };
        Ok(Reader {
            child,
            requests: Requests { input },
            events,
            isolation,
        })
    }

    /// What confines it: the window logs a layer less than an empty root
    /// once, and passes a refusal of both on to `hocus-owl status`.
    pub fn isolation(&self) -> Isolation {
        self.isolation
    }

    /// Its process id, while it runs.
    pub fn id(&self) -> Option<u32> {
        self.child.id()
    }

    pub async fn send(&mut self, request: &Request) -> io::Result<()> {
        self.requests.send(request).await
    }

    /// The next event; an error once the reader is gone.
    pub async fn next(&mut self) -> io::Result<Event> {
        self.events.next().await
    }

    /// Its halves, for a window that writes and reads at once, and the
    /// process, killed when dropped.
    pub fn into_parts(self) -> (Requests, Events, Child) {
        (self.requests, self.events, self.child)
    }
}

impl Requests {
    pub async fn send(&mut self, request: &Request) -> io::Result<()> {
        let frame = request.encode()?;
        self.input.write_all(&frame).await?;
        self.input.flush().await
    }
}

impl Events {
    pub async fn next(&mut self) -> io::Result<Event> {
        match protocol::read_frame_async(&mut self.output).await? {
            Some((kind, payload)) => Event::decode(kind, &payload),
            None => Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the reader has gone",
            )),
        }
    }
}

/// The child's limits, set between fork and exec.
fn confine() -> io::Result<()> {
    let set = |resource, value: u64| {
        let limit = libc::rlimit {
            rlim_cur: value,
            rlim_max: value,
        };
        // SAFETY: setrlimit reads the struct it is given, nothing else.
        if unsafe { libc::setrlimit(resource, &limit) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    };
    set(libc::RLIMIT_AS, ADDRESS_SPACE)?;
    set(libc::RLIMIT_CORE, 0)?;
    // It writes no file; its pipes are not files.
    set(libc::RLIMIT_FSIZE, 0)?;
    sealed()
}

/// The child bound to its parent's life, no privilege to gain.
#[cfg(target_os = "linux")]
fn sealed() -> io::Result<()> {
    // SAFETY: plain system calls on the calling process, no pointer kept.
    unsafe {
        libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
        libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
    }
    Ok(())
}

/// Elsewhere the reader does not start until that system has a sandbox of
/// its own (decision 0003 section 6; macOS's `sandbox_init` and a watch on
/// the parent, docs/spikes/14-macos.md).
#[cfg(not(target_os = "linux"))]
fn sealed() -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}
