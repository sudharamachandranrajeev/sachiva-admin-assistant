//! The bridge between Sachiva's store and Brahma sync: every synced kind of
//! record (`store::sync::ENTITIES`) is a table `sachiva_<entity>` in the
//! account, one row per record.
//!
//! A row is `{json, v, updated, trashed}`: the record's JSON as a string
//! (Brahma sync keeps only plain values), the row format `v` ([`FORMAT`]),
//! when it last changed here (Unix seconds, 0 for settings) and, for a job,
//! when it went to the trash. A deleted record is a tombstone.
//!
//! Out: [`Bridge::stage`] puts every queued change in `sync.db` (skipping one
//! already there exactly as it is), and the store's queue is cleared only
//! once nothing waits to go to the server ([`Bridge::sent`]). A crash in
//! between sends a row twice at worst, which is harmless.
//!
//! In: the sync client reports only how many rows it pulled, not which, so
//! a trigger on `brahma_rows` notes every row written there by another
//! device (its stamp ends in another device id) in `sachiva_inbox`, in the
//! same transaction as the pull. [`Bridge::apply`] writes each one into the
//! store and only then takes it out of the inbox, so a crash re-applies it,
//! which is harmless too. Rows this device wrote never come back in.
//!
//! A row this Sachiva cannot read (a higher `v`, or a record that does not
//! parse) is held: it stays in `brahma_rows` and is listed in
//! `sachiva_held`, never applied. After an app update every held row is
//! tried again.

use std::collections::{BTreeMap, BTreeSet};

use brahma_sync::{KeptEdit, Row, SyncError, SyncStore, Tables};
use sachiva_core::jiff::Timestamp;
use sachiva_core::jiff::tz::TimeZone;
use sachiva_core::rusqlite::{Connection, params};
use sachiva_core::store::sync::{ENTITIES, Queued, RowData};
use sachiva_core::store::{self, Store};
use sachiva_core::worklog::share::TABLE;
use serde::Serialize;
use serde_json::{Map, Value, json};

/// The row format this Sachiva writes and reads. A row with a higher `v`
/// comes from a newer Sachiva and is held.
pub const FORMAT: i64 = 1;
/// Every Sachiva table in the account starts with this.
pub const PREFIX: &str = "sachiva_";
/// One row per Sachiva device, id = its sync device id: `{name, kind, v}`,
/// so every device can name the others. Not a store record.
pub const DEVICE_TABLE: &str = "sachiva_device";
/// The account's Sachiva settings, one row each. Not a store record.
pub const META_TABLE: &str = "sachiva_meta";
/// The row of [`META_TABLE`] that names the oldest Sachiva that may sync.
pub const META_ROW: &str = "app";
/// Its column: a version such as `0.6.0`.
pub const COLUMN_MIN_APP: &str = "min_app_version";
/// The first Sachiva that syncs every record: the minimum each device asks
/// for (or its own version, if that is older, as in a development build).
/// Raise it only with a row format change that older apps would misread.
pub const FULL_SYNC_SINCE: &str = "0.6.0";

const COLUMN_JSON: &str = "json";
const COLUMN_V: &str = "v";
const COLUMN_UPDATED: &str = "updated";
const COLUMN_TRASHED: &str = "trashed";
/// Everything queued, in one go: the queue is cleared only after sending,
/// so reading it in parts would read the same part again.
const ALL: usize = u32::MAX as usize;

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS sachiva_inbox (
        tbl TEXT NOT NULL,
        id TEXT NOT NULL,
        PRIMARY KEY (tbl, id)
    );
    CREATE TABLE IF NOT EXISTS sachiva_held (
        tbl TEXT NOT NULL,
        id TEXT NOT NULL,
        reason TEXT NOT NULL,
        v INTEGER,
        app TEXT NOT NULL,
        PRIMARY KEY (tbl, id)
    );
    CREATE TABLE IF NOT EXISTS sachiva_clash (
        entity TEXT NOT NULL,
        id TEXT NOT NULL,
        PRIMARY KEY (entity, id)
    );
    DROP TRIGGER IF EXISTS sachiva_inbox_insert;
    DROP TRIGGER IF EXISTS sachiva_inbox_update;
    CREATE TRIGGER sachiva_inbox_insert AFTER INSERT ON brahma_rows
    WHEN substr(NEW.tbl, 1, 8) = 'sachiva_'
        AND substr(NEW.hlc, 24) IS NOT (SELECT value FROM brahma_local WHERE key = 'device.id')
    BEGIN
        INSERT INTO sachiva_inbox (tbl, id) SELECT NEW.tbl, NEW.id
        WHERE NOT EXISTS (SELECT 1 FROM sachiva_inbox WHERE tbl = NEW.tbl AND id = NEW.id);
    END;
    CREATE TRIGGER sachiva_inbox_update AFTER UPDATE ON brahma_rows
    WHEN substr(NEW.tbl, 1, 8) = 'sachiva_'
        AND substr(NEW.hlc, 24) IS NOT (SELECT value FROM brahma_local WHERE key = 'device.id')
    BEGIN
        INSERT INTO sachiva_inbox (tbl, id) SELECT NEW.tbl, NEW.id
        WHERE NOT EXISTS (SELECT 1 FROM sachiva_inbox WHERE tbl = NEW.tbl AND id = NEW.id);
    END;
";

/// The account table of a kind of record.
pub fn table(entity: &str) -> String {
    format!("{PREFIX}{entity}")
}

/// The kind of record kept in an account table, if Sachiva knows it.
pub fn entity(table: &str) -> Option<&'static str> {
    let e = table.strip_prefix(PREFIX)?;
    ENTITIES.iter().find(|(x, _, _)| *x == e).map(|(x, _, _)| *x)
}

/// Sachiva keeps and writes the work-log row Udyoga and Vidya read, and a
/// table per kind of record. Adding a table makes the sync client pull
/// everything again once (it notes the tables it keeps), never on later
/// starts.
pub fn tables() -> Tables {
    let mut names: Vec<String> = ENTITIES.iter().map(|(e, _, _)| table(e)).collect();
    names.push(TABLE.to_string());
    names.push(DEVICE_TABLE.to_string());
    names.push(META_TABLE.to_string());
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    Tables::new(&[], &refs)
}

/// The row's columns, or `None` for a tombstone.
pub fn encode(row: Option<&RowData>) -> Option<Map<String, Value>> {
    let row = row?;
    let mut m = Map::new();
    m.insert(COLUMN_JSON.into(), json!(row.json));
    m.insert(COLUMN_V.into(), json!(FORMAT));
    m.insert(COLUMN_UPDATED.into(), json!(row.updated));
    m.insert(COLUMN_TRASHED.into(), json!(row.trashed));
    Some(m)
}

/// Why a row is held.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hold {
    /// Made by a newer Sachiva (its row format).
    Newer(i64),
    /// This Sachiva cannot read it.
    Unreadable,
    /// The account asks for a newer Sachiva than this one
    /// ([`Bridge::outdated`]): nothing is applied until it updates.
    Outdated,
}

impl Hold {
    fn reason(&self) -> &'static str {
        match self {
            Hold::Newer(_) => "newer",
            Hold::Unreadable => "unreadable",
            Hold::Outdated => "outdated",
        }
    }
}

/// A version as (major, minor, patch, release): `0.6.0-beta.1` comes
/// before `0.6.0`. `None` when it is not three numbers.
fn version_key(v: &str) -> Option<(u64, u64, u64, bool)> {
    let v = v.trim().trim_start_matches('v');
    let v = v.split('+').next().unwrap_or(v);
    let (core, pre) = match v.split_once('-') {
        Some((c, _)) => (c, true),
        None => (v, false),
    };
    let mut n = core.split('.').map(|p| p.parse::<u64>().ok());
    let key = (n.next()??, n.next()??, n.next()??, !pre);
    n.next().is_none().then_some(key)
}

/// Whether version `a` comes before `b`. False when either is not a
/// version: an unreadable minimum never stops a device.
pub fn older(a: &str, b: &str) -> bool {
    matches!((version_key(a), version_key(b)), (Some(a), Some(b)) if a < b)
}

/// The minimum a Sachiva at `version` asks for: [`FULL_SYNC_SINCE`], or its
/// own version when that is older (a device never asks for more than it
/// is).
pub fn own_minimum(version: &str) -> String {
    if older(version, FULL_SYNC_SINCE) { version.to_string() } else { FULL_SYNC_SINCE.to_string() }
}

/// The oldest Sachiva the account lets sync, as far as this device knows.
pub fn required(sync: &SyncStore) -> Result<Option<String>, SyncError> {
    Ok(sync
        .get(META_TABLE, META_ROW)?
        .filter(|r| !r.deleted)
        .map(|r| r.text(COLUMN_MIN_APP).to_string())
        .filter(|v| !v.is_empty()))
}

/// A row from another device, as this Sachiva reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Incoming {
    Row(RowData),
    Gone,
    Held(Hold),
}

/// Read a row. `known` is the highest row format this Sachiva reads.
pub fn decode(row: &Row, known: i64) -> Incoming {
    if row.deleted {
        return Incoming::Gone;
    }
    let v = row.values.get(COLUMN_V).and_then(Value::as_i64);
    match v {
        Some(v) if v > known => return Incoming::Held(Hold::Newer(v)),
        Some(v) if v >= 1 => {}
        _ => return Incoming::Held(Hold::Unreadable),
    }
    let Some(json) = row.values.get(COLUMN_JSON).and_then(Value::as_str) else {
        return Incoming::Held(Hold::Unreadable);
    };
    let updated = match row.values.get(COLUMN_UPDATED) {
        Some(Value::Number(n)) => match n.as_i64() {
            Some(u) => u,
            None => return Incoming::Held(Hold::Unreadable),
        },
        None | Some(Value::Null) => 0,
        Some(_) => return Incoming::Held(Hold::Unreadable),
    };
    let trashed = match row.values.get(COLUMN_TRASHED) {
        None | Some(Value::Null) => None,
        Some(Value::Number(n)) => match n.as_i64() {
            Some(t) => Some(t),
            None => return Incoming::Held(Hold::Unreadable),
        },
        Some(_) => return Incoming::Held(Hold::Unreadable),
    };
    Incoming::Row(RowData { json: json.to_string(), updated, trashed })
}

/// Whether `sync.db` already holds this version of the row (sent, waiting
/// to be sent, or the same as another device's).
fn same(here: Option<&Row>, want: Option<&Map<String, Value>>) -> bool {
    match (here, want) {
        (Some(r), None) => r.deleted,
        (Some(r), Some(m)) => !r.deleted && m.iter().all(|(k, v)| r.values.get(k) == Some(v)),
        (None, _) => false,
    }
}

fn store_err(e: store::Error) -> SyncError {
    SyncError::Message(e.to_string())
}

/// Changes taken from the store's queue and put in `sync.db`.
#[derive(Debug, Default)]
pub struct Staged {
    pub queued: Vec<Queued>,
    /// How many rows were written to `sync.db` (the rest were already there).
    pub wrote: usize,
}

/// What one [`Bridge::apply`] did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Applied {
    pub applied: usize,
    pub held: usize,
    /// Whether a clinic slot or reference changed (check for clashes).
    pub clinic: bool,
}

/// A version of a record that a newer change from another device replaced,
/// for "Changes replaced on another device".
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Replaced {
    pub table: String,
    pub id: String,
    /// The replaced version's stamp: one record can have more than one
    /// replaced version (three devices, or two clashes before anyone looked).
    pub stamp: String,
    /// "Job", "Waiting reference", …
    pub kind: String,
    pub title: String,
    /// Whether the replaced version was made here or on another device.
    pub here: bool,
    /// The device that made it: "this device", its name, or "another
    /// device (3f2a)".
    pub device: String,
    /// When it was replaced (UTC, ISO 8601).
    pub at: String,
    /// The replaced version was a deletion.
    pub deleted: bool,
    /// False when this Sachiva cannot read it (made by a newer one).
    pub can_restore: bool,
}

/// A row held back, for the "made by a newer Sachiva" notice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub table: String,
    pub id: String,
    pub reason: String,
    pub v: Option<i64>,
}

/// The bridge's own tables in `sync.db`, on a connection of its own.
pub struct Bridge {
    conn: Connection,
    known: i64,
    version: String,
    /// The minimum this device writes to `sachiva_meta` ([`own_minimum`]).
    minimum: String,
}

enum Outcome {
    Applied,
    Held(Hold),
    Skip,
}

impl Bridge {
    /// Opens the bridge on a second connection to `sync.db`, after the sync
    /// client opened it (the trigger needs `brahma_rows`). `version` is this
    /// app's version: rows held by another version are tried again.
    pub fn open(conn: Connection, version: &str) -> Result<Bridge, SyncError> {
        Bridge::open_reading(conn, version, FORMAT)
    }

    /// [`Bridge::open`] for a Sachiva that reads row formats up to `known`
    /// (tests stand in for a newer app with it).
    pub fn open_reading(conn: Connection, version: &str, known: i64) -> Result<Bridge, SyncError> {
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(SCHEMA)?;
        conn.execute(
            "INSERT OR IGNORE INTO sachiva_inbox (tbl, id) SELECT tbl, id FROM sachiva_held WHERE app != ?",
            [version],
        )?;
        Ok(Bridge { conn, known, version: version.to_string(), minimum: own_minimum(version) })
    }

    /// Ask the account for this minimum instead (tests stand in for a
    /// format change with it). Never above this app's own version.
    #[cfg(test)]
    pub fn asking(mut self, minimum: &str) -> Bridge {
        assert!(!older(&self.version, minimum), "a device never asks for more than it is");
        self.minimum = minimum.to_string();
        self
    }

    /// The version the account asks for, when this Sachiva is older: it
    /// then sends nothing and holds what comes in.
    pub fn outdated(&self, sync: &SyncStore) -> Result<Option<String>, SyncError> {
        Ok(required(sync)?.filter(|min| older(&self.version, min)))
    }

    /// Raise the account's minimum to this device's, if it is missing or
    /// lower. Run after pulling, so a higher one from another device is
    /// seen first; when two devices write at once the higher one writes
    /// again on its next sync. True when the row was written.
    pub fn claim(&self, sync: &mut SyncStore) -> Result<bool, SyncError> {
        if self.outdated(sync)?.is_some() {
            return Ok(false);
        }
        // Never lowered, and one this Sachiva cannot read is left alone.
        if required(sync)?.is_some_and(|min| !older(&min, &self.minimum)) {
            return Ok(false);
        }
        let mut v = Map::new();
        v.insert(COLUMN_MIN_APP.into(), json!(self.minimum));
        v.insert(COLUMN_V.into(), json!(FORMAT));
        sync.put(META_TABLE, META_ROW, v)?;
        Ok(true)
    }

    /// Put every queued change in `sync.db`. Nothing leaves the store's
    /// queue here.
    pub fn stage(&self, store: &Store, sync: &mut SyncStore) -> Result<Staged, SyncError> {
        let queued = store.drain_queue(ALL).map_err(store_err)?;
        let mut wrote = 0;
        for q in &queued {
            let tbl = table(&q.entity);
            let want = encode(q.row.as_ref());
            if same(sync.get(&tbl, &q.id)?.as_ref(), want.as_ref()) {
                continue;
            }
            match want {
                Some(values) => sync.put(&tbl, &q.id, values)?,
                None => sync.remove(&tbl, &q.id)?,
            }
            wrote += 1;
        }
        Ok(Staged { queued, wrote })
    }

    /// Take staged changes off the store's queue once the server holds
    /// everything (nothing waits in `sync.db`). Returns how many were taken
    /// off; a change made since it was staged stays queued.
    pub fn sent(store: &mut Store, sync: &SyncStore, staged: &Staged) -> Result<usize, SyncError> {
        if staged.queued.is_empty() || sync.pending()? > 0 {
            return Ok(0);
        }
        store.clear_queued(&staged.queued).map_err(store_err)
    }

    /// Rows changed in the store while the server was asked (the store is
    /// not locked then) that a change from another device replaced in
    /// `sync.db` during that same pull. Applying the incoming row would
    /// overwrite what was just typed, and nothing would list it. The typed
    /// edit is the newer one: it goes into `sync.db` now with a newer stamp
    /// (sent on the next sync), and the incoming version is kept as a
    /// replaced change. Run after the server was asked and before
    /// [`Bridge::apply`]. Returns how many were kept.
    pub fn keep_typed(&self, store: &Store, sync: &mut SyncStore, staged: &Staged) -> Result<usize, SyncError> {
        let before: BTreeSet<(&str, &str, i64)> =
            staged.queued.iter().map(|q| (q.entity.as_str(), q.id.as_str(), q.n)).collect();
        let mut kept = 0;
        for q in store.drain_queue(ALL).map_err(store_err)? {
            if before.contains(&(q.entity.as_str(), q.id.as_str(), q.n)) {
                continue;
            }
            let tbl = table(&q.entity);
            let arrived: bool = self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM sachiva_inbox WHERE tbl = ? AND id = ?)",
                params![tbl, q.id],
                |r| r.get(0),
            )?;
            if !arrived {
                continue;
            }
            let want = encode(q.row.as_ref());
            if !same(sync.get(&tbl, &q.id)?.as_ref(), want.as_ref()) {
                sync.keep_current(&tbl, &q.id)?;
                match want {
                    Some(values) => sync.put(&tbl, &q.id, values)?,
                    None => sync.remove(&tbl, &q.id)?,
                }
                kept += 1;
            }
            self.conn.execute("DELETE FROM sachiva_inbox WHERE tbl = ? AND id = ?", params![tbl, q.id])?;
        }
        Ok(kept)
    }

    /// Rows waiting to be written into the store.
    #[cfg(test)]
    pub fn inbox(&self) -> Result<usize, SyncError> {
        Ok(self.conn.query_row("SELECT count(*) FROM sachiva_inbox", [], |r| r.get(0))?)
    }

    /// Write every row other devices sent into the store. A row is taken
    /// out of the inbox only after it was written or held.
    pub fn apply(&self, store: &mut Store, sync: &SyncStore) -> Result<Applied, SyncError> {
        let items: Vec<(String, String)> = {
            let mut st = self.conn.prepare("SELECT tbl, id FROM sachiva_inbox ORDER BY rowid")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?
        };
        let mut done = Applied::default();
        let outdated = self.outdated(sync)?.is_some();
        // Milestones another device's tombstone took away here.
        let mut gone_milestones = Vec::new();
        for (tbl, id) in items {
            let outcome = match (entity(&tbl), sync.get(&tbl, &id)?) {
                (Some(_), Some(_)) if outdated => Outcome::Held(Hold::Outdated),
                (Some(e), Some(row)) => match decode(&row, self.known) {
                    Incoming::Row(r) => write(store, e, &id, Some(&r))?,
                    Incoming::Gone => {
                        if e == "work_log_milestone"
                            && let Some(here) = store.synced_row(e, &id).map_err(store_err)?
                        {
                            gone_milestones.push(here);
                        }
                        write(store, e, &id, None)?
                    }
                    Incoming::Held(h) => Outcome::Held(h),
                },
                _ => Outcome::Skip,
            };
            if matches!(outcome, Outcome::Applied) && matches!(entity(&tbl), Some("clinic_slot" | "clinic_entry")) {
                done.clinic = true;
            }
            let tx = self.conn.unchecked_transaction()?;
            tx.execute("DELETE FROM sachiva_inbox WHERE tbl = ? AND id = ?", params![tbl, id])?;
            match outcome {
                Outcome::Applied => {
                    tx.execute("DELETE FROM sachiva_held WHERE tbl = ? AND id = ?", params![tbl, id])?;
                    done.applied += 1;
                }
                Outcome::Held(h) => {
                    let v = match h {
                        Hold::Newer(v) => Some(v),
                        Hold::Unreadable | Hold::Outdated => None,
                    };
                    tx.execute(
                        "INSERT INTO sachiva_held (tbl, id, reason, v, app) VALUES (?1, ?2, ?3, ?4, ?5)
                         ON CONFLICT(tbl, id) DO UPDATE SET reason = ?3, v = ?4, app = ?5",
                        params![tbl, id, h.reason(), v, self.version],
                    )?;
                    done.held += 1;
                }
                Outcome::Skip => {}
            }
            tx.commit()?;
        }
        // Once every row is in: a milestone the log here still reaches stays.
        for m in &gone_milestones {
            store.keep_reached_milestone(m, Timestamp::now()).map_err(store_err)?;
        }
        self.review(store, sync)?;
        Ok(done)
    }

    /// Bring the store's list of held rows and the kept edits up to date
    /// with the store: after every apply, and after a local change that may
    /// settle a booking clash.
    ///
    /// A kept edit is dropped when there is nothing left to choose: it is
    /// the same as the record now, it belongs to no Sachiva record (the
    /// shared work-log row), it is a reminder answer, it is a milestone (the earliest one is kept
    /// instead), or it is a booking whose clash was just settled.
    pub fn review(&self, store: &mut Store, sync: &SyncStore) -> Result<(), SyncError> {
        let held: Vec<(String, String)> =
            self.held()?.into_iter().filter_map(|h| entity(&h.table).map(|e| (e.to_string(), h.id))).collect();
        store.set_held(&held).map_err(store_err)?;

        let clashing: BTreeSet<(String, String)> = clash_rows(store)?;
        let before: BTreeSet<(String, String)> = {
            let mut st = self.conn.prepare("SELECT entity, id FROM sachiva_clash")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?
        };
        for k in sync.kept_edits()? {
            // Nothing to choose for a reminder answer: the newer one stands.
            let Some(e) = entity(&k.table).filter(|e| *e != "reminder_ack") else {
                sync.dismiss_kept(&k)?;
                continue;
            };
            let key = (e.to_string(), k.id.clone());
            if before.contains(&key) && !clashing.contains(&key) {
                sync.dismiss_kept(&k)?;
                continue;
            }
            let here = store.synced_row(e, &k.id).map_err(store_err)?;
            match decode(&kept_row(&k), self.known) {
                Incoming::Row(r) if e == "work_log_milestone" => {
                    store.keep_earliest_milestone(&r).map_err(store_err)?;
                    sync.dismiss_kept(&k)?;
                }
                Incoming::Row(r) if here.as_ref() == Some(&r) => sync.dismiss_kept(&k)?,
                Incoming::Gone if here.is_none() => sync.dismiss_kept(&k)?,
                _ => {}
            }
        }
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM sachiva_clash", [])?;
        for (e, id) in &clashing {
            tx.execute("INSERT INTO sachiva_clash (entity, id) VALUES (?, ?)", params![e, id])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// "Changes replaced on another device", newest first. A booking caught
    /// in a clash is left to the clash card.
    pub fn replaced(&self, store: &Store, sync: &SyncStore, tz: &TimeZone) -> Result<Vec<Replaced>, SyncError> {
        let clashing = clash_rows(store)?;
        let me = sync.device_id().to_string();
        let names = device_names(sync)?;
        let mut out = Vec::new();
        for k in sync.kept_edits()? {
            let Some(e) = entity(&k.table) else { continue };
            if clashing.contains(&(e.to_string(), k.id.clone())) {
                continue;
            }
            let incoming = decode(&kept_row(&k), self.known);
            let json = k.row.get(COLUMN_JSON).and_then(Value::as_str).unwrap_or("");
            let named = store.describe_synced(e, &k.id, json, tz);
            let hlc = k.row.get("hlc").and_then(Value::as_str).unwrap_or("");
            let by = writer(hlc).filter(|d| *d != me);
            out.push(Replaced {
                table: k.table.clone(),
                id: k.id.clone(),
                stamp: hlc.to_string(),
                kind: named.kind,
                title: named.title,
                here: by.is_none(),
                device: device_words(by, &names),
                at: k.at.clone(),
                deleted: incoming == Incoming::Gone,
                can_restore: !matches!(incoming, Incoming::Held(_)),
            });
        }
        Ok(out)
    }

    /// Make a replaced version the current one here and, once sent, on every
    /// device. True when it is one undo step (undo knows the record).
    /// `stamp` picks one of several replaced versions of the record (`None`:
    /// the newest).
    pub fn restore(
        &self,
        store: &mut Store,
        sync: &SyncStore,
        tbl: &str,
        id: &str,
        stamp: Option<&str>,
        now: Timestamp,
    ) -> Result<bool, SyncError> {
        let k = find_kept(sync, tbl, id, stamp)?;
        let e = entity(tbl).ok_or_else(|| SyncError::Message("Sachiva does not keep that kind of record.".into()))?;
        let row = match decode(&kept_row(&k), self.known) {
            Incoming::Row(r) => Some(r),
            Incoming::Gone => None,
            Incoming::Held(_) => {
                return Err(SyncError::Message(
                    "This change was made by a newer Sachiva. Update this device to restore it.".into(),
                ));
            }
        };
        let undoable = store.restore_replaced(e, id, row.as_ref(), now).map_err(store_err)?;
        sync.dismiss_kept(&k)?;
        self.review(store, sync)?;
        Ok(undoable)
    }

    /// Forget a replaced version: the newer change stays.
    pub fn dismiss(sync: &SyncStore, tbl: &str, id: &str, stamp: Option<&str>) -> Result<(), SyncError> {
        sync.dismiss_kept(&find_kept(sync, tbl, id, stamp)?)
    }

    /// Which device last wrote a record, as far as this device knows: `None`
    /// for this one (or a record never synced).
    pub fn written_by(sync: &SyncStore, entity: &str, id: &str) -> Result<Option<String>, SyncError> {
        let me = sync.device_id();
        Ok(sync.get(&table(entity), id)?.and_then(|r| writer(&r.hlc).filter(|d| *d != me).map(str::to_string)))
    }

    /// Rows held back, for the notice.
    pub fn held(&self) -> Result<Vec<Held>, SyncError> {
        let mut st = self.conn.prepare("SELECT tbl, id, reason, v FROM sachiva_held ORDER BY tbl, id")?;
        let rows = st
            .query_map([], |r| Ok(Held { table: r.get(0)?, id: r.get(1)?, reason: r.get(2)?, v: r.get(3)? }))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Whether a row is held.
    #[cfg(test)]
    pub fn is_held(&self, tbl: &str, id: &str) -> Result<bool, SyncError> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sachiva_held WHERE tbl = ? AND id = ?)",
            params![tbl, id],
            |r| r.get(0),
        )?)
    }

    /// Put every Sachiva row `sync.db` holds in the inbox, so the next
    /// [`Bridge::apply`] writes the account's records into the store again
    /// (first sync on a device that has data, or after a restore: the
    /// cursors may already be past them).
    pub fn queue_known(&self) -> Result<usize, SyncError> {
        Ok(self.conn.execute(
            "INSERT OR IGNORE INTO sachiva_inbox (tbl, id)
             SELECT tbl, id FROM brahma_rows WHERE substr(tbl, 1, 8) = 'sachiva_' ORDER BY hlc",
            [],
        )?)
    }

    /// When each device last changed anything this device has seen
    /// (Unix milliseconds, from its newest stamp), by device id.
    pub fn last_seen(&self) -> Result<BTreeMap<String, i64>, SyncError> {
        let mut st = self.conn.prepare("SELECT hlc FROM brahma_rows")?;
        let mut out: BTreeMap<String, i64> = BTreeMap::new();
        for hlc in st.query_map([], |r| r.get::<_, String>(0))? {
            let hlc = hlc?;
            let (Some(d), Some(ms)) = (writer(&hlc), hlc.split('-').next().and_then(|m| m.parse::<i64>().ok())) else {
                continue;
            };
            let e = out.entry(d.to_string()).or_insert(ms);
            *e = (*e).max(ms);
        }
        Ok(out)
    }

    /// After signing out: forget the inbox and held rows with the rest of
    /// the synced rows.
    pub fn reset(&self) -> Result<(), SyncError> {
        self.conn.execute_batch("DELETE FROM sachiva_inbox; DELETE FROM sachiva_held; DELETE FROM sachiva_clash;")?;
        Ok(())
    }
}

/// A device as other devices see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceRow {
    pub id: String,
    pub name: String,
    /// `android`, `linux`, `windows`, `macos`.
    pub kind: String,
}

/// The longest device name.
pub const NAME_MAX: usize = 40;

/// A name fit to keep: trimmed, one line, at most [`NAME_MAX`] characters.
pub fn clean_name(name: &str) -> Result<String, SyncError> {
    let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err(SyncError::Message("Give this device a name.".into()));
    }
    if name.chars().count() > NAME_MAX {
        return Err(SyncError::Message(format!("Keep the name to {NAME_MAX} characters.")));
    }
    Ok(name)
}

/// Every Sachiva device's row, by id.
pub fn devices(sync: &SyncStore) -> Result<Vec<DeviceRow>, SyncError> {
    Ok(sync
        .rows(DEVICE_TABLE)?
        .into_iter()
        .map(|r| DeviceRow { name: r.text("name").to_string(), kind: r.text("kind").to_string(), id: r.id })
        .filter(|d| !d.name.is_empty())
        .collect())
}

/// Device names by id.
pub fn device_names(sync: &SyncStore) -> Result<BTreeMap<String, String>, SyncError> {
    Ok(devices(sync)?.into_iter().map(|d| (d.id, d.name)).collect())
}

/// Write this device's row: its name and kind. `false` when it already
/// says exactly that.
pub fn put_device(sync: &mut SyncStore, name: &str, kind: &str) -> Result<bool, SyncError> {
    let name = clean_name(name)?;
    let me = sync.device_id().to_string();
    if sync.get(DEVICE_TABLE, &me)?.is_some_and(|r| !r.deleted && r.text("name") == name && r.text("kind") == kind) {
        return Ok(false);
    }
    let mut v = Map::new();
    v.insert("name".into(), json!(name));
    v.insert("kind".into(), json!(kind));
    v.insert(COLUMN_V.into(), json!(FORMAT));
    sync.put(DEVICE_TABLE, &me, v)?;
    Ok(true)
}

/// "this device" for `None`, else the device's name, or "another device
/// (3f2a)" when it has not named itself.
pub fn device_words(device: Option<&str>, names: &BTreeMap<String, String>) -> String {
    match device {
        None => "this device".into(),
        Some(d) => match names.get(d) {
            Some(n) => n.clone(),
            None => format!("another device ({})", d.get(..4).unwrap_or(d)),
        },
    }
}

/// The device id at the end of a stamp (`<millis>-<counter>-<device>`).
fn writer(hlc: &str) -> Option<&str> {
    hlc.splitn(3, '-').nth(2).filter(|d| !d.is_empty())
}

/// A kept edit as a row, to read it like any other.
fn kept_row(k: &KeptEdit) -> Row {
    let deleted = match k.row.get("deleted") {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        _ => false,
    };
    Row {
        table: k.table.clone(),
        id: k.id.clone(),
        hlc: k.row.get("hlc").and_then(Value::as_str).unwrap_or("").to_string(),
        deleted,
        values: k.row.clone(),
        children: None,
    }
}

fn find_kept(sync: &SyncStore, tbl: &str, id: &str, stamp: Option<&str>) -> Result<KeptEdit, SyncError> {
    sync.kept_edits()?
        .into_iter()
        .find(|k| {
            k.table == tbl
                && k.id == id
                && stamp.is_none_or(|s| k.row.get("hlc").and_then(Value::as_str).unwrap_or("") == s)
        })
        .ok_or_else(|| SyncError::Message("That replaced change is no longer here.".into()))
}

/// Every clinic slot and reference caught in a booking clash now.
fn clash_rows(store: &Store) -> Result<BTreeSet<(String, String)>, SyncError> {
    let clashes = store.clinic_clashes().map_err(store_err)?;
    Ok(clashes
        .iter()
        .flat_map(|c| {
            let slots = c.slot_ids.iter().map(|id| ("clinic_slot".to_string(), id.clone()));
            slots.chain(c.entry_ids.iter().map(|id| ("clinic_entry".to_string(), id.clone())))
        })
        .collect())
}

fn write(store: &mut Store, entity: &str, id: &str, row: Option<&RowData>) -> Result<Outcome, SyncError> {
    match store.apply_remote(entity, id, row) {
        Ok(()) => Ok(Outcome::Applied),
        Err(store::Error::Json(_) | store::Error::Invalid(_)) => Ok(Outcome::Held(Hold::Unreadable)),
        Err(e) => Err(store_err(e)),
    }
}

#[cfg(test)]
mod live;
#[cfg(test)]
mod tests;
