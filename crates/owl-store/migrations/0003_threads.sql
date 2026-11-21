-- Schema v3: the subject fallback's key (copy.md, section 9; CONT-50).

-- The base subject, folded, of a message without references: what a later
-- message without references is joined by. Written when the message is
-- put in a conversation; empty for every other message.
ALTER TABLE messages ADD COLUMN base_subject TEXT;
CREATE INDEX messages_base_subject ON messages (base_subject, internal_date)
    WHERE base_subject IS NOT NULL;
-- The messages still to put in a conversation, off Gmail.
CREATE INDEX messages_unthreaded ON messages (id) WHERE thread IS NULL;
