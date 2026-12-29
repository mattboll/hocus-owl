//! Plus tard in the window (triage.md, section 8, amended for #129): the
//! picker's choices under the clock ("Ce soir" before 17:00, "Demain
//! matin", "La semaine prochaine"), each on its own key whatever the hour,
//! with its date in words; `4`, its chooser in the same popover (a month
//! to pick a day in, up to five years ahead, four hours and a typed one,
//! the button saying when it comes back); the popover hung under what
//! opened it, and described for screen readers; and how a time to come
//! back is said, in a toast and on a row.

use iced::widget::{Id, Space, column, container, row};
use iced::{Alignment, Length, Padding};
use owl_types::ConversationId;
use owl_words::when::{self, Day, Moment, days_in_month};
use owl_words::{Lang, date, later as words};

use crate::a11y::{Acts, Node, Role, join};
use crate::clock::Clock;
use crate::search::HitId;
use crate::theme::Look;
use crate::ui;

/// "Ce soir" is offered before this hour.
const EVENING_BEFORE: u8 = 17;
const EVENING: u8 = 18;
const MORNING: u8 = 9;
/// The chooser reaches this many years ahead.
const YEARS: i32 = 5;

/// The picker's keys, by rank: each line keeps its own whatever the hour
/// (choice 14), so `1` does nothing after 17:00 and `4` is always the
/// chooser.
pub const KEYS: [&str; 4] = ["1", "2", "3", "4"];
/// The chooser's rank among the keys.
const CHOOSER: usize = 3;

/// The chooser's hours beside its field: a click acts at once.
pub const HOURS: [u8; 4] = [9, 12, 14, 18];

/// The chooser's typed hour, as its widget knows it: what focuses it when
/// the chooser opens, what a test types into.
pub fn hour_field() -> Id {
    Id::new("later-hour")
}

/// A choice with its time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    Tonight,
    Tomorrow,
    NextWeek,
}

/// The picker's timed choices at `now`, in order: the chooser comes after
/// them.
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

/// The days the chooser offers: from today (an hour gone today means
/// tomorrow) to five years ahead.
pub fn reach(clock: &Clock) -> (Day, Day) {
    let today = clock.today();
    let year = today.year() + YEARS;
    let last_day = today.day().min(days_in_month(year, today.month()));
    let last = Day::new(year, today.month(), last_day).unwrap_or(today);
    (today, last)
}

/// An hour as typed: `14`, `14:30`, `14h30`, `1430`, `9`; empty is 9:00.
/// `None` for what is not an hour from 0:00 to 23:59.
pub fn typed_hour(typed: &str) -> Option<(u8, u8)> {
    let typed: String = typed
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    if typed.is_empty() {
        return Some((MORNING, 0));
    }
    let typed = typed.strip_suffix('h').unwrap_or(&typed);
    if !typed
        .chars()
        .all(|c| c.is_ascii_digit() || ":h.".contains(c))
    {
        return None;
    }
    // ASCII from here: cut anywhere.
    let (hour, minute) = match typed.find([':', 'h', '.']) {
        Some(at) => (&typed[..at], &typed[at + 1..]),
        None => match typed.len() {
            1 | 2 => (typed, "00"),
            3 => typed.split_at(1),
            4 => typed.split_at(2),
            _ => return None,
        },
    };
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    if !(1..=2).contains(&hour.len()) || minute.len() != 2 || !digits(hour) || !digits(minute) {
        return None;
    }
    let (hour, minute) = (hour.parse::<u8>().ok()?, minute.parse::<u8>().ok()?);
    (hour < 24 && minute < 60).then_some((hour, minute))
}

/// When `day` at `hour` comes back: a time not after the current minute
/// (today's, then) is that hour tomorrow.
pub fn coming(day: Day, (hour, minute): (u8, u8), now: Moment) -> Moment {
    let at = Moment { day, hour, minute };
    if at <= now {
        Moment {
            day: Day::from_days(day.to_days() + 1),
            ..at
        }
    } else {
        at
    }
}

/// An hour on the clock, as the chooser writes it: `9:00`.
fn hour_words(lang: Lang, hour: u8) -> String {
    date::time(lang, date::Time { hour, minute: 0 })
}

impl Pick {
    /// Its rank among the keys: "Ce soir" is `1`, absent or not.
    pub fn rank(self) -> usize {
        match self {
            Pick::Tonight => 0,
            Pick::Tomorrow => 1,
            Pick::NextWeek => 2,
        }
    }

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

/// A move of the chooser's day, from its keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    /// `←` `→` a day, `↑` `↓` a week.
    Days(i64),
    /// `Page↑` `Page↓`.
    Months(i32),
}

/// What the picker tells the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Msg {
    Open(From),
    /// Its ✕, Escape, a press outside it.
    Close,
    Choose(Pick),
    /// "Choisir le jour et l'heure…": the chooser, today chosen.
    Chooser,
    /// The calendar's arrows: the month shown, a month before or after.
    Month(i32),
    /// A day pressed: chosen.
    Day(Day),
    /// The chooser's keys: the day moved, the month following.
    Move(Move),
    /// The hour typed.
    Hour(String),
    /// One of the four hours: Plus tard at once, on the day chosen.
    At(u8),
    /// The chooser's button, or `↵`.
    Go,
    /// `1` to `4`: the line of that rank.
    Key(usize),
}

/// The chooser, open in the picker: the day chosen, the month shown, the
/// hour typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chooser {
    pub day: Day,
    /// A year and 1 to 12.
    pub month: (i32, u8),
    pub hour: String,
}

impl Chooser {
    fn new(today: Day) -> Chooser {
        Chooser {
            day: today,
            month: (today.year(), today.month()),
            hour: String::new(),
        }
    }

    /// When it comes back, as the button says it; `None` while the hour
    /// typed is not one.
    pub fn when(&self, clock: &Clock) -> Option<Moment> {
        typed_hour(&self.hour).map(|hour| coming(self.day, hour, clock.now()))
    }

    /// `day` chosen, within reach; its month shown.
    pub fn choose(&mut self, day: Day, clock: &Clock) {
        let (first, last) = reach(clock);
        self.day = day.clamp(first, last);
        self.month = (self.day.year(), self.day.month());
    }

    /// The day moved by the keys, within reach; its month shown.
    pub fn move_day(&mut self, by: Move, clock: &Clock) {
        let day = match by {
            Move::Days(n) => Day::from_days(self.day.to_days() + n),
            Move::Months(n) => {
                let (year, month) = from_index(month_index(self.day.year(), self.day.month()) + n);
                let last = days_in_month(year, month);
                Day::new(year, month, self.day.day().min(last)).unwrap_or(self.day)
            }
        };
        self.choose(day, clock);
    }

    /// The month shown, `by` months on, within reach; the day stays.
    pub fn move_month(&mut self, by: i32, clock: &Clock) {
        let (low, high) = self.months(clock);
        let at = month_index(self.month.0, self.month.1) + by;
        self.month = from_index(at.clamp(low, high));
    }

    /// The first and last months within reach, as [`month_index`]es.
    fn months(&self, clock: &Clock) -> (i32, i32) {
        let (first, last) = reach(clock);
        (
            month_index(first.year(), first.month()),
            month_index(last.year(), last.month()),
        )
    }

    /// Whether the calendar's arrows lead anywhere: before, after.
    fn arrows(&self, clock: &Clock) -> (bool, bool) {
        let (low, high) = self.months(clock);
        let at = month_index(self.month.0, self.month.1);
        (at > low, at < high)
    }

    /// The button's words: "Revient aujourd'hui 14:00", or what an hour
    /// is when the one typed is not.
    pub fn go_words(&self, lang: Lang, clock: &Clock) -> String {
        match self.when(clock) {
            Some(at) => words::go(lang, said(lang, at, clock.today())),
            None => words::NO_HOUR.get(lang).to_owned(),
        }
    }

    /// The mockup's `.cal` from Sprint 7: the month, the row of hours and
    /// the field, the button.
    fn view<'a, M: Clone + 'a>(
        &'a self,
        look: Look,
        lang: Lang,
        clock: &Clock,
        wrap: impl Fn(Msg) -> M + Clone + 'a,
    ) -> iced::Element<'a, M> {
        let (year, month) = self.month;
        let (earlier, later) = self.arrows(clock);
        let initials = words::DAY_LETTERS.get(lang);
        let initials: [&str; 7] =
            std::array::from_fn(|i| initials.get(i).copied().unwrap_or_default());
        let wrap_day = wrap.clone();
        let calendar = ui::calendar(
            look,
            year,
            month,
            month_title(lang, year, month),
            initials,
            reach(clock),
            move |day| wrap_day(Msg::Day(day)),
        )
        .arrows(
            (
                ui::hint(words::PREVIOUS_MONTH.get(lang)),
                earlier.then(|| wrap(Msg::Month(-1))),
            ),
            (
                ui::hint(words::NEXT_MONTH.get(lang)),
                later.then(|| wrap(Msg::Month(1))),
            ),
        )
        .today(clock.today())
        .chosen(self.day);

        // `.hrow`: the four hours, the field at the right.
        let mut hours = row![].spacing(4).align_y(Alignment::Center);
        for hour in HOURS {
            hours = hours.push(
                ui::button(look, hour_words(lang, hour))
                    .width(46)
                    .on_press(wrap(Msg::At(hour))),
            );
        }
        let wrap_typed = wrap.clone();
        hours = hours.push(Space::new().width(Length::Fill)).push(
            ui::field(look, "", &self.hour)
                .id(hour_field())
                .placeholder(hour_words(lang, MORNING))
                .short(62.0)
                .on_input(move |typed| wrap_typed(Msg::Hour(typed))),
        );

        let go = ui::button(look, self.go_words(lang, clock))
            .primary()
            .large()
            .width(Length::Fill);
        let go = match self.when(clock) {
            Some(_) => go.on_press(wrap(Msg::Go)),
            None => go,
        };
        column![
            calendar,
            container(column![
                ui::banner::rule(look.t.div),
                container(hours).padding(Padding::default().top(8.0)),
            ])
            .padding(Padding::default().top(6.0)),
            container(go).padding(Padding::default().top(8.0)),
        ]
        .padding(Padding {
            top: 4.0,
            right: 6.0,
            bottom: 6.0,
            left: 6.0,
        })
        .into()
    }

    /// The chooser for screen readers: the month's arrows, the days as a
    /// grid of weeks, each day named in full, the hours, the field, the
    /// button's words.
    fn accessible(&self, lang: Lang, clock: &Clock, acts: &mut Acts<Msg>) -> Vec<Node> {
        let today = clock.today();
        let (first, last) = reach(clock);
        let (year, month) = self.month;
        let (earlier, later) = self.arrows(clock);
        let mut nodes = Vec::new();
        for (key, words, open, by) in [
            ("later:previous-month", words::PREVIOUS_MONTH, earlier, -1),
            ("later:next-month", words::NEXT_MONTH, later, 1),
        ] {
            let node = Node::new(key, Role::Button, words.get(lang)).disabled(!open);
            nodes.push(if open {
                acts.click(node, Msg::Month(by))
            } else {
                node
            });
        }
        // The weeks from Monday, as the calendar draws them.
        let blanks = Day::new(year, month, 1).map_or(0, Day::weekday);
        let mut weeks: Vec<Vec<Node>> = Vec::new();
        for d in 1..=days_in_month(year, month) {
            let Some(day) = Day::new(year, month, d) else {
                continue;
            };
            let mut name = when::long_day(lang, day, today);
            if day == today {
                name = words::today_named(lang, name);
            }
            let open = day >= first && day <= last;
            let cell = Node::new(format!("later:day:{d}"), Role::Cell, name)
                .selected(day == self.day)
                .disabled(!open);
            let cell = if open {
                acts.click(cell, Msg::Day(day))
            } else {
                cell
            };
            let week = (blanks + usize::from(d) - 1) / 7;
            if weeks.len() <= week {
                weeks.push(Vec::new());
            }
            if let Some(days) = weeks.last_mut() {
                days.push(cell);
            }
        }
        nodes.push(
            Node::new("later:days", Role::Grid, month_title(lang, year, month)).children(
                weeks.into_iter().enumerate().map(|(n, days)| {
                    Node::new(format!("later:week:{n}"), Role::GridRow, "").children(days)
                }),
            ),
        );
        for hour in HOURS {
            let node = Node::new(
                format!("later:at:{hour}"),
                Role::Button,
                hour_words(lang, hour),
            );
            nodes.push(acts.click(node, Msg::At(hour)));
        }
        nodes.push(
            Node::new("later:hour", Role::TextField, words::HOUR.get(lang))
                .value(self.hour.clone())
                .describe(hour_words(lang, MORNING)),
        );
        let go = Node::new("later:go", Role::Button, self.go_words(lang, clock));
        nodes.push(match self.when(clock) {
            Some(_) => acts.click(go, Msg::Go),
            None => go.disabled(true),
        });
        nodes
    }
}

/// The picker open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picker {
    pub from: From,
    /// How many conversations it sets aside: its title counts them.
    pub n: u64,
    /// Its chooser, once asked for: it replaces the list.
    pub chooser: Option<Chooser>,
}

impl Picker {
    pub fn new(from: From, n: u64) -> Picker {
        Picker {
            from,
            n,
            chooser: None,
        }
    }

    /// The chooser, today chosen, no hour typed.
    pub fn open_chooser(&mut self, clock: &Clock) {
        self.chooser = Some(Chooser::new(clock.today()));
    }

    /// What `1` to `4` asks, while the list shows: a timed choice, the
    /// chooser, or nothing ("Ce soir" after 17:00).
    pub fn key(&self, rank: usize, clock: &Clock) -> Option<Msg> {
        if self.chooser.is_some() {
            return None;
        }
        if rank == CHOOSER {
            return Some(Msg::Chooser);
        }
        choices(clock)
            .into_iter()
            .find(|(pick, _)| pick.rank() == rank)
            .map(|(pick, _)| Msg::Choose(pick))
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
        &'a self,
        look: Look,
        lang: Lang,
        clock: &Clock,
        wrap: impl Fn(Msg) -> M + Clone + 'a,
    ) -> iced::Element<'a, M> {
        let today = clock.today();
        let close = ui::hint(owl_words::toast::CLOSE.get(lang)).key(crate::shortcut::escape(lang));
        let mut card = ui::popover(look, self.title(lang), close, wrap(Msg::Close));
        match &self.chooser {
            None => {
                for (pick, at) in choices(clock) {
                    card = card.push(
                        ui::popover::choice(look, pick.words(lang), wrap(Msg::Choose(pick)))
                            .key(KEYS[pick.rank()])
                            .value(pick.value(lang, at, today)),
                    );
                }
                card = card.push(
                    ui::popover::choice(look, words::CHOOSE.get(lang), wrap(Msg::Chooser))
                        .key(KEYS[CHOOSER]),
                );
            }
            Some(chooser) => card = card.push(chooser.view(look, lang, clock, wrap)),
        }
        card.foot(words::FOOT.get(lang)).into()
    }

    /// The popover for screen readers: a modal dialog with its lines, or
    /// its chooser, and the fact under them.
    pub fn accessible(&self, lang: Lang, clock: &Clock, acts: &mut Acts<Msg>) -> Node {
        let mut dialog = Node::new("later", Role::Dialog, self.title(lang));
        match &self.chooser {
            None => {
                let today = clock.today();
                for (pick, at) in choices(clock) {
                    let node = Node::new(
                        format!("later:{}", KEYS[pick.rank()]),
                        Role::Button,
                        join(&[pick.words(lang), &pick.value(lang, at, today)]),
                    );
                    dialog = dialog.child(acts.click(node, Msg::Choose(pick)));
                }
                let node = Node::new(
                    format!("later:{}", KEYS[CHOOSER]),
                    Role::Button,
                    words::CHOOSE.get(lang),
                );
                dialog = dialog.child(acts.click(node, Msg::Chooser));
            }
            Some(chooser) => dialog = dialog.children(chooser.accessible(lang, clock, acts)),
        }
        let close = Node::new(
            "later:close",
            Role::Button,
            owl_words::toast::CLOSE.get(lang),
        )
        .shortcut(lang, crate::shortcut::escape(lang));
        dialog
            .child(Node::new("later:foot", Role::Label, words::FOOT.get(lang)))
            .child(acts.click(close, Msg::Close))
    }

    /// Where a screen reader's focus is: the chooser's field, focused when
    /// it opens, else the popover.
    pub fn focus(&self) -> &'static str {
        if self.chooser.is_some() {
            "later:hour"
        } else {
            "later"
        }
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

/// A [`month_index`] back to a year and 1 to 12.
fn from_index(index: i32) -> (i32, u8) {
    (index.div_euclid(12), (index.rem_euclid(12) + 1) as u8)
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

    #[test]
    fn the_keys_are_fixed_whatever_the_hour() {
        let picker = Picker::new(From::Batch, 1);
        let morning = Clock::mockup();
        let evening = paris(2026, 11, 26, 19, 30);
        assert_eq!(picker.key(0, &morning), Some(Msg::Choose(Pick::Tonight)));
        assert_eq!(picker.key(0, &evening), None, "no Ce soir after 17:00");
        assert_eq!(picker.key(1, &evening), Some(Msg::Choose(Pick::Tomorrow)));
        assert_eq!(picker.key(3, &evening), Some(Msg::Chooser));
        let mut open = picker.clone();
        open.open_chooser(&evening);
        assert_eq!(open.key(1, &evening), None, "the chooser's field has them");
    }

    #[test]
    fn an_hour_is_typed_in_any_of_its_forms() {
        for (typed, hour) in [
            ("", Some((9, 0))),
            ("14", Some((14, 0))),
            ("9", Some((9, 0))),
            ("14:30", Some((14, 30))),
            ("14h30", Some((14, 30))),
            ("14H30", Some((14, 30))),
            ("14h", Some((14, 0))),
            ("14.30", Some((14, 30))),
            ("1430", Some((14, 30))),
            ("930", Some((9, 30))),
            (" 8 : 05 ", Some((8, 5))),
            ("0", Some((0, 0))),
            ("23:59", Some((23, 59))),
            ("25", None),
            ("24", None),
            ("14:75", None),
            ("14:3", None),
            ("14:", None),
            ("h", None),
            ("12345", None),
            ("midi", None),
            ("١٤", None),
        ] {
            assert_eq!(typed_hour(typed), hour, "{typed:?}");
        }
    }

    #[test]
    fn a_time_gone_today_is_that_hour_tomorrow() {
        let clock = Clock::mockup(); // 8:52
        let today = clock.today();
        let mut chooser = Chooser::new(today);
        let at = |c: &Chooser| c.go_words(Lang::French, &clock);
        chooser.hour = "14".to_owned();
        assert_eq!(at(&chooser), "Revient aujourd’hui 14:00");
        chooser.hour = "8".to_owned();
        assert_eq!(at(&chooser), "Revient demain 8:00");
        // The current minute is gone too.
        chooser.hour = "8:52".to_owned();
        assert_eq!(at(&chooser), "Revient demain 8:52");
        chooser.hour = "8:53".to_owned();
        assert_eq!(at(&chooser), "Revient aujourd’hui 8:53");
        // On a later day every hour is to come.
        chooser.move_day(Move::Days(1), &clock);
        chooser.hour = "8".to_owned();
        assert_eq!(at(&chooser), "Revient demain 8:00");
        chooser.move_day(Move::Days(3), &clock);
        chooser.hour = String::new();
        assert_eq!(at(&chooser), "Revient lun. 30 nov., 9:00");
        chooser.hour = "25".to_owned();
        assert_eq!(at(&chooser), "Une heure de 0:00 à 23:59");
        assert_eq!(chooser.when(&clock), None);
    }

    #[test]
    fn the_day_moves_within_reach_and_the_month_follows() {
        let clock = Clock::mockup(); // Thursday 26 November 2026
        let today = clock.today();
        let mut chooser = Chooser::new(today);
        // Before today: today.
        chooser.move_day(Move::Days(-1), &clock);
        assert_eq!(chooser.day, today);
        chooser.move_day(Move::Days(-7), &clock);
        assert_eq!(chooser.day, today);
        // A week on: December, shown.
        chooser.move_day(Move::Days(7), &clock);
        assert_eq!(chooser.day, Day::new(2026, 12, 3).unwrap());
        assert_eq!(chooser.month, (2026, 12));
        // A month back from 31 January: the last of February.
        chooser.choose(Day::new(2027, 1, 31).unwrap(), &clock);
        chooser.move_day(Move::Months(1), &clock);
        assert_eq!(chooser.day, Day::new(2027, 2, 28).unwrap());
        // Five years at most.
        chooser.move_day(Move::Months(100), &clock);
        assert_eq!(chooser.day, Day::new(2031, 11, 26).unwrap());
        // The arrows show a month, the day stays.
        chooser.move_month(-100, &clock);
        assert_eq!(chooser.month, (2026, 11));
        assert_eq!(chooser.day, Day::new(2031, 11, 26).unwrap());
    }
}
