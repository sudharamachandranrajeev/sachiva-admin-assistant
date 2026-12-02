//! Reminders across devices: an answer on one device quiets the others,
//! a snooze moves the moment everywhere, and the Friday prompt answered on
//! one device stops on the others. Simulated devices over an in-memory
//! server only.

use sachiva_core::jiff::{SignedDuration, Timestamp};
use sachiva_core::model::Task;
use sachiva_core::reminders::{Ack, AckAction, Kind, OnDevice};
use sachiva_core::worklog::friday::{Friday, KEY as FRIDAY, TAKEN_KEY};

use super::testkit::{Device, Mem, UTC};
use crate::remind::{current_in, due_in, planned_in};

fn at(s: &str) -> Timestamp {
    s.parse().unwrap()
}

/// Two devices that have synced with each other.
fn pair(server: &Mem) -> (Device, Device) {
    let (mut a, mut b) = (Device::new(), Device::new());
    a.cycle(server, true);
    b.cycle(server, true);
    (a, b)
}

/// A job due Mon 30 Nov 15:00 (UTC), made the day before.
fn job(d: &Device) -> Task {
    let mut t = Task::new("Send clinic letters", at("2026-11-29T09:00:00Z"));
    t.due = Some(at("2026-11-30T15:00:00Z"));
    t.effort_min = Some(30);
    d.store.borrow_mut().save(&t, at("2026-11-29T09:00:00Z")).unwrap();
    t
}

fn due(d: &Device, from: &str, to: &str) -> Vec<(Timestamp, Kind)> {
    due_in(&d.store.borrow(), at(from), at(to), &UTC).unwrap().into_iter().map(|r| (r.at, r.kind)).collect()
}

#[test]
fn dismissed_on_one_device_is_skipped_on_the_other() {
    let server = Mem::default();
    let (mut a, mut b) = pair(&server);
    let t = job(&a);
    a.cycle(&server, false);
    b.cycle(&server, true);
    let moment = at("2026-11-30T15:00:00Z");
    assert_eq!(due(&b, "2026-11-30T14:50:00Z", "2026-11-30T15:05:00Z"), [(moment, Kind::Due)]);

    // A shows it at 15:00; the user dismisses it at 15:02. That is the
    // moment an answer now is about.
    assert_eq!(current_in(&a.store.borrow(), &t.id, at("2026-11-30T15:02:00Z"), &UTC), Some(moment));
    let ack = Ack::new(&t.id, moment, AckAction::Dismissed, None, at("2026-11-30T15:02:00Z"));
    a.store.borrow().ack_reminder(&ack).unwrap();
    assert!(a.cycle(&server, false).synced);
    assert_eq!(b.cycle(&server, true).applied, 1);

    // B's tick (it was asleep since 14:50) skips it; Android plans no alarm for it.
    assert!(due(&b, "2026-11-30T14:50:00Z", "2026-11-30T15:05:00Z").is_empty());
    let planned = planned_in(&b.store.borrow(), at("2026-11-30T14:50:00Z"), at("2026-11-30T18:00:00Z"), &UTC).unwrap();
    assert!(planned.iter().all(|r| r.at != moment), "{planned:?}");
    assert!(planned.iter().any(|r| r.kind == Kind::Overdue), "later repeats still come");
    // Nothing to choose in "Changes replaced on another device".
    assert!(b.bridge.replaced(&b.store.borrow(), &b.sync, &UTC).unwrap().is_empty());
}

#[test]
fn snoozed_on_one_device_fires_at_the_snooze_time_where_the_rule_allows() {
    let server = Mem::default();
    let (mut a, mut b) = pair(&server);
    let t = job(&a);
    a.cycle(&server, false);
    b.cycle(&server, true);
    let moment = at("2026-11-30T15:00:00Z");
    let until = at("2026-11-30T16:30:00Z");
    // Only the ack: even if the job's own snooze were lost to an edit
    // elsewhere, the moment still moves.
    a.store.borrow().ack_reminder(&Ack::new(&t.id, moment, AckAction::Snoozed, Some(until), moment)).unwrap();
    a.cycle(&server, false);
    b.cycle(&server, true);

    assert!(due(&b, "2026-11-30T14:55:00Z", "2026-11-30T16:25:00Z").is_empty(), "quiet until the snooze ends");
    assert_eq!(due(&b, "2026-11-30T16:25:00Z", "2026-11-30T16:35:00Z"), [(until, Kind::Snoozed)]);

    // Whether B shows it depends on B's own rule; A's rule never travels.
    let only_device = false;
    assert!(OnDevice::Always.fires(false, only_device));
    assert!(OnDevice::WhenUsing.fires(true, only_device));
    assert!(!OnDevice::WhenUsing.fires(false, only_device), "idle computer stays quiet");
    assert!(!OnDevice::Never.fires(true, only_device));
    a.store.borrow().set(sachiva_core::reminders::DEVICE_KEY, &OnDevice::Never).unwrap();
    assert_eq!(a.store.borrow().queued().unwrap(), 0, "the device rule is not synced");
}

#[test]
fn the_friday_prompt_answered_on_one_device_stops_on_the_other() {
    let server = Mem::default();
    let (mut a, mut b) = pair(&server);
    let on = Friday { on: true, ..Friday::default() };
    a.store.borrow().set(FRIDAY, &on).unwrap();
    a.cycle(&server, false);
    b.cycle(&server, true);
    let got: Friday = b.store.borrow().get(FRIDAY).unwrap().unwrap();
    assert_eq!(got, on, "the setting syncs");

    // Fri 4 Dec 16:00 UTC. The phone showed it and the user opened the log there.
    let prompt = at("2026-12-04T16:00:00Z");
    let (from, to) = (prompt - SignedDuration::from_hours(1), prompt + SignedDuration::from_mins(30));
    assert_eq!(got.due(from, to, None, &UTC), [prompt]);
    let opened = on.opens_log(prompt + SignedDuration::from_mins(5), None, &UTC).unwrap();
    a.store.borrow().set(TAKEN_KEY, &opened).unwrap();
    a.cycle(&server, false);
    assert_eq!(b.cycle(&server, true).applied, 1);

    let taken: Option<Timestamp> = b.store.borrow().get(TAKEN_KEY).unwrap();
    assert!(got.due(from, to, taken, &UTC).is_empty(), "the laptop does not show it");
    assert!(got.answered(to, taken, &UTC), "a phone takes it off the screen");
    // Next week's prompt still comes.
    let next = prompt + SignedDuration::from_hours(24 * 7);
    assert_eq!(got.due(next - SignedDuration::from_hours(1), next, taken, &UTC), [next]);
}
