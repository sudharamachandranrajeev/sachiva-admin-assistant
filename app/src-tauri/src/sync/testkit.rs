//! Simulated devices for the sync tests: each has its own temporary folder
//! with its own `sachiva.db` and `sync.db`, and they share an in-memory
//! Brahma server. No network, no real account, no keyring.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;

use brahma_sync::api::{Remote, RemoteChange};
use brahma_sync::{SyncEngine, SyncError, SyncStore, Tables};
use sachiva_core::jiff::Timestamp;
use sachiva_core::jiff::tz::TimeZone;
use sachiva_core::store::sync::RowData;
use sachiva_core::store::{Store, open_keyed};

use super::bridge::{Bridge, FORMAT};
use super::{Cycle, Local, Start, Step, first_sync_with, push_with};

pub const DEK: [u8; 32] = [7; 32];
pub const OWNER: &str = "owner-test";
pub const KEY: [u8; 32] = [3; 32];
pub const VERSION: &str = "0.5.0";
pub const UTC: TimeZone = TimeZone::UTC;

#[derive(Default)]
pub struct Log {
    pub changes: BTreeMap<String, BTreeMap<i64, String>>,
    /// Devices whose changes the server does not hand out yet.
    pub hidden: BTreeSet<String>,
}

/// A Brahma server's change log, kept in memory.
#[derive(Clone, Default)]
pub struct Mem(pub Rc<RefCell<Log>>);

impl Mem {
    /// How many batches the server holds.
    pub fn batches(&self) -> usize {
        self.0.borrow().changes.values().map(|d| d.len()).sum()
    }
    pub fn hide(&self, device: &str) {
        self.0.borrow_mut().hidden.insert(device.into());
    }
    pub fn show_all(&self) {
        self.0.borrow_mut().hidden.clear();
    }
}

impl Remote for Mem {
    fn push(&mut self, device: &str, seq: i64, payload: &str) -> Result<bool, SyncError> {
        let mut log = self.0.borrow_mut();
        let d = log.changes.entry(device.into()).or_default();
        if d.contains_key(&seq) {
            return Ok(false);
        }
        d.insert(seq, payload.into());
        Ok(true)
    }
    fn fetch(&mut self, device: &str, seq: i64) -> Result<Option<String>, SyncError> {
        Ok(self.0.borrow().changes.get(device).and_then(|d| d.get(&seq)).cloned())
    }
    fn last_seq(&mut self, device: &str) -> Result<i64, SyncError> {
        Ok(self.0.borrow().changes.get(device).and_then(|d| d.keys().last().copied()).unwrap_or(0))
    }
    fn devices(&mut self) -> Result<Vec<String>, SyncError> {
        let log = self.0.borrow();
        Ok(log.changes.keys().filter(|d| !log.hidden.contains(*d)).cloned().collect())
    }
    fn pull(&mut self, device: &str, after: i64) -> Result<Vec<RemoteChange>, SyncError> {
        Ok(self
            .0
            .borrow()
            .changes
            .get(device)
            .map(|d| d.range(after + 1..).map(|(s, p)| RemoteChange { seq: *s, payload: p.clone() }).collect())
            .unwrap_or_default())
    }
}

/// A server that is down.
#[derive(Clone)]
pub struct Down;

/// One step against `server`, as the app runs it.
pub fn step(store: &mut SyncStore, server: impl Remote, step: Step) -> Result<(), SyncError> {
    let mut engine = SyncEngine::new(store, server, DEK, OWNER);
    match step {
        Step::Pull => engine.pull().map(drop),
        Step::Push => engine.push().map(drop),
    }
}

impl Remote for Down {
    fn push(&mut self, _: &str, _: i64, _: &str) -> Result<bool, SyncError> {
        Err(SyncError::Message("offline".into()))
    }
    fn fetch(&mut self, _: &str, _: i64) -> Result<Option<String>, SyncError> {
        Err(SyncError::Message("offline".into()))
    }
    fn last_seq(&mut self, _: &str) -> Result<i64, SyncError> {
        Err(SyncError::Message("offline".into()))
    }
    fn devices(&mut self) -> Result<Vec<String>, SyncError> {
        Err(SyncError::Message("offline".into()))
    }
    fn pull(&mut self, _: &str, _: i64) -> Result<Vec<RemoteChange>, SyncError> {
        Err(SyncError::Message("offline".into()))
    }
}

impl Local for RefCell<Store> {
    fn local<T>(&self, f: impl FnOnce(&mut Store) -> Result<T, SyncError>) -> Result<T, SyncError> {
        f(&mut self.borrow_mut())
    }
}

pub fn now() -> Timestamp {
    "2026-11-30T09:00:00Z".parse().unwrap()
}

/// One device: its own folder, store, sync store and bridge.
pub struct Device {
    pub dir: tempfile::TempDir,
    pub store: RefCell<Store>,
    pub sync: SyncStore,
    pub bridge: Bridge,
}

impl Device {
    pub fn new() -> Device {
        Device::open(tempfile::tempdir().unwrap(), super::tables(), VERSION, FORMAT)
    }

    /// A device running Sachiva `version` (an older or newer app).
    pub fn at(version: &str) -> Device {
        Device::open(tempfile::tempdir().unwrap(), super::tables(), version, FORMAT)
    }

    /// The same device, asking the account for `minimum` (a newer app
    /// after a format change).
    pub fn asking(self, minimum: &str) -> Device {
        let Device { dir, store, sync, bridge } = self;
        Device { dir, store, sync, bridge: bridge.asking(minimum) }
    }

    fn file(dir: &tempfile::TempDir, name: &str) -> PathBuf {
        dir.path().join(name)
    }

    pub fn sync_db(dir: &tempfile::TempDir) -> sachiva_core::rusqlite::Connection {
        open_keyed(&Device::file(dir, "sync.db"), &KEY).unwrap()
    }

    /// Opens (again) the device in `dir`, as the app would at start.
    pub fn open(dir: tempfile::TempDir, tables: Tables, version: &str, known: i64) -> Device {
        let store = Store::open(&Device::file(&dir, "sachiva.db"), &KEY).unwrap();
        let sync = SyncStore::open(Device::sync_db(&dir), tables).unwrap();
        let bridge = Bridge::open_reading(Device::sync_db(&dir), version, known).unwrap();
        Device { dir, store: RefCell::new(store), sync, bridge }
    }

    /// Closes and opens again: an app restart, or an update when `version`
    /// and `known` change.
    pub fn restart(self, version: &str, known: i64) -> Device {
        let Device { dir, store, sync, bridge } = self;
        drop((store, sync, bridge));
        Device::open(dir, super::tables(), version, known)
    }

    pub fn id(&self) -> String {
        self.sync.device_id().to_string()
    }

    /// One sync cycle against `server`, as the app runs it.
    pub fn cycle(&mut self, server: &Mem, force: bool) -> Cycle {
        self.try_cycle(server.clone(), force).unwrap()
    }

    pub fn try_cycle(&mut self, server: impl Remote + Clone, force: bool) -> Result<Cycle, SyncError> {
        let msg = self.store.borrow().work_log_message(&UTC, now()).unwrap();
        push_with(true, &self.store, &self.bridge, &mut self.sync, &msg, now(), force, |s, st| {
            step(s, server.clone(), st)
        })
    }

    /// Answer the first-sync question. "Use the account's data" backs up to
    /// `backup.db` in the device's folder first.
    pub fn first(&mut self, server: &Mem, start: Start) -> Cycle {
        let msg = self.store.borrow().work_log_message(&UTC, now()).unwrap();
        let backup = self.dir.path().join("backup.db");
        let store = &self.store;
        first_sync_with(
            start,
            store,
            &self.bridge,
            &mut self.sync,
            &msg,
            now(),
            || {
                store
                    .borrow()
                    .export(&backup, sachiva_core::store::Secret::Key(&KEY))
                    .map_err(|e| SyncError::Message(e.to_string()))
            },
            |s, st| step(s, server.clone(), st),
        )
        .unwrap()
    }

    /// Every synced record here, read the way the bridge reads them.
    pub fn records(&self) -> BTreeMap<(String, String), RowData> {
        let mut s = self.store.borrow_mut();
        s.enqueue_all().unwrap();
        let q = s.drain_queue(1_000_000).unwrap();
        s.clear_queued(&q).unwrap();
        q.into_iter().map(|q| ((q.entity, q.id), q.row.unwrap())).collect()
    }
}
