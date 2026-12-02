//! "Talk about this": the strongest evidence for one skill (Udyoga
//! competency) or KSF dimension, the totals behind it and its milestones.
//! The ranking here is shared by the monthly roll-up, STAR stories and the
//! appraisal pack.
//!
//! Only work that happened counts ([`Filter::evidences`]): "couldn't book"
//! is never evidence, and archived entries are left out.
//!
//! Strongest first means, in this order: the entry has an outcome; the
//! matching part has a number; how far the work reached (team, clinic, site,
//! more than one site, service, organisation); then the newest.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use super::achievements::{Kind, Milestone};
use super::lexicon::past_tense;
use super::totals::{self, Filter};
use super::{ActivityType, Competency, Entry, KSF, Reading, ScopeLevel};

/// A skill or a KSF dimension, by the id the UI and gaps use:
/// "competency:accuracy" or "ksf:ik1".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Topic {
    Competency(Competency),
    Ksf(&'static str),
}

impl Topic {
    pub fn parse(id: &str) -> Option<Topic> {
        let (kind, rest) = id.split_once(':')?;
        match kind {
            "competency" => Competency::from_id(rest).map(Topic::Competency),
            "ksf" => KSF.iter().find(|(k, _)| *k == rest).map(|(k, _)| Topic::Ksf(k)),
            _ => None,
        }
    }

    pub fn id(&self) -> String {
        match self {
            Topic::Competency(c) => format!("competency:{}", c.id()),
            Topic::Ksf(k) => format!("ksf:{k}"),
        }
    }

    pub fn label(&self) -> String {
        match self {
            Topic::Competency(c) => c.label().to_owned(),
            Topic::Ksf(k) => {
                KSF.iter().find(|(id, _)| id == k).map_or_else(|| (*k).to_owned(), |(_, l)| (*l).to_owned())
            }
        }
    }

    pub fn filter(&self) -> Filter {
        match self {
            Topic::Competency(c) => Filter { competency: Some(*c), ..Filter::default() },
            Topic::Ksf(k) => Filter { ksf: Some((*k).to_owned()), ..Filter::default() },
        }
    }
}

/// How far the work reached, as a number: wider is stronger.
pub fn reach(s: Option<ScopeLevel>) -> u8 {
    match s {
        None => 0,
        Some(ScopeLevel::Team) => 1,
        Some(ScopeLevel::Clinic) => 2,
        Some(ScopeLevel::Site) => 3,
        Some(ScopeLevel::MultiSite) => 4,
        Some(ScopeLevel::Service) => 5,
        Some(ScopeLevel::Organisation) => 6,
    }
}

fn reach_words(s: ScopeLevel) -> &'static str {
    match s {
        ScopeLevel::Team => "Reached the team",
        ScopeLevel::Clinic => "Reached a whole clinic",
        ScopeLevel::Site => "Reached a whole site",
        ScopeLevel::MultiSite => "Reached more than one site",
        ScopeLevel::Service => "Reached a whole service",
        ScopeLevel::Organisation => "Reached the organisation",
    }
}

/// One entry as evidence, with why it ranks where it does.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Evidence {
    pub entry: Entry,
    pub outcome: bool,
    pub number: bool,
    pub scope: Option<ScopeLevel>,
    /// Plain words: "Has an outcome", "Has a number", "Reached a whole site".
    pub why: Vec<String>,
}

/// The clauses of `e` that happened and match `filter`.
pub fn matching<'a>(e: &'a Entry, filter: &Filter) -> Vec<&'a Reading> {
    totals::clauses(e).into_iter().filter(|r| filter.matches(&[*r])).collect()
}

fn weigh(e: &Entry, filter: &Filter) -> Evidence {
    let outcome = e.reading.outcome.as_deref().is_some_and(|o| !o.trim().is_empty());
    let number = matching(e, filter).iter().any(|r| r.quantity.is_some_and(f64::is_finite));
    let scope = e.reading.scope_level;
    let mut why = Vec::new();
    if outcome {
        why.push("Has an outcome".to_owned());
    }
    if number {
        why.push("Has a number".to_owned());
    }
    if let Some(s) = scope {
        why.push(reach_words(s).to_owned());
    }
    Evidence { entry: e.clone(), outcome, number, scope, why }
}

/// Entries that are evidence for `filter`, strongest first.
pub fn evidence<'a>(entries: impl IntoIterator<Item = &'a Entry>, filter: &Filter) -> Vec<Evidence> {
    let mut out: Vec<Evidence> =
        entries.into_iter().filter(|e| filter.evidences(e, None)).map(|e| weigh(e, filter)).collect();
    out.sort_by(|a, b| {
        b.outcome
            .cmp(&a.outcome)
            .then(b.number.cmp(&a.number))
            .then(reach(b.scope).cmp(&reach(a.scope)))
            .then(b.entry.day.cmp(&a.entry.day))
            .then(b.entry.created_at.cmp(&a.entry.created_at))
            .then(a.entry.id.cmp(&b.entry.id))
    });
    out
}

/// A number for a sentence: "1,200", "2.5".
pub(crate) fn num(x: f64) -> String {
    super::achievements::num(x)
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

#[derive(Default)]
struct Line {
    unit: Option<String>,
    amount: f64,
    counted: u32,
    times: u32,
    verbs: BTreeMap<String, u32>,
}

/// The totals behind some evidence, a line per year and (type, unit),
/// newest year first, for at most the two newest years: "Filled 180
/// cancellation slots in 2026", "Ordered £500 in 2026", "Chasing: 3 times
/// in 2025". Only clauses that happened and match `filter` count.
pub fn total_lines<'a>(entries: impl IntoIterator<Item = &'a Entry>, filter: &Filter) -> Vec<String> {
    let mut by: BTreeMap<(i16, ActivityType, String), Line> = BTreeMap::new();
    for e in entries {
        if !filter.evidences(e, None) {
            continue;
        }
        for r in matching(e, filter) {
            let unit = r.unit.as_deref().map(str::trim).filter(|u| !u.is_empty() && *u != "%");
            let key = (e.day.year(), r.activity, unit.unwrap_or_default().to_lowercase());
            let line = by.entry(key).or_insert_with(|| Line { unit: unit.map(str::to_owned), ..Line::default() });
            match r.quantity.filter(|q| q.is_finite() && *q >= 0.0 && r.unit.as_deref() != Some("%")) {
                Some(q) => {
                    line.amount += q;
                    line.counted += 1;
                }
                None => line.times += 1,
            }
            if let Some(v) = &r.verb {
                *line.verbs.entry(v.clone()).or_default() += 1;
            }
        }
    }
    let mut years: Vec<i16> = by.keys().map(|k| k.0).collect();
    years.sort_unstable_by(|a, b| b.cmp(a));
    years.dedup();
    years.truncate(2);
    let mut out = Vec::new();
    for year in years {
        let mut lines: Vec<(&(i16, ActivityType, String), &Line)> = by.iter().filter(|(k, _)| k.0 == year).collect();
        lines.sort_by(|a, b| b.1.amount.total_cmp(&a.1.amount).then(b.1.times.cmp(&a.1.times)).then(a.0.1.cmp(&b.0.1)));
        for ((_, activity, _), l) in lines {
            out.push(line_text(*activity, l, year));
        }
    }
    out
}

fn line_text(a: ActivityType, l: &Line, year: i16) -> String {
    // The verb used most, else "logged".
    let verb = l
        .verbs
        .iter()
        .max_by(|x, y| x.1.cmp(y.1).then(y.0.cmp(x.0)))
        .map_or_else(|| "logged".to_owned(), |(v, _)| past_tense(v));
    let verb = capital(&verb);
    if l.counted > 0 {
        return match l.unit.as_deref() {
            Some("£") => format!("{verb} £{} in {year}", num(l.amount)),
            Some(u) => format!("{verb} {} {u} in {year}", num(l.amount)),
            None => format!("{verb} {} in {year}", num(l.amount)),
        };
    }
    let times = if l.times == 1 { "once".to_owned() } else { format!("{} times", l.times) };
    match l.unit.as_deref() {
        Some(u) if u != "£" => format!("{verb} {u} {times} in {year}"),
        _ => format!("{}: {times} in {year}", a.label()),
    }
}

/// The milestones that go with some evidence, newest first: those reached by
/// an evidence entry, and for a skill its "first evidence" milestone. Other
/// skills' "first evidence" milestones are left out.
pub fn milestones_for(topic: &Topic, evidence: &[Evidence], saved: &[Milestone]) -> Vec<Milestone> {
    let ids: std::collections::HashSet<&str> = evidence.iter().map(|e| e.entry.id.as_str()).collect();
    let own = match topic {
        Topic::Competency(c) => Some(format!("first:competency:{}", c.id())),
        Topic::Ksf(_) => None,
    };
    let mut out: Vec<Milestone> = saved
        .iter()
        .filter(|m| {
            if own.as_deref() == Some(m.id.as_str()) {
                return true;
            }
            !matches!(m.kind, Kind::FirstCompetency | Kind::AllCompetencies) && ids.contains(m.entry_id.as_str())
        })
        .cloned()
        .collect();
    out.sort_by(|a, b| b.day.cmp(&a.day).then_with(|| super::achievements::by_id(a, b)));
    out
}

/// What the "Talk about this" view shows for one skill or KSF dimension.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Talk {
    pub id: String,
    pub label: String,
    /// Strongest first.
    pub evidence: Vec<Evidence>,
    pub totals: Vec<String>,
    pub milestones: Vec<Milestone>,
    /// STAR stories tagged with it, confirmed first.
    pub stories: Vec<super::star::Story>,
}

pub fn talk(entries: &[Entry], saved: &[Milestone], topic: &Topic) -> Talk {
    let filter = topic.filter();
    let evidence = evidence(entries, &filter);
    Talk {
        id: topic.id(),
        label: topic.label(),
        totals: total_lines(entries, &filter),
        milestones: milestones_for(topic, &evidence, saved),
        evidence,
        stories: Vec::new(),
    }
}

/// A skill or KSF dimension and how many entries are evidence for it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopicCount {
    pub id: String,
    pub label: String,
    pub entries: u32,
}

/// The picker for "Talk about this": all 12 skills, and the KSF dimensions
/// that have evidence, in catalogue order.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Topics {
    pub competencies: Vec<TopicCount>,
    pub ksf: Vec<TopicCount>,
}

pub fn topics(entries: &[Entry]) -> Topics {
    let mut skills: HashMap<Competency, u32> = HashMap::new();
    let mut dims: HashMap<&str, u32> = HashMap::new();
    for e in entries {
        let done = totals::clauses(e);
        let mut cs: Vec<Competency> = done.iter().flat_map(|r| r.competencies.iter().copied()).collect();
        cs.sort();
        cs.dedup();
        for c in cs {
            *skills.entry(c).or_default() += 1;
        }
        for (k, _) in KSF {
            if done.iter().any(|r| r.ksf.iter().any(|x| x == k)) {
                *dims.entry(k).or_default() += 1;
            }
        }
    }
    Topics {
        competencies: Competency::ALL
            .iter()
            .map(|c| TopicCount {
                id: Topic::Competency(*c).id(),
                label: c.label().to_owned(),
                entries: skills.get(c).copied().unwrap_or(0),
            })
            .collect(),
        ksf: KSF
            .iter()
            .filter_map(|(k, label)| {
                dims.get(k).map(|n| TopicCount { id: Topic::Ksf(k).id(), label: (*label).to_owned(), entries: *n })
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use jiff::Timestamp;
    use jiff::civil::{Date, date};

    use super::*;
    use crate::worklog::read;

    fn entry(n: usize, day: Date, text: &str) -> Entry {
        let at: Timestamp =
            "2026-11-04T09:00:00Z".parse::<Timestamp>().unwrap() + jiff::SignedDuration::from_secs(n as i64);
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

    fn ids(ev: &[Evidence]) -> Vec<&str> {
        ev.iter().map(|e| e.entry.id.as_str()).collect()
    }

    #[test]
    fn topics_parse_and_name_themselves() {
        assert_eq!(Topic::parse("competency:accuracy"), Some(Topic::Competency(Competency::Accuracy)));
        assert_eq!(Topic::parse("ksf:ik1").unwrap().label(), "IK1 Information processing");
        assert_eq!(Topic::parse("ksf:ik1").unwrap().id(), "ksf:ik1");
        for bad in ["", "competency:", "ksf:core9", "skill:accuracy", "accuracy"] {
            assert_eq!(Topic::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn strongest_first_outcome_then_number_then_reach_then_newest() {
        let d = |n| date(2026, 11, n);
        let log = [
            entry(1, d(2), "Filled 3 cancellation slots"), // number
            entry(2, d(3), "Filled cancellation slots for the whole clinic list"), // reach only
            entry(3, d(1), "Filled cancellation slots, so no RTT breaches"), // outcome
            entry(4, d(4), "Filled cancellation slots"),   // nothing, newest
            entry(5, d(1), "Filled 2 cancellation slots, so no RTT breaches"), // outcome and number
            entry(6, d(5), "Filled cancellation slots"),   // nothing, newer still
            entry(7, d(5), "Filled 4 cancellation slots across both sites"), // number and reach
        ];
        let f = Topic::Competency(Competency::Pressure).filter();
        let ev = evidence(&log, &f);
        assert_eq!(ids(&ev), ["e5", "e3", "e7", "e1", "e2", "e6", "e4"]);
        assert_eq!(ev[0].why, ["Has an outcome", "Has a number"]);
        assert_eq!(ev[2].why, ["Has a number", "Reached more than one site"]);
        assert_eq!(ev[4].scope, Some(ScopeLevel::Clinic));
    }

    #[test]
    fn evidence_leaves_out_work_not_done_and_archived() {
        let d = date(2026, 11, 2);
        let mut gone = entry(2, d, "Filled 9 cancellation slots");
        gone.archived = true;
        let log =
            [entry(1, d, "Couldn't fill 3 cancellation slots but chased 2 POs"), gone, entry(3, d, "Filled 1 slot")];
        let f = Filter { activity: Some(ActivityType::CancellationSlots), ..Filter::default() };
        assert_eq!(ids(&evidence(&log, &f)), ["e3"]);
        // The number must come from the matching part: the chase's 2 is not a slot.
        let comm = Topic::Competency(Competency::Communication).filter();
        let ev = evidence(&log[..1], &comm);
        assert_eq!(ids(&ev), ["e1"]);
        assert!(ev[0].number, "2 POs chased");
        assert!(total_lines(&log, &f).iter().all(|l| !l.contains('9')), "{:?}", total_lines(&log, &f));
    }

    #[test]
    fn totals_read_as_sentences_per_year() {
        let log = [
            entry(1, date(2026, 3, 2), "Filled 100 cancellation slots"),
            entry(2, date(2026, 9, 2), "Filled 80 cancellation slots"),
            entry(3, date(2025, 9, 2), "Filled 12 cancellation slots"),
            entry(4, date(2024, 9, 2), "Filled 7 cancellation slots"),
            entry(5, date(2026, 9, 3), "Ordered £350 of printer toner"),
            entry(6, date(2026, 9, 3), "Ordered £150 of gloves"),
            entry(7, date(2025, 9, 3), "Chased the supplier about the order"),
            entry(8, date(2025, 9, 4), "Chased the supplier about the order"),
        ];
        let lines = total_lines(&log, &Filter::default());
        assert_eq!(
            lines,
            [
                "Ordered £500 in 2026",
                "Filled 180 cancellation slots in 2026",
                "Filled 12 cancellation slots in 2025",
                "Chased orders 2 times in 2025",
            ],
            "two newest years only"
        );
        let one = total_lines(&[entry(1, date(2026, 1, 5), "Sent the clinic letters")], &Filter::default());
        assert_eq!(one.len(), 1);
        assert!(one[0].starts_with("Sent letters once in 2026") || one[0].ends_with("once in 2026"), "{one:?}");
    }

    #[test]
    fn talk_gathers_evidence_totals_and_the_right_milestones() {
        let d = date(2026, 11, 2);
        let log = [entry(1, d, "Validated 40 RTT pathways"), entry(2, d, "Booked 6 patients")];
        let at: Timestamp = "2026-11-04T09:00:00Z".parse().unwrap();
        let saved = super::super::achievements::reached(&log, at);
        let t = talk(&log, &saved, &Topic::Competency(Competency::Accuracy));
        assert_eq!((t.id.as_str(), t.label.as_str()), ("competency:accuracy", "Accuracy"));
        assert_eq!(ids(&t.evidence), ["e1"]);
        assert_eq!(t.totals, ["Validated 40 pathways in 2026"]);
        let m: Vec<&str> = t.milestones.iter().map(|m| m.id.as_str()).collect();
        assert!(m.contains(&"first:competency:accuracy"), "{m:?}");
        assert!(m.contains(&"amount:waiting_list:pathways:10"), "{m:?}");
        assert!(!m.contains(&"first:competency:systems"), "another skill's first is left out: {m:?}");
        assert!(!m.iter().any(|id| id.contains("booking")), "{m:?}");

        let k = talk(&log, &saved, &Topic::Ksf("ik2"));
        assert_eq!(ids(&k.evidence), ["e1"]);
        assert!(k.milestones.iter().all(|m| m.kind != Kind::FirstCompetency));
    }

    #[test]
    fn the_picker_lists_every_skill_and_dimensions_with_evidence() {
        let d = date(2026, 11, 2);
        let log = [entry(1, d, "Validated 40 RTT pathways"), entry(2, d, "Couldn't book the interpreter")];
        let t = topics(&log);
        assert_eq!(t.competencies.len(), 12);
        assert_eq!(t.competencies.iter().find(|c| c.id == "competency:accuracy").unwrap().entries, 1);
        assert_eq!(t.competencies.iter().find(|c| c.id == "competency:values").unwrap().entries, 0, "not done");
        assert!(t.ksf.iter().all(|k| k.entries > 0));
        assert!(t.ksf.iter().any(|k| k.id == "ksf:ik1"));
        assert!(!t.ksf.iter().any(|k| k.id == "ksf:core1"), "only from the booking that did not happen");
    }
}
