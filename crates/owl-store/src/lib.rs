//! One account's store: raw messages as files, the rest and the search
//! index in one SQLite file, the journal of gestures (foundations.md,
//! section 3). It knows nothing of sockets or IMAP; only the background
//! process writes it, readers open it read-only.
