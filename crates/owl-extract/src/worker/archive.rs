//! Zip-based documents: DOCX, PPTX and ODT read from their XML; XLSX and
//! ODS through calamine (MIT). Every archive is checked before an entry is
//! read (spike 10, CONT-56): at most 10,000 entries, no entry unpacking to
//! more than 100 times its packed size, 200 MB unpacked in all, and what
//! is read goes through `take(limit + 1)`, so a header that lies about a
//! size gains nothing. An archive inside an archive is never opened: these
//! formats need one level, under the two the rules allow.

use std::io::{Cursor, Read};

use calamine::{Data, Reader as _};
use owl_extract::Hint;
use quick_xml::events::Event;
use zip::ZipArchive;
use zip::result::ZipError;

use super::{Found, Gathered};

pub const MAX_ENTRIES: usize = 10_000;
pub const MAX_RATIO: u64 = 100;
pub const MAX_UNPACKED: u64 = 200 << 20;

type Archive<'a> = ZipArchive<Cursor<&'a [u8]>>;

pub fn text(part: &[u8], _hint: &Hint) -> Found {
    let mut archive = match checked(part) {
        Ok(archive) => archive,
        Err(found) => return found,
    };
    let mut budget = MAX_UNPACKED;
    let has = |archive: &Archive<'_>, name: &str| archive.index_for_name(name).is_some();
    let entries: Vec<String> = if has(&archive, "word/document.xml") {
        vec!["word/document.xml".to_owned()]
    } else if has(&archive, "xl/workbook.xml") {
        return sheets(part);
    } else if has(&archive, "ppt/presentation.xml") {
        slides(&archive)
    } else if has(&archive, "content.xml") {
        match read(&mut archive, "mimetype", &mut budget) {
            Ok(Some(kind)) if kind.contains("opendocument.spreadsheet") => return sheets(part),
            Ok(_) => vec!["content.xml".to_owned()],
            Err(found) => return found,
        }
    } else {
        return Found::NoText("an archive, not a document".to_owned());
    };
    let mut out = Gathered::new();
    for name in entries {
        match read(&mut archive, &name, &mut budget) {
            Ok(Some(xml)) => xml_text(&xml, &mut out),
            Ok(None) => {}
            Err(found) => return found,
        }
        if out.full() {
            break;
        }
    }
    Found::Text(out.into_text())
}

/// The archive, once its directory passes the checks.
fn checked(part: &[u8]) -> Result<Archive<'_>, Found> {
    let mut archive = ZipArchive::new(Cursor::new(part))
        .map_err(|_| Found::NoText("not a readable zip".to_owned()))?;
    if archive.len() > MAX_ENTRIES {
        return Err(Found::Bomb(format!("{} entries", archive.len())));
    }
    let mut total: u64 = 0;
    for i in 0..archive.len() {
        let entry = archive
            .by_index_raw(i)
            .map_err(|_| Found::NoText("a damaged zip".to_owned()))?;
        let (size, packed) = (entry.size(), entry.compressed_size());
        if size > packed.max(1).saturating_mul(MAX_RATIO) {
            return Err(Found::Bomb(format!(
                "ratio {} ({packed} to {size} bytes)",
                size / packed.max(1)
            )));
        }
        total = total.saturating_add(size);
        if total > MAX_UNPACKED {
            return Err(Found::Bomb(format!("{total} bytes unpacked")));
        }
    }
    Ok(archive)
}

/// PPTX's slides in their order.
fn slides(archive: &Archive<'_>) -> Vec<String> {
    let mut slides: Vec<(u32, String)> = archive
        .file_names()
        .filter_map(Result::ok)
        .filter_map(|name| {
            let n = name
                .strip_prefix("ppt/slides/slide")?
                .strip_suffix(".xml")?
                .parse()
                .ok()?;
            Some((n, name.clone().into_owned()))
        })
        .collect();
    slides.sort();
    slides.into_iter().map(|(_, name)| name).collect()
}

/// An entry's text, within what is left of the budget. `None` when there
/// is no such entry.
fn read(archive: &mut Archive<'_>, name: &str, budget: &mut u64) -> Result<Option<String>, Found> {
    let entry = match archive.by_name(name) {
        Ok(entry) => entry,
        Err(ZipError::FileNotFound) => return Ok(None),
        Err(ZipError::UnsupportedArchive(_)) => {
            return Err(Found::NoText(
                "encrypted or an unknown compression".to_owned(),
            ));
        }
        Err(_) => return Err(Found::NoText("a damaged entry".to_owned())),
    };
    let mut bytes = Vec::new();
    entry
        .take(*budget + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Found::NoText("a damaged entry".to_owned()))?;
    if bytes.len() as u64 > *budget {
        return Err(Found::Bomb("more unpacked than declared".to_owned()));
    }
    *budget -= bytes.len() as u64;
    Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
}

/// The text of an Office or OpenDocument XML part: its characters as they
/// are (a word split across runs stays one word), a line at each
/// paragraph's end, a space for a tab or a cell.
fn xml_text(xml: &str, out: &mut Gathered) {
    let mut reader = quick_xml::Reader::from_str(xml);
    loop {
        match reader.read_event() {
            Ok(Event::Text(t)) => out.push(&t.xml10_content()),
            Ok(Event::CData(c)) => out.push(&c),
            Ok(Event::GeneralRef(r)) => {
                if let Some(c) = entity(&r) {
                    out.push(c.encode_utf8(&mut [0; 4]));
                }
            }
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                "p" | "h" => out.push("\n"),
                "tc" | "table-cell" => out.push(" "),
                _ => {}
            },
            Ok(Event::Empty(e)) => match e.local_name().as_ref() {
                "tab" | "s" => out.push(" "),
                "br" | "line-break" => out.push("\n"),
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => break,
            Ok(_) => {}
        }
        if out.full() {
            break;
        }
    }
}

/// XML's five entities and character references.
fn entity(r: &quick_xml::events::BytesRef<'_>) -> Option<char> {
    if let Ok(Some(c)) = r.resolve_char_ref() {
        return Some(c);
    }
    match r.as_ref() {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => None,
    }
}

/// XLSX, ODS and XLS through calamine: each sheet's cells, a tab between
/// them, a line a row. A zip's checks come first.
pub fn sheets(part: &[u8]) -> Found {
    if part.starts_with(b"PK")
        && let Err(found) = checked(part)
    {
        return found;
    }
    let Ok(mut book) = calamine::open_workbook_auto_from_rs(Cursor::new(part)) else {
        return Found::NoText("a spreadsheet not read".to_owned());
    };
    let mut out = Gathered::new();
    for name in book.sheet_names() {
        let Ok(range) = book.worksheet_range(&name) else {
            continue;
        };
        for row in range.rows() {
            let cells: Vec<String> = row
                .iter()
                .filter(|cell| !matches!(cell, Data::Empty))
                .map(ToString::to_string)
                .collect();
            if !cells.is_empty() {
                out.push(&cells.join("\t"));
                out.push("\n");
            }
            if out.full() {
                return Found::Text(out.into_text());
            }
        }
    }
    Found::Text(out.into_text())
}
