//! `Room`: an account in the sidebar (the mockup's `.room`): its tile in
//! its colour, its name, its line (the state's short words, when it was
//! caught up, or the address), and its right side, the first that applies
//! (window-reading.md, section 4). After them, the gear that opens the
//! account's settings (the mockup's `.rgear`), a control of its own beside
//! the row's: on the account shown and under the pointer, the other rooms
//! keeping their whole width.

use iced::widget::{Space, button as stock, column, container, mouse_area, row, stack, text};
use iced::{Alignment, Border, Color, Element, Length, Padding, Shadow, Vector};

use crate::fonts;
use crate::theme::{Accent, Look};
use crate::ui::button::tool_over;
use crate::ui::icon::{Icon, icon};
use crate::ui::text as cut;
use crate::ui::tip::Hint;
use crate::ui::{progress, spinner};

/// What a room shows at its right.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Side {
    None,
    /// A state needing the user.
    Warning,
    /// The copy's ring.
    Ring(u64),
    /// Paused, waiting, our budget.
    Pause,
    Offline,
    /// Connecting: the spinner, turned this much (0 to 1).
    Spinner(Option<f32>),
    /// On demand, or a kept copy: never tells.
    BellOff,
    /// Unread important mail: the red count.
    Important(u64),
    /// Unread mail of an account that tells: the blue dot.
    Unread,
    /// Unread mail of a window-only account: the quiet count.
    Quiet(u64),
}

/// How the room's line is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    /// The copy runs: the account's colour.
    Going,
    Warning,
}

pub struct Room<Message> {
    look: Look,
    colour: Color,
    name: String,
    line: String,
    tone: Tone,
    side: Side,
    current: bool,
    /// On demand or kept: the tile toned down.
    quiet: bool,
    on_press: Option<Message>,
    /// The gear: what it says, and what it sends.
    settings: Option<(Hint, Message)>,
    /// The pointer is on the room; what tells that it came, and went.
    over: bool,
    pointed: Option<(Message, Message)>,
}

/// The gear's square, its distance from the room's right edge, and what
/// the room keeps free at its right for it (`.rgear`, `.roomw .room`).
const GEAR: f32 = 28.0;
const GEAR_RIGHT: f32 = 6.0;
const GEAR_ROOM: f32 = 40.0;

/// The room of an account named `name`, in `colour` (the configuration's),
/// with its `line`.
pub fn room<Message>(
    look: Look,
    colour: Color,
    name: impl Into<String>,
    line: impl Into<String>,
) -> Room<Message> {
    Room {
        look,
        colour,
        name: name.into(),
        line: line.into(),
        tone: Tone::Plain,
        side: Side::None,
        current: false,
        quiet: false,
        on_press: None,
        settings: None,
        over: false,
        pointed: None,
    }
}

impl<Message> Room<Message> {
    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    pub fn side(mut self, side: Side) -> Self {
        self.side = side;
        self
    }

    /// The account shown.
    pub fn current(mut self, current: bool) -> Self {
        self.current = current;
        self
    }

    pub fn quiet(mut self, quiet: bool) -> Self {
        self.quiet = quiet;
        self
    }

    pub fn on_press(mut self, message: Message) -> Self {
        self.on_press = Some(message);
        self
    }

    /// The account's settings from its room: a gear after its marks,
    /// saying `hint`, shown on the account shown and under the pointer
    /// ([`Room::pointed`]). It opens them without opening the account.
    pub fn settings(mut self, hint: Hint, message: Message) -> Self {
        self.settings = Some((hint, message));
        self
    }

    /// Whether the pointer is on the room (`over`), and what tells that it
    /// came (`enter`) and went (`exit`): the room's layout follows it, so
    /// its owner keeps it.
    pub fn pointed(mut self, over: bool, enter: Message, exit: Message) -> Self {
        self.over = over;
        self.pointed = Some((enter, exit));
        self
    }
}

/// The blue of an unread mail's dot, the tray's (the mockup's `.udot`).
const UNREAD: Color = Color::from_rgb(0x8F as f32 / 255.0, 0xB3 as f32 / 255.0, 1.0);

fn count<'a, Message: 'a>(n: u64, background: Color, ink: Color, pad: f32) -> Element<'a, Message> {
    container(
        text(n.to_string())
            .size(11.0)
            .line_height(1.0)
            .font(fonts::UNBOUNDED)
            .color(ink),
    )
    .height(18)
    .padding([0.0, pad])
    .align_y(Alignment::Center)
    .center_x(Length::Shrink)
    .style(move |_| container::Style {
        background: Some(background.into()),
        border: Border::default().rounded(9.0),
        ..container::Style::default()
    })
    .into()
}

fn dot<'a, Message: 'a>(colour: Color) -> Element<'a, Message> {
    container(Space::new().width(8).height(8))
        .style(move |_| container::Style {
            background: Some(colour.into()),
            border: Border::default().rounded(4.0),
            ..container::Style::default()
        })
        .into()
}

impl<'a, Message: Clone + 'a> From<Room<Message>> for Element<'a, Message> {
    fn from(r: Room<Message>) -> Self {
        let look = r.look;
        let t = look.t;
        let own = Accent::of(r.colour, look.scheme);
        let initial: String = r.name.chars().next().into_iter().collect();
        let tile_colour = if r.quiet {
            r.colour.scale_alpha(0.75)
        } else {
            r.colour
        };
        let tile = container(
            text(initial)
                .size(13.0)
                .font(fonts::MANROPE_EXTRABOLD)
                .color(t.on_acc),
        )
        .center(28)
        .style(move |_| container::Style {
            background: Some(tile_colour.into()),
            border: Border::default().rounded(8.0),
            ..container::Style::default()
        });
        let (ink, font) = match r.tone {
            Tone::Plain => (t.dim, fonts::MANROPE),
            Tone::Going => (own.text, fonts::MANROPE),
            Tone::Warning => (t.stuck_t, fonts::MANROPE_BOLD),
        };
        let words = column![
            cut::text(r.name)
                .size(13.5)
                .line_height(1.25)
                .font(fonts::MANROPE_BOLD)
                .color(t.text)
                .width(Length::Fill),
            cut::text(r.line)
                .size(11.5)
                .line_height(1.25)
                .font(font)
                .color(ink)
                .width(Length::Fill),
        ]
        .width(Length::Fill);
        let side: Element<'a, Message> = match r.side {
            Side::None => Space::new().into(),
            Side::Warning => icon(Icon::Warn, 15.0, t.stuck_t),
            Side::Ring(percent) => progress::ring(percent, 16.0, own.acc, t.sel),
            Side::Pause => icon(Icon::Pause, 14.0, t.faint),
            Side::Offline => icon(Icon::CloudOff, 15.0, t.faint),
            Side::Spinner(turn) => spinner::spinner(
                Look {
                    accent: own,
                    ..look
                },
                turn,
            ),
            Side::BellOff => icon(Icon::BellOff, 15.0, t.faint),
            Side::Important(n) => count(n, t.important, Color::WHITE, 6.0),
            Side::Unread => dot(UNREAD),
            Side::Quiet(n) => count(n, Color::TRANSPARENT, t.faint, 2.0),
        };
        let body = row![tile, words, side]
            .spacing(9)
            .align_y(Alignment::Center);
        let (current, over) = (r.current, r.over);
        let gear = r.settings.filter(|_| current || over);
        let room = stock(body)
            .padding(Padding {
                top: 7.0,
                right: if gear.is_some() { GEAR_ROOM } else { 8.0 },
                bottom: 7.0,
                left: 8.0,
            })
            .width(Length::Fill)
            .on_press_maybe(r.on_press)
            .style(move |_, status| {
                let (background, rim, shadow) = if current {
                    (
                        t.card,
                        t.rim,
                        Shadow {
                            color: t.shadow,
                            offset: Vector::new(0.0, 1.0),
                            blur_radius: 3.0,
                        },
                    )
                } else {
                    // On its gear the pointer is still on the room.
                    let background = match status {
                        stock::Status::Hovered | stock::Status::Pressed => t.hover,
                        _ if over => t.hover,
                        _ => Color::TRANSPARENT,
                    };
                    (background, Color::TRANSPARENT, Shadow::default())
                };
                stock::Style {
                    background: Some(background.into()),
                    text_color: t.text,
                    border: Border::default().rounded(10.0).color(rim).width(1.0),
                    shadow,
                    ..stock::Style::default()
                }
            });
        // Two controls side by side, the gear over the room's right: the
        // room stays the stack's first layer whether the gear shows or
        // not, so a press under way is not lost when it comes.
        let mut layers = stack![room];
        if let Some((hint, message)) = gear {
            layers = layers.push(
                container(tool_over(look, Icon::Gear, GEAR, hint, message))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(Alignment::End)
                    .align_y(Alignment::Center)
                    .padding(Padding::default().right(GEAR_RIGHT)),
            );
        }
        match r.pointed {
            Some((enter, exit)) => mouse_area(layers).on_enter(enter).on_exit(exit).into(),
            None => layers.into(),
        }
    }
}
