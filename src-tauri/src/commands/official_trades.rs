//! Officials' disclosed trades for the Signals page, as the fetcher stored them
//! (`official_filings` and `official_trades`, migration 051;
//! `crates/pulse-fetcher/src/official_trades/`).

use chrono::NaiveDate;
use rusqlite::Connection;
use serde::Serialize;
use tauri::State;

use crate::db::DbState;

/// Reports posted within this many days are shown.
pub const WINDOW_DAYS: i64 = 90;
/// Share trades sent per report. The President's hold hundreds.
pub const SHARES_PER_REPORT: usize = 60;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OfficialTrade {
    pub ticker: String,
    pub description: String,
    /// `buy`, `sell` or `exchange`.
    pub side: String,
    /// None when a scan leaves the day open.
    pub trade_date: Option<String>,
    pub amount_low: i64,
    /// None for an "over" range.
    pub amount_high: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OfficialFiling {
    pub doc_id: String,
    pub person: String,
    pub title: String,
    pub agency: Option<String>,
    /// Day the report was made public.
    pub posted: String,
    pub url: String,
    /// `read`, `partial`, `unreadable` or `pending`.
    pub status: String,
    pub scanned: bool,
    pub lines_unread: i64,
    /// Every trade read from the report, whatever it was in.
    pub trades: i64,
    /// The ones in shares of a known listed company.
    pub share_buys: i64,
    pub share_sells: i64,
    /// Those, the largest first, at most `SHARES_PER_REPORT`.
    pub shares: Vec<OfficialTrade>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OfficialTrades {
    pub window_days: i64,
    /// Local time the source was last asked; None before the first time.
    pub checked_at: Option<String>,
    /// Newest first.
    pub filings: Vec<OfficialFiling>,
}

fn load(conn: &Connection, today: NaiveDate) -> rusqlite::Result<OfficialTrades> {
    let checked_at = conn.query_row("SELECT MAX(checked_at) FROM official_trades_state", [], |r| r.get(0))?;
    let since = (today - chrono::Duration::days(WINDOW_DAYS)).to_string();
    let mut stmt = conn.prepare(
        "SELECT f.doc_id, f.person, f.title, f.agency, f.posted, f.url, f.status, f.scanned, f.lines_unread,
                COUNT(t.line),
                COALESCE(SUM(t.ticker IS NOT NULL AND t.side = 'buy'), 0),
                COALESCE(SUM(t.ticker IS NOT NULL AND t.side = 'sell'), 0)
         FROM official_filings f LEFT JOIN official_trades t ON t.doc_id = f.doc_id
         WHERE f.posted >= ?1
         GROUP BY f.doc_id ORDER BY f.posted DESC, f.person, f.doc_id",
    )?;
    let mut filings = stmt
        .query_map([&since], |r| {
            Ok(OfficialFiling {
                doc_id: r.get(0)?,
                person: r.get(1)?,
                title: r.get(2)?,
                agency: r.get(3)?,
                posted: r.get(4)?,
                url: r.get(5)?,
                status: r.get(6)?,
                scanned: r.get(7)?,
                lines_unread: r.get(8)?,
                trades: r.get(9)?,
                share_buys: r.get(10)?,
                share_sells: r.get(11)?,
                shares: Vec::new(),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut stmt = conn.prepare(
        "SELECT ticker, description, side, trade_date, amount_low, amount_high FROM official_trades
         WHERE doc_id = ?1 AND ticker IS NOT NULL ORDER BY amount_low DESC, trade_date DESC, line LIMIT ?2",
    )?;
    for f in &mut filings {
        f.shares = stmt
            .query_map(rusqlite::params![f.doc_id, SHARES_PER_REPORT as i64], |r| {
                Ok(OfficialTrade {
                    ticker: r.get(0)?,
                    description: r.get(1)?,
                    side: r.get(2)?,
                    trade_date: r.get(3)?,
                    amount_low: r.get(4)?,
                    amount_high: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
    }
    Ok(OfficialTrades { window_days: WINDOW_DAYS, checked_at, filings })
}

/// Trades the President and the government's top officials disclosed lately.
/// Reads only the local DB.
#[tauri::command]
pub fn get_official_trades(db: State<'_, DbState>) -> Result<OfficialTrades, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    load(&conn, chrono::Local::now().date_naive()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_helpers::test_db;

    fn filing(conn: &Connection, id: &str, posted: &str, status: &str) {
        conn.execute(
            "INSERT INTO official_filings (doc_id, person, title, posted, url, status, listed_at)
             VALUES (?1, 'Doe, Jane', 'Secretary', ?2, 'https://extapps2.oge.gov/x.pdf', ?3, '2026-12-01T08:00:00')",
            [id, posted, status],
        )
        .unwrap();
    }

    fn trade(conn: &Connection, id: &str, line: i64, ticker: Option<&str>, side: &str, date: Option<&str>, low: i64) {
        conn.execute(
            "INSERT INTO official_trades (doc_id, line, description, ticker, side, trade_date, amount_low)
             VALUES (?1, ?2, 'Holding', ?3, ?4, ?5, ?6)",
            rusqlite::params![id, line, ticker, side, date, low],
        )
        .unwrap();
    }

    #[test]
    fn nothing_stored_yet() {
        let got = load(&test_db(), "2026-12-22".parse().unwrap()).unwrap();
        assert_eq!(got, OfficialTrades { window_days: WINDOW_DAYS, checked_at: None, filings: vec![] });
    }

    #[test]
    fn newest_report_first_with_its_share_trades_by_size() {
        let conn = test_db();
        filing(&conn, "old", "2026-08-01", "read");
        filing(&conn, "first", "2026-11-19", "partial");
        filing(&conn, "second", "2026-12-05", "unreadable");
        trade(&conn, "first", 1, Some("AAPL"), "sell", None, 1_001);
        trade(&conn, "first", 2, None, "buy", Some("2026-10-01"), 5_000_001);
        trade(&conn, "first", 3, Some("NVDA"), "buy", Some("2026-10-01"), 50_001);
        trade(&conn, "first", 4, Some("BGC"), "exchange", Some("2026-10-01"), 15_001);
        let got = load(&conn, "2026-12-22".parse().unwrap()).unwrap();
        assert_eq!(got.filings.iter().map(|f| f.doc_id.as_str()).collect::<Vec<_>>(), ["second", "first"]);
        // A report without a single trade read still shows, for its link.
        assert_eq!((got.filings[0].trades, got.filings[0].share_buys, got.filings[0].shares.len()), (0, 0, 0));
        let f = &got.filings[1];
        assert_eq!((f.trades, f.share_buys, f.share_sells), (4, 1, 1));
        assert_eq!(f.shares.iter().map(|t| t.ticker.as_str()).collect::<Vec<_>>(), ["NVDA", "BGC", "AAPL"]);
        assert_eq!((&f.shares[2].trade_date, f.shares[2].amount_high, &f.agency), (&None, None, &None));
    }
}
