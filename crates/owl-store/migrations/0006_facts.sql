-- Schema v6 (window-reading.md, section 14; the spec's "migration 0005",
-- which Sprint 4's #51 took first): what a row says of a message, worked
-- out by owl-facts where the message is stored. Only adds.

-- A program or a list sent it.
ALTER TABLE messages ADD COLUMN automated INTEGER NOT NULL DEFAULT 0;
-- A person wrote to the account directly: its address in To, the sender
-- not the account, the mail not automated (the red dot).
ALTER TABLE messages ADD COLUMN direct INTEGER NOT NULL DEFAULT 0;
-- Automated mail only: the fold it joins in the inbox (the List-Id's id,
-- else the sender's address, lower case) and its title.
ALTER TABLE messages ADD COLUMN fold_source TEXT;
ALTER TABLE messages ADD COLUMN fold_title TEXT;
-- What the account's own server checked, `spf=pass dkim=none dmarc=fail`;
-- NULL when it says nothing.
ALTER TABLE messages ADD COLUMN auth TEXT;
-- Each deceptive link's domains, a line each: the text's, then the
-- target's.
ALTER TABLE messages ADD COLUMN deceptive_links TEXT NOT NULL DEFAULT '';
-- The rules' version that gave them: 0 is never worked out, which the
-- rescan does, newest first.
ALTER TABLE messages ADD COLUMN facts_version INTEGER NOT NULL DEFAULT 0;

-- Every message has its facts under this version: the rescan is done.
ALTER TABLE meta ADD COLUMN facts_version INTEGER NOT NULL DEFAULT 0;

-- A fold's mails, and the inbox's folds.
CREATE INDEX messages_fold_source ON messages (fold_source) WHERE fold_source IS NOT NULL;
