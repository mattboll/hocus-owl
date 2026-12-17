-- Schema v19 (#234, writing.md section 4): a draft still as its opening
-- made it. 1 from the composer's opening of a new draft until the user's
-- first change (a recipient, the subject, the text, an attachment), his
-- Envoyer or his Supprimer: such a draft is never uploaded, and ends when
-- its composer closes. 0 for an agent's, and for every draft written
-- before, kept and uploaded as they were. Only adds.
ALTER TABLE drafts ADD COLUMN untouched INTEGER NOT NULL DEFAULT 0 CHECK (untouched IN (0, 1));
