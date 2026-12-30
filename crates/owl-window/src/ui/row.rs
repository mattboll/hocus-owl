//! `Row`: a conversation in a list (the mockup's `.row`): the avatar; who,
//! the message count, "suspect", the red dot, the time; the subject and
//! the snippet; then, when one applies, its chips and their line. Edge to
//! edge on its hairline, marked as [`super::marks`] marks every line: the
//! unread lit (ExtraBold, the strongest text, its face in colour, the
//! account's rail), the read not (dim, faint, its face grey), the open one
//! the account's band (opening.md, section 6.4.2). In an all-accounts
//! search, its account in its colour; in a search, where
//! a word was found when only an attachment's text holds it. From Sprint
//! 6, its checkbox before the face (on hover, or always once one is
//! checked), a clock before its time while a gesture waits, and its
//! actions over its top right on hover (`.hov`).

use iced::widget::{Space, button, column, container, hover, row, stack};
use iced::{Alignment, Border, Color, Element, Length, Padding};

use crate::fonts;
use crate::theme::Look;
use crate::ui::avatar::avatar;
use crate::ui::chip::{self, chip};
use crate::ui::icon::{Icon, icon};
use crate::ui::marks::{self, Marks};
use crate::ui::text;
use crate::ui::tip::Hint;

/// Its height in a list, two lines: 7 + 19.6 + 1 + 18.9 + 7, rounded.
pub const HEIGHT: f32 = 54.0;
/// With its third line (3 + 19 more, and the gap).
pub const HEIGHT_CHIPS: f32 = 76.0;
/// Its padding left of the checkbox's column, and right (`.row{padding:9px
/// 14px 9px 8px}`); left of the face without a checkbox.
const LEFT: f32 = 8.0;
const RIGHT: f32 = 14.0;

/// What a row's third line holds.
pub struct Chip<Message> {
    pub kind: chip::Kind,
    pub words: String,
    /// Pressed, it does this rather than open the row: a draft's opens it.
    pub on_press: Option<Message>,
}

pub struct Row<Message> {
    look: Look,
    who: String,
    avatar: String,
    automated: bool,
    count: u64,
    time: String,
    subject: String,
    snippet: Option<String>,
    not_copied: Option<String>,
    unread: bool,
    important: bool,
    suspect: Option<String>,
    /// A chip on the first line, before the time: Brouillons' and the
    /// outbox's rows say what they are there.
    tag: Option<Chip<Message>>,
    glyph: Option<Icon>,
    chips: Vec<Chip<Message>>,
    tagline: Option<String>,
    found: Option<String>,
    account: Option<(String, Color)>,
    open: bool,
    cursor: bool,
    on_press: Option<Message>,
    check: Option<Check<Message>>,
    waiting: bool,
    actions: Vec<(Icon, Hint, Message)>,
    /// A button with its words before the actions (`.hov .btn`): "Se
    /// désabonner" on a row of automated mail.
    worded: Option<(String, Icon, Message)>,
}

/// A row's checkbox.
struct Check<Message> {
    checked: bool,
    /// Shown without the pointer over the row: something is checked.
    shown: bool,
    hint: Hint,
    on_toggle: Message,
}

/// A row for `who`, its avatar theirs.
pub fn conversation_row<Message>(
    look: Look,
    who: impl Into<String>,
    time: impl Into<String>,
) -> Row<Message> {
    let who = who.into();
    Row {
        look,
        avatar: who.clone(),
        who,
        automated: false,
        count: 1,
        time: time.into(),
        subject: String::new(),
        snippet: None,
        not_copied: None,
        unread: false,
        important: false,
        suspect: None,
        tag: None,
        glyph: None,
        chips: Vec::new(),
        tagline: None,
        found: None,
        account: None,
        open: false,
        cursor: false,
        on_press: None,
        check: None,
        waiting: false,
        actions: Vec::new(),
        worded: None,
    }
}

impl<Message> Row<Message> {
    /// Whose avatar it shows: Sent's rows show the recipient's.
    pub fn avatar(mut self, name: impl Into<String>) -> Self {
        self.avatar = name.into();
        self
    }

    /// Automated mail: a square, grey avatar.
    pub fn automated(mut self, automated: bool) -> Self {
        self.automated = automated;
        self
    }

    /// The conversation's messages, shown from two.
    pub fn count(mut self, count: u64) -> Self {
        self.count = count;
        self
    }

    pub fn subject(mut self, subject: impl Into<String>) -> Self {
        self.subject = subject.into();
        self
    }

    pub fn snippet(mut self, snippet: Option<String>) -> Self {
        self.snippet = snippet;
        self
    }

    /// Only the headers are here: these words instead of the snippet.
    pub fn not_copied(mut self, words: impl Into<String>) -> Self {
        self.not_copied = Some(words.into());
        self
    }

    pub fn unread(mut self, unread: bool) -> Self {
        self.unread = unread;
        self
    }

    /// The red dot.
    pub fn important(mut self, important: bool) -> Self {
        self.important = important;
        self
    }

    /// The "suspect" chip, in these words.
    pub fn suspect(mut self, words: Option<String>) -> Self {
        self.suspect = words;
        self
    }

    pub fn chip(mut self, kind: chip::Kind, words: impl Into<String>) -> Self {
        self.chips.push(Chip {
            kind,
            words: words.into(),
            on_press: None,
        });
        self
    }

    /// A chip that does `on_press` when pressed: "brouillon en cours".
    pub fn chip_pressed(
        mut self,
        kind: chip::Kind,
        words: impl Into<String>,
        on_press: Message,
    ) -> Self {
        self.chips.push(Chip {
            kind,
            words: words.into(),
            on_press: Some(on_press),
        });
        self
    }

    /// A chip on the first line, before the time.
    pub fn tag(mut self, kind: chip::Kind, words: impl Into<String>) -> Self {
        self.tag = Some(Chip {
            kind,
            words: words.into(),
            on_press: None,
        });
        self
    }

    /// The account's thing rather than a person's: `glyph` on its colour
    /// for an avatar.
    pub fn glyph(mut self, glyph: Icon) -> Self {
        self.glyph = Some(glyph);
        self
    }

    /// A line after the chips: why it is set apart.
    pub fn tagline(mut self, words: Option<String>) -> Self {
        self.tagline = words;
        self
    }

    /// Where a search's word was found, after a clip: "trouvé dans le
    /// texte de devis.pdf".
    pub fn found(mut self, words: Option<String>) -> Self {
        self.found = words;
        self
    }

    /// Its account, named in its colour (`.acctg`): an all-accounts
    /// search's.
    pub fn account(mut self, name: impl Into<String>, colour: Color) -> Self {
        self.account = Some((name.into(), colour));
        self
    }

    /// In the reader.
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// Where the keys are, not in the reader.
    pub fn cursor(mut self, cursor: bool) -> Self {
        self.cursor = cursor;
        self
    }

    pub fn on_press(mut self, message: Message) -> Self {
        self.on_press = Some(message);
        self
    }

    /// Its checkbox, `checked` or not; `shown` when something in the list
    /// is checked, else on hover only.
    /// Its box, `hint` said over it ("Cocher `x`").
    pub fn check(mut self, checked: bool, shown: bool, hint: Hint, on_toggle: Message) -> Self {
        self.check = Some(Check {
            checked,
            shown,
            hint,
            on_toggle,
        });
        self
    }

    /// A gesture waits to be sent: a clock before its time.
    pub fn waiting(mut self, waiting: bool) -> Self {
        self.waiting = waiting;
        self
    }

    /// An action over its top right, on hover: an icon, its words and key
    /// in a tip, and what it does.
    pub fn action(mut self, glyph: Icon, hint: Hint, message: Message) -> Self {
        self.actions.push((glyph, hint, message));
        self
    }

    /// A button with its words before the actions, on hover.
    pub fn worded_action(
        mut self,
        words: impl Into<String>,
        glyph: Icon,
        message: Message,
    ) -> Self {
        self.worded = Some((words.into(), glyph, message));
        self
    }

    /// Its height in a list.
    pub fn height(&self) -> f32 {
        if !self.third_line() {
            HEIGHT
        } else {
            HEIGHT_CHIPS
        }
    }
}

impl<Message> Row<Message> {
    fn third_line(&self) -> bool {
        !self.chips.is_empty() || self.tagline.is_some() || self.found.is_some()
    }
}

/// An account's name after a square of its colour (`.acctg`).
fn account_tag<'a, Message: 'a>(name: String, colour: Color) -> Element<'a, Message> {
    row![
        container(Space::new().width(8).height(8)).style(move |_| container::Style {
            background: Some(colour.into()),
            border: Border::default().rounded(2.0),
            ..container::Style::default()
        }),
        text(name)
            .size(11.0)
            .font(fonts::MANROPE_BOLD)
            .color(colour),
    ]
    .spacing(4)
    .align_y(Alignment::Center)
    .into()
}

/// The red dot of an important mail, with its halo (`.impdot`).
pub fn important_dot<'a, Message: 'a>(look: Look) -> Element<'a, Message> {
    let red = look.t.important;
    let halo = Color { a: 0.16, ..red };
    container(
        container(Space::new().width(8).height(8)).style(move |_| container::Style {
            background: Some(red.into()),
            border: Border::default().rounded(4.0),
            ..container::Style::default()
        }),
    )
    .padding(3)
    .style(move |_| container::Style {
        background: Some(halo.into()),
        border: Border::default().rounded(7.0),
        ..container::Style::default()
    })
    .into()
}

/// The digits' width at 11.5 px, and the gap before them: what a name
/// leaves to its count.
fn count_room(count: u64) -> f32 {
    count.to_string().len() as f32 * 7.0 + 6.0
}

impl<'a, Message: Clone + 'a> From<Row<Message>> for Element<'a, Message> {
    fn from(r: Row<Message>) -> Self {
        let look = r.look;
        let t = look.t;
        let height = r.height();
        let third = r.third_line();
        // Lit, unlit, or open: back to full strength, read, its sender Bold.
        // The mockup's Medium (500) is Regular here: the window bundles no
        // Medium.
        let subject_font = if r.unread {
            fonts::MANROPE_EXTRABOLD
        } else {
            fonts::MANROPE
        };
        let (who_font, who_ink, time_font, time_ink, subject_ink, snippet_ink) = if r.open {
            let time_font = if r.unread {
                fonts::MANROPE_BOLD
            } else {
                fonts::MANROPE
            };
            (
                fonts::MANROPE_BOLD,
                t.text,
                time_font,
                t.text2,
                t.text,
                t.text2,
            )
        } else if r.unread {
            (
                fonts::MANROPE_EXTRABOLD,
                t.text,
                fonts::MANROPE_BOLD,
                t.text,
                t.text,
                t.text2,
            )
        } else {
            (
                fonts::MANROPE,
                t.dim,
                fonts::MANROPE,
                t.faint,
                t.dim,
                t.faint,
            )
        };

        let mut face = avatar(look, &r.avatar).unlit(!r.unread && !r.open);
        if r.automated {
            face = face.automated();
        }
        if let Some(glyph) = r.glyph {
            face = face.glyph(glyph);
        }
        // The checkbox's column (18 px, 9 before the face, as `.row`'s
        // grid): the box shows there, or on hover over the row.
        let has_check = r.check.is_some();
        let checked = r.check.as_ref().is_some_and(|c| c.checked);
        let (face, floating): (Element<'a, Message>, Option<Element<'a, Message>>) = match r.check {
            None => (face.into(), None),
            Some(check) => {
                let always = check.shown || check.checked;
                let toggle =
                    super::checkbox::checkbox(look, check.checked, check.hint, check.on_toggle);
                let (inside, floating) = if always {
                    (toggle, None)
                } else {
                    (super::checkbox::room(), Some(toggle))
                };
                let slot = container(inside).width(18).align_x(Alignment::Center);
                (
                    row![slot, face]
                        .spacing(9)
                        .align_y(Alignment::Center)
                        .into(),
                    floating,
                )
            }
        };

        let shows_count = r.count > 1;
        let mut who = text(r.who.clone()).size(13.5).font(who_font).color(who_ink);
        if shows_count {
            who = who.reserve(count_room(r.count));
        }
        let mut l1 = row![who].spacing(6).align_y(Alignment::Center);
        if shows_count {
            l1 = l1.push(text(r.count.to_string()).size(11.5).color(t.faint));
        }
        l1 = l1.push(Space::new().width(Length::Fill));
        if let Some((name, colour)) = r.account {
            l1 = l1.push(account_tag(name, colour));
        }
        if let Some(words) = r.suspect {
            l1 = l1.push(chip(look, chip::Kind::Suspect, words));
        }
        if r.important {
            l1 = l1.push(important_dot(look));
        }
        if let Some(tag) = r.tag {
            l1 = l1.push(chip(look, tag.kind, tag.words));
        }
        if r.waiting {
            l1 = l1.push(
                row![
                    icon(Icon::Clock, 11.0, time_ink),
                    text(r.time).size(12.0).font(time_font).color(time_ink)
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            );
        } else {
            l1 = l1.push(text(r.time).size(12.0).font(time_font).color(time_ink));
        }
        let l1 = container(l1).width(Length::Fill);

        let after = match (&r.not_copied, &r.snippet) {
            (Some(words), _) => Some((format!(" · {words}"), t.faint)),
            (None, Some(snippet)) if !snippet.is_empty() => {
                Some((format!(" — {snippet}"), snippet_ink))
            }
            _ => None,
        };
        let mut l2 = row![
            text(r.subject)
                .size(13.0)
                .font(subject_font)
                .color(subject_ink)
        ];
        if let Some((words, ink)) = after {
            l2 = l2.push(text(words).size(13.0).color(ink).width(Length::Fill));
        }

        let mut lines = column![l1, l2].spacing(1).width(Length::Fill);
        if third {
            let mut l3 = row![].spacing(5).align_y(Alignment::Center);
            for c in r.chips {
                l3 = l3.push(match c.on_press {
                    Some(on_press) => chip::pressable(look, c.kind, c.words, on_press),
                    None => chip(look, c.kind, c.words),
                });
            }
            if let Some(line) = r.tagline {
                l3 = l3.push(text(line).size(11.5).color(t.faint).width(Length::Fill));
            }
            if let Some(found) = r.found {
                l3 = l3.push(
                    row![
                        icon(Icon::Clip, 12.0, t.faint),
                        text(found).size(11.5).color(t.faint).width(Length::Fill),
                    ]
                    .spacing(4)
                    .align_y(Alignment::Center),
                );
            }
            lines = lines.push(container(l3).padding(Padding::default().top(3.0)));
        }

        let content = row![face, lines]
            .spacing(9)
            .align_y(Alignment::Center)
            .height(Length::Fill);
        let state = Marks {
            unread: r.unread,
            open: r.open,
            checked,
            rule: true,
        };
        let cursor = r.cursor;
        let actions = r.actions;
        let worded = r.worded;
        let mut body = button(content)
            .padding(Padding {
                top: 7.0,
                right: RIGHT,
                bottom: 7.0,
                left: if has_check { LEFT } else { RIGHT },
            })
            .width(Length::Fill)
            .height(height)
            .style(move |_, status| button::Style {
                background: marks::ground(look, cursor, status),
                ..button::Style::default()
            });
        if let Some(message) = r.on_press {
            body = body.on_press(message);
        }
        // Over the row on hover: its box, when it does not show, and its
        // actions at its top right.
        let any_over = floating.is_some() || !actions.is_empty() || worded.is_some();
        let mut over = stack![].width(Length::Fill).height(Length::Fill);
        if let Some(toggle) = floating {
            over = over.push(
                container(toggle)
                    .padding(Padding::default().left(LEFT))
                    .height(Length::Fill)
                    .align_y(Alignment::Center),
            );
        }
        if !actions.is_empty() || worded.is_some() {
            over = over.push(
                container(hover_actions(look, worded, actions))
                    .width(Length::Fill)
                    .padding(Padding::default().top(6.0).right(6.0))
                    .align_x(Alignment::End),
            );
        }
        let body: Element<'a, Message> = if !any_over {
            body.into()
        } else {
            hover(body, over)
        };
        container(marks::marked(look, state, body))
            .height(height)
            .into()
    }
}

/// A row's actions on hover (`.hov`): 28 px tools on the menu's ground.
fn hover_actions<'a, Message: Clone + 'a>(
    look: Look,
    worded: Option<(String, Icon, Message)>,
    actions: Vec<(Icon, Hint, Message)>,
) -> Element<'a, Message> {
    let t = look.t;
    let worded = worded.map(|(words, glyph, message)| -> Element<'a, Message> {
        crate::ui::button(look, words)
            .small()
            .icon(glyph)
            .on_press(message)
            .into()
    });
    let tools =
        worded
            .into_iter()
            .chain(actions.into_iter().map(|(glyph, hint, message)| {
                crate::ui::button::tool(look, glyph, 28.0, hint, message)
            }));
    container(row(tools).spacing(2).align_y(Alignment::Center))
        .padding(2)
        .style(move |_| container::Style {
            background: Some(t.menu.into()),
            border: Border::default().rounded(9.0).width(1.0).color(t.rim),
            shadow: iced::Shadow {
                color: t.shadow,
                offset: iced::Vector::new(0.0, 4.0),
                blur_radius: 14.0,
            },
            ..container::Style::default()
        })
        .into()
}
