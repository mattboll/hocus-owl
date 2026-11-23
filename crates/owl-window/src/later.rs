//! Plus tard in the window (triage.md, section 8): the picker's choices
//! under the clock ("Ce soir" before 17:00, "Demain matin", "La semaine
//! prochaine", "Choisir une date…" and its month, at 9:00, up to five
//! years ahead), each with its key and its date in words; the popover
//! that offers them, hung under what opened it; and how a time to come
//! back is said, in a toast and on a row.

use owl_types::ConversationId;
use owl_words::when::{self, Day, Moment, days_in_month};
use owl_words::{Lang, date, later as words};

use crate::clock::Clock;
use crate::search::HitId;
use crate::theme::Look;
use crate::ui;

/// "Ce soir" is offered before this hour.
const EVENING_BEFORE: u8 = 17;
const EVENING: u8 = 18;
const MORNING: u8 = 9;
/// "Choisir une date…" reaches this many years ahead.
const YEARS: i32 = 5;

/// The keys of the choices, in order.
pub const KEYS: [&str; 5] = ["1", "2", "3", "4", "5"];

/// A choice with its time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    Tonight,
    Tomorrow,
    NextWeek,
}

/// The picker's timed choices at `now`, in order: the calendar comes
/// after them.
pub fn choices(clock: &Clock) -> Vec<(Pick, Moment)> {
    let now = clock.now();
    let today = now.day;
    let at = |days: i64, hour: u8| Moment {
        day: Day::from_days(today.to_days() + days),
        hour,
        minute: 0,
    };
    let mut out = Vec::new();
    if now.hour < EVENING_BEFORE {
        out.push((Pick::Tonight, at(0, EVENING)));
    }
    out.push((Pick::Tomorrow, at(1, MORNING)));
    // Monday next: in a week on a Monday.
    let to_monday = 7 - today.weekday() as i64;
    out.push((Pick::NextWeek, at(to_monday, MORNING)));
    out
}

/// The days "Choisir une date…" offers, at 9:00: from today, while its
/// 9:00 is to come, to five years ahead.
pub fn reach(clock: &Clock) -> (Day, Day) {
    let now = clock.now();
    let first = if now.hour < MORNING {
        now.day
    } else {
        Day::from_days(now.day.to_days() + 1)
    };
    let today = now.day;
    let year = today.year() + YEARS;
    let last_day = today.day().min(days_in_month(year, today.month()));
    let last = Day::new(year, today.month(), last_day).unwrap_or(today);
    (first, last)
}

/// A day at 9:00, as the calendar chooses it.
pub fn at_nine(day: Day) -> Moment {
    Moment {
        day,
        hour: MORNING,
        minute: 0,
    }
}

impl Pick {
    pub fn words(self, lang: Lang) -> &'static str {
        match self {
            Pick::Tonight => words::TONIGHT.get(lang),
            Pick::Tomorrow => words::TOMORROW.get(lang),
            Pick::NextWeek => words::NEXT_WEEK.get(lang),
        }
    }

    /// Its date in words, at its right: `18:00`, `ven. 9:00`, `lun. 30
    /// nov., 9:00`.
    pub fn value(self, lang: Lang, at: Moment, today: Day) -> String {
        let time = when::time(lang, at);
        match self {
            Pick::Tonight => time,
            Pick::Tomorrow => {
                let weekday = date::SHORT_WEEKDAYS
                    .get(lang)
                    .get(at.day.weekday())
                    .copied()
                    .unwrap_or_default();
                words::weekday_at(lang, words::WeekdayAt { weekday, time })
            }
            Pick::NextWeek => words::day_at(
                lang,
                words::DayAt {
                    day: when::day(lang, at.day, today),
                    time,
                },
            ),
        }
    }
}

/// When something comes back, as a toast and a row say it: `aujourd'hui
/// 18:00`, `demain 9:00`, `lun. 30 nov., 9:00`, its year when not this
/// one.
pub fn said(lang: Lang, at: Moment, today: Day) -> String {
    let time = when::time(lang, at);
    match at.day.to_days() - today.to_days() {
        0 => words::today_at(lang, time),
        1 => words::tomorrow_at(lang, time),
        _ => words::day_at(
            lang,
            words::DayAt {
                day: when::day(lang, at.day, today),
                time,
            },
        ),
    }
}

/// Where the picker was opened: what it sets aside, and what it hangs
/// under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum From {
    /// A row of the list (its clock on hover): that conversation.
    Row(ConversationId),
    /// A search's result (its clock on hover).
    Hit(HitId),
    /// The batch bar's "Plus tard", or `b`: what is checked.
    Batch,
    /// The reader's "Plus tard", or `b` with nothing checked: the
    /// conversation open.
    Reader,
}

/// What the picker tells the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Msg {
    Open(From),
    /// Its ✕, Escape, a press outside it.
    Close,
    Choose(Pick),
    /// "Choisir une date…": the month shown.
    Calendar,
    /// The calendar's arrows: a month before or after.
    Month(i32),
    Day(Day),
    /// `1` to `5`: the choice of that rank.
    Key(usize),
}

/// The picker open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picker {
    pub from: From,
    /// How many conversations it sets aside: its title counts them.
    pub n: u64,
    /// The calendar's month (a year and 1 to 12), once asked for.
    pub month: Option<(i32, u8)>,
}

impl Picker {
    pub fn new(from: From, n: u64) -> Picker {
        Picker {
            from,
            n,
            month: None,
        }
    }

    /// A month before or after, within reach.
    pub fn move_month(&mut self, by: i32, clock: &Clock) {
        let Some((year, month)) = self.month else {
            return;
        };
        let index = month_index(year, month) + by;
        let (first, last) = reach(clock);
        let low = month_index(first.year(), first.month());
        let high = month_index(last.year(), last.month());
        let index = index.clamp(low, high);
        self.month = Some((index.div_euclid(12), (index.rem_euclid(12) + 1) as u8));
    }

    /// Its words for screen readers and the view: its title.
    pub fn title(&self, lang: Lang) -> String {
        if self.n > 1 {
            words::title_n(lang, crate::triage::grouped(lang, self.n))
        } else {
            words::TITLE.get(lang).to_owned()
        }
    }

    /// The popover, its messages wrapped as the view that hangs it needs.
    pub fn view<'a, M: Clone + 'a>(
        &self,
        look: Look,
        lang: Lang,
        clock: &Clock,
        wrap: impl Fn(Msg) -> M + Clone + 'a,
    ) -> iced::Element<'a, M> {
        let today = clock.today();
        let mut card = ui::popover(look, self.title(lang), wrap(Msg::Close));
        match self.month {
            None => {
                let timed = choices(clock);
                let n = timed.len();
                for (k, (pick, at)) in timed.into_iter().enumerate() {
                    card = card.push(
                        ui::popover::choice(look, pick.words(lang), wrap(Msg::Choose(pick)))
                            .key(KEYS[k])
                            .value(pick.value(lang, at, today)),
                    );
                }
                card = card.push(
                    ui::popover::choice(look, words::PICK.get(lang), wrap(Msg::Calendar))
                        .key(KEYS[n]),
                );
            }
            Some((year, month)) => {
                let (first, last) = reach(clock);
                let at = month_index(year, month);
                let earlier = at > month_index(first.year(), first.month());
                let later = at < month_index(last.year(), last.month());
                let initials = words::DAY_LETTERS.get(lang);
                let initials: [&str; 7] =
                    std::array::from_fn(|i| initials.get(i).copied().unwrap_or_default());
                let wrap_day = wrap.clone();
                card = card.push(
                    ui::calendar(
                        look,
                        year,
                        month,
                        month_title(lang, year, month),
                        initials,
                        (first, last),
                        move |day| wrap_day(Msg::Day(day)),
                    )
                    .arrows(
                        earlier.then(|| wrap(Msg::Month(-1))),
                        later.then(|| wrap(Msg::Month(1))),
                    )
                    .line(words::AT_NINE.get(lang)),
                );
            }
        }
        card.foot(words::FOOT.get(lang)).into()
    }
}

/// `novembre 2026`.
pub fn month_title(lang: Lang, year: i32, month: u8) -> String {
    let months = date::MONTHS.get(lang);
    let name = months
        .get(usize::from(month).saturating_sub(1))
        .copied()
        .unwrap_or_default();
    words::month_year(lang, words::MonthYear { month: name, year })
}

/// Months counted from year 0, January 0: a month's place among the
/// picker's, to move by and compare.
fn month_index(year: i32, month: u8) -> i32 {
    year * 12 + i32::from(month) - 1
}

#[cfg(test)]
mod tests {
    use chrono::{FixedOffset, TimeZone};

    use super::*;

    fn paris(y: i32, m: u32, d: u32, h: u32, min: u32) -> Clock {
        Clock::Fixed(
            FixedOffset::east_opt(3600)
                .unwrap()
                .with_ymd_and_hms(y, m, d, h, min, 0)
                .unwrap(),
        )
    }

    #[test]
    fn the_choices_follow_the_clock() {
        let fr = Lang::French;
        let said = |clock: &Clock| -> Vec<(Pick, String)> {
            choices(clock)
                .into_iter()
                .map(|(pick, at)| (pick, pick.value(fr, at, clock.today())))
                .collect()
        };
        // The mockup's Thursday morning.
        let thursday = Clock::mockup();
        assert_eq!(
            said(&thursday),
            [
                (Pick::Tonight, "18:00".to_owned()),
                (Pick::Tomorrow, "ven. 9:00".to_owned()),
                (Pick::NextWeek, "lun. 30 nov., 9:00".to_owned()),
            ]
        );
        // An evening: no "Ce soir".
        let evening = paris(2026, 11, 26, 19, 30);
        assert_eq!(choices(&evening)[0].0, Pick::Tomorrow);
        // A Friday: tomorrow a Saturday, Monday in three days.
        let friday = paris(2026, 11, 27, 10, 0);
        assert_eq!(said(&friday)[1].1, "sam. 9:00");
        assert_eq!(said(&friday)[2].1, "lun. 30 nov., 9:00");
        // The 31st: tomorrow is next month, and next year.
        let last = paris(2026, 12, 31, 8, 0);
        assert_eq!(said(&last)[1].1, "ven. 9:00");
        assert_eq!(said(&last)[2].1, "lun. 4 janv. 2027, 9:00");
    }
}
