//! Whether a sports story names a South Florida team or place.
//!
//! Local10's site-wide feed files the AP's national sports copy under
//! `/sports/`, next to the odd wire story about a Miami team. The names here are
//! read in the feed's own title and summary, so one that could as well be
//! somewhere else counts only in the form that settles it:
//!
//! - "South Florida" is, in sports copy, usually the university in Tampa.
//! - "Panthers", "Hurricanes" and "Canes" are also Carolina's or Pittsburgh's
//!   teams; stories about the University of Miami say "Miami".
//! - Hollywood, Sunrise, Jupiter and the like need ", Fla." after them.
//! - Miami University is in Ohio.

use std::sync::LazyLock;

use regex::Regex;

/// Names that hold a South Florida word but are about somewhere or something else.
static ELSEWHERE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\bMiami(?:\s+University)?(?:\s*\(\s*(?:Ohio|OH|O\.)\s*\)|\s+of\s+Ohio\b)|\bMiami\s+(?:University\b|RedHawks\b)|\bBrisbane\s+Heat\b|\bHeat\s+(?:waves?|index|advisor(?:y|ies)|warnings?|strokes?|exhaustion|illness(?:es)?|domes?)\b",
    )
    .expect("valid regex")
});

/// Teams, venues and places that are only in South Florida.
static NAMES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?ix)\b(?:
            Miami | Dolphins | Marlins
            | Florida\s+(?:Panthers|Atlantic|International) | FIU | FAU | Nova\s+Southeastern
            | Hard\s+Rock\s+Stadium | Kaseya\s+Center | loanDepot\s+Park | Amerant\s+Bank\s+Arena
            | Broward | Palm\s+Beach | (?:Fort|Ft\.?)\s+Lauderdale | Boca\s+Raton | Coral\s+(?:Gables|Springs)
            | Hialeah | Doral | Pompano\s+Beach | Delray\s+Beach | Boynton\s+Beach | Hallandale
            | Key\s+(?:West|Biscayne|Largo) | Florida\s+Keys | Biscayne\s+Bay
            | (?:Hollywood|Sunrise|Homestead|Jupiter|Weston|Davie|Plantation|Pembroke\s+Pines|Miramar|Aventura)
              ,\s+(?:Fla\b|FL\b|Florida\b)
        )\b",
    )
    .expect("valid regex")
});

/// The Heat, which other copy may name without "Miami" ("a triple-double against
/// Heat"). Case matters: "in the heat" is the weather.
static HEAT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bHeat\b").expect("valid regex"));

/// Whether `text` names a South Florida team, venue or place.
pub(super) fn is_named_in(text: &str) -> bool {
    let text = ELSEWHERE.replace_all(text, " ");
    NAMES.is_match(&text) || HEAT.is_match(&text)
}

#[cfg(test)]
mod tests {
    use super::is_named_in;

    #[test]
    fn teams_and_places_count() {
        for text in [
            "Mensah throws for 338 yards and 3 TDs, No. 6 Miami rolls past Central Michigan 52-3",
            "Klay Thompson joins Heat, set to team up alongside newly acquired Giannis Antetokounmpo",
            "LeBron James can still 'dust off the cape' for 76ers and stars with super triple-double against Heat",
            "Willis leads Dolphins’ comeback",
            "Marlins' bullpen holds on",
            "Inter Miami draws 2-2 with Nashville",
            "Florida Panthers sign a goalie",
            "SUNRISE, Fla. (AP) — Sam Reinhart scored twice.",
            "HOLLYWOOD, Fla. (AP) — A title bout is set.",
            "PALM BEACH GARDENS, Fla. (AP) — The Cognizant Classic starts Thursday.",
            "FAU hires a coach",
            "Miami (Ohio) falls 41-7 at Miami",
            "Miami, Ohio State to meet in the Cotton Bowl",
        ] {
            assert!(is_named_in(text), "{text}");
        }
    }

    #[test]
    fn lookalikes_do_not_count() {
        for text in [
            "Panthers make a statement with dominant victory. Bryce Young and the Carolina Panthers",
            "Carolina Hurricanes beat the Rangers",
            "South Florida upsets Boise State behind Bulls' ground game",
            "Jadan Baugh and No. 21 Florida run roughshod over 4th-ranked Ole Miss",
            "TAMPA, Fla. (AP) — Baker Mayfield threw more downfield blocks than he had completions.",
            "Miami (Ohio) beats Toledo for the MAC title",
            "Miami of Ohio wins again",
            "Miami RedHawks stay unbeaten",
            "Brisbane Heat win the Big Bash",
            "Heat wave moves the marathon to dawn",
            "Runners struggle in the heat",
            "Weston McKennie scores for Juventus",
            "Stars from Hollywood at the Lakers game",
            "Boca Juniors held by River Plate",
            "",
        ] {
            assert!(!is_named_in(text), "{text}");
        }
    }
}
