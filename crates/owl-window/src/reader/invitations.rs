//! An invitation's card above its mail (gmail-misses.md section 6.2, the
//! mockup's S61): the store's facts put in words, times in the user's
//! zone (the event's own added when it differs), the stale marks, and on
//! a Gmail account "Ouvrir dans Google Agenda". Nothing is sent.

use iced::Element;
use owl_store::InvitationShown;
use owl_types::LocalId;
use owl_types::invitation::{Answer, Freq, Method, When};
use owl_words::when::{self, Day, Moment};
use owl_words::{Lang, date, invitation as words};

use super::view::Cx;
use super::{Mail, Msg, Reader};
use crate::a11y::{Acts, Node};
use crate::ui::invitation::{Invitation, Kind, Tone, invitation};

/// A calendar part, by its type or its name.
pub(super) fn calendar_part(a: &owl_store::AttachmentRead) -> bool {
    matches!(a.mime_type.as_str(), "text/calendar" | "application/ics")
        || a.name
            .as_deref()
            .is_some_and(|n| n.to_ascii_lowercase().ends_with(".ics"))
}

/// The first `http` or `https` link written in `place`, whole: a video
/// call's address, opened as written (CONT-13: what shows is the target).
pub(super) fn web_link(place: &str) -> Option<String> {
    place
        .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
        .find_map(|word| {
            let url = url::Url::parse(word.trim_end_matches(['.', ')'])).ok()?;
            matches!(url.scheme(), "http" | "https")
                .then(|| url.host_str().is_some())
                .filter(|host| *host)
                .map(|_| url.to_string())
        })
}

/// `seconds` read as UTC: an all-day or floating event's wall time.
fn wall(seconds: i64) -> Option<Moment> {
    let at = chrono::DateTime::from_timestamp(seconds, 0)?.naive_utc();
    use chrono::{Datelike, Timelike};
    Some(Moment {
        day: Day::new(at.year(), at.month() as u8, at.day() as u8)?,
        hour: at.hour() as u8,
        minute: at.minute() as u8,
    })
}

/// The seconds east of UTC the user's clock is at `seconds`.
fn local_offset(cx: &Cx<'_>, seconds: i64) -> i64 {
    let m = cx.clock.local(seconds);
    m.day.to_days() * 86_400 + i64::from(m.hour) * 3600 + i64::from(m.minute) * 60
        - (seconds - seconds.rem_euclid(60))
}

fn answer_words(lang: Lang, answer: Answer) -> &'static str {
    match answer {
        Answer::Yes => words::ANSWER_YES.get(lang),
        Answer::No => words::ANSWER_NO.get(lang),
        Answer::Maybe => words::ANSWER_MAYBE.get(lang),
        Answer::Delegated => words::ANSWER_DELEGATED.get(lang),
        Answer::None => words::ANSWER_NONE.get(lang),
    }
}

/// When, in words: "jeudi 3 décembre, 14:00 – 15:00", the event's own
/// zone added when it is not the user's.
fn when_words(cx: &Cx<'_>, w: &When) -> Option<(Moment, String)> {
    let lang = cx.lang;
    let today = cx.clock.today();
    let at = |s: i64| {
        if w.all_day || w.floating {
            wall(s)
        } else {
            Some(cx.clock.local(s))
        }
    };
    let start = at(w.start)?;
    let end = w.end.and_then(at);
    if w.all_day {
        let last = w
            .end
            .and_then(|e| wall(e - 86_400))
            .filter(|l| l.day != start.day);
        let said = match last {
            Some(last) => words::hours(
                lang,
                words::Hours {
                    from: when::long_day(lang, start.day, today),
                    to: when::long_day(lang, last.day, today),
                },
            ),
            None => format!(
                "{}, {}",
                when::long_day(lang, start.day, today),
                words::ALL_DAY.get(lang)
            ),
        };
        return Some((start, said));
    }
    let mut said = match end {
        Some(end) if end.day == start.day => format!(
            "{}, {}",
            when::long_day(lang, start.day, today),
            words::hours(
                lang,
                words::Hours {
                    from: when::time(lang, start),
                    to: when::time(lang, end),
                }
            )
        ),
        Some(end) => words::hours(
            lang,
            words::Hours {
                from: format!(
                    "{}, {}",
                    when::long_day(lang, start.day, today),
                    when::time(lang, start)
                ),
                to: format!(
                    "{}, {}",
                    when::long_day(lang, end.day, today),
                    when::time(lang, end)
                ),
            },
        ),
        None => format!(
            "{}, {}",
            when::long_day(lang, start.day, today),
            when::time(lang, start)
        ),
    };
    if let Some(zone) = &w.zone
        && !w.floating
        && i64::from(zone.offset) != local_offset(cx, w.start)
        && let Some(there) = wall(w.start + i64::from(zone.offset))
    {
        let city = zone
            .iana
            .as_deref()
            .and_then(|z| z.rsplit('/').next())
            .map(|c| c.replace('_', " "))
            .unwrap_or_else(|| {
                let (h, m) = (zone.offset / 3600, (zone.offset.abs() % 3600) / 60);
                if m == 0 {
                    format!("UTC{h:+}")
                } else {
                    format!("UTC{h:+}:{m:02}")
                }
            });
        let hours = match w.end.and_then(|e| wall(e + i64::from(zone.offset))) {
            Some(end) => words::hours(
                lang,
                words::Hours {
                    from: when::time(lang, there),
                    to: when::time(lang, end),
                },
            ),
            None => when::time(lang, there),
        };
        said = format!(
            "{said} · {}",
            words::in_zone(lang, words::InZone { hours, city })
        );
    }
    Some((start, said))
}

/// A timed event's hours in the user's zone, without its day.
fn hours_of(cx: &Cx<'_>, w: &When) -> Option<String> {
    let at = |s: i64| {
        if w.floating {
            wall(s)
        } else {
            Some(cx.clock.local(s))
        }
    };
    let start = at(w.start)?;
    Some(match w.end.and_then(at) {
        Some(end) => words::hours(
            cx.lang,
            words::Hours {
                from: when::time(cx.lang, start),
                to: when::time(cx.lang, end),
            },
        ),
        None => when::time(cx.lang, start),
    })
}

/// A recurrence in words, for the common rules; else "Se répète".
fn rule_words(cx: &Cx<'_>, rule: &owl_types::invitation::Rule) -> String {
    let lang = cx.lang;
    if !rule.plain {
        return words::REPEATS.get(lang).to_owned();
    }
    let n = u64::from(rule.interval);
    let mut said = match rule.freq {
        Freq::Daily => words::daily(lang, n),
        Freq::Weekly => words::weekly(lang, n),
        Freq::Monthly => words::monthly(lang, n),
        Freq::Yearly => words::yearly(lang, n),
        Freq::Other => return words::REPEATS.get(lang).to_owned(),
    };
    if !rule.days.is_empty() {
        // Both count from Monday, as `Day::weekday` does.
        let names = date::WEEKDAYS.get(lang);
        let days: Vec<&str> = rule
            .days
            .iter()
            .filter_map(|d| names.get(usize::from(*d)).copied())
            .collect();
        said = format!("{said}, {}", words::on_days(lang, days.join(", ")));
    }
    if let Some(until) = rule.until.and_then(wall) {
        said = format!(
            "{said}, {}",
            words::until_day(lang, when::date(lang, until.day, cx.clock.today()))
        );
    } else if let Some(count) = rule.count {
        said = format!("{said}, {}", words::times(lang, u64::from(count)));
    }
    said
}

impl Reader {
    /// Whether `message` has a card: its calendar parts leave its
    /// attachments (the card's arrow saves the file).
    pub(super) fn has_card(&self, message: LocalId) -> bool {
        self.shown()
            .and_then(|s| s.read.as_ref())
            .is_some_and(|r| r.invitations.iter().any(|c| c.message == message))
    }

    /// `mail`'s cards, above its body.
    pub(super) fn invitation_cards<'a>(
        &'a self,
        cx: Cx<'a>,
        mail: &'a Mail,
    ) -> Vec<Element<'a, Msg>> {
        let Some(read) = self.shown().and_then(|s| s.read.as_ref()) else {
            return Vec::new();
        };
        read.invitations
            .iter()
            .filter(|c| c.message == mail.read.id)
            .filter_map(|c| self.card(cx, mail, c))
            .map(Element::from)
            .collect()
    }

    /// `mail`'s cards for screen readers, keyed by the mail and their order.
    pub(super) fn invitations_described(
        &self,
        cx: Cx<'_>,
        mail: &Mail,
        acts: &mut Acts<Msg>,
    ) -> Vec<Node> {
        let Some(read) = self.shown().and_then(|s| s.read.as_ref()) else {
            return Vec::new();
        };
        read.invitations
            .iter()
            .filter(|c| c.message == mail.read.id)
            .filter_map(|c| self.card(cx, mail, c))
            .enumerate()
            .map(|(i, card)| {
                card.described(&format!("invitation:{}:{i}", mail.read.id.0), |node, on| {
                    acts.click(node, on)
                })
            })
            .collect()
    }

    fn card<'a>(
        &'a self,
        cx: Cx<'a>,
        mail: &'a Mail,
        c: &'a InvitationShown,
    ) -> Option<Invitation<'a, Msg>> {
        let lang = cx.lang;
        let today = cx.clock.today();
        let me = cx.address().map(str::to_ascii_lowercase);
        let is_me = |address: &str| me.as_deref() == Some(address);
        let name_of = |p: &owl_types::invitation::Person| {
            if is_me(&p.address) {
                words::YOU.get(lang).to_owned()
            } else {
                p.name.clone().unwrap_or_else(|| p.address.clone())
            }
        };
        let e = &c.invitation;
        let (start, when) = e.when.as_ref().and_then(|w| when_words(&cx, w))?;
        let kind = if c.replaced.is_some() {
            Kind::Stale
        } else {
            match e.method {
                Method::Cancel => Kind::Cancelled,
                Method::Reply => Kind::Reply,
                Method::Request if c.update => Kind::Update,
                _ => Kind::Invitation,
            }
        };
        let badge = match e.method {
            Method::Cancel => words::CANCEL.get(lang).to_owned(),
            Method::Reply => match e.attendees.first() {
                Some(a) => {
                    let who = name_of(a);
                    match a.answer {
                        Answer::Yes => words::reply_yes(lang, who),
                        Answer::No => words::reply_no(lang, who),
                        Answer::Maybe => words::reply_maybe(lang, who),
                        _ => words::reply_other(lang, who),
                    }
                }
                None => words::REQUEST.get(lang).to_owned(),
            },
            Method::Publish => words::PUBLISH.get(lang).to_owned(),
            _ if c.update => words::UPDATE.get(lang).to_owned(),
            _ => words::REQUEST.get(lang).to_owned(),
        };
        let month = date::SHORT_MONTHS
            .get(lang)
            .get(usize::from(start.day.month()).saturating_sub(1))
            .map(|m| m.trim_end_matches('.').to_uppercase())
            .unwrap_or_default();
        let weekday = date::WEEKDAYS
            .get(lang)
            .get(start.day.weekday())
            .copied()
            .unwrap_or_default()
            .to_owned();
        let title = if e.summary.is_empty() {
            mail.read.subject.clone()
        } else {
            e.summary.clone()
        };
        let mut card = invitation(
            cx.look,
            kind,
            badge,
            (month, start.day.day().to_string(), weekday),
            title,
            when,
        );
        if let Some(w) = &c.was
            && let Some((was_start, full)) = when_words(&cx, w)
        {
            // Moved within its day: its old hours alone (the mockup's
            // "9:30 – 10:15"), the day said once.
            let was = if was_start.day == start.day && !w.all_day {
                hours_of(&cx, w).unwrap_or(full)
            } else {
                full
            };
            let said = words::was_at(lang, was.clone());
            card = card.was(was, said);
        }
        if let Some(rule) = &e.rule {
            card = card.rule(rule_words(&cx, rule));
        }
        if let Some(place) = &e.location {
            let link = web_link(place).map(|target| {
                let shown = target
                    .trim_start_matches("https://")
                    .trim_start_matches("http://")
                    .trim_end_matches('/')
                    .to_owned();
                (shown, Msg::OpenPlace(target))
            });
            let words_only = match &link {
                Some((shown, _)) => place
                    .replace(&format!("https://{shown}"), "")
                    .replace(&format!("http://{shown}"), "")
                    .trim()
                    .trim_end_matches([',', ';', '·'])
                    .trim()
                    .to_owned(),
                None => place.clone(),
            };
            card = card.place(words_only, link);
        }
        if e.method != Method::Reply
            && let Some(organizer) = &e.organizer
        {
            let line = words::organizes(lang, name_of(organizer));
            let mine = e.attendees.iter().any(|a| is_me(&a.address));
            let others = e.attendees.iter().filter(|a| !is_me(&a.address)).count() as u64
                + u64::from(e.more_attendees);
            let open = self.guests.contains(&mail.read.id);
            // The user alone invited: no list to open.
            let list = (others > 0).then(|| {
                let label = if mine {
                    words::you_and(lang, others)
                } else {
                    words::guests(lang, others)
                };
                (label, open, Msg::Guests(mail.read.id))
            });
            card = card.who(line, list);
            if open {
                for a in &e.attendees {
                    let tone = match a.answer {
                        Answer::Yes => Tone::Yes,
                        Answer::No => Tone::No,
                        Answer::Maybe => Tone::Maybe,
                        _ => Tone::None,
                    };
                    let face = a.name.clone().unwrap_or_else(|| a.address.clone());
                    card = card.guest(
                        name_of(a),
                        face,
                        answer_words(lang, a.answer).to_owned(),
                        tone,
                    );
                }
            }
        }
        if let Some(answer) = c.answer {
            let said = answer_words(lang, answer).to_owned();
            card = card.answer(if c.answered_before {
                words::you_had_answered(lang, said)
            } else {
                words::you_answered(lang, said)
            });
        }
        if let Some(r) = c.replaced {
            let day = when::date(lang, cx.clock.local(r.at).day, today);
            let (said, link) = if r.cancelled {
                (words::cancelled_on(lang, day), words::SEE_CANCEL.get(lang))
            } else {
                (words::replaced(lang, day), words::SEE_UPDATE.get(lang))
            };
            card = card.stale(said, link, Msg::OpenReplaced(r.conversation, r.message));
        }
        let answerable = e.method == Method::Request && c.replaced.is_none();
        if answerable && cx.gmail() {
            let failed = mail
                .trust
                .as_ref()
                .and_then(|t| t.auth.as_ref())
                .is_some_and(owl_facts::Auth::fails);
            card = if failed {
                card.note(words::CHECK_SENDER.get(lang))
            } else {
                card.action(
                    words::OPEN_CALENDAR.get(lang),
                    Msg::OpenCalendar {
                        year: start.day.year(),
                        month: start.day.month(),
                        day: start.day.day(),
                    },
                )
            };
        }
        if let Some(n) = mail.read.attachments.iter().position(|a| a.part == c.part) {
            card = card.save(
                words::SAVE_ICS.get(lang),
                Msg::SaveAttachment(mail.read.id, n),
            );
        }
        Some(card)
    }
}
