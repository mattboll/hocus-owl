//! The runs moved by each edit (section 4.2): an insertion shifts what
//! follows and takes the marks of the character before; a deletion
//! shrinks or drops them. Ported from spike 13's model.

use std::ops::Range;

use super::{Formats, Line, Marks, Pos, Run};

impl Formats {
    /// `text` inserted at `at`: what follows shifts, a run that reaches
    /// `at` grows, and `pending` (marks chosen with no selection) is what
    /// the new text takes instead. A line broken keeps its kind.
    pub fn insert(&mut self, at: Pos, text: &str, pending: Option<&Marks>) {
        if at.line >= self.lines.len() {
            return;
        }
        let mut parts = text.split('\n');
        let first = parts.next().unwrap_or("");
        self.insert_inline(at, first.len(), pending);
        let mut cur = Pos {
            line: at.line,
            col: at.col + first.len(),
        };
        for part in parts {
            self.split(cur);
            cur = Pos {
                line: cur.line + 1,
                col: 0,
            };
            self.insert_inline(cur, part.len(), pending);
            cur.col = part.len();
        }
        self.touched(at.line);
    }

    fn insert_inline(&mut self, at: Pos, len: usize, pending: Option<&Marks>) {
        if len == 0 {
            return;
        }
        let Some(line) = self.lines.get_mut(at.line) else {
            return;
        };
        for r in &mut line.runs {
            if r.range.start >= at.col {
                r.range.start += len;
                r.range.end += len;
            } else if r.range.end >= at.col {
                r.range.end += len;
            }
        }
        if let Some(m) = pending {
            set_marks(&mut line.runs, at.col..at.col + len, |_| m.clone());
        }
    }

    fn split(&mut self, at: Pos) {
        let c = at.col;
        let Some(line) = self.lines.get_mut(at.line) else {
            return;
        };
        let mut tail = Vec::new();
        line.runs.retain_mut(|r| {
            if r.range.start >= c {
                tail.push(Run {
                    range: r.range.start - c..r.range.end - c,
                    marks: r.marks.clone(),
                });
                false
            } else {
                if r.range.end > c {
                    tail.push(Run {
                        range: 0..r.range.end - c,
                        marks: r.marks.clone(),
                    });
                    r.range.end = c;
                }
                true
            }
        });
        tail.sort_by_key(|r| r.range.start);
        let kind = line.kind;
        self.lines.insert(at.line + 1, Line { kind, runs: tail });
    }

    /// The text between `from` and `to` removed.
    pub fn delete(&mut self, from: Pos, to: Pos) {
        if from >= to || to.line >= self.lines.len() {
            return;
        }
        if from.line == to.line {
            let Some(Line { runs, .. }) = self.lines.get_mut(from.line) else {
                return;
            };
            let (a, b) = (from.col, to.col);
            let n = b - a;
            let map = |x: usize| {
                if x >= b {
                    x - n
                } else if x > a {
                    a
                } else {
                    x
                }
            };
            for r in runs.iter_mut() {
                r.range = map(r.range.start)..map(r.range.end);
            }
            runs.retain(|r| r.range.start < r.range.end);
            merge(runs);
        } else {
            let Some(last) = self.lines.get(to.line) else {
                return;
            };
            let moved: Vec<Run> = last
                .runs
                .iter()
                .filter(|r| r.range.end > to.col)
                .map(|r| Run {
                    range: r.range.start.max(to.col) - to.col + from.col
                        ..r.range.end - to.col + from.col,
                    marks: r.marks.clone(),
                })
                .collect();
            let Some(Line { runs: first, .. }) = self.lines.get_mut(from.line) else {
                return;
            };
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

    /// Marks changed over `from..to` (Ctrl+B on a selection); `ends` is
    /// each line's length.
    pub fn apply(&mut self, from: Pos, to: Pos, ends: &[usize], f: impl Fn(Marks) -> Marks) {
        for l in from.line..=to.line.min(self.lines.len().saturating_sub(1)) {
            let a = if l == from.line { from.col } else { 0 };
            let b = if l == to.line {
                to.col
            } else {
                ends.get(l).copied().unwrap_or(0)
            };
            if a < b
                && let Some(line) = self.lines.get_mut(l)
            {
                set_marks(&mut line.runs, a..b, &f);
            }
        }
        self.touched(from.line);
    }

    /// The runs of `line` shifted by `by` bytes from `from` on (a list's
    /// prefix changed length).
    pub(super) fn shift(&mut self, line: usize, from: usize, by: isize) {
        let Some(l) = self.lines.get_mut(line) else {
            return;
        };
        let moved = |x: usize| {
            if x < from {
                x
            } else {
                x.saturating_add_signed(by)
            }
        };
        for r in &mut l.runs {
            r.range = moved(r.range.start)..moved(r.range.end);
        }
        l.runs.retain(|r| r.range.start < r.range.end);
        merge(&mut l.runs);
    }
}

/// `f` applied to the marks over `range`, the runs split and merged.
pub(super) fn set_marks(runs: &mut Vec<Run>, range: Range<usize>, f: impl Fn(Marks) -> Marks) {
    let mut out = Vec::with_capacity(runs.len() + 2);
    for r in runs.drain(..) {
        if r.range.end <= range.start || r.range.start >= range.end {
            out.push(r);
            continue;
        }
        if r.range.start < range.start {
            out.push(Run {
                range: r.range.start..range.start,
                marks: r.marks.clone(),
            });
        }
        let (s, e) = (r.range.start.max(range.start), r.range.end.min(range.end));
        out.push(Run {
            range: s..e,
            marks: f(r.marks.clone()),
        });
        if r.range.end > range.end {
            out.push(Run {
                range: range.end..r.range.end,
                marks: r.marks,
            });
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
        out.push(Run {
            range: g,
            marks: f(Marks::default()),
        });
    }
    out.retain(|r| !r.marks.is_plain() && r.range.start < r.range.end);
    out.sort_by_key(|r| r.range.start);
    merge(&mut out);
    *runs = out;
}

pub(super) fn merge(runs: &mut Vec<Run>) {
    runs.dedup_by(|b, a| {
        if a.range.end == b.range.start && a.marks == b.marks {
            a.range.end = b.range.end;
            true
        } else {
            false
        }
    });
}
