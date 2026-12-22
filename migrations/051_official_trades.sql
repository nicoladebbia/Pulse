-- Migration 051: trades disclosed by the President, the Vice President and the
-- government's top officials (OGE Form 278-T), for the Signals page.
--
-- Filled by the fetcher (`crates/pulse-fetcher/src/official_trades/`) from the
-- public list of the U.S. Office of Government Ethics. It is something to read
-- next to the signals: no score, signal or order reads these tables.
--
-- official_filings, one row per report:
--   doc_id     the document's own id in the source
--   posted     day the ethics office published it (the trades are older)
--   status     'pending'     listed, not read yet (a failed download stays here)
--              'read'        every line of the report was understood
--              'partial'     some lines were not (`lines_unread`)
--              'unreadable'  a report without usable text: only its link is shown
--   scanned    1 when the report is a paper scan, so names and days carry the
--              scanner's mistakes and lines can be missing without a trace
CREATE TABLE IF NOT EXISTS official_filings (
    doc_id       TEXT    PRIMARY KEY,
    person       TEXT    NOT NULL,
    title        TEXT    NOT NULL,
    agency       TEXT,
    posted       TEXT    NOT NULL,
    url          TEXT    NOT NULL,
    status       TEXT    NOT NULL DEFAULT 'pending',
    scanned      INTEGER NOT NULL DEFAULT 0,
    lines_unread INTEGER NOT NULL DEFAULT 0,
    attempts     INTEGER NOT NULL DEFAULT 0,
    listed_at    TEXT    NOT NULL,
    read_at      TEXT
);
CREATE INDEX IF NOT EXISTS idx_official_filings_posted ON official_filings(posted);

-- official_trades, one row per line of a report:
--   description  the holding in the words of the report
--   ticker       only when the SEC's company list proves it, otherwise NULL
--   side         'buy', 'sell' or 'exchange'
--   trade_date   NULL when a scan leaves more than one reading of the day
--   amount_low / amount_high   the range the form asks for, in dollars; the
--                exact amount is never disclosed, and `amount_high` is NULL for
--                an "over" range
CREATE TABLE IF NOT EXISTS official_trades (
    doc_id      TEXT    NOT NULL REFERENCES official_filings(doc_id),
    line        INTEGER NOT NULL,
    description TEXT    NOT NULL,
    ticker      TEXT,
    side        TEXT    NOT NULL,
    trade_date  TEXT,
    amount_low  INTEGER NOT NULL,
    amount_high INTEGER,
    PRIMARY KEY (doc_id, line)
);

-- When the list was last asked for (one row).
CREATE TABLE IF NOT EXISTS official_trades_state (
    id         INTEGER PRIMARY KEY CHECK (id = 1),
    checked_at TEXT NOT NULL
);
