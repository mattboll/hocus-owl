-- Schema v7 (triage.md, section 13): gestures that reach the server. The
-- journal's states and origin widened, each record's targets as rows with
-- their outcomes, Plus tard, the conversations' local marks, the names
-- hocus-owl created, and what the server allows. Run in one transaction,
-- foreign keys off around it (`schema::migrate`), as SQLite's procedure
-- for rebuilding a table asks. Every row and id of v6 is kept.

-- `journal` rebuilt to widen its checks: states `checking` (an outcome the
-- client could not see) and `cancelled` (undone before it was sent),
-- origin `later` (the Plus tard clock). The v6 columns first, in their
-- order, then the new ones.
CREATE TABLE journal_v7 (
    id INTEGER PRIMARY KEY,
    -- Seconds since the epoch, UTC.
    at INTEGER NOT NULL,
    -- `user` or `agent:NAME`.
    actor TEXT NOT NULL,
    origin TEXT NOT NULL CHECK (origin IN ('window', 'mcp', 'cli', 'later')),
    kind TEXT NOT NULL,
    -- JSON: `undoes`, `until`, `label`.
    args TEXT NOT NULL DEFAULT '{}',
    -- JSON, Sprint 2's records only: their targets and undo, kept as they
    -- were written; `journal_targets` holds them as rows too, below. Later
    -- records write `[]` and `{}`: their targets are rows only.
    targets TEXT NOT NULL,
    undo TEXT NOT NULL,
    state TEXT NOT NULL
        CHECK (state IN ('recorded', 'waiting', 'sending', 'checking', 'done', 'refused',
                         'cancelled', 'undone')),
    step INTEGER NOT NULL DEFAULT 0,
    upload_marker TEXT,
    server_answer TEXT,
    attempts INTEGER NOT NULL DEFAULT 0,
    -- 0 for an opening's read and a Plus tard return: Annuler skips them.
    undoable INTEGER NOT NULL DEFAULT 1 CHECK (undoable IN (0, 1)),
    -- A refusal, in the server's words.
    words TEXT
);
INSERT INTO journal_v7 (id, at, actor, origin, kind, args, targets, undo, state, step,
                        upload_marker, server_answer, attempts)
    SELECT id, at, actor, origin, kind, args, targets, undo, state, step, upload_marker,
           server_answer, attempts
    FROM journal;
DROP TABLE journal;
ALTER TABLE journal_v7 RENAME TO journal;
CREATE INDEX journal_state ON journal (state);

-- A record's targets: each message by its stable identity (the local id,
-- and X-GM-MSGID on Gmail; never a UID recorded earlier, SYNC-41), the
-- attributes the gesture changes as they were (JSON: `{"seen": false,
-- "inbox": true, "label:Plus tard/2026-12-03": false}`; the gesture sets
-- each to the other value, its undo puts it back), its outcome, and where
-- it was sent.
CREATE TABLE journal_targets (
    record INTEGER NOT NULL REFERENCES journal (id),
    -- No foreign key: a message the user trashed and the server purged is
    -- erased (section 12, "Safety"), its records kept for diagnosis.
    message INTEGER NOT NULL,
    gm_msgid INTEGER,
    before TEXT NOT NULL DEFAULT '{}',
    state TEXT NOT NULL DEFAULT 'waiting'
        CHECK (state IN ('waiting', 'done', 'moot', 'refused')),
    -- The mailbox, UIDVALIDITY and UID it was sent to; the MODSEQ answered.
    mailbox TEXT,
    uidvalidity INTEGER,
    uid INTEGER,
    modseq INTEGER,
    -- A refusal, in the server's words.
    words TEXT,
    PRIMARY KEY (record, message)
);
CREATE INDEX journal_targets_message ON journal_targets (message);

-- Sprint 2's records as rows, read from their JSON: a target's attribute
-- is kept where the gesture changed it (its value before differs from the
-- one the kind sets), as Sprint 2's undo read it. A target of a record
-- done, or undone by a later record, was done; of a record refused,
-- refused; of any other, it never left.
INSERT OR IGNORE INTO journal_targets (record, message, gm_msgid, before, state)
SELECT j.id,
       json_extract(t.value, '$.message'),
       json_extract(t.value, '$.gm_msgid'),
       coalesce((
           SELECT json_object(json_extract(j.undo, '$.attribute'),
                              json(CASE WHEN json_extract(b.value, '$.was') THEN 'true'
                                        ELSE 'false' END))
           FROM json_each(CASE WHEN json_valid(j.undo) THEN j.undo ELSE '{}' END, '$.before') b
           WHERE json_extract(b.value, '$.message') = json_extract(t.value, '$.message')
             AND json_type(j.undo, '$.attribute') = 'text'
             AND json_extract(b.value, '$.was') <> (j.kind IN ('mark_read', 'move_to_inbox'))
           LIMIT 1), '{}'),
       CASE
           WHEN j.state = 'done' THEN 'done'
           WHEN j.state = 'refused' THEN 'refused'
           WHEN j.state = 'undone' AND EXISTS (
               SELECT 1 FROM journal r
               WHERE json_extract(CASE WHEN json_valid(r.args) THEN r.args ELSE '{}' END,
                                  '$.undoes') = j.id) THEN 'done'
           ELSE 'waiting'
       END
FROM journal j, json_each(CASE WHEN json_valid(j.targets) THEN j.targets ELSE '[]' END) t
WHERE t.type = 'object' AND json_type(t.value, '$.message') = 'integer';

-- Mail safety: nothing old goes to a server without a fresh gesture.
-- Sprint 2's records were never sent (it had no sender): those not done
-- are cancelled, and readers show the server's state again.
UPDATE journal SET state = 'cancelled' WHERE state IN ('recorded', 'waiting', 'sending');

-- Plus tard (section 8): a conversation by its stable identity (X-GM-THRID,
-- else the Message-ID of its first message, as `apart_by_hand`), when it
-- comes back (seconds since the epoch, UTC: the time of day is this
-- computer's, the date the label's), its label, the record that set it,
-- and whether it came back late.
CREATE TABLE later (
    id INTEGER PRIMARY KEY,
    gm_thrid INTEGER UNIQUE,
    root TEXT UNIQUE,
    due INTEGER NOT NULL,
    label TEXT NOT NULL,
    record INTEGER REFERENCES journal (id),
    late INTEGER NOT NULL DEFAULT 0 CHECK (late IN (0, 1)),
    CHECK ((gm_thrid IS NULL) <> (root IS NULL))
);
CREATE INDEX later_due ON later (due);

-- The labels and folders hocus-owl created on the server: the only ones it
-- may ever remove (section 12, "Safety", case 1).
CREATE TABLE own_labels (
    name TEXT PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('later', 'mark', 'archive')),
    -- Seconds since the epoch, UTC.
    created_at INTEGER NOT NULL
);

-- The local marks a row shows, by the conversation's stable identity:
-- kept at the top since (Non lu), back from Plus tard at, as planned, late,
-- or put back in the inbox elsewhere (S15). Seconds since the epoch, UTC.
CREATE TABLE conversation_marks (
    id INTEGER PRIMARY KEY,
    gm_thrid INTEGER UNIQUE,
    root TEXT UNIQUE,
    on_top_since INTEGER,
    back_at INTEGER,
    back_planned INTEGER,
    back_late INTEGER NOT NULL DEFAULT 0 CHECK (back_late IN (0, 1)),
    back_elsewhere INTEGER NOT NULL DEFAULT 0 CHECK (back_elsewhere IN (0, 1)),
    CHECK ((gm_thrid IS NULL) <> (root IS NULL))
);

-- Whether the server lets us change the mailbox (its PERMANENTFLAGS), as
-- last seen; NULL until then. `special_use` already takes `\Archive`
-- (RFC 6154), which the archive folder is found by.
ALTER TABLE mailboxes ADD COLUMN writable INTEGER CHECK (writable IN (0, 1));

-- The server's MOVE and UIDPLUS, as last seen; NULL until then.
ALTER TABLE meta ADD COLUMN server_move INTEGER CHECK (server_move IN (0, 1));
ALTER TABLE meta ADD COLUMN server_uidplus INTEGER CHECK (server_uidplus IN (0, 1));
