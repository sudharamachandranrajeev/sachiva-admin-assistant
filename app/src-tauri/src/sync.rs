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

use std::sync::{Mutex, MutexGuard};

use brahma_sync::links::BrahmaLink;
use brahma_sync::pairing::JoinTicket;
use brahma_sync::{Account, SecretStore, SyncError, SyncStore, Tables};
use sachiva_core::jiff::Timestamp;
use sachiva_core::rusqlite::{Connection, OptionalExtension, params};
use sachiva_core::store::{Store, open_keyed};
use sachiva_core::worklog::share::{self, COLUMN_LOG, COLUMN_SOURCE, COLUMN_UPDATED, Message, ROW_ID, SOURCE, TABLE};
use sachiva_core::worklog::star::Located;
use serde::Serialize;
use serde_json::{Map, json};
use tauri::{AppHandle, Manager};
use tauri_plugin_sachiva_device::DeviceExt;

use crate::{App, CommandResult, err};

pub mod bridge;

use bridge::{Bridge, Staged};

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
    push_with(signed_in, local, bridge, store, msg, now, force, |store| {
        if let Some(mut engine) = account.engine(store)? {
            engine.run()?;
        }
        Ok(())
    })
}

/// [`push`] with the sync step given: the server in the app, an in-memory
/// one in tests.
///
/// 1. The store queues with this device's sync id from now on.
/// 2. Queued records and the work-log row go into `sync.db`.
/// 3. The server is asked (pull, then push), if there is anything to send
///    or `force`.
/// 4. Queued records leave the store's queue once the server holds them.
/// 5. Records other devices sent are written into the store, even when
///    step 3 failed part-way (each pulled batch is kept as it arrives).
#[allow(clippy::too_many_arguments)]
pub fn push_with(
    signed_in: bool,
    local: &impl Local,
    bridge: &Bridge,
    store: &mut SyncStore,
    msg: &Message,
    now: Timestamp,
    force: bool,
    sync: impl FnOnce(&mut SyncStore) -> Result<(), SyncError>,
) -> Result<Cycle, SyncError> {
    if !signed_in {
        return Ok(Cycle::not_signed_in());
    }
    let staged: Staged = local.local(|s| {
        s.set_device_id(store.device_id()).map_err(store_err)?;
        if !s.sync_enabled().map_err(store_err)? {
            s.set_sync_enabled(true).map_err(store_err)?;
        }
        bridge.stage(s, store)
    })?;
    let log = stage(store, msg, now)?;
    let wrote = *log.as_ref().unwrap_or(&false);
    let ask = force || wrote || staged.wrote > 0 || store.pending()? > 0;
    let result = if ask { sync(store) } else { Ok(()) };
    if result.is_ok() {
        local.local(|s| Bridge::sent(s, store, &staged))?;
    }
    let applied = local.local(|s| bridge.apply(s, store))?;
    result?;
    let pushed = match log {
        Err(found) => Pushed::Held(found.len()),
        Ok(_) if !ask => Pushed::Unchanged,
        Ok(wrote) => Pushed::Synced { wrote },
    };
    Ok(Cycle { pushed, synced: ask, applied: applied.applied, held: applied.held })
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
    ticket: Option<JoinTicket>,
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

fn device_name() -> String {
    format!("Sachiva ({})", platform())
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

#[derive(Debug, Serialize)]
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
    /// Changes waiting to be sent.
    pending: i64,
    /// Records from other devices held back: made by a newer Sachiva.
    held: usize,
    /// "Changes replaced on another device" waiting for Restore or Dismiss.
    replaced: usize,
    /// Booking clashes to settle.
    clashes: usize,
}

fn view(app: &AppHandle, s: &mut SyncInner) -> CommandResult<SyncView> {
    let store = open_store(app)?;
    let account = s.account(app)?;
    let session = account.session().ok().flatten();
    let signed_in = account.signed_in().unwrap_or(false);
    Ok(SyncView {
        signed_in,
        server: session.as_ref().map(|x| x.server.clone()),
        email: session.map(|x| x.email),
        needs_recovery: s.needs_recovery,
        join_code: s.ticket.as_ref().map(|t| t.code.clone()),
        last_sync: store.local_setting(LAST_SYNC).ok().flatten(),
        last_error: s.last_error.clone(),
        pending: store.pending().unwrap_or(0),
        held: open_bridge(app).and_then(|b| b.held().map_err(err)).map(|h| h.len()).unwrap_or(0),
        replaced: replaced_list(app).map(|r| r.len()).unwrap_or(0),
        clashes: app.state::<App>().with(|s| s.clinic_clashes()).map(|c| c.len()).unwrap_or(0),
    })
}

/// Whether this device has sync data at all (Sync was opened once).
fn has_sync_data(app: &AppHandle) -> bool {
    app.state::<App>().dir.join(SYNC_FILE).exists()
}

/// "this device", or "another device (3f2a)" for a device id.
pub fn device_words(device: Option<&str>) -> String {
    match device {
        None => "this device".into(),
        Some(d) => format!("another device ({})", d.get(..4).unwrap_or(d)),
    }
}

/// Names the device that last wrote a record, for the clash card.
pub fn writers(app: &AppHandle) -> impl Fn(&str, &str) -> String + use<> {
    let store = if has_sync_data(app) { open_store(app).ok() } else { None };
    move |entity, id| {
        let by = store.as_ref().and_then(|s| Bridge::written_by(s, entity, id).ok().flatten());
        device_words(by.as_deref())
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

/// Sync now, in the background, if signed in: after a clinic outcome, so
/// another device offering the same slot hears of it at once.
pub fn soon(app: &AppHandle) {
    if !signed_in(app) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        if let Ok(msg) = crate::share::message(&app) {
            let _ = run(&app, &msg, false);
        }
    });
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
    if !app.state::<App>().dir.join(SYNC_FILE).exists() {
        return false;
    }
    (|| -> CommandResult<bool> { sync_state(app)?.account(app)?.signed_in().map_err(err) })().unwrap_or(false)
}

/// Push this message. Errors and held messages are kept for the status line.
pub fn run(app: &AppHandle, msg: &Message, force: bool) -> CommandResult<Pushed> {
    let mut store = open_store(app)?;
    let bridge = open_bridge(app)?;
    let mut s = sync_state(app)?;
    let state = app.state::<App>();
    let result = push(s.account(app)?, state.inner(), &bridge, &mut store, msg, Timestamp::now(), force);
    match &result {
        Ok(c) => {
            if c.synced {
                let _ = store.set_local_setting(LAST_SYNC, &iso(Timestamp::now()));
            }
            s.last_error = match c.pushed {
                Pushed::Held(n) => Some(format!(
                    "Work log not shared: the checker found {n} thing(s) that may identify someone. It did not leave Sachiva."
                )),
                Pushed::NotSignedIn => s.last_error.take(),
                _ => None,
            };
        }
        Err(e) => s.last_error = Some(e.to_string()),
    }
    drop(s);
    if result.as_ref().is_ok_and(|c| c.applied > 0) {
        crate::changed(app);
    }
    result.map(|c| c.pushed).map_err(err)
}

/// Build the message now and push it, asking the server even when nothing
/// changed: after signing in, and for Sync now.
fn run_now(app: &AppHandle) -> CommandResult<Pushed> {
    let msg = crate::share::message(app)?;
    run(app, &msg, true)
}

#[tauri::command]
pub async fn sync_status(app: AppHandle) -> CommandResult<SyncView> {
    blocking(app, |app| view(app, &mut *sync_state(app)?)).await
}

#[tauri::command]
pub async fn sync_sign_in(app: AppHandle, server: String, email: String, password: String) -> CommandResult<SyncView> {
    blocking(app, move |app| {
        let store = open_store(app)?;
        let mut s = sync_state(app)?;
        s.ticket = None;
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
                let ticket = s.account(app)?.request_join(&p, &device_name()).map_err(err)?;
                s.ticket = Some(ticket);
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
        let Some(ticket) = s.ticket.take() else { return view(app, &mut s) };
        match s.account(app)?.join_grant(&ticket) {
            Ok(Some(grant)) => {
                s.account(app)?.join(&ticket, &grant, store.device_id()).map_err(err)?;
                drop((s, store));
                let _ = run_now(app);
                return view(app, &mut *sync_state(app)?);
            }
            Ok(None) => s.ticket = Some(ticket),
            Err(e) => return Err(e.to_string()),
        }
        drop(store);
        view(app, &mut s)
    })
    .await
}

#[tauri::command]
pub async fn sync_cancel_join(app: AppHandle) -> CommandResult<()> {
    sync_state(&app)?.ticket = None;
    Ok(())
}

/// "Changes replaced on another device", newest first.
#[tauri::command]
pub async fn sync_replaced(app: AppHandle) -> CommandResult<Vec<bridge::Replaced>> {
    blocking(app, replaced_list).await
}

/// Make a replaced change the current version on every device. True when
/// Undo can take it back.
#[tauri::command]
pub async fn sync_restore_replaced(app: AppHandle, table: String, id: String) -> CommandResult<bool> {
    blocking(app, move |app| {
        let store = open_store(app)?;
        let bridge = open_bridge(app)?;
        let undoable =
            app.state::<App>().local(|s| bridge.restore(s, &store, &table, &id, Timestamp::now())).map_err(err)?;
        drop((store, bridge));
        crate::changed(app);
        soon(app);
        Ok(undoable)
    })
    .await
}

/// Forget a replaced change: the newer one stays.
#[tauri::command]
pub async fn sync_dismiss_replaced(app: AppHandle, table: String, id: String) -> CommandResult<()> {
    blocking(app, move |app| Bridge::dismiss(&open_store(app)?, &table, &id).map_err(err)).await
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

/// Sign out: forget the session and key on this device, and the synced
/// rows. The account and the other devices keep theirs; records made here
/// from now on stay here.
#[tauri::command]
pub async fn sync_sign_out(app: AppHandle) -> CommandResult<SyncView> {
    blocking(app, |app| {
        let mut store = open_store(app)?;
        let mut s = sync_state(app)?;
        s.account(app)?.sign_out().map_err(err)?;
        // Changes made from now stay on this device.
        let _ = app.state::<App>().local(|st| {
            st.set_sync_enabled(false).map_err(store_err)?;
            st.set_held(&[]).map_err(store_err)
        });
        store.reset().map_err(err)?;
        open_bridge(app)?.reset().map_err(err)?;
        s.ticket = None;
        s.needs_recovery = false;
        s.last_error = None;
        drop(store);
        view(app, &mut s)
    })
    .await
}

#[cfg(test)]
mod testkit;
#[cfg(test)]
mod tests;
