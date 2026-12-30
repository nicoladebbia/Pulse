//! Does the entity a ticker is linked to really belong to that ticker's company?
//!
//! `entity_tickers` is partly guessed: its weak rows match a name that merely contains a
//! listed company's name, so "1864 Bancorp, Inc." was mapped to TBBK ("Bancorp, Inc.").
//! Nothing here changes that table or what is traded. It only decides whether a trade or a
//! calendar entry may be described with the entity's name and news. In doubt the answer is no: the ticker alone is
//! never wrong.

use rusqlite::Connection;
use std::cell::OnceCell;
use std::collections::HashMap;

/// Rows from this confidence come from the built-in list of large companies (0.9), an exact
/// SEC name (0.95) or a CIK (0.98). Below it they are guesses that need proof.
const TRUSTED: f64 = 0.9;
/// Rows from this confidence carry the company's SEC name, so others can be compared with it.
const SEC_NAME: f64 = 0.95;

/// Words that say what kind of company it is, not which one.
const LEGAL_WORDS: [&str; 24] = [
    "inc", "incorporated", "corp", "corporation", "co", "company", "companies", "ltd", "limited",
    "llc", "lp", "plc", "sa", "ag", "se", "nv", "ab", "spa", "asa", "holding", "holdings",
    "group", "com", "trust",
];

fn norm_ticker(t: &str) -> String {
    t.trim().to_uppercase().replace('.', "-")
}

/// The texts in round brackets, each with whether two spaces come before it: the SEC's
/// "Name  (TICKER)  (CIK 0000000000)" form, which a name written by an AI does not have.
fn brackets(text: &str) -> Vec<(&str, bool)> {
    let mut out = vec![];
    let mut from = 0;
    while let Some(open) = text[from..].find('(').map(|i| from + i) {
        let Some(close) = text[open..].find(')').map(|i| open + i) else {
            break;
        };
        out.push((&text[open + 1..close], text[..open].ends_with("  ")));
        from = close + 1;
    }
    out
}

/// "BKKT, BKKT-WT" -> both tickers; anything that is not only tickers -> nothing.
fn ticker_list(s: &str) -> Vec<String> {
    let is_ticker = |t: &str| {
        t.len() <= 10
            && t.starts_with(|c: char| c.is_ascii_uppercase())
            && t.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || ".-".contains(c))
    };
    let parts: Vec<&str> = s.split(',').map(str::trim).collect();
    if parts.iter().all(|t| is_ticker(t)) {
        parts.into_iter().map(norm_ticker).collect()
    } else {
        vec![]
    }
}

/// The text names tickers in brackets ("FB Bancorp, Inc.  (FBLA)") and this is not one of them.
pub fn names_another_ticker(text: &str, ticker: &str) -> bool {
    let listed: Vec<String> = brackets(text).into_iter().flat_map(|(b, _)| ticker_list(b)).collect();
    !listed.is_empty() && !listed.contains(&norm_ticker(ticker))
}

fn bare_cik(s: &str) -> Option<String> {
    let digits = s.trim().trim_start_matches('0');
    (!digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())).then(|| digits.to_string())
}

fn cik_in(name: &str) -> Option<String> {
    brackets(name).into_iter().find_map(|(b, _)| b.strip_prefix("CIK ").and_then(bare_cik))
}

/// The words that tell one company from another: "RIVIAN AUTOMOTIVE, INC. / DE  (RIVN)" ->
/// rivian automotive.
fn name_words(name: &str) -> Vec<String> {
    let mut base = name.split('(').next().unwrap_or(name).trim().trim_end_matches('/').trim_end();
    // The SEC's state or "new" marker at the end: "/DE", "/MD/", "/NEW".
    if let Some((head, tail)) = base.rsplit_once('/')
        && tail.trim().len() <= 3
        && !head.trim().is_empty()
    {
        base = head;
    }
    let plain: String = base.to_lowercase().replace(['.', '\'', '’'], "");
    let mut words: Vec<String> = plain
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect();
    while words.last().is_some_and(|w| LEGAL_WORDS.contains(&w.as_str())) {
        words.pop();
    }
    if words.first().is_some_and(|w| w == "the") {
        words.remove(0);
    }
    words
}

/// The name without its legal ending or the SEC's brackets, for a search field:
/// "AT&T INC.  (T)" -> "AT&T", "Palantir Technologies Inc." -> "Palantir Technologies".
pub fn short_name(name: &str) -> String {
    let base = plain_name(name);
    let mut words: Vec<&str> = base.split_whitespace().collect();
    while words.len() > 1
        && words.last().is_some_and(|w| {
            let bare: String = w.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
            bare.is_empty() || LEGAL_WORDS.contains(&bare.as_str())
        })
    {
        words.pop();
    }
    words.join(" ").trim_end_matches([',', '.', '&', ' ']).to_string()
}

/// The name as filed, without the SEC's brackets and state marker:
/// "Rivian Automotive, Inc. / DE  (RIVN)" -> "Rivian Automotive, Inc.". The marker is written
/// with either slash ("\DE\"); the "/S" of a Danish "A/S" is part of the name.
pub fn plain_name(name: &str) -> String {
    let slash = ['/', '\\'];
    let base = name.split('(').next().unwrap_or(name).trim().trim_end_matches(slash).trim_end();
    match base.rsplit_once(slash) {
        Some((head, tail))
            if tail.trim().len() <= 3 && !head.trim().is_empty() && !head.to_uppercase().ends_with(" A") =>
        {
            head.trim().to_string()
        }
        _ => base.to_string(),
    }
}

/// Two spellings of one company's name: "Ares Management Corp" and "ARES MANAGEMENT LLC".
pub fn same_name(a: &str, b: &str) -> bool {
    let a = name_words(a);
    !a.is_empty() && a == name_words(b)
}

/// A name in `entities` that carries its own ticker or CIK.
struct Filed {
    id: i64,
    name: String,
    words: Vec<String>,
    tickers: Vec<String>,
    cik: Option<String>,
}

/// What `entity_tickers` says about one ticker.
#[derive(Default)]
struct Known {
    confidence: HashMap<i64, f64>,
    ciks: Vec<String>,
    sec_names: Vec<Vec<String>>,
    /// Every name linked to the ticker, guesses included, with its entity.
    linked: Vec<(i64, String)>,
}

impl Filed {
    /// It carries this ticker, or the CIK the ticker is registered under.
    fn is_from(&self, ticker: &str, known: &Known) -> bool {
        self.tickers.iter().any(|t| t == ticker) || self.cik.as_ref().is_some_and(|c| known.ciks.contains(c))
    }
}

/// Answers for one batch of trades; what it reads is kept for the next question.
pub struct Companies<'a> {
    conn: &'a Connection,
    filed: OnceCell<Vec<Filed>>,
    known: HashMap<String, Known>,
    /// Answers already given, by entity, name and ticker: a year of filings asks for the same
    /// company again and again, and each proof reads every SEC name.
    answers: HashMap<(i64, String, String), bool>,
}

impl<'a> Companies<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn, filed: OnceCell::new(), known: HashMap::new(), answers: HashMap::new() }
    }

    /// True only when there is proof that entity `id`, called `name`, is the company behind
    /// `ticker`. A failed lookup counts as no proof.
    pub fn belongs(&mut self, id: i64, name: &str, ticker: &str) -> bool {
        let key = (id, name.to_string(), norm_ticker(ticker));
        if let Some(&answer) = self.answers.get(&key) {
            return answer;
        }
        let answer = self.prove(id, name, &key.2);
        self.answers.insert(key, answer);
        answer
    }

    /// The name to show for `ticker`, without filing codes, or nothing when no name on file is
    /// proven to be its company. Names as filed come before short ones ("Alphabet Inc." before
    /// "Google"), and the latest on file first, since companies change their names. Of that name's
    /// spellings, one that is not all capitals is used when there is one.
    pub fn name_for(&mut self, ticker: &str) -> Option<String> {
        let ticker = norm_ticker(ticker);
        let conn = self.conn;
        let known = self
            .known
            .entry(ticker.clone())
            .or_insert_with(|| load_known(conn, &ticker).unwrap_or_default());
        // The company's own filing is often not linked to its ticker, only lookalikes are.
        let filed = self.filed.get_or_init(|| load_filed(conn).unwrap_or_default());
        let mut names: Vec<(bool, i64, String)> = filed
            .iter()
            .filter(|f| f.is_from(&ticker, known))
            .map(|f| (true, f.id, f.name.clone()))
            .collect();
        for (id, name) in &known.linked {
            let from_sec = known.confidence.get(id).is_some_and(|c| *c >= SEC_NAME);
            names.push((from_sec, *id, name.clone()));
        }
        names.sort_by_key(|(from_sec, id, _)| std::cmp::Reverse((*from_sec, *id)));
        let mut proven = names.into_iter().filter_map(|(from_sec, id, name)| {
            let plain = plain_name(&name);
            let says_more = !plain.is_empty() && norm_ticker(&plain) != ticker;
            (says_more && self.belongs(id, &name, &ticker)).then_some((from_sec, plain))
        });
        let (from_sec, best) = proven.next()?;
        if best != best.to_uppercase() {
            return Some(best);
        }
        let softer = proven.find(|(f, n)| *f == from_sec && *n != n.to_uppercase() && same_name(n, &best));
        Some(softer.map_or(best, |(_, n)| n))
    }

    /// `belongs` for a ticker already in its normal form, worked out from the start.
    fn prove(&mut self, id: i64, name: &str, ticker: &str) -> bool {
        if names_another_ticker(name, ticker) {
            return false;
        }
        if brackets(name).into_iter().any(|(b, sec_form)| sec_form && ticker_list(b).iter().any(|t| t == ticker)) {
            return true;
        }
        let conn = self.conn;
        let known = self
            .known
            .entry(ticker.to_string())
            .or_insert_with(|| load_known(conn, ticker).unwrap_or_default());
        if let Some(cik) = cik_in(name) {
            return known.ciks.contains(&cik);
        }
        if norm_ticker(name) == ticker || known.confidence.get(&id).is_some_and(|c| *c >= TRUSTED) {
            return true;
        }
        let words = name_words(name);
        if words.is_empty() {
            return false;
        }
        let filed = self.filed.get_or_init(|| load_filed(conn).unwrap_or_default());
        let own = filed.iter().filter(|f| f.is_from(ticker, known));
        let names: Vec<&Vec<String>> = own.map(|f| &f.words).chain(&known.sec_names).collect();
        if names.contains(&&words) {
            return true;
        }
        // A short name ("Caterpillar", "Palantir") is fine when it starts this company's name
        // and no other company's: "BlackRock" alone is not BlackRock TCP Capital.
        names.iter().any(|n| n.starts_with(&words))
            && !filed.iter().any(|f| f.words.starts_with(&words) && !names.contains(&&f.words))
    }
}

fn load_known(conn: &Connection, ticker: &str) -> rusqlite::Result<Known> {
    let mut stmt = conn.prepare_cached(
        "SELECT et.entity_id, et.confidence, et.cik, e.name FROM entity_tickers et
         JOIN entities e ON e.id = et.entity_id WHERE et.ticker IN (?1, REPLACE(?1, '-', '.'))",
    )?;
    let mut rows = stmt.query([ticker])?;
    let mut known = Known::default();
    while let Some(r) = rows.next()? {
        let confidence = r.get::<_, Option<f64>>(1)?.unwrap_or(0.0);
        let (id, name): (i64, String) = (r.get(0)?, r.get(3)?);
        known.confidence.insert(id, confidence);
        known.ciks.extend(r.get::<_, Option<String>>(2)?.as_deref().and_then(bare_cik));
        if confidence >= SEC_NAME {
            known.sec_names.push(name_words(&name));
        }
        known.linked.push((id, name));
    }
    Ok(known)
}

fn load_filed(conn: &Connection) -> rusqlite::Result<Vec<Filed>> {
    let mut stmt = conn.prepare("SELECT id, name FROM entities WHERE name LIKE '%(%'")?;
    let names = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
    let mut out = vec![];
    for row in names {
        let (id, name) = row?;
        // Only the SEC's own form is evidence: an AI-written "Some Fund LLC (WY)" is not.
        let tickers: Vec<String> = brackets(&name)
            .into_iter()
            .filter(|(_, sec_form)| *sec_form)
            .flat_map(|(b, _)| ticker_list(b))
            .collect();
        let cik = cik_in(&name);
        if !tickers.is_empty() || cik.is_some() {
            out.push(Filed { id, words: name_words(&name), name, tickers, cik });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db(entities: &[(i64, &str)], tickers: &[(i64, &str, &str, f64)]) -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE entities (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
             CREATE TABLE entity_tickers (entity_id INTEGER PRIMARY KEY, ticker TEXT NOT NULL, cik TEXT, confidence REAL);",
        )
        .unwrap();
        for (id, name) in entities {
            conn.execute("INSERT INTO entities VALUES (?1, ?2)", rusqlite::params![id, name]).unwrap();
        }
        for (id, t, cik, c) in tickers {
            conn.execute("INSERT INTO entity_tickers VALUES (?1, ?2, ?3, ?4)", rusqlite::params![id, t, cik, c])
                .unwrap();
        }
        conn
    }

    #[test]
    fn banks_that_only_share_a_word_do_not_belong() {
        let all = [
            (1, "1864 Bancorp, Inc."),
            (2, "1864 Bancorp, Inc.  (CIK 0002126696)"),
            (3, "FB Bancorp, Inc. /MD/  (FBLA)"),
            (4, "Bancorp, Inc.  (TBBK)"),
            (5, "Bancorp, Inc.  (CIK 0001295401)"),
            (6, "The Bancorp Inc"),
        ];
        let conn = db(
            &all,
            &[(1, "TBBK", "1295401", 0.6), (2, "TBBK", "1295401", 0.6), (3, "TBBK", "1295401", 0.6)],
        );
        let mut c = Companies::new(&conn);
        let mut got = |id: i64| c.belongs(id, all[id as usize - 1].1, "TBBK");
        assert_eq!([got(1), got(2), got(3)], [false; 3]);
        assert_eq!([got(4), got(5), got(6)], [true; 3]);
    }

    #[test]
    fn a_short_name_belongs_when_it_starts_only_this_companys_name() {
        let conn = db(
            &[
                (1, "Gartner"),
                (2, "GARTNER INC  (CIK 0000749251)"),
                (3, "BlackRock"),
                (4, "BlackRock TCP Capital Corp.  (TCPC)"),
                (5, "BlackRock, Inc.  (BLK)"),
                (6, "Palantir"),
                (7, "PALANTIR TECHNOLOGIES INC."),
                (8, "Rivian"),
                (9, "Rivian Automotive, Inc. / DE  (RIVN)"),
                (10, "Dell XPS 14"),
                (11, "Dell Technologies Inc.  (DELL)"),
                (12, "Shopify"),
            ],
            &[
                (1, "IT", "749251", 0.6),
                (3, "TCPC", "", 0.6),
                (6, "PLTR", "1321655", 0.6),
                (7, "PLTR", "1321655", 1.0),
                (8, "RIVN", "", 0.75),
                (12, "SHOP", "", 0.75),
            ],
        );
        let mut c = Companies::new(&conn);
        assert!(c.belongs(1, "Gartner", "IT"));
        assert!(c.belongs(6, "Palantir", "PLTR"));
        assert!(c.belongs(8, "Rivian", "RIVN"));
        assert!(!c.belongs(3, "BlackRock", "TCPC"), "also the start of BLK's name");
        assert!(!c.belongs(10, "Dell XPS 14", "DELL"), "a product, not the company");
        assert!(!c.belongs(12, "Shopify", "SHOP"), "nothing on file proves it");
    }

    #[test]
    fn trusted_mappings_and_share_classes_belong() {
        let conn = db(
            &[(1, "Meta"), (2, "Berkshire Hathaway")],
            &[(1, "META", "", 0.9), (2, "BRK.B", "", 0.95)],
        );
        let mut c = Companies::new(&conn);
        assert!(c.belongs(1, "Meta", "META"));
        assert!(c.belongs(2, "Berkshire Hathaway", "BRK-B"));
        assert!(c.belongs(3, "Bakkt, Inc.  (BKKT, BKKT-WT)", "BKKT"));
        assert!(c.belongs(4, "AMD", "AMD"));
        assert!(!c.belongs(5, "Cypress Capital Management LLC (WY)", "WY"), "not the SEC's form");
    }

    #[test]
    fn one_company_is_told_from_a_person_or_a_trust_named_alike() {
        assert!(same_name("Ares Management Corp", "ARES MANAGEMENT LLC"));
        assert!(same_name("WELLS FARGO & COMPANY/MN", "Wells Fargo & Co"));
        assert!(!same_name("HERSHEY CO", "HERSHEY TRUST CO TRUSTEE IN TRUST FOR MILTON HERSHEY SCHOOL"));
        assert!(!same_name("SCHWAB CHARLES CORP", "Schwab Charles R."));
        assert!(!same_name("Trust Co", "Holdings Inc"), "nothing left to compare");
    }

    #[test]
    fn a_name_is_cut_to_what_a_search_needs() {
        assert_eq!(short_name("AT&T INC.  (T)"), "AT&T");
        assert_eq!(short_name("Palantir Technologies Inc."), "Palantir Technologies");
        assert_eq!(short_name("Eaton Corp plc  (CIK 0001551182)"), "Eaton");
        assert_eq!(short_name("Rivian Automotive, Inc. / DE  (RIVN)"), "Rivian Automotive");
        assert_eq!(short_name("DEERE & CO"), "DEERE");
        assert_eq!(short_name("Trust Co"), "Trust", "never cut to nothing");
        assert_eq!(plain_name("Rivian Automotive, Inc. / DE  (RIVN)"), "Rivian Automotive, Inc.");
        assert_eq!(plain_name("RUSH ENTERPRISES INC \\TX\\  (RUSHA)"), "RUSH ENTERPRISES INC");
        assert_eq!(plain_name("California BanCorp \\ CA  (BCAL)"), "California BanCorp");
        assert_eq!(plain_name("DATA I/O CORP  (DAIO)"), "DATA I/O CORP");
        assert_eq!(plain_name("BAVARIAN NORDIC A/S"), "BAVARIAN NORDIC A/S");
        assert_eq!(plain_name("Accenture plc  (ACN)  (CIK 0001467373)"), "Accenture plc");
    }

    #[test]
    fn an_answer_is_kept_for_its_own_entity_name_and_ticker_only() {
        let conn = db(
            &[(1, "Gartner"), (2, "GARTNER INC  (CIK 0000749251)"), (3, "Big Blue")],
            &[(1, "IT", "749251", 0.6), (3, "IBM", "", 0.9)],
        );
        let mut c = Companies::new(&conn);
        for _ in 0..2 {
            assert!(c.belongs(1, "Gartner", "IT"));
            assert!(c.belongs(1, "Gartner", " it "), "the same ticker, written differently");
            assert!(!c.belongs(1, "Gartner", "IBM"), "another ticker");
            assert!(!c.belongs(1, "Big Blue", "IT"), "another name");
            assert!(c.belongs(3, "Big Blue", "IBM"));
            assert!(!c.belongs(-1, "Big Blue", "IBM"), "another entity, not the trusted one");
        }
        assert_eq!(c.answers.len(), 5, "each question is worked out once");
    }

    #[test]
    fn the_name_shown_is_the_companys_own_not_a_lookalikes() {
        let lookalikes = [
            (1, "1864 Bancorp, Inc."),
            (2, "1864 Bancorp, Inc.  (CIK 0002126696)"),
            (3, "FB Bancorp, Inc. /MD/  (FBLA)"),
        ];
        let links = [(1, "TBBK", "1295401", 0.6), (2, "TBBK", "1295401", 0.6), (3, "TBBK", "1295401", 0.6)];
        assert_eq!(Companies::new(&db(&lookalikes, &links)).name_for("TBBK"), None, "only guesses");
        let mut all = lookalikes.to_vec();
        all.push((4, "Bancorp, Inc.  (TBBK)  (CIK 0001295401)"));
        let conn = db(&all, &links);
        assert_eq!(Companies::new(&conn).name_for("tbbk").as_deref(), Some("Bancorp, Inc."), "on file but not linked");
    }

    #[test]
    fn the_name_shown_is_the_filed_and_latest_one_without_codes() {
        let conn = db(
            &[
                (1, "Chase"),
                (2, "JPMorgan"),
                (3, "JPMORGAN CHASE & CO  (JPM, AMJB, JPM-PC)"),
                (4, "UNITED COMMUNITY BANKS INC  (CIK 0000857855)"),
                (5, "EXXON MOBIL CORP  (XOM)  (CIK 0000034088)"),
                (6, "ExxonMobil Holdings Corp  (XOM)"),
                (7, "Old Name, Inc.  (NEWN)"),
                (8, "NEW NAME INC  (NEWN)"),
                (9, "Palantir Technologies Inc.  (PLTR)"),
                (10, "PALANTIR TECHNOLOGIES INC.  (PLTR)"),
                (11, "AMD"),
                (12, "BERKSHIRE HATHAWAY INC  (BRK-A, BRK-B)"),
                (13, "Boeing"),
            ],
            &[
                (1, "JPM", "19617", 0.6),
                (2, "JPM", "", 0.9),
                (4, "UCB", "857855", 0.95),
                (11, "AMD", "", 0.9),
                (13, "BA", "", 0.9),
            ],
        );
        let mut c = Companies::new(&conn);
        let mut name = |t: &str| c.name_for(t);
        assert_eq!(name("JPM").as_deref(), Some("JPMORGAN CHASE & CO"));
        assert_eq!(name("UCB").as_deref(), Some("UNITED COMMUNITY BANKS INC"));
        assert_eq!(name("XOM").as_deref(), Some("ExxonMobil Holdings Corp"));
        assert_eq!(name("NEWN").as_deref(), Some("NEW NAME INC"), "the old name is not kept for its spelling");
        assert_eq!(name("PLTR").as_deref(), Some("Palantir Technologies Inc."));
        assert_eq!(name("AMD"), None, "the ticker again says nothing");
        assert_eq!(name("BRK.B").as_deref(), Some("BERKSHIRE HATHAWAY INC"));
        assert_eq!(name("BA").as_deref(), Some("Boeing"));
        assert_eq!(name("ZZZZ"), None);
    }

    #[test]
    fn no_tables_means_no_proof_not_an_error() {
        let conn = Connection::open_in_memory().unwrap();
        assert!(!Companies::new(&conn).belongs(1, "Gartner", "IT"));
        assert_eq!(Companies::new(&conn).name_for("IT"), None);
    }

    #[test]
    fn only_ticker_lists_in_brackets_count() {
        assert!(names_another_ticker("Material: FB Bancorp, Inc. /MD/  (FBLA) reported material event", "TBBK"));
        assert!(!names_another_ticker("Material: Bancorp, Inc.  (TBBK) reported material event", "TBBK"));
        assert!(!names_another_ticker("Major: Acme  (ACME) sold a unit (Items: 2.01, 9.01)", "ACME"));
        assert!(!names_another_ticker("Nothing in brackets, or an open (one", "TBBK"));
    }
}
