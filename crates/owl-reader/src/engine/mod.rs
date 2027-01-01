//! The reader process's side (decision 0003, section 6): it confines
//! itself (owl-confine), sets its fonts up, says `ready`, then serves the window's
//! requests one at a time on its standard input and output. A mail the
//! engine fails on (Blitz is beta: it panics) is dropped and answered with
//! an error; the process goes on.

mod breaks;
mod clean;
mod colour;
mod doc;
mod fold;
mod font_files;
mod fonts;
mod inspect;
mod marks;
mod normal;
mod plain;
mod print;
mod quirks;
mod select;
mod sort;
mod tables;

use std::collections::HashMap;
use std::io::{self, BufReader, BufWriter, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::ExitCode;

use blitz_dom::FontContext;
use peniko::Color;

use crate::protocol::{
    self, Body, ErrorCode, Event, Isolation, LaidOut, Link, Load, Request, Theme,
};
use doc::{Doc, Page, Pane, Source};
use quirks::Mode;
use sort::Kind;

/// html2text's width for the `t` view: wide, so that sentences stay whole
/// and the page wraps them (owl-mime's choice).
const TEXT_COLUMNS: usize = 400;

/// What stands for a domain in the window's words after a deceptive link.
const DOMAIN: &str = "{domain}";

/// Confines the process (owl-confine): an empty root holding the fonts
/// only, else Landlock over them; no socket. Called first, while the
/// process has one thread (the kernel refuses a user namespace to a
/// threaded process), before the first byte of a mail is read.
fn confine() -> Isolation {
    let read_only = font_files::read_only();
    let read_only: Vec<&str> = read_only.iter().map(String::as_str).collect();
    isolation(owl_confine::enter(&read_only))
}

fn isolation(layer: owl_confine::Layer) -> Isolation {
    match layer {
        owl_confine::Layer::EmptyRoot => Isolation::Namespaces,
        owl_confine::Layer::Landlock { errno, abi } => Isolation::Landlock { errno, abi },
        owl_confine::Layer::Refused { errno, .. } => Isolation::Refused { errno },
    }
}

/// An HTML mail's page as Blitz is given it, cleaned, in the light theme,
/// for a body `width` wide; its doctype is the one that puts a browser in
/// the mail's mode, where the passes stand in for that mode
/// (`quirks`). The reference mails' boxes are measured in a browser on
/// it (`examples/reference-page.rs`, `tests/reference/measure.py`): their
/// test then compares Blitz and the passes with a browser on the same
/// page, whatever the cleaning does.
///
/// One declaration differs: the card's `overflow-wrap: anywhere`
/// (CONT-60) is `break-word` there. Both break a word too long for its
/// line; `anywhere` also lets a browser narrow a column to a letter,
/// which the widths pass (`tables`) undoes for Blitz: a cell as wide as
/// its widest word is what `break-word` gives.
pub fn reference_page(html: &str, width: u32) -> String {
    let cleaned = clean::clean(html, &HashMap::new(), &HashMap::new());
    let page = clean::page(&cleaned, Theme::Light, width).replacen(
        "overflow-wrap:anywhere",
        "overflow-wrap:break-word",
        1,
    );
    let rest = page.strip_prefix("<!doctype html>").unwrap_or(&page);
    match cleaned.mode {
        Mode::Standards => page,
        Mode::LimitedQuirks => format!(
            "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Transitional//EN\" \
             \"http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd\">{rest}"
        ),
        Mode::Quirks => rest.to_owned(),
    }
}

/// The confinement probe (owl-confine's `probe`), with the reader's
/// folders; its own line says what fonts it found, confined.
pub fn probe(args: impl Iterator<Item = String>) -> ExitCode {
    let read_only = font_files::read_only();
    let read_only: Vec<&str> = read_only.iter().map(String::as_str).collect();
    owl_confine::probe(args, &read_only, fonts::probe)
}

/// Runs the reader until its input ends.
pub fn serve() -> ExitCode {
    let isolation = confine();
    // A panic is the engine's, on one mail: answered, never printed (its
    // message could quote the mail).
    std::panic::set_hook(Box::new(|_| {}));
    let fonts = fonts::context();
    let mut input = BufReader::new(io::stdin().lock());
    let mut output = BufWriter::new(io::stdout().lock());
    let mut docs: HashMap<u64, Doc> = HashMap::new();
    if send(&mut output, &[Event::Ready { isolation }]).is_err() {
        return ExitCode::FAILURE;
    }
    loop {
        let (kind, payload) = match protocol::read_frame(&mut input) {
            Ok(Some(frame)) => frame,
            // The window is gone, or wrote nonsense: nothing more to do.
            Ok(None) => return ExitCode::SUCCESS,
            Err(_) => return ExitCode::FAILURE,
        };
        let events = match Request::decode(kind, &payload) {
            Ok(request) => {
                let doc = doc_of(&request);
                match catch_unwind(AssertUnwindSafe(|| handle(&mut docs, &fonts, request))) {
                    Ok(events) => events,
                    Err(_) => {
                        docs.remove(&doc);
                        vec![Event::Error {
                            doc: Some(doc),
                            code: ErrorCode::Render,
                        }]
                    }
                }
            }
            Err(_) => vec![Event::Error {
                doc: None,
                code: ErrorCode::BadRequest,
            }],
        };
        if send(&mut output, &events).is_err() {
            return ExitCode::FAILURE;
        }
    }
}

fn send(output: &mut impl Write, events: &[Event]) -> io::Result<()> {
    for event in events {
        protocol::write_frame(output, &event.encode()?)?;
    }
    output.flush()
}

fn doc_of(request: &Request) -> u64 {
    match request {
        Request::Load(load) => load.doc,
        Request::Paint { doc, .. }
        | Request::Pointer { doc, .. }
        | Request::FocusLink { doc, .. }
        | Request::Drop { doc }
        | Request::FindIn { doc, .. } => *doc,
        Request::Print(print) => print.job,
    }
}

fn handle(docs: &mut HashMap<u64, Doc>, fonts: &FontContext, request: Request) -> Vec<Event> {
    let unknown = |doc| {
        vec![Event::Error {
            doc: Some(doc),
            code: ErrorCode::UnknownDoc,
        }]
    };
    match request {
        Request::Load(load) => {
            let id = load.doc;
            // The old layout goes first: a reload must not hold two.
            docs.remove(&id);
            let (doc, laid_out) = lay_out(load, fonts);
            docs.insert(id, doc);
            vec![Event::LaidOut(Box::new(laid_out))]
        }
        Request::Paint { doc, y, height } => match docs.get_mut(&doc) {
            Some(d) => d.paint(y, height).into_iter().map(Event::Tile).collect(),
            None => unknown(doc),
        },
        Request::Pointer { doc, x, y, kind } => match docs.get_mut(&doc) {
            Some(d) => d.pointer(x, y, kind),
            None => unknown(doc),
        },
        Request::FocusLink { doc, index } => match docs.get_mut(&doc) {
            Some(d) => d.focus_link(index).unwrap_or_default(),
            None => unknown(doc),
        },
        Request::Drop { doc } => {
            docs.remove(&doc);
            Vec::new()
        }
        Request::FindIn {
            doc,
            generation,
            text,
            current,
        } => match docs.get_mut(&doc) {
            Some(d) => d.find_in(generation, &text, current),
            None => unknown(doc),
        },
        Request::Print(asked) => {
            let job = asked.job;
            match print::print(*asked, fonts) {
                Ok(pdf) => vec![Event::Printed { job, pdf }],
                Err(code) => vec![Event::Error {
                    doc: Some(job),
                    code,
                }],
            }
        }
    }
}

/// The colour around the page: the window's reading pane's (`--paper`),
/// a mail's card on it, our pages in it.
fn background(theme: Theme) -> Color {
    match theme {
        Theme::Light => Color::from_rgb8(0xff, 0xff, 0xff),
        Theme::Dark => Color::from_rgb8(0x18, 0x1d, 0x2b),
    }
}

/// The links as the window gets them, deceptive ones flagged (CONT-13).
fn links_of(found: &[(String, String)]) -> Vec<Link> {
    found
        .iter()
        .map(|(text, target)| Link {
            text: text.clone(),
            target: target.clone(),
            deceptive: owl_facts::links::deceptive(text, target).is_some(),
        })
        .collect()
}

fn lay_out(load: Load, fonts: &FontContext) -> (Doc, LaidOut) {
    let Load {
        doc: id,
        body,
        parts,
        images,
        width,
        scale,
        theme,
        plain,
        text_says,
        history,
    } = load;
    let pane = Pane {
        fonts,
        width,
        scale,
    };
    let laid_out = |doc: &mut Doc,
                    remote: Vec<String>,
                    hidden_chars: usize,
                    links: Vec<Link>,
                    tree: accesskit::TreeUpdate| {
        let (w, h) = doc.size();
        let fold = doc.fold_line(links.len());
        let remote = doc.unfolded(remote);
        LaidOut {
            doc: id,
            width: w,
            height: h,
            zoom: doc.zoom(),
            remote,
            hidden_chars,
            links,
            tree,
            fold,
        }
    };
    match body {
        Body::Text(text) => {
            let mut found = Vec::new();
            let body = plain::body(&text, Some(&mut found), history.is_some());
            let page = plain::page(&body, theme);
            let (mut doc, inspection) = Doc::new(
                id,
                Page {
                    html: &page,
                    source: Source::Generated,
                    mode: Mode::Standards,
                },
                &pane,
                theme,
                background(theme),
                history.as_deref(),
            );
            let links = links_of(&found);
            let result = laid_out(&mut doc, Vec::new(), 0, links, inspection.tree);
            (doc, result)
        }
        Body::Html(html) => {
            let parts: HashMap<String, Vec<u8>> = parts.into_iter().collect();
            let images: HashMap<String, Vec<u8>> = images.into_iter().collect();
            let cleaned = clean::clean(&html, &parts, &images);
            let page = clean::page(&cleaned, theme, width);
            // A designed mail's styles are its light ones, on its paper.
            let (source, paper) = match cleaned.kind {
                Kind::DarkStyles => (Source::Mail, theme),
                Kind::Designed => (Source::Mail, Theme::Light),
                Kind::Text => (Source::TextMail, theme),
            };
            // The `t` view is the whole text: its history stays open.
            let history = history.filter(|_| !plain);
            let (mut mail, mail_view) = Doc::new(
                id,
                Page {
                    html: &page,
                    source,
                    mode: cleaned.mode,
                },
                &pane,
                paper,
                background(theme),
                history.as_deref(),
            );
            let links = links_of(&mail_view.links);
            if !plain {
                let result = laid_out(
                    &mut mail,
                    cleaned.remote,
                    mail_view.hidden_chars,
                    links,
                    mail_view.tree,
                );
                return (mail, result);
            }
            // The `t` view: the visible text, then the links' targets.
            let text = html2text::config::plain_no_decorate()
                .string_from_read(mail_view.visible_html.as_bytes(), TEXT_COLUMNS)
                .unwrap_or_default();
            let says = if text_says.contains(DOMAIN) {
                text_says.as_str()
            } else {
                "the text says {domain}"
            };
            let notes: Vec<plain::Note> = links
                .iter()
                .map(|link| plain::Note {
                    target: link.target.clone(),
                    text_says: owl_facts::links::deceptive(&link.text, &link.target)
                        .map(|d| says.replace(DOMAIN, &d.text_domain)),
                })
                .collect();
            let body = format!(
                "{}{}",
                plain::body(&text, None, false),
                plain::notes(&notes)
            );
            let page = plain::page(&body, theme);
            drop(mail);
            let (mut doc, inspection) = Doc::new(
                id,
                Page {
                    html: &page,
                    source: Source::Generated,
                    mode: Mode::Standards,
                },
                &pane,
                theme,
                background(theme),
                None,
            );
            let result = laid_out(
                &mut doc,
                cleaned.remote,
                mail_view.hidden_chars,
                links,
                inspection.tree,
            );
            (doc, result)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the passes after Blitz's layout cost (#229): a whole layout of
    /// a 300 KB newsletter costs as much as its styles and first layout
    /// together. What the computed styles decide (a table part's display,
    /// a `<br>` off its baseline, the quirk's line heights) is given
    /// before the page's layout, at no layout of its own; a cell's widest
    /// word, measured on the laid-out page, lays it out again whole, once;
    /// a `normal` line's height, incrementally. Counted, not timed: the
    /// same on any machine.
    #[test]
    fn a_page_is_laid_out_again_only_for_what_is_measured_on_it() {
        let fonts = fonts::context();
        for (fixture, whole) in [
            // Table parts made blocks, `<br>` in its cells.
            ("cerberus/cerberus-hybrid.html", 0),
            ("block-cell.html", 0),
            ("cell-lines.html", 0),
            ("quirks-lines.html", 0),
            ("held-widths.html", 1),
        ] {
            let path = format!("{}/tests/fixtures/{fixture}", env!("CARGO_MANIFEST_DIR"));
            let html = std::fs::read_to_string(&path).expect("the fixture");
            let load = Load {
                doc: 1,
                body: Body::Html(html),
                parts: Vec::new(),
                images: Vec::new(),
                width: 656,
                scale: 1.0,
                theme: Theme::Light,
                plain: false,
                text_says: String::new(),
                history: None,
            };
            let (doc, _) = lay_out(load, &fonts);
            let relayouts = doc.relayouts();
            assert_eq!(relayouts.whole, whole, "{fixture}: {relayouts:?}");
            // At most one more: `normal`'s.
            assert!(relayouts.all <= whole + 1, "{fixture}: {relayouts:?}");
        }
    }
}
