//! A calendar part's events (gmail-misses.md section 6.3, CONT-28): the
//! ICS unfolded and read line by line, each VEVENT's facts, its times
//! made instants. Zones by their IANA name, else their Windows name
//! (Outlook's, through CLDR's table), both read from the system's
//! time-zone database (tzdata, through jiff), else the offsets of their
//! own `VTIMEZONE`. Untrusted input: lengths and counts are capped, nothing
//! panics, and an ICS with no usable event gives none.

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike, Weekday};
use jiff::tz::{AmbiguousOffset, TimeZone};
use owl_types::invitation::{
    Answer, Freq, Invitation, MAX_ATTENDEES, Method, Person, Rule, When, Zone,
};

/// The largest ICS read (gmail-misses.md section 6.3).
pub const MAX_ICS: usize = 1 << 20;
/// A text field's longest, in characters.
const MAX_FIELD: usize = 2000;
/// Events kept of one part.
const MAX_EVENTS: usize = 50;

/// A content line: its name upper case, its parameters, its value.
struct Line {
    name: String,
    params: Vec<(String, String)>,
    value: String,
}

impl Line {
    fn param(&self, name: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

/// A component and the lines directly in it.
#[derive(Default)]
struct Component {
    name: String,
    lines: Vec<Line>,
    children: Vec<Component>,
}

impl Component {
    fn first(&self, name: &str) -> Option<&Line> {
        self.lines.iter().find(|l| l.name == name)
    }
    fn value(&self, name: &str) -> Option<&str> {
        self.first(name).map(|l| l.value.as_str())
    }
}

/// The events of `part`, and the words to index; `None` when it holds
/// none (a broken ICS stays an attachment).
pub fn read(part: &[u8]) -> Option<(Vec<Invitation>, String)> {
    if part.len() > MAX_ICS {
        return None;
    }
    // No charset given is UTF-8 (CONT-28).
    let text = String::from_utf8_lossy(part);
    let root = parse(&text)?;
    let calendar = root.children.iter().find(|c| c.name == "VCALENDAR")?;
    let method = calendar
        .value("METHOD")
        .map_or(Method::Other, Method::parse);
    let zones: Vec<&Component> = calendar
        .children
        .iter()
        .filter(|c| c.name == "VTIMEZONE")
        .collect();
    let events: Vec<Invitation> = calendar
        .children
        .iter()
        .filter(|c| c.name == "VEVENT")
        .filter_map(|e| event(e, method, &zones))
        .take(MAX_EVENTS)
        .collect();
    if events.is_empty() {
        return None;
    }
    let mut words = String::new();
    for e in &events {
        words.push_str(&e.summary);
        words.push('\n');
        if let Some(l) = &e.location {
            words.push_str(l);
            words.push('\n');
        }
        for p in e.organizer.iter().chain(&e.attendees) {
            if let Some(n) = &p.name {
                words.push_str(n);
                words.push(' ');
            }
            words.push_str(&p.address);
            words.push('\n');
        }
    }
    Some((events, words))
}

/// The lines unfolded (RFC 5545 section 3.1), then nested by BEGIN and
/// END; `None` when they do not nest.
fn parse(text: &str) -> Option<Component> {
    let mut unfolded: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        match (raw.strip_prefix([' ', '\t']), unfolded.last_mut()) {
            (Some(rest), Some(last)) => last.push_str(rest),
            _ if raw.is_empty() => {}
            _ => unfolded.push(raw.to_owned()),
        }
    }
    let mut stack = vec![Component::default()];
    for raw in &unfolded {
        let Some(line) = line(raw) else { continue };
        match line.name.as_str() {
            "BEGIN" => {
                if stack.len() > 8 {
                    return None;
                }
                stack.push(Component {
                    name: line.value.trim().to_ascii_uppercase(),
                    ..Component::default()
                });
            }
            "END" => {
                let done = stack.pop()?;
                stack.last_mut()?.children.push(done);
            }
            _ => stack.last_mut()?.lines.push(line),
        }
    }
    // An unclosed component is kept: Outlook's are closed, a cut one is
    // read as far as it goes.
    while stack.len() > 1 {
        let done = stack.pop()?;
        stack.last_mut()?.children.push(done);
    }
    stack.pop()
}

/// `NAME;P=V;Q="W":value`.
fn line(raw: &str) -> Option<Line> {
    let mut quoted = false;
    let mut colon = None;
    for (i, c) in raw.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ':' if !quoted => {
                colon = Some(i);
                break;
            }
            _ => {}
        }
    }
    let colon = colon?;
    let (head, value) = (&raw[..colon], &raw[colon + 1..]);
    let mut parts = Vec::new();
    let mut start = 0;
    quoted = false;
    for (i, c) in head.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ';' if !quoted => {
                parts.push(&head[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&head[start..]);
    let name = parts.first()?.trim().to_ascii_uppercase();
    if name.is_empty() {
        return None;
    }
    let params = parts
        .get(1..)
        .unwrap_or_default()
        .iter()
        .filter_map(|p| {
            let (n, v) = p.split_once('=')?;
            Some((
                n.trim().to_ascii_uppercase(),
                v.trim().trim_matches('"').to_owned(),
            ))
        })
        .collect();
    Some(Line {
        name,
        params,
        value: value.to_owned(),
    })
}

/// A TEXT value unescaped (RFC 5545 section 3.3.11), capped.
fn text(value: &str) -> String {
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        let c = match c {
            '\\' => match chars.next() {
                Some('n' | 'N') => '\n',
                Some(other) => other,
                None => break,
            },
            c if c.is_control() && c != '\n' => ' ',
            c => c,
        };
        out.push(c);
        if out.len() >= MAX_FIELD {
            break;
        }
    }
    out.trim().to_owned()
}

fn event(e: &Component, method: Method, zones: &[&Component]) -> Option<Invitation> {
    let uid = text(e.value("UID")?);
    if uid.is_empty() {
        return None;
    }
    let mut method = method;
    if method == Method::Other
        && e.value("STATUS")
            .is_some_and(|s| s.trim().eq_ignore_ascii_case("CANCELLED"))
    {
        method = Method::Cancel;
    }
    let start = e.first("DTSTART").and_then(|l| time(l, zones));
    let when = start.map(|(start, all_day, floating, zone)| {
        let end = e
            .first("DTEND")
            .and_then(|l| time(l, zones))
            .map(|(end, ..)| end)
            .or_else(|| e.value("DURATION").and_then(duration).map(|d| start + d))
            .or(all_day.then_some(start + 86_400))
            .filter(|&end| end >= start);
        When {
            start,
            end,
            all_day,
            floating,
            zone,
        }
    });
    let attendees_all: Vec<Person> = e
        .lines
        .iter()
        .filter(|l| l.name == "ATTENDEE")
        .filter_map(person)
        .collect();
    let more = attendees_all.len().saturating_sub(MAX_ATTENDEES) as u32;
    Some(Invitation {
        method,
        uid,
        sequence: e
            .value("SEQUENCE")
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0),
        recurrence_id: e
            .value("RECURRENCE-ID")
            .map(|v| v.trim().chars().take(64).collect()),
        summary: e.value("SUMMARY").map(text).unwrap_or_default(),
        when,
        rule: e.value("RRULE").map(rule),
        location: e.value("LOCATION").map(text).filter(|l| !l.is_empty()),
        organizer: e.first("ORGANIZER").and_then(person),
        attendees: attendees_all.into_iter().take(MAX_ATTENDEES).collect(),
        more_attendees: more,
    })
}

fn person(l: &Line) -> Option<Person> {
    let value = l.value.trim();
    let address = value
        .get(..7)
        .filter(|s| s.eq_ignore_ascii_case("mailto:"))
        .map_or(value, |_| &value[7..])
        .trim()
        .to_ascii_lowercase();
    if address.is_empty() || address.len() > 320 {
        return None;
    }
    Some(Person {
        name: l.param("CN").map(text).filter(|n| !n.is_empty()),
        address,
        answer: l.param("PARTSTAT").map_or(Answer::None, Answer::parse),
    })
}

/// A DATE or DATE-TIME property: the instant, all day, floating, and the
/// zone it named.
fn time(l: &Line, zones: &[&Component]) -> Option<(i64, bool, bool, Option<Zone>)> {
    let v = l.value.trim();
    if l.param("VALUE")
        .is_some_and(|v| v.eq_ignore_ascii_case("DATE"))
        || v.len() == 8
    {
        let day = NaiveDate::parse_from_str(v.get(..8)?, "%Y%m%d").ok()?;
        return Some((
            day.and_time(NaiveTime::MIN).and_utc().timestamp(),
            true,
            false,
            None,
        ));
    }
    let (wall, utc) = match v.strip_suffix(['Z', 'z']) {
        Some(w) => (w, true),
        None => (v, false),
    };
    let wall = NaiveDateTime::parse_from_str(wall, "%Y%m%dT%H%M%S").ok()?;
    if utc {
        return Some((wall.and_utc().timestamp(), false, false, None));
    }
    let Some(tzid) = l.param("TZID") else {
        return Some((wall.and_utc().timestamp(), false, true, None));
    };
    match zone(tzid, wall, zones) {
        Some((at, zone)) => Some((at, false, false, Some(zone))),
        // A zone no one can read: its wall time, as floating.
        None => Some((wall.and_utc().timestamp(), false, true, None)),
    }
}

/// `wall` in the zone `tzid`: by IANA name, by Windows name, then by the
/// calendar's own `VTIMEZONE`.
fn zone(tzid: &str, wall: NaiveDateTime, zones: &[&Component]) -> Option<(i64, Zone)> {
    let name = tzid.trim().trim_start_matches('/');
    let iana = system_zone(name).or_else(|| system_zone(windows_zones::iana(name)?));
    if let Some(tz) = iana {
        let at = earliest(&tz, wall).or_else(|| {
            // In a spring gap: the hour after.
            earliest(&tz, wall.checked_add_signed(Duration::hours(1))?)
        })?;
        return Some((
            at.as_second(),
            Zone {
                iana: tz.iana_name().map(str::to_owned),
                offset: tz.to_offset(at).seconds(),
            },
        ));
    }
    let defined = zones
        .iter()
        .find(|z| z.value("TZID").is_some_and(|t| t.trim() == tzid.trim()))?;
    let offset = observance(defined, wall)?;
    Some((
        wall.and_utc().timestamp() - i64::from(offset),
        Zone { iana: None, offset },
    ))
}

/// The zone `name` in the system's database, or the one it was renamed
/// to there.
fn system_zone(name: &str) -> Option<TimeZone> {
    let name = RENAMED
        .iter()
        .find(|(old, _)| old.eq_ignore_ascii_case(name))
        .map_or(name, |(_, new)| new);
    TimeZone::get(name).ok()
}

/// The old names CLDR's Windows table still gives, and tzdata's current
/// ones: tzdata keeps the old as links that Debian and Ubuntu moved to
/// tzdata-legacy, which few systems have.
const RENAMED: &[(&str, &str)] = &[
    ("America/Godthab", "America/Nuuk"),
    ("Asia/Calcutta", "Asia/Kolkata"),
    ("Asia/Katmandu", "Asia/Kathmandu"),
    ("Asia/Rangoon", "Asia/Yangon"),
    ("Europe/Kiev", "Europe/Kyiv"),
];

/// The first instant the wall time `wall` names in `tz`: the earlier of a
/// fold's two, none in a gap.
fn earliest(tz: &TimeZone, wall: NaiveDateTime) -> Option<jiff::Timestamp> {
    let small = |n: u32| i8::try_from(n).ok();
    let civil = jiff::civil::DateTime::new(
        i16::try_from(wall.year()).ok()?,
        small(wall.month())?,
        small(wall.day())?,
        small(wall.hour())?,
        small(wall.minute())?,
        small(wall.second())?,
        0,
    )
    .ok()?;
    let ambiguous = tz.to_ambiguous_timestamp(civil);
    match ambiguous.offset() {
        AmbiguousOffset::Gap { .. } => None,
        AmbiguousOffset::Unambiguous { .. } | AmbiguousOffset::Fold { .. } => {
            ambiguous.earlier().ok()
        }
    }
}

/// The offset a `VTIMEZONE` gives at the wall time `wall`: the observance
/// whose latest onset, this year or the last, is the closest before it.
fn observance(z: &Component, wall: NaiveDateTime) -> Option<i32> {
    let mut best: Option<(NaiveDateTime, i32)> = None;
    for o in z
        .children
        .iter()
        .filter(|c| c.name == "STANDARD" || c.name == "DAYLIGHT")
    {
        let Some(to) = o.value("TZOFFSETTO").and_then(offset) else {
            continue;
        };
        let Some(first) = o
            .value("DTSTART")
            .and_then(|v| NaiveDateTime::parse_from_str(v.trim(), "%Y%m%dT%H%M%S").ok())
        else {
            continue;
        };
        let rule = o.value("RRULE");
        for year in [wall.year() - 1, wall.year()] {
            let onset = match rule {
                Some(r) => yearly_onset(r, year, first.time()),
                None => (first.year() == year).then_some(first),
            };
            if let Some(onset) = onset
                && onset >= first
                && onset <= wall
                && best.is_none_or(|(b, _)| onset > b)
            {
                best = Some((onset, to));
            }
        }
        if best.is_none() && first <= wall && rule.is_none() {
            best = Some((first, to));
        }
    }
    best.map(|(_, to)| to).or_else(|| {
        // Before every onset: its standard offset.
        z.children
            .iter()
            .find(|c| c.name == "STANDARD")
            .and_then(|c| c.value("TZOFFSETTO"))
            .and_then(offset)
    })
}

/// `FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU` in `year`, at `at`.
fn yearly_onset(rule: &str, year: i32, at: NaiveTime) -> Option<NaiveDateTime> {
    let parts = rule_parts(rule);
    let month: u32 = parts.iter().find(|(k, _)| k == "BYMONTH")?.1.parse().ok()?;
    let by_day = &parts.iter().find(|(k, _)| k == "BYDAY")?.1;
    let (n, day) = numbered_day(by_day)?;
    let n = n?;
    let day = Weekday::try_from(day).ok()?;
    let date = if n > 0 {
        NaiveDate::from_weekday_of_month_opt(year, month, day, n as u8)?
    } else {
        // The last such day: from the month's end, back.
        let next = if month == 12 {
            NaiveDate::from_ymd_opt(year + 1, 1, 1)?
        } else {
            NaiveDate::from_ymd_opt(year, month + 1, 1)?
        };
        let mut d = next.pred_opt()?;
        let mut left = -n;
        loop {
            if d.weekday() == day {
                left -= 1;
                if left == 0 {
                    break d;
                }
            }
            d = d.pred_opt()?;
        }
    };
    Some(date.and_time(at))
}

/// `+0100`, `-0430`, `+013000` as seconds.
fn offset(v: &str) -> Option<i32> {
    let v = v.trim();
    let (sign, digits) = match v.as_bytes().first()? {
        b'+' => (1, &v[1..]),
        b'-' => (-1, &v[1..]),
        _ => return None,
    };
    if !(digits.len() == 4 || digits.len() == 6) || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let h: i32 = digits[..2].parse().ok()?;
    let m: i32 = digits[2..4].parse().ok()?;
    let s: i32 = digits.get(4..6).map_or(Some(0), |s| s.parse().ok())?;
    Some(sign * (h * 3600 + m * 60 + s))
}

/// `P1DT2H30M`, `PT45M`, `P1W` as seconds.
fn duration(v: &str) -> Option<i64> {
    let v = v.trim();
    let (sign, v) = match v.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, v.strip_prefix('+').unwrap_or(v)),
    };
    let v = v.strip_prefix('P')?;
    let mut total: i64 = 0;
    let mut n: i64 = 0;
    for c in v.chars() {
        match c {
            '0'..='9' => n = n.checked_mul(10)?.checked_add(i64::from(c as u8 - b'0'))?,
            'W' => (total, n) = (total + n * 7 * 86_400, 0),
            'D' => (total, n) = (total + n * 86_400, 0),
            'H' => (total, n) = (total + n * 3600, 0),
            'M' => (total, n) = (total + n * 60, 0),
            'S' => (total, n) = (total + n, 0),
            'T' => {}
            _ => return None,
        }
    }
    Some(sign * total)
}

fn rule_parts(v: &str) -> Vec<(String, String)> {
    v.split(';')
        .filter_map(|p| {
            let (k, v) = p.split_once('=')?;
            Some((k.trim().to_ascii_uppercase(), v.trim().to_ascii_uppercase()))
        })
        .collect()
}

/// `-1SU` as (Some(-1), 6); `MO` as (None, 0).
fn numbered_day(v: &str) -> Option<(Option<i32>, u8)> {
    let v = v.trim();
    let split = v.len().checked_sub(2)?;
    let (n, day) = (v.get(..split)?, v.get(split..)?);
    let day = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"]
        .iter()
        .position(|d| *d == day)? as u8;
    let n = if n.is_empty() {
        None
    } else {
        Some(n.parse::<i32>().ok().filter(|n| *n != 0 && n.abs() <= 53)?)
    };
    Some((n, day))
}

fn rule(v: &str) -> Rule {
    let parts = rule_parts(v);
    let get = |k: &str| parts.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    let freq = match get("FREQ") {
        Some("DAILY") => Freq::Daily,
        Some("WEEKLY") => Freq::Weekly,
        Some("MONTHLY") => Freq::Monthly,
        Some("YEARLY") => Freq::Yearly,
        _ => Freq::Other,
    };
    let mut plain = freq != Freq::Other;
    let mut days = Vec::new();
    if let Some(by_day) = get("BYDAY") {
        for d in by_day.split(',') {
            match numbered_day(d) {
                Some((None, day)) => days.push(day),
                _ => plain = false,
            }
        }
    }
    days.sort_unstable();
    days.dedup();
    let known = ["FREQ", "INTERVAL", "BYDAY", "COUNT", "UNTIL", "WKST"];
    if parts.iter().any(|(k, _)| !known.contains(&k.as_str())) {
        plain = false;
    }
    let until = get("UNTIL").and_then(|u| {
        let wall = u.trim_end_matches('Z');
        NaiveDateTime::parse_from_str(wall, "%Y%m%dT%H%M%S")
            .map(|t| t.and_utc().timestamp())
            .or_else(|_| {
                NaiveDate::parse_from_str(wall, "%Y%m%d")
                    .map(|d| d.and_time(NaiveTime::MIN).and_utc().timestamp())
            })
            .ok()
    });
    Rule {
        freq,
        interval: get("INTERVAL")
            .and_then(|i| i.parse().ok())
            .filter(|&i| i > 0)
            .unwrap_or(1),
        days,
        count: get("COUNT").and_then(|c| c.parse().ok()),
        until,
        plain,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_with_a_quoted_colon_and_its_parameters() {
        let l = line("ATTENDEE;CN=\"Dumas: Claire\";PARTSTAT=ACCEPTED:mailto:c@example.com")
            .expect("a line");
        assert_eq!(l.name, "ATTENDEE");
        assert_eq!(l.param("CN"), Some("Dumas: Claire"));
        assert_eq!(l.value, "mailto:c@example.com");
    }

    #[test]
    fn offsets_durations_and_the_last_sunday() {
        assert_eq!(offset("+0100"), Some(3600));
        assert_eq!(offset("-0430"), Some(-16_200));
        assert_eq!(duration("PT1H30M"), Some(5400));
        assert_eq!(duration("P1W"), Some(604_800));
        let onset = yearly_onset("FREQ=YEARLY;BYDAY=-1SU;BYMONTH=10", 2026, NaiveTime::MIN);
        assert_eq!(
            onset.map(|o| o.date().to_string()).as_deref(),
            Some("2026-10-25")
        );
        let onset = yearly_onset("FREQ=YEARLY;BYDAY=2SU;BYMONTH=3", 2026, NaiveTime::MIN);
        assert_eq!(
            onset.map(|o| o.date().to_string()).as_deref(),
            Some("2026-03-08")
        );
    }
}
