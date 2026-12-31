/// Outcome of persisting one piece of position state.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum StateWrite {
    Persisted,
    /// The statement ran but matched no `paper_trades` row.
    NoRowMatched,
    Failed,
}

/// Classify a position-state UPDATE.
///
/// Both call sites used `.ok()`, which throws the Result away. For the trailing
/// stop that is the difference between a protected position and an unprotected
/// one: the caller computes a new stop, the write fails, the stored stop stays
/// where it was, and nothing anywhere says so. `Ok(0)` is just as bad as `Err` —
/// it means the trade row was not matched, so the state was never persisted.
pub(crate) fn classify_state_write(result: &rusqlite::Result<usize>) -> StateWrite {
    match result {
        Ok(0) => StateWrite::NoRowMatched,
        Ok(_) => StateWrite::Persisted,
        Err(_) => StateWrite::Failed,
    }
}

/// Run a position-state UPDATE, warning instead of discarding the Result.
fn persist_state(result: rusqlite::Result<usize>, what: &str, trade_id: i64) -> bool {
    match classify_state_write(&result) {
        StateWrite::Persisted => true,
        StateWrite::NoRowMatched => {
            tracing::warn!(
                "{} UPDATE matched no paper_trades row (id={}) — position state NOT persisted",
                what, trade_id
            );
            false
        }
        StateWrite::Failed => {
            let e = result.unwrap_err();
            tracing::warn!("{} UPDATE failed for trade {}: {}", what, trade_id, e);
            false
        }
    }
}

use rusqlite::Connection;

// Position management: ATR-based trailing stops, profit targets, signal decay.
//
// Every trade also has a maximum hold by signal type (2026-10-08,
// `event_signals::max_hold_days`, enforced in pipeline/trading.rs). The
// trailing stop is flat (does not tighten with age) so short-term volatility
// doesn't shake out a long-term thesis.
// - Trailing stop at 3x ATR below high-water mark (flat, no time-based tightening)
// - Profit target at 3x ATR from entry (close 50%)
// - Signal decay: close if convergence score drops below threshold

/// What to do with a position.
///
/// (A `TightenStop` variant was removed 2026-07-15 — it was never constructed;
/// `evaluate_position` writes the trailing stop directly and returns Hold/Close*.)
#[derive(Debug)]
pub enum PositionAction {
    Hold,
    CloseAll { reason: String },
    CloseHalf { reason: String },
}

/// A price bar older than this says nothing about today's volatility.
///
/// `entity_prices` retains rows for tickers that have stopped updating. Only
/// ~200 of its ~1190 tickers can be quoted on any given day (see
/// `market_prices::DAILY_PRICE_SLOTS`), so coverage rotates and names drop out:
/// measured 2026-08-17, 161 tickers were stale table-wide, and among the names
/// that had actually signalled convergence, 14 were stale and 15 had never been
/// priced at all. Without a date bound, `compute_atr` will happily build a 3x
/// ATR trailing stop out of ten-week-old candles, and `evaluate_position` never
/// reaches its documented `atr <= 0.0` fallback because rows do exist. 45 days
/// leaves room for holidays and gaps while still covering a 14-day window.
pub const ATR_MAX_STALENESS_DAYS: i64 = 45;

/// Compute Average True Range (ATR) from recent price data.
/// ATR = EMA of True Range over `period` days.
/// True Range = max(high-low, abs(high-prev_close), abs(low-prev_close))
///
/// Returns 0.0 — meaning "no ATR", not "zero volatility" — when the data
/// cannot support one: no bars inside the freshness window, or too few of
/// them. Callers must treat 0.0 as the no-ATR fallback, never as a stop
/// distance.
pub fn compute_atr(conn: &Connection, ticker: &str, period: usize) -> f64 {
    let cutoff = (chrono::Local::now() - chrono::Duration::days(ATR_MAX_STALENESS_DAYS))
        .format("%Y-%m-%d")
        .to_string();

    let mut stmt = match conn.prepare(
        "SELECT high, low, close FROM entity_prices
         WHERE ticker = ?1 AND date >= ?2 AND high IS NOT NULL AND low IS NOT NULL
         ORDER BY date DESC LIMIT ?3"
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

    // A handful of fresh bars is not a 14-day ATR. Two candles yield a single
    // true range, and one quiet day would put the 3x trailing stop within
    // pennies of the high-water mark — an instant exit on noise. Below half
    // the period, report no ATR and let the fixed stop take over.
    if candles.len() < period / 2 + 1 {
        return 0.0;
    }

    // Candles are in reverse chronological order — reverse for calculation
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

    // Simple moving average (SMA) for ATR — good enough, avoids EMA complexity
    true_ranges.iter().sum::<f64>() / true_ranges.len() as f64
}

/// Stop distances for a long position. Most trades use `STANDARD`; insider
/// director buys hold for months and only paid with a looser stop in the
/// 2018-2026 backtest (`research/event-backtest`): a 3x ATR trail cut them
/// to nothing, 6x ATR with a -30% floor kept the edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExitRules {
    /// Trailing stop distance below the high-water mark, in ATRs.
    pub atr_mult: f64,
    /// Close everything at this loss (%), whatever the ATR.
    pub hard_stop_pct: f64,
    /// Stop without ATR data (%).
    pub fixed_stop_pct: f64,
    /// Close half at 3x ATR of profit.
    pub take_half: bool,
}

impl ExitRules {
    pub const STANDARD: ExitRules = ExitRules { atr_mult: 3.0, hard_stop_pct: 15.0, fixed_stop_pct: 10.0, take_half: true };
    pub const LOOSE: ExitRules = ExitRules { atr_mult: 6.0, hard_stop_pct: 30.0, fixed_stop_pct: 20.0, take_half: false };

    /// The rules for a trade's `entry_trigger`.
    pub fn for_trigger(trigger: &str) -> ExitRules {
        if trigger == crate::event_signals::INSIDER_DIRECTOR { ExitRules::LOOSE } else { ExitRules::STANDARD }
    }
}

/// Evaluate an open position and decide what to do.
///
/// The max hold is applied by the caller. Returns a `PositionAction`
/// based on:
/// - ATR-based trailing stop, flat 3x ATR regardless of how long it's been held
/// - Profit target at 3x ATR
/// - Hard stop-loss at -15% (safety net if ATR is too wide)
#[cfg(test)]
pub fn evaluate_position(
    conn: &Connection,
    trade_id: i64,
    ticker: &str,
    entry_price: f64,
    current_price: f64,
) -> PositionAction {
    evaluate_position_with(conn, trade_id, ticker, entry_price, current_price, &ExitRules::STANDARD)
}

/// `evaluate_position` with this trade's `ExitRules`.
pub fn evaluate_position_with(
    conn: &Connection,
    trade_id: i64,
    ticker: &str,
    entry_price: f64,
    current_price: f64,
    rules: &ExitRules,
) -> PositionAction {
    if current_price <= 0.0 || entry_price <= 0.0 {
        return PositionAction::Hold;
    }

    let pnl_pct = ((current_price - entry_price) / entry_price) * 100.0;

    // Hard stop-loss safety net (-15% standard, in case ATR is very wide)
    if pnl_pct <= -rules.hard_stop_pct {
        return PositionAction::CloseAll {
            reason: format!("hard_stop_loss ({:.1}%)", pnl_pct),
        };
    }

    // Compute ATR for this ticker
    let atr = compute_atr(conn, ticker, 14);
    if atr <= 0.0 {
        // No ATR data — fall back to fixed stop-loss (the max hold is the caller's). The
        // peak is still recorded: without it, the trail that starts once the 8th price bar
        // arrives would begin from today's price and forget a run-up made before.
        track_extreme(conn, trade_id, entry_price, current_price, false);
        if pnl_pct <= -rules.fixed_stop_pct {
            return PositionAction::CloseAll {
                reason: format!("fixed_stop_loss ({:.1}%, no ATR data)", pnl_pct),
            };
        }
        return PositionAction::Hold;
    }

    // Get or compute high-water mark
    let hwm: f64 = conn
        .query_row(
            "SELECT COALESCE(high_water_mark, entry_price) FROM paper_trades WHERE id = ?1",
            [trade_id],
            |row| row.get(0),
        )
        .unwrap_or(entry_price)
        .max(current_price);

    // Update high-water mark in DB
    if current_price > hwm - 0.001 {
        persist_state(
            conn.execute(
                "UPDATE paper_trades SET high_water_mark = ?1 WHERE id = ?2",
                rusqlite::params![current_price, trade_id],
            ),
            "high_water_mark",
            trade_id,
        );
    }

    // Flat trailing stop — does not tighten with age (long-term design:
    // short-term volatility shouldn't shake out a long-term thesis).
    let atr_mult = rules.atr_mult;
    let trailing_stop = hwm - (atr * atr_mult);

    // Update trailing_stop in DB
    persist_state(
        conn.execute(
            "UPDATE paper_trades SET trailing_stop = ?1 WHERE id = ?2",
            rusqlite::params![trailing_stop, trade_id],
        ),
        "trailing_stop",
        trade_id,
    );

    // Check trailing stop
    if current_price <= trailing_stop {
        return PositionAction::CloseAll {
            reason: format!(
                "trailing_stop ({:.1}%, ATR={:.2}, mult={:.1}x, hwm={:.2}, stop={:.2})",
                pnl_pct, atr, atr_mult, hwm, trailing_stop
            ),
        };
    }

    // Profit target: close half at 3x ATR from entry
    let profit_target = entry_price + (atr * 3.0);
    if rules.take_half && current_price >= profit_target && pnl_pct >= 10.0 {
        return PositionAction::CloseHalf {
            reason: format!(
                "profit_target ({:.1}%, target={:.2}, 3x ATR from entry)",
                pnl_pct, profit_target
            ),
        };
    }

    PositionAction::Hold
}

/// Keep the trade's high-water mark (the low for a short) current. Called when there is no ATR
/// yet, so the trailing stop that follows starts from the real peak.
fn track_extreme(conn: &Connection, trade_id: i64, entry_price: f64, current_price: f64, short: bool) {
    let stored: f64 = conn
        .query_row(
            "SELECT COALESCE(high_water_mark, entry_price) FROM paper_trades WHERE id = ?1",
            [trade_id],
            |row| row.get(0),
        )
        .unwrap_or(entry_price);
    let better = if short { current_price < stored } else { current_price > stored };
    if better {
        persist_state(
            conn.execute(
                "UPDATE paper_trades SET high_water_mark = ?1 WHERE id = ?2",
                rusqlite::params![current_price, trade_id],
            ),
            "high_water_mark",
            trade_id,
        );
    }
}

/// The stop the broker should hold for a position: the same levels
/// `evaluate_position` checks each run, so the broker sells at the moment this
/// code would have — not up to an hour (or a gap) later.
///
/// With an ATR it is the trailing stop, `hwm - 3*ATR`, but never below the
/// -15% hard stop. Without one it is the fixed -10% stop.
#[cfg(test)]
pub fn stop_level_from(entry_price: f64, high_water_mark: f64, atr: f64) -> f64 {
    stop_level_from_with(entry_price, high_water_mark, atr, &ExitRules::STANDARD)
}

/// `stop_level_from` with this trade's `ExitRules`.
pub fn stop_level_from_with(entry_price: f64, high_water_mark: f64, atr: f64, rules: &ExitRules) -> f64 {
    if entry_price.is_nan() || entry_price <= 0.0 {
        return 0.0;
    }
    if atr > 0.0 && atr.is_finite() {
        let hwm = if high_water_mark.is_finite() { high_water_mark.max(entry_price) } else { entry_price };
        (hwm - atr * rules.atr_mult).max(entry_price * (1.0 - rules.hard_stop_pct / 100.0))
    } else {
        entry_price * (1.0 - rules.fixed_stop_pct / 100.0)
    }
}

/// `stop_level_from` with this trade's stored high-water mark and current ATR.
/// Call after `evaluate_position`, which moves the high-water mark.
pub fn broker_stop_level(conn: &Connection, trade_id: i64, ticker: &str, entry_price: f64, rules: &ExitRules) -> f64 {
    let hwm: f64 = conn
        .query_row(
            "SELECT COALESCE(high_water_mark, entry_price) FROM paper_trades WHERE id = ?1",
            [trade_id],
            |row| row.get(0),
        )
        .unwrap_or(entry_price);
    stop_level_from_with(entry_price, hwm, compute_atr(conn, ticker, 14), rules)
}

/// `evaluate_position` for a short: the mirror image. The best price is the
/// lowest one seen (kept in `high_water_mark`, which for a short is its
/// low-water mark), the trailing stop sits 3x ATR above it, the hard stop at
/// +15% against the entry, and half is covered at 3x ATR of profit.
pub fn evaluate_short(
    conn: &Connection,
    trade_id: i64,
    ticker: &str,
    entry_price: f64,
    current_price: f64,
) -> PositionAction {
    if current_price <= 0.0 || entry_price <= 0.0 {
        return PositionAction::Hold;
    }
    let pnl_pct = ((entry_price - current_price) / entry_price) * 100.0;
    if pnl_pct <= -15.0 {
        return PositionAction::CloseAll { reason: format!("hard_stop_loss ({:.1}%, short)", pnl_pct) };
    }
    let atr = compute_atr(conn, ticker, 14);
    if atr <= 0.0 {
        track_extreme(conn, trade_id, entry_price, current_price, true);
        if pnl_pct <= -10.0 {
            return PositionAction::CloseAll {
                reason: format!("fixed_stop_loss ({:.1}%, short, no ATR data)", pnl_pct),
            };
        }
        return PositionAction::Hold;
    }
    let lwm: f64 = conn
        .query_row(
            "SELECT COALESCE(high_water_mark, entry_price) FROM paper_trades WHERE id = ?1",
            [trade_id],
            |row| row.get(0),
        )
        .unwrap_or(entry_price)
        .min(entry_price)
        .min(current_price);
    if current_price < lwm + 0.001 {
        persist_state(
            conn.execute(
                "UPDATE paper_trades SET high_water_mark = ?1 WHERE id = ?2",
                rusqlite::params![current_price, trade_id],
            ),
            "high_water_mark",
            trade_id,
        );
    }
    let trailing_stop = lwm + atr * 3.0;
    persist_state(
        conn.execute(
            "UPDATE paper_trades SET trailing_stop = ?1 WHERE id = ?2",
            rusqlite::params![trailing_stop, trade_id],
        ),
        "trailing_stop",
        trade_id,
    );
    if current_price >= trailing_stop {
        return PositionAction::CloseAll {
            reason: format!(
                "trailing_stop ({:.1}%, short, ATR={:.2}, low={:.2}, stop={:.2})",
                pnl_pct, atr, lwm, trailing_stop
            ),
        };
    }
    let profit_target = entry_price - atr * 3.0;
    if current_price <= profit_target && pnl_pct >= 10.0 {
        return PositionAction::CloseHalf {
            reason: format!("profit_target ({:.1}%, short, target={:.2}, 3x ATR from entry)", pnl_pct, profit_target),
        };
    }
    PositionAction::Hold
}

/// The buy stop the broker should hold for a short: `low + 3*ATR`, never
/// above the +15% hard stop; +10% without an ATR.
pub fn cover_stop_level_from(entry_price: f64, low_water_mark: f64, atr: f64) -> f64 {
    if entry_price.is_nan() || entry_price <= 0.0 {
        return 0.0;
    }
    if atr > 0.0 && atr.is_finite() {
        let lwm = if low_water_mark.is_finite() && low_water_mark > 0.0 { low_water_mark.min(entry_price) } else { entry_price };
        (lwm + atr * 3.0).min(entry_price * 1.15)
    } else {
        entry_price * 1.10
    }
}

/// `cover_stop_level_from` with this short's stored low and current ATR.
/// Call after `evaluate_short`, which moves the low.
pub fn broker_cover_stop_level(conn: &Connection, trade_id: i64, ticker: &str, entry_price: f64) -> f64 {
    let lwm: f64 = conn
        .query_row(
            "SELECT COALESCE(high_water_mark, entry_price) FROM paper_trades WHERE id = ?1",
            [trade_id],
            |row| row.get(0),
        )
        .unwrap_or(entry_price);
    cover_stop_level_from(entry_price, lwm, compute_atr(conn, ticker, 14))
}

/// How old a `cross_signals` row may be and still count as this ticker's
/// current reading.
///
/// Signals recompute daily, so one missed day must not read as decay — but a
/// ticker that has dropped out of the topic set for three days genuinely has no
/// current signal, and the old query had no bound at all: it would happily
/// return a reading from months earlier as "current".
const SIGNAL_STALE_AFTER_DAYS: i64 = 3;

/// Trading days a trade is held before signal decay may close it. Of 20
/// decay exits up to 2026-10-08, 6 came within a week of the buy, on the
/// day-to-day noise of a score that had just crossed the line; the scorecard
/// measures signals over 10 days, so a week is the least a thesis gets.
pub const DECAY_MIN_HELD_DAYS: i64 = 5;

/// Whether signal decay may close this trade now. Only convergence longs
/// have a compound score to decay from; event trades end on their maximum
/// hold instead.
pub fn decay_allowed(trigger: &str, short: bool, held_days: i64) -> bool {
    trigger == "convergence" && !short && held_days >= DECAY_MIN_HELD_DAYS
}

/// The share of a normal day's signal output the recent window must reach before
/// a missing reading may be believed.
///
/// Deliberately low. This is a catastrophe detector, not a quality bar: it must
/// fire on "the pipeline is broken", not on "today was quiet". Erring low means
/// occasionally holding a position a day longer; erring high means selling the
/// book because the fetcher had a bad morning.
const MIN_HEALTHY_OUTPUT_FRACTION: f64 = 0.25;

/// Whether the pipeline is producing enough signal output to believe an absence.
///
/// `history` is one row count per day the pipeline wrote anything in the last 30
/// days; the median of those is "a normal day". An existence check is not enough
/// — a degraded run that writes 20 rows where 500 is normal satisfies it while
/// leaving almost every ticker unscored, and every unscored open position then
/// reads as fully decayed.
///
/// With no history at all (cold start, fresh DB) this returns false: nothing is
/// known about normal, so nothing may be concluded from an absence.
pub(crate) fn pipeline_output_is_healthy(recent_rows: i64, history: &[i64]) -> bool {
    let mut days: Vec<i64> = history.iter().copied().filter(|&c| c > 0).collect();
    if days.is_empty() {
        return false;
    }
    days.sort_unstable();
    let median = days[days.len() / 2] as f64;
    recent_rows as f64 >= median * MIN_HEALTHY_OUTPUT_FRACTION
}

/// Whether an open position's entry thesis has decayed.
///
/// Split out from the queries so the three-way decision is testable, because
/// the interesting case is not arithmetic — it is telling "this ticker went
/// quiet" apart from "the pipeline produced nothing for anyone".
///
/// `latest_fresh` is `None` when this ticker has no reading inside the staleness
/// window. That is real decay: `unwrap_or(0.0)` in the original already encoded
/// the intent that no signal means zero, it just never noticed that a
/// months-old row is no signal.
///
/// `pipeline_ran_recently` is the guard that makes the above safe. Pulse's fetch
/// pipeline dies for days at a time — Groq IP blocks (2026-07-03..12,
/// 2026-08-08..13) and the model decommission that produced no briefing from
/// 2026-08-16 to 2026-08-22. During those windows NO ticker has a fresh row.
/// Without this flag, the first run after an outage would read every open
/// position as fully decayed and liquidate the entire book on the strength of
/// the pipeline being broken. An outage is missing information, not a sell
/// signal, so decay abstains until the pipeline is producing again.
pub(crate) fn signal_has_decayed(
    original_score: f64,
    latest_fresh: Option<f64>,
    pipeline_ran_recently: bool,
) -> bool {
    if !pipeline_ran_recently {
        return false;
    }
    // Signal has decayed if score dropped to less than 30% of original
    // OR below absolute minimum of 0.05
    latest_fresh.unwrap_or(0.0) < (original_score * 0.3).max(0.05)
}

/// Check if the convergence signal has decayed for an open position.
/// Returns true if the position should be closed due to signal loss.
pub fn check_signal_decay(
    conn: &Connection,
    ticker: &str,
    original_score: f64,
) -> bool {
    let window = format!("-{} days", SIGNAL_STALE_AFTER_DAYS);

    // This ticker's current reading, or None if its freshest row is stale.
    let latest_fresh: Option<f64> = conn
        .query_row(
            "SELECT cs.compound_score FROM cross_signals cs
             WHERE cs.ticker = ?1 AND cs.computed_at >= date('now', ?2)
             ORDER BY cs.computed_at DESC LIMIT 1",
            rusqlite::params![ticker, &window],
            |row| row.get(0),
        )
        .ok();

    // Did the pipeline produce a NORMAL amount of output in that window?
    //
    // Existence is not enough. A degraded run reaches the cross-signals stage
    // with few topics and writes tens of rows where a healthy day writes
    // hundreds — which is exactly the shape of the 2026-08-17..22 outage, where
    // `stories` kept trickling in at 1–46/day against a normal 205–911. Under an
    // existence check that reads as "pipeline ran", and every open position whose
    // ticker missed the cut gets `latest_fresh = None` and is sold. That is the
    // whole-book liquidation this guard exists to prevent, produced by the guard.
    let recent_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM cross_signals WHERE computed_at >= date('now', ?1)",
            rusqlite::params![&window],
            |row| row.get(0),
        )
        .unwrap_or(0);
    let history: Vec<i64> = conn
        .prepare(
            "SELECT COUNT(*) FROM cross_signals
             WHERE computed_at >= date('now', '-30 days')
             GROUP BY date(computed_at)",
        )
        .ok()
        .map(|mut stmt| {
            stmt.query_map([], |row| row.get(0))
                .ok()
                .map(|rows| rows.filter_map(|r| r.ok()).collect::<Vec<_>>())
                .unwrap_or_default()
        })
        .unwrap_or_default();
    let pipeline_ran_recently = pipeline_output_is_healthy(recent_rows, &history);

    if !pipeline_ran_recently {
        tracing::warn!(
            "Signal decay: abstaining for {} — only {} cross_signals rows in the last {} days, \
             so a missing reading means the pipeline is degraded, not that the thesis died",
            ticker, recent_rows, SIGNAL_STALE_AFTER_DAYS
        );
    }

    signal_has_decayed(original_score, latest_fresh, pipeline_ran_recently)
}

/// The journal's "because ..." for an exit reason as the exit path writes it
/// ("trailing_stop (-4.2%, ...)", "signal_decay (orig 0.40, ...)", ...). It
/// used to be guessed from the row status, so any profitable close read
/// "profit target was reached", signal-decay exits included.
pub(crate) fn describe_exit(reason: &str) -> String {
    const KNOWN: [(&str, &str); 9] = [
        ("trailing_stop", "the trailing stop was hit"),
        ("hard_stop", "the hard stop-loss was hit"),
        ("fixed_stop", "the fixed stop-loss was hit"),
        ("broker_stop", "the broker stop order sold it"),
        ("signal_decay", "the signal behind it faded"),
        ("max_hold", "it reached the longest it is held for its signal type"),
        ("profit_target", "the profit target was reached"),
        ("closed_between_runs", "it was sold outside Pulse's own runs"),
        ("reconcile", "it was missing at the broker and was reconciled"),
    ];
    KNOWN
        .iter()
        .find(|(prefix, _)| reason.starts_with(prefix))
        .map(|(_, text)| text.to_string())
        .unwrap_or_else(|| if reason.is_empty() { "the position was closed".to_string() } else { format!("it closed ({reason})") })
}

/// Write a human-readable trade journal entry on close.
///
/// Moved here from calibration.rs (2026-07-15): it is a position-lifecycle
/// concern that must fire from the SINGLE exit authority (Phase 13.6
/// `manage_open_positions`). Calibration used to call it, but calibration is
/// now measure-only and no longer closes trades — so this lives with the exit
/// path that actually closes them, or new closes stop producing journal text
/// (the Portfolio exit-reasons feature depends on it).
#[allow(clippy::too_many_arguments)]
pub fn generate_trade_journal(
    conn: &Connection, trade_id: i64, ticker: &str,
    entry_date: &str, exit_date: &str,
    entry_price: f64, exit_price: f64,
    position_size: f64, pnl_pct: f64, pnl_dollars: f64,
    exit_reason: &str,
) {
    // Get signal profile and entity name
    let profile: String = conn.query_row(
        "SELECT signal_profile FROM paper_trades WHERE id = ?1",
        [trade_id], |row| row.get(0),
    ).unwrap_or_default();

    let entity_name: Option<String> = conn.query_row(
        "SELECT e.name FROM paper_trades pt JOIN entities e ON e.id = pt.entity_id WHERE pt.id = ?1",
        [trade_id], |row| row.get(0),
    ).ok();

    let name = entity_name.as_deref().unwrap_or(ticker);

    // Parse top signals
    let mut top_signals: Vec<(String, f64)> = Vec::new();
    if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&profile) {
        let dims = ["insider", "institutional", "news", "government", "search", "patent", "supply_chain", "political"];
        for dim in dims {
            if let Some(val) = parsed.get(dim).and_then(|v| v.as_f64())
                && val > 0.05 { top_signals.push((dim.to_string(), val)); }
        }
    }
    top_signals.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    top_signals.truncate(3);

    let trigger: String = conn
        .query_row("SELECT entry_trigger FROM paper_trades WHERE id = ?1", [trade_id], |r| r.get(0))
        .unwrap_or_else(|_| "convergence".to_string());

    // Build narrative
    let drivers = if let Some(event) = pulse_snapshot::explain::entry_event(&trigger) {
        event.to_string()
    } else if top_signals.is_empty() {
        "convergence signals".to_string()
    } else {
        top_signals.iter()
            .map(|(d, v)| format!("{} ({:.0}%)", d, v * 100.0))
            .collect::<Vec<_>>()
            .join(", ")
    };

    // Entry dates carry a time ("2026-09-30T09:33:20"); parsing the whole
    // string as a date failed and every journal said "after 0 days".
    let day = |d: &str| chrono::NaiveDate::parse_from_str(d.get(..10).unwrap_or(d), "%Y-%m-%d");
    let holding_days = day(entry_date)
        .and_then(|e| day(exit_date).map(|x| (x - e).num_days()))
        .unwrap_or(0);

    let exit_reason = describe_exit(exit_reason);

    let direction: String = conn
        .query_row("SELECT COALESCE(direction, 'long') FROM paper_trades WHERE id = ?1", [trade_id], |r| r.get(0))
        .unwrap_or_else(|_| "long".to_string());
    let journal = format!(
        "Entered {} {} on {} at ${:.2} driven by {}. Position size: ${:.0}. \
         Exited after {} days at ${:.2} — {}{:.1}% (${}{:.0}) because {}.",
        name, direction, entry_date, entry_price, drivers, position_size,
        holding_days, exit_price,
        if pnl_pct >= 0.0 { "+" } else { "" }, pnl_pct,
        if pnl_dollars >= 0.0 { "+" } else { "" }, pnl_dollars,
        exit_reason,
    );

    conn.execute(
        "UPDATE paper_trades SET trade_journal = ?1 WHERE id = ?2",
        rusqlite::params![journal, trade_id],
    ).ok();
}

#[cfg(test)]
mod atr_recency_tests {
    use super::*;

    /// A ticker with `count` daily bars, the newest `age_days` old.
    /// Each bar has a 2.00-wide high/low range, so a healthy ATR is ~2.00.
    ///
    /// Counted in calendar days, not in 24-hour steps back from this moment: the
    /// day the clocks go back is 25 hours long, so late in the evening two steps
    /// landed on it and the second insert broke the one-bar-per-day rule.
    fn seed(conn: &Connection, ticker: &str, count: i64, age_days: i64) {
        let today = chrono::Local::now().date_naive();
        for i in 0..count {
            let date = (today - chrono::Duration::days(age_days + i)).format("%Y-%m-%d").to_string();
            conn.execute(
                "INSERT INTO entity_prices (ticker, date, high, low, close)
                 VALUES (?1, ?2, 101.0, 99.0, 100.0)",
                rusqlite::params![ticker, date],
            )
            .unwrap();
        }
    }

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE entity_prices (
                ticker TEXT NOT NULL, date TEXT NOT NULL,
                high REAL, low REAL, close REAL NOT NULL,
                UNIQUE(ticker, date));",
        )
        .unwrap();
        conn
    }

    #[test]
    fn a_ticker_that_stopped_updating_reports_no_atr() {
        let conn = db();
        // 20 bars, but the newest is 73 days old — the real INTC/META shape:
        // last bar 2026-06-03 while the table's max date was 2026-08-15.
        seed(&conn, "STALE", 20, 73);
        assert_eq!(
            compute_atr(&conn, "STALE", 14),
            0.0,
            "ten-week-old candles must not set a live trailing stop"
        );
    }

    #[test]
    fn too_few_fresh_bars_report_no_atr() {
        let conn = db();
        // Fresh, but only 4 bars — under half the 14-day period. A 3-true-range
        // average is not an ATR, and a thin one puts the 3x stop on top of the
        // high-water mark.
        seed(&conn, "SPARSE", 4, 1);
        assert_eq!(compute_atr(&conn, "SPARSE", 14), 0.0);
    }

    #[test]
    fn a_currently_traded_ticker_still_gets_its_atr() {
        let conn = db();
        seed(&conn, "FRESH", 20, 1);
        let atr = compute_atr(&conn, "FRESH", 14);
        assert!(
            (atr - 2.0).abs() < 0.001,
            "expected the 2.00 daily range, got {atr}"
        );
    }

    #[test]
    fn stale_bars_do_not_pad_out_a_sparse_fresh_window() {
        let conn = db();
        // 3 fresh bars plus 20 ancient ones. Unbounded, the query would fill
        // its LIMIT from the old rows and return a confident ATR.
        seed(&conn, "MIXED", 3, 1);
        seed(&conn, "MIXED", 20, 200);
        assert_eq!(compute_atr(&conn, "MIXED", 14), 0.0);
    }

    #[test]
    fn a_short_trails_its_low_and_stops_above_it() {
        let conn = db();
        conn.execute_batch(
            "CREATE TABLE paper_trades (id INTEGER PRIMARY KEY,
                entry_price REAL, high_water_mark REAL, trailing_stop REAL);
             INSERT INTO paper_trades (id, entry_price, high_water_mark) VALUES (1, 100.0, 100.0);",
        )
        .unwrap();
        seed(&conn, "SHRT", 20, 1); // ATR 2.00
        // Falls to 92 (+8%, under the profit target's 10%): the low moves
        // down, the stop follows to 98.
        assert!(matches!(evaluate_short(&conn, 1, "SHRT", 100.0, 92.0), PositionAction::Hold));
        let (low, stop): (f64, f64) =
            conn.query_row("SELECT high_water_mark, trailing_stop FROM paper_trades", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((low, stop), (92.0, 98.0));
        // Back up to 97: still under the stop, and the low stays at 92.
        assert!(matches!(evaluate_short(&conn, 1, "SHRT", 100.0, 97.0), PositionAction::Hold));
        // 98.5 is above it: cover.
        match evaluate_short(&conn, 1, "SHRT", 100.0, 98.5) {
            PositionAction::CloseAll { reason } => assert!(reason.starts_with("trailing_stop"), "{reason}"),
            other => panic!("expected the trailing stop, got {other:?}"),
        }
        // Down 11%, past 3 ATR: cover half.
        assert!(matches!(evaluate_short(&conn, 1, "SHRT", 100.0, 89.0), PositionAction::CloseHalf { .. }));
        // A 16% rise is the hard stop whatever the trail says.
        match evaluate_short(&conn, 1, "SHRT", 100.0, 116.0) {
            PositionAction::CloseAll { reason } => assert!(reason.starts_with("hard_stop"), "{reason}"),
            other => panic!("expected the hard stop, got {other:?}"),
        }
        // The broker's buy stop: low + 3 ATR, never above +15%; +10% with no ATR.
        assert_eq!(cover_stop_level_from(100.0, 90.0, 2.0), 96.0);
        assert!((cover_stop_level_from(100.0, 100.0, 10.0) - 115.0).abs() < 1e-9);
        assert!((cover_stop_level_from(100.0, 95.0, 0.0) - 110.0).abs() < 1e-9);
    }

    #[test]
    fn no_atr_falls_back_to_the_fixed_stop_not_an_instant_exit() {
        let conn = db();
        conn.execute_batch(
            "CREATE TABLE paper_trades (id INTEGER PRIMARY KEY,
                entry_price REAL, high_water_mark REAL, trailing_stop REAL);
             INSERT INTO paper_trades (id, entry_price) VALUES (1, 100.0);",
        )
        .unwrap();
        seed(&conn, "STALE", 20, 73);

        // Down 5% on a stale ticker: hold, because there is no ATR to stop on.
        assert!(matches!(
            evaluate_position(&conn, 1, "STALE", 100.0, 95.0),
            PositionAction::Hold
        ));
        // Down 12%: the documented fixed -10% fallback, not a trailing stop.
        match evaluate_position(&conn, 1, "STALE", 100.0, 88.0) {
            PositionAction::CloseAll { reason } => {
                assert!(reason.starts_with("fixed_stop_loss"), "got {reason}")
            }
            other => panic!("expected the no-ATR fixed stop, got {other:?}"),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_signal_decay_threshold() {
        // Original score 0.5 → decay if current < 0.15 (30% of 0.5)
        let threshold = (0.5 * 0.3_f64).max(0.05);
        assert!((threshold - 0.15).abs() < 0.001);

        // Original score 0.1 → decay if current < 0.05 (absolute minimum)
        let threshold = (0.1 * 0.3_f64).max(0.05);
        assert!((threshold - 0.05).abs() < 0.001);
    }
}

#[cfg(test)]
mod signal_decay_tests {
    use super::{check_signal_decay, decay_allowed, pipeline_output_is_healthy, signal_has_decayed, DECAY_MIN_HELD_DAYS};
    use rusqlite::Connection;

    #[test]
    fn decay_waits_a_week_and_only_applies_to_convergence_longs() {
        assert!(!decay_allowed("convergence", false, DECAY_MIN_HELD_DAYS - 1));
        assert!(decay_allowed("convergence", false, DECAY_MIN_HELD_DAYS));
        assert!(!decay_allowed("news_surprise", false, 30));
        assert!(!decay_allowed("convergence", true, 30));
    }

    const ORIG: f64 = 0.3408; // AIRI's stored entry score; threshold is 0.1022

    #[test]
    fn a_healthy_current_signal_holds_the_position() {
        assert!(!signal_has_decayed(ORIG, Some(0.32), true));
    }

    #[test]
    fn a_collapsed_current_signal_closes_it() {
        assert!(signal_has_decayed(ORIG, Some(0.05), true));
    }

    /// The half the old query got wrong. A ticker with no reading inside the
    /// window has no signal, and no signal is decay — `unwrap_or(0.0)` always
    /// meant that, it just never noticed a months-old row was not a reading.
    #[test]
    fn a_ticker_that_went_quiet_has_decayed() {
        assert!(signal_has_decayed(ORIG, None, true));
    }

    /// The half that makes the above safe to ship. Pulse's pipeline dies for
    /// days at a time; on the first run after an outage every position looks
    /// fully decayed at once. Liquidating the book because the fetcher broke is
    /// worse than holding through it.
    #[test]
    fn an_outage_never_liquidates_the_book() {
        assert!(!signal_has_decayed(ORIG, None, false));
        // Even a genuinely collapsed reading is not acted on mid-outage, because
        // during an outage we cannot tell a real reading from a stale one.
        assert!(!signal_has_decayed(ORIG, Some(0.01), false));
    }

    /// The 0.05 floor governs when 30% of the original is below it, so a trade
    /// entered on a weak signal cannot be held forever by a proportional rule.
    #[test]
    fn the_absolute_floor_governs_a_weak_entry() {
        // 30% of 0.10 is 0.03, under the 0.05 floor — so 0.04 must still close.
        assert!(signal_has_decayed(0.10, Some(0.04), true));
        assert!(!signal_has_decayed(0.10, Some(0.06), true));
    }

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE cross_signals (
                 id INTEGER PRIMARY KEY AUTOINCREMENT, ticker TEXT,
                 compound_score REAL NOT NULL, computed_at TEXT);",
        )
        .unwrap();
        conn
    }

    fn row(conn: &Connection, ticker: &str, score: f64, days_ago: i64) {
        conn.execute(
            "INSERT INTO cross_signals (ticker, compound_score, computed_at)
             VALUES (?1, ?2, date('now', ?3))",
            rusqlite::params![ticker, score, format!("-{} days", days_ago)],
        )
        .unwrap();
    }

    /// AIRI's live shape on 2026-08-22: its newest row was 39 days old and the
    /// old query read it as current, holding a -6.96% position on a signal from
    /// before the trade's own entry month. Other tickers ARE fresh here, so the
    /// outage guard does not apply and decay is free to fire.
    #[test]
    fn a_month_old_row_is_not_a_current_reading() {
        let conn = db();
        row(&conn, "AIRI", 0.3408, 39);
        row(&conn, "OTHER", 0.42, 0); // pipeline is demonstrably alive
        assert!(
            check_signal_decay(&conn, "AIRI", ORIG),
            "a 39-day-old row must not hold a position open"
        );
    }

    /// Same stale row, but now nothing is fresh for anyone — the 2026-08-16..22
    /// outage. The identical input must produce the opposite decision.
    #[test]
    fn the_same_stale_row_abstains_when_the_pipeline_is_down() {
        let conn = db();
        row(&conn, "AIRI", 0.3408, 39);
        assert!(
            !check_signal_decay(&conn, "AIRI", ORIG),
            "with no fresh rows for any ticker, a missing reading means the pipeline is down"
        );
    }

    /// One missed day is not decay — signals recompute daily and the window has
    /// deliberate slack.
    #[test]
    fn a_one_day_gap_is_tolerated() {
        let conn = db();
        row(&conn, "AAA", 0.30, 1);
        assert!(!check_signal_decay(&conn, "AAA", ORIG));
    }

    /// An entirely empty table is the cold-start case: no pipeline history at
    /// all must not be read as every position having decayed.
    #[test]
    fn an_empty_table_abstains() {
        let conn = db();
        assert!(!check_signal_decay(&conn, "AAA", ORIG));
    }

    fn bulk(conn: &Connection, days_ago: i64, n: usize) {
        for i in 0..n {
            row(conn, &format!("T{}_{}", days_ago, i), 0.42, days_ago);
        }
    }

    /// The mutation the existence check could not survive. A DEGRADED run — the
    /// exact shape of 2026-08-17..22, where stories trickled at 1-46/day against
    /// a normal 205-911 — reaches the cross-signals stage and writes 20 rows
    /// where 500 is normal. `EXISTS` reads that as "the pipeline ran", every open
    /// position outside those 20 tickers scores as fully decayed, and the exit
    /// engine sells the whole book. Volume, not existence, is the discriminator.
    #[test]
    fn a_degraded_run_does_not_liquidate_the_book() {
        let conn = db();
        for d in 4..30 {
            bulk(&conn, d, 500);
        }
        bulk(&conn, 0, 20); // today: 4% of a normal day
        assert!(
            !check_signal_decay(&conn, "AIRI", ORIG),
            "20 rows against a 500-row norm is a broken pipeline, not 480 dead theses"
        );
    }

    /// The other side of the same discriminator: a full-volume run really does
    /// mean a ticker missing from it has no signal, and decay must still fire.
    /// Without this the guard could be satisfied by never firing at all.
    #[test]
    fn a_healthy_run_still_decays_a_ticker_it_omitted() {
        let conn = db();
        for d in 4..30 {
            bulk(&conn, d, 500);
        }
        bulk(&conn, 0, 500);
        assert!(
            check_signal_decay(&conn, "AIRI", ORIG),
            "a ticker absent from a full run genuinely has no signal"
        );
    }

    /// A quiet-but-real day sits between the two. The bar is deliberately low —
    /// a quarter of a normal day — because this is a catastrophe detector, not a
    /// quality bar, and holding a position one day too long is the cheap error.
    #[test]
    fn the_bar_is_a_quarter_of_a_normal_day() {
        let history: Vec<i64> = vec![500; 26];
        assert!(!pipeline_output_is_healthy(124, &history));
        assert!(pipeline_output_is_healthy(125, &history));
    }

    /// The median ignores days the pipeline wrote nothing, so a stretch of
    /// outage days cannot drag the baseline down until a broken run looks normal.
    #[test]
    fn outage_days_do_not_lower_the_baseline() {
        let mut history: Vec<i64> = vec![0; 20];
        history.extend(vec![400; 10]);
        assert!(
            !pipeline_output_is_healthy(50, &history),
            "zero-days must not be averaged in as normal"
        );
    }

    /// No history at all means nothing is known about normal, so nothing may be
    /// concluded from an absence.
    #[test]
    fn a_cold_start_is_never_healthy() {
        assert!(!pipeline_output_is_healthy(1000, &[]));
        assert!(!pipeline_output_is_healthy(0, &[0, 0]));
    }
}

#[cfg(test)]
mod state_write_tests {
    use super::{classify_state_write, stop_level_from, stop_level_from_with, ExitRules, StateWrite};

    #[test]
    fn an_error_is_a_failure_not_a_success() {
        let err: rusqlite::Result<usize> = Err(rusqlite::Error::QueryReturnedNoRows);
        assert_eq!(classify_state_write(&err), StateWrite::Failed);
    }

    /// The one `.ok()` could never have surfaced even in principle: the statement
    /// succeeds and changes nothing, so the stop stays where it was.
    #[test]
    fn a_statement_that_matched_no_row_did_not_persist_the_state() {
        assert_eq!(classify_state_write(&Ok(0)), StateWrite::NoRowMatched);
    }

    #[test]
    fn one_row_updated_is_persisted() {
        assert_eq!(classify_state_write(&Ok(1)), StateWrite::Persisted);
    }

    #[test]
    fn the_broker_stop_matches_the_stops_checked_each_run() {
        // Trailing: $120 high, $3 ATR -> $111.
        assert!((stop_level_from(100.0, 120.0, 3.0) - 111.0).abs() < 1e-9);
        // A wide ATR never puts it below the -15% hard stop.
        assert!((stop_level_from(100.0, 100.0, 10.0) - 85.0).abs() < 1e-9);
        // No ATR: the fixed -10% stop.
        assert!((stop_level_from(100.0, 130.0, 0.0) - 90.0).abs() < 1e-9);
        assert!((stop_level_from(100.0, f64::NAN, 2.0) - 94.0).abs() < 1e-9);
        assert_eq!(stop_level_from(0.0, 10.0, 1.0), 0.0);
        assert_eq!(stop_level_from(f64::NAN, 10.0, 1.0), 0.0);
        // Director buys: 6x ATR, floored at -30%, -20% without an ATR.
        let loose = ExitRules::for_trigger(crate::event_signals::INSIDER_DIRECTOR);
        assert_eq!(loose, ExitRules::LOOSE);
        assert_eq!(ExitRules::for_trigger("convergence"), ExitRules::STANDARD);
        assert!((stop_level_from_with(100.0, 120.0, 3.0, &loose) - 102.0).abs() < 1e-9);
        assert!((stop_level_from_with(100.0, 100.0, 10.0, &loose) - 70.0).abs() < 1e-9);
        assert!((stop_level_from_with(100.0, 130.0, 0.0, &loose) - 80.0).abs() < 1e-9);
    }
}

#[cfg(test)]
mod journal_reason_tests {
    use super::describe_exit;

    #[test]
    fn the_journal_names_the_exit_that_actually_fired() {
        assert_eq!(describe_exit("signal_decay (orig 0.40, pnl 3.1%)"), "the signal behind it faded");
        assert_eq!(describe_exit("trailing_stop (-4.2%, ATR=1.10)"), "the trailing stop was hit");
        assert_eq!(describe_exit("broker_stop (stop $41.00)"), "the broker stop order sold it");
        assert_eq!(describe_exit("manual"), "it closed (manual)");
        assert_eq!(describe_exit(""), "the position was closed");
    }

    #[test]
    fn the_journal_names_the_event_that_opened_the_trade() {
        use crate::event_signals::{INSIDER_CLUSTER, INSIDER_DIRECTOR, NEWS_SURPRISE};
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE entities (id INTEGER PRIMARY KEY, name TEXT);
             CREATE TABLE paper_trades (id INTEGER PRIMARY KEY, entity_id INTEGER, direction TEXT,
                 signal_profile TEXT, entry_trigger TEXT NOT NULL DEFAULT 'convergence', trade_journal TEXT);",
        )
        .unwrap();
        let journal = |trigger: &str, direction: &str, profile: &str| -> String {
            conn.execute(
                "INSERT INTO paper_trades (direction, signal_profile, entry_trigger) VALUES (?1, ?2, ?3)",
                [direction, profile, trigger],
            )
            .unwrap();
            let id = conn.last_insert_rowid();
            super::generate_trade_journal(
                &conn, id, "FUN", "2026-12-08T10:00:34", "2026-12-15", 11.17, 8.93, 1776.0, -20.1, -356.0, "broker_stop",
            );
            conn.query_row("SELECT trade_journal FROM paper_trades WHERE id = ?1", [id], |r| r.get(0)).unwrap()
        };
        assert_eq!(
            journal(INSIDER_DIRECTOR, "long", r#"{"insider":0.0}"#),
            "Entered FUN long on 2026-12-08T10:00:34 at $11.17 driven by an outside director buying its shares. \
             Position size: $1776. Exited after 7 days at $8.93 — -20.1% ($-356) because the broker stop order sold it."
        );
        let news = journal(NEWS_SURPRISE, "short", r#"{"insider":0.4}"#);
        assert!(news.contains("FUN short on") && news.contains("driven by a sharp change in the tone of its news."), "{news}");
        assert!(journal(INSIDER_CLUSTER, "long", "{}").contains("driven by several insiders buying"));
        assert!(journal("convergence", "long", r#"{"insider":0.4}"#).contains("driven by insider (40%)."));
        assert!(journal("convergence", "long", "{}").contains("driven by convergence signals."));
    }

    /// The trade explanations (`pulse_snapshot::explain`) quote the exit rules in words; they
    /// must say what the bot really does.
    #[test]
    fn the_explanations_quote_the_real_exit_rules() {
        use crate::event_signals::{INSIDER_CLUSTER, INSIDER_DIRECTOR, NEWS_SURPRISE, max_hold_days};
        for trigger in [NEWS_SURPRISE, INSIDER_CLUSTER, INSIDER_DIRECTOR, "convergence"] {
            let said = pulse_snapshot::explain::rules_for(trigger);
            let real = super::ExitRules::for_trigger(trigger);
            assert_eq!(said.atr_mult, real.atr_mult, "{trigger}");
            assert_eq!(said.hard_stop_pct, real.hard_stop_pct, "{trigger}");
            assert_eq!(said.fixed_stop_pct, real.fixed_stop_pct, "{trigger}");
            assert_eq!(said.take_half, real.take_half, "{trigger}");
            assert_eq!(Some(said.max_hold_days), max_hold_days(trigger), "{trigger}");
        }
        assert!(pulse_snapshot::explain::rules_for("convergence").decay_exit);
        assert!(!pulse_snapshot::explain::rules_for(INSIDER_DIRECTOR).decay_exit);
        assert_eq!(super::DECAY_MIN_HELD_DAYS, 5, "the explanation says signals can fade after 5 trading days");
    }
}

#[cfg(test)]
mod extreme_without_atr_tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE paper_trades (id INTEGER PRIMARY KEY, entry_price REAL, high_water_mark REAL);
             INSERT INTO paper_trades VALUES (1, 100.0, 100.0);
             INSERT INTO paper_trades VALUES (2, 100.0, 100.0);",
        )
        .unwrap();
        conn
    }

    fn hwm(conn: &Connection, id: i64) -> f64 {
        conn.query_row("SELECT high_water_mark FROM paper_trades WHERE id = ?1", [id], |r| r.get(0)).unwrap()
    }

    #[test]
    fn a_long_keeps_its_peak_while_there_is_no_atr() {
        let conn = db();
        track_extreme(&conn, 1, 100.0, 130.0, false);
        track_extreme(&conn, 1, 100.0, 118.0, false); // pulled back: the peak stays
        assert_eq!(hwm(&conn, 1), 130.0);
    }

    #[test]
    fn a_short_keeps_its_low_while_there_is_no_atr() {
        let conn = db();
        track_extreme(&conn, 2, 100.0, 80.0, true);
        track_extreme(&conn, 2, 100.0, 90.0, true);
        assert_eq!(hwm(&conn, 2), 80.0);
    }
}
