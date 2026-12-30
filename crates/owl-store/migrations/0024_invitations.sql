-- Schema v24 (#270, gmail-misses.md section 6.3): calendar invitations.
-- One row per event of a calendar part (`text/calendar`, Google's
-- `invite.ics`), as the attachments' worker read it: its UID, SEQUENCE,
-- RECURRENCE-ID and method as columns, for an event's other versions in
-- the copy to be found (an update, a cancellation, a reply), and its facts
-- as JSON (`owl_types::invitation::Invitation`). Filled when the
-- attachment is read; the calendar parts read before this version are
-- read again, newest first (the attachments' queue's order). This store
-- is one account's: no account column. Only adds.
CREATE TABLE invitations (
    id INTEGER PRIMARY KEY,
    message INTEGER NOT NULL REFERENCES messages (id),
    attachment INTEGER NOT NULL REFERENCES attachments (id),
    uid TEXT NOT NULL,
    sequence INTEGER NOT NULL,
    recurrence_id TEXT,
    method TEXT NOT NULL
        CHECK (method IN ('request', 'cancel', 'reply', 'publish', 'other')),
    summary TEXT NOT NULL
);
CREATE INDEX invitations_uid ON invitations (uid);
CREATE INDEX invitations_message ON invitations (message);

DELETE FROM fts_attachments WHERE rowid IN
    (SELECT id FROM attachments
     WHERE type IN ('text/calendar', 'application/ics') OR lower(name) LIKE '%.ics');
UPDATE attachments SET text_status = 'pending'
    WHERE type IN ('text/calendar', 'application/ics') OR lower(name) LIKE '%.ics';
