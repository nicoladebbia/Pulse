//! Which listed company a line of a report means.
//!
//! The report names holdings in the words of a broker ("ABBOTT LABS INC COM")
//! or of the official ("Apple, Inc. (AAPL)"). A ticker is given only when the
//! SEC's list of companies proves it; in doubt the report's own words stand
//! alone, which is never wrong.

use regex::Regex;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

const LIST: &str = "https://www.sec.gov/files/company_tickers.json";

#[derive(Debug, Clone, Deserialize)]
struct Listed {
    cik_str: u64,
    ticker: String,
    title: String,
}

/// The SEC's companies, by ticker and by name.
pub struct Companies {
    by_ticker: HashMap<String, Listed>,
    /// Name words -> its listings in the SEC's order (the main share first).
    by_name: HashMap<Vec<String>, Vec<Listed>>,
    /// Full name in capitals -> the company, for names a broker cut short.
    by_title: BTreeMap<String, Listed>,
}

/// Words that say what kind of company or share it is, not which company.
const PLAIN: [&str; 32] = [
    "inc", "incorporated", "corp", "corporation", "co", "company", "companies", "ltd", "limited", "llc", "lp", "plc",
    "sa", "ag", "se", "nv", "holding", "holdings", "group", "com", "common", "stock", "shs", "shares", "new", "cap",
    "stk", "unsolicited", "the", "class", "reit", "f",
];

/// Brokers' short forms, each with one meaning.
const SHORT: [(&str, &str); 32] = [
    ("labs", "laboratories"),
    ("finl", "financial"),
    ("natl", "national"),
    ("intl", "international"),
    ("hldgs", "holdings"),
    ("hldg", "holding"),
    ("cos", "companies"),
    ("svcs", "services"),
    ("svc", "service"),
    ("sys", "systems"),
    ("elec", "electric"),
    ("amer", "american"),
    ("instrs", "instruments"),
    ("inds", "industries"),
    ("mgmt", "management"),
    ("grp", "group"),
    ("pptys", "properties"),
    ("commns", "communications"),
    ("bk", "bank"),
    ("chem", "chemical"),
    ("res", "resources"),
    ("rlty", "realty"),
    ("tr", "trust"),
    ("ctls", "controls"),
    ("ins", "insurance"),
    ("entmt", "entertainment"),
    ("assoc", "associates"),
    ("whsl", "wholesale"),
    ("interntnl", "international"),
    ("wks", "works"),
    ("resh", "research"),
    ("pwr", "power"),
];

/// Not a company's share: debt, a preferred share, an option, a fund.
static NOT_A_SHARE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)%|\b(due|duo|bds?|bonds?|notes?|nts?|debentures?|perp|perpetual|pfd|preferred|calls?|puts?|options?|warrants?|rights?|etf|etn|fund|index|ishares|spdr|revenue|rev|muni|municipal|oblig|ctfs|dist)\b",
    )
    .unwrap()
});
static CLASS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:class|cl)\s*\.?\s*([a-c])\b\.?").unwrap());
static BRACKET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\(([^()]*)\)").unwrap());

/// The words that tell a company from another, short forms written out.
fn words(name: &str) -> Vec<String> {
    // "TJX COMPANIES INC /DE/": the state of registration is not the name.
    static STATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)[/\\]\s*[a-z]{2,3}\s*[/\\]?\s*$").unwrap());
    // "Amazon.com" is written "AMAZON COM" too; "L.P." is LP.
    static DOT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\.(\w{2,})").unwrap());
    let name = STATE.replace(name, "");
    let name = DOT.replace_all(&name, " $1").to_lowercase().replace(['.', '\'', '’'], "");
    let mut words: Vec<String> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| SHORT.iter().find(|(s, _)| *s == w).map_or(w, |(_, long)| long).to_string())
        .collect();
    while words.last().is_some_and(|w| PLAIN.contains(&w.as_str())) {
        words.pop();
    }
    if words.first().is_some_and(|w| w == "the") {
        words.remove(0);
    }
    words
}

/// Brokers write "DISNEY WALT CO": the order of the words is left out.
fn key(mut words: Vec<String>) -> Vec<String> {
    words.sort_unstable();
    words
}

/// The lengths at which the President's brokers cut a name.
const CUT: [usize; 2] = [20, 24];

/// JPM-PC is a preferred share of JPM.
fn is_preferred(ticker: &str) -> bool {
    ticker.split_once('-').is_some_and(|(_, tail)| tail.len() >= 2 || tail == "P")
}

fn is_partnership(name: &str) -> bool {
    static FORM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(l\.?\s?p|l\.?\s?l\.?\s?c)\b").unwrap());
    FORM.is_match(name)
}

impl Companies {
    fn new(list: HashMap<String, Listed>) -> Self {
        // The keys number the companies by size: "0" is the largest.
        let mut listed: Vec<(u64, Listed)> = list.into_iter().map(|(k, v)| (k.parse().unwrap_or(u64::MAX), v)).collect();
        listed.sort_by_key(|(rank, _)| *rank);
        let mut by_ticker = HashMap::new();
        let mut by_name: HashMap<Vec<String>, Vec<Listed>> = HashMap::new();
        let mut by_title = BTreeMap::new();
        for (_, l) in listed {
            let name = key(words(&l.title));
            by_title.entry(l.title.to_uppercase()).or_insert_with(|| l.clone());
            if !name.is_empty() && !is_preferred(&l.ticker) {
                by_name.entry(name).or_default().push(l.clone());
            }
            by_ticker.entry(l.ticker.to_uppercase()).or_insert(l);
        }
        Self { by_ticker, by_name, by_title }
    }

    pub async fn download(client: &reqwest::Client) -> anyhow::Result<Self> {
        let list: HashMap<String, Listed> = client.get(LIST).send().await?.error_for_status()?.json().await?;
        if list.len() < 1_000 {
            anyhow::bail!("the SEC's company list has only {} entries", list.len());
        }
        Ok(Self::new(list))
    }

    /// The ticker behind a holding's description, when it is proven.
    pub fn ticker(&self, description: &str) -> Option<String> {
        // The bracketed parts are read apart: "Acme (dental software)".
        let bare = BRACKET.replace_all(description, " ");
        static OPTION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(options?|strike|swap)\b").unwrap());
        if NOT_A_SHARE.is_match(&bare) || OPTION.is_match(description) {
            return None;
        }
        let class = CLASS.captures(&bare).map(|c| c[1].to_uppercase());
        let name = words(&CLASS.replace_all(&bare, " "));
        let first = name.first()?;
        // A ticker the official wrote counts when that company's name fits.
        for written in BRACKET.captures_iter(description) {
            let ticker = written[1].trim().to_uppercase().replace('.', "-");
            if let Some(l) = self.by_ticker.get(&ticker)
                && let title = words(&l.title)
                && title.first() == Some(first)
                // "American Airlines (AXP)" is not American Express.
                && name.get(1).zip(title.get(1)).is_none_or(|(a, b)| a == b)
            {
                return Some(l.ticker.clone());
            }
        }
        let Some(listings) = self.by_name.get(&key(name)) else {
            return self.cut_short(description);
        };
        // "BGC Holdings, L.P." is a private partnership next to BGC Group, Inc.
        if is_partnership(description) && !listings.iter().any(|l| is_partnership(&l.title)) {
            return None;
        }
        if listings.iter().map(|l| l.cik_str).collect::<HashSet<_>>().len() != 1 {
            return None;
        }
        let Some(class) = class.filter(|_| listings.len() > 1) else {
            return listings.first().map(|l| l.ticker.clone());
        };
        // The report names one of several classes: BRK-B and FOXA say theirs,
        // Alphabet's do not.
        listings
            .iter()
            .find(|l| match (l.ticker.as_str(), class.as_str()) {
                ("GOOGL", "A") | ("GOOG", "C") => true,
                ("GOOGL" | "GOOG", _) => false,
                (t, c) => t.ends_with(&format!("-{c}")) || (t.len() == 4 && t.ends_with(c)),
            })
            // Lennar's class A is plain LEN next to LEN-B.
            .or_else(|| {
                let mut plain = listings.iter().filter(|l| !l.ticker.contains('-'));
                plain.next().filter(|_| class == "A" && plain.next().is_none())
            })
            .map(|l| l.ticker.clone())
    }

    /// "ADVANCED MICRO DEVIC": the start of one company's name and no other's.
    fn cut_short(&self, description: &str) -> Option<String> {
        if !CUT.contains(&description.len()) || description.chars().any(|c| c.is_lowercase()) {
            return None;
        }
        let mut fits = self.by_title.range(description.to_string()..).take_while(|(t, _)| t.starts_with(description)).map(|(_, l)| l);
        let first = fits.next()?;
        fits.all(|l| l.cik_str == first.cik_str).then(|| first.ticker.clone())
    }
}

#[cfg(test)]
pub(super) fn sample() -> Companies {
    let rows = [
        ("GOOGL", 1652044, "Alphabet Inc."),
        ("BRK-B", 1067983, "BERKSHIRE HATHAWAY INC"),
        ("JPM", 19617, "JPMORGAN CHASE & CO"),
        ("AAPL", 320193, "Apple Inc."),
        ("ABT", 1800, "ABBOTT LABORATORIES"),
        ("TJX", 109198, "TJX COMPANIES INC /DE/"),
        ("FOXA", 1754301, "Fox Corp"),
        ("BGC", 1094831, "BGC Group, Inc."),
        ("GOOG", 1652044, "Alphabet Inc."),
        ("BRK-A", 1067983, "BERKSHIRE HATHAWAY INC"),
        ("JPM-PC", 19617, "JPMORGAN CHASE & CO"),
        ("FOX", 1754301, "Fox Corp"),
        ("DIS", 1744489, "Walt Disney Co"),
        ("AMZN", 1018724, "AMAZON COM INC"),
        ("AMD", 2488, "ADVANCED MICRO DEVICES INC"),
        ("LEN", 920760, "LENNAR CORP /NEW/"),
        ("LEN-B", 920760, "LENNAR CORP /NEW/"),
        ("AAA1", 1, "Acme Holdings Inc"),
        ("AAA2", 2, "Acme Corp"),
    ];
    let list = rows
        .iter()
        .enumerate()
        .map(|(i, (t, cik, title))| (i.to_string(), Listed { cik_str: *cik, ticker: t.to_string(), title: title.to_string() }))
        .collect();
    Companies::new(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ticker_needs_proof() {
        let c = sample();
        let t = |s: &str| c.ticker(s);
        assert_eq!(t("Apple, Inc. (AAPL)").as_deref(), Some("AAPL"));
        assert_eq!(t("Apple Inc. (APPL)").as_deref(), Some("AAPL"), "a mistyped ticker is not used, the name is");
        assert_eq!(t("ABBOTT LABS INC COM").as_deref(), Some("ABT"));
        assert_eq!(t("TJX COS INC").as_deref(), Some("TJX"));
        assert_eq!(t("JPMORGAN CHASE & CO").as_deref(), Some("JPM"));
        assert_eq!(t("Jpmorgan Chase (AAPL)").as_deref(), Some("JPM"), "another company's ticker does not count");
        assert_eq!(t("MCOONALOS CORP"), None);
        assert_eq!(t("Pearly Holdings, Inc (dental collection software)"), None);
        assert_eq!(t("Shares in Retirement Accounts (BGC)"), None);
        assert_eq!(t("DISNEY WALT CO").as_deref(), Some("DIS"));
        assert_eq!(t("AMAZON.COM INC").as_deref(), Some("AMZN"));
        assert_eq!(t("ADVANCED MICRO DEVIC").as_deref(), Some("AMD"), "cut at 20 letters");
        assert_eq!(t("ADVANCED MICRO"), None, "not cut, so not this company's name");
        assert_eq!(t("ACME INC"), None, "two companies share the name");
        assert_eq!(t("INC"), None);
        assert_eq!(t("BGC Group Inc").as_deref(), Some("BGC"));
        assert_eq!(t("BGC Holdings, L.P."), None, "a private partnership of the listed company");
        assert_eq!(t("BGC Holdings LLC"), None);
        assert_eq!(t("Advanced Drainage Systems (AMD)"), None, "only the first word fits");
    }

    #[test]
    fn share_classes_are_told_apart() {
        let c = sample();
        let t = |s: &str| c.ticker(s);
        assert_eq!(t("ALPHABET INC CAP STK CL A").as_deref(), Some("GOOGL"));
        assert_eq!(t("Alphabet Inc. Class C").as_deref(), Some("GOOG"));
        assert_eq!(t("BERKSHIRE HATHAWAY INC CL B").as_deref(), Some("BRK-B"));
        assert_eq!(t("BERKSHIRE HATHAWAY INC CL A").as_deref(), Some("BRK-A"));
        assert_eq!(t("Fox Corp Class A").as_deref(), Some("FOXA"));
        assert_eq!(t("Fox Corp Class B"), None);
        assert_eq!(t("LENNAR CORP CLASS A").as_deref(), Some("LEN"));
        assert_eq!(t("LENNAR CORP CLASS B").as_deref(), Some("LEN-B"));
    }

    #[test]
    fn debt_funds_and_options_are_not_the_companys_share() {
        let c = sample();
        for text in ["JPMORGAN CHASE & CO 4.25% DUE 10/01/27", "Apple Inc. Notes", "Apple Inc call option (AAPL)", "Apple Inc. (AAPL) (option strike price $75.38)", "JPMORGAN CHASE & CO PFD"] {
            assert_eq!(c.ticker(text), None, "{text}");
        }
    }
}
