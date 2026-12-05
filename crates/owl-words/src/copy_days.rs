//! How long a first copy lasts under the daily budget, and the day it
//! should end (smoothness.md, section 2.3): "Avant de copier" and the copy
//! panel say it in the same words. The caller gives the estimate and, for
//! the end, the local days: no clock here.

use crate::when::{self, Day};
use crate::{Lang, copy_panel as words, number};

const DAY: u64 = 24 * 60 * 60;

/// "environ 6 jours, 2 Go par jour : la limite de Gmail", for `seconds`
/// under `budget` bytes a day. A copy under a day, which the budget does
/// not hold back, says its time alone: "environ 2 heures".
pub fn total(lang: Lang, seconds: u64, budget: u64, gmail: bool) -> String {
    with_budget(
        lang,
        number::duration(lang, seconds),
        seconds,
        budget,
        gmail,
    )
}

/// While the copy runs: "environ 6 jours encore, 2 Go par jour : la limite
/// de Gmail ; fin vers le mer. 9 déc.", `end` the local day it should end
/// (`None` while it is paused or stopped: no day to promise), `today`
/// the local day now.
pub fn left(
    lang: Lang,
    seconds: u64,
    budget: u64,
    gmail: bool,
    end: Option<Day>,
    today: Day,
) -> String {
    let left = words::left(lang, number::duration(lang, seconds));
    let days = with_budget(lang, left, seconds, budget, gmail);
    match end {
        Some(end) if seconds >= DAY => words::ends(
            lang,
            words::Ends {
                days,
                day: when::day(lang, end, today),
            },
        ),
        _ => days,
    }
}

fn with_budget(lang: Lang, duration: String, seconds: u64, budget: u64, gmail: bool) -> String {
    if seconds < DAY {
        return duration;
    }
    let budget = number::size(lang, budget);
    if gmail {
        words::days_gmail(lang, words::DaysGmail { duration, budget })
    } else {
        words::days(lang, words::Days { duration, budget })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUDGET: u64 = 2_000_000_000;

    #[test]
    fn the_days_the_budget_makes_and_the_day_it_ends() {
        let today = Day::new(2026, 12, 4).unwrap();
        let end = Day::new(2026, 12, 10).unwrap();
        let six = 6 * DAY;
        assert_eq!(
            total(Lang::French, six, BUDGET, true),
            "environ 6 jours, 2 Go par jour\u{202F}: la limite de Gmail"
        );
        assert_eq!(
            total(Lang::English, six, BUDGET, false),
            "about 6 days, 2 GB a day"
        );
        assert_eq!(total(Lang::English, 500, BUDGET, true), "under an hour");
        assert_eq!(
            left(Lang::English, six, BUDGET, true, Some(end), today),
            "about 6 days left, 2 GB a day: Gmail’s limit; done around Thu, Dec 10"
        );
        assert_eq!(
            left(Lang::French, six, BUDGET, true, None, today),
            "environ 6 jours encore, 2 Go par jour\u{202F}: la limite de Gmail"
        );
        assert_eq!(
            left(Lang::French, 5_000, BUDGET, true, Some(today), today),
            "environ 2 heures encore"
        );
    }
}
