//! Dovecot's answers as Gmail would give them: its capabilities, its
//! mailboxes by their localised names, labels instead of keywords, and
//! Gmail's `FETCH` items.

use super::codec::gmail_msgid;
use super::labels::{gmail_labels, is_flag};
use super::lexer::{astring, flag_list, quote, value_end, word_end};
use super::writes::{as_named, named_back};
use super::{Ask, Pending, Session, Settings, line};

/// A whole answer from Dovecot as Gmail would give it; `None` to leave it
/// out.
pub(super) fn rewrite(
    settings: &Settings,
    session: &mut Session,
    answer: Vec<u8>,
) -> Option<Vec<u8>> {
    let head_end = answer
        .iter()
        .position(|b| *b == b'\n')
        .unwrap_or(answer.len());
    let head = String::from_utf8_lossy(&answer[..head_end]).into_owned();
    let mut words = head.split_ascii_whitespace();
    let first = words.next().unwrap_or_default();
    let second = words.next().unwrap_or_default().to_ascii_uppercase();
    let third = words.next().unwrap_or_default().to_ascii_uppercase();
    if first == "+" {
        return Some(answer);
    }
    if first != "*" {
        let mut before = Vec::new();
        let mut answer = answer;
        if let Some(i) = session.pending.iter().position(|(tag, _)| tag == first) {
            let (_, pending) = session.pending.remove(i);
            let ok = second == "OK";
            match pending {
                Pending::Select(name) => session.selected = ok.then_some(name),
                Pending::Unselect if ok => session.selected = None,
                Pending::Enable { announced: false } => before = line("* ENABLED UTF8=ACCEPT"),
                Pending::Replace(words) => return Some(words),
                Pending::Resync => return None,
                Pending::Fetch(_, back) | Pending::Move(back) => {
                    answer = named_back(&answer, &back).unwrap_or(answer);
                }
                Pending::Unselect
                | Pending::Enable { .. }
                | Pending::Sync(_)
                | Pending::Append { .. } => {}
            }
        }
        before.extend(capabilities(answer));
        return Some(before);
    }
    match (second.as_str(), third.as_str()) {
        ("LIST" | "LSUB", _) => {
            let name = list_name(&answer);
            rename(settings, answer, name, session.utf8)
        }
        ("STATUS", _) => rename(settings, answer, Some("* STATUS ".len()), session.utf8),
        ("ENABLED", _) => {
            let enable = session.pending.iter_mut().find_map(|(_, p)| match p {
                Pending::Enable { announced } => Some(announced),
                _ => None,
            });
            match enable {
                Some(announced) => {
                    *announced = true;
                    let text = String::from_utf8_lossy(&answer);
                    Some(line(&format!("{} UTF8=ACCEPT", text.trim_end())))
                }
                None => Some(answer),
            }
        }
        ("FLAGS", _) => Some(without_labels(answer, "* FLAGS (")),
        ("OK", _) => {
            let moving = session.pending.iter().find_map(|(_, p)| match p {
                Pending::Move(back) => Some(back),
                _ => None,
            });
            let answer = match moving {
                Some(back) => named_back(&answer, back).unwrap_or(answer),
                None => answer,
            };
            Some(capabilities(without_labels(answer, "[PERMANENTFLAGS (")))
        }
        // A message that left All Mail while Dovecot read it: Gmail keeps
        // the UID, so this never comes from Gmail (#189).
        (number, "FETCH") if number.parse::<u32>().is_ok() && expunged_meanwhile(&answer) => None,
        (number, "FETCH") if number.parse::<u32>().is_ok() => {
            let (ask, back) = session
                .pending
                .iter()
                .find_map(|(_, p)| match p {
                    Pending::Fetch(ask, back) => Some((*ask, back.as_slice())),
                    _ => None,
                })
                .unwrap_or((Ask::UNSOLICITED, &[]));
            Some(fetch_answer(settings, session, ask, back, &answer).unwrap_or(answer))
        }
        _ => Some(capabilities(answer)),
    }
}

/// Dovecot's answer for a message expunged while a `FETCH` read it, as All
/// Mail's virtual mailbox gives it when a move takes the message out of
/// INBOX or into it: an empty `X-GUID`, with an empty date, size and
/// header (`X-GUID  X-MAILBOX Archive … BODY[…] NIL`). Passed on, it is an
/// answer no IMAP parser reads; left out, the client hears the `EXPUNGE`
/// and the new UID's `EXISTS` that follow it, as a server that leaves an
/// expunged message out of a `FETCH` says it.
pub(super) fn expunged_meanwhile(answer: &[u8]) -> bool {
    const GUID: &[u8] = b" X-GUID ";
    answer
        .windows(GUID.len())
        .position(|w| w.eq_ignore_ascii_case(GUID))
        .and_then(|at| answer.get(at + GUID.len()))
        .is_some_and(|next| matches!(next, b' ' | b')'))
}

/// Gmail's `APPENDLIMIT`, as it announces it after login (spike 6).
pub const APPENDLIMIT: u64 = 35_651_584;

/// `X-GM-EXT-1` in a capability list, whether `* CAPABILITY …` or a
/// `[CAPABILITY …]` code; `AUTH=XOAUTH2` too before login (a list with
/// `AUTH=` mechanisms), `UTF8=ACCEPT` and Gmail's `APPENDLIMIT` after it
/// only, as Gmail lists them.
pub(super) fn capabilities(answer: Vec<u8>) -> Vec<u8> {
    let Ok(text) = std::str::from_utf8(&answer) else {
        return answer;
    };
    let (start, end) = if let Some(rest) = text.strip_prefix("* CAPABILITY ") {
        let start = text.len() - rest.len();
        (start, start + rest.trim_end().len())
    } else if let Some(open) = text.find("[CAPABILITY ") {
        let start = open + "[CAPABILITY ".len();
        match text[start..].find(']') {
            Some(close) => (start, start + close),
            None => return answer,
        }
    } else {
        return answer;
    };
    let mut list: Vec<&str> = text[start..end].split_ascii_whitespace().collect();
    if !list.contains(&"X-GM-EXT-1") {
        list.push("X-GM-EXT-1");
    }
    let before_login = list.iter().any(|c| c.starts_with("AUTH="));
    list.retain(|c| {
        !c.eq_ignore_ascii_case("UTF8=ACCEPT") && !c.to_ascii_uppercase().starts_with("APPENDLIMIT")
    });
    let limit = format!("APPENDLIMIT={APPENDLIMIT}");
    if before_login {
        if !list.contains(&"AUTH=XOAUTH2") {
            list.push("AUTH=XOAUTH2");
        }
    } else {
        list.push("UTF8=ACCEPT");
        list.push(&limit);
    }
    format!("{}{}{}", &text[..start], list.join(" "), &text[end..]).into_bytes()
}

/// The flag list that follows `opening` with the labels left out: on
/// Gmail, keywords are not labels, and labels no flags.
fn without_labels(answer: Vec<u8>, opening: &str) -> Vec<u8> {
    let Ok(text) = std::str::from_utf8(&answer) else {
        return answer;
    };
    let Some(start) = text.find(opening).map(|at| at + opening.len()) else {
        return answer;
    };
    let Some(end) = text[start..].find(')').map(|at| start + at) else {
        return answer;
    };
    let flags: Vec<&str> = text[start..end]
        .split_ascii_whitespace()
        .filter(|f| is_flag(f))
        .collect();
    format!("{}{}{}", &text[..start], flags.join(" "), &text[end..]).into_bytes()
}

/// Where the name starts in `* LIST (flags) "/" name …`.
fn list_name(answer: &[u8]) -> Option<usize> {
    let flags = answer.iter().position(|b| *b == b'(')?;
    let delimiter = value_end(answer, flags)? + 1;
    Some(value_end(answer, delimiter)? + 1)
}

/// The answer with the mailbox name at `at` in Gmail's words; `None` when
/// that mailbox is hidden. An answer the layer cannot read goes on as it
/// is.
fn rename(settings: &Settings, answer: Vec<u8>, at: Option<usize>, utf8: bool) -> Option<Vec<u8>> {
    let Some((at, end, name)) = at.and_then(|at| {
        let end = value_end(&answer, at)?;
        Some((at, end, astring(&answer[at..end])?))
    }) else {
        return Some(answer);
    };
    if settings.hidden(&name) {
        return None;
    }
    let Some(gmail) = settings.gmail_name(&name, utf8) else {
        return Some(answer);
    };
    let mut out = answer[..at].to_vec();
    out.extend_from_slice(&quote(gmail));
    out.extend_from_slice(&answer[end..]);
    Some(out)
}

/// One item of a `FETCH` answer: where its name starts, and where its value
/// starts and ends.
struct Item {
    name: String,
    start: usize,
    value: usize,
    end: usize,
}

/// `* N FETCH (…)` as Gmail would give it, each UID of `back` (current,
/// former) as the client named it; `None` when it cannot be read.
pub(super) fn fetch_answer(
    settings: &Settings,
    session: &Session,
    ask: Ask,
    back: &[(u32, u32)],
    answer: &[u8],
) -> Option<Vec<u8>> {
    let open = answer.iter().position(|b| *b == b'(')?;
    let mut items = Vec::new();
    let mut at = open + 1;
    let close = loop {
        match answer.get(at)? {
            b' ' => at += 1,
            b')' => break at,
            _ => {
                let name_end = word_end(answer, at)?;
                let value = name_end + 1;
                let end = value_end(answer, value)?;
                items.push(Item {
                    name: String::from_utf8_lossy(&answer[at..name_end]).to_ascii_uppercase(),
                    start: at,
                    value,
                    end,
                });
                at = end;
            }
        }
    };
    let mailbox = items
        .iter()
        .find(|i| i.name == "X-MAILBOX")
        .and_then(|i| astring(&answer[i.value..i.end]))
        .or_else(|| session.selected.clone());
    let mut parts: Vec<Vec<u8>> = Vec::new();
    for item in &items {
        let raw = &answer[item.start..item.end];
        let value = &answer[item.value..item.end];
        match item.name.as_str() {
            "X-GUID" => {
                let msgid = gmail_msgid(&astring(value)?);
                if ask.thrid {
                    let thrid = settings.threads.get(&msgid).copied().unwrap_or(msgid);
                    parts.push(format!("X-GM-THRID {thrid}").into_bytes());
                }
                if ask.msgid {
                    parts.push(format!("X-GM-MSGID {msgid}").into_bytes());
                }
                if ask.guid {
                    parts.push(raw.to_vec());
                }
            }
            "X-MAILBOX" if !ask.mailbox => {}
            "UID" => {
                let uid: u32 = std::str::from_utf8(value).ok()?.parse().ok()?;
                parts.push(format!("UID {}", as_named(back, uid)).into_bytes());
            }
            "FLAGS" => {
                let flags = flag_list(value)?;
                if ask.labels {
                    let from_inbox = session.selected.as_deref() == Some("INBOX");
                    let labels = gmail_labels(mailbox.as_deref(), from_inbox, &flags, session.utf8);
                    parts.push(format!("X-GM-LABELS {labels}").into_bytes());
                }
                if ask.flags {
                    let flags: Vec<&str> = flags
                        .iter()
                        .map(String::as_str)
                        .filter(|f| is_flag(f))
                        .collect();
                    parts.push(format!("FLAGS ({})", flags.join(" ")).into_bytes());
                }
            }
            _ => parts.push(raw.to_vec()),
        }
    }
    let mut out = answer[..=open].to_vec();
    out.extend_from_slice(&parts.join(&b' '));
    out.extend_from_slice(&answer[close..]);
    Some(out)
}
