//! `Fold`: automated mail of one source in one card (the mockup's `.fold`):
//! its head (a square avatar, the source's title and count, the line under
//! it, a chevron), and, opened, every mail, one a line. In a virtual list
//! each piece is an item of its own (the head, each mail, the card's end),
//! so a fold of thousands of mails builds only those on screen; each piece
//! draws its part of the card: the rim as a 1 px frame, the card inside.

use iced::border::Radius;
use iced::widget::{Space, button, column, container, row};
use iced::{Alignment, Border, Color, Element, Length, Padding};

use crate::fonts;
use crate::theme::{Look, over};
use crate::ui::avatar::avatar;
use crate::ui::icon::{Icon, icon};
use crate::ui::row::ground;
use crate::ui::text;

/// The card's margin above and below (`.fold{margin:4px 2px 6px}`).
const ABOVE: f32 = 4.0;
const BELOW: f32 = 6.0;
/// The head: 8 + 36.4 (two lines) + 8, rounded.
const HEAD: f32 = 52.0;
const RADIUS: f32 = 12.0;
/// A mail's line (`.fi{min-height:28px}`).
pub const MAIL: f32 = 28.0;
/// The mails' padding above and below (`.fitems{padding:4px 6px 6px}`).
const MAILS_ABOVE: f32 = 4.0;
const MAILS_BELOW: f32 = 6.0;

/// The head's height in a list, closed: margin, rim, head, rim, margin.
pub const HEAD_CLOSED: f32 = ABOVE + 1.0 + HEAD + 1.0 + BELOW;
/// Opened: margin, rim, head, the line under it, the mails' padding.
pub const HEAD_OPEN: f32 = ABOVE + 1.0 + HEAD + 1.0 + MAILS_ABOVE;
/// The card's end under its mails: padding, rim, margin.
pub const END: f32 = MAILS_BELOW + 1.0 + BELOW;

/// Which part of the card a piece is. A middle piece is a mail's line,
/// [`MAIL`] high.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Whole,
    Top,
    Middle,
    Bottom,
}

/// The card's colours, opaque over the window: the rim and the card are
/// washes, and pieces drawn one inside the other must not add up.
fn colours(look: Look) -> (Color, Color) {
    let t = look.t;
    (over(t.rim, t.win), over(t.card, t.win))
}

/// `content` in its part of the card.
fn piece<'a, Message: 'a>(
    look: Look,
    part: Part,
    content: Element<'a, Message>,
) -> Element<'a, Message> {
    let (rim, card) = colours(look);
    if part == Part::Middle {
        // Side by side, never one over the other: a mail's line has no
        // edge for a fractional scale to blend with the next one's.
        let line = move || {
            container(Space::new().width(1).height(MAIL)).style(move |_| container::Style {
                background: Some(rim.into()),
                ..container::Style::default()
            })
        };
        return row![
            line(),
            container(content)
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(card.into()),
                    ..container::Style::default()
                }),
            line(),
        ]
        .into();
    }
    let (outer, inner, frame) = match part {
        Part::Whole => (
            Radius::new(RADIUS),
            Radius::new(RADIUS - 1.0),
            Padding::new(1.0),
        ),
        Part::Top => (
            Radius::new(0.0).top_left(RADIUS).top_right(RADIUS),
            Radius::new(0.0)
                .top_left(RADIUS - 1.0)
                .top_right(RADIUS - 1.0),
            Padding::new(1.0).bottom(0.0),
        ),
        // Drawn above.
        Part::Middle => (Radius::new(0.0), Radius::new(0.0), Padding::new(0.0)),
        Part::Bottom => (
            Radius::new(0.0).bottom_left(RADIUS).bottom_right(RADIUS),
            Radius::new(0.0)
                .bottom_left(RADIUS - 1.0)
                .bottom_right(RADIUS - 1.0),
            Padding::new(1.0).top(0.0),
        ),
    };
    container(
        container(content)
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(card.into()),
                border: Border {
                    radius: inner,
                    ..Border::default()
                },
                ..container::Style::default()
            }),
    )
    .padding(frame)
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: Some(rim.into()),
        border: Border {
            radius: outer,
            ..Border::default()
        },
        ..container::Style::default()
    })
    .into()
}

/// A fold's head: its source's title and count, the line under it (what
/// agents counted, its source), "Lire et ranger", the chevron.
pub struct Head<Message> {
    look: Look,
    title: String,
    count: u64,
    line: String,
    open: bool,
    cursor: bool,
    on_press: Option<Message>,
    archive: Option<(String, Message)>,
    /// Archived, leaving: its button in the account's colour
    /// (`.fold.leaving .fh .btn`).
    leaving: bool,
}

pub fn fold_head<Message>(
    look: Look,
    title: impl Into<String>,
    count: u64,
    line: impl Into<String>,
) -> Head<Message> {
    Head {
        look,
        title: title.into(),
        count,
        line: line.into(),
        open: false,
        cursor: false,
        on_press: None,
        archive: None,
        leaving: false,
    }
}

impl<Message> Head<Message> {
    /// Its button before the chevron (`.fa .btn`): every mail it lists.
    pub fn archive(mut self, words: impl Into<String>, message: Message) -> Self {
        self.archive = Some((words.into(), message));
        self
    }

    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// Archived whole, while it leaves.
    pub fn leaving(mut self, leaving: bool) -> Self {
        self.leaving = leaving;
        self
    }

    /// Where the keys are.
    pub fn cursor(mut self, cursor: bool) -> Self {
        self.cursor = cursor;
        self
    }

    pub fn on_press(mut self, message: Message) -> Self {
        self.on_press = Some(message);
        self
    }

    pub fn height(&self) -> f32 {
        if self.open { HEAD_OPEN } else { HEAD_CLOSED }
    }
}

impl<'a, Message: Clone + 'a> From<Head<Message>> for Element<'a, Message> {
    fn from(h: Head<Message>) -> Self {
        let look = h.look;
        let t = look.t;
        let height = h.height();
        let count = h.count.to_string();
        let title = row![
            text(h.title.clone())
                .size(13.0)
                .font(fonts::MANROPE_BOLD)
                .color(t.text)
                .reserve(count.len() as f32 * 8.5 + 6.0),
            text(count).size(11.5).font(fonts::UNBOUNDED).color(t.dim),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let lines = column![
            title,
            text(h.line).size(12.0).color(t.faint).width(Length::Fill),
        ]
        .width(Length::Fill);
        let chevron = if h.open {
            Icon::ChevronDown
        } else {
            Icon::Chevron
        };
        let mut tail = row![].spacing(4).align_y(Alignment::Center);
        if let Some((words, message)) = h.archive {
            let button = crate::ui::button(look, words)
                .small()
                .icon(Icon::Archive)
                .on_press(message);
            tail = tail.push(if h.leaving { button.primary() } else { button });
        }
        tail = tail.push(icon(chevron, 14.0, t.faint));
        let content = row![avatar(look, &h.title).automated(), lines, tail]
            .spacing(9)
            .align_y(Alignment::Center);
        let cursor = h.cursor;
        let radius = if h.open {
            Radius::new(0.0)
                .top_left(RADIUS - 1.0)
                .top_right(RADIUS - 1.0)
        } else {
            Radius::new(RADIUS - 1.0)
        };
        let mut head = button(content)
            .padding(8)
            .width(Length::Fill)
            .height(HEAD)
            .style(move |_, status| button::Style {
                background: ground(look, false, cursor, status).map(Into::into),
                border: Border {
                    radius,
                    ..Border::default()
                },
                ..button::Style::default()
            });
        if let Some(message) = h.on_press {
            head = head.on_press(message);
        }
        let card: Element<'a, Message> = if h.open {
            let div = t.div;
            piece(
                look,
                Part::Top,
                column![
                    head,
                    container(Space::new().width(Length::Fill).height(1)).style(move |_| {
                        container::Style {
                            background: Some(div.into()),
                            ..container::Style::default()
                        }
                    }),
                    Space::new().height(MAILS_ABOVE),
                ]
                .into(),
            )
        } else {
            piece(look, Part::Whole, head.into())
        };
        let below = if h.open { 0.0 } else { BELOW };
        container(card)
            .padding(Padding::default().top(ABOVE).bottom(below))
            .height(height)
            .into()
    }
}

/// One of a fold's mails, opened: its sender, its subject, its time.
pub struct Mail<Message> {
    look: Look,
    who: String,
    subject: String,
    time: String,
    unread: bool,
    open: bool,
    cursor: bool,
    on_press: Option<Message>,
}

pub fn fold_mail<Message>(
    look: Look,
    who: impl Into<String>,
    subject: impl Into<String>,
    time: impl Into<String>,
) -> Mail<Message> {
    Mail {
        look,
        who: who.into(),
        subject: subject.into(),
        time: time.into(),
        unread: false,
        open: false,
        cursor: false,
        on_press: None,
    }
}

impl<Message> Mail<Message> {
    pub fn unread(mut self, unread: bool) -> Self {
        self.unread = unread;
        self
    }

    /// In the reader.
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    pub fn cursor(mut self, cursor: bool) -> Self {
        self.cursor = cursor;
        self
    }

    pub fn on_press(mut self, message: Message) -> Self {
        self.on_press = Some(message);
        self
    }
}

impl<'a, Message: Clone + 'a> From<Mail<Message>> for Element<'a, Message> {
    fn from(m: Mail<Message>) -> Self {
        let look = m.look;
        let t = look.t;
        let (who_font, who_ink) = if m.unread {
            (fonts::MANROPE_EXTRABOLD, t.text)
        } else {
            (fonts::MANROPE_BOLD, t.text2)
        };
        let words = row![
            text(m.who.clone()).size(12.5).font(who_font).color(who_ink),
            text(m.subject).size(12.5).color(t.dim).width(Length::Fill),
        ]
        .spacing(4)
        .width(Length::Fill);
        let content = row![
            container(avatar(look, &m.who).automated().size(20.0).unread(m.unread))
                .width(27)
                .align_x(Alignment::End),
            words,
            text(m.time).size(11.5).color(t.faint),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .height(Length::Fill);
        let (open, cursor) = (m.open, m.cursor);
        let mut line = button(content)
            .padding(Padding::from([0.0, 4.0]).left(0.0))
            .width(Length::Fill)
            .height(MAIL)
            .style(move |_, status| button::Style {
                background: ground(look, open, cursor, status).map(Into::into),
                border: Border::default().rounded(6.0),
                ..button::Style::default()
            });
        if let Some(message) = m.on_press {
            line = line.on_press(message);
        }
        piece(
            look,
            Part::Middle,
            container(line).padding([0.0, 6.0]).into(),
        )
    }
}

/// The card's end, under its last mail.
pub fn fold_end<'a, Message: 'a>(look: Look) -> Element<'a, Message> {
    container(piece(
        look,
        Part::Bottom,
        Space::new().width(Length::Fill).height(MAILS_BELOW).into(),
    ))
    .padding(Padding::default().bottom(BELOW))
    .height(END)
    .into()
}
