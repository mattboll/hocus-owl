# 0004 — Raw messages as files, SQLite for the rest, FTS5 for search

Date: 2026-11-21 · Status: **approved** by the maintainer (2026-11-21), after the spikes of Sprint 1

## Question

Where and how is the local copy kept, and how is it searched?

## What bears on it

- **A full copy of every account**: the backup, what search reads, what
  agents read through MCP. The mockup's work account is 21 GB and
  48,000 conversations (S1): plan for 150,000 messages or more.
- **Nothing lost, ever**: a crash or a full disk mid-write leaves the
  store consistent; a message is never half-written; absence on the
  server is never taken for deletion (SYNC-01, SYNC-08, CONT-29, CONT-31).
- **Accounts apart**: each has its own store (principle 9).
- **The search is simple, like Gmail's** (needs S21): words, prefixes,
  and `from:` `to:` `subject:` `has:attachment` `is:unread` `before:`
  `after:`, over the whole copy, offline, French text included (CONT-52).
  Search by meaning is the assistant's, through MCP: no embeddings, no
  stemming promises in the client.
- **Attachments' text** is searchable (needs S21's PDF), extracted safely
  (CONT-56).
- **One writer, several readers**: the sync, the window and the MCP server
  see the same store.
- **Permissive licences**: notmuch and Xapian are GPL, Poppler is GPL;
  all three are excluded.

## Proposal

Per account, in `$XDG_DATA_HOME/hocus-owl/<account>/`:

- **`blobs/`**: each raw message exactly as the server sent it, in a
  file named by its SHA-256, compressed with zstd (lossless: the bytes
  come back identical). Written as temp file, fsync, rename, fsync of the
  directory; the database row only after (CONT-29).
- **`store.sqlite`** (SQLite in WAL mode, through rusqlite): messages,
  their server identities (X-GM-MSGID, UIDs per mailbox, UIDVALIDITY),
  labels, flags, conversations, addresses, attachments' metadata, the
  journal of intents (0002), sync checkpoints committed in the same
  transaction as the data they cover (SYNC-33), tombstones before purge
  (SYNC-01).
- **Search: SQLite FTS5** in the same database, so a message and its
  index entry are written in one transaction:
  - the text fed to FTS5 is normalised first (NFC, accents folded, both
    apostrophes, `œ` → `oe`), and queries go through the same steps
    (CONT-52); the `unicode61` tokenizer with `remove_diacritics 2`;
  - columns for subject, from, to/cc, body text (html2text for HTML
    parts, after removing hidden text, CONT-18), attachments' names, and
    attachments' extracted text;
  - the operators are plain SQL on the metadata columns (`from:`,
    `before:`…), words go to FTS5, prefixes with `*`;
  - no stemming in the first version: Gmail's own search barely stems,
    and meaning is the assistant's job.
- **Attachments' text**: a worker process with rlimits, a timeout, no
  network and an output cap; PDFs through pdf-extract (MIT); Office files
  through zip with bomb checks and calamine; OCR off (CONT-56).
- **One writer**: the background service that syncs (it also owns the
  tray icon and the notifications, 0005). The window and the MCP server
  read SQLite directly (WAL allows it) and ask the service for every
  change over a local socket, so every gesture goes through the one
  journal, with one undo.
- **No encryption in the store** beyond file permissions (0700): the
  copy is as safe as the user's disk encryption (confirmed by the
  maintainer, 2026-11-21).

Confidence: high for the layout and the crash rules, confirmed by spike
10; high for FTS5, measured at a million messages by spike 9 (below).

## Why

- **Files plus SQLite, not Maildir.** Maildir's flags live in file names
  (a rename per flag change) and it has no place for Gmail's labels or
  identities; we would need a database beside it anyway. Content-addressed
  files dedupe the same message seen in many mailboxes (SYNC-10) and make
  "is it durable?" a simple check. SQLite measures blobs over about 100 KB
  as faster in files than inside the database (CONT-29); mail is mostly
  under that, but attachments are not, and keeping all raw bytes outside
  keeps the database small and quick to back up. An export to Maildir or
  mbox can come later for those who want a standard backup.
- **FTS5 over tantivy, for now.** The search the user asked for is simple.
  FTS5 in the same SQLite file means one transaction for data and index:
  no catch-up logic after a crash (CONT-55's rules exist because tantivy
  is a second store whose commit is separate and whose reader reloads
  asynchronously). tantivy (0.27.0, MIT) stays the option if FTS5 is too
  slow or too large at a million messages, or if ranking matters.
  The maintainer chose it knowing tantivy is 20–60× faster: search runs
  on Enter, not on each key typed (2026-11-21); results while typing would
  bring tantivy back.
- **pdf-extract over Poppler or pdftotext**: Poppler is GPL ("programs
  which call Poppler must be licensed under the GPL as well", CONT-56).

## What spikes 9 and 10 showed (2026-11-21)

- **FTS5 at a million messages** (docs/spikes/09-search.md): an index of
  0.69 × the text (1.3 GB for 1.9 GB), the worst query (a word in 156,000
  messages, count and 50 newest) at 78 ms, a phrase at 32 ms, `from:` +
  `before:` + a word at 5 ms. tantivy: 0.41 × the text, every query under
  3 ms. FTS5 stays: within the bounds below, and one transaction.
- **French**: with our folding step in front, every CONT-52 query finds
  the NFD sentence in both engines. FTS5's `unicode61` folds NFD accents
  by itself, but not ligatures (`oeuvre` misses `Œuvre`): the step stays.
  A contentless table (`content=''`, `contentless_delete=1`) is enough.
- **Crashes and full disks** (docs/spikes/10-store.md): killed at each of
  the eight steps of a write, refused by the disk at each, or killed 40
  times at random, the store is consistent at the next start (no row
  without a file, every file hashes to its name, temp files and orphans
  swept).
- **Two rules added**: on the first `SQLITE_FULL` or I/O error the sync
  pauses and says so, instead of writing blobs no row will name (one test
  left 394 orphans for 400 messages); the orphan sweep runs in the one
  writer, never beside a write in progress.
- **Attachments**: pdf-extract overflows its stack on a recursive form
  XObject, and a 1 GiB zip bomb or a 100,000 × 100,000 image would exhaust
  memory without our checks; in the worker process under rlimits each
  only marks the attachment, and the mail stays indexed.

## What would change it

- The million-message spike: FTS5 queries over 300 ms, or the index more
  than about the size of the text itself → tantivy, with CONT-55's rules.
- The maintainer wants the copy encrypted at rest → SQLCipher (as
  Hocuspanda's decision 0004 weighed) plus encrypted blobs.
- The maintainer wants the copy readable by other tools (mutt, notmuch)
  → Maildir as the blob layout, labels kept in SQLite only.

## Spikes that settle it

1. **A million messages**: a synthetic French and English corpus with
   attachments' text; FTS5 index size, insert rate during a first copy,
   query latency for one word, a prefix, a phrase, and `from:` +
   `before:` + a word; the same corpus in tantivy for comparison.
2. **Crash safety**: kill -9 and a full disk at each step of a message's
   write (CONT-29's fault injection); after restart, no row without a
   file, orphans swept, bytes hash to the server's.
3. **French**: CONT-52's test sentence stored as NFD, found by `ete`,
   `été`, `oeuvre`, `reunion`, `l'été`, `lundi`.
4. **Attachments**: CONT-56's bombs and a recursive PDF kill only the
   worker; the mail stays indexed and the attachment is marked.

## Evidence

- crates.io, 2026-11-21: rusqlite 0.43.0 MIT (bundles SQLite, public
  domain); tantivy 0.27.0 MIT; pdf-extract 0.12.1 MIT; html2text 0.17.4
  MIT; mail-parser 1.0.1 Apache-2.0 OR MIT. [V]
- SQLite: blobs above about 100 KB read faster as files
  ([intern-v-extern-blob](https://www.sqlite.org/intern-v-extern-blob.html),
  CONT-29). [V]
- FTS5's `unicode61` tokenizer and its `remove_diacritics` option
  ([FTS5](https://www.sqlite.org/fts5.html)); with `remove_diacritics 2`
  it folds NFD combining marks too, but not ligatures (spike 9). [V]
- tantivy's tokenizer splits NFD accents; its commit and reader reload
  are asynchronous (CONT-52, CONT-55). [V]
- Thunderbird bug 1213021: a 211 MB Gmail INBOX grew to 12 GB on disk
  through re-downloads (CONT-29). [V]
- notmuch is GPL-3.0-or-later
  ([COPYING](https://github.com/notmuch/notmuch/blob/master/COPYING));
  Xapian core is GPL-2.0
  ([COPYING](https://github.com/xapian/xapian/blob/master/xapian-core/COPYING));
  Poppler is GPL (CONT-56). [V]
- zstd 0.14.4 BSD-3-Clause; zstd-sys 2.1.3 (libzstd 1.5.7) BSD-3-Clause
  AND BSD-2-Clause (crates.io, 2026-11-21). [V]
