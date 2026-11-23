//! What time it is where the user is: the lists' day headers and times
//! read it. The system's, or a fixed moment for the screenshots and the
//! tests (they run under `TZ=UTC`; the mockup's world is in Paris).

use chrono::{DateTime, Datelike, FixedOffset, Local, TimeZone, Timelike};
use owl_words::when::{Day, Moment};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Clock {
    /// The system's time and zone.
    #[default]
    System,
    /// Always this moment, in its offset.
    Fixed(DateTime<FixedOffset>),
}

impl Clock {
    /// The mockup's now: Thursday 26 November 2026, 8:52 in Paris.
    pub fn mockup() -> Clock {
        FixedOffset::east_opt(3600)
            .and_then(|paris| paris.with_ymd_and_hms(2026, 11, 26, 8, 52, 0).single())
            .map_or(Clock::System, Clock::Fixed)
    }

    /// Now, here.
    pub fn now(&self) -> Moment {
        match self {
            Clock::System => moment(Some(Local::now())),
            Clock::Fixed(at) => moment(Some(*at)),
        }
        .unwrap_or(Moment {
            day: Day::from_days(0),
            hour: 0,
            minute: 0,
        })
    }

    /// Today, here.
    pub fn today(&self) -> Day {
        self.now().day
    }

    /// `seconds` since the epoch as a local day and time; now when it is
    /// out of range.
    pub fn local(&self, seconds: i64) -> Moment {
        match self {
            Clock::System => moment(Local.timestamp_opt(seconds, 0).single()),
            Clock::Fixed(at) => moment(at.offset().timestamp_opt(seconds, 0).single()),
        }
        .unwrap_or_else(|| self.now())
    }
}

impl Clock {
    /// The instant a local day and time is here, seconds since the epoch;
    /// the earlier of two in a change of time, `None` for a time skipped.
    pub fn instant(&self, at: Moment) -> Option<i64> {
        let naive = chrono::NaiveDate::from_ymd_opt(
            at.day.year(),
            u32::from(at.day.month()),
            u32::from(at.day.day()),
        )?
        .and_hms_opt(u32::from(at.hour), u32::from(at.minute), 0)?;
        match self {
            Clock::System => Local
                .from_local_datetime(&naive)
                .earliest()
                .map(|at| at.timestamp()),
            Clock::Fixed(at) => at
                .offset()
                .from_local_datetime(&naive)
                .earliest()
                .map(|at| at.timestamp()),
        }
    }

    /// An instant the background process sends (RFC 3339, UTC), here.
    pub fn parse(&self, rfc3339: &str) -> Option<Moment> {
        let at = DateTime::parse_from_rfc3339(rfc3339).ok()?;
        Some(self.local(at.timestamp()))
    }
}

fn moment<Z: TimeZone>(at: Option<DateTime<Z>>) -> Option<Moment> {
    let at = at?;
    Some(Moment {
        day: Day::new(at.year(), at.month() as u8, at.day() as u8)?,
        hour: at.hour() as u8,
        minute: at.minute() as u8,
    })
}
