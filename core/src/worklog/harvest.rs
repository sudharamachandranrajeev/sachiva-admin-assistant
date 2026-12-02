//! "Add to log?": things Sachiva already knows were finished, offered as
//! ready-made entries. Nothing is ever added by itself: the user taps Add, or
//! hides the suggestion for good.
//!
//! Each suggestion covers one or more items with ids that never change
//! ("task:<id>", "slot:<id>", "focus:<id>"). Once an item is in an entry, or
//! hidden, it is never offered again. Suggestions are worked out from the
//! store each time, so they survive a restart and follow an undo.

use std::collections::{BTreeMap, HashMap, HashSet};

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use super::{Learned, Reading, read};
use crate::clinic::{Slot, SlotState};
use crate::model::{Status, Task};
use crate::store::focus::FocusSession;
use crate::waitlist::WaitList;
use crate::work::{Stage, Workflow};

/// How far back suggestions reach, in days. Older work is left alone.
pub const HARVEST_DAYS: i64 = 14;
/// Focus time shorter than this, in minutes, is not offered.
pub const MIN_FOCUS_MINUTES: i64 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SourceKind {
    /// A job marked done.
    Task,
    /// Freed clinic slots filled from the waiting list.
    ClinicSlots,
    /// A delivery confirmed as received.
    Delivery,
    /// An order received in full.
    Procurement,
    /// Time spent in focus sessions on one job.
    Focus,
}

/// Where an entry came from. Kept on the entry for later steps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub kind: SourceKind,
    /// The suggestion's id.
    pub id: String,
    /// The items it covered: "task:<id>", "slot:<id>", "focus:<id>".
    pub items: Vec<String>,
}

/// One "Add to log?" suggestion.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Offer {
    pub id: String,
    pub kind: SourceKind,
    /// The day the work was finished.
    pub day: Date,
    pub at: Timestamp,
    /// The entry it would add.
    pub text: String,
    pub items: Vec<String>,
    /// How Sachiva would read it, for a preview.
    pub reading: Reading,
}

impl Offer {
    pub fn source(&self) -> Source {
        Source { kind: self.kind, id: self.id.clone(), items: self.items.clone() }
    }
}

/// What the store knows was finished.
pub struct Known<'a> {
    pub tasks: &'a [Task],
    pub slots: &'a [Slot],
    pub lists: &'a [WaitList],
    pub focus: &'a [FocusSession],
}

fn plural(n: i64, one: &str, many: &str) -> String {
    if n == 1 { format!("a {one}") } else { format!("{n} {many}") }
}

fn minutes_words(m: i64) -> String {
    let (h, m) = (m / 60, m % 60);
    let hours = match h {
        0 => String::new(),
        1 => "1 hour".into(),
        h => format!("{h} hours"),
    };
    let mins = match m {
        0 => String::new(),
        1 => "1 minute".into(),
        m => format!("{m} minutes"),
    };
    [hours, mins].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ")
}

/// A done job's title as an entry: as it is when it names what was done
/// ("Chase POs for dressings"), else "Finished: <title>".
fn task_text(title: &str, learned: &HashMap<String, Learned>, day: Date) -> String {
    let title = title.trim();
    if read(title, day, learned).verb.is_some() { title.to_owned() } else { format!("Finished: {title}") }
}

/// Suggestions for work finished in the last [`HARVEST_DAYS`] days whose
/// items are not in `used`, newest first.
pub fn offers(
    known: Known,
    used: &HashSet<String>,
    learned: &HashMap<String, Learned>,
    tz: &TimeZone,
    now: Timestamp,
) -> Vec<Offer> {
    let from = now - SignedDuration::from_hours(24 * HARVEST_DAYS);
    let recent = |at: Timestamp| at > from && at <= now;
    let day = |at: Timestamp| at.to_zoned(tz.clone()).date();
    let mut out = Vec::new();
    let mut offer = |id: String, kind, at: Timestamp, text: String, items: Vec<String>| {
        let d = day(at);
        let reading = read(&text, d, learned);
        out.push(Offer { id, kind, day: d, at, text, items, reading });
    };

    for t in known.tasks {
        let item = format!("task:{}", t.id);
        if used.contains(&item) || t.title.trim().is_empty() {
            continue;
        }
        let done = match t.status {
            Status::Done { at } => Some(at),
            _ => None,
        };
        let (kind, at, text) = match (&t.workflow, done) {
            (Some(Workflow::Session { cancelled: true, .. }), _) => continue,
            (Some(Workflow::Procurement { stage, quantity, .. }), _) if *stage >= Stage::Received => {
                let at = done.unwrap_or(t.updated_at);
                let what = if *quantity == 1 { "the 1 item".to_owned() } else { format!("all {quantity} items") };
                (SourceKind::Procurement, at, format!("Received {what} on order: {}", t.title.trim()))
            }
            (Some(Workflow::Delivery { confirmed_at, .. }), Some(at)) => {
                (SourceKind::Delivery, confirmed_at.unwrap_or(at), format!("Delivery received: {}", t.title.trim()))
            }
            (_, Some(at)) => (SourceKind::Task, at, task_text(&t.title, learned, day(at))),
            _ => continue,
        };
        if recent(at) {
            offer(item.clone(), kind, at, text, vec![item]);
        }
    }

    // Filled slots, one suggestion per clinic list and day.
    let mut slots: BTreeMap<(String, Date), (Timestamp, Vec<String>)> = BTreeMap::new();
    for s in known.slots {
        let SlotState::Filled { at, .. } = s.state else { continue };
        let item = format!("slot:{}", s.id);
        if !recent(at) || used.contains(&item) {
            continue;
        }
        let g = slots.entry((s.list_id.clone(), day(at))).or_insert((at, Vec::new()));
        g.0 = g.0.max(at);
        g.1.push(item);
    }
    for ((list, d), (at, mut items)) in slots {
        items.sort();
        let place = known
            .lists
            .iter()
            .find(|l| l.id == list)
            .map(|l| l.name.trim())
            .filter(|n| !n.is_empty())
            .map_or_else(|| "clinic".to_owned(), |n| format!("“{n}”"));
        let what = plural(items.len() as i64, "cancelled slot", "cancelled slots");
        offer(format!("slots:{list}:{d}"), SourceKind::ClinicSlots, at, format!("Filled {what} in {place}"), items);
    }

    // Focus time, one suggestion per job and day.
    /// Latest end, seconds, job title and items, per job and day.
    type Focused = (Timestamp, i64, String, Vec<String>);
    let mut focus: BTreeMap<(String, Date), Focused> = BTreeMap::new();
    for f in known.focus {
        let Some(end) = f.ended_at else { continue };
        let item = format!("focus:{}", f.id);
        if !recent(end) || used.contains(&item) || f.title.trim().is_empty() {
            continue;
        }
        let g = focus.entry((f.task_id.clone(), day(end))).or_insert((end, 0, f.title.trim().to_owned(), Vec::new()));
        g.0 = g.0.max(end);
        g.1 += (end.as_second() - f.started_at.as_second()).max(0);
        g.3.push(item);
    }
    for ((task, d), (at, secs, title, mut items)) in focus {
        let minutes = secs / 60;
        if minutes < MIN_FOCUS_MINUTES {
            continue;
        }
        items.sort();
        let text = format!("Spent {} focused on “{title}”", minutes_words(minutes));
        offer(format!("focus:{task}:{d}"), SourceKind::Focus, at, text, items);
    }

    out.sort_by(|a, b| b.at.cmp(&a.at).then(a.id.cmp(&b.id)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Kind;
    use crate::worklog::ActivityType;

    fn at(s: &str) -> Timestamp {
        s.parse().unwrap()
    }
    fn now() -> Timestamp {
        at("2026-11-04T17:00:00Z")
    }

    fn done(title: &str, when: &str) -> Task {
        let mut t = Task::new(title, at("2026-10-01T09:00:00Z"));
        t.status = Status::Done { at: at(when) };
        t
    }

    fn slot(list: &str, filled: &str) -> Slot {
        let mut s = Slot::new(list.into(), at("2026-11-04T10:00:00Z"), at("2026-10-01T09:00:00Z"));
        s.state = SlotState::Filled { entry_id: uuid::Uuid::now_v7().to_string(), at: at(filled) };
        s
    }

    fn get(known: Known, used: &HashSet<String>) -> Vec<Offer> {
        offers(known, used, &HashMap::new(), &TimeZone::UTC, now())
    }

    #[test]
    fn finished_work_becomes_suggestions() {
        let list = WaitList::new("ENT Clinic A");
        let mut order = Task::new("Sterile packs", at("2026-10-20T09:00:00Z"));
        order.workflow = Some(Workflow::Procurement {
            stage: Stage::Received,
            supplier: "Supplier A".into(),
            quote_ref: String::new(),
            po_ref: "PO-17".into(),
            quantity: 20,
            received: 20,
            expected: None,
            invoice_ref: String::new(),
        });
        order.updated_at = at("2026-11-03T11:00:00Z");
        let mut delivery = done("Stock delivery", "2026-11-02T12:00:00Z");
        delivery.workflow = Some(Workflow::Delivery {
            window_end: None,
            receiver: "Stores".into(),
            confirmed_at: Some(at("2026-11-02T11:30:00Z")),
        });
        let tasks = [
            done("Chase POs for dressings", "2026-11-04T15:00:00Z"),
            done("Gloves", "2026-11-03T09:00:00Z"),
            order,
            delivery,
        ];
        let slots = [slot(&list.id, "2026-11-04T09:00:00Z"), slot(&list.id, "2026-11-04T10:00:00Z")];
        let focus = [FocusSession {
            id: "f1".into(),
            task_id: "t9".into(),
            title: "Validate the ortho list".into(),
            started_at: at("2026-11-04T13:00:00Z"),
            ended_at: Some(at("2026-11-04T14:20:00Z")),
            device: String::new(),
            extra: Default::default(),
        }];
        let got = get(
            Known { tasks: &tasks, slots: &slots, lists: std::slice::from_ref(&list), focus: &focus },
            &HashSet::new(),
        );
        let texts: Vec<&str> = got.iter().map(|o| o.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "Chase POs for dressings",
                "Spent 1 hour 20 minutes focused on “Validate the ortho list”",
                "Filled 2 cancelled slots in “ENT Clinic A”",
                "Received all 20 items on order: Sterile packs",
                "Finished: Gloves",
                "Delivery received: Stock delivery",
            ],
            "newest first"
        );
        let by = |k: SourceKind| got.iter().find(|o| o.kind == k).unwrap();
        assert_eq!(by(SourceKind::Task).reading.activity, ActivityType::Chasing);
        let slots_offer = by(SourceKind::ClinicSlots);
        assert_eq!(slots_offer.reading.activity, ActivityType::CancellationSlots);
        assert_eq!((slots_offer.reading.quantity, slots_offer.items.len()), (Some(2.0), 2));
        assert_eq!(slots_offer.id, format!("slots:{}:2026-11-04", list.id));
        let order = by(SourceKind::Procurement);
        assert_eq!((order.reading.activity, order.reading.quantity), (ActivityType::Procurement, Some(20.0)));
        assert_eq!(by(SourceKind::Delivery).day, "2026-11-02".parse().unwrap());
        assert_eq!(by(SourceKind::Focus).items, vec!["focus:f1".to_string()]);
    }

    #[test]
    fn used_old_open_and_counter_items_are_left_out() {
        let mut counter = Task::new("Calls", at("2026-10-01T09:00:00Z"));
        counter.kind = Kind::Tally { unit: "calls".into() };
        let mut cancelled = done("Clinic B session", "2026-11-04T12:00:00Z");
        cancelled.workflow = Some(Workflow::Session { list_id: "l".into(), minutes: 60, cancelled: true });
        let taken = done("Typed 20 letters", "2026-11-04T12:00:00Z");
        let tasks = [
            done("Booked the interpreter", "2026-10-20T09:00:00Z"), // 15 days ago
            Task::new("Open job", at("2026-11-04T09:00:00Z")),
            counter,
            cancelled,
            taken.clone(),
        ];
        let slots = [slot("l1", "2026-11-04T09:00:00Z"), slot("l1", "2026-11-04T10:00:00Z")];
        let short = FocusSession {
            id: "f".into(),
            task_id: "t".into(),
            title: "Filing".into(),
            started_at: at("2026-11-04T13:00:00Z"),
            ended_at: Some(at("2026-11-04T13:04:00Z")),
            device: String::new(),
            extra: Default::default(),
        };
        let used: HashSet<String> = [format!("task:{}", taken.id), format!("slot:{}", slots[0].id)].into();
        let got = get(Known { tasks: &tasks, slots: &slots, lists: &[], focus: &[short] }, &used);
        assert_eq!(got.len(), 1, "{got:#?}");
        assert_eq!(got[0].text, "Filled a cancelled slot in clinic", "only the slot not yet used");
        assert_eq!(got[0].items, vec![format!("slot:{}", slots[1].id)]);
    }

    #[test]
    fn minutes_read_plainly() {
        assert_eq!(minutes_words(45), "45 minutes");
        assert_eq!(minutes_words(60), "1 hour");
        assert_eq!(minutes_words(121), "2 hours 1 minute");
    }
}
