//! Work-log entries and the corrections learned from them. They share the
//! store's transaction and undo history: undoing a correction also takes
//! back what it taught.

use std::collections::HashMap;

use jiff::civil::Date;

use super::records;
use super::*;
use crate::worklog::{self, Entry, Field, Learned, MAX_QUANTITY, MAX_TEXT, Reading};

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
                created_at: now,
                updated_at: now,
                revision: 1,
            };
            records::put(tx, group, "work_log", &entry.id, &entry, "log done", now)?;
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
            Ok(entry)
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
}
