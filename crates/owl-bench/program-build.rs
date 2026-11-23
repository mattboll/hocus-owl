//! The build script of each program the tests start (`cargo programs`):
//! rebuilds the program whenever a file of a workspace crate it uses is
//! newer than its last build, even when that file's content is unchanged,
//! as after `git checkout` then `git merge`.
//!
//! Cargo alone does not. A crate recompiled from such a file gives rustc
//! the same metadata, and rustc then leaves the `.rmeta` file as it was;
//! cargo judges each dependent crate by that file's date, so a build of
//! another feature set of the program, or a later command, finds it fresh
//! and puts back an executable older than the file. The tests refuse a
//! program older than its sources (owl-bench's `ours`): without this script
//! that check would fail with nothing to rebuild (#98).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// What a crate holds for its tests only, never built into a program.
const NOT_BUILT: [&str; 4] = ["tests", "fixtures", "benches", "examples"];

fn main() {
    let package = PathBuf::from(env("CARGO_MANIFEST_DIR"));
    let crates = package
        .parent()
        .unwrap_or_else(|| fail("the package is not under crates/"));
    // A dependency added to the program's manifest is watched from then on.
    watch(&package.join("Cargo.toml"));
    let mut seen = BTreeSet::new();
    let mut next = ours_in(&package.join("Cargo.toml"), crates);
    while let Some(name) = next.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let dir = crates.join(&name);
        next.extend(ours_in(&dir.join("Cargo.toml"), crates));
        let entries =
            std::fs::read_dir(&dir).unwrap_or_else(|e| fail(&format!("{}: {e}", dir.display())));
        for entry in entries {
            let entry = entry.unwrap_or_else(|e| fail(&format!("{}: {e}", dir.display())));
            if !NOT_BUILT.iter().any(|n| entry.file_name() == *n) {
                watch(&entry.path());
            }
        }
    }
}

/// The workspace crates a manifest depends on, for the program or for a
/// build script: those whose name is a folder of `crates/`. Optional ones
/// too: watching a crate a feature leaves out costs a rebuild at worst.
fn ours_in(manifest: &Path, crates: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(manifest)
        .unwrap_or_else(|e| fail(&format!("{}: {e}", manifest.display())));
    let mut used = false;
    let mut names = Vec::new();
    for line in text.lines().map(str::trim) {
        if let Some(header) = line.strip_prefix('[') {
            let header = header.trim_end_matches(']');
            // `[dependencies]`, `[build-dependencies]`, their
            // `[target.'cfg(…)'.…]` forms; never `[dev-dependencies]`.
            let section = header.rsplit('.').next().unwrap_or(header);
            used = section == "dependencies" || section == "build-dependencies";
            continue;
        }
        let name = line.split(['.', '=', ' ']).next().unwrap_or_default();
        if used && !name.is_empty() && crates.join(name).join("Cargo.toml").is_file() {
            names.push(name.to_owned());
        }
    }
    names
}

fn watch(path: &Path) {
    println!("cargo::rerun-if-changed={}", path.display());
}

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| fail(&format!("{name} is not set")))
}

fn fail(why: &str) -> ! {
    eprintln!("program-build: {why}");
    std::process::exit(1);
}
