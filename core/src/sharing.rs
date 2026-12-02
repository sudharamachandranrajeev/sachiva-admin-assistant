//! The file route for the work-log message: write `sachiva-work-log.json`
//! into a folder the user chose, whole or not at all, and only when it
//! changed. The settings are kept on this device only (a file next to the
//! database, not inside it), so a backup restored on another computer does
//! not start writing into a folder that means nothing there.
//!
//! "Keep it up to date" is off until the user turns it on. When on, the app
//! rewrites the file a few seconds after the log stops changing
//! ([`Debounce`]).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

pub use crate::worklog::share::FILE_NAME;

/// The settings file in the app's data folder.
pub const SETTINGS_FILE: &str = "work-log-share.json";
/// How long the log must stay unchanged before the file and sync row are
/// written again.
pub const QUIET: Duration = Duration::from_secs(5);

/// The file route's settings on this device.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FileShare {
    /// The folder chosen once; `None` until then.
    pub folder: Option<PathBuf>,
    /// Rewrite the file after log changes. Off by default.
    pub keep_up_to_date: bool,
    /// When the file was last written.
    pub last_written: Option<Timestamp>,
    /// Why the last write failed, in plain words.
    pub last_error: Option<String>,
}

impl FileShare {
    /// The settings in `dir`, or the defaults when there are none or they
    /// cannot be read.
    pub fn load(dir: &Path) -> FileShare {
        std::fs::read_to_string(dir.join(SETTINGS_FILE))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        write_atomic(dir, SETTINGS_FILE, text.as_bytes()).map(drop)
    }

    /// Where the file goes, once a folder is chosen.
    pub fn target(&self) -> Option<PathBuf> {
        self.folder.as_ref().map(|f| f.join(FILE_NAME))
    }

    /// Whether a change to the log should rewrite the file.
    pub fn auto(&self) -> bool {
        self.keep_up_to_date && self.folder.is_some()
    }
}

/// Write `bytes` to `folder/name` whole: into a temporary file in the same
/// folder, flushed to disk, then renamed over the old file. A reader sees
/// the old file or the new one, never half of one. Returns the path.
pub fn write_atomic(folder: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    if !folder.is_dir() {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "the folder is not there"));
    }
    let target = folder.join(name);
    let tmp = folder.join(format!(".{name}.{}.tmp", std::process::id()));
    let written = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, &target)
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    // Make the rename itself last through a power cut, where the system allows.
    #[cfg(unix)]
    if let Ok(d) = std::fs::File::open(folder) {
        let _ = d.sync_all();
    }
    Ok(target)
}

/// Write the message file unless the file there already holds exactly these
/// bytes. True when it wrote.
pub fn write_if_changed(folder: &Path, bytes: &[u8]) -> std::io::Result<bool> {
    if std::fs::read(folder.join(FILE_NAME)).is_ok_and(|old| old == bytes) {
        return Ok(false);
    }
    write_atomic(folder, FILE_NAME, bytes).map(|_| true)
}

/// Waits for a pause: each change pushes the deadline back, and the work
/// runs once the log has been quiet for `quiet`.
#[derive(Debug, Clone)]
pub struct Debounce {
    quiet: Duration,
    last: Option<Instant>,
}

impl Debounce {
    pub fn new(quiet: Duration) -> Debounce {
        Debounce { quiet, last: None }
    }

    /// Something changed at `at`.
    pub fn poke(&mut self, at: Instant) {
        self.last = Some(at);
    }

    /// How long to wait from `at` before asking again; `None` when nothing
    /// is waiting.
    pub fn wait(&self, at: Instant) -> Option<Duration> {
        self.last.map(|l| (l + self.quiet).saturating_duration_since(at))
    }

    /// True once, when the quiet time has passed since the last change.
    pub fn due(&mut self, at: Instant) -> bool {
        match self.last {
            Some(l) if at >= l + self.quiet => {
                self.last = None;
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_by_default_and_kept_on_this_device() {
        let dir = tempfile::tempdir().unwrap();
        let s = FileShare::load(dir.path());
        assert_eq!(s, FileShare::default());
        assert!(!s.keep_up_to_date && !s.auto() && s.target().is_none());

        let mut s = s;
        s.keep_up_to_date = true;
        assert!(!s.auto(), "no folder chosen yet");
        s.folder = Some(dir.path().join("career"));
        assert!(s.auto());
        s.save(dir.path()).unwrap();
        assert_eq!(FileShare::load(dir.path()), s);
        assert_eq!(s.target().unwrap(), dir.path().join("career").join("sachiva-work-log.json"));

        std::fs::write(dir.path().join(SETTINGS_FILE), "not json").unwrap();
        assert_eq!(FileShare::load(dir.path()), FileShare::default(), "a damaged file reads as off");
    }

    #[test]
    fn writes_whole_files_and_skips_unchanged_ones() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        assert!(write_if_changed(dir.path(), b"{\"v\":1}").unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), b"{\"v\":1}");
        assert!(!write_if_changed(dir.path(), b"{\"v\":1}").unwrap(), "same bytes: no write");
        assert!(write_if_changed(dir.path(), b"{\"v\":1,\"x\":2}").unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), b"{\"v\":1,\"x\":2}");
        // No temporary file is left behind.
        let names: Vec<String> =
            std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        assert_eq!(names, [FILE_NAME]);
    }

    #[test]
    fn a_failed_write_leaves_the_old_file() {
        // The target is a folder, so the rename fails: the temporary file goes.
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(FILE_NAME).join("inside")).unwrap();
        assert!(write_atomic(dir.path(), FILE_NAME, b"new").is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "the temporary file is removed");
        assert!(write_atomic(&dir.path().join("missing"), FILE_NAME, b"x").is_err());

        // A folder that cannot be written keeps the old file as it was.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir = tempfile::tempdir().unwrap();
            write_atomic(dir.path(), FILE_NAME, b"old").unwrap();
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o500)).unwrap();
            let r = write_if_changed(dir.path(), b"new");
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
            assert!(r.is_err());
            assert_eq!(std::fs::read(dir.path().join(FILE_NAME)).unwrap(), b"old");
        }
    }

    #[test]
    fn debounce_waits_for_a_pause() {
        let t0 = Instant::now();
        let s = Duration::from_secs;
        let mut d = Debounce::new(s(5));
        assert!(!d.due(t0) && d.wait(t0).is_none(), "nothing waiting");
        d.poke(t0);
        assert_eq!(d.wait(t0), Some(s(5)));
        assert!(!d.due(t0 + s(4)));
        d.poke(t0 + s(4));
        assert!(!d.due(t0 + s(8)), "a new change pushes it back");
        assert_eq!(d.wait(t0 + s(8)), Some(s(1)));
        assert!(d.due(t0 + s(9)));
        assert!(!d.due(t0 + s(20)), "runs once per pause");
        assert_eq!(d.wait(t0 + s(20)), None);
    }
}
