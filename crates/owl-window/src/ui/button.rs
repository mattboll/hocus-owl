//! `Button`: the mockup's `.btn`, plain, primary (the account's colour),
//! ghost, warning; small, large or roomy; as wide as asked, its words
//! centred; with an icon. Its key is said in its tip, never drawn on it
//! (opening.md, section 6.4.1); [`key`] draws one for the keyboard sheet.

use iced::widget::{Space, button as stock, container, row, stack, text};
use iced::{Alignment, Border, Color, Element, Length, Padding};

use crate::fonts;
use crate::theme::Look;
use crate::ui::icon::{Icon, icon};
use crate::ui::tip::{Hint, hinted};

/// A button's look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Plain,
    /// The account's colour: the one thing a surface asks.
    Primary,
    /// No frame until hovered.
    Ghost,
    /// The warning's colour on a plain button.
    Warning,
    /// The warning's colour, no frame until hovered (`.btn.ghost.trash`):
    /// "Corbeille".
    GhostWarning,
    /// Filled with the warning's colour (`.btn.warnb`): what cannot be
    /// undone, "Retirer Travail", "Effacer la copie".
    Danger,
}

/// A button's size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Size {
    Small,
    Normal,
    Large,
    /// The reader's foot (`.rfoot .btn`): 13 px words, more room.
    Roomy,
}

pub struct Button<'a, Message> {
    look: Look,
    label: String,
    kind: Kind,
    size: Size,
    width: Option<Length>,
    icon: Option<Icon>,
    /// A key it does the same as, not drawn: said in a tip.
    tip_key: Option<&'a str>,
    /// Its whole words, when its face says less ("Spam" for "Signaler
    /// comme spam"): said in its tip with its key.
    tip: Option<String>,
    on_press: Option<Message>,
}

/// A plain button; without [`Button::on_press`] it shows disabled.
pub fn button<'a, Message>(look: Look, label: impl Into<String>) -> Button<'a, Message> {
    Button {
        look,
        label: label.into(),
        kind: Kind::Plain,
        size: Size::Normal,
        width: None,
        icon: None,
        tip_key: None,
        tip: None,
        on_press: None,
    }
}

impl<'a, Message> Button<'a, Message> {
    pub fn primary(mut self) -> Self {
        self.kind = Kind::Primary;
        self
    }

    pub fn ghost(mut self) -> Self {
        self.kind = Kind::Ghost;
        self
    }

    pub fn warning(mut self) -> Self {
        self.kind = Kind::Warning;
        self
    }

    pub fn danger(mut self) -> Self {
        self.kind = Kind::Danger;
        self
    }

    pub fn kind(mut self, kind: Kind) -> Self {
        self.kind = kind;
        self
    }

    /// The mockup's `.btn.sm`: banners' and sheets' rows of actions.
    pub fn small(mut self) -> Self {
        self.size = Size::Small;
        self
    }

    /// A popover's one action (`.calgo`): taller, its words larger.
    pub fn large(mut self) -> Self {
        self.size = Size::Large;
        self
    }

    /// The reader's foot's room (`padding: 8px 18px`).
    pub fn roomy(mut self) -> Self {
        self.size = Size::Roomy;
        self
    }

    /// This wide, its content centred (`.hc`, `.calgo`).
    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = Some(width.into());
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// The key that does the same, said in a tip only: its words show,
    /// its key does not (daily-use.md, section 9).
    pub fn tip_key(mut self, key: &'a str) -> Self {
        self.tip_key = Some(key);
        self
    }

    /// Its whole words in its tip, when its face says less.
    pub fn tip(mut self, words: impl Into<String>) -> Self {
        self.tip = Some(words.into());
        self
    }

    pub fn on_press(mut self, message: Message) -> Self {
        self.on_press = Some(message);
        self
    }
}

impl<'a, Message: Clone + 'a> From<Button<'a, Message>> for Element<'a, Message> {
    fn from(b: Button<'a, Message>) -> Self {
        let look = b.look;
        let t = look.t;
        let acc = b.look.accent.acc;
        let ink = match b.kind {
            Kind::Primary => t.on_acc,
            // The mockup's white is unreadable on the dark scheme's light
            // warning: the window's own colour reads on both.
            Kind::Danger => t.win,
            Kind::Warning | Kind::GhostWarning => t.stuck_t,
            Kind::Plain | Kind::Ghost => t.text,
        };
        let size = match b.size {
            Size::Small => 12.0,
            Size::Normal => 12.5,
            Size::Large | Size::Roomy => 13.0,
        };
        let gap = if b.size == Size::Roomy { 8 } else { 6 };
        let mut content = row![].spacing(gap).align_y(Alignment::Center);
        if let Some(i) = b.icon {
            content = content.push(icon(i, size + 1.5, ink));
        }
        content = content.push(
            text(b.label)
                .size(size)
                .line_height(1.2)
                .font(fonts::MANROPE_BOLD)
                .color(ink),
        );
        // The mockup's paddings, less its 1 px border, which iced draws
        // inside; a width given centres the content, without side padding.
        let (y, x) = match b.size {
            Size::Small => (3.0, 7.0),
            Size::Normal => (5.0, 10.0),
            Size::Large => (7.0, 10.0),
            Size::Roomy => (7.0, 17.0),
        };
        let x = if b.width.is_some() { 0.0 } else { x };
        let kind = b.kind;
        let tip_key = b.tip_key;
        let tip = b.tip;
        let disabled = b.on_press.is_none();
        let content: Element<'a, Message> = match b.width {
            Some(_) => container(content)
                .width(Length::Fill)
                .align_x(Alignment::Center)
                .into(),
            None => content.into(),
        };
        let button = stock(content)
            .width(b.width.unwrap_or(Length::Shrink))
            .padding(Padding::from([y, x]))
            .on_press_maybe(b.on_press)
            .style(move |_, status| {
                let (background, rim) = match kind {
                    Kind::Primary => (acc, Color::TRANSPARENT),
                    Kind::Danger => (t.stuck_t, Color::TRANSPARENT),
                    Kind::Ghost | Kind::GhostWarning => (Color::TRANSPARENT, Color::TRANSPARENT),
                    Kind::Plain | Kind::Warning => (t.ctl, t.ctlrim),
                };
                let background = match (kind, status) {
                    (Kind::Primary, stock::Status::Hovered | stock::Status::Pressed) => {
                        brighter(acc)
                    }
                    (Kind::Danger, stock::Status::Hovered | stock::Status::Pressed) => {
                        brighter(t.stuck_t)
                    }
                    // `.btn:hover{background:var(--hover)}`.
                    (_, stock::Status::Hovered | stock::Status::Pressed) => t.hover,
                    _ => background,
                };
                let fade = |c: Color| if disabled { c.scale_alpha(0.45) } else { c };
                stock::Style {
                    background: Some(fade(background).into()),
                    text_color: fade(ink),
                    border: Border::default().rounded(8.0).color(fade(rim)).width(1.0),
                    ..stock::Style::default()
                }
            });
        match (tip, tip_key) {
            (Some(words), key) => hinted(
                look,
                button,
                Hint {
                    words,
                    key: key.map(str::to_owned),
                },
            ),
            (None, Some(key)) => hinted(look, button, Hint::key_only(key)),
            (None, None) => button.into(),
        }
    }
}

/// The mockup's `filter: brightness(1.06)`.
pub(crate) fn brighter(c: Color) -> Color {
    Color {
        r: (c.r * 1.06).min(1.0),
        g: (c.g * 1.06).min(1.0),
        b: (c.b * 1.06).min(1.0),
        a: c.a,
    }
}

/// A key's hint, the mockup's `kbd`: on a primary button, in its ink.
pub fn key<'a, Message: 'a>(look: Look, key: &'a str, on_primary: bool) -> Element<'a, Message> {
    let t = look.t;
    let ink_dark = Color::from_rgb8(0x0B, 0x10, 0x20);
    let (background, rim, ink) = if on_primary {
        (
            Color {
                a: 0.12,
                ..ink_dark
            },
            Color { a: 0.2, ..ink_dark },
            t.on_acc,
        )
    } else {
        (t.soft, t.ctlrim, t.dim)
    };
    container(
        text(key)
            .size(10.5)
            .line_height(1.0)
            .font(fonts::MANROPE_BOLD)
            .color(ink),
    )
    .padding(Padding {
        top: 2.0,
        right: 4.0,
        bottom: 2.0,
        left: 4.0,
    })
    .style(move |_| container::Style {
        background: Some(background.into()),
        border: Border::default().rounded(5.0).color(rim).width(1.0),
        ..container::Style::default()
    })
    .into()
}

/// A tool: an icon alone in a square (the mockup's `.ib`, `.tb`), no frame
/// until hovered; its words and key in a tip (daily-use.md, section 9).
pub fn tool<'a, Message: Clone + 'a>(
    look: Look,
    glyph: Icon,
    side: f32,
    hint: Hint,
    on_press: Message,
) -> Element<'a, Message> {
    tool_on(look, glyph, side, hint, on_press, look.t.hover)
}

/// A [`tool`] over a row the pointer already tints (a room's gear, the
/// mockup's `.rgear`): under the pointer it takes the selection's ground,
/// the hover's would not show there.
pub fn tool_over<'a, Message: Clone + 'a>(
    look: Look,
    glyph: Icon,
    side: f32,
    hint: Hint,
    on_press: Message,
) -> Element<'a, Message> {
    tool_on(look, glyph, side, hint, on_press, look.t.sel)
}

fn tool_on<'a, Message: Clone + 'a>(
    look: Look,
    glyph: Icon,
    side: f32,
    hint: Hint,
    on_press: Message,
    hovered: Color,
) -> Element<'a, Message> {
    let t = look.t;
    let tool = stock(container(icon(glyph, side * 0.55, t.text2)).center(side))
        .padding(0)
        .on_press(on_press)
        .style(move |_, status| stock::Style {
            background: match status {
                stock::Status::Hovered | stock::Status::Pressed => Some(hovered.into()),
                _ => None,
            },
            text_color: t.text2,
            border: Border::default().rounded(7.0),
            ..stock::Style::default()
        });
    hinted(look, tool, hint)
}

/// A control the keyboard's focus is on (Tab, daily-use.md, section 10):
/// ringed in the account's colour, over it, its size unchanged.
pub fn ringed<'a, Message: 'a>(
    look: Look,
    control: impl Into<Element<'a, Message>>,
    on: bool,
) -> Element<'a, Message> {
    let control = control.into();
    if !on {
        return control;
    }
    let acc = look.accent.acc;
    let ring = container(Space::new().width(Length::Fill).height(Length::Fill)).style(move |_| {
        container::Style {
            border: Border::default().rounded(9.0).color(acc).width(2.0),
            ..container::Style::default()
        }
    });
    stack![control, ring].into()
}
