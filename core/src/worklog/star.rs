//! STAR stories (Situation, Task, Action, Result) drafted from work-log
//! entries by rules alone. No AI: every sentence comes from an entry's own
//! words or from Sachiva's records (a job, a waiting list, a target), and
//! keeps a link to the entry it came from. A part the rules cannot fill
//! becomes a plain question for the user; nothing is made up.
//!
//! "We" stays "we" until the user says what they did themselves: STAR
//! answers need "I", but only the user knows which part was theirs.

use std::sync::LazyLock;

use jiff::Timestamp;
use regex::Regex;
use serde::{Deserialize, Serialize};

use super::lexicon::{is_flip, is_verb_form, negative_words, participle, past_tense};
use super::talk::num;
use super::{Competency, Entry, Reading, SourceKind, sort_ksf, totals, valid_ksf};

/// Longest title, in characters.
pub const MAX_TITLE: usize = 120;
/// Longest sentence, in characters.
pub const MAX_SENTENCE: usize = 1000;
/// Most sentences in one part.
pub const MAX_SENTENCES: usize = 40;
/// Most entries one story may draw on.
pub const MAX_ENTRIES: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Part {
    Situation,
    Task,
    Action,
    Result,
}

impl Part {
    pub const ALL: [Part; 4] = [Part::Situation, Part::Task, Part::Action, Part::Result];

    pub fn id(self) -> &'static str {
        match self {
            Part::Situation => "situation",
            Part::Task => "task",
            Part::Action => "action",
            Part::Result => "result",
        }
    }

    /// The question asked when this part is empty.
    pub fn question(self) -> &'static str {
        match self {
            Part::Situation => "Where was this, and what was the problem?",
            Part::Task => "What were you asked to do, or what needed to happen?",
            Part::Action => "What did you do, step by step?",
            Part::Result => "What changed because of this?",
        }
    }
}

/// Where a sentence came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum From {
    /// The entry's own words.
    #[default]
    Entry,
    /// Sachiva's records for the entry: its job, waiting list or target.
    Record,
    /// Typed by the user.
    You,
    /// Reworded by the optional AI help from an entry's sentence, and
    /// accepted by the user. It still points at that entry.
    Ai,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Sentence {
    pub text: String,
    /// The entry it came from or answers for. `None` only for the user's
    /// own words that answer a missing part.
    pub entry_id: Option<String>,
    pub from: From,
    /// It says "we": it waits for "What did you do yourself?".
    pub we: bool,
}

/// What the story still needs from the user. Worked out from the story,
/// never stored as typed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    /// "missing:result" or "we:<entry id>".
    pub id: String,
    pub part: Part,
    pub entry_id: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Story {
    pub id: String,
    pub title: String,
    /// The entries it draws on, oldest first.
    pub entry_ids: Vec<String>,
    pub situation: Vec<Sentence>,
    pub task: Vec<Sentence>,
    pub action: Vec<Sentence>,
    pub result: Vec<Sentence>,
    pub competencies: Vec<Competency>,
    pub ksf: Vec<String>,
    /// The user has read it through and says it is right.
    pub confirmed: bool,
    /// Worked out again on every load and save.
    #[serde(default)]
    pub questions: Vec<Question>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub revision: u32,
    /// Fields written by a newer Sachiva, kept so saving here does not drop them.
    #[serde(flatten)]
    pub extra: crate::model::Extra,
}

impl Story {
    pub fn part(&self, p: Part) -> &Vec<Sentence> {
        match p {
            Part::Situation => &self.situation,
            Part::Task => &self.task,
            Part::Action => &self.action,
            Part::Result => &self.result,
        }
    }

    pub fn part_mut(&mut self, p: Part) -> &mut Vec<Sentence> {
        match p {
            Part::Situation => &mut self.situation,
            Part::Task => &mut self.task,
            Part::Action => &mut self.action,
            Part::Result => &mut self.result,
        }
    }

    pub fn sentences(&self) -> impl Iterator<Item = (Part, &Sentence)> {
        Part::ALL.into_iter().flat_map(move |p| self.part(p).iter().map(move |s| (p, s)))
    }

    /// Work out the questions again: one per empty part, and one per entry
    /// that still says "we".
    pub fn ask(&mut self) {
        let mut qs: Vec<Question> = Part::ALL
            .into_iter()
            .filter(|p| self.part(*p).iter().all(|s| s.text.trim().is_empty()))
            .map(|p| Question { id: format!("missing:{}", p.id()), part: p, entry_id: None, text: p.question().into() })
            .collect();
        let mut seen = Vec::new();
        for (p, s) in self.sentences() {
            if let (true, Some(e)) = (s.we, &s.entry_id)
                && !seen.contains(e)
            {
                seen.push(e.clone());
                qs.push(Question {
                    id: format!("we:{e}"),
                    part: p,
                    entry_id: Some(e.clone()),
                    text: "What did you do yourself?".into(),
                });
            }
        }
        self.questions = qs;
    }

    /// Every piece of text, with where it is, for the checker: "title",
    /// "action.0".
    pub fn texts_mut(&mut self) -> Vec<(String, &mut String)> {
        let mut out = vec![("title".to_owned(), &mut self.title)];
        for (name, part) in [
            ("situation", &mut self.situation),
            ("task", &mut self.task),
            ("action", &mut self.action),
            ("result", &mut self.result),
        ] {
            for (i, s) in part.iter_mut().enumerate() {
                out.push((format!("{name}.{i}"), &mut s.text));
            }
        }
        out
    }

    /// Check sizes, tags and links. Each sentence that names an entry must
    /// name one of the story's entries.
    pub fn validate(&self) -> Result<(), String> {
        if self.title.trim().is_empty() {
            return Err("Give the story a title.".into());
        }
        if self.title.chars().count() > MAX_TITLE {
            return Err(format!("Keep the title under {MAX_TITLE} characters."));
        }
        if self.entry_ids.is_empty() {
            return Err("A story needs at least one work-log entry.".into());
        }
        if self.entry_ids.len() > MAX_ENTRIES {
            return Err(format!("A story can draw on up to {MAX_ENTRIES} entries."));
        }
        for p in Part::ALL {
            let part = self.part(p);
            if part.len() > MAX_SENTENCES {
                return Err(format!("Keep each part under {MAX_SENTENCES} sentences."));
            }
            for s in part {
                if s.text.chars().count() > MAX_SENTENCE {
                    return Err(format!("Keep each sentence under {MAX_SENTENCE} characters."));
                }
                if s.entry_id.as_ref().is_some_and(|e| !self.entry_ids.contains(e)) {
                    return Err("A sentence points at an entry the story does not use.".into());
                }
                if s.entry_id.is_none() && s.from != From::You {
                    return Err("Every drafted sentence must point at its entry.".into());
                }
            }
        }
        if let Some(k) = self.ksf.iter().find(|k| !valid_ksf(k)) {
            return Err(format!("Unknown KSF dimension: {k}."));
        }
        Ok(())
    }

    /// Drop blank sentences, sort and dedupe the tags, and ask again. Only
    /// what was done and what came of it claim credit, so only Action and
    /// Result sentences wait on "we"; "our team" in the Situation is setting.
    pub fn tidy(&mut self) {
        for p in Part::ALL {
            let claims = matches!(p, Part::Action | Part::Result);
            let part = self.part_mut(p);
            for s in part.iter_mut() {
                s.text = s.text.trim().to_owned();
                if s.we && (!claims || !has_we(&s.text)) {
                    s.we = false;
                }
            }
            part.retain(|s| !s.text.is_empty());
        }
        self.title = self.title.trim().to_owned();
        self.competencies.sort();
        self.competencies.dedup();
        sort_ksf(&mut self.ksf);
        self.ksf.dedup();
        self.ask();
    }
}

/// A job Sachiva knows, for "The job was …" and "This was at …".
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Job {
    pub id: String,
    pub title: String,
    pub site: String,
}

/// A waiting list and its latest figures.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct List {
    pub id: String,
    pub name: String,
    pub clinic: String,
    pub site: String,
    pub waiting: Option<u32>,
    pub target_weeks: Option<u16>,
}

/// A target job: "My target was 30 calls a week."
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Target {
    pub goal: u32,
    pub unit: String,
    /// "a week", or `None` for a one-off target.
    pub per: Option<String>,
}

/// Sachiva's records that a draft may quote.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Context {
    pub jobs: Vec<Job>,
    pub lists: Vec<List>,
    pub targets: Vec<Target>,
}

/// The four parts as drafted, with tags and a title.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Draft {
    pub title: String,
    pub situation: Vec<Sentence>,
    pub task: Vec<Sentence>,
    pub action: Vec<Sentence>,
    pub result: Vec<Sentence>,
    pub competencies: Vec<Competency>,
    pub ksf: Vec<String>,
}

static WE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(?:we|we're|we've|we'd|we'll|our|ours|ourselves)\b").expect("we pattern"));

/// Whether the text speaks for a group: "we", "our".
pub fn has_we(text: &str) -> bool {
    WE.is_match(&text.replace('’', "'"))
}

static SWAP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(we were|we are|we're|we've|we'd|we'll|we|our|ours|ourselves|us)\b").expect("swap pattern")
});

/// "We filled 3 slots" to "I filled 3 slots", for when the user says they
/// did all of it themselves. Keeps the case of the first letter.
pub fn we_to_i(text: &str) -> String {
    let text = text.replace('’', "'");
    SWAP.replace_all(&text, |c: &regex::Captures| {
        let found = &c[1];
        let to = match found.to_lowercase().as_str() {
            "we were" => "I was",
            "we are" => "I am",
            "we're" => "I'm",
            "we've" => "I've",
            "we'd" => "I'd",
            "we'll" => "I'll",
            "we" => "I",
            "our" => "my",
            "ours" => "mine",
            "ourselves" => "myself",
            _ => "me",
        };
        if found.starts_with(char::is_uppercase) || to.starts_with('I') {
            let mut c = to.chars();
            c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
        } else {
            to.to_owned()
        }
    })
    .into_owned()
}

fn sentence(text: impl Into<String>, entry: &Entry, from: From) -> Sentence {
    let text = text.into();
    Sentence { we: has_we(&text), text, entry_id: Some(entry.id.clone()), from }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// End with a full stop unless it already ends a sentence.
fn stop(s: &str) -> String {
    let s = s.trim().trim_end_matches([',', ';', ':', '-', '–', '—']).trim_end();
    if s.ends_with(['.', '!', '?']) { s.to_owned() } else { format!("{s}.") }
}

/// Connective cue words that only join the outcome on: "so", "which meant".
const JOINS: [&str; 11] = [
    "so that",
    "so now",
    "which meant",
    "which means",
    "which led to",
    "resulting in",
    "result was",
    "result:",
    "leading to",
    "meaning",
    "so",
];

fn find_ci(hay: &str, needle: &str) -> Option<usize> {
    hay.to_lowercase().find(&needle.to_lowercase()).filter(|i| hay.is_char_boundary(*i))
}

/// The outcome as a sentence: "so no RTT breaches" gives "No RTT breaches.".
fn result_text(outcome: &str) -> String {
    let mut o = outcome.trim().trim_start_matches([',', ';', '-', '–', '—']).trim();
    if let Some(rest) = o.strip_prefix("and ").or_else(|| o.strip_prefix("And ")) {
        o = rest.trim();
    }
    for j in JOINS {
        if o.len() > j.len() && o[..j.len()].eq_ignore_ascii_case(j) && o[j.len()..].starts_with([' ', ',', ':']) {
            o = o[j.len()..].trim_start_matches([' ', ',', ':']);
            break;
        }
    }
    stop(&capital(o))
}

/// The entry's words before its outcome, in the first person: "Filled 3
/// slots" gives "I filled 3 slots.". "We …" and "I …" stay as written.
fn action_text(e: &Entry) -> Option<String> {
    let mut text = e.text.trim().to_owned();
    if let Some(at) = e.reading.outcome.as_deref().and_then(|o| find_ci(&text, o.trim())) {
        text.truncate(at);
    }
    let text = text.trim().trim_end_matches([',', ';', ':', '-', '–', '—']).trim();
    let text = text.strip_suffix(" and").unwrap_or(text).trim();
    if text.is_empty() {
        return None;
    }
    let first = text.split(|c: char| !c.is_alphanumeric() && c != '\'').next().unwrap_or("");
    let shouty = first.chars().nth(1).is_some_and(char::is_uppercase);
    if !has_we(text) && !first.eq_ignore_ascii_case("i") && is_verb_form(first) && !shouty {
        let mut c = text.chars();
        let rest: String = c.next().map(|f| f.to_lowercase().chain(c).collect()).unwrap_or_default();
        return Some(stop(&format!("I {rest}")));
    }
    Some(stop(&capital(text)))
}

/// "14 cancellation slots" or "£500": the amount and what it was of.
fn what(r: &Reading) -> Option<String> {
    let q = r.quantity.filter(|q| q.is_finite())?;
    match r.unit.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
        Some("£") => Some(format!("£{}", num(q))),
        Some("%") => Some(format!("{}%", num(q))),
        Some(u) => Some(format!("{} {u}", num(q))),
        None => r.object.as_deref().map(|o| format!("{} {}", num(q), o.trim())),
    }
}

/// Built from the parts that happened, when the entry also says what did
/// not: "Couldn't book 3 but chased 2 POs" gives "I chased 2 POs.".
fn action_from_readings(e: &Entry, done: &[&Reading]) -> Option<String> {
    let who = if has_we(&e.text) { "We" } else { "I" };
    let parts: Vec<String> = done
        .iter()
        .filter_map(|r| {
            let v = past_tense(r.verb.as_deref()?);
            let obj = what(r).or_else(|| r.object.clone()).unwrap_or_default();
            Some([v, obj].join(" ").trim().to_owned())
        })
        .collect();
    (!parts.is_empty()).then(|| stop(&format!("{who} {}", parts.join(" and "))))
}

fn of_unit(r: &Reading) -> String {
    r.unit.clone().or_else(|| r.object.clone()).unwrap_or_else(|| "items".into())
}

/// Problem words in the entry, with up to two words before: "The problem
/// was a backlog of letters." or, after "no" or "avoided", "The risk was
/// RTT breaches.".
fn problem(e: &Entry) -> Option<String> {
    let words: Vec<&str> = e.text.split_whitespace().collect();
    let clean = |w: &str| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'').to_lowercase();
    for (i, w) in words.iter().enumerate() {
        let lw = clean(w);
        if lw.is_empty() || !negative_words().iter().any(|n| !n.contains(' ') && *n == lw) {
            continue;
        }
        if ["couldn't", "could", "unable", "failed", "fail"].contains(&lw.as_str()) {
            continue; // That is the entry saying it did not happen, not the problem.
        }
        let mut start = i;
        let mut flipped = false;
        while start > 0 && i - start < 2 {
            let prev = words[start - 1];
            if prev.ends_with([',', '.', ';', ':']) {
                break;
            }
            if is_flip(&clean(prev)) {
                flipped = true;
                break;
            }
            start -= 1;
        }
        if !flipped && start > 0 && is_flip(&clean(words[start - 1])) {
            flipped = true;
        }
        let phrase: Vec<String> = words[start..=i]
            .iter()
            .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'' && c != '£' && c != '%').to_owned())
            .collect();
        // A verb-led phrase ("filled breaches") reads badly; keep the noun.
        let phrase = phrase.iter().skip_while(|w| is_verb_form(w)).cloned().collect::<Vec<_>>().join(" ");
        if phrase.is_empty() {
            continue;
        }
        return Some(if flipped { format!("The risk was {phrase}.") } else { format!("The problem was {phrase}.") });
    }
    None
}

/// The source id's parts: "task:<id>" gives the job; "slots:<list>:<day>"
/// the waiting list.
fn job<'a>(e: &Entry, ctx: &'a Context) -> Option<&'a Job> {
    let s = e.source.as_ref().filter(|s| s.kind == SourceKind::Task)?;
    let id = s.id.strip_prefix("task:")?;
    ctx.jobs.iter().find(|j| j.id == id)
}

fn list<'a>(e: &Entry, ctx: &'a Context) -> Option<&'a List> {
    if let Some(s) = e.source.as_ref().filter(|s| s.kind == SourceKind::ClinicSlots)
        && let Some(id) = s.id.strip_prefix("slots:").and_then(|r| r.split(':').next())
        && let Some(l) = ctx.lists.iter().find(|l| l.id == id)
    {
        return Some(l);
    }
    let text = e.text.to_lowercase();
    let named = |n: &str| {
        let n = n.trim().to_lowercase();
        n.chars().count() >= 3
            && text.match_indices(&n).any(|(i, _)| {
                let before = text[..i].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
                let after = text[i + n.len()..].chars().next().is_none_or(|c| !c.is_alphanumeric());
                before && after
            })
    };
    ctx.lists.iter().find(|l| named(&l.name)).or_else(|| ctx.lists.iter().find(|l| named(&l.clinic)))
}

fn situation(e: &Entry, done: &[&Reading], ctx: &Context) -> Vec<Sentence> {
    let mut out = Vec::new();
    let place = job(e, ctx).map(|j| j.site.trim()).filter(|s| !s.is_empty());
    if let Some(site) = place {
        out.push(sentence(format!("This was at {site}."), e, From::Record));
    } else if let Some(l) = list(e, ctx) {
        let name = l.name.trim();
        let at = [l.clinic.trim(), l.site.trim()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>();
        let text = if at.is_empty() {
            format!("This was for the “{name}” list.")
        } else {
            format!("This was for the “{name}” list ({}).", at.join(", "))
        };
        out.push(sentence(text, e, From::Record));
    } else if let Some(scope) = e.reading.scope.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        out.push(sentence(format!("This covered {scope}."), e, From::Entry));
    }
    for r in done {
        if let Some(total) = r.of_total.filter(|t| t.is_finite() && *t > 0.0) {
            out.push(sentence(format!("There were {} {}.", num(total), of_unit(r)), e, From::Entry));
        }
    }
    if let Some(p) = problem(e) {
        out.push(sentence(p, e, From::Entry));
    }
    out
}

fn same_unit(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim().to_lowercase(), b.trim().to_lowercase());
    !a.is_empty() && (a == b || a.trim_end_matches('s') == b.trim_end_matches('s'))
}

fn task(e: &Entry, done: &[&Reading], ctx: &Context) -> Vec<Sentence> {
    let mut out = Vec::new();
    if let Some(j) = job(e, ctx).filter(|j| !j.title.trim().is_empty()) {
        out.push(sentence(format!("The job was “{}”.", j.title.trim()), e, From::Record));
    }
    for t in &ctx.targets {
        if done.iter().any(|r| r.unit.as_deref().is_some_and(|u| same_unit(u, &t.unit))) {
            let per = t.per.as_deref().map(|p| format!(" {p}")).unwrap_or_default();
            out.push(sentence(format!("My target was {} {}{per}.", t.goal, t.unit.trim()), e, From::Record));
            break;
        }
    }
    if let Some(l) = list(e, ctx) {
        let name = l.name.trim();
        let text = match (l.waiting, l.target_weeks) {
            (Some(n), Some(w)) => {
                Some(format!("The “{name}” list had {n} patients waiting against a {w}-week target."))
            }
            (Some(n), None) => Some(format!("The “{name}” list had {n} patients waiting.")),
            (None, Some(w)) => Some(format!("The “{name}” list works to a {w}-week target.")),
            (None, None) => None,
        };
        if let Some(t) = text {
            out.push(sentence(t, e, From::Record));
        }
    }
    out
}

fn result(e: &Entry, done: &[&Reading]) -> Vec<Sentence> {
    let mut out = Vec::new();
    if let Some(o) = e.reading.outcome.as_deref().filter(|o| !o.trim().is_empty())
        && !e.reading.negated
    {
        out.push(sentence(result_text(o), e, From::Entry));
    }
    for r in done {
        let Some(q) = r.quantity.filter(|q| q.is_finite() && *q >= 0.0) else { continue };
        let done_word = r.verb.as_deref().map(participle).unwrap_or_else(|| "done".into());
        match r.of_total.filter(|t| t.is_finite() && *t > 0.0) {
            Some(total) => {
                let pct = (q / total * 100.0).round();
                out.push(sentence(
                    format!("{}% of the {} were {done_word} ({} of {}).", num(pct), of_unit(r), num(q), num(total)),
                    e,
                    From::Entry,
                ));
            }
            None => {
                if let Some(w) = what(r) {
                    out.push(sentence(format!("{} {done_word}.", capital(&w)), e, From::Entry));
                }
            }
        }
    }
    out
}

/// Draft a story from entries. Each entry must have work that happened;
/// the parts of an entry that did not happen are left out. Entries go
/// oldest first.
pub fn draft(entries: &[&Entry], ctx: &Context) -> Result<Draft, String> {
    if entries.is_empty() {
        return Err("Pick at least one entry.".into());
    }
    if entries.len() > MAX_ENTRIES {
        return Err(format!("A story can draw on up to {MAX_ENTRIES} entries."));
    }
    let mut list: Vec<&Entry> = entries.to_vec();
    list.sort_by(|a, b| a.day.cmp(&b.day).then(a.created_at.cmp(&b.created_at)));
    let mut d = Draft::default();
    for e in &list {
        let done = totals::clauses(e);
        if done.is_empty() {
            return Err(if e.archived {
                "An archived entry can't back a story. Bring it back first.".into()
            } else {
                "That entry records work that did not happen, so it can't back a story.".into()
            });
        }
        d.situation.extend(situation(e, &done, ctx));
        d.task.extend(task(e, &done, ctx));
        let mixed = done.len() < 1 + e.reading.more.len();
        let action = if mixed { action_from_readings(e, &done) } else { action_text(e) };
        if let Some(a) = action {
            d.action.push(sentence(a, e, From::Entry));
        }
        d.result.extend(result(e, &done));
        for r in &done {
            d.competencies.extend(r.competencies.iter().copied());
            d.ksf.extend(r.ksf.iter().cloned());
        }
    }
    for part in [&mut d.situation, &mut d.task] {
        // The same job or list twice says nothing new.
        let mut seen = Vec::new();
        part.retain(|s| {
            let fresh = !seen.contains(&s.text);
            seen.push(s.text.clone());
            fresh
        });
    }
    d.competencies.sort();
    d.competencies.dedup();
    sort_ksf(&mut d.ksf);
    d.ksf.dedup();
    let first = &list[0];
    let mut title: String = first.text.trim().chars().take(80).collect();
    if first.text.trim().chars().count() > 80 {
        title = format!("{}…", title.trim_end());
    }
    d.title = title;
    Ok(d)
}

impl Draft {
    pub fn into_story(self, id: String, entry_ids: Vec<String>, now: Timestamp) -> Story {
        let mut s = Story {
            id,
            title: self.title,
            entry_ids,
            situation: self.situation,
            task: self.task,
            action: self.action,
            result: self.result,
            competencies: self.competencies,
            ksf: self.ksf,
            confirmed: false,
            questions: Vec::new(),
            created_at: now,
            updated_at: now,
            revision: 1,
            extra: Default::default(),
        };
        s.tidy();
        s
    }
}

/// A checker finding and where in the story it is: "title", "action.0".
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Located {
    pub at: String,
    #[serde(flatten)]
    pub finding: crate::checker::Finding,
}

/// Run the checker over every piece of text, the same way as Log done:
/// Check stops with every finding, Mask replaces each one, Keep saves as
/// typed. Nothing changes unless all of it passes.
pub fn screen(story: &mut Story, choice: super::Choice, year: i32) -> Result<(), Vec<Located>> {
    let mut found = Vec::new();
    let mut fixed = Vec::new();
    for (at, text) in story.texts_mut() {
        match super::screen(text, choice, year) {
            Ok(t) => fixed.push((at, t)),
            Err(fs) => found.extend(fs.into_iter().map(|finding| Located { at: at.clone(), finding })),
        }
    }
    if !found.is_empty() {
        return Err(found);
    }
    for ((_, text), (_, t)) in story.texts_mut().into_iter().zip(fixed) {
        *text = t;
    }
    story.tidy();
    Ok(())
}

/// The user's answer to one of the story's questions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Answer {
    /// Words for a missing part, or what the user did themselves.
    Text { text: String },
    /// "I did all of it": change "we" to "I" in that entry's sentences.
    AllMine,
}

/// Answer a question. A missing part gets the user's words. A "we"
/// question either replaces that entry's "we" actions with the user's words
/// (keeping the link; a "we" result stays as written, as the team's result),
/// or, for "I did all of it", turns that entry's "we" to "I". Any answer
/// makes the story unconfirmed again.
pub fn answer(story: &mut Story, question: &str, answer: Answer) -> Result<(), String> {
    let q =
        story.questions.iter().find(|q| q.id == question).cloned().ok_or("That question has already been answered.")?;
    match (&q.entry_id, answer) {
        (None, Answer::Text { text }) => {
            let text = text.trim();
            if text.is_empty() {
                return Err("Type an answer first.".into());
            }
            story.part_mut(q.part).push(Sentence {
                text: stop(text),
                entry_id: None,
                from: From::You,
                we: has_we(text),
            });
        }
        (None, Answer::AllMine) => return Err("That question needs your words.".into()),
        (Some(e), Answer::Text { text }) => {
            let text = text.trim();
            if text.is_empty() {
                return Err("Type what you did first.".into());
            }
            // The first "we" action becomes the answer; the others go.
            let at = story.action.iter().position(|s| s.we && s.entry_id.as_ref() == Some(e));
            let mine = Sentence { text: stop(text), entry_id: Some(e.clone()), from: From::You, we: false };
            match at {
                Some(i) => story.action[i] = mine,
                None => story.action.push(mine),
            }
            let mut i = 0;
            story.action.retain(|s| {
                i += 1;
                Some(i - 1) == at || !(s.we && s.entry_id.as_ref() == Some(e))
            });
            for s in story.result.iter_mut().filter(|s| s.entry_id.as_ref() == Some(e)) {
                s.we = false;
            }
        }
        (Some(e), Answer::AllMine) => {
            for p in Part::ALL {
                for s in story.part_mut(p).iter_mut().filter(|s| s.we && s.entry_id.as_ref() == Some(e)) {
                    s.text = we_to_i(&s.text);
                    s.we = false;
                }
            }
        }
    }
    story.confirmed = false;
    story.tidy();
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use jiff::civil::{Date, date};

    use super::*;
    use crate::worklog::{Source, read};

    fn entry(n: usize, day: Date, text: &str) -> Entry {
        let at: Timestamp = "2026-11-04T09:00:00Z".parse().unwrap();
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

    fn texts(s: &[Sentence]) -> Vec<&str> {
        s.iter().map(|s| s.text.as_str()).collect()
    }

    fn ctx() -> Context {
        Context {
            jobs: vec![Job {
                id: "t1".into(),
                title: "Fill the Tuesday gaps".into(),
                site: "Example Site North".into(),
            }],
            lists: vec![List {
                id: "l1".into(),
                name: "Example ENT".into(),
                clinic: "ENT".into(),
                site: "Example Site North".into(),
                waiting: Some(240),
                target_weeks: Some(18),
            }],
            targets: vec![Target { goal: 15, unit: "cancellation slots".into(), per: Some("a week".into()) }],
        }
    }

    #[test]
    fn all_four_parts_from_one_strong_entry() {
        let mut e =
            entry(1, date(2026, 11, 2), "Filled 14 of 16 cancellation slots for Example ENT, so no RTT breaches");
        e.source = Some(Source { kind: SourceKind::ClinicSlots, id: "slots:l1:2026-11-02".into(), items: vec![] });
        let d = draft(&[&e], &ctx()).unwrap();
        assert_eq!(
            texts(&d.situation),
            [
                "This was for the “Example ENT” list (ENT, Example Site North).",
                "There were 16 cancellation slots.",
                "The risk was RTT breaches."
            ]
        );
        assert_eq!(
            texts(&d.task),
            [
                "My target was 15 cancellation slots a week.",
                "The “Example ENT” list had 240 patients waiting against a 18-week target."
            ]
        );
        assert_eq!(texts(&d.action), ["I filled 14 of 16 cancellation slots for Example ENT."]);
        assert_eq!(texts(&d.result), ["No RTT breaches.", "88% of the cancellation slots were filled (14 of 16)."]);
        let all: Vec<&Sentence> = [&d.situation, &d.task, &d.action, &d.result].into_iter().flatten().collect();
        assert!(all.iter().all(|s| s.entry_id.as_deref() == Some("e1")), "every sentence links its entry");
        assert!(d.competencies.contains(&Competency::Pressure));
        let s = d.into_story("s1".into(), vec!["e1".into()], e.created_at);
        assert!(s.questions.is_empty(), "{:?}", s.questions);
        assert_eq!(s.validate(), Ok(()));
    }

    #[test]
    fn missing_parts_become_questions_and_nothing_is_made_up() {
        let e = entry(1, date(2026, 11, 2), "Chased the supplier");
        let s = draft(&[&e], &Context::default()).unwrap().into_story("s".into(), vec!["e1".into()], e.created_at);
        assert!(s.situation.is_empty() && s.task.is_empty() && s.result.is_empty());
        assert_eq!(texts(&s.action), ["I chased the supplier."]);
        let q: Vec<(&str, &str)> = s.questions.iter().map(|q| (q.id.as_str(), q.text.as_str())).collect();
        assert_eq!(
            q,
            [
                ("missing:situation", "Where was this, and what was the problem?"),
                ("missing:task", "What were you asked to do, or what needed to happen?"),
                ("missing:result", "What changed because of this?"),
            ]
        );
    }

    #[test]
    fn answers_fill_the_gaps_in_the_users_words() {
        let e = entry(1, date(2026, 11, 2), "Chased the supplier");
        let mut s = draft(&[&e], &Context::default()).unwrap().into_story("s".into(), vec!["e1".into()], e.created_at);
        s.confirmed = true;
        answer(&mut s, "missing:result", Answer::Text { text: "the order came two days early".into() }).unwrap();
        assert_eq!(s.result[0].text, "the order came two days early.");
        assert_eq!((s.result[0].from, s.result[0].entry_id.as_deref()), (From::You, None));
        assert!(!s.confirmed, "an answer needs a fresh read-through");
        assert!(!s.questions.iter().any(|q| q.id == "missing:result"));
        assert!(answer(&mut s, "missing:result", Answer::Text { text: "again".into() }).is_err());
        assert!(answer(&mut s, "missing:task", Answer::Text { text: "  ".into() }).is_err());
        assert!(answer(&mut s, "missing:task", Answer::AllMine).is_err());
        assert_eq!(s.validate(), Ok(()));
    }

    #[test]
    fn we_stays_we_until_the_user_says_what_they_did() {
        let e = entry(1, date(2026, 11, 2), "We cleared the referral backlog for our team, so no breaches");
        let base = draft(&[&e], &Context::default()).unwrap().into_story("s".into(), vec!["e1".into()], e.created_at);
        assert_eq!(texts(&base.action), ["We cleared the referral backlog for our team."]);
        assert!(base.action[0].we);
        let q: Vec<&str> = base.questions.iter().map(|q| q.id.as_str()).collect();
        assert!(q.contains(&"we:e1"), "{q:?}");
        assert_eq!(base.questions.iter().find(|q| q.id == "we:e1").unwrap().text, "What did you do yourself?");

        let mut mine = base.clone();
        answer(&mut mine, "we:e1", Answer::AllMine).unwrap();
        assert_eq!(texts(&mine.action), ["I cleared the referral backlog for my team."]);
        assert!(!mine.questions.iter().any(|q| q.id.starts_with("we:")));

        let mut own = base.clone();
        answer(&mut own, "we:e1", Answer::Text { text: "I sorted the oldest 40 referrals myself".into() }).unwrap();
        assert_eq!(texts(&own.action), ["I sorted the oldest 40 referrals myself."]);
        assert_eq!(own.action[0].entry_id.as_deref(), Some("e1"), "the answer keeps the link");
        assert_eq!(own.action[0].from, From::You);
        assert!(!own.questions.iter().any(|q| q.id.starts_with("we:")));
        assert!(base.situation.iter().all(|s| !s.we), "setting words wait on nothing");
    }

    #[test]
    fn we_to_i_keeps_case_and_grammar() {
        assert_eq!(we_to_i("We were short, so we're booking ours"), "I was short, so I'm booking mine");
        assert_eq!(we_to_i("Our team and us"), "My team and me");
        assert_eq!(we_to_i("we’ve done it ourselves"), "I've done it myself");
        assert_eq!(we_to_i("Weekly wellbeing"), "Weekly wellbeing", "whole words only");
        assert!(has_we("We filled") && has_we("for our team") && !has_we("weekly") && !has_we("US clinic"));
    }

    #[test]
    fn work_not_done_is_left_out_and_cannot_back_a_story() {
        let none = entry(1, date(2026, 11, 2), "Couldn't book the interpreter for Friday");
        assert!(draft(&[&none], &Context::default()).is_err());
        let mixed = entry(2, date(2026, 11, 2), "Couldn't book 3 patients but chased 2 POs");
        let d = draft(&[&mixed], &Context::default()).unwrap();
        assert_eq!(texts(&d.action), ["I chased 2 purchase orders."]);
        assert!(texts(&d.result).iter().all(|t| !t.contains("book")), "{:?}", texts(&d.result));
        let mut gone = entry(3, date(2026, 11, 2), "Chased 2 POs");
        gone.archived = true;
        assert!(draft(&[&gone], &Context::default()).unwrap_err().contains("archived"));
        assert!(draft(&[], &Context::default()).is_err());
    }

    #[test]
    fn several_entries_go_oldest_first_and_jobs_are_quoted() {
        let mut a = entry(1, date(2026, 11, 3), "Booked 6 patients into the Tuesday gaps");
        a.source = Some(Source { kind: SourceKind::Task, id: "task:t1".into(), items: vec!["task:t1".into()] });
        let b = entry(2, date(2026, 11, 1), "Validated 40 RTT pathways");
        let d = draft(&[&a, &b], &ctx()).unwrap();
        assert_eq!(texts(&d.action), ["I validated 40 RTT pathways.", "I booked 6 patients into the Tuesday gaps."]);
        assert_eq!(d.action[0].entry_id.as_deref(), Some("e2"));
        assert_eq!(texts(&d.task), ["The job was “Fill the Tuesday gaps”."]);
        assert_eq!(texts(&d.situation), ["This was at Example Site North."]);
        assert_eq!(d.title, "Validated 40 RTT pathways");
        assert!(texts(&d.result).contains(&"40 pathways validated."), "{:?}", texts(&d.result));
    }

    #[test]
    fn the_checker_runs_over_every_sentence() {
        let e = entry(1, date(2026, 11, 2), "Chased 2 POs");
        let mut s = draft(&[&e], &Context::default()).unwrap().into_story("s".into(), vec!["e1".into()], e.created_at);
        s.result.push(Sentence { text: "Rang 07700 900123 back.".into(), entry_id: None, from: From::You, we: false });
        let before = s.clone();
        let found = screen(&mut s, crate::worklog::Choice::Check, 2026).unwrap_err();
        assert_eq!(found[0].at, "result.1");
        assert_eq!(s, before, "nothing changes on Check");
        screen(&mut s, crate::worklog::Choice::Mask, 2026).unwrap();
        assert!(!s.result[1].text.contains("07700"), "{}", s.result[1].text);
        let mut kept = before.clone();
        screen(&mut kept, crate::worklog::Choice::Keep, 2026).unwrap();
        assert_eq!(kept.result[1].text, before.result[1].text);
    }

    #[test]
    fn validation_keeps_links_honest() {
        let e = entry(1, date(2026, 11, 2), "Chased 2 POs");
        let mut s = draft(&[&e], &Context::default()).unwrap().into_story("s".into(), vec!["e1".into()], e.created_at);
        assert_eq!(s.validate(), Ok(()));
        s.action[0].entry_id = Some("e9".into());
        assert!(s.validate().is_err());
        s.action[0].entry_id = None;
        assert!(s.validate().is_err(), "a drafted sentence must point at its entry");
        s.action[0].from = From::You;
        assert_eq!(s.validate(), Ok(()));
        s.title = " ".into();
        assert!(s.validate().is_err());
        s.title = "x".repeat(MAX_TITLE + 1);
        assert!(s.validate().is_err());
        s.title = "ok".into();
        s.ksf = vec!["nope".into()];
        assert!(s.validate().is_err());
    }
}
