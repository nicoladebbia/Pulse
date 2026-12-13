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

    if unmapped.is_empty() {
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

    // Step 2: Download SEC company_tickers.json and match remaining (by name + CIK)
    if !still_unmapped.is_empty() {
        match download_sec_tickers() {
            Ok(sec_map) => {
                // Build reverse CIK→ticker map for CIK-bearing entity names
                let cik_map: std::collections::HashMap<String, (String, String)> = sec_map.values()
                    .filter(|(_, cik)| !cik.is_empty())
                    .map(|(ticker, cik)| (cik.clone(), (ticker.clone(), cik.clone())))
                    .collect();

                for (entity_id, name) in &still_unmapped {
                    // Try CIK extraction from entity name first (e.g. "UL Solutions Inc.  (CIK 0001901440)")
                    let mut found = false;
                    if let Some(cik_start) = name.to_lowercase().find("(cik") {
                        let cik_part = &name[cik_start..];
                        let cik_digits: String = cik_part.chars().filter(|c| c.is_ascii_digit()).collect();
                        // Entity names embed zero-padded 10-digit CIKs ("0001901440"),
                        // but SEC's company_tickers.json stores cik_str unpadded
                        // ("1901440"). Strip leading zeros so the lookup actually
                        // matches — without this, 0 of ~1,500 CIK-bearing entities map.
                        let cik_norm = cik_digits.trim_start_matches('0').to_string();
                        if !cik_norm.is_empty()
                            && let Some((ticker, cik)) = cik_map.get(&cik_norm) {
                                // CIK match = a government-registered identifier embedded in the
                                // entity name. Strongest possible signal → TOP of the ladder (0.98),
                                // above story-metadata (0.75) and every fuzzy name match.
                                conn.execute(
                                    "INSERT OR IGNORE INTO entity_tickers (entity_id, ticker, cik, confidence)
                                     VALUES (?1, ?2, ?3, 0.98)",
                                    rusqlite::params![entity_id, ticker, cik],
                                )?;
                                mapped += 1;
                                found = true;
                            }
                    }
                    if found { continue; }

                    if let Some((ticker, cik, confidence)) = resolve_ticker_sec(name, &sec_map) {
                        conn.execute(
                            "INSERT OR IGNORE INTO entity_tickers (entity_id, ticker, cik, confidence)
                             VALUES (?1, ?2, ?3, ?4)",
                            rusqlite::params![entity_id, ticker, cik, confidence],
                        )?;
                        mapped += 1;
                    }
                }
            }
            Err(e) => tracing::warn!("SEC ticker download failed (non-fatal): {}", e),
        }
    }

    Ok(mapped)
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

/// Resolve entity name to ticker using SEC data.
/// Tries: exact match → suffix-stripped match → word-boundary contains match.
pub(crate) fn resolve_ticker_sec(
    name: &str,
    sec_map: &std::collections::HashMap<String, (String, String)>,
) -> Option<(String, String, f64)> {
    // Strip CIK patterns like "(CIK 0001901440)" and clean up
    let cleaned = name
        .trim()
        .to_lowercase();
    let name_lower = if let Some(idx) = cleaned.find("(cik") {
        cleaned[..idx].trim().to_string()
    } else {
        cleaned
    };

    if name_lower.is_empty() || name_lower.len() < 2 {
        return None;
    }

    // 1. Exact name match against SEC company list. Strong, but below a CIK match (0.98) —
    // a name can collide, a CIK cannot. Was 1.0 (tied with story-metadata); now 0.95.
    if let Some((ticker, cik)) = sec_map.get(&name_lower) {
        return Some((ticker.clone(), cik.clone(), 0.95));
    }

    // 2. Strip common suffixes
    let suffixes = [
        " inc", " inc.", " corp", " corp.", " ltd", " ltd.", " llc",
        " co", " co.", " plc", " sa", " ag", " se", " nv",
        " holdings", " group", " technologies", " technology",
        " international", " solutions", " systems", " enterprises",
    ];
    let stripped = suffixes.iter().fold(name_lower.as_str(), |s, sfx| s.trim_end_matches(sfx)).trim();
    if stripped != name_lower && stripped.len() >= 3 {
        for (key, (ticker, cik)) in sec_map.iter() {
            let key_stripped = suffixes.iter().fold(key.as_str(), |s, sfx| s.trim_end_matches(sfx)).trim();
            if key_stripped == stripped {
                return Some((ticker.clone(), cik.clone(), 0.85));
            }
        }
    }

    // 3. Leading-words match that fits exactly one listed company (min 5 chars).
    fuzzy_sec_match(&name_lower, sec_map).map(|(ticker, cik)| (ticker, cik, 0.6))
}

/// Step 3 of `resolve_ticker_sec` (confidence 0.6), on leading words only. When the name
/// starts with listed companies' names, the longest of them must be one company ("morgan
/// stanley direct lending fund (msdl)" is MSDL, not Morgan Stanley); else the listed names
/// that start with the name must be one company. Two or more fitting is a guess: no match.
///
/// It used to take any SEC name holding the words anywhere, first hit in HashMap order: the
/// entity "SPACE" got York Space Systems' YSS ("york SPACE systems") and "Engineering" got
/// Omnitek Engineering's OMTK, and every name grouped with them then showed that ticker
/// (NASA on Signals as YSS). Backtest: research/entity-grouping/replay.py.
pub(crate) fn fuzzy_sec_match(
    name_lower: &str,
    sec_map: &std::collections::HashMap<String, (String, String)>,
) -> Option<(String, String)> {
    use std::collections::BTreeMap;
    if name_lower.len() < 5 {
        return None;
    }
    let nw = name_words(name_lower);
    let first = nw.first()?;
    // company (its CIK, or its ticker when the CIK is missing) -> (ticker, cik) of each name
    type Hits = BTreeMap<String, Vec<(String, String)>>;
    let mut inside: BTreeMap<usize, Hits> = BTreeMap::new(); // by the listed name's word count
    let mut longer: Hits = BTreeMap::new();
    for (key, (ticker, cik)) in sec_map {
        let kw = name_words(key);
        if kw.first() != Some(first) {
            continue;
        }
        let company = cik_norm(cik).unwrap_or_else(|| ticker.clone());
        let entry = (ticker.clone(), cik.clone());
        if kw.join(" ").len() >= 5 && starts_with_words(&nw, &kw) {
            inside.entry(kw.len()).or_default().entry(company).or_default().push(entry);
        } else if starts_with_words(&kw, &nw) {
            longer.entry(company).or_default().push(entry);
        }
    }
    let hits = match inside.pop_last() {
        Some((_, hits)) => hits,
        None => longer,
    };
    if hits.len() != 1 {
        return None;
    }
    let (_, mut names) = hits.into_iter().next()?;
    names.sort();
    names.into_iter().next()
}

/// The words of a name: lowercased, "(CIK …)" cut off, punctuation trimmed from each end of
/// every word, a leading "the" dropped ("The Tesla, Inc." -> ["tesla", "inc"]).
pub(crate) fn name_words(name: &str) -> Vec<String> {
    let lower = name.to_lowercase();
    let cut = match lower.find("(cik") {
        Some(i) => &lower[..i],
        None => lower.as_str(),
    };
    let mut words: Vec<String> = cut
        .split_whitespace()
        .map(|t| t.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect();
    // A leading "the" is not part of the name: "The Boeing Company" is Boeing Co.
    if words.len() > 1 && words[0] == "the" {
        words.remove(0);
    }
    words
}

/// Is `shorter` the leading run of whole words of `longer`?
pub(crate) fn starts_with_words(longer: &[String], shorter: &[String]) -> bool {
    !shorter.is_empty() && shorter.len() <= longer.len() && longer[..shorter.len()] == *shorter
}

/// A CIK without its leading zeros ("0000320193" -> "320193"); None when it has no digits.
pub(crate) fn cik_norm(raw: &str) -> Option<String> {
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    let trimmed = digits.trim_start_matches('0');
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// The CIK written in a name, as in "Apple Inc.  (CIK 0000320193)".
pub(crate) fn name_cik(name: &str) -> Option<String> {
    let lower = name.to_lowercase();
    lower.find("(cik").and_then(|i| {
        let rest = &lower[i..];
        let end = rest.find(')').unwrap_or(rest.len());
        cik_norm(&rest[..end])
    })
}

/// Suffixes `resolve_entities` strips before comparing names.
const GROUP_SUFFIXES: [&str; 27] = [
    " inc", " inc.", " corp", " corp.", " corporation", " ltd", " ltd.",
    " llc", " co", " co.", " plc", " sa", " ag", " se", " nv",
    " holdings", " group", " technologies", " technology",
    " international", " solutions", " systems", " enterprises",
    " company", " partners", " capital", " industries",
];

/// The name `resolve_entities` compares: lowercased, "(CIK …)" cut, suffixes stripped.
pub(crate) fn group_name(name: &str) -> String {
    let mut n = name.to_lowercase().trim().to_string();
    if let Some(idx) = n.find("(cik") {
        n = n[..idx].trim().to_string();
    }
    for suffix in &GROUP_SUFFIXES {
        n = n.trim_end_matches(suffix).to_string();
    }
    n.trim().to_string()
}

/// The SEC company list, indexed for "which listed companies does this name stand for".
pub(crate) struct SecNames {
    /// first word -> (words of a company's name with suffixes stripped, its CIK or a stand-in)
    by_first: std::collections::HashMap<String, Vec<(Vec<String>, String)>>,
}

impl SecNames {
    pub(crate) fn new(sec_map: &std::collections::HashMap<String, (String, String)>) -> Self {
        let mut by_first: std::collections::HashMap<String, Vec<(Vec<String>, String)>> =
            Default::default();
        for (key, (_, cik)) in sec_map {
            let w = name_words(&group_name(key));
            if let Some(first) = w.first().cloned() {
                let company = cik_norm(cik).unwrap_or_else(|| format!("?{}", w.join(" ")));
                by_first.entry(first).or_default().push((w, company));
            }
        }
        Self { by_first }
    }

    /// The listed companies a name stands for: the company whose own name it is (suffixes
    /// stripped), else every company whose name starts with it.
    fn denotes(&self, w: &[String]) -> std::collections::HashSet<String> {
        let Some(list) = w.first().and_then(|f| self.by_first.get(f)) else {
            return Default::default();
        };
        let exact: std::collections::HashSet<String> =
            list.iter().filter(|(tw, _)| tw.as_slice() == w).map(|(_, c)| c.clone()).collect();
        if !exact.is_empty() {
            return exact;
        }
        list.iter().filter(|(tw, _)| starts_with_words(tw, w)).map(|(_, c)| c.clone()).collect()
    }
}

/// May two names share a group by name? `c_norm`/`e_norm` are `group_name`s, the CIKs are
/// the company each side is known to be (written in the name, else its ticker mapping's).
///
/// Different CIKs never group by name. Names with the same words do. Otherwise the shorter
/// name must be the START of the longer one, and: with a CIK on both sides they must agree;
/// with CIK x on one side the shorter name must stand for exactly company x; with none it
/// must not stand for two or more listed companies ("united states" starts United States
/// Steel, United States Lime, …). It used to be any whole-word run either way, so "SPACE"
/// took in NASA, "Engineering" every engineering firm and "United States" a lime company,
/// each group then showing one member's ticker. Backtest: research/entity-grouping/replay.py.
pub(crate) fn name_match_allowed(
    c_norm: &str,
    e_norm: &str,
    c_cik: Option<&str>,
    e_cik: Option<&str>,
    sec: &SecNames,
) -> bool {
    let (a, b) = (name_words(c_norm), name_words(e_norm));
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if let (Some(x), Some(y)) = (c_cik, e_cik)
        && x != y
    {
        return false;
    }
    if a == b {
        return true;
    }
    let (short, long) = if a.len() <= b.len() { (&a, &b) } else { (&b, &a) };
    if short.join(" ").len() < 3 || !starts_with_words(long, short) {
        return false;
    }
    if c_cik.is_some() && e_cik.is_some() {
        return true;
    }
    let denotes = sec.denotes(short);
    match c_cik.or(e_cik) {
        Some(x) => denotes.len() == 1 && denotes.contains(x),
        None => denotes.len() <= 1,
    }
}

/// Two known companies that differ.
fn ciks_conflict(a: Option<&str>, b: Option<&str>) -> bool {
    matches!((a, b), (Some(x), Some(y)) if x != y)
}

/// Resolve entities to canonical records.
/// Merges duplicates like "NVIDIA Corp", "Nvidia", "NVIDIA CORPORATION" into one canonical entity.
/// Strategy: CIK match → ticker match → normalized name match → leading-words name match
/// (`name_match_allowed`). Before that, `prune_bad_groupings` takes apart links the older,
/// looser rule made. Needs the SEC company list (cached a week); without it the pass is
/// skipped, so a group is never decided without knowing which names are generic.
pub(crate) fn resolve_entities(db_path: &Path) -> anyhow::Result<usize> {
    let conn = rusqlite::Connection::open(db_path)?;
    crate::db::run_migrations(&conn)?;
    if !grouping_tables_exist(&conn)? {
        return Ok(0);
    }
    let sec_map = match download_sec_tickers() {
        Ok(m) if !m.is_empty() => m,
        Ok(_) => {
            tracing::warn!("Entity resolution skipped: the SEC company list is empty");
            return Ok(0);
        }
        Err(e) => {
            tracing::warn!("Entity resolution skipped: no SEC company list ({e})");
            return Ok(0);
        }
    };
    let sec = SecNames::new(&sec_map);
    match prune_bad_groupings(&conn, &sec, &sec_map) {
        Ok(p) if p.changed() => tracing::info!(
            "Entity groups repaired: {} guessed tickers dropped, {} names taken out of a group, {} group tickers corrected",
            p.tickers_dropped, p.links_removed, p.group_tickers_fixed
        ),
        Ok(_) => {}
        Err(e) => tracing::warn!("Entity group repair failed (non-fatal): {e}"),
    }
    resolve_entities_with(&conn, &sec)
}

fn grouping_tables_exist(conn: &rusqlite::Connection) -> anyhow::Result<bool> {
    let table_exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='entity_canonical')",
        [], |row| row.get(0),
    ).unwrap_or(false);
    if !table_exists { return Ok(false); }
    let mut stmt = conn.prepare("PRAGMA table_info(entities)")?;
    let col_exists = stmt.query_map([], |row| row.get::<_, String>(1))?
        .any(|r| r.as_deref() == Ok("canonical_id"));
    Ok(col_exists)
}

/// One canonical group as the matcher sees it.
struct Canon {
    id: i64,
    norm: String,
    ticker: Option<String>,
    cik: Option<String>,
    /// The company the group is known to be (normalized CIK), learned from its members.
    company: Option<String>,
}

pub(crate) fn resolve_entities_with(conn: &rusqlite::Connection, sec: &SecNames) -> anyhow::Result<usize> {
    if !grouping_tables_exist(conn)? {
        return Ok(0);
    }

    // Entities without a canonical_id. Topics and regulations are never grouped, so they are
    // left out here: they used to fill the whole 500 (1,300 of them sort first by mentions),
    // which stopped every other name from being grouped at all.
    // (id, name, type, ticker, cik)
    type Unresolved = (i64, String, String, Option<String>, Option<String>);
    let unresolved: Vec<Unresolved> = {
        let mut stmt = conn.prepare(
            "SELECT e.id, e.name, e.entity_type, et.ticker, et.cik
             FROM entities e
             LEFT JOIN entity_tickers et ON et.entity_id = e.id
             WHERE e.canonical_id IS NULL
               AND e.entity_type NOT IN ('topic', 'regulation')
             ORDER BY e.mention_count DESC
             LIMIT 500"
        )?;
        stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)))?
            .filter_map(|r| r.ok())
            .collect()
    };

    if unresolved.is_empty() { return Ok(0); }

    // Load existing canonical entities for matching. MUTABLE: canonicals created during this
    // loop are pushed back in (see the create branch) so a later entity in the SAME batch can
    // match one an earlier entity just created. Without this, "Arm" (entity 122) and "Arm
    // Holdings" (entity 21) split into two groups because 21 couldn't see the canonical 122 made.
    let mut canons: Vec<Canon> = {
        let mut stmt = conn.prepare(
            "SELECT id, canonical_name, ticker, cik FROM entity_canonical"
        )?;
        stmt.query_map([], |row| {
            let name: String = row.get(1)?;
            let cik: Option<String> = row.get(3)?;
            Ok(Canon {
                id: row.get(0)?,
                norm: group_name(&name),
                company: name_cik(&name).or_else(|| cik.as_deref().and_then(cik_norm)),
                ticker: row.get(2)?,
                cik,
            })
        })?
        .filter_map(|r| r.ok())
        .collect()
    };
    // Candidates by word, so each name is only compared with groups sharing a word.
    let mut by_word: std::collections::HashMap<String, Vec<usize>> = Default::default();
    let index_words = |norm: &str| -> std::collections::HashSet<String> {
        norm.split_whitespace().map(str::to_string).chain(name_words(norm)).collect()
    };
    for (i, c) in canons.iter().enumerate() {
        for w in index_words(&c.norm) {
            by_word.entry(w).or_default().push(i);
        }
    }

    let mut resolved = 0usize;

    for (entity_id, name, entity_type, ticker, entity_cik) in &unresolved {
        let name_norm = group_name(name);
        if name_norm.len() < 2 { continue; }
        let entity_cik = entity_cik.clone().filter(|c| !c.is_empty());
        let company = name_cik(name).or_else(|| entity_cik.as_deref().and_then(cik_norm));

        let mut matched: Option<usize> = None;

        // 1. Try CIK match (highest confidence)
        if let Some(ref cik) = entity_cik {
            matched = canons.iter().position(|c| c.cik.as_deref() == Some(cik.as_str()));
        }

        // 2. Try ticker match
        if matched.is_none()
            && let Some(t) = ticker {
                matched = canons.iter().position(|c| c.ticker.as_deref() == Some(t.as_str()));
            }

        // 3. Name match, in the order the groups were made: the same normalized name (unless
        // the two are known to be different companies), else `name_match_allowed`.
        if matched.is_none() {
            let mut candidates: Vec<usize> = index_words(&name_norm)
                .iter()
                .filter_map(|w| by_word.get(w))
                .flatten()
                .copied()
                .collect();
            candidates.sort_unstable();
            candidates.dedup();
            for i in candidates {
                let c = &canons[i];
                let same = c.norm == name_norm && !ciks_conflict(c.company.as_deref(), company.as_deref());
                if same || name_match_allowed(&c.norm, &name_norm, c.company.as_deref(), company.as_deref(), sec) {
                    matched = Some(i);
                    break;
                }
            }
        }

        // 4. No match — create a new canonical entity
        let mut matched_canonical_id: Option<i64> = matched.map(|i| canons[i].id);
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
                if let Some(i) = canons.iter().position(|c| c.id == new_cid) {
                    matched = Some(i);
                } else {
                    let norm = group_name(&canon_name);
                    let idx = canons.len();
                    for w in index_words(&norm) {
                        by_word.entry(w).or_default().push(idx);
                    }
                    canons.push(Canon {
                        id: new_cid,
                        norm,
                        ticker: ticker.clone(),
                        cik: entity_cik.clone(),
                        company: company.clone(),
                    });
                }
            }
        }

        // A group that learns its company (a member with a CIK) keeps it, so a different
        // company cannot join it by name later ("Apple" + Apple Inc. refuses Apple Hospitality).
        if let (Some(i), Some(co)) = (matched, company.as_ref())
            && canons[i].company.is_none()
        {
            canons[i].company = Some(co.clone());
            if canons[i].cik.is_none() {
                conn.execute(
                    "UPDATE entity_canonical SET cik = ?1 WHERE id = ?2 AND cik IS NULL",
                    rusqlite::params![co, canons[i].id],
                ).ok();
                canons[i].cik = Some(co.clone());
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

/// What `prune_bad_groupings` changed.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct GroupRepair {
    pub tickers_dropped: usize,
    pub links_removed: usize,
    pub group_tickers_fixed: usize,
}

impl GroupRepair {
    pub(crate) fn changed(&self) -> bool {
        self.tickers_dropped + self.links_removed + self.group_tickers_fixed > 0
    }
}

/// Take apart what the older, looser name rules built, so their wrong tickers leave Signals.
///
/// 1. A guessed ticker (confidence 0.6) that `fuzzy_sec_match` no longer gives is deleted
///    ("SPACE" -> YSS); the name is tried again by the next ticker mapping.
/// 2. A member stays in its group when it would join it today: the group's own name (the
///    same normalized name, no conflicting CIK), the group's CIK, `name_match_allowed`, or a
///    ticker carried by a member kept by those. Any other member is unlinked; the next
///    `resolve_entities_with` groups it again under the current rules.
/// 3. A group ticker no member carries any more becomes the best one left, else none, and
///    Signals rows follow (grouped rows from their group, unlinked ones from their own
///    mapping): NASA, whose group showed YSS, then shows no ticker.
///
/// A no-op once the data is clean, so it runs before every grouping pass.
pub(crate) fn prune_bad_groupings(
    conn: &rusqlite::Connection,
    sec: &SecNames,
    sec_map: &std::collections::HashMap<String, (String, String)>,
) -> anyhow::Result<GroupRepair> {
    let mut repair = GroupRepair::default();
    if !grouping_tables_exist(conn)? {
        return Ok(repair);
    }

    // 1. Guessed tickers the stricter match no longer gives.
    let guessed: Vec<(i64, String, String, Option<String>)> = {
        let mut stmt = conn.prepare(
            "SELECT et.entity_id, e.name, et.ticker, et.cik FROM entity_tickers et
             JOIN entities e ON e.id = et.entity_id
             WHERE ABS(et.confidence - 0.6) < 0.000001",
        )?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .filter_map(|r| r.ok())
            .collect()
    };
    let listed: std::collections::HashSet<String> = sec_map
        .values()
        .flat_map(|(t, c)| [Some(t.clone()), cik_norm(c)])
        .flatten()
        .collect();
    let mut dropped: Vec<i64> = Vec::new();
    for (entity_id, name, ticker, cik) in guessed {
        let lower = name.trim().to_lowercase();
        let lower = match lower.find("(cik") {
            Some(i) => lower[..i].trim().to_string(),
            None => lower,
        };
        let row_cik = cik.as_deref().and_then(cik_norm);
        let agrees = match fuzzy_sec_match(&lower, sec_map) {
            Some((t, c)) => match (cik_norm(&c), row_cik.as_ref()) {
                (Some(a), Some(b)) => a == *b,
                _ => t == ticker,
            },
            None => false,
        };
        // Dropped only when refuted: the company is still listed and the rule does not give
        // it for this name. A company gone from the list cannot be judged, so it stays.
        let company = row_cik.unwrap_or_else(|| ticker.clone());
        let keep = agrees || !listed.contains(&company);
        if !keep {
            repair.tickers_dropped += conn.execute(
                "DELETE FROM entity_tickers WHERE entity_id = ?1 AND ABS(confidence - 0.6) < 0.000001",
                [entity_id],
            )?;
            dropped.push(entity_id);
        }
    }

    // 2. Members that would not join their group today.
    struct Member {
        id: i64,
        canon: i64,
        norm: String,
        company: Option<String>,
        cik: Option<String>,
        ticker: Option<String>,
    }
    let members: Vec<Member> = {
        let mut stmt = conn.prepare(
            "SELECT e.id, e.canonical_id, e.name, et.ticker, et.cik FROM entities e
             LEFT JOIN entity_tickers et ON et.entity_id = e.id
             WHERE e.canonical_id IS NOT NULL",
        )?;
        stmt.query_map([], |r| {
            let name: String = r.get(2)?;
            let cik: Option<String> = r.get::<_, Option<String>>(4)?.filter(|c| !c.is_empty());
            Ok(Member {
                id: r.get(0)?,
                canon: r.get(1)?,
                norm: group_name(&name),
                company: name_cik(&name).or_else(|| cik.as_deref().and_then(cik_norm)),
                cik,
                ticker: r.get(3)?,
            })
        })?
        .filter_map(|r| r.ok())
        .collect()
    };
    let canons: std::collections::HashMap<i64, (String, Option<String>)> = {
        let mut stmt = conn.prepare("SELECT id, canonical_name, cik FROM entity_canonical")?;
        stmt.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get::<_, Option<String>>(2)?))))?
            .filter_map(|r| r.ok())
            .collect()
    };
    let mut by_canon: std::collections::HashMap<i64, Vec<&Member>> = Default::default();
    for m in &members {
        by_canon.entry(m.canon).or_default().push(m);
    }
    let mut unlink: Vec<i64> = Vec::new();
    for (cid, group) in &by_canon {
        let Some((cname, ccik)) = canons.get(cid) else { continue };
        let c_norm = group_name(cname);
        // The group's CIK counts only when its own name carries it: a CIK that came from a
        // wrong guess on the creator ("Engineering" had Omnitek's) must not hold members.
        let own_name = |m: &Member| m.norm == c_norm;
        let ccik_norm = ccik.as_deref().and_then(cik_norm);
        let cik_trusted = ccik_norm.is_some()
            && (name_cik(cname) == ccik_norm
                || group.iter().any(|m| own_name(m) && m.company == ccik_norm));
        let c_company = name_cik(cname).or(if cik_trusted { ccik_norm.clone() } else { None });
        let by_name = |m: &Member| {
            (own_name(m) && !ciks_conflict(c_company.as_deref(), m.company.as_deref()))
                || (cik_trusted && m.company.is_some() && m.company == ccik_norm)
                || name_match_allowed(&c_norm, &m.norm, c_company.as_deref(), m.company.as_deref(), sec)
        };
        let kept: Vec<bool> = group.iter().map(|m| by_name(m)).collect();
        let anchors: std::collections::HashSet<&str> = group
            .iter()
            .zip(&kept)
            .filter(|(_, k)| **k)
            .filter_map(|(m, _)| m.ticker.as_deref())
            .collect();
        for (m, k) in group.iter().zip(&kept) {
            let by_ticker = m.ticker.as_deref().is_some_and(|t| anchors.contains(t));
            if !*k && !by_ticker {
                unlink.push(m.id);
            }
        }
        // A CIK that no remaining member is, is dropped from the group (it would pull in that
        // company's names by CIK match).
        if ccik_norm.is_some() && !cik_trusted {
            let still = group.iter().zip(&kept).any(|(m, k)| {
                (*k || m.ticker.as_deref().is_some_and(|t| anchors.contains(t)))
                    && (m.company == ccik_norm || m.cik.as_deref().and_then(cik_norm) == ccik_norm)
            });
            if !still {
                conn.execute("UPDATE entity_canonical SET cik = NULL WHERE id = ?1", [cid])?;
            }
        }
    }
    // Groups touched: those that lost a member or a member's ticker.
    let mut touched: std::collections::BTreeSet<i64> = Default::default();
    let changed_ids: std::collections::HashSet<i64> = unlink.iter().chain(&dropped).copied().collect();
    for m in &members {
        if changed_ids.contains(&m.id) {
            touched.insert(m.canon);
        }
    }
    for id in &unlink {
        conn.execute("UPDATE entities SET canonical_id = NULL WHERE id = ?1", [id])?;
    }
    repair.links_removed = unlink.len();

    // 3. In those groups, a ticker no member carries any more becomes the best one left.
    for cid in &touched {
        repair.group_tickers_fixed += conn.execute(
            "UPDATE entity_canonical SET ticker = (
                SELECT et.ticker FROM entity_tickers et
                JOIN entities e ON e.id = et.entity_id
                WHERE e.canonical_id = entity_canonical.id
                ORDER BY et.confidence DESC, et.is_public DESC, et.last_verified DESC
                LIMIT 1
            ) WHERE id = ?1 AND ticker IS NOT NULL AND NOT EXISTS (
                SELECT 1 FROM entity_tickers et
                JOIN entities e ON e.id = et.entity_id
                WHERE e.canonical_id = entity_canonical.id AND et.ticker = entity_canonical.ticker
            )",
            [cid],
        )?;
        // Signals rows of the group's members that show a ticker the group no longer has
        // read the group's ticker (NULL when none). Rows without a ticker are left alone.
        conn.execute(
            "UPDATE cross_signals SET ticker = (
                SELECT ec.ticker FROM entity_canonical ec WHERE ec.id = ?1
            ) WHERE entity_id IN (SELECT id FROM entities WHERE canonical_id = ?1)
              AND ticker IS NOT NULL
              AND ticker IS NOT (SELECT ec.ticker FROM entity_canonical ec WHERE ec.id = ?1)",
            [cid],
        )?;
    }
    // Names now outside any group (just unlinked, or a dropped guess on an ungrouped name)
    // that show a ticker of their old group read their own mapping, or none.
    let mut alone: Vec<i64> = unlink.clone();
    alone.extend(dropped.iter().copied());
    alone.sort_unstable();
    alone.dedup();
    for id in &alone {
        conn.execute(
            "UPDATE cross_signals SET ticker = (
                SELECT ticker FROM entity_tickers WHERE entity_id = ?1
            ) WHERE entity_id = ?1
              AND (SELECT canonical_id FROM entities WHERE id = ?1) IS NULL
              AND ticker IS NOT NULL
              AND ticker IS NOT (SELECT ticker FROM entity_tickers WHERE entity_id = ?1)",
            [id],
        )?;
    }
    Ok(repair)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn sec_map() -> HashMap<String, (String, String)> {
        [
            ("york space systems inc.", "YSS", "2086587"),
            ("omnitek engineering corp", "OMTK", "1404804"),
            ("united states lime & minerals inc", "USLM", "82020"),
            ("united states steel corp", "X", "1163302"),
            ("united states oil fund, lp", "USO", "1327068"),
            ("qualcomm inc/de", "QCOM", "804328"),
            ("apple inc.", "AAPL", "320193"),
            ("apple hospitality reit, inc.", "APLE", "1418121"),
            ("morgan stanley", "MS", "895421"),
            ("morgan stanley direct lending fund", "MSDL", "1782524"),
            ("blackrock tcp capital corp.", "TCPC", "1370755"),
            ("boeing co", "BA", "12927"),
        ]
        .into_iter()
        .map(|(k, t, c)| (k.to_string(), (t.to_string(), c.to_string())))
        .collect()
    }

    fn db() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::run_migrations(&conn).unwrap();
        conn
    }

    fn entity(conn: &rusqlite::Connection, id: i64, name: &str, mentions: i64) {
        conn.execute(
            "INSERT INTO entities (id, name, name_normalized, entity_type, first_seen, last_seen, mention_count)
             VALUES (?1, ?2, lower(?2), 'company', '2026-12-01', '2026-12-12', ?3)",
            rusqlite::params![id, name, mentions],
        )
        .unwrap();
    }

    fn ticker(conn: &rusqlite::Connection, id: i64, t: &str, cik: &str, conf: f64) {
        conn.execute(
            "INSERT INTO entity_tickers (entity_id, ticker, cik, confidence) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![id, t, cik, conf],
        )
        .unwrap();
    }

    fn group_of(conn: &rusqlite::Connection, id: i64) -> Option<i64> {
        conn.query_row("SELECT canonical_id FROM entities WHERE id = ?1", [id], |r| r.get(0)).unwrap()
    }

    fn group_ticker(conn: &rusqlite::Connection, id: i64) -> Option<String> {
        conn.query_row(
            "SELECT ec.ticker FROM entities e JOIN entity_canonical ec ON ec.id = e.canonical_id WHERE e.id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap_or(None)
    }

    #[test]
    fn name_words_trim_punctuation_and_cik() {
        assert_eq!(name_words("Tesla, Inc.  (TSLA)  (CIK 0001318605)"), ["tesla", "inc", "tsla"]);
        assert_eq!(name_cik("Apple Inc.  (CIK 0000320193)").as_deref(), Some("320193"));
        assert_eq!(name_cik("Apple Inc."), None);
        assert_eq!(name_words("The Boeing Company"), ["boeing", "company"]);
        assert_eq!(name_words("The"), ["the"]);
    }

    #[test]
    fn fuzzy_ticker_needs_leading_words_and_one_company() {
        let m = sec_map();
        // A word in the middle of a listed name is no match: "SPACE" is not York Space Systems.
        assert_eq!(fuzzy_sec_match("space", &m), None);
        assert_eq!(fuzzy_sec_match("engineering", &m), None);
        // Several listed companies start with it: a guess, not a match.
        assert_eq!(fuzzy_sec_match("united states", &m), None);
        // One company fits.
        assert_eq!(fuzzy_sec_match("qualcomm", &m), Some(("QCOM".into(), "804328".into())));
        assert_eq!(
            fuzzy_sec_match("blackrock tcp capital corp.  (tcpc)", &m),
            Some(("TCPC".into(), "1370755".into()))
        );
        // The longest listed name the text starts with wins: the fund, not the bank.
        assert_eq!(
            fuzzy_sec_match("morgan stanley direct lending fund  (msdl)", &m),
            Some(("MSDL".into(), "1782524".into()))
        );
        assert_eq!(resolve_ticker_sec("SPACE", &m), None);
        assert_eq!(resolve_ticker_sec("Qualcomm", &m).map(|r| r.0), Some("QCOM".into()));
    }

    #[test]
    fn name_rule_keeps_brands_and_drops_shared_words() {
        let m = sec_map();
        let sec = SecNames::new(&m);
        let ok = |a: &str, b: &str, ca: Option<&str>, cb: Option<&str>| {
            name_match_allowed(&group_name(a), &group_name(b), ca, cb, &sec)
        };
        // The tester's cases.
        assert!(!ok("National Aeronautics and Space Administration", "SPACE", None, None));
        assert!(!ok("United States", "UNITED STATES LIME & MINERALS INC", None, Some("82020")));
        assert!(!ok("Engineering", "STRONGHOLD ENGINEERING INC", None, None));
        // A brand and its company's longer name still group.
        assert!(ok("Qualcomm", "Qualcomm Incorporated", None, None));
        assert!(ok("THE BOEING COMPANY", "Boeing", None, None));
        assert!(ok("Apple", "Apple Inc.  (CIK 0000320193)", None, Some("320193")));
        assert!(ok("MORGAN STANLEY", "MORGAN STANLEY  (MS, MS-PA)", None, Some("895421")));
        // A different company starting with the brand does not.
        assert!(!ok("Apple", "Apple Hospitality REIT, Inc.", None, Some("1418121")));
        assert!(!ok("MORGAN STANLEY", "Morgan Stanley Direct Lending Fund", Some("895421"), Some("1782524")));
        // Different CIKs never group by name, even with the same words.
        assert!(!ok("Sea Ltd", "SEA LTD", Some("1703399"), Some("1264806")));
        assert!(ok("Sea Ltd", "SEA LTD", Some("1703399"), Some("1703399")));
    }

    #[test]
    fn grouping_keeps_nasa_and_the_country_away_from_listed_tickers() {
        let conn = db();
        let sec = SecNames::new(&sec_map());
        entity(&conn, 1, "National Aeronautics and Space Administration", 156);
        entity(&conn, 2, "United States", 14);
        entity(&conn, 3, "SPACE", 1);
        entity(&conn, 4, "UNITED STATES LIME & MINERALS INC  (CIK 0000082020)", 1);
        entity(&conn, 5, "Apple", 50);
        entity(&conn, 6, "Apple Hospitality REIT, Inc.  (CIK 0001418121)", 3);
        entity(&conn, 7, "Apple Inc.  (CIK 0000320193)", 2);
        ticker(&conn, 4, "USLM", "82020", 0.98);
        ticker(&conn, 6, "APLE", "1418121", 0.98);
        ticker(&conn, 7, "AAPL", "320193", 0.98);
        resolve_entities_with(&conn, &sec).unwrap();

        assert_ne!(group_of(&conn, 1), group_of(&conn, 3));
        assert_eq!(group_ticker(&conn, 1), None);
        assert_ne!(group_of(&conn, 2), group_of(&conn, 4));
        assert_eq!(group_ticker(&conn, 2), None);
        assert_eq!(group_ticker(&conn, 4).as_deref(), Some("USLM"));
        // Apple takes Apple Inc., not Apple Hospitality.
        assert_eq!(group_of(&conn, 5), group_of(&conn, 7));
        assert_ne!(group_of(&conn, 5), group_of(&conn, 6));
        assert_eq!(group_ticker(&conn, 5).as_deref(), Some("AAPL"));
    }

    #[test]
    fn grouping_skips_topics_so_other_names_still_get_grouped() {
        let conn = db();
        let sec = SecNames::new(&sec_map());
        for i in 0..600 {
            conn.execute(
                "INSERT INTO entities (id, name, name_normalized, entity_type, first_seen, last_seen, mention_count)
                 VALUES (?1, ?2, ?2, 'topic', '2026-12-01', '2026-12-12', 1000)",
                rusqlite::params![1000 + i, format!("topic {i}")],
            )
            .unwrap();
        }
        entity(&conn, 1, "Qualcomm", 5);
        assert_eq!(resolve_entities_with(&conn, &sec).unwrap(), 1);
        assert!(group_of(&conn, 1).is_some());
    }

    #[test]
    fn repair_takes_space_out_of_nasa_and_clears_yss_from_signals() {
        let conn = db();
        let m = sec_map();
        let sec = SecNames::new(&m);
        // The state the old rules left: SPACE guessed YSS, NASA grouped with it, Signals shows YSS.
        entity(&conn, 1, "National Aeronautics and Space Administration", 156);
        entity(&conn, 2, "SPACE", 1);
        entity(&conn, 3, "Qualcomm Incorporated", 9);
        entity(&conn, 4, "Qualcomm", 2);
        entity(&conn, 5, "TruBridge, Inc.  (TBRG)", 1);
        ticker(&conn, 2, "YSS", "2086587", 0.6);
        ticker(&conn, 4, "QCOM", "804328", 0.6);
        // A company no longer in the SEC list: its old guess cannot be judged, so it stays.
        ticker(&conn, 5, "TBRG", "1169445", 0.6);
        conn.execute_batch(
            "INSERT INTO entity_canonical (id, canonical_name, ticker) VALUES
                (10, 'National Aeronautics and Space Administration', 'YSS'),
                (11, 'Qualcomm Incorporated', 'QCOM');
             UPDATE entities SET canonical_id = 10 WHERE id IN (1, 2);
             UPDATE entities SET canonical_id = 11 WHERE id IN (3, 4);
             INSERT INTO cross_signals (entity_id, ticker, compound_score, government_signal)
                VALUES (1, 'YSS', 0.158, 0.6), (2, 'YSS', 0.02, 0), (3, 'QCOM', 0.1, 0);",
        )
        .unwrap();

        let r = prune_bad_groupings(&conn, &sec, &m).unwrap();
        assert_eq!(r, GroupRepair { tickers_dropped: 1, links_removed: 1, group_tickers_fixed: 1 });
        assert_eq!(group_of(&conn, 1), Some(10));
        assert_eq!(group_of(&conn, 2), None);
        assert_eq!(group_ticker(&conn, 1), None);
        let shown = |id: i64| -> Option<String> {
            conn.query_row("SELECT ticker FROM cross_signals WHERE entity_id = ?1", [id], |r| r.get(0)).unwrap()
        };
        assert_eq!(shown(1), None);
        assert_eq!(shown(2), None);
        // A right guess and its group are left alone.
        assert_eq!(group_of(&conn, 4), Some(11));
        assert_eq!(shown(3).as_deref(), Some("QCOM"));
        let kept: i64 = conn
            .query_row("SELECT COUNT(*) FROM entity_tickers WHERE entity_id = 5", [], |r| r.get(0))
            .unwrap();
        assert_eq!(kept, 1);

        // Clean data: the repair changes nothing the second time, and SPACE regroups alone.
        assert_eq!(prune_bad_groupings(&conn, &sec, &m).unwrap(), GroupRepair::default());
        resolve_entities_with(&conn, &sec).unwrap();
        assert_ne!(group_of(&conn, 2), Some(10));
        assert_eq!(group_ticker(&conn, 1), None);
    }

    #[test]
    fn repair_drops_a_group_cik_that_came_from_a_wrong_guess() {
        let conn = db();
        let m = sec_map();
        let sec = SecNames::new(&m);
        entity(&conn, 1, "Engineering", 2);
        entity(&conn, 2, "STRONGHOLD ENGINEERING INC", 2);
        entity(&conn, 3, "JACOBS ENGINEERING GROUP INC.", 2);
        ticker(&conn, 1, "OMTK", "1404804", 0.6);
        ticker(&conn, 3, "J", "52988", 0.95);
        conn.execute_batch(
            "INSERT INTO entity_canonical (id, canonical_name, ticker, cik) VALUES (20, 'Engineering', 'OMTK', '1404804');
             UPDATE entities SET canonical_id = 20;",
        )
        .unwrap();
        prune_bad_groupings(&conn, &sec, &m).unwrap();
        assert_eq!(group_of(&conn, 1), Some(20));
        assert_eq!(group_of(&conn, 2), None);
        assert_eq!(group_of(&conn, 3), None);
        assert_eq!(group_ticker(&conn, 1), None);
        let cik: Option<String> =
            conn.query_row("SELECT cik FROM entity_canonical WHERE id = 20", [], |r| r.get(0)).unwrap();
        assert_eq!(cik, None);
    }
}
