//! Sachiva's app shell: opens the encrypted store with the device key, answers
//! the UI's commands, and fires reminders. On the desktop a tray icon keeps
//! it running so reminders arrive with the window closed; on Android the
//! next few days of reminders are handed to the system as exact alarms.

mod ai;
mod calendar;
mod clinic;
mod data;
mod focus;
mod remind;
mod review;
mod share;
mod sync;
mod targets;
mod update;
mod work;
mod worklog;

use std::path::PathBuf;
use std::sync::Mutex;

use sachiva_core::checker::{self, Finding};
use sachiva_core::dashboard::{self, Dashboard};
use sachiva_core::jiff::tz::TimeZone;
use sachiva_core::jiff::{SignedDuration, Timestamp};
use sachiva_core::model::{Importance, Status, Task};
use sachiva_core::reminders::{self, AckAction};
use sachiva_core::store::{Store, Trashed};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
#[cfg(mobile)]
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_sachiva_device::{AlarmAccess, DeviceExt, KeyStorage, from_hex, to_hex};

const DB_FILE: &str = "sachiva.db";
const KEEP_BACKUPS: usize = 14;
const TRASH_DAYS: i64 = 30;

type CommandResult<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

struct Inner {
    store: Option<Store>,
    key: Option<[u8; 32]>,
    key_storage: Option<KeyStorage>,
    /// Why the store is not open, in plain words.
    problem: Option<String>,
    /// Something to tell the user once, such as a failed restore at start.
    notice: Option<String>,
}

struct App {
    inner: Mutex<Inner>,
    dir: PathBuf,
    tz: TimeZone,
}

impl App {
    fn with<T>(&self, f: impl FnOnce(&mut Store) -> sachiva_core::store::Result<T>) -> CommandResult<T> {
        let mut inner = self.inner.lock().map_err(err)?;
        let store = inner.store.as_mut().ok_or("Sachiva is locked: enter your recovery key first.")?;
        f(store).map_err(err)
    }

    fn settings(&self) -> reminders::Settings {
        self.with(|s| s.get("reminders.settings")).ok().flatten().unwrap_or_default()
    }

    /// Open the store with the key from this device.
    fn unlock(&self, app: &AppHandle) {
        let db = self.dir.join(DB_FILE);
        let first = !db.exists();
        let staged = |k: &[u8; 32]| self.apply_staged_restore(k);
        let mut inner = self.inner.lock().unwrap();
        let key = app.device().db_key(&self.dir, first);
        if let Ok(k) = &key {
            inner.notice = staged(&k.key);
        }
        match key {
            Ok(k) => match Store::open(&db, &k.key) {
                Ok(store) => {
                    *inner = Inner {
                        store: Some(store),
                        key: Some(k.key),
                        key_storage: Some(k.storage),
                        problem: None,
                        notice: inner.notice.take(),
                    }
                }
                Err(e) => inner.problem = Some(format!("Your data could not be opened: {e}")),
            },
            Err(e) => inner.problem = Some(format!("{e}.")),
        }
    }

    /// Daily backup and trash clean-up, once per local day.
    fn maintain(&self) {
        let now = Timestamp::now();
        let today = now.to_zoned(self.tz.clone()).date().to_string();
        let inner = self.inner.lock().unwrap();
        let (Some(store), Some(key)) = (inner.store.as_ref(), inner.key.as_ref()) else { return };
        if store.get::<String>("maintenance.day").ok().flatten().as_deref() == Some(today.as_str()) {
            return;
        }
        let _ = store.daily_backup(&self.backup_dir(), key, now, KEEP_BACKUPS);
        drop(inner);
        let _ = self.with(|s| {
            s.purge(now, TRASH_DAYS)?;
            s.prune_reminder_acks(now)?;
            s.set("maintenance.day", &today)
        });
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StatusView {
    unlocked: bool,
    problem: Option<String>,
    /// The user has not yet confirmed they saved the recovery key.
    recovery_pending: bool,
    key_storage: Option<KeyStorage>,
    platform: &'static str,
    notice: Option<String>,
    /// The first-run steps after the recovery key are done or skipped.
    setup_done: bool,
}

#[tauri::command]
fn status(state: State<App>) -> StatusView {
    let mut inner = state.inner.lock().unwrap();
    let setup_done = inner.store.as_ref().and_then(|s| s.get::<bool>("setup.done").ok().flatten()).unwrap_or(false);
    let saved = inner.store.as_ref().and_then(|s| s.get::<bool>("recovery.saved").ok().flatten()).unwrap_or(false);
    StatusView {
        unlocked: inner.store.is_some(),
        problem: inner.problem.clone(),
        recovery_pending: inner.store.is_some() && !saved,
        key_storage: inner.key_storage,
        platform: std::env::consts::OS,
        notice: inner.notice.take(),
        setup_done,
    }
}

/// This device's id, which its focus sessions carry. It changes once, at
/// the first sync, to the sync client's id.
#[tauri::command]
fn this_device(state: State<App>) -> CommandResult<String> {
    state.with(|s| s.device_id())
}

#[tauri::command]
fn setup_done(state: State<App>) -> CommandResult<()> {
    state.with(|s| s.set("setup.done", &true))
}

/// Does Sachiva start with the computer? Always false on Android.
#[tauri::command]
fn autostart(app: AppHandle) -> bool {
    #[cfg(desktop)]
    {
        use tauri_plugin_autostart::ManagerExt;
        app.autolaunch().is_enabled().unwrap_or(false)
    }
    #[cfg(mobile)]
    {
        let _ = app;
        false
    }
}

#[tauri::command]
fn set_autostart(app: AppHandle, on: bool) -> CommandResult<()> {
    #[cfg(desktop)]
    {
        use tauri_plugin_autostart::ManagerExt;
        let a = app.autolaunch();
        if on { a.enable() } else { a.disable() }.map_err(err)
    }
    #[cfg(mobile)]
    {
        let _ = (app, on);
        Ok(())
    }
}

/// The key in groups of four, for writing down.
#[tauri::command]
fn recovery_key(state: State<App>) -> CommandResult<String> {
    let inner = state.inner.lock().map_err(err)?;
    let key = inner.key.as_ref().ok_or("Sachiva is locked.")?;
    let hex = to_hex(key);
    Ok(hex.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join("-"))
}

#[tauri::command]
fn recovery_saved(state: State<App>) -> CommandResult<()> {
    state.with(|s| s.set("recovery.saved", &true))
}

/// Unlock with the recovery key, then keep it on this device again.
#[tauri::command]
fn unlock_with(app: AppHandle, state: State<App>, recovery: String) -> CommandResult<()> {
    let key = from_hex(&recovery).ok_or("A recovery key is 64 letters and digits (0-9, a-f).")?;
    let store =
        Store::open(&state.dir.join(DB_FILE), &key).map_err(|_| "That recovery key does not open this data.")?;
    let storage = app.device().set_db_key(&state.dir, &key).map_err(err)?;
    *state.inner.lock().map_err(err)? =
        Inner { store: Some(store), key: Some(key), key_storage: Some(storage), problem: None, notice: None };
    changed(&app);
    Ok(())
}

#[tauri::command]
fn get_dashboard(state: State<App>) -> CommandResult<Dashboard> {
    let (tasks, levels) = state.with(|s| Ok((s.tasks()?, s.priority_levels()?)))?;
    Ok(dashboard::build_with_levels(&tasks, Timestamp::now(), &state.tz, state.settings().urgent_score, &levels))
}

/// Finished jobs, newest first.
#[tauri::command]
fn done_tasks(state: State<App>) -> CommandResult<Vec<Task>> {
    let mut done: Vec<Task> = state.with(|s| s.tasks())?.into_iter().filter(|t| t.is_done()).collect();
    done.sort_by_key(|t| std::cmp::Reverse(t.updated_at));
    done.truncate(200);
    Ok(done)
}

#[tauri::command]
fn new_task(title: String) -> Task {
    Task::new(title, Timestamp::now())
}

#[tauri::command]
fn save_task(app: AppHandle, state: State<App>, mut task: Task) -> CommandResult<Task> {
    task.title = task.title.trim().to_string();
    task.validate()?;
    let now = Timestamp::now();
    task.updated_at = now;
    state.with(|s| s.save(&task, now))?;
    changed(&app);
    Ok(task)
}

#[tauri::command]
fn priority_levels(state: State<App>) -> CommandResult<sachiva_core::priority::PriorityConfig> {
    state.with(|s| s.priority_levels())
}

#[tauri::command]
fn save_priority_levels(
    app: AppHandle,
    state: State<App>,
    config: sachiva_core::priority::PriorityConfig,
) -> CommandResult<sachiva_core::priority::PriorityConfig> {
    let config = state.with(|s| s.save_priority_levels(config, Timestamp::now()))?;
    changed(&app);
    Ok(config)
}

#[tauri::command]
fn set_importance(app: AppHandle, state: State<App>, id: String, level_id: String) -> CommandResult<()> {
    let now = Timestamp::now();
    state.with(|s| {
        if !s.priority_levels()?.levels.iter().any(|p| p.id == level_id) {
            return Err(sachiva_core::store::Error::Invalid("Choose an existing priority.".into()));
        }
        let mut task = s.task(&id)?;
        if task.priority_id() == level_id {
            return Ok(());
        }
        if let Some(builtin) = Importance::from_id(&level_id) {
            task.importance = builtin;
            task.priority_level = None;
        } else {
            task.importance = Importance::Normal;
            task.priority_level = Some(level_id);
        }
        task.updated_at = now;
        s.save(&task, now)
    })?;
    changed(&app);
    Ok(())
}

#[tauri::command]
fn suggest_priority(
    state: State<App>,
    title: String,
    exclude: Option<String>,
) -> CommandResult<Option<sachiva_core::store::priority_learning::PrioritySuggestion>> {
    state.with(|s| s.suggest_priority(&title, exclude.as_deref()))
}

#[tauri::command]
fn complete(app: AppHandle, state: State<App>, id: String) -> CommandResult<()> {
    let now = Timestamp::now();
    let moment = remind::current(&state, &id, now);
    state.with(|s| s.complete(&id, now, &state.tz))?;
    // The reminder it answers goes quiet on every device.
    remind::ack_current(&state, &id, moment, AckAction::Done, None);
    changed(&app);
    Ok(())
}

/// Put a finished job back on the list.
#[tauri::command]
fn reopen(app: AppHandle, state: State<App>, id: String) -> CommandResult<()> {
    let now = Timestamp::now();
    state.with(|s| {
        let mut t = s.task(&id)?;
        t.status = Status::Open;
        match &mut t.workflow {
            Some(sachiva_core::work::Workflow::Session { cancelled, .. }) => *cancelled = false,
            Some(sachiva_core::work::Workflow::Delivery { confirmed_at, .. }) => *confirmed_at = None,
            _ => {}
        }
        t.updated_at = now;
        s.save(&t, now)
    })?;
    changed(&app);
    Ok(())
}

#[tauri::command]
fn delete_task(app: AppHandle, state: State<App>, id: String) -> CommandResult<()> {
    state.with(|s| s.delete(&id, Timestamp::now()))?;
    changed(&app);
    Ok(())
}

#[tauri::command]
fn restore_task(app: AppHandle, state: State<App>, id: String) -> CommandResult<()> {
    state.with(|s| s.restore(&id, Timestamp::now()))?;
    changed(&app);
    Ok(())
}

#[tauri::command]
fn trash(state: State<App>) -> CommandResult<Vec<Trashed>> {
    state.with(|s| s.trash())
}

/// Undo the last change. Returns what was undone, or nothing.
#[tauri::command]
fn undo(app: AppHandle, state: State<App>) -> CommandResult<Option<String>> {
    let undone = state.with(|s| s.undo())?;
    changed(&app);
    Ok(undone.map(|u| u.label))
}

/// Quiet a job's reminders for `minutes`. "I'm on it" is 60.
#[tauri::command]
fn snooze(app: AppHandle, state: State<App>, id: String, minutes: i64) -> CommandResult<()> {
    if !(1..=60 * 24 * 14).contains(&minutes) {
        return Err("Snooze for between a minute and two weeks.".into());
    }
    let now = Timestamp::now();
    let until = now + SignedDuration::from_mins(minutes);
    let moment = remind::current(&state, &id, now);
    state.with(|s| {
        let mut t = s.task(&id)?;
        t.snoozed_until = Some(until);
        // Not an edit: keep updated_at so the quiet-after-edit rule is not reset.
        s.save(&t, now)
    })?;
    // Every device stays quiet until then, even if the job is edited elsewhere meanwhile.
    remind::ack_current(&state, &id, moment, AckAction::Snoozed, Some(until));
    changed(&app);
    Ok(())
}

#[tauri::command]
fn check_text(state: State<App>, text: String) -> Vec<Finding> {
    let year = Timestamp::now().to_zoned(state.tz.clone()).year();
    checker::check(&text, i32::from(year))
}

#[tauri::command]
fn get_settings(state: State<App>) -> reminders::Settings {
    state.settings()
}

#[tauri::command]
fn set_settings(app: AppHandle, state: State<App>, settings: reminders::Settings) -> CommandResult<()> {
    if settings.work_start >= settings.work_end {
        return Err("Working hours must start before they end.".into());
    }
    if !(1..=24 * 60).contains(&settings.repeat_every_min) || !(1..=24 * 60).contains(&settings.urgent_every_min) {
        return Err("Repeats must be between 1 minute and a day apart.".into());
    }
    if !(0..=24 * 60).contains(&settings.quiet_after_edit_min) {
        return Err("The quiet time after an edit can be at most a day.".into());
    }
    state.with(|s| s.set("reminders.settings", &settings))?;
    changed(&app);
    Ok(())
}

#[tauri::command]
fn alarm_access(app: AppHandle) -> CommandResult<AlarmAccess> {
    app.device().alarm_access().map_err(err)
}

#[tauri::command]
fn open_alarm_settings(app: AppHandle) -> CommandResult<()> {
    app.device().open_alarm_settings().map_err(err)
}

#[tauri::command]
fn open_battery_settings(app: AppHandle) -> CommandResult<()> {
    app.device().open_battery_settings().map_err(err)
}

/// Data changed: tell the UI and plan reminders again.
fn changed(app: &AppHandle) {
    let _ = app.emit("changed", ());
    share::poke(app);
    sync::poke(app);
    #[cfg(mobile)]
    remind::schedule_alarms(app);
}

#[cfg(mobile)]
fn create_channels(app: &AppHandle) {
    use tauri_plugin_notification::{Channel, Importance};
    let n = app.notification();
    let _ = n.create_channel(
        Channel::builder("reminders", "Reminders")
            .description("Coming up, due and overdue jobs")
            .importance(Importance::High)
            .build(),
    );
    let _ = n.create_channel(
        Channel::builder("urgent", "Urgent jobs")
            .description("Stays until you act on it, and repeats")
            .importance(Importance::High)
            .vibration(true)
            .lights(true)
            .build(),
    );
}

#[cfg(desktop)]
fn tray(app: &tauri::App) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    let open = MenuItem::with_id(app, "open", "Open Sachiva", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit (stops reminders)", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    let mut tray = TrayIconBuilder::with_id("main").tooltip("Sachiva").menu(&menu).show_menu_on_left_click(false);
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.on_menu_event(|app, e| match e.id.as_ref() {
        "open" => show(app),
        "quit" => {
            // Send what waits first, but never hold up quitting for long.
            sync::flush_before_exit(app, std::time::Duration::from_secs(5));
            app.exit(0)
        }
        _ => {}
    })
    .on_tray_icon_event(|tray, e| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            show(tray.app_handle());
        }
    })
    .build(app)?;
    Ok(())
}

/// Pairing links the system opens Sachiva with: at start and while it runs.
fn links(app: &AppHandle) {
    use tauri_plugin_deep_link::DeepLinkExt;
    // An AppImage or the Windows portable zip has no installer to tell the
    // system about `sachiva://`; register it from here. Installed packages
    // (NSIS, the Arch package, .deb) declare it themselves.
    #[cfg(desktop)]
    if matches!(update::install_kind(), update::InstallKind::AppImage | update::InstallKind::Portable) {
        let _ = app.deep_link().register_all();
    }
    if let Ok(Some(urls)) = app.deep_link().get_current()
        && let Some(url) = urls.first()
    {
        sync::opened(app, url.as_str());
    }
    let handle = app.clone();
    app.deep_link().on_open_url(move |event| {
        if let Some(url) = event.urls().first() {
            sync::opened(&handle, url.as_str());
            #[cfg(desktop)]
            show(&handle);
        }
    });
}

#[cfg(desktop)]
fn show(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // For scripts and release checks: answers without opening a window.
    if std::env::args().any(|a| a == "--version") {
        println!("Sachiva {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    let builder = tauri::Builder::default();
    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show(app)))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--hidden"]),
        ))
        .plugin(tauri_plugin_updater::Builder::new().build());
    builder
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_sachiva_device::init())
        // `sachiva://pair` links: a phone's camera scanning the Add a device
        // code, or a clicked link. On computers a second start hands its
        // link to the running Sachiva (single instance, above).
        .plugin(tauri_plugin_deep_link::init())
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            // The database is encrypted; keep the folder private too.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
            }
            let tz = TimeZone::try_system().unwrap_or(TimeZone::UTC);
            app.manage(ai::AiState::default());
            app.manage(sync::Sync::default());
            app.manage(sync::Opened::default());
            links(app.handle());
            app.manage(App {
                inner: Mutex::new(Inner { store: None, key: None, key_storage: None, problem: None, notice: None }),
                dir,
                tz,
            });
            let handle = app.handle().clone();
            app.state::<App>().unlock(&handle);
            // Refreshes the shared work log now and after changes; idle
            // until the user turns on the file or signs in to sync.
            share::start(&handle);
            // Syncs records in the background once signed in; idle before.
            sync::start(&handle);
            #[cfg(desktop)]
            {
                use tauri_plugin_autostart::ManagerExt;
                tray(app)?;
                // Start with the computer by default, so reminders keep coming.
                let state = app.state::<App>();
                if state.with(|s| s.get::<bool>("autostart.asked")).ok().flatten().is_none() {
                    let _ = app.autolaunch().enable();
                    let _ = state.with(|s| s.set("autostart.asked", &true));
                }
                if std::env::args().any(|a| a == "--hidden")
                    && let Some(w) = app.get_webview_window("main")
                {
                    let _ = w.hide();
                }
                remind::start(handle.clone());
            }
            #[cfg(mobile)]
            {
                // Android's notification plugin leaves an already-granted request
                // unresolved. Check first so reopening the app cannot stall setup.
                if !matches!(
                    handle.notification().permission_state(),
                    Ok(tauri_plugin_notification::PermissionState::Granted)
                ) {
                    let _ = handle.notification().request_permission();
                }
                create_channels(&handle);
                app.state::<App>().maintain();
                remind::schedule_alarms(&handle);
                remind::start(&handle);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window keeps Sachiva in the tray, so reminders still arrive.
            #[cfg(desktop)]
            match event {
                tauri::WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    let _ = window.hide();
                    sync::flush(window.app_handle());
                }
                tauri::WindowEvent::Focused(focused) => {
                    remind::used();
                    if *focused {
                        sync::resumed(window.app_handle());
                    }
                }
                _ => {}
            }
            #[cfg(mobile)]
            match event {
                tauri::WindowEvent::Suspended => {
                    sync::flush(window.app_handle());
                    remind::foreground(window.app_handle(), false);
                }
                tauri::WindowEvent::Resumed => {
                    sync::resumed(window.app_handle());
                    remind::foreground(window.app_handle(), true);
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            status,
            recovery_key,
            recovery_saved,
            unlock_with,
            get_dashboard,
            focus::focus_sessions,
            focus::start_focus,
            focus::stop_focus,
            worklog::work_log,
            worklog::work_log_catalogue,
            worklog::log_done,
            worklog::edit_work_log_text,
            worklog::fix_work_log,
            worklog::archive_work_log,
            worklog::work_log_totals,
            worklog::work_log_timeline,
            worklog::work_log_offers,
            worklog::add_work_log_offer,
            worklog::dismiss_work_log_offer,
            worklog::work_log_achievements,
            worklog::snooze_work_log_gap,
            worklog::get_friday_prompt,
            worklog::set_friday_prompt,
            worklog::friday_opens_log,
            review::work_log_topics,
            review::work_log_talk,
            review::work_log_stories,
            review::draft_work_log_story,
            review::save_work_log_story,
            review::answer_work_log_story,
            review::delete_work_log_story,
            review::work_log_months,
            review::get_work_log_bands,
            review::set_work_log_bands,
            review::work_log_pack,
            review::export_appraisal_pack,
            ai::get_ai_help,
            ai::set_ai_help,
            ai::ai_check,
            ai::ai_prepare,
            ai::ai_send,
            ai::ai_stop,
            ai::ai_cancel,
            ai::ai_sent_log,
            ai::clear_ai_sent_log,
            ai::accept_work_log_polish,
            share::share_status,
            share::share_pick_folder,
            share::share_write_now,
            share::share_keep_up_to_date,
            share::share_save_copy,
            sync::sync_status,
            sync::sync_sign_in,
            sync::sync_recovery,
            sync::sync_link,
            sync::sync_join_check,
            sync::sync_cancel_join,
            sync::sync_now,
            sync::sync_replaced,
            sync::sync_restore_replaced,
            sync::sync_dismiss_replaced,
            sync::sync_pull,
            sync::sync_first,
            sync::sync_devices,
            sync::sync_check,
            sync::sync_rename_device,
            sync::sync_open_tailscale,
            sync::sync_add_device,
            sync::sync_add_device_check,
            sync::sync_add_device_answer,
            sync::sync_add_device_close,
            sync::sync_opened_link,
            this_device,
            clinic::clinic_clashes,
            clinic::resolve_clinic_clash,
            sync::sync_sign_out,
            done_tasks,
            new_task,
            save_task,
            calendar::import_calendar,
            set_importance,
            priority_levels,
            save_priority_levels,
            suggest_priority,
            complete,
            reopen,
            delete_task,
            restore_task,
            trash,
            undo,
            snooze,
            check_text,
            get_settings,
            set_settings,
            remind::reminder_device,
            remind::set_reminder_device,
            remind::recent_reminders,
            remind::dismiss_reminder,
            setup_done,
            autostart,
            set_autostart,
            data::backups,
            data::backup_now,
            data::export_backup,
            data::pick_backup,
            data::inspect_backup,
            data::restore_backup,
            update::update_status,
            update::set_update_mode,
            update::check_update,
            update::install_update,
            update::rollback_plan,
            update::rollback,
            update::open_page,
            targets::counters,
            targets::add_count,
            targets::recent_counts,
            targets::waitlists,
            targets::new_waitlist,
            targets::save_waitlist,
            targets::get_figures,
            targets::save_figures,
            targets::preview_report,
            targets::export_report,
            clinic::clinic_data,
            clinic::clinic_summary,
            clinic::clinic_candidates,
            clinic::new_clinic_entry,
            clinic::new_clinic_slot,
            clinic::save_clinic_entry,
            clinic::save_clinic_slot,
            clinic::contact_clinic_entry,
            clinic::close_clinic_slot,
            work::work_data,
            work::new_workflow_task,
            work::create_template,
            work::archive_template,
            work::task_from_template,
            work::confirm_delivery,
            work::cancel_session,
            alarm_access,
            open_alarm_settings,
            open_battery_settings,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Sachiva");
}
