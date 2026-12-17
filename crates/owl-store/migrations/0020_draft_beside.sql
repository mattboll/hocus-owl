-- Schema v20 (#235, writing.md section 4): the newest draft written
-- elsewhere (`messages.id`) in its conversation that a draft's base was
-- read for. A newer one makes the draft due once, so that the sender reads
-- Drafts and ours yields or the conflict is raised; 0 before any. Only
-- adds.
ALTER TABLE drafts ADD COLUMN beside_read INTEGER NOT NULL DEFAULT 0;
