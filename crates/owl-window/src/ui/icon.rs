//! The mockup's icons (its `ic` table), those the window draws so far:
//! strokes on a 24-unit grid, drawn by iced's SVG widget in the colour of
//! what holds them.

use std::sync::OnceLock;

use iced::widget::svg;
use iced::{Color, Element, Length};

/// An icon of the mockup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    Search,
    Warn,
    Info,
    Check,
    X,
    Pause,
    Shield,
    /// Opens outside: a page in the browser.
    External,
    /// A spinner's track, and its turning quarter (the mockup's `.spin`).
    SpinTrack,
    SpinQuarter,
    /// Points right: a closed fold.
    Chevron,
    /// Points down: an open fold.
    ChevronDown,
    /// The find's previous place.
    ChevronUp,
    /// A paper clip: a folded message's attachments.
    Clip,
    /// A picture: the remote images' line.
    Image,
    /// Lines: the plain text view.
    List,
    /// Out of a tray: "Le copier maintenant".
    Out,
    /// Points left: back to the list.
    ChevronLeft,
    Inbox,
    Sent,
    /// All Mail.
    Stack,
    Gear,
    Plus,
    /// Offline.
    CloudOff,
    /// An account that never tells.
    BellOff,
    Play,
    /// A box with its lid: "Ranger".
    Archive,
    /// Plus tard; a gesture waiting.
    Clock,
    /// A printer: "Imprimer" (gmail-misses.md section 4.2).
    Print,
    /// An envelope with a dot: "Non lu".
    Unread,
    /// Back along an arrow: "Annuler".
    Undo,
    /// A checkbox's tick, bold.
    Tick,
    /// An arrow back: "Répondre".
    Reply,
    /// Two arrows back: "À tous".
    ReplyAll,
    /// An arrow on: "Transférer".
    Forward,
    /// A pen: "Nouveau message", Brouillons, a draft's chip.
    Pen,
    /// Two rings linked: the format bar's "Lien".
    Link,
    /// Three dots before three lines: "Liste à puces" (the mockup's `W10I.ul`).
    Bullets,
    /// 1 2 3 before three lines: "Liste numérotée" (`W10I.ol`).
    Numbers,
    /// Two filled quotation marks: "Citation" (`W10I.q`).
    Quote,
    /// Spam (spam.md, section 2): an octagon with an exclamation mark.
    Spam,
    /// A bin with its lid: Corbeille, the place.
    Trash,
    /// An envelope crossed out (the mockup's `unsub`): "Se désabonner".
    Unsubscribe,
    /// A map's pin (the mockup's `pin`): an invitation's place.
    Pin,
    /// Two heads (the mockup's `people`): an invitation's guests.
    People,
    /// An arrow down to a line (the mockup's `dl`): a file to save.
    Download,
}

const ICONS: usize = 46;

impl Icon {
    const ALL: [Icon; ICONS] = [
        Icon::Search,
        Icon::Warn,
        Icon::Info,
        Icon::Check,
        Icon::X,
        Icon::Pause,
        Icon::Shield,
        Icon::External,
        Icon::SpinTrack,
        Icon::SpinQuarter,
        Icon::Chevron,
        Icon::ChevronDown,
        Icon::ChevronUp,
        Icon::Clip,
        Icon::Image,
        Icon::List,
        Icon::Out,
        Icon::ChevronLeft,
        Icon::Inbox,
        Icon::Sent,
        Icon::Stack,
        Icon::Gear,
        Icon::Plus,
        Icon::CloudOff,
        Icon::BellOff,
        Icon::Play,
        Icon::Archive,
        Icon::Clock,
        Icon::Print,
        Icon::Unread,
        Icon::Undo,
        Icon::Tick,
        Icon::Reply,
        Icon::ReplyAll,
        Icon::Forward,
        Icon::Pen,
        Icon::Link,
        Icon::Bullets,
        Icon::Numbers,
        Icon::Quote,
        Icon::Spam,
        Icon::Trash,
        Icon::Unsubscribe,
        Icon::Pin,
        Icon::People,
        Icon::Download,
    ];

    /// Its paths and its stroke's width, as the mockup draws it.
    fn drawing(self) -> (&'static str, f32) {
        match self {
            Icon::Search => (
                r#"<circle cx="11" cy="11" r="6.5"/><path d="M16 16l4 4"/>"#,
                1.7,
            ),
            Icon::Warn => (
                r#"<path d="M12 3.5l9.5 16.5h-19z"/><path d="M12 10v4.5M12 17.2v.3"/>"#,
                2.0,
            ),
            Icon::Info => (
                r#"<circle cx="12" cy="12" r="8.5"/><path d="M12 11v5.5M12 7.6v.4"/>"#,
                2.0,
            ),
            Icon::Check => (r#"<path d="M5 12.5l4.5 4.5L19 7.5"/>"#, 2.0),
            Icon::X => (r#"<path d="M6 6l12 12M18 6L6 18"/>"#, 2.0),
            Icon::Pause => (r#"<path d="M9 6v12M15 6v12"/>"#, 2.2),
            Icon::Spam => (
                r#"<path d="M8.4 3.5h7.2l4.9 4.9v7.2l-4.9 4.9H8.4l-4.9-4.9V8.4z"/><path d="M12 7.8v5M12 16.2v.3"/>"#,
                2.1,
            ),
            Icon::Trash => (
                r#"<path d="M4.5 6.5h15M9.5 6.5V4.9a1.4 1.4 0 0 1 1.4-1.4h2.2a1.4 1.4 0 0 1 1.4 1.4v1.6"/><path d="M6.3 6.5l.9 12.1a2 2 0 0 0 2 1.9h5.6a2 2 0 0 0 2-1.9l.9-12.1M10 10.5v6M14 10.5v6"/>"#,
                1.7,
            ),
            Icon::Pin => (
                r#"<path d="M12 21s-6.5-5.6-6.5-11a6.5 6.5 0 0 1 13 0c0 5.4-6.5 11-6.5 11z"/><circle cx="12" cy="10" r="2.3"/>"#,
                1.7,
            ),
            Icon::People => (
                r#"<circle cx="9" cy="8.5" r="3.2"/><path d="M3 19.5c.6-3.3 3-5 6-5s5.4 1.7 6 5"/><circle cx="17" cy="9.5" r="2.5"/><path d="M16.5 14.6c2.4.2 4 1.7 4.5 4.4"/>"#,
                1.7,
            ),
            Icon::Download => (
                r#"<path d="M12 4v11M7.5 10.5L12 15l4.5-4.5"/><path d="M4.5 19.5h15"/>"#,
                1.7,
            ),
            Icon::Unsubscribe => (
                r#"<rect x="3" y="5.5" width="14" height="11" rx="2"/><path d="M3.5 7l6.5 4.5L16.5 7"/><circle cx="18" cy="17" r="4"/><path d="M15.8 19.2l4.4-4.4"/>"#,
                1.7,
            ),
            Icon::Shield => (
                r#"<path d="M12 3.5l7.5 3v5.5c0 4.4-3.2 7.6-7.5 8.5-4.3-.9-7.5-4.1-7.5-8.5V6.5z"/><path d="M12 8.5v4M12 15.5v.3"/>"#,
                1.9,
            ),
            Icon::External => (
                r#"<path d="M9 5H6a1.5 1.5 0 0 0-1.5 1.5v11.5A1.5 1.5 0 0 0 6 19.5h11.5A1.5 1.5 0 0 0 19 18v-3M13 4.5h6.5V11M19 5l-8 8"/>"#,
                1.7,
            ),
            // A 14 px circle with a 2 px border: 3.4 units on this grid.
            Icon::SpinTrack => (r#"<circle cx="12" cy="12" r="10.3"/>"#, 3.4),
            Icon::SpinQuarter => (r#"<path d="M4.72 4.72A10.3 10.3 0 0 1 19.28 4.72"/>"#, 3.4),
            Icon::Chevron => (r#"<path d="M9 6l6 6-6 6"/>"#, 2.0),
            Icon::ChevronDown => (r#"<path d="M6 9l6 6 6-6"/>"#, 2.0),
            Icon::ChevronUp => (r#"<path d="M6 15l6-6 6 6"/>"#, 2.0),
            Icon::Clip => (
                r#"<path d="M19.5 11.5l-7.6 7.6a4.6 4.6 0 0 1-6.5-6.5l8-8a3.1 3.1 0 0 1 4.4 4.4l-8 8a1.5 1.5 0 0 1-2.2-2.2l7.3-7.3"/>"#,
                1.7,
            ),
            Icon::Image => (
                r#"<rect x="3.5" y="5" width="17" height="14" rx="2"/><circle cx="9" cy="10" r="1.6"/><path d="M20.5 16l-5-5-8.5 8"/>"#,
                1.7,
            ),
            Icon::List => (
                r#"<path d="M9 6.5h11M9 12h11M9 17.5h11"/><circle cx="4.8" cy="6.5" r="1"/><circle cx="4.8" cy="12" r="1"/><circle cx="4.8" cy="17.5" r="1"/>"#,
                1.7,
            ),
            Icon::Out => (
                r#"<path d="M12 15V4M8 8l4-4 4 4"/><path d="M4.5 14v4a1.5 1.5 0 0 0 1.5 1.5h12a1.5 1.5 0 0 0 1.5-1.5v-4"/>"#,
                1.7,
            ),
            Icon::ChevronLeft => (r#"<path d="M15 6l-6 6 6 6"/>"#, 2.0),
            Icon::Inbox => (
                r#"<path d="M3.5 13.5l2.6-7.2A2 2 0 0 1 8 5h8a2 2 0 0 1 1.9 1.3l2.6 7.2V18a1.5 1.5 0 0 1-1.5 1.5H5A1.5 1.5 0 0 1 3.5 18z"/><path d="M3.5 13.5h4.5l1.5 2.5h5l1.5-2.5h4.5"/>"#,
                1.7,
            ),
            Icon::Sent => (
                r#"<path d="M20.5 3.5L10 14M20.5 3.5l-6.5 17-4-6.5-6.5-4z"/>"#,
                1.7,
            ),
            Icon::Stack => (
                r#"<path d="M12 4l8.5 4.5L12 13 3.5 8.5z"/><path d="M3.5 12.5L12 17l8.5-4.5M3.5 16.5L12 21l8.5-4.5"/>"#,
                1.7,
            ),
            Icon::Gear => (
                r#"<circle cx="12" cy="12" r="3"/><path d="M12 2.8v2.4M12 18.8v2.4M2.8 12h2.4M18.8 12h2.4M5.5 5.5l1.7 1.7M16.8 16.8l1.7 1.7M5.5 18.5l1.7-1.7M16.8 7.2l1.7-1.7"/><circle cx="12" cy="12" r="6.2"/>"#,
                1.7,
            ),
            Icon::Plus => (r#"<path d="M12 5v14M5 12h14"/>"#, 2.0),
            Icon::CloudOff => (
                r#"<path d="M7 18.5h10.5a3.5 3.5 0 0 0 1-6.85M15.5 7.2A5.5 5.5 0 0 0 6.6 10 4.3 4.3 0 0 0 7 18.5M4 4l16 16"/>"#,
                1.7,
            ),
            Icon::BellOff => (
                r#"<path d="M6.5 16.5h11l-1.5-2.2V10a4 4 0 0 0-6.6-3M6.5 9.5v4.8L5 16.5M10 19.5a2 2 0 0 0 4 0M4 4l16 16"/>"#,
                1.7,
            ),
            Icon::Play => (r#"<path d="M8 5.5l11 6.5-11 6.5z"/>"#, 1.7),
            Icon::Archive => (
                r#"<rect x="3.5" y="4.5" width="17" height="4" rx="1"/><path d="M5 8.5v9a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2v-9M10 12.5h4"/>"#,
                1.7,
            ),
            Icon::Print => (
                r#"<path d="M7 9V3.5h10V9"/><rect x="3.5" y="9" width="17" height="8" rx="2"/><path d="M7 14.5h10v6H7z"/>"#,
                1.7,
            ),
            Icon::Clock => (
                r#"<circle cx="12" cy="12.5" r="7.5"/><path d="M12 8.5v4.2l2.8 1.8"/>"#,
                1.7,
            ),
            Icon::Unread => (
                r#"<rect x="3" y="5.5" width="15" height="13" rx="2.5"/><path d="M4 7.5l7 5 7-5"/><circle cx="19.5" cy="5.5" r="2.5" fill="black"/>"#,
                1.7,
            ),
            Icon::Undo => (
                r#"<path d="M9 14L4.5 9.5 9 5"/><path d="M5 9.5h9.5a5 5 0 0 1 0 10H11"/>"#,
                1.7,
            ),
            // The mockup's `.cbx` tick: 2 px at 14 px.
            Icon::Tick => (r#"<path d="M6.5 12.5l3.5 3.5 7.5-7.5"/>"#, 3.4),
            Icon::Reply => (
                r#"<path d="M9.5 7L4.5 12l5 5"/><path d="M5 12h9a5.5 5.5 0 0 1 5.5 5.5V19"/>"#,
                1.7,
            ),
            Icon::ReplyAll => (
                r#"<path d="M11 7l-5 5 5 5"/><path d="M7 7l-5 5 5 5"/><path d="M7 12h7.5A5.5 5.5 0 0 1 20 17.5V19"/>"#,
                1.7,
            ),
            Icon::Forward => (
                r#"<path d="M14.5 7l5 5-5 5"/><path d="M19 12h-9a5.5 5.5 0 0 0-5.5 5.5V19"/>"#,
                1.7,
            ),
            Icon::Pen => (
                r#"<path d="M4 20l1-4.5L15.5 5a2.1 2.1 0 0 1 3 3L8 18.5z"/><path d="M13.5 7l3 3"/>"#,
                1.7,
            ),
            Icon::Link => (
                r#"<path d="M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1"/>"#,
                1.7,
            ),
            Icon::Bullets => (
                r#"<circle cx="5" cy="7" r="1.3" fill="black"/><circle cx="5" cy="12" r="1.3" fill="black"/><circle cx="5" cy="17" r="1.3" fill="black"/><path d="M10 7h10M10 12h10M10 17h10"/>"#,
                2.2,
            ),
            // The mockup's digits are text; drawn here as strokes, since
            // the SVG renderer is given no font.
            Icon::Numbers => (
                r#"<path d="M10 7h10M10 12h10M10 17h10"/><path stroke-width="1.5" d="M3.2 5.3L4.8 4.2V9.2M2.9 10.6a1.6 1.5 0 0 1 3.1.3c0 1.2-3.1 2.2-3.1 3.3h3.2M2.9 14.5h3l-1.7 1.9a1.5 1.4 0 1 1-1.4 2.4"/>"#,
                2.2,
            ),
            Icon::Quote => (
                r#"<path fill="black" stroke="none" d="M4 17.5V13c0-4 2-6.5 5.5-7.5l.7 1.6C8.3 8 7.4 9.4 7.3 11H10v6.5zm9.5 0V13c0-4 2-6.5 5.5-7.5l.7 1.6c-1.9.9-2.8 2.3-2.9 3.9h2.7v6.5z"/>"#,
                1.7,
            ),
        }
    }

    /// Its SVG, parsed once.
    pub(crate) fn handle(self) -> svg::Handle {
        static HANDLES: OnceLock<Vec<svg::Handle>> = OnceLock::new();
        let handles = HANDLES.get_or_init(|| {
            Icon::ALL
                .iter()
                .map(|icon| {
                    let (paths, stroke) = icon.drawing();
                    let svg = format!(
                        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="{stroke}" stroke-linecap="round" stroke-linejoin="round">{paths}</svg>"#
                    );
                    svg::Handle::from_memory(svg.into_bytes())
                })
                .collect()
        });
        let at = Icon::ALL.iter().position(|i| *i == self).unwrap_or(0);
        handles[at].clone()
    }
}

/// `icon` at `size` px, rounded to a whole pixel, in `color`.
///
/// Rounded because wgpu, at scale 1, drew nothing for an icon between two
/// pixels: the sidebar's "+" at 22 × 0.55 = 12.1 px was missing in the
/// real window while tiny-skia's screenshots showed it (#153).
pub fn icon<'a, Message: 'a>(icon: Icon, size: f32, color: Color) -> Element<'a, Message> {
    let size = size.round();
    svg(icon.handle())
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_, _| svg::Style { color: Some(color) })
        .into()
}

/// The owl's drawings (smoothness.md, section 7): each small size its own,
/// on its own pixel grid, then the big one, from 48 px.
const OWLS: [(f32, &[u8]); 5] = [
    (16.0, include_bytes!("../../../../mockups/icons/owl-16.svg")),
    (22.0, include_bytes!("../../../../mockups/icons/owl-22.svg")),
    (24.0, include_bytes!("../../../../mockups/icons/owl-24.svg")),
    (32.0, include_bytes!("../../../../mockups/icons/owl-32.svg")),
    (48.0, include_bytes!("../../../../mockups/icons/owl.svg")),
];

/// The owl at `size` px, rounded as [`icon`] is, in its own colours on its
/// navy tile: from 48 px the big drawing; below, the nearest size's,
/// scaled; never the big one reduced.
pub fn owl<'a, Message: 'a>(size: f32) -> Element<'a, Message> {
    static HANDLES: OnceLock<Vec<svg::Handle>> = OnceLock::new();
    let handles = HANDLES.get_or_init(|| {
        OWLS.iter()
            .map(|(_, bytes)| svg::Handle::from_memory(*bytes))
            .collect()
    });
    let size = size.round();
    let big = OWLS.len() - 1;
    let at = if size >= OWLS[big].0 {
        big
    } else {
        (0..big)
            .min_by(|&a, &b| {
                (OWLS[a].0 - size)
                    .abs()
                    .total_cmp(&(OWLS[b].0 - size).abs())
            })
            .unwrap_or(0)
    };
    svg(handles[at].clone())
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .into()
}
