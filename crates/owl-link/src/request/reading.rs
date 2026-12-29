//! What an agent or the window reads of the store (mcp.md): every answer
//! read in the store, under the reader's rights.

use serde::{Deserialize, Serialize};

/// A reading request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "req", rename_all = "snake_case")]
pub enum ReadingRequest {
    /// Every account, what agents may read and do in each, how complete
    /// its copy is: [`AccountsAnswer`](crate::AccountsAnswer). The
    /// reading requests are answered for the connection's audience: an
    /// `mcp` hello's agent under the account's rights, the user's
    /// programs unfiltered (search-mcp.md, section 6).
    Accounts,
    /// A query's conversations, newest first, with exact counts:
    /// [`SearchAnswer`](crate::SearchAnswer). `account` is an id, or `all`.
    Search {
        account: String,
        query: String,
        /// 1 to 200; 50 when left out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cursor: Option<String>,
    },
    /// A conversation's messages, oldest first, a page at a time:
    /// [`ConversationAnswer`](crate::ConversationAnswer).
    Conversation {
        account: String,
        conversation: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cursor: Option<String>,
    },
    /// The attachments of a query's messages, or of a conversation:
    /// [`AttachmentsAnswer`](crate::AttachmentsAnswer).
    Attachments {
        account: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        query: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        conversation: Option<String>,
        /// 1 to 200; 50 when left out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cursor: Option<String>,
    },
    /// An attachment's text, extracted again on this computer, 100,000
    /// characters from `offset`:
    /// [`AttachmentTextAnswer`](crate::AttachmentTextAnswer).
    AttachmentText {
        account: String,
        attachment: i64,
        #[serde(default)]
        offset: u64,
    },
    /// What arrived, changed or left the server since `cursor`, in one
    /// account or every readable one; without a cursor, the cursor now:
    /// [`ChangesAnswer`](crate::ChangesAnswer).
    Changes {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cursor: Option<String>,
    },
}
