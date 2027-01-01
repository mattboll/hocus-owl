//! A reader's side: the window, the MCP server and `hocus-owl` open a
//! store read-only (foundations.md, section 5) and ask the background
//! process for every change.

use std::path::{Path, PathBuf};
use std::time::Duration;

use owl_types::{AccountId, LocalId};
use rusqlite::{Connection, OpenFlags, OptionalExtension};

use crate::DATABASE;
use crate::error::{OpenError, ReadError, StoreError};
use crate::inbox::{self, InboxNew, InboxUnread};
use crate::journal::{self, Change, View};
use crate::read::{self, MessageState};
use crate::schema::{self, LATEST};
use crate::store::check_account;

/// Short transactions; a reader waits this long for the writer's
/// checkpoint at most.
const BUSY: Duration = Duration::from_secs(2);

/// One account's store, opened read-only.
#[derive(Debug)]
pub struct Reader {
    dir: PathBuf,
    pub(crate) db: Connection,
}

impl Reader {
    /// Opened read-only (`SQLITE_OPEN_READ_ONLY`, `query_only`). Refuses a
    /// store that is missing, another account's, or at another schema
    /// version than this program's: only the writer migrates.
    pub fn open(dir: &Path, account: &AccountId) -> Result<Reader, OpenError> {
        let path = dir.join(DATABASE);
        if !path.is_file() {
            return Err(OpenError::Missing {
                folder: dir.to_owned(),
            });
        }
        let db = Connection::open_with_flags(
            &path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(StoreError::sqlite("opening the database read-only"))?;
        db.busy_timeout(BUSY)
            .map_err(StoreError::sqlite("setting the busy timeout"))?;
        // Belt and braces: a statement that would write fails too.
        db.pragma_update(None, "query_only", true)
            .map_err(StoreError::sqlite("making the reader query-only"))?;
        let version = schema::version(&db)?;
        if version > LATEST {
            return Err(OpenError::Newer {
                found: version,
                known: LATEST,
            });
        }
        if version < LATEST {
            return Err(OpenError::Older {
                found: version,
                known: LATEST,
            });
        }
        check_account(&db, dir, account)?;
        Ok(Reader {
            dir: dir.to_owned(),
            db,
        })
    }

    /// A parsed query's conversations, for `audience`, a page of at most
    /// `limit` (clamped to 1–[`crate::MAX_PAGE`]) from `cursor` on.
    pub fn query(
        &self,
        query: &owl_query::Query,
        audience: &crate::Audience,
        limit: u32,
        cursor: Option<crate::Cursor>,
    ) -> Result<crate::Results, StoreError> {
        crate::query::run(&self.db, query, audience, limit, cursor)
    }

    /// A conversation's messages, oldest first, and whether it is set
    /// apart for `audience`; `None` when there is none such.
    pub fn conversation_for(
        &self,
        id: crate::ConversationId,
        audience: &crate::Audience,
    ) -> Result<Option<crate::ConversationRead>, StoreError> {
        crate::reading::conversation(&self.db, id, audience)
    }

    /// What each of a search's results says of its conversation, from its
    /// messages up to the search's snapshot.
    pub fn summaries(
        &self,
        conversations: &[crate::ConversationId],
        snapshot: i64,
    ) -> Result<Vec<crate::Summary>, StoreError> {
        crate::reading::summaries(&self.db, conversations, snapshot)
    }

    /// A page of attachments, of a query's messages or a conversation's,
    /// for `audience`: at most `limit` (clamped to 1–200).
    pub fn attachments(
        &self,
        scope: crate::AttachmentScope<'_>,
        audience: &crate::Audience,
        limit: u32,
        cursor: Option<crate::AttachmentCursor>,
    ) -> Result<crate::AttachmentPage, StoreError> {
        crate::reading::attachments(&self.db, scope, audience, limit, cursor)
    }

    /// One attachment, and whether it is set apart for `audience`.
    pub fn attachment(
        &self,
        id: crate::AttachmentId,
        audience: &crate::Audience,
    ) -> Result<Option<(crate::AttachmentRead, bool)>, StoreError> {
        crate::reading::attachment(&self.db, id, audience)
    }

    /// The messages a change feed names that are still here, briefly.
    pub fn briefs(
        &self,
        ids: &[LocalId],
        audience: &crate::Audience,
    ) -> Result<Vec<crate::Brief>, StoreError> {
        crate::reading::briefs(&self.db, ids, audience)
    }

    /// What is set apart for agents under the account's toggles (`mask`,
    /// as `messages.apart`'s bits) and `senders`, for the user's review: the
    /// counts by reason, and a page of at most `limit` conversations,
    /// newest first.
    pub fn set_apart_list(
        &self,
        mask: u8,
        senders: &[String],
        limit: u32,
        cursor: Option<crate::ApartCursor>,
    ) -> Result<crate::ApartList, StoreError> {
        crate::apart_list::list(&self.db, mask, senders, limit, cursor)
    }

    /// A list's entries, newest first, the inbox's automated mail folded
    /// by source (window-reading.md, section 5). `apart`: what agents do
    /// not read of the account, when they read all but that; the rows'
    /// chip and the "set apart" list read it.
    pub fn list(
        &self,
        list: crate::List,
        apart: Option<&crate::AgentsApart>,
    ) -> Result<crate::Listing, StoreError> {
        crate::lists::listing(&self.db, list, apart)
    }

    /// A search's list for the window, its entries newest first (rows
    /// come by [`Reader::rows`]); `apart` as for [`Reader::list`].
    pub fn searched(
        &self,
        query: &owl_query::Query,
        apart: Option<&crate::AgentsApart>,
    ) -> Result<crate::Searched, StoreError> {
        crate::lists::searched(&self.db, query, apart)
    }

    /// Where `query`'s words were found in `messages` when only an
    /// attachment's text holds them.
    pub fn found_in(
        &self,
        query: &owl_query::Query,
        messages: &[LocalId],
    ) -> Result<Vec<crate::FoundIn>, StoreError> {
        crate::lists::found_in(&self.db, query, messages)
    }

    /// The sidebar's counts of the account's places; `apart` as for
    /// [`Reader::list`].
    pub fn places(&self, apart: Option<&crate::AgentsApart>) -> Result<crate::Places, StoreError> {
        crate::lists::places(&self.db, apart)
    }

    /// The rows of `asked` (a conversation and the message it shows), in
    /// that order: a page of a list.
    pub fn rows(
        &self,
        asked: &[(crate::ConversationId, LocalId)],
        apart: Option<&crate::AgentsApart>,
    ) -> Result<Vec<crate::RowRead>, StoreError> {
        crate::lists::rows(&self.db, asked, apart)
    }

    /// The raw bytes, checked against their hash. A damaged message is
    /// only reported: marking it is the writer's.
    pub fn read_raw(&self, id: LocalId) -> Result<Vec<u8>, ReadError> {
        read::raw(&self.db, &self.dir, id)
    }

    pub fn count(&self) -> Result<u64, StoreError> {
        read::count(&self.db)
    }

    /// The inbox's unread conversations, and the important ones among
    /// them.
    pub fn inbox_unread(&self) -> Result<InboxUnread, StoreError> {
        inbox::inbox_unread(&self.db)
    }

    /// The inbox's conversations with mail new since `since` (milliseconds
    /// since the epoch, UTC), and the important ones among them: the
    /// tray's dot (daily-use.md, section 7).
    pub fn inbox_new(&self, since: Option<i64>) -> Result<InboxNew, StoreError> {
        inbox::inbox_new(&self.db, since)
    }

    /// When the user last looked, as the background process kept it in
    /// this store (milliseconds since the epoch, UTC).
    pub fn looked_at(&self) -> Result<Option<i64>, StoreError> {
        inbox::looked_at(&self.db)
    }

    /// Why a conversation is important, the first reason that holds
    /// (triage.md, section 9); `None` when it is not.
    pub fn important(
        &self,
        conversation: owl_types::ConversationId,
    ) -> Result<Option<crate::Important>, StoreError> {
        crate::important::why(&self.db, conversation)
    }

    pub fn message_state(&self, id: LocalId) -> Result<Option<MessageState>, StoreError> {
        read::state(&self.db, id)
    }

    /// The message as the user sees it: the server's state with the
    /// gestures not sent yet applied.
    pub fn view(&self, id: LocalId) -> Result<Option<View>, StoreError> {
        journal::view_of(&self.db, id)
    }

    pub fn changes_since(&self, after: i64, limit: u32) -> Result<Vec<Change>, StoreError> {
        journal::changes_since(&self.db, after, limit)
    }

    pub fn draft(&self, draft: owl_types::DraftId) -> Result<Option<crate::Draft>, StoreError> {
        crate::drafts::draft(&self.db, draft)
    }

    /// Where a draft stands with the server: the composer's foot, the
    /// conflict sheet.
    pub fn draft_server(
        &self,
        draft: owl_types::DraftId,
    ) -> Result<Option<crate::DraftServer>, StoreError> {
        crate::drafts::draft_server(&self.db, draft)
    }

    /// Everyone the account wrote to or answered, best first: what a
    /// recipients' field suggests (writing.md, section 2). `me` is the
    /// account's addresses, `now` seconds since the epoch.
    pub fn correspondents(
        &self,
        me: &[String],
        now: i64,
    ) -> Result<Vec<crate::Correspondent>, StoreError> {
        crate::people::correspondents(&self.db, me, now)
    }

    /// The newest `limit` mails sent from `address` by Gmail's page or
    /// app, whole and not damaged, newest first, each with its date:
    /// where "Reprendre ta signature de Gmail" looks (richer-writing.md,
    /// section 2.2).
    pub fn sent_by_gmail(
        &self,
        address: &str,
        limit: u32,
    ) -> Result<Vec<(LocalId, i64)>, StoreError> {
        crate::people::sent_by_gmail(&self.db, address, limit)
    }

    /// The addresses Gmail sent the account's mail from, other than
    /// `own`, at any domain: a reply to all leaves them all out (CONT-03).
    pub fn sent_from(&self, own: &str) -> Result<Vec<crate::SentFrom>, StoreError> {
        crate::people::sent_from(&self.db, own)
    }

    /// Those of [`Reader::sent_from`] Gmail still sends from: at Google's
    /// consumer domains on a gmail.com account, at the Workspace's domains
    /// on another (richer-writing.md section 3.1, choice 5). What the
    /// settings list for him to tick.
    pub fn found_aliases(&self, own: &str) -> Result<Vec<crate::SentFrom>, StoreError> {
        Ok(self
            .sent_from(own)?
            .into_iter()
            .filter(|f| owl_types::address::google_send_as(own, &f.address, true))
            .collect())
    }

    /// Brouillons: our drafts not ended, and those written elsewhere,
    /// newest first.
    pub fn drafts(&self) -> Result<Vec<crate::DraftRow>, StoreError> {
        crate::drafts::drafts(&self.db, None)
    }

    /// A conversation's drafts, ours not ended and those written
    /// elsewhere: what `read_conversation` tells an agent of them.
    pub fn conversation_drafts(
        &self,
        conversation: owl_types::ConversationId,
    ) -> Result<Vec<crate::DraftRow>, StoreError> {
        crate::drafts::drafts(&self.db, Some(conversation))
    }

    /// The outbox's entries still going: its bar, Boîte d'envoi, and "Ta
    /// réponse · <état>" in their conversations.
    pub fn outbox(&self) -> Result<Vec<crate::OutboxEntry>, StoreError> {
        crate::drafts::outbox(&self.db, None)
    }

    pub fn server_limits(&self) -> Result<crate::ServerLimits, StoreError> {
        crate::drafts::server_limits(&self.db)
    }

    /// A conversation's local marks: kept at the top, back from Plus tard
    /// (late or not), or back in the inbox from elsewhere (triage.md,
    /// section 8).
    pub fn marks(
        &self,
        conversation: owl_types::ConversationId,
    ) -> Result<Option<journal::Marks>, StoreError> {
        journal::marks_of(&self.db, conversation)
    }

    pub fn last_seq(&self) -> Result<i64, StoreError> {
        journal::last_seq(&self.db)
    }

    /// The survey's facts, as the writer kept them (JSON), for "Avant de
    /// copier" while the copy waits for the user's go.
    pub fn survey(&self) -> Result<Option<String>, StoreError> {
        self.db
            .query_row("SELECT survey FROM sync_state WHERE id = 1", [], |r| {
                r.get(0)
            })
            .optional()
            .map(Option::flatten)
            .map_err(StoreError::sqlite("reading the survey's facts"))
    }

    /// Gmail's conversation id of a message (`X-GM-THRID`): its page in
    /// Gmail's web. `None` off Gmail, or for no such message.
    pub fn gm_thrid(&self, id: LocalId) -> Result<Option<u64>, StoreError> {
        let thrid: Option<Option<i64>> = self
            .db
            .query_row("SELECT gm_thrid FROM messages WHERE id = ?1", [id.0], |r| {
                r.get(0)
            })
            .optional()
            .map_err(StoreError::sqlite("reading a message's Gmail conversation"))?;
        Ok(thrid.flatten().map(|t| t as u64))
    }

    /// A plain server's archive folder as the copy last listed it, by its
    /// name for people (triage.md, section 2): its `\Archive`, else an
    /// "Archive" or "Archives" of no special use. `None` when there is
    /// none: the first Ranger creates "Archives". The account's own
    /// setting, when it has one, comes before both.
    pub fn archive_folder(&self) -> Result<Option<String>, StoreError> {
        let [first, second] = owl_types::ARCHIVE_NAMES;
        let wire: Option<String> = self
            .db
            .query_row(
                "SELECT name FROM mailboxes
                 WHERE special_use = '\\Archive'
                    OR (special_use IS NULL AND name IN (?1, ?2))
                 ORDER BY special_use IS NULL, name <> ?1, name
                 LIMIT 1",
                [first, second],
                |r| r.get(0),
            )
            .optional()
            .map_err(StoreError::sqlite("reading the archive folder"))?;
        // The copy keeps names as the server sends them.
        Ok(wire.map(|wire| owl_types::utf7::decode(&wire).unwrap_or(wire)))
    }

    /// A plain server's Sent folder as the copy last listed it, by its name
    /// for people (opening.md section 3.2): its `\Sent`, else one of
    /// [`owl_types::SENT_NAMES`] of no special use. `None` when there is
    /// none: no copy is made, and none is created. "Les envoyés vont dans".
    pub fn sent_folder(&self) -> Result<Option<String>, StoreError> {
        let wire = crate::drafts::sent_folder(&self.db)?;
        Ok(wire.map(|wire| owl_types::utf7::decode(&wire).unwrap_or(wire)))
    }

    /// Where a plain server's drafts live, as its gesture session found
    /// it: `Some(Some(folder))` on the server, in its `\Drafts`;
    /// `Some(None)` on this computer (writing.md, section 4); `None` until
    /// a session said, or its folder listed. "Les brouillons vont dans".
    pub fn drafts_folder(&self) -> Result<Option<Option<String>>, StoreError> {
        let err = StoreError::sqlite("reading where drafts go");
        let on_server: Option<bool> = self
            .db
            .query_row("SELECT server_drafts FROM meta", [], |r| r.get(0))
            .map_err(err)?;
        let Some(on_server) = on_server else {
            return Ok(None);
        };
        if !on_server {
            return Ok(Some(None));
        }
        let wire: Option<String> = self
            .db
            .query_row(
                "SELECT name FROM mailboxes WHERE special_use = '\\Drafts' ORDER BY name LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(StoreError::sqlite("reading the drafts folder"))?;
        Ok(wire.map(|wire| Some(owl_types::utf7::decode(&wire).unwrap_or(wire))))
    }

    /// Who a message says it is from and what its facts say of that: its
    /// first `From` address, the account's server's authentication, its
    /// deceptive links (window-reading.md, section 6). `None` for no such
    /// message.
    pub fn trust(&self, id: LocalId) -> Result<Option<Trust>, StoreError> {
        let err = StoreError::sqlite("reading what a message's sender proves");
        let row: Option<(Option<String>, Option<String>, Option<String>)> = self
            .db
            .query_row(
                "SELECT (SELECT address FROM addresses WHERE message = m.id AND role = 'from'
                         ORDER BY rowid LIMIT 1),
                        m.auth, m.deceptive_links
                 FROM messages m WHERE m.id = ?1",
                [id.0],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(err)?;
        Ok(row.map(|(from, auth, deceptive)| Trust {
            from,
            auth: auth.as_deref().map(owl_facts::Auth::from_column),
            deceptive_links: owl_facts::links::from_column(deceptive.as_deref().unwrap_or("")),
        }))
    }
}

/// What a message proves of its sender ([`Reader::trust`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trust {
    pub from: Option<String>,
    pub auth: Option<owl_facts::Auth>,
    pub deceptive_links: Vec<owl_facts::Deception>,
}

impl Trust {
    /// "Suspect" needs both checks (choice 8).
    pub fn suspect(&self) -> bool {
        self.auth.as_ref().is_some_and(owl_facts::Auth::fails) && !self.deceptive_links.is_empty()
    }
}
