//! The reader confined (decision 0003, "The workers' confinement"): no
//! file of the home folder, no socket, whatever layer the machine gives it;
//! its fonts still there. That it still draws text: reading.rs.

use owl_bench::{Confine, probe_confinement};
use owl_reader::Isolation;

use crate::common::Session;

/// `system_fonts FAMILIES LOADED`: at least one system face loads, confined.
fn assert_fonts(probe: &owl_bench::Probe) {
    let counts: Vec<usize> = probe
        .line("system_fonts")
        .split(' ')
        .map(|n| n.parse().expect("a count"))
        .collect();
    assert!(
        counts.len() == 2 && counts[1] >= 1,
        "the confined reader loads no system font: {counts:?}"
    );
}

#[test]
fn the_reader_reads_no_file_and_reaches_no_socket() {
    let probe = probe_confinement(owl_reader::PROGRAM, Confine::AsServing);
    assert_fonts(&probe);
}

#[test]
fn its_fallback_holds_the_same_promises() {
    let probe = probe_confinement(owl_reader::PROGRAM, Confine::Fallback);
    assert_fonts(&probe);
}

/// The reader the window runs, not its probe: it says a layer that holds,
/// and its root, seen from here, is the empty one.
#[test]
fn the_serving_reader_is_confined() {
    let session = Session::start();
    let pid = session.reader.id().expect("the reader runs");
    match session.reader.isolation() {
        Isolation::Namespaces => {
            let mut root: Vec<String> = std::fs::read_dir(format!("/proc/{pid}/root"))
                .unwrap_or_else(|e| panic!("the reader's root: {e}"))
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            root.sort();
            for entry in &root {
                assert!(
                    ["etc", "usr", "var"].contains(&entry.as_str()),
                    "the reader's root holds {entry}: {root:?}"
                );
            }
        }
        Isolation::Landlock { .. } => {}
        Isolation::Refused { errno } => {
            panic!("the reader runs unconfined: namespaces refused (errno {errno}), no Landlock")
        }
    }
}
