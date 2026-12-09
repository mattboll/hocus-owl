//! Children of the program before (#232): one this process holds no
//! handle of, as after an `execve`, is waited for once it ends.

use std::io::Write;
use std::process::{Command, Stdio};

#[tokio::test(flavor = "current_thread")]
async fn a_child_no_one_holds_is_waited_for_once_it_ends() {
    // Started and let go: a std child dropped is never waited for.
    let mut child = Command::new("/bin/sh")
        .args(["-c", "read -r _"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let pid = child.id();
    let mut input = child.stdin.take().unwrap();
    drop(child);
    assert_eq!(owl_link::children::inherited(), vec![pid]);

    owl_link::children::reap_inherited();
    // It ends by itself, on its line.
    input.write_all(b"\n").unwrap();
    drop(input);
    assert!(owl_bench::reaped(pid).await, "the child stays a zombie");
}
