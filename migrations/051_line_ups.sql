-- Migration 051: stocks where three public records line up, for the briefing page.
--
-- Filled by the fetcher (`crates/pulse-fetcher/src/line_ups.rs`): a company whose
-- own insiders bought shares, whose shares a member of the US House reported
-- buying, and which signed a new federal contract, all in the same 90 days. It is
-- something to read next to the news. Nothing here is a trading signal and no
-- trading code reads these tables, which is why the House trades are kept out of
-- `stories` (the signals are computed from those).

-- One row per trade report a House member filed (the Clerk's "P" filings) that
-- was opened, so none is downloaded twice.
--   status  'read', or 'unreadable' (a scan of a paper form has no text)
CREATE TABLE IF NOT EXISTS house_filings (
    doc_id   TEXT PRIMARY KEY,
    member   TEXT NOT NULL,
    district TEXT NOT NULL DEFAULT '',
    filed    TEXT NOT NULL,
    url      TEXT NOT NULL,
    status   TEXT NOT NULL,
    read_at  TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX IF NOT EXISTS idx_house_filings_filed ON house_filings(filed);

-- The stock trades in those reports. The law asks for a range, not an amount.
--   side         'P' bought, 'S' sold (all or part), 'E' exchanged,
--                'D' taken back by the member (cancels the trade reported earlier)
--   amount_high  NULL when the report gives no upper end
CREATE TABLE IF NOT EXISTS house_trades (
    doc_id      TEXT    NOT NULL REFERENCES house_filings(doc_id) ON DELETE CASCADE,
    seq         INTEGER NOT NULL,
    ticker      TEXT    NOT NULL,
    side        TEXT    NOT NULL,
    traded      TEXT    NOT NULL,
    amount_low  REAL    NOT NULL,
    amount_high REAL,
    PRIMARY KEY (doc_id, seq)
);
CREATE INDEX IF NOT EXISTS idx_house_trades_ticker ON house_trades(ticker);

-- The line-ups found, one reading per local day (a later one replaces it). A day
-- with an empty list was read and had none. `items` is a JSON list of
-- `pulse_snapshot::line_up::LineUp`.
CREATE TABLE IF NOT EXISTS stock_line_ups (
    day     TEXT PRIMARY KEY,
    read_at TEXT NOT NULL,
    items   TEXT NOT NULL
);
