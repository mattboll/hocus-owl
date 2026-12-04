//! What a press selects in a mail's text (smoothness.md section 4): a
//! place, a word, a block; and the stretch a drag or Shift+click grows
//! from it, unit by unit.

use std::ops::Range;

use blitz_traits::node_id::NodeId;
use unicode_segmentation::UnicodeSegmentation as _;

/// What a press selects, and what a drag after it grows by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// One click: a place between two characters.
    Place,
    /// A double click: a word.
    Word,
    /// A triple click: a block's text, a paragraph, a list item, a cell.
    Block,
}

impl Unit {
    pub fn of_clicks(clicks: u8) -> Unit {
        match clicks {
            0 | 1 => Unit::Place,
            2 => Unit::Word,
            _ => Unit::Block,
        }
    }
}

/// A place in the text: a box holding lines, and a byte in its text.
pub type Place = (NodeId, usize);

/// A stretch of text, `start` before `end` in reading order; both the
/// same place for a [`Unit::Place`], or where no word is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: Place,
    pub end: Place,
}

impl Span {
    pub fn at(place: Place) -> Span {
        Span {
            start: place,
            end: place,
        }
    }

    /// From the stretch a press selected (`anchor`) to the one under the
    /// pointer (`here`), whichever comes first: the selection's ends, the
    /// anchor's own end kept when it goes backwards.
    pub fn grown(
        anchor: Span,
        here: Span,
        before: impl Fn(Place, Place) -> bool,
    ) -> (Place, Place) {
        if before(here.start, anchor.start) {
            (anchor.end, here.start)
        } else {
            (anchor.start, here.end)
        }
    }
}

/// The word holding byte `at` of `text`, by Unicode's word boundaries
/// (UAX #29): "l'atelier" is one word, "e-mail" two; none when what is
/// there is punctuation or space alone.
pub fn word(text: &str, at: usize) -> Option<Range<usize>> {
    text.split_word_bound_indices()
        .map(|(start, w)| (start..start + w.len(), w))
        .find(|(range, _)| range.contains(&at))
        .filter(|(_, w)| w.chars().any(char::is_alphanumeric))
        .map(|(range, _)| range)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word_at<'a>(text: &'a str, needle: &str) -> Option<&'a str> {
        let at = text.find(needle).expect("in the text");
        word(text, at).map(|r| &text[r])
    }

    #[test]
    fn words_go_by_unicode_boundaries() {
        let text = "Passez à l'atelier, ou par e-mail : jean.dupont@example.com !";
        assert_eq!(word_at(text, "atelier"), Some("l'atelier"));
        assert_eq!(word_at(text, "mail"), Some("mail"));
        assert_eq!(word_at(text, "dupont"), Some("jean.dupont"));
        assert_eq!(word_at(text, "example"), Some("example.com"));
        assert_eq!(word_at(text, ","), None);
        assert_eq!(word_at(text, "!"), None);
        assert_eq!(word_at(text, " ou"), None);
    }
}
