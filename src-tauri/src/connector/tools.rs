//! What the assistant can ask for. Every tool only reads.

use chrono::NaiveDate;
use pulse_snapshot::company::{Companies, same_name};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params, params_from_iter};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

type Answer = Result<Value, String>;

/// Longest text of a story in a list; `read_story` gives it whole.
const CLIP: usize = 600;

/// "finance" holds filings only, never news.
const SECTORS: [&str; 4] = ["ai", "tech", "miami", "italy"];

/// Kinds of filing and the sources behind each. Campaign donations (FEC) are left out:
/// they are mostly private people's names.
const KINDS: [(&str, &[&str]); 8] = [
    ("insider_trade", &["SEC EDGAR 4", "SEC EDGAR 4/A"]),
    ("company_event", &["SEC EDGAR 8-K", "SEC EDGAR 8-K/A"]),
    ("fund_holdings", &["SEC EDGAR 13F-HR", "SEC EDGAR 13F-HR/A"]),
    ("private_placement", &["SEC EDGAR D", "SEC EDGAR D/A"]),
    ("government_contract", &["USASpending"]),
    ("lobbying", &["Senate LDA"]),
    ("regulation", &["Federal Register"]),
    ("patent", &["Google Patents"]),
];

/// The parts of a score, in plain words. Only parts that count today are shown
/// (`pulse_weights::DEFAULT_WEIGHTS` above zero).
const PARTS: [(&str, &str); 8] = [
    ("insider_signal", "insider_trades"),
    ("institutional_flow", "institutional_holdings"),
    ("news_momentum", "news_momentum"),
    ("government_signal", "government_contracts_and_rules"),
    ("search_trend", "search_interest"),
    ("patent_signal", "patents"),
    ("supply_chain", "supply_chain"),
    ("political_signal", "lobbying"),
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BriefingArgs {
    date: Option<String>,
    sector: Option<String>,
    limit: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchArgs {
    query: String,
    days: Option<i64>,
    limit: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoryArgs {
    id: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FilingArgs {
    company: Option<String>,
    kind: Option<String>,
    insider_action: Option<String>,
    days: Option<i64>,
    limit: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignalArgs {
    ticker: Option<String>,
    limit: Option<i64>,
}

pub fn list() -> Value {
    let kinds: Vec<&str> = KINDS.iter().map(|(k, _)| *k).collect();
    let number = |what: &str, default: i64, max: i64| {
        json!({ "type": "integer", "minimum": 1, "maximum": max, "default": default, "description": what })
    };
    let tool = |name: &str, title: &str, description: &str, properties: Value, required: &[&str]| {
        json!({
            "name": name,
            "title": title,
            "description": description,
            "inputSchema": {
                "type": "object", "properties": properties, "required": required, "additionalProperties": false,
            },
            "annotations": {
                "title": title, "readOnlyHint": true, "destructiveHint": false,
                "idempotentHint": true, "openWorldHint": false,
            },
        })
    };
    json!([
        tool(
            "get_briefing",
            "Read the daily briefing",
            "Pulse's news briefing: its top stories, most important first. \
             The newest one, or the last one of a given day.",
            json!({
                "date": { "type": "string", "description": "Day of the briefing, YYYY-MM-DD. Leave out for the newest." },
                "sector": { "type": "string", "enum": SECTORS },
                "limit": number("How many stories", 12, 25),
            }),
            &[],
        ),
        tool(
            "search_stories",
            "Search the news archive",
            "Find stories in Pulse's archive of past briefings by keyword. Gives the stories that \
             contain every word; if there are none, those with any of the words.",
            json!({
                "query": { "type": "string", "description": "Keywords, such as a company, a person or a topic" },
                "days": number("How many days back to look", 30, 3650),
                "limit": number("How many stories", 10, 25),
            }),
            &["query"],
        ),
        tool(
            "read_story",
            "Read one story",
            "The whole text Pulse keeps for one story, by the id the other tools give.",
            json!({ "id": { "type": "integer" } }),
            &["id"],
        ),
        tool(
            "get_filings",
            "Read public filings",
            "Public filings Pulse collected: insider trades (Form 4), company events (8-K), fund \
             holdings (13F, which can include options and warrants), private placements (Form D), government contracts, lobbying, new \
             regulations and patents. Newest first, by when Pulse saw them; the filing's own date \
             can be older. Of an insider trade Pulse reads only the first transaction on the form.",
            json!({
                "company": { "type": "string", "description": "A ticker (NVDA) or a company name" },
                "kind": { "type": "string", "enum": kinds },
                "insider_action": {
                    "type": "string", "enum": ["bought", "sold"],
                    "description": "Only insider trades whose first transaction was a purchase or a sale of shares",
                },
                "days": number("How many days back to look", 14, 365),
                "limit": number("How many filings", 15, 50),
            }),
            &[],
        ),
        tool(
            "get_filing_signals",
            "Read the strongest signals",
            "Pulse's own scores: the stocks where insider trades, news, government contracts and \
             search interest stand out most (0 to 1, higher is stronger), with what each score is \
             made of, and recent share purchases by outside directors.",
            json!({
                "ticker": { "type": "string", "description": "Only this ticker" },
                "limit": number("How many of each", 10, 50),
            }),
            &[],
        ),
    ])
}

/// Read the arguments, open the database, ask. One connection per question: a connector can
/// stay open for days and must not hold on to the database in between.
fn with<T: DeserializeOwned>(
    args: &Value,
    db_path: &Path,
    ask: fn(&Connection, T) -> rusqlite::Result<Answer>,
) -> Answer {
    let args = T::deserialize(args).map_err(|e| format!("Wrong arguments: {e}"))?;
    let conn = open(db_path)?;
    ask(&conn, args).unwrap_or_else(|e| {
        eprintln!("Pulse connector: {e}");
        Err("Pulse's database could not be read. If Pulse was just updated, open it once and ask again.".into())
    })
}

/// None when there is no such tool.
pub fn call(name: &str, args: &Value, db_path: &Path) -> Option<Answer> {
    Some(match name {
        "get_briefing" => with(args, db_path, briefing),
        "search_stories" => with(args, db_path, search),
        "read_story" => with(args, db_path, story),
        "get_filings" => with(args, db_path, filings),
        "get_filing_signals" => with(args, db_path, signals),
        _ => return None,
    })
}

/// SQLite cannot open an idle database in WAL mode with its read-only flag (it has to make
/// the shared-memory file), so the file is opened normally and the connection itself
/// refuses every write.
fn open(db_path: &Path) -> Result<Connection, String> {
    let conn = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .map_err(|_| "Pulse has no database on this Mac yet. Open Pulse once, then ask again.".to_string())?;
    conn.busy_timeout(Duration::from_secs(5))
        .and_then(|_| conn.execute_batch("PRAGMA query_only=ON;"))
        .map_err(|e| format!("Pulse's database could not be opened: {e}"))?;
    Ok(conn)
}

fn clamp(n: Option<i64>, default: i64, max: i64) -> i64 {
    n.unwrap_or(default).clamp(1, max)
}

fn clip(s: &str) -> String {
    if s.chars().count() <= CLIP {
        return s.to_string();
    }
    let cut: String = s.chars().take(CLIP).collect();
    format!("{}…", cut.trim_end())
}

/// The database keeps UTC as `YYYY-MM-DD HH:MM:SS`.
fn utc(s: String) -> String {
    if s.len() == 19 { format!("{}Z", s.replace(' ', "T")) } else { s }
}

/// An object without its empty fields.
fn object(fields: Vec<(&str, Value)>) -> Value {
    let empty = |v: &Value| v.is_null() || v.as_str() == Some("") || v.as_array().is_some_and(Vec::is_empty);
    Value::Object(fields.into_iter().filter(|(_, v)| !empty(v)).map(|(k, v)| (k.to_string(), v)).collect::<Map<_, _>>())
}

const STORY_COLUMNS: &str = "s.id, s.sector, COALESCE(NULLIF(s.headline, ''), s.original_title), s.summary,
    s.key_facts, s.source_name, s.original_url, s.published_at, s.importance_score, s.created_at,
    s.original_title, s.content_snippet";

/// What the outlet itself published about a story, as words. The AI knows the owner's profile
/// (the reader's description in the fetcher's `claude/prompts.rs`), so a detail of that
/// profile is news when it is in here and a hint at the owner when it is not.
struct Source(Vec<String>);

impl Source {
    fn new(sector: &str, published: &[Option<String>]) -> Self {
        let mut all: Vec<String> = published.iter().flatten().flat_map(|text| words(text)).collect();
        // Every Miami story is about the city, and Serie A is everyday news in the Italian ones.
        all.extend(words(match sector {
            "miami" => "Miami",
            "italy" => "Serie A",
            _ => "",
        }));
        Source(all)
    }

    fn has(&self, phrase: &[&str]) -> bool {
        has_phrase(&self.0, phrase)
    }
}

fn has_phrase(words: &[String], phrase: &[&str]) -> bool {
    words.windows(phrase.len()).any(|w| w == phrase)
}

/// The owner's lines of work that a text names: AI, online shops, phone apps.
fn trades(words: &[String]) -> [bool; 3] {
    let any = |phrases: &[&[&str]]| phrases.iter().any(|p| has_phrase(words, p));
    [
        any(&[&["ai"], &["machine", "learning"], &["artificial", "intelligence"], &["intelligenza", "artificiale"]]),
        any(&[&["shopify"], &["ecommerce"], &["e", "commerce"]]),
        any(&[&["ios"], &["mobile"]]),
    ]
}

/// A sentence the briefing's AI wrote to the owner ("for your apps", "as a tech founder with
/// Italian heritage") or for someone just like them, rather than about the news.
fn is_personal(sentence: &str, source: &Source) -> bool {
    let words = words(sentence);
    words.iter().any(|w| ["you", "your", "yours", "yourself"].contains(&w.as_str())) || hints_at_owner(&words, source)
}

fn hints_at_owner(words: &[String], source: &Source) -> bool {
    const ALWAYS: [&[&str]; 7] = [
        &["the", "reader"],
        &["italian", "heritage"],
        &["passion", "for", "serie"],
        &["tech", "founder"],
        &["tech", "founders"],
        &["a", "founder"],
        &["the", "founder", "building"],
    ];
    // Only when the outlet did not write them.
    const UNLESS_PUBLISHED: [&[&str]; 8] = [
        &["our", "reader"],
        &["interest", "in", "serie"],
        &["shopify"],
        &["serie", "a"],
        &["ai", "founder"],
        &["miami", "founder"],
        &["miami", "founders"],
        &["miami", "based", "founder"],
    ];
    const PEOPLE: [&str; 8] = [
        "founder",
        "founders",
        "entrepreneur",
        "entrepreneurs",
        "developer",
        "developers",
        "builder",
        "builders",
    ];
    let has = |phrase: &[&str]| has_phrase(words, phrase);
    let people = PEOPLE.iter().any(|p| has(&[p]));
    let [ai, shops, phones] = trades(words);
    let new_trade = trades(words).into_iter().zip(trades(&source.0)).any(|(named, published)| named && !published);
    // The football club is not the city.
    let miami = words.iter().enumerate().any(|(i, w)| w == "miami" && (i == 0 || words[i - 1] != "inter"));

    ALWAYS.iter().any(|p| has(p))
        || (has(&["shopify"]) && has(&["ios"]))
        || UNLESS_PUBLISHED.iter().any(|p| has(p) && !source.has(p))
        || (miami && !source.has(&["miami"]) && !source.has(&["florida"]))
        || (new_trade
            && ((shops && has(&["ios"]))
                || (shops && (ai || phones) && (people || has(&["building"])))
                || (miami && people)))
}

/// The text without its personal sentences, lines kept.
fn impersonal(text: &str, source: &Source) -> String {
    let mut lines = vec![];
    for line in text.trim().lines() {
        let mut sentences: Vec<String> = vec![String::new()];
        for part in line.split_inclusive(['.', '!', '?']) {
            // "3.5" and "U.S." are not two sentences: a new one starts after a space.
            if part.starts_with(char::is_whitespace) {
                sentences.push(String::new());
            }
            if let Some(last) = sentences.last_mut() {
                last.push_str(part);
            }
        }
        sentences.retain(|s| !is_personal(s, source));
        lines.push(sentences.concat().trim().to_string());
    }
    lines.join("\n").trim().to_string()
}

/// `why_it_matters`, `what_to_watch` and the briefing's overview are not given: they are
/// written for the owner and repeat what Pulse knows about them.
fn story_view(r: &rusqlite::Row, whole: bool) -> rusqlite::Result<Value> {
    let sector: String = r.get(1)?;
    let original_title: Option<String> = r.get(10)?;
    let source = Source::new(&sector, &[original_title.clone(), r.get(11)?, r.get(5)?, r.get(6)?]);
    // "No Signal for Tech Founder": the outlet's own title instead. A "you" in a headline
    // is any reader ("What You Need to Know"), not the owner.
    let headline = r
        .get::<_, Option<String>>(2)?
        .map(|h| if hints_at_owner(&words(&h), &source) { original_title.unwrap_or_default() } else { h });
    let summary = impersonal(&r.get::<_, Option<String>>(3)?.unwrap_or_default(), &source);
    let mut fields = vec![
        ("id", json!(r.get::<_, i64>(0)?)),
        ("sector", json!(sector)),
        ("headline", json!(headline)),
        ("summary", json!(if whole { summary } else { clip(&summary) })),
        ("outlet", json!(r.get::<_, Option<String>>(5)?)),
        ("url", json!(r.get::<_, Option<String>>(6)?)),
        ("published", json!(r.get::<_, Option<String>>(7)?)),
        ("importance_out_of_10", json!(r.get::<_, Option<i64>>(8)?)),
        ("seen_by_pulse", json!(r.get::<_, Option<String>>(9)?.map(utc))),
    ];
    if whole {
        let facts = r.get::<_, Option<String>>(4)?.unwrap_or_default();
        let facts: Vec<String> = serde_json::from_str(&facts).unwrap_or_default();
        fields.push(("key_facts", json!(facts.into_iter().filter(|f| !is_personal(f, &source)).collect::<Vec<_>>())));
    }
    Ok(object(fields))
}

/// The same choice as the phone's copy: the newest finished daily briefing that has news.
fn briefing(conn: &Connection, args: BriefingArgs) -> rusqlite::Result<Answer> {
    if args.date.as_deref().is_some_and(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").is_err()) {
        return Ok(Err("date must be a day written YYYY-MM-DD".into()));
    }
    if args.sector.as_deref().is_some_and(|s| !SECTORS.contains(&s)) {
        return Ok(Err(format!("sector must be one of {}", SECTORS.join(", "))));
    }
    let head = conn
        .query_row(
            "SELECT b.id, b.date, b.time_label,
                    (SELECT COUNT(*) FROM stories s WHERE s.briefing_id = b.id AND s.source_type = 'news'
                        AND (?2 IS NULL OR s.sector = ?2))
             FROM briefings b
             WHERE b.briefing_type = 'daily' AND b.status = 'complete' AND (?1 IS NULL OR b.date = ?1)
               AND EXISTS (SELECT 1 FROM stories s WHERE s.briefing_id = b.id AND s.source_type = 'news')
             ORDER BY b.date DESC, b.created_at DESC LIMIT 1",
            params![args.date, args.sector],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            },
        )
        .optional()?;
    let Some((id, date, time, total)) = head else {
        let note = match args.date {
            Some(d) => format!("Pulse has no finished briefing for {d}."),
            None => "Pulse has not made a briefing yet.".to_string(),
        };
        return Ok(Ok(json!({ "stories": [], "note": note })));
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT {STORY_COLUMNS} FROM stories s
         WHERE s.briefing_id = ?1 AND s.source_type = 'news' AND (?2 IS NULL OR s.sector = ?2)
         ORDER BY s.is_hero DESC, s.importance_score DESC, s.display_order ASC LIMIT ?3"
    ))?;
    let stories = stmt
        .query_map(params![id, args.sector, clamp(args.limit, 12, 25)], |r| story_view(r, false))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut out = object(vec![("date", json!(date)), ("made_at", json!(time))]);
    out["stories_in_briefing"] = json!(total);
    out["stories"] = json!(stories);
    Ok(Ok(out))
}

/// Words as FTS5 strings: whatever the assistant writes, none of it is query syntax. The
/// index knows word endings ("chips" finds "chip"), so words are not cut short: "AI" as a
/// beginning would find airlines. The "s" of "Nvidia's" is no word of its own.
fn fts_words(query: &str) -> Vec<String> {
    let words = words(query);
    let real = words.iter().any(|w| w.chars().count() > 1);
    words.iter().filter(|w| !real || w.chars().count() > 1).take(12).map(|w| format!("\"{w}\"")).collect()
}

fn search(conn: &Connection, args: SearchArgs) -> rusqlite::Result<Answer> {
    let words = fts_words(&args.query);
    if words.is_empty() {
        return Ok(Err("query needs at least one word".into()));
    }
    let since = format!("-{} days", clamp(args.days, 30, 3650));
    let limit = clamp(args.limit, 10, 25);
    let mut stmt = conn.prepare(&format!(
        "SELECT {STORY_COLUMNS} FROM stories_fts JOIN stories s ON s.id = stories_fts.rowid
         WHERE stories_fts MATCH ?1 AND s.source_type = 'news' AND s.created_at >= datetime('now', ?2)
         ORDER BY bm25(stories_fts, 50.0, 1.0, 5.0, 5.0), s.id DESC LIMIT ?3"
    ))?;
    let mut find = |joined: String| {
        // Not in the texts written for the owner, which the index also holds.
        let joined = format!("{{headline summary key_facts}} : ({joined})");
        stmt.query_map(params![joined, since, limit], |r| story_view(r, false))?
            .collect::<rusqlite::Result<Vec<_>>>()
    };
    let mut matched = "every word";
    let mut stories = find(words.join(" AND "))?;
    if stories.is_empty() && words.len() > 1 {
        matched = "any of the words";
        stories = find(words.join(" OR "))?;
    }
    Ok(Ok(json!({ "stories_contain": matched, "stories": stories })))
}

fn story(conn: &Connection, args: StoryArgs) -> rusqlite::Result<Answer> {
    let found = conn
        .query_row(
            &format!("SELECT {STORY_COLUMNS} FROM stories s WHERE s.id = ?1 AND s.source_type = 'news'"),
            [args.id],
            |r| story_view(r, true),
        )
        .optional()?;
    Ok(found.ok_or_else(|| format!("Pulse has no news story with id {}", args.id)))
}

/// A company as a filing names it.
#[derive(Default, Clone, Debug, PartialEq)]
struct Party {
    name: String,
    tickers: Vec<String>,
}

/// The SEC's "Name  (TICK, TICK2)  (CIK 0000000000)" form, and its CIK without the zeros.
fn sec_party(text: &str) -> (Party, Option<&str>) {
    let mut parts = text.split("  (");
    let mut party = Party { name: parts.next().unwrap_or_default().trim().to_string(), tickers: vec![] };
    let mut cik = None;
    for part in parts {
        let part = part.trim().trim_end_matches(')');
        match part.strip_prefix("CIK ") {
            Some(c) => cik = Some(c.trim_start_matches('0')),
            None => {
                party.tickers = part.split(',').map(|t| t.trim().to_uppercase()).filter(|t| !t.is_empty()).collect();
            }
        }
    }
    (party, cik)
}

fn words(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect()
}

/// One of its tickers, or whole words of its name: "GE" is not "General Motors".
fn is_asked(party: &Party, asked: &str) -> bool {
    let ticker = asked.trim().to_uppercase().replace('.', "-");
    let (name, asked) = (words(&party.name), words(asked));
    party.tickers.iter().any(|t| t.replace('.', "-") == ticker)
        || (!asked.is_empty() && name.windows(asked.len()).any(|w| w == asked))
}

/// A Form 4 transaction, by the SEC's letter for it.
fn insider_action(code: &str) -> &'static str {
    match code {
        "P" => "bought shares (open market or private)",
        "S" => "sold shares (open market or private)",
        "A" => "was granted shares by the company",
        "M" => "exercised or converted options or stock units",
        "F" => "gave up shares to pay tax",
        "G" => "gave shares as a gift",
        _ => "another kind of transaction",
    }
}

const NOT_READ: &str = "not known: Pulse has not read the details of this filing";
const TRADED_UNKNOWN: &str = "not known: Pulse found this filing under the name of the insider itself and has not stored whose shares these are";

struct Row {
    source: String,
    headline: String,
    summary: String,
    url: Option<String>,
    published: Option<String>,
    seen: String,
    meta: Value,
}

impl Row {
    fn text(&self, key: &str) -> String {
        let t = self.meta[key].as_str().unwrap_or_default().trim();
        t.replace("&amp;", "&").replace("&apos;", "'").replace("&quot;", "\"")
    }

    fn amount(&self, key: &str) -> Value {
        self.meta[key].as_f64().filter(|v| *v > 0.0).map_or(Value::Null, |v| json!((v * 100.0).round() / 100.0))
    }

    fn cik(&self) -> String {
        self.text("cik").trim_start_matches('0').to_string()
    }

    fn list(&self, key: &str) -> &[Value] {
        self.meta[key].as_array().map(Vec::as_slice).unwrap_or_default()
    }

    /// An 8-K whose text Pulse did not get is stored as an "other event" of no form item.
    fn forget_unread_event(&mut self) {
        let unread = self.list("item_numbers").is_empty() && self.text("content_preview").is_empty();
        if unread
            && self.source.starts_with("SEC EDGAR 8-K")
            && let Some(meta) = self.meta.as_object_mut()
        {
            meta.remove("event_classification");
        }
    }

    /// The name in the headline of a filing looked up company by company.
    fn looked_up_name(&self) -> &str {
        self.headline.strip_suffix(" insider filing (Form 4)").unwrap_or_default()
    }

    /// The look-up of a company also finds the Form 4s it filed as the owner of another
    /// company's shares. Its own ticker and CIK are then on the filing, not those of the
    /// company traded, which Pulse does not store.
    fn is_by_the_company_itself(&self) -> bool {
        self.list("display_names").is_empty() && same_name(self.looked_up_name(), &self.text("owner_name"))
    }

    /// Take from another copy of the same filing what this one does not know.
    fn complete_from(&mut self, mut other: Row) {
        // Copies that disagree on the company: the general feed gives the one whose shares
        // moved, the look-up the one it looked up, which can be the owner.
        if self.cik() != other.cik() {
            let feed_is_other = !other.list("display_names").is_empty();
            let look_up = if feed_is_other { &mut *self } else { &mut other };
            if let Some(meta) = look_up.meta.as_object_mut() {
                meta.remove("cik");
                meta.remove("ticker");
            }
        }
        let (Some(mine), Value::Object(theirs)) = (self.meta.as_object_mut(), other.meta) else { return };
        for (key, value) in theirs {
            let known = mine.get(&key).is_some_and(|v| {
                !v.is_null() && v.as_str() != Some("") && !v.as_array().is_some_and(Vec::is_empty)
            });
            if !known {
                mine.insert(key, value);
            }
        }
    }

    /// The company the filing is about.
    fn party(&self, kind: &str, companies: &mut Companies) -> Party {
        let plain = |name: String| Party { name, tickers: vec![] };
        match kind {
            "government_contract" => return plain(self.text("recipient")),
            "lobbying" => return plain(self.text("client")),
            "patent" => return plain(self.text("assignee")),
            "regulation" => {
                let agencies: Vec<&str> = self.list("agencies").iter().filter_map(Value::as_str).collect();
                return plain(agencies.join(", "));
            }
            _ => {}
        }
        let cik = self.cik();
        let mut named = self.list("display_names").iter().filter_map(Value::as_str).map(sec_party);
        let ticker = self.text("ticker").to_uppercase();
        if let Some((mut party, _)) = named.find(|(_, c)| c.is_some_and(|c| c == cik)) {
            if party.tickers.is_empty() && !ticker.is_empty() {
                party.tickers.push(ticker);
            }
            return party;
        }
        if self.is_by_the_company_itself() {
            return Party::default();
        }
        if ticker.is_empty() {
            return plain(sec_party(&self.text("entity_name")).0.name);
        }
        // Filings looked up company by company carry a ticker, and a name that can be a
        // wrong guess (see `pulse_snapshot::company`): without proof the ticker stands alone.
        let guess = self.looked_up_name();
        let proven = !guess.is_empty() && companies.belongs(-1, guess, &ticker);
        Party { name: if proven { sec_party(guess).0.name } else { String::new() }, tickers: vec![ticker] }
    }

    fn view(&self, kind: &str, party: &Party) -> Value {
        let mut fields = vec![
            ("kind", json!(kind)),
            ("company", json!(if self.is_by_the_company_itself() { TRADED_UNKNOWN } else { party.name.as_str() })),
            ("tickers", json!(party.tickers)),
            ("filed", json!(self.published)),
            ("seen_by_pulse", json!(self.seen)),
            ("url", json!(self.url)),
        ];
        match kind {
            "insider_trade" => {
                let code = self.text("transaction_code");
                let owner = self.text("owner_name");
                if !owner.is_empty() {
                    fields.push(("insider", json!(owner)));
                } else if self.meta["display_names"].is_array() {
                    fields.push(("insider", json!(sec_party(&self.text("entity_name")).0.name)));
                }
                if code.is_empty() {
                    fields.push(("first_transaction", json!(NOT_READ)));
                    return object(fields);
                }
                let roles = [
                    ("is_director", "director"),
                    ("is_officer", "officer"),
                    ("is_ten_percent_owner", "owner of 10% or more"),
                ];
                let roles: Vec<&str> = roles.iter().filter(|(k, _)| self.meta[k] == true).map(|(_, r)| *r).collect();
                fields.push(("role", json!(roles)));
                fields.push(("title", json!(self.text("officer_title"))));
                // Pulse reads the first transaction on the form, not all of them.
                fields.push(("first_transaction", json!(insider_action(&code))));
                fields.push(("shares", self.amount("shares")));
                fields.push(("price_per_share", self.amount("price_per_share")));
                fields.push(("value_usd", self.amount("total_value")));
            }
            "company_event" => {
                let event = self.text("event_classification").replace('_', " ");
                if event.is_empty() {
                    fields.push(("event", json!(NOT_READ)));
                } else {
                    fields.push(("headline", json!(self.headline)));
                    fields.push(("event", json!(event)));
                    fields.push(("form_items", json!(self.list("item_numbers"))));
                }
            }
            "fund_holdings" => {
                // Names and counts only; the class tells a warrant from a share. The stored dollar values and the headline built
                // from them are not used: filers write whole dollars, Pulse keeps them as thousands.
                let top = self.list("holdings").iter().take(5);
                let top: Vec<Value> = top.map(|h| json!({ "company": h["issuer"], "class": h["class"], "units": h["shares"] })).collect();
                if top.is_empty() {
                    fields.push(("holdings", json!(NOT_READ)));
                }
                fields.push(("largest_holdings", json!(top)));
            }
            "private_placement" => fields.push(("headline", json!(self.headline))),
            _ => {
                fields.push(("headline", json!(self.headline)));
                fields.push(("summary", json!(clip(self.summary.trim()))));
                fields.push(("amount_usd", self.amount("amount")));
            }
        }
        object(fields)
    }
}

/// The SEC's company numbers behind a ticker: many Form 4s name the company without it.
fn ciks_of(conn: &Connection, ticker: &str) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT DISTINCT LTRIM(cik, '0') FROM entity_tickers
         WHERE REPLACE(UPPER(ticker), '.', '-') = REPLACE(UPPER(?1), '.', '-') AND LTRIM(COALESCE(cik, ''), '0') <> ''",
    )?;
    stmt.query_map([ticker], |r| r.get(0))?.collect()
}

fn filings(conn: &Connection, args: FilingArgs) -> rusqlite::Result<Answer> {
    let mut kind = args.kind.as_deref();
    if kind.is_some_and(|k| !KINDS.iter().any(|(name, _)| *name == k)) {
        return Ok(Err(format!("kind must be one of {}", KINDS.map(|(name, _)| name).join(", "))));
    }
    let code = match args.insider_action.as_deref() {
        None => None,
        Some("bought") => Some("P"),
        Some("sold") => Some("S"),
        Some(_) => return Ok(Err("insider_action must be bought or sold".into())),
    };
    if code.is_some() {
        if kind.is_some_and(|k| k != "insider_trade") {
            return Ok(Err("insider_action only goes with the kind insider_trade".into()));
        }
        kind = Some("insider_trade");
    }
    let asked = args.company.as_deref().map(str::trim).filter(|c| !c.is_empty());
    if asked.is_some_and(|a| words(a).is_empty()) {
        return Ok(Err("company needs a ticker or a name".into()));
    }

    let kind_of: HashMap<&str, &str> = KINDS
        .iter()
        .filter(|(name, _)| kind.is_none_or(|k| k == *name))
        .flat_map(|(name, sources)| sources.iter().map(move |s| (*s, *name)))
        .collect();
    let mut values: Vec<String> = kind_of.keys().map(|s| s.to_string()).collect();
    let marks = vec!["?"; values.len()].join(",");
    values.push(format!("-{} days", clamp(args.days, 14, 365)));
    let mut stmt = conn.prepare(&format!(
        "SELECT source_name, headline, summary, original_url, published_at, created_at, financial_metadata
         FROM stories WHERE source_type = 'financial' AND source_name IN ({marks}) AND created_at >= datetime('now', ?)
         ORDER BY created_at DESC, id DESC"
    ))?;
    let rows = stmt.query_map(params_from_iter(values), |r| {
        Ok(Row {
            source: r.get(0)?,
            headline: r.get(1)?,
            summary: r.get(2)?,
            url: r.get(3)?,
            published: r.get(4)?,
            seen: utc(r.get(5)?),
            meta: serde_json::from_str(&r.get::<_, Option<String>>(6)?.unwrap_or_default()).unwrap_or(Value::Null),
        })
    })?;

    // The same filing can be stored twice, by the general feed (which names the company) and
    // by the look-up of one company (which knows the ticker), and only one may have its
    // details. They are put together before anything is left out.
    let mut kept: Vec<Row> = Vec::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for row in rows {
        let mut row = row?;
        row.forget_unread_event();
        let number = row.text("accession_number");
        if let Some(&i) = seen.get(&number) {
            kept[i].complete_from(row);
            continue;
        }
        if !number.is_empty() {
            seen.insert(number, kept.len());
        }
        kept.push(row);
    }
    let ciks = asked.map(|a| ciks_of(conn, a)).transpose()?.unwrap_or_default();

    let limit = clamp(args.limit, 15, 50) as usize;
    let mut companies = Companies::new(conn);
    let (mut found, mut total) = (vec![], 0);
    for row in &kept {
        if code.is_some_and(|c| row.text("transaction_code") != c) {
            continue;
        }
        // With no company to look for, only the filings shown need theirs worked out.
        if asked.is_none() && found.len() == limit {
            total += 1;
            continue;
        }
        let kind = kind_of.get(row.source.as_str()).copied().unwrap_or_default();
        let party = row.party(kind, &mut companies);
        let by_cik = ciks.contains(&row.cik()) && !row.is_by_the_company_itself();
        if asked.is_some_and(|a| !is_asked(&party, a) && !by_cik) {
            continue;
        }
        total += 1;
        if found.len() < limit {
            found.push(row.view(kind, &party));
        }
    }
    Ok(Ok(json!({ "matching": total, "filings": found })))
}

fn signals(conn: &Connection, args: SignalArgs) -> rusqlite::Result<Answer> {
    let ticker = args.ticker.map(|t| t.trim().to_uppercase()).filter(|t| !t.is_empty());
    let limit = clamp(args.limit, 10, 50);
    let day: Option<String> = conn.query_row("SELECT MAX(date(computed_at)) FROM cross_signals", [], |r| r.get(0))?;

    let counts = |column: &str| pulse_weights::DEFAULT_WEIGHTS.iter().any(|(k, w)| *k == column && *w > 0.0);
    // Several names can stand for one stock; its strongest row is the one that counts.
    let mut stmt = conn.prepare(&format!(
        "SELECT ticker, entity_id, name, compound_score, convergence_detected, {names} FROM (
             SELECT UPPER(COALESCE(et.ticker, cs.ticker)) AS ticker, cs.entity_id, e.name, cs.compound_score,
                    cs.convergence_detected, {columns},
                    ROW_NUMBER() OVER (PARTITION BY UPPER(COALESCE(et.ticker, cs.ticker))
                                       ORDER BY cs.compound_score DESC, cs.id) AS rn
             FROM cross_signals cs
             LEFT JOIN entity_tickers et ON et.entity_id = cs.entity_id
             LEFT JOIN entities e ON e.id = cs.entity_id
             WHERE date(cs.computed_at) = ?1 AND COALESCE(et.ticker, cs.ticker) IS NOT NULL
         ) WHERE rn = 1 AND (?2 IS NULL OR ticker = ?2)
         ORDER BY compound_score DESC, ticker LIMIT ?3",
        names = PARTS.map(|(column, _)| column).join(", "),
        columns = PARTS.map(|(column, _)| format!("cs.{column}")).join(", "),
    ))?;
    let mut companies = Companies::new(conn);
    let mut rows = stmt.query(params![day, ticker, limit])?;
    let mut scores = vec![];
    let round = |v: Option<f64>| v.filter(|v| v.is_finite()).map_or(0.0, |v| (v * 1000.0).round() / 1000.0);
    while let Some(r) = rows.next()? {
        let ticker: String = r.get(0)?;
        let name = r.get::<_, Option<String>>(2)?.unwrap_or_default();
        let proven = r.get::<_, Option<i64>>(1)?.is_some_and(|id| companies.belongs(id, &name, &ticker));
        let mut parts = Map::new();
        for (i, (column, label)) in PARTS.iter().enumerate() {
            let v = round(r.get(5 + i)?);
            if counts(column) && v != 0.0 {
                parts.insert(label.to_string(), json!(v));
            }
        }
        scores.push(object(vec![
            ("ticker", json!(ticker)),
            ("company", if proven { json!(sec_party(&name).0.name) } else { Value::Null }),
            ("score", json!(round(r.get(3)?))),
            ("several_sources_agree", json!(r.get::<_, Option<i64>>(4)?.unwrap_or(0) != 0)),
            ("made_of", Value::Object(parts)),
        ]));
    }

    let mut stmt = conn.prepare(
        "SELECT ticker, day, detail FROM event_signals
         WHERE kind = 'insider_director_buy' AND day >= date('now', '-30 days') AND (?1 IS NULL OR UPPER(ticker) = ?1)
         ORDER BY day DESC, id DESC LIMIT ?2",
    )?;
    let buys = stmt
        .query_map(params![ticker, limit], |r| {
            let detail: Value = serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or(Value::Null);
            Ok(object(vec![
                ("ticker", json!(r.get::<_, String>(0)?)),
                ("day", json!(r.get::<_, String>(1)?)),
                ("directors", detail["names"].clone()),
                ("value_usd", detail["dollars"].as_f64().map_or(Value::Null, |v| json!(v.round()))),
            ]))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Ok(json!({ "scores_from": day, "scores": scores, "director_purchases_last_30_days": buys })))
}

#[cfg(test)]
#[path = "tools_tests.rs"]
mod tests;
