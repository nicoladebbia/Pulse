use crate::sources::RawArticle;
use sha2::{Digest, Sha256};
use std::collections::HashSet;

// Superseded by the dedup performed inside the pipeline; kept because its tests below
// still pin the similarity behaviour that logic relies on.
#[allow(dead_code)]
pub fn deduplicate(articles: Vec<RawArticle>) -> Vec<RawArticle> {
    deduplicate_with_history(articles, HashSet::new(), Vec::new())
}

/// Deduplicate articles, also checking against historical url_hashes and titles
/// from previous briefings (typically the last 7 days).
/// Uses O(n) hash-based dedup: URL hash + exact title hash + word-set hash.
pub fn deduplicate_with_history(
    articles: Vec<RawArticle>,
    historical_url_hashes: HashSet<String>,
    historical_titles: Vec<String>,
) -> Vec<RawArticle> {
    let total = articles.len();
    let mut seen_urls: HashSet<String> = historical_url_hashes;
    let mut seen_exact_titles: HashSet<String> = HashSet::new();
    let mut seen_word_sets: HashSet<String> = HashSet::new();
    let mut result = Vec::new();

    // Pre-hash historical titles into both sets
    for title in &historical_titles {
        let normalized = normalize_title(title);
        seen_exact_titles.insert(normalized.clone());
        seen_word_sets.insert(word_set_hash(&normalized));
    }

    for article in articles {
        let url_hash = hash_url(&article.url);
        let title_normalized = normalize_title(&article.title);

        // Skip exact URL duplicates (including from previous days)
        if seen_urls.contains(&url_hash) {
            continue;
        }

        // Skip exact title duplicates (fast O(1) check)
        if seen_exact_titles.contains(&title_normalized) {
            continue;
        }

        // Skip near-duplicate titles via word-set hash (O(1) check)
        // Catches reworded titles like "Apple reports Q4" vs "Q4 reported by Apple"
        let ws_hash = word_set_hash(&title_normalized);
        if seen_word_sets.contains(&ws_hash) {
            continue;
        }

        seen_urls.insert(url_hash);
        seen_exact_titles.insert(title_normalized.clone());
        seen_word_sets.insert(ws_hash);
        result.push(article);
    }

    let historical_filtered = total - result.len();
    tracing::info!("Dedup: {} -> {} articles ({} filtered as duplicates)", total, result.len(), historical_filtered);

    result
}

/// Load recent url_hashes and normalized titles from the database for cross-day dedup.
/// Returns (url_hashes, normalized_titles) from the last `days` days.
pub fn load_recent_hashes(conn: &rusqlite::Connection, days: i64) -> (HashSet<String>, Vec<String>) {
    let offset = format!("-{days} days");

    let mut url_hashes = HashSet::new();
    let mut titles = Vec::new();

    // Load from stories table
    if let Ok(mut stmt) = conn.prepare(
        "SELECT s.url_hash, s.original_title FROM stories s
         JOIN briefings b ON b.id = s.briefing_id
         WHERE b.date >= date('now', ?1)"
    )
        && let Ok(rows) = stmt.query_map([&offset], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        }) {
            for row in rows.flatten() {
                url_hashes.insert(row.0);
                titles.push(normalize_title(&row.1));
            }
        }

    // Load from freedom_stories table
    if let Ok(mut stmt) = conn.prepare(
        "SELECT fs.url_hash, fs.original_title FROM freedom_stories fs
         JOIN briefings b ON b.id = fs.briefing_id
         WHERE b.date >= date('now', ?1)"
    )
        && let Ok(rows) = stmt.query_map([&offset], |row| {
            Ok((
                row.get::<_, Option<String>>(0)?.unwrap_or_default(),
                row.get::<_, Option<String>>(1)?.unwrap_or_default(),
            ))
        }) {
            for row in rows.flatten() {
                if !row.0.is_empty() {
                    url_hashes.insert(row.0);
                }
                if !row.1.is_empty() {
                    titles.push(normalize_title(&row.1));
                }
            }
        }

    // Articles folded into another story of the daily briefing (other outlets'
    // copies of the same news) are not rows of `stories`; their links and titles
    // are kept as that story's extra sources. Without them a folded article would
    // come back the next day as if it were new.
    if let Ok(mut stmt) = conn.prepare(
        "SELECT ss.article_url, ss.original_title FROM story_sources ss
         JOIN stories s ON s.id = ss.story_id
         JOIN briefings b ON b.id = s.briefing_id
         WHERE ss.is_primary = 0 AND b.date >= date('now', ?1)"
    )
        && let Ok(rows) = stmt.query_map([&offset], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        }) {
            for (url, title) in rows.flatten() {
                if !url.is_empty() {
                    url_hashes.insert(hash_url(&url));
                }
                if let Some(title) = title.filter(|t| !t.is_empty()) {
                    titles.push(normalize_title(&title));
                }
            }
        }

    // The same for the freedoms briefing, whose stories have a table of their own.
    if let Ok(mut stmt) = conn.prepare(
        "SELECT fss.article_url, fss.original_title FROM freedom_story_sources fss
         JOIN freedom_stories fs ON fs.id = fss.freedom_story_id
         JOIN briefings b ON b.id = fs.briefing_id
         WHERE b.date >= date('now', ?1)"
    )
        && let Ok(rows) = stmt.query_map([&offset], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        }) {
            for (url, title) in rows.flatten() {
                if !url.is_empty() {
                    url_hashes.insert(hash_url(&url));
                }
                if !title.is_empty() {
                    titles.push(normalize_title(&title));
                }
            }
        }

    tracing::info!("Loaded {} historical URL hashes and {} titles for cross-day dedup", url_hashes.len(), titles.len());
    (url_hashes, titles)
}

fn hash_url(url: &str) -> String {
    let normalized = url
        .trim()
        .trim_end_matches('/')
        .to_lowercase()
        .split('?')
        .next()
        .unwrap_or(url)
        .to_string();

    let mut hasher = Sha256::new();
    hasher.update(normalized.as_bytes());
    format!("{:x}", hasher.finalize())
}

fn normalize_title(title: &str) -> String {
    title
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Hash based on sorted unique content words (ignoring stop words + word order).
/// "Apple reports Q4 earnings" and "Q4 earnings reported by Apple" → same hash.
/// Words that say nothing about which story a title is. Shared by the word-set
/// hash and the near-same headline check so both ignore the same words.
const STOP_WORDS: &[&str] = &[
    "a", "an", "the", "and", "or", "but", "in", "on", "at", "to", "for",
    "of", "with", "by", "from", "is", "are", "was", "were", "be", "been",
    "has", "have", "had", "do", "does", "did", "will", "would", "could",
    "should", "may", "might", "can", "shall", "not", "no", "its", "it",
    "this", "that", "as", "up", "out", "about", "into", "over", "after",
    "says", "said", "new", "how", "what", "why", "who", "when", "where",
];

fn word_set_hash(normalized_title: &str) -> String {
    let mut words: Vec<&str> = normalized_title
        .split_whitespace()
        .filter(|w| w.len() >= 3 && !STOP_WORDS.contains(w))
        .collect();
    words.sort_unstable();
    words.dedup();

    // Need at least 3 content words for a meaningful hash
    if words.len() < 3 {
        return format!("__short_{}", normalized_title);
    }

    let mut hasher = Sha256::new();
    hasher.update(words.join(" ").as_bytes());
    format!("{:x}", hasher.finalize())
}

/// Returns the SHA-256 hash of a normalized URL (for DB storage)
pub fn url_hash(url: &str) -> String {
    hash_url(url)
}

/// Returns a hash for near-title matching (for DB storage)
pub fn title_hash(title: &str) -> String {
    let normalized = normalize_title(title);
    let mut hasher = Sha256::new();
    hasher.update(normalized.as_bytes());
    format!("{:x}", hasher.finalize())
}

/// Two headlines count as the same story when at least this share of their
/// content words is common to both (shared / all distinct words)...
pub const NEAR_SAME_SHARE: f64 = 0.5;
/// ...and at least this many content words are shared, so two short headlines
/// that happen to share a name ("Miami Heat win", "Miami Heat lose") stay apart.
pub const NEAR_SAME_MIN_SHARED: usize = 3;

/// The content words of a headline: lower-cased, punctuation dropped, stop
/// words and words under three letters left out, and a plural or verb ending
/// trimmed so "Approves" and "Approved" meet as "approv".
///
/// Calibrated on the November 2026 daily briefings (7,010 news stories): at
/// [`NEAR_SAME_SHARE`] 0.5 with [`NEAR_SAME_MIN_SHARED`] 3 the pairs it joins are
/// rewrites of one event ("OpenAI Secures $11 B Funding, Valuing Company at
/// $1.25 Trillion" / "OpenAI Secures $11 B in New Funding, Valuation Hits $1.25
/// Trillion"); from 0.4 to 0.5 it starts joining different articles on one
/// topic (two separate Art Basel buying guides), so the bar stays at 0.5.
pub fn headline_words(headline: &str) -> HashSet<String> {
    normalize_title(headline)
        .split_whitespace()
        .filter(|w| w.chars().count() >= 3 && !STOP_WORDS.contains(w))
        .map(stem)
        .collect()
}

/// True when two headlines' content words (from [`headline_words`]) make them
/// the same story told twice. Identical headlines are not special-cased here;
/// callers compare [`title_hash`] first.
pub fn near_same_headline(a: &HashSet<String>, b: &HashSet<String>) -> bool {
    let shared = a.intersection(b).count();
    if shared < NEAR_SAME_MIN_SHARED {
        return false;
    }
    let all = a.union(b).count();
    all > 0 && shared as f64 / all as f64 >= NEAR_SAME_SHARE
}

/// Italian words that say nothing about which story a title is: articles,
/// prepositions and their joined forms, conjunctions and a few common verbs.
/// Only used for Italian original titles ([`original_title_words`]); ANSA's
/// rewrites of one event differ mostly in these ("all'Asl" / "alla Asl2").
const IT_STOP_WORDS: &[&str] = &[
    "il", "lo", "la", "gli", "le", "un", "uno", "una", "di", "da", "in", "con",
    "su", "per", "tra", "fra", "del", "dello", "della", "dei", "degli", "delle",
    "al", "allo", "alla", "ai", "agli", "alle", "dal", "dallo", "dalla", "dai",
    "dagli", "dalle", "nel", "nello", "nella", "nei", "negli", "nelle", "sul",
    "sullo", "sulla", "sui", "sugli", "sulle", "col", "coi", "ed", "ma", "che",
    "chi", "non", "più", "piu", "era", "sono", "ha", "hanno", "anche", "come",
    "dopo", "prima", "se", "si", "ci", "vi", "ne", "mi", "ti", "questo",
    "questa", "quello", "quella", "suo", "sua", "suoi", "sue", "loro",
    // Elided forms, once the apostrophe splits them off ("all'", "dell'", "quest'").
    "all", "dall", "dell", "nell", "sull", "quest", "quell",
];

/// The content words of an article's original title, for the repeat check of
/// the daily briefing (`pipeline::collapse`). Like [`headline_words`], except
/// that an apostrophe splits a word (Italian "all'Asl" is "all" + "asl", "Nvidia's"
/// is "nvidia") and Italian titles (`language` "it") also drop Italian stop words.
pub fn original_title_words(title: &str, language: &str) -> HashSet<String> {
    let italian = language.eq_ignore_ascii_case("it");
    let spaced: String = title
        .chars()
        .map(|c| if matches!(c, '\'' | '\u{2019}' | '\u{2018}' | '`') { ' ' } else { c })
        .collect();
    normalize_title(&spaced)
        .split_whitespace()
        .filter(|w| {
            w.chars().count() >= 3
                && !STOP_WORDS.contains(w)
                && !(italian && IT_STOP_WORDS.contains(w))
        })
        .map(stem)
        .collect()
}

/// The numbers written in a title ("20", "1.25", "3,4"), for telling apart
/// titles of one series that differ only in a figure ("Serie A: Frosinone-Parma
/// alle 15" / "Torino-Lazio alle 18", "20% Off" / "40% Off"). Years (1900-2099)
/// are left out: every page of a series carries the same one ("December 2026").
pub fn title_numbers(title: &str) -> HashSet<String> {
    let chars: Vec<char> = title.chars().collect();
    let mut out = HashSet::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i].is_ascii_digit() {
            i += 1;
        }
        // Decimal or thousands separators between digits belong to the number.
        while i + 1 < chars.len() && matches!(chars[i], '.' | ',') && chars[i + 1].is_ascii_digit() {
            i += 1;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
        }
        let number: String = chars[start..i].iter().collect();
        let year = number.len() == 4 && (number.starts_with("19") || number.starts_with("20"));
        if !year {
            out.insert(number);
        }
    }
    out
}

/// Trims one common English ending, only from words long enough to keep a
/// stem of four letters or more ("sues" stays, "approves" becomes "approv").
fn stem(word: &str) -> String {
    for suffix in ["ing", "ed", "es", "s"] {
        if word.chars().count() > suffix.len() + 3
            && let Some(stem) = word.strip_suffix(suffix)
        {
            return stem.to_string();
        }
    }
    word.to_string()
}

#[cfg(test)]
mod near_same_tests {
    use super::*;

    fn same(a: &str, b: &str) -> bool {
        near_same_headline(&headline_words(a), &headline_words(b))
    }

    #[test]
    fn rewrites_of_one_event_are_the_same_story() {
        // Real pairs from the November 2026 briefings.
        assert!(same(
            "OpenAI Secures $11 B Funding, Valuing Company at $1.25 Trillion",
            "OpenAI Secures $11 B in New Funding, Valuation Hits $1.25 Trillion",
        ));
        assert!(same(
            "SpaceX Secures FCC Approval for 1 Million Orbital Data Center Satellites",
            "SpaceX Approved for One Million Satellites to Build Orbital Data Centers",
        ));
        assert!(same(
            "Nvidia Board Unanimously Reinstates Jensen Huang as CEO",
            "Nvidia Reinstates Jensen Huang as CEO After 11-Day Removal",
        ));
    }

    #[test]
    fn two_articles_on_one_topic_stay_apart() {
        // Different guides to the same fair: the calibration's first false match below 0.5.
        assert!(!same(
            "Art Basel Miami Beach Guide: Finding Art Under $20k",
            "Art Basel Miami Beach Navigation Guide for Tech Founders",
        ));
        assert!(!same(
            "Miami Art Week Highlights Landmark Exhibitions and AI-Driven Installations",
            "Private Exhibitions Flourish at Miami Art Week",
        ));
    }

    #[test]
    fn fewer_than_three_shared_words_never_match() {
        // Two of two content words shared is a full overlap, but too little to go on.
        assert!(!same("Miami Heat Win", "Miami Heat Lose"));
        assert!(!same("Heat Win", "Heat Win Again"));
    }

    #[test]
    fn word_order_case_and_endings_do_not_matter() {
        assert!(same(
            "FCC Approves SpaceX Satellite Plan",
            "SpaceX satellite plan approved by the FCC",
        ));
    }

    #[test]
    fn original_titles_split_elisions_and_drop_italian_stop_words() {
        let w = original_title_words("Attacco informatico all'Asl di Savona, rubati dati dei pazienti", "it");
        for word in ["attacco", "informatico", "asl", "savona", "rubati", "dati", "pazienti"] {
            assert!(w.contains(word), "{word} missing from {w:?}");
        }
        for word in ["all", "dei", "allasl"] {
            assert!(!w.contains(word), "{word} kept in {w:?}");
        }
        // English titles keep Italian-looking words and lose the possessive.
        let en = original_title_words("Nvidia\u{2019}s board meets della team", "en");
        assert!(en.contains("nvidia") && en.contains("della"), "{en:?}");
    }

    #[test]
    fn title_numbers_keep_decimals_and_drop_words() {
        let n = title_numbers("OpenAI raises $1.25 trillion, 20% off, Serie A alle 20.45 and 3,4 more");
        let want: HashSet<String> = ["1.25", "20", "20.45", "3,4"].iter().map(|s| s.to_string()).collect();
        assert_eq!(n, want);
        assert!(title_numbers("No figures here.").is_empty());
        assert_eq!(title_numbers("10.000.000 euro"), ["10.000.000".to_string()].into_iter().collect());
        assert_eq!(title_numbers("Ends with 7."), ["7".to_string()].into_iter().collect());
        // A year is not a figure that tells two pages of a series apart.
        assert_eq!(title_numbers("50% Off DoorDash Promo Code | December 2026"), ["50".to_string()].into_iter().collect());
        assert!(title_numbers("Hilton to open in 2027").is_empty());
    }

    #[test]
    fn stems_keep_short_words_whole() {
        assert_eq!(stem("sues"), "sues");
        assert_eq!(stem("approves"), "approv");
        assert_eq!(stem("approved"), "approv");
        assert_eq!(stem("launching"), "launch");
        assert_eq!(stem("chips"), "chip");
    }
}
