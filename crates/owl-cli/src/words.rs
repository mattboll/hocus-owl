//! Numbers, sizes and durations as people read them, for every command.

/// An estimate as people read it.
pub fn duration(seconds: u64) -> String {
    const HOUR: u64 = 60 * 60;
    const DAY: u64 = 24 * HOUR;
    match seconds {
        0..HOUR => "under an hour".to_owned(),
        HOUR..DAY => format!("about {} hours", seconds.div_ceil(HOUR)),
        _ => match (seconds + DAY / 2) / DAY {
            1 => "about a day".to_owned(),
            days => format!("about {days} days"),
        },
    }
}

/// 48213 as "48,213".
pub fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Bytes as people read them, in powers of 1000 as GNOME's tools do.
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["kB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1000.0;
    let mut unit = 0;
    while value >= 1000.0 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    if value < 10.0 {
        // "2 GB", not "2.0 GB".
        let tenths = format!("{value:.1}");
        let shown = tenths.strip_suffix(".0").unwrap_or(&tenths);
        format!("{shown} {}", UNITS[unit])
    } else {
        format!("{value:.0} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_durations_read_as_people_read_them() {
        assert_eq!(grouped(48_213), "48,213");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1_000_000), "1,000,000");
        assert_eq!(duration(500), "under an hour");
        assert_eq!(duration(5_000), "about 2 hours");
        assert_eq!(duration(10 * 86_400 + 1_000), "about 10 days");
        assert_eq!(size(2_000_000_000), "2 GB");
    }
}
