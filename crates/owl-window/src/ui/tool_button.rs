//! `ToolButton`: a button of the reader's toolbar (the mockup's `.tb`): an
//! icon and its words, without a frame until hovered; pressed, on the
//! account's tint ("Pas pour les agents" set by hand). 10 px of margin a
//! side, where the mockup has 12: the bar's six on one line in a 1280 px
//! window (`reader/view.rs`'s `toolbar`). Its key is said in
//! its tip, never drawn (opening.md, section 6.4.1). Without words,
//! [`tool`](crate::ui::tool), or [`ToolButton::bare`]: its words then in
//! the tip too (daily-use.md, section 9).

use iced::widget::{button, container, row, text};
use iced::{Alignment, Border, Color, Element, Length};

use crate::fonts;
use crate::theme::Look;
use crate::ui::icon::{Icon, icon};
use crate::ui::tip::{Hint, hinted};

pub struct ToolButton<'a, Message> {
    look: Look,
    icon: Icon,
    label: String,
    key: Option<&'a str>,
    pressed: bool,
    /// The icon alone ("Transférer"): its words and key in a tip, and
    /// screen readers'.
    bare: bool,
    /// Its whole words in its tip, when its face says less ("Spam").
    tip: Option<String>,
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
        tip: None,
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

    /// Its whole words in its tip, with its key, when its face says less.
    pub fn tip(mut self, words: impl Into<String>) -> Self {
        self.tip = Some(words.into());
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
            .spacing(7)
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
                    .line_height(1.2)
                    .font(fonts::MANROPE_SEMIBOLD)
                    .color(ink),
            );
            Hint {
                words: b.tip.unwrap_or_default(),
                key: b.key.map(str::to_owned),
            }
        };
        let pressed = b.pressed;
        // A button lays its content out at its top: given a height, the
        // words sat high. Their own box, as tall as the button and
        // centred in it, puts them in its middle.
        let content = container(content).center_y(Length::Fill);
        let button = button(content)
            .height(32)
            .padding([0, 10])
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
