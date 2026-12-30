//! Dates and times as the mockup writes them (window-reading.md, sections
//! 3 and 5): `8:31`, `hier`, `mar.`, `19 nov.`, `19 nov. 2023`, `jeu. 26
//! nov.`, `jeudi 26 novembre`. Local calendar days and times, which the
//! caller reads from the system's time zone: no clock and no time zone
//! here, so the forms are tested under a fixed one.

use std::fmt;

use crate::{Lang, date};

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

    /// 1 to 12.
    pub fn month(self) -> u8 {
        self.month
    }

    pub fn day(self) -> u8 {
        self.day
    }

    /// Days since 1970-01-01 (Howard Hinnant's `days_from_civil`).
    pub fn to_days(self) -> i64 {
        let y = i64::from(self.year) - i64::from(self.month <= 2);
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let m = i64::from(self.month);
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(self.day) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    /// The day `days` after 1970-01-01 (Hinnant's `civil_from_days`).
    pub fn from_days(days: i64) -> Day {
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

    /// 0 for Monday to 6 for Sunday.
    pub fn weekday(self) -> usize {
        // 1970-01-01 was a Thursday.
        (self.to_days() + 3).rem_euclid(7) as usize
    }
}

impl fmt::Display for Day {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// How many days `month` (1 to 12) has in `year`.
pub fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// A local day and time, to the minute.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Moment {
    pub day: Day,
    /// 0 to 23.
    pub hour: u8,
    /// 0 to 59.
    pub minute: u8,
}

/// `8:31`.
pub fn time(lang: Lang, at: Moment) -> String {
    date::time(
        lang,
        date::Time {
            hour: at.hour,
            minute: at.minute,
        },
    )
}

/// A row's date (section 5): the time today, `hier`, the weekday this
/// week, `19 nov.` this year, `19 nov. 2023` before.
pub fn short(lang: Lang, at: Moment, today: Day) -> String {
    let ago = today.to_days() - at.day.to_days();
    match ago {
        ..=0 => time(lang, at),
        1 => date::YESTERDAY.get(lang).to_owned(),
        2..6 => date::SHORT_WEEKDAYS
            .get(lang)
            .get(at.day.weekday())
            .copied()
            .unwrap_or_default()
            .to_owned(),
        _ => day_month(lang, at.day, today, date::SHORT_MONTHS.get(lang)),
    }
}

/// A day without its weekday, short: `14 nov.`, and its year when it is
/// not this one.
pub fn date(lang: Lang, day: Day, today: Day) -> String {
    day_month(lang, day, today, date::SHORT_MONTHS.get(lang))
}

/// A day with its weekday, short: `jeu. 26 nov.`, and its year when it is
/// not this one.
pub fn day(lang: Lang, day: Day, today: Day) -> String {
    with_weekday(
        lang,
        day,
        today,
        date::SHORT_WEEKDAYS.get(lang),
        date::SHORT_MONTHS.get(lang),
    )
}

/// A day with its weekday, whole: `jeudi 26 novembre`, and its year when
/// it is not this one.
pub fn long_day(lang: Lang, day: Day, today: Day) -> String {
    with_weekday(
        lang,
        day,
        today,
        date::WEEKDAYS.get(lang),
        date::MONTHS.get(lang),
    )
}

fn month_of(months: &[&'static str], day: Day) -> &'static str {
    months
        .get(usize::from(day.month) - 1)
        .copied()
        .unwrap_or_default()
}

fn day_month(lang: Lang, day: Day, today: Day, months: &[&'static str]) -> String {
    let month = month_of(months, day);
    if day.year == today.year {
        date::day_month(
            lang,
            date::DayMonth {
                day: day.day,
                month,
            },
        )
    } else {
        date::day_month_year(
            lang,
            date::DayMonthYear {
                day: day.day,
                month,
                year: day.year,
            },
        )
    }
}

fn with_weekday(
    lang: Lang,
    day: Day,
    today: Day,
    weekdays: &[&'static str],
    months: &[&'static str],
) -> String {
    let weekday = weekdays.get(day.weekday()).copied().unwrap_or_default();
    let month = month_of(months, day);
    if day.year == today.year {
        date::weekday_day_month(
            lang,
            date::WeekdayDayMonth {
                day: day.day,
                month,
                weekday,
            },
        )
    } else {
        date::weekday_day_month_year(
            lang,
            date::WeekdayDayMonthYear {
                day: day.day,
                month,
                weekday,
                year: day.year,
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The mockup's now: Thursday 26 November 2026, 8:52.
    fn today() -> Day {
        Day::new(2026, 11, 26).unwrap()
    }

    fn at(year: i32, month: u8, day: u8, hour: u8, minute: u8) -> Moment {
        Moment {
            day: Day::new(year, month, day).unwrap(),
            hour,
            minute,
        }
    }

    #[test]
    fn a_row_s_date_in_both_languages() {
        let cases = [
            (at(2026, 11, 26, 8, 31), "8:31", "8:31"),
            (at(2026, 11, 26, 0, 5), "0:05", "0:05"),
            (at(2026, 11, 25, 23, 59), "hier", "yesterday"),
            (at(2026, 11, 24, 9, 0), "mar.", "Tue"),
            (at(2026, 11, 21, 9, 0), "sam.", "Sat"),
            (at(2026, 11, 20, 9, 0), "20 nov.", "Nov 20"),
            (at(2026, 1, 3, 9, 0), "3 janv.", "Jan 3"),
            (at(2023, 11, 19, 9, 0), "19 nov. 2023", "Nov 19, 2023"),
        ];
        for (moment, fr, en) in cases {
            assert_eq!(short(Lang::French, moment, today()), fr, "{moment:?}");
            assert_eq!(short(Lang::English, moment, today()), en, "{moment:?}");
        }
    }

    #[test]
    fn a_day_with_its_weekday_in_both_languages() {
        let thursday = today();
        assert_eq!(day(Lang::French, thursday, today()), "jeu. 26 nov.");
        assert_eq!(day(Lang::English, thursday, today()), "Thu, Nov 26");
        assert_eq!(
            long_day(Lang::French, thursday, today()),
            "jeudi 26 novembre"
        );
        assert_eq!(
            long_day(Lang::English, thursday, today()),
            "Thursday, November 26"
        );
        let before = Day::new(2023, 3, 5).unwrap();
        assert_eq!(day(Lang::French, before, today()), "dim. 5 mars 2023");
        assert_eq!(day(Lang::English, before, today()), "Sun, Mar 5, 2023");
        assert_eq!(
            long_day(Lang::French, before, today()),
            "dimanche 5 mars 2023"
        );
    }

    #[test]
    fn days_count_across_years_and_leap_days() {
        let day = Day::new(2024, 2, 29).unwrap();
        assert_eq!(Day::from_days(day.to_days()), day);
        assert_eq!(
            Day::from_days(day.to_days() + 1),
            Day::new(2024, 3, 1).unwrap()
        );
        assert_eq!(Day::new(2023, 2, 29), None);
        assert_eq!(Day::new(1970, 1, 1).unwrap().to_days(), 0);
        assert_eq!(Day::new(1970, 1, 1).unwrap().weekday(), 3);
        assert_eq!(day.to_string(), "2024-02-29");
    }
}
