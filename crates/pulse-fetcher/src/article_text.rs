//! Fetch real article body text so the summarizer stops writing from title +
//! 1-2 sentence snippet. The measured failure (2026-08-06 A/B, see
//! .plans/summarize-ab-8b-vs-scout.md): snippet-only input makes every model
//! pad summaries with fabricated specifics (invented journal citations,
//! made-up court details). Grounding the input is the fix; model choice isn't.
//!
//! Best-effort by design: many publishers block bots, RSS URLs bounce through
//! redirects, timeouts happen. On any failure the article keeps its snippet —
//! a fetch problem must never cost a story its place in the briefing.

use crate::sources::RawArticle;
use futures::StreamExt;

/// Max chars of extracted body appended to the snippet. Roughly 400 tokens —
/// enough to ground the summary, cheap enough at 8B prices (~+$0.005/day for
/// 340 stories).
const BODY_CAP: usize = 1600;
/// Paragraphs shorter than this are usually nav/cookie/boilerplate.
const MIN_PARAGRAPH_CHARS: usize = 80;
const FETCH_CONCURRENCY: usize = 8;

/// Truncate at a char boundary at or below `max_bytes`. `String::truncate`
/// PANICS mid-UTF-8-char — this killed two real runs on non-ASCII articles
/// (ANSA Italian text landed a multi-byte char across byte 1600).
fn truncate_at_char_boundary(s: &mut String, max_bytes: usize) {
    if s.len() <= max_bytes {
        return;
    }
    let mut end = max_bytes;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s.truncate(end);
}

/// The longest prefix of `s` that is at most `max_bytes` long and ends on a char boundary.
/// `&s[..n]` panics when byte `n` falls inside a multi-byte char (curly quotes, accents).
pub(crate) fn clip(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Strip all tags and decode common entities — the fallback when HTML has no
/// usable <p> structure (e.g. content:encoded that is plain text or <div>-soup).
pub fn strip_tags(html: &str) -> String {
    let html = drop_code_blocks(html);
    let mut text = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => text.push(c),
            _ => {}
        }
    }
    decode_entities(&text).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Elements whose content is code or markup for the browser, never the story.
const CODE_ELEMENTS: &[&str] = &["script", "style", "noscript", "template"];

/// Cut `<script>`, `<style>`, `<noscript>` and `<template>` elements out with
/// everything inside them. The tag-stripping fallback used to keep their
/// content as text: a Google News link page is one big script
/// (`window.WIZ_global_data = …`), and that "article" made the summarizer
/// invent details or call the story unconfirmed. An element left open runs to
/// the end of the page, as a browser reads it.
fn drop_code_blocks(html: &str) -> std::borrow::Cow<'_, str> {
    // ASCII lowercase keeps every byte offset of `lower` valid in `html`.
    let lower = html.to_ascii_lowercase();
    let opens = |at: usize| {
        CODE_ELEMENTS.iter().find(|name| {
            lower[at + 1..].starts_with(*name)
                && matches!(
                    lower.as_bytes().get(at + 1 + name.len()),
                    None | Some(b'>' | b' ' | b'\t' | b'\n' | b'\r' | b'/')
                )
        })
    };
    let mut out = String::new();
    let mut kept_to = 0usize;
    let mut pos = 0usize;
    while let Some(rel) = lower[pos..].find('<') {
        let at = pos + rel;
        let Some(name) = opens(at) else {
            pos = at + 1;
            continue;
        };
        out.push_str(&html[kept_to..at]);
        let close = format!("</{name}");
        let end = match lower[at..].find(&close) {
            Some(c) => {
                let close_at = at + c;
                lower[close_at..].find('>').map_or(lower.len(), |g| close_at + g + 1)
            }
            None => lower.len(),
        };
        out.push(' ');
        kept_to = end;
        pos = end;
    }
    if kept_to == 0 && out.is_empty() {
        return std::borrow::Cow::Borrowed(html);
    }
    out.push_str(&html[kept_to..]);
    std::borrow::Cow::Owned(out)
}

/// Decode the HTML entities publishers actually send. Italian pages (ANSA)
/// write accents and curly quotes as named entities (`pi&ugrave;`,
/// `all&rsquo;abbonamento`), which reached the summarizer undecoded. `&amp;`
/// goes last so `&amp;lt;` stays the literal text `&lt;`.
fn decode_entities(text: &str) -> String {
    const ENTITIES: &[(&str, &str)] = &[
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&apos;", "'"),
        ("&nbsp;", " "),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&rsquo;", "\u{2019}"),
        ("&lsquo;", "\u{2018}"),
        ("&rdquo;", "\u{201D}"),
        ("&ldquo;", "\u{201C}"),
        ("&laquo;", "\u{AB}"),
        ("&raquo;", "\u{BB}"),
        ("&ndash;", "\u{2013}"),
        ("&mdash;", "\u{2014}"),
        ("&hellip;", "\u{2026}"),
        ("&euro;", "\u{20AC}"),
        ("&agrave;", "\u{E0}"),
        ("&egrave;", "\u{E8}"),
        ("&eacute;", "\u{E9}"),
        ("&igrave;", "\u{EC}"),
        ("&ograve;", "\u{F2}"),
        ("&ugrave;", "\u{F9}"),
        ("&Agrave;", "\u{C0}"),
        ("&Egrave;", "\u{C8}"),
        ("&Eacute;", "\u{C9}"),
        ("&amp;", "&"),
    ];
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = text.to_string();
    for (entity, ch) in ENTITIES {
        if out.contains(entity) {
            out = out.replace(entity, ch);
        }
    }
    out
}

/// Phrases that only appear in a cookie-consent or subscription wall. ANSA
/// (every section) serves its "Consentless" subscription offer as the first
/// `<p>`s of each article page, ahead of the real article; read as the article,
/// it made the summaries describe cookie notices ("Limited information
/// available…"). A paragraph with one of these is skipped and reading goes on;
/// a page with no `<p>`s that holds one gives no body at all. Matched on
/// lowercased, entity-decoded text. Each phrase is the wall's own wording (from
/// live ANSA pages, 2026-12-02), never words a news story about cookies or
/// terms of service would use too: a false match costs a paragraph, or in the
/// no-`<p>` fallback the whole body.
const WALL_MARKERS: &[&str] = &[
    "consentless",
    "ti invitiamo a leggere le condizioni generali di servizio",
    "contenuti ogni 30 giorni",
    "accedere senza limiti a tutti i contenuti",
    "non ti vuoi abbonare",
    "esprimere il tuo consenso ai cookie",
    "terze parti selezionate utilizzeremo cookie",
    "per maggiori informazioni sui servizi di",
    "risposte alle domande più frequenti",
];

/// Phrases of a publisher's page footer: the article is over when one shows
/// up, so reading stops there. After ANSA's article come its promo, legal line
/// and certifications, then sponsored "ANSAcom" blocks and other stories'
/// headlines (new ones every day, so they can't be listed). On a short brief
/// they filled most of the body. Taken from the `<p>`s of live ANSA pages
/// (2026-12-02); several, in case one is missing from a page.
const END_MARKERS: &[&str] = &[
    "informazione di ansa sempre con te",
    "raccogliamo, pubblichiamo e distribuiamo informazione giornalistica",
    "iscrizione al registro della stampa presso il tribunale",
    "certificati secondo la normativa internazionale uni en iso 9001",
    "parità di genere nel contesto lavorativo relativo alla produzione",
    "contenuti multimediali realizzati in collaborazione con enti o imprese",
    "responsabilita editoriale di questo contenuto",
];

fn has_marker(text: &str, markers: &[&str]) -> bool {
    let lower = text.to_lowercase();
    markers.iter().any(|m| lower.contains(m))
}

/// Whether a paragraph of page text is part of a cookie or subscription wall.
fn is_wall_text(text: &str) -> bool {
    has_marker(text, WALL_MARKERS)
}

/// Whether a paragraph of page text is a page footer that ends the article.
fn is_page_end(text: &str) -> bool {
    has_marker(text, END_MARKERS)
}

/// The name of a tag from the text between `<` and `>` (`a href="…"` → `a`).
fn tag_name(tag: &str) -> &str {
    tag.split(|c: char| c.is_whitespace()).next().unwrap_or("")
}

/// Extract readable paragraph text from raw HTML: the contents of <p>…</p>
/// blocks, tags stripped, entities decoded, joined until BODY_CAP. Skipped:
/// boilerplate-length paragraphs, cookie/subscription-wall paragraphs
/// (`WALL_MARKERS`) and paragraphs that are only a link (other stories'
/// headlines). Reading stops at a page footer (`END_MARKERS`). Falls back to
/// whole-document tag stripping when no <p> structure exists (plain-text or
/// <div>-only content), unless that text holds a wall. Pure function —
/// unit-tested below.
pub fn extract_paragraphs(html: &str) -> String {
    // A `<p` inside a script's strings is not a paragraph of the page.
    let html = &*drop_code_blocks(html);
    let mut out = String::new();
    // ASCII lowercase only: the offsets found in `lower` slice `html`, so the
    // two must stay byte for byte the same length. `to_lowercase()` does not
    // keep it ('İ' grows from 2 bytes to 3), and tag names are ASCII anyway.
    let lower = html.to_ascii_lowercase();
    let mut pos = 0usize;
    while let Some(start_rel) = lower[pos..].find("<p") {
        let start = pos + start_rel;
        // Must be `<p>` or `<p ...>`, not `<path>`/`<pre>` etc.
        let after = lower.as_bytes().get(start + 2).copied();
        if !matches!(after, Some(b'>') | Some(b' ') | Some(b'\t') | Some(b'\n')) {
            pos = start + 2;
            continue;
        }
        let Some(open_end_rel) = lower[start..].find('>') else { break };
        let content_start = start + open_end_rel + 1;
        let Some(close_rel) = lower[content_start..].find("</p") else { break };
        let content = &html[content_start..content_start + close_rel];
        pos = content_start + close_rel + 3;

        // Strip inner tags (<a>, <em>, …) and decode the common entities.
        // Note whether any word sits outside a link: a paragraph that is all
        // link is another story's headline (ANSA's teasers), not this story.
        let mut text = String::with_capacity(content.len());
        let mut outside_links = String::new();
        let mut tag = String::new();
        let mut in_tag = false;
        let mut link_depth = 0usize;
        for ch in content.chars() {
            match ch {
                '<' => {
                    in_tag = true;
                    tag.clear();
                }
                '>' => {
                    if in_tag {
                        let name = tag_name(&tag);
                        // `<a name="x"/>` is an anchor with nothing inside it.
                        if name.eq_ignore_ascii_case("a") && !tag.trim_end().ends_with('/') {
                            link_depth += 1;
                        } else if name.eq_ignore_ascii_case("/a") {
                            link_depth = link_depth.saturating_sub(1);
                        }
                    }
                    in_tag = false;
                }
                c if in_tag => tag.push(c),
                c => {
                    if link_depth == 0 {
                        outside_links.push(c);
                    }
                    text.push(c);
                }
            }
        }
        let text = decode_entities(&text).split_whitespace().collect::<Vec<_>>().join(" ");
        // Decoded, so an `&nbsp;` or `&raquo;` after a headline isn't a word.
        let words_outside_links = decode_entities(&outside_links).chars().any(char::is_alphanumeric);

        // The page footer: the article is over, and nothing after it (nor the
        // whole-page fallback below) is the story.
        if is_page_end(&text) {
            return out;
        }
        // A cookie/subscription wall sits in the same <p>s as the story; skip
        // its paragraphs and keep reading for the article after it.
        if text.len() >= MIN_PARAGRAPH_CHARS && words_outside_links && !is_wall_text(&text) {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(&text);
            if out.len() >= BODY_CAP {
                truncate_at_char_boundary(&mut out, BODY_CAP);
                break;
            }
        }
    }
    if out.is_empty() {
        // No <p> structure — fall back to whole-document stripping, but only
        // when that yields substantial text (a nav-only shell stays empty).
        // A wall in there can't be cut out of one block of text: use none of it,
        // so the story keeps its feed snippet.
        let mut stripped = strip_tags(html);
        if stripped.len() >= MIN_PARAGRAPH_CHARS * 2 && !is_wall_text(&stripped) {
            truncate_at_char_boundary(&mut stripped, BODY_CAP);
            return stripped;
        }
        return String::new();
    }
    out
}

/// A page on Reddit. Reddit answers a script's page fetch with a bot challenge,
/// and with HTTP 200: its text ("Complete the challenge below…") was appended as
/// the article and summarized as if it were the story. A post's own text comes
/// with its feed entry (`sources::reddit`), so there is nothing to fetch for.
pub(crate) fn is_reddit_page(url: &str) -> bool {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .is_some_and(|host| host == "reddit.com" || host.ends_with(".reddit.com"))
}

/// A Google News link (`news.google.com/rss/articles/…`, every Google News
/// story's address). Fetched by a script it is not the article but a page of
/// script settings that sends a browser on with JavaScript; read as the
/// article, it made 1,424 of 1,427 such stories in a month summarize from
/// `window.WIZ_global_data`, inventing details or calling a widely reported
/// story unconfirmed. These stories keep their feed snippet.
pub(crate) fn is_google_news_page(url: &str) -> bool {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .is_some_and(|host| host == "news.google.com")
}

/// Whether `enrich` should fetch this article's page for its body text.
fn wants_body(a: &RawArticle) -> bool {
    a.source_type == "news"
        && !a.url.is_empty()
        // Already grounded at parse time (RSS content:encoded).
        && !a.content_snippet.contains("\n\nArticle text: ")
        && !is_reddit_page(&a.url)
        && !is_google_news_page(&a.url)
}

async fn fetch_body(client: &reqwest::Client, url: &str) -> Option<String> {
    let resp = client.get(url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    // A link that redirected onto Google News lands on the same script page.
    if is_google_news_page(resp.url().as_str()) {
        return None;
    }
    // Skip non-HTML (PDFs, images) early.
    if let Some(ct) = resp.headers().get("content-type") {
        let ct = ct.to_str().unwrap_or("");
        if !ct.is_empty() && !ct.contains("html") && !ct.contains("xml") {
            return None;
        }
    }
    let html = resp.text().await.ok()?;
    let text = extract_paragraphs(&html);
    if text.len() >= MIN_PARAGRAPH_CHARS { Some(text) } else { None }
}

/// Longest source text, in characters, that still counts as a teaser. The feeds
/// reader cuts snippets at 500, so a story with nothing but its snippet is one.
const TEASER_MAX_CHARS: usize = 500;

/// What stands between a feed snippet and the article's body in `content_snippet`.
const BODY_MARKER: &str = "\n\nArticle text: ";

/// The text a story really has: snippet and body, tags and entities gone, and only
/// once when one repeats the other. The page of a paywalled story often gives just
/// the teaser again, which made two sentences look like four.
pub fn source_text(content: &str) -> String {
    let plain = |t: &str| decode_numeric_entities(&decode_entities(t)).split_whitespace().collect::<Vec<_>>().join(" ");
    let (snippet, body) = content.split_once(BODY_MARKER).unwrap_or((content, ""));
    // Only a snippet can be HTML (Google News gives a link); a bare "<" is text.
    let snippet = if snippet.contains("</") { plain(&strip_tags(snippet)) } else { plain(snippet) };
    let body = plain(body);
    // Feeds end a shortened snippet in "...", "[…]" or "[...]".
    let start = snippet.trim_end_matches(['.', '…', '[', ']', ' ']);
    if body.is_empty() || snippet.contains(body.as_str()) {
        snippet
    } else if body.contains(start) {
        body
    } else {
        format!("{snippet} {body}")
    }
}

/// `&#8217;` and `&#x2019;` as the characters they stand for; WordPress feeds (WSVN)
/// encode their text twice, so these are left after the first reading.
fn decode_numeric_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("&#") {
        out.push_str(&rest[..at]);
        let entity = &rest[at + 2..];
        let decoded = entity.split_once(';').and_then(|(code, after)| {
            let number = match code.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => code.parse().ok()?,
            };
            Some((char::from_u32(number)?, after))
        });
        match decoded {
            Some((c, after)) => {
                out.push(c);
                rest = after;
            }
            None => {
                out.push_str("&#");
                rest = entity;
            }
        }
    }
    out.push_str(rest);
    out
}

/// What a story's text says beyond its title: the text without the title, the
/// publisher's name (Google News repeats both) and Hacker News' links and counts.
/// Empty when the title is all there is.
pub fn text_beyond_title(a: &RawArticle) -> String {
    let text = source_text(&a.content_snippet);
    let text = ["Article URL: ", "Comments URL: "].iter().fold(text.as_str(), |t, mark| t.split(mark).next().unwrap_or(""));
    let title = a.title.split_whitespace().collect::<Vec<_>>().join(" ");
    let rest = text.strip_prefix(title.as_str()).unwrap_or(text).trim();
    let says_nothing = rest.eq_ignore_ascii_case(a.source_name.trim())
        || rest.strip_suffix(" points").is_some_and(|n| n.parse::<i64>().is_ok())
        || rest.split_whitespace().all(|w| w.starts_with("http"));
    if says_nothing { String::new() } else { text.trim().to_string() }
}

/// Whether all a story has is a short text, too little for the full analysis: it
/// gets `prompts::TEASER_SYSTEM` and no deep summary.
pub fn is_teaser(content: &str) -> bool {
    source_text(content).chars().count() <= TEASER_MAX_CHARS
}

/// Fetch article bodies concurrently and append them to each article's
/// content_snippet (which the summarize prompt already sends). Best-effort:
/// articles whose fetch fails are returned unchanged.
pub async fn enrich(mut articles: Vec<RawArticle>) -> Vec<RawArticle> {
    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .connect_timeout(std::time::Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::limited(5))
        .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) pulse-fetcher/1.0")
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("article_text: client build failed ({}) — summarizing from snippets", e);
            return articles;
        }
    };

    let bodies: Vec<(usize, String)> = futures::stream::iter(
        articles
            .iter()
            .enumerate()
            .filter(|(_, a)| wants_body(a))
            .map(|(i, a)| {
                let client = client.clone();
                let url = a.url.clone();
                async move { fetch_body(&client, &url).await.map(|b| (i, b)) }
            }),
    )
    .buffer_unordered(FETCH_CONCURRENCY)
    .filter_map(|r| async move { r })
    .collect()
    .await;

    let fetched = bodies.len();
    for (i, body) in bodies {
        let a = &mut articles[i];
        // Append, don't replace: the RSS snippet is verified-relevant, the
        // scraped body might be a paywall stub — keep both, snippet first.
        a.content_snippet = format!("{}\n\nArticle text: {}", a.content_snippet, body);
    }
    tracing::info!(
        "article_text: fetched real body for {}/{} articles (rest summarize from snippet)",
        fetched,
        articles.len()
    );
    articles
}

#[cfg(test)]
mod tests {
    #[test]
    fn clip_never_splits_a_multibyte_char() {
        let s = "ab\u{2019}cd"; // the curly quote is 3 bytes at 2..5
        assert_eq!(super::clip(s, 3), "ab");
        assert_eq!(super::clip(s, 5), "ab\u{2019}");
        assert_eq!(super::clip(s, 99), s);
        assert_eq!(super::clip("", 4), "");
    }

    use super::*;

    #[test]
    fn extracts_paragraphs_strips_tags_and_boilerplate() {
        let html = r#"<html><head><title>x</title></head><body>
            <p class="nav">Menu</p>
            <p>The European Commission announced <a href="/x">new rules</a> on Thursday that will require all AI providers operating in the EU to disclose training data sources.</p>
            <pre>code block not a paragraph</pre>
            <p>Cookie policy</p>
            <p>Industry groups responded that the timeline is &quot;unworkable&quot; &amp; warned of compliance costs exceeding early estimates.</p>
        </body></html>"#;
        let text = extract_paragraphs(html);
        assert!(text.contains("European Commission announced new rules"));
        assert!(text.contains("\"unworkable\" & warned"));
        assert!(!text.contains("Menu"));
        assert!(!text.contains("Cookie policy"));
        assert!(!text.contains("code block"));
    }

    /// Regression: non-ASCII bodies whose BODY_CAP byte falls mid-char must
    /// not panic (String::truncate asserts is_char_boundary). Repro of the
    /// 2026-08-07/08 production crashes on Italian articles.
    #[test]
    fn caps_multibyte_text_without_panicking() {
        // Deterministic mid-char split: 1591 ASCII bytes then 2-byte 'è's, so
        // 'è' chars occupy odd byte offsets 1591-1592, 1593-1594, … and byte
        // BODY_CAP (1600) lands INSIDE one. String::truncate panics there.
        let body = format!("{}{}", "a".repeat(BODY_CAP - 9), "è".repeat(10));
        let text = extract_paragraphs(&format!("<p>{}</p>", body));
        assert!(text.len() <= BODY_CAP);
        assert!(!text.is_empty());
        // Fallback path too (no <p> structure).
        let text2 = extract_paragraphs(&format!("<div>{}</div>", body));
        assert!(text2.len() <= BODY_CAP);
        assert!(!text2.is_empty());
    }

    /// Regression: offsets found in a lowercased copy were used to slice the
    /// original. `to_lowercase()` changes byte lengths ('İ' is 2 bytes and
    /// becomes 3), so the slice landed off the paragraph or inside a char and
    /// panicked. Repro of the 2026-11-09 evening briefing crash (exit 101).
    #[test]
    fn letters_that_change_length_in_lowercase_do_not_shift_the_paragraphs() {
        let para = "İstanbul'da bugün açıklanan yeni kurallar, tüm yapay zekâ sağlayıcılarının \
                    eğitim verisi kaynaklarını açıklamasını zorunlu kılıyor.";
        let html = format!("<div>{}</div><P CLASS=\"x\">{}</P><p>İİİ</p>", "İ".repeat(7), para);
        assert_eq!(extract_paragraphs(&html), para);
    }

    #[test]
    fn a_teaser_repeated_by_its_page_counts_once() {
        let teaser = "The Culture Ministry says the aim is to streamline the pricing system. ".repeat(6);
        let content = format!("{teaser}\n\nArticle text: {teaser}");
        assert!(content.len() > 800);
        assert_eq!(source_text(&content), teaser.trim());
        assert!(is_teaser(&content));
        // The feed shortened it; the page has it whole.
        assert_eq!(source_text("It will raise the...\n\nArticle text: It will raise the bar &#8220;soon&#x201D;."), "It will raise the bar “soon”.");
        assert_eq!(source_text("It will raise the [&#8230;]\n\nArticle text: It will raise the bar."), "It will raise the bar.");
        assert_eq!(source_text("AT&#T; &#x; &#99999999999; R&D"), "AT&#T; &#x; &#99999999999; R&D");
        // The page gave only a piece of the snippet.
        assert_eq!(source_text("One. Two. Three.\n\nArticle text: Two."), "One. Two. Three.");
    }

    #[test]
    fn a_snippet_cut_at_the_feed_limit_is_a_teaser_until_a_body_is_added() {
        let snippet = "è".repeat(500);
        assert!(is_teaser(&snippet));
        assert!(is_teaser(""));
        let body = "Collaborators can share features on the site. ".repeat(10);
        assert!(!is_teaser(&format!("{snippet}\n\nArticle text: {body}")));
        assert!(!is_teaser(&format!("Short.\n\nArticle text: {}", "Long body text. ".repeat(60))));
    }

    #[test]
    fn a_google_news_link_is_only_its_title() {
        let html = format!("<a href=\"https://news.google.com/{}\">Nvidia touts deal</a>&nbsp;<font color=\"#6f6f6f\">Bloomberg</font>", "x".repeat(600));
        assert_eq!(source_text(&html), "Nvidia touts deal Bloomberg");
        assert!(is_teaser(&html));
        // A bare "<" in plain text is not a tag.
        assert_eq!(source_text("Rates < 5% for now, says the bank"), "Rates < 5% for now, says the bank");
    }

    #[test]
    fn a_text_that_only_repeats_the_title_says_nothing_more() {
        let beyond = |title: &str, source: &str, content: &str| {
            text_beyond_title(&RawArticle {
                title: title.into(), source_name: source.into(), ..article("https://x.com/a", content)
            })
        };
        assert_eq!(beyond("Judges call out ICE", "AP News", "Judges call out ICE AP News"), "");
        assert_eq!(beyond("Judges call out ICE", "r/law", "Judges call out ICE"), "");
        assert_eq!(beyond("NSA weighs rules", "Hacker News", "Article URL: https://a.b/c Comments URL: https://n.y/i Points: 372 # Comments: 381"), "");
        assert_eq!(beyond("NSA weighs rules", "Hacker News", "https://archive.ph/a Comments URL: https://n.y/i Points: 38"), "");
        assert_eq!(beyond("NSA weighs rules", "Hacker News", "186 points"), "");
        assert_eq!(beyond("NSA weighs rules", "s", ""), "");
        // Real text stays whole, also when it opens with the title.
        assert_eq!(beyond("Fire in Miami", "WSVN", "Fire in Miami kills two."), "Fire in Miami kills two.");
        assert_eq!(beyond("Show HN: X", "Hacker News", "I built X. Comments URL: https://n.y/i Points: 3"), "I built X.");
    }

    #[test]
    fn caps_output_length() {
        let para = format!("<p>{}</p>", "word ".repeat(200));
        let html = para.repeat(20);
        let text = extract_paragraphs(&html);
        assert!(text.len() <= BODY_CAP);
    }

    #[test]
    fn empty_on_paragraphless_html() {
        assert_eq!(extract_paragraphs("<div>short</div>"), "");
    }

    fn article(url: &str, snippet: &str) -> RawArticle {
        RawArticle {
            title: "A title".to_string(),
            url: url.to_string(),
            source_name: "A source".to_string(),
            source_url: String::new(),
            published_at: None,
            content_snippet: snippet.to_string(),
            sector: "freedom_health".to_string(),
            feed_id: "a_feed".to_string(),
            language: "en".to_string(),
            source_type: "news".to_string(),
            financial_metadata: None,
        }
    }

    /// Reddit serves a bot challenge in place of a post's page, with HTTP 200.
    /// Fetched, its text became the "article" of every Reddit story.
    #[test]
    fn a_reddit_page_is_never_fetched_for_its_body() {
        assert!(wants_body(&article("https://www.statnews.com/2026/11/16/a-story/", "A snippet.")));

        for url in [
            "https://www.reddit.com/r/whoop/comments/1abc/a_post/",
            "https://www.reddit.com/gallery/1abc",
            "https://old.reddit.com/r/whoop/comments/1abc/a_post/",
            "https://reddit.com/r/whoop/",
            "https://WWW.REDDIT.COM/r/whoop/",
        ] {
            assert!(!wants_body(&article(url, "The post's own text.")), "{url}");
        }
        // A site that only has "reddit.com" somewhere in its address is not Reddit.
        assert!(wants_body(&article("https://notreddit.com/a-story", "A snippet.")));
        assert!(wants_body(&article("https://example.org/why-reddit.com-blocks-bots", "A snippet.")));
    }

    /// Every Google News story's address is a Google News link. Fetched, it
    /// is a page of script settings, not the article.
    #[test]
    fn a_google_news_link_is_never_fetched_for_its_body() {
        for url in [
            "https://news.google.com/rss/articles/CBMiakFVX3lxTE1abc?oc=5",
            "https://NEWS.GOOGLE.COM/rss/articles/CBMiakFVX3lxTE1abc",
            "https://news.google.com/articles/CBMiakFVX3lxTE1abc?hl=en-US&gl=US&ceid=US:en",
        ] {
            assert!(!wants_body(&article(url, "<a href=\"x\">A headline</a>&nbsp;Publisher")), "{url}");
        }
        // The publisher's own page is still read, and so is an address that only
        // looks like Google News.
        assert!(wants_body(&article("https://www.theverge.com/2026/12/11/a-launch", "A snippet.")));
        assert!(wants_body(&article("https://news.google.com.example.org/a-story", "A snippet.")));
        assert!(wants_body(&article("https://example.org/news.google.com/a-story", "A snippet.")));
    }

    /// The shape of a Google News link page (trimmed): no paragraph, a big
    /// script of settings. The whole-page fallback kept the script as the
    /// article text.
    const GOOGLE_NEWS_PAGE: &str = r#"<!doctype html><html lang="en-US"><head><meta charset="utf-8"><title>Google News</title>
        <script data-id="_gd" nonce="abc">window.WIZ_global_data = {"DpimGf":false,"EP1ykd":["/_/*"],"FdrFJe":"-1234567890","Im6cmf":"/_/DotsSplashUi","LVIXXb":1,"MT7f9b":[],"QrtxK":"0","S06Grb":"","Yllh3e":"%.@.1733900000000000,123456789,987654321]","cfb2h":"boq_dotssplashserver_20261208.01_p0","eptZe":"/_/DotsSplashUi/","fPDxwd":[1763,1772],"gGcLoe":false,"nQyAE":{},"qwAQke":"DotsSplashUi","rtQCxc":-60,"w2btAe":"%.@.null,null,\"\",false,null,null,true,false]"};</script>
        <style>body{margin:0;font-family:Roboto,Arial,sans-serif}.a-very-long-class-name{display:none}</style>
        </head><body><c-wiz jsrenderer="abc" jsdata="deferred-i1" data-p="%.@.]"><div jsname="tRSr1"></div></c-wiz>
        <script nonce="abc">AF_initDataCallback({key: 'ds:0', hash: '1', data:["garturlres","https://example.org/the-real-article",1], sideChannel: {}});</script>
        </body></html>"#;

    #[test]
    fn a_page_that_is_only_scripts_gives_no_body() {
        assert_eq!(extract_paragraphs(GOOGLE_NEWS_PAGE), "");
        assert_eq!(strip_tags(GOOGLE_NEWS_PAGE), "Google News");
    }

    #[test]
    fn scripts_and_styles_are_never_read_as_text() {
        let story = "The commission voted to approve the measure after months of debate in the chamber.";
        let html = format!(
            "<SCRIPT type=\"text/javascript\">var t = '<p>{story} from a script string</p>';</SCRIPT>\
             <noscript><p>Please enable JavaScript in your browser to read this whole page properly.</p></noscript>\
             <p>{story}</p><style>p{{color:red}}</style><template><p>A template paragraph that a script would fill in later on.</p></template>"
        );
        assert_eq!(extract_paragraphs(&html), story);

        // Div-only content keeps its text and loses the code around it.
        let div = format!("<div>{}</div><script>window.WIZ_global_data = {{}};", story.repeat(2));
        let text = extract_paragraphs(&div);
        assert!(text.starts_with("The commission voted"));
        assert!(!text.contains("WIZ_global_data"), "{text}");

        // Tags that only start like one of those are kept as they were.
        let lookalike = format!("<p><scripted-quote>{story}</scripted-quote></p><p><styles>{story}</styles></p>");
        assert_eq!(extract_paragraphs(&lookalike), format!("{story} {story}"));
    }

    #[test]
    fn only_news_with_a_url_and_no_body_yet_is_fetched() {
        let news = article("https://example.org/a-story", "A snippet.");
        assert!(wants_body(&news));
        assert!(!wants_body(&RawArticle { source_type: "financial".to_string(), ..news.clone() }));
        assert!(!wants_body(&RawArticle { url: String::new(), ..news.clone() }));
        let grounded = "A snippet.\n\nArticle text: The whole article, from the feed.";
        assert!(!wants_body(&RawArticle { content_snippet: grounded.to_string(), ..news }));
    }

    /// The shape of an ANSA article page: its "Consentless" cookie/subscription
    /// offer comes first, in plain `<p>`s, then the article. Read as one body,
    /// the offer filled the whole 1,600-char budget and every ANSA story was
    /// summarized from a cookie notice. The wall goes, the article stays.
    const ANSA_WALL: &str = r#"
        <p>Se hai scelto di non accettare i cookie di  profilazione e tracciamento, puoi aderire all&rsquo;abbonamento "Consentless" a un  costo molto accessibile, oppure scegliere un altro abbonamento per accedere ad ANSA.it.</p>
        <p>Ti invitiamo a leggere le <a href="/x">Condizioni  Generali di Servizio</a>, la Cookie Policy e l'Informativa Privacy.</p>
        <p><strong>Puoi leggere tutti i titoli di ANSA.it<br> e 10  contenuti ogni 30 giorni<br>a &euro;16,99/anno</strong></p>
        <p class="txt-subtitle"><br><strong>Per accedere senza limiti a tutti i contenuti di ANSA.it</strong></p>
        <p>Se hai cambiato idea e non ti vuoi abbonare, puoi sempre esprimere il tuo consenso ai cookie di profilazione e tracciamento per leggere tutti i titoli di ANSA.it.</p>
        <p class="footer_text">Se accetti tutti i cookie di profilazione pubblicitaria e di tracciamento, noi e 750 terze parti selezionate utilizzeremo cookie e tecnologie simili.</p>
        <p class="footer_text">Per maggiori informazioni sui servizi di ANSA.it, puoi consultare le nostre risposte alle domande pi&ugrave; frequenti, oppure contattarci per email o telefono.</p>
    "#;

    /// What follows the article on a live ANSA page (trimmed, 2026-12-02): a
    /// video teaser (all link), the promo, the about line, the legal line, the
    /// certifications, a sponsored "ANSAcom" block and more teasers. On a short
    /// brief all of it fit under the body cap and was read as the story.
    const ANSA_FOOTER: &str = r#"
        <p class="title" id="teaser-video-1-title"><a href="/sito/videogallery/mondo/x.html"> <span class="title-text"> Ucraina, non si fermano i raid russi: feriti e danni in edifici e infrastrutture </span> </a></p>
        <p>
          Tutta l&rsquo;informazione di ANSA sempre con te. <span class="promo-extra">Notizie in tempo reale, foto, video e podcast.</span>
        </p>
        <p>Raccogliamo, pubblichiamo e distribuiamo informazione giornalistica <strong>dal 1945</strong> con sedi in Italia e nel mondo.</p>
        <p class="legal">Periodicit&agrave; quotidiana - Iscrizione al Registro della Stampa presso il Tribunale di Roma n. 212/1948 &mdash; &copy; Copyright ANSA Tutti i diritti riservati</p>
        <h2 id="footer-cert-0">Certificazione ISO 9001</h2>
        <p>I processi di produzione, distribuzione e pubblicazione di notizie giornalistiche in formato multimediale, servizi di informazione e comunicazione giornalistica ANSA sono certificati secondo la normativa internazionale UNI EN ISO 9001:2015.</p>
        <p>Misure per garantire la parit&agrave; di genere nel contesto lavorativo relativo alla produzione, distribuzione e pubblicazione di notizie giornalistiche in formato multimediale.</p>
        <p class="acom-title"><span class="inner-text"><strong>ANSA</strong>com Economia</span> <button class="info-trigger" type="button"><svg class="icon"><use href="/i.svg#info"></use></svg></button> <span class="info-tooltip" role="tooltip" hidden>Contenuti multimediali realizzati in collaborazione con enti o imprese.</span></p>
        <p class="title" id="teaser-mondo--ansacom-title"><a href="/sito/x.html"><span class="title-text">Med Dialogues: a Napoli il Business Forum Ispi-Deloitte per l'integrazione digitale</span></a></p>
        <p>Un paragrafo lungo dopo il pi&egrave; di pagina, senza link, che parla di tutt&rsquo;altro e non fa parte della notizia che si sta leggendo.</p>
    "#;

    const ANSA_ARTICLE: &str = "Il consiglio comunale ha approvato ieri sera il nuovo piano per il trasporto pubblico, \
                                che entrer&agrave; in vigore a gennaio con tre linee in pi&ugrave;.";
    const ANSA_ARTICLE_TEXT: &str = "Il consiglio comunale ha approvato ieri sera il nuovo piano per il trasporto pubblico, \
                                     che entrerà in vigore a gennaio con tre linee in più.";

    #[test]
    fn a_cookie_wall_ahead_of_the_article_is_dropped_and_the_article_kept() {
        let html = format!(
            "<html><body>{ANSA_WALL}<p class=\"title\">Titolo</p><p>{ANSA_ARTICLE}</p>{ANSA_FOOTER}</body></html>"
        );
        let text = extract_paragraphs(&html);
        assert_eq!(text, ANSA_ARTICLE_TEXT);
        let lower = text.to_lowercase();
        for junk in [
            "consentless", "cookie", "abbonamento", "16,99", // the wall
            "ucraina", "sempre con te", "dal 1945", "registro", "iso 9001", "parità di genere", // the footer
            "ansacom", "med dialogues", "tutt’altro", // after the footer
        ] {
            assert!(!lower.contains(junk), "{junk} leaked into: {text}");
        }
    }

    /// A page that is only the wall gives no body at all, so `fetch_body`
    /// returns nothing and the story is summarized from its feed snippet.
    #[test]
    fn a_page_that_is_only_a_cookie_wall_gives_no_body() {
        assert_eq!(extract_paragraphs(&format!("<html><body>{ANSA_WALL}</body></html>")), "");
        // The wall and the footer with no article between them: reading stops at
        // the footer, and the whole-page fallback does not read past it either.
        assert_eq!(extract_paragraphs(&format!("<html><body>{ANSA_WALL}{ANSA_FOOTER}</body></html>")), "");
        // The same wall with no <p> structure: the whole-page fallback refuses it.
        let divs = ANSA_WALL.replace("<p", "<div").replace("</p>", "</div>");
        assert_eq!(extract_paragraphs(&divs), "");
    }

    /// A news paragraph about cookies is not a wall: only the wall's own
    /// phrases are.
    #[test]
    fn a_story_about_cookies_keeps_its_paragraphs() {
        for para in [
            "Il Garante della privacy ha multato tre siti per i banner dei cookie, giudicati poco chiari per gli utenti che vogliono rifiutarli.",
            "Il Garante ha sanzionato un editore che installava cookie di profilazione senza chiedere il consenso ai lettori del suo sito.",
            "Regulators fined three publishers over cookie banners that made it harder to refuse tracking than to accept it, the agency said.",
        ] {
            assert_eq!(extract_paragraphs(&format!("<p>{para}</p>")), para);
        }
        // The same holds for a page with no <p>s: the whole-page fallback keeps it.
        let terms = "<div>L'Antitrust ha multato la compagnia telefonica perché le condizioni generali di servizio \
                     cambiavano senza preavviso. Il sito chiedeva di accettare i cookie di profilazione o pagare, \
                     e la sanzione arriva a tre milioni di euro.</div>";
        assert!(extract_paragraphs(terms).starts_with("L'Antitrust ha multato"));
    }

    /// A paragraph that is only a link is another story's headline; a link
    /// inside a sentence is part of the story.
    #[test]
    fn a_paragraph_that_is_only_a_link_is_skipped() {
        let headline = "<p class=\"title\"><a href=\"/other\"><span>Another story's headline, written long enough to pass the paragraph length filter all on its own</span></a></p>";
        let story = "<p>The council <a href=\"/plan\">approved the transport plan</a> last night, and it takes effect in January with three new lines.</p>";
        assert_eq!(
            extract_paragraphs(&format!("{headline}{story}")),
            "The council approved the transport plan last night, and it takes effect in January with three new lines."
        );
        let sentence = "EU ministers agreed on Tuesday to extend the sanctions on Russian banks for six more months.";
        // Tags that start with an "a" but are not links, an anchor that closes
        // itself, and a paragraph with the link's text repeated outside it.
        for html in [
            format!("<p><abbr title=\"x\">{sentence}</abbr></p>"),
            format!("<p><ARTICLE>{sentence}</ARTICLE></p>"),
            format!("<p><a name=\"top\"/>{sentence}</p>"),
            format!("<p><A HREF=\"/eu\">EU</A> {}</p>", &sentence[3..]),
        ] {
            assert_eq!(extract_paragraphs(&html), sentence, "{html}");
        }
        // An entity next to a headline link is not a word of its own.
        let with_entity = "<p><a href=\"/x\">Another story's headline, written long enough to pass the paragraph length filter all on its own</a>&nbsp;&raquo;</p>";
        assert_eq!(extract_paragraphs(with_entity), "");
    }

    #[test]
    fn named_entities_italian_pages_use_are_decoded() {
        assert_eq!(
            strip_tags("<b>Citt&agrave;</b> pi&ugrave; &laquo;forte&raquo; &ndash; costa &euro;5 &amp;lt;"),
            "Città più «forte» – costa €5 &lt;"
        );
        assert_eq!(super::decode_entities("no entities"), "no entities");
    }

    /// Content with no <p> structure but substantial text (common in
    /// content:encoded) must fall back to whole-document stripping.
    #[test]
    fn falls_back_to_strip_tags_for_div_only_content() {
        let body = format!("<div>{}</div>", "The commission voted to approve the measure after months of debate. ".repeat(5));
        let text = extract_paragraphs(&body);
        assert!(text.contains("commission voted to approve"));
        assert!(!text.contains('<'));
    }
}

