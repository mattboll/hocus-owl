//! Dates as people type them: ISO, Gmail's `2024/03/05`, day first
//! (`05/03/2024`, `5.3.2024`, never the US order), partial dates, French
//! and English month names, today and yesterday, and ages (`7d`). They
//! resolve to local calendar days against the caller's clock; turning a
//! local day into an instant (time zone, summer time) is the store's.

use std::fmt;

/// A calendar day, in the user's local time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day {
    year: i32,
    month: u8,
    day: u8,
}

impl Day {
    /// `None` for a day that does not exist (31 February).
    pub fn new(year: i32, month: u8, day: u8) -> Option<Day> {
        (1..=12).contains(&month).then_some(())?;
        (1..=days_in_month(year, month))
            .contains(&day)
            .then_some(Day { year, month, day })
    }

    pub fn year(self) -> i32 {
        self.year
    }

    pub fn month(self) -> u8 {
        self.month
    }

    pub fn day(self) -> u8 {
        self.day
    }

    /// Days since 1970-01-01 (Howard Hinnant's `days_from_civil`).
    fn to_days(self) -> i64 {
        let y = i64::from(self.year) - i64::from(self.month <= 2);
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let m = i64::from(self.month);
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(self.day) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    /// The day `days` after 1970-01-01 (Hinnant's `civil_from_days`).
    fn from_days(days: i64) -> Day {
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        // In range by construction: a day of a month, a month of a year,
        // and a year from an i32 a few thousand years away at most.
        Day {
            year: year as i32,
            month: month as u8,
            day: day as u8,
        }
    }

    fn minus_days(self, days: i64) -> Day {
        Day::from_days(self.to_days() - days)
    }

    /// The same day `months` earlier, or that month's last day.
    fn minus_months(self, months: i64) -> Day {
        let index = i64::from(self.year) * 12 + i64::from(self.month) - 1 - months;
        let year = index.div_euclid(12) as i32;
        let month = (index.rem_euclid(12) + 1) as u8;
        Day {
            year,
            month,
            day: self.day.min(days_in_month(year, month)),
        }
    }
}

impl fmt::Display for Day {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// What "today" is for the query: the caller's local day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clock {
    today: Day,
}

impl Clock {
    pub fn new(today: Day) -> Clock {
        Clock { today }
    }

    /// The local day at a Unix time, `utc_offset` seconds east of UTC at
    /// that instant (the caller reads it from the system's time zone).
    pub fn at(unix_seconds: i64, utc_offset: i32) -> Clock {
        let local = unix_seconds + i64::from(utc_offset);
        Clock::new(Day::from_days(local.div_euclid(86_400)))
    }

    pub fn today(self) -> Day {
        self.today
    }
}

pub(crate) enum DateError {
    NotADate,
    TwoDigitYear,
}

/// A typed date's first day.
pub(crate) fn parse_date(text: &str, clock: Clock) -> Result<Day, DateError> {
    let folded = fold(text);
    match folded.as_str() {
        "today" | "aujourd'hui" => return Ok(clock.today),
        "yesterday" | "hier" => return Ok(clock.today.minus_days(1)),
        _ => {}
    }
    let words: Vec<&str> = folded.split_whitespace().collect();
    match words.as_slice() {
        [one] if one.starts_with(|c: char| c.is_ascii_digit()) => numeric(one),
        [month, year] => named(None, month, year),
        [day, month, year] => named(Some(day), month, year),
        _ => Err(DateError::NotADate),
    }
}

/// `2024`, `2024-03`, `2024-03-05`, `2024/03/05`, `03/2024`, `05/03/2024`,
/// `5.3.2024`.
fn numeric(text: &str) -> Result<Day, DateError> {
    let separator = text.chars().find(|c| !c.is_ascii_digit());
    if separator.is_some_and(|s| !matches!(s, '-' | '/' | '.')) {
        return Err(DateError::NotADate);
    }
    let groups: Vec<&str> = match separator {
        Some(s) => text.split(s).collect(),
        None => vec![text],
    };
    if groups
        .iter()
        .any(|g| g.is_empty() || !g.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err(DateError::NotADate);
    }
    let short = |g: &str| g.len() <= 2;
    let (year, month, day) = match groups.as_slice() {
        [y] if y.len() == 4 => (*y, "1", "1"),
        [y, m] if y.len() == 4 && short(m) => (*y, *m, "1"),
        [y, m, d] if y.len() == 4 && short(m) && short(d) => (*y, *m, *d),
        [m, y] if y.len() == 4 && short(m) => (*y, *m, "1"),
        [d, m, y] if y.len() == 4 && short(m) && short(d) => (*y, *m, *d),
        [a, b, c] if short(a) && short(b) && short(c) => return Err(DateError::TwoDigitYear),
        _ => return Err(DateError::NotADate),
    };
    day_of(year, month, day)
}

/// `mars 2024`, `5 mars 2024`, `1er mars 2024`, `march 2024`, `févr. 2024`.
fn named(day: Option<&str>, month: &str, year: &str) -> Result<Day, DateError> {
    let month = month_number(month.trim_end_matches('.')).ok_or(DateError::NotADate)?;
    let day = match day {
        None => "1",
        Some(d) => d.strip_suffix("er").filter(|d| *d == "1").unwrap_or(d),
    };
    if day.is_empty() || day.len() > 2 || !day.bytes().all(|b| b.is_ascii_digit()) {
        return Err(DateError::NotADate);
    }
    if !year.bytes().all(|b| b.is_ascii_digit()) {
        return Err(DateError::NotADate);
    }
    match year.len() {
        4 => day_of(year, &month.to_string(), day),
        2 => Err(DateError::TwoDigitYear),
        _ => Err(DateError::NotADate),
    }
}

fn day_of(year: &str, month: &str, day: &str) -> Result<Day, DateError> {
    let number = |s: &str| s.parse::<u16>().map_err(|_| DateError::NotADate);
    let (year, month, day) = (number(year)?, number(month)?, number(day)?);
    let month = u8::try_from(month).map_err(|_| DateError::NotADate)?;
    let day = u8::try_from(day).map_err(|_| DateError::NotADate)?;
    Day::new(i32::from(year), month, day).ok_or(DateError::NotADate)
}

/// French and English month names, full or short, folded.
fn month_number(name: &str) -> Option<u8> {
    const MONTHS: [&[&str]; 12] = [
        &["janvier", "janv", "january", "jan"],
        &["fevrier", "fevr", "fev", "february", "feb"],
        &["mars", "march", "mar"],
        &["avril", "avr", "april", "apr"],
        &["mai", "may"],
        &["juin", "june", "jun"],
        &["juillet", "juil", "july", "jul"],
        &["aout", "august", "aug"],
        &["septembre", "sept", "september", "sep"],
        &["octobre", "october", "oct"],
        &["novembre", "november", "nov"],
        &["decembre", "december", "dec"],
    ];
    (1..)
        .zip(MONTHS)
        .find(|(_, names)| names.contains(&name))
        .map(|(n, _)| n)
}

/// `older_than:` and `newer_than:`'s ages, `7d`, `2w`, `3m`, `1y` (`j`
/// and `a` in French), back from today.
pub(crate) fn parse_age(text: &str, clock: Clock) -> Option<Day> {
    let unit = text.chars().last()?.to_ascii_lowercase();
    let digits = &text[..text.len() - unit.len_utf8()];
    if digits.is_empty() || digits.len() > 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: i64 = digits.parse().ok()?;
    let today = clock.today;
    match unit {
        'd' | 'j' => Some(today.minus_days(n)),
        'w' => Some(today.minus_days(7 * n)),
        'm' => Some(today.minus_months(n)),
        'y' | 'a' => Some(today.minus_months(12 * n)),
        _ => None,
    }
}

/// Lower case, French accents dropped (composed or not), one apostrophe:
/// enough for month names and `aujourd'hui`, without a Unicode table.
fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            '\u{300}'..='\u{36f}' => {}
            'à' | 'â' | 'ä' => out.push('a'),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'î' | 'ï' => out.push('i'),
            'ô' | 'ö' => out.push('o'),
            'ù' | 'û' | 'ü' => out.push('u'),
            'ç' => out.push('c'),
            '’' | 'ʼ' => out.push('\''),
            c => out.push(c),
        }
    }
    out
}
