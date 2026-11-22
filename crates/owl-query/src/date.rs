//! Dates as people type them: ISO, Gmail's `2024/03/05`, day first
//! (`05/03/2024`, `5.3.2024`, never the US order), partial dates, French
//! and English month names, today and yesterday, and ages (`7d`). They
//! resolve to local calendar days against the caller's clock; turning a
//! local day into an instant (time zone, summer time) is the store's.

pub use owl_words::when::Day;
use owl_words::when::days_in_month;

/// `days` before `day`.
fn minus_days(day: Day, days: i64) -> Day {
    Day::from_days(day.to_days() - days)
}

/// The same day `months` earlier, or that month's last day.
fn minus_months(day: Day, months: i64) -> Day {
    let index = i64::from(day.year()) * 12 + i64::from(day.month()) - 1 - months;
    let year = index.div_euclid(12) as i32;
    let month = (index.rem_euclid(12) + 1) as u8;
    let last = days_in_month(year, month);
    // A month of a year, and a day of it: it exists.
    Day::new(year, month, day.day().min(last)).unwrap_or(day)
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
        "yesterday" | "hier" => return Ok(minus_days(clock.today, 1)),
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
        'd' | 'j' => Some(minus_days(today, n)),
        'w' => Some(minus_days(today, 7 * n)),
        'm' => Some(minus_months(today, n)),
        'y' | 'a' => Some(minus_months(today, 12 * n)),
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
