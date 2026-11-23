//! What went over an account's wire, by verb: what `hocus-owl status
//! --wire` shows. The guards count here (owl-imap's for IMAP, owl-smtp's
//! for SMTP, its verbs named `SMTP MAIL`…), never anything else; counts
//! hold verbs only, never an argument.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

/// The verbs sent and refused, by connection and across them. Clones share
/// the same counts.
#[derive(Debug, Clone, Default)]
pub struct Wire(Arc<Mutex<WireCounts>>);

/// What went over the wire so far. Verbs only: never an argument.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WireCounts {
    /// Command lines written, by verb (`UID FETCH`, `EXAMINE`, `SMTP
    /// MAIL`…).
    pub sent: BTreeMap<String, u64>,
    /// Command lines refused, by verb, as far as it could be read.
    pub refused: BTreeMap<String, u64>,
    /// Bytes read from IMAP servers.
    pub received: u64,
    /// IMAP connections open now, and the most open at once (SYNC-51: two
    /// per account at most).
    pub open: u64,
    pub most_open: u64,
    /// When an IMAP server last sent anything, UTC seconds: for people
    /// ("checked at 9:41"), never for timing.
    pub last_received: Option<i64>,
}

impl Wire {
    pub fn counts(&self) -> WireCounts {
        self.lock().clone()
    }

    fn lock(&self) -> MutexGuard<'_, WireCounts> {
        // A panic elsewhere while counting leaves counts still worth reading.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A guard wrote a line of `verb`.
    pub fn sent(&self, verb: &str) {
        *self.lock().sent.entry(verb.to_owned()).or_default() += 1;
    }

    /// A guard refused a line of `verb`.
    pub fn refused(&self, verb: &str) {
        *self.lock().refused.entry(verb.to_owned()).or_default() += 1;
    }

    /// An IMAP connection opened.
    pub fn opened(&self) {
        let mut counts = self.lock();
        counts.open += 1;
        counts.most_open = counts.most_open.max(counts.open);
    }

    /// An IMAP connection closed.
    pub fn closed(&self) {
        let mut counts = self.lock();
        counts.open = counts.open.saturating_sub(1);
    }

    /// `bytes` came from an IMAP server, now.
    pub fn received(&self, bytes: usize) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let mut counts = self.lock();
        counts.received += bytes as u64;
        counts.last_received = Some(now);
    }
}
