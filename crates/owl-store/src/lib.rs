//! One account's store: raw messages as files, the rest and the search
//! index in one SQLite file, the journal of gestures (foundations.md,
//! section 3). It knows nothing of sockets or IMAP; only the background
//! process writes it ([`Store`]), readers open it read-only ([`Reader`]).

mod apart;
mod apart_list;
mod blob;
mod copy;
mod drafts;
mod error;
mod facts;
pub mod faults;
mod fold;
mod important;
mod inbox;
mod journal;
mod keeping;
mod ledger;
mod lists;
mod notify;
mod people;
mod prune;
mod query;
mod read;
mod reader;
mod reading;
mod rescan;
pub mod schema;
mod signatures;
mod store;
mod threads;

pub use apart::{Apart, ByHand};
pub use apart_list::{ApartCounts, ApartCursor, ApartList, ApartListed, ApartReason};
pub use blob::hash_of;
pub use copy::{
    Adoptable, CopyPhase, CopyProgress, HeadersFloor, Listed, Placed, Queued, SyncState, Walk,
    WantedAt,
};
pub use drafts::{
    BIG, BIG_EVERY, Base, CutOff, DAY_BYTES, Draft, DraftAttachment, DraftAttachmentId,
    DraftCreated, DraftError, DraftFields, DraftRecorded, DraftRef, DraftRow, DraftServer,
    DraftVersion, Elsewhere, Gone, IDLE, Keep, KeptHere, Lineage, MAX_TEXT, NewDraft, NewSend,
    NewVersion, OtherVersion, OutboxEntry, OutboxMoved, STOPPED, ServerLimits, ServerVersion,
    StuckSend, StuckSends, Unsent, Upload,
};
pub use error::{OpenError, PutError, ReadError, StoreError};
pub use faults::Step;
pub use fold::{FOLD_VERSION, fold, index_form};
pub use important::Important;
pub use inbox::{InboxNew, InboxUnread};
pub use journal::{
    Answer, Answered, Attribute, Before, Change, ChangeKind, CurrentRights, EraseError, Erased,
    GestureError, Kept, LATE_AFTER, Later, MAX_CONVERSATIONS, MAX_PER_MINUTE, Marks, Moved,
    Outcome, Pace, Pending, Place, Record, RecordId, RecordState, Recorded, Refusal, Refused,
    Requeued, Rights, Target, TargetResult, TargetState, Tick, TrashedAndGone, Undone, UndoneHow,
    View, Who,
};
pub use keeping::{Applied, CaughtUp, Changed, Checkpoint};
pub use ledger::{TransferId, TransferKind, WINDOW_SECS};
pub use lists::{
    AgentsApart, Back, Entry, EntryKind, Fold, FoldMail, FoundIn, List, Listing, Places, RowRead,
    Searched,
};
pub use notify::{NOTIFY_WITHIN, Telling, ToTell};
pub use owl_types::{ConversationId, ThreadId};
pub use people::{Correspondent, SentFrom, suggestions};
pub use prune::{
    KEEP_ASKED, KEEP_FETCHES, KEEP_SENT_BYTES, PruneAt, PruneCursor, PruneStep, Pruned, STEP_ROWS,
};
pub use query::{Audience, Conversation, Cursor, MAX_PAGE, PAGE, Results};
pub use read::MessageState;
pub use reader::{Reader, Trust};
pub use reading::{
    AttachmentCursor, AttachmentPage, AttachmentRead, AttachmentScope, Brief, ConversationRead,
    MAX_ATTACHMENTS, MessageRead, Person, Summary,
};
pub use rescan::{RescanAt, RescanPage, ToRecheck};
pub use signatures::{KeptSignature, SIGNATURE_HTML, read_signature, signature_dir};
pub use store::{
    Address, AddressRole, AttachmentId, Checked, Content, DEFAULT_RESERVE, DateSource, Fetch,
    NewAttachment, NewMessage, Options, Parsed, Pause, PendingAttachment, Put, Recovered,
    SNIPPET_CHARS, Store, StoreState, TextStatus, snippet,
};
pub use threads::{Decision, Lookup, Member, SameSubject, Unthreaded};

/// The store's database under its folder: readers open it (the link's
/// welcome gives its path).
pub const DATABASE: &str = "store.sqlite";
// The store's other files under its folder.
const BLOBS: &str = "blobs";
const TMP: &str = "tmp";
