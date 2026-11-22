//! A reader's side: the window, the MCP server and `hocus-owl` open a
//! store read-only (foundations.md, section 5) and ask the background
//! process for every change.

use std::path::{Path, PathBuf};
use std::time::Duration;

use owl_types::{AccountId, LocalId};
use rusqlite::{Connection, OpenFlags};

use crate::DATABASE;
use crate::error::{OpenError, ReadError, StoreError};
use crate::journal::{self, Change, View};
use crate::read::{self, MessageState};
use crate::schema::{self, LATEST};
use crate::search::{self, Found};
use crate::store::check_account;
use crate::threads::{self, Member, ThreadId};

/// Short transactions; a reader waits this long for the writer's
/// checkpoint at most.
const BUSY: Duration = Duration::from_secs(2);

/// One account's store, opened read-only.
#[derive(Debug)]
pub struct Reader {
    dir: PathBuf,
    db: Connection,
}

impl Reader {
    /// Refuses a store that is missing, another account's, or at another
    /// schema version than this program's: only the writer migrates.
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

    pub fn search(&self, query: &str, limit: u32) -> Result<Found, StoreError> {
        search::search(&self.db, query, limit)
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

    /// The raw bytes, checked against their hash. A damaged message is
    /// only reported: marking it is the writer's.
    pub fn read_raw(&self, id: LocalId) -> Result<Vec<u8>, ReadError> {
        read::raw(&self.db, &self.dir, id)
    }

    pub fn count(&self) -> Result<u64, StoreError> {
        read::count(&self.db)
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

    pub fn last_seq(&self) -> Result<i64, StoreError> {
        journal::last_seq(&self.db)
    }

    /// The message's conversation, if it has one yet.
    pub fn thread_of(&self, id: LocalId) -> Result<Option<ThreadId>, StoreError> {
        threads::thread_of(&self.db, id)
    }

    /// Every message of a conversation, oldest first.
    pub fn conversation(&self, thread: ThreadId) -> Result<Vec<Member>, StoreError> {
        threads::conversation(&self.db, thread)
    }
}
