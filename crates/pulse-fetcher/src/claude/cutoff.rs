//! Summary text that stops mid-sentence.
//!
//! Seen in story 115179 (2026-12-19), whose three prose fields ended "…triggered
//! by a slowdown or", "…explicitly identifies an" and "…to see if the". Each break
//! is where a quoted phrase would come next: the model writes a plain `"`, which
//! closes the JSON string, so the answer still parses and nothing else notices.
//! `GroqClient::summarize_story` asks once more when [`cut_fields`] finds one, then
//! [`mend`] ends whatever is still cut at its last full sentence.

use super::SummarizedStory;

/// Abbreviations whose full stop does not end a sentence. Only consulted when a
/// capital letter or a digit follows ("Dr. Rossi", "No. 5").
const ABBREVIATIONS: &[&str] = &[
    "mr", "mrs", "ms", "dr", "prof", "st", "jr", "sr", "sen", "rep", "gov", "gen", "lt", "col",
    "inc", "corp", "co", "ltd", "vs", "no", "art", "approx", "est", "fig", "jan", "feb", "mar",
    "apr", "jun", "jul", "aug", "sep", "sept", "oct", "nov", "dec",
];

fn is_closer(c: char) -> bool {
    matches!(c, '"' | '\'' | '”' | '’' | '»' | ')' | ']' | '*' | '_' | '`')
}

fn is_stop(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '…')
}

/// Whether the full stop after `before` belongs to an abbreviation, an initial
/// ("U.S.", "J. Smith") or a list number at the start of a line ("2. ").
fn is_abbreviation(before: &str) -> bool {
    let start = before.rfind(char::is_whitespace).map_or(0, |i| {
        i + before[i..].chars().next().map_or(0, char::len_utf8)
    });
    let word = before[start..].trim_start_matches(|c: char| !c.is_alphanumeric());
    let at_line_start = before[..start].trim_end_matches([' ', '\t']).chars().next_back().is_none_or(|c| c == '\n');
    if at_line_start && !word.is_empty() && word.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    let initials = word.split('.').all(|p| p.chars().count() == 1 && p.chars().all(char::is_alphabetic));
    initials || ABBREVIATIONS.iter().any(|a| word.eq_ignore_ascii_case(a))
}

/// Byte index just past the last full sentence (closing quotes included), or
/// `None` when the text has none. When unsure it picks an earlier sentence, so
/// trimming never leaves a new half sentence.
fn last_sentence_end(text: &str) -> Option<usize> {
    let mut last = None;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if !is_stop(c) {
            continue;
        }
        let mut end = i + c.len_utf8();
        let mut only_a_full_stop = c == '.';
        while let Some(&(j, n)) = chars.peek() {
            if !is_stop(n) && !is_closer(n) {
                break;
            }
            only_a_full_stop = false;
            end = j + n.len_utf8();
            chars.next();
        }
        let after = &text[end..];
        if !after.chars().any(char::is_alphanumeric) {
            last = Some(end); // only stray marks are left
            break;
        }
        if after.chars().next().is_some_and(|n| !n.is_whitespace()) {
            continue; // "0.9", "example.com"
        }
        let next = after.trim_start();
        let new_line = after[..after.len() - next.len()].contains('\n');
        if !next.is_empty() && !new_line {
            // `"We go!" said…`, "Inc. shares"
            if next.chars().next().is_some_and(char::is_lowercase) {
                continue;
            }
            if only_a_full_stop && is_abbreviation(&text[..i]) {
                continue;
            }
        }
        last = Some(end);
    }
    last
}

/// The text ends in a list item; those are often written without a full stop.
fn ends_in_list_item(text: &str) -> bool {
    let line = text.rsplit('\n').next().unwrap_or("").trim_start();
    if line.starts_with(['-', '•', '*']) && line.chars().nth(1).is_some_and(char::is_whitespace) {
        return true;
    }
    let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
    rest.len() < line.len() && (rest.starts_with(". ") || rest.starts_with(") "))
}

/// Whether `text` stops mid-sentence: words are left after its last full sentence.
/// Leftover marks alone (a stray `"`) are not a cut; an empty field is not either.
fn is_cut_off(text: &str) -> bool {
    let text = text.trim_end();
    !ends_in_list_item(text)
        && text[last_sentence_end(text).unwrap_or(0)..].chars().any(char::is_alphanumeric)
}

/// `text` up to its last full sentence. A cut text without one keeps its words and
/// ends in "…": half a thought marked as such beats an empty section.
fn trim_to_sentence(text: &str) -> String {
    let body = text.trim_end();
    if ends_in_list_item(body) {
        return body.to_string();
    }
    match last_sentence_end(body) {
        Some(end) => body[..end].to_string(),
        None if is_cut_off(body) => {
            let words = body.trim_end_matches(|c: char| !c.is_alphanumeric() && !matches!(c, ')' | '%'));
            format!("{words}…")
        }
        None => body.to_string(),
    }
}

/// Names of the story's prose fields that stop mid-sentence.
pub(super) fn cut_fields(story: &SummarizedStory) -> Vec<&'static str> {
    [
        ("summary", &story.summary),
        ("why_it_matters", &story.why_it_matters),
        ("what_to_watch", &story.what_to_watch),
    ]
    .into_iter()
    .filter(|(_, text)| is_cut_off(text))
    .map(|(name, _)| name)
    .collect()
}

/// The story with each prose field ending at a full sentence.
pub(super) fn mend(mut story: SummarizedStory) -> SummarizedStory {
    for field in [&mut story.summary, &mut story.why_it_matters, &mut story.what_to_watch] {
        *field = trim_to_sentence(field);
    }
    story
}

/// Of two answers that both have a cut field, the one with fewer, else the one
/// that keeps more text once mended.
pub(super) fn better_of(first: SummarizedStory, second: SummarizedStory) -> SummarizedStory {
    let (cut_a, cut_b) = (cut_fields(&first).len(), cut_fields(&second).len());
    let kept = |s: &SummarizedStory| s.summary.len() + s.why_it_matters.len() + s.what_to_watch.len();
    let (a, b) = (mend(first), mend(second));
    if cut_b < cut_a || (cut_b == cut_a && kept(&b) > kept(&a)) { b } else { a }
}

/// Added to the request when asking again; names the usual cause.
pub(super) fn ask_again_note(fields: &[&str]) -> String {
    format!(
        "\n\nA previous answer broke off mid-sentence in: {}. Finish every sentence. Inside the JSON text, put quoted words in single quotes ('like this'), never in double quotes.",
        fields.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUMMARY: &str = "The Bank of Italy confirmed a projected GDP growth of 0.9% while raising inflation estimates due to volatile energy prices. The central bank highlights the risk of a market correction triggered by a slowdown or";
    const WHY: &str = "As a tech founder, this report signals a critical inflection point for your industry. The Bank of Italy explicitly identifies an";
    const WATCH: &str = "Watch for Italian government policy responses. Track venture capital funding trends in Europe versus the US to see if the";

    #[test]
    fn the_bank_of_italy_story_is_cut_and_trimmed() {
        for (text, end) in [(SUMMARY, "volatile energy prices."), (WHY, "for your industry."), (WATCH, "policy responses.")] {
            assert!(is_cut_off(text), "{text}");
            let trimmed = trim_to_sentence(text);
            assert!(trimmed.ends_with(end), "{trimmed}");
            assert!(!is_cut_off(&trimmed));
        }
    }

    #[test]
    fn other_cuts_seen_in_the_briefings_are_found() {
        for text in [
            "It adds identity tools. The rationale centers on building what CrowdStrike describes as",
            "The app asks once. This",
            "The government is open to correcting the national budget (",
            "It cost $17 billion. Musk described it as \"",
            "Three things follow. Key points:",
        ] {
            assert!(is_cut_off(text), "{text}");
        }
    }

    #[test]
    fn finished_text_is_left_exactly_as_it_is() {
        for text in [
            "",
            "Growth is 0.9%.",
            "Will it hold?",
            "He said: \"We are ready.\"",
            "It closed (after a vote).",
            "**It matters.**",
            "Wait and see…",
            "It sells in the U.S.",
            "Para one.\n\nPara two!",
            "Monitor:\n- Fed meeting in March\n- Jobs report",
            "Monitor:\n1. Fed meeting in March\n2. Jobs report",
            "Perché è così.",
        ] {
            assert!(!is_cut_off(text), "{text}");
            assert_eq!(trim_to_sentence(text), text);
        }
    }

    #[test]
    fn stray_marks_after_the_last_sentence_go_without_counting_as_a_cut() {
        for (text, want) in [
            ("Systems stay intact.\n\n\"", "Systems stay intact."),
            ("\"It is central to scalability.\",", "\"It is central to scalability.\""),
        ] {
            assert!(!is_cut_off(text));
            assert_eq!(trim_to_sentence(text), want);
        }
    }

    #[test]
    fn a_full_stop_inside_a_sentence_is_not_its_end() {
        for (text, want) in [
            ("Rates rose. The U.S. Treasury said that", "Rates rose."),
            ("Rates rose. Then Dr. Rossi of the", "Rates rose."),
            ("Rates rose. Apple Inc. shares and", "Rates rose."),
            ("Rates rose. Chips from J. Smith and", "Rates rose."),
            ("Rates rose. Growth of 2.5 and", "Rates rose."),
            ("Rates rose. \"We go!\" said the", "Rates rose."),
            ("Rates rose. Then:\n2. Check the rates and\nthe", "Rates rose."),
            ("Growth ended in 2026. The next", "Growth ended in 2026."),
            ("\"Rates rose.\" The bank", "\"Rates rose.\""),
        ] {
            assert_eq!(trim_to_sentence(text), want);
        }
    }

    #[test]
    fn a_cut_text_with_no_full_sentence_keeps_its_words() {
        assert_eq!(trim_to_sentence("Rome is open to correcting the budget ("), "Rome is open to correcting the budget…");
        assert_eq!(trim_to_sentence("The bank identifies an"), "The bank identifies an…");
        assert!(!is_cut_off("The bank identifies an…"));
    }
}
