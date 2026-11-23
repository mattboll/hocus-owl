//! The workspace's own programs, which `cargo programs` builds beside the
//! test binaries: a test binary does not build them. A test fails, naming
//! the program, when one is missing or older than its sources. Their build
//! script (`program-build.rs`, beside this crate's manifest) makes cargo
//! rebuild them whenever such a source is touched, so the check holds.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Our program `name`, from the target folder the test binary runs from.
pub fn ours(name: &str) -> PathBuf {
    let test = std::env::current_exe().expect("the test binary's path");
    // target/<profile>/deps/<test binary>
    let profile = test
        .parent()
        .and_then(Path::parent)
        .expect("the test binary is under target/<profile>/deps");
    let path = profile.join(name);
    let built = fs::metadata(&path)
        .and_then(|m| m.modified())
        .unwrap_or_else(|_| {
            panic!(
                "this test needs `{name}`, which is not built at {}: run `cargo programs` first",
                path.display()
            )
        });
    if let Some(newer) = newer_source(&profile.join(format!("{name}.d")), built) {
        panic!(
            "`{name}` at {} is older than its sources ({} changed since): run `cargo programs` \
             first",
            path.display(),
            newer.display()
        );
    }
    path
}

/// A source changed after `built`, among those the dep-info file cargo
/// writes beside the program lists.
fn newer_source(dep_info: &Path, built: SystemTime) -> Option<PathBuf> {
    let text = fs::read_to_string(dep_info).ok()?;
    // `program: source source…`, a space in a path escaped.
    let (_, sources) = text.lines().next()?.split_once(": ")?;
    sources
        .replace("\\ ", "\0")
        .split_whitespace()
        .map(|source| PathBuf::from(source.replace('\0', " ")))
        .find(|source| {
            fs::metadata(source)
                .and_then(|m| m.modified())
                .is_ok_and(|at| at > built)
        })
}
