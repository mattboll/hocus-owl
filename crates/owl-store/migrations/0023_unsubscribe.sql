-- Schema v23 (#265, gmail-misses.md section 1.3): unsubscribing.
-- `messages.unsubscribe` is the safest way a mail offers (owl-facts'
-- `Unsubscribe`, JSON; NULL when it offers none or its facts are older).
-- `unsubscribes` is the journal's record of each unsubscribing, written
-- before anything leaves: held 10 s ("Annuler"), then sending, then done,
-- refused (the sender's HTTP status kept) or failed; cancelled when the
-- user took it back or a run stopped while it was held. By mail, the
-- outbox's entry is what leaves (`outbox`). `unsubscribed` remembers each
-- source the user left, and when: the fold says "Désabonné le…, N mails
-- depuis". This store is one account's: no account column. Only adds.
ALTER TABLE messages ADD COLUMN unsubscribe TEXT;

CREATE TABLE unsubscribes (
    id INTEGER PRIMARY KEY,
    -- No foreign key: an erased message's record stays.
    message INTEGER NOT NULL,
    -- The message's fold source, when it has one.
    source TEXT,
    way TEXT NOT NULL CHECK (way IN ('one_click', 'mail')),
    outbox INTEGER,
    state TEXT NOT NULL DEFAULT 'held'
        CHECK (state IN ('held', 'sending', 'done', 'refused', 'failed', 'cancelled')),
    -- The sender's HTTP status, when it answered.
    status INTEGER,
    -- Seconds since the epoch, UTC.
    held_at INTEGER NOT NULL,
    done_at INTEGER
);
CREATE INDEX unsubscribes_state ON unsubscribes (state);

CREATE TABLE unsubscribed (
    source TEXT PRIMARY KEY,
    -- Seconds since the epoch, UTC: the last time.
    at INTEGER NOT NULL,
    way TEXT NOT NULL CHECK (way IN ('one_click', 'mail'))
);
