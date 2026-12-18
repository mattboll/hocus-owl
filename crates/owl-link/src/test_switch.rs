//! The tests' switches: the `OWL_TEST_*` variables a test sets to aim a
//! program at its own servers, shorten a wait or make it say another
//! version (docs/dev/reference.md, "Test-only features"). Read in debug
//! builds only, which the tests and `cargo programs` build: the package is
//! a release build (`packaging/deb/build.sh`), which reads none of them,
//! whatever its environment says, and in whose programs
//! `packaging/deb/check.sh` finds no switch's name.

use std::ffi::OsString;

/// A switch's value in a debug build; `None` in a release build, or when
/// it is unset or not UTF-8. Inlined, so that a release build keeps
/// neither the read nor the switch's name.
#[inline(always)]
pub fn var(name: &str) -> Option<String> {
    if cfg!(debug_assertions) {
        std::env::var(name).ok()
    } else {
        None
    }
}

/// [`var`], for a path or a program.
#[inline(always)]
pub fn var_os(name: &str) -> Option<OsString> {
    if cfg!(debug_assertions) {
        std::env::var_os(name)
    } else {
        None
    }
}
