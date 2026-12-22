//! Starts the real app program the way an assistant does and reads what it prints: every
//! line on stdout has to be a protocol message, and it has to end when the assistant leaves.

use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

fn talk(db: &Path, messages: &[Value]) -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_pulse"))
        .args(["--connector", "--db-path"])
        .arg(db)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    for m in messages {
        writeln!(stdin, "{m}").unwrap();
    }
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn an_assistant_can_read_the_briefing_in_both_protocols() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("pulse.db");
    let conn = pulse_lib::db::connection::initialize(&db).unwrap();
    conn.execute_batch(
        "INSERT INTO briefings (id, date, status, executive_summary) VALUES (1, '2026-12-21', 'complete', 'Line one\nline two');
         INSERT INTO stories (briefing_id, sector, original_title, original_url, source_name, headline, summary,
            key_facts, why_it_matters, what_to_watch, url_hash, title_hash)
         VALUES (1, 'ai', 't', 'https://example.com', 'Outlet', 'A headline', 's', '[]', 'w', 'x', 'u', 't');",
    )
    .unwrap();
    drop(conn);

    let call = json!({ "name": "get_briefing", "arguments": {} });
    let old = talk(
        &db,
        &[
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } } }),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": call }),
        ],
    );
    assert_eq!(old.len(), 2, "the notification gets no answer");
    let text = old[1]["result"]["content"][0]["text"].as_str().unwrap();
    let briefing: Value = serde_json::from_str(text).unwrap();
    assert_eq!(briefing["stories"][0]["headline"], "A headline");
    assert_eq!(briefing["overview"], "Line one\nline two");

    let mut params = call.clone();
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
    });
    let new = talk(
        &db,
        &[json!({ "jsonrpc": "2.0", "id": "x", "method": "tools/call", "params": params })],
    );
    assert_eq!(new[0]["result"]["resultType"], "complete");
    assert_eq!(new[0]["result"]["content"][0]["text"], text);
}
