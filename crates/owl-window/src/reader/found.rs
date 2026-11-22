//! A search's result found only in an attachment's text (window-reading.md,
//! section 7): the reader says where, with the text around the first word
//! found, each word marked (the mockup's `.found`). The text is the
//! background process's (`attachment_text`): the store keeps its index
//! only.

use iced::widget::{container, rich_text, row, span};
use iced::{Border, Color, Element, Length, Padding, Task};
use owl_query::Query;
use owl_store::AttachmentId;
use owl_types::{AccountId, LocalId};
use owl_words::search as words;

use super::{Ctx, Cx, Msg, Reader};
use crate::fonts;
use crate::search::excerpt::{Piece, excerpt};
use crate::ui::message_head::INDENT;
use crate::ui::{Icon, icon};

/// Where a search found its words, for the reader to ask the text of.
#[derive(Debug, Clone)]
pub struct Found {
    pub account: AccountId,
    pub message: LocalId,
    pub attachment: AttachmentId,
    /// The attachment's name, else its type.
    pub name: String,
    pub query: Query,
}

/// What the reader shows of it: its excerpt, once the text came.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Excerpt {
    pub message: LocalId,
    pub name: String,
    pub pieces: Option<Vec<Piece>>,
}

/// A mark's wash (`.found mark`): the mockup's amber at 45 %.
const MARK: Color = Color {
    r: 245.0 / 255.0,
    g: 180.0 / 255.0,
    b: 74.0 / 255.0,
    a: 0.45,
};

/// Splits `said` around `marker`, a placeholder's value: the words before
/// and after it, in the language's order.
fn around(said: &str, marker: &str) -> (String, String) {
    match said.split_once(marker) {
        Some((before, after)) => (before.to_owned(), after.to_owned()),
        None => (said.to_owned(), String::new()),
    }
}

const MARKER: &str = "\u{1}";

impl Reader {
    /// The excerpt of the result shown, when a search found its words in
    /// an attachment's text only.
    pub fn excerpt(&self) -> Option<&Excerpt> {
        self.found.as_ref()
    }

    /// The result shown was found in `found`'s attachment: its text asked
    /// of the background process, and cut around the words. `None`, or no
    /// background process, says nothing.
    pub fn find(&mut self, found: Option<Found>, cx: &Ctx<'_>) -> Task<Msg> {
        self.found = None;
        let (Some(found), Some(client)) = (found, cx.client.clone()) else {
            return Task::none();
        };
        self.found = Some(Excerpt {
            message: found.message,
            name: found.name,
            pieces: None,
        });
        let generation = self.generation;
        let query = found.query;
        let (account, attachment) = (found.account, found.attachment);
        Task::perform(
            async move {
                client
                    .attachment_text(account.as_str(), attachment.0, 0)
                    .await
            },
            move |answer| {
                let pieces = match answer {
                    Ok(answer) => excerpt(&answer.text, &query),
                    Err(e) => {
                        tracing::warn!(error = %e, "an attachment's text did not come");
                        None
                    }
                };
                Msg::FoundText { generation, pieces }
            },
        )
    }

    pub(super) fn found_text(&mut self, generation: u64, pieces: Option<Vec<Piece>>) {
        if generation != self.generation {
            return;
        }
        if let Some(found) = self.found.as_mut() {
            found.pieces = pieces;
        }
    }

    /// "Trouvé dans le texte de devis.pdf : « … »", the words marked.
    pub(super) fn found_view<'a>(&'a self, cx: Cx<'a>) -> Option<Element<'a, Msg>> {
        let found = self.found.as_ref()?;
        let pieces = found.pieces.as_ref()?;
        let t = cx.look.t;
        let (before, after) = around(&words::found_text(cx.lang, MARKER), MARKER);
        let (open, close) = around(&words::excerpt(cx.lang, MARKER), MARKER);
        let mut spans = vec![
            span(before),
            span(found.name.clone()).font(fonts::MANROPE_BOLD),
            span(after),
            span(" "),
            span(open),
        ];
        for piece in pieces {
            let mut s = span(piece.text.clone());
            if piece.marked {
                s = s
                    .background(MARK)
                    .border(Border::default().rounded(3.0))
                    .padding(Padding::from([0.0, 2.0]));
            }
            spans.push(s);
        }
        spans.push(span(close));
        let said = rich_text::<(), _, _, _>(spans)
            .size(13.0)
            .line_height(1.5)
            .color(t.text2)
            .width(Length::Fill);
        let wash = t.wait_bg;
        Some(
            container(
                container(
                    row![icon(Icon::Clip, 13.0, t.text2), said]
                        .spacing(6)
                        .align_y(iced::Alignment::Start),
                )
                .padding([9, 12])
                .max_width(560)
                .style(move |_| container::Style {
                    background: Some(wash.into()),
                    border: Border::default().rounded(10.0),
                    ..container::Style::default()
                }),
            )
            .padding(Padding::default().left(INDENT).bottom(14.0))
            .into(),
        )
    }
}
