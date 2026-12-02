//! Reminders on this device, kept in step with the others.
//!
//! - A reminder moment done, snoozed or dismissed on any device is an ack
//!   that syncs (`reminders::Ack`); every device skips it.
//! - "Remind on this device" (Always / Only when I'm using it / Never)
//!   stays on each device. Phones default to Always, computers to only when
//!   in use. A device that shares its data with no other device reminds
//!   always, whatever "when using" says: nothing else would remind.
//! - Desktop: a tick every 30 seconds fires the latest moment per job since
//!   the last tick. After a gap (asleep, closed, offline) it syncs first,
//!   so what was answered elsewhere is known, and never fires a moment at
//!   or before the last tick.
//! - Android: the next days' moments are exact alarms. They are planned
//!   again after every change, every sync that brought changes, on resume,
//!   and every 15 minutes while Sachiva is running. A moment answered on
//!   another device is taken off the screen.

use sachiva_core::jiff::tz::TimeZone;
use sachiva_core::jiff::{SignedDuration, Timestamp};
use sachiva_core::model::Task;
use sachiva_core::reminders::{self, Ack, AckAction, DEVICE_KEY, OnDevice, Reminder};
use sachiva_core::store::Store;
use serde::Serialize;
use tauri::{AppHandle, State};

use crate::{App, CommandResult, changed};

/// "Recent reminders" on the dashboard: moments in the last hour.
const RECENT_MIN: i64 = 60;

/// Every reminder moment in `(from, to]` (jobs, targets behind pace, clinic
/// slots), with moments answered on any device left out, earliest first.
pub fn planned_in(
    store: &Store,
    from: Timestamp,
    to: Timestamp,
    tz: &TimeZone,
) -> sachiva_core::store::Result<Vec<Reminder>> {
    let settings: reminders::Settings = store.get("reminders.settings")?.unwrap_or_default();
    let acks = store.reminder_acks()?;
    let tasks: Vec<Task> = store.tasks()?.iter().map(|t| reminders::with_acks(t, &acks)).collect();
    let levels = store.priority_levels()?;
    let mut all: Vec<Reminder> = sachiva_core::priority::rank_with_levels(&tasks, to, &levels)
        .into_iter()
        .flat_map(|(t, p)| reminders::between(t, &p, from, to, &settings, tz))
        .collect();
    // A month back covers the longest period a target counts over.
    let counts = store.counts_since(from - SignedDuration::from_hours(24 * 32))?;
    for t in tasks.iter().filter(|t| !t.is_done()) {
        let mine: Vec<_> = counts.iter().filter(|c| c.task_id == t.id).cloned().collect();
        all.extend(reminders::pace(t, &mine, from, to, &settings, tz));
    }
    let lists = store.waitlists()?;
    for slot in store.clinic_slots()? {
        let name = lists.iter().find(|l| l.id == slot.list_id).map_or("Clinic", |l| l.name.as_str());
        all.extend(sachiva_core::clinic::reminders(&slot, name, from, to, &settings, tz));
    }
    let mut all = reminders::unacked(all, &acks);
    all.sort_by_key(|r| r.at);
    Ok(all)
}

/// The latest unanswered moment per job in `(from, to]`.
pub fn due_in(
    store: &Store,
    from: Timestamp,
    to: Timestamp,
    tz: &TimeZone,
) -> sachiva_core::store::Result<Vec<Reminder>> {
    let mut latest: Vec<Reminder> = Vec::new();
    for r in planned_in(store, from, to, tz)?.into_iter().rev() {
        if !latest.iter().any(|d| d.task_id == r.task_id) {
            latest.push(r);
        }
    }
    latest.reverse();
    Ok(latest)
}

/// The moment of `task_id` that reminded last (in the past day), if any:
/// the one an answer now is about.
pub fn current_in(store: &Store, task_id: &str, now: Timestamp, tz: &TimeZone) -> Option<Timestamp> {
    let from = now - SignedDuration::from_hours(reminders::CATCH_UP_HOURS);
    due_in(store, from, now, tz).ok()?.into_iter().find(|r| r.task_id == task_id).map(|r| r.at)
}

/// Answer the moment of `task_id` that reminded last, if there is one.
pub fn ack_current(state: &App, task_id: &str, moment: Option<Timestamp>, action: AckAction, until: Option<Timestamp>) {
    if let Some(moment) = moment {
        let now = Timestamp::now();
        let _ = state.with(|s| s.ack_reminder(&Ack::new(task_id, moment, action, until, now)));
    }
}

pub fn current(state: &App, task_id: &str, now: Timestamp) -> Option<Timestamp> {
    state.with(|s| Ok(current_in(s, task_id, now, &state.tz))).ok().flatten()
}

/// This device's "Remind on this device".
pub fn rule(state: &App) -> OnDevice {
    state.with(|s| s.get::<OnDevice>(DEVICE_KEY)).ok().flatten().unwrap_or(OnDevice::default_for(cfg!(mobile)))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceRule {
    pub rule: OnDevice,
    /// This kind of device's default.
    pub default: OnDevice,
    /// No other device shares this data, so "when using" reminds always.
    pub only_device: bool,
}

#[tauri::command]
pub fn reminder_device(app: AppHandle, state: State<App>) -> DeviceRule {
    DeviceRule {
        rule: rule(&state),
        default: OnDevice::default_for(cfg!(mobile)),
        only_device: !crate::sync::other_devices(&app),
    }
}

#[tauri::command]
pub fn set_reminder_device(app: AppHandle, state: State<App>, rule: OnDevice) -> CommandResult<()> {
    state.with(|s| s.set(DEVICE_KEY, &rule))?;
    #[cfg(mobile)]
    schedule_alarms(&app);
    #[cfg(desktop)]
    let _ = app;
    Ok(())
}

/// Reminders that came in the last hour and are not answered yet, the
/// latest per job, newest first: dismissing one quiets it on every device.
#[tauri::command]
pub fn recent_reminders(state: State<App>) -> CommandResult<Vec<Reminder>> {
    let now = Timestamp::now();
    let mut v = state.with(|s| due_in(s, now - SignedDuration::from_mins(RECENT_MIN), now, &state.tz))?;
    v.reverse();
    Ok(v)
}

/// Dismiss one reminder moment, here and on every device.
#[tauri::command]
pub fn dismiss_reminder(app: AppHandle, state: State<App>, task_id: String, at: Timestamp) -> CommandResult<()> {
    let now = Timestamp::now();
    if at > now {
        return Err("That reminder has not come yet.".into());
    }
    state.with(|s| s.ack_reminder(&Ack::new(&task_id, at, AckAction::Dismissed, None, now)))?;
    changed(&app);
    Ok(())
}

// ---- Desktop ----

#[cfg(desktop)]
mod desktop {
    use std::sync::atomic::{AtomicI64, Ordering};

    use tauri::Manager;
    use tauri_plugin_notification::NotificationExt;

    use super::*;

    /// When the window last had focus (Unix seconds; 0 for never).
    static LAST_USED: AtomicI64 = AtomicI64::new(0);

    /// The window gained or lost focus: it was in use until now.
    pub fn used() {
        LAST_USED.store(Timestamp::now().as_second(), Ordering::Relaxed);
    }

    /// In use: Sachiva's window has focus, or had it in the last
    /// [`reminders::IN_USE_MIN`] minutes. (The computer's own idle time is
    /// not read: there is no simple, permission-free way on every desktop.)
    fn using(app: &AppHandle) -> bool {
        let focused = app.get_webview_window("main").and_then(|w| w.is_focused().ok()).unwrap_or(false);
        if focused {
            used();
        }
        let last = LAST_USED.load(Ordering::Relaxed);
        let last = (last > 0).then(|| Timestamp::from_second(last).ok()).flatten();
        reminders::in_use(focused, last, Timestamp::now())
    }

    fn fires_here(app: &AppHandle, state: &App) -> bool {
        match rule(state) {
            OnDevice::Always => true,
            OnDevice::Never => false,
            r => r.fires(using(app), !crate::sync::other_devices(app)),
        }
    }

    /// Every 30 seconds: daily upkeep, then the reminders due since the
    /// last tick. After a gap it syncs first (at most 10 seconds).
    pub fn start(app: AppHandle) {
        std::thread::spawn(move || {
            loop {
                let state = app.state::<App>();
                state.maintain();
                let last: Option<Timestamp> = state.with(|s| s.get("reminders.lastTick")).ok().flatten();
                if reminders::sync_first(last, Timestamp::now()) {
                    crate::sync::sync_waiting(&app, std::time::Duration::from_secs(10));
                }
                let now = Timestamp::now();
                let from = reminders::tick_from(last, now);
                if fires_here(&app, &state) {
                    let due = state.with(|s| due_in(s, from, now, &state.tz)).unwrap_or_default();
                    for r in due {
                        let title = if r.urgent { format!("Urgent · {}", r.title) } else { r.title.clone() };
                        let _ = app.notification().builder().title(title).body(r.body).show();
                    }
                    // The optional Friday prompt: nothing when it is off or
                    // was answered on any device.
                    let taken: Option<Timestamp> =
                        state.with(|s| s.get(sachiva_core::worklog::friday::TAKEN_KEY)).ok().flatten();
                    if !crate::worklog::friday_prompt(&state).due(from, now, taken, &state.tz).is_empty() {
                        let (title, body) = crate::worklog::friday_message(&state);
                        let _ = app.notification().builder().title(title).body(body).show();
                    }
                }
                let _ = state.with(|s| s.set("reminders.lastTick", &now));
                std::thread::sleep(std::time::Duration::from_secs(30));
            }
        });
    }
}

#[cfg(desktop)]
pub use desktop::{start, used};

// ---- Android ----

#[cfg(mobile)]
mod mobile {
    use std::sync::atomic::{AtomicBool, Ordering};

    use tauri::Manager;
    use tauri_plugin_notification::{NotificationExt, Schedule};

    use super::*;

    /// Sachiva is on screen.
    static FOREGROUND: AtomicBool = AtomicBool::new(true);
    const DAYS: i64 = 3;
    const MAX: usize = 400;
    const FRIDAY_ID: i32 = 998;
    const KEEP_GOING_ID: i32 = 999;
    /// Plan again this often while Sachiva is running.
    const EVERY: std::time::Duration = std::time::Duration::from_secs(15 * 60);

    /// The app came to the front or went behind: plan again (off the UI
    /// thread). "When using" plans alarms only while on screen.
    pub fn foreground(app: &AppHandle, on: bool) {
        FOREGROUND.store(on, Ordering::Relaxed);
        let app = app.clone();
        std::thread::spawn(move || schedule_alarms(&app));
    }

    /// Plan again every 15 minutes while the app runs, so answers and
    /// changes from other devices reach the alarms even with no sync.
    /// (When Android stops Sachiva, the "Open Sachiva" nudge remains.)
    pub fn start(app: &AppHandle) {
        let app = app.clone();
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(EVERY);
                schedule_alarms(&app);
            }
        });
    }

    /// Hand the next days' reminders to the system as exact alarms, and take
    /// off the screen any moment answered on another device.
    pub fn schedule_alarms(app: &AppHandle) {
        let state = app.state::<App>();
        let now = Timestamp::now();
        let tz = &state.tz;
        let to = now + SignedDuration::from_hours(24 * DAYS);
        let Ok(mut all) = state.with(|s| planned_in(s, now, to, tz)) else { return };
        all.truncate(MAX);
        let old: Vec<i32> = state.with(|s| s.get("reminders.scheduled")).ok().flatten().unwrap_or_default();
        let _ = app.notification().cancel(old);

        // Answered elsewhere: off the screen here too.
        let recent = now - SignedDuration::from_hours(24 * DAYS);
        let mut gone: Vec<i32> = state
            .with(|s| s.reminder_acks())
            .unwrap_or_default()
            .iter()
            .filter(|a| a.moment > recent && a.moment <= now)
            .map(|a| reminders::alarm_id(&a.task_id, a.moment))
            .collect();
        let prompt = crate::worklog::friday_prompt(&state);
        let taken: Option<Timestamp> = state.with(|s| s.get(sachiva_core::worklog::friday::TAKEN_KEY)).ok().flatten();
        if prompt.answered(now, taken, tz) {
            gone.push(FRIDAY_ID);
        }
        if !gone.is_empty() {
            let _ = app.notification().remove_active(gone);
        }

        let only = !crate::sync::other_devices(app);
        if !rule(&state).fires(FOREGROUND.load(Ordering::Relaxed), only) {
            let _ = state.with(|s| s.set("reminders.scheduled", &Vec::<i32>::new()));
            return;
        }

        let at = |t: Timestamp| time::OffsetDateTime::from_unix_timestamp(t.as_second()).ok();
        let mut ids = Vec::new();
        for r in &all {
            let Some(date) = at(r.at) else { continue };
            let id = reminders::alarm_id(&r.task_id, r.at);
            if ids.contains(&id) {
                continue;
            }
            let mut b = app
                .notification()
                .builder()
                .id(id)
                .title(&r.title)
                .body(&r.body)
                .channel_id(if r.urgent { "urgent" } else { "reminders" })
                .schedule(Schedule::At { date, repeating: false, allow_while_idle: true });
            if r.urgent {
                b = b.ongoing();
            } else {
                b = b.auto_cancel();
            }
            if b.show().is_ok() {
                ids.push(id);
            }
        }
        // The optional Friday prompt, planned up to a week ahead. Off means none.
        if let Some(date) =
            prompt.due(now, now + SignedDuration::from_hours(24 * 8), taken, tz).first().and_then(|t| at(*t))
        {
            let (title, body) = crate::worklog::friday_message(&state);
            let shown = app
                .notification()
                .builder()
                .id(FRIDAY_ID)
                .title(title)
                .body(body)
                .channel_id("reminders")
                .auto_cancel()
                .schedule(Schedule::At { date, repeating: false, allow_while_idle: true })
                .show();
            if shown.is_ok() {
                ids.push(FRIDAY_ID);
            }
        }
        // Alarms are planned only a few days ahead: a nudge to open the app keeps them going.
        let open_work = state
            .with(|s| {
                Ok(s.tasks()?.iter().any(|t| !t.is_done())
                    || s.clinic_slots()?.iter().any(|s| s.state == sachiva_core::clinic::SlotState::Open))
            })
            .unwrap_or(false);
        if open_work && let Some(date) = at(now + SignedDuration::from_hours(24 * DAYS - 2)) {
            let _ = app
                .notification()
                .builder()
                .id(KEEP_GOING_ID)
                .title("Open Sachiva to keep reminders coming")
                .body("Reminders are planned a few days ahead. Opening the app plans the next days.")
                .channel_id("reminders")
                .schedule(Schedule::At { date, repeating: false, allow_while_idle: true })
                .show();
            ids.push(KEEP_GOING_ID);
        }
        let _ = state.with(|s| s.set("reminders.scheduled", &ids));
    }
}

#[cfg(mobile)]
pub use mobile::{foreground, schedule_alarms, start};
