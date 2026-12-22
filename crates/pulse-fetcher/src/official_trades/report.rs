//! OGE Form 278-T ("Periodic Transaction Report") to trades.
//!
//! Every value but the description comes from a closed set (a side, a dollar
//! range the form prints) or is checked as a day, so a line is taken only when
//! it can be read one way. A line that cannot is counted, never guessed.

use super::layout::Line;
use chrono::NaiveDate;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    Buy,
    Sell,
    Exchange,
}

impl Side {
    pub fn as_str(self) -> &'static str {
        match self {
            Side::Buy => "buy",
            Side::Sell => "sell",
            Side::Exchange => "exchange",
        }
    }
}

/// Dollars, as a range. No upper end for "Over $50,000,000".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Amount {
    pub low: i64,
    pub high: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trade {
    pub description: String,
    pub side: Side,
    /// None only for a scan whose day has more than one reading.
    pub date: Option<NaiveDate>,
    pub amount: Amount,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Report {
    pub scanned: bool,
    pub trades: Vec<Trade>,
    /// Lines of the table that were seen but not understood.
    pub unread: usize,
}

/// The ranges printed on the form.
const BANDS: [(i64, i64); 9] = [
    (1_001, 15_000),
    (15_001, 50_000),
    (50_001, 100_000),
    (100_001, 250_000),
    (250_001, 500_000),
    (500_001, 1_000_000),
    (1_000_001, 5_000_000),
    (5_000_001, 25_000_000),
    (25_000_001, 50_000_000),
];
/// "Over …" exists for these two: the top range, and a spouse's own holding.
const OVER: [i64; 2] = [1_000_000, 50_000_000];
const DESCRIPTION_MAX_CHARS: usize = 200;
/// A scanned report covers the months before it was posted; a day further back
/// is a misread one.
const SCAN_MAX_AGE_DAYS: i64 = 400;

/// The digits, with the letters a scanner writes for them: "$2S0 ODO" is
/// 250 000 and "SS0,000" is $50,000 (an S at the start of a number is the
/// dollar sign). What comes out still has to be one of the form's ranges.
fn digits(text: &str) -> String {
    let mut out = String::new();
    let mut before = ' ';
    for c in text.chars() {
        match c.to_ascii_lowercase() {
            d if d.is_ascii_digit() => out.push(d),
            'o' | 'd' if !out.is_empty() => out.push('0'),
            's' if before.is_ascii_digit() || matches!(before, '$' | 's' | 'S') => out.push('5'),
            _ => {}
        }
        before = c;
    }
    out
}

/// "$1 000 001 - $5 000 000" (a scan loses its commas) to the form's range.
fn amount(text: &str) -> Option<Amount> {
    let digits = digits(text);
    if text.trim_start().to_lowercase().starts_with("over") {
        let digits: String = text.chars().filter(char::is_ascii_digit).collect();
        let low = OVER.into_iter().find(|v| v.to_string() == digits)?;
        return Some(Amount { low, high: None });
    }
    BANDS.into_iter().find(|(low, high)| format!("{low}{high}") == digits).map(|(low, high)| Amount { low, high: Some(high) })
}

fn squeeze(text: &str) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    one_line.chars().take(DESCRIPTION_MAX_CHARS).collect()
}

/// Trades of a report posted on `posted`.
pub fn parse(lines: &[Line], posted: NaiveDate) -> Report {
    match printed(lines, posted) {
        Some(report) => report,
        None => scan(lines, posted),
    }
}

// --- Reports printed by the filing system ---

/// Where the columns of the printed table begin.
struct Columns {
    description: f64,
    kind: f64,
    date: f64,
    notified: f64,
    amount: f64,
}

impl Columns {
    fn of(line: &Line) -> Option<Self> {
        let at = |name: &str| line.cells.iter().find(|c| c.text.starts_with(name)).map(|c| c.x);
        Some(Columns {
            description: at("DESCRIPTION")?,
            kind: at("TYPE")?,
            date: at("DATE")?,
            notified: at("NOTIFICATION")?,
            amount: at("AMOUNT")?,
        })
    }
}

#[derive(Default)]
struct Row {
    number: usize,
    description: String,
    kind: String,
    date: String,
    amount: String,
}

impl Row {
    fn add(&mut self, line: &Line, columns: &Columns) {
        // A column's text begins at the column's edge, give or take a hair.
        let from = |edge: f64, x: f64| x >= edge - 2.0;
        for cell in &line.cells {
            let field = if from(columns.amount, cell.x) {
                &mut self.amount
            } else if from(columns.notified, cell.x) {
                continue;
            } else if from(columns.date, cell.x) {
                &mut self.date
            } else if from(columns.kind, cell.x) {
                &mut self.kind
            } else if from(columns.description, cell.x) && cell.text != "See Endnote" {
                &mut self.description
            } else {
                continue;
            };
            if !field.is_empty() {
                field.push(' ');
            }
            field.push_str(&cell.text);
        }
    }

    fn trade(&self, posted: NaiveDate) -> Option<Trade> {
        let kind = self.kind.to_lowercase();
        let side = match kind.split_whitespace().next()? {
            "purchase" => Side::Buy,
            "sale" => Side::Sell,
            "exchange" => Side::Exchange,
            _ => return None,
        };
        let date = NaiveDate::parse_from_str(self.date.trim(), "%m/%d/%Y").ok().filter(|d| *d <= posted)?;
        let description = squeeze(&self.description);
        (!description.is_empty()).then_some(Trade { description, side, date: Some(date), amount: amount(&self.amount)? })
    }
}

/// None when this is not a printed report.
fn printed(lines: &[Line], posted: NaiveDate) -> Option<Report> {
    static FOOTER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"- Page ?\d+$").unwrap());
    let mut columns: Option<Columns> = None;
    let mut rows: Vec<Row> = Vec::new();
    for line in lines {
        if let Some(c) = Columns::of(line) {
            columns = Some(c);
            continue;
        }
        let Some(cols) = &columns else { continue };
        let text = line.text();
        if text == "Endnotes" || text == "Summary of Contents" {
            break;
        }
        if FOOTER.is_match(&text) || text == "RECEIVED OVER" || text == "30 DAYS AGO" {
            continue;
        }
        let number = line.cells.first().filter(|c| c.x < cols.description - 2.0).and_then(|c| c.text.parse().ok());
        if let Some(number) = number {
            rows.push(Row { number, ..Row::default() });
        }
        if let Some(row) = rows.last_mut() {
            row.add(line, cols);
        }
    }
    columns?;
    let trades: Vec<Trade> = rows.iter().filter_map(|r| r.trade(posted)).collect();
    // The lines are numbered from 1, so the last number says how many there are.
    let listed = rows.iter().map(|r| r.number).max().unwrap_or(0).max(rows.len());
    Some(Report { scanned: false, unread: listed - trades.len(), trades })
}

// --- Paper scans ---

/// Single-letter changes that turn one word into the other.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let next = (diagonal + usize::from(ca != *cb)).min(row[j] + 1).min(row[j + 1] + 1);
            diagonal = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

/// "salo", "ourchaso" and "l DUrchase" are what the scanner makes of the two
/// words this column holds. They share so few letters that a word close to one
/// is far from the other. `slips` is how many letters of "purchase" may be off.
fn scanned_side(word: &str, slips: usize) -> Option<Side> {
    let letters: String = word.to_lowercase().chars().filter(|c| c.is_ascii_alphabetic()).collect();
    if letters.len() >= 6 && distance(&letters, "purchase") <= slips {
        Some(Side::Buy)
    } else if letters.starts_with("sa") && distance(&letters, "sale") <= 1 {
        Some(Side::Sell)
    } else if distance(&letters, "exchange") <= 2 {
        Some(Side::Exchange)
    } else {
        None
    }
}

/// The day behind a scanned "9/2312026": a slash is often read as a 1 or lost.
/// Every way to read it is tried, and it counts only when one day fits.
/// A slash read as another mark can leave a 1 behind it: "9,12/2026" stood for
/// 9/2 in the report posted 2026-11-19.
fn scanned_date(text: &str, posted: NaiveDate) -> Option<NaiveDate> {
    let damaged = text.contains([',', '|', 'l', 'L', '.']);
    let text: String = text
        .chars()
        .filter_map(|c| match c {
            '/' | ',' | '|' | 'l' | 'L' => Some('/'),
            c => c.is_ascii_digit().then_some(c),
        })
        .collect();
    let (rest, year) = text.split_at_checked(text.len().checked_sub(4)?)?;
    let year: i32 = year.parse().ok()?;
    let mut found: Option<NaiveDate> = None;
    // Slash as printed, read as 1, or lost, after the month and after the day.
    let ends = |s: &str| -> Vec<String> {
        let mut all = vec![s.to_string()];
        all.extend(s.strip_suffix(['/', '1']).map(String::from));
        if damaged {
            let without: Vec<String> = all.iter().filter_map(|s| s.strip_prefix('1')).filter(|s| !s.is_empty()).map(String::from).collect();
            all.extend(without);
        }
        all
    };
    for cut in 1..rest.len() {
        let (month, day) = rest.split_at(cut);
        for month in ends(month) {
            for day in ends(day) {
                let number = |s: &str| (s.len() <= 2).then(|| s.parse::<u32>().ok()).flatten();
                let (Some(m), Some(d)) = (number(&month), number(&day)) else { continue };
                let Some(date) = NaiveDate::from_ymd_opt(year, m, d) else { continue };
                if date > posted || (posted - date).num_days() > SCAN_MAX_AGE_DAYS {
                    continue;
                }
                if found.is_some_and(|f| f != date) {
                    return None;
                }
                found = Some(date);
            }
        }
    }
    found
}

fn scan(lines: &[Line], posted: NaiveDate) -> Report {
    /// The day, "was told late" (yes or no) and the amount.
    static TAIL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:^|\s)[^\w\s]*(\d[\d/,.|l ]{2,7}2\.?0\.?\d\.?\d)[^\w\s]*\s+(?:[yv]\w\w|no)\s+(\S.*)$").unwrap()
    });
    /// The number in front of the line, with the specks around it.
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\W*\d{1,4}\W*\s+").unwrap());
    let mut report = Report { scanned: true, ..Report::default() };
    for line in lines {
        let text = line.text();
        let read = TAIL.captures(&text).and_then(|c| {
            let head = text[..c.get(0)?.start()].trim();
            let (head, side) = side_cell(line, head).or_else(|| split_side(head))?;
            let description = squeeze(&NUMBER.replace(head, ""));
            let letters = description.chars().filter(|c| c.is_alphabetic()).count();
            Some(Trade {
                description: (letters >= 3).then_some(description)?,
                side,
                date: scanned_date(&c[1], posted),
                amount: amount(&c[2])?,
            })
        });
        match read {
            Some(trade) => report.trades.push(trade),
            None if text.contains('$') => report.unread += 1,
            None => {}
        }
    }
    report
}

/// The side when it stands in a cell of its own, as it does on a clean scan:
/// its place makes it safe to forgive more ("solo", "oun:haso").
fn side_cell<'a>(line: &Line, head: &'a str) -> Option<(&'a str, Side)> {
    let cell = line.cells.iter().rfind(|c| head.ends_with(&c.text))?;
    let before = head.strip_suffix(cell.text.as_str())?;
    let letters: String = cell.text.to_lowercase().chars().filter(|c| c.is_ascii_alphabetic()).collect();
    // Two wrong letters only when the first is right: "hase" is half a "Purchase".
    let sale = match distance(&letters, "sale") {
        0 | 1 => true,
        2 => letters.len() == 4 && letters.starts_with('s'),
        _ => false,
    };
    let side = if sale { Side::Sell } else { scanned_side(&cell.text, 4)? };
    Some((before.trim_end(), side))
}

/// "ACME CORP l ourchase" to the holding and the side, when they ran together.
/// The scanner may break the last word in two.
fn split_side(head: &str) -> Option<(&str, Side)> {
    let (before, last) = head.rsplit_once(char::is_whitespace)?;
    if let Some(side) = scanned_side(last, 3) {
        // A stray mark or letter in front of the word is the cell's border.
        let before = before.trim_end();
        let rest = before.rsplit_once(char::is_whitespace).filter(|(_, w)| matches!(*w, "l" | "I" | "|" | "i" | "1")).map_or(before, |(b, _)| b);
        return Some((rest.trim_end(), side));
    }
    let (before, first) = before.trim_end().rsplit_once(char::is_whitespace)?;
    scanned_side(&format!("{first}{last}"), 3).map(|side| (before.trim_end(), side))
}

#[cfg(test)]
mod tests {
    use super::super::layout::Cell;
    use super::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn line(cells: &[(f64, &str)]) -> Line {
        Line { cells: cells.iter().map(|(x, t)| Cell { x: *x, text: t.to_string() }).collect() }
    }

    fn header() -> Vec<Line> {
        vec![
            line(&[(36.0, "#"), (60.0, "DESCRIPTION"), (420.0, "TYPE"), (500.0, "DATE"), (580.0, "NOTIFICATION"), (680.0, "AMOUNT")]),
            line(&[(580.0, "RECEIVED OVER")]),
            line(&[(580.0, "30 DAYS AGO")]),
        ]
    }

    #[test]
    fn a_printed_table_is_read_across_wrapped_lines_and_pages() {
        let mut page = vec![line(&[(36.0, "Transactions")])];
        page.extend(header());
        page.push(line(&[(36.0, "1"), (60.0, "Apple, Inc. (AAPL)"), (420.0, "Sale"), (500.0, "10/07/2026"), (580.0, "No"), (680.0, "$15,001 - $50,000")]));
        page.push(line(&[(36.0, "2"), (60.0, "Enterprise Products Partners L.P. Common Stock"), (420.0, "Purchase"), (500.0, "09/28/2026"), (580.0, "Yes"), (680.0, "$100,001 -")]));
        page.push(line(&[(60.0, "(EPD)"), (680.0, "$250,000")]));
        page.push(line(&[(633.0, "Phelan, Christopher J - Page 2")]));
        page.extend(header());
        page.push(line(&[(36.0, "3"), (60.0, "CF Group Management, Inc."), (350.0, "See Endnote"), (420.0, "Sale"), (500.0, "10/06/2025"), (580.0, "No"), (680.0, "Over $50,000,000")]));
        page.push(line(&[(36.0, "Endnotes")]));
        page.push(line(&[(36.0, "Transactions"), (200.0, "1"), (300.0, "This transaction was entered into May 16, 2025")]));
        let got = parse(&page, d("2026-12-05"));
        assert_eq!((got.scanned, got.unread, got.trades.len()), (false, 0, 3));
        assert_eq!(got.trades[0], Trade { description: "Apple, Inc. (AAPL)".into(), side: Side::Sell, date: Some(d("2026-10-07")), amount: Amount { low: 15_001, high: Some(50_000) } });
        assert_eq!(got.trades[1].description, "Enterprise Products Partners L.P. Common Stock (EPD)");
        assert_eq!((got.trades[1].side, got.trades[1].amount), (Side::Buy, Amount { low: 100_001, high: Some(250_000) }));
        assert_eq!((got.trades[2].description.as_str(), got.trades[2].amount), ("CF Group Management, Inc.", Amount { low: 50_000_000, high: None }));
    }

    #[test]
    fn a_printed_line_that_is_missing_or_not_understood_is_counted() {
        let mut page = header();
        page.push(line(&[(36.0, "1"), (60.0, "Apple"), (420.0, "Gift"), (500.0, "10/07/2026"), (680.0, "$15,001 - $50,000")]));
        page.push(line(&[(36.0, "2"), (60.0, "Oracle"), (420.0, "Sale"), (500.0, "10/07/2026"), (680.0, "$15,001 - $90,000")]));
        page.push(line(&[(36.0, "4"), (60.0, "Nvidia"), (420.0, "Sale"), (500.0, "10/07/2026"), (680.0, "$15,001 - $50,000")]));
        let got = parse(&page, d("2026-12-05"));
        assert_eq!((got.trades.len(), got.unread), (1, 3));
    }

    /// Lines as the scanner left them in the President's reports.
    #[test]
    fn a_scanned_line_is_read_through_the_scanners_mistakes() {
        let lines: Vec<Line> = [
            "8 TJX COS INC ourchaso 9/1512026 No $250 001 - $500 000",
            "24 BUILDERS FIRSTSOURCE INC|IN •rchaSO|9/21/2026 No $50 001 - $100 000",
            "25 HERC HLDGS INC|l ourchuse|9/21/2026 No $15 001 - $50 000",
            "14 MOTOROLA SOLUTIONS INC salo ,9/1512026 Yos $1,000.001 - S5 000 000",
            "10 KENTUCKY ST PPTY 5.00 % Duo Nov 1 2026 IDUrchaso 813/2026 Yos $100 001-$250 000",
            "1156|XCEL ENERGY INC|solo|9l21/2026|Yoo $15,001 - SS0.000",
            "19|ACME CORP|N-|9/12/2026|Yes $15,001 - $50,000",
            "20|ORACLE CORP|sale|9/12/2026|No $15,001 - $90,000",
            "OGE Form 278-T (Updated February 2024)",
        ]
        .iter()
        .map(|t| line(&t.split('|').map(|c| (10.0, c)).collect::<Vec<_>>()))
        .collect();
        let got = parse(&lines, d("2026-11-19"));
        assert!(got.scanned);
        let seen: Vec<(&str, Side, Option<NaiveDate>, i64)> = got.trades.iter().map(|t| (t.description.as_str(), t.side, t.date, t.amount.low)).collect();
        assert_eq!(
            seen,
            [
                ("TJX COS INC", Side::Buy, Some(d("2026-09-15")), 250_001),
                ("BUILDERS FIRSTSOURCE INC", Side::Buy, Some(d("2026-09-21")), 50_001),
                ("HERC HLDGS INC", Side::Buy, Some(d("2026-09-21")), 15_001),
                ("MOTOROLA SOLUTIONS INC", Side::Sell, Some(d("2026-09-15")), 1_000_001),
                // 8/3 or 8/13: the day is left open, not chosen.
                ("KENTUCKY ST PPTY 5.00 % Duo Nov 1 2026", Side::Buy, None, 100_001),
                ("XCEL ENERGY INC", Side::Sell, Some(d("2026-09-21")), 15_001),
            ]
        );
        assert_eq!(got.unread, 2, "a side or an amount that cannot be told is not guessed");
    }

    #[test]
    fn a_scanned_day_counts_only_when_one_day_fits() {
        let posted = d("2026-11-19");
        assert_eq!(scanned_date("9/10/2026", posted), Some(d("2026-09-10")));
        assert_eq!(scanned_date("9/2312026", posted), Some(d("2026-09-23")));
        assert_eq!(scanned_date("9l21/2026", posted), Some(d("2026-09-21")));
        assert_eq!(scanned_date("9,12/2026", posted), None, "9/2 or 9/12");
        assert_eq!(scanned_date("911/2026", posted), None, "9/1 or 9/11");
        assert_eq!(scanned_date("912312026", posted), Some(d("2026-09-23")));
        assert_eq!(scanned_date("8/312026", posted), None, "8/3 or 8/31");
        assert_eq!(scanned_date("12/3/2026", posted), None, "after the report");
        assert_eq!(scanned_date("9/45/2026", posted), None);
        assert_eq!(scanned_date("2026", posted), None);
    }

    #[test]
    fn the_side_is_never_a_default() {
        assert_eq!(scanned_side("salo", 3), Some(Side::Sell));
        assert_eq!(scanned_side("DUrcl\\aSD", 3), Some(Side::Buy));
        assert_eq!(scanned_side("exchange", 3), Some(Side::Exchange));
        for noise in ["", "\"\"\"", "INC", "3112", "COM", "SAN", "scale"] {
            assert_eq!(scanned_side(noise, 4), None, "{noise}");
        }
    }

    #[test]
    fn a_piece_of_a_word_is_not_a_sale() {
        let side = |word: &str| side_cell(&line(&[(10.0, "ACME CORP"), (200.0, word)]), &format!("ACME CORP {word}")).map(|(_, s)| s);
        for word in ["sale", "solo", "sate", "Sa1e"] {
            assert_eq!(side(word), Some(Side::Sell), "{word}");
        }
        for word in ["hase", "SAN", "ALL"] {
            assert_eq!(side(word), None, "{word}");
        }
    }

    #[test]
    fn amounts_are_the_forms_own_ranges() {
        assert_eq!(amount("$1 001 -$1 5,000"), Some(Amount { low: 1_001, high: Some(15_000) }));
        assert_eq!(amount("$100 001 - $2S0 ODO"), Some(Amount { low: 100_001, high: Some(250_000) }));
        assert_eq!(amount("Over $1,000,000"), Some(Amount { low: 1_000_000, high: None }));
        assert_eq!(amount("$1,001 - $50,000"), None);
        assert_eq!(amount("Over $5"), None);
        assert_eq!(amount(""), None);
    }
}
