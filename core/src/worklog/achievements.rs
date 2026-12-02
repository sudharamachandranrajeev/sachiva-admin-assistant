//! Milestones and gaps, worked out from the log. No streaks and no missed
//! days: a milestone is a total reached, a best month, a first time, or a
//! month above the usual range. Nothing here can be lost by missing a day.
//!
//! What can be unlocked:
//! - a unit total crossing 10, 50, 100, 250, 500 or 1000, all time, for each
//!   (type, unit);
//! - a type logged 10, 50 or 100 times with no number;
//! - a best month for a (type, unit), once it has at least 3 months of data;
//! - the first entry of a type, the first evidence of a skill (competency),
//!   and all 12 skills evidenced;
//! - a month above the upper process limit of the (type, unit)'s monthly
//!   XmR chart ([`crate::spc`]), only once the chart has 15 months, so its
//!   limits are no longer "trial".
//!
//! [`reached`] replays the log in day order and says which entry crossed each
//! one. The store saves a milestone the first time it is reached and never
//! takes it away; archived entries are left out of the replay, so they cannot
//! unlock anything new.
//!
//! A gap is a skill or KSF dimension with nothing logged in 90 days. At most
//! one is offered at a time, in plain words, and it can be snoozed.

use std::collections::{BTreeMap, HashMap, HashSet};

use jiff::civil::Date;
use jiff::{Timestamp, ToSpan};
use serde::{Deserialize, Serialize};

use super::totals::{self, Filter};
use super::{ActivityType, Competency, Entry, KSF};
use crate::spc::{self, Better};

/// Unit totals that unlock a milestone.
pub const AMOUNT_STEPS: [f64; 6] = [10.0, 50.0, 100.0, 250.0, 500.0, 1000.0];
/// "Logged N times" steps for a type.
pub const TIMES_STEPS: [u32; 3] = [10, 50, 100];
/// Months with data before a best month counts.
pub const BEST_MONTH_MIN: usize = 3;
/// Days with no evidence before a skill or KSF dimension is a gap.
pub const GAP_DAYS: i64 = 90;
/// How long Dismiss hides a gap.
pub const SNOOZE_DAYS: i64 = 30;
/// How many "Next up" items to show.
pub const NEXT_UP: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Amount,
    Times,
    BestMonth,
    FirstActivity,
    FirstCompetency,
    AllCompetencies,
    AboveLimit,
}

/// One milestone, with the entry that crossed it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Milestone {
    /// Stable: the same milestone always has the same id, so it is saved once.
    pub id: String,
    pub kind: Kind,
    /// In plain words: "50 cancellation slots filled".
    pub title: String,
    pub activity: Option<ActivityType>,
    pub unit: Option<String>,
    pub competency: Option<Competency>,
    /// "2026-11" for a month milestone.
    pub month: Option<String>,
    /// The day of the entry that crossed it.
    pub day: Date,
    pub entry_id: String,
    /// The entry's words when it was crossed (already checked and masked).
    pub entry_text: String,
    pub unlocked_at: Timestamp,
    /// Fields written by a newer Sachiva, kept so saving here does not drop them.
    #[serde(flatten)]
    pub extra: crate::model::Extra,
}

/// Progress towards the next milestone of one kind: "38 of 50 cancellation
/// slots filled".
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub id: String,
    pub text: String,
    pub have: f64,
    pub need: f64,
}

/// A skill or KSF dimension with nothing logged lately.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gap {
    /// "competency:supporting" or "ksf:core2": what a snooze is saved under.
    pub id: String,
    pub competency: Option<Competency>,
    pub ksf: Option<String>,
    /// The day of the last entry that showed it; `None` if none ever did.
    pub since: Option<Date>,
    /// "You haven't logged anything about training or supporting colleagues
    /// since August. Done any lately?"
    pub text: String,
}

/// What the Achievements view shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Achievements {
    /// Newest first.
    pub unlocked: Vec<Milestone>,
    pub next_up: Vec<Progress>,
    pub gap: Option<Gap>,
}

pub(crate) fn num(x: f64) -> String {
    let whole = x.round() as i64;
    if (x - whole as f64).abs() > 1e-9 {
        return format!("{:.2}", x).trim_end_matches('0').trim_end_matches('.').to_owned();
    }
    let digits = whole.abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if whole < 0 { format!("-{out}") } else { out }
}

/// The word for doing a type of work, where one fits every unit.
fn verb(a: ActivityType) -> &'static str {
    match a {
        ActivityType::Booking => "booked",
        ActivityType::CancellationSlots => "filled",
        ActivityType::Chasing => "chased",
        ActivityType::Procurement => "ordered",
        _ => "logged",
    }
}

/// "50 cancellation slots filled", "£500 ordered", "50 done in Booking".
/// With `of`, progress: "38 of 50 cancellation slots filled".
fn amount_words(a: ActivityType, unit: Option<&str>, n: f64, of: Option<f64>) -> String {
    match unit {
        Some("£") => match of {
            Some(have) => format!("£{} of £{} {}", num(have), num(n), verb(a)),
            None => format!("£{} {}", num(n), verb(a)),
        },
        Some(u) => {
            let n = of.map_or_else(|| num(n), |have| format!("{} of {}", num(have), num(n)));
            format!("{n} {u} {}", verb(a))
        }
        None => {
            let n = of.map_or_else(|| num(n), |have| format!("{} of {}", num(have), num(n)));
            format!("{n} done in {}", a.label())
        }
    }
}

/// What a (type, unit) is called in a sentence: the unit, or the type.
fn subject(a: ActivityType, unit: Option<&str>) -> String {
    match unit {
        Some(u) if u != "£" => u.to_owned(),
        Some(_) => format!("{} (£)", a.label().to_lowercase()),
        None => a.label().to_lowercase(),
    }
}

pub(crate) fn month_key(d: Date) -> String {
    format!("{:04}-{:02}", d.year(), d.month())
}

pub(crate) fn month_name(d: Date) -> String {
    d.strftime("%B %Y").to_string()
}

fn month_index(d: Date) -> i32 {
    i32::from(d.year()) * 12 + i32::from(d.month()) - 1
}

/// The counted clauses' key: (type, lowercased unit), with the unit as first
/// written. `None` for a percentage, which is a rate and is never added up.
fn unit_of(r: &super::Reading) -> Option<String> {
    r.unit.as_deref().map(str::trim).filter(|u| !u.is_empty()).map(str::to_owned)
}

#[derive(Default)]
struct Line {
    unit: Option<String>,
    amount: f64,
    /// Month index to the amount in it.
    months: BTreeMap<i32, f64>,
}

/// Milestone ids in a steady order with numbers compared as numbers, so
/// "…:10", "…:50", "…:100", "…:1000" sort by size and not as text.
pub fn by_id(a: &Milestone, b: &Milestone) -> std::cmp::Ordering {
    let (mut x, mut y) = (a.id.split(':'), b.id.split(':'));
    loop {
        let o = match (x.next(), y.next()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => std::cmp::Ordering::Less,
            (Some(_), None) => std::cmp::Ordering::Greater,
            (Some(p), Some(q)) => match (p.parse::<f64>(), q.parse::<f64>()) {
                (Ok(m), Ok(n)) => m.total_cmp(&n),
                _ => p.cmp(q),
            },
        };
        if o.is_ne() {
            return o;
        }
    }
}

/// Every milestone the log has reached, each with the entry that crossed
/// it, in the order they were crossed. Archived entries and clauses that did
/// not happen are left out. `at` becomes each one's unlock time.
pub fn reached(entries: &[Entry], at: Timestamp) -> Vec<Milestone> {
    let mut order: Vec<&Entry> = entries.iter().filter(|e| !e.archived).collect();
    order.sort_by(|a, b| a.day.cmp(&b.day).then(a.created_at.cmp(&b.created_at)).then(a.id.cmp(&b.id)));

    let mut lines: HashMap<(ActivityType, String), Line> = HashMap::new();
    let mut times: HashMap<ActivityType, u32> = HashMap::new();
    let mut types: HashSet<ActivityType> = HashSet::new();
    let mut skills: HashSet<Competency> = HashSet::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();

    for e in order {
        let mut add =
            |id: String, kind: Kind, title: String, a: Option<ActivityType>, unit: Option<String>, c, month| {
                if seen.insert(id.clone()) {
                    out.push(Milestone {
                        id,
                        kind,
                        title,
                        activity: a,
                        unit,
                        competency: c,
                        month,
                        day: e.day,
                        entry_id: e.id.clone(),
                        entry_text: e.text.clone(),
                        unlocked_at: at,
                        extra: Default::default(),
                    });
                }
            };
        for r in totals::clauses(e) {
            let a = r.activity;
            for c in &r.competencies {
                if skills.insert(*c) {
                    add(
                        format!("first:competency:{}", c.id()),
                        Kind::FirstCompetency,
                        format!("First evidence of {}", c.label()),
                        None,
                        None,
                        Some(*c),
                        None,
                    );
                }
            }
            if a == ActivityType::Other {
                continue;
            }
            if types.insert(a) {
                add(
                    format!("first:activity:{}", a.id()),
                    Kind::FirstActivity,
                    format!("First time logged: {}", a.label()),
                    Some(a),
                    None,
                    None,
                    None,
                );
            }
            let unit = unit_of(r);
            let quantity = r.quantity.filter(|q| q.is_finite() && *q >= 0.0 && unit.as_deref() != Some("%"));
            let Some(q) = quantity else {
                let n = times.entry(a).or_default();
                let before = *n;
                *n += 1;
                for step in TIMES_STEPS.into_iter().filter(|s| before < *s && *n >= *s) {
                    add(
                        format!("times:{}:{step}", a.id()),
                        Kind::Times,
                        format!("{} logged {step} times", a.label()),
                        Some(a),
                        None,
                        None,
                        None,
                    );
                }
                continue;
            };
            let key = unit.as_deref().unwrap_or_default().to_lowercase();
            let line = lines.entry((a, key.clone())).or_insert_with(|| Line { unit: unit.clone(), ..Line::default() });
            let before = line.amount;
            line.amount += q;
            let shown = line.unit.clone();
            for step in AMOUNT_STEPS.into_iter().filter(|s| before < *s && line.amount >= *s) {
                add(
                    format!("amount:{}:{key}:{step}", a.id()),
                    Kind::Amount,
                    amount_words(a, shown.as_deref(), step, None),
                    Some(a),
                    shown.clone(),
                    None,
                    None,
                );
            }
            let m = month_index(e.day);
            *line.months.entry(m).or_default() += q;
            let this = line.months[&m];
            let with_data = line.months.values().filter(|v| **v > 0.0).count();
            let best_before = line.months.iter().filter(|(k, _)| **k != m).map(|(_, v)| *v).fold(0.0, f64::max);
            let what = subject(a, shown.as_deref());
            if with_data >= BEST_MONTH_MIN && this > best_before {
                add(
                    format!("best:{}:{key}:{}", a.id(), month_key(e.day)),
                    Kind::BestMonth,
                    format!("Your best month for {what}: {}", month_name(e.day)),
                    Some(a),
                    shown.clone(),
                    None,
                    Some(month_key(e.day)),
                );
            }
            // The monthly chart: every month from the first with data to this
            // one, an empty month counting as 0.
            let first = *line.months.keys().next().unwrap_or(&m);
            if (m - first + 1) as usize >= spc::ROBUST_POINTS {
                let values: Vec<Option<f64>> =
                    (first..=m).map(|i| Some(line.months.get(&i).copied().unwrap_or(0.0))).collect();
                if let Some(chart) = spc::analyse(&values, Better::Higher, None)
                    && !chart.trial
                    && this > chart.upper
                {
                    add(
                        format!("spc:{}:{key}:{}", a.id(), month_key(e.day)),
                        Kind::AboveLimit,
                        format!("{} was above your usual range for {what}", month_name(e.day)),
                        Some(a),
                        shown.clone(),
                        None,
                        Some(month_key(e.day)),
                    );
                }
            }
        }
        if skills.len() == Competency::ALL.len() {
            add(
                "all:competencies".into(),
                Kind::AllCompetencies,
                format!("All {} skills have evidence", Competency::ALL.len()),
                None,
                None,
                None,
                None,
            );
        }
    }
    out
}

/// The nearest milestones not yet unlocked, as progress, closest first.
/// `saved` holds the ids already unlocked.
pub fn next_up(entries: &[Entry], saved: &HashSet<String>) -> Vec<Progress> {
    let mut out = Vec::new();
    let mut times: BTreeMap<ActivityType, u32> = BTreeMap::new();
    for t in totals::tally(entries) {
        if t.activity == ActivityType::Other {
            continue;
        }
        *times.entry(t.activity).or_default() += t.times;
        if t.counted == 0 {
            continue;
        }
        let key = t.unit.as_deref().unwrap_or_default().to_lowercase();
        if let Some(step) = AMOUNT_STEPS
            .into_iter()
            .find(|s| *s > t.amount && !saved.contains(&format!("amount:{}:{key}:{s}", t.activity.id())))
        {
            out.push(Progress {
                id: format!("amount:{}:{key}:{step}", t.activity.id()),
                text: amount_words(t.activity, t.unit.as_deref(), step, Some(t.amount)),
                have: t.amount,
                need: step,
            });
        }
    }
    for (a, n) in times.into_iter().filter(|(_, n)| *n > 0) {
        if let Some(step) =
            TIMES_STEPS.into_iter().find(|s| *s > n && !saved.contains(&format!("times:{}:{s}", a.id())))
        {
            out.push(Progress {
                id: format!("times:{}:{step}", a.id()),
                text: format!("{} logged {n} of {step} times", a.label()),
                have: f64::from(n),
                need: f64::from(step),
            });
        }
    }
    let skills: HashSet<Competency> =
        entries.iter().flat_map(totals::clauses).flat_map(|r| r.competencies.iter().copied()).collect();
    let all = Competency::ALL.len();
    if !skills.is_empty() && skills.len() < all && !saved.contains("all:competencies") {
        out.push(Progress {
            id: "all:competencies".into(),
            text: format!("{} of {all} skills have evidence", skills.len()),
            have: skills.len() as f64,
            need: all as f64,
        });
    }
    out.sort_by(|a, b| (b.have / b.need).total_cmp(&(a.have / a.need)).then(a.id.cmp(&b.id)));
    out.truncate(NEXT_UP);
    out
}

/// What a skill is about, for the gap sentence.
fn topic(c: Competency) -> &'static str {
    match c {
        Competency::Prioritising => "prioritising work",
        Competency::Accuracy => "getting the details right",
        Competency::Communication => "talking or writing to patients and colleagues",
        Competency::Teamwork => "working with your team",
        Competency::ProblemSolving => "solving a problem",
        Competency::Improvement => "improving how things are done",
        Competency::Service => "helping patients",
        Competency::Confidentiality => "keeping information safe",
        Competency::Systems => "using your systems",
        Competency::Supporting => "training or supporting colleagues",
        Competency::Pressure => "working under pressure",
        Competency::Values => "showing the NHS values",
    }
}

/// "Core 2 Personal and people development" → "personal and people
/// development (KSF Core 2)".
fn ksf_topic(id: &str) -> String {
    let label = KSF.iter().find(|(k, _)| *k == id).map_or(id, |(_, l)| l);
    let words: Vec<&str> = label.split(' ').collect();
    let code = if words.first() == Some(&"Core") { 2 } else { 1 };
    let (code, name) = (words[..code.min(words.len())].join(" "), words[code.min(words.len())..].join(" "));
    format!("{} (KSF {code})", name.to_lowercase())
}

/// The one gap to offer, or none. `snoozed` maps a gap id to the day its
/// snooze ends. Only judged once the log is at least [`GAP_DAYS`] old, so a
/// new log is never told it is missing things.
pub fn gap(entries: &[Entry], snoozed: &HashMap<String, Date>, today: Date) -> Option<Gap> {
    let live: Vec<&Entry> = entries.iter().filter(|e| !e.archived).collect();
    let cut = today.checked_sub(GAP_DAYS.days()).ok()?;
    if live.iter().map(|e| e.day).min().is_none_or(|first| first > cut) {
        return None;
    }
    // Only work that happened is evidence: "couldn't book" closes no gap.
    let last = |f: Filter| live.iter().filter(|e| f.evidences(e, None)).map(|e| e.day).max();
    let quiet = |id: &str| snoozed.get(id).is_some_and(|until| *until > today);
    let since = |d: Date| {
        if d.year() == today.year() { d.strftime("%B").to_string() } else { d.strftime("%B %Y").to_string() }
    };

    let mut lapsed: Vec<(Date, Competency)> = Vec::new();
    let mut never: Vec<Competency> = Vec::new();
    for c in Competency::ALL {
        if quiet(&format!("competency:{}", c.id())) {
            continue;
        }
        match last(Filter { competency: Some(c), ..Filter::default() }) {
            Some(d) if d <= cut => lapsed.push((d, c)),
            Some(_) => {}
            None => never.push(c),
        }
    }
    let mut dims: Vec<(Date, &str)> = Vec::new();
    for (k, _) in KSF {
        if quiet(&format!("ksf:{k}")) {
            continue;
        }
        if let Some(d) = last(Filter { ksf: Some(k.to_owned()), ..Filter::default() })
            && d <= cut
        {
            dims.push((d, k));
        }
    }
    // Longest gap first; a tie keeps the catalogue order.
    lapsed.sort_by_key(|x| x.0);
    dims.sort_by_key(|x| x.0);
    let lapsed_text = |d: Date, about: &str| {
        format!("You haven't logged anything about {about} since {}. Done any lately?", since(d))
    };
    if let Some((d, c)) = lapsed.first() {
        return Some(Gap {
            id: format!("competency:{}", c.id()),
            competency: Some(*c),
            ksf: None,
            since: Some(*d),
            text: lapsed_text(*d, topic(*c)),
        });
    }
    if let Some(c) = never.first() {
        return Some(Gap {
            id: format!("competency:{}", c.id()),
            competency: Some(*c),
            ksf: None,
            since: None,
            text: format!("Nothing in your log shows {} yet. Done any lately?", topic(*c)),
        });
    }
    dims.first().map(|(d, k)| Gap {
        id: format!("ksf:{k}"),
        competency: None,
        ksf: Some((*k).to_owned()),
        since: Some(*d),
        text: lapsed_text(*d, &ksf_topic(k)),
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use jiff::civil::date;

    use super::*;
    use crate::worklog::read;

    fn at() -> Timestamp {
        "2026-11-04T09:00:00Z".parse().unwrap()
    }

    fn entry(n: usize, day: Date, text: &str) -> Entry {
        let created: Timestamp =
            day.to_zoned(jiff::tz::TimeZone::UTC).unwrap().timestamp() + jiff::SignedDuration::from_secs(n as i64);
        Entry {
            id: format!("e{n:04}"),
            day,
            text: text.into(),
            reading: read(text, day, &HashMap::new()),
            user_fixed: Vec::new(),
            archived: false,
            source: None,
            created_at: created,
            updated_at: created,
            revision: 1,
            extra: Default::default(),
        }
    }

    fn ids(m: &[Milestone]) -> Vec<&str> {
        m.iter().map(|m| m.id.as_str()).collect()
    }

    #[test]
    fn milestones_on_the_same_day_sort_by_size() {
        let d = date(2026, 11, 2);
        let log = [entry(1, d, "Filled 1200 cancellation slots")];
        let mut got: Vec<Milestone> = reached(&log, at()).into_iter().filter(|m| m.kind == Kind::Amount).collect();
        got.reverse();
        got.sort_by(by_id);
        let steps: Vec<&str> = got.iter().map(|m| m.id.rsplit(':').next().unwrap()).collect();
        assert_eq!(steps, ["10", "50", "100", "250", "500", "1000"]);
        let months = super::super::review::months(&log, &got);
        let steps: Vec<&str> = months[0].milestones.iter().map(|m| m.id.rsplit(':').next().unwrap()).collect();
        assert_eq!(steps, ["10", "50", "100", "250", "500", "1000"], "the roll-up too");
    }

    #[test]
    fn unit_totals_cross_each_step_once_with_the_entry_that_crossed_it() {
        let d = date(2026, 11, 2);
        let log = [
            entry(1, d, "Filled 8 cancellation slots"),
            entry(2, d, "Filled 4 cancellation slots"),
            entry(3, d, "Filled 40 cancellation slots"),
            entry(4, d, "Filled 300 cancellation slots"),
        ];
        let got = reached(&log, at());
        let amounts: Vec<&Milestone> = got.iter().filter(|m| m.kind == Kind::Amount).collect();
        assert_eq!(
            amounts.iter().map(|m| (m.title.as_str(), m.entry_id.as_str())).collect::<Vec<_>>(),
            [
                ("10 cancellation slots filled", "e0002"),
                ("50 cancellation slots filled", "e0003"),
                ("100 cancellation slots filled", "e0004"),
                ("250 cancellation slots filled", "e0004"),
            ]
        );
        assert_eq!(amounts[0].id, "amount:cancellation_slots:cancellation slots:10");
        assert_eq!(amounts[0].entry_text, "Filled 4 cancellation slots");
        assert_eq!(amounts[0].day, d);
    }

    #[test]
    fn money_and_no_unit_read_plainly() {
        let d = date(2026, 11, 2);
        let got = reached(&[entry(1, d, "Ordered £600 of printer toner"), entry(2, d, "Booked 12")], at());
        let titles: Vec<&str> = got.iter().filter(|m| m.kind == Kind::Amount).map(|m| m.title.as_str()).collect();
        assert!(titles.contains(&"£500 ordered"), "{titles:?}");
        assert!(titles.contains(&"10 done in Booking"), "{titles:?}");
        assert_eq!(num(1000.0), "1,000");
        assert_eq!(num(2.5), "2.5");
    }

    #[test]
    fn percentages_and_not_done_never_add_up() {
        let d = date(2026, 11, 2);
        let mut log = vec![entry(1, d, "Couldn't book 60 patients")];
        for i in 0..3 {
            log.push(entry(2 + i, d, "Reduced DNAs by 20% in ENT"));
        }
        let got = reached(&log, at());
        assert!(got.iter().all(|m| m.kind != Kind::Amount), "{:?}", ids(&got));
        assert!(!ids(&got).contains(&"first:activity:booking"), "a clause that did not happen is not a first");
    }

    #[test]
    fn times_count_entries_with_no_number() {
        let d = date(2026, 11, 2);
        let log: Vec<Entry> = (0..10).map(|i| entry(i, d, "Chased the supplier about the order")).collect();
        let got = reached(&log, at());
        let times: Vec<&Milestone> = got.iter().filter(|m| m.kind == Kind::Times).collect();
        assert_eq!(times.len(), 1);
        assert_eq!((times[0].title.as_str(), times[0].entry_id.as_str()), ("Chasing logged 10 times", "e0009"));
    }

    #[test]
    fn firsts_and_all_twelve_skills() {
        let d = date(2026, 11, 2);
        let log = [entry(1, d, "Booked 6 patients"), entry(2, d, "Booked 2 patients")];
        let got = reached(&log, at());
        let first = got.iter().find(|m| m.id == "first:activity:booking").unwrap();
        assert_eq!((first.entry_id.as_str(), first.title.as_str()), ("e0001", "First time logged: Booking"));
        assert!(got.iter().any(|m| m.kind == Kind::FirstCompetency && m.entry_id == "e0001"));
        assert!(!ids(&got).contains(&"all:competencies"));

        let mut e = entry(3, d, "Ran the team huddle");
        e.reading.competencies = Competency::ALL.to_vec();
        let got = reached(&[entry(1, d, "Booked 6 patients"), e], at());
        let all = got.iter().find(|m| m.id == "all:competencies").unwrap();
        assert_eq!((all.entry_id.as_str(), all.title.as_str()), ("e0003", "All 12 skills have evidence"));
        assert_eq!(got.iter().filter(|m| m.kind == Kind::FirstCompetency).count(), 12);
    }

    #[test]
    fn archived_entries_unlock_nothing() {
        let d = date(2026, 11, 2);
        let mut big = entry(1, d, "Filled 60 cancellation slots");
        big.archived = true;
        let got = reached(&[big, entry(2, d, "Filled 5 cancellation slots")], at());
        assert!(got.iter().all(|m| m.entry_id == "e0002"), "{:?}", ids(&got));
        assert!(got.iter().all(|m| m.kind != Kind::Amount));
    }

    #[test]
    fn a_best_month_needs_three_months_of_data() {
        let log = [
            entry(1, date(2026, 8, 3), "Filled 5 cancellation slots"),
            entry(2, date(2026, 9, 3), "Filled 9 cancellation slots"),
        ];
        assert!(reached(&log, at()).iter().all(|m| m.kind != Kind::BestMonth), "two months are not enough");
        let mut log = log.to_vec();
        log.push(entry(3, date(2026, 10, 1), "Filled 6 cancellation slots"));
        log.push(entry(4, date(2026, 10, 9), "Filled 2 cancellation slots"));
        log.push(entry(5, date(2026, 10, 20), "Filled 3 cancellation slots"));
        let got = reached(&log, at());
        let best: Vec<&Milestone> = got.iter().filter(|m| m.kind == Kind::BestMonth).collect();
        assert_eq!(best.len(), 1, "{:?}", ids(&got));
        // 6 + 2 = 8 is not more than September's 9; 8 + 3 = 11 is.
        assert_eq!(best[0].entry_id, "e0005");
        assert_eq!(best[0].month.as_deref(), Some("2026-10"));
        assert_eq!(best[0].title, "Your best month for cancellation slots: October 2026");
    }

    fn months(values: &[f64]) -> Vec<Entry> {
        values
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let m = date(2025, 1, 1).checked_add((i as i32).months()).unwrap();
                entry(i + 1, m.checked_add(9.days()).unwrap(), &format!("Typed {v} letters"))
            })
            .collect()
    }

    #[test]
    fn a_month_above_the_upper_process_limit() {
        // Fourteen ordinary months, then a big one: 15 points, limits not trial.
        let mut v = vec![20.0, 22.0, 19.0, 21.0, 20.0, 23.0, 18.0, 21.0, 20.0, 22.0, 19.0, 21.0, 20.0, 22.0];
        v.push(60.0);
        let got = reached(&months(&v), at());
        let spc: Vec<&Milestone> = got.iter().filter(|m| m.kind == Kind::AboveLimit).collect();
        assert_eq!(spc.len(), 1, "{:?}", ids(&got));
        assert_eq!(spc[0].month.as_deref(), Some("2026-03"));
        assert_eq!(spc[0].title, "March 2026 was above your usual range for letters");
        assert_eq!(spc[0].id, "spc:correspondence:letters:2026-03");

        // The same jump with only 14 months: the limits are still a trial.
        let short = &v[1..];
        assert!(reached(&months(short), at()).iter().all(|m| m.kind != Kind::AboveLimit));
        // Steady months never break the limit.
        assert!(reached(&months(&[20.0; 16]), at()).iter().all(|m| m.kind != Kind::AboveLimit));
    }

    #[test]
    fn next_up_shows_the_nearest_three() {
        let d = date(2026, 11, 2);
        let log = [
            entry(1, d, "Filled 38 cancellation slots"),
            entry(2, d, "Booked 3 patients"),
            entry(3, d, "Typed 9 letters"),
            entry(4, d, "Chased the supplier about the order"),
        ];
        let saved: HashSet<String> = reached(&log, at()).into_iter().map(|m| m.id).collect();
        let next = next_up(&log, &saved);
        assert_eq!(next.len(), 3);
        assert_eq!(next[0].text, "9 of 10 letters logged");
        assert_eq!(next[1].text, "38 of 50 cancellation slots filled");
        assert!(next.iter().all(|p| p.have < p.need));
        // A step already saved (its entries since archived) is skipped.
        let letters = [entry(3, d, "Typed 9 letters")];
        let saved = HashSet::from(["amount:correspondence:letters:10".to_string()]);
        assert_eq!(next_up(&letters, &saved)[0].text, "9 of 50 letters logged");
    }

    #[test]
    fn gaps_wait_for_a_90_day_log_and_offer_one_at_a_time() {
        let today = date(2026, 11, 4);
        let young = [entry(1, date(2026, 9, 1), "Trained 2 new starters on the booking system")];
        assert_eq!(gap(&young, &HashMap::new(), today), None, "a log under 90 days old has no gaps");

        let mut trained = entry(1, date(2026, 8, 3), "Trained 2 new starters on the booking system");
        trained.reading.competencies = vec![Competency::Supporting];
        let log = [trained, entry(2, date(2026, 11, 2), "Booked 6 patients")];
        let g = gap(&log, &HashMap::new(), today).unwrap();
        assert_eq!(g.id, "competency:supporting");
        assert_eq!(g.since, Some(date(2026, 8, 3)));
        assert_eq!(
            g.text,
            "You haven't logged anything about training or supporting colleagues since August. Done any lately?"
        );

        // Snoozed: the next one comes up instead, never two at once.
        let snoozed = HashMap::from([(g.id.clone(), today.checked_add(SNOOZE_DAYS.days()).unwrap())]);
        let next = gap(&log, &snoozed, today).unwrap();
        assert_ne!(next.id, g.id);
        assert!(next.since.is_none(), "then a skill never logged: {next:?}");
        assert!(next.text.starts_with("Nothing in your log shows"));
        // The snooze ends after 30 days.
        assert_eq!(gap(&log, &snoozed, today.checked_add(SNOOZE_DAYS.days()).unwrap()).unwrap().id, g.id);
    }

    #[test]
    fn work_that_did_not_happen_closes_no_gap() {
        let today = date(2026, 11, 4);
        let mut old = entry(1, date(2026, 7, 1), "Ran the team huddle");
        old.reading.competencies = Competency::ALL.to_vec();
        let mut recent = entry(2, date(2026, 11, 2), "Booked 6 patients");
        recent.reading.competencies = Competency::ALL.iter().copied().filter(|c| *c != Competency::Values).collect();
        let mut couldnt = entry(3, date(2026, 11, 3), "Couldn't book the interpreter for Friday");
        assert!(couldnt.reading.negated);
        couldnt.reading.competencies = vec![Competency::Values];
        let g = gap(&[old, recent, couldnt], &HashMap::new(), today).unwrap();
        assert_eq!(g.id, "competency:values", "{g:?}");
        assert_eq!(g.since, Some(date(2026, 7, 1)), "the last time it happened");
    }

    #[test]
    fn the_90_day_window_and_ksf_gaps() {
        let today = date(2026, 11, 4);
        let mut all = entry(1, date(2026, 8, 6), "Trained 2 new starters on the booking system");
        all.reading.competencies = Competency::ALL.to_vec();
        let mut recent = entry(2, date(2026, 8, 7), "Booked 6 patients");
        recent.reading.competencies = Competency::ALL.to_vec();
        // 7 Aug is 89 days before 4 Nov: still inside the window.
        let log = [all.clone(), recent];
        let g = gap(&log, &HashMap::new(), today).unwrap();
        assert_eq!(g.ksf.as_deref(), Some("core2"), "{g:?}");
        assert_eq!(
            g.text,
            "You haven't logged anything about personal and people development (KSF Core 2) since August. Done any lately?"
        );
        // An archived entry is no evidence, and a log of only archived entries has no gaps.
        let mut gone = all;
        gone.archived = true;
        assert_eq!(gap(&[gone], &HashMap::new(), today), None);
        // Last year's month names its year.
        let old = [entry(1, date(2025, 7, 1), "Trained 2 new starters on the booking system")];
        assert!(gap(&old, &HashMap::new(), today).unwrap().text.contains("since July 2025"));
    }
}
