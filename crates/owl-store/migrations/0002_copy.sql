-- Schema v2 (copy.md, section 12): header-only messages, what parsing
-- keeps, conversations, the copy's checkpoints, the budget's ledger.
-- Run in one transaction, foreign keys off around it and checked before
-- its commit (`schema::migrate`), as SQLite's documented procedure for
-- rebuilding a table asks. Every row and id of v1 is kept.

-- Conversations: on Gmail one per X-GM-THRID; elsewhere built from
-- References (copy.md, section 9), `gm_thrid` empty.
CREATE TABLE threads (
    id INTEGER PRIMARY KEY,
    gm_thrid INTEGER UNIQUE
);
INSERT INTO threads (gm_thrid)
    SELECT DISTINCT gm_thrid FROM messages WHERE gm_thrid IS NOT NULL ORDER BY gm_thrid;

-- `messages` rebuilt: SQLite cannot relax `blob NOT NULL` in place. The
-- v1 columns first, in their order, then the new ones.
CREATE TABLE messages_v2 (
    id INTEGER PRIMARY KEY,
    gm_msgid INTEGER UNIQUE,
    gm_thrid INTEGER,
    -- The SHA-256 of the raw bytes, hex: the blob's name. Empty until the
    -- whole message is here.
    blob TEXT,
    -- RFC822.SIZE until the message is whole, then its bytes' length.
    size INTEGER NOT NULL,
    internal_date INTEGER NOT NULL,
    date INTEGER,
    date_source TEXT NOT NULL CHECK (date_source IN ('header', 'internal', 'guessed')),
    message_id TEXT,
    subject TEXT NOT NULL DEFAULT '',
    sender TEXT NOT NULL DEFAULT '',
    state TEXT NOT NULL DEFAULT 'present'
        CHECK (state IN ('present', 'deleted_on_server', 'damaged')),
    flags TEXT NOT NULL DEFAULT '',
    -- `headers` after the copy's first phase, `full` once its blob is here.
    content TEXT NOT NULL DEFAULT 'full' CHECK (content IN ('headers', 'full')),
    thread INTEGER REFERENCES threads (id),
    in_reply_to TEXT,
    -- The parser's damage flags, space-separated: the reader's banner.
    damage TEXT NOT NULL DEFAULT '',
    -- The charset chardetng guessed for a part that named none (CONT-42).
    charset_guess TEXT,
    -- Characters of the HTML hidden from a reader, never indexed (CONT-18).
    hidden_chars INTEGER NOT NULL DEFAULT 0,
    parsed TEXT NOT NULL DEFAULT 'ok' CHECK (parsed IN ('ok', 'failed')),
    CHECK ((content = 'full') = (blob IS NOT NULL))
);
INSERT INTO messages_v2 (id, gm_msgid, gm_thrid, blob, size, internal_date, date, date_source,
                         message_id, subject, sender, state, flags, thread)
    SELECT m.id, m.gm_msgid, m.gm_thrid, m.blob, m.size, m.internal_date, m.date, m.date_source,
           m.message_id, m.subject, m.sender, m.state, m.flags, t.id
    FROM messages m LEFT JOIN threads t ON t.gm_thrid = m.gm_thrid;
DROP TABLE messages;
ALTER TABLE messages_v2 RENAME TO messages;
CREATE INDEX messages_blob ON messages (blob);
CREATE INDEX messages_internal_date ON messages (internal_date);
CREATE INDEX messages_gm_thrid ON messages (gm_thrid);
CREATE INDEX messages_thread ON messages (thread);
CREATE INDEX messages_message_id ON messages (message_id);
-- The copy's queue: header-only messages, newest first.
CREATE INDEX messages_headers ON messages (internal_date) WHERE content = 'headers';

-- References and In-Reply-To's ids, msg-id tokens only (CONT-49), in
-- their order: the last is the parent.
CREATE TABLE refs (
    message INTEGER NOT NULL REFERENCES messages (id),
    position INTEGER NOT NULL,
    referenced TEXT NOT NULL,
    PRIMARY KEY (message, position)
);
CREATE INDEX refs_referenced ON refs (referenced);

-- Whether the copy takes the mailbox, and its checkpoints (SYNC-33).
ALTER TABLE mailboxes ADD COLUMN synced INTEGER NOT NULL DEFAULT 1;
-- The lowest UID the headers' phase has done, under `uidvalidity`.
ALTER TABLE mailboxes ADD COLUMN headers_floor INTEGER;
ALTER TABLE mailboxes ADD COLUMN exists_seen INTEGER;
-- Seconds since the epoch, UTC: the last full reread of its flags.
ALTER TABLE mailboxes ADD COLUMN last_full_read INTEGER;

-- Which way of deciding visible text built the index; a new one rebuilds
-- it from the blobs (Sprint 5's renderer).
ALTER TABLE meta ADD COLUMN visible_version INTEGER NOT NULL DEFAULT 1;

-- The budget's ledger (copy.md, section 6): a row reserving its expected
-- bytes is committed before each command that downloads, then settled to
-- the bytes received. An unsettled row counts what it reserved.
CREATE TABLE transfers (
    id INTEGER PRIMARY KEY,
    -- Seconds since the epoch, UTC: the rolling 24 hours survive restarts.
    at INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('survey', 'headers', 'bodies', 'new_mail', 'keeping_up')),
    reserved INTEGER NOT NULL,
    received INTEGER
);
CREATE INDEX transfers_at ON transfers (at);

-- The copy's state: one row.
CREATE TABLE sync_state (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    phase TEXT NOT NULL DEFAULT 'not_started'
        CHECK (phase IN ('not_started', 'headers', 'recent', 'rest', 'done')),
    paused INTEGER NOT NULL DEFAULT 0,
    -- JSON, the sync's: the survey's facts, the warnings standing.
    survey TEXT,
    warnings TEXT
);
INSERT INTO sync_state (id) VALUES (1);
