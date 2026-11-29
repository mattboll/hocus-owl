-- Schema v18 (#104, richer-writing.md section 4.6): a draft's formats
-- beside its text: its lines' kinds and runs of marks, as JSON
-- (owl_compose::rich). NULL is plain text ("Texte brut"), as every draft
-- written before. Only adds.
ALTER TABLE drafts ADD COLUMN formats TEXT;
