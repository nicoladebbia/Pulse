//! Publish dates that `feed_rs` cannot read. It knows the standard feed formats
//! only, so every entry of a feed that writes its own came out undated: no time on
//! the card, and the 48-hour rule in `rss_feeds` could not see an old article.
//!
//! - Sky TG24: `dom, 20 dic 2026 08:00:00 GMT` (Italian day and month names)
//! - NBC 6: `Sat, Dec 19 2026 06:22:33 PM` (month first, 12-hour clock, no zone)
//!
//! A date that cannot be placed in time for certain stays missing: a card without a
//! time is better than one with a wrong time.

use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;

const ITALIAN_MONTHS: [&str; 12] = [
    "gennaio",
    "febbraio",
    "marzo",
    "aprile",
    "maggio",
    "giugno",
    "luglio",
    "agosto",
    "settembre",
    "ottobre",
    "novembre",
    "dicembre",
];

/// The clock a publisher writes its own-format dates in. NBC 6 names no zone; Sky
/// TG24 writes Italian time and calls it "GMT" (on 2026-12-20 an item stamped
/// 14:12:47 GMT had a page published at 14:12:50+01:00, and the newest items were
/// dated in the future).
fn publisher_clock(feed_url: &str) -> Option<Tz> {
    let parsed = url::Url::parse(feed_url).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    match host.strip_prefix("www.").unwrap_or(&host) {
        "tg24.sky.it" => Some(chrono_tz::Europe::Rome),
        "nbcmiami.com" => Some(chrono_tz::America::New_York),
        _ => None,
    }
}

/// Parses a feed like `feed_rs::parser::parse`, then reads the dates it missed.
/// Dates `feed_rs` understood are never changed.
pub fn parse_feed(
    bytes: &[u8],
    feed_url: &str,
) -> feed_rs::parser::ParseFeedResult<feed_rs::model::Feed> {
    let mut feed = feed_rs::parser::parse(bytes)?;
    let undated = |e: &feed_rs::model::Entry| e.published.is_none() && e.updated.is_none();
    if !feed.entries.iter().any(undated) {
        return Ok(feed);
    }

    // The raw text of a date is gone after parsing, so the feed is read once more
    // with our reader in place of the built-in one. Same bytes, same entries in the
    // same order.
    let clock = publisher_clock(feed_url);
    let reread = feed_rs::parser::Builder::new()
        .timestamp_parser(move |text| parse_date(text, clock))
        .build()
        .parse(bytes)?;
    for (entry, other) in feed.entries.iter_mut().zip(reread.entries) {
        if undated(entry) {
            entry.published = other.published.or(other.updated);
        }
    }
    Ok(feed)
}

/// Reads `[weekday,] 20 dic 2026 08:00:00 [zone]` and
/// `[weekday,] Dec 19 2026 06:22:33 PM [zone]`.
fn parse_date(text: &str, clock: Option<Tz>) -> Option<DateTime<Utc>> {
    // The weekday adds nothing, and Italian "mar" is both Tuesday and March.
    let text = match text.split_once(',') {
        Some((weekday, rest)) if weekday.trim().chars().all(char::is_alphabetic) => rest,
        _ => text,
    };
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let (local, zone) = match tokens.as_slice() {
        [month, day, year, time, half, zone @ ..]
            if half.eq_ignore_ascii_case("am") || half.eq_ignore_ascii_case("pm") =>
        {
            let stamp = format!("{month} {day} {year} {time} {half}");
            (
                NaiveDateTime::parse_from_str(&stamp, "%b %d %Y %I:%M:%S %p").ok()?,
                zone,
            )
        }
        [day, month, year, time, zone @ ..] => {
            let date = NaiveDate::from_ymd_opt(
                year.parse().ok()?,
                italian_month(month)?,
                day.parse().ok()?,
            )?;
            (
                date.and_time(NaiveTime::parse_from_str(time, "%H:%M:%S").ok()?),
                zone,
            )
        }
        _ => return None,
    };
    to_utc(local, zone, clock)
}

/// `dic`, `dic.`, `DIC` or `dicembre`: any start of the name from three letters on.
fn italian_month(name: &str) -> Option<u32> {
    let name = name.trim_end_matches('.').to_lowercase();
    if name.len() < 3 {
        return None;
    }
    (1..)
        .zip(ITALIAN_MONTHS)
        .find(|(_, month)| month.starts_with(&name))
        .map(|(number, _)| number)
}

/// A numeric offset is always believed. A zone name, or none at all, gives way to
/// the publisher's own clock when we know it.
fn to_utc(local: NaiveDateTime, zone: &[&str], clock: Option<Tz>) -> Option<DateTime<Utc>> {
    let zone = match zone {
        [] => "",
        [zone] => zone,
        _ => return None,
    };
    if zone.starts_with(['+', '-']) {
        let stamp = format!("{} {zone}", local.format("%Y-%m-%d %H:%M:%S"));
        return DateTime::parse_from_str(&stamp, "%Y-%m-%d %H:%M:%S %z")
            .ok()
            .map(|dt| dt.to_utc());
    }
    match clock {
        // In the hour the clocks go back a time happens twice; the first is taken.
        Some(tz) => tz
            .from_local_datetime(&local)
            .earliest()
            .map(|dt| dt.to_utc()),
        None if ["GMT", "UTC", "UT", "Z"]
            .iter()
            .any(|utc| zone.eq_ignore_ascii_case(utc)) =>
        {
            Some(local.and_utc())
        }
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SKY: &str = "https://tg24.sky.it/rss/tg24.xml";
    const NBC: &str = "https://www.nbcmiami.com/news/local/feed/";
    const OTHER: &str = "https://example.com/feed/";

    /// The entry dates of a feed with one item per given `<pubDate>`.
    fn dates(feed_url: &str, pub_dates: &[&str]) -> Vec<Option<String>> {
        let items: String = pub_dates
            .iter()
            .enumerate()
            .map(|(i, d)| {
                format!("<item><title>T{i}</title><link>https://example.com/{i}</link><pubDate>{d}</pubDate></item>")
            })
            .collect();
        let xml = format!(r#"<rss version="2.0"><channel><title>F</title>{items}</channel></rss>"#);
        let feed = parse_feed(xml.as_bytes(), feed_url).expect("test feed parses");
        assert_eq!(feed.entries.len(), pub_dates.len());
        feed.entries
            .iter()
            .map(|e| e.published.map(|dt| dt.to_rfc3339()))
            .collect()
    }

    fn date(feed_url: &str, pub_date: &str) -> Option<String> {
        dates(feed_url, &[pub_date]).remove(0)
    }

    #[test]
    fn sky_dates_are_italian_time_whatever_the_label() {
        for (text, utc) in [
            // The page of this one says 2026-12-20T14:12:50+01:00.
            ("dom, 20 dic 2026 14:12:47 GMT", "2026-12-20T13:12:47+00:00"),
            // Summer time.
            ("mer, 15 lug 2026 08:00:00 GMT", "2026-07-15T06:00:00+00:00"),
            // "mar" is Tuesday first and March second.
            ("mar, 10 mar 2026 00:30:00 GMT", "2026-03-09T23:30:00+00:00"),
            // The month names Italian shares with English.
            ("ven, 10 apr 2026 10:00:00 GMT", "2026-04-10T08:00:00+00:00"),
            ("lun, 9 nov 2026 10:00:00 GMT", "2026-11-09T09:00:00+00:00"),
        ] {
            assert_eq!(date(SKY, text).as_deref(), Some(utc), "{text}");
        }
    }

    #[test]
    fn nbc_dates_are_miami_time() {
        for (text, utc) in [
            // The page of this one says 2026-12-19T18:22:33-05:00.
            ("Sat, Dec 19 2026 06:22:33 PM", "2026-12-19T23:22:33+00:00"),
            ("Sun, Dec 20 2026 05:01:49 AM", "2026-12-20T10:01:49+00:00"),
            ("Sat, Dec 19 2026 12:37:00 PM", "2026-12-19T17:37:00+00:00"),
            ("Sat, Dec 19 2026 12:05:00 AM", "2026-12-19T05:05:00+00:00"),
            ("Wed, Jul 15 2026 06:22:33 PM", "2026-07-15T22:22:33+00:00"),
        ] {
            assert_eq!(date(NBC, text).as_deref(), Some(utc), "{text}");
        }
    }

    #[test]
    fn every_italian_month_is_read() {
        let short = [
            "gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "Dic.",
        ];
        for (number, (short, long)) in (1..).zip(short.into_iter().zip(ITALIAN_MONTHS)) {
            assert_eq!(italian_month(short), Some(number), "{short}");
            assert_eq!(italian_month(long), Some(number), "{long}");
        }
        for name in ["", "m", "gi", "dec", "xyz", "dicembrex"] {
            assert_eq!(italian_month(name), None, "{name}");
        }
    }

    /// Another feed's zone label is believed; with no label its clock is unknown.
    #[test]
    fn an_unknown_feed_is_never_guessed() {
        for (text, utc) in [
            (
                "dom, 20 dic 2026 08:00:00 GMT",
                Some("2026-12-20T08:00:00+00:00"),
            ),
            (
                "domenica, 20 dicembre 2026 08:00:00 +0100",
                Some("2026-12-20T07:00:00+00:00"),
            ),
            ("dom, 20 dic 2026 08:00:00", None),
            ("dom, 20 dic 2026 08:00:00 CET", None),
            ("Sat, Dec 19 2026 06:22:33 PM", None),
        ] {
            assert_eq!(date(OTHER, text).as_deref(), utc, "{text}");
        }
    }

    #[test]
    fn nonsense_stays_undated() {
        for text in [
            "",
            ",",
            "ieri",
            "dom, 32 dic 2026 08:00:00 GMT",
            "Sat, Dec 19 2026 18:22:33 PM",
            "20 dic 2026",
        ] {
            assert_eq!(date(SKY, text), None, "{text}");
            assert_eq!(date(NBC, text), None, "{text}");
        }
        // 02:30 did not exist in Italy on the night the clocks went forward.
        assert_eq!(date(SKY, "dom, 29 mar 2026 02:30:00 GMT"), None);
    }

    /// What `feed_rs` reads by itself is left as it read it, next to entries it
    /// could not read, and each date stays on its own entry.
    #[test]
    fn standard_dates_are_untouched() {
        let read = dates(
            NBC,
            &[
                "Sun, 20 Dec 2026 05:12:39 -0500",
                "Sat, Dec 19 2026 06:22:33 PM",
                "soon",
                "Sun, 20 Dec 2026 08:00:00 GMT",
            ],
        );
        let read: Vec<_> = read.iter().map(Option::as_deref).collect();
        assert_eq!(
            read,
            [
                Some("2026-12-20T10:12:39+00:00"),
                Some("2026-12-19T23:22:33+00:00"),
                None,
                Some("2026-12-20T08:00:00+00:00"),
            ]
        );
    }

    /// Both publishers' feeds in the list have a clock, under the address we fetch.
    #[test]
    fn the_clocks_belong_to_feeds_we_read() {
        let feeds = crate::sources::rss_feeds::FEEDS;
        let clocked: Vec<&str> = feeds
            .iter()
            .filter(|f| publisher_clock(f.2).is_some())
            .map(|f| f.1)
            .collect();
        assert_eq!(clocked, ["Sky TG24", "NBC 6 South Florida", "WTVJ NBC 6"]);
        assert_eq!(publisher_clock("https://sport.sky.it/rss/sport.xml"), None);
        assert_eq!(publisher_clock("not a url"), None);
    }
}
