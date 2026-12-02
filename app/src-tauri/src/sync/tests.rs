//! The work-log row against an in-memory server: no network, no real account.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use brahma_sync::api::{Remote, RemoteChange};
use brahma_sync::{MemorySecretStore, SyncEngine};

use super::*;

/// A Brahma server's change log, kept in memory.
#[derive(Clone, Default)]
struct Mem(Rc<RefCell<BTreeMap<String, BTreeMap<i64, String>>>>);

impl Remote for Mem {
    fn push(&mut self, device: &str, seq: i64, payload: &str) -> Result<bool, SyncError> {
        let mut log = self.0.borrow_mut();
        let d = log.entry(device.into()).or_default();
        if d.contains_key(&seq) {
            return Ok(false);
        }
        d.insert(seq, payload.into());
        Ok(true)
    }
    fn fetch(&mut self, device: &str, seq: i64) -> Result<Option<String>, SyncError> {
        Ok(self.0.borrow().get(device).and_then(|d| d.get(&seq)).cloned())
    }
    fn last_seq(&mut self, device: &str) -> Result<i64, SyncError> {
        Ok(self.0.borrow().get(device).and_then(|d| d.keys().last().copied()).unwrap_or(0))
    }
    fn devices(&mut self) -> Result<Vec<String>, SyncError> {
        Ok(self.0.borrow().keys().cloned().collect())
    }
    fn pull(&mut self, device: &str, after: i64) -> Result<Vec<RemoteChange>, SyncError> {
        Ok(self
            .0
            .borrow()
            .get(device)
            .map(|d| d.range(after + 1..).map(|(s, p)| RemoteChange { seq: *s, payload: p.clone() }).collect())
            .unwrap_or_default())
    }
}

const DEK: [u8; 32] = [7; 32];
const OWNER: &str = "owner-test";

fn message() -> Message {
    share::decode(include_str!("../../../../docs/fixtures/work-log-v1.json")).unwrap()
}

fn now() -> Timestamp {
    "2026-11-30T09:00:00Z".parse().unwrap()
}

fn signed_in_push(store: &mut SyncStore, server: &Mem, msg: &Message) -> Pushed {
    push_with(true, store, msg, now(), false, |s| SyncEngine::new(s, server.clone(), DEK, OWNER).run().map(drop))
        .unwrap()
}

#[test]
fn the_row_goes_out_with_its_id_and_columns() {
    let server = Mem::default();
    let mut sachiva = SyncStore::memory(tables()).unwrap();
    let msg = message();
    assert_eq!(signed_in_push(&mut sachiva, &server, &msg), Pushed::Synced { wrote: true });
    assert_eq!(sachiva.pending().unwrap(), 0, "sent");
    assert_eq!(server.0.borrow().values().map(|d| d.len()).sum::<usize>(), 1, "one change on the server");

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
    let again = push_with(true, &mut sachiva, &msg, later, false, |_| panic!("nothing to send"));
    assert_eq!(again.unwrap(), Pushed::Unchanged);
    // Sync now asks the server anyway, and still writes nothing new.
    let forced = push_with(true, &mut sachiva, &msg, later, true, |s| {
        SyncEngine::new(s, server.clone(), DEK, OWNER).run().map(drop)
    });
    assert_eq!(forced.unwrap(), Pushed::Synced { wrote: false });
    assert_eq!(server.0.borrow().values().map(|d| d.len()).sum::<usize>(), 1);
    assert_eq!(sachiva.get(TABLE, ROW_ID).unwrap().unwrap().text("updated"), "2026-11-30T09:00:00Z");

    // A changed log replaces the one row.
    let mut changed = msg.clone();
    changed.entries.pop();
    assert_eq!(signed_in_push(&mut sachiva, &server, &changed), Pushed::Synced { wrote: true });
    SyncEngine::new(&mut udyoga, server.clone(), DEK, OWNER).run().unwrap();
    let rows = udyoga.rows(TABLE).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(share::decode(rows[0].text("log")).unwrap(), changed);
}

#[test]
fn nothing_is_written_or_sent_until_signed_in() {
    let mut store = SyncStore::memory(tables()).unwrap();
    let mut account = Account::new(MemorySecretStore::default(), APP, "linux");
    assert_eq!(push(&mut account, &mut store, &message(), now(), true).unwrap(), Pushed::NotSignedIn);
    assert!(store.get(TABLE, ROW_ID).unwrap().is_none());
    assert_eq!(store.pending().unwrap(), 0);

    let called = std::cell::Cell::new(false);
    let r = push_with(false, &mut store, &message(), now(), true, |_| {
        called.set(true);
        Ok(())
    });
    assert_eq!(r.unwrap(), Pushed::NotSignedIn);
    assert!(!called.get(), "the server is never asked");
}

#[test]
fn the_checker_runs_again_before_each_write() {
    let server = Mem::default();
    let mut store = SyncStore::memory(tables()).unwrap();
    let mut msg = message();
    // Text that slipped past masking, for example from an older build.
    msg.entries[0].text = "Rang Mrs Smith on 07700 900123 about her letter".into();
    let r = push_with(true, &mut store, &msg, now(), true, |_| panic!("must not sync"));
    assert!(matches!(r.unwrap(), Pushed::Held(n) if n > 0));
    assert!(store.get(TABLE, ROW_ID).unwrap().is_none());
    assert!(server.0.borrow().is_empty());
    // Only the table Sachiva writes is kept.
    assert!(store.put("tasks", "t1", Map::new()).is_err());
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
