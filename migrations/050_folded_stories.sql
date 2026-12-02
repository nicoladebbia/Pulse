-- Migration 050: what the daily briefing keeps of the stories it folds together.
--
-- The daily briefing folds repeated stories into one (the same article twice,
-- the same AI headline, or another outlet's rewrite of the same event;
-- `crates/pulse-fetcher/src/pipeline/collapse.rs`). Entities are still
-- extracted from every folded copy, and their mentions are booked to the story
-- that stays. `outlet` keeps the folded copy's own source name on those
-- mentions, so the source-diversity count (distinct outlets per topic, read as
-- COALESCE(outlet, stories.source_name)) is what it was when each copy had a
-- row of its own. NULL means the story's own outlet: every row written before
-- this migration, and every mention of a story that was not folded.
ALTER TABLE entity_mentions ADD COLUMN outlet TEXT;

-- The folded copies' articles are kept as the kept story's extra sources
-- (story_sources rows with is_primary = 0). Their feed titles go here so the
-- next day's repeat check (`dedup::load_recent_hashes`) knows them, as it knew
-- each copy's `stories.original_title` when the copy had a row of its own.
-- NULL on every primary row (the title is the story's own).
ALTER TABLE story_sources ADD COLUMN original_title TEXT;
