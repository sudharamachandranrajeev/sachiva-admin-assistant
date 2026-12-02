//! Running totals and the week-by-week timeline. Totals are worked out from
//! the entries each time, never stored, so a fix or an undo shows at once.
//!
//! What counts:
//! - archived entries do not;
//! - a clause that did not happen ("couldn't book") does not;
//! - every clause of an entry counts on its own: "Booked 6 and chased 2 POs"
//!   adds 6 to booking and 2 purchase orders to chasing;
//! - a clause with a number adds that number to its (type, unit) amount;
//! - a clause with no number, or only a percentage, counts once as a "time"
//!   for its (type, unit). So "booked 40 slots" and "booked slots 3 times"
//!   both read right.
//!
//! There are no streaks and no missed days: a week with nothing logged is
//! simply not shown.

use std::collections::BTreeMap;

use jiff::ToSpan;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use super::{ActivityType, Competency, Entry, Reading};
use crate::counts;
use crate::model::Span;

/// The spans totals are shown over. Weeks start on Monday, as in [`counts`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Period {
    Week,
    Month,
    Year,
}

impl Period {
    pub const ALL: [Period; 3] = [Period::Week, Period::Month, Period::Year];

    /// The first day of the period that holds `day`.
    pub fn start(self, day: Date) -> Date {
        match self {
            Period::Week => counts::period_start(Span::Week, day),
            Period::Month => counts::period_start(Span::Month, day),
            Period::Year => day.first_of_year(),
        }
    }

    /// The first day of the next period.
    pub fn next(self, start: Date) -> Date {
        match self {
            Period::Week => counts::next_start(Span::Week, start),
            Period::Month => counts::next_start(Span::Month, start),
            Period::Year => start.first_of_year().checked_add(1.year()).unwrap_or(start),
        }
    }

    /// "w/c 2 Nov 2026", "Nov 2026", "2026".
    pub fn label(self, start: Date) -> String {
        match self {
            Period::Week => counts::label(Span::Week, start),
            Period::Month => counts::label(Span::Month, start),
            Period::Year => start.year().to_string(),
        }
    }
}

/// One running total: how much of a unit, and how many times with no number.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tally {
    pub activity: ActivityType,
    /// `None` when no unit was found or given.
    pub unit: Option<String>,
    /// The sum of the numbers given ("40" in "booked 40 slots").
    pub amount: f64,
    /// Clauses that had a number.
    pub counted: u32,
    /// Clauses with no number: each counts once.
    pub times: u32,
}

/// The clauses of an entry that count: the main one and its "more", leaving
/// out the ones that did not happen. Archived entries have none.
pub fn clauses(e: &Entry) -> Vec<&Reading> {
    if e.archived {
        return Vec::new();
    }
    std::iter::once(&e.reading).chain(e.reading.more.iter()).filter(|r| !r.negated).collect()
}

/// Totals per (activity type, unit), largest amount first.
pub fn tally<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> Vec<Tally> {
    let mut by: BTreeMap<(ActivityType, String), Tally> = BTreeMap::new();
    for e in entries {
        for r in clauses(e) {
            let unit = r.unit.as_deref().map(str::trim).filter(|u| !u.is_empty());
            let key = (r.activity, unit.unwrap_or_default().to_lowercase());
            let t = by.entry(key).or_insert_with(|| Tally {
                activity: r.activity,
                unit: unit.map(str::to_owned),
                amount: 0.0,
                counted: 0,
                times: 0,
            });
            // A percentage is a rate, not an amount: adding them up means nothing.
            match r.quantity.filter(|q| q.is_finite() && *q >= 0.0 && unit != Some("%")) {
                Some(q) => {
                    t.amount += q;
                    t.counted += 1;
                }
                None => t.times += 1,
            }
        }
    }
    let mut out: Vec<Tally> = by.into_values().collect();
    out.sort_by(|a, b| b.amount.total_cmp(&a.amount).then(b.times.cmp(&a.times)).then(a.activity.cmp(&b.activity)));
    out
}

/// Totals for the period that holds `today`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub period: Period,
    pub start: Date,
    /// The last day of the period.
    pub end: Date,
    pub label: String,
    /// Entries that added something.
    pub entries: u32,
    pub tallies: Vec<Tally>,
}

pub fn totals(entries: &[Entry], period: Period, today: Date) -> Totals {
    let start = period.start(today);
    let next = period.next(start);
    let inside: Vec<&Entry> =
        entries.iter().filter(|e| e.day >= start && e.day < next && !clauses(e).is_empty()).collect();
    Totals {
        period,
        start,
        end: next.yesterday().unwrap_or(next),
        label: period.label(start),
        entries: inside.len() as u32,
        tallies: tally(inside),
    }
}

/// One ISO week of the timeline.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Week {
    /// The ISO week-numbering year: 28 Dec 2026 to 3 Jan 2027 is week 53 of 2026.
    pub year: i16,
    pub week: i8,
    /// Monday.
    pub start: Date,
    /// Sunday.
    pub end: Date,
    /// "Week 53, 2026".
    pub label: String,
    /// "28 Dec to 3 Jan 2027".
    pub dates: String,
    /// Newest day first.
    pub entries: Vec<Entry>,
    pub tallies: Vec<Tally>,
}

/// Group entries by ISO week, newest week first. Entries keep the order given
/// within a week; pass them newest first.
pub fn timeline(entries: Vec<Entry>) -> Vec<Week> {
    let mut weeks: BTreeMap<Date, Vec<Entry>> = BTreeMap::new();
    for e in entries {
        weeks.entry(Period::Week.start(e.day)).or_default().push(e);
    }
    weeks
        .into_iter()
        .rev()
        .map(|(start, entries)| {
            let iso = start.iso_week_date();
            let end = start.checked_add(6.days()).unwrap_or(start);
            let dates = if start.year() == end.year() {
                format!("{} to {}", start.strftime("%-d %b"), end.strftime("%-d %b %Y"))
            } else {
                format!("{} to {}", start.strftime("%-d %b %Y"), end.strftime("%-d %b %Y"))
            };
            Week {
                year: iso.year(),
                week: iso.week(),
                start,
                end,
                label: format!("Week {}, {}", iso.week(), iso.year()),
                dates,
                tallies: tally(&entries),
                entries,
            }
        })
        .collect()
}

/// What to show on the Work log page. Empty fields do not filter.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Filter {
    /// Words to find in the entry text.
    pub text: String,
    pub activity: Option<ActivityType>,
    pub competency: Option<Competency>,
    pub ksf: Option<String>,
    /// "2026-11".
    pub month: Option<String>,
    /// Show archived entries too.
    pub archived: bool,
}

impl Filter {
    /// The month as (year, month), or an error for the user.
    pub fn month(&self) -> Result<Option<(i16, i8)>, String> {
        let Some(m) = self.month.as_deref().map(str::trim).filter(|m| !m.is_empty()) else { return Ok(None) };
        let bad = || format!("{m} is not a month. Pick one from the list.");
        let (y, mo) = m.split_once('-').ok_or_else(bad)?;
        let (y, mo): (i16, i8) = (y.parse().map_err(|_| bad())?, mo.parse().map_err(|_| bad())?);
        if !(1..=12).contains(&mo) || !(1900..=9999).contains(&y) {
            return Err(bad());
        }
        Ok(Some((y, mo)))
    }

    /// Whether `e` passes every filter but the text, which the store checks.
    /// A type, skill or KSF filter looks at every clause of the entry, even
    /// one that did not happen, so the list can still show "couldn't book".
    pub fn keeps(&self, e: &Entry, month: Option<(i16, i8)>) -> bool {
        if e.archived && !self.archived {
            return false;
        }
        if month.is_some_and(|(y, m)| e.day.year() != y || e.day.month() != m) {
            return false;
        }
        let all: Vec<&Reading> = std::iter::once(&e.reading).chain(e.reading.more.iter()).collect();
        self.matches(&all)
    }

    /// Whether `e` is evidence for this filter: like [`Filter::keeps`], but
    /// only the clauses that happened count, and an archived entry never
    /// does. "Couldn't book the interpreter" is no evidence of booking. Gaps,
    /// "Talk about this", STAR stories and the appraisal pack use this.
    pub fn evidences(&self, e: &Entry, month: Option<(i16, i8)>) -> bool {
        if month.is_some_and(|(y, m)| e.day.year() != y || e.day.month() != m) {
            return false;
        }
        let done = clauses(e);
        !done.is_empty() && self.matches(&done)
    }

    pub(crate) fn matches(&self, clauses: &[&Reading]) -> bool {
        self.activity.is_none_or(|a| clauses.iter().any(|r| r.activity == a))
            && self.competency.is_none_or(|c| clauses.iter().any(|r| r.competencies.contains(&c)))
            && self.ksf.as_deref().is_none_or(|k| clauses.iter().any(|r| r.ksf.iter().any(|x| x == k)))
    }

    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
            && self.activity.is_none()
            && self.competency.is_none()
            && self.ksf.is_none()
            && self.month.as_deref().is_none_or(|m| m.trim().is_empty())
    }
}

/// The search words as an FTS5 query: each word must appear, and may be the
/// start of a longer word ("book" finds "booked"). Words are quoted, so no
/// FTS5 syntax can be typed in. `None` when there are no words.
pub fn fts_query(text: &str) -> Option<String> {
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(12)
        .map(|w| format!("\"{w}\"*"))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use jiff::Timestamp;
    use jiff::civil::date;

    use super::*;
    use crate::worklog::read;

    fn entry(day: Date, text: &str) -> Entry {
        let at: Timestamp = "2026-11-04T09:00:00Z".parse().unwrap();
        Entry {
            id: format!("{day}-{text}"),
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

    fn find<'a>(t: &'a [Tally], a: ActivityType, unit: Option<&str>) -> &'a Tally {
        t.iter()
            .find(|x| x.activity == a && x.unit.as_deref() == unit)
            .unwrap_or_else(|| panic!("{a:?} {unit:?} in {t:#?}"))
    }

    #[test]
    fn amounts_and_times_are_kept_apart() {
        let d = date(2026, 11, 4);
        let entries = [
            entry(d, "Booked 40 patients"),
            entry(d, "Booked 2 patients"),
            entry(d, "Booked patients"),
            entry(d, "Booked patients into clinic"),
            entry(d, "Booked patients for the ENT list"),
        ];
        let t = tally(&entries);
        let p = find(&t, ActivityType::Booking, Some("patients"));
        assert_eq!((p.amount, p.counted, p.times), (42.0, 2, 3));
    }

    #[test]
    fn not_done_and_archived_do_not_count() {
        let d = date(2026, 11, 4);
        let mut archived = entry(d, "Chased 9 POs");
        archived.archived = true;
        let entries = [entry(d, "Couldn't book 3 patients"), archived, entry(d, "Chased 2 POs")];
        let t = tally(&entries);
        assert_eq!(t.len(), 1, "{t:#?}");
        assert_eq!(find(&t, ActivityType::Chasing, Some("purchase orders")).amount, 2.0);
        // Only the clause that did not happen is left out.
        let t = tally(&[entry(d, "Couldn't book 3 patients but chased 2 POs")]);
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].activity, ActivityType::Chasing);
    }

    #[test]
    fn every_clause_counts_on_its_own() {
        let d = date(2026, 11, 4);
        let t = tally(&[entry(d, "Booked 6 and chased 2 POs"), entry(d, "Filled 4 and booked 6 cancellation slots")]);
        assert_eq!(find(&t, ActivityType::Booking, None).amount, 6.0, "no unit, still counted");
        assert_eq!(find(&t, ActivityType::Chasing, Some("purchase orders")).amount, 2.0);
        let slots = find(&t, ActivityType::CancellationSlots, Some("cancellation slots"));
        assert_eq!((slots.amount, slots.counted), (10.0, 2), "both clauses, one unit");
    }

    #[test]
    fn percentages_count_as_times_and_money_adds_up() {
        let d = date(2026, 11, 4);
        let t = tally(&[
            entry(d, "Reduced DNAs by 15% across the clinic"),
            entry(d, "Reduced DNAs by 20% in ENT"),
            entry(d, "Ordered £350 of printer toner"),
            entry(d, "Ordered £150 of gloves"),
        ]);
        let pct = find(&t, ActivityType::Improvement, Some("%"));
        assert_eq!((pct.amount, pct.times), (0.0, 2));
        assert_eq!(find(&t, ActivityType::Procurement, Some("£")).amount, 500.0);
        assert_eq!(t[0].unit.as_deref(), Some("£"), "largest amount first");
    }

    #[test]
    fn units_match_whatever_the_case() {
        let d = date(2026, 11, 4);
        let mut a = entry(d, "Typed 20 letters");
        a.reading.unit = Some("Letters".into());
        let t = tally(&[a, entry(d, "Typed 5 letters")]);
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].amount, 25.0);
    }

    #[test]
    fn periods_and_their_edges() {
        // 2026-11-04 is a Wednesday; 1 Jan 2027 is a Friday.
        assert_eq!(Period::Week.start(date(2026, 11, 4)), date(2026, 11, 2));
        assert_eq!(Period::Week.start(date(2027, 1, 1)), date(2026, 12, 28));
        assert_eq!(Period::Month.next(date(2026, 12, 1)), date(2027, 1, 1));
        assert_eq!(Period::Year.start(date(2026, 11, 4)), date(2026, 1, 1));
        assert_eq!(Period::Year.next(date(2026, 1, 1)), date(2027, 1, 1));
        assert_eq!(Period::Year.label(date(2026, 1, 1)), "2026");
        assert_eq!(Period::Month.label(date(2026, 11, 1)), "Nov 2026");

        let entries = [
            entry(date(2026, 12, 27), "Booked 1 patient"),  // Sunday, the week before
            entry(date(2026, 12, 28), "Booked 2 patients"), // Monday
            entry(date(2026, 12, 31), "Booked 4 patients"), // last day of the year
            entry(date(2027, 1, 1), "Booked 8 patients"),   // first day of the next
        ];
        let amount = |t: &Totals| t.tallies.first().map(|x| x.amount);
        let week = totals(&entries, Period::Week, date(2027, 1, 1));
        assert_eq!((week.start, week.end, amount(&week)), (date(2026, 12, 28), date(2027, 1, 3), Some(14.0)));
        let month = totals(&entries, Period::Month, date(2026, 12, 31));
        assert_eq!((month.end, amount(&month), month.entries), (date(2026, 12, 31), Some(7.0), 3));
        assert_eq!(amount(&totals(&entries, Period::Month, date(2027, 1, 1))), Some(8.0));
        assert_eq!(amount(&totals(&entries, Period::Year, date(2026, 6, 1))), Some(7.0));
        let year = totals(&entries, Period::Year, date(2027, 1, 1));
        assert_eq!((year.label.as_str(), amount(&year)), ("2027", Some(8.0)));
        assert!(totals(&entries, Period::Week, date(2027, 2, 1)).tallies.is_empty());
    }

    #[test]
    fn timeline_groups_by_iso_week_newest_first() {
        let mut entries = vec![
            entry(date(2027, 1, 3), "Booked 8 patients"),  // Sunday of week 53, 2026
            entry(date(2026, 12, 28), "Chased 2 POs"),     // Monday of week 53
            entry(date(2026, 12, 27), "Booked 1 patient"), // week 52
            entry(date(2026, 11, 4), "Couldn't book 3 patients"),
        ];
        entries.sort_by_key(|e| std::cmp::Reverse(e.day));
        let weeks = timeline(entries);
        assert_eq!(weeks.len(), 3);
        assert_eq!((weeks[0].year, weeks[0].week, weeks[0].label.as_str()), (2026, 53, "Week 53, 2026"));
        assert_eq!(weeks[0].dates, "28 Dec 2026 to 3 Jan 2027");
        assert_eq!(weeks[0].entries.len(), 2);
        assert_eq!(weeks[0].entries[0].day, date(2027, 1, 3), "newest day first");
        assert_eq!(weeks[0].tallies.len(), 2);
        assert_eq!((weeks[1].week, weeks[1].dates.as_str()), (52, "21 Dec to 27 Dec 2026"));
        assert!(weeks[2].tallies.is_empty(), "a week of only not-done work has no totals");
        assert_eq!(weeks[2].entries.len(), 1, "but its entry still shows");
        // 4 Jan 2027 starts week 1 of 2027.
        let w = timeline(vec![entry(date(2027, 1, 4), "Booked 1 patient")]);
        assert_eq!((w[0].year, w[0].week), (2027, 1));
    }

    #[test]
    fn filters_look_at_every_clause() {
        let d = date(2026, 11, 4);
        let e = entry(d, "Booked 6 patients and chased 2 POs");
        let f = |over: Filter| over.keeps(&e, over.month().unwrap());
        assert!(f(Filter::default()));
        assert!(f(Filter { activity: Some(ActivityType::Chasing), ..Filter::default() }));
        assert!(!f(Filter { activity: Some(ActivityType::Procurement), ..Filter::default() }));
        assert!(f(Filter { competency: Some(Competency::Communication), ..Filter::default() }), "from the chase");
        assert!(f(Filter { ksf: Some("ik1".into()), ..Filter::default() }));
        assert!(!f(Filter { ksf: Some("hwb7".into()), ..Filter::default() }));
        assert!(f(Filter { month: Some("2026-11".into()), ..Filter::default() }));
        assert!(!f(Filter { month: Some("2026-10".into()), ..Filter::default() }));
        let mut gone = e.clone();
        gone.archived = true;
        assert!(!Filter::default().keeps(&gone, None));
        assert!(Filter { archived: true, ..Filter::default() }.keeps(&gone, None));
        for bad in ["2026", "2026-13", "x-01", "26-1"] {
            assert!(Filter { month: Some(bad.into()), ..Filter::default() }.month().is_err(), "{bad}");
        }
        assert!(Filter { month: Some(" ".into()), ..Filter::default() }.is_empty());
    }

    #[test]
    fn evidence_skips_what_did_not_happen_but_the_list_still_shows_it() {
        let d = date(2026, 11, 4);
        let e = entry(d, "Couldn't book 3 patients but chased 2 POs");
        assert!(e.reading.negated && !e.reading.more[0].negated);
        let booking = Filter { activity: Some(ActivityType::Booking), ..Filter::default() };
        let chasing = Filter { activity: Some(ActivityType::Chasing), ..Filter::default() };
        assert!(booking.keeps(&e, None), "the list still finds it");
        assert!(!booking.evidences(&e, None), "but it is no evidence of booking");
        assert!(chasing.evidences(&e, None), "the chase happened");
        let service = Filter { competency: Some(Competency::Service), ..Filter::default() };
        assert!(service.keeps(&e, None) && !service.evidences(&e, None), "service came only from the booking");

        let none = entry(d, "Couldn't book the interpreter for Friday");
        assert!(Filter::default().keeps(&none, None));
        assert!(!Filter::default().evidences(&none, None), "nothing happened at all");

        let mut gone = entry(d, "Chased 2 POs");
        gone.archived = true;
        let all = Filter { archived: true, ..Filter::default() };
        assert!(all.keeps(&gone, None) && !all.evidences(&gone, None), "archived is never evidence");
        assert!(!chasing.evidences(&entry(d, "Chased 2 POs"), Some((2026, 10))), "month still applies");
    }

    #[test]
    fn search_words_become_a_safe_query() {
        assert_eq!(fts_query("booked slots").as_deref(), Some("\"booked\"* \"slots\"*"));
        assert_eq!(fts_query("\"ENT\" OR NEAR(x)").as_deref(), Some("\"ENT\"* \"OR\"* \"NEAR\"* \"x\"*"));
        assert_eq!(fts_query("  -*:  "), None);
        assert_eq!(fts_query(&"word ".repeat(40)).unwrap().matches('*').count(), 12);
    }
}
