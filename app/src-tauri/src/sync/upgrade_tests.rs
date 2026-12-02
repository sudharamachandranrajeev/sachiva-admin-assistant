//! Upgrading from the released Sachiva (v0.5.0) and from the earlier
//! work-log-only sync: a real v0.5.0 `sachiva.db` (from
//! `fixtures/store-v0.5.0.sql`, synthetic records) is opened by this
//! Sachiva, signed in, and merged into an account another device already
//! uses. Nothing may be lost and no count may double.

use brahma_sync::{SyncEngine, SyncStore, Tables};
use sachiva_core::model::Task;
use sachiva_core::store::open_keyed;

use super::testkit::{DEK, Device, KEY, Mem, OWNER, now};
use super::{Pushed, Start, TABLE, stage, tables};
use crate::sync::bridge::{FORMAT, FULL_SYNC_SINCE};

const TALLY: &str = "01a23688-7a16-71f1-afdb-28569dfe069b";
const RELEASED: &str = include_str!("fixtures/store-v0.5.0.sql");

/// A folder holding the v0.5.0 `sachiva.db`, and with `work_log` the
/// `sync.db` the work-log-only Sachiva (5754c9c) left: its secrets table and
/// the `bridge_work_log` row, already sent.
fn released(server: &Mem, work_log: bool) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let db = open_keyed(&dir.path().join("sachiva.db"), &KEY).unwrap();
    db.execute_batch(RELEASED).unwrap();
    assert_eq!(db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 7);
    drop(db);
    if work_log {
        let conn = Device::sync_db(&dir);
        conn.execute_batch("CREATE TABLE IF NOT EXISTS sachiva_secrets (name TEXT PRIMARY KEY, value TEXT NOT NULL)")
            .unwrap();
        let mut old = SyncStore::open(conn, Tables::new(&[], &[TABLE])).unwrap();
        let msg =
            sachiva_core::worklog::share::decode(include_str!("../../../../docs/fixtures/work-log-v1.json")).unwrap();
        assert_eq!(stage(&mut old, &msg, now()).unwrap(), Ok(true));
        SyncEngine::new(&mut old, server.clone(), DEK, OWNER).run().unwrap();
        assert_eq!(old.pending().unwrap(), 0);
    }
    dir
}

fn total(d: &Device) -> i64 {
    d.store.borrow().counts_of(TALLY).unwrap().iter().map(|c| c.delta).sum()
}

fn upgrade(work_log: bool) {
    let server = Mem::default();
    // Another device already syncs this account.
    let mut b = Device::at(FULL_SYNC_SINCE);
    b.cycle(&server, true);
    let theirs = Task::new("Scan letters", now());
    b.store.borrow_mut().save(&theirs, now()).unwrap();
    b.cycle(&server, false);

    let dir = released(&server, work_log);
    let mut up = Device::open(dir, tables(), FULL_SYNC_SINCE, FORMAT);
    assert_eq!(up.store.borrow().schema_version().unwrap(), Device::new().store.borrow().schema_version().unwrap());
    assert_eq!(total(&up), 5, "the released counts survive the migrations");
    // It holds records, so it asks first.
    assert_eq!(up.cycle(&server, true).pushed, Pushed::NeedsChoice);
    assert!(up.store.borrow().task(&theirs.id).is_err(), "nothing applied before the choice");
    let c = up.first(&server, Start::Merge);
    assert!(matches!(c.pushed, Pushed::Synced { .. }), "{c:?}");
    b.cycle(&server, true);
    up.cycle(&server, true);

    assert_eq!(b.records(), up.records());
    assert_eq!(total(&b), 5, "counts are not doubled");
    assert_eq!(total(&up), 5);
    assert_eq!(b.store.borrow().counts_of(TALLY).unwrap().len(), 2);
    assert_eq!(b.store.borrow().tasks().unwrap().len(), 4);
    assert_eq!(b.store.borrow().clinic_slots().unwrap().len(), 1);
    assert_eq!(up.store.borrow().task(&theirs.id).unwrap().title, "Scan letters");
    let lead: Option<serde_json::Value> = b.store.borrow().get("reminders.settings").unwrap();
    assert_eq!(lead, Some(serde_json::json!({"lead": 15})), "a shared setting travels");
    assert!(b.store.borrow().get::<String>("theme").unwrap().is_none(), "the theme stays on its device");

    // A third device joining later gets everything once.
    let mut c = Device::at(FULL_SYNC_SINCE);
    c.cycle(&server, true);
    assert_eq!(c.records(), up.records());
    assert_eq!(total(&c), 5);
    // Merging a second time (a later start) sends nothing new.
    let batches = server.batches();
    let mut up = up.restart(FULL_SYNC_SINCE, FORMAT);
    up.cycle(&server, true);
    assert_eq!(server.batches(), batches);
}

#[test]
fn the_released_sachiva_merges_into_an_account_without_doubling() {
    upgrade(false);
}

#[test]
fn the_work_log_only_sync_db_upgrades_and_merges_without_doubling() {
    upgrade(true);
}
