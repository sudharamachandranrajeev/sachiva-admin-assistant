use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use jiff::Timestamp;
use jiff::civil::{Date, date};
use serde_json::Value;

use super::*;
use crate::store::Store;
use crate::worklog::star::{self, Sentence};
use crate::worklog::{Choice, KSF, Source, read};

fn today() -> Date {
    date(2026, 11, 30)
}

fn at() -> Timestamp {
    "2026-11-30T09:00:00Z".parse().unwrap()
}

fn entry(n: usize, day: Date, text: &str) -> Entry {
    let created: Timestamp =
        day.to_zoned(jiff::tz::TimeZone::UTC).unwrap().timestamp() + jiff::SignedDuration::from_secs(n as i64);
    Entry {
        id: format!("e{n:04}"),
        day,
        text: text.into(),
        reading: read(text, day, &HashMap::new()),
        user_fixed: Vec::new(),
        archived: false,
        source: None,
        created_at: created,
        updated_at: created,
        revision: 1,
        extra: Default::default(),
    }
}

/// A synthetic log: a few months of slots, chasing and training, one entry
/// from a suggestion, one archived, one too old, and one typed with a name
/// and a health number the user chose to keep.
fn log() -> Vec<Entry> {
    let mut out = Vec::new();
    let mut n = 0;
    let mut add = |day: Date, text: &str| {
        n += 1;
        out.push(entry(n, day, text));
    };
    add(date(2024, 11, 30), "Filled 9 cancellation slots");
    add(date(2024, 12, 1), "Filled 4 cancellation slots");
    for (m, k) in [(8, 12), (9, 14), (10, 16)] {
        add(date(2026, m, 3), &format!("Filled {k} of 16 cancellation slots, so no RTT breaches"));
        add(date(2026, m, 10), "Chased 3 POs for dressings with the supplier");
    }
    add(date(2026, 10, 21), "Trained a new starter on the booking system");
    add(date(2026, 11, 2), "Couldn't book the follow-up clinic");
    add(date(2026, 11, 4), "Rebooked Mrs Smith, 943 476 5919, into Thursday's clinic");
    add(date(2026, 11, 5), "Booked 6 and chased 2 POs");
    let mut from_offer = entry(99, date(2026, 11, 6), "Filled 2 freed clinic slots from the waiting list");
    from_offer.source = Some(Source { kind: SourceKind::ClinicSlots, id: "offer-1".into(), items: vec![] });
    out.push(from_offer);
    let mut archived = entry(98, date(2026, 11, 7), "Archived: filled 50 cancellation slots");
    archived.archived = true;
    out.push(archived);
    out
}

fn stories(entries: &[Entry]) -> Vec<Story> {
    let pick = |id: &str| entries.iter().find(|e| e.id == id).unwrap();
    let a = vec![pick("e0003"), pick("e0005")];
    let mut s1 = star::draft(&a, &star::Context::default()).unwrap().into_story(
        "story-a".into(),
        a.iter().map(|e| e.id.clone()).collect(),
        at(),
    );
    // One sentence reworded by AI help and accepted.
    s1.action.push(Sentence {
        text: "I offered each freed slot to the longest waiter first.".into(),
        entry_id: Some("e0003".into()),
        from: star::From::Ai,
        we: false,
    });
    s1.confirmed = true;
    s1.tidy();
    let old = vec![pick("e0001")];
    let s2 = star::draft(&old, &star::Context::default()).unwrap().into_story(
        "story-old".into(),
        vec!["e0001".into()],
        at(),
    );
    vec![s1, s2]
}

fn bands() -> Bands {
    let mut next_band = BTreeMap::new();
    next_band.insert("core1".into(), "Private note: lead the team brief".into());
    Bands { my_band: "Band 3".into(), aiming_for: "Band 4".into(), next_band, extra: Default::default() }
}

fn message(entries: &[Entry]) -> Message {
    let milestones = achievements::reached(entries, at());
    let stories = stories(entries);
    let gap = achievements::gap(entries, &HashMap::new(), today());
    build(Inputs { entries, milestones: &milestones, stories: &stories, bands: &bands(), gap, today: today() })
}

#[test]
fn builds_every_part_from_the_log() {
    let entries = log();
    let m = message(&entries);
    assert_eq!((m.v, m.source.as_str(), m.as_of), (1, "sachiva", today()));
    assert_eq!(m.window, Window { from: date(2024, 12, 1), to: today() });

    // Entries: oldest first, with the reading's parts.
    assert_eq!(m.entries.first().unwrap().id, "e0002");
    let slots = m.entries.iter().find(|e| e.id == "e0007").unwrap();
    assert_eq!(slots.activity, ActivityType::CancellationSlots);
    assert_eq!(slots.verb.as_deref(), Some("fill"));
    assert_eq!((slots.quantity, slots.of_total), (Some(16.0), Some(16.0)));
    assert_eq!(slots.unit.as_deref(), Some("cancellation slots"));
    assert!(slots.outcome.is_some());
    assert!(!slots.competencies.is_empty() && !slots.ksf.is_empty());
    assert_eq!(slots.source_kind, None);
    let offered = m.entries.iter().find(|e| e.id == "e0099").unwrap();
    assert_eq!(offered.source_kind, Some(SourceKind::ClinicSlots));
    let missed = m.entries.iter().find(|e| e.text.starts_with("Couldn't")).unwrap();
    assert!(missed.negated);

    // Counts by month and year: slots in October and in the 2026 total.
    let count = |period: Period, key: &str, a: ActivityType| {
        m.counts.iter().find(|c| c.period == period && c.key == key && c.activity == a).cloned()
    };
    let oct = count(Period::Month, "2026-10", ActivityType::CancellationSlots).unwrap();
    assert_eq!((oct.amount, oct.counted, oct.times), (16.0, 1, 0));
    let year = count(Period::Year, "2026", ActivityType::CancellationSlots).unwrap();
    assert_eq!(year.amount, 12.0 + 14.0 + 16.0);
    assert!(count(Period::Year, "2024", ActivityType::CancellationSlots).is_some_and(|c| c.amount == 4.0));
    let months: Vec<&Count> = m.counts.iter().filter(|c| c.period == Period::Month).collect();
    assert!(months.windows(2).all(|w| w[0].key <= w[1].key), "oldest month first");
    assert!(
        m.counts.iter().position(|c| c.period == Period::Year)
            > m.counts.iter().rposition(|c| c.period == Period::Month)
    );

    // Achievements: in by_id order, with the entry that crossed them.
    let ids: Vec<&str> = m.achievements.iter().map(|a| a.id.as_str()).collect();
    let mut sorted = m.achievements.clone();
    sorted.sort_by(|a, b| a.id.cmp(&b.id));
    assert!(ids.contains(&"amount:cancellation_slots:cancellation slots:10"));
    assert!(ids.contains(&"amount:cancellation_slots:cancellation slots:50"));
    let pos = |id: &str| ids.iter().position(|x| *x == id).unwrap();
    assert!(
        pos("amount:cancellation_slots:cancellation slots:10") < pos("amount:cancellation_slots:cancellation slots:50"),
        "numbers sort by size, not as text"
    );
    let fifty = &m.achievements[pos("amount:cancellation_slots:cancellation slots:50")];
    assert_eq!((fifty.kind, fifty.threshold), (Kind::Amount, Some(50.0)));
    assert!(!fifty.entry_id.is_empty() && !fifty.entry_text.is_empty());
    let first = m.achievements.iter().find(|a| a.kind == Kind::FirstActivity).unwrap();
    assert_eq!(first.threshold, None);

    // Stories: parts with links and where each sentence came from.
    assert_eq!(m.stories.len(), 1, "a story drawing only on old entries stays out");
    let s = &m.stories[0];
    assert_eq!(s.id, "story-a");
    assert!(s.confirmed);
    assert!(s.action.iter().any(|x| x.from == star::From::Ai && x.entry_id.as_deref() == Some("e0003")));
    assert!(s.situation.iter().chain(&s.action).chain(&s.result).all(|x| x.entry_id.is_some()));
    assert!(!s.competencies.is_empty());
    assert!(s.questions.iter().all(|q| !q.text.is_empty()));

    // Profile: the two band names only, never the notes.
    assert_eq!(m.profile, Some(Profile { my_band: "Band 3".into(), aiming_for: "Band 4".into() }));
    assert!(!encode(&m).contains("Private note"));
    assert!(!encode(&m).contains("nextBand"));
}

#[test]
fn every_text_is_masked_and_checked_again() {
    let entries = log();
    let m = message(&entries);
    let json = encode(&m);
    assert!(!json.contains("Smith") && !json.contains("943 476 5919"), "{json}");
    let masked = m.entries.iter().find(|e| e.text.starts_with("Rebooked")).unwrap();
    assert_eq!(masked.text, "Rebooked [name], [health number], into Thursday's clinic");
    assert!(m.clone().findings(2026).is_empty());
    assert_eq!(ready(&m).unwrap(), json);

    // Text that slips in after the build is caught before anything is written.
    let mut bad = m.clone();
    bad.stories[0].title = "Call 07700 900123".into();
    let found = ready(&bad).unwrap_err();
    assert_eq!(found[0].at, "stories.0.title");
    let mut bad = m.clone();
    bad.profile.as_mut().unwrap().my_band = "Band 3, born 03/04/1961".into();
    assert_eq!(ready(&bad).unwrap_err()[0].at, "profile.myBand");

    // Milestone words and story sentences are masked too.
    let mut e = entry(500, date(2026, 11, 20), "Chased 10 POs for Mrs Jones");
    e.reading.unit = Some("POs for Mrs Jones".into());
    let entries = vec![e];
    let milestones = achievements::reached(&entries, at());
    let refs: Vec<&Entry> = entries.iter().collect();
    let story =
        star::draft(&refs, &star::Context::default()).unwrap().into_story("s".into(), vec!["e0500".into()], at());
    let m = build(Inputs {
        entries: &entries,
        milestones: &milestones,
        stories: &[story],
        bands: &Bands::default(),
        gap: None,
        today: today(),
    });
    assert!(!encode(&m).contains("Jones"), "{}", encode(&m));
    assert!(m.profile.is_none(), "no profile until a band is set");
    assert!(!encode(&m).contains("\"profile\""));
}

#[test]
fn only_the_last_24_months_go_out() {
    let w = window(date(2026, 11, 30));
    assert_eq!((w.from, w.to), (date(2024, 12, 1), date(2026, 11, 30)));
    assert_eq!(window(date(2028, 2, 29)).from, date(2026, 3, 1));

    let entries = log();
    let m = message(&entries);
    assert!(m.entries.iter().all(|e| e.day >= m.window.from && e.day <= m.window.to));
    assert!(!m.entries.iter().any(|e| e.id == "e0001"), "a day too old");
    assert!(m.entries.iter().any(|e| e.id == "e0002"), "the first day of the window");
    assert!(!m.entries.iter().any(|e| e.id == "e0098"), "archived");
    assert!(m.achievements.iter().all(|a| a.day >= m.window.from));
    assert!(!m.counts.iter().any(|c| c.key == "2024-11"));
}

#[test]
fn the_same_content_gives_the_same_bytes() {
    let entries = log();
    let a = encode(&message(&entries));
    let mut shuffled = entries.clone();
    shuffled.reverse();
    assert_eq!(a, encode(&message(&shuffled)), "input order does not matter");
    assert_eq!(a, encode(&message(&entries)));
    assert!(a.contains("\"quantity\":16,"), "whole numbers go out as integers");
    assert!(!a.contains(".0,"));
    // Reading it back and writing it again changes nothing.
    assert_eq!(encode(&decode(&a).unwrap()), a);

    let mut changed = entries.clone();
    changed[3].text = "Filled 12 of 16 cancellation slots".into();
    assert_ne!(a, encode(&message(&changed)));
}

#[test]
fn readers_ignore_fields_they_do_not_know() {
    let entries = log();
    let mut v: Value = serde_json::from_str(&encode(&message(&entries))).unwrap();
    v["future"] = Value::from("a field from v1.1");
    v["entries"][0]["mood"] = Value::from(3);
    v["stories"][0]["action"][0]["tone"] = Value::from("plain");
    let back = decode(&v.to_string()).unwrap();
    assert_eq!(back, message(&entries));
}

#[test]
fn ai_help_settings_and_what_was_sent_never_go_out() {
    use crate::ai::{Action, Provider, Sent, Settings};
    let utc = jiff::tz::TimeZone::UTC;
    let mut s = Store::memory().unwrap();
    s.log_done("Filled 14 of 16 cancellation slots", &utc, at()).unwrap();
    s.set_ai_settings(Settings { enabled: true, ollama_model: "model-marker-xyz".into(), ..Settings::default() })
        .unwrap();
    s.record_ai_sent(Sent {
        at: at(),
        action: Action::PolishStory,
        provider: Provider::Ollama,
        model: "model-marker-xyz".into(),
        message: "SENT-TEXT-MARKER".into(),
    })
    .unwrap();
    let json = encode(&s.work_log_message(&utc, at()).unwrap());
    for word in ["model-marker-xyz", "SENT-TEXT-MARKER", "ollama", "provider", "enabled", "aiHelp", "ai_help"] {
        assert!(!json.contains(word), "{word} in {json}");
    }
    assert!(json.contains("cancellation slots"));
}

#[test]
fn the_store_builds_it_from_what_it_holds() {
    let utc = jiff::tz::TimeZone::UTC;
    let mut s = Store::memory().unwrap();
    let e = s.log_done("Filled 14 of 16 cancellation slots", &utc, at()).unwrap();
    s.log_done("Rang Mrs Smith about her slot", &utc, at()).unwrap();
    s.draft_work_log_story(std::slice::from_ref(&e.id), Choice::Check, &utc, at()).unwrap();
    s.set_work_log_bands(bands(), Choice::Check, &utc, at()).unwrap();
    let m = s.work_log_message(&utc, at()).unwrap();
    assert_eq!(m.entries.len(), 2);
    assert_eq!(m.stories.len(), 1);
    assert!(!m.achievements.is_empty());
    assert!(m.profile.is_some());
    let json = ready(&m).unwrap();
    assert!(!json.contains("Smith"));
}

// The fixture for the Dart side, and the schema check.

fn docs(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../docs").join(name)
}

/// A small JSON Schema check: the keywords the v1 schema uses. With
/// `strict`, a property the schema does not describe is an error, so the
/// schema cannot fall behind the builder.
fn validate(schema: &Value, root: &Value, v: &Value, path: &str, strict: bool, errors: &mut Vec<String>) {
    if let Some(r) = schema.get("$ref").and_then(Value::as_str) {
        let name = r.strip_prefix("#/$defs/").expect("local refs only");
        validate(&root["$defs"][name], root, v, path, strict, errors);
    }
    if let Some(any) = schema.get("anyOf").and_then(Value::as_array) {
        let ok = any.iter().any(|s| {
            let mut e = Vec::new();
            validate(s, root, v, path, strict, &mut e);
            e.is_empty()
        });
        if !ok {
            errors.push(format!("{path}: matches none of anyOf"));
        }
    }
    if let Some(t) = schema.get("type") {
        let types: Vec<&str> = match t {
            Value::String(s) => vec![s.as_str()],
            Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
            _ => vec![],
        };
        let fits = |t: &str| match t {
            "object" => v.is_object(),
            "array" => v.is_array(),
            "string" => v.is_string(),
            "boolean" => v.is_boolean(),
            "null" => v.is_null(),
            "number" => v.is_number(),
            "integer" => v.is_i64() || v.is_u64(),
            _ => false,
        };
        if !types.iter().any(|t| fits(t)) {
            errors.push(format!("{path}: expected {types:?}, got {v}"));
            return;
        }
    }
    if let Some(c) = schema.get("const")
        && c != v
    {
        errors.push(format!("{path}: expected {c}"));
    }
    if let Some(e) = schema.get("enum").and_then(Value::as_array)
        && !e.contains(v)
    {
        errors.push(format!("{path}: {v} is not one of the allowed values"));
    }
    if let (Some(p), Some(s)) = (schema.get("pattern").and_then(Value::as_str), v.as_str())
        && !regex::Regex::new(p).unwrap().is_match(s)
    {
        errors.push(format!("{path}: {s} does not match {p}"));
    }
    if let (Some(min), Some(x)) = (schema.get("minimum").and_then(Value::as_f64), v.as_f64())
        && x < min
    {
        errors.push(format!("{path}: {x} is below {min}"));
    }
    if let Some(obj) = v.as_object() {
        let props = schema.get("properties").and_then(Value::as_object);
        for r in schema.get("required").and_then(Value::as_array).into_iter().flatten() {
            if !obj.contains_key(r.as_str().unwrap()) {
                errors.push(format!("{path}: missing {r}"));
            }
        }
        if let Some(props) = props {
            for (k, x) in obj {
                match props.get(k) {
                    Some(s) => validate(s, root, x, &format!("{path}.{k}"), strict, errors),
                    None if strict => errors.push(format!("{path}.{k}: not in the schema")),
                    None => {}
                }
            }
        }
    }
    if let (Some(items), Some(arr)) = (schema.get("items"), v.as_array()) {
        for (i, x) in arr.iter().enumerate() {
            validate(items, root, x, &format!("{path}.{i}"), strict, errors);
        }
    }
}

fn schema() -> Value {
    serde_json::from_str(&std::fs::read_to_string(docs("work-log-v1.schema.json")).unwrap()).unwrap()
}

fn errors(v: &Value, strict: bool) -> Vec<String> {
    let s = schema();
    let mut e = Vec::new();
    validate(&s, &s, v, "$", strict, &mut e);
    e
}

#[test]
fn the_schema_knows_every_id_sachiva_uses() {
    let s = schema();
    let ids = |name: &str| -> Vec<String> {
        s["$defs"][name]["enum"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(ids("activity"), ActivityType::ALL.map(|a| a.id().to_owned()));
    assert_eq!(ids("competency"), Competency::ALL.map(|c| c.id().to_owned()));
    assert_eq!(ids("ksf"), KSF.map(|(k, _)| k.to_owned()));
}

/// `docs/fixtures/work-log-v1.json`: a synthetic message for the Dart
/// readers' tests. `UPDATE_FIXTURES=1 cargo test` writes it again.
#[test]
fn the_fixture_matches_the_builder_and_the_schema() {
    let entries = log();
    let m = message(&entries);
    let pretty = serde_json::to_string_pretty(&m).unwrap() + "\n";
    let path = docs("fixtures/work-log-v1.json");
    if std::env::var_os("UPDATE_FIXTURES").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &pretty).unwrap();
    }
    let fixture = std::fs::read_to_string(&path).expect("run with UPDATE_FIXTURES=1 to write the fixture");
    assert_eq!(fixture, pretty, "the fixture is out of date: run with UPDATE_FIXTURES=1");
    let parsed = decode(&fixture).unwrap();
    assert_eq!(parsed, m);
    assert_eq!(encode(&parsed), encode(&m), "the wire form is the compact encoding of the same message");

    let v: Value = serde_json::from_str(&fixture).unwrap();
    assert_eq!(errors(&v, true), Vec::<String>::new());
    // Every kind of value shows up in the fixture, so the Dart tests see them.
    for needle in ["\"from\": \"ai\"", "\"sourceKind\": \"clinicSlots\"", "\"negated\": true", "\"period\": \"year\""] {
        assert!(fixture.contains(needle), "{needle}");
    }

    // The schema catches a broken message.
    let mut bad = v.clone();
    bad["entries"][0]["activity"] = Value::from("juggling");
    bad.as_object_mut().unwrap().remove("counts");
    let found = errors(&bad, false);
    assert!(found.iter().any(|e| e.contains("$.entries.0.activity")), "{found:?}");
    assert!(found.iter().any(|e| e.contains("missing \"counts\"")), "{found:?}");
    // Unknown fields are fine for readers.
    let mut more = v.clone();
    more["future"] = Value::from(1);
    assert!(errors(&more, false).is_empty());
}
