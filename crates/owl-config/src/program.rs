//! Where this program is, and the others beside it (daily-use.md, section
//! 2.2): read once, at the program's start, from `/proc/self/exe`, which
//! resolves `/usr/bin/hocus-owl` to `/usr/libexec/hocus-owl/`. Read at
//! start, because once dpkg replaced a running program `/proc/self/exe`
//! names `…/hocus-owl-window (deleted)`: a path to run again never comes
//! from it then.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// What the kernel adds to a program's link once its file is gone.
const DELETED: &str = " (deleted)";

static ME: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Reads this program's path now, before anything could replace it. Each
/// program's `main` calls it first; a later call changes nothing.
pub fn read_at_start() {
    me();
}

/// This program's path, as it was at its start; `None` when the system
/// would not say.
pub fn me() -> Option<&'static Path> {
    ME.get_or_init(|| {
        let link = std::fs::read_link("/proc/self/exe")
            .or_else(|_| std::env::current_exe())
            .ok()?;
        let text = link.to_string_lossy();
        Some(match text.strip_suffix(DELETED) {
            Some(gone) => PathBuf::from(gone),
            None => link,
        })
    })
    .as_deref()
}

/// The program `name` in this program's folder: the five side by side, in
/// `/usr/libexec/hocus-owl/` or a build's `target/<profile>/`.
pub fn beside(name: &str) -> PathBuf {
    match me() {
        Some(me) => me.with_file_name(name),
        None => PathBuf::from(name),
    }
}
