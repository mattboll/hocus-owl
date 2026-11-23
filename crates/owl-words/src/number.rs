//! Numbers, sizes and durations as people read them: `48,213`, `1.5 GB`,
//! `about 9 days` in English; `48 213`, `1,5 Go`, `environ 9 jours` in
//! French (its thousands apart by a narrow no-break space).

use crate::{Lang, units as words};

/// 48213 as "48,213", or "48 213".
pub fn grouped(lang: Lang, n: u64) -> String {
    let separator = words::THOUSANDS.get(lang);
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push_str(separator);
        }
        out.push(c);
    }
    out
}

/// Bytes in powers of 1000, as GNOME's tools count them: "2 GB", "1.5 GB",
/// "12 GB"; "2 Go", "1,5 Go".
pub fn size(lang: Lang, bytes: u64) -> String {
    let units = words::SIZE_UNITS.get(lang);
    let unit = |i: usize| units.get(i).copied().unwrap_or_default();
    if bytes < 1000 {
        return words::size(
            lang,
            words::Size {
                unit: unit(0),
                value: bytes,
            },
        );
    }
    let mut value = bytes as f64 / 1000.0;
    let mut at = 1;
    while value >= 1000.0 && at + 1 < units.len() {
        value /= 1000.0;
        at += 1;
    }
    let shown = if value < 10.0 {
        // "2 GB", not "2.0 GB".
        let tenths = format!("{value:.1}");
        let whole = tenths.strip_suffix(".0").unwrap_or(&tenths).to_owned();
        whole.replace('.', words::DECIMAL.get(lang))
    } else {
        format!("{value:.0}")
    };
    words::size(
        lang,
        words::Size {
            unit: unit(at),
            value: shown,
        },
    )
}

/// An estimate of what is left: "under an hour", "about 2 hours", "about
/// a day", "about 10 days".
pub fn duration(lang: Lang, seconds: u64) -> String {
    const HOUR: u64 = 60 * 60;
    const DAY: u64 = 24 * HOUR;
    match seconds {
        0..HOUR => crate::duration::UNDER_AN_HOUR.get(lang).to_owned(),
        HOUR..DAY => crate::duration::hours(lang, seconds.div_ceil(HOUR)),
        _ => match (seconds + DAY / 2) / DAY {
            1 => crate::duration::A_DAY.get(lang).to_owned(),
            days => crate::duration::days(lang, days),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_sizes_and_durations_in_both_languages() {
        assert_eq!(grouped(Lang::English, 48_213), "48,213");
        assert_eq!(grouped(Lang::French, 48_213), "48\u{202F}213");
        assert_eq!(grouped(Lang::English, 999), "999");
        assert_eq!(grouped(Lang::English, 1_000_000), "1,000,000");
        assert_eq!(size(Lang::English, 2_000_000_000), "2 GB");
        assert_eq!(size(Lang::English, 1_500_000_000), "1.5 GB");
        assert_eq!(size(Lang::French, 1_500_000_000), "1,5 Go");
        assert_eq!(size(Lang::French, 410_000_000), "410 Mo");
        assert_eq!(size(Lang::English, 1_000_000), "1 MB");
        assert_eq!(size(Lang::English, 512), "512 B");
        assert_eq!(size(Lang::French, 512), "512 o");
        assert_eq!(duration(Lang::English, 500), "under an hour");
        assert_eq!(duration(Lang::English, 5_000), "about 2 hours");
        assert_eq!(duration(Lang::English, 86_400), "about a day");
        assert_eq!(
            duration(Lang::English, 10 * 86_400 + 1_000),
            "about 10 days"
        );
        assert_eq!(duration(Lang::French, 500), "moins d’une heure");
        assert_eq!(duration(Lang::French, 11 * 86_400), "environ 11 jours");
    }
}
