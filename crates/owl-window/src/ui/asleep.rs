//! The empty inbox's drawing (smoothness.md, section 3; the mockup's
//! `empty11SVG`, its "sleep" scene): the owl asleep on its branch under a
//! moon, drawn as the mark is, in each theme's own colours (`--e11-*`).
//!
//! An SVG written here rather than a file: its colours are the theme's,
//! and while it settles each frame draws the owl and the z's where they
//! are. At rest, one handle a theme, parsed once.

use std::fmt::Write as _;
use std::sync::OnceLock;
use std::time::Duration;

use iced::widget::svg;
use iced::{Element, Length};

use super::motion::Curve;
use crate::theme::{Look, Scheme};

/// How long it settles when the inbox empties under the eyes: the owl
/// lands, the z's rise once.
pub const SETTLE: Duration = Duration::from_secs(2);
/// Its widest, and its height for that width.
pub const WIDTH: f32 = 300.0;
const VIEW: (f32, f32) = (320.0, 240.0);
/// What it keeps clear of the column's edges, together.
pub const MARGIN: f32 = 24.0;

/// The drawing for a column `column` px wide: at most [`WIDTH`], never
/// wider than the column less [`MARGIN`], scaled whole, in whole pixels
/// (#153). `settling`: how far into [`SETTLE`] it is, from 0 to 1; `None`
/// at rest.
pub fn asleep<'a, M: 'a>(look: Look, column: f32, settling: Option<f32>) -> Element<'a, M> {
    let (width, height) = size(column);
    let handle = match settling {
        Some(at) => svg::Handle::from_memory(drawing(colours(look.scheme), at).into_bytes()),
        None => still(look.scheme),
    };
    svg(handle)
        .width(Length::Fixed(width))
        .height(Length::Fixed(height))
        .into()
}

/// Its size in a column `column` px wide.
pub fn size(column: f32) -> (f32, f32) {
    let width = (column - MARGIN).clamp(0.0, WIDTH).floor();
    (width, (width * VIEW.1 / VIEW.0).round())
}

fn still(scheme: Scheme) -> svg::Handle {
    static HANDLES: OnceLock<[svg::Handle; 2]> = OnceLock::new();
    let [light, dark] = HANDLES.get_or_init(|| {
        [Scheme::Light, Scheme::Dark]
            .map(|s| svg::Handle::from_memory(drawing(colours(s), 1.0).into_bytes()))
    });
    match scheme {
        Scheme::Light => light.clone(),
        Scheme::Dark => dark.clone(),
    }
}

/// The mockup's `--e11-*`, by theme.
struct Colours {
    ink: &'static str,
    body: &'static str,
    wing: &'static str,
    belly: &'static str,
    amber: &'static str,
    moon: &'static str,
    branch: &'static str,
    leaf: &'static str,
    star: &'static str,
}

fn colours(scheme: Scheme) -> &'static Colours {
    const LIGHT: Colours = Colours {
        ink: "#1B2133",
        body: "#3B4560",
        wing: "#2C3449",
        belly: "#EEF1F7",
        amber: "#F5B44A",
        moon: "#F6D27A",
        branch: "#7A5A3C",
        leaf: "#5FA873",
        star: "#B9C2D6",
    };
    const DARK: Colours = Colours {
        ink: "#070A12",
        body: "#56627F",
        wing: "#3E4862",
        belly: "#DDE3EE",
        amber: "#F5B44A",
        moon: "#F3C760",
        branch: "#8F6B49",
        leaf: "#6DBA82",
        star: "#6F7B96",
    };
    match scheme {
        Scheme::Light => &LIGHT,
        Scheme::Dark => &DARK,
    }
}

/// The owl's landing (`e11b`, 1.6 s, `ease-in-out` between its keys):
/// from 10 px up and tall, through squashed at 60 %, to rest. Its moves
/// and scales, `at` seconds in.
fn landing(at: f32) -> (f32, f32, f32) {
    const LENGTH: f32 = 1.6;
    const SQUASH: f32 = 0.6 * LENGTH;
    if at < SQUASH {
        let p = ease_in_out(at / SQUASH);
        (-10.0 + 10.0 * p, 0.96 + 0.08 * p, 1.04 - 0.08 * p)
    } else if at < LENGTH {
        let p = ease_in_out((at - SQUASH) / (LENGTH - SQUASH));
        (0.0, 1.04 - 0.04 * p, 0.96 + 0.04 * p)
    } else {
        (0.0, 1.0, 1.0)
    }
}

/// A z's rise (`e11z`, `ease-out`): faded in from 8 px below. The mockup
/// gives each 2 s after its delay; here 1.5 s, so the last one is still
/// at 2 s, as the spec says.
fn rising(at: f32, delay: f32) -> (f32, f32) {
    const LENGTH: f32 = 1.5;
    let p = Curve::EaseOut.at((at - delay) / LENGTH);
    (p, 8.0 * (1.0 - p))
}

/// CSS's `ease-in-out`.
fn ease_in_out(x: f32) -> f32 {
    Curve::EaseInOut.at(x)
}

/// The scene, `settled` of the way through [`SETTLE`] (1: at rest).
fn drawing(c: &Colours, settled: f32) -> String {
    let at = settled.clamp(0.0, 1.0) * SETTLE.as_secs_f32();
    let Colours {
        ink,
        body,
        wing,
        belly,
        amber,
        moon,
        branch,
        leaf,
        star,
    } = c;
    let mut s = String::with_capacity(4096);
    s.push_str(r#"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="240" viewBox="0 0 320 240">"#);
    // The moon: a disc less a disc.
    let _ = write!(
        s,
        r##"<defs><mask id="m"><rect width="320" height="240" fill="#fff"/><circle cx="84" cy="46" r="36" fill="#000"/></mask></defs><circle cx="62" cy="62" r="42" fill="{moon}" mask="url(#m)"/>"##
    );
    for (x, y, r) in [
        (122.0, 30.0, 6.0),
        (284.0, 40.0, 8.0),
        (300.0, 110.0, 5.0),
        (26.0, 140.0, 5.0),
    ] {
        let _ = write!(s, r#"<path d="{}" fill="{star}"/>"#, star_path(x, y, r));
    }
    let bough = "M8 214C84 200 196 204 312 180";
    let _ = write!(
        s,
        r#"<path d="{bough}" fill="none" stroke="{branch}" stroke-width="11" stroke-linecap="round"/><path d="{bough}" fill="none" stroke="{ink}" stroke-width="2.5" stroke-linecap="round" opacity=".35"/>"#
    );
    for (x, y, r) in [(40, 218, 18), (262, 178, -28), (290, 198, 22)] {
        let _ = write!(
            s,
            r#"<ellipse cx="{x}" cy="{y}" rx="12" ry="6" fill="{leaf}" stroke="{ink}" stroke-width="2.5" transform="rotate({r} {x} {y})"/>"#
        );
    }
    // The owl on its feet line, eyes shut; its body lands, its feet stay.
    let (dy, sx, sy) = landing(at);
    let _ = write!(
        s,
        r#"<g transform="translate(150 200) scale(1.34) rotate(-6)"><g transform="translate(0 {dy}) translate(0 6) scale({sx} {sy}) translate(0 -6)">"#
    );
    let _ = write!(
        s,
        r#"<path d="M-36 -86L-18 -68H18L36 -86V-30A36 36 0 0 1 22 2L14 6H-14L-22 2A36 36 0 0 1 -36 -30Z" fill="{body}" stroke="{ink}" stroke-width="4" stroke-linejoin="round"/><path d="M-36 -40C-44 -20 -36 -2 -20 4C-26 -10 -28 -26 -24 -40Z" fill="{wing}" stroke="{ink}" stroke-width="3.5" stroke-linejoin="round"/><path d="M36 -40C44 -20 36 -2 20 4C26 -10 28 -26 24 -40Z" fill="{wing}" stroke="{ink}" stroke-width="3.5" stroke-linejoin="round"/><ellipse cx="0" cy="-16" rx="17" ry="18" fill="{belly}" stroke="{ink}" stroke-width="3"/><path d="M-9 -22l3 3 3-3M3 -22l3 3 3-3M-3 -12l3 3 3-3M-9 -4l3 3 3-3M3 -4l3 3 3-3" fill="none" stroke="{wing}" stroke-width="2.6" stroke-linecap="round"/>"#
    );
    for cx in [-15, 15] {
        let _ = write!(
            s,
            r#"<circle cx="{cx}" cy="-46" r="13" fill="{wing}"/><path d="M{} -47q10 9 20 0" fill="none" stroke="{amber}" stroke-width="5" stroke-linecap="round"/>"#,
            cx - 10
        );
    }
    let _ = write!(
        s,
        r#"<path d="M-6 -36H6L0 -25Z" fill="{amber}" stroke="{ink}" stroke-width="3" stroke-linejoin="round"/></g><g fill="{amber}" stroke="{ink}" stroke-width="2.6" stroke-linejoin="round"><path d="M-16 2l-5 9h5l2-6 2 6h5l-4-9z"/><path d="M16 2l-5 9h5l2-6 2 6h5l-4-9z"/></g></g>"#
    );
    // The z's, rising one after the other.
    let _ = write!(
        s,
        r#"<g fill="none" stroke="{star}" stroke-width="5" stroke-linecap="round" stroke-linejoin="round">"#
    );
    for (d, delay) in [
        ("M206 96h13l-13 13h13", 0.0),
        ("M228 70h10l-10 10h10", 0.25),
        ("M246 48h8l-8 8h8", 0.5),
    ] {
        let (opacity, dy) = rising(at, delay);
        let _ = write!(
            s,
            r#"<path d="{d}" opacity="{opacity}" transform="translate(0 {dy})"/>"#
        );
    }
    s.push_str("</g></svg>");
    s
}

/// The mockup's four-pointed star around (`x`, `y`), `r` from its centre
/// to a point.
fn star_path(x: f32, y: f32, r: f32) -> String {
    let k = r * 0.3;
    format!(
        "M{x} {}L{} {}L{} {y}L{} {}L{x} {}L{} {}L{} {y}L{} {}Z",
        y - r,
        x + k,
        y - k,
        x + r,
        x + k,
        y + k,
        y + r,
        x - k,
        y + k,
        x - r,
        x - k,
        y - k
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_size_is_whole_pixels_and_never_wider_than_the_column_allows() {
        assert_eq!(size(400.0), (300.0, 225.0));
        assert_eq!(size(280.0), (256.0, 192.0));
        assert_eq!(size(250.5), (226.0, 170.0));
        assert_eq!(size(10.0), (0.0, 0.0));
    }

    #[test]
    fn at_rest_it_is_where_its_motion_ends() {
        assert_eq!(landing(SETTLE.as_secs_f32()), (0.0, 1.0, 1.0));
        assert_eq!(rising(SETTLE.as_secs_f32(), 0.5), (1.0, 0.0));
        let (opacity, dy) = rising(0.0, 0.25);
        assert_eq!((opacity, dy), (0.0, 8.0));
    }

    #[test]
    fn each_theme_draws_its_own_colours() {
        let light = drawing(colours(Scheme::Light), 1.0);
        let dark = drawing(colours(Scheme::Dark), 1.0);
        assert!(light.contains("#F6D27A") && !light.contains("#F3C760"));
        assert!(dark.contains("#F3C760") && !dark.contains("#F6D27A"));
    }
}
