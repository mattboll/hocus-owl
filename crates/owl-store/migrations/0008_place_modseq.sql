-- Schema v8 (#99): the MODSEQ the server gave with what the store holds of
-- a place, from a catch-up's read or the sender's answer. A catch-up never
-- writes a place's state read at a lower MODSEQ than the one the store
-- holds: its read is older than what is already there. NULL: not known
-- (a server without CONDSTORE, a place not read since). Only adds.
ALTER TABLE locations ADD COLUMN modseq INTEGER;
