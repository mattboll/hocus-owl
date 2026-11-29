//! Signatures with an image or HTML (richer-writing.md, section 2): the
//! one an address keeps in the account's folder, and the one Gmail's page
//! or app put in a mail it sent ("Reprendre ta signature de Gmail").
//!
//! Logs never hold a signature (it holds names, addresses, phone
//! numbers): counts and sizes only.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use mail_parser::MessageParser;
use owl_compose::{Signature, SignatureImage};
use owl_sanitize::signature::{self as clean, Remote, Removed};

/// How many of the newest mails Gmail sent from the address are looked at.
pub(crate) const LOOKED_AT: u32 = 200;
pub(crate) const MAX_IMAGES: usize = 3;
/// The images of a signature together, in bytes.
pub(crate) const MAX_IMAGES_BYTES: usize = 1024 * 1024;
const HTML: &str = "signature.html";

/// What was found in a mail Gmail sent: shown, nothing kept before "La
/// garder" (section 2.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    /// Cleaned; its `cid:` images as `data:` from the mail's parts, its
    /// remote ones named in `remote`, not fetched.
    pub html: String,
    pub removed: Removed,
    pub remote: Vec<Remote>,
    /// The mail's, seconds since the epoch.
    pub date: i64,
    /// Its first recipient, as its To field names them.
    pub to: Option<String>,
    /// The `skip` that asks for the next older different block ("Une
    /// autre").
    pub next: usize,
}

/// The first block, after `skip` different ones, in `mails` (raw bytes
/// and date, newest first): written by Gmail (its Message-ID), outside
/// any quote.
pub(crate) fn find(mails: impl IntoIterator<Item = (Vec<u8>, i64)>, skip: usize) -> Option<Found> {
    let mut seen: Vec<String> = Vec::new();
    for (raw, date) in mails {
        let Some(message) = MessageParser::default().parse(&raw[..]) else {
            continue;
        };
        let by_gmail = message.message_id().is_some_and(|id| {
            id.trim_end_matches('>')
                .to_ascii_lowercase()
                .ends_with("@mail.gmail.com")
        });
        if !by_gmail {
            continue;
        }
        let Some(block) = message
            .body_html(0)
            .and_then(|html| owl_sanitize::gmail_block(&html))
        else {
            continue;
        };
        let Ok(cleaned) = clean::clean(&block) else {
            continue;
        };
        if seen.contains(&cleaned.html) {
            continue;
        }
        seen.push(cleaned.html.clone());
        if seen.len() <= skip {
            continue;
        }
        // A `cid:` image from the mail's own parts.
        let html = clean::resolve(&cleaned.html, &|src| {
            let Some(cid) = src
                .get(4..)
                .filter(|_| src[..4].eq_ignore_ascii_case("cid:"))
            else {
                return Some(src.to_owned());
            };
            let part = message.parts().find(|p| {
                p.content_id()
                    .is_some_and(|id| id.trim_matches(['<', '>']).eq_ignore_ascii_case(cid))
            })?;
            let bytes = part.decoded();
            let mime = image_type(&bytes)?;
            Some(format!("data:{mime};base64,{}", STANDARD.encode(&bytes)))
        });
        let to = message.to().and_then(|to| to.first()).and_then(|a| {
            a.name()
                .map(str::to_owned)
                .or_else(|| a.address().map(str::to_owned))
        });
        return Some(Found {
            html,
            removed: cleaned.removed,
            remote: cleaned.remote,
            date,
            to,
            next: seen.len(),
        });
    }
    None
}

/// An image's type from its first bytes: PNG, JPEG or GIF only (no SVG:
/// it can carry script).
pub(crate) fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else {
        None
    }
}

fn extension(mime: &str) -> &'static str {
    match mime {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        _ => "gif",
    }
}

/// Why a signature is not kept, said before anything is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refused {
    TooLong {
        chars: usize,
    },
    TooManyImages {
        count: usize,
    },
    TooHeavy {
        bytes: usize,
    },
    /// Not PNG, JPEG or GIF.
    NotAnImage {
        index: usize,
    },
    Disk(String),
}

/// Where an address's signature is kept: the account's folder,
/// `signatures/<address>/`.
pub(crate) fn dir(account_dir: &Path, address: &str) -> PathBuf {
    account_dir
        .join("signatures")
        .join(address.trim().to_lowercase().replace(['/', '\\'], "_"))
}

/// Keeps `cleaned` (a [`clean::clean`]'s HTML) with `images`, each the
/// source it has there and its bytes (a `data:` image is decoded here),
/// after the limits are checked again. Each image is named by its content
/// hash; the HTML refers to it by `cid:`. Gives what the plain part
/// carries.
pub(crate) fn keep(
    dir: &Path,
    cleaned: &str,
    fetched: &[(String, Vec<u8>)],
) -> Result<String, Refused> {
    let mut images: Vec<(String, Vec<u8>)> = Vec::new();
    for src in clean::image_sources(cleaned) {
        let bytes = if let Some(data) = src.split_once(";base64,").map(|(_, d)| d) {
            STANDARD.decode(data.trim()).ok()
        } else {
            fetched
                .iter()
                .find(|(s, _)| *s == src)
                .map(|(_, b)| b.clone())
        };
        if let Some(bytes) = bytes
            && !images.iter().any(|(s, _)| *s == src)
        {
            images.push((src, bytes));
        }
    }
    if images.len() > MAX_IMAGES {
        return Err(Refused::TooManyImages {
            count: images.len(),
        });
    }
    let bytes: usize = images.iter().map(|(_, b)| b.len()).sum();
    if bytes > MAX_IMAGES_BYTES {
        return Err(Refused::TooHeavy { bytes });
    }
    let mut named = Vec::new();
    for (index, (src, bytes)) in images.iter().enumerate() {
        let mime = image_type(bytes).ok_or(Refused::NotAnImage { index })?;
        let file = format!("{}.{}", owl_store::hash_of(bytes), extension(mime));
        named.push((src.clone(), file, bytes));
    }
    let html = clean::keep(cleaned, &|src| {
        named
            .iter()
            .find(|(s, _, _)| s == src)
            .map(|(_, file, _)| format!("cid:{file}"))
    });
    let chars = html.chars().count();
    if chars > clean::MAX_HTML {
        return Err(Refused::TooLong { chars });
    }
    let disk = |e: io::Error| Refused::Disk(e.to_string());
    fs::create_dir_all(dir).map_err(disk)?;
    for (_, file, bytes) in &named {
        write_whole(dir, file, bytes).map_err(disk)?;
    }
    write_whole(dir, HTML, html.as_bytes()).map_err(disk)?;
    // The images the new HTML no longer names.
    for entry in fs::read_dir(dir).map_err(disk)? {
        let name = entry.map_err(disk)?.file_name();
        let name = name.to_string_lossy();
        if name != HTML && !named.iter().any(|(_, file, _)| *file == name) {
            fs::remove_file(dir.join(&*name)).map_err(disk)?;
        }
    }
    tracing::info!(images = named.len(), bytes, chars, "a signature kept");
    Ok(clean::plain(&html))
}

/// Back to a text signature: the HTML and its images go.
pub(crate) fn forget(dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The address's signature as the message carries it: the kept HTML and
/// its images, with `text` (the configuration's plain-text version);
/// `text` alone when no HTML is kept.
pub(crate) fn load(dir: &Path, text: &str) -> Signature {
    let Ok(html) = fs::read_to_string(dir.join(HTML)) else {
        return Signature::plain(text);
    };
    let mut images = Vec::new();
    for src in clean::image_sources(&html) {
        let Some(file) = src.strip_prefix("cid:") else {
            continue;
        };
        // Our own names only: a hash and an extension, nothing to climb.
        if file.contains(['/', '\\']) || file.starts_with('.') {
            continue;
        }
        let Ok(bytes) = fs::read(dir.join(file)) else {
            continue;
        };
        let Some(mime) = image_type(&bytes) else {
            continue;
        };
        images.push(SignatureImage {
            reference: file.to_owned(),
            name: format!("signature-{}.{}", images.len() + 1, extension(mime)),
            mime_type: mime.to_owned(),
            bytes,
        });
    }
    Signature {
        text: text.to_owned(),
        html: Some(html),
        images,
    }
}

/// Until the composer shows the signature as a block (section 2.6), the
/// plain one [`owl_compose::signed`] put under a draft's text is taken
/// out of it when the message is built and sent as the address's block,
/// with its HTML and images when it has some. A signature the user took
/// out of the text, or changed, stays as typed: nothing is added.
pub(crate) fn sign(draft: &mut owl_compose::Draft, account_dir: &Path, plain: &str) {
    if plain.trim().is_empty() {
        return;
    }
    let text = owl_compose::unsigned(&draft.text, plain);
    if text.len() == draft.text.len() {
        return;
    }
    draft.text = text.to_owned();
    draft.signature = Some(load(&dir(account_dir, &draft.from.address), plain));
}

/// A temporary file, `fsync`, `rename`, then the folder's `fsync`: as
/// every store file is written.
fn write_whole(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let temporary = dir.join(format!(".{name}.new"));
    let mut file = File::create(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(&temporary, dir.join(name))?;
    File::open(dir)?.sync_all()
}

#[cfg(test)]
mod tests;
