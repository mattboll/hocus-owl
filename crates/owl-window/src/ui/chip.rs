//! `Chip`: a row's chip ("suspect", "pas pour les agents", "plus sur
//! Gmail · gardé ici"; the mockup's `.chip`), a search's part with its
//! ✕ (`.qchip`), and a name the user keeps in a list, with its ✕ (`.rc`).
//! A row's chip may be pressed: a draft's opens it.

use iced::widget::{button, container, row, text};
use iced::{Alignment, Border, Element, Padding};

use crate::fonts;
use crate::theme::Look;
use crate::ui::icon::{Icon, icon};

/// A row's chip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Both checks failed: outlined in the warning's colour, a shield.
    Suspect,
    /// Set apart for agents: quiet, a shield.
    Apart,
    /// Gone from the server, kept here (SYNC-01).
    Gone,
    /// A gesture the server refused ("pas fait sur Gmail"): `.c-wait`.
    Refused,
    /// Back in the inbox ("revenu", "de retour dans la boîte"): `.c-back`.
    Back,
    /// Set aside ("revient demain 9:00"): `.c-later`.
    Later,
    /// A draft ("brouillon en cours", "nouveau message"): `.c-draft`, on
    /// the account's wash, a pen.
    Draft,
    /// A message not sent yet ("en attente d'envoi"): `.c-wait`.
    Outbox,
}

pub fn chip<'a, Message: 'a>(
    look: Look,
    kind: Kind,
    words: impl Into<String>,
) -> Element<'a, Message> {
    let t = look.t;
    let (ink, font, background, rim, mark, pad) = match kind {
        Kind::Suspect => (
            t.stuck_t,
            fonts::MANROPE_BOLD,
            None,
            Some(t.stuck),
            Some(Icon::Shield),
            7.0,
        ),
        Kind::Apart => (
            t.faint,
            fonts::MANROPE_SEMIBOLD,
            None,
            None,
            Some(Icon::Shield),
            0.0,
        ),
        Kind::Gone => (
            t.dim,
            fonts::MANROPE_SEMIBOLD,
            Some(t.soft),
            None,
            None,
            7.0,
        ),
        Kind::Refused => (
            t.you_t,
            fonts::MANROPE_BOLD,
            Some(t.you_bg),
            None,
            None,
            7.0,
        ),
        Kind::Back => (
            t.back_t,
            fonts::MANROPE_BOLD,
            Some(t.back_bg),
            None,
            Some(Icon::Clock),
            7.0,
        ),
        Kind::Later => (
            t.text2,
            fonts::MANROPE_SEMIBOLD,
            Some(t.soft),
            None,
            Some(Icon::Clock),
            7.0,
        ),
        Kind::Draft => (
            look.accent.text,
            fonts::MANROPE_BOLD,
            Some(look.accent.bg),
            None,
            Some(Icon::Pen),
            7.0,
        ),
        Kind::Outbox => (
            t.you_t,
            fonts::MANROPE_BOLD,
            Some(t.you_bg),
            None,
            None,
            7.0,
        ),
    };
    let mut content = row![].spacing(4).align_y(Alignment::Center);
    if let Some(m) = mark {
        content = content.push(icon(m, 12.0, ink));
    }
    content = content.push(
        text(words.into())
            .size(11.5)
            .line_height(iced::Pixels(17.0))
            .font(font)
            .color(ink),
    );
    container(content)
        .padding(Padding::from([1.0, pad]))
        .style(move |_| container::Style {
            background: background.map(Into::into),
            border: match rim {
                Some(c) => Border::default().rounded(10.0).color(c).width(1.0),
                None => Border::default().rounded(10.0),
            },
            ..container::Style::default()
        })
        .into()
}

/// A row's chip that does something when pressed: a draft's opens it.
pub fn pressable<'a, Message: Clone + 'a>(
    look: Look,
    kind: Kind,
    words: impl Into<String>,
    on_press: Message,
) -> Element<'a, Message> {
    let hover = look.t.hover;
    button(chip(look, kind, words))
        .padding(0)
        .on_press(on_press)
        .style(move |_, status| button::Style {
            background: matches!(status, button::Status::Hovered | button::Status::Pressed)
                .then(|| hover.into()),
            border: Border::default().rounded(10.0),
            ..button::Style::default()
        })
        .into()
}

/// A part of a search: its operator's word (`de`, `avant`, `sauf`) and
/// its value, ✕ removing it, `remove` said over it; a negated part in the
/// warning's colours.
pub fn part<'a, Message: Clone + 'a>(
    look: Look,
    label: Option<String>,
    value: impl Into<String>,
    negated: bool,
    remove: impl Into<String>,
    on_remove: Message,
) -> Element<'a, Message> {
    let t = look.t;
    let (background, ink, label_ink) = if negated {
        (t.stuck_bg, t.stuck_t, t.stuck_t)
    } else {
        (t.seg, t.text2, t.faint)
    };
    let hover = t.sel;
    let mut content = row![].spacing(3).align_y(Alignment::Center);
    if let Some(label) = label {
        content = content.push(
            text(label)
                .size(12.0)
                .font(fonts::MANROPE_SEMIBOLD)
                .color(label_ink),
        );
    }
    content = content.push(
        text(value.into())
            .size(12.0)
            .font(fonts::MANROPE_SEMIBOLD)
            .color(ink),
    );
    let faint = t.faint;
    let text_colour = t.text;
    content = content.push(crate::ui::tip(
        look,
        button(container(icon(Icon::X, 10.0, faint)).center(14))
            .padding(0)
            .on_press(on_remove)
            .style(move |_, status| button::Style {
                background: matches!(status, button::Status::Hovered).then(|| hover.into()),
                text_color: text_colour,
                border: Border::default().rounded(4.0),
                ..button::Style::default()
            }),
        remove,
    ));
    container(content)
        .padding(Padding {
            top: 2.0,
            right: 5.0,
            bottom: 2.0,
            left: 8.0,
        })
        .style(move |_| container::Style {
            background: Some(background.into()),
            border: Border::default().rounded(7.0),
            ..container::Style::default()
        })
        .into()
}

/// A name in a list the user keeps, ✕ taking it out, `remove` said over
/// it (the mockup's `.rc` in `.sendr`): a sender set apart.
pub fn removable<'a, Message: Clone + 'a>(
    look: Look,
    words: impl Into<String>,
    remove: impl Into<String>,
    on_remove: Message,
) -> Element<'a, Message> {
    let t = look.t;
    let (faint, hover, ink) = (t.faint, t.hover, t.text);
    let content = row![
        text(words.into())
            .size(12.5)
            .font(fonts::MANROPE_SEMIBOLD)
            .color(t.text),
        crate::ui::tip(
            look,
            button(container(icon(Icon::X, 11.0, faint)).center(16))
                .padding(0)
                .on_press(on_remove)
                .style(move |_, status| button::Style {
                    background: matches!(status, button::Status::Hovered).then(|| hover.into()),
                    text_color: ink,
                    border: Border::default().rounded(8.0),
                    ..button::Style::default()
                }),
            remove,
        ),
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    let (background, rim) = (t.soft, t.rim);
    container(content)
        .padding(Padding {
            top: 2.0,
            right: 3.0,
            bottom: 2.0,
            left: 9.0,
        })
        .style(move |_| container::Style {
            background: Some(background.into()),
            border: Border::default().rounded(14.0).color(rim).width(1.0),
            ..container::Style::default()
        })
        .into()
}
