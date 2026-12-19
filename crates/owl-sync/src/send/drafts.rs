//! Drafts on the server (writing.md section 4, #110): a draft's records,
//! sent as the others are, one at a time, in order.
//!
//! An upload (`save_draft`; an agent's `create_draft` and `update_draft`
//! with a version) reads Drafts first, and goes by what it finds there:
//!
//! - its own version already there (an `APPEND` whose answer was lost,
//!   SYNC-14): taken as appended, an extra copy of it moved to `\Trash`;
//! - else the base is read (SYNC-13, [`decide`]). There, or none yet: the
//!   version is appended (`(\Draft \Seen)`). Gone with a successor (a
//!   `\Draft` of the same conversation, not one of ours): the successor
//!   becomes the draft, or, changed here too, the conflict is raised. Gone
//!   without one: the draft is "supprimé ou envoyé ailleurs". There, or
//!   none yet, beside a `\Draft` of the same conversation written elsewhere
//!   (#235): ours with nothing written in it since its opening yields (its
//!   versions to `\Trash`, the other the draft, never touched); written,
//!   the conflict is raised (#283). An upload recorded only to read
//!   Drafts, ours in step with its base, appends nothing, whatever it
//!   finds ([`Upload::in_step`]).
//!
//! Once the new version is confirmed, the ones it replaced are moved to
//! `\Trash` (SYNC-04: never the source before the destination). A discard,
//! and a send's end, move every version still there to `\Trash`.
//!
//! What is moved is what is proved ours. A version is looked for where the
//! store knows it, and, built here, by its Message-ID and size wherever the
//! store does not ([`leaving`], #236): an `APPEND` whose answer was lost
//! leaves no stray copy behind, and an upload "to verify" whose draft ended
//! meanwhile still looks for its own. One function says a message a copy of
//! a version built here ([`is_copy`]), for the upload's own version as for
//! the others (#279): under our Message-ID with another size, it was
//! written elsewhere, and is neither taken as appended nor moved. On a
//! plain server, where the store knows a version is a mailbox, its
//! UIDVALIDITY and a UID: under another UIDVALIDITY (Drafts rebuilt,
//! SYNC-02) that UID is any message's, and the place says nothing
//! ([`Sought::Unknown`], #273): nothing is moved on its account, and the
//! base is neither there nor gone, the upload going as a first one does.
//!
//! An `APPEND` answered whose place the server then does not say (Gmail
//! without its id for it) is "to verify", never refused, and its bytes
//! count in the day's uploads from that answer ([`to_verify`], #237).
//!
//! Nothing is ever expunged or flagged `\Deleted`: drafts go on the server
//! only where it moves (MOVE), says where (UIDPLUS), and announces a
//! `\Drafts` and a `\Trash` ([`GestureSession::drafts`]); elsewhere they
//! stay here and their records end at once.

use std::num::NonZeroU32;

use owl_imap::{Delta, Fetched, Flag, GestureSession, Item, Kind, Label, ReadSession};
use owl_store::{
    Base, DraftError, DraftFields, Elsewhere, KeptHere, Lineage, Person, Record, RecordState,
    ServerVersion, Upload,
};
use owl_types::{DraftId, GestureKind, GmMsgId, UidValidity, VersionState, Written};

use super::{Sender, Server, Stop, failure};
use crate::copy::CopyError;
use crate::storage::Storage;

/// A message of Drafts, as read before an upload.
#[derive(Debug, Clone, Default)]
struct Entry {
    uid: u32,
    draft: bool,
    /// A version of a draft of ours, this one's or another's
    /// ([`mark_ours`]): not written elsewhere.
    ours: bool,
    gm_msgid: Option<u64>,
    gm_thrid: Option<u64>,
    message_id: Option<String>,
    /// `RFC822.SIZE`, where the reading asked for it.
    size: Option<u64>,
    in_reply_to: Option<String>,
    references: Vec<String>,
    /// `\Flagged`: a star.
    flagged: bool,
    /// Gmail's labels of the user's own (the system's, `\Draft`,
    /// `\Important`…, left out).
    labels: Vec<String>,
}

/// Drafts as read: its name on the wire, its UIDVALIDITY, its messages.
#[derive(Debug, Clone, Default)]
struct Read {
    mailbox: String,
    validity: Option<u32>,
    entries: Vec<Entry>,
}

/// What an upload read of Drafts, for what it does next with a UID found
/// there: the server, and the folder as read.
#[derive(Clone, Copy)]
struct Folder<'a> {
    server: &'a Server,
    read: &'a Read,
}

/// A version the store knows on the server, looked for in Drafts as read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sought {
    /// There, at this UID.
    At(u32),
    /// Not there: moved or expunged elsewhere.
    Gone,
    /// Its place says nothing of what was read: another mailbox, or
    /// another UIDVALIDITY (the server rebuilt Drafts, SYNC-02), under
    /// which the UID it had may be any message's (#273).
    Unknown,
}

/// Where a draft written elsewhere was found: in the place of ours, gone,
/// or beside it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Met {
    InItsPlace,
    Beside,
}

/// Which of the versions the store knows on the server leave with a record.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Leave {
    /// After an upload: the ones the new version replaced.
    Replaced,
    /// A discard, a send's end, ours yielding: every one.
    All,
}

/// What the base's reading decided (section 4's table).
enum Decision {
    /// The base is there, or there is none yet: the version goes.
    Upload,
    /// Gone, and this `\Draft` of the same conversation took its place.
    Successor(u32),
    /// There, or none yet, and this `\Draft` written elsewhere is in its
    /// conversation too.
    Beside(u32),
    /// Gone, and nothing took its place.
    Gone,
}

impl<S: Storage> Sender<'_, S> {
    /// A draft's record: an upload, or a discard (the user's, a send's
    /// end).
    pub(super) async fn draft(
        &self,
        session: &mut GestureSession,
        server: &Server,
        record: &Record,
    ) -> Result<(), Stop> {
        let id = record.id;
        let Some(drafts) = session.drafts().map(str::to_owned) else {
            // Drafts stay here on this server: nothing to send.
            self.store(move |s| s.draft_record_done(id)).await?;
            return Ok(());
        };
        match record.kind {
            GestureKind::DiscardDraft => self.discard(session, server, record, &drafts).await,
            _ => self.upload(session, server, record, &drafts).await,
        }
    }

    /// Selects Drafts read-write and reads what it holds.
    async fn read_drafts(
        &self,
        session: &mut GestureSession,
        server: &Server,
        drafts: &str,
    ) -> Result<Read, Stop> {
        *self.selected() = None;
        let selected = session
            .select(drafts)
            .await
            .map_err(|e| self.stop(failure(e, None), false))?;
        if selected.read_only {
            return Err(Stop::Refuse(
                "the server keeps its Drafts read-only".to_owned(),
            ));
        }
        *self.selected() = Some(drafts.to_owned());
        let mut read = Read {
            mailbox: drafts.to_owned(),
            validity: selected.examined.uid_validity,
            entries: Vec::new(),
        };
        if selected.examined.exists == 0 {
            return Ok(read);
        }
        let mut items = vec![
            Item::Flags,
            // With its Message-ID, what proves a message a version of ours.
            Item::Size,
            naming(),
        ];
        if server.gmail {
            items.extend([Item::GmMsgId, Item::GmThrId, Item::GmLabels]);
        }
        let fetched = session
            .read()
            .uid_fetch("1:*", &items, None)
            .await
            .map_err(|e| self.stop(failure(e, None), false))?;
        read.entries = fetched.iter().map(entry).collect();
        mark_ours(self.storage, &mut read.entries).await?;
        Ok(read)
    }

    async fn upload(
        &self,
        session: &mut GestureSession,
        server: &Server,
        record: &Record,
        drafts: &str,
    ) -> Result<(), Stop> {
        let id = record.id;
        let Some(up) = self.store_draft(move |s| s.draft_upload(id)).await? else {
            if record.state == RecordState::Checking {
                self.ended(session, server, record, drafts).await?;
            }
            self.store(move |s| s.draft_record_done(id)).await?;
            return Ok(());
        };
        let (draft, number) = (up.draft, up.number);
        let read = self.read_drafts(session, server, drafts).await?;
        let folder = Folder {
            server,
            read: &read,
        };
        let mut step = 0u32;
        let there = self.already_there(session, record, &up, &read).await?;
        let (kept, mut extra) = match there.split_first() {
            Some((&first, rest)) => {
                self.store(move |s| s.version_taken(draft, number)).await?;
                self.confirmed(session, folder, &up, first).await?;
                (first, rest.to_vec())
            }
            None => {
                match decide(&up.lineage, &read, server.gmail) {
                    Decision::Upload if up.in_step => {
                        // Only to read Drafts, and nothing beside ours,
                        // gone since: ours is there, unchanged (#283).
                        self.store(move |s| s.draft_in_step_done(id)).await?;
                        return Ok(());
                    }
                    Decision::Upload => {}
                    Decision::Gone => {
                        // The record ends in that write, as in `elsewhere`.
                        self.store_draft(move |s| s.draft_gone(draft, Some(id)))
                            .await?;
                        return Ok(());
                    }
                    Decision::Successor(uid) => {
                        return self
                            .elsewhere(session, folder, &up, record, uid, Met::InItsPlace)
                            .await;
                    }
                    Decision::Beside(uid) => {
                        return self
                            .elsewhere(session, folder, &up, record, uid, Met::Beside)
                            .await;
                    }
                }
                let Some(uid) = self.append(session, folder, &up).await? else {
                    self.store(move |s| s.draft_record_done(id)).await?;
                    return Ok(());
                };
                self.step_done(id, &mut step, Vec::new()).await?;
                (uid, Vec::new())
            }
        };
        // The versions it replaced, then any other copy of ours, of it or
        // of an older one: to the Trash, once it is there.
        let versions = self.store(move |s| s.server_versions(draft)).await?;
        let mut moving = leaving(&read, &versions, Leave::Replaced, Some(kept));
        extra.retain(|uid| moving.iter().all(|(_, m)| m != uid));
        moving.extend(extra.into_iter().map(|uid| (None, uid)));
        self.carry_marks(session, &read.entries, kept, &moving)
            .await?;
        self.to_trash(session, server, draft, &moving).await?;
        if !moving.is_empty() {
            self.step_done(id, &mut step, Vec::new()).await?;
        }
        self.store(move |s| s.draft_record_done(id)).await?;
        tracing::info!(
            record = id.0,
            draft = draft.0,
            "a draft's version on the server"
        );
        Ok(())
    }

    /// The copies of the upload's version Drafts already holds, before
    /// anything is appended. A record "to verify" asks the server by its
    /// marker (an `APPEND` whose answer was lost, SYNC-14): found once,
    /// done; never, sent again; twice, the extra one to the Trash. Any
    /// other looks among what was read.
    async fn already_there(
        &self,
        session: &mut GestureSession,
        record: &Record,
        up: &Upload,
        read: &Read,
    ) -> Result<Vec<u32>, Stop> {
        if record.state == RecordState::Checking {
            return marked(session, up)
                .await
                .map_err(|e| self.stop(failure(e, None), false));
        }
        let size = up.bytes.len() as u64;
        Ok(read
            .entries
            .iter()
            .filter(|e| is_copy(e, &up.message_id, size))
            .map(|e| e.uid)
            .collect())
    }

    /// The upload's version appended to Drafts and confirmed: its UID
    /// there. `None` when the server has no room for it (over its limit,
    /// `[OVERQUOTA]` and its kind): the draft is kept here, and goes once
    /// there is room.
    async fn append(
        &self,
        session: &mut GestureSession,
        folder: Folder<'_>,
        up: &Upload,
    ) -> Result<Option<u32>, Stop> {
        let (draft, number) = (up.draft, up.number);
        let size = up.bytes.len() as u64;
        if size > session.append_limit() {
            tracing::info!(
                draft = draft.0,
                size,
                "a draft over the server's limit: kept here"
            );
            self.store(move |s| s.draft_kept_here(draft, KeptHere::Quota))
                .await?;
            return Ok(None);
        }
        let appended = match session.append_draft(&up.bytes).await {
            Ok(appended) => appended,
            Err(e) if matches!(e.kind(), Kind::No { .. }) => {
                let _ = session.said();
                tracing::info!(draft = draft.0, "the server refused a draft: kept here");
                self.store(move |s| s.draft_kept_here(draft, KeptHere::Quota))
                    .await?;
                return Ok(None);
            }
            Err(e) => return Err(self.stop(failure(e, None), true)),
        };
        // The server took it: its bytes count in the day's uploads
        // from this answer, whatever it then says of where it is.
        self.store(move |s| s.version_taken(draft, number)).await?;
        let uid = match appended.uid {
            Some((_, uid)) => uid,
            None => {
                let found = marked(session, up)
                    .await
                    .map_err(|e| to_verify(draft, self.stop(failure(e, None), true)))?;
                let Some(&uid) = found.first() else {
                    return Err(Stop::Uncertain(CopyError::Unusable(
                        "a draft appended that Drafts does not show",
                    )));
                };
                uid
            }
        };
        // Not among what was read: its identity is asked of the server.
        let unread = Read {
            mailbox: folder.read.mailbox.clone(),
            validity: folder.read.validity,
            entries: Vec::new(),
        };
        let fresh = Folder {
            read: &unread,
            ..folder
        };
        self.confirmed(session, fresh, up, uid).await?;
        Ok(Some(uid))
    }

    /// The upload's version is in Drafts at `uid` (its `APPEND` answered
    /// OK, or found by its Message-ID and size): the store keeps where, and
    /// it is the draft's base. A server that does not say where (Gmail
    /// without its id for it) leaves the record "to verify"
    /// ([`to_verify`]).
    async fn confirmed(
        &self,
        session: &mut GestureSession,
        folder: Folder<'_>,
        up: &Upload,
        uid: u32,
    ) -> Result<(), Stop> {
        let (draft, number) = (up.draft, up.number);
        let at = self
            .identity(session, folder, uid)
            .await
            .map_err(|stop| to_verify(draft, stop))?;
        self.store_draft(move |s| s.version_appended(draft, number, &at.0, at.1))
            .await?;
        Ok(())
    }

    /// Where `uid` of Drafts is, as the store keeps a version: Gmail's id
    /// and conversation, else the place.
    async fn identity(
        &self,
        session: &mut GestureSession,
        folder: Folder<'_>,
        uid: u32,
    ) -> Result<(Base, Option<u64>), Stop> {
        let Folder { server, read } = folder;
        if !server.gmail {
            let place = place(read, uid).map_err(|unsaid| Stop::Refuse(unsaid.to_owned()))?;
            return Ok((place, None));
        }
        let known = read.entries.iter().find(|e| e.uid == uid);
        let (msgid, thrid) = match known {
            Some(Entry {
                gm_msgid: Some(m),
                gm_thrid,
                ..
            }) => (*m, *gm_thrid),
            _ => {
                // The server tells of it after a NOOP at most.
                let _ = session.read().noop().await;
                let fetched = session
                    .read()
                    .uid_fetch(&uid.to_string(), &[Item::GmMsgId, Item::GmThrId], None)
                    .await
                    .map_err(|e| self.stop(failure(e, None), false))?;
                let f = fetched.into_iter().find(|f| f.uid == uid);
                match f.and_then(|f| Some((f.gm_msgid?, f.gm_thrid))) {
                    Some(found) => found,
                    None => {
                        return Err(Stop::Refuse(
                            "Gmail did not say its id for a draft".to_owned(),
                        ));
                    }
                }
            }
        };
        Ok((Base::Gmail(GmMsgId(msgid)), thrid))
    }

    /// The draft written elsewhere read whole, and what it does to ours.
    /// In the place of ours gone, it is taken, or, ours changed here too,
    /// the conflict is raised. Beside ours, the one with something written
    /// asks too; with nothing, ours yields: its versions go to the Trash,
    /// the other becomes the draft, and is not touched.
    async fn elsewhere(
        &self,
        session: &mut GestureSession,
        folder: Folder<'_>,
        up: &Upload,
        record: &Record,
        uid: u32,
        met: Met,
    ) -> Result<(), Stop> {
        let id = record.id;
        let draft = up.draft;
        let whole = whole(session.read(), uid)
            .await
            .map_err(|e| self.stop(failure(e, None), false))?;
        let Some(bytes) = whole else {
            // Gone between the two reads: read again next time.
            return Err(Stop::Requeue(None));
        };
        let at = self.identity(session, folder, uid).await?;
        let fields = fields_of(&bytes);
        let message_id = folder
            .read
            .entries
            .iter()
            .find(|e| e.uid == uid)
            .and_then(|e| e.message_id.clone())
            .unwrap_or_default();
        // Whether the conflict sheet asks, or the other is taken.
        let asks = match met {
            Met::InItsPlace => up.lineage.changed_since_base,
            Met::Beside => !up.lineage.nothing_written,
        };
        if met == Met::Beside && !asks {
            // Before the store takes the other: a record cut here and sent
            // again finds ours gone and the other in its place, never ours
            // to append over it.
            let versions = self.store(move |s| s.server_versions(draft)).await?;
            let moving = leaving(folder.read, &versions, Leave::All, None);
            self.to_trash(session, folder.server, draft, &moving)
                .await?;
        }
        // The record ends in the write that takes the other, or raises the
        // conflict: cut between the two and sent again, it would find the
        // other a version of ours, in its place, and append its own older
        // one over it (#272).
        self.store_draft(move |s| {
            let version = Elsewhere {
                message_id: &message_id,
                bytes: &bytes,
                server: &at.0,
                thread: at.1,
                fields: &fields,
            };
            match asks {
                false => s.take_successor(draft, Some(id), &version),
                true => s.draft_conflict(draft, Some(id), &version),
            }
        })
        .await?;
        tracing::info!(
            record = id.0,
            draft = draft.0,
            asks,
            beside = met == Met::Beside,
            "a draft changed elsewhere"
        );
        Ok(())
    }

    /// An upload "to verify" whose draft ended meanwhile (sent, discarded):
    /// its `APPEND` may have landed, and the store knows no version there
    /// to tell of it. Its copy, known as any version built here is
    /// ([`leaving`]), goes to the Trash as the draft's other versions do
    /// (#236).
    async fn ended(
        &self,
        session: &mut GestureSession,
        server: &Server,
        record: &Record,
        drafts: &str,
    ) -> Result<(), Stop> {
        let id = record.id;
        let Some((draft, version)) = self.store(move |s| s.ended_upload(id)).await? else {
            return Ok(());
        };
        let read = self.read_drafts(session, server, drafts).await?;
        let moving = leaving(&read, &[version], Leave::All, None);
        self.to_trash(session, server, draft, &moving).await?;
        tracing::info!(
            record = id.0,
            draft = draft.0,
            copies = moving.len(),
            "an ended draft's upload looked for"
        );
        Ok(())
    }

    /// Supprimer, or a send's end: every version still in Drafts to the
    /// Trash.
    async fn discard(
        &self,
        session: &mut GestureSession,
        server: &Server,
        record: &Record,
        drafts: &str,
    ) -> Result<(), Stop> {
        let id = record.id;
        let Some(draft) = record.draft else {
            self.store(move |s| s.draft_record_done(id)).await?;
            return Ok(());
        };
        let versions = self.store(move |s| s.server_versions(draft)).await?;
        if !versions.is_empty() {
            let read = self.read_drafts(session, server, drafts).await?;
            let moving = leaving(&read, &versions, Leave::All, None);
            self.to_trash(session, server, draft, &moving).await?;
        }
        self.store(move |s| s.draft_record_done(id)).await?;
        tracing::info!(
            record = id.0,
            draft = draft.0,
            "a draft's versions to the Trash"
        );
        Ok(())
    }

    /// The star and Gmail's labels the versions going to the Trash
    /// carried, added to the one kept (SYNC-13): a star or a label given on
    /// the phone is not lost with the version it was given to. Only added,
    /// never taken. The labels' path is tried on the Gmail test account
    /// (`gmail::drafts::`): the bench's Gmail layer stores labels from All
    /// Mail only.
    async fn carry_marks(
        &self,
        session: &mut GestureSession,
        entries: &[Entry],
        kept: u32,
        moving: &[(Option<u32>, u32)],
    ) -> Result<(), Stop> {
        let had = entries.iter().find(|e| e.uid == kept);
        let leaving: Vec<&Entry> = moving
            .iter()
            .filter_map(|(_, uid)| entries.iter().find(|e| e.uid == *uid))
            .collect();
        let star = leaving.iter().any(|e| e.flagged) && !had.is_some_and(|e| e.flagged);
        if star {
            session
                .uid_store(&[kept], &Delta::AddFlags(vec![Flag::Flagged]), None)
                .await
                .map_err(|e| self.stop(failure(e, None), true))?;
        }
        let mut labels: Vec<Label> = Vec::new();
        for name in leaving.iter().flat_map(|e| &e.labels) {
            let label = Label::Named(name.clone());
            if !had.is_some_and(|e| e.labels.contains(name)) && !labels.contains(&label) {
                labels.push(label);
            }
        }
        if !labels.is_empty() {
            session
                .uid_store(&[kept], &Delta::AddLabels(labels), None)
                .await
                .map_err(|e| self.stop(failure(e, None), true))?;
        }
        Ok(())
    }

    /// `UID MOVE` of versions from Drafts (selected) to `\Trash`, each
    /// then kept `trashed`.
    async fn to_trash(
        &self,
        session: &mut GestureSession,
        server: &Server,
        draft: DraftId,
        moving: &[(Option<u32>, u32)],
    ) -> Result<(), Stop> {
        if moving.is_empty() {
            return Ok(());
        }
        let Some(trash) = server.trash.clone() else {
            return Ok(());
        };
        let uids: Vec<u32> = moving.iter().map(|(_, uid)| *uid).collect();
        session
            .uid_move(&uids, &trash)
            .await
            .map_err(|e| self.stop(failure(e, None), true))?;
        let numbers: Vec<u32> = moving.iter().filter_map(|(n, _)| *n).collect();
        self.store_draft(move |s| {
            for number in numbers {
                s.version_trashed(draft, number)?;
            }
            Ok(())
        })
        .await?;
        Ok(())
    }

    async fn store_draft<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut owl_store::Store) -> Result<T, owl_store::DraftError> + Send + 'static,
    ) -> Result<T, Stop> {
        match self.storage.run(job).await {
            Ok(Ok(t)) => Ok(t),
            Ok(Err(owl_store::DraftError::Store(e))) => Err(Stop::Store(e.into())),
            Ok(Err(e)) => Err(Stop::Refuse(e.to_string())),
            Err(e) => Err(Stop::Store(e.into())),
        }
    }
}

/// Whether a message of Drafts is a copy of the version built here under
/// `message_id`, `size` bytes long: it carries that Message-ID and has that
/// size, both, as the copy links a version (section 4). The one test of it,
/// for every path that takes a message as a version of ours or moves it on
/// that account (#279): the upload's own version found already there, its
/// extra copies, and the copies that leave ([`leaving`]). The Message-ID
/// alone proves nothing: another client that rewrites a draft of ours may
/// keep it, and that message is the user's, written elsewhere. A size the
/// reading did not ask for is no proof either.
fn is_copy(e: &Entry, message_id: &str, size: u64) -> bool {
    e.message_id.as_deref() == Some(message_id) && e.size == Some(size)
}

/// The copies of an upload's version in Drafts (selected), looked for by
/// its marker (SYNC-14). The server's search goes by the Message-ID alone:
/// each message it finds is read, and counts only if it is a copy
/// ([`is_copy`]).
async fn marked(session: &mut GestureSession, up: &Upload) -> owl_imap::Result<Vec<u32>> {
    let found = session.find_by_marker(&up.message_id).await?;
    if found.is_empty() {
        return Ok(found);
    }
    let set: Vec<String> = found.iter().map(u32::to_string).collect();
    let items = [
        Item::Size,
        Item::HeaderFields(vec!["Message-ID".to_owned()]),
    ];
    let fetched = session
        .read()
        .uid_fetch(&set.join(","), &items, None)
        .await?;
    let size = up.bytes.len() as u64;
    Ok(fetched
        .iter()
        .map(entry)
        .filter(|e| found.contains(&e.uid) && is_copy(e, &up.message_id, size))
        .map(|e| e.uid)
        .collect())
}

/// How an upload stops once the server holds its version (its `APPEND`
/// answered OK, or found by its Message-ID and size), for what the server
/// then left unsaid: never refused, but "to verify", for the next
/// connection to find the version by its Message-ID. Refused, its draft
/// would be due again and appended once more at each pass, a copy each time
/// (#237).
fn to_verify(draft: DraftId, stop: Stop) -> Stop {
    match stop {
        Stop::Refuse(why) => {
            tracing::warn!(
                draft = draft.0,
                why,
                "the server holds a draft's version and did not say where: to verify"
            );
            Stop::Uncertain(CopyError::Unusable(
                "a draft appended whose place the server did not say",
            ))
        }
        stop => stop,
    }
}

/// Marks the messages read of Drafts that are versions of a draft of
/// ours: the store knows each by its Message-ID. That mark only keeps a
/// message out of the drafts written elsewhere that [`decide`] reads; it
/// proves no copy, and nothing is taken or moved on its account
/// ([`is_copy`] says those).
async fn mark_ours<S: Storage>(storage: &S, entries: &mut [Entry]) -> Result<(), CopyError> {
    let ids: Vec<String> = entries
        .iter()
        .filter_map(|e| e.message_id.clone())
        .collect();
    let ours = storage.run(move |s| s.versions_among(&ids)).await??;
    for e in entries {
        e.ours = e.message_id.as_ref().is_some_and(|id| ours.contains(id));
    }
    Ok(())
}

/// Section 4's table: the base there (or none yet), alone or beside a
/// draft written elsewhere; or gone, with a successor or without. A base
/// whose place says nothing of this Drafts ([`Sought::Unknown`]) is as
/// none yet: never said gone on that account.
fn decide(up: &Lineage, read: &Read, gmail: bool) -> Decision {
    let entries = &read.entries;
    let same_conversation = |e: &Entry| {
        if gmail {
            return up.thread.is_some() && e.gm_thrid == up.thread;
        }
        match &up.in_reply_to {
            Some(parent) => e.in_reply_to.as_ref() == Some(parent),
            // A new message's versions name the previous one: the root of
            // its References, or any of ours.
            None => {
                let named = |id: &String| up.known.iter().any(|k| k == id);
                e.references.iter().any(named) || e.in_reply_to.as_ref().is_some_and(named)
            }
        }
    };
    let there = up
        .base
        .as_ref()
        .is_none_or(|base| find(read, base) != Sought::Gone);
    let other = entries
        .iter()
        .filter(|e| e.draft && !e.ours && same_conversation(e))
        .map(|e| e.uid)
        .max();
    match (there, other) {
        (true, None) => Decision::Upload,
        (true, Some(uid)) => Decision::Beside(uid),
        (false, Some(uid)) => Decision::Successor(uid),
        (false, None) => Decision::Gone,
    }
}

/// The messages of Drafts that are versions of a draft (`versions`, the
/// store's), to move to the Trash, each with the number of the version the
/// store then keeps trashed. A version is found where the store knows it
/// (`which` of these leave), and, built here, by its Message-ID and size,
/// as the copy links it (section 4): wherever it is, the store told or not
/// (#236). A message under one of our Message-IDs with another size is not
/// provably ours, and one written elsewhere is known by its place only:
/// neither is touched. Nor is the message at a version's UID under another
/// UIDVALIDITY than the version's ([`find`], #273). `kept`, the version
/// just confirmed, stays.
fn leaving(
    read: &Read,
    versions: &[ServerVersion],
    which: Leave,
    kept: Option<u32>,
) -> Vec<(Option<u32>, u32)> {
    let entries = &read.entries;
    let known = versions
        .iter()
        .filter(|v| match which {
            Leave::Replaced => v.state == VersionState::Replaced,
            Leave::All => matches!(v.state, VersionState::OnServer | VersionState::Replaced),
        })
        .filter_map(|v| match find(read, v.server.as_ref()?) {
            Sought::At(uid) => Some((Some(v.number), uid)),
            Sought::Gone | Sought::Unknown => None,
        });
    let copy_of = |e: &Entry, v: &ServerVersion| {
        v.written == Written::Here && is_copy(e, &v.message_id, v.size)
    };
    let copies = entries
        .iter()
        .filter(|e| versions.iter().any(|v| copy_of(e, v)))
        .map(|e| {
            // The version the server never confirmed is the one now
            // trashed; a second copy of one the store follows changes
            // nothing there.
            let unconfirmed = versions
                .iter()
                .find(|v| copy_of(e, v) && v.state == VersionState::Local);
            (unconfirmed.map(|v| v.number), e.uid)
        });
    let mut moving: Vec<(Option<u32>, u32)> = Vec::new();
    for (number, uid) in known.chain(copies) {
        if Some(uid) != kept && moving.iter().all(|(_, m)| *m != uid) {
            moving.push((number, uid));
        }
    }
    moving
}

/// A version in Drafts as read, by Gmail's id, which no renumbering
/// changes, or by its place: the mailbox, its UIDVALIDITY and the UID, all
/// three (SYNC-02). A UID is a message's under its UIDVALIDITY only: read
/// under another one, or in another mailbox, the place names no message.
fn find(read: &Read, server: &Base) -> Sought {
    let at = |found: Option<&Entry>| found.map_or(Sought::Gone, |e| Sought::At(e.uid));
    match server {
        Base::Gmail(gm) => at(read.entries.iter().find(|e| e.gm_msgid == Some(gm.0))),
        Base::Place(place) => {
            if place.mailbox != read.mailbox || Some(place.validity.0.get()) != read.validity {
                return Sought::Unknown;
            }
            at(read.entries.iter().find(|e| e.uid == place.uid.get()))
        }
    }
}

/// Where `uid` of Drafts as read is on a plain server: the mailbox, its
/// UIDVALIDITY and the UID, all three (SYNC-02). Else what the server left
/// unsaid: a place without one of them names no message.
fn place(read: &Read, uid: u32) -> Result<Base, &'static str> {
    let validity = read
        .validity
        .and_then(NonZeroU32::new)
        .ok_or("the server did not say its Drafts' UIDVALIDITY")?;
    let uid = NonZeroU32::new(uid).ok_or("the server named no UID for a draft")?;
    Ok(Base::Place(owl_types::Uid {
        mailbox: read.mailbox.clone(),
        validity: UidValidity(validity),
        uid,
    }))
}

/// The header fields every reading of Drafts asks: what names a version,
/// and its conversation.
fn naming() -> Item {
    Item::HeaderFields(vec![
        "Message-ID".to_owned(),
        "In-Reply-To".to_owned(),
        "References".to_owned(),
    ])
}

/// The message at `uid` of the mailbox selected, whole; `None` when it is
/// no longer there.
async fn whole(session: &mut ReadSession, uid: u32) -> owl_imap::Result<Option<Vec<u8>>> {
    let fetched = session
        .uid_fetch(&uid.to_string(), &[Item::Message], None)
        .await?;
    Ok(fetched
        .into_iter()
        .find(|f| f.uid == uid)
        .and_then(|f| f.message))
}

fn entry(f: &Fetched) -> Entry {
    let header = f.header.as_deref().unwrap_or_default();
    let ids = |name: &str| msg_ids(&field(header, name));
    let flag = |name: &str| {
        f.flags
            .as_ref()
            .is_some_and(|flags| flags.iter().any(|x| x.eq_ignore_ascii_case(name)))
    };
    Entry {
        uid: f.uid,
        draft: flag("\\Draft"),
        ours: false,
        flagged: flag("\\Flagged"),
        labels: f
            .gm_labels
            .iter()
            .flatten()
            .filter(|l| !l.starts_with('\\'))
            .cloned()
            .collect(),
        gm_msgid: f.gm_msgid,
        gm_thrid: f.gm_thrid,
        message_id: ids("Message-ID").into_iter().next(),
        size: f.size.map(u64::from),
        in_reply_to: ids("In-Reply-To").into_iter().next(),
        references: ids("References"),
    }
}

/// A header field's value, unfolded; empty when absent.
fn field(header: &[u8], name: &str) -> String {
    let text = String::from_utf8_lossy(header);
    let mut out = String::new();
    let mut inside = false;
    for line in text.split("\r\n").flat_map(|l| l.split('\n')) {
        if line.starts_with([' ', '\t']) {
            if inside {
                out.push(' ');
                out.push_str(line.trim());
            }
            continue;
        }
        inside = false;
        if let Some((key, value)) = line.split_once(':')
            && key.trim().eq_ignore_ascii_case(name)
            && out.is_empty()
        {
            inside = true;
            out.push_str(value.trim());
        }
    }
    out
}

/// The msg-ids of a field, without their angle brackets.
fn msg_ids(value: &str) -> Vec<String> {
    value
        .split('<')
        .skip(1)
        .filter_map(|part| part.split_once('>').map(|(id, _)| id.trim().to_owned()))
        .filter(|id| !id.is_empty())
        .collect()
}

/// A version written elsewhere, read as the composer holds a draft: its
/// signature block, found by Gmail's class in its HTML (ours too), is the
/// block under the text again, never text (richer-writing.md section
/// 2.6), so that reopening it never adds a second.
fn fields_of(raw: &[u8]) -> DraftFields {
    let owl_mime::Parsed::Read(message) = owl_mime::parse(raw, 0) else {
        return DraftFields::default();
    };
    let text = message.visible_text.trim_end();
    let signed = has_signature_block(raw);
    let text = match (signed, text.rfind("\n-- \n")) {
        (true, Some(at)) => text[..at].trim_end(),
        (true, None) if text.starts_with("-- \n") => "",
        _ => text,
    };
    // A draft with formats went as HTML (richer-writing.md 4.6): its text
    // and formats read back from it, Gmail's app's by the paste's mapping;
    // one without stays plain text.
    let read = owl_mime::display(raw)
        .and_then(|d| d.html)
        .map(|html| owl_compose::rich::read(&html))
        .filter(|r| !r.formats.is_plain());
    let (text, formats) = match read {
        Some(r) => (r.text, Some(r.formats.to_json_dropped(r.dropped))),
        None => (text.to_owned(), None),
    };
    let people = |role: owl_mime::Role| {
        message
            .addresses
            .iter()
            .filter(|a| a.role == role)
            .map(|a| Person {
                name: a.name.clone(),
                address: a.address.clone(),
            })
            .collect()
    };
    DraftFields {
        to: people(owl_mime::Role::To),
        cc: people(owl_mime::Role::Cc),
        bcc: people(owl_mime::Role::Bcc),
        subject: message.subject.clone(),
        text,
        signed,
        formats,
    }
}

/// Whether a message's HTML holds a signature block outside any quote,
/// marked as Gmail marks it (ours too).
fn has_signature_block(raw: &[u8]) -> bool {
    owl_mime::display(raw)
        .and_then(|d| d.html)
        .is_some_and(|html| owl_sanitize::gmail_block(&html).is_some())
}

/// What reading a draft's base found, on the account's own session
/// (writing.md section 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Watched {
    /// Still in Drafts, or the draft has no base there: nothing changed.
    There,
    /// Gone. Before a send, the send stops; while the draft is open or
    /// idle, its successor was taken, or the draft said gone elsewhere.
    Changed,
    /// Not read: Drafts not known yet, or the server said no.
    Failed,
}

/// Reads the base of `draft` in Drafts over `session`, without changing
/// anything there: before a send (`sending`: only whether it is still
/// there), or while the draft is open or idle, when the phone's version,
/// written while nothing changed here, is taken at once, or the draft is
/// said gone elsewhere (section 4's table, rows 2 and 4). A draft changed
/// here is left to its next upload, which reads the base again.
pub async fn check_draft_base<S: Storage>(
    storage: &S,
    session: &mut ReadSession,
    draft: DraftId,
    sending: bool,
) -> Result<Watched, CopyError> {
    let lineage = storage.run(move |s| s.draft_lineage(draft)).await??;
    let Some(base) = lineage.base.clone() else {
        return Ok(Watched::There);
    };
    let Some(drafts) = storage.run(|s| s.mailbox_of_use("\\Drafts")).await?? else {
        return Ok(Watched::Failed);
    };
    let gmail = session.is_gmail();
    let examined = session.examine(&drafts).await?;
    let mut read = Read {
        mailbox: drafts,
        validity: examined.uid_validity,
        entries: Vec::new(),
    };
    if examined.exists > 0 {
        let mut items = vec![Item::Flags, naming()];
        if gmail {
            items.extend([Item::GmMsgId, Item::GmThrId]);
        }
        read.entries = session
            .uid_fetch("1:*", &items, None)
            .await?
            .iter()
            .map(entry)
            .collect();
        mark_ours(storage, &mut read.entries).await?;
    }
    let decision = decide(&lineage, &read, gmail);
    let entries = &read.entries;
    // A draft written elsewhere beside the base is the upload record's to
    // read (the store makes one due, `drafts_due`): ours yielding moves
    // its versions, which this session, read-only, never does.
    if matches!(decision, Decision::Upload | Decision::Beside(_)) {
        return Ok(Watched::There);
    }
    if sending {
        return Ok(Watched::Changed);
    }
    let found = match decision {
        Decision::Successor(uid) => {
            let Some(bytes) = whole(session, uid).await? else {
                // Gone between the two reads: read again next time.
                return Ok(Watched::Failed);
            };
            let Some(e) = entries.iter().find(|e| e.uid == uid) else {
                return Ok(Watched::Failed);
            };
            let server = match (gmail, e.gm_msgid) {
                (true, Some(m)) => Base::Gmail(GmMsgId(m)),
                (true, None) => return Ok(Watched::Failed),
                (false, _) => match place(&read, uid) {
                    Ok(place) => place,
                    Err(_) => return Ok(Watched::Failed),
                },
            };
            Some((
                e.message_id.clone().unwrap_or_default(),
                bytes,
                server,
                e.gm_thrid,
            ))
        }
        _ => None,
    };
    let wrote = storage
        .run(move |s| match &found {
            Some((message_id, bytes, server, thread)) => {
                let fields = fields_of(bytes);
                let version = Elsewhere {
                    message_id,
                    bytes,
                    server,
                    thread: *thread,
                    fields: &fields,
                };
                s.found_elsewhere(draft, &base, Some(&version))
            }
            None => s.found_elsewhere(draft, &base, None),
        })
        .await?;
    match wrote {
        Ok(true) => {
            tracing::info!(
                draft = draft.0,
                "a draft changed elsewhere, read while idle"
            );
            Ok(Watched::Changed)
        }
        Ok(false) => Ok(Watched::There),
        Err(DraftError::Store(e)) => Err(e.into()),
        Err(e) => {
            tracing::warn!(draft = draft.0, error = %e, "a draft's base read while idle");
            Ok(Watched::There)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_header_s_ids_are_read_folded_or_not() {
        let header = b"Message-ID: <v2@example.com>\r\nReferences: <root@example.com>\r\n <v1@example.com>\r\nIn-Reply-To: <v1@example.com>\r\n\r\n";
        assert_eq!(msg_ids(&field(header, "message-id")), ["v2@example.com"]);
        assert_eq!(
            msg_ids(&field(header, "References")),
            ["root@example.com", "v1@example.com"]
        );
        assert_eq!(msg_ids(&field(header, "In-Reply-To")), ["v1@example.com"]);
        assert!(msg_ids(&field(header, "Subject")).is_empty());
    }

    fn draft(uid: u32, msgid: u64, thrid: u64, message_id: &str) -> Entry {
        Entry {
            uid,
            draft: true,
            ours: message_id.starts_with('v'),
            gm_msgid: Some(msgid),
            gm_thrid: Some(thrid),
            message_id: Some(message_id.to_owned()),
            ..Entry::default()
        }
    }

    /// Drafts as read on a plain server, under the UIDVALIDITY 5.
    fn read(entries: &[Entry]) -> Read {
        Read {
            mailbox: "Drafts".to_owned(),
            validity: Some(5),
            entries: entries.to_vec(),
        }
    }

    fn place(mailbox: &str, validity: u32, uid: u32) -> Base {
        Base::Place(owl_types::Uid {
            mailbox: mailbox.to_owned(),
            validity: UidValidity(NonZeroU32::new(validity).unwrap()),
            uid: NonZeroU32::new(uid).unwrap(),
        })
    }

    /// #273, SYNC-02: a place is a mailbox, its UIDVALIDITY and a UID.
    /// Under another UIDVALIDITY, in another mailbox, or where the server
    /// said none, the message at that UID is not the version: it is not
    /// moved, and the base is not said gone, with it there or without.
    #[test]
    fn a_place_under_another_uidvalidity_names_no_message() {
        let other = sized(draft(1, 0, 0, "other@example.com"), 100);
        let drafts = read(std::slice::from_ref(&other));
        assert_eq!(find(&drafts, &place("Drafts", 5, 1)), Sought::At(1));
        assert_eq!(find(&drafts, &place("Drafts", 5, 2)), Sought::Gone);
        assert_eq!(find(&drafts, &place("Drafts", 4, 1)), Sought::Unknown);
        assert_eq!(find(&drafts, &place("Brouillons", 5, 1)), Sought::Unknown);
        let unsaid = Read {
            validity: None,
            ..drafts.clone()
        };
        assert_eq!(find(&unsaid, &place("Drafts", 5, 1)), Sought::Unknown);

        let version = |server: Base| ServerVersion {
            server: Some(server),
            ..built(1, "v1@example.com", VersionState::Replaced, None)
        };
        let at = |server: Base| leaving(&drafts, &[version(server)], Leave::All, None);
        assert_eq!(at(place("Drafts", 5, 1)), [(Some(1), 1)]);
        assert_eq!(at(place("Drafts", 4, 1)), []);
        assert_eq!(at(place("Brouillons", 5, 1)), []);

        let lineage = |base: Base| Lineage {
            base: Some(base),
            thread: None,
            changed_since_base: false,
            in_reply_to: None,
            known: vec!["v1@example.com".to_owned()],
            nothing_written: false,
        };
        let empty = read(&[]);
        for drafts in [&drafts, &empty] {
            assert!(matches!(
                decide(&lineage(place("Drafts", 4, 1)), drafts, false),
                Decision::Upload
            ));
        }
        assert!(matches!(
            decide(&lineage(place("Drafts", 5, 1)), &empty, false),
            Decision::Gone
        ));
    }

    /// Section 4's table, on Gmail: a draft written elsewhere in the
    /// conversation is the successor when the base is gone, and beside it
    /// when the base is there or there is none yet (#235); another
    /// conversation's, and a version of ours, this draft's or another's,
    /// are neither.
    #[test]
    fn a_draft_written_elsewhere_is_a_successor_or_beside() {
        let ours = draft(1, 11, 7, "v1@example.com");
        let another_of_ours = draft(4, 14, 7, "v1.another@example.com");
        let phone = draft(2, 12, 7, "phone@example.com");
        let other = draft(3, 13, 8, "other@example.com");
        let lineage = |base: Option<u64>| Lineage {
            base: base.map(|b| Base::Gmail(GmMsgId(b))),
            thread: Some(7),
            changed_since_base: false,
            in_reply_to: None,
            known: vec!["v1@example.com".to_owned()],
            nothing_written: false,
        };
        let decided =
            |base: Option<u64>, entries: &[Entry]| decide(&lineage(base), &read(entries), true);
        let all = [ours.clone(), phone.clone(), other.clone()];
        assert!(matches!(decided(Some(11), &all), Decision::Beside(2)));
        assert!(matches!(decided(None, &all), Decision::Beside(2)));
        assert!(matches!(
            decided(
                Some(11),
                &[ours.clone(), other.clone(), another_of_ours.clone()]
            ),
            Decision::Upload
        ));
        assert!(matches!(
            decided(None, std::slice::from_ref(&other)),
            Decision::Upload
        ));
        assert!(matches!(
            decided(Some(10), &[phone, other.clone()]),
            Decision::Successor(2)
        ));
        assert!(matches!(
            decided(Some(10), &[ours, other, another_of_ours]),
            Decision::Gone
        ));
    }

    fn built(number: u32, message_id: &str, state: VersionState, gm: Option<u64>) -> ServerVersion {
        ServerVersion {
            number,
            message_id: message_id.to_owned(),
            size: 100,
            written: Written::Here,
            server: gm.map(|gm| Base::Gmail(GmMsgId(gm))),
            state,
        }
    }

    fn sized(entry: Entry, size: u64) -> Entry {
        Entry {
            size: Some(size),
            ..entry
        }
    }

    /// #279: a copy is a message under the version's Message-ID that has
    /// its size, both read.
    #[test]
    fn a_copy_has_the_version_s_message_id_and_its_size() {
        let e = sized(draft(1, 11, 7, "v1@example.com"), 100);
        assert!(is_copy(&e, "v1@example.com", 100));
        assert!(!is_copy(&e, "v1@example.com", 140), "rewritten elsewhere");
        assert!(!is_copy(&e, "v2@example.com", 100));
        let unread = Entry { size: None, ..e };
        assert!(!is_copy(&unread, "v1@example.com", 100));
    }

    /// #236: every copy of a version built here leaves, known to the store
    /// or not, but the one kept; a message under one of our Message-IDs
    /// with another size, a version of another draft and a draft written
    /// elsewhere are never touched.
    #[test]
    fn every_copy_of_our_versions_leaves_but_the_one_kept() {
        let versions = [
            built(1, "v1@example.com", VersionState::Replaced, Some(11)),
            // Its APPEND's answer lost, its record ended since.
            built(2, "v2@example.com", VersionState::Local, None),
            built(3, "v3@example.com", VersionState::OnServer, Some(13)),
            // Taken from the phone, then replaced: known by its place only.
            ServerVersion {
                written: Written::Elsewhere,
                ..built(4, "phone@example.com", VersionState::Replaced, Some(14))
            },
        ];
        let entries = [
            sized(draft(1, 11, 7, "v1@example.com"), 100),
            sized(draft(2, 12, 7, "v2@example.com"), 100),
            sized(draft(3, 13, 7, "v3@example.com"), 100),
            sized(draft(4, 14, 7, "phone@example.com"), 100),
            // A second copy of the version kept.
            sized(draft(5, 15, 7, "v3@example.com"), 100),
            // Rewritten elsewhere under our Message-ID: not provably ours.
            sized(draft(6, 16, 7, "v2@example.com"), 140),
            sized(draft(7, 17, 7, "v1.another@example.com"), 100),
            // Written elsewhere, of the same Message-ID as the one taken.
            sized(draft(8, 18, 7, "phone@example.com"), 100),
        ];
        assert_eq!(
            leaving(&read(&entries), &versions, Leave::Replaced, Some(3)),
            [(Some(1), 1), (Some(4), 4), (Some(2), 2), (None, 5)]
        );
        assert_eq!(
            leaving(&read(&entries), &versions, Leave::All, None),
            [
                (Some(1), 1),
                (Some(3), 3),
                (Some(4), 4),
                (Some(2), 2),
                (None, 5)
            ]
        );
        // Where no size was read: what the store knows on the server alone.
        let unsized_: Vec<Entry> = entries
            .iter()
            .map(|e| Entry {
                size: None,
                ..e.clone()
            })
            .collect();
        assert_eq!(
            leaving(&read(&unsized_), &versions, Leave::All, None),
            [(Some(1), 1), (Some(3), 3), (Some(4), 4)]
        );
    }
}
