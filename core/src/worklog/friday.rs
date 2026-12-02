//! The optional Friday prompt: "What did you finish this week?". Off unless
//! the user turns it on. It only reminds; it never adds anything to the log.
//! No email, and no count of days missed.

use jiff::civil::{Date, Time, Weekday};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, ToSpan};
use serde::{Deserialize, Serialize};

/// Where the setting is kept.
pub const KEY: &str = "worklog.friday";
/// Where the last prompt that opened the Work log is kept.
pub const TAKEN_KEY: &str = "worklog.friday.taken";
/// Opening Sachiva this long after a prompt takes you to the Work log.
pub const OPEN_WITHIN_HOURS: i64 = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Friday {
    pub on: bool,
    /// Local time on Friday.
    pub at: Time,
}

impl Default for Friday {
    fn default() -> Friday {
        Friday { on: false, at: Time::constant(16, 0, 0, 0) }
    }
}

impl Friday {
    /// The prompt on `day`, if `day` is a Friday.
    fn on_day(&self, day: Date, tz: &TimeZone) -> Option<Timestamp> {
        if day.weekday() != Weekday::Friday {
            return None;
        }
        day.to_datetime(self.at).to_zoned(tz.clone()).ok().map(|z| z.timestamp())
    }

    /// Prompts in `(from, to]`, earliest first. None when the setting is off.
    pub fn between(&self, from: Timestamp, to: Timestamp, tz: &TimeZone) -> Vec<Timestamp> {
        if !self.on || to <= from {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut day = from.to_zoned(tz.clone()).date();
        let last = to.to_zoned(tz.clone()).date();
        while day <= last {
            if let Some(t) = self.on_day(day, tz).filter(|t| *t > from && *t <= to) {
                out.push(t);
            }
            let Ok(next) = day.checked_add(1.day()) else { break };
            day = next;
        }
        out
    }

    /// The next prompt after `now`: within the coming week.
    pub fn next(&self, now: Timestamp, tz: &TimeZone) -> Option<Timestamp> {
        self.between(now, now + SignedDuration::from_hours(24 * 8), tz).into_iter().next()
    }

    /// The latest prompt at or before `now`, in the past week.
    pub fn last(&self, now: Timestamp, tz: &TimeZone) -> Option<Timestamp> {
        self.between(now - SignedDuration::from_hours(24 * 8), now, tz).pop()
    }

    /// Prompts in `(from, to]` still to show: one already answered (on any
    /// device; `taken` syncs) is not shown again.
    pub fn due(&self, from: Timestamp, to: Timestamp, taken: Option<Timestamp>, tz: &TimeZone) -> Vec<Timestamp> {
        let mut out = self.between(from, to, tz);
        out.retain(|t| taken.is_none_or(|k| *t > k));
        out
    }

    /// Whether the latest prompt at or before `now` was answered (on any
    /// device): a prompt still showing here can go.
    pub fn answered(&self, now: Timestamp, taken: Option<Timestamp>, tz: &TimeZone) -> bool {
        self.last(now, tz).is_some_and(|l| taken.is_some_and(|k| k >= l))
    }

    /// Whether opening Sachiva now should go to the Work log: a prompt came
    /// in the last [`OPEN_WITHIN_HOURS`] and has not opened it yet. Returns
    /// that prompt, to be saved as taken.
    pub fn opens_log(&self, now: Timestamp, taken: Option<Timestamp>, tz: &TimeZone) -> Option<Timestamp> {
        let last = self.last(now, tz)?;
        let fresh = now.duration_since(last) <= SignedDuration::from_hours(OPEN_WITHIN_HOURS);
        (fresh && taken.is_none_or(|t| t < last)).then_some(last)
    }
}

/// The notification's words. `offers` is the number of "Add to log?"
/// suggestions waiting.
pub fn message(offers: usize) -> (String, String) {
    let title = "What did you finish this week?".to_owned();
    let body = match offers {
        0 => "Add it to your work log in a line or two.".to_owned(),
        1 => "Add it to your work log. 1 thing Sachiva saw you finish is waiting under Add to log?".to_owned(),
        n => format!("Add it to your work log. {n} things Sachiva saw you finish are waiting under Add to log?"),
    };
    (title, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> Timestamp {
        s.parse().unwrap()
    }
    fn london() -> TimeZone {
        TimeZone::get("Europe/London").unwrap()
    }

    #[test]
    fn off_by_default_and_silent_when_off() {
        let f = Friday::default();
        assert!(!f.on);
        assert_eq!(f.at, Time::constant(16, 0, 0, 0));
        assert!(f.between(at("2026-11-01T00:00:00Z"), at("2026-12-01T00:00:00Z"), &london()).is_empty());
        assert_eq!(f.next(at("2026-11-04T09:00:00Z"), &london()), None);
        assert_eq!(f.opens_log(at("2026-11-06T17:00:00Z"), None, &london()), None);
        // An old saved setting with no time keeps the default time.
        let old: Friday = serde_json::from_str(r#"{"on":true}"#).unwrap();
        assert_eq!(old.at, Time::constant(16, 0, 0, 0));
    }

    #[test]
    fn fridays_at_the_chosen_local_time() {
        let f = Friday { on: true, ..Friday::default() };
        // Wed 4 Nov 2026 (GMT): the next Friday is 6 Nov, 16:00 GMT.
        assert_eq!(f.next(at("2026-11-04T09:00:00Z"), &london()), Some(at("2026-11-06T16:00:00Z")));
        // At 16:00 exactly, the next one is a week later.
        assert_eq!(f.next(at("2026-11-06T16:00:00Z"), &london()), Some(at("2026-11-13T16:00:00Z")));
        // In British Summer Time 16:00 local is 15:00 UTC.
        assert_eq!(f.next(at("2026-07-01T09:00:00Z"), &london()), Some(at("2026-07-03T15:00:00Z")));
        let later = Friday { on: true, at: Time::constant(9, 30, 0, 0) };
        let four_weeks = later.between(at("2026-11-01T00:00:00Z"), at("2026-11-29T00:00:00Z"), &london());
        assert_eq!(
            four_weeks,
            [
                at("2026-11-06T09:30:00Z"),
                at("2026-11-13T09:30:00Z"),
                at("2026-11-20T09:30:00Z"),
                at("2026-11-27T09:30:00Z")
            ]
        );
    }

    #[test]
    fn opening_after_a_prompt_goes_to_the_log_once() {
        let f = Friday { on: true, ..Friday::default() };
        let tz = london();
        assert_eq!(f.opens_log(at("2026-11-06T15:59:00Z"), None, &tz), None, "before the prompt");
        let prompt = at("2026-11-06T16:00:00Z");
        assert_eq!(f.opens_log(at("2026-11-06T18:00:00Z"), None, &tz), Some(prompt));
        assert_eq!(f.opens_log(at("2026-11-06T18:00:00Z"), Some(prompt), &tz), None, "only once");
        assert_eq!(f.opens_log(at("2026-11-07T09:00:00Z"), None, &tz), None, "too long after");
    }

    #[test]
    fn a_prompt_answered_on_any_device_is_not_shown_again_that_week() {
        let f = Friday { on: true, ..Friday::default() };
        let tz = london();
        let week1 = at("2026-11-06T16:00:00Z");
        let (from, to) = (at("2026-11-06T15:00:00Z"), at("2026-11-06T17:00:00Z"));
        assert_eq!(f.due(from, to, None, &tz), [week1]);
        assert!(!f.answered(at("2026-11-06T16:30:00Z"), None, &tz));
        // Answered on the phone (taken = that week's prompt): the laptop skips it.
        assert!(f.due(from, to, Some(week1), &tz).is_empty());
        assert!(f.answered(at("2026-11-06T16:30:00Z"), Some(week1), &tz));
        // Next week's prompt still comes.
        let week2 = at("2026-11-13T16:00:00Z");
        assert_eq!(f.due(at("2026-11-13T15:00:00Z"), at("2026-11-13T17:00:00Z"), Some(week1), &tz), [week2]);
        assert!(!f.answered(at("2026-11-13T16:30:00Z"), Some(week1), &tz));
    }

    #[test]
    fn the_message_mentions_waiting_suggestions() {
        assert_eq!(message(0).1, "Add it to your work log in a line or two.");
        assert!(message(1).1.contains("1 thing Sachiva saw you finish is waiting"));
        assert!(message(3).1.contains("3 things"));
        assert_eq!(message(0).0, "What did you finish this week?");
    }
}
