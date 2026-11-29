//! `Tip`: what an element says on hover (the mockup's `.tip`, `.tipf`): a
//! recipient's address over its chip, why Envoyer waits over it, and what
//! a control that shows no words does, with its key (daily-use.md, section
//! 9). Small words on the toast's colours, over the element; a key as the
//! kit's key hint, on that ground.

use iced::widget::{container, row, text, tooltip};
use iced::{Alignment, Border, Color, Element, Padding, Shadow, Vector};

use crate::fonts;
use crate::theme::Look;

/// What a control says of itself on hover: its words, and the key that
/// does the same when there is one. The kit's controls that draw no words
/// take one, so none is built without them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hint {
    pub words: String,
    pub key: Option<String>,
}

/// `words`, without a key.
pub fn hint(words: impl Into<String>) -> Hint {
    Hint {
        words: words.into(),
        key: None,
    }
}

impl Hint {
    /// The key that does the same: "Transférer `f`".
    pub fn key(mut self, key: &str) -> Self {
        self.key = Some(key.to_owned());
        self
    }

    /// The key alone, for a control whose words show but not its key.
    pub fn key_only(key: &str) -> Self {
        Hint {
            words: String::new(),
            key: Some(key.to_owned()),
        }
    }
}

/// `content`, saying `words` while the pointer is over it; nothing more
/// when `words` is empty.
pub fn tip<'a, Message: 'a>(
    look: Look,
    content: impl Into<Element<'a, Message>>,
    words: impl Into<String>,
) -> Element<'a, Message> {
    hinted(look, content, hint(words))
}

/// `content`, saying `words` under it while the pointer is over it: for
/// what sits at the window's top edge, where a tip above has no room.
pub fn tip_below<'a, Message: 'a>(
    look: Look,
    content: impl Into<Element<'a, Message>>,
    words: impl Into<String>,
) -> Element<'a, Message> {
    placed(look, content, hint(words), tooltip::Position::Bottom)
}

/// [`hinted`], its tip under it: at the window's top edge.
pub fn hinted_below<'a, Message: 'a>(
    look: Look,
    content: impl Into<Element<'a, Message>>,
    hint: Hint,
) -> Element<'a, Message> {
    placed(look, content, hint, tooltip::Position::Bottom)
}

/// `content`, saying its hint's words and key while the pointer is over
/// it; nothing more when the hint is empty.
pub fn hinted<'a, Message: 'a>(
    look: Look,
    content: impl Into<Element<'a, Message>>,
    hint: Hint,
) -> Element<'a, Message> {
    placed(look, content, hint, tooltip::Position::Top)
}

fn placed<'a, Message: 'a>(
    look: Look,
    content: impl Into<Element<'a, Message>>,
    hint: Hint,
    position: tooltip::Position,
) -> Element<'a, Message> {
    let content = content.into();
    if hint.words.is_empty() && hint.key.is_none() {
        return content;
    }
    let t = look.t;
    let mut said = row![].spacing(8).align_y(Alignment::Center);
    if !hint.words.is_empty() {
        said = said.push(
            text(hint.words)
                .size(12.0)
                .line_height(1.4)
                .font(fonts::MANROPE_SEMIBOLD)
                .color(t.toast_text),
        );
    }
    if let Some(key) = hint.key {
        said = said.push(key_on_toast(look, key));
    }
    let said = container(said).max_width(340).padding([8, 10]);
    tooltip(content, said, position)
        .gap(6)
        .style(move |_| container::Style {
            background: Some(t.toast.into()),
            border: Border::default().rounded(8.0),
            shadow: Shadow {
                color: Color::from_rgba8(0, 0, 0, 0.35),
                offset: Vector::new(0.0, 10.0),
                blur_radius: 30.0,
            },
            ..container::Style::default()
        })
        .into()
}

/// The kit's key hint on the toast's ground (`.tipf kbd`): its ink, a
/// light rim and a lighter ground.
fn key_on_toast<'a, Message: 'a>(look: Look, key: String) -> Element<'a, Message> {
    let ink = look.t.toast_text;
    container(
        text(key)
            .size(10.5)
            .line_height(1.0)
            .font(fonts::MANROPE_BOLD)
            .color(ink),
    )
    .padding(Padding {
        top: 2.0,
        right: 4.0,
        bottom: 2.0,
        left: 4.0,
    })
    .style(move |_| container::Style {
        background: Some(Color::from_rgba(1.0, 1.0, 1.0, 0.1).into()),
        border: Border::default()
            .rounded(5.0)
            .color(Color::from_rgba(1.0, 1.0, 1.0, 0.3))
            .width(1.0),
        ..container::Style::default()
    })
    .into()
}
