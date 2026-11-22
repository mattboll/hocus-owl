-- Schema v5 (#51): each conversation's set-apart state, kept as its
-- messages change, so an agent's search reads the few conversations set
-- apart instead of every message (463 ms at a million messages before).
-- Only adds.

-- A conversation (a thread's id, or minus a lone message's: the search's
-- `coalesce(thread, -id)`) with what its messages give: owl-apart's bits
-- (1 secret, 2 confidential, 4 unsure), and 8 while one of them was never
-- checked or under other rules than `meta.apart_version`. A conversation
-- that gives nothing has no row. The account's toggles mask it when an
-- agent asks; senders and conversations set apart by hand are read then.
CREATE TABLE apart_conversations (
    conversation INTEGER PRIMARY KEY,
    reasons INTEGER NOT NULL
);

INSERT INTO apart_conversations (conversation, reasons)
SELECT c, r FROM (
    SELECT coalesce(m.thread, -m.id) AS c,
           max(m.apart & 1) | max(m.apart & 2) | max(m.apart & 4)
           | max(CASE WHEN m.apart_version = 0
                        OR m.apart_version <> coalesce((SELECT apart_version FROM meta WHERE id = 1), 0)
                      THEN 8 ELSE 0 END) AS r
    FROM messages m GROUP BY c)
WHERE r <> 0;

-- Kept in the transaction of every change to a message's verdict or
-- conversation: storing, completing, checking again, threading, merging.
CREATE TRIGGER apart_message_stored AFTER INSERT ON messages BEGIN
    INSERT INTO apart_conversations (conversation, reasons)
    SELECT coalesce(NEW.thread, -NEW.id), r FROM (
        SELECT (NEW.apart & 7)
               | CASE WHEN NEW.apart_version = 0
                        OR NEW.apart_version <> coalesce((SELECT apart_version FROM meta WHERE id = 1), 0)
                      THEN 8 ELSE 0 END AS r)
    WHERE r <> 0
    ON CONFLICT (conversation) DO UPDATE SET reasons = reasons | excluded.reasons;
END;

CREATE TRIGGER apart_message_changed AFTER UPDATE OF apart, apart_version, thread ON messages
BEGIN
    DELETE FROM apart_conversations
    WHERE conversation IN (coalesce(OLD.thread, -OLD.id), coalesce(NEW.thread, -NEW.id));
    INSERT INTO apart_conversations (conversation, reasons)
    SELECT c, r FROM (
        SELECT coalesce(m.thread, -m.id) AS c,
               max(m.apart & 1) | max(m.apart & 2) | max(m.apart & 4)
               | max(CASE WHEN m.apart_version = 0
                            OR m.apart_version <> coalesce((SELECT apart_version FROM meta WHERE id = 1), 0)
                          THEN 8 ELSE 0 END) AS r
        FROM messages m
        WHERE m.thread IN (OLD.thread, NEW.thread) OR m.id = NEW.id
        GROUP BY c)
    WHERE r <> 0;
END;

CREATE TRIGGER apart_message_gone AFTER DELETE ON messages BEGIN
    DELETE FROM apart_conversations WHERE conversation = coalesce(OLD.thread, -OLD.id);
    INSERT INTO apart_conversations (conversation, reasons)
    SELECT c, r FROM (
        SELECT coalesce(m.thread, -m.id) AS c,
               max(m.apart & 1) | max(m.apart & 2) | max(m.apart & 4)
               | max(CASE WHEN m.apart_version = 0
                            OR m.apart_version <> coalesce((SELECT apart_version FROM meta WHERE id = 1), 0)
                          THEN 8 ELSE 0 END) AS r
        FROM messages m
        WHERE m.thread = OLD.thread
        GROUP BY c)
    WHERE r <> 0;
END;

-- `set-apart-senders`' domains, read at each agent's search.
CREATE INDEX addresses_from_domain ON addresses (substr(normalised, instr(normalised, '@')))
    WHERE role = 'from';
