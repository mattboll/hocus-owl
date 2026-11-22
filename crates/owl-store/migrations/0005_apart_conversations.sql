-- Schema v5 (#51): each conversation's set-apart state, kept as its
-- messages change and carried on each of them, so an agent's search reads
-- a column of the rows it matches instead of working out what is set apart
-- over the whole base (463 ms at a million messages before). Only adds.
--
-- What a message gives its conversation: owl-apart's bits (1 secret,
-- 2 confidential, 4 unsure); 8 while it was never checked, or under other
-- rules than `meta.apart_version`; 16 when the user set its conversation
-- apart by hand (its X-GM-THRID, or its Message-ID as a root, is in
-- `apart_by_hand`). A conversation's state is what its messages give,
-- together; the account's toggles mask it when an agent asks, and the
-- senders the user names are read then.

-- Each message's conversation's state.
ALTER TABLE messages ADD COLUMN conversation_apart INTEGER NOT NULL DEFAULT 0;

-- The conversations whose state is not 0, by their search key: a thread's
-- id, or minus a lone message's (`coalesce(thread, -id)`).
CREATE TABLE apart_conversations (
    conversation INTEGER PRIMARY KEY,
    reasons INTEGER NOT NULL
);

INSERT INTO apart_conversations (conversation, reasons)
SELECT c, r FROM (
    SELECT c, max(g & 1) | max(g & 2) | max(g & 4) | max(g & 8) | max(g & 16) AS r
    FROM (
        SELECT coalesce(m.thread, -m.id) AS c,
               (m.apart & 7)
               | CASE WHEN m.apart_version = 0
                        OR m.apart_version <> coalesce((SELECT apart_version FROM meta WHERE id = 1), 0)
                      THEN 8 ELSE 0 END
               | CASE WHEN m.gm_thrid IN (SELECT gm_thrid FROM apart_by_hand)
                        OR m.message_id IN (SELECT root FROM apart_by_hand)
                      THEN 16 ELSE 0 END AS g
        FROM messages m)
    GROUP BY c)
WHERE r <> 0;

UPDATE messages SET conversation_apart = (
    SELECT reasons FROM apart_conversations WHERE conversation = coalesce(messages.thread, -messages.id))
WHERE coalesce(thread, -id) IN (SELECT conversation FROM apart_conversations);

-- Kept in the transaction of every change: a message stored, completed,
-- checked again, threaded, merged or removed; a conversation set apart by
-- hand or brought back. Each works out again the conversations it touches.
CREATE TRIGGER apart_message_stored AFTER INSERT ON messages BEGIN
    DELETE FROM apart_conversations WHERE conversation = coalesce(NEW.thread, -NEW.id);
    INSERT INTO apart_conversations (conversation, reasons)
    SELECT c, r FROM (
        SELECT c, max(g & 1) | max(g & 2) | max(g & 4) | max(g & 8) | max(g & 16) AS r
        FROM (
            SELECT coalesce(m.thread, -m.id) AS c,
                   (m.apart & 7)
                   | CASE WHEN m.apart_version = 0
                            OR m.apart_version <> coalesce((SELECT apart_version FROM meta WHERE id = 1), 0)
                          THEN 8 ELSE 0 END
                   | CASE WHEN m.gm_thrid IN (SELECT gm_thrid FROM apart_by_hand)
                            OR m.message_id IN (SELECT root FROM apart_by_hand)
                          THEN 16 ELSE 0 END AS g
            FROM messages m WHERE m.thread = NEW.thread OR m.id = NEW.id)
        GROUP BY c)
    WHERE r <> 0;
    UPDATE messages SET conversation_apart = coalesce((
        SELECT reasons FROM apart_conversations
        WHERE conversation = coalesce(messages.thread, -messages.id)), 0)
    WHERE thread = NEW.thread OR id = NEW.id;
END;

CREATE TRIGGER apart_message_changed AFTER UPDATE OF apart, apart_version, thread, gm_thrid,
    message_id ON messages
BEGIN
    DELETE FROM apart_conversations
    WHERE conversation IN (coalesce(OLD.thread, -OLD.id), coalesce(NEW.thread, -NEW.id));
    INSERT INTO apart_conversations (conversation, reasons)
    SELECT c, r FROM (
        SELECT c, max(g & 1) | max(g & 2) | max(g & 4) | max(g & 8) | max(g & 16) AS r
        FROM (
            SELECT coalesce(m.thread, -m.id) AS c,
                   (m.apart & 7)
                   | CASE WHEN m.apart_version = 0
                            OR m.apart_version <> coalesce((SELECT apart_version FROM meta WHERE id = 1), 0)
                          THEN 8 ELSE 0 END
                   | CASE WHEN m.gm_thrid IN (SELECT gm_thrid FROM apart_by_hand)
                            OR m.message_id IN (SELECT root FROM apart_by_hand)
                          THEN 16 ELSE 0 END AS g
            FROM messages m WHERE m.thread IN (OLD.thread, NEW.thread) OR m.id = NEW.id)
        GROUP BY c)
    WHERE r <> 0;
    UPDATE messages SET conversation_apart = coalesce((
        SELECT reasons FROM apart_conversations
        WHERE conversation = coalesce(messages.thread, -messages.id)), 0)
    WHERE thread IN (OLD.thread, NEW.thread) OR id = NEW.id;
END;

CREATE TRIGGER apart_message_gone AFTER DELETE ON messages BEGIN
    DELETE FROM apart_conversations WHERE conversation = coalesce(OLD.thread, -OLD.id);
    INSERT INTO apart_conversations (conversation, reasons)
    SELECT c, r FROM (
        SELECT c, max(g & 1) | max(g & 2) | max(g & 4) | max(g & 8) | max(g & 16) AS r
        FROM (
            SELECT coalesce(m.thread, -m.id) AS c,
                   (m.apart & 7)
                   | CASE WHEN m.apart_version = 0
                            OR m.apart_version <> coalesce((SELECT apart_version FROM meta WHERE id = 1), 0)
                          THEN 8 ELSE 0 END
                   | CASE WHEN m.gm_thrid IN (SELECT gm_thrid FROM apart_by_hand)
                            OR m.message_id IN (SELECT root FROM apart_by_hand)
                          THEN 16 ELSE 0 END AS g
            FROM messages m WHERE m.thread = OLD.thread)
        GROUP BY c)
    WHERE r <> 0;
    UPDATE messages SET conversation_apart = coalesce((
        SELECT reasons FROM apart_conversations
        WHERE conversation = coalesce(messages.thread, -messages.id)), 0)
    WHERE thread = OLD.thread;
END;

-- By hand: the messages the identity names, their conversations worked out
-- again by the trigger above.
CREATE TRIGGER apart_by_hand_set AFTER INSERT ON apart_by_hand BEGIN
    UPDATE messages SET apart = apart WHERE gm_thrid = NEW.gm_thrid OR message_id = NEW.root;
END;

CREATE TRIGGER apart_by_hand_unset AFTER DELETE ON apart_by_hand BEGIN
    UPDATE messages SET apart = apart WHERE gm_thrid = OLD.gm_thrid OR message_id = OLD.root;
END;

-- `set-apart-senders`' domains, read at each agent's search.
CREATE INDEX addresses_from_domain ON addresses (substr(normalised, instr(normalised, '@')))
    WHERE role = 'from';
