//! Optional AI help, on the desktop only. Off by default; when off, or on a
//! phone, the UI shows nothing of it and these commands refuse.
//!
//! Every request is prepared first: built from masked text and kept here
//! exactly as shown in the preview. Send sends that same request and
//! nothing else, notes it in "What was sent", and checks the reply in core.
//! Stop kills Claude Code or stops waiting on Ollama.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use sachiva_core::ai::ask::{self, Question};
use sachiva_core::ai::polish::{self, Refs, Suggestion};
use sachiva_core::ai::{self, Action, Prompt, Provider, Sent, Settings};
use sachiva_core::jiff::Timestamp;
use sachiva_core::store::review::Checked;
use sachiva_core::worklog::Choice;
use sachiva_core::worklog::star::{Part, Sentence, Story};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

use crate::{App, CommandResult, changed, err};

/// AI help exists only in the desktop app. On Android and iOS it is hidden
/// and every command here refuses.
pub const DESKTOP: bool = cfg!(desktop);

const MOBILE: &str = "AI help is only in the desktop app.";
const OFF: &str = "AI help is off. Turn it on in Settings first.";

/// What Claude Code said about itself.
#[cfg_attr(mobile, allow(dead_code))]
#[derive(Clone)]
struct ClaudeInfo {
    exe: std::path::PathBuf,
    version: String,
    schema: bool,
}

enum Subject {
    Polish { story: Box<Story>, refs: Refs },
    Entry { id: String },
    Story { id: String },
}

struct Prepared {
    token: String,
    prompt: Prompt,
    settings: Settings,
    #[cfg_attr(mobile, allow(dead_code))]
    claude: Option<ClaudeInfo>,
    subject: Subject,
}

#[derive(Default)]
pub struct AiState {
    prepared: Mutex<Option<Prepared>>,
    stop: Mutex<Option<Arc<AtomicBool>>>,
    claude: Mutex<Option<ClaudeInfo>>,
}

fn year(state: &App) -> i32 {
    i32::from(Timestamp::now().to_zoned(state.tz.clone()).year())
}

fn settings(state: &App) -> Settings {
    state.with(|s| s.ai_settings()).unwrap_or_default()
}

/// The settings, and whether AI help can show at all.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiHelp {
    available: bool,
    settings: Settings,
}

#[tauri::command]
pub fn get_ai_help(state: State<App>) -> AiHelp {
    let mut s = settings(&state);
    s.enabled = s.on(DESKTOP);
    AiHelp { available: DESKTOP, settings: s }
}

#[tauri::command]
pub fn set_ai_help(app: AppHandle, state: State<App>, settings: Settings) -> CommandResult<Settings> {
    if !DESKTOP {
        return Err(MOBILE.into());
    }
    let s = state.with(|s| s.set_ai_settings(settings))?;
    changed(&app);
    Ok(s)
}

/// Whether a provider can be used, in plain words.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    ready: bool,
    message: String,
    /// Ollama's installed models.
    models: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiCheck {
    claude: Found,
    ollama: Found,
}

#[cfg(desktop)]
fn find_claude() -> Result<ClaudeInfo, String> {
    use sachiva_core::ai::claude;
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(std::path::PathBuf::from);
    let exe = claude::find(std::env::var_os("PATH").as_deref(), home.as_deref()).ok_or(
        "Claude Code was not found on this computer. Install it from https://code.claude.com/docs/en/setup and sign \
         in, then check again.",
    )?;
    let dir = claude::Scratch::new().map_err(err)?;
    let (version, schema) = claude::about(&exe, &dir.0)?;
    Ok(ClaudeInfo { exe, version, schema })
}

#[cfg(mobile)]
fn find_claude() -> Result<ClaudeInfo, String> {
    Err(MOBILE.into())
}

/// The instructions exactly as Claude Code will get them.
#[cfg(desktop)]
fn claude_system(prompt: &Prompt, schema: bool) -> String {
    let args = sachiva_core::ai::claude::arguments(prompt, schema);
    args.iter().position(|a| a == "--system-prompt").and_then(|i| args.get(i + 1)).cloned().unwrap_or_default()
}

#[cfg(mobile)]
fn claude_system(prompt: &Prompt, _schema: bool) -> String {
    prompt.system.clone()
}

#[cfg(mobile)]
fn check_ollama(_: &Settings) -> Found {
    Found { ready: false, message: MOBILE.into(), models: Vec::new() }
}

#[cfg(desktop)]
fn check_ollama(s: &Settings) -> Found {
    use sachiva_core::ai::ollama;
    let fail = |message: String| Found { ready: false, message, models: Vec::new() };
    let addr = match ai::local_address(&s.ollama_host) {
        Ok(a) => a,
        Err(e) => return fail(e),
    };
    let models = match ollama::models(addr) {
        Ok(m) => m,
        Err(e) => return fail(e),
    };
    let (ready, message) = if models.is_empty() {
        (false, "Ollama is running, but has no models yet. To get a small one, run: ollama pull llama3.2:3b".to_owned())
    } else if s.ollama_model.is_empty() {
        (false, format!("Ollama is running with {} model(s). Choose one below.", models.len()))
    } else if !ollama::has_model(&models, &s.ollama_model) {
        let m = &s.ollama_model;
        (false, format!("Ollama is running, but {m} is not on this computer. To get it, run: ollama pull {m}"))
    } else {
        (true, format!("Ollama is running with {}.", s.ollama_model))
    };
    Found { ready, message, models }
}

/// Look for Claude Code and Ollama, and say plainly what was found.
#[tauri::command]
pub async fn ai_check(state: State<'_, App>, ai_state: State<'_, AiState>) -> CommandResult<AiCheck> {
    if !DESKTOP {
        return Err(MOBILE.into());
    }
    let s = settings(&state);
    let (claude, ollama) =
        tauri::async_runtime::spawn_blocking(move || (find_claude(), check_ollama(&s))).await.map_err(err)?;
    let claude = match claude {
        Ok(info) => {
            let message = format!(
                "Claude Code {} is ready. Sachiva runs it as you, with your own sign-in, and stores no key.",
                info.version
            );
            *ai_state.claude.lock().map_err(err)? = Some(info);
            Found { ready: true, message, models: Vec::new() }
        }
        Err(message) => Found { ready: false, message, models: Vec::new() },
    };
    Ok(AiCheck { claude, ollama })
}

/// What the user asked for.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Request {
    PolishStory { story_id: String },
    AskEntry { entry_id: String },
    AskStory { story_id: String },
}

/// The preview: exactly what will be sent, and where.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    token: String,
    action: Action,
    title: &'static str,
    provider: &'static str,
    model: String,
    system: String,
    message: String,
    /// The answer form. Claude Code (when it can) and Ollama take it as a
    /// separate setting; otherwise it is already in `system`.
    format: Option<String>,
}

/// Build a request from masked text and keep it for Send.
#[tauri::command]
pub async fn ai_prepare(
    state: State<'_, App>,
    ai_state: State<'_, AiState>,
    request: Request,
) -> CommandResult<Preview> {
    if !DESKTOP {
        return Err(MOBILE.into());
    }
    let settings = settings(&state);
    if !settings.on(DESKTOP) {
        return Err(OFF.into());
    }
    let y = year(&state);
    let (prompt, subject) = match request {
        Request::PolishStory { story_id } => {
            let story = state.with(|s| s.work_log_story(&story_id))?;
            let (p, refs) = polish::prompt(&story, y)?;
            (p, Subject::Polish { story: Box::new(story), refs })
        }
        Request::AskEntry { entry_id } => {
            let e = state.with(|s| s.work_log())?.into_iter().find(|e| e.id == entry_id);
            let e = e.ok_or("That entry is no longer there.")?;
            (ask::entry_prompt(&e, y), Subject::Entry { id: entry_id })
        }
        Request::AskStory { story_id } => {
            let story = state.with(|s| s.work_log_story(&story_id))?;
            (ask::story_prompt(&story, y), Subject::Story { id: story_id })
        }
    };
    let claude = if settings.provider == Provider::ClaudeCode {
        let known = ai_state.claude.lock().map_err(err)?.clone();
        match known {
            Some(c) => Some(c),
            None => {
                let found = tauri::async_runtime::spawn_blocking(find_claude).await.map_err(err)??;
                *ai_state.claude.lock().map_err(err)? = Some(found.clone());
                Some(found)
            }
        }
    } else {
        None
    };
    let schema_apart = claude.as_ref().is_none_or(|c| c.schema);
    let system = match &claude {
        Some(c) => claude_system(&prompt, c.schema),
        None => prompt.system.clone(),
    };
    let token = ai::token();
    let preview = Preview {
        token: token.clone(),
        action: prompt.action,
        title: prompt.action.label(),
        provider: settings.provider.label(),
        model: settings.model_label(),
        system,
        message: prompt.message.clone(),
        format: schema_apart.then(|| prompt.schema_text()),
    };
    *ai_state.prepared.lock().map_err(err)? = Some(Prepared { token, prompt, settings, claude, subject });
    Ok(preview)
}

/// What came back, after core's checks.
#[derive(Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Outcome {
    #[serde(rename_all = "camelCase")]
    Polish { story_id: String, revision: u32, suggestion: Box<Suggestion> },
    #[serde(rename_all = "camelCase")]
    Questions { entry_id: Option<String>, story_id: Option<String>, questions: Vec<Question> },
}

#[cfg(desktop)]
fn dispatch(p: &Prepared, stop: &Arc<AtomicBool>) -> Result<serde_json::Value, String> {
    use std::time::Duration;

    use sachiva_core::ai::{claude, ollama};
    let timeout = Duration::from_secs(u64::from(p.settings.timeout_secs));
    match p.settings.provider {
        Provider::ClaudeCode => {
            let c = p.claude.as_ref().ok_or("Claude Code was not found on this computer.")?;
            claude::ask(&c.exe, &p.prompt, c.schema, timeout, stop)
        }
        Provider::Ollama => {
            let addr = ai::local_address(&p.settings.ollama_host)?;
            ollama::ask(addr, &p.settings.ollama_model, &p.prompt, timeout, stop)
        }
    }
}

#[cfg(mobile)]
fn dispatch(_: &Prepared, _: &Arc<AtomicBool>) -> Result<serde_json::Value, String> {
    Err(MOBILE.into())
}

/// Send the prepared request, exactly as previewed.
#[tauri::command]
pub async fn ai_send(state: State<'_, App>, ai_state: State<'_, AiState>, token: String) -> CommandResult<Outcome> {
    if !DESKTOP {
        return Err(MOBILE.into());
    }
    let p = {
        let mut slot = ai_state.prepared.lock().map_err(err)?;
        match slot.take() {
            Some(p) if p.token == token => p,
            other => {
                *slot = other;
                return Err("This request is out of date. Open the preview again.".into());
            }
        }
    };
    if !settings(&state).on(DESKTOP) {
        return Err(OFF.into());
    }
    let stop = Arc::new(AtomicBool::new(false));
    *ai_state.stop.lock().map_err(err)? = Some(stop.clone());
    let sent = Sent {
        at: Timestamp::now(),
        action: p.prompt.action,
        provider: p.settings.provider,
        model: p.settings.model_label(),
        message: p.prompt.message.clone(),
    };
    state.with(|s| s.record_ai_sent(sent))?;
    let reply = tauri::async_runtime::spawn_blocking(move || {
        let r = dispatch(&p, &stop);
        (p, r)
    })
    .await
    .map_err(err);
    *ai_state.stop.lock().map_err(err)? = None;
    let (p, reply) = reply?;
    let value = reply?;
    let y = year(&state);
    match &p.subject {
        Subject::Polish { story, refs } => {
            let entries = state.with(|s| s.story_entries(story))?;
            let suggestion = polish::suggestion(story, &entries, refs, &value, y)?;
            Ok(Outcome::Polish {
                story_id: story.id.clone(),
                revision: story.revision,
                suggestion: Box::new(suggestion),
            })
        }
        Subject::Entry { id } => Ok(Outcome::Questions {
            entry_id: Some(id.clone()),
            story_id: None,
            questions: ask::questions(Action::AskEntry, &value)?,
        }),
        Subject::Story { id } => Ok(Outcome::Questions {
            entry_id: None,
            story_id: Some(id.clone()),
            questions: ask::questions(Action::AskStory, &value)?,
        }),
    }
}

/// Stop the request that is running, if any.
#[tauri::command]
pub fn ai_stop(ai_state: State<AiState>) -> CommandResult<()> {
    if let Some(s) = ai_state.stop.lock().map_err(err)?.as_ref() {
        s.store(true, Ordering::SeqCst);
    }
    Ok(())
}

/// Forget a preview the user cancelled.
#[tauri::command]
pub fn ai_cancel(ai_state: State<AiState>) -> CommandResult<()> {
    *ai_state.prepared.lock().map_err(err)? = None;
    Ok(())
}

#[tauri::command]
pub fn ai_sent_log(state: State<App>) -> CommandResult<Vec<Sent>> {
    state.with(|s| s.ai_sent())
}

#[tauri::command]
pub fn clear_ai_sent_log(state: State<App>) -> CommandResult<()> {
    state.with(|s| s.clear_ai_sent())
}

/// Accept one polished part of a story. It passes the checker like any
/// edit, the story becomes unconfirmed, and Undo puts the old words back.
#[tauri::command]
pub fn accept_work_log_polish(
    app: AppHandle,
    state: State<App>,
    id: String,
    revision: u32,
    part: Part,
    sentences: Vec<Sentence>,
    choice: Option<Choice>,
) -> CommandResult<Checked<Story>> {
    if !DESKTOP {
        return Err(MOBILE.into());
    }
    let out = state.with(|s| {
        s.accept_work_log_polish(
            &id,
            revision,
            part,
            sentences,
            choice.unwrap_or_default(),
            &state.tz,
            Timestamp::now(),
        )
    })?;
    if out.value.is_some() {
        changed(&app);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ai_help_is_desktop_only() {
        assert_eq!(DESKTOP, !cfg!(any(target_os = "android", target_os = "ios")));
        let on = Settings { enabled: true, ..Settings::default() };
        assert_eq!(on.on(DESKTOP), DESKTOP);
        assert!(!Settings::default().on(DESKTOP), "off by default");
    }
}
