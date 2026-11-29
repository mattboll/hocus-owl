//! The editor's model (richer-writing.md 4.8): insertions and deletions
//! across runs, lists, numbering; the palette's contrast.

use std::ops::Range;

use super::lists::indent_item;
use super::*;

fn bold() -> Marks {
    Marks {
        bold: true,
        ..Marks::default()
    }
}

fn at(line: usize, col: usize) -> Pos {
    Pos { line, col }
}

fn runs(f: &Formats, line: usize) -> Vec<(Range<usize>, Marks)> {
    f.lines[line]
        .runs
        .iter()
        .map(|r| (r.range.clone(), r.marks.clone()))
        .collect()
}

/// Relative luminance (WCAG 2).
fn luminance([r, g, b]: [u8; 3]) -> f64 {
    let c = |v: u8| {
        let v = f64::from(v) / 255.0;
        if v <= 0.039_28 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * c(r) + 0.7152 * c(g) + 0.0722 * c(b)
}

fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

#[test]
fn each_colour_reads_on_white_and_on_the_dark_paper() {
    for colour in Colour::ALL {
        let white = contrast(colour.rgb(), [0xFF, 0xFF, 0xFF]);
        let dark = contrast(colour.rgb(), [0x18, 0x1D, 0x2B]);
        assert!(white >= 3.6, "{colour:?} on white: {white:.2}");
        assert!(dark >= 3.6, "{colour:?} on #181D2B: {dark:.2}");
    }
}

#[test]
fn greys_black_and_white_are_automatic_and_hues_go_to_the_nearest() {
    for grey in [[0, 0, 0], [0x22, 0x22, 0x22], [0x88, 0x88, 0x88], [0xFF; 3]] {
        assert_eq!(Colour::nearest(grey), None, "{grey:?}");
    }
    assert_eq!(Colour::nearest([0xFF, 0, 0]), Some(Colour::Red));
    assert_eq!(Colour::nearest([0x00, 0x00, 0xFF]), Some(Colour::Blue));
    assert_eq!(Colour::nearest([0x00, 0x80, 0x00]), Some(Colour::Green));
    assert_eq!(Colour::nearest([0xFF, 0x99, 0x00]), Some(Colour::Orange));
    assert_eq!(Colour::nearest([0x99, 0x00, 0xFF]), Some(Colour::Violet));
    for colour in Colour::ALL {
        assert_eq!(Colour::nearest(colour.rgb()), Some(colour));
    }
}

#[test]
fn typing_inside_and_at_the_end_of_a_run_extends_it() {
    let mut f = Formats::plain(1);
    f.apply(at(0, 0), at(0, 4), &[4], |m| Marks { bold: true, ..m });
    f.insert(at(0, 2), "xx", None);
    assert_eq!(runs(&f, 0), vec![(0..6, bold())]);
    f.insert(at(0, 6), "y", None);
    assert_eq!(runs(&f, 0), vec![(0..7, bold())]);
    // Before the run: it shifts, the new text stays plain.
    f.insert(at(0, 0), "a", None);
    assert_eq!(runs(&f, 0), vec![(1..8, bold())]);
}

#[test]
fn a_mark_chosen_with_no_selection_applies_to_what_is_typed_next() {
    let mut f = Formats::plain(1);
    f.insert(at(0, 0), "ab", Some(&bold()));
    f.insert(at(0, 2), "c", Some(&Marks::default()));
    assert_eq!(runs(&f, 0), vec![(0..2, bold())]);
}

#[test]
fn deletions_shrink_or_drop_runs_and_join_lines() {
    let mut f = Formats::plain(2);
    f.apply(at(0, 2), at(1, 3), &[6, 5], |m| Marks { bold: true, ..m });
    assert_eq!(runs(&f, 0), vec![(2..6, bold())]);
    assert_eq!(runs(&f, 1), vec![(0..3, bold())]);
    f.delete(at(0, 3), at(0, 5));
    assert_eq!(runs(&f, 0), vec![(2..4, bold())]);
    f.delete(at(0, 4), at(1, 1));
    assert_eq!(f.lines.len(), 1);
    assert_eq!(runs(&f, 0), vec![(2..6, bold())]);
    f.delete(at(0, 0), at(0, 8));
    assert!(f.lines[0].runs.is_empty());
}

#[test]
fn enter_splits_a_run_and_the_new_line_keeps_the_kind() {
    let mut f = Formats::plain(1);
    f.lines[0].kind = Kind::Bullet(0);
    f.apply(at(0, 0), at(0, 6), &[6], |m| Marks { italic: true, ..m });
    f.insert(at(0, 3), "\n", None);
    assert_eq!(f.lines.len(), 2);
    assert_eq!(f.lines[1].kind, Kind::Bullet(0));
    assert_eq!(f.lines[0].runs[0].range, 0..3);
    assert_eq!(f.lines[1].runs[0].range, 0..3);
}

#[test]
fn the_bar_shows_a_mark_only_when_all_the_selection_has_it() {
    let mut f = Formats::plain(1);
    f.apply(at(0, 0), at(0, 3), &[6], |m| Marks { bold: true, ..m });
    let lines = ["abcdef"];
    assert!(f.marks_over(at(0, 0), at(0, 3), &lines).bold);
    assert!(!f.marks_over(at(0, 0), at(0, 4), &lines).bold);
    assert!(f.marks_at(at(0, 2)).bold);
    assert!(!f.marks_at(at(0, 0)).bold);
}

#[test]
fn lists_take_their_marks_numbers_follow_and_tab_nests() {
    let mut lines: Vec<String> = ["un", "deux", "trois"].map(String::from).to_vec();
    let mut f = Formats::plain(3);
    f.apply(at(1, 0), at(1, 4), &[2, 4, 5], |m| Marks {
        bold: true,
        ..m
    });
    let s = set_kind(&mut lines, &mut f, 0, 2, Kind::Numbered(0));
    assert_eq!(lines, ["1. un", "2. deux", "3. trois"]);
    assert_eq!(s.shift_of(1), 3);
    // The run moved with its text.
    assert_eq!(f.lines[1].runs[0].range, 3..7);
    indent_item(&mut lines, &mut f, 1, true).expect("nested");
    assert_eq!(lines, ["1. un", "    1. deux", "2. trois"]);
    indent_item(&mut lines, &mut f, 1, false).expect("back");
    assert_eq!(lines, ["1. un", "2. deux", "3. trois"]);
    // The same kind again: paragraphs.
    set_kind(&mut lines, &mut f, 0, 2, Kind::Numbered(0));
    assert_eq!(lines, ["un", "deux", "trois"]);
    assert_eq!(f.lines[1].runs[0].range, 0..4);
    set_kind(&mut lines, &mut f, 0, 1, Kind::Bullet(0));
    assert_eq!(lines, ["• un", "• deux", "trois"]);
}

#[test]
fn enter_continues_a_list_and_backspace_or_an_empty_item_ends_it() {
    let mut lines = vec!["1. un".to_owned()];
    let mut f = Formats::plain(1);
    f.lines[0].kind = Kind::Numbered(0);
    // Enter at the end: the editor splits, normalize writes the mark.
    f.insert(at(0, 5), "\n", None);
    lines.push(String::new());
    let s = normalize(&mut lines, &mut f, Some(1));
    assert_eq!(lines, ["1. un", "2. "]);
    assert_eq!(s.shift_of(1), 3);
    assert!(empty_item(f.lines[1].kind, &lines[1]));
    assert!(at_item_start(f.lines[0].kind, &lines[0], 3));
    // A mark edited away: a paragraph.
    lines[0] = "1 un".to_owned();
    normalize(&mut lines, &mut f, None);
    assert_eq!(f.lines[0].kind, Kind::Para);
    assert_eq!(lines[1], "1. ");
}

#[test]
fn formats_keep_through_json_and_drop_what_does_not_fit() {
    let text = "• un\nbonjour";
    let mut f = Formats::of_text(text);
    f.lines[0].kind = Kind::Bullet(0);
    f.apply(at(1, 0), at(1, 7), &[6, 7], |m| Marks {
        colour: Some(Colour::Violet),
        link: Some("https://example.com".to_owned()),
        ..m
    });
    let json = f.to_json();
    assert_eq!(Formats::from_json(&json, text), f);
    // The text shrank since: the run beyond it goes.
    let back = Formats::from_json(&json, "• un\nbon");
    assert!(back.lines[1].runs.is_empty());
    assert_eq!(back.lines[0].kind, Kind::Bullet(0));
}
