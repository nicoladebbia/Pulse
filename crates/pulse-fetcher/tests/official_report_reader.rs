//! The child process that reads officials' PDFs (`--mode read-official-report`),
//! started for real: a file that breaks the PDF library ends the child, never
//! the program that asked.

use std::io::Write;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

fn read(pdf: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_pulse-fetcher"))
        .args(["--mode", "read-official-report", "--start", "2026-11-19"])
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(pdf).unwrap();
    let started = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if started.elapsed() > Duration::from_secs(60) {
            child.kill().unwrap();
            panic!("the reader never ended");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().unwrap()
}

/// A one-page PDF with this page content and a form that draws `form`.
fn pdf(content: &str, form: &str) -> Vec<u8> {
    let stream = |dict: &str, body: &str| format!("<< {dict} /Length {} >>\nstream\n{body}\nendstream", body.len());
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 800 600] /Contents 4 0 R /Resources << /Font << /F1 6 0 R >> /XObject << /X 5 0 R >> >> >>".to_string(),
        stream("", content),
        stream("/Type /XObject /Subtype /Form /BBox [0 0 800 600] /Resources << /XObject << /X 5 0 R >> >>", form),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_string(),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
    for o in offsets {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer << /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).bytes());
    out
}

#[test]
fn a_readable_file_gives_a_report() {
    let out = read(&pdf("BT /F1 10 Tf 50 500 Td (Hello) Tj ET", ""));
    assert!(out.status.success(), "{out:?}");
    let text = String::from_utf8(out.stdout).unwrap();
    let report: serde_json::Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
    assert_eq!(report["trades"].as_array().map(Vec::len), Some(0));
}

#[test]
fn a_file_that_draws_itself_forever_only_ends_the_reader() {
    assert!(!read(&pdf("/X Do", "/X Do")).status.success());
}

#[test]
fn a_file_that_is_no_pdf_is_refused() {
    assert!(!read(b"<html>Service unavailable</html>").status.success());
}
