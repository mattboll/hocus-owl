//! The workspace's own programs, which `cargo programs` builds beside the
//! test binaries: a test binary does not build them. A test fails, naming
//! the program, when one is missing. After a change to a program's
//! sources, run `cargo programs` before the tests that start it (the full
//! suite's build, `--workspace`, builds them too). Their dates are no
//! guide: cargo keeps a build older than a source touched with its content
//! unchanged (a checkout, a merge), and a date check refused it (#98).

use std::path::{Path, PathBuf};

/// Our program `name`, from the target folder the test binary runs from.
pub fn ours(name: &str) -> PathBuf {
    let test = std::env::current_exe().expect("the test binary's path");
    // target/<profile>/deps/<test binary>
    let profile = test
        .parent()
        .and_then(Path::parent)
        .expect("the test binary is under target/<profile>/deps");
    let path = profile.join(name);
    if !path.is_file() {
        panic!(
            "this test needs `{name}`, which is not built at {}: run `cargo programs` first",
            path.display()
        );
    }
    path
}
