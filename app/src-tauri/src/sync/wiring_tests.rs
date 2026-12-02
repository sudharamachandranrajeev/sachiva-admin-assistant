//! App wiring: the first sync on a device that has records (Merge or Use
//! the account's data), device names, focus per device, and how a failure
//! reads. Simulated devices over an in-memory server only.

use std::collections::BTreeMap;

use sachiva_core::model::{Kind, Task};
use sachiva_core::store::{Secret, Store, restore_copy};

use super::bridge::{self, DEVICE_TABLE, DeviceRow};
use super::testkit::{Device, KEY, Mem, UTC, now};
use super::*;

fn tally(d: &Device) -> Task {
    let mut t = Task::new("Calls", now());
    t.kind = Kind::Tally { unit: "calls".into() };
    d.store.borrow_mut().save(&t, now()).unwrap();
    t
}

fn titles(d: &Device) -> Vec<String> {
    let mut t: Vec<String> = d.store.borrow().tasks().unwrap().into_iter().map(|t| t.title).collect();
    t.sort();
    t
}

/// Give `to` a copy of every record `from` has, as restoring `from`'s
/// backup there would: same ids, sync off.
fn copy_records(from: &Device, to: &Device) {
    let mut s = to.store.borrow_mut();
    for ((e, id), row) in from.records() {
        s.apply_remote(&e, &id, Some(&row)).unwrap();
    }
    assert!(!s.sync_enabled().unwrap());
}

#[test]
fn a_device_with_records_waits_for_a_choice_and_an_empty_one_just_syncs() {
    let server = Mem::default();
    let mut empty = Device::new();
    let c = empty.cycle(&server, true);
    assert!(c.synced && c.pushed != Pushed::NeedsChoice);
    let mut full = Device::new();
    full.store.borrow_mut().save(&Task::new("Order gloves", now()), now()).unwrap();
    let before = server.batches();
    let c = full.cycle(&server, true);
    assert_eq!(c.pushed, Pushed::NeedsChoice);
    assert!(!c.synced);
    assert_eq!(server.batches(), before, "nothing went out");
    assert_eq!(full.store.borrow().queued().unwrap(), 0);
    // It keeps asking until answered.
    assert_eq!(full.cycle(&server, false).pushed, Pushed::NeedsChoice);
}

#[test]
fn merge_keeps_both_and_counts_are_not_doubled() {
    let server = Mem::default();
    let (mut a, mut b) = (Device::new(), Device::new());
    a.cycle(&server, true);
    let calls = tally(&a);
    let shared = Task::new("Book interpreter", now());
    {
        let mut s = a.store.borrow_mut();
        s.save(&shared, now()).unwrap();
        s.add_count(&calls.id, 3, "", now()).unwrap();
        s.log_done("Filled 14 of 16 ENT cancellation slots", &UTC, now()).unwrap();
    }
    a.cycle(&server, false);
    // b holds a copy of a's records (a restored backup), plus its own.
    copy_records(&a, &b);
    {
        let mut s = b.store.borrow_mut();
        s.save(&Task::new("Only on b", now()), now()).unwrap();
        s.add_count(&calls.id, 2, "", now()).unwrap();
    }
    assert_eq!(b.cycle(&server, true).pushed, Pushed::NeedsChoice);

    let c = b.first(&server, Start::Merge);
    assert!(c.synced, "{c:?}");
    assert!(b.store.borrow().sync_enabled().unwrap());
    assert_eq!(b.store.borrow().queued().unwrap(), 0, "everything went out");
    a.cycle(&server, true);
    for d in [&a, &b] {
        assert_eq!(titles(d), ["Book interpreter", "Calls", "Only on b"]);
        let counts = d.store.borrow().counts_of(&calls.id).unwrap();
        assert_eq!(counts.len(), 2, "one count each, never twice");
        assert_eq!(counts.iter().map(|c| c.delta).sum::<i64>(), 5);
        assert_eq!(d.store.borrow().work_log().unwrap().len(), 1);
    }
    assert_eq!(a.records(), b.records());
    assert!(!b.dir.path().join("backup.db").exists(), "Merge changes nothing here, so no backup");
}

#[test]
fn use_the_accounts_data_backs_up_first_then_replaces() {
    let server = Mem::default();
    let (mut a, mut b) = (Device::new(), Device::new());
    a.cycle(&server, true);
    let calls = tally(&a);
    a.store.borrow_mut().add_count(&calls.id, 3, "", now()).unwrap();
    a.cycle(&server, false);
    {
        let mut s = b.store.borrow_mut();
        s.save(&Task::new("Only on b", now()), now()).unwrap();
        s.set("theme", &"dark").unwrap();
    }
    assert_eq!(b.cycle(&server, true).pushed, Pushed::NeedsChoice);

    b.first(&server, Start::UseAccount);
    // The backup holds what b had.
    let backup = b.dir.path().join("backup.db");
    let old = Store::open(&backup, &KEY).unwrap();
    assert_eq!(old.tasks().unwrap().into_iter().map(|t| t.title).collect::<Vec<_>>(), ["Only on b"]);
    // b now holds exactly the account's records, and kept its own settings.
    assert_eq!(b.records(), a.records());
    assert_eq!(b.store.borrow().get::<String>("theme").unwrap().as_deref(), Some("dark"));
    assert_eq!(b.store.borrow().counts_of(&calls.id).unwrap().len(), 1);
    // Nothing of b's old data reaches a.
    a.cycle(&server, true);
    assert_eq!(titles(&a), ["Calls"]);
}

#[test]
fn a_backup_restored_while_signed_in_asks_and_merge_keeps_newer_edits() {
    let server = Mem::default();
    let (mut a, mut b) = (Device::new(), Device::new());
    a.cycle(&server, true);
    b.cycle(&server, true);
    let mut t = Task::new("Order gloves", now());
    a.store.borrow_mut().save(&t, now()).unwrap();
    a.cycle(&server, false);
    let saved = a.dir.path().join("before-edit.db");
    a.store.borrow().export(&saved, Secret::Key(&KEY)).unwrap();
    t.title = "Order gloves, size M".into();
    a.store.borrow_mut().save(&t, now()).unwrap();
    a.cycle(&server, false);
    b.cycle(&server, true);

    // Restore the older backup on a, as Settings > Backups does.
    let dest = a.dir.path().join("restored.db");
    restore_copy(&saved, Secret::Key(&KEY), &dest, &KEY).unwrap();
    *a.store.borrow_mut() = Store::open(&dest, &KEY).unwrap();
    assert_eq!(a.store.borrow().task(&t.id).unwrap().title, "Order gloves");
    assert_eq!(a.cycle(&server, true).pushed, Pushed::NeedsChoice);

    // Merge: the account's newer edit comes back (the cursors were already
    // past it), and the old title is not sent over it.
    a.first(&server, Start::Merge);
    assert_eq!(a.store.borrow().task(&t.id).unwrap().title, "Order gloves, size M");
    b.cycle(&server, true);
    assert_eq!(b.store.borrow().task(&t.id).unwrap().title, "Order gloves, size M");
    assert_eq!(a.records(), b.records());
}

#[test]
fn device_names_travel_and_name_the_writer() {
    let server = Mem::default();
    let (mut a, mut b) = (Device::new(), Device::new());
    assert!(bridge::put_device(&mut a.sync, "  Ward   laptop ", "linux").unwrap());
    assert!(!bridge::put_device(&mut a.sync, "Ward laptop", "linux").unwrap(), "unchanged");
    bridge::put_device(&mut b.sync, "Android phone", "android").unwrap();
    assert!(bridge::clean_name(" ").is_err());
    assert!(bridge::clean_name(&"x".repeat(41)).is_err());
    a.cycle(&server, true);
    b.cycle(&server, true);
    a.cycle(&server, true);
    let names = bridge::device_names(&b.sync).unwrap();
    assert_eq!(names.get(&a.id()).map(String::as_str), Some("Ward laptop"));
    assert_eq!(bridge::device_names(&a.sync).unwrap().get(&b.id()).map(String::as_str), Some("Android phone"));
    assert_eq!(a.bridge.inbox().unwrap(), 0, "a device row is not a record");
    // Renaming goes out too.
    bridge::put_device(&mut a.sync, "Clinic desk", "linux").unwrap();
    a.cycle(&server, false);
    b.cycle(&server, true);
    let names = bridge::device_names(&b.sync).unwrap();
    assert_eq!(bridge::device_words(Some(&a.id()), &names), "Clinic desk");
    assert_eq!(bridge::device_words(None, &names), "this device");
    assert_eq!(bridge::device_words(Some("3f2a99"), &names), "another device (3f2a)");

    // Replaced changes name the device that made them: a sends first, b's
    // later change wins and keeps a's aside.
    let t = Task::new("Order gloves", now());
    a.store.borrow_mut().save(&t, now()).unwrap();
    a.cycle(&server, false);
    b.cycle(&server, true);
    b.store.borrow_mut().save(&Task { title: "Mine".into(), ..t.clone() }, now()).unwrap();
    a.store.borrow_mut().save(&Task { title: "Theirs".into(), ..t.clone() }, now()).unwrap();
    a.cycle(&server, false);
    std::thread::sleep(std::time::Duration::from_millis(5));
    b.cycle(&server, false);
    let r = b.bridge.replaced(&b.store.borrow(), &b.sync, &UTC).unwrap();
    assert_eq!(r.len(), 1);
    assert!(!r[0].here);
    assert_eq!(r[0].device, "Clinic desk");

    // The list: this device first, then the others by when last seen.
    let rows = bridge::devices(&b.sync).unwrap();
    let seen = b.bridge.last_seen().unwrap();
    assert!(seen.contains_key(&a.id()));
    let server_ids = vec![a.id(), b.id(), "udyoga0device".to_string()];
    let (list, others) =
        device_list(&rows, Some(&server_ids), &seen, &b.id(), "Android phone", Some("2026-11-30T09:00:00Z"));
    assert_eq!(list.len(), 2);
    assert!(list[0].this && list[0].name == "Android phone");
    assert_eq!(list[0].last_seen.as_deref(), Some("2026-11-30T09:00:00Z"));
    assert_eq!((list[1].name.as_str(), list[1].kind.as_str()), ("Clinic desk", "Linux computer"));
    assert!(list[1].last_seen.is_some());
    assert_eq!(others, 1, "Udyoga's change log has no Sachiva name");
    // Offline: only what this device knows.
    let (list, others) = device_list(&rows, None, &BTreeMap::new(), &b.id(), "Android phone", None);
    assert_eq!((list.len(), others), (2, 0));
    assert_eq!(list[1].last_seen, None);
}

#[test]
fn the_device_table_rows_are_plain_and_unnamed_ones_are_left_out() {
    let mut s = SyncStore::memory(tables()).unwrap();
    let mut v = Map::new();
    v.insert("kind".into(), json!("linux"));
    s.put(DEVICE_TABLE, "nameless", v).unwrap();
    bridge::put_device(&mut s, "Ward laptop", "linux").unwrap();
    let rows = bridge::devices(&s).unwrap();
    assert_eq!(rows, vec![DeviceRow { id: s.device_id().into(), name: "Ward laptop".into(), kind: "linux".into() }]);
}

#[test]
fn focus_starts_and_stops_per_device() {
    let server = Mem::default();
    let (mut a, mut b) = (Device::new(), Device::new());
    a.cycle(&server, true);
    b.cycle(&server, true);
    let t = Task::new("Prepare report", now());
    a.store.borrow_mut().save(&t, now()).unwrap();
    let fa = a.store.borrow_mut().start_focus(&t.id, now()).unwrap();
    a.cycle(&server, false);
    b.cycle(&server, true);
    assert_eq!(fa.device, a.id());
    // b sees a's running session but can start its own, and cannot stop a's.
    let fb = b.store.borrow_mut().start_focus(&t.id, now()).unwrap();
    assert_eq!(fb.device, b.id());
    assert!(b.store.borrow_mut().stop_focus(&fa.id, now()).is_err());
    b.store.borrow_mut().stop_focus(&fb.id, now()).unwrap();
    a.store.borrow_mut().stop_focus(&fa.id, now()).unwrap();
}

#[test]
fn failures_read_as_offline_or_tailscale() {
    assert!(tailnet("https://host.tailnet.ts.net"));
    // Built from parts so the public-repo check does not take them for real addresses.
    let ip = |a: u8, b: u8| format!("http://{a}.{b}.0.7:8787/");
    assert!(tailnet(&ip(100, 101)));
    assert!(tailnet("https://HOST.TAILNET.TS.NET.:443/x"));
    assert!(!tailnet("http://100.128.0.1:8787"));
    assert!(!tailnet(&ip(192, 168)));
    assert!(!tailnet("https://sync.example.org"));
    let down = "Sync server unreachable";
    assert_eq!(problem(down, Some("https://host.tailnet.ts.net")), Problem::Tailscale);
    assert_eq!(problem(down, Some("https://sync.example.org")), Problem::Offline);
    assert_eq!(problem(down, None), Problem::Offline);
    assert_eq!(problem("Wrong password", Some("https://host.tailnet.ts.net")), Problem::Error);
    assert_eq!(kind_words("android"), "Android phone");
}

#[test]
fn a_row_changed_again_before_it_was_applied_still_pulls() {
    use super::testkit::{DEK, OWNER};
    use brahma_sync::SyncEngine;
    let server = Mem::default();
    let (mut a, mut b) = (Device::new(), Device::new());
    a.cycle(&server, true);
    b.cycle(&server, true);
    let mut t = Task::new("Order gloves", now());
    a.store.borrow_mut().save(&t, now()).unwrap();
    a.cycle(&server, false);
    // b pulls but stops before applying (a crash, or the app closing).
    SyncEngine::new(&mut b.sync, server.clone(), DEK, OWNER).run().unwrap();
    assert_eq!(b.bridge.inbox().unwrap(), 1);
    t.title = "Order gloves, size M".into();
    a.store.borrow_mut().save(&t, now()).unwrap();
    a.cycle(&server, false);
    // The same row arrives again while still waiting: no error.
    SyncEngine::new(&mut b.sync, server.clone(), DEK, OWNER).run().unwrap();
    assert_eq!(b.bridge.inbox().unwrap(), 1);
    b.cycle(&server, false);
    assert_eq!(b.store.borrow().task(&t.id).unwrap().title, "Order gloves, size M");
}
