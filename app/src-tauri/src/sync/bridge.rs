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

use brahma_sync::{Row, SyncError, SyncStore, Tables};
use sachiva_core::rusqlite::{Connection, params};
use sachiva_core::store::sync::{ENTITIES, Queued, RowData};
use sachiva_core::store::{self, Store};
use sachiva_core::worklog::share::TABLE;
use serde_json::{Map, Value, json};

/// The row format this Sachiva writes and reads. A row with a higher `v`
/// comes from a newer Sachiva and is held.
pub const FORMAT: i64 = 1;
/// Every Sachiva table in the account starts with this.
pub const PREFIX: &str = "sachiva_";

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
    CREATE TRIGGER IF NOT EXISTS sachiva_inbox_insert AFTER INSERT ON brahma_rows
    WHEN substr(NEW.tbl, 1, 8) = 'sachiva_'
        AND substr(NEW.hlc, 24) IS NOT (SELECT value FROM brahma_local WHERE key = 'device.id')
    BEGIN
        INSERT OR IGNORE INTO sachiva_inbox (tbl, id) VALUES (NEW.tbl, NEW.id);
    END;
    CREATE TRIGGER IF NOT EXISTS sachiva_inbox_update AFTER UPDATE ON brahma_rows
    WHEN substr(NEW.tbl, 1, 8) = 'sachiva_'
        AND substr(NEW.hlc, 24) IS NOT (SELECT value FROM brahma_local WHERE key = 'device.id')
    BEGIN
        INSERT OR IGNORE INTO sachiva_inbox (tbl, id) VALUES (NEW.tbl, NEW.id);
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
}

impl Hold {
    fn reason(&self) -> &'static str {
        match self {
            Hold::Newer(_) => "newer",
            Hold::Unreadable => "unreadable",
        }
    }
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
        Ok(Bridge { conn, known, version: version.to_string() })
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
        for (tbl, id) in items {
            let outcome = match (entity(&tbl), sync.get(&tbl, &id)?) {
                (Some(e), Some(row)) => match decode(&row, self.known) {
                    Incoming::Row(r) => write(store, e, &id, Some(&r))?,
                    Incoming::Gone => write(store, e, &id, None)?,
                    Incoming::Held(h) => Outcome::Held(h),
                },
                _ => Outcome::Skip,
            };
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
                        Hold::Unreadable => None,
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
        Ok(done)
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

    /// After signing out: forget the inbox and held rows with the rest of
    /// the synced rows.
    pub fn reset(&self) -> Result<(), SyncError> {
        self.conn.execute_batch("DELETE FROM sachiva_inbox; DELETE FROM sachiva_held;")?;
        Ok(())
    }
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
