//! The message answered or forwarded, under the new text (CONT-33,
//! CONT-34): a reply's attribution line or a forward's header block in the
//! account's language, and its HTML through the reader's sanitizer, minus
//! what would take the reply over (`<style>`, `position`, the offsets,
//! `z-index`, the body's colours) or fetch (`<link>`, resource hints,
//! remote images the user did not load, which become their `alt` text).
//! Nothing here fetches anything.

use std::borrow::Cow;
use std::collections::HashSet;

use chrono::{DateTime, Datelike, FixedOffset, Timelike};
use owl_sanitize::{self as sanitize, css};
use owl_words::Lang;

use crate::body::escape;
use crate::{Inline, Mailbox, Quote};

/// What a quoted style loses beyond the reader's own filter: what moves a
/// box out of its place, over the new text.
const UNPLACED: &[&str] = &["position", "top", "right", "bottom", "left", "z-index"];

/// Stands for the author while the words are escaped.
const WHO: &str = "\u{0}";

/// "Le jeu. 26 nov. 2026 à 08:31, Gérard Lenoir <gerard@…> a écrit :", as
/// text and as HTML (the address a `mailto:` link, as Gmail writes it).
pub(crate) fn attribution(lang: Lang, quote: &Quote) -> (String, String) {
    let date = quote.date;
    let words = |who: &str| {
        owl_words::compose::attribution(
            lang,
            owl_words::compose::Attribution {
                weekday: weekday(lang, &date),
                day: date.day(),
                month: month(lang, &date),
                year: date.year(),
                hour: date.hour(),
                minute: date.minute(),
                who,
            },
        )
    };
    let (who, who_html) = who(std::slice::from_ref(&quote.author));
    (words(&who), placed(&words(WHO), &who_html))
}

/// A forward's header block (De, Date, Objet, À), each line as text and as
/// HTML, as Gmail writes it: the names and addresses as in [`attribution`].
pub(crate) fn header_block(
    lang: Lang,
    quote: &Quote,
    subject: &str,
    to: &[Mailbox],
) -> (Vec<String>, Vec<String>) {
    use owl_words::compose as words;
    let date = quote.date;
    let date = words::forwarded_date(
        lang,
        words::ForwardedDate {
            weekday: weekday(lang, &date),
            day: date.day(),
            month: month(lang, &date),
            year: date.year(),
            hour: date.hour(),
            minute: date.minute(),
        },
    );
    let (author, author_html) = who(std::slice::from_ref(&quote.author));
    let mut text = vec![
        words::FORWARDED.get(lang).to_owned(),
        words::forwarded_from(lang, &author),
        date.clone(),
        words::forwarded_subject(lang, subject),
    ];
    let mut html = vec![
        escape(words::FORWARDED.get(lang)),
        placed(&words::forwarded_from(lang, WHO), &author_html),
        escape(&date),
        escape(&words::forwarded_subject(lang, subject)),
    ];
    if !to.is_empty() {
        let (to, to_html) = who(to);
        text.push(words::forwarded_to(lang, &to));
        html.push(placed(&words::forwarded_to(lang, WHO), &to_html));
    }
    (text, html)
}

fn weekday(lang: Lang, date: &DateTime<FixedOffset>) -> &'static str {
    owl_words::date::SHORT_WEEKDAYS.get(lang)[date.weekday().num_days_from_monday() as usize]
}

fn month(lang: Lang, date: &DateTime<FixedOffset>) -> &'static str {
    owl_words::date::SHORT_MONTHS.get(lang)[date.month0() as usize]
}

/// Words escaped for HTML, with `who_html` in place of [`WHO`].
fn placed(words: &str, who_html: &str) -> String {
    escape(words).replace(WHO, who_html)
}

/// People as text, `Gérard Lenoir <gerard@…>, paul@…`, and as HTML, each
/// address a `mailto:` link.
fn who(people: &[Mailbox]) -> (String, String) {
    let mut text = Vec::new();
    let mut html = Vec::new();
    for person in people {
        let address = &person.address;
        let name = person
            .name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty());
        let link = format!("<a href=\"mailto:{0}\">{0}</a>", escape(address));
        match name {
            Some(name) => {
                text.push(format!("{name} <{address}>"));
                html.push(format!("{} &lt;{link}&gt;", escape(name)));
            }
            None => {
                text.push(address.clone());
                html.push(link);
            }
        }
    }
    (text.join(", "), html.join(", "))
}

/// The original's HTML, cleaned for quoting. `loaded` are the remote
/// images the user loaded; `inline`, the parts the message carries, whose
/// `cid:` images stay.
pub(crate) fn sanitize(raw: &str, loaded: &[String], inline: &[Inline]) -> String {
    let loaded: HashSet<String> = loaded.iter().map(|u| u.trim().to_owned()).collect();
    let carried: HashSet<String> = inline
        .iter()
        .map(|p| {
            p.content_id
                .trim()
                .trim_start_matches('<')
                .trim_end_matches('>')
                .to_ascii_lowercase()
        })
        .collect();
    let mut builder = sanitize::builder();
    builder.attribute_filter(move |element, attribute, value| {
        let v = value.trim();
        let lv = v.to_ascii_lowercase();
        match (element, attribute) {
            (_, "style") => {
                let kept = css::filter_declarations_except(value, UNPLACED);
                (!kept.is_empty()).then_some(Cow::Owned(kept))
            }
            ("img", "src") => {
                let keep = if lv.starts_with("http:") || lv.starts_with("https:") {
                    loaded.contains(v)
                } else if let Some(cid) = lv.strip_prefix("cid:") {
                    carried.contains(cid)
                } else {
                    lv.starts_with("data:image/") && !lv.starts_with("data:image/svg")
                };
                // An image without its source becomes its `alt` text below.
                keep.then_some(Cow::Borrowed(value))
            }
            ("a", "href") => ["http:", "https:", "mailto:", "tel:"]
                .iter()
                .any(|s| lv.starts_with(s))
                .then_some(Cow::Borrowed(value)),
            (_, "background") => None,
            _ => Some(Cow::Borrowed(value)),
        }
    });
    images_to_text(&builder.clean(raw).to_string())
}

/// Each `<img>` left without a `src` replaced by its `alt` text. The input
/// is html5ever's serialization (ammonia's): attributes double-quoted,
/// `"` and `&` escaped in them, `<` escaped everywhere in text, so a tag
/// is found by `<img` and ends at the first `>` outside quotes.
fn images_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find("<img") {
        out.push_str(&rest[..at]);
        let tag = &rest[at..];
        let mut quoted = false;
        let end = tag
            .char_indices()
            .find(|&(_, c)| {
                if c == '"' {
                    quoted = !quoted;
                }
                c == '>' && !quoted
            })
            .map_or(tag.len(), |(i, _)| i + 1);
        let (tag, after) = tag.split_at(end);
        if attribute(tag, "src").is_some() {
            out.push_str(tag);
        } else if let Some(alt) = attribute(tag, "alt") {
            // Escaped for an attribute already (`&`, `"`); `<` and `>` are
            // not, in an attribute.
            out.push_str(&alt.replace('<', "&lt;").replace('>', "&gt;"));
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// A serialized tag's attribute value, as written.
fn attribute<'t>(tag: &'t str, name: &str) -> Option<&'t str> {
    let needle = format!(" {name}=\"");
    let start = tag.find(&needle)? + needle.len();
    let len = tag[start..].find('"')?;
    Some(&tag[start..start + len])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_without_their_source_become_their_text() {
        assert_eq!(
            images_to_text(
                "<p>a<img alt=\"Logo &amp; co <x>\" width=\"3\">b\
                 <img src=\"cid:x\" alt=\"kept\">c<img width=\"1\"></p>"
            ),
            "<p>aLogo &amp; co &lt;x&gt;b<img src=\"cid:x\" alt=\"kept\">c</p>"
        );
    }
}
