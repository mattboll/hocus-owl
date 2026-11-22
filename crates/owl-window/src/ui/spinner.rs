//! `Spinner`: something is under way (the mockup's `.spin`): a 14 px
//! ring, its quarter in the account's colour, turned by the phase the
//! window's clock gives ([`Spinner::phase`]).

use iced::widget::{stack, svg};
use iced::{Element, Length, Radians, Rotation};

use crate::theme::Look;
use crate::ui::icon::Icon;

/// One turn in this long, as the mockup's `.8s linear infinite`.
pub const TURN_MS: u128 = 800;

/// The spinner at `phase` of its turn (0 to 1).
pub fn spinner<'a, Message: 'a>(look: Look, phase: f32) -> Element<'a, Message> {
    let size = 14.0;
    let quarter = svg(Icon::SpinQuarter.handle())
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .rotation(Rotation::Floating(Radians(phase * std::f32::consts::TAU)))
        .style({
            let acc = look.accent.acc;
            move |_, _| svg::Style { color: Some(acc) }
        });
    // An SVG's colour is drawn opaque: the track's alpha is its opacity.
    let sel = look.t.sel;
    let track = svg(Icon::SpinTrack.handle())
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .opacity(sel.a)
        .style(move |_, _| svg::Style {
            color: Some(iced::Color { a: 1.0, ..sel }),
        });
    stack![track, quarter].into()
}

/// Where in its turn a spinner is, `elapsed_ms` after it started.
pub fn phase(elapsed_ms: u128) -> f32 {
    (elapsed_ms % TURN_MS) as f32 / TURN_MS as f32
}
