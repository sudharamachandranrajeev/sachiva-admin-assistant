//! Work-log entries and the corrections learned from them. They share the
//! store's transaction and undo history: undoing a correction also takes
//! back what it taught.

use std::collections::{HashMap, HashSet};

use jiff::civil::Date;
use serde::Deserialize;

use super::records;
use super::*;
use crate::worklog::achievements::{self, Achievements, Milestone};
use crate::worklog::harvest::{self, Known};
use crate::worklog::totals::{self, Filter, Period, Totals, Week};
use crate::worklog::{self, Entry, Field, Learned, MAX_QUANTITY, MAX_TEXT, Offer, Reading};

/// An "Add to log?" item the user hid. It is never offered again.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Dismissed {
    id: String,
    offer: String,
    at: Timestamp,
    /// Fields written by a newer Sachiva, kept so saving here does not drop them.
    #[serde(flatten)]
    extra: crate::model::Extra,
}

/// Items already in an entry (archived ones too) or hidden.
fn used_items(conn: &Connection) -> Result<HashSet<String>> {
    let entries: Vec<Entry> = records::all(conn, "work_log")?;
    let mut used: HashSet<String> = entries.into_iter().filter_map(|e| e.source).flat_map(|s| s.items).collect();
    let mut st = conn.prepare("SELECT id FROM work_log_dismissed")?;
    for id in st.query_map([], |r| r.get::<_, String>(0))? {
        used.insert(id?);
    }
    Ok(used)
}

/// Every word of `query` appears in `text`, ignoring case: the search used
/// when full-text search is not there.
fn plain_match(text: &str, query: &str) -> bool {
    let text = text.to_lowercase();
    query.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).all(|w| text.contains(&w.to_lowercase()))
}

fn clean_text(text: &str) -> Result<String> {
    let text = text.trim();
    if text.is_empty() {
        return Err(Error::Invalid("Write what you finished first.".into()));
    }
    if text.chars().count() > MAX_TEXT {
        return Err(Error::Invalid(format!("Keep an entry under {MAX_TEXT} characters.")));
    }
    if text.chars().any(|c| c.is_control() && c != '\n') {
        return Err(Error::Invalid("The entry has characters that cannot be saved.".into()));
    }
    Ok(text.to_owned())
}

/// A gap suggestion the user dismissed, hidden until `until`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Snoozed {
    id: String,
    until: Date,
    at: Timestamp,
    /// Fields written by a newer Sachiva, kept so saving here does not drop them.
    #[serde(flatten)]
    extra: crate::model::Extra,
}

fn snoozed_map(conn: &Connection) -> Result<HashMap<String, Date>> {
    Ok(records::all::<Snoozed>(conn, "work_log_snoozed")?.into_iter().map(|s| (s.id, s.until)).collect())
}

/// Save every milestone the log has now reached and that is not saved yet,
/// in the same undo group as the change that reached it, under the same
/// label. So undoing that change takes back what it unlocked, and nothing
/// else ever does: archiving or editing an entry later leaves its
/// milestones in place.
fn unlock(tx: &rusqlite::Transaction, group: i64, label: &str, now: Timestamp) -> Result<()> {
    let entries: Vec<Entry> = records::all(tx, "work_log")?;
    let saved: HashSet<String> =
        records::all::<Milestone>(tx, "work_log_milestone")?.into_iter().map(|m| m.id).collect();
    for m in achievements::reached(&entries, now).into_iter().filter(|m| !saved.contains(&m.id)) {
        records::put(tx, group, "work_log_milestone", &m.id, &m, label, now)?;
    }
    Ok(())
}

fn learned_map(conn: &Connection) -> Result<HashMap<String, Learned>> {
    Ok(records::all::<Learned>(conn, "work_log_learning")?.into_iter().map(|l| (l.key.clone(), l)).collect())
}

fn local_day(at: Timestamp, tz: &TimeZone) -> Date {
    at.to_zoned(tz.clone()).date()
}

/// The day an entry is about: the user's choice, else the day its words
/// name, else the day it was logged. Never later than that day.
fn entry_day(reading: &Reading, logged: Date) -> Date {
    reading.day.filter(|d| *d <= logged).unwrap_or(logged)
}

fn check_number(v: Option<f64>, what: &str) -> Result<()> {
    match v {
        Some(x) if !x.is_finite() || !(0.0..=MAX_QUANTITY).contains(&x) => {
            Err(Error::Invalid(format!("The {what} must be between 0 and a billion.")))
        }
        _ => Ok(()),
    }
}

/// What the user changed between `old` and `new`, applied to a copy of `old`.
fn corrections(old: &Entry, new: &Entry) -> Result<(Reading, Vec<Field>)> {
    let (o, n) = (&old.reading, &new.reading);
    let mut r = o.clone();
    let mut changed = Vec::new();
    if n.activity != o.activity {
        r.activity = n.activity;
        changed.push(Field::Activity);
    }
    if n.quantity != o.quantity || n.quantity_to != o.quantity_to {
        check_number(n.quantity, "number done")?;
        check_number(n.quantity_to, "top of the range")?;
        if n.quantity.is_none() && n.quantity_to.is_some()
            || n.quantity_to.zip(n.quantity).is_some_and(|(to, q)| to <= q)
        {
            return Err(Error::Invalid("The top of the range must be more than the number done.".into()));
        }
        r.quantity = n.quantity;
        r.quantity_to = n.quantity_to;
        changed.push(Field::Quantity);
    }
    if n.of_total != o.of_total {
        check_number(n.of_total, "total")?;
        r.of_total = n.of_total.filter(|t| *t > 0.0);
        changed.push(Field::OfTotal);
    }
    if r.of_total.zip(r.quantity).is_some_and(|(t, q)| q > t) {
        return Err(Error::Invalid("The number done cannot be more than the total.".into()));
    }
    let unit = n.unit.as_deref().map(str::trim).filter(|u| !u.is_empty()).map(str::to_owned);
    if unit != o.unit {
        if unit.as_ref().is_some_and(|u| u.chars().count() > crate::model::MAX_NAME) {
            return Err(Error::Invalid(format!("Keep the unit under {} characters.", crate::model::MAX_NAME)));
        }
        r.unit = unit;
        changed.push(Field::Unit);
    }
    let mut competencies = n.competencies.clone();
    competencies.sort();
    competencies.dedup();
    if competencies != o.competencies {
        r.competencies = competencies;
        changed.push(Field::Competencies);
    }
    let mut ksf = n.ksf.clone();
    if let Some(bad) = ksf.iter().find(|k| !worklog::valid_ksf(k)) {
        return Err(Error::Invalid(format!("{bad} is not a KSF dimension.")));
    }
    worklog::sort_ksf(&mut ksf);
    if ksf != o.ksf {
        r.ksf = ksf;
        changed.push(Field::Ksf);
    }
    if new.day != old.day {
        changed.push(Field::Day);
    }
    Ok((r, changed))
}

impl Store {
    /// Every entry, newest day first, archived ones included.
    pub fn work_log(&self) -> Result<Vec<Entry>> {
        let mut all: Vec<Entry> = records::all(&self.conn, "work_log")?;
        all.sort_by(|a, b| b.day.cmp(&a.day).then(b.created_at.cmp(&a.created_at)).then(b.id.cmp(&a.id)));
        Ok(all)
    }

    /// The corrections Sachiva has learned, for tests and later steps.
    pub fn work_log_learning(&self) -> Result<Vec<Learned>> {
        records::all(&self.conn, "work_log_learning")
    }

    /// Save a new entry. `text` must already have passed the checker
    /// ([`worklog::screen`]). Reading it can never stop the save.
    pub fn log_done(&mut self, text: &str, tz: &TimeZone, now: Timestamp) -> Result<Entry> {
        let text = clean_text(text)?;
        let today = local_day(now, tz);
        self.change(|tx, group| {
            let reading = worklog::reread(&text, today, &learned_map(tx)?, None);
            let entry = Entry {
                id: uuid::Uuid::now_v7().to_string(),
                day: entry_day(&reading, today),
                text,
                reading,
                user_fixed: Vec::new(),
                archived: false,
                source: None,
                created_at: now,
                updated_at: now,
                revision: 1,
                extra: Default::default(),
            };
            records::put(tx, group, "work_log", &entry.id, &entry, "log done", now)?;
            unlock(tx, group, "log done", now)?;
            Ok(entry)
        })
    }

    /// Change an entry's words. It is read again; the parts the user
    /// corrected stay as they were.
    pub fn edit_work_log_text(
        &mut self,
        id: &str,
        revision: u32,
        text: &str,
        tz: &TimeZone,
        now: Timestamp,
    ) -> Result<Entry> {
        let text = clean_text(text)?;
        self.change(|tx, group| {
            let mut entry: Entry = records::load(tx, "work_log", id)?;
            if entry.revision != revision {
                return records::stale();
            }
            if entry.text == text {
                return Ok(entry);
            }
            let logged = local_day(entry.created_at, tz);
            entry.reading =
                worklog::reread(&text, logged, &learned_map(tx)?, Some((&entry.reading, entry.user_fixed.as_slice())));
            if !entry.user_fixed.contains(&Field::Day) {
                entry.day = entry_day(&entry.reading, logged);
            }
            entry.text = text;
            entry.revision += 1;
            entry.updated_at = now;
            records::put(tx, group, "work_log", id, &entry, "edit work log entry", now)?;
            unlock(tx, group, "edit work log entry", now)?;
            Ok(entry)
        })
    }

    /// Save the user's corrections to an entry's reading (type, quantity,
    /// unit, competencies, KSF, day). Corrections to the type, unit,
    /// competencies and KSF are remembered for later entries with the same
    /// verb and unit. The text changes only through [`Self::edit_work_log_text`].
    pub fn fix_work_log(&mut self, new: &Entry, tz: &TimeZone, now: Timestamp) -> Result<Entry> {
        let today = local_day(now, tz);
        if new.day > today {
            return Err(Error::Invalid("The day must be today or earlier.".into()));
        }
        self.change(|tx, group| {
            let mut entry: Entry = records::load(tx, "work_log", &new.id)?;
            if entry.revision != new.revision {
                return records::stale();
            }
            if entry.text != new.text {
                return Err(Error::Invalid("Use Edit text to change the words.".into()));
            }
            let (fixed, changed) = corrections(&entry, new)?;
            if changed.is_empty() {
                return Ok(entry);
            }
            let key = entry.reading.key.clone();
            let teach: Vec<Field> = changed
                .iter()
                .copied()
                .filter(|f| matches!(f, Field::Activity | Field::Unit | Field::Competencies | Field::Ksf))
                .collect();
            let mut learned = learned_map(tx)?;
            if !teach.is_empty() && key != "|" && !key.is_empty() {
                let mut rule =
                    learned.get(&key).cloned().unwrap_or_else(|| Learned { key: key.clone(), ..Learned::default() });
                for f in &teach {
                    match f {
                        Field::Activity => rule.activity = Some(fixed.activity),
                        Field::Unit => rule.unit = Some(fixed.unit.clone().unwrap_or_default()),
                        Field::Competencies => rule.competencies = Some(fixed.competencies.clone()),
                        Field::Ksf => rule.ksf = Some(fixed.ksf.clone()),
                        _ => {}
                    }
                }
                rule.examples += 1;
                records::put(tx, group, "work_log_learning", &key, &rule, "correct work log entry", now)?;
                learned.insert(key, rule);
            }
            for f in changed {
                if !entry.user_fixed.contains(&f) {
                    entry.user_fixed.push(f);
                }
            }
            entry.user_fixed.sort();
            // Read again so a new type brings its own competencies and KSF,
            // unless the user set those too.
            let logged = local_day(entry.created_at, tz);
            entry.reading = worklog::reread(&entry.text, logged, &learned, Some((&fixed, entry.user_fixed.as_slice())));
            if entry.user_fixed.contains(&Field::Day) {
                entry.day = new.day;
            }
            entry.revision += 1;
            entry.updated_at = now;
            records::put(tx, group, "work_log", &entry.id, &entry, "correct work log entry", now)?;
            unlock(tx, group, "correct work log entry", now)?;
            Ok(entry)
        })
    }

    /// Entries that pass `filter`, newest day first. Words are found with
    /// SQLite full-text search ("book" finds "booked" and "booking").
    pub fn search_work_log(&self, filter: &Filter) -> Result<Vec<Entry>> {
        let month = filter.month().map_err(Error::Invalid)?;
        if let Some(k) = filter.ksf.as_deref().filter(|k| !worklog::valid_ksf(k)) {
            return Err(Error::Invalid(format!("{k} is not a KSF dimension.")));
        }
        let mut all = self.work_log()?;
        if let Some(q) = totals::fts_query(&filter.text) {
            match self.fts_ids(&q) {
                Ok(ids) => all.retain(|e| ids.contains(&e.id)),
                // Full-text search missing or broken: fall back to plain matching.
                Err(_) => all.retain(|e| plain_match(&e.text, &filter.text)),
            }
        }
        all.retain(|e| filter.keeps(e, month));
        Ok(all)
    }

    fn fts_ids(&self, query: &str) -> Result<HashSet<String>> {
        let mut st = self.conn.prepare("SELECT id FROM work_log_fts WHERE work_log_fts MATCH ?")?;
        let ids = st.query_map([query], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(ids)
    }

    /// The entries that pass `filter`, by ISO week, newest first.
    pub fn work_log_timeline(&self, filter: &Filter) -> Result<Vec<Week>> {
        Ok(totals::timeline(self.search_work_log(filter)?))
    }

    /// Totals for this week, this month and this year.
    pub fn work_log_totals(&self, tz: &TimeZone, now: Timestamp) -> Result<Vec<Totals>> {
        let entries = self.work_log()?;
        let today = local_day(now, tz);
        Ok(Period::ALL.iter().map(|p| totals::totals(&entries, *p, today)).collect())
    }

    /// "Add to log?" suggestions: finished work not yet in the log or hidden.
    pub fn work_log_offers(&self, tz: &TimeZone, now: Timestamp) -> Result<Vec<Offer>> {
        let (tasks, slots, lists, focus) =
            (self.tasks()?, self.clinic_slots()?, self.waitlists()?, self.focus_sessions()?);
        let known = Known { tasks: &tasks, slots: &slots, lists: &lists, focus: &focus };
        Ok(harvest::offers(known, &used_items(&self.conn)?, &learned_map(&self.conn)?, tz, now))
    }

    fn offer(&self, id: &str, tz: &TimeZone, now: Timestamp) -> Result<Offer> {
        self.work_log_offers(tz, now)?
            .into_iter()
            .find(|o| o.id == id)
            .ok_or_else(|| Error::Invalid("This suggestion is no longer there.".into()))
    }

    /// Add a suggestion to the log as a new entry, on the day the work was
    /// finished. `text` is the suggestion's words after the checker
    /// ([`worklog::screen`]); it is read like any entry.
    pub fn add_work_log_offer(&mut self, id: &str, text: &str, tz: &TimeZone, now: Timestamp) -> Result<Entry> {
        let offer = self.offer(id, tz, now)?;
        let text = clean_text(text)?;
        let today = local_day(now, tz);
        self.change(|tx, group| {
            let day = offer.day.min(today);
            let entry = Entry {
                id: uuid::Uuid::now_v7().to_string(),
                day,
                reading: worklog::reread(&text, day, &learned_map(tx)?, None),
                text,
                // The day comes from the work itself, so a later edit keeps it.
                user_fixed: vec![Field::Day],
                archived: false,
                source: Some(offer.source()),
                created_at: now,
                updated_at: now,
                revision: 1,
                extra: Default::default(),
            };
            records::put(tx, group, "work_log", &entry.id, &entry, "add suggestion to log", now)?;
            unlock(tx, group, "add suggestion to log", now)?;
            Ok(entry)
        })
    }

    /// Hide a suggestion for good. Undo brings it back.
    pub fn dismiss_work_log_offer(&mut self, id: &str, tz: &TimeZone, now: Timestamp) -> Result<()> {
        let offer = self.offer(id, tz, now)?;
        self.change(|tx, group| {
            for item in &offer.items {
                let d = Dismissed { id: item.clone(), offer: offer.id.clone(), at: now, extra: Default::default() };
                records::put(tx, group, "work_log_dismissed", item, &d, "hide log suggestion", now)?;
            }
            Ok(())
        })
    }

    /// Milestones reached, newest first; the nearest ones still to come; and
    /// at most one gap suggestion.
    pub fn work_log_achievements(&self, tz: &TimeZone, now: Timestamp) -> Result<Achievements> {
        let entries = self.work_log()?;
        let mut unlocked: Vec<Milestone> = records::all(&self.conn, "work_log_milestone")?;
        unlocked.sort_by(|a, b| {
            b.unlocked_at
                .cmp(&a.unlocked_at)
                .then(b.day.cmp(&a.day))
                .then(b.entry_id.cmp(&a.entry_id))
                .then_with(|| achievements::by_id(a, b))
        });
        let saved: HashSet<String> = unlocked.iter().map(|m| m.id.clone()).collect();
        Ok(Achievements {
            next_up: achievements::next_up(&entries, &saved),
            gap: achievements::gap(&entries, &snoozed_map(&self.conn)?, local_day(now, tz)),
            unlocked,
        })
    }

    /// Hide a gap suggestion for 30 days. Undo brings it back.
    pub fn snooze_work_log_gap(&mut self, id: &str, tz: &TimeZone, now: Timestamp) -> Result<()> {
        let today = local_day(now, tz);
        let current = achievements::gap(&self.work_log()?, &snoozed_map(&self.conn)?, today);
        if current.is_none_or(|g| g.id != id) {
            return Err(Error::Invalid("This suggestion is no longer there.".into()));
        }
        let until = today
            .checked_add(jiff::ToSpan::days(achievements::SNOOZE_DAYS))
            .map_err(|_| Error::Invalid("That date is out of range.".into()))?;
        self.change(|tx, group| {
            let s = Snoozed { id: id.to_owned(), until, at: now, extra: Default::default() };
            records::put(tx, group, "work_log_snoozed", id, &s, "dismiss log suggestion", now)
        })
    }

    /// Archive or bring back an entry. Entries are never deleted.
    pub fn archive_work_log(&mut self, id: &str, revision: u32, archived: bool, now: Timestamp) -> Result<Entry> {
        self.change(|tx, group| {
            let mut entry: Entry = records::load(tx, "work_log", id)?;
            if entry.revision != revision {
                return records::stale();
            }
            entry.archived = archived;
            entry.revision += 1;
            entry.updated_at = now;
            let label = if archived { "archive work log entry" } else { "bring back work log entry" };
            records::put(tx, group, "work_log", id, &entry, label, now)?;
            // Bringing an entry back can reach something; archiving never
            // takes anything away.
            if !archived {
                unlock(tx, group, label, now)?;
            }
            Ok(entry)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worklog::{ActivityType, Competency};

    fn at(s: &str) -> Timestamp {
        s.parse().unwrap()
    }
    fn now() -> Timestamp {
        at("2026-11-04T09:00:00Z")
    }
    const UTC: TimeZone = TimeZone::UTC;

    #[test]
    fn logging_reads_the_entry_and_undo_removes_it() {
        let mut s = Store::memory().unwrap();
        let e = s.log_done("  Filled 14 of 16 ENT cancellation slots, so no RTT breaches  ", &UTC, now()).unwrap();
        assert_eq!(e.text, "Filled 14 of 16 ENT cancellation slots, so no RTT breaches");
        assert_eq!(e.reading.activity, ActivityType::CancellationSlots);
        assert_eq!((e.reading.quantity, e.reading.of_total), (Some(14.0), Some(16.0)));
        assert_eq!(e.day, "2026-11-04".parse().unwrap());
        assert_eq!(e.revision, 1);
        assert_eq!(s.work_log().unwrap(), vec![e]);
        assert_eq!(s.undo().unwrap().unwrap().label, "log done");
        assert!(s.work_log().unwrap().is_empty());
        assert!(matches!(s.log_done("   ", &UTC, now()), Err(Error::Invalid(_))));
        assert!(matches!(s.log_done(&"x".repeat(MAX_TEXT + 1), &UTC, now()), Err(Error::Invalid(_))));
    }

    #[test]
    fn time_words_set_the_day_but_never_a_future_one() {
        let mut s = Store::memory().unwrap();
        let e = s.log_done("Chased 3 POs yesterday", &UTC, now()).unwrap();
        assert_eq!(e.day, "2026-11-03".parse().unwrap());
        let newest = s.log_done("Booked 2 patients", &UTC, now()).unwrap();
        assert_eq!(s.work_log().unwrap()[0].id, newest.id, "newest day first");
    }

    #[test]
    fn editing_text_rereads_but_keeps_corrections() {
        let mut s = Store::memory().unwrap();
        let e = s.log_done("Booked 6 patients", &UTC, now()).unwrap();
        let mut fix = e.clone();
        fix.reading.quantity = Some(7.0);
        let fixed = s.fix_work_log(&fix, &UTC, now()).unwrap();
        assert_eq!(fixed.user_fixed, vec![Field::Quantity]);
        let edited = s.edit_work_log_text(&e.id, fixed.revision, "Booked 6 patients into clinic", &UTC, now()).unwrap();
        assert_eq!(edited.reading.quantity, Some(7.0), "the user's number survives a re-read");
        assert_eq!(edited.text, "Booked 6 patients into clinic");
        assert_eq!(edited.revision, 3);
        assert!(s.edit_work_log_text(&e.id, fixed.revision, "Booked 8", &UTC, now()).is_err(), "stale revision");
        s.undo().unwrap();
        assert_eq!(s.work_log().unwrap()[0].text, "Booked 6 patients");
    }

    #[test]
    fn revision_clash_is_refused() {
        let mut s = Store::memory().unwrap();
        let e = s.log_done("Typed 20 clinic letters", &UTC, now()).unwrap();
        s.archive_work_log(&e.id, e.revision, true, now()).unwrap();
        let mut stale = e.clone();
        stale.reading.quantity = Some(21.0);
        assert!(matches!(s.fix_work_log(&stale, &UTC, now()), Err(Error::Invalid(m)) if m.contains("changed")));
        assert!(s.archive_work_log(&e.id, e.revision, false, now()).is_err());
        let mut text = s.work_log().unwrap().remove(0);
        text.text = "Typed 21 clinic letters".into();
        assert!(s.fix_work_log(&text, &UTC, now()).is_err(), "text changes go through Edit text");
    }

    #[test]
    fn archive_and_undo() {
        let mut s = Store::memory().unwrap();
        let e = s.log_done("Ran the team huddle", &UTC, now()).unwrap();
        let a = s.archive_work_log(&e.id, e.revision, true, now()).unwrap();
        assert!(a.archived);
        assert_eq!(s.undo().unwrap().unwrap().label, "archive work log entry");
        assert!(!s.work_log().unwrap()[0].archived);
    }

    #[test]
    fn corrections_are_learned_applied_next_time_and_undone_together() {
        let mut s = Store::memory().unwrap();
        let e = s.log_done("Sorted the post bags for site B", &UTC, now()).unwrap();
        assert_eq!(e.reading.activity, ActivityType::Correspondence);
        let mut fix = e.clone();
        fix.reading.activity = ActivityType::Procurement;
        let fixed = s.fix_work_log(&fix, &UTC, now()).unwrap();
        assert_eq!(fixed.reading.activity, ActivityType::Procurement);
        assert!(fixed.reading.competencies.contains(&Competency::Accuracy), "new type brings its competencies");
        assert_eq!(fixed.reading.ksf, vec!["g3".to_string()]);
        assert_eq!(s.work_log_learning().unwrap().len(), 1);

        let next = s.log_done("Sorted 4 post bags", &UTC, now()).unwrap();
        assert_eq!(next.reading.activity, ActivityType::Procurement, "learned from the correction");
        assert!(next.reading.learned);
        assert!(next.reading.confidence >= 85);

        s.undo().unwrap(); // the second entry
        s.undo().unwrap(); // the correction and what it taught
        assert!(s.work_log_learning().unwrap().is_empty());
        assert_eq!(s.work_log().unwrap()[0].reading.activity, ActivityType::Correspondence);
        let again = s.log_done("Sorted 4 post bags", &UTC, now()).unwrap();
        assert_eq!(again.reading.activity, ActivityType::Correspondence);
    }

    #[test]
    fn corrections_are_validated() {
        let mut s = Store::memory().unwrap();
        let e = s.log_done("Filled 3 of 5 slots", &UTC, now()).unwrap();
        let mut bad = e.clone();
        bad.reading.quantity = Some(6.0);
        assert!(s.fix_work_log(&bad, &UTC, now()).is_err(), "more than the total");
        let mut bad = e.clone();
        bad.reading.ksf = vec!["core9".into()];
        assert!(s.fix_work_log(&bad, &UTC, now()).is_err());
        let mut bad = e.clone();
        bad.reading.quantity = Some(f64::NAN);
        assert!(s.fix_work_log(&bad, &UTC, now()).is_err());
        let mut bad = e.clone();
        bad.day = "2026-11-05".parse().unwrap();
        assert!(s.fix_work_log(&bad, &UTC, now()).is_err(), "no future days");
        let mut ok = e.clone();
        ok.day = "2026-11-02".parse().unwrap();
        ok.reading.unit = Some("  ".into());
        ok.reading.ksf = vec!["g5".into(), "ik1".into(), "core4".into(), "g5".into()];
        let saved = s.fix_work_log(&ok, &UTC, now()).unwrap();
        assert_eq!(saved.day, "2026-11-02".parse().unwrap());
        assert_eq!(saved.reading.unit, None);
        assert_eq!(saved.reading.ksf, vec!["core4".to_string(), "ik1".to_string(), "g5".to_string()]);
        assert_eq!(saved.user_fixed, vec![Field::Unit, Field::Ksf, Field::Day]);
        assert_eq!(s.fix_work_log(&saved, &UTC, now()).unwrap().revision, saved.revision, "no change, no write");
    }

    #[test]
    fn encrypted_backup_round_trip_keeps_the_log_and_counts_it() {
        let dir = tempfile::tempdir().unwrap();
        let key = [5; 32];
        let mut s = Store::open(&dir.path().join("main.db"), &key).unwrap();
        let e = s.log_done("Validated 40 RTT pathways", &UTC, now()).unwrap();
        let mut fix = e.clone();
        fix.reading.competencies.push(Competency::Pressure);
        s.fix_work_log(&fix, &UTC, now()).unwrap();
        let backup = s.daily_backup(&dir.path().join("backups"), &key, now(), 14).unwrap().unwrap();
        let summary = inspect(&backup, Secret::Key(&key), dir.path()).unwrap();
        assert_eq!(summary.work_log_entries, 1);
        let restored = Store::open(&backup, &key).unwrap();
        assert_eq!(restored.work_log().unwrap(), s.work_log().unwrap());
        assert_eq!(restored.work_log_learning().unwrap(), s.work_log_learning().unwrap());
        let raw = std::fs::read(&backup).unwrap();
        assert!(!raw.windows(9).any(|w| w == b"Validated"), "backup must be encrypted");
    }

    #[test]
    fn migration_from_version_seven_keeps_tasks_and_undo() {
        let conn = Connection::open_in_memory().unwrap();
        for (i, step) in MIGRATIONS.iter().take(7).enumerate() {
            conn.execute_batch(step).unwrap();
            conn.pragma_update(None, "user_version", i as i64 + 1).unwrap();
        }
        let task = Task::new("Existing job", now());
        conn.execute(
            "INSERT INTO tasks (id,json,updated_at) VALUES (?,?,?)",
            params![task.id, serde_json::to_string(&task).unwrap(), now().as_second()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO history (group_id, task_id, label, at) VALUES (1, ?, 'old change', ?)",
            params![task.id, now().as_second()],
        )
        .unwrap();
        let mut store = Store::init(conn).unwrap();
        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len() as i64);
        assert!(store.work_log().unwrap().is_empty());
        assert_eq!(store.task(&task.id).unwrap().title, "Existing job");
        store.log_done("Booked 3 patients", &UTC, now()).unwrap();
        store.undo().unwrap();
        assert_eq!(store.undo().unwrap().unwrap().label, "old change");
    }

    fn fts_rows(s: &Store) -> (i64, i64) {
        let q = |sql: &str| s.conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        (q("SELECT count(*) FROM work_log_fts"), q("SELECT count(*) FROM work_log"))
    }

    fn find(s: &Store, text: &str) -> Vec<String> {
        s.search_work_log(&Filter { text: text.into(), archived: true, ..Filter::default() })
            .unwrap()
            .into_iter()
            .map(|e| e.text)
            .collect()
    }

    #[test]
    fn the_bundled_sqlcipher_has_fts5() {
        let s = Store::memory().unwrap();
        let ok: i64 = s.conn.query_row("SELECT sqlite_compileoption_used('ENABLE_FTS5')", [], |r| r.get(0)).unwrap();
        assert_eq!(ok, 1);
    }

    #[test]
    fn search_stays_in_step_through_edit_archive_undo_and_restore() {
        let mut s = Store::memory().unwrap();
        let e = s.log_done("Booked 6 patients into Thursday's clinic", &UTC, now()).unwrap();
        s.log_done("Chased 3 POs for dressings", &UTC, now()).unwrap();
        assert_eq!(find(&s, "book"), ["Booked 6 patients into Thursday's clinic"], "a word start matches");
        assert_eq!(find(&s, "booking clinic").len(), 1, "stemmed: booking finds booked");
        assert_eq!(find(&s, "THURSDAY'S").len(), 1);
        assert!(find(&s, "booked letters").is_empty(), "every word must match");

        let edited = s.edit_work_log_text(&e.id, e.revision, "Typed 20 clinic letters", &UTC, now()).unwrap();
        assert!(find(&s, "booked").is_empty());
        assert_eq!(find(&s, "letters"), ["Typed 20 clinic letters"]);
        assert_eq!(fts_rows(&s), (2, 2));

        s.archive_work_log(&edited.id, edited.revision, true, now()).unwrap();
        let hidden = s.search_work_log(&Filter { text: "letters".into(), ..Filter::default() }).unwrap();
        assert!(hidden.is_empty(), "archived entries are hidden unless asked for");
        assert_eq!(find(&s, "letters").len(), 1);
        s.undo().unwrap(); // the archive
        s.undo().unwrap(); // the edit
        assert_eq!(find(&s, "booked").len(), 1);
        assert!(find(&s, "letters").is_empty());
        assert_eq!(fts_rows(&s), (2, 2));
        s.undo().unwrap(); // the chase
        s.undo().unwrap(); // the booking
        assert!(find(&s, "booked").is_empty() && find(&s, "chased").is_empty());
        assert_eq!(fts_rows(&s), (0, 0));
    }

    #[test]
    fn search_survives_an_encrypted_backup_and_restore() {
        let dir = tempfile::tempdir().unwrap();
        let key = [5; 32];
        let mut s = Store::open(&dir.path().join("main.db"), &key).unwrap();
        s.log_done("Validated 40 RTT pathways", &UTC, now()).unwrap();
        let backup = s.daily_backup(&dir.path().join("backups"), &key, now(), 14).unwrap().unwrap();
        let dest = dir.path().join("restored.db");
        restore_copy(&backup, Secret::Key(&key), &dest, &key).unwrap();
        let mut restored = Store::open(&dest, &key).unwrap();
        assert_eq!(find(&restored, "pathways").len(), 1);
        restored.log_done("Validated 12 more pathways", &UTC, now()).unwrap();
        assert_eq!(find(&restored, "validated").len(), 2, "the triggers came across too");
    }

    #[test]
    fn search_falls_back_to_plain_matching_without_fts() {
        let mut s = Store::memory().unwrap();
        s.log_done("Booked 6 patients", &UTC, now()).unwrap();
        s.conn.execute_batch("DROP TRIGGER work_log_fts_insert; DROP TABLE work_log_fts;").unwrap();
        assert_eq!(find(&s, "PATIENTS").len(), 1);
        assert!(find(&s, "letters").is_empty());
    }

    #[test]
    fn filters_and_their_checks() {
        let mut s = Store::memory().unwrap();
        s.log_done("Booked 6 patients and chased 2 POs", &UTC, now()).unwrap();
        s.log_done("Typed 20 clinic letters", &UTC, at("2026-10-20T09:00:00Z")).unwrap();
        let count = |f: Filter| s.search_work_log(&f).unwrap().len();
        assert_eq!(count(Filter::default()), 2);
        assert_eq!(count(Filter { activity: Some(ActivityType::Chasing), ..Filter::default() }), 1);
        assert_eq!(count(Filter { competency: Some(Competency::Communication), ..Filter::default() }), 1);
        assert_eq!(count(Filter { ksf: Some("g5".into()), ..Filter::default() }), 1);
        assert_eq!(count(Filter { month: Some("2026-10".into()), ..Filter::default() }), 1);
        assert_eq!(count(Filter { month: Some("2026-10".into()), text: "booked".into(), ..Filter::default() }), 0);
        assert!(matches!(
            s.search_work_log(&Filter { ksf: Some("core9".into()), ..Filter::default() }),
            Err(Error::Invalid(_))
        ));
        assert!(matches!(
            s.search_work_log(&Filter { month: Some("Nov".into()), ..Filter::default() }),
            Err(Error::Invalid(_))
        ));
        let weeks = s.work_log_timeline(&Filter::default()).unwrap();
        assert_eq!(weeks.iter().map(|w| w.week).collect::<Vec<_>>(), vec![45, 43]);
    }

    #[test]
    fn totals_for_this_week_month_and_year() {
        let mut s = Store::memory().unwrap();
        s.log_done("Filled 14 of 16 cancellation slots", &UTC, now()).unwrap();
        s.log_done("Filled 3 cancellation slots", &UTC, at("2026-10-20T09:00:00Z")).unwrap();
        let e = s.log_done("Couldn't fill 2 cancellation slots", &UTC, now()).unwrap();
        assert!(e.reading.negated);
        let t = s.work_log_totals(&UTC, now()).unwrap();
        let amounts: Vec<f64> = t.iter().map(|t| t.tallies.first().map_or(0.0, |x| x.amount)).collect();
        assert_eq!(amounts, vec![14.0, 14.0, 17.0]);
        assert_eq!(t[1].label, "Nov 2026");
    }

    fn done_task(s: &mut Store, title: &str, when: Timestamp) -> Task {
        let t = Task::new(title, when);
        s.save(&t, when).unwrap();
        s.complete(&t.id, when, &UTC).unwrap();
        s.task(&t.id).unwrap()
    }

    #[test]
    fn suggestions_are_offered_once_added_or_hidden_and_follow_undo() {
        let dir = tempfile::tempdir().unwrap();
        let key = [5; 32];
        let path = dir.path().join("main.db");
        let mut s = Store::open(&path, &key).unwrap();
        let chase = done_task(&mut s, "Chase POs for dressings", at("2026-11-03T15:00:00Z"));
        let gloves = done_task(&mut s, "Gloves", at("2026-11-02T10:00:00Z"));
        let offers = s.work_log_offers(&UTC, now()).unwrap();
        assert_eq!(
            offers.iter().map(|o| o.text.as_str()).collect::<Vec<_>>(),
            ["Chase POs for dressings", "Finished: Gloves"]
        );

        let added = s.add_work_log_offer(&offers[0].id, &offers[0].text, &UTC, now()).unwrap();
        assert_eq!(added.day, "2026-11-03".parse().unwrap(), "the day the job was done");
        assert_eq!(added.reading.activity, ActivityType::Chasing);
        let source = added.source.clone().unwrap();
        assert_eq!((source.kind, source.items), (worklog::SourceKind::Task, vec![format!("task:{}", chase.id)]));
        assert!(s.add_work_log_offer(&offers[0].id, &offers[0].text, &UTC, now()).is_err(), "never twice");
        // An edit keeps the day the work was done.
        let edited =
            s.edit_work_log_text(&added.id, added.revision, "Chased 4 POs for dressings", &UTC, now()).unwrap();
        assert_eq!(edited.day, added.day);

        s.dismiss_work_log_offer(&format!("task:{}", gloves.id), &UTC, now()).unwrap();
        assert!(s.work_log_offers(&UTC, now()).unwrap().is_empty());
        assert!(s.dismiss_work_log_offer(&format!("task:{}", gloves.id), &UTC, now()).is_err());

        // A restart remembers both.
        drop(s);
        let mut s = Store::open(&path, &key).unwrap();
        assert!(s.work_log_offers(&UTC, now()).unwrap().is_empty());
        // Archiving the entry does not bring the suggestion back.
        let e = s.work_log().unwrap().remove(0);
        s.archive_work_log(&e.id, e.revision, true, now()).unwrap();
        assert!(s.work_log_offers(&UTC, now()).unwrap().is_empty());
        s.undo().unwrap(); // archive
        assert_eq!(s.undo().unwrap().unwrap().label, "hide log suggestion");
        assert_eq!(s.work_log_offers(&UTC, now()).unwrap().len(), 1, "undo brings a hidden one back");
        s.undo().unwrap(); // edit
        assert_eq!(s.undo().unwrap().unwrap().label, "add suggestion to log");
        assert_eq!(s.work_log_offers(&UTC, now()).unwrap().len(), 2);
        // Nothing is ever added by itself.
        assert!(s.work_log().unwrap().is_empty());
    }

    #[test]
    fn a_masked_suggestion_saves_the_masked_words() {
        let mut s = Store::memory().unwrap();
        done_task(&mut s, "Rebooked Mrs Smith", at("2026-11-03T15:00:00Z"));
        let offer = s.work_log_offers(&UTC, now()).unwrap().remove(0);
        let masked = worklog::screen(&offer.text, worklog::Choice::Mask, 2026).unwrap();
        let e = s.add_work_log_offer(&offer.id, &masked, &UTC, now()).unwrap();
        assert_eq!(e.text, "Rebooked [name]");
        assert!(find(&s, "smith").is_empty());
    }

    #[test]
    fn migration_from_version_eight_indexes_old_entries() {
        let conn = Connection::open_in_memory().unwrap();
        for (i, step) in MIGRATIONS.iter().take(8).enumerate() {
            conn.execute_batch(step).unwrap();
            conn.pragma_update(None, "user_version", i as i64 + 1).unwrap();
        }
        // An entry as L1 saved it: no source field.
        let reading = worklog::read("Validated 40 RTT pathways", "2026-11-04".parse().unwrap(), &HashMap::new());
        let json = serde_json::json!({
            "id": "0192f0c4-0000-7000-8000-000000000031", "day": "2026-11-04", "text": "Validated 40 RTT pathways",
            "reading": reading, "userFixed": [], "archived": false, "createdAt": now(), "updatedAt": now(), "revision": 1
        });
        conn.execute(
            "INSERT INTO work_log (id,json,updated_at) VALUES (?,?,?)",
            params!["0192f0c4-0000-7000-8000-000000000031", json.to_string(), now().as_second()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO history (group_id, task_id, label, at, entity) VALUES (1, '0192f0c4-0000-7000-8000-000000000031', 'log done', ?, 'work_log')",
            params![now().as_second()],
        )
        .unwrap();
        let mut store = Store::init(conn).unwrap();
        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len() as i64);
        let old = store.work_log().unwrap().remove(0);
        assert_eq!(old.source, None);
        assert_eq!(find(&store, "pathways").len(), 1, "old entries are searchable");
        let e = store.edit_work_log_text(&old.id, old.revision, "Validated 41 RTT pathways", &UTC, now()).unwrap();
        assert_eq!(e.text, "Validated 41 RTT pathways");
        assert_eq!(fts_rows(&store), (1, 1));
        store.undo().unwrap();
        assert_eq!(store.undo().unwrap().unwrap().label, "log done");
        assert_eq!(fts_rows(&store), (0, 0));
    }

    fn milestone_ids(s: &Store) -> Vec<String> {
        let mut ids: Vec<String> =
            s.work_log_achievements(&UTC, now()).unwrap().unlocked.into_iter().map(|m| m.id).collect();
        ids.sort();
        ids
    }

    #[test]
    fn milestones_are_saved_once_and_never_taken_away() {
        let mut s = Store::memory().unwrap();
        s.log_done("Filled 6 cancellation slots", &UTC, at("2026-11-02T09:00:00Z")).unwrap();
        let e = s.log_done("Filled 5 cancellation slots", &UTC, now()).unwrap();
        let a = s.work_log_achievements(&UTC, now()).unwrap();
        let ten = a.unlocked.iter().find(|m| m.title == "10 cancellation slots filled").unwrap().clone();
        assert_eq!((ten.entry_id.as_str(), ten.day), (e.id.as_str(), "2026-11-04".parse().unwrap()));
        assert_eq!(ten.unlocked_at, now());
        assert_eq!(a.unlocked[0].entry_id, e.id, "newest first");
        assert!(a.next_up.iter().any(|p| p.text == "11 of 50 cancellation slots filled"), "{:?}", a.next_up);

        // Archive, edit and correct: the milestone stays, unchanged.
        let before = milestone_ids(&s);
        let later = at("2026-11-05T09:00:00Z");
        let edited = s.edit_work_log_text(&e.id, e.revision, "Filled 1 cancellation slot", &UTC, later).unwrap();
        let archived = s.archive_work_log(&e.id, edited.revision, true, later).unwrap();
        assert_eq!(milestone_ids(&s), before);
        let kept = s.work_log_achievements(&UTC, later).unwrap();
        assert_eq!(kept.unlocked.iter().find(|m| m.id == ten.id), Some(&ten), "saved as it was, never moved");
        // Logging past 10 again does not unlock it a second time.
        s.archive_work_log(&e.id, archived.revision, false, later).unwrap();
        s.log_done("Filled 9 cancellation slots", &UTC, later).unwrap();
        let again = s.work_log_achievements(&UTC, later).unwrap();
        assert_eq!(again.unlocked.iter().filter(|m| m.id == ten.id).count(), 1);
        assert_eq!(again.unlocked.iter().find(|m| m.id == ten.id).unwrap().entry_id, e.id);
    }

    #[test]
    fn archived_entries_do_not_unlock_new_milestones() {
        let mut s = Store::memory().unwrap();
        let big = s.log_done("Typed 8 letters", &UTC, now()).unwrap();
        s.archive_work_log(&big.id, big.revision, true, now()).unwrap();
        s.log_done("Typed 5 letters", &UTC, now()).unwrap();
        assert!(!milestone_ids(&s).iter().any(|id| id.starts_with("amount:")), "{:?}", milestone_ids(&s));
    }

    #[test]
    fn undoing_the_change_that_reached_a_milestone_takes_it_back() {
        let mut s = Store::memory().unwrap();
        s.log_done("Chased 6 POs", &UTC, now()).unwrap();
        let first = milestone_ids(&s);
        assert!(first.contains(&"first:activity:chasing".to_string()), "{first:?}");
        s.log_done("Chased 4 POs", &UTC, now()).unwrap();
        assert!(milestone_ids(&s).contains(&"amount:chasing:purchase orders:10".to_string()));
        assert_eq!(s.undo().unwrap().unwrap().label, "log done", "the label stays the change's own");
        assert_eq!(milestone_ids(&s), first);
        s.undo().unwrap();
        assert!(milestone_ids(&s).is_empty());
        // A correction that reaches one is undone with it too.
        let e = s.log_done("Chased 6 POs", &UTC, now()).unwrap();
        let mut fix = e.clone();
        fix.reading.quantity = Some(12.0);
        s.fix_work_log(&fix, &UTC, now()).unwrap();
        assert!(milestone_ids(&s).contains(&"amount:chasing:purchase orders:10".to_string()));
        assert_eq!(s.undo().unwrap().unwrap().label, "correct work log entry");
        assert!(!milestone_ids(&s).contains(&"amount:chasing:purchase orders:10".to_string()));
    }

    #[test]
    fn one_gap_at_a_time_snoozed_for_30_days_and_undone() {
        let mut s = Store::memory().unwrap();
        assert_eq!(s.work_log_achievements(&UTC, now()).unwrap().gap, None, "an empty log has no gaps");
        let e = s.log_done("Trained 2 new starters on the booking system", &UTC, at("2026-07-01T09:00:00Z")).unwrap();
        let mut fix = e.clone();
        fix.reading.competencies = vec![Competency::Supporting];
        s.fix_work_log(&fix, &UTC, at("2026-07-01T09:00:00Z")).unwrap();
        s.log_done("Booked 6 patients", &UTC, now()).unwrap();
        let g = s.work_log_achievements(&UTC, now()).unwrap().gap.unwrap();
        assert_eq!(g.id, "competency:supporting");
        assert!(g.text.contains("since July"), "{}", g.text);
        assert!(s.snooze_work_log_gap("competency:teamwork", &UTC, now()).is_err(), "only the one shown");
        s.snooze_work_log_gap(&g.id, &UTC, now()).unwrap();
        let next = s.work_log_achievements(&UTC, now()).unwrap().gap.unwrap();
        assert_ne!(next.id, g.id);
        let month_on = at("2026-12-04T09:00:00Z");
        assert_eq!(s.work_log_achievements(&UTC, month_on).unwrap().gap.unwrap().id, g.id, "back after 30 days");
        assert_eq!(s.undo().unwrap().unwrap().label, "dismiss log suggestion");
        assert_eq!(s.work_log_achievements(&UTC, now()).unwrap().gap.unwrap().id, g.id);
    }

    #[test]
    fn migration_from_version_nine_keeps_entries_and_finds_their_milestones() {
        let conn = Connection::open_in_memory().unwrap();
        for (i, step) in MIGRATIONS.iter().take(9).enumerate() {
            conn.execute_batch(step).unwrap();
            conn.pragma_update(None, "user_version", i as i64 + 1).unwrap();
        }
        let day = "2026-11-02".parse().unwrap();
        let reading = worklog::read("Validated 40 RTT pathways", day, &HashMap::new());
        let id = "0192f0c4-0000-7000-8000-000000000031";
        let json = serde_json::json!({
            "id": id, "day": "2026-11-02", "text": "Validated 40 RTT pathways", "reading": reading,
            "userFixed": [], "archived": false, "createdAt": at("2026-11-02T09:00:00Z"),
            "updatedAt": at("2026-11-02T09:00:00Z"), "revision": 1
        });
        conn.execute(
            "INSERT INTO work_log (id,json,updated_at) VALUES (?,?,?)",
            params![id, json.to_string(), now().as_second()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO history (group_id, task_id, label, at, entity) VALUES (1, ?, 'log done', ?, 'work_log')",
            params![id, now().as_second()],
        )
        .unwrap();
        let mut store = Store::init(conn).unwrap();
        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len() as i64);
        assert_eq!(store.work_log().unwrap().len(), 1);
        assert!(milestone_ids(&store).is_empty(), "nothing is saved until the next change");
        assert_eq!(store.work_log_achievements(&UTC, now()).unwrap().next_up[0].text, "40 of 50 pathways logged");
        // The next entry saves what the old one had reached, crediting it.
        let e = store.log_done("Validated 12 RTT pathways", &UTC, now()).unwrap();
        let a = store.work_log_achievements(&UTC, now()).unwrap();
        let ten = a.unlocked.iter().find(|m| m.id == "amount:waiting_list:pathways:10").unwrap();
        assert_eq!(ten.entry_id, id);
        let fifty = a.unlocked.iter().find(|m| m.id == "amount:waiting_list:pathways:50").unwrap();
        assert_eq!(fifty.entry_id, e.id);
        store.undo().unwrap();
        assert!(milestone_ids(&store).is_empty());
        assert_eq!(store.undo().unwrap().unwrap().label, "log done");
    }
}
