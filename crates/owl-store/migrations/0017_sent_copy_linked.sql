-- Schema v17 (#103, richer-writing.md section 3.1): an outbox entry whose
-- copy in Envoyés is stored later than the entry was found sent (Gmail's
-- copy found by its Message-ID before the catch-up stored it) changes
-- again once that copy is here, so that its event carries the copy's
-- From: how an alias Gmail rewrote is found. Only adds.
CREATE TRIGGER outbox_sent_copy_linked AFTER UPDATE OF sent_message ON outbox
WHEN OLD.sent_message IS NULL AND NEW.sent_message IS NOT NULL
BEGIN
    INSERT INTO changes (what, outbox) VALUES ('outbox', NEW.id);
END;
