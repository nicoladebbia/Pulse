//! Paid content that publishers carry in their news feeds: advertorials such as
//! The Register's IBM-sponsored features (`/2026/12/15/sponsored-ai-agents-…/`,
//! titled like a news story). Such an entry is dropped before it is handed to a
//! run, so it never becomes a briefing card.
//!
//! The rules are kept narrow, on purpose: a story ABOUT sponsorship (a "sponsored
//! visa", "state-sponsored hackers") must stay. Only the publisher's own labels
//! count: a link path segment that is or starts with `sponsored`, a byline or a
//! category that says sponsored, or a title that opens with a sponsored tag.

/// A link whose path has a segment `sponsored`, `sponsored-…` or `sponsored_…`
/// (any case). Only the path is read: a host or query that says "sponsored"
/// does not count, and neither does a word that merely contains it
/// (`/state-sponsored-hackers/`).
pub fn is_sponsored_link(link: &str) -> bool {
    let Ok(parsed) = url::Url::parse(link) else {
        return false;
    };
    parsed.path().split('/').any(|segment| {
        let s = segment.to_ascii_lowercase();
        s == "sponsored"
            || s.starts_with("sponsored-")
            || s.starts_with("sponsored_")
            || s.starts_with("sponsored.")
    })
}

/// A byline or category that says the piece is paid: "Sponsored", "Sponsored by
/// IBM", "Sponsored content", "Sponsored Post". Only a label that starts with the
/// word counts, so an author name or tag that mentions it in passing stays.
pub fn is_sponsored_label(label: &str) -> bool {
    let l = label.trim().to_lowercase();
    l == "sponsored"
        || l.starts_with("sponsored ")
        || l.starts_with("sponsored:")
        || l.starts_with("sponsored by")
        || l == "paid post"
        || l == "paid content"
}

/// A title or summary that opens with a sponsored tag: "Sponsored: …",
/// "[Sponsored] …", "(Sponsored) …", "Sponsored content: …", "SPONSORED FEATURE:
/// …", "Sponsored Post - …". The tag must be followed by a separator, so a
/// headline that starts with the words as part of a sentence ("Sponsored visas
/// fall", "Sponsored posts surge on TikTok") stays.
pub fn is_sponsored_title(title: &str) -> bool {
    let t = title.trim_start().to_lowercase();
    if t.starts_with("[sponsored]") || t.starts_with("(sponsored)") {
        return true;
    }
    ["sponsored content", "sponsored post", "sponsored feature", "sponsored article", "sponsored"]
        .iter()
        .any(|tag| {
            t.strip_prefix(tag).is_some_and(|rest| {
                let trimmed = rest.trim_start();
                // A dash only counts with a space before it: "Sponsored-content
                // rules" is a compound word, not a tag.
                let spaced = trimmed.len() < rest.len();
                [':', '：', '|'].iter().any(|sep| trimmed.starts_with(*sep))
                    || (spaced && ['-', '–', '—'].iter().any(|sep| trimmed.starts_with(*sep)))
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_sponsored_feature_link_is_sponsored() {
        for link in [
            "https://www.theregister.com/ai-and-ml/2026/12/15/sponsored-ai-agents-be-prepared-to-fail/",
            "https://www.theregister.com/2026/12/10/Sponsored-Cloud-Costs/",
            "https://example.com/sponsored/the-future-of-storage",
            "https://example.com/news/sponsored_partner_piece.html",
            "https://example.com/sponsored.html",
        ] {
            assert!(is_sponsored_link(link), "{link}");
        }
    }

    #[test]
    fn links_that_only_mention_sponsorship_stay() {
        for link in [
            "https://www.theregister.com/2026/12/15/state-sponsored-hackers-hit-utilities/",
            "https://example.com/news/2026/12/15/sponsorship-deal/",
            "https://sponsored.example.com/news/story/",
            "https://example.com/news/story?utm=sponsored-link",
            "https://example.com/news/unsponsored-review/",
            "not a url",
            "",
        ] {
            assert!(!is_sponsored_link(link), "{link}");
        }
    }

    #[test]
    fn sponsored_bylines_and_categories() {
        for label in [
            "Sponsored",
            "Sponsored by IBM",
            "  sponsored content ",
            "Sponsored: Dell",
            "SPONSORED POST",
            "Paid Post",
        ] {
            assert!(is_sponsored_label(label), "{label}");
        }
        for label in [
            "Thomas Claburn",
            "Security",
            "State-sponsored attacks",
            "Unsponsored",
            "Sponsorship",
            "",
        ] {
            assert!(!is_sponsored_label(label), "{label}");
        }
    }

    #[test]
    fn sponsored_title_tags() {
        for title in [
            "Sponsored: The hidden risks of AI agents",
            "[Sponsored] Why your backups fail",
            "(Sponsored) Cloud costs explained",
            "Sponsored content: Five ways to save",
            "Sponsored Post - Meet the new laptop",
            "SPONSORED FEATURE: Getting the business ready",
        ] {
            assert!(is_sponsored_title(title), "{title}");
        }
        for title in [
            "AI agents: be prepared to fail",
            "Sponsored visas fall to a ten-year low",
            "State-sponsored hackers hit utilities",
            "Sponsorship deals lift club revenue",
            "Sponsored posts surge on TikTok",
            "Sponsored content rules tightened by FTC",
            "Sponsored features are coming to Threads",
            "Sponsored content is everywhere now",
            "Sponsored-content rules tightened",
            "",
        ] {
            assert!(!is_sponsored_title(title), "{title}");
        }
    }
}
