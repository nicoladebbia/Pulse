use super::*;
use crate::db::test_helpers::{seed_briefing, test_db, TestStory};

fn ask<T: DeserializeOwned>(
    conn: &Connection,
    tool: fn(&Connection, T) -> rusqlite::Result<Answer>,
    args: Value,
) -> Answer {
    tool(conn, serde_json::from_value(args).unwrap()).unwrap()
}

/// A filing under a briefing of its own, seen by Pulse `days_ago`.
fn file(conn: &Connection, source: &str, headline: &str, days_ago: i64, meta: Value) {
    let n: i64 = conn
        .query_row("SELECT COUNT(*) FROM stories", [], |r| r.get(0))
        .unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO briefings (id, date, status, briefing_type) VALUES (900, '2020-01-01', 'complete', 'daily')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stories (briefing_id, sector, original_title, original_url, source_name, headline, summary,
            key_facts, why_it_matters, what_to_watch, url_hash, title_hash, source_type, financial_metadata,
            published_at, created_at)
         VALUES (900, 'finance', ?1, 'https://example.com/f', ?2, ?1, 'Text', '[]', '', '', ?3, ?3, 'financial', ?4,
            '2024-01-13', datetime('now', ?5))",
        params![headline, source, format!("f{n}"), meta.to_string(), format!("-{days_ago} days")],
    )
    .unwrap();
}

fn insider(conn: &Connection, number: &str, person: &str, company: &str, more: Value) {
    let mut meta = json!({
        "accession_number": number, "cik": "0001742927", "entity_name": person,
        "display_names": [format!("{person}  (CIK 0001775394)"), format!("{company}  (CIK 0001742927)")],
    });
    for (k, v) in more.as_object().unwrap() {
        meta[k] = v.clone();
    }
    file(
        conn,
        "SEC EDGAR 4",
        &format!("{person} filed insider transaction report (Form 4)"),
        0,
        meta,
    );
}

#[test]
fn the_briefing_is_the_newest_with_news_and_can_be_narrowed() {
    let conn = test_db();
    let long = "word ".repeat(400);
    let mut story = TestStory::new("ai", "New model");
    story.summary = long.clone();
    let (_, ids) = seed_briefing(
        &conn,
        "2026-12-20",
        &[story, TestStory::new("miami", "Bridge opens")],
    );
    // A later run with nothing but filings must not hide it.
    conn.execute(
        "INSERT INTO briefings (id, date, status) VALUES (901, '2026-12-21', 'complete')",
        [],
    )
    .unwrap();

    let b = ask(&conn, briefing, json!({})).unwrap();
    assert_eq!(b["date"], "2026-12-20");
    assert_eq!(b["stories_in_briefing"], 2);
    assert!(b["stories"][0]["summary"].as_str().unwrap().chars().count() <= CLIP + 1);

    let b = ask(&conn, briefing, json!({ "sector": "miami" })).unwrap();
    assert_eq!(b["stories"].as_array().unwrap().len(), 1);
    assert_eq!(b["stories"][0]["headline"], "Bridge opens");
    assert!(ask(&conn, briefing, json!({ "date": "2026-12-21" })).unwrap()["note"].is_string());
    assert!(ask(&conn, briefing, json!({ "date": "yesterday" })).is_err());
    assert!(ask(&conn, briefing, json!({ "sector": "sport" })).is_err());

    let whole = ask(&conn, story_tool(), json!({ "id": ids[0] })).unwrap();
    assert_eq!(whole["summary"], long.trim());
    assert_eq!(whole["key_facts"], json!(["Fact 1", "Fact 2"]));
    assert!(ask(&conn, story_tool(), json!({ "id": 99999 })).is_err());
}

fn story_tool() -> fn(&Connection, StoryArgs) -> rusqlite::Result<Answer> {
    super::story
}

#[test]
fn search_wants_every_word_first_and_takes_any_text() {
    let conn = test_db();
    seed_briefing(
        &conn,
        "2026-12-20",
        &[
            TestStory::new("tech", "Chip export bills pass"),
            TestStory::new("tech", "Chip maker opens plant"),
        ],
    );
    let heads = |q: &str| -> Vec<String> {
        let found = ask(&conn, search, json!({ "query": q })).unwrap();
        found["stories"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["headline"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(heads("chip-export"), ["Chip export bills pass"]);
    assert_eq!(
        heads("plant zebra"),
        ["Chip maker opens plant"],
        "any word when no story has both"
    );
    // Query syntax and stray signs are only text.
    assert!(heads("NEAR( \"zebra\" * OR").is_empty());
    assert!(ask(&conn, search, json!({ "query": " -- * \" " })).is_err());
    // Filings are not news stories.
    insider(&conn, "1", "Chip Zebra", "ACME INC.  (ACME)", json!({}));
    assert!(heads("zebra").is_empty());
}

#[test]
fn an_insider_trade_is_found_by_the_company_it_is_about() {
    let conn = test_db();
    insider(
        &conn,
        "1",
        "Doe Jane",
        "REVIVA PHARMACEUTICALS HOLDINGS, INC.  (RVPH, RVPHW)",
        json!({ "transaction_code": "P", "owner_name": "Doe Jane", "is_director": true, "officer_title": "COO &amp; Chair",
                "shares": 100.0, "price_per_share": 2.5, "total_value": 250.0 }),
    );
    insider(&conn, "2", "Roe Max", "GENERAL MOTORS CO  (GM)", json!({}));

    for asked in ["RVPHW", "rvph", "Reviva", "reviva pharmaceuticals"] {
        let f = ask(&conn, filings, json!({ "company": asked })).unwrap();
        assert_eq!(f["matching"], 1, "{asked}");
        let f = &f["filings"][0];
        assert_eq!(f["company"], "REVIVA PHARMACEUTICALS HOLDINGS, INC.");
        assert_eq!(f["insider"], "Doe Jane");
        assert_eq!(f["first_transaction"], "bought shares (open market or private)");
        assert_eq!(
            (&f["value_usd"], &f["title"]),
            (&json!(250.0), &json!("COO & Chair"))
        );
        assert_eq!(f["filed"], "2024-01-13");
    }
    assert_eq!(
        ask(&conn, filings, json!({ "company": "GE" })).unwrap()["matching"],
        0,
        "GE is not GEneral Motors"
    );
    let gm = ask(&conn, filings, json!({ "company": "GM" })).unwrap();
    assert_eq!(
        gm["filings"][0]["first_transaction"], NOT_READ,
        "never a buy or a sale without the details"
    );
    let bought = ask(&conn, filings, json!({ "insider_action": "bought" })).unwrap();
    assert_eq!(bought["matching"], 1);
    assert!(ask(
        &conn,
        filings,
        json!({ "insider_action": "bought", "kind": "patent" })
    )
    .is_err());
    assert!(ask(&conn, filings, json!({ "kind": "gossip" })).is_err());
    assert!(ask(&conn, filings, json!({ "company": "%" })).is_err());
}

#[test]
fn a_filing_stored_twice_shows_once_with_its_details() {
    let conn = test_db();
    let read = json!({ "transaction_code": "S", "ticker": "RVPH" });
    insider(&conn, "7", "Doe Jane", "REVIVA  (RVPH)", read);
    insider(&conn, "7", "Doe Jane", "REVIVA  (RVPH)", json!({}));
    let f = ask(&conn, filings, json!({})).unwrap();
    assert_eq!(f["matching"], 1);
    assert_eq!(
        f["filings"][0]["first_transaction"],
        "sold shares (open market or private)"
    );
}

#[test]
fn a_guessed_company_name_is_never_shown() {
    let conn = test_db();
    for (id, name, conf) in [
        (1, "1864 Bancorp, Inc.", 0.6),
        (2, "Bancorp, Inc.  (TBBK)", 0.6),
    ] {
        conn.execute(
            "INSERT INTO entities (id, name, name_normalized, entity_type, first_seen, last_seen)
             VALUES (?1, ?2, ?2, 'company', '2026-01-01', '2026-01-01')",
            params![id, name],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO entity_tickers (entity_id, ticker, confidence) VALUES (?1, 'TBBK', ?2)",
            params![id, conf],
        )
        .unwrap();
    }
    for name in ["1864 Bancorp, Inc.", "Bancorp, Inc."] {
        let meta = json!({ "accession_number": name, "cik": "1295401", "ticker": "TBBK", "transaction_code": "S" });
        file(
            &conn,
            "SEC EDGAR 4",
            &format!("{name} insider filing (Form 4)"),
            0,
            meta,
        );
    }
    let f = ask(&conn, filings, json!({ "company": "TBBK" })).unwrap();
    assert_eq!(f["matching"], 2);
    let names: Vec<&Value> = f["filings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| &f["company"])
        .collect();
    assert_eq!(names, [&json!("Bancorp, Inc."), &Value::Null]);
    assert!(!f.to_string().contains("1864"));

    conn.execute(
        "INSERT INTO cross_signals (entity_id, compound_score, insider_signal, institutional_flow, political_signal,
            convergence_detected) VALUES (1, 0.5, 0.9, 0.8, 0.7, 1)",
        [],
    )
    .unwrap();
    let s = ask(&conn, signals, json!({})).unwrap();
    assert_eq!(s["scores"][0]["ticker"], "TBBK");
    assert!(s["scores"][0].get("company").is_none());
    // Sources that carry no weight are not given as a reason.
    assert_eq!(s["scores"][0]["made_of"], json!({ "insider_trades": 0.9 }));
    assert_eq!(
        ask(&conn, signals, json!({ "ticker": "NVDA" })).unwrap()["scores"],
        json!([])
    );
}

#[test]
fn filings_are_windowed_by_when_pulse_saw_them() {
    let conn = test_db();
    let contract = json!({ "recipient": "KBR WYLE SERVICES, LLC", "amount": 98389725.67 });
    file(&conn, "USASpending", "KBR wins", 2, contract.clone());
    file(&conn, "USASpending", "KBR won", 40, contract);
    file(
        &conn,
        "FEC",
        "A person gave $10K",
        0,
        json!({ "contributor": "KBR" }),
    );
    let f = ask(&conn, filings, json!({ "company": "kbr" })).unwrap();
    assert_eq!(f["matching"], 1);
    assert_eq!(f["filings"][0]["amount_usd"], 98389725.67);
    assert_eq!(
        ask(&conn, filings, json!({ "company": "kbr", "days": 60 })).unwrap()["matching"],
        2
    );
    assert!(!ask(&conn, filings, json!({ "days": 365 }))
        .unwrap()
        .to_string()
        .contains("person"));
}

#[test]
fn fund_holdings_leave_out_the_misread_dollar_values() {
    let conn = test_db();
    let meta = json!({ "cik": "1", "entity_name": "FUND LLC", "display_names": ["FUND LLC  (CIK 0000000001)"],
        "holdings": [{ "issuer": "ACME", "class": "COM", "shares": 10.0, "value_thousands": 5941507.0 }] });
    file(
        &conn,
        "SEC EDGAR 13F-HR",
        "FUND LLC reports $5.9B portfolio",
        0,
        meta,
    );
    let f = ask(&conn, filings, json!({ "kind": "fund_holdings" })).unwrap();
    assert_eq!(
        f["filings"][0]["largest_holdings"],
        json!([{ "company": "ACME", "class": "COM", "units": 10.0 }])
    );
    assert!(!f.to_string().contains('$') && !f.to_string().contains("5941507"));
}

#[test]
fn director_purchases_are_listed_and_news_events_are_not() {
    let conn = test_db();
    for (kind, ticker) in [("insider_director_buy", "XTIA"), ("news_surprise", "NVDA")] {
        conn.execute(
            "INSERT INTO event_signals (kind, ticker, day, direction, strength, detail, detected_at)
             VALUES (?1, ?2, date('now'), 'long', 0.5, '{\"names\":\"Doe Jane\",\"dollars\":99000.4}', datetime('now'))",
            [kind, ticker],
        )
        .unwrap();
    }
    let buys = ask(&conn, signals, json!({})).unwrap()["director_purchases_last_30_days"].clone();
    assert_eq!(buys.as_array().unwrap().len(), 1);
    assert_eq!(
        (&buys[0]["ticker"], &buys[0]["value_usd"]),
        (&json!("XTIA"), &json!(99000.0))
    );
}

#[test]
fn it_opens_an_idle_database_and_cannot_change_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pulse.db");
    drop(crate::db::connection::initialize(&path).unwrap());
    assert!(
        !dir.path().join("pulse.db-shm").exists(),
        "idle: no side files"
    );
    let conn = open(&path).unwrap();
    assert!(briefing(&conn, serde_json::from_value(json!({})).unwrap())
        .unwrap()
        .is_ok());
    for sql in [
        "INSERT INTO briefings (date) VALUES ('2026-01-01')",
        "DROP TABLE stories",
        "DELETE FROM paper_trades",
    ] {
        assert!(conn.execute_batch(sql).is_err(), "{sql}");
    }
    assert!(open(&dir.path().join("missing.db")).is_err());
    assert!(
        !dir.path().join("missing.db").exists(),
        "a wrong path never makes a new database"
    );
}

#[test]
fn texts_written_for_the_owner_stay_out() {
    let conn = test_db();
    let mut s = TestStory::new("ai", "Model 3.5 ships in the U.S. today");
    s.summary = "Version 3.5 is out. As a Miami Beach resident with Italian heritage, this is big.\n\nPrices fall. It helps your Shopify apps. Rivals wait".into();
    s.key_facts = vec!["It is out".into(), "Useful for your apps".into()];
    s.why_it_matters = "For a founder building zebras".into();
    s.what_to_watch = "Watch zebras".into();
    let (briefing_id, ids) = seed_briefing(&conn, "2026-12-20", &[s]);
    conn.execute("UPDATE briefings SET executive_summary = 'Good for your zebras' WHERE id = ?1", [briefing_id]).unwrap();
    let whole = ask(&conn, story_tool(), json!({ "id": ids[0] })).unwrap();
    assert_eq!(whole["summary"], "Version 3.5 is out.\n\nPrices fall. Rivals wait");
    assert_eq!(whole["key_facts"], json!(["It is out"]));
    let all = [whole, ask(&conn, briefing, json!({})).unwrap()];
    assert!(all.iter().all(|v| !v.to_string().contains("zebra")));
    let found = ask(&conn, search, json!({ "query": "zebras" })).unwrap();
    assert_eq!(found["stories"], json!([]), "nor can they be searched");
}

/// The same words are a hint at the owner or the news itself, depending on what the outlet
/// published.
#[test]
fn a_detail_of_the_owner_is_kept_only_when_the_outlet_wrote_it() {
    let shown = |sector: &str, published: &str, sentence: &str| {
        let source = Source::new(sector, &[Some(published.to_string()), None]);
        impersonal(&format!("It is out. {sentence}"), &source) != "It is out."
    };
    let beach = "For developers in Miami Beach or elsewhere, this indicates that tone matters.";
    let power = "Electricity costs in high-demand regions like Miami Beach could easily erode the projected rental income.";
    let nothing = "It contains no information relevant to artificial intelligence, e-commerce, or iOS development.";
    let shops = "For founders building AI/ML applications and e\u{2011}commerce tools, this signals caution.";
    let rivals = "Amazon competes with rivals like Shopify.";
    let team = "Fans of Serie A will notice.";
    for (sector, published, sentence) in [
        ("ai", "Developers say I love you to AI agents", beach),
        ("tech", "Superheat touts a prototype AI server", power),
        ("italy", "Violenza sessuale, fermato un uomo", nothing),
        ("tech", "Morning call sheet: tech selloff", shops),
        ("ai", "Amazon to buy Decart", rivals),
        ("miami", "Dolphins vs. Vikings", team),
        ("miami", "County approves its budget", "For Miami-based entrepreneurs, AI analytics could follow."),
        ("italy", "Meno voti", "This matters to companies founded by expats like our reader."),
    ] {
        assert!(!shown(sector, published, sentence), "{sentence}");
    }
    for (sector, published, sentence) in [
        ("tech", "Data centers strain Miami's grid", power),
        ("tech", "Florida power prices climb", power),
        ("miami", "Power prices climb", power),
        ("ai", "Amazon and Shopify race for AI", rivals),
        ("italy", "Juventus 2-0 Napoli", team),
        ("tech", "Serie A clubs buy cameras", team),
        ("italy", "Pirlo to coach Italy", "Pirlo now coaches Inter Miami."),
        ("ai", "A new model", "For developers building AI applications, this lowers costs."),
        ("tech", "New App Store rules", "Developers of iOS apps must label AI images."),
        ("miami", "County approves its budget", "Miami-Dade developers welcomed the vote."),
    ] {
        assert!(shown(sector, published, sentence), "{sentence}");
    }
}

#[test]
fn a_headline_written_for_the_owner_gives_way_to_the_outlets_title() {
    let conn = test_db();
    let mut s = TestStory::new("italy", "Irrelevant Crime Report: No Signal for Tech Founder");
    s.key_facts = vec!["A man was arrested".into(), "Miami Beach is far away".into()];
    let plain = TestStory::new("ai", "New Model: What You Need to Know");
    let (_, ids) = seed_briefing(&conn, "2026-12-20", &[s, plain]);
    conn.execute("UPDATE stories SET original_title = 'Arrestato un uomo nel Leccese'", []).unwrap();
    let crime = ask(&conn, story_tool(), json!({ "id": ids[0] })).unwrap();
    assert_eq!(crime["headline"], "Arrestato un uomo nel Leccese");
    assert_eq!(crime["key_facts"], json!(["A man was arrested"]));
    let model = ask(&conn, story_tool(), json!({ "id": ids[1] })).unwrap();
    assert_eq!(model["headline"], "New Model: What You Need to Know");
}

#[test]
fn a_short_word_is_a_word_and_not_a_beginning() {
    let conn = test_db();
    seed_briefing(&conn, "2026-12-20", &[TestStory::new("tech", "Airline adds planes"), TestStory::new("ai", "Nvidia chip for AI")]);
    for q in ["AI", "Nvidia's chips"] {
        let found = ask(&conn, search, json!({ "query": q })).unwrap();
        assert_eq!(found["stories"].as_array().unwrap().len(), 1, "{q}");
        assert_eq!(found["stories"][0]["headline"], "Nvidia chip for AI");
        assert_eq!(found["stories_contain"], "every word");
    }
}

#[test]
fn a_ticker_finds_filings_that_only_name_the_company() {
    let conn = test_db();
    conn.execute_batch(
        "INSERT INTO entities (id, name, name_normalized, entity_type, first_seen, last_seen)
            VALUES (1, 'Apple', 'apple', 'company', '2026-01-01', '2026-01-01');
         INSERT INTO entity_tickers (entity_id, ticker, cik, confidence) VALUES (1, 'AAPL', '1742927', 0.95);",
    )
    .unwrap();
    let sold = json!({ "transaction_code": "S", "total_value": 5.0 });
    insider(&conn, "1", "Newstead J", "Apple Inc.", sold.clone());
    // The details in one copy, the ticker in the other.
    insider(&conn, "2", "Cook T", "Apple Inc.", sold);
    let look_up = json!({ "accession_number": "2", "cik": "1742927", "ticker": "AAPL" });
    file(&conn, "SEC EDGAR 4", "Apple insider filing (Form 4)", 0, look_up);
    for asked in ["AAPL", "apple inc"] {
        let f = ask(&conn, filings, json!({ "company": asked, "insider_action": "sold" })).unwrap();
        assert_eq!(f["matching"], 2, "{asked}");
        assert!(f["filings"].as_array().unwrap().iter().all(|f| f["company"] == "Apple Inc." && f["value_usd"] == 5.0));
    }
}

#[test]
fn a_company_that_trades_another_ones_shares_is_not_the_company_traded() {
    let conn = test_db();
    conn.execute_batch(
        "INSERT INTO entities (id, name, name_normalized, entity_type, first_seen, last_seen)
            VALUES (1, 'WELLS FARGO & COMPANY/MN', 'wells', 'company', '2026-01-01', '2026-01-01');
         INSERT INTO entity_tickers (entity_id, ticker, cik, confidence) VALUES (1, 'WFC', '72971', 0.95);",
    )
    .unwrap();
    let look_up = |number: &str, owner: &str| {
        let meta = json!({ "accession_number": number, "cik": "72971", "ticker": "WFC", "owner_name": owner,
            "transaction_code": "S", "total_value": 9.0 });
        file(&conn, "SEC EDGAR 4", "WELLS FARGO & COMPANY/MN insider filing (Form 4)", 0, meta);
    };
    look_up("1", "Doe Jane");
    look_up("2", "WELLS FARGO &amp; COMPANY/MN");
    for asked in ["WFC", "wells fargo"] {
        let f = ask(&conn, filings, json!({ "company": asked, "insider_action": "sold" })).unwrap();
        assert_eq!((&f["matching"], &f["filings"][0]["insider"]), (&json!(1), &json!("Doe Jane")), "{asked}");
        assert_eq!(f["filings"][0]["tickers"], json!(["WFC"]));
    }
    let sold = || ask(&conn, filings, json!({ "insider_action": "sold" })).unwrap();
    let f = sold();
    assert_eq!(f["matching"], 2);
    let own = &f["filings"][0];
    assert_eq!((&own["insider"], &own["company"]), (&json!("WELLS FARGO & COMPANY/MN"), &json!(TRADED_UNKNOWN)));
    assert!(own.get("tickers").is_none());

    // The general feed's copy names the company traded, whichever copy came first.
    insider(&conn, "2", "WELLS FARGO & COMPANY/MN", "ACME INC.", json!({}));
    insider(&conn, "3", "WELLS FARGO & COMPANY/MN", "ACME INC.", json!({}));
    look_up("3", "WELLS FARGO &amp; COMPANY/MN");
    let f = sold();
    assert_eq!(f["matching"], 3);
    let acme = f["filings"].as_array().unwrap().iter().filter(|f| f["company"] == "ACME INC.");
    assert!(acme.clone().all(|f| f.get("tickers").is_none() && f["value_usd"] == 9.0));
    assert_eq!(acme.count(), 2);
    assert_eq!(ask(&conn, filings, json!({ "company": "WFC" })).unwrap()["matching"], 1);
}

#[test]
fn details_pulse_did_not_read_are_said_to_be_unknown() {
    let conn = test_db();
    let meta = |number: &str, class: &str, items: Value| {
        json!({ "accession_number": number, "cik": "1", "display_names": ["HYORC  (HYOR)  (CIK 0000000001)"],
            "event_classification": class, "item_numbers": items, "content_preview": "" })
    };
    file(&conn, "SEC EDGAR 8-K", "Major: HYORC released results", 1, meta("a", "earnings_results", json!(["2.02"])));
    file(&conn, "SEC EDGAR 8-K", "Material: HYORC reported material event", 0, meta("b", "other_event", json!([])));
    let f = ask(&conn, filings, json!({ "company": "HYOR" })).unwrap();
    assert_eq!(f["filings"][0]["event"], NOT_READ);
    assert!(f["filings"][0].get("headline").is_none());
    assert_eq!(f["filings"][1]["event"], "earnings results");

    // A fund's filing stored again without its list keeps the list.
    let fund = |list: Value| json!({ "accession_number": "c", "cik": "2", "display_names": ["FUND  (CIK 0000000002)"], "holdings": list });
    file(&conn, "SEC EDGAR 13F-HR", "x", 3, fund(json!([{ "issuer": "ACME", "class": "W EXP", "shares": 1.0 }])));
    file(&conn, "SEC EDGAR 13F-HR", "x", 0, fund(json!([])));
    let f = ask(&conn, filings, json!({ "kind": "fund_holdings" })).unwrap();
    assert_eq!((&f["matching"], &f["filings"][0]["largest_holdings"][0]["class"]), (&json!(1), &json!("W EXP")));
}
