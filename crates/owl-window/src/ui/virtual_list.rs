//! `VirtualList` (window-reading.md, section 5; spike 1): a list of any
//! length whose items' heights are known from their kind alone. Their
//! prefix sums give the items on screen; only those are built, between two
//! spacers, in iced's scrollable, so a frame costs the same over 50 or
//! 50,000 conversations.

use std::ops::Range;

use iced::widget::scrollable::{Direction, Scrollbar, Viewport};
use iced::widget::{Id, Space, column, keyed_column, scrollable};
use iced::{Border, Element, Length};

use crate::theme::Look;

/// The items' heights, as prefix sums: `tops[i]` is item `i`'s top,
/// `tops[len]` the whole height. In `f64`: 50,000 rows of 54 px are
/// 2.7 million pixels, past where `f32` keeps a pixel's precision.
#[derive(Debug, Clone, PartialEq)]
pub struct Heights {
    tops: Vec<f64>,
}

impl Default for Heights {
    fn default() -> Self {
        Heights { tops: vec![0.0] }
    }
}

impl Heights {
    pub fn new(heights: impl IntoIterator<Item = f32>) -> Heights {
        let mut tops = vec![0.0];
        let mut at = 0.0;
        for height in heights {
            at += f64::from(height.max(0.0));
            tops.push(at);
        }
        Heights { tops }
    }

    pub fn len(&self) -> usize {
        self.tops.len() - 1
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The whole list's height.
    pub fn total(&self) -> f32 {
        self.tops[self.len()] as f32
    }

    /// Item `i`'s top; the list's bottom past its end.
    pub fn top(&self, i: usize) -> f32 {
        self.tops[i.min(self.len())] as f32
    }

    pub fn height(&self, i: usize) -> f32 {
        self.top(i + 1) - self.top(i)
    }

    /// The item under `y`: the first past the end for `y` below the list,
    /// the first for `y` above it.
    pub fn at(&self, y: f32) -> usize {
        let y = f64::from(y);
        // The first top past `y`, less one: the item that holds `y`.
        let after = self.tops.partition_point(|top| *top <= y);
        after.saturating_sub(1).min(self.len())
    }

    /// The items that show between `top` and `top + height`.
    pub fn range(&self, top: f32, height: f32) -> Range<usize> {
        if self.is_empty() || height <= 0.0 {
            return 0..0;
        }
        let start = self.at(top.max(0.0));
        let bottom = f64::from(top + height);
        let end = self.tops.partition_point(|t| *t < bottom).min(self.len());
        start..end.max(start)
    }
}

/// The list as iced draws it: `range`'s items, built by `item`, between
/// spacers that keep the scrollable's height `heights.total()`. Each item
/// is keyed by its place, so what its widgets keep (a text's cut) follows
/// it as the range moves, instead of being worked out again a frame.
pub fn virtual_list<'a, Message: 'a>(
    look: Look,
    id: Id,
    heights: &Heights,
    range: Range<usize>,
    item: impl Fn(usize) -> Element<'a, Message>,
    on_scroll: impl Fn(Viewport) -> Message + 'a,
    still: bool,
) -> Element<'a, Message> {
    let above = heights.top(range.start);
    let below = heights.total() - heights.top(range.end);
    // iced's keyed column diffs an item against the state of whatever was
    // at its key before without asking whether it is of the same kind
    // (`Widget::diff`, not `Tree::diff`): a fold's head (a button) moved
    // up where an opened one or a row was reads a button's state it never
    // got, and iced panics, "Downcast on stateless state" (#172). Each
    // item under a column of its own is diffed by kind, its state made
    // anew when the kind changed. iced's main branch, after 0.14, diffs
    // by kind (`Tree::diff`): the column can go with its next release.
    let content = column![
        Space::new().width(Length::Fill).height(above),
        keyed_column(range.map(|i| (i, column![item(i)].into()))),
        Space::new().width(Length::Fill).height(below),
    ];
    let thumb = look.t.swoff;
    let pane = scrollable(content)
        .id(id)
        .direction(Direction::Vertical(
            Scrollbar::new().width(6).scroller_width(6).margin(2),
        ))
        .on_scroll(on_scroll)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |theme, status| {
            let mut style = scrollable::default(theme, status);
            for rail in [&mut style.vertical_rail, &mut style.horizontal_rail] {
                rail.background = None;
                rail.border = Border::default();
                rail.scroller.background = thumb.into();
                rail.scroller.border = Border::default().rounded(3.0);
            }
            style
        });
    // A notch steps as GTK's, a flick carries on (#185).
    super::wheel(pane).still(still).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_range_on_screen_over_fifty_thousand_entries() {
        // A day header every 101 items, rows, a taller row every 7th.
        let heights: Vec<f32> = (0..50_000)
            .map(|i| match i {
                i if i % 101 == 0 => 31.0,
                i if i % 7 == 0 => 76.0,
                _ => 54.0,
            })
            .collect();
        let list = Heights::new(heights.iter().copied());
        assert_eq!(list.len(), 50_000);
        let total: f64 = heights.iter().map(|h| f64::from(*h)).sum();
        assert_eq!(f64::from(list.total()), total);

        // At the top: the header and the rows that fit in 800 px.
        let first = list.range(0.0, 800.0);
        assert_eq!(first.start, 0);
        assert!(list.top(first.end - 1) < 800.0);
        assert!(list.top(first.end) >= 800.0);

        // Deep in the list, the same rule, by the offsets alone.
        for at in [10_000usize, 31_337, 49_990] {
            let top = list.top(at) + 10.0;
            let range = list.range(top, 600.0);
            assert_eq!(range.start, at, "the item holding the top");
            assert!(list.top(range.end - 1) < top + 600.0);
            assert!(range.end == list.len() || list.top(range.end) >= top + 600.0);
            assert_eq!(list.at(list.top(at)), at);
        }

        // Past the end and before the start.
        assert_eq!(list.range(list.total() + 50.0, 600.0), 50_000..50_000);
        assert_eq!(list.at(-5.0), 0);
        assert_eq!(Heights::default().range(0.0, 600.0), 0..0);
    }
}
