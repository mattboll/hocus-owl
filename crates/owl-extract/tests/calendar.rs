//! Calendar parts read by the worker (gmail-misses.md sections 6.3 and
//! 6.5): each fixture's summary, as the background process gets it, and
//! the limits.

use owl_extract::{Calendar, Hint, Limits, Outcome, extract};
use owl_types::invitation::{Answer, Freq, Invitation, Method};

/// Each calendar part of the fixture `name`, as the worker reads it.
fn parts(name: &str) -> Vec<Outcome> {
    let path = owl_bench::fixture("invitations").join(name);
    let raw = std::fs::read(path).unwrap();
    let owl_mime::Parsed::Read(message) = owl_mime::parse(&raw, 0) else {
        panic!("{name} does not parse");
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let program = owl_bench::ours(owl_extract::PROGRAM);
    message
        .attachments
        .iter()
        .filter(|a| a.mime_type == "text/calendar" || a.mime_type == "application/ics")
        .map(|a| {
            let bytes = owl_mime::attachment_bytes(&raw, &a.part).unwrap();
            let hint = Hint::new(&a.mime_type, a.name.as_deref());
            runtime
                .block_on(extract(&program, &bytes, &hint, &Limits::default()))
                .unwrap()
        })
        .collect()
}

fn calendar(outcome: &Outcome) -> &Calendar {
    match outcome {
        Outcome::Calendar(c) => c,
        other => panic!("no calendar: {other:?}"),
    }
}

fn only(name: &str) -> Invitation {
    let parts = parts(name);
    assert_eq!(parts.len(), 1, "{name}: {parts:?}");
    let events = &calendar(&parts[0]).events;
    assert_eq!(events.len(), 1, "{name}");
    events[0].clone()
}

/// 2026-12-03 13:00 UTC.
const THURSDAY_14H_PARIS: i64 = 1_796_302_800;

#[test]
fn outlook_s_request_without_charset_and_its_windows_zone() {
    let e = only("inbox-inv-01-outlook.eml");
    assert_eq!(e.method, Method::Request);
    assert_eq!(e.uid, "revue-48@ondine.example");
    assert_eq!(e.summary, "Revue de sprint 48");
    let when = e.when.unwrap();
    assert_eq!(when.start, THURSDAY_14H_PARIS);
    assert_eq!(when.end, Some(THURSDAY_14H_PARIS + 3600));
    let zone = when.zone.unwrap();
    assert_eq!(zone.iana.as_deref(), Some("Europe/Paris"));
    assert_eq!(zone.offset, 3600);
    assert_eq!(
        e.location.as_deref(),
        Some("Salle Rhône, https://meet.example.com/kdr-wxyz-pqa")
    );
    assert_eq!(e.organizer.unwrap().name.as_deref(), Some("Claire Dumas"));
    assert_eq!(e.attendees.len(), 7);
    assert_eq!(e.attendees[1].address, "alex.martin@ondine.example");
    assert_eq!(e.attendees[1].answer, Answer::None);
    assert_eq!(e.attendees[3].answer, Answer::Maybe);
    assert_eq!(e.attendees[5].answer, Answer::No);
}

#[test]
fn google_s_inline_part_and_its_invite_ics_name_one_event() {
    let google = parts("inbox-inv-02-google.eml");
    assert_eq!(google.len(), 2, "the inline part and invite.ics");
    let inline = &calendar(&google[0]).events[0];
    let file = &calendar(&google[1]).events[0];
    assert_eq!(inline.uid, file.uid);
    assert_eq!(inline.sequence, 0);
    assert_eq!(inline.attendees[1].answer, Answer::Yes);
    let updated = parts("inbox-inv-03-update.eml");
    let update = calendar(&updated[0]).events[0].clone();
    assert_eq!(update.uid, inline.uid);
    assert_eq!(update.sequence, 1);
    assert_eq!(
        update.when.unwrap().start - inline.when.clone().unwrap().start,
        1800
    );
}

#[test]
fn a_cancel_a_reply_and_a_publish_in_new_york() {
    assert_eq!(only("inbox-inv-04-cancel.eml").method, Method::Cancel);
    let reply = only("inbox-inv-05-reply.eml");
    assert_eq!(reply.method, Method::Reply);
    assert_eq!(reply.attendees[0].name.as_deref(), Some("Gérard Lenoir"));
    assert_eq!(reply.attendees[0].answer, Answer::Yes);
    let publish = only("inbox-inv-06-publish.eml");
    assert_eq!(publish.method, Method::Publish);
    let when = publish.when.unwrap();
    let zone = when.zone.unwrap();
    assert_eq!(zone.iana.as_deref(), Some("America/New_York"));
    assert_eq!(zone.offset, -5 * 3600);
    // 9:00 in New York is 14:00 UTC.
    assert_eq!(when.start % 86_400, 14 * 3600);
}

#[test]
fn a_weekly_rule_with_an_instance_moved_and_an_all_day_event() {
    let parts = parts("inbox-inv-07-weekly.eml");
    let events = &calendar(&parts[0]).events;
    assert_eq!(events.len(), 2);
    let rule = events[0].rule.clone().unwrap();
    assert_eq!(rule.freq, Freq::Weekly);
    assert_eq!(rule.days, vec![1, 3]);
    assert!(rule.plain && rule.until.is_some() && rule.count.is_none());
    assert_eq!(events[1].recurrence_id.as_deref(), Some("20261210T091500"));
    let day = only("inbox-inv-08-all-day.eml").when.unwrap();
    assert!(day.all_day && day.zone.is_none());
    assert_eq!(day.end.unwrap() - day.start, 2 * 86_400);
}

#[test]
fn a_broken_ics_gives_no_event_its_text_only() {
    let parts = parts("inbox-inv-09-broken.eml");
    assert_eq!(parts.len(), 1);
    assert!(matches!(&parts[0], Outcome::Text(_)), "{:?}", parts[0]);
}

#[test]
fn the_limits_attendees_and_size() {
    let mut ics = String::from(
        "BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nUID:big@example.com\r\n\
         DTSTART:20261203T130000Z\r\nSUMMARY:Assemblée\r\n",
    );
    for n in 0..501 {
        ics.push_str(&format!("ATTENDEE:mailto:p{n}@example.com\r\n"));
    }
    ics.push_str("END:VEVENT\r\nEND:VCALENDAR\r\n");
    let (events, _) = owl_extract::calendar::read(ics.as_bytes()).unwrap();
    assert_eq!(events[0].attendees.len(), 500);
    assert_eq!(events[0].more_attendees, 1);
    let mut huge = ics.into_bytes();
    huge.resize(owl_extract::calendar::MAX_ICS + 1, b' ');
    assert!(owl_extract::calendar::read(&huge).is_none());
    // Garbage, and a zone no one knows: no panic.
    assert!(owl_extract::calendar::read(b"\xff\xfe:::;;;\r\n BEGIN").is_none());
    let unknown = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:u@example.com\r\n\
         DTSTART;TZID=Nowhere/Atlantis:20261203T130000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let (events, _) = owl_extract::calendar::read(unknown.as_bytes()).unwrap();
    assert!(events[0].when.as_ref().unwrap().floating);
}

#[test]
fn the_system_s_time_zone_database_is_there() {
    // Zones are read from tzdata (gmail-misses.md section 6): without it
    // every invitation's time would float, and the tests above fail on it.
    assert!(
        !jiff::tz::db().is_definitively_empty(),
        "no time-zone database: install tzdata (/usr/share/zoneinfo)"
    );
}

#[test]
fn a_windows_zone_cldr_names_by_an_old_name() {
    // CLDR's table says Asia/Calcutta, a link tzdata-legacy alone keeps:
    // read as Asia/Kolkata, with no VTIMEZONE to fall back on.
    let ics = "BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nUID:kolkata@example.com\r\n\
               DTSTART;TZID=India Standard Time:20270115T093000\r\nSUMMARY:Stand-up\r\n\
               END:VEVENT\r\nEND:VCALENDAR\r\n";
    let (events, _) = owl_extract::calendar::read(ics.as_bytes()).unwrap();
    let when = events[0].when.as_ref().unwrap();
    let zone = when.zone.as_ref().unwrap();
    assert_eq!(zone.iana.as_deref(), Some("Asia/Kolkata"));
    assert_eq!(zone.offset, 5 * 3600 + 1800);
    // 9:30 in Kolkata is 4:00 UTC.
    assert_eq!(when.start % 86_400, 4 * 3600);
}
