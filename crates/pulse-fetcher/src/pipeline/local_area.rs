//! Keeps out-of-area filler out of the Miami section (Phase 4.4 of the daily run).
//!
//! The curation prompt asks for 30 Miami stories, and on a thin local day the model
//! fills the list with whatever the Miami feeds carried: a Minneapolis murder charge
//! from CNBC, a UK memo leak, nationwide wire copy (briefing 738, 2026-12-15). Those
//! cards also get the lowest relevance scores of the section.
//!
//! A Miami card is dropped only when BOTH hold:
//!  - analyze scored it `MAX_DROPPED_RELEVANCE` or lower (a card it did not score stays);
//!  - its headline, original title, summary and key facts name no place of the area
//!    (`AREA_TERMS`: South Florida places, Florida, and the Cuban and Haitian news a
//!    Miami reader follows).
//!
//! So a low-scored local story (a Miami-Dade beef heist) stays, and an out-of-area story
//! the model rated highly stays too. The section is simply shorter that day; nothing is
//! topped up in its place.

use crate::claude::{AnalysisResult, Connection, RelevanceScore, SummarizedStory, TrendDetection};
use std::collections::{HashMap, HashSet};

/// Highest relevance (1-10) at which an out-of-area Miami card is left out.
pub const MAX_DROPPED_RELEVANCE: i32 = 3;

/// Words or phrases that tie a story to the Miami area. Matched as whole words on
/// lowercased text with punctuation turned into spaces ("Miami‑Dade" -> "miami dade").
const AREA_TERMS: &[&str] = &[
    "miami",
    "dade",
    "broward",
    "palm beach",
    "fort lauderdale",
    "ft lauderdale",
    "lauderdale",
    "doral",
    "hialeah",
    "coral gables",
    "coconut grove",
    "brickell",
    "wynwood",
    "little havana",
    "little haiti",
    "kendall",
    "homestead",
    "key biscayne",
    "biscayne",
    "aventura",
    "sunny isles",
    "bal harbour",
    "surfside",
    "north bay village",
    "opa locka",
    "miami gardens",
    "miami lakes",
    "pembroke pines",
    "miramar",
    "hollywood fl",
    "weston",
    "davie",
    "boca raton",
    "delray",
    "florida keys",
    "key west",
    "key largo",
    "islamorada",
    "everglades",
    "mar a lago",
    "south florida",
    "florida",
    "fla",
    "floridian",
    "floridians",
    "tallahassee",
    "desantis",
    "cuba",
    "cuban",
    "cubans",
    "havana",
    "haiti",
    "haitian",
    "haitians",
];

/// `text` lowercased, every run of non-alphanumeric characters turned into one space,
/// padded with a space on each side so `" term "` finds whole words.
fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push(' ');
    let mut last_space = true;
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    if !last_space {
        out.push(' ');
    }
    out
}

/// Whether any of the story's own text names a place of the Miami area.
pub fn names_the_area(story: &SummarizedStory) -> bool {
    let mut text = String::new();
    for part in [
        story.headline.as_str(),
        story.article.title.as_str(),
        story.summary.as_str(),
    ] {
        text.push_str(part);
        text.push('\n');
    }
    for fact in &story.key_facts {
        text.push_str(fact);
        text.push('\n');
    }
    let text = normalize(&text);
    AREA_TERMS
        .iter()
        .any(|term| text.contains(&format!(" {term} ")))
}

/// The curated list without the Miami cards that are both out of area and scored
/// `MAX_DROPPED_RELEVANCE` or lower, with relevance, connections and trends moved to
/// the stories' new positions. Returns the dropped stories too, for the log.
pub fn drop_out_of_area(analysis: AnalysisResult) -> (AnalysisResult, Vec<SummarizedStory>) {
    let AnalysisResult {
        curated_stories: stories,
        connections,
        relevance_scores,
        trends,
    } = analysis;
    let n = stories.len();

    // The last score given for a position wins, as `write_to_db` applies them.
    let mut relevance: HashMap<usize, i32> = HashMap::new();
    for r in &relevance_scores {
        if r.story_idx < n {
            relevance.insert(r.story_idx, r.relevance);
        }
    }

    let drop: HashSet<usize> = stories
        .iter()
        .enumerate()
        .filter(|(i, s)| {
            s.article.sector == "miami"
                && relevance
                    .get(i)
                    .is_some_and(|&r| r <= MAX_DROPPED_RELEVANCE)
                && !names_the_area(s)
        })
        .map(|(i, _)| i)
        .collect();

    if drop.is_empty() {
        return (
            AnalysisResult {
                curated_stories: stories,
                connections,
                relevance_scores,
                trends,
            },
            Vec::new(),
        );
    }

    let mut new_pos: Vec<Option<usize>> = vec![None; n];
    let mut next = 0usize;
    for (i, slot) in new_pos.iter_mut().enumerate() {
        if !drop.contains(&i) {
            *slot = Some(next);
            next += 1;
        }
    }
    let to_new = |old: usize| -> Option<usize> { new_pos.get(old).copied().flatten() };

    let mut kept = Vec::with_capacity(next);
    let mut dropped = Vec::with_capacity(drop.len());
    for (i, story) in stories.into_iter().enumerate() {
        if drop.contains(&i) {
            dropped.push(story);
        } else {
            kept.push(story);
        }
    }

    let relevance_scores: Vec<RelevanceScore> = relevance_scores
        .into_iter()
        .filter_map(|r| {
            to_new(r.story_idx).map(|pos| RelevanceScore {
                story_idx: pos,
                ..r
            })
        })
        .collect();
    let connections: Vec<Connection> = connections
        .into_iter()
        .filter_map(|c| {
            let a = to_new(c.story_idx_a)?;
            let b = to_new(c.story_idx_b)?;
            Some(Connection {
                story_idx_a: a,
                story_idx_b: b,
                ..c
            })
        })
        .collect();
    let trends: Vec<TrendDetection> = trends
        .into_iter()
        .map(|t| TrendDetection {
            story_indices: t.story_indices.into_iter().filter_map(to_new).collect(),
            ..t
        })
        .collect();

    (
        AnalysisResult {
            curated_stories: kept,
            connections,
            relevance_scores,
            trends,
        },
        dropped,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::RawArticle;

    fn story(sector: &str, headline: &str, summary: &str) -> SummarizedStory {
        SummarizedStory {
            article: RawArticle {
                title: headline.to_string(),
                url: format!("https://example.com/{}", headline.replace(' ', "-")),
                source_name: "Example".into(),
                source_url: String::new(),
                published_at: None,
                content_snippet: String::new(),
                sector: sector.into(),
                feed_id: "test".into(),
                language: "en".into(),
                source_type: "news".into(),
                financial_metadata: None,
            },
            headline: headline.into(),
            summary: summary.into(),
            key_facts: Vec::new(),
            why_it_matters: String::new(),
            what_to_watch: String::new(),
            importance_score: 5,
            sentiment: None,
            novelty: None,
            event_type: None,
        }
    }

    fn rel(idx: usize, relevance: i32) -> RelevanceScore {
        RelevanceScore {
            story_idx: idx,
            relevance,
            reason: format!("r{idx}"),
        }
    }

    #[test]
    fn area_places_are_found_as_whole_words_through_odd_hyphens() {
        // A non-breaking hyphen, as the model writes "Miami‑Dade".
        assert!(names_the_area(&story(
            "miami",
            "Beef heist in Miami\u{2011}Dade",
            ""
        )));
        assert!(names_the_area(&story(
            "miami",
            "Pembroke Pines complex sells for $107M",
            ""
        )));
        assert!(names_the_area(&story(
            "miami",
            "Crash on Florida's Turnpike",
            ""
        )));
        assert!(names_the_area(&story(
            "miami",
            "Troops head to Guantanamo",
            "Pressure on Cuba grows."
        )));
        assert!(!names_the_area(&story(
            "miami",
            "Border Patrol agent charged with murder in Minneapolis",
            "A 28-year-old Minneapolis resident was shot downtown."
        )));
        // "Miamisburg" (Ohio) is not Miami, and "flamingo" is not "fla".
        assert!(!names_the_area(&story(
            "miami",
            "Miamisburg council meets",
            "A flamingo show."
        )));
    }

    #[test]
    fn a_place_in_the_key_facts_keeps_the_story_in_area() {
        let mut s = story(
            "miami",
            "Amazon expands 30-minute delivery",
            "300 cities in 18 states.",
        );
        assert!(!names_the_area(&s));
        s.key_facts = vec!["Miami is one of the new cities.".into()];
        assert!(names_the_area(&s));
    }

    #[test]
    fn only_low_scored_out_of_area_miami_cards_are_dropped() {
        let analysis = AnalysisResult {
            curated_stories: vec![
                story("ai", "Model launch in San Francisco", ""), // 0: other sector, low
                story("miami", "Minneapolis murder charge", ""),  // 1: out of area, 3 -> drop
                story("miami", "Doral summit ends", ""),          // 2: in area, 2 -> keep
                story("miami", "UK memo leak", ""),               // 3: out of area, 4 -> keep
                story("miami", "Ohio train derailment", ""), // 4: out of area, unscored -> keep
                story("miami", "Chicago fire", ""),          // 5: out of area, 1 -> drop
                story("italy", "Roma derby", ""),            // 6
            ],
            connections: vec![
                Connection {
                    story_idx_a: 0,
                    story_idx_b: 2,
                    connection: "c02".into(),
                    insight: String::new(),
                },
                Connection {
                    story_idx_a: 1,
                    story_idx_b: 6,
                    connection: "c16".into(),
                    insight: String::new(),
                },
                Connection {
                    story_idx_a: 3,
                    story_idx_b: 6,
                    connection: "c36".into(),
                    insight: String::new(),
                },
            ],
            relevance_scores: vec![
                rel(0, 1),
                rel(1, 3),
                rel(2, 2),
                rel(3, 4),
                rel(5, 1),
                rel(6, 9),
            ],
            trends: vec![TrendDetection {
                trend: "t".into(),
                story_indices: vec![1, 3, 5, 6],
                trajectory: "growing".into(),
            }],
        };

        let (a, dropped) = drop_out_of_area(analysis);
        let heads: Vec<&str> = a
            .curated_stories
            .iter()
            .map(|s| s.headline.as_str())
            .collect();
        assert_eq!(
            heads,
            [
                "Model launch in San Francisco",
                "Doral summit ends",
                "UK memo leak",
                "Ohio train derailment",
                "Roma derby"
            ]
        );
        let gone: Vec<&str> = dropped.iter().map(|s| s.headline.as_str()).collect();
        assert_eq!(gone, ["Minneapolis murder charge", "Chicago fire"]);

        // Every score follows its story to the new position.
        let scores: Vec<(usize, i32, &str)> = a
            .relevance_scores
            .iter()
            .map(|r| (r.story_idx, r.relevance, r.reason.as_str()))
            .collect();
        assert_eq!(
            scores,
            [(0, 1, "r0"), (1, 2, "r2"), (2, 4, "r3"), (4, 9, "r6")]
        );

        // A connection to a dropped story goes; the others point at the new positions.
        let conns: Vec<(usize, usize, &str)> = a
            .connections
            .iter()
            .map(|c| (c.story_idx_a, c.story_idx_b, c.connection.as_str()))
            .collect();
        assert_eq!(conns, [(0, 1, "c02"), (2, 4, "c36")]);

        assert_eq!(a.trends[0].story_indices, [2, 4]);
    }

    #[test]
    fn nothing_to_drop_leaves_the_analysis_as_it_was() {
        let analysis = AnalysisResult {
            curated_stories: vec![story("miami", "Miami Beach hotel boom", "")],
            connections: Vec::new(),
            relevance_scores: vec![rel(0, 1)],
            trends: Vec::new(),
        };
        let (a, dropped) = drop_out_of_area(analysis);
        assert!(dropped.is_empty());
        assert_eq!(a.curated_stories.len(), 1);
        assert_eq!(a.relevance_scores[0].story_idx, 0);
    }
}
