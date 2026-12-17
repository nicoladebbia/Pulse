use super::*;

/// Compute cross-signal scores for entities after signal recomputation.
/// This is called from the pipeline after entity extraction.
/// Auto-populate entity_tickers from SEC company_tickers.json.
/// Run the ticker-mapping backfill standalone (via `--mode backfill-tickers`),
/// processing ALL unmapped entities in one pass instead of the daily 200-cap.
/// Lets the CIK-mapping fix apply immediately rather than waiting ~37 daily runs.
pub(crate) fn backfill_tickers(db_path: &Path) -> anyhow::Result<usize> {
    populate_tickers_limited(db_path, 100_000)
}

/// Rebuild the entity-canonical graph from scratch (via `--mode recanonicalize`).
///
/// `resolve_entities` only processes entities with a NULL `canonical_id`, so tightening the
/// canonicalization match logic does NOT un-merge groups that were already over-merged (e.g. the
/// 129 unrelated companies swept into canonical "Arm" by the old substring match). This standalone
/// pass wipes the existing grouping and rebuilds it under the current (fixed) logic, then re-runs
/// the downstream ticker + signal + cross-signal computation so the Signals tabs reflect clean
/// groups. No Groq/LLM calls — pure DB work, safe to run against a copy first.
pub(crate) fn run_recanonicalize(db_path: &Path) -> anyhow::Result<usize> {
    {
        let conn = rusqlite::Connection::open(db_path)?;
        // Reset the poisoned grouping. entity_canonical is fully derived from entities, so
        // clearing both and rebuilding is lossless (nothing else owns canonical rows).
        tracing::info!("Recanonicalize: clearing existing canonical grouping...");
        conn.execute("UPDATE entities SET canonical_id = NULL", [])?;
        conn.execute("DELETE FROM entity_canonical", [])?;

        // Purge the poisoned 0.6-confidence tickers (the old contains-match tier). These carried
        // both a wrong ticker AND a wrong CIK (e.g. Arm Holdings got HYFM + Hydrofarm's CIK), which
        // then force spurious ticker/CIK merges in resolve_entities. Deleting them drops those
        // entities back into populate_tickers_limited's unmapped set (it skips ids already in
        // entity_tickers), so they get re-resolved with the fixed word-boundary logic. A ticker
        // whose ONLY source was a coincidentally-correct 0.6 guess is intentionally sacrificed —
        // a lucky wrong-method match isn't worth keeping for "super correct".
        let purged = conn.execute("DELETE FROM entity_tickers WHERE confidence = 0.6", [])?;
        tracing::info!("Recanonicalize: purged {} poisoned 0.6-confidence tickers", purged);
    }

    // Rebuild canonical groups. resolve_entities processes up to 500 per call, so loop until
    // it drains (returns 0). Bounded to avoid any pathological infinite loop.
    let mut total = 0usize;
    for _ in 0..500 {
        let n = resolve_entities(db_path)?;
        total += n;
        if n == 0 {
            break;
        }
    }
    tracing::info!("Recanonicalize: resolved {} entities into canonical groups", total);

    // Re-populate per-entity tickers (highest-confidence pick) across the whole table.
    match populate_tickers_limited(db_path, 100_000) {
        Ok(n) => tracing::info!("Recanonicalize: mapped {} entity tickers", n),
        Err(e) => tracing::warn!("Recanonicalize ticker mapping failed (non-fatal): {}", e),
    }

    // Propagate those tickers up to the canonical groups. MUST run after ticker population —
    // the resolve loop above ran before entity_tickers was filled, so canonical rows for
    // newly-mapped entities are still NULL until this pass. Without it "Arm Holdings" stays
    // stale (the exact symptom that outlived the interrupted run).
    match refresh_canonical_tickers(db_path) {
        Ok(n) => tracing::info!("Recanonicalize: propagated tickers to {} canonical groups", n),
        Err(e) => tracing::warn!("Recanonicalize canonical ticker refresh failed (non-fatal): {}", e),
    }

    // Recompute entity signals + cross-signals from the clean groups so convergence is rebuilt.
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    {
        let conn = rusqlite::Connection::open(db_path)?;
        if let Err(e) = recompute_signals_pipeline(&conn, &today, 90) {
            tracing::warn!("Recanonicalize signal recompute failed (non-fatal): {}", e);
        }
    }
    match compute_cross_signals(db_path, &today) {
        Ok(n) => tracing::info!("Recanonicalize: recomputed {} cross-signal scores", n),
        Err(e) => tracing::warn!("Recanonicalize cross-signal computation failed (non-fatal): {}", e),
    }

    // compute_cross_signals only writes today's rows; historical cross_signals rows keep
    // stale tickers from before this recanonicalization. The auto-buy window reads the last
    // 1-day of rows, so a stale ticker (Arm's HYFM) would reach the money path. Re-derive
    // every canonical-grouped row's ticker from the now-corrected entity_canonical mapping.
    match refresh_cross_signal_tickers(db_path) {
        Ok(n) => tracing::info!("Recanonicalize: repaired {} cross-signal tickers from canonical", n),
        Err(e) => tracing::warn!("Recanonicalize cross-signal ticker repair failed (non-fatal): {}", e),
    }

    Ok(total)
}

pub(crate) fn populate_tickers(db_path: &Path) -> anyhow::Result<usize> {
    populate_tickers_limited(db_path, 200)
}

/// Propagate the best per-entity ticker up to each canonical group.
///
/// `resolve_entities` runs this same UPDATE at the end of each pass, but only against the
/// `entity_tickers` rows that exist AT THAT MOMENT. During a full recanonicalize the resolve
/// loop runs BEFORE `populate_tickers_limited` fills `entity_tickers`, so canonical rows for
/// newly-mapped entities would stay NULL (this is exactly why "Arm Holdings" kept a stale
/// ticker after the interrupted run). Call this AFTER ticker population to close the gap.
/// This is the AUTHORITATIVE pick — it runs last, after all tickers are populated, so it
/// deliberately does NOT gate on `ticker IS NULL`. The in-loop UPDATE at resolve_entities is
/// first-write-wins across passes (a group's ticker locks in on the first pass that links any
/// ticker, and a higher-confidence entity joining later can't replace it). Overwriting here
/// with the full ORDER BY makes the highest-confidence linked ticker win regardless of pass
/// order. The `id IN (...)` guard ensures the subquery always finds ≥1 linked ticker, so no
/// canonical row is ever nulled by this.
pub(crate) fn refresh_canonical_tickers(db_path: &Path) -> anyhow::Result<usize> {
    let conn = rusqlite::Connection::open(db_path)?;
    conn.execute(
        "UPDATE entity_canonical SET ticker = (
            SELECT et.ticker FROM entity_tickers et
            JOIN entities e ON e.id = et.entity_id
            WHERE e.canonical_id = entity_canonical.id
            ORDER BY et.confidence DESC, et.is_public DESC, et.last_verified DESC
            LIMIT 1
        ) WHERE id IN (
            SELECT DISTINCT e.canonical_id FROM entities e
            JOIN entity_tickers et ON et.entity_id = e.id
            WHERE e.canonical_id IS NOT NULL
        )",
        [],
    ).map_err(Into::into)
}

/// Re-derive `cross_signals.ticker` from the corrected `entity_canonical` mapping.
///
/// `compute_cross_signals` only writes rows for `computed_at = today`, so historical
/// rows keep whatever ticker was authoritative when they were written. After a
/// re-canonicalization corrects `entity_canonical.ticker` (e.g. Arm HYFM→ARM), every
/// prior cross_signals row for that entity is stale — and the auto-buy window
/// (`computed_at >= date('now','-1 day')`) reads yesterday's rows, so stale tickers
/// reach the money path. This repairs ALL canonical-grouped rows to match their
/// canonical, mirroring `refresh_canonical_tickers`' authority.
///
/// SCOPE IS DELIBERATELY canonical-only: rows whose entity has NO canonical group
/// (`canonical_id IS NULL`) are direct-mapped from a confident entity_tickers row
/// (e.g. CORECIVIC→CXW 0.95, UNITIL→UTL 0.98) and are NOT touched — NULLing them
/// would wipe legitimate signals. Emits real NULL where the canonical has no ticker
/// (so the buy query's `ticker IS NOT NULL` gate correctly rejects e.g. CIA/EY/ICE).
pub(crate) fn refresh_cross_signal_tickers(db_path: &Path) -> anyhow::Result<usize> {
    let conn = rusqlite::Connection::open(db_path)?;
    conn.execute(
        "UPDATE cross_signals SET ticker = (
            SELECT ec.ticker FROM entities e
            JOIN entity_canonical ec ON ec.id = e.canonical_id
            WHERE e.id = cross_signals.entity_id
        ) WHERE entity_id IN (
            SELECT id FROM entities WHERE canonical_id IS NOT NULL
        )",
        [],
    ).map_err(Into::into)
}

pub(crate) fn populate_tickers_limited(db_path: &Path, limit: usize) -> anyhow::Result<usize> {
    let conn = rusqlite::Connection::open(db_path)?;

    // Check if entity_tickers table exists
    let table_exists: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='entity_tickers')",
            [],
            |row| row.get(0),
        )
        .unwrap_or(false);
    if !table_exists {
        return Ok(0);
    }

    // Get unmapped entities that could be companies (multiple entity types)
    let unmapped: Vec<(i64, String)> = {
        let mut stmt = conn.prepare(
            "SELECT e.id, e.name FROM entities e
             WHERE e.entity_type IN ('company', 'insider_trade', 'contract_award',
                   'patent_cluster', 'material_event', 'private_placement')
             AND e.id NOT IN (SELECT entity_id FROM entity_tickers)
             LIMIT ?1"
        )?;
        stmt.query_map([limit], |row| Ok((row.get(0)?, row.get(1)?)))?
            .filter_map(|r| r.ok())
            .collect()
    };

    // Contains-tier rows (0.6) written before the own-ticker / generic-name rules existed are
    // re-checked once each (stamped in `last_verified`), so a "1864 Bancorp" booked to TBBK
    // does not stay there forever just because the entity is no longer "unmapped".
    let unverified_contains: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM entity_tickers WHERE confidence = 0.6 AND last_verified IS NULL",
            [],
            |row| row.get(0),
        )
        .unwrap_or(0);

    if unmapped.is_empty() && unverified_contains == 0 {
        return Ok(0);
    }

    // Step 1: Map from financial_metadata (CIK/ticker from SEC filings = highest confidence)
    let mut mapped = 0;
    let mut still_unmapped = Vec::new();

    for (entity_id, name) in &unmapped {
        let ticker_from_metadata: Option<(String, String)> = conn.query_row(
            "SELECT
                json_extract(s.financial_metadata, '$.ticker'),
                json_extract(s.financial_metadata, '$.cik')
             FROM entity_mentions em
             JOIN stories s ON em.story_id = s.id
             WHERE em.entity_id = ?1
               AND s.financial_metadata IS NOT NULL
               AND json_valid(s.financial_metadata)
               AND json_extract(s.financial_metadata, '$.ticker') IS NOT NULL
             LIMIT 1",
            [entity_id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1).unwrap_or_default())),
        ).ok();

        if let Some((ticker, cik)) = ticker_from_metadata {
            // Story financial_metadata.ticker is LLM-extracted at fetch time and NOT cross-checked
            // against the entity — it can be flat wrong (story 2542 "Arm Holdings Wikipedia views"
            // carried ticker=HYFM). It used to be stamped 1.0, OUTRANKING the authoritative SEC CIK
            // match (0.95/0.98), so the group's ORDER BY confidence pick chose the LLM guess over a
            // government identifier. Demoted below every SEC-derived source; only the SEC contains
            // fallback (0.6) is weaker.
            conn.execute(
                "INSERT OR IGNORE INTO entity_tickers (entity_id, ticker, cik, confidence)
                 VALUES (?1, ?2, ?3, 0.75)",
                rusqlite::params![entity_id, ticker, cik],
            )?;
            mapped += 1;
        } else {
            still_unmapped.push((*entity_id, name.clone()));
        }
    }

    // Step 2: Download SEC company_tickers.json and match remaining (by CIK, own ticker, name)
    if !still_unmapped.is_empty() || unverified_contains > 0 {
        match download_sec_tickers() {
            Ok(sec_map) => {
                let index = SecIndex::new(&sec_map);
                mapped += map_with_sec(&conn, &still_unmapped, &index)?;
                match recheck_contains_matches(&conn, &index) {
                    Ok((changed, removed)) if changed + removed > 0 => tracing::info!(
                        "Ticker mapping: re-checked name-contains matches, {} moved, {} dropped",
                        changed, removed
                    ),
                    Ok(_) => {}
                    Err(e) => tracing::warn!("Ticker re-check failed (non-fatal): {}", e),
                }
            }
            Err(e) => tracing::warn!("SEC ticker download failed (non-fatal): {}", e),
        }
    }

    Ok(mapped)
}

/// Legal-form endings the suffix-stripped tier (2) drops from both sides.
const NAME_SUFFIXES: &[&str] = &[
    " inc", " inc.", " corp", " corp.", " ltd", " ltd.", " llc",
    " co", " co.", " plc", " sa", " ag", " se", " nv",
    " holdings", " group", " technologies", " technology",
    " international", " solutions", " systems", " enterprises",
];

fn strip_suffixes(name: &str) -> &str {
    NAME_SUFFIXES.iter().fold(name, |s, sfx| s.trim_end_matches(sfx)).trim()
}

/// One SEC title, split once for the word-contains tier.
struct SecTitle {
    words: Vec<String>,
    /// The title has a word that is not generic, so it may be the shared part of a match.
    distinctive: bool,
    ticker: String,
    cik: String,
}

/// SEC's company list (`title -> (ticker, cik)`) with the lookups the matcher needs, built
/// once per run: the old per-name scans of all ~10k titles took minutes on a full backfill.
pub(crate) struct SecIndex<'a> {
    names: &'a std::collections::HashMap<String, (String, String)>,
    /// unpadded CIK -> (ticker, cik)
    by_cik: std::collections::HashMap<String, (String, String)>,
    /// ticker -> (lowercased SEC title, cik)
    by_ticker: std::collections::HashMap<String, (String, String)>,
    /// suffix-stripped title -> (ticker, cik); the alphabetically first title wins a tie
    stripped: std::collections::HashMap<String, (String, String)>,
    /// every title, sorted, so the contains tier picks the same title every run
    titles: Vec<SecTitle>,
}

impl<'a> SecIndex<'a> {
    pub(crate) fn new(names: &'a std::collections::HashMap<String, (String, String)>) -> Self {
        let mut sorted: Vec<(&String, &(String, String))> = names.iter().collect();
        sorted.sort_by(|a, b| a.0.cmp(b.0));
        let mut by_cik = std::collections::HashMap::new();
        let mut by_ticker = std::collections::HashMap::new();
        let mut stripped = std::collections::HashMap::new();
        let mut titles = Vec::with_capacity(sorted.len());
        for (title, (ticker, cik)) in sorted {
            if !cik.is_empty() {
                by_cik.entry(cik.clone()).or_insert_with(|| (ticker.clone(), cik.clone()));
            }
            by_ticker.entry(ticker.clone()).or_insert_with(|| (title.clone(), cik.clone()));
            stripped
                .entry(strip_suffixes(title).to_string())
                .or_insert_with(|| (ticker.clone(), cik.clone()));
            titles.push(SecTitle {
                words: title.split_whitespace().map(str::to_string).collect(),
                distinctive: !distinctive_words(title).is_empty(),
                ticker: ticker.clone(),
                cik: cik.clone(),
            });
        }
        Self { names, by_cik, by_ticker, stripped, titles }
    }
}

/// The identifiers a company's own name carries. EDGAR display names look like
/// `"HOME BANCORP, INC.  (HBCP)"`, `"Dynamix Corp  (ETHM, ETHMU, ETHMW)"` and
/// `"UL Solutions Inc.  (CIK 0001901440)"`: two spaces, then the filer's tickers or CIK.
/// Only that two-space form counts as tickers; a single-space "(AWS)" or "(UK)" in a news
/// name is an acronym, not a listing.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct OwnIds {
    pub(crate) tickers: Vec<String>,
    /// Unpadded CIK ("0002126696" -> "2126696").
    pub(crate) cik: Option<String>,
}

pub(crate) fn own_ids(name: &str) -> OwnIds {
    let mut ids = OwnIds::default();
    // ASCII lowercasing keeps byte offsets, so `start` is valid in `name` (full Unicode
    // lowercasing changes lengths: "K" (Kelvin) shrinks, "İ" grows).
    if let Some(start) = name.to_ascii_lowercase().find("(cik") {
        let digits: String = name[start..]
            .chars()
            .skip(4)
            .take_while(|c| c.is_ascii_digit() || c.is_whitespace())
            .filter(|c| c.is_ascii_digit())
            .collect();
        let cik = digits.trim_start_matches('0');
        if !cik.is_empty() {
            ids.cik = Some(cik.to_string());
        }
    }
    let mut rest = name;
    while let Some(pos) = rest.find("  (") {
        let after = &rest[pos + 3..];
        let Some(close) = after.find(')') else { break };
        let group: Vec<&str> = after[..close].split(", ").collect();
        let is_ticker = |t: &str| {
            !t.is_empty()
                && t.len() <= 10
                && t.starts_with(|c: char| c.is_ascii_uppercase())
                && t.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '.' || c == '-')
        };
        if group.iter().all(|t| is_ticker(t)) {
            ids.tickers = group.iter().map(|t| t.to_string()).collect();
            break;
        }
        rest = &after[close..];
    }
    ids
}

/// The name with its EDGAR identifiers cut off, lowercased: `"HOME BANCORP, INC.  (HBCP)"`
/// -> `"home bancorp, inc."`, so it can equal SEC's own title.
fn bare_name(name: &str) -> String {
    let lower = name.trim().to_lowercase();
    let mut cut = lower.len();
    if let Some(i) = lower.find("(cik") {
        cut = cut.min(i);
    }
    if !own_ids(name).tickers.is_empty()
        && let Some(i) = lower.find("  (")
    {
        cut = cut.min(i);
    }
    lower[..cut].trim().to_string()
}

/// Words that never name one company by themselves: legal forms and the stock words of
/// company names. SEC calls TBBK just "Bancorp, Inc.", which made every "<X> Bancorp, Inc."
/// a word-contains match for TBBK.
const GENERIC_NAME_WORDS: &[&str] = &[
    "the", "a", "an", "of", "and", "for", "inc", "incorporated", "corp", "corporation", "co",
    "company", "companies", "ltd", "limited", "llc", "lp", "llp", "plc", "sa", "ag", "se", "nv",
    "bv", "spa", "ab", "asa", "holdings", "holding", "group", "bancorp", "bancshares",
    "bankshares", "banc", "bank", "banks", "financial", "finance", "trust", "capital", "partners",
    "fund", "funds", "technologies", "technology", "international", "solutions", "systems",
    "enterprises", "industries", "services", "resources", "acquisition", "acquisitions", "global",
    "national", "united", "first", "new", "general", "investment",
    "investments", "properties", "realty", "savings", "federal", "mutual", "community",
];

/// The words of a name that can tell one company from another: lowercased, punctuation
/// dropped, state tags like "/MD/" and every generic word left out.
fn distinctive_words(name: &str) -> Vec<String> {
    plain_words(name)
        .into_iter()
        .filter(|t| !GENERIC_NAME_WORDS.contains(&t.as_str()))
        .collect()
}

/// Whether a name-match result may stand next to the identifiers the entity's own name
/// carries. Its own CIK wins outright (a CIK SEC lists no ticker for is a company without
/// one, so every name match is someone else). With its own tickers, a result outside them
/// stands only when it came from SEC's own title for it (exact or suffix-stripped, 0.85+);
/// a word-contains guess has to land on one of its own tickers.
fn own_ids_allow(own: &OwnIds, ticker: &str, confidence: f64) -> bool {
    if own.cik.is_some() {
        return false;
    }
    if own.tickers.is_empty() {
        return true;
    }
    own.tickers.iter().any(|t| t == ticker) || confidence >= 0.85
}

/// Ticker for an entity name: its own CIK (0.98), then its own EDGAR ticker (0.95), then the
/// name tiers of `resolve_name`, checked against those own identifiers.
pub(crate) fn resolve_entity_ticker(name: &str, sec: &SecIndex) -> Option<(String, String, f64)> {
    let own = own_ids(name);
    // CIK match = a government-registered identifier embedded in the entity name. Strongest
    // possible signal → TOP of the ladder (0.98), above story-metadata (0.75) and every name match.
    if let Some(cik) = &own.cik
        && let Some((ticker, cik)) = sec.by_cik.get(cik)
    {
        return Some((ticker.clone(), cik.clone(), 0.98));
    }
    // The filer's own ticker as EDGAR prints it next to its name. As strong as an exact name.
    for t in &own.tickers {
        if let Some((_, cik)) = sec.by_ticker.get(t) {
            return Some((t.clone(), cik.clone(), 0.95));
        }
    }
    resolve_name(name, sec).filter(|(t, _, conf)| own_ids_allow(&own, t, *conf))
}

/// Map entities with no ticker yet through the SEC list. Returns how many got one.
pub(crate) fn map_with_sec(
    conn: &rusqlite::Connection,
    entities: &[(i64, String)],
    sec: &SecIndex,
) -> anyhow::Result<usize> {
    let mut mapped = 0;
    for (entity_id, name) in entities {
        if let Some((ticker, cik, confidence)) = resolve_entity_ticker(name, sec) {
            conn.execute(
                "INSERT OR IGNORE INTO entity_tickers (entity_id, ticker, cik, confidence, last_verified)
                 VALUES (?1, ?2, ?3, ?4, datetime('now'))",
                rusqlite::params![entity_id, ticker, cik, confidence],
            )?;
            mapped += 1;
        }
    }
    Ok(mapped)
}

/// Whether an old name-contains row is shown wrong by the current rules. Only a positive
/// finding counts: the cached SEC list keeps one ticker per company name and misses some
/// listings, so a ticker it cannot place (TM, ROKU) is left alone rather than guessed again.
/// Wrong means: the entity's own name carries other tickers or another CIK, or the SEC title
/// the ticker belongs to no longer passes the contains rule ("bancorp, inc." for TBBK).
fn contains_row_wrong(name: &str, old_ticker: &str, old_cik: Option<&str>, sec: &SecIndex) -> bool {
    let own = own_ids(name);
    if own.tickers.iter().any(|t| t == old_ticker) {
        return false;
    }
    if let Some(cik) = &own.cik {
        return old_cik.map(|c| c.trim_start_matches('0')) != Some(cik.as_str());
    }
    if !own.tickers.is_empty() {
        // Its own listings are elsewhere; the old row is still the same filer when SEC gives
        // one of them the row's CIK (units "ACGCU" of "(ACGC)").
        let placed: Vec<&String> = own
            .tickers
            .iter()
            .filter_map(|t| sec.by_ticker.get(t).map(|(_, c)| c))
            .collect();
        if !placed.is_empty() {
            return !old_cik.is_some_and(|c| placed.iter().any(|own_cik| *own_cik == c));
        }
        // None of its own tickers is in the list. Still the same filer when the row's CIK is
        // the one SEC gives this very name: the cached list keeps one ticker per title and
        // which one (ACGC, ACGCU or ACGCW) changes from download to download.
        let bare = bare_name(name);
        let title_cik = sec
            .names
            .get(&bare)
            .or_else(|| sec.stripped.get(strip_suffixes(&bare)))
            .map(|(_, c)| c.as_str());
        if old_cik.is_some_and(|c| Some(c.trim_start_matches('0')) == title_cik.map(|t| t.trim_start_matches('0'))) {
            return false;
        }
        // Otherwise same filer only if the row's ticker is SEC's title for this very name; a
        // ticker the list cannot place is left alone, as below.
        return match sec.by_ticker.get(old_ticker) {
            Some((title, _)) => *title != bare && strip_suffixes(title) != strip_suffixes(&bare),
            None => false,
        };
    }
    match sec.by_ticker.get(old_ticker) {
        // Punctuation is ignored here: rows from the older substring matcher ("10x genomics"
        // -> "10x genomics, inc.") are right and must not be dropped over a comma.
        Some((title, _)) => {
            let bare = bare_name(name);
            let (n, t) = (plain_words(&bare), plain_words(title));
            let ok = (has_run(&n, &t) && !distinctive_words(title).is_empty())
                || (has_run(&t, &n) && !distinctive_words(&bare).is_empty());
            !ok
        }
        None => false,
    }
}

/// Lowercased words with punctuation and state tags ("/MD/") dropped.
fn plain_words(name: &str) -> Vec<String> {
    name.split_whitespace()
        .filter(|t| !(t.len() > 2 && t.starts_with('/') && t.ends_with('/')))
        .map(|t| t.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase())
        .filter(|t| !t.is_empty())
        .collect()
}

/// Re-check every name-contains row (0.6) not yet checked under the current rules: keep it
/// unless `contains_row_wrong` shows it wrong, then move it to the ticker the rules now give,
/// or drop it. Each row is stamped `last_verified` so it is checked once.
/// A canonical group that held a moved or dropped entity:
/// - while another of its entities still holds the group's ticker, the group stays on it and
///   the moved entity leaves the group when it is not the same filer (its new CIK differs, or
///   it has no ticker left), so its mentions stop adding up under the group's ticker; the next
///   `resolve_entities` files it by its new CIK;
/// - otherwise the group's ticker and CIK are picked again (NULL when none is left) and its
///   cross-signal rows follow, so the old ticker stops collecting their signals.
///
/// All of it is one transaction: a row is never stamped checked while its group still points
/// at the old ticker.
/// Returns (moved, dropped).
pub(crate) fn recheck_contains_matches(
    conn: &rusqlite::Connection,
    sec: &SecIndex,
) -> anyhow::Result<(usize, usize)> {
    let tx = conn.unchecked_transaction()?;
    let result = recheck_contains_matches_in(conn, sec)?;
    tx.commit()?;
    Ok(result)
}

fn recheck_contains_matches_in(
    conn: &rusqlite::Connection,
    sec: &SecIndex,
) -> anyhow::Result<(usize, usize)> {
    let rows: Vec<(i64, String, String, Option<String>)> = {
        let mut stmt = conn.prepare(
            "SELECT et.entity_id, e.name, et.ticker, et.cik FROM entity_tickers et
             JOIN entities e ON e.id = et.entity_id
             WHERE et.confidence = 0.6 AND et.last_verified IS NULL",
        )?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .filter_map(|r| r.ok())
            .collect()
    };
    let (mut moved, mut dropped) = (0, 0);
    let mut touched: Vec<i64> = Vec::new();
    for (entity_id, name, old_ticker, old_cik) in rows {
        if contains_row_wrong(&name, &old_ticker, old_cik.as_deref(), sec) {
            // Shown wrong: give it the ticker the rules give now, or none.
            match resolve_entity_ticker(&name, sec) {
                Some((t, cik, conf)) => {
                    if t != old_ticker {
                        moved += 1;
                        touched.push(entity_id);
                    }
                    conn.execute(
                        "UPDATE entity_tickers SET ticker = ?2, cik = ?3, confidence = ?4,
                         last_verified = datetime('now') WHERE entity_id = ?1",
                        rusqlite::params![entity_id, t, cik, conf],
                    )?;
                }
                None => {
                    conn.execute("DELETE FROM entity_tickers WHERE entity_id = ?1", [entity_id])?;
                    dropped += 1;
                    touched.push(entity_id);
                }
            }
        } else {
            conn.execute(
                "UPDATE entity_tickers SET last_verified = datetime('now') WHERE entity_id = ?1",
                [entity_id],
            )?;
        }
    }
    for entity_id in &touched {
        let canonical: Option<i64> = conn
            .query_row("SELECT canonical_id FROM entities WHERE id = ?1", [entity_id], |r| r.get(0))
            .ok()
            .flatten();
        let Some(cid) = canonical else {
            // No group: its signal rows carry its own ticker (now another, or none).
            conn.execute(
                "UPDATE cross_signals SET ticker = (SELECT ticker FROM entity_tickers WHERE entity_id = ?1)
                 WHERE entity_id = ?1",
                [entity_id],
            )?;
            continue;
        };
        // The group keeps its ticker while any of its entities still holds it: one member
        // moving off a wrong guess says nothing about the others (re-picking the whole group
        // moved EOSE to its rights EOSER and PTAC to its warrants PTACW).
        let still_held: bool = conn.query_row(
            "SELECT EXISTS (
                SELECT 1 FROM entity_canonical c
                JOIN entities e ON e.canonical_id = c.id
                JOIN entity_tickers et ON et.entity_id = e.id AND et.ticker = c.ticker
                WHERE c.id = ?1)",
            [cid],
            |r| r.get(0),
        )?;
        if still_held {
            // Its group is another filer's when the entity's own CIK now differs from the CIK
            // of the rows holding the group's ticker (or it has no ticker left). The group's
            // own cross-signal rows keep its ticker: they are the group's, not this entity's.
            let other_filer: bool = conn.query_row(
                "SELECT NOT EXISTS (
                    SELECT 1 FROM entity_canonical c
                    JOIN entities e ON e.canonical_id = c.id AND e.id != ?2
                    JOIN entity_tickers et ON et.entity_id = e.id AND et.ticker = c.ticker
                    JOIN entity_tickers mine ON mine.entity_id = ?2
                    WHERE c.id = ?1
                      AND ltrim(COALESCE(et.cik, ''), '0') = ltrim(COALESCE(mine.cik, ''), '0')
                      AND COALESCE(mine.cik, '') != '')",
                rusqlite::params![cid, entity_id],
                |r| r.get(0),
            )?;
            if other_filer {
                conn.execute("UPDATE entities SET canonical_id = NULL WHERE id = ?1", [entity_id])?;
            }
            continue;
        }
        // Its ticker is gone: pick again. A confidence tie goes to the ticker more of the group
        // holds, then the shorter one (common stock before its units, warrants and rights),
        // never to the row this pass just stamped.
        // The CIK follows the ticker: a stale CIK would let `resolve_entities` file the old
        // ticker's next entity into this group (it matches groups by CIK first).
        conn.execute(
            "UPDATE entity_canonical SET (ticker, cik) = (
                SELECT et.ticker, MAX(NULLIF(et.cik, '')) FROM entity_tickers et
                JOIN entities e ON e.id = et.entity_id
                WHERE e.canonical_id = ?1
                GROUP BY et.ticker
                ORDER BY MAX(et.confidence) DESC, MAX(et.is_public) DESC, COUNT(*) DESC,
                         length(et.ticker) ASC, et.ticker ASC
                LIMIT 1
             ) WHERE id = ?1",
            [cid],
        )?;
        conn.execute(
            "UPDATE cross_signals SET ticker = (SELECT ticker FROM entity_canonical WHERE id = ?1)
             WHERE entity_id IN (SELECT id FROM entities WHERE canonical_id = ?1)",
            [cid],
        )?;
    }
    Ok((moved, dropped))
}

/// Download SEC company_tickers.json with 7-day file cache.
pub(crate) fn download_sec_tickers() -> anyhow::Result<std::collections::HashMap<String, (String, String)>> {
    tokio::task::block_in_place(|| {
        tokio::runtime::Handle::current().block_on(download_sec_tickers_async())
    })
}

pub(crate) async fn download_sec_tickers_async() -> anyhow::Result<std::collections::HashMap<String, (String, String)>> {
    // Check file cache first (7-day TTL)
    let cache_dir = dirs::home_dir().unwrap_or_default().join(".pulse");
    let cache_path = cache_dir.join("sec_tickers.json");

    if cache_path.exists()
        && let Ok(metadata) = std::fs::metadata(&cache_path)
            && let Ok(modified) = metadata.modified() {
                let age = std::time::SystemTime::now().duration_since(modified).unwrap_or_default();
                if age < std::time::Duration::from_secs(7 * 86400) {
                    // Cache hit
                    if let Ok(data) = std::fs::read_to_string(&cache_path)
                        && let Ok(map) = serde_json::from_str::<std::collections::HashMap<String, (String, String)>>(&data) {
                            tracing::info!("SEC tickers: loaded {} from cache (age: {}h)", map.len(), age.as_secs() / 3600);
                            return Ok(map);
                        }
                }
            }

    let url = "https://www.sec.gov/files/company_tickers.json";
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()?;

    let resp = client
        .get(url)
        .header("User-Agent", "Pulse/1.0 (pulse-app@example.com)")
        .send()
        .await?;

    if !resp.status().is_success() {
        // Try cache even if expired
        if cache_path.exists()
            && let Ok(data) = std::fs::read_to_string(&cache_path)
                && let Ok(map) = serde_json::from_str(&data) {
                    tracing::warn!("SEC tickers: API returned {}, using stale cache", resp.status());
                    return Ok(map);
                }
        anyhow::bail!("SEC company_tickers.json returned {}", resp.status());
    }

    // SEC's company_tickers.json stores cik_str as an INTEGER (e.g. 1045810), not
    // a string. Declaring it String made resp.json() fail with "error decoding
    // response body" — silently killing the entire SEC ticker map. Deserialize as
    // u64 and stringify (unpadded), which matches the zero-stripped CIK lookup.
    #[derive(serde::Deserialize)]
    struct SecEntry { cik_str: u64, ticker: String, title: String }

    let raw: std::collections::HashMap<String, SecEntry> = resp.json().await?;
    let mut map = std::collections::HashMap::with_capacity(raw.len());
    for entry in raw.values() {
        map.insert(entry.title.to_lowercase(), (entry.ticker.clone(), entry.cik_str.to_string()));
    }

    // Write cache
    let _ = std::fs::create_dir_all(&cache_dir);
    let _ = std::fs::write(&cache_path, serde_json::to_string(&map).unwrap_or_default());

    tracing::info!("SEC tickers: downloaded {} mappings (cached)", map.len());
    Ok(map)
}

/// Word-boundary containment: is `needle` a contiguous run of WHOLE WORDS inside `hay`?
///
/// Replaces raw `str::contains` in the entity/ticker resolution paths. The substring version
/// merged any name/key containing a short token as a substring — "arm holdings" matched SEC key
/// "hydrofarm holdings, inc" (…hydrof-ARM HOLDINGS…) → attached HYFM + Hydrofarm's CIK to the
/// real Arm Holdings, poisoning the ticker AND forcing a CIK/ticker merge into Hydrofarm's group.
/// Requiring whole-word alignment keeps legit hits ("apple" ⊂ "apple inc") and drops the bleed.
/// `needle.len() < 3` returns false to avoid single-token noise (matches the ≥3 guards nearby).
pub(crate) fn contains_words(hay: &str, needle: &str) -> bool {
    if needle.len() < 3 {
        return false;
    }
    let hay_tokens: Vec<&str> = hay.split_whitespace().collect();
    let needle_tokens: Vec<&str> = needle.split_whitespace().collect();
    if needle_tokens.is_empty() || needle_tokens.len() > hay_tokens.len() {
        return false;
    }
    hay_tokens
        .windows(needle_tokens.len())
        .any(|w| w == needle_tokens.as_slice())
}

/// Resolve an entity name to a ticker from SEC's titles (name only; `resolve_entity_ticker`
/// adds the entity's own CIK and tickers on top).
/// Tries: exact match → suffix-stripped match → word-boundary contains match.
fn resolve_name(name: &str, sec: &SecIndex) -> Option<(String, String, f64)> {
    // Strip the EDGAR identifiers ("  (HBCP)", "(CIK 0001901440)") and lowercase, so
    // "HOME BANCORP, INC.  (HBCP)" can equal SEC's title "home bancorp, inc.".
    let name_lower = bare_name(name);

    if name_lower.is_empty() || name_lower.len() < 2 {
        return None;
    }

    // 1. Exact name match against SEC company list. Strong, but below a CIK match (0.98) —
    // a name can collide, a CIK cannot. Was 1.0 (tied with story-metadata); now 0.95.
    if let Some((ticker, cik)) = sec.names.get(&name_lower) {
        return Some((ticker.clone(), cik.clone(), 0.95));
    }

    // 2. Strip common suffixes
    let stripped = strip_suffixes(&name_lower);
    if stripped != name_lower
        && stripped.len() >= 3
        && let Some((ticker, cik)) = sec.stripped.get(stripped)
    {
        return Some((ticker.clone(), cik.clone(), 0.85));
    }

    // 3. Word-boundary contains match (min 5 chars to avoid false positives).
    // Was raw substring — "arm holdings" matched "hydrofarm holdings, inc" → HYFM poison.
    // The shared words must include one that is not generic: SEC's title for TBBK is just
    // "bancorp, inc.", which every "<X> Bancorp, Inc." contains.
    if name_lower.len() >= 5 {
        let words: Vec<String> = name_lower.split_whitespace().map(str::to_string).collect();
        let name_distinctive = !distinctive_words(&name_lower).is_empty();
        for t in &sec.titles {
            let hit = (t.distinctive && t.words.join(" ").len() >= 3 && has_run(&words, &t.words))
                || (name_distinctive && has_run(&t.words, &words));
            if hit {
                return Some((t.ticker.clone(), t.cik.clone(), 0.6));
            }
        }
    }

    None
}

/// `contains_words` on words already split: is `needle` a contiguous run inside `hay`?
fn has_run(hay: &[String], needle: &[String]) -> bool {
    !needle.is_empty() && needle.len() <= hay.len() && hay.windows(needle.len()).any(|w| w == needle)
}

/// Resolve entities to canonical records.
/// Merges duplicates like "NVIDIA Corp", "Nvidia", "NVIDIA CORPORATION" into one canonical entity.
/// Strategy: CIK match → ticker match → normalized name match → suffix-stripped match.
pub(crate) fn resolve_entities(db_path: &Path) -> anyhow::Result<usize> {
    let conn = rusqlite::Connection::open(db_path)?;
    crate::db::run_migrations(&conn)?;

    // Check if entity_canonical table exists
    let table_exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='entity_canonical')",
        [], |row| row.get(0),
    ).unwrap_or(false);
    if !table_exists { return Ok(0); }

    // Check if canonical_id column exists on entities
    let col_exists: bool = {
        let mut stmt = conn.prepare("PRAGMA table_info(entities)")?;
        stmt.query_map([], |row| row.get::<_, String>(1))?
            .any(|r| r.as_deref() == Ok("canonical_id"))
    };
    if !col_exists { return Ok(0); }

    // Get all entities without a canonical_id
    let unresolved: Vec<(i64, String, String, Option<String>)> = {
        let mut stmt = conn.prepare(
            "SELECT e.id, e.name, e.entity_type, et.ticker
             FROM entities e
             LEFT JOIN entity_tickers et ON et.entity_id = e.id
             WHERE e.canonical_id IS NULL
             ORDER BY e.mention_count DESC
             LIMIT 500"
        )?;
        stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?
            .filter_map(|r| r.ok())
            .collect()
    };

    if unresolved.is_empty() { return Ok(0); }

    // Load existing canonical entities for matching. MUTABLE: canonicals created during this
    // loop are pushed back in (see the create branch) so a later entity in the SAME batch can
    // match one an earlier entity just created. Without this, "Arm" (entity 122) and "Arm
    // Holdings" (entity 21) split into two groups because 21 couldn't see the canonical 122 made.
    let mut existing_canonicals: Vec<(i64, String, Option<String>, Option<String>)> = {
        let mut stmt = conn.prepare(
            "SELECT id, canonical_name, ticker, cik FROM entity_canonical"
        )?;
        stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?
            .filter_map(|r| r.ok())
            .collect()
    };

    // Common suffixes to strip for matching
    let suffixes = [
        " inc", " inc.", " corp", " corp.", " corporation", " ltd", " ltd.",
        " llc", " co", " co.", " plc", " sa", " ag", " se", " nv",
        " holdings", " group", " technologies", " technology",
        " international", " solutions", " systems", " enterprises",
        " company", " partners", " capital", " industries",
    ];

    let normalize = |name: &str| -> String {
        let mut n = name.to_lowercase().trim().to_string();
        // Strip CIK suffix like "(CIK 0001234567)"
        if let Some(idx) = n.find("(cik") {
            n = n[..idx].trim().to_string();
        }
        // Strip common suffixes
        for suffix in &suffixes {
            n = n.trim_end_matches(suffix).to_string();
        }
        n.trim().to_string()
    };

    // Uses the module-scope `contains_words` (the same word rule as the SEC contains tier) for the
    // word-boundary name match below — "arm" no longer merges "hydrofarm"/"pharma".

    let mut resolved = 0usize;

    for (entity_id, name, entity_type, ticker) in &unresolved {
        let name_norm = normalize(name);
        if name_norm.len() < 2 { continue; }

        // Skip non-company-like entities (topics, generic terms)
        if matches!(entity_type.as_str(), "topic" | "regulation") { continue; }

        let mut matched_canonical_id: Option<i64> = None;

        // 1. Try CIK match (highest confidence)
        let entity_cik: Option<String> = conn.query_row(
            "SELECT cik FROM entity_tickers WHERE entity_id = ?1 AND cik IS NOT NULL AND cik != ''",
            [entity_id], |row| row.get(0),
        ).ok();

        if let Some(ref cik) = entity_cik {
            for (cid, _, _, c_cik) in &existing_canonicals {
                if c_cik.as_deref() == Some(cik) {
                    matched_canonical_id = Some(*cid);
                    break;
                }
            }
        }

        // 2. Try ticker match
        if matched_canonical_id.is_none()
            && let Some(t) = ticker {
                for (cid, _, c_ticker, _) in &existing_canonicals {
                    if c_ticker.as_deref() == Some(t.as_str()) {
                        matched_canonical_id = Some(*cid);
                        break;
                    }
                }
            }

        // 3. Try normalized name match against existing canonicals
        if matched_canonical_id.is_none() {
            for (cid, c_name, _, _) in &existing_canonicals {
                let c_norm = normalize(c_name);
                if c_norm == name_norm {
                    matched_canonical_id = Some(*cid);
                    break;
                }
                // Word-boundary containment (either direction). Requires whole-word alignment
                // so "arm" no longer matches "hydrofarm"/"pharma"; "nvidia" still matches
                // "nvidia corp". Min length enforced inside contains_words.
                if contains_words(&c_norm, &name_norm) || contains_words(&name_norm, &c_norm) {
                    matched_canonical_id = Some(*cid);
                    break;
                }
            }
        }

        // 4. No match — create a new canonical entity
        if matched_canonical_id.is_none() {
            // Use the best name we have
            let canon_name = name.trim().to_string();
            conn.execute(
                "INSERT OR IGNORE INTO entity_canonical (canonical_name, ticker, cik, sector, entity_type)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![
                    canon_name,
                    ticker,
                    entity_cik,
                    conn.query_row("SELECT sector FROM entities WHERE id = ?1", [entity_id], |row| row.get::<_, Option<String>>(0)).ok().flatten(),
                    if matches!(entity_type.as_str(), "company" | "insider_trade" | "contract_award" | "patent_cluster" | "material_event" | "private_placement") { "company" } else { entity_type.as_str() },
                ],
            ).ok();

            matched_canonical_id = conn.query_row(
                "SELECT id FROM entity_canonical WHERE canonical_name = ?1",
                [&canon_name], |row| row.get(0),
            ).ok();

            // Make this new canonical visible to later entities in the SAME batch, so intra-batch
            // duplicates ("Arm" then "Arm Holdings") collapse into it instead of each spawning a row.
            if let Some(new_cid) = matched_canonical_id {
                existing_canonicals.push((new_cid, canon_name.clone(), ticker.clone(), entity_cik.clone()));
            }
        }

        // Link entity to canonical
        if let Some(cid) = matched_canonical_id {
            conn.execute(
                "UPDATE entities SET canonical_id = ?1 WHERE id = ?2",
                rusqlite::params![cid, entity_id],
            ).ok();

            // Also populate entity_aliases
            let alias_norm = name.to_lowercase().trim().to_string();
            conn.execute(
                "INSERT OR IGNORE INTO entity_aliases (entity_id, alias, alias_type)
                 VALUES (?1, ?2, 'alternate_name')",
                rusqlite::params![entity_id, alias_norm],
            ).ok();

            // If we have a ticker, add it as an alias too
            if let Some(t) = ticker {
                conn.execute(
                    "INSERT OR IGNORE INTO entity_aliases (entity_id, alias, alias_type)
                     VALUES (?1, ?2, 'ticker')",
                    rusqlite::params![entity_id, t],
                ).ok();
            }

            resolved += 1;
        }
    }

    // Update canonical entities with best available ticker from linked entities.
    // Pick the HIGHEST-CONFIDENCE ticker, not an arbitrary one — the old `LIMIT 1` with no
    // ORDER BY grabbed a random linked ticker, so a polluted group could resolve to a junk
    // 0.6-confidence mapping over the correct 0.95 one. Tie-break by is_public then most-recent.
    conn.execute_batch(
        "UPDATE entity_canonical SET ticker = (
            SELECT et.ticker FROM entity_tickers et
            JOIN entities e ON e.id = et.entity_id
            WHERE e.canonical_id = entity_canonical.id
            ORDER BY et.confidence DESC, et.is_public DESC, et.last_verified DESC
            LIMIT 1
        ) WHERE ticker IS NULL AND id IN (
            SELECT DISTINCT e.canonical_id FROM entities e
            JOIN entity_tickers et ON et.entity_id = e.id
            WHERE e.canonical_id IS NOT NULL
        )"
    ).ok();

    Ok(resolved)
}

#[cfg(test)]
mod ticker_match_tests {
    use super::*;
    use std::collections::HashMap;

    /// A slice of SEC's real list: TBBK's title is just "bancorp, inc.".
    fn sec() -> HashMap<String, (String, String)> {
        [
            ("bancorp, inc.", "TBBK", "1295401"),
            ("home bancorp, inc.", "HBCP", "1436425"),
            ("fb bancorp, inc. /md/", "FBLA", "2013639"),
            ("seneca bancorp, inc.", "SNNF", "2072421"),
            ("box inc", "BOX", "1372612"),
            ("jack in the box inc", "JACK", "807882"),
            ("nvidia corp", "NVDA", "1045810"),
            ("bank of america corp /de/", "BAC", "70858"),
            ("ul solutions inc.", "ULS", "1901440"),
            ("acp holdings acquisition corp", "ACGCU", "2111542"),
        ]
        .into_iter()
        .map(|(n, t, c)| (n.to_string(), (t.to_string(), c.to_string())))
        .collect()
    }

    fn ticker(name: &str) -> Option<String> {
        let map = sec();
        resolve_entity_ticker(name, &SecIndex::new(&map)).map(|(t, _, _)| t)
    }

    #[test]
    fn reads_own_tickers_and_cik_from_edgar_names() {
        let ids = own_ids("Dynamix Corp  (ETHM, ETHMU, ETHMW)");
        assert_eq!(ids.tickers, vec!["ETHM", "ETHMU", "ETHMW"]);
        assert_eq!(ids.cik, None);
        let ids = own_ids("APEX CRITICAL METALS CORP.  (APXCF)  (CIK 0002093856)");
        assert_eq!(ids.tickers, vec!["APXCF"]);
        assert_eq!(ids.cik.as_deref(), Some("2093856"));
        // Characters whose lowercase has another byte length neither panic nor shift the CIK.
        assert_eq!(own_ids("\u{212A}\u{212A}€€  (CIK 0001234567)").cik.as_deref(), Some("1234567"));
        assert_eq!(own_ids("İİİİİ Bank  (CIK 1234567)").cik.as_deref(), Some("1234567"));
        // A one-space acronym in a news name is not a listing.
        assert!(own_ids("Amazon Web Services (AWS)").tickers.is_empty());
        assert!(own_ids("FB Bancorp, Inc. /MD/  (FBLA)").tickers == vec!["FBLA"]);
    }

    #[test]
    fn generic_sec_title_no_longer_swallows_other_banks() {
        // The tester's case: all of these were booked to TBBK.
        assert_eq!(ticker("1864 Bancorp, Inc."), None);
        assert_eq!(ticker("Commencement Bancorp, Inc."), None);
        assert_eq!(ticker("HOME BANCORP, INC.  (HBCP)").as_deref(), Some("HBCP"));
        assert_eq!(ticker("Seneca Bancorp, Inc.  (SNNF)").as_deref(), Some("SNNF"));
        assert_eq!(ticker("FB Bancorp, Inc. /MD/  (FBLA)").as_deref(), Some("FBLA"));
        // The real company still maps.
        assert_eq!(ticker("Bancorp, Inc.").as_deref(), Some("TBBK"));
    }

    #[test]
    fn own_cik_beats_any_name_match() {
        // A CIK SEC lists no ticker for is a company without one: no guess from its name.
        assert_eq!(ticker("1864 Bancorp, Inc.  (CIK 0002126696)"), None);
        assert_eq!(ticker("Bancorp, Inc.  (CIK 0002126696)"), None);
        assert_eq!(ticker("UL Solutions Inc.  (CIK 0001901440)").as_deref(), Some("ULS"));
    }

    #[test]
    fn own_ticker_beats_a_contains_guess() {
        // "box inc" is a whole-word run inside "jack in the box inc".
        assert_eq!(ticker("JACK IN THE BOX INC  (JACK)").as_deref(), Some("JACK"));
        // Own ticker unknown to SEC's list: a contains guess elsewhere is refused…
        assert_eq!(ticker("Pandora Box Inc"), Some("BOX".into()));
        assert_eq!(ticker("Pandora Box Inc  (PBOX)"), None);
        // …but SEC's own title for the name still counts (same filer).
        assert_eq!(ticker("ACP Holdings Acquisition Corp  (ACGC)").as_deref(), Some("ACGCU"));
    }

    #[test]
    fn plain_names_keep_matching() {
        assert_eq!(ticker("Nvidia").as_deref(), Some("NVDA"));
        assert_eq!(ticker("NVIDIA Corp").as_deref(), Some("NVDA"));
    }

    fn db() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE entities (id INTEGER PRIMARY KEY, name TEXT, canonical_id INTEGER);
             CREATE TABLE entity_canonical (id INTEGER PRIMARY KEY, ticker TEXT, cik TEXT);
             CREATE TABLE entity_tickers (
                entity_id INTEGER PRIMARY KEY, ticker TEXT NOT NULL, exchange TEXT, cik TEXT,
                is_public INTEGER DEFAULT 1, confidence REAL DEFAULT 1.0, last_verified TEXT,
                created_at TEXT DEFAULT (datetime('now')));
             CREATE TABLE cross_signals (id INTEGER PRIMARY KEY, entity_id INTEGER, ticker TEXT);
             INSERT INTO entity_canonical VALUES (10, 'TBBK', '1295401'), (11, 'TBBK', '1295401'), (12, 'NVDA', '1045810');
             INSERT INTO entities VALUES
                (1, '1864 Bancorp, Inc.', 10), (2, '1864 Bancorp, Inc.  (CIK 0002126696)', 10),
                (3, 'HOME BANCORP, INC.  (HBCP)', 11), (4, 'Nvidia', 12),
                (5, 'The Bancorp Bank', NULL), (7, 'Hoyne Bancorp, Inc.', NULL);
             INSERT INTO entity_tickers (entity_id, ticker, cik, confidence) VALUES
                (1, 'TBBK', '1295401', 0.6), (2, 'TBBK', '1295401', 0.6),
                (3, 'TBBK', '1295401', 0.6), (4, 'NVDA', '1045810', 0.6),
                (5, 'TBBK', '1295401', 0.98), (7, 'TBBK', '1295401', 0.6);
             INSERT INTO cross_signals (entity_id, ticker) VALUES (1, 'TBBK'), (3, 'TBBK'), (4, 'NVDA'), (7, 'TBBK');",
        )
        .unwrap();
        conn
    }

    #[test]
    fn recheck_moves_or_drops_old_contains_rows_once() {
        let conn = db();
        let map = sec();
        let index = SecIndex::new(&map);
        assert_eq!(recheck_contains_matches(&conn, &index).unwrap(), (1, 3));

        let rows: Vec<(i64, String)> = conn
            .prepare("SELECT entity_id, ticker FROM entity_tickers ORDER BY entity_id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(rows, vec![(3, "HBCP".into()), (4, "NVDA".into()), (5, "TBBK".into())]);

        // The 1864 Bancorp group has no ticker left; Home Bancorp's follows its entity.
        let canon = |id: i64| -> Option<String> {
            conn.query_row("SELECT ticker FROM entity_canonical WHERE id = ?1", [id], |r| r.get(0)).unwrap()
        };
        assert_eq!(canon(10), None);
        assert_eq!(canon(11).as_deref(), Some("HBCP"));
        // The group's CIK follows its ticker, so TBBK's next entity is not filed into it.
        let canon_cik = |id: i64| -> Option<String> {
            conn.query_row("SELECT cik FROM entity_canonical WHERE id = ?1", [id], |r| r.get(0)).unwrap()
        };
        assert_eq!(canon_cik(10), None);
        assert_eq!(canon_cik(11).as_deref(), Some("1436425"));
        assert_eq!(canon_cik(12).as_deref(), Some("1045810"));
        assert_eq!(canon(12).as_deref(), Some("NVDA"));
        let signal = |e: i64| -> Option<String> {
            conn.query_row("SELECT ticker FROM cross_signals WHERE entity_id = ?1", [e], |r| r.get(0)).unwrap()
        };
        assert_eq!(signal(1), None);
        assert_eq!(signal(3).as_deref(), Some("HBCP"));
        // An entity in no group: its own signal row loses the wrong ticker too.
        assert_eq!(signal(7), None);

        // Every remaining contains row is stamped, so a second pass has nothing to do.
        let unverified: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM entity_tickers WHERE confidence = 0.6 AND last_verified IS NULL",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(unverified, 0);
        assert_eq!(recheck_contains_matches(&conn, &index).unwrap(), (0, 0));
    }

    #[test]
    fn recheck_keeps_a_group_on_its_real_stock() {
        let conn = db();
        let mut map = sec();
        map.insert("patriot corp warrants".into(), ("PTACW".into(), "1990001".into()));
        let index = SecIndex::new(&map);
        conn.execute_batch(
            "INSERT INTO entity_canonical VALUES (20, 'EOSE', '1805077'), (21, 'TBBK', '1295401');
             INSERT INTO entities VALUES
                (30, 'Eos Energy Enterprises', 20), (31, 'Eos Energy Enterprises, Inc.  (CIK 0001805077)', 20),
                (32, 'Seneca Bancorp, Inc.  (SNNF)', 20),
                (40, 'Patriot Corp', 21), (41, 'Patriot Corp  (PTACW)', 21);
             INSERT INTO entity_tickers (entity_id, ticker, cik, confidence, last_verified) VALUES
                (30, 'EOSE', '1805077', 0.95, NULL),
                (31, 'EOSER', '1805077', 0.98, '2026-01-01 00:00:00'),
                (32, 'EOSE', '1805077', 0.6, NULL),
                (40, 'PTAC', '1990001', 0.95, NULL),
                (41, 'TBBK', '1295401', 0.6, NULL);
             INSERT INTO cross_signals (entity_id, ticker) VALUES
                (30, 'EOSE'), (32, 'EOSE'), (40, 'TBBK'), (41, 'TBBK');",
        )
        .unwrap();
        recheck_contains_matches(&conn, &index).unwrap();
        let canon = |id: i64| -> Option<String> {
            conn.query_row("SELECT ticker FROM entity_canonical WHERE id = ?1", [id], |r| r.get(0)).unwrap()
        };
        let signal = |e: i64| -> Option<String> {
            conn.query_row("SELECT ticker FROM cross_signals WHERE entity_id = ?1", [e], |r| r.get(0)).unwrap()
        };
        // A member moving off a wrong guess leaves the group on EOSE, which another member
        // still holds; an older 0.98 row for the rights (EOSER) does not take over.
        let moved: String = conn
            .query_row("SELECT ticker FROM entity_tickers WHERE entity_id = 32", [], |r| r.get(0))
            .unwrap();
        assert_eq!(moved, "SNNF");
        assert_eq!(canon(20).as_deref(), Some("EOSE"));
        assert_eq!(signal(30).as_deref(), Some("EOSE"));
        // Seneca is another filer: it leaves EOSE's group, so its mentions stop adding up
        // under EOSE; the next resolve files it by its own CIK. Eos's own members stay.
        let group_of = |e: i64| -> Option<i64> {
            conn.query_row("SELECT canonical_id FROM entities WHERE id = ?1", [e], |r| r.get(0)).unwrap()
        };
        assert_eq!(group_of(32), None);
        assert_eq!(group_of(30), Some(20));
        assert_eq!(group_of(31), Some(20));
        // Patriot's warrants are the same filer as the stock: they stay in its group.
        assert_eq!(group_of(41), Some(21));
        // The group's ticker is gone: the common stock beats the warrants this pass just
        // stamped at the same confidence.
        let warrant: String = conn
            .query_row("SELECT ticker FROM entity_tickers WHERE entity_id = 41", [], |r| r.get(0))
            .unwrap();
        assert_eq!(warrant, "PTACW");
        assert_eq!(canon(21).as_deref(), Some("PTAC"));
        assert_eq!(signal(40).as_deref(), Some("PTAC"));
        assert_eq!(signal(41).as_deref(), Some("PTAC"));
    }

    #[test]
    fn recheck_leaves_rows_it_cannot_show_wrong() {
        let map = sec();
        let index = SecIndex::new(&map);
        let wrong = |name: &str, t: &str, cik: &str| contains_row_wrong(name, t, Some(cik), &index);
        // The cached list keeps one ticker per name and misses some listings: a ticker it
        // cannot place is not a wrong one.
        assert!(!wrong("Toyota", "TM", "1094517"));
        // Right rows from the older substring matcher survive a comma in SEC's title.
        assert!(!wrong("Nvidia", "NVDA", "1045810"));
        assert!(!wrong("Home Bancorp", "HBCP", "1436425"));
        assert!(!wrong("Bank of America", "BAC", "70858"));
        assert!(wrong("Nvidiatech", "NVDA", "1045810"));
        assert!(!wrong("ROKU, INC  (ROKU)", "ROKU", "1428439"));
        // Units of the same filer, whose own ticker the list does not have.
        assert!(!wrong("ACP Holdings Acquisition Corp.  (ACGC)", "ACGCU", "2111542"));
        assert!(!wrong("ACP Holdings Acquisition Corp.  (ACGC)", "ACGCU", "0002111542"));
        // Own tickers unlisted and the row's ticker unlisted too: left alone, not guessed again.
        assert!(!wrong("Zeta Widgets Corp  (ZWID)", "ZWIDU", "999"));
        // Shown wrong.
        assert!(wrong("JACK IN THE BOX INC  (JACK)", "BOX", "1372612"));
        assert!(wrong("Hoyne Bancorp, Inc.", "TBBK", "1295401"));
        assert!(wrong("Commencement Bancorp, Inc.  (CIK 0002139373)", "TBBK", "1295401"));
        assert!(!wrong("UL Solutions Inc.  (CIK 0001901440)", "ULS", "0001901440"));
    }

    #[test]
    fn recheck_never_moves_units_to_warrants_of_the_same_filer() {
        // One filer, several listings; the cached list keeps whichever ticker its download
        // saw last under the title (here the warrants).
        let mut map = sec();
        map.insert("acp holdings acquisition corp".into(), ("ACGCW".into(), "2111542".into()));
        let index = SecIndex::new(&map);
        let conn = db();
        conn.execute_batch(
            "INSERT INTO entities VALUES (50, 'ACP Holdings Acquisition Corp  (ACGC)', NULL);
             INSERT INTO entity_tickers (entity_id, ticker, cik, confidence) VALUES (50, 'ACGCU', '2111542', 0.6);",
        )
        .unwrap();
        recheck_contains_matches(&conn, &index).unwrap();
        let t: String = conn
            .query_row("SELECT ticker FROM entity_tickers WHERE entity_id = 50", [], |r| r.get(0))
            .unwrap();
        assert_eq!(t, "ACGCU");
    }

    #[test]
    fn new_mappings_are_stamped_checked() {
        let conn = db();
        conn.execute("INSERT INTO entities VALUES (6, 'Seneca Bancorp, Inc.  (SNNF)', NULL)", []).unwrap();
        let map = sec();
        let n = map_with_sec(&conn, &[(6, "Seneca Bancorp, Inc.  (SNNF)".into())], &SecIndex::new(&map)).unwrap();
        assert_eq!(n, 1);
        let (t, stamped): (String, bool) = conn
            .query_row(
                "SELECT ticker, last_verified IS NOT NULL FROM entity_tickers WHERE entity_id = 6",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((t.as_str(), stamped), ("SNNF", true));
    }
}
