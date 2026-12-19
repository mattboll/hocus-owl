//! The reference mails (#253): invented mails of the shapes met, each
//! with the boxes Firefox gives a few of its elements, measured on the
//! same page as Blitz is given (`tests/reference/measure.py`,
//! docs/dev/reference.md "The reader's reference mails"). The reader's
//! boxes match them, or differ as a known difference says: a Blitz
//! upgrade that moves a box, or makes a pass needless, fails by name.

use std::path::PathBuf;

use accesskit::Role;

use crate::common::{Session, box_of, html};

/// How far a box's x, y, width or height may be from the browser's, in
/// CSS pixels: the two engines shape text with other code (parley's
/// advances against FreeType's), which moves the end of a line, and so
/// the width of a box as wide as its text, by a third of a pixel at most
/// in these mails. What a pass mends moves a box by a pixel or more (a
/// `normal` line is a pixel taller in Firefox): half a pixel lets
/// shaping through, never a pass undone.
const TOLERANCE: f64 = 0.5;

/// Why an inline's box differs: its height is its lines' in Blitz, its
/// glyphs' in Firefox (the face's ascent and descent, from the first
/// line's to the last's), which also sets its top lower. Its lines, and
/// what follows, are where Firefox draws them.
const INLINE: &str = "an inline's box spans its lines' height in Blitz, its glyphs' in Firefox";

/// The receipt's columns: Blitz's table layout leaves the column of
/// `width:100%` short of the room the others' least widths leave it; the
/// price column gets the rest. Firefox gives the price column its least
/// width, "13,80 €" on two lines, and every row below is taller.
const COLUMNS: &str =
    "Blitz gives a column of width:100% less than all the room left, the price column more";

/// The notification's spacer after its float: the tables pass keeps a
/// float as wide as its cell in the flow, so the 16 px spacer table after
/// it goes below it. Firefox sets that table, of no width, beside the
/// float, where its 16 px count for nothing: everything below is 16 px
/// higher there. The pass was written for Blitz drawing that spacer out
/// of its cell; Firefox's place for it is beside.
const FLOAT: &str =
    "the tables pass keeps the float in the flow: its spacer goes below it, beside it in Firefox";

/// The quotes' `0.8ex` and `1ex`: Blitz takes an `ex` as half an em,
/// Firefox as the face's x-height (DejaVu Sans: 0.56 em).
const EX: &str = "Blitz's ex is half an em, Firefox's the face's x-height";

/// Where the reader differs from the browser today, beyond the
/// tolerance: the reader's box, measured, and why. A change of it fails
/// too, so that the difference is looked at again.
struct Known {
    element: &'static str,
    /// x, y, width, height.
    reader: [f64; 4],
    why: &'static str,
}

/// A box: x, y, width, height.
type Box4 = [f64; 4];

fn browser_boxes(name: &str) -> (String, Vec<(String, Box4)>) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/reference")
        .join(format!("{name}.boxes.json"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let json: serde_json::Value = serde_json::from_str(&text).expect("the boxes' JSON");
    let number = |e: &serde_json::Value, k: &str| e[k].as_f64().expect("a number");
    let elements = json["elements"]
        .as_array()
        .expect("elements")
        .iter()
        .map(|e| {
            let text = e["text"].as_str().expect("a text").to_owned();
            let b = [
                number(e, "x"),
                number(e, "y"),
                number(e, "width"),
                number(e, "height"),
            ];
            (text, b)
        })
        .collect();
    let width = json["width"].as_u64().expect("a width");
    assert_eq!(
        width, 656,
        "{name}: measured at another width than the tests'"
    );
    (json["browser"].as_str().unwrap_or("?").to_owned(), elements)
}

fn mail(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/reference")
        .join(format!("{name}.html"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn near(a: &Box4, b: &Box4) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= TOLERANCE)
}

fn show(b: &Box4) -> String {
    format!("[{:.2}, {:.2}, {:.2}, {:.2}]", b[0], b[1], b[2], b[3])
}

/// Lays the mail `name` out as the tests do and compares each measured
/// element's box with the browser's, or with its known difference.
fn compare(name: &str, known: &[Known]) {
    let (browser, expected) = browser_boxes(name);
    for k in known {
        assert!(
            expected.iter().any(|(t, _)| t == k.element),
            "{name}: a known difference for {:?}, which is not measured",
            k.element
        );
    }
    let mut session = Session::start();
    let laid_out = session.load(html(1, &mail(name)));
    assert_eq!(laid_out.zoom, 1.0, "{name}: made smaller to fit");
    let mut failures = Vec::new();
    for (text, theirs) in &expected {
        let r = box_of(&laid_out.tree, Role::TextRun, text);
        let ours = [r.x0, r.y0, r.x1 - r.x0, r.y1 - r.y0];
        match known.iter().find(|k| k.element == text) {
            None if !near(&ours, theirs) => failures.push(format!(
                "{name}: {text:?}: the reader {}, {browser} {}",
                show(&ours),
                show(theirs)
            )),
            Some(k) if near(&ours, theirs) => failures.push(format!(
                "{name}: {text:?}: now as {browser} {}: its known difference ({}) is gone",
                show(theirs),
                k.why
            )),
            Some(k) if !near(&ours, &k.reader) => failures.push(format!(
                "{name}: {text:?}: the reader {}, its known difference {} ({}), {browser} {}",
                show(&ours),
                show(&k.reader),
                k.why,
                show(theirs)
            )),
            _ => {}
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

#[test]
fn a_newsletter_in_nested_tables() {
    compare(
        "newsletter",
        &[Known {
            element: "Prochaine distribution",
            reader: [58.0, 253.0, 359.52, 40.0],
            why: INLINE,
        }],
    );
}

#[test]
fn a_receipt() {
    compare(
        "receipt",
        &[
            Known {
                element: "Qté",
                reader: [72.0, 87.0, 36.0, 29.0],
                why: "the widths pass rounds the widest word up to a pixel; the header row is a pixel lower and half a pixel taller than where Firefox collapses its 1 px border",
            },
            Known {
                element: "Article",
                reader: [108.0, 87.0, 354.72, 29.0],
                why: COLUMNS,
            },
            Known {
                element: "Carnet ligné",
                reader: [108.0, 117.0, 354.72, 28.0],
                why: COLUMNS,
            },
            Known {
                element: "Total payé",
                reader: [72.0, 175.0, 390.72, 29.0],
                why: COLUMNS,
            },
            Known {
                element: "38,30",
                reader: [462.72, 175.0, 121.28, 29.0],
                why: COLUMNS,
            },
            Known {
                element: "Une question",
                reader: [48.0, 221.0, 560.0, 46.0],
                why: COLUMNS,
            },
        ],
    );
}

#[test]
fn a_code_hosts_notification() {
    compare(
        "code-host",
        &[
            Known {
                element: "src/parse.rs",
                reader: [72.0, 78.0, 512.0, 38.0],
                why: FLOAT,
            },
            Known {
                element: "This loop stops",
                reader: [72.0, 128.0, 512.0, 42.0],
                why: FLOAT,
            },
            Known {
                element: "while let Some",
                reader: [72.0, 182.0, 512.0, 76.2],
                why: FLOAT,
            },
            Known {
                element: "View it on Forge",
                reader: [274.06, 280.2, 107.86, 16.0],
                why: "the 16 px of the float's spacer, and an inline's box (its line's height in Blitz, its glyphs' in Firefox)",
            },
            Known {
                element: "You are receiving",
                reader: [72.0, 318.2, 512.0, 36.0],
                why: FLOAT,
            },
        ],
    );
}

#[test]
fn a_reply_with_its_quoted_history() {
    compare(
        "reply",
        &[
            Known {
                element: "Salut Alex",
                reader: [35.41, 187.0, 600.59, 114.0],
                why: EX,
            },
            Known {
                element: "On se voit mardi",
                reader: [35.41, 206.0, 600.59, 19.0],
                why: EX,
            },
            Known {
                element: "Le dim. 15 déc.",
                reader: [35.41, 244.0, 600.59, 38.0],
                why: EX,
            },
            Known {
                element: "Il faudrait",
                reader: [50.8, 282.0, 585.2, 19.0],
                why: EX,
            },
        ],
    );
}

#[test]
fn a_mail_written_for_the_quirks_mode() {
    compare(
        "quirks",
        &[
            Known {
                element: "Tomme de montagne",
                reader: [46.0, 96.0, 178.48, 54.0],
                why: INLINE,
            },
            Known {
                element: "Fromagerie Exemple, place",
                reader: [9.0, 213.0, 506.0, 15.0],
                why: INLINE,
            },
        ],
    );
}
