-- A sachiva.db made by Sachiva v0.5.0 (089db25, schema 7) with synthetic records,
-- decrypted and dumped. Made by core tests run at that commit; see upgrade_tests.rs.
PRAGMA foreign_keys=OFF;
BEGIN TRANSACTION;
CREATE TABLE tasks (
        id TEXT PRIMARY KEY,
        json TEXT NOT NULL,
        updated_at INTEGER NOT NULL,
        deleted_at INTEGER
    );
INSERT INTO tasks VALUES('01a23688-7a10-766c-a1ba-d644291dc270','{"id":"01a23688-7a10-766c-a1ba-d644291dc270","title":"Order gloves","kind":{"type":"generic"},"workflow":null,"activity":"","notes":"","due":null,"appointment":null,"effortMin":null,"importance":"normal","priorityLevel":null,"status":{"state":"open"},"pinned":false,"site":"","tags":[],"checklist":[],"repeat":null,"snoozedUntil":null,"createdAt":"2026-11-01T09:00:00Z","updatedAt":"2026-11-01T09:00:00Z"}',1793523600,NULL);
INSERT INTO tasks VALUES('01a23688-7a16-71f1-afdb-28569dfe069b','{"id":"01a23688-7a16-71f1-afdb-28569dfe069b","title":"Referral letters","kind":{"type":"tally","unit":"letters"},"workflow":null,"activity":"","notes":"","due":null,"appointment":null,"effortMin":null,"importance":"normal","priorityLevel":null,"status":{"state":"open"},"pinned":false,"site":"","tags":[],"checklist":[],"repeat":null,"snoozedUntil":null,"createdAt":"2026-11-01T09:00:00Z","updatedAt":"2026-11-01T09:00:00Z"}',1793523600,NULL);
INSERT INTO tasks VALUES('01a23688-7a27-7681-b7d3-323a1d1ac15b','{"id":"01a23688-7a27-7681-b7d3-323a1d1ac15b","title":"Book interpreter","kind":{"type":"generic"},"workflow":null,"activity":"","notes":"Ref PX-0001","due":null,"appointment":null,"effortMin":null,"importance":"normal","priorityLevel":null,"status":{"state":"open"},"pinned":false,"site":"","tags":[],"checklist":[],"repeat":null,"snoozedUntil":null,"createdAt":"2026-11-01T09:00:00Z","updatedAt":"2026-11-01T09:00:00Z"}',1793523600,NULL);
CREATE TABLE history (
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        group_id INTEGER NOT NULL,
        task_id TEXT NOT NULL,
        before_json TEXT,
        before_deleted_at INTEGER,
        label TEXT NOT NULL,
        at INTEGER NOT NULL
    , entity TEXT NOT NULL DEFAULT 'task', before_updated_at INTEGER);
INSERT INTO history VALUES(1,1,'01a23688-7a10-766c-a1ba-d644291dc270',NULL,NULL,'edit “Order gloves”',1793523600,'task',NULL);
INSERT INTO history VALUES(2,2,'01a23688-7a16-71f1-afdb-28569dfe069b',NULL,NULL,'edit “Referral letters”',1793523600,'task',NULL);
INSERT INTO history VALUES(3,3,'01a23688-7a27-7681-b7d3-323a1d1ac15b',NULL,NULL,'edit “Book interpreter”',1793523600,'task',NULL);
INSERT INTO history VALUES(4,4,'01a23688-7a33-71e3-b0c6-d199944f3ad8',NULL,NULL,'save waiting reference',1793523600,'clinic_entry',NULL);
INSERT INTO history VALUES(5,5,'01a23688-7a39-717b-87e8-3827ca69a6a9',NULL,NULL,'save cancelled slot',1793523600,'clinic_slot',NULL);
CREATE TABLE kv (key TEXT PRIMARY KEY, json TEXT NOT NULL);
INSERT INTO kv VALUES('reminders.settings','{"lead":15}');
INSERT INTO kv VALUES('theme','"dark"');
CREATE TABLE counts (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        task_id TEXT NOT NULL,
        at INTEGER NOT NULL,
        delta INTEGER NOT NULL,
        note TEXT NOT NULL DEFAULT ''
    );
INSERT INTO counts VALUES(1,'01a23688-7a16-71f1-afdb-28569dfe069b',1793523600,3,'');
INSERT INTO counts VALUES(2,'01a23688-7a16-71f1-afdb-28569dfe069b',1793523600,2,'');
CREATE TABLE waitlists (id TEXT PRIMARY KEY, json TEXT NOT NULL, updated_at INTEGER NOT NULL);
INSERT INTO waitlists VALUES('01a23688-7a2d-7460-b951-0a04c53c8f6c','{"id":"01a23688-7a2d-7460-b951-0a04c53c8f6c","name":"Clinic A","site":"","clinic":"","provider":"","bands":[9,18,52],"targetWeeks":null,"archived":false}',1793523600);
CREATE TABLE figures (
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        list_id TEXT NOT NULL,
        span TEXT NOT NULL,
        start TEXT NOT NULL,
        json TEXT NOT NULL,
        saved_at INTEGER NOT NULL
    );
CREATE TABLE clinic_entries (id TEXT PRIMARY KEY, json TEXT NOT NULL, updated_at INTEGER NOT NULL);
INSERT INTO clinic_entries VALUES('01a23688-7a33-71e3-b0c6-d199944f3ad8','{"id":"01a23688-7a33-71e3-b0c6-d199944f3ad8","listId":"01a23688-7a2d-7460-b951-0a04c53c8f6c","reference":"PX-0002","target":"2026-12-15","appointmentType":"","minutes":30,"days":[],"earliest":null,"latest":null,"state":{"state":"waiting"},"revision":1,"createdAt":"2026-11-01T09:00:00Z","updatedAt":"2026-11-01T09:00:00Z"}',1793523600);
CREATE TABLE clinic_slots (id TEXT PRIMARY KEY, json TEXT NOT NULL, updated_at INTEGER NOT NULL);
INSERT INTO clinic_slots VALUES('01a23688-7a39-717b-87e8-3827ca69a6a9','{"id":"01a23688-7a39-717b-87e8-3827ca69a6a9","listId":"01a23688-7a2d-7460-b951-0a04c53c8f6c","start":"2026-12-10T10:00:00Z","minutes":30,"appointmentType":"","state":{"state":"open"},"contacts":[],"revision":1,"createdAt":"2026-11-01T09:00:00Z","updatedAt":"2026-11-01T09:00:00Z"}',1793523600);
CREATE TABLE task_templates (id TEXT PRIMARY KEY, json TEXT NOT NULL, updated_at INTEGER NOT NULL);
CREATE TABLE focus_sessions (id TEXT PRIMARY KEY, json TEXT NOT NULL, updated_at INTEGER NOT NULL);
CREATE TABLE priority_feedback (id TEXT PRIMARY KEY, json TEXT NOT NULL, updated_at INTEGER NOT NULL);
CREATE TABLE priority_config (id TEXT PRIMARY KEY, json TEXT NOT NULL, updated_at INTEGER NOT NULL);
CREATE TABLE calendar_imports (id TEXT PRIMARY KEY, json TEXT NOT NULL, updated_at INTEGER NOT NULL);
PRAGMA writable_schema=ON;
CREATE TABLE IF NOT EXISTS sqlite_sequence(name,seq);
DELETE FROM sqlite_sequence;
INSERT INTO sqlite_sequence VALUES('history',5);
INSERT INTO sqlite_sequence VALUES('counts',2);
CREATE INDEX tasks_deleted ON tasks(deleted_at);
CREATE INDEX counts_task_at ON counts(task_id, at);
CREATE INDEX counts_at ON counts(at);
CREATE INDEX figures_period ON figures(list_id, span, start, seq);
CREATE UNIQUE INDEX focus_one_active ON focus_sessions((1)) WHERE json_extract(json, '$.endedAt') IS NULL;
PRAGMA writable_schema=OFF;
COMMIT;
PRAGMA user_version = 7;
