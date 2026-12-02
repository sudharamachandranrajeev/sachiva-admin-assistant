//! STAR stories, "Talk about this", the monthly roll-up and the appraisal
//! pack. Stories share the store's undo history like work-log entries do.
//! The checker runs over every story before it is saved.

use jiff::civil::Date;

use super::records;
use super::*;
use crate::model::Kind as JobKind;
use crate::worklog::achievements::Milestone;
use crate::worklog::review::{self, Bands, Month, Pack};
use crate::worklog::star::{self, Answer, Context, Located, Story};
use crate::worklog::talk::{self, Talk, Topic, Topics};
use crate::worklog::{Choice, Entry, valid_ksf};

/// A story after the checker: saved, or held back with what was found.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Checked<T> {
    pub value: Option<T>,
    pub findings: Vec<Located>,
}

fn held<T>(findings: Vec<Located>) -> Result<Checked<T>> {
    Ok(Checked { value: None, findings })
}

fn year(now: Timestamp, tz: &TimeZone) -> i32 {
    i32::from(now.to_zoned(tz.clone()).year())
}

fn milestones(conn: &Connection) -> Result<Vec<Milestone>> {
    records::all(conn, "work_log_milestone")
}

fn current_story(conn: &Connection, id: &str, revision: u32) -> Result<Story> {
    let mut s = records::current_revision::<Story>(conn, "work_log_story", id, revision, |s| s.revision)?
        .ok_or_else(|| Error::NotFound(id.into()))?;
    s.ask();
    Ok(s)
}

impl Store {
    /// Every story, newest change first.
    pub fn work_log_stories(&self) -> Result<Vec<Story>> {
        let mut all: Vec<Story> = records::all(&self.conn, "work_log_story")?;
        for s in &mut all {
            s.ask();
        }
        all.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(b.id.cmp(&a.id)));
        Ok(all)
    }

    /// What a draft may quote: jobs, waiting lists with their latest
    /// figures, and targets.
    fn story_context(&self) -> Result<Context> {
        let tasks = self.tasks()?;
        let jobs = tasks
            .iter()
            .map(|t| star::Job { id: t.id.clone(), title: t.title.clone(), site: t.site.clone() })
            .collect();
        let targets = tasks
            .iter()
            .filter_map(|t| match &t.kind {
                JobKind::Target { goal, unit, every } if !unit.trim().is_empty() => Some(star::Target {
                    goal: *goal,
                    unit: unit.clone(),
                    per: every.map(|s| {
                        match s {
                            Span::Day => "a day",
                            Span::Week => "a week",
                            Span::Month => "a month",
                        }
                        .to_owned()
                    }),
                }),
                _ => None,
            })
            .collect();
        let (from, to) = (Date::constant(2000, 1, 1), Date::constant(2999, 12, 31));
        let mut latest: Vec<crate::waitlist::Figures> = Vec::new();
        for span in [Span::Day, Span::Week, Span::Month] {
            latest.extend(self.figures(span, from, to)?.into_iter().filter(|f| f.total.is_some()));
        }
        let lists = self
            .waitlists()?
            .into_iter()
            .filter(|l| !l.archived)
            .map(|l| {
                let waiting = latest.iter().filter(|f| f.list_id == l.id).max_by_key(|f| f.start).and_then(|f| f.total);
                star::List {
                    id: l.id,
                    name: l.name,
                    clinic: l.clinic,
                    site: l.site,
                    waiting,
                    target_weeks: l.target_weeks,
                }
            })
            .collect();
        Ok(Context { jobs, lists, targets })
    }

    /// Draft a STAR story from entries and save it, unconfirmed, once the
    /// checker passes. Undo takes it away.
    pub fn draft_work_log_story(
        &mut self,
        entry_ids: &[String],
        choice: Choice,
        tz: &TimeZone,
        now: Timestamp,
    ) -> Result<Checked<Story>> {
        let mut ids: Vec<String> = Vec::new();
        for id in entry_ids {
            if !ids.contains(id) {
                ids.push(id.clone());
            }
        }
        let entries: Vec<Entry> =
            ids.iter().map(|id| records::load(&self.conn, "work_log", id)).collect::<Result<_>>()?;
        let refs: Vec<&Entry> = entries.iter().collect();
        let draft = star::draft(&refs, &self.story_context()?).map_err(Error::Invalid)?;
        let mut order: Vec<&Entry> = refs.clone();
        order.sort_by(|a, b| a.day.cmp(&b.day).then(a.created_at.cmp(&b.created_at)));
        let ids = order.iter().map(|e| e.id.clone()).collect();
        let mut story = draft.into_story(uuid::Uuid::now_v7().to_string(), ids, now);
        if let Err(found) = star::screen(&mut story, choice, year(now, tz)) {
            return held(found);
        }
        story.validate().map_err(Error::Invalid)?;
        self.change(|tx, group| records::put(tx, group, "work_log_story", &story.id, &story, "draft story", now))?;
        Ok(Checked { value: Some(story), findings: Vec::new() })
    }

    /// Save the user's edits: words, tags, title and whether it is
    /// confirmed. The entries it draws on stay as drafted.
    pub fn save_work_log_story(
        &mut self,
        edited: &Story,
        choice: Choice,
        tz: &TimeZone,
        now: Timestamp,
    ) -> Result<Checked<Story>> {
        let old = current_story(&self.conn, &edited.id, edited.revision)?;
        let mut story = Story {
            entry_ids: old.entry_ids.clone(),
            created_at: old.created_at,
            updated_at: now,
            revision: old.revision + 1,
            ..edited.clone()
        };
        story.tidy();
        if let Err(found) = star::screen(&mut story, choice, year(now, tz)) {
            return held(found);
        }
        story.validate().map_err(Error::Invalid)?;
        let label = if story.confirmed && !old.confirmed { "confirm story" } else { "edit story" };
        self.change(|tx, group| records::put(tx, group, "work_log_story", &story.id, &story, label, now))?;
        Ok(Checked { value: Some(story), findings: Vec::new() })
    }

    /// Answer one of a story's questions. See [`star::answer`].
    #[allow(clippy::too_many_arguments)]
    pub fn answer_work_log_story(
        &mut self,
        id: &str,
        revision: u32,
        question: &str,
        answer: Answer,
        choice: Choice,
        tz: &TimeZone,
        now: Timestamp,
    ) -> Result<Checked<Story>> {
        let mut story = current_story(&self.conn, id, revision)?;
        star::answer(&mut story, question, answer).map_err(Error::Invalid)?;
        story.updated_at = now;
        story.revision += 1;
        if let Err(found) = star::screen(&mut story, choice, year(now, tz)) {
            return held(found);
        }
        story.validate().map_err(Error::Invalid)?;
        self.change(|tx, group| records::put(tx, group, "work_log_story", &story.id, &story, "answer story", now))?;
        Ok(Checked { value: Some(story), findings: Vec::new() })
    }

    /// Delete a story. Undo brings it back.
    pub fn delete_work_log_story(&mut self, id: &str, revision: u32, now: Timestamp) -> Result<()> {
        current_story(&self.conn, id, revision)?;
        self.change(|tx, group| records::remove(tx, group, "work_log_story", id, "delete story", now))
    }

    /// The picker for "Talk about this".
    pub fn work_log_topics(&self) -> Result<Topics> {
        Ok(talk::topics(&self.work_log()?))
    }

    /// "Talk about this" for one skill ("competency:accuracy") or KSF
    /// dimension ("ksf:ik1"), with the stories tagged with it.
    pub fn work_log_talk(&self, topic: &str) -> Result<Talk> {
        let topic = Topic::parse(topic).ok_or_else(|| Error::Invalid("Unknown skill or KSF dimension.".into()))?;
        let mut t = talk::talk(&self.work_log()?, &milestones(&self.conn)?, &topic);
        let mut stories: Vec<Story> = self
            .work_log_stories()?
            .into_iter()
            .filter(|s| match &topic {
                Topic::Competency(c) => s.competencies.contains(c),
                Topic::Ksf(k) => s.ksf.iter().any(|x| x == k),
            })
            .collect();
        stories.sort_by(|a, b| b.confirmed.cmp(&a.confirmed).then(b.updated_at.cmp(&a.updated_at)));
        t.stories = stories;
        Ok(t)
    }

    /// The roll-up, one per month, newest first.
    pub fn work_log_months(&self) -> Result<Vec<Month>> {
        Ok(review::months(&self.work_log()?, &milestones(&self.conn)?))
    }

    /// The band settings for the appraisal pack. Empty until set.
    pub fn work_log_bands(&self) -> Result<Bands> {
        Ok(self.get::<Bands>(review::KEY)?.unwrap_or_default())
    }

    /// Save the band settings once the checker passes.
    pub fn set_work_log_bands(
        &self,
        bands: Bands,
        choice: Choice,
        tz: &TimeZone,
        now: Timestamp,
    ) -> Result<Checked<Bands>> {
        let mut bands = bands.tidy().map_err(Error::Invalid)?;
        let y = year(now, tz);
        let mut found = Vec::new();
        let mut screen = |at: String, text: &mut String| match crate::worklog::screen(text, choice, y) {
            Ok(t) => *text = t,
            Err(fs) => found.extend(fs.into_iter().map(|finding| Located { at: at.clone(), finding })),
        };
        screen("myBand".into(), &mut bands.my_band);
        screen("aimingFor".into(), &mut bands.aiming_for);
        for (k, v) in bands.next_band.iter_mut() {
            screen(format!("nextBand.{k}"), v);
        }
        if !found.is_empty() {
            return held(found);
        }
        debug_assert!(bands.next_band.keys().all(|k| valid_ksf(k)));
        self.set(review::KEY, &bands)?;
        Ok(Checked { value: Some(bands), findings: Vec::new() })
    }

    /// The appraisal evidence pack for `from..=to`, by default the last 12
    /// months. The checker runs again when it is exported.
    pub fn work_log_pack(&self, from: Option<Date>, to: Option<Date>, tz: &TimeZone, now: Timestamp) -> Result<Pack> {
        let (dfrom, dto) = review::last_year(now.to_zoned(tz.clone()).date());
        let (from, to) = (from.unwrap_or(dfrom), to.unwrap_or(dto));
        if from > to {
            return Err(Error::Invalid("The start must be on or before the end.".into()));
        }
        let stories = self.work_log_stories()?;
        Ok(review::pack(&self.work_log()?, &milestones(&self.conn)?, &stories, &self.work_log_bands()?, from, to))
    }
}

#[cfg(test)]
mod tests {
    use rusqlite::params;

    use super::*;
    use crate::worklog::star::{From, Part};

    fn at(s: &str) -> Timestamp {
        s.parse().unwrap()
    }
    fn now() -> Timestamp {
        at("2026-11-04T09:00:00Z")
    }
    const UTC: TimeZone = TimeZone::UTC;

    fn story(s: &mut Store, texts: &[&str]) -> Story {
        let ids: Vec<String> = texts.iter().map(|t| s.log_done(t, &UTC, now()).unwrap().id).collect();
        s.draft_work_log_story(&ids, Choice::Check, &UTC, now()).unwrap().value.unwrap()
    }

    #[test]
    fn stories_are_drafted_edited_confirmed_and_undone() {
        let mut s = Store::memory().unwrap();
        let st = story(&mut s, &["Filled 14 of 16 cancellation slots, so no RTT breaches"]);
        assert!(!st.confirmed);
        assert_eq!(st.revision, 1);
        assert_eq!(s.work_log_stories().unwrap(), std::slice::from_ref(&st));
        assert_eq!(s.summary().unwrap().work_log_stories, 1);

        let mut edit = st.clone();
        edit.confirmed = true;
        edit.title = "Short-notice slots".into();
        let saved = s.save_work_log_story(&edit, Choice::Check, &UTC, now()).unwrap().value.unwrap();
        assert!(saved.confirmed && saved.revision == 2);
        assert!(s.save_work_log_story(&edit, Choice::Check, &UTC, now()).is_err(), "stale revision");

        assert_eq!(s.undo().unwrap().unwrap().label, "confirm story");
        assert!(!s.work_log_stories().unwrap()[0].confirmed);
        s.delete_work_log_story(&st.id, 1, now()).unwrap();
        assert!(s.work_log_stories().unwrap().is_empty());
        assert_eq!(s.undo().unwrap().unwrap().label, "delete story");
        assert_eq!(s.work_log_stories().unwrap(), std::slice::from_ref(&st));
        assert_eq!(s.undo().unwrap().unwrap().label, "draft story");
        assert!(s.work_log_stories().unwrap().is_empty());
    }

    #[test]
    fn edits_and_answers_pass_the_checker_first() {
        let mut s = Store::memory().unwrap();
        let st = story(&mut s, &["Chased the supplier"]);
        assert!(st.questions.iter().any(|q| q.id == "missing:result"));
        let mut edit = st.clone();
        edit.action.push(star::Sentence {
            text: "Rang 07700 900123 to confirm".into(),
            entry_id: None,
            from: From::You,
            we: false,
        });
        let held = s.save_work_log_story(&edit, Choice::Check, &UTC, now()).unwrap();
        assert!(held.value.is_none());
        assert_eq!(held.findings[0].at, "action.1");
        assert_eq!(s.work_log_stories().unwrap()[0], st, "nothing saved");
        let masked = s.save_work_log_story(&edit, Choice::Mask, &UTC, now()).unwrap().value.unwrap();
        assert!(!masked.action[1].text.contains("07700"));

        let answer = Answer::Text { text: "Call Jo Bloggs on 07700 900123".into() };
        let held = s.answer_work_log_story(
            &st.id,
            masked.revision,
            "missing:result",
            answer.clone(),
            Choice::Check,
            &UTC,
            now(),
        );
        assert!(held.unwrap().value.is_none());
        let done = s
            .answer_work_log_story(&st.id, masked.revision, "missing:result", answer, Choice::Mask, &UTC, now())
            .unwrap()
            .value
            .unwrap();
        assert!(!done.part(Part::Result)[0].text.contains("07700"));
        assert!(!done.questions.iter().any(|q| q.id == "missing:result"));
    }

    #[test]
    fn edits_cannot_point_at_other_entries_or_change_them() {
        let mut s = Store::memory().unwrap();
        let other = s.log_done("Booked 6 patients", &UTC, now()).unwrap();
        let st = story(&mut s, &["Chased 2 POs"]);
        let mut edit = st.clone();
        edit.entry_ids.push(other.id.clone());
        edit.action[0].entry_id = Some(other.id.clone());
        assert!(s.save_work_log_story(&edit, Choice::Check, &UTC, now()).is_err());
        let mut edit = st.clone();
        edit.entry_ids = vec![other.id];
        let saved = s.save_work_log_story(&edit, Choice::Check, &UTC, now()).unwrap().value.unwrap();
        assert_eq!(saved.entry_ids, st.entry_ids, "the entries stay as drafted");
        let none = s.log_done("Couldn't book the interpreter", &UTC, now()).unwrap();
        assert!(s.draft_work_log_story(&[none.id], Choice::Check, &UTC, now()).is_err());
        assert!(s.draft_work_log_story(&["missing".into()], Choice::Check, &UTC, now()).is_err());
    }

    #[test]
    fn drafts_quote_targets_and_waiting_lists() {
        let mut s = Store::memory().unwrap();
        let mut target = Task::new("Fill short-notice slots", now());
        target.kind = JobKind::Target { goal: 15, unit: "cancellation slots".into(), every: Some(Span::Week) };
        s.save(&target, now()).unwrap();
        let st = story(&mut s, &["Filled 14 of 16 cancellation slots"]);
        let task: Vec<&str> = st.task.iter().map(|x| x.text.as_str()).collect();
        assert_eq!(task, ["My target was 15 cancellation slots a week."]);
        assert_eq!(st.task[0].from, From::Record);
        assert_eq!(st.task[0].entry_id.as_deref(), Some(st.entry_ids[0].as_str()));
    }

    #[test]
    fn talk_months_and_pack_come_from_the_log() {
        let mut s = Store::memory().unwrap();
        s.log_done("Validated 40 RTT pathways, so no RTT breaches", &UTC, now()).unwrap();
        s.log_done("Couldn't book the interpreter", &UTC, now()).unwrap();
        let st = story(&mut s, &["Validated 12 RTT pathways"]);
        let topics = s.work_log_topics().unwrap();
        assert_eq!(topics.competencies.len(), 12);
        let t = s.work_log_talk("competency:accuracy").unwrap();
        assert_eq!(t.evidence.len(), 2);
        assert_eq!(t.totals, ["Validated 52 pathways in 2026"]);
        assert!(t.milestones.iter().any(|m| m.id == "first:competency:accuracy"));
        assert_eq!(t.stories.len(), 1);
        assert_eq!(t.stories[0].id, st.id);
        assert!(s.work_log_talk("competency:nope").is_err());

        let m = s.work_log_months().unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].entries, 2);

        assert_eq!(s.work_log_bands().unwrap(), Bands::default());
        let bands = Bands { my_band: "Band 3".into(), aiming_for: "Band 4".into(), ..Bands::default() };
        s.set_work_log_bands(bands.clone(), Choice::Check, &UTC, now()).unwrap();
        let p = s.work_log_pack(None, None, &UTC, now()).unwrap();
        assert_eq!((p.from.to_string(), p.to.to_string()), ("2025-11-05".into(), "2026-11-04".into()));
        assert_eq!(p.my_band, "Band 3");
        assert_eq!(p.entries, 2);
        let late = s.work_log_pack(Some(Date::constant(2026, 12, 1)), Some(Date::constant(2026, 12, 31)), &UTC, now());
        assert_eq!(late.unwrap().entries, 0);
        assert!(
            s.work_log_pack(Some(Date::constant(2026, 12, 1)), Some(Date::constant(2026, 1, 1)), &UTC, now()).is_err()
        );

        let named = Bands { my_band: "Band 3, ask Jo Bloggs on 07700 900123".into(), ..Bands::default() };
        let held = s.set_work_log_bands(named.clone(), Choice::Check, &UTC, now()).unwrap();
        assert_eq!(held.findings[0].at, "myBand");
        assert_eq!(s.work_log_bands().unwrap().my_band, "Band 3", "held back");
        let masked = s.set_work_log_bands(named, Choice::Mask, &UTC, now()).unwrap().value.unwrap();
        assert!(!masked.my_band.contains("07700"));
    }

    #[test]
    fn migration_from_version_ten_keeps_entries_and_adds_stories() {
        let conn = Connection::open_in_memory().unwrap();
        for (i, step) in MIGRATIONS.iter().take(10).enumerate() {
            conn.execute_batch(step).unwrap();
            conn.pragma_update(None, "user_version", i as i64 + 1).unwrap();
        }
        let day = "2026-11-02".parse().unwrap();
        let reading = crate::worklog::read("Validated 40 RTT pathways", day, &std::collections::HashMap::new());
        let id = "0192f0c4-0000-7000-8000-000000000041";
        let json = serde_json::json!({
            "id": id, "day": "2026-11-02", "text": "Validated 40 RTT pathways", "reading": reading,
            "userFixed": [], "archived": false, "createdAt": at("2026-11-02T09:00:00Z"),
            "updatedAt": at("2026-11-02T09:00:00Z"), "revision": 1
        });
        conn.execute("INSERT INTO work_log (id,json,updated_at) VALUES (?,?,?)", params![id, json.to_string(), 1])
            .unwrap();
        let before = summarise(&conn).unwrap();
        assert_eq!((before.schema, before.work_log_entries, before.work_log_stories), (10, 1, 0));

        let mut store = Store::init(conn).unwrap();
        assert_eq!(store.schema_version().unwrap(), MIGRATIONS.len() as i64);
        assert_eq!(store.work_log().unwrap().len(), 1);
        assert!(store.work_log_stories().unwrap().is_empty());
        let st = store.draft_work_log_story(&[id.to_owned()], Choice::Check, &UTC, now()).unwrap().value.unwrap();
        assert_eq!(st.entry_ids, [id]);
        let sum = store.summary().unwrap();
        assert_eq!((sum.work_log_entries, sum.work_log_stories), (1, 1));
        assert_eq!(store.undo().unwrap().unwrap().label, "draft story");
        assert_eq!(store.summary().unwrap().work_log_stories, 0);
    }
}
