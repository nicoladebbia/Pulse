use anyhow::Result;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

/// Alpaca paper trading integration.
/// API: https://paper-api.alpaca.markets/v2
/// Free paper trading, real-time simulation.
/// Env vars: ALPACA_API_KEY, ALPACA_SECRET_KEY
const PAPER_BASE_URL: &str = "https://paper-api.alpaca.markets/v2";

// ---------------------------------------------------------------------------
// Alpaca API types
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct AlpacaAccount {
    pub id: String,
    pub account_number: String,
    pub equity: String,
    pub cash: String,
    pub buying_power: String,
    pub portfolio_value: String,
    pub status: String,
}

#[derive(Debug, Deserialize)]
pub struct AlpacaPosition {
    pub symbol: String,
    pub qty: String,
    pub avg_entry_price: String,
    pub current_price: String,
    pub market_value: String,
    pub unrealized_pl: String,
    pub unrealized_plpc: String,
    pub side: String,
}

#[derive(Debug, Deserialize)]
pub struct AlpacaOrder {
    pub id: String,
    pub symbol: String,
    pub qty: Option<String>,
    pub filled_qty: Option<String>,
    pub filled_avg_price: Option<String>,
    pub side: String,
    pub status: String,
    pub created_at: String,
}

// ---------------------------------------------------------------------------
// Public API types (for frontend)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Portfolio {
    pub equity: f64,
    pub cash: f64,
    pub buying_power: f64,
    pub portfolio_value: f64,
    pub positions: Vec<Position>,
    pub open_trades: Vec<PaperTrade>,
    pub closed_trades: Vec<PaperTrade>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Position {
    pub symbol: String,
    pub qty: f64,
    pub avg_entry_price: f64,
    pub current_price: f64,
    pub market_value: f64,
    pub unrealized_pl: f64,
    pub unrealized_pl_pct: f64,
    pub side: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PaperTrade {
    pub id: i64,
    pub entity_id: i64,
    pub ticker: String,
    pub direction: String,
    pub entry_price: f64,
    pub entry_date: String,
    pub exit_price: Option<f64>,
    pub exit_date: Option<String>,
    pub position_size: f64,
    pub confidence: f64,
    pub signal_profile: String,
    pub status: String,
    pub pnl: Option<f64>,
    pub pnl_pct: Option<f64>,
    pub trade_journal: Option<String>,
    /// The live sell-stop's price at Alpaca, while one is held.
    #[serde(default)]
    pub broker_stop_price: Option<f64>,
    #[serde(default)]
    pub exit_reason: Option<String>,
    /// The event that opened it (`explain::event_line`); None for a convergence or manual trade.
    #[serde(default)]
    pub entry_event: Option<String>,
}

/// `PaperTrade::entry_event` from a row whose `direction`, `entry_trigger` and `entry_context`
/// are at these columns.
pub fn entry_event(row: &rusqlite::Row, direction: usize, trigger: usize, context: usize) -> rusqlite::Result<Option<String>> {
    let trigger: Option<String> = row.get(trigger)?;
    let context: Option<String> = row.get(context)?;
    Ok(pulse_snapshot::explain::event_line(
        trigger.as_deref().unwrap_or("convergence"),
        &row.get::<_, String>(direction)?,
        context.as_deref(),
    ))
}

// ---------------------------------------------------------------------------
// Alpaca API client
// ---------------------------------------------------------------------------

fn get_credentials() -> Result<(String, String)> {
    let key = std::env::var("ALPACA_API_KEY")
        .map_err(|_| anyhow::anyhow!("ALPACA_API_KEY not set"))?;
    let secret = std::env::var("ALPACA_SECRET_KEY")
        .map_err(|_| anyhow::anyhow!("ALPACA_SECRET_KEY not set"))?;
    Ok((key, secret))
}

fn build_client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .connect_timeout(std::time::Duration::from_secs(10))
        .build()?)
}

/// Get Alpaca paper trading account info.
pub async fn get_account() -> Result<AlpacaAccount> {
    let (key, secret) = get_credentials()?;
    let client = build_client()?;

    let resp = client
        .get(format!("{}/account", PAPER_BASE_URL))
        .header("APCA-API-KEY-ID", &key)
        .header("APCA-API-SECRET-KEY", &secret)
        .send()
        .await?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        anyhow::bail!("Alpaca account API returned {}: {}", status, body);
    }

    Ok(resp.json().await?)
}

/// Get all open positions from Alpaca.
pub async fn get_positions() -> Result<Vec<AlpacaPosition>> {
    let (key, secret) = get_credentials()?;
    let client = build_client()?;

    let resp = client
        .get(format!("{}/positions", PAPER_BASE_URL))
        .header("APCA-API-KEY-ID", &key)
        .header("APCA-API-SECRET-KEY", &secret)
        .send()
        .await?;

    if !resp.status().is_success() {
        anyhow::bail!("Alpaca positions API returned {}", resp.status());
    }

    Ok(resp.json().await?)
}

/// Place a market order on Alpaca paper trading.
///
/// `client_order_id` makes the order idempotent: Alpaca rejects a second order
/// with the same id (HTTP 422), so a double-clicked Buy or Close can't place
/// two orders — for a sell, a second order could open a short.
pub async fn place_order(
    symbol: &str,
    qty: f64,
    side: &str, // "buy" or "sell"
    client_order_id: &str,
) -> Result<AlpacaOrder> {
    let (key, secret) = get_credentials()?;
    let client = build_client()?;

    let body = serde_json::json!({
        "symbol": symbol,
        "qty": qty.to_string(),
        "side": side,
        "type": "market",
        "time_in_force": "day",
        "client_order_id": client_order_id,
    });

    let resp = client
        .post(format!("{}/orders", PAPER_BASE_URL))
        .header("APCA-API-KEY-ID", &key)
        .header("APCA-API-SECRET-KEY", &secret)
        .json(&body)
        .send()
        .await?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if status.as_u16() == 422 && body.contains("client_order_id") {
            anyhow::bail!("An order for {} was already sent — check Alpaca before trying again", symbol);
        }
        anyhow::bail!("Alpaca order API returned {}: {}", status, body);
    }

    Ok(resp.json().await?)
}

/// Re-read an order by id.
pub async fn get_order(order_id: &str) -> Result<AlpacaOrder> {
    let (key, secret) = get_credentials()?;
    let client = build_client()?;
    let resp = client
        .get(format!("{}/orders/{}", PAPER_BASE_URL, order_id))
        .header("APCA-API-KEY-ID", &key)
        .header("APCA-API-SECRET-KEY", &secret)
        .send()
        .await?;
    if !resp.status().is_success() {
        anyhow::bail!("Alpaca order lookup returned {}", resp.status());
    }
    Ok(resp.json().await?)
}

/// True once Alpaca will not change the order any more.
pub fn order_is_final(status: &str) -> bool {
    matches!(status, "filled" | "canceled" | "expired" | "rejected" | "done_for_day")
}

/// A market order placed while the market is open usually fills within a
/// second or two. Poll briefly so the trade records the real fill price; an
/// order still open after that (e.g. market closed) is returned as-is.
pub async fn wait_for_fill(order: AlpacaOrder) -> AlpacaOrder {
    let mut order = order;
    for _ in 0..6 {
        if order_is_final(&order.status) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        match get_order(&order.id).await {
            Ok(o) => order = o,
            Err(_) => break,
        }
    }
    order
}

/// Fill price once the order is completely filled. A partial fill also carries
/// an average price, but treating it as done would book the whole position
/// while the rest is still working; it stays pending for the fetcher to settle.
pub fn fill_price(order: &AlpacaOrder) -> Option<f64> {
    if order.status != "filled" {
        return None;
    }
    order.filled_avg_price.as_deref().and_then(|p| p.parse().ok()).filter(|p: &f64| *p > 0.0)
}

/// Client order id for a manual buy: one per ticker per day.
pub fn manual_buy_order_id(ticker: &str, day: &str) -> String {
    format!("pulse-manual-{}-{}", ticker, day.replace('-', ""))
}

/// Client order id for closing a trade: one per trade per day. A sell sent
/// after hours fills at the next open; by the next day it has filled (nothing
/// left to sell) or expired (safe to send again).
pub fn close_order_id(trade_id: i64, day: &str) -> String {
    format!("pulse-close-{}-{}", trade_id, day.replace('-', ""))
}

// ---------------------------------------------------------------------------
// Portfolio queries
// ---------------------------------------------------------------------------

/// Get trades from DB (synchronous — call before dropping lock).
pub fn get_trades_from_db(conn: &Connection, status: &str) -> Result<Vec<PaperTrade>> {
    get_trades_by_status(conn, status)
}

/// Build portfolio from pre-fetched trades + async Alpaca API calls.
/// Merges live Alpaca P&L data into DB open_trades for accurate display.
pub async fn get_portfolio_with_trades(
    mut open_trades: Vec<PaperTrade>,
    closed_trades: Vec<PaperTrade>,
) -> Result<Portfolio> {
    let account = get_account().await?;

    let alpaca_positions = get_positions().await.unwrap_or_default();
    let positions: Vec<Position> = alpaca_positions
        .iter()
        .map(|p| Position {
            symbol: p.symbol.clone(),
            qty: p.qty.parse().unwrap_or(0.0),
            avg_entry_price: p.avg_entry_price.parse().unwrap_or(0.0),
            current_price: p.current_price.parse().unwrap_or(0.0),
            market_value: p.market_value.parse().unwrap_or(0.0),
            unrealized_pl: p.unrealized_pl.parse().unwrap_or(0.0),
            unrealized_pl_pct: p.unrealized_plpc.parse().unwrap_or(0.0),
            side: p.side.clone(),
        })
        .collect();

    // Merge Alpaca live P&L into DB open_trades
    for trade in &mut open_trades {
        if let Some(pos) = alpaca_positions.iter().find(|p| p.symbol == trade.ticker) {
            let current_price = pos.current_price.parse::<f64>().unwrap_or(0.0);
            let unrealized_pl = pos.unrealized_pl.parse::<f64>().unwrap_or(0.0);
            let unrealized_pct = pos.unrealized_plpc.parse::<f64>().unwrap_or(0.0);
            if current_price > 0.0 {
                trade.pnl = Some(unrealized_pl);
                trade.pnl_pct = Some(unrealized_pct * 100.0); // Convert from decimal to %
            }
        }
    }

    Ok(Portfolio {
        equity: account.equity.parse().unwrap_or(0.0),
        cash: account.cash.parse().unwrap_or(0.0),
        buying_power: account.buying_power.parse().unwrap_or(0.0),
        portfolio_value: account.portfolio_value.parse().unwrap_or(0.0),
        positions,
        open_trades,
        closed_trades,
    })
}

/// Column list + row-mapper shared by the status queries.
const TRADE_COLUMNS: &str = "id, entity_id, ticker, direction, entry_price, entry_date, \
     exit_price, exit_date, position_size, confidence, \
     signal_profile, status, pnl, pnl_pct, trade_journal, \
     CASE WHEN stop_order_id IS NOT NULL THEN broker_stop_price END, exit_reason, \
     entry_trigger, entry_context";

fn map_trade_row(row: &rusqlite::Row) -> rusqlite::Result<PaperTrade> {
    Ok(PaperTrade {
        id: row.get(0)?,
        entity_id: row.get(1)?,
        ticker: row.get(2)?,
        direction: row.get(3)?,
        entry_price: row.get(4)?,
        entry_date: row.get(5)?,
        exit_price: row.get(6)?,
        exit_date: row.get(7)?,
        position_size: row.get(8)?,
        confidence: row.get(9)?,
        signal_profile: row.get(10)?,
        status: row.get(11)?,
        pnl: row.get(12)?,
        pnl_pct: row.get(13)?,
        trade_journal: row.get(14)?,
        broker_stop_price: row.get(15)?,
        exit_reason: row.get(16)?,
        entry_event: entry_event(row, 3, 17, 18)?,
    })
}

fn get_trades_by_status(conn: &Connection, status: &str) -> Result<Vec<PaperTrade>> {
    // SEV1: "closed" must include every terminal state, not just status='closed'. The DB
    // has 6 stopped_out rows that were silently hidden — two-thirds of the ledger. Any
    // non-open status (closed, stopped_out, expired) is a completed trade the user should
    // see. "open" and other specific statuses still match exactly. The exception is an
    // 'expired' row with no P&L: an entry order that died unfilled, or a row the 2026-09
    // ledger repair merged into the trade it duplicated (exit_reason 'merged_into_<id>').
    // Neither ever held a position, and 36 of them were crowding real trades out of the
    // 50-row window.
    let sql = if status == "closed" {
        format!(
            "SELECT {TRADE_COLUMNS} FROM paper_trades \
             WHERE status != 'open' \
               AND NOT (status = 'expired' AND pnl_pct IS NULL) \
               AND COALESCE(exit_reason, '') NOT LIKE 'merged_into%' \
             ORDER BY COALESCE(exit_date, entry_date) DESC LIMIT 50"
        )
    } else {
        format!(
            "SELECT {TRADE_COLUMNS} FROM paper_trades \
             WHERE status = ?1 ORDER BY entry_date DESC LIMIT 50"
        )
    };
    let mut stmt = conn.prepare(&sql)?;

    let trades = if status == "closed" {
        stmt.query_map([], map_trade_row)?.filter_map(|r| r.ok()).collect()
    } else {
        stmt.query_map([status], map_trade_row)?.filter_map(|r| r.ok()).collect()
    };

    Ok(trades)
}

#[cfg(test)]
mod order_tests {
    use super::*;

    #[test]
    fn order_ids_are_stable_per_ticker_day_and_per_trade() {
        assert_eq!(manual_buy_order_id("NVDA", "2026-10-05"), "pulse-manual-NVDA-20261005");
        assert_eq!(close_order_id(42, "2026-10-05"), "pulse-close-42-20261005");
    }

    #[test]
    fn partial_fills_have_no_fill_price() {
        let order = |status: &str| AlpacaOrder {
            id: "o".into(), symbol: "X".into(), qty: Some("10".into()),
            filled_qty: Some("4".into()), filled_avg_price: Some("12.5".into()),
            side: "sell".into(), status: status.into(), created_at: String::new(),
        };
        assert_eq!(fill_price(&order("filled")), Some(12.5));
        assert_eq!(fill_price(&order("partially_filled")), None);
    }

    #[test]
    fn only_terminal_statuses_are_final() {
        for s in ["filled", "canceled", "expired", "rejected", "done_for_day"] {
            assert!(order_is_final(s), "{s}");
        }
        for s in ["new", "accepted", "partially_filled", "pending_new"] {
            assert!(!order_is_final(s), "{s}");
        }
    }
}

#[cfg(test)]
mod closed_trades_tests {
    use super::get_trades_from_db;
    use rusqlite::Connection;

    #[test]
    fn rows_that_never_held_a_position_are_not_listed_as_closed_trades() {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::connection::run_migrations(&conn).unwrap();
        conn.execute_batch(
            // entity_id is set: the row mapper reads it as a plain i64 (no live row is NULL).
            "INSERT INTO entities (id, name, name_normalized, entity_type, first_seen, last_seen)
             VALUES (1, 'A', 'a', 'company', '2026-09-01', '2026-09-01');
             INSERT INTO paper_trades (id, entity_id, ticker, direction, entry_price, entry_date, position_size,
                 confidence, signal_profile, status, pnl, pnl_pct, exit_date, exit_reason) VALUES
             (1, 1, 'A', 'long', 10, '2026-09-01', 1000, 0.4, '{}', 'closed', -50, -5, '2026-09-05', 'trailing_stop'),
             (2, 1, 'A', 'long', 10, '2026-08-31', 1000, 0.4, '{}', 'expired', NULL, NULL, '2026-08-31', 'merged_into_1'),
             (3, 1, 'B', 'long', 10, '2026-09-01', 1000, 0.4, '{}', 'expired', NULL, NULL, '2026-09-01', 'entry_order_canceled'),
             (4, 1, 'C', 'long', 10, '2026-05-01', 1000, 0.4, '{}', 'expired', 20, 2, '2026-08-01', NULL),
             (5, 1, 'D', 'long', 10, '2026-09-01', 1000, 0.4, '{}', 'stopped_out', -150, -15, '2026-09-10', NULL),
             (6, 1, 'E', 'long', 10, '2026-09-20', 1000, 0.4, '{}', 'open', NULL, NULL, NULL, NULL);",
        )
        .unwrap();
        let mut ids: Vec<i64> = get_trades_from_db(&conn, "closed").unwrap().iter().map(|t| t.id).collect();
        ids.sort();
        assert_eq!(ids, vec![1, 4, 5], "an expired trade that has P&L is still a trade");
    }
}
