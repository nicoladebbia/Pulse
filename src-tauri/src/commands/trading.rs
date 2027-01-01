use tauri::{AppHandle, State};
use crate::db::DbState;
use crate::services::paper_trading::{self, Portfolio, PaperTrade};
use crate::services::analytics::{self, PortfolioAnalytics, TradeJournal};
use crate::services::backtester::{self, BacktestConfig, BacktestResult};
use pulse_snapshot::explain::{self, TradeFacts};
use crate::services::live_prices::{self, LivePriceState, StreamStatus};
use std::sync::Arc;
use rusqlite::OptionalExtension;

/// Get full portfolio: account info + positions + trade history.
#[tauri::command]
pub async fn get_portfolio(db: State<'_, DbState>) -> Result<Portfolio, String> {
    // Get DB trades first, then drop lock before async Alpaca calls
    let (open_trades, closed_trades) = {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        let open = paper_trading::get_trades_from_db(&conn, "open").map_err(|e| e.to_string())?;
        let closed = paper_trading::get_trades_from_db(&conn, "closed").map_err(|e| e.to_string())?;
        (open, closed)
    };
    // Lock dropped — now safe to await
    let result = paper_trading::get_portfolio_with_trades(open_trades, closed_trades)
        .await
        .map_err(|e| e.to_string());
    // Log Alpaca reads (1 for account + 1 for positions, regardless of ticker count)
    if result.is_ok()
        && let Ok(conn) = db.0.lock() {
            crate::services::api_usage::log_usage(&conn, "alpaca", "paper_api", "portfolio", 2, 0).ok();
        }
    result
}

/// Plain-language "why Pulse bought it" for every open trade and the latest closed ones, keyed
/// by trade id. `live_pct` is each open ticker's return right now (in %), which the page
/// already has from the broker. Costs nothing: built from what the trade stored when opened.
#[tauri::command]
pub fn get_trade_explanations(
    db: State<'_, DbState>,
    live_pct: std::collections::HashMap<String, f64>,
) -> Result<std::collections::HashMap<i64, pulse_snapshot::explain::Explanation>, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    let mut out = std::collections::HashMap::new();
    for mut t in pulse_snapshot::explain::load_open(&conn).map_err(|e| e.to_string())? {
        t.current_pct = live_pct.get(&t.ticker.to_uppercase()).copied().filter(|p| p.is_finite());
        out.insert(t.id, pulse_snapshot::explain::explain(&t));
    }
    for t in pulse_snapshot::explain::load_closed(&conn, 200).map_err(|e| e.to_string())? {
        out.insert(t.id, pulse_snapshot::explain::explain(&t));
    }
    Ok(out)
}

/// Get paper trades by status.
#[tauri::command]
pub fn get_paper_trades(db: State<'_, DbState>, status: Option<String>) -> Result<Vec<PaperTrade>, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    let status = status.as_deref().unwrap_or("open");

    let mut stmt = conn
        .prepare(
            "SELECT id, entity_id, ticker, direction, entry_price, entry_date,
                    exit_price, exit_date, position_size, confidence,
                    signal_profile, status, pnl, pnl_pct, trade_journal
             FROM paper_trades WHERE status = ?1
             ORDER BY entry_date DESC LIMIT 50"
        )
        .map_err(|e| e.to_string())?;

    let trades: Vec<PaperTrade> = stmt
        .query_map([status], |row| {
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
                ..Default::default()
            })
        })
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .collect();

    Ok(trades)
}

/// Manually trigger a paper trade for a specific ticker.
#[tauri::command]
pub async fn execute_trade(
    db: State<'_, DbState>,
    ticker: String,
    confidence: f64,
) -> Result<Option<PaperTrade>, String> {
    // Gather DB info first, drop lock before async calls
    let (entity_id, signal_profile, current_price, already_open, open_count) = {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        // Looked up before any order exists: entity_id 0 used to break the foreign key AFTER
        // the order was live at Alpaca, leaving a position the app never recorded.
        let eid: Option<i64> = conn
            .query_row("SELECT entity_id FROM entity_tickers WHERE ticker = ?1", [&ticker], |row| row.get(0))
            .ok();
        let profile = serde_json::json!({"source": "manual", "confidence": confidence}).to_string();
        let price: f64 = conn
            .query_row("SELECT close FROM entity_prices WHERE ticker = ?1 ORDER BY date DESC LIMIT 1", [&ticker], |row| row.get(0))
            .unwrap_or(0.0);
        let already: bool = conn
            .query_row("SELECT EXISTS(SELECT 1 FROM paper_trades WHERE ticker = ?1 AND status = 'open')", [&ticker], |row| row.get(0))
            .unwrap_or(false);
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM paper_trades WHERE status = 'open'", [], |row| row.get(0))
            .unwrap_or(0);
        (eid, profile, price, already, count)
    };

    let Some(entity_id) = entity_id else {
        return Err(format!("{} is not a tracked company, so Pulse cannot record a trade in it", ticker));
    };
    if already_open {
        return Err(format!("Already have open position for {}", ticker));
    }
    if open_count >= 15 {
        return Err("Max 15 open positions reached".to_string());
    }
    // Size off Alpaca's latest trade; the stored close can be a day or more old.
    let live_price = match pulse_alpaca::credentials() {
        Some(creds) => match pulse_alpaca::client(std::time::Duration::from_secs(10)) {
            Ok(client) => pulse_alpaca::latest_price(&client, &creds, &ticker).await.ok().flatten(),
            Err(_) => None,
        },
        None => None,
    };
    let current_price = live_price.unwrap_or(current_price);
    if current_price <= 0.0 {
        return Err(format!("No price data for {}", ticker));
    }

    // Get account + place order (async, no lock held)
    let account = paper_trading::get_account().await.map_err(|e| e.to_string())?;
    let portfolio_value: f64 = account.portfolio_value.parse().unwrap_or(100_000.0);

    let position_pct = if confidence > 0.75 { 0.05 } else if confidence > 0.60 { 0.02 } else { 0.01 };
    let position_value = portfolio_value * position_pct;
    let qty = (position_value / current_price).floor().max(1.0);
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();

    let order_id = paper_trading::manual_buy_order_id(&ticker, &today);
    let order = paper_trading::place_order(&ticker, qty, "buy", &order_id).await.map_err(|e| e.to_string())?;
    let order = paper_trading::wait_for_fill(order).await;
    // Outside market hours the order comes back unfilled. Record it as pending
    // with the latest price as an estimate; the fetcher settles it by order id.
    // Written as a plain open row, the fetcher's next run found no position,
    // took that as a sale and closed it with no P&L, orphaning the shares.
    let fill_price = paper_trading::fill_price(&order);
    let filled_price = fill_price.unwrap_or(current_price);
    let order_status = if fill_price.is_some() { "filled" } else { "pending" };
    let filled_qty: Option<f64> = order.filled_qty.as_deref().and_then(|q| q.parse().ok()).filter(|q: &f64| *q > 0.0);

    // Write trade to DB (re-acquire lock)
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO paper_trades (entity_id, ticker, direction, entry_price, entry_date,
            position_size, confidence, signal_profile, alpaca_order_id, status, order_status, filled_qty)
         VALUES (?1, ?2, 'long', ?3, ?4, ?5, ?6, ?7, ?8, 'open', ?9, ?10)",
        rusqlite::params![entity_id, ticker, filled_price, today, position_value, confidence, signal_profile, order.id, order_status, filled_qty],
    ).map_err(|e| e.to_string())?;

    let trade_id = conn.last_insert_rowid();
    crate::services::api_usage::log_usage(&conn, "alpaca", "trading", "place_order", 0, 0).ok();

    Ok(Some(PaperTrade {
        id: trade_id, entity_id, ticker, direction: "long".to_string(),
        entry_price: filled_price, entry_date: today,
        exit_price: None, exit_date: None,
        position_size: position_value, confidence,
        signal_profile, status: "open".to_string(),
        pnl: None, pnl_pct: None,
        trade_journal: None,
        ..Default::default()
    }))
}

/// Manually close an open paper position. Places a full sell on Alpaca and
/// writes exit fields to the DB. Used by the Close button in the portfolio tab.
#[tauri::command]
pub async fn close_position(db: State<'_, DbState>, trade_id: i64) -> Result<PaperTrade, String> {
    // Gather trade info, drop lock before async Alpaca calls.
    let (ticker, entry_price, order_status, stop_order_id, short) = {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT ticker, entry_price, order_status, stop_order_id, COALESCE(direction, 'long') = 'short'
             FROM paper_trades WHERE id = ?1 AND status = 'open'",
            [trade_id],
            |row| Ok((
                row.get::<_, String>(0)?,
                row.get::<_, f64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, bool>(4)?,
            )),
        )
        .map_err(|_| format!("No open trade with id {}", trade_id))?
    };

    // A pending buy has no shares yet. Closing it here would mark it closed and
    // leave the shares to arrive unmanaged at the open.
    if order_status == "pending" {
        return Err(format!(
            "The buy order for {} hasn't filled yet — close it after the market opens",
            ticker
        ));
    }

    // The broker stop holds the shares: Alpaca refuses any other sell for them
    // until it is cancelled.
    if let Some(creds) = pulse_alpaca::credentials() {
        let client = pulse_alpaca::client(std::time::Duration::from_secs(15))?;
        let side = pulse_alpaca::stops::Side::protecting(short);
        let cleared = pulse_alpaca::stops::clear_stops_for(side, &client, &creds, &ticker, stop_order_id.as_deref())
            .await
            .map_err(|e| format!("Could not cancel the stop order for {ticker} first: {e}"))?;
        // It fired while being cancelled. Selling the rest here would close the
        // trade without the stop's sale; the next position check books both.
        if let Some(o) = cleared.iter().find(|o| o.sold().is_some()) {
            let (qty, price) = o.sold().unwrap_or_default();
            // Point the row at the stop that sold, so the check finds it.
            let conn = db.0.lock().map_err(|e| e.to_string())?;
            conn.execute("UPDATE paper_trades SET stop_order_id = ?1 WHERE id = ?2", rusqlite::params![o.id, trade_id])
                .map_err(|e| e.to_string())?;
            return Err(format!(
                "The stop order for {ticker} just sold {qty:.0} shares at ${price:.2} — the next position check records it and closes the rest"
            ));
        }
    }

    // Get the real held qty from Alpaca (DB stores dollar notional, not shares).
    let positions = paper_trading::get_positions().await.map_err(|e| e.to_string())?;
    let signed_qty: f64 = positions
        .iter()
        .find(|p| p.symbol == ticker)
        .and_then(|p| p.qty.parse().ok())
        .unwrap_or(0.0);
    // A short is negative at Alpaca; one held the other way is not this trade.
    let held_qty = if short { -signed_qty } else { signed_qty };

    if held_qty <= 0.0 {
        // Alpaca has no position — reconcile the DB row to closed without an order.
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        conn.execute(
            "UPDATE paper_trades SET status='closed', exit_date=?1, exit_reason='manual_not_held' WHERE id=?2",
            rusqlite::params![today, trade_id],
        ).map_err(|e| e.to_string())?;
        return Err(format!("{} not held on Alpaca — marked closed in DB", ticker));
    }

    // Place the sell. The id is fixed per trade and day, so a second click while
    // the first sell is still open is refused by Alpaca instead of selling again.
    let day = chrono::Local::now().format("%Y-%m-%d").to_string();
    let side = if short { "buy" } else { "sell" };
    let order = paper_trading::place_order(&ticker, held_qty, side, &paper_trading::close_order_id(trade_id, &day))
        .await
        .map_err(|e| e.to_string())?;
    let order = paper_trading::wait_for_fill(order).await;
    let exit_price = paper_trading::fill_price(&order).unwrap_or(0.0);
    let now = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();

    // If we didn't get a fill price back synchronously, don't fabricate one;
    // the order is live and the next pipeline run will reconcile it.
    if exit_price <= 0.0 {
        return Err(format!(
            "Sell order {} placed for {} but not yet filled — it will reconcile on the next run",
            order.id, ticker
        ));
    }

    let sign = if short { -1.0 } else { 1.0 };
    let pnl = sign * (exit_price - entry_price) * held_qty;

    // On top of realized_pnl: a half-closed trade has already booked that half.
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    // The percentage of the WHOLE trade (all booked legs over what it held at cost), as the
    // fetcher's exits store it; the last leg's own figure only when the earlier legs are unknown.
    // Read before the UPDATE below adds this leg to realized_pnl.
    let pnl_pct = pulse_snapshot::ledger::whole_trade_pnl_pct(&conn, trade_id, entry_price, held_qty, pnl)
        .unwrap_or(sign * ((exit_price - entry_price) / entry_price) * 100.0);
    conn.execute(
        "UPDATE paper_trades SET status='closed', exit_price=?1, exit_date=?2,
            pnl=COALESCE(realized_pnl, 0) + ?3, realized_pnl=COALESCE(realized_pnl, 0) + ?3,
            pnl_pct=?4, exit_reason='manual'
         WHERE id=?5",
        rusqlite::params![exit_price, now, pnl, pnl_pct, trade_id],
    ).map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO trade_events (trade_id, at, kind, price, qty, reason, detail) VALUES (?1, ?2, 'close', ?3, ?4, 'manual', NULL)",
        rusqlite::params![trade_id, now, exit_price, held_qty],
    ).ok();
    crate::services::api_usage::log_usage(&conn, "alpaca", "trading", "close_position", 0, 0).ok();

    paper_trading::get_trades_from_db(&conn, "closed")
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|t| t.id == trade_id)
        .ok_or_else(|| "Closed but could not re-read trade".to_string())
}

/// Get portfolio analytics: win rate, Sharpe, attribution, etc.
#[tauri::command]
pub fn get_portfolio_analytics(db: State<'_, DbState>) -> Result<PortfolioAnalytics, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    analytics::compute_analytics(&conn)
}

/// What each closed trade's price did while open and after the exit, and a
/// scorecard per exit reason: was closing or holding better.
#[tauri::command]
pub fn get_exit_review(db: State<'_, DbState>) -> Result<crate::services::exit_review::ExitReview, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    crate::services::exit_review::compute_exit_review(&conn)
}

/// Get or generate a trade journal for a specific trade.
#[tauri::command]
pub fn get_trade_journal(db: State<'_, DbState>, trade_id: i64) -> Result<TradeJournal, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    analytics::get_or_generate_journal(&conn, trade_id)
}

/// A finished backtest plus what holding the S&P 500 over the same days would
/// have done with the same starting money.
/// The go-live checklist: has the paper bot earned real money? Read-only; it never changes
/// anything, and nothing in Pulse switches to real money by itself.
#[tauri::command]
pub fn get_go_live_gate(db: State<'_, DbState>) -> Result<crate::services::go_live::GateReport, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    let input = crate::services::go_live::load(&conn).map_err(|e| e.to_string())?;
    Ok(crate::services::go_live::evaluate(&input))
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct BacktestRun {
    pub result: BacktestResult,
    /// SPY held from the first day, one point per equity-curve date. Empty when
    /// SPY prices could not be fetched (see `spy_error`).
    pub spy_curve: Vec<backtester::EquityPoint>,
    pub spy_return_pct: Option<f64>,
    pub spy_error: Option<String>,
}

/// SPY buy-and-hold on the dates of `curve`, scaled to `starting_equity`. Each
/// date uses the latest bar on or before it. The backtester enters at the signal
/// day's close, so the first point carries no day-one P&L and SPY's base is that
/// same day's close. Dates before the first bar are left out so the line never
/// starts from a made-up price.
pub fn spy_curve(
    bars: &[pulse_alpaca::DailyBar],
    curve: &[backtester::EquityPoint],
    starting_equity: f64,
) -> Vec<backtester::EquityPoint> {
    let first = curve.iter().find_map(|p| {
        let i = bars.partition_point(|b| b.date.as_str() <= p.date.as_str());
        (i > 0).then(|| bars[i - 1].close)
    });
    let Some(base) = first.filter(|b| *b > 0.0 && b.is_finite()) else { return Vec::new() };
    curve
        .iter()
        .filter_map(|p| {
            let i = bars.partition_point(|b| b.date.as_str() <= p.date.as_str());
            let close = bars.get(i.checked_sub(1)?)?.close;
            (close > 0.0 && close.is_finite())
                .then(|| backtester::EquityPoint { date: p.date.clone(), value: starting_equity * close / base })
        })
        .collect()
}

/// Run a backtest against historical cross-signals. Runs on its own connection
/// off the UI thread: a multi-month walk would otherwise hold the database lock
/// and freeze every other command. The result is saved to `backtest_results`.
#[tauri::command]
pub async fn run_backtest(db_path: State<'_, crate::db::DbPath>, config: BacktestConfig) -> Result<BacktestRun, String> {
    let path = db_path.0.clone();
    let cfg = config.clone();
    let result = tokio::task::spawn_blocking(move || -> Result<BacktestResult, String> {
        let conn = rusqlite::Connection::open(&path).map_err(|e| e.to_string())?;
        conn.busy_timeout(std::time::Duration::from_secs(30)).map_err(|e| e.to_string())?;
        backtester::run_backtest(&conn, cfg)
    })
    .await
    .map_err(|e| format!("backtest task failed: {e}"))??;

    let (spy, spy_return_pct, spy_error) = match (result.equity_curve.first(), result.equity_curve.last()) {
        (Some(first), Some(_)) => match spy_bars_since(&first.date).await {
            Ok(bars) => {
                let curve = spy_curve(&bars, &result.equity_curve, result.starting_equity);
                let ret = match (curve.first(), curve.last()) {
                    (Some(a), Some(b)) if a.value > 0.0 => Some((b.value / a.value - 1.0) * 100.0),
                    _ => None,
                };
                (curve, ret, None)
            }
            Err(e) => (Vec::new(), None, Some(e)),
        },
        _ => (Vec::new(), None, None),
    };
    Ok(BacktestRun { result, spy_curve: spy, spy_return_pct, spy_error })
}

async fn spy_bars_since(start: &str) -> Result<Vec<pulse_alpaca::DailyBar>, String> {
    let creds = pulse_alpaca::credentials().ok_or("Alpaca keys are not set")?;
    let client = pulse_alpaca::client(std::time::Duration::from_secs(15))?;
    let from = chrono::NaiveDate::parse_from_str(start, "%Y-%m-%d")
        .map(|d| (d - chrono::Duration::days(7)).to_string())
        .unwrap_or_else(|_| start.to_string());
    crate::services::benchmark::spy_bars(&client, &creds, &from).await
}

/// What history a backtest can use: the first day with a convergence signal
/// and the last day with prices.
#[derive(Debug, Clone, serde::Serialize)]
pub struct BacktestRange {
    pub first_signal_date: Option<String>,
    pub last_price_date: Option<String>,
    pub price_days: i64,
}

#[tauri::command]
pub fn get_backtest_range(db: State<'_, DbState>) -> Result<BacktestRange, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    let first_signal_date: Option<String> = conn
        .query_row("SELECT MIN(date(computed_at)) FROM cross_signals WHERE convergence_detected = 1", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let (last_price_date, price_days): (Option<String>, i64) = conn
        .query_row("SELECT MAX(date), COUNT(DISTINCT date) FROM entity_prices", [], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(|e| e.to_string())?;
    Ok(BacktestRange { first_signal_date, last_price_date, price_days })
}

/// Get past backtest results.
#[tauri::command]
pub fn get_backtest_history(db: State<'_, DbState>) -> Result<Vec<BacktestResult>, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    backtester::get_backtest_history(&conn, 10)
}


/// Daily auto-backtest. Triggered on app startup; runs at most once per day.
///
/// Gates:
/// - Requires at least 90 days of cross_signals data (the day-90 threshold the
///   user agreed to — fewer days produces statistical noise)
/// - Skips if a backtest_results row already exists for today
///
/// Uses an expanding window: every day it runs, it tests on ALL data from the
/// first cross_signals row to today. So day 91 has 91 days, day 92 has 92, etc.
///
/// The entry side mirrors the production trading path (compound score > 0.3,
/// 5% position sizing). The EXIT side does not, and cannot: the simulator only
/// knows fixed percentages, while the live engine exits on a 3x ATR trailing
/// stop from the high-water mark and closes half the position at a 3x ATR
/// profit target. Neither is expressible here. Read this report as "did the
/// entry signal pick names that moved", not "this is what the auto-trader
/// would have returned".
#[derive(Debug, Clone, serde::Serialize)]
pub struct AutoBacktestStatus {
    pub ran_today: bool,
    pub days_of_data: i64,
    pub threshold_days: i64,
    pub last_result: Option<BacktestResult>,
    pub message: String,
}

// `async` makes Tauri run this off the main thread: a full backtest used to freeze the window
// on the first launch of each day.
#[tauri::command(async)]
pub fn auto_backtest_if_due(db: State<'_, DbState>) -> Result<AutoBacktestStatus, String> {
    const THRESHOLD_DAYS: i64 = 90;

    let conn = db.0.lock().map_err(|e| e.to_string())?;

    // How many distinct days of cross_signals do we have?
    let (min_date, max_date, days_of_data): (Option<String>, Option<String>, i64) = conn
        .query_row(
            "SELECT MIN(date(computed_at)), MAX(date(computed_at)), COUNT(DISTINCT date(computed_at))
             FROM cross_signals WHERE ticker IS NOT NULL",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap_or((None, None, 0));

    // Already ran today?
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let ran_today: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM backtest_results WHERE date(created_at) = ?1)",
            [&today],
            |row| row.get(0),
        )
        .unwrap_or(false);

    let last_result: Option<BacktestResult> = backtester::get_backtest_history(&conn, 1)
        .ok()
        .and_then(|mut h| h.pop());

    if days_of_data < THRESHOLD_DAYS {
        return Ok(AutoBacktestStatus {
            ran_today: false,
            days_of_data,
            threshold_days: THRESHOLD_DAYS,
            last_result,
            message: format!(
                "Auto-backtest waiting: {} of {} days of data collected ({} days remaining).",
                days_of_data, THRESHOLD_DAYS, THRESHOLD_DAYS - days_of_data
            ),
        });
    }

    if ran_today {
        return Ok(AutoBacktestStatus {
            ran_today: true,
            days_of_data,
            threshold_days: THRESHOLD_DAYS,
            last_result,
            message: "Already ran today.".to_string(),
        });
    }

    // Build expanding-window config covering all available data.
    let start_date = min_date.unwrap_or_else(|| {
        // Fall back to "90 days ago" if for some reason min_date is null.
        chrono::Local::now()
            .date_naive()
            .checked_sub_days(chrono::Days::new(THRESHOLD_DAYS as u64))
            .map(|d| d.format("%Y-%m-%d").to_string())
            .unwrap_or_else(|| today.clone())
    });
    let end_date = max_date.unwrap_or_else(|| today.clone());

    let config = backtester::BacktestConfig {
        start_date,
        end_date,
        min_score: 0.30,        // matches auto_trade_on_convergence threshold
        // -10% and +15% are an APPROXIMATION of a two-part exit the simulator
        // cannot express, not a match to any live constant. Live, the binding
        // exit is a 3x ATR trailing stop off the high-water mark; the -15% hard
        // stop is only the floor beneath it, and for most tickers the trail
        // fires well before -15% ever prints. -10% sits closer to where the
        // trail actually bites than the floor would, so it stays. The +15%
        // take-profit stands in for the 50%-of-position close at the 3x ATR
        // profit target — the simulator has no partial exits, so it closes all.
        stop_loss_pct: -10.0,
        take_profit_pct: 15.0,
        // The live engine has NO calendar expiry — the 90-day hard expiry this
        // used to cite was deleted from position_management on 2026-07-15. 90
        // is kept because max_hold_days also extends the price window the walk
        // loads (start_date .. end_date + max_hold_days), so it must stay large
        // enough to let late trades resolve. Positions it force-closes at the
        // limit are counted separately from genuine strategy exits.
        max_hold_days: 90,
        max_positions: 10,
        position_size_pct: 5.0, // matches the high-score tier in position_sizing
        exit_model: backtester::ExitModel::FixedPct,
        use_live_tiers: false,
        risk_sizing: None,
    };

    let result = backtester::run_backtest(&conn, config)
        .map_err(|e| format!("auto-backtest failed: {}", e))?;

    // Say what the hit rate is a hit rate OF. It is computed over closed exits
    // only, and on this data most of the walk's positions are still open when
    // the price history runs out — a bare "36% hit rate" invites reading it as a
    // verdict on a much larger sample than it is.
    let still_open = if result.open_at_end > 0 {
        format!(" ({} still open at data end)", result.open_at_end)
    } else {
        String::new()
    };
    // And say which names it could see at all. A ticker with no price bar on a
    // day it signalled is invisible to the walk, so the result covers only part
    // of the signal's universe — the live trader prices off Alpaca and has no
    // such gap, which makes this a limit of the measurement, not of the strategy.
    let coverage = if result.tickers_tradable < result.tickers_signalled {
        format!(
            ". Covers {} of {} signalled tickers — the rest had no price bar on a day they signalled",
            result.tickers_tradable, result.tickers_signalled
        )
    } else {
        String::new()
    };
    let summary = format!(
        "Auto-backtest ran: {} closed trades{}, {:.1}% hit rate, {:+.2}% return, Sharpe {:.2}, max DD {:.1}%{}",
        result.trades_taken,
        still_open,
        result.hit_rate,
        result.total_return_pct,
        result.sharpe_ratio,
        result.max_drawdown_pct,
        coverage,
    );

    Ok(AutoBacktestStatus {
        ran_today: true,
        days_of_data,
        threshold_days: THRESHOLD_DAYS,
        last_result: Some(result),
        message: summary,
    })
}

/// Read-only kill-switch state. The auto-trader is disabled by default; the UI
/// uses this to display a banner so the user can see at a glance whether
/// trading automation is on.
#[derive(Debug, Clone, serde::Serialize)]
pub struct AutoTradeStatus {
    pub enabled: bool,
    pub reason: String,
}

#[tauri::command]
pub fn get_auto_trade_status() -> Result<AutoTradeStatus, String> {
    let enabled = std::env::var("AUTO_TRADE_ENABLED")
        .map(|v| v.eq_ignore_ascii_case("true") || v == "1")
        .unwrap_or(false);
    let reason = if enabled {
        "AUTO_TRADE_ENABLED=true — auto-trader will place orders on convergence signals.".to_string()
    } else {
        "Auto-trader is OFF (default). Set AUTO_TRADE_ENABLED=true in .env to re-enable, but only after the daily auto-backtest shows a durable edge.".to_string()
    };
    Ok(AutoTradeStatus { enabled, reason })
}

/// Bars older than this are not evidence about today's volatility. Must match
/// `position_management::ATR_MAX_STALENESS_DAYS` — see the rationale there.
const ATR_MAX_STALENESS_DAYS: i64 = 45;

/// Mirror of pulse-fetcher's `position_management::compute_atr` — SMA of true
/// ranges over `period` days from entity_prices. The fetcher crate is a binary
/// and cannot be imported from here, so this copy must be kept in sync with
/// crates/pulse-fetcher/src/position_management.rs.
///
/// This copy only *describes* the exit plan in the UI; the fetcher's copy makes
/// the decision. They must agree exactly, or the Portfolio screen shows a
/// trailing stop the engine will not act on.
fn compute_atr(conn: &rusqlite::Connection, ticker: &str, period: usize) -> f64 {
    let cutoff = (chrono::Local::now() - chrono::Duration::days(ATR_MAX_STALENESS_DAYS))
        .format("%Y-%m-%d")
        .to_string();

    let mut stmt = match conn.prepare(
        "SELECT high, low, close FROM entity_prices
         WHERE ticker = ?1 AND date >= ?2 AND high IS NOT NULL AND low IS NOT NULL
         ORDER BY date DESC LIMIT ?3",
    ) {
        Ok(s) => s,
        Err(_) => return 0.0,
    };

    let candles: Vec<(f64, f64, f64)> = stmt
        .query_map(rusqlite::params![ticker, cutoff, period + 1], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .ok()
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default();

    if candles.len() < period / 2 + 1 {
        return 0.0;
    }

    let candles: Vec<_> = candles.into_iter().rev().collect();
    let mut true_ranges = Vec::with_capacity(candles.len() - 1);
    for i in 1..candles.len() {
        let (high, low, _) = candles[i];
        let prev_close = candles[i - 1].2;
        let tr = (high - low)
            .max((high - prev_close).abs())
            .max((low - prev_close).abs());
        true_ranges.push(tr);
    }
    if true_ranges.is_empty() {
        return 0.0;
    }
    true_ranges.iter().sum::<f64>() / true_ranges.len() as f64
}

/// Trading-day limits, mirroring pulse-fetcher's `event_signals::max_hold_days`
/// and `position_management::DECAY_MIN_HELD_DAYS`.
const DECAY_MIN_HELD_DAYS: i64 = 5;

fn max_hold_trading_days(trigger: &str) -> i64 {
    match trigger {
        "news_surprise" => 5,
        "insider_cluster" => 20,
        _ => 60,
    }
}

/// Stop distances by trigger, mirroring `position_management::ExitRules`:
/// (ATR multiple, hard stop, stop without ATR, half closed at 3x ATR).
fn exit_rules(trigger: &str) -> (f64, f64, f64, bool) {
    match trigger {
        "insider_director_buy" => (6.0, 0.30, 0.20, false),
        _ => (3.0, 0.15, 0.10, true),
    }
}

/// Weekdays after `from` up to and including `to` (holidays ignored, as in the fetcher).
fn weekdays_between(from: chrono::NaiveDate, to: chrono::NaiveDate) -> i64 {
    use chrono::Datelike;
    let mut d = from;
    let mut n = 0;
    while d < to {
        d = d.succ_opt().unwrap_or(to);
        if d.weekday().number_from_monday() <= 5 {
            n += 1;
        }
    }
    n
}

/// The weekday `n` trading days after `from`.
fn add_weekdays(from: chrono::NaiveDate, n: i64) -> chrono::NaiveDate {
    use chrono::Datelike;
    let mut d = from;
    let mut left = n;
    while left > 0 {
        let Some(next) = d.succ_opt() else { break };
        d = next;
        if d.weekday().number_from_monday() <= 5 {
            left -= 1;
        }
    }
    d
}

/// Days between entry_date and today, tolerating both date and datetime strings.
fn detail_days_held(entry_date: &str, today: &str) -> Option<i64> {
    let entry_str = entry_date.split('T').next().unwrap_or(entry_date);
    let today_str = today.split('T').next().unwrap_or(today);
    let entry = chrono::NaiveDate::parse_from_str(entry_str, "%Y-%m-%d").ok()?;
    let now = chrono::NaiveDate::parse_from_str(today_str, "%Y-%m-%d").ok()?;
    Some((now - entry).num_days())
}

/// A cross_signals row snapshot for the trade detail page.
#[derive(Debug, Clone, serde::Serialize)]
pub struct TradeSignalSnapshot {
    pub computed_at: Option<String>,
    pub compound_score: f64,
    pub insider: f64,
    pub institutional: f64,
    pub news: f64,
    pub government: f64,
    pub search: f64,
    pub patent: f64,
    pub supply_chain: f64,
    pub political: f64,
    pub source_diversity: i64,
    pub convergence_detected: bool,
}

/// The live exit plan for an open trade — every level the exit engine
/// (pulse-fetcher Phase 13.6) will act on, mirrored read-only.
#[derive(Debug, Clone, serde::Serialize)]
pub struct TradeExitPlan {
    pub current_price: f64,
    pub price_date: Option<String>,
    pub hard_stop_price: f64,
    pub fixed_stop_price: f64,
    pub no_atr_fallback: bool,
    pub atr: f64,
    pub atr_mult: f64,
    pub high_water_mark: Option<f64>,
    pub stored_trailing_stop: Option<f64>,
    pub live_trailing_stop: Option<f64>,
    pub profit_target_price: Option<f64>,
    pub half_closed_at: Option<String>,
    pub days_held: i64,
    pub max_hold_date: Option<String>,
    pub days_remaining: Option<i64>,
    /// Signal decay can close this trade at all (convergence longs only).
    pub decay_applies: bool,
    /// Trading days left before signal decay may fire (0 once allowed).
    pub decay_wait_days: i64,
    pub decay_original_score: f64,
    pub decay_current_score: f64,
    pub decay_threshold: f64,
    pub decay_triggered: bool,
}

/// How the position size was derived (auto-trade sizing formula).
#[derive(Debug, Clone, serde::Serialize)]
pub struct TradeSizing {
    pub score: f64,
    pub tier_pct: f64,
    pub notional: f64,
    pub entry_floor: f64,
    pub entry_cap: f64,
    pub clamped: bool,
    /// The account figure the tier percentage was applied to, back-derived from
    /// the notional. Deliberately not named for a specific figure: entries up to
    /// 2026-08-17 were sized off buying power, later ones off portfolio value
    /// (see `position_sizing::entry_notional`), and a row does not record which.
    /// All 11 trades in the live DB predate the change.
    pub implied_sizing_base: Option<f64>,
    pub scale_in_count: i64,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct TradeDetail {
    pub trade: PaperTrade,
    pub entity_name: Option<String>,
    pub created_at: Option<String>,
    pub alpaca_order_id: Option<String>,
    pub entry_signals: Option<TradeSignalSnapshot>,
    pub current_signals: Option<TradeSignalSnapshot>,
    pub exit_plan: Option<TradeExitPlan>,
    pub sizing: TradeSizing,
}

fn signal_snapshot(
    conn: &rusqlite::Connection,
    ticker: &str,
    at_or_before: Option<&str>,
) -> Option<TradeSignalSnapshot> {
    let sql = if at_or_before.is_some() {
        "SELECT computed_at, compound_score, insider_signal, institutional_flow,
                news_momentum, government_signal, search_trend, patent_signal,
                supply_chain, political_signal, source_diversity, convergence_detected
         FROM cross_signals WHERE ticker = ?1 AND date(computed_at) <= date(?2)
         ORDER BY computed_at DESC LIMIT 1"
    } else {
        "SELECT computed_at, compound_score, insider_signal, institutional_flow,
                news_momentum, government_signal, search_trend, patent_signal,
                supply_chain, political_signal, source_diversity, convergence_detected
         FROM cross_signals WHERE ticker = ?1
         ORDER BY computed_at DESC LIMIT 1"
    };
    let mut stmt = conn.prepare(sql).ok()?;
    let map = |row: &rusqlite::Row| -> rusqlite::Result<TradeSignalSnapshot> {
        Ok(TradeSignalSnapshot {
            computed_at: row.get(0).ok(),
            compound_score: row.get::<_, f64>(1).unwrap_or(0.0),
            insider: row.get::<_, f64>(2).unwrap_or(0.0),
            institutional: row.get::<_, f64>(3).unwrap_or(0.0),
            news: row.get::<_, f64>(4).unwrap_or(0.0),
            government: row.get::<_, f64>(5).unwrap_or(0.0),
            search: row.get::<_, f64>(6).unwrap_or(0.0),
            patent: row.get::<_, f64>(7).unwrap_or(0.0),
            supply_chain: row.get::<_, f64>(8).unwrap_or(0.0),
            political: row.get::<_, f64>(9).unwrap_or(0.0),
            source_diversity: row.get::<_, i64>(10).unwrap_or(0),
            convergence_detected: row.get::<_, i32>(11).unwrap_or(0) != 0,
        })
    };
    match at_or_before {
        Some(date) => stmt.query_row(rusqlite::params![ticker, date], map).ok(),
        None => stmt.query_row([ticker], map).ok(),
    }
}

/// Full forensics for one trade: entry provenance, the signal snapshot that
/// fired it, the sizing derivation, and the live exit plan. Read-only — the
/// exit numbers mirror pulse-fetcher's position_management constants (hard stop
/// -15%, ATR(14) trailing stop at 2.0/1.5/1.0x by age, profit target entry +
/// 3x ATR closing half at >= +10%, 90-day max hold, signal decay at
/// max(30% of original, 0.05)).
#[tauri::command]
pub fn get_trade_detail(db: State<'_, DbState>, trade_id: i64) -> Result<TradeDetail, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;

    type FullRow = (
        PaperTrade,
        Option<String>,
        Option<String>,
        Option<f64>,
        Option<f64>,
        Option<f64>,
        Option<i64>,
        Option<String>,
    );
    let (trade, created_at, alpaca_order_id, high_water_mark, stored_trailing_stop,
         original_compound_score, scale_in_count, half_closed_at): FullRow = conn
        .query_row(
            "SELECT id, entity_id, ticker, direction, entry_price, entry_date,
                    exit_price, exit_date, position_size, confidence,
                    signal_profile, status, pnl, pnl_pct, trade_journal,
                    created_at, alpaca_order_id, high_water_mark, trailing_stop,
                    original_compound_score, scale_in_count, half_closed_at,
                    CASE WHEN stop_order_id IS NOT NULL THEN broker_stop_price END, exit_reason
             FROM paper_trades WHERE id = ?1",
            [trade_id],
            |row| {
                Ok((
                    PaperTrade {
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
                        broker_stop_price: row.get(22)?,
                        exit_reason: row.get(23)?,
                    },
                    row.get(15)?,
                    row.get(16)?,
                    row.get(17)?,
                    row.get(18)?,
                    row.get(19)?,
                    row.get(20)?,
                    row.get(21)?,
                ))
            },
        )
        .map_err(|_| format!("No trade with id {}", trade_id))?;

    let entity_name: Option<String> = conn
        .query_row(
            "SELECT name FROM entities WHERE id = ?1",
            [trade.entity_id],
            |row| row.get(0),
        )
        .ok();

    let entry_signals = signal_snapshot(&conn, &trade.ticker, Some(trade.entry_date.as_str()));
    let current_signals = signal_snapshot(&conn, &trade.ticker, None);

    // Sizing derivation — mirrors position_sizing::entry_notional tiers.
    // Long-term design (2026-07-23): doubled from 1%/2%/5%, cap $10K -> $20K.
    // The tier thresholds must stay identical to position_sizing::tier_pct: this
    // copy only EXPLAINS a size on the Portfolio screen while the fetcher's copy
    // decides it, so a drift here shows the user a rationale for a number the
    // engine did not produce.
    let score = original_compound_score.unwrap_or(trade.confidence);
    // The top tier dropped from 10% to 8% for entries after 2026-10-04; older
    // trades were sized at 10% and are explained as such.
    let top_tier = if trade.entry_date.as_str() > "2026-10-05" { 0.08 } else { 0.10 };
    let tier_pct = if score > 0.6 { top_tier } else if score > 0.4 { 0.05 } else { 0.02 };
    let scale_ins = scale_in_count.unwrap_or(0);
    let clamped = (trade.position_size - 50.0).abs() < 0.01
        || (trade.position_size - 20_000.0).abs() < 0.01;
    // Scale-ins add to position_size, so back-deriving buying power from the
    // final notional is only valid for never-scaled, unclamped entries.
    let implied_sizing_base = if !clamped && scale_ins == 0 && tier_pct > 0.0 {
        Some(trade.position_size / tier_pct)
    } else {
        None
    };
    let sizing = TradeSizing {
        score,
        tier_pct,
        notional: trade.position_size,
        entry_floor: 50.0,
        entry_cap: 20_000.0,
        clamped,
        implied_sizing_base,
        scale_in_count: scale_ins,
    };

    // Exit plan — open positions only.
    let exit_plan = if trade.status == "open" {
        let (current_price, price_date): (f64, Option<String>) = conn
            .query_row(
                "SELECT close, date FROM entity_prices WHERE ticker = ?1 ORDER BY date DESC LIMIT 1",
                [&trade.ticker],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap_or((0.0, None));

        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let days = detail_days_held(&trade.entry_date, &today).unwrap_or(0);
        // Mirrors the fetcher's exits (2026-10-08): every trade has a maximum
        // hold in trading days by signal type, and signal decay applies only to
        // convergence longs held at least DECAY_MIN_HELD_DAYS trading days.
        let trigger: String = conn
            .query_row(
                "SELECT COALESCE(entry_trigger, 'convergence') FROM paper_trades WHERE id = ?1",
                [trade_id],
                |row| row.get(0),
            )
            .unwrap_or_else(|_| "convergence".to_string());
        let max_hold = max_hold_trading_days(&trigger);
        let entry_day = chrono::NaiveDate::parse_from_str(trade.entry_date.get(..10).unwrap_or(""), "%Y-%m-%d").ok();
        let today_day = chrono::Local::now().date_naive();
        let held_trading = entry_day.map(|d| weekdays_between(d, today_day)).unwrap_or(0);
        let max_hold_date = entry_day.map(|d| add_weekdays(d, max_hold).format("%Y-%m-%d").to_string());
        let days_remaining = (max_hold - held_trading).max(0);
        let decay_applies = trigger == "convergence" && trade.direction != "short";
        let decay_wait_days = (DECAY_MIN_HELD_DAYS - held_trading).max(0);
        let atr = compute_atr(&conn, &trade.ticker, 14);
        // Flat ATR multiple by trigger, no time-based tightening — mirrors position_management.rs.
        let (atr_mult, hard_stop, fixed_stop, take_half) = exit_rules(&trigger);
        // Mirror the engine: HWM is the max of the stored mark and the latest
        // price. A short (evaluate_short) keeps its low in the same column and
        // every level is mirrored above the price.
        let short = trade.direction == "short";
        let sign = if short { -1.0 } else { 1.0 };
        let stored = high_water_mark.unwrap_or(trade.entry_price);
        let hwm_eff = if short {
            if current_price > 0.0 { stored.min(trade.entry_price).min(current_price) } else { stored.min(trade.entry_price) }
        } else {
            stored.max(current_price.max(0.0))
        };
        let live_trailing_stop = if atr > 0.0 { Some(hwm_eff - sign * atr * atr_mult) } else { None };
        let profit_target_price = if atr > 0.0 && take_half { Some(trade.entry_price + sign * atr * 3.0) } else { None };

        let decay_current_score = current_signals.as_ref().map(|s| s.compound_score).unwrap_or(0.0);
        let decay_threshold = (score * 0.3).max(0.05);

        Some(TradeExitPlan {
            current_price,
            price_date,
            hard_stop_price: trade.entry_price * (1.0 - sign * hard_stop),
            fixed_stop_price: trade.entry_price * (1.0 - sign * fixed_stop),
            no_atr_fallback: atr <= 0.0,
            atr,
            atr_mult,
            high_water_mark,
            stored_trailing_stop,
            live_trailing_stop,
            profit_target_price,
            half_closed_at,
            days_held: days,
            max_hold_date,
            days_remaining: Some(days_remaining),
            decay_applies,
            decay_wait_days,
            decay_original_score: score,
            decay_current_score,
            decay_threshold,
            decay_triggered: decay_current_score < decay_threshold,
        })
    } else {
        None
    };

    Ok(TradeDetail {
        trade,
        entity_name,
        created_at,
        alpaca_order_id,
        entry_signals,
        current_signals,
        exit_plan,
        sizing,
    })
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct TradeRationale {
    pub text: String,
    pub generated_at: String,
    pub cached: bool,
}

/// `load_calibrated_weights` (pipeline.rs) hardcodes institutional_flow and
/// supply_chain to ZERO weight in the compound score that actually gates
/// entries (institutional_flow: known substring-match bug; supply_chain:
/// market-wide constant, no per-entity signal). Their raw values sit in
/// signal_profile for audit purposes but never influenced any trade decision,
/// so they're excluded here at the source — the LLM must never be handed a
/// zero-weight number and asked to narrate it as corroborating evidence.
const ZERO_WEIGHT_SIGNAL_KEYS: [&str; 2] = ["institutional", "supply_chain"];

/// The two halves of a parsed `signal_profile`: numeric `(dimension, value)`
/// pairs, and `(dimension, stale_reason)` pairs for dimensions the profile
/// marked stale.
type SignalProfileFacts = (Vec<(String, f64)>, Vec<(String, Option<String>)>);

fn parse_signal_profile_facts(profile_json: &str) -> SignalProfileFacts {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(profile_json) else {
        return (Vec::new(), Vec::new());
    };
    let Some(obj) = v.as_object() else {
        return (Vec::new(), Vec::new());
    };
    let mut signals: Vec<(String, f64)> = obj
        .iter()
        .filter(|(k, _)| k.as_str() != "stories" && !ZERO_WEIGHT_SIGNAL_KEYS.contains(&k.as_str()))
        .filter_map(|(k, val)| val.as_f64().map(|score| (k.replace('_', " "), score)))
        .filter(|(_, score)| *score > 0.05)
        .collect();
    signals.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

    let stories: Vec<(String, Option<String>)> = obj
        .get("stories")
        .and_then(|s| s.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|s| {
                    if let Some(title) = s.as_str() {
                        Some((title.to_string(), None))
                    } else {
                        let title = s.get("headline").or_else(|| s.get("title"))?.as_str()?;
                        let source = s.get("source").and_then(|v| v.as_str()).map(String::from);
                        Some((title.to_string(), source))
                    }
                })
                .take(3)
                .collect()
        })
        .unwrap_or_default();

    (signals, stories)
}

/// What the AI is given to write one trade's take, and the sentence Pulse itself ends it with.
struct RationaleRequest {
    system: &'static str,
    facts: String,
    caveat: Option<&'static str>,
}

fn rationale_request(f: &TradeFacts) -> RationaleRequest {
    let who = f.name.as_deref().filter(|_| !f.entity_unproven).unwrap_or(&f.ticker);
    let mut lines = vec![
        format!("Ticker: {}", f.ticker),
        format!(
            "Direction: {}",
            if f.direction == "short" { "short (sold short: it gains if the price falls)" } else { "long (bought)" }
        ),
        format!("Entity: {who}"),
        format!("Entry date: {}", f.entry_date.split('T').next().unwrap_or(&f.entry_date)),
        format!("Entry price: ${:.2}", f.entry_price),
        format!("Position size: ${:.0}", f.position_size),
        format!("Status: {}", f.status),
    ];
    if let Some(pct) = f.pnl_pct {
        lines.push(format!("P&L so far: {:+.1}%", pct));
    }
    // The headlines on file did not open an event trade, and the model took them for the
    // reason when it had them, so it gets the event alone.
    if let Some(reason) = explain::event_reason(f) {
        lines.push("Opened by: Pulse itself, automatically.".to_string());
        lines.push(format!("What triggered it (the only reason): {reason}"));
        return RationaleRequest {
            system: EVENT_RATIONALE_SYSTEM,
            facts: lines.join("\n"),
            caveat: Some(event_caveat(&f.entry_trigger)),
        };
    }
    let (signals, stories) = parse_signal_profile_facts(f.signal_profile.as_deref().unwrap_or("{}"));
    if signals.is_empty() {
        lines.push("Signals: Pulse's own scan opened this trade automatically, but the strength of each signal was not saved.".to_string());
    } else {
        let s = signals.iter().map(|(k, v)| format!("{} {:.0}%", k, v * 100.0)).collect::<Vec<_>>().join(", ");
        lines.push(format!("Signals that fired at entry (share of max strength): {}", s));
    }
    if stories.is_empty() && signals.is_empty() {
        lines.push("Headlines captured at entry: none saved. What set the trade off is not on file: say so and do not guess it.".to_string());
    } else if stories.is_empty() {
        lines.push("Headlines captured at entry: none — the signal came from structured filings/data, not news.".to_string());
    } else if f.entity_unproven {
        lines.push("Headlines captured at entry: left out, nothing proves they are about this company.".to_string());
    } else {
        let s = stories.iter()
            .map(|(t, src)| match src {
                Some(s) => format!("\"{}\" ({})", t, s),
                None => format!("\"{}\"", t),
            })
            .collect::<Vec<_>>().join("; ");
        lines.push(format!("Headlines captured at entry: {}", s));
    }
    RationaleRequest { system: CONVERGENCE_RATIONALE_SYSTEM, facts: lines.join("\n"), caveat: None }
}

/// The last sentence of an event trade's take, added by Pulse and not by the model: what
/// `research/event-backtest` found for that kind of trade. `clear_outdated_rationales` also
/// knows by it which saved takes were written with the trigger, so a take is written again
/// after a change here.
fn event_caveat(trigger: &str) -> &'static str {
    match trigger {
        "insider_director_buy" => "In Pulse's own backtest, buying after outside directors beat similar stocks by only about half a percent per trade, and not reliably in recent years: this is an unproven test with fake money, not investment advice.",
        "news_surprise" => "Pulse's own backtest found no edge in trading on news: this is an unproven test with fake money, not investment advice.",
        "insider_cluster" => "Pulse's own backtest found no edge in buying after several insiders did: this is an unproven test with fake money, not investment advice.",
        _ => "This kind of trade is an unproven test with fake money, not investment advice.",
    }
}

/// Forget the saved takes of event trades that were written without their trigger: they blame
/// whatever headlines were on file, or call the trade manual. Each is written again the next
/// time its trade is opened. Runs at every start; returns how many were cleared.
pub fn clear_outdated_rationales(conn: &rusqlite::Connection) -> rusqlite::Result<usize> {
    let saved: Vec<(i64, String, String)> = conn
        .prepare(
            "SELECT id, entry_trigger, ai_rationale FROM paper_trades
             WHERE ai_rationale IS NOT NULL AND entry_trigger != 'convergence'",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut cleared = 0;
    for (id, trigger, text) in saved {
        if !text.ends_with(event_caveat(&trigger)) {
            cleared += conn.execute(
                "UPDATE paper_trades SET ai_rationale = NULL, ai_rationale_at = NULL WHERE id = ?1",
                [id],
            )?;
        }
    }
    Ok(cleared)
}

/// Get (or lazily generate + cache) a plain-English rationale for why an auto-trade
/// fired. Generated ONCE per trade via Claude Haiku, grounded ONLY in the facts
/// above — no invented catalysts. Cached in `paper_trades.ai_rationale` so a
/// re-view never re-calls the API; pass `regenerate: true` to force a fresh call.
#[tauri::command]
pub async fn get_trade_rationale(
    db: State<'_, DbState>,
    trade_id: i64,
    regenerate: bool,
) -> Result<TradeRationale, String> {
    let request = {
        let conn = db.0.lock().map_err(|e| e.to_string())?;

        if !regenerate {
            let cached: Option<(String, String)> = conn
                .query_row(
                    "SELECT ai_rationale, ai_rationale_at FROM paper_trades WHERE id = ?1",
                    [trade_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .ok();
            if let Some((text, generated_at)) = cached {
                return Ok(TradeRationale { text, generated_at, cached: true });
            }
        }

        let trade = explain::load_one(&conn, trade_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("No trade with id {}", trade_id))?;
        // Placed by hand or found at the broker: there is no decision of Pulse's to explain.
        if explain::source_of(&trade).is_some() {
            return Ok(TradeRationale {
                text: explain::explain(&trade).why,
                generated_at: chrono::Utc::now().to_rfc3339(),
                cached: false,
            });
        }
        rationale_request(&trade)
    };
    // Lock dropped above — safe to await from here.

    let api_key = pulse_llm::api_key("ANTHROPIC_API_KEY")
        .map_err(|_| "ANTHROPIC_API_KEY not set. Add it to .env".to_string())?;
    let text = write_rationale(&api_key, &request).await?;
    let generated_at = chrono::Utc::now().to_rfc3339();

    {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE paper_trades SET ai_rationale = ?1, ai_rationale_at = ?2 WHERE id = ?3",
            rusqlite::params![text, generated_at, trade_id],
        )
        .map_err(|e| e.to_string())?;
        crate::services::api_usage::log_usage(
            &conn, "anthropic", crate::services::conversation::CONVERSATION_MODEL_FAST,
            "trade_rationale", (request.facts.len() / 4) as i64, (text.len() / 4) as i64,
        ).ok();
    }

    Ok(TradeRationale { text, generated_at, cached: false })
}

const CONVERGENCE_RATIONALE_SYSTEM: &str = "You explain a paper-trading system's past automated decisions to the \
    person reviewing their own portfolio. Write 3-4 plain-English sentences: \
    (1) why THIS trade fired — the specific signal categories and their strength; \
    (2) the algorithmic thesis — why the system treats that signal combination as \
    bullish in general (bearish if the facts say the trade is a short) (e.g. lobbying/political activity and government contract \
    signals are treated as leading indicators of future revenue for a small-cap; \
    news momentum signals attention/flow). Use ONLY the facts given — never invent \
    news, catalysts, financials, or company details not listed, and never claim this \
    specific company will go up. If headlines were captured, summarize what they were \
    about; if not, say plainly the signal came from structured filings/data rather \
    than news. (3) End with one blunt sentence: this strategy's historical backtest \
    showed NO measured statistical edge (overfit, failed out-of-sample) — it is \
    running live only as an unproven forward paper-test with fake money, not vetted \
    investment advice. Do not soften or omit this caveat. No markdown, no preamble, \
    no quotes around the output, no disclaimers about being an AI.";

/// For a trade opened by one event: no signal scores to go through, and the closing caveat is
/// Pulse's own (`event_caveat`).
const EVENT_RATIONALE_SYSTEM: &str = "You explain a paper-trading system's past automated decisions to the \
    person reviewing their own portfolio. This trade was opened by the system itself because of \
    one event, given in the facts. Write 2-3 plain-English sentences: (1) what triggered THIS \
    trade, with the people, amounts or headline the facts give; (2) why the system treats such \
    an event as a reason to buy (or, if the facts say the trade is a short, to sell short). Use \
    ONLY the facts given — never invent news, catalysts, financials, job titles or company \
    details not listed, never claim this specific company will go up or down, and do not mention \
    data that is missing. Never write \"he\", \"she\", \"his\" or \"her\": the facts do not \
    give anyone's gender, so write \"they\" and \"their own money\". \
    Do not say whether the strategy works or has been tested: that is \
    added after your text. No markdown, no preamble, no quotes around the output, no \
    disclaimers about being an AI.";

async fn write_rationale(api_key: &str, request: &RationaleRequest) -> Result<String, String> {
    let text = call_haiku_for_rationale(api_key, request.system, &request.facts).await?;
    Ok(match request.caveat {
        Some(caveat) => format!("{text} {caveat}"),
        None => text,
    })
}

async fn call_haiku_for_rationale(api_key: &str, system: &str, facts: &str) -> Result<String, String> {
    let client = reqwest::Client::builder()
        .timeout(pulse_llm::interactive_timeout(std::time::Duration::from_secs(20)))
        .build()
        .map_err(|e| e.to_string())?;

    let body = serde_json::json!({
        "model": crate::services::conversation::CONVERSATION_MODEL_FAST,
        "max_tokens": 280,
        "system": system,
        "messages": [{"role": "user", "content": facts}]
    });

    let resp = client
        .post(pulse_llm::messages_url())
        .header("x-api-key", api_key)
        .header("anthropic-version", "2023-06-01")
        .header("content-type", "application/json")
        .json(&pulse_llm::messages_body(&body))
        .send()
        .await
        .map_err(|e| format!("Anthropic request failed: {}", e))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("Anthropic API {}: {}", status, body));
    }
    let json: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    let text = json["content"][0]["text"].as_str().unwrap_or("").trim().to_string();
    if text.is_empty() {
        return Err("Anthropic returned an empty rationale".to_string());
    }
    Ok(text)
}

/// Start live price streaming for open positions.
#[tauri::command]
pub async fn start_price_stream(
    app: AppHandle,
    db: State<'_, DbState>,
    state: State<'_, Arc<LivePriceState>>,
) -> Result<(), String> {
    // Get tickers of open positions
    let symbols: Vec<String> = {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn.prepare(
            "SELECT DISTINCT ticker FROM paper_trades WHERE status = 'open'"
        ).map_err(|e| e.to_string())?;
        stmt.query_map([], |row| row.get(0))
            .map_err(|e| e.to_string())?
            .filter_map(|r| r.ok())
            .collect()
    };

    if symbols.is_empty() {
        return Err("No open positions to stream".into());
    }

    live_prices::start_stream(app, state.inner().clone(), symbols).await
}

/// Stop live price streaming.
#[tauri::command]
pub async fn stop_price_stream(
    state: State<'_, Arc<LivePriceState>>,
) -> Result<(), String> {
    live_prices::stop_stream(state.inner().clone()).await
}

/// Get current stream status.
#[tauri::command]
pub async fn get_stream_status(
    state: State<'_, Arc<LivePriceState>>,
) -> Result<StreamStatus, String> {
    Ok(live_prices::get_status(state.inner().clone()).await)
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct PendingCalibrationRow {
    pub id: i64,
    pub batch_id: String,
    pub computed_at: String,
    pub dimension: String,
    pub old_weight: f64,
    pub new_weight: f64,
    pub hit_rate: Option<f64>,
    pub sample_size: Option<i64>,
    pub total_resolved: i64,
    pub status: String,
    /// Set when this row cannot be applied — the batch predates the current
    /// weight vector, or it would hand weight back to a dimension zeroed in
    /// code. `None` means the row is applicable. Surfaced here so the review UI
    /// can say so before Apply is reached, rather than only refusing the click.
    pub stale_reason: Option<String>,
}

/// List calibration proposals (default: only 'pending', newest batch first).
/// Task 3.3 — calibration.rs::adjust_weights writes here instead of touching
/// live weights directly; this is the review surface before an explicit apply.
#[tauri::command]
pub fn get_pending_calibration(
    db: State<'_, DbState>,
    status: Option<String>,
) -> Result<Vec<PendingCalibrationRow>, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    let status = status.unwrap_or_else(|| "pending".to_string());
    let mut stmt = conn.prepare(
        "SELECT id, batch_id, computed_at, dimension, old_weight, new_weight,
                hit_rate, sample_size, total_resolved, status
         FROM pending_calibration
         WHERE status = ?1
         ORDER BY computed_at DESC, dimension ASC"
    ).map_err(|e| e.to_string())?;
    let rows = stmt.query_map([&status], |row| {
        Ok(PendingCalibrationRow {
            id: row.get(0)?,
            batch_id: row.get(1)?,
            computed_at: row.get(2)?,
            dimension: row.get(3)?,
            old_weight: row.get(4)?,
            new_weight: row.get(5)?,
            hit_rate: row.get(6)?,
            sample_size: row.get(7)?,
            total_resolved: row.get(8)?,
            status: row.get(9)?,
            stale_reason: None,
        })
    }).map_err(|e| e.to_string())?
    .filter_map(|r| r.ok())
    .map(|mut r: PendingCalibrationRow| {
        let objections =
            pulse_weights::stale_dimensions(&[(r.dimension.clone(), r.old_weight, r.new_weight)]);
        r.stale_reason = objections.first().map(|o| match o.reason {
            pulse_weights::StaleReason::ResurrectsZeroed => format!(
                "would restore {} to {:.4}, but it is zeroed in code (no working data source)",
                o.dimension, o.batch_new
            ),
            pulse_weights::StaleReason::SupersededSnapshot => format!(
                "computed from an old weight of {:.4}; the current default is {:.4}",
                o.batch_old, o.code_default
            ),
        });
        r
    })
    .collect();
    Ok(rows)
}

/// Apply a pending calibration batch to live weights (explicit, manual —
/// Nicola triggers this; nothing here fires automatically). Writes the
/// batch's (dimension, new_weight) pairs to `user_profile.calibrated_weights`
/// as the same JSON shape `pipeline.rs::load_calibrated_weights` reads, then
/// marks every row in the batch 'applied'. Passing `batch_id: None` applies
/// the most recent pending batch.
#[tauri::command]
pub fn apply_pending_calibration(
    db: State<'_, DbState>,
    batch_id: Option<String>,
) -> Result<usize, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;

    let batch_id = match batch_id {
        Some(b) => b,
        None => conn
            .query_row(
                "SELECT batch_id FROM pending_calibration WHERE status = 'pending' ORDER BY computed_at DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .map_err(|_| "No pending calibration proposal to apply".to_string())?,
    };

    let proposal: Vec<(String, f64, f64)> = {
        let mut stmt = conn.prepare(
            "SELECT dimension, old_weight, new_weight FROM pending_calibration WHERE batch_id = ?1 AND status = 'pending'"
        ).map_err(|e| e.to_string())?;
        stmt.query_map([&batch_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .map_err(|e| e.to_string())?
            .filter_map(|r| r.ok())
            .collect()
    };

    if proposal.is_empty() {
        return Err(format!("No pending rows found for batch '{}'", batch_id));
    }

    // Refuse a proposal computed against a weight vector that has since been
    // superseded. `adjust_weights` seeds every proposal from the code defaults
    // and snapshots `old_weight` from the same place, so a snapshot that no
    // longer matches means the whole batch was scaled off a stale baseline —
    // and, worse, that it will hand weight back to a dimension deliberately
    // zeroed because it has no working data source.
    //
    // This is not hypothetical. Five batches computed 2026-08-14..17 are pending
    // right now, each carrying political_signal at 0.2391, patent at 0.0435 and
    // search at 0.0543 — all three zeroed on 2026-08-17. Applying any one of
    // them silently reverts that decision, and because every batch's new weights
    // still sum to 1.0, no sum check notices.
    let stale = pulse_weights::stale_dimensions(&proposal);
    if !stale.is_empty() {
        let msg = pulse_weights::refusal_message(&batch_id, &stale);
        tracing::warn!("{}", msg);
        return Err(msg);
    }

    let rows: Vec<(String, f64)> = proposal
        .into_iter()
        .map(|(dim, _old, new)| (dim, new))
        .collect();

    let weights_json = serde_json::to_string(&rows).map_err(|e| e.to_string())?;
    let applied_at = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();

    conn.execute(
        "INSERT OR REPLACE INTO user_profile (key, value) VALUES ('calibrated_weights', ?1)",
        [&weights_json],
    ).map_err(|e| e.to_string())?;

    let updated = conn.execute(
        "UPDATE pending_calibration SET status = 'applied', applied_at = ?1 WHERE batch_id = ?2 AND status = 'pending'",
        rusqlite::params![applied_at, batch_id],
    ).map_err(|e| e.to_string())?;

    tracing::warn!("Calibration: batch {} APPLIED to live weights ({} dimensions)", batch_id, updated);

    Ok(updated)
}

/// Reject a pending calibration batch without touching live weights (explicit,
/// manual — the review counterpart to apply). Passing `batch_id: None` rejects
/// the most recent pending batch.
#[tauri::command]
pub fn reject_pending_calibration(
    db: State<'_, DbState>,
    batch_id: Option<String>,
) -> Result<usize, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;

    let batch_id = match batch_id {
        Some(b) => b,
        None => conn
            .query_row(
                "SELECT batch_id FROM pending_calibration WHERE status = 'pending' ORDER BY computed_at DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .map_err(|_| "No pending calibration proposal to reject".to_string())?,
    };

    let applied_at = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();
    let updated = conn.execute(
        "UPDATE pending_calibration SET status = 'rejected', applied_at = ?1 WHERE batch_id = ?2 AND status = 'pending'",
        rusqlite::params![applied_at, batch_id],
    ).map_err(|e| e.to_string())?;

    if updated == 0 {
        return Err(format!("No pending rows found for batch '{}'", batch_id));
    }

    tracing::warn!("Calibration: batch {} REJECTED, live weights untouched ({} dimensions)", batch_id, updated);

    Ok(updated)
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct CalibrationGateStatus {
    pub total_resolved: i64,
    pub threshold: i64,
}

/// How close the live paper-trading loop is to the calibration gate
/// (calibration.rs proposes a reweight once total_resolved >= threshold).
/// Same WHERE clause as calibration.rs::analyze_signal_performance so this
/// count always matches what actually gates a proposal. `threshold: 10` is
/// duplicated from calibration.rs's `>= 10` check — keep both in sync if
/// that changes, or this display silently drifts from the real gate.
#[tauri::command]
pub fn get_calibration_gate_status(db: State<'_, DbState>) -> Result<CalibrationGateStatus, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    let total_resolved: i64 = conn.query_row(
        "SELECT COUNT(*) FROM paper_trades WHERE status IN ('closed', 'stopped_out', 'expired') AND pnl_pct IS NOT NULL
           AND COALESCE(exit_reason, '') NOT LIKE 'merged_into%'",
        [],
        |row| row.get(0),
    ).map_err(|e| e.to_string())?;
    Ok(CalibrationGateStatus { total_resolved, threshold: 10 })
}

/// The bot against holding the S&P 500: per trade, closed trades in total,
/// open trades, and the account curve. Its own command so a failed SPY fetch
/// never blanks the portfolio.
#[tauri::command]
pub async fn get_benchmark(db: State<'_, DbState>) -> Result<crate::services::benchmark::Benchmark, String> {
    let (trades, equity) = {
        let conn = db.0.lock().map_err(|e| e.to_string())?;
        (
            crate::services::benchmark::load_trades(&conn).map_err(|e| e.to_string())?,
            crate::services::benchmark::load_equity(&conn).map_err(|e| e.to_string())?,
        )
    };
    crate::services::benchmark::benchmark(trades, equity).await
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct TradeDecision {
    pub run_at: String,
    pub ticker: String,
    pub name: Option<String>,
    pub score: Option<f64>,
    pub outcome: String,
    pub reason: String,
    pub detail: Option<String>,
    /// "long" or "short" (migration 046).
    pub direction: String,
}

/// What the auto-trader did with each candidate in its recent runs, newest
/// run first. `days` defaults to 3.
#[tauri::command]
pub fn get_trade_decisions(db: State<'_, DbState>, days: Option<i64>) -> Result<Vec<TradeDecision>, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    let window = format!("-{} days", days.unwrap_or(3).clamp(1, 30));
    let mut stmt = conn
        .prepare(
            "SELECT run_at, ticker, name, score, outcome, reason, detail, COALESCE(direction, 'long') FROM trade_decisions
             WHERE run_at >= datetime('now', 'localtime', ?1)
             ORDER BY run_at DESC, (outcome = 'run_stopped') DESC, score DESC LIMIT 300",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([window], |r| {
            Ok(TradeDecision {
                run_at: r.get(0)?,
                ticker: r.get(1)?,
                name: r.get(2)?,
                score: r.get(3)?,
                outcome: r.get(4)?,
                reason: r.get(5)?,
                detail: r.get(6)?,
                direction: r.get(7)?,
            })
        })
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .collect();
    Ok(rows)
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ScorecardRow {
    pub grp_kind: String,
    pub grp: String,
    pub signals: i64,
    pub win_rate: Option<f64>,
    pub avg_excess: Option<f64>,
    pub median_excess: Option<f64>,
    pub trades: i64,
    pub trade_pnl: Option<f64>,
    pub trade_win_rate: Option<f64>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct SignalScorecard {
    pub computed_at: Option<String>,
    pub rows: Vec<ScorecardRow>,
}

/// The latest weekly scorecard (`pulse-fetcher --mode scorecard`).
#[tauri::command]
pub fn get_signal_scorecard(db: State<'_, DbState>) -> Result<SignalScorecard, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    let computed_at: Option<String> = conn
        .query_row("SELECT MAX(computed_at) FROM signal_scorecard", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let Some(at) = computed_at.clone() else {
        return Ok(SignalScorecard { computed_at: None, rows: vec![] });
    };
    let mut stmt = conn
        .prepare(
            "SELECT grp_kind, grp, signals, win_rate, avg_excess, median_excess, trades, trade_pnl, trade_win_rate
             FROM signal_scorecard WHERE computed_at = ?1 ORDER BY grp_kind, grp",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([at], |r| {
            Ok(ScorecardRow {
                grp_kind: r.get(0)?,
                grp: r.get(1)?,
                signals: r.get(2)?,
                win_rate: r.get(3)?,
                avg_excess: r.get(4)?,
                median_excess: r.get(5)?,
                trades: r.get(6)?,
                trade_pnl: r.get(7)?,
                trade_win_rate: r.get(8)?,
            })
        })
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .collect();
    Ok(SignalScorecard { computed_at, rows })
}

#[derive(Debug, serde::Serialize)]
pub struct TradeReviewRow {
    pub trade_id: i64,
    pub ticker: String,
    pub exit_date: Option<String>,
    pub return_pct: f64,
    pub excess_pct: Option<f64>,
    pub exit_kind: String,
    pub lessons: Vec<String>,
    pub story: String,
}

#[derive(Debug, serde::Serialize)]
pub struct LearningReport {
    pub computed_at: Option<String>,
    pub weights_applied: bool,
    /// The report `pulse-fetcher --mode learn` stored (learning.rs `Report`).
    pub report: Option<serde_json::Value>,
    pub reviews: Vec<TradeReviewRow>,
}

/// The latest daily learning report and the most recent trade reviews.
#[tauri::command]
pub fn get_learning_report(db: State<'_, DbState>, limit: Option<i64>) -> Result<LearningReport, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    let latest: Option<(String, bool, String)> = conn
        .query_row(
            "SELECT computed_at, weights_applied, body FROM learning_reports ORDER BY computed_at DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT r.trade_id, pt.ticker, substr(pt.exit_date, 1, 10), r.return_pct, r.excess_pct, r.exit_kind,
                    r.lessons, r.story
             FROM trade_reviews r JOIN paper_trades pt ON pt.id = r.trade_id
             ORDER BY pt.exit_date DESC LIMIT ?1",
        )
        .map_err(|e| e.to_string())?;
    let reviews = stmt
        .query_map([limit.unwrap_or(8).clamp(1, 50)], |r| {
            let lessons: String = r.get(6)?;
            Ok(TradeReviewRow {
                trade_id: r.get(0)?,
                ticker: r.get(1)?,
                exit_date: r.get(2)?,
                return_pct: r.get(3)?,
                excess_pct: r.get(4)?,
                exit_kind: r.get(5)?,
                lessons: serde_json::from_str(&lessons).unwrap_or_default(),
                story: r.get(7)?,
            })
        })
        .map_err(|e| e.to_string())?
        .filter_map(|r| r.ok())
        .collect();
    let (computed_at, weights_applied, report) = match latest {
        Some((at, applied, body)) => (Some(at), applied, serde_json::from_str(&body).ok()),
        None => (None, false, None),
    };
    Ok(LearningReport { computed_at, weights_applied, report, reviews })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(s: &str) -> chrono::NaiveDate {
        chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn the_max_hold_date_counts_trading_days_like_the_fetcher() {
        // Thursday + 5 trading days = next Thursday; the weekend doesn't count.
        let entry = day("2026-10-08");
        assert_eq!(add_weekdays(entry, 5), day("2026-10-15"));
        assert_eq!(weekdays_between(entry, day("2026-10-15")), 5);
        assert_eq!(weekdays_between(entry, day("2026-10-11")), 1);
        assert_eq!(max_hold_trading_days("news_surprise"), 5);
        assert_eq!(max_hold_trading_days("insider_cluster"), 20);
        assert_eq!(max_hold_trading_days("insider_director_buy"), 60);
        assert_eq!(exit_rules("insider_director_buy"), (6.0, 0.30, 0.20, false));
        assert_eq!(exit_rules("convergence"), (3.0, 0.15, 0.10, true));
        assert_eq!(max_hold_trading_days("convergence"), 60);
    }
}

#[cfg(test)]
mod rationale_tests {
    use super::*;
    use crate::db::test_helpers::test_db;

    const NOISE: &str = r#"{"insider":0.0,"news":0.0,"trigger":"insider_director_buy","stories":[
        {"headline":"Acme Wikipedia views spike 40%","source":"Wikipedia"},
        {"headline":"Acme filed 8-K: Material Event","source":"SEC EDGAR 8-K"}]}"#;

    fn trade(conn: &rusqlite::Connection, trigger: &str, direction: &str, profile: &str, context: &str) -> i64 {
        conn.execute(
            "INSERT INTO paper_trades (ticker, direction, entry_price, entry_date, position_size, confidence,
                                       signal_profile, entry_context, entry_trigger)
             VALUES ('ACME', ?1, 10.0, '2026-11-20T10:00:00', 500.0, 0.5, ?2, ?3, ?4)",
            rusqlite::params![direction, profile, context, trigger],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    fn request(conn: &rusqlite::Connection, id: i64) -> RationaleRequest {
        rationale_request(&explain::load_one(conn, id).unwrap().unwrap())
    }

    #[test]
    fn a_director_buy_is_told_by_its_trigger_and_not_by_the_headlines_on_file() {
        let conn = test_db();
        let id = trade(&conn, "insider_director_buy", "long", NOISE,
            r#"{"event":{"directors":1,"dollars":101645.7,"names":"Johnson Gerald"}}"#);
        let r = request(&conn, id);
        assert!(r.facts.contains("Opened by: Pulse itself"), "{}", r.facts);
        assert!(r.facts.contains("Johnson Gerald, a director") && r.facts.contains("$101,646"), "{}", r.facts);
        for wrong in ["manual", "imported", "Wikipedia", "8-K", "Signals"] {
            assert!(!r.facts.contains(wrong), "{wrong}: {}", r.facts);
        }
        assert_eq!(r.system, EVENT_RATIONALE_SYSTEM);
        assert!(r.caveat.unwrap().contains("outside directors"));
    }

    #[test]
    fn a_news_short_is_told_by_the_change_in_tone() {
        let conn = test_db();
        let id = trade(&conn, "news_surprise", "short", "{}", r#"{"event":{"tone":-0.5,"headline":"Acme sued"}}"#);
        let r = request(&conn, id);
        assert!(r.facts.contains("sold short") && r.facts.contains("tone") && r.facts.contains("would fall"), "{}", r.facts);
        assert!(!r.facts.contains("manual"));
        assert!(r.caveat.unwrap().contains("no edge in trading on news"));
    }

    #[test]
    fn a_trade_without_saved_scores_is_not_called_manual() {
        let conn = test_db();
        let id = trade(&conn, "convergence", "long", "{}", "");
        let r = request(&conn, id);
        assert!(r.facts.contains("opened this trade automatically"), "{}", r.facts);
        for wrong in ["manual", "imported", "structured filings"] {
            assert!(!r.facts.contains(wrong), "{wrong}: {}", r.facts);
        }
        assert!(r.caveat.is_none());
    }

    #[test]
    fn a_convergence_trade_keeps_its_scores() {
        let conn = test_db();
        let id = trade(&conn, "convergence", "long", r#"{"news":0.88,"institutional":0.9}"#, "");
        let r = request(&conn, id);
        assert!(r.facts.contains("Signals that fired at entry (share of max strength): news 88%"), "{}", r.facts);
        assert!(!r.facts.contains("institutional"));
        assert_eq!(r.system, CONVERGENCE_RATIONALE_SYSTEM);
    }

    #[test]
    fn an_unproven_company_gives_neither_its_name_nor_its_news() {
        let conn = test_db();
        conn.execute("INSERT INTO entities (id, name, name_normalized, entity_type, first_seen, last_seen) VALUES (7, 'Other Bancorp, Inc.', 'other bancorp inc', 'company', '2026-01-01', '2026-01-01')", []).unwrap();
        let id = trade(&conn, "convergence", "long", r#"{"news":0.8,"stories":["Other Bancorp opens a branch"]}"#, "");
        conn.execute("UPDATE paper_trades SET entity_id = 7 WHERE id = ?1", [id]).unwrap();
        let r = request(&conn, id);
        assert!(r.facts.contains("Entity: ACME") && !r.facts.contains("Other Bancorp"), "{}", r.facts);
    }

    #[test]
    fn only_trades_pulse_did_not_open_have_a_source() {
        let conn = test_db();
        for source in ["manual", "reconciled"] {
            let id = trade(&conn, "convergence", "long", &format!(r#"{{"source":"{source}","confidence":0.5}}"#), "");
            let t = explain::load_one(&conn, id).unwrap().unwrap();
            assert_eq!(explain::source_of(&t), Some(source));
        }
        let id = trade(&conn, "insider_director_buy", "long", NOISE, "");
        assert_eq!(explain::source_of(&explain::load_one(&conn, id).unwrap().unwrap()), None);
        assert!(explain::load_one(&conn, 9_999).unwrap().is_none());
    }

    #[test]
    fn takes_saved_without_the_trigger_are_cleared_once_and_new_ones_stay() {
        let conn = test_db();
        let old = trade(&conn, "insider_director_buy", "long", NOISE, "");
        let new = trade(&conn, "insider_director_buy", "long", NOISE, "");
        let scored = trade(&conn, "convergence", "long", r#"{"news":0.8}"#, "");
        let save = |id: i64, text: &str| {
            conn.execute("UPDATE paper_trades SET ai_rationale = ?1, ai_rationale_at = 'then' WHERE id = ?2",
                rusqlite::params![text, id]).unwrap();
        };
        save(old, "This trade appears to have been manually entered.");
        save(new, &format!("A director bought. {}", event_caveat("insider_director_buy")));
        save(scored, "News fired at 80%.");
        assert_eq!(clear_outdated_rationales(&conn).unwrap(), 1);
        assert_eq!(clear_outdated_rationales(&conn).unwrap(), 0);
        let saved = |id: i64| -> Option<String> {
            conn.query_row("SELECT ai_rationale FROM paper_trades WHERE id = ?1", [id], |r| r.get(0)).unwrap()
        };
        assert!(saved(old).is_none());
        assert!(saved(new).is_some() && saved(scored).is_some());
    }

    /// Writes real takes with the configured model: `PULSE_LLM=local RATIONALE_IDS=122,124
    /// PULSE_DB_PATH=<copy> cargo test -p pulse --lib real_takes -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore = "asks a real model"]
    async fn real_takes() {
        let conn = rusqlite::Connection::open(std::env::var("PULSE_DB_PATH").unwrap()).unwrap();
        let key = pulse_llm::api_key("ANTHROPIC_API_KEY").unwrap();
        for id in std::env::var("RATIONALE_IDS").unwrap().split(',') {
            let r = request(&conn, id.trim().parse().unwrap());
            println!("#{id}\n{}\n=> {:?}\n", r.facts, write_rationale(&key, &r).await);
        }
    }
}

#[cfg(test)]
mod backtest_page_tests {
    use super::*;
    use pulse_alpaca::DailyBar;

    fn bar(date: &str, close: f64) -> DailyBar {
        DailyBar { date: date.into(), open: close, high: close, low: close, close, volume: 1.0 }
    }
    fn pt(date: &str, value: f64) -> backtester::EquityPoint {
        backtester::EquityPoint { date: date.into(), value }
    }

    #[test]
    fn spy_line_starts_at_the_starting_equity_and_follows_the_closes() {
        let bars = [bar("2026-09-01", 100.0), bar("2026-09-02", 110.0), bar("2026-09-04", 99.0)];
        let curve = [pt("2026-09-01", 10_000.0), pt("2026-09-02", 10_100.0), pt("2026-09-03", 10_050.0), pt("2026-09-04", 9_900.0)];
        let spy = spy_curve(&bars, &curve, 10_000.0);
        let values: Vec<f64> = spy.iter().map(|p| p.value).collect();
        // 09-03 has no bar of its own: it carries 09-02's close.
        assert_eq!(values, vec![10_000.0, 11_000.0, 11_000.0, 9_900.0]);
    }

    #[test]
    fn spy_line_skips_dates_before_the_first_bar_and_survives_no_data() {
        let bars = [bar("2026-09-02", 100.0), bar("2026-09-03", 101.0)];
        let curve = [pt("2026-09-01", 10_000.0), pt("2026-09-02", 10_000.0), pt("2026-09-03", 10_000.0)];
        let spy = spy_curve(&bars, &curve, 10_000.0);
        assert_eq!(spy.iter().map(|p| p.date.as_str()).collect::<Vec<_>>(), vec!["2026-09-02", "2026-09-03"]);
        assert!(spy_curve(&[], &curve, 10_000.0).is_empty());
        assert!(spy_curve(&bars, &[], 10_000.0).is_empty());
        assert!(spy_curve(&[bar("2026-09-02", f64::NAN)], &curve, 10_000.0).is_empty());
    }

    #[test]
    fn the_config_the_page_sends_deserializes() {
        // Exactly the JSON shape src/lib/tauri/types.ts BacktestConfig produces.
        let json = serde_json::json!({
            "start_date": "2026-05-01", "end_date": "2026-10-01", "min_score": 0.3,
            "stop_loss_pct": -10.0, "take_profit_pct": 15.0, "max_hold_days": 60,
            "max_positions": 10, "position_size_pct": 5.0,
            "exit_model": { "AtrTrail": { "atr_mult": 3.0, "hard_stop_pct": 15.0, "activate_pct": 0.0 } },
            "use_live_tiers": false,
            "risk_sizing": { "risk_per_trade": 0.01, "max_heat": 0.2 }
        });
        let cfg: BacktestConfig = serde_json::from_value(json).unwrap();
        assert!(matches!(cfg.exit_model, backtester::ExitModel::AtrTrail { atr_mult, .. } if atr_mult == 3.0));
        let risk = cfg.risk_sizing.unwrap();
        assert_eq!(risk.risk_per_trade, 0.01);
        assert_eq!(risk.atr_mult, 3.0, "knobs the page leaves out keep the live default");

        let fixed = serde_json::json!({
            "start_date": "a", "end_date": "b", "min_score": 0.3, "stop_loss_pct": -10.0, "take_profit_pct": 15.0,
            "max_hold_days": 60, "max_positions": 10, "position_size_pct": 5.0, "exit_model": "FixedPct"
        });
        let cfg: BacktestConfig = serde_json::from_value(fixed).unwrap();
        assert_eq!(cfg.exit_model, backtester::ExitModel::FixedPct);
        assert!(cfg.risk_sizing.is_none() && !cfg.use_live_tiers);
    }

    /// The exact JSON `src/lib/components/backtest/config.ts` sends for each preset.
    #[test]
    fn page_configs_deserialize() {
        use crate::services::backtester::{BacktestConfig, ExitModel};
        let live: BacktestConfig = serde_json::from_str(
            r#"{"start_date":"2026-05-01","end_date":"2026-10-01","min_score":0.4,"max_positions":10,"max_hold_days":60,
                "stop_loss_pct":-10,"take_profit_pct":15,"position_size_pct":5,
                "exit_model":{"AtrTrail":{"atr_mult":3,"hard_stop_pct":15,"activate_pct":0}},
                "risk_sizing":{"risk_per_trade":0.005,"max_heat":0.1,"max_ticker_pct":0.08}}"#,
        )
        .unwrap();
        assert_eq!(live.exit_model, ExitModel::AtrTrail { atr_mult: 3.0, hard_stop_pct: 15.0, activate_pct: 0.0 });
        let sizing = live.risk_sizing.unwrap();
        assert_eq!((sizing.risk_per_trade, sizing.max_heat, sizing.max_ticker_pct), (0.005, 0.1, 0.08));
        assert_eq!(sizing.atr_mult, pulse_weights::risk_sizing::RiskParams::default().atr_mult, "unsent knobs keep the live defaults");

        let simple: BacktestConfig = serde_json::from_str(
            r#"{"start_date":"2026-05-01","end_date":"2026-10-01","min_score":0.4,"max_positions":10,"max_hold_days":90,
                "stop_loss_pct":-10,"take_profit_pct":15,"position_size_pct":5,"exit_model":"FixedPct"}"#,
        )
        .unwrap();
        assert_eq!(simple.exit_model, ExitModel::FixedPct);
        assert!(simple.risk_sizing.is_none() && !simple.use_live_tiers);

        let tiers: BacktestConfig = serde_json::from_str(
            r#"{"start_date":"2026-05-01","end_date":"2026-10-01","min_score":0.4,"max_positions":10,"max_hold_days":90,
                "stop_loss_pct":-10,"take_profit_pct":15,"position_size_pct":5,"exit_model":"FixedPct","use_live_tiers":true}"#,
        )
        .unwrap();
        assert!(tiers.use_live_tiers);
    }
}
