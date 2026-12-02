//! Brahma sync: Settings > Sync signs in to a Brahma account (or joins it
//! from another device with a pairing link). Sachiva then keeps all its
//! records in step with the account's other devices ([`bridge`]), and the
//! shared table `bridge_work_log` up to date with the work-log message that
//! Udyoga and Vidya read. Nothing happens until the user signs in.
//!
//! The session and the sync data key live in the OS keyring, like the
//! database key. Where there is no keyring (Android, or a desktop without
//! one) they are kept in `sync.db`, encrypted with the database key, which
//! the keyring or the Android Keystore protects. The synced rows live in
//! `sync.db` too.
//!
//! The checker runs over the whole work-log message again before each write.
//!
//! A background worker ([`start`], timing in [`cadence`]) syncs a few
//! seconds after each change, on opening and coming back, when the window
//! is hidden, and every 15 minutes, backing off while the server cannot be
//! reached. Each device names itself in the account table `sachiva_device`
//! (the server's device list has ids only).

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Instant;

use brahma_sync::links::BrahmaLink;
use brahma_sync::{Account, SecretStore, SyncError, SyncStore, Tables};
use sachiva_core::jiff::Timestamp;
use sachiva_core::rusqlite::{Connection, OptionalExtension, params};
use sachiva_core::store::{Store, open_keyed};
use sachiva_core::worklog::share::{self, COLUMN_LOG, COLUMN_SOURCE, COLUMN_UPDATED, Message, ROW_ID, SOURCE, TABLE};
use sachiva_core::worklog::star::Located;
use serde::Serialize;
use serde_json::{Map, json};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_sachiva_device::DeviceExt;

use crate::{App, CommandResult, err};

pub mod bridge;
pub mod cadence;
pub mod pairing;

use bridge::{Bridge, Staged};
use cadence::{Cadence, Outcome, Run};

const SYNC_FILE: &str = "sync.db";
/// The app name Brahma sync files its secrets under: `sachiva.sync.dek`.
const APP: &str = "sachiva";
const LAST_SYNC: &str = "sachiva.lastSync";

/// Somewhere to keep a secret first: the OS keyring.
pub trait Keyring {
    /// `Err` when there is no keyring or it refused.
    fn get(&self, name: &str) -> Result<Option<String>, String>;
    fn set(&self, name: &str, value: &str) -> Result<(), String>;
    fn clear(&self, name: &str) -> Result<(), String>;
}

/// The keyring through the device plugin.
pub struct DeviceKeyring(AppHandle);

impl Keyring for DeviceKeyring {
    fn get(&self, name: &str) -> Result<Option<String>, String> {
        self.0.device().secret(name).map_err(err)
    }
    fn set(&self, name: &str, value: &str) -> Result<(), String> {
        self.0.device().set_secret(name, value).map_err(err)
    }
    fn clear(&self, name: &str) -> Result<(), String> {
        self.0.device().clear_secret(name).map_err(err)
    }
}

/// Sync's secrets: in the keyring when there is one, else in an encrypted
/// table of `sync.db`.
pub struct DeviceSecrets<K: Keyring> {
    keyring: K,
    db: Mutex<Connection>,
}

impl<K: Keyring> DeviceSecrets<K> {
    pub fn new(keyring: K, db: Connection) -> Result<Self, SyncError> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS sachiva_secrets (name TEXT PRIMARY KEY, value TEXT NOT NULL)")?;
        Ok(DeviceSecrets { keyring, db: Mutex::new(db) })
    }

    fn db(&self) -> Result<MutexGuard<'_, Connection>, SyncError> {
        self.db.lock().map_err(|_| SyncError::Message("The sync data is busy".into()))
    }

    fn forget_here(&self, name: &str) -> Result<(), SyncError> {
        self.db()?.execute("DELETE FROM sachiva_secrets WHERE name = ?", [name])?;
        Ok(())
    }
}

impl<K: Keyring> SecretStore for DeviceSecrets<K> {
    fn read(&self, name: &str) -> Result<Option<String>, SyncError> {
        if let Ok(Some(v)) = self.keyring.get(name) {
            return Ok(Some(v));
        }
        Ok(self.db()?.query_row("SELECT value FROM sachiva_secrets WHERE name = ?", [name], |r| r.get(0)).optional()?)
    }

    fn write(&self, name: &str, value: &str) -> Result<(), SyncError> {
        if self.keyring.set(name, value).is_ok() {
            return self.forget_here(name);
        }
        self.db()?.execute(
            "INSERT INTO sachiva_secrets (name, value) VALUES (?1, ?2) ON CONFLICT(name) DO UPDATE SET value = ?2",
            params![name, value],
        )?;
        Ok(())
    }

    fn delete(&self, name: &str) -> Result<(), SyncError> {
        let _ = self.keyring.clear(name);
        self.forget_here(name)
    }
}

/// The tables Sachiva keeps and writes: see [`bridge::tables`].
pub fn tables() -> Tables {
    bridge::tables()
}

/// "2026-11-30T09:00:00Z".
pub fn iso(t: Timestamp) -> String {
    t.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// Put the message in the row, once the checker passes over all of it
/// again. `Ok(Ok(false))` when the row already holds exactly this message,
/// `Ok(Err(findings))` when something was found: nothing is written.
pub fn stage(store: &mut SyncStore, msg: &Message, now: Timestamp) -> Result<Result<bool, Vec<Located>>, SyncError> {
    let log = match share::ready(msg) {
        Ok(log) => log,
        Err(found) => return Ok(Err(found)),
    };
    if store.get(TABLE, ROW_ID)?.is_some_and(|r| !r.deleted && r.text(COLUMN_LOG) == log) {
        return Ok(Ok(false));
    }
    let mut v = Map::new();
    v.insert(COLUMN_SOURCE.into(), json!(SOURCE));
    v.insert(COLUMN_LOG.into(), json!(log));
    v.insert(COLUMN_UPDATED.into(), json!(iso(now)));
    store.put(TABLE, ROW_ID, v)?;
    Ok(Ok(true))
}

/// What one sync did with the work-log row.
#[derive(Debug, PartialEq, Eq)]
pub enum Pushed {
    /// Not signed in: nothing was written or sent.
    NotSignedIn,
    /// The checker found something in the work-log message: the row was
    /// not written. Sachiva's own records still synced.
    Held(usize),
    /// The row already held this message and nothing was waiting: the
    /// server was not asked.
    Unchanged,
    /// Synced; `wrote` is false when the row was already up to date.
    Synced { wrote: bool },
    /// Sync is off here and this device already holds records: nothing is
    /// sent until the user picks Merge or Use the account's data
    /// ([`first_sync_with`]).
    NeedsChoice,
    /// The account asks for a newer Sachiva (this version): nothing was
    /// sent, and records that came in are held until this device updates.
    Outdated(String),
}

/// Runs between pulling and pushing, on the same connection: `false`
/// skips the push.
pub type Between<'a> = &'a mut dyn FnMut(&mut SyncStore) -> Result<bool, SyncError>;

/// Pull, ask `between`, then push (one sign-in for both).
pub fn pull_then_push<R: brahma_sync::Remote>(
    engine: &mut brahma_sync::SyncEngine<'_, R>,
    between: Between,
) -> Result<(), SyncError> {
    engine.pull()?;
    if between(engine.store)? {
        engine.push()?;
    }
    Ok(())
}

/// What one sync did.
#[derive(Debug, PartialEq, Eq)]
pub struct Cycle {
    pub pushed: Pushed,
    /// Whether the server was asked.
    pub synced: bool,
    /// Records from other devices written into the store.
    pub applied: usize,
    /// Records from other devices held back (made by a newer Sachiva).
    pub held: usize,
}

impl Cycle {
    fn not_signed_in() -> Cycle {
        Cycle { pushed: Pushed::NotSignedIn, synced: false, applied: 0, held: 0 }
    }
}

/// The store, as the sync cycle reaches it: a short lock each time, never
/// held while the server is asked.
pub trait Local {
    fn local<T>(&self, f: impl FnOnce(&mut Store) -> Result<T, SyncError>) -> Result<T, SyncError>;
}

impl Local for App {
    fn local<T>(&self, f: impl FnOnce(&mut Store) -> Result<T, SyncError>) -> Result<T, SyncError> {
        let mut inner = self.inner.lock().map_err(|e| SyncError::Message(e.to_string()))?;
        let store = inner
            .store
            .as_mut()
            .ok_or_else(|| SyncError::Message("Sachiva is locked: enter your recovery key first.".into()))?;
        f(store)
    }
}

fn store_err(e: sachiva_core::store::Error) -> SyncError {
    SyncError::Message(e.to_string())
}

/// Sync records and the work-log row, only when signed in. Without `force`
/// the server is asked only when there is something to send.
#[allow(clippy::too_many_arguments)]
pub fn push<S: SecretStore>(
    account: &mut Account<S>,
    local: &impl Local,
    bridge: &Bridge,
    store: &mut SyncStore,
    msg: &Message,
    now: Timestamp,
    force: bool,
) -> Result<Cycle, SyncError> {
    let signed_in = account.signed_in()?;
    push_with(signed_in, local, bridge, store, msg, now, force, |store, between| server_run(account, store, between))
}

/// Sync with the account's server.
fn server_run<S: SecretStore>(
    account: &mut Account<S>,
    store: &mut SyncStore,
    between: Between,
) -> Result<(), SyncError> {
    if let Some(mut engine) = account.engine(store)? {
        pull_then_push(&mut engine, between)?;
    }
    Ok(())
}

/// [`push`] with the sync step given: the server in the app, an in-memory
/// one in tests.
///
/// 1. The store queues with this device's sync id from now on.
/// 2. Queued records and the work-log row go into `sync.db`.
/// 3. The server is asked, if there is anything to send or `force`: pull,
///    then raise the account's minimum version if needed
///    ([`Bridge::claim`]), then push.
/// 4. Queued records leave the store's queue once the server holds them.
/// 5. Records other devices sent are written into the store, even when
///    step 3 failed part-way (each pulled batch is kept as it arrives). A
///    record edited here while the server was asked keeps that edit, and
///    the incoming version is listed as replaced ([`Bridge::keep_typed`]).
///
/// When the account asks for a newer Sachiva ([`Bridge::outdated`],
/// before or after the pull), nothing is staged or pushed: it only pulls,
/// and what comes in is held.
#[allow(clippy::too_many_arguments)]
pub fn push_with(
    signed_in: bool,
    local: &impl Local,
    bridge: &Bridge,
    store: &mut SyncStore,
    msg: &Message,
    now: Timestamp,
    force: bool,
    mut sync: impl FnMut(&mut SyncStore, Between) -> Result<(), SyncError>,
) -> Result<Cycle, SyncError> {
    if !signed_in {
        return Ok(Cycle::not_signed_in());
    }
    let outdated = bridge.outdated(store)?.is_some();
    // A device with no records just starts; one with records waits for
    // the user's choice.
    let staged: Option<Staged> = local.local(|s| {
        s.set_device_id(store.device_id()).map_err(store_err)?;
        if !s.sync_enabled().map_err(store_err)? {
            if s.has_synced_records().map_err(store_err)? {
                return Ok(None);
            }
            s.set_sync_enabled(true).map_err(store_err)?;
        }
        if outdated {
            return Ok(Some(Staged::default()));
        }
        bridge.stage(s, store).map(Some)
    })?;
    let Some(staged) = staged else {
        return Ok(Cycle { pushed: Pushed::NeedsChoice, synced: false, applied: 0, held: 0 });
    };
    let log = if outdated { Ok(false) } else { stage(store, msg, now)? };
    let wrote = *log.as_ref().unwrap_or(&false);
    let ask = force || (!outdated && (wrote || staged.wrote > 0 || store.pending()? > 0));
    let result = if ask {
        sync(store, &mut |st| {
            if bridge.outdated(st)?.is_some() {
                return Ok(false);
            }
            bridge.claim(st)?;
            Ok(true)
        })
    } else {
        Ok(())
    };
    if result.is_ok() {
        local.local(|s| Bridge::sent(s, store, &staged))?;
    }
    let applied = local.local(|s| {
        // An edit typed here while the server was asked wins over what came in.
        if bridge.outdated(store)?.is_none() {
            bridge.keep_typed(s, store, &staged)?;
        }
        bridge.apply(s, store)
    })?;
    result?;
    let pushed = match (bridge.outdated(store)?, log) {
        (Some(min), _) => Pushed::Outdated(min),
        (None, Err(found)) => Pushed::Held(found.len()),
        (None, Ok(_)) if !ask => Pushed::Unchanged,
        (None, Ok(wrote)) => Pushed::Synced { wrote },
    };
    Ok(Cycle { pushed, synced: ask, applied: applied.applied, held: applied.held })
}

/// The first sync on a device that already holds records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Start {
    /// Keep both: the account's records come in, and every record here
    /// goes out. Where both hold the same record, the account's copy is
    /// kept.
    Merge,
    /// Back up, clear the records here, and take the account's.
    UseAccount,
}

/// Answer the first-sync question, then sync as usual.
///
/// 1. Every Sachiva row `sync.db` already holds goes back in the inbox
///    (after a restore the cursors are past them), and the server is asked
///    for the rest. If that fails nothing here has changed: the question
///    stays. It stays too when the account asks for a newer Sachiva
///    ([`Pushed::Outdated`]): update first.
/// 2. Merge: the account's records are written here, then every record
///    here is queued; one already the same as the account's is not sent
///    again, and ids are unique, so nothing doubles.
///    Use the account's data: `backup` runs first (no backup, no change),
///    then the records here are cleared and the account's written.
/// 3. Sync is on from now, and one ordinary cycle sends what is queued.
#[allow(clippy::too_many_arguments)]
pub fn first_sync_with(
    start: Start,
    local: &impl Local,
    bridge: &Bridge,
    store: &mut SyncStore,
    msg: &Message,
    now: Timestamp,
    backup: impl FnOnce() -> Result<(), SyncError>,
    mut sync: impl FnMut(&mut SyncStore, Between) -> Result<(), SyncError>,
) -> Result<Cycle, SyncError> {
    local.local(|s| s.set_device_id(store.device_id()).map_err(store_err))?;
    bridge.queue_known()?;
    sync(store, &mut |_| Ok(false))?;
    if let Some(min) = bridge.outdated(store)? {
        return Ok(Cycle { pushed: Pushed::Outdated(min), synced: true, applied: 0, held: 0 });
    }
    if start == Start::UseAccount {
        backup()?;
    }
    let applied = local.local(|s| {
        if start == Start::UseAccount {
            s.clear_synced_records().map_err(store_err)?;
        }
        let applied = bridge.apply(s, store)?;
        s.set_sync_enabled(true).map_err(store_err)?;
        if start == Start::Merge {
            s.enqueue_all().map_err(store_err)?;
        }
        Ok(applied)
    })?;
    let mut cycle = push_with(true, local, bridge, store, msg, now, false, sync)?;
    cycle.applied += applied.applied;
    cycle.held += applied.held;
    Ok(cycle)
}

type DeviceAccount = Account<DeviceSecrets<DeviceKeyring>>;

#[derive(Default)]
pub struct Sync {
    inner: Mutex<SyncInner>,
}

#[derive(Default)]
struct SyncInner {
    account: Option<DeviceAccount>,
    /// Waiting for the other device to approve a join.
    joining: Option<pairing::Joining>,
    /// Add a device: the code this device shows, and its QR code.
    offer: Option<Shown>,
    /// Signed in, but the vault needs the recovery key once.
    needs_recovery: bool,
    last_error: Option<String>,
}

fn platform() -> &'static str {
    if cfg!(target_os = "android") {
        "android"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

/// Phones trust the bundled Mozilla roots, as the AI client does.
#[cfg(target_os = "android")]
fn client() -> Option<reqwest::blocking::Client> {
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
    reqwest::blocking::Client::builder()
        .tls_certs_only(
            webpki_root_certs::TLS_SERVER_ROOT_CERTS
                .iter()
                .filter_map(|c| reqwest::Certificate::from_der(c.as_ref()).ok()),
        )
        .timeout(std::time::Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()
}

/// Ask a server what it is (its health page), with the phone's roots on
/// Android.
fn connect(server: &str) -> Result<brahma_sync::WorkerApi, SyncError> {
    #[cfg(target_os = "android")]
    let c = client();
    #[cfg(not(target_os = "android"))]
    let c = None;
    brahma_sync::WorkerApi::connect(server, c)
}

/// "Android phone", "Linux computer", … for a device kind.
pub fn kind_words(kind: &str) -> &'static str {
    match kind {
        "android" => "Android phone",
        "windows" => "Windows computer",
        "macos" => "Mac",
        "linux" => "Linux computer",
        _ => "Device",
    }
}

/// The computer's own name, if it has one that reads well.
fn hostname() -> Option<String> {
    let raw = if cfg!(target_os = "windows") {
        std::env::var("COMPUTERNAME").ok()
    } else if cfg!(target_os = "android") {
        None
    } else {
        std::fs::read_to_string("/proc/sys/kernel/hostname")
            .or_else(|_| std::fs::read_to_string("/etc/hostname"))
            .ok()
            .or_else(|| std::env::var("HOSTNAME").ok())
    };
    raw.and_then(|h| bridge::clean_name(&h).ok()).filter(|h| h != "localhost")
}

/// Where this device's chosen name is kept (in `sachiva.db`, on this device
/// only: it survives signing out).
const NAME_KEY: &str = "device.name";

/// This device's name: the one the user chose, else the computer's name,
/// else "Android phone" / "Linux computer".
fn this_name(app: &AppHandle) -> String {
    app.state::<App>()
        .with(|s| s.get::<String>(NAME_KEY))
        .ok()
        .flatten()
        .or_else(hostname)
        .unwrap_or_else(|| kind_words(platform()).to_string())
}

/// What went wrong on the last try, for the status line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Problem {
    /// The server did not answer: most likely no network.
    Offline,
    /// The server, on a Tailscale address, did not answer.
    Tailscale,
    /// Something else (the message says what).
    Error,
}

/// Whether a server address is on a Tailscale network: a `*.ts.net` name
/// or an address in 100.64.0.0/10.
pub fn tailnet(server: &str) -> bool {
    let rest = server.split_once("://").map_or(server, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = host.split(':').next().unwrap_or("").trim_end_matches('.').to_ascii_lowercase();
    if host.ends_with(".ts.net") {
        return true;
    }
    match host.parse::<std::net::Ipv4Addr>() {
        Ok(ip) => ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]),
        Err(_) => false,
    }
}

/// Sort an error into a [`Problem`].
pub fn problem(error: &str, server: Option<&str>) -> Problem {
    if error.contains("Sync server unreachable") {
        if server.is_some_and(tailnet) { Problem::Tailscale } else { Problem::Offline }
    } else {
        Problem::Error
    }
}

/// The device key, once Sachiva is unlocked.
fn db_key(app: &AppHandle) -> CommandResult<[u8; 32]> {
    let state = app.state::<App>();
    let inner = state.inner.lock().map_err(err)?;
    inner.key.ok_or_else(|| "Sachiva is locked: enter your recovery key first.".into())
}

fn sync_db(app: &AppHandle) -> CommandResult<Connection> {
    let key = db_key(app)?;
    let conn = open_keyed(&app.state::<App>().dir.join(SYNC_FILE), &key).map_err(err)?;
    // The sync client and the bridge each have a connection.
    conn.busy_timeout(std::time::Duration::from_secs(5)).map_err(err)?;
    Ok(conn)
}

fn open_store(app: &AppHandle) -> CommandResult<SyncStore> {
    SyncStore::open(sync_db(app)?, tables()).map_err(err)
}

/// The bridge, on its own connection. Open the sync store first.
fn open_bridge(app: &AppHandle) -> CommandResult<Bridge> {
    Bridge::open(sync_db(app)?, env!("CARGO_PKG_VERSION")).map_err(err)
}

impl SyncInner {
    fn account(&mut self, app: &AppHandle) -> CommandResult<&mut DeviceAccount> {
        if self.account.is_none() {
            let secrets = DeviceSecrets::new(DeviceKeyring(app.clone()), sync_db(app)?).map_err(err)?;
            let account = Account::new(secrets, APP, platform());
            #[cfg(target_os = "android")]
            let account = match client() {
                Some(c) => account.with_client(c),
                None => account,
            };
            self.account = Some(account);
        }
        Ok(self.account.as_mut().expect("just made"))
    }
}

fn sync_state(app: &AppHandle) -> CommandResult<MutexGuard<'_, SyncInner>> {
    let st: &Sync = app.state::<Sync>().inner();
    st.inner.lock().map_err(err)
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncView {
    signed_in: bool,
    server: Option<String>,
    email: Option<String>,
    needs_recovery: bool,
    /// Shown while waiting for the other device to approve a join.
    join_code: Option<String>,
    last_sync: Option<String>,
    last_error: Option<String>,
    /// What kind of trouble `last_error` is.
    problem: Option<Problem>,
    /// Changes waiting to be sent.
    pending: i64,
    /// Records from other devices held back: made by a newer Sachiva.
    held: usize,
    /// The version the account asks for, when this Sachiva is older: it
    /// then sends nothing until updated.
    outdated: Option<String>,
    /// "Changes replaced on another device" waiting for Restore or Dismiss.
    replaced: usize,
    /// Booking clashes to settle.
    clashes: usize,
    /// Signed in, but this device holds records and sync waits for Merge or
    /// Use the account's data.
    needs_choice: bool,
    /// This device's name, as the others see it.
    device_name: String,
}

fn view(app: &AppHandle, s: &mut SyncInner) -> CommandResult<SyncView> {
    let store = open_store(app)?;
    let account = s.account(app)?;
    let session = account.session().ok().flatten();
    let signed_in = account.signed_in().unwrap_or(false);
    let state = app.state::<App>();
    let (queued, needs_choice) = state
        .with(|st| {
            let on = st.sync_enabled()?;
            Ok((st.queued()? as i64, !on && st.has_synced_records()?))
        })
        .unwrap_or((0, false));
    let server = session.as_ref().map(|x| x.server.clone());
    let bridge = open_bridge(app).ok();
    Ok(SyncView {
        signed_in,
        problem: s.last_error.as_deref().map(|e| problem(e, server.as_deref())),
        server,
        email: session.map(|x| x.email),
        needs_recovery: s.needs_recovery,
        join_code: s.joining.as_ref().map(|j| j.ticket.code.clone()),
        last_sync: store.local_setting(LAST_SYNC).ok().flatten(),
        last_error: s.last_error.clone(),
        // Staged changes stay in the store's queue until the server holds
        // them, so the larger count is the one still waiting.
        pending: queued.max(store.pending().unwrap_or(0)),
        held: bridge.as_ref().and_then(|b| b.held().ok()).map_or(0, |h| h.len()),
        outdated: bridge.as_ref().and_then(|b| b.outdated(&store).ok().flatten()),
        replaced: replaced_list(app).map(|r| r.len()).unwrap_or(0),
        clashes: state.with(|s| s.clinic_clashes()).map(|c| c.len()).unwrap_or(0),
        needs_choice: signed_in && needs_choice,
        device_name: this_name(app),
    })
}

/// Whether this device has sync data at all (Sync was opened once).
fn has_sync_data(app: &AppHandle) -> bool {
    app.state::<App>().dir.join(SYNC_FILE).exists()
}

/// Names the device that last wrote a record, for the clash card.
pub fn writers(app: &AppHandle) -> impl Fn(&str, &str) -> String + use<> {
    let store = if has_sync_data(app) { open_store(app).ok() } else { None };
    let names = store.as_ref().and_then(|s| bridge::device_names(s).ok()).unwrap_or_default();
    move |entity, id| {
        let by = store.as_ref().and_then(|s| Bridge::written_by(s, entity, id).ok().flatten());
        bridge::device_words(by.as_deref(), &names)
    }
}

/// After a local change that may settle a booking clash: tidy the kept
/// edits it makes moot.
pub fn reviewed(app: &AppHandle) {
    if !has_sync_data(app) {
        return;
    }
    let _ = (|| -> CommandResult<()> {
        let store = open_store(app)?;
        let bridge = open_bridge(app)?;
        app.state::<App>().local(|s| bridge.review(s, &store)).map_err(err)
    })();
}

/// Sync now, in the background: after a clinic outcome, so another device
/// offering the same slot hears of it at once.
pub fn soon(app: &AppHandle) {
    poke(app);
    flush(app);
}

fn replaced_list(app: &AppHandle) -> CommandResult<Vec<bridge::Replaced>> {
    if !has_sync_data(app) {
        return Ok(vec![]);
    }
    let store = open_store(app)?;
    let bridge = open_bridge(app)?;
    let state = app.state::<App>();
    state.local(|s| bridge.replaced(s, &store, &state.tz)).map_err(err)
}

async fn blocking<T: Send + 'static>(
    app: AppHandle,
    f: impl FnOnce(&AppHandle) -> CommandResult<T> + Send + 'static,
) -> CommandResult<T> {
    tauri::async_runtime::spawn_blocking(move || f(&app)).await.map_err(err)?
}

/// Whether a Brahma account is signed in on this device. False while
/// Sachiva is locked.
pub fn signed_in(app: &AppHandle) -> bool {
    // No sync.db yet: the user never opened Sync, so do not make one.
    if !has_sync_data(app) {
        return false;
    }
    (|| -> CommandResult<bool> { sync_state(app)?.account(app)?.signed_in().map_err(err) })().unwrap_or(false)
}

/// Keep the outcome of a cycle for the status line.
fn note(app: &AppHandle, store: &SyncStore, s: &mut SyncInner, result: &Result<Cycle, SyncError>) {
    match result {
        Ok(c) => {
            if c.synced {
                let _ = store.set_local_setting(LAST_SYNC, &iso(Timestamp::now()));
            }
            s.last_error = match c.pushed {
                Pushed::Held(n) => Some(format!(
                    "Work log not shared: the checker found {n} thing(s) that may identify someone. It did not leave Sachiva."
                )),
                Pushed::NotSignedIn | Pushed::NeedsChoice => s.last_error.take(),
                _ => None,
            };
        }
        Err(e) => s.last_error = Some(e.to_string()),
    }
    if let Ok(c) = result {
        if matches!(c.pushed, Pushed::NotSignedIn) {
            OTHERS.store(1, std::sync::atomic::Ordering::Relaxed);
        } else {
            remember_others(store);
        }
    }
    if result.as_ref().is_ok_and(|c| c.applied > 0) {
        crate::changed(app);
    }
}

/// One sync cycle with this message. Errors and held messages are kept for
/// the status line.
pub fn run(app: &AppHandle, msg: &Message, force: bool) -> CommandResult<Cycle> {
    let mut store = open_store(app)?;
    let bridge = open_bridge(app)?;
    let mut s = sync_state(app)?;
    let state = app.state::<App>();
    let account = s.account(app)?;
    if account.signed_in().unwrap_or(false) {
        let _ = bridge::put_device(&mut store, &this_name(app), platform());
    }
    let result = push(account, state.inner(), &bridge, &mut store, msg, Timestamp::now(), force);
    note(app, &store, &mut s, &result);
    drop(s);
    result.map_err(err)
}

/// Build the message now and sync, asking the server even when nothing
/// changed: after signing in, and for Sync now. The background timing
/// starts again from here.
fn run_now(app: &AppHandle) -> CommandResult<Pushed> {
    let started = Instant::now();
    let msg = crate::share::message(app)?;
    let result = run(app, &msg, true);
    record(app, started, outcome(&result));
    result.map(|c| c.pushed)
}

// ---- Background sync ----

/// The background sync's timing ([`cadence::Cadence`]) and its wake-up.
#[derive(Clone, Default)]
pub struct Worker(Arc<(Mutex<Cadence>, Condvar)>);

fn cadence(app: &AppHandle, f: impl FnOnce(&mut Cadence, Instant)) {
    let Some(w) = app.try_state::<Worker>() else { return };
    let (lock, cv) = &*w.0;
    if let Ok(mut c) = lock.lock() {
        f(&mut c, Instant::now());
        cv.notify_one();
    }
}

/// Something synced changed: send it after a short quiet time.
pub fn poke(app: &AppHandle) {
    cadence(app, |c, now| c.changed(now));
}

/// Send what waits now: the window is being hidden or closed.
pub fn flush(app: &AppHandle) {
    cadence(app, |c, _| c.flush());
}

/// The app came back to the front: sync if it has been a while.
pub fn resumed(app: &AppHandle) {
    cadence(app, |c, now| c.resumed(now));
}

fn record(app: &AppHandle, started: Instant, outcome: Outcome) {
    cadence(app, |c, now| c.done(started, now, outcome));
}

fn outcome<E>(result: &Result<Cycle, E>) -> Outcome {
    match result {
        Ok(c) if matches!(c.pushed, Pushed::NotSignedIn | Pushed::NeedsChoice) => Outcome::Off,
        Ok(c) if c.synced => Outcome::Synced,
        Ok(_) => Outcome::Idle,
        Err(_) => Outcome::Failed,
    }
}

/// One background cycle. Never runs for a device that is not signed in.
fn background(app: &AppHandle, run_kind: Run) -> Outcome {
    if !signed_in(app) {
        return Outcome::Off;
    }
    let Ok(msg) = crate::share::message(app) else { return Outcome::Off };
    let result = run(app, &msg, run_kind == Run::Force);
    outcome(&result)
}

/// Start the background sync. It asks the server once now (if signed in),
/// then follows [`cadence`]. Edits never wait for it.
pub fn start(app: &AppHandle) {
    let worker = Worker::default();
    app.manage(worker.clone());
    let app = app.clone();
    std::thread::spawn(move || {
        let (lock, cv) = &*worker.0;
        loop {
            let Ok(mut c) = lock.lock() else { return };
            let kind = loop {
                let now = Instant::now();
                if let Some(k) = c.due(now) {
                    break k;
                }
                let wait = c.wait(now);
                c = cv.wait_timeout(c, wait).unwrap_or_else(|e| e.into_inner()).0;
            };
            drop(c);
            let started = Instant::now();
            let outcome = background(&app, kind);
            if let Ok(mut c) = lock.lock() {
                c.done(started, Instant::now(), outcome);
            }
            if matches!(outcome, Outcome::Synced | Outcome::Failed) {
                let _ = app.emit("sync", ());
            }
        }
    });
}

/// Before quitting from the tray: send what waits, for at most `limit`.
/// Android has no tray; it sends when the app is suspended.
#[cfg(desktop)]
pub fn flush_before_exit(app: &AppHandle, limit: std::time::Duration) {
    run_waiting(app, Run::Send, limit);
}

/// Before reminding after a gap (asleep, closed, offline): sync, waiting at
/// most `limit`, so a reminder answered on another device stays quiet here.
#[cfg(desktop)]
pub fn sync_waiting(app: &AppHandle, limit: std::time::Duration) {
    run_waiting(app, Run::Force, limit);
}

#[cfg(desktop)]
fn run_waiting(app: &AppHandle, kind: Run, limit: std::time::Duration) {
    if !signed_in(app) {
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let app = app.clone();
    std::thread::spawn(move || {
        let started = Instant::now();
        let outcome = background(&app, kind);
        record(&app, started, outcome);
        let _ = tx.send(outcome);
    });
    let _ = rx.recv_timeout(limit);
}

/// Whether another device shares this data: 0 not known yet, 1 no, 2 yes.
/// Kept after each sync, so reminders never wait on a sync in progress.
static OTHERS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

fn remember_others(store: &SyncStore) {
    let me = store.device_id().to_string();
    let yes = bridge::devices(store).is_ok_and(|d| d.iter().any(|d| d.id != me));
    OTHERS.store(if yes { 2 } else { 1 }, std::sync::atomic::Ordering::Relaxed);
}

/// Whether another device shares this data (signed in, and another device
/// has synced). Only then does "Remind on this device" matter.
pub fn other_devices(app: &AppHandle) -> bool {
    match OTHERS.load(std::sync::atomic::Ordering::Relaxed) {
        1 => false,
        2 => true,
        _ => {
            if !signed_in(app) {
                OTHERS.store(1, std::sync::atomic::Ordering::Relaxed);
                return false;
            }
            let Ok(store) = open_store(app) else { return false };
            remember_others(&store);
            OTHERS.load(std::sync::atomic::Ordering::Relaxed) == 2
        }
    }
}

// ---- Commands ----

#[tauri::command]
pub async fn sync_status(app: AppHandle) -> CommandResult<SyncView> {
    blocking(app, |app| {
        // Never opened Sync: say so without making sync.db.
        if !has_sync_data(app) {
            return Ok(SyncView { device_name: this_name(app), ..Default::default() });
        }
        view(app, &mut *sync_state(app)?)
    })
    .await
}

#[tauri::command]
pub async fn sync_sign_in(app: AppHandle, server: String, email: String, password: String) -> CommandResult<SyncView> {
    blocking(app, move |app| {
        let store = open_store(app)?;
        let mut s = sync_state(app)?;
        s.joining = None;
        match s.account(app)?.sign_in(&server, &email, &password, store.device_id()) {
            Ok(()) => s.needs_recovery = false,
            Err(SyncError::RecoveryKeyNeeded) => s.needs_recovery = true,
            Err(e) => return Err(e.to_string()),
        }
        drop(store);
        if !s.needs_recovery {
            drop(s);
            let _ = run_now(app);
            s = sync_state(app)?;
        }
        view(app, &mut s)
    })
    .await
}

#[tauri::command]
pub async fn sync_recovery(app: AppHandle, recovery_key: String) -> CommandResult<SyncView> {
    blocking(app, move |app| {
        let store = open_store(app)?;
        let mut s = sync_state(app)?;
        s.account(app)?.unlock_with_recovery_key(&recovery_key, store.device_id()).map_err(err)?;
        s.needs_recovery = false;
        drop((s, store));
        let _ = run_now(app);
        view(app, &mut *sync_state(app)?)
    })
    .await
}

/// A Brahma link: `pair` asks to join (show the code), `moved` follows the
/// account to its new server, `setup` only names the server.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkDone {
    kind: &'static str,
    /// For `setup`: the server address to sign in to.
    server: Option<String>,
    view: SyncView,
}

#[tauri::command]
pub async fn sync_link(app: AppHandle, link: String) -> CommandResult<LinkDone> {
    blocking(app, move |app| {
        let parsed = BrahmaLink::parse(link.trim()).map_err(err)?;
        let store = open_store(app)?;
        let mut s = sync_state(app)?;
        let (kind, server) = match parsed {
            BrahmaLink::Moved { server } => {
                s.account(app)?.move_server(server.as_str(), &[&store]).map_err(err)?;
                ("moved", None)
            }
            BrahmaLink::Pair(p) => {
                let name = this_name(app);
                let joining = pairing::Joining::start(s.account(app)?, &p, &name, pairing::LIFETIME, Instant::now())
                    .map_err(err)?;
                s.joining = Some(joining);
                ("pair", None)
            }
            BrahmaLink::Setup { server, .. } => ("setup", Some(brahma_sync::links::server_text(&server))),
        };
        drop(store);
        Ok(LinkDone { kind, server, view: view(app, &mut s)? })
    })
    .await
}

/// While joining: signed in once the other device approved.
#[tauri::command]
pub async fn sync_join_check(app: AppHandle) -> CommandResult<SyncView> {
    blocking(app, |app| {
        let store = open_store(app)?;
        let mut s = sync_state(app)?;
        let Some(joining) = s.joining.take() else { return view(app, &mut s) };
        match joining.check(s.account(app)?, Instant::now()) {
            Ok(Some(grant)) => {
                s.account(app)?.join(&joining.ticket, &grant, store.device_id()).map_err(err)?;
                drop((s, store));
                // Runs the first sync, or leaves the Merge / Use the
                // account's data choice when this device holds records.
                let _ = run_now(app);
                return view(app, &mut *sync_state(app)?);
            }
            Ok(None) => s.joining = Some(joining),
            Err(e) => return Err(e.to_string()),
        }
        drop(store);
        view(app, &mut s)
    })
    .await
}

#[tauri::command]
pub async fn sync_cancel_join(app: AppHandle) -> CommandResult<()> {
    sync_state(&app)?.joining = None;
    Ok(())
}

// ---- Add a device ----

/// An offer and what the page shows for it.
struct Shown {
    offer: pairing::Offer,
    link: String,
    qr: String,
}

/// The Add a device box.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfferView {
    /// The pairing link, for Copy link.
    link: String,
    /// The link as an SVG QR code.
    qr: String,
    /// Seconds until the code runs out.
    seconds_left: u64,
    #[serde(flatten)]
    step: pairing::Step,
}

fn offer_view(o: &Shown) -> OfferView {
    OfferView {
        link: o.link.clone(),
        qr: o.qr.clone(),
        seconds_left: o.offer.left(Instant::now()).as_secs(),
        step: o.offer.step.clone(),
    }
}

fn no_offer() -> String {
    "Add a device was closed. Start it again.".into()
}

/// Show a new code (withdrawing any earlier one).
#[tauri::command]
pub async fn sync_add_device(app: AppHandle) -> CommandResult<OfferView> {
    blocking(app, |app| {
        let mut s = sync_state(app)?;
        if let Some(mut old) = s.offer.take() {
            old.offer.cancel(s.account(app)?);
        }
        let offer = pairing::Offer::start(s.account(app)?, pairing::LIFETIME, Instant::now()).map_err(err)?;
        let link = offer.link.to_string();
        let qr = pairing::qr_svg(&link)?;
        let shown = Shown { offer, link, qr };
        let v = offer_view(&shown);
        s.offer = Some(shown);
        Ok(v)
    })
    .await
}

/// Look again: has a device asked, or finished joining?
#[tauri::command]
pub async fn sync_add_device_check(app: AppHandle) -> CommandResult<OfferView> {
    blocking(app, |app| {
        let mut s = sync_state(app)?;
        let mut o = s.offer.take().ok_or_else(no_offer)?;
        let was_done = matches!(o.offer.step, pairing::Step::Done { .. });
        o.offer.check(s.account(app)?, Instant::now());
        let done = !was_done && matches!(o.offer.step, pairing::Step::Done { .. });
        let v = offer_view(&o);
        s.offer = Some(o);
        drop(s);
        if done {
            // The new device has synced its name: fetch it for the list.
            soon(app);
        }
        Ok(v)
    })
    .await
}

/// Allow or Deny the device that asked.
#[tauri::command]
pub async fn sync_add_device_answer(app: AppHandle, allow: bool) -> CommandResult<OfferView> {
    blocking(app, move |app| {
        let mut s = sync_state(app)?;
        let mut o = s.offer.take().ok_or_else(no_offer)?;
        let result = if allow {
            o.offer.allow(s.account(app)?, Instant::now()).map(drop).map_err(err)
        } else {
            o.offer.deny(s.account(app)?);
            Ok(())
        };
        let allowed = matches!(o.offer.step, pairing::Step::Finishing { .. });
        let v = offer_view(&o);
        s.offer = Some(o);
        result?;
        if allowed {
            // Another device shares this data from now: "Remind on this
            // device" counts at once, before the next sync confirms it.
            OTHERS.store(2, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(v)
    })
    .await
}

/// Close Add a device: the code is withdrawn unless a device already has
/// its keys.
#[tauri::command]
pub async fn sync_add_device_close(app: AppHandle) -> CommandResult<()> {
    blocking(app, |app| {
        let mut s = sync_state(app)?;
        if let Some(mut o) = s.offer.take() {
            o.offer.cancel(s.account(app)?);
        }
        Ok(())
    })
    .await
}

// ---- Links the system opens Sachiva with ----

/// A pairing link the system opened Sachiva with (a phone's camera, or a
/// clicked `sachiva://pair` link), until the page takes it.
#[derive(Default)]
pub struct Opened(Mutex<Option<Result<String, String>>>);

/// Keep a link the system handed over and tell the page. Only
/// `sachiva://pair` links are kept; anything else becomes a plain message.
pub fn opened(app: &AppHandle, url: &str) {
    let found = pairing::pair_link(url).map(|_| url.trim().to_string());
    if let Some(o) = app.try_state::<Opened>()
        && let Ok(mut slot) = o.0.lock()
    {
        *slot = Some(found);
    }
    let _ = app.emit("pair-link", ());
}

/// What the page does with an opened link.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenedLink {
    link: Option<String>,
    error: Option<String>,
}

/// The pairing link the system opened Sachiva with, once.
#[tauri::command]
pub async fn sync_opened_link(state: tauri::State<'_, Opened>) -> CommandResult<OpenedLink> {
    let taken = state.0.lock().map_err(err)?.take();
    Ok(match taken {
        Some(Ok(link)) => OpenedLink { link: Some(link), error: None },
        Some(Err(e)) => OpenedLink { link: None, error: Some(e) },
        None => OpenedLink::default(),
    })
}

/// The first sync on a device that already has records: Merge, or Use the
/// account's data (a backup is made first).
#[tauri::command]
pub async fn sync_first(app: AppHandle, start: Start) -> CommandResult<SyncView> {
    blocking(app, move |app| {
        let started = Instant::now();
        let msg = crate::share::message(app)?;
        let mut store = open_store(app)?;
        let bridge = open_bridge(app)?;
        let mut s = sync_state(app)?;
        let state = app.state::<App>();
        let account = s.account(app)?;
        if !account.signed_in().map_err(err)? {
            return Err("Sign in to sync first.".into());
        }
        let _ = bridge::put_device(&mut store, &this_name(app), platform());
        let backup = || state.backup_before_sync().map(drop).map_err(SyncError::Message);
        let result = first_sync_with(
            start,
            state.inner(),
            &bridge,
            &mut store,
            &msg,
            Timestamp::now(),
            backup,
            |st, between| server_run(account, st, between),
        );
        note(app, &store, &mut s, &result);
        drop(s);
        record(app, started, outcome(&result));
        result.map_err(err)?;
        crate::changed(app);
        view(app, &mut *sync_state(app)?)
    })
    .await
}

/// "Changes replaced on another device", newest first.
#[tauri::command]
pub async fn sync_replaced(app: AppHandle) -> CommandResult<Vec<bridge::Replaced>> {
    blocking(app, replaced_list).await
}

/// Make a replaced change the current version on every device. True when
/// Undo can take it back.
#[tauri::command]
pub async fn sync_restore_replaced(
    app: AppHandle,
    table: String,
    id: String,
    stamp: Option<String>,
) -> CommandResult<bool> {
    blocking(app, move |app| {
        let store = open_store(app)?;
        let bridge = open_bridge(app)?;
        let undoable = app
            .state::<App>()
            .local(|s| bridge.restore(s, &store, &table, &id, stamp.as_deref(), Timestamp::now()))
            .map_err(err)?;
        drop((store, bridge));
        crate::changed(app);
        soon(app);
        Ok(undoable)
    })
    .await
}

/// Forget a replaced change: the newer one stays.
#[tauri::command]
pub async fn sync_dismiss_replaced(
    app: AppHandle,
    table: String,
    id: String,
    stamp: Option<String>,
) -> CommandResult<()> {
    blocking(app, move |app| Bridge::dismiss(&open_store(app)?, &table, &id, stamp.as_deref()).map_err(err)).await
}

/// When the clinic fill screen opens: when this device last synced, after
/// pulling first if signed in, so a slot just filled elsewhere shows.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pulled {
    signed_in: bool,
    last_sync: Option<String>,
    last_error: Option<String>,
}

#[tauri::command]
pub async fn sync_pull(app: AppHandle) -> CommandResult<Pulled> {
    blocking(app, |app| {
        if !signed_in(app) {
            return Ok(Pulled { signed_in: false, last_sync: None, last_error: None });
        }
        let result = run_now(app);
        let last_sync = open_store(app)?.local_setting(LAST_SYNC).ok().flatten();
        Ok(Pulled { signed_in: true, last_sync, last_error: result.err() })
    })
    .await
}

#[tauri::command]
pub async fn sync_now(app: AppHandle) -> CommandResult<SyncView> {
    blocking(app, |app| {
        if run_now(app)? == Pushed::NotSignedIn {
            return Err("Sign in to sync first.".into());
        }
        view(app, &mut *sync_state(app)?)
    })
    .await
}

/// One device of the account, for Settings > Sync.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceView {
    pub id: String,
    pub name: String,
    /// "Android phone", "Linux computer", …
    pub kind: String,
    /// When it last changed anything this device has seen, or for this
    /// device, when it last synced (UTC, ISO 8601).
    pub last_seen: Option<String>,
    pub this: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Devices {
    pub devices: Vec<DeviceView>,
    /// Devices on the account with no Sachiva name: other Brahma apps
    /// (Udyoga, Vidya) or a Sachiva that has not synced since updating.
    pub others: usize,
    /// Whether the server answered (else the list is what this device knows).
    pub reached: bool,
    pub error: Option<String>,
}

/// The account's Sachiva devices, this one first, then the most recently
/// seen. `server` is the server's device list, when it answered.
pub fn device_list(
    rows: &[bridge::DeviceRow],
    server: Option<&[String]>,
    seen: &std::collections::BTreeMap<String, i64>,
    me: &str,
    my_name: &str,
    last_sync: Option<&str>,
) -> (Vec<DeviceView>, usize) {
    let when = |id: &str| seen.get(id).and_then(|ms| Timestamp::from_millisecond(*ms).ok()).map(iso);
    let mut out: Vec<DeviceView> = rows
        .iter()
        .filter(|d| d.id != me)
        .map(|d| DeviceView {
            id: d.id.clone(),
            name: d.name.clone(),
            kind: kind_words(&d.kind).to_string(),
            last_seen: when(&d.id),
            this: false,
        })
        .collect();
    out.sort_by(|a, b| b.last_seen.cmp(&a.last_seen).then_with(|| a.name.cmp(&b.name)));
    out.insert(
        0,
        DeviceView {
            id: me.to_string(),
            name: my_name.to_string(),
            kind: kind_words(platform()).to_string(),
            last_seen: last_sync.map(str::to_string),
            this: true,
        },
    );
    let others = server.map_or(0, |ids| ids.iter().filter(|id| !out.iter().any(|d| &d.id == *id)).count());
    (out, others)
}

/// The account's devices from the server (registered change logs).
pub fn server_devices<S: SecretStore>(
    account: &mut Account<S>,
    store: &mut SyncStore,
) -> Result<Vec<String>, SyncError> {
    use brahma_sync::Remote;
    match account.engine(store)? {
        Some(mut engine) => engine.remote.devices(),
        None => Err(SyncError::Message("Sign in to sync first.".into())),
    }
}

#[tauri::command]
pub async fn sync_devices(app: AppHandle) -> CommandResult<Devices> {
    blocking(app, |app| {
        let mut store = open_store(app)?;
        let bridge = open_bridge(app)?;
        let mut s = sync_state(app)?;
        let server = server_devices(s.account(app)?, &mut store);
        drop(s);
        let rows = bridge::devices(&store).map_err(err)?;
        let seen = bridge.last_seen().map_err(err)?;
        let last = store.local_setting(LAST_SYNC).ok().flatten();
        let (devices, others) = device_list(
            &rows,
            server.as_ref().ok().map(Vec::as_slice),
            &seen,
            store.device_id(),
            &this_name(app),
            last.as_deref(),
        );
        Ok(Devices { devices, others, reached: server.is_ok(), error: server.err().map(|e| e.to_string()) })
    })
    .await
}

/// What "Check connection" found.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Checked {
    pub ok: bool,
    /// The server's own name, when it answered.
    pub name: Option<String>,
    pub problem: Option<Problem>,
    pub error: Option<String>,
}

/// Ask the sync server whether it is there (its health page), without
/// syncing.
#[tauri::command]
pub async fn sync_check(app: AppHandle) -> CommandResult<Checked> {
    blocking(app, |app| {
        let server = {
            let mut s = sync_state(app)?;
            s.account(app)?.session().map_err(err)?.map(|x| x.server)
        };
        let Some(server) = server else { return Err("Sign in to sync first.".into()) };
        Ok(match connect(&server) {
            Ok(api) => {
                Checked { ok: true, name: Some(api.info.name).filter(|n| !n.is_empty()), problem: None, error: None }
            }
            Err(e) => {
                let e = e.to_string();
                Checked { ok: false, name: None, problem: Some(problem(&e, Some(&server))), error: Some(e) }
            }
        })
    })
    .await
}

/// Name this device for the others. Kept here when signed out too.
#[tauri::command]
pub async fn sync_rename_device(app: AppHandle, name: String) -> CommandResult<SyncView> {
    blocking(app, move |app| {
        let name = bridge::clean_name(&name).map_err(err)?;
        app.state::<App>().with(|s| s.set(NAME_KEY, &name))?;
        if signed_in(app) {
            let mut store = open_store(app)?;
            bridge::put_device(&mut store, &name, platform()).map_err(err)?;
            soon(app);
        }
        if !has_sync_data(app) {
            return Ok(SyncView { device_name: name, ..Default::default() });
        }
        view(app, &mut *sync_state(app)?)
    })
    .await
}

/// Android: open the Tailscale app. False when it is not installed (or
/// on a computer).
#[tauri::command]
pub async fn sync_open_tailscale(app: AppHandle) -> CommandResult<bool> {
    app.device().open_tailscale().map_err(err)
}

/// Sign out: forget the session and key on this device, and the synced
/// rows. The account and the other devices keep theirs; records made here
/// from now on stay here.
#[tauri::command]
pub async fn sync_sign_out(app: AppHandle) -> CommandResult<SyncView> {
    blocking(app, |app| {
        let mut store = open_store(app)?;
        let mut s = sync_state(app)?;
        if let Some(mut o) = s.offer.take() {
            o.offer.cancel(s.account(app)?);
        }
        s.account(app)?.sign_out().map_err(err)?;
        // Changes made from now stay on this device.
        let _ = app.state::<App>().local(|st| {
            st.set_sync_enabled(false).map_err(store_err)?;
            st.set_held(&[]).map_err(store_err)
        });
        store.reset().map_err(err)?;
        open_bridge(app)?.reset().map_err(err)?;
        s.joining = None;
        s.needs_recovery = false;
        s.last_error = None;
        OTHERS.store(1, std::sync::atomic::Ordering::Relaxed);
        drop(store);
        view(app, &mut s)
    })
    .await
}

#[cfg(test)]
mod converge_tests;
#[cfg(test)]
mod reminder_tests;
#[cfg(test)]
mod testkit;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod upgrade_tests;
#[cfg(test)]
mod wiring_tests;
