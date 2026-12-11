use super::RawArticle;
use serde::Deserialize;

/// SEC EDGAR — Direct HTTP to SEC's EFTS full-text search API.
/// Fetches recent Form 4 (insider trades), 8-K (material events),
/// Form D (private placements), and 13F (institutional holdings).
///
/// SEC requires User-Agent with name+email. Rate limit: 10 req/sec.
/// No API key needed.
const SEC_USER_AGENT: &str = "Pulse/1.0 (pulse-app@example.com)";

// --- Form 4: Insider Trades ---

#[derive(Deserialize)]
struct EdgarSearchResponse {
    hits: EdgarHits,
}

#[derive(Deserialize)]
struct EdgarHits {
    hits: Vec<EdgarHit>,
}

#[derive(Deserialize)]
struct EdgarHit {
    _source: EdgarSource,
    _id: String,
}

#[derive(Deserialize)]
struct EdgarSource {
    display_names: Option<Vec<String>>,
    file_date: Option<String>,
    period_of_report: Option<String>,
    #[serde(default)]
    form: Option<String>,
    adsh: Option<String>,
    ciks: Option<Vec<String>>,
    file_description: Option<String>,
    /// The 8-K item numbers EDGAR's search index lists for the filing
    /// ("8.01", "9.01"). Only used for the card's wording, never for
    /// `item_numbers` / `event_classification` (those feed the signals).
    #[serde(default)]
    items: Option<Vec<String>>,
}

/// Fetch all financial filings from SEC EDGAR.
pub async fn fetch() -> anyhow::Result<Vec<RawArticle>> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .connect_timeout(std::time::Duration::from_secs(10))
        .build()?;

    let mut articles = Vec::new();

    // Fetch each filing type with delays to respect rate limits
    match fetch_filing_type(&client, "4", "edgar_form4", 50).await {
        Ok(a) => {
            tracing::info!("SEC EDGAR Form 4: {} filings", a.len());
            articles.extend(a);
        }
        Err(e) => tracing::warn!("SEC EDGAR Form 4 failed: {}", e),
    }

    tokio::time::sleep(std::time::Duration::from_millis(200)).await;

    match fetch_filing_type(&client, "8-K", "edgar_8k", 30).await {
        Ok(a) => {
            tracing::info!("SEC EDGAR 8-K: {} filings", a.len());
            articles.extend(a);
        }
        Err(e) => tracing::warn!("SEC EDGAR 8-K failed: {}", e),
    }

    tokio::time::sleep(std::time::Duration::from_millis(200)).await;

    match fetch_filing_type(&client, "D", "edgar_formd", 30).await {
        Ok(a) => {
            tracing::info!("SEC EDGAR Form D: {} filings", a.len());
            articles.extend(a);
        }
        Err(e) => tracing::warn!("SEC EDGAR Form D failed: {}", e),
    }

    tokio::time::sleep(std::time::Duration::from_millis(200)).await;

    // Pre-fetch 13F infotable filenames in ONE batch EFTS query (avoids per-filing lookups)
    let infotable_map = fetch_13f_infotable_map(&client).await.unwrap_or_default();
    if !infotable_map.is_empty() {
        tracing::info!("SEC EDGAR: pre-fetched {} 13F infotable filenames", infotable_map.len());
    }

    match fetch_filing_type_13f(&client, "edgar_13f", 20, &infotable_map).await {
        Ok(a) => {
            tracing::info!("SEC EDGAR 13F-HR: {} filings", a.len());
            articles.extend(a);
        }
        Err(e) => tracing::warn!("SEC EDGAR 13F-HR failed: {}", e),
    }

    tracing::info!("SEC EDGAR total: {} articles", articles.len());
    Ok(articles)
}

/// The fast-moving EDGAR filings only (Form 4 insider trades and 8-K events),
/// for the intraday live-signals run. Form D and 13F change slowly and their
/// infotable downloads are the expensive part, so they stay in the full fetch.
pub async fn fetch_live() -> anyhow::Result<Vec<RawArticle>> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .connect_timeout(std::time::Duration::from_secs(10))
        .build()?;
    let mut articles = Vec::new();
    match fetch_filing_type(&client, "4", "edgar_form4", 50).await {
        Ok(a) => articles.extend(a),
        Err(e) => tracing::warn!("SEC EDGAR Form 4 failed: {}", e),
    }
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    match fetch_filing_type(&client, "8-K", "edgar_8k", 30).await {
        Ok(a) => articles.extend(a),
        Err(e) => tracing::warn!("SEC EDGAR 8-K failed: {}", e),
    }
    Ok(articles)
}

/// Fetch a specific filing type from EDGAR's full-text search.
async fn fetch_filing_type(
    client: &reqwest::Client,
    form_type: &str,
    feed_id: &str,
    limit: usize,
) -> anyhow::Result<Vec<RawArticle>> {
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let week_ago = (chrono::Local::now() - chrono::Duration::days(7))
        .format("%Y-%m-%d")
        .to_string();

    // EDGAR full-text search system (EFTS)
    let url = format!(
        "https://efts.sec.gov/LATEST/search-index?q=%22%22&dateRange=custom&startdt={}&enddt={}&forms={}&from=0&size={}",
        week_ago, today, form_type, limit
    );

    super::API_CALLS.sec_edgar.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let resp = client
        .get(&url)
        .header("User-Agent", SEC_USER_AGENT)
        .header("Accept", "application/json")
        .send()
        .await?;

    if !resp.status().is_success() {
        // Fallback: try the RSS feed approach
        return fetch_via_rss(client, form_type, feed_id).await;
    }

    let data: EdgarSearchResponse = match resp.json().await {
        Ok(d) => d,
        Err(_) => return fetch_via_rss(client, form_type, feed_id).await,
    };

    let mut articles = Vec::new();
    let mut form4_xml_count = 0;
    let mut eight_k_parsed = 0;

    for hit in data.hits.hits {
        let src = hit._source;
        let display_names = src.display_names.as_deref().unwrap_or(&[]);
        let entity = display_names
            .iter()
            .find(|n| !n.contains("CIK"))
            .or(display_names.first())
            .map(|n| n.split("  (CIK").next().unwrap_or(n).trim().to_string())
            .unwrap_or_else(|| "Unknown Entity".to_string());

        let form = src.form.as_deref().unwrap_or(form_type).to_string();
        let file_date = src.file_date.clone();
        let accession = src.adsh.clone().unwrap_or_else(|| hit._id.clone());
        let cik = src.ciks.as_ref().and_then(|c| c.last().cloned());

        let base_url = format!(
            "https://www.sec.gov/Archives/edgar/data/{}/{}",
            cik.as_deref().unwrap_or("0"),
            accession.replace('-', "")
        );

        // For Form 4: download and parse the actual XML for transaction details
        // Cap at 15 to leave rate-limit budget for 13F infotable downloads
        // The caps count attempts, not successes: counting only successes let
        // a run of failing downloads walk the whole list at up to 3 requests
        // each (~300 SEC requests per live run).
        let form4_data = if form == "4" && form4_xml_count < 15 {
            form4_xml_count += 1;
            download_form4_xml(client, &base_url, &accession).await.ok()
        } else { None };

        // For 8-K: download HTML and parse Item numbers
        // Cap at 10 to leave rate-limit budget for 13F infotable downloads
        let eight_k_data = if form == "8-K" && eight_k_parsed < 10 {
            eight_k_parsed += 1;
            match download_8k_items(client, &base_url).await {
                Ok(data) => Some(data),
                Err(_) => {
                    // Fallback: set default classification so classify_ambiguous_8ks can find it
                    Some(EightKData {
                        item_numbers: vec![],
                        event_classification: "other_event".to_string(),
                        event_severity: 0.3,
                        content_preview: String::new(),
                    })
                }
            }
        } else if form == "8-K" {
            // Over the parse limit — still tag as other_event for later LLM classification
            Some(EightKData {
                item_numbers: vec![],
                event_classification: "other_event".to_string(),
                event_severity: 0.3,
                content_preview: String::new(),
            })
        } else { None };

        let (title, content_snippet) = if let Some(ref f4) = form4_data {
            build_form4_text(&entity, f4)
        } else if eight_k_data.is_some() {
            build_8k_text(&entity, eight_k_items_for_text(src.items.as_deref(), eight_k_data.as_ref()))
        } else {
            build_filing_text(&form, &entity, &src)
        };

        let mut metadata = serde_json::json!({
            "filing_type": form,
            "accession_number": accession,
            "entity_name": entity,
            "file_date": file_date,
            "cik": cik,
            "display_names": display_names,
        });

        // Merge Form 4 transaction data
        if let Some(f4) = form4_data {
            metadata["transaction_code"] = serde_json::json!(f4.transaction_code);
            metadata["shares"] = serde_json::json!(f4.shares);
            metadata["price_per_share"] = serde_json::json!(f4.price_per_share);
            metadata["total_value"] = serde_json::json!(f4.total_value);
            metadata["is_officer"] = serde_json::json!(f4.is_officer);
            metadata["is_director"] = serde_json::json!(f4.is_director);
            metadata["is_ten_percent_owner"] = serde_json::json!(f4.is_ten_percent_owner);
            metadata["officer_title"] = serde_json::json!(f4.officer_title);
            metadata["owner_name"] = serde_json::json!(f4.owner_name);
            metadata["post_transaction_shares"] = serde_json::json!(f4.post_transaction_shares);
            metadata["ownership_type"] = serde_json::json!(f4.ownership_type);
            let (classification, signal_weight) = classify_insider_trade(&f4);
            metadata["trade_classification"] = serde_json::json!(classification);
            metadata["signal_weight"] = serde_json::json!(signal_weight);
        }

        // Merge 8-K event data
        if let Some(ek) = eight_k_data {
            metadata["item_numbers"] = serde_json::json!(ek.item_numbers);
            metadata["event_classification"] = serde_json::json!(ek.event_classification);
            metadata["event_severity"] = serde_json::json!(ek.event_severity);
            metadata["content_preview"] = serde_json::json!(ek.content_preview);
        }

        articles.push(RawArticle {
            title,
            url: base_url,
            source_name: format!("SEC EDGAR {}", form),
            source_url: "https://www.sec.gov".to_string(),
            published_at: file_date,
            content_snippet,
            sector: "finance".to_string(),
            feed_id: feed_id.to_string(),
            language: "en".to_string(),
            source_type: "financial".to_string(),
            financial_metadata: Some(serde_json::to_string(&metadata).unwrap_or_default()),
        });
    }

    if form4_xml_count > 0 {
        tracing::info!("SEC EDGAR: parsed {} Form 4 XMLs with transaction details", form4_xml_count);
    }
    if eight_k_parsed > 0 {
        tracing::info!("SEC EDGAR: parsed {} 8-K filings with event classification", eight_k_parsed);
    }
    Ok(articles)
}

/// Fallback: fetch recent filings via SEC's RSS feeds.
async fn fetch_via_rss(
    client: &reqwest::Client,
    form_type: &str,
    feed_id: &str,
) -> anyhow::Result<Vec<RawArticle>> {
    // SEC provides RSS feeds for recent filings
    let url = format!(
        "https://www.sec.gov/cgi-bin/browse-edgar?action=getcompany&type={}&dateb=&owner=include&count=40&search_text=&action=getcompany&output=atom",
        form_type
    );

    super::API_CALLS.sec_edgar.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let resp = client
        .get(&url)
        .header("User-Agent", SEC_USER_AGENT)
        .send()
        .await?;

    if !resp.status().is_success() {
        // Final fallback: use EDGAR's recent filings RSS
        return fetch_recent_filings_rss(client, form_type, feed_id).await;
    }

    let body = resp.text().await?;

    // Parse the Atom feed for filing entries
    let mut articles = Vec::new();
    for entry in body.split("<entry>").skip(1).take(30) {
        let title = extract_xml_field(entry, "title").unwrap_or_default();
        let link = extract_xml_attr(entry, "link", "href").unwrap_or_default();
        let updated = extract_xml_field(entry, "updated");
        let summary = extract_xml_field(entry, "summary").unwrap_or_default();

        if title.is_empty() || link.is_empty() {
            continue;
        }

        let metadata = serde_json::json!({
            "filing_type": form_type,
            "source": "rss_fallback",
        });

        articles.push(RawArticle {
            title: format!("[SEC {}] {}", form_type, clean_html(&title)),
            url: link,
            source_name: format!("SEC EDGAR {}", form_type),
            source_url: "https://www.sec.gov".to_string(),
            published_at: updated,
            content_snippet: clean_html(&summary),
            sector: "finance".to_string(),
            feed_id: feed_id.to_string(),
            language: "en".to_string(),
            source_type: "financial".to_string(),
            financial_metadata: Some(serde_json::to_string(&metadata).unwrap_or_default()),
        });
    }

    tracing::info!(
        "SEC EDGAR {} (RSS fallback): {} filings",
        form_type,
        articles.len()
    );
    Ok(articles)
}

/// Use SEC's latest filings RSS feed as last resort.
async fn fetch_recent_filings_rss(
    client: &reqwest::Client,
    form_type: &str,
    feed_id: &str,
) -> anyhow::Result<Vec<RawArticle>> {
    let url = format!(
        "https://www.sec.gov/cgi-bin/browse-edgar?action=getcompany&type={}&dateb=&owner=include&count=20&search_text=&action=getcompany&output=atom",
        form_type
    );

    super::API_CALLS.sec_edgar.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let resp = client
        .get(&url)
        .header("User-Agent", SEC_USER_AGENT)
        .send()
        .await?;

    let body = resp.text().await?;
    let mut articles = Vec::new();

    // Simple XML parsing for Atom entries
    for entry in body.split("<entry>").skip(1).take(20) {
        let title = extract_xml_field(entry, "title").unwrap_or_default();
        let link = extract_xml_attr(entry, "link", "href").unwrap_or_default();
        let updated = extract_xml_field(entry, "updated");

        if title.is_empty() {
            continue;
        }

        let metadata = serde_json::json!({
            "filing_type": form_type,
            "source": "recent_filings_rss",
        });

        articles.push(RawArticle {
            title: format!("[SEC {}] {}", form_type, clean_html(&title)),
            url: if link.is_empty() {
                format!("https://www.sec.gov/cgi-bin/browse-edgar?type={}", form_type)
            } else {
                link
            },
            source_name: format!("SEC EDGAR {}", form_type),
            source_url: "https://www.sec.gov".to_string(),
            published_at: updated,
            content_snippet: format!("SEC {} filing by {}", form_type, clean_html(&title)),
            sector: "finance".to_string(),
            feed_id: feed_id.to_string(),
            language: "en".to_string(),
            source_type: "financial".to_string(),
            financial_metadata: Some(serde_json::to_string(&metadata).unwrap_or_default()),
        });
    }

    tracing::info!(
        "SEC EDGAR {} (recent filings RSS): {} filings",
        form_type,
        articles.len()
    );
    Ok(articles)
}

/// Parsed Form 4 transaction data from XML.
struct Form4Data {
    transaction_code: String,   // P=Purchase, S=Sale, A=Award, M=Exercise, G=Gift, F=Tax
    shares: f64,
    price_per_share: f64,
    total_value: f64,
    is_officer: bool,
    is_director: bool,
    is_ten_percent_owner: bool,
    officer_title: String,
    owner_name: String,
    post_transaction_shares: f64,
    ownership_type: String,     // D=Direct, I=Indirect
}

/// Download and parse Form 4 XML from EDGAR filing.
async fn download_form4_xml(
    client: &reqwest::Client,
    base_url: &str,
    accession: &str,
) -> anyhow::Result<Form4Data> {
    // The filing index lists all documents. The primary XML is usually {accession}.xml
    let accession_nodash = accession.replace('-', "");
    // Try the direct XML URL pattern
    let xml_url = format!("{}/{}.xml", base_url, accession_nodash);

    super::API_CALLS.sec_edgar.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let resp = client
        .get(&xml_url)
        .header("User-Agent", SEC_USER_AGENT)
        .send()
        .await?;

    let xml = if resp.status().is_success() {
        resp.text().await?
    } else {
        // Try index page to find XML document
        let index_url = format!("{}/", base_url);
        super::API_CALLS.sec_edgar.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let index_resp = client
            .get(&index_url)
            .header("User-Agent", SEC_USER_AGENT)
            .send()
            .await?;

        if !index_resp.status().is_success() {
            anyhow::bail!("Form 4 index not available");
        }

        let index_html = index_resp.text().await?;
        // Find .xml link in the index
        let xml_file = index_html
            .split("href=\"")
            .skip(1)
            .filter_map(|s| s.split('"').next())
            .find(|href| href.ends_with(".xml") && !href.contains("R1") && !href.contains("R2") && !href.contains("xsl"))
            .ok_or_else(|| anyhow::anyhow!("No XML found in Form 4 index"))?;

        let full_xml_url = if xml_file.starts_with("http") {
            xml_file.to_string()
        } else {
            format!("{}/{}", base_url, xml_file)
        };

        tokio::time::sleep(std::time::Duration::from_millis(120)).await;

        super::API_CALLS.sec_edgar.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let xml_resp = client
            .get(&full_xml_url)
            .header("User-Agent", SEC_USER_AGENT)
            .send()
            .await?;

        if !xml_resp.status().is_success() {
            anyhow::bail!("Form 4 XML download failed");
        }
        xml_resp.text().await?
    };

    // Rate limit
    tokio::time::sleep(std::time::Duration::from_millis(120)).await;

    parse_form4_xml(&xml)
}

/// Parse Form 4 XML to extract transaction details.
fn parse_form4_xml(xml: &str) -> anyhow::Result<Form4Data> {
    // Extract reporting owner info
    let owner_name = extract_xml_field(xml, "rptOwnerName")
        .unwrap_or_default();
    let is_officer = xml.contains("<isOfficer>1</isOfficer>")
        || xml.contains("<isOfficer>true</isOfficer>");
    let is_director = xml.contains("<isDirector>1</isDirector>")
        || xml.contains("<isDirector>true</isDirector>");
    let is_ten_percent_owner = xml.contains("<isTenPercentOwner>1</isTenPercentOwner>")
        || xml.contains("<isTenPercentOwner>true</isTenPercentOwner>");
    let officer_title = extract_xml_field(xml, "officerTitle")
        .unwrap_or_default();

    // Extract the first non-derivative transaction
    let (transaction_code, shares, price, ownership) = if let Some(txn_block) =
        xml.split("<nonDerivativeTransaction>").nth(1)
    {
        let code = extract_xml_nested_value(txn_block, "transactionCode")
            .unwrap_or_else(|| "?".to_string());
        let shares = extract_xml_nested_value(txn_block, "transactionShares")
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(0.0);
        let price = extract_xml_nested_value(txn_block, "transactionPricePerShare")
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(0.0);
        let ownership = extract_xml_nested_value(txn_block, "directOrIndirectOwnership")
            .unwrap_or_else(|| "D".to_string());
        (code, shares, price, ownership)
    } else {
        // Try nonDerivativeHolding (no transaction, just position report)
        ("H".to_string(), 0.0, 0.0, "D".to_string())
    };

    // Post-transaction shares
    let post_shares = xml
        .split("<sharesOwnedFollowingTransaction>")
        .nth(1)
        .and_then(|s| extract_xml_field(s, "value"))
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0);

    let total_value = shares * price;

    Ok(Form4Data {
        transaction_code,
        shares,
        price_per_share: price,
        total_value,
        is_officer,
        is_director,
        is_ten_percent_owner,
        officer_title,
        owner_name,
        post_transaction_shares: post_shares,
        ownership_type: ownership,
    })
}

/// Extract a <value>X</value> nested inside a parent element.
fn extract_xml_nested_value(block: &str, parent_tag: &str) -> Option<String> {
    let open = format!("<{}", parent_tag);
    let start = block.find(&open)?;
    let section = &block[start..];
    // Find <value>X</value> within this section
    let val_start = section.find("<value>")? + 7;
    let val_end = section[val_start..].find("</value>")? + val_start;
    Some(section[val_start..val_end].trim().to_string())
}

/// Classify an insider trade into signal categories.
/// Returns (classification, signal_weight).
fn classify_insider_trade(f4: &Form4Data) -> (&'static str, f64) {
    match f4.transaction_code.as_str() {
        "P" => {
            // Open market purchase — strongest signal
            if f4.is_officer && f4.total_value >= 100_000.0 {
                ("strong_buy", 1.0)
            } else if f4.is_officer && f4.total_value >= 25_000.0 {
                ("moderate_buy", 0.7)
            } else if f4.is_director && f4.total_value >= 50_000.0 {
                ("moderate_buy", 0.6)
            } else if f4.total_value >= 10_000.0 {
                ("small_buy", 0.3)
            } else {
                ("minimal_buy", 0.1)
            }
        }
        "S" => {
            // Sale — usually routine but can be informative
            if f4.is_officer && f4.post_transaction_shares > 0.0 && f4.shares > 0.0 {
                let pct_sold = f4.shares / (f4.post_transaction_shares + f4.shares);
                if pct_sold > 0.20 {
                    ("informative_sale", -0.3)
                } else {
                    ("routine_sale", 0.0)
                }
            } else {
                ("routine_sale", 0.0)
            }
        }
        "A" => ("award", 0.0),          // Stock award — no signal
        "M" => ("option_exercise", 0.0), // Option exercise — usually routine
        "G" => ("gift", 0.0),           // Gift — no signal
        "F" => ("tax_withholding", 0.0), // Tax withholding sale — no signal
        "H" => ("holding_report", 0.0), // Just a position report
        _ => ("unknown", 0.0),
    }
}

/// Parsed 8-K event data.
struct EightKData {
    item_numbers: Vec<String>,
    event_classification: String,
    event_severity: f64,       // 0.0 to 1.0 (negative events use negative in cross-signal)
    content_preview: String,   // First ~500 chars of filing content
}

/// SEC 8-K Item number → event classification and severity.
/// Based on SEC standardized Item numbers.
fn classify_8k_items(items: &[String]) -> (String, f64) {
    for item in items {
        let (class, sev) = match item.as_str() {
            "2.01" => ("acquisition_completion", 0.9),
            "2.02" => ("earnings_results", 0.85),
            "1.01" => ("material_agreement", 0.8),
            "7.01" => ("regulation_fd", 0.7),
            "2.05" => ("restructuring", -0.6),
            "2.06" => ("material_impairment", -0.8),
            "1.02" => ("agreement_termination", -0.5),
            "3.01" => ("delisting_notice", -0.9),
            "4.01" => ("auditor_change", -0.4),
            "5.02" => ("executive_change", 0.5),
            "5.01" => ("corporate_governance", 0.3),
            "5.03" => ("bylaws_amendment", 0.2),
            "5.07" => ("shareholder_vote", 0.4),
            "8.01" => ("other_event", 0.3),
            "9.01" => continue,
            _ => continue,
        };
        return (class.to_string(), sev);
    }
    ("routine_filing".to_string(), 0.1)
}

/// Download 8-K filing and extract Item numbers.
async fn download_8k_items(
    client: &reqwest::Client,
    base_url: &str,
) -> anyhow::Result<EightKData> {
    // Download the filing index to find the main 8-K document
    let index_url = format!("{}/", base_url);
    super::API_CALLS.sec_edgar.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let resp = client
        .get(&index_url)
        .header("User-Agent", SEC_USER_AGENT)
        .send()
        .await?;

    if !resp.status().is_success() {
        anyhow::bail!("8-K index not available");
    }

    let index_html = resp.text().await?;

    // Find the primary 8-K document (usually .htm or .html, not exhibits).
    // 2026-07-23: this previously matched SEC.gov's own site-navigation links
    // (/index.htm, /search/search.htm, etc.) — they appear earlier in the
    // page than the actual per-filing directory table and pass the same
    // extension/exhibit filter, so `.find()` always landed on nav chrome
    // instead of the real document. Verified live: EVERY one of 1,584
    // stored 8-K stories ended up with an empty content_preview and the
    // "other_event" placeholder classification — 0% ever got a real
    // severity. Fix: require the href to actually live inside the filing's
    // own EDGAR directory, and skip the filing's own index/metadata pages
    // (which also sit in that directory and match the extension filter).
    let doc_href = index_html
        .split("href=\"")
        .skip(1)
        .filter_map(|s| s.split('"').next())
        .find(|href| {
            let h = href.to_lowercase();
            (h.ends_with(".htm") || h.ends_with(".html"))
                && h.contains("/archives/edgar/data/")
                && !h.contains("-index.htm") && !h.contains("-index-headers.htm")
                && !h.contains("ex-") && !h.contains("exhibit")
                && !h.contains("r1.htm") && !h.contains("r2.htm")
        });

    let doc_url = match doc_href {
        Some(href) if href.starts_with("http") => href.to_string(),
        // SEC's directory listing uses root-relative absolute paths
        // (/Archives/edgar/data/...) — joining these to base_url instead of
        // the domain produced a malformed, doubled-up URL that 404s.
        Some(href) if href.starts_with('/') => format!("https://www.sec.gov{}", href),
        Some(href) => format!("{}/{}", base_url, href),
        None => anyhow::bail!("No 8-K document found in index"),
    };

    tokio::time::sleep(std::time::Duration::from_millis(120)).await;

    super::API_CALLS.sec_edgar.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let doc_resp = client
        .get(&doc_url)
        .header("User-Agent", SEC_USER_AGENT)
        .send()
        .await?;

    if !doc_resp.status().is_success() {
        anyhow::bail!("8-K document download failed");
    }

    let body = doc_resp.text().await?;
    tokio::time::sleep(std::time::Duration::from_millis(120)).await;

    // Extract Item numbers from the HTML
    let item_numbers = extract_8k_item_numbers(&body);

    // Get clean text preview (strip HTML)
    let clean_text = clean_html(&body);
    let content_preview: String = clean_text.chars().take(500).collect();

    let (event_classification, event_severity) = classify_8k_items(&item_numbers);

    Ok(EightKData {
        item_numbers,
        event_classification,
        event_severity,
        content_preview,
    })
}

/// Extract Item numbers from 8-K filing HTML.
/// Items appear as "Item 1.01", "Item 2.02", etc. in the document text.
fn extract_8k_item_numbers(html: &str) -> Vec<String> {
    let text = clean_html(html).to_lowercase();
    let mut items = Vec::new();
    let mut seen = std::collections::HashSet::new();

    // Match patterns like "item 1.01", "item 2.02", etc.
    let mut pos = 0;
    while let Some(idx) = text[pos..].find("item ") {
        let start = pos + idx + 5;
        if start + 4 <= text.len() {
            let candidate = &text[start..start + 4];
            // Must be X.XX format (digit.digit digit)
            let chars: Vec<char> = candidate.chars().collect();
            if chars.len() >= 4
                && chars[0].is_ascii_digit()
                && chars[1] == '.'
                && chars[2].is_ascii_digit()
                && chars[3].is_ascii_digit()
            {
                let item = format!("{}.{}{}", chars[0], chars[2], chars[3]);
                if seen.insert(item.clone()) {
                    items.push(item);
                }
            }
        }
        pos = start;
    }

    items
}

/// The item numbers a card's words come from: EDGAR's search index when it
/// lists them (it does for every 8-K, read or not), else the ones read from the
/// downloaded document.
fn eight_k_items_for_text<'a>(index_items: Option<&'a [String]>, ek: Option<&'a EightKData>) -> &'a [String] {
    match index_items {
        Some(items) if !items.is_empty() => items,
        _ => ek.map(|e| e.item_numbers.as_slice()).unwrap_or(&[]),
    }
}

/// One SEC 8-K item in plain words: (headline phrase, summary phrase).
/// Item 9.01 (attached exhibits) and unknown items have none.
fn eight_k_item_words(item: &str) -> Option<(&'static str, &'static str)> {
    let words = match item.trim() {
        "1.01" => ("signs a major agreement", "signed a major agreement"),
        "1.02" => ("ends a major agreement", "ended a major agreement"),
        "1.03" => ("enters bankruptcy or receivership", "went into bankruptcy or receivership"),
        "1.04" => ("gets a mine safety order", "received a mine safety shutdown order"),
        "1.05" => ("reports a cybersecurity incident", "reported a cybersecurity incident"),
        "2.01" => ("completes a purchase or sale of assets", "completed a purchase or sale of a business or assets"),
        "2.02" => ("reports financial results", "reported its financial results"),
        "2.03" => ("takes on new debt", "took on new debt or a similar obligation"),
        "2.04" => ("has a debt called in early", "had a debt or obligation called in early"),
        "2.05" => ("announces job cuts or exit costs", "announced job cuts, closures or other exit costs"),
        "2.06" => ("writes down the value of assets", "wrote down the value of some of its assets"),
        "3.01" => ("gets a stock exchange listing notice", "received a notice about its stock exchange listing"),
        "3.02" => ("sells shares privately", "sold shares outside a public offering"),
        "3.03" => ("changes shareholder rights", "changed the rights of its shareholders"),
        "4.01" => ("changes auditor", "changed its auditor"),
        "4.02" => ("says past financial statements are unreliable", "said earlier financial statements can no longer be relied on"),
        "5.01" => ("has a change of control", "had a change in who controls the company"),
        "5.02" => ("changes directors or top officers", "changed its directors or top officers"),
        "5.03" => ("changes its charter, bylaws or fiscal year", "changed its charter, bylaws or fiscal year"),
        "5.04" => ("pauses trading in its retirement plans", "paused trading in its employee retirement plans"),
        "5.05" => ("changes its code of ethics", "changed or waived its code of ethics"),
        "5.06" => ("is no longer a shell company", "stopped being a shell company"),
        "5.07" => ("reports shareholder vote results", "reported the results of a shareholder vote"),
        "5.08" => ("sets a date for director nominations", "set a date for shareholders to nominate directors"),
        "6.01" | "6.02" | "6.03" | "6.04" | "6.05" => (
            "updates its asset-backed securities",
            "gave an update on its asset-backed securities",
        ),
        "7.01" => ("shares a press release or investor update", "shared a press release or investor presentation"),
        "8.01" => ("shares other company news", "shared other news it considers important"),
        _ => return None,
    };
    Some(words)
}

/// What an 8-K is, for a reader who has never seen one.
const EIGHT_K_INTRO: &str = "a current report (8-K), which US-listed companies send the SEC within four business days of an important event";

/// Plain-words title and summary for an 8-K card, from its item numbers.
/// The headline leads with the most specific item (7.01 and 8.01 are the
/// catch-alls, so they lead only when nothing else is there); the summary
/// names every item. No classification codes or severity numbers: those stay
/// in the story's metadata for the signals.
fn build_8k_text(entity: &str, items: &[String]) -> (String, String) {
    let mut seen = std::collections::HashSet::new();
    let known: Vec<(&str, (&'static str, &'static str))> = items
        .iter()
        .filter_map(|i| eight_k_item_words(i).map(|w| (i.trim(), w)))
        .filter(|(_, (_, summary))| seen.insert(*summary))
        .collect();
    let has_exhibits = items.iter().any(|i| i.trim() == "9.01");

    if known.is_empty() {
        let title = format!("{} files a current report with the SEC (8-K)", entity);
        let mut snippet = format!("{} filed {}.", entity, EIGHT_K_INTRO);
        if has_exhibits {
            snippet.push_str(" It only attaches financial statements or other documents.");
        } else {
            snippet.push_str(" Pulse did not read what it is about; the filing itself has the details.");
        }
        return (title, snippet);
    }

    let lead = known
        .iter()
        .min_by_key(|(i, _)| headline_rank(i))
        .unwrap_or(&known[0]);
    let title = format!("{} {}", entity, lead.1.0);

    let phrases: Vec<&str> = known.iter().map(|(_, (_, s))| *s).collect();
    let mut snippet = format!(
        "{} filed {}. In it, the company {}.",
        entity,
        EIGHT_K_INTRO,
        join_plain(&phrases)
    );
    if has_exhibits {
        snippet.push_str(" Financial statements or other documents are attached.");
    }
    (title, snippet)
}

/// Which item leads the headline when a filing has several: the ones a
/// reader most needs to see first (bankruptcy, unreliable accounts, a hack,
/// a listing notice) come before routine ones, and the catch-alls 7.01 and
/// 8.01 come last. Items not listed keep their filing order after these.
fn headline_rank(item: &str) -> usize {
    const ORDER: [&str; 16] = [
        "1.03", "4.02", "1.05", "3.01", "5.01", "2.04", "2.06", "2.05", "2.01", "1.02", "4.01", "2.02",
        "1.01", "5.02", "2.03", "3.02",
    ];
    match item {
        "7.01" => ORDER.len() + 1,
        "8.01" => ORDER.len() + 2,
        _ => ORDER.iter().position(|o| *o == item).unwrap_or(ORDER.len()),
    }
}

/// "a", "a and b", "a, b and c".
fn join_plain(parts: &[&str]) -> String {
    match parts {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} and {}", rest.join(", "), last),
    }
}

// --- 13F-HR: Institutional Holdings ---

/// Parsed 13F holding entry.
struct Holding {
    issuer_name: String,
    title_of_class: String,
    cusip: String,
    value_thousands: f64,   // Market value in thousands of dollars
    shares: f64,
}

/// Pre-fetch all 13F infotable filenames in one EFTS batch query.
/// Returns a map of accession_number → infotable_filename.
async fn fetch_13f_infotable_map(
    client: &reqwest::Client,
) -> anyhow::Result<std::collections::HashMap<String, String>> {
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let week_ago = (chrono::Local::now() - chrono::Duration::days(7))
        .format("%Y-%m-%d")
        .to_string();

    // Single EFTS query: get all 13F-HR documents from past week (returns both primary_doc and infotable entries)
    let url = format!(
        "https://efts.sec.gov/LATEST/search-index?q=%22%22&dateRange=custom&startdt={}&enddt={}&forms=13F-HR&from=0&size=200",
        week_ago, today
    );

    super::API_CALLS.sec_edgar.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let resp = client
        .get(&url)
        .header("User-Agent", SEC_USER_AGENT)
        .header("Accept", "application/json")
        .send()
        .await?;

    if !resp.status().is_success() {
        anyhow::bail!("EFTS 13F batch search failed: {}", resp.status());
    }

    let body: serde_json::Value = resp.json().await?;
    let hits = body.get("hits")
        .and_then(|h| h.get("hits"))
        .and_then(|h| h.as_array())
        .ok_or_else(|| anyhow::anyhow!("No EFTS hits for 13F batch"))?;

    let mut map = std::collections::HashMap::new();

    for hit in hits {
        if let Some(id) = hit.get("_id").and_then(|v| v.as_str()) {
            let lower = id.to_lowercase();
            // Only keep infotable entries (not primary_doc)
            let is_infotable = lower.contains("infotable") || lower.contains("information_table")
                || lower.contains("informationtable")
                || (lower.ends_with(".xml") && !lower.contains("primary_doc"));

            if is_infotable
                && let Some((accession, filename)) = id.split_once(':') {
                    map.insert(accession.to_string(), filename.to_string());
                }
        }
    }

    Ok(map)
}

/// Fetch 13F-HR filings with holdings data using pre-built infotable map.
async fn fetch_filing_type_13f(
    client: &reqwest::Client,
    feed_id: &str,
    limit: usize,
    infotable_map: &std::collections::HashMap<String, String>,
) -> anyhow::Result<Vec<RawArticle>> {
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let week_ago = (chrono::Local::now() - chrono::Duration::days(7))
        .format("%Y-%m-%d")
        .to_string();

    let url = format!(
        "https://efts.sec.gov/LATEST/search-index?q=%22%22&dateRange=custom&startdt={}&enddt={}&forms=13F-HR&from=0&size={}",
        week_ago, today, limit
    );

    super::API_CALLS.sec_edgar.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let resp = client
        .get(&url)
        .header("User-Agent", SEC_USER_AGENT)
        .header("Accept", "application/json")
        .send()
        .await?;

    if !resp.status().is_success() {
        return fetch_via_rss(client, "13F-HR", feed_id).await;
    }

    let data: EdgarSearchResponse = match resp.json().await {
        Ok(d) => d,
        Err(_) => return fetch_via_rss(client, "13F-HR", feed_id).await,
    };

    let mut articles = Vec::new();
    let mut thirteenf_parsed = 0;

    for hit in data.hits.hits {
        let src = hit._source;
        let display_names = src.display_names.as_deref().unwrap_or(&[]);
        let entity = display_names
            .iter()
            .find(|n| !n.contains("CIK"))
            .or(display_names.first())
            .map(|n| n.split("  (CIK").next().unwrap_or(n).trim().to_string())
            .unwrap_or_else(|| "Unknown Entity".to_string());

        let form = src.form.as_deref().unwrap_or("13F-HR").to_string();
        let file_date = src.file_date.clone();
        let accession = src.adsh.clone().unwrap_or_else(|| hit._id.clone());
        let cik = src.ciks.as_ref().and_then(|c| c.last().cloned());

        let cik_str = cik.as_deref().unwrap_or("0");
        let cik_trimmed = cik_str.trim_start_matches('0');
        let acc_nodash = accession.replace('-', "");
        let base_url = format!(
            "https://www.sec.gov/Archives/edgar/data/{}/{}",
            cik_str, acc_nodash
        );

        // Download holdings using pre-fetched infotable filename (no per-filing EFTS lookup)
        let holdings_data = if thirteenf_parsed < 15 {
            if let Some(filename) = infotable_map.get(&accession) {
                let download_url = format!(
                    "https://www.sec.gov/Archives/edgar/data/{}/{}/{}",
                    cik_trimmed, acc_nodash, filename
                );
                // 500ms delay to stay well under SEC rate limit
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                match download_and_parse_13f(client, &download_url).await {
                    Ok(holdings) => {
                        thirteenf_parsed += 1;
                        Some(holdings)
                    }
                    Err(e) => {
                        tracing::warn!("13F holdings failed for {}: {}", entity, e);
                        None
                    }
                }
            } else {
                None // No infotable filename found in batch
            }
        } else {
            None
        };

        let (title, content_snippet) = if let Some(ref holdings) = holdings_data {
            build_13f_text(&entity, holdings)
        } else {
            build_filing_text(&form, &entity, &src)
        };

        let mut metadata = serde_json::json!({
            "filing_type": form,
            "accession_number": accession,
            "entity_name": entity,
            "file_date": file_date,
            "cik": cik,
            "display_names": display_names,
        });

        if let Some(ref holdings) = holdings_data {
            let holdings_json: Vec<serde_json::Value> = holdings.iter().map(|h| {
                serde_json::json!({
                    "issuer": h.issuer_name,
                    "class": h.title_of_class,
                    "cusip": h.cusip,
                    "value_thousands": h.value_thousands,
                    "shares": h.shares,
                })
            }).collect();
            metadata["holdings"] = serde_json::json!(holdings_json);
            metadata["total_holdings_count"] = serde_json::json!(holdings.len());
            let total_value: f64 = holdings.iter().map(|h| h.value_thousands).sum();
            metadata["total_portfolio_value_thousands"] = serde_json::json!(total_value);
        }

        articles.push(RawArticle {
            title,
            url: base_url,
            source_name: format!("SEC EDGAR {}", form),
            source_url: "https://www.sec.gov".to_string(),
            published_at: file_date,
            content_snippet,
            sector: "finance".to_string(),
            feed_id: feed_id.to_string(),
            language: "en".to_string(),
            source_type: "financial".to_string(),
            financial_metadata: Some(serde_json::to_string(&metadata).unwrap_or_default()),
        });
    }

    if thirteenf_parsed > 0 {
        tracing::info!("SEC EDGAR: parsed {} 13F filings with holdings data", thirteenf_parsed);
    }

    Ok(articles)
}

/// Download and parse a 13F infotable XML from a known URL.
async fn download_and_parse_13f(
    client: &reqwest::Client,
    url: &str,
) -> anyhow::Result<Vec<Holding>> {
    super::API_CALLS.sec_edgar.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let resp = client
        .get(url)
        .header("User-Agent", SEC_USER_AGENT)
        .send()
        .await?;

    if !resp.status().is_success() {
        anyhow::bail!("13F infotable download failed: HTTP {}", resp.status());
    }

    let xml = resp.text().await?;

    if xml.contains("Request Rate Threshold Exceeded") || xml.contains("SEC.gov | Request Rate") {
        anyhow::bail!("SEC rate limit hit during 13F infotable download");
    }
    if !xml.trim_start().starts_with("<?xml") && !xml.trim_start().starts_with("<informationTable")
        && !xml.trim_start().starts_with("<ns1:informationTable") {
        anyhow::bail!("13F infotable response is not XML");
    }

    parse_13f_xml(&xml)
}

/// Parse 13F informationTable.xml to extract top holdings by value.
fn parse_13f_xml(xml: &str) -> anyhow::Result<Vec<Holding>> {
    let mut holdings = Vec::new();

    // Split on <infoTable> entries (namespace variations: ns1:infoTable, infoTable)
    // The XML uses either <infoTable> or <ns1:infoTable> depending on the filer
    let entry_splits: Vec<&str> = if xml.contains("<ns1:infoTable>") {
        xml.split("<ns1:infoTable>").skip(1).collect()
    } else if xml.contains("<infoTable>") {
        xml.split("<infoTable>").skip(1).collect()
    } else {
        // Try case-insensitive search for the tag
        Vec::new()
    };

    for entry in entry_splits {
        let issuer = extract_13f_field(entry, "nameOfIssuer")
            .unwrap_or_default();
        let class = extract_13f_field(entry, "titleOfClass")
            .unwrap_or_default();
        let cusip = extract_13f_field(entry, "cusip")
            .unwrap_or_default();
        let value = extract_13f_field(entry, "value")
            .and_then(|s| s.replace(',', "").parse::<f64>().ok())
            .unwrap_or(0.0);
        let shares = extract_13f_field(entry, "sshPrnamt")
            .and_then(|s| s.replace(',', "").parse::<f64>().ok())
            .unwrap_or(0.0);

        if !issuer.is_empty() && value > 0.0 {
            holdings.push(Holding {
                issuer_name: issuer,
                title_of_class: class,
                cusip,
                value_thousands: value,
                shares,
            });
        }
    }

    // Sort by value descending, keep top 50
    holdings.sort_by(|a, b| b.value_thousands.partial_cmp(&a.value_thousands).unwrap_or(std::cmp::Ordering::Equal));
    holdings.truncate(50);

    if holdings.is_empty() {
        anyhow::bail!("No holdings found in 13F XML");
    }

    tracing::debug!("13F: parsed {} holdings (top by value)", holdings.len());
    Ok(holdings)
}

/// Extract field from 13F XML entry, handling namespace prefixes.
fn extract_13f_field(entry: &str, field: &str) -> Option<String> {
    // Try with ns1: prefix first, then without
    let prefixed = format!("ns1:{}", field);
    extract_xml_field(entry, &prefixed)
        .or_else(|| extract_xml_field(entry, field))
}

/// Build human-readable title/snippet for a 13F filing with holdings.
fn build_13f_text(entity: &str, holdings: &[Holding]) -> (String, String) {
    let total_value: f64 = holdings.iter().map(|h| h.value_thousands).sum();
    let total_value_display = if total_value >= 1_000_000.0 {
        format!("${:.1}B", total_value / 1_000_000.0)
    } else if total_value >= 1_000.0 {
        format!("${:.0}M", total_value / 1_000.0)
    } else {
        format!("${:.0}K", total_value)
    };

    let top_names: Vec<&str> = holdings.iter()
        .take(5)
        .map(|h| h.issuer_name.as_str())
        .collect();

    let title = format!(
        "{} reports {} portfolio ({} holdings) — top: {}",
        entity, total_value_display, holdings.len(),
        top_names.join(", ")
    );

    let snippet = format!(
        "13F institutional holdings: {} reported {} total portfolio value across {} positions. \
         Top holdings: {}.",
        entity, total_value_display, holdings.len(),
        holdings.iter().take(10).map(|h| {
            let val = if h.value_thousands >= 1_000_000.0 {
                format!("${:.1}B", h.value_thousands / 1_000_000.0)
            } else if h.value_thousands >= 1_000.0 {
                format!("${:.0}M", h.value_thousands / 1_000.0)
            } else {
                format!("${:.0}K", h.value_thousands)
            };
            format!("{} ({})", h.issuer_name, val)
        }).collect::<Vec<_>>().join(", ")
    );

    (title, snippet)
}

/// Build human-readable title/snippet for a parsed Form 4.
fn build_form4_text(entity: &str, f4: &Form4Data) -> (String, String) {
    let action = match f4.transaction_code.as_str() {
        "P" => "purchased",
        "S" => "sold",
        "A" => "was awarded",
        "M" => "exercised options for",
        "G" => "gifted",
        "F" => "withheld for taxes",
        _ => "reported transaction of",
    };

    let role = if f4.is_officer && !f4.officer_title.is_empty() {
        format!("{} ({})", f4.owner_name, f4.officer_title)
    } else if f4.is_director {
        format!("{} (Director)", f4.owner_name)
    } else if !f4.owner_name.is_empty() {
        f4.owner_name.clone()
    } else {
        "Insider".to_string()
    };

    let title = if f4.total_value >= 1_000_000.0 {
        format!("{} insider {} ${:.1}M of stock ({} shares)", entity, action, f4.total_value / 1_000_000.0, f4.shares as i64)
    } else if f4.total_value >= 1_000.0 {
        format!("{} insider {} ${:.0}K of stock ({} shares)", entity, action, f4.total_value / 1_000.0, f4.shares as i64)
    } else {
        format!("{} insider {} {} shares", entity, action, f4.shares as i64)
    };

    let snippet = format!(
        "SEC Form 4: {} {} {} shares of {} at ${:.2}/share (total ${:.0}). Post-transaction holdings: {} shares.",
        role, action, f4.shares as i64, entity, f4.price_per_share, f4.total_value, f4.post_transaction_shares as i64,
    );

    (title, snippet)
}

fn build_filing_text(form_type: &str, entity: &str, src: &EdgarSource) -> (String, String) {
    let desc = src.file_description.as_deref().unwrap_or("");
    let date = src
        .period_of_report
        .as_deref()
        .or(src.file_date.as_deref())
        .unwrap_or("unknown date");

    match form_type {
        "4" => {
            let title = format!("{} filed insider transaction report (Form 4)", entity);
            let snippet = format!(
                "Insider trade filing: {} reported insider transactions on {}. {}",
                entity, date, desc
            );
            (title, snippet)
        }
        "8-K" => {
            let title = format!("{} files a current report with the SEC (8-K)", entity);
            let snippet = format!(
                "{} filed {} on {}. {}",
                entity, EIGHT_K_INTRO, date, desc
            );
            (title, snippet)
        }
        "D" => {
            let title = format!("{} files private placement offering (Form D)", entity);
            let snippet = format!(
                "Private placement: {} filed a Form D on {} for a securities offering. {}",
                entity, date, desc
            );
            (title, snippet)
        }
        "13F-HR" | "13F" => {
            let title = format!("{} reports institutional holdings (13F)", entity);
            let snippet = format!(
                "Institutional holdings: {} filed a 13F on {} reporting portfolio positions. {}",
                entity, date, desc
            );
            (title, snippet)
        }
        _ => {
            let title = format!("{} filed {} with SEC", entity, form_type);
            let snippet = format!(
                "SEC filing: {} filed a {} on {}. {}",
                entity, form_type, date, desc
            );
            (title, snippet)
        }
    }
}

/// Extract text content between XML tags.
fn extract_xml_field(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{}", tag);
    let close = format!("</{}>", tag);
    let start = xml.find(&open)?;
    let after_open = xml[start..].find('>')? + start + 1;
    let end = xml[after_open..].find(&close)? + after_open;
    Some(xml[after_open..end].trim().to_string())
}

/// Extract an attribute value from an XML tag.
fn extract_xml_attr(xml: &str, tag: &str, attr: &str) -> Option<String> {
    let open = format!("<{}", tag);
    let start = xml.find(&open)?;
    let tag_end = xml[start..].find('>')? + start;
    let tag_content = &xml[start..tag_end];

    let attr_prefix = format!("{}=\"", attr);
    let attr_start = tag_content.find(&attr_prefix)? + attr_prefix.len();
    let attr_end = tag_content[attr_start..].find('"')? + attr_start;
    Some(tag_content[attr_start..attr_end].to_string())
}

/// Strip HTML tags from text.
fn clean_html(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => result.push(c),
            _ => {}
        }
    }
    result.trim().to_string()
}

#[cfg(test)]
mod eight_k_text_tests {
    use super::*;

    fn items(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn no_internal_codes(text: &str) {
        for bad in ["other_event", "severity", "classification", "%", "Material:", "Items:"] {
            assert!(!text.contains(bad), "{bad:?} leaked into {text:?}");
        }
        assert!(
            !text.split_whitespace().any(|w| w.contains('_')),
            "snake_case token in {text:?}"
        );
    }

    #[test]
    fn other_events_read_in_plain_words() {
        let (title, snippet) = build_8k_text("Celldex Therapeutics, Inc. (CLDX)", &items(&["8.01", "9.01"]));
        assert_eq!(title, "Celldex Therapeutics, Inc. (CLDX) shares other company news");
        assert!(snippet.starts_with("Celldex Therapeutics, Inc. (CLDX) filed a current report (8-K)"));
        assert!(snippet.contains("shared other news it considers important."));
        assert!(snippet.ends_with("Financial statements or other documents are attached."));
        no_internal_codes(&title);
        no_internal_codes(&snippet);
    }

    #[test]
    fn every_item_is_named_and_the_specific_one_leads() {
        let (title, snippet) = build_8k_text("Hubbell Inc (HUBB)", &items(&["7.01", "5.02", "8.01", "9.01"]));
        assert_eq!(title, "Hubbell Inc (HUBB) changes directors or top officers");
        assert!(snippet.contains(
            "the company shared a press release or investor presentation, changed its directors or top officers and shared other news it considers important."
        ));
        no_internal_codes(&snippet);
    }

    #[test]
    fn the_most_serious_item_leads_the_headline() {
        let (title, snippet) =
            build_8k_text("LiveWire Group, Inc. (LVWR)", &items(&["1.01", "1.03", "2.04", "7.01", "9.01"]));
        assert_eq!(title, "LiveWire Group, Inc. (LVWR) enters bankruptcy or receivership");
        assert!(snippet.contains("signed a major agreement, went into bankruptcy or receivership"));
        let (title, _) = build_8k_text("Aspen (ASPE)", &items(&["2.02", "7.01", "9.01"]));
        assert_eq!(title, "Aspen (ASPE) reports financial results");
        let (title, _) = build_8k_text("Casey's (CASY)", &items(&["5.04", "9.01"]));
        assert_eq!(title, "Casey's (CASY) pauses trading in its retirement plans");
    }

    #[test]
    fn no_items_gives_a_generic_line() {
        let (title, snippet) = build_8k_text("Acme Corp", &[]);
        assert_eq!(title, "Acme Corp files a current report with the SEC (8-K)");
        assert!(snippet.contains("Pulse did not read what it is about"));
        no_internal_codes(&title);
        no_internal_codes(&snippet);

        let (_, exhibits_only) = build_8k_text("Acme Corp", &items(&["9.01"]));
        assert!(exhibits_only.contains("only attaches financial statements"));
    }

    #[test]
    fn unknown_items_are_skipped_and_shared_wording_is_said_once() {
        let (title, snippet) = build_8k_text("Trust X", &items(&["6.01", "6.02", "9.99"]));
        assert_eq!(title, "Trust X updates its asset-backed securities");
        assert_eq!(snippet.matches("asset-backed").count(), 1);
    }

    #[test]
    fn the_search_index_items_win_over_the_parsed_ones() {
        let ek = EightKData {
            item_numbers: items(&["8.01"]),
            event_classification: "other_event".to_string(),
            event_severity: 0.3,
            content_preview: "ÜNITED STATES — façade ".repeat(10),
        };
        let index = items(&["2.02", "9.01"]);
        assert_eq!(eight_k_items_for_text(Some(&index), Some(&ek)), index.as_slice());
        assert_eq!(eight_k_items_for_text(Some(&[][..]), Some(&ek)), ek.item_numbers.as_slice());
        assert_eq!(eight_k_items_for_text(None, Some(&ek)), ek.item_numbers.as_slice());
        assert!(eight_k_items_for_text(None, None).is_empty());
        // A non-ASCII preview no longer goes into the text (it used to be cut
        // at byte 50, which could split a character).
        let (_, snippet) = build_8k_text("X", eight_k_items_for_text(None, Some(&ek)));
        assert!(!snippet.contains("NITED"));
    }

    #[test]
    fn index_items_deserialize_and_are_optional() {
        let with: EdgarSource = serde_json::from_str(r#"{"items":["8.01","9.01"]}"#).unwrap();
        assert_eq!(with.items, Some(items(&["8.01", "9.01"])));
        let without: EdgarSource = serde_json::from_str("{}").unwrap();
        assert!(without.items.is_none());
    }
}
