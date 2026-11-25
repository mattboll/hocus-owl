-- Schema v12 (#132, daily-use.md section 7.2): what the tray's dot says
-- is new since the user last looked, kept across restarts. Both are
-- milliseconds since the epoch, UTC: a mail that comes the second after
-- he looked is new.
--
-- `messages.arrived_at`: when the message entered the inbox as new mail,
-- stored by keeping up or brought back by Plus tard. NULL for every row
-- already stored, and for the first copy's: nothing old is new.
-- `meta.looked_at`: when a window was last shown and focused, written by
-- the background process. Only adds.
ALTER TABLE messages ADD COLUMN arrived_at INTEGER;
ALTER TABLE meta ADD COLUMN looked_at INTEGER;
-- What may be new: the last days' new mail, few rows.
CREATE INDEX messages_arrived ON messages (arrived_at) WHERE arrived_at IS NOT NULL;
