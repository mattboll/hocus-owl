//! `hocus-owl`, run as a person would.

use std::ffi::OsStr;
use std::io::{Read, Write};
use std::process::Stdio;
use std::time::{Duration, Instant};

use owl_bench::Helper;

use crate::Bench;

/// What `hocus-owl` printed, given `input`, and whether it succeeded.
pub fn hocus_owl(bench: &Bench, args: &[&str], input: &str) -> (String, bool) {
    hocus_owl_with(bench, args, input, &[])
}

/// [`hocus_owl`] with these variables added to the sandbox's.
pub fn hocus_owl_with(
    bench: &Bench,
    args: &[&str],
    input: &str,
    vars: &[(&str, &OsStr)],
) -> (String, bool) {
    let mut command = bench.sandbox.ours("hocus-owl");
    command
        .envs(vars.iter().copied())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut helper = Helper::spawn("hocus-owl", command);
    let mut stdin = helper.child().stdin.take().expect("piped");
    stdin.write_all(input.as_bytes()).unwrap();
    drop(stdin);
    let deadline = Instant::now() + Duration::from_secs(60);
    let status = loop {
        if let Some(status) = helper.ended() {
            break status;
        }
        assert!(Instant::now() < deadline, "hocus-owl did not end");
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut out = String::new();
    helper
        .child()
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    helper
        .child()
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    (out, status.success())
}
