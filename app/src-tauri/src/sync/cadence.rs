//! When the background sync runs, as plain arithmetic on instants (the
//! worker in [`super`] waits and calls [`Cadence::done`]). Like brahma_core:
//!
//! - a change is sent [`QUIET`] after the last edit (edits never wait for it);
//! - opening or coming back to the app asks the server at once when the
//!   last good sync is older than [`STALE`];
//! - hiding or closing the window sends what waits at once ([`Cadence::flush`]);
//! - every [`PERIOD`] the server is asked anyway, for other devices' changes;
//! - after a failure the next try waits [`backoff`]: 30 s, 1, 2, 4, 8 min,
//!   then every 15 min, so an offline laptop does not spin. Opening the app
//!   or Sync now still try at once.

use std::time::{Duration, Instant};

/// Quiet time after a change before it is sent.
pub const QUIET: Duration = Duration::from_secs(4);
/// Coming back after this long since the last good sync asks the server.
pub const STALE: Duration = Duration::from_secs(60);
/// The server is asked at least this often while Sachiva runs.
pub const PERIOD: Duration = Duration::from_secs(15 * 60);
/// The longest wait between tries while the server cannot be reached.
pub const MAX_BACKOFF: Duration = Duration::from_secs(15 * 60);
const FIRST_BACKOFF: Duration = Duration::from_secs(30);

/// The wait after `failures` failed tries in a row.
pub fn backoff(failures: u32) -> Duration {
    if failures == 0 {
        return Duration::ZERO;
    }
    let factor = 1u32.checked_shl(failures - 1).unwrap_or(u32::MAX);
    FIRST_BACKOFF.checked_mul(factor).unwrap_or(MAX_BACKOFF).min(MAX_BACKOFF)
}

/// What a due run does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Run {
    /// Send what waits; the server is asked only if something does.
    Send,
    /// Ask the server even with nothing to send (pull).
    Force,
}

/// How a run went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The server was asked and answered.
    Synced,
    /// Nothing waited, so the server was not asked.
    Idle,
    /// The server could not be reached or refused.
    Failed,
    /// Not signed in, locked, or waiting for the first-sync choice.
    Off,
}

#[derive(Debug, Clone)]
pub struct Cadence {
    /// The last change not yet sent.
    changed: Option<Instant>,
    /// Run now: no quiet wait, no backoff (open, resume, hide, clinic outcome).
    urgent: bool,
    /// Ask the server even with nothing to send.
    force: bool,
    last_ok: Option<Instant>,
    last_try: Option<Instant>,
    failures: u32,
}

impl Cadence {
    /// At start: ask the server at once.
    pub fn new() -> Cadence {
        Cadence { changed: None, urgent: true, force: true, last_ok: None, last_try: None, failures: 0 }
    }

    /// Something synced changed here.
    pub fn changed(&mut self, now: Instant) {
        self.changed = Some(now);
    }

    /// Send what waits now (window hidden or closed, clinic outcome).
    pub fn flush(&mut self) {
        self.urgent = true;
    }

    /// The app came back to the front.
    pub fn resumed(&mut self, now: Instant) {
        if self.last_ok.is_none_or(|t| now.saturating_duration_since(t) > STALE) {
            self.urgent = true;
            self.force = true;
        }
    }

    /// Failed tries in a row.
    #[cfg(test)]
    pub fn failures(&self) -> u32 {
        self.failures
    }

    /// When the next run is due.
    pub fn next(&self, now: Instant) -> Instant {
        if self.urgent {
            return now;
        }
        let periodic = self.last_try.map_or(now, |t| t + PERIOD);
        let mut at = periodic;
        if self.force {
            at = now;
        }
        if let Some(c) = self.changed {
            at = at.min(c + QUIET);
        }
        match self.last_try {
            Some(t) if self.failures > 0 => at.max(t + backoff(self.failures)),
            _ => at,
        }
    }

    /// The run due now, if any.
    pub fn due(&self, now: Instant) -> Option<Run> {
        if self.next(now) > now {
            return None;
        }
        let periodic = self.last_try.is_none_or(|t| t + PERIOD <= now);
        Some(if self.force || periodic { Run::Force } else { Run::Send })
    }

    /// How long to sleep before looking again.
    pub fn wait(&self, now: Instant) -> Duration {
        self.next(now).saturating_duration_since(now)
    }

    /// Record how a run that started at `started` went, at `now`. A change
    /// made while it ran is still sent.
    pub fn done(&mut self, started: Instant, now: Instant, outcome: Outcome) {
        self.urgent = false;
        let sent = |c: &mut Option<Instant>| {
            if c.is_some_and(|t| t <= started) {
                *c = None;
            }
        };
        match outcome {
            Outcome::Synced => {
                sent(&mut self.changed);
                self.force = false;
                self.failures = 0;
                self.last_ok = Some(now);
                self.last_try = Some(now);
            }
            Outcome::Idle => sent(&mut self.changed),
            Outcome::Failed => {
                self.failures = self.failures.saturating_add(1);
                self.last_try = Some(now);
            }
            Outcome::Off => {
                self.changed = None;
                self.force = false;
                self.failures = 0;
                self.last_try = Some(now);
            }
        }
    }
}

impl Default for Cadence {
    fn default() -> Self {
        Cadence::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn backoff_doubles_to_fifteen_minutes() {
        let waits: Vec<u64> = (0..10).map(|f| backoff(f).as_secs()).collect();
        assert_eq!(waits, [0, 30, 60, 120, 240, 480, 900, 900, 900, 900]);
        assert_eq!(backoff(u32::MAX), MAX_BACKOFF);
    }

    #[test]
    fn start_asks_at_once_then_every_fifteen_minutes() {
        let t0 = Instant::now();
        let mut c = Cadence::new();
        assert_eq!(c.due(t0), Some(Run::Force));
        c.done(t0, t0, Outcome::Synced);
        assert_eq!(c.due(t0 + s(60)), None);
        assert_eq!(c.wait(t0 + s(60)), PERIOD - s(60));
        assert_eq!(c.due(t0 + PERIOD), Some(Run::Force), "periodic pull");
    }

    #[test]
    fn a_change_waits_for_quiet_and_never_blocks_the_edit() {
        let t0 = Instant::now();
        let mut c = Cadence::new();
        c.done(t0, t0, Outcome::Synced);
        c.changed(t0 + s(10));
        assert_eq!(c.due(t0 + s(12)), None);
        c.changed(t0 + s(13));
        assert_eq!(c.due(t0 + s(16)), None, "each edit restarts the quiet time");
        assert_eq!(c.due(t0 + s(17)), Some(Run::Send));
        // An edit made while the run was going is sent next.
        c.changed(t0 + s(18));
        c.done(t0 + s(17), t0 + s(19), Outcome::Synced);
        assert_eq!(c.due(t0 + s(22)), Some(Run::Send));
        c.done(t0 + s(22), t0 + s(22), Outcome::Idle);
        assert_eq!(c.due(t0 + s(30)), None);
    }

    #[test]
    fn flush_sends_at_once() {
        let t0 = Instant::now();
        let mut c = Cadence::new();
        c.done(t0, t0, Outcome::Synced);
        c.changed(t0 + s(5));
        c.flush();
        assert_eq!(c.due(t0 + s(5)), Some(Run::Send));
    }

    #[test]
    fn resume_asks_only_when_stale() {
        let t0 = Instant::now();
        let mut c = Cadence::new();
        c.done(t0, t0, Outcome::Synced);
        c.resumed(t0 + s(30));
        assert_eq!(c.due(t0 + s(30)), None, "synced half a minute ago");
        c.resumed(t0 + s(61));
        assert_eq!(c.due(t0 + s(61)), Some(Run::Force));
    }

    #[test]
    fn failures_back_off_and_resume_still_tries() {
        let t0 = Instant::now();
        let mut c = Cadence::new();
        c.done(t0, t0, Outcome::Failed);
        assert_eq!(c.failures(), 1);
        assert_eq!(c.due(t0 + s(29)), None);
        assert_eq!(c.due(t0 + s(30)), Some(Run::Force), "the failed pull is tried again");
        c.done(t0 + s(30), t0 + s(30), Outcome::Failed);
        c.changed(t0 + s(31));
        assert_eq!(c.due(t0 + s(40)), None, "a change waits for the backoff too");
        assert_eq!(c.wait(t0 + s(40)), s(50));
        let mut t = t0 + s(90);
        for _ in 0..10 {
            t += c.wait(t);
            assert!(c.due(t).is_some());
            c.done(t, t, Outcome::Failed);
        }
        assert_eq!(c.wait(t), MAX_BACKOFF, "capped");
        // Coming back to the app tries once at once.
        c.resumed(t + s(1));
        assert_eq!(c.due(t + s(1)), Some(Run::Force));
        c.done(t + s(1), t + s(2), Outcome::Synced);
        assert_eq!(c.failures(), 0);
        assert_eq!(c.due(t + s(3)), None);
    }

    #[test]
    fn off_rests_until_the_next_period() {
        let t0 = Instant::now();
        let mut c = Cadence::new();
        c.changed(t0);
        c.done(t0, t0, Outcome::Off);
        assert_eq!(c.due(t0 + s(10)), None);
        assert_eq!(c.due(t0 + PERIOD), Some(Run::Force));
    }
}
