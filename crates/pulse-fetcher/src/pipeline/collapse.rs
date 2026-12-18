//! Folds repeated stories of the daily briefing into one before it is written.
//!
//! The daily `analyze` step can curate one event many times over: the model
//! files the same story under two sectors (so the same article is curated twice,
//! measured 41 times in November 2026), and every outlet's rewrite of a big
//! event arrives as its own story. On 25 Nov 2026 the evening briefing put one
//! satellite approval in 9 of the 15 front-page spots, two of them the same Ars
//! Technica article under the same headline. The daily briefing folds what `analyze`
//! curated; the freedoms briefing folds its summaries before its curator reads
//! them ([`fold_summaries`]), so a section's 10 places go to 10 events.
//!
//! Two stories are one when they are the same article (URL), carry the same AI
//! headline once case and punctuation are ignored (`dedup::title_hash`), or
//! share most of their headline's content words (`dedup::near_same_headline`).
//! The AI writes each copy's headline on its own, so two copies of one event can
//! come out with headlines that share little ("Cyberattack on ASL Savona..." /
//! "Rhysida Ransomware Hits Italian Health Authority..."); their original titles,
//! as the outlet wrote them, are then compared too ([`same_original_title`],
//! and [`short_title_in_longer`] for a short title and a much longer one).
//! The best-ranked copy stays (the app's rank: relevance when analyze scored it,
//! otherwise importance; ties to the earlier one) and the rest become its
//! *twins*: their outlets are written as the kept story's extra sources, and the
//! briefing's links (connections, relevance, trends) are moved onto the kept
//! story.
//!
//! Twins are not thrown away for entity extraction. News momentum and the news
//! tone signal count `entity_mentions` rows, and source diversity (a gate of
//! convergence trades) counts the distinct outlets behind them, so a briefing
//! with fewer stories would quietly change what Pulse trades.
//! [`extraction_plan`] hands extraction the curated list as it was before
//! folding, in the same order; [`extraction_tags`] books each twin's mentions to
//! the story it was folded into, with the twin's own outlet in
//! `entity_mentions.outlet` (migration 050). `signals::folded_mentions_tests`
//! checks that every signal comes out the same as with one row per copy.

use std::collections::{HashMap, HashSet};

use crate::claude::{AnalysisResult, Connection, RelevanceScore, SummarizedStory, TrendDetection};
use crate::sources::RawArticle;

/// Why a story was folded into another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repeat {
    /// The same article (URL) curated twice.
    SameArticle,
    /// A different article whose AI headline is the same.
    SameHeadline,
    /// A different article whose AI headline tells the same story in other words.
    NearSameHeadline,
    /// A different article whose AI headline differs but whose original title,
    /// in the outlet's own language, tells the same story ([`same_original_title`]).
    NearSameOriginalTitle,
    /// A different article whose original title is a short version of the
    /// other's much longer one, in the same language ([`short_title_in_longer`]).
    LongerOriginalTitle,
}

/// The least number of content words two AI headlines must share before their
/// original titles may join them: the model read both as about the same thing.
/// Without it a series of one outlet with one template ("LG Promo Code: 20% Off
/// for December 2026" / "50% Off DoorDash Promo Code | December 2026") folds.
pub const ORIGINAL_TITLE_MIN_SHARED_HEADLINE_WORDS: usize = 2;

/// What [`same_original_title`] reads of one story.
#[derive(Debug, Clone)]
pub struct OriginalTitle {
    language: String,
    words: HashSet<String>,
    numbers: HashSet<String>,
}

impl OriginalTitle {
    pub fn of(article: &RawArticle) -> Self {
        Self {
            language: article.language.trim().to_ascii_lowercase(),
            words: crate::dedup::original_title_words(&article.title, &article.language),
            numbers: crate::dedup::title_numbers(&article.title),
        }
    }
}

/// True when two stories whose AI headlines are not near-same are still one
/// event by their original titles: both titles are in the same language and
/// near-same by [`crate::dedup::near_same_headline`] (half the content words
/// shared, at least 3), the AI headlines share at least
/// [`ORIGINAL_TITLE_MIN_SHARED_HEADLINE_WORDS`] content words, and the titles do
/// not give different figures (each has a number and none is common to both).
///
/// Calibrated on the daily briefings of 1 Nov - 10 Dec 2026 (news stories of one
/// briefing whose AI headlines did not already match, replayed by the ignored
/// `real_briefings` test): about 120 more stories fold, mostly one wire's
/// rewrites of one event (ANSA's "Anziano ucciso durante una/la truffa del falso
/// carabiniere", its Crans Montana survivors twice) and outlets' versions of one
/// event ("OpenAI countersues Apple..."). About one in fifteen are different
/// articles of one templated series that the guards do not catch (coupon pages
/// with the same discount, county election results, two gift guides).
pub fn same_original_title(a: &OriginalTitle, b: &OriginalTitle, headline_a: &HashSet<String>, headline_b: &HashSet<String>) -> bool {
    if a.language.is_empty() || a.language != b.language {
        return false;
    }
    if !crate::dedup::near_same_headline(&a.words, &b.words) {
        return false;
    }
    if headline_a.intersection(headline_b).count() < ORIGINAL_TITLE_MIN_SHARED_HEADLINE_WORDS {
        return false;
    }
    a.numbers.is_empty() || b.numbers.is_empty() || !a.numbers.is_disjoint(&b.numbers)
}

/// The least number of content words a short original title must share with a
/// much longer one for [`short_title_in_longer`]: enough for the place, the
/// organiser and the cause of one event ("corteo", "Usb", "Roma", "carovita").
pub const LONGER_TITLE_MIN_SHARED: usize = 4;
/// The share of the short title's content words that must be in the long one.
pub const LONGER_TITLE_SHORT_SHARE: f64 = 0.5;
/// How much longer (in content words) the long title must be than the short one.
pub const LONGER_TITLE_MIN_RATIO: f64 = 1.5;

/// True when one original title is a short version of a much longer one in the
/// same language: the long title has at least [`LONGER_TITLE_MIN_RATIO`] times
/// the short one's content words, the two share at least
/// [`LONGER_TITLE_MIN_SHARED`] of them and at least [`LONGER_TITLE_SHORT_SHARE`]
/// of the short one's, the AI headlines share at least
/// [`ORIGINAL_TITLE_MIN_SHARED_HEADLINE_WORDS`] content words, and the titles do
/// not give different figures.
///
/// [`same_original_title`] needs half of the *longer* title's words, so a full
/// wire title with the arrests and the injured ("Corteo di studenti e Usb a Roma
/// contro carovita e guerra: scontri con le forze dell'ordine. Due fermati, 8
/// poliziotti feriti") never matched the short one of the same march ("Corteo a
/// Roma: tensione tra manifestanti e agenti. Otto feriti tra le forze
/// dell'ordine"), and the 12 Dec 2026 evening briefing showed the march twice.
///
/// Calibrated on the daily briefings of 1 Nov - 12 Dec 2026 (replayed by the
/// ignored `real_briefings` test): about 125 more stories fold, nearly all one
/// event told at two lengths (the FCC's SpaceX satellites, Jensen Huang's
/// return, Maria Elvira Salazar's recount, Amazon's Ergo model). About one in
/// ten are different stories of one recurring event whose name alone gives
/// four words: on art-week days several Art Basel Miami Beach pieces (the
/// protesters, a sculpture, the water taxis) become one card, and South Florida
/// rain folded into Election Day's polls opening.
pub fn short_title_in_longer(a: &OriginalTitle, b: &OriginalTitle, headline_a: &HashSet<String>, headline_b: &HashSet<String>) -> bool {
    if a.language.is_empty() || a.language != b.language {
        return false;
    }
    let shared = a.words.intersection(&b.words).count();
    if shared < LONGER_TITLE_MIN_SHARED {
        return false;
    }
    let (short, long) = if a.words.len() <= b.words.len() { (a, b) } else { (b, a) };
    if (long.words.len() as f64) < LONGER_TITLE_MIN_RATIO * short.words.len() as f64 {
        return false;
    }
    if (shared as f64) < LONGER_TITLE_SHORT_SHARE * short.words.len() as f64 {
        return false;
    }
    if headline_a.intersection(headline_b).count() < ORIGINAL_TITLE_MIN_SHARED_HEADLINE_WORDS {
        return false;
    }
    a.numbers.is_empty() || b.numbers.is_empty() || !a.numbers.is_disjoint(&b.numbers)
}

/// A story folded into one that stays.
#[derive(Debug, Clone)]
pub struct Twin {
    pub story: SummarizedStory,
    /// Position of the story it was folded into, in the folded `curated_stories`.
    pub kept: usize,
    pub why: Repeat,
}

/// Where each story of the curated list, as analyze returned it, ended up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    /// Still in the briefing, at this position.
    Kept(usize),
    /// Folded; index into `Collapsed::twins`.
    Twin(usize),
}

pub struct Collapsed {
    pub analysis: AnalysisResult,
    pub twins: Vec<Twin>,
    /// The curated list before folding, one entry per story, in its order.
    pub original_order: Vec<Slot>,
}

impl Collapsed {
    pub fn count(&self, why: Repeat) -> usize {
        self.twins.iter().filter(|t| t.why == why).count()
    }
}

/// Folds repeated stories of `analysis.curated_stories` into one each.
pub fn collapse_repeats(analysis: AnalysisResult) -> Collapsed {
    collapse_unless(analysis, |_, _| false)
}

/// [`collapse_repeats`], except that two stories `differ` holds apart are not
/// folded by likeness. The same article or the same AI headline still folds.
fn collapse_unless(analysis: AnalysisResult, differ: impl Fn(&SummarizedStory, &SummarizedStory) -> bool) -> Collapsed {
    let AnalysisResult {
        curated_stories: stories,
        connections,
        relevance_scores,
        trends,
    } = analysis;
    let n = stories.len();

    // Each story's relevance as `write_to_db` would apply it: the last score
    // given for a position wins. A position past the end is the model's invention
    // and is left out, as `write_to_db` would.
    let mut relevance: HashMap<usize, RelevanceScore> = HashMap::new();
    for r in relevance_scores {
        if r.story_idx < n {
            relevance.insert(r.story_idx, r);
        } else {
            tracing::warn!(
                "Relevance score for story {} of {} dropped: no such story",
                r.story_idx,
                n
            );
        }
    }
    let rank = |i: usize| -> i32 {
        relevance
            .get(&i)
            .map(|r| r.relevance)
            .unwrap_or(stories[i].importance_score)
    };

    let url_hashes: Vec<String> = stories
        .iter()
        .map(|s| crate::dedup::url_hash(&s.article.url))
        .collect();
    let title_hashes: Vec<String> = stories
        .iter()
        .map(|s| crate::dedup::title_hash(&s.headline))
        .collect();
    let words: Vec<HashSet<String>> = stories
        .iter()
        .map(|s| crate::dedup::headline_words(&s.headline))
        .collect();
    let originals: Vec<OriginalTitle> = stories.iter().map(|s| OriginalTitle::of(&s.article)).collect();

    // Best-ranked first; a story joins the first kept story it repeats. Comparing
    // only with kept stories (never with other twins) stops a chain of
    // "A is like B, B is like C" from folding A and C, which differ.
    let mut by_rank: Vec<usize> = (0..n).collect();
    by_rank.sort_by_key(|&i| (std::cmp::Reverse(rank(i)), i));
    let mut kept_old: Vec<usize> = Vec::new();
    // For every old position: the old position of the story it stays as, and why.
    let mut home: Vec<(usize, Option<Repeat>)> = (0..n).map(|i| (i, None)).collect();
    for &i in &by_rank {
        let found = kept_old.iter().find_map(|&k| {
            if url_hashes[i] == url_hashes[k] {
                Some((k, Repeat::SameArticle))
            } else if title_hashes[i] == title_hashes[k] {
                Some((k, Repeat::SameHeadline))
            } else if differ(&stories[i], &stories[k]) {
                None
            } else if crate::dedup::near_same_headline(&words[i], &words[k]) {
                Some((k, Repeat::NearSameHeadline))
            } else if same_original_title(&originals[i], &originals[k], &words[i], &words[k]) {
                Some((k, Repeat::NearSameOriginalTitle))
            } else if short_title_in_longer(&originals[i], &originals[k], &words[i], &words[k]) {
                Some((k, Repeat::LongerOriginalTitle))
            } else {
                None
            }
        });
        match found {
            Some((k, why)) => {
                if matches!(why, Repeat::NearSameOriginalTitle | Repeat::LongerOriginalTitle) {
                    // The phase's summary line counts every fold together; name these.
                    tracing::info!(
                        "Folded by original title: {:?} into {:?}",
                        stories[i].article.title,
                        stories[k].article.title
                    );
                }
                home[i] = (k, Some(why))
            }
            None => kept_old.push(i),
        }
    }

    // Kept stories keep their curated order; old position -> new position.
    let mut new_pos: Vec<Option<usize>> = vec![None; n];
    let mut next = 0usize;
    for (i, slot) in new_pos.iter_mut().enumerate() {
        if home[i].1.is_none() {
            *slot = Some(next);
            next += 1;
        }
    }
    let to_new = |old: usize| -> Option<usize> { home.get(old).and_then(|&(k, _)| new_pos[k]) };

    // Relevance: a kept story keeps its own; one analyze did not score takes the
    // best score among its twins (the model's view of the same news).
    let mut best_twin_relevance: HashMap<usize, RelevanceScore> = HashMap::new();
    for (i, &(k, why)) in home.iter().enumerate() {
        if why.is_none() || relevance.contains_key(&k) {
            continue;
        }
        if let Some(r) = relevance.get(&i) {
            let better = best_twin_relevance
                .get(&k)
                .is_none_or(|b| r.relevance > b.relevance);
            if better {
                best_twin_relevance.insert(k, r.clone());
            }
        }
    }
    let mut new_relevance: Vec<RelevanceScore> = Vec::new();
    for (old, pos) in new_pos.iter().enumerate() {
        let Some(pos) = *pos else { continue };
        if let Some(r) = relevance
            .get(&old)
            .or_else(|| best_twin_relevance.get(&old))
        {
            new_relevance.push(RelevanceScore {
                story_idx: pos,
                relevance: r.relevance,
                reason: r.reason.clone(),
            });
        }
    }

    // Split the stories into kept and twins, remembering the original order.
    let mut kept_stories: Vec<SummarizedStory> = Vec::with_capacity(kept_old.len());
    let mut twins: Vec<Twin> = Vec::new();
    let mut original_order: Vec<Slot> = Vec::with_capacity(n);
    for (i, story) in stories.into_iter().enumerate() {
        match home[i] {
            (_, None) => {
                original_order.push(Slot::Kept(kept_stories.len()));
                kept_stories.push(story);
            }
            (k, Some(why)) => {
                original_order.push(Slot::Twin(twins.len()));
                // Every home is a kept story, so it has a new position.
                let kept = new_pos[k].unwrap_or(0);
                twins.push(Twin { story, kept, why });
            }
        }
    }

    // Connections move to the kept stories. A pair that now joins a story to
    // itself, or two stories of one sector (the feature is cross-sector only,
    // as `build_analysis_result` and `find_connections` already enforce), or
    // repeats a pair already listed, is dropped.
    let mut seen_pairs: HashSet<(usize, usize)> = HashSet::new();
    let new_connections: Vec<Connection> = connections
        .into_iter()
        .filter_map(|c| {
            let a = to_new(c.story_idx_a)?;
            let b = to_new(c.story_idx_b)?;
            if a == b || kept_stories[a].article.sector == kept_stories[b].article.sector {
                return None;
            }
            seen_pairs
                .insert((a.min(b), a.max(b)))
                .then_some(Connection {
                    story_idx_a: a,
                    story_idx_b: b,
                    connection: c.connection,
                    insight: c.insight,
                })
        })
        .collect();

    let new_trends: Vec<TrendDetection> = trends
        .into_iter()
        .map(|t| {
            let mut seen = HashSet::new();
            TrendDetection {
                trend: t.trend,
                story_indices: t
                    .story_indices
                    .into_iter()
                    .filter_map(to_new)
                    .filter(|p| seen.insert(*p))
                    .collect(),
                trajectory: t.trajectory,
            }
        })
        .collect();

    Collapsed {
        analysis: AnalysisResult {
            curated_stories: kept_stories,
            connections: new_connections,
            relevance_scores: new_relevance,
            trends: new_trends,
        },
        twins,
        original_order,
    }
}

/// Each kept story's extra sources: the articles of its twins, each link once,
/// leaving out copies of the kept story's own article.
pub fn other_sources<'a>(kept: &[SummarizedStory], twins: &'a [Twin]) -> Vec<Vec<&'a RawArticle>> {
    let mut out: Vec<Vec<&'a RawArticle>> = vec![Vec::new(); kept.len()];
    let mut seen: Vec<HashSet<String>> = kept
        .iter()
        .map(|s| std::iter::once(crate::dedup::url_hash(&s.article.url)).collect())
        .collect();
    for twin in twins {
        let (Some(list), Some(seen)) = (out.get_mut(twin.kept), seen.get_mut(twin.kept)) else {
            continue;
        };
        if seen.insert(crate::dedup::url_hash(&twin.story.article.url)) {
            list.push(&twin.story.article);
        }
    }
    out
}

/// The freedoms briefing's stories with repeats folded.
pub struct FoldedSummaries {
    pub stories: Vec<SummarizedStory>,
    /// The other outlets' articles of each story that had copies, by the
    /// `dedup::url_hash` of the story's own article (unique among `stories`).
    pub other_sources: HashMap<String, Vec<RawArticle>>,
    pub folded: usize,
}

/// True when each headline opens with a name the other story does not mention at
/// all, in its headline or its original title: "Iberia Deploys Free Starlink
/// Wi-Fi..." / "Emirates Deploys Free Starlink Wi-Fi...".
///
/// Only the freedoms briefing asks this. Its product and company news repeats one
/// wording for different companies, and there the repeat rules alone folded four
/// pairs of different stories out of 31 (1 Nov - 14 Dec 2026, the ignored
/// `real_freedoms` test); this holds those four apart and no true repeat. The
/// daily briefing does not use it: what it folds also feeds the trading signals.
fn different_subjects(a: &SummarizedStory, b: &SummarizedStory) -> bool {
    // `headline_words` leaves out words under three letters, which here can be the
    // name itself ("LA Declares State of Emergency").
    let names = |text: &str| -> HashSet<String> {
        let short = text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() == 2 && w.chars().all(|c| c.is_ascii_uppercase()))
            .map(str::to_ascii_lowercase);
        crate::dedup::headline_words(text).into_iter().chain(short).collect()
    };
    let opens_with = |s: &SummarizedStory| s.headline.split_whitespace().map(names).find(|w| !w.is_empty()).unwrap_or_default();
    let mentions = |s: &SummarizedStory, name: &HashSet<String>| {
        !name.is_disjoint(&names(&s.headline)) || !name.is_disjoint(&names(&s.article.title))
    };
    let (name_a, name_b) = (opens_with(a), opens_with(b));
    !name_a.is_empty() && !name_b.is_empty() && !mentions(b, &name_a) && !mentions(a, &name_b)
}

/// Folds repeated stories of the freedoms briefing, by the daily's rules, but
/// never two stories about [`different_subjects`]. It runs on the summaries, before the curator picks: there are no relevance
/// scores yet, so the copy with the highest importance stays (ties: the earlier).
pub fn fold_summaries(summaries: Vec<SummarizedStory>) -> FoldedSummaries {
    let folded = collapse_unless(
        AnalysisResult {
            curated_stories: summaries,
            connections: Vec::new(),
            relevance_scores: Vec::new(),
            trends: Vec::new(),
        },
        different_subjects,
    );
    let stories = folded.analysis.curated_stories;
    let other_sources = other_sources(&stories, &folded.twins)
        .into_iter()
        .zip(&stories)
        .filter(|(others, _)| !others.is_empty())
        .map(|(others, story)| (crate::dedup::url_hash(&story.article.url), others.into_iter().cloned().collect()))
        .collect();
    FoldedSummaries { stories, other_sources, folded: folded.twins.len() }
}

/// One story for entity extraction to read.
#[derive(Debug, Clone, Copy)]
pub struct ExtractionEntry<'a> {
    pub story: &'a SummarizedStory,
    /// Position of the story the mentions are booked to, in the folded list.
    pub kept: usize,
    /// That story (the entry itself when it was not folded).
    pub home: &'a SummarizedStory,
    /// True when this entry needs a tag of its own in the extraction prompt: a
    /// twin whose headline differs from the kept story's. A twin with the very
    /// same headline shares the kept story's tag, as both copies did before
    /// folding (extraction finds a story's row by its exact headline).
    pub own_tag: bool,
}

/// What entity extraction reads: every story analyze curated, in analyze's
/// order (so the batches of 30 hold the same stories as without folding).
pub fn extraction_plan<'a>(
    kept: &'a [SummarizedStory],
    twins: &'a [Twin],
    original_order: &[Slot],
) -> Vec<ExtractionEntry<'a>> {
    original_order
        .iter()
        .filter_map(|slot| match *slot {
            Slot::Kept(k) => kept.get(k).map(|story| ExtractionEntry { story, kept: k, home: story, own_tag: false }),
            Slot::Twin(t) => twins.get(t).and_then(|twin| {
                kept.get(twin.kept).map(|home| ExtractionEntry {
                    story: &twin.story,
                    kept: twin.kept,
                    home,
                    own_tag: twin.story.headline != home.headline,
                })
            }),
        })
        .collect()
}

/// What a `[Story N]` number in the extraction prompt stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagTarget {
    /// The story row its mentions are booked to (0: none, nothing is booked).
    pub row: i64,
    /// The sector given to the entities found in it.
    pub sector: String,
    /// The outlet its mentions came from when that is not the row's own
    /// (`entity_mentions.outlet`), so counts of distinct outlets per topic are
    /// what they were when every copy had a row of its own.
    pub outlet: Option<String>,
}

/// How the stories of an extraction plan are named in the prompt.
pub struct ExtractionTags {
    /// The `[Story N]` number of each plan entry, in plan order.
    pub tags: Vec<i64>,
    pub targets: HashMap<i64, TagTarget>,
}

/// Numbers each plan entry for the extraction prompt, reproducing what the
/// extraction booked before folding, when every copy had a row of its own and
/// a copy's row was found by its exact headline (the latest row with it).
///
/// `rows[k]` is the row of kept story `k` (0 when it was not found, which books
/// no mentions, as before). A kept story is called by its row id. A folded copy
/// with a headline of its own gets the next number from `first_free` up (above
/// every story id) and stands for the kept row, with its own sector and outlet,
/// as when it had its own row. Copies with the very same headline share the kept
/// row's number, as they shared the latest such row before: the sector is the
/// first copy's (the old lookup by id found the first) and the outlet the last
/// copy's (whose row the headline lookup found).
pub fn extraction_tags(plan: &[ExtractionEntry<'_>], rows: &[i64], first_free: i64) -> ExtractionTags {
    let outlet_of = |entry: &ExtractionEntry<'_>| -> Option<String> {
        let own = &entry.story.article.source_name;
        (own != &entry.home.article.source_name).then(|| own.clone())
    };
    let mut next = first_free;
    let mut tags = Vec::with_capacity(plan.len());
    let mut targets: HashMap<i64, TagTarget> = HashMap::new();
    for entry in plan {
        let row = rows.get(entry.kept).copied().unwrap_or(0);
        let tag = if entry.own_tag {
            let tag = next;
            next += 1;
            tag
        } else {
            row
        };
        tags.push(tag);
        match targets.entry(tag) {
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(TagTarget { row, sector: entry.story.article.sector.clone(), outlet: outlet_of(entry) });
            }
            std::collections::hash_map::Entry::Occupied(mut o) => o.get_mut().outlet = outlet_of(entry),
        }
    }
    ExtractionTags { tags, targets }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn story(url: &str, sector: &str, headline: &str, importance: i32) -> SummarizedStory {
        SummarizedStory {
            article: RawArticle {
                title: headline.to_string(),
                url: url.to_string(),
                source_name: format!("source of {url}"),
                source_url: String::new(),
                published_at: None,
                content_snippet: String::new(),
                sector: sector.to_string(),
                feed_id: String::new(),
                language: "en".to_string(),
                source_type: "news".to_string(),
                financial_metadata: None,
            },
            headline: headline.to_string(),
            summary: String::new(),
            key_facts: Vec::new(),
            why_it_matters: String::new(),
            what_to_watch: String::new(),
            importance_score: importance,
            sentiment: None,
            novelty: None,
            event_type: None,
        }
    }

    fn analysis(stories: Vec<SummarizedStory>) -> AnalysisResult {
        AnalysisResult {
            curated_stories: stories,
            connections: Vec::new(),
            relevance_scores: Vec::new(),
            trends: Vec::new(),
        }
    }

    fn rel(idx: usize, relevance: i32) -> RelevanceScore {
        RelevanceScore {
            story_idx: idx,
            relevance,
            reason: format!("reason {idx}"),
        }
    }

    fn conn(a: usize, b: usize) -> Connection {
        Connection {
            story_idx_a: a,
            story_idx_b: b,
            connection: format!("{a}-{b}"),
            insight: String::new(),
        }
    }

    fn headlines(c: &Collapsed) -> Vec<&str> {
        c.analysis
            .curated_stories
            .iter()
            .map(|s| s.headline.as_str())
            .collect()
    }

    const SPACEX_ARS: &str = "FCC Authorizes SpaceX's 'Starmind': 1 Million Orbital Data Centers";
    const SPACEX_CNBC: &str =
        "SpaceX Secures FCC Approval for 1 Million Orbital Data Center Satellites";
    const SPACEX_WSJ: &str =
        "SpaceX Approved for One Million Satellites to Build Orbital Data Centers";
    const SPACEX_LOCAL10: &str =
        "FCC Approves SpaceX 'Starmind': 1M Satellites for Orbital AI Data Centers";

    /// Briefing 658 (25 Nov 2026): the model filed the same Ars Technica story
    /// under two sectors, and only the later copy carried a relevance score.
    #[test]
    fn the_same_article_curated_twice_is_written_once_with_its_score() {
        let mut a = analysis(vec![
            story("https://ars/x", "tech", SPACEX_ARS, 9),
            story(
                "https://other/y",
                "ai",
                "Reuters Exposes Loopholes in Nvidia Chip Export Controls",
                8,
            ),
            story("https://ars/x", "tech", SPACEX_ARS, 9),
        ]);
        a.relevance_scores = vec![rel(2, 8), rel(1, 9)];
        let c = collapse_repeats(a);
        assert_eq!(c.analysis.curated_stories.len(), 2);
        assert_eq!(c.count(Repeat::SameArticle), 1);
        // The first copy ranks 9 on importance and stays; the model's score of the
        // article moves onto it instead of being lost with the second copy.
        let ars = c
            .analysis
            .relevance_scores
            .iter()
            .find(|r| r.story_idx == 0)
            .unwrap();
        assert_eq!(ars.relevance, 8);
        assert_eq!(ars.reason, "reason 2");
        // The same article adds no extra source.
        assert!(other_sources(&c.analysis.curated_stories, &c.twins)
            .iter()
            .all(|s| s.is_empty()));
    }

    #[test]
    fn the_same_headline_from_two_links_is_one_story() {
        let c = collapse_repeats(analysis(vec![
            story("https://a/1", "tech", "Amazon Launches Ergo Model", 8),
            story("https://b/2", "ai", "amazon launches ERGO model!", 8),
        ]));
        assert_eq!(headlines(&c), vec!["Amazon Launches Ergo Model"]);
        assert_eq!(c.count(Repeat::SameHeadline), 1);
        let others = other_sources(&c.analysis.curated_stories, &c.twins);
        assert_eq!(
            others[0].iter().map(|a| a.url.as_str()).collect::<Vec<_>>(),
            vec!["https://b/2"]
        );
    }

    #[test]
    fn reworded_headlines_of_one_event_fold_into_the_best_ranked() {
        let mut a = analysis(vec![
            story("https://ars/1", "tech", SPACEX_ARS, 8),
            story("https://cnbc/2", "tech", SPACEX_CNBC, 9),
            story("https://local10/3", "miami", SPACEX_LOCAL10, 7),
            story(
                "https://x/4",
                "italy",
                "Italy Fines Meta 805M Euros for Android Photo Access",
                6,
            ),
        ]);
        a.relevance_scores = vec![rel(0, 9), rel(1, 7)];
        let c = collapse_repeats(a);
        // Ars ranks 9 by relevance (CNBC's importance 9 is outranked by its own
        // relevance 7), so Ars stays and the other two rewrites fold into it, the
        // Miami station's copy included: one event is one card, whatever the sector.
        assert_eq!(
            headlines(&c),
            vec![
                SPACEX_ARS,
                "Italy Fines Meta 805M Euros for Android Photo Access"
            ]
        );
        assert_eq!(c.count(Repeat::NearSameHeadline), 2);
        let others = other_sources(&c.analysis.curated_stories, &c.twins);
        let urls: Vec<&str> = others[0].iter().map(|a| a.url.as_str()).collect();
        assert_eq!(urls, vec!["https://cnbc/2", "https://local10/3"]);
        assert!(others[1].is_empty());
    }

    #[test]
    fn ties_keep_the_earlier_story() {
        let c = collapse_repeats(analysis(vec![
            story("https://a/1", "tech", SPACEX_CNBC, 8),
            story("https://b/2", "tech", SPACEX_WSJ, 8),
        ]));
        assert_eq!(headlines(&c), vec![SPACEX_CNBC]);
    }

    #[test]
    fn different_stories_are_all_kept_in_their_order() {
        let stories = vec![
            story(
                "https://a/1",
                "ai",
                "Art Basel Miami Beach Guide: Finding Art Under $20k",
                5,
            ),
            story(
                "https://b/2",
                "miami",
                "Art Basel Miami Beach Navigation Guide for Tech Founders",
                9,
            ),
            story("https://c/3", "tech", "Miami Heat Win", 7),
            story("https://d/4", "tech", "Miami Heat Lose", 7),
        ];
        let before: Vec<String> = stories.iter().map(|s| s.headline.clone()).collect();
        let mut a = analysis(stories);
        a.relevance_scores = vec![rel(0, 3), rel(3, 9)];
        a.connections = vec![conn(0, 2)];
        let c = collapse_repeats(a);
        assert_eq!(
            headlines(&c),
            before.iter().map(String::as_str).collect::<Vec<_>>()
        );
        assert!(c.twins.is_empty());
        assert_eq!(c.analysis.relevance_scores.len(), 2);
        assert_eq!(c.analysis.connections.len(), 1);
        assert_eq!(
            c.original_order,
            vec![Slot::Kept(0), Slot::Kept(1), Slot::Kept(2), Slot::Kept(3)]
        );
    }

    fn story_titled(url: &str, headline: &str, title: &str, language: &str, importance: i32) -> SummarizedStory {
        let mut s = story(url, "italy", headline, importance);
        s.article.title = title.to_string();
        s.article.language = language.to_string();
        s
    }

    /// The evening briefing of 9 Dec 2026 (stories 106520 and 106530): two ANSA
    /// articles on one visit, whose AI headlines share too little to match.
    #[test]
    fn copies_whose_ai_headlines_differ_fold_by_their_original_titles() {
        let first = "Italian President Mattarella Meets Crans Montana Tragedy Survivors One Year Later";
        let second = "President Mattarella Commends Crans Montana Survivors and Their Families";
        let words = crate::dedup::headline_words;
        assert!(!crate::dedup::near_same_headline(&words(first), &words(second)));
        let c = collapse_repeats(analysis(vec![
            story_titled(
                "https://ansa/politica/1",
                first,
                "I ragazzi di Crans Montana da Mattarella: 'Vi saremo sempre vicini'",
                "it",
                7,
            ),
            story_titled(
                "https://ansa/politica/2",
                second,
                "Mattarella ai ragazzi di Crans Montana, 'ci avrete sempre vicini'",
                "it",
                6,
            ),
        ]));
        assert_eq!(headlines(&c), vec![first]);
        assert_eq!(c.count(Repeat::NearSameOriginalTitle), 1);
        let others = other_sources(&c.analysis.curated_stories, &c.twins);
        assert_eq!(others[0].iter().map(|a| a.url.as_str()).collect::<Vec<_>>(), vec!["https://ansa/politica/2"]);
    }

    #[test]
    fn one_wire_rewriting_its_own_title_folds() {
        // ANSA, November 2026: one title with one article changed ("una" / "la"),
        // under two AI headlines that share three words out of fifteen.
        let c = collapse_repeats(analysis(vec![
            story_titled(
                "https://ansa/cronaca/1",
                "Tragic False Police Scam in Milan Highlights Global Fraud Risks for Tech-Enabled Elderly Care",
                "Anziano ucciso durante una truffa del falso carabiniere, due fermi",
                "it",
                6,
            ),
            story_titled(
                "https://ansa/cronaca/2",
                "Fatal Impersonation of Carabinieri in Milan Highlights Social Engineering Risks",
                "Anziano ucciso durante la truffa del falso carabiniere, due fermi",
                "it",
                5,
            ),
        ]));
        assert_eq!(c.analysis.curated_stories.len(), 1);
        assert_eq!(c.count(Repeat::NearSameOriginalTitle), 1);
    }

    #[test]
    fn a_templated_series_with_other_figures_stays_apart() {
        // Two live pages of one outlet: the same words, another match and kickoff.
        let c = collapse_repeats(analysis(vec![
            story_titled(
                "https://ansa/sport/1",
                "Serie A Live: Frosinone Hosts Parma",
                "Serie A: Frosinone-Parma in campo alle 15 DIRETTA",
                "it",
                5,
            ),
            story_titled(
                "https://ansa/sport/2",
                "Serie A Live: Torino Faces Lazio",
                "Serie A: Torino-Lazio in campo alle 18 DIRETTA",
                "it",
                5,
            ),
        ]));
        assert!(c.twins.is_empty());
    }

    #[test]
    fn coupon_pages_whose_ai_headlines_share_too_little_stay_apart() {
        // Their original titles are near-same ("promo code", "off", "December
        // 2026"); the AI headlines name two different shops.
        let c = collapse_repeats(analysis(vec![
            story_titled(
                "https://wired/1",
                "LG Offers Holiday Discounts on Appliances",
                "LG Promo Code: 20% Off for December 2026",
                "en",
                3,
            ),
            story_titled(
                "https://wired/2",
                "DoorDash Cuts Delivery Prices With Coupon",
                "50% Off DoorDash Promo Code | December 2026",
                "en",
                3,
            ),
        ]));
        assert!(c.twins.is_empty());
    }

    #[test]
    fn a_short_title_folds_into_a_much_longer_one_of_the_same_event() {
        // The 12 Dec 2026 evening briefing: one Rome march under two cards. The
        // long title shares five of the short one's nine words, far from half
        // of its own fourteen, so `same_original_title` did not match it.
        let short = story_titled(
            "https://ilsole24ore/roma",
            "Rome Protest Escalates: Eight Police Officers Injured as Demonstrators Clash",
            "Corteo a Roma: tensione tra manifestanti e agenti. Otto feriti tra le forze dell\u{2019}ordine",
            "it",
            7,
        );
        let long = story_titled(
            "https://ilfattoquotidiano/roma",
            "Rome Student Protests Turn Violent: Clashes with Police Over Cost of Living and Military Spending",
            "Corteo di studenti e Usb a Roma contro carovita e guerra: scontri con le forze dell\u{2019}ordine. Due fermati, 8 poliziotti feriti",
            "it",
            3,
        );
        let (a, b) = (OriginalTitle::of(&short.article), OriginalTitle::of(&long.article));
        let (ha, hb) = (crate::dedup::headline_words(&short.headline), crate::dedup::headline_words(&long.headline));
        assert!(!same_original_title(&a, &b, &ha, &hb));
        assert!(short_title_in_longer(&a, &b, &ha, &hb));
        assert!(short_title_in_longer(&b, &a, &hb, &ha));

        let c = collapse_repeats(analysis(vec![long, short]));
        assert_eq!(c.analysis.curated_stories.len(), 1);
        assert_eq!(c.analysis.curated_stories[0].article.url, "https://ilsole24ore/roma");
        assert_eq!(c.count(Repeat::LongerOriginalTitle), 1);
    }

    #[test]
    fn titles_of_like_length_sharing_four_words_stay_apart() {
        // Two Black Friday guides of one outlet: four words in common, but
        // neither title is a short version of the other.
        let c = collapse_repeats(analysis(vec![
            story_titled(
                "https://wired/chairs",
                "Herman Miller Black Friday Sale Offers Deals on Chairs",
                "The Best Herman Miller Black Friday Deals on Office Chairs, Desks, and More",
                "en",
                4,
            ),
            story_titled(
                "https://wired/apple",
                "Apple Black Friday Deals on AirPods and MacBooks",
                "Apple Black Friday Deals (2026): AirPods, iPads, MacBooks, and More",
                "en",
                4,
            ),
        ]));
        assert!(c.twins.is_empty());
    }

    #[test]
    fn a_short_title_in_a_longer_one_needs_its_language_figures_and_headlines() {
        let short = story_titled(
            "https://a/1",
            "SpaceX Wins FCC Approval for Satellites",
            "The FCC has authorized SpaceX to deploy 1 million satellites",
            "en",
            5,
        );
        let long = story_titled(
            "https://b/1",
            "FCC Approves SpaceX Satellite Data Centers",
            "SpaceX gets FCC approval for 1 million satellites to build data centers in space, Brendan Carr says",
            "en",
            5,
        );
        let (a, b) = (OriginalTitle::of(&short.article), OriginalTitle::of(&long.article));
        let (ha, hb) = (crate::dedup::headline_words(&short.headline), crate::dedup::headline_words(&long.headline));
        assert!(short_title_in_longer(&a, &b, &ha, &hb));

        let mut other_language = b.clone();
        other_language.language = "it".to_string();
        assert!(!short_title_in_longer(&a, &other_language, &ha, &hb));

        let other_figure = OriginalTitle::of(
            &story_titled(
                "https://b/2",
                "x",
                "SpaceX gets FCC approval for 2 million satellites to build data centers in space, Brendan Carr says",
                "en",
                5,
            )
            .article,
        );
        assert!(!short_title_in_longer(&a, &other_figure, &ha, &hb));

        let unrelated = crate::dedup::headline_words("Brendan Carr Testifies Before Congress");
        assert!(!short_title_in_longer(&a, &b, &ha, &unrelated));
    }

    #[test]
    fn original_titles_in_two_languages_are_not_compared() {
        let a = OriginalTitle::of(&story_titled("https://a/1", "x", "Nvidia apre indagine sul Ceo Huang spia cinese", "it", 5).article);
        let mut b = a.clone();
        b.language = "en".to_string();
        let words = crate::dedup::headline_words("Nvidia Board Probes CEO Huang Over Spy");
        assert!(same_original_title(&a, &a.clone(), &words, &words));
        assert!(!same_original_title(&a, &b, &words, &words));
        let mut blank = a.clone();
        blank.language = String::new();
        assert!(!same_original_title(&blank, &blank.clone(), &words, &words));
    }

    #[test]
    fn a_chain_of_lookalikes_does_not_fold_the_two_ends() {
        // CNBC's headline is near-same to Ars's and to the WSJ's, but those two are
        // not near-same to each other. CNBC ranks lowest, so Ars and the WSJ are
        // judged first, both stay, and CNBC folds into Ars.
        let words = crate::dedup::headline_words;
        let near = crate::dedup::near_same_headline;
        assert!(near(&words(SPACEX_ARS), &words(SPACEX_CNBC)));
        assert!(near(&words(SPACEX_CNBC), &words(SPACEX_WSJ)));
        assert!(!near(&words(SPACEX_ARS), &words(SPACEX_WSJ)));
        let c = collapse_repeats(analysis(vec![
            story("https://ars/1", "tech", SPACEX_ARS, 9),
            story("https://wsj/3", "tech", SPACEX_WSJ, 8),
            story("https://cnbc/2", "tech", SPACEX_CNBC, 5),
        ]));
        assert_eq!(headlines(&c), vec![SPACEX_ARS, SPACEX_WSJ]);
        assert_eq!(c.twins[0].kept, 0);
    }

    #[test]
    fn connections_follow_the_kept_story_and_bad_pairs_are_dropped() {
        let mut a = analysis(vec![
            story("https://ars/0", "tech", SPACEX_ARS, 9),
            story("https://loc/1", "miami", SPACEX_CNBC, 6),
            story(
                "https://it/2",
                "italy",
                "Italy Fines Meta 805M Euros for Android Photo Access",
                7,
            ),
            story(
                "https://ai/3",
                "ai",
                "Anthropic Patches Claude Code to Block Game Clones",
                7,
            ),
            story(
                "https://tc/4",
                "tech",
                "Google Launches TPU 8 Chips for Confidential AI Workloads",
                7,
            ),
        ]);
        a.connections = vec![
            conn(1, 2), // miami twin <-> italy: becomes tech(0) <-> italy(1), kept
            conn(0, 2), // the same pair again: dropped as a repeat
            conn(0, 1), // the story and its own twin: dropped
            conn(1, 4), // miami twin <-> tech: now tech <-> tech, dropped
            conn(3, 4), // untouched
            conn(9, 3), // an index with no story: dropped
        ];
        let c = collapse_repeats(a);
        let pairs: Vec<(usize, usize, &str)> = c
            .analysis
            .connections
            .iter()
            .map(|k| (k.story_idx_a, k.story_idx_b, k.connection.as_str()))
            .collect();
        assert_eq!(pairs, vec![(0, 1, "1-2"), (2, 3, "3-4")]);
    }

    #[test]
    fn trends_point_at_kept_stories_once() {
        let mut a = analysis(vec![
            story("https://ars/0", "tech", SPACEX_ARS, 9),
            story("https://cnbc/1", "tech", SPACEX_CNBC, 8),
            story(
                "https://it/2",
                "italy",
                "Italy Fines Meta 805M Euros for Android Photo Access",
                7,
            ),
        ]);
        a.trends = vec![TrendDetection {
            trend: "space".into(),
            story_indices: vec![1, 0, 2, 7],
            trajectory: "up".into(),
        }];
        let c = collapse_repeats(a);
        assert_eq!(c.analysis.trends[0].story_indices, vec![0, 1]);
    }

    #[test]
    fn a_kept_story_with_its_own_score_keeps_it() {
        let mut a = analysis(vec![
            story("https://ars/0", "tech", SPACEX_ARS, 6),
            story("https://cnbc/1", "tech", SPACEX_CNBC, 6),
        ]);
        a.relevance_scores = vec![rel(0, 9), rel(1, 4)];
        let c = collapse_repeats(a);
        assert_eq!(c.analysis.relevance_scores.len(), 1);
        assert_eq!(c.analysis.relevance_scores[0].relevance, 9);
        assert_eq!(c.analysis.relevance_scores[0].story_idx, 0);
    }

    /// Entity extraction must read exactly what it read before folding: the same
    /// stories in the same order, so news momentum and the tone signal (which
    /// count `entity_mentions`) see the same input.
    #[test]
    fn extraction_reads_every_story_analyze_curated_in_its_order() {
        let before = vec![
            story(
                "https://a/0",
                "ai",
                "Reuters Exposes Loopholes in Nvidia Chip Export Controls",
                8,
            ),
            story("https://ars/1", "tech", SPACEX_ARS, 9),
            story("https://cnbc/2", "tech", SPACEX_CNBC, 9),
            story(
                "https://it/3",
                "italy",
                "Italy Fines Meta 805M Euros for Android Photo Access",
                7,
            ),
            story("https://ars/1", "tech", SPACEX_ARS, 9),
        ];
        let urls_before: Vec<String> = before.iter().map(|s| s.article.url.clone()).collect();
        let c = collapse_repeats(analysis(before));
        assert_eq!(c.analysis.curated_stories.len(), 3);
        let plan = extraction_plan(&c.analysis.curated_stories, &c.twins, &c.original_order);
        let urls_plan: Vec<String> = plan.iter().map(|e| e.story.article.url.clone()).collect();
        assert_eq!(urls_plan, urls_before);
        // Mentions of every SpaceX copy go to the one SpaceX story that is written.
        assert_eq!(
            plan.iter().map(|e| e.kept).collect::<Vec<_>>(),
            vec![0, 1, 1, 2, 1]
        );
        // The CNBC rewrite is told apart in the prompt; the same Ars headline is not,
        // as before (both copies already resolved to one row by headline).
        assert_eq!(
            plan.iter().map(|e| e.own_tag).collect::<Vec<_>>(),
            vec![false, false, true, false, false]
        );
    }

    #[test]
    fn folded_copies_are_named_apart_in_the_prompt_and_booked_to_the_kept_row() {
        let before = vec![
            story("https://a/0", "ai", "Reuters Exposes Loopholes in Nvidia Chip Export Controls", 8),
            story("https://ars/1", "tech", SPACEX_ARS, 9),
            story("https://local10/2", "miami", SPACEX_LOCAL10, 9),
            story("https://ars/1", "ai", SPACEX_ARS, 9),
        ];
        let c = collapse_repeats(analysis(before));
        let plan = extraction_plan(&c.analysis.curated_stories, &c.twins, &c.original_order);
        // Rows the two kept stories were written to.
        let t = extraction_tags(&plan, &[501, 502], 900);
        // Kept stories by their row; the Miami rewrite by a number of its own;
        // the second Ars copy shares the Ars row's number, as before folding.
        assert_eq!(t.tags, vec![501, 502, 900, 502]);
        let target = |row: i64, sector: &str, outlet: Option<&str>| TagTarget {
            row,
            sector: sector.to_string(),
            outlet: outlet.map(str::to_string),
        };
        assert_eq!(t.targets[&501], target(501, "ai", None));
        assert_eq!(t.targets[&502], target(502, "tech", None));
        // The Miami copy's entities keep its own sector and outlet and land on the Ars row.
        assert_eq!(t.targets[&900], target(502, "miami", Some("source of https://local10/2")));
        assert_eq!(t.targets.len(), 3);
    }

    /// Two links with the very same AI headline: before folding both rows were
    /// written and the extraction booked both copies to the later row, whose
    /// outlet the diversity count then saw.
    #[test]
    fn copies_with_the_same_headline_book_the_later_copys_outlet() {
        let mut a = story("https://a/0", "ai", "Amazon Launches Ergo Model For Agents", 9);
        a.article.source_name = "Wired".into();
        let mut b = story("https://b/1", "tech", "Amazon Launches Ergo Model For Agents", 7);
        b.article.source_name = "Slashdot".into();
        let c = collapse_repeats(analysis(vec![a.clone(), b.clone()]));
        let plan = extraction_plan(&c.analysis.curated_stories, &c.twins, &c.original_order);
        let t = extraction_tags(&plan, &[70], 900);
        assert_eq!(t.tags, vec![70, 70]);
        assert_eq!(
            t.targets[&70],
            TagTarget { row: 70, sector: "ai".into(), outlet: Some("Slashdot".into()) }
        );

        // The later copy ranks higher: it stays, and its own outlet is the row's.
        a.importance_score = 5;
        let c = collapse_repeats(analysis(vec![a, b]));
        let plan = extraction_plan(&c.analysis.curated_stories, &c.twins, &c.original_order);
        let t = extraction_tags(&plan, &[71], 900);
        assert_eq!(t.targets[&71], TagTarget { row: 71, sector: "ai".into(), outlet: None });
    }

    #[test]
    fn a_story_whose_row_was_not_found_books_nothing() {
        let c = collapse_repeats(analysis(vec![story("https://a/0", "ai", "Some Story About Things", 5)]));
        let plan = extraction_plan(&c.analysis.curated_stories, &c.twins, &c.original_order);
        let t = extraction_tags(&plan, &[], 10);
        assert_eq!(t.tags, vec![0]);
        assert_eq!(t.targets[&0].row, 0);
    }

    #[test]
    fn an_empty_briefing_stays_empty() {
        let c = collapse_repeats(analysis(Vec::new()));
        assert!(c.analysis.curated_stories.is_empty());
        assert!(c.twins.is_empty());
        assert!(
            extraction_plan(&c.analysis.curated_stories, &c.twins, &c.original_order).is_empty()
        );
    }

    #[test]
    fn freedoms_keep_two_companies_with_the_same_wording_apart() {
        let titled = |url: &str, headline: &str, title: &str| {
            let mut s = story(url, "freedom_location", headline, 5);
            s.article.title = title.to_string();
            s
        };
        let airlines = vec![
            titled("https://a/1", "Emirates Deploys Free Starlink Wi-Fi on 84 Jets, Enabling Live TV In-Flight",
                "Emirates Now Has Free Starlink Wi-Fi on Eighty-Four Jets, Bringing Live TV to Seatback Screens"),
            titled("https://b/2", "Iberia Deploys Free Starlink Wi-Fi on Short-Haul European Routes",
                "Iberia Brings Free Starlink Wi-Fi to Short-Haul Flights"),
        ];
        // The daily's rules are unchanged and still fold them.
        assert_eq!(collapse_repeats(analysis(airlines.clone())).twins.len(), 1);
        assert_eq!(fold_summaries(airlines).folded, 0);

        // One event told from two sides: each opening name is in the other's title.
        let wearable = fold_summaries(vec![
            titled("https://a/3", "Zomato CEO Claims Temple Wearable Beats Apple Watch Series 12 in Heart Rate Accuracy",
                "Deepinder Goyal claims Temple wearable beats Apple Watch Series 12 in heart rate tracking: What we know"),
            titled("https://b/4", "Deepinder Goyal Claims Temple App Beats Apple Watch Series 12 on Heart Rate Precision",
                "Head-to-head performance: Deepinder Goyal claims Temple outpaces Apple Watch Series 12 on heart rate precision"),
        ]);
        assert_eq!(wearable.folded, 1);

        // A two-letter name counts.
        let storm = fold_summaries(vec![
            titled("https://a/7", "LA Mayor Bass Urges Remote Work Amid Flash Flood Threat",
                "Flash Flooding California Threat Prompts Mayor Karen Bass To Urge Remote Work In Los Angeles Amid Dangerous Storm Warning"),
            titled("https://b/8", "LA Declares State of Emergency, Urges Remote Work Amid Severe Storm",
                "LA storm — City Declares State of Emergency & Urges Remote Work"),
        ]);
        assert_eq!(storm.folded, 1);

        // The same article folds whatever its two headlines open with.
        let same = fold_summaries(vec![
            titled("https://a/5", "Emirates Adds Wi-Fi", "Free Wi-Fi in the air"),
            titled("https://a/5", "Starlink Comes to Jets", "Free Wi-Fi in the air"),
        ]);
        assert_eq!(same.folded, 1);
    }
}

/// Runs the fold over real briefings and prints each one's front page (the top
/// 15 by the app's rank) before and after. Reads a copy of the database, never
/// writes. `PULSE_DB_PATH=<copy> cargo test -p pulse-fetcher real_briefings --
/// --ignored --nocapture`; `PULSE_FOLD_BRIEFINGS=658,682` picks the briefings
/// shown in full (every daily briefing since `PULSE_FOLD_SINCE`, default
/// 2026-11-01, is counted).
#[cfg(test)]
mod real_data {
    use super::*;

    fn load(conn: &rusqlite::Connection, briefing: i64) -> AnalysisResult {
        let mut stmt = conn
            .prepare(
                "SELECT original_url, sector, headline, source_name, importance_score, relevance_score,
                        original_title, COALESCE(original_language, 'en')
                 FROM stories WHERE briefing_id = ?1 AND source_type = 'news' ORDER BY display_order, id",
            )
            .unwrap();
        type Row = (String, String, String, String, i32, Option<i32>, String, String);
        let rows: Vec<Row> = stmt
            .query_map([briefing], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?))
            })
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();
        let mut stories = Vec::new();
        let mut relevance_scores = Vec::new();
        for (i, (url, sector, headline, source, importance, relevance, title, language)) in rows.into_iter().enumerate() {
            let mut s = tests_story(&url, &sector, &headline, importance);
            s.article.source_name = source;
            s.article.title = title;
            s.article.language = language;
            stories.push(s);
            if let Some(r) = relevance {
                relevance_scores.push(RelevanceScore { story_idx: i, relevance: r, reason: String::new() });
            }
        }
        AnalysisResult { curated_stories: stories, connections: Vec::new(), relevance_scores, trends: Vec::new() }
    }

    fn tests_story(url: &str, sector: &str, headline: &str, importance: i32) -> SummarizedStory {
        SummarizedStory {
            article: RawArticle {
                title: headline.to_string(),
                url: url.to_string(),
                source_name: String::new(),
                source_url: String::new(),
                published_at: None,
                content_snippet: String::new(),
                sector: sector.to_string(),
                feed_id: String::new(),
                language: "en".to_string(),
                source_type: "news".to_string(),
                financial_metadata: None,
            },
            headline: headline.to_string(),
            summary: String::new(),
            key_facts: Vec::new(),
            why_it_matters: String::new(),
            what_to_watch: String::new(),
            importance_score: importance,
            sentiment: None,
            novelty: None,
            event_type: None,
        }
    }

    /// The front page: top 15 by relevance (else importance), ties in curated order.
    fn front_page(a: &AnalysisResult) -> Vec<String> {
        let rank = |i: usize| {
            a.relevance_scores
                .iter()
                .rev()
                .find(|r| r.story_idx == i)
                .map(|r| r.relevance)
                .unwrap_or(a.curated_stories[i].importance_score)
        };
        let mut order: Vec<usize> = (0..a.curated_stories.len()).collect();
        order.sort_by_key(|&i| (std::cmp::Reverse(rank(i)), i));
        order
            .into_iter()
            .take(15)
            .map(|i| {
                let s = &a.curated_stories[i];
                format!("{:>2} {:<5} {:<20.20} {}", rank(i), s.article.sector, s.article.source_name, s.headline)
            })
            .collect()
    }

    #[test]
    #[ignore = "reads a copy of the live database"]
    fn real_briefings() {
        let Ok(path) = std::env::var("PULSE_DB_PATH") else {
            eprintln!("PULSE_DB_PATH not set");
            return;
        };
        let conn = rusqlite::Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let since = std::env::var("PULSE_FOLD_SINCE").unwrap_or_else(|_| "2026-11-01".into());
        let shown: Vec<i64> = std::env::var("PULSE_FOLD_BRIEFINGS")
            .unwrap_or_else(|_| "658,682".into())
            .split(',')
            .filter_map(|s| s.trim().parse().ok())
            .collect();
        let ids: Vec<i64> = conn
            .prepare("SELECT id FROM briefings WHERE briefing_type = 'daily' AND date >= ?1 ORDER BY id")
            .unwrap()
            .query_map([&since], |r| r.get(0))
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();
        let (mut before, mut after, mut same_article, mut same_headline, mut near, mut original, mut longer) =
            (0, 0, 0, 0, 0, 0, 0);
        for id in ids {
            let a = load(&conn, id);
            let n = a.curated_stories.len();
            let page_before = front_page(&a);
            let c = collapse_repeats(a);
            before += n;
            after += c.analysis.curated_stories.len();
            same_article += c.count(Repeat::SameArticle);
            same_headline += c.count(Repeat::SameHeadline);
            near += c.count(Repeat::NearSameHeadline);
            original += c.count(Repeat::NearSameOriginalTitle);
            longer += c.count(Repeat::LongerOriginalTitle);
            assert_eq!(extraction_plan(&c.analysis.curated_stories, &c.twins, &c.original_order).len(), n);
            if shown.contains(&id) {
                println!("\n== briefing {id}: {n} -> {} stories", c.analysis.curated_stories.len());
                println!("-- front page before");
                page_before.iter().for_each(|l| println!("   {l}"));
                println!("-- front page after");
                front_page(&c.analysis).iter().for_each(|l| println!("   {l}"));
                println!("-- folded by original title");
                for t in c
                    .twins
                    .iter()
                    .filter(|t| matches!(t.why, Repeat::NearSameOriginalTitle | Repeat::LongerOriginalTitle))
                {
                    let home = &c.analysis.curated_stories[t.kept];
                    println!("   {}\n     into {}", t.story.article.title, home.article.title);
                }
            }
        }
        println!(
            "\nAll daily briefings since {since}: {before} -> {after} news stories \
             ({same_article} same article, {same_headline} same headline, {near} near-same headline, \
             {original} near-same original title, {longer} short title in a longer one)"
        );
    }

    /// The same replay over the stories the freedoms page showed, printing every
    /// fold. The real run folds before the curator picks, from a longer list that
    /// is not stored, so this counts the repeats that reached the page.
    /// `PULSE_DB_PATH=<copy> cargo test -p pulse-fetcher real_freedoms -- --ignored --nocapture`
    #[test]
    #[ignore = "reads a copy of the live database"]
    fn real_freedoms() {
        let Ok(path) = std::env::var("PULSE_DB_PATH") else {
            eprintln!("PULSE_DB_PATH not set");
            return;
        };
        let conn = rusqlite::Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let since = std::env::var("PULSE_FOLD_SINCE").unwrap_or_else(|_| "2026-11-01".into());
        let ids: Vec<(i64, String)> = conn
            .prepare("SELECT id, date FROM briefings WHERE briefing_type = 'freedoms' AND date >= ?1 ORDER BY id")
            .unwrap()
            .query_map([&since], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();
        let (mut before, mut after, mut days) = (0, 0, 0);
        for (id, date) in ids {
            let stories: Vec<SummarizedStory> = conn
                .prepare(
                    "SELECT original_url, freedom, headline, importance_score, original_title, original_language, source_name
                     FROM freedom_stories WHERE briefing_id = ?1 ORDER BY display_order",
                )
                .unwrap()
                .query_map([id], |r| {
                    let mut s = tests_story(&r.get::<_, String>(0)?, &r.get::<_, String>(1)?, &r.get::<_, String>(2)?, r.get(3)?);
                    s.article.title = r.get(4)?;
                    s.article.language = r.get(5)?;
                    s.article.source_name = r.get(6)?;
                    Ok(s)
                })
                .unwrap()
                .map(|r| r.unwrap())
                .collect();
            let n = stories.len();
            let c = collapse_unless(
                AnalysisResult {
                    curated_stories: stories,
                    connections: Vec::new(),
                    relevance_scores: Vec::new(),
                    trends: Vec::new(),
                },
                different_subjects,
            );
            before += n;
            after += c.analysis.curated_stories.len();
            days += usize::from(!c.twins.is_empty());
            for t in &c.twins {
                let home = &c.analysis.curated_stories[t.kept];
                println!(
                    "{date} {:?}\n   [{}] {} | {}\n   [{}] {} | {}",
                    t.why, t.story.article.sector, t.story.headline, t.story.article.title,
                    home.article.sector, home.headline, home.article.title
                );
            }
        }
        println!("\nFreedoms briefings since {since}: {before} -> {after} stories, {days} briefings with a repeat");
    }
}
