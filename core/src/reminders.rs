//! When to remind. One pure function lists the reminder moments of a task in a
//! time window; the desktop scheduler fires the latest one per task each tick,
//! and Android schedules the next one as an exact alarm.
//!
//! The rules answer the two loudest complaints about other apps: reminders
//! that are easy to miss (urgent ones repeat until you act) and reminders that
//! nag at the wrong time (none right after you edit, none outside working hours
//! for repeats).

use jiff::civil::Time;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use crate::counts::{self, Count};
use crate::model::{Kind as TaskKind, Status, Task};
use crate::priority::Priority;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// No reminder within this many minutes of creating or editing a task.
    pub quiet_after_edit_min: i64,
    /// Repeat reminders for overdue jobs and chases this often.
    pub repeat_every_min: i64,
    /// Urgent jobs repeat this often.
    pub urgent_every_min: i64,
    /// Score at which a job counts as urgent.
    pub urgent_score: u8,
    /// Repeats only happen between these times, Monday to Friday.
    pub work_start: Time,
    pub work_end: Time,
    pub weekends: bool,
    /// Fields written by a newer Sachiva, kept so saving here does not drop them.
    #[serde(flatten)]
    pub extra: crate::model::Extra,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            quiet_after_edit_min: 10,
            repeat_every_min: 120,
            urgent_every_min: 10,
            urgent_score: 85,
            work_start: Time::constant(8, 0, 0, 0),
            work_end: Time::constant(18, 0, 0, 0),
            weekends: false,
            extra: Default::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    HeadsUp,
    Due,
    Overdue,
    Chase,
    Snoozed,
    /// A target is behind its even pace late in its period.
    Behind,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reminder {
    pub task_id: String,
    pub at: Timestamp,
    pub kind: Kind,
    /// Urgent reminders stay on screen until acted on.
    pub urgent: bool,
    pub title: String,
    pub body: String,
}

/// Reminder moments of `task` in `(from, to]`, earliest first.
pub fn between(
    task: &Task,
    prio: &Priority,
    from: Timestamp,
    to: Timestamp,
    s: &Settings,
    tz: &TimeZone,
) -> Vec<Reminder> {
    if task.is_done() || to <= from {
        return Vec::new();
    }
    let urgent = prio.score >= s.urgent_score;
    let every = SignedDuration::from_mins(if urgent { s.urgent_every_min } else { s.repeat_every_min }.max(1));
    let mut moments: Vec<(Timestamp, Kind)> = Vec::new();

    let (start, repeat_kind) = match &task.status {
        Status::Waiting { chase: Some(c), .. } => {
            moments.push((*c, Kind::Chase));
            (Some(*c), Kind::Chase)
        }
        Status::Waiting { chase: None, .. } => (None, Kind::Chase),
        _ => match task.deadline() {
            Some(d) => {
                let lead = SignedDuration::from_mins(i64::from(task.effort_min.unwrap_or(45)) + 15);
                moments.push((d - lead, Kind::HeadsUp));
                moments.push((d, Kind::Due));
                // Urgent jobs repeat from the heads-up on; others once overdue.
                (Some(if urgent { d - lead } else { d }), Kind::Overdue)
            }
            None => (None, Kind::Overdue),
        },
    };
    if let Some(start) = start {
        // First repeat after `from`, without walking every past step.
        let gap = (from.as_second() - start.as_second()).max(0) / every.as_secs().max(1);
        let mut t = start + every * (gap as i32);
        while t <= to {
            if t > start && t > from && in_hours(t, s, tz) {
                moments.push((t, if t < task.deadline().unwrap_or(t) { Kind::HeadsUp } else { repeat_kind }));
            }
            t += every;
        }
    }

    let quiet_until = task.updated_at + SignedDuration::from_mins(s.quiet_after_edit_min);
    let snooze = task.snoozed_until.filter(|z| *z > quiet_until);
    let floor = snooze.unwrap_or(quiet_until);
    let mut out: Vec<Reminder> = moments
        .into_iter()
        .filter(|(t, _)| *t > from && *t <= to && *t >= floor)
        .map(|(at, kind)| make(task, prio, at, kind, urgent))
        .collect();
    // A snooze that ends while the job is still pending brings it back once.
    if let Some(z) = snooze
        && z > from
        && z <= to
        && task.deadline().is_none_or(|d| d - SignedDuration::from_mins(60) <= z)
    {
        out.push(make(task, prio, z, Kind::Snoozed, urgent));
    }
    out.sort_by_key(|r| r.at);
    out.dedup_by_key(|r| r.at);
    out
}

/// The next reminder after `now`, looking ahead `days` days (for Android alarms).
pub fn next(task: &Task, prio: &Priority, now: Timestamp, days: i64, s: &Settings, tz: &TimeZone) -> Option<Reminder> {
    between(task, prio, now, now + SignedDuration::from_hours(24 * days), s, tz).into_iter().next()
}

/// A repeating target that is behind: one nudge when two-thirds of the
/// period has gone, then at the start of each working day until it ends.
/// Whether it is behind is judged with the counts known now.
pub fn pace(
    task: &Task,
    task_counts: &[Count],
    from: Timestamp,
    to: Timestamp,
    s: &Settings,
    tz: &TimeZone,
) -> Vec<Reminder> {
    let TaskKind::Target { every: Some(span), .. } = task.kind else { return Vec::new() };
    if to <= from {
        return Vec::new();
    }
    let quiet_until = task.updated_at + SignedDuration::from_mins(s.quiet_after_edit_min);
    let floor = task.snoozed_until.map_or(quiet_until, |z| z.max(quiet_until));
    let mut out = Vec::new();
    // Periods that overlap the window (a window is at most a few days).
    let mut start = counts::period_start(span, counts::local_day(from, tz));
    while counts::instant(start, tz) <= to {
        let next = counts::next_start(span, start);
        let (a, b) = (counts::instant(start, tz), counts::instant(next, tz));
        let mut moments = vec![a + SignedDuration::from_secs((b.as_second() - a.as_second()) * 2 / 3)];
        let mut day = counts::local_day(moments[0], tz);
        while let Ok(m) = day.to_datetime(s.work_start).to_zoned(tz.clone()).map(|z| z.timestamp()) {
            if m >= b {
                break;
            }
            if m > moments[0] && in_hours(m, s, tz) {
                moments.push(m);
            }
            day = day.tomorrow().unwrap_or(day);
            if day >= next {
                break;
            }
        }
        for m in moments.into_iter().filter(|m| *m > from && *m <= to && *m >= floor && in_hours(*m, s, tz)) {
            if let Some(p) = counts::progress(task, task_counts, m, tz)
                && p.behind
            {
                let body = format!("{}. At an even pace it would be {} by now.", p.line, p.expected.unwrap_or(0));
                out.push(Reminder {
                    task_id: task.id.clone(),
                    at: m,
                    kind: Kind::Behind,
                    urgent: false,
                    title: format!("Behind on: {}", task.title),
                    body,
                });
            }
        }
        if next <= start {
            break;
        }
        start = next;
    }
    out
}

fn make(task: &Task, prio: &Priority, at: Timestamp, kind: Kind, urgent: bool) -> Reminder {
    let title = match kind {
        Kind::HeadsUp => format!("Coming up: {}", task.title),
        Kind::Due => format!("Due now: {}", task.title),
        Kind::Overdue => format!("Overdue: {}", task.title),
        Kind::Chase => format!("Time to chase: {}", task.title),
        Kind::Snoozed => format!("Back from snooze: {}", task.title),
        Kind::Behind => format!("Behind on: {}", task.title),
    };
    Reminder { task_id: task.id.clone(), at, kind, urgent, title, body: prio.why() }
}

fn in_hours(t: Timestamp, s: &Settings, tz: &TimeZone) -> bool {
    let z = t.to_zoned(tz.clone());
    let weekday_ok = s.weekends || z.weekday().to_monday_one_offset() <= 5;
    let time = z.time();
    weekday_ok && time >= s.work_start && time < s.work_end
}

// ---- Across devices ----

/// Acks older than this are dropped on each device (never sent as a
/// deletion: every device drops the same ones by itself).
pub const KEEP_ACKS_DAYS: i64 = 30;
/// "Only when I'm using it": used within this many minutes.
pub const IN_USE_MIN: i64 = 10;
/// After a long time closed or asleep, catch up on this many hours at most.
pub const CATCH_UP_HOURS: i64 = 24;
/// A tick this long after the last one means the device was closed, asleep
/// or offline: sync first, so what was answered elsewhere is known.
pub const SYNC_FIRST_AFTER_SECS: i64 = 120;
/// Where this device's "Remind on this device" choice is kept. It never syncs.
pub const DEVICE_KEY: &str = "reminders.device";

/// What the user did with one reminder moment, on any device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AckAction {
    /// The job was finished.
    Done,
    /// Quiet until `until`.
    Snoozed,
    /// Seen; this moment needs nothing more.
    Dismissed,
}

/// One answered reminder moment. Its id is `task_id:moment` (Unix seconds),
/// so the same moment answered on two devices is one record (newer wins).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ack {
    pub task_id: String,
    /// The moment the reminder was planned for.
    pub moment: Timestamp,
    pub action: AckAction,
    /// For a snooze: when to remind again.
    #[serde(default)]
    pub until: Option<Timestamp>,
    /// When it was answered.
    pub at: Timestamp,
    /// Fields written by a newer Sachiva, kept so saving here does not drop them.
    #[serde(flatten, default)]
    pub extra: crate::model::Extra,
}

impl Ack {
    pub fn new(task_id: &str, moment: Timestamp, action: AckAction, until: Option<Timestamp>, at: Timestamp) -> Ack {
        Ack { task_id: task_id.to_string(), moment, action, until, at, extra: Default::default() }
    }

    pub fn id(&self) -> String {
        ack_id(&self.task_id, self.moment)
    }
}

pub fn ack_id(task_id: &str, moment: Timestamp) -> String {
    format!("{task_id}:{}", moment.as_second())
}

/// The task as reminders see it once acks are counted: a snooze answered on
/// any device quiets it until the latest snooze time, even if an edit made
/// elsewhere at the same time replaced the job's own snooze.
pub fn with_acks(task: &Task, acks: &[Ack]) -> Task {
    let until = acks
        .iter()
        .filter(|a| a.task_id == task.id && a.action == AckAction::Snoozed)
        .filter_map(|a| a.until)
        .chain(task.snoozed_until)
        .max();
    Task { snoozed_until: until, ..task.clone() }
}

/// Drop the moments already answered on any device.
pub fn unacked(reminders: Vec<Reminder>, acks: &[Ack]) -> Vec<Reminder> {
    reminders.into_iter().filter(|r| !acks.iter().any(|a| a.task_id == r.task_id && a.moment == r.at)).collect()
}

/// [`between`] with acks counted: answered moments are gone, and a snooze
/// moves the job's next reminder to the snooze time.
pub fn between_acked(
    task: &Task,
    prio: &Priority,
    from: Timestamp,
    to: Timestamp,
    s: &Settings,
    tz: &TimeZone,
    acks: &[Ack],
) -> Vec<Reminder> {
    unacked(between(&with_acks(task, acks), prio, from, to, s, tz), acks)
}

/// The start of a tick's window: just after the last tick, never more than
/// [`CATCH_UP_HOURS`] back, so a moment at or before the last tick never
/// fires again and a long time closed brings only the last day.
pub fn tick_from(last: Option<Timestamp>, now: Timestamp) -> Timestamp {
    last.unwrap_or(now - SignedDuration::from_secs(60)).max(now - SignedDuration::from_hours(CATCH_UP_HOURS))
}

/// Whether this tick comes after a gap long enough to sync first.
pub fn sync_first(last: Option<Timestamp>, now: Timestamp) -> bool {
    last.is_none_or(|l| now.as_second() - l.as_second() > SYNC_FIRST_AFTER_SECS)
}

/// "Remind on this device". Kept on each device; never synced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OnDevice {
    Always,
    /// Only when the device is in use.
    WhenUsing,
    Never,
}

impl OnDevice {
    /// Phones remind always; computers only when in use.
    pub fn default_for(mobile: bool) -> OnDevice {
        if mobile { OnDevice::Always } else { OnDevice::WhenUsing }
    }

    /// Whether a reminder fires here now. `using`: the device is in use.
    /// `only_device`: no other device shares this data, so "when using"
    /// reminds always (nothing else would remind).
    pub fn fires(self, using: bool, only_device: bool) -> bool {
        match self {
            OnDevice::Always => true,
            OnDevice::WhenUsing => using || only_device,
            OnDevice::Never => false,
        }
    }
}

/// The Android notification id of a reminder moment: the same on every
/// plan, so a moment answered on another device can be taken off the
/// screen. Ids below 1000 are kept for the app's own notifications.
pub fn alarm_id(task_id: &str, at: Timestamp) -> i32 {
    // FNV-1a over the ack id.
    let mut h: u32 = 0x811c_9dc5;
    for b in ack_id(task_id, at).bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    1000 + (h % (i32::MAX as u32 - 1000)) as i32
}

/// In use: the window has focus now, or had it in the last [`IN_USE_MIN`].
pub fn in_use(focused: bool, last_used: Option<Timestamp>, now: Timestamp) -> bool {
    focused || last_used.is_some_and(|t| now.as_second() - t.as_second() <= IN_USE_MIN * 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Importance;
    use crate::priority::score;

    fn at(s: &str) -> Timestamp {
        s.parse().unwrap()
    }
    fn london() -> TimeZone {
        TimeZone::get("Europe/London").unwrap()
    }
    fn kinds(v: &[Reminder]) -> Vec<(String, Kind)> {
        v.iter().map(|r| (r.at.to_zoned(london()).strftime("%a %H:%M").to_string(), r.kind)).collect()
    }

    fn task() -> Task {
        // Wed 4 Nov 2026 (GMT), due 15:00, 30 minutes' work, made the day before.
        let mut t = Task::new("Chase PO-0419", at("2026-11-03T09:00:00Z"));
        t.due = Some(at("2026-11-04T15:00:00Z"));
        t.effort_min = Some(30);
        t
    }

    #[test]
    fn heads_up_due_then_repeats_in_working_hours() {
        let t = task();
        let p = score(&t, at("2026-11-04T09:00:00Z")).unwrap();
        let r =
            between(&t, &p, at("2026-11-04T09:00:00Z"), at("2026-11-05T12:00:00Z"), &Settings::default(), &london());
        assert_eq!(
            kinds(&r),
            [
                ("Wed 14:15".into(), Kind::HeadsUp),
                ("Wed 15:00".into(), Kind::Due),
                ("Wed 17:00".into(), Kind::Overdue),
                // 19:00 to 07:00 are outside working hours.
                ("Thu 09:00".into(), Kind::Overdue),
                ("Thu 11:00".into(), Kind::Overdue),
            ]
        );
        assert!(!r[0].urgent);
        assert_eq!(r[0].body, p.why());
    }

    #[test]
    fn urgent_repeats_every_ten_minutes_from_heads_up() {
        let mut t = task();
        t.importance = Importance::High;
        let now = at("2026-11-04T14:00:00Z");
        let p = score(&t, now).unwrap();
        assert!(p.score >= 85, "{}", p.score);
        let r = between(&t, &p, now, at("2026-11-04T15:00:00Z"), &Settings::default(), &london());
        let times: Vec<_> = kinds(&r).into_iter().map(|(t, _)| t).collect();
        assert_eq!(times, ["Wed 14:15", "Wed 14:25", "Wed 14:35", "Wed 14:45", "Wed 14:55", "Wed 15:00"]);
        assert!(r.iter().all(|x| x.urgent));
    }

    #[test]
    fn quiet_right_after_editing() {
        let mut t = task();
        t.updated_at = at("2026-11-04T14:10:00Z");
        let p = score(&t, t.updated_at).unwrap();
        let r = between(&t, &p, t.updated_at, at("2026-11-04T14:30:00Z"), &Settings::default(), &london());
        assert!(r.is_empty(), "{:?}", kinds(&r));
        let r = between(&t, &p, t.updated_at, at("2026-11-04T15:00:00Z"), &Settings::default(), &london());
        assert_eq!(kinds(&r), [("Wed 15:00".into(), Kind::Due)]);
    }

    #[test]
    fn snooze_silences_then_returns_once() {
        let mut t = task();
        t.snoozed_until = Some(at("2026-11-04T16:30:00Z"));
        let p = score(&t, at("2026-11-04T14:00:00Z")).unwrap();
        let r =
            between(&t, &p, at("2026-11-04T14:00:00Z"), at("2026-11-04T17:30:00Z"), &Settings::default(), &london());
        assert_eq!(kinds(&r), [("Wed 16:30".into(), Kind::Snoozed), ("Wed 17:00".into(), Kind::Overdue)]);
    }

    #[test]
    fn chase_date_and_done_tasks() {
        let mut t = task();
        t.status = Status::Waiting { on: "supplier".into(), chase: Some(at("2026-11-06T10:00:00Z")) };
        let p = score(&t, at("2026-11-06T09:00:00Z")).unwrap();
        let r = next(&t, &p, at("2026-11-06T09:00:00Z"), 7, &Settings::default(), &london()).unwrap();
        assert_eq!(r.kind, Kind::Chase);
        assert_eq!(r.title, "Time to chase: Chase PO-0419");
        t.status = Status::Done { at: at("2026-11-04T10:00:00Z") };
        assert!(
            between(&t, &p, at("2026-11-04T09:00:00Z"), at("2026-11-10T09:00:00Z"), &Settings::default(), &london())
                .is_empty()
        );
    }

    #[test]
    fn an_answered_moment_is_skipped_on_every_device() {
        let t = task();
        let p = score(&t, at("2026-11-04T09:00:00Z")).unwrap();
        let (from, to) = (at("2026-11-04T14:00:00Z"), at("2026-11-04T17:30:00Z"));
        let s = Settings::default();
        let all = between_acked(&t, &p, from, to, &s, &london(), &[]);
        assert_eq!(kinds(&all).len(), 3);
        for action in [AckAction::Dismissed, AckAction::Done] {
            let ack = Ack::new(&t.id, at("2026-11-04T15:00:00Z"), action, None, at("2026-11-04T15:02:00Z"));
            assert_eq!(ack.id(), format!("{}:{}", t.id, at("2026-11-04T15:00:00Z").as_second()));
            let r = between_acked(&t, &p, from, to, &s, &london(), &[ack]);
            assert_eq!(kinds(&r), [("Wed 14:15".into(), Kind::HeadsUp), ("Wed 17:00".into(), Kind::Overdue)]);
        }
        // An ack for another job or another moment changes nothing.
        let other = Ack::new("other", at("2026-11-04T15:00:00Z"), AckAction::Dismissed, None, to);
        let off = Ack::new(&t.id, at("2026-11-04T15:01:00Z"), AckAction::Dismissed, None, to);
        assert_eq!(between_acked(&t, &p, from, to, &s, &london(), &[other, off]), all);
    }

    #[test]
    fn a_snooze_ack_moves_the_moment_even_without_the_jobs_own_snooze() {
        let t = task();
        assert!(t.snoozed_until.is_none());
        let p = score(&t, at("2026-11-04T14:00:00Z")).unwrap();
        let s = Settings::default();
        let ack = Ack::new(
            &t.id,
            at("2026-11-04T15:00:00Z"),
            AckAction::Snoozed,
            Some(at("2026-11-04T16:30:00Z")),
            at("2026-11-04T15:01:00Z"),
        );
        let r = between_acked(
            &t,
            &p,
            at("2026-11-04T14:30:00Z"),
            at("2026-11-04T17:30:00Z"),
            &s,
            &london(),
            std::slice::from_ref(&ack),
        );
        assert_eq!(kinds(&r), [("Wed 16:30".into(), Kind::Snoozed), ("Wed 17:00".into(), Kind::Overdue)]);
        // The later of the job's snooze and the ack wins.
        let mut sooner = t.clone();
        sooner.snoozed_until = Some(at("2026-11-04T15:30:00Z"));
        assert_eq!(with_acks(&sooner, &[ack]).snoozed_until, Some(at("2026-11-04T16:30:00Z")));
    }

    #[test]
    fn remind_on_this_device_rule_matrix() {
        use OnDevice::*;
        assert_eq!(OnDevice::default_for(true), Always);
        assert_eq!(OnDevice::default_for(false), WhenUsing);
        // (rule, using, only device) -> fires
        let cases = [
            (Always, true, false, true),
            (Always, false, false, true),
            (WhenUsing, true, false, true),
            (WhenUsing, false, false, false),
            (WhenUsing, false, true, true),
            (Never, true, false, false),
            (Never, false, true, false),
        ];
        for (rule, using, only, want) in cases {
            assert_eq!(rule.fires(using, only), want, "{rule:?} using={using} only={only}");
        }
        let now = at("2026-11-04T14:00:00Z");
        assert!(in_use(true, None, now), "focused");
        assert!(in_use(false, Some(now - SignedDuration::from_mins(9)), now), "used 9 min ago");
        assert!(!in_use(false, Some(now - SignedDuration::from_mins(11)), now), "idle 11 min");
        assert!(!in_use(false, None, now));
        assert_eq!(serde_json::to_string(&WhenUsing).unwrap(), r#""whenUsing""#);
    }

    #[test]
    fn alarm_ids_are_stable_and_clear_of_the_apps_own() {
        let m = at("2026-11-04T15:00:00Z");
        assert_eq!(alarm_id("job-1", m), alarm_id("job-1", m));
        assert_ne!(alarm_id("job-1", m), alarm_id("job-1", m + SignedDuration::from_mins(10)));
        assert_ne!(alarm_id("job-1", m), alarm_id("job-2", m));
        for i in 0..2000 {
            assert!(alarm_id(&format!("job-{i}"), m) >= 1000);
        }
    }

    #[test]
    fn after_being_offline_old_moments_never_fire() {
        let t = task();
        let p = score(&t, at("2026-11-04T09:00:00Z")).unwrap();
        let s = Settings::default();
        // Last tick 15:30; the laptop slept until Thu 10:00.
        let last = at("2026-11-04T15:30:00Z");
        let now = at("2026-11-05T10:00:00Z");
        assert!(sync_first(Some(last), now), "a long gap syncs first");
        assert!(!sync_first(Some(now - SignedDuration::from_secs(30)), now));
        assert!(sync_first(None, now));
        let from = tick_from(Some(last), now);
        assert_eq!(from, last);
        let r = between_acked(&t, &p, from, now, &s, &london(), &[]);
        assert!(r.iter().all(|x| x.at > last), "nothing at or before the last tick: {:?}", kinds(&r));
        assert!(!r.iter().any(|x| x.kind == Kind::HeadsUp || x.kind == Kind::Due));
        // Closed for days: only the last day is looked at.
        assert_eq!(tick_from(Some(at("2026-10-01T00:00:00Z")), now), now - SignedDuration::from_hours(24));
        assert_eq!(tick_from(None, now), now - SignedDuration::from_secs(60));
    }

    #[test]
    fn behind_target_nudges_late_in_the_week() {
        use crate::model::Span;
        let tz = TimeZone::get("Europe/London").unwrap();
        let mut t = Task::new("Bookings", at("2026-10-01T09:00:00Z"));
        t.kind = TaskKind::Target { goal: 30, unit: "bookings".into(), every: Some(Span::Week) };
        let s = Settings::default();
        // Week of Mon 2 Nov: two-thirds is Fri 6 Nov 16:00; then Sat/Sun are off.
        let r = pace(&t, &[], at("2026-11-02T00:00:00Z"), at("2026-11-09T00:00:00Z"), &s, &tz);
        assert_eq!(r.len(), 1, "{r:?}");
        assert_eq!(r[0].at, at("2026-11-06T16:00:00Z"));
        assert_eq!(r[0].kind, Kind::Behind);
        // On track: no nudge.
        let done = [Count {
            id: 1,
            uid: String::new(),
            task_id: t.id.clone(),
            at: at("2026-11-03T10:00:00Z"),
            delta: 25,
            note: String::new(),
        }];
        assert!(pace(&t, &done, at("2026-11-02T00:00:00Z"), at("2026-11-09T00:00:00Z"), &s, &tz).is_empty());
    }
}
