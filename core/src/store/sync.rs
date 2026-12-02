//! What the sync bridge needs from the store. No network here.
//!
//! Out: triggers (migration 12) put every changed row of a synced table in
//! `sync_queue` as (entity, id), in the same transaction as the change, so
//! saves, undo, purge, restore and clinic outcomes are all caught. The bridge
//! reads them with [`Store::drain_queue`], hands them to the sync client, and
//! then calls [`Store::clear_queued`]. Nothing is queued while sync is off
//! (the default, so a user who never signs in queues nothing).
//!
//! In: [`Store::apply_remote`] writes a row from another device as it came,
//! with no checks that assume an order (a job can arrive before its list or
//! priority level), with the `applying` flag set so it is not queued again,
//! and drops every local undo step that touched the row.
//!
//! Never synced: undo history, work-log search (rebuilt here by triggers),
//! keys, and every setting not in [`SYNCED_SETTINGS`].

use serde::{Deserialize, Serialize};

use super::*;

/// The settings (`kv` keys) that are the same on every device. Every other
/// key (AI help, theme, window, autostart, setup, updates, reminder ticks,
/// maintenance) belongs to one device and never syncs.
pub const SYNCED_SETTINGS: &[&str] = &["reminders.settings", "work_log_pack", "worklog.friday", "worklog.friday.taken"];

/// Every synced kind of row: (entity, table, id column). Settings are the
/// entity `setting`, one row per key in [`SYNCED_SETTINGS`].
pub const ENTITIES: &[(&str, &str, &str)] = &[
    ("task", "tasks", "id"),
    ("waitlist", "waitlists", "id"),
    ("count", "counts", "uid"),
    ("figures", "figures", "uid"),
    ("template", "task_templates", "id"),
    ("clinic_entry", "clinic_entries", "id"),
    ("clinic_slot", "clinic_slots", "id"),
    ("focus", "focus_sessions", "id"),
    ("priority_feedback", "priority_feedback", "id"),
    ("priority_config", "priority_config", "id"),
    ("calendar_import", "calendar_imports", "id"),
    ("work_log", "work_log", "id"),
    ("work_log_learning", "work_log_learning", "id"),
    ("work_log_dismissed", "work_log_dismissed", "id"),
    ("work_log_milestone", "work_log_milestones", "id"),
    ("work_log_snoozed", "work_log_snoozed", "id"),
    ("work_log_story", "work_log_stories", "id"),
    ("reminder_ack", "reminder_acks", "id"),
    ("setting", "kv", "key"),
];

/// What undo says when the change it would take back was since changed on
/// another device.
pub const UNDO_BLOCKED: &str = "Undo isn't available: this was changed on another device";

/// What an edit here says when a newer Sachiva changed the record on another
/// device (the row is held, see [`Store::set_held`]). Migration 13's
/// triggers raise exactly this text.
pub const HELD_EDIT: &str = "This item was changed by a newer Sachiva. Update this device to edit it.";

/// The `history.entity` of a step whose rows were changed on another device.
pub(super) const REPLACED: &str = "replaced";

/// Namespace of the ids given to counts and figures saved before sync.
const BACKFILL: uuid::Uuid = uuid::Uuid::from_u128(0x5ac1_7a0a_c0a7_4f1d_8e2b_1c3d_5e7f_9a0b);

/// A row as it travels: the record's JSON, when it last changed here (Unix
/// seconds; 0 for settings), and for a job, when it went to the trash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RowData {
    pub json: String,
    pub updated: i64,
    #[serde(default)]
    pub trashed: Option<i64>,
}

/// One queued change. `row` is `None` when the row is gone (a tombstone).
/// `n` counts the changes to it since it was queued, so clearing it after
/// sending never drops a change made in between.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Queued {
    pub entity: String,
    pub id: String,
    pub n: i64,
    pub row: Option<RowData>,
}

/// A record named for the user: "Job" and its title.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Described {
    pub kind: String,
    pub title: String,
}

/// A count as it travels: its uid is the row id.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SyncedCount {
    task_id: String,
    at: Timestamp,
    delta: i64,
    #[serde(default)]
    note: String,
}

fn table_of(entity: &str) -> Result<(&'static str, &'static str)> {
    ENTITIES
        .iter()
        .find(|(e, _, _)| *e == entity)
        .map(|(_, t, id)| (*t, *id))
        .ok_or_else(|| Error::Invalid(format!("Unknown kind of synced record: {entity}.")))
}

fn synced_setting(key: &str) -> Result<()> {
    if SYNCED_SETTINGS.contains(&key) {
        Ok(())
    } else {
        Err(Error::Invalid(format!("The setting {key} stays on each device.")))
    }
}

/// `key IN (…)` for the shared settings, to pick them out of `kv`.
fn synced_keys() -> String {
    let keys: Vec<String> = SYNCED_SETTINGS.iter().map(|k| format!("'{k}'")).collect();
    format!("key IN ({})", keys.join(", "))
}

/// The row as it is here now, or `None` if it is gone.
fn read(conn: &Connection, entity: &str, id: &str) -> Result<Option<RowData>> {
    let row = match entity {
        "task" => conn
            .query_row("SELECT json, updated_at, deleted_at FROM tasks WHERE id = ?", [id], |r| {
                Ok(RowData { json: r.get(0)?, updated: r.get(1)?, trashed: r.get(2)? })
            })
            .optional()?,
        "count" => {
            let c = conn
                .query_row("SELECT task_id, at, delta, note FROM counts WHERE uid = ?", [id], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?))
                })
                .optional()?;
            match c {
                None => None,
                Some((task_id, at, delta, note)) => {
                    let json = serde_json::to_string(&SyncedCount { task_id, at: ts(at), delta, note })?;
                    Some(RowData { json, updated: at, trashed: None })
                }
            }
        }
        "figures" => conn
            .query_row("SELECT json, saved_at FROM figures WHERE uid = ?", [id], |r| {
                Ok(RowData { json: r.get(0)?, updated: r.get(1)?, trashed: None })
            })
            .optional()?,
        "setting" => {
            synced_setting(id)?;
            conn.query_row("SELECT json FROM kv WHERE key = ?", [id], |r| {
                Ok(RowData { json: r.get(0)?, updated: 0, trashed: None })
            })
            .optional()?
        }
        _ => {
            let (table, _) = table_of(entity)?;
            conn.query_row(&format!("SELECT json, updated_at FROM {table} WHERE id = ?"), [id], |r| {
                Ok(RowData { json: r.get(0)?, updated: r.get(1)?, trashed: None })
            })
            .optional()?
        }
    };
    Ok(row)
}

fn parse<T: DeserializeOwned>(json: &str) -> Result<()> {
    serde_json::from_str::<T>(json)?;
    Ok(())
}

/// The record reads as this version of Sachiva understands it. A record it
/// cannot read (from a newer Sachiva) is refused, not stored, so it can never
/// stop the rest of the data from loading; the bridge keeps it for later.
fn check(entity: &str, id: &str, json: &str) -> Result<()> {
    match entity {
        "task" => parse::<Task>(json),
        "waitlist" => parse::<WaitList>(json),
        "count" => parse::<SyncedCount>(json),
        "figures" => parse::<Figures>(json),
        "template" => parse::<crate::work::Template>(json),
        "clinic_entry" => parse::<crate::clinic::Entry>(json),
        "clinic_slot" => parse::<crate::clinic::Slot>(json),
        "focus" => parse::<focus::FocusSession>(json),
        "priority_feedback" => parse::<serde_json::Value>(json),
        "priority_config" => parse::<crate::priority::PriorityConfig>(json),
        "calendar_import" => parse::<calendar::Imported>(json),
        "work_log" => parse::<crate::worklog::Entry>(json),
        "work_log_learning" => parse::<crate::worklog::Learned>(json),
        "work_log_dismissed" => parse::<super::worklog::Dismissed>(json),
        "work_log_milestone" => parse::<crate::worklog::achievements::Milestone>(json),
        "work_log_snoozed" => parse::<super::worklog::Snoozed>(json),
        "work_log_story" => parse::<crate::worklog::star::Story>(json),
        "reminder_ack" => parse::<crate::reminders::Ack>(json),
        "setting" => match id {
            "reminders.settings" => parse::<crate::reminders::Settings>(json),
            "work_log_pack" => parse::<crate::worklog::review::Bands>(json),
            "worklog.friday" => parse::<crate::worklog::friday::Friday>(json),
            "worklog.friday.taken" => parse::<Timestamp>(json),
            _ => synced_setting(id),
        },
        _ => table_of(entity).map(|_| ()),
    }
}

/// Write a row from another device, or remove it when `row` is `None`.
fn write(tx: &rusqlite::Transaction, entity: &str, id: &str, row: Option<&RowData>) -> Result<()> {
    let (table, key) = table_of(entity)?;
    let Some(row) = row else {
        tx.execute(&format!("DELETE FROM {table} WHERE {key} = ?"), [id])?;
        return Ok(());
    };
    match entity {
        "task" => {
            tx.execute(
                "INSERT INTO tasks (id, json, updated_at, deleted_at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(id) DO UPDATE SET json = ?2, updated_at = ?3, deleted_at = ?4",
                params![id, row.json, row.updated, row.trashed],
            )?;
        }
        "count" => {
            let c: SyncedCount = serde_json::from_str(&row.json)?;
            tx.execute(
                "INSERT INTO counts (uid, task_id, at, delta, note) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(uid) DO UPDATE SET task_id = ?2, at = ?3, delta = ?4, note = ?5",
                params![id, c.task_id, c.at.as_second(), c.delta, c.note],
            )?;
        }
        "figures" => {
            let f: Figures = serde_json::from_str(&row.json)?;
            tx.execute(
                "INSERT INTO figures (uid, list_id, span, start, json, saved_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(uid) DO UPDATE SET list_id = ?2, span = ?3, start = ?4, json = ?5, saved_at = ?6",
                params![id, f.list_id, span_key(f.span), f.start.to_string(), row.json, row.updated],
            )?;
        }
        "setting" => {
            tx.execute(
                "INSERT INTO kv (key, json) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET json = ?2",
                params![id, row.json],
            )?;
        }
        _ => {
            tx.execute(
                &format!(
                    "INSERT INTO {table} (id, json, updated_at) VALUES (?1, ?2, ?3)
                     ON CONFLICT(id) DO UPDATE SET json = ?2, updated_at = ?3"
                ),
                params![id, row.json, row.updated],
            )?;
        }
    }
    Ok(())
}

/// Whether milestone `a` was reached before milestone `b`.
fn unlocked_first(a: &str, b: &str) -> Result<bool> {
    let at = |j: &str| -> Result<Timestamp> {
        Ok(serde_json::from_str::<crate::worklog::achievements::Milestone>(j)?.unlocked_at)
    };
    Ok(at(a)? < at(b)?)
}

/// Drop every local undo step that touched this row, whole steps only, so
/// undo can never put back a version another device has since replaced. Each
/// dropped step leaves a marker, so undo says why instead of silently taking
/// back an older, unrelated change.
fn forget_undo(tx: &rusqlite::Transaction, entity: &str, id: &str) -> Result<()> {
    let groups: Vec<i64> = {
        let mut st = tx.prepare("SELECT DISTINCT group_id FROM history WHERE entity = ? AND task_id = ?")?;
        st.query_map([entity, id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    for g in groups {
        tx.execute(
            "INSERT INTO history (group_id, task_id, before_json, label, at, entity)
             SELECT ?1, '', NULL, 'changed on another device', max(at), ?2 FROM history WHERE group_id = ?1",
            params![g, REPLACED],
        )?;
        tx.execute("DELETE FROM history WHERE group_id = ? AND entity != ?", params![g, REPLACED])?;
    }
    Ok(())
}

/// Give counts and figures saved before migration 12 their ids. The id comes
/// from what the row holds, so two copies of one database (a backup restored
/// on a second device) give the same row the same id and it is not counted
/// twice.
pub(super) fn backfill_uids(tx: &rusqlite::Transaction) -> Result<()> {
    let counts: Vec<(i64, String)> = {
        let mut st = tx.prepare("SELECT id, task_id, at, delta, note FROM counts WHERE uid IS NULL")?;
        st.query_map([], |r| {
            let (id, task, at, delta, note): (i64, String, i64, i64, String) =
                (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?);
            Ok((id, format!("count|{id}|{task}|{at}|{delta}|{note}")))
        })?
        .collect::<rusqlite::Result<_>>()?
    };
    for (id, seed) in counts {
        let uid = uuid::Uuid::new_v5(&BACKFILL, seed.as_bytes()).to_string();
        tx.execute("UPDATE counts SET uid = ? WHERE id = ?", params![uid, id])?;
    }
    let figures: Vec<(i64, String)> = {
        let mut st = tx.prepare("SELECT seq, list_id, span, start, saved_at, json FROM figures WHERE uid IS NULL")?;
        st.query_map([], |r| {
            let (seq, list, span, start, saved, json): (i64, String, String, String, i64, String) =
                (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?);
            Ok((seq, format!("figures|{seq}|{list}|{span}|{start}|{saved}|{json}")))
        })?
        .collect::<rusqlite::Result<_>>()?
    };
    for (seq, seed) in figures {
        let uid = uuid::Uuid::new_v5(&BACKFILL, seed.as_bytes()).to_string();
        tx.execute("UPDATE figures SET uid = ? WHERE seq = ?", params![uid, seq])?;
    }
    Ok(())
}

impl Store {
    /// Whether changes made here are queued for sync.
    pub fn sync_enabled(&self) -> Result<bool> {
        Ok(self.conn.query_row("SELECT enabled = 1 FROM sync_state", [], |r| r.get(0))?)
    }

    /// Turn queueing on (signed in) or off (signed out). Returns whether it
    /// was on before. Turning it off empties the queue. Turning it on queues
    /// only changes made from now; to send what is already here (first sync
    /// on a device that has data, "Merge"), call [`Store::enqueue_all`] too.
    /// A restored backup always starts with it off.
    pub fn set_sync_enabled(&mut self, on: bool) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let was: bool = tx.query_row("SELECT enabled = 1 FROM sync_state", [], |r| r.get(0))?;
        tx.execute("UPDATE sync_state SET enabled = ?", [on])?;
        if !on {
            tx.execute("DELETE FROM sync_queue", [])?;
        }
        tx.commit()?;
        Ok(was)
    }

    /// Queue every synced row this device holds: trashed jobs, settings and
    /// all. Returns how many rows are queued now.
    pub fn enqueue_all(&mut self) -> Result<usize> {
        let tx = self.conn.transaction()?;
        for (entity, table, id) in ENTITIES {
            let only = if *table == "kv" { synced_keys() } else { "true".to_owned() };
            tx.execute(
                &format!(
                    "INSERT INTO sync_queue (entity, id) SELECT ?, {id} FROM {table} WHERE {only}
                     ON CONFLICT DO UPDATE SET n = n + 1"
                ),
                [entity],
            )?;
        }
        tx.commit()?;
        self.queued()
    }

    /// Whether this device holds any synced record (trashed jobs and shared
    /// settings count): the first sync then asks Merge or Use the account's
    /// data. Undo history and device-only settings do not count.
    pub fn has_synced_records(&self) -> Result<bool> {
        for (_, table, _) in ENTITIES {
            let only = if *table == "kv" { synced_keys() } else { "true".to_owned() };
            let any: bool =
                self.conn.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE {only})"), [], |r| r.get(0))?;
            if any {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// "Use the account's data": remove every synced record here (and the
    /// undo history, which could bring them back), without queueing
    /// anything, so the account's records can be written in their place.
    /// Device-only settings stay. Take a backup first.
    pub fn clear_synced_records(&mut self) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("UPDATE sync_state SET applying = 1", [])?;
        for (_, table, _) in ENTITIES {
            let only = if *table == "kv" { synced_keys() } else { "true".to_owned() };
            tx.execute(&format!("DELETE FROM {table} WHERE {only}"), [])?;
        }
        tx.execute_batch("DELETE FROM history; DELETE FROM sync_queue; DELETE FROM sync_held;")?;
        tx.execute("UPDATE sync_state SET applying = 0", [])?;
        tx.commit()?;
        Ok(())
    }

    /// How many rows wait to be sent.
    pub fn queued(&self) -> Result<usize> {
        Ok(self.conn.query_row("SELECT count(*) FROM sync_queue", [], |r| r.get(0))?)
    }

    /// Up to `limit` queued rows, as they are now. They stay queued until
    /// [`Store::clear_queued`].
    pub fn drain_queue(&self, limit: usize) -> Result<Vec<Queued>> {
        let mut st = self.conn.prepare("SELECT entity, id, n FROM sync_queue ORDER BY entity, id LIMIT ?")?;
        let keys = st
            .query_map([limit as i64], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        keys.into_iter()
            .map(|(entity, id, n)| {
                let row = read(&self.conn, &entity, &id)?;
                Ok(Queued { entity, id, n, row })
            })
            .collect()
    }

    /// Take rows the sync client now holds off the queue. A row changed again
    /// since it was drained stays queued. Returns how many were taken off.
    pub fn clear_queued(&mut self, sent: &[Queued]) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let mut done = 0;
        for q in sent {
            done += tx.execute(
                "DELETE FROM sync_queue WHERE entity = ? AND id = ? AND n = ?",
                params![q.entity, q.id, q.n],
            )?;
        }
        tx.commit()?;
        Ok(done)
    }

    /// Write a change from another device: `row` is the record, `None` a
    /// deletion. Rows arrive in any order, so only the record's own shape is
    /// checked. It is not queued again, search stays in step, and local undo
    /// steps that touched the row are dropped.
    pub fn apply_remote(&mut self, entity: &str, id: &str, row: Option<&RowData>) -> Result<()> {
        if entity == "setting" {
            synced_setting(id)?;
        }
        if let Some(row) = row {
            check(entity, id, &row.json)?;
        }
        let tx = self.conn.transaction()?;
        forget_undo(&tx, entity, id)?;
        // A milestone keeps the day it was first reached on any device: when
        // this device reached it earlier, its own copy stays and goes out
        // again, so every device ends with the earliest.
        if entity == "work_log_milestone"
            && let Some(row) = row
            && let Some(here) = read(&tx, entity, id)?
            && unlocked_first(&here.json, &row.json)?
        {
            tx.execute("UPDATE work_log_milestones SET json = json WHERE id = ?", [id])?;
            tx.commit()?;
            return Ok(());
        }
        tx.execute("UPDATE sync_state SET applying = 1", [])?;
        write(&tx, entity, id, row)?;
        tx.execute("UPDATE sync_state SET applying = 0", [])?;
        tx.commit()?;
        Ok(())
    }

    /// The row as it is here now (see [`RowData`]), or `None` if it is gone.
    pub fn synced_row(&self, entity: &str, id: &str) -> Result<Option<RowData>> {
        read(&self.conn, entity, id)
    }

    /// A version of a row that another device's newer change replaced
    /// ("Changes replaced on another device"), put back as the current
    /// version: written here and queued, so it wins on every device. `None`
    /// puts back a deletion. One undo step where undo knows the record
    /// (not for counts, figures and settings).
    pub fn restore_replaced(&mut self, entity: &str, id: &str, row: Option<&RowData>, now: Timestamp) -> Result<bool> {
        if let Some(row) = row {
            check(entity, id, &row.json)?;
        }
        let tx = self.conn.transaction()?;
        let undoable = entity == "task" || records::table(entity).is_ok();
        if undoable {
            let group: i64 = tx.query_row("SELECT coalesce(max(group_id), 0) + 1 FROM history", [], |r| r.get(0))?;
            let before = read(&tx, entity, id)?;
            tx.execute(
                "INSERT INTO history (group_id, task_id, before_json, before_deleted_at, label, at, entity, before_updated_at)
                 VALUES (?, ?, ?, ?, 'restore a replaced change', ?, ?, ?)",
                params![
                    group,
                    id,
                    before.as_ref().map(|b| &b.json),
                    before.as_ref().and_then(|b| b.trashed),
                    now.as_second(),
                    entity,
                    before.as_ref().map(|b| b.updated)
                ],
            )?;
        }
        write(&tx, entity, id, row)?;
        tx.commit()?;
        Ok(undoable)
    }

    /// A milestone a tombstone from another device just removed, put back
    /// (and sent again) when this device's work log still reaches it: a
    /// milestone is never taken away while the log still earns it.
    pub fn keep_reached_milestone(&mut self, gone: &RowData, now: Timestamp) -> Result<bool> {
        let m: crate::worklog::achievements::Milestone = serde_json::from_str(&gone.json)?;
        if read(&self.conn, "work_log_milestone", &m.id)?.is_some() {
            return Ok(false);
        }
        let entries: Vec<crate::worklog::Entry> = records::all(&self.conn, "work_log")?;
        if !crate::worklog::achievements::reached(&entries, now).iter().any(|r| r.id == m.id) {
            return Ok(false);
        }
        let tx = self.conn.transaction()?;
        write(&tx, "work_log_milestone", &m.id, Some(gone))?;
        tx.commit()?;
        Ok(true)
    }

    /// A milestone version kept aside by sync (this device's change lost to
    /// a newer one): it wins when it was reached earlier, and goes out again.
    pub fn keep_earliest_milestone(&mut self, kept: &RowData) -> Result<bool> {
        let m: crate::worklog::achievements::Milestone = serde_json::from_str(&kept.json)?;
        let Some(here) = read(&self.conn, "work_log_milestone", &m.id)? else { return Ok(false) };
        if !unlocked_first(&kept.json, &here.json)? {
            return Ok(false);
        }
        let tx = self.conn.transaction()?;
        write(&tx, "work_log_milestone", &m.id, Some(kept))?;
        tx.commit()?;
        Ok(true)
    }

    /// A record as the "Changes replaced on another device" list names it:
    /// its kind and its title or reference, in plain words. Lookups (a
    /// count's job, a slot's list) use what is here now; anything missing or
    /// unreadable gives a plain fallback, never an error.
    pub fn describe_synced(&self, entity: &str, id: &str, json: &str, tz: &TimeZone) -> Described {
        let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
        let text = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let task_title = |task_id: &str| self.task(task_id).map(|t| t.title).unwrap_or_default();
        let list_name = |list_id: &str| self.waitlist(list_id).map(|l| l.name).unwrap_or_default();
        let at = |k: &str| {
            v.get(k)
                .and_then(|x| x.as_str())
                .and_then(|s| s.parse::<Timestamp>().ok())
                .map(|t| t.to_zoned(tz.clone()).strftime("%a %-d %b %Y, %H:%M").to_string())
                .unwrap_or_default()
        };
        let (kind, title) = match entity {
            "task" => ("Job", text("title")),
            "waitlist" => ("Waiting list", text("name")),
            "count" => {
                let delta = v.get("delta").and_then(|d| d.as_i64()).unwrap_or(0);
                ("Count", format!("{delta:+} on {}", task_title(&text("taskId"))))
            }
            "figures" => ("Waiting-list figures", format!("{} from {}", list_name(&text("listId")), text("start"))),
            "template" => ("Template", text("name")),
            "clinic_entry" => ("Waiting reference", text("reference")),
            "clinic_slot" => ("Cancelled slot", format!("{} · {}", list_name(&text("listId")), at("start"))),
            "focus" => ("Focus session", text("title")),
            "priority_feedback" => ("Priority choice", task_title(id)),
            "priority_config" => {
                let labels: Vec<&str> = v
                    .get("levels")
                    .and_then(|l| l.as_array())
                    .map(|l| l.iter().filter_map(|p| p.get("label").and_then(|x| x.as_str())).collect())
                    .unwrap_or_default();
                ("Priority levels", labels.join(", "))
            }
            "calendar_import" => ("Calendar item", task_title(&text("taskId"))),
            "work_log" => ("Work log entry", text("text")),
            "work_log_learning" => ("Work log wording", id.to_string()),
            "work_log_dismissed" => ("Dismissed suggestion", String::new()),
            "work_log_milestone" => ("Milestone", text("title")),
            "work_log_snoozed" => ("Snoozed reminder", String::new()),
            "work_log_story" => ("Story", text("title")),
            "reminder_ack" => ("Reminder", task_title(&text("taskId"))),
            "setting" => (
                "Setting",
                match id {
                    "reminders.settings" => "Reminder settings",
                    "work_log_pack" => "Appraisal pack bands",
                    "worklog.friday" => "Friday prompt",
                    "worklog.friday.taken" => "Friday prompt, last answered",
                    other => other,
                }
                .to_string(),
            ),
            _ => ("Record", String::new()),
        };
        let mut title: String = title.trim().trim_matches('·').trim().to_string();
        if title.chars().count() > 80 {
            title = title.chars().take(79).collect::<String>() + "…";
        }
        Described { kind: kind.to_string(), title }
    }

    /// The rows held back from another device, as (entity, id): edits here
    /// to any of them are refused with [`HELD_EDIT`] until this device
    /// updates and applies them. Replaces the whole list.
    pub fn set_held(&mut self, held: &[(String, String)]) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM sync_held", [])?;
        for (entity, id) in held {
            tx.execute("INSERT OR IGNORE INTO sync_held (entity, id) VALUES (?, ?)", params![entity, id])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// This device's id, which focus sessions carry.
    pub fn device_id(&self) -> Result<String> {
        Ok(self.conn.query_row("SELECT device FROM sync_state", [], |r| r.get(0))?)
    }

    /// Use the sync client's device id from now on (it is not in backups, so
    /// it stays with the device). This device's focus sessions move with it.
    pub fn set_device_id(&mut self, id: &str) -> Result<()> {
        if id.is_empty() || id.len() > 64 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(Error::Invalid("That is not a device id.".into()));
        }
        let tx = self.conn.transaction()?;
        let old: String = tx.query_row("SELECT device FROM sync_state", [], |r| r.get(0))?;
        if old != id {
            tx.execute("UPDATE sync_state SET device = ?", [id])?;
            tx.execute(
                "UPDATE focus_sessions SET json = json_set(json, '$.device', ?1) WHERE json_extract(json, '$.device') = ?2",
                params![id, old],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::clinic::{Entry as Ref, Slot};
    use crate::model::{Importance, Repeat};

    fn at(s: &str) -> Timestamp {
        s.parse().unwrap()
    }
    fn now() -> Timestamp {
        at("2026-11-04T09:00:00Z")
    }
    const UTC: TimeZone = TimeZone::UTC;

    fn synced() -> Store {
        let mut s = Store::memory().unwrap();
        assert!(!s.set_sync_enabled(true).unwrap(), "off until signed in");
        s
    }

    /// Everything queued, then taken off the queue.
    fn take(s: &mut Store) -> BTreeSet<(String, String)> {
        let q = s.drain_queue(10_000).unwrap();
        assert_eq!(s.clear_queued(&q).unwrap(), q.len());
        q.into_iter().map(|q| (q.entity, q.id)).collect()
    }

    fn set(rows: &[(&str, &str)]) -> BTreeSet<(String, String)> {
        rows.iter().map(|(e, i)| (e.to_string(), i.to_string())).collect()
    }

    fn milestones(s: &Store) -> BTreeSet<String> {
        s.work_log_achievements(&UTC, now()).unwrap().unlocked.into_iter().map(|m| m.id).collect()
    }

    /// Send everything `from` has queued to `to`, as the bridge will.
    fn send(from: &mut Store, to: &mut Store) {
        let q = from.drain_queue(10_000).unwrap();
        for c in &q {
            to.apply_remote(&c.entity, &c.id, c.row.as_ref()).unwrap();
        }
        from.clear_queued(&q).unwrap();
    }

    #[test]
    fn nothing_is_queued_until_sync_is_on_and_off_empties_the_queue() {
        let mut s = Store::memory().unwrap();
        assert!(!s.sync_enabled().unwrap());
        let t = Task::new("Order gloves", now());
        s.save(&t, now()).unwrap();
        s.set("reminders.settings", &crate::reminders::Settings::default()).unwrap();
        assert_eq!(s.queued().unwrap(), 0);
        s.set_sync_enabled(true).unwrap();
        s.save(&t, now()).unwrap();
        assert_eq!(take(&mut s), set(&[("task", &t.id)]));
        s.save(&t, now()).unwrap();
        assert!(s.set_sync_enabled(false).unwrap());
        assert_eq!(s.queued().unwrap(), 0);
    }

    #[test]
    fn every_write_path_queues_exactly_its_rows() {
        let mut s = synced();
        let tz = TimeZone::get("Europe/London").unwrap();

        let mut t = Task::new("Stock check", now());
        t.due = Some(at("2026-11-04T16:00:00Z"));
        t.repeat = Some(Repeat::Weekly { every: 1, days: vec![] });
        s.save(&t, now()).unwrap();
        assert_eq!(take(&mut s), set(&[("task", &t.id)]), "save");

        t.importance = Importance::High;
        s.save(&t, now()).unwrap();
        assert_eq!(take(&mut s), set(&[("task", &t.id), ("priority_feedback", &t.id)]), "priority change");

        let next = s.complete(&t.id, now(), &tz).unwrap().unwrap();
        assert_eq!(take(&mut s), set(&[("task", &t.id), ("task", &next.id)]), "complete and recur");

        s.undo().unwrap();
        assert_eq!(take(&mut s), set(&[("task", &t.id), ("task", &next.id)]), "undo");

        s.delete(&t.id, now()).unwrap();
        assert_eq!(take(&mut s), set(&[("task", &t.id)]), "trash");
        s.restore(&t.id, now()).unwrap();
        assert_eq!(take(&mut s), set(&[("task", &t.id)]), "restore");

        let template = s.create_template(&t.id, "Weekly stock", now()).unwrap();
        assert_eq!(take(&mut s), set(&[("template", &template.id)]), "template");

        // Counts, focus and purge.
        let mut tally = Task::new("Calls", now());
        tally.kind = crate::model::Kind::Tally { unit: "calls".into() };
        s.save(&tally, now()).unwrap();
        let c = s.add_count(&tally.id, 3, "", now()).unwrap();
        let focus = s.start_focus(&tally.id, now()).unwrap();
        assert_eq!(
            take(&mut s),
            set(&[("task", &tally.id), ("count", &c.uid), ("focus", &focus.id)]),
            "count and focus"
        );
        s.delete(&tally.id, now()).unwrap();
        take(&mut s);
        assert_eq!(s.purge(now() + SignedDuration::from_hours(24 * 31), 30).unwrap(), 1);
        assert_eq!(
            take(&mut s),
            set(&[("task", &tally.id), ("count", &c.uid), ("focus", &focus.id)]),
            "purge leaves tombstones"
        );
        assert!(s.drain_queue(10).unwrap().is_empty());

        // Lists, figures and a clinic outcome.
        let list = WaitList::new("Clinic A");
        s.save_waitlist(&list, now()).unwrap();
        let mut f = Figures::empty(&list.id, Span::Week, "2026-11-02".parse().unwrap(), 4);
        f.total = Some(12);
        s.save_figures(&f, now()).unwrap();
        let fid: String = s.conn.query_row("SELECT uid FROM figures", [], |r| r.get(0)).unwrap();
        assert_eq!(take(&mut s), set(&[("waitlist", &list.id), ("figures", &fid)]), "list and figures");
        let e = s
            .save_clinic_entry(Ref::new(list.id.clone(), "REF-A17".into(), "2026-11-05".parse().unwrap(), now()), now())
            .unwrap();
        let slot = s
            .save_clinic_slot(Slot::new(list.id.clone(), now() + SignedDuration::from_hours(2), now()), now())
            .unwrap();
        take(&mut s);
        s.close_clinic_slot(&slot.id, slot.revision, Some(&e.id), now(), &UTC).unwrap();
        assert_eq!(take(&mut s), set(&[("clinic_slot", &slot.id), ("clinic_entry", &e.id)]), "clinic outcome");

        // Work log: a milestone unlocked by an entry goes with it.
        let entry = s.log_done("Filled 14 of 16 ENT cancellation slots", &UTC, now()).unwrap();
        let unlocked = milestones(&s);
        assert!(!unlocked.is_empty(), "the first entry reaches a milestone");
        let mut want = set(&[("work_log", &entry.id)]);
        want.extend(unlocked.iter().map(|m| ("work_log_milestone".to_string(), m.clone())));
        assert_eq!(take(&mut s), want, "log and milestone");
        let edited = s.edit_work_log_text(&entry.id, entry.revision, "Filled 15 of 16 ENT slots", &UTC, now()).unwrap();
        let mut want = set(&[("work_log", &entry.id)]);
        want.extend(milestones(&s).difference(&unlocked).map(|m| ("work_log_milestone".to_string(), m.clone())));
        assert_eq!(take(&mut s), want, "work-log edit");
        s.archive_work_log(&entry.id, edited.revision, true, now()).unwrap();
        assert_eq!(take(&mut s), set(&[("work_log", &entry.id)]), "archive");

        // Settings: only the shared ones.
        s.set("reminders.settings", &crate::reminders::Settings::default()).unwrap();
        s.set(crate::worklog::review::KEY, &crate::worklog::review::Bands::default()).unwrap();
        s.set(crate::worklog::friday::KEY, &crate::worklog::friday::Friday::default()).unwrap();
        s.set(crate::worklog::friday::TAKEN_KEY, &now()).unwrap();
        let want = set(&[
            ("setting", "reminders.settings"),
            ("setting", "work_log_pack"),
            ("setting", "worklog.friday"),
            ("setting", "worklog.friday.taken"),
        ]);
        assert_eq!(take(&mut s), want, "shared settings");
        for key in [
            "ai_help",
            "ai_help.sent",
            "theme",
            "autostart.asked",
            "window",
            "tray",
            "setup.done",
            "recovery.saved",
            "updates.mode",
            "update.previous",
            "maintenance.day",
            "reminders.lastTick",
            "reminders.scheduled",
            crate::reminders::DEVICE_KEY,
        ] {
            s.set(key, &true).unwrap();
        }
        s.set_ai_settings(crate::ai::Settings::default()).unwrap();
        s.clear_ai_sent().unwrap();
        assert!(take(&mut s).is_empty(), "device-only settings never queue");
    }

    #[test]
    fn applying_queues_nothing_and_rows_converge() {
        let (mut a, mut b) = (synced(), synced());
        let mut t = Task::new("Book interpreter", now());
        a.save(&t, now()).unwrap();
        let mut tally = Task::new("Calls", now());
        tally.kind = crate::model::Kind::Tally { unit: "calls".into() };
        a.save(&tally, now()).unwrap();
        a.add_count(&tally.id, 4, "", now()).unwrap();
        let list = WaitList::new("Clinic A");
        a.save_waitlist(&list, now()).unwrap();
        let mut f = Figures::empty(&list.id, Span::Week, "2026-11-02".parse().unwrap(), 4);
        f.total = Some(30);
        a.save_figures(&f, now()).unwrap();
        a.log_done("Booked 6 patients into clinic", &UTC, now()).unwrap();
        a.set("reminders.settings", &crate::reminders::Settings { weekends: true, ..Default::default() }).unwrap();
        send(&mut a, &mut b);
        assert_eq!(b.queued().unwrap(), 0, "applied rows are not queued again");
        assert_eq!(b.tasks().unwrap(), a.tasks().unwrap());
        assert_eq!(b.counts_of(&tally.id).unwrap()[0].uid, a.counts_of(&tally.id).unwrap()[0].uid);
        assert_eq!(b.figures(Span::Week, f.start, f.start).unwrap(), vec![f.clone()]);
        assert_eq!(b.work_log().unwrap(), a.work_log().unwrap());
        assert_eq!(b.work_log_achievements(&UTC, now()).unwrap(), a.work_log_achievements(&UTC, now()).unwrap());
        assert!(b.get::<crate::reminders::Settings>("reminders.settings").unwrap().unwrap().weekends);
        // Edits and trash go back the other way.
        t.title = "Book interpreter for Tuesday".into();
        b.save(&t, now()).unwrap();
        b.delete(&tally.id, now()).unwrap();
        send(&mut b, &mut a);
        assert_eq!(a.task(&t.id).unwrap().title, t.title);
        assert_eq!(a.trash().unwrap()[0].task.id, tally.id);
        assert_eq!(a.queued().unwrap(), 0);
        // A later save of the same period wins on every device.
        f.total = Some(31);
        b.save_figures(&f, at("2026-11-04T10:00:00Z")).unwrap();
        send(&mut b, &mut a);
        assert_eq!(a.figures(Span::Week, f.start, f.start).unwrap(), vec![f]);
    }

    #[test]
    fn rows_apply_in_any_order() {
        let mut s = synced();
        // A session job for a list and a custom priority not here yet.
        let mut job = crate::work::new_task(crate::work::WorkflowKind::Session, Some("list-1".into()), now());
        job.title = "Clinic session".into();
        job.priority_level = Some("custom-urgent".into());
        let row = RowData { json: serde_json::to_string(&job).unwrap(), updated: now().as_second(), trashed: None };
        s.apply_remote("task", &job.id, Some(&row)).unwrap();
        assert_eq!(s.task(&job.id).unwrap().title, "Clinic session");
        // A count before its job, a slot before its list.
        let count = SyncedCount { task_id: "not-here-yet".into(), at: now(), delta: 2, note: String::new() };
        let uid = uuid::Uuid::now_v7().to_string();
        let row = RowData { json: serde_json::to_string(&count).unwrap(), updated: now().as_second(), trashed: None };
        s.apply_remote("count", &uid, Some(&row)).unwrap();
        s.apply_remote("count", &uid, Some(&row)).unwrap();
        assert_eq!(s.counts_of("not-here-yet").unwrap().len(), 1, "applying twice is harmless");
        let slot = Slot::new("missing-list".into(), now(), now());
        let row = RowData { json: serde_json::to_string(&slot).unwrap(), updated: now().as_second(), trashed: None };
        s.apply_remote("clinic_slot", &slot.id, Some(&row)).unwrap();
        // A deletion of a row never seen.
        s.apply_remote("work_log", "never-seen", None).unwrap();
        assert_eq!(s.queued().unwrap(), 0);
    }

    #[test]
    fn unreadable_records_and_device_settings_are_refused() {
        let mut s = synced();
        let bad = RowData { json: r#"{"id":"x","title":5}"#.into(), updated: 0, trashed: None };
        assert!(matches!(s.apply_remote("task", "x", Some(&bad)), Err(Error::Json(_))));
        let theme = RowData { json: r#""dark""#.into(), updated: 0, trashed: None };
        assert!(matches!(s.apply_remote("setting", "theme", Some(&theme)), Err(Error::Invalid(_))));
        assert!(matches!(s.apply_remote("setting", "ai_help", None), Err(Error::Invalid(_))));
        assert!(matches!(s.apply_remote("history", "1", None), Err(Error::Invalid(_))));
        assert!(s.tasks().unwrap().is_empty());
        assert!(s.get::<String>("theme").unwrap().is_none());
    }

    #[test]
    fn search_stays_in_step_with_remote_entries() {
        let (mut a, mut b) = (synced(), synced());
        let e = a.log_done("Validated 40 RTT pathways", &UTC, now()).unwrap();
        send(&mut a, &mut b);
        let filter = crate::worklog::totals::Filter { text: "pathway".into(), ..Default::default() };
        assert_eq!(b.search_work_log(&filter).unwrap().len(), 1);
        a.edit_work_log_text(&e.id, e.revision, "Validated 40 referral letters", &UTC, now()).unwrap();
        send(&mut a, &mut b);
        assert!(b.search_work_log(&filter).unwrap().is_empty());
        let letters = crate::worklog::totals::Filter { text: "letter".into(), ..Default::default() };
        assert_eq!(b.search_work_log(&letters).unwrap().len(), 1);
        b.apply_remote("work_log", &e.id, None).unwrap();
        assert!(b.search_work_log(&letters).unwrap().is_empty());
        let fts: i64 = b.conn.query_row("SELECT count(*) FROM work_log_fts", [], |r| r.get(0)).unwrap();
        assert_eq!(fts, 0);
    }

    #[test]
    fn undo_skips_whole_steps_changed_on_another_device() {
        let mut s = synced();
        let tz = TimeZone::get("Europe/London").unwrap();
        let other = Task::new("Order gloves", now());
        s.save(&other, now()).unwrap();
        let mut t = Task::new("Stock check", now());
        t.due = Some(at("2026-11-04T16:00:00Z"));
        t.repeat = Some(Repeat::Weekly { every: 1, days: vec![] });
        s.save(&t, now()).unwrap();
        let next = s.complete(&t.id, now(), &tz).unwrap().unwrap();
        // Another device edits only the next copy.
        let mut theirs = next.clone();
        theirs.notes = "Back store".into();
        let row = RowData { json: serde_json::to_string(&theirs).unwrap(), updated: now().as_second(), trashed: None };
        s.apply_remote("task", &next.id, Some(&row)).unwrap();
        // The finish touched the next copy: the whole step goes, so the
        // original stays done and the remote edit stays.
        assert!(matches!(s.undo(), Err(Error::Invalid(m)) if m == UNDO_BLOCKED));
        assert!(s.task(&t.id).unwrap().is_done());
        assert_eq!(s.task(&next.id).unwrap().notes, "Back store");
        // Creating the original did not touch the next copy: it still undoes.
        assert_eq!(s.undo().unwrap().unwrap().label, "edit “Stock check”");
        assert!(s.task(&t.id).is_err());
        assert_eq!(s.undo().unwrap().unwrap().label, "edit “Order gloves”");
        assert!(s.undo().unwrap().is_none());
        // A later local change is undoable as usual.
        s.save(&Task { title: "Back store check".into(), ..theirs.clone() }, now()).unwrap();
        s.undo().unwrap();
        assert_eq!(s.task(&next.id).unwrap().title, theirs.title);
    }

    #[test]
    fn a_milestone_keeps_the_earliest_day_it_was_reached() {
        let (mut a, mut b) = (synced(), synced());
        a.log_done("Filled 14 of 16 ENT cancellation slots", &UTC, now()).unwrap();
        let later = now() + SignedDuration::from_hours(48);
        b.log_done("Filled 3 of 4 ENT cancellation slots", &UTC, later).unwrap();
        let first = |s: &Store| -> Vec<(String, Timestamp)> {
            s.work_log_achievements(&UTC, later).unwrap().unlocked.into_iter().map(|m| (m.id, m.unlocked_at)).collect()
        };
        let mine = first(&a);
        assert!(!mine.is_empty());
        assert!(first(&b).iter().all(|(_, at)| *at == later));
        take(&mut a);
        // b's later copy arrives at a: a keeps its own and sends it again.
        let shared: Vec<String> =
            first(&b).into_iter().map(|(id, _)| id).filter(|id| mine.iter().any(|(m, _)| m == id)).collect();
        assert!(!shared.is_empty());
        for id in &shared {
            let row = b.synced_row("work_log_milestone", id).unwrap();
            a.apply_remote("work_log_milestone", id, row.as_ref()).unwrap();
        }
        assert_eq!(first(&a).into_iter().filter(|(id, _)| shared.contains(id)).count(), shared.len());
        assert!(first(&a).iter().all(|(_, at)| *at == now()), "never moved later");
        let again = take(&mut a);
        assert!(shared.iter().all(|id| again.contains(&("work_log_milestone".to_string(), id.clone()))));
        // a's earlier copy reaches b: b takes it.
        for id in &shared {
            let row = a.synced_row("work_log_milestone", id).unwrap();
            b.apply_remote("work_log_milestone", id, row.as_ref()).unwrap();
            assert_eq!(b.synced_row("work_log_milestone", id).unwrap(), row);
        }
        // A kept-aside earlier copy wins too, never a later one.
        let id = &shared[0];
        let early = a.synced_row("work_log_milestone", id).unwrap().unwrap();
        let mut c = synced();
        c.log_done("Filled 2 of 2 ENT cancellation slots", &UTC, later).unwrap();
        let late = c.synced_row("work_log_milestone", id).unwrap().unwrap();
        assert!(!c.keep_earliest_milestone(&late).unwrap());
        assert!(c.keep_earliest_milestone(&early).unwrap());
        assert_eq!(c.synced_row("work_log_milestone", id).unwrap().unwrap(), early);
        assert!(!c.keep_earliest_milestone(&late).unwrap());
    }

    #[test]
    fn a_milestone_the_log_still_reaches_is_never_taken_away() {
        let mut s = synced();
        s.log_done("Filled 14 of 16 ENT cancellation slots", &UTC, now()).unwrap();
        let ids = milestones(&s);
        let id = ids.iter().next().unwrap().clone();
        let row = s.synced_row("work_log_milestone", &id).unwrap().unwrap();
        take(&mut s);
        // Another device undid its own entry and sent the milestone's tombstone.
        s.apply_remote("work_log_milestone", &id, None).unwrap();
        assert!(!milestones(&s).contains(&id));
        assert!(s.keep_reached_milestone(&row, now()).unwrap());
        assert!(milestones(&s).contains(&id));
        assert_eq!(take(&mut s), set(&[("work_log_milestone", &id)]), "sent again");
        assert!(!s.keep_reached_milestone(&row, now()).unwrap(), "already here");
        // Once the log no longer reaches it, the tombstone stands.
        let entry = s.work_log().unwrap().remove(0);
        s.apply_remote("work_log", &entry.id, None).unwrap();
        s.apply_remote("work_log_milestone", &id, None).unwrap();
        assert!(!s.keep_reached_milestone(&row, now()).unwrap());
        assert!(!milestones(&s).contains(&id));
    }

    #[test]
    fn a_replaced_change_comes_back_as_one_undo_step_and_queues() {
        let mut s = synced();
        let t = Task::new("Order gloves", now());
        s.save(&t, now()).unwrap();
        let mine = s.synced_row("task", &t.id).unwrap().unwrap();
        // Another device's newer edit replaced it.
        let theirs = Task { title: "Order gloves, size M".into(), ..t.clone() };
        let row = RowData { json: serde_json::to_string(&theirs).unwrap(), updated: now().as_second(), trashed: None };
        s.apply_remote("task", &t.id, Some(&row)).unwrap();
        take(&mut s);
        assert!(s.restore_replaced("task", &t.id, Some(&mine), now()).unwrap(), "undoable");
        assert_eq!(s.task(&t.id).unwrap().title, "Order gloves");
        assert_eq!(take(&mut s), set(&[("task", &t.id)]));
        assert_eq!(s.undo().unwrap().unwrap().label, "restore a replaced change");
        assert_eq!(s.task(&t.id).unwrap().title, theirs.title);
        // A deletion comes back as one too; settings are not undoable but queue.
        s.restore_replaced("task", &t.id, None, now()).unwrap();
        assert!(s.task(&t.id).is_err());
        s.undo().unwrap();
        assert_eq!(s.task(&t.id).unwrap().title, theirs.title);
        take(&mut s);
        let settings = RowData { json: r#"{"weekends":true}"#.into(), updated: 0, trashed: None };
        assert!(!s.restore_replaced("setting", "reminders.settings", Some(&settings), now()).unwrap());
        assert_eq!(take(&mut s), set(&[("setting", "reminders.settings")]));
        let bad = RowData { json: r#"{"id":5}"#.into(), updated: 0, trashed: None };
        assert!(s.restore_replaced("task", &t.id, Some(&bad), now()).is_err());
    }

    #[test]
    fn rows_held_from_a_newer_sachiva_cannot_be_edited_here() {
        let mut s = synced();
        let mut t = Task::new("Order gloves", now());
        s.save(&t, now()).unwrap();
        let other = Task::new("Scan letters", now());
        s.save(&other, now()).unwrap();
        s.set("reminders.settings", &crate::reminders::Settings::default()).unwrap();
        take(&mut s);
        s.set_held(&[("task".into(), t.id.clone()), ("setting".into(), "reminders.settings".into())]).unwrap();
        t.title = "Order gloves, size M".into();
        let held = |r: Result<()>| matches!(r, Err(Error::Invalid(m)) if m == HELD_EDIT);
        assert!(held(s.save(&t, now())));
        assert!(held(s.delete(&t.id, now())));
        assert!(held(
            s.set("reminders.settings", &crate::reminders::Settings { weekends: true, ..Default::default() })
        ));
        assert!(held(s.restore_replaced("task", &t.id, None, now()).map(drop)));
        assert_eq!(s.task(&t.id).unwrap().title, "Order gloves");
        assert_eq!(s.queued().unwrap(), 0, "nothing goes out");
        // Other rows are untouched; a held job in the trash is not purged.
        s.save(&Task { title: "Scan and file letters".into(), ..other.clone() }, now()).unwrap();
        s.set_held(&[]).unwrap();
        s.delete(&t.id, now()).unwrap();
        s.set_held(&[("task".into(), t.id.clone())]).unwrap();
        assert_eq!(s.purge(now() + SignedDuration::from_hours(24 * 31), 30).unwrap(), 0);
        // Once this device reads it, the newer version applies and edits work.
        let newer = Task { title: "From a newer Sachiva".into(), ..t.clone() };
        let row = RowData { json: serde_json::to_string(&newer).unwrap(), updated: now().as_second(), trashed: None };
        s.apply_remote("task", &t.id, Some(&row)).unwrap();
        s.set_held(&[]).unwrap();
        s.save(&Task { title: "Edited here".into(), ..newer }, now()).unwrap();
        assert_eq!(s.task(&t.id).unwrap().title, "Edited here");
    }

    #[test]
    fn replaced_records_are_named_in_plain_words() {
        let mut s = synced();
        let mut tally = Task::new("Calls", now());
        tally.kind = crate::model::Kind::Tally { unit: "calls".into() };
        s.save(&tally, now()).unwrap();
        let list = WaitList::new("Clinic A");
        s.save_waitlist(&list, now()).unwrap();
        let d = |e: &str, id: &str, json: String| {
            let d = s.describe_synced(e, id, &json, &UTC);
            (d.kind, d.title)
        };
        let t = Task::new("Order gloves", now());
        assert_eq!(d("task", &t.id, serde_json::to_string(&t).unwrap()), ("Job".into(), "Order gloves".into()));
        let count = SyncedCount { task_id: tally.id.clone(), at: now(), delta: -2, note: String::new() };
        assert_eq!(d("count", "u1", serde_json::to_string(&count).unwrap()), ("Count".into(), "-2 on Calls".into()));
        let slot = Slot::new(list.id.clone(), at("2026-11-05T10:30:00Z"), now());
        assert_eq!(
            d("clinic_slot", &slot.id, serde_json::to_string(&slot).unwrap()),
            ("Cancelled slot".into(), "Clinic A · Thu 5 Nov 2026, 10:30".into())
        );
        let e = Ref::new(list.id.clone(), "REF-A17".into(), "2026-11-05".parse().unwrap(), now());
        assert_eq!(d("clinic_entry", &e.id, serde_json::to_string(&e).unwrap()).1, "REF-A17");
        assert_eq!(d("setting", "reminders.settings", "{}".into()), ("Setting".into(), "Reminder settings".into()));
        assert_eq!(
            d("priority_config", "levels", serde_json::to_string(&crate::priority::PriorityConfig::default()).unwrap())
                .1,
            "Low, Normal, High, Very high, Extremely high"
        );
        // Unreadable or missing: a plain fallback, never an error.
        assert_eq!(d("task", "x", "not json".into()), ("Job".into(), String::new()));
        assert_eq!(d("clinic_slot", "x", "{}".into()), ("Cancelled slot".into(), String::new()));
        let long = Task::new("a".repeat(200), now());
        assert_eq!(d("task", &long.id, serde_json::to_string(&long).unwrap()).1.chars().count(), 80);
    }

    #[test]
    fn focus_runs_on_each_device_without_clashing() {
        let (mut a, mut b) = (synced(), synced());
        assert_ne!(a.device_id().unwrap(), b.device_id().unwrap());
        let t = Task::new("Prepare report", now());
        a.save(&t, now()).unwrap();
        send(&mut a, &mut b);
        let fa = a.start_focus(&t.id, now()).unwrap();
        let fb = b.start_focus(&t.id, now()).unwrap();
        assert_eq!(fa.device, a.device_id().unwrap());
        send(&mut a, &mut b);
        send(&mut b, &mut a);
        for s in [&a, &b] {
            assert_eq!(s.focus_sessions().unwrap().iter().filter(|f| f.ended_at.is_none()).count(), 2);
        }
        assert!(a.start_focus(&t.id, now()).is_err(), "still one per device");
        // Two running sessions of one device arriving out of order still apply.
        let mut again = fa.clone();
        again.id = uuid::Uuid::now_v7().to_string();
        let row = RowData { json: serde_json::to_string(&again).unwrap(), updated: now().as_second(), trashed: None };
        b.apply_remote("focus", &again.id, Some(&row)).unwrap();
        assert!(b.stop_focus(&fa.id, now()).is_err(), "only a's device stops a's session");
        b.stop_focus(&fb.id, now()).unwrap();
        // The device id can move to the sync client's, taking sessions along.
        let old = a.device_id().unwrap();
        a.set_device_id("0123456789abcdef0123456789abcdef").unwrap();
        assert_eq!(a.focus_sessions().unwrap().iter().find(|f| f.id == fa.id).unwrap().device, a.device_id().unwrap());
        assert_ne!(a.device_id().unwrap(), old);
        assert!(a.set_device_id("../x").is_err());
    }

    #[test]
    fn clearing_keeps_a_row_changed_after_it_was_read() {
        let mut s = synced();
        let mut t = Task::new("Scan letters", now());
        s.save(&t, now()).unwrap();
        let q = s.drain_queue(10).unwrap();
        t.title = "Scan and file letters".into();
        s.save(&t, now()).unwrap();
        assert_eq!(s.clear_queued(&q).unwrap(), 0);
        let again = s.drain_queue(10).unwrap();
        assert!(again[0].row.as_ref().unwrap().json.contains("Scan and file letters"));
        assert_eq!(s.clear_queued(&again).unwrap(), 1);
        assert_eq!(s.queued().unwrap(), 0);
    }

    #[test]
    fn enqueue_all_sends_everything_already_here() {
        let mut s = Store::memory().unwrap();
        let t = Task::new("Scan letters", now());
        s.save(&t, now()).unwrap();
        let gone = Task::new("Old note", now());
        s.save(&gone, now()).unwrap();
        s.delete(&gone.id, now()).unwrap();
        let mut tally = Task::new("Calls", now());
        tally.kind = crate::model::Kind::Tally { unit: "calls".into() };
        s.save(&tally, now()).unwrap();
        let c = s.add_count(&tally.id, 1, "", now()).unwrap();
        s.log_done("Typed 20 clinic letters", &UTC, now()).unwrap();
        s.set("reminders.settings", &crate::reminders::Settings::default()).unwrap();
        s.set("theme", &"dark").unwrap();
        assert_eq!(s.queued().unwrap(), 0);
        s.set_sync_enabled(true).unwrap();
        let n = s.enqueue_all().unwrap();
        let all = take(&mut s);
        assert_eq!(all.len(), n);
        for want in [
            ("task", t.id.as_str()),
            ("task", gone.id.as_str()),
            ("count", c.uid.as_str()),
            ("setting", "reminders.settings"),
        ] {
            assert!(all.contains(&(want.0.to_string(), want.1.to_string())), "{want:?}");
        }
        assert!(all.iter().any(|(e, _)| e == "work_log") && all.iter().any(|(e, _)| e == "work_log_milestone"));
        assert!(!all.iter().any(|(_, id)| id == "theme"));
        // The trashed job travels as trashed.
        let mut b = synced();
        let mut a = s;
        a.enqueue_all().unwrap();
        send(&mut a, &mut b);
        assert_eq!(b.trash().unwrap()[0].task.id, gone.id);
        assert_eq!(b.tasks().unwrap().len(), 2);
    }

    #[test]
    fn an_older_app_keeps_fields_from_a_newer_one() {
        let mut s = synced();
        let t = Task::new("Order gloves", now());
        let mut json = serde_json::to_value(&t).unwrap();
        json["sharedWith"] = serde_json::json!(["team"]);
        let row = RowData { json: json.to_string(), updated: now().as_second(), trashed: None };
        s.apply_remote("task", &t.id, Some(&row)).unwrap();
        let mut here = s.task(&t.id).unwrap();
        here.title = "Order gloves, size M".into();
        s.save(&here, now()).unwrap();
        let sent: serde_json::Value =
            serde_json::from_str(&s.drain_queue(1).unwrap()[0].row.as_ref().unwrap().json).unwrap();
        assert_eq!(sent["sharedWith"], serde_json::json!(["team"]));
        assert_eq!(sent["title"], "Order gloves, size M");
    }

    #[test]
    fn backups_carry_no_queue_and_restore_with_sync_off() {
        let dir = tempfile::tempdir().unwrap();
        let key = [4; 32];
        let mut s = Store::open(&dir.path().join("main.db"), &key).unwrap();
        s.set_sync_enabled(true).unwrap();
        s.save(&Task::new("Confirm clinic list", now()), now()).unwrap();
        assert_eq!(s.queued().unwrap(), 1);
        s.set_held(&[("task".into(), "t-held".into())]).unwrap();
        let backup = s.daily_backup(&dir.path().join("b"), &key, now(), 3).unwrap().unwrap();
        assert_eq!(s.queued().unwrap(), 1, "the live queue is untouched");
        let dest = dir.path().join("restored.db");
        restore_copy(&backup, Secret::Key(&key), &dest, &key).unwrap();
        let mut r = Store::open(&dest, &key).unwrap();
        assert_eq!(r.tasks().unwrap().len(), 1);
        assert!(!r.sync_enabled().unwrap());
        assert_eq!(r.queued().unwrap(), 0);
        let held: i64 = r.conn.query_row("SELECT count(*) FROM sync_held", [], |x| x.get(0)).unwrap();
        assert_eq!(held, 0, "held rows belong to this device's sync data");
        assert_eq!(r.device_id().unwrap(), s.device_id().unwrap(), "same device until the bridge says otherwise");
        r.save(&Task::new("After restore", now()), now()).unwrap();
        assert_eq!(r.queued().unwrap(), 0);
    }

    #[test]
    fn a_new_store_has_no_records_and_clearing_keeps_device_settings() {
        let mut s = Store::memory().unwrap();
        assert!(!s.has_synced_records().unwrap(), "a fresh device just syncs");
        s.set("theme", &"dark").unwrap();
        s.set("reminders.lastTick", &1).unwrap();
        assert!(!s.has_synced_records().unwrap(), "device-only settings are not records");
        s.set("reminders.settings", &crate::reminders::Settings::default()).unwrap();
        assert!(s.has_synced_records().unwrap(), "a shared setting is");
        s.set("reminders.settings", &crate::reminders::Settings::default()).unwrap();
        let t = Task::new("Order gloves", now());
        s.save(&t, now()).unwrap();
        s.delete(&t.id, now()).unwrap();
        let kept = Task::new("Scan letters", now());
        s.save(&kept, now()).unwrap();
        s.start_focus(&kept.id, now()).unwrap();
        s.log_done("Filled 3 of 4 ENT slots", &UTC, now()).unwrap();
        s.set_held(&[("task".into(), kept.id.clone())]).unwrap();
        s.set_sync_enabled(true).unwrap();
        s.save(&Task::new("Queued", now()), now()).unwrap();
        s.set_sync_enabled(false).unwrap();

        s.clear_synced_records().unwrap();
        assert!(!s.has_synced_records().unwrap());
        assert!(s.tasks().unwrap().is_empty() && s.trash().unwrap().is_empty());
        assert!(s.focus_sessions().unwrap().is_empty());
        assert!(s.work_log().unwrap().is_empty());
        let filter = crate::worklog::totals::Filter { text: "slots".into(), ..Default::default() };
        assert!(s.search_work_log(&filter).unwrap().is_empty(), "search follows");
        assert!(s.get::<crate::reminders::Settings>("reminders.settings").unwrap().is_none());
        assert_eq!(s.get::<String>("theme").unwrap().as_deref(), Some("dark"), "device settings stay");
        assert!(s.undo().unwrap().is_none(), "undo cannot bring them back");
        assert_eq!(s.queued().unwrap(), 0);
        // Nothing held any more: the account's version can be written.
        s.save(&kept, now()).unwrap();
    }

    #[test]
    fn a_focus_session_stops_only_on_its_own_device() {
        let mut s = Store::memory().unwrap();
        let t = Task::new("Prepare report", now());
        s.save(&t, now()).unwrap();
        // Running on another device: it does not block a start here.
        let theirs = focus::FocusSession {
            id: "f-other".into(),
            task_id: t.id.clone(),
            title: t.title.clone(),
            started_at: now(),
            ended_at: None,
            device: "0ther0device".into(),
            extra: Default::default(),
        };
        let row = RowData { json: serde_json::to_string(&theirs).unwrap(), updated: now().as_second(), trashed: None };
        s.apply_remote("focus", &theirs.id, Some(&row)).unwrap();
        let mine = s.start_focus(&t.id, now()).unwrap();
        assert_eq!(mine.device, s.device_id().unwrap());
        assert!(matches!(s.stop_focus("f-other", now()), Err(Error::Invalid(m)) if m == focus::ON_ANOTHER_DEVICE));
        s.stop_focus(&mine.id, now()).unwrap();
    }

    fn old_store(version: usize) -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        for (i, step) in MIGRATIONS.iter().take(version).enumerate() {
            conn.execute_batch(step).unwrap();
            conn.pragma_update(None, "user_version", i as i64 + 1).unwrap();
        }
        conn
    }

    #[test]
    fn migration_from_eleven_gives_ids_and_moves_focus_to_this_device() {
        let make = || {
            let conn = old_store(11);
            let t = Task::new("Calls", now());
            conn.execute(
                "INSERT INTO tasks (id, json, updated_at) VALUES (?, ?, ?)",
                params![t.id, serde_json::to_string(&t).unwrap(), now().as_second()],
            )
            .unwrap();
            for (delta, note) in [(3, ""), (3, ""), (-1, "miscounted")] {
                conn.execute(
                    "INSERT INTO counts (task_id, at, delta, note) VALUES ('t1', ?, ?, ?)",
                    params![now().as_second(), delta, note],
                )
                .unwrap();
            }
            let f = Figures::empty("l1", Span::Day, "2026-11-04".parse().unwrap(), 2);
            for _ in 0..2 {
                conn.execute(
                    "INSERT INTO figures (list_id, span, start, json, saved_at) VALUES ('l1', 'day', '2026-11-04', ?, ?)",
                    params![serde_json::to_string(&f).unwrap(), now().as_second()],
                )
                .unwrap();
            }
            let focus =
                serde_json::json!({"id": "f1", "taskId": t.id, "title": "Calls", "startedAt": now(), "endedAt": null});
            conn.execute(
                "INSERT INTO focus_sessions (id, json, updated_at) VALUES ('f1', ?, ?)",
                params![focus.to_string(), now().as_second()],
            )
            .unwrap();
            conn.execute("INSERT INTO kv (key, json) VALUES ('reminders.settings', '{}')", []).unwrap();
            Store::init(conn).unwrap()
        };
        let (s, copy) = (make(), make());
        assert_eq!(s.schema_version().unwrap(), MIGRATIONS.len() as i64);
        let uids = |s: &Store| -> Vec<String> {
            let mut st = s.conn.prepare("SELECT uid FROM counts UNION ALL SELECT uid FROM figures").unwrap();
            st.query_map([], |r| r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap()
        };
        let mine = uids(&s);
        assert_eq!(mine.len(), 5);
        assert_eq!(mine.iter().collect::<BTreeSet<_>>().len(), 5, "unique, even for equal rows");
        assert!(mine.iter().all(|u| uuid::Uuid::parse_str(u).is_ok()));
        assert_eq!(uids(&copy), mine, "two copies of one database agree");
        assert_eq!(s.counts_of("t1").unwrap().iter().map(|c| c.delta).sum::<i64>(), 5);
        let focus = s.focus_sessions().unwrap();
        assert_eq!(focus[0].device, s.device_id().unwrap());
        assert!(!s.sync_enabled().unwrap());
        assert_eq!(s.queued().unwrap(), 0);
        let gone: bool = s
            .conn
            .query_row("SELECT NOT EXISTS(SELECT 1 FROM sqlite_master WHERE name = 'focus_one_active')", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(gone);
        // A count without an id is refused.
        assert!(s.conn.execute("INSERT INTO counts (task_id, at, delta) VALUES ('t1', 0, 1)", []).is_err());
    }

    #[test]
    fn migration_from_two_keeps_counts_figures_and_undo() {
        let conn = old_store(2);
        let mut t = Task::new("Calls", now());
        t.kind = crate::model::Kind::Tally { unit: "calls".into() };
        conn.execute(
            "INSERT INTO tasks (id, json, updated_at) VALUES (?, ?, ?)",
            params![t.id, serde_json::to_string(&t).unwrap(), now().as_second()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO history (group_id, task_id, label, at) VALUES (1, ?, 'create old task', ?)",
            params![t.id, now().as_second()],
        )
        .unwrap();
        conn.execute("INSERT INTO counts (task_id, at, delta) VALUES (?, ?, 7)", params![t.id, now().as_second()])
            .unwrap();
        let mut s = Store::init(conn).unwrap();
        assert_eq!(s.schema_version().unwrap(), MIGRATIONS.len() as i64);
        let old = s.counts_of(&t.id).unwrap();
        assert_eq!(old.len(), 1);
        assert!(!old[0].uid.is_empty());
        s.set_sync_enabled(true).unwrap();
        let new = s.add_count(&t.id, 1, "", now()).unwrap();
        assert_ne!(new.uid, old[0].uid);
        assert_eq!(take(&mut s), set(&[("count", &new.uid)]));
        assert_eq!(s.undo().unwrap().unwrap().label, "create old task");
    }
}
