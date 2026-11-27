-- Schema v14 (#148, opening.md section 3.2): a plain server's copy in
-- Envoyés gets the state `appending`, its APPEND perhaps on the server,
-- searched for by its Message-ID before anything is sent again (SYNC-14).
-- A CHECK cannot be widened in place: `outbox` is rebuilt as 0013 did, in
-- one transaction, foreign keys off around it (`schema::migrate`). Every
-- row and id of v13 is kept, in the v13 columns' order. The trigger on
-- `messages` that names it is dropped first and made again after; the
-- outbox's own trigger goes with the table and is made again too.
DROP TRIGGER drafts_sent_copy_stored;
CREATE TABLE outbox_v14 (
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
    -- The server's words: a refusal, a deferral, a copy refused.
    words TEXT,
    -- Seconds since the epoch, UTC.
    held_at INTEGER NOT NULL,
    accepted_at INTEGER,
    sent_at INTEGER,
    sent_copy TEXT NOT NULL DEFAULT 'pending'
        CHECK (sent_copy IN ('server_saves', 'pending', 'appending', 'appended', 'found',
                             'none')),
    -- The message found in Envoyés. No foreign key: an erased message's
    -- entry stays.
    sent_message INTEGER,
    told_at INTEGER,
    -- An entry not ended keeps its bytes.
    CHECK (blob IS NOT NULL OR state IN ('sent', 'cancelled'))
);
INSERT INTO outbox_v14 (id, draft, message_id, blob, blob_with_bcc, size, envelope_from,
                        recipients, state, attempts, words, held_at, accepted_at, sent_at,
                        sent_copy, sent_message, told_at)
    SELECT id, draft, message_id, blob, blob_with_bcc, size, envelope_from, recipients, state,
           attempts, words, held_at, accepted_at, sent_at, sent_copy, sent_message, told_at
    FROM outbox;
DROP TABLE outbox;
ALTER TABLE outbox_v14 RENAME TO outbox;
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
