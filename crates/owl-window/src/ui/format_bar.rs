//! `FormatBar`: the composer's formatting bar (the mockup's `.f10`, S44):
//! toggles filled in the account's colour when the caret is in their
//! format, each key in its tip; "Couleur du texte" as an "A" over a bar in
//! the colour at the caret; on the right, "Mise en forme" and "Texte brut"
//! for this mail. In plain text the toggles are dimmed and inert.

use std::sync::OnceLock;

use iced::widget::{Space, button, column, container, row, svg, text};
use iced::{Alignment, Background, Border, Color, Element, Font, Length, Padding, Shadow, Vector};

use crate::fonts;
use crate::theme::Look;
use crate::ui::anchored::anchored;
use crate::ui::icon::{Icon, icon};
use crate::ui::seg;
use crate::ui::tip::{hint, hinted};

/// What a toggle draws.
pub enum Glyph {
    /// A letter in a face ("G" bold, "I" italic).
    Letter(&'static str, Font),
    /// A letter with a line under it ("S").
    Underlined(&'static str),
    /// One of the mockup's icons (lists, link, quote).
    Icon(Icon),
}

/// A choice of the palette (the mockup's `.f10pc`): its name, its colour
/// (none: "Automatique"), whether it is the colour at the caret, whether
/// the arrows stand on it.
pub struct Swatch<Message> {
    pub name: String,
    pub colour: Option<Color>,
    pub checked: bool,
    pub at: bool,
    pub on_press: Message,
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
            Glyph::Icon(i) => icon(i, 18.0, ink),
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

    /// "Couleur du texte": an "A" over a bar in the colour at the caret;
    /// its palette, when open, a menu hanging under it (`.f10p`), which a
    /// press outside closes.
    pub fn colour(
        mut self,
        colour: Color,
        words: String,
        palette: Option<Vec<Swatch<Message>>>,
        on_press: Message,
    ) -> Self {
        let ink = self.ink(false);
        let bar = if self.plain { ink } else { colour };
        let rim = self.look.t.ctlrim;
        let content = column![
            text("A").size(15).font(fonts::MANROPE_EXTRABOLD).color(ink),
            container(Space::new())
                .width(18)
                .height(5)
                .style(move |_| container::Style {
                    background: Some(Background::Color(bar)),
                    border: Border::default().rounded(2).color(rim).width(1),
                    ..container::Style::default()
                }),
        ]
        .spacing(2)
        .align_x(Alignment::Center);
        let open = palette.is_some();
        let b = self.cell(
            content.into(),
            open,
            (!self.plain).then_some(on_press.clone()),
        );
        let menu = palette
            .filter(|_| !self.plain)
            .map(|swatches| palette_menu(self.look, swatches));
        self.parts
            .push(anchored(hinted(self.look, b, hint(words)), menu, on_press).into());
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

    /// "Vérifier l'orthographe" (gmail-misses.md section 5, the mockup's
    /// `.sp15t`), for this mail: "abc" over the spell-check's red wavy
    /// line when on, dim and struck through when off. Plain text keeps it:
    /// its words are checked too.
    pub fn spell(mut self, on: bool, words: String, wavy: Color, on_press: Message) -> Self {
        let t = self.look.t;
        let ink = if on { t.text } else { t.faint };
        let abc = text("abc")
            .size(13)
            .font(fonts::MANROPE_EXTRABOLD)
            .color(ink);
        let content: Element<'a, Message> = if on {
            column![abc, svg(wavy_line(wavy)).width(24).height(4)]
                .spacing(1)
                .align_x(Alignment::Center)
                .into()
        } else {
            iced::widget::stack![
                abc,
                container(container(Space::new()).width(26).height(2).style(move |_| {
                    container::Style {
                        background: Some(Background::Color(ink)),
                        ..container::Style::default()
                    }
                }))
                .center_y(Length::Fill)
            ]
            .into()
        };
        let b = button(container(content).center_x(42).center_y(32))
            .padding(0)
            .on_press(on_press)
            .style(move |_, status| button::Style {
                background: matches!(status, button::Status::Hovered | button::Status::Pressed)
                    .then_some(Background::Color(t.hover)),
                border: Border::default().rounded(8),
                ..button::Style::default()
            });
        self.parts.push(hinted(self.look, b, hint(words)));
        self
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

/// The palette's menu: a swatch and its name for each choice, the colour
/// at the caret on the selection's ground, the one the arrows stand on
/// ringed.
fn palette_menu<'a, Message: Clone + 'a>(
    look: Look,
    swatches: Vec<Swatch<Message>>,
) -> Element<'a, Message> {
    let t = look.t;
    let ring = look.accent.acc;
    let choices = swatches.into_iter().map(|s| {
        let swatch: Element<'a, Message> = match s.colour {
            Some(c) => container(Space::new().width(18).height(18))
                .style(move |_| container::Style {
                    background: Some(c.into()),
                    border: Border::default().rounded(5),
                    ..container::Style::default()
                })
                .into(),
            None => container(svg(automatic()).width(18).height(18))
                .style(move |_| container::Style {
                    border: Border::default().rounded(5).color(t.ctlrim).width(1),
                    ..container::Style::default()
                })
                .into(),
        };
        let line = row![
            swatch,
            text(s.name)
                .size(13)
                .font(fonts::MANROPE_SEMIBOLD)
                .color(t.text)
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        let (checked, at) = (s.checked, s.at);
        Element::from(
            button(line)
                .width(Length::Fill)
                .padding([7, 10])
                .on_press(s.on_press)
                .style(move |_, status| {
                    let hovered =
                        matches!(status, button::Status::Hovered | button::Status::Pressed);
                    button::Style {
                        background: if checked {
                            Some(t.sel.into())
                        } else if hovered || at {
                            Some(t.hover.into())
                        } else {
                            None
                        },
                        border: Border::default().rounded(7).color(ring).width(if at {
                            1.5
                        } else {
                            0.0
                        }),
                        ..button::Style::default()
                    }
                }),
        )
    });
    container(column(choices).spacing(1))
        .width(178)
        .padding(4)
        .style(move |_| container::Style {
            background: Some(t.menu.into()),
            border: Border::default().rounded(10).color(t.rim).width(1),
            shadow: Shadow {
                color: t.shadow,
                offset: Vector::new(0.0, 12.0),
                blur_radius: 30.0,
            },
            ..container::Style::default()
        })
        .into()
}

/// The spell-check's wavy line under "abc", in its red (light or dark).
fn wavy_line(colour: Color) -> svg::Handle {
    static HANDLES: std::sync::Mutex<Vec<([u8; 4], svg::Handle)>> =
        std::sync::Mutex::new(Vec::new());
    let rgba = colour.into_rgba8();
    let Ok(mut handles) = HANDLES.lock() else {
        return svg::Handle::from_memory(wavy_svg(rgba).into_bytes());
    };
    if let Some((_, h)) = handles.iter().find(|(c, _)| *c == rgba) {
        return h.clone();
    }
    let h = svg::Handle::from_memory(wavy_svg(rgba).into_bytes());
    handles.push((rgba, h.clone()));
    h
}

fn wavy_svg([r, g, b, _]: [u8; 4]) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="4" viewBox="0 0 24 4"><path d="M0 3L2 1L4 3L6 1L8 3L10 1L12 3L14 1L16 3L18 1L20 3L22 1L24 3" fill="none" stroke="rgb({r},{g},{b})" stroke-width="1.5" stroke-linejoin="round"/></svg>"#
    )
}

/// "Automatique"'s swatch: Gmail's white page and the dark reader's paper,
/// split on the diagonal (`.f10pc i.au`).
fn automatic() -> svg::Handle {
    static HANDLE: OnceLock<svg::Handle> = OnceLock::new();
    HANDLE
        .get_or_init(|| svg::Handle::from_memory(AUTOMATIC.as_bytes()))
        .clone()
}

const AUTOMATIC: &str = concat!(
    r#"<svg xmlns="http://www.w3.org/2000/svg" width="18" height="18" viewBox="0 0 18 18">"#,
    r#"<clipPath id="r"><rect width="18" height="18" rx="5"/></clipPath>"#,
    r#"<g clip-path="url(#r)"><rect width="18" height="18" fill="white"/>"#,
    r#"<path d="M18 0V18H0z" fill="rgb(24,29,43)"/></g></svg>"#
);
