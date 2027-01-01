//! `MessageHead`: a message's head in the reader (the mockup's `.mh`),
//! open: its sender's avatar, name and address, to whom, its date; folded
//! to one line: the sender, the text's start, a short date and a clip when
//! it has attachments. A folded head opens its message when pressed.

use iced::widget::{Space, button, column, container, row, stack};
use iced::{Alignment, Border, Element, Length, Padding};

use crate::fonts;
use crate::theme::Look;
use crate::ui::avatar::avatar;
use crate::ui::icon::{Icon, icon};
use crate::ui::text::text;

pub struct MessageHead<Message> {
    look: Look,
    /// The sender's name as shown ("Toi" for the account's owner).
    name: String,
    address: String,
    /// The name the avatar's initials come from, when not the one shown:
    /// the owner's own ("AM", never "T" for "Toi").
    face: Option<String>,
    me: bool,
    automated: bool,
    /// "à toi", "à Gérard Lenoir".
    to: String,
    date: String,
    /// Folded: the text's start, and whether it has attachments.
    folded: Option<(String, bool)>,
    /// Where the reading starts (the mockup's S47): a bar in the
    /// account's colour at its left edge.
    marked: bool,
    on_press: Option<Message>,
    /// After the address: "Désabonné le…" (and whether its mail keeps
    /// coming), then "Se désabonner" (gmail-misses.md section 1.2).
    left: Option<(String, bool)>,
    unsubscribe: Option<(String, Message)>,
    /// The printer after the date, always there on an open mail
    /// (gmail-misses.md section 4.2, the mockup's S59): its tip's words.
    print: Option<(String, Message)>,
}

/// An open message's head.
pub fn message_head<Message>(
    look: Look,
    name: impl Into<String>,
    address: impl Into<String>,
) -> MessageHead<Message> {
    MessageHead {
        look,
        name: name.into(),
        address: address.into(),
        face: None,
        me: false,
        automated: false,
        to: String::new(),
        date: String::new(),
        folded: None,
        marked: false,
        on_press: None,
        left: None,
        unsubscribe: None,
        print: None,
    }
}

impl<Message> MessageHead<Message> {
    /// "Se désabonner" next to the sender, as Gmail places it (`.us15r`).
    pub fn unsubscribe(mut self, words: impl Into<String>, message: Message) -> Self {
        self.unsubscribe = Some((words.into(), message));
        self
    }

    /// "Imprimer ce mail": the printer after the date.
    pub fn print(mut self, words: impl Into<String>, message: Message) -> Self {
        self.print = Some((words.into(), message));
        self
    }

    /// "Désabonné le…" next to the sender; `more`, its mail keeps coming.
    pub fn left(mut self, words: impl Into<String>, more: bool) -> Self {
        self.left = Some((words.into(), more));
        self
    }

    /// The account's owner wrote it: the avatar on the account's colour.
    pub fn me(mut self) -> Self {
        self.me = true;
        self
    }

    /// The avatar's initials from `name` instead of the one shown.
    pub fn face(mut self, name: impl Into<String>) -> Self {
        self.face = Some(name.into());
        self
    }

    pub fn automated(mut self, automated: bool) -> Self {
        self.automated = automated;
        self
    }

    pub fn to(mut self, to: impl Into<String>) -> Self {
        self.to = to.into();
        self
    }

    pub fn date(mut self, date: impl Into<String>) -> Self {
        self.date = date.into();
        self
    }

    /// Folded to one line: the start of its text; a clip when it has
    /// attachments.
    pub fn folded(mut self, start: impl Into<String>, clip: bool) -> Self {
        self.folded = Some((start.into(), clip));
        self
    }

    pub fn marked(mut self, marked: bool) -> Self {
        self.marked = marked;
        self
    }

    pub fn on_press(mut self, message: Message) -> Self {
        self.on_press = Some(message);
        self
    }
}

impl<'a, Message: Clone + 'a> From<MessageHead<Message>> for Element<'a, Message> {
    fn from(h: MessageHead<Message>) -> Self {
        let t = h.look.t;
        let size = if h.folded.is_some() { 26.0 } else { 34.0 };
        let mut face = avatar(h.look, h.face.as_deref().unwrap_or(&h.name)).size(size);
        if h.me {
            face = face.me();
        }
        if h.automated {
            face = face.automated();
        }
        let content: Element<'a, Message> = match h.folded {
            Some((start, clip)) => {
                let mut end = row![text(h.date).size(12.0).color(t.faint)]
                    .spacing(5)
                    .align_y(Alignment::Center);
                if clip {
                    end = end.push(text("·").size(12.0).color(t.faint));
                    end = end.push(icon(Icon::Clip, 12.0, t.faint));
                }
                row![
                    face,
                    row![
                        text(h.name)
                            .size(13.0)
                            .font(fonts::MANROPE_BOLD)
                            .color(t.text),
                        text(start).size(12.5).color(t.dim).width(Length::Fill),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                    end,
                ]
                .spacing(10)
                .align_y(Alignment::Center)
                .padding(Padding::from([8.0, 0.0]))
                .into()
            }
            None => {
                let mut who = row![
                    text(h.name)
                        .size(14.0)
                        .font(fonts::MANROPE_BOLD)
                        .color(t.text)
                ]
                .spacing(6)
                .align_y(Alignment::End);
                let aside = h.unsubscribe.is_some();
                if !h.address.is_empty() {
                    let address = text(h.address)
                        .size(12.0)
                        .font(fonts::MANROPE)
                        .color(t.faint);
                    who = who.push(if aside {
                        address
                    } else {
                        address.width(Length::Fill)
                    });
                }
                if let Some((words, message)) = h.unsubscribe {
                    who = who.push(row![Space::new().width(4.0), pill(h.look, words, message)]);
                }
                // "Désabonné le…" on the second line: the sender's keeps
                // its name, its address and "Se désabonner".
                let to_line: Element<'a, Message> = match h.left {
                    Some((words, more)) => row![
                        text(h.to).size(12.5).color(t.dim),
                        crate::ui::fold::left_chip(h.look, words, more),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center)
                    .into(),
                    None => text(h.to)
                        .size(12.5)
                        .color(t.dim)
                        .width(Length::Fill)
                        .into(),
                };
                let mut end = row![text(h.date).size(12.0).color(t.faint)]
                    .spacing(4)
                    .align_y(Alignment::Center);
                if let Some((words, message)) = h.print {
                    end = end.push(crate::ui::tool(
                        h.look,
                        crate::ui::Icon::Print,
                        24.0,
                        crate::ui::hint(words),
                        message,
                    ));
                }
                let head = row![face, column![who, to_line].width(Length::Fill), end]
                    .spacing(10)
                    .align_y(Alignment::Center)
                    .padding(Padding::from([10.0, 0.0]));
                if h.marked {
                    // A layer over the head: it takes the head's height.
                    let acc = h.look.accent.acc;
                    let bar =
                        container(Space::new().width(4.0).height(Length::Fill)).style(move |_| {
                            container::Style {
                                background: Some(acc.into()),
                                border: iced::border::rounded(2.0),
                                ..container::Style::default()
                            }
                        });
                    stack![row![Space::new().width(10.0), head], bar].into()
                } else {
                    head.into()
                }
            }
        };
        match h.on_press {
            Some(message) => button(content)
                .padding(0)
                .on_press(message)
                .style(|_, _| button::Style::default())
                .into(),
            None => container(content).into(),
        }
    }
}

/// The rule between two messages (`.msg { border-top }`).
pub fn divider<'a, Message: 'a>(look: Look) -> Element<'a, Message> {
    crate::ui::banner::rule(look.t.div)
}

/// Room for nothing, at the head's indent: the body's left edge (`44px`).
pub const INDENT: f32 = 44.0;

/// A spacer of the indent's width.
pub fn indent<'a, Message: 'a>() -> Element<'a, Message> {
    Space::new().width(INDENT).into()
}

/// "Se désabonner" beside the sender (`.us15r`): a pill in the account's
/// colours, filled on hover.
fn pill<'a, Message: Clone + 'a>(
    look: Look,
    words: String,
    message: Message,
) -> Element<'a, Message> {
    let accent = look.accent;
    let on_acc = look.t.on_acc;
    let face = move |ink| {
        row![
            icon(Icon::Unsubscribe, 14.0, ink),
            text(words.clone())
                .size(12.0)
                .font(fonts::MANROPE_EXTRABOLD)
                .color(ink),
        ]
        .spacing(5)
        .align_y(Alignment::Center)
    };
    let hovered = face(on_acc);
    let plain = face(accent.text);
    let body = |content| {
        button(content)
            .padding(Padding {
                top: 1.0,
                right: 10.0,
                bottom: 1.0,
                left: 7.0,
            })
            .on_press(message.clone())
            .style(move |_, status| {
                let lit = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: Some(if lit { accent.acc } else { accent.bg }.into()),
                    border: Border::default()
                        .rounded(999.0)
                        .width(if lit { 0.0 } else { 1.5 })
                        .color(accent.line),
                    ..button::Style::default()
                }
            })
    };
    iced::widget::hover(body(plain), body(hovered))
}
