-- Migration 053: which wording rules a trade's cached "AI take" was written under.
--
-- The take of a trade opened by one event (a director's purchase, a news surprise)
-- was written without being told about the event, so it named another cause. The app
-- writes such a take again when its version is missing or old
-- (`RATIONALE_VERSION` in `src-tauri/src/commands/trading.rs`). NULL: written before
-- this migration.
ALTER TABLE paper_trades ADD COLUMN ai_rationale_version INTEGER;
