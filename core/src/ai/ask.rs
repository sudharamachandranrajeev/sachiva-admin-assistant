//! "Ask me about this": up to three follow-up questions about a log entry
//! or a story (what changed, how many, what you did yourself). The
//! questions are only shown. The user's answers are saved through the
//! normal save path and the checker; the AI's own words are never saved.

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{Action, NOT_IN_FORM, Prompt, masked};
use crate::worklog::Entry;
use crate::worklog::star::{Part, Story};

/// Most questions shown.
pub const MAX_QUESTIONS: usize = 3;
/// Longest question kept, in characters.
pub const MAX_QUESTION: usize = 300;

const SYSTEM: &str = "You help an NHS admin worker write down work they finished, so it can be used as \
evidence at appraisal or in a job interview. Read what they wrote and ask at most 3 short follow-up \
questions about what is missing: what changed because of it, how many or how much, and what they did \
themselves. Ask only about this piece of work. Do not answer the questions, do not suggest answers, \
do not invent facts, and never ask for names or details of patients. Placeholders such as [name] stand \
for details that were hidden on purpose; do not ask about them. Answer only with JSON in the given form.";

/// The request for one log entry.
pub fn entry_prompt(e: &Entry, year: i32) -> Prompt {
    let message = format!("Work-log entry:\n{}", masked(e.text.trim(), year).replace('\n', " "));
    let schema = json!({
        "type": "object",
        "properties": {
            "questions": {
                "type": "array",
                "maxItems": MAX_QUESTIONS,
                "items": {
                    "type": "object",
                    "properties": { "text": { "type": "string" } },
                    "required": ["text"],
                    "additionalProperties": false
                }
            }
        },
        "required": ["questions"],
        "additionalProperties": false
    });
    Prompt { action: Action::AskEntry, system: SYSTEM.into(), message, schema }
}

/// The request for one story: its title and sentences, by part.
pub fn story_prompt(s: &Story, year: i32) -> Prompt {
    let mut lines = vec![format!("Story title: {}", masked(s.title.trim(), year).replace('\n', " ")), String::new()];
    for p in Part::ALL {
        let part = s.part(p);
        let text = if part.is_empty() {
            "(nothing yet)".to_owned()
        } else {
            part.iter().map(|x| masked(x.text.trim(), year).replace('\n', " ")).collect::<Vec<_>>().join(" ")
        };
        lines.push(format!("{}: {text}", capital(p.id())));
    }
    let schema = json!({
        "type": "object",
        "properties": {
            "questions": {
                "type": "array",
                "maxItems": MAX_QUESTIONS,
                "items": {
                    "type": "object",
                    "properties": {
                        "text": { "type": "string" },
                        "part": { "type": "string", "enum": ["situation", "task", "action", "result"] }
                    },
                    "required": ["text", "part"],
                    "additionalProperties": false
                }
            }
        },
        "required": ["questions"],
        "additionalProperties": false
    });
    let system = format!("{SYSTEM} For each question, say which part of the story its answer belongs in.");
    Prompt { action: Action::AskStory, system, message: lines.join("\n"), schema }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// One follow-up question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub text: String,
    /// For a story: the part the answer goes in.
    pub part: Option<Part>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    questions: Vec<Raw>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    text: String,
    #[serde(default)]
    part: Option<Part>,
}

/// Check a reply. Out of form: refused whole. Inside it, keep real
/// questions (ending with "?", not too long, not repeated), at most three.
/// A story's question needs a part; an entry's must not have one.
pub fn questions(action: Action, reply: &serde_json::Value) -> Result<Vec<Question>, String> {
    let reply: Reply = serde_json::from_value(reply.clone()).map_err(|_| NOT_IN_FORM.to_string())?;
    let story = action == Action::AskStory;
    if reply.questions.iter().any(|q| q.part.is_some() != story) {
        return Err(NOT_IN_FORM.into());
    }
    let mut out: Vec<Question> = Vec::new();
    for q in reply.questions {
        let text = q.text.split_whitespace().collect::<Vec<_>>().join(" ");
        let n = text.chars().count();
        if !(5..=MAX_QUESTION).contains(&n) || !text.ends_with('?') {
            continue;
        }
        if out.iter().any(|o| o.text.eq_ignore_ascii_case(&text)) {
            continue;
        }
        out.push(Question { text, part: q.part });
        if out.len() == MAX_QUESTIONS {
            break;
        }
    }
    if out.is_empty() {
        return Err("The AI had no usable questions this time.".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use jiff::Timestamp;
    use jiff::civil::date;

    use super::*;
    use crate::worklog::read;
    use crate::worklog::star::{Context, draft};

    fn entry(text: &str) -> Entry {
        let at: Timestamp = "2026-11-04T09:00:00Z".parse().unwrap();
        let day = date(2026, 11, 2);
        Entry {
            id: "entry-1".into(),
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

    #[test]
    fn prompts_hold_only_masked_text() {
        let e = entry("Rebooked Mrs Smith, 943 476 5919, and rang 07700 900123 back");
        let p = entry_prompt(&e, 2026);
        assert_eq!(p.message, "Work-log entry:\nRebooked [name], [health number], and rang [phone] back");
        assert_eq!(p.action, Action::AskEntry);
        let e = entry("Chased 2 POs for Mr Jones");
        let mut s = draft(&[&e], &Context::default()).unwrap().into_story("s".into(), vec![e.id.clone()], e.created_at);
        s.title = "Orders for Mr Jones".into();
        let p = story_prompt(&s, 2026);
        assert!(p.message.starts_with("Story title: Orders for [name]"), "{}", p.message);
        assert!(p.message.contains("Situation: (nothing yet)"));
        assert!(p.message.contains("Action: I chased 2 POs for [name]."), "{}", p.message);
        assert!(!p.message.contains("Jones") && !p.message.contains("entry-1"));
    }

    #[test]
    fn replies_give_up_to_three_real_questions() {
        let reply = json!({"questions": [
            {"text": "What changed because of this?"},
            {"text": "What changed because of this?"},
            {"text": "Great work"},
            {"text": "How many patients did this help?"},
            {"text": "What did you do yourself?"},
            {"text": "Was anyone else involved?"}
        ]});
        let q = questions(Action::AskEntry, &reply).unwrap();
        let t: Vec<&str> = q.iter().map(|q| q.text.as_str()).collect();
        assert_eq!(
            t,
            ["What changed because of this?", "How many patients did this help?", "What did you do yourself?"]
        );
        let story = json!({"questions": [{"text": "What did you do yourself?", "part": "action"}]});
        assert_eq!(questions(Action::AskStory, &story).unwrap()[0].part, Some(Part::Action));
    }

    #[test]
    fn replies_out_of_form_are_refused() {
        for (action, bad) in [
            (Action::AskEntry, json!({"answer": "x"})),
            (Action::AskEntry, json!({"questions": ["What changed?"]})),
            (Action::AskEntry, json!({"questions": [{"text": "What changed?", "why": "x"}]})),
            (Action::AskEntry, json!({"questions": [{"text": "What changed?", "part": "action"}]})),
            (Action::AskStory, json!({"questions": [{"text": "What changed?"}]})),
        ] {
            assert_eq!(questions(action, &bad).unwrap_err(), NOT_IN_FORM, "{bad}");
        }
        assert!(questions(Action::AskEntry, &json!({"questions": []})).is_err());
    }
}
