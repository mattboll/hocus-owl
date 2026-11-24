use std::fmt;
use std::num::NonZeroU32;

use serde::{Deserialize, Serialize};

/// Gmail's own id of a message (`X-GM-MSGID`): the same in every mailbox
/// and for the message's life, so the identity on Gmail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct GmMsgId(pub u64);

/// A message's row in its account's store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LocalId(pub i64);

/// A mailbox's UIDVALIDITY: its UIDs mean nothing under another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UidValidity(pub NonZeroU32);

/// An IMAP UID with what gives it a meaning: its mailbox and that
/// mailbox's UIDVALIDITY. A bare number is never a message's identity
/// (SYNC-41).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Uid {
    /// The mailbox's name as the server gives it.
    pub mailbox: String,
    pub validity: UidValidity,
    pub uid: NonZeroU32,
}

/// The SHA-256 of a raw message's bytes, which names its blob.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlobHash(pub [u8; 32]);

impl fmt::Display for BlobHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

impl BlobHash {
    /// The hash a blob's name says: its [`Display`](fmt::Display), 64
    /// hexadecimal digits.
    pub fn from_hex(name: &str) -> Option<BlobHash> {
        if name.len() != 64 {
            return None;
        }
        let mut hash = [0u8; 32];
        for (i, byte) in hash.iter_mut().enumerate() {
            *byte = u8::from_str_radix(name.get(2 * i..2 * i + 2)?, 16).ok()?;
        }
        Some(BlobHash(hash))
    }
}

impl fmt::Debug for BlobHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BlobHash({self})")
    }
}

/// What a message is, whatever happens to it on the server: never a
/// header (principle 3, CONT-30).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MessageIdentity {
    /// On Gmail.
    Gmail(GmMsgId),
    /// Elsewhere: where it was first seen, and its bytes.
    Imap { at: Uid, hash: BlobHash },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blob_s_name_reads_back_as_its_hash() {
        let hash = BlobHash([0xab; 32]);
        assert_eq!(BlobHash::from_hex(&hash.to_string()), Some(hash));
        assert_eq!(BlobHash::from_hex("abc"), None);
        assert_eq!(BlobHash::from_hex(&"zz".repeat(32)), None);
    }
}
