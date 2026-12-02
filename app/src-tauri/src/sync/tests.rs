//! The work-log row against an in-memory server: no network, no real account.

use std::collections::HashMap;

use brahma_sync::{MemorySecretStore, SyncEngine};

use super::testkit::{DEK, Device, Mem, OWNER};
use super::*;

fn message() -> Message {
    share::decode(include_str!("../../../../docs/fixtures/work-log-v1.json")).unwrap()
}

fn now() -> Timestamp {
    "2026-11-30T09:00:00Z".parse().unwrap()
}

fn signed_in_push(d: &mut Device, server: &Mem, msg: &Message, force: bool) -> Cycle {
    let server = server.clone();
    push_with(true, &d.store, &d.bridge, &mut d.sync, msg, now(), force, |s| {
        SyncEngine::new(s, server, DEK, OWNER).run().map(drop)
    })
    .unwrap()
}

#[test]
fn the_row_goes_out_with_its_id_and_columns() {
    let server = Mem::default();
    let mut sachiva = Device::new();
    let msg = message();
    assert_eq!(signed_in_push(&mut sachiva, &server, &msg, false).pushed, Pushed::Synced { wrote: true });
    assert_eq!(sachiva.sync.pending().unwrap(), 0, "sent");
    assert_eq!(server.batches(), 1, "one change on the server");

    // Udyoga's side: reads the table, writes nothing.
    let mut udyoga = SyncStore::memory(Tables::new(&[TABLE], &[])).unwrap();
    SyncEngine::new(&mut udyoga, server.clone(), DEK, OWNER).run().unwrap();
    let rows = udyoga.rows(TABLE).unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.id, "sachiva.worklog");
    assert_eq!(row.text("source"), "sachiva");
    assert_eq!(row.text("updated"), "2026-11-30T09:00:00Z");
    assert_eq!(row.text("log"), share::encode(&msg));
    assert_eq!(share::decode(row.text("log")).unwrap(), msg);

    // Nothing changed: no new write, nothing sent.
    let later: Timestamp = "2026-11-30T10:00:00Z".parse().unwrap();
    let again = push_with(true, &sachiva.store, &sachiva.bridge, &mut sachiva.sync, &msg, later, false, |_| {
        panic!("nothing to send")
    });
    assert_eq!(again.unwrap().pushed, Pushed::Unchanged);
    // Sync now asks the server anyway, and still writes nothing new.
    let forced = push_with(true, &sachiva.store, &sachiva.bridge, &mut sachiva.sync, &msg, later, true, |s| {
        SyncEngine::new(s, server.clone(), DEK, OWNER).run().map(drop)
    });
    assert_eq!(forced.unwrap().pushed, Pushed::Synced { wrote: false });
    assert_eq!(server.batches(), 1);
    assert_eq!(sachiva.sync.get(TABLE, ROW_ID).unwrap().unwrap().text("updated"), "2026-11-30T09:00:00Z");

    // A changed log replaces the one row.
    let mut changed = msg.clone();
    changed.entries.pop();
    assert_eq!(signed_in_push(&mut sachiva, &server, &changed, false).pushed, Pushed::Synced { wrote: true });
    SyncEngine::new(&mut udyoga, server.clone(), DEK, OWNER).run().unwrap();
    let rows = udyoga.rows(TABLE).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(share::decode(rows[0].text("log")).unwrap(), changed);
}

#[test]
fn nothing_is_written_or_sent_until_signed_in() {
    let mut d = Device::new();
    let mut account = Account::new(MemorySecretStore::default(), APP, "linux");
    d.store.borrow_mut().save(&sachiva_core::model::Task::new("Order gloves", now()), now()).unwrap();
    let c = push(&mut account, &d.store, &d.bridge, &mut d.sync, &message(), now(), true).unwrap();
    assert_eq!(c.pushed, Pushed::NotSignedIn);
    assert!(d.sync.get(TABLE, ROW_ID).unwrap().is_none());
    assert_eq!(d.sync.pending().unwrap(), 0);
    assert!(!d.store.borrow().sync_enabled().unwrap(), "nothing queues while signed out");

    let called = std::cell::Cell::new(false);
    let r = push_with(false, &d.store, &d.bridge, &mut d.sync, &message(), now(), true, |_| {
        called.set(true);
        Ok(())
    });
    assert_eq!(r.unwrap().pushed, Pushed::NotSignedIn);
    assert!(!called.get(), "the server is never asked");
}

#[test]
fn the_checker_runs_again_before_each_write() {
    let server = Mem::default();
    let mut d = Device::new();
    let mut msg = message();
    // Text that slipped past masking, for example from an older build.
    msg.entries[0].text = "Rang Mrs Smith on 07700 900123 about her letter".into();
    let c = signed_in_push(&mut d, &server, &msg, false);
    assert!(matches!(c.pushed, Pushed::Held(n) if n > 0));
    assert!(!c.synced, "nothing else to send: the server is not asked");
    assert!(d.sync.get(TABLE, ROW_ID).unwrap().is_none());
    assert_eq!(server.batches(), 0);
    // Sachiva's own records still sync; the row is still not written.
    d.store.borrow_mut().save(&sachiva_core::model::Task::new("Order gloves", now()), now()).unwrap();
    let c = signed_in_push(&mut d, &server, &msg, false);
    assert!(matches!(c.pushed, Pushed::Held(_)) && c.synced);
    assert!(d.sync.get(TABLE, ROW_ID).unwrap().is_none());
    assert_eq!(server.batches(), 1);
    // Only the tables Sachiva writes are kept.
    assert!(d.sync.put("tasks", "t1", Map::new()).is_err());
}

/// A keyring that works, or one that is missing.
#[derive(Default)]
struct FakeKeyring(Option<Mutex<HashMap<String, String>>>);

impl Keyring for FakeKeyring {
    fn get(&self, name: &str) -> Result<Option<String>, String> {
        Ok(self.0.as_ref().ok_or("no keyring")?.lock().unwrap().get(name).cloned())
    }
    fn set(&self, name: &str, value: &str) -> Result<(), String> {
        self.0.as_ref().ok_or("no keyring")?.lock().unwrap().insert(name.into(), value.into());
        Ok(())
    }
    fn clear(&self, name: &str) -> Result<(), String> {
        self.0.as_ref().ok_or("no keyring")?.lock().unwrap().remove(name);
        Ok(())
    }
}

fn rows_here(s: &DeviceSecrets<FakeKeyring>) -> i64 {
    s.db().unwrap().query_row("SELECT count(*) FROM sachiva_secrets", [], |r| r.get(0)).unwrap()
}

#[test]
fn secrets_go_to_the_keyring_first() {
    let s = DeviceSecrets::new(FakeKeyring(Some(Default::default())), Connection::open_in_memory().unwrap()).unwrap();
    s.write("sachiva.sync.dek", "secret").unwrap();
    assert_eq!(s.read("sachiva.sync.dek").unwrap().as_deref(), Some("secret"));
    assert_eq!(rows_here(&s), 0, "nothing kept in the database");
    assert_eq!(s.keyring.0.as_ref().unwrap().lock().unwrap().len(), 1);
    s.delete("sachiva.sync.dek").unwrap();
    assert_eq!(s.read("sachiva.sync.dek").unwrap(), None);
}

#[test]
fn without_a_keyring_secrets_stay_in_the_encrypted_sync_db() {
    let s = DeviceSecrets::new(FakeKeyring(None), Connection::open_in_memory().unwrap()).unwrap();
    assert_eq!(s.read("sachiva.sync.session").unwrap(), None);
    s.write("sachiva.sync.session", "one").unwrap();
    s.write("sachiva.sync.session", "two").unwrap();
    assert_eq!(s.read("sachiva.sync.session").unwrap().as_deref(), Some("two"));
    assert_eq!(rows_here(&s), 1);
    s.delete("sachiva.sync.session").unwrap();
    assert_eq!(s.read("sachiva.sync.session").unwrap(), None);
    assert_eq!(rows_here(&s), 0);
}
