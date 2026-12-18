//! Plain-language explanation of a trade: why Pulse bought it, how much and
//! why that much, when it will sell, and how it is doing.
//!
//! Built only from what the trade stored when it was opened (`signal_profile`,
//! `entry_context`, `entry_trigger`) plus its status, so it costs nothing and
//! never invents a reason. Shown on the Mac's Signals page and in the phone
//! snapshot, which both call `explain`.

use std::collections::HashMap;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Signals that carry no weight in the entry score, so they are never given as a reason.
const ZERO_WEIGHT: [&str; 2] = ["institutional", "supply_chain"];
/// A signal counts as a reason from this strength (0 to 1).
const REASON_MIN: f64 = 0.3;
const MAX_HEADLINES: usize = 2;

/// Exit rules per kind of entry. The fetcher's `ExitRules` and `max_hold_days` are
/// the source of truth; a test there checks these match.
pub struct Rules {
    pub atr_mult: f64,
    pub hard_stop_pct: f64,
    pub fixed_stop_pct: f64,
    pub take_half: bool,
    pub max_hold_days: i64,
    pub decay_exit: bool,
}

pub fn rules_for(trigger: &str) -> Rules {
    match trigger {
        "insider_director_buy" => Rules {
            atr_mult: 6.0,
            hard_stop_pct: 30.0,
            fixed_stop_pct: 20.0,
            take_half: false,
            max_hold_days: 60,
            decay_exit: false,
        },
        "news_surprise" => Rules {
            atr_mult: 3.0,
            hard_stop_pct: 15.0,
            fixed_stop_pct: 10.0,
            take_half: true,
            max_hold_days: 5,
            decay_exit: false,
        },
        "insider_cluster" => Rules {
            atr_mult: 3.0,
            hard_stop_pct: 15.0,
            fixed_stop_pct: 10.0,
            take_half: true,
            max_hold_days: 20,
            decay_exit: false,
        },
        _ => Rules {
            atr_mult: 3.0,
            hard_stop_pct: 15.0,
            fixed_stop_pct: 10.0,
            take_half: true,
            max_hold_days: 60,
            decay_exit: true,
        },
    }
}

/// What the explanation is built from: one `paper_trades` row.
#[derive(Debug, Clone, Default)]
pub struct TradeFacts {
    pub id: i64,
    pub ticker: String,
    pub name: Option<String>,
    pub direction: String,
    pub entry_price: f64,
    pub entry_date: String,
    pub position_size: f64,
    pub status: String,
    pub exit_price: Option<f64>,
    pub exit_date: Option<String>,
    pub exit_reason: Option<String>,
    pub pnl_pct: Option<f64>,
    pub signal_profile: Option<String>,
    pub entry_context: Option<String>,
    pub entry_trigger: String,
    pub stop_price: Option<f64>,
    pub scale_in_count: i64,
    /// Half of the position has already been sold at the profit target.
    pub half_closed: bool,
    /// Closed trades: how many sales closed it. Above 1, `position_size` and `exit_price` are
    /// the whole trade's (money first put in, average sale price; `whole_trade`), not the
    /// last part's.
    pub exit_sales: u32,
    /// Open trades: the live return in % (the caller has the price). Closed trades use `pnl_pct`.
    pub current_pct: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Explanation {
    /// A few words: what kind of buy this was.
    pub headline: String,
    /// Why Pulse bought it.
    pub why: String,
    /// How much, and why that much.
    pub size: Option<String>,
    /// When Pulse will sell (open trades).
    pub plan: Option<String>,
    /// How it is doing, or how it ended.
    pub now: Option<String>,
}

fn dim_label(key: &str) -> Option<&'static str> {
    Some(match key {
        "insider" => "company insiders trading its stock",
        "news" => "a rise in news coverage and attention",
        "government" => "government contracts or filings",
        "search" => "more people searching for it",
        "patent" => "new patents",
        "political" => "politicians trading it",
        _ => return None,
    })
}

fn pct(v: f64) -> String {
    format!("{:.0}%", v * 100.0)
}

fn money(v: f64) -> String {
    let n = v.abs().round() as i64;
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    format!("${out}")
}

fn price(v: f64) -> String {
    format!("${v:.2}")
}

fn parse(s: &Option<String>) -> Value {
    s.as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or(Value::Null)
}

fn num(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64).filter(|x| x.is_finite())
}

/// The signals that drove a convergence entry, strongest first.
fn drivers(profile: &Value) -> Vec<(&'static str, f64)> {
    let mut all: Vec<(&'static str, f64)> = [
        "insider",
        "news",
        "government",
        "search",
        "patent",
        "political",
    ]
    .iter()
    .filter(|k| !ZERO_WEIGHT.contains(k))
    .filter_map(|k| {
        num(profile, k)
            .filter(|v| *v > 0.05)
            .map(|v| (dim_label(k).unwrap_or(k), v))
    })
    .collect();
    all.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let strong: Vec<_> = all
        .iter()
        .copied()
        .filter(|(_, v)| *v >= REASON_MIN)
        .collect();
    if strong.is_empty() {
        all.into_iter().take(2).collect()
    } else {
        strong
    }
}

fn headlines(f: &TradeFacts, profile: &Value) -> Vec<String> {
    profile
        .get("stories")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|s| {
                    let h = s
                        .get("headline")
                        .or_else(|| s.get("title"))
                        .and_then(Value::as_str)?;
                    // Wikipedia and filing notices read like noise; the rest are real headlines.
                    if h.contains("Wikipedia views") || h.contains("filed insider transaction") {
                        return None;
                    }
                    let source = s.get("source").and_then(Value::as_str);
                    if filing_of_another_company(h, source, &f.ticker, f.name.as_deref()) {
                        return None;
                    }
                    let h: String = h.chars().take(110).collect();
                    Some(match source {
                        Some(src) if !src.is_empty() => format!("“{h}” ({src})"),
                        _ => format!("“{h}”"),
                    })
                })
                .fold(Vec::<String>::new(), |mut seen, h| {
                    if !seen.contains(&h) {
                        seen.push(h);
                    }
                    seen
                })
                .into_iter()
                .take(MAX_HEADLINES)
                .collect()
        })
        .unwrap_or_default()
}

fn join_and(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
    }
}

/// Names of the directors behind a buy. The fetcher stores them as one
/// comma-joined string from SQLite's `GROUP_CONCAT` ("Crider Kimberly Anne,Caylor Mark A");
/// a list is read too. A piece that is only a suffix ("Jr.", "III") stays with the
/// name before it, repeats show once, and more than three are summed up as "N others".
fn director_names(v: Option<&Value>) -> Vec<String> {
    let pieces: Vec<String> = match v {
        Some(Value::String(s)) => s.split(',').map(String::from).collect(),
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(String::from).collect(),
        _ => Vec::new(),
    };
    let mut names: Vec<String> = Vec::new();
    for piece in pieces {
        let piece = calm_caps(&piece.split_whitespace().collect::<Vec<_>>().join(" "));
        if piece.is_empty() {
            continue;
        }
        let bare = piece.trim_end_matches('.').to_ascii_lowercase();
        if matches!(bare.as_str(), "jr" | "sr" | "ii" | "iii" | "iv") {
            if let Some(last) = names.last_mut() {
                last.push_str(&format!(", {piece}"));
            }
            continue;
        }
        if !names.iter().any(|n| n.eq_ignore_ascii_case(&piece)) {
            names.push(piece);
        }
    }
    if names.len() > 3 {
        let others = names.len() - 2;
        names.truncate(2);
        names.push(format!("{} others", count_word(others)));
    }
    names
}

/// SEC filings often give names in capitals ("HENSON MARY BETH"); write them as
/// "Henson Mary Beth". Roman numerals keep their capitals; mixed-case names stay as they are.
fn calm_caps(name: &str) -> String {
    if name.chars().any(char::is_lowercase) {
        return name.to_string();
    }
    name.split(' ')
        .map(|w| {
            if matches!(w.trim_end_matches(['.', ',']), "II" | "III" | "IV") {
                return w.to_string();
            }
            let mut c = w.chars();
            c.next().map(|f| f.to_string() + &c.as_str().to_lowercase()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn count_word(n: usize) -> String {
    match n {
        2 => "two".into(),
        3 => "three".into(),
        4 => "four".into(),
        5 => "five".into(),
        _ => n.to_string(),
    }
}

/// "Corteva, Inc.  (CTVA)" -> "Corteva, Inc.": drop the ticker suffix and extra spaces.
fn clean_name(name: Option<&str>) -> Option<String> {
    let name = name?;
    let base = name.split('(').next().unwrap_or(name);
    let out = base.split_whitespace().collect::<Vec<_>>().join(" ");
    (!out.is_empty()).then_some(out)
}

/// The tickers the SEC puts after a filer's name, two spaces before the bracket:
/// "Bakkt, Inc.  (BKKT, BKKT-WT)". `None` when the text has no such tag. Names the AI wrote
/// have one space ("Artificial Intelligence (AI)"), so an abbreviation is not read as a ticker.
fn filer_tickers(text: &str) -> Option<Vec<String>> {
    text.split("  (").skip(1).find_map(|rest| {
        let tickers: Vec<String> = rest.split_once(')')?.0.split(',').map(ticker_key).collect();
        tickers
            .iter()
            .all(|t| {
                (1..=10).contains(&t.len())
                    && t.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '-')
            })
            .then_some(tickers)
    })
}

/// Share classes are "BRK.B" at the broker and "BRK-B" at the SEC.
fn ticker_key(ticker: &str) -> String {
    ticker.trim().replace('.', "-")
}

/// The words that identify a company: lower case, without "The", "Inc.", "/DE" and the like.
fn name_words(name: &str) -> Vec<String> {
    let base = name.split(['(', '/']).next().unwrap_or(name).replace('.', "").to_lowercase();
    let mut words: Vec<String> = base
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect();
    if words.len() > 1 && words[0] == "the" {
        words.remove(0);
    }
    while words.len() > 1
        && matches!(
            words[words.len() - 1].as_str(),
            "inc" | "corp" | "corporation" | "co" | "company" | "ltd" | "limited" | "plc" | "llc" | "sa" | "nv" | "ag" | "se"
        )
    {
        words.pop();
    }
    words
}

/// `text` opens with the company's name ("Coinbase" and "Coinbase Global, Inc."). Only the
/// opening counts: "FB Bancorp" is not "Bancorp, Inc.".
fn opens_with_name(text: &str, name: &str) -> bool {
    let name = name_words(name);
    !name.is_empty() && name_words(text).starts_with(&name)
}

/// An SEC filing notice filed by a company other than the one traded. The filer's own ticker
/// tag decides; a notice without one must open with the company's name.
///
/// An insider report (Form 4) is filed by the insider: a person, or a company that holds the
/// stock, whose own ticker says nothing about the stock traded. Those are never judged, except
/// the "Acme Corp insider filing (Form 4)" notices, which name the company whose stock it is.
pub fn filing_of_another_company(headline: &str, source: Option<&str>, ticker: &str, name: Option<&str>) -> bool {
    if !source.is_some_and(|s| s.starts_with("SEC EDGAR")) {
        return false;
    }
    if matches!(source, Some("SEC EDGAR 4" | "SEC EDGAR 4/A")) && !headline.ends_with(" insider filing (Form 4)") {
        return false;
    }
    if let Some(tickers) = filer_tickers(headline) {
        return !tickers.contains(&ticker_key(ticker));
    }
    // "Material: Acme Corp reported material event": the filer comes after the grade.
    let filer = headline.split_once(": ").map_or(headline, |(_, rest)| rest);
    // A trade known only by its ticker ("AMD") has no name to compare with.
    name.is_some_and(|n| !n.eq_ignore_ascii_case(ticker) && !opens_with_name(filer, n))
}

/// Company names as the SEC files them, by ticker.
pub struct FiledNames(HashMap<String, String>);

impl FiledNames {
    /// One pass over the entities whose name carries a ticker tag; the latest one wins, as a
    /// ticker can pass to another company.
    pub fn load(conn: &Connection) -> rusqlite::Result<Self> {
        let mut stmt = conn.prepare("SELECT name FROM entities WHERE name LIKE '%  (%' ORDER BY id")?;
        let names = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut by_ticker = HashMap::new();
        for name in names {
            let name = name?;
            for ticker in filer_tickers(&name).unwrap_or_default() {
                by_ticker.insert(ticker, name.clone());
            }
        }
        Ok(Self(by_ticker))
    }

    /// The name to show for a trade. `linked` is the name of the entity the trade points at,
    /// which can be another company (a loose match gave TBBK to eight other banks) or a
    /// product. It is kept when it is the ticker's own company, as it is often the shorter
    /// everyday name; otherwise the filed name is used, and `None` when only a wrong one is left.
    pub fn company(&self, ticker: &str, linked: Option<String>) -> Option<String> {
        let key = ticker_key(ticker);
        let tagged = linked.as_deref().and_then(filer_tickers);
        if tagged.as_ref().is_some_and(|t| t.contains(&key)) {
            return linked;
        }
        match self.0.get(&key) {
            Some(filed) => linked
                .filter(|l| l.eq_ignore_ascii_case(ticker) || opens_with_name(filed, l))
                .or_else(|| Some(filed.clone())),
            None => linked.filter(|_| tagged.is_none()),
        }
    }
}

/// Shown for a position at the broker that has no trade of Pulse's behind it.
pub fn not_a_pulse_trade() -> Explanation {
    Explanation {
        headline: "Not opened by Pulse".into(),
        why: "This position is at Alpaca, but Pulse has no record of buying it, so there is no reason or exit plan on file for it.".into(),
        size: None,
        plan: None,
        now: None,
    }
}

fn is_short(f: &TradeFacts) -> bool {
    f.direction == "short"
}

fn why(f: &TradeFacts, profile: &Value, ctx: &Value) -> (String, String) {
    let who = clean_name(f.name.as_deref()).unwrap_or_else(|| f.ticker.clone());
    match profile.get("source").and_then(Value::as_str) {
        Some("manual") => {
            return (
                "Bought by you".into(),
                format!(
                    "You placed this {} yourself. Pulse did not pick it.",
                    if is_short(f) { "short sale" } else { "buy" }
                ),
            );
        }
        Some("reconciled") => {
            return (
                "Found at the broker".into(),
                "This position was already at Alpaca when Pulse checked, so it was added to the list. Pulse did not choose it, and the reasons Pulse uses are not recorded for it.".into(),
            );
        }
        _ => {}
    }
    let event = ctx.get("event").unwrap_or(&Value::Null);
    let mut text = match f.entry_trigger.as_str() {
        "insider_director_buy" => {
            let dollars = num(event, "dollars").map(money);
            let names = director_names(event.get("names"));
            let directors = num(event, "directors").unwrap_or(0.0).max(names.len() as f64) as usize;
            let who_bought = match names.len() {
                0 if directors >= 2 => {
                    let n = count_word(directors);
                    let mut c = n.chars();
                    let n = c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or(n.clone());
                    format!("{n} outside directors")
                }
                0 => "An outside director".to_string(),
                1 => format!("{}, a director", names[0]),
                _ => format!("{}, directors", join_and(&names)),
            };
            format!(
                "{who_bought} of {who}{} recently bought {} of its shares on the open market. Directors who are not executives or big owners rarely buy with their own money unless they expect the stock to rise, so Pulse follows them and holds on for a long time.",
                if names.is_empty() { "" } else { "," },
                dollars.map(|d| format!("about {d}")).unwrap_or_else(|| "a meaningful amount".into())
            )
        }
        "news_surprise" => {
            let h = event.get("headline").and_then(Value::as_str).map(|h| format!(" The headline behind it: “{}”.", h.chars().take(110).collect::<String>())).unwrap_or_default();
            format!(
                "The tone of today’s news about {who} was very different from its usual tone over the last 30 days. Pulse bet that the price would {} in the next few days.{h}",
                if is_short(f) { "fall" } else { "rise" }
            )
        }
        "insider_cluster" => format!("Several insiders at {who} bought around the same time, which Pulse treats as a sign they expect the stock to rise."),
        _ => {
            let d = drivers(profile);
            if d.is_empty() {
                format!("Pulse’s daily scan ranked {who} among the strongest names, but the individual signals were not saved for this older trade.")
            } else {
                let parts: Vec<String> = d.iter().map(|(l, v)| format!("{l} ({} strength)", pct(*v))).collect();
                let rank = match (num(ctx, "rank"), num(ctx, "candidates")) {
                    (Some(r), Some(c)) if c > 1.0 => format!(" It ranked #{} of {} stocks that qualified that day.", r as i64, c as i64),
                    _ => String::new(),
                };
                format!(
                    "Several separate kinds of evidence pointed at {who} at the same time: {}. When different signals agree, Pulse treats it as stronger than any one alone.{rank}",
                    join_and(&parts)
                )
            }
        }
    };
    let hl = headlines(f, profile);
    if !hl.is_empty() && f.entry_trigger != "news_surprise" {
        text.push_str(&format!(" Recent coverage: {}.", hl.join("; ")));
    }
    let headline = match f.entry_trigger.as_str() {
        "insider_director_buy" => "A director bought the stock",
        "news_surprise" => "News tone changed sharply",
        "insider_cluster" => "Several insiders bought",
        _ => "Several signals agreed",
    };
    (headline.to_string(), text)
}

fn size(f: &TradeFacts, ctx: &Value) -> Option<String> {
    let source = parse(&f.signal_profile).get("source").and_then(Value::as_str).map(String::from);
    if matches!(source.as_deref(), Some("manual" | "reconciled")) {
        return None;
    }
    if f.position_size <= 0.0 {
        return None;
    }
    let verb = if is_short(f) {
        "sold short"
    } else {
        "invested"
    };
    let mut s = format!("About {} {verb}", money(f.position_size));
    if let Some(q) = num(ctx, "qty").filter(|q| *q > 0.0) {
        s.push_str(&format!(
            " ({} share{})",
            q,
            if q == 1.0 { "" } else { "s" }
        ));
    }
    s.push('.');
    let sizing = ctx.get("sizing").unwrap_or(&Value::Null);
    if sizing.is_object() {
        s.push_str(" Pulse sizes each trade by how much the stock normally swings, so wilder stocks get less money");
    } else {
        s.push_str(" Pulse sizes each trade as a fixed share of the account");
    }
    let mut cuts = vec![];
    if num(sizing, "edge_mult").is_some_and(|m| m < 1.0) {
        cuts.push("it is a smaller bet because this kind of signal is less proven");
    }
    if !is_short(f) && num(ctx, "regime").is_some_and(|m| m < 1.0) {
        cuts.push(
            "it was cut in half because the S&P 500 was below its 50-day average, a weak market",
        );
    }
    if num(sizing, "dd_mult").is_some_and(|m| m < 1.0) {
        cuts.push("it was reduced because the account was in a drawdown");
    }
    if !cuts.is_empty() {
        s.push_str(&format!("; {}", cuts.join("; ")));
    }
    s.push('.');
    if f.scale_in_count > 0 {
        s.push_str(&format!(
            " Pulse added to it {} time{} as the signal stayed strong.",
            f.scale_in_count,
            if f.scale_in_count == 1 { "" } else { "s" }
        ));
    }
    Some(s)
}

fn plan(f: &TradeFacts, ctx: &Value) -> Option<String> {
    if f.status != "open" {
        return None;
    }
    let r = rules_for(&f.entry_trigger);
    let swing = num(ctx, "atr_pct").filter(|a| *a > 0.0);
    let short = is_short(f);
    let (move_word, extreme) = if short {
        ("rises", "lowest")
    } else {
        ("drops", "highest")
    };
    let mut s = String::new();
    match swing {
        Some(a) => s.push_str(&format!(
            "Pulse sells {} if the price {move_word} {:.0}% ({}× its normal daily swing of {:.1}%) from the {extreme} price since buying, or {:.0}% {} the {} price, whichever comes first.",
            if short { "(buys back)" } else { "everything" },
            a * r.atr_mult,
            r.atr_mult,
            a,
            r.hard_stop_pct,
            if short { "above" } else { "below" },
            if short { "sale" } else { "purchase" }
        )),
        None => s.push_str(&format!(
            "Pulse sells {} if the price moves {:.0}% against it from the {} price.",
            if short { "(buys back)" } else { "everything" },
            r.fixed_stop_pct,
            if short { "sale" } else { "purchase" }
        )),
    }
    if r.take_half {
        if f.half_closed {
            s.push_str(" Half of it has already been sold to lock in a gain.");
        } else {
            s.push_str(&format!(
                " It closes half the position once it is up at least 10% and the gain reaches {}× the stock’s normal daily swing.",
                r.atr_mult
            ));
        }
    }
    if r.decay_exit {
        s.push_str(
            " After 5 trading days it can also sell early if the signals behind the buy fade.",
        );
    }
    s.push_str(&format!(
        " It never holds longer than {} trading days.",
        r.max_hold_days
    ));
    if let Some(p) = f.stop_price.filter(|p| *p > 0.0) {
        s.push_str(&format!(
            " A safety order at the broker is set at {} right now.",
            price(p)
        ));
    }
    Some(s)
}

fn exit_words(reason: &str, short: bool) -> &'static str {
    if reason.starts_with("trailing_stop") && short {
        return "the price rose far enough from its low to trigger the trailing stop";
    }
    const KNOWN: [(&str, &str); 9] = [
        (
            "trailing_stop",
            "the price fell far enough from its high to trigger the trailing stop",
        ),
        ("hard_stop", "the loss limit was reached"),
        ("fixed_stop", "the loss limit was reached"),
        ("broker_stop", "the safety stop at the broker sold it"),
        ("signal_decay", "the signals behind the buy faded"),
        (
            "max_hold",
            "it reached the longest time Pulse holds this kind of trade",
        ),
        ("profit_target", "the profit target was reached"),
        (
            "closed_between_runs",
            "it was sold between Pulse’s own runs",
        ),
        ("reconcile", "it was missing at the broker"),
    ];
    KNOWN
        .iter()
        .find(|(p, _)| reason.starts_with(p))
        .map(|(_, t)| *t)
        .unwrap_or("the position was closed")
}

fn day(s: &str) -> &str {
    s.get(..10).unwrap_or(s)
}

fn now(f: &TradeFacts) -> Option<String> {
    if f.status == "open" {
        let p = f.current_pct.filter(|p| p.is_finite())?;
        let word = if p >= 0.0 { "up" } else { "down" };
        let verdict = if p >= 0.0 {
            "so the reasons are playing out so far"
        } else {
            "so it has not worked yet; the exit rules above limit the loss"
        };
        return Some(format!(
            "Bought on {} at {}. It is {word} {:.1}% since, {verdict}.",
            day(&f.entry_date),
            price(f.entry_price),
            p.abs()
        ));
    }
    let end = f
        .exit_date
        .as_deref()
        .map(day)
        .map(|d| format!(" on {d}"))
        .unwrap_or_default();
    let at = match f.exit_price {
        Some(p) if f.exit_sales > 1 => format!(
            ", {} in {} parts at an average of {}",
            if is_short(f) { "bought back" } else { "sold" },
            f.exit_sales,
            price(p)
        ),
        Some(p) => format!(" at {}", price(p)),
        None => String::new(),
    };
    let result = match f.pnl_pct.filter(|p| p.is_finite()) {
        Some(p) if p >= 0.0 => format!("It made {:.1}%.", p),
        Some(p) => format!("It lost {:.1}%.", p.abs()),
        None => String::new(),
    };
    let why = f
        .exit_reason
        .as_deref()
        .filter(|r| !r.starts_with("merged_into"))
        .map(|r| format!(" Why it ended: {}.", exit_words(r, is_short(f))))
        .unwrap_or_default();
    Some(
        format!(
            "Bought on {} at {}; closed{end}{at}. {result}{why}",
            day(&f.entry_date),
            price(f.entry_price)
        )
        .replace(" .", "."),
    )
}

pub fn explain(f: &TradeFacts) -> Explanation {
    let profile = parse(&f.signal_profile);
    let ctx = parse(&f.entry_context);
    let (headline, why) = why(f, &profile, &ctx);
    Explanation {
        headline,
        why,
        size: size(f, &ctx),
        plan: plan(f, &ctx),
        now: now(f),
    }
}

const COLUMNS: &str = "pt.id, pt.ticker, e.name, pt.direction, pt.entry_price, pt.entry_date, pt.position_size, pt.status,
    pt.exit_price, pt.exit_date, pt.exit_reason, pt.pnl_pct, pt.signal_profile, pt.entry_context, pt.entry_trigger,
    pt.broker_stop_price, COALESCE(pt.scale_in_count, 0), pt.half_closed_at IS NOT NULL";

fn row(r: &rusqlite::Row) -> rusqlite::Result<TradeFacts> {
    Ok(TradeFacts {
        id: r.get(0)?,
        ticker: r.get(1)?,
        name: r.get(2)?,
        direction: r.get(3)?,
        entry_price: r.get(4)?,
        entry_date: r.get(5)?,
        position_size: r.get(6)?,
        status: r.get(7)?,
        exit_price: r.get(8)?,
        exit_date: r.get(9)?,
        exit_reason: r.get(10)?,
        pnl_pct: r.get(11)?,
        signal_profile: r.get(12)?,
        entry_context: r.get(13)?,
        entry_trigger: r
            .get::<_, Option<String>>(14)?
            .unwrap_or_else(|| "convergence".into()),
        stop_price: r.get(15)?,
        scale_in_count: r.get(16)?,
        half_closed: r.get(17)?,
        current_pct: None,
        exit_sales: 0,
    })
}

fn name_companies(conn: &Connection, trades: &mut [TradeFacts]) -> rusqlite::Result<()> {
    if trades.is_empty() {
        return Ok(());
    }
    let filed = FiledNames::load(conn)?;
    for t in trades {
        t.name = filed.company(&t.ticker, t.name.take());
    }
    Ok(())
}

/// Open trades, newest first. The caller fills `current_pct` from live prices.
pub fn load_open(conn: &Connection) -> rusqlite::Result<Vec<TradeFacts>> {
    let sql = format!(
        "SELECT {COLUMNS} FROM paper_trades pt LEFT JOIN entities e ON e.id = pt.entity_id
         WHERE pt.status = 'open' ORDER BY pt.entry_date DESC, pt.id DESC"
    );
    let mut trades: Vec<TradeFacts> = conn.prepare(&sql)?.query_map([], row)?.collect::<rusqlite::Result<_>>()?;
    name_companies(conn, &mut trades)?;
    Ok(trades)
}

/// The `limit` most recently closed trades. Trades merged into another (scale-ins) are skipped.
pub fn load_closed(conn: &Connection, limit: usize) -> rusqlite::Result<Vec<TradeFacts>> {
    let sql = format!(
        "SELECT {COLUMNS} FROM paper_trades pt LEFT JOIN entities e ON e.id = pt.entity_id
         WHERE pt.status != 'open' AND pt.exit_date IS NOT NULL
           AND COALESCE(pt.exit_reason, '') NOT LIKE 'merged_into%'
         ORDER BY pt.exit_date DESC, pt.id DESC LIMIT ?1"
    );
    let mut trades: Vec<TradeFacts> = conn
        .prepare(&sql)?
        .query_map([limit as i64], row)?
        .collect::<rusqlite::Result<_>>()?;
    name_companies(conn, &mut trades)?;
    // A trade sold in parts kept only what was left after the earlier sales and the last
    // sale's price; tell the whole trade instead.
    for t in &mut trades {
        if let Some(w) = crate::whole_trade::whole_trade(conn, t.id) {
            t.position_size = w.invested;
            t.exit_price = Some(w.exit_price);
            t.exit_sales = w.sales;
        }
    }
    Ok(trades)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(trigger: &str, profile: &str, ctx: &str) -> TradeFacts {
        TradeFacts {
            id: 1,
            ticker: "ACME".into(),
            name: Some("Acme Corp".into()),
            direction: "long".into(),
            entry_price: 100.0,
            entry_date: "2026-10-01".into(),
            position_size: 2500.0,
            status: "open".into(),
            signal_profile: Some(profile.into()),
            entry_context: Some(ctx.into()),
            entry_trigger: trigger.into(),
            current_pct: Some(4.2),
            ..Default::default()
        }
    }

    #[test]
    fn convergence_names_the_signals_and_skips_zero_weight_ones() {
        let p = r#"{"insider":0.0,"institutional":0.9,"news":0.88,"search":0.5,"supply_chain":0.7,"government":0.1,
            "stories":[{"headline":"Acme wins big contract","source":"Reuters"},{"headline":"Acme Wikipedia views spike 40%","source":"Wikipedia"}]}"#;
        let e = explain(&facts(
            "convergence",
            p,
            r#"{"rank":2,"candidates":5,"atr_pct":4.0,"qty":25}"#,
        ));
        assert!(
            e.why
                .contains("a rise in news coverage and attention (88% strength)"),
            "{}",
            e.why
        );
        assert!(e
            .why
            .contains("more people searching for it (50% strength)"));
        assert!(
            !e.why.contains("institutional")
                && !e.why.contains("funds")
                && !e.why.contains("supplier")
        );
        assert!(!e.why.contains("government"), "weak signals are left out");
        assert!(e.why.contains("#2 of 5"));
        assert!(
            e.why.contains("“Acme wins big contract” (Reuters)") && !e.why.contains("Wikipedia")
        );
        assert_eq!(e.headline, "Several signals agreed");
    }

    #[test]
    fn older_trades_without_context_still_read_well() {
        let e = explain(&facts("convergence", r#"{"news":0.7}"#, ""));
        assert!(e.why.contains("news coverage"));
        assert!(e.size.unwrap().contains("$2,500 invested"));
        assert!(
            e.plan.unwrap().contains("moves 10% against it"),
            "no ATR means the fixed stop"
        );
    }

    #[test]
    fn nothing_saved_says_so_instead_of_inventing_a_reason() {
        let mut f = facts("convergence", "", "");
        f.signal_profile = None;
        let e = explain(&f);
        assert!(e.why.contains("not saved"));
    }

    #[test]
    fn director_buy_has_loose_exits_and_no_half_close() {
        let ctx = r#"{"atr_pct":3.0,"event":{"dollars":250000.0,"names":["Jane Roe"]},"qty":10}"#;
        let e = explain(&facts("insider_director_buy", "{}", ctx));
        assert!(
            e.why.contains("Jane Roe, a director of Acme Corp") && e.why.contains("$250,000"),
            "{}",
            e.why
        );
        let plan = e.plan.unwrap();
        assert!(
            plan.contains("18%") && plan.contains("30%") && plan.contains("60 trading days"),
            "{plan}"
        );
        assert!(!plan.contains("closes half") && !plan.contains("signals behind the buy fade"));
    }

    #[test]
    fn director_names_stored_as_comma_joined_text_are_named() {
        // What the fetcher really stores: one GROUP_CONCAT string, no space after the comma.
        let ctx = r#"{"event":{"directors":2,"dollars":60000.0,"names":"Crider Kimberly Anne,Caylor Mark A"}}"#;
        let e = explain(&facts("insider_director_buy", "{}", ctx));
        assert!(
            e.why.starts_with("Crider Kimberly Anne and Caylor Mark A, directors of Acme Corp"),
            "{}",
            e.why
        );
        let one = r#"{"event":{"directors":1,"dollars":25159.0,"names":"Grimmer Kurt"}}"#;
        let e = explain(&facts("insider_director_buy", "{}", one));
        assert!(e.why.starts_with("Grimmer Kurt, a director of Acme Corp, recently bought"), "{}", e.why);
    }

    #[test]
    fn director_names_keep_suffixes_drop_repeats_and_sum_up_long_lists() {
        let v = serde_json::json!("Doe John, Jr.,Roe Jane,  roe jane ,");
        assert_eq!(director_names(Some(&v)), vec!["Doe John, Jr.", "Roe Jane"]);
        let v = serde_json::json!("A A,B B,C C,D D,E E");
        assert_eq!(director_names(Some(&v)), vec!["A A", "B B", "three others"]);
        assert!(director_names(Some(&Value::Null)).is_empty());
        assert!(director_names(None).is_empty());
        let v = serde_json::json!("INGRAM ORRIN H II,McDonald Ann");
        assert_eq!(director_names(Some(&v)), vec!["Ingram Orrin H II", "McDonald Ann"]);
    }

    #[test]
    fn director_count_without_names_still_reads_right() {
        let ctx = r#"{"event":{"directors":2,"dollars":60000.0,"names":null}}"#;
        let e = explain(&facts("insider_director_buy", "{}", ctx));
        assert!(e.why.starts_with("Two outside directors of Acme Corp recently bought"), "{}", e.why);
    }

    #[test]
    fn short_news_trade_reads_as_a_bet_on_a_fall() {
        let mut f = facts(
            "news_surprise",
            "{}",
            r#"{"atr_pct":5.0,"event":{"headline":"Acme sued"},"sizing":{"edge_mult":0.5},"regime":0.5}"#,
        );
        f.direction = "short".into();
        let e = explain(&f);
        assert!(e.why.contains("fall") && e.why.contains("Acme sued"));
        let size = e.size.unwrap();
        assert!(size.contains("sold short") && size.contains("less proven"), "{size}");
        assert!(!size.contains("S&P 500"), "a falling market does not shrink a short: {size}");
        assert!(e.plan.unwrap().contains("rises 15%"));
    }

    #[test]
    fn manual_and_imported_trades_do_not_claim_a_signal() {
        let e = explain(&facts("convergence", r#"{"source":"manual"}"#, ""));
        assert!(e.why.contains("You placed") && e.size.is_none());
        let e = explain(&facts("convergence", r#"{"source":"reconciled"}"#, ""));
        assert!(e.why.contains("already at Alpaca"));
    }

    #[test]
    fn open_trade_says_how_it_is_doing_and_closed_says_how_it_ended() {
        let e = explain(&facts("convergence", r#"{"news":0.7}"#, ""));
        assert!(e.now.unwrap().contains("up 4.2%"));
        let mut f = facts("convergence", r#"{"news":0.7}"#, "");
        f.status = "stopped_out".into();
        f.exit_date = Some("2026-10-09 15:00:00".into());
        f.exit_price = Some(90.0);
        f.pnl_pct = Some(-10.0);
        f.exit_reason = Some("trailing_stop (x)".into());
        let e = explain(&f);
        let now = e.now.unwrap();
        assert!(
            now.contains(
                "closed on 2026-10-09 at $90.00. It lost 10.0%. Why it ended: the price fell"
            ),
            "{now}"
        );
        assert!(e.plan.is_none());
    }

    #[test]
    fn a_trade_sold_in_parts_is_told_whole_not_by_its_last_part() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE entities (id INTEGER PRIMARY KEY, name TEXT);
             CREATE TABLE paper_trades (id INTEGER PRIMARY KEY, entity_id INTEGER, ticker TEXT, direction TEXT,
                 entry_price REAL, entry_date TEXT, position_size REAL, status TEXT, exit_price REAL, exit_date TEXT,
                 exit_reason TEXT, pnl REAL, pnl_pct REAL, signal_profile TEXT, entry_context TEXT, entry_trigger TEXT,
                 broker_stop_price REAL, scale_in_count INTEGER, half_closed_at TEXT);
             CREATE TABLE trade_events (id INTEGER PRIMARY KEY AUTOINCREMENT, trade_id INTEGER, kind TEXT,
                 price REAL, qty REAL, detail TEXT);
             INSERT INTO paper_trades VALUES (65, NULL, 'ACN', 'long', 185.382179, '2026-10-08', 116.99053282446981,
                 'stopped_out', 239.754, '2026-11-17 11:00:06', 'broker_stop', 2142.0843474742424, 22.54092451980171,
                 '{\"news\":0.7}', NULL, 'convergence', NULL, 0, '2026-10-12');
             INSERT INTO trade_events (trade_id, kind, price, qty) VALUES
                 (65, 'half_close', 213.349243, 25.631077558), (65, 'stop_sale', 241.02, 25.0),
                 (65, 'close', 239.754, 0.631077558);",
        )
        .unwrap();
        let t = load_closed(&conn, 10).unwrap().remove(0);
        assert!(
            (t.position_size - 9503.1).abs() < 0.1,
            "{}",
            t.position_size
        );
        assert_eq!(t.exit_sales, 3);
        let e = explain(&t);
        let size = e.size.unwrap();
        assert!(
            size.starts_with("About $9,503 invested"),
            "not the $117 left at the end: {size}"
        );
        let now = e.now.unwrap();
        assert!(
            now.contains(
                "closed on 2026-11-17, sold in 3 parts at an average of $227.17. It made 22.5%."
            ),
            "{now}"
        );
    }

    #[test]
    fn names_lose_the_ticker_suffix_and_repeated_headlines_show_once() {
        assert_eq!(
            clean_name(Some("Corteva, Inc.  (CTVA)")).as_deref(),
            Some("Corteva, Inc.")
        );
        assert_eq!(clean_name(Some("  ")), None);
        let p = r#"{"news":0.9,"stories":[{"headline":"Same","source":"X"},{"headline":"Same","source":"X"},{"headline":"Other","source":"Y"}]}"#;
        let e = explain(&facts("convergence", p, ""));
        assert!(e.why.contains("“Same” (X); “Other” (Y)"), "{}", e.why);
    }

    fn filed(names: &[&str]) -> FiledNames {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE entities (id INTEGER PRIMARY KEY, name TEXT)").unwrap();
        for n in names {
            conn.execute("INSERT INTO entities (name) VALUES (?1)", [n]).unwrap();
        }
        FiledNames::load(&conn).unwrap()
    }

    #[test]
    fn a_trade_linked_to_another_bank_is_told_with_its_own_company() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE entities (id INTEGER PRIMARY KEY, name TEXT);
             CREATE TABLE paper_trades (id INTEGER PRIMARY KEY, entity_id INTEGER, ticker TEXT, direction TEXT,
                 entry_price REAL, entry_date TEXT, position_size REAL, status TEXT, exit_price REAL, exit_date TEXT,
                 exit_reason TEXT, pnl REAL, pnl_pct REAL, signal_profile TEXT, entry_context TEXT, entry_trigger TEXT,
                 broker_stop_price REAL, scale_in_count INTEGER, half_closed_at TEXT);
             INSERT INTO entities VALUES (1, '1864 Bancorp, Inc.'), (2, 'FB Bancorp, Inc. /MD/  (FBLA)'),
                 (3, 'Bancorp, Inc.  (TBBK)  (CIK 0001295401)');
             INSERT INTO paper_trades VALUES (122, 1, 'TBBK', 'long', 49.7, '2026-11-10', 596.46, 'open', NULL, NULL,
                 NULL, NULL, NULL,
                 '{\"stories\":[{\"headline\":\"Material: FB Bancorp, Inc. /MD/  (FBLA) reported material event\",\"source\":\"SEC EDGAR 8-K\"}]}',
                 '{\"event\":{\"directors\":1,\"dollars\":47495.0,\"names\":\"Mudick Stephanie B\"}}',
                 'insider_director_buy', NULL, 0, NULL);
             INSERT INTO paper_trades SELECT 123, entity_id, ticker, direction, entry_price, entry_date, position_size,
                 'closed', 50.0, '2026-11-20', 'manual', 1.0, 0.6, signal_profile, entry_context, entry_trigger,
                 NULL, 0, NULL FROM paper_trades;",
        )
        .unwrap();
        for t in [load_open(&conn).unwrap().remove(0), load_closed(&conn, 5).unwrap().remove(0)] {
            let why = explain(&t).why;
            assert!(why.starts_with("Mudick Stephanie B, a director of Bancorp, Inc., recently bought"), "{why}");
            assert!(!why.contains("1864") && !why.contains("FB Bancorp") && !why.contains("Recent coverage"), "{why}");
        }
    }

    #[test]
    fn the_linked_name_is_kept_only_when_it_is_the_tickers_company() {
        let f = filed(&[
            "Coinbase Global, Inc.  (COIN)",
            "Dell Technologies Inc.  (DELL)",
            "ADVANCED MICRO DEVICES INC  (AMD)",
            "Old Owner Corp  (NEWCO)",
            "Newco Ltd  (NEWCO)  (CIK 0000000001)",
            "BERKSHIRE HATHAWAY INC  (BRK-A, BRK-B)",
            "Artificial Intelligence (AI)",
        ]);
        let name = |t: &str, linked: &str| f.company(t, (!linked.is_empty()).then(|| linked.to_string())).unwrap_or_default();
        assert_eq!(name("COIN", "Coinbase"), "Coinbase", "the everyday name stays");
        assert_eq!(name("AMD", "AMD"), "AMD");
        assert_eq!(name("BKKT", "Bakkt, Inc.  (BKKT, BKKT-WT)"), "Bakkt, Inc.  (BKKT, BKKT-WT)");
        assert_eq!(name("MRK", "Merck"), "Merck", "no filed name to check against");
        assert_eq!(name("DELL", "Dell XPS 14"), "Dell Technologies Inc.  (DELL)", "a product is not the company");
        assert_eq!(name("COIN", ""), "Coinbase Global, Inc.  (COIN)");
        assert!(name("NEWCO", "Old Owner Corp").starts_with("Newco Ltd"), "the latest filer holds the ticker");
        assert!(name("BRK.B", "").starts_with("BERKSHIRE"));
        assert_eq!(name("AI", ""), "", "an abbreviation is not a ticker");
        assert_eq!(name("TBBK", "FB Bancorp, Inc. /MD/  (FBLA)"), "", "only a wrong name: the ticker is shown");
    }

    #[test]
    fn only_filings_of_another_company_are_left_out() {
        let other = |h: &str, src: &str| filing_of_another_company(h, Some(src), "TBBK", Some("Bancorp, Inc.  (TBBK)"));
        assert!(other("Material: FB Bancorp, Inc. /MD/  (FBLA) reported material event", "SEC EDGAR 8-K"));
        assert!(other("1864 Bancorp, Inc. files private placement offering (Form D)", "SEC EDGAR D"));
        assert!(!other("Material: Bancorp, Inc.  (TBBK) reported material event", "SEC EDGAR 8-K"));
        assert!(!other("Significant: Bancorp, Inc.  (TBBK) made Regulation FD disclosure (Items: 7.01, 9.01)", "SEC EDGAR 8-K"));
        assert!(!other("Bancorp, Inc. files private placement offering (Form D)", "SEC EDGAR D"));
        assert!(!other("FB Bancorp (FBLA) to merge with a rival", "Reuters"), "news is never filtered");
        assert!(!filing_of_another_company("Acme files private placement offering (Form D)", Some("SEC EDGAR D"), "TBBK", None));
    }

    #[test]
    fn insider_reports_are_not_judged_by_who_filed_them() {
        let other = |h: &str, src: &str| filing_of_another_company(h, Some(src), "SYM", Some("Symbotic Inc.  (SYM)"));
        assert!(!other("KRASNOW TODD filed insider transaction report (Form 4)", "SEC EDGAR 4"));
        assert!(!other("KRASNOW TODD filed 4/A with SEC", "SEC EDGAR 4/A"));
        assert!(!other("KRASNOW TODD insider sold $1.2M of stock (20000 shares)", "SEC EDGAR 4"));
        assert!(
            !other("Walmart Inc.  (WMT) filed insider transaction report (Form 4)", "SEC EDGAR 4"),
            "a company can be the insider"
        );
        // These name the company whose stock it is, so they can be judged.
        assert!(!other("Symbotic Inc. insider filing (Form 4)", "SEC EDGAR 4"));
        assert!(other("FB Bancorp, Inc. insider filing (Form 4)", "SEC EDGAR 4"));
        let amd = "ADVANCED MICRO DEVICES INC insider filing (Form 4)";
        assert!(!filing_of_another_company(amd, Some("SEC EDGAR 4"), "AMD", Some("AMD")), "only the ticker is known");
    }

    #[test]
    fn money_has_thousands_separators() {
        assert_eq!(money(1234567.4), "$1,234,567");
        assert_eq!(money(950.0), "$950");
    }
}
