//! A worker's confinement (decision 0003, "The workers' confinement"): the
//! reader and the extractor read hostile bytes, so each confines itself
//! first thing, while it has one thread and before it reads its input.
//!
//! - **An empty root**: user, network and mount namespaces of its own, a
//!   read-only tmpfs for root holding only the folders it names, bound
//!   read-only at their own paths; no capability left.
//! - **Else Landlock**, where the system refuses those namespaces: the
//!   same folders readable, nothing else of the file system.
//! - **No socket, in both**: a seccomp filter refuses `socket` and
//!   `socketpair` (the workers talk on pipes only); Landlock's own scopes
//!   add to it where the kernel has them.
//!
//! The worker never stops on a refusal: it says which [`Layer`] it got,
//! and its parent tells the user.

#[cfg(target_os = "linux")]
mod landlock;
mod probe;
#[cfg(target_os = "linux")]
mod root;
#[cfg(target_os = "linux")]
mod seccomp;

pub use probe::{PROBE, probe};

/// What holds a worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    /// Namespaces of its own and an empty root: no file but the folders it
    /// named, no network, no socket.
    EmptyRoot,
    /// The namespaces refused (`errno`, 0 when not tried): Landlock at its
    /// ABI version `abi` holds the files, seccomp (or Landlock from ABI 9)
    /// the sockets.
    Landlock { errno: i32, abi: u32 },
    /// Neither holds: the worker sees what its user sees. `abi` is
    /// Landlock's version if it was applied but cannot hold the sockets
    /// alone, 0 if it was refused.
    Refused { errno: i32, abi: u32 },
}

/// The first Landlock ABI that resolves named Unix sockets as files
/// (`LANDLOCK_ACCESS_FS_RESOLVE_UNIX`), with the abstract ones scoped
/// since ABI 6.
const LANDLOCK_SOCKETS: u32 = 9;

impl Layer {
    /// Whether no file but the named folders and no socket can be reached.
    pub fn holds(self) -> bool {
        !matches!(self, Layer::Refused { .. })
    }

    /// As a worker writes it on one line: `empty_root`, `landlock ERRNO
    /// ABI`, `refused ERRNO ABI`.
    pub fn words(self) -> String {
        match self {
            Layer::EmptyRoot => "empty_root".to_owned(),
            Layer::Landlock { errno, abi } => format!("landlock {errno} {abi}"),
            Layer::Refused { errno, abi } => format!("refused {errno} {abi}"),
        }
    }

    /// Back from [`Layer::words`].
    pub fn parse(words: &str) -> Option<Layer> {
        let mut fields = words.split(' ');
        let kind = fields.next()?;
        if kind == "empty_root" {
            return fields.next().is_none().then_some(Layer::EmptyRoot);
        }
        let errno = fields.next()?.parse().ok()?;
        let abi = fields.next()?.parse().ok()?;
        if fields.next().is_some() {
            return None;
        }
        match kind {
            "landlock" => Some(Layer::Landlock { errno, abi }),
            "refused" => Some(Layer::Refused { errno, abi }),
            _ => None,
        }
    }
}

/// Confines the calling process: an empty root holding `read_only` (folders
/// or files, absolute paths, each at its own path; a missing one is left
/// out), else Landlock over them.
/// Call it first thing in `main`, while the process has one thread: the
/// kernel refuses a new user namespace to a threaded process.
pub fn enter(read_only: &[&str]) -> Layer {
    confine(read_only, true)
}

/// Landlock and seccomp only, the namespaces not tried: the fallback as a
/// system that refuses them gets it, for the probe's tests.
pub fn enter_fallback(read_only: &[&str]) -> Layer {
    confine(read_only, false)
}

#[cfg(target_os = "linux")]
fn confine(read_only: &[&str], namespaces: bool) -> Layer {
    // Landlock and seccomp need it; the parent set it already, between
    // fork and exec, but a worker does not count on its parent.
    // SAFETY: a plain system call on the calling process, no pointer.
    unsafe {
        libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0);
    }
    let read_only = &outermost(read_only);
    let errno = if namespaces {
        match root::enter(read_only) {
            Ok(()) => {
                // The empty root holds the sockets already: the filter is
                // one wall more.
                let _ = seccomp::no_sockets();
                return Layer::EmptyRoot;
            }
            Err(error) => error.raw_os_error().unwrap_or(libc::EINVAL),
        }
    } else {
        0
    };
    let abi = landlock::restrict(read_only).unwrap_or(0);
    let filtered = seccomp::no_sockets().is_ok();
    if abi >= 1 && (filtered || abi >= LANDLOCK_SOCKETS) {
        Layer::Landlock { errno, abi }
    } else {
        Layer::Refused { errno, abi }
    }
}

/// The absolute paths, each once, none inside another: a bound folder
/// already holds what lies beneath it, and nothing can be bound inside a
/// read-only one.
fn outermost<'a>(read_only: &[&'a str]) -> Vec<&'a str> {
    use std::path::Path;
    let mut paths: Vec<&str> = read_only
        .iter()
        .copied()
        .filter(|p| p.starts_with('/'))
        .collect();
    paths.sort_unstable();
    paths.dedup();
    let mut kept: Vec<&str> = Vec::new();
    for path in paths {
        if !kept.iter().any(|k| Path::new(path).starts_with(k)) {
            kept.push(path);
        }
    }
    kept
}

/// Elsewhere nothing confines the worker yet (macOS's `sandbox_init`,
/// docs/spikes/14-macos.md): its parent does not start it.
#[cfg(not(target_os = "linux"))]
fn confine(_read_only: &[&str], _namespaces: bool) -> Layer {
    Layer::Refused {
        errno: libc::ENOSYS,
        abi: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::{Layer, outermost};

    #[test]
    fn a_path_inside_another_is_left_to_it() {
        assert_eq!(
            outermost(&[
                "/usr/share/fonts/x",
                "/usr/share/fonts",
                "rel",
                "/usr/share/fontsx",
                "/a"
            ]),
            ["/a", "/usr/share/fonts", "/usr/share/fontsx"]
        );
    }

    #[test]
    fn a_layer_reads_back_from_its_words() {
        for layer in [
            Layer::EmptyRoot,
            Layer::Landlock { errno: 1, abi: 9 },
            Layer::Refused { errno: 1, abi: 0 },
        ] {
            assert_eq!(Layer::parse(&layer.words()), Some(layer));
        }
        for nonsense in [
            "",
            "empty_root 1",
            "landlock 1",
            "refused 1 2 3",
            "open 0 0",
        ] {
            assert_eq!(Layer::parse(nonsense), None, "{nonsense}");
        }
    }
}
