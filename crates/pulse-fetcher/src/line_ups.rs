//! Stocks where three public records line up, for the briefing page (tables of
//! migration 051): in the same `WINDOW_DAYS`,
//!
//! 1. an insider of the company bought shares (Form 4s Pulse already collects),
//! 2. a member of the US House reported buying them (`house_trades`),
//! 3. the company signed a new federal contract (USASpending, asked only about the
//!    few companies that pass the first two).
//!
//! The window is on the day each record became public (the contract: was signed),
//! since a House report may come 45 days after the trade.
//!
//! The contracts Pulse stores as stories are not used: that list is the largest
//! awards with any activity in the week, so most were signed years ago.
//!
//! It is reading matter. Nothing here feeds a signal, a score or an order, and the
//! House trades stay out of `stories`, which the signals are computed from.
//!
//! Every wake of the `daily` mode calls `refresh_if_stale`, which works at most
//! every `REFRESH_HOURS`. `PULSE_LINE_UPS=off` switches it off. When the House or a
//! contract search does not answer, what was read before is used in its place.

use crate::house_trades::{self, Mark};
use chrono::{NaiveDate, NaiveDateTime};
use pulse_snapshot::company::{Companies, plain_name, same_name, short_name};
use pulse_snapshot::line_up::{InsiderBuys, LineUp, NewContracts, PoliticianBuys};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

/// All three records must be this recent. A quarter: House reports and contract
/// data both arrive weeks late, so a shorter one would miss what belongs together.
pub const WINDOW_DAYS: i64 = 90;
/// The law gives House members this long to report a trade. One reported later says
/// nothing about now.
const REPORT_DAYS: i64 = 45;
/// Smallest insider purchase that counts, per form. Below it are mostly monthly
/// employee share plans (the director signal uses the same amount).
pub const MIN_INSIDER_DOLLARS: f64 = 10_000.0;
/// Smallest contract that counts (the same floor as the contract stories).
pub const MIN_CONTRACT_DOLLARS: f64 = 1_000_000.0;
pub const REFRESH_HOURS: i64 = 3;
pub const KEEP_DAYS: i64 = 180;
/// The House part may take this long, and the contracts as much again: the
/// briefing waits for both.
const BUDGET: Duration = Duration::from_secs(60);
const CALL_GAP: Duration = Duration::from_millis(300);
const AWARDS: &str = "https://api.usaspending.gov/api/v2";
/// Contracts read per company, largest first.
const PAGE: usize = 50;
/// Differently named recipients whose parent company is looked up, per company.
const MAX_LOOKUPS: usize = 6;
const STAMP: &str = "%Y-%m-%dT%H:%M:%S";

fn norm(ticker: &str) -> String {
    ticker.trim().to_uppercase().replace(['.', '/'], "-")
}

struct Form4 {
    ticker: String,
    code: String,
    owner: String,
    role: String,
    dollars: f64,
    filed: String,
    company: String,
}

/// Purchases and sales on the Form 4s filed since `since`, each form once.
fn form4s(conn: &Connection, since: NaiveDate, today: NaiveDate) -> rusqlite::Result<Vec<Form4>> {
    let mut stmt = conn.prepare(
        "SELECT financial_metadata, original_title FROM stories
         WHERE source_name IN ('SEC EDGAR 4', 'SEC EDGAR 4/A') AND json_valid(financial_metadata)
           AND json_extract(financial_metadata, '$.transaction_code') IN ('P', 'S')
           AND json_extract(financial_metadata, '$.filing_date') BETWEEN ?1 AND ?2
         ORDER BY id",
    )?;
    let mut rows = stmt.query(params![since.to_string(), today.to_string()])?;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let Ok(meta) = serde_json::from_str::<Value>(&r.get::<_, String>(0)?) else { continue };
        let title: String = r.get(1)?;
        let text = |k: &str| meta[k].as_str().unwrap_or_default().trim().replace("&amp;", "&").replace("&apos;", "'");
        let company = title.strip_suffix(" insider filing (Form 4)").unwrap_or_default().to_string();
        let owner = text("owner_name");
        let ticker = norm(&text("ticker"));
        // A company's own purchase of another firm's shares is stored under the
        // buyer's ticker: whose shares they are is not known.
        if ticker.is_empty() || owner.is_empty() || same_name(&company, &owner) {
            continue;
        }
        let accession = text("accession_number");
        if !accession.is_empty() && !seen.insert(accession) {
            continue;
        }
        let flag = |k: &str| meta[k] == true || meta[k] == 1;
        let title = text("officer_title");
        let role = if flag("is_officer") && !title.is_empty() {
            title
        } else if flag("is_officer") {
            "officer".into()
        } else if flag("is_director") {
            "director".into()
        } else {
            // Forms are stored under the ticker they were looked up by. A firm that
            // only owns 10% of another files too, under its own ticker: those would
            // show its investment as a purchase of its own shares.
            continue;
        };
        out.push(Form4 {
            ticker,
            code: text("transaction_code"),
            owner,
            role,
            dollars: meta["total_value"].as_f64().filter(|v| v.is_finite()).unwrap_or(0.0),
            filed: text("filing_date"),
            company,
        });
    }
    Ok(out)
}

/// Insider purchases per ticker, with the company's name as the forms give it.
fn insider_buys(forms: &[Form4]) -> HashMap<String, (InsiderBuys, String)> {
    let mut by_ticker: HashMap<&str, Vec<&Form4>> = HashMap::new();
    for f in forms {
        by_ticker.entry(&f.ticker).or_default().push(f);
    }
    by_ticker
        .into_iter()
        .filter_map(|(ticker, forms)| {
            let buys: Vec<&&Form4> = forms.iter().filter(|f| f.code == "P" && f.dollars >= MIN_INSIDER_DOLLARS).collect();
            let top = buys.iter().max_by(|a, b| a.dollars.partial_cmp(&b.dollars).unwrap_or(std::cmp::Ordering::Equal))?;
            let people = |forms: &mut dyn Iterator<Item = &str>| forms.collect::<HashSet<_>>().len();
            let summary = InsiderBuys {
                buyers: people(&mut buys.iter().map(|f| f.owner.as_str())),
                sellers: people(&mut forms.iter().filter(|f| f.code == "S").map(|f| f.owner.as_str())),
                dollars: buys.iter().map(|f| f.dollars).sum(),
                name: top.owner.clone(),
                role: top.role.clone(),
                filed: buys.iter().map(|f| f.filed.clone()).max()?,
            };
            Some((ticker.to_string(), (summary, top.company.clone())))
        })
        .collect()
}

struct HouseTrade {
    ticker: String,
    side: String,
    mark: Mark,
    traded: String,
    amount_low: f64,
    amount_high: Option<f64>,
    doc_id: String,
    member: String,
    district: String,
    filed: String,
    url: String,
    /// Reported within `REPORT_DAYS` of the trade.
    on_time: bool,
}

/// The House trades made since `oldest` as they stand after the members' own
/// corrections. A later report on the same stock and day is a trade of its own (a
/// spouse's, another account's) unless its row is marked as a correction. That one
/// takes the place of one trade in the member's earlier reports: the report does not
/// say which, so it is the one most like it, by side and then by amount.
fn standing_trades(conn: &Connection, oldest: NaiveDate, today: NaiveDate) -> rusqlite::Result<Vec<HouseTrade>> {
    let mut stmt = conn.prepare(
        "SELECT t.ticker, t.side, t.mark, t.traded, t.amount_low, t.amount_high, t.doc_id, f.member, f.district, f.filed, f.url,
                julianday(f.filed) - julianday(t.traded) <= ?3
         FROM house_trades t JOIN house_filings f ON f.doc_id = t.doc_id
         WHERE t.traded BETWEEN ?1 AND ?2 AND f.filed <= ?2
         ORDER BY f.filed, t.doc_id, t.seq",
    )?;
    let rows = stmt.query_map(params![oldest.to_string(), today.to_string(), REPORT_DAYS], |r| {
        let side: String = r.get(1)?;
        Ok(HouseTrade {
            ticker: r.get(0)?,
            mark: Mark::stored(r.get::<_, Option<String>>(2)?.as_deref(), &side),
            side,
            traded: r.get(3)?,
            amount_low: r.get(4)?,
            amount_high: r.get(5)?,
            doc_id: r.get(6)?,
            member: r.get(7)?,
            district: r.get(8)?,
            filed: r.get(9)?,
            url: r.get(10)?,
            on_time: r.get(11)?,
        })
    })?;
    let mut standing: Vec<HouseTrade> = Vec::new();
    for row in rows {
        let new = row?;
        if new.mark != Mark::New {
            let corrected = standing
                .iter()
                .enumerate()
                .filter(|(_, old)| {
                    old.doc_id != new.doc_id
                        && (&old.member, &old.district, &old.ticker, &old.traded)
                            == (&new.member, &new.district, &new.ticker, &new.traded)
                })
                .max_by_key(|(_, old)| (old.side == new.side, old.amount_low == new.amount_low))
                .map(|(i, _)| i);
            if let Some(i) = corrected {
                standing.remove(i);
            }
        }
        if new.mark != Mark::Deleted {
            standing.push(new);
        }
    }
    Ok(standing)
}

/// House purchases per ticker, from the reports filed since `since`.
fn politician_buys(conn: &Connection, since: NaiveDate, today: NaiveDate) -> rusqlite::Result<HashMap<String, PoliticianBuys>> {
    let mut trades = standing_trades(conn, since - chrono::Duration::days(REPORT_DAYS), today)?;
    trades.retain(|t| t.on_time && t.filed >= since.to_string());
    // The newest report first, then its newest and largest trade.
    trades.sort_by(|a, b| {
        (&b.filed, &b.traded)
            .cmp(&(&a.filed, &a.traded))
            .then(b.amount_low.partial_cmp(&a.amount_low).unwrap_or(std::cmp::Ordering::Equal))
    });
    let mut newest: HashMap<String, PoliticianBuys> = HashMap::new();
    let mut people: HashMap<(String, String), HashSet<(String, String)>> = HashMap::new();
    for t in trades {
        people.entry((t.ticker.clone(), t.side.clone())).or_default().insert((t.member.clone(), t.district.clone()));
        if t.side == "P" && !newest.contains_key(&t.ticker) {
            let buy = PoliticianBuys {
                buyers: 0,
                sellers: 0,
                name: t.member,
                district: t.district,
                filed: t.filed,
                traded: t.traded,
                amount_low: t.amount_low,
                amount_high: t.amount_high,
                url: t.url,
            };
            newest.insert(t.ticker, buy);
        }
    }
    for (ticker, buy) in &mut newest {
        let count = |side: &str| people.get(&(ticker.clone(), side.to_string())).map_or(0, HashSet::len);
        (buy.buyers, buy.sellers) = (count("P"), count("S"));
    }
    Ok(newest)
}

#[derive(Debug, Clone, PartialEq)]
struct Award {
    id: String,
    recipient: String,
    dollars: f64,
    agency: String,
    signed: NaiveDate,
}

/// The awards of one answer that are new since `since`. An answer without a list
/// is an error, not "no contracts".
fn parse_awards(body: &Value, since: NaiveDate, today: NaiveDate) -> anyhow::Result<Vec<Award>> {
    let list = body["results"].as_array().ok_or_else(|| anyhow::anyhow!("the contract search gave no list"))?;
    let text = |a: &Value, k: &str| a[k].as_str().unwrap_or_default().trim().to_string();
    Ok(list
        .iter()
        .filter_map(|a| {
            let id = text(a, "generated_internal_id");
            // It becomes part of an address.
            let plain = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || "_-".contains(c));
            let signed: NaiveDate = text(a, "Base Obligation Date").parse().ok()?;
            let dollars = a["Award Amount"].as_f64().filter(|d| *d >= MIN_CONTRACT_DOLLARS)?;
            (plain && signed >= since && signed <= today).then(|| Award {
                id,
                recipient: text(a, "Recipient Name"),
                dollars,
                agency: text(a, "Awarding Agency"),
                signed,
            })
        })
        .collect())
}

fn summarize(awards: &[Award], more: bool) -> Option<NewContracts> {
    let top = awards.iter().max_by(|a, b| a.dollars.partial_cmp(&b.dollars).unwrap_or(std::cmp::Ordering::Equal))?;
    Some(NewContracts {
        count: awards.len(),
        more,
        dollars: top.dollars,
        agency: top.agency.clone(),
        recipient: top.recipient.clone(),
        signed: top.signed.to_string(),
        url: format!("https://www.usaspending.gov/award/{}", top.id),
    })
}

async fn answer(request: reqwest::RequestBuilder) -> anyhow::Result<Value> {
    let resp = request.send().await?;
    if !resp.status().is_success() {
        anyhow::bail!("USASpending answered {}", resp.status());
    }
    Ok(resp.json().await?)
}

/// The company's new contracts. The search matches any recipient whose name has the
/// words, so each recipient must be proven to be the company, by its own name or by
/// the parent the government has on file ("Accenture Federal Services" -> "Accenture plc").
async fn new_contracts(
    client: &reqwest::Client,
    companies: &mut Companies<'_>,
    ticker: &str,
    name: &str,
    since: NaiveDate,
    today: NaiveDate,
    calls: &mut u32,
) -> anyhow::Result<Option<NewContracts>> {
    let words = short_name(name);
    if words.chars().count() < 3 {
        return Ok(None);
    }
    let query = json!({
        "filters": {
            "time_period": [{ "start_date": since.to_string(), "end_date": today.to_string(), "date_type": "new_awards_only" }],
            "recipient_search_text": [words],
            "award_amounts": [{ "lower_bound": MIN_CONTRACT_DOLLARS }],
            "award_type_codes": ["A", "B", "C", "D"],
        },
        "fields": ["Award ID", "Recipient Name", "Award Amount", "Awarding Agency", "Base Obligation Date", "generated_internal_id"],
        "limit": PAGE, "page": 1, "sort": "Award Amount", "order": "desc",
    });
    *calls += 1;
    let body = answer(client.post(format!("{AWARDS}/search/spending_by_award/")).json(&query)).await?;
    let mut awards = parse_awards(&body, since, today)?;

    let mut ours: HashMap<String, bool> = HashMap::new();
    let mut lookups = 0;
    let mut more = body["page_metadata"]["hasNext"] == true;
    for a in &awards {
        if ours.contains_key(&a.recipient) {
            continue;
        }
        let mut proven = companies.belongs(-1, &a.recipient, ticker);
        if !proven && lookups >= MAX_LOOKUPS {
            more = true;
        } else if !proven {
            lookups += 1;
            tokio::time::sleep(CALL_GAP).await;
            *calls += 1;
            let detail = answer(client.get(format!("{AWARDS}/awards/{}/", a.id))).await?;
            let parent = detail["recipient"]["parent_recipient_name"].as_str().unwrap_or_default();
            proven = !parent.is_empty() && companies.belongs(-1, parent, ticker);
        }
        ours.insert(a.recipient.clone(), proven);
    }
    awards.retain(|a| ours.get(&a.recipient) == Some(&true));
    Ok(summarize(&awards, more))
}

/// The company's name on file for a ticker: from the SEC's own list when it is
/// there, else the one on the insider forms if that is proven to be this company.
fn company_name(conn: &Connection, companies: &mut Companies<'_>, ticker: &str, on_forms: &str) -> Option<String> {
    let filed: Option<String> = conn
        .query_row(
            "SELECT e.name FROM entity_tickers et JOIN entities e ON e.id = et.entity_id
             WHERE REPLACE(UPPER(et.ticker), '.', '-') = ?1 AND et.confidence >= 0.95
             ORDER BY e.name = UPPER(e.name), et.confidence DESC, e.id LIMIT 1",
            [ticker],
            |r| r.get(0),
        )
        .ok();
    filed
        .or_else(|| (!on_forms.is_empty() && companies.belongs(-1, on_forms, ticker)).then(|| on_forms.to_string()))
        .map(|n| plain_name(&n))
        .filter(|n| !n.is_empty())
}

pub fn store(conn: &Connection, items: &[LineUp], now: NaiveDateTime) -> anyhow::Result<()> {
    let day = now.date();
    conn.execute("DELETE FROM stock_line_ups WHERE day < ?1", [(day - chrono::Duration::days(KEEP_DAYS)).to_string()])?;
    conn.execute(
        "INSERT OR REPLACE INTO stock_line_ups (day, read_at, items) VALUES (?1, ?2, ?3)",
        params![day.to_string(), now.format(STAMP).to_string(), serde_json::to_string(items)?],
    )?;
    Ok(())
}

/// The contracts of the last stored list that are still recent enough, by ticker.
fn known_contracts(conn: &Connection, since: NaiveDate) -> HashMap<String, NewContracts> {
    let items: Option<String> =
        conn.query_row("SELECT items FROM stock_line_ups ORDER BY day DESC LIMIT 1", [], |r| r.get(0)).ok();
    let items: Vec<LineUp> = items.and_then(|i| serde_json::from_str(&i).ok()).unwrap_or_default();
    items.into_iter().filter(|i| i.contracts.signed >= since.to_string()).map(|i| (i.ticker, i.contracts)).collect()
}

fn fresh(conn: &Connection, now: NaiveDateTime) -> bool {
    conn.query_row("SELECT MAX(read_at) FROM stock_line_ups", [], |r| r.get::<_, Option<String>>(0))
        .ok()
        .flatten()
        .and_then(|s| NaiveDateTime::parse_from_str(&s, STAMP).ok())
        .is_some_and(|at| at <= now && now - at < chrono::Duration::hours(REFRESH_HOURS))
}

fn switched_off(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_lowercase().as_str(), "off" | "false" | "0"))
}

/// Newest first; the same day by name, so the order does not jump between readings.
fn sort(items: &mut [LineUp]) {
    items.sort_by(|a, b| b.latest.cmp(&a.latest).then_with(|| a.ticker.cmp(&b.ticker)));
}

/// Read the new House reports, find the line-ups and store the day's list. Returns
/// how many there are, or None when there was nothing to do: switched off, no
/// database yet, or a recent reading (`force` skips that check).
pub async fn refresh(db_path: &std::path::Path, force: bool) -> anyhow::Result<Option<usize>> {
    if switched_off(std::env::var("PULSE_LINE_UPS").ok().as_deref()) || !db_path.exists() {
        return Ok(None);
    }
    let conn = Connection::open(db_path)?;
    conn.busy_timeout(Duration::from_secs(10))?;
    // This runs before the briefing has brought the schema up to date.
    crate::db::run_migrations(&conn)?;
    let now = chrono::Local::now().naive_local();
    if !force && fresh(&conn, now) {
        return Ok(None);
    }
    let today = now.date();
    let since = today - chrono::Duration::days(WINDOW_DAYS);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .connect_timeout(Duration::from_secs(10))
        .user_agent("Pulse/1.0 (news reader)")
        .build()?;

    let mut calls = 0;
    let deadline = tokio::time::Instant::now() + BUDGET;
    let house = house_trades::update(&conn, &client, since, today, deadline, &mut calls).await;
    crate::db::log_fetch_calls(&conn, "house_clerk", "line_ups", calls);
    let house = match house {
        Ok(update) => update,
        Err(e) => {
            let stored: i64 = conn.query_row("SELECT COUNT(*) FROM house_filings", [], |r| r.get(0))?;
            if stored == 0 {
                return Err(e);
            }
            tracing::warn!("Line-ups: no new House reports, using those already read: {e:#}");
            Default::default()
        }
    };

    let politicians = politician_buys(&conn, since, today)?;
    let mut both: Vec<(String, InsiderBuys, String, PoliticianBuys)> = insider_buys(&form4s(&conn, since, today)?)
        .into_iter()
        .filter_map(|(ticker, (insiders, name))| {
            let politicians = politicians.get(&ticker)?.clone();
            Some((ticker, insiders, name, politicians))
        })
        .collect();
    both.sort_by(|a, b| a.0.cmp(&b.0));

    let mut calls = 0;
    let deadline = tokio::time::Instant::now() + BUDGET;
    let checked = both.len();
    let known = known_contracts(&conn, since);
    let mut companies = Companies::new(&conn);
    let mut items = Vec::new();
    for (ticker, insiders, on_forms, politicians) in both {
        let Some(company) = company_name(&conn, &mut companies, &ticker, &on_forms) else { continue };
        if calls > 0 {
            tokio::time::sleep(CALL_GAP).await;
        }
        let search = new_contracts(&client, &mut companies, &ticker, &company, since, today, &mut calls);
        let answer = match tokio::time::timeout_at(deadline, search).await {
            Ok(answer) => answer,
            Err(_) => Err(anyhow::anyhow!("no time left ({} seconds for all)", BUDGET.as_secs())),
        };
        // One company that cannot be asked must not cost the others.
        let contracts = answer.unwrap_or_else(|e| {
            tracing::warn!("Line-ups: contracts of {ticker} not read, using the last known: {e:#}");
            known.get(&ticker).cloned()
        });
        if let Some(contracts) = contracts {
            let latest = [&insiders.filed, &politicians.filed, &contracts.signed].into_iter().max().cloned().unwrap_or_default();
            items.push(LineUp { ticker, company, latest, insiders, politicians, contracts });
        }
    }
    crate::db::log_fetch_calls(&conn, "usaspending", "line_ups", calls);
    sort(&mut items);
    store(&conn, &items, now)?;
    tracing::info!(
        "Line-ups: {} of {checked} stocks bought by both insiders and House members also signed a contract [{}]; House reports: {} read, {} unreadable, {} left for the next run",
        items.len(),
        items.iter().map(|i| i.ticker.as_str()).collect::<Vec<_>>().join(", "),
        house.read,
        house.unreadable,
        house.left,
    );
    Ok(Some(items.len()))
}

pub async fn refresh_if_stale(db_path: &std::path::Path) -> anyhow::Result<Option<usize>> {
    refresh(db_path, false).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    const TODAY: &str = "2026-12-22";
    const SINCE: &str = "2026-09-23";

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::run_migrations(&conn).unwrap();
        conn.execute("INSERT INTO briefings (id, date) VALUES (1, '2026-12-22')", []).unwrap();
        conn
    }

    /// (ticker, owner, code, dollars, filed, accession), filed under `company`.
    fn form4(conn: &Connection, company: &str, f: (&str, &str, &str, f64, &str, &str)) {
        let meta = json!({
            "ticker": f.0, "owner_name": f.1, "transaction_code": f.2, "total_value": f.3, "filing_date": f.4,
            "accession_number": f.5, "is_director": true, "is_officer": false,
        });
        conn.execute(
            "INSERT INTO stories (briefing_id, sector, original_title, original_url, source_name, headline, summary, key_facts,
                why_it_matters, what_to_watch, url_hash, title_hash, source_type, financial_metadata)
             VALUES (1, 'finance', ?1, 'u', 'SEC EDGAR 4', 'h', 's', '[]', 'w', 'w', 'a', 'b', 'financial', ?2)",
            params![format!("{company} insider filing (Form 4)"), meta.to_string()],
        )
        .unwrap();
    }

    fn buys(conn: &Connection) -> HashMap<String, (InsiderBuys, String)> {
        insider_buys(&form4s(conn, d(SINCE), d(TODAY)).unwrap())
    }

    #[test]
    fn insider_buys_count_each_form_once_and_skip_the_small_ones() {
        let conn = db();
        form4(&conn, "Acme Corp", ("ACME", "Doe Jane", "P", 50_000.0, "2026-11-02", "a1"));
        form4(&conn, "Acme Corp", ("ACME", "Doe Jane", "P", 50_000.0, "2026-11-02", "a1"));
        form4(&conn, "Acme Corp", ("ACME", "Roe Rick", "P", 90_000.0, "2026-10-02", "a2"));
        form4(&conn, "Acme Corp", ("ACME", "Poe Paul", "P", 3_000.0, "2026-12-02", "a3"));
        form4(&conn, "Acme Corp", ("ACME", "Moe Mary", "S", 3_000.0, "2026-12-02", "a4"));
        form4(&conn, "Plan Co", ("PLAN", "Staff One", "P", 4_000.0, "2026-12-02", "b1"));
        form4(&conn, "Old Co", ("OLD", "Doe Jane", "P", 90_000.0, "2026-08-02", "c1"));
        form4(&conn, "Fund Holdings Inc", ("FUND", "FUND HOLDINGS LLC", "P", 9e6, "2026-12-02", "d1"));
        // Owns 10% of some other firm: whose shares it bought is not stored.
        form4(&conn, "Parent Inc", ("PRNT", "Subsidiary Ltd", "P", 9e6, "2026-12-02", "e1"));
        conn.execute(
            "UPDATE stories SET financial_metadata = json_set(financial_metadata, '$.is_director', json('false'),
                '$.is_ten_percent_owner', json('true')) WHERE financial_metadata LIKE '%PRNT%'",
            [],
        )
        .unwrap();
        let got = buys(&conn);
        assert_eq!(got.keys().collect::<Vec<_>>(), vec!["ACME"]);
        let (acme, name) = &got["ACME"];
        assert_eq!(name, "Acme Corp");
        assert_eq!((acme.buyers, acme.sellers, acme.dollars), (2, 1, 140_000.0));
        assert_eq!((acme.name.as_str(), acme.role.as_str(), acme.filed.as_str()), ("Roe Rick", "director", "2026-11-02"));
    }

    fn house(conn: &Connection, doc: &str, member: &str, filed: &str, trades: &[(&str, &str, &str, f64)]) {
        conn.execute(
            "INSERT INTO house_filings (doc_id, member, district, filed, url, status) VALUES (?1, ?2, 'NJ07', ?3, 'https://x/' || ?1, 'read')",
            params![doc, member, filed],
        )
        .unwrap();
        for (i, (ticker, side, traded, low)) in trades.iter().enumerate() {
            conn.execute(
                "INSERT INTO house_trades (doc_id, seq, ticker, side, traded, amount_low) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![doc, i as i64, ticker, side, traded, low],
            )
            .unwrap();
        }
    }

    #[test]
    fn house_buys_name_the_newest_report_and_count_people_once() {
        let conn = db();
        house(&conn, "1", "Ann A", "2026-10-10", &[("ACME", "P", "2026-10-01", 1001.0), ("ACME", "P", "2026-10-02", 1001.0)]);
        house(&conn, "2", "Bob B", "2026-12-10", &[("ACME", "P", "2026-12-01", 15001.0), ("ACME", "S", "2026-12-02", 1001.0)]);
        // Bought long before it was reported, reported too long ago, only sold.
        house(&conn, "3", "Cat C", "2026-12-11", &[("LATE", "P", "2026-09-01", 1001.0)]);
        house(&conn, "4", "Dan D", "2026-08-11", &[("OLD", "P", "2026-08-01", 1001.0)]);
        house(&conn, "5", "Eve E", "2026-12-11", &[("SOLD", "S", "2026-12-01", 1001.0)]);
        let got = politician_buys(&conn, d(SINCE), d(TODAY)).unwrap();
        assert_eq!(got.keys().collect::<Vec<_>>(), vec!["ACME"]);
        let acme = &got["ACME"];
        assert_eq!((acme.buyers, acme.sellers), (2, 1));
        assert_eq!((acme.name.as_str(), acme.traded.as_str(), acme.amount_low, acme.amount_high), ("Bob B", "2026-12-01", 15001.0, None));
    }

    fn mark(conn: &Connection, doc: &str, mark: &str) {
        conn.execute("UPDATE house_trades SET mark = ?2 WHERE doc_id = ?1", params![doc, mark]).unwrap();
    }

    /// (buyers, sellers, smallest amount of the purchase shown) of ACME.
    fn acme(conn: &Connection) -> Option<(usize, usize, f64)> {
        politician_buys(conn, d(SINCE), d(TODAY)).unwrap().get("ACME").map(|b| (b.buyers, b.sellers, b.amount_low))
    }

    #[test]
    fn a_corrected_report_replaces_the_first_one() {
        let conn = db();
        house(&conn, "1", "Ann A", "2026-10-10", &[("ACME", "P", "2026-10-01", 1001.0)]);
        house(&conn, "2", "Ann A", "2026-10-20", &[("ACME", "S", "2026-10-01", 1001.0)]);
        mark(&conn, "2", "A");
        assert_eq!(acme(&conn), None, "it was a sale after all");
        house(&conn, "3", "Ann A", "2026-10-21", &[("ACME", "P", "2026-10-01", 15001.0)]);
        mark(&conn, "3", "A");
        assert_eq!(acme(&conn), Some((1, 0, 15001.0)), "corrected twice");
        house(&conn, "4", "Ann A", "2026-10-22", &[("ACME", "P", "2026-10-01", 15001.0)]);
        mark(&conn, "4", "D");
        assert_eq!(acme(&conn), None, "the member took it back");
        // Taken back in a report read before marks were kept.
        house(&conn, "5", "Bob B", "2026-10-10", &[("ACME", "P", "2026-10-01", 1001.0)]);
        house(&conn, "6", "Bob B", "2026-10-20", &[("ACME", "D", "2026-10-01", 1001.0)]);
        assert_eq!(acme(&conn), None);
    }

    #[test]
    fn a_second_trade_on_the_same_day_does_not_hide_the_first() {
        let conn = db();
        house(&conn, "1", "Ann A", "2026-10-10", &[("ACME", "P", "2026-10-01", 1001.0)]);
        house(&conn, "2", "Ann A", "2026-10-20", &[("ACME", "S", "2026-10-01", 1001.0)]);
        mark(&conn, "1", "N");
        mark(&conn, "2", "N");
        assert_eq!(acme(&conn), Some((1, 1, 1001.0)), "the spouse's sale is not a correction");
        // Two purchases by one member are still one buyer.
        house(&conn, "3", "Ann A", "2026-10-20", &[("ACME", "P", "2026-10-01", 15001.0)]);
        mark(&conn, "3", "N");
        assert_eq!(acme(&conn), Some((1, 1, 15001.0)));
    }

    #[test]
    fn a_correction_takes_the_place_of_one_trade_only() {
        let conn = db();
        house(&conn, "1", "Ann A", "2026-10-10", &[("ACME", "P", "2026-10-01", 1001.0), ("ACME", "S", "2026-10-01", 1001.0)]);
        house(&conn, "2", "Bob B", "2026-10-11", &[("ACME", "S", "2026-10-01", 1001.0)]);
        // The sale is corrected: the purchase stands. So does another member's trade.
        house(&conn, "3", "Ann A", "2026-10-20", &[("ACME", "S", "2026-10-01", 50001.0)]);
        mark(&conn, "3", "A");
        assert_eq!(acme(&conn), Some((1, 2, 1001.0)));
        house(&conn, "4", "Ann A", "2026-10-21", &[("ACME", "S", "2026-10-01", 50001.0)]);
        mark(&conn, "4", "D");
        assert_eq!(acme(&conn), Some((1, 1, 1001.0)));
        // Of two purchases the one with the same amount is taken back.
        house(&conn, "5", "Ann A", "2026-10-22", &[("ACME", "P", "2026-10-01", 15001.0)]);
        house(&conn, "6", "Ann A", "2026-10-23", &[("ACME", "P", "2026-10-01", 1001.0)]);
        mark(&conn, "6", "D");
        assert_eq!(acme(&conn), Some((1, 1, 15001.0)));
    }

    #[test]
    fn only_new_large_contracts_count() {
        let award = |id: &str, dollars: f64, signed: Value| {
            json!({ "generated_internal_id": id, "Recipient Name": "ACME FEDERAL LLC", "Award Amount": dollars,
                    "Awarding Agency": "Department of Energy", "Base Obligation Date": signed })
        };
        let body = json!({ "results": [
            award("CONT_AWD_1", 2e6, json!("2026-10-01")),
            award("CONT_AWD_2", 5e6, json!("2026-11-01")),
            award("CONT_AWD_3", 9e6, json!("2018-11-01")),
            award("CONT_AWD_4", 9e6, Value::Null),
            award("CONT_AWD_5", 5e5, json!("2026-11-01")),
            award("../../x", 9e6, json!("2026-11-01")),
        ]});
        let awards = parse_awards(&body, d(SINCE), d(TODAY)).unwrap();
        let got = summarize(&awards, false).unwrap();
        assert_eq!((got.count, got.dollars, got.signed.as_str()), (2, 5e6, "2026-11-01"));
        assert_eq!(got.url, "https://www.usaspending.gov/award/CONT_AWD_2");
        assert_eq!(summarize(&[], false), None);
        assert!(parse_awards(&json!({ "detail": "busy" }), d(SINCE), d(TODAY)).is_err());
    }

    #[test]
    fn a_reading_replaces_the_days_earlier_one_even_when_empty() {
        let conn = db();
        let at = |s: &str| NaiveDateTime::parse_from_str(s, STAMP).unwrap();
        assert!(!fresh(&conn, at("2026-12-22T08:00:00")));
        let item: LineUp = serde_json::from_value(json!({
            "ticker": "ACME", "company": "Acme Corp", "latest": "2026-12-10",
            "insiders": { "buyers": 1, "sellers": 0, "dollars": 5e4, "name": "Doe Jane", "role": "", "filed": "2026-11-02" },
            "politicians": { "buyers": 1, "sellers": 0, "name": "Bob B", "district": "NJ07", "filed": "2026-12-10",
                "traded": "2026-12-01", "amount_low": 1001.0, "amount_high": null, "url": "u" },
            "contracts": { "count": 1, "more": false, "dollars": 2e6, "agency": "Energy", "recipient": "ACME", "signed": "2026-10-01", "url": "u" },
        }))
        .unwrap();
        store(&conn, std::slice::from_ref(&item), at("2026-12-22T08:00:00")).unwrap();
        assert!(fresh(&conn, at("2026-12-22T10:59:00")));
        assert!(!fresh(&conn, at("2026-12-22T11:00:00")));
        assert_eq!(known_contracts(&conn, d(SINCE)).get("ACME"), Some(&item.contracts));
        assert!(known_contracts(&conn, d("2026-10-02")).is_empty(), "signed too long ago by now");
        store(&conn, &[], at("2026-12-22T11:00:00")).unwrap();
        let items: String = conn.query_row("SELECT items FROM stock_line_ups", [], |r| r.get(0)).unwrap();
        assert_eq!(items, "[]");

        let mut list = [LineUp { ticker: "B".into(), ..item.clone() }, LineUp { latest: "2026-12-11".into(), ..item.clone() }, item];
        list[2].ticker = "A".into();
        sort(&mut list);
        assert_eq!(list.each_ref().map(|i| i.ticker.as_str()), ["ACME", "A", "B"]);
    }

    /// The House trades must never reach what the trading signals are computed from.
    #[test]
    fn nothing_that_trades_reads_these_tables() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut dirs = vec![src];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                if ["line_ups.rs", "house_trades.rs"].contains(&name.as_str()) {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                for table in ["house_trades ", "house_filings", "stock_line_ups"] {
                    assert!(!text.contains(table), "{} reads {table}", path.display());
                }
            }
        }
    }

    #[test]
    fn the_switch_reads_the_usual_words() {
        assert!(switched_off(Some(" OFF ")) && switched_off(Some("false")) && switched_off(Some("0")));
        assert!(!switched_off(None) && !switched_off(Some("on")) && !switched_off(Some("")));
    }
}
