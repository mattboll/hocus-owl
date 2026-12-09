use std::fmt;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, getpid, getppid, kill_process};

/// Where the bench looks for the system's programs: the sandbox's `PATH`,
/// and the `sbin`s, where Debian keeps Dovecot.
const SEARCHED: [&str; 4] = ["/usr/bin", "/bin", "/usr/sbin", "/sbin"];

/// A program a test needs and the machine lacks. The test fails, never
/// skips, and says which.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingProgram(pub String);

impl fmt::Display for MissingProgram {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "this test needs `{}`, which is not installed (looked in {})",
            self.0,
            SEARCHED.join(", ")
        )
    }
}

impl std::error::Error for MissingProgram {}

pub fn find_program(name: &str) -> Result<PathBuf, MissingProgram> {
    SEARCHED
        .iter()
        .map(|dir| PathBuf::from(dir).join(name))
        .find(|path| path.is_file())
        .ok_or_else(|| MissingProgram(name.to_owned()))
}

/// The system's program `name`; the test fails, naming it, without it.
pub fn program(name: &str) -> PathBuf {
    find_program(name).unwrap_or_else(|missing| panic!("{missing}"))
}

/// `command`'s process is killed when the thread that starts it ends: a
/// test that dies leaves nothing running. For a program a test starts by
/// other means than [`Helper`] (an MCP client's child, say).
pub fn die_with_parent(command: &mut Command) {
    let parent = getpid();
    // SAFETY: between fork and exec the closure only makes two system
    // calls and builds an error from a raw code: nothing allocates or
    // takes a lock that another thread could hold.
    unsafe {
        command.pre_exec(move || {
            bound_to_parent()?;
            // The test may have died before the signal was set.
            if getppid() != Some(parent) {
                return Err(io::Error::from(rustix::io::Errno::SRCH));
            }
            Ok(())
        });
    }
}

/// The kernel kills the calling process when its parent thread ends.
#[cfg(target_os = "linux")]
fn bound_to_parent() -> io::Result<()> {
    rustix::process::set_parent_process_death_signal(Some(Signal::KILL))?;
    Ok(())
}

/// Elsewhere no kernel does it: the bench starts nothing it could leave
/// running (docs/spikes/14-macos.md, the bench).
#[cfg(not(target_os = "linux"))]
fn bound_to_parent() -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// A program a test started: stopped by its PID when dropped, and killed by
/// the kernel if the test dies first.
#[derive(Debug)]
pub struct Helper {
    name: String,
    child: Child,
}

impl Helper {
    /// Starts `command`, which gets the parent-death signal.
    pub fn spawn(name: &str, mut command: Command) -> Helper {
        die_with_parent(&mut command);
        let child = command
            .spawn()
            .unwrap_or_else(|e| panic!("cannot start {name}: {e}"));
        Helper {
            name: name.to_owned(),
            child,
        }
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn child(&mut self) -> &mut Child {
        &mut self.child
    }

    /// Whether it has ended, and how.
    pub fn ended(&mut self) -> Option<std::process::ExitStatus> {
        self.child.try_wait().ok().flatten()
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        if self.ended().is_some() {
            return;
        }
        let pid = Pid::from_raw(self.child.id() as i32).expect("a child's PID is positive");
        // Asked to end first, so it can tidy up; killed if it does not.
        let _ = kill_process(pid, Signal::TERM);
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if self.ended().is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Whether `pid` is gone from `/proc`, its parent having waited for it: a
/// zombie still has its entry (#232). Looked at a bounded number of times,
/// the loop's turn given between.
pub async fn reaped(pid: u32) -> bool {
    const LOOKS: u32 = 500;
    for _ in 0..LOOKS {
        if !std::path::Path::new(&format!("/proc/{pid}")).exists() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    false
}
