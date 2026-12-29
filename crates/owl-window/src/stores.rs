//! The stores, read-only (window-reading.md, section 2): each opened
//! through `owl-store`'s reader (`mode=ro`, `query_only`) on a blocking
//! thread, every read there too, its result back owned. A message whose
//! file does not hash to its name is reported to the background process
//! (`damaged`), which checks it again and marks it; the window never
//! writes a store.

use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use owl_link::{CallError, Client, DamagedAnswer, Request, WindowRequest};
use owl_store::{ReadError, Reader};
use owl_types::{AccountId, LocalId};

/// One account's store, open read-only. Cloned, it is the same.
#[derive(Clone)]
pub struct Store {
    pub account: AccountId,
    reader: Arc<Mutex<Reader>>,
}

impl fmt::Debug for Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Store")
            .field("account", &self.account)
            .finish_non_exhaustive()
    }
}

/// Why a store or a read did not come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreFailure {
    /// The store would not open: its words (never a message's content).
    Open(String),
    /// The blocking thread ended without an answer.
    Gone,
}

impl fmt::Display for StoreFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreFailure::Open(why) => f.write_str(why),
            StoreFailure::Gone => f.write_str("the store's reading thread ended"),
        }
    }
}

impl Store {
    /// Opens `account`'s store at `dir`, read-only, on a blocking thread.
    pub async fn open(account: AccountId, dir: PathBuf) -> Result<Store, StoreFailure> {
        let id = account.clone();
        let opened = tokio::task::spawn_blocking(move || Reader::open(&dir, &id))
            .await
            .map_err(|_| StoreFailure::Gone)?;
        match opened {
            Ok(reader) => Ok(Store {
                account,
                reader: Arc::new(Mutex::new(reader)),
            }),
            Err(e) => Err(StoreFailure::Open(e.to_string())),
        }
    }

    /// `read` run on a blocking thread with the reader; its result back.
    pub async fn read<T, F>(&self, read: F) -> Result<T, StoreFailure>
    where
        T: Send + 'static,
        F: FnOnce(&Reader) -> T + Send + 'static,
    {
        let reader = Arc::clone(&self.reader);
        tokio::task::spawn_blocking(move || {
            let reader = reader.lock().unwrap_or_else(PoisonError::into_inner);
            read(&reader)
        })
        .await
        .map_err(|_| StoreFailure::Gone)
    }

    /// A fallible `read`, as [`Store::read`]: its failure and the
    /// thread's in words, for the window to show or log.
    pub async fn try_read<T, E, F>(&self, read: F) -> Result<T, String>
    where
        T: Send + 'static,
        E: fmt::Display,
        F: FnOnce(&Reader) -> Result<T, E> + Send + 'static,
    {
        self.read(move |reader| read(reader).map_err(|e| e.to_string()))
            .await
            .map_err(|e| e.to_string())?
    }
}

/// A message's raw bytes, as the window gets them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Raw {
    Whole(Vec<u8>),
    /// Only its headers are copied yet.
    HeadersOnly,
    /// Its file is missing or altered: shown damaged, and reported.
    Damaged,
    /// Gone from the store since.
    Missing,
    /// The store refused: its words.
    Failed(String),
}

/// `message`'s raw bytes, their hash checked on the blocking thread; a
/// damaged one is reported through `client` when the link is up.
pub async fn raw(store: &Store, client: Option<&Client>, message: LocalId) -> Raw {
    let read = store.read(move |reader| reader.read_raw(message)).await;
    let raw = match read {
        Ok(Ok(bytes)) => Raw::Whole(bytes),
        Ok(Err(ReadError::Damaged(_))) => Raw::Damaged,
        Ok(Err(ReadError::HeadersOnly(_))) => Raw::HeadersOnly,
        Ok(Err(ReadError::NoSuchMessage(_))) => Raw::Missing,
        Ok(Err(ReadError::Store(e))) => Raw::Failed(e.to_string()),
        Err(e) => Raw::Failed(e.to_string()),
    };
    if raw == Raw::Damaged
        && let Some(client) = client
    {
        match report_damaged(client, &store.account, message).await {
            Ok(answer) => tracing::warn!(
                account = %store.account,
                message = message.0,
                marked = answer.damaged,
                "a message's file is damaged: reported"
            ),
            Err(e) => tracing::warn!(
                account = %store.account,
                message = message.0,
                error = %e,
                "a message's file is damaged: the report did not go"
            ),
        }
    }
    raw
}

/// Tells the background process that `message`'s file is damaged.
pub async fn report_damaged(
    client: &Client,
    account: &AccountId,
    message: LocalId,
) -> Result<DamagedAnswer, CallError> {
    client
        .typed(Request::Window(WindowRequest::Damaged {
            account: account.clone(),
            message,
        }))
        .await
}
