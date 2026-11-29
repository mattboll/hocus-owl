//! `FormatBar`: the composer's formatting bar (the mockup's `.f10`, S44):
//! toggles filled in the account's colour when the caret is in their
//! format, each key in its tip; "Couleur du texte" as an "A" over a bar in
//! the colour at the caret; on the right, "Mise en forme" and "Texte brut"
//! for this mail. In plain text the toggles are dimmed and inert.

use iced::widget::{Space, button, column, container, row, text};
use iced::{Alignment, Background, Border, Color, Element, Font, Length, Padding, Shadow, Vector};

use crate::fonts;
use crate::theme::Look;
use crate::ui::seg;
use crate::ui::tip::{hint, hinted};

/// What a toggle draws.
pub enum Glyph {
    /// A letter in a face ("G" bold, "I" italic).
    Letter(&'static str, Font),
    /// A letter with a line under it ("S").
    Underlined(&'static str),
    Text(&'static str),
}

pub struct FormatBar<'a, Message> {
    look: Look,
    plain: bool,
    parts: Vec<Element<'a, Message>>,
}

pub fn format_bar<'a, Message: Clone + 'a>(look: Look, plain: bool) -> FormatBar<'a, Message> {
    FormatBar {
        look,
        plain,
        parts: Vec::new(),
    }
}

impl<'a, Message: Clone + 'a> FormatBar<'a, Message> {
    fn ink(&self, pressed: bool) -> Color {
        let t = self.look.t;
        if self.plain {
            Color { a: 0.32, ..t.text }
        } else if pressed {
            t.on_acc
        } else {
            t.text
        }
    }

    /// A toggle: its words and key in its tip.
    pub fn toggle(
        mut self,
        glyph: Glyph,
        words: String,
        key: &str,
        pressed: bool,
        on_press: Message,
    ) -> Self {
        let ink = self.ink(pressed);
        let content: Element<'a, Message> = match glyph {
            Glyph::Letter(l, font) => text(l).size(16).font(font).color(ink).into(),
            Glyph::Text(l) => text(l).size(15).font(fonts::MANROPE_BOLD).color(ink).into(),
            Glyph::Underlined(l) => column![
                text(l).size(16).font(fonts::MANROPE_BOLD).color(ink),
                container(Space::new())
                    .width(10)
                    .height(1.5)
                    .style(move |_| container::Style {
                        background: Some(Background::Color(ink)),
                        ..container::Style::default()
                    }),
            ]
            .align_x(Alignment::Center)
            .into(),
        };
        let b = self.cell(content, pressed, (!self.plain).then_some(on_press));
        self.parts.push(hinted(self.look, b, hint(words).key(key)));
        self
    }

    /// "Couleur du texte": an "A" over a bar in the colour at the caret.
    pub fn colour(mut self, colour: Color, words: String, open: bool, on_press: Message) -> Self {
        let ink = self.ink(false);
        let bar = if self.plain { ink } else { colour };
        let content = column![
            text("A").size(15).font(fonts::MANROPE_BOLD).color(ink),
            container(Space::new())
                .width(14)
                .height(3)
                .style(move |_| container::Style {
                    background: Some(Background::Color(bar)),
                    border: Border::default().rounded(1.5),
                    ..container::Style::default()
                }),
        ]
        .spacing(1)
        .align_x(Alignment::Center);
        let b = self.cell(content.into(), open, (!self.plain).then_some(on_press));
        self.parts.push(hinted(self.look, b, hint(words)));
        self
    }

    /// The thin rule between groups.
    pub fn rule(mut self) -> Self {
        let line = self.look.t.ctlrim;
        self.parts.push(
            container(Space::new())
                .width(1)
                .height(20)
                .style(move |_| container::Style {
                    background: Some(Background::Color(line)),
                    ..container::Style::default()
                })
                .padding(Padding::from([0.0, 5.0]))
                .into(),
        );
        self
    }

    fn cell(
        &self,
        content: Element<'a, Message>,
        pressed: bool,
        on_press: Option<Message>,
    ) -> Element<'a, Message> {
        let look = self.look;
        let t = look.t;
        let acc = look.accent;
        button(container(content).center_x(34).center_y(32))
            .padding(0)
            .on_press_maybe(on_press)
            .style(move |_, status| {
                let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: if pressed {
                        Some(Background::Color(acc.acc))
                    } else if hovered {
                        Some(Background::Color(t.hover))
                    } else {
                        None
                    },
                    border: Border::default().rounded(8),
                    shadow: if pressed {
                        Shadow {
                            color: acc.bg,
                            offset: Vector::new(0.0, 2.0),
                            blur_radius: 10.0,
                        }
                    } else {
                        Shadow::default()
                    },
                    ..button::Style::default()
                }
            })
            .into()
    }

    /// The bar, "Mise en forme" and "Texte brut" on its right.
    pub fn modes(
        self,
        formatting: String,
        plain_text: String,
        on_mode: impl Fn(bool) -> Message + 'a,
    ) -> Element<'a, Message> {
        let look = self.look;
        let t = look.t;
        let choice = seg::seg(
            look,
            [(formatting, false), (plain_text, true)],
            &self.plain,
            on_mode,
        );
        let line = row(self.parts)
            .spacing(4)
            .align_y(Alignment::Center)
            .push(Space::new().width(Length::Fill))
            .push(choice);
        container(line)
            .width(Length::Fill)
            .padding(Padding::from([7.0, 12.0]))
            .style(move |_| container::Style {
                background: Some(Background::Color(t.soft)),
                border: Border {
                    color: t.div,
                    width: 0.0,
                    radius: 0.0.into(),
                },
                ..container::Style::default()
            })
            .into()
    }
}
