-- Schema v21 (#237, writing.md section 4): a version the server took (its
-- APPEND answered OK, or its copy found in Drafts), whether or not it then
-- said where: its bytes count in the day's uploads from that answer on, not
-- only once the store knows its place. Only adds.
ALTER TABLE draft_versions ADD COLUMN appended INTEGER NOT NULL DEFAULT 0;
