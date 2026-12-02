//! Work-log commands. Text passes the confidentiality checker before it is
//! saved: with findings and no choice yet, nothing is saved and the findings
//! go back so the user can mask them, keep the text as typed, or edit it.

use crate::{App, CommandResult, changed};
use sachiva_core::checker::Finding;
use sachiva_core::jiff::Timestamp;
use sachiva_core::worklog::friday::{self, Friday};
use sachiva_core::worklog::{self, Achievements, Catalogue, Choice, Entry, Filter, Offer, Totals, Week};
use serde::Serialize;
use tauri::{AppHandle, State};

/// The saved entry, or the checker's findings when nothing was saved.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogResult {
    entry: Option<Entry>,
    findings: Vec<Finding>,
}

fn screen(state: &App, text: &str, choice: Choice) -> Result<String, Vec<Finding>> {
    let year = Timestamp::now().to_zoned(state.tz.clone()).year();
    worklog::screen(text, choice, i32::from(year))
}

#[tauri::command]
pub fn work_log(state: State<App>) -> CommandResult<Vec<Entry>> {
    state.with(|s| s.work_log())
}

#[tauri::command]
pub fn work_log_catalogue() -> Catalogue {
    worklog::catalogue()
}

#[tauri::command]
pub fn log_done(app: AppHandle, state: State<App>, text: String, choice: Option<Choice>) -> CommandResult<LogResult> {
    let text = match screen(&state, &text, choice.unwrap_or_default()) {
        Ok(text) => text,
        Err(findings) => return Ok(LogResult { entry: None, findings }),
    };
    let entry = state.with(|s| s.log_done(&text, &state.tz, Timestamp::now()))?;
    changed(&app);
    Ok(LogResult { entry: Some(entry), findings: Vec::new() })
}

#[tauri::command]
pub fn edit_work_log_text(
    app: AppHandle,
    state: State<App>,
    id: String,
    revision: u32,
    text: String,
    choice: Option<Choice>,
) -> CommandResult<LogResult> {
    let text = match screen(&state, &text, choice.unwrap_or_default()) {
        Ok(text) => text,
        Err(findings) => return Ok(LogResult { entry: None, findings }),
    };
    let entry = state.with(|s| s.edit_work_log_text(&id, revision, &text, &state.tz, Timestamp::now()))?;
    changed(&app);
    Ok(LogResult { entry: Some(entry), findings: Vec::new() })
}

#[tauri::command]
pub fn fix_work_log(app: AppHandle, state: State<App>, entry: Entry) -> CommandResult<Entry> {
    let entry = state.with(|s| s.fix_work_log(&entry, &state.tz, Timestamp::now()))?;
    changed(&app);
    Ok(entry)
}

#[tauri::command]
pub fn archive_work_log(
    app: AppHandle,
    state: State<App>,
    id: String,
    revision: u32,
    archived: bool,
) -> CommandResult<Entry> {
    let entry = state.with(|s| s.archive_work_log(&id, revision, archived, Timestamp::now()))?;
    changed(&app);
    Ok(entry)
}

/// Totals for this week, this month and this year.
#[tauri::command]
pub fn work_log_totals(state: State<App>) -> CommandResult<Vec<Totals>> {
    state.with(|s| s.work_log_totals(&state.tz, Timestamp::now()))
}

/// Entries that pass the search and filters, by week, newest first.
#[tauri::command]
pub fn work_log_timeline(state: State<App>, filter: Filter) -> CommandResult<Vec<Week>> {
    state.with(|s| s.work_log_timeline(&filter))
}

/// "Add to log?" suggestions.
#[tauri::command]
pub fn work_log_offers(state: State<App>) -> CommandResult<Vec<Offer>> {
    state.with(|s| s.work_log_offers(&state.tz, Timestamp::now()))
}

/// Add a suggestion as an entry. Its words pass the checker first, like any
/// entry: with findings and no choice, nothing is saved.
#[tauri::command]
pub fn add_work_log_offer(
    app: AppHandle,
    state: State<App>,
    id: String,
    choice: Option<Choice>,
) -> CommandResult<LogResult> {
    let now = Timestamp::now();
    let offer = state.with(|s| s.work_log_offers(&state.tz, now))?.into_iter().find(|o| o.id == id);
    let offer = offer.ok_or("This suggestion is no longer there.")?;
    let text = match screen(&state, &offer.text, choice.unwrap_or_default()) {
        Ok(text) => text,
        Err(findings) => return Ok(LogResult { entry: None, findings }),
    };
    let entry = state.with(|s| s.add_work_log_offer(&id, &text, &state.tz, now))?;
    changed(&app);
    Ok(LogResult { entry: Some(entry), findings: Vec::new() })
}

/// Hide a suggestion for good.
#[tauri::command]
pub fn dismiss_work_log_offer(app: AppHandle, state: State<App>, id: String) -> CommandResult<()> {
    state.with(|s| s.dismiss_work_log_offer(&id, &state.tz, Timestamp::now()))?;
    changed(&app);
    Ok(())
}

/// Milestones reached, the nearest still to come, and at most one gap.
#[tauri::command]
pub fn work_log_achievements(state: State<App>) -> CommandResult<Achievements> {
    state.with(|s| s.work_log_achievements(&state.tz, Timestamp::now()))
}

/// Hide the gap suggestion for 30 days.
#[tauri::command]
pub fn snooze_work_log_gap(app: AppHandle, state: State<App>, id: String) -> CommandResult<()> {
    state.with(|s| s.snooze_work_log_gap(&id, &state.tz, Timestamp::now()))?;
    changed(&app);
    Ok(())
}

pub fn friday_prompt(state: &App) -> Friday {
    state.with(|s| s.get(friday::KEY)).ok().flatten().unwrap_or_default()
}

#[tauri::command]
pub fn get_friday_prompt(state: State<App>) -> Friday {
    friday_prompt(&state)
}

#[tauri::command]
pub fn set_friday_prompt(app: AppHandle, state: State<App>, prompt: Friday) -> CommandResult<()> {
    state.with(|s| s.set(friday::KEY, &prompt))?;
    changed(&app);
    Ok(())
}

/// Opening Sachiva soon after a Friday prompt goes to the Work log, once.
#[tauri::command]
pub fn friday_opens_log(app: AppHandle, state: State<App>) -> CommandResult<bool> {
    let now = Timestamp::now();
    let taken: Option<Timestamp> = state.with(|s| s.get(friday::TAKEN_KEY))?;
    match friday_prompt(&state).opens_log(now, taken, &state.tz) {
        Some(prompt) => {
            // Answered: this week's prompt stops on every device.
            state.with(|s| s.set(friday::TAKEN_KEY, &prompt))?;
            crate::sync::poke(&app);
            #[cfg(mobile)]
            crate::remind::schedule_alarms(&app);
            Ok(true)
        }
        None => Ok(false),
    }
}

/// The Friday prompt's words, with the number of "Add to log?" suggestions.
pub fn friday_message(state: &App) -> (String, String) {
    let offers = state.with(|s| s.work_log_offers(&state.tz, Timestamp::now())).map(|o| o.len()).unwrap_or(0);
    friday::message(offers)
}
