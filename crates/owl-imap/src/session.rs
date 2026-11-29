//! The read-only session (copy.md section 3, the first wall): a closed list
//! of commands that change nothing on a server. The library's session is
//! private; mailboxes open with `EXAMINE`, bodies come with `BODY.PEEK`.

use std::collections::BTreeSet;
use std::future::Future;
use std::ops::RangeInclusive;
use std::time::Duration;

use async_imap::Session;
use async_imap::imap_proto::rfc2087::QuotaResourceName;
use async_imap::imap_proto::rfc4315::UidSetMember;
use async_imap::imap_proto::{
    self, MailboxDatum, NameAttribute, Outcome, RequestId, Response, ResponseCode, Status,
    StatusAttribute,
};
use tokio::io::AsyncWriteExt;
use tokio::time::{Instant, sleep_until, timeout};

use crate::connect::Timeouts;
use crate::error::{Error, Kind, Result};
use crate::fetch::{self, Fetched, Item, unescape};
use crate::stream::{Guarded, Heard};
use crate::utf7;

/// A signed-in connection that can only read.
#[derive(Debug)]
pub struct ReadSession {
    pub(crate) session: Session<Guarded>,
    capabilities: BTreeSet<String>,
    enabled: BTreeSet<String>,
    timeouts: Timeouts,
    pub(crate) opened: Opened,
    /// What a `BYE` said, for the end of the connection that follows.
    bye: Option<Kind>,
    /// Once the connection broke, nothing more is sent on it.
    broken: Option<Kind>,
    /// The text of the last tagged `NO`: the journal keeps it as the
    /// server's words. Never in an [`Error`], which logs may print.
    said: Option<String>,
}

/// A mailbox, as LIST gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mailbox {
    /// The name on the wire, to give back to `examine` and `status`.
    pub wire: String,
    /// The name for people: decoded from modified UTF-7.
    pub name: String,
    pub delimiter: Option<String>,
    /// Its special use (RFC 6154): mailboxes are known by it, never by
    /// name (spike 6: `[Gmail]/Tous les messages`).
    pub role: Option<Role>,
    /// `\Noselect` and `\NonExistent` cannot be examined.
    pub selectable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    Inbox,
    All,
    Archive,
    Drafts,
    Flagged,
    Important,
    Junk,
    Sent,
    Trash,
}

/// How the session holds a mailbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Opened {
    None,
    /// `EXAMINE`, or a `SELECT` the server answered `[READ-ONLY]`.
    ReadOnly,
    /// A gesture session's `SELECT`.
    ReadWrite,
}

/// What `EXAMINE` says of a mailbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Examined {
    pub exists: u32,
    pub uid_validity: Option<u32>,
    pub uid_next: Option<u32>,
    /// `None` without CONDSTORE, or with `NOMODSEQ`.
    pub highest_modseq: Option<u64>,
}

/// What `SELECT` (or `EXAMINE`) says of a mailbox.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Selected {
    pub examined: Examined,
    /// Answered `[READ-ONLY]` (always so for `EXAMINE`): nothing can be
    /// stored there.
    pub read_only: bool,
    /// `PERMANENTFLAGS`: the flags a client may set for good (`\*` for any
    /// keyword).
    pub permanent_flags: Option<Vec<String>>,
}

/// What a command's tagged `OK` said besides, as far as gestures need it.
#[derive(Debug, Default)]
pub(crate) struct Tagged {
    pub(crate) read_only: bool,
    /// `COPYUID` (RFC 4315): the destination's UIDVALIDITY, the source's
    /// UIDs, the destination's, in the same order.
    pub(crate) copy_uid: Option<(u32, Vec<UidSetMember>, Vec<UidSetMember>)>,
    /// `[MODIFIED …]` (RFC 7162): the UIDs a conditional store left alone.
    /// The parser does not know the code: it is read from the text.
    pub(crate) modified: Option<Vec<RangeInclusive<u32>>>,
    /// `APPENDUID` (RFC 4315): the mailbox's UIDVALIDITY and the message's
    /// UID there.
    pub(crate) append_uid: Option<(u32, u32)>,
}

impl Tagged {
    pub(crate) fn read(outcome: &Outcome<'_>) -> Tagged {
        let mut tagged = Tagged::default();
        match &outcome.code {
            Some(ResponseCode::ReadOnly) => tagged.read_only = true,
            Some(ResponseCode::CopyUid(validity, from, to)) => {
                tagged.copy_uid = Some((*validity, from.clone(), to.clone()));
            }
            Some(ResponseCode::AppendUid(validity, uids)) => {
                if let [UidSetMember::Uid(uid)] = uids.as_slice() {
                    tagged.append_uid = Some((*validity, *uid));
                }
            }
            Some(_) => {}
            None => {
                let text = outcome.information.as_deref().unwrap_or("");
                tagged.modified = modified(text);
            }
        }
        tagged
    }
}

/// `[MODIFIED 7,9:11]` at the start of a text: its UIDs. One whose set
/// cannot be read stands for every UID: the caller reads them all again.
pub(crate) fn modified(text: &str) -> Option<Vec<RangeInclusive<u32>>> {
    let inner = text.strip_prefix('[')?;
    let (code, rest) = inner.split_once([' ', ']'])?;
    if !code.eq_ignore_ascii_case("MODIFIED") {
        return None;
    }
    let every = || Some(std::iter::once(1..=u32::MAX).collect());
    let Some((set, _)) = rest.split_once(']') else {
        return every();
    };
    let mut ranges = Vec::new();
    for part in set.split(',') {
        let number = |n: &str| n.parse::<u32>().ok().filter(|&n| n > 0);
        let range = match part.split_once(':') {
            Some((a, b)) => number(a).zip(number(b)).map(|(a, b)| a.min(b)..=a.max(b)),
            None => number(part).map(|n| n..=n),
        };
        match range {
            Some(range) => ranges.push(range),
            None => return every(),
        }
    }
    Some(ranges)
}

/// What `STATUS` says of a mailbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MailboxStatus {
    pub messages: Option<u32>,
    pub uid_next: Option<u32>,
    pub uid_validity: Option<u32>,
    pub highest_modseq: Option<u64>,
}

/// The account's storage quota, in KiB (RFC 2087).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quota {
    pub used_kib: u64,
    pub limit_kib: u64,
}

/// What the server said happened in the examined mailbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Notices {
    /// The last `EXISTS` heard.
    pub exists: Option<u32>,
    pub expunges: u32,
    /// Flag or label changes (`FETCH`).
    pub fetches: u32,
    /// QRESYNC's `VANISHED`.
    pub vanished: u32,
}

impl Notices {
    pub fn any(&self) -> bool {
        *self != Notices::default()
    }

    /// Takes in one response, if it is a notice.
    fn note(&mut self, response: &Response<'_>) -> bool {
        match response {
            Response::MailboxData(MailboxDatum::Exists(n)) => self.exists = Some(*n),
            Response::Expunge(_) => self.expunges += 1,
            Response::Fetch(..) => self.fetches += 1,
            Response::Vanished { .. } => self.vanished += 1,
            _ => return false,
        }
        true
    }
}

/// How an IDLE ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Idled {
    /// The server told of a change.
    Changed(Notices),
    /// Its time passed with nothing said: renew it.
    TimedOut,
    /// The caller asked it to stop.
    Stopped,
}

const WANTED: [&str; 3] = ["CONDSTORE", "QRESYNC", "UTF8=ACCEPT"];

impl ReadSession {
    pub(crate) async fn start(session: Session<Guarded>, timeouts: Timeouts) -> Result<Self> {
        let mut this = ReadSession {
            session,
            capabilities: BTreeSet::new(),
            enabled: BTreeSet::new(),
            timeouts,
            opened: Opened::None,
            bye: None,
            broken: None,
            said: None,
        };
        this.capability().await?;
        let wanted: Vec<&str> = WANTED.into_iter().filter(|c| this.has(c)).collect();
        if this.has("ENABLE") && !wanted.is_empty() {
            this.enable(&wanted).await?;
        }
        Ok(this)
    }

    /// Whether the server offers a capability (`IDLE`, `X-GM-EXT-1`…).
    pub fn has(&self, capability: &str) -> bool {
        self.capabilities.contains(&capability.to_ascii_uppercase())
    }

    /// Gmail mode: the server's `X-GM-EXT-1`, never a configuration's word
    /// (copy.md section 2).
    pub fn is_gmail(&self) -> bool {
        self.has("X-GM-EXT-1")
    }

    /// The largest message `APPEND` takes, as `APPENDLIMIT=n` says (RFC
    /// 7889); `None` when the server names none for every mailbox.
    pub fn append_limit(&self) -> Option<u64> {
        self.capabilities
            .iter()
            .find_map(|c| c.strip_prefix("APPENDLIMIT=")?.parse().ok())
    }

    /// Whether an extension was enabled (`ENABLE`).
    pub fn enabled(&self, capability: &str) -> bool {
        self.enabled.contains(&capability.to_ascii_uppercase())
    }

    /// Whether MODSEQs can be asked.
    pub fn condstore(&self) -> bool {
        self.has("CONDSTORE") || self.enabled("QRESYNC")
    }

    /// Names travel in UTF-8 (RFC 6855), else in modified UTF-7.
    pub fn utf8(&self) -> bool {
        self.enabled("UTF8=ACCEPT")
    }

    /// Reads the capabilities again.
    pub async fn capability(&mut self) -> Result<&BTreeSet<String>> {
        let mut capabilities = BTreeSet::new();
        self.command("CAPABILITY", "CAPABILITY", |response| {
            if let Response::Capabilities(list) = response {
                capabilities.extend(list.iter().map(capability_name));
            }
            Ok(())
        })
        .await?;
        self.capabilities = capabilities;
        Ok(&self.capabilities)
    }

    /// `ENABLE`: what the server enabled of `extensions`.
    async fn enable(&mut self, extensions: &[&str]) -> Result<()> {
        let mut enabled = BTreeSet::new();
        let text = format!("ENABLE {}", extensions.join(" "));
        self.command("ENABLE", &text, |response| {
            // The parser reads `* ENABLED` as a capability list.
            if let Response::Capabilities(list) = response {
                enabled.extend(list.iter().map(capability_name));
            }
            Ok(())
        })
        .await?;
        self.enabled.extend(enabled);
        Ok(())
    }

    /// `ID`: says which client this is, where the server asks for it.
    pub async fn id(&mut self) -> Result<()> {
        if !self.has("ID") {
            return Ok(());
        }
        let text = format!(
            "ID (\"name\" \"hocus-owl\" \"version\" \"{}\")",
            env!("CARGO_PKG_VERSION")
        );
        self.command("ID", &text, |_| Ok(())).await.map(drop)
    }

    /// Every mailbox (`LIST "" "*"`).
    pub async fn list(&mut self) -> Result<Vec<Mailbox>> {
        let utf8 = self.utf8();
        let mut mailboxes = Vec::new();
        self.command("LIST", "LIST \"\" \"*\"", |response| {
            if let Response::MailboxData(MailboxDatum::List(data)) = response {
                mailboxes.push(mailbox(data, utf8));
            }
            Ok(())
        })
        .await?;
        Ok(mailboxes)
    }

    /// `STATUS` of a mailbox, by its wire name.
    pub async fn status(&mut self, wire: &str) -> Result<MailboxStatus> {
        const DURING: &str = "STATUS";
        let mut items = "MESSAGES UIDNEXT UIDVALIDITY".to_owned();
        if self.condstore() {
            items.push_str(" HIGHESTMODSEQ");
        }
        let text = format!("STATUS {} ({items})", self.quote(wire, DURING)?);
        let mut status = MailboxStatus::default();
        self.command(DURING, &text, |response| {
            if let Response::MailboxData(MailboxDatum::Status { status: list, .. }) = response {
                for attribute in list {
                    match attribute {
                        StatusAttribute::Messages(n) => status.messages = Some(*n),
                        StatusAttribute::UidNext(n) => status.uid_next = Some(*n),
                        StatusAttribute::UidValidity(n) => status.uid_validity = Some(*n),
                        StatusAttribute::HighestModSeq(n) => status.highest_modseq = Some(*n),
                        _ => {}
                    }
                }
            }
            Ok(())
        })
        .await?;
        Ok(status)
    }

    /// Opens a mailbox read-only (`EXAMINE`, never `SELECT`).
    pub async fn examine(&mut self, wire: &str) -> Result<Examined> {
        self.open("EXAMINE", wire)
            .await
            .map(|opened| opened.examined)
    }

    /// `EXAMINE`, or a gesture session's `SELECT`: what the server said of
    /// the mailbox. The session holds it read-write only when a `SELECT`
    /// was not answered `[READ-ONLY]`.
    pub(crate) async fn open(&mut self, verb: &'static str, wire: &str) -> Result<Selected> {
        let mut text = format!("{verb} {}", self.quote(wire, verb)?);
        if self.condstore() {
            text.push_str(" (CONDSTORE)");
        }
        self.opened = Opened::None;
        let mut selected = Selected::default();
        let mut nomodseq = false;
        let tagged = self
            .command(verb, &text, |response| {
                match response {
                    Response::MailboxData(MailboxDatum::Exists(n)) => {
                        selected.examined.exists = *n;
                    }
                    Response::Data {
                        status: Status::Ok,
                        outcome,
                    } => match &outcome.code {
                        Some(ResponseCode::UidValidity(n)) => {
                            selected.examined.uid_validity = Some(*n);
                        }
                        Some(ResponseCode::UidNext(n)) => selected.examined.uid_next = Some(*n),
                        Some(ResponseCode::HighestModSeq(n)) => {
                            selected.examined.highest_modseq = Some(*n);
                        }
                        Some(ResponseCode::PermanentFlags(flags)) => {
                            selected.permanent_flags =
                                Some(flags.iter().map(|f| f.to_string()).collect());
                        }
                        _ => {
                            let text = outcome.information.as_deref().unwrap_or("");
                            nomodseq |= text.to_ascii_uppercase().starts_with("[NOMODSEQ]");
                        }
                    },
                    _ => {}
                }
                Ok(())
            })
            .await?;
        if nomodseq {
            selected.examined.highest_modseq = None;
        }
        selected.read_only = verb == "EXAMINE" || tagged.read_only;
        self.opened = if selected.read_only {
            Opened::ReadOnly
        } else {
            Opened::ReadWrite
        };
        Ok(selected)
    }

    /// Leaves the examined mailbox, where the server can (`UNSELECT`).
    pub async fn unselect(&mut self) -> Result<()> {
        if self.opened != Opened::None && self.has("UNSELECT") {
            self.command("UNSELECT", "UNSELECT", |_| Ok(())).await?;
        }
        self.opened = Opened::None;
        Ok(())
    }

    /// `UID FETCH` in the examined mailbox. `uids` is a UID set (`1:*`,
    /// `4,7:9`); `changed_since` asks only what changed after that MODSEQ.
    pub async fn uid_fetch(
        &mut self,
        uids: &str,
        items: &[Item],
        changed_since: Option<u64>,
    ) -> Result<Vec<Fetched>> {
        let mut fetching = self.uid_fetch_start(uids, items, changed_since).await?;
        let mut out = Vec::new();
        while let Some(fetched) = fetching.next().await? {
            out.push(fetched);
        }
        Ok(out)
    }

    /// What changed since `modseq` (CONDSTORE's `CHANGEDSINCE`), and, where
    /// QRESYNC is enabled, the UIDs expunged since then (`VANISHED`,
    /// RFC 7162 section 3.2.6): the messages, and the UIDs gone.
    pub async fn uid_fetch_changes(
        &mut self,
        uids: &str,
        items: &[Item],
        modseq: u64,
    ) -> Result<(Vec<Fetched>, Vec<u32>)> {
        let vanished = self.enabled("QRESYNC");
        let mut fetching = self
            .fetch_start(uids, items, Some(modseq), vanished)
            .await?;
        let mut out = Vec::new();
        while let Some(fetched) = fetching.next().await? {
            out.push(fetched);
        }
        let mut gone = std::mem::take(&mut fetching.vanished);
        gone.sort_unstable();
        gone.dedup();
        Ok((out, gone))
    }

    /// `UID FETCH`, its answers read one message at a time
    /// ([`Fetching::next`]): a caller that stores each before reading the
    /// next has little in flight, and the socket holds the rest back.
    pub async fn uid_fetch_start(
        &mut self,
        uids: &str,
        items: &[Item],
        changed_since: Option<u64>,
    ) -> Result<Fetching<'_>> {
        self.fetch_start(uids, items, changed_since, false).await
    }

    async fn fetch_start(
        &mut self,
        uids: &str,
        items: &[Item],
        changed_since: Option<u64>,
        vanished: bool,
    ) -> Result<Fetching<'_>> {
        const DURING: &str = "UID FETCH";
        self.need_selected(DURING)?;
        uid_set(uids, DURING)?;
        if items.iter().any(Item::is_gmail) && !self.is_gmail() {
            return Err(Error::new(
                Kind::Misuse("Gmail's items on another server"),
                DURING,
            ));
        }
        if (changed_since.is_some() || items.contains(&Item::ModSeq)) && !self.condstore() {
            return Err(Error::new(Kind::Misuse("MODSEQ without CONDSTORE"), DURING));
        }
        let mut wire = vec!["UID".to_owned()];
        for item in items {
            let item = item.wire().ok_or(Error::new(
                Kind::Misuse("an unreadable header field"),
                DURING,
            ))?;
            wire.push(item);
        }
        let mut text = format!("UID FETCH {uids} ({})", wire.join(" "));
        match changed_since {
            Some(modseq) if vanished => {
                text.push_str(&format!(" (CHANGEDSINCE {modseq} VANISHED)"));
            }
            Some(modseq) => text.push_str(&format!(" (CHANGEDSINCE {modseq})")),
            None => {}
        }
        let labels = items.contains(&Item::GmLabels);
        let utf8 = self.utf8();
        let tag = self.send(DURING, &text).await?;
        Ok(Fetching {
            session: self,
            tag,
            labels,
            utf8,
            failed: None,
            done: false,
            vanished: Vec::new(),
        })
    }

    /// Bytes read on this connection so far.
    pub fn received(&self) -> u64 {
        self.session.get_ref().received()
    }

    /// When this connection last heard from the server, to read while a
    /// command runs.
    pub fn heard(&self) -> Heard {
        self.session.get_ref().heard().clone()
    }

    /// How long each step may take before the link counts as dead.
    pub fn timeouts(&self) -> Timeouts {
        self.timeouts
    }

    /// `UID SEARCH` in the examined mailbox: the UIDs, ascending.
    ///
    /// ESEARCH's answers are not asked for: the parser under the library
    /// cannot read them, and a line it cannot read ends the connection.
    pub async fn uid_search(&mut self, criteria: &str) -> Result<Vec<u32>> {
        const DURING: &str = "UID SEARCH";
        self.need_selected(DURING)?;
        if criteria.is_empty() || criteria.contains(['\r', '\n', '\0', '{']) {
            return Err(Error::new(
                Kind::Misuse("unreadable search criteria"),
                DURING,
            ));
        }
        let mut uids = Vec::new();
        let text = format!("UID SEARCH {criteria}");
        self.command(DURING, &text, |response| {
            if let Response::MailboxData(MailboxDatum::Search(found)) = response {
                uids.extend_from_slice(found);
            }
            Ok(())
        })
        .await?;
        uids.sort_unstable();
        uids.dedup();
        Ok(uids)
    }

    /// `NOOP`: a link still alive answers; what changed comes with it.
    pub async fn noop(&mut self) -> Result<Notices> {
        let mut notices = Notices::default();
        self.command("NOOP", "NOOP", |response| {
            notices.note(response);
            Ok(())
        })
        .await?;
        Ok(notices)
    }

    /// The quota of the root holding `wire` (`GETQUOTAROOT`), where the
    /// server has QUOTA.
    pub async fn quota(&mut self, wire: &str) -> Result<Option<Quota>> {
        const DURING: &str = "GETQUOTAROOT";
        if !self.has("QUOTA") {
            return Ok(None);
        }
        let text = format!("GETQUOTAROOT {}", self.quote(wire, DURING)?);
        let mut quota = None;
        self.command(DURING, &text, |response| {
            if let Response::Quota(q) = response {
                for resource in &q.resources {
                    if resource.name == QuotaResourceName::Storage && quota.is_none() {
                        quota = Some(Quota {
                            used_kib: resource.usage,
                            limit_kib: resource.limit,
                        });
                    }
                }
            }
            Ok(())
        })
        .await?;
        Ok(quota)
    }

    /// IDLE in the examined mailbox, until the server tells of a change,
    /// `max` passes or `stop` ends. A go-ahead or a `DONE` unanswered
    /// within [`Timeouts::done`](crate::Timeouts::done) is a dead link: the
    /// caller bounds how long a dead link goes unnoticed by `max` (copy.md
    /// section 7, SYNC-60).
    pub async fn idle(&mut self, max: Duration, stop: impl Future<Output = ()>) -> Result<Idled> {
        const DURING: &str = "IDLE";
        self.need_selected(DURING)?;
        if !self.has("IDLE") {
            return Err(Error::new(
                Kind::Misuse("IDLE on a server without it"),
                DURING,
            ));
        }
        let tag = self.send(DURING, "IDLE").await?;
        let mut notices = Notices::default();
        // Up to the server's go-ahead, as quick to come as `DONE`'s answer.
        loop {
            let within = self.timeouts.done;
            let step = self
                .next(DURING, within, |r| match r {
                    Response::Continue { .. } => Step::Untagged(true),
                    r => step(r, &tag, DURING, |r| {
                        notices.note(r);
                        false
                    }),
                })
                .await?;
            match step {
                Step::Untagged(true) => break,
                Step::Untagged(false) => {}
                Step::Bye(kind) => self.bye = Some(kind),
                // The server ended it at once.
                Step::Done(result) => return result.map(|_| Idled::TimedOut),
            }
        }
        let deadline = Instant::now() + max;
        tokio::pin!(stop);
        let mut stopped = false;
        while !notices.any() {
            let woke = tokio::select! {
                biased;
                () = &mut stop => Woke::Stop,
                () = sleep_until(deadline) => Woke::Time,
                read = self.session.read_response() => match read {
                    Ok(Some(r)) => Woke::Heard(step(r.parsed(), &tag, DURING, |r| {
                        notices.note(r);
                    })),
                    Ok(None) => Woke::Ended,
                    Err(e) => Woke::Failed(e),
                },
            };
            match woke {
                Woke::Stop => {
                    stopped = true;
                    break;
                }
                Woke::Time => break,
                Woke::Ended => {
                    let kind = self.bye.take().unwrap_or(Kind::Closed);
                    return Err(self.broke(kind, DURING));
                }
                Woke::Failed(e) => return Err(self.io_error(e, DURING)),
                Woke::Heard(Step::Untagged(())) => {}
                Woke::Heard(Step::Bye(kind)) => self.bye = Some(kind),
                // The server ended IDLE itself.
                Woke::Heard(Step::Done(result)) => {
                    return result.map(|_| finish(notices, stopped));
                }
            }
        }
        if let Err(e) = self.session.run_command_untagged("DONE").await {
            return Err(self.library_error(e, DURING));
        }
        loop {
            let within = self.timeouts.done;
            let step = self
                .next(DURING, within, |r| {
                    step(r, &tag, DURING, |r| {
                        notices.note(r);
                    })
                })
                .await?;
            match step {
                Step::Untagged(()) => {}
                Step::Bye(kind) => self.bye = Some(kind),
                Step::Done(result) => return result.map(|_| finish(notices, stopped)),
            }
        }
    }

    /// `LOGOUT`, and the connection's end.
    pub async fn logout(mut self) -> Result<()> {
        self.command("LOGOUT", "LOGOUT", |_| Ok(())).await.map(drop)
    }

    /// Sends `text` as a command, whatever it is, and reads its answer: for
    /// the crate's own tests of the guard, which alone stands between it
    /// and the server.
    #[cfg(feature = "raw")]
    pub async fn raw(&mut self, text: &str) -> Result<()> {
        self.command("raw", text, |_| Ok(())).await.map(drop)
    }

    /// The text of the last command's tagged `NO`, taken: the server's own
    /// words, for the journal only, never for logs.
    pub(crate) fn take_said(&mut self) -> Option<String> {
        self.said.take()
    }

    // --- the commands' machinery ---

    /// Sends one command and reads up to its tagged answer, giving each
    /// untagged response to `each`. An error from `each` comes back once
    /// the command is over, so the connection stays in step.
    pub(crate) async fn command(
        &mut self,
        during: &'static str,
        text: &str,
        each: impl FnMut(&Response<'_>) -> Result<()>,
    ) -> Result<Tagged> {
        let tag = self.send(during, text).await?;
        self.said = None;
        self.until_tagged(during, &tag, each).await
    }

    /// One command whose line ends with one synchronising literal
    /// (`APPEND`): the line, the server's `+`, `bytes` and the line's end,
    /// then its answer, as [`ReadSession::command`] reads it. Answered
    /// before its `+` (a `NO`), nothing of `bytes` is written and the guard
    /// is told the literal never comes.
    pub(crate) async fn literal_command(
        &mut self,
        during: &'static str,
        text: &str,
        bytes: &[u8],
    ) -> Result<Tagged> {
        let tag = self.send(during, text).await?;
        self.said = None;
        loop {
            let within = self.timeouts.answer;
            let mut said = None;
            let stepped = self
                .next(during, within, |r| match r {
                    Response::Continue { .. } => None,
                    r => {
                        if let Response::Done {
                            tag: done,
                            status: Status::No,
                            outcome,
                        } = r
                            && *done == tag
                        {
                            said = outcome.information.as_deref().map(str::to_owned);
                        }
                        Some(step(r, &tag, during, |_| ()))
                    }
                })
                .await?;
            match stepped {
                None => break,
                Some(Step::Untagged(())) => {}
                Some(Step::Bye(kind)) => self.bye = Some(kind),
                Some(Step::Done(result)) => {
                    self.session.get_mut().guard_mut().no_literal();
                    self.said = said;
                    return result;
                }
            }
        }
        // A large message goes in pieces, each in the answer's time: a
        // link that stops taking bytes is dead.
        const PIECE: usize = 64 * 1024;
        for piece in bytes.chunks(PIECE).chain(std::iter::once(&b"\r\n"[..])) {
            let written = timeout(self.timeouts.answer, async {
                let stream = self.session.get_mut();
                stream.write_all(piece).await?;
                stream.flush().await
            })
            .await;
            match written {
                Ok(Ok(())) => {}
                Ok(Err(e)) => return Err(self.io_error(e, during)),
                Err(_) => return Err(self.broke(Kind::DeadLink, during)),
            }
        }
        self.until_tagged(during, &tag, |_| Ok(())).await
    }

    /// Reads up to `tag`'s answer, giving each untagged response to
    /// `each`.
    async fn until_tagged(
        &mut self,
        during: &'static str,
        tag: &RequestId,
        mut each: impl FnMut(&Response<'_>) -> Result<()>,
    ) -> Result<Tagged> {
        let mut failed = None;
        loop {
            let within = self.timeouts.answer;
            let mut said = None;
            let stepped = self
                .next(during, within, |r| {
                    if let Response::Done {
                        tag: done,
                        status: Status::No,
                        outcome,
                    } = r
                        && done == tag
                    {
                        said = outcome.information.as_deref().map(str::to_owned);
                    }
                    step(r, tag, during, &mut each)
                })
                .await?;
            if said.is_some() {
                self.said = said;
            }
            match stepped {
                Step::Untagged(Ok(())) => {}
                Step::Untagged(Err(e)) => {
                    failed.get_or_insert(e);
                }
                Step::Bye(kind) => self.bye = Some(kind),
                Step::Done(result) => return failed.map_or(result, Err),
            }
        }
    }

    async fn send(&mut self, during: &'static str, text: &str) -> Result<RequestId> {
        if let Some(kind) = &self.broken {
            return Err(Error::new(kind.clone(), during));
        }
        match self.session.run_command(text).await {
            Ok(tag) => Ok(tag),
            Err(e) => Err(self.library_error(e, during)),
        }
    }

    /// The next response, read by `read`; a dead link when nothing at all
    /// comes in time.
    async fn next<T>(
        &mut self,
        during: &'static str,
        within: Duration,
        mut read: impl FnMut(&Response<'_>) -> T,
    ) -> Result<T> {
        loop {
            match timeout(within, self.session.read_response()).await {
                Ok(Ok(Some(response))) => return Ok(read(response.parsed())),
                Ok(Ok(None)) => {
                    let kind = self.bye.take().unwrap_or(Kind::Closed);
                    return Err(self.broke(kind, during));
                }
                Ok(Err(e)) => return Err(self.io_error(e, during)),
                // A long answer still coming is not a dead link.
                Err(_) if self.session.get_ref().last_read().elapsed() < within => {}
                Err(_) => return Err(self.broke(Kind::DeadLink, during)),
            }
        }
    }

    fn broke(&mut self, kind: Kind, during: &'static str) -> Error {
        self.broken = Some(kind.clone());
        Error::new(kind, during)
    }

    fn io_error(&mut self, error: std::io::Error, during: &'static str) -> Error {
        self.library_error(error.into(), during)
    }

    fn library_error(&mut self, error: async_imap::error::Error, during: &'static str) -> Error {
        let error = library_error(error, self.session.get_ref(), false, during);
        match error.kind() {
            // The connection itself is gone, or no longer to be trusted.
            Kind::Offline(_)
            | Kind::Closed
            | Kind::DeadLink
            | Kind::Tls
            | Kind::Refused { .. }
            | Kind::Unreadable => self.broke(error.kind().clone(), during),
            _ => error,
        }
    }

    fn need_selected(&self, during: &'static str) -> Result<()> {
        if self.opened == Opened::None {
            Err(Error::new(Kind::Misuse("no mailbox examined"), during))
        } else {
            Ok(())
        }
    }

    /// The wire form of a name for people: itself once UTF8=ACCEPT is
    /// enabled, else modified UTF-7.
    pub(crate) fn wire_form(&self, name: &str, during: &'static str) -> Result<String> {
        if name.is_empty() || name.contains(['\r', '\n', '\0']) {
            return Err(Error::new(Kind::Misuse("an unwritable name"), during));
        }
        Ok(if self.utf8() {
            name.to_owned()
        } else {
            utf7::encode(name)
        })
    }

    /// A mailbox's wire name as a quoted string.
    pub(crate) fn quote(&self, wire: &str, during: &'static str) -> Result<String> {
        if wire.contains(['\r', '\n', '\0']) || (!self.utf8() && !wire.is_ascii()) {
            return Err(Error::new(
                Kind::Misuse("a mailbox name not in its wire form"),
                during,
            ));
        }
        Ok(format!(
            "\"{}\"",
            wire.replace('\\', "\\\\").replace('"', "\\\"")
        ))
    }
}

/// A `UID FETCH` under way: its messages, one at a time. Left before its
/// end, the session is no longer in step with the server, and sends
/// nothing more.
#[derive(Debug)]
pub struct Fetching<'s> {
    session: &'s mut ReadSession,
    tag: RequestId,
    labels: bool,
    utf8: bool,
    /// The first answer that could not be read: given at the end, so the
    /// connection stays in step.
    failed: Option<Error>,
    done: bool,
    /// UIDs a `VANISHED (EARLIER)` named.
    vanished: Vec<u32>,
}

impl Fetching<'_> {
    /// The next message; `None` once the server answered the command.
    pub async fn next(&mut self) -> Result<Option<Fetched>> {
        const DURING: &str = "UID FETCH";
        if self.done {
            return Ok(None);
        }
        loop {
            let within = self.session.timeouts.answer;
            let (tag, labels, utf8) = (&self.tag, self.labels, self.utf8);
            let step = self
                .session
                .next(DURING, within, |r| {
                    step(r, tag, DURING, |r| match r {
                        Response::Fetch(_, attributes) => {
                            Answer::Fetched(fetch::fetched(attributes, labels, utf8))
                        }
                        // Only `(EARLIER)`: one without it tells of an
                        // expunge now, which the next catch-up reads.
                        Response::Vanished {
                            earlier: true,
                            uids,
                        } => Answer::Vanished(
                            uids.iter()
                                .flat_map(|r| r.clone())
                                .take(MAX_VANISHED)
                                .collect(),
                        ),
                        _ => Answer::Other,
                    })
                })
                .await;
            let step = match step {
                Ok(step) => step,
                Err(e) => {
                    self.done = true;
                    return Err(e);
                }
            };
            match step {
                Step::Untagged(Answer::Fetched(Ok(Some(fetched)))) => return Ok(Some(fetched)),
                Step::Untagged(Answer::Fetched(Err(()))) => {
                    self.failed
                        .get_or_insert(Error::new(Kind::Unreadable, DURING));
                }
                Step::Untagged(Answer::Vanished(uids)) => self.vanished.extend(uids),
                Step::Untagged(_) => {}
                Step::Bye(kind) => self.session.bye = Some(kind),
                Step::Done(result) => {
                    self.done = true;
                    return match self.failed.take() {
                        Some(e) => Err(e),
                        None => result.map(|_| None),
                    };
                }
            }
        }
    }
}

/// What one untagged answer to a `UID FETCH` held.
enum Answer {
    Fetched(std::result::Result<Option<Fetched>, ()>),
    Vanished(Vec<u32>),
    Other,
}

/// A `VANISHED` range is not taken whole past this: a server naming more
/// is not one to trust with what left.
const MAX_VANISHED: usize = 10_000_000;

impl Drop for Fetching<'_> {
    fn drop(&mut self) {
        if !self.done && self.session.broken.is_none() {
            self.session.broken = Some(Kind::Misuse("a fetch left before its end"));
        }
    }
}

/// One response, read into what the session needs of it: the library's
/// own type cannot be named, so nothing keeps it.
enum Step<T> {
    /// The command's tagged answer.
    Done(Result<Tagged>),
    Bye(Kind),
    Untagged(T),
}

fn step<T>(
    response: &Response<'_>,
    tag: &RequestId,
    during: &'static str,
    untagged: impl FnOnce(&Response<'_>) -> T,
) -> Step<T> {
    match response {
        Response::Done {
            tag: done,
            status,
            outcome,
        } if done == tag => Step::Done(match (status, &outcome.code) {
            (Status::Ok, _) => Ok(Tagged::read(outcome)),
            (Status::Bad, _) => Err(Error::new(Kind::Bad, during)),
            (_, Some(ResponseCode::TryCreate)) => Err(Error::new(Kind::Nonexistent, during)),
            (Status::No, _) => Err(Error::from_server(
                outcome.information.as_deref().unwrap_or(""),
                false,
                during,
            )),
            _ => Err(Error::new(Kind::Unreadable, during)),
        }),
        Response::Data {
            status: Status::Bye,
            outcome,
        } => Step::Bye(bye_kind(outcome.information.as_deref().unwrap_or(""))),
        other => Step::Untagged(untagged(other)),
    }
}

/// What wakes an IDLE.
enum Woke {
    Heard(Step<()>),
    Ended,
    Failed(std::io::Error),
    Time,
    Stop,
}

fn finish(notices: Notices, stopped: bool) -> Idled {
    if notices.any() {
        Idled::Changed(notices)
    } else if stopped {
        Idled::Stopped
    } else {
        Idled::TimedOut
    }
}

fn mailbox(data: &imap_proto::MailboxListData<'_>, utf8: bool) -> Mailbox {
    let wire = unescape(&data.name);
    let name = if utf8 {
        wire.clone()
    } else {
        utf7::decode(&wire).unwrap_or_else(|_| wire.clone())
    };
    let mut role = (wire == "INBOX").then_some(Role::Inbox);
    let mut selectable = true;
    for attribute in &data.name_attributes {
        match attribute {
            NameAttribute::NoSelect => selectable = false,
            NameAttribute::All => role = Some(Role::All),
            NameAttribute::Archive => role = Some(Role::Archive),
            NameAttribute::Drafts => role = Some(Role::Drafts),
            NameAttribute::Flagged => role = Some(Role::Flagged),
            NameAttribute::Junk => role = Some(Role::Junk),
            NameAttribute::Sent => role = Some(Role::Sent),
            NameAttribute::Trash => role = Some(Role::Trash),
            NameAttribute::Extension(e) if e.eq_ignore_ascii_case("\\Important") => {
                role = Some(Role::Important);
            }
            NameAttribute::Extension(e) if e.eq_ignore_ascii_case("\\NonExistent") => {
                selectable = false;
            }
            _ => {}
        }
    }
    Mailbox {
        wire,
        name,
        delimiter: data.delimiter.as_deref().map(unescape),
        role,
        selectable,
    }
}

/// What the library's error means. `login` says a `NO` answered a sign-in.
pub(crate) fn library_error(
    error: async_imap::error::Error,
    stream: &Guarded,
    login: bool,
    during: &'static str,
) -> Error {
    use async_imap::error::Error as Lib;
    if let Some(refusal) = stream.refusal() {
        return Error::new(
            Kind::Refused {
                verb: refusal.verb.clone(),
            },
            during,
        );
    }
    let kind = match error {
        Lib::Io(e) => match e.kind() {
            std::io::ErrorKind::UnexpectedEof => Kind::Closed,
            // The library's parser says so through `Other`; its text holds
            // what it could not read, and is dropped here.
            std::io::ErrorKind::Other => Kind::Unreadable,
            std::io::ErrorKind::InvalidData => Kind::Tls,
            kind => Kind::Offline(kind),
        },
        Lib::No(text) => return Error::from_server(&text, login, during),
        Lib::Bad(_) => Kind::Bad,
        Lib::ConnectionLost => Kind::Closed,
        Lib::Parse(_) => Kind::Unreadable,
        Lib::Validate(_) if login => Kind::AuthenticationFailed,
        _ => Kind::Misuse("the library refused the command"),
    };
    Error::new(kind, during)
}

/// What a `BYE` means: Gmail's texts, else the end of the connection.
pub(crate) fn bye_kind(text: &str) -> Kind {
    match Error::from_server(text, false, "BYE").kind() {
        Kind::No { .. } => Kind::Closed,
        kind => kind.clone(),
    }
}

fn capability_name(capability: &imap_proto::Capability<'_>) -> String {
    match capability {
        imap_proto::Capability::Imap4rev1 => "IMAP4REV1".to_owned(),
        imap_proto::Capability::Auth(mechanism) => {
            format!("AUTH={}", mechanism.to_ascii_uppercase())
        }
        imap_proto::Capability::Atom(atom) => atom.to_ascii_uppercase(),
    }
}

fn uid_set(uids: &str, during: &'static str) -> Result<()> {
    if !uids.is_empty()
        && uids
            .bytes()
            .all(|b| b.is_ascii_digit() || b":,*".contains(&b))
    {
        Ok(())
    } else {
        Err(Error::new(Kind::Misuse("not a UID set"), during))
    }
}
