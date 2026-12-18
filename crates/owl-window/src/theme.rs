//! The mockup's tokens as constants (window-reading.md, section 3), light
//! and dark, and the account's accent: its colour, and a text variant of
//! it that reads at 4.5:1 on what it is drawn on.

use iced::Color;
use owl_config::{Appearance, Colour};

/// Light or dark: the user's choice ("Apparence"), else the desktop's,
/// through the Settings portal; light when the desktop says neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Scheme {
    #[default]
    Light,
    Dark,
}

impl Scheme {
    /// What `appearance` makes of a window on a desktop that says
    /// `desktop`.
    pub fn chosen(appearance: Appearance, desktop: Scheme) -> Scheme {
        match appearance {
            Appearance::Desktop => desktop,
            Appearance::Light => Scheme::Light,
            Appearance::Dark => Scheme::Dark,
        }
    }

    /// The reader's theme for this scheme: the mail is drawn as the
    /// window is.
    pub fn reader(self) -> owl_reader::Theme {
        match self {
            Scheme::Light => owl_reader::Theme::Light,
            Scheme::Dark => owl_reader::Theme::Dark,
        }
    }
}

/// The mockup's tokens (`:root` and `[data-theme="dark"]`), by their CSS
/// names: what every component is drawn with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tokens {
    pub text: Color,
    pub text2: Color,
    pub dim: Color,
    pub faint: Color,
    pub win: Color,
    pub side: Color,
    pub paper: Color,
    pub card: Color,
    pub rim: Color,
    pub div: Color,
    pub ctl: Color,
    pub ctlrim: Color,
    pub menu: Color,
    pub hover: Color,
    pub sel: Color,
    pub soft: Color,
    pub seg: Color,
    pub segon: Color,
    pub swoff: Color,
    pub shadow: Color,
    pub toast: Color,
    pub toast_text: Color,
    pub wait: Color,
    pub wait_t: Color,
    pub wait_bg: Color,
    pub stuck: Color,
    pub stuck_t: Color,
    pub stuck_bg: Color,
    pub back: Color,
    pub back_t: Color,
    pub back_bg: Color,
    pub you: Color,
    pub you_t: Color,
    pub you_bg: Color,
    /// Text on an accent: avatars' initials, a primary button's label.
    pub on_acc: Color,
    pub mail_paper: Color,
    pub mail_text: Color,
    /// The red of an important mail: its dot, its count.
    pub important: Color,
    /// Behind a sheet.
    pub backdrop: Color,
}

const fn rgb(hex: u32) -> Color {
    Color::from_rgb8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const fn rgba(hex: u32, alpha: f32) -> Color {
    Color::from_rgba8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8, alpha)
}

/// The mockup's light tokens.
pub const LIGHT: Tokens = Tokens {
    text: rgb(0x141926),
    text2: rgb(0x2A3142),
    dim: rgb(0x4A5466),
    faint: rgb(0x5C6678),
    win: rgb(0xF5F6F9),
    side: rgb(0xE9ECF2),
    paper: rgb(0xFFFFFF),
    card: rgb(0xFFFFFF),
    rim: rgba(0x141926, 0.09),
    div: rgba(0x141926, 0.08),
    ctl: rgb(0xFFFFFF),
    ctlrim: rgba(0x141926, 0.16),
    menu: rgb(0xFFFFFF),
    hover: rgba(0x141926, 0.07),
    sel: rgba(0x141926, 0.10),
    soft: rgba(0x141926, 0.05),
    seg: rgba(0x141926, 0.06),
    segon: rgb(0xFFFFFF),
    swoff: rgba(0x141926, 0.22),
    shadow: rgba(0x141926, 0.16),
    toast: rgb(0x262C3C),
    toast_text: rgb(0xEEF1F6),
    wait: rgb(0xF5B44A),
    wait_t: rgb(0x8F5E0A),
    wait_bg: rgba(0xF5B44A, 0.20),
    stuck: rgb(0xF2945B),
    stuck_t: rgb(0xA84A14),
    stuck_bg: rgba(0xF2945B, 0.16),
    back: rgb(0x6CC287),
    back_t: rgb(0x2E7D4A),
    back_bg: rgba(0x6CC287, 0.18),
    you: rgb(0x9B84F0),
    you_t: rgb(0x5B45B8),
    you_bg: rgba(0x9B84F0, 0.15),
    on_acc: rgb(0x0B1020),
    mail_paper: rgb(0xFFFFFF),
    mail_text: rgb(0x1F2430),
    important: rgb(0xEF5B5B),
    backdrop: rgba(0x080B14, 0.42),
};

/// The mockup's dark tokens.
pub const DARK: Tokens = Tokens {
    text: rgb(0xEEF1F6),
    text2: rgb(0xD5DBE5),
    dim: rgb(0xA9B2C2),
    faint: rgb(0x8C96A8),
    win: rgb(0x141926),
    side: rgb(0x0F131C),
    paper: rgb(0x181D2B),
    card: rgba(0xFFFFFF, 0.035),
    rim: rgba(0xFFFFFF, 0.07),
    div: rgba(0xFFFFFF, 0.06),
    ctl: rgba(0xFFFFFF, 0.06),
    ctlrim: rgba(0xFFFFFF, 0.12),
    menu: rgb(0x1F2534),
    hover: rgba(0xFFFFFF, 0.055),
    sel: rgba(0xFFFFFF, 0.08),
    soft: rgba(0xFFFFFF, 0.04),
    seg: rgba(0xFFFFFF, 0.05),
    segon: rgba(0xFFFFFF, 0.13),
    swoff: rgba(0xFFFFFF, 0.18),
    shadow: rgba(0x000000, 0.42),
    toast: rgb(0x262C3C),
    toast_text: rgb(0xEEF1F6),
    wait: rgb(0xF5B44A),
    wait_t: rgb(0xF5B44A),
    wait_bg: rgba(0xF5B44A, 0.13),
    stuck: rgb(0xF2945B),
    stuck_t: rgb(0xF7B98A),
    stuck_bg: rgba(0xE5793F, 0.16),
    back: rgb(0x6CC287),
    back_t: rgb(0x7EE0A0),
    back_bg: rgba(0x6CC287, 0.13),
    you: rgb(0x9B84F0),
    you_t: rgb(0xC3B4FF),
    you_bg: rgba(0x9B84F0, 0.16),
    on_acc: rgb(0x0B1020),
    mail_paper: rgb(0xF7F7F5),
    mail_text: rgb(0x1F2430),
    important: rgb(0xEF5B5B),
    backdrop: rgba(0x080B14, 0.42),
};

impl Scheme {
    pub fn tokens(self) -> &'static Tokens {
        match self {
            Scheme::Light => &LIGHT,
            Scheme::Dark => &DARK,
        }
    }
}

/// The contrast a text variant reads at, at least (WCAG's AA for text).
pub const READABLE: f32 = 4.5;

/// The window's colour: the account's, or the mockup's grey with no
/// account.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Accent {
    /// The account's colour: the owl's tile, a primary button, the
    /// selected row's bar.
    pub acc: Color,
    /// Its text variant: links, the account's name, counts.
    pub text: Color,
    /// A wash of it: the open row, a pressed tool, a checked card.
    pub bg: Color,
    /// Its line: the header's underline, a hovered field.
    pub line: Color,
}

/// No account: the mockup's `data-acct="none"`.
const NONE: Color = rgb(0x8C96A8);

impl Accent {
    /// The accent of `colour` on `scheme`.
    pub fn of(colour: Color, scheme: Scheme) -> Accent {
        let tokens = scheme.tokens();
        let bg = Color { a: 0.15, ..colour };
        Accent {
            acc: colour,
            text: readable(colour, &backgrounds(tokens, bg), scheme),
            bg,
            line: Color { a: 0.7, ..colour },
        }
    }

    /// The accent of an account's colour, as the configuration keeps it.
    pub fn of_colour(colour: &Colour, scheme: Scheme) -> Accent {
        Accent::of(parse(colour.as_str()).unwrap_or(NONE), scheme)
    }

    /// No account to show.
    pub fn none(scheme: Scheme) -> Accent {
        let tokens = scheme.tokens();
        Accent {
            acc: NONE,
            text: tokens.dim,
            bg: tokens.sel,
            line: tokens.ctlrim,
        }
    }
}

/// What an accent's text is drawn on: the window, the reader's paper, the
/// sidebar, and the accent's own wash over the window.
fn backgrounds(tokens: &Tokens, wash: Color) -> [Color; 4] {
    [
        tokens.win,
        tokens.paper,
        tokens.side,
        over(wash, tokens.win),
    ]
}

/// `colour`, darkened (light scheme) or lightened (dark) along its
/// lightness, hue and saturation kept, until it reads at [`READABLE`] on
/// each of `on`.
fn readable(colour: Color, on: &[Color], scheme: Scheme) -> Color {
    let reads = |c: Color| on.iter().all(|b| c.relative_contrast(*b) >= READABLE);
    if reads(colour) {
        return colour;
    }
    let (h, s, l) = hsl(colour);
    let step = match scheme {
        Scheme::Light => -0.01,
        Scheme::Dark => 0.01,
    };
    let mut lightness = l;
    for _ in 0..100 {
        lightness = (lightness + step).clamp(0.0, 1.0);
        let candidate = from_hsl(h, s, lightness);
        if reads(candidate) || lightness <= 0.0 || lightness >= 1.0 {
            return candidate;
        }
    }
    from_hsl(h, s, lightness)
}

/// `top` laid over an opaque `under`, as the screen shows it.
pub fn over(top: Color, under: Color) -> Color {
    let a = top.a;
    Color::from_rgb(
        top.r * a + under.r * (1.0 - a),
        top.g * a + under.g * (1.0 - a),
        top.b * a + under.b * (1.0 - a),
    )
}

/// `#rrggbb`.
pub fn parse(hex: &str) -> Option<Color> {
    let digits = hex.strip_prefix('#')?;
    if digits.len() != 6 {
        return None;
    }
    let value = u32::from_str_radix(digits, 16).ok()?;
    Some(rgb(value))
}

/// The marks a list's line takes from its account (opening.md, section
/// 6.4.2): the unread's rail and its fade, the open row's band and its
/// edges, a checked row's ring.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Marks {
    /// The unread's rail (`--edge`): the account's text colour in the
    /// light, its own colour in the dark.
    pub edge: Color,
    /// The fade from the rail (`--wash`): 15 % of the edge, 17 % in the
    /// dark.
    pub wash: Color,
    /// The open row's band (`--band`), opaque: 19 % of the edge over
    /// white, 30 % of the account's colour over the window in the dark,
    /// mixed in Oklab.
    pub band: Color,
    /// The band's edges, and the list's edge while a row is open
    /// (`--brim`): 60 % of the edge.
    pub brim: Color,
    /// A checked row's ring (`--ring`): the account's text colour.
    pub ring: Color,
}

impl Look {
    pub fn marks(&self) -> Marks {
        let solid = |c: Color| Color { a: 1.0, ..c };
        let (edge, wash, band) = match self.scheme {
            Scheme::Light => {
                let edge = solid(self.accent.text);
                (edge, 0.15, mix_oklab(edge, Color::WHITE, 0.19))
            }
            Scheme::Dark => {
                let edge = solid(self.accent.acc);
                (edge, 0.17, mix_oklab(edge, DARK.win, 0.30))
            }
        };
        Marks {
            edge: self.ink(edge),
            wash: self.ink(Color { a: wash, ..edge }),
            band: self.ink(band),
            brim: self.ink(Color { a: 0.6, ..edge }),
            ring: self.ink(solid(self.accent.text)),
        }
    }
}

/// `a` at `share` over `b`, mixed in Oklab as CSS's `color-mix(in oklab)`.
pub fn mix_oklab(a: Color, b: Color, share: f32) -> Color {
    let (la, aa, ba) = oklab(a);
    let (lb, ab, bb) = oklab(b);
    let m = |x: f32, y: f32| x * share + y * (1.0 - share);
    from_oklab(m(la, lb), m(aa, ab), m(ba, bb))
}

fn linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn gamma(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn oklab(c: Color) -> (f32, f32, f32) {
    let (r, g, b) = (linear(c.r), linear(c.g), linear(c.b));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    (
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    )
}

fn from_oklab(l: f32, a: f32, b: f32) -> Color {
    let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m_ = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    Color::from_rgb(
        gamma(4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_94 * s_),
        gamma(-1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_38 * s_),
        gamma(-0.004_196_086_3 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_),
    )
}

/// `c` without its colour, as CSS's `grayscale(1)`: a read row's face.
pub fn greyscale(c: Color) -> Color {
    let y = 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
    Color {
        r: y,
        g: y,
        b: y,
        a: c.a,
    }
}

fn hsl(c: Color) -> (f32, f32, f32) {
    let max = c.r.max(c.g).max(c.b);
    let min = c.r.min(c.g).min(c.b);
    let l = (max + min) / 2.0;
    if max == min {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if max == c.r {
        (c.g - c.b) / d + if c.g < c.b { 6.0 } else { 0.0 }
    } else if max == c.g {
        (c.b - c.r) / d + 2.0
    } else {
        (c.r - c.g) / d + 4.0
    };
    (h / 6.0, s, l)
}

fn from_hsl(h: f32, s: f32, l: f32) -> Color {
    if s == 0.0 {
        return Color::from_rgb(l, l, l);
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let channel = |mut t: f32| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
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
    Color::from_rgb(channel(h + 1.0 / 3.0), channel(h), channel(h - 1.0 / 3.0))
}

/// What every component is drawn with: the scheme's tokens and the
/// account's accent. Small and `Copy`: styles capture it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub scheme: Scheme,
    pub t: &'static Tokens,
    pub accent: Accent,
    /// How opaque what it draws is: below 1 while a part fades in
    /// (opening.md, section 6). The tokens and the accent are faded with
    /// it; a component's own colours take it through [`Look::ink`].
    pub alpha: f32,
}

/// The steps a faded look's tokens are kept at: finer than a frame's
/// change of opacity in any movement.
const FADES: usize = 32;

/// Each scheme's tokens at each step of [`FADES`], made once.
static FADED: std::sync::LazyLock<[Vec<Tokens>; 2]> = std::sync::LazyLock::new(|| {
    let steps = |tokens: &Tokens| {
        (0..=FADES)
            .map(|step| tokens.faded(step as f32 / FADES as f32))
            .collect()
    };
    [steps(&LIGHT), steps(&DARK)]
});

impl Tokens {
    /// Every colour at `alpha` of its own opacity.
    fn faded(&self, alpha: f32) -> Tokens {
        let f = |c: Color| c.scale_alpha(alpha);
        Tokens {
            text: f(self.text),
            text2: f(self.text2),
            dim: f(self.dim),
            faint: f(self.faint),
            win: f(self.win),
            side: f(self.side),
            paper: f(self.paper),
            card: f(self.card),
            rim: f(self.rim),
            div: f(self.div),
            ctl: f(self.ctl),
            ctlrim: f(self.ctlrim),
            menu: f(self.menu),
            hover: f(self.hover),
            sel: f(self.sel),
            soft: f(self.soft),
            seg: f(self.seg),
            segon: f(self.segon),
            swoff: f(self.swoff),
            shadow: f(self.shadow),
            toast: f(self.toast),
            toast_text: f(self.toast_text),
            wait: f(self.wait),
            wait_t: f(self.wait_t),
            wait_bg: f(self.wait_bg),
            stuck: f(self.stuck),
            stuck_t: f(self.stuck_t),
            stuck_bg: f(self.stuck_bg),
            back: f(self.back),
            back_t: f(self.back_t),
            back_bg: f(self.back_bg),
            you: f(self.you),
            you_t: f(self.you_t),
            you_bg: f(self.you_bg),
            on_acc: f(self.on_acc),
            mail_paper: f(self.mail_paper),
            mail_text: f(self.mail_text),
            important: f(self.important),
            backdrop: f(self.backdrop),
        }
    }
}

impl Look {
    pub fn new(scheme: Scheme, accent: Accent) -> Look {
        Look {
            scheme,
            t: scheme.tokens(),
            accent,
            alpha: 1.0,
        }
    }

    /// The same look at `alpha` of its opacity: what fades in is drawn
    /// with it.
    pub fn faded(self, alpha: f32) -> Look {
        let alpha = alpha.clamp(0.0, 1.0);
        if alpha >= 1.0 {
            return self;
        }
        // A faded look faded again: both opacities.
        let whole = self.alpha * alpha;
        let step = (whole * FADES as f32).round() as usize;
        let scheme = match self.scheme {
            Scheme::Light => 0,
            Scheme::Dark => 1,
        };
        let f = |c: Color| c.scale_alpha(alpha);
        Look {
            scheme: self.scheme,
            t: &FADED[scheme][step],
            accent: Accent {
                acc: f(self.accent.acc),
                text: f(self.accent.text),
                bg: f(self.accent.bg),
                line: f(self.accent.line),
            },
            alpha: whole,
        }
    }

    /// A component's own colour (not a token) as this look draws it.
    pub fn ink(&self, colour: Color) -> Color {
        colour.scale_alpha(self.alpha)
    }

    /// iced's own theme for what the kit does not style: the window's
    /// background, the default text colour, scrollbars.
    pub fn theme(&self) -> iced::Theme {
        let name = match self.scheme {
            Scheme::Light => "hocus-owl light",
            Scheme::Dark => "hocus-owl dark",
        };
        iced::Theme::custom(
            name,
            iced::theme::Palette {
                background: self.t.win,
                text: self.t.text,
                primary: self.accent.acc,
                success: self.t.back,
                warning: self.t.wait,
                danger: self.t.stuck,
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The mockup's six colours for an account (the add sheet's), and the
    /// configuration's default.
    const COLOURS: [&str; 7] = [
        "#8FB3FF", "#E07AB5", "#3FB8AF", "#9B84F0", "#F5B44A", "#7BC67E", "#3b6ea8",
    ];

    #[test]
    fn every_accent_text_reads_at_four_and_a_half_to_one() {
        for scheme in [Scheme::Light, Scheme::Dark] {
            let tokens = scheme.tokens();
            for colour in COLOURS {
                let accent = Accent::of(parse(colour).unwrap(), scheme);
                for on in backgrounds(tokens, accent.bg) {
                    let ratio = accent.text.relative_contrast(on);
                    assert!(
                        ratio >= READABLE,
                        "{colour} on {scheme:?}: {ratio} against {on:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_light_colour_keeps_its_hue_when_darkened() {
        let accent = Accent::of(parse("#8FB3FF").unwrap(), Scheme::Light);
        let (h0, _, l0) = hsl(accent.acc);
        let (h1, _, l1) = hsl(accent.text);
        assert!((h0 - h1).abs() < 0.01, "{h0} {h1}");
        assert!(l1 < l0);
        // Dark already reads it as it is.
        let dark = Accent::of(parse("#8FB3FF").unwrap(), Scheme::Dark);
        assert_eq!(dark.text, dark.acc);
    }

    #[test]
    fn colours_parse_as_the_configuration_writes_them() {
        assert_eq!(parse("#3b6ea8"), Some(rgb(0x3B6EA8)));
        assert_eq!(parse("3b6ea8"), None);
        assert_eq!(parse("#3b6ea"), None);
    }
}
