//! Screens each AI summary for the "non-stories" the summarizer writes when it
//! has nothing to report, before they reach the briefing.
//!
//! Two kinds showed up in the stored briefings (from September 2026 on, up to
//! about fifteen in one briefing):
//!
//! - **No content.** The page was a cookie wall, page code or a bare news-feed
//!   entry, and the summary opens by saying so ("The provided source material
//!   consists entirely of Google News RSS metadata and JavaScript…"), or the
//!   headline does ("No substantive content found in source"). Whatever follows
//!   is guessed from a title. These are dropped.
//! - **A relevance verdict.** The summarizer judged a Miami or Italy story by
//!   the reader's tech work and wrote the verdict into the headline
//!   ("Irrelevant Local Crime Report - No Tech or AI Relevance"). When the
//!   verdict is the whole headline or its front, the story is dropped. When a
//!   real headline comes first ("Florida Plane Crash Kills 9; No Tech Relevance
//!   for Miami-Based AI Founder"), only the verdict is cut and the story stays:
//!   the curator asks for Miami crime and weather and Serie A results on their
//!   own merit.
//!
//! The phrases are matched only where and how the summarizer writes them: a
//! verdict starts the headline or follows a separator and runs to the end of its
//! clause, and the summary's first sentences talk about "the provided source". So
//! real headlines such as "Study Finds No AI Impact on Jobs", "Ukraine War: No
//! Impact on AI Chips, Says Nvidia" or "Hospital Fire, No Verifiable Details on
//! Casualties" are left alone.
//! Checked against every news story stored from March to December 2026 (34,474):
//! 97 dropped, 40 headlines cut back to the news.

use regex::Regex;
use std::sync::LazyLock;

/// What to do with one summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Keep,
    /// Keep the story under this headline (a relevance verdict was cut off its end).
    Retitle(String),
    /// Leave the story out of the briefing, for this reason.
    Drop(&'static str),
}

pub const NO_CONTENT_SUMMARY: &str = "the summary says the source had no article";
pub const NO_CONTENT_HEADLINE: &str = "the headline says the source had no content";
pub const RELEVANCE_HEADLINE: &str = "the headline is a relevance verdict, not news";
pub const LABEL_HEADLINE: &str = "only a label is left once the relevance verdict is cut";
/// Used by the summarizer when the model itself answers `"no_content": true`.
pub const MODEL_NO_CONTENT: &str = "the model found no news in the source";

/// Where the summarizer starts a verdict: the headline's start, or right after
/// `;` `:` `|` `,` or a spaced dash.
const ANCHOR: &str = r"(?:^|[;:|,]|\s[-\x{2013}\x{2014}])\s*";

/// Where a verdict stops: the headline's end, or a separator before more text.
const END: &str = r"\s*(?:$|[;:|]|\s[-\x{2013}\x{2014}]\s)";

/// The reader-relevance words the summarizer qualifies its verdicts with. No
/// "business", "market" or "iOS": "No Market Impact" is a real claim in a finance
/// story.
const TECH: &str = r"(?:tech(?:nology|nical)?|ai|e-?com(?:merce)?|founder|reader)";

/// Who a verdict says the story is irrelevant to: "for Miami-Based AI Founder",
/// "to Smart Home or Tech Sector", "on Miami Tech Sector".
const SCOPE: &str = r"\s+(?:for|to|on)\s+(?:(?:the|a|an|our|your|any)\s+)?(?:[\w/&'\x{2019}-]+\s+){0,4}?(?:founder|reader|sector|stack|strategy|industry|profile|audience|briefing|tech|ai|e-?com(?:merce)?)\b";

/// Which article a verdict was about: "in Local Crime Report", "from Italy".
const ARTICLE: &str = r"\s+in\s+(?:[\w'\x{2019}-]+\s+){0,3}?(?:report|article|recap|news|item|feed|briefing|data|content|source)\b|\s+from\s+[\w'\x{2019}-]+";

/// A relevance verdict, from its [`ANCHOR`] to its [`END`]. What may follow the
/// verdict before it ends is only a [`SCOPE`] or an [`ARTICLE`], then "Provided" /
/// "Available". A real claim goes on with its own words ("No Impact on AI Chips,
/// Says Nvidia") and so never reaches an [`END`].
static RELEVANCE: LazyLock<Regex> = LazyLock::new(|| {
    let techs = format!(r"{TECH}(?:(?:\s*[/,&]\s*|\s+)(?:(?:or|and)\s+)?{TECH})*");
    let pattern = format!(
        r"(?i){ANCHOR}(?:no\s+(?:(?:direct|major|significant|immediate|real|clear|actionable|relevant|viable|notable|specific)\s+)*{techs}\s+(?:relevance|impact|implications?|signal|intel|intelligence|developments?|angle|details)\b|no\s+(?:(?:direct|major|significant|immediate|real|clear)\s+)*(?:relevance|relevant|impact|implications?|signal){SCOPE}|no\s+(?:(?:actionable|viable|relevant|usable)\s+)+(?:intel|intelligence)\b|no\s+relevance\b|irrelevant(?:(?:\s+[\w'\x{{2019}}-]+){{0,4}}?\s+(?:report|news|data|content|item|feed|article|information|listing)\b)?)(?:{SCOPE}|{ARTICLE})?(?:\s+(?:provided|available|detected|found))?{END}"
    );
    Regex::new(&pattern).expect("relevance pattern")
});

/// "… Irrelevant to Tech Sector" woven into the end of a headline without a separator.
static RELEVANCE_WOVEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\birrelevant\s+(?:to|for)\s+(?:[\w/&'\x{2019}-]+\s+){0,3}?(?:founder|reader|sector|stack|briefing|profile|audience)\s*$")
        .expect("woven relevance pattern")
});

/// A headline that says the source itself was empty. At the start only, except for
/// phrases no real headline uses: "No Verifiable Details on Casualties" after a
/// comma is reporting, not an empty page.
static NO_CONTENT_IN_HEADLINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\W*(?:no\s+substantive(?:\s+\w+){0,2}\s+(?:content|information|news|details|data|coverage|reporting)|no\s+verifiable\s+(?:details|information)|insufficient\s+information)\b|\bno\s+substantive\s+content\b|\bcannot\s+generate\b(?:\W+\w+){0,2}?\W+(?:intelligence|briefing|summary|analysis)\b")
        .expect("no-content headline pattern")
});

/// A summary that talks about its input: it opens with "The provided source
/// material…", "The source article…", "The input…", or says "the provided source
/// text" in its first sentences. "The article provides no factual basis for the
/// claim" is reporting, so a bare "The article" does not count.
static ABOUT_THE_INPUT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\W*(?:the|this)\s+(?:(?:(?:provided|available|supplied|original|linked|given|raw|input|source)\s+)+(?:source|input|text|article|snippet|material|page|feed|content)|(?:source|input|snippet|material))\b|\bthe\s+provided\s+(?:source|input|text|article|snippet|material)\b")
        .expect("input-opening pattern")
});

/// Page furniture that is not an article.
const JUNK: &str = r"(?:cookie|consent|javascript|metadata|rss|script|privacy|subscription|paywall|tracking|configuration|boilerplate|navigation|wrapper|placeholder)";

/// In such an opening, the admission that there was no article. The gap before the
/// junk word stays inside one sentence, but a dot inside a word ("ANSA.it") is
/// not a sentence end.
static NO_ARTICLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i)\b(?:consists?|consisting|composed|comprised?)\s+(?:(?:almost|nearly)\s+)?(?:entirely|solely|only|exclusively|primarily|mostly|largely|mainly|chiefly|predominantly)\s+of\b(?:[^.]|\.\S){{0,80}}?\b{JUNK}|\bcontains?\s+only\b(?:[^.]|\.\S){{0,60}}?\b(?:{JUNK}|headline|title|link)|\brather\s+than\s+(?:the\s+|a\s+|an\s+|any\s+)?(?:(?:actual|substantive|full|real|readable|journalistic|original)\s+)+(?:article|news|story|report|content|text|reporting)|\brather\s+than\s+(?:journalistic|news)\s+(?:content|reporting)|\b(?:contains?|provides?|offers?|has|holds?|includes?)\s+(?:no|zero)\s+(?:substantive|relevant|factual|actual|usable)\s+(?:[\w-]+\s+){{0,2}}?(?:content|information|details|text|news|reporting|data|article|material)\b|\bnot\s+(?:been\s+)?included\s+in\s+the\s+(?:provided|input|source|snippet|text)|\bdoes\s+not\s+(?:contain|include)\s+(?:any\s+)?(?:substantive|factual|actual)|\b(?:consists?\s+of|is)\s+(?:only\s+)?(?:a|an)\s+(?:raw\s+)?(?:google\s+news\s+)?rss\s+(?:feed\s+)?(?:entry|wrapper|item|link|snippet)"
    ))
    .expect("no-article pattern")
});

/// What is left of "Local Crime Report: No Relevance to Tech or AI Sector" once
/// the verdict is cut: a label for a kind of article, not a headline. Only a short
/// head counts; "Apple Posts Record Earnings Report" is news.
static LABEL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:report|news|item|article|analysis|data|content|feed|artifact|snippet|coverage)\W*$")
        .expect("label pattern")
});
const LABEL_MAX_WORDS: usize = 4;

/// How much of the summary's start is read: the opening sentence or two, where the
/// summarizer puts its remarks about the input. Counted in chars, never bytes.
const OPENING_CHARS: usize = 400;

fn opening(summary: &str) -> &str {
    match summary.char_indices().nth(OPENING_CHARS) {
        Some((i, _)) => &summary[..i],
        None => summary,
    }
}

/// True when the summary's opening says the source held no article.
pub fn summary_admits_no_content(summary: &str) -> bool {
    let open = opening(summary);
    ABOUT_THE_INPUT.is_match(open) && NO_ARTICLE.is_match(open)
}

fn trim_separators(s: &str) -> &str {
    s.trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, ';' | ':' | '|' | ',' | '-' | '\u{2013}' | '\u{2014}')
    })
}

/// Decide what happens to one summarized story, from its headline and summary.
pub fn classify(headline: &str, summary: &str) -> Verdict {
    if summary_admits_no_content(summary) {
        return Verdict::Drop(NO_CONTENT_SUMMARY);
    }
    if NO_CONTENT_IN_HEADLINE.is_match(headline) {
        return Verdict::Drop(NO_CONTENT_HEADLINE);
    }

    let Some(verdict) = RELEVANCE.find(headline) else {
        // Woven in with no separator: there is no clean headline to keep.
        if RELEVANCE_WOVEN.is_match(headline) {
            return Verdict::Drop(RELEVANCE_HEADLINE);
        }
        return Verdict::Keep;
    };

    let head = trim_separators(&headline[..verdict.start()]).trim();
    if head.is_empty() {
        // The verdict opens the headline: the summarizer framed it as a non-story.
        return Verdict::Drop(RELEVANCE_HEADLINE);
    }
    if verdict.end() < headline.len() {
        // More text follows the verdict ("X: No Tech Relevance; Y"): not a shape the
        // summarizer writes, and cutting it would lose Y. Leave the headline alone.
        return Verdict::Keep;
    }
    if head.split_whitespace().count() <= LABEL_MAX_WORDS && LABEL.is_match(head) {
        return Verdict::Drop(LABEL_HEADLINE);
    }
    Verdict::Retitle(head.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Real summary openings from stored briefings (2026-10 / 2026-11).
    const RSS_JS: &str = "The provided input consists solely of a Google News RSS feed wrapper and internal JavaScript configuration data rather than an actual news article or report.";
    const COOKIE: &str = "The provided source contains only a cookie policy notice and subscription information, with no mention of the Inter vs Genoa match, player performances, or match outcome.";
    const REAL: &str = "A plane crash in Florida has resulted in nine fatalities, according to a New York Times report.";

    fn dropped(headline: &str, summary: &str) -> bool {
        matches!(classify(headline, summary), Verdict::Drop(_))
    }

    #[test]
    fn the_testers_three_examples_are_dropped() {
        assert_eq!(
            classify(
                "Irrelevant Local Crime Report - No Tech or AI Relevance",
                "This report details a local criminal incident in Miami-Dade County, specifically a shooting."
            ),
            Verdict::Drop(RELEVANCE_HEADLINE)
        );
        assert_eq!(
            classify(
                "No substantive content found in source; cannot generate intelligence briefing",
                RSS_JS
            ),
            Verdict::Drop(NO_CONTENT_SUMMARY)
        );
        // Caught by its summary, which says the source was only a feed entry.
        assert_eq!(
            classify(
                "Miami Beach Real Estate Listing Analysis: No Actionable Tech Intelligence",
                "The provided input consists of a raw Google News RSS feed entry for a specific residential property listing at 6365 Collins Ave, Miami Beach, FL 33141."
            ),
            Verdict::Drop(NO_CONTENT_SUMMARY)
        );
    }

    #[test]
    fn summaries_that_admit_there_was_no_article_are_dropped() {
        for summary in [
            RSS_JS,
            COOKIE,
            "The provided source material consists entirely of Google News RSS feed metadata and JavaScript configuration objects rather than the actual article.",
            "The provided source material consists primarily of ANSA.it's cookie consent notices, subscription pricing tiers, and privacy policy details.",
            "The provided source material is a Google News RSS feed entry rather than the full article text, limiting the available data to the headline.",
            "The provided source material consists of a Google News RSS feed entry for an Artnet News article titled 'How Art Basel Miami Beach Keeps Its Edge.' The actual content of the article is not included in the input, only the metadata and URL.",
            "The source article provides no substantive details about the De Cos agreement with the European Central Bank (ECB) beyond a brief mention.",
            "The source links to an AI layoffs tracker hosted on Layoffs.fyi, but the provided snippet contains only a script fragment and no substantive article text.",
            "The provided source from TravelMole contains only metadata and script fragments rather than a readable news story.",
        ] {
            assert!(summary_admits_no_content(summary), "should drop: {summary}");
            assert_eq!(classify("Some Ordinary Headline", summary), Verdict::Drop(NO_CONTENT_SUMMARY));
        }
    }

    #[test]
    fn headlines_that_say_the_source_was_empty_are_dropped() {
        for headline in [
            "No substantive content available",
            "No substantive match details available",
            "No verifiable details on Barberini cinema dispute",
            "Insufficient Information on Bari Vice-Mayor Incident",
            "ANSA Article Primarily Discusses Cookie Policy, No Substantive Content on Ucei",
        ] {
            assert_eq!(
                classify(headline, REAL),
                Verdict::Drop(NO_CONTENT_HEADLINE),
                "{headline}"
            );
        }
    }

    #[test]
    fn verdict_headlines_are_dropped() {
        for headline in [
            "Irrelevant Legal News: Miami Beach Shooting Sentencing",
            "No Relevance: Italian Domestic Crime Report",
            "No Relevance to Tech Founder",
            "No Tech Signal in Weather Report",
            "No Viable Intelligence for Tech Founder",
            "No Actionable Intel: Rams vs South Florida Sports Report Irrelevant to Tech Founder",
            "No Significant Tech or AI Developments in Source Article",
            "No AI/Tech Relevance: Italian Police Chief Suicide Report",
            // Woven in, no separator: nothing clean to keep.
            "Historical Site Fire Irrelevant to Tech Sector",
            // After the cut only a label is left.
            "Local Crime Report: No Relevance to Tech or AI Sector",
            "ANSA Funeral Report: Irrelevant to Tech Founder",
        ] {
            assert!(dropped(headline, REAL), "should drop: {headline}");
        }
    }

    #[test]
    fn a_real_headline_keeps_its_story_with_the_verdict_cut() {
        for (headline, kept) in [
            ("Florida Plane Crash Kills 9; No Tech Relevance for Miami-Based AI Founder", "Florida Plane Crash Kills 9"),
            ("Monza Defeats Fiorentina 3-0 in Serie A; No Direct Tech Relevance", "Monza Defeats Fiorentina 3-0 in Serie A"),
            ("Hamilton Demands Ferrari Talks After Leclerc Clash; Irrelevant to Tech Stack", "Hamilton Demands Ferrari Talks After Leclerc Clash"),
            ("Eni Stock Rises on Jun\u{ed}n-5 Restart; No Direct AI/E-com Impact", "Eni Stock Rises on Jun\u{ed}n-5 Restart"),
            ("ICE Arrests at Seattle Airport Delay Flight; No Direct Impact on Miami Tech Sector", "ICE Arrests at Seattle Airport Delay Flight"),
            ("Traffic Disruption on Palmetto Expressway: No Direct Tech Implications", "Traffic Disruption on Palmetto Expressway"),
            ("Italian Victims Identified in Spanish Train Crash: No Direct Tech or AI Relevance", "Italian Victims Identified in Spanish Train Crash"),
            ("Messi Wins Inter Miami Goal of the Month; No Technical or AI Relevance", "Messi Wins Inter Miami Goal of the Month"),
            ("Crime Report: Domestic Homicide in Lombardy; No Tech Relevance", "Crime Report: Domestic Homicide in Lombardy"),
            ("EDEN Miami Art Week 2026 Announced by Artsy; No Tech or AI Details Provided", "EDEN Miami Art Week 2026 Announced by Artsy"),
            ("Rep. Salazar Wins FL-27 Recount \u{2014} No Direct AI/Tech Impact for Miami Founder", "Rep. Salazar Wins FL-27 Recount"),
            // A long head that ends in "Report" is still news, not a label.
            ("Apple Posts Record Earnings Report; No Direct AI Impact", "Apple Posts Record Earnings Report"),
        ] {
            assert_eq!(classify(headline, REAL), Verdict::Retitle(kept.to_string()), "{headline}");
        }
    }

    #[test]
    fn real_headlines_that_use_the_same_words_are_kept() {
        for headline in [
            "Grok 4.5's Affordable Pricing May Render Benchmark Gaps Irrelevant",
            "Bryan Norcross Declares No Further Tropical Development Likely This Hurricane Season",
            "Air Force Cloud Breach: Hackers Penetrated System, No Mission\u{2011}Critical Impact",
            "Gip Milano Rejects Siher Freeze, No Impact on Ministry\u{2019}s Anti\u{2011}Violence Commitment",
            "Italy Advances 'Decree Bollettes' with No Substantive Changes Ahead of EU Compliance Review",
            "Study Finds No AI Impact on Jobs So Far",
            "Fed Holds Rates: No Market Impact Expected",
            "Limited Information Available on Eni's $50B Argentine Gas Export Project",
            "Court Rules AI Cannot Generate Copyrightable Works",
            // Reporting that details are scarce, after a separator, is still news.
            "Hospital Fire, No Verifiable Details on Casualties",
            "Iran Strike: Insufficient Information Emerges From Tehran",
            "Talks End; No Substantive Information Released",
            "Lawsuit Filed - No Substantive Information Disclosed By Company",
            // The same verdict words, going on into a real claim.
            "Ukraine War: No Impact on AI Chips, Says Nvidia",
            "Tesla Recall: No Relevance Found in Probe",
            "Fed Chair: Irrelevant Data Won't Sway Rates",
            "No Relevance Found Between Vaccines and Autism, Study Says",
            "Report: Hackers Posted Data, No Technical Details Released",
            "No AI Impact Seen on Jobs Yet, Fed Study Says",
            "Pentagon: No Actionable Intelligence Before the Attack",
        ] {
            assert_eq!(classify(headline, REAL), Verdict::Keep, "{headline}");
        }
    }

    #[test]
    fn real_summaries_that_mention_the_cookie_wall_in_passing_are_kept() {
        for summary in [
            // The news comes first; the wall is a remark further on.
            "The Milan Stock Exchange (Piazza Affari) experienced a significant acceleration in its final hour of trading. While the article text provided is heavily obscured by ANSA's cookie consent and subscription paywall notices, the core financial data remains clear.",
            "The provided source material contains two distinct and unrelated news items that require separate analysis. First, Boynton Beach is launching its holiday season.",
            "The provided source material consists entirely of sports journalism regarding a rugby match between South Africa and Italy.",
            "The provided source text is a paywall-gated article from ANSA Economia dated November 26, 2026, focusing on Fabio De Cos, the Governor of the Bank of Italy.",
            // Not about the input at all, so the absence words don't count.
            "Meta's new runtime consists primarily of JavaScript and Rust, the company said.",
            // "The article" reporting on a claim is not the summarizer describing its input.
            "The article provides no factual basis for the senator's claim, fact-checkers say.",
            "This article consists entirely of a cookie policy debate in the EU parliament.",
            "The provided source text has no substantive rebuttal to the claim, critics said.",
        ] {
            assert!(!summary_admits_no_content(summary), "should keep: {summary}");
        }
    }

    #[test]
    fn the_opening_is_cut_on_a_char_boundary() {
        // 399 ASCII chars then multi-byte text: a byte-index cut would panic.
        let summary = format!("{}{}", "a".repeat(399), "\u{e8}\u{e8}\u{e8} cookie");
        assert!(!summary_admits_no_content(&summary));
        assert_eq!(classify("", ""), Verdict::Keep);
    }
}
