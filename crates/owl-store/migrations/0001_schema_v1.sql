-- Schema v1 (foundations.md, section 3). Run in one transaction with
-- `PRAGMA user_version = 1`. A later migration only adds; it never drops
-- data it does not know.

-- One row: whose store this is, and how its index was folded.
CREATE TABLE meta (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    account TEXT NOT NULL,
    fold_version INTEGER NOT NULL,
    -- Seconds since the epoch, UTC: for people to read.
    created_at INTEGER NOT NULL
);

-- What the server says of each mailbox. Special use from the server's
-- flags, never from names (spike 6).
CREATE TABLE mailboxes (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    special_use TEXT,
    uidvalidity INTEGER,
    highestmodseq INTEGER,
    uidnext INTEGER
);

CREATE TABLE messages (
    id INTEGER PRIMARY KEY,
    -- Gmail's 64-bit ids, their bits kept in a signed integer.
    gm_msgid INTEGER UNIQUE,
    gm_thrid INTEGER,
    -- The SHA-256 of the raw bytes, hex: the blob's name.
    blob TEXT NOT NULL,
    size INTEGER NOT NULL,
    -- Seconds since the epoch, UTC. Lists sort by INTERNALDATE and show
    -- the Date header (SYNC-90).
    internal_date INTEGER NOT NULL,
    date INTEGER,
    date_source TEXT NOT NULL CHECK (date_source IN ('header', 'internal', 'guessed')),
    message_id TEXT,
    subject TEXT NOT NULL DEFAULT '',
    sender TEXT NOT NULL DEFAULT '',
    state TEXT NOT NULL DEFAULT 'present'
        CHECK (state IN ('present', 'deleted_on_server', 'damaged')),
    -- The server's flags, space-separated as IMAP writes them.
    flags TEXT NOT NULL DEFAULT ''
);
CREATE INDEX messages_blob ON messages (blob);
CREATE INDEX messages_internal_date ON messages (internal_date);
CREATE INDEX messages_gm_thrid ON messages (gm_thrid);

CREATE TABLE locations (
    message INTEGER NOT NULL REFERENCES messages (id),
    mailbox INTEGER NOT NULL REFERENCES mailboxes (id),
    uid INTEGER NOT NULL,
    PRIMARY KEY (mailbox, uid)
);
CREATE INDEX locations_message ON locations (message);

-- X-GM-LABELS as the server said them.
CREATE TABLE labels (
    message INTEGER NOT NULL REFERENCES messages (id),
    label TEXT NOT NULL,
    PRIMARY KEY (message, label)
);

CREATE TABLE addresses (
    message INTEGER NOT NULL REFERENCES messages (id),
    role TEXT NOT NULL CHECK (role IN ('from', 'sender', 'reply_to', 'to', 'cc', 'bcc')),
    name TEXT,
    address TEXT NOT NULL,
    normalised TEXT NOT NULL
);
CREATE INDEX addresses_message ON addresses (message);
CREATE INDEX addresses_normalised ON addresses (normalised);

CREATE TABLE attachments (
    id INTEGER PRIMARY KEY,
    message INTEGER NOT NULL REFERENCES messages (id),
    part TEXT NOT NULL,
    name TEXT,
    type TEXT NOT NULL,
    size INTEGER NOT NULL,
    text_status TEXT NOT NULL DEFAULT 'pending'
        CHECK (text_status IN ('pending', 'text', 'none', 'too_large', 'bomb', 'worker_died', 'timed_out'))
);
CREATE INDEX attachments_message ON attachments (message);

-- The fetch log (spike 8): one row per message fetched, committed once its
-- blob is durable and before its message row. A blob only this table names
-- is kept by the sweep, and adopted rather than fetched again.
CREATE TABLE fetches (
    id INTEGER PRIMARY KEY,
    mailbox TEXT NOT NULL,
    uidvalidity INTEGER NOT NULL,
    uid INTEGER NOT NULL,
    size INTEGER NOT NULL,
    blob TEXT NOT NULL,
    -- The local day it counts against, YYYY-MM-DD.
    day TEXT NOT NULL
);
CREATE INDEX fetches_blob ON fetches (blob);
CREATE INDEX fetches_day ON fetches (day);

-- The journal of gestures (section 6). Targets by stable identity, never
-- a UID recorded earlier (SYNC-41).
CREATE TABLE journal (
    id INTEGER PRIMARY KEY,
    -- Seconds since the epoch, UTC.
    at INTEGER NOT NULL,
    -- `user` or `agent:NAME`.
    actor TEXT NOT NULL,
    origin TEXT NOT NULL CHECK (origin IN ('window', 'mcp', 'cli')),
    kind TEXT NOT NULL,
    -- JSON.
    args TEXT NOT NULL DEFAULT '{}',
    targets TEXT NOT NULL,
    undo TEXT NOT NULL,
    state TEXT NOT NULL
        CHECK (state IN ('recorded', 'waiting', 'sending', 'done', 'refused', 'undone')),
    step INTEGER NOT NULL DEFAULT 0,
    upload_marker TEXT,
    server_answer TEXT,
    attempts INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX journal_state ON journal (state);

-- The change feed: readers wake on a growing seq.
CREATE TABLE changes (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    what TEXT NOT NULL,
    message INTEGER,
    journal INTEGER
);

-- The search index (decision 0004, spike 9): contentless, the text lives
-- in the blobs; folded by `fold` before it gets here.
CREATE VIRTUAL TABLE fts_messages USING fts5 (
    subject, sender, recipients, body, attachments,
    content = '', contentless_delete = 1,
    tokenize = 'unicode61 remove_diacritics 2'
);
-- An attachment's extracted text, written later; rowid = attachments.id.
CREATE VIRTUAL TABLE fts_attachments USING fts5 (
    text,
    content = '', contentless_delete = 1,
    tokenize = 'unicode61 remove_diacritics 2'
);
