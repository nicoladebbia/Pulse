//! Summaries that call their own news made up, because the model does not know it.
//!
//! Seen in story 120981 (2026-12-29): "Fictional US Strike on Cuba" over a WSVN
//! report on an event that ten other cards of the same briefing gave as real. A
//! model knows nothing after its training, so new events, office holders and
//! versions look wrong to it: it calls the report fabricated, checks it against
//! "current public records", or takes a right name for a typo ("iOS 18.4 (referenced
//! as iOS 27.4 in source text, likely a typo)"). `client::summarize_twice` asks once
//! more when [`doubts`] finds one, quoting it.
//!
//! Only a verdict on the source or its event counts. "No official announcement has
//! been made" and "hypothetical" are usually true reporting and are not looked for.

use super::SummarizedStory;
use regex::Regex;
use std::sync::LazyLock;

fn patterns(list: &[&str]) -> Vec<Regex> {
    list.iter()
        .filter_map(|p| Regex::new(&format!("(?i){p}")).ok())
        .collect()
}

/// The news is called made up. News about fakes says the same of something else, so
/// these count only when the source has no such word itself ([`ABOUT_FAKES`]).
static MADE_UP: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    patterns(&[
        r"\b(?:this|the|provided|source|input) (?:\w+ ){0,2}(?:report|story|article|text|source|snippet|headline|content|narrative|scenario|event|claim|premise|statement|post|input)s? (?:[\w-]+ ){0,3}(?:is|are|be|represents?|describes?|contains?) (?:[\w-]+ ){0,4}(?:fictional|fictitious|fabricated|satirical|satire|hallucinat\w+|misinformation|factually (?:incorrect|inaccurate|false)|erroneous|entirely untrue)\b",
        r"\b(?:content|story|report|article|text|event|narrative|this) as (?:likely |probably |possibly |potentially )?(?:fabricated|fictional|fictitious|satirical|a hallucination|misinformation)\b",
        r"\bthese (?:claims|reports|events) are (?:entirely |completely |likely )?(?:untrue|false|fabricated|fictional)\b",
        r"\bth(?:is|e) (?:claim|report|statement|post|story) appears to be (?:\w+ )?(?:false|incorrect|untrue|a misunderstanding)\b",
        r"\bthe source (?:[\w.'-]+ ){0,4}did not publish\b",
    ])
});

/// The headline opens with the verdict: "Fictional US Strike on Cuba".
static MADE_UP_HEADLINE: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    patterns(&[r"^\W*(?:fictional|fictitious|fabricated|hypothetical|hallucinated)\b"])
});

/// The news is checked against what the model remembers, or corrected from it.
static FROM_MEMORY: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    patterns(&[
        r"\bas of (?:the |my )?current (?:public |available |industry |verified )*(?:knowledge|records|timelines?|information|training)\b",
        r"\bmy (?:knowledge|training)\b",
        r"\b(?:not|never) (?:\w+ )?(?:occurred|happened|exist|existed) in reality\b",
        r"\bgiven current timelines\b",
        r"\bremains? the (?:active|current)(?: and \w+)? (?:ceo|president|prime minister|chair\w*|leader|head)\b[^.]{0,60}\b(?:no|not|never)\b",
        // "Keir Starmer (referred to as Burnham in the source text)"
        r"\((?:referred to|referenced|noted|named|listed)\b[^)]{0,80}\b(?:source|snippet)\b",
        r"\bcontradicts? (?:established|current public|public) (?:\w+ ){0,2}(?:records?|realit(?:y|ies)|facts?)\b",
        r"\bdirect contradiction (?:to|with) (?:\w+ ){0,2}(?:public records|available information|established facts)\b",
        r"\bas of the date of this (?:report|article), there (?:is|are) no\b",
        r"\b(?:do|does|did) not (?:currently |yet |actually )?exist in the (?:public market|real world|public domain)\b",
        r"\b(?:indicat|suggest)\w+ (?:that )?(?:this is )?(?:a|an) (?:[\w-]+ or )?(?:hypothetical|future-dated|speculative|fictional)(?: or [\w-]+)? (?:scenario|context|event)\b",
        r"\b(?:likely|probably|possibly|potentially|apparently) (?:an? )?(?:\w+ or )?(?:typo|misprint|transcription error|error) (?:for|in (?:the )?(?:source|snippet|original))\b",
    ])
});

/// Words of a source that is itself about something false, in English and Italian.
static ABOUT_FAKES: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    patterns(&[
        r"\b(?:fak(?:e|es|ed|ing)|false|falsely|hoax\w*|fabricat\w+|fiction\w*|fictitious|satir\w+|parod\w+|hallucinat\w+|misinformation|disinformation|debunk\w*|untrue|baseless|unfounded|made-up|scam(?:s|med|mers?|ming)?)\b",
        r"\b(?:fals[oaie]|falsit\w+|bufal[ae]|invenzion[ei]|inventat[oaie]|infondat[oaie]|smenti\w+|satiric\w+|disinformazione)\b",
    ])
});

/// The match with a few words before it, for the note and the log.
fn quote(text: &str, start: usize, end: usize) -> String {
    let from = match text[..start].char_indices().rev().nth(40) {
        Some((i, _)) => text[i..start]
            .find(' ')
            .map_or(start, |space| i + space + 1),
        None => 0,
    };
    text[from..end]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Where the story's text calls its own source or event false, one quote a field:
/// "'this content as likely fabricated' in the summary".
pub(super) fn doubts(story: &SummarizedStory) -> Vec<String> {
    let article = &story.article;
    let has_fakes = |text: &str| ABOUT_FAKES.iter().any(|p| p.is_match(text));
    // A long article often quotes one "false"; only a title about a fake explains a
    // headline that opens with "Fictional".
    let fake_title = has_fakes(&article.title);
    let about_fakes = fake_title || has_fakes(&article.content_snippet);
    let facts = story.key_facts.join("\n");
    [
        ("headline", &story.headline),
        ("summary", &story.summary),
        ("key_facts", &facts),
        ("why_it_matters", &story.why_it_matters),
        ("what_to_watch", &story.what_to_watch),
    ]
    .into_iter()
    .filter_map(|(field, text)| {
        let found = MADE_UP_HEADLINE
            .iter()
            .filter(|_| field == "headline" && !fake_title)
            .chain(MADE_UP.iter().filter(|_| !about_fakes))
            .chain(FROM_MEMORY.iter())
            .find_map(|p| p.find(text))?;
        Some(format!(
            "'{}' in the {field}",
            quote(text, found.start(), found.end())
        ))
    })
    .collect()
}

/// Added to the request when asking again.
pub(super) fn ask_again_note(doubts: &[String]) -> String {
    format!(
        "\n\nA previous answer doubted the source or corrected it from memory: {}. That judgement came from training data older than this article, not from the article. Report what the source reports, as news from that outlet, with its names, titles and version numbers exactly as written, and rate it as real news. Do not discuss whether it is true, unless the text above itself says that something is false or disputed; then report who says so.",
        doubts.join("; ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn story(source: &str, headline: &str, summary: &str) -> SummarizedStory {
        serde_json::from_value(serde_json::json!({
            "article": {"title": source, "url": "u", "source_name": "WSVN Miami", "source_url": "s", "published_at": null,
                "content_snippet": "", "sector": "miami", "feed_id": "f", "language": "en"},
            "headline": headline, "summary": summary, "key_facts": [], "why_it_matters": "", "what_to_watch": "",
            "importance_score": 5, "sentiment": null, "novelty": null, "event_type": null,
        }))
        .expect("story")
    }

    fn doubted(source: &str, summary: &str) -> bool {
        !doubts(&story(source, "", summary)).is_empty()
    }

    #[test]
    fn every_pattern_compiles() {
        assert_eq!(
            (
                MADE_UP.len(),
                MADE_UP_HEADLINE.len(),
                FROM_MEMORY.len(),
                ABOUT_FAKES.len()
            ),
            (5, 1, 12, 2)
        );
    }

    #[test]
    fn the_cuba_card_is_found_in_headline_and_summary() {
        let found = doubts(&story(
            "World leaders condemn unprovoked attack by US on Cuban naval shipyard",
            "Fictional US Strike on Cuba: Geopolitical Shockwave Analysis",
            "As an intelligence analyst, it is critical to identify this content as likely fabricated or satirical rather than factual news.",
        ));
        assert_eq!(
            found,
            [
                "'Fictional' in the headline",
                "'it is critical to identify this content as likely fabricated' in the summary",
            ]
        );
    }

    #[test]
    fn verdicts_seen_in_past_briefings_are_found() {
        for summary in [
            "This report is factually incorrect and represents misinformation.",
            "This report is entirely fabricated. Jensen Huang remains the active CEO.",
            "As of current public records, OpenAI has not released a model with this designation.",
            "It has not confirmed any MacBook with a touchscreen as of current public records.",
            "The scenario appears to be fictional or based on unverified rumors.",
            "The headline describes a scenario that has not occurred in reality.",
            "This narrative contradicts established diplomatic realities.",
            "Apple has released iOS 18.4 (referenced as iOS 27.4 in source text, likely a typo for iOS 18.4).",
            "Prime Minister Keir Starmer (referred to as Burnham in the snippet, likely a typo for Starmer) spoke.",
            "Prime Minister Keir Starmer (referred to in the source as Burnham) spoke.",
            "Apple has released iOS 18.4 (referenced in source as iOS 27.4).",
            "The post appears to be a speculative or erroneous assertion.",
            "This claim stands in direct contradiction to all available information.",
            "As of the date of this report, there are no official announcements from Nvidia.",
            "This claim contradicts public records.",
            "The source WSVN Miami did not publish this factual report.",
            "This claim contradicts current public records.",
            "This claim appears to be false or a misunderstanding of current events.",
            "Francesco Schipinato (referred to as Scarpinato, likely a transcription error for Schipinato) spoke.",
            "These models do not currently exist in the public market.",
        ] {
            assert!(doubted("Nvidia names a new chief", summary), "{summary}");
        }
    }

    #[test]
    fn ordinary_reporting_is_not_a_doubt() {
        for summary in [
            "No official announcement has been made by either party.",
            "Authorities have not yet released the name of the driver.",
            "The Pentagon declined to speculate on hypothetical future operations.",
            "The alleged harm was merely hypothetical.",
            "Pakistan dismissed the claim as baseless.",
            "Agents hit infinite loops or hallucinated conclusions.",
            "The party mirrored the fictional Vice City.",
            "The forecast is accurate as of the current date and time.",
            "The tool fixes minor typos.",
            "The chips are fabricated in Taiwan.",
            "No arrest record is available as of the latest records.",
            "Inspectors look for houses that exist in reality but on no map.",
            "The story shows how language models can be misused to produce fabricated citations.",
            "The unit (referred to as Team Red) cited a source in the ministry.",
            "The new attack vectors do not exist in traditional models.",
        ] {
            assert!(!doubted("News of the day", summary), "{summary}");
        }
    }

    #[test]
    fn a_source_about_a_fake_may_be_summarized_as_one() {
        let summary = "The story is fabricated, his lawyers say.";
        assert!(doubted("Legali Sempio sul buono postale", summary));
        assert!(!doubted(
            "Legali Sempio, buono postale gravissima fake news",
            summary
        ));
        assert!(!doubted("La notizia è infondata, dicono i legali", summary));
        // One "false" inside a real report does not excuse a "Fictional" headline.
        let mut strike = story("Trump annuncia raid a Cuba", "Fictional US Strike on Cuba", "The US struck Cuba.");
        strike.article.content_snippet = "L'Avana definisce falso il pretesto.".into();
        assert_eq!(doubts(&strike), ["'Fictional' in the headline"]);
        assert!(doubted("Lo scambio di prigionieri, made up of ten men", summary));
        // Checking against memory is never reporting.
        assert!(doubted(
            "Fake fixes push malware",
            "As of current public records, no such model exists."
        ));
    }
}
