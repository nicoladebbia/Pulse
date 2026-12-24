//! Stock trades reported by members of the US House (the STOCK Act's Periodic
//! Transaction Reports), from the Clerk's public site.
//!
//! The Clerk publishes one XML list of filings per year and each report as a PDF.
//! Reports filed online have text; the few filed on paper are scans, which are
//! marked unreadable and not opened again. The Senate's site turns programs away,
//! so senators are not covered.
//!
//! A report can cover the member's own account, a spouse's or a child's, and is
//! due within 45 days of the trade. By law (5 U.S.C. 13107) these reports may not
//! be used for commercial purposes other than news for the general public.
//!
//! The trades go to their own tables (`house_filings`, `house_trades`), never to
//! `stories`: the trading signals are computed from those.

use chrono::{Datelike, NaiveDate};
use lopdf::{Dictionary, Document, Encoding, Object, content::Content};
use quick_xml::Reader;
use quick_xml::events::Event;
use regex::Regex;
use rusqlite::{Connection, params};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

const BASE: &str = "https://disclosures-clerk.house.gov/public_disc";
/// Reports opened in one run, newest first. A quarter has about 130, so an empty
/// database catches up in two runs.
const MAX_PER_RUN: usize = 80;
/// Reports downloaded at the same time.
const PARALLEL: usize = 4;
/// The largest report seen is under 1 MB.
const MAX_PDF: usize = 15 * 1024 * 1024;
const MAX_UNPACKED: usize = 30 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct Filing {
    pub doc_id: String,
    pub member: String,
    pub district: String,
    pub filed: NaiveDate,
    pub url: String,
}

/// What the member says a reported row is (its "Filing Status").
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mark {
    New,
    /// Replaces a trade in an earlier report.
    Amended,
    /// Takes back a trade in an earlier report.
    Deleted,
}

impl Mark {
    /// As stored in `house_trades.mark`. A row read before marks were kept has none,
    /// and a taken-back trade the side 'D'.
    pub fn stored(mark: Option<&str>, side: &str) -> Self {
        match mark {
            Some("A") => Self::Amended,
            Some("D") => Self::Deleted,
            None if side == "D" => Self::Deleted,
            _ => Self::New,
        }
    }

    fn letter(self) -> &'static str {
        match self {
            Self::New => "N",
            Self::Amended => "A",
            Self::Deleted => "D",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Trade {
    pub ticker: String,
    pub side: char,
    pub mark: Mark,
    pub traded: NaiveDate,
    pub amount_low: f64,
    pub amount_high: Option<f64>,
}

/// The trade reports (`FilingType` P) in the Clerk's list of one year.
pub fn parse_index(xml: &str, year: i32) -> anyhow::Result<Vec<Filing>> {
    let mut reader = Reader::from_str(xml);
    let mut out = Vec::new();
    let mut fields: HashMap<String, String> = HashMap::new();
    let mut tag = String::new();
    loop {
        match reader.read_event()? {
            Event::Start(e) => {
                tag = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if tag == "Member" {
                    fields.clear();
                }
            }
            Event::Text(t) => {
                fields.entry(tag.clone()).or_default().push_str(t.unescape()?.trim());
            }
            Event::End(e) => {
                tag.clear();
                if e.name().as_ref() == b"Member" {
                    out.extend(filing(&fields, year));
                }
            }
            Event::Eof => return Ok(out),
            _ => {}
        }
    }
}

fn filing(fields: &HashMap<String, String>, year: i32) -> Option<Filing> {
    let get = |k: &str| fields.get(k).map(|s| s.trim()).unwrap_or_default();
    let doc_id = get("DocID");
    // The number becomes part of an address.
    if get("FilingType") != "P" || doc_id.is_empty() || !doc_id.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let member: Vec<&str> = [get("First"), get("Last"), get("Suffix")].into_iter().filter(|p| !p.is_empty()).collect();
    Some(Filing {
        doc_id: doc_id.to_string(),
        member: member.join(" "),
        district: get("StateDst").to_string(),
        filed: us_date(get("FilingDate"))?,
        url: format!("{BASE}/ptr-pdfs/{year}/{doc_id}.pdf"),
    })
}

fn us_date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s, "%m/%d/%Y").ok()
}

/// All text of a PDF in drawing order. The Clerk's reports draw most pages inside
/// a form object, which `Document::extract_text` skips without saying so.
pub fn pdf_text(bytes: &[u8]) -> anyhow::Result<String> {
    let doc = Document::load_mem(bytes)?;
    let mut out = String::new();
    for page in doc.get_pages().into_values() {
        let content = doc.get_page_content_with_limit(page, MAX_UNPACKED)?;
        let (own, inherited) = doc.get_page_resources(page)?;
        let mut resources: Vec<&Dictionary> = own.into_iter().collect();
        resources.extend(inherited.into_iter().filter_map(|id| doc.get_dictionary(id).ok()));
        draw(&doc, &content, &resources, 0, &mut out)?;
    }
    Ok(out)
}

/// `name` in the `kind` part ("Font", "XObject") of the first resources that have it.
fn resource<'a>(doc: &'a Document, resources: &[&'a Dictionary], kind: &[u8], name: &[u8]) -> Option<&'a Object> {
    resources.iter().find_map(|r| {
        let part = r.get_deref(kind, doc).ok()?.as_dict().ok()?;
        part.get_deref(name, doc).ok()
    })
}

fn draw(doc: &Document, content: &[u8], resources: &[&Dictionary], depth: usize, out: &mut String) -> anyhow::Result<()> {
    if depth > 4 {
        return Ok(());
    }
    let mut fonts: HashMap<Vec<u8>, Option<Encoding>> = HashMap::new();
    let mut font: Vec<u8> = Vec::new();
    for op in &Content::decode(content)?.operations {
        match op.operator.as_str() {
            "Tf" => {
                if let Some(Ok(name)) = op.operands.first().map(Object::as_name) {
                    font = name.to_vec();
                    fonts.entry(font.clone()).or_insert_with(|| {
                        let dict = resource(doc, resources, b"Font", name)?.as_dict().ok()?;
                        dict.get_font_encoding_with_limit(doc, MAX_UNPACKED).ok()
                    });
                }
            }
            "Tj" | "TJ" | "'" | "\"" => {
                if let Some(Some(encoding)) = fonts.get(&font) {
                    op.operands.iter().for_each(|o| show(o, encoding, out));
                }
            }
            "ET" | "T*" => out.push('\n'),
            "Do" => {
                let form = op
                    .operands
                    .first()
                    .and_then(|o| o.as_name().ok())
                    .and_then(|name| resource(doc, resources, b"XObject", name))
                    .and_then(|o| o.as_stream().ok())
                    .filter(|s| s.dict.get(b"Subtype").and_then(Object::as_name).is_ok_and(|n| n == b"Form"));
                if let Some(form) = form {
                    let own = form.dict.get_deref(b"Resources", doc).and_then(Object::as_dict).ok();
                    let inner: Vec<&Dictionary> = own.into_iter().chain(resources.iter().copied()).collect();
                    // A form without a filter is stored as it is.
                    let content = match form.dict.has(b"Filter") {
                        true => form.decompressed_content_with_limit(MAX_UNPACKED)?,
                        false => form.content.clone(),
                    };
                    draw(doc, &content, &inner, depth + 1, out)?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn show(o: &Object, encoding: &Encoding, out: &mut String) {
    match o {
        Object::String(bytes, _) => {
            if let Ok(text) = Document::decode_text(encoding, bytes) {
                // The small capitals of the labels have no letters behind them.
                out.extend(text.chars().filter(|c| *c != '\0'));
            }
        }
        Object::Array(parts) => parts.iter().for_each(|p| show(p, encoding, out)),
        _ => {}
    }
}

/// "Akamai Technologies, Inc. - Common Stock (AKAM) [ST] P 11/25/2026 12/02/2026
/// $1,001 - $15,000": ticker, side, day of the trade and the range. [ST] is stock.
/// A few reports give the exact amount, with cents, and a range cut off is not one.
/// Options, bonds and funds have other codes and are left out. A trade cut in two by
/// the end of a page (about 1 in 150) does not match and is missed, never misread.
static ROW: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\(([A-Z][A-Z0-9./-]{0,7})\)\s*\[ST\]\s*([PSE])(?:\s*\(partial\))?\s*(\d{2}/\d{2}/\d{4})\s*\d{2}/\d{2}/\d{4}\s*(?:Over\s*\$([\d,]+)|\$([\d,]+)\s*-\s*\$([\d,]+)|\$([\d,]+\.\d{2}))",
    )
    .expect("valid pattern")
});
/// The report's own note under a trade ("Filing Status: Amended"). After the end of a
/// page the heading of the next one (about 100 characters) comes in between. The first
/// note is the trade's own, and no '[' keeps it from being the next trade's.
static STATUS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[^\[]{0,200}?F\s*S\s*:\s*(\w+)").expect("valid pattern"));

/// `after` is the text behind a trade's amount.
fn mark(after: &str) -> Mark {
    match STATUS.captures(after) {
        Some(c) if c[1].starts_with("Amend") => Mark::Amended,
        Some(c) if c[1].starts_with("Delet") => Mark::Deleted,
        _ => Mark::New,
    }
}

pub fn parse_trades(text: &str) -> Vec<Trade> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let dollars = |m: regex::Match| m.as_str().replace(',', "").parse::<f64>().ok();
    ROW.captures_iter(&text)
        .filter_map(|c| {
            Some(Trade {
                ticker: c[1].replace(['.', '/'], "-"),
                side: c[2].chars().next()?,
                mark: mark(&text[c.get(0)?.end()..]),
                traded: us_date(&c[3])?,
                amount_low: c.get(4).or(c.get(5)).or(c.get(7)).and_then(dollars)?,
                amount_high: c.get(6).or(c.get(7)).and_then(dollars),
            })
        })
        .collect()
}

/// Keep a report and its trades; `None` marks one that cannot be read.
fn store(conn: &Connection, f: &Filing, trades: Option<&[Trade]>) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    let status = if trades.is_some() { "read" } else { "unreadable" };
    tx.execute("DELETE FROM house_trades WHERE doc_id = ?1", [&f.doc_id])?;
    tx.execute(
        "INSERT OR REPLACE INTO house_filings (doc_id, member, district, filed, url, status) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![f.doc_id, f.member, f.district, f.filed.to_string(), f.url, status],
    )?;
    for (i, t) in trades.unwrap_or_default().iter().enumerate() {
        tx.execute(
            "INSERT INTO house_trades (doc_id, seq, ticker, side, traded, amount_low, amount_high, mark) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![f.doc_id, i as i64, t.ticker, t.side.to_string(), t.traded.to_string(), t.amount_low, t.amount_high, t.mark.letter()],
        )?;
    }
    tx.commit()
}

async fn fetch_index(client: &reqwest::Client, year: i32) -> anyhow::Result<Option<Vec<Filing>>> {
    let resp = client.get(format!("{BASE}/financial-pdfs/{year}FD.xml")).send().await?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !resp.status().is_success() {
        anyhow::bail!("the House's list of filings for {year} answered {}", resp.status());
    }
    parse_index(resp.text().await?.trim_start_matches('\u{feff}'), year).map(Some)
}

/// `Ok(None)`: a report without text, a scan.
async fn fetch_trades(client: &reqwest::Client, url: &str) -> anyhow::Result<Option<Vec<Trade>>> {
    let resp = client.get(url).send().await?;
    if !resp.status().is_success() {
        anyhow::bail!("answered {}", resp.status());
    }
    if resp.content_length().is_some_and(|n| n > MAX_PDF as u64) {
        anyhow::bail!("larger than {MAX_PDF} bytes");
    }
    let bytes = resp.bytes().await?;
    if !bytes.starts_with(b"%PDF") {
        anyhow::bail!("not a PDF");
    }
    // Off the main task: a PDF the reader chokes on is then an error, not a crash.
    let read = tokio::task::spawn_blocking(move || pdf_text(&bytes)).await;
    Ok(match read {
        Ok(Ok(text)) if !text.trim().is_empty() => Some(parse_trades(&text)),
        _ => None,
    })
}

#[derive(Debug, Default, PartialEq)]
pub struct Update {
    pub read: usize,
    pub unreadable: usize,
    /// Reports that did not download, or were left for the next run.
    pub left: usize,
}

/// The reports that need no opening: all in the database except those read before
/// each trade's mark was kept.
fn known(conn: &Connection) -> rusqlite::Result<HashSet<String>> {
    conn.prepare("SELECT doc_id FROM house_filings WHERE doc_id NOT IN (SELECT doc_id FROM house_trades WHERE mark IS NULL)")?
        .query_map([], |r| r.get(0))?
        .collect()
}

/// Read the reports filed since `since` that are not in the database yet, until
/// `deadline`. Returns what was done; `calls` counts the requests.
pub async fn update(
    conn: &Connection,
    client: &reqwest::Client,
    since: NaiveDate,
    today: NaiveDate,
    deadline: tokio::time::Instant,
    calls: &mut u32,
) -> anyhow::Result<Update> {
    let mut filings = Vec::new();
    for year in since.year()..=today.year() {
        *calls += 1;
        match tokio::time::timeout_at(deadline, fetch_index(client, year)).await?? {
            Some(list) => filings.extend(list),
            // In the first days of January the new year has no list yet.
            None if year == today.year() && today.month() == 1 => {}
            None => anyhow::bail!("the House has no list of filings for {year}"),
        }
    }
    let known = known(conn)?;
    filings.retain(|f| f.filed >= since && f.filed <= today && !known.contains(&f.doc_id));
    filings.sort_by(|a, b| (b.filed, &b.doc_id).cmp(&(a.filed, &a.doc_id)));
    filings.dedup_by(|a, b| a.doc_id == b.doc_id);

    let mut done = Update { left: filings.len(), ..Default::default() };
    filings.truncate(MAX_PER_RUN);
    for batch in filings.chunks(PARALLEL) {
        *calls += batch.len() as u32;
        let answers = futures::future::join_all(batch.iter().map(|f| fetch_trades(client, &f.url)));
        let Ok(answers) = tokio::time::timeout_at(deadline, answers).await else { break };
        for (f, answer) in batch.iter().zip(answers) {
            match answer {
                Ok(trades) => {
                    store(conn, f, trades.as_deref())?;
                    done.left -= 1;
                    if trades.is_some() { done.read += 1 } else { done.unreadable += 1 }
                }
                Err(e) => tracing::warn!("House trade report {} not read, it is tried again next time: {e:#}", f.doc_id),
            }
        }
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::content::Operation;
    use lopdf::{Stream, dictionary};

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    const INDEX: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<FinancialDisclosure>
  <Member><Prefix /><Last>Aaron</Last><First>Richard</First><Suffix /><FilingType>W</FilingType><StateDst>MI04</StateDst><Year>2026</Year><FilingDate>4/15/2026</FilingDate><DocID>8068</DocID></Member>
  <Member><Prefix>Hon.</Prefix><Last>O&apos;Kean</Last><First>Thomas H.</First><Suffix>Jr</Suffix><FilingType>P</FilingType><StateDst>NJ07</StateDst><Year>2026</Year><FilingDate>12/17/2026</FilingDate><DocID>20038047</DocID></Member>
  <Member><Prefix>Hon.</Prefix><Last>Odd</Last><First>Al</First><Suffix /><FilingType>P</FilingType><StateDst>NJ08</StateDst><Year>2026</Year><FilingDate>12/17/2026</FilingDate><DocID>../x</DocID></Member>
</FinancialDisclosure>"#;

    #[test]
    fn only_trade_reports_with_a_plain_number_are_listed() {
        let got = parse_index(INDEX, 2026).unwrap();
        assert_eq!(
            got,
            vec![Filing {
                doc_id: "20038047".into(),
                member: "Thomas H. O'Kean Jr".into(),
                district: "NJ07".into(),
                filed: d("2026-12-17"),
                url: "https://disclosures-clerk.house.gov/public_disc/ptr-pdfs/2026/20038047.pdf".into(),
            }]
        );
        assert!(parse_index("<html><body>Down for maintenance", 2026).unwrap_or_default().is_empty());
    }

    #[test]
    fn stock_trades_are_read_and_the_rest_is_left_out() {
        let text = "ID Owner Asset\nAkamai Technologies, Inc. - Common\nStock (AKAM) [ST]\nP 11/25/2026 12/02/2026 $1,001 - $15,000\nF S : New\nS O : Family Partnership
            SP Berkshire Hathaway (BRK.B)\n[ST] S (partial) 11/12/2026 12/02/2026 $50,001 -\n$100,000\nF S: New
            Apple Inc. (AAPL) [OP] P 11/12/2026 12/02/2026 $1,001 - $15,000 F S : New
            US Treasury Note [GS] P 11/12/2026 12/02/2026 $1,001 - $15,000 F S : New
            Big One (BIG) [ST] P 11/13/2026 12/02/2026 Over $50,000,000 F S : New
            Mistake Co (OOPS) [ST] P 11/13/2026 12/02/2026 $1,001 - $15,000 F S : Deleted
            Small Co (TINY) [ST] S 10/21/2026 10/21/2026 $344.99 F S : New
            Fixed Co (FIXD) [ST] S 10/21/2026 10/21/2026 $1,001 - $15,000 ID Owner Asset Transaction Type Date Notification Date Amount Cap. Gains > $200? F S: Amended
            Plain Co (PLN) [ST] S 10/21/2026 10/21/2026 $1,001 - $15,000 F S: New 2000154444 Next Co (NEXT) [ST] P 10/21/2026 10/21/2026 $1,001 - $15,000 F S: Amended
            No Note (NONE) [ST] S 10/21/2026 10/21/2026 $1,001 - $15,000 Last Co (LAST) [ST] S 10/21/2026 10/21/2026 $1,001 - $15,000 F S: Deleted
            Cut Range (CUT) [ST] P 11/13/2026 12/02/2026 $1,001 - ID Owner Asset";
        let t = |ticker: &str, side, day, low, high| Trade { ticker: ticker.into(), side, mark: Mark::New, traded: d(day), amount_low: low, amount_high: high };
        assert_eq!(
            parse_trades(text),
            vec![
                t("AKAM", 'P', "2026-11-25", 1001.0, Some(15000.0)),
                t("BRK-B", 'S', "2026-11-12", 50001.0, Some(100000.0)),
                t("BIG", 'P', "2026-11-13", 50000000.0, None),
                Trade { mark: Mark::Deleted, ..t("OOPS", 'P', "2026-11-13", 1001.0, Some(15000.0)) },
                t("TINY", 'S', "2026-10-21", 344.99, Some(344.99)),
                Trade { mark: Mark::Amended, ..t("FIXD", 'S', "2026-10-21", 1001.0, Some(15000.0)) },
                t("PLN", 'S', "2026-10-21", 1001.0, Some(15000.0)),
                Trade { mark: Mark::Amended, ..t("NEXT", 'P', "2026-10-21", 1001.0, Some(15000.0)) },
                t("NONE", 'S', "2026-10-21", 1001.0, Some(15000.0)),
                Trade { mark: Mark::Deleted, ..t("LAST", 'S', "2026-10-21", 1001.0, Some(15000.0)) },
            ]
        );
    }

    /// A page that draws one line itself and the rest through a form object, as the Clerk's do.
    fn pdf() -> Vec<u8> {
        let line = |s: &str| {
            Content {
                operations: vec![
                    Operation::new("BT", vec![]),
                    Operation::new("Tf", vec!["F1".into(), 12.into()]),
                    Operation::new("Tj", vec![Object::string_literal(s)]),
                    Operation::new("ET", vec![]),
                ],
            }
            .encode()
            .unwrap()
        };
        let mut doc = Document::with_version("1.4");
        let pages = doc.new_object_id();
        let font = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Courier", "Encoding" => "WinAnsiEncoding" });
        let form = doc.add_object(Stream::new(
            dictionary! { "Type" => "XObject", "Subtype" => "Form", "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } } },
            line("Inside (IN) [ST]"),
        ));
        let mut content = line("Outside");
        content.extend(b"\n/X1 Do");
        let content = doc.add_object(Stream::new(dictionary! {}, content));
        let page = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages, "Contents" => content,
            "Resources" => dictionary! { "Font" => dictionary! { "F1" => font }, "XObject" => dictionary! { "X1" => form } },
        });
        doc.objects.insert(pages, dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 }.into());
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
        doc.trailer.set("Root", catalog);
        let mut out = Vec::new();
        doc.save_to(&mut out).unwrap();
        out
    }

    #[test]
    fn text_inside_a_form_object_is_read_too() {
        assert_eq!(pdf_text(&pdf()).unwrap(), "Outside\nInside (IN) [ST]\n");
        assert!(pdf_text(b"%PDF-1.4 cut off").is_err());
    }

    #[test]
    fn a_report_is_kept_once_with_its_trades() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(include_str!("../../../migrations/051_line_ups.sql")).unwrap();
        conn.execute_batch(include_str!("../../../migrations/052_house_corrections.sql")).unwrap();
        let f = &parse_index(INDEX, 2026).unwrap()[0];
        let trades = parse_trades("(AKAM) [ST] P 11/25/2026 12/02/2026 $1,001 - $15,000");
        store(&conn, f, Some(&trades)).unwrap();
        store(&conn, f, Some(&trades)).unwrap();
        let count = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(count("SELECT COUNT(*) FROM house_trades WHERE mark = 'N'"), 1);
        assert!(known(&conn).unwrap().contains(&f.doc_id));
        conn.execute("UPDATE house_trades SET mark = NULL", []).unwrap();
        assert!(known(&conn).unwrap().is_empty(), "read before marks were kept: opened once more");
        store(&conn, f, Some(&trades)).unwrap();
        store(&conn, f, None).unwrap();
        assert!(known(&conn).unwrap().contains(&f.doc_id), "a scan is not opened again");
        assert_eq!(count("SELECT COUNT(*) FROM house_trades"), 0);
        assert_eq!(count("SELECT COUNT(*) FROM house_filings WHERE status = 'unreadable'"), 1);
    }

    /// Reads real reports: `HOUSE_PDFS=<folder> cargo test -p pulse-fetcher -- --ignored house_folder --nocapture`.
    #[test]
    #[ignore = "needs a folder of downloaded reports"]
    fn house_folder() {
        for entry in std::fs::read_dir(std::env::var("HOUSE_PDFS").unwrap()).unwrap() {
            let path = entry.unwrap().path();
            let text = pdf_text(&std::fs::read(&path).unwrap()).unwrap_or_default();
            let doc = path.file_stem().unwrap().to_string_lossy().into_owned();
            println!("DOC {doc} {} {}", text.matches("[ST]").count(), text.trim().len());
            for t in parse_trades(&text) {
                println!("ROW {doc} {} {} {:?} {} {} {}", t.ticker, t.side, t.mark, t.traded, t.amount_low, t.amount_high.unwrap_or(0.0));
            }
        }
    }
}
