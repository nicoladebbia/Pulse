//! Headlines that say a price or spread shot up while the source says it did not.
//!
//! Seen in two ANSA cards of December 2026: "BTP-Bund Spread Surges Past 107 Points"
//! over a day the article calls "poco mosso" (story 122580), and "European Gas Prices
//! Spike to €67/MWh" over futures that "cedono il 4,14%" (118815).
//! `client::summarize_twice` asks once more when [`found`] finds one, quoting the source.
//!
//! The check is narrow, because a false alarm would talk the model out of a true
//! headline. The headline needs a surge word right next to one of [`FAMILIES`]; the
//! source needs a sentence where the same one falls or stands still now (not "since the
//! start of the month", not "after" something), and no sentence where it may be
//! rising. Shares and market indices are left out: their stories mix many movers.

use super::SummarizedStory;
use regex::Regex;
use std::sync::LazyLock;

fn pattern(p: &str) -> Option<Regex> {
    Regex::new(&format!("(?i){p}")).ok()
}

/// What can be followed from the headline into the source: how the headline names it,
/// and how an English or Italian source does.
const FAMILIES: &[(&str, &str)] = &[
    (r"(?:gas|ttf|gasoline)", r"\b(?:gas|ttf|gasoline|metano|benzina)\b"),
    (r"(?:oil|crude|brent|wti)", r"\b(?:oil|crude|brent|wti|petrolio|greggio)\b"),
    (r"spreads?", r"\b(?:spreads?|differenziale)\b"),
    (r"yields?", r"\b(?:yields?|rendiment[oi])\b"),
    (r"gold", r"\b(?:gold|bullion|oro)\b"),
    (r"silver", r"\b(?:silver|argento)\b"),
    (r"copper", r"\b(?:copper|rame)\b"),
    (r"(?:bitcoin|btc)", r"\b(?:bitcoin|btc)\b"),
    (r"(?:ethereum|ether|eth)", r"\b(?:ethereum|ether|eth)\b"),
];

const SURGE: &str = r"(?:surg(?:es?|ed|ing)|spik(?:es?|ed|ing)|soar(?:s|ed|ing)?|skyrocket(?:s|ed|ing)?|jump(?:s|ed|ing)?|leap(?:s|ed|t|ing)?|rall(?:y|ies|ied|ying))";
/// What may stand between the name and the surge: "Gas Futures Prices Sharply Surge",
/// but not "Gas Car Sales Surge" or "Oil Stocks Rally".
const PRICE_WORDS: &str = r"(?:(?:crude|futures?|spot|benchmark|contracts?|prices?|rates?|costs?|again|sharply|briefly) ){0,4}";

/// Per family: the surge in a headline, and the family in the source.
static FAMILY: LazyLock<Vec<(Regex, Regex)>> = LazyLock::new(|| {
    FAMILIES
        .iter()
        .filter_map(|(headline, source)| {
            let before = format!(r"\b{headline} {PRICE_WORDS}{SURGE}\b");
            let after = format!(r"\b{SURGE} in (?:[\w-]+ ){{0,2}}{headline}(?: (?:futures|prices?|costs?)| *$)");
            Some((pattern(&format!("(?:{before}|{after})"))?, pattern(source)?))
        })
        .collect()
});

struct Words {
    /// A headline whose surge is over, only possible, or measured over a longer time.
    other_surge: Regex,
    tags: Regex,
    down: Regex,
    /// A clause that goes on about the subject before it: "…, archiviando la giornata
    /// poco mosso", "…, down 2% at 63 euros".
    goes_on: Regex,
    up: Regex,
    /// Rises that are often something else's ("alla crescita delle esportazioni").
    up_noun: Regex,
    /// Italian "sale" is a rise, English "sale" is not.
    up_italian: Regex,
    day_before: Regex,
    longer_time: Regex,
    /// Words that start a clause about something else or something earlier.
    joints: Regex,
    background: Regex,
    /// Something else that moves next to the name ("oil output fell"), or a negation.
    not_the_price: Regex,
}

const DOWN: &str = r"(?:flat|little changed|barely (?:moved|changed)|steady|stable|unchanged|fell|falls?|falling|drop(?:s|ped|ping)?|declin(?:es?|ed|ing)|slid(?:es?|ing)?|slip(?:s|ped|ping)?|plung(?:es?|ed|ing)|tumbl(?:es?|ed|ing)|sinks?|sank|eas(?:es?|ed|ing)|dip(?:s|ped|ping)?|retreat(?:s|ed|ing)?|narrow(?:s|ed|ing)?|down|lower|poco moss[oaie]|(?:in |quasi )?stabil[ei]|invariat[oaie]|piatt[oaie]|(?:in )?(?:\w+ )?(?:calo|ribasso|flessione)|cal[ao]|calano|ced(?:e|ono)|scend(?:e|ono)|sces[oaie]|perd(?:e|ono)|arretra(?:no)?|scivola(?:no)?|croll(?:a|ano|o)|si (?:restringe|riduce))";

static WORDS: LazyLock<Option<Words>> = LazyLock::new(|| {
    Some(Words {
        other_surge: pattern(
            r"\b(?:fad\w+|eas(?:es?|ed|ing)|cool\w*|ends?|ended|halt\w*|paus\w+|stall\w*|revers\w+|retreat\w*|slump\w*|drop\w*|falls?|fell|falling|declin\w+|dip\w*|down|flat|steady|could|may|might|would|will|if|fears?|risks?|warn\w*|forecast\w*|expected|no|not|before|after \w*day|yesterday|since|weekly|monthly|yearly|annual\w*|ytd|year-to-date|year-over-year|(?:this|last|past|a|per|the|in|for|of) (?:\w+ )?(?:weeks?|months?|quarters?|years?|decades?|20\d\d))\b",
        )?,
        tags: pattern(r"<[^>]*(?:>|$)|&\w+;|&#\d+;")?,
        down: pattern(&format!(r"\b{DOWN}\b|(?:^|[\s(])[-−–]\d[\d.,]*\s?%"))?,
        goes_on: pattern(&format!(
            r"^(?:(?:e|ed|and|but|ma) )?(?:\w+[ae]ndo\b|(?:closing|ending|trading|finishing)\b|{DOWN}(?:$| (?:a|at|to|by|of|di|del|dell|dello|from|on|oggi|today)\b| [\d$€]))"
        ))?,
        up: pattern(
            r"\b(?:ris(?:es?|en|ing)|rose|gain(?:s|ed|ing)|surg\w+|soar\w*|jump\w*|spik\w+|climb\w*|up|higher|highs?|highest|rall(?:y|ies|ied|ying)|record|advanc\w+|leap\w*|increas(?:es|ed|ing)|grew|grow(?:s|ing)?|rebound\w*|skyrocket\w*|doubl\w+|tripl\w+|widen\w*|surpass\w*|exceed\w*|salgono|salit[oaie]|salendo|risal\w+|(?:in|al) (?:\w+ )?(?:rialzo|aumento|crescita|salita|progresso|recupero)|cresc(?:e|ono|iut\w)|aument(?:a|ano|at\w)|vol(?:a|ano|at\w)|corr(?:e|ono)|corsa|balz\w+|rimbalz\w+|guadagn\w+|schizz\w+|impenn\w+|rincar\w+|avanz\w+|allung\w+|allarg\w+|ampli(?:a|ano|at\w)|super(?:a|ano|at\w)|massim[oi]|fiammata)\b|(?:^|[\s(])\+\s?\d[\d.,]*\s?%",
        )?,
        up_noun: pattern(r"\b(?:gain|rise|increase|growth|rialz[oi]|aument[oi]|crescita|salita)\b")?,
        up_italian: pattern(r"\bsale\b")?,
        day_before: pattern(r"\b(?:vigilia|ieri|yesterday|(?:previous|prior) (?:day|session)|seduta precedente)\b")?,
        longer_time: pattern(
            r"\b(?:(?:da|dall|dall['’]) ?inizio|(?:nell|negli|nelle|nei)['’ ]?ultim\w+|(?:in|nel|nell['’]) ?(?:un |una |questo |questa )?(?:mese|anno|settimana|trimestre)|su base \w+|rispetto al(?:lo|l['’])? ?(?:20\d\d|scorso|mese|anno)|(?:this|last|past|previous|prior|a|the) (?:\w+ )?(?:weeks?|months?|quarters?|years?)|so far|since|earlier|recent(?:ly)?|year-on-year|year-over-year|weekly|monthly|annual\w*|nel 20\d\d|in 20\d\d)\b",
        )?,
        joints: pattern(
            r",\s+|\s[-–—]\s|\s(?:con|mentre|dopo|nonostante|malgrado|grazie|ma|with|as|while|whereas|after|following|despite|amid|but|before|prima)\s",
        )?,
        background: pattern(r"^\s*(?:dopo|after|following|prima|before)\s*$")?,
        not_the_price: pattern(
            r"\b(?:non|not|no|never|without|senza|production|output|demand|suppl(?:y|ies)|stocks?|stockpiles|shares?|inventor(?:y|ies)|reserves|exports?|imports?|sales|consumption|miners?|producers|produzione|domanda|offerta|scorte|riserve|esportazioni|importazioni|consumi|vendite|titoli|azioni|bors[ae]|forniture|if|will|could|may|might|would|se)\b",
        )?,
    })
});

/// The source in sentences. A colon ends one too ("Article text: …"); a full stop
/// inside a number does not.
fn sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let before_space = chars.peek().is_none_or(|(_, next)| next.is_whitespace());
        if c == '\n' || (matches!(c, '.' | '!' | '?' | ':' | ';') && before_space) {
            out.push(text[start..i].trim());
            start = i + c.len_utf8();
        }
    }
    out.push(text[start..].trim());
    out.retain(|s| !s.is_empty());
    out
}

/// A sentence's clauses, each with whether it tells what came before the news ("dopo …").
fn clauses<'a>(sentence: &'a str, words: &Words) -> Vec<(&'a str, bool)> {
    let mut out = Vec::new();
    let (mut start, mut background) = (0, false);
    for joint in words.joints.find_iter(sentence) {
        out.push((sentence[start..joint.start()].trim(), background));
        start = joint.end();
        background = words.background.is_match(joint.as_str());
    }
    out.push((sentence[start..].trim(), background));
    out
}

/// A headline's surge that its source contradicts.
#[derive(Debug, PartialEq)]
pub(super) struct Contradiction {
    /// "Gas Prices Spike"
    pub surge: String,
    /// The source's sentence that says otherwise.
    pub source: String,
}

/// The source's sentence that says the `name`d price falls or stands still, unless
/// another one may say that it rises.
fn says_otherwise(source: &str, italian: bool, name: &Regex, words: &Words) -> Option<String> {
    let mut quote = None;
    for sentence in sentences(source) {
        let named = FAMILY.iter().filter(|(_, family)| family.is_match(sentence)).count();
        let ours = name.is_match(sentence);
        if named > 0 && !ours {
            continue; // about another price
        }
        let longer_time = words.longer_time.is_match(sentence);
        let mut follows = false;
        for (clause, background) in clauses(sentence, words) {
            let in_clause = name.is_match(clause);
            let another = !in_clause && FAMILY.iter().any(|(_, family)| family.is_match(clause));
            let up = words.up.is_match(clause)
                || (italian && words.up_italian.is_match(clause))
                || (in_clause && words.up_noun.is_match(clause));
            if up && !another && !words.day_before.is_match(clause) {
                return None;
            }
            let about_it = in_clause || (follows && named == 1 && words.goes_on.is_match(clause));
            if about_it
                && !background
                && !longer_time
                && quote.is_none()
                && words.down.is_match(clause)
                && !words.not_the_price.is_match(clause)
                && !words.day_before.is_match(clause)
            {
                quote = Some(sentence.to_string());
            }
            follows = in_clause;
        }
    }
    quote
}

/// The surge in the story's headline that the source given to the model denies.
pub(super) fn found(story: &SummarizedStory) -> Option<Contradiction> {
    let words = WORDS.as_ref()?;
    let article = &story.article;
    let headline = story.headline.replace(['\u{2010}', '\u{2011}'], "-");
    let mut source = None;
    for part in headline.split([';', ':', ',', '–', '—']) {
        if words.other_surge.is_match(part) {
            continue;
        }
        for (surge, name) in FAMILY.iter() {
            let Some(surge) = surge.find(part) else { continue };
            let source = source.get_or_insert_with(|| {
                let text = format!("{}\n{}", article.title, article.content_snippet);
                words.tags.replace_all(&text, " ").replace('\u{a0}', " ")
            });
            if let Some(quote) = says_otherwise(source, article.language == "it", name, words) {
                return Some(Contradiction { surge: surge.as_str().trim().to_string(), source: quote });
            }
        }
    }
    None
}

/// Added to the request when asking again.
pub(super) fn ask_again_note(wrong: &Contradiction) -> String {
    format!(
        "\n\nThe headline of a previous answer says '{}', but the source says: '{}'. Read again which way the price or spread moved in the session the source reports, and write the headline and the summary with that direction: a level that is reached or passed is not a rise, and a day of little change is reported as little changed. Do not call it a surge, spike, jump, rally or widening unless the source does.",
        wrong.surge, wrong.source
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn story(language: &str, title: &str, snippet: &str, headline: &str) -> SummarizedStory {
        serde_json::from_value(serde_json::json!({
            "article": {"title": title, "url": "u", "source_name": "ANSA", "source_url": "s", "published_at": null,
                "content_snippet": snippet, "sector": "italy", "feed_id": "f", "language": language},
            "headline": headline, "summary": "", "key_facts": [], "why_it_matters": "", "what_to_watch": "",
            "importance_score": 5, "sentiment": null, "novelty": null, "event_type": null,
        }))
        .expect("story")
    }

    fn check(language: &str, title: &str, snippet: &str, headline: &str) -> Option<(String, String)> {
        found(&story(language, title, snippet, headline)).map(|c| (c.surge, c.source))
    }

    #[test]
    fn every_pattern_compiles() {
        assert_eq!(FAMILY.len(), FAMILIES.len());
        assert!(WORDS.is_some());
    }

    #[test]
    fn a_surge_the_source_denies_is_found() {
        // Story 122580.
        assert_eq!(
            check(
                "it",
                "Lo spread tra Btp e Bund chiude sopra i 107 punti",
                "Il rendimento del decennale italiano è stabile al 4,36%\n\nArticle text: Lo spread tra Btp e Bund chiude sopra i 107 punti, archiviando la giornata poco mosso. Stabile anche il rendimento del decennale italiano al 4,36 per cento.",
                "Italian BTP-Bund Spread Surges Past 107 Points Amid Market Volatility",
            ),
            Some((
                "Spread Surges".into(),
                "Lo spread tra Btp e Bund chiude sopra i 107 punti, archiviando la giornata poco mosso".into()
            ))
        );
        // Story 118815.
        assert_eq!(
            check(
                "it",
                "Il gas di nuovo sui livelli dello scorso mese di agosto a 67 euro",
                "I contratti future sul mese di gennaio cedono oltre il 4% al Ttf di Amsterdam\n\nArticle text: Ritorna sui livelli dello scorso mese di agoosto il gas naturale sulla piazza Ttf di Amsterdam dopo il rimbalzo della vigilia. I contratti future sul mese di gennaio cedono il 4,14% a 67,2 euro al MWh dopo che ilpresidente Usa Donald trump ha escluso un imminente attacco all'Iran. Da inizio mese il prezzo del gas è sceso di quasi il 20% grazie a temperature più miti della media in Europa, alla crescita delle esportazioni di Gnl dagli Usa e alla minor domanda registrata in Asia.",
                "European Gas Prices Spike to €67/MWh on Iran Geopolitics",
            ),
            Some((
                "Gas Prices Spike".into(),
                "I contratti future sul mese di gennaio cedono oltre il 4% al Ttf di Amsterdam".into()
            ))
        );
        for (language, title, snippet, headline) in [
            ("it", "Il prezzo del gas è in calo a 63,91 euro", "Ad Amsterdam le quotazioni sono in flessione dello 0,2%", "Gas Futures Soar to €63.91"),
            ("it", "Petrolio in lieve flessione, Wti a 80 dollari", "", "Markets Wait; Oil Prices Jump to $80"),
            ("it", "Oro a 3.572,16 dollari (-1,3%)", "", "Gold Rallies to $3,572"),
            ("en", "Oil little changed at $80 a barrel", "Brent crude was flat on Monday.", "Oil Surges to $80"),
            ("en", "Bitcoin at $51,000", "Bitcoin slipped 2% to $51,000 on Monday.", "Bitcoin Spikes to $51K"),
            ("en", "Copper at $13,000", "Copper closed at $13,000, down 1.5% on the day.", "Surge in Copper Prices Continues"),
        ] {
            assert!(check(language, title, snippet, headline).is_some(), "{headline}");
        }
    }

    #[test]
    fn a_surge_the_source_reports_is_left_alone() {
        for (language, title, snippet, headline) in [
            ("it", "Il prezzo del rame corre (+8%) dopo nuovi dazi imposti dagli Usa", "Pesa anche il calo della produzione del colosso minerario cileno Codelco", "Copper Prices Surge 8% on US Tariffs and Codelco Production Cut"),
            ("it", "Borsa: l'Europa avanti in cauto rialzo, sale il petrolio", "Milano +0,47%, spread stabile a 101 punti, calano il gas e l'euro", "European Markets Rise on Rate Hike Expectations; Oil Surges as G20 Looms"),
            ("it", "Borsa: l'Europa in calo con la corsa del petrolio, Milano -1%", "A Piazza Affari scivolano Stm e Prysmian.", "European Markets Slip as Oil Prices Surge, Milan Index Falls 1%"),
            ("it", "Il prezzo del gas è in rialzo a ridosso dei 76 euro al megawattora", "Ad Amsterdam i contratti Ttf risalgono dai minimi degli ultimi due mesi", "European Gas Prices Surge Near €76/MWh Following LNG Tanker Collision"),
            ("it", "Il prezzo del gas viaggia oltre gli 86 euro al megawattora", "Ad Amsterdam i contratti Ttf segnano un +3,2%", "European Gas Prices Surge Past €86/MWh on TTF Market Volatility"),
            ("en", "Asian shares mostly rise, cheered by a US rally and easing oil prices", "Oil prices fell.", "Asian Shares Surge as Wall Street Rally and Falling Oil Prices Boost Markets"),
            // Up today after a fall, or down over a longer time.
            ("en", "Natural gas at 65 euros", "Gas gained 5% on Monday. Gas fell 20% earlier.", "Gas Prices Spike 5%"),
            ("it", "Il gas a 65 euro", "Da inizio mese il prezzo del gas è sceso del 20%.", "Gas Prices Spike to €65"),
            ("en", "Oil at $88", "Oil trades at $88 after it fell on Friday.", "Oil Prices Surge to $88"),
            // Something else fell or held.
            ("en", "Oil at $88", "Oil output fell in Texas. Milan dropped 1%.", "Oil Prices Surge to $88"),
            ("it", "Il petrolio a 88 dollari", "Spread stabile a 101 punti. Il petrolio a 88 dollari, in calo Stellantis.", "Oil Prices Surge to $88"),
            ("it", "Lo spread si allarga a 109 punti", "Stabile il rendimento.", "BTP-Bund Spread Jumps to 109"),
        ] {
            assert_eq!(check(language, title, snippet, headline), None, "{headline}");
        }
    }

    #[test]
    fn only_a_surge_of_the_price_itself_counts() {
        let flat = "Gas, oil and gold were flat on Monday. Oil was flat. Gas was flat. Gold was flat. Bitcoin was flat.";
        assert!(check("en", "Markets", flat, "Oil Prices Surge").is_some());
        for headline in [
            "Oil Stocks Rally on Merger",
            "Gas Car Sales Surge in China",
            "Oil Price Surge Fades",
            "Oil Prices Could Spike on Hormuz Closure",
            "Gold Rallies 60% This Year",
            "Bitcoin ETF Inflows Surge",
            "Crude Price Drop, Fed Meeting in Focus",
            "Gas Prices Rise 2.7%",
            "Oil Prices Hold Steady",
            "",
        ] {
            assert_eq!(check("en", "Markets", flat, headline), None, "{headline}");
        }
    }

    #[test]
    fn the_english_word_sale_is_not_a_rise() {
        let snippet = "Gold was flat after a sale of reserves.";
        assert!(check("en", "Gold at $3,500", snippet, "Gold Soars to $3,500").is_some());
        assert!(check("it", "Oro stabile", "Poi l'oro sale.", "Gold Soars to $3,500").is_none());
    }
}
