//! Drops summaries in which the AI says it had nothing to summarize, before they
//! become briefing cards.
//!
//! When a source gives the summarizer nothing to work with (a cookie notice, a
//! Google News wrapper page full of script, a title and no text), or when the
//! story is outside the reader's interests, the model sometimes writes a card
//! *about that* instead of failing: "No substantive content found in source;
//! cannot generate intelligence briefing", "Irrelevant Weather Report: No Tech or
//! AI Impact", or a summary opening "The provided source material consists
//! entirely of technical JavaScript configuration data…". Between 20 Nov and
//! 10 Dec 2026 that put about 45 such cards in the daily and Freedoms briefings
//! (7 of them in one Miami section). None of them carried an entity mention.
//!
//! Three outcomes per story ([`judge`]):
//! - **Drop** when the headline *leads* with the verdict ("No Viable
//!   Intelligence…", "Irrelevant Crime Report…", "Local Event: No Tech
//!   Relevance"), names a missing source anywhere ("no substantive content",
//!   "cookie consent options", "minimal content", "cannot generate"), or the summary's first
//!   sentence talks about the input ("The provided source…") and says it was
//!   empty, a cookie wall, script or metadata, or only a title.
//! - **Trim** when real news is followed by a verdict clause after `;` or a
//!   dash ("Monza Defeats Fiorentina 3-0 in Serie A; No Direct Tech
//!   Relevance"): the story stays, the clause goes.
//! - **Keep** everything else. Single words like "Insufficient" or "Limited"
//!   are never enough ("Sovereign AI: Why Data Residency Is Insufficient…"),
//!   nor is a movement called "No Tav".

use crate::claude::SummarizedStory;

/// What to do with one summarized story.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Keep,
    /// The headline without its trailing relevance verdict.
    Trim(String),
    /// Leave the story out; the reason is for the log.
    Drop(&'static str),
}

/// Phrases that mean "the source was empty" wherever they sit in a headline.
const HEADLINE_HOLLOW: &[&str] = &[
    "no substantive content",
    "no substantive information",
    "no substantive details",
    "no substantive news",
    "no substantive match",
    "no viable intelligence",
    "no actionable intelligence",
    "minimal content",
    "cookie consent options",
    "cookie consent policies",
    "cannot generate",
];

/// How a summary starts when the model writes about its input, not the news.
const META_OPENINGS: &[&str] = &[
    "the provided",
    "the source material",
    "the source text",
    "the source article",
    "the source input",
    "this input",
    "the input",
];

/// In a [`META_OPENINGS`] first sentence: the input had nothing usable.
const META_EMPTY: &[&str] = &[
    "no substantive",
    "devoid of",
    "javascript",
    "cookie",
    "rss feed wrapper",
    "metadata",
    "only the title",
    "only a title",
    "exclusively of a title",
    "no information about",
    "no mention of",
];

/// A headline clause that is the model's judgement of relevance or of its
/// source, not news: "No Direct Tech Relevance", "Irrelevant to Tech Founder",
/// "Low Relevance to Tech Founder", "No Specific Product Data Available".
fn is_verdict(clause: &str) -> bool {
    let c = clause.trim().to_lowercase();
    if c.starts_with("irrelevant") {
        return true;
    }
    if c.starts_with("low relevance") || c.starts_with("minimal relevance") {
        return true;
    }
    if !c.starts_with("no ") {
        return false;
    }
    [
        "relevan",
        "actionable intelligence",
        "viable intelligence",
        "relevant intelligence",
        "tech intelligence",
        "substantive content",
        "substantive information",
        "substantive details",
        "substantive data",
        "substantive news",
        "content available",
        "details available",
        "significant tech",
        "significant ai",
        "news detected",
        "data available",
    ]
    .iter()
    .any(|w| c.contains(w))
}

/// Byte offsets where a `;` or spaced dash separates two headline clauses,
/// with the offset where the next clause starts.
fn clause_breaks(headline: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (i, ch) in headline.char_indices() {
        let next = i + ch.len_utf8();
        match ch {
            ';' => out.push((i, next)),
            '-' | '–' | '—' => {
                let before = headline[..i].ends_with(' ');
                let after = headline[next..].starts_with(' ');
                if before && after {
                    out.push((i - 1, next));
                }
            }
            _ => {}
        }
    }
    out
}

fn first_sentence(text: &str) -> String {
    let lower = text.trim_start().to_lowercase();
    let end = lower
        .char_indices()
        .find(|&(i, c)| c == '.' && lower[i + 1..].starts_with(char::is_whitespace))
        .map(|(i, _)| i)
        .unwrap_or(lower.len());
    let mut s = lower[..end].to_string();
    if let Some((cut, _)) = s.char_indices().nth(400) {
        s.truncate(cut);
    }
    s
}

/// Decide what to do with a story from its AI headline and summary.
pub fn judge(headline: &str, summary: &str) -> Verdict {
    let lower = headline.to_lowercase();
    if HEADLINE_HOLLOW.iter().any(|p| lower.contains(p)) {
        return Verdict::Drop("headline says the source was empty");
    }

    let breaks = clause_breaks(headline);
    let lead = breaks.first().map_or(headline, |&(end, _)| &headline[..end]);
    let lead_main = lead.split_once(':').map_or(lead, |(a, _)| a);
    if is_verdict(lead_main) {
        return Verdict::Drop("headline is a relevance verdict");
    }
    if let Some((_, after_colon)) = lead.split_once(':')
        && is_verdict(after_colon)
    {
        return Verdict::Drop("headline is a relevance verdict");
    }

    let opening = first_sentence(summary);
    if META_OPENINGS.iter().any(|o| opening.starts_with(o)) && META_EMPTY.iter().any(|t| opening.contains(t)) {
        return Verdict::Drop("summary says the source had no usable content");
    }

    // Real news with a verdict tacked on: keep the news, cut the verdict.
    if let Some(&(end, start)) = breaks.last()
        && is_verdict(&headline[start..])
    {
        // An earlier clause can be a verdict too ("X; No Tech Relevance; Low Signal").
        let mut cut = end;
        for &(e, s) in breaks.iter().rev().skip(1) {
            if is_verdict(&headline[s..cut]) {
                cut = e;
            } else {
                break;
            }
        }
        let kept = headline[..cut].trim_end().to_string();
        if !kept.is_empty() {
            return Verdict::Trim(kept);
        }
    }
    Verdict::Keep
}

/// Applies [`judge`] to every story: dropped stories are left out, trimmed
/// headlines are rewritten. Returns the kept stories and how many were dropped.
/// `edition` names the briefing in the log.
pub fn drop_hollow(stories: Vec<SummarizedStory>, edition: &str) -> (Vec<SummarizedStory>, usize) {
    let mut kept = Vec::with_capacity(stories.len());
    let mut dropped = 0;
    for mut s in stories {
        match judge(&s.headline, &s.summary) {
            Verdict::Keep => kept.push(s),
            Verdict::Trim(headline) => {
                tracing::info!("{edition}: trimmed relevance verdict from '{}'", s.headline);
                s.headline = headline;
                kept.push(s);
            }
            Verdict::Drop(why) => {
                tracing::info!("{edition}: dropped '{}' ({why}; {})", s.headline, s.article.url);
                dropped += 1;
            }
        }
    }
    if dropped > 0 {
        tracing::info!("{edition}: dropped {dropped} stories whose summary had nothing to report");
    }
    (kept, dropped)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dropped(h: &str, s: &str) -> bool {
        matches!(judge(h, s), Verdict::Drop(_))
    }

    const NEWS: &str = "Florida has surpassed its modern-era record for executions. More text.";

    #[test]
    fn the_testers_examples_are_dropped() {
        for h in [
            "No substantive content found in source; cannot generate intelligence briefing",
            "No Viable Intelligence: Miami Dolphins Article Contains No Substantive Content",
            "Irrelevant Weather Report: No Tech or AI Impact",
            "No Viable Intelligence for Tech Founder",
            "No actionable intelligence; FanDuel odds page contains only technical script data",
            "No Relevance: Italian Domestic Crime Report",
            "No AI/Tech Relevance: Italian Police Chief Suicide Report",
            "No Significant Tech or AI Developments in Source Article",
            "Irrelevant Local Crime Report - No Tech or AI Relevance",
            "ANSA Politica Article Offers Cookie Consent Options Amid Minimal Content",
        ] {
            assert!(dropped(h, NEWS), "{h}");
        }
    }

    #[test]
    fn a_label_followed_by_a_verdict_is_dropped() {
        for h in [
            "Miami Beach Real Estate Listing Analysis: No Actionable Tech Intelligence",
            "Italian Legal News: No Direct Relevance to AI/Tech Sector",
            "ANSA Funeral Report: Irrelevant to Tech Founder",
        ] {
            assert!(dropped(h, NEWS), "{h}");
        }
    }

    #[test]
    fn a_summary_about_an_empty_source_is_dropped() {
        for s in [
            "The provided source material consists entirely of technical JavaScript configuration data and Google News RSS metadata. Nothing else.",
            "The provided source contains only a cookie policy notice and no substantive content about the political discussion. More.",
            "The provided source text contains only the title of a CNET article titled 'The 9 Best Fitness Trackers'.",
            "The source article provides no substantive details about the De Cos agreement with the ECB.",
        ] {
            assert!(dropped("Miami Dolphins vs Denver Broncos Game Preview", s), "{s}");
        }
    }

    #[test]
    fn real_news_with_a_verdict_tacked_on_keeps_the_news() {
        let cases = [
            ("Monza Defeats Fiorentina 3-0 in Serie A; No Direct Tech Relevance", "Monza Defeats Fiorentina 3-0 in Serie A"),
            ("Florida Sets Execution Record; No Direct Tech Relevance for Miami Founder", "Florida Sets Execution Record"),
            ("Hamilton Demands Ferrari Talks After Leclerc Clash; Irrelevant to Tech Stack", "Hamilton Demands Ferrari Talks After Leclerc Clash"),
            ("Tamarac Home Fire Displaces Family — No AI/Tech Relevance", "Tamarac Home Fire Displaces Family"),
            ("No Tav Movement Marches in Val di Susa; Low Relevance to Tech Founder", "No Tav Movement Marches in Val di Susa"),
            ("Bishops Apologize; No Tech Relevance; Irrelevant to Founder", "Bishops Apologize"),
        ];
        for (h, want) in cases {
            assert_eq!(judge(h, NEWS), Verdict::Trim(want.into()), "{h}");
        }
    }

    #[test]
    fn near_misses_are_kept() {
        for (h, s) in [
            ("Sovereign AI: Why Data Residency Is Insufficient for True Control", NEWS),
            ("Limited Information Available on Eni's $50B Argentine Gas Export Project", "The source article from ANSA Mondo announces that Eni has launched a major project. More."),
            ("Napoli Crisis Deepens; Çalhanoğlu Fitness and Milan Title Hopes Dominate", "The provided source material is a Google News RSS feed entry rather than the full article text, limiting the data to the headline. More."),
            ("US Lawmakers Clash Over H-1B Visa Reform", "The provided source material indicates a political conflict among US lawmakers. More."),
            ("No Deal: EU and US Fail to Agree on Chip Tariffs", NEWS),
            ("Apple Ships iOS 27 - New Features Explained", NEWS),
            ("JavaScript Runtime Bun Hits 2.0", "Bun 2.0 ships a faster JavaScript runtime. More."),
            ("EU Fines Google €150M Over Cookie Consent Banners", NEWS),
            ("No Substantive Progress in Ukraine Peace Talks", NEWS),
            ("No Intelligence Sharing: US Pauses Intel to Kyiv", NEWS),
            ("No Content Moderation: Meta Ends Fact-Checking", NEWS),
            ("Deno Opens Its Runtime", "The source code of the new JavaScript runtime is now public. More."),
        ] {
            assert_eq!(judge(h, s), Verdict::Keep, "{h}");
        }
    }

    #[test]
    fn a_headline_that_is_only_a_verdict_never_trims_to_nothing() {
        assert!(dropped("No Tech Relevance", NEWS));
        assert!(dropped("Irrelevant", NEWS));
    }

    #[test]
    fn odd_text_does_not_panic() {
        for h in ["", ";", " - ", "—", "a; ", ":", "é; No Tech Relevance"] {
            let _ = judge(h, "");
            let _ = judge(h, "The provided. ");
        }
        assert_eq!(judge("é; No Tech Relevance", NEWS), Verdict::Trim("é".into()));
    }
}
