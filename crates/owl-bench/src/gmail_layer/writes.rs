//! Gmail's writes over Dovecot (triage.md, section 14): labels stored on
//! All Mail's UIDs, the Trash and back.
//!
//! - `UID STORE ±X-GM-LABELS` in All Mail: a label is a keyword
//!   ([`super::label_keyword`]); `\Inbox` is a message's place in INBOX, so
//!   adding it moves the message there (from Archive, or Sent or Drafts,
//!   whose label a keyword then keeps), and removing it moves it back
//!   (Archive by default). `UNCHANGEDSINCE` is checked against All Mail's
//!   MODSEQ; a message changed since is left alone and named in
//!   `[MODIFIED …]` by its sequence number, as Gmail names it even for a
//!   `UID STORE` (spike 6), told in a `FETCH` with its UID. Done on the
//!   layer's own connection
//!   ([`super::backstage`]), between two `NOOP`s of the client's session:
//!   the first brings its view up to date, so the answer's sequence numbers
//!   are its own; the second tells it what Dovecot did.
//! - A conditional `UID STORE` of flags is Dovecot's, and so is its
//!   `[MODIFIED …]`; its UIDs are told as Gmail tells them, sequence
//!   numbers each with a `FETCH`, read on the layer's connection.
//! - `UID MOVE` from All Mail to Trash is Dovecot's: the message leaves
//!   INBOX, so loses `\Inbox`, and keeps its other labels, as on Gmail
//!   (spike 6); `COPYUID` names All Mail's UIDs, as Gmail's does. From
//!   Trash to All Mail, the message goes to Archive with its labels, and
//!   `COPYUID` names its new UID in All Mail.
//! - `UID SEARCH X-GM-MSGID n` in any mailbox: the UIDs of the messages
//!   whose Dovecot GUID gives that id, read on the layer's connection.
//!
//! What Gmail does and Dovecot cannot: a message keeps its All Mail UID
//! when it leaves or enters INBOX on Gmail; here it gets a new one (All
//! Mail is Dovecot's virtual mailbox over the real ones), and the client's
//! session hears `EXPUNGE` and `EXISTS`. The layer remembers where its own
//! moves sent a message, and a command naming the former UID (`UID FETCH`,
//! `UID STORE`, `UID MOVE`) reaches the message under its new one, the
//! answer giving back the UID the client named. Other sessions read such a
//! move whole, as Gmail's is one step (#189): their commands wait while it
//! runs, and their next one in All Mail follows a `NOOP` of the layer's,
//! without which Dovecot shows them the new UID before they can read it.

use std::collections::HashMap;
use std::net::SocketAddr;

use super::backstage::{Backstage, Message};
use super::drafts;
use super::labels::{DRAFT_HOME, SENT_HOME, from_client, gmail_labels, is_flag, label_keyword};
use super::lexer::{astring, value_end, word_end};
use super::{Pending, line};
use crate::dovecot::ALL_MAIL;

/// Where an archived message goes: Dovecot's mailbox for what is in All
/// Mail and in no label-folder.
const ARCHIVE: &str = "Archive";

/// A write the layer does on its own connection.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Job {
    pub(super) tag: String,
    pub(super) what: What,
    /// The client's UID set, with All Mail's current UIDs for the former
    /// ones it names.
    pub(super) set: String,
    /// Current UID, and the former one the client named.
    pub(super) back: Vec<(u32, u32)>,
    pub(super) utf8: bool,
    pub(super) condstore: bool,
}

impl Job {
    /// Whether the job itself moves messages between mailboxes under All
    /// Mail, giving them new UIDs there ([`super::Settings::moving`]). The
    /// move to Trash is the client's own command, sent after the job.
    pub(crate) fn moves(&self) -> bool {
        match &self.what {
            What::Labels(labels) => labels.inbox,
            What::Untrash { .. } => true,
            What::Modified { .. } | What::Search { .. } | What::Appended { .. } => false,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum What {
    /// `UID STORE ±X-GM-LABELS`, run once the first `NOOP` is answered.
    Labels(Labels),
    /// Dovecot's tagged `answer` to a `UID STORE` in its `mailbox`, whose
    /// `[MODIFIED]` names the UIDs of the job's set: told as Gmail tells
    /// them.
    Modified { mailbox: String, answer: Vec<u8> },
    /// `UID MOVE` from Trash, or Junk, to All Mail.
    Untrash { from: &'static str },
    /// `UID SEARCH X-GM-MSGID msgid` in Dovecot's `mailbox`.
    Search { msgid: u64, mailbox: String },
    /// An `APPEND` to Drafts answered `[APPENDUID validity uid]`: the draft
    /// threaded by its references, then Gmail's answer; the connection's
    /// hold released if `release` ([`super::Hold`]).
    Appended {
        validity: u32,
        uid: u32,
        release: bool,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Labels {
    add: bool,
    silent: bool,
    unchanged_since: Option<u64>,
    inbox: bool,
    keywords: Vec<String>,
}

/// What a job did: lines for the client now, a line for Dovecot after
/// them, how the layer reads the answer to that line, and the messages it
/// moved (All Mail's former UID, the new one).
#[derive(Debug, Default)]
pub(crate) struct Acted {
    pub(crate) client: Vec<u8>,
    pub(crate) server: Vec<u8>,
    pub(crate) pending: Option<(String, Pending)>,
    pub(crate) moved: Vec<(u32, u32)>,
    /// A new message's Gmail id, and the one whose thread it joins.
    pub(crate) joined: Option<(u64, u64)>,
    /// The connection's hold on the layer's answers ends.
    pub(crate) release: bool,
}

/// What the layer makes of a `UID STORE`.
#[derive(Debug)]
pub(super) enum Store {
    Labels(Labels),
    /// The layer cannot do it, in these words after `NO`.
    Refused(String),
    /// Dovecot's: flags, and the forms that replace.
    Dovecot,
}

/// Reads `tag UID STORE set [(UNCHANGEDSINCE n)] item value`.
pub(super) fn store_command(line: &[u8], utf8: bool) -> Store {
    let Some(text) = std::str::from_utf8(line).ok() else {
        return Store::Dovecot;
    };
    let body = text.trim_end_matches(['\r', '\n']);
    let bytes = body.as_bytes();
    // A literal in the command: left to Dovecot.
    if body.ends_with('}') {
        return Store::Dovecot;
    }
    let parsed = (|| {
        let mut at = 0;
        for _ in 0..4 {
            at = word_end(bytes, at)? + 1;
        }
        let mut unchanged_since = None;
        if bytes.get(at) == Some(&b'(') {
            let end = value_end(bytes, at)?;
            let inner = &body[at + 1..end - 1];
            let (name, n) = inner.split_once(' ')?;
            if !name.eq_ignore_ascii_case("UNCHANGEDSINCE") {
                return None;
            }
            unchanged_since = Some(n.trim().parse().ok()?);
            at = end + 1;
        }
        let item_end = word_end(bytes, at)?;
        let item = body[at..item_end].to_ascii_uppercase();
        let value_at = item_end + 1;
        let values = if bytes.get(value_at) == Some(&b'(') {
            let end = value_end(bytes, value_at)?;
            let mut values = Vec::new();
            let mut i = value_at + 1;
            while i < end - 1 {
                if bytes[i] == b' ' {
                    i += 1;
                    continue;
                }
                let v_end = value_end(bytes, i)?;
                values.push(astring(&bytes[i..v_end])?);
                i = v_end;
            }
            values
        } else {
            let end = value_end(bytes, value_at)?;
            vec![astring(&bytes[value_at..end])?]
        };
        Some((unchanged_since, item, values))
    })();
    let Some((unchanged_since, item, values)) = parsed else {
        return Store::Dovecot;
    };
    let (add, rest) = match item.split_at_checked(1) {
        Some(("+", rest)) => (true, rest),
        Some(("-", rest)) => (false, rest),
        _ => return Store::Dovecot,
    };
    let (name, silent) = match rest.strip_suffix(".SILENT") {
        Some(name) => (name, true),
        None => (rest, false),
    };
    match name {
        "X-GM-LABELS" => {
            let mut inbox = false;
            let mut keywords = Vec::new();
            for written in values {
                let label = from_client(&written, utf8);
                if label.eq_ignore_ascii_case("\\Inbox") {
                    inbox = true;
                } else if label.starts_with('\\') {
                    return Store::Refused(format!(
                        "[CANNOT] The bench's Gmail layer stores \\Inbox and labels of the \
                         user's, not {label}"
                    ));
                } else {
                    keywords.push(label_keyword(&label));
                }
            }
            Store::Labels(Labels {
                add,
                silent,
                unchanged_since,
                inbox,
                keywords,
            })
        }
        _ => Store::Dovecot,
    }
}

/// The UID set of a `UID` command line: its fourth word.
pub(super) fn uid_set(line: &[u8]) -> Option<(usize, usize)> {
    let mut at = 0;
    for _ in 0..3 {
        at = word_end(line, at)? + 1;
    }
    Some((at, word_end(line, at)?))
}

/// The mailbox a `UID MOVE` line names: what follows its set.
pub(super) fn move_destination(line: &[u8]) -> Option<String> {
    let (_, end) = uid_set(line)?;
    let at = end + 1;
    astring(&line[at..value_end(line, at)?])
}

/// `set` with the current UIDs of the former ones it names, when it does
/// not name them already; and each current UID with the former one.
pub(super) fn substitute(set: &str, moved: &HashMap<u32, u32>) -> (String, Vec<(u32, u32)>) {
    let mut back: Vec<(u32, u32)> = Vec::new();
    for (old, new) in moved {
        if in_set(set, *old) && !in_set(set, *new) && !back.iter().any(|(n, _)| n == new) {
            back.push((*new, *old));
        }
    }
    if back.is_empty() {
        return (set.to_owned(), back);
    }
    back.sort_unstable();
    let added: Vec<u32> = back.iter().map(|(new, _)| *new).collect();
    (format!("{set},{}", in_order(&added)), back)
}

/// `line` with its UID set replaced.
pub(super) fn with_set(line: &[u8], set: &str) -> Vec<u8> {
    let Some((start, end)) = uid_set(line) else {
        return line.to_vec();
    };
    let mut out = line[..start].to_vec();
    out.extend_from_slice(set.as_bytes());
    out.extend_from_slice(&line[end..]);
    out
}

/// Whether the UID set `set` (`1:4,7,9:*`) holds `uid`.
pub(super) fn in_set(set: &str, uid: u32) -> bool {
    let bound = |n: &str| {
        if n == "*" {
            Some(u32::MAX)
        } else {
            n.parse().ok()
        }
    };
    set.split(',').any(|part| match part.split_once(':') {
        Some((a, b)) => match (bound(a), bound(b)) {
            (Some(a), Some(b)) => (a.min(b)..=a.max(b)).contains(&uid),
            _ => false,
        },
        None => bound(part) == Some(uid),
    })
}

/// The UIDs of a set without `*`, in its order.
fn expand(set: &str) -> Option<Vec<u32>> {
    let mut out = Vec::new();
    for part in set.split(',') {
        match part.split_once(':') {
            Some((a, b)) => {
                let (a, b): (u32, u32) = (a.parse().ok()?, b.parse().ok()?);
                if a <= b {
                    out.extend(a..=b);
                } else {
                    out.extend((b..=a).rev());
                }
            }
            None => out.push(part.parse().ok()?),
        }
    }
    Some(out)
}

/// UIDs as a set that keeps their order: rising runs as ranges.
pub(super) fn in_order(uids: &[u32]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut i = 0;
    while i < uids.len() {
        let mut j = i;
        while j + 1 < uids.len() && uids[j + 1] == uids[j] + 1 {
            j += 1;
        }
        parts.push(if j > i {
            format!("{}:{}", uids[i], uids[j])
        } else {
            uids[i].to_string()
        });
        i = j + 1;
    }
    parts.join(",")
}

fn sorted(mut uids: Vec<u32>) -> String {
    uids.sort_unstable();
    uids.dedup();
    in_order(&uids)
}

/// An answer line with the UIDs of `[COPYUID v src dst]`'s source given
/// back as the client named them.
pub(super) fn named_back(answer: &[u8], back: &[(u32, u32)]) -> Option<Vec<u8>> {
    if back.is_empty() {
        return None;
    }
    let text = std::str::from_utf8(answer).ok()?;
    let old = |uid: u32| as_named(back, uid);
    let (start, end) = copyuid_at(text)?;
    let words: Vec<&str> = text[start..end].split(' ').collect();
    let [validity, src, dst] = words[..] else {
        return None;
    };
    let src: Vec<u32> = expand(src)?.into_iter().map(old).collect();
    let code = format!("{validity} {} {dst}", in_order(&src));
    Some(format!("{}{code}{}", &text[..start], &text[end..]).into_bytes())
}

/// The set of a tagged answer's `[MODIFIED set]`.
pub(super) fn modified_set(answer: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(answer).ok()?;
    let start = text.find("[MODIFIED ")? + "[MODIFIED ".len();
    let end = start + text[start..].find(']')?;
    let set = &text[start..end];
    expand(set).map(|_| set.to_owned())
}

/// Gmail's answer to a conditional `UID STORE` that left `modified`
/// alone: a `FETCH` for each, with its flags and the UID the client named,
/// then their sequence numbers in `[MODIFIED]`, not their UIDs (spike 6).
fn modified_answer(tag: &str, modified: &[&Message], back: &[(u32, u32)]) -> Vec<u8> {
    let mut modified = modified.to_vec();
    modified.sort_by_key(|m| m.seq);
    let mut answer = Vec::new();
    for m in &modified {
        let flags: Vec<&str> = m
            .flags
            .iter()
            .map(String::as_str)
            .filter(|f| is_flag(f))
            .collect();
        answer.extend(line(&format!(
            "* {} FETCH (FLAGS ({}) MODSEQ ({}) UID {})",
            m.seq,
            flags.join(" "),
            m.modseq,
            as_named(back, m.uid)
        )));
    }
    let tagged = if modified.is_empty() {
        format!("{tag} OK Success")
    } else {
        let seqs = sorted(modified.iter().map(|m| m.seq).collect());
        format!("{tag} OK [MODIFIED {seqs}] Conditional Store Failed (Success)")
    };
    answer.extend(line(&tagged));
    answer
}

/// Dovecot's `[MODIFIED]` to a `UID STORE` told as Gmail's: the
/// messages read on the layer's connection, whose sequence numbers are the
/// client's, its session told every change by the answer it had.
fn modified(stage: &mut Backstage, job: &Job, mailbox: &str) -> Result<Acted, String> {
    let (_, messages) = stage.select(mailbox)?;
    let left: Vec<&Message> = messages
        .iter()
        .filter(|m| in_set(&job.set, m.uid))
        .collect();
    Ok(Acted {
        client: modified_answer(&job.tag, &left, &job.back),
        ..Acted::default()
    })
}

/// A UID as the client named it: a message the layer gave a new All Mail
/// UID is told under its former one.
pub(super) fn as_named(back: &[(u32, u32)], uid: u32) -> u32 {
    back.iter()
        .find(|(new, _)| *new == uid)
        .map_or(uid, |(_, old)| *old)
}

/// Where a `[COPYUID …]` code's words start and end in `text`.
fn copyuid_at(text: &str) -> Option<(usize, usize)> {
    let start = text.find("[COPYUID ")? + "[COPYUID ".len();
    let end = start + text[start..].find(']')?;
    Some((start, end))
}

/// Runs `job` on the layer's own connection to `target`.
pub(crate) fn act(job: Job, target: SocketAddr) -> Acted {
    let tag = job.tag.clone();
    let done = Backstage::open(target).and_then(|mut stage| match &job.what {
        What::Labels(labels) => store_labels(&mut stage, &job, labels),
        What::Modified { mailbox, .. } => modified(&mut stage, &job, mailbox),
        What::Untrash { from } => untrash(&mut stage, &job, from),
        What::Search { msgid, mailbox } => search(&mut stage, &job.tag, *msgid, mailbox),
        What::Appended {
            validity,
            uid,
            release,
        } => drafts::thread_appended(&mut stage, &job.tag, *validity, *uid, *release),
    });
    done.unwrap_or_else(|why| {
        let words = format!("{tag} NO [SERVERBUG] The bench's Gmail layer: {why}");
        match job.what {
            // The draft is on the server: the client hears so, unthreaded,
            // and the test's own output says why.
            What::Appended {
                validity,
                uid,
                release,
            } => {
                eprintln!("the bench's Gmail layer could not thread draft {uid}: {why}");
                Acted {
                    client: drafts::appended_answer(&tag, validity, uid),
                    release,
                    ..Acted::default()
                }
            }
            // Dovecot's answer as it came, and the test's output says why.
            What::Modified { answer, .. } => {
                eprintln!("the bench's Gmail layer could not tell [MODIFIED] as Gmail: {why}");
                Acted {
                    client: answer,
                    ..Acted::default()
                }
            }
            // Nothing sent to Dovecot yet: the client's answer is the
            // layer's.
            What::Search { .. } => Acted {
                client: line(&words),
                ..Acted::default()
            },
            What::Labels(_) | What::Untrash { .. } => answered_after_noop(&tag, line(&words)),
        }
    })
}

/// A `NOOP` for Dovecot, its answer replaced by `answer`.
fn answered_after_noop(tag: &str, answer: Vec<u8>) -> Acted {
    Acted {
        server: line(&format!("{tag} NOOP")),
        pending: Some((tag.to_owned(), Pending::Replace(answer))),
        ..Acted::default()
    }
}

fn store_labels(stage: &mut Backstage, job: &Job, labels: &Labels) -> Result<Acted, String> {
    let (_, before) = stage.select(ALL_MAIL)?;
    let named = |m: &Message| as_named(&job.back, m.uid);
    let (modified, go): (Vec<&Message>, Vec<&Message>) = before
        .iter()
        .filter(|m| in_set(&job.set, m.uid))
        .partition(|m| labels.unchanged_since.is_some_and(|n| m.modseq > n));
    let keywords: Vec<&str> = labels.keywords.iter().map(String::as_str).collect();
    let sign = if labels.add { '+' } else { '-' };
    flag(stage, &go, &keywords, sign)?;
    // Where each message goes when `\Inbox` changes, with the keyword
    // that keeps the label of the mailbox it leaves.
    let mut moves: Vec<(&str, Option<&str>, Vec<&Message>)> = Vec::new();
    for m in go.iter().filter(|_| labels.inbox) {
        let has = |home: &str| m.flags.iter().any(|f| f == home);
        let (to, home) = match (labels.add, m.mailbox.as_str()) {
            (true, "INBOX") => continue,
            (true, "Sent") => ("INBOX", Some(SENT_HOME)),
            (true, "Drafts") => ("INBOX", Some(DRAFT_HOME)),
            (true, _) => ("INBOX", None),
            (false, "INBOX") if has(SENT_HOME) => ("Sent", Some(SENT_HOME)),
            (false, "INBOX") if has(DRAFT_HOME) => ("Drafts", Some(DRAFT_HOME)),
            (false, "INBOX") => (ARCHIVE, None),
            (false, _) => continue,
        };
        match moves.iter_mut().find(|(t, h, _)| *t == to && *h == home) {
            Some((_, _, list)) => list.push(m),
            None => moves.push((to, home, vec![m])),
        }
    }
    for (to, home, messages) in &moves {
        if let Some(home) = home {
            // Kept while away from home, taken off back there.
            flag(stage, messages, &[home], sign)?;
        }
        stage.run(&format!("UID MOVE {} \"{to}\"", uids(messages)))?;
    }

    let (_, after) = stage.select(ALL_MAIL)?;
    let newest = before.iter().map(|m| m.uid).max().unwrap_or(0);
    let mut moved = Vec::new();
    let mut lines = Vec::new();
    let mut go = go;
    go.sort_by_key(|m| m.seq);
    for m in go {
        let now = match after.iter().find(|a| a.uid == m.uid) {
            Some(now) => now,
            None => {
                let Some(now) = after
                    .iter()
                    .filter(|a| a.uid > newest && a.guid == m.guid)
                    .max_by_key(|a| a.uid)
                else {
                    continue;
                };
                moved.push((m.uid, now.uid));
                now
            }
        };
        let mut items = String::new();
        if !labels.silent {
            items.push_str(&format!(
                "X-GM-LABELS {} ",
                gmail_labels(Some(&now.mailbox), false, &now.flags, job.utf8)
            ));
        }
        items.push_str(&format!("UID {}", named(m)));
        if job.condstore {
            items.push_str(&format!(" MODSEQ ({})", now.modseq));
        }
        if !labels.silent || job.condstore {
            lines.extend(line(&format!("* {} FETCH ({items})", m.seq)));
        }
    }
    Ok(Acted {
        client: lines,
        moved,
        ..answered_after_noop(&job.tag, modified_answer(&job.tag, &modified, &job.back))
    })
}

fn uids(messages: &[&Message]) -> String {
    sorted(messages.iter().map(|m| m.uid).collect())
}

/// `±FLAGS.SILENT (keywords)` on `messages` of All Mail, when there are
/// both.
fn flag(
    stage: &mut Backstage,
    messages: &[&Message],
    keywords: &[&str],
    sign: char,
) -> Result<(), String> {
    if messages.is_empty() || keywords.is_empty() {
        return Ok(());
    }
    stage
        .run(&format!(
            "UID STORE {} {sign}FLAGS.SILENT ({})",
            uids(messages),
            keywords.join(" ")
        ))
        .map(drop)
}

/// The messages of `mailbox` whose Gmail id is `msgid`: Gmail's search by
/// `X-GM-MSGID`, answered by the layer, nothing changed.
fn search(stage: &mut Backstage, tag: &str, msgid: u64, mailbox: &str) -> Result<Acted, String> {
    let (_, messages) = stage.select(mailbox)?;
    let mut uids: Vec<u32> = messages
        .iter()
        .filter(|m| super::gmail_msgid(&m.guid) == msgid)
        .map(|m| m.uid)
        .collect();
    uids.sort_unstable();
    let found: String = uids.iter().map(|uid| format!(" {uid}")).collect();
    let found = line(&format!("* SEARCH{found}"));
    Ok(Acted {
        client: [found, line(&format!("{tag} OK SEARCH completed (Success)"))].concat(),
        ..Acted::default()
    })
}

fn untrash(stage: &mut Backstage, job: &Job, from: &str) -> Result<Acted, String> {
    stage.select(from)?;
    let answer = stage.run(&format!("UID MOVE {} \"{ARCHIVE}\"", job.set))?;
    let copied = answer.iter().find_map(|l| {
        let (start, end) = copyuid_at(l)?;
        let mut words = l[start..end].split(' ');
        let (_, src, dst) = (words.next()?, words.next()?, words.next()?);
        Some((expand(src)?, expand(dst)?))
    });
    let mut client = Vec::new();
    if let Some((src, dst)) = copied {
        let (_, archive) = stage.select(ARCHIVE)?;
        let (validity, all) = stage.select(ALL_MAIL)?;
        let mut pairs: Vec<(u32, u32)> = Vec::new();
        for (from, to) in src.iter().zip(&dst) {
            let all_uid = archive
                .iter()
                .find(|m| m.uid == *to)
                .and_then(|m| {
                    all.iter()
                        .filter(|a| a.guid == m.guid && a.mailbox == ARCHIVE)
                        .map(|a| a.uid)
                        .max()
                })
                .ok_or_else(|| format!("message {to} of Archive not in All Mail"))?;
            pairs.push((*from, all_uid));
        }
        let (src, dst): (Vec<u32>, Vec<u32>) = pairs.into_iter().unzip();
        client = line(&format!(
            "* OK [COPYUID {validity} {} {}] Success",
            in_order(&src),
            in_order(&dst)
        ));
    }
    Ok(Acted {
        client,
        ..answered_after_noop(&job.tag, line(&format!("{} OK Success", job.tag)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_store_of_labels_is_read() {
        let Store::Labels(l) = store_command(
            b"a1 UID STORE 4:6 (UNCHANGEDSINCE 17) -X-GM-LABELS.SILENT (\\Inbox \"Plus tard/2026-12-03\" Work)\r\n",
            false,
        ) else {
            panic!()
        };
        assert!(!l.add && l.silent && l.inbox);
        assert_eq!(l.unchanged_since, Some(17));
        assert_eq!(l.keywords, ["Plus&ACA-tard/2026-12-03", "Work"]);
        let Store::Labels(l) = store_command(b"a2 uid store 4 +x-gm-labels \\Inbox\r\n", false)
        else {
            panic!()
        };
        assert!(l.add && !l.silent && l.inbox && l.keywords.is_empty());
        assert!(matches!(
            store_command(b"a3 UID STORE 4 +X-GM-LABELS (\\Important)\r\n", false),
            Store::Refused(_)
        ));
        // Flags, replacing forms and literals are Dovecot's.
        for other in [
            &b"a4 UID STORE 4 (UNCHANGEDSINCE 3) +FLAGS (\\Seen)\r\n"[..],
            b"a5 UID STORE 4 FLAGS (\\Seen)\r\n",
            b"a6 UID STORE 4 X-GM-LABELS (a)\r\n",
            b"a7 UID STORE 4 +X-GM-LABELS {3}\r\n",
        ] {
            assert!(matches!(store_command(other, false), Store::Dovecot));
        }
    }

    #[test]
    fn uid_sets() {
        assert!(in_set("1:4,7,9:*", 3));
        assert!(in_set("1:4,7,9:*", 7));
        assert!(in_set("1:4,7,9:*", 4_000_000));
        assert!(!in_set("1:4,7,9:*", 8));
        assert!(in_set("6:2", 4));
        assert_eq!(in_order(&[1, 2, 3, 7, 9, 10, 4]), "1:3,7,9:10,4");
        assert_eq!(expand("3:5,9,2:1"), Some(vec![3, 4, 5, 9, 2, 1]));
        let moved = HashMap::from([(5, 12), (6, 13), (20, 3)]);
        let (set, back) = substitute("4:6", &moved);
        assert_eq!(set, "4:6,12:13");
        assert_eq!(back, [(12, 5), (13, 6)]);
        // Named already, or the former UID not named: as it was.
        assert_eq!(substitute("1:*", &moved).0, "1:*");
        assert_eq!(substitute("5,12", &moved).0, "5,12");
        assert_eq!(substitute("7", &moved).0, "7");
        assert_eq!(
            with_set(b"a1 UID FETCH 5 (FLAGS)\r\n", "5,12"),
            b"a1 UID FETCH 5,12 (FLAGS)\r\n"
        );
        assert_eq!(
            move_destination(b"a1 UID MOVE 3:4 \"[Gmail]/Trash\"\r\n").as_deref(),
            Some("[Gmail]/Trash")
        );
    }

    #[test]
    fn uids_named_back() {
        let back = [(12, 5), (13, 6)];
        assert_eq!(
            named_back(b"* OK [COPYUID 9 4,12:13 1:3] Moved UIDs.\r\n", &back).unwrap(),
            b"* OK [COPYUID 9 4:6 1:3] Moved UIDs.\r\n"
        );
        assert_eq!(named_back(b"a1 OK Done\r\n", &back), None);
        assert_eq!(
            modified_set(b"a1 OK [MODIFIED 7,9:11] Conditional store failed\r\n").as_deref(),
            Some("7,9:11")
        );
        assert_eq!(modified_set(b"a1 OK Done\r\n"), None);
    }
}
