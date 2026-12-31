use rusqlite::Connection;
use serde::Serialize;

/// Parse a stored trade date that may be either `YYYY-MM-DD` or a full timestamp
/// `YYYY-MM-DDTHH:MM:SS`. Historical rows are mixed (SEV3): `parse_from_str(_, "%Y-%m-%d")`
/// silently rejected the timestamped ones, making hold-times read "0 days". Take the leading
/// 10 chars (the date) before parsing so both shapes work.
fn parse_trade_date(s: &str) -> Option<chrono::NaiveDate> {
    let date_part = s.get(..10).unwrap_or(s);
    chrono::NaiveDate::parse_from_str(date_part, "%Y-%m-%d").ok()
}

// ---------------------------------------------------------------------------
// Analytics types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct PortfolioAnalytics {
    // Core metrics
    pub total_trades: usize,
    pub open_count: usize,
    pub win_rate: f64,
    pub loss_rate: f64,
    pub avg_win_pct: f64,
    pub avg_loss_pct: f64,
    pub profit_factor: f64,
    pub total_return_pct: f64,
    pub total_return_dollars: f64,

    // Risk metrics
    pub sharpe_ratio: f64,
    pub sortino_ratio: f64,
    pub max_drawdown_pct: f64,
    pub avg_holding_days: f64,

    // Best / worst
    pub best_trade: Option<TradeSummary>,
    pub worst_trade: Option<TradeSummary>,

    // Breakdowns
    pub signal_attribution: Vec<SignalAttribution>,
    pub sector_exposure: Vec<SectorExposure>,
    pub monthly_returns: Vec<MonthlyReturn>,
    pub equity_curve: Vec<EquityPoint>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TradeSummary {
    pub ticker: String,
    pub pnl_pct: f64,
    pub pnl_dollars: f64,
    pub entry_date: String,
    pub exit_date: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SignalAttribution {
    pub dimension: String,
    pub avg_on_wins: f64,
    pub avg_on_losses: f64,
    pub predictive_edge: f64, // avg_on_wins - avg_on_losses
    pub sample_count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct SectorExposure {
    pub sector: String,
    pub trade_count: usize,
    pub total_pnl: f64,
    pub win_rate: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct MonthlyReturn {
    pub month: String, // "2026-04"
    pub pnl_dollars: f64,
    pub pnl_pct: f64,
    pub trade_count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct EquityPoint {
    pub date: String,
    pub value: f64,
}

// ---------------------------------------------------------------------------
// Internal types
// ---------------------------------------------------------------------------

#[allow(dead_code)]
struct ClosedTrade {
    ticker: String,
    entry_date: String,
    exit_date: String,
    entry_price: f64,
    exit_price: f64,
    position_size: f64,
    pnl_pct: f64,
    pnl_dollars: f64,
    signal_profile: String,
    sector: Option<String>,
}

const SIGNAL_DIMENSIONS: &[&str] = &[
    "insider", "institutional", "news", "government",
    "search", "patent", "supply_chain", "political",
];

// ---------------------------------------------------------------------------
// Main computation
// ---------------------------------------------------------------------------

pub fn compute_analytics(conn: &Connection) -> Result<PortfolioAnalytics, String> {
    let closed = get_closed_trades(conn)?;
    let open_count = get_open_count(conn)?;

    if closed.is_empty() {
        return Ok(empty_analytics(open_count));
    }

    // Core metrics
    let total = closed.len();
    // Win/loss by booked dollars: pnl_pct of a half-closed trade is only its last leg.
    let wins: Vec<&ClosedTrade> = closed.iter().filter(|t| t.pnl_dollars > 0.0).collect();
    let losses: Vec<&ClosedTrade> = closed.iter().filter(|t| t.pnl_dollars <= 0.0).collect();

    let win_rate = wins.len() as f64 / total as f64 * 100.0;
    let loss_rate = losses.len() as f64 / total as f64 * 100.0;

    let avg_win_pct = if wins.is_empty() { 0.0 }
        else { wins.iter().map(|t| t.pnl_pct).sum::<f64>() / wins.len() as f64 };
    let avg_loss_pct = if losses.is_empty() { 0.0 }
        else { losses.iter().map(|t| t.pnl_pct).sum::<f64>() / losses.len() as f64 };

    let total_win_dollars: f64 = wins.iter().map(|t| t.pnl_dollars).sum();
    let total_loss_dollars: f64 = losses.iter().map(|t| t.pnl_dollars.abs()).sum();
    let profit_factor = if total_loss_dollars > 0.0 { total_win_dollars / total_loss_dollars } else { f64::INFINITY };

    let total_return_dollars: f64 = closed.iter().map(|t| t.pnl_dollars).sum();
    let total_invested: f64 = closed.iter().map(|t| t.position_size).sum();
    let total_return_pct = if total_invested > 0.0 { total_return_dollars / total_invested * 100.0 } else { 0.0 };

    // Holding days
    let holding_days: Vec<f64> = closed.iter().filter_map(|t| {
        let entry = parse_trade_date(&t.entry_date)?;
        let exit = parse_trade_date(&t.exit_date)?;
        Some((exit - entry).num_days() as f64)
    }).collect();
    let avg_holding_days = if holding_days.is_empty() { 0.0 }
        else { holding_days.iter().sum::<f64>() / holding_days.len() as f64 };

    // Risk metrics from trade returns
    let returns: Vec<f64> = closed.iter().map(|t| t.pnl_pct / 100.0).collect();
    let sharpe_ratio = compute_sharpe(&returns);
    let sortino_ratio = compute_sortino(&returns);
    let max_drawdown_pct = compute_max_drawdown(&closed);

    // Best / worst
    let best = closed.iter().max_by(|a, b| a.pnl_pct.partial_cmp(&b.pnl_pct).unwrap_or(std::cmp::Ordering::Equal));
    let worst = closed.iter().min_by(|a, b| a.pnl_pct.partial_cmp(&b.pnl_pct).unwrap_or(std::cmp::Ordering::Equal));

    let best_trade = best.map(|t| TradeSummary {
        ticker: t.ticker.clone(), pnl_pct: t.pnl_pct, pnl_dollars: t.pnl_dollars,
        entry_date: t.entry_date.clone(), exit_date: t.exit_date.clone(),
    });
    let worst_trade = worst.map(|t| TradeSummary {
        ticker: t.ticker.clone(), pnl_pct: t.pnl_pct, pnl_dollars: t.pnl_dollars,
        entry_date: t.entry_date.clone(), exit_date: t.exit_date.clone(),
    });

    // Signal attribution
    let signal_attribution = compute_signal_attribution(&closed);

    // Sector exposure
    let sector_exposure = compute_sector_exposure(&closed);

    // Monthly returns
    let monthly_returns = compute_monthly_returns(&closed);

    // Equity curve (cumulative P&L by trade exit date)
    let equity_curve = compute_equity_curve(&closed);

    Ok(PortfolioAnalytics {
        total_trades: total,
        open_count,
        win_rate,
        loss_rate,
        avg_win_pct,
        avg_loss_pct,
        profit_factor,
        total_return_pct,
        total_return_dollars,
        sharpe_ratio,
        sortino_ratio,
        max_drawdown_pct,
        avg_holding_days,
        best_trade,
        worst_trade,
        signal_attribution,
        sector_exposure,
        monthly_returns,
        equity_curve,
    })
}

// ---------------------------------------------------------------------------
// DB queries
// ---------------------------------------------------------------------------

fn get_closed_trades(conn: &Connection) -> Result<Vec<ClosedTrade>, String> {
    // A closed trade with a price but no exit date is malformed. It is excluded
    // below rather than coerced to "", but excluding it SILENTLY would be the same
    // class of bug, so count it and say so.
    let malformed: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM paper_trades
             WHERE status IN ('closed', 'stopped_out', 'expired')
               AND exit_price IS NOT NULL AND pnl_pct IS NOT NULL
               AND (exit_date IS NULL OR exit_date = '')",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);
    if malformed > 0 {
        tracing::warn!(
            "{} closed trade(s) have an exit price but no exit date — excluded from analytics",
            malformed
        );
    }

    let mut stmt = conn.prepare(
        "SELECT pt.ticker, pt.entry_date, pt.exit_date, pt.entry_price, pt.exit_price,
                pt.position_size, pt.pnl_pct, pt.signal_profile, e.sector, COALESCE(pt.realized_pnl, pt.pnl)
         FROM paper_trades pt
         LEFT JOIN entities e ON e.id = pt.entity_id
         WHERE pt.status IN ('closed', 'stopped_out', 'expired')
           AND pt.exit_price IS NOT NULL AND pt.pnl_pct IS NOT NULL
           AND pt.exit_date IS NOT NULL AND pt.exit_date != ''
           AND COALESCE(pt.exit_reason, '') NOT LIKE 'merged_into%'
         ORDER BY pt.exit_date ASC"
    ).map_err(|e| e.to_string())?;

    let trades = stmt.query_map([], |row| {
        let entry_price: f64 = row.get(3)?;
        let exit_price: f64 = row.get(4)?;
        let position_size: f64 = row.get(5)?;
        let pnl_pct: f64 = row.get(6)?;
        // The booked dollars are the truth: after a half close position_size is only what
        // was left and pnl_pct only the last leg, so size * pct understates the trade.
        let booked: Option<f64> = row.get(9)?;
        let pnl_dollars = booked.unwrap_or(position_size * pnl_pct / 100.0);

        Ok(ClosedTrade {
            ticker: row.get(0)?,
            entry_date: row.get(1)?,
            // Non-null by the WHERE clause above. This was
            // `Option<String>::unwrap_or_default()`, which turned a missing exit
            // date into "" — a value that then silently dropped the trade from the
            // holding-period average (parse fails inside a filter_map) and rendered
            // as a blank date in the UI.
            exit_date: row.get(2)?,
            entry_price,
            exit_price,
            position_size,
            pnl_pct,
            pnl_dollars,
            signal_profile: row.get(7)?,
            sector: row.get(8)?,
        })
    }).map_err(|e| e.to_string())?
    .filter_map(|r| r.ok())
    .collect();

    Ok(trades)
}

fn get_open_count(conn: &Connection) -> Result<usize, String> {
    conn.query_row(
        "SELECT COUNT(*) FROM paper_trades WHERE status = 'open'",
        [],
        |row| row.get::<_, i64>(0),
    ).map(|c| c as usize).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// Sharpe & Sortino (annualized from per-trade returns)
// ---------------------------------------------------------------------------

fn compute_sharpe(returns: &[f64]) -> f64 {
    if returns.len() < 2 { return 0.0; }
    let mean = returns.iter().sum::<f64>() / returns.len() as f64;
    let variance = returns.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / (returns.len() - 1) as f64;
    let std_dev = variance.sqrt();
    if std_dev == 0.0 { return 0.0; }
    // Annualize: assume ~50 trades/year (rough estimate)
    let trades_per_year = 50.0_f64.min(returns.len() as f64);
    (mean / std_dev) * trades_per_year.sqrt()
}

fn compute_sortino(returns: &[f64]) -> f64 {
    if returns.len() < 2 { return 0.0; }
    let mean = returns.iter().sum::<f64>() / returns.len() as f64;
    let downside: Vec<f64> = returns.iter().filter(|r| **r < 0.0).map(|r| r.powi(2)).collect();
    if downside.is_empty() { return f64::INFINITY; }
    let downside_dev = (downside.iter().sum::<f64>() / downside.len() as f64).sqrt();
    if downside_dev == 0.0 { return 0.0; }
    let trades_per_year = 50.0_f64.min(returns.len() as f64);
    (mean / downside_dev) * trades_per_year.sqrt()
}

// ---------------------------------------------------------------------------
// Max drawdown from cumulative P&L
// ---------------------------------------------------------------------------

fn compute_max_drawdown(trades: &[ClosedTrade]) -> f64 {
    if trades.is_empty() { return 0.0; }

    let mut cumulative = 0.0_f64;
    let mut peak = 0.0_f64;
    let mut max_dd = 0.0_f64;

    for t in trades {
        cumulative += t.pnl_dollars;
        if cumulative > peak { peak = cumulative; }
        let dd = if peak > 0.0 { (peak - cumulative) / peak * 100.0 } else { 0.0 };
        if dd > max_dd { max_dd = dd; }
    }

    max_dd
}

// ---------------------------------------------------------------------------
// Signal attribution
// ---------------------------------------------------------------------------

fn compute_signal_attribution(trades: &[ClosedTrade]) -> Vec<SignalAttribution> {
    SIGNAL_DIMENSIONS.iter().map(|dim| {
        let mut win_vals = Vec::new();
        let mut loss_vals = Vec::new();

        for t in trades {
            if let Some(val) = parse_signal_value(&t.signal_profile, dim)
                && val > 0.01 { // Only count if signal was present
                    if t.pnl_pct > 0.0 { win_vals.push(val); }
                    else { loss_vals.push(val); }
                }
        }

        let avg_on_wins = if win_vals.is_empty() { 0.0 }
            else { win_vals.iter().sum::<f64>() / win_vals.len() as f64 };
        let avg_on_losses = if loss_vals.is_empty() { 0.0 }
            else { loss_vals.iter().sum::<f64>() / loss_vals.len() as f64 };

        SignalAttribution {
            dimension: dim.to_string(),
            avg_on_wins,
            avg_on_losses,
            predictive_edge: avg_on_wins - avg_on_losses,
            sample_count: win_vals.len() + loss_vals.len(),
        }
    }).collect()
}

fn parse_signal_value(profile: &str, dimension: &str) -> Option<f64> {
    let parsed: serde_json::Value = serde_json::from_str(profile).ok()?;
    parsed.get(dimension)?.as_f64()
}

// ---------------------------------------------------------------------------
// Sector exposure
// ---------------------------------------------------------------------------

fn compute_sector_exposure(trades: &[ClosedTrade]) -> Vec<SectorExposure> {
    let mut sectors: std::collections::HashMap<String, (usize, f64, usize)> = std::collections::HashMap::new();

    for t in trades {
        let sector = t.sector.clone().unwrap_or_else(|| "unknown".to_string());
        let entry = sectors.entry(sector).or_insert((0, 0.0, 0));
        entry.0 += 1; // count
        entry.1 += t.pnl_dollars; // total pnl
        if t.pnl_pct > 0.0 { entry.2 += 1; } // wins
    }

    let mut result: Vec<SectorExposure> = sectors.into_iter().map(|(sector, (count, pnl, wins))| {
        SectorExposure {
            sector,
            trade_count: count,
            total_pnl: pnl,
            win_rate: if count > 0 { wins as f64 / count as f64 * 100.0 } else { 0.0 },
        }
    }).collect();

    result.sort_by_key(|r| std::cmp::Reverse(r.trade_count));
    result
}

// ---------------------------------------------------------------------------
// Monthly returns
// ---------------------------------------------------------------------------

fn compute_monthly_returns(trades: &[ClosedTrade]) -> Vec<MonthlyReturn> {
    let mut months: std::collections::BTreeMap<String, (f64, f64, usize)> = std::collections::BTreeMap::new();

    for t in trades {
        if t.exit_date.len() >= 7 {
            let month = t.exit_date[..7].to_string();
            let entry = months.entry(month).or_insert((0.0, 0.0, 0));
            entry.0 += t.pnl_dollars;
            entry.1 += t.position_size;
            entry.2 += 1;
        }
    }

    months.into_iter().map(|(month, (pnl, invested, count))| {
        MonthlyReturn {
            month,
            pnl_dollars: pnl,
            pnl_pct: if invested > 0.0 { pnl / invested * 100.0 } else { 0.0 },
            trade_count: count,
        }
    }).collect()
}

// ---------------------------------------------------------------------------
// Equity curve (cumulative P&L by exit date)
// ---------------------------------------------------------------------------

fn compute_equity_curve(trades: &[ClosedTrade]) -> Vec<EquityPoint> {
    let mut cumulative = 0.0;
    trades.iter().map(|t| {
        cumulative += t.pnl_dollars;
        EquityPoint {
            date: t.exit_date.clone(),
            value: cumulative,
        }
    }).collect()
}

// ---------------------------------------------------------------------------
// Empty state
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Trade Journal
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct TradeJournal {
    pub trade_id: i64,
    pub journal: String,
    pub signal_breakdown: Vec<SignalEntry>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SignalEntry {
    pub dimension: String,
    pub entry_value: f64,
}

/// Get or generate a trade journal for a closed trade.
pub fn get_or_generate_journal(conn: &Connection, trade_id: i64) -> Result<TradeJournal, String> {
    // Check if journal already exists
    let existing: Option<String> = conn.query_row(
        "SELECT trade_journal FROM paper_trades WHERE id = ?1",
        [trade_id],
        |row| row.get(0),
    ).map_err(|e| e.to_string())?;

    let trade = conn.query_row(
        "SELECT pt.ticker, pt.entry_date, pt.exit_date, pt.entry_price, pt.exit_price,
                pt.position_size, pt.pnl_pct, pt.pnl, pt.signal_profile, pt.status,
                pt.confidence, e.name, pt.entity_id, pt.exit_reason, pt.entry_trigger
         FROM paper_trades pt
         LEFT JOIN entities e ON e.id = pt.entity_id
         WHERE pt.id = ?1",
        [trade_id],
        |row| Ok((
            row.get::<_, String>(0)?,  // ticker
            row.get::<_, String>(1)?,  // entry_date
            row.get::<_, Option<String>>(2)?, // exit_date
            row.get::<_, f64>(3)?,     // entry_price
            row.get::<_, Option<f64>>(4)?, // exit_price
            row.get::<_, f64>(5)?,     // position_size
            row.get::<_, Option<f64>>(6)?, // pnl_pct
            row.get::<_, Option<f64>>(7)?, // pnl
            row.get::<_, String>(8)?,  // signal_profile
            row.get::<_, String>(9)?,  // status
            row.get::<_, f64>(10)?,    // confidence
            row.get::<_, Option<String>>(11)?, // entity name
            row.get::<_, i64>(12)?,    // entity_id
            row.get::<_, Option<String>>(13)?, // exit_reason
            row.get::<_, String>(14)?, // entry_trigger
        )),
    ).map_err(|e| e.to_string())?;

    let (ticker, entry_date, exit_date, entry_price, exit_price, position_size,
         pnl_pct, pnl, signal_profile, status, _confidence, entity_name, _entity_id, exit_reason, entry_trigger) = trade;

    // Parse signal breakdown
    let signal_breakdown = parse_signal_breakdown(&signal_profile);

    // A trade sold in parts was journaled with what was left before its last sale and that
    // sale's price; tell it whole instead. Built fresh each time and not stored, so the text
    // written at the close stays as it was.
    let whole = (status != "open")
        .then(|| pulse_snapshot::whole_trade::whole_trade(conn, trade_id))
        .flatten()
        .filter(|w| w.sales > 1 || w.estimated);
    let inputs = |position_size: f64, exit_price: Option<f64>, exit_sales: u32, approx_size: bool| JournalInputs {
        ticker: &ticker,
        entity_name: entity_name.as_deref(),
        entry_date: &entry_date,
        exit_date: exit_date.as_deref(),
        entry_price,
        exit_price,
        position_size,
        approx_size,
        exit_sales,
        pnl_pct,
        pnl,
        status: &status,
        exit_reason: exit_reason.as_deref(),
        entry_trigger: &entry_trigger,
        signals: &signal_breakdown,
    };

    let journal = if let Some(w) = whole {
        generate_journal_text(&inputs(w.invested, Some(w.exit_price), w.sales, w.estimated))
    } else if let Some(existing) = existing {
        pulse_snapshot::explain::journal_as_shown(existing, &entry_trigger)
    } else {
        let generated = generate_journal_text(&inputs(position_size, exit_price, 0, false));
        // Store it
        conn.execute(
            "UPDATE paper_trades SET trade_journal = ?1 WHERE id = ?2",
            rusqlite::params![generated, trade_id],
        ).ok();
        generated
    };

    Ok(TradeJournal { trade_id, journal, signal_breakdown })
}

fn parse_signal_breakdown(profile: &str) -> Vec<SignalEntry> {
    let parsed: serde_json::Value = match serde_json::from_str(profile) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };

    SIGNAL_DIMENSIONS.iter().filter_map(|dim| {
        let val = parsed.get(dim)?.as_f64()?;
        if val > 0.01 {
            Some(SignalEntry { dimension: dim.to_string(), entry_value: val })
        } else {
            None
        }
    }).collect()
}

/// The trade a journal entry narrates.
///
/// Previously eleven positional parameters with three same-typed adjacent
/// pairs (`ticker`/`entity_name`, `entry_date`/`exit_date`,
/// `pnl_pct`/`pnl`) — swapping either member of a pair compiled cleanly and
/// produced a plausible-looking but wrong narrative.
struct JournalInputs<'a> {
    ticker: &'a str,
    entity_name: Option<&'a str>,
    entry_date: &'a str,
    exit_date: Option<&'a str>,
    entry_price: f64,
    exit_price: Option<f64>,
    position_size: f64,
    /// `position_size` is an estimate (an old trade whose earlier sales were not recorded).
    approx_size: bool,
    /// How many sales closed the trade. Above 1, `exit_price` is their average.
    exit_sales: u32,
    pnl_pct: Option<f64>,
    pnl: Option<f64>,
    status: &'a str,
    /// The rule that closed the trade (migration 036). Absent on rows closed
    /// before it existed; the status wording is the fallback then.
    exit_reason: Option<&'a str>,
    /// "convergence" or the kind of event that opened the trade.
    entry_trigger: &'a str,
    signals: &'a [SignalEntry],
}

fn generate_journal_text(t: &JournalInputs<'_>) -> String {
    let JournalInputs {
        ticker,
        entity_name,
        entry_date,
        exit_date,
        entry_price,
        exit_price,
        position_size,
        approx_size,
        exit_sales,
        pnl_pct,
        pnl,
        status,
        exit_reason: recorded_reason,
        entry_trigger,
        signals,
    } = *t;
    let mut parts = Vec::new();
    let name = entity_name.unwrap_or(ticker);

    // Entry narrative
    let top_signals: Vec<&SignalEntry> = {
        let mut sorted: Vec<&SignalEntry> = signals.iter().collect();
        sorted.sort_by(|a, b| b.entry_value.partial_cmp(&a.entry_value).unwrap_or(std::cmp::Ordering::Equal));
        sorted.into_iter().take(3).collect()
    };

    let event = pulse_snapshot::explain::entry_event(entry_trigger);
    let drivers = if let Some(event) = event {
        event.to_string()
    } else if top_signals.is_empty() {
        "convergence signals".to_string()
    } else {
        top_signals.iter()
            .map(|s| format!("{} ({:.0}%)", s.dimension, s.entry_value * 100.0))
            .collect::<Vec<_>>()
            .join(", ")
    };

    parts.push(format!(
        "Entered {} long on {} at ${:.2} driven by {}. Position size: {}${:.0}.",
        name, entry_date, entry_price, drivers, if approx_size { "about " } else { "" }, position_size,
    ));

    // Exit narrative
    if let (Some(exit_d), Some(exit_p), Some(pnl_p)) = (exit_date, exit_price, pnl_pct) {
        let holding_days = match (parse_trade_date(entry_date), parse_trade_date(exit_d)) {
            (Some(e), Some(x)) => (x - e).num_days(),
            _ => 0,
        };

        // SEV2: the DB has no close_reason column, so we can only state the reason the STATUS
        // actually encodes. stopped_out was written by the exit engine and carries a real
        // reason. A plain 'closed' row is a manual close with the reason NOT recorded — do
        // not invent "signal decay"/"profit target" (fabricated claims the data can't support).
        //
        // 'expired' used to read "the 90-day holding limit was reached". There is no such
        // limit: the calendar expiry was removed from position_management on 2026-07-15 and
        // nothing has written this status since. No row in the live ledger carries it, but an
        // older database might, and telling its owner a deleted rule closed their position is
        // exactly the fabrication the note above forbids.
        // Since migration 036 the exit engine records the rule; use it when present.
        let rule = recorded_reason
            .and_then(|r| r.split(|c: char| c.is_whitespace() || c == '(').next())
            .unwrap_or("");
        let exit_reason = match rule {
            "trailing_stop" => "the trailing stop was hit",
            "signal_decay" => "signal decay triggered an exit",
            "profit_target" => "the profit target was reached",
            "broker_stop" => "the broker stop order sold it",
            "max_hold" => "it reached the longest it is held for its signal type",
            "hard_stop_loss" => "the -15% hard stop was hit",
            "fixed_stop_loss" => "the fixed -10% stop was hit (no ATR data)",
            "manual" | "manual_not_held" => "it was closed manually",
            "closed_between_runs" => "a pending exit order filled between runs",
            _ => match status {
            "stopped_out" => "the trailing stop was hit",
            "expired" => "the retired calendar-expiry engine closed it (that rule no longer exists)",
            _ => "it was closed manually (exit reason not recorded)",
            },
        };

        let pnl_str = if let Some(pnl_d) = pnl {
            format!("{}{:.1}% (${}{:.0})",
                if pnl_p >= 0.0 { "+" } else { "" }, pnl_p,
                if pnl_d >= 0.0 { "+" } else { "" }, pnl_d)
        } else {
            format!("{}{:.1}%", if pnl_p >= 0.0 { "+" } else { "" }, pnl_p)
        };

        let sold = if exit_sales > 1 {
            format!(", sold in {exit_sales} parts at an average of ${exit_p:.2}")
        } else {
            format!(" at ${exit_p:.2}")
        };
        parts.push(format!(
            "Exited after {} days{} — {} because {}.",
            holding_days, sold, pnl_str, exit_reason,
        ));
    }

    // Signal quality assessment
    if event.is_none() && !top_signals.is_empty() {
        let strong: Vec<&&SignalEntry> = top_signals.iter().filter(|s| s.entry_value > 0.5).collect();
        if strong.len() >= 2 {
            parts.push("Multiple strong signals aligned on this trade.".to_string());
        } else if strong.len() == 1 {
            parts.push(format!("The {} signal was the primary driver.", strong[0].dimension));
        }
    }

    parts.join(" ")
}

// ---------------------------------------------------------------------------
// Empty state
// ---------------------------------------------------------------------------

fn empty_analytics(open_count: usize) -> PortfolioAnalytics {
    PortfolioAnalytics {
        total_trades: 0,
        open_count,
        win_rate: 0.0,
        loss_rate: 0.0,
        avg_win_pct: 0.0,
        avg_loss_pct: 0.0,
        profit_factor: 0.0,
        total_return_pct: 0.0,
        total_return_dollars: 0.0,
        sharpe_ratio: 0.0,
        sortino_ratio: 0.0,
        max_drawdown_pct: 0.0,
        avg_holding_days: 0.0,
        best_trade: None,
        worst_trade: None,
        signal_attribution: Vec::new(),
        sector_exposure: Vec::new(),
        monthly_returns: Vec::new(),
        equity_curve: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    /// A recorded exit rule is stated; without one the status wording is kept.
    #[test]
    fn a_journal_states_the_recorded_exit_rule() {
        let inputs = |status, exit_reason| super::JournalInputs {
            ticker: "LION", entity_name: Some("Lionsgate"),
            entry_date: "2026-09-22", exit_date: Some("2026-09-29"),
            entry_price: 11.40, exit_price: Some(10.83), position_size: 3879.57,
            approx_size: false, exit_sales: 0,
            pnl_pct: Some(-5.0), pnl: Some(-192.68), status, exit_reason, entry_trigger: "convergence", signals: &[],
        };
        let decay = super::generate_journal_text(&inputs("closed", Some("signal_decay (orig 0.36, pnl -5.6%)")));
        assert!(decay.contains("because signal decay triggered an exit"), "{decay}");
        assert!(decay.contains("Position size: $3880") && decay.contains("($-193)"), "{decay}");
        let legacy = super::generate_journal_text(&inputs("closed", None));
        assert!(legacy.contains("exit reason not recorded"), "{legacy}");
        let unknown = super::generate_journal_text(&inputs("stopped_out", Some("something_new")));
        assert!(unknown.contains("the trailing stop was hit"), "falls back to status: {unknown}");
    }

    use super::*;

    #[test]
    fn a_trade_sold_in_parts_is_journaled_whole_without_touching_the_stored_text() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE entities (id INTEGER PRIMARY KEY, name TEXT);
             CREATE TABLE paper_trades (id INTEGER PRIMARY KEY, entity_id INTEGER, ticker TEXT, direction TEXT,
                 entry_price REAL, entry_date TEXT, exit_price REAL, exit_date TEXT, position_size REAL,
                 pnl REAL, pnl_pct REAL, signal_profile TEXT, status TEXT, confidence REAL,
                 exit_reason TEXT, trade_journal TEXT, half_closed_at TEXT,
                 entry_trigger TEXT NOT NULL DEFAULT 'convergence');
             CREATE TABLE trade_events (id INTEGER PRIMARY KEY AUTOINCREMENT, trade_id INTEGER, kind TEXT,
                 price REAL, qty REAL, detail TEXT);
             INSERT INTO entities VALUES (1, 'Accenture');
             INSERT INTO paper_trades VALUES (65, 1, 'ACN', 'long', 185.382179, '2026-09-12', 239.754, '2026-11-17',
                 116.99053282446981, 2142.0843474742424, 22.54092451980171, '{}', 'stopped_out', 0.5,
                 'broker_stop (remainder after the stop sold)', 'Position size: $4752. Exited at $239.75.', '2026-10-12', 'convergence');
             INSERT INTO paper_trades VALUES (7, 1, 'ACN', 'long', 100, '2026-09-01', 110, '2026-09-10',
                 1000, 100, 10, '{}', 'closed', 0.5, 'signal_decay', 'Kept as written.', NULL, 'convergence');
             INSERT INTO trade_events (trade_id, kind, price, qty) VALUES
                 (65, 'half_close', 213.349243, 25.631077558), (65, 'stop_sale', 241.02, 25.0),
                 (65, 'close', 239.754, 0.631077558), (7, 'close', 110, 10);",
        )
        .unwrap();
        let j = get_or_generate_journal(&conn, 65).unwrap().journal;
        assert!(j.contains("Position size: $9503."), "{j}");
        assert!(
            j.contains("sold in 3 parts at an average of $227.17 — +22.5% ($+2142) because the broker stop order sold it."),
            "{j}"
        );
        let stored: String = conn.query_row("SELECT trade_journal FROM paper_trades WHERE id = 65", [], |r| r.get(0)).unwrap();
        assert_eq!(stored, "Position size: $4752. Exited at $239.75.", "the text written at the close is left alone");
        assert_eq!(get_or_generate_journal(&conn, 7).unwrap().journal, "Kept as written.", "sold in one go");
    }

    #[test]
    fn a_trade_opened_by_an_event_is_journaled_with_that_event() {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::connection::run_migrations(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO entities (id, name, name_normalized, entity_type, first_seen, last_seen)
             VALUES (1, 'Six Flags', 'six flags', 'company', '2026-09-01', '2026-09-01');
             INSERT INTO paper_trades (id, entity_id, ticker, direction, entry_price, entry_date, position_size, confidence,
                 signal_profile, status, pnl, pnl_pct, exit_price, exit_date, exit_reason, entry_trigger, trade_journal) VALUES
             (1, 1, 'FUN', 'long', 11.17, '2026-12-08', 1776, 0.5, '{\"insider\":0.0}', 'stopped_out', -356, -20.1, 8.93,
              '2026-12-15', 'broker_stop', 'insider_director_buy', 'Entered Six Flags driven by convergence signals. Position size: $1776.'),
             (2, 1, 'FUN', 'long', 11.17, '2026-12-08', 1776, 0.5, '{\"news\":0.9}', 'closed', 10, 1, 11.3,
              '2026-12-15', 'max_hold', 'news_surprise', NULL),
             (3, 1, 'FUN', 'long', 11.17, '2026-06-08', 1776, 0.5, '{}', 'closed', 10, 1, 11.3,
              '2026-06-15', 'signal_decay', 'convergence', 'Entered Six Flags driven by convergence signals. Position size: $1776.');",
        )
        .unwrap();
        let stored = |id: i64| -> String {
            conn.query_row("SELECT trade_journal FROM paper_trades WHERE id = ?1", [id], |r| r.get(0)).unwrap()
        };
        let before = stored(1);
        assert_eq!(
            get_or_generate_journal(&conn, 1).unwrap().journal,
            "Entered Six Flags driven by an outside director buying its shares. Position size: $1776."
        );
        assert_eq!(stored(1), before, "the stored text is not rewritten");
        let news = get_or_generate_journal(&conn, 2).unwrap().journal;
        assert!(news.contains("driven by a sharp change in the tone of its news."), "{news}");
        assert!(!news.contains("primary driver"), "{news}");
        assert_eq!(get_or_generate_journal(&conn, 3).unwrap().journal, stored(3), "a convergence trade reads as before");

        // The Journal page reads the same texts through the trade lists.
        let shown = |status: &str, id: i64| {
            let trades = crate::commands::trading::paper_trades_by_status(&conn, status).unwrap();
            trades.into_iter().find(|t| t.id == id).unwrap().trade_journal.unwrap()
        };
        assert!(shown("stopped_out", 1).contains("driven by an outside director buying its shares."));
        assert_eq!(shown("closed", 3), stored(3));
    }

    #[test]
    fn parse_trade_date_handles_both_shapes() {
        // Date-only (the 3 rows that used to work).
        let d1 = parse_trade_date("2026-04-15").unwrap();
        // Full timestamp (the 6 rows the old parser silently rejected → "0 days").
        let d2 = parse_trade_date("2026-06-08T21:17:52").unwrap();
        assert_eq!((d2 - d1).num_days(), 54);
    }

    #[test]
    fn parse_trade_date_timestamped_hold_is_nonzero() {
        // Regression for SEV3: id 1 held 9 days but journaled "0 days" under the old parser.
        let entry = parse_trade_date("2026-04-15T15:41:05").unwrap();
        let exit = parse_trade_date("2026-04-24T08:18:39").unwrap();
        assert_eq!((exit - entry).num_days(), 9);
    }

    #[test]
    fn parse_trade_date_rejects_garbage() {
        assert!(parse_trade_date("not-a-date").is_none());
        assert!(parse_trade_date("").is_none());
    }

    #[test]
    fn closed_trades_skip_merged_rows_and_use_booked_dollars() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE entities (id INTEGER PRIMARY KEY, sector TEXT);
             CREATE TABLE paper_trades (
                id INTEGER PRIMARY KEY, entity_id INTEGER, ticker TEXT, entry_price REAL, entry_date TEXT,
                exit_price REAL, exit_date TEXT, position_size REAL, pnl REAL, pnl_pct REAL,
                realized_pnl REAL, signal_profile TEXT, status TEXT, exit_reason TEXT);
             -- a half-closed trade: 86 dollars left of the position, -360.85 booked, -8.8% on the last leg
             INSERT INTO paper_trades VALUES (1, NULL, 'BG', 100, '2026-09-01', 91, '2026-09-10', 86, -360.85, -8.8, -360.85, '{}', 'closed', 'trailing_stop');
             -- the ledger repair left this scale-in fragment behind
             INSERT INTO paper_trades VALUES (2, NULL, 'INTC', 65, '2026-04-16', 107, '2026-05-01', 0.19, 0.12, 65.1, NULL, '{}', 'expired', 'merged_into_1');",
        )
        .unwrap();
        let trades = get_closed_trades(&conn).unwrap();
        assert_eq!(trades.len(), 1);
        assert!((trades[0].pnl_dollars - -360.85).abs() < 1e-9, "{}", trades[0].pnl_dollars);
    }
}
