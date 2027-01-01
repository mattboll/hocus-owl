//! `Invitation`: a calendar event's card above its mail (the mockup's
//! `.inv15`, S61): a day's tile, its kind, its title, then when, where and
//! who, the user's answer, a stale card's banner, and its one action. The
//! kind colours it: the account's for an invitation, waiting's for an
//! update, back's for a reply, grey for a cancellation or a stale card.

use iced::widget::text::Span;
use iced::widget::{Space, button, column, container, rich_text, row, span};
use iced::{Alignment, Border, Color, Element, Length, Padding, Shadow, Vector};

use crate::a11y::{Node, Role, join};
use crate::fonts;
use crate::theme::{Look, mix_oklab};
use crate::ui::avatar::avatar;
use crate::ui::icon::{Icon, icon};
use crate::ui::text::text;
use crate::ui::tip::hint;

/// What the card is, for its colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Invitation,
    Update,
    Reply,
    /// Cancelled: its title struck, the card grey.
    Cancelled,
    /// Replaced or cancelled since: grey, its banner says so.
    Stale,
}

/// An attendee's answer, for its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Yes,
    No,
    Maybe,
    None,
}

/// "toi et 6 autres": its words, whether the list is open, its press.
type Guests<Message> = Option<(String, bool, Message)>;

pub struct Invitation<'a, Message> {
    look: Look,
    kind: Kind,
    badge: String,
    /// The tile: `DÉC`, `3`, `jeudi`.
    tile: (String, String, String),
    title: String,
    when: String,
    /// The time before an update: shown struck, and said in words.
    was: Option<(String, String)>,
    rule: Option<String>,
    place: Option<(String, Option<(String, Message)>)>,
    who: Option<(String, Guests<Message>)>,
    guests: Vec<(String, String, String, Tone)>,
    answer: Option<String>,
    stale: Option<(String, String, Message)>,
    action: Option<(String, Message)>,
    note: Option<String>,
    save: Option<(String, Message)>,
    _life: std::marker::PhantomData<&'a ()>,
}

pub fn invitation<'a, Message>(
    look: Look,
    kind: Kind,
    badge: impl Into<String>,
    tile: (String, String, String),
    title: impl Into<String>,
    when: impl Into<String>,
) -> Invitation<'a, Message> {
    Invitation {
        look,
        kind,
        badge: badge.into(),
        tile,
        title: title.into(),
        when: when.into(),
        was: None,
        rule: None,
        place: None,
        who: None,
        guests: Vec::new(),
        answer: None,
        stale: None,
        action: None,
        note: None,
        save: None,
        _life: std::marker::PhantomData,
    }
}

impl<'a, Message> Invitation<'a, Message> {
    /// The time it had before an update: struck through on screen,
    /// `said` to screen readers ("avant : 9:30 – 10:15").
    pub fn was(mut self, was: impl Into<String>, said: impl Into<String>) -> Self {
        self.was = Some((was.into(), said.into()));
        self
    }
    pub fn rule(mut self, rule: impl Into<String>) -> Self {
        self.rule = Some(rule.into());
        self
    }
    /// Where, and a link in it (a video call), its target in full.
    pub fn place(mut self, place: impl Into<String>, link: Option<(String, Message)>) -> Self {
        self.place = Some((place.into(), link));
        self
    }
    /// The organiser's line, and "toi et 6 autres" opening the list.
    pub fn who(mut self, line: impl Into<String>, list: Option<(String, bool, Message)>) -> Self {
        self.who = Some((line.into(), list));
        self
    }
    /// Shown when the list is open: name, initials' source, answer.
    pub fn guest(mut self, name: String, face: String, answer: String, tone: Tone) -> Self {
        self.guests.push((name, face, answer, tone));
        self
    }
    pub fn answer(mut self, words: impl Into<String>) -> Self {
        self.answer = Some(words.into());
        self
    }
    pub fn stale(mut self, words: impl Into<String>, link: impl Into<String>, on: Message) -> Self {
        self.stale = Some((words.into(), link.into(), on));
        self
    }
    pub fn action(mut self, words: impl Into<String>, on: Message) -> Self {
        self.action = Some((words.into(), on));
        self
    }
    /// Why there is no action.
    pub fn note(mut self, words: impl Into<String>) -> Self {
        self.note = Some(words.into());
        self
    }
    pub fn save(mut self, words: impl Into<String>, on: Message) -> Self {
        self.save = Some((words.into(), on));
        self
    }
}

impl<'a, Message: Clone + 'a> Invitation<'a, Message> {
    /// The card for screen readers: a group named by its kind and title,
    /// its facts as labels, its links and buttons pressed through `click`
    /// (the day's tile repeats the time: left out, as the mockup hides it).
    pub fn described(self, key: &str, mut click: impl FnMut(Node, Message) -> Node) -> Node {
        let mut card = Node::new(key, Role::Group, join(&[&self.badge, &self.title]));
        let was = self.was.as_ref().map(|(_, said)| said.as_str());
        card = card.child(Node::new(
            format!("{key}:when"),
            Role::Label,
            join(&[&self.when, was.unwrap_or_default()]),
        ));
        if let Some(rule) = self.rule {
            card = card.child(Node::new(format!("{key}:rule"), Role::Label, rule));
        }
        if let Some((place, link)) = self.place {
            card = card.child(Node::new(format!("{key}:place"), Role::Label, place));
            if let Some((shown, on)) = link {
                let node = Node::new(format!("{key}:place:link"), Role::Link, shown);
                card = card.child(click(node, on));
            }
        }
        if let Some((line, list)) = self.who {
            card = card.child(Node::new(format!("{key}:who"), Role::Label, line));
            if let Some((label, open, on)) = list {
                let node = Node::new(format!("{key}:guests"), Role::Button, label).expanded(open);
                card = card.child(click(node, on));
            }
        }
        for (i, (name, _, answer, _)) in self.guests.iter().enumerate() {
            card = card.child(Node::new(
                format!("{key}:guest:{i}"),
                Role::Label,
                join(&[name, answer]),
            ));
        }
        if let Some(answer) = self.answer {
            card = card.child(Node::new(format!("{key}:answer"), Role::Label, answer));
        }
        if let Some((words, label, on)) = self.stale {
            card = card.child(Node::new(format!("{key}:stale"), Role::Label, words));
            let node = Node::new(format!("{key}:stale:open"), Role::Button, label);
            card = card.child(click(node, on));
        }
        if let Some((words, on)) = self.action {
            let node = Node::new(format!("{key}:action"), Role::Button, words);
            card = card.child(click(node, on));
        } else if let Some(note) = self.note {
            card = card.child(Node::new(format!("{key}:note"), Role::Label, note));
        }
        if let Some((words, on)) = self.save {
            let node = Node::new(format!("{key}:save"), Role::Button, words);
            card = card.child(click(node, on));
        }
        card
    }
}

/// The kind's colour, its text's and its wash.
fn inks(look: Look, kind: Kind) -> (Color, Color, Color) {
    let t = look.t;
    match kind {
        Kind::Invitation => (look.accent.acc, look.accent.text, look.accent.bg),
        Kind::Update => (t.wait, t.wait_t, t.wait_bg),
        Kind::Reply => (t.back, t.back_t, t.back_bg),
        Kind::Cancelled | Kind::Stale => (t.faint, t.dim, t.sel),
    }
}

fn link_button<'a, Message: Clone + 'a>(
    words: String,
    color: Color,
    on: Message,
) -> Element<'a, Message> {
    button(
        text(words)
            .size(13.5)
            .font(fonts::MANROPE_BOLD)
            .color(color),
    )
    .padding(0)
    .style(|_, _| button::Style::default())
    .on_press(on)
    .into()
}

impl<'a, Message: Clone + 'a> From<Invitation<'a, Message>> for Element<'a, Message> {
    fn from(c: Invitation<'a, Message>) -> Self {
        let look = c.look;
        let t = look.t;
        let (ik, ik_t, ik_bg) = inks(look, c.kind);
        let grey = matches!(c.kind, Kind::Cancelled | Kind::Stale);
        let body_ink = if grey { t.dim } else { t.text };
        let (month, day, weekday) = c.tile;
        let tile = container(
            column![
                container(
                    text(month)
                        .size(11.0)
                        .font(fonts::MANROPE_EXTRABOLD)
                        // On grey, the window's ink reads in both themes.
                        .color(if grey { t.win } else { t.on_acc })
                )
                .center_x(Length::Fill)
                .padding(Padding::from([3.0, 0.0]))
                .style(move |_| container::Style {
                    background: Some(ik.into()),
                    ..container::Style::default()
                }),
                container(text(day).size(28.0).font(fonts::UNBOUNDED).color(t.text))
                    .center_x(Length::Fill)
                    .padding(Padding::default().top(4.0)),
                container(
                    text(weekday)
                        .size(10.5)
                        .font(fonts::MANROPE_BOLD)
                        .color(t.dim)
                )
                .center_x(Length::Fill)
                .padding(Padding::default().bottom(7.0)),
            ]
            .width(70.0),
        )
        .clip(true)
        .style(move |_| container::Style {
            background: Some(t.paper.into()),
            border: Border::default().rounded(12.0).color(ik).width(1.5),
            shadow: Shadow {
                color: t.shadow,
                offset: Vector::new(0.0, 6.0),
                blur_radius: 16.0,
            },
            ..container::Style::default()
        });

        let badge_bg = if c.kind == Kind::Cancelled {
            t.dim
        } else {
            ik_bg
        };
        let badge_ink = if c.kind == Kind::Cancelled {
            t.win
        } else {
            ik_t
        };
        let badge = container(
            text(c.badge)
                .size(11.5)
                .font(fonts::MANROPE_EXTRABOLD)
                .color(badge_ink),
        )
        .padding(Padding::from([1.0, 9.0]))
        .style(move |_| container::Style {
            background: Some(badge_bg.into()),
            border: Border::default().rounded(10.0),
            ..container::Style::default()
        });
        let title: Vec<Span<'a, (), iced::Font>> = vec![
            span(c.title)
                .size(18.0)
                .font(fonts::MANROPE_EXTRABOLD)
                .color(body_ink)
                .strikethrough(c.kind == Kind::Cancelled),
        ];
        let title: Element<'a, Message> = rich_text(title).into();
        let fact = |glyph: Icon, content: Element<'a, Message>| -> Element<'a, Message> {
            row![
                container(icon(glyph, 15.0, ik_t)).padding(Padding::default().top(2.0)),
                content
            ]
            .spacing(8)
            .align_y(Alignment::Start)
            .into()
        };
        let mut when: Vec<Span<'a, (), iced::Font>> = vec![
            span(c.when)
                .size(13.5)
                .font(fonts::MANROPE_BOLD)
                .color(if grey { t.dim } else { t.text }),
        ];
        if let Some((was, _)) = c.was {
            when.push(span("  ").size(13.5));
            when.push(span(was).size(13.5).color(t.faint).strikethrough(true));
        }
        let mut main = column![badge, title, fact(Icon::Clock, rich_text(when).into())].spacing(5);
        if let Some(rule) = c.rule {
            main = main.push(row![
                Space::new().width(23.0),
                text(rule).size(13.0).color(t.dim)
            ]);
        }
        if let Some((place, link)) = c.place {
            let mut line = row![
                text(place)
                    .size(13.5)
                    .color(if grey { t.dim } else { t.text })
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            if let Some((words, on)) = link {
                line = line.push(text("·").size(13.5).color(t.faint));
                line = line.push(link_button(words, look.accent.text, on));
            }
            main = main.push(fact(Icon::Pin, line.into()));
        }
        if let Some((line, list)) = c.who {
            let mut words = row![
                text(line)
                    .size(13.5)
                    .color(if grey { t.dim } else { t.text })
            ]
            .spacing(6)
            .align_y(Alignment::Center);
            if let Some((label, _open, on)) = list {
                words = words.push(text("·").size(13.5).color(t.faint));
                words = words.push(link_button(label, look.accent.text, on));
            }
            main = main.push(fact(Icon::People, words.into()));
        }
        if !c.guests.is_empty() {
            let mut grid = column![].spacing(4);
            for pair in c.guests.chunks(2) {
                let mut line = row![].spacing(14).width(Length::Fill);
                for (name, face, answer, tone) in pair {
                    let ink = match tone {
                        Tone::Yes => t.back_t,
                        Tone::No => t.stuck_t,
                        Tone::Maybe => t.wait_t,
                        Tone::None => t.faint,
                    };
                    line = line.push(
                        row![
                            avatar(look, face).size(22.0),
                            text(name.clone())
                                .size(13.0)
                                .font(fonts::MANROPE_BOLD)
                                .color(t.text)
                                .width(Length::Fill),
                            text(answer.clone())
                                .size(11.5)
                                .font(fonts::MANROPE_BOLD)
                                .color(ink),
                        ]
                        .spacing(7)
                        .align_y(Alignment::Center)
                        .width(Length::Fill),
                    );
                }
                // Two columns sharing the card's width (the mockup's grid),
                // a last guest alone keeping its column's.
                if pair.len() == 1 {
                    line = line.push(Space::new().width(Length::Fill));
                }
                grid = grid.push(line);
            }
            main = main.push(row![Space::new().width(23.0), grid.width(Length::Fill)]);
        }
        if let Some(answer) = c.answer {
            main = main.push(
                container(
                    row![
                        icon(Icon::Check, 14.0, t.back_t),
                        text(answer)
                            .size(12.0)
                            .font(fonts::MANROPE_EXTRABOLD)
                            .color(t.back_t)
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center),
                )
                .padding(Padding::from([2.0, 9.0]))
                .style(move |_| container::Style {
                    background: Some(t.back_bg.into()),
                    border: Border::default().rounded(10.0),
                    ..container::Style::default()
                }),
            );
        }
        if let Some((words, label, on)) = c.stale {
            main = main.push(
                container(
                    row![
                        icon(Icon::Info, 14.0, t.stuck_t),
                        text(words)
                            .size(13.0)
                            .font(fonts::MANROPE_BOLD)
                            .color(t.stuck_t)
                            .width(Length::Fill),
                        button(
                            text(label)
                                .size(13.0)
                                .font(fonts::MANROPE_EXTRABOLD)
                                .color(t.stuck_t)
                        )
                        .padding(0)
                        .style(|_, _| button::Style::default())
                        .on_press(on),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding(Padding::from([8.0, 10.0]))
                .style(move |_| container::Style {
                    background: Some(t.stuck_bg.into()),
                    border: Border::default().rounded(9.0),
                    ..container::Style::default()
                }),
            );
        }
        if let Some((words, on)) = c.action {
            main = main.push(
                container(
                    crate::ui::button::button(look, words)
                        .primary()
                        .icon(Icon::External)
                        .on_press(on),
                )
                .padding(Padding::default().top(8.0)),
            );
        } else if let Some(note) = c.note {
            main = main.push(
                container(text(note).size(12.5).color(t.stuck_t))
                    .padding(Padding::default().top(6.0)),
            );
        }
        let mut corner = column![];
        if let Some((words, on)) = c.save {
            corner = corner.push(crate::ui::button::tool(
                look,
                Icon::Download,
                28.0,
                hint(words),
                on,
            ));
        }
        // The mockup's `color-mix(in oklch, var(--ik) 7%, var(--paper))`.
        let wash = mix_oklab(ik, t.paper, 0.07);
        let rim = Color { a: 0.5, ..ik };
        container(
            row![tile, main.width(Length::Fill), corner]
                .spacing(16)
                .align_y(Alignment::Start),
        )
        .padding(Padding {
            top: 14.0,
            right: 10.0,
            bottom: 14.0,
            left: 14.0,
        })
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(wash.into()),
            border: Border::default().rounded(14.0).color(rim).width(1.5),
            ..container::Style::default()
        })
        .into()
    }
}
