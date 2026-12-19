//! Lists and quotes (section 4.2): a list's mark (`• `, `1. `) and a
//! quote's `> ` are real text at the line's start, kept in step with the
//! line's kind. Enter in an item continues the list, Enter on an empty item
//! ends it, Backspace at an item's start turns it back into a paragraph;
//! numbers follow their items.

use super::{Formats, Kind};

/// What a line's start holds for `kind`, numbered `n` for a numbered item.
pub fn prefix(kind: Kind, n: usize) -> String {
    match kind {
        Kind::Para => String::new(),
        Kind::Bullet(d) => format!("{}• ", indent(d)),
        Kind::Numbered(d) => format!("{}{n}. ", indent(d)),
        Kind::Quote => "> ".to_owned(),
    }
}

fn indent(depth: u8) -> &'static str {
    if depth == 0 { "" } else { "    " }
}

/// The length of `kind`'s prefix at the start of `line`; 0 when the line
/// does not start with it.
pub fn prefix_len(kind: Kind, line: &str) -> usize {
    match kind {
        Kind::Para => 0,
        Kind::Quote => {
            if line.starts_with("> ") {
                2
            } else {
                0
            }
        }
        Kind::Bullet(d) => {
            let p = format!("{}• ", indent(d));
            if line.starts_with(&p) { p.len() } else { 0 }
        }
        Kind::Numbered(d) => {
            let Some(rest) = line.strip_prefix(indent(d)) else {
                return 0;
            };
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            if digits > 0 && rest[digits..].starts_with(". ") {
                indent(d).len() + digits + 2
            } else {
                0
            }
        }
    }
}

/// The list's depth of a kind.
pub fn depth(kind: Kind) -> u8 {
    match kind {
        Kind::Bullet(d) | Kind::Numbered(d) => d,
        _ => 0,
    }
}

/// An item that holds only its mark: Enter there ends the list.
pub fn empty_item(kind: Kind, line: &str) -> bool {
    kind != Kind::Para && {
        let n = prefix_len(kind, line);
        n > 0 && n == line.len()
    }
}

/// The caret right after an item's mark: Backspace there turns the item
/// back into a paragraph.
pub fn at_item_start(kind: Kind, line: &str, col: usize) -> bool {
    kind != Kind::Para && {
        let n = prefix_len(kind, line);
        n > 0 && n == col
    }
}

/// What a change of structure did to the lines' starts: each line whose
/// prefix changed, and by how many bytes (the caret follows).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Structure {
    pub shifted: Vec<(usize, isize)>,
}

impl Structure {
    /// How far a place on `line` moves.
    pub fn shift_of(&self, line: usize) -> isize {
        self.shifted
            .iter()
            .filter(|(l, _)| *l == line)
            .map(|(_, by)| by)
            .sum()
    }
}

/// `kind` given to the lines `from..=to`: their old prefix replaced by the
/// new one. The same kind again turns them back into paragraphs (the
/// bar's buttons toggle). Numbers follow.
pub fn set_kind(
    lines: &mut [String],
    f: &mut Formats,
    from: usize,
    to: usize,
    kind: Kind,
) -> Structure {
    let to = to.min(lines.len().saturating_sub(1));
    let same = |k: Kind| match (k, kind) {
        (Kind::Bullet(_), Kind::Bullet(_)) | (Kind::Numbered(_), Kind::Numbered(_)) => true,
        (a, b) => a == b,
    };
    let all = (from..=to).all(|l| f.lines.get(l).is_some_and(|l| same(l.kind)));
    let mut out = Structure::default();
    for l in from..=to {
        let old = f.lines.get(l).map_or(Kind::Para, |l| l.kind);
        let new = match (all, kind) {
            (true, _) => Kind::Para,
            // A list's depth is kept when its kind changes.
            (false, Kind::Bullet(_)) => Kind::Bullet(depth(old)),
            (false, Kind::Numbered(_)) => Kind::Numbered(depth(old)),
            (false, k) => k,
        };
        respell(lines, f, l, old, new, 1, &mut out);
    }
    renumber(lines, f, &mut out);
    f.touched(from);
    out
}

/// A list item's depth changed (Tab, Maj+Tab): `true` when it did.
pub fn indent_item(
    lines: &mut [String],
    f: &mut Formats,
    line: usize,
    deeper: bool,
) -> Option<Structure> {
    let old = f.lines.get(line)?.kind;
    let new = match (old, deeper) {
        (Kind::Bullet(0), true) => Kind::Bullet(1),
        (Kind::Bullet(1), false) => Kind::Bullet(0),
        (Kind::Numbered(0), true) => Kind::Numbered(1),
        (Kind::Numbered(1), false) => Kind::Numbered(0),
        _ => return None,
    };
    let mut out = Structure::default();
    respell(lines, f, line, old, new, 1, &mut out);
    renumber(lines, f, &mut out);
    f.touched(line);
    Some(out)
}

/// The lines' starts brought in step with their kinds after an edit: a
/// line just made by Enter in an item (`fresh`) gets its mark; another
/// whose mark was edited away becomes a paragraph; numbers follow.
pub fn normalize(lines: &mut [String], f: &mut Formats, fresh: Option<usize>) -> Structure {
    let mut out = Structure::default();
    for l in 0..lines.len().min(f.lines.len()) {
        let (Some(kind), Some(text)) = (f.lines.get(l).map(|x| x.kind), lines.get(l)) else {
            continue;
        };
        if kind == Kind::Para || prefix_len(kind, text) > 0 {
            continue;
        }
        if fresh == Some(l) {
            respell(lines, f, l, Kind::Para, kind, 1, &mut out);
        } else if let Some(line) = f.lines.get_mut(l) {
            line.kind = Kind::Para;
            f.touched(l);
        }
    }
    renumber(lines, f, &mut out);
    out
}

/// Each numbered item's number from its place in its list.
fn renumber(lines: &mut [String], f: &mut Formats, out: &mut Structure) {
    let mut counters = [0usize; 2];
    for l in 0..lines.len().min(f.lines.len()) {
        let (Some(kind), Some(text)) = (f.lines.get(l).map(|x| x.kind), lines.get(l)) else {
            continue;
        };
        match kind {
            Kind::Numbered(d) => {
                let n = if d == 0 {
                    counters = [counters[0] + 1, 0];
                    counters[0]
                } else {
                    counters[1] += 1;
                    counters[1]
                };
                if prefix_len(kind, text) > 0 && !text.starts_with(&prefix(kind, n)) {
                    respell(lines, f, l, kind, kind, n, out);
                }
            }
            Kind::Bullet(0) => counters = [0, 0],
            Kind::Bullet(_) => counters[1] = 0,
            Kind::Para | Kind::Quote => counters = [0, 0],
        }
    }
}

/// Line `l`'s prefix for `old` replaced by `new`'s, its runs shifted.
fn respell(
    lines: &mut [String],
    f: &mut Formats,
    l: usize,
    old: Kind,
    new: Kind,
    n: usize,
    out: &mut Structure,
) {
    let Some(text) = lines.get_mut(l) else { return };
    let had = prefix_len(old, text);
    let p = prefix(new, n);
    if had == p.len() && text[..had] == p {
        if let Some(line) = f.lines.get_mut(l) {
            line.kind = new;
        }
        return;
    }
    text.replace_range(..had, &p);
    let by = p.len() as isize - had as isize;
    f.shift(l, had, by);
    if let Some(line) = f.lines.get_mut(l) {
        line.kind = new;
        // A mark never covers the prefix.
        line.runs.retain_mut(|r| {
            r.range.start = r.range.start.max(p.len());
            r.range.start < r.range.end
        });
    }
    f.touched(l);
    if by != 0 {
        out.shifted.push((l, by));
    }
}
