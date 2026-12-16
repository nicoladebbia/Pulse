use super::RawArticle;
use serde::Deserialize;

#[derive(Deserialize)]
struct HNResponse {
    hits: Vec<HNHit>,
}

#[derive(Deserialize)]
struct HNHit {
    title: Option<String>,
    url: Option<String>,
    #[serde(rename = "objectID")]
    object_id: String,
    points: Option<u32>,
    created_at: Option<String>,
}

const ENDPOINTS: &[(&str, &str)] = &[
    ("tech", "https://hn.algolia.com/api/v1/search?tags=front_page&hitsPerPage=30"),
    // `/search` ranks across all time, and without `optionalWords` a story had
    // to contain all five words, so only years-old posts matched. Any one word
    // is enough now; `endpoint_url` adds the freshness and points window.
    ("ai", "https://hn.algolia.com/api/v1/search?query=AI+LLM+GPT+Claude+Anthropic&optionalWords=AI,LLM,GPT,Claude,Anthropic&tags=story&hitsPerPage=20"),
];

/// A Hacker News story older than this is not today's news (the same cut the
/// freedoms run gives its news).
const MAX_AGE_HOURS: i64 = 72;
/// A story on a keyword search needs this many points: with any one word
/// enough, a barely-voted post that mentions "AI" once would otherwise fill
/// the list.
const MIN_SEARCH_POINTS: u32 = 20;

/// The address asked for one endpoint at `now`. Keyword searches get a
/// created-at and points window; the front page is already today's.
fn endpoint_url(url: &str, now: chrono::DateTime<chrono::Utc>) -> String {
    if url.contains("tags=front_page") {
        return url.to_string();
    }
    let since = (now - chrono::Duration::hours(MAX_AGE_HOURS)).timestamp();
    // `>` written as %3E: Algolia answers a bare one with an error page.
    format!("{url}&numericFilters=created_at_i%3E{since},points%3E{}", MIN_SEARCH_POINTS - 1)
}

/// Whether a hit's `created_at` is inside the window. A missing or unreadable
/// date keeps the story, as the freedoms cut does.
fn is_fresh(created_at: Option<&str>, now: chrono::DateTime<chrono::Utc>) -> bool {
    match created_at.map(chrono::DateTime::parse_from_rfc3339) {
        Some(Ok(dt)) => dt.with_timezone(&chrono::Utc) >= now - chrono::Duration::hours(MAX_AGE_HOURS),
        _ => true,
    }
}

pub async fn fetch() -> anyhow::Result<Vec<RawArticle>> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .connect_timeout(std::time::Duration::from_secs(10))
        .build()?;
    let mut articles = Vec::new();

    let now = chrono::Utc::now();
    for (sector, url) in ENDPOINTS {
        let url = endpoint_url(url, now);
        let fetch = fetch_endpoint(&client, sector, &url, now);
        let name = format!("Hacker News ({sector})");
        match crate::feed_runs::watch(feed_id(sector), "hacker_news", &name, sector, fetch).await {
            Ok(a) => articles.extend(a),
            Err(e) => tracing::warn!("HN fetch error for {}: {}", sector, e),
        }
    }

    // Exclusive route: productivity-adjacent HN stories move from tech/ai
    // to freedom_time (not duplicated). Keeps the freedom feed fresh
    // with real tech productivity signal without polluting tech sector.
    let mut retagged = 0;
    for article in &mut articles {
        if is_productivity_story(&article.title) {
            article.sector = "freedom_time".to_string();
            retagged += 1;
        }
    }
    if retagged > 0 {
        tracing::info!("HN: retagged {} productivity stories to freedom_time", retagged);
    }

    Ok(articles)
}

fn is_productivity_story(title: &str) -> bool {
    let t = title.to_lowercase();
    const KEYWORDS: &[&str] = &[
        "productiv", "automat", "async work", "async communication",
        "deep work", "solopren", "indie hacker", "notion", "obsidian",
        "todo app", "calendar", "pomodoro", "time management",
        "focus app", "distraction", "workflow automat", "zapier",
        "n8n", "second brain", "pkm", "task management",
    ];
    KEYWORDS.iter().any(|k| t.contains(k))
}

/// The id an endpoint's articles carry, and its row in `feed_runs`.
fn feed_id(sector: &str) -> String {
    format!("hn_{sector}")
}

async fn fetch_endpoint(
    client: &reqwest::Client,
    sector: &str,
    url: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> anyhow::Result<(Vec<RawArticle>, usize)> {
    super::API_CALLS.hacker_news.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let resp: HNResponse = client
        .get(url)
        .send()
        .await?
        .json()
        .await?;
    let entries = resp.hits.len();

    let articles: Vec<RawArticle> = resp
        .hits
        .into_iter()
        // Belt and braces: the search window already asks for this, and a
        // front-page story is never this old.
        .filter(|hit| is_fresh(hit.created_at.as_deref(), now))
        .filter_map(|hit| {
            let title = hit.title?;
            let url = hit.url.unwrap_or_else(|| {
                format!("https://news.ycombinator.com/item?id={}", hit.object_id)
            });

            Some(RawArticle {
                title,
                url,
                source_name: "Hacker News".to_string(),
                source_url: "https://news.ycombinator.com".to_string(),
                published_at: hit.created_at,
                content_snippet: format!("{} points", hit.points.unwrap_or(0)),
                sector: sector.to_string(),
                feed_id: feed_id(sector),
                language: "en".to_string(),
                source_type: "news".to_string(),
                financial_metadata: None,
            })
        })
        // A paid piece someone posted (The Register's `sponsored-…` features).
        .filter(|a| !super::sponsored::is_sponsored_link(&a.url))
        .collect();

    tracing::info!("Fetched {} articles from HN ({})", articles.len(), sector);
    Ok((articles, entries))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `feed_runs` holds one row per feed id per run: two feeds sharing an id
    /// would be counted as one.
    #[test]
    fn every_feed_has_its_own_id() {
        let mut seen = std::collections::HashSet::new();
        let repeated: Vec<_> = ENDPOINTS
            .iter()
            .map(|(sector, _)| feed_id(sector))
            .filter(|id| !seen.insert(id.clone()))
            .collect();
        assert!(repeated.is_empty(), "feed ids used twice: {repeated:?}");
    }

    fn at(s: &str) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::parse_from_rfc3339(s)
            .expect("test date")
            .with_timezone(&chrono::Utc)
    }

    /// The AI search used to rank across all time and need every word, so a
    /// 2023 post came back as today's news.
    #[test]
    fn ai_search_asks_for_the_last_72_hours_and_any_word() {
        let now = at("2026-12-14T08:00:00Z");
        let (_, ai) = ENDPOINTS.iter().find(|(s, _)| *s == "ai").expect("ai feed");
        let url = endpoint_url(ai, now);
        let since = at("2026-12-11T08:00:00Z").timestamp();
        assert!(url.contains(&format!("created_at_i%3E{since}")), "{url}");
        assert!(url.contains("points%3E19"), "{url}");
        assert!(url.contains("optionalWords="), "{url}");
        assert!(!url.contains('>'), "a bare > breaks the request: {url}");
    }

    #[test]
    fn front_page_is_asked_for_unchanged() {
        let now = at("2026-12-14T08:00:00Z");
        let (_, tech) = ENDPOINTS.iter().find(|(s, _)| *s == "tech").expect("tech feed");
        assert_eq!(endpoint_url(tech, now), *tech);
    }

    #[test]
    fn old_hits_are_dropped_and_undated_ones_kept() {
        let now = at("2026-12-14T08:00:00Z");
        assert!(!is_fresh(Some("2023-06-14T12:00:00.000Z"), now));
        assert!(!is_fresh(Some("2026-12-11T07:59:59Z"), now));
        assert!(is_fresh(Some("2026-12-11T08:00:00Z"), now));
        assert!(is_fresh(Some("2026-12-13T20:15:02.000Z"), now));
        assert!(is_fresh(None, now));
        assert!(is_fresh(Some("not a date"), now));
    }
}
