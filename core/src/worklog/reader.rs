//! The rule reader. It splits an entry into sentences and clauses, finds the
//! verb and its object from the word lists, then the quantity, outcome, time
//! and scope. It is a guess: it never fails, and the user can fix every part.

use std::collections::HashMap;
use std::sync::LazyLock;

use jiff::ToSpan;
use jiff::civil::{Date, Weekday};
use regex::Regex;

use super::lexicon::{LEXICON, Lexicon};
use super::{ActivityType, Learned, Polarity, Reading};

/// A word or number, by byte range in the lower-cased text.
#[derive(Debug, Clone)]
struct Token {
    start: usize,
    end: usize,
    text: String,
}

#[derive(Debug, Clone, Copy)]
struct Hit {
    start: usize,
    end: usize,
    /// Pattern index into the lexicon's info table.
    index: usize,
}

static WORD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"£?[\p{L}\p{N}]+(?:['.,:/\-][\p{L}\p{N}]+)*%?").expect("word pattern"));
static SENTENCE_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[.!?]+(?:\s+|$)|\n+").expect("sentence"));
static CLAUSE_BREAK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r";\s*|,\s+(?:and then\s+|and\s+|then\s+|but\s+)?|\s+(?:and then|then|and|plus|as well as|but)\s+")
        .expect("clause")
});
static DIGITS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:\d{1,3}(?:,\d{3})+|\d+)(?:\.\d+)?$").expect("digits"));
static MONEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^£(\d{1,3}(?:,\d{3})+|\d+)(\.\d+)?(k|m)?$").expect("money"));
static PERCENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+(?:\.\d+)?)%$").expect("percent"));
static FRACTION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+)/(\d+)$").expect("fraction"));
static RANGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+)-(\d+)$").expect("range"));
static CLOCK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\d{1,2}(?::\d{2}|(?:[.:]\d{2})?(?:am|pm))$").expect("clock"));
/// "14.30": a time only after a word such as "at" or "by".
static CLOCK_DOT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:[01]?\d|2[0-3])\.[0-5]\d$").expect("clock with a dot"));

/// Words before a number that make it a reference, not an amount: "ref
/// 12345", "ward 7", "NHS number 943…".
const ID_WORDS: [&str; 19] = [
    "ref",
    "reference",
    "refs",
    "id",
    "number",
    "nhs",
    "hcn",
    "mrn",
    "crn",
    "invoice",
    "ticket",
    "ext",
    "extension",
    "room",
    "ward",
    "bed",
    "account",
    "badge",
    "code",
];
/// Words before a year: "in 2026", "since 2019".
const YEAR_WORDS: [&str; 8] = ["in", "since", "during", "from", "until", "till", "of", "year"];
/// Words before a time: "by 14.30", "from 9.15".
const TIME_WORDS: [&str; 9] = ["at", "by", "from", "until", "till", "before", "after", "around", "about"];

const ABBREVIATIONS: [&str; 12] = ["dr", "mr", "mrs", "ms", "approx", "appt", "eg", "ie", "etc", "vs", "st", "no"];
const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

fn normalise(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\u{2018}' | '\u{2019}' | '\u{02BC}' => '\'',
            '\u{201C}' | '\u{201D}' => '"',
            '\u{2013}' | '\u{2014}' | '\u{2212}' => '-',
            '\u{00A0}' => ' ',
            c => c,
        })
        .collect()
}

fn tokens(lower: &str, from: usize, to: usize) -> Vec<Token> {
    WORD.find_iter(&lower[from..to])
        .map(|m| Token { start: from + m.start(), end: from + m.end(), text: m.as_str().to_string() })
        .collect()
}

fn is_word(c: Option<char>) -> bool {
    c.is_some_and(char::is_alphanumeric)
}

/// Where `phrase` occurs as whole words in `lower[from..to]`.
fn find_all(lower: &str, phrase: &str, from: usize, to: usize) -> Vec<usize> {
    let mut out = Vec::new();
    if phrase.is_empty() || from >= to {
        return out;
    }
    let hay = &lower[from..to];
    let first = phrase.chars().next().is_some_and(char::is_alphanumeric);
    let last = phrase.chars().last().is_some_and(char::is_alphanumeric);
    let mut i = 0;
    while let Some(p) = hay[i..].find(phrase) {
        let s = i + p;
        let e = s + phrase.len();
        let ok = (!first || !is_word(hay[..s].chars().next_back())) && (!last || !is_word(hay[e..].chars().next()));
        if ok {
            out.push(from + s);
        }
        i = s + hay[s..].chars().next().map_or(1, char::len_utf8);
    }
    out
}

fn find_first(lower: &str, phrase: &str, from: usize, to: usize) -> Option<usize> {
    find_all(lower, phrase, from, to).into_iter().next()
}

fn bounded(lower: &str, start: usize, end: usize) -> bool {
    !is_word(lower[..start].chars().next_back()) && !is_word(lower[end..].chars().next())
}

fn hits(ac: &aho_corasick::AhoCorasick, lower: &str, from: usize, to: usize) -> Vec<Hit> {
    ac.find_iter(&lower[from..to])
        .map(|m| Hit { start: from + m.start(), end: from + m.end(), index: m.pattern().as_usize() })
        .filter(|h| bounded(lower, h.start, h.end))
        .collect()
}

/// Sentence ranges, not split after "Dr." or "approx.".
fn sentences(lower: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0;
    for m in SENTENCE_END.find_iter(lower) {
        let before = lower[start..m.start()].rsplit(|c: char| !c.is_alphanumeric()).next().unwrap_or_default();
        if m.as_str().starts_with('.') && ABBREVIATIONS.contains(&before) {
            continue;
        }
        if lower[start..m.start()].trim().is_empty() {
            start = m.end();
            continue;
        }
        out.push((start, m.start()));
        start = m.end();
    }
    if !lower[start..].trim().is_empty() {
        out.push((start, lower.len()));
    }
    out
}

/// Verbs in a range, leaving out verb-like words that are really the object:
/// in "weekly report sent", "report" is the thing sent.
fn verbs(lex: &Lexicon, lower: &str, from: usize, to: usize) -> Vec<Hit> {
    let toks = tokens(lower, from, to);
    hits(&lex.verbs, lower, from, to)
        .into_iter()
        .filter(|h| {
            let word = &lower[h.start..h.end];
            if !lex.object_phrases.contains(word) {
                return true;
            }
            let before = toks.iter().rev().find(|t| t.end <= h.start);
            match before {
                None => true,
                Some(t) => lex.before_verb.contains(t.text.as_str()),
            }
        })
        .collect()
}

fn objects(lex: &Lexicon, lower: &str, from: usize, to: usize, verb: Option<Hit>) -> Vec<Hit> {
    hits(&lex.objects, lower, from, to)
        .into_iter()
        .filter(|o| verb.is_none_or(|v| o.end <= v.start || o.start >= v.end))
        .collect()
}

fn month(word: &str) -> Option<i8> {
    let w = word.get(..3)?;
    let full = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    let i = MONTHS.iter().position(|m| *m == w)?;
    (full[i].starts_with(word) || word == "sept").then_some(i as i8 + 1)
}

fn small_number(word: &str) -> Option<f64> {
    const ONES: [&str; 20] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: [&str; 8] = ["twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
    if let Some(i) = ONES.iter().position(|w| *w == word) {
        return Some(i as f64);
    }
    if let Some(i) = TENS.iter().position(|w| *w == word) {
        return Some((i as f64 + 2.0) * 10.0);
    }
    // "twenty-three"
    let (t, o) = word.split_once('-')?;
    let t = TENS.iter().position(|w| *w == t)?;
    let o = ONES[1..10].iter().position(|w| *w == o)?;
    Some((t as f64 + 2.0) * 10.0 + o as f64 + 1.0)
}

/// Number words from token `i`: "twenty three", "a dozen", "a couple of",
/// "one hundred and twenty". Returns the value and the next token index.
fn number_words(toks: &[Token], i: usize) -> Option<(f64, usize)> {
    let w = |k: usize| toks.get(k).map(|t| t.text.as_str());
    match (w(i), w(i + 1), w(i + 2)) {
        (Some("half"), Some("a"), Some("dozen")) => return Some((6.0, i + 3)),
        (Some("a" | "an"), Some("dozen"), _) => return Some((12.0, i + 2)),
        (Some("a"), Some("couple" | "pair"), Some("of")) => return Some((2.0, i + 3)),
        (Some("a"), Some("couple" | "pair"), _) => return Some((2.0, i + 2)),
        (Some("a"), Some("hundred"), _) => return Some((100.0, i + 2)),
        (Some("dozen"), _, _) => return Some((12.0, i + 1)),
        _ => {}
    }
    let (mut total, mut current, mut k, mut any) = (0.0, 0.0, i, false);
    loop {
        match w(k) {
            Some(x) if small_number(x).is_some() => {
                current += small_number(x).unwrap_or_default();
                any = true;
                k += 1;
            }
            Some("hundred") if any => {
                current *= 100.0;
                k += 1;
            }
            Some("thousand") if any => {
                total += current * 1000.0;
                current = 0.0;
                k += 1;
            }
            Some("and") if any && w(k + 1).and_then(small_number).is_some() => k += 1,
            _ => break,
        }
    }
    any.then_some((total + current, k))
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Count,
    /// "a", "an", "both": only counts right next to its object.
    Weak,
    Money,
    Percent,
}

#[derive(Debug, Clone, Copy)]
struct Number {
    value: f64,
    to: Option<f64>,
    of: Option<f64>,
    all: bool,
    kind: Kind,
    /// Written in words, so it needs an object to count.
    words: bool,
    /// Token index range [first, last].
    first: usize,
    last: usize,
}

fn digits(s: &str) -> Option<f64> {
    DIGITS.is_match(s).then(|| s.replace(',', "").parse().ok()).flatten()
}

fn all_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// A number that names something rather than counts it: a phone, NHS or
/// H&C number, a postcode, a reference or ID, a time or a year. These are
/// never quantities. `skip` holds the checker's identifier spans.
fn not_an_amount(lower: &str, toks: &[Token], i: usize, skip: &[(usize, usize)]) -> bool {
    let t = &toks[i];
    let s = t.text.trim_start_matches('£').trim_end_matches('%');
    if !s.bytes().any(|b| b.is_ascii_digit()) {
        return false;
    }
    if skip.iter().any(|(a, b)| t.start < *b && *a < t.end) {
        return true;
    }
    // Each block of digits: "07700", "02/12", "0161-496" start with a 0;
    // a run of 6 or more digits is an ID.
    let money = t.text.starts_with('£');
    let mut blocks = s.split(['-', '/', '.']).filter(|b| all_digits(b));
    if !money && blocks.any(|b| (b.len() > 1 && b.starts_with('0')) || b.len() >= 6) {
        return true;
    }
    // Digits in blocks: "943 476 5919", "0161 496 0000".
    let plain = all_digits(s);
    let gap = |a: &Token, b: &Token| lower[a.end..b.start].bytes().all(|c| c == b' ');
    let next_to =
        |k: Option<usize>| k.and_then(|k| toks.get(k)).is_some_and(|o| all_digits(&o.text) && (gap(o, t) || gap(t, o)));
    if plain && (next_to(i.checked_sub(1)) || next_to(Some(i + 1))) {
        return true;
    }
    // "#4521"
    if lower[..t.start].ends_with('#') {
        return true;
    }
    let prev = i.checked_sub(1).map(|p| toks[p].text.as_str());
    let next = toks.get(i + 1).map(|t| t.text.as_str());
    if prev.is_some_and(|p| ID_WORDS.contains(&p)) {
        return true;
    }
    if plain
        && s.len() == 4
        && s.parse::<u32>().is_ok_and(|y| (1900..=2100).contains(&y))
        && prev.is_some_and(|p| YEAR_WORDS.contains(&p))
    {
        return true;
    }
    // "9 am", "14.30 by the clock", "at 14.30"
    if next.is_some_and(|n| matches!(n, "am" | "pm" | "hrs")) {
        return true;
    }
    CLOCK_DOT.is_match(s) && prev.is_some_and(|p| TIME_WORDS.contains(&p))
}

/// One number at token `i`, if there is one, and the next token index.
fn number_at(lex: &Lexicon, lower: &str, toks: &[Token], i: usize, skip: &[(usize, usize)]) -> Option<(Number, usize)> {
    let t = toks[i].text.as_str();
    let prev = i.checked_sub(1).map(|p| toks[p].text.as_str());
    let num = |value, kind, words, last| Number { value, to: None, of: None, all: false, kind, words, first: i, last };
    if CLOCK.is_match(t) || (prev == Some("at") && digits(t).is_some()) || not_an_amount(lower, toks, i, skip) {
        return None;
    }
    if let Some(c) = MONEY.captures(t) {
        let whole: f64 = c[1].replace(',', "").parse().ok()?;
        let frac: f64 = c.get(2).map_or(Ok(0.0), |f| format!("0{}", f.as_str()).parse()).ok()?;
        let scale = match c.get(3).map(|m| m.as_str()) {
            Some("k") => 1e3,
            Some("m") => 1e6,
            _ => 1.0,
        };
        return Some((num((whole + frac) * scale, Kind::Money, false, i), i + 1));
    }
    if let Some(c) = PERCENT.captures(t) {
        return Some((num(c[1].parse().ok()?, Kind::Percent, false, i), i + 1));
    }
    if let Some(c) = FRACTION.captures(t) {
        let (a, b): (f64, f64) = (c[1].parse().ok()?, c[2].parse().ok()?);
        if b > 0.0 && a <= b {
            let mut n = num(a, Kind::Count, false, i);
            n.of = Some(b);
            return Some((n, i + 1));
        }
        return None;
    }
    if let Some(c) = RANGE.captures(t) {
        let (a, b): (f64, f64) = (c[1].parse().ok()?, c[2].parse().ok()?);
        let mut n = num(a, Kind::Count, false, i);
        n.to = (b > a).then_some(b);
        return Some((n, i + 1));
    }
    let (value, words, after) = if let Some(v) = digits(t) {
        (v, false, i + 1)
    } else if let Some((v, k)) = number_words(toks, i) {
        (v, true, k)
    } else if matches!(t, "a" | "an" | "both") {
        let mut n = num(if t == "both" { 2.0 } else { 1.0 }, Kind::Weak, true, i);
        n.last = i;
        return Some((n, i + 1));
    } else {
        return None;
    };
    let last = after - 1;
    let after_word = toks.get(after).map(|t| t.text.as_str());
    // Times and dates are not counts.
    if after_word.is_some_and(|w| lex.durations.contains(w) || month(w).is_some())
        || prev.is_some_and(|w| month(w).is_some())
    {
        return None;
    }
    if after_word == Some("percent")
        || (after_word == Some("per") && toks.get(after + 1).is_some_and(|t| t.text == "cent"))
    {
        let skip = if after_word == Some("per") { 2 } else { 1 };
        return Some((num(value, Kind::Percent, words, last), after + skip));
    }
    if matches!(after_word, Some("pounds" | "quid")) {
        return Some((num(value, Kind::Money, words, last), after + 1));
    }
    let mut n = num(value, Kind::Count, words, last);
    let mut k = after;
    let w = |k: usize| toks.get(k).map(|t| t.text.as_str());
    // "14 of 16", "14 out of 16", "14 of the 16"
    let mut of_at = match (w(k), w(k + 1)) {
        (Some("out"), Some("of")) => Some(k + 2),
        (Some("of" | "/"), _) => Some(k + 1),
        _ => None,
    };
    if let Some(j) = of_at
        && w(j) == Some("the")
    {
        of_at = Some(j + 1);
    }
    if let Some(j) = of_at
        && let Some((total, end)) = w(j).and_then(digits).map(|v| (v, j + 1)).or_else(|| number_words(toks, j))
        && total >= value
        && total > 0.0
    {
        n.of = Some(total);
        n.last = end - 1;
        k = end;
    }
    // "10 to 12", "between 10 and 12"
    let between = prev == Some("between");
    if n.of.is_none()
        && (w(k) == Some("to") || (between && w(k) == Some("and")))
        && let Some((top, end)) = w(k + 1).and_then(digits).map(|v| (v, k + 2)).or_else(|| number_words(toks, k + 1))
        && top > value
    {
        n.to = Some(top);
        n.last = end - 1;
        k = end;
    }
    Some((n, k))
}

fn numbers(lex: &Lexicon, lower: &str, toks: &[Token], skip: &[(usize, usize)]) -> Vec<Number> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        // "all 16 slots", "all the slots"
        if toks[i].text == "all" {
            let mut j = i + 1;
            while toks.get(j).is_some_and(|t| t.text == "the" || t.text == "of") {
                j += 1;
            }
            if let Some((mut n, next)) = toks.get(j).and_then(|_| number_at(lex, lower, toks, j, skip))
                && n.kind == Kind::Count
            {
                n.of = Some(n.of.unwrap_or(n.value));
                n.all = true;
                n.first = i;
                out.push(n);
                i = next;
                continue;
            }
            out.push(Number {
                value: 0.0,
                to: None,
                of: None,
                all: true,
                kind: Kind::Weak,
                words: true,
                first: i,
                last: j.saturating_sub(1),
            });
            i += 1;
            continue;
        }
        match number_at(lex, lower, toks, i, skip) {
            Some((n, next)) => {
                out.push(n);
                i = next.max(i + 1);
            }
            None => i += 1,
        }
    }
    out
}

fn token_at(toks: &[Token], byte: usize) -> usize {
    toks.iter().position(|t| t.start >= byte).unwrap_or(toks.len())
}

fn add_unique<T: PartialEq + Clone>(to: &mut Vec<T>, from: &[T]) {
    for x in from {
        if !to.contains(x) {
            to.push(x.clone());
        }
    }
}

/// One clause: its verb, object, quantity and type.
fn read_clause(
    lex: &Lexicon,
    norm: &str,
    lower: &str,
    (from, to): (usize, usize),
    verb: Option<Hit>,
    next: Option<&Reading>,
    learned: &HashMap<String, Learned>,
) -> Reading {
    let mut r = Reading::default();
    let toks = tokens(lower, from, to);
    let vinfo = verb.map(|v| &lex.verb_info[v.index]);
    if let Some(v) = verb {
        let before: Vec<&str> =
            toks.iter().filter(|t| t.end <= v.start).map(|t| t.text.as_str()).rev().take(4).collect();
        let window: String = before.into_iter().rev().collect::<Vec<_>>().join(" ");
        r.negated = lex.negators.iter().any(|n| find_first(&window, n, 0, window.len()).is_some());
    }
    let mut objs = objects(lex, lower, verb.map_or(from, |v| v.end), to, verb);
    if objs.is_empty() {
        objs = objects(lex, lower, from, to, verb);
    }
    let skip: Vec<(usize, usize)> =
        crate::checker::identifier_spans(&norm[from..to]).into_iter().map(|(a, b)| (a + from, b + from)).collect();
    let nums = numbers(lex, lower, &toks, &skip);

    // Pair a number with the object just after it.
    let mut paired: Option<(Number, Option<Hit>, Option<String>)> = None;
    for n in nums.iter().filter(|n| matches!(n.kind, Kind::Count | Kind::Weak)) {
        // "20 boxes of gloves", but not "50 case notes".
        let measure = toks
            .get(n.last + 1)
            .filter(|t| lex.measures.contains(t.text.as_str()) && !objs.iter().any(|o| o.start == t.start));
        let gap = if n.kind == Kind::Weak { 1 } else { 4 };
        let obj = objs.iter().find(|o| {
            let at = token_at(&toks, o.start);
            at > n.last && at - n.last - 1 <= gap.max(if measure.is_some() { 3 } else { 0 })
        });
        if measure.is_some() && n.kind == Kind::Count {
            paired = Some((*n, obj.copied(), measure.map(|t| t.text.clone())));
            break;
        }
        if let Some(o) = obj {
            paired = Some((*n, Some(*o), None));
            break;
        }
    }
    // A number with no known object: use the word after it as the unit.
    if paired.is_none()
        && let Some(n) = nums.iter().find(|n| n.kind == Kind::Count && !n.words)
    {
        let unit = toks
            .get(n.last + 1)
            .filter(|t| {
                t.text.chars().all(char::is_alphabetic)
                    && !lex.not_units.contains(t.text.as_str())
                    && verbs(lex, lower, t.start, t.end).is_empty()
            })
            .map(|t| t.text.clone());
        paired = Some((*n, None, unit));
    }
    // Money or a percentage when there is no count.
    if paired.is_none()
        && let Some(n) = nums.iter().find(|n| matches!(n.kind, Kind::Money | Kind::Percent))
    {
        paired = Some((*n, None, Some(if n.kind == Kind::Money { "£" } else { "%" }.to_string())));
    }
    // In "DNA report" the last noun, "report", is the thing.
    let head_of = |o: Hit| {
        let mut o = o;
        while let Some(next) = objs.iter().find(|n| n.start > o.end && lower[o.end..n.start].trim().is_empty()) {
            o = *next;
        }
        o
    };
    let main_obj = paired.as_ref().and_then(|p| p.1).or_else(|| objs.first().copied()).map(head_of);
    let generic = vinfo.is_none_or(|v| v.activity.is_none());
    let typed = |o: &Hit| lex.object_info[o.index].activity.is_some();
    // A typed verb takes its type from its own object only; a generic verb
    // ("processed", "did") from any object that has a type.
    let typed_obj =
        main_obj.filter(typed).or_else(|| if generic { objs.iter().find(|o| typed(o)).copied() } else { None });

    if let Some(o) = main_obj {
        r.object = Some(norm[o.start..o.end].to_string());
        r.unit = Some(lex.object_info[o.index].unit.clone());
    }
    if let Some((n, _, unit)) = &paired {
        if n.kind != Kind::Weak || n.value > 0.0 {
            r.quantity = Some(n.value);
        }
        r.quantity_to = n.to;
        r.of_total = n.of;
        r.all = n.all;
        if unit.is_some() {
            r.unit = unit.clone();
        }
    }
    if nums.iter().any(|n| n.all) {
        r.all = true;
    }

    let obj_type = typed_obj.and_then(|o| lex.object_info[o.index].activity);
    // "Did loads of filing": a generic verb with a typed one later as a noun.
    let verb_type = vinfo.and_then(|v| v.activity).or_else(|| {
        let v = verb?;
        verbs(lex, lower, v.end, to).iter().find_map(|h| lex.verb_info[h.index].activity)
    });
    r.activity = match (verb_type, obj_type) {
        (Some(t), Some(o)) if t == o || lex.types.get(&t).is_some_and(|i| i.also.contains(&o)) => o,
        (Some(t), _) => t,
        (None, Some(o)) => o,
        (None, None) => ActivityType::Other,
    };
    // "Filled 4 and booked 6 cancellation slots": a bare number shares the
    // unit of the next clause when that clause is the same kind of work.
    // "Booked 6 and chased 2 POs" keeps no unit: you do not book POs.
    let bare = paired.as_ref().is_some_and(|p| p.0.kind == Kind::Count && p.1.is_none() && p.2.is_none());
    if bare
        && r.unit.is_none()
        && r.activity != ActivityType::Other
        && let Some(n) = next
        && n.object.is_some()
        && let Some(unit) = &n.unit
        && related(lex, r.activity, n.activity)
    {
        r.unit = Some(unit.clone());
    }
    r.verb = vinfo.map(|v| v.base.clone());
    let head = r
        .verb
        .clone()
        .or_else(|| toks.iter().find(|t| t.text.chars().all(char::is_alphabetic)).map(|t| t.text.clone()));
    r.key = format!("{}|{}", head.unwrap_or_default(), r.unit.as_deref().unwrap_or_default().to_lowercase());

    let rule = learned.get(&r.key);
    if let Some(a) = rule.and_then(|l| l.activity) {
        r.activity = a;
    }
    if let Some(u) = rule.and_then(|l| l.unit.clone()) {
        r.unit = (!u.is_empty()).then_some(u);
    }
    if let Some(info) = lex.types.get(&r.activity) {
        add_unique(&mut r.competencies, &info.competencies);
        add_unique(&mut r.ksf, &info.ksf);
    }
    if let Some(v) = vinfo {
        add_unique(&mut r.competencies, &v.extra);
    }
    for o in &objs {
        let info = &lex.object_info[o.index];
        add_unique(&mut r.competencies, &info.competencies);
        add_unique(&mut r.ksf, &info.ksf);
    }
    if let Some(c) = rule.and_then(|l| l.competencies.clone()) {
        r.competencies = c;
    }
    if let Some(k) = rule.and_then(|l| l.ksf.clone()) {
        r.ksf = k;
    }
    r.learned = rule.is_some();

    let mut c = match vinfo {
        Some(v) if v.activity.is_some() => 40,
        Some(_) => 25,
        None => 0,
    };
    if r.activity != ActivityType::Other {
        c += 20;
    }
    if r.object.is_some() {
        c += 15;
    }
    if r.quantity.is_some() && r.unit.is_some() {
        c += 15;
    } else if r.unit.is_some() {
        c += 5;
    }
    r.confidence = if r.learned { c.max(85) } else { c };
    r
}

/// The same kind of work, or one the other can take on.
fn related(lex: &Lexicon, a: ActivityType, b: ActivityType) -> bool {
    let also = |x: ActivityType, y: ActivityType| lex.types.get(&x).is_some_and(|i| i.also.contains(&y));
    a == b || also(a, b) || also(b, a)
}

/// Positive, negative or neutral. Outside an outcome, words inside an object
/// phrase ("DNA report", "escalated 2 breaches") name the work, not how it
/// went, so they do not count.
fn polarity(lex: &Lexicon, lower: &str, from: usize, to: usize, outcome: bool) -> Polarity {
    let toks = tokens(lower, from, to);
    let objs = if outcome { Vec::new() } else { hits(&lex.objects, lower, from, to) };
    let free = |at: &usize| !objs.iter().any(|o| o.start <= *at && *at < o.end);
    let mut score = 0i32;
    for p in &lex.positive {
        score += find_all(lower, p, from, to).iter().filter(|at| free(at)).count() as i32;
    }
    for n in &lex.negative {
        for at in find_all(lower, n, from, to).into_iter().filter(|at| free(at)) {
            let i = token_at(&toks, at);
            let flipped = toks[i.saturating_sub(3)..i].iter().any(|t| lex.flip.contains(t.text.as_str()));
            score += if flipped { 1 } else { -1 };
        }
    }
    match score {
        s if s > 0 => Polarity::Positive,
        s if s < 0 => Polarity::Negative,
        _ => Polarity::Neutral,
    }
}

/// Where the outcome begins after `from`, if a cue word says so.
fn outcome_start(lex: &Lexicon, lower: &str, from: usize, to: usize) -> Option<usize> {
    lex.outcome_cues
        .iter()
        .filter_map(|cue| {
            find_all(lower, cue, from, to).into_iter().find(|&at| {
                // "so far", "so many" are not outcomes.
                let rest = lower[at + cue.len()..to].trim_start();
                !(cue == "so" && ["far", "many", "much", "long"].iter().any(|w| rest.starts_with(w)))
            })
        })
        .min()
}

fn tidy(s: &str) -> String {
    s.trim_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '.' | '-' | ':' | '>' | '=')).to_string()
}

fn weekday(w: &str) -> Option<Weekday> {
    let days = [
        ("mon", Weekday::Monday),
        ("tue", Weekday::Tuesday),
        ("wed", Weekday::Wednesday),
        ("thu", Weekday::Thursday),
        ("fri", Weekday::Friday),
        ("sat", Weekday::Saturday),
        ("sun", Weekday::Sunday),
    ];
    days.iter().find(|(p, _)| w.starts_with(p)).map(|(_, d)| *d)
}

static TIME: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    let day = r"(monday|tuesday|wednesday|thursday|friday|saturday|sunday|mon|tues|tue|wed|thurs|thur|thu|fri|sat|sun)";
    let month = r"(jan|january|feb|february|mar|march|apr|april|may|jun|june|jul|july|aug|august|sep|sept|september|oct|october|nov|november|dec|december)";
    [
        r"\b(?:the )?day before yesterday\b".to_string(),
        r"\byesterday(?: morning| afternoon| evening)?\b".to_string(),
        r"\b(?:earlier )?today\b|\bthis (?:morning|afternoon|evening)\b|\btonight\b".to_string(),
        format!(r"\b(on|last) {day}\b"),
        format!(r"\b(?:on )?(?:the )?(\d{{1,2}})(?:st|nd|rd|th)?(?: of)? {month}\b"),
        format!(r"\bby (?:{day}|the end of (?:the )?(?:day|week|month)|end of (?:the )?(?:day|week|month)|the deadline|today|tomorrow|noon|lunchtime|lunch)\b"),
        r"\b(?:this|last|past) (?:week|month|year|fortnight)\b|\bover the (?:last|past) (?:few |\d+ |two |three )?(?:days|weeks|months)\b".to_string(),
        format!(r"\b{day}\b"),
    ]
    .iter()
    .map(|p| Regex::new(p).expect("time pattern"))
    .collect()
});

/// The first time words and, when they name a day, that day.
fn time(lower: &str, norm: &str, today: Date) -> Option<(String, Option<Date>)> {
    let mut best: Option<(usize, usize, usize)> = None;
    for (i, re) in TIME.iter().enumerate() {
        if let Some(m) = re.find(lower)
            && best.is_none_or(|(s, _, _)| m.start() < s)
        {
            best = Some((m.start(), m.end(), i));
        }
    }
    let (s, e, i) = best?;
    let found = &lower[s..e];
    let back = |n: i64| today.checked_sub(n.days()).ok();
    let day = match i {
        0 => back(2),
        1 => back(1),
        2 => Some(today),
        3 => {
            let c = TIME[3].captures(found)?;
            let wd = weekday(&c[2])?;
            let mut n = i64::from((today.weekday().to_monday_zero_offset() - wd.to_monday_zero_offset()).rem_euclid(7));
            if &c[1] == "last" && n == 0 {
                n = 7;
            }
            back(n)
        }
        4 => {
            let c = TIME[4].captures(found)?;
            let d: i8 = c[1].parse().ok()?;
            let m = month(&c[2])?;
            let this = Date::new(today.year(), m, d).ok();
            match this {
                Some(date) if date <= today => Some(date),
                Some(_) => Date::new(today.year() - 1, m, d).ok(),
                None => None,
            }
        }
        _ => None,
    };
    Some((norm[s..e].to_string(), day))
}

/// A later sentence that tells how it went rather than what was done:
/// "All patients now on track.", "Both are now booked.", "Result: no breaches."
fn reads_as_result(lex: &Lexicon, lower: &str, s: usize, e: usize) -> bool {
    const STARTERS: [&str; 20] = [
        "all",
        "both",
        "none",
        "everyone",
        "everybody",
        "nobody",
        "everything",
        "nothing",
        "it",
        "this",
        "that",
        "these",
        "they",
        "he",
        "she",
        "now",
        "result",
        "outcome",
        "which",
        "so",
    ];
    let toks = tokens(lower, s, e);
    let first = toks.iter().find(|t| !matches!(t.text.as_str(), "and" | "then" | "finally"));
    first.is_some_and(|t| STARTERS.contains(&t.text.as_str()) || outcome_start(lex, lower, t.start, e) == Some(t.start))
}

/// Read an entry. Never fails: unknown text gives a reading of "Not sure yet"
/// with low confidence. `learned` holds the user's earlier corrections.
pub fn read(text: &str, today: Date, learned: &HashMap<String, Learned>) -> Reading {
    let lex = &*LEXICON;
    let norm = normalise(text);
    let lower = norm.to_ascii_lowercase();
    let mut main: Option<Reading> = None;
    let mut fallback: Option<Reading> = None;
    let mut more = Vec::new();
    let mut late_outcome: Option<(String, Polarity)> = None;

    for (s, e) in sentences(&lower) {
        let found = verbs(lex, &lower, s, e);
        let Some(first) = found.first().copied() else {
            if main.is_some() && late_outcome.is_none() {
                let p = polarity(lex, &lower, s, e, true);
                if p != Polarity::Neutral {
                    late_outcome = Some((tidy(&norm[s..e]), p));
                }
            }
            if fallback.is_none() {
                fallback = Some(read_clause(lex, &norm, &lower, (s, e), None, None, learned));
            }
            continue;
        };
        if main.is_some() && reads_as_result(lex, &lower, s, e) {
            if late_outcome.is_none() {
                late_outcome = Some((tidy(&norm[s..e]), polarity(lex, &lower, s, e, true)));
            }
            continue;
        }
        let cue = outcome_start(lex, &lower, first.end, e);
        let action_end = cue.unwrap_or(e);
        // Clauses that hold a verb; the words between join the clause before.
        let mut cuts = vec![s];
        for m in CLAUSE_BREAK.find_iter(&lower[s..action_end]) {
            let at = s + m.end();
            if found.iter().any(|v| v.start >= at && v.start < action_end) {
                cuts.push(at);
            }
        }
        cuts.push(action_end);
        let mut pieces: Vec<(usize, usize, Hit)> = Vec::new();
        for w in cuts.windows(2) {
            let (a, b) = (w[0], w[1]);
            match found.iter().find(|v| v.start >= a && v.start < b) {
                Some(v) => pieces.push((a, b, *v)),
                None => {
                    if let Some(last) = pieces.last_mut() {
                        last.1 = b;
                    }
                }
            }
        }
        // Read from the last clause back, so each can see the one after it.
        let mut read_back: Vec<Reading> = Vec::with_capacity(pieces.len());
        for &(a, b, v) in pieces.iter().rev() {
            let r = read_clause(lex, &norm, &lower, (a, b), Some(v), read_back.last(), learned);
            read_back.push(r);
        }
        for (i, mut r) in read_back.into_iter().rev().enumerate() {
            if main.is_none() && i == 0 {
                if let Some(c) = cue {
                    let text = tidy(&norm[c..e]);
                    if !text.is_empty() {
                        r.polarity = polarity(lex, &lower, c, e, true);
                        r.outcome = Some(text);
                    }
                }
                if r.outcome.is_none() {
                    r.polarity = if r.negated { Polarity::Negative } else { polarity(lex, &lower, s, e, false) };
                }
                main = Some(r);
            } else {
                r.polarity = if r.negated { Polarity::Negative } else { Polarity::Neutral };
                more.push(r);
            }
        }
    }

    let mut r = main.or(fallback).unwrap_or_default();
    if r.outcome.is_none()
        && let Some((text, p)) = late_outcome
    {
        r.outcome = Some(text);
        r.polarity = p;
    }
    if let Some((words, day)) = time(&lower, &norm, today) {
        r.time = Some(words);
        r.day = day;
    }
    for (level, re) in &lex.scope {
        if let Some(m) = re.find(&norm) {
            r.scope = Some(m.as_str().to_string());
            r.scope_level = Some(*level);
            break;
        }
    }
    // Cue words add competencies, unless the user set them for this key.
    if learned.get(&r.key).is_none_or(|l| l.competencies.is_none()) {
        for (competency, words) in &lex.cues {
            if words.iter().any(|w| find_first(&lower, w, 0, lower.len()).is_some()) {
                add_unique(&mut r.competencies, &[*competency]);
            }
        }
    }
    r.competencies.sort();
    super::sort_ksf(&mut r.ksf);
    if r.outcome.is_some() || r.time.is_some() {
        r.confidence = (r.confidence + 5).min(100);
    }
    for m in &mut more {
        m.competencies.sort();
        super::sort_ksf(&mut m.ksf);
    }
    r.more = more;
    r
}
