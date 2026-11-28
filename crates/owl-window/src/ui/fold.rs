//! `Fold`: automated mail of one source (the mockup's `.fold`): its head
//! (a square avatar, the source's title and count, the line under it, a
//! chevron), and, opened, every mail, one a line under it on a guide. No
//! card (opening.md, section 6.4.2): a fold is a row like the others, its
//! head aligned with the rows' faces and lit when one of its mails is
//! unread, its mails marked as rows are. In a virtual list each piece is
//! an item of its own (the head, each mail, the fold's end), so a fold of
//! thousands of mails builds only those on screen.

use iced::widget::{Space, button, column, container, row};
use iced::{Alignment, Element, Length, Padding};

use crate::fonts;
use crate::theme::Look;
use crate::ui::avatar::avatar;
use crate::ui::icon::{Icon, icon};
use crate::ui::marks::{self, Marks};
use crate::ui::text;

/// The head: 9 + 36.4 (two lines) + 9, rounded (`.fh{padding:9px 14px 9px
/// 35px}`).
const HEAD: f32 = 54.0;
/// The head's face lines up with the rows' (8 + the checkbox's 18 + 9).
const HEAD_LEFT: f32 = 35.0;
/// A mail's line (`.fi{min-height:32px}`).
pub const MAIL: f32 = 32.0;
/// The mails' guide, its place and width (`.fitems{margin-left:49px;
/// box-shadow:inset 2px 0 0 var(--div)}`), and the mail's padding after it.
const GUIDE_AT: f32 = 49.0;
const GUIDE: f32 = 2.0;
const MAIL_LEFT: f32 = 14.0;
const RIGHT: f32 = 14.0;

/// The head's height in a list, closed, its hairline in it.
pub const HEAD_CLOSED: f32 = HEAD;
/// Opened: the hairline goes under its last mail.
pub const HEAD_OPEN: f32 = HEAD;
/// The fold's end under its mails: its hairline.
pub const END: f32 = 1.0;

/// A fold's head: its source's title and count, the line under it (what
/// agents counted, its source), "Lire et ranger", the chevron.
pub struct Head<Message> {
    look: Look,
    title: String,
    count: u64,
    line: String,
    unread: bool,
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
        unread: false,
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

    /// One of its mails is unread: lit as an unread row (`.fold.lit`).
    pub fn unread(mut self, unread: bool) -> Self {
        self.unread = unread;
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
        let (title_font, title_ink, count_ink, line_ink) = if h.unread {
            (fonts::MANROPE_EXTRABOLD, t.text, t.text, t.text2)
        } else {
            (fonts::MANROPE, t.dim, t.faint, t.faint)
        };
        let title = row![
            text(h.title.clone())
                .size(13.0)
                .font(title_font)
                .color(title_ink)
                .reserve(count.len() as f32 * 8.5 + 6.0),
            text(count)
                .size(11.5)
                .font(fonts::UNBOUNDED)
                .color(count_ink),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let lines = column![
            title,
            text(h.line).size(12.0).color(line_ink).width(Length::Fill),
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
        let face = avatar(look, &h.title).automated().unlit(!h.unread);
        let content = row![face, lines, tail]
            .spacing(9)
            .align_y(Alignment::Center);
        let cursor = h.cursor;
        let mut head = button(content)
            .padding(Padding {
                top: 9.0,
                right: RIGHT,
                bottom: 9.0,
                left: HEAD_LEFT,
            })
            .width(Length::Fill)
            .height(HEAD)
            .style(move |_, status| button::Style {
                background: marks::ground(look, cursor, status),
                ..button::Style::default()
            });
        if let Some(message) = h.on_press {
            head = head.on_press(message);
        }
        let state = Marks {
            unread: h.unread,
            rule: !h.open,
            ..Marks::default()
        };
        container(marks::marked(look, state, head))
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
        let (who_font, who_ink, subject_ink, time_font, time_ink) = if m.open {
            (
                fonts::MANROPE_BOLD,
                t.text,
                t.text2,
                fonts::MANROPE,
                t.text2,
            )
        } else if m.unread {
            (
                fonts::MANROPE_EXTRABOLD,
                t.text,
                t.text2,
                fonts::MANROPE_BOLD,
                t.text,
            )
        } else {
            (fonts::MANROPE, t.dim, t.faint, fonts::MANROPE, t.faint)
        };
        let words = row![
            text(m.who.clone()).size(13.0).font(who_font).color(who_ink),
            text(m.subject)
                .size(13.0)
                .color(subject_ink)
                .width(Length::Fill),
        ]
        .spacing(4)
        .width(Length::Fill);
        let face = avatar(look, &m.who)
            .automated()
            .size(20.0)
            .unlit(!m.unread && !m.open);
        let content = row![
            container(face).width(22).align_x(Alignment::Center),
            words,
            text(m.time).size(11.5).font(time_font).color(time_ink),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .height(Length::Fill);
        // The guide the fold's mails hang on; the open band covers it.
        let div = t.div;
        let guide = container(Space::new().width(GUIDE).height(Length::Fill)).style(move |_| {
            container::Style {
                background: (!m.open).then(|| div.into()),
                ..container::Style::default()
            }
        });
        let content = row![
            Space::new().width(GUIDE_AT),
            guide,
            container(content)
                .padding(Padding::default().left(MAIL_LEFT).right(RIGHT))
                .width(Length::Fill),
        ]
        .height(Length::Fill);
        let cursor = m.cursor;
        let mut line = button(content)
            .padding(0)
            .width(Length::Fill)
            .height(MAIL)
            .style(move |_, status| button::Style {
                background: marks::ground(look, cursor, status),
                ..button::Style::default()
            });
        if let Some(message) = m.on_press {
            line = line.on_press(message);
        }
        let state = Marks {
            unread: m.unread,
            open: m.open,
            ..Marks::default()
        };
        container(marks::marked(look, state, line))
            .height(MAIL)
            .into()
    }
}

/// The fold's end, under its last mail: its hairline.
pub fn fold_end<'a, Message: 'a>(look: Look) -> Element<'a, Message> {
    let div = look.t.div;
    container(Space::new().width(Length::Fill).height(END))
        .style(move |_| container::Style {
            background: Some(div.into()),
            ..container::Style::default()
        })
        .into()
}
