//! The words on a Form 4 (insider trade) card: which company, who, bought or
//! sold, how much. Built from the filing's stored `financial_metadata`, so the
//! EDGAR fetch and the later enrichment (`pipeline::form4`) write the same card.
//!
//! Display text only: nothing here changes a metadata key, and no signal or
//! trade reads a story's headline or summary.

use serde_json::Value;

/// The company the filing is about, with its first ticker, from EDGAR's
/// `display_names` (e.g. `["Culloty Maeve C  (CIK 0002060058)",
/// "Hewlett Packard Enterprise Co  (HPE, HPE-PC)  (CIK 0001645590)"]`).
/// The issuer is the name whose CIK is the filing's `cik`; failing that, the
/// first name that carries a ticker.
pub(crate) fn issuer_from_display_names(
    names: &[String],
    cik: Option<&str>,
) -> Option<(String, Option<String>)> {
    let parsed: Vec<(String, Option<String>, Option<String>)> =
        names.iter().map(|n| parse_display_name(n)).collect();
    let want = cik
        .map(|c| c.trim_start_matches('0'))
        .filter(|c| !c.is_empty());
    let by_cik = want.and_then(|w| {
        parsed
            .iter()
            .find(|(_, _, c)| c.as_deref().map(|c| c.trim_start_matches('0')) == Some(w))
    });
    let pick = by_cik.or_else(|| parsed.iter().find(|(_, t, _)| t.is_some()))?;
    if pick.0.is_empty() {
        return None;
    }
    Some((pick.0.clone(), pick.1.clone()))
}

/// `"Name  (TICK, TICK-PC)  (CIK 000123)"` -> (name, first ticker, CIK).
fn parse_display_name(raw: &str) -> (String, Option<String>, Option<String>) {
    let mut name = raw.trim();
    let mut cik = None;
    let mut ticker = None;
    // Peel the parenthesised groups off the end, last first.
    while name.ends_with(')') {
        let Some(open) = name.rfind('(') else { break };
        let inner = name[open + 1..name.len() - 1].trim();
        if let Some(c) = inner.strip_prefix("CIK") {
            cik = Some(c.trim().to_string());
        } else if ticker.is_none() {
            let first = inner.split(',').next().unwrap_or("").trim();
            if !first.is_empty()
                && first.len() <= 10
                && first
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
            {
                ticker = Some(first.to_string());
            } else {
                break;
            }
        } else {
            break;
        }
        name = name[..open].trim_end();
    }
    (name.to_string(), ticker, cik)
}

/// "Company (TICK)", or the company alone.
fn company_label(company: &str, ticker: Option<&str>) -> String {
    match ticker.filter(|t| !t.is_empty()) {
        Some(t) if !company.contains(&format!("({t})")) => format!("{company} ({t})"),
        _ => company.to_string(),
    }
}

/// 1234567 -> "1,234,567".
fn thousands(n: f64) -> String {
    let n = n.round() as i64;
    let digits = n.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    if n < 0 {
        format!("-{out}")
    } else {
        out
    }
}

/// $1.2M, $26K, $950.
fn short_money(v: f64) -> String {
    if v >= 1_000_000.0 {
        format!("${:.1}M", v / 1_000_000.0)
    } else if v >= 1_000.0 {
        format!("${:.0}K", v / 1_000.0)
    } else {
        format!("${:.0}", v)
    }
}

fn num(meta: &Value, key: &str) -> f64 {
    meta.get(key)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .unwrap_or(0.0)
}

fn text<'a>(meta: &'a Value, key: &str) -> &'a str {
    meta.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
}

/// Names and titles come from the filing's XML as written there
/// (`General Counsel &amp; Secretary`).
fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// Card headline and summary for a parsed Form 4, or `None` while the
/// filing's details have not been read yet (no `transaction_code`).
/// `company_hint` is used when the metadata names no issuer (filings found
/// through the company's own list carry the company in their headline).
pub(crate) fn card_text(meta: &Value, company_hint: Option<&str>) -> Option<(String, String)> {
    let code = text(meta, "transaction_code");
    if code.is_empty() {
        return None;
    }

    let names: Vec<String> = meta
        .get("display_names")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let cik = meta.get("cik").and_then(Value::as_str);
    let (company, mut ticker) = issuer_from_display_names(&names, cik)
        .or_else(|| {
            company_hint
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .map(|c| (c.to_string(), None))
        })
        .unwrap_or_else(|| ("A company".to_string(), None));
    if ticker.is_none() {
        ticker = Some(text(meta, "ticker").to_string()).filter(|t| !t.is_empty());
    }
    let firm = unescape(&company_label(&company, ticker.as_deref()));

    let owner = match text(meta, "owner_name") {
        "" => "An insider".to_string(),
        o => unescape(o),
    };
    let owner = owner.as_str();
    let role = {
        let title = unescape(text(meta, "officer_title"));
        let title = title.as_str();
        if !title.is_empty()
            && meta
                .get("is_officer")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        {
            title.to_string()
        } else if meta
            .get("is_director")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            "director".to_string()
        } else if meta
            .get("is_ten_percent_owner")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            "10% owner".to_string()
        } else if !title.is_empty() {
            title.to_string()
        } else {
            String::new()
        }
    };
    // The Signals page shows the headline on one line, so it carries who and
    // what; the role is in the summary.
    let who = owner;

    let shares = num(meta, "shares");
    let price = num(meta, "price_per_share");
    let total = {
        let t = num(meta, "total_value");
        if t > 0.0 {
            t
        } else {
            shares * price
        }
    };
    let post = num(meta, "post_transaction_shares");
    let n = thousands(shares);

    // What they did, in words; None when the filing reports no share count.
    let deed: Option<String> = if shares <= 0.0 {
        None
    } else {
        match code {
            "P" => Some(format!("bought {n} shares")),
            "S" => Some(format!("sold {n} shares")),
            "A" => Some(format!("was awarded {n} shares")),
            "M" => Some(format!("exercised options for {n} shares")),
            "G" => Some(format!("gave away {n} shares")),
            "F" => Some(format!("had {n} shares withheld for taxes")),
            "D" => Some(format!("returned {n} shares to the company")),
            "C" => Some(format!("converted {n} shares")),
            "X" => Some(format!("exercised options for {n} shares")),
            _ => Some(format!("reported a transaction of {n} shares")),
        }
    };
    let money_matters = matches!(code, "P" | "S") && total > 0.0;

    let headline = match &deed {
        Some(d) if money_matters => format!("{firm}: {who} {d} ({})", short_money(total)),
        Some(d) => format!("{firm}: {who} {d}"),
        None => format!("{firm}: {who} filed an insider report (Form 4)"),
    };

    let filed = match text(meta, "file_date") {
        "" => text(meta, "filing_date"),
        d => d,
    };
    let mut summary = match &deed {
        Some(d) => {
            let mut s = owner.to_string();
            if !role.is_empty() {
                s.push_str(&format!(", {role} at {firm},"));
            } else {
                s.push_str(&format!(" of {firm}"));
            }
            s.push_str(&format!(" {d}"));
            if price > 0.0 {
                s.push_str(&format!(
                    " at ${price:.2} a share, about ${} in total",
                    thousands(total)
                ));
            }
            s.push('.');
            if post > 0.0 {
                s.push_str(&format!(" Holds {} shares after it.", thousands(post)));
            }
            s
        }
        None => format!("{owner} of {firm} filed an insider report with no share count."),
    };
    if !filed.is_empty() {
        summary.push_str(&format!(
            " SEC Form 4 filed {filed}; the card shows its first transaction."
        ));
    } else {
        summary.push_str(" SEC Form 4; the card shows its first transaction.");
    }

    Some((headline, summary))
}

/// The company in a card made before the details were read:
/// `"<Company> insider filing (Form 4)"` (filings found through the company's
/// own list). The EDGAR search cards name the filer, not the company, so they
/// give no hint.
pub(crate) fn company_from_bare_headline(headline: &str) -> Option<&str> {
    headline
        .strip_suffix(" insider filing (Form 4)")
        .map(str::trim)
        .filter(|c| !c.is_empty())
}

/// A card that still has the words written before the filing was read.
pub(crate) fn is_bare_headline(headline: &str) -> bool {
    headline.ends_with(" insider filing (Form 4)")
        || headline.ends_with(" filed insider transaction report (Form 4)")
        || headline.ends_with(" filed an insider trade report (Form 4)")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn hpe_meta() -> Value {
        json!({
            "accession_number": "0002060058-26-000004",
            "cik": "0001645590",
            "display_names": ["Culloty Maeve C  (CIK 0002060058)", "Hewlett Packard Enterprise Co  (HPE, HPE-PC)  (CIK 0001645590)"],
            "entity_name": "Culloty Maeve C",
            "file_date": "2026-12-09",
            "filing_type": "4",
            "transaction_code": "P",
            "shares": 12000.0,
            "price_per_share": 21.5,
            "total_value": 258000.0,
            "is_officer": false,
            "is_director": true,
            "is_ten_percent_owner": false,
            "officer_title": "",
            "owner_name": "Culloty Maeve C",
            "post_transaction_shares": 40000.0
        })
    }

    #[test]
    fn issuer_is_the_name_with_the_filings_cik() {
        let names = vec![
            "TAYLOR EMILY C  (CIK 0001826409)".to_string(),
            "DOLLAR GENERAL CORP  (DG)  (CIK 0000029534)".to_string(),
        ];
        assert_eq!(
            issuer_from_display_names(&names, Some("0000029534")),
            Some(("DOLLAR GENERAL CORP".to_string(), Some("DG".to_string())))
        );
        // No CIK match: the name with a ticker.
        assert_eq!(
            issuer_from_display_names(&names, Some("999")),
            Some(("DOLLAR GENERAL CORP".to_string(), Some("DG".to_string())))
        );
        // Only the filer, no ticker anywhere: nothing.
        assert_eq!(issuer_from_display_names(&names[..1], Some("999")), None);
    }

    #[test]
    fn several_tickers_keep_the_first() {
        let names =
            vec!["Hewlett Packard Enterprise Co  (HPE, HPE-PC)  (CIK 0001645590)".to_string()];
        assert_eq!(
            issuer_from_display_names(&names, Some("1645590")),
            Some((
                "Hewlett Packard Enterprise Co".to_string(),
                Some("HPE".to_string())
            ))
        );
    }

    #[test]
    fn a_buy_names_company_person_and_amount() {
        let (h, s) = card_text(&hpe_meta(), None).unwrap();
        assert_eq!(h, "Hewlett Packard Enterprise Co (HPE): Culloty Maeve C bought 12,000 shares ($258K)");
        assert!(s.starts_with("Culloty Maeve C, director at Hewlett Packard Enterprise Co (HPE), bought 12,000 shares at $21.50 a share, about $258,000 in total."), "{s}");
        assert!(s.contains("Holds 40,000 shares after it."));
        assert!(s.contains("2026-12-09"));
        // No stray file label at the end.
        assert!(!s.trim_end().ends_with("FORM 4") && !s.trim_end().ends_with(" 4"));
    }

    #[test]
    fn a_tax_withholding_from_the_company_list_uses_the_headline_company() {
        let meta = json!({
            "accession_number": "0001999371-26-027569", "cik": "94845", "filing_date": "2026-12-14",
            "is_director": false, "is_officer": true, "is_ten_percent_owner": false,
            "officer_title": "EVP and Chief Product Officer", "owner_name": "Hillman Karyn",
            "post_transaction_shares": 90341.0, "price_per_share": 22.03, "shares": 1181.0,
            "ticker": "LEVI", "total_value": 26017.43, "transaction_code": "F"
        });
        let hint = company_from_bare_headline("LEVI STRAUSS & CO insider filing (Form 4)");
        let (h, s) = card_text(&meta, hint).unwrap();
        assert_eq!(h, "LEVI STRAUSS & CO (LEVI): Hillman Karyn had 1,181 shares withheld for taxes");
        assert!(s.contains("about $26,017 in total"), "{s}");
        assert!(s.contains("2026-12-14"));
    }

    #[test]
    fn no_share_count_never_says_zero_shares() {
        let mut meta = hpe_meta();
        meta["transaction_code"] = json!("H");
        meta["shares"] = json!(0.0);
        meta["price_per_share"] = json!(0.0);
        meta["total_value"] = json!(0.0);
        let (h, s) = card_text(&meta, None).unwrap();
        assert_eq!(h, "Hewlett Packard Enterprise Co (HPE): Culloty Maeve C filed an insider report (Form 4)");
        assert!(!h.contains(" 0 shares") && !s.contains(" 0 shares"), "{s}");
    }

    #[test]
    fn unknown_codes_and_missing_names_still_read() {
        let meta = json!({ "transaction_code": "?", "shares": 500.0 });
        let (h, _) = card_text(&meta, None).unwrap();
        assert_eq!(
            h,
            "A company: An insider reported a transaction of 500 shares"
        );
    }

    #[test]
    fn xml_escapes_in_titles_are_decoded() {
        let mut meta = hpe_meta();
        meta["is_officer"] = json!(true);
        meta["officer_title"] = json!("General Counsel &amp; Secretary");
        let (h, s) = card_text(&meta, None).unwrap();
        assert!(s.contains("General Counsel & Secretary at"), "{s}");
        assert!(!h.contains("&amp;"), "{h}");
        assert!(!s.contains("&amp;"), "{s}");
    }

    #[test]
    fn unread_filings_get_no_card_text() {
        let mut meta = hpe_meta();
        meta.as_object_mut().unwrap().remove("transaction_code");
        assert_eq!(card_text(&meta, None), None);
    }

    #[test]
    fn two_insiders_at_one_company_get_different_headlines() {
        let a = hpe_meta();
        let mut b = hpe_meta();
        b["owner_name"] = json!("Neri Antonio F");
        let (ha, _) = card_text(&a, None).unwrap();
        let (hb, _) = card_text(&b, None).unwrap();
        assert_ne!(ha, hb);
        assert_ne!(crate::dedup::title_hash(&ha), crate::dedup::title_hash(&hb));
    }

    #[test]
    fn bare_headlines_are_recognised() {
        assert!(is_bare_headline(
            "Culloty Maeve C filed insider transaction report (Form 4)"
        ));
        assert!(is_bare_headline(
            "LEVI STRAUSS & CO insider filing (Form 4)"
        ));
        assert!(!is_bare_headline(
            "LEVI STRAUSS & CO (LEVI): Hillman Karyn sold 5 shares"
        ));
        assert_eq!(
            company_from_bare_headline("Culloty Maeve C filed insider transaction report (Form 4)"),
            None
        );
    }
}
