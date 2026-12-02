//! "Share with Udyoga and Vidya" on the Work log page: the file route, and
//! the worker that keeps the file and the Brahma sync row up to date.
//!
//! Every change pokes the worker. Once the data has been quiet for a few
//! seconds it builds the message once, rewrites the file if the user turned
//! on "Keep it up to date", and syncs the row if the user signed in. When
//! neither is on it does nothing at all.

use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

use sachiva_core::jiff::Timestamp;
use sachiva_core::sharing::{self, Debounce, FILE_NAME, FileShare, QUIET};
use sachiva_core::worklog::share::{self, Message};
use serde::Serialize;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_fs::{FsExt, OpenOptions};

use crate::{App, CommandResult, err, sync};

/// The message as it stands now.
pub fn message(app: &AppHandle) -> CommandResult<Message> {
    let state = app.state::<App>();
    state.with(|s| s.work_log_message(&state.tz, Timestamp::now()))
}

/// The bytes that go out, after the checker passed over every field again.
fn bytes(msg: &Message) -> CommandResult<String> {
    share::ready(msg).map_err(|found| {
        format!(
            "Not shared: the checker found {} thing(s) that may identify someone. Nothing left Sachiva.",
            found.len()
        )
    })
}

/// Write the file into the chosen folder and note when, or why it failed.
fn write_file(app: &AppHandle, settings: &mut FileShare, msg: &Message) -> CommandResult<()> {
    let dir = &app.state::<App>().dir;
    let Some(folder) = settings.folder.clone() else { return Err("Choose a folder first.".into()) };
    let result = bytes(msg).and_then(|b| {
        sharing::write_if_changed(&folder, b.as_bytes())
            .map_err(|e| format!("The file could not be written in {} ({e}).", folder.display()))
    });
    match &result {
        Ok(wrote) => {
            if *wrote || settings.last_written.is_none() {
                settings.last_written = Some(Timestamp::now());
            }
            settings.last_error = None;
        }
        Err(e) => settings.last_error = Some(e.clone()),
    }
    settings.save(dir).map_err(err)?;
    result.map(drop)
}

/// The waiting worker: poked on every change, works after a pause.
#[derive(Clone)]
pub struct Worker(Arc<(Mutex<Debounce>, Condvar)>);

impl Default for Worker {
    fn default() -> Self {
        Worker(Arc::new((Mutex::new(Debounce::new(QUIET)), Condvar::new())))
    }
}

/// Something changed: refresh the file and the row after a pause.
pub fn poke(app: &AppHandle) {
    let Some(w) = app.try_state::<Worker>() else { return };
    let (lock, cv) = &*w.0;
    if let Ok(mut d) = lock.lock() {
        d.poke(Instant::now());
        cv.notify_one();
    }
}

/// Start the worker. It also runs once now, for the app opening.
pub fn start(app: &AppHandle) {
    let worker = Worker::default();
    app.manage(worker.clone());
    let app = app.clone();
    std::thread::spawn(move || {
        refresh(&app);
        let (lock, cv) = &*worker.0;
        loop {
            let Ok(mut d) = lock.lock() else { return };
            loop {
                let now = Instant::now();
                if d.due(now) {
                    break;
                }
                d = match d.wait(now) {
                    Some(left) => cv.wait_timeout(d, left).unwrap_or_else(|e| e.into_inner()).0,
                    None => cv.wait(d).unwrap_or_else(|e| e.into_inner()),
                };
            }
            drop(d);
            refresh(&app);
        }
    });
}

/// Rewrite the file (if kept up to date) and sync the row (if signed in).
fn refresh(app: &AppHandle) {
    let dir = app.state::<App>().dir.clone();
    let mut settings = FileShare::load(&dir);
    let signed_in = sync::signed_in(app);
    if !settings.auto() && !signed_in {
        return;
    }
    let Ok(msg) = message(app) else { return };
    if settings.auto() {
        let _ = write_file(app, &mut settings, &msg);
    }
    if signed_in {
        let _ = sync::run(app, &msg, false);
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareView {
    folder: Option<String>,
    file_name: &'static str,
    keep_up_to_date: bool,
    last_written: Option<String>,
    last_error: Option<String>,
    /// False on Android, where a folder cannot be written to later: only
    /// "Save a copy" is offered there.
    can_use_folder: bool,
}

fn view(s: FileShare) -> ShareView {
    ShareView {
        folder: s.folder.map(|f| f.display().to_string()),
        file_name: FILE_NAME,
        keep_up_to_date: s.keep_up_to_date,
        last_written: s.last_written.map(sync::iso),
        last_error: s.last_error,
        can_use_folder: cfg!(desktop),
    }
}

#[tauri::command]
pub fn share_status(state: State<'_, App>) -> ShareView {
    view(FileShare::load(&state.dir))
}

/// Choose the folder once; Sachiva writes the file there at once.
#[tauri::command]
pub async fn share_pick_folder(app: AppHandle) -> CommandResult<ShareView> {
    #[cfg(mobile)]
    {
        let _ = app;
        Err("On a phone, use Save a copy.".into())
    }
    #[cfg(desktop)]
    {
        let dialog = app.dialog().file().set_title("Where should Sachiva put the work log for Udyoga and Vidya?");
        let picked = tauri::async_runtime::spawn_blocking(move || dialog.blocking_pick_folder()).await.map_err(err)?;
        let dir = app.state::<App>().dir.clone();
        let mut settings = FileShare::load(&dir);
        let Some(folder) = picked.and_then(|p| p.into_path().ok()) else { return Ok(view(settings)) };
        settings.folder = Some(folder);
        settings.last_written = None;
        let msg = message(&app)?;
        write_file(&app, &mut settings, &msg)?;
        Ok(view(settings))
    }
}

#[tauri::command]
pub async fn share_write_now(app: AppHandle) -> CommandResult<ShareView> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut settings = FileShare::load(&app.state::<App>().dir);
        let msg = message(&app)?;
        // A forced write: the user asked, even if the bytes are the same.
        settings.last_written = None;
        write_file(&app, &mut settings, &msg)?;
        Ok(view(settings))
    })
    .await
    .map_err(err)?
}

/// Turn "Keep it up to date" on or off. Turning it on writes at once.
#[tauri::command]
pub async fn share_keep_up_to_date(app: AppHandle, on: bool) -> CommandResult<ShareView> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = app.state::<App>().dir.clone();
        let mut settings = FileShare::load(&dir);
        if on && settings.folder.is_none() {
            return Err("Choose a folder first.".into());
        }
        settings.keep_up_to_date = on;
        settings.save(&dir).map_err(err)?;
        if on {
            let msg = message(&app)?;
            let _ = write_file(&app, &mut settings, &msg);
        }
        Ok(view(settings))
    })
    .await
    .map_err(err)?
}

/// A one-off copy saved where the user picks (Android's save screen).
/// False when the user cancelled.
#[tauri::command]
pub async fn share_save_copy(app: AppHandle) -> CommandResult<bool> {
    let msg = message(&app)?;
    let text = bytes(&msg)?;
    let dialog = app.dialog().file().set_file_name(FILE_NAME).add_filter("JSON", &["json"]);
    let Some(target) = tauri::async_runtime::spawn_blocking(move || dialog.blocking_save_file()).await.map_err(err)?
    else {
        return Ok(false);
    };
    let saved = (|| -> std::io::Result<()> {
        use std::io::Write;
        let mut out = app.fs().open(target, OpenOptions::new().write(true).create(true).truncate(true).clone())?;
        out.write_all(text.as_bytes())?;
        out.sync_all()
    })();
    saved.map_err(|e| format!("The copy could not be saved there ({e})."))?;
    Ok(true)
}
