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
    assert_eq!(t.write.len(), ENTITIES.len() + 1);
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
    // Signing in again pulls everything once more and queues again.
    let c = b.cycle(&server, true);
    assert_eq!(c.applied, 1);
    assert!(b.store.borrow().sync_enabled().unwrap());
    assert_eq!(c.pushed, Pushed::Synced { wrote: true });
}
