//! `ToolButton`: a button of the reader's toolbar (the mockup's `.tb`): an
//! icon, its words and its key, without a frame until hovered; pressed,
//! on the account's tint ("Texte brut" on, "Pas pour les agents" set by
//! hand). Without words, [`tool`](crate::ui::tool), or [`ToolButton::bare`]:
//! its words and its key then in a tip (daily-use.md, section 9).

use iced::widget::{button, row, text};
use iced::{Alignment, Border, Color, Element};

use crate::fonts;
use crate::theme::Look;
use crate::ui::button::key;
use crate::ui::icon::{Icon, icon};
use crate::ui::tip::{Hint, hint, hinted};

pub struct ToolButton<'a, Message> {
    look: Look,
    icon: Icon,
    label: String,
    key: Option<&'a str>,
    pressed: bool,
    /// The icon alone ("Transférer"): its words and key in a tip, and
    /// screen readers'.
    bare: bool,
    on_press: Option<Message>,
}

pub fn tool_button<'a, Message>(
    look: Look,
    icon: Icon,
    label: impl Into<String>,
) -> ToolButton<'a, Message> {
    ToolButton {
        look,
        icon,
        label: label.into(),
        key: None,
        pressed: false,
        bare: false,
        on_press: None,
    }
}

impl<'a, Message> ToolButton<'a, Message> {
    pub fn key(mut self, key: &'a str) -> Self {
        self.key = Some(key);
        self
    }

    pub fn pressed(mut self, pressed: bool) -> Self {
        self.pressed = pressed;
        self
    }

    /// The icon alone, its words and its key said in a tip.
    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    pub fn on_press(mut self, message: Message) -> Self {
        self.on_press = Some(message);
        self
    }

    /// Pressable only with a message: the background process answers.
    pub fn on_press_maybe(mut self, message: Option<Message>) -> Self {
        self.on_press = message;
        self
    }
}

impl<'a, Message: Clone + 'a> From<ToolButton<'a, Message>> for Element<'a, Message> {
    fn from(b: ToolButton<'a, Message>) -> Self {
        let look = b.look;
        let t = look.t;
        let accent = look.accent;
        let ink = if b.pressed { accent.text } else { t.text2 };
        let mut content = row![icon(b.icon, 15.0, ink)]
            .spacing(5)
            .align_y(Alignment::Center);
        let hint = if b.bare {
            Hint {
                words: b.label,
                key: b.key.map(str::to_owned),
            }
        } else {
            content = content.push(
                text(b.label)
                    .size(12.5)
                    .font(fonts::MANROPE_SEMIBOLD)
                    .color(ink),
            );
            if let Some(k) = b.key {
                content = content.push(key(look, k, false));
            }
            hint(String::new())
        };
        let pressed = b.pressed;
        let button = button(content)
            .height(30)
            .padding([0, 7])
            .on_press_maybe(b.on_press)
            .style(move |_, status| {
                let background = match (pressed, status) {
                    (true, _) => accent.bg,
                    (_, button::Status::Hovered | button::Status::Pressed) => t.hover,
                    _ => Color::TRANSPARENT,
                };
                button::Style {
                    background: Some(background.into()),
                    text_color: ink,
                    border: Border::default().rounded(8.0),
                    ..button::Style::default()
                }
            });
        hinted(look, button, hint)
    }
}
