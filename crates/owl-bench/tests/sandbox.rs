use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use owl_bench::{Sandbox, alive, find_program};

#[test]
fn programs_see_only_the_sandbox() {
    let sandbox = Sandbox::new();
    let out = sandbox.command("env").output().expect("env runs");
    let vars: BTreeMap<String, String> = String::from_utf8(out.stdout)
        .expect("UTF-8")
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
    let names: Vec<&str> = vars.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            "HOME",
            "LANG",
            "PATH",
            "TZ",
            "XDG_CACHE_HOME",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_RUNTIME_DIR",
            "XDG_STATE_HOME"
        ],
        "no session bus, nothing of the developer's"
    );
    let root = sandbox.root().to_str().unwrap();
    for (name, value) in &vars {
        if name == "HOME" || name.starts_with("XDG_") {
            assert!(value.starts_with(root), "{name}={value} is outside {root}");
        }
    }
    assert_eq!(vars["TZ"], "UTC");
    assert_eq!(vars["LANG"], "C.UTF-8");
    // Room for a socket's name under the 108 bytes of its path.
    assert!(
        vars["XDG_RUNTIME_DIR"].len() < 32,
        "{}",
        vars["XDG_RUNTIME_DIR"]
    );
    // In-process lookups get the sandbox's variables only.
    assert_eq!(sandbox.var("DBUS_SESSION_BUS_ADDRESS"), None);
    assert_eq!(sandbox.var("HOME"), Some(sandbox.home().into_os_string()));
}

#[test]
fn a_missing_program_is_named() {
    let missing = find_program("owl-bench-no-such-program").unwrap_err();
    assert!(
        missing.to_string().contains("`owl-bench-no-such-program`"),
        "{missing}"
    );
}

/// Killed, not ended: the kernel's parent-death signal must stop what the
/// test started.
#[test]
fn a_killed_test_leaves_no_helper() {
    let mut test = Command::new(std::env::current_exe().unwrap())
        .args([
            "sandbox::holds_helpers",
            "--exact",
            "--ignored",
            "--nocapture",
        ])
        .env("OWL_BENCH_HOLD", "1")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut root = None;
    let mut pids = Vec::new();
    for line in BufReader::new(test.stdout.take().unwrap()).lines() {
        let line = line.unwrap();
        if let Some(path) = line.strip_prefix("root ") {
            root = Some(PathBuf::from(path));
        } else if let Some(list) = line.strip_prefix("pids ") {
            pids = list.split(' ').map(|p| p.parse::<u32>().unwrap()).collect();
            break;
        }
    }
    assert!(
        pids.len() > 3,
        "the held test did not start its keyring and Dovecot: {pids:?}"
    );
    assert!(pids.iter().all(|pid| alive(*pid)));

    test.kill().unwrap();
    test.wait().unwrap();

    // Dovecot's processes end on their own once their master is killed.
    let deadline = Instant::now() + Duration::from_secs(10);
    while pids.iter().any(|pid| alive(*pid)) {
        assert!(
            Instant::now() < deadline,
            "a helper outlived its killed test: {pids:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    // Its sandbox was never dropped.
    let root = root.expect("the held test said its sandbox");
    assert!(root.starts_with("/tmp") && root.to_str().unwrap().contains("/owl-"));
    std::fs::remove_dir_all(&root).unwrap();
}

#[tokio::test]
#[ignore = "started, then killed, by a_killed_test_leaves_no_helper"]
async fn holds_helpers() {
    if std::env::var_os("OWL_BENCH_HOLD").is_none() {
        return;
    }
    let sandbox = Sandbox::new();
    let keyring = sandbox.keyring().await;
    let dovecot = sandbox.dovecot();
    println!("root {}", sandbox.root().display());
    let mut pids = vec![keyring.pid(), keyring.bus().pid()];
    pids.extend(dovecot.pids());
    let pids: Vec<String> = pids.iter().map(u32::to_string).collect();
    println!("pids {}", pids.join(" "));
    std::io::stdout().flush().unwrap();
    tokio::time::sleep(Duration::from_secs(60)).await;
}
