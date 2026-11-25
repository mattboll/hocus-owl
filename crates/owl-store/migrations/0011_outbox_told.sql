-- Schema v11 (#142, daily-use.md section 5.1): when an outbox entry that
-- needs the user (`rejected`, `not_found`) was told by a notification, so
-- a restart never tells it twice. Seconds since the epoch, UTC. NULL: not
-- told in the state it is in. Cleared by the trigger below whenever the
-- entry moves, so an entry sent again and refused again is told again.
-- Only adds.
ALTER TABLE outbox ADD COLUMN told_at INTEGER;
CREATE TRIGGER outbox_told_cleared AFTER UPDATE OF state ON outbox
WHEN NEW.state IS NOT OLD.state AND NEW.told_at IS NOT NULL
BEGIN
    UPDATE outbox SET told_at = NULL WHERE id = NEW.id;
END;
