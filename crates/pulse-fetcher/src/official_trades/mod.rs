//! Trades disclosed by the President, the Vice President and the government's
//! top officials (tables `official_filings` and `official_trades`, migration
//! 051), for the Signals page.
//!
//! The U.S. Office of Government Ethics publishes these people's periodic
//! transaction reports (OGE Form 278-T) as PDFs, with a public list. One pass
//! asks the list for the newest reports (two requests, at most every
//! `REFRESH_HOURS`) and reads a few of the PDFs not read yet, newest first.
//!
//! It is reading matter. Nothing here feeds a signal, a score or an order, and
//! nothing is written to stories or entities, from which news momentum is
//! counted.
//!
//! Who counts: the President, the Vice President and the officials paid at
//! Executive Schedule levels I and II (cabinet secretaries, their deputies, the
//! heads of the large agencies). Only their reports are published directly;
//! other officials' are handed out on a signed request and are left alone.
//!
//! `PULSE_OFFICIAL_TRADES=off` switches it off.

mod companies;
mod layout;
mod report;

use chrono::{NaiveDate, NaiveDateTime};
use companies::Companies;
use regex::Regex;
use report::Report;
use rusqlite::{Connection, params};
use serde_json::Value;
use std::sync::LazyLock;
use std::time::Duration;

const LIST: &str = "https://extapps2.oge.gov/201/Presiden.nsf/API.xsp/v3/rest";
const SOURCE: &str = "oge";
/// How the list calls a 278-T.
const KIND: &str = "278 Transaction";
/// Entries asked for per request, newest first.
const PAGE: usize = 100;
/// Reports posted longer ago than this are not taken in.
const WINDOW_DAYS: i64 = 180;
/// The list is asked again after this long. It grows once a night.
const REFRESH_HOURS: i64 = 6;
/// PDFs read in one pass. The rest waits for the next one.
const PER_PASS: usize = 15;
/// Downloads of one report before it is given up as unreadable.
const MAX_ATTEMPTS: i64 = 5;
/// One pass may take this long. It runs before the briefing, which must not
/// wait on a slow source.
const BUDGET: Duration = Duration::from_secs(60);
const CALL_GAP: Duration = Duration::from_millis(300);
/// The largest report so far has 26 MB.
const MAX_PDF: usize = 60 * 1024 * 1024;
const STAMP: &str = "%Y-%m-%dT%H:%M:%S";

/// One report on the list.
#[derive(Debug, Clone, PartialEq)]
struct Filing {
    doc_id: String,
    person: String,
    title: String,
    agency: Option<String>,
    posted: NaiveDate,
    url: String,
}

/// The office's own PDF and the id in its address; None for "Request this
/// Document" and for anything else.
fn document(kind: &str) -> Option<(String, String)> {
    static LINK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"href=['"](https://extapps2\.oge\.gov/201/Presiden\.nsf/PAS(?:\+|%20)Index/([0-9A-Fa-f]{32})/(?:\$|%24)FILE/[^'"<>\s/]+\.pdf)['"]"#).unwrap()
    });
    let c = LINK.captures(kind)?;
    Some((c[2].to_uppercase(), c[1].replace("&amp;", "&")))
}

fn is_top_official(title: &str, level: &str) -> bool {
    matches!(title, "President" | "Vice President") || matches!(level, "Level I" | "Level II")
}

/// The reports worth reading in one page of the list.
fn parse_list(body: &Value) -> anyhow::Result<Vec<Filing>> {
    let rows = body["data"].as_array().ok_or_else(|| anyhow::anyhow!("the ethics office's reply holds no list"))?;
    let text = |row: &Value, key: &str| row[key].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
    Ok(rows
        .iter()
        .filter_map(|row| {
            let kind = text(row, "type");
            let (person, title, agency) = (text(row, "name"), text(row, "title"), text(row, "agency"));
            if !kind.contains(KIND) || person.is_empty() || !is_top_official(&title, &text(row, "level")) {
                return None;
            }
            let (doc_id, url) = document(&kind)?;
            let posted = text(row, "docDate").get(..10)?.parse().ok()?;
            Some(Filing { doc_id, person, title, agency: (!agency.is_empty() && agency != "n/a").then_some(agency), posted, url })
        })
        .collect())
}

/// One page of the list: reports of this kind, newest first, where `column`
/// holds `value` anywhere in its text (the list searches that way).
async fn fetch_list(client: &reqwest::Client, column: usize, value: &str) -> anyhow::Result<Vec<Filing>> {
    let mut query: Vec<(String, String)> = vec![("draw".into(), "1".into())];
    for (i, name) in ["docDate", "title", "type", "name", "agency", "level"].into_iter().enumerate() {
        let search = match i {
            2 => KIND,
            i if i == column => value,
            _ => "",
        };
        query.push((format!("columns[{i}][data]"), name.into()));
        query.push((format!("columns[{i}][searchable]"), "true".into()));
        query.push((format!("columns[{i}][orderable]"), "true".into()));
        query.push((format!("columns[{i}][search][value]"), search.into()));
        query.push((format!("columns[{i}][search][regex]"), "false".into()));
    }
    for (key, v) in [("order[0][column]", "0"), ("order[0][dir]", "desc"), ("start", "0"), ("search[value]", ""), ("search[regex]", "false")] {
        query.push((key.into(), v.into()));
    }
    query.push(("length".into(), PAGE.to_string()));
    let body: Value = client.get(LIST).query(&query).send().await?.error_for_status()?.json().await?;
    parse_list(&body)
}

const TITLE_COLUMN: usize = 1;
const LEVEL_COLUMN: usize = 5;

/// Put new reports on the list. One that was replaced by an amended file (same
/// document, another address) is read again. Returns how many are new.
fn store_list(conn: &Connection, filings: &[Filing], now: NaiveDateTime) -> anyhow::Result<usize> {
    let tx = conn.unchecked_transaction()?;
    let mut new = 0;
    for f in filings {
        if (now.date() - f.posted).num_days() > WINDOW_DAYS {
            continue;
        }
        let changed = tx.execute(
            "INSERT INTO official_filings (doc_id, person, title, agency, posted, url, listed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(doc_id) DO UPDATE SET url = excluded.url, posted = excluded.posted, status = 'pending', attempts = 0
             WHERE url <> excluded.url",
            params![f.doc_id, f.person, f.title, f.agency, f.posted.to_string(), f.url, now.format(STAMP).to_string()],
        )?;
        if changed > 0 {
            // The replaced file's trades must not stand under the new address.
            tx.execute("DELETE FROM official_trades WHERE doc_id = ?1", [&f.doc_id])?;
            new += changed;
        }
    }
    tx.execute(
        "INSERT INTO official_trades_state (id, checked_at) VALUES (1, ?1) ON CONFLICT(id) DO UPDATE SET checked_at = excluded.checked_at",
        [now.format(STAMP).to_string()],
    )?;
    tx.commit()?;
    Ok(new)
}

/// Whether the list was asked for less than `REFRESH_HOURS` ago. A stamp in the
/// future (the clock went back) does not count.
fn fresh(conn: &Connection, now: NaiveDateTime) -> bool {
    conn.query_row("SELECT checked_at FROM official_trades_state WHERE id = 1", [], |r| r.get::<_, String>(0))
        .ok()
        .and_then(|s| NaiveDateTime::parse_from_str(&s, STAMP).ok())
        .is_some_and(|last| (chrono::Duration::zero()..chrono::Duration::hours(REFRESH_HOURS)).contains(&(now - last)))
}

struct Pending {
    doc_id: String,
    url: String,
    posted: NaiveDate,
}

fn pending(conn: &Connection) -> anyhow::Result<Vec<Pending>> {
    let mut stmt = conn.prepare(
        "SELECT doc_id, url, posted FROM official_filings WHERE status = 'pending' ORDER BY attempts, posted DESC, doc_id LIMIT ?1",
    )?;
    let rows = stmt.query_map([PER_PASS as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?)))?;
    let mut out = Vec::new();
    for row in rows {
        let (doc_id, url, posted) = row?;
        out.push(Pending { doc_id, url, posted: posted.parse()? });
    }
    Ok(out)
}

fn store_report(conn: &Connection, doc_id: &str, report: &Report, companies: &Companies, now: NaiveDateTime) -> anyhow::Result<()> {
    let status = match (report.trades.is_empty(), report.unread) {
        (true, _) => "unreadable",
        (false, 0) => "read",
        (false, _) => "partial",
    };
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM official_trades WHERE doc_id = ?1", [doc_id])?;
    for (i, t) in report.trades.iter().enumerate() {
        tx.execute(
            "INSERT INTO official_trades (doc_id, line, description, ticker, side, trade_date, amount_low, amount_high)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                doc_id,
                (i + 1) as i64,
                t.description,
                companies.ticker(&t.description),
                t.side.as_str(),
                t.date.map(|d| d.to_string()),
                t.amount.low,
                t.amount.high,
            ],
        )?;
    }
    tx.execute(
        "UPDATE official_filings SET status = ?2, scanned = ?3, lines_unread = ?4, read_at = ?5 WHERE doc_id = ?1",
        params![doc_id, status, report.scanned, report.unread as i64, now.format(STAMP).to_string()],
    )?;
    tx.commit()?;
    Ok(())
}

/// The site could not be reached at all, which says nothing about the report
/// asked for: it keeps its attempts, and the pass ends instead of trying the rest.
fn is_unreachable(e: &anyhow::Error) -> bool {
    e.downcast_ref::<reqwest::Error>().is_some_and(reqwest::Error::is_connect)
}

/// A download that failed is tried again at a later pass, `MAX_ATTEMPTS` times.
fn note_failure(conn: &Connection, doc_id: &str) -> anyhow::Result<()> {
    conn.execute(
        "UPDATE official_filings SET attempts = attempts + 1,
                status = CASE WHEN attempts + 1 >= ?2 THEN 'unreadable' ELSE status END
         WHERE doc_id = ?1",
        params![doc_id, MAX_ATTEMPTS],
    )?;
    Ok(())
}

async fn fetch_report(client: &reqwest::Client, p: &Pending) -> anyhow::Result<Report> {
    let mut resp = client.get(&p.url).send().await?.error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > MAX_PDF {
            anyhow::bail!("the report is larger than {MAX_PDF} bytes");
        }
    }
    read_apart(&bytes, p.posted).await
}

/// The `--mode` in which this program reads one PDF from stdin and does nothing
/// else (`reader`).
pub const READER_MODE: &str = "read-official-report";

/// Read a PDF in a process of its own. The file comes from outside, and one that
/// sends the PDF library in circles would end or hold up this program, which has
/// a briefing to make and positions to look after. The child gets no environment
/// (so no keys) and dies when the caller's time is up.
async fn read_apart(pdf: &[u8], posted: NaiveDate) -> anyhow::Result<Report> {
    use tokio::io::AsyncWriteExt;
    let mut child = tokio::process::Command::new(std::env::current_exe()?)
        .args(["--mode", READER_MODE, "--start", &posted.to_string()])
        .env_clear()
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let mut stdin = child.stdin.take().ok_or_else(|| anyhow::anyhow!("the PDF reader takes no input"))?;
    // The child reads everything before it answers.
    stdin.write_all(pdf).await?;
    drop(stdin);
    let out = child.wait_with_output().await?;
    if !out.status.success() {
        anyhow::bail!("the PDF reader gave up on this file ({})", out.status);
    }
    // The answer is the last line: a library may have printed something before it.
    let text = String::from_utf8(out.stdout)?;
    Ok(serde_json::from_str(text.lines().last().unwrap_or(""))?)
}

/// The child's side of `read_apart`: a PDF on stdin, the report as one line of
/// JSON on stdout. Opens no database and makes no request.
pub fn reader(posted: Option<&str>) -> anyhow::Result<()> {
    use std::io::Read;
    let posted = posted.ok_or_else(|| anyhow::anyhow!("--start must give the day the report was posted"))?.parse()?;
    let mut pdf = Vec::new();
    std::io::stdin().take(MAX_PDF as u64).read_to_end(&mut pdf)?;
    let report = report::parse(&layout::read(&pdf)?, posted);
    println!("\n{}", serde_json::to_string(&report)?);
    Ok(())
}

fn switched_off(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_lowercase().as_str(), "off" | "false" | "0"))
}

/// What one pass did.
#[derive(Debug, Default, PartialEq)]
pub struct Pass {
    pub new: usize,
    pub read: usize,
    pub waiting: usize,
}

/// Ask for the list when that is due (`force` asks anyway) and read some of the
/// reports that wait. None when it is switched off or there is no database yet.
pub async fn refresh(db_path: &std::path::Path, force: bool) -> anyhow::Result<Option<Pass>> {
    if switched_off(std::env::var("PULSE_OFFICIAL_TRADES").ok().as_deref()) || !db_path.exists() {
        return Ok(None);
    }
    let conn = Connection::open(db_path)?;
    conn.busy_timeout(Duration::from_secs(10))?;
    // This runs before the briefing has brought the schema up to date.
    crate::db::run_migrations(&conn)?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(45))
        .connect_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("Pulse/1.0 (pulse-app@example.com)")
        .build()?;
    let deadline = tokio::time::Instant::now() + BUDGET;
    let mut calls = 0;
    let done = pass(&conn, &client, force, deadline, &mut calls).await;
    crate::db::log_fetch_calls(&conn, SOURCE, "official_trades", calls);
    done.map(Some)
}

async fn pass(
    conn: &Connection,
    client: &reqwest::Client,
    force: bool,
    deadline: tokio::time::Instant,
    calls: &mut u32,
) -> anyhow::Result<Pass> {
    let late = || anyhow::anyhow!("the ethics office took longer than {} seconds", BUDGET.as_secs());
    let mut done = Pass::default();
    if force || !fresh(conn, chrono::Local::now().naive_local()) {
        let mut listed = Vec::new();
        // "Level I" is also found in "Level II", "President" in "Vice President".
        for (column, value) in [(LEVEL_COLUMN, "Level I"), (TITLE_COLUMN, "President")] {
            *calls += 1;
            listed.extend(tokio::time::timeout_at(deadline, fetch_list(client, column, value)).await.map_err(|_| late())??);
            tokio::time::sleep(CALL_GAP).await;
        }
        // There are always some: an empty list is a broken reply.
        if listed.is_empty() {
            anyhow::bail!("the ethics office's list names no report of a top official");
        }
        done.new = store_list(conn, &listed, chrono::Local::now().naive_local())?;
    }
    let waiting = pending(conn)?;
    if !waiting.is_empty() {
        *calls += 1;
        let companies = tokio::time::timeout_at(deadline, Companies::download(client)).await.map_err(|_| late())??;
        for p in &waiting {
            tokio::time::sleep(CALL_GAP).await;
            if tokio::time::Instant::now() >= deadline {
                break;
            }
            *calls += 1;
            match tokio::time::timeout_at(deadline, fetch_report(client, p)).await {
                Ok(Ok(report)) => {
                    store_report(conn, &p.doc_id, &report, &companies, chrono::Local::now().naive_local())?;
                    done.read += 1;
                }
                Ok(Err(e)) if is_unreachable(&e) => {
                    tracing::warn!("Officials' trades: the ethics office cannot be reached, the rest waits: {e:#}");
                    break;
                }
                Ok(Err(e)) => {
                    tracing::warn!("Officials' trades: report {} not read: {e:#}", p.doc_id);
                    note_failure(conn, &p.doc_id)?;
                }
                // Out of time: a report that is slow every time must not hold
                // up the ones behind it.
                Err(_) => {
                    note_failure(conn, &p.doc_id)?;
                    break;
                }
            }
        }
    }
    done.waiting = conn.query_row("SELECT COUNT(*) FROM official_filings WHERE status = 'pending'", [], |r| r.get::<_, i64>(0))? as usize;
    if done.new + done.read > 0 {
        tracing::info!("Officials' trades: {} new report(s), {} read, {} waiting", done.new, done.read, done.waiting);
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::report::{Amount, Side, Trade};
    use super::*;
    use serde_json::json;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, STAMP).unwrap()
    }

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(include_str!("../../../../migrations/051_official_trades.sql")).unwrap();
        c
    }

    const ID: &str = "20A6220DE9740AF085258EB400334364";

    fn link(file: &str) -> String {
        format!("<a href='https://extapps2.oge.gov/201/Presiden.nsf/PAS+Index/{ID}/$FILE/{file}'>278 Transaction</a>")
    }

    fn row(kind: &str, title: &str, level: &str) -> Value {
        json!({"type": kind, "name": "Trump, Donald J", "agency": "n/a", "title": title, "level": level, "docDate": "2026-11-19T04:30:23", "amended": ""})
    }

    fn filing(url: &str, posted: &str) -> Filing {
        Filing { doc_id: ID.into(), person: "Trump, Donald J".into(), title: "President".into(), agency: None, posted: d(posted), url: url.into() }
    }

    #[test]
    fn the_list_keeps_published_reports_of_top_officials() {
        let pdf = link("Donald-J-Trump-11.01.2026-278T%20optimized%20version.pdf");
        let body = json!({"data": [
            row(&pdf, "President", "n/a"),
            row(&pdf, "Secretary", "Level I"),
            row(&pdf, "Deputy Secretary", "Level II"),
            row(&pdf, "Assistant to the President", "n/a"),
            row(&pdf, "Assistant Secretary", "Level IV"),
            row("278 Transaction (<a href='https://extapps2.oge.gov/201/Presiden.nsf/201%20Request?OpenForm&Filer=Turner'>Request this Document</a>)", "Secretary", "Level I"),
            row(&pdf.replace("278 Transaction", "Annual (2026)"), "President", "n/a"),
            row(&pdf.replace("extapps2.oge.gov", "example.com"), "President", "n/a"),
            {"type": 5}
        ]});
        let got = parse_list(&body).unwrap();
        assert_eq!(got.iter().map(|f| f.title.as_str()).collect::<Vec<_>>(), ["President", "Secretary", "Deputy Secretary"]);
        assert_eq!((got[0].doc_id.as_str(), got[0].posted, &got[0].agency), (ID, d("2026-11-19"), &None));
        assert!(got[0].url.ends_with("/$FILE/Donald-J-Trump-11.01.2026-278T%20optimized%20version.pdf"));
        assert!(parse_list(&json!({"error": "down"})).is_err());
    }

    #[test]
    fn a_report_is_listed_once_and_read_again_when_its_file_changes() {
        let c = conn();
        let now = at("2026-11-20T08:00:00");
        assert_eq!(store_list(&c, &[filing("a", "2026-11-19"), filing("a", "2026-11-19")], now).unwrap(), 1);
        store_report(&c, ID, &Report { trades: vec![trade("Apple Inc. (AAPL)")], ..Report::default() }, &companies::sample(), now).unwrap();
        assert!(pending(&c).unwrap().is_empty());
        assert_eq!(store_list(&c, &[filing("a", "2026-11-19")], now).unwrap(), 0);
        assert!(pending(&c).unwrap().is_empty());
        assert_eq!(store_list(&c, &[filing("a-AMENDED", "2026-11-20")], now).unwrap(), 1);
        assert_eq!(pending(&c).unwrap().len(), 1);
        let left: i64 = c.query_row("SELECT COUNT(*) FROM official_trades", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 0, "the replaced file's trades are gone");
    }

    fn trade(description: &str) -> Trade {
        Trade { description: description.into(), side: Side::Sell, date: None, amount: Amount { low: 1_001, high: Some(15_000) } }
    }

    #[test]
    fn a_report_is_stored_with_what_is_known() {
        let c = conn();
        let now = at("2026-11-20T08:00:00");
        store_list(&c, &[filing("a", "2026-11-19")], now).unwrap();
        let report = Report { scanned: true, unread: 2, trades: vec![trade("ABBOTT LABS INC COM"), trade("MCOONALOS CORP")] };
        store_report(&c, ID, &report, &companies::sample(), now).unwrap();
        let state: (String, bool, i64) = c.query_row("SELECT status, scanned, lines_unread FROM official_filings", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
        assert_eq!(state, ("partial".into(), true, 2));
        let tickers: Vec<Option<String>> = c.prepare("SELECT ticker FROM official_trades ORDER BY line").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        assert_eq!(tickers, [Some("ABT".into()), None]);
    }

    #[test]
    fn old_reports_stay_out_and_a_failing_one_is_given_up() {
        let c = conn();
        let now = at("2026-11-20T08:00:00");
        assert_eq!(store_list(&c, &[filing("a", "2026-01-16")], now).unwrap(), 0);
        store_list(&c, &[filing("a", "2026-11-19")], now).unwrap();
        for _ in 0..MAX_ATTEMPTS {
            assert_eq!(pending(&c).unwrap().len(), 1);
            note_failure(&c, ID).unwrap();
        }
        assert!(pending(&c).unwrap().is_empty());
        let status: String = c.query_row("SELECT status FROM official_filings", [], |r| r.get(0)).unwrap();
        assert_eq!(status, "unreadable");
    }

    #[test]
    fn the_list_is_asked_every_few_hours() {
        let c = conn();
        assert!(!fresh(&c, at("2026-11-20T08:00:00")));
        store_list(&c, &[], at("2026-11-20T08:00:00")).unwrap();
        assert!(fresh(&c, at("2026-11-20T13:59:00")));
        assert!(!fresh(&c, at("2026-11-20T14:00:00")));
        assert!(!fresh(&c, at("2026-11-20T07:00:00")), "a stamp from the future");
    }

    #[tokio::test]
    async fn a_site_that_is_down_is_not_the_reports_fault() {
        // A port that was free a moment ago: nobody answers.
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let p = Pending { doc_id: ID.into(), url: format!("http://127.0.0.1:{port}/a.pdf"), posted: d("2026-11-19") };
        let e = fetch_report(&reqwest::Client::new(), &p).await.unwrap_err();
        assert!(is_unreachable(&e), "{e:#}");
        assert!(!is_unreachable(&anyhow::anyhow!("the PDF reader gave up on this file")));
    }

    #[test]
    fn the_switch() {
        assert!(switched_off(Some("off")) && switched_off(Some("0")));
        assert!(!switched_off(None) && !switched_off(Some("on")));
    }
}
