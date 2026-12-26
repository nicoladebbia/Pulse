//! Ages and figures in a headline or summary that the source text does not give.
//!
//! Seen in story 118804 (2026-12-23): "Clint Eastwood Dies at 94" over an ANSA
//! article that names no age, next to two cards with the right one (96). The
//! model fills such a gap from memory. `client::summarize_twice` asks once more
//! when [`unsupported`] finds one, naming the figures.
//!
//! The source is read generously (digits, English and Italian number words, both
//! ways of writing separators, "mila"/"milioni") and the claims narrowly, because
//! a false alarm asks the model to drop a figure that was right. Not checked:
//! years, dates and clock times (often true background), figures that are part of
//! a name ("GPT-6.2", "iOS 18", "Q4") and, in the summary, bare counts below 10
//! (the model counts listed things).

use super::SummarizedStory;

const MONTHS: &[&str] = &[
    "january", "february", "march", "april", "may", "june", "july", "august", "september",
    "october", "november", "december", "jan", "feb", "mar", "apr", "jun", "jul", "aug", "sep",
    "sept", "oct", "nov", "dec",
];

/// A word (letters) or a number (digits with inner separators), and the
/// characters between it and the token before.
struct Token {
    text: String,
    is_number: bool,
    /// Has a capital letter anywhere ("iOS").
    capital: bool,
    gap: String,
}

/// Special spaces and hyphens ("28‑year‑old", "2.8 B€") become plain ones.
fn plain(c: char) -> char {
    match c {
        '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
        c if c.is_whitespace() && c != '\n' => ' ',
        c => c,
    }
}

/// The text with plain spaces and hyphens, and "1\u{202f}600" (a special space
/// between thousands) as "1,600".
fn plain_chars(text: &str) -> Vec<char> {
    let raw: Vec<char> = text.chars().collect();
    let digits = |from: usize| raw[from..].iter().take(4).take_while(|c| c.is_ascii_digit()).count();
    raw.iter()
        .enumerate()
        .map(|(i, c)| {
            let thousands = matches!(c, '\u{a0}' | '\u{2009}' | '\u{202f}')
                && digits(i + 1) == 3
                && (1..=3).contains(&raw[..i].iter().rev().take(4).take_while(|c| c.is_ascii_digit()).count());
            if thousands { ',' } else { plain(*c) }
        })
        .collect()
}

fn tokens(text: &str) -> Vec<Token> {
    let chars = plain_chars(text);
    let mut out = Vec::new();
    let mut gap = String::new();
    let mut i = 0;
    while i < chars.len() {
        let is_number = chars[i].is_ascii_digit();
        if !is_number && !chars[i].is_alphabetic() {
            gap.push(chars[i]);
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len()
            && if is_number {
                chars[i].is_ascii_digit()
                    || (matches!(chars[i], '.' | ',') && chars.get(i + 1).is_some_and(char::is_ascii_digit))
            } else {
                chars[i].is_alphabetic()
            }
        {
            i += 1;
        }
        out.push(Token {
            text: chars[start..i].iter().collect::<String>().to_lowercase(),
            is_number,
            capital: chars[start..i].iter().any(|c| c.is_uppercase()),
            gap: std::mem::take(&mut gap),
        });
    }
    // What follows the last word ("94%") sits in the gap of an empty end token.
    out.push(Token { text: String::new(), is_number: false, capital: false, gap });
    out
}

/// Reads "7,017.5" (`group` = ',') or "7.017,5" (`group` = '.'); `None` when the
/// separators do not fit that style.
fn read_number(text: &str, group: char) -> Option<f64> {
    let point = if group == ',' { '.' } else { ',' };
    let (whole, decimals) = text.split_once(point).unwrap_or((text, ""));
    if decimals.contains(['.', ',']) {
        return None;
    }
    if whole.split(group).skip(1).any(|part| part.len() != 3) {
        return None;
    }
    format!("{}.{decimals}0", whole.replace(group, "")).parse().ok()
}

fn scale(word: &str) -> Option<f64> {
    Some(match word {
        "k" | "mila" | "thousand" => 1e3,
        "m" | "mn" | "mln" | "million" | "millions" | "milione" | "milioni" => 1e6,
        "b" | "bn" | "mld" | "billion" | "billions" | "miliardo" | "miliardi" => 1e9,
        "t" | "tn" | "trillion" | "trillions" | "trilione" | "trilioni" => 1e12,
        _ => return None,
    })
}

/// 0 to 20, the tens and 100, in English and Italian (without accents).
fn small_number_word(word: &str) -> Option<f64> {
    const WORDS: &[(&str, f64)] = &[
        ("zero", 0.0), ("a", 1.0), ("an", 1.0), ("one", 1.0), ("un", 1.0), ("uno", 1.0), ("una", 1.0),
        ("two", 2.0), ("due", 2.0), ("three", 3.0), ("tre", 3.0), ("four", 4.0), ("quattro", 4.0),
        ("five", 5.0), ("cinque", 5.0), ("six", 6.0), ("sei", 6.0), ("seven", 7.0), ("sette", 7.0),
        ("eight", 8.0), ("otto", 8.0), ("nine", 9.0), ("nove", 9.0), ("ten", 10.0), ("dieci", 10.0),
        ("decina", 10.0), ("eleven", 11.0), ("undici", 11.0), ("twelve", 12.0), ("dodici", 12.0),
        ("dozen", 12.0), ("dozzina", 12.0), ("thirteen", 13.0), ("tredici", 13.0), ("fourteen", 14.0),
        ("quattordici", 14.0), ("fifteen", 15.0), ("quindici", 15.0), ("sixteen", 16.0), ("sedici", 16.0),
        ("seventeen", 17.0), ("diciassette", 17.0), ("eighteen", 18.0), ("diciotto", 18.0),
        ("nineteen", 19.0), ("diciannove", 19.0), ("twenty", 20.0), ("venti", 20.0), ("thirty", 30.0),
        ("trenta", 30.0), ("forty", 40.0), ("quaranta", 40.0), ("fifty", 50.0), ("cinquanta", 50.0),
        ("sixty", 60.0), ("sessanta", 60.0), ("seventy", 70.0), ("settanta", 70.0), ("eighty", 80.0),
        ("ottanta", 80.0), ("ninety", 90.0), ("novanta", 90.0), ("cento", 100.0), ("centinaio", 100.0),
        ("mille", 1000.0), ("migliaio", 1000.0),
        ("couple", 2.0), ("both", 2.0), ("coppia", 2.0), ("entrambi", 2.0), ("entrambe", 2.0),
        ("half", 0.5), ("mezzo", 0.5), ("mezza", 0.5), ("metà", 0.5),
    ];
    WORDS.iter().find(|(w, _)| *w == word).map(|(_, v)| *v)
}

/// One written number: "fourteen", "ventotto", "duecentocinquanta", "tremila",
/// and Italian ages ("novantaseienne", "ventenni").
fn number_word(word: &str) -> Option<f64> {
    if let Some(v) = small_number_word(word) {
        return Some(v);
    }
    let age_ending = |word: &str| word.ends_with("enne") || word.ends_with("enni");
    if age_ending(word) {
        let age = &word[..word.len() - 4];
        // The number loses its last vowel before the ending: "vent-enne".
        return ["", "i", "a", "o", "e"].iter().map(|v| format!("{age}{v}"))
            .filter(|number| !age_ending(number))
            .find_map(|number| number_word(&number));
    }
    if let Some(about) = word.strip_suffix("ina") {
        // "una settantina": about seventy
        return ["i", "a"].iter().find_map(|v| small_number_word(&format!("{about}{v}"))).filter(|v| *v >= 15.0);
    }
    if let Some((thousands, after)) = word.split_once("mila").or_else(|| word.strip_prefix("mille").map(|after| ("uno", after))) {
        // "tremila", "duemilacinquecento", "millecinquecento"
        let rest = if after.is_empty() { 0.0 } else { number_word(after)? };
        return number_word(thousands).map(|v| v * 1e3 + rest);
    }
    if let Some((before, after)) = word.split_once("cento") {
        let hundreds = if before.is_empty() { 1.0 } else { small_number_word(before)? };
        let rest = if after.is_empty() { 0.0 } else { number_word(after)? };
        return Some(hundreds * 100.0 + rest);
    }
    const TENS: &[&str] = &["venti", "trenta", "quaranta", "cinquanta", "sessanta", "settanta", "ottanta", "novanta"];
    if let Some(tens) = TENS.iter().find(|t| t[..t.len() - 1] == *word) {
        return small_number_word(tens); // "vent'anni"
    }
    TENS.iter()
        .find_map(|tens| {
            // "vent-uno", "vent-otto" drop the vowel, "venti-due" keeps it.
            let unit = word.strip_prefix(tens).or_else(|| word.strip_prefix(&tens[..tens.len() - 1]))?;
            let v = small_number_word(unit).filter(|v| (1.0..10.0).contains(v))?;
            Some(small_number_word(tens)? + v)
        })
}

/// What a fraction word divides by.
fn fraction_word(word: &str) -> Option<f64> {
    Some(match word {
        "third" | "thirds" | "terzo" | "terzi" => 3.0,
        "quarter" | "quarters" | "fourth" | "fourths" | "quarto" | "quarti" => 4.0,
        "fifth" | "fifths" | "quinto" | "quinti" => 5.0,
        "tenth" | "tenths" | "decimo" | "decimi" => 10.0,
        _ => return None,
    })
}

/// Shares and fractions, also as a percentage: "3 in 10", "uno su cinque",
/// "un quinto", "two thirds", "4 1/2".
fn shares(tokens: &[Token]) -> Vec<f64> {
    let value = |i: usize| {
        let token = tokens.get(i)?;
        if token.is_number { read_number(&token.text, ',') } else { number_word(&token.text) }
    };
    let mut out = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        if let Some(by) = fraction_word(&token.text) {
            let share = i.checked_sub(1).and_then(value).filter(|n| (1.0..by).contains(n)).unwrap_or(1.0) / by;
            out.extend([share, share * 100.0]);
        }
        let Some(part) = value(i).filter(|v| *v >= 1.0) else { continue };
        let word = |n: usize| tokens.get(i + n).map_or("", |t| t.text.as_str());
        let slash = tokens.get(i + 1).is_some_and(|t| t.is_number && t.gap == "/");
        let whole = match (word(1), word(2)) {
            _ if slash => value(i + 1).filter(|v| *v <= 10.0),
            ("out", "of") => value(i + 3),
            ("in" | "su", _) => value(i + 2),
            _ => None,
        };
        if let Some(whole) = whole.filter(|w| *w > part && *w <= 100.0) {
            out.extend([part / whole, part / whole * 100.0]);
            if slash && token.gap == " " {
                out.extend(i.checked_sub(1).and_then(value).map(|n| n + part / whole));
            }
        }
    }
    out
}

/// "the third page" for "page 3".
fn ordinal_word(word: &str) -> Option<f64> {
    Some(match word {
        "first" | "primo" | "prima" => 1.0,
        "second" | "secondo" | "seconda" => 2.0,
        "third" | "terzo" | "terza" => 3.0,
        "fourth" | "quarto" | "quarta" => 4.0,
        "fifth" | "quinto" | "quinta" => 5.0,
        "sixth" | "sesto" | "sesta" => 6.0,
        "seventh" | "settimo" | "settima" => 7.0,
        "eighth" | "ottavo" | "ottava" => 8.0,
        "ninth" | "nono" | "nona" => 9.0,
        "tenth" | "decimo" | "decima" => 10.0,
        _ => return None,
    })
}

/// What a word after a number multiplies it by in the source: also "five hundred",
/// "two decades".
fn source_scale(word: &str) -> Option<f64> {
    scale(word).or(match word {
        "decade" | "decades" | "decennio" | "decenni" => Some(10.0),
        "hundred" | "century" | "centuries" | "secolo" | "secoli" => Some(100.0),
        _ => None,
    })
}

/// The most ways one number is read at a time; real ones have two or three.
const MAX_READINGS: usize = 6;

/// Every value the source text gives, in each way it can be read.
fn source_values(text: &str) -> Vec<f64> {
    // "100{,}000" is how arXiv abstracts write 100,000.
    let text = text.replace(['é', 'è'], "e").replace("{,}", ",");
    let tokens = tokens(&text);
    let mut values = shares(&tokens);
    values.extend(tokens.iter().filter_map(|t| ordinal_word(&t.text)));
    // The last amount with a scale word and where it was: "10 milioni e 840 mila".
    let mut larger: (usize, f64, Vec<f64>) = (0, 1.0, Vec::new());
    // The readings of the number being built and how many words ago it was.
    let mut current: Vec<f64> = Vec::new();
    let mut words_since = 0;
    for (i, token) in tokens.iter().enumerate() {
        if token.is_number {
            current = [',', '.'].iter().filter_map(|g| read_number(&token.text, *g)).collect();
            words_since = 0;
        } else if words_since == 0 && !current.is_empty() && source_scale(&token.text).is_some() {
            let by = source_scale(&token.text).unwrap_or(1.0);
            current.iter_mut().for_each(|v| *v *= by);
            if i - larger.0 <= 3 {
                values.extend(larger.2.iter().flat_map(|l| current.iter().filter(move |c| l > c).map(move |c| l + c)));
            }
            larger = (i, by, current.clone());
        } else if matches!(token.text.as_str(), "a" | "an" | "un" | "una") && matches!(tokens[i + 1].text.as_str(), "half" | "mezzo" | "mezza") {
            words_since += 1; // "two and a half": not a new number
            continue;
        } else if let Some(v) = number_word(&token.text) {
            values.push(v);
            let half = v == 0.5;
            if half {
                values.push(50.0); // "half of its work" for 50%
            }
            if i - larger.0 <= 3 {
                // "un milione e mezzo", "un milione e duecentomila"
                let more = if half { v * larger.1 } else { v };
                values.extend(larger.2.iter().filter(|l| **l > more).map(|l| l + more));
            }
            let mut joined: Vec<f64> = current
                .iter()
                .copied()
                // "ninety-four", "two hundred and fifty", "9 ore e mezza"
                .filter(|c| (half && words_since <= 3)
                    || (words_since <= 1 && ((v < 10.0 && *c >= 20.0 && c % 10.0 == 0.0) || (v < 100.0 && *c >= 100.0 && c % 100.0 == 0.0)
                        || (v < 1000.0 && *c >= 1000.0 && c % 1000.0 == 0.0))))
                .map(|c| c + v)
                .collect();
            if joined.iter().any(|c| *c >= 1000.0) {
                // "two thousand five hundred": the five may start a number of its own
                joined.insert(0, v);
                // "one million, two million, three ..." adds a reading at each step
                joined.truncate(MAX_READINGS);
            }
            if half && !joined.is_empty() {
                values.extend(joined);
            } else if token.text.len() > 2 || current != [0.5] {
                // "half a million" stays half
                current = if joined.is_empty() { vec![v] } else { joined };
                words_since = 0;
            }
        } else {
            words_since += 1;
            if words_since > 3 {
                current.clear();
            }
            continue;
        }
        values.extend(&current);
    }
    values
}

/// The currency a symbol or a word names.
fn currency(word: &str) -> Option<char> {
    Some(match word {
        "$" | "usd" | "dollar" | "dollars" | "dollaro" | "dollari" => '$',
        "€" | "eur" | "euro" | "euros" => '€',
        "£" | "gbp" | "pound" | "pounds" | "sterling" | "sterlina" | "sterline" => '£',
        "¥" | "yen" | "yuan" | "renminbi" => '¥',
        "₹" | "inr" | "rupee" | "rupees" | "rupia" | "rupie" => '₹',
        "franc" | "francs" | "franco" | "franchi" | "chf" => 'f',
        _ => return None,
    })
}

fn currency_symbol(gap: &str) -> Option<char> {
    gap.chars().find_map(|c| currency(c.encode_utf8(&mut [0; 4])))
}

fn currencies(text: &str) -> Vec<char> {
    // "Franco Rossi", "Stadio Franchi" and "Raheem Sterling" are names, not money.
    let is_name = |t: &Token| t.capital && matches!(t.text.as_str(), "franco" | "franchi" | "sterling");
    tokens(text)
        .iter()
        .flat_map(|t| [currency_symbol(&t.gap), currency(&t.text).filter(|_| !is_name(t))])
        .flatten()
        .collect()
}

/// A figure stated in the model's text.
struct Claim {
    /// As written, with its scale word: "94", "38B", "2.9 trillion".
    written: String,
    mantissa: f64,
    value: f64,
    /// How far a source value may be from it and still be the same figure rounded.
    step: f64,
    currency: Option<char>,
    /// The same amount in another currency right beside it, as its place in the
    /// list: "5,000 yuan (about $690)".
    other_currency: Option<usize>,
}

impl Claim {
    /// An amount in a currency the source does not use, while it does name another
    /// one: "$38B" for "30,2 miliardi di sterline". Asked to drop it, the model
    /// wrote "$30.2B", so conversions are left alone.
    fn is_converted(&self, source: &[char]) -> bool {
        self.currency.is_some_and(|c| !source.is_empty() && !source.contains(&c))
    }

    fn is_in(&self, source: &[f64]) -> bool {
        source.iter().any(|s| {
            (s - self.mantissa).abs() < 1e-9 || ((s - self.value).abs() < self.step * 0.999 && *s >= self.value / 2.0)
        })
    }
}

fn claims(text: &str, is_headline: bool) -> Vec<Claim> {
    let tokens = tokens(text);
    let mut out: Vec<Claim> = Vec::new();
    let mut last = 0; // where the last claim was
    for (i, token) in tokens.iter().enumerate() {
        if !token.is_number {
            continue;
        }
        let Some(mantissa) = read_number(&token.text, ',').or_else(|| read_number(&token.text, '.')) else {
            continue; // a version ("18.4.1")
        };
        let next = &tokens[i + 1]; // the end token is never a number
        let before = i.checked_sub(1).map(|j| &tokens[j]);
        let after_before = i.checked_sub(2).map(|j| &tokens[j]);

        // Part of a name, a ratio or a clock time: "GPT-6.2", "Q4", "24/7", "8:1", "300MW", "13th".
        if before.is_some_and(|b| !b.is_number && matches!(token.gap.as_str(), "" | "-"))
            || (before.is_some_and(|b| b.is_number) && matches!(token.gap.as_str(), "/" | ":"))
            || (next.is_number && matches!(next.gap.as_str(), "/" | ":"))
        {
            continue;
        }
        let by = if matches!(next.gap.as_str(), "" | " " | "-") { scale(&next.text) } else { None }
            .filter(|_| next.gap.is_empty() || next.text.len() > 2);
        if next.gap.is_empty() && !next.text.is_empty() && by.is_none() {
            continue;
        }

        // "$38B", "2.8 B€", "6,000 euros", "38 billion dollars"
        let unit = if by.is_some() { tokens.get(i + 2) } else { Some(next) };
        let currency = token.gap.chars().next_back().and_then(|c| currency_symbol(&c.to_string()))
            .or_else(|| unit.and_then(|u| {
                let first = u.gap.trim_start().chars().next();
                first.and_then(|c| currency_symbol(&c.to_string())).or_else(|| if u.gap == " " { currency(&u.text) } else { None })
            }));
        let money = currency.is_some();
        let percent = next.gap.starts_with('%') || (next.gap == " " && matches!(next.text.as_str(), "percent" | "percentage"));
        let age = (next.gap == "-" || next.gap == " ") && next.text.starts_with("year")
            && tokens.get(i + 2).is_some_and(|t| t.text == "old")
            || before.is_some_and(|b| token.gap == " " && matches!(b.text.as_str(), "age" | "aged"));
        let bare = by.is_none() && !money && !percent && !age;
        if bare {
            let is_month = |t: &Token| MONTHS.contains(&t.text.as_str());
            let is_year = |t: &Token| t.is_number && t.text.len() == 4;
            let written_as_year = !token.text.contains([',', '.']) && (1800.0..2100.0).contains(&mantissa);
            let in_date = next.gap == " " && is_month(next)
                || before.is_some_and(is_month)
                // "December 22-24", "22-24 December"
                || (token.gap == "-" && after_before.is_some_and(is_month))
                || (next.is_number && next.gap == "-" && tokens.get(i + 2).is_some_and(is_month))
                // "2026-12-26"
                || (token.gap == "-" && (before.is_some_and(is_year) || after_before.is_some_and(is_year)));
            let in_clock = next.gap == " " && matches!(next.text.as_str(), "am" | "pm" | "a" | "p" | "utc" | "gmt");
            let idiom = before.is_some_and(|b| b.text == "per") || (mantissa == 24.0 && next.text.starts_with("hour"));
            // "iOS 18.4", "Executive Order 14028"; headlines capitalise every word.
            let in_name = !is_headline && token.gap == " "
                && before.is_some_and(|b| b.capital && !b.gap.contains(['.', '!', '?', '\n', ':']) && i > 1);
            let a_count = !is_headline && mantissa < 10.0 && mantissa.fract() == 0.0;
            if written_as_year || in_date || in_clock || idiom || in_name || a_count {
                continue;
            }
        }

        let decimals = token.text.split_once('.').map_or(0, |(_, d)| d.len() as i32);
        let value = mantissa * by.unwrap_or(1.0);
        let mut step = by.unwrap_or(1.0) * 10f64.powi(-decimals);
        // "over 800" for 812
        if by.is_none() && value >= 100.0 && value % 10.0 == 0.0 {
            let zeros = token.text.chars().rev().filter(char::is_ascii_digit).take_while(|c| *c == '0').count();
            step = 10f64.powi(zeros as i32).min(value / 10.0);
        }
        // "nearly 50" for 48, "over 70%" for 72.4%, "over 1,000" for 1,234
        let about = before.is_some_and(|b| matches!(b.text.as_str(), "over" | "nearly" | "almost" | "about" | "around"
            | "roughly" | "approximately" | "some" | "than" | "least" | "under" | "exceeding" | "surpassing"));
        if about && value >= 10.0 && mantissa % 10.0 == 0.0 {
            let zeros = token.text.split('.').next().unwrap_or("").chars().rev().filter(char::is_ascii_digit).take_while(|c| *c == '0').count();
            step = step.max((by.unwrap_or(1.0) * 10f64.powi(zeros as i32)).min(value / 4.0));
        }
        let mut written = token.text.clone();
        if by.is_some() {
            written.push_str(&next.gap);
            written.push_str(&if next.text.len() > 2 { next.text.clone() } else { next.text.to_uppercase() });
        }
        let in_brackets = i - last <= 4 && tokens[last + 1..=i].iter().any(|t| t.gap.contains('('));
        let place = out.len();
        let other_currency = match out.last_mut() {
            Some(before) if in_brackets && currency.is_some() && before.currency.is_some_and(|c| Some(c) != currency) => {
                before.other_currency = Some(place);
                Some(place - 1)
            }
            _ => None,
        };
        last = i;
        out.push(Claim { written, mantissa, value, step, currency, other_currency });
    }
    out
}

/// The words in a link, which the model is given too: ".../manovra-183-milioni-in-3-anni".
/// Only parts written as a phrase, not dates, numbers of an article or coded links.
fn link_words(url: &str) -> String {
    let phrases: Vec<String> = url.split(['/', '?']).filter(|part| part.matches(['-', '_']).count() >= 3 && part.len() < 200)
        .map(|part| part.replace(['-', '_'], " ")).collect();
    phrases.join("\n\n")
}

/// The figures of the headline and the summary that the text the model was given
/// (title, link and snippet, which carries the article text) does not contain, each
/// with its field: "94 in the headline".
pub(super) fn unsupported(story: &SummarizedStory) -> Vec<String> {
    let fields = [("headline", claims(&story.headline, true)), ("summary", claims(&story.summary, false))];
    if fields.iter().all(|(_, claims)| claims.is_empty()) {
        return Vec::new();
    }
    let article = &story.article;
    let text = format!("{}\n\n{}\n\n{}\n\n{}", article.title, article.content_snippet, article.source_name, link_words(&article.url));
    let (source, source_currencies) = (source_values(&text), currencies(&text));
    let mut out: Vec<String> = Vec::new();
    for (field, claims) in fields {
        let supported = |c: &Claim| {
            c.is_in(&source) || c.is_converted(&source_currencies) || c.other_currency.is_some_and(|o| claims[o].is_in(&source))
        };
        for claim in claims.iter().filter(|c| !supported(c)) {
            let named = format!("{} in the {field}", claim.written);
            if !out.contains(&named) {
                out.push(named);
            }
        }
    }
    out
}

/// Added to the request when asking again.
pub(super) fn ask_again_note(figures: &[String]) -> String {
    format!(
        "\n\nA previous answer gave figures that the title and snippet above do not contain: {}. They came from memory and may be wrong. Write the headline and every other field without them, and never put another age, amount or number from memory in their place: a person's age may appear only if the text above states it. The only exception is a figure that is a plain sum or conversion of numbers in the text above. Keep the same length and detail otherwise.",
        figures.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn story(title: &str, snippet: &str, headline: &str, summary: &str) -> SummarizedStory {
        serde_json::from_value(serde_json::json!({
            "article": {"title": title, "url": "u", "source_name": "ANSA", "source_url": "s", "published_at": null,
                "content_snippet": snippet, "sector": "italy", "feed_id": "f", "language": "it"},
            "headline": headline, "summary": summary, "key_facts": [], "why_it_matters": "", "what_to_watch": "",
            "importance_score": 5, "sentiment": null, "novelty": null, "event_type": null,
        }))
        .expect("story")
    }

    fn found(source: &str, summary: &str) -> Vec<String> {
        unsupported(&story("", source, "", summary))
    }

    #[test]
    fn the_eastwood_card_is_found_and_the_ones_with_the_age_are_not() {
        let headline = "Clint Eastwood Dies at 94; Hollywood Mourns Last Great Outsider";
        let summary = "Clint Eastwood has died at the age of 94. His career spanned over 70 years; he founded Malpaso in 1967.";
        let ansa = story("Addio a Clint Eastwood", "Un bilancio di oltre 70 anni di carriera.", headline, summary);
        assert_eq!(unsupported(&ansa), ["94 in the headline", "94 in the summary"]);
        for title in ["Clint Eastwood è morto a 94 anni", "Muore Clint Eastwood, novantaquattro anni", "Il 94enne Eastwood e i 70 anni di carriera"] {
            assert!(unsupported(&story(title, "", headline, "")).is_empty(), "{title}");
        }
    }

    #[test]
    fn a_figure_written_another_way_in_the_source_is_supported() {
        for (source, summary) in [
            ("oltre 5 mila occupati", "It creates 5,000+ jobs."),
            ("$450,000 in deposits", "He made $450K in deposits."),
            ("70,000 police", "It sent 70k police."),
            ("2,8 miliardi di euro", "The plan is worth 2.8\u{202f}B€."),
            ("un milione di euro", "It gets a €1 million grant."),
            ("sequestrati quasi due milioni di articoli", "Police seized 2M items."),
            ("€10,84 milioni", "The case is limited to €10.8 million."),
            ("7.017,5 denunce", "There were 7,017.5 complaints."),
            ("appena 9 ore e mezza di luce", "It lasts 9.5 hours."),
            ("half a million people", "It reached 500,000 people."),
            ("un ventottenne", "A 28\u{2011}year\u{2011}old was hurt."),
            ("una ventenne", "A 20-year-old was hurt."),
            ("roughly half of its work", "It does 50% of the work."),
            ("a metà della capacità", "It runs at 50% of capacity."),
            ("roughly 100{,}000 documents", "It read 100,000 documents."),
            ("un milione e mezzo di euro", "It gets \u{20ac}1.5 million."),
            ("due miliardi e mezzo", "It is worth 2.5 billion."),
            ("a billion and a half people", "It reached 1.5 billion people."),
            ("two and a half years", "It took 2.5 years."),
            ("un milione e duecentomila euro", "It gets \u{20ac}1.2 million."),
            ("duemilacinquecento ospiti", "It hosted 2,500 guests."),
            ("millecinquecento ospiti", "It hosted 1,500 guests."),
            ("mille e cinquecento ospiti", "It hosted 1,500 guests."),
            ("two thousand five hundred guests", "It hosted 2,500 guests."),
            ("two decades", "It ran for 20 years."),
            ("un decennio", "It ran for 10 years."),
            ("more than a century", "It ran for 100 years."),
            ("1,234 guests", "It hosted over 1,000 guests."),
            ("48 guests", "It hosted nearly 50 guests."),
            ("72.4%", "It won over 70% of the vote."),
            ("ninety-four guests", "It hosted 94 guests."),
            ("two hundred and fifty guests", "It hosted 250 guests."),
            ("duecentocinquanta ospiti", "It hosted 250 guests."),
            ("tremila ospiti", "It hosted 3,000 guests."),
            ("in una settantina di Paesi", "It runs in 70 countries."),
            ("con 812 bambini", "It drew over 800 children."),
            ("more than 1,600 scientists", "It asked 1\u{202f}600 scientists."),
            ("una somma di 10 milioni e 840 mila euro", "The sum is \u{20ac}10.84 million."),
            ("roughly 3 in 10 respondents", "It hit 30% of them."),
            ("uno su cinque", "It hit 20% of them."),
            ("nine out of ten", "It hit 90% of them."),
            ("un quinto dei professionisti", "It hit 20% of them."),
            ("two-thirds of voters", "It won 67% of the vote."),
            ("a quarter of a century old", "It began 25 years ago."),
            ("a 4 1/2-hour thriller", "It took 4.5 hours."),
            ("tra i 18 e i vent&#8217;anni", "One was aged 18 to 20."),
            ("up to 5,000 yuan a month; Shenzhen offered $1.4 million", "It pays 5,000 yuan (approximately $690 USD) a month."),
            ("up to 5,000 yuan a month; Shenzhen offered $1.4 million", "It pays $690 (5,000 yuan) a month."),
        ] {
            assert!(found(source, summary).is_empty(), "{source} / {summary}: {:?}", found(source, summary));
        }
    }

    #[test]
    fn a_figure_from_nowhere_is_found() {
        for (source, summary, want) in [
            ("due 96enni", "The man, aged 94, died.", "94"),
            ("48 guests", "It hosted 50 guests.", "50"),
            ("costa 30 euro", "It costs nearly \u{20ac}50.", "50"),
            ("i 96 anni", "A 95-year-old died.", "95"),
            ("30,2 miliardi di dollari", "It is worth $38 billion.", "38 billion"),
            ("due fondi da 50 milioni di euro", "It gets €70M.", "70M"),
            ("costa 1200 euro", "It gets €1M.", "1M"),
            ("fees will rise", "The Last Supper will cost €25.", "25"),
            ("Franco Rossi: fees will rise", "It will cost €25.", "25"),
            ("fees will rise", "Fees rise 4%.", "4"),
            ("a drop", "It fell from nearly $70,000.", "70,000"),
            ("in 3 of the 10 cities", "It hit 40% of them.", "40"),
            ("up to 5,000 yuan or $5", "It pays 5,000 yuan, more than the $690 of others.", "690"),
        ] {
            assert_eq!(found(source, summary), [format!("{want} in the summary")], "{summary}");
        }
    }

    #[test]
    fn an_amount_converted_to_another_currency_is_left_alone() {
        for (source, summary) in [
            ("30,2 miliardi di sterline", "It is worth $38 billion."),
            ("30,2 miliardi di sterline", "It is worth 38 billion dollars."),
            ("up to 5,000 yuan a month", "It pays about $690 a month."),
            ("₹1,335 crore for 128 startups", "It put ₹1,335 crore (approximately $160 million USD) into 128 startups."),
        ] {
            assert!(found(source, summary).is_empty(), "{summary}");
        }
    }

    #[test]
    fn years_dates_times_names_and_small_counts_are_not_checked() {
        for summary in [
            "It began in 1859 and ended in 2023.",
            "It opens on December 21, or December 22\u{2013}24, or 19\u{202f}December.",
            "It closed at 9:13\u{202f}a.m. and again at 11 PM.",
            "The paper (2026-12-26) is out.",
            "It runs GPT-6.2 on ARM64, x86 and iOS 18.4 from Q4.",
            "It needs Android 12, open 24/7, in his mid-30s.",
            "It is measured per 100,000 people.",
            "The list names 3 cities.",
            "It ranks 13th.",
        ] {
            assert!(found("", summary).is_empty(), "{summary}: {:?}", found("", summary));
        }
    }

    #[test]
    fn a_figure_in_the_words_of_the_link_is_supported() {
        let mut s = story("Manovra, le ultime correzioni", "", "Budget: \u{20ac}183 Million Left", "");
        s.article.url = "https://www.ansa.it/politica/2026/12/20/manovra-183-milioni-in-3-anni_ab.html".into();
        assert!(unsupported(&s).is_empty());
        // Repubblica joins the words with underscores.
        s.article.url = "https://www.repubblica.it/en/news/2026/12/20/news/budget_correction_183_million_left-425797229/".into();
        assert!(unsupported(&s).is_empty());
        s.article.url = "https://www.ansa.it/politica/2026/12/20/183.html".into();
        assert_eq!(unsupported(&s), ["183 million in the headline"]);
    }

    #[test]
    fn a_small_count_in_the_headline_is_checked() {
        let s = |headline: &str| unsupported(&story("2 hospitalized, 2 in custody", "", headline, ""));
        assert_eq!(s("Crash Leaves 2 Hospitalized, 5 in Custody"), ["5 in the headline"]);
        assert!(s("Crash Leaves 2 Hospitalized").is_empty());
        let google = story("", "log in after the third page of results", "Google Mandates Login After Page 3", "");
        assert!(unsupported(&google).is_empty());
    }

    #[test]
    fn repeated_number_words_stay_cheap() {
        for text in ["due mila ", "a thousand and ", "one million ", "two thousand five hundred ", "one million, two million, three million, ", "un milione e mezzo "] {
            let count = source_values(&text.repeat(300)).len();
            assert!(count < 100_000, "{text}: {count}");
        }
        assert_eq!(number_word(&format!("x{}e", "enn".repeat(200))), None);
        assert_eq!(number_word(&format!("x{}", "enne".repeat(200))), None);
    }

    #[test]
    fn odd_text_does_not_panic() {
        for text in ["", "9", "è 1.", "1,2,3.4", "٣ 12.", "$", "99999999999999999999999 mila", "cento", "enne", "ina", "mila",
            "1/2", "3 in", "out of", "terzo", "$1 (€2) (£3", "1\u{202f}000\u{202f}000", "\u{202f}", "1 mila 2 mila", "millemille", "milamila", "un mezzo", "a", "mille e mezzo"] {
            let _ = unsupported(&story(text, text, text, text));
        }
    }
}
