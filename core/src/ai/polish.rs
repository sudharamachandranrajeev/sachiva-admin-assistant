//! "Polish this story": tidier first-person wording for a STAR draft.
//!
//! Only the sentences that came from the log are sent, each with a short
//! reference to its entry ("e1"), after the checker's mask. The user's own
//! typed sentences stay as they are and are not sent. A returned sentence
//! is kept only when it cites one of those references, adds no number the
//! entry and its sentences do not already have, and leaves "we" as "we"
//! until the user has said what they did themselves. What is kept becomes a
//! suggestion beside the original; the user accepts it part by part.

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{Action, NOT_IN_FORM, Prompt, masked, new_number, numbers};
use crate::worklog::Entry;
use crate::worklog::star::{self, From, MAX_SENTENCE, MAX_SENTENCES, Part, Sentence, Story, has_we};

const SYSTEM: &str = "You tidy the wording of a STAR interview story written by an NHS admin worker. \
Rewrite each sentence in clear, plain, first-person British English. Keep every fact exactly: \
do not add numbers, names, places, dates, results or reasons that are not in the sentence. \
If a sentence says \"we\" or \"our\", keep \"we\" or \"our\": only the writer can say which part was theirs. \
Keep placeholders such as [name] or [phone] exactly as written. \
Every sentence you return must cite the entry reference it came from (such as e1) in \"entry\", \
and stay in the same part (situation, task, action or result). You may join or split sentences \
from the same entry, but never mix entries. Answer only with JSON in the given form.";

/// The short references sent in place of entry ids: ("e1", entry id).
pub type Refs = Vec<(String, String)>;

/// The request for one story, and the references it used.
pub fn prompt(story: &Story, year: i32) -> Result<(Prompt, Refs), String> {
    let mut refs: Refs = Vec::new();
    let mut lines = Vec::new();
    for (p, s) in story.sentences() {
        let Some(id) = &s.entry_id else { continue };
        if s.text.trim().is_empty() {
            continue;
        }
        let r = match refs.iter().find(|(_, e)| e == id) {
            Some((r, _)) => r.clone(),
            None => {
                let r = format!("e{}", refs.len() + 1);
                refs.push((r.clone(), id.clone()));
                r
            }
        };
        let text = masked(s.text.trim(), year).replace('\n', " ");
        lines.push(format!("{} | {r} | {text}", p.id()));
    }
    if lines.is_empty() {
        return Err("This story has no sentences from your log to polish.".into());
    }
    let message = format!(
        "Story title: {}\n\nSentences, one per line, as part | entry | text:\n{}",
        masked(story.title.trim(), year).replace('\n', " "),
        lines.join("\n")
    );
    let schema = json!({
        "type": "object",
        "properties": {
            "sentences": {
                "type": "array",
                "maxItems": MAX_SENTENCES * 4,
                "items": {
                    "type": "object",
                    "properties": {
                        "part": { "type": "string", "enum": ["situation", "task", "action", "result"] },
                        "entry": { "type": "string" },
                        "text": { "type": "string" }
                    },
                    "required": ["part", "entry", "text"],
                    "additionalProperties": false
                }
            }
        },
        "required": ["sentences"],
        "additionalProperties": false
    });
    Ok((Prompt { action: Action::PolishStory, system: SYSTEM.into(), message, schema }, refs))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    sentences: Vec<Raw>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    part: Part,
    entry: String,
    text: String,
}

/// A returned sentence that was left out, and why, in plain words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Dropped {
    pub text: String,
    pub why: String,
}

/// The suggestion shown beside the story.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    /// The story as it would read with every suggested part accepted.
    /// Unconfirmed, tidied, masked and checked.
    pub story: Story,
    /// The parts that have a suggestion.
    pub parts: Vec<Part>,
    pub dropped: Vec<Dropped>,
}

/// The numbers a reworded sentence for `entry_id` may use: those in the
/// entry and in the story's sentences that point at it.
pub fn allowed_numbers(story: &Story, entries: &[Entry], entry_id: &str) -> Vec<f64> {
    let mut out: Vec<f64> = entries.iter().filter(|e| e.id == entry_id).flat_map(|e| numbers(&e.text)).collect();
    for (_, s) in story.sentences().filter(|(_, s)| s.entry_id.as_deref() == Some(entry_id)) {
        out.extend(numbers(&s.text));
    }
    out
}

/// Whether a sentence for this entry still waits on "What did you do
/// yourself?".
fn waits_on_we(story: &Story, entry_id: &str) -> bool {
    story.sentences().any(|(_, s)| s.we && s.entry_id.as_deref() == Some(entry_id))
}

/// Why a reworded sentence cannot be used, or `None` when it can.
pub fn refuse(story: &Story, entries: &[Entry], part: Part, entry_id: &str, text: &str) -> Option<String> {
    if text.is_empty() {
        return Some("It was empty.".into());
    }
    if text.chars().count() > MAX_SENTENCE {
        return Some("It was too long.".into());
    }
    if let Some(n) = new_number(text, &allowed_numbers(story, entries, entry_id)) {
        return Some(format!("It has a number that is not in your log ({}).", crate::worklog::talk::num(n)));
    }
    if matches!(part, Part::Action | Part::Result) && waits_on_we(story, entry_id) && !has_we(text) {
        return Some("It changed “we” to “I”. Only you can say what you did yourself.".into());
    }
    None
}

/// Check a reply against the story it was for. A reply that is not in the
/// form asked for is refused whole; inside it, each sentence that fails a
/// check is dropped with the reason. The result passes the checker (with
/// Mask), `tidy` and `validate`, and is never confirmed.
pub fn suggestion(
    story: &Story,
    entries: &[Entry],
    refs: &Refs,
    reply: &serde_json::Value,
    year: i32,
) -> Result<Suggestion, String> {
    let reply: Reply = serde_json::from_value(reply.clone()).map_err(|_| NOT_IN_FORM.to_string())?;
    let mut dropped = Vec::new();
    let mut kept: Vec<(Part, Sentence)> = Vec::new();
    for raw in reply.sentences {
        let text = raw.text.trim().to_owned();
        let Some((_, id)) = refs.iter().find(|(r, _)| r.eq_ignore_ascii_case(raw.entry.trim())) else {
            dropped.push(Dropped { text, why: "It did not say which of your entries it came from.".into() });
            continue;
        };
        if let Some(why) = refuse(story, entries, raw.part, id, &text) {
            dropped.push(Dropped { text, why });
            continue;
        }
        kept.push((raw.part, Sentence { we: has_we(&text), text, entry_id: Some(id.clone()), from: From::Ai }));
    }
    let mut out = story.clone();
    out.confirmed = false;
    let mut parts = Vec::new();
    for p in Part::ALL {
        let new: Vec<Sentence> = kept.iter().filter(|(q, _)| *q == p).map(|(_, s)| s.clone()).collect();
        if new.is_empty() {
            continue;
        }
        if new.len() > MAX_SENTENCES {
            dropped.extend(new[MAX_SENTENCES..].iter().map(|s| Dropped {
                text: s.text.clone(),
                why: format!("A part can have up to {MAX_SENTENCES} sentences."),
            }));
        }
        // The user's own words, which were not sent, stay at the end.
        let own: Vec<Sentence> = story.part(p).iter().filter(|s| s.entry_id.is_none()).cloned().collect();
        let mut part: Vec<Sentence> = new.into_iter().take(MAX_SENTENCES).collect();
        part.extend(own);
        part.truncate(MAX_SENTENCES);
        // Only a change in wording counts as a suggestion.
        let same = part.iter().map(|s| s.text.as_str()).eq(story.part(p).iter().map(|s| s.text.as_str()));
        if !same {
            *out.part_mut(p) = part;
            parts.push(p);
        }
    }
    out.tidy();
    star::screen(&mut out, crate::worklog::Choice::Mask, year).map_err(|_| NOT_IN_FORM.to_string())?;
    out.validate()?;
    Ok(Suggestion { story: out, parts, dropped })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use jiff::Timestamp;
    use jiff::civil::date;

    use super::*;
    use crate::worklog::star::{Context, draft};
    use crate::worklog::{Entry, read};

    fn entry(n: usize, text: &str) -> Entry {
        let at: Timestamp = "2026-11-04T09:00:00Z".parse().unwrap();
        let day = date(2026, 11, 2);
        Entry {
            id: format!("entry-{n}"),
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

    fn story(entries: &[&Entry]) -> Story {
        let ids = entries.iter().map(|e| e.id.clone()).collect();
        draft(entries, &Context::default()).unwrap().into_story("s1".into(), ids, entries[0].created_at)
    }

    #[test]
    fn the_prompt_holds_only_masked_text_and_short_references() {
        let a = entry(1, "Filled 14 of 16 cancellation slots, so no RTT breaches");
        let mut s = story(&[&a]);
        s.action[0].text = "I filled 14 of 16 slots and rang Mrs Smith on 07700 900123.".into();
        s.result.push(Sentence { text: "My own words".into(), entry_id: None, from: From::You, we: false });
        let (p, refs) = prompt(&s, 2026).unwrap();
        assert_eq!(refs, [("e1".to_string(), "entry-1".to_string())]);
        assert!(
            p.message.contains("action | e1 | I filled 14 of 16 slots and rang [name] on [phone]."),
            "{}",
            p.message
        );
        assert!(!p.message.contains("07700") && !p.message.contains("Smith"));
        assert!(!p.message.contains("entry-1"), "entry ids stay on this computer");
        assert!(!p.message.contains("My own words"), "the user's own words are not sent");
        assert!(p.schema_text().contains("\"entry\""));
        assert_eq!(p.action, Action::PolishStory);
        let mut empty = s.clone();
        for part in Part::ALL {
            empty.part_mut(part).retain(|x| x.entry_id.is_none());
        }
        assert!(prompt(&empty, 2026).is_err());
    }

    #[test]
    fn sentences_must_cite_an_entry_and_add_no_numbers() {
        let a = entry(1, "Filled 14 of 16 cancellation slots, so no RTT breaches");
        let s = story(&[&a]);
        let (_, refs) = prompt(&s, 2026).unwrap();
        let reply = json!({"sentences": [
            {"part": "action", "entry": "e1", "text": "I filled 14 of the 16 cancellation slots."},
            {"part": "result", "entry": "e1", "text": "This avoided any RTT breaches."},
            {"part": "result", "entry": "e1", "text": "It saved 30 hours of waiting."},
            {"part": "result", "entry": "e7", "text": "Everyone was happy."},
            {"part": "result", "entry": "", "text": "Patients were seen sooner."},
            {"part": "situation", "entry": "e1", "text": "There were twenty slots."}
        ]});
        let out = suggestion(&s, std::slice::from_ref(&a), &refs, &reply, 2026).unwrap();
        let texts = |p: Part| out.story.part(p).iter().map(|x| x.text.as_str()).collect::<Vec<_>>();
        assert_eq!(texts(Part::Action), ["I filled 14 of the 16 cancellation slots."]);
        assert_eq!(texts(Part::Result), ["This avoided any RTT breaches."]);
        assert_eq!(texts(Part::Situation), texts_of(&s, Part::Situation), "no usable situation: unchanged");
        assert_eq!(out.parts, [Part::Action, Part::Result]);
        assert!(out.story.action.iter().all(|x| x.from == From::Ai && x.entry_id.as_deref() == Some("entry-1")));
        let why: Vec<&str> = out.dropped.iter().map(|d| d.why.as_str()).collect();
        assert_eq!(why.len(), 4, "{why:?}");
        assert!(why[0].contains("number that is not in your log (30)"));
        assert!(why[1].contains("which of your entries") && why[2].contains("which of your entries"));
        assert!(why[3].contains("(20)"), "number words count too");
        assert!(!out.story.confirmed);
        assert_eq!(out.story.validate(), Ok(()));
    }

    #[test]
    fn the_same_words_back_are_no_suggestion() {
        let a = entry(1, "Filled 14 of 16 cancellation slots, so no RTT breaches");
        let s = story(&[&a]);
        let (p, refs) = prompt(&s, 2026).unwrap();
        // Echo every sent line back unchanged, as a small model may.
        let sentences: Vec<serde_json::Value> = p
            .message
            .lines()
            .filter(|l| Part::ALL.iter().any(|p| l.starts_with(&format!("{} | ", p.id()))))
            .filter_map(|l| {
                let mut f = l.splitn(3, " | ");
                Some(json!({"part": f.next()?, "entry": f.next()?, "text": f.next()?}))
            })
            .collect();
        let out = suggestion(&s, std::slice::from_ref(&a), &refs, &json!({ "sentences": sentences }), 2026).unwrap();
        assert!(out.parts.is_empty() && out.dropped.is_empty(), "{out:?}");
    }

    fn texts_of(s: &Story, p: Part) -> Vec<&str> {
        s.part(p).iter().map(|x| x.text.as_str()).collect()
    }

    #[test]
    fn we_stays_we_and_the_checker_runs_again() {
        let a = entry(1, "We cleared the referral backlog for our team");
        let s = story(&[&a]);
        assert!(s.action[0].we);
        let (_, refs) = prompt(&s, 2026).unwrap();
        let reply = json!({"sentences": [
            {"part": "action", "entry": "e1", "text": "I cleared the referral backlog."},
            {"part": "action", "entry": "e1", "text": "We cleared the backlog, and I rang Mr Jones about it."}
        ]});
        let out = suggestion(&s, std::slice::from_ref(&a), &refs, &reply, 2026).unwrap();
        assert_eq!(out.dropped.len(), 1);
        assert!(out.dropped[0].why.contains("“we” to “I”"));
        assert_eq!(texts_of(&out.story, Part::Action), ["We cleared the backlog, and I rang [name] about it."]);
        assert!(out.story.action[0].we, "still waits on What did you do yourself?");
        assert!(out.story.questions.iter().any(|q| q.id == "we:entry-1"));
    }

    #[test]
    fn a_reply_out_of_form_is_refused_whole() {
        let a = entry(1, "Chased 2 POs");
        let s = story(&[&a]);
        let (_, refs) = prompt(&s, 2026).unwrap();
        for bad in [
            json!({"text": "hello"}),
            json!({"sentences": "I chased 2 POs."}),
            json!({"sentences": [{"part": "action", "entry": "e1"}]}),
            json!({"sentences": [{"part": "ending", "entry": "e1", "text": "x"}]}),
            json!({"sentences": [{"part": "action", "entry": "e1", "text": "x", "extra": 1}]}),
        ] {
            assert_eq!(suggestion(&s, std::slice::from_ref(&a), &refs, &bad, 2026).unwrap_err(), NOT_IN_FORM, "{bad}");
        }
    }

    /// One real call to a local Ollama, by hand only:
    /// `SACHIVA_OLLAMA_MODEL=llama3.2:3b cargo test -p sachiva-core real_ollama -- --ignored --nocapture`
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    #[test]
    #[ignore = "needs a local Ollama; never run automatically"]
    fn real_ollama_polish() {
        use std::sync::Arc;
        use std::sync::atomic::AtomicBool;
        use std::time::Duration;
        let model = std::env::var("SACHIVA_OLLAMA_MODEL").expect("set SACHIVA_OLLAMA_MODEL");
        let a = entry(1, "Filled 14 of 16 cancellation slots for Mrs Smith, so no RTT breaches");
        let s = story(&[&a]);
        let (p, refs) = prompt(&s, 2026).unwrap();
        let addr = crate::ai::local_address(crate::ai::DEFAULT_OLLAMA_HOST).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let reply = crate::ai::ollama::ask(addr, &model, &p, Duration::from_secs(120), &stop);
        println!("sent:\n{}\nreply: {reply:?}", p.message);
        let out = suggestion(&s, std::slice::from_ref(&a), &refs, &reply.unwrap(), 2026);
        println!("suggestion: {out:#?}");
    }
}
