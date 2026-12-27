use super::RawArticle;

pub(super) const FEEDS: &[(&str, &str, &str, &str)] = &[
    // === AI (29 feeds) ===
    ("ai", "OpenAI Blog", "https://openai.com/news/rss.xml", "en"),
    ("ai", "Google AI Blog", "https://blog.google/technology/ai/rss/", "en"),
    ("ai", "DeepMind Blog", "https://deepmind.com/blog/feed/basic/", "en"),
    ("ai", "HuggingFace Blog", "https://huggingface.co/blog/feed.xml", "en"),
    ("ai", "ArXiv AI", "https://rss.arxiv.org/rss/cs.AI", "en"),
    ("ai", "VentureBeat AI", "https://venturebeat.com/category/ai/feed/", "en"),
    ("ai", "MIT Tech Review AI", "https://www.technologyreview.com/topic/artificial-intelligence/feed", "en"),
    ("ai", "NVIDIA AI Blog", "https://blogs.nvidia.com/feed/", "en"),
    ("ai", "ArXiv Machine Learning", "https://rss.arxiv.org/rss/cs.LG", "en"),
    ("ai", "ArXiv Computation & Language", "https://rss.arxiv.org/rss/cs.CL", "en"),
    ("ai", "The Gradient", "https://thegradient.pub/rss/", "en"),
    ("ai", "Towards Data Science", "https://towardsdatascience.com/feed", "en"),
    ("ai", "Synced AI", "https://syncedreview.com/feed/", "en"),
    ("ai", "Weights & Biases Blog", "https://wandb.ai/fully-connected/rss.xml", "en"),
    ("ai", "Microsoft Research", "https://www.microsoft.com/en-us/research/feed/", "en"),
    ("ai", "Amazon Science", "https://www.amazon.science/index.rss", "en"),
    ("ai", "Apple ML Research", "https://machinelearning.apple.com/rss.xml", "en"),
    ("ai", "AI Alignment Forum", "https://www.alignmentforum.org/feed.xml", "en"),
    ("ai", "Sebastian Raschka", "https://magazine.sebastianraschka.com/feed", "en"),
    ("ai", "Lil'Log (Lilian Weng)", "https://lilianweng.github.io/index.xml", "en"),
    ("ai", "Chip Huyen Blog", "https://huyenchip.com/feed.xml", "en"),
    ("ai", "Import AI Newsletter", "https://importai.substack.com/feed", "en"),
    ("ai", "Simon Willison's Weblog", "https://simonwillison.net/atom/everything", "en"),
    ("ai", "Latent Space", "https://www.latent.space/feed", "en"),
    ("ai", "AI Snake Oil", "https://www.aisnakeoil.com/feed", "en"),
    ("ai", "Ahead of AI (Seb Raschka)", "https://magazine.sebastianraschka.com/feed", "en"),
    ("ai", "The Decoder", "https://the-decoder.com/feed/", "en"),
    ("ai", "Interconnects (Nathan Lambert)", "https://www.interconnects.ai/feed", "en"),
    ("ai", "Jack Clark (Import AI)", "https://jack-clark.net/feed/", "en"),
    // === Tech (35 feeds) ===
    ("tech", "TechCrunch", "https://techcrunch.com/feed/", "en"),
    ("tech", "The Verge", "https://www.theverge.com/rss/index.xml", "en"),
    ("tech", "Ars Technica", "https://feeds.arstechnica.com/arstechnica/index", "en"),
    ("tech", "Wired", "https://www.wired.com/feed/rss", "en"),
    ("tech", "Engadget", "https://www.engadget.com/rss.xml", "en"),
    ("tech", "Tom's Hardware", "https://www.tomshardware.com/feeds/all", "en"),
    ("tech", "Hacker News", "https://hnrss.org/frontpage", "en"),
    ("tech", "The Register", "https://www.theregister.com/headlines.atom", "en"),
    ("tech", "ZDNet", "https://www.zdnet.com/news/rss.xml", "en"),
    ("tech", "TechRadar", "https://www.techradar.com/rss", "en"),
    ("tech", "IEEE Spectrum", "https://spectrum.ieee.org/feeds/feed.rss", "en"),
    ("tech", "MIT Tech Review", "https://www.technologyreview.com/feed/", "en"),
    ("tech", "Ars Technica Gadgets", "https://feeds.arstechnica.com/arstechnica/gadgets", "en"),
    ("tech", "CNET", "https://www.cnet.com/rss/news/", "en"),
    ("tech", "9to5Mac", "https://9to5mac.com/feed/", "en"),
    ("tech", "9to5Google", "https://9to5google.com/feed/", "en"),
    ("tech", "Liliputing", "https://liliputing.com/feed/", "en"),
    ("tech", "Android Authority", "https://www.androidauthority.com/feed/", "en"),
    ("tech", "MacRumors", "https://feeds.macrumors.com/MacRumors-All", "en"),
    ("tech", "Slashdot", "https://rss.slashdot.org/Slashdot/slashdotMain", "en"),
    ("tech", "XDA Developers", "https://www.xda-developers.com/feed/", "en"),
    ("tech", "How-To Geek", "https://www.howtogeek.com/feed/", "en"),
    ("tech", "Ars Technica Science", "https://feeds.arstechnica.com/arstechnica/science", "en"),
    ("tech", "Daring Fireball", "https://daringfireball.net/feeds/main", "en"),
    ("tech", "404 Media", "https://www.404media.co/rss/", "en"),
    ("tech", "Platformer", "https://www.platformer.news/rss/", "en"),
    ("tech", "Rest of World", "https://restofworld.org/feed/latest/", "en"),
    ("tech", "Krebs on Security", "https://krebsonsecurity.com/feed/", "en"),
    ("tech", "GitHub Blog", "https://github.blog/feed/", "en"),
    ("tech", "Schneier on Security", "https://www.schneier.com/feed/", "en"),
    ("tech", "Product Hunt", "https://www.producthunt.com/feed", "en"),
    ("tech", "Y Combinator Blog", "https://www.ycombinator.com/blog/rss/", "en"),
    ("tech", "Benedict Evans", "https://www.ben-evans.com/benedictevans?format=rss", "en"),
    ("tech", "Stratechery", "https://stratechery.com/feed/", "en"),
    ("tech", "The Information", "https://www.theinformation.com/feed", "en"),
    // === Italy (24 feeds) ===
    ("italy", "ANSA Politica", "https://www.ansa.it/sito/notizie/politica/politica_rss.xml", "it"),
    ("italy", "ANSA Cronaca", "https://www.ansa.it/sito/notizie/cronaca/cronaca_rss.xml", "it"),
    ("italy", "ANSA Economia", "https://www.ansa.it/sito/notizie/economia/economia_rss.xml", "it"),
    ("italy", "ANSA Sport", "https://www.ansa.it/sito/notizie/sport/sport_rss.xml", "it"),
    ("italy", "ANSA Cultura", "https://www.ansa.it/sito/notizie/cultura/cultura_rss.xml", "it"),
    ("italy", "La Repubblica", "https://www.repubblica.it/rss/homepage/rss2.0.xml", "it"),
    ("italy", "Corriere della Sera", "http://xml2.corriereobjects.it/rss/homepage.xml", "it"),
    ("italy", "Il Sole 24 Ore", "https://www.ilsole24ore.com/rss/italia.xml", "it"),
    ("italy", "Il Fatto Quotidiano", "https://www.ilfattoquotidiano.it/feed/", "it"),
    ("italy", "Sky TG24", "https://tg24.sky.it/rss/tg24.xml", "it"),
    ("italy", "Il Messaggero", "https://www.ilmessaggero.it/rss/homepage.xml", "it"),
    ("italy", "Wired Italia", "https://www.wired.it/feed/rss", "it"),
    ("italy", "RaiNews", "https://www.rainews.it/rss/tutti", "it"),
    ("italy", "Gazzetta dello Sport", "https://www.gazzetta.it/rss/home.xml", "it"),
    ("italy", "Domani", "https://www.editorialedomani.it/rss", "it"),
    ("italy", "Open Online", "https://www.open.online/feed/", "it"),
    ("italy", "ANSA Tecnologia", "https://www.ansa.it/sito/notizie/tecnologia/tecnologia_rss.xml", "it"),
    ("italy", "ANSA Mondo", "https://www.ansa.it/sito/notizie/mondo/mondo_rss.xml", "it"),
    ("italy", "HDblog", "https://www.hdblog.it/feed/", "it"),
    ("italy", "Linkiesta", "https://www.linkiesta.it/feed/", "it"),
    ("italy", "Quotidiano Nazionale", "https://www.quotidiano.net/rss/", "it"),
    ("italy", "TPI News", "https://www.tpi.it/feed/", "it"),
    ("italy", "Libero Quotidiano", "https://www.liberoquotidiano.it/rss.xml", "it"),
    ("italy", "Valigia Blu", "https://www.valigiablu.it/feed/", "it"),
    // === Miami (25 feeds) ===
    ("miami", "WSVN Miami", "https://wsvn.com/feed", "en"),
    ("miami", "NBC 6 South Florida", "https://www.nbcmiami.com/news/local/feed/", "en"),
    ("miami", "Local10 WPLG", "https://www.local10.com/arc/outboundfeeds/rss/?outputType=xml", "en"),
    ("miami", "CBS Miami", "https://www.cbsnews.com/miami/latest/rss/main", "en"),
    ("miami", "Refresh Miami", "https://refreshmiami.com/feed/", "en"),
    ("miami", "Florida Politics", "https://floridapolitics.com/feed/", "en"),
    ("miami", "WTVJ NBC 6", "https://www.nbcmiami.com/news/feed/", "en"),
    ("miami", "Miami Today News", "https://www.miamitodaynews.com/feed/", "en"),
    ("miami", "Florida Insider", "https://floridainsider.com/feed/", "en"),
    ("miami", "South Florida Reporter", "https://southfloridareporter.com/feed/", "en"),
    ("miami", "The Real Deal Miami", "https://therealdeal.com/miami/feed/", "en"),
    ("miami", "Miami Eater", "https://miami.eater.com/rss/index.xml", "en"),
    ("miami", "Miami Beach Chamber", "https://www.miamibeachchamber.com/feed/", "en"),
    ("miami", "South Beach Magazine", "https://southbeachmagazine.com/feed/", "en"),
    // === Freedom feeds (evidence-based: kept sources that produced curated stories in last 14d
    // OR are known daily/high-volume news outlets. 80 → 17 feeds; Google News queries in
    // google_news.rs cover the rest with 48 daily-fresh queries) ===
    // Freedom: Time (3)
    ("freedom_time", "Lifehacker", "https://lifehacker.com/feed/rss", "en"),
    ("freedom_time", "Tim Ferriss Blog", "https://tim.blog/feed/", "en"),
    // Freedom: Wealth (7)
    ("freedom_wealth", "Motley Fool", "https://www.fool.com/feeds/index.aspx", "en"),
    ("freedom_wealth", "Seeking Alpha", "https://seekingalpha.com/feed.xml", "en"),
    ("freedom_wealth", "SaaStr Blog", "https://www.saastr.com/feed/", "en"),
    ("freedom_wealth", "NerdWallet Blog", "https://www.nerdwallet.com/blog/feed/", "en"),
    ("freedom_wealth", "Morning Brew", "https://www.morningbrew.com/feed.xml", "en"),
    // Freedom: Location (3)
    ("freedom_location", "The Points Guy", "https://thepointsguy.com/feed/", "en"),
    ("freedom_location", "Travel Lemming", "https://travellemming.com/feed/", "en"),
    // Freedom: Health (4)
    ("freedom_health", "Lifespan.io", "https://www.lifespan.io/feed/", "en"),
    ("freedom_health", "Peter Attia", "https://peterattiamd.com/feed/", "en"),
];

/// Local10 (WPLG) has one feed for the whole site, so its national, world,
/// politics and business wire copy lands in the Miami sector. Those sections
/// are dropped here; local, weather and the rest stay. Its sports section is mixed
/// and is read story by story (`is_out_of_town_sport`).
const LOCAL10_WIRE_SECTIONS: &[&str] = &["/news/world/", "/news/national/", "/news/politics/", "/business/"];

/// WSVN's feed is site-wide too: its `/news/us-world/` section is national and
/// world wire copy (a Brooklyn subway case, a Japanese zoo, Ukraine). Its
/// `/news/politics/` stays: it is mixed, and carries Miami's own politics (the
/// G20 at Doral, local protests) next to national stories.
const WSVN_WIRE_SECTIONS: &[&str] = &["/news/us-world/"];

/// NBC 6's site-wide feed (`nbcmiami.com/news/feed/`, "WTVJ NBC 6") is mostly
/// NBC News wire copy: in two weeks of December 2026 it gave 12 national and
/// international stories, 2 Washington politics, 1 tech and no local one. Those
/// sections, and the CNBC business copy, are dropped from that feed only: NBC 6's
/// own local feed (`/news/local/feed/`) files some Miami stories under
/// `/news/national-international/` and Florida politics under `/news/politics/`,
/// so its entries are kept whatever their section. Health and the rest stay.
const NBC_MIAMI_WIRE_SECTIONS: &[&str] =
    &["/news/national-international/", "/news/politics/", "/news/tech/", "/news/business/"];

/// Whether a feed address is NBC 6's site-wide feed (any trailing slash, case
/// or `www.`), the one feed `NBC_MIAMI_WIRE_SECTIONS` applies to.
fn is_nbc_miami_site_feed(feed_url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(feed_url) else {
        return false;
    };
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    host.strip_prefix("www.").unwrap_or(&host) == "nbcmiami.com"
        && parsed.path().to_ascii_lowercase().trim_end_matches('/') == "/news/feed"
}

/// The wire sections dropped from a site-wide local feed, by the link's host
/// (and, for NBC 6, by the feed the entry came from).
fn wire_sections(feed_url: &str, host: &str) -> &'static [&'static str] {
    match host.strip_prefix("www.").unwrap_or(host) {
        "local10.com" => LOCAL10_WIRE_SECTIONS,
        "wsvn.com" => WSVN_WIRE_SECTIONS,
        "nbcmiami.com" if is_nbc_miami_site_feed(feed_url) => NBC_MIAMI_WIRE_SECTIONS,
        _ => &[],
    }
}

/// What to do with one feed entry by its link: `None` drops it, otherwise the
/// language it is written in. Only local10.com, wsvn.com and (from NBC 6's
/// site-wide feed) nbcmiami.com links have rules: their wire sections are
/// dropped, and Local10's `/espanol/` pages are Spanish copies of its own
/// stories, carried in the same English-labelled feed.
fn entry_language<'a>(feed_url: &str, link: &str, feed_lang: &'a str) -> Option<&'a str> {
    let Ok(parsed) = url::Url::parse(link) else {
        return Some(feed_lang);
    };
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    let path = parsed.path().to_ascii_lowercase();
    if wire_sections(feed_url, &host).iter().any(|s| path.starts_with(s)) {
        return None;
    }
    if (host == "local10.com" || host == "www.local10.com") && path.starts_with("/espanol/") {
        return Some("es");
    }
    Some(feed_lang)
}

/// A paid piece the publisher labels as such (`sources::sponsored`): a
/// `sponsored-…` link, a "Sponsored by …" byline or category, or a title or
/// summary that opens with a sponsored tag ("SPONSORED FEATURE: …"). The Register carries IBM's advertorials in its
/// headline feed under news-like titles; only the link and byline give them away.
fn is_sponsored_entry(entry: &feed_rs::model::Entry) -> bool {
    use super::sponsored::{is_sponsored_label, is_sponsored_link, is_sponsored_title};
    entry.links.iter().any(|l| is_sponsored_link(&l.href))
        || entry.authors.iter().any(|a| is_sponsored_label(&a.name))
        || entry
            .categories
            .iter()
            .any(|c| is_sponsored_label(&c.term) || c.label.as_deref().is_some_and(is_sponsored_label))
        || entry.title.as_ref().is_some_and(|t| is_sponsored_title(&t.content))
        || entry
            .summary
            .as_ref()
            .is_some_and(|s| is_sponsored_title(&crate::article_text::strip_tags(&s.content)))
}

/// A story from Local10's sports section that has nothing to do with South
/// Florida: the section is mostly the AP's national copy (a Steelers injury, a
/// Bengals result). One stays when its title or snippet names a South Florida
/// team or place (`sources::south_florida`). `/sports/local/` is Local10's own
/// desk and always stays: its high school stories name only the schools.
fn is_out_of_town_sport(entry: &feed_rs::model::Entry) -> bool {
    let link = entry.links.first().map(|l| l.href.as_str()).unwrap_or_default();
    let Ok(parsed) = url::Url::parse(link) else {
        return false;
    };
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    let path = parsed.path().to_ascii_lowercase();
    if host.strip_prefix("www.").unwrap_or(&host) != "local10.com"
        || !path.starts_with("/sports/")
        || path.starts_with("/sports/local/")
    {
        return false;
    }
    let title = entry.title.as_ref().map(|t| t.content.as_str()).unwrap_or_default();
    !super::south_florida::is_named_in(title)
        && !super::south_florida::is_named_in(&entry_snippet(entry, &entry_full_text(entry)))
}

/// The readable text of the full article, when the feed carries it.
fn entry_full_text(entry: &feed_rs::model::Entry) -> String {
    entry
        .content
        .as_ref()
        .and_then(|c| c.body.as_deref())
        .map(crate::article_text::extract_paragraphs)
        .unwrap_or_default()
}

/// The entry's own summary as text, or the start of the article when it has none.
fn entry_snippet(entry: &feed_rs::model::Entry, full_text: &str) -> String {
    // Feed summaries are frequently raw HTML — strip to text before use.
    let summary = entry
        .summary
        .as_ref()
        .map(|s| crate::article_text::strip_tags(&s.content))
        .unwrap_or_default();
    let text = if summary.is_empty() { full_text } else { &summary };
    text.chars().take(500).collect()
}

/// The entries of a feed its sector wants, each with the language it is written
/// in: no sponsored piece, no out-of-section link, no out-of-town sport.
fn wanted_entries<'a>(
    entries: &'a [feed_rs::model::Entry],
    feed_url: &'a str,
    feed_lang: &'a str,
) -> impl Iterator<Item = (&'a feed_rs::model::Entry, &'a str)> {
    entries.iter().filter(|entry| !is_sponsored_entry(entry)).filter_map(move |entry| {
        let link = entry.links.first().map(|l| l.href.as_str()).unwrap_or_default();
        let language = entry_language(feed_url, link, feed_lang)?;
        (!is_out_of_town_sport(entry)).then_some((entry, language))
    })
}

/// The id a feed's articles carry, and its row in `feed_runs`.
fn feed_id(name: &str) -> String {
    format!("rss_{}", name.to_lowercase().replace(' ', "_"))
}

pub async fn fetch_all() -> anyhow::Result<Vec<RawArticle>> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()?;

    let futures: Vec<_> = FEEDS
        .iter()
        .map(|(sector, name, url, lang)| {
            let client = client.clone();
            let sector = sector.to_string();
            let name = name.to_string();
            let url = url.to_string();
            let lang = lang.to_string();
            async move {
                let fetch = fetch_single(&client, &sector, &name, &url, &lang);
                crate::feed_runs::watch(feed_id(&name), "rss", &name, &sector, fetch).await
            }
        })
        .collect();

    let results = futures::future::join_all(futures).await;
    let mut all_articles = Vec::new();

    for result in results {
        match result {
            Ok(articles) => all_articles.extend(articles),
            Err(e) => tracing::warn!("RSS fetch error: {}", e),
        }
    }

    Ok(all_articles)
}

async fn fetch_single(
    client: &reqwest::Client,
    sector: &str,
    name: &str,
    url: &str,
    lang: &str,
) -> anyhow::Result<(Vec<RawArticle>, usize)> {
    super::API_CALLS.rss_feeds.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // Try with retry on connection errors
    let reply = match client.get(url).header("User-Agent", "Pulse/0.1").send().await {
        Ok(r) => r,
        Err(_) => {
            // Single retry after 3s
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            client.get(url).header("User-Agent", "Pulse/0.1").send().await?
        }
    };
    let status = reply.status();
    let response = reply.bytes().await?;

    // A blocked or moved feed answers with a page that is not a feed. The status
    // is the useful half of that error, so it goes in front.
    let feed = super::feed_dates::parse_feed(&response, url)
        .map_err(|e| anyhow::anyhow!("HTTP {}: {}", status.as_u16(), e))?;
    let entries = feed.entries.len();
    let mut articles = Vec::new();

    // Take articles from the last 48 hours (pipeline runs at 8 AM + 9 PM,
    // 48h covers timezone gaps and feeds with stale pub dates)
    let cutoff = chrono::Utc::now() - chrono::Duration::hours(48);

    // Out-of-section and sponsored entries are dropped before the cap, so a
    // feed still hands over up to 20 of the entries it is in the briefing for.
    for (entry, language) in wanted_entries(&feed.entries, url, lang).take(20) {
        let pub_date = entry.published.or(entry.updated);

        // Skip old articles if we have a date
        if let Some(dt) = pub_date
            && dt < cutoff {
                continue;
            }

        let title = entry.title.as_ref().map(|t| t.content.clone()).unwrap_or_default();
        let link = entry
            .links
            .first()
            .map(|l| l.href.clone())
            .unwrap_or_default();

        // Many feeds ship the FULL article in <content:encoded>. Extract its
        // readable text and append with the same "Article text:" marker
        // article_text::enrich uses — the summarizer gets grounded input for
        // free (no HTTP fetch, no bot-blocking) and enrich skips these articles.
        let full_text = entry_full_text(entry);

        if !title.is_empty() && !link.is_empty() {
            // When there is no <description>, the body text serves as both
            // snippet and grounding — never paste raw HTML into the snippet.
            let mut content_snippet = entry_snippet(entry, &full_text);
            if !full_text.is_empty() {
                content_snippet = format!("{}\n\nArticle text: {}", content_snippet, full_text);
            }
            articles.push(RawArticle {
                title,
                url: link,
                source_name: name.to_string(),
                source_url: url.to_string(),
                published_at: pub_date.map(|dt| dt.to_rfc3339()),
                content_snippet,
                sector: sector.to_string(),
                feed_id: feed_id(name),
                language: language.to_string(),
                source_type: "news".to_string(),
                financial_metadata: None,
            });
        }
    }

    tracing::info!("Fetched {} articles from {}", articles.len(), name);
    Ok((articles, entries))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A feed with no rules of its own: Local10's and WSVN's rules go by the link.
    const ANY_FEED: &str = "https://example.com/feed/";
    const NBC_SITE_FEED: &str = "https://www.nbcmiami.com/news/feed/";
    const NBC_LOCAL_FEED: &str = "https://www.nbcmiami.com/news/local/feed/";

    /// The feed list really carries the feed the NBC 6 rule is for, and only one.
    #[test]
    fn nbc_miami_site_feed_is_in_the_miami_sector() {
        let site: Vec<_> = FEEDS.iter().filter(|(_, _, url, _)| is_nbc_miami_site_feed(url)).collect();
        assert_eq!(site.len(), 1, "{site:?}");
        assert_eq!(site[0].0, "miami");
        assert!(FEEDS.iter().any(|(_, _, url, _)| *url == NBC_LOCAL_FEED));
        assert!(!is_nbc_miami_site_feed(NBC_LOCAL_FEED));
        assert!(is_nbc_miami_site_feed("https://NBCMiami.com/news/feed"));
        assert!(!is_nbc_miami_site_feed("https://notnbcmiami.com/news/feed/"));
        assert!(!is_nbc_miami_site_feed("not a url"));
    }

    #[test]
    fn nbc_miami_site_feed_drops_wire_sections() {
        for link in [
            "https://www.nbcmiami.com/news/national-international/opentable-outage/3901500/",
            "https://www.nbcmiami.com/news/politics/senate-house-bill-avert-government-shutdown/3899600/",
            "https://www.nbcmiami.com/news/politics/president-trump/ice-report-record-high-arrests/3888000/",
            "https://www.nbcmiami.com/news/tech/jensen-huang-closed-testimony/3901200/",
            "https://www.nbcmiami.com/news/business/money-report/stocks-today/3901300/",
            "https://NBCMIAMI.com/News/National-International/x/1/",
        ] {
            assert_eq!(entry_language(NBC_SITE_FEED, link, "en"), None, "{link}");
        }
    }

    #[test]
    fn nbc_miami_site_feed_keeps_local_sections() {
        for link in [
            "https://www.nbcmiami.com/news/local/broward-dengue-case/3900000/",
            "https://www.nbcmiami.com/news/health/broward-reports-locally-acquired-dengue/3900001/",
            "https://www.nbcmiami.com/weather/live-radar/3900002/",
            "https://www.nbcmiami.com/news/sports/heat-win/3900003/",
            "https://www.nbcmiami.com/world-cup/south-florida-heat/3900004/",
            // Only a path that starts with a section counts, not one that mentions it.
            "https://www.nbcmiami.com/news/local/tech-startup-miami/3900005/",
        ] {
            assert_eq!(entry_language(NBC_SITE_FEED, link, "en"), Some("en"), "{link}");
        }
    }

    /// NBC 6's local feed files some Miami stories under the wire sections, so
    /// nothing is dropped from it.
    #[test]
    fn nbc_miami_local_feed_keeps_every_section() {
        for link in [
            "https://www.nbcmiami.com/news/national-international/miami-beach-senior-high-treasurer-arrested/3890000/",
            "https://www.nbcmiami.com/news/politics/fl-amendment-3-property-taxes/3890001/",
            "https://www.nbcmiami.com/news/local/x/3890002/",
        ] {
            assert_eq!(entry_language(NBC_LOCAL_FEED, link, "en"), Some("en"), "{link}");
        }
    }

    /// `feed_runs` holds one row per feed id per run, and the id is made from the
    /// name: two feeds sharing a name would be counted as one.
    #[test]
    fn every_feed_has_its_own_id() {
        let mut seen = std::collections::HashSet::new();
        let repeated: Vec<_> = FEEDS
            .iter()
            .map(|(_, name, _, _)| feed_id(name))
            .filter(|id| !seen.insert(id.clone()))
            .collect();
        assert!(repeated.is_empty(), "feed ids used twice: {repeated:?}");
    }

    fn entries(xml: &str) -> Vec<feed_rs::model::Entry> {
        feed_rs::parser::parse(xml.as_bytes()).expect("test feed parses").entries
    }

    /// The Register's headline feed, with its IBM advertorial (December 2026)
    /// between two news stories.
    #[test]
    fn sponsored_entries_are_dropped() {
        let feed = r#"<?xml version="1.0" encoding="utf-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <title>The Register</title><id>tag:theregister.com</id><updated>2026-12-15T10:00:00Z</updated>
  <entry>
    <id>1</id><title>State-sponsored hackers hit water utilities</title><updated>2026-12-15T10:00:00Z</updated>
    <author><name>Jessica Lyons</name></author>
    <link rel="alternate" href="https://www.theregister.com/2026/12/15/state_sponsored_hackers_water/"/>
  </entry>
  <entry>
    <id>2</id><title>AI agents: be prepared to fail</title><updated>2026-12-15T09:00:00Z</updated>
    <author><name>Contributed by IBM</name></author>
    <link rel="alternate" href="https://www.theregister.com/ai-and-ml/2026/12/15/sponsored-ai-agents-be-prepared-to-fail/"/>
  </entry>
  <entry>
    <id>3</id><title>Storage that scales</title><updated>2026-12-15T08:00:00Z</updated>
    <author><name>Sponsored by Dell</name></author>
    <link rel="alternate" href="https://www.theregister.com/2026/12/15/storage_that_scales/"/>
  </entry>
  <entry>
    <id>4</id><title>Backups that work</title><updated>2026-12-15T07:00:00Z</updated>
    <category term="Sponsored"/>
    <link rel="alternate" href="https://example.com/2026/12/15/backups/"/>
  </entry>
  <entry>
    <id>5</id><title>Sponsored: five ways to cut cloud costs</title><updated>2026-12-15T06:00:00Z</updated>
    <link rel="alternate" href="https://example.com/2026/12/15/cloud/"/>
  </entry>
  <entry>
    <id>7</id><title>Agents everywhere</title><updated>2026-12-15T05:30:00Z</updated>
    <summary type="html">&lt;span class="font-weight-bold"&gt;SPONSORED FEATURE:&lt;/span&gt; Agentic AI sprawl</summary>
    <link rel="alternate" href="https://example.com/2026/12/15/agents/"/>
  </entry>
  <entry>
    <id>6</id><title>Kernel 6.19 lands</title><updated>2026-12-15T05:00:00Z</updated>
    <author><name>Liam Proven</name></author>
    <category term="Software"/>
    <link rel="alternate" href="https://www.theregister.com/2026/12/15/kernel_619/"/>
  </entry>
</feed>"#;
        let kept: Vec<String> = entries(feed)
            .iter()
            .filter(|e| !is_sponsored_entry(e))
            .map(|e| e.title.as_ref().map(|t| t.content.clone()).unwrap_or_default())
            .collect();
        assert_eq!(kept, vec!["State-sponsored hackers hit water utilities", "Kernel 6.19 lands"]);
    }

    #[test]
    fn local10_wire_sections_are_dropped() {
        for link in [
            "https://www.local10.com/news/world/2026/12/13/israel-coalition-vote/",
            "https://www.local10.com/news/national/2026/12/12/ohio-school-shooting/",
            "https://www.local10.com/news/politics/2026/12/12/senate-vote/",
            "https://www.local10.com/business/2026/12/14/bank-of-japan-tankan-report/",
            "https://LOCAL10.com/Business/2026/12/14/x/",
        ] {
            assert_eq!(entry_language(ANY_FEED, link, "en"), None, "{link}");
        }
    }

    #[test]
    fn local10_local_sections_are_kept_in_english() {
        for link in [
            "https://www.local10.com/news/local/2026/12/13/g20-traffic-closures-miami-beach/",
            "https://www.local10.com/weather/2026/12/13/cold-front/",
            "https://www.local10.com/sports/2026/12/13/dolphins/",
            "https://www.local10.com/news/florida/2026/12/13/tallahassee/",
            // Only a path that starts with a section counts, not one that mentions it.
            "https://www.local10.com/news/local/2026/12/13/business-owners-react/",
        ] {
            assert_eq!(entry_language(ANY_FEED, link, "en"), Some("en"), "{link}");
        }
    }

    #[test]
    fn local10_espanol_pages_are_spanish() {
        let link = "https://www.local10.com/espanol/2026/12/13/cierres-de-trafico-por-el-g20/";
        assert_eq!(entry_language(ANY_FEED, link, "en"), Some("es"));
    }

    #[test]
    fn wsvn_us_world_is_dropped() {
        for link in [
            "https://wsvn.com/news/us-world/a-17-year-old-charged-in-brooklyn-subway-killing-should-be-tried-as-an-adult-judge-says/",
            "https://wsvn.com/news/us-world/michelle-khare-tiny-house-flight/",
            "https://www.wsvn.com/News/US-World/zelenxyy-invites-trump-to-ukraine/",
        ] {
            assert_eq!(entry_language(ANY_FEED, link, "en"), None, "{link}");
        }
    }

    #[test]
    fn wsvn_local_sections_are_kept() {
        for link in [
            "https://wsvn.com/news/local/miami-dade/g20-road-closures/",
            "https://wsvn.com/news/politics/world-leaders-begin-arriving-in-south-florida-ahead-of-g20-summit/",
            "https://wsvn.com/sports/miami-heat/heat-win/",
            "https://wsvn.com/weather-blog/stormy-switch-coming/",
            "https://wsvn.com/news/help-me-howard/refund/",
            "https://wsvn.com/espanol/nota/",
        ] {
            assert_eq!(entry_language(ANY_FEED, link, "en"), Some("en"), "{link}");
        }
    }

    #[test]
    fn other_sites_keep_their_feed_language() {
        for link in [
            "https://www.nbcmiami.com/news/world/2026/12/13/story/",
            "https://wsvn.com/business/story/",
            "https://example.com/espanol/nota/",
            "https://example.com/news/us-world/story/",
            "https://notwsvn.com/news/us-world/story/",
            "not a url",
            "",
        ] {
            assert_eq!(entry_language(ANY_FEED, link, "en"), Some("en"), "{link}");
        }
        assert_eq!(entry_language(ANY_FEED, "https://www.ansa.it/sito/notizie/mondo/x.html", "it"), Some("it"));
    }

    fn item(link: &str, title: &str, description: &str, body: &str) -> String {
        format!(
            "<item><title>{title}</title><link>{link}</link><description>{description}</description>\
             <content:encoded><![CDATA[<p>{body}</p>]]></content:encoded></item>"
        )
    }

    fn rss(items: &str) -> Vec<feed_rs::model::Entry> {
        entries(&format!(
            r#"<rss version="2.0" xmlns:content="http://purl.org/rss/1.0/modules/content/"><channel><title>t</title>{items}</channel></rss>"#
        ))
    }

    fn wanted_titles(entries: &[feed_rs::model::Entry]) -> Vec<String> {
        wanted_entries(entries, ANY_FEED, "en")
            .map(|(e, _)| e.title.as_ref().map(|t| t.content.clone()).unwrap_or_default())
            .collect()
    }

    /// The five stories that filled the Miami section on 26 December 2026, next
    /// to sports stories that belong there.
    #[test]
    fn local10_sports_stay_only_when_they_are_south_floridas() {
        const WIRE: &str = "https://www.local10.com/sports/2026/12/26/x/";
        let long = "A paragraph that is long enough to be read as the text of the article, and that names the Miami Dolphins.";
        let items = [
            item(WIRE, "Steelers TE Pat Freiermuth will miss Sunday's game against Carolina", "PITTSBURGH (AP) — Will Howard will make his NFL debut.", long),
            item(WIRE, "A Denver Post photo fuels new doubt over Pat Bryant fumble", "ENGLEWOOD, Colo. (AP) — A photo published by The Denver Post.", ""),
            item(WIRE, "Georgia safety Rasean Dinkins arrested on speeding charges ahead of Peach Bowl", "", ""),
            item(WIRE, "Baltimore Ravens put Mike Green on injured reserve", "OWINGS MILLS, Md. (AP) — The Ravens.", ""),
            item(WIRE, "Bengals put starting RB Chase Brown on inactive list", "INDIANAPOLIS (AP) — The Cincinnati Bengals.", ""),
            item(WIRE, "LeBron stars with triple-double against Heat", "PHILADELPHIA (AP) — LeBron James took a dump-off.", ""),
            item(WIRE, "Quarterback is activated", "MIAMI GARDENS, Fla. (AP) — Malik Willis is back.", ""),
            item(WIRE, "No summary, only the article", "", long),
            item("https://www.local10.com/sports/local/2026/12/26/x/", "High School Spotlight: True North beats Southridge", "", ""),
            item("https://wsvn.com/sports/x/", "Another site's Steelers story", "", ""),
        ];
        assert_eq!(
            wanted_titles(&rss(&items.concat())),
            vec![
                "LeBron stars with triple-double against Heat",
                "Quarterback is activated",
                "No summary, only the article",
                "High School Spotlight: True North beats Southridge",
                "Another site's Steelers story",
            ]
        );
    }
}
