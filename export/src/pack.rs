//! The appraisal evidence pack as a plain document: band settings (when
//! set), an overview, then each KSF dimension and skill with its evidence,
//! totals, STAR stories (confirmed first) and milestones. Every STAR
//! sentence names the entry it came from.

use sachiva_core::jiff::civil::Date;
use sachiva_core::worklog::Entry;
use sachiva_core::worklog::review::{Group, Pack};
use sachiva_core::worklog::star::{From, Part, Story};

use crate::text::{Block, Doc};

fn day(d: Date) -> String {
    d.strftime("%-d %b %Y").to_string()
}

fn long_day(d: Date) -> String {
    d.strftime("%-d %B %Y").to_string()
}

fn part_name(p: Part) -> &'static str {
    match p {
        Part::Situation => "Situation",
        Part::Task => "Task",
        Part::Action => "Action",
        Part::Result => "Result",
    }
}

/// "What Band 4 expects", or "What the next band expects" when the band
/// is not named.
fn expects_heading(p: &Pack) -> String {
    if p.aiming_for.is_empty() { "What the next band expects".into() } else { format!("What {} expects", p.aiming_for) }
}

fn story(b: &mut Vec<Block>, s: &Story, entries: &[&Entry]) {
    let mark = if s.confirmed { "" } else { " (not yet confirmed)" };
    b.push(Block::Heading(3, format!("STAR: {}{mark}", s.title)));
    let source = |id: &Option<String>, from: From| match (id, from) {
        (Some(id), From::You) => entries
            .iter()
            .find(|e| &e.id == id)
            .map_or_else(|| "Your words".into(), |e| format!("Your words, {}", day(e.day))),
        (Some(id), _) => entries.iter().find(|e| &e.id == id).map_or_else(
            || "Work log".into(),
            |e| {
                let how = match from {
                    From::Record => ", Sachiva records",
                    From::Ai => ", reworded with AI help",
                    _ => "",
                };
                format!("Entry {}{how}", day(e.day))
            },
        ),
        (None, _) => "Your words".into(),
    };
    let mut rows = Vec::new();
    for p in Part::ALL {
        let part = s.part(p);
        if part.is_empty() {
            rows.push(vec![part_name(p).into(), format!("Still to answer: {}", p.question()), String::new()]);
        }
        for x in part {
            let we = if x.we { " (says \"we\": still to say what you did)" } else { "" };
            rows.push(vec![part_name(p).into(), format!("{}{we}", x.text), source(&x.entry_id, x.from)]);
        }
    }
    b.push(Block::Table { columns: vec!["Part".into(), "What happened".into(), "From".into()], rows });
}

fn group(b: &mut Vec<Block>, g: &Group, p: &Pack, all: &[&Entry]) {
    b.push(Block::Heading(2, g.label.clone()));
    if let Some(note) = &g.expects {
        b.push(Block::Para(format!("{}: {note}", expects_heading(p))));
    }
    if g.evidence.is_empty() {
        b.push(Block::Para("No evidence in this window yet.".into()));
    } else {
        for t in &g.totals {
            b.push(Block::Bullet(t.clone()));
        }
        let rows = g.evidence.iter().map(|e| vec![day(e.entry.day), e.entry.text.clone(), e.why.join(", ")]).collect();
        b.push(Block::Table { columns: vec!["Date".into(), "Entry".into(), "Why it counts".into()], rows });
    }
    for s in &g.stories {
        story(b, s, all);
    }
    if !g.milestones.is_empty() {
        b.push(Block::Heading(3, "Milestones".into()));
        for m in &g.milestones {
            b.push(Block::Bullet(format!("{} ({}), from “{}”", m.title, day(m.day), m.entry_text)));
        }
    }
}

pub fn document(p: &Pack, made: Date) -> Doc {
    let mut b = vec![
        Block::Para(format!("{} to {}", long_day(p.from), long_day(p.to))),
        Block::Para(format!("Made {}. {} entries in this window.", long_day(made), p.entries)),
    ];
    let mut bands = Vec::new();
    if !p.my_band.is_empty() {
        bands.push(("My band", p.my_band.clone()));
    }
    if !p.aiming_for.is_empty() {
        bands.push(("Band I'm aiming for", p.aiming_for.clone()));
    }
    if !bands.is_empty() {
        b.push(Block::Table {
            columns: bands.iter().map(|(h, _)| (*h).to_owned()).collect(),
            rows: vec![bands.into_iter().map(|(_, v)| v).collect()],
        });
    }
    let notes = p.ksf.iter().any(|g| g.expects.is_some());
    b.push(Block::Heading(1, "Overview".into()));
    if p.ksf.is_empty() && p.competencies.is_empty() {
        b.push(Block::Para("Nothing logged in this window yet.".into()));
    }
    for (title, groups, with_notes) in [("KSF dimension", &p.ksf, notes), ("Skill", &p.competencies, false)] {
        if groups.is_empty() {
            continue;
        }
        let mut columns: Vec<String> = vec![title.into(), "Entries".into(), "Stories".into(), "Milestones".into()];
        if with_notes {
            columns.push(expects_heading(p));
        }
        let rows = groups
            .iter()
            .map(|g| {
                let mut r = vec![
                    g.label.clone(),
                    g.evidence.len().to_string(),
                    g.stories.len().to_string(),
                    g.milestones.len().to_string(),
                ];
                if with_notes {
                    r.push(g.expects.clone().unwrap_or_default());
                }
                r
            })
            .collect();
        b.push(Block::Table { columns, rows });
    }
    let all: Vec<&Entry> =
        p.ksf.iter().chain(&p.competencies).flat_map(|g| g.evidence.iter().map(|e| &e.entry)).collect();
    if !p.ksf.is_empty() {
        b.push(Block::Heading(1, "By KSF dimension".into()));
        for g in &p.ksf {
            group(&mut b, g, p, &all);
        }
    }
    if !p.competencies.is_empty() {
        b.push(Block::Heading(1, "By skill".into()));
        for g in &p.competencies {
            group(&mut b, g, p, &all);
        }
    }
    b.push(Block::Note(
        "Made by Sachiva from your own work log. Work that did not happen and archived entries are not counted. \
         Band notes are your own words: Sachiva has no official band data. The KSF and skill mapping is Sachiva's \
         own, not an official NHS list."
            .into(),
    ));
    Doc { title: "Appraisal evidence pack".into(), blocks: b }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use sachiva_core::jiff::Timestamp;
    use sachiva_core::jiff::civil::date;
    use sachiva_core::worklog::review::{Bands, pack};
    use sachiva_core::worklog::star::{Context, draft};
    use sachiva_core::worklog::{Entry, achievements, read};

    use super::*;
    use crate::text::{DocFormat, export_doc, markdown};

    fn entry(n: usize, day: Date, text: &str) -> Entry {
        let at: Timestamp = "2026-11-04T09:00:00Z".parse().unwrap();
        Entry {
            id: format!("e{n}"),
            day,
            text: text.into(),
            reading: read(text, day, &HashMap::new()),
            user_fixed: Vec::new(),
            archived: false,
            source: None,
            created_at: at,
            updated_at: at,
            revision: 1,
            extra: Default::default(),
        }
    }

    fn sample(bands: &Bands) -> Pack {
        let at: Timestamp = "2026-11-04T09:00:00Z".parse().unwrap();
        let log = vec![
            entry(1, date(2026, 11, 2), "Filled 14 of 16 cancellation slots, so no RTT breaches"),
            entry(2, date(2026, 11, 3), "Validated 40 RTT pathways"),
            entry(3, date(2026, 11, 3), "We cleared the referral backlog, rang Jo Bloggs on 07700 900123"),
            entry(4, date(2026, 11, 4), "Couldn't book the interpreter"),
        ];
        let saved = achievements::reached(&log, at);
        let mut s1 = draft(&[&log[0]], &Context::default()).unwrap().into_story("s1".into(), vec!["e1".into()], at);
        s1.confirmed = true;
        let s2 = draft(&[&log[2]], &Context::default()).unwrap().into_story("s2".into(), vec!["e3".into()], at);
        pack(&log, &saved, &[s1, s2], bands, date(2025, 11, 5), date(2026, 11, 4))
    }

    #[test]
    fn the_pack_reads_as_a_document() {
        let bands = Bands {
            my_band: "Band 3".into(),
            aiming_for: "Band 4".into(),
            next_band: [("ik3".to_owned(), "Lead a validation round".to_owned())].into(),
            extra: Default::default(),
        };
        let d = document(&sample(&bands), date(2026, 11, 4));
        let m = markdown(&d);
        assert!(m.contains("| My band | Band I'm aiming for |\n| --- | --- |\n| Band 3 | Band 4 |"), "{m}");
        assert!(m.contains("| KSF dimension | Entries | Stories | Milestones | What Band 4 expects |"));
        assert!(m.contains("| Skill | Entries | Stories | Milestones |\n"), "skills have no band notes");
        assert!(m.contains("What Band 4 expects: Lead a validation round"));
        assert!(m.contains("STAR: Filled 14 of 16 cancellation slots, so no RTT breaches\n"), "confirmed: no mark");
        assert!(m.contains("(not yet confirmed)"));
        assert!(m.contains("still to say what you did"), "the we-hold shows");
        assert!(m.contains("| Entry 2 Nov 2026 |"), "every sentence names its entry");
        assert!(
            m.contains("Filled 20 cancellation slots") || m.contains("Filled 14 cancellation slots in 2026"),
            "{m}"
        );
        assert!(!m.contains("interpreter"), "work that did not happen is not evidence");
        assert!(m.contains("1 November 2025") || m.contains("5 November 2025 to 4 November 2026"));
        assert!(m.contains("from “"), "milestones cite their entry");
        let pressure = m.find("### Working under pressure").expect("skill group");
        assert!(m[pressure..].contains("Has an outcome, Has a number"));
    }

    #[test]
    fn empty_band_settings_leave_their_columns_out() {
        let d = document(&sample(&Bands::default()), date(2026, 11, 4));
        let m = markdown(&d);
        assert!(!m.contains("My band") && !m.contains("expects"), "{m}");
        assert!(m.contains("| KSF dimension | Entries | Stories | Milestones |\n"));
    }

    #[test]
    fn the_checker_masks_the_pack_before_writing() {
        let mut d = document(&sample(&Bands::default()), date(2026, 11, 4));
        assert!(markdown(&d).contains("07700 900123"));
        let masked = d.screen(2026);
        assert!(masked >= 2, "the entry row and its STAR sentence: {masked}");
        let m = markdown(&d);
        assert!(!m.contains("07700"), "{m}");
        for f in [DocFormat::Markdown, DocFormat::Docx, DocFormat::Pdf] {
            let bytes = export_doc(&d, f).unwrap();
            assert!(!String::from_utf8_lossy(&bytes).contains("07700"), "{f:?}");
        }
    }

    #[test]
    fn each_format_is_a_valid_file() {
        let d = document(&sample(&Bands::default()), date(2026, 11, 4));
        let md = export_doc(&d, DocFormat::Markdown).unwrap();
        assert!(String::from_utf8(md).unwrap().starts_with("# Appraisal evidence pack\n"));
        let docx = export_doc(&d, DocFormat::Docx).unwrap();
        let parts = crate::ooxml::check::parts(&docx);
        assert!(crate::ooxml::check::text(&parts, "word/document.xml").contains("By KSF dimension"));
        let pdf = export_doc(&d, DocFormat::Pdf).unwrap();
        assert!(pdf.starts_with(b"%PDF-") && String::from_utf8_lossy(&pdf).contains("/StructTreeRoot"));
    }

    /// Writes the sample pack in each format to `$SACHIVA_EXPORT_DUMP`.
    #[test]
    #[ignore]
    fn dump() {
        let dir = std::env::var("SACHIVA_EXPORT_DUMP").expect("set SACHIVA_EXPORT_DUMP");
        let bands = Bands {
            my_band: "Band 3".into(),
            aiming_for: "Band 4".into(),
            next_band: [("ik3".to_owned(), "Lead a validation round".to_owned())].into(),
            extra: Default::default(),
        };
        let mut d = document(&sample(&bands), date(2026, 11, 4));
        d.screen(2026);
        for f in [DocFormat::Markdown, DocFormat::Docx, DocFormat::Pdf] {
            std::fs::write(format!("{dir}/pack.{}", f.extension()), export_doc(&d, f).unwrap()).unwrap();
        }
    }
}
