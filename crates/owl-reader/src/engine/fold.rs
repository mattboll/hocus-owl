//! A mail's quoted history folded to one line (smoothness.md, section 6;
//! CONT-33, CONT-40). Found on the cleaned page's tree in Blitz, before
//! it is laid out: the history moves into a wrapper of ours and our line
//! goes before it, nodes of the same tree, never a string parsed again
//! (CONT-10). A generated page (plain text) marks its history itself
//! (`plain.rs`); a mail's is found here by its containers and attribution
//! lines. A mail's own `data-` attributes never reach the tree (the
//! sanitizer drops them), so our markers are ours.

use blitz_dom::{Attribute, BaseDocument, LocalName, NodeData, NodeId, QualName, local_name, ns};
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use super::clean::{REMOTE_MARK, STYLE_MARK};
use crate::protocol::{Find, History, Theme};

/// The wrapper the history is moved into.
pub const WRAPPER: &str = "data-owl-history";
/// The line before it.
pub const LINE: &str = "data-owl-fold";
/// Outlook's reply and forward header (`div#divRplyFwdMsg`), the one id
/// the cleaning keeps.
pub const OUTLOOK_REPLY: &str = "divRplyFwdMsg";

/// What a history's first lines say when it is a forwarded mail: kept
/// whole, it is the content.
const FORWARDED: [&str; 6] = [
    "message transféré",
    "forwarded message",
    "begin forwarded message",
    "début du message réexpédié",
    "message réexpédié",
    "message transmis",
];

/// Gmail's, Yahoo's and Gmail's newer quote containers.
const CONTAINERS: [&str; 3] = ["gmail_quote_container", "gmail_quote", "yahoo_quoted"];

/// The folded history, for the inspection and the window.
pub struct Folded {
    pub line: NodeId,
    pub wrapper: NodeId,
    pub open: bool,
    /// The line's name for a screen reader: "Historique, 3 messages".
    pub label: String,
    /// The remote images of the history while it is folded, by their
    /// places in the cleaning's list: not fetched until it unfolds.
    pub hidden: Vec<usize>,
}

/// Where the content starts: the mail's card, or our page's text.
fn root(doc: &BaseDocument) -> Option<NodeId> {
    [".hm", ".pt"]
        .iter()
        .find_map(|s| doc.query_selector(s).ok().flatten())
}

fn qual(name: &str) -> QualName {
    QualName::new(None, ns!(html), LocalName::from(name))
}

fn attr(name: &str, value: &str) -> Attribute {
    Attribute {
        name: qual(name),
        value: value.to_owned(),
    }
}

fn tag(doc: &BaseDocument, id: NodeId) -> Option<String> {
    doc.get_node(id)?
        .element_data()
        .map(|e| e.name.local.to_string())
}

fn text(doc: &BaseDocument, id: NodeId) -> String {
    doc.get_node(id)
        .map(|n| n.text_content())
        .unwrap_or_default()
}

fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The previous sibling that holds something: whitespace and `<br>`
/// skipped.
fn previous(doc: &BaseDocument, id: NodeId) -> Option<NodeId> {
    let node = doc.get_node(id)?;
    let parent = doc.get_node(node.parent?)?;
    let at = parent.children.iter().position(|c| *c == id)?;
    parent.children[..at].iter().rev().copied().find(|c| {
        let blank = text(doc, *c).trim().is_empty();
        let br = tag(doc, *c).as_deref() == Some("br");
        !(br || blank && tag(doc, *c).as_deref() != Some("hr"))
    })
}

/// Whether a line ends as an attribution does ("… a écrit :", "…
/// wrote:").
pub fn ends_attribution(line: &str) -> bool {
    let l = collapse(line).to_lowercase();
    l.ends_with("a écrit :") || l.ends_with("a écrit:") || l.ends_with("wrote:")
}

/// Whether a line opens an attribution with its date ("Le …", "On …").
fn opens_attribution(line: &str) -> bool {
    let l = line.trim_start();
    l.starts_with("Le ") || l.starts_with("On ")
}

/// Whether a line opens Outlook's header block ("De :", "From:").
fn opens_header(line: &str) -> bool {
    ["De :", "De:", "From:", "From :"]
        .iter()
        .any(|p| line.trim_start().starts_with(p))
}

fn header_field<'a>(line: &'a str, names: &[&str]) -> Option<&'a str> {
    let l = line.trim_start();
    names.iter().find_map(|n| {
        let rest = l.strip_prefix(n)?.trim_start();
        Some(rest.strip_prefix(':').unwrap_or(rest).trim())
    })
}

/// Whether `id`'s text is an Outlook header block: From, then Sent.
fn is_header(doc: &BaseDocument, id: NodeId) -> bool {
    let t = text(doc, id);
    let t = t.trim_start();
    t.len() < 2000
        && opens_header(t)
        && ["Envoyé", "Sent:", "Sent :", "Date :", "Date:"]
            .iter()
            .any(|s| t.contains(s))
}

/// The address and quotes taken off a name.
fn bare_name(name: &str) -> String {
    let mut name = name.trim();
    if name.ends_with('>')
        && let Some(at) = name.rfind('<')
    {
        name = &name[..at];
    }
    let name: Vec<&str> = name
        .split_whitespace()
        .filter(|w| !w.contains('@'))
        .collect();
    name.join(" ")
        .trim_matches(|c: char| c == '"' || c == '\'' || c == ',' || c.is_whitespace())
        .to_owned()
}

/// Where a time of day is in `s` ("10:12", "10h12", "10:12 AM"): its
/// start and end.
fn time_in(s: &str) -> Option<(usize, usize)> {
    let b = s.as_bytes();
    for i in 0..b.len() {
        if !b[i].is_ascii_digit() || (i > 0 && b[i - 1].is_ascii_digit()) {
            continue;
        }
        let mut j = i;
        while j < b.len() && j - i < 2 && b[j].is_ascii_digit() {
            j += 1;
        }
        if j < b.len()
            && (b[j] == b':' || b[j] == b'h')
            && b.get(j + 1).is_some_and(u8::is_ascii_digit)
            && b.get(j + 2).is_some_and(u8::is_ascii_digit)
            && !b.get(j + 3).is_some_and(u8::is_ascii_digit)
        {
            let mut end = j + 3;
            // Seconds.
            if b.get(end) == Some(&b':') && b.get(end + 1).is_some_and(u8::is_ascii_digit) {
                end += 3.min(b.len() - end);
            }
            for suffix in [" AM", " PM", " am", " pm"] {
                if s[end..].starts_with(suffix) {
                    end += suffix.len();
                }
            }
            return Some((i, end));
        }
    }
    None
}

/// A day as written, its time taken off: "ven. 6 nov. 2026".
fn day_of(s: &str) -> Option<String> {
    let s = match time_in(s) {
        Some((at, _)) => &s[..at],
        None => s,
    };
    let mut s = s.trim();
    for tail in [" à", " at", ","] {
        s = s.strip_suffix(tail).unwrap_or(s).trim();
    }
    (!s.is_empty()).then(|| s.to_owned())
}

/// An attribution's name and day: "Le ven. 6 nov. 2026 à 10:12, Alex
/// Martin <alex@…> a écrit :", "On Mon, Nov 23, 2026 at 10:05 AM Alex
/// Martin <…> wrote:", "Alex Martin wrote:".
pub fn attribution(line: &str) -> (Option<String>, Option<String>) {
    let line = collapse(line);
    let lower = line.to_lowercase();
    let cut = ["a écrit :", "a écrit:", "wrote:"]
        .iter()
        .find_map(|e| lower.rfind(e))
        .unwrap_or(line.len());
    let body = line[..cut].trim();
    let Some(dated) = body
        .strip_prefix("Le ")
        .or_else(|| body.strip_prefix("On "))
    else {
        return (Some(bare_name(body)).filter(|n| !n.is_empty()), None);
    };
    let (day, name) = match time_in(dated) {
        Some((at, end)) => (day_of(&dated[..at]), &dated[end..]),
        None => match dated.rfind(", ") {
            Some(at) => (day_of(&dated[..at]), &dated[at + 2..]),
            None => (None, dated),
        },
    };
    let name = bare_name(name);
    ((!name.is_empty()).then_some(name), day)
}

/// The text of `id`'s subtree as lines: blocks and `<br>` break them.
fn lines(doc: &BaseDocument, id: NodeId, into: &mut Vec<String>) {
    let Some(node) = doc.get_node(id) else {
        return;
    };
    match &node.data {
        NodeData::Text(t) => {
            if into.is_empty() {
                into.push(String::new());
            }
            if let Some(last) = into.last_mut() {
                last.push_str(&t.content);
            }
        }
        NodeData::Element(e) => {
            let block = matches!(
                &*e.name.local,
                "div"
                    | "p"
                    | "blockquote"
                    | "br"
                    | "li"
                    | "tr"
                    | "hr"
                    | "table"
                    | "h1"
                    | "h2"
                    | "h3"
                    | "h4"
                    | "h5"
                    | "h6"
                    | "pre"
            );
            if block {
                into.push(String::new());
            }
            for c in node.children.clone() {
                lines(doc, c, into);
            }
            if block {
                into.push(String::new());
            }
        }
        _ => {
            for c in node.children.clone() {
                lines(doc, c, into);
            }
        }
    }
}

/// What a history says of itself: the messages it quotes (the
/// attribution lines and header blocks found), and the oldest one's name
/// and day.
#[derive(Debug, Default, PartialEq)]
pub struct Said {
    pub count: usize,
    pub name: Option<String>,
    pub day: Option<String>,
}

pub fn said(raw: &[String]) -> Said {
    let raw: Vec<String> = raw
        .iter()
        .map(|l| collapse(l.trim_start_matches(['>', ' '])))
        .filter(|l| !l.is_empty())
        .collect();
    let mut said = Said::default();
    for (i, line) in raw.iter().enumerate() {
        if ends_attribution(line) && line.chars().count() < 400 {
            // An attribution wrapped over two lines: "Le …, Alex Martin <" /
            // "alex@…> a écrit :".
            let whole = if !opens_attribution(line)
                && i > 0
                && opens_attribution(&raw[i - 1])
                && !ends_attribution(&raw[i - 1])
            {
                format!("{} {line}", raw[i - 1])
            } else {
                line.clone()
            };
            let (name, day) = attribution(&whole);
            said.count += 1;
            said.name = name;
            said.day = day;
        } else if opens_header(line)
            && let Some(sent) = raw[i + 1..]
                .iter()
                .take(4)
                .find_map(|l| header_field(l, &["Envoyé", "Sent", "Date"]))
        {
            said.count += 1;
            said.name = header_field(line, &["De", "From"])
                .map(bare_name)
                .filter(|n| !n.is_empty());
            said.day = day_of(sent);
        }
    }
    said
}

/// Whether any text shows in `id`'s subtree outside `skip`.
fn text_outside(doc: &BaseDocument, id: NodeId, skip: NodeId) -> bool {
    if id == skip {
        return false;
    }
    let Some(node) = doc.get_node(id) else {
        return false;
    };
    match &node.data {
        NodeData::Text(t) => !t.content.trim().is_empty(),
        NodeData::Element(e) if matches!(&*e.name.local, "style" | "script" | "title") => false,
        _ => node.children.iter().any(|c| text_outside(doc, *c, skip)),
    }
}

/// Whether text follows `id`'s parent within `root`: a history is the
/// end of the mail, never a quote in the middle of its new text.
fn text_after(doc: &BaseDocument, root: NodeId, id: NodeId) -> bool {
    let mut current = doc.get_node(id).and_then(|n| n.parent);
    while let Some(cur) = current
        && cur != root
    {
        let Some(parent) = doc.get_node(cur).and_then(|n| n.parent) else {
            return false;
        };
        let siblings = doc
            .get_node(parent)
            .map(|p| p.children.clone())
            .unwrap_or_default();
        let at = siblings
            .iter()
            .position(|c| *c == cur)
            .unwrap_or(siblings.len());
        if siblings[at + 1..]
            .iter()
            .any(|s| !text(doc, *s).trim().is_empty())
        {
            return true;
        }
        current = Some(parent);
    }
    false
}

enum Found {
    /// Where the history starts: it and every sibling after it.
    At(NodeId),
    /// A forwarded mail: nothing folds.
    Forward,
}

/// Where the mail's quoted history starts, if it has one, outermost
/// first.
fn find(doc: &BaseDocument, root: NodeId, id: NodeId) -> Option<Found> {
    let node = doc.get_node(id)?;
    let element = node.element_data()?;
    if id != root {
        let name = &*element.name.local;
        let classes = element.attr(local_name!("class")).unwrap_or("");
        let has_class = |c: &str| classes.split_whitespace().any(|k| k == c);
        let hr_before = |at: NodeId| match previous(doc, at) {
            Some(p) if tag(doc, p).as_deref() == Some("hr") => p,
            _ => at,
        };
        let start = if CONTAINERS.iter().any(|c| has_class(c)) {
            Some(id)
        } else if element.attr(local_name!("id")) == Some(OUTLOOK_REPLY)
            || matches!(name, "div" | "p") && is_header(doc, id)
        {
            Some(hr_before(id))
        } else if name == "blockquote" {
            let cited = element.attr(local_name!("type")) == Some("cite");
            match previous(doc, id) {
                Some(p) if has_class_of(doc, p, "moz-cite-prefix") => Some(p),
                Some(p) if ends_attribution(&text(doc, p)) => Some(p),
                _ if cited => Some(id),
                _ => None,
            }
        } else {
            None
        };
        if let Some(start) = start {
            let head: String = collapse(&text(doc, start)).chars().take(300).collect();
            let head = head.to_lowercase();
            if FORWARDED.iter().any(|f| head.contains(f)) {
                return Some(Found::Forward);
            }
            if !text_after(doc, root, start) {
                return Some(Found::At(start));
            }
            // A quote in the middle of the new text stays; a later one may
            // still end the mail.
            return None;
        }
    }
    for c in node.children.clone() {
        if let Some(found) = find(doc, root, c) {
            return Some(found);
        }
    }
    None
}

fn has_class_of(doc: &BaseDocument, id: NodeId, class: &str) -> bool {
    doc.get_node(id)
        .and_then(|n| n.attr(local_name!("class")))
        .is_some_and(|c| c.split_whitespace().any(|k| k == class))
}

/// The page's colours under the line: text, its quieter words.
fn ink(paper: Theme) -> (&'static str, &'static str) {
    match paper {
        Theme::Light => ("#1d2230", "#5d6478"),
        Theme::Dark => ("#e7e9f0", "#a3a9bc"),
    }
}

/// Folds the page's quoted history, or leaves it open with its line
/// before it. `paper`: the colours the line sits on.
pub fn fold(doc: &mut BaseDocument, history: &History, paper: Theme) -> Option<Folded> {
    let root = root(doc)?;
    // Ours first: a generated page marked its history.
    let marked = doc.query_selector(&format!("[{WRAPPER}]")).ok().flatten();
    let (wrapper, range) = match marked {
        Some(w) => (Some(w), Vec::new()),
        None => {
            let Found::At(start) = find(doc, root, root)? else {
                return None;
            };
            let parent = doc.get_node(start)?.parent?;
            let siblings = doc.get_node(parent)?.children.clone();
            let at = siblings.iter().position(|c| *c == start)?;
            (None, siblings[at..].to_vec())
        }
    };
    let first = wrapper.or_else(|| range.first().copied())?;
    // A mail that is only a quote does not fold: nothing would be left.
    let left = match wrapper {
        Some(w) => text_outside(doc, root, w),
        None => {
            let parent = doc.get_node(first)?.parent?;
            text_outside_range(doc, root, parent, &range)
        }
    };
    if !left {
        return None;
    }
    let mut raw = Vec::new();
    match wrapper {
        Some(w) => lines(doc, w, &mut raw),
        None => range.iter().for_each(|n| lines(doc, *n, &mut raw)),
    }
    let said = said(&raw);
    let title = match said.count {
        0 => history.uncounted.clone(),
        1 => history.one.clone(),
        n => history.many.replace("{n}", &n.to_string()),
    };
    let from = match (&said.name, &said.day) {
        (Some(name), Some(day)) => Some(
            history
                .from_day
                .replace("{name}", name)
                .replace("{day}", day),
        ),
        (Some(name), None) => Some(history.from.replace("{name}", name)),
        _ => None,
    };
    // "Historique : 3 messages" said "Historique, 3 messages", whatever
    // space the catalogue puts before its colon.
    let label = ["\u{202f}: ", "\u{a0}: ", " : ", ": "]
        .iter()
        .fold(title.clone(), |t, colon| t.replace(colon, ", "));
    // A search's hit inside the history shows: it unfolds.
    let open = history.open || history.find.as_ref().is_some_and(|f| finds(f, &raw));
    let mut images = Vec::new();
    if !open {
        match wrapper {
            Some(w) => remote_marks(doc, w, &mut images),
            None => range
                .iter()
                .for_each(|n| remote_marks(doc, *n, &mut images)),
        }
    }
    let [r, g, b] = history.accent;
    let (fg, dim) = ink(paper);
    let hidden = if open { "" } else { "display:none !important" };

    let mut m = doc.mutate();
    let wrapper = match wrapper {
        Some(w) => {
            m.set_attribute(w, qual("style"), hidden);
            w
        }
        None => {
            let w = m.create_element(qual("div"), vec![attr(WRAPPER, ""), attr("style", hidden)]);
            m.insert_nodes_before(first, &[w]);
            m.append_children(w, &range);
            w
        }
    };
    let element = |m: &mut blitz_dom::DocumentMutator<'_>, name: &str, style: String| {
        m.create_element(qual(name), vec![attr("style", &style)])
    };
    let line = m.create_element(
        qual("div"),
        vec![
            attr(LINE, ""),
            attr("role", "button"),
            attr("aria-expanded", if open { "true" } else { "false" }),
            attr("aria-label", &label),
            attr(
                "style",
                &format!(
                    "display:flex !important;align-items:center !important;gap:10px !important;\
                     box-sizing:border-box !important;width:100% !important;\
                     margin:10px 0 4px !important;padding:9px 12px !important;\
                     border-radius:10px !important;\
                     border:1.5px solid rgba({r},{g},{b},.45) !important;\
                     background:rgba({r},{g},{b},.08) !important;\
                     font:13px/1.4 Manrope,sans-serif !important;color:{fg} !important;\
                     text-align:left !important;cursor:pointer !important"
                ),
            ),
        ],
    );
    let chevron = element(
        &mut m,
        "span",
        format!(
            "display:flex !important;flex:none !important;align-items:center !important;\
             justify-content:center !important;width:22px !important;height:22px !important;\
             border-radius:7px !important;background:rgb({r},{g},{b}) !important;\
             color:#ffffff !important;font:700 16px/1 Manrope,sans-serif !important;{}",
            if open {
                "transform:rotate(90deg) !important"
            } else {
                ""
            }
        ),
    );
    let mark = m.create_text_node("›");
    m.append_children(chevron, &[mark]);
    let bold = element(
        &mut m,
        "span",
        "font-weight:700 !important;white-space:nowrap !important;flex:none !important".to_owned(),
    );
    let words = m.create_text_node(&title);
    m.append_children(bold, &[words]);
    let mut children = vec![chevron, bold];
    if let Some(from) = from {
        let quiet = element(
            &mut m,
            "span",
            format!(
                "color:{dim} !important;white-space:nowrap !important;overflow:hidden !important;\
                 text-overflow:ellipsis !important;min-width:0 !important;flex:0 1 auto !important"
            ),
        );
        let words = m.create_text_node(&from);
        m.append_children(quiet, &[words]);
        children.push(quiet);
    }
    let dots = element(
        &mut m,
        "span",
        "display:flex !important;gap:4px !important;margin-left:auto !important;\
         flex:none !important"
            .to_owned(),
    );
    for _ in 0..3 {
        let dot = element(
            &mut m,
            "span",
            format!(
                "display:block !important;width:6px !important;height:6px !important;\
                 border-radius:3px !important;background:rgb({r},{g},{b}) !important"
            ),
        );
        m.append_children(dots, &[dot]);
    }
    children.push(dots);
    m.append_children(line, &children);
    m.insert_nodes_before(wrapper, &[line]);
    drop(m);
    Some(Folded {
        line,
        wrapper,
        open,
        label,
        hidden: images,
    })
}

/// Lower case, accents dropped, `œ` `æ` `ß` spelt out, the rest of what
/// is not a letter or a digit a space: the index's folding
/// (`owl_store::fold`), which a search's words come in.
fn folded(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.nfd().flat_map(char::to_lowercase) {
        match c {
            c if is_combining_mark(c) => {}
            'œ' => out.push_str("oe"),
            'æ' => out.push_str("ae"),
            'ß' => out.push_str("ss"),
            c if c.is_alphanumeric() => out.push(c),
            _ => out.push(' '),
        }
    }
    out
}

/// Whether a word of `lines` is one `find` looks for.
fn finds(find: &Find, lines: &[String]) -> bool {
    lines.iter().any(|line| {
        folded(line).split_whitespace().any(|word| {
            find.whole.iter().any(|w| w == word)
                || find.prefixes.iter().any(|p| word.starts_with(p.as_str()))
        })
    })
}

/// The places in the cleaning's list of the remote images under `id`:
/// their placeholders' marks, and their inline backgrounds'.
fn remote_marks(doc: &BaseDocument, id: NodeId, into: &mut Vec<usize>) {
    let Some(node) = doc.get_node(id) else {
        return;
    };
    if let Some((_, n)) = node
        .attr(local_name!("src"))
        .and_then(|src| src.rsplit_once(REMOTE_MARK))
    {
        into.extend(n.parse::<usize>().ok());
    }
    if let Some((_, marks)) = node
        .attr(local_name!("style"))
        .and_then(|style| style.rsplit_once(STYLE_MARK))
    {
        into.extend(
            marks
                .trim_start_matches([':', ' '])
                .split(|c: char| !c.is_ascii_digit())
                .take_while(|n| !n.is_empty())
                .filter_map(|n| n.parse::<usize>().ok()),
        );
    }
    for c in node.children.clone() {
        remote_marks(doc, c, into);
    }
}

/// Whether text shows in `root` outside `range`, the children of `parent`
/// the history is.
fn text_outside_range(doc: &BaseDocument, root: NodeId, parent: NodeId, range: &[NodeId]) -> bool {
    fn walk(doc: &BaseDocument, id: NodeId, parent: NodeId, range: &[NodeId]) -> bool {
        let Some(node) = doc.get_node(id) else {
            return false;
        };
        match &node.data {
            NodeData::Text(t) => !t.content.trim().is_empty(),
            NodeData::Element(e) if matches!(&*e.name.local, "style" | "script" | "title") => false,
            _ => node
                .children
                .iter()
                .filter(|c| id != parent || !range.contains(c))
                .any(|c| walk(doc, *c, parent, range)),
        }
    }
    walk(doc, root, parent, range)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|l| (*l).to_owned()).collect()
    }

    #[test]
    fn attributions_give_their_name_and_day() {
        let cases = [
            (
                "Le ven. 6 nov. 2026 à 10:12, Alex Martin <alex.martin@example.com> a écrit :",
                ("Alex Martin", "ven. 6 nov. 2026"),
            ),
            (
                "On Mon, Nov 23, 2026 at 10:05 AM Alex Martin <alex.martin@example.com> wrote:",
                ("Alex Martin", "Mon, Nov 23, 2026"),
            ),
            (
                "Le 23 nov. 2026 à 10h05, Gérard Lenoir a écrit :",
                ("Gérard Lenoir", "23 nov. 2026"),
            ),
            (
                "On 23 Nov 2026, Alex Martin wrote:",
                ("Alex Martin", "23 Nov 2026"),
            ),
        ];
        for (line, (name, day)) in cases {
            assert!(ends_attribution(line), "{line}");
            assert_eq!(
                attribution(line),
                (Some(name.to_owned()), Some(day.to_owned())),
                "{line}"
            );
        }
        assert_eq!(
            attribution("Alex Martin wrote:"),
            (Some("Alex Martin".to_owned()), None)
        );
        assert!(!ends_attribution("Il a écrit beaucoup."));
    }

    #[test]
    fn a_history_counts_its_attributions_and_headers() {
        let said = said(&s(&[
            "Le lun. 23 nov. 2026 à 10:05, Alex Martin <",
            "alex.martin@example.com> a écrit :",
            "Bonjour",
            "> De : Gérard Lenoir <gerard@example.com>",
            "> Envoyé : vendredi 20 novembre 2026 16:20",
            "> À : Alex Martin",
            "> Objet : Devis",
        ]));
        assert_eq!(
            said,
            Said {
                count: 2,
                name: Some("Gérard Lenoir".to_owned()),
                day: Some("vendredi 20 novembre 2026".to_owned()),
            }
        );
    }
}
