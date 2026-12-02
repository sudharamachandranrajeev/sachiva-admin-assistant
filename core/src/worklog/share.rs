//! The work-log message (v1): what Sachiva shares with Udyoga (story bank,
//! CV bullets) and Vidya (topics to learn). The same message goes out by two
//! routes: a file, `sachiva-work-log.json`, written to a folder the user
//! picks, and one row of the Brahma sync table `bridge_work_log`.
//!
//! What it holds, for the last 24 months only:
//! - entries: the pseudonymised text and its reading (no archived entries);
//! - counts: totals per (type, unit), by month and by year;
//! - achievements: milestones reached, each with the entry that crossed it;
//! - gap: the one current gap suggestion, or none;
//! - stories: STAR drafts, each sentence linked to its entry, with whether
//!   the user confirmed it and the questions still open;
//! - profile: "my band" and "band I'm aiming for", only when set.
//!
//! What it never holds: the AI help settings, the log of what was sent to
//! AI help, learned corrections, band notes per KSF dimension, or anything
//! the checker flags. Every text field is masked before the message is
//! encoded, and [`ready`] runs the checker again over the whole message
//! before anything is written.
//!
//! The encoding is stable: the same content always gives the same bytes, so
//! a writer can skip a write that changes nothing. Readers must ignore
//! fields they do not know; a newer Sachiva may add some without changing
//! `v`. See `docs/work-log-bridge.md` and `docs/work-log-v1.schema.json`.

use jiff::Span;
use jiff::civil::Date;
use serde::{Deserialize, Serialize, Serializer};

use super::achievements::{self, Gap, Kind, Milestone};
use super::review::Bands;
use super::star::{From, Located, Part, Story};
use super::totals::{self, Period};
use super::{ActivityType, Competency, Entry, Polarity, ScopeLevel, SourceKind};
use crate::checker::{self, Finding};

/// The message version. Bumped only when a reader of v1 would misread v2.
pub const VERSION: u32 = 1;
/// Who wrote the message.
pub const SOURCE: &str = "sachiva";
/// How far back the message reaches, in months.
pub const WINDOW_MONTHS: i64 = 24;
/// The file route's file name.
pub const FILE_NAME: &str = "sachiva-work-log.json";
/// The Brahma sync table and its one row.
pub const TABLE: &str = "bridge_work_log";
pub const ROW_ID: &str = "sachiva.worklog";
/// The row's columns: who wrote it, the message, and when (UTC ISO 8601).
pub const COLUMN_SOURCE: &str = "source";
pub const COLUMN_LOG: &str = "log";
pub const COLUMN_UPDATED: &str = "updated";
/// What a field the checker still flags after masking is replaced with.
pub const HELD_BACK: &str = "[held back]";

/// The days the message covers, both ends included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    pub from: Date,
    pub to: Date,
}

/// The work-log message, v1. Field order here is the order on the wire.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub v: u32,
    pub source: String,
    /// The day the message was built for (the end of the window).
    pub as_of: Date,
    pub window: Window,
    /// Oldest first.
    pub entries: Vec<SharedEntry>,
    /// Months first, then years; each oldest first.
    pub counts: Vec<Count>,
    /// In the order of [`achievements::by_id`].
    pub achievements: Vec<Achievement>,
    pub gap: Option<SharedGap>,
    /// By id.
    pub stories: Vec<SharedStory>,
    /// Only when the user set a band.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<Profile>,
}

/// One entry: the masked text and the reading of its main clause.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedEntry {
    pub id: String,
    pub day: Date,
    pub text: String,
    pub activity: ActivityType,
    pub verb: Option<String>,
    pub object: Option<String>,
    #[serde(serialize_with = "opt_number")]
    pub quantity: Option<f64>,
    #[serde(serialize_with = "opt_number")]
    pub of_total: Option<f64>,
    pub unit: Option<String>,
    pub outcome: Option<String>,
    pub polarity: Polarity,
    /// The scope words as found ("both sites").
    pub scope: Option<String>,
    pub scope_level: Option<ScopeLevel>,
    pub competencies: Vec<Competency>,
    pub ksf: Vec<String>,
    /// The work did not happen ("couldn't book"): not evidence.
    pub negated: bool,
    /// Set when the entry came from an "Add to log?" suggestion.
    pub source_kind: Option<SourceKind>,
}

/// A total for one (type, unit) in one month ("2026-11") or year ("2026").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Count {
    pub period: Period,
    pub key: String,
    pub activity: ActivityType,
    pub unit: Option<String>,
    /// The sum of the numbers given.
    #[serde(serialize_with = "number")]
    pub amount: f64,
    /// Clauses with a number.
    pub counted: u32,
    /// Clauses with no number, each counted once.
    pub times: u32,
}

/// A milestone reached, with the entry that crossed it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Achievement {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    pub activity: Option<ActivityType>,
    pub unit: Option<String>,
    pub competency: Option<Competency>,
    /// "2026-11" for a month milestone.
    pub month: Option<String>,
    /// The total or count crossed, for amount and times milestones.
    #[serde(serialize_with = "opt_number")]
    pub threshold: Option<f64>,
    pub day: Date,
    pub entry_id: String,
    pub entry_text: String,
}

/// A skill or KSF dimension with nothing logged lately.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedGap {
    /// "competency:supporting" or "ksf:core2".
    pub id: String,
    pub competency: Option<Competency>,
    pub ksf: Option<String>,
    /// The last day it was shown; `None` if never.
    pub since: Option<Date>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedSentence {
    pub text: String,
    /// The entry it came from; `None` only for the user's own words.
    pub entry_id: Option<String>,
    /// "entry", "record", "you" or "ai".
    pub from: From,
    /// Says "we": waits for "What did you do yourself?".
    pub we: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedQuestion {
    pub id: String,
    pub part: Part,
    pub entry_id: Option<String>,
    pub text: String,
}

/// A STAR story. Udyoga takes it in unconfirmed whatever `confirmed` says
/// here: the user confirms it there before it counts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedStory {
    pub id: String,
    pub title: String,
    pub entry_ids: Vec<String>,
    pub situation: Vec<SharedSentence>,
    pub task: Vec<SharedSentence>,
    pub action: Vec<SharedSentence>,
    pub result: Vec<SharedSentence>,
    pub confirmed: bool,
    pub competencies: Vec<Competency>,
    pub ksf: Vec<String>,
    pub questions: Vec<SharedQuestion>,
}

/// The user's band settings, without the notes per KSF dimension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub my_band: String,
    pub aiming_for: String,
}

/// What the message is built from.
pub struct Inputs<'a> {
    /// Every entry; archived ones and those outside the window are left out.
    pub entries: &'a [Entry],
    /// The saved milestones.
    pub milestones: &'a [Milestone],
    pub stories: &'a [Story],
    pub bands: &'a Bands,
    /// The current gap, as the Achievements view shows it.
    pub gap: Option<Gap>,
    pub today: Date,
}

/// A whole number goes out as an integer ("40", not "40.0"), so the bytes
/// do not depend on how a number happened to be stored.
fn number<S: Serializer>(x: &f64, s: S) -> Result<S::Ok, S::Error> {
    if x.is_finite() && x.fract() == 0.0 && x.abs() < 9_007_199_254_740_992.0 {
        s.serialize_i64(*x as i64)
    } else if x.is_finite() {
        s.serialize_f64(*x)
    } else {
        s.serialize_none()
    }
}

fn opt_number<S: Serializer>(x: &Option<f64>, s: S) -> Result<S::Ok, S::Error> {
    match x {
        Some(x) => number(x, s),
        None => s.serialize_none(),
    }
}

/// The first day of the window that ends on `today`: the day after the same
/// date 24 months earlier.
pub fn window(today: Date) -> Window {
    let from =
        today.checked_sub(Span::new().months(WINDOW_MONTHS)).ok().and_then(|d| d.tomorrow().ok()).unwrap_or(today);
    Window { from, to: today }
}

fn finite(x: f64) -> Option<f64> {
    x.is_finite().then_some(x)
}

/// The step a milestone crossed: the last part of an amount or times id.
fn threshold(m: &Milestone) -> Option<f64> {
    match m.kind {
        Kind::Amount | Kind::Times => m.id.rsplit(':').next()?.parse::<f64>().ok().and_then(finite),
        _ => None,
    }
}

fn trimmed(s: &Option<String>) -> Option<String> {
    s.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

/// Build the message. Every text field is masked; [`ready`] checks again.
pub fn build(i: Inputs) -> Message {
    let win = window(i.today);
    let inside = |d: Date| d >= win.from && d <= win.to;

    let mut kept: Vec<&Entry> = i.entries.iter().filter(|e| !e.archived && inside(e.day)).collect();
    kept.sort_by(|a, b| a.day.cmp(&b.day).then(a.created_at.cmp(&b.created_at)).then(a.id.cmp(&b.id)));
    let entries = kept
        .iter()
        .map(|e| {
            let r = &e.reading;
            SharedEntry {
                id: e.id.clone(),
                day: e.day,
                text: e.text.clone(),
                activity: r.activity,
                verb: trimmed(&r.verb),
                object: trimmed(&r.object),
                quantity: r.quantity.and_then(finite),
                of_total: r.of_total.and_then(finite),
                unit: trimmed(&r.unit),
                outcome: trimmed(&r.outcome),
                polarity: r.polarity,
                scope: trimmed(&r.scope),
                scope_level: r.scope_level,
                competencies: r.competencies.clone(),
                ksf: r.ksf.clone(),
                negated: r.negated,
                source_kind: e.source.as_ref().map(|s| s.kind),
            }
        })
        .collect();

    let mut counts = Vec::new();
    for period in [Period::Month, Period::Year] {
        let mut by: std::collections::BTreeMap<String, Vec<&Entry>> = std::collections::BTreeMap::new();
        for e in &kept {
            let key = match period {
                Period::Year => e.day.year().to_string(),
                _ => achievements::month_key(e.day),
            };
            by.entry(key).or_default().push(e);
        }
        for (key, list) in by {
            let mut tallies = totals::tally(list.iter().copied());
            tallies.sort_by(|a, b| {
                a.activity.id().cmp(b.activity.id()).then_with(|| a.unit.as_deref().cmp(&b.unit.as_deref()))
            });
            counts.extend(tallies.into_iter().map(|t| Count {
                period,
                key: key.clone(),
                activity: t.activity,
                unit: t.unit,
                amount: t.amount,
                counted: t.counted,
                times: t.times,
            }));
        }
    }

    let mut reached: Vec<&Milestone> = i.milestones.iter().filter(|m| inside(m.day)).collect();
    reached.sort_by(|a, b| achievements::by_id(a, b));
    let achievements = reached
        .into_iter()
        .map(|m| Achievement {
            id: m.id.clone(),
            kind: m.kind,
            title: m.title.clone(),
            activity: m.activity,
            unit: m.unit.clone(),
            competency: m.competency,
            month: m.month.clone(),
            threshold: threshold(m),
            day: m.day,
            entry_id: m.entry_id.clone(),
            entry_text: m.entry_text.clone(),
        })
        .collect();

    let gap = i.gap.map(|g| SharedGap { id: g.id, competency: g.competency, ksf: g.ksf, since: g.since, text: g.text });

    let ids: std::collections::HashSet<&str> = kept.iter().map(|e| e.id.as_str()).collect();
    let mut stories: Vec<SharedStory> = i
        .stories
        .iter()
        .filter(|s| s.entry_ids.iter().any(|e| ids.contains(e.as_str())))
        .map(|s| {
            let mut s = s.clone();
            s.ask();
            let part = |p: &[super::star::Sentence]| {
                p.iter()
                    .map(|x| SharedSentence {
                        text: x.text.clone(),
                        entry_id: x.entry_id.clone(),
                        from: x.from,
                        we: x.we,
                    })
                    .collect()
            };
            SharedStory {
                id: s.id.clone(),
                title: s.title.clone(),
                entry_ids: s.entry_ids.clone(),
                situation: part(&s.situation),
                task: part(&s.task),
                action: part(&s.action),
                result: part(&s.result),
                confirmed: s.confirmed,
                competencies: s.competencies.clone(),
                ksf: s.ksf.clone(),
                questions: s
                    .questions
                    .iter()
                    .map(|q| SharedQuestion {
                        id: q.id.clone(),
                        part: q.part,
                        entry_id: q.entry_id.clone(),
                        text: q.text.clone(),
                    })
                    .collect(),
            }
        })
        .collect();
    stories.sort_by(|a, b| a.id.cmp(&b.id));

    let (my_band, aiming_for) = (i.bands.my_band.trim(), i.bands.aiming_for.trim());
    let profile = (!my_band.is_empty() || !aiming_for.is_empty())
        .then(|| Profile { my_band: my_band.to_owned(), aiming_for: aiming_for.to_owned() });

    let mut m = Message {
        v: VERSION,
        source: SOURCE.to_owned(),
        as_of: i.today,
        window: win,
        entries,
        counts,
        achievements,
        gap,
        stories,
        profile,
    };
    mask_all(&mut m, i32::from(i.today.year()));
    m
}

impl Message {
    /// Every free-text field, with where it is: "entries.3.text".
    fn texts_mut(&mut self) -> Vec<(String, &mut String)> {
        let mut out: Vec<(String, &mut String)> = Vec::new();
        for (i, e) in self.entries.iter_mut().enumerate() {
            out.push((format!("entries.{i}.text"), &mut e.text));
            for (name, v) in [
                ("verb", &mut e.verb),
                ("object", &mut e.object),
                ("unit", &mut e.unit),
                ("outcome", &mut e.outcome),
                ("scope", &mut e.scope),
            ] {
                if let Some(v) = v {
                    out.push((format!("entries.{i}.{name}"), v));
                }
            }
        }
        for (i, c) in self.counts.iter_mut().enumerate() {
            if let Some(u) = &mut c.unit {
                out.push((format!("counts.{i}.unit"), u));
            }
        }
        for (i, a) in self.achievements.iter_mut().enumerate() {
            out.push((format!("achievements.{i}.title"), &mut a.title));
            out.push((format!("achievements.{i}.entryText"), &mut a.entry_text));
            if let Some(u) = &mut a.unit {
                out.push((format!("achievements.{i}.unit"), u));
            }
        }
        if let Some(g) = &mut self.gap {
            out.push(("gap.text".into(), &mut g.text));
        }
        for (i, s) in self.stories.iter_mut().enumerate() {
            out.push((format!("stories.{i}.title"), &mut s.title));
            for (name, part) in [
                ("situation", &mut s.situation),
                ("task", &mut s.task),
                ("action", &mut s.action),
                ("result", &mut s.result),
            ] {
                for (j, x) in part.iter_mut().enumerate() {
                    out.push((format!("stories.{i}.{name}.{j}.text"), &mut x.text));
                }
            }
            for (j, q) in s.questions.iter_mut().enumerate() {
                out.push((format!("stories.{i}.questions.{j}.text"), &mut q.text));
            }
        }
        if let Some(p) = &mut self.profile {
            out.push(("profile.myBand".into(), &mut p.my_band));
            out.push(("profile.aimingFor".into(), &mut p.aiming_for));
        }
        out
    }

    /// What the checker finds anywhere in the message.
    pub fn findings(&mut self, year: i32) -> Vec<Located> {
        let mut found = Vec::new();
        for (at, text) in self.texts_mut() {
            found.extend(checker::check(text, year).into_iter().map(|finding| Located { at: at.clone(), finding }));
        }
        found
    }
}

/// Mask every finding. A field the checker still flags after that is held
/// back whole: it never leaves Sachiva.
fn mask_all(m: &mut Message, year: i32) {
    for (_, text) in m.texts_mut() {
        mask_one(text, year);
    }
}

fn mask_one(text: &mut String, year: i32) {
    for _ in 0..3 {
        let found: Vec<Finding> = checker::check(text, year);
        if found.is_empty() {
            return;
        }
        *text = checker::mask(text, &found);
    }
    if !checker::check(text, year).is_empty() {
        *text = HELD_BACK.to_owned();
    }
}

/// The stable wire form: compact JSON, fields in a fixed order, whole
/// numbers as integers.
pub fn encode(m: &Message) -> String {
    serde_json::to_string(m).expect("the message always encodes")
}

/// Run the checker over the whole message once more and encode it. Any
/// finding stops it: nothing is written.
pub fn ready(m: &Message) -> Result<String, Vec<Located>> {
    let mut copy = m.clone();
    let found = copy.findings(i32::from(m.as_of.year()));
    if found.is_empty() { Ok(encode(m)) } else { Err(found) }
}

/// Read a message, ignoring fields this version does not know.
pub fn decode(json: &str) -> Result<Message, serde_json::Error> {
    serde_json::from_str(json)
}

#[cfg(test)]
mod tests;
