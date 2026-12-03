use crate::db::DbState;
use pulse_snapshot::whole_trade::{self, WholeTrade};
use std::collections::HashMap;
use tauri::State;

/// The whole-trade figures of closed trades, keyed by trade id: the money first put in and the
/// average sale price over every sale. A trade sold in parts stores only what was left before
/// its last sale and that sale's price, which the trade cards used to show. Trades without
/// such figures (still open, or sales that do not add up) are left out; the page then shows
/// what is stored. Read-only.
#[tauri::command]
pub fn get_whole_trades(db: State<'_, DbState>, trade_ids: Vec<i64>) -> Result<HashMap<i64, WholeTrade>, String> {
    let conn = db.0.lock().map_err(|e| e.to_string())?;
    Ok(whole_trade::whole_trades(&conn, &trade_ids))
}
