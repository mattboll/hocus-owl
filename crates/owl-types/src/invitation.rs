//! A calendar invitation's facts (gmail-misses.md section 6.3): what the
//! attachments' worker reads of a `text/calendar` part, what the store
//! keeps as JSON, and what the window's card shows. Times are instants
//! (seconds since the epoch, UTC); the window formats them for people.

use serde::{Deserialize, Serialize};

/// The most attendees kept of one event; the rest are counted.
pub const MAX_ATTENDEES: usize = 500;

/// One VEVENT of a calendar part.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invitation {
    pub method: Method,
    pub uid: String,
    /// `SEQUENCE`, 0 when absent: a REQUEST with a higher one updates.
    pub sequence: u32,
    /// `RECURRENCE-ID` as written: one instance of a recurring event.
    pub recurrence_id: Option<String>,
    pub summary: String,
    pub when: Option<When>,
    pub rule: Option<Rule>,
    pub location: Option<String>,
    pub organizer: Option<Person>,
    /// At most [`MAX_ATTENDEES`], in the ICS's order.
    pub attendees: Vec<Person>,
    /// Attendees past [`MAX_ATTENDEES`].
    pub more_attendees: u32,
}

/// The iTIP method: the part's, else the calendar's `METHOD`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    Request,
    Cancel,
    Reply,
    /// Not an invitation: an event published, no answer.
    Publish,
    /// Missing, or another (`COUNTER`, `REFRESH`…).
    Other,
}

impl Method {
    /// As the store keeps it.
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Request => "request",
            Method::Cancel => "cancel",
            Method::Reply => "reply",
            Method::Publish => "publish",
            Method::Other => "other",
        }
    }

    /// From an iTIP `METHOD` value, any case.
    pub fn parse(s: &str) -> Method {
        match s.trim().to_ascii_uppercase().as_str() {
            "REQUEST" => Method::Request,
            "CANCEL" => Method::Cancel,
            "REPLY" => Method::Reply,
            "PUBLISH" => Method::Publish,
            _ => Method::Other,
        }
    }
}

/// When the event is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct When {
    /// An instant; for an all-day or floating event, its wall time read
    /// as UTC.
    pub start: i64,
    /// Exclusive; for an all-day event, the day after its last.
    pub end: Option<i64>,
    pub all_day: bool,
    /// No zone and no `Z`: the same wall time wherever one is.
    pub floating: bool,
    /// The event's own zone, when it named one.
    pub zone: Option<Zone>,
}

/// The zone an event was written in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Zone {
    /// Its IANA name (`America/New_York`), a Windows name read through
    /// CLDR's table; `None` when only its `VTIMEZONE` said its offsets.
    pub iana: Option<String>,
    /// Seconds east of UTC at the event's start.
    pub offset: i32,
}

/// Someone of the event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub name: Option<String>,
    /// Lower case, without `mailto:`.
    pub address: String,
    pub answer: Answer,
}

/// An attendee's `PARTSTAT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Yes,
    No,
    Maybe,
    /// `NEEDS-ACTION`, or none.
    None,
    Delegated,
}

impl Answer {
    pub fn parse(s: &str) -> Answer {
        match s.trim().to_ascii_uppercase().as_str() {
            "ACCEPTED" => Answer::Yes,
            "DECLINED" => Answer::No,
            "TENTATIVE" => Answer::Maybe,
            "DELEGATED" => Answer::Delegated,
            _ => Answer::None,
        }
    }
}

/// An `RRULE` as data; the window says the common ones in words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub freq: Freq,
    /// 1 when absent.
    pub interval: u32,
    /// `BYDAY`'s days, Monday 0 to Sunday 6; a day with a number (`2MO`)
    /// makes the rule [`Rule::plain`]'s exception.
    pub days: Vec<u8>,
    pub count: Option<u32>,
    /// An instant, or a day read as UTC.
    pub until: Option<i64>,
    /// No part the window cannot say (`BYSETPOS`, `BYMONTHDAY` lists, a
    /// numbered `BYDAY`…).
    pub plain: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
    Other,
}
