//! The gesture session (triage.md section 12): the reading session, and a
//! second, closed list of the commands a gesture sends, used by the sender
//! alone. Its connection's guard reads every changing command's arguments
//! against [`Rules`] set from the server and the account at its start, in
//! every build: a form not allowed is never written, and the session sends
//! nothing more.
//!
//! Nothing here expunges a mailbox, closes one, or renames. A move without
//! MOVE marks `\Deleted` and expunges exactly the UIDs it copied; a label
//! is deleted only on Gmail, a Plus tard label hocus-owl created, its day
//! past, `STATUS` 0 just before. `APPEND` is a draft's version to
//! `\Drafts` ([`GestureSession::append_draft`]), where drafts go on the
//! server, or a sent message's copy to a plain server's Sent, found and
//! never created, once the account is known to append its own copies
//! ([`GestureSession::copies_to_sent`]).

use async_imap::imap_proto::rfc4315::UidSetMember;
use async_imap::imap_proto::{Response, ResponseCode, Status};
use owl_types::{ARCHIVE_NAMES, sent_name_rank};

use crate::error::{Error, Kind, Result};
use crate::fetch::{self, Fetched};
use crate::guard::{APPEND_LIMIT, Rules, is_day};
use crate::session::{Mailbox, Opened, ReadSession, Role, Selected};

/// What hocus-owl owns on an account, by the names people read: what a
/// gesture session may create and, on Gmail, remove.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Owned {
    /// Plus tard's roots, the account's own first (`Plus tard`, `Later`):
    /// `<root><delimiter><day>` is one day's label or folder.
    pub later: Vec<String>,
    /// The archive folder on a plain server as the account's settings name
    /// it (`archive-folder`); without one, the session finds it
    /// ([`GestureSession::archive`]).
    pub archive: Option<String>,
    /// The mark's label (`Marqué important`).
    pub important: Option<String>,
    /// The Plus tard labels hocus-owl created (the store's `own_labels`):
    /// the only ones [`GestureSession::delete_later`] may remove.
    pub created: Vec<String>,
}

/// A flag a gesture adds or removes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flag {
    Seen,
    /// `$Important` (RFC 8457): the mark, on a plain server.
    Important,
    /// `\Flagged`: a star, carried to a draft's version in Drafts only.
    Flagged,
}

impl Flag {
    fn wire(self) -> &'static str {
        match self {
            Flag::Seen => "\\Seen",
            Flag::Important => "$Important",
            Flag::Flagged => "\\Flagged",
        }
    }
}

/// A Gmail label a gesture adds or removes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Label {
    /// `\Inbox`: the message's place in the inbox.
    Inbox,
    /// A label by its name for people (`Plus tard/2026-12-03`).
    Named(String),
}

/// One `UID STORE`'s change: always a delta, never the bare forms that
/// replace (SYNC-40).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delta {
    AddFlags(Vec<Flag>),
    RemoveFlags(Vec<Flag>),
    /// Gmail only.
    AddLabels(Vec<Label>),
    RemoveLabels(Vec<Label>),
}

/// What a `UID STORE` was answered.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stored {
    /// The untagged `FETCH`es heard, with their UIDs: the stored messages'
    /// flags or labels and MODSEQ as the server now has them, and any
    /// other change it told of meanwhile.
    pub fetched: Vec<Fetched>,
    /// UIDs `[MODIFIED]` named: changed since `UNCHANGEDSINCE`, so left
    /// alone (RFC 7162 section 3.1.3). Only ours.
    pub modified: Vec<u32>,
    /// `FETCH`es the parser could not read (a label it does not know how to
    /// read): the server's word on them is still its tagged `OK`.
    pub unreadable: u32,
}

/// What a `UID MOVE` or `UID COPY` was answered.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Moved {
    /// `COPYUID`: each source UID and its UID in the destination. `None`
    /// when the server gave none, or one naming other UIDs than ours: the
    /// sender then leaves a move's new place to the next catch-up, and
    /// refuses a copy rather than expunge what it cannot find again.
    pub copied: Option<CopyUid>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyUid {
    /// The destination's UIDVALIDITY.
    pub uid_validity: u32,
    /// (source UID, destination UID), in the source's order.
    pub uids: Vec<(u32, u32)>,
}

/// What `CREATE` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Created {
    /// The name on the wire, to give `select`, `uid_move` and `status`.
    pub wire: String,
    /// It was there already (`[ALREADYEXISTS]`).
    pub existed: bool,
}

/// A plain server's Sent folder (opening.md section 3.2): its `\Sent`,
/// else an existing folder of [`owl_types::SENT_NAMES`]. Never created: a
/// folder the phone does not show would hide mail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentFolder {
    /// Its name on the wire, for `APPEND` and `EXAMINE`.
    pub wire: String,
    /// Its name for people: "Les envoyés vont dans : Sent".
    pub name: String,
}

/// What an `APPEND` was answered.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Appended {
    /// `APPENDUID`: the mailbox's UIDVALIDITY and the message's UID there,
    /// when the server says it.
    pub uid: Option<(u32, u32)>,
}

/// What [`GestureSession::delete_later`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deleted {
    Deleted,
    /// `STATUS` said it holds mail: left.
    NotEmpty,
    /// The server knows no such label.
    Gone,
}

/// A signed-in connection that reads and sends gestures.
#[derive(Debug)]
pub struct GestureSession {
    read: ReadSession,
    /// The guard's rules, as set: the session checks its own calls by them
    /// first, the guard the bytes after.
    rules: Rules,
    /// The account's own Plus tard root for people, with the delimiter.
    later_root: Option<String>,
    /// The server's hierarchy delimiter, when it has one.
    delimiter: Option<String>,
    /// The archive folder on a plain server, on the wire and for people,
    /// and whether the server listed it.
    archive: Option<Archive>,
    /// The `\Trash` and `\All` mailboxes, on the wire.
    trash: Option<String>,
    all: Option<String>,
    /// `\Junk` on the wire, where the server moves with UIDPLUS.
    junk: Option<String>,
    /// A plain server's Sent folder, when it has one.
    sent: Option<SentFolder>,
    /// `\Drafts` on the wire, where drafts go on the server.
    drafts: Option<String>,
}

/// A plain server's archive folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Archive {
    /// Its name on the wire, for `UID MOVE` and `SELECT`.
    pub wire: String,
    /// Its name for people, for `CREATE`.
    pub name: String,
    /// The server listed it: no `CREATE` before the first move.
    pub listed: bool,
}

impl GestureSession {
    /// Reads the mailboxes and sets the guard's rules: until then, the
    /// guard refuses every changing command.
    pub(crate) async fn start(mut read: ReadSession, owned: &Owned) -> Result<GestureSession> {
        const DURING: &str = "LIST";
        let mailboxes = read.list().await?;
        let delimiter = mailboxes
            .iter()
            .find(|m| m.role == Some(Role::Inbox))
            .or_else(|| mailboxes.iter().find(|m| m.delimiter.is_some()))
            .and_then(|m| m.delimiter.clone())
            .filter(|d| d.chars().count() == 1);
        let mut rules = Rules {
            gmail: read.is_gmail(),
            moves: read.has("MOVE"),
            uidplus: read.has("UIDPLUS"),
            append_limit: read.append_limit().unwrap_or(APPEND_LIMIT),
            ..Rules::default()
        };
        let (mut trash, mut all, mut drafts, mut junk) = (None, None, None, None);
        for mailbox in &mailboxes {
            match mailbox.role {
                None | Some(Role::Inbox) => {}
                Some(role) => {
                    if matches!(role, Role::All | Role::Trash | Role::Archive) {
                        rules.destinations.insert(mailbox.wire.clone());
                    }
                    rules.special.insert(mailbox.wire.clone());
                }
            }
            match mailbox.role {
                Some(Role::Trash) if mailbox.selectable => {
                    rules.trash.insert(mailbox.wire.clone());
                    trash.get_or_insert_with(|| mailbox.wire.clone());
                }
                Some(Role::All) if mailbox.selectable => {
                    rules.all.insert(mailbox.wire.clone());
                    all.get_or_insert_with(|| mailbox.wire.clone());
                }
                // Known to the guard whatever the server: never a copy, a
                // `STORE` or an expunge there. Spam's two gestures need MOVE
                // and UIDPLUS (spam.md, section 7).
                Some(Role::Junk) if mailbox.selectable => {
                    rules.junk.insert(mailbox.wire.clone());
                    if rules.moves && rules.uidplus {
                        junk.get_or_insert_with(|| mailbox.wire.clone());
                    }
                }
                Some(Role::Drafts) if mailbox.selectable => {
                    drafts.get_or_insert_with(|| mailbox.wire.clone());
                }
                // Back out of the Trash to where a gesture took it from: a
                // plain server's folders (section 11).
                None | Some(Role::Sent | Role::Archive) if !rules.gmail && mailbox.selectable => {
                    rules.returns.insert(mailbox.wire.clone());
                }
                _ => {}
            }
        }
        let archive = if rules.gmail {
            None
        } else {
            let wire = |name: &str| read.wire_form(name, DURING);
            Some(archive_of(&mailboxes, owned.archive.as_deref(), wire)?)
        };
        // Drafts go on the server only with a `\Drafts` and a `\Trash`
        // announced, UIDPLUS to say where each version is, and MOVE, so
        // that a version replaced is never expunged (writing.md section 4):
        // elsewhere they stay here, and no mailbox is made.
        let drafts = drafts.filter(|_| trash.is_some() && rules.uidplus && rules.moves);
        rules.drafts = drafts.clone();
        // Gmail files its own copy: no Sent of ours there.
        let sent = (!rules.gmail).then(|| sent_of(&mailboxes)).flatten();
        if let Some(archive) = &archive {
            rules.destinations.insert(archive.wire.clone());
            rules.creatable.insert(archive.wire.clone());
        }
        if let Some(important) = &owned.important {
            rules.creatable.insert(read.wire_form(important, DURING)?);
        }
        let mut later_root = None;
        if let Some(delimiter) = &delimiter {
            for root in &owned.later {
                let wire = read.wire_form(root, DURING)?;
                rules.later.push(format!("{wire}{delimiter}"));
            }
            later_root = owned.later.first().map(|root| format!("{root}{delimiter}"));
        }
        for name in &owned.created {
            let wire = read.wire_form(name, DURING)?;
            if rules.later_day(&wire).is_some() {
                rules.created.insert(wire);
            }
        }
        if !read.session.get_mut().guard_mut().set_rules(rules.clone()) {
            return Err(Error::misuse(
                "a gesture session without its own guard",
                DURING,
            ));
        }
        Ok(GestureSession {
            read,
            rules,
            later_root,
            delimiter,
            archive,
            trash,
            all,
            junk,
            sent,
            drafts,
        })
    }

    /// `\Drafts` on the wire, where drafts go on the server; `None` where
    /// they stay here (no `\Drafts` or `\Trash` announced, no UIDPLUS or
    /// MOVE).
    pub fn drafts(&self) -> Option<&str> {
        self.drafts.as_deref()
    }

    /// `APPEND` of a draft's version to `\Drafts` with `(\Draft \Seen)`,
    /// one literal of at most the server's limit (writing.md section 12).
    /// A `NO` (`[OVERQUOTA]`…) is the server's refusal: nothing was made.
    pub async fn append_draft(&mut self, bytes: &[u8]) -> Result<Appended> {
        const DURING: &str = "APPEND";
        let Some(drafts) = self.drafts.clone() else {
            return Err(Error::misuse(
                "a draft appended where drafts stay here",
                DURING,
            ));
        };
        let size = bytes.len() as u64;
        if size == 0 || size > self.rules.append_limit {
            return Err(Error::misuse("an APPEND over the server's limit", DURING));
        }
        let text = format!(
            "APPEND {} (\\Draft \\Seen) {{{size}}}",
            self.read.quote(&drafts, DURING)?
        );
        let tagged = self.read.literal_command(DURING, &text, bytes).await?;
        Ok(Appended {
            uid: tagged.append_uid,
        })
    }

    /// The UIDs, in the mailbox selected, of the message whose Message-ID
    /// is `id` (without its angle brackets): a draft's version by its
    /// upload marker (SYNC-14). Gmail's `X-GM-RAW "rfc822msgid:…"`, else
    /// `HEADER Message-ID`.
    pub async fn find_by_marker(&mut self, id: &str) -> Result<Vec<u32>> {
        const DURING: &str = "UID SEARCH";
        if id.is_empty() || !id.is_ascii() || id.contains([' ', '"', '\\', '{', '<', '>']) {
            return Err(Error::misuse("not a Message-ID of ours", DURING));
        }
        let criteria = if self.read.is_gmail() {
            format!("X-GM-RAW \"rfc822msgid:<{id}>\"")
        } else {
            format!("HEADER Message-ID \"<{id}>\"")
        };
        self.read.uid_search(&criteria).await
    }

    /// A plain server's Sent folder, by its special use, else by name;
    /// `None` on Gmail, or when the server has none (no copy is made, and
    /// none is created).
    pub fn sent(&self) -> Option<&SentFolder> {
        self.sent.as_ref()
    }

    /// The account appends its own copy of what it sends (`ClientSaves`):
    /// from now on this session's guard lets through exactly writing.md
    /// section 12's `APPEND` to its Sent. `None` when the server has no
    /// Sent folder; a misuse on Gmail, which files its own.
    pub fn copies_to_sent(&mut self) -> Result<Option<&SentFolder>> {
        const DURING: &str = "APPEND";
        if self.read.is_gmail() {
            return Err(Error::misuse("a copy appended on Gmail", DURING));
        }
        let Some(sent) = &self.sent else {
            return Ok(None);
        };
        if !self
            .read
            .session
            .get_mut()
            .guard_mut()
            .sent(Some(&sent.wire))
        {
            return Err(Error::misuse(
                "a gesture session without its own guard",
                DURING,
            ));
        }
        self.rules.sent = Some(sent.wire.clone());
        Ok(Some(sent))
    }

    /// The largest copy [`append_sent`](Self::append_sent) carries: the
    /// server's `APPENDLIMIT`, else 35 MB.
    pub fn append_limit(&self) -> u64 {
        self.rules.append_limit
    }

    /// The server files its own copy (`ServerSaves`): no `APPEND` from now
    /// on.
    pub fn no_copies_to_sent(&mut self) {
        self.read.session.get_mut().guard_mut().sent(None);
        self.rules.sent = None;
    }

    /// `APPEND` of a sent message's `bytes` to Sent with `(\Seen)`, one
    /// literal of at most the server's limit (writing.md section 12),
    /// once [`copies_to_sent`](Self::copies_to_sent) allowed it. A `NO`
    /// (`[OVERQUOTA]`…) is the server's refusal: nothing was made.
    pub async fn append_sent(&mut self, bytes: &[u8]) -> Result<Appended> {
        const DURING: &str = "APPEND";
        let Some(sent) = self.rules.sent.clone() else {
            return Err(Error::misuse("an APPEND where none was allowed", DURING));
        };
        let size = bytes.len() as u64;
        if size == 0 || size > self.rules.append_limit {
            return Err(Error::misuse("an APPEND over the server's limit", DURING));
        }
        let text = format!(
            "APPEND {} (\\Seen) {{{size}}}",
            self.read.quote(&sent, DURING)?
        );
        let tagged = self.read.literal_command(DURING, &text, bytes).await?;
        Ok(Appended {
            uid: tagged.append_uid,
        })
    }

    /// The UIDs in Sent of the message whose Message-ID is `id` (without
    /// its angle brackets): where a sent copy is, ours perhaps appended
    /// with its answer lost (SYNC-14), or the server's own (SYNC-11). Sent
    /// is examined: the session holds nothing selected read-write after.
    pub async fn find_in_sent(&mut self, id: &str) -> Result<Vec<u32>> {
        const DURING: &str = "UID SEARCH";
        let Some(sent) = self.sent.clone() else {
            return Err(Error::misuse("a search in a Sent folder not found", DURING));
        };
        // Ours are `<random@domain>`: anything else cannot be one.
        if id.is_empty() || !id.is_ascii() || id.contains([' ', '"', '\\', '{', '<', '>']) {
            return Err(Error::misuse("not a Message-ID of ours", DURING));
        }
        self.read.examine(&sent.wire).await?;
        self.read
            .uid_search(&format!("HEADER Message-ID \"<{id}>\""))
            .await
    }

    /// The `\Trash` mailbox on the wire: without one, no Corbeille
    /// (triage.md section 11).
    pub fn trash(&self) -> Option<&str> {
        self.trash.as_deref()
    }

    /// Spam on the wire: a `\Junk` mailbox, where the server has MOVE and
    /// UIDPLUS; without one, no Spam gesture (spam.md, section 1).
    pub fn junk(&self) -> Option<&str> {
        self.junk.as_deref()
    }

    /// Gmail's `\All` on the wire.
    pub fn all_mail(&self) -> Option<&str> {
        self.all.as_deref()
    }

    /// Whether mail may go back out of the Trash to `wire`, where a Trash
    /// gesture took it from: INBOX, `\All`, the archive folder, and on a
    /// plain server its own folders, `\Sent` and `\Archive`.
    pub fn returns_to(&self, wire: &str) -> bool {
        wire.eq_ignore_ascii_case("INBOX")
            || self.rules.destinations.contains(wire)
            || self.rules.returns.contains(wire)
    }

    /// A plain server's archive folder, on the wire (section 2): the
    /// account's setting, else its `\Archive`, else an existing "Archive"
    /// or "Archives", else "Archives", which the first Ranger creates.
    /// `None` on Gmail.
    pub fn archive(&self) -> Option<&Archive> {
        self.archive.as_ref()
    }

    /// The text of the last command's tagged `NO`, taken: the server's
    /// own words, which the journal keeps for people to read. Never logged:
    /// it may name a label or an address.
    pub fn said(&mut self) -> Option<String> {
        self.read.take_said()
    }

    /// The reading half: everything a [`ReadSession`] does, through this
    /// connection's guard.
    pub fn read(&mut self) -> &mut ReadSession {
        &mut self.read
    }

    /// The name of `day`'s Plus tard label or folder for people
    /// (`Plus tard/2026-12-03`), in the account's own root and the server's
    /// delimiter; `None` when either is unknown.
    pub fn later_name(&self, day: &str) -> Option<String> {
        let root = self.later_root.as_ref()?;
        is_day(day).then(|| format!("{root}{day}"))
    }

    /// The folder of a Plus tard day's label (`Plus tard/2026-12-03`) on a
    /// plain server, for people: its root and day joined by the server's
    /// delimiter (`Plus tard.2026-12-03`). `None` for another name, a root
    /// the account does not own, or a server without a delimiter.
    pub fn later_folder(&self, label: &str) -> Option<String> {
        let day = later_label_day(label)?;
        let root = &label[..label.len() - day.len() - 1];
        let folder = format!("{root}{}{day}", self.delimiter.as_deref()?);
        let wire = self.read.wire_form(&folder, "later_folder").ok()?;
        self.rules.later_day(&wire).map(|_| folder)
    }

    /// A Plus tard label hocus-owl created since this session began (a
    /// `STORE` made it, and the store recorded it): one
    /// [`delete_later`](Self::delete_later) may remove.
    pub fn own(&mut self, name: &str) -> Result<()> {
        let wire = self.read.wire_form(name, "own")?;
        if self.rules.later_day(&wire).is_none() {
            return Err(Error::misuse("not a Plus tard name", "own"));
        }
        self.read.session.get_mut().guard_mut().own(&wire);
        self.rules.created.insert(wire);
        Ok(())
    }

    /// Opens a synced mailbox read-write (`SELECT`, with CONDSTORE where
    /// the server has it). Left with [`unselect`](Self::unselect), never
    /// `CLOSE`, which would expunge.
    pub async fn select(&mut self, wire: &str) -> Result<Selected> {
        self.read.open("SELECT", wire).await
    }

    /// Leaves the mailbox (`UNSELECT`), expunging nothing.
    pub async fn unselect(&mut self) -> Result<()> {
        self.read.unselect().await
    }

    /// `UID STORE` of a delta on `uids` of the selected mailbox; with
    /// `unchanged_since`, only on messages whose MODSEQ is not above it.
    pub async fn uid_store(
        &mut self,
        uids: &[u32],
        delta: &Delta,
        unchanged_since: Option<u64>,
    ) -> Result<Stored> {
        const DURING: &str = "UID STORE";
        self.need_writable(DURING)?;
        let set = uid_set_of(uids, DURING)?;
        if unchanged_since.is_some() && !self.read.condstore() {
            return Err(Error::misuse("UNCHANGEDSINCE without CONDSTORE", DURING));
        }
        let flags = |flags: &[Flag]| flags.iter().map(|f| f.wire().to_owned()).collect();
        let (item, values): (&str, Vec<String>) = match delta {
            Delta::AddFlags(f) => ("+FLAGS", flags(f)),
            Delta::RemoveFlags(f) => ("-FLAGS", flags(f)),
            Delta::AddLabels(l) => ("+X-GM-LABELS", self.labels(l, DURING)?),
            Delta::RemoveLabels(l) => ("-X-GM-LABELS", self.labels(l, DURING)?),
        };
        if values.is_empty() {
            return Err(Error::misuse("a store of nothing", DURING));
        }
        let mut text = format!("UID STORE {set}");
        if let Some(modseq) = unchanged_since {
            text.push_str(&format!(" (UNCHANGEDSINCE {modseq})"));
        }
        text.push_str(&format!(" {item} ({})", values.join(" ")));
        let (mut stored, modified, heard) = self.store(DURING, &text).await?;
        let named = |n: u32| modified.iter().any(|r| r.contains(&n));
        stored.modified = uids.iter().copied().filter(|uid| named(*uid)).collect();
        if self.read.is_gmail() && !modified.is_empty() {
            // Gmail names sequence numbers in `[MODIFIED]`, even for a
            // `UID STORE` (seen on the test account, 2026-11-23), and tells
            // each such message's UID in the `FETCH` it sends with it. One it
            // does not tell of leaves every message of the store to read
            // again: a change taken for made would hide the phone's.
            stored.modified.extend(
                heard
                    .iter()
                    .filter(|(seq, uid)| named(*seq) && uids.contains(uid))
                    .map(|(_, uid)| *uid),
            );
            if stored.modified.is_empty() {
                stored.modified = uids.to_vec();
            }
        }
        stored.modified.sort_unstable();
        stored.modified.dedup();
        Ok(stored)
    }

    /// `UID MOVE` of `uids` to INBOX, `\All`, `\Trash`, `\Junk`, the
    /// archive folder or a Plus tard folder (`to`, on the wire); out of the
    /// Trash or Junk, on a plain server, also to the folder a gesture took
    /// them from.
    pub async fn uid_move(&mut self, uids: &[u32], to: &str) -> Result<Moved> {
        const DURING: &str = "UID MOVE";
        self.need_writable(DURING)?;
        if !self.read.has("MOVE") {
            return Err(Error::misuse("MOVE on a server without it", DURING));
        }
        self.copy_or_move(DURING, uids, to).await
    }

    /// `UID COPY`, the first step of a move on a plain server without MOVE:
    /// the copies are checked by `COPYUID` (or by reading the destination)
    /// before [`uid_expunge`](Self::uid_expunge) removes the originals
    /// (SYNC-04).
    pub async fn uid_copy(&mut self, uids: &[u32], to: &str) -> Result<Moved> {
        const DURING: &str = "UID COPY";
        self.need_writable(DURING)?;
        self.need_move_by_copy(DURING)?;
        self.copy_or_move(DURING, uids, to).await
    }

    /// The end of a move without MOVE, once the copies are checked: exactly
    /// `uids` marked `\Deleted`, then `UID EXPUNGE` of exactly them. When
    /// the mark is refused, it is taken back from them.
    pub async fn uid_expunge(&mut self, uids: &[u32]) -> Result<()> {
        const DURING: &str = "UID EXPUNGE";
        self.need_writable(DURING)?;
        self.need_move_by_copy(DURING)?;
        let set = uid_set_of(uids, DURING)?;
        let marked = self
            .store("UID STORE", &format!("UID STORE {set} +FLAGS (\\Deleted)"))
            .await;
        if let Err(e) = marked {
            // The guard lets only this through now; its own answer does not
            // change what the caller hears.
            let text = format!("UID STORE {set} -FLAGS (\\Deleted)");
            let _ = self.store("UID STORE", &text).await;
            return Err(e);
        }
        let text = format!("UID EXPUNGE {set}");
        self.read.command(DURING, &text, |_| Ok(())).await.map(drop)
    }

    /// `CREATE` of a name hocus-owl owns: a Plus tard folder or label, the
    /// archive folder, the mark's label. Its name for people.
    pub async fn create(&mut self, name: &str) -> Result<Created> {
        const DURING: &str = "CREATE";
        let wire = self.read.wire_form(name, DURING)?;
        let text = format!("CREATE {}", self.read.quote(&wire, DURING)?);
        match self.read.command(DURING, &text, |_| Ok(())).await {
            Ok(_) => Ok(Created {
                wire,
                existed: false,
            }),
            Err(e) if matches!(e.kind(), Kind::No { code: Some(c) } if c == "ALREADYEXISTS") => {
                Ok(Created {
                    wire,
                    existed: true,
                })
            }
            Err(e) => Err(e),
        }
    }

    /// Gmail only: removes a Plus tard label hocus-owl created (its name
    /// for people), its day before `today` (`YYYY-MM-DD`), once `STATUS`
    /// just before says it holds nothing. A Gmail label is not mail: no
    /// mail is touched (triage.md section 12, "Safety", case 1).
    pub async fn delete_later(&mut self, name: &str, today: &str) -> Result<Deleted> {
        const DURING: &str = "DELETE";
        let misuse = |what| Err(Error::misuse(what, DURING));
        if !self.read.is_gmail() {
            return misuse("DELETE on a plain server, where it deletes mail");
        }
        let wire = self.read.wire_form(name, DURING)?;
        let day = self.rules.later_day(&wire);
        let Some(day) = day else {
            return misuse("DELETE of a name not Plus tard's");
        };
        if !is_day(today) || day >= today {
            return misuse("DELETE of a Plus tard label not yet past");
        }
        if !self.rules.created.contains(&wire) {
            return misuse("DELETE of a label Hocus Owl did not create");
        }
        let status = match self.read.status(&wire).await {
            Ok(status) => status,
            Err(e) if *e.kind() == Kind::Nonexistent => return Ok(Deleted::Gone),
            Err(e) => return Err(e),
        };
        if status.messages != Some(0) {
            return Ok(Deleted::NotEmpty);
        }
        let text = format!("DELETE {}", self.read.quote(&wire, DURING)?);
        match self.read.command(DURING, &text, |_| Ok(())).await {
            Ok(_) => {
                self.rules.created.remove(&wire);
                Ok(Deleted::Deleted)
            }
            Err(e) if *e.kind() == Kind::Nonexistent => Ok(Deleted::Gone),
            Err(e) => Err(e),
        }
    }

    /// `LOGOUT`, and the connection's end.
    pub async fn logout(self) -> Result<()> {
        self.read.logout().await
    }

    // --- the machinery ---

    fn need_writable(&self, during: &'static str) -> Result<()> {
        if self.read.opened == Opened::ReadWrite {
            Ok(())
        } else {
            Err(Error::misuse("no mailbox selected read-write", during))
        }
    }

    fn need_move_by_copy(&self, during: &'static str) -> Result<()> {
        let read = &self.read;
        if read.is_gmail() || read.has("MOVE") || !read.has("UIDPLUS") {
            Err(Error::misuse(
                "a move by copy where it is not the way",
                during,
            ))
        } else {
            Ok(())
        }
    }

    /// Labels on the wire: `\Inbox`, or a name quoted.
    fn labels(&self, labels: &[Label], during: &'static str) -> Result<Vec<String>> {
        if !self.read.is_gmail() {
            return Err(Error::misuse("labels on a plain server", during));
        }
        labels
            .iter()
            .map(|label| match label {
                Label::Inbox => Ok("\\Inbox".to_owned()),
                Label::Named(name) => {
                    let wire = self.read.wire_form(name, during)?;
                    self.read.quote(&wire, during)
                }
            })
            .collect()
    }

    /// A `UID STORE` and its answers; `[MODIFIED]`'s ranges, and each
    /// `FETCH`'s sequence number and UID, beside.
    async fn store(
        &mut self,
        during: &'static str,
        text: &str,
    ) -> Result<(Stored, Vec<std::ops::RangeInclusive<u32>>, Vec<(u32, u32)>)> {
        let (gmail, utf8) = (self.read.is_gmail(), self.read.utf8());
        let mut stored = Stored::default();
        // Each `FETCH` heard: its sequence number and UID.
        let mut heard = Vec::new();
        let tagged = self
            .read
            .command(during, text, |response| {
                if let Response::Fetch(seq, attributes) = response {
                    match fetch::fetched(attributes, gmail, utf8) {
                        Ok(Some(fetched)) => {
                            heard.push((*seq, fetched.uid));
                            stored.fetched.push(fetched);
                        }
                        // Without its UID: not one to tell of.
                        Ok(None) => {}
                        Err(()) => stored.unreadable += 1,
                    }
                }
                Ok(())
            })
            .await?;
        Ok((stored, tagged.modified.unwrap_or_default(), heard))
    }

    async fn copy_or_move(
        &mut self,
        during: &'static str,
        uids: &[u32],
        to: &str,
    ) -> Result<Moved> {
        let set = uid_set_of(uids, during)?;
        let text = format!("{during} {set} {}", self.read.quote(to, during)?);
        let mut heard = None;
        let tagged = self
            .read
            .command(during, &text, |response| {
                // RFC 6851: a MOVE's COPYUID comes untagged, before the
                // expunges.
                if let Response::Data {
                    status: Status::Ok,
                    outcome,
                } = response
                    && let Some(ResponseCode::CopyUid(validity, from, to)) = &outcome.code
                {
                    heard = Some((*validity, from.clone(), to.clone()));
                }
                Ok(())
            })
            .await?;
        let copied = heard
            .or(tagged.copy_uid)
            .and_then(|(validity, from, to)| copy_uid(validity, &from, &to, uids));
        Ok(Moved { copied })
    }
}

/// The archive folder: the setting's, the server's `\\Archive`, an existing
/// "Archive" or "Archives", else "Archives" to create.
fn archive_of(
    mailboxes: &[crate::session::Mailbox],
    configured: Option<&str>,
    wire_form: impl Fn(&str) -> Result<String>,
) -> Result<Archive> {
    if let Some(name) = configured.map(str::trim).filter(|n| !n.is_empty()) {
        let wire = wire_form(name)?;
        let listed = mailboxes.iter().any(|m| m.wire == wire);
        return Ok(Archive {
            wire,
            name: name.to_owned(),
            listed,
        });
    }
    let found = mailboxes
        .iter()
        .find(|m| m.role == Some(Role::Archive))
        .or_else(|| {
            ARCHIVE_NAMES.iter().find_map(|name| {
                mailboxes
                    .iter()
                    .find(|m| m.name == *name && m.role.is_none() && m.selectable)
            })
        });
    Ok(match found {
        Some(m) => Archive {
            wire: m.wire.clone(),
            name: m.name.clone(),
            listed: true,
        },
        None => Archive {
            wire: wire_form(ARCHIVE_NAMES[1])?,
            name: ARCHIVE_NAMES[1].to_owned(),
            listed: false,
        },
    })
}

/// The Sent folder: its `\Sent`, else an existing folder of no special use
/// named as [`owl_types::sent_name_rank`] ranks them, the best first.
fn sent_of(mailboxes: &[Mailbox]) -> Option<SentFolder> {
    let found = mailboxes
        .iter()
        .find(|m| m.role == Some(Role::Sent) && m.selectable)
        .or_else(|| {
            mailboxes
                .iter()
                .filter(|m| m.role.is_none() && m.selectable)
                .filter_map(|m| sent_name_rank(&m.name).map(|rank| (rank, m)))
                .min_by_key(|(rank, _)| *rank)
                .map(|(_, m)| m)
        })?;
    Some(SentFolder {
        wire: found.wire.clone(),
        name: found.name.clone(),
    })
}

/// `COPYUID`'s pairs, when it names exactly as many UIDs as were sent, all
/// of them ours.
fn copy_uid(
    uid_validity: u32,
    from: &[UidSetMember],
    to: &[UidSetMember],
    sent: &[u32],
) -> Option<CopyUid> {
    let from = expand(from, sent.len())?;
    let to = expand(to, sent.len())?;
    if from.len() != to.len() || from.iter().any(|uid| !sent.contains(uid)) {
        return None;
    }
    Some(CopyUid {
        uid_validity,
        uids: from.into_iter().zip(to).collect(),
    })
}

/// A UID set's members in order, or `None` past `max`.
fn expand(set: &[UidSetMember], max: usize) -> Option<Vec<u32>> {
    let mut out = Vec::new();
    for member in set {
        match member {
            UidSetMember::Uid(uid) => out.push(*uid),
            UidSetMember::UidRange(range) => {
                let n = usize::try_from(range.end().checked_sub(*range.start())?).ok()?;
                if out.len() + n >= max {
                    return None;
                }
                out.extend(range.clone());
            }
        }
        if out.len() > max {
            return None;
        }
    }
    Some(out)
}

/// A UID set naming exactly `uids`: consecutive ones as ranges, never `*`.
pub fn uid_set(uids: &[u32]) -> Result<String> {
    uid_set_of(uids, "UID set")
}

fn uid_set_of(uids: &[u32], during: &'static str) -> Result<String> {
    let mut sorted = uids.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    if sorted.first().is_none_or(|&uid| uid == 0) {
        return Err(Error::misuse("not UIDs", during));
    }
    let mut parts = Vec::new();
    let mut uids = sorted.into_iter().peekable();
    while let Some(start) = uids.next() {
        let mut end = start;
        while let Some(next) = uids.next_if(|&uid| end.checked_add(1) == Some(uid)) {
            end = next;
        }
        parts.push(if start == end {
            start.to_string()
        } else {
            format!("{start}:{end}")
        });
    }
    Ok(parts.join(","))
}

/// The day of a Plus tard label by the journal's name (`root/day`).
fn later_label_day(label: &str) -> Option<&str> {
    let (_, day) = label.rsplit_once('/')?;
    is_day(day).then_some(day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_imap::imap_proto::AttributeValue;

    use crate::session::{Tagged, modified};

    /// Gmail's lines as its documentation of the IMAP extensions gives them
    /// (developers.google.com/gmail/imap/imap-extensions), and RFC 4315's,
    /// 6851's and 7162's examples, through the library's parser: each one
    /// read whole, into what the session takes from it.
    #[test]
    fn the_parser_reads_gmail_s_and_the_rfcs_answers() {
        let parse = |line: &str| -> Response<'static> {
            let line = format!("{line}\r\n");
            let (rest, response) =
                Response::parse(line.as_bytes()).unwrap_or_else(|e| panic!("{line:?}: {e:?}"));
            assert!(rest.is_empty(), "{line:?}");
            response.into_owned()
        };
        // Gmail's `STORE +X-GM-LABELS` answer, as documented: no UID.
        let fetch =
            parse(r#"* 1 FETCH (X-GM-LABELS (\Inbox \Sent Important "Muy Importante" foo))"#);
        let Response::Fetch(1, attributes) = &fetch else {
            panic!("{fetch:?}");
        };
        assert_eq!(fetch::fetched(attributes, true, false), Ok(None));
        // A `UID STORE`'s: the UID, and MODSEQ with CONDSTORE.
        let fetch = parse(
            r#"* 1 FETCH (X-GM-LABELS (\Inbox "Plus tard/2026-12-03") UID 302 MODSEQ (41306))"#,
        );
        let Response::Fetch(_, attributes) = &fetch else {
            panic!("{fetch:?}");
        };
        let fetched = fetch::fetched(attributes, true, false).unwrap().unwrap();
        assert_eq!(fetched.uid, 302);
        assert_eq!(fetched.modseq, Some(41306));
        assert_eq!(
            fetched.gm_labels.as_deref(),
            Some(&["\\Inbox".to_owned(), "Plus tard/2026-12-03".to_owned()][..])
        );
        let fetch = parse(r"* 4 FETCH (UID 305 MODSEQ (41320) FLAGS (\Seen))");
        let Response::Fetch(_, attributes) = &fetch else {
            panic!("{fetch:?}");
        };
        assert!(
            attributes
                .iter()
                .any(|a| matches!(a, AttributeValue::ModSeq(41320)))
        );
        // RFC 7162's conditional store: the code is not the parser's, so it
        // stays in the text.
        let done = parse("d105 OK [MODIFIED 7,9] Conditional STORE failed");
        let Response::Done { outcome, .. } = &done else {
            panic!("{done:?}");
        };
        assert!(outcome.code.is_none());
        let modified = Tagged::read(outcome).modified.unwrap();
        assert!(modified.iter().all(|r| r.start() == r.end()));
        assert_eq!(
            modified.iter().map(|r| *r.start()).collect::<Vec<_>>(),
            [7, 9]
        );
        // RFC 6851's MOVE: COPYUID untagged, then the expunges.
        let ok = parse("* OK [COPYUID 432432 42:69 1202:1229]");
        let Response::Data { outcome, .. } = &ok else {
            panic!("{ok:?}");
        };
        assert!(matches!(
            outcome.code,
            Some(ResponseCode::CopyUid(432_432, _, _))
        ));
        assert!(matches!(parse("* 22 EXPUNGE"), Response::Expunge(22)));
        assert!(matches!(
            parse("* VANISHED 304,319:320"),
            Response::Vanished { earlier: false, .. }
        ));
        // RFC 4315's COPY: COPYUID tagged.
        let done = parse("A003 OK [COPYUID 38505 304,319:320 3956:3958] Done");
        let Response::Done { outcome, .. } = &done else {
            panic!("{done:?}");
        };
        assert!(Tagged::read(outcome).copy_uid.is_some());
        // Gmail's SELECT, as spike 6 saw it.
        let ok = parse(
            r"* OK [PERMANENTFLAGS (\Answered \Flagged \Draft \Deleted \Seen $NotPhishing $Phishing \*)] Flags permitted.",
        );
        let Response::Data { outcome, .. } = &ok else {
            panic!("{ok:?}");
        };
        assert!(matches!(&outcome.code, Some(ResponseCode::PermanentFlags(f)) if f.len() == 8));
        let done = parse("a3 OK [READ-WRITE] [Gmail]/All Mail selected. (Success)");
        let Response::Done { outcome, .. } = &done else {
            panic!("{done:?}");
        };
        assert!(!Tagged::read(outcome).read_only);
        let done = parse("a3 OK [READ-ONLY] INBOX selected. (Success)");
        let Response::Done { outcome, .. } = &done else {
            panic!("{done:?}");
        };
        assert!(Tagged::read(outcome).read_only);
    }

    #[test]
    fn modified_reads_its_set_or_stands_for_all() {
        let ends = |text: &str| {
            modified(text).map(|ranges| {
                ranges
                    .iter()
                    .map(|r| (*r.start(), *r.end()))
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(ends("[MODIFIED 7,9:11] x"), Some(vec![(7, 7), (9, 11)]));
        assert_eq!(ends("[MODIFIED 3]"), Some(vec![(3, 3)]));
        assert_eq!(ends("[MODIFIED 3,*] x"), Some(vec![(1, u32::MAX)]));
        assert_eq!(ends("[MODIFIED"), None);
        assert_eq!(ends("Success"), None);
        assert_eq!(ends("[NOMODSEQ] x"), None);
    }

    #[test]
    fn the_archive_folder_is_found_as_section_2_says() {
        use crate::session::Mailbox;
        let mailbox = |name: &str, role: Option<Role>| Mailbox {
            wire: crate::utf7::encode(name),
            name: name.to_owned(),
            delimiter: Some("/".to_owned()),
            role,
            selectable: true,
        };
        let wire = |name: &str| Ok(crate::utf7::encode(name));
        let found = |boxes: &[Mailbox], configured: Option<&str>| {
            let a = archive_of(boxes, configured, wire).unwrap();
            (a.name, a.listed)
        };
        let inbox = mailbox("INBOX", Some(Role::Inbox));
        let all = [
            inbox.clone(),
            mailbox("Archives", None),
            mailbox("Classement", Some(Role::Archive)),
        ];
        // `\Archive` first, whatever its name.
        assert_eq!(found(&all, None), ("Classement".to_owned(), true));
        // Then an existing "Archive" or "Archives".
        assert_eq!(found(&all[..2], None), ("Archives".to_owned(), true));
        let one = [inbox.clone(), mailbox("Archive", None)];
        assert_eq!(found(&one, None), ("Archive".to_owned(), true));
        // Else "Archives", which the first Ranger creates.
        assert_eq!(
            found(std::slice::from_ref(&inbox), None),
            ("Archives".to_owned(), false)
        );
        // The setting wins, listed or not, in the server's wire form.
        assert_eq!(found(&all, Some("Rangées")), ("Rangées".to_owned(), false));
        let a = archive_of(&all, Some("Rangées"), wire).unwrap();
        assert_eq!(a.wire, "Rang&AOk-es");
        assert_eq!(found(&all, Some(" ")), ("Classement".to_owned(), true));
    }

    #[test]
    fn the_sent_folder_is_found_by_its_use_else_by_name_never_made() {
        let mailbox = |name: &str, role: Option<Role>, selectable: bool| Mailbox {
            wire: crate::utf7::encode(name),
            name: name.to_owned(),
            delimiter: Some(".".to_owned()),
            role,
            selectable,
        };
        let found = |boxes: &[Mailbox]| sent_of(boxes).map(|s| s.name);
        let inbox = mailbox("INBOX", Some(Role::Inbox), true);
        let named = [
            inbox.clone(),
            mailbox("Envoyés", None, true),
            mailbox("INBOX.Sent", None, true),
            mailbox("Sent Items", None, true),
        ];
        // `\Sent` first, whatever its name.
        let mut with_use = named.to_vec();
        with_use.push(mailbox("Courrier envoyé", Some(Role::Sent), true));
        assert_eq!(found(&with_use).as_deref(), Some("Courrier envoyé"));
        // Then by name: the list's order, at the top before under INBOX.
        assert_eq!(found(&named).as_deref(), Some("INBOX.Sent"));
        assert_eq!(found(&named[..2]).as_deref(), Some("Envoyés"));
        let sent = sent_of(&named[..2]).unwrap();
        assert_eq!(sent.wire, "Envoy&AOk-s");
        // A folder that cannot be selected, or with another use, is none.
        assert_eq!(found(&[inbox.clone(), mailbox("Sent", None, false)]), None);
        assert_eq!(
            found(&[inbox.clone(), mailbox("Sent", Some(Role::Drafts), true)]),
            None
        );
        // None at all: none made.
        assert_eq!(found(&[inbox, mailbox("Projets", None, true)]), None);
    }

    #[test]
    fn uid_sets_name_exactly_the_uids() {
        assert_eq!(uid_set_of(&[9, 3, 4, 5, 7, 4], "t").unwrap(), "3:5,7,9");
        assert_eq!(uid_set_of(&[1], "t").unwrap(), "1");
        assert!(uid_set_of(&[], "t").is_err());
        assert!(uid_set_of(&[0, 1], "t").is_err());
        // The highest UID a server may give, at a range's end.
        assert_eq!(
            uid_set_of(&[u32::MAX, u32::MAX - 1], "t").unwrap(),
            format!("{}:{}", u32::MAX - 1, u32::MAX)
        );
    }

    #[test]
    fn copyuid_is_taken_only_for_our_uids() {
        let members = |s: &[(u32, u32)]| -> Vec<UidSetMember> {
            s.iter()
                .map(|&(a, b)| {
                    if a == b {
                        UidSetMember::Uid(a)
                    } else {
                        UidSetMember::UidRange(a..=b)
                    }
                })
                .collect()
        };
        let pairs = copy_uid(
            7,
            &members(&[(4, 4), (8, 9)]),
            &members(&[(20, 22)]),
            &[4, 8, 9],
        );
        assert_eq!(pairs.unwrap().uids, [(4, 20), (8, 21), (9, 22)]);
        // More than we sent, or others: not ours to trust.
        assert!(
            copy_uid(
                7,
                &members(&[(1, 1_000_000)]),
                &members(&[(1, 1_000_000)]),
                &[4]
            )
            .is_none()
        );
        assert!(copy_uid(7, &members(&[(5, 5)]), &members(&[(20, 20)]), &[4]).is_none());
    }
}
