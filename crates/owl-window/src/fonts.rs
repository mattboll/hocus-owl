//! The bundled fonts (SIL OFL 1.1, with their notices; window-reading.md,
//! section 3), the weights the window draws only: Manrope the interface,
//! Unbounded counts, Literata subjects and plain text the reader could
//! not draw. Manrope Regular and Bold, and Literata, are the reader's own
//! bytes.

use std::borrow::Cow;

use iced::Font;
use iced::font::{Family, Weight};

const MANROPE_SEMIBOLD_TTF: &[u8] = include_bytes!("../fonts/Manrope-SemiBold.ttf");
const MANROPE_EXTRABOLD_TTF: &[u8] = include_bytes!("../fonts/Manrope-ExtraBold.ttf");
const UNBOUNDED_MEDIUM_TTF: &[u8] = include_bytes!("../fonts/Unbounded-Medium.ttf");

const fn face(family: &'static str, weight: Weight) -> Font {
    Font {
        family: Family::Name(family),
        weight,
        ..Font::DEFAULT
    }
}

/// The interface's, the window's default (400).
pub const MANROPE: Font = face("Manrope", Weight::Normal);
/// Buttons' and segments' labels, a row's sender (600).
pub const MANROPE_SEMIBOLD: Font = face("Manrope", Weight::Semibold);
/// Titles of banners, chips, keys (700).
pub const MANROPE_BOLD: Font = face("Manrope", Weight::Bold);
/// Avatars' initials, a sheet's title, an unread sender (800).
pub const MANROPE_EXTRABOLD: Font = face("Manrope", Weight::ExtraBold);
/// Counts (500).
pub const UNBOUNDED: Font = face("Unbounded", Weight::Medium);
/// A conversation's subject, a mail's text (400).
pub const LITERATA: Font = face("Literata", Weight::Normal);

/// Every face's bytes, to load before the first frame.
pub fn all() -> Vec<Cow<'static, [u8]>> {
    [
        owl_reader::fonts::MANROPE_REGULAR,
        MANROPE_SEMIBOLD_TTF,
        owl_reader::fonts::MANROPE_BOLD,
        MANROPE_EXTRABOLD_TTF,
        UNBOUNDED_MEDIUM_TTF,
        owl_reader::fonts::LITERATA_REGULAR,
    ]
    .into_iter()
    .map(Cow::Borrowed)
    .collect()
}
