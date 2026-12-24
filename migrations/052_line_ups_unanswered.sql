-- Migration 052: readings of the line-ups in which a contract search failed.
--
-- `unanswered` counts the stocks bought by both insiders and House members whose
-- contract search failed while no earlier contract was known. They are missing from
-- `items` without anyone knowing whether they belong there, so the fetcher does not
-- count such a reading as recent and reads again at its next chance. 0 is a complete
-- reading; rows from before this migration count as complete.
ALTER TABLE stock_line_ups ADD COLUMN unanswered INTEGER NOT NULL DEFAULT 0;
