-- Schema v17 (#103, richer-writing.md section 3.1): the From address of an
-- outbox entry's copy, read where the server files it when the look finds
-- it there, before the catch-up stores that copy (Gmail's Sent is a label
-- it may not look at soon). Gmail replaces an address it does not send
-- from with the account's: how an alias it dropped is found. Only adds.
ALTER TABLE outbox ADD COLUMN copy_from TEXT;
