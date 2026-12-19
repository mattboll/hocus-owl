//! The reader confined (decision 0003, "The workers' confinement"): no
//! file of the home folder, no socket, whatever layer the machine gives it;
//! its fonts still there. That it still draws text: reading.rs.

use std::path::{Path, PathBuf};

use owl_bench::{
    Confine, Layer, Probe, Sandbox, check_serving_layer, probe_confinement, probe_confinement_with,
};
use owl_reader::Isolation;

use crate::common::Session;

/// `system_fonts FAMILIES LOADED`: at least one system face loads, confined.
fn assert_fonts(probe: &Probe) {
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

fn bundled(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fonts")
        .join(name)
}

/// A font folder of the user's in the sandbox's home folder, beside the
/// file the probe must not read: `~/.fonts`, since the sandbox's
/// `XDG_DATA_HOME` is out of its home folder.
fn user_fonts(sandbox: &Sandbox) -> PathBuf {
    let folder = sandbox.home().join(".fonts");
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn loads(probe: &Probe, family: &str) -> bool {
    probe
        .line("loaded_families")
        .split('|')
        .any(|f| f == family)
}

/// A font in the user's own folder is seen, confined; the file beside it
/// in the home folder is not (`probe_confinement` reads it).
#[test]
fn the_users_fonts_are_seen_and_nothing_else_of_the_home_folder() {
    for how in [Confine::AsServing, Confine::Fallback] {
        let probe = probe_confinement_with(owl_reader::PROGRAM, how, |sandbox| {
            std::fs::copy(
                bundled("Literata-Regular.ttf"),
                user_fonts(sandbox).join("Literata-Regular.ttf"),
            )
            .unwrap();
        });
        assert!(
            loads(&probe, "Literata"),
            "{how:?}: {}",
            probe.line("loaded_families")
        );
    }
}

/// A font a link in a font folder leads to, out of the font folders and
/// of the home folder, is seen, confined.
#[test]
fn a_font_behind_a_link_out_of_a_font_folder_is_seen() {
    for how in [Confine::AsServing, Confine::Fallback] {
        let probe = probe_confinement_with(owl_reader::PROGRAM, how, |sandbox| {
            let elsewhere = sandbox.root().join("elsewhere");
            std::fs::create_dir(&elsewhere).unwrap();
            let font = elsewhere.join("Manrope-Regular.ttf");
            std::fs::copy(bundled("Manrope-Regular.ttf"), &font).unwrap();
            std::os::unix::fs::symlink(&font, user_fonts(sandbox).join("manrope.ttf")).unwrap();
        });
        assert!(
            loads(&probe, "Manrope"),
            "{how:?}: {}",
            probe.line("loaded_families")
        );
    }
}

/// The reader the window runs, not its probe: it says a layer that holds,
/// the empty root wherever CI's machine allows it, and its root, seen from
/// here, is the empty one.
#[test]
fn the_serving_reader_is_confined() {
    let session = Session::start();
    let pid = session.reader.id().expect("the reader runs");
    let isolation = session.reader.isolation();
    check_serving_layer(
        owl_reader::PROGRAM,
        match isolation {
            Isolation::Namespaces => Layer::EmptyRoot,
            Isolation::Landlock { errno, abi } => Layer::Landlock { errno, abi },
            Isolation::Refused { errno } => Layer::Refused { errno, abi: 0 },
        },
    );
    match isolation {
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
