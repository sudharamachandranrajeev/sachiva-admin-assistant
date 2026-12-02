//! What the optional AI help keeps: its settings, the log of what was sent,
//! and a polished part once the user accepts it. Accepting goes through the
//! same checks as any story edit and the undo history.

use super::records;
use super::review::Checked;
use super::*;
use crate::ai::{self, Sent, Settings, polish};
use crate::worklog::star::{self, From, Part, Sentence, Story};
use crate::worklog::{Choice, Entry};

impl Store {
    /// The AI help settings. Off until the user turns it on.
    pub fn ai_settings(&self) -> Result<Settings> {
        Ok(self.get::<Settings>(ai::KEY)?.unwrap_or_default())
    }

    pub fn set_ai_settings(&self, settings: Settings) -> Result<Settings> {
        let s = settings.tidy().map_err(Error::Invalid)?;
        self.set(ai::KEY, &s)?;
        Ok(s)
    }

    /// "What was sent", newest first.
    pub fn ai_sent(&self) -> Result<Vec<Sent>> {
        Ok(self.get::<Vec<Sent>>(ai::SENT_KEY)?.unwrap_or_default())
    }

    /// Note a request as it is sent.
    pub fn record_ai_sent(&self, sent: Sent) -> Result<()> {
        let mut log = self.ai_sent()?;
        ai::record(&mut log, sent);
        self.set(ai::SENT_KEY, &log)
    }

    pub fn clear_ai_sent(&self) -> Result<()> {
        self.set(ai::SENT_KEY, &Vec::<Sent>::new())
    }

    /// The entries a story draws on.
    pub fn story_entries(&self, story: &Story) -> Result<Vec<Entry>> {
        story.entry_ids.iter().map(|id| records::load(&self.conn, "work_log", id)).collect()
    }

    /// One story, as saved.
    pub fn work_log_story(&self, id: &str) -> Result<Story> {
        let mut s: Story = records::load(&self.conn, "work_log_story", id)?;
        s.ask();
        Ok(s)
    }

    /// Replace one part of a story with the polished sentences the user
    /// accepted. Each reworded sentence must still point at one of the
    /// story's entries, add no number its entry does not have, and keep
    /// "we" until the user has said what they did. The story becomes
    /// unconfirmed, then passes the checker like any edit. Undo puts the
    /// old wording back.
    #[allow(clippy::too_many_arguments)]
    pub fn accept_work_log_polish(
        &mut self,
        id: &str,
        revision: u32,
        part: Part,
        sentences: Vec<Sentence>,
        choice: Choice,
        tz: &TimeZone,
        now: Timestamp,
    ) -> Result<Checked<Story>> {
        let old = records::current_revision::<Story>(&self.conn, "work_log_story", id, revision, |s| s.revision)?
            .ok_or_else(|| Error::NotFound(id.into()))?;
        let mut old = old;
        old.ask();
        let entries = self.story_entries(&old)?;
        for s in &sentences {
            match (s.from, &s.entry_id) {
                (From::Ai, Some(e)) if old.entry_ids.contains(e) => {
                    if let Some(why) = polish::refuse(&old, &entries, part, e, s.text.trim()) {
                        return Err(Error::Invalid(why));
                    }
                }
                (From::You, None) => {}
                _ => {
                    // Anything else must be exactly as it was in that part.
                    if !old.part(part).contains(s) {
                        return Err(Error::Invalid("A sentence does not match this story.".into()));
                    }
                }
            }
        }
        let mut story = old.clone();
        *story.part_mut(part) = sentences.into_iter().map(|s| Sentence { we: star::has_we(&s.text), ..s }).collect();
        story.confirmed = false;
        story.updated_at = now;
        story.revision = old.revision + 1;
        story.tidy();
        if let Err(found) = star::screen(&mut story, choice, i32::from(now.to_zoned(tz.clone()).year())) {
            return Ok(Checked { value: None, findings: found });
        }
        story.validate().map_err(Error::Invalid)?;
        self.change(|tx, group| records::put(tx, group, "work_log_story", &story.id, &story, "AI polish", now))?;
        Ok(Checked { value: Some(story), findings: Vec::new() })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::ai::{Action, Provider};

    fn now() -> Timestamp {
        "2026-11-04T09:00:00Z".parse().unwrap()
    }
    const UTC: TimeZone = TimeZone::UTC;

    #[test]
    fn settings_start_off_and_the_sent_log_is_clearable() {
        let s = Store::memory().unwrap();
        assert!(!s.ai_settings().unwrap().enabled, "off by default");
        let on = Settings { enabled: true, provider: Provider::Ollama, ..Settings::default() };
        assert!(s.set_ai_settings(on.clone()).unwrap().enabled);
        assert_eq!(s.ai_settings().unwrap().provider, Provider::Ollama);
        let far = Settings { ollama_host: "http://example.com:11434".into(), ..on };
        assert!(s.set_ai_settings(far).is_err(), "Ollama only on 127.0.0.1");

        assert!(s.ai_sent().unwrap().is_empty());
        let sent = Sent {
            at: now(),
            action: Action::AskEntry,
            provider: Provider::Ollama,
            model: "m".into(),
            message: "Work-log entry:\nChased 2 POs".into(),
        };
        s.record_ai_sent(sent.clone()).unwrap();
        assert_eq!(s.ai_sent().unwrap(), [sent]);
        s.clear_ai_sent().unwrap();
        assert!(s.ai_sent().unwrap().is_empty());
    }

    #[test]
    fn an_accepted_part_is_checked_saved_and_undone() {
        let mut s = Store::memory().unwrap();
        let e = s.log_done("Filled 14 of 16 cancellation slots, so no RTT breaches", &UTC, now()).unwrap();
        let mut st =
            s.draft_work_log_story(std::slice::from_ref(&e.id), Choice::Check, &UTC, now()).unwrap().value.unwrap();
        st.confirmed = true;
        let st = s.save_work_log_story(&st, Choice::Check, &UTC, now()).unwrap().value.unwrap();
        let (_, refs) = polish::prompt(&st, 2026).unwrap();
        let reply = json!({"sentences": [
            {"part": "action", "entry": "e1", "text": "I filled 14 of the 16 cancellation slots."}
        ]});
        let entries = s.story_entries(&st).unwrap();
        let sug = polish::suggestion(&st, &entries, &refs, &reply, 2026).unwrap();
        let part = sug.story.action.clone();
        let saved = s
            .accept_work_log_polish(&st.id, st.revision, Part::Action, part.clone(), Choice::Check, &UTC, now())
            .unwrap()
            .value
            .unwrap();
        assert_eq!(saved.action[0].text, "I filled 14 of the 16 cancellation slots.");
        assert_eq!(saved.action[0].from, From::Ai);
        assert!(!saved.confirmed, "a polished story needs a fresh read-through");
        assert_eq!(saved.result, st.result, "other parts stay as they were");
        assert_eq!(s.undo().unwrap().unwrap().label, "AI polish");
        assert_eq!(s.work_log_story(&st.id).unwrap(), st);

        // The same checks again on the way in: a stale revision, an invented
        // number, an entry the story does not use, and the checker.
        assert!(s.accept_work_log_polish(&st.id, 1, Part::Action, part.clone(), Choice::Check, &UTC, now()).is_err());
        let mut more = part.clone();
        more[0].text = "I filled 15 of the 16 cancellation slots.".into();
        assert!(s.accept_work_log_polish(&st.id, st.revision, Part::Action, more, Choice::Check, &UTC, now()).is_err());
        let mut other = part.clone();
        other[0].entry_id = Some("someone-else".into());
        assert!(
            s.accept_work_log_polish(&st.id, st.revision, Part::Action, other, Choice::Check, &UTC, now()).is_err()
        );
        let mut forged = part.clone();
        forged[0].from = From::Entry;
        assert!(
            s.accept_work_log_polish(&st.id, st.revision, Part::Action, forged, Choice::Check, &UTC, now()).is_err(),
            "AI words cannot pass as the entry's own"
        );
        let mut named = part;
        named[0].text = "I filled 14 of the 16 cancellation slots for Mrs Smith.".into();
        let held =
            s.accept_work_log_polish(&st.id, st.revision, Part::Action, named.clone(), Choice::Check, &UTC, now());
        assert_eq!(held.unwrap().findings[0].at, "action.0");
        let masked =
            s.accept_work_log_polish(&st.id, st.revision, Part::Action, named, Choice::Mask, &UTC, now()).unwrap();
        assert!(masked.value.unwrap().action[0].text.contains("[name]"));
    }
}
