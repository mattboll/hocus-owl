-- Schema v16 (#102, richer-writing.md section 2.6): the signature as a
-- block under a draft's text rather than in it. 1 while the draft carries
-- its From address's signature, 0 once the user left it out of this mail
-- (and for every draft written before, whose signature is in its text).
-- Only adds.
ALTER TABLE drafts ADD COLUMN signed INTEGER NOT NULL DEFAULT 0 CHECK (signed IN (0, 1));
