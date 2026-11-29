-- Schema v15 (#110, writing.md section 4): drafts on the server. Only adds.
--
-- A version's Gmail conversation (`X-GM-THRID`), read when it is appended
-- or taken: a successor is a `\Draft` of the same conversation, looked for
-- once the base is gone. A version written elsewhere keeps its fields
-- (JSON of the draft's To, Cc, Bcc, subject and text, as read from its
-- message), which "Garder l'autre version" and the conflict sheet use.
ALTER TABLE draft_versions ADD COLUMN gm_thrid INTEGER;
ALTER TABLE draft_versions ADD COLUMN fields TEXT;
-- Why a draft waits here rather than on the server: `quota` (the server
-- is full, or the message over its `APPENDLIMIT`), `day` (300 MB uploaded
-- in 24 hours). NULL once it went.
ALTER TABLE drafts ADD COLUMN kept_here TEXT
    CHECK (kept_here IS NULL OR kept_here IN ('quota', 'day'));
-- Whether the account's drafts go on the server: NULL until a gesture
-- session said, 0 where they stay here (no `\Drafts` or `\Trash`
-- announced, no UIDPLUS or MOVE), 1 where they go.
ALTER TABLE meta ADD COLUMN server_drafts INTEGER CHECK (server_drafts IN (0, 1));
