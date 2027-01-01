//! Plain-language explanation of a trade: why Pulse bought it, how much and
//! why that much, when it will sell, and how it is doing.
//!
//! Built only from what the trade stored when it was opened (`signal_profile`,
//! `entry_context`, `entry_trigger`) plus its status, so it costs nothing and
//! never invents a reason. Shown on the Mac's Signals page and in the phone
//! snapshot, which both call `explain`.

use crate::company;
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
    /// Nothing proves that the linked entity is the company behind `ticker` (`company`), so
    /// neither its name nor the news linked through it is used.
    pub entity_unproven: bool,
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
    /// The live safety order at the broker, if there is one.
    pub stop_price: Option<f64>,
    /// Best price since the trade was opened: the highest for a long, the lowest for a short.
    pub high_water_mark: Option<f64>,
    pub scale_in_count: i64,
    /// Half of the position has already been closed at the profit target.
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
    /// A few words: what kind of trade this was.
    pub headline: String,
    /// Why Pulse bought it, or sold it short.
    pub why: String,
    /// How much, and why that much.
    pub size: Option<String>,
    /// When Pulse will sell, or buy a short back (open trades).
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

/// The trade's news, without filings of another company (a wrong link in `entity_tickers`).
fn headlines(profile: &Value, ticker: &str) -> Vec<String> {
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
                    if source.is_some_and(|src| src.starts_with("SEC EDGAR"))
                        && company::names_another_ticker(h, ticker)
                    {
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

/// Shown for a position at the broker that has no trade of Pulse's behind it.
pub fn not_a_pulse_trade() -> Explanation {
    Explanation {
        headline: "Not opened by Pulse".into(),
        why: "This position is at Alpaca, but Pulse has no record of opening it, so there is no reason or exit plan on file for it.".into(),
        size: None,
        plan: None,
        now: None,
    }
}

fn is_short(f: &TradeFacts) -> bool {
    f.direction == "short"
}

fn why(f: &TradeFacts, profile: &Value, ctx: &Value) -> (String, String) {
    let who = clean_name(f.name.as_deref())
        .filter(|_| !f.entity_unproven)
        .unwrap_or_else(|| f.ticker.clone());
    match profile.get("source").and_then(Value::as_str) {
        Some("manual") => {
            return (
                if is_short(f) { "Sold short by you" } else { "Bought by you" }.into(),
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
            let h = event.get("headline").and_then(Value::as_str).filter(|_| !f.entity_unproven).map(|h| format!(" The headline behind it: “{}”.", h.chars().take(110).collect::<String>())).unwrap_or_default();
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
    let hl = if f.entity_unproven { vec![] } else { headlines(profile, &f.ticker) };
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

/// Whether the broker's safety order is reached before the exits the plan puts in words. It can
/// be: it is never loosened, so one placed when the calculated stop was tighter (no daily swing
/// known yet, or a smaller one) stays there. Compared with the levels as the plan quotes them
/// (the swing at the buy), because those are the numbers the reader has. Half a percent either
/// way is the same level (the plan rounds its percentages; `broker-stop.ts` allows the same).
fn broker_sells_first(f: &TradeFacts, r: &Rules, swing: Option<f64>, stop: f64) -> bool {
    let entry = f.entry_price;
    if !entry.is_finite() || entry <= 0.0 {
        return false;
    }
    let short = is_short(f);
    // The price `pct` percent against the trade from `from`.
    let against = |from: f64, pct: f64| from * (1.0 + if short { pct } else { -pct } / 100.0);
    let nearest = match swing {
        Some(a) => {
            let best = f.high_water_mark.filter(|h| h.is_finite() && *h > 0.0).unwrap_or(entry);
            let (trail, hard) = (a * r.atr_mult, against(entry, r.hard_stop_pct));
            if short {
                against(best.min(entry), trail).min(hard)
            } else {
                against(best.max(entry), trail).max(hard)
            }
        }
        None => against(entry, r.fixed_stop_pct),
    };
    let margin = nearest * 0.005;
    if short { stop < nearest - margin } else { stop > nearest + margin }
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
    let (exits, opening, level) = if short {
        ("buys everything back", "since the short sale", "sale")
    } else {
        ("sells everything", "since buying", "purchase")
    };
    let stop = f.stop_price.filter(|p| p.is_finite() && *p > 0.0);
    let broker_first = stop.filter(|p| broker_sells_first(f, &r, swing, *p));
    let mut s = String::new();
    if let Some(p) = broker_first {
        s.push_str(&format!(
            "First in line right now is a safety order at the broker: it {} if the price {move_word} to {}. Behind it, ",
            if short { "buys back" } else { "sells" },
            price(p)
        ));
    }
    match swing {
        Some(a) => s.push_str(&format!(
            "Pulse {exits} if the price {move_word} {:.0}% ({}× its normal daily swing of {:.1}%) from the {extreme} price {opening}, or {:.0}% {} the {level} price, whichever comes first.",
            a * r.atr_mult,
            r.atr_mult,
            a,
            r.hard_stop_pct,
            if short { "above" } else { "below" }
        )),
        None => s.push_str(&format!(
            "Pulse {exits} if the price moves {:.0}% against it from the {level} price.",
            r.fixed_stop_pct
        )),
    }
    if r.take_half {
        if f.half_closed {
            s.push_str(if short {
                " Half of it has already been bought back to lock in a gain."
            } else {
                " Half of it has already been sold to lock in a gain."
            });
        } else {
            s.push_str(&format!(
                " It closes half the position once it is up at least 10% and the gain reaches {}× the stock’s normal daily swing.",
                r.atr_mult
            ));
        }
    }
    if r.decay_exit {
        s.push_str(if short {
            " After 5 trading days it can also buy back early if the signals behind the short sale fade."
        } else {
            " After 5 trading days it can also sell early if the signals behind the buy fade."
        });
    }
    s.push_str(&format!(
        " It never holds longer than {} trading days.",
        r.max_hold_days
    ));
    if let Some(p) = stop.filter(|_| broker_first.is_none()) {
        s.push_str(&format!(
            " A safety order at the broker is set at {} right now.",
            price(p)
        ));
    }
    Some(s)
}

fn exit_words(reason: &str, short: bool) -> &'static str {
    /// The reasons that read differently for a short, which ends with a purchase.
    const SHORT: [(&str, &str); 4] = [
        (
            "trailing_stop",
            "the price rose far enough from its low to trigger the trailing stop",
        ),
        ("broker_stop", "the safety stop at the broker bought it back"),
        ("signal_decay", "the signals behind the short sale faded"),
        (
            "closed_between_runs",
            "it was bought back between Pulse’s own runs",
        ),
    ];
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
    SHORT
        .iter()
        .filter(|_| short)
        .chain(&KNOWN)
        .find(|(p, _)| reason.starts_with(p))
        .map(|(_, t)| *t)
        .unwrap_or("the position was closed")
}

fn day(s: &str) -> &str {
    s.get(..10).unwrap_or(s)
}

fn now(f: &TradeFacts) -> Option<String> {
    let short = is_short(f);
    let opened = if short { "Sold short" } else { "Bought" };
    if f.status == "open" {
        let p = f.current_pct.filter(|p| p.is_finite())?;
        let word = if p >= 0.0 { "up" } else { "down" };
        let verdict = if p >= 0.0 {
            "so the reasons are playing out so far"
        } else {
            "so it has not worked yet; the exit rules above limit the loss"
        };
        return Some(format!(
            "{opened} on {} at {}. {} {word} {:.1}% since, {verdict}.",
            day(&f.entry_date),
            price(f.entry_price),
            // A short is up when its price is down, so say that it is the trade that is up.
            if short { "The trade is" } else { "It is" },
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
            if short { "bought back" } else { "sold" },
            f.exit_sales,
            price(p)
        ),
        Some(p) => format!(" at {}", price(p)),
        None => String::new(),
    };
    // In parts, `at` already says that it was bought back; without a price nothing shows it was.
    let closed = if short && f.exit_price.is_some() && f.exit_sales <= 1 {
        "bought back"
    } else {
        "closed"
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
        .map(|r| format!(" Why it ended: {}.", exit_words(r, short)))
        .unwrap_or_default();
    Some(
        format!(
            "{opened} on {} at {}; {closed}{end}{at}. {result}{why}",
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
    CASE WHEN pt.stop_order_id IS NOT NULL THEN pt.broker_stop_price END, COALESCE(pt.scale_in_count, 0),
    pt.half_closed_at IS NOT NULL, pt.entity_id, pt.high_water_mark";

fn row(r: &rusqlite::Row) -> rusqlite::Result<(TradeFacts, Option<i64>)> {
    let facts = TradeFacts {
        id: r.get(0)?,
        ticker: r.get(1)?,
        name: r.get(2)?,
        entity_unproven: false,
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
        high_water_mark: r.get(19)?,
        scale_in_count: r.get(16)?,
        half_closed: r.get(17)?,
        current_pct: None,
        exit_sales: 0,
    };
    Ok((facts, r.get(18)?))
}

/// Runs a query of `COLUMNS` and marks the trades whose linked entity is not proven to be
/// the company behind their ticker.
fn load(conn: &Connection, sql: &str, args: impl rusqlite::Params) -> rusqlite::Result<Vec<TradeFacts>> {
    let rows: Vec<(TradeFacts, Option<i64>)> =
        conn.prepare(sql)?.query_map(args, row)?.collect::<rusqlite::Result<_>>()?;
    let mut companies = company::Companies::new(conn);
    Ok(rows
        .into_iter()
        .map(|(mut t, entity)| {
            let proven = entity
                .zip(t.name.as_deref())
                .is_some_and(|(id, name)| companies.belongs(id, name, &t.ticker));
            t.entity_unproven = !proven;
            t
        })
        .collect())
}

/// Open trades, newest first. The caller fills `current_pct` from live prices.
pub fn load_open(conn: &Connection) -> rusqlite::Result<Vec<TradeFacts>> {
    let sql = format!(
        "SELECT {COLUMNS} FROM paper_trades pt LEFT JOIN entities e ON e.id = pt.entity_id
         WHERE pt.status = 'open' ORDER BY pt.entry_date DESC, pt.id DESC"
    );
    load(conn, &sql, [])
}

/// The `limit` most recently closed trades. Trades merged into another (scale-ins) are skipped.
pub fn load_closed(conn: &Connection, limit: usize) -> rusqlite::Result<Vec<TradeFacts>> {
    let sql = format!(
        "SELECT {COLUMNS} FROM paper_trades pt LEFT JOIN entities e ON e.id = pt.entity_id
         WHERE pt.status != 'open' AND pt.exit_date IS NOT NULL
           AND COALESCE(pt.exit_reason, '') NOT LIKE 'merged_into%'
         ORDER BY pt.exit_date DESC, pt.id DESC LIMIT ?1"
    );
    let mut trades = load(conn, &sql, [limit as i64])?;
    tell_whole_trades(conn, &mut trades);
    Ok(trades)
}

/// One trade by id, open or closed.
pub fn load_one(conn: &Connection, id: i64) -> rusqlite::Result<Option<TradeFacts>> {
    let sql = format!(
        "SELECT {COLUMNS} FROM paper_trades pt LEFT JOIN entities e ON e.id = pt.entity_id
         WHERE pt.id = ?1"
    );
    let mut trades = load(conn, &sql, [id])?;
    if trades.first().is_some_and(|t| t.status != "open") {
        tell_whole_trades(conn, &mut trades);
    }
    Ok(trades.pop())
}

/// A trade sold in parts kept only what was left after the earlier sales and the last
/// sale's price; tell the whole trade instead. For closed trades.
fn tell_whole_trades(conn: &Connection, trades: &mut [TradeFacts]) {
    for t in trades {
        if let Some(w) = crate::whole_trade::whole_trade(conn, t.id) {
            t.position_size = w.invested;
            t.exit_price = Some(w.exit_price);
            t.exit_sales = w.sales;
        }
    }
}

/// What opened a trade that did not come from the convergence score (`event_signals.rs` in the
/// fetcher), in the words of its explanation and without the news that was on file at the time,
/// which did not open it. `None` for a convergence trade and for one Pulse did not open.
pub fn event_reason(f: &TradeFacts) -> Option<String> {
    if f.entry_trigger == "convergence" || source_of(f).is_some() {
        return None;
    }
    let (_, text) = why(f, &Value::Null, &parse(&f.entry_context));
    Some(text)
}

/// `manual` or `reconciled` for a trade that Pulse did not open itself.
pub fn source_of(f: &TradeFacts) -> Option<&'static str> {
    match parse(&f.signal_profile).get("source").and_then(Value::as_str) {
        Some("manual") => Some("manual"),
        Some("reconciled") => Some("reconciled"),
        _ => None,
    }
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

    /// The plan of an open trade bought (or sold short) at `entry`, with its best price since
    /// and the broker's stop.
    fn plan_with_stop(trigger: &str, atr_pct: Option<f64>, short: bool, entry: f64, best: f64, stop: f64) -> String {
        let ctx = atr_pct.map_or(String::new(), |a| format!(r#"{{"atr_pct":{a}}}"#));
        let mut f = facts(trigger, "{}", &ctx);
        if short {
            f.direction = "short".into();
        }
        f.entry_price = entry;
        f.high_water_mark = Some(best);
        f.stop_price = Some(stop);
        explain(&f).plan.unwrap()
    }

    const FIRST: &str = "First in line right now is a safety order at the broker";

    #[test]
    fn a_safety_order_closer_than_the_calculated_exits_is_named_first() {
        // 6 x 6.75% from the high and 30% below the buy are both under $24.72.
        let plan = plan_with_stop("insider_director_buy", Some(6.75), false, 30.91, 35.445, 24.72);
        assert!(
            plan.starts_with(&format!("{FIRST}: it sells if the price drops to $24.72. Behind it, Pulse sells everything if")),
            "{plan}"
        );
        assert_eq!(plan.matches("safety order").count(), 1, "said once: {plan}");
        // Raised above the hard stop by a run-up, still under the buy price.
        let plan = plan_with_stop("insider_director_buy", Some(5.97), false, 155.91, 208.8, 139.94);
        assert!(plan.starts_with(FIRST), "{plan}");
        // No daily swing known at the buy: the fixed stop is the one to compare with.
        let plan = plan_with_stop("convergence", None, false, 100.0, 120.0, 105.0);
        assert!(plan.starts_with(FIRST), "{plan}");
    }

    #[test]
    fn a_safety_order_at_or_behind_the_calculated_exits_is_not_called_first() {
        for (trigger, atr, entry, best, stop) in [
            // On the 30% limit.
            ("insider_director_buy", Some(10.41), 11.9, 13.69, 8.33),
            // The 6 x 1.77% trail is the closer exit.
            ("insider_director_buy", Some(1.77), 46.02, 46.02, 36.81),
            // The trail counts from the high ($170); from the buy it would be $85.
            ("convergence", Some(5.0), 100.0, 200.0, 150.0),
            // On the fixed stop.
            ("convergence", None, 100.0, 100.0, 90.0),
        ] {
            let plan = plan_with_stop(trigger, atr, false, entry, best, stop);
            assert!(plan.starts_with("Pulse sells everything"), "{plan}");
            assert!(plan.ends_with(&format!("A safety order at the broker is set at {} right now.", price(stop))), "{plan}");
        }
    }

    #[test]
    fn a_shorts_safety_order_is_compared_from_above() {
        // Calculated: 15% above the low of $80 = $92, closer than 15% above the sale.
        let plan = plan_with_stop("news_surprise", Some(5.0), true, 100.0, 80.0, 88.0);
        assert!(
            plan.starts_with(&format!("{FIRST}: it buys back if the price rises to $88.00. Behind it, Pulse buys everything back if")),
            "{plan}"
        );
        for stop in [92.0, 100.0] {
            let plan = plan_with_stop("news_surprise", Some(5.0), true, 100.0, 80.0, stop);
            assert!(!plan.contains(FIRST), "{plan}");
        }
    }

    #[test]
    fn a_safety_order_that_is_gone_is_not_mentioned() {
        let conn = Connection::open_in_memory().unwrap();
        // The trader clears only the order's id when the broker no longer has it.
        conn.execute_batch(
            "CREATE TABLE entities (id INTEGER PRIMARY KEY, name TEXT);
             CREATE TABLE paper_trades (id INTEGER PRIMARY KEY, entity_id INTEGER, ticker TEXT, direction TEXT DEFAULT 'long',
                 entry_price REAL DEFAULT 100, entry_date TEXT DEFAULT '2026-12-01', position_size REAL DEFAULT 1000,
                 status TEXT DEFAULT 'open', exit_price REAL, exit_date TEXT, exit_reason TEXT, pnl_pct REAL,
                 signal_profile TEXT, entry_context TEXT DEFAULT '{\"atr_pct\":5.0}', entry_trigger TEXT DEFAULT 'convergence',
                 broker_stop_price REAL DEFAULT 95, scale_in_count INTEGER, half_closed_at TEXT, stop_order_id TEXT,
                 high_water_mark REAL);
             INSERT INTO paper_trades (id, ticker, stop_order_id, high_water_mark) VALUES
                 (1, 'GONE', NULL, 100), (2, 'LIVE', 'ord-1', 100), (3, 'HIGH', 'ord-2', 120);",
        )
        .unwrap();
        let plans: std::collections::HashMap<i64, String> =
            load_open(&conn).unwrap().iter().map(|t| (t.id, explain(t).plan.unwrap())).collect();
        assert!(!plans[&1].contains("safety order"), "{}", plans[&1]);
        assert!(plans[&2].starts_with(FIRST), "{}", plans[&2]);
        assert!(!plans[&3].contains(FIRST), "the stored high is read: {}", plans[&3]);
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

    fn short(trigger: &str, profile: &str, ctx: &str) -> TradeFacts {
        TradeFacts { direction: "short".into(), ..facts(trigger, profile, ctx) }
    }

    /// No line of a short's explanation may tell it as a purchase that is later sold.
    fn assert_told_as_a_short(e: &Explanation) {
        let all = [Some(&e.headline), Some(&e.why), e.size.as_ref(), e.plan.as_ref(), e.now.as_ref()];
        for text in all.into_iter().flatten() {
            for wrong in ["Bought", "buying", "sells", "sell early", "been sold", "sold it", "was sold", "the buy ", "purchase"] {
                assert!(!text.contains(wrong), "“{wrong}” in: {text}");
            }
        }
    }

    #[test]
    fn a_closed_short_was_sold_short_and_bought_back() {
        let mut f = short("news_surprise", "{}", r#"{"qty":41}"#);
        f.entry_price = 19.63;
        f.entry_date = "2026-10-09".into();
        f.status = "closed".into();
        f.exit_date = Some("2026-10-16 15:00:00".into());
        f.exit_price = Some(19.45);
        f.pnl_pct = Some(0.9);
        f.exit_reason = Some("max_hold (5 trading days, news_surprise, pnl 0.9%)".into());
        assert_eq!(
            explain(&f).now.unwrap(),
            "Sold short on 2026-10-09 at $19.63; bought back on 2026-10-16 at $19.45. It made 0.9%. Why it ended: it reached the longest time Pulse holds this kind of trade."
        );
        for reason in [
            "trailing_stop", "hard_stop", "fixed_stop", "broker_stop", "signal_decay", "max_hold", "profit_target",
            "closed_between_runs", "reconcile", "manual",
        ] {
            f.exit_reason = Some(reason.into());
            assert_told_as_a_short(&explain(&f));
        }
        f.exit_reason = None;
        f.exit_sales = 2;
        assert_eq!(
            explain(&f).now.unwrap(),
            "Sold short on 2026-10-09 at $19.63; closed on 2026-10-16, bought back in 2 parts at an average of $19.45. It made 0.9%."
        );
        f.exit_price = None;
        assert_eq!(
            explain(&f).now.unwrap(),
            "Sold short on 2026-10-09 at $19.63; closed on 2026-10-16. It made 0.9%.",
            "no price, so no claim that it was bought back"
        );
    }

    #[test]
    fn an_open_short_is_told_as_a_short_in_every_line() {
        for (trigger, profile) in [("news_surprise", "{}"), ("convergence", r#"{"source":"manual"}"#)] {
            for ctx in ["", r#"{"atr_pct":5.0}"#] {
                for (pct, half_closed, stop_price) in [(4.2, false, None), (-3.0, true, Some(101.0))] {
                    let mut f = short(trigger, profile, ctx);
                    f.current_pct = Some(pct);
                    f.half_closed = half_closed;
                    f.stop_price = stop_price;
                    assert_told_as_a_short(&explain(&f));
                }
            }
        }
        let e = explain(&short("convergence", r#"{"source":"manual"}"#, ""));
        assert_eq!(e.headline, "Sold short by you");
        assert!(e.now.unwrap().starts_with("Sold short on 2026-10-01 at $100.00. The trade is up 4.2% since"));
        assert!(e.plan.unwrap().starts_with("Pulse buys everything back if the price moves 10% against it from the sale price."));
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
                 broker_stop_price REAL, scale_in_count INTEGER, half_closed_at TEXT, stop_order_id TEXT,
                 high_water_mark REAL);
             CREATE TABLE trade_events (id INTEGER PRIMARY KEY AUTOINCREMENT, trade_id INTEGER, kind TEXT,
                 price REAL, qty REAL, detail TEXT);
             INSERT INTO paper_trades VALUES (65, NULL, 'ACN', 'long', 185.382179, '2026-10-08', 116.99053282446981,
                 'stopped_out', 239.754, '2026-11-17 11:00:06', 'broker_stop', 2142.0843474742424, 22.54092451980171,
                 '{\"news\":0.7}', NULL, 'convergence', NULL, 0, '2026-10-12', NULL, NULL);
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

    /// TBBK, 2026-11-09: the trade was linked to "1864 Bancorp, Inc." and quoted a filing of
    /// FB Bancorp, two other banks.
    #[test]
    fn another_companys_name_and_news_are_not_used() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            r#"CREATE TABLE entities (id INTEGER PRIMARY KEY, name TEXT);
             CREATE TABLE entity_tickers (entity_id INTEGER PRIMARY KEY, ticker TEXT, cik TEXT, confidence REAL);
             CREATE TABLE paper_trades (id INTEGER PRIMARY KEY, entity_id INTEGER, ticker TEXT, direction TEXT DEFAULT 'long',
                 entry_price REAL DEFAULT 50, entry_date TEXT DEFAULT '2026-11-09', position_size REAL DEFAULT 600,
                 status TEXT DEFAULT 'open', exit_price REAL, exit_date TEXT, exit_reason TEXT, pnl_pct REAL,
                 signal_profile TEXT, entry_context TEXT, entry_trigger TEXT DEFAULT 'insider_director_buy',
                 broker_stop_price REAL, scale_in_count INTEGER, half_closed_at TEXT, stop_order_id TEXT,
                 high_water_mark REAL);
             INSERT INTO entities VALUES (1, '1864 Bancorp, Inc.'), (2, 'Bancorp, Inc.  (TBBK)'), (3, 'Corteva, Inc.  (CTVA)');
             INSERT INTO entity_tickers VALUES (1, 'TBBK', '1295401', 0.6), (3, 'CTVA', '1755672', 0.6);
             INSERT INTO paper_trades (id, entity_id, ticker, entry_context, signal_profile) VALUES
                 (1, 1, 'TBBK', '{"event":{"directors":1,"dollars":47495,"names":"Mudick Stephanie B"}}',
                  '{"stories":[{"headline":"Material: FB Bancorp, Inc. /MD/  (FBLA) reported material event","source":"SEC EDGAR 8-K"}]}'),
                 (2, 3, 'CTVA', '{"event":{"directors":1}}',
                  '{"stories":[{"headline":"Material: FB Bancorp, Inc. /MD/  (FBLA) reported material event","source":"SEC EDGAR 8-K"},
                               {"headline":"Material: Corteva, Inc.  (CTVA) reported material event","source":"SEC EDGAR 8-K"},
                               {"headline":"Seed makers bet on gene editing (CRISPR)","source":"Reuters"}]}'),
                 (3, NULL, 'HOOD', '{"event":{"headline":"Someone else in the news"}}', NULL);
             UPDATE paper_trades SET entry_trigger = 'news_surprise' WHERE id = 3;"#,
        )
        .unwrap();
        let why: std::collections::HashMap<i64, String> =
            load_open(&conn).unwrap().iter().map(|t| (t.id, explain(t).why)).collect();
        let tbbk = &why[&1];
        assert!(
            tbbk.starts_with("Mudick Stephanie B, a director of TBBK, recently bought about $47,495"),
            "{tbbk}"
        );
        assert!(!tbbk.contains("1864") && !tbbk.contains("Recent coverage"), "{tbbk}");
        let ctva = &why[&2];
        assert!(ctva.contains("of Corteva, Inc. recently bought"), "{ctva}");
        assert!(
            ctva.ends_with("Recent coverage: “Material: Corteva, Inc.  (CTVA) reported material event” (SEC EDGAR 8-K); “Seed makers bet on gene editing (CRISPR)” (Reuters)."),
            "{ctva}"
        );
        assert!(why[&3].contains("news about HOOD") && !why[&3].contains("headline behind it"), "{}", why[&3]);
    }

    #[test]
    fn money_has_thousands_separators() {
        assert_eq!(money(1234567.4), "$1,234,567");
        assert_eq!(money(950.0), "$950");
    }
}
