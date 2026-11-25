-- Schema v10 (#139, daily-use.md section 1.9): when a message was done
-- with as far as notifications go: notified, held back (a window showed
-- its account, the account does not notify), or past the 24 hours in
-- which it could. Seconds since the epoch, UTC. NULL: new mail stored by
-- keeping up, which may still notify. Every message already stored is
-- done with: the first start after the update notifies nothing old. Only
-- adds.
ALTER TABLE messages ADD COLUMN notified_at INTEGER;
UPDATE messages SET notified_at = CAST(strftime('%s', 'now') AS INTEGER);
-- What may still notify: few rows, the last day's new mail.
CREATE INDEX messages_to_notify ON messages (internal_date) WHERE notified_at IS NULL;
