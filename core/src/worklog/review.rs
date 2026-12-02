//! Looking back: a roll-up per month, and the appraisal evidence pack for a
//! date window, grouped by KSF dimension and by skill (Udyoga competency).
//!
//! Only work that happened is evidence. The band settings are the user's
//! own words; no official band data comes with Sachiva.

use std::collections::BTreeMap;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use super::achievements::{Kind, Milestone, month_key, month_name};
use super::star::Story;
use super::talk::{self, Evidence, Topic, TopicCount};
use super::totals::{self, Filter, Tally};
use super::{Competency, Entry, KSF, valid_ksf};

/// Settings key for the band settings.
pub const KEY: &str = "work_log_pack";
/// Longest band name or note, in characters.
pub const MAX_NOTE: usize = 500;
/// Entries shown per month as the strongest.
pub const TOP: usize = 3;

/// One month of the roll-up.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Month {
    /// "2026-11".
    pub key: String,
    /// "November 2026".
    pub label: String,
    /// Entries with work that happened.
    pub entries: u32,
    /// By (type, unit), biggest first.
    pub tallies: Vec<Tally>,
    /// Reached this month, newest first.
    pub milestones: Vec<Milestone>,
    pub competencies: Vec<TopicCount>,
    pub ksf: Vec<TopicCount>,
    /// The strongest entries, at most [`TOP`].
    pub top: Vec<Evidence>,
}

/// The roll-up: one per month that has entries or milestones, newest first.
pub fn months(entries: &[Entry], saved: &[Milestone]) -> Vec<Month> {
    let mut by: BTreeMap<String, (Date, Vec<&Entry>)> = BTreeMap::new();
    for e in entries.iter().filter(|e| !totals::clauses(e).is_empty()) {
        by.entry(month_key(e.day)).or_insert((e.day, Vec::new())).1.push(e);
    }
    for m in saved {
        by.entry(month_key(m.day)).or_insert((m.day, Vec::new()));
    }
    by.into_iter()
        .rev()
        .map(|(key, (day, list))| {
            let owned: Vec<Entry> = list.iter().map(|e| (*e).clone()).collect();
            let picker = talk::topics(&owned);
            let mut milestones: Vec<Milestone> = saved.iter().filter(|m| month_key(m.day) == key).cloned().collect();
            milestones.sort_by(|a, b| b.day.cmp(&a.day).then_with(|| super::achievements::by_id(a, b)));
            let mut top = talk::evidence(list.iter().copied(), &Filter::default());
            top.truncate(TOP);
            Month {
                label: month_name(day),
                entries: list.len() as u32,
                tallies: totals::tally(list.iter().copied()),
                milestones,
                competencies: picker.competencies.into_iter().filter(|c| c.entries > 0).collect(),
                ksf: picker.ksf,
                top,
                key,
            }
        })
        .collect()
}

/// "My band", "Band I'm aiming for" and, per KSF dimension, what the next
/// band expects. All free text and empty at first.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Bands {
    pub my_band: String,
    pub aiming_for: String,
    /// KSF id to the user's note.
    pub next_band: BTreeMap<String, String>,
    /// Fields written by a newer Sachiva, kept so saving here does not drop them.
    #[serde(flatten)]
    pub extra: crate::model::Extra,
}

impl Bands {
    /// Trim, drop empty notes, and check sizes and KSF ids.
    pub fn tidy(mut self) -> Result<Bands, String> {
        self.my_band = self.my_band.trim().to_owned();
        self.aiming_for = self.aiming_for.trim().to_owned();
        self.next_band = std::mem::take(&mut self.next_band)
            .into_iter()
            .map(|(k, v)| (k, v.trim().to_owned()))
            .filter(|(_, v)| !v.is_empty())
            .collect();
        for text in [&self.my_band, &self.aiming_for].into_iter().chain(self.next_band.values()) {
            if text.chars().count() > MAX_NOTE {
                return Err(format!("Keep each band note under {MAX_NOTE} characters."));
            }
        }
        if let Some(k) = self.next_band.keys().find(|k| !valid_ksf(k)) {
            return Err(format!("Unknown KSF dimension: {k}."));
        }
        Ok(self)
    }
}

/// One KSF dimension or skill in the pack.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    /// "ksf:ik1" or "competency:accuracy".
    pub id: String,
    pub label: String,
    /// Strongest first.
    pub evidence: Vec<Evidence>,
    pub totals: Vec<String>,
    /// Confirmed first.
    pub stories: Vec<Story>,
    pub milestones: Vec<Milestone>,
    /// What the next band expects, from the user's settings.
    pub expects: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pack {
    pub from: Date,
    pub to: Date,
    /// Empty when not set.
    pub my_band: String,
    pub aiming_for: String,
    /// Entries in the window with work that happened.
    pub entries: u32,
    pub ksf: Vec<Group>,
    pub competencies: Vec<Group>,
}

/// The default window: the 12 months up to and including `today`.
pub fn last_year(today: Date) -> (Date, Date) {
    let from = today.checked_sub(jiff::Span::new().years(1)).unwrap_or(today).tomorrow().unwrap_or(today);
    (from, today)
}

fn group(
    topic: &Topic,
    window: &[Entry],
    saved: &[Milestone],
    stories: &[Story],
    expects: Option<String>,
    in_window: impl Fn(Date) -> bool,
) -> Group {
    let filter = topic.filter();
    let evidence = talk::evidence(window, &filter);
    let milestones = talk::milestones_for(topic, &evidence, saved)
        .into_iter()
        .filter(|m| in_window(m.day) && (m.kind != Kind::FirstCompetency || !evidence.is_empty()))
        .collect();
    let ids: Vec<&str> = window.iter().map(|e| e.id.as_str()).collect();
    let mut stories: Vec<Story> = stories
        .iter()
        .filter(|s| s.entry_ids.iter().any(|e| ids.contains(&e.as_str())))
        .filter(|s| match topic {
            Topic::Competency(c) => s.competencies.contains(c),
            Topic::Ksf(k) => s.ksf.iter().any(|x| x == k),
        })
        .cloned()
        .collect();
    stories.sort_by(|a, b| b.confirmed.cmp(&a.confirmed).then(b.updated_at.cmp(&a.updated_at)));
    Group {
        id: topic.id(),
        label: topic.label(),
        totals: talk::total_lines(window, &filter),
        evidence,
        stories,
        milestones,
        expects,
    }
}

/// The appraisal evidence pack for `from..=to`. A KSF dimension shows when
/// it has evidence, a story or a note; a skill when it has evidence or a
/// story.
pub fn pack(entries: &[Entry], saved: &[Milestone], stories: &[Story], bands: &Bands, from: Date, to: Date) -> Pack {
    let in_window = |d: Date| d >= from && d <= to;
    let window: Vec<Entry> =
        entries.iter().filter(|e| in_window(e.day) && !totals::clauses(e).is_empty()).cloned().collect();
    let keep = |g: &Group| !g.evidence.is_empty() || !g.stories.is_empty() || g.expects.is_some();
    let ksf = KSF
        .iter()
        .map(|(k, _)| group(&Topic::Ksf(k), &window, saved, stories, bands.next_band.get(*k).cloned(), in_window))
        .filter(keep)
        .collect();
    let competencies = Competency::ALL
        .iter()
        .map(|c| group(&Topic::Competency(*c), &window, saved, stories, None, in_window))
        .filter(keep)
        .collect();
    Pack {
        from,
        to,
        my_band: bands.my_band.clone(),
        aiming_for: bands.aiming_for.clone(),
        entries: window.len() as u32,
        ksf,
        competencies,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use jiff::Timestamp;
    use jiff::civil::date;

    use super::*;
    use crate::worklog::star::{Context, draft};
    use crate::worklog::{ActivityType, read};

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

    fn log() -> Vec<Entry> {
        vec![
            entry(1, date(2026, 11, 2), "Filled 14 of 16 cancellation slots, so no RTT breaches"),
            entry(2, date(2026, 11, 3), "Filled 6 cancellation slots"),
            entry(3, date(2026, 11, 3), "Validated 40 RTT pathways"),
            entry(4, date(2026, 11, 4), "Chased 2 POs"),
            entry(5, date(2026, 11, 4), "Couldn't book the interpreter for Friday"),
            entry(6, date(2026, 10, 20), "Filled 10 cancellation slots"),
            entry(7, date(2025, 6, 1), "Validated 25 RTT pathways"),
        ]
    }

    #[test]
    fn months_add_up_and_show_the_strongest() {
        let at: Timestamp = "2026-11-04T09:00:00Z".parse().unwrap();
        let log = log();
        let saved = super::super::achievements::reached(&log, at);
        let m = months(&log, &saved);
        let keys: Vec<&str> = m.iter().map(|m| m.key.as_str()).collect();
        assert_eq!(keys, ["2026-11", "2026-10", "2025-06"], "empty months are left out");
        let nov = &m[0];
        assert_eq!(nov.label, "November 2026");
        assert_eq!(nov.entries, 4, "not the one that did not happen");
        let slots = nov.tallies.iter().find(|t| t.activity == ActivityType::CancellationSlots).unwrap();
        assert_eq!((slots.amount, slots.counted), (20.0, 2));
        assert_eq!(nov.top.len(), 3);
        assert_eq!(nov.top[0].entry.id, "e1", "outcome first");
        assert!(nov.competencies.iter().any(|c| c.id == "competency:accuracy"));
        assert!(nov.competencies.iter().all(|c| c.entries > 0));
        assert!(nov.ksf.iter().any(|k| k.id == "ksf:ik1"));
        assert!(m.iter().all(|mo| mo.milestones.iter().all(|x| month_key(x.day) == mo.key)));
        assert!(m[2].milestones.iter().any(|x| x.id == "first:activity:waiting_list"), "{:?}", m[2].milestones);
    }

    #[test]
    fn the_pack_groups_by_dimension_and_skill_within_its_window() {
        let at: Timestamp = "2026-11-04T09:00:00Z".parse().unwrap();
        let log = log();
        let saved = super::super::achievements::reached(&log, at);
        let picked: Vec<&Entry> = vec![&log[0]];
        let mut confirmed = draft(&picked, &Context::default()).unwrap().into_story("s1".into(), vec!["e1".into()], at);
        confirmed.confirmed = true;
        let mut unconfirmed = confirmed.clone();
        unconfirmed.id = "s2".into();
        unconfirmed.confirmed = false;
        unconfirmed.updated_at = at + jiff::SignedDuration::from_secs(60);
        let mut old = draft(&[&log[6]], &Context::default()).unwrap().into_story("s3".into(), vec!["e7".into()], at);
        old.confirmed = true;
        let bands = Bands {
            my_band: "Band 3".into(),
            aiming_for: "Band 4".into(),
            next_band: [("ik3".to_owned(), "Lead a validation round".to_owned())].into(),
            extra: Default::default(),
        };
        let (from, to) = last_year(date(2026, 11, 4));
        assert_eq!((from, to), (date(2025, 11, 5), date(2026, 11, 4)));
        let p = pack(&log, &saved, &[unconfirmed, old, confirmed], &bands, from, to);
        assert_eq!(p.entries, 5, "inside the window, and only work that happened");
        assert_eq!((p.my_band.as_str(), p.aiming_for.as_str()), ("Band 3", "Band 4"));

        let pressure = p.competencies.iter().find(|g| g.id == "competency:pressure").unwrap();
        let ids: Vec<&str> = pressure.evidence.iter().map(|e| e.entry.id.as_str()).collect();
        assert_eq!(ids, ["e1", "e2", "e6"]);
        assert_eq!(pressure.totals, ["Filled 30 cancellation slots in 2026"]);
        let order: Vec<&str> = pressure.stories.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(order, ["s1", "s2"], "confirmed first; the story from 2025 is outside the window");
        assert!(pressure.milestones.iter().all(|m| m.day >= from));

        let accuracy = p.competencies.iter().find(|g| g.id == "competency:accuracy").unwrap();
        assert_eq!(accuracy.totals, ["Validated 40 pathways in 2026"], "the 2025 entry is outside the window");
        assert!(!p.competencies.iter().any(|g| g.id == "competency:values"), "no evidence, no group");

        let ik3 = p.ksf.iter().find(|g| g.id == "ksf:ik3").unwrap();
        assert_eq!(ik3.expects.as_deref(), Some("Lead a validation round"));
        assert!(p.ksf.iter().filter(|g| g.id != "ksf:ik3").all(|g| g.expects.is_none()));
        assert!(p.ksf.iter().all(|g| !g.evidence.is_empty() || g.expects.is_some() || !g.stories.is_empty()));
    }

    #[test]
    fn band_settings_are_tidied_and_checked() {
        let b = Bands {
            my_band: "  Band 3 ".into(),
            aiming_for: String::new(),
            next_band: [("ik1".to_owned(), " ".to_owned()), ("core1".to_owned(), " Talk to the team ".to_owned())]
                .into(),
            extra: Default::default(),
        }
        .tidy()
        .unwrap();
        assert_eq!(b.my_band, "Band 3");
        assert_eq!(b.next_band.len(), 1);
        assert_eq!(b.next_band["core1"], "Talk to the team");
        let bad = Bands { next_band: [("nope".to_owned(), "x".to_owned())].into(), ..Bands::default() };
        assert!(bad.tidy().is_err());
        let long = Bands { my_band: "x".repeat(MAX_NOTE + 1), ..Bands::default() };
        assert!(long.tidy().is_err());
    }
}
