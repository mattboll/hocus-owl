//! The worker's side: what the bytes are, checked against what the parent
//! said, then each kind's reader. Images are never decoded (spike 10's
//! huge PNG); legacy Word, encrypted files and OCR give no text.

mod archive;
mod pdf;
mod text;

use owl_extract::{Hint, MAX_OUT};

/// What the worker found.
pub enum Found {
    Text(String),
    /// A calendar part's events (gmail-misses.md section 6.3), and its
    /// words to index.
    Calendar(owl_extract::Calendar),
    /// Why there is no text, for the logs.
    NoText(String),
    /// Why the archive was refused.
    Bomb(String),
}

/// What the bytes are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Pdf,
    Zip,
    /// A compound file: legacy Office, or an encrypted new one.
    Compound,
    Image,
    Html,
    Calendar,
    Text,
    Other,
}

pub fn extract(part: &[u8], hint: &Hint) -> Found {
    match kind(part, hint) {
        Kind::Pdf => pdf::text(part),
        Kind::Zip => archive::text(part, hint),
        Kind::Compound if is(hint, &["application/vnd.ms-excel"], &["xls"]) => {
            archive::sheets(part)
        }
        Kind::Compound => Found::NoText("legacy or encrypted Office file".to_owned()),
        Kind::Image => Found::NoText("image".to_owned()),
        Kind::Html => Found::Text(text::html(part)),
        Kind::Calendar => match owl_extract::calendar::read(part) {
            Some((events, text)) => Found::Calendar(owl_extract::Calendar { text, events }),
            // A broken ICS: no card, its text as any text's.
            None => Found::Text(text::plain(part)),
        },
        Kind::Text => Found::Text(text::plain(part)),
        Kind::Other => Found::NoText(format!("a kind not read: {}", hint.mime_type)),
    }
}

/// By the bytes first: a name or a type can lie, a signature less so.
fn kind(part: &[u8], hint: &Hint) -> Kind {
    let head = part.get(..1024).unwrap_or(part);
    let starts = |magic: &[u8]| part.starts_with(magic);
    if head.windows(5).any(|w| w == b"%PDF-") {
        return Kind::Pdf;
    }
    if starts(b"PK\x03\x04") || starts(b"PK\x05\x06") {
        return Kind::Zip;
    }
    if starts(b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1") {
        return Kind::Compound;
    }
    let image = starts(b"\x89PNG")
        || starts(b"\xFF\xD8\xFF")
        || starts(b"GIF8")
        || starts(b"BM")
        || starts(b"II*\0")
        || starts(b"MM\0*")
        || (starts(b"RIFF") && part.get(8..12) == Some(b"WEBP"))
        || part.get(4..8) == Some(b"ftyp");
    if image || hint.mime_type.starts_with("image/") {
        return Kind::Image;
    }
    if is(
        hint,
        &["text/html", "application/xhtml+xml"],
        &["html", "htm", "xhtml"],
    ) {
        return Kind::Html;
    }
    if is(
        hint,
        &["text/calendar", "application/ics"],
        &["ics", "ical", "ifb"],
    ) {
        return Kind::Calendar;
    }
    let texts = [
        "txt", "text", "csv", "tsv", "md", "log", "ics", "vcf", "json", "xml",
    ];
    if hint.mime_type.starts_with("text/") || is(hint, &[], &texts) {
        return Kind::Text;
    }
    Kind::Other
}

fn is(hint: &Hint, types: &[&str], extensions: &[&str]) -> bool {
    types.contains(&hint.mime_type.as_str())
        || hint
            .extension
            .as_deref()
            .is_some_and(|ext| extensions.contains(&ext))
}

/// Text gathered up to the cap: once full, readers stop.
pub struct Gathered {
    text: String,
}

impl Gathered {
    pub fn new() -> Gathered {
        Gathered {
            text: String::new(),
        }
    }

    pub fn push(&mut self, s: &str) {
        if self.full() {
            return;
        }
        self.text.push_str(s);
    }

    pub fn full(&self) -> bool {
        self.text.len() > MAX_OUT
    }

    pub fn into_text(self) -> String {
        owl_extract::capped(self.text)
    }
}
