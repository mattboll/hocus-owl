-- Schema v9 (writing.md, section 13): drafts, their versions and
-- attachments, the outbox; `\Draft` messages kept out of conversations'
-- messages. Run in one transaction, foreign keys off around it
-- (`schema::migrate`), as SQLite's procedure for rebuilding a table asks.
-- Every row and id of v8 is kept.

-- `journal` rebuilt to widen its origins' check: `send`, a send's end (its
-- draft's versions to the Trash). Kinds are not checked: `save_draft` and
-- `discard_draft` need nothing. The v8 columns, in their order.
CREATE TABLE journal_v9 (
    id INTEGER PRIMARY KEY,
    -- Seconds since the epoch, UTC.
    at INTEGER NOT NULL,
    -- `user` or `agent:NAME`.
    actor TEXT NOT NULL,
    origin TEXT NOT NULL CHECK (origin IN ('window', 'mcp', 'cli', 'later', 'send')),
    kind TEXT NOT NULL,
    -- JSON: `undoes`, `until`, `label`, `draft`.
    args TEXT NOT NULL DEFAULT '{}',
    targets TEXT NOT NULL,
    undo TEXT NOT NULL,
    state TEXT NOT NULL
        CHECK (state IN ('recorded', 'waiting', 'sending', 'checking', 'done', 'refused',
                         'cancelled', 'undone')),
    step INTEGER NOT NULL DEFAULT 0,
    upload_marker TEXT,
    server_answer TEXT,
    attempts INTEGER NOT NULL DEFAULT 0,
    undoable INTEGER NOT NULL DEFAULT 1 CHECK (undoable IN (0, 1)),
    words TEXT
);
INSERT INTO journal_v9 (id, at, actor, origin, kind, args, targets, undo, state, step,
                        upload_marker, server_answer, attempts, undoable, words)
    SELECT id, at, actor, origin, kind, args, targets, undo, state, step, upload_marker,
           server_answer, attempts, undoable, words
    FROM journal;
DROP TABLE journal;
ALTER TABLE journal_v9 RENAME TO journal;
CREATE INDEX journal_state ON journal (state);

-- A draft, here first (section 4). Its conversation and the message it
-- answers by their stable identity (X-GM-THRID or X-GM-MSGID on Gmail,
-- else a Message-ID: the conversation's first, as `apart_by_hand`), so
-- the copy's renumbering never loses them. Recipients as JSON lists of
-- `{"name", "address"}`; Bcc kept here and in the envelope only.
CREATE TABLE drafts (
    id INTEGER PRIMARY KEY,
    -- `user` or `agent:NAME`.
    origin TEXT NOT NULL,
    -- An agent's draft the user changed: his from then on.
    edited_by_user INTEGER NOT NULL DEFAULT 0 CHECK (edited_by_user IN (0, 1)),
    mode TEXT NOT NULL CHECK (mode IN ('new', 'reply', 'reply_all', 'forward')),
    conversation_gm_thrid INTEGER,
    conversation_root TEXT,
    answered_gm_msgid INTEGER,
    answered_message_id TEXT,
    from_name TEXT,
    from_address TEXT NOT NULL,
    to_list TEXT NOT NULL DEFAULT '[]',
    cc_list TEXT NOT NULL DEFAULT '[]',
    bcc_list TEXT NOT NULL DEFAULT '[]',
    subject TEXT NOT NULL DEFAULT '',
    text TEXT NOT NULL DEFAULT '',
    -- Fixed at creation, kept in every version (CONT-32): without angle
    -- brackets; `reference_list` a JSON list.
    in_reply_to TEXT,
    reference_list TEXT NOT NULL DEFAULT '[]',
    -- The server version it was last in step with: X-GM-MSGID on Gmail,
    -- else mailbox, UIDVALIDITY and UID. None before its first upload.
    base_gm_msgid INTEGER,
    base_mailbox TEXT,
    base_uidvalidity INTEGER,
    base_uid INTEGER,
    changed_since_base INTEGER NOT NULL DEFAULT 1 CHECK (changed_since_base IN (0, 1)),
    state TEXT NOT NULL DEFAULT 'open'
        CHECK (state IN ('open', 'closed', 'conflict', 'gone_elsewhere', 'sending', 'sent',
                         'discarded')),
    -- Seconds since the epoch, UTC.
    created_at INTEGER NOT NULL,
    saved_at INTEGER NOT NULL,
    uploaded_at INTEGER,
    CHECK (conversation_gm_thrid IS NULL OR conversation_root IS NULL)
);
CREATE INDEX drafts_state ON drafts (state);

-- Every version uploaded, and every successor taken from elsewhere: kept
-- (absence is never deletion), which "Garder l'autre version" relies on.
-- Its Message-ID (without angle brackets) and size are what the copy
-- recognises it by when it brings it back.
CREATE TABLE draft_versions (
    draft INTEGER NOT NULL REFERENCES drafts (id),
    number INTEGER NOT NULL,
    message_id TEXT NOT NULL,
    blob TEXT NOT NULL,
    size INTEGER NOT NULL,
    -- Seconds since the epoch, UTC.
    saved_at INTEGER NOT NULL,
    words INTEGER NOT NULL,
    written TEXT NOT NULL CHECK (written IN ('here', 'elsewhere')),
    gm_msgid INTEGER,
    mailbox TEXT,
    uidvalidity INTEGER,
    uid INTEGER,
    state TEXT NOT NULL DEFAULT 'local'
        CHECK (state IN ('local', 'on_server', 'replaced', 'trashed')),
    -- The record that uploaded it, or took it from elsewhere.
    record INTEGER REFERENCES journal (id),
    PRIMARY KEY (draft, number)
);
CREATE INDEX draft_versions_message_id ON draft_versions (message_id);
CREATE INDEX draft_versions_blob ON draft_versions (blob);

-- A draft's files, their bytes copied into the store at once (rule 1).
CREATE TABLE draft_attachments (
    id INTEGER PRIMARY KEY,
    draft INTEGER NOT NULL REFERENCES drafts (id),
    blob TEXT NOT NULL,
    -- As the user sees it (CONT-22, CONT-23).
    name TEXT NOT NULL,
    type TEXT NOT NULL,
    size INTEGER NOT NULL,
    position INTEGER NOT NULL
);
CREATE INDEX draft_attachments_draft ON draft_attachments (draft, position);
CREATE INDEX draft_attachments_blob ON draft_attachments (blob);

-- The outbox (section 6): written before anything leaves, by the window's
-- `send` only. The exact bytes sent, and for a plain server's copy the
-- same with its `Bcc:` field; the envelope (the From address, every
-- recipient, Bcc included, JSON). Its next try is the monotonic clock's,
-- not kept: worked out again at start.
CREATE TABLE outbox (
    id INTEGER PRIMARY KEY,
    draft INTEGER NOT NULL REFERENCES drafts (id),
    -- Without angle brackets; the same for every retry (SYNC-20).
    message_id TEXT NOT NULL,
    blob TEXT NOT NULL,
    blob_with_bcc TEXT,
    size INTEGER NOT NULL,
    envelope_from TEXT NOT NULL,
    recipients TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'held'
        CHECK (state IN ('held', 'queued', 'submitting', 'accepted', 'sent', 'deferred',
                         'rejected', 'unknown', 'checking', 'not_found', 'cancelled')),
    attempts INTEGER NOT NULL DEFAULT 0,
    -- The server's words: a refusal, a deferral.
    words TEXT,
    -- Seconds since the epoch, UTC.
    held_at INTEGER NOT NULL,
    accepted_at INTEGER,
    sent_at INTEGER,
    sent_copy TEXT NOT NULL DEFAULT 'pending'
        CHECK (sent_copy IN ('server_saves', 'pending', 'appended', 'found', 'none')),
    -- The message found in Envoyés. No foreign key: an erased message's
    -- entry stays.
    sent_message INTEGER
);
CREATE INDEX outbox_state ON outbox (state);
CREATE INDEX outbox_message_id ON outbox (message_id);
CREATE INDEX outbox_blob ON outbox (blob);
CREATE INDEX outbox_blob_with_bcc ON outbox (blob_with_bcc);

-- A `\Draft` message (its flag or Gmail's label), or one of our versions:
-- kept out of conversations' messages (counts, snippets, unread, newest
-- dates, search but `in:drafts`, MCP's `messages`). Kept by the triggers
-- below, whatever writes the flags, the labels or the versions.
ALTER TABLE messages ADD COLUMN draft INTEGER NOT NULL DEFAULT 0 CHECK (draft IN (0, 1));
-- Its draft, when it is one of our versions.
ALTER TABLE messages ADD COLUMN draft_id INTEGER REFERENCES drafts (id);
CREATE INDEX messages_drafts ON messages (id) WHERE draft = 1;

-- Who files the sent copy, as last seen (`server` or `client`), and the
-- server's limits as last seen: IMAP's APPENDLIMIT, SMTP's SIZE.
ALTER TABLE meta ADD COLUMN sent_copy TEXT CHECK (sent_copy IN ('server', 'client'));
ALTER TABLE meta ADD COLUMN append_limit INTEGER;
ALTER TABLE meta ADD COLUMN smtp_size INTEGER;

-- What a change names besides a message and a record.
ALTER TABLE changes ADD COLUMN draft INTEGER;
ALTER TABLE changes ADD COLUMN outbox INTEGER;

-- Whether a message is a draft, from what the server and the store say.
CREATE VIEW message_is_draft (id, d) AS
SELECT m.id,
       instr(lower(' ' || m.flags || ' '), ' \draft ') > 0
       OR m.draft_id IS NOT NULL
       OR EXISTS (SELECT 1 FROM labels g WHERE g.message = m.id AND g.label = '\Draft')
FROM messages m;

UPDATE messages SET draft = 1 WHERE id IN (SELECT id FROM message_is_draft WHERE d);

-- A message stored: one of our versions (its Message-ID and size), or a
-- `\Draft`; or the sent copy of an entry of the outbox.
CREATE TRIGGER drafts_message_stored AFTER INSERT ON messages
WHEN NEW.message_id IS NOT NULL AND EXISTS (
    SELECT 1 FROM draft_versions v
    WHERE v.message_id = trim(NEW.message_id, '<> ') AND v.size = NEW.size)
BEGIN
    UPDATE messages SET draft_id = (
        SELECT v.draft FROM draft_versions v
        WHERE v.message_id = trim(NEW.message_id, '<> ') AND v.size = NEW.size
        ORDER BY v.draft DESC LIMIT 1), draft = 1
    WHERE id = NEW.id;
END;

CREATE TRIGGER drafts_message_flagged AFTER INSERT ON messages
WHEN instr(lower(' ' || NEW.flags || ' '), ' \draft ') > 0
BEGIN
    UPDATE messages SET draft = 1 WHERE id = NEW.id;
END;

CREATE TRIGGER drafts_sent_copy_stored AFTER INSERT ON messages
WHEN NEW.message_id IS NOT NULL AND EXISTS (
    SELECT 1 FROM outbox o
    WHERE o.message_id = trim(NEW.message_id, '<> ') AND o.sent_message IS NULL)
BEGIN
    UPDATE outbox SET sent_message = NEW.id
    WHERE message_id = trim(NEW.message_id, '<> ') AND sent_message IS NULL;
END;

-- Its flags, its size or its Message-ID changed (a header-only message
-- made whole): worked out again.
CREATE TRIGGER drafts_message_changed AFTER UPDATE OF flags, size, message_id ON messages
BEGIN
    UPDATE messages SET draft_id = (
        SELECT v.draft FROM draft_versions v
        WHERE v.message_id = trim(NEW.message_id, '<> ') AND v.size = NEW.size
        ORDER BY v.draft DESC LIMIT 1)
    WHERE id = NEW.id AND draft_id IS NULL AND NEW.message_id IS NOT NULL AND EXISTS (
        SELECT 1 FROM draft_versions v
        WHERE v.message_id = trim(NEW.message_id, '<> ') AND v.size = NEW.size);
    UPDATE messages SET draft = (SELECT d FROM message_is_draft WHERE id = NEW.id)
    WHERE id = NEW.id AND draft <> (SELECT d FROM message_is_draft WHERE id = NEW.id);
END;

CREATE TRIGGER drafts_label_added AFTER INSERT ON labels WHEN NEW.label = '\Draft'
BEGIN
    UPDATE messages SET draft = 1 WHERE id = NEW.message AND draft = 0;
END;

CREATE TRIGGER drafts_label_removed AFTER DELETE ON labels WHEN OLD.label = '\Draft'
BEGIN
    UPDATE messages SET draft = (SELECT d FROM message_is_draft WHERE id = OLD.message)
    WHERE id = OLD.message;
END;

-- A version written after the copy brought it back (a cut before the
-- record was kept): linked then.
CREATE TRIGGER drafts_version_stored AFTER INSERT ON draft_versions BEGIN
    UPDATE messages SET draft_id = NEW.draft, draft = 1
    WHERE message_id IN (NEW.message_id, '<' || NEW.message_id || '>')
      AND size = NEW.size AND draft_id IS NULL;
END;
