-- Schema v13 (#144, daily-use.md section 11): what pruning needs. Run in
-- one transaction, foreign keys off around it (`schema::migrate`), as
-- SQLite's procedure for rebuilding a table asks. Every row and id of v12
-- is kept.

-- `changes` rebuilt with `at`: when the entry was written, seconds since
-- the epoch, UTC, so pruning finds the entries 30 days old. Existing rows
-- get the migration's time. Its AUTOINCREMENT counter is carried over: a
-- seq is never given twice, even past rows an erase or a merge removed.
CREATE TEMP TABLE changes_counter AS
    SELECT seq FROM sqlite_sequence WHERE name = 'changes';
CREATE TABLE changes_v13 (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    what TEXT NOT NULL,
    message INTEGER,
    journal INTEGER,
    draft INTEGER,
    outbox INTEGER,
    at INTEGER NOT NULL DEFAULT (CAST(strftime('%s', 'now') AS INTEGER))
);
INSERT INTO changes_v13 (seq, what, message, journal, draft, outbox)
    SELECT seq, what, message, journal, draft, outbox FROM changes;
DROP TABLE changes;
ALTER TABLE changes_v13 RENAME TO changes;
UPDATE sqlite_sequence
    SET seq = max(seq, coalesce((SELECT seq FROM temp.changes_counter), 0))
    WHERE name = 'changes';
INSERT INTO sqlite_sequence (name, seq)
    SELECT 'changes', seq FROM temp.changes_counter
    WHERE NOT EXISTS (SELECT 1 FROM sqlite_sequence WHERE name = 'changes');
DROP TABLE temp.changes_counter;

-- The highest seq pruned: a reader asking for what came after an older
-- one is told its cursor is too old, never handed a silent gap.
ALTER TABLE meta ADD COLUMN feed_floor INTEGER NOT NULL DEFAULT 0;

-- `outbox` rebuilt so `blob` may be NULL: a sent or cancelled entry's
-- bytes go 7 days after it left, its row stays (Message-ID, envelope,
-- states). The v12 columns, in their order. The trigger on `messages`
-- that names it is dropped first and made again after, as SQLite's
-- procedure asks; the outbox's own trigger goes with the table.
DROP TRIGGER drafts_sent_copy_stored;
CREATE TABLE outbox_v13 (
    id INTEGER PRIMARY KEY,
    draft INTEGER NOT NULL REFERENCES drafts (id),
    -- Without angle brackets; the same for every retry (SYNC-20).
    message_id TEXT NOT NULL,
    -- NULL once pruned.
    blob TEXT,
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
    sent_message INTEGER,
    told_at INTEGER,
    -- An entry not ended keeps its bytes.
    CHECK (blob IS NOT NULL OR state IN ('sent', 'cancelled'))
);
INSERT INTO outbox_v13 (id, draft, message_id, blob, blob_with_bcc, size, envelope_from,
                        recipients, state, attempts, words, held_at, accepted_at, sent_at,
                        sent_copy, sent_message, told_at)
    SELECT id, draft, message_id, blob, blob_with_bcc, size, envelope_from, recipients, state,
           attempts, words, held_at, accepted_at, sent_at, sent_copy, sent_message, told_at
    FROM outbox;
DROP TABLE outbox;
ALTER TABLE outbox_v13 RENAME TO outbox;
CREATE INDEX outbox_state ON outbox (state);
CREATE INDEX outbox_message_id ON outbox (message_id);
CREATE INDEX outbox_blob ON outbox (blob);
CREATE INDEX outbox_blob_with_bcc ON outbox (blob_with_bcc);

CREATE TRIGGER outbox_told_cleared AFTER UPDATE OF state ON outbox
WHEN NEW.state IS NOT OLD.state AND NEW.told_at IS NOT NULL
BEGIN
    UPDATE outbox SET told_at = NULL WHERE id = NEW.id;
END;

CREATE TRIGGER drafts_sent_copy_stored AFTER INSERT ON messages
WHEN NEW.message_id IS NOT NULL AND EXISTS (
    SELECT 1 FROM outbox o
    WHERE o.message_id = trim(NEW.message_id, '<> ') AND o.sent_message IS NULL)
BEGIN
    UPDATE outbox SET sent_message = NEW.id
    WHERE message_id = trim(NEW.message_id, '<> ') AND sent_message IS NULL;
END;

-- The record that undoes another, found from the one it undoes: an undo
-- and its record are pruned together.
CREATE INDEX journal_undoes ON journal (json_extract(args, '$.undoes'))
    WHERE json_extract(args, '$.undoes') IS NOT NULL;
