//! What the confined reader may read (owl-confine; decision 0003, "The
//! workers' confinement"): every font it could use unconfined, since a
//! mail's look depends on them, and nothing else.
//!
//! - fontconfig's own folders and the system's fonts ([`SYSTEM`]);
//! - the user's, as fontconfig's defaults place them: `$XDG_DATA_HOME/fonts`
//!   (`~/.local/share/fonts`), the legacy `~/.fonts`, and fontconfig's
//!   configuration (`$XDG_CONFIG_HOME/fontconfig`) and cache
//!   (`$XDG_CACHE_HOME/fontconfig`), from the variables the window passes
//!   (`owl_reader::FONT_ENV`); nothing else of the home folder;
//! - what a link in a font folder leads to out of them, when it is a font
//!   file or a folder holding some, resolved once at start: never a place
//!   in the home folder but the user's font folders.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// fontconfig's configuration (whose `conf.d` links into
/// `/usr/share/fontconfig`), the system's fonts and their cache.
const SYSTEM: [&str; 5] = [
    "/etc/fonts",
    "/usr/share/fontconfig",
    "/usr/share/fonts",
    "/usr/local/share/fonts",
    "/var/cache/fontconfig",
];

/// The system's font folders, the ones whose links are followed.
const SYSTEM_FONTS: [&str; 2] = ["/usr/share/fonts", "/usr/local/share/fonts"];

/// A walk's bounds: a font folder is a few levels deep, a few thousand
/// files.
const DEPTH: usize = 8;
const ENTRIES: usize = 50_000;

/// The kinds of file fontconfig reads as fonts.
const FONT_ENDINGS: [&str; 14] = [
    ".ttf", ".otf", ".ttc", ".otc", ".pfa", ".pfb", ".pcf", ".pcf.gz", ".bdf", ".bdf.gz", ".pfr",
    ".woff", ".woff2", ".dfont",
];

/// The paths to leave the reader, read-only, from its environment.
pub fn read_only() -> Vec<String> {
    let var = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let home = var("HOME");
    let under_home =
        |name: &str, default: &str| var(name).or_else(|| Some(home.as_ref()?.join(default)));
    let mut user_fonts = Vec::new();
    if let Some(data) = under_home("XDG_DATA_HOME", ".local/share") {
        user_fonts.push(data.join("fonts"));
    }
    if let Some(home) = &home {
        user_fonts.push(home.join(".fonts"));
    }
    let user_fonts: Vec<PathBuf> = user_fonts.into_iter().filter(|p| p.is_dir()).collect();
    let mut user = user_fonts.clone();
    for (name, default) in [("XDG_CONFIG_HOME", ".config"), ("XDG_CACHE_HOME", ".cache")] {
        if let Some(folder) = under_home(name, default).map(|f| f.join("fontconfig"))
            && folder.is_dir()
        {
            user.push(folder);
        }
    }

    let allowed: Vec<PathBuf> = SYSTEM
        .iter()
        .map(PathBuf::from)
        .chain(user.iter().cloned())
        .filter_map(|p| p.canonicalize().ok())
        .collect();
    let home = home.and_then(|h| h.canonicalize().ok());
    let mut targets = Vec::new();
    let mut budget = ENTRIES;
    for folder in SYSTEM_FONTS.iter().map(PathBuf::from).chain(user_fonts) {
        links_out(
            &folder,
            &allowed,
            home.as_deref(),
            DEPTH,
            &mut budget,
            &mut targets,
        );
    }

    SYSTEM
        .iter()
        .map(|p| (*p).to_owned())
        .chain(
            user.iter()
                .chain(&targets)
                .filter_map(|p| p.to_str().map(str::to_owned)),
        )
        .collect()
}

/// The fonts that links beneath `folder` lead to, out of `allowed` and out
/// of `home`.
fn links_out(
    folder: &Path,
    allowed: &[PathBuf],
    home: Option<&Path>,
    depth: usize,
    budget: &mut usize,
    targets: &mut Vec<PathBuf>,
) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            if depth > 0 {
                links_out(&path, allowed, home, depth - 1, budget, targets);
            }
        } else if kind.is_symlink()
            && let Ok(target) = path.canonicalize()
            && !allowed.iter().any(|a| target.starts_with(a))
            && !home.is_some_and(|h| target.starts_with(h))
            && (is_font(&target) || holds_fonts(&target))
            && !targets.contains(&target)
        {
            targets.push(target);
        }
    }
}

fn is_font(path: &Path) -> bool {
    path.is_file()
        && path
            .file_name()
            .and_then(OsStr::to_str)
            .map(str::to_ascii_lowercase)
            .is_some_and(|name| FONT_ENDINGS.iter().any(|end| name.ends_with(end)))
}

/// A folder with a font file in it, not below.
fn holds_fonts(path: &Path) -> bool {
    path.is_dir()
        && std::fs::read_dir(path)
            .map(|entries| entries.flatten().any(|e| is_font(&e.path())))
            .unwrap_or(false)
}
