//! `Sheet`: a modal over the window (the mockup's `.modal` and `.sheet`):
//! its steps' dots, its title, what it asks, its buttons at the bottom
//! right. A sheet asks; it does not explain.

use iced::widget::{Space, column, container, mouse_area, opaque, row, scrollable, stack, text};
use iced::{Alignment, Border, Color, Element, Length, Padding, Shadow, Vector};

use crate::fonts;
use crate::theme::Look;
use crate::ui::motion::moving;
use crate::ui::wheel::wheel;

pub struct Sheet<'a, Message> {
    look: Look,
    title: String,
    /// Step `at` of `of`, and its words ("1 sur 3").
    steps: Option<(usize, usize, String)>,
    body: Vec<Element<'a, Message>>,
    /// At the left of the buttons: "Retour".
    back: Option<Element<'a, Message>>,
    actions: Vec<Element<'a, Message>>,
    /// Where it is as it comes, from its place (opening.md, section 6.1).
    offset: Vector,
    /// The desktop's reduced motion: no carry after a flick.
    still: bool,
    /// 760 px at most, not 620: two texts side by side.
    wide: bool,
}

pub fn sheet<'a, Message>(look: Look, title: impl Into<String>) -> Sheet<'a, Message> {
    Sheet {
        look,
        title: title.into(),
        steps: None,
        body: Vec::new(),
        back: None,
        actions: Vec::new(),
        offset: Vector::ZERO,
        still: false,
        wide: false,
    }
}

impl<'a, Message: 'a> Sheet<'a, Message> {
    /// Step `at` of `of`: the dots above the title, with their words.
    pub fn steps(mut self, at: usize, of: usize, words: impl Into<String>) -> Self {
        self.steps = Some((at, of, words.into()));
        self
    }

    /// Two texts side by side (the conflict sheet's `min(760px,100%)`).
    pub fn wide(mut self) -> Self {
        self.wide = true;
        self
    }

    pub fn push(mut self, part: impl Into<Element<'a, Message>>) -> Self {
        self.body.push(part.into());
        self
    }

    /// A part when there is one: a refusal under what it refuses.
    pub fn push_maybe(self, part: Option<impl Into<Element<'a, Message>>>) -> Self {
        match part {
            Some(part) => self.push(part),
            None => self,
        }
    }

    /// A button at the right, in order; the last is the main one.
    pub fn action(mut self, action: impl Into<Element<'a, Message>>) -> Self {
        self.actions.push(action.into());
        self
    }

    /// Moved by `offset` from its place, as it comes; its look fades it.
    pub fn offset(mut self, offset: Vector) -> Self {
        self.offset = offset;
        self
    }

    /// The desktop's reduced motion: a flick does not carry the sheet on.
    pub fn still(mut self, still: bool) -> Self {
        self.still = still;
        self
    }

    /// A button alone at the left: "Retour".
    pub fn back(mut self, back: impl Into<Element<'a, Message>>) -> Self {
        self.back = Some(back.into());
        self
    }

    /// The sheet over `under`, the window behind it dimmed; a click
    /// outside gives `on_outside` (closing it, when it may be closed).
    pub fn over(
        self,
        under: impl Into<Element<'a, Message>>,
        on_outside: Option<Message>,
    ) -> Element<'a, Message>
    where
        Message: Clone,
    {
        // The window behind dims at once; only the card comes (`.sheet`'s
        // `fadein`, not `.modal`'s).
        let backdrop = self.look.scheme.tokens().backdrop;
        let offset = self.offset;
        let still = self.still;
        // A click on the card is the card's: only one outside it closes.
        let card = opaque(moving(self.card()).offset(offset));
        // A sheet taller than the window scrolls (the mockup's
        // `overflow: auto`).
        let mut veil = mouse_area(
            container(
                wheel(
                    scrollable(
                        container(card)
                            .width(Length::Fill)
                            .padding(Padding {
                                top: 20.0,
                                right: 16.0,
                                bottom: 16.0,
                                left: 16.0,
                            })
                            .align_x(Alignment::Center),
                    )
                    .height(Length::Fill),
                )
                .still(still),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style {
                background: Some(backdrop.into()),
                ..container::Style::default()
            }),
        );
        if let Some(message) = on_outside {
            veil = veil.on_press(message);
        }
        stack![under.into(), opaque(veil)].into()
    }

    /// The sheet alone: what [`Sheet::over`] lays over the window.
    pub fn card(self) -> Element<'a, Message> {
        let t = self.look.t;
        let acc = self.look.accent.acc;
        let mut parts = column![].spacing(16);
        if let Some((at, of, words)) = self.steps {
            let dots = (1..=of).map(|i| {
                let on = i <= at;
                container(Space::new().width(22).height(4))
                    .style(move |_| container::Style {
                        background: Some(if on { acc } else { t.seg }.into()),
                        border: Border::default().rounded(2.0),
                        ..container::Style::default()
                    })
                    .into()
            });
            parts = parts.push(
                row(dots)
                    .push(text(words).size(12.0).font(fonts::MANROPE).color(t.faint))
                    .spacing(6)
                    .align_y(Alignment::Center),
            );
        }
        parts = parts.push(
            text(self.title)
                .size(21.0)
                .line_height(1.25)
                .font(fonts::MANROPE_EXTRABOLD)
                .color(t.text),
        );
        for part in self.body {
            parts = parts.push(part);
        }
        if self.back.is_some() || !self.actions.is_empty() {
            let mut buttons = row![].spacing(8).align_y(Alignment::Center);
            if let Some(back) = self.back {
                buttons = buttons.push(back);
            }
            buttons = buttons.push(Space::new().width(Length::Fill));
            for action in self.actions {
                buttons = buttons.push(action);
            }
            parts = parts.push(container(buttons).padding(Padding::default().top(4.0)));
        }
        let (win, rim) = (t.win, t.ctlrim);
        container(parts)
            .max_width(if self.wide { 760 } else { 620 })
            .width(Length::Fill)
            .padding([22, 24])
            .style(move |_| container::Style {
                background: Some(win.into()),
                border: Border::default().rounded(16.0).color(rim).width(1.0),
                shadow: Shadow {
                    color: self.look.ink(Color::from_rgba(0.0, 0.0, 0.0, 0.45)),
                    offset: Vector::new(0.0, 30.0),
                    blur_radius: 80.0,
                },
                ..container::Style::default()
            })
            .into()
    }
}

/// A paragraph of a sheet (`.sheet > p`): 14 px, wrapped.
pub fn paragraph<'a, Message: 'a>(look: Look, words: impl Into<String>) -> Element<'a, Message> {
    text(words.into())
        .size(14.0)
        .line_height(1.45)
        .font(fonts::MANROPE)
        .color(look.t.text2)
        .into()
}
