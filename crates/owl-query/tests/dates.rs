//! Dates as typed, ages, and the caller's local day.

use owl_query::{Clock, Day, Term};

use crate::clock;

fn after(value: &str, clock: Clock) -> String {
    let input = format!("after:{value}");
    match owl_query::parse(&input, clock) {
        Ok(query) => match &query.parts()[..] {
            [part] => match part.term {
                Term::After(day) => day.to_string(),
                ref other => panic!("{input:?}: {other:?}"),
            },
            parts => panic!("{input:?}: {parts:?}"),
        },
        Err(e) => panic!("{input:?} refused: {e}"),
    }
}

fn day(y: i32, m: u8, d: u8) -> Clock {
    Clock::new(Day::new(y, m, d).unwrap())
}

#[test]
fn every_written_form_is_its_first_day() {
    let table = [
        ("2024-03-05", "2024-03-05"),
        ("2024/03/05", "2024-03-05"),
        ("05/03/2024", "2024-03-05"),
        ("5.3.2024", "2024-03-05"),
        ("05.03.2024", "2024-03-05"),
        ("2024-03", "2024-03-01"),
        ("2024", "2024-01-01"),
        ("03/2024", "2024-03-01"),
        ("29/02/2024", "2024-02-29"),
        ("mars 2024", "2024-03-01"),
        ("\"5 mars 2024\"", "2024-03-05"),
        ("5 mars 2024", "2024-03-05"),
        ("1er mars 2024", "2024-03-01"),
        ("march 2024", "2024-03-01"),
        ("\"5 March 2024\"", "2024-03-05"),
        ("févr. 2024", "2024-02-01"),
        ("fevrier 2024", "2024-02-01"),
        ("Février 2024", "2024-02-01"),
        // The same name, decomposed as macOS writes it.
        ("Fe\u{301}vrier 2024", "2024-02-01"),
        ("feb 2024", "2024-02-01"),
        ("août 2024", "2024-08-01"),
        ("aout 2024", "2024-08-01"),
        ("déc. 2023", "2023-12-01"),
        ("sept 2023", "2023-09-01"),
        ("mai 2024", "2024-05-01"),
        ("may 2024", "2024-05-01"),
        ("aujourd'hui", "2026-11-21"),
        ("aujourd’hui", "2026-11-21"),
        ("today", "2026-11-21"),
        ("Hier", "2026-11-20"),
        ("yesterday", "2026-11-20"),
    ];
    for (typed, expected) in table {
        assert_eq!(after(typed, clock()), expected, "{typed:?}");
    }
}

#[test]
fn a_date_without_quotes_takes_only_the_words_it_needs() {
    assert_eq!(
        crate::parsed("after:mars 2024 devis", clock()),
        ["after:after(2024-03-01) 0..15", "word(devis) 16..21"]
    );
    assert_eq!(
        crate::parsed("after:2024 mars", clock()),
        ["after:after(2024-01-01) 0..10", "word(mars) 11..15"]
    );
}

#[test]
fn ages_count_back_from_today() {
    let table = [
        ("older_than:1d", "before(2026-11-20)"),
        ("older_than:2j", "before(2026-11-19)"),
        ("older_than:3w", "before(2026-10-31)"),
        ("older_than:1m", "before(2026-10-21)"),
        ("older_than:9M", "before(2026-02-21)"),
        ("older_than:1y", "before(2025-11-21)"),
        ("older_than:2a", "before(2024-11-21)"),
        ("newer_than:0d", "after(2026-11-21)"),
    ];
    for (input, expected) in table {
        let parts = crate::parsed(input, clock());
        let shown = parts[0]
            .split(':')
            .nth(1)
            .unwrap()
            .split(' ')
            .next()
            .unwrap();
        assert_eq!(shown, expected, "{input:?}");
    }
}

#[test]
fn a_month_back_from_a_long_month_ends_on_the_shorter_one() {
    assert_eq!(
        crate::parsed("newer_than:1m", day(2026, 3, 31)),
        ["newer_than:after(2026-02-28) 0..13"]
    );
    assert_eq!(
        crate::parsed("older_than:1y", day(2024, 2, 29)),
        ["older_than:before(2023-02-28) 0..13"]
    );
}

/// The same instants under `TZ=UTC` and `TZ=Europe/Paris`: the caller
/// gives the offset its time zone has then, and today is that local day.
#[test]
fn today_is_the_local_day_under_utc_and_europe_paris() {
    // 2026-11-21T23:30:00Z: Paris is at +01:00, already the 22nd.
    let late_november = 1_795_303_800;
    // 2026-07-14T22:30:00Z: Paris is at +02:00 (summer time), the 15th.
    let summer_night = 1_784_068_200;
    let table = [
        (late_november, 0, "2026-11-21", "2026-11-20"),
        (late_november, 3600, "2026-11-22", "2026-11-21"),
        (summer_night, 0, "2026-07-14", "2026-07-13"),
        (summer_night, 7200, "2026-07-15", "2026-07-14"),
    ];
    for (instant, offset, today, yesterday) in table {
        let clock = Clock::at(instant, offset);
        assert_eq!(clock.today().to_string(), today);
        assert_eq!(after("today", clock), today);
        assert_eq!(after("aujourd'hui", clock), today);
        assert_eq!(after("hier", clock), yesterday);
        assert_eq!(
            crate::parsed("newer_than:1d", clock),
            [format!("newer_than:after({yesterday}) 0..13")]
        );
        // A written date is a local day whatever the offset: the store
        // turns it into an instant.
        assert_eq!(after("05/03/2024", clock), "2024-03-05");
    }
}

#[test]
fn days_check_the_calendar() {
    assert!(Day::new(2024, 2, 29).is_some());
    assert!(Day::new(2023, 2, 29).is_none());
    assert!(Day::new(2000, 2, 29).is_some());
    assert!(Day::new(1900, 2, 29).is_none());
    assert!(Day::new(2024, 4, 31).is_none());
    assert!(Day::new(2024, 0, 1).is_none());
    assert_eq!(Clock::at(0, 0).today().to_string(), "1970-01-01");
    assert_eq!(Clock::at(-1, 0).today().to_string(), "1969-12-31");
}
