//! Attachments as the reader shows and hands them (window-reading.md,
//! section 6; CONT-23): a name to show and a name to save, both from the
//! hostile name the mail gives; a badge from the real extension and the
//! content, never the Content-Type; programs only saved; a private copy
//! to open; a save that never writes over a file.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const PROGRAMS: &str = include_str!("programs.txt");
const WEBMAIL: &str = include_str!("webmail.txt");

/// A save name's bytes, at most.
const MOST_NAME: usize = 255;

/// What an attachment is, by its name and its first bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kind {
    /// `PDF`, `IMG`, `ZIP`, `EXE`.
    pub badge: String,
    pub image: bool,
    /// A program, a script, a desktop entry: only saved.
    pub program: bool,
}

fn listed(list: &'static str) -> impl Iterator<Item = &'static str> {
    list.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
}

/// A public webmail's domain: anyone's senders.
pub fn webmail(domain: &str) -> bool {
    let domain = domain.to_ascii_lowercase();
    listed(WEBMAIL).any(|d| d == domain)
}

/// Bidi controls (CONT-23): they make `gpj.exe` read `exe.jpg`.
fn bidi(c: char) -> bool {
    matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// The name to show: controls and bidi controls out, white space
/// collapsed; the window cuts it in its middle, its extension kept.
pub fn display_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut space = false;
    for c in name.chars() {
        if c.is_control() || bidi(c) {
            continue;
        }
        if c.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(c);
    }
    out
}

/// The name to save under: the last path component of the name shown,
/// no `/`, `\` or NUL, no leading dot, at most 255 bytes (its extension
/// kept).
pub fn save_name(name: &str, fallback: &str) -> String {
    let shown = display_name(name);
    let last = shown
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .replace('\0', "");
    let trimmed = last.trim_start_matches(['.', ' ']).trim_end();
    let name = if trimmed.is_empty() {
        fallback
    } else {
        trimmed
    };
    if name.len() <= MOST_NAME {
        return name.to_owned();
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if ext.len() < 16 => (stem, format!(".{ext}")),
        _ => (name, String::new()),
    };
    let mut cut = MOST_NAME - ext.len();
    while !stem.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}{ext}", &stem[..cut])
}

/// The real extension: the last one of the name shown, lower case.
fn extension(name: &str) -> Option<String> {
    let name = display_name(name);
    let (_, ext) = name.rsplit_once('.')?;
    let ext = ext.trim().to_ascii_lowercase();
    (!ext.is_empty() && ext.len() <= 12 && ext.chars().all(|c| c.is_ascii_alphanumeric()))
        .then_some(ext)
}

/// What `name` with these first `bytes` is.
pub fn kind(name: &str, bytes: &[u8]) -> Kind {
    let ext = extension(name);
    let sniffed = sniff(bytes);
    let program = matches!(sniffed, Some(Sniffed::Program | Sniffed::Script))
        || ext
            .as_deref()
            .is_some_and(|e| listed(PROGRAMS).any(|p| p == e));
    let image = sniffed == Some(Sniffed::Image);
    let badge = if sniffed == Some(Sniffed::Program) {
        "EXE".to_owned()
    } else if image {
        "IMG".to_owned()
    } else if sniffed == Some(Sniffed::Pdf) {
        "PDF".to_owned()
    } else {
        ext.as_deref()
            .map(|e| e.chars().take(4).collect::<String>().to_ascii_uppercase())
            .unwrap_or_else(|| "?".to_owned())
    };
    Kind {
        badge,
        image,
        program,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sniffed {
    Pdf,
    Image,
    /// Machine code: its badge says so, whatever its name.
    Program,
    /// A script or a desktop entry: its own extension's badge.
    Script,
}

fn sniff(bytes: &[u8]) -> Option<Sniffed> {
    let starts = |magic: &[u8]| bytes.starts_with(magic);
    if starts(b"%PDF-") {
        Some(Sniffed::Pdf)
    } else if starts(b"\x89PNG\r\n\x1a\n")
        || starts(b"\xff\xd8\xff")
        || starts(b"GIF87a")
        || starts(b"GIF89a")
        || (starts(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
    {
        Some(Sniffed::Image)
    } else if starts(b"MZ")
        || starts(b"\x7fELF")
        || starts(b"\xcf\xfa\xed\xfe")
        || starts(b"\xfe\xed\xfa\xcf")
        || starts(b"\xca\xfe\xba\xbe")
    {
        Some(Sniffed::Program)
    } else if starts(b"#!") || starts(b"[Desktop Entry]") {
        Some(Sniffed::Script)
    } else {
        None
    }
}

/// `bytes` written as a new file `name` in `folder`: under another name,
/// `name (2).pdf`, when one is there already. Never over a file.
pub fn write_new(folder: &Path, name: &str, bytes: &[u8], mode: u32) -> io::Result<PathBuf> {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem.to_owned(), format!(".{ext}")),
        _ => (name.to_owned(), String::new()),
    };
    for n in 1..1000 {
        let candidate = if n == 1 {
            folder.join(name)
        } else {
            folder.join(format!("{stem} ({n}){ext}"))
        };
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&candidate)
        {
            Ok(mut file) => {
                file.write_all(bytes)?;
                file.sync_all()?;
                return Ok(candidate);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "every free name is taken",
    ))
}

/// A private copy to open: `$XDG_RUNTIME_DIR/hocus-owl/open/`, `0700`, the
/// file read-only.
pub fn private_copy(open_dir: &Path, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(open_dir)?;
    // A folder made before with looser rights is tightened.
    fs::set_permissions(
        open_dir,
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )?;
    write_new(open_dir, name, bytes, 0o400)
}

/// `bytes` saved where the user chose: the name chosen, or a free one
/// beside it.
pub fn save(chosen: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let folder = chosen
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no folder"))?;
    let name = chosen
        .file_name()
        .map(|n| save_name(&n.to_string_lossy(), "attachment"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no name"))?;
    write_new(folder, &name, bytes, 0o644)
}

/// The user's Downloads folder, from `user-dirs.dirs` in `config_home`,
/// else `~/Downloads` when it is there.
pub fn downloads(home: &Path, config_home: &Path) -> Option<PathBuf> {
    let dirs = fs::read_to_string(config_home.join("user-dirs.dirs")).unwrap_or_default();
    let named = dirs.lines().find_map(|line| {
        let value = line.trim().strip_prefix("XDG_DOWNLOAD_DIR=")?;
        let value = value.trim().trim_matches('"');
        let path = match value.strip_prefix("$HOME") {
            Some(rest) => home.join(rest.trim_start_matches('/')),
            None => PathBuf::from(value),
        };
        path.is_absolute().then_some(path)
    });
    named.or_else(|| Some(home.join("Downloads")).filter(|p| p.is_dir()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_names_shown_and_saved_as_cont_23_says() {
        assert_eq!(display_name("../../.bashrc"), "../../.bashrc");
        assert_eq!(save_name("../../.bashrc", "x"), "bashrc");
        assert_eq!(display_name("ABC\u{202E}gpj.exe"), "ABCgpj.exe");
        assert_eq!(kind("ABC\u{202E}gpj.exe", b"").badge, "EXE");
        assert!(kind("ABC\u{202E}gpj.exe", b"").program);
        let padded = format!("invoice.pdf{}.exe", " ".repeat(200));
        assert_eq!(display_name(&padded), "invoice.pdf .exe");
        assert!(kind(&padded, b"").program);
        assert_eq!(save_name("<img src=x>.png", "x"), "<img src=x>.png");
        assert_eq!(save_name("a\\b/c\0d.txt", "x"), "cd.txt");
        assert_eq!(save_name("   ", "attachment"), "attachment");
        let long = format!("{}.pdf", "é".repeat(300));
        let saved = save_name(&long, "x");
        assert!(saved.len() <= 255 && saved.ends_with(".pdf"), "{saved}");
    }

    #[test]
    fn the_badge_comes_from_the_content_and_the_extension() {
        assert_eq!(kind("facture.pdf", b"%PDF-1.7").badge, "PDF");
        let fake = kind("facture.pdf", b"MZ\x90\x00");
        assert!(fake.program);
        assert_eq!(fake.badge, "EXE");
        assert!(kind("photo.jpg", b"\xff\xd8\xff\xe0").image);
        assert!(kind("lanceur.desktop", b"[Desktop Entry]").program);
        assert!(kind("run.sh", b"echo").program);
        let script = kind("notes.txt", b"#!/bin/sh");
        assert!(script.program);
        assert_eq!(script.badge, "TXT");
        assert_eq!(kind("notes", b"plain").badge, "?");
    }

    #[test]
    fn a_save_never_writes_over_a_file() {
        let dir = std::env::temp_dir().join(format!("owl-files-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let first = save(&dir.join("devis.pdf"), b"one").unwrap();
        let second = save(&dir.join("devis.pdf"), b"two").unwrap();
        assert_eq!(first, dir.join("devis.pdf"));
        assert_eq!(second, dir.join("devis (2).pdf"));
        assert_eq!(fs::read(&first).unwrap(), b"one");
        assert_eq!(fs::read(&second).unwrap(), b"two");
        fs::remove_file(&first).unwrap();
        fs::remove_file(&second).unwrap();
        fs::remove_dir(&dir).unwrap();
    }
}
