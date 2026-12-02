//! A plain document: headings, paragraphs, bullets, notes and tables, with
//! no charts. Written as Markdown here, and as docx and PDF by the same
//! writers the reports use. The appraisal pack is built as one of these.

use sachiva_core::checker;
use serde::Deserialize;

use crate::{Error, docx, pdf};

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    /// Levels 1 to 3.
    Heading(u8, String),
    Para(String),
    Bullet(String),
    /// Small print.
    Note(String),
    Table {
        columns: Vec<String>,
        rows: Vec<Vec<String>>,
    },
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Doc {
    pub title: String,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DocFormat {
    Markdown,
    Docx,
    Pdf,
}

impl DocFormat {
    pub fn extension(self) -> &'static str {
        match self {
            DocFormat::Markdown => "md",
            DocFormat::Docx => "docx",
            DocFormat::Pdf => "pdf",
        }
    }
}

impl Doc {
    fn texts_mut(&mut self) -> Vec<&mut String> {
        let mut out = vec![&mut self.title];
        for b in &mut self.blocks {
            match b {
                Block::Heading(_, t) | Block::Para(t) | Block::Bullet(t) | Block::Note(t) => out.push(t),
                Block::Table { columns, rows } => {
                    out.extend(columns.iter_mut());
                    out.extend(rows.iter_mut().flatten());
                }
            }
        }
        out
    }

    /// Run the confidentiality checker over every piece of text and mask
    /// what it finds. Returns how many pieces were masked.
    pub fn screen(&mut self, this_year: i32) -> usize {
        let mut masked = 0;
        for t in self.texts_mut() {
            let found = checker::check(t, this_year);
            if !found.is_empty() {
                *t = checker::mask(t, &found);
                masked += 1;
            }
        }
        masked
    }
}

pub fn export_doc(doc: &Doc, format: DocFormat) -> Result<Vec<u8>, Error> {
    match format {
        DocFormat::Markdown => Ok(markdown(doc).into_bytes()),
        DocFormat::Docx => docx::text(doc),
        DocFormat::Pdf => pdf::text(doc),
    }
}

/// Escapes characters Markdown would read as formatting.
fn md(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '#' | '|' => {
                out.push('\\');
                out.push(c);
            }
            '\n' | '\r' | '\t' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    // A line starting "1." or "-" would become a list.
    if out.starts_with(['-', '+']) || out.split_once(". ").is_some_and(|(n, _)| n.chars().all(|c| c.is_ascii_digit())) {
        out.insert(0, '\\');
    }
    out
}

pub fn markdown(doc: &Doc) -> String {
    let mut out = format!("# {}\n", md(&doc.title));
    let mut last_bullet = false;
    for b in &doc.blocks {
        if !matches!(b, Block::Bullet(_)) || !last_bullet {
            out.push('\n');
        }
        last_bullet = matches!(b, Block::Bullet(_));
        match b {
            Block::Heading(level, t) => {
                out.push_str(&"#".repeat(usize::from((*level).clamp(1, 3)) + 1));
                out.push(' ');
                out.push_str(&md(t));
                out.push('\n');
            }
            Block::Para(t) => {
                out.push_str(&md(t));
                out.push('\n');
            }
            Block::Bullet(t) => {
                out.push_str("- ");
                out.push_str(&md(t));
                out.push('\n');
            }
            Block::Note(t) => {
                out.push('*');
                out.push_str(&md(t));
                out.push_str("*\n");
            }
            Block::Table { columns, rows } => {
                let row = |cells: &[String]| {
                    let mut s = String::from("|");
                    for c in cells {
                        s.push(' ');
                        s.push_str(&md(c));
                        s.push_str(" |");
                    }
                    s.push('\n');
                    s
                };
                out.push_str(&row(columns));
                out.push('|');
                out.push_str(&" --- |".repeat(columns.len()));
                out.push('\n');
                for r in rows {
                    out.push_str(&row(r));
                }
            }
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn sample() -> Doc {
        Doc {
            title: "Evidence <pack> & notes".into(),
            blocks: vec![
                Block::Para("1 December 2025 to 30 November 2026".into()),
                Block::Heading(1, "Overview".into()),
                Block::Table {
                    columns: vec!["Dimension".into(), "Entries".into()],
                    rows: vec![vec!["IK1 | Information".into(), "4".into()], vec!["Core 1".into(), "2".into()]],
                },
                Block::Heading(2, "Accuracy".into()),
                Block::Bullet("Validated 40 pathways in 2026".into()),
                Block::Bullet("*Filled* 14 slots".into()),
                Block::Heading(3, "STAR: slots".into()),
                Block::Para("- not a list".into()),
                Block::Note("Made by Sachiva.".into()),
            ],
        }
    }

    #[test]
    fn markdown_is_escaped_and_structured() {
        let m = markdown(&sample());
        assert!(m.starts_with("# Evidence \\<pack\\> & notes\n"));
        assert!(m.contains("\n## Overview\n"));
        assert!(m.contains("\n### Accuracy\n"));
        assert!(m.contains("\n#### STAR: slots\n"));
        assert!(m.contains("| Dimension | Entries |\n| --- | --- |\n| IK1 \\| Information | 4 |\n"));
        assert!(m.contains("- Validated 40 pathways in 2026\n- \\*Filled\\* 14 slots\n"), "{m}");
        assert!(m.contains("\n\\- not a list\n"));
        assert!(m.contains("*Made by Sachiva.*"));
    }

    #[test]
    fn screening_masks_and_counts() {
        let mut d = sample();
        d.blocks.push(Block::Para("Rang 07700 900123 about it".into()));
        d.blocks.push(Block::Table {
            columns: vec!["Entry".into()],
            rows: vec![vec!["NHS number 943 476 5919".into()], vec!["fine".into()]],
        });
        assert_eq!(d.screen(2026), 2);
        let m = markdown(&d);
        assert!(!m.contains("07700") && !m.contains("943 476 5919"), "{m}");
        assert_eq!(d.screen(2026), 0, "nothing left to mask");
    }

    #[test]
    fn every_format_writes_a_file() {
        let d = sample();
        for f in [DocFormat::Markdown, DocFormat::Docx, DocFormat::Pdf] {
            let bytes = export_doc(&d, f).unwrap();
            assert!(!bytes.is_empty(), "{f:?}");
        }
    }
}
