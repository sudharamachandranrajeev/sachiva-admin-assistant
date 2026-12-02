//! The word lists, compiled in from `data/*.toml` and turned into matchers
//! once, on first use.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

use aho_corasick::{AhoCorasick, AhoCorasickBuilder, MatchKind};
use regex::Regex;
use serde::Deserialize;

use super::{ActivityType, Competency, ScopeLevel};

const VERBS: &str = include_str!("data/verbs.toml");
const OBJECTS: &str = include_str!("data/objects.toml");
const WORDS: &str = include_str!("data/words.toml");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupFile {
    #[serde(default)]
    competencies: Vec<Competency>,
    #[serde(default)]
    ksf: Vec<String>,
    #[serde(default)]
    also: Vec<ActivityType>,
    verbs: Vec<String>,
    #[serde(default)]
    extra: BTreeMap<String, Vec<Competency>>,
}

#[derive(Deserialize)]
struct ObjectsFile {
    object: Vec<ObjectFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ObjectFile {
    unit: String,
    #[serde(rename = "type")]
    activity: Option<ActivityType>,
    #[serde(default)]
    competencies: Vec<Competency>,
    #[serde(default)]
    ksf: Vec<String>,
    phrases: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WordsFile {
    outcome_cues: Vec<String>,
    positive: Vec<String>,
    negative: Vec<String>,
    flip: Vec<String>,
    negators: Vec<String>,
    measures: Vec<String>,
    durations: Vec<String>,
    not_units: Vec<String>,
    before_verb: Vec<String>,
    competency_cue: Vec<CueFile>,
    scope: Vec<ScopeFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CueFile {
    competency: Competency,
    words: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScopeFile {
    level: ScopeLevel,
    pattern: String,
}

/// Defaults that come with an activity type.
#[derive(Debug, Default)]
pub(super) struct TypeInfo {
    pub competencies: Vec<Competency>,
    pub ksf: Vec<String>,
    pub also: Vec<ActivityType>,
}

#[derive(Debug, Clone)]
pub(super) struct VerbInfo {
    pub base: String,
    /// `None` for generic verbs, which take their object's type.
    pub activity: Option<ActivityType>,
    pub extra: Vec<Competency>,
}

#[derive(Debug, Clone)]
pub(super) struct ObjectInfo {
    pub unit: String,
    pub activity: Option<ActivityType>,
    pub competencies: Vec<Competency>,
    pub ksf: Vec<String>,
}

pub(super) struct Lexicon {
    pub verbs: AhoCorasick,
    /// One per verb pattern.
    pub verb_info: Vec<VerbInfo>,
    pub objects: AhoCorasick,
    /// One per object pattern.
    pub object_info: Vec<ObjectInfo>,
    /// Every object phrase, to tell "weekly report" (noun) from "report" (verb).
    pub object_phrases: HashSet<String>,
    pub types: HashMap<ActivityType, TypeInfo>,
    pub outcome_cues: Vec<String>,
    pub positive: Vec<String>,
    pub negative: Vec<String>,
    pub flip: HashSet<String>,
    pub negators: Vec<String>,
    pub measures: HashSet<String>,
    pub durations: HashSet<String>,
    pub not_units: HashSet<String>,
    pub before_verb: HashSet<String>,
    pub cues: Vec<(Competency, Vec<String>)>,
    pub scope: Vec<(ScopeLevel, Regex)>,
    /// A verb's base form to its spec in `verbs.toml`, for the past tense
    /// and participle: "send" to "send|sent".
    pub verb_spec: HashMap<String, String>,
}

pub(super) static LEXICON: LazyLock<Lexicon> = LazyLock::new(|| build().expect("work-log word lists"));

fn matcher(patterns: &[String]) -> Result<AhoCorasick, String> {
    AhoCorasickBuilder::new()
        .ascii_case_insensitive(true)
        .match_kind(MatchKind::LeftmostLongest)
        .build(patterns)
        .map_err(|e| e.to_string())
}

pub(super) fn build() -> Result<Lexicon, String> {
    let groups: BTreeMap<String, GroupFile> = toml::from_str(VERBS).map_err(|e| format!("verbs.toml: {e}"))?;
    let mut types = HashMap::new();
    let mut verb_patterns = Vec::new();
    let mut verb_info = Vec::new();
    let mut seen: HashMap<String, Option<ActivityType>> = HashMap::new();
    let mut past_of = HashMap::new();
    for (name, group) in groups {
        let activity = if name == "generic" {
            None
        } else {
            Some(ActivityType::from_id(&name).ok_or_else(|| format!("verbs.toml: unknown type [{name}]"))?)
        };
        for k in &group.ksf {
            if !super::valid_ksf(k) {
                return Err(format!("verbs.toml: [{name}] unknown KSF {k}"));
            }
        }
        let base_of = |spec: &str| spec.split('|').next().unwrap_or_default().trim().replace('+', "").to_lowercase();
        for key in group.extra.keys() {
            if !group.verbs.iter().any(|v| base_of(v) == *key) {
                return Err(format!("verbs.toml: [{name}] extra for unknown verb {key}"));
            }
        }
        for spec in &group.verbs {
            let base = base_of(spec);
            past_of.entry(base.clone()).or_insert_with(|| spec.clone());
            let extra = group.extra.get(&base).cloned().unwrap_or_default();
            for form in forms(spec) {
                match seen.get(&form) {
                    Some(a) if *a == activity => continue,
                    Some(a) => {
                        return Err(format!("verbs.toml: \"{form}\" is in both {a:?} and {activity:?}"));
                    }
                    None => {}
                }
                seen.insert(form.clone(), activity);
                verb_patterns.push(form);
                verb_info.push(VerbInfo { base: base.clone(), activity, extra: extra.clone() });
            }
        }
        if let Some(a) = activity {
            types.insert(a, TypeInfo { competencies: group.competencies, ksf: group.ksf, also: group.also });
        }
    }

    let objects: ObjectsFile = toml::from_str(OBJECTS).map_err(|e| format!("objects.toml: {e}"))?;
    let mut object_patterns = Vec::new();
    let mut object_info = Vec::new();
    let mut object_phrases = HashSet::new();
    for o in objects.object {
        for k in &o.ksf {
            if !super::valid_ksf(k) {
                return Err(format!("objects.toml: {} unknown KSF {k}", o.unit));
            }
        }
        let info = ObjectInfo { unit: o.unit.clone(), activity: o.activity, competencies: o.competencies, ksf: o.ksf };
        for phrase in &o.phrases {
            let phrase = phrase.trim().to_lowercase();
            for p in [phrase.clone(), plural_phrase(&phrase)] {
                if object_phrases.insert(p.clone()) {
                    object_patterns.push(p);
                    object_info.push(info.clone());
                }
            }
        }
    }

    let words: WordsFile = toml::from_str(WORDS).map_err(|e| format!("words.toml: {e}"))?;
    let mut scope = Vec::new();
    for s in words.scope {
        scope.push((s.level, Regex::new(&s.pattern).map_err(|e| format!("words.toml scope: {e}"))?));
    }
    // Longest cue first, so "so that" is found before "so".
    let mut outcome_cues = words.outcome_cues;
    outcome_cues.sort_by_key(|c| std::cmp::Reverse(c.len()));
    Ok(Lexicon {
        verbs: matcher(&verb_patterns)?,
        verb_info,
        objects: matcher(&object_patterns)?,
        object_info,
        object_phrases,
        types,
        outcome_cues,
        positive: words.positive,
        negative: words.negative,
        flip: words.flip.into_iter().collect(),
        negators: words.negators,
        measures: words.measures.into_iter().collect(),
        durations: words.durations.into_iter().collect(),
        not_units: words.not_units.into_iter().collect(),
        before_verb: words.before_verb.into_iter().collect(),
        cues: words.competency_cue.into_iter().map(|c| (c.competency, c.words)).collect(),
        scope,
        verb_spec: past_of,
    })
}

fn is_vowel(c: char) -> bool {
    matches!(c, 'a' | 'e' | 'i' | 'o' | 'u')
}

fn syllables(word: &str) -> usize {
    let mut n = 0;
    let mut prev = false;
    for c in word.chars() {
        let v = is_vowel(c) || c == 'y';
        if v && !prev {
            n += 1;
        }
        prev = v;
    }
    n
}

/// A one-syllable word ending consonant-vowel-consonant doubles its last
/// letter: plan, planned, planning.
fn doubles(word: &str) -> bool {
    let c: Vec<char> = word.chars().collect();
    let n = c.len();
    n >= 3
        && syllables(word) == 1
        && !is_vowel(c[n - 3])
        && is_vowel(c[n - 2])
        && !is_vowel(c[n - 1])
        && !matches!(c[n - 1], 'w' | 'x' | 'y')
}

fn third_person(w: &str) -> String {
    let c: Vec<char> = w.chars().collect();
    let n = c.len();
    if ["s", "x", "z", "ch", "sh", "o"].iter().any(|e| w.ends_with(e)) {
        format!("{w}es")
    } else if n >= 2 && c[n - 1] == 'y' && !is_vowel(c[n - 2]) {
        format!("{}ies", &w[..w.len() - 1])
    } else {
        format!("{w}s")
    }
}

fn past(w: &str) -> String {
    let c: Vec<char> = w.chars().collect();
    let n = c.len();
    if w.ends_with('e') {
        format!("{w}d")
    } else if n >= 2 && c[n - 1] == 'y' && !is_vowel(c[n - 2]) {
        format!("{}ied", &w[..w.len() - 1])
    } else if doubles(w) {
        format!("{w}{}ed", c[n - 1])
    } else {
        format!("{w}ed")
    }
}

fn gerund(w: &str, double: bool) -> String {
    let c: Vec<char> = w.chars().collect();
    let n = c.len();
    if let Some(stem) = w.strip_suffix("ie") {
        format!("{stem}ying")
    } else if w.ends_with('e') && !w.ends_with("ee") && !w.ends_with("ye") && !w.ends_with("oe") && n > 2 {
        format!("{}ing", &w[..w.len() - 1])
    } else if double {
        format!("{w}{}ing", c[n - 1])
    } else {
        format!("{w}ing")
    }
}

/// Every form of a verb spec: "book" gives book, books, booked, booking;
/// "ring|rang|rung" gives ring, rings, rang, rung, ringing; "chase up" gives
/// chase up, chases up, chased up, chasing up.
pub(super) fn forms(spec: &str) -> Vec<String> {
    let parts: Vec<String> = spec.split('|').map(|p| p.trim().to_lowercase()).collect();
    // The word that changes: the one marked with +, or the first.
    let words: Vec<&str> = parts[0].split(' ').collect();
    let at = words.iter().position(|w| w.starts_with('+')).unwrap_or(0);
    let head = words[at].trim_start_matches('+').to_string();
    let with = |form: String| {
        let mut w: Vec<String> = words.iter().map(|w| w.trim_start_matches('+').to_string()).collect();
        w[at] = form;
        w.join(" ")
    };
    let base = with(head.clone());
    let irregular: Vec<String> = parts[1..].to_vec();
    let doubled_past = irregular
        .iter()
        .any(|f| f.split(' ').any(|f| head.chars().last().is_some_and(|l| f == format!("{head}{l}ed"))));
    let mut out = vec![base, with(third_person(&head))];
    if irregular.is_empty() {
        out.push(with(past(&head)));
    } else {
        out.extend(irregular);
    }
    out.push(with(gerund(&head, doubled_past || doubles(&head))));
    let mut unique = Vec::new();
    for f in out {
        if !unique.contains(&f) {
            unique.push(f);
        }
    }
    unique
}

/// The past tense of a verb spec: "book" gives "booked", "deal with|dealt
/// with" gives "dealt with", "chase up" gives "chased up".
pub(super) fn past_form(spec: &str) -> String {
    let parts: Vec<String> = spec.split('|').map(|p| p.trim().to_lowercase()).collect();
    if let Some(irregular) = parts.get(1) {
        return irregular.clone();
    }
    let words: Vec<String> = parts[0].split(' ').map(str::to_owned).collect();
    let at = words.iter().position(|w| w.starts_with('+')).unwrap_or(0);
    let mut out: Vec<String> = words.iter().map(|w| w.trim_start_matches('+').to_owned()).collect();
    out[at] = past(&out[at]);
    out.join(" ")
}

/// The participle of a verb spec: "write|wrote|written" gives "written",
/// "send|sent" gives "sent", "fill" gives "filled".
pub(super) fn participle_form(spec: &str) -> String {
    match spec.split('|').map(|p| p.trim().to_lowercase()).nth(2) {
        Some(p) => p,
        None => past_form(spec),
    }
}

fn spec_of(base: &str) -> String {
    let base = base.trim().to_lowercase();
    LEXICON.verb_spec.get(&base).cloned().unwrap_or(base)
}

/// The past tense of a base form the reader gave, for sentences such as
/// "Filled 180 cancellation slots in 2026".
pub(super) fn past_tense(base: &str) -> String {
    past_form(&spec_of(base))
}

/// The participle of a base form the reader gave: "14 slots filled".
pub(super) fn participle(base: &str) -> String {
    participle_form(&spec_of(base))
}

/// Words that point at a problem: "breach", "backlog", "delayed".
pub(super) fn negative_words() -> &'static [String] {
    &LEXICON.negative
}

/// Words that turn a problem round: "no breaches", "avoided delays".
pub(super) fn is_flip(word: &str) -> bool {
    LEXICON.flip.contains(&word.to_lowercase())
}

/// Whether `word` is a form of a known verb, so "Filled 3 slots" can become
/// "I filled 3 slots".
pub(super) fn is_verb_form(word: &str) -> bool {
    static FIRST: LazyLock<HashSet<String>> = LazyLock::new(|| {
        LEXICON
            .verb_spec
            .values()
            .flat_map(|s| forms(s))
            .filter_map(|f| f.split(' ').next().map(str::to_owned))
            .collect()
    });
    FIRST.contains(&word.to_lowercase())
}

fn plural(word: &str) -> String {
    let c: Vec<char> = word.chars().collect();
    let n = c.len();
    if ["ss", "ch", "sh", "x", "z"].iter().any(|e| word.ends_with(e)) {
        format!("{word}es")
    } else if word.ends_with('s') || !word.chars().last().is_some_and(|c| c.is_alphabetic()) {
        word.to_string()
    } else if n >= 2 && c[n - 1] == 'y' && !is_vowel(c[n - 2]) {
        format!("{}ies", &word[..word.len() - 1])
    } else {
        format!("{word}s")
    }
}

fn plural_phrase(phrase: &str) -> String {
    match phrase.rsplit_once(' ') {
        Some((head, last)) => format!("{head} {}", plural(last)),
        None => plural(phrase),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_lists_load_and_are_large_enough() {
        let lex = build().unwrap();
        let bases: HashSet<&str> = lex.verb_info.iter().map(|v| v.base.as_str()).collect();
        assert!(bases.len() >= 300, "only {} verbs", bases.len());
        assert!(lex.object_phrases.len() >= 300, "only {} object phrases", lex.object_phrases.len());
        for t in ActivityType::ALL {
            if t != ActivityType::Other {
                let info = &lex.types[&t];
                assert!(!info.competencies.is_empty() && !info.ksf.is_empty(), "{t:?} needs defaults");
            }
        }
    }

    #[test]
    fn verb_forms() {
        assert_eq!(forms("book"), ["book", "books", "booked", "booking"]);
        assert_eq!(forms("plan"), ["plan", "plans", "planned", "planning"]);
        assert_eq!(forms("chase up"), ["chase up", "chases up", "chased up", "chasing up"]);
        assert_eq!(forms("ring|rang|rung"), ["ring", "rings", "rang", "rung", "ringing"]);
        assert_eq!(forms("query"), ["query", "queries", "queried", "querying"]);
        assert_eq!(forms("submit|submitted"), ["submit", "submits", "submitted", "submitting"]);
        assert_eq!(forms("fix"), ["fix", "fixes", "fixed", "fixing"]);
        assert_eq!(forms("do|did|done"), ["do", "does", "did", "done", "doing"]);
        assert_eq!(forms("cut|cut"), ["cut", "cuts", "cutting"]);
        assert_eq!(forms("trial|trialled|trialed"), ["trial", "trials", "trialled", "trialed", "trialling"]);
        assert_eq!(forms("key"), ["key", "keys", "keyed", "keying"]);
        assert_eq!(forms("swap"), ["swap", "swaps", "swapped", "swapping"]);
        assert_eq!(forms("audit"), ["audit", "audits", "audited", "auditing"]);
        assert_eq!(forms("risk +assess"), ["risk assess", "risk assesses", "risk assessed", "risk assessing"]);
    }

    #[test]
    fn past_tenses() {
        assert_eq!(past_form("book"), "booked");
        assert_eq!(past_form("deal with|dealt with"), "dealt with");
        assert_eq!(past_form("chase up"), "chased up");
        assert_eq!(past_form("risk +assess"), "risk assessed");
        assert_eq!(past_tense("fill"), "filled");
        assert_eq!(past_tense("send"), "sent");
        assert_eq!(past_tense("validate"), "validated");
        assert_eq!(past_tense("unknownverb"), "unknownverbed");
        assert_eq!(participle("write"), "written");
        assert_eq!(participle("send"), "sent");
        assert_eq!(participle("fill"), "filled");
        assert!(is_verb_form("Filled") && is_verb_form("chased") && is_verb_form("rang"));
        assert!(!is_verb_form("the") && !is_verb_form("we"));
    }

    #[test]
    fn plurals() {
        assert_eq!(plural_phrase("cancellation slot"), "cancellation slots");
        assert_eq!(plural_phrase("query"), "queries");
        assert_eq!(plural_phrase("inbox"), "inboxes");
        assert_eq!(plural_phrase("case notes"), "case notes");
        assert_eq!(plural_phrase("1:1"), "1:1");
        assert_eq!(plural_phrase("near miss"), "near misses");
    }
}
