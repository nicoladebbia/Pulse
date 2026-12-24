//! The line-up panel of the briefing page: stocks that company insiders and House
//! members both bought and that signed a new federal contract, as the fetcher last
//! stored them (`stock_line_ups`, migration 051; found by
//! `crates/pulse-fetcher/src/line_ups.rs`).

use chrono::NaiveDate;
use pulse_snapshot::line_up::LineUp;
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;
use tauri::State;

use crate::db::DbState;

/// A reading from before yesterday means the fetcher has not run: it is not shown.
const MAX_AGE_DAYS: i64 = 1;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LineUps {
    /// Local time of the reading, `YYYY-MM-DDTHH:MM:SS`.
    pub read_at: String,
    pub items: Vec<LineUp>,
}

pub fn latest(conn: &Connection, today: NaiveDate) -> Result<Option<LineUps>, String> {
    let oldest = (today - chrono::Duration::days(MAX_AGE_DAYS)).to_string();
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT read_at, items FROM stock_line_ups WHERE day BETWEEN ?1 AND ?2 ORDER BY day DESC LIMIT 1",
            [&oldest, &today.to_string()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let Some((read_at, items)) = row else { return Ok(None) };
    let items = serde_json::from_str(&items).map_err(|e| format!("stored line-ups unreadable: {e}"))?;
    Ok(Some(LineUps { read_at, items }))
}

/// The newest line-ups, or None without a recent reading. Reads only the local DB.
#[tauri::command]
pub fn get_line_ups(db: State<'_, DbState>) -> Result<Option<LineUps>, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    latest(&conn, chrono::Local::now().date_naive())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_helpers::test_db;

    const ITEM: &str = r#"[{"ticker":"ACME","company":"Acme Corp","latest":"2026-12-10",
        "insiders":{"buyers":2,"sellers":0,"dollars":140000.0,"name":"Roe Rick","role":"director","filed":"2026-11-02"},
        "politicians":{"buyers":1,"sellers":1,"name":"Bob B","district":"NJ07","filed":"2026-12-10","traded":"2026-12-01",
            "amount_low":50000000.0,"amount_high":null,"url":"u"},
        "contracts":{"count":1,"more":false,"dollars":2000000.0,"agency":"Energy","recipient":"ACME LLC","signed":"2026-10-01","url":"u"}}]"#;

    fn add(conn: &Connection, day: &str, items: &str) {
        conn.execute("INSERT INTO stock_line_ups (day, read_at, items) VALUES (?1, ?1 || 'T08:00:00', ?2)", [day, items]).unwrap();
    }

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    #[test]
    fn the_newest_recent_reading_is_shown() {
        let conn = test_db();
        assert_eq!(latest(&conn, d("2026-12-22")).unwrap(), None);
        add(&conn, "2026-12-20", ITEM);
        assert_eq!(latest(&conn, d("2026-12-22")).unwrap(), None, "two days old");
        add(&conn, "2026-12-21", ITEM);
        let got = latest(&conn, d("2026-12-22")).unwrap().unwrap();
        assert_eq!(got.read_at, "2026-12-21T08:00:00");
        assert_eq!((got.items[0].ticker.as_str(), got.items[0].politicians.amount_high), ("ACME", None));
        // Today's reading had none: yesterday's must not come back.
        add(&conn, "2026-12-22", "[]");
        assert!(latest(&conn, d("2026-12-22")).unwrap().unwrap().items.is_empty());
    }

    #[test]
    fn a_damaged_reading_is_an_error_not_a_crash() {
        let conn = test_db();
        add(&conn, "2026-12-22", "[{");
        assert!(latest(&conn, d("2026-12-22")).is_err());
    }
}
