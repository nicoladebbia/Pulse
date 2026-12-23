//! A stock where three public records line up: the company's insiders bought, a
//! member of the US House reported buying, and it signed a new federal contract.
//! Written by the fetcher (`line_ups.rs`) into `stock_line_ups.items`, read by the
//! app's briefing page. Reading matter: nothing that trades uses it.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LineUp {
    pub ticker: String,
    pub company: String,
    /// Day the last of the three became public or was signed, `YYYY-MM-DD`.
    pub latest: String,
    pub insiders: InsiderBuys,
    pub politicians: PoliticianBuys,
    pub contracts: NewContracts,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InsiderBuys {
    /// Different people who bought.
    pub buyers: usize,
    /// Different people who sold in the same time, so that one side is not shown alone.
    pub sellers: usize,
    /// Dollars, from the first transaction of each form (all that Pulse reads).
    pub dollars: f64,
    /// The largest buyer, as the SEC writes the name.
    pub name: String,
    /// "CEO", "director", ... or empty when the form gives no role.
    pub role: String,
    /// Day the newest of the forms was filed.
    pub filed: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PoliticianBuys {
    /// House members who reported a purchase.
    pub buyers: usize,
    pub sellers: usize,
    /// The newest report: who filed it, for which seat, when, and the trade in it.
    pub name: String,
    pub district: String,
    pub filed: String,
    pub traded: String,
    pub amount_low: f64,
    pub amount_high: Option<f64>,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewContracts {
    pub count: usize,
    /// There may be more: not every search result was looked at.
    pub more: bool,
    /// The largest: dollars committed so far, who pays, who signed it and when.
    pub dollars: f64,
    pub agency: String,
    pub recipient: String,
    pub signed: String,
    pub url: String,
}
