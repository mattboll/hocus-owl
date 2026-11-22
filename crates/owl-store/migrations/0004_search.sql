-- Schema v4 (search-mcp.md, section 8; the spec's "migration 0003", which
-- Sprint 3's threads took first): what set apart decides, the results'
-- snippet, and the indexes the search groups and threads by. Only adds.

-- The set-apart verdict's reasons, as owl-apart's bits (1 secret,
-- 2 confidential, 4 unsure), and the rules' version that gave it: 0 is
-- never checked, which agents see as unsure until the rescan reaches it.
ALTER TABLE messages ADD COLUMN apart INTEGER NOT NULL DEFAULT 0;
ALTER TABLE messages ADD COLUMN apart_version INTEGER NOT NULL DEFAULT 0;
-- The first 160 characters of the visible text, so a page of results reads
-- no blob. Empty until the message is whole; the rescan fills old rows.
ALTER TABLE messages ADD COLUMN snippet TEXT;

-- The rules' version the writer checks with: a message checked under an
-- older one is unsure until checked again.
ALTER TABLE meta ADD COLUMN apart_version INTEGER NOT NULL DEFAULT 0;

-- Conversations the user set apart by hand, by their stable identity:
-- X-GM-THRID on Gmail, else the Message-ID of their first message. Local
-- only; new messages of the conversation are apart with it.
CREATE TABLE apart_by_hand (
    id INTEGER PRIMARY KEY,
    gm_thrid INTEGER UNIQUE,
    root TEXT UNIQUE,
    -- Seconds since the epoch, UTC: for people to read.
    since INTEGER NOT NULL,
    CHECK ((gm_thrid IS NULL) <> (root IS NULL))
);

-- Grouping results by conversation, newest first; replies by their parent
-- (`refs (referenced)` is Sprint 3's already).
CREATE INDEX messages_thread_date ON messages (thread, internal_date);
CREATE INDEX messages_in_reply_to ON messages (in_reply_to);
