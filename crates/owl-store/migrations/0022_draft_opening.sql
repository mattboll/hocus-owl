-- Schema v22 (#274, writing.md section 4): an empty draft is never kept.
-- What the composer's opening put in a draft (a reply's recipients,
-- subject and quote, a `mailto:` link's fields; a forward's files, marked
-- on `draft_attachments`) is kept beside what the draft holds: a draft is
-- empty when every recipient is the opening's, its subject and its text
-- are blank or still as they opened, and no file of the user's own is on
-- it. NULL where the opening is not known (an agent's draft, one the user
-- had changed before this version): only a blank field is then empty.
--
-- `at_close` is what the composer closing on the draft does: 'ends_empty'
-- (the user's: it ends when it is empty), 'stays' (an agent's, and one the
-- user asked to send or to discard: brought back, it stays whatever it
-- holds), 'ended' (its composer closed on it empty: a composer still on it
-- brings it back).
--
-- `untouched` (0019), which said the same of a draft never changed only,
-- is no longer read nor written. Its drafts are empty by the new rule:
-- their fields and their files are their opening's. A draft the user had
-- changed follows the rule from now on; one sent, or discarded by him,
-- stays if it is brought back, as before. Only adds.
ALTER TABLE drafts ADD COLUMN opening_to TEXT;
ALTER TABLE drafts ADD COLUMN opening_cc TEXT;
ALTER TABLE drafts ADD COLUMN opening_bcc TEXT;
ALTER TABLE drafts ADD COLUMN opening_subject TEXT;
ALTER TABLE drafts ADD COLUMN opening_text TEXT;
ALTER TABLE drafts ADD COLUMN at_close TEXT NOT NULL DEFAULT 'stays'
    CHECK (at_close IN ('ends_empty', 'stays', 'ended'));
ALTER TABLE draft_attachments ADD COLUMN opening INTEGER NOT NULL DEFAULT 0
    CHECK (opening IN (0, 1));

UPDATE drafts
SET opening_to = to_list, opening_cc = cc_list, opening_bcc = bcc_list,
    opening_subject = subject, opening_text = text,
    at_close = CASE WHEN state = 'discarded' THEN 'ended' ELSE 'ends_empty' END
WHERE untouched = 1;
UPDATE draft_attachments SET opening = 1
WHERE draft IN (SELECT id FROM drafts WHERE untouched = 1);
UPDATE drafts SET at_close = 'ends_empty'
WHERE untouched = 0 AND origin = 'user'
  AND state IN ('open', 'closed', 'conflict', 'gone_elsewhere');
