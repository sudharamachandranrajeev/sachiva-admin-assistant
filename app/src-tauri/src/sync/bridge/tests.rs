//! The bridge: row encoding, held rows, crash safety, and two or three
//! simulated devices (each with its own sachiva.db and sync.db in a
//! temporary folder) over an in-memory server.

use std::collections::BTreeSet;

use brahma_sync::{SyncEngine, SyncStore};
use sachiva_core::clinic::{Entry as Ref, Slot};
use sachiva_core::jiff::{SignedDuration, Timestamp};
use sachiva_core::model::{Importance, Kind, Span, Task};
use sachiva_core::store::calendar::CalendarItem;
use sachiva_core::store::sync::{ENTITIES, UNDO_BLOCKED};
use sachiva_core::waitlist::{Figures, WaitList};
use sachiva_core::worklog::Learned;

use super::*;
use crate::sync::Pushed;
use crate::sync::testkit::{DEK, Device, Down, Mem, OWNER, UTC, VERSION, now};

fn at(s: &str) -> Timestamp {
    s.parse().unwrap()
}

fn row(values: Map<String, Value>, deleted: bool) -> Row {
    Row {
        table: table("task"),
        id: "t1".into(),
        hlc: "000000000001000-000000-abc".into(),
        deleted,
        values,
        children: None,
    }
}

fn data(json: &str) -> RowData {
    RowData { json: json.into(), updated: 1_764_493_200, trashed: None }
}

/// A row in the account as another Sachiva wrote it.
fn raw(values: Value) -> Map<String, Value> {
    values.as_object().unwrap().clone()
}

/// Sync until nothing moves: two rounds bring every device up to date.
fn settle(devices: &mut [&mut Device], server: &Mem) {
    for _ in 0..2 {
        for d in devices.iter_mut() {
            d.cycle(server, true);
        }
    }
}

#[test]
fn rows_encode_and_decode() {
    let d = RowData { json: r#"{"id":"t1"}"#.into(), updated: 42, trashed: Some(50) };
    let values = encode(Some(&d)).unwrap();
    assert_eq!(values["v"], json!(FORMAT));
    assert_eq!(decode(&row(values.clone(), false), FORMAT), Incoming::Row(d.clone()));
    let kept = RowData { trashed: None, ..d };
    assert_eq!(decode(&row(encode(Some(&kept)).unwrap(), false), FORMAT), Incoming::Row(kept));
    assert_eq!(decode(&row(values, true), FORMAT), Incoming::Gone, "a tombstone is a deletion");
    assert!(encode(None).is_none());
    // Settings have no time of their own.
    let setting = raw(json!({"json": "{}", "v": 1}));
    assert_eq!(
        decode(&row(setting, false), FORMAT),
        Incoming::Row(RowData { json: "{}".into(), updated: 0, trashed: None })
    );
}

#[test]
fn rows_this_sachiva_cannot_read_are_held() {
    let newer = raw(json!({"json": "{}", "v": 2, "updated": 1}));
    assert_eq!(decode(&row(newer.clone(), false), FORMAT), Incoming::Held(Hold::Newer(2)));
    assert!(matches!(decode(&row(newer, false), 2), Incoming::Row(_)), "a newer Sachiva reads it");
    for bad in [
        json!({"json": "{}"}),
        json!({"json": "{}", "v": "1"}),
        json!({"json": "{}", "v": 0}),
        json!({"v": 1}),
        json!({"json": 5, "v": 1}),
        json!({"json": "{}", "v": 1, "updated": "today"}),
        json!({"json": "{}", "v": 1, "trashed": "yes"}),
    ] {
        assert_eq!(decode(&row(raw(bad.clone()), false), FORMAT), Incoming::Held(Hold::Unreadable), "{bad}");
    }
}

#[test]
fn every_kind_of_record_has_a_table() {
    let t = tables();
    for (e, _, _) in ENTITIES {
        assert!(t.write.contains(&table(e)), "{e}");
        assert_eq!(entity(&table(e)), Some(*e));
    }
    assert!(t.write.contains(TABLE));
    assert!(t.write.contains(DEVICE_TABLE));
    assert!(t.write.contains(META_TABLE));
    assert_eq!(t.write.len(), ENTITIES.len() + 3);
    assert_eq!(entity(DEVICE_TABLE), None, "device names are not store records");
    assert_eq!(entity(META_TABLE), None, "the account's settings are not store records");
    assert_eq!(entity(TABLE), None);
    assert_eq!(entity("sachiva_inbox"), None);
    assert_eq!(entity("sachiva_history"), None);
}

/// One of every kind of record, through the app's own calls where there is
/// one, else as if it came from another device.
fn one_of_everything(d: &Device) -> Task {
    let mut s = d.store.borrow_mut();
    let mut t = Task::new("Stock check", now());
    t.due = Some(at("2026-11-30T16:00:00Z"));
    s.save(&t, now()).unwrap();
    t.importance = Importance::High;
    s.save(&t, now()).unwrap();
    let mut tally = Task::new("Calls", now());
    tally.kind = Kind::Tally { unit: "calls".into() };
    s.save(&tally, now()).unwrap();
    s.add_count(&tally.id, 3, "", now()).unwrap();
    s.create_template(&t.id, "Weekly stock", now()).unwrap();
    s.start_focus(&tally.id, now()).unwrap();
    let list = WaitList::new("Clinic A");
    s.save_waitlist(&list, now()).unwrap();
    let mut f = Figures::empty(&list.id, Span::Week, "2026-11-30".parse().unwrap(), 4);
    f.total = Some(12);
    s.save_figures(&f, now()).unwrap();
    let e = s
        .save_clinic_entry(Ref::new(list.id.clone(), "REF-A17".into(), "2026-12-01".parse().unwrap(), now()), now())
        .unwrap();
    let slot =
        s.save_clinic_slot(Slot::new(list.id.clone(), now() + SignedDuration::from_hours(2), now()), now()).unwrap();
    s.close_clinic_slot(&slot.id, slot.revision, Some(&e.id), now(), &UTC).unwrap();
    let levels = s.priority_levels().unwrap();
    s.save_priority_levels(levels, now()).unwrap();
    let mut huddle = Task::new("Team huddle", now());
    huddle.kind = Kind::Deadline;
    huddle.due = Some(at("2026-12-01T10:00:00Z"));
    s.import_calendar(vec![CalendarItem { uid: "cal-1".into(), task: huddle }], now()).unwrap();
    s.log_done("Filled 14 of 16 ENT cancellation slots", &UTC, now()).unwrap();
    s.set("reminders.settings", &sachiva_core::reminders::Settings { weekends: true, ..Default::default() }).unwrap();
    s.set(sachiva_core::worklog::friday::TAKEN_KEY, &now()).unwrap();
    let ack =
        sachiva_core::reminders::Ack::new(&t.id, now(), sachiva_core::reminders::AckAction::Dismissed, None, now());
    s.ack_reminder(&ack).unwrap();
    // No simple call makes these: they arrive as from another device, and
    // "Merge" sends them on.
    let learned = Learned { key: "fill|slots".into(), examples: 1, ..Default::default() };
    let remote = |entity: &str, id: &str, json: String| (entity.to_string(), id.to_string(), json);
    for (entity, id, json) in [
        remote("work_log_learning", "fill|slots", serde_json::to_string(&learned).unwrap()),
        remote("work_log_dismissed", "d1", json!({"id": "d1", "offer": "o1", "at": now()}).to_string()),
        remote("work_log_snoozed", "g1", json!({"id": "g1", "until": "2026-12-30", "at": now()}).to_string()),
        remote(
            "work_log_story",
            "s1",
            json!({"id": "s1", "title": "Clinic slots", "entryIds": [], "situation": [], "task": [], "action": [],
                   "result": [], "competencies": [], "ksf": [], "confirmed": false, "createdAt": now(),
                   "updatedAt": now(), "revision": 1})
            .to_string(),
        ),
    ] {
        s.apply_remote(&entity, &id, Some(&data(&json))).unwrap();
    }
    s.enqueue_all().unwrap();
    t
}

#[test]
fn every_kind_of_record_reaches_two_and_three_devices() {
    let server = Mem::default();
    let (mut a, mut b) = (Device::new(), Device::new());
    a.cycle(&server, true);
    b.cycle(&server, true);
    one_of_everything(&a);
    let sent = a.cycle(&server, false);
    assert!(sent.synced && sent.applied == 0);
    assert_eq!(a.store.borrow().queued().unwrap(), 0, "the queue is empty once the server holds it");
    assert_eq!(a.bridge.inbox().unwrap(), 0, "this device's own rows never come back in");
    let got = b.cycle(&server, true);
    let want = a.records();
    assert_eq!(got.applied, want.len());
    assert_eq!(b.records(), want);
    let kinds: BTreeSet<&str> = want.keys().map(|(e, _)| e.as_str()).collect();
    assert_eq!(kinds.len(), ENTITIES.len(), "one of every kind: {kinds:?}");
    assert_eq!(b.store.borrow().queued().unwrap(), 0, "applied rows are not sent back");
    assert_eq!(b.cycle(&server, true).applied, 0, "nothing applies twice");

    // A third device joins later and gets the whole history.
    let mut c = Device::new();
    c.cycle(&server, true);
    assert_eq!(c.records(), want);
    // Search, a derived table, is rebuilt there.
    let filter = sachiva_core::worklog::totals::Filter { text: "cancellation".into(), ..Default::default() };
    assert_eq!(c.store.borrow().search_work_log(&filter).unwrap().len(), 1);
    // Focus sessions keep the device that ran them.
    let devices: BTreeSet<String> = c.store.borrow().focus_sessions().unwrap().into_iter().map(|f| f.device).collect();
    assert_eq!(devices, BTreeSet::from([a.id()]));
    assert_eq!(a.store.borrow().device_id().unwrap(), a.id(), "the store took the sync client's id");
}

#[test]
fn deletions_trash_and_restore_travel() {
    let server = Mem::default();
    let (mut a, mut b, mut c) = (Device::new(), Device::new(), Device::new());
    settle(&mut [&mut a, &mut b, &mut c], &server);
    let t = Task::new("Book interpreter", now());
    let gone = Task::new("Old note", now());
    {
        let mut s = a.store.borrow_mut();
        s.save(&t, now()).unwrap();
        s.save(&gone, now()).unwrap();
        s.log_done("Typed 20 clinic letters", &UTC, now()).unwrap();
    }
    settle(&mut [&mut a, &mut b, &mut c], &server);
    assert_eq!(c.store.borrow().tasks().unwrap().len(), 2);

    // Trash on b: trashed on every device.
    b.store.borrow_mut().delete(&t.id, now()).unwrap();
    settle(&mut [&mut a, &mut b, &mut c], &server);
    for d in [&a, &c] {
        assert_eq!(d.store.borrow().trash().unwrap()[0].task.id, t.id);
    }
    // Restore on c.
    c.store.borrow_mut().restore(&t.id, now()).unwrap();
    settle(&mut [&mut a, &mut b, &mut c], &server);
    for d in [&a, &b] {
        assert!(d.store.borrow().trash().unwrap().is_empty());
        assert!(!d.store.borrow().task(&t.id).unwrap().is_done());
    }
    // Undoing the log entry on a removes it (and its milestone) everywhere,
    // as tombstones; so does a purge.
    a.store.borrow_mut().undo().unwrap().unwrap();
    a.store.borrow_mut().delete(&gone.id, now()).unwrap();
    assert_eq!(a.store.borrow_mut().purge(now() + SignedDuration::from_hours(24 * 31), 30).unwrap(), 1);
    settle(&mut [&mut a, &mut b, &mut c], &server);
    for d in [&a, &b, &c] {
        let s = d.store.borrow();
        assert!(s.task(&gone.id).is_err());
        assert!(s.trash().unwrap().is_empty());
        assert!(s.work_log().unwrap().is_empty());
    }
    assert_eq!(a.records(), c.records());
    assert_eq!(b.records(), c.records());
}

#[test]
fn counts_from_every_device_add_up() {
    let server = Mem::default();
    let (mut a, mut b, mut c) = (Device::new(), Device::new(), Device::new());
    settle(&mut [&mut a, &mut b, &mut c], &server);
    let mut tally = Task::new("Calls", now());
    tally.kind = Kind::Tally { unit: "calls".into() };
    a.store.borrow_mut().save(&tally, now()).unwrap();
    settle(&mut [&mut a, &mut b, &mut c], &server);
    // All three count offline at once.
    for (d, n) in [(&a, 3), (&b, 4), (&c, 5)] {
        d.store.borrow_mut().add_count(&tally.id, n, "", now()).unwrap();
    }
    settle(&mut [&mut a, &mut b, &mut c], &server);
    for d in [&a, &b, &c] {
        let counts = d.store.borrow().counts_of(&tally.id).unwrap();
        assert_eq!(counts.iter().map(|c| c.delta).sum::<i64>(), 12);
        assert_eq!(counts.len(), 3);
    }
}

#[test]
fn rows_arriving_out_of_order_still_apply() {
    let server = Mem::default();
    let (mut a, mut b, mut c) = (Device::new(), Device::new(), Device::new());
    settle(&mut [&mut a, &mut b, &mut c], &server);
    let list = WaitList::new("Clinic A");
    let mut tally = Task::new("Calls", now());
    tally.kind = Kind::Tally { unit: "calls".into() };
    {
        let mut s = a.store.borrow_mut();
        s.save_waitlist(&list, now()).unwrap();
        s.save(&tally, now()).unwrap();
    }
    a.cycle(&server, false);
    b.cycle(&server, true);
    let slot = {
        let mut s = b.store.borrow_mut();
        s.add_count(&tally.id, 2, "", now()).unwrap();
        s.save_clinic_slot(Slot::new(list.id.clone(), now(), now()), now()).unwrap()
    };
    b.cycle(&server, false);
    // c hears from b before it hears from a: a slot before its list, a
    // count before its job.
    server.hide(&a.id());
    assert!(c.cycle(&server, true).applied >= 2);
    assert_eq!(c.store.borrow().clinic_slots().unwrap()[0].id, slot.id);
    assert_eq!(c.store.borrow().counts_of(&tally.id).unwrap().len(), 1);
    server.show_all();
    c.cycle(&server, true);
    assert_eq!(c.store.borrow().waitlists().unwrap()[0].id, list.id);
    assert_eq!(c.store.borrow().task(&tally.id).unwrap().title, "Calls");
    a.cycle(&server, true);
    assert_eq!(c.records(), a.records());
}

#[test]
fn undo_says_why_after_another_device_changed_the_record() {
    let server = Mem::default();
    let (mut a, mut b) = (Device::new(), Device::new());
    settle(&mut [&mut a, &mut b], &server);
    let mut t = Task::new("Order gloves", now());
    a.store.borrow_mut().save(&t, now()).unwrap();
    settle(&mut [&mut a, &mut b], &server);
    // a's own sync never blocks a's undo.
    t.title = "Order gloves, size M".into();
    a.store.borrow_mut().save(&t, now()).unwrap();
    a.cycle(&server, false);
    assert_eq!(a.store.borrow_mut().undo().unwrap().unwrap().label, "edit “Order gloves, size M”");
    a.store.borrow_mut().save(&t, now()).unwrap();
    // b changes it; once a hears of it, a's undo is blocked.
    b.cycle(&server, true);
    let mut theirs = b.store.borrow().task(&t.id).unwrap();
    theirs.notes = "Back store".into();
    b.store.borrow_mut().save(&theirs, now()).unwrap();
    b.cycle(&server, false);
    a.cycle(&server, true);
    assert_eq!(a.store.borrow().task(&t.id).unwrap().notes, "Back store");
    assert!(matches!(a.store.borrow_mut().undo(), Err(sachiva_core::store::Error::Invalid(m)) if m == UNDO_BLOCKED));
}

#[test]
fn rows_from_a_newer_sachiva_are_held_until_this_one_updates() {
    let server = Mem::default();
    let mut a = Device::new();
    a.cycle(&server, true);
    let t = Task::new("From the future", now());
    let mut future = serde_json::to_value(&t).unwrap();
    future["sharedWith"] = json!(["team"]);
    // A newer Sachiva (row format 2) and a damaged record.
    let mut newer = SyncStore::memory(tables()).unwrap();
    newer.put(&table("task"), &t.id, raw(json!({"json": future.to_string(), "v": 2, "updated": 5}))).unwrap();
    newer.put(&table("task"), "bad", raw(json!({"json": r#"{"id":"bad","title":5}"#, "v": 1, "updated": 5}))).unwrap();
    newer.put(&table("setting"), "theme", raw(json!({"json": "\"dark\"", "v": 1}))).unwrap();
    let ok = Task::new("Readable", now());
    newer
        .put(&table("task"), &ok.id, raw(json!({"json": serde_json::to_string(&ok).unwrap(), "v": 1, "updated": 5})))
        .unwrap();
    SyncEngine::new(&mut newer, server.clone(), DEK, OWNER).run().unwrap();

    let c = a.cycle(&server, true);
    assert_eq!((c.applied, c.held), (1, 3));
    assert_eq!(a.store.borrow().tasks().unwrap().len(), 1, "only the readable one, and loading still works");
    assert!(a.bridge.is_held(&table("task"), &t.id).unwrap());
    let held = a.bridge.held().unwrap();
    assert_eq!(held.len(), 3);
    assert!(held.iter().any(|h| h.id == t.id && h.reason == "newer" && h.v == Some(2)));
    assert!(held.iter().any(|h| h.id == "bad" && h.reason == "unreadable"));
    assert!(held.iter().any(|h| h.id == "theme"), "a device-only setting is never applied");
    assert!(a.store.borrow().get::<String>("theme").unwrap().is_none());
    assert_eq!(a.bridge.inbox().unwrap(), 0);
    // Restarting the same app does not try them again.
    let mut a = a.restart(VERSION, FORMAT);
    assert_eq!(a.bridge.inbox().unwrap(), 0);
    assert_eq!(a.cycle(&server, false).applied, 0);

    // After an update that reads format 2, the held row applies from
    // sync.db with no new pull; the damaged one stays held.
    let mut a = a.restart("0.6.0", 2);
    assert_eq!(a.bridge.inbox().unwrap(), 3);
    let c = a.cycle(&server, false);
    assert_eq!((c.applied, c.held), (1, 2));
    assert!(!c.synced, "nothing to send");
    assert_eq!(a.store.borrow().task(&t.id).unwrap().title, "From the future");
    assert!(!a.bridge.is_held(&table("task"), &t.id).unwrap());
    assert!(a.bridge.is_held(&table("task"), "bad").unwrap());
    // Its fields from the newer app are kept when this device edits it.
    let mut here = a.store.borrow().task(&t.id).unwrap();
    here.title = "Edited here".into();
    a.store.borrow_mut().save(&here, now()).unwrap();
    a.cycle(&server, false);
    let sent = a.sync.get(&table("task"), &t.id).unwrap().unwrap();
    let sent: Value = serde_json::from_str(sent.text("json")).unwrap();
    assert_eq!(sent["sharedWith"], json!(["team"]));
}

#[test]
fn applying_twice_is_harmless() {
    let server = Mem::default();
    let (mut a, mut b) = (Device::new(), Device::new());
    settle(&mut [&mut a, &mut b], &server);
    let mut tally = Task::new("Calls", now());
    tally.kind = Kind::Tally { unit: "calls".into() };
    {
        let mut s = a.store.borrow_mut();
        s.save(&tally, now()).unwrap();
        s.add_count(&tally.id, 3, "", now()).unwrap();
        s.log_done("Booked 6 patients into clinic", &UTC, now()).unwrap();
    }
    a.cycle(&server, false);
    b.cycle(&server, true);
    let before = b.records();
    // Every row comes in again.
    b.bridge.conn.execute("INSERT INTO sachiva_inbox (tbl, id) SELECT tbl, id FROM brahma_rows", []).unwrap();
    let again = b.bridge.apply(&mut b.store.borrow_mut(), &b.sync).unwrap();
    assert!(again.applied >= 4);
    assert_eq!(b.records(), before);
    assert_eq!(b.store.borrow().counts_of(&tally.id).unwrap().len(), 1);
    assert_eq!(b.store.borrow().queued().unwrap(), 0);
    let filter = sachiva_core::worklog::totals::Filter { text: "patients".into(), ..Default::default() };
    assert_eq!(b.store.borrow().search_work_log(&filter).unwrap().len(), 1);
}

#[test]
fn a_crash_after_sending_does_not_send_twice() {
    let server = Mem::default();
    let mut a = Device::new();
    a.cycle(&server, true);
    a.store.borrow_mut().save(&Task::new("Scan letters", now()), now()).unwrap();
    // Staged and sent, then the app stops before the queue is cleared.
    let staged = a.bridge.stage(&a.store.borrow(), &mut a.sync).unwrap();
    assert_eq!(staged.wrote, 1);
    SyncEngine::new(&mut a.sync, server.clone(), DEK, OWNER).run().unwrap();
    let batches = server.batches();
    let mut a = a.restart(VERSION, FORMAT);
    assert_eq!(a.store.borrow().queued().unwrap(), 1, "still queued after the crash");
    let c = a.cycle(&server, false);
    assert!(!c.synced, "already on the server: not sent again");
    assert_eq!(server.batches(), batches);
    assert_eq!(a.store.borrow().queued().unwrap(), 0);
}

#[test]
fn offline_keeps_the_queue_and_writes_each_change_once() {
    let server = Mem::default();
    let mut a = Device::new();
    a.cycle(&server, true);
    let t = Task::new("Scan letters", now());
    a.store.borrow_mut().save(&t, now()).unwrap();
    assert!(a.try_cycle(Down, false).is_err());
    assert_eq!(a.store.borrow().queued().unwrap(), 1);
    assert_eq!(a.sync.pending().unwrap(), 1);
    let stamp = a.sync.get(&table("task"), &t.id).unwrap().unwrap().hlc;
    assert!(a.try_cycle(Down, false).is_err());
    assert_eq!(a.sync.get(&table("task"), &t.id).unwrap().unwrap().hlc, stamp, "not written again");
    let c = a.cycle(&server, false);
    assert!(c.synced);
    assert_eq!(a.store.borrow().queued().unwrap(), 0);
    assert_eq!(a.sync.pending().unwrap(), 0);
    let mut b = Device::new();
    b.cycle(&server, true);
    assert_eq!(b.store.borrow().task(&t.id).unwrap().title, t.title);
}

#[test]
fn a_crash_after_pulling_applies_on_the_next_start() {
    let server = Mem::default();
    let (mut a, mut b) = (Device::new(), Device::new());
    settle(&mut [&mut a, &mut b], &server);
    let t = Task::new("Confirm clinic list", now());
    a.store.borrow_mut().save(&t, now()).unwrap();
    a.cycle(&server, false);
    // b pulls, then stops before writing into its store.
    SyncEngine::new(&mut b.sync, server.clone(), DEK, OWNER).run().unwrap();
    assert_eq!(b.bridge.inbox().unwrap(), 1);
    let mut b = b.restart(VERSION, FORMAT);
    assert!(b.store.borrow().task(&t.id).is_err());
    assert_eq!(b.cycle(&server, false).applied, 1);
    assert_eq!(b.store.borrow().task(&t.id).unwrap().title, t.title);
    assert_eq!(b.bridge.inbox().unwrap(), 0);
}

#[test]
fn an_upgrade_pulls_everything_once() {
    let server = Mem::default();
    let mut a = Device::new();
    a.cycle(&server, true);
    let t = Task::new("Stock check", now());
    a.store.borrow_mut().save(&t, now()).unwrap();
    a.cycle(&server, false);
    // b ran the earlier Sachiva, which kept only the work-log row.
    let dir = tempfile::tempdir().unwrap();
    {
        let mut old = SyncStore::open(Device::sync_db(&dir), Tables::new(&[], &[TABLE])).unwrap();
        SyncEngine::new(&mut old, server.clone(), DEK, OWNER).run().unwrap();
        assert!(old.get(&table("task"), &t.id).unwrap().is_none());
    }
    let mut b = Device::open(dir, tables(), VERSION, FORMAT);
    assert_eq!(b.cycle(&server, true).applied, 1, "pulled again from the start");
    assert_eq!(b.store.borrow().task(&t.id).unwrap().title, t.title);
    // Later starts do not pull from the start again.
    let mut b = b.restart(VERSION, FORMAT);
    assert_eq!(SyncEngine::new(&mut b.sync, server.clone(), DEK, OWNER).pull().unwrap(), 0);
    let b = b.restart("0.6.0", FORMAT);
    let mut b = b;
    assert_eq!(SyncEngine::new(&mut b.sync, server.clone(), DEK, OWNER).pull().unwrap(), 0);
}

#[test]
fn signing_out_forgets_the_synced_rows_and_stops_queueing() {
    let server = Mem::default();
    let (mut a, mut b) = (Device::new(), Device::new());
    settle(&mut [&mut a, &mut b], &server);
    a.store.borrow_mut().save(&Task::new("Stock check", now()), now()).unwrap();
    a.cycle(&server, false);
    SyncEngine::new(&mut b.sync, server.clone(), DEK, OWNER).run().unwrap();
    // As sync_sign_out does.
    b.store.borrow_mut().set_sync_enabled(false).unwrap();
    b.sync.reset().unwrap();
    b.bridge.reset().unwrap();
    assert_eq!(b.bridge.inbox().unwrap(), 0);
    b.store.borrow_mut().save(&Task::new("Only here", now()), now()).unwrap();
    assert_eq!(b.store.borrow().queued().unwrap(), 0);
    // Signing in again: this device holds records, so it asks first.
    let c = b.cycle(&server, true);
    assert_eq!(c.pushed, Pushed::NeedsChoice);
    assert!(!c.synced && !b.store.borrow().sync_enabled().unwrap());
    // Merge pulls everything once more and queues again.
    let c = b.first(&server, crate::sync::Start::Merge);
    assert!(c.applied >= 1);
    assert!(b.store.borrow().sync_enabled().unwrap());
    assert!(c.synced && matches!(c.pushed, Pushed::Synced { .. }));
    assert_eq!(b.store.borrow().queued().unwrap(), 0, "and sent");
    a.cycle(&server, true);
    assert!(a.store.borrow().tasks().unwrap().iter().any(|t| t.title == "Only here"));
}

/// "Changes replaced on another device" on `d`.
fn replaced(d: &Device) -> Vec<Replaced> {
    d.bridge.replaced(&d.store.borrow(), &d.sync, &UTC).unwrap()
}

#[test]
fn a_replaced_change_is_listed_and_restore_makes_it_win_everywhere() {
    let server = Mem::default();
    let (mut a, mut b) = (Device::new(), Device::new());
    settle(&mut [&mut a, &mut b], &server);
    let t = Task::new("Order gloves", now());
    a.store.borrow_mut().save(&t, now()).unwrap();
    settle(&mut [&mut a, &mut b], &server);
    // Both edit the same job offline; b's edit is the later one.
    a.store.borrow_mut().save(&Task { title: "Order gloves, size M".into(), ..t.clone() }, now()).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    b.store.borrow_mut().save(&Task { title: "Order gloves, size L".into(), ..t.clone() }, now()).unwrap();
    settle(&mut [&mut a, &mut b], &server);
    for d in [&a, &b] {
        assert_eq!(d.store.borrow().task(&t.id).unwrap().title, "Order gloves, size L");
    }
    // a's edit is not lost: b, where the clash was seen, lists it.
    let list = replaced(&b);
    assert_eq!(list.len(), 1, "{list:?}");
    let r = &list[0];
    assert_eq!(
        (r.kind.as_str(), r.title.as_str(), r.here, r.deleted, r.can_restore),
        ("Job", "Order gloves, size M", false, false, true)
    );
    assert!(replaced(&a).is_empty(), "a sent first and saw no clash");

    // Restore makes it the current version on both devices, as one undo step.
    assert!(b.bridge.restore(&mut b.store.borrow_mut(), &b.sync, &r.table, &r.id, Some(&r.stamp), now()).unwrap());
    assert!(replaced(&b).is_empty());
    settle(&mut [&mut a, &mut b], &server);
    for d in [&a, &b] {
        assert_eq!(d.store.borrow().task(&t.id).unwrap().title, "Order gloves, size M");
        assert!(replaced(d).is_empty());
    }
    assert_eq!(b.store.borrow_mut().undo().unwrap().unwrap().label, "restore a replaced change");
    settle(&mut [&mut a, &mut b], &server);
    assert_eq!(a.store.borrow().task(&t.id).unwrap().title, "Order gloves, size L", "the undo syncs too");

    // Dismiss forgets one: the newer change stays.
    let s = Task::new("Scan letters", now());
    a.store.borrow_mut().save(&s, now()).unwrap();
    settle(&mut [&mut a, &mut b], &server);
    a.store.borrow_mut().save(&Task { notes: "Mine".into(), ..s.clone() }, now()).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    b.store.borrow_mut().save(&Task { notes: "Theirs".into(), ..s.clone() }, now()).unwrap();
    settle(&mut [&mut a, &mut b], &server);
    let list = replaced(&b);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].title, "Scan letters");
    Bridge::dismiss(&b.sync, &list[0].table, &list[0].id, Some(&list[0].stamp)).unwrap();
    assert!(replaced(&b).is_empty());
    settle(&mut [&mut a, &mut b], &server);
    for d in [&a, &b] {
        assert!(replaced(d).is_empty());
        assert_eq!(d.store.borrow().task(&s.id).unwrap().notes, "Theirs");
    }
}

#[test]
fn three_devices_editing_one_job_at_once_list_both_replaced_versions() {
    let server = Mem::default();
    let (mut a, mut b, mut c) = (Device::new(), Device::new(), Device::new());
    settle(&mut [&mut a, &mut b, &mut c], &server);
    let t = Task::new("Order gloves", now());
    a.store.borrow_mut().save(&t, now()).unwrap();
    settle(&mut [&mut a, &mut b, &mut c], &server);
    // All three edit offline; c's is the newest and c syncs last.
    for (d, size) in [(&a, "S"), (&b, "M"), (&c, "L")] {
        d.store.borrow_mut().save(&Task { title: format!("Order gloves, size {size}"), ..t.clone() }, now()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    a.cycle(&server, false);
    b.cycle(&server, false);
    c.cycle(&server, true);
    settle(&mut [&mut a, &mut b, &mut c], &server);
    // b saw a's and c saw both: every replaced version is listed, none dropped.
    let mut titles: Vec<String> = replaced(&c).into_iter().map(|r| r.title).collect();
    titles.sort();
    assert_eq!(titles, ["Order gloves, size M", "Order gloves, size S"], "neither is dropped");
    // Each has its own stamp: Restore picks the one asked for.
    let list = replaced(&c);
    let s = list.iter().find(|r| r.title.ends_with("size S")).unwrap();
    assert_ne!(list[0].stamp, list[1].stamp);
    c.bridge.restore(&mut c.store.borrow_mut(), &c.sync, &s.table, &s.id, Some(&s.stamp), now()).unwrap();
    assert_eq!(replaced(&c).len(), 1);
    assert_eq!(replaced(&c)[0].title, "Order gloves, size M");
    settle(&mut [&mut a, &mut b, &mut c], &server);
    for d in [&a, &b, &c] {
        assert_eq!(d.store.borrow().task(&t.id).unwrap().title, "Order gloves, size S");
    }
}

/// A list, one open slot two hours from now and two waiting references,
/// made on `a` and synced to `b`.
fn clinic(a: &mut Device, b: &mut Device, server: &Mem) -> (Slot, Slot, Ref, Ref) {
    settle(&mut [a, b], server);
    let list = WaitList::new("Clinic A");
    let mut s = a.store.borrow_mut();
    s.save_waitlist(&list, now()).unwrap();
    let target = "2026-12-10".parse().unwrap();
    let e1 = s.save_clinic_entry(Ref::new(list.id.clone(), "REF-A17".into(), target, now()), now()).unwrap();
    let e2 = s.save_clinic_entry(Ref::new(list.id.clone(), "REF-B18".into(), target, now()), now()).unwrap();
    let start = now() + SignedDuration::from_hours(2);
    let s1 = s.save_clinic_slot(Slot::new(list.id.clone(), start, now()), now()).unwrap();
    let s2 =
        s.save_clinic_slot(Slot::new(list.id.clone(), start + SignedDuration::from_hours(1), now()), now()).unwrap();
    drop(s);
    settle(&mut [a, b], server);
    (s1, s2, e1, e2)
}

fn clashes(d: &Device) -> Vec<crate::clinic::ClashView> {
    let s = d.store.borrow();
    let names = device_names(&d.sync).unwrap();
    let by = |e: &str, id: &str| device_words(Bridge::written_by(&d.sync, e, id).unwrap().as_deref(), &names);
    crate::clinic::clash_views(
        &s.clinic_clashes().unwrap(),
        &s.clinic_slots().unwrap(),
        &s.clinic_entries().unwrap(),
        &s.waitlists().unwrap(),
        &UTC,
        by,
    )
}

#[test]
fn two_references_booked_into_one_slot_clash_on_both_devices_until_settled() {
    let server = Mem::default();
    let (mut a, mut b) = (Device::new(), Device::new());
    let (s1, _, e1, e2) = clinic(&mut a, &mut b, &server);
    // Each device fills the same slot offline, with a different reference.
    a.store.borrow_mut().close_clinic_slot(&s1.id, s1.revision, Some(&e1.id), now(), &UTC).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    b.store.borrow_mut().close_clinic_slot(&s1.id, s1.revision, Some(&e2.id), now(), &UTC).unwrap();
    settle(&mut [&mut a, &mut b], &server);
    let (on_a, on_b) = (clashes(&a), clashes(&b));
    assert_eq!(on_a.len(), 1, "{on_a:?}");
    assert_eq!(on_b.len(), 1);
    let c = &on_a[0];
    assert_eq!(c.kind, sachiva_core::clinic::ClashKind::SharedSlot);
    assert_eq!(c.title, "Booking clash: check before calling anyone");
    assert_eq!(c.slots, vec!["Clinic A · Mon 30 Nov, 11:00".to_string()]);
    let short_b = &b.id()[..4];
    assert!(c.bookings.iter().any(|x| x.starts_with("REF-A17 in Clinic A · Mon 30 Nov, 11:00, booked on this device")));
    assert!(c.bookings.iter().any(|x| x.starts_with("REF-B18") && x.contains(&format!("another device ({short_b})"))));
    let labels: Vec<&str> = on_b[0].options.iter().map(|o| o.label.as_str()).collect();
    assert_eq!(labels, ["Keep REF-A17, return REF-B18 to waiting", "Keep REF-B18, return REF-A17 to waiting"]);
    // The losing slot write is left to the card, not the replaced list.
    assert!(replaced(&a).iter().chain(replaced(&b).iter()).all(|r| !r.table.contains("clinic")));
    // Nothing is fixed on its own: another sync leaves it.
    settle(&mut [&mut a, &mut b], &server);
    assert_eq!(clashes(&a).len(), 1);

    // Settled on b, it clears on both; one undoable change.
    let keep = on_b[0].options.iter().find(|o| o.label.starts_with("Keep REF-A17")).unwrap().keep.clone();
    b.store.borrow_mut().resolve_clinic_clash(&on_b[0].id, keep.as_ref(), now()).unwrap();
    b.bridge.review(&mut b.store.borrow_mut(), &b.sync).unwrap();
    settle(&mut [&mut a, &mut b], &server);
    for d in [&a, &b] {
        assert!(clashes(d).is_empty());
        assert!(replaced(d).is_empty(), "{:?}", replaced(d));
        let entries = d.store.borrow().clinic_entries().unwrap();
        let state = |id: &str| entries.iter().find(|e| e.id == id).unwrap().state.clone();
        assert_eq!(state(&e1.id), sachiva_core::clinic::EntryState::Booked { slot_id: s1.id.clone() });
        assert_eq!(state(&e2.id), sachiva_core::clinic::EntryState::Waiting);
    }
    assert_eq!(b.store.borrow_mut().undo().unwrap().unwrap().label, "settle booking clash");
}

#[test]
fn one_reference_booked_into_two_slots_clashes_on_both_devices_until_settled() {
    let server = Mem::default();
    let (mut a, mut b) = (Device::new(), Device::new());
    let (s1, s2, e1, _) = clinic(&mut a, &mut b, &server);
    a.store.borrow_mut().close_clinic_slot(&s1.id, s1.revision, Some(&e1.id), now(), &UTC).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    b.store.borrow_mut().close_clinic_slot(&s2.id, s2.revision, Some(&e1.id), now(), &UTC).unwrap();
    settle(&mut [&mut a, &mut b], &server);
    let on_a = clashes(&a);
    assert_eq!(on_a.len(), 1, "{on_a:?}");
    assert_eq!(clashes(&b).len(), 1);
    assert_eq!(on_a[0].kind, sachiva_core::clinic::ClashKind::SharedEntry);
    assert_eq!(on_a[0].slots.len(), 2);
    let mut labels: Vec<&str> = on_a[0].options.iter().map(|o| o.label.as_str()).collect();
    labels.sort();
    assert_eq!(
        labels,
        [
            "Keep REF-A17 at Mon 30 Nov, 11:00, reopen the Mon 30 Nov, 12:00 slot",
            "Keep REF-A17 at Mon 30 Nov, 12:00, reopen the Mon 30 Nov, 11:00 slot"
        ]
    );
    // Settled on a this time.
    let keep = on_a[0].options[1].keep.clone();
    a.store.borrow_mut().resolve_clinic_clash(&on_a[0].id, keep.as_ref(), now()).unwrap();
    settle(&mut [&mut a, &mut b], &server);
    for d in [&a, &b] {
        assert!(clashes(d).is_empty());
        assert!(replaced(d).is_empty());
        let open = d
            .store
            .borrow()
            .clinic_slots()
            .unwrap()
            .iter()
            .filter(|s| s.state == sachiva_core::clinic::SlotState::Open)
            .count();
        assert_eq!(open, 1);
    }
}

#[test]
fn a_milestone_keeps_the_earliest_day_on_every_device() {
    let server = Mem::default();
    let (mut a, mut b) = (Device::new(), Device::new());
    settle(&mut [&mut a, &mut b], &server);
    let later = now() + SignedDuration::from_hours(48);
    a.store.borrow_mut().log_done("Filled 14 of 16 ENT cancellation slots", &UTC, now()).unwrap();
    // b reaches the same milestones later, and its write is the newer one.
    std::thread::sleep(std::time::Duration::from_millis(5));
    b.store.borrow_mut().log_done("Filled 3 of 4 ENT cancellation slots", &UTC, later).unwrap();
    let first = |d: &Device| -> std::collections::BTreeMap<String, Timestamp> {
        let s = d.store.borrow();
        s.work_log_achievements(&UTC, later).unwrap().unlocked.into_iter().map(|m| (m.id, m.unlocked_at)).collect()
    };
    let mine = first(&a);
    assert!(!mine.is_empty());
    settle(&mut [&mut a, &mut b], &server);
    settle(&mut [&mut a, &mut b], &server);
    for d in [&a, &b] {
        let got = first(d);
        for (id, at) in &mine {
            assert_eq!(got.get(id), Some(at), "never moved later");
        }
        assert!(replaced(d).iter().all(|r| r.kind != "Milestone"));
    }
}

#[test]
fn totals_two_devices_take_below_zero_show_as_zero_and_say_so() {
    let server = Mem::default();
    let (mut a, mut b) = (Device::new(), Device::new());
    settle(&mut [&mut a, &mut b], &server);
    let mut tally = Task::new("Calls", now());
    tally.kind = Kind::Tally { unit: "calls".into() };
    a.store.borrow_mut().save(&tally, now()).unwrap();
    a.store.borrow_mut().add_count(&tally.id, 2, "", now()).unwrap();
    settle(&mut [&mut a, &mut b], &server);
    // Both correct the same mistake offline.
    for d in [&a, &b] {
        d.store.borrow_mut().add_count(&tally.id, -2, "Counted twice", now()).unwrap();
    }
    settle(&mut [&mut a, &mut b], &server);
    for d in [&a, &b] {
        let counts = d.store.borrow().counts_of(&tally.id).unwrap();
        let p = sachiva_core::counts::progress(&tally, &counts, now(), &UTC).unwrap();
        assert_eq!((p.today, p.done, p.disagree), (0, 0, true));
    }
}

#[test]
fn a_priority_level_lost_to_another_device_falls_back_to_the_default() {
    let server = Mem::default();
    let (mut a, mut b) = (Device::new(), Device::new());
    settle(&mut [&mut a, &mut b], &server);
    // a adds a level and uses it; b renames a level offline, later.
    let mut config = a.store.borrow().priority_levels().unwrap();
    let custom = "0193e4a0-0000-7000-8000-000000000001".to_string();
    config.levels.push(sachiva_core::priority::PriorityLevel { id: custom.clone(), label: "Today".into() });
    a.store.borrow_mut().save_priority_levels(config, now()).unwrap();
    let mut t = Task::new("Chase referral letters", now());
    t.importance = Importance::High;
    t.priority_level = Some(custom.clone());
    a.store.borrow_mut().save(&t, now()).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    let mut theirs = b.store.borrow().priority_levels().unwrap();
    theirs.levels[0].label = "Can wait".into();
    b.store.borrow_mut().save_priority_levels(theirs, now()).unwrap();
    settle(&mut [&mut a, &mut b], &server);
    for d in [&a, &b] {
        let s = d.store.borrow();
        let levels = s.priority_levels().unwrap();
        assert!(levels.levels.iter().all(|l| l.id != custom));
        let task = s.task(&t.id).unwrap();
        assert_eq!(task.priority_level.as_deref(), Some(custom.as_str()), "no data change");
        assert_eq!(levels.shown_id(&task), "high");
        let d = sachiva_core::dashboard::build_with_levels(&s.tasks().unwrap(), now(), &UTC, 85, &levels);
        assert_eq!(d.now.unwrap().task.id, t.id);
    }
    // a's list is in b's replaced list; restoring it brings the level back.
    let r = replaced(&b).into_iter().find(|r| r.kind == "Priority levels").unwrap();
    assert!(r.title.contains("Today"));
    b.bridge.restore(&mut b.store.borrow_mut(), &b.sync, &r.table, &r.id, None, now()).unwrap();
    settle(&mut [&mut a, &mut b], &server);
    assert!(a.store.borrow().priority_levels().unwrap().levels.iter().any(|l| l.id == custom));
}

#[test]
fn a_record_from_a_newer_sachiva_cannot_be_edited_here() {
    let server = Mem::default();
    let mut a = Device::new();
    a.cycle(&server, true);
    let t = Task::new("Order gloves", now());
    a.store.borrow_mut().save(&t, now()).unwrap();
    a.cycle(&server, true);
    // A newer Sachiva (row format 2) changes the same job.
    std::thread::sleep(std::time::Duration::from_millis(5));
    let mut newer = SyncStore::memory(tables()).unwrap();
    let mut future = serde_json::to_value(Task { title: "Order gloves, size M".into(), ..t.clone() }).unwrap();
    future["sharedWith"] = json!(["team"]);
    newer.put(&table("task"), &t.id, raw(json!({"json": future.to_string(), "v": 2, "updated": 5}))).unwrap();
    SyncEngine::new(&mut newer, server.clone(), DEK, OWNER).run().unwrap();
    assert_eq!(a.cycle(&server, true).held, 1);
    let edit = Task { notes: "Mine".into(), ..a.store.borrow().task(&t.id).unwrap() };
    let refused = a.store.borrow_mut().save(&edit, now());
    assert!(
        matches!(&refused, Err(sachiva_core::store::Error::Invalid(m))
            if m == "This item was changed by a newer Sachiva. Update this device to edit it."),
        "{refused:?}"
    );
    assert!(a.store.borrow_mut().delete(&t.id, now()).is_err());
    // Other records still save; after the update the held one applies and edits work.
    a.store.borrow_mut().save(&Task::new("Scan letters", now()), now()).unwrap();
    let mut a = a.restart("0.6.0", 2);
    a.cycle(&server, false);
    let mut here = a.store.borrow().task(&t.id).unwrap();
    assert_eq!(here.title, "Order gloves, size M");
    here.notes = "Mine".into();
    a.store.borrow_mut().save(&here, now()).unwrap();
}

#[test]
fn versions_compare_as_numbers() {
    assert!(older("0.5.0", "0.6.0"));
    assert!(older("0.9.9", "0.10.0"));
    assert!(older("0.6.0-beta.1", "0.6.0"), "a pre-release comes first");
    assert!(older("v0.6.0", "1.0.0"));
    assert!(!older("0.6.0", "0.6.0"));
    assert!(!older("0.7.0", "0.6.0"));
    assert!(!older("garbage", "0.6.0"));
    assert!(!older("0.5.0", "1.0"), "an unreadable minimum never stops a device");
    assert_eq!(own_minimum("0.7.2"), FULL_SYNC_SINCE);
    assert_eq!(own_minimum(FULL_SYNC_SINCE), FULL_SYNC_SINCE);
    assert_eq!(own_minimum("0.5.0"), "0.5.0", "never more than itself");
    assert_eq!(own_minimum("0.6.0-beta.2"), "0.6.0-beta.2");
}

#[test]
fn the_account_minimum_is_set_once_raised_by_a_newer_app_and_never_lowered() {
    let server = Mem::default();
    let mut a = Device::at("0.6.0");
    assert!(required(&a.sync).unwrap().is_none());
    a.cycle(&server, true);
    assert_eq!(required(&a.sync).unwrap().as_deref(), Some("0.6.0"));
    assert_eq!(a.sync.pending().unwrap(), 0, "sent with the first sync");
    // Another device sees it and does not write it again.
    let mut c = Device::at("0.6.3");
    c.cycle(&server, true);
    assert_eq!(required(&c.sync).unwrap().as_deref(), Some("0.6.0"));
    assert_eq!(
        c.sync.get(META_TABLE, META_ROW).unwrap().unwrap().hlc,
        a.sync.get(META_TABLE, META_ROW).unwrap().unwrap().hlc
    );

    // A newer app after a format change raises it.
    let mut b = Device::at("0.8.0").asking("0.8.0");
    b.cycle(&server, true);
    assert_eq!(required(&b.sync).unwrap().as_deref(), Some("0.8.0"));
    // The older devices learn it and never lower it.
    assert_eq!(a.cycle(&server, true).pushed, Pushed::Outdated("0.8.0".into()));
    assert!(a.bridge.outdated(&a.sync).unwrap().is_some());
    let mut d = Device::at("0.9.0");
    d.cycle(&server, true);
    assert_eq!(required(&d.sync).unwrap().as_deref(), Some("0.8.0"));
    assert_eq!(d.sync.pending().unwrap(), 0);
    b.cycle(&server, true);
    assert_eq!(required(&b.sync).unwrap().as_deref(), Some("0.8.0"));

    // Two devices writing at once: the lower one may win the row, but the
    // higher one writes it again on its next sync.
    let mut low = SyncStore::memory(tables()).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    low.put(META_TABLE, META_ROW, raw(json!({COLUMN_MIN_APP: "0.6.0", "v": 1}))).unwrap();
    SyncEngine::new(&mut low, server.clone(), DEK, OWNER).run().unwrap();
    b.cycle(&server, true);
    assert_eq!(required(&b.sync).unwrap().as_deref(), Some("0.8.0"));
    d.cycle(&server, true);
    assert_eq!(required(&d.sync).unwrap().as_deref(), Some("0.8.0"));
}

#[test]
fn an_outdated_device_stops_sending_holds_what_comes_in_and_catches_up_after_updating() {
    let server = Mem::default();
    let mut old = Device::at("0.6.0");
    old.cycle(&server, true);
    let before = Task::new("Order gloves", now());
    old.store.borrow_mut().save(&before, now()).unwrap();
    old.cycle(&server, false);
    let mut new = Device::at("0.7.0").asking("0.7.0");
    new.cycle(&server, true);
    assert!(new.store.borrow().task(&before.id).is_ok());

    // The old app learns the minimum on its next sync.
    let c = old.cycle(&server, true);
    assert_eq!(c.pushed, Pushed::Outdated("0.7.0".into()));
    assert!(c.synced, "it still pulls");

    // The newer app writes; the old one edits too.
    let theirs = Task::new("Scan letters", now());
    new.store.borrow_mut().save(&theirs, now()).unwrap();
    new.cycle(&server, false);
    let mine = Task::new("Book interpreter", now());
    old.store.borrow_mut().save(&mine, now()).unwrap();
    let batches = server.batches();
    let c = old.cycle(&server, true);
    assert_eq!(c.pushed, Pushed::Outdated("0.7.0".into()));
    assert_eq!((c.applied, c.held), (0, 1));
    assert_eq!(server.batches(), batches, "nothing was sent");
    assert!(old.store.borrow().task(&theirs.id).is_err(), "held, not applied");
    assert!(old.bridge.held().unwrap().iter().all(|h| h.reason == "outdated"));
    assert_eq!(old.store.borrow().queued().unwrap(), 1, "its own change waits here");
    // Without force it does not even ask: there is nothing it may send.
    assert!(!old.cycle(&server, false).synced);

    // After updating, the held record applies and its own change goes out.
    let mut old = old.restart("0.7.0", FORMAT);
    let c = old.cycle(&server, false);
    assert!(matches!(c.pushed, Pushed::Synced { .. }), "{c:?}");
    assert_eq!(c.applied, 1);
    assert!(old.bridge.held().unwrap().is_empty());
    assert_eq!(old.store.borrow().task(&theirs.id).unwrap().title, "Scan letters");
    new.cycle(&server, true);
    assert_eq!(new.store.borrow().task(&mine.id).unwrap().title, "Book interpreter");
    assert_eq!(new.records(), old.records());
}

#[test]
fn an_outdated_device_with_records_is_not_asked_to_merge_until_it_updates() {
    let server = Mem::default();
    let mut new = Device::at("0.7.0").asking("0.7.0");
    new.cycle(&server, true);
    new.store.borrow_mut().save(&Task::new("Scan letters", now()), now()).unwrap();
    new.cycle(&server, false);
    let mut old = Device::at("0.6.0");
    let mine = Task::new("Order gloves", now());
    old.store.borrow_mut().save(&mine, now()).unwrap();
    let batches = server.batches();
    let c = old.first(&server, crate::sync::Start::UseAccount);
    assert_eq!(c.pushed, Pushed::Outdated("0.7.0".into()));
    assert_eq!(server.batches(), batches);
    assert!(!old.store.borrow().sync_enabled().unwrap(), "the question stays");
    assert_eq!(old.store.borrow().tasks().unwrap().len(), 1, "nothing here was cleared");
    assert!(!old.dir.path().join("backup.db").exists(), "nor backed up");

    let mut old = old.restart("0.7.0", FORMAT);
    old.first(&server, crate::sync::Start::Merge);
    new.cycle(&server, true);
    assert_eq!(new.records(), old.records());
    assert_eq!(new.store.borrow().tasks().unwrap().len(), 2);
}

#[test]
fn an_edit_made_while_a_sync_waits_on_the_server_is_not_lost() {
    let server = Mem::default();
    let (mut a, mut b) = (Device::new(), Device::new());
    settle(&mut [&mut a, &mut b], &server);
    let t = Task::new("Order gloves", now());
    a.store.borrow_mut().save(&t, now()).unwrap();
    settle(&mut [&mut a, &mut b], &server);
    // b edits and sends first.
    b.store.borrow_mut().save(&Task { notes: "From b".into(), ..t.clone() }, now()).unwrap();
    b.cycle(&server, false);
    // a starts a sync; while it waits on the server (the store is not
    // locked then) the user edits the same job on a.
    std::thread::sleep(std::time::Duration::from_millis(5));
    let msg = a.store.borrow().work_log_message(&UTC, now()).unwrap();
    let store = &a.store;
    crate::sync::push_with(true, store, &a.bridge, &mut a.sync, &msg, now(), true, |s, st| {
        store.borrow_mut().save(&Task { notes: "From a, typed during the sync".into(), ..t.clone() }, now()).unwrap();
        crate::sync::testkit::run(s, server.clone(), st)
    })
    .unwrap();
    settle(&mut [&mut a, &mut b], &server);
    assert_eq!(a.records(), b.records());
    // Whichever wins, the other is listed on some device; a's newer typing
    // is never dropped without a trace.
    let notes = a.store.borrow().task(&t.id).unwrap().notes;
    let listed: Vec<String> = replaced(&a).into_iter().chain(replaced(&b)).map(|r| r.title).collect();
    assert!(
        notes == "From a, typed during the sync" || !listed.is_empty(),
        "a's edit vanished: now {notes:?}, listed {listed:?}"
    );
}

#[test]
fn three_devices_with_one_older_app_converge_once_it_updates() {
    let server = Mem::default();
    let (mut a, mut b) = (Device::at(FULL_SYNC_SINCE), Device::at(FULL_SYNC_SINCE));
    let mut old = Device::at("0.5.9");
    settle(&mut [&mut a, &mut b, &mut old], &server);
    assert_eq!(old.cycle(&server, true).pushed, Pushed::Outdated(FULL_SYNC_SINCE.into()));

    // Everyone writes; the older app also completes a job the others made.
    let shared = Task::new("Order gloves", now());
    a.store.borrow_mut().save(&shared, now()).unwrap();
    a.cycle(&server, false);
    b.store.borrow_mut().save(&Task::new("Scan letters", now()), now()).unwrap();
    b.cycle(&server, false);
    let mine = Task::new("Book interpreter", now());
    old.store.borrow_mut().save(&mine, now()).unwrap();
    let batches = server.batches();
    let c = old.cycle(&server, true);
    assert_eq!(c.pushed, Pushed::Outdated(FULL_SYNC_SINCE.into()));
    assert_eq!((c.applied, c.held), (0, 2), "held, not applied");
    assert_eq!(server.batches(), batches, "nothing was sent");
    settle(&mut [&mut a, &mut b], &server);
    assert_eq!(a.records(), b.records());
    assert!(a.store.borrow().task(&mine.id).is_err());

    // A newer app (row format 2) writes a job: held on all three.
    let future = Task::new("From the future", now());
    let mut newer = SyncStore::memory(tables()).unwrap();
    let json = serde_json::to_string(&future).unwrap();
    newer.put(&table("task"), &future.id, raw(json!({"json": json, "v": 2, "updated": 5}))).unwrap();
    SyncEngine::new(&mut newer, server.clone(), DEK, OWNER).run().unwrap();
    for d in [&mut a, &mut b, &mut old] {
        d.cycle(&server, true);
        assert!(d.bridge.is_held(&table("task"), &future.id).unwrap());
        assert!(d.store.borrow().task(&future.id).is_err());
    }

    // The older app updates: its own change goes out and the held rows apply.
    let mut old = old.restart(FULL_SYNC_SINCE, FORMAT);
    settle(&mut [&mut a, &mut b, &mut old], &server);
    assert_eq!(a.records(), old.records());
    assert_eq!(b.records(), old.records());
    assert_eq!(a.store.borrow().task(&mine.id).unwrap().title, "Book interpreter");
    assert_eq!(old.store.borrow().tasks().unwrap().len(), 3);

    // Each one that learns format 2 applies the newer job; the rest keep holding it.
    let mut a = a.restart("0.7.0", 2);
    a.cycle(&server, false);
    assert_eq!(a.store.borrow().task(&future.id).unwrap().title, "From the future");
    assert!(b.bridge.is_held(&table("task"), &future.id).unwrap());
    let mut b = b.restart("0.7.0", 2);
    let mut old = old.restart("0.7.0", 2);
    settle(&mut [&mut a, &mut b, &mut old], &server);
    assert_eq!(a.records(), b.records());
    assert_eq!(a.records(), old.records());
    assert!(old.bridge.held().unwrap().is_empty());
}
