//! One CSS colour, as the places that read a colour without the reader's
//! engine need it: a pasted or edited draft's `color` and `<font color>`
//! (owl-compose), an account's colour as the configuration writes it
//! (`#rrggbb`: the window's accents, the notifications' badge). The
//! reader's engine keeps its own model (alpha, `currentcolor`, `hsl()`,
//! the colours inside a shorthand: owl-reader's `engine/colour.rs`).

use cssparser::color::{parse_hash_color, parse_named_color};

/// The opaque sRGB colour `value` names: `#rgb`, `#rgba`, `#rrggbb`,
/// `#rrggbbaa` (the alpha dropped), `rgb(…)` or `rgba(…)` (numbers or
/// percentages, commas or spaces), or a CSS colour name; case ignored,
/// spaces around it too. `None` for anything else (`transparent`,
/// `currentcolor`, `hsl()`, a hash without its `#`).
pub fn colour(value: &str) -> Option<[u8; 3]> {
    let v = value.trim().to_ascii_lowercase();
    if let Some(hex) = v.strip_prefix('#') {
        let (r, g, b, _) = parse_hash_color(hex.as_bytes()).ok()?;
        return Some([r, g, b]);
    }
    if let Some(inner) = v
        .strip_prefix("rgba(")
        .or_else(|| v.strip_prefix("rgb("))
        .and_then(|r| r.strip_suffix(')'))
    {
        let channels: Vec<u8> = inner
            .split([',', ' ', '/'])
            .filter(|p| !p.is_empty())
            .take(3)
            .map(channel)
            .collect::<Option<_>>()?;
        return channels.try_into().ok();
    }
    let (r, g, b) = parse_named_color(&v).ok()?;
    Some([r, g, b])
}

/// One channel of `rgb()`: 0 to 255, or a percentage of it; clamped.
fn channel(part: &str) -> Option<u8> {
    let n = match part.strip_suffix('%') {
        Some(percent) => percent.parse::<f32>().ok()? * 2.55,
        None => part.parse::<f32>().ok()?,
    };
    // Clamped first: the cast is then exact up to the rounding.
    Some(n.clamp(0.0, 255.0).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_of_every_length() {
        assert_eq!(colour("#3b6ea8"), Some([0x3b, 0x6e, 0xa8]));
        assert_eq!(colour("#8FB3FF"), Some([0x8f, 0xb3, 0xff]));
        assert_eq!(colour("#f80"), Some([0xff, 0x88, 0x00]));
        assert_eq!(colour("#f808"), Some([0xff, 0x88, 0x00]));
        assert_eq!(colour("#3b6ea880"), Some([0x3b, 0x6e, 0xa8]));
        assert_eq!(colour("  #C00000 "), Some([0xc0, 0, 0]));
    }

    #[test]
    fn a_hash_needs_its_sign_and_its_digits() {
        assert_eq!(colour("3b6ea8"), None);
        assert_eq!(colour("#3b6ea"), None);
        assert_eq!(colour("#3b6eag"), None);
        assert_eq!(colour("#"), None);
        assert_eq!(colour(""), None);
    }

    #[test]
    fn rgb_with_commas_spaces_and_percentages() {
        assert_eq!(colour("rgb(255,255,0)"), Some([255, 255, 0]));
        assert_eq!(colour("rgb(255, 255, 0)"), Some([255, 255, 0]));
        assert_eq!(colour("rgba(10, 20, 30, 0.5)"), Some([10, 20, 30]));
        assert_eq!(colour("rgb(10 20 30 / 50%)"), Some([10, 20, 30]));
        assert_eq!(colour("RGB(100%, 0%, 50%)"), Some([255, 0, 128]));
        assert_eq!(colour("rgb(300, -4, 12.4)"), Some([255, 0, 12]));
        assert_eq!(colour("rgb(1, 2)"), None);
        assert_eq!(colour("rgb(a, b, c)"), None);
        assert_eq!(colour("rgb(1, 2, 3"), None);
    }

    #[test]
    fn names_as_css_has_them() {
        assert_eq!(colour("red"), Some([255, 0, 0]));
        assert_eq!(colour("White"), Some([255, 255, 255]));
        assert_eq!(colour("green"), Some([0, 128, 0]));
        assert_eq!(colour("grey"), Some([128, 128, 128]));
        assert_eq!(colour("navy"), Some([0, 0, 128]));
        assert_eq!(colour("transparent"), None);
        assert_eq!(colour("currentcolor"), None);
        assert_eq!(colour("nonsense"), None);
        assert_eq!(colour("hsl(0, 100%, 50%)"), None);
    }
}
