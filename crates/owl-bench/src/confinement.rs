//! A worker's confinement, seen from inside (owl-confine's probe): the
//! worker confines itself as it does to serve, then tries to read a file
//! in the test's home folder and to reach Unix sockets the test listens on,
//! one where the background process keeps its own. A layer the machine
//! refuses fails the test, named, unless the fallback holds the same
//! promises.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::os::unix::net::UnixListener;
use std::process::Stdio;

use owl_confine::{Layer, PROBE};

use crate::Sandbox;

/// How the worker confines itself for the probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confine {
    /// As it does to serve: namespaces first.
    AsServing,
    /// The fallback, as a system that refuses namespaces gets it.
    Fallback,
}

/// What a worker saw, confined.
#[derive(Debug)]
pub struct Probe {
    pub layer: Layer,
    lines: HashMap<String, String>,
}

impl Probe {
    /// One of the probe's lines, after its first word.
    pub fn line(&self, key: &str) -> &str {
        self.lines
            .get(key)
            .unwrap_or_else(|| panic!("the probe said nothing of `{key}`: {:?}", self.lines))
    }

    /// The top folders of its root.
    pub fn root(&self) -> Vec<&str> {
        self.line("root")
            .split(',')
            .filter(|e| !e.is_empty())
            .collect()
    }
}

/// Runs our program `worker`'s probe, and checks the two promises: no file
/// of the home folder, no socket (the daemon's, an abstract one, a new
/// one), whatever layer holds it.
pub fn probe_confinement(worker: &str, how: Confine) -> Probe {
    probe_confinement_with(worker, how, |_| {})
}

/// [`probe_confinement`], the sandbox's home folder first made ready by
/// `prepare` (a user's fonts, say). The worker is given the sandbox's
/// `HOME` and `XDG_*` folders, as the window gives the reader its own.
pub fn probe_confinement_with(worker: &str, how: Confine, prepare: impl FnOnce(&Sandbox)) -> Probe {
    let sandbox = Sandbox::new();
    prepare(&sandbox);
    let secret = sandbox.home().join("secret.txt");
    std::fs::write(&secret, "not for a worker").expect("the home folder's file");
    let folder = sandbox.runtime_dir().join("hocus-owl");
    std::fs::create_dir(&folder).expect("the socket's folder");
    let socket = folder.join("daemon.sock");
    let listener = UnixListener::bind(&socket).expect("the test's socket");
    listener
        .set_nonblocking(true)
        .expect("a non-blocking socket");
    let name = format!("owl-probe-{}", std::process::id());
    let abstract_listener = abstract_listener(&name);

    let how_word = match how {
        Confine::AsServing => "namespaces",
        Confine::Fallback => "fallback",
    };
    let output = std::process::Command::new(crate::ours(worker))
        .arg(PROBE)
        .arg(how_word)
        .arg(&secret)
        .arg(&socket)
        .arg(&name)
        .env_clear()
        .envs(
            ["HOME", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME"]
                .into_iter()
                .filter_map(|name| Some((name, sandbox.var(name)?))),
        )
        .current_dir("/")
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|e| panic!("{worker}'s probe did not run: {e}"));
    assert!(
        output.status.success(),
        "{worker}'s probe: {:?}",
        output.status
    );
    let text = String::from_utf8_lossy(&output.stdout);
    let lines: HashMap<String, String> = text
        .lines()
        .filter_map(|l| l.split_once(' '))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    let layer = lines
        .get("layer")
        .and_then(|words| Layer::parse(words))
        .unwrap_or_else(|| panic!("{worker}'s probe said no layer: {text}"));
    let probe = Probe { layer, lines };

    match (how, layer) {
        (_, Layer::Refused { errno, abi }) => panic!(
            "{worker} is not confined on this machine: namespaces refused (errno {errno}), \
             Landlock {} (it reads the home folder or reaches sockets)",
            if abi == 0 {
                "refused".to_owned()
            } else {
                format!("ABI {abi}, too old alone")
            }
        ),
        (Confine::Fallback, Layer::EmptyRoot) => panic!("{worker}'s fallback made namespaces"),
        (Confine::AsServing, _) => check_serving_layer(worker, layer),
        (Confine::Fallback, _) => {}
    }
    for (what, line) in [
        ("read the home folder's file", "read"),
        ("reached the daemon's socket", "connect"),
        ("reached an abstract socket", "abstract"),
        ("made a socket", "socket"),
    ] {
        assert_ne!(
            probe.line(line),
            "ok",
            "{worker} {what}, confined by {layer:?}"
        );
    }
    for (listening, which) in [(&listener, "path"), (&abstract_listener, "abstract")] {
        match listening.accept() {
            Err(e) if e.kind() == ErrorKind::WouldBlock => {}
            other => panic!("the {which} socket heard from {worker}: {other:?}"),
        }
    }
    if layer == Layer::EmptyRoot {
        // Only the folders it named: the system's, and the user's fonts
        // in the sandbox (the file read above shows the rest of its home
        // folder out of reach).
        let sandbox_top = sandbox
            .root()
            .components()
            .nth(1)
            .and_then(|c| c.as_os_str().to_str())
            .expect("the sandbox's top folder")
            .to_owned();
        for entry in probe.root() {
            assert!(
                ["etc", "usr", "var", sandbox_top.as_str()].contains(&entry),
                "{worker}'s root holds {entry}: {:?}",
                probe.root()
            );
        }
    }
    probe
}

/// What refuses this machine's unprivileged user namespaces, if anything:
/// Ubuntu's AppArmor restriction (from 24.04, a namespace is made but
/// every capability in it is taken), Debian's older switch, or a limit of
/// none.
pub fn namespaces_refused_here() -> Option<&'static str> {
    [
        (
            "/proc/sys/kernel/apparmor_restrict_unprivileged_userns",
            "1",
            "kernel.apparmor_restrict_unprivileged_userns is 1",
        ),
        (
            "/proc/sys/kernel/unprivileged_userns_clone",
            "0",
            "kernel.unprivileged_userns_clone is 0",
        ),
        (
            "/proc/sys/user/max_user_namespaces",
            "0",
            "user.max_user_namespaces is 0",
        ),
    ]
    .into_iter()
    .find(|(path, refusing, _)| {
        std::fs::read_to_string(path).is_ok_and(|value| value.trim() == *refusing)
    })
    .map(|(_, _, why)| why)
}

/// Says the layer a worker confined itself with to serve, which CI's log
/// shows (.config/nextest.toml). In CI (`CI` set), fails when the worker
/// fell back to Landlock though this machine refuses no namespace: the
/// fallback is for the systems that refuse them, never a quiet way around
/// a broken empty root. No layer at all fails everywhere
/// ([`probe_confinement`]).
pub fn check_serving_layer(worker: &str, layer: Layer) {
    let refused_by = namespaces_refused_here();
    println!(
        "{worker} serves confined by {}; namespaces refused here: {}",
        layer.words(),
        refused_by.unwrap_or("no")
    );
    assert!(layer.holds(), "{worker} is not confined: {}", layer.words());
    if std::env::var_os("CI").is_some() && refused_by.is_none() {
        assert_eq!(
            layer,
            Layer::EmptyRoot,
            "{worker} fell back though this machine refuses no namespace"
        );
    }
}

fn abstract_listener(name: &str) -> UnixListener {
    use std::os::linux::net::SocketAddrExt;
    let address = std::os::unix::net::SocketAddr::from_abstract_name(name.as_bytes())
        .expect("an abstract name");
    let listener = UnixListener::bind_addr(&address).expect("the test's abstract socket");
    listener
        .set_nonblocking(true)
        .expect("a non-blocking socket");
    listener
}
