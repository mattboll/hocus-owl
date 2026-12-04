//! The formats beside the text (richer-writing.md 4.2): runs of marks per
//! line, each line's kind, moved by each edit. Columns are byte offsets in
//! the line, as iced's `Cursor` gives them (cosmic-text's index).
use std::collections::VecDeque;
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Marks {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// An index in `PALETTE`; `None` is "Automatique".
    pub color: Option<u8>,
    pub link: bool,
}

impl Marks {
    pub fn is_plain(&self) -> bool {
        *self == Marks::default()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub range: Range<usize>,
    pub marks: Marks,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Para,
    Bullet,
    Numbered,
    Quote,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub kind: Kind,
    /// Sorted, disjoint, never plain.
    pub runs: Vec<Run>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Pos {
    pub line: usize,
    pub col: usize,
}

#[derive(Clone, Debug)]
pub struct Formats {
    pub lines: Vec<Line>,
    pub version: u64,
    /// (version, first line it changed): lets the highlighter start again
    /// from the topmost line changed since the version it last saw, however
    /// many edits came between two frames.
    log: VecDeque<(u64, usize)>,
}

impl Formats {
    pub fn new(kinds: Vec<Kind>) -> Self {
        Self {
            lines: kinds.into_iter().map(|kind| Line { kind, runs: Vec::new() }).collect(),
            version: 0,
            log: VecDeque::new(),
        }
    }

    pub fn first_changed_since(&self, seen: u64) -> usize {
        if seen >= self.version {
            return usize::MAX;
        }
        match self.log.front() {
            Some((v, _)) if *v <= seen + 1 => self
                .log
                .iter()
                .filter(|(v, _)| *v > seen)
                .map(|(_, l)| *l)
                .min()
                .unwrap_or(0),
            _ => 0,
        }
    }

    fn touched(&mut self, line: usize) {
        self.version += 1;
        self.log.push_back((self.version, line));
        if self.log.len() > 256 {
            self.log.pop_front();
        }
    }

    /// Text inserted at `at`: what follows shifts, a run that reaches `at`
    /// grows (the new text takes the marks of the character before), and
    /// `pending` (a mark toggled with no selection) overrides them.
    pub fn insert(&mut self, at: Pos, text: &str, pending: Option<Marks>) {
        let mut parts = text.split('\n');
        let first = parts.next().unwrap_or("");
        self.insert_inline(at, first.len(), pending);
        let mut cur = Pos { line: at.line, col: at.col + first.len() };
        for part in parts {
            self.split(cur);
            cur = Pos { line: cur.line + 1, col: 0 };
            self.insert_inline(cur, part.len(), None);
            cur.col = part.len();
        }
        self.touched(at.line);
    }

    fn insert_inline(&mut self, at: Pos, len: usize, pending: Option<Marks>) {
        if len == 0 {
            return;
        }
        let line = &mut self.lines[at.line];
        for r in line.runs.iter_mut() {
            if r.range.start >= at.col {
                r.range.start += len;
                r.range.end += len;
            } else if r.range.end >= at.col {
                r.range.end += len;
            }
        }
        if let Some(m) = pending {
            set_marks(&mut line.runs, at.col..at.col + len, |_| m);
        }
    }

    fn split(&mut self, at: Pos) {
        let c = at.col;
        let line = &mut self.lines[at.line];
        let mut tail = Vec::new();
        line.runs.retain_mut(|r| {
            if r.range.start >= c {
                tail.push(Run { range: r.range.start - c..r.range.end - c, marks: r.marks });
                false
            } else {
                if r.range.end > c {
                    tail.push(Run { range: 0..r.range.end - c, marks: r.marks });
                    r.range.end = c;
                }
                true
            }
        });
        tail.sort_by_key(|r| r.range.start);
        // Enter in a list item continues the list.
        let kind = line.kind;
        self.lines.insert(at.line + 1, Line { kind, runs: tail });
    }

    /// The text between `from` and `to` (from < to) removed.
    pub fn delete(&mut self, from: Pos, to: Pos) {
        if from >= to {
            return;
        }
        if from.line == to.line {
            let runs = &mut self.lines[from.line].runs;
            let (a, b) = (from.col, to.col);
            let n = b - a;
            let map = |x: usize| if x >= b { x - n } else if x > a { a } else { x };
            for r in runs.iter_mut() {
                r.range = map(r.range.start)..map(r.range.end);
            }
            runs.retain(|r| r.range.start < r.range.end);
            merge(runs);
        } else {
            let moved: Vec<Run> = self.lines[to.line]
                .runs
                .iter()
                .filter(|r| r.range.end > to.col)
                .map(|r| Run {
                    range: r.range.start.max(to.col) - to.col + from.col..r.range.end - to.col + from.col,
                    marks: r.marks,
                })
                .collect();
            let first = &mut self.lines[from.line].runs;
            first.retain_mut(|r| {
                if r.range.start >= from.col {
                    false
                } else {
                    r.range.end = r.range.end.min(from.col);
                    true
                }
            });
            first.extend(moved);
            merge(first);
            self.lines.drain(from.line + 1..=to.line);
        }
        self.touched(from.line);
    }

    /// A mark changed over a range (Ctrl+B on a selection).
    pub fn apply(&mut self, from: Pos, to: Pos, ends: &[usize], f: impl Fn(Marks) -> Marks) {
        for l in from.line..=to.line {
            let a = if l == from.line { from.col } else { 0 };
            let b = if l == to.line { to.col } else { ends[l] };
            if a < b {
                set_marks(&mut self.lines[l].runs, a..b, &f);
            }
        }
        self.touched(from.line);
    }

    pub fn marks_at(&self, at: Pos) -> Marks {
        self.lines[at.line]
            .runs
            .iter()
            .find(|r| r.range.start < at.col && at.col <= r.range.end)
            .map(|r| r.marks)
            .unwrap_or_default()
    }
}

pub fn set_marks(runs: &mut Vec<Run>, range: Range<usize>, f: impl Fn(Marks) -> Marks) {
    let mut out = Vec::with_capacity(runs.len() + 2);
    for r in runs.drain(..) {
        if r.range.end <= range.start || r.range.start >= range.end {
            out.push(r);
            continue;
        }
        if r.range.start < range.start {
            out.push(Run { range: r.range.start..range.start, marks: r.marks });
        }
        let (s, e) = (r.range.start.max(range.start), r.range.end.min(range.end));
        out.push(Run { range: s..e, marks: f(r.marks) });
        if r.range.end > range.end {
            out.push(Run { range: range.end..r.range.end, marks: r.marks });
        }
    }
    let mut covered: Vec<Range<usize>> = out
        .iter()
        .filter(|r| r.range.start < range.end && r.range.end > range.start)
        .map(|r| r.range.clone())
        .collect();
    covered.sort_by_key(|r| r.start);
    let mut x = range.start;
    let mut gaps = Vec::new();
    for c in covered {
        if c.start > x {
            gaps.push(x..c.start);
        }
        x = x.max(c.end);
    }
    if x < range.end {
        gaps.push(x..range.end);
    }
    for g in gaps {
        out.push(Run { range: g, marks: f(Marks::default()) });
    }
    out.retain(|r| !r.marks.is_plain() && r.range.start < r.range.end);
    out.sort_by_key(|r| r.range.start);
    merge(&mut out);
    *runs = out;
}

fn merge(runs: &mut Vec<Run>) {
    runs.dedup_by(|b, a| {
        if a.range.end == b.range.start && a.marks == b.marks {
            a.range.end = b.range.end;
            true
        } else {
            false
        }
    });
}
