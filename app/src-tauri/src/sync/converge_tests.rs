//! Whole-system check: three simulated devices make random edits (seeded),
//! sync in a random order and go offline for a while; once all of them
//! sync until nothing moves, every synced record must be the same on all
//! three, and no edit may be lost unless some device lists it in "Changes
//! replaced on another device" (or it is part of a booking clash, shown
//! as a card instead).
//!
//! The in-memory runs are quick; `SACHIVA_SEEDS=200` runs more. The same
//! script runs against a local Brahma server in `bridge/live.rs`.

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};

use brahma_sync::KeptEdit;
use sachiva_core::clinic::{Entry as Ref, EntryState, Slot, SlotState};
use sachiva_core::jiff::SignedDuration;
use sachiva_core::model::{Importance, Kind, Repeat, Span, Task};
use sachiva_core::reminders::{Ack, AckAction};
use sachiva_core::store::sync::{RowData, SYNCED_SETTINGS};
use sachiva_core::waitlist::{Figures, WaitList};
use serde_json::Value;

use super::Cycle;
use super::bridge::{self, Bridge};
use super::testkit::{Device, Down, Mem, UTC, now};

/// splitmix64: small, seeded, the same on every machine.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed ^ 0x9e37_79b9_7f4a_7c15)
    }
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    pub fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
    pub fn pick<'a, T>(&mut self, v: &'a [T]) -> Option<&'a T> {
        if v.is_empty() { None } else { v.get(self.below(v.len())) }
    }
}

/// How the devices reach the server: in memory, or a live local server.
pub trait Net {
    fn sync(&mut self, i: usize, d: &mut Device, force: bool) -> Cycle;
}

pub struct MemNet(pub Mem);

impl Net for MemNet {
    fn sync(&mut self, _: usize, d: &mut Device, force: bool) -> Cycle {
        d.cycle(&self.0, force)
    }
}

/// A version of a record: its JSON and trash time, `None` once deleted.
type Version = Option<(String, Option<i64>)>;
type Key = (String, String);

fn version(row: Option<&RowData>) -> Version {
    row.map(|r| (r.json.clone(), r.trashed))
}

fn kept_version(k: &KeptEdit) -> Version {
    let deleted = match k.row.get("deleted") {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        _ => false,
    };
    if deleted {
        return None;
    }
    let json = k.row.get("json").and_then(Value::as_str).unwrap_or("").to_string();
    Some((json, k.row.get("trashed").and_then(Value::as_i64)))
}

/// Kinds where a lost version is settled without the list, by design:
/// a reminder answer (the newer stands), a milestone (the earliest day is
/// kept), counts (each has its own id, never edited).
const EXEMPT: &[&str] = &["reminder_ack", "work_log_milestone", "count"];

/// Every version a user made that no device has knowingly replaced yet.
#[derive(Default)]
pub struct Oracle {
    frontier: BTreeMap<Key, BTreeSet<Version>>,
    /// Versions some device saw and replaced: making one of them again
    /// (trash then restore, edit then edit back) changes nothing the
    /// account does not already hold, so a newer edit elsewhere may win.
    replaced: BTreeMap<Key, BTreeSet<Version>>,
    /// Every record any device has queued.
    universe: BTreeSet<Key>,
}

impl Oracle {
    fn snapshot(&self, d: &Device) -> BTreeMap<Key, Version> {
        let s = d.store.borrow();
        self.universe.iter().map(|k| (k.clone(), version(s.synced_row(&k.0, &k.1).unwrap().as_ref()))).collect()
    }

    /// Note what one user action on `d` wrote: the versions it replaced
    /// were seen there, so they were replaced knowingly.
    fn after(&mut self, d: &Device, before: &BTreeMap<Key, Version>) {
        let queued = d.store.borrow().drain_queue(u32::MAX as usize).unwrap();
        for q in queued {
            let key = (q.entity.clone(), q.id.clone());
            let now = version(q.row.as_ref());
            let was = before.get(&key).cloned().unwrap_or(None);
            self.universe.insert(key.clone());
            if now == was {
                continue;
            }
            self.replaced.entry(key.clone()).or_default().insert(was.clone());
            let f = self.frontier.entry(key).or_default();
            f.remove(&was);
            f.insert(now);
        }
    }

    /// A clash settled on `d`: its rows are what the user chose there,
    /// with both sides on the card. Two devices settling the same clash at
    /// once is the same kind of choice: one stands, and if the two choices
    /// do not fit together the card comes back.
    fn settled(&mut self, d: &Device, keys: &[Key]) {
        let s = d.store.borrow();
        for k in keys {
            let v = version(s.synced_row(&k.0, &k.1).unwrap().as_ref());
            self.replaced.entry(k.clone()).or_default().insert(v.clone());
            self.frontier.insert(k.clone(), BTreeSet::from([v]));
        }
    }

    /// A replaced version the user dismissed on purpose.
    fn dismissed(&mut self, key: &Key, v: &Version) {
        if let Some(f) = self.frontier.get_mut(key) {
            f.remove(v);
        }
    }
}

/// What a run found.
#[derive(Debug, Default)]
pub struct Report {
    pub ops: usize,
    pub refused: usize,
    pub records: usize,
    pub replaced: usize,
    pub clashes: usize,
    pub rounds_to_settle: usize,
}

/// One user action on device `i`. Errors are refusals the app shows
/// (stale edit, held record, focus on another device): never panics.
fn act(rng: &mut Rng, d: &Device, step: usize, oracle: &mut Oracle) -> bool {
    let t = now() + SignedDuration::from_mins(step as i64);
    let tasks = d.store.borrow().tasks().unwrap();
    let open: Vec<&Task> = tasks.iter().filter(|t| !t.is_done()).collect();
    let tallies: Vec<&Task> = tasks.iter().filter(|t| matches!(t.kind, Kind::Tally { .. })).collect();
    let lists = d.store.borrow().waitlists().unwrap();
    let before = oracle.snapshot(d);
    let mut clash_keys: Vec<Key> = Vec::new();
    let mut dismissed: Option<(Key, Version)> = None;
    let op = rng.below(24);
    let ok = {
        let mut s = d.store.borrow_mut();
        match op {
            0..=2 => {
                let mut task = Task::new(format!("Job {step}"), t);
                if rng.chance(50) {
                    task.due = Some(t + SignedDuration::from_hours(rng.below(48) as i64));
                }
                if rng.chance(30) {
                    task.repeat = Some(Repeat::Daily { every: 1 });
                    task.due.get_or_insert(t + SignedDuration::from_hours(3));
                }
                if rng.chance(20) {
                    task.kind = Kind::Tally { unit: "calls".into() };
                }
                s.save(&task, t).is_ok()
            }
            3..=4 => match rng.pick(&open) {
                Some(task) => {
                    let mut e = (*task).clone();
                    if rng.chance(50) {
                        e.title = format!("{} ({step})", task.title.split(" (").next().unwrap_or(""));
                    } else {
                        e.notes = format!("note {step}");
                    }
                    if rng.chance(20) {
                        e.importance = Importance::High;
                    }
                    s.save(&e, t).is_ok()
                }
                None => false,
            },
            5 => rng.pick(&open).is_some_and(|task| s.delete(&task.id, t).is_ok()),
            6 => {
                let trash = s.trash().unwrap();
                rng.pick(&trash).is_some_and(|x| s.restore(&x.task.id, t).is_ok())
            }
            7 => rng.pick(&open).is_some_and(|task| s.complete(&task.id, t, &UTC).is_ok()),
            8 => rng.pick(&tallies).is_some_and(|task| s.add_count(&task.id, 1 + rng.below(4) as i64, "", t).is_ok()),
            9 => s.save_waitlist(&WaitList::new(format!("Clinic {step}")), t).is_ok(),
            10 => rng.pick(&lists).is_some_and(|l| {
                let r = Ref::new(l.id.clone(), format!("REF-{step:03}"), "2026-12-14".parse().unwrap(), t);
                s.save_clinic_entry(r, t).is_ok()
            }),
            11 => rng.pick(&lists).is_some_and(|l| {
                let start = now() + SignedDuration::from_hours(2 + rng.below(6) as i64);
                s.save_clinic_slot(Slot::new(l.id.clone(), start, t), t).is_ok()
            }),
            12 | 13 => {
                // Fill an open slot with a waiting reference (often the same
                // one on two devices: the clash this check is after).
                let slots: Vec<Slot> =
                    s.clinic_slots().unwrap().into_iter().filter(|x| x.state == SlotState::Open).collect();
                let waiting: Vec<Ref> =
                    s.clinic_entries().unwrap().into_iter().filter(|e| e.state == EntryState::Waiting).collect();
                match (slots.first().filter(|_| rng.chance(70)).or(rng.pick(&slots)), rng.pick(&waiting)) {
                    (Some(slot), Some(e)) => {
                        let entry = if rng.chance(85) { Some(e.id.as_str()) } else { None };
                        s.close_clinic_slot(&slot.id, slot.revision, entry, t, &UTC).is_ok()
                    }
                    _ => false,
                }
            }
            14 => {
                let clashes = s.clinic_clashes().unwrap();
                match rng.pick(&clashes) {
                    Some(c) => {
                        let keep = rng.pick(&c.keep).cloned();
                        let ok = s.resolve_clinic_clash(&c.id, keep.as_ref(), t).is_ok();
                        clash_keys.extend(c.slot_ids.iter().map(|id| ("clinic_slot".to_string(), id.clone())));
                        clash_keys.extend(c.entry_ids.iter().map(|id| ("clinic_entry".to_string(), id.clone())));
                        ok
                    }
                    None => false,
                }
            }
            15 => s.log_done(&format!("Typed {} clinic letters", 1 + rng.below(30)), &UTC, t).is_ok(),
            16 => {
                let log = s.work_log().unwrap();
                rng.pick(&log).is_some_and(|e| {
                    s.edit_work_log_text(&e.id, e.revision, &format!("Booked {} patients", 1 + step % 9), &UTC, t)
                        .is_ok()
                })
            }
            17 => rng.pick(&open).is_some_and(|task| {
                let moment = task.due.unwrap_or(t);
                let action = [AckAction::Dismissed, AckAction::Done, AckAction::Snoozed][rng.below(3)];
                let until = (action == AckAction::Snoozed).then(|| moment + SignedDuration::from_mins(30));
                s.ack_reminder(&Ack::new(&task.id, moment, action, until, t)).is_ok()
            }),
            18 => {
                let settings = sachiva_core::reminders::Settings { weekends: rng.chance(50), ..Default::default() };
                let a = s.set("reminders.settings", &settings).is_ok();
                let f = sachiva_core::worklog::friday::Friday { on: rng.chance(50), ..Default::default() };
                let b = s.set(sachiva_core::worklog::friday::KEY, &f).is_ok();
                if rng.chance(30) {
                    let _ = s.set(sachiva_core::worklog::friday::TAKEN_KEY, &t);
                }
                a && b
            }
            19 => {
                // Device-only settings: never sent.
                let _ = s.set("theme", &format!("theme-{step}"));
                let _ = s.set("ai_help", &true);
                let _ = s.set(sachiva_core::reminders::DEVICE_KEY, &sachiva_core::reminders::OnDevice::Never);
                s.set("device.name", &format!("Desk {step}")).is_ok()
            }
            20 => s.undo().is_ok_and(|u| u.is_some()),
            21 => {
                drop(s);
                let list = d.bridge.replaced(&d.store.borrow(), &d.sync, &UTC).unwrap();
                match rng.pick(&list) {
                    Some(r) if rng.chance(50) => d
                        .bridge
                        .restore(&mut d.store.borrow_mut(), &d.sync, &r.table, &r.id, Some(&r.stamp), now())
                        .is_ok(),
                    Some(r) => {
                        let e = bridge::entity(&r.table).unwrap_or("").to_string();
                        let k = d.sync.kept_edits().unwrap().into_iter().find(|k| {
                            k.table == r.table
                                && k.id == r.id
                                && k.row.get("hlc").and_then(Value::as_str) == Some(r.stamp.as_str())
                        });
                        if let Some(k) = k {
                            dismissed = Some(((e, r.id.clone()), kept_version(&k)));
                        }
                        Bridge::dismiss(&d.sync, &r.table, &r.id, Some(&r.stamp)).is_ok()
                    }
                    None => false,
                }
            }
            22 => {
                let focus = s.focus_sessions().unwrap();
                match focus.iter().find(|f| f.ended_at.is_none()) {
                    Some(f) => s.stop_focus(&f.id, t).is_ok(),
                    None => rng.pick(&open).is_some_and(|task| s.start_focus(&task.id, t).is_ok()),
                }
            }
            _ => match (rng.chance(50), rng.pick(&lists)) {
                (true, Some(l)) => {
                    let mut f = Figures::empty(&l.id, Span::Week, "2026-11-30".parse().unwrap(), 4);
                    f.total = Some(10 + rng.below(20) as u32);
                    s.save_figures(&f, t).is_ok()
                }
                _ => s.purge(t + SignedDuration::from_hours(24 * 31), 30).is_ok_and(|n| n > 0),
            },
        }
    };
    if trace() {
        let changed: Vec<String> = d
            .store
            .borrow()
            .drain_queue(u32::MAX as usize)
            .unwrap()
            .into_iter()
            .filter(|q| before.get(&(q.entity.clone(), q.id.clone())).cloned().flatten() != version(q.row.as_ref()))
            .map(|q| format!("{}:{}", q.entity, &q.id[q.id.len().saturating_sub(6)..]))
            .collect();
        eprintln!("step {step} dev {} op {op} ok={ok} wrote {changed:?}", &d.id()[..4]);
    }
    oracle.after(d, &before);
    if !clash_keys.is_empty() {
        oracle.settled(d, &clash_keys);
    }
    if let Some((k, v)) = dismissed {
        oracle.dismissed(&k, &v);
    }
    ok
}

fn trace() -> bool {
    std::env::var_os("SACHIVA_TRACE").is_some()
}

/// Sync every device until a whole round moves nothing. Returns the rounds.
fn settle(devices: &mut [Device], net: &mut impl Net) -> usize {
    for round in 1..=12 {
        let mut moved = 0;
        for (i, d) in devices.iter_mut().enumerate() {
            // What this device sends counts as movement too: the others
            // have not seen it yet.
            let waiting = d.store.borrow().queued().unwrap() + d.sync.pending().unwrap() as usize;
            let c = net.sync(i, d, true);
            moved += waiting + c.applied + d.store.borrow().queued().unwrap() + d.sync.pending().unwrap() as usize;
        }
        if moved == 0 {
            return round;
        }
    }
    panic!("still moving after 12 rounds");
}

/// The script for `seed`: `ops` user actions spread over three devices.
pub fn script(seed: u64, ops: usize, devices: &mut [Device], net: &mut impl Net) -> Report {
    assert_eq!(devices.len(), 3);
    let mut rng = Rng::new(seed);
    let mut oracle = Oracle::default();
    let mut report = Report::default();
    // Offline for this many more ticks.
    let mut away = [0usize; 3];
    for (i, d) in devices.iter_mut().enumerate() {
        net.sync(i, d, true);
    }
    for step in 0..ops {
        let i = rng.below(3);
        report.ops += 1;
        if !act(&mut rng, &devices[i], step, &mut oracle) {
            report.refused += 1;
        }
        // Now and then some devices sync, in a random order.
        if rng.chance(40) {
            let mut order = [0usize, 1, 2];
            for k in (1..3).rev() {
                order.swap(k, rng.below(k + 1));
            }
            for &j in &order {
                if away[j] > 0 {
                    away[j] -= 1;
                    if rng.chance(50) {
                        // Tries, and fails: the change stays queued here.
                        let _ = devices[j].try_cycle(Down, false);
                    }
                    continue;
                }
                if rng.chance(10) {
                    away[j] = 1 + rng.below(6);
                    continue;
                }
                if rng.chance(70) {
                    let c = net.sync(j, &mut devices[j], rng.chance(50));
                    if trace() {
                        eprintln!("  sync dev {} applied {} held {}", &devices[j].id()[..4], c.applied, c.held);
                    }
                }
            }
        }
    }
    report.rounds_to_settle = settle(devices, net);
    check(devices, &oracle, &mut report);
    report
}

/// Every device holds the same records; nothing a user made is lost
/// without a replaced-list entry or a clash card; nothing device-only left.
fn check(devices: &[Device], oracle: &Oracle, report: &mut Report) {
    let want = devices[0].records();
    for (i, d) in devices.iter().enumerate().skip(1) {
        let got = d.records();
        if got != want {
            let diff: Vec<&Key> = want
                .keys()
                .chain(got.keys())
                .filter(|k| want.get(*k) != got.get(*k))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            let show: Vec<String> = diff
                .iter()
                .take(5)
                .map(|k| format!("{k:?}: dev0={:?} dev{i}={:?}", want.get(*k), got.get(*k)))
                .collect();
            let mut why = Vec::new();
            for k in diff.iter().take(3) {
                for (j, d) in devices.iter().enumerate() {
                    let row = d.sync.get(&bridge::table(&k.0), &k.1).unwrap();
                    let kept = d.sync.kept_edits().unwrap().into_iter().filter(|x| x.id == k.1).count();
                    let held = d.bridge.held().unwrap().into_iter().filter(|h| h.id == k.1).count();
                    why.push(format!(
                        "  dev{j} {}: sync.db hlc {:?} deleted {:?} same-as-store {} kept {kept} held {held} queued {}",
                        &d.id()[..4],
                        row.as_ref().map(|r| r.hlc.clone()),
                        row.as_ref().map(|r| r.deleted),
                        row.as_ref().and_then(|r| match bridge::decode(r, bridge::FORMAT) {
                            bridge::Incoming::Row(x) => Some(x),
                            _ => None,
                        }) == d.store.borrow().synced_row(&k.0, &k.1).unwrap(),
                        d.store.borrow().drain_queue(u32::MAX as usize).unwrap().iter().any(|q| q.id == k.1),
                    ));
                }
            }
            panic!("device {i} differs in {} records:\n{}\n{}", diff.len(), show.join("\n"), why.join("\n"));
        }
    }
    report.records = want.len();
    for d in devices {
        assert_eq!(d.bridge.inbox().unwrap(), 0);
        assert!(d.bridge.held().unwrap().is_empty(), "{:?}", d.bridge.held());
        assert_eq!(d.store.borrow().queued().unwrap(), 0);
        assert_eq!(d.sync.pending().unwrap(), 0);
        // Only the shared settings ever reach the account.
        for r in d.sync.rows(&bridge::table("setting")).unwrap() {
            assert!(SYNCED_SETTINGS.contains(&r.id.as_str()), "device-only setting synced: {}", r.id);
        }
        for t in ["theme", "ai_help", "device.name", sachiva_core::reminders::DEVICE_KEY] {
            assert!(d.sync.get(&bridge::table("setting"), t).unwrap().is_none(), "{t}");
        }
    }
    // Booking clashes: the same on every device.
    let clash_ids = |d: &Device| -> BTreeSet<String> {
        d.store.borrow().clinic_clashes().unwrap().into_iter().map(|c| c.id).collect()
    };
    let clashes = clash_ids(&devices[0]);
    for d in &devices[1..] {
        assert_eq!(clash_ids(d), clashes, "clash cards differ");
    }
    report.clashes = clashes.len();
    let in_clash: BTreeSet<Key> = devices[0]
        .store
        .borrow()
        .clinic_clashes()
        .unwrap()
        .into_iter()
        .flat_map(|c| {
            let s = c.slot_ids.into_iter().map(|id| ("clinic_slot".to_string(), id));
            s.chain(c.entry_ids.into_iter().map(|id| ("clinic_entry".to_string(), id))).collect::<Vec<_>>()
        })
        .collect();
    // Every replaced version any device lists.
    let mut listed: BTreeMap<Key, BTreeSet<Version>> = BTreeMap::new();
    for d in devices {
        for k in d.sync.kept_edits().unwrap() {
            if let Some(e) = bridge::entity(&k.table) {
                listed.entry((e.to_string(), k.id.clone())).or_default().insert(kept_version(&k));
            }
        }
        report.replaced += d.bridge.replaced(&d.store.borrow(), &d.sync, &UTC).unwrap().len();
    }
    let mut lost = Vec::new();
    for (key, versions) in &oracle.frontier {
        if EXEMPT.contains(&key.0.as_str()) || in_clash.contains(key) {
            continue;
        }
        let final_v = version(want.get(key));
        for v in versions {
            let seen = oracle.replaced.get(key).is_some_and(|r| r.contains(v));
            if *v != final_v && !seen && !listed.get(key).is_some_and(|l| l.contains(v)) {
                lost.push(format!("{key:?} lost {v:?} (final {final_v:?})"));
            }
        }
    }
    assert!(lost.is_empty(), "{} versions lost without a replaced-list entry:\n{}", lost.len(), lost.join("\n"));
}

/// Seeds to run: `SACHIVA_SEEDS` (default 12), from `SACHIVA_SEED_FROM`.
pub fn seeds(default: u64) -> std::ops::Range<u64> {
    let n = std::env::var("SACHIVA_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(default);
    let from = std::env::var("SACHIVA_SEED_FROM").ok().and_then(|s| s.parse().ok()).unwrap_or(1);
    from..from + n
}

/// Run `seeds`, collect the failing ones instead of stopping at the first.
pub fn run_seeds(range: std::ops::Range<u64>, ops: usize, mut one: impl FnMut(u64) -> Report) {
    let mut failed = Vec::new();
    let mut total = Report::default();
    for seed in range.clone() {
        match catch_unwind(AssertUnwindSafe(|| one(seed))) {
            Ok(r) => {
                total.ops += r.ops;
                total.refused += r.refused;
                total.records += r.records;
                total.replaced += r.replaced;
                total.clashes += r.clashes;
                total.rounds_to_settle = total.rounds_to_settle.max(r.rounds_to_settle);
            }
            Err(e) => {
                let msg = e
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_default();
                failed.push(format!("seed {seed}: {}", msg.lines().take(8).collect::<Vec<_>>().join("\n    ")));
            }
        }
    }
    eprintln!(
        "converge: seeds {range:?}, {ops} actions each: {} actions ({} refused), {} records, {} replaced listed, \
         {} clash cards at the end, settled within {} rounds; {} failed",
        total.ops,
        total.refused,
        total.records,
        total.replaced,
        total.clashes,
        total.rounds_to_settle,
        failed.len()
    );
    assert!(failed.is_empty(), "{} seeds failed:\n{}", failed.len(), failed.join("\n"));
}

#[test]
fn three_devices_converge_after_random_edits() {
    run_seeds(seeds(12), 120, |seed| {
        let server = Mem::default();
        let mut devices = [Device::new(), Device::new(), Device::new()];
        script(seed, 120, &mut devices, &mut MemNet(server))
    });
}
