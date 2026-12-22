//! A PDF as lines of text with their place on the page.
//!
//! Officials' reports are tables, so what matters is which words stand on one
//! line and where each begins. Two kinds of file arrive: reports printed by the
//! government's filing system (turned sideways on the page) and paper scans
//! with a layer of recognised text (slightly tilted).

use pdf_extract::{Document, MediaBox, OutputDev, OutputError, Transform};

/// Words that stand close together, and where the first one begins.
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub x: f64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub cells: Vec<Cell>,
}

impl Line {
    pub fn text(&self) -> String {
        self.cells.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join(" ")
    }
}

#[derive(Debug, Clone)]
struct Glyph {
    x: f64,
    /// Distance down the page.
    y: f64,
    width: f64,
    size: f64,
    text: String,
}

/// Letters kept per page. A dense page has about 9,000.
const MAX_GLYPHS: usize = 60_000;
/// Pages read per report. The longest so far has 113.
const MAX_PAGES: u32 = 400;

#[derive(Default)]
struct Collector {
    glyphs: Vec<Glyph>,
    lines: Vec<Line>,
    pages: u32,
}

impl OutputDev for Collector {
    fn begin_page(&mut self, _: u32, _: &MediaBox, _: Option<(f64, f64, f64, f64)>) -> Result<(), OutputError> {
        self.glyphs.clear();
        self.pages += 1;
        Ok(())
    }

    fn end_page(&mut self) -> Result<(), OutputError> {
        if self.pages <= MAX_PAGES {
            self.lines.extend(lines_of(std::mem::take(&mut self.glyphs)));
        }
        Ok(())
    }

    fn output_character(&mut self, t: &Transform, width: f64, _: f64, font_size: f64, text: &str) -> Result<(), OutputError> {
        let sideways = t.m12.abs() > t.m11.abs();
        let (x, y) = match (sideways, if sideways { t.m12 >= 0.0 } else { t.m11 >= 0.0 }) {
            (true, true) => (t.m32, t.m31),
            (true, false) => (-t.m32, -t.m31),
            (false, true) => (t.m31, -t.m32),
            (false, false) => (-t.m31, t.m32),
        };
        let scale = t.m11.hypot(t.m12);
        let glyph = Glyph { x, y, width: width * font_size * scale, size: font_size * scale, text: text.to_string() };
        let usable = [glyph.x, glyph.y, glyph.width, glyph.size].iter().all(|v| v.is_finite());
        if usable && self.glyphs.len() < MAX_GLYPHS {
            self.glyphs.push(glyph);
        }
        Ok(())
    }

    fn begin_word(&mut self) -> Result<(), OutputError> {
        Ok(())
    }

    fn end_word(&mut self) -> Result<(), OutputError> {
        Ok(())
    }

    fn end_line(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
}

/// Letters of one page to lines, top to bottom. A scan is tilted by a few
/// points across the page, so a letter joins the line whose LAST letter is
/// nearest in height, not the line's first.
fn lines_of(mut glyphs: Vec<Glyph>) -> Vec<Line> {
    struct Open {
        top: f64,
        last_y: f64,
        glyphs: Vec<Glyph>,
    }
    glyphs.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
    let mut open: Vec<Open> = Vec::new();
    for g in glyphs {
        let reach = (g.size * 0.45).clamp(1.0, 6.0);
        let near = open
            .iter_mut()
            .map(|l| ((l.last_y - g.y).abs(), l))
            .filter(|(d, _)| *d <= reach)
            .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        match near {
            Some((_, l)) => {
                l.last_y = g.y;
                l.glyphs.push(g);
            }
            None => open.push(Open { top: g.y, last_y: g.y, glyphs: vec![g] }),
        }
    }
    open.retain(|l| l.glyphs.iter().any(|g| !g.text.trim().is_empty()));
    open.sort_by(|a, b| a.top.partial_cmp(&b.top).unwrap_or(std::cmp::Ordering::Equal));
    // The scanner sets some cells of a row a little higher or lower than the
    // rest. Two pieces that lie side by side at nearly one height are one line.
    let mut whole: Vec<Open> = Vec::new();
    for line in open {
        if let Some(last) = whole.last_mut() {
            let first_of_two = last.glyphs[0].x <= line.glyphs[0].x;
            let (left, right) = if first_of_two { (&*last, &line) } else { (&line, &*last) };
            let (end, start) = (&left.glyphs[left.glyphs.len() - 1], &right.glyphs[0]);
            if end.x + end.width <= start.x && (end.y - start.y).abs() <= end.size.min(start.size) * 0.8 {
                let last_y = right.last_y;
                if first_of_two {
                    last.glyphs.extend(line.glyphs);
                } else {
                    last.glyphs.splice(0..0, line.glyphs);
                }
                last.last_y = last_y;
                continue;
            }
        }
        whole.push(line);
    }
    whole.into_iter().map(|l| Line { cells: cells_of(&l.glyphs) }).collect()
}

/// Letters of one line, left to right, to cells: a small gap or a written space
/// is a space, a wide gap starts the next cell.
fn cells_of(glyphs: &[Glyph]) -> Vec<Cell> {
    let mut cells: Vec<Cell> = Vec::new();
    let mut end = f64::NEG_INFINITY;
    let mut spaced = false;
    for g in glyphs {
        if g.text.trim().is_empty() {
            spaced = true;
            continue;
        }
        let gap = g.x - end;
        match cells.last_mut() {
            Some(cell) if gap <= g.size * 1.2 => {
                if spaced || gap > g.size * 0.15 {
                    cell.text.push(' ');
                }
                cell.text.push_str(g.text.trim());
            }
            _ => cells.push(Cell { x: g.x, text: g.text.trim().to_string() }),
        }
        spaced = false;
        end = end.max(g.x + g.width);
    }
    cells
}

/// The lines of a PDF. The file comes from outside and the reader was written
/// for well-formed ones: a panic in it is an error here, not the end of the run.
pub fn read(bytes: &[u8]) -> anyhow::Result<Vec<Line>> {
    let read = std::panic::catch_unwind(|| -> anyhow::Result<Vec<Line>> {
        let doc = Document::load_mem(bytes)?;
        let mut out = Collector::default();
        pdf_extract::output_doc(&doc, &mut out)?;
        Ok(out.lines)
    });
    read.unwrap_or_else(|_| Err(anyhow::anyhow!("the PDF reader gave up on this file")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, x: f64, y: f64) -> Vec<Glyph> {
        text.chars()
            .enumerate()
            .map(|(i, c)| Glyph { x: x + i as f64 * 5.0, y, width: 5.0, size: 10.0, text: c.to_string() })
            .collect()
    }

    #[test]
    fn a_tilted_line_stays_one_line_and_a_wide_gap_starts_a_cell() {
        let mut page = word("NVIDIA", 10.0, 100.0);
        page.extend(word("CORP", 43.0, 101.0));
        page.extend(word("sale", 200.0, 104.0));
        page.extend(word("$1,001", 400.0, 108.0));
        page.extend(word("ORACLE", 10.0, 112.0));
        page.extend(word("sale", 200.0, 116.0));
        let lines = lines_of(page);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].cells.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["NVIDIA CORP", "sale", "$1,001"]);
        assert_eq!(lines[1].text(), "ORACLE sale");
    }

    #[test]
    fn pieces_of_a_row_at_nearly_one_height_are_one_line() {
        let mut page = word("NVIDIA CORP", 10.0, 100.0);
        page.extend(word("sale", 200.0, 107.0));
        page.extend(word("ORACLE CORP", 10.0, 114.0));
        page.extend(word("sale", 200.0, 121.0));
        assert_eq!(lines_of(page).iter().map(Line::text).collect::<Vec<_>>(), ["NVIDIA CORP sale", "ORACLE CORP sale"]);
    }

    #[test]
    fn a_file_that_is_no_pdf_is_an_error() {
        assert!(read(b"<html>Service unavailable</html>").is_err());
        assert!(read(b"").is_err());
    }
}
