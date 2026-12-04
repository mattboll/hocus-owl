//! `Popover`: a small card of choices (the mockup's `.pop`): its title
//! and ✕, its choices (`.opt`: a key, words, what it means at the right),
//! and the one fact under them (`.pf`). [`super::anchored`] hangs it
//! under what opened it.

use iced::widget::{Space, button, column, container, row, text};
use iced::{Alignment, Border, Color, Element, Length, Padding, Shadow, Vector};

use crate::fonts;
use crate::theme::Look;
use crate::ui::icon::{Icon, icon};
use crate::ui::tip::{Hint, hinted};

/// Its width (`.pop{width:340px}`).
pub const WIDTH: f32 = 340.0;

pub struct Popover<'a, Message> {
    look: Look,
    title: String,
    close: Hint,
    on_close: Message,
    body: Vec<Element<'a, Message>>,
    foot: Option<String>,
}

/// A popover titled `title`, its ✕ giving `on_close`, `close` said over
/// it ("Fermer `Échap`").
pub fn popover<'a, Message>(
    look: Look,
    title: impl Into<String>,
    close: Hint,
    on_close: Message,
) -> Popover<'a, Message> {
    Popover {
        look,
        title: title.into(),
        close,
        on_close,
        body: Vec::new(),
        foot: None,
    }
}

impl<'a, Message: Clone + 'a> Popover<'a, Message> {
    /// A choice, or anything, after the others.
    pub fn push(mut self, part: impl Into<Element<'a, Message>>) -> Self {
        self.body.push(part.into());
        self
    }

    /// The line under the choices, over a rule.
    pub fn foot(mut self, words: impl Into<String>) -> Self {
        self.foot = Some(words.into());
        self
    }
}

impl<'a, Message: Clone + 'a> From<Popover<'a, Message>> for Element<'a, Message> {
    fn from(p: Popover<'a, Message>) -> Self {
        let t = p.look.t;
        let mut parts = column![
            row![
                text(p.title)
                    .size(13.0)
                    .font(fonts::MANROPE_EXTRABOLD)
                    .color(t.text)
                    .width(Length::Fill),
                hinted(
                    p.look,
                    button(icon(Icon::X, 13.0, t.dim))
                        .padding(5)
                        .on_press(p.on_close)
                        .style(|_, _| button::Style::default()),
                    p.close,
                ),
            ]
            .align_y(Alignment::Center)
            .padding(Padding {
                top: 6.0,
                right: 8.0,
                bottom: 2.0,
                left: 8.0,
            }),
        ]
        .spacing(2);
        for part in p.body {
            parts = parts.push(part);
        }
        if let Some(words) = p.foot {
            let div = t.div;
            parts = parts.push(
                column![
                    container(Space::new().width(Length::Fill).height(1)).style(move |_| {
                        container::Style {
                            background: Some(div.into()),
                            ..container::Style::default()
                        }
                    }),
                    container(
                        text(words)
                            .size(11.5)
                            .line_height(1.45)
                            .color(t.faint)
                            .width(Length::Fill)
                    )
                    .padding(Padding {
                        top: 8.0,
                        right: 8.0,
                        bottom: 4.0,
                        left: 8.0,
                    }),
                ]
                .padding(Padding::default().top(4.0)),
            );
        }
        card(p.look, parts.into())
    }
}

/// The card: the menu's ground, its rim and its shadow.
pub fn card<'a, Message: 'a>(look: Look, content: Element<'a, Message>) -> Element<'a, Message> {
    let t = look.t;
    let (menu, rim, shadow) = (t.menu, t.ctlrim, t.shadow);
    container(content)
        .width(WIDTH)
        .padding(8)
        .style(move |_| container::Style {
            background: Some(menu.into()),
            border: Border::default().rounded(14.0).color(rim).width(1.0),
            shadow: Shadow {
                color: shadow,
                offset: Vector::new(0.0, 18.0),
                blur_radius: 50.0,
            },
            ..container::Style::default()
        })
        .into()
}

/// A popover's choice (`.opt`): its words, and, when it has them, what it
/// means at its right and its key in its tip (opening.md, section 6.4.1),
/// the words then in bold. An account's choice (`.frommenu button`) has
/// its colour's dot first, its value right after its words, and the one
/// chosen stands on the selection's ground.
pub struct Choice<'a, Message> {
    look: Look,
    words: String,
    key: Option<&'a str>,
    value: Option<String>,
    dot: Option<Color>,
    /// Under the words, dim: an address under its name (`.w10fm`).
    below: Option<String>,
    /// At the right, on the accent's pill: "reçu ici".
    tag: Option<String>,
    checked: bool,
    on_press: Message,
}

pub fn choice<'a, Message>(
    look: Look,
    words: impl Into<String>,
    on_press: Message,
) -> Choice<'a, Message> {
    Choice {
        look,
        words: words.into(),
        key: None,
        value: None,
        dot: None,
        below: None,
        tag: None,
        checked: false,
        on_press,
    }
}

impl<'a, Message> Choice<'a, Message> {
    pub fn key(mut self, key: &'a str) -> Self {
        self.key = Some(key);
        self
    }

    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }

    /// An account's colour, a 9 px dot before the words.
    pub fn dot(mut self, colour: Color) -> Self {
        self.dot = Some(colour);
        self
    }

    /// A second line under the words, dim.
    pub fn below(mut self, below: impl Into<String>) -> Self {
        self.below = Some(below.into());
        self
    }

    /// A pill at the right, on the accent.
    pub fn tag(mut self, tag: impl Into<String>) -> Self {
        self.tag = Some(tag.into());
        self
    }

    /// The choice in force, on the selection's ground.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }
}

impl<'a, Message: Clone + 'a> From<Choice<'a, Message>> for Element<'a, Message> {
    fn from(c: Choice<'a, Message>) -> Self {
        let t = c.look.t;
        let keyed = c.key.is_some();
        let font = if keyed {
            fonts::MANROPE_BOLD
        } else {
            fonts::MANROPE
        };
        let words = text(c.words.clone()).size(13.5).font(font).color(t.text);
        let content: Element<'a, Message> = if let Some(below) = c.below {
            let accent = c.look.accent;
            let mut line = row![
                column![
                    text(c.words)
                        .size(13.5)
                        .font(fonts::MANROPE_BOLD)
                        .color(t.text),
                    text(below).size(12.5).font(fonts::MANROPE).color(t.dim),
                ]
                .spacing(1)
                .width(Length::Fill),
            ]
            .spacing(10)
            .align_y(Alignment::Center);
            if let Some(tag) = c.tag {
                line = line.push(
                    container(
                        text(tag)
                            .size(11.0)
                            .font(fonts::MANROPE_EXTRABOLD)
                            .color(t.on_acc),
                    )
                    .padding([2, 8])
                    .style(move |_| container::Style {
                        background: Some(accent.acc.into()),
                        border: Border::default().rounded(9.0),
                        ..container::Style::default()
                    }),
                );
            }
            line.into()
        } else if let Some(colour) = c.dot {
            let mut line = row![
                container(Space::new().width(9).height(9)).style(move |_| container::Style {
                    background: Some(colour.into()),
                    border: Border::default().rounded(4.5),
                    ..container::Style::default()
                }),
                words,
            ]
            .spacing(9)
            .align_y(Alignment::Center);
            if let Some(value) = c.value {
                line = line.push(text(value).size(12.0).color(t.dim));
            }
            line.into()
        } else if keyed || c.value.is_some() {
            let mut line = row![].spacing(10).align_y(Alignment::Center);
            line = line.push(words.width(Length::Fill));
            if let Some(value) = c.value {
                line = line.push(text(value).size(12.0).color(t.dim));
            }
            line.into()
        } else {
            words.into()
        };
        let checked = c.checked;
        let choice = button(content)
            .width(Length::Fill)
            .padding([7, 8])
            .on_press(c.on_press)
            .style(move |_, status| button::Style {
                background: (checked
                    || matches!(status, button::Status::Hovered | button::Status::Pressed))
                .then_some(t.sel.into()),
                border: Border::default().rounded(9.0),
                ..button::Style::default()
            });
        match c.key {
            Some(key) => crate::ui::hinted(c.look, choice, crate::ui::Hint::key_only(key)),
            None => choice.into(),
        }
    }
}
