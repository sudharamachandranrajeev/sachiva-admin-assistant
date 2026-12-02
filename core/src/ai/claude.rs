//! The user's own Claude Code, run in print mode (`claude -p`), the same
//! way Udyoga does. Sachiva never signs in, never reads or stores a key or
//! token, and never passes `--bare`: Claude Code uses its own sign-in.
//!
//! It runs with an argument list (no shell), in an empty temporary folder,
//! with no tools, no MCP servers, only project settings (and the folder is
//! empty) and no saved session. The message goes in on standard input. A
//! request is stopped after its timeout or when the user presses Stop.

use std::ffi::OsStr;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::{NOT_IN_FORM, Prompt, json_in};

/// Largest reply read, in bytes.
const MAX_OUTPUT: u64 = 4 * 1024 * 1024;

/// Where Claude Code is, looking along `path` (the PATH variable) and then
/// in the places its installer uses under `home`.
pub fn find(path: Option<&OsStr>, home: Option<&Path>) -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) { &["claude.exe", "claude.cmd"] } else { &["claude"] };
    let mut dirs: Vec<PathBuf> = path.map(|p| std::env::split_paths(p).collect()).unwrap_or_default();
    if let Some(h) = home {
        dirs.push(h.join(".local").join("bin"));
        dirs.push(h.join(".claude").join("local"));
    }
    dirs.iter().flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| runnable(p))
}

fn runnable(p: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(p) else { return false };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

/// The arguments for one request. With `schema` the answer form goes to
/// `--json-schema`; without (an older Claude Code), it is added to the
/// instructions instead.
pub fn arguments(prompt: &Prompt, schema: bool) -> Vec<String> {
    let system = if schema {
        prompt.system.clone()
    } else {
        format!(
            "{}\n\nAnswer with one JSON object that matches this JSON Schema:\n{}",
            prompt.system,
            prompt.schema_text()
        )
    };
    let mut args: Vec<String> =
        ["-p", "--output-format", "json", "--system-prompt"].into_iter().map(String::from).collect();
    args.push(system);
    if schema {
        args.push("--json-schema".into());
        args.push(prompt.schema_text());
    }
    for a in ["--tools", "", "--no-session-persistence", "--strict-mcp-config", "--setting-sources", "project"] {
        args.push(a.into());
    }
    args
}

/// Why a run did not give an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// It could not be started.
    NotStarted(String),
    TimedOut,
    /// The user pressed Stop.
    Stopped,
}

impl Failure {
    pub fn message(&self) -> String {
        match self {
            Failure::NotStarted(why) => format!("Claude Code could not be started ({why})."),
            Failure::TimedOut => {
                "Claude Code took too long, so Sachiva stopped it. Try again, or allow more time in Settings.".into()
            }
            Failure::Stopped => "Stopped. Nothing was used.".into(),
        }
    }
}

/// What came back from a finished run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

fn read_all(r: impl Read + Send + 'static) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = r.take(MAX_OUTPUT).read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    })
}

/// Run `exe` with `args` (no shell) in `dir`, writing `input` to its
/// standard input. It is killed after `timeout`, or as soon as `stop` is
/// set.
pub fn run(
    exe: &Path,
    args: &[String],
    input: &str,
    dir: &Path,
    timeout: Duration,
    stop: &Arc<AtomicBool>,
) -> Result<Output, Failure> {
    let mut tries = 0;
    let mut child = loop {
        let spawned = Command::new(exe)
            .args(args)
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        match spawned {
            Ok(c) => break c,
            // "Text file busy": the program was only just written. Try again.
            Err(e) if e.raw_os_error() == Some(26) && cfg!(unix) && tries < 10 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(Failure::NotStarted(e.to_string())),
        }
    };
    let input = input.to_owned();
    let mut stdin = child.stdin.take();
    let writer = std::thread::spawn(move || {
        if let Some(s) = stdin.as_mut() {
            let _ = s.write_all(input.as_bytes());
        }
        drop(stdin);
    });
    let out = child.stdout.take().map(read_all);
    let err = child.stderr.take().map(read_all);
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Ok(s),
            Ok(None) => {}
            Err(e) => break Err(Failure::NotStarted(e.to_string())),
        }
        let why = if stop.load(Ordering::SeqCst) {
            Some(Failure::Stopped)
        } else if started.elapsed() >= timeout {
            Some(Failure::TimedOut)
        } else {
            None
        };
        if let Some(f) = why {
            let _ = child.kill();
            let _ = child.wait();
            break Err(f);
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    // On a timeout or Stop, the readers are left to finish by themselves:
    // a child process of the killed one may still hold the pipes open.
    let status = status?;
    let _ = writer.join();
    let stdout = out.map(|h| h.join().unwrap_or_default()).unwrap_or_default();
    let stderr = err.map(|h| h.join().unwrap_or_default()).unwrap_or_default();
    Ok(Output { code: status.code(), stdout, stderr })
}

fn last_line(s: &str) -> &str {
    s.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("")
}

/// The answer in Claude Code's JSON result: its structured output, or the
/// JSON in its text. Anything else is refused with a plain message.
pub fn answer(out: &Output) -> Result<serde_json::Value, String> {
    let envelope = out
        .stdout
        .lines()
        .rev()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l.trim()).ok())
        .find(|v| v.get("type").and_then(|t| t.as_str()) == Some("result"))
        .or_else(|| serde_json::from_str::<serde_json::Value>(out.stdout.trim()).ok().filter(|v| v.is_object()));
    let Some(env) = envelope else {
        let why = last_line(&out.stderr);
        let lower = why.to_lowercase();
        if ["log in", "login", "sign in", "auth"].iter().any(|w| lower.contains(w)) {
            return Err("Claude Code is not signed in. Open a terminal, run claude and sign in, then try again.".into());
        }
        if out.code.is_some_and(|c| c != 0) && !why.is_empty() {
            return Err(format!("Claude Code stopped: {why}"));
        }
        return Err(NOT_IN_FORM.into());
    };
    let said = env.get("result").and_then(|r| r.as_str()).unwrap_or_default();
    let failed = env.get("is_error").and_then(|e| e.as_bool()).unwrap_or(false)
        || env.get("subtype").and_then(|s| s.as_str()).is_some_and(|s| s != "success");
    if failed {
        if said.to_lowercase().contains("limit") {
            return Err(format!("Your Claude plan's usage limit is reached for now. {said}").trim().to_owned());
        }
        return Err(format!(
            "Claude Code could not finish: {}",
            if said.is_empty() { "no reason given" } else { said }
        ));
    }
    if let Some(v) = env.get("structured_output").filter(|v| v.is_object()) {
        return Ok(v.clone());
    }
    json_in(said).ok_or_else(|| NOT_IN_FORM.to_string())
}

/// What `claude --version` and `claude --help` say: the version, and
/// whether this Claude Code takes `--json-schema`.
pub fn about(exe: &Path, dir: &Path) -> Result<(String, bool), String> {
    let stop = Arc::new(AtomicBool::new(false));
    let t = Duration::from_secs(15);
    let v = run(exe, &["--version".into()], "", dir, t, &stop).map_err(|f| f.message())?;
    if v.code != Some(0) {
        return Err(format!("Claude Code did not say its version ({}).", last_line(&v.stderr)));
    }
    let help = run(exe, &["--help".into()], "", dir, t, &stop).map(|o| o.stdout).unwrap_or_default();
    Ok((last_line(&v.stdout).to_owned(), help.contains("--json-schema")))
}

/// A fresh empty folder for one run, removed when dropped.
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new() -> std::io::Result<Scratch> {
        let p = std::env::temp_dir().join(format!("sachiva-ai-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir(&p)?;
        Ok(Scratch(p))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Send one request and return the JSON answer, unchecked.
pub fn ask(
    exe: &Path,
    prompt: &Prompt,
    schema: bool,
    timeout: Duration,
    stop: &Arc<AtomicBool>,
) -> Result<serde_json::Value, String> {
    let dir = Scratch::new().map_err(|e| format!("Sachiva could not make a working folder ({e})."))?;
    let out = run(exe, &arguments(prompt, schema), &prompt.message, &dir.0, timeout, stop).map_err(|f| f.message())?;
    answer(&out)
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::ai::Action;

    /// A stand-in `claude` in its own folder: a shell script with `body`.
    fn fake(body: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("claude");
        std::fs::write(&exe, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        (dir, exe)
    }

    fn prompt() -> Prompt {
        Prompt {
            action: Action::AskEntry,
            system: "Be brief.".into(),
            message: "Work-log entry:\nChased 2 POs".into(),
            schema: serde_json::json!({"type": "object"}),
        }
    }

    fn no_stop() -> Arc<AtomicBool> {
        Arc::new(AtomicBool::new(false))
    }

    #[test]
    fn claude_is_found_on_the_given_path_only() {
        let (dir, exe) = fake("exit 0");
        let path = std::env::join_paths([Path::new("/nonexistent-sachiva"), dir.path()]).unwrap();
        assert_eq!(find(Some(&path), None), Some(exe));
        let empty = tempfile::tempdir().unwrap();
        assert_eq!(find(Some(empty.path().as_os_str()), None), None);
        assert_eq!(find(None, Some(empty.path())), None);
    }

    #[test]
    fn arguments_are_a_list_without_bare_and_with_no_tools() {
        let a = arguments(&prompt(), true);
        assert_eq!(&a[..3], ["-p", "--output-format", "json"]);
        assert!(!a.iter().any(|x| x == "--bare"));
        assert!(a.windows(2).any(|w| w[0] == "--json-schema" && w[1] == "{\"type\":\"object\"}"));
        assert!(a.windows(2).any(|w| w[0] == "--tools" && w[1].is_empty()));
        assert!(!a.iter().any(|x| x.contains("Chased")), "the message goes on standard input");
        let old = arguments(&prompt(), false);
        assert!(!old.iter().any(|x| x == "--json-schema"));
        assert!(old[4].contains("matches this JSON Schema"));
    }

    #[test]
    fn a_fake_claude_answers_through_the_process_path() {
        // It checks it got -p and the message on stdin, then answers as
        // Claude Code does with --output-format json.
        let (_dir, exe) = fake(
            r#"[ "$1" = "-p" ] || exit 3
read -r first
[ "$first" = "Work-log entry:" ] || exit 4
echo '{"type":"result","subtype":"success","is_error":false,"result":"","structured_output":{"questions":[{"text":"What changed?"}]}}'"#,
        );
        let v = ask(&exe, &prompt(), true, Duration::from_secs(20), &no_stop()).unwrap();
        assert_eq!(v["questions"][0]["text"], "What changed?");
    }

    #[test]
    fn json_in_the_text_is_used_when_there_is_no_structured_output() {
        let (_dir, exe) = fake(
            r#"cat > /dev/null
printf '%s\n' '{"type":"result","subtype":"success","is_error":false,"result":"```json\n{\"questions\":[]}\n```"}'"#,
        );
        let v = ask(&exe, &prompt(), false, Duration::from_secs(20), &no_stop()).unwrap();
        assert_eq!(v, serde_json::json!({"questions": []}));
    }

    #[test]
    fn a_reply_that_is_not_json_is_refused() {
        let (_dir, exe) = fake("cat > /dev/null\necho 'Sure! Here are some questions.'");
        assert_eq!(ask(&exe, &prompt(), true, Duration::from_secs(20), &no_stop()).unwrap_err(), NOT_IN_FORM);
        let (_dir, exe) = fake(
            r#"cat > /dev/null
echo '{"type":"result","subtype":"success","is_error":false,"result":"No JSON here"}'"#,
        );
        assert_eq!(ask(&exe, &prompt(), true, Duration::from_secs(20), &no_stop()).unwrap_err(), NOT_IN_FORM);
        let (_dir, exe) = fake("cat > /dev/null\necho 'Invalid API key. Please run /login' >&2\nexit 1");
        assert!(ask(&exe, &prompt(), true, Duration::from_secs(20), &no_stop()).unwrap_err().contains("not signed in"));
        let (_dir, exe) = fake(
            r#"cat > /dev/null
echo '{"type":"result","subtype":"error_during_execution","is_error":true,"result":"Usage limit reached"}'"#,
        );
        assert!(ask(&exe, &prompt(), true, Duration::from_secs(20), &no_stop()).unwrap_err().contains("usage limit"));
    }

    #[test]
    fn a_slow_claude_is_stopped_at_the_timeout() {
        let (_dir, exe) = fake("sleep 30");
        let started = Instant::now();
        let err = ask(&exe, &prompt(), true, Duration::from_millis(500), &no_stop()).unwrap_err();
        assert_eq!(err, Failure::TimedOut.message());
        assert!(started.elapsed() < Duration::from_secs(10), "killed, not waited for");
    }

    #[test]
    fn stop_kills_a_running_claude() {
        let (_dir, exe) = fake("sleep 30");
        let stop = no_stop();
        let s = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            s.store(true, Ordering::SeqCst);
        });
        let started = Instant::now();
        let err = ask(&exe, &prompt(), true, Duration::from_secs(60), &stop).unwrap_err();
        assert_eq!(err, Failure::Stopped.message());
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn version_and_schema_support_are_read_from_the_fake() {
        let (dir, exe) = fake(
            r#"case "$1" in
--version) echo '2.1.0 (Claude Code)';;
--help) echo '  --json-schema <schema>  Validate output';;
esac"#,
        );
        assert_eq!(about(&exe, dir.path()), Ok(("2.1.0 (Claude Code)".into(), true)));
    }
}
