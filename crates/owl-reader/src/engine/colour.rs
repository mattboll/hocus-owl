//! Colours as the reader reads and rewrites them (section 6, "Colours";
//! CONT-59): what a CSS value names, the contrast of two colours (WCAG's
//! ratio), their OKLCH form, and the dark theme's rule for a text mail:
//! each colour keeps, on the theme's background, the contrast it had on
//! white, its hue kept; a grey takes the theme's tint.

use std::ops::Range;

use cssparser::{Parser, Token};

/// An sRGB colour, each channel and its alpha from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

/// What one colour of a CSS value is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Found {
    Colour(Rgba),
    /// `currentcolor`: the text's, whatever it becomes.
    Current,
    /// A colour we do not read (`oklch()`, `color-mix()`…): left as written.
    Unknown,
}

/// A colour in a CSS value: where it is written, and what it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub at: Range<usize>,
    pub found: Found,
}

pub const WHITE: Rgba = Rgba::rgb8(0xff, 0xff, 0xff);

/// The OKLCH chroma under which a colour is a grey: it takes the theme's
/// tint instead of its own.
const GREY_CHROMA: f32 = 0.02;

impl Rgba {
    pub const fn rgb8(r: u8, g: u8, b: u8) -> Rgba {
        Rgba {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: 1.0,
        }
    }

    /// As drawn on white: opaque.
    pub fn over_white(self) -> Rgba {
        let k = self.a.clamp(0.0, 1.0);
        let mix = |c: f32| c * k + (1.0 - k);
        Rgba {
            r: mix(self.r),
            g: mix(self.g),
            b: mix(self.b),
            a: 1.0,
        }
    }

    /// Nothing is drawn.
    pub fn is_transparent(self) -> bool {
        self.a <= 0.5 / 255.0
    }

    /// White as it shows on white: the default, written out.
    pub fn is_white(self) -> bool {
        let w = self.over_white();
        [w.r, w.g, w.b].iter().all(|c| *c >= 254.5 / 255.0)
    }

    /// `#rrggbb`, or `rgba()` when it is not opaque.
    pub fn css(self) -> String {
        let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
        let (r, g, b) = (byte(self.r), byte(self.g), byte(self.b));
        if self.a >= 1.0 - 0.5 / 255.0 {
            format!("#{r:02x}{g:02x}{b:02x}")
        } else {
            format!("rgba({r},{g},{b},{:.3})", self.a.clamp(0.0, 1.0))
        }
    }

    /// WCAG's relative luminance, of the colour as drawn on white.
    pub fn luminance(self) -> f32 {
        let c = self.over_white();
        0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
    }
}

fn linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn gamma(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// WCAG's contrast ratio, from 1 (none) to 21 (black on white).
pub fn contrast(a: Rgba, b: Rgba) -> f32 {
    let (la, lb) = (a.luminance(), b.luminance());
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// OKLCH: lightness from 0 to 1, chroma, hue in radians.
#[derive(Clone, Copy, Debug)]
struct Lch {
    l: f32,
    c: f32,
    h: f32,
}

/// Björn Ottosson's OKLab, from the published matrices.
fn oklch(c: Rgba) -> Lch {
    let (r, g, b) = (linear(c.r), linear(c.g), linear(c.b));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    let lab_l = 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s;
    let lab_a = 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s;
    let lab_b = 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s;
    Lch {
        l: lab_l,
        c: lab_a.hypot(lab_b),
        h: lab_b.atan2(lab_a),
    }
}

/// Linear sRGB from OKLCH, unclamped: out of gamut when a channel leaves
/// 0..1.
fn linear_of(lch: Lch) -> [f32; 3] {
    let (a, b) = (lch.c * lch.h.cos(), lch.c * lch.h.sin());
    let l = (lch.l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (lch.l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s = (lch.l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s,
        -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ]
}

/// The colour at `lch`, its chroma lowered until sRGB holds it.
fn from_oklch(lch: Lch) -> Rgba {
    let inside = |rgb: [f32; 3]| rgb.iter().all(|c| (-1e-4..=1.0 + 1e-4).contains(c));
    let mut rgb = linear_of(lch);
    if !inside(rgb) {
        let (mut lo, mut hi) = (0.0, lch.c);
        for _ in 0..16 {
            let mid = (lo + hi) / 2.0;
            if inside(linear_of(Lch { c: mid, ..lch })) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        rgb = linear_of(Lch { c: lo, ..lch });
    }
    let channel = |c: f32| gamma(c.clamp(0.0, 1.0));
    Rgba {
        r: channel(rgb[0]),
        g: channel(rgb[1]),
        b: channel(rgb[2]),
        a: 1.0,
    }
}

/// `colour` for a page whose background is `background`, drawn in
/// `text`: the contrast it had on white kept, the text's at most; its
/// OKLCH lightness moved, its hue and chroma kept (sRGB's gamut allowing);
/// a grey takes the theme's tint, its text's hue and chroma. What did not
/// stand out from white at all is not drawn: the background shows.
pub fn keep_contrast(colour: Rgba, background: Rgba, text: Rgba) -> Rgba {
    let colour = colour.over_white();
    let wanted = contrast(colour, WHITE);
    if wanted >= contrast(text, background) - 1e-3 {
        return text;
    }
    if wanted <= 1.0 + 1e-4 {
        return Rgba {
            a: 0.0,
            ..background
        };
    }
    let target = wanted * (background.luminance() + 0.05) - 0.05;
    let own = oklch(colour);
    let tint = if own.c < GREY_CHROMA {
        oklch(text)
    } else {
        own
    };
    let at = |l: f32| -> Rgba {
        from_oklch(Lch {
            l,
            c: tint.c,
            h: tint.h,
        })
    };
    let (mut lo, mut hi) = (oklch(background).l, 1.0);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if at(mid).luminance() < target {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    at((lo + hi) / 2.0)
}

/// A colour attribute's value (`bgcolor`, `color`, the body's `text`):
/// what CSS reads, and a hash without its `#` as browsers still take it.
pub fn attribute(value: &str) -> Option<Rgba> {
    let value = value.trim();
    let bare = value.len() == 6 || value.len() == 3;
    if bare && value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return hash(value);
    }
    match spots(value).as_slice() {
        [
            Spot {
                found: Found::Colour(c),
                ..
            },
        ] => Some(*c),
        _ => None,
    }
}

fn hash(value: &str) -> Option<Rgba> {
    let (r, g, b, a) = cssparser::color::parse_hash_color(value.as_bytes()).ok()?;
    Some(Rgba {
        a,
        ..Rgba::rgb8(r, g, b)
    })
}

/// The colours a CSS value holds, where each is written: in a shorthand
/// (`border: 1px solid #ccc`), in a gradient, alone.
pub fn spots(value: &str) -> Vec<Spot> {
    let mut parser = Parser::new(value);
    let mut out = Vec::new();
    scan(&mut parser, &mut out);
    out
}

fn scan(p: &mut Parser, out: &mut Vec<Spot>) {
    loop {
        let start = p.position().byte_index();
        let found = match p.next_including_whitespace_and_comments() {
            Err(_) => return,
            Ok(Token::Hash(v) | Token::IDHash(v)) => hash(v).map(Found::Colour),
            Ok(Token::Ident(name)) => named(&name.to_ascii_lowercase()),
            Ok(Token::Function(name)) => {
                let name = name.to_ascii_lowercase();
                match name.as_str() {
                    "rgb" | "rgba" | "hsl" | "hsla" => {
                        let rgb = name.starts_with("rgb");
                        let parsed = p
                            .parse_nested_block(|p| Ok::<_, cssparser::ParseError<()>>(numbers(p)))
                            .ok()
                            .and_then(|n| if rgb { from_rgb(&n) } else { from_hsl(&n) });
                        Some(parsed.map_or(Found::Unknown, Found::Colour))
                    }
                    "hwb" | "lab" | "lch" | "oklab" | "oklch" | "color" | "color-mix"
                    | "light-dark" => {
                        let _ = p.parse_nested_block(|p| {
                            while p.next().is_ok() {}
                            Ok::<(), cssparser::ParseError<()>>(())
                        });
                        Some(Found::Unknown)
                    }
                    // A gradient's colours, a `calc()`'s nothing.
                    _ => {
                        let _ = p.parse_nested_block(|p| {
                            scan(p, out);
                            Ok::<(), cssparser::ParseError<()>>(())
                        });
                        None
                    }
                }
            }
            Ok(Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock) => {
                let _ = p.parse_nested_block(|p| {
                    scan(p, out);
                    Ok::<(), cssparser::ParseError<()>>(())
                });
                None
            }
            Ok(_) => None,
        };
        if let Some(found) = found {
            out.push(Spot {
                at: start..p.position().byte_index(),
                found,
            });
        }
    }
}

/// A name that is a colour: CSS's named colours, `transparent`, and the
/// system's as they show on a light page.
fn named(name: &str) -> Option<Found> {
    match name {
        "transparent" => Some(Found::Colour(Rgba {
            a: 0.0,
            ..Rgba::rgb8(0, 0, 0)
        })),
        "currentcolor" => Some(Found::Current),
        "canvastext" | "windowtext" | "buttontext" | "captiontext" | "infotext" | "menutext"
        | "fieldtext" => Some(Found::Colour(Rgba::rgb8(0, 0, 0))),
        "canvas" | "window" | "field" => Some(Found::Colour(WHITE)),
        "graytext" => Some(Found::Colour(Rgba::rgb8(0x80, 0x80, 0x80))),
        "linktext" => Some(Found::Colour(Rgba::rgb8(0, 0, 0xee))),
        _ => cssparser::color::parse_named_color(name)
            .ok()
            .map(|(r, g, b)| Found::Colour(Rgba::rgb8(r, g, b))),
    }
}

/// A number of a colour function: a plain number, a percentage (0 to 1),
/// an angle in degrees.
#[derive(Clone, Copy)]
enum Number {
    Plain(f32),
    Percent(f32),
    Degrees(f32),
}

fn numbers(p: &mut Parser) -> Vec<Number> {
    let mut out = Vec::new();
    while let Ok(token) = p.next() {
        let n = match token {
            Token::Number { value, .. } => Number::Plain(*value),
            Token::Percentage { unit_value, .. } => Number::Percent(*unit_value),
            Token::Dimension { value, unit, .. } => {
                let k = match unit.to_ascii_lowercase().as_str() {
                    "deg" => 1.0,
                    "grad" => 0.9,
                    "rad" => 180.0 / std::f32::consts::PI,
                    "turn" => 360.0,
                    _ => return Vec::new(),
                };
                Number::Degrees(*value * k)
            }
            Token::Comma | Token::Delim('/') => continue,
            _ => return Vec::new(),
        };
        out.push(n);
    }
    out
}

fn alpha(n: Option<&Number>) -> Option<f32> {
    match n {
        None => Some(1.0),
        Some(Number::Plain(v) | Number::Percent(v)) => Some(v.clamp(0.0, 1.0)),
        Some(Number::Degrees(_)) => None,
    }
}

fn from_rgb(n: &[Number]) -> Option<Rgba> {
    if !(3..=4).contains(&n.len()) {
        return None;
    }
    let channel = |n: &Number| match n {
        Number::Plain(v) => Some((v / 255.0).clamp(0.0, 1.0)),
        Number::Percent(v) => Some(v.clamp(0.0, 1.0)),
        Number::Degrees(_) => None,
    };
    Some(Rgba {
        r: channel(&n[0])?,
        g: channel(&n[1])?,
        b: channel(&n[2])?,
        a: alpha(n.get(3))?,
    })
}

fn from_hsl(n: &[Number]) -> Option<Rgba> {
    if !(3..=4).contains(&n.len()) {
        return None;
    }
    let hue = match n[0] {
        Number::Plain(v) | Number::Degrees(v) => v.rem_euclid(360.0) / 360.0,
        Number::Percent(_) => return None,
    };
    let unit = |n: &Number| match n {
        Number::Percent(v) => Some(v.clamp(0.0, 1.0)),
        Number::Plain(v) => Some((v / 100.0).clamp(0.0, 1.0)),
        Number::Degrees(_) => None,
    };
    let (s, l) = (unit(&n[1])?, unit(&n[2])?);
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let channel = |t: f32| {
        let t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    Some(Rgba {
        r: channel(hue + 1.0 / 3.0),
        g: channel(hue),
        b: channel(hue - 1.0 / 3.0),
        a: alpha(n.get(3))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DARK: Rgba = Rgba::rgb8(0x18, 0x1d, 0x2b);
    const TEXT: Rgba = Rgba::rgb8(0xe7, 0xe9, 0xf0);

    fn colour(css: &str) -> Rgba {
        attribute(css).unwrap_or_else(|| panic!("{css}"))
    }

    #[test]
    fn values_are_read_where_they_are_written() {
        let v = "1px solid rgb(204, 204, 204)";
        let s = spots(v);
        assert_eq!(s.len(), 1);
        assert_eq!(&v[s[0].at.clone()], "rgb(204, 204, 204)");
        assert_eq!(s[0].found, Found::Colour(Rgba::rgb8(204, 204, 204)));
        for white in [
            "white",
            "#fff",
            "#FFFFFF",
            "rgb(255,255,255)",
            "hsl(0 0% 100%)",
        ] {
            assert!(colour(white).is_white(), "{white}");
        }
        for clear in ["transparent", "rgba(0,0,0,0)", "#0000"] {
            assert!(colour(clear).is_transparent(), "{clear}");
        }
        assert_eq!(colour("ffffff"), WHITE);
        assert_eq!(spots("none").len(), 0);
        assert_eq!(spots("oklch(70% 0.1 200)")[0].found, Found::Unknown);
        let gradient = spots("linear-gradient(#000, #f4f4f4)");
        assert_eq!(gradient.len(), 2);
        assert_eq!(colour("windowtext"), Rgba::rgb8(0, 0, 0));
    }

    #[test]
    fn a_colour_keeps_on_the_dark_page_the_contrast_it_had_on_white() {
        let cap = contrast(TEXT, DARK);
        assert!((cap - 13.9).abs() < 0.1, "{cap}");
        // Black, windowtext and Gmail's #222 are the theme's text.
        for black in ["#000", "windowtext", "#222"] {
            assert_eq!(keep_contrast(colour(black), DARK, TEXT), TEXT, "{black}");
        }
        // Outlook's blue: 9.1, and still blue.
        let navy = keep_contrast(colour("#1F497D"), DARK, TEXT);
        assert!((contrast(navy, DARK) - 9.1).abs() < 0.1, "{navy:?}");
        assert!(navy.b > navy.r && navy.b > navy.g, "{navy:?}");
        // A signature's grey stays muted; Gmail's quote bar a faint line.
        let grey = keep_contrast(colour("#888"), DARK, TEXT);
        assert!((contrast(grey, DARK) - 3.5).abs() < 0.1, "{grey:?}");
        let bar = keep_contrast(colour("#ccc"), DARK, TEXT);
        assert!((contrast(bar, DARK) - 1.6).abs() < 0.05, "{bar:?}");
        // A red stays red.
        let red = keep_contrast(colour("#C0392B"), DARK, TEXT);
        assert!(red.r > 2.0 * red.g && red.r > 2.0 * red.b, "{red:?}");
        // White on white: nothing drawn, the page shows.
        assert!(keep_contrast(WHITE, DARK, TEXT).is_transparent());
    }

    /// The mockup's scenario 35 draws Camille's mail with these.
    #[test]
    fn the_mockups_colours() {
        for (authored, drawn) in [
            ("#C0392B", "#f16755"),
            ("#1F497D", "#93c2fe"),
            ("#6B6B6B", "#8f9197"),
            ("#1155CC", "#6da1ff"),
            ("#CCCCCC", "#3e3f45"),
        ] {
            assert_eq!(
                keep_contrast(colour(authored), DARK, TEXT).css(),
                drawn,
                "{authored}"
            );
        }
    }
}
