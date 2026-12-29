//! Headlines that judge the story instead of telling it.
//!
//! Seen in about 130 cards between August and December 2026: "No Relevance to Tech
//! Founder Briefing" over a shooting in Miami (story 114569), "Irrelevant Crime
//! Report" over an assault (107946), "Fatal Pedestrian Accident in Corciano; No Tech
//! or AI Relevance" (107945). The prompt describes the reader, so the model answers
//! "does this matter to them?" where the news belongs. `client::summarize_twice` asks
//! once more when [`found`] finds such a verdict, and [`mend`] makes sure that none is
//! stored: it cuts the headline before the verdict, or takes the outlet's own title
//! when nothing that tells the news comes before it.
//!
//! Only the headline is checked. A headline is read in parts (split at `;`, `:`,
//! dashes and ", no…"), so that "No Injuries Reported" or "Maintain Political
//! Relevance" stay what they are: news.

use super::SummarizedStory;
use regex::Regex;
use std::sync::LazyLock;

/// The reader's fields, as the verdicts name them.
const FIELD: &str = r"(?:ai|tech|technology|e-?com(?:merce)?|founders?|innovation)";
/// Up to a few words between two parts of a pattern ("AI/E-commerce", "Tech, AI, or").
const WORDS: &str = r"(?:[\w/,&'’.-]+ ){0,5}";
const NONE: &str = r"(?:no|not|low|limited|minimal|little|zero)";

fn patterns(list: &[&str]) -> Vec<Regex> {
    list.iter()
        .filter_map(|p| {
            let p = p
                .replace("FIELD", FIELD)
                .replace("WORDS", WORDS)
                .replace("NONE", NONE);
            Regex::new(&format!("(?i){p}")).ok()
        })
        .collect()
}

/// Verdicts whatever the story is about, unless the outlet's title has such a word
/// itself ([`IN_TITLE`]).
static VERDICT: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    patterns(&[
        r"^irrelevant\b",
        r"^out of scope\b",
        r"^NONE WORDSrelevance\b",
        r"^(?:no|not) (?:\w+ )?relevant (?:(?:to|for)\b|(?:[\w/-]+ ){0,3}(?:intelligence|intel|content|information|news|data|signals?)\b)",
        r"\b(?:irrelevant|unrelated|no relevance|no signal) (?:to|for) WORDS(?:[\w-]+/)?FIELD\b",
        // Nothing in the source: "No Viable Intelligence Extracted from Provided Source Data".
        r"^no (?:actionable|viable|substantive|verifiable) (?:[\w/-]+ ){0,3}(?:intelligence|intel|content|information|news|data|details)\b",
        r"^no specific (?:data|information|details) (?:available|provided)\b",
        r"^no .*\b(?:in|from) (?:the )?(?:provided )?source(?: (?:data|article|text|material))?$",
        r"^insufficient (?:information|data|details|content)\b",
    ])
});

/// Verdicts about a field that is not the story's own. "No AI Impact on Jobs" is news
/// when the outlet writes about AI, so these count only when its title does not
/// ([`FIELD_IN_TITLE`]).
static OUTSIDE_THE_FIELD: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    patterns(&[
        r"^NONE WORDS(?:[\w-]+/)?FIELD(?:/[\w-]+)?,? WORDS(?:signals?|impact|implications?|connection|intelligence|details|developments)\b",
        r"^NONE (?:[\w-]+ ){0,2}(?:signal|impact|implications?|connection) (?:on|for|to|in|with) WORDS(?:[\w-]+/)?FIELD\b",
        r"\b(?:does|do) not (?:directly )?(?:impact|affect) (?:[\w-]+/)?FIELD\b",
        r"\blacks? (?:[\w-]+ ){0,2}FIELD (?:relevance|data|intelligence)\b",
    ])
});

/// A title with one of these words may be what the headline repeats.
static IN_TITLE: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    patterns(&[
        r"\b(?:ir)?relevan\w+|\b(?:ir)?rilevan\w+|\b(?:intelligence|intel|insufficient\w*|insufficient[ei]|signals?|segnal[ei])\b",
    ])
});

static FIELD_IN_TITLE: LazyLock<Vec<Regex>> =
    LazyLock::new(|| patterns(&[r"\b(?:FIELD|openai|xai|ia|tecnologi\w+|artificial intelligence|intelligenza artificiale)\b"]));

/// Where a headline's parts begin.
static PART_ENDS: LazyLock<Vec<Regex>> =
    LazyLock::new(|| patterns(&[r"[;:]\s+|\s+[-–—]\s+|,\s+(?:not?|irrelevant)\s"]));

/// The byte where the first part with a verdict starts.
fn verdict_start(story: &SummarizedStory) -> Option<usize> {
    // A non-breaking hyphen (3 bytes) must not move the offsets, so parts are cut
    // from the headline as it is and only the matching sees a plain one.
    let headline = story.headline.as_str();
    let title = &story.article.title;
    let has = |list: &[Regex], text: &str| list.iter().any(|p| p.is_match(text));
    let named = has(&IN_TITLE, title);
    let own_field = has(&FIELD_IN_TITLE, title);

    let mut starts = vec![0];
    for ends in PART_ENDS.iter() {
        for m in ends.find_iter(headline) {
            // After a comma the part begins with the "no" that was matched.
            let skip = if m.as_str().starts_with(',') {
                1 + m.as_str()[1..].len() - m.as_str()[1..].trim_start().len()
            } else {
                m.len()
            };
            starts.push(m.start() + skip);
        }
    }
    starts.iter().enumerate().find_map(|(i, &start)| {
        let end = starts.get(i + 1).copied().unwrap_or(headline.len());
        let part = headline[start..end]
            .trim_matches(|c: char| c.is_whitespace() || ";:,.-–—".contains(c))
            .replace('\u{2011}', "-");
        let judged = (!named && has(&VERDICT, &part)) || (!own_field && has(&OUTSIDE_THE_FIELD, &part));
        judged.then_some(start)
    })
}

/// The verdict in the story's headline, from where it starts.
pub(super) fn found(story: &SummarizedStory) -> Option<&str> {
    verdict_start(story).map(|start| story.headline[start..].trim())
}

/// Added to the request when asking again.
pub(super) fn ask_again_note(verdict: &str) -> String {
    format!(
        "\n\nThe headline of a previous answer judged the story instead of telling it: '{verdict}'. Write a headline that says what happened, to whom and where, as the outlet would, and a summary that reports the event. Do not say in either whether it is relevant to the reader, to tech or to AI. If the source has little beyond its title, the headline says only what that title says, and the summary may say in a sentence that the outlet gives no more; never fill the gap. If the story does not touch the reader's work, say so in one sentence of why_it_matters."
    )
}

/// Fewer words than this before a verdict are a label ("Italian Legal News"), not news.
const MIN_WORDS: usize = 4;

/// Takes a verdict that is still there out of the headline.
pub(super) fn mend(mut story: SummarizedStory) -> SummarizedStory {
    let Some(start) = verdict_start(&story) else {
        return story;
    };
    let before = story.headline[..start]
        .trim_end_matches(|c: char| c.is_whitespace() || ";:,-–—".contains(c))
        .to_string();
    let title = story.article.title.trim();
    if before.split_whitespace().count() >= MIN_WORDS {
        story.headline = before;
    } else if !title.is_empty() {
        story.headline = title.to_string();
    }
    story
}

#[cfg(test)]
mod tests {
    use super::*;

    fn story(title: &str, headline: &str) -> SummarizedStory {
        serde_json::from_value(serde_json::json!({
            "article": {"title": title, "url": "u", "source_name": "ANSA", "source_url": "s", "published_at": null,
                "content_snippet": "", "sector": "italy", "feed_id": "f", "language": "it"},
            "headline": headline, "summary": "", "key_facts": [], "why_it_matters": "", "what_to_watch": "",
            "importance_score": 5, "sentiment": null, "novelty": null, "event_type": null,
        }))
        .expect("story")
    }

    #[test]
    fn every_pattern_compiles() {
        assert_eq!(
            (VERDICT.len(), OUTSIDE_THE_FIELD.len(), IN_TITLE.len(), FIELD_IN_TITLE.len(), PART_ENDS.len()),
            (9, 4, 1, 1, 1)
        );
    }

    #[test]
    fn a_verdict_after_the_news_is_cut_off() {
        for (headline, kept) in [
            ("Fatal Pedestrian Accident in Corciano; No Tech or AI Relevance", "Fatal Pedestrian Accident in Corciano"),
            ("Tragic Accident in Italy: No Relevance to Tech or AI Sector", "Tragic Accident in Italy"),
            ("Italy Announces €2.5B Bill Relief; No Direct AI/Tech Impact", "Italy Announces €2.5B Bill Relief"),
            ("Eni Stock Rises on Junín-5 Restart; No Direct AI/E-com Impact", "Eni Stock Rises on Junín-5 Restart"),
            ("G20 Summit Disrupts Miami; No Direct AI/Tech Implications", "G20 Summit Disrupts Miami"),
            ("ICE Arrests at Seattle Airport Delay Flight; No Direct Impact on Miami Tech Sector", "ICE Arrests at Seattle Airport Delay Flight"),
            ("French Labor Strikes Draw 800k Protesters; Irrelevant to Tech Founder", "French Labor Strikes Draw 800k Protesters"),
            ("Vannacci Defends March on Rome Anniversary; Low Signal for Tech Founder", "Vannacci Defends March on Rome Anniversary"),
            ("Donalds Outlines Economic Agenda; Limited Tech Sector Relevance", "Donalds Outlines Economic Agenda"),
            ("Fatal Accident in Veneto Highlights Safety Risks, Not Tech Relevance", "Fatal Accident in Veneto Highlights Safety Risks"),
            ("Eden Art Week 2026 Announced: Artsy – No Tech or AI Details Provided", "Eden Art Week 2026 Announced: Artsy"),
            ("Anti‑Violence Vow in Città Alta; No Direct Tech Relevance", "Anti‑Violence Vow in Città Alta"),
        ] {
            assert_eq!(mend(story("Notizia del giorno", headline)).headline, kept, "{headline}");
        }
    }

    #[test]
    fn a_headline_that_is_only_a_verdict_gives_way_to_the_outlets_title() {
        for headline in [
            "No Relevance to Tech Founder Briefing",
            "Irrelevant Crime Report",
            "Irrelevant: Italian juvenile crime report has no signal for AI/tech founder",
            "No Tech Relevance: Italian Street Violence Report",
            "No Tech Signal in Weather Report",
            "Irrelevant Crime Report: No Tech, AI, or Market Impact",
            "Italian Legal News: No Direct Relevance to AI/Tech Sector",
            "Out of scope: Crime reporting unrelated to tech, AI, or innovation",
            "Historical Site Fire Irrelevant to Tech Sector",
            "No Actionable Intelligence: Serie A Lineup Data Lacks Tech Relevance",
            "No Relevant Tech Intelligence: Local News Item",
            "No Viable Intelligence Extracted from Provided Source Data",
            "No substantive content available",
            "No Significant Tech or AI Industry Developments Detected in Source",
        ] {
            let title = "Rissa in corso Como, un ragazzo è grave";
            assert_eq!(mend(story(title, headline)).headline, title, "{headline}");
        }
        // Without a title the headline is all there is.
        assert_eq!(mend(story(" ", "Irrelevant Crime Report")).headline, "Irrelevant Crime Report");
    }

    #[test]
    fn news_is_not_a_verdict() {
        for headline in [
            "Stack Overflow Defends Relevance Amid AI Shift: 64% Visit Less for Simple Queries",
            "California Governor Newsom Uses AI Narrative to Maintain Political Relevance",
            "DeepMind Unveils AlphaGenome 2, Doubling Disease‑Relevant Gene Change Detection",
            "Gip Milano Rejects Siher Freeze, No Impact on Ministry’s Anti‑Violence Commitment",
            "Fatal Shooting of Uber Driver in Fort Lauderdale; Unrelated Miami Crash Reported",
            "Language Models Encode Trait Meanings in Unrelated Data",
            "LibreOffice Declares ‘No AI’ as Core Feature to Protect User Privacy",
            "Barachini (FI) Calls for No AI in Electoral Campaign",
            "No Kings Rallies Sweep the U.S. to Push Early Voting",
            "Miami nail salon damaged after vehicle crashes through entrance; no injuries reported",
            "Apollo Economist Claims AI Delivers Zero Financial Payoff to Non-Tech Corporations",
            "Italy’s 500‑Million Health Budget Seen as Insufficient, Calls for Voucher Solution",
            "G20 Summit Closes Amid Geopolitical Tensions; No Major Tech Policy Announcements",
            "Air Force Cloud Breach: Hackers Penetrated System, No Mission‑Critical Impact",
            "Todoist Data Breach: 6% of Users Affected via Source Code Compromise",
            "Backblaze Clarifies Privacy Policy: No Sale of Backup Files to Advertisers",
            "No Signal From Missing Plane, Coast Guard Says",
            "Microsoft Patches Zero-Day; No Technical Details Released",
            "",
        ] {
            assert_eq!(found(&story("Notizia del giorno", headline)), None, "{headline}");
        }
    }

    #[test]
    fn the_outlets_own_words_are_not_a_verdict() {
        assert!(found(&story("La Cassazione: prova irrilevante", "Irrelevant Evidence, Court Rules")).is_none());
        assert!(found(&story("AI is not taking jobs yet", "Yale Study Finds Jobs Steady; No AI Impact So Far")).is_none());
        assert!(found(&story("OpenAI keeps quiet on Astra", "Astra Launch Delayed; No AI Details Given")).is_none());
        assert!(found(&story("Donna accoltellata in casa", "Woman Stabbed at Home; No AI Impact")).is_some());
    }
}
