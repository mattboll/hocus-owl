//! `Composer`: the frame a mail is written in (writing.md, section 2; the
//! mockup's `.comp`): under a conversation, a card in the account's line;
//! alone (a new message), the reader's whole pane, headed "Nouveau
//! message · <compte>". Its lines (De, À, Cc, Cci, Objet: a label and what
//! it holds), the text and what follows it (the folded quote, the
//! attachments), and its foot: where the draft is, then its buttons.

use iced::widget::{Space, button, column, container, row, scrollable, stack, text};
use iced::{Alignment, Border, Element, Length, Padding, Shadow, Vector};

use crate::fonts;
use crate::theme::Look;
use crate::ui::banner::rule;
use crate::ui::icon::{Icon, icon};

/// The label's column (`.c-f`'s grid).
const LABEL: f32 = 56.0;

pub struct Composer<'a, Message> {
    look: Look,
    full: bool,
    prepared: Option<(String, String)>,
    head: Option<String>,
    lines: Vec<Element<'a, Message>>,
    body: Vec<Element<'a, Message>>,
    foot: Option<Element<'a, Message>>,
}

pub fn composer<'a, Message>(look: Look) -> Composer<'a, Message> {
    Composer {
        look,
        full: false,
        prepared: None,
        head: None,
        lines: Vec::new(),
        body: Vec::new(),
        foot: None,
    }
}

impl<'a, Message: 'a> Composer<'a, Message> {
    /// Alone in the pane, without its card (`.reader.full .comp`).
    pub fn full(mut self, full: bool) -> Self {
        self.full = full;
        self
    }

    /// Its first line, an agent's draft's (the mockup's `.c-asst`): the
    /// pen, "Préparé par secretaire (MCP)" in bold, then "à 8:40".
    pub fn prepared(mut self, bold: impl Into<String>, rest: impl Into<String>) -> Self {
        self.prepared = Some((bold.into(), rest.into()));
        self
    }

    /// Its heading: "Nouveau message · Travail".
    pub fn head(mut self, words: impl Into<String>) -> Self {
        self.head = Some(words.into());
        self
    }

    /// A line: its label, what it holds.
    pub fn line(
        mut self,
        label: impl Into<String>,
        content: impl Into<Element<'a, Message>>,
    ) -> Self {
        let t = self.look.t;
        let line = row![
            text(label.into())
                .size(12.5)
                .font(fonts::MANROPE_SEMIBOLD)
                .color(t.faint)
                .width(LABEL),
            container(content.into()).width(Length::Fill),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        self.lines.push(
            column![
                container(line)
                    .width(Length::Fill)
                    .padding(Padding::from([6.0, 14.0])),
                rule(t.div),
            ]
            .into(),
        );
        self
    }

    /// Under the lines: the text, then what follows it.
    pub fn push(mut self, element: impl Into<Element<'a, Message>>) -> Self {
        self.body.push(element.into());
        self
    }

    pub fn foot(mut self, foot: impl Into<Element<'a, Message>>) -> Self {
        self.foot = Some(foot.into());
        self
    }
}

impl<'a, Message: 'a> From<Composer<'a, Message>> for Element<'a, Message> {
    fn from(c: Composer<'a, Message>) -> Self {
        let t = c.look.t;
        let mut inside = column![];
        if let Some((bold, rest)) = c.prepared {
            let (ground, ink) = (t.you_bg, t.you_t);
            let said = iced::widget::rich_text::<(), _, _, _>([
                iced::widget::span(bold)
                    .font(fonts::MANROPE_BOLD)
                    .color(ink),
                iced::widget::span(format!(", {rest}"))
                    .font(fonts::MANROPE)
                    .color(t.text2),
            ])
            .size(13.0)
            .line_height(1.45);
            inside = inside.push(
                container(
                    row![icon(Icon::Pen, 16.0, ink), said]
                        .spacing(10)
                        .align_y(Alignment::Start),
                )
                .width(Length::Fill)
                .padding(Padding::from([10.0, 14.0]))
                .style(move |_| container::Style {
                    background: Some(ground.into()),
                    ..container::Style::default()
                }),
            );
        }
        if let Some(head) = c.head {
            // The mockup's `.c-new`, on its quiet band.
            let soft = t.soft;
            inside = inside.push(
                container(
                    text(head)
                        .size(17.0)
                        .line_height(1.2)
                        .font(fonts::MANROPE_EXTRABOLD)
                        .color(t.dim),
                )
                .width(Length::Fill)
                .padding(Padding {
                    top: 2.0,
                    right: 2.0,
                    bottom: 8.0,
                    left: 2.0,
                })
                .style(move |_| container::Style {
                    background: Some(soft.into()),
                    ..container::Style::default()
                }),
            );
        }
        for line in c.lines {
            inside = inside.push(line);
        }
        inside = inside.push(column(c.body).padding(Padding::from([4.0, 0.0])));
        if c.full {
            // Alone, the foot stays at the pane's bottom, a long text
            // scrolling above it.
            inside = column![scrollable(inside).height(Length::Fill)];
        }
        if let Some(foot) = c.foot {
            inside = inside.push(rule(t.div));
            inside = inside.push(
                container(foot)
                    .width(Length::Fill)
                    .padding(Padding::from([10.0, 14.0])),
            );
        }
        let (win, paper, line, shadow) = (t.win, t.paper, c.look.accent.line, t.shadow);
        if c.full {
            return container(inside)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(paper.into()),
                    ..container::Style::default()
                })
                .into();
        }
        container(inside)
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(win.into()),
                border: Border::default().rounded(14.0).color(line).width(1.0),
                shadow: Shadow {
                    color: shadow,
                    offset: Vector::new(0.0, 10.0),
                    blur_radius: 30.0,
                },
                ..container::Style::default()
            })
            .into()
    }
}

/// Where the draft is, as the foot's start says it (`.c-saved`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    /// Saved: the green dot.
    Saved,
    /// Being saved: the waiting dot.
    Saving,
    /// Not saved: the warning's colour.
    Refused,
    /// Kept here, not on the server (`.c-saved.loc`): the faint dot.
    Here,
}

/// The foot (`.c-foot`): where the draft is, then the buttons, the last
/// the main one.
pub fn foot<'a, Message: 'a>(
    look: Look,
    kept: Kept,
    words: impl Into<String>,
    buttons: Vec<Element<'a, Message>>,
) -> Element<'a, Message> {
    let t = look.t;
    let (dot, ink) = match kept {
        Kept::Saved => (t.back, t.faint),
        Kept::Saving => (t.wait, t.faint),
        Kept::Refused => (t.stuck, t.stuck_t),
        Kept::Here => (t.faint, t.faint),
    };
    let said = row![
        container(Space::new().width(6).height(6)).style(move |_| container::Style {
            background: Some(dot.into()),
            border: Border::default().rounded(3.0),
            ..container::Style::default()
        }),
        text(words.into())
            .size(12.0)
            .font(fonts::MANROPE)
            .color(ink),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let mut foot = row![container(said).width(Length::Fill)]
        .spacing(8)
        .align_y(Alignment::Center);
    for b in buttons {
        foot = foot.push(b);
    }
    foot.into()
}

/// A line under the foot's buttons in the warning's colour: why the
/// message did not go, a file not attached.
pub fn said<'a, Message: 'a>(look: Look, words: impl Into<String>) -> Element<'a, Message> {
    container(
        text(words.into())
            .size(12.5)
            .line_height(1.4)
            .font(fonts::MANROPE_SEMIBOLD)
            .color(look.t.stuck_t),
    )
    .padding(Padding::from([0.0, 16.0]).bottom(10.0))
    .into()
}

/// The quote folded (`.c-quote`): a chevron and its one line, which
/// unfolds it.
pub fn quote_line<'a, Message: Clone + 'a>(
    look: Look,
    words: impl Into<String>,
    on_press: Message,
) -> Element<'a, Message> {
    let t = look.t;
    let (faint, text2) = (t.faint, t.text2);
    let words = words.into();
    button(
        row![
            icon(Icon::Chevron, 12.0, faint),
            text(words).size(12.5).font(fonts::MANROPE).color(faint),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .padding(0)
    .on_press(on_press)
    .style(move |_, status| button::Style {
        text_color: if matches!(status, button::Status::Hovered) {
            text2
        } else {
            faint
        },
        ..button::Style::default()
    })
    .into()
}

/// The words of the signature's block.
pub struct Signature<'a> {
    pub heading: &'a str,
    pub address: &'a str,
    pub text: &'a str,
    pub leave_out: &'a str,
    pub back: &'a str,
}

/// The signature under the text (`.w10sb`, richer-writing.md section
/// 2.6): "Signature", De's address, ✕ to leave it out of this mail, then
/// the signature as sent, `drawn` by the reader with its images (its
/// plain text until then); left out, only "Remettre la signature".
pub fn signature_block<'a, Message: Clone + 'a>(
    look: Look,
    words: Signature<'_>,
    drawn: Option<Element<'a, Message>>,
    signed: bool,
    toggle: Message,
) -> Element<'a, Message> {
    let t = look.t;
    let accent = look.accent.text;
    if !signed {
        return container(
            button(
                text(words.back.to_owned())
                    .size(12.5)
                    .font(fonts::MANROPE_BOLD)
                    .color(accent),
            )
            .padding(0)
            .on_press(toggle)
            .style(|_, _| button::Style::default()),
        )
        .padding([2, 16])
        .into();
    }
    let (rim, faint, dim) = (t.rim, t.faint, t.dim);
    let head = row![
        text(words.heading.to_owned())
            .size(11.5)
            .font(fonts::MANROPE)
            .color(faint),
        text(words.address.to_owned())
            .size(11.5)
            .font(fonts::MANROPE_BOLD)
            .color(t.text2),
        iced::widget::Space::new().width(Length::Fill),
        iced::widget::tooltip(
            button(icon(Icon::X, 13.0, dim))
                .padding(4)
                .on_press(toggle)
                .style(|_, _| button::Style::default()),
            text(words.leave_out.to_owned()).size(12.0),
            iced::widget::tooltip::Position::Top,
        ),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    let body: Element<'a, Message> = match drawn {
        Some(drawn) => drawn,
        None => text(format!("-- \n{}", words.text))
            .size(14.0)
            .line_height(1.5)
            .font(fonts::LITERATA)
            .color(t.text2)
            .into(),
    };
    container(column![head, body].spacing(6))
        .padding([10, 14])
        .style(move |_| container::Style {
            border: Border {
                color: rim,
                width: 1.0,
                radius: 10.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

/// The quote unfolded (`.c-qt`): its heading line, then its text, read
/// only, under a rule at its left; pressed, it folds again.
pub fn quote<'a, Message: Clone + 'a>(
    look: Look,
    heading: impl Into<String>,
    quoted: impl Into<String>,
    on_press: Message,
) -> Element<'a, Message> {
    let t = look.t;
    let words = |s: String| {
        text(s)
            .size(14.0)
            .line_height(1.5)
            .font(fonts::LITERATA)
            .color(t.dim)
    };
    let rim = t.ctlrim;
    // The text sizes the block; the rule, a layer over it, takes its
    // height (a row would give it none).
    let block = stack![
        container(column![words(heading.into()), words(quoted.into())])
            .width(Length::Fill)
            .padding(Padding::default().left(14.0)),
        container(Space::new().width(2).height(Length::Fill)).style(move |_| {
            container::Style {
                background: Some(rim.into()),
                ..container::Style::default()
            }
        }),
    ];
    button(block)
        .padding(0)
        .on_press(on_press)
        .style(|_, _| button::Style::default())
        .into()
}

/// An attached file (the mockup's `.c-att .rc`): the clip, its name cut in
/// its middle, its size, ✕ to take it off, `remove` said over it
/// ("Retirer devis-v3.pdf").
pub fn file<'a, Message: Clone + 'a>(
    look: Look,
    name: impl Into<String>,
    size: impl Into<String>,
    remove: impl Into<String>,
    on_remove: Option<Message>,
) -> Element<'a, Message> {
    let t = look.t;
    let mut content = row![
        icon(Icon::Clip, 13.0, t.text2),
        container(
            crate::ui::text(name.into())
                .size(12.5)
                .font(fonts::MANROPE_SEMIBOLD)
                .color(t.text)
                .middle()
        )
        .max_width(260),
        text(size.into())
            .size(12.5)
            .font(fonts::MANROPE)
            .color(t.faint),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let (faint, hover, ink) = (t.faint, t.hover, t.text);
    content = content.push(crate::ui::tip(
        look,
        button(container(icon(Icon::X, 10.0, faint)).center(16))
            .padding(0)
            .on_press_maybe(on_remove)
            .style(move |_, status| button::Style {
                background: matches!(status, button::Status::Hovered).then(|| hover.into()),
                text_color: ink,
                border: Border::default().rounded(8.0),
                ..button::Style::default()
            }),
        remove,
    ));
    let (background, rim) = (t.soft, t.rim);
    container(content)
        .padding(Padding {
            top: 3.0,
            right: 3.0,
            bottom: 3.0,
            left: 8.0,
        })
        .style(move |_| container::Style {
            background: Some(background.into()),
            border: Border::default().rounded(14.0).color(rim).width(1.0),
            ..container::Style::default()
        })
        .into()
}

/// A line the composer says above the text (the mockup's `.c-left`): the
/// info's mark and its words, on the soft ground. What a `mailto:` link
/// asked and did not get; why a reply goes where it goes.
pub fn note<'a, Message: 'a>(look: Look, words: impl Into<String>) -> Element<'a, Message> {
    let t = look.t;
    let (background, rim) = (t.soft, t.rim);
    let line = container(
        row![
            icon(Icon::Info, 13.0, t.dim),
            text(words.into())
                .size(12.5)
                .line_height(1.3)
                .font(fonts::MANROPE)
                .color(t.text2),
        ]
        .spacing(7)
        .align_y(Alignment::Center),
    )
    .padding([6, 10])
    .style(move |_| container::Style {
        background: Some(background.into()),
        border: Border::default().rounded(8.0).color(rim).width(1.0),
        ..container::Style::default()
    });
    container(line)
        .padding(Padding {
            top: 10.0,
            right: 16.0,
            bottom: 0.0,
            left: 16.0,
        })
        .into()
}

/// A question above the foot's buttons, on the soft ground: its icon, its
/// words, then its answers. The attachment check's (writing.md, section
/// 5), a draft gone elsewhere's (section 4).
pub fn question<'a, Message: 'a>(
    look: Look,
    mark: Icon,
    words: impl Into<String>,
    answers: Vec<Element<'a, Message>>,
) -> Element<'a, Message> {
    let t = look.t;
    let (background, rim) = (t.soft, t.rim);
    let mut line = row![
        icon(mark, 14.0, t.dim),
        text(words.into())
            .size(13.0)
            .line_height(1.35)
            .font(fonts::MANROPE_SEMIBOLD)
            .color(t.text)
            .width(Length::Fill),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    for answer in answers {
        line = line.push(answer);
    }
    container(line)
        .width(Length::Fill)
        .padding([8, 10])
        .style(move |_| container::Style {
            background: Some(background.into()),
            border: Border::default().rounded(8.0).color(rim).width(1.0),
            ..container::Style::default()
        })
        .into()
}

/// De as a choice (the mockup's `.fromsel`): the account's name and a
/// chevron down, framed, which opens the choice of accounts.
pub fn from_choice<'a, Message: Clone + 'a>(
    look: Look,
    account: impl Into<String>,
    open: bool,
    on_press: Message,
) -> Element<'a, Message> {
    let t = look.t;
    let (ctl, rim, hover, ink) = (t.ctl, t.ctlrim, t.hover, t.text);
    button(
        row![
            text(account.into())
                .size(13.0)
                .font(fonts::MANROPE_BOLD)
                .color(ink),
            icon(Icon::ChevronDown, 11.0, t.dim),
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([2, 8])
    .on_press(on_press)
    .style(move |_, status| button::Style {
        background: Some(
            if open || matches!(status, button::Status::Hovered | button::Status::Pressed) {
                hover
            } else {
                ctl
            }
            .into(),
        ),
        text_color: ink,
        border: Border::default().rounded(7.0).color(rim).width(1.0),
        ..button::Style::default()
    })
    .into()
}

/// The text's frame: the margins of the mockup's `.c-body`.
pub fn body<'a, Message: 'a>(editor: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(editor.into())
        .width(Length::Fill)
        .padding(Padding::from([4.0, 0.0]))
        .into()
}

/// What follows the text, at its margins (`.c-quote`, `.c-att`).
pub fn below<'a, Message: 'a>(element: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(element.into())
        .width(Length::Fill)
        .padding(Padding {
            top: 0.0,
            right: 16.0,
            bottom: 10.0,
            left: 16.0,
        })
        .into()
}
