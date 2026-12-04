//! A closed trade seen whole, for display.
//!
//! Every partial sale (a half close at the profit target, a broker stop that sold all but a
//! fraction of a share, a sale a resync found) shrinks `paper_trades.position_size` to what is
//! left, and the close stores only the LAST sale's price. A trade that put about $9,500 in and
//! sold in three parts therefore read "$117 invested · Sold @ $239.75" next to +$2,142. This
//! rebuilds the money first put in and the average sale price from the trade's sales in
//! `trade_events`. Read-only: nothing stored or booked changes, and nothing that trades reads it.

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// The trade events that sold shares (bought them back, for a short).
const SALE_KINDS: [&str; 4] = ["half_close", "partial_sale", "stop_sale", "close"];

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WholeTrade {
    /// The money first put in: the entry price times every share the trade held (scale-ins
    /// included, since they raise both).
    pub invested: f64,
    /// The average price of all its sales (buy-backs for a short), weighted by shares.
    pub exit_price: f64,
    /// How many sales closed it; 0 when they are not on record (`estimated`).
    pub sales: u32,
    /// An old trade whose sales were never recorded: `invested` is what its booked P&L and
    /// percentage imply, and `exit_price` is the last sale's.
    pub estimated: bool,
}

struct Row {
    status: String,
    entry_price: f64,
    position_size: f64,
    exit_price: Option<f64>,
    pnl: Option<f64>,
    pnl_pct: Option<f64>,
    short: bool,
    half_closed: bool,
}

/// The whole-trade figures of one closed trade. `None` for an open trade, an unknown id, or a
/// trade whose recorded sales do not add up to its booked P&L (the caller then shows what is
/// stored).
pub fn whole_trade(conn: &Connection, trade_id: i64) -> Option<WholeTrade> {
    let row = conn
        .query_row(
            "SELECT status, entry_price, position_size, exit_price, pnl, pnl_pct, direction,
                    half_closed_at IS NOT NULL
             FROM paper_trades WHERE id = ?1",
            [trade_id],
            |r| {
                Ok(Row {
                    status: r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                    entry_price: r.get::<_, Option<f64>>(1)?.unwrap_or(0.0),
                    position_size: r.get::<_, Option<f64>>(2)?.unwrap_or(0.0),
                    exit_price: r.get(3)?,
                    pnl: r.get(4)?,
                    pnl_pct: r.get(5)?,
                    short: r.get::<_, Option<String>>(6)?.as_deref() == Some("short"),
                    half_closed: r.get::<_, Option<bool>>(7)?.unwrap_or(false),
                })
            },
        )
        .ok()?;
    if row.status == "open" || !(row.entry_price.is_finite() && row.entry_price > 0.0) {
        return None;
    }
    let legs = sale_legs(conn, trade_id)?;
    if legs.sales.is_empty() && !legs.resynced {
        return estimate(&row);
    }
    // A sale was logged but not the close: the record is incomplete.
    if !legs.closed {
        return None;
    }
    let shares: f64 = legs.sales.iter().map(|(q, _)| q).sum();
    let proceeds: f64 = legs.sales.iter().map(|(q, p)| q * p).sum();
    if !(shares > 0.0 && proceeds.is_finite()) {
        return None;
    }
    let invested = row.entry_price * shares;
    // The sales must explain the booked dollars (they do, to the cent, for every trade that
    // has them). A scale-in after a partial sale moves the entry price under the earlier sale,
    // for one; showing stored figures beats showing wrong ones.
    if let Some(pnl) = row.pnl.filter(|p| p.is_finite()) {
        let sign = if row.short { -1.0 } else { 1.0 };
        let booked = sign * (proceeds - invested);
        if (booked - pnl).abs() > 1.0_f64.max(invested * 0.001) {
            return None;
        }
    }
    Some(WholeTrade {
        invested,
        exit_price: proceeds / shares,
        sales: legs.sales.len() as u32,
        estimated: false,
    })
}

/// [`whole_trade`] for many trades; trades without whole-trade figures are left out.
pub fn whole_trades(conn: &Connection, trade_ids: &[i64]) -> HashMap<i64, WholeTrade> {
    trade_ids
        .iter()
        .filter_map(|id| whole_trade(conn, *id).map(|w| (*id, w)))
        .collect()
}

/// `(kind, price, qty, detail)` of one `trade_events` row.
type Event = (String, Option<f64>, Option<f64>, Option<String>);

struct Legs {
    /// `(shares, price)` of every sale.
    sales: Vec<(f64, f64)>,
    closed: bool,
    resynced: bool,
}

/// The trade's sales in order. A `resync` rebuilt the trade from ALL the broker's sells since
/// entry (its detail lists them), so it replaces every sale logged before it, and the sales
/// after it add on top: the same rule as `ledger::whole_trade_pnl_pct`. `None` when a sale is
/// missing its price or share count, or the events cannot be read.
fn sale_legs(conn: &Connection, trade_id: i64) -> Option<Legs> {
    let mut stmt = conn
        .prepare(
            "SELECT kind, price, qty, detail FROM trade_events WHERE trade_id = ?1 ORDER BY id",
        )
        .ok()?;
    let events: Vec<Event> = stmt
        .query_map([trade_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .ok()?
        .collect::<rusqlite::Result<_>>()
        .ok()?;
    let mut legs = Legs {
        sales: vec![],
        closed: false,
        resynced: false,
    };
    for (kind, price, qty, detail) in events {
        if kind == "resync" {
            legs.resynced = true;
            legs.closed = false;
            legs.sales = resync_sells(detail.as_deref())?;
            continue;
        }
        if !SALE_KINDS.contains(&kind.as_str()) {
            continue;
        }
        let (q, p) = (qty?, price?);
        if !(q.is_finite() && p.is_finite() && q >= 0.0 && p > 0.0) {
            return None;
        }
        if q > 0.0 {
            legs.sales.push((q, p));
        }
        if kind == "close" {
            legs.closed = true;
        }
    }
    Some(legs)
}

/// The broker's sells a resync listed: `{"sells": [[qty, price], ...]}`. `None` when the
/// detail cannot be read, since the sales it replaced are then unknown.
fn resync_sells(detail: Option<&str>) -> Option<Vec<(f64, f64)>> {
    let v: serde_json::Value = serde_json::from_str(detail?).ok()?;
    v.get("sells")?
        .as_array()?
        .iter()
        .map(|s| {
            let (q, p) = (s.get(0)?.as_f64()?, s.get(1)?.as_f64()?);
            (q.is_finite() && p.is_finite() && q > 0.0 && p > 0.0).then_some((q, p))
        })
        .collect()
}

/// An old trade with no sale on record. When the shares left at the end cannot have made the
/// booked P&L, earlier sales did; the money put in is then what the booked dollars and the
/// percentage next to them imply, so the three figures shown together agree.
///
/// Before 2026-10-13 a close stored the LAST sale's own percentage next to the whole trade's
/// dollars. That only stands in for the whole trade when no sale was taken at the profit
/// target and the two point the same way; otherwise there is no estimate.
fn estimate(row: &Row) -> Option<WholeTrade> {
    if row.half_closed {
        return None;
    }
    let pnl = row.pnl.filter(|p| p.is_finite())?;
    // A percentage this small would blow a few cents of rounding up into a large amount.
    let pct = row.pnl_pct.filter(|p| p.is_finite() && p.abs() >= 0.5)?;
    if pnl.signum() != pct.signum() {
        return None;
    }
    let exit_price = row.exit_price.filter(|p| p.is_finite() && *p > 0.0)?;
    let implied = (pnl / pct * 100.0).abs();
    // Earlier sales only ever make the money put in larger than what was left.
    if !implied.is_finite() || implied <= row.position_size.max(0.0) * 1.05 + 1.0 {
        return None;
    }
    Some(WholeTrade {
        invested: implied,
        exit_price,
        sales: 0,
        estimated: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE paper_trades (id INTEGER PRIMARY KEY, status TEXT, entry_price REAL,
                 position_size REAL, exit_price REAL, pnl REAL, pnl_pct REAL, direction TEXT,
                 half_closed_at TEXT);
             CREATE TABLE trade_events (id INTEGER PRIMARY KEY AUTOINCREMENT, trade_id INTEGER,
                 kind TEXT, price REAL, qty REAL, detail TEXT);",
        )
        .unwrap();
        conn
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.01
    }

    /// The trade the tester saw: 51.26 shares bought at $185.38, half sold at the profit
    /// target, 25 by the broker stop, the last 0.63 share at $239.75.
    fn acn(conn: &Connection) {
        conn.execute_batch(
            "INSERT INTO paper_trades (id, status, entry_price, position_size, exit_price, pnl, pnl_pct, direction) VALUES (65, 'stopped_out', 185.382179, 116.99053282446981, 239.754,
                 2142.0843474742424, 22.54092451980171, 'long');
             INSERT INTO trade_events (trade_id, kind, price, qty) VALUES
                 (65, 'open', 185.382179, 51.262155116),
                 (65, 'half_close', 213.349243, 25.631077558),
                 (65, 'stop_sale', 241.02, 25.0),
                 (65, 'close', 239.754, 0.631077558);",
        )
        .unwrap();
    }

    #[test]
    fn a_trade_sold_in_three_parts_shows_what_went_in_and_the_average_sale() {
        let conn = db();
        acn(&conn);
        let w = whole_trade(&conn, 65).unwrap();
        assert!(
            close(w.invested, 9503.10),
            "not the $117 left at the end: {}",
            w.invested
        );
        assert!(
            close(w.exit_price, 227.17),
            "the average of all three sales, not the last one: {}",
            w.exit_price
        );
        assert_eq!(w.sales, 3);
        assert!(!w.estimated);
        // The three figures shown together now agree: +$2,142 on $9,503 is the +22.5% beside it.
        assert!((2142.08 / w.invested * 100.0 - 22.54).abs() < 0.01);
    }

    #[test]
    fn a_sale_found_by_a_resync_replaces_the_ones_logged_before_it() {
        let conn = db();
        // TENB: the resync found two sells (28.76 and 57.52 shares), then the broker stop sold
        // 28 and the last 0.76 closed it.
        conn.execute_batch(
            "INSERT INTO paper_trades (id, status, entry_price, position_size, exit_price, pnl, pnl_pct, direction) VALUES (42, 'closed', 33.628036, 25.493036415127683, 37.35,
                 595.70691487013528, 15.399659787560523, 'long');
             INSERT INTO trade_events (trade_id, kind, price, qty, detail) VALUES
                 (42, 'half_close', 39.0, 50.0, NULL),
                 (42, 'resync', NULL, 28.758088769,
                  '{\"held\":28.758088769,\"sells\":[[28.758088768,39.009389],[57.516177537,39.071077]]}'),
                 (42, 'stop_sale', 38.094643, 28.0, NULL),
                 (42, 'close', 37.35, 0.758088769, NULL);",
        )
        .unwrap();
        let w = whole_trade(&conn, 42).unwrap();
        assert!(
            close(w.invested, 33.628036 * 115.032355074),
            "{}",
            w.invested
        );
        assert!(close(w.exit_price, 38.81), "{}", w.exit_price);
        assert_eq!(
            w.sales, 4,
            "two sells the resync found, the stop sale and the close"
        );
    }

    #[test]
    fn a_trade_sold_in_one_go_keeps_its_own_figures() {
        let conn = db();
        conn.execute_batch(
            "INSERT INTO paper_trades (id, status, entry_price, position_size, exit_price, pnl, pnl_pct, direction) VALUES (1, 'closed', 100.0, 1000.0, 110.0, 100.0, 10.0, 'long');
             INSERT INTO trade_events (trade_id, kind, price, qty) VALUES (1, 'open', 100.0, 10.0), (1, 'close', 110.0, 10.0);",
        )
        .unwrap();
        let w = whole_trade(&conn, 1).unwrap();
        assert_eq!(
            (w.invested, w.exit_price, w.sales, w.estimated),
            (1000.0, 110.0, 1, false)
        );
    }

    #[test]
    fn a_short_bought_back_in_parts_reads_its_booked_gain() {
        let conn = db();
        // 40 shares shorted at $50: 20 bought back at $45 (+$100), the rest at $48 (+$40).
        conn.execute_batch(
            "INSERT INTO paper_trades (id, status, entry_price, position_size, exit_price, pnl, pnl_pct, direction) VALUES (1, 'closed', 50.0, 1000.0, 48.0, 140.0, 7.0, 'short');
             INSERT INTO trade_events (trade_id, kind, price, qty) VALUES (1, 'half_close', 45.0, 20.0), (1, 'close', 48.0, 20.0);",
        )
        .unwrap();
        let w = whole_trade(&conn, 1).unwrap();
        assert_eq!((w.invested, w.exit_price, w.sales), (2000.0, 46.5, 2));
    }

    #[test]
    fn sales_that_do_not_explain_the_booked_dollars_are_not_shown() {
        let conn = db();
        // The close leg says $10 a share more than the booked P&L does.
        conn.execute_batch(
            "INSERT INTO paper_trades (id, status, entry_price, position_size, exit_price, pnl, pnl_pct, direction) VALUES (1, 'closed', 100.0, 500.0, 110.0, 50.0, 10.0, 'long');
             INSERT INTO trade_events (trade_id, kind, price, qty) VALUES (1, 'half_close', 100.0, 5.0), (1, 'close', 120.0, 5.0);",
        )
        .unwrap();
        assert_eq!(whole_trade(&conn, 1), None);
    }

    #[test]
    fn open_unknown_and_half_recorded_trades_have_no_whole_figures() {
        let conn = db();
        acn(&conn);
        conn.execute_batch(
            "INSERT INTO paper_trades (id, status, entry_price, position_size, exit_price, pnl, pnl_pct, direction) VALUES (2, 'open', 100.0, 500.0, NULL, NULL, NULL, 'long');
             INSERT INTO trade_events (trade_id, kind, price, qty) VALUES (2, 'half_close', 120.0, 5.0);
             INSERT INTO paper_trades (id, status, entry_price, position_size, exit_price, pnl, pnl_pct, direction) VALUES (3, 'closed', 100.0, 500.0, 120.0, 200.0, 20.0, 'long');
             INSERT INTO trade_events (trade_id, kind, price, qty) VALUES (3, 'half_close', 120.0, 5.0);
             INSERT INTO paper_trades (id, status, entry_price, position_size, exit_price, pnl, pnl_pct, direction) VALUES (4, 'closed', 100.0, 500.0, 120.0, 200.0, 20.0, 'long');
             INSERT INTO trade_events (trade_id, kind, price, qty) VALUES (4, 'half_close', NULL, 5.0), (4, 'close', 120.0, 5.0);
             INSERT INTO paper_trades (id, status, entry_price, position_size, exit_price, pnl, pnl_pct, direction) VALUES (5, 'closed', 100.0, 500.0, 120.0, 200.0, 20.0, 'long');
             INSERT INTO trade_events (trade_id, kind, price, qty, detail) VALUES (5, 'resync', NULL, 5.0, 'not json'), (5, 'close', 120.0, 5.0, NULL);",
        )
        .unwrap();
        assert_eq!(whole_trade(&conn, 2), None, "still open");
        assert_eq!(whole_trade(&conn, 3), None, "a sale but no close on record");
        assert_eq!(whole_trade(&conn, 4), None, "a sale with no price");
        assert_eq!(
            whole_trade(&conn, 5),
            None,
            "a resync whose sells cannot be read"
        );
        assert_eq!(whole_trade(&conn, 99), None, "no such trade");
        let all = whole_trades(&conn, &[2, 3, 65, 99]);
        assert_eq!(all.keys().copied().collect::<Vec<_>>(), vec![65]);
    }

    #[test]
    fn an_old_trade_with_no_sales_on_record_estimates_from_its_booked_figures() {
        let conn = db();
        // BG: $86 left at the end could not lose $361; -$361 at -8.8% is about $4,103.
        conn.execute_batch(
            "INSERT INTO paper_trades (id, status, entry_price, position_size, exit_price, pnl, pnl_pct, direction) VALUES (89, 'closed', 115.574862, 85.529556957927426, 105.41,
                 -360.85280267272373, -8.7950457600373344, 'long');",
        )
        .unwrap();
        let w = whole_trade(&conn, 89).unwrap();
        assert!(close(w.invested, 4102.91), "{}", w.invested);
        assert_eq!((w.exit_price, w.sales, w.estimated), (105.41, 0, true));
    }

    #[test]
    fn an_old_trade_whose_stored_size_already_fits_is_not_estimated() {
        let conn = db();
        conn.execute_batch(
            "INSERT INTO paper_trades (id, status, entry_price, position_size, exit_price, pnl, pnl_pct, direction) VALUES (1, 'closed', 100.0, 1000.0, 110.0, 100.0, 10.0, 'long');
             INSERT INTO paper_trades (id, status, entry_price, position_size, exit_price, pnl, pnl_pct, direction) VALUES (2, 'closed', 100.0, 10.0, 100.2, 50.0, 0.2, 'long');",
        )
        .unwrap();
        assert_eq!(
            whole_trade(&conn, 1),
            None,
            "$100 is 10% of the $1,000 stored"
        );
        assert_eq!(
            whole_trade(&conn, 2),
            None,
            "0.2% is too small to divide by"
        );
    }

    #[test]
    fn no_estimate_when_the_stored_percentage_is_only_the_last_sale() {
        let conn = db();
        // $10k in, half sold at +15% (+$750), the rest at +2% (+$100): pnl $850 next to the last
        // sale's 2% would read as $42,500 put in.
        conn.execute_batch(
            "INSERT INTO paper_trades VALUES (1, 'closed', 100.0, 5000.0, 102.0, 850.0, 2.0, 'long', '2026-10-01');
             INSERT INTO paper_trades VALUES (2, 'closed', 100.0, 50.0, 98.0, 650.0, -2.0, 'long', NULL);",
        )
        .unwrap();
        assert_eq!(whole_trade(&conn, 1), None, "half sold at the profit target");
        assert_eq!(whole_trade(&conn, 2), None, "a gain next to a loss");
    }
}
