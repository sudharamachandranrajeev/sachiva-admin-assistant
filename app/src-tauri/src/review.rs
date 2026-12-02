//! "Talk about this", STAR stories, the monthly roll-up and the appraisal
//! pack. Stories pass the checker in core before they are saved (Check,
//! Mask or Keep, as with Log done); the pack is checked again and masked
//! as a whole before it is written.

use sachiva_core::jiff::Timestamp;
use sachiva_core::jiff::civil::Date;
use sachiva_core::store::review::Checked;
use sachiva_core::worklog::Choice;
use sachiva_core::worklog::review::{Bands, Month, Pack};
use sachiva_core::worklog::star::{Answer, Story};
use sachiva_core::worklog::talk::{Talk, Topics};
use sachiva_export::pack;
use sachiva_export::text::{DocFormat, export_doc};
use serde::Serialize;
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_fs::{FsExt, OpenOptions};

use crate::{App, CommandResult, changed, err};

fn now() -> Timestamp {
    Timestamp::now()
}

#[tauri::command]
pub fn work_log_topics(state: State<App>) -> CommandResult<Topics> {
    state.with(|s| s.work_log_topics())
}

#[tauri::command]
pub fn work_log_talk(state: State<App>, topic: String) -> CommandResult<Talk> {
    state.with(|s| s.work_log_talk(&topic))
}

#[tauri::command]
pub fn work_log_stories(state: State<App>) -> CommandResult<Vec<Story>> {
    state.with(|s| s.work_log_stories())
}

#[tauri::command]
pub fn draft_work_log_story(
    app: AppHandle,
    state: State<App>,
    entry_ids: Vec<String>,
    choice: Option<Choice>,
) -> CommandResult<Checked<Story>> {
    let out = state.with(|s| s.draft_work_log_story(&entry_ids, choice.unwrap_or_default(), &state.tz, now()))?;
    if out.value.is_some() {
        changed(&app);
    }
    Ok(out)
}

#[tauri::command]
pub fn save_work_log_story(
    app: AppHandle,
    state: State<App>,
    story: Story,
    choice: Option<Choice>,
) -> CommandResult<Checked<Story>> {
    let out = state.with(|s| s.save_work_log_story(&story, choice.unwrap_or_default(), &state.tz, now()))?;
    if out.value.is_some() {
        changed(&app);
    }
    Ok(out)
}

#[tauri::command]
pub fn answer_work_log_story(
    app: AppHandle,
    state: State<App>,
    id: String,
    revision: u32,
    question: String,
    answer: Answer,
    choice: Option<Choice>,
) -> CommandResult<Checked<Story>> {
    let out = state.with(|s| {
        s.answer_work_log_story(&id, revision, &question, answer, choice.unwrap_or_default(), &state.tz, now())
    })?;
    if out.value.is_some() {
        changed(&app);
    }
    Ok(out)
}

#[tauri::command]
pub fn delete_work_log_story(app: AppHandle, state: State<App>, id: String, revision: u32) -> CommandResult<()> {
    state.with(|s| s.delete_work_log_story(&id, revision, now()))?;
    changed(&app);
    Ok(())
}

#[tauri::command]
pub fn work_log_months(state: State<App>) -> CommandResult<Vec<Month>> {
    state.with(|s| s.work_log_months())
}

#[tauri::command]
pub fn get_work_log_bands(state: State<App>) -> CommandResult<Bands> {
    state.with(|s| s.work_log_bands())
}

#[tauri::command]
pub fn set_work_log_bands(
    app: AppHandle,
    state: State<App>,
    bands: Bands,
    choice: Option<Choice>,
) -> CommandResult<Checked<Bands>> {
    let out = state.with(|s| s.set_work_log_bands(bands, choice.unwrap_or_default(), &state.tz, now()))?;
    if out.value.is_some() {
        changed(&app);
    }
    Ok(out)
}

#[tauri::command]
pub fn work_log_pack(state: State<App>, from: Option<Date>, to: Option<Date>) -> CommandResult<Pack> {
    state.with(|s| s.work_log_pack(from, to, &state.tz, now()))
}

/// Whether the pack was saved, and how many pieces of text the checker
/// masked before it was written.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackSaved {
    saved: bool,
    masked: usize,
}

/// Build the pack, mask what the checker finds, then ask where to save it.
#[tauri::command]
pub async fn export_appraisal_pack(
    app: AppHandle,
    state: State<'_, App>,
    from: Option<Date>,
    to: Option<Date>,
    format: DocFormat,
) -> CommandResult<PackSaved> {
    let today = now().to_zoned(state.tz.clone()).date();
    let p = state.with(|s| s.work_log_pack(from, to, &state.tz, now()))?;
    let mut doc = pack::document(&p, today);
    let masked = doc.screen(i32::from(today.year()));
    let ext = format.extension();
    let name = format!("sachiva-appraisal-pack-{}.{ext}", today);
    let label = match format {
        DocFormat::Markdown => "Markdown (.md)",
        DocFormat::Docx => "Document (.docx)",
        DocFormat::Pdf => "PDF (.pdf)",
    };
    let dialog = app.dialog().file().set_file_name(&name).add_filter(label, &[ext]);
    let Some(target) = tauri::async_runtime::spawn_blocking(move || dialog.blocking_save_file()).await.map_err(err)?
    else {
        return Ok(PackSaved { saved: false, masked });
    };
    let bytes =
        tauri::async_runtime::spawn_blocking(move || export_doc(&doc, format)).await.map_err(err)?.map_err(err)?;
    let written = (|| -> std::io::Result<()> {
        use std::io::Write;
        let mut out = app.fs().open(target, OpenOptions::new().write(true).create(true).truncate(true).clone())?;
        out.write_all(&bytes)?;
        out.sync_all()
    })();
    written.map_err(|e| format!("The pack could not be saved there ({e})."))?;
    Ok(PackSaved { saved: true, masked })
}
