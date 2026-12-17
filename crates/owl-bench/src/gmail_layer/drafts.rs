//! Gmail's drafts over Dovecot (writing.md, section 14), as spike 7 saw
//! them:
//!
//! - An `APPEND` to Drafts is a message in All Mail labelled `\Draft`
//!   (Dovecot's Drafts, under All Mail), answered `[APPENDUID validity
//!   uid]` with Gmail's words, and threaded by its references: it joins the
//!   thread of the first message of All Mail its `In-Reply-To`, then its
//!   `References` from the last, name; else it has its own. Done on the
//!   layer's connection once Dovecot answered, the connection's answers to
//!   others held back meanwhile ([`super::Hold`]).
//! - `UID SEARCH X-GM-RAW "rfc822msgid:<id>"` is Dovecot's `HEADER
//!   Message-ID`, in the mailbox selected.
//! - `\Deleted` then `EXPUNGE` (or `CLOSE`) in Drafts leaves the draft
//!   there, flagged `\Deleted`, answered `OK` (the layer's `up`).
//! - "The phone" replaces a draft as the web page does ([`replace`]); the
//!   SMTP responder files a message sent into Sent ([`file`]): both
//!   threaded too.

use std::net::SocketAddr;

use super::backstage::Backstage;
use super::lexer::{astring, value_end};
use super::writes::{Acted, Job, What};
use super::{Hold, Pending, Session, Settings, gmail_msgid, line};
use crate::dovecot::{ALL_MAIL, Doveadm};
use crate::proxy::Layer;

/// What an unanswerable `X-GM-RAW` gets, after `NO`.
const RAW_ONLY: &str =
    "[CANNOT] The bench's Gmail layer searches X-GM-RAW \"rfc822msgid:<id>\" only";

/// The client's `APPEND` to Drafts has sent its message: from now on its
/// answer may come, and the connection holds the others' answers until
/// its draft is threaded.
pub(super) fn append_sent(settings: &mut Settings, session: &mut Session) {
    let Some(tag) = session.appending.take() else {
        return;
    };
    let pending = session.pending.iter_mut().find(|(t, _)| *t == tag);
    if let Some((_, Pending::Append { holding })) = pending {
        *holding = true;
        settings.hold(Hold::Conn(session.conn));
    }
}

/// A whole answer from Dovecot: the job that threads the draft when it is
/// an `APPEND` to Drafts' `OK`; else the answer, back, any hold of a
/// refused `APPEND` released.
pub(super) fn answered(
    settings: &mut Settings,
    session: &mut Session,
    answer: Vec<u8>,
) -> Result<Job, Vec<u8>> {
    let Some(i) = session.pending.iter().position(|(tag, pending)| {
        matches!(pending, Pending::Append { .. }) && crate::proxy::is_tagged(&answer, tag)
    }) else {
        return Err(answer);
    };
    let (tag, pending) = session.pending.remove(i);
    let holding = matches!(pending, Pending::Append { holding: true });
    if session.appending.as_ref() == Some(&tag) {
        session.appending = None;
    }
    match appenduid(&answer) {
        Some((validity, uid)) => Ok(Job {
            tag,
            what: What::Appended {
                validity,
                uid,
                release: holding,
            },
            set: String::new(),
            back: Vec::new(),
            utf8: session.utf8,
            condstore: session.condstore,
        }),
        None => {
            if holding {
                settings.release(Hold::Conn(session.conn));
            }
            Err(answer)
        }
    }
}

/// `validity` and `uid` of a tagged `OK [APPENDUID validity uid] …`.
fn appenduid(answer: &[u8]) -> Option<(u32, u32)> {
    let text = std::str::from_utf8(answer).ok()?;
    let (_, rest) = text.split_once(' ')?;
    if !rest.starts_with("OK ") {
        return None;
    }
    let codes = rest.split_once("[APPENDUID ")?.1.split(']').next()?;
    let (validity, uid) = codes.split_once(' ')?;
    Some((validity.parse().ok()?, uid.parse().ok()?))
}

/// Gmail's answer to an `APPEND`.
pub(super) fn appended_answer(tag: &str, validity: u32, uid: u32) -> Vec<u8> {
    line(&format!("{tag} OK [APPENDUID {validity} {uid}] (Success)"))
}

/// The draft `uid` of Drafts threaded, then Gmail's answer.
pub(super) fn thread_appended(
    stage: &mut Backstage,
    tag: &str,
    validity: u32,
    uid: u32,
    release: bool,
) -> Result<Acted, String> {
    let joined = thread_by_references(stage, "Drafts", uid)?;
    Ok(Acted {
        client: appended_answer(tag, validity, uid),
        joined,
        release,
        ..Acted::default()
    })
}

/// The Gmail id of `uid` in Dovecot's `mailbox`, and of the message of All
/// Mail whose thread it joins by its references, if one is there.
fn thread_by_references(
    stage: &mut Backstage,
    mailbox: &str,
    uid: u32,
) -> Result<Option<(u64, u64)>, String> {
    let (_, messages) = stage.select(mailbox)?;
    let guid = messages
        .iter()
        .find(|m| m.uid == uid)
        .map(|m| m.guid.clone())
        .ok_or_else(|| format!("no message {uid} in {mailbox}"))?;
    let header = stage.run(&format!(
        "UID FETCH {uid} (BODY.PEEK[HEADER.FIELDS (IN-REPLY-TO REFERENCES)])"
    ))?;
    let ids = references(&header);
    if ids.is_empty() {
        return Ok(None);
    }
    let (_, all) = stage.select(ALL_MAIL)?;
    for id in ids {
        if id.contains(['"', '\\']) {
            continue;
        }
        let found = stage.run(&format!("UID SEARCH HEADER Message-ID \"{id}\""))?;
        let uids: Vec<u32> = found
            .iter()
            .filter_map(|l| l.strip_prefix("* SEARCH"))
            .flat_map(|rest| rest.split_ascii_whitespace())
            .filter_map(|uid| uid.parse().ok())
            .collect();
        if let Some(parent) = all
            .iter()
            .filter(|m| uids.contains(&m.uid) && m.guid != guid)
            .min_by_key(|m| m.uid)
        {
            return Ok(Some((gmail_msgid(&guid), gmail_msgid(&parent.guid))));
        }
    }
    Ok(None)
}

/// The message ids a `FETCH` of `In-Reply-To` and `References` gives (its
/// literal's lines read as lines), in the order a thread is looked for:
/// `In-Reply-To`'s, then `References`' from the last.
fn references(lines: &[String]) -> Vec<String> {
    let mut in_reply_to = Vec::new();
    let mut references = Vec::new();
    let mut field = String::new();
    for line in lines.iter().skip(1) {
        if !line.starts_with([' ', '\t'])
            && let Some((name, _)) = line.split_once(':')
        {
            field = name.trim().to_ascii_lowercase();
        }
        let ids = line
            .split('<')
            .skip(1)
            .filter_map(|rest| rest.split_once('>'))
            .map(|(id, _)| format!("<{id}>"));
        match field.as_str() {
            "in-reply-to" => in_reply_to.extend(ids),
            "references" => references.extend(ids),
            _ => {}
        }
    }
    let mut ids = in_reply_to;
    for id in references.into_iter().rev() {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

/// A `SEARCH` line whose `X-GM-RAW "rfc822msgid:<id>"` is Dovecot's
/// `HEADER Message-ID "<id>"`; the words of `NO` for any other `X-GM-RAW`.
pub(super) fn raw_search(line: &[u8]) -> Result<Vec<u8>, String> {
    let text = std::str::from_utf8(line).map_err(|_| RAW_ONLY.to_owned())?;
    let at = text
        .to_ascii_uppercase()
        .find(" X-GM-RAW ")
        .ok_or_else(|| RAW_ONLY.to_owned())?
        + 1;
    let value = at + "X-GM-RAW ".len();
    let end = value_end(line, value).ok_or_else(|| RAW_ONLY.to_owned())?;
    let query = astring(&line[value..end]).ok_or_else(|| RAW_ONLY.to_owned())?;
    let query = query.trim();
    let id = query
        .get(.."rfc822msgid:".len())
        .filter(|op| op.eq_ignore_ascii_case("rfc822msgid:"))
        .map(|op| &query[op.len()..])
        .filter(|id| !id.is_empty() && !id.contains([' ', '\t', '"', '\\']))
        .ok_or_else(|| RAW_ONLY.to_owned())?;
    Ok(format!("{}HEADER Message-ID \"{id}\"{}", &text[..at], &text[end..]).into_bytes())
}

/// Saves `message` into Dovecot's `mailbox` with `flags`, threaded by its
/// references, as Gmail files what it stores; its UID. No answer of the
/// layer tells of it before its thread is set.
pub(crate) fn file(
    layer: &Layer,
    doveadm: &Doveadm,
    target: SocketAddr,
    mailbox: &str,
    message: &[u8],
    flags: &str,
) -> Result<u32, String> {
    let _hold = layer.hold();
    let uid = doveadm.save(mailbox, message)?;
    doveadm.flag(mailbox, uid, flags)?;
    let mut stage = Backstage::open(target)?;
    if let Some((new, reference)) = thread_by_references(&mut stage, mailbox, uid)? {
        layer.with_gmail(|s| s.join(new, reference));
    }
    Ok(uid)
}

/// "The phone" replaces the draft `uid` of Drafts with `message`, as
/// Gmail's web page did (spike 7): a new message in the old one's thread,
/// then the old one gone. The new one's UID.
pub(super) fn replace(
    layer: &Layer,
    doveadm: &Doveadm,
    uid: u32,
    message: &[u8],
) -> Result<u32, String> {
    let _hold = layer.hold();
    let new_uid = join(layer, doveadm, uid, message)?;
    doveadm.expunge("Drafts", uid)?;
    Ok(new_uid)
}

/// "The phone" writes `message` as a draft of its own in the conversation
/// of the draft `uid` of Drafts, which stays. The new one's UID.
pub(super) fn beside(
    layer: &Layer,
    doveadm: &Doveadm,
    uid: u32,
    message: &[u8],
) -> Result<u32, String> {
    let _hold = layer.hold();
    join(layer, doveadm, uid, message)
}

/// `message` saved into Drafts, `\Draft \Seen`, in the thread of the draft
/// `uid`; the layer held by the caller.
fn join(layer: &Layer, doveadm: &Doveadm, uid: u32, message: &[u8]) -> Result<u32, String> {
    let old = gmail_msgid(&doveadm.guid("Drafts", uid)?);
    let new_uid = doveadm.save("Drafts", message)?;
    doveadm.flag("Drafts", new_uid, "\\Draft \\Seen")?;
    let new = gmail_msgid(&doveadm.guid("Drafts", new_uid)?);
    layer.with_gmail(|s| s.join(new, old));
    Ok(new_uid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appenduid_is_read() {
        assert_eq!(
            appenduid(b"a1 OK [APPENDUID 1700000000 12] Append completed.\r\n"),
            Some((1_700_000_000, 12))
        );
        assert_eq!(appenduid(b"a1 NO [OVERQUOTA] Quota exceeded\r\n"), None);
        assert_eq!(appenduid(b"a1 OK Append completed.\r\n"), None);
    }

    #[test]
    fn references_in_the_order_a_thread_is_looked_for() {
        let lines: Vec<String> = [
            "* 1 FETCH (UID 4 BODY[HEADER.FIELDS (IN-REPLY-TO REFERENCES)] {120}",
            "References: <root@example.com> <a@example.com>",
            " <parent@example.com>",
            "In-Reply-To: <parent@example.com>",
            "",
            ")",
        ]
        .map(str::to_owned)
        .to_vec();
        assert_eq!(
            references(&lines),
            [
                "<parent@example.com>",
                "<a@example.com>",
                "<root@example.com>"
            ]
        );
        assert!(references(&lines[..1]).is_empty());
    }

    #[test]
    fn x_gm_raw_is_a_header_search() {
        let back = |l: &str| raw_search(l.as_bytes()).map(|b| String::from_utf8(b).unwrap());
        assert_eq!(
            back("a1 UID SEARCH X-GM-RAW \"rfc822msgid:<v2@example.com>\"\r\n").unwrap(),
            "a1 UID SEARCH HEADER Message-ID \"<v2@example.com>\"\r\n"
        );
        assert_eq!(
            back("a2 uid search x-gm-raw \"RFC822MSGID:v2@example.com\" UNDELETED\r\n").unwrap(),
            "a2 uid search HEADER Message-ID \"v2@example.com\" UNDELETED\r\n"
        );
        for other in [
            "a3 UID SEARCH X-GM-RAW \"has:attachment\"\r\n",
            "a4 UID SEARCH X-GM-RAW \"rfc822msgid:\"\r\n",
            "a5 UID SEARCH X-GM-RAW \"rfc822msgid:a b\"\r\n",
        ] {
            assert_eq!(back(other), Err(RAW_ONLY.to_owned()), "{other}");
        }
    }
}
