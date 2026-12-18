-- Migration 051: other outlets' copies of a story on the Freedoms page.
--
-- The freedoms briefing folds repeated stories into one, like the daily
-- briefing (`crates/pulse-fetcher/src/pipeline/collapse.rs`). The articles that
-- were folded are kept here, as `story_sources` keeps the daily's: without them
-- the next days' repeat check (`dedup::load_recent_hashes`) would not know their
-- links and titles, and a folded copy would come back as a new story.
-- `story_sources` cannot hold them: it points at `stories`, which has no rows
-- for the freedoms briefing (its sector check allows the daily's sectors only).
CREATE TABLE IF NOT EXISTS freedom_story_sources (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    freedom_story_id INTEGER NOT NULL REFERENCES freedom_stories(id) ON DELETE CASCADE,
    source_name      TEXT NOT NULL,
    source_url       TEXT NOT NULL,
    article_url      TEXT NOT NULL,
    original_title   TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_freedom_story_sources_story ON freedom_story_sources(freedom_story_id);
