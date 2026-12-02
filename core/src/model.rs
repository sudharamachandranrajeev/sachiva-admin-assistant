//! The task model. Times are stored as UTC timestamps; local wall-clock rules
//! (recurrence, working hours) are applied through a time zone at use.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Unknown fields of a synced record, kept as they came.
pub type Extra = serde_json::Map<String, serde_json::Value>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Importance {
    Low,
    #[default]
    Normal,
    High,
    VeryHigh,
    ExtremelyHigh,
}

impl Importance {
    pub fn id(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Normal => "normal",
            Self::High => "high",
            Self::VeryHigh => "veryHigh",
            Self::ExtremelyHigh => "extremelyHigh",
        }
    }
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "low" => Some(Self::Low),
            "normal" => Some(Self::Normal),
            "high" => Some(Self::High),
            "veryHigh" => Some(Self::VeryHigh),
            "extremelyHigh" => Some(Self::ExtremelyHigh),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum Status {
    #[default]
    Open,
    /// Waiting on someone else; `chase` is when to follow up.
    Waiting {
        on: String,
        chase: Option<Timestamp>,
    },
    Done {
        at: Timestamp,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Weekday {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

/// How a task comes back once done.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Repeat {
    /// Every `every` days on a fixed schedule.
    Daily { every: u16 },
    /// Every `every` weeks on the given days (empty = the due date's weekday).
    Weekly { every: u16, days: Vec<Weekday> },
    /// Every `every` months on day `day` (1-31), clamped to the month's last
    /// day without drifting: a 31st series stays on the 31st where it exists.
    Monthly { every: u16, day: u8 },
    /// `days` days after it was last done ("water every 3 days from when I last did").
    AfterDone { days: u16 },
}

/// A day, a week (Monday to Sunday) or a calendar month, in local time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Span {
    Day,
    Week,
    Month,
}

/// What sort of job this is. It decides which fields the editor shows and
/// how the dashboard treats it; the other fields work the same for all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Kind {
    #[default]
    Generic,
    Deadline,
    /// Reach `goal` in every `every` period, or once by the due date when
    /// `every` is `None`. Progress is the sum of its counts.
    Target {
        goal: u32,
        unit: String,
        every: Option<Span>,
    },
    /// Counts work done, from 0, with no goal.
    Tally {
        unit: String,
    },
    Chase,
    Checklist,
    Appointment,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckItem {
    pub text: String,
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub kind: Kind,
    #[serde(default)]
    pub workflow: Option<crate::work::Workflow>,
    /// What the counts are of, for reports: "Calls", "Bookings". Empty
    /// means the title is used.
    #[serde(default)]
    pub activity: String,
    #[serde(default)]
    pub notes: String,
    /// When it must be done by.
    pub due: Option<Timestamp>,
    /// A fixed appointment time, if the job is tied to one.
    pub appointment: Option<Timestamp>,
    /// Estimated minutes of work.
    pub effort_min: Option<u32>,
    #[serde(default)]
    pub importance: Importance,
    /// Custom priority ID; absent for a built-in importance.
    #[serde(default)]
    pub priority_level: Option<String>,
    #[serde(default)]
    pub status: Status,
    #[serde(default)]
    pub pinned: bool,
    /// Free text such as "Site A"; clinic structure arrives in phase 3.
    #[serde(default)]
    pub site: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub checklist: Vec<CheckItem>,
    pub repeat: Option<Repeat>,
    /// No reminders before this time.
    pub snoozed_until: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// Fields written by a newer Sachiva, kept so saving here does not drop them.
    #[serde(flatten)]
    pub extra: crate::model::Extra,
}

impl Task {
    pub fn new(title: impl Into<String>, now: Timestamp) -> Task {
        Task {
            id: uuid::Uuid::now_v7().to_string(),
            title: title.into(),
            kind: Kind::Generic,
            workflow: None,
            activity: String::new(),
            notes: String::new(),
            due: None,
            appointment: None,
            effort_min: None,
            importance: Importance::Normal,
            priority_level: None,
            status: Status::Open,
            pinned: false,
            site: String::new(),
            tags: Vec::new(),
            checklist: Vec::new(),
            repeat: None,
            snoozed_until: None,
            created_at: now,
            updated_at: now,
            extra: Default::default(),
        }
    }

    pub fn priority_id(&self) -> &str {
        self.priority_level.as_deref().unwrap_or(self.importance.id())
    }

    pub fn is_done(&self) -> bool {
        matches!(self.status, Status::Done { .. })
    }

    /// Tallies and repeating targets run on and are never "done": the
    /// dashboard shows them as counters, not in the ranked list.
    pub fn is_counter(&self) -> bool {
        matches!(self.kind, Kind::Tally { .. } | Kind::Target { every: Some(_), .. })
    }

    /// The name reports group counts under.
    pub fn activity_name(&self) -> &str {
        let a = self.activity.trim();
        if a.is_empty() { self.title.trim() } else { a }
    }

    /// The time that matters most: the appointment if earlier than the deadline.
    pub fn deadline(&self) -> Option<Timestamp> {
        let deadline = match (self.due, self.appointment) {
            (Some(d), Some(a)) => Some(d.min(a)),
            (d, a) => d.or(a),
        };
        let expected = match &self.workflow {
            Some(crate::work::Workflow::Procurement {
                stage: crate::work::Stage::Ordered | crate::work::Stage::Partial,
                expected,
                ..
            }) => *expected,
            _ => None,
        };
        deadline.into_iter().chain(expected).min()
    }
}

/// Limits on what a task may hold; the UI is not trusted to enforce them.
pub const MAX_TITLE: usize = 300;
pub const MAX_NOTES: usize = 20_000;
pub const MAX_ITEMS: usize = 200;
/// Short names: activities, units, waiting lists.
pub const MAX_NAME: usize = 80;
pub const MAX_GOAL: u32 = 1_000_000;

impl Task {
    /// Checks a task coming from the UI. Returns a message for the user.
    pub fn validate(&self) -> Result<(), String> {
        if let Some(workflow) = &self.workflow {
            workflow.validate(self)?;
        }
        let title = self.title.trim();
        if title.is_empty() {
            return Err("Give the job a title.".into());
        }
        if title.chars().count() > MAX_TITLE {
            return Err(format!("Keep the title under {MAX_TITLE} characters; put the rest in notes."));
        }
        if self.notes.chars().count() > MAX_NOTES {
            return Err(format!("Notes can hold up to {MAX_NOTES} characters."));
        }
        if self.checklist.len() > MAX_ITEMS || self.tags.len() > MAX_ITEMS {
            return Err(format!("A job can have up to {MAX_ITEMS} checklist items and tags."));
        }
        if self.checklist.iter().any(|c| c.text.chars().count() > MAX_TITLE) || self.site.chars().count() > MAX_TITLE {
            return Err(format!("Checklist items and the site name are limited to {MAX_TITLE} characters."));
        }
        if self.activity.chars().count() > MAX_NAME {
            return Err(format!("Keep the activity name under {MAX_NAME} characters."));
        }
        match &self.kind {
            Kind::Target { goal, unit, every } => {
                if !(1..=MAX_GOAL).contains(goal) {
                    return Err(format!("A target must be between 1 and {MAX_GOAL}."));
                }
                if unit.chars().count() > MAX_NAME {
                    return Err(format!("Keep the unit under {MAX_NAME} characters."));
                }
                if every.is_none() && self.due.is_none() {
                    return Err("A target without a period needs a date to reach it by.".into());
                }
            }
            Kind::Tally { unit } if unit.chars().count() > MAX_NAME => {
                return Err(format!("Keep the unit under {MAX_NAME} characters."));
            }
            _ => {}
        }
        if self.is_counter() && self.repeat.is_some() {
            return Err("Counters and repeating targets start a new period on their own; remove the repeat.".into());
        }
        if self.effort_min.is_some_and(|m| m > 7 * 24 * 60) {
            return Err("Effort is in minutes and can be at most a week.".into());
        }
        if let Some(r) = &self.repeat {
            let n = match r {
                Repeat::Daily { every } | Repeat::Weekly { every, .. } | Repeat::Monthly { every, .. } => *every,
                Repeat::AfterDone { days } => *days,
            };
            if !(1..=366).contains(&n) {
                return Err("A repeat must be between 1 and 366.".into());
            }
            if let Repeat::Monthly { day, .. } = r
                && !(1..=31).contains(day)
            {
                return Err("Pick a day of the month from 1 to 31.".into());
            }
        }
        if uuid::Uuid::parse_str(&self.id).is_err() {
            return Err("This job has a broken id.".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation() {
        let now: Timestamp = "2026-11-04T09:00:00Z".parse().unwrap();
        let mut t = Task::new("Order gloves", now);
        assert!(t.validate().is_ok());
        t.title = "  ".into();
        assert!(t.validate().is_err());
        t.title = "x".repeat(301);
        assert!(t.validate().is_err());
        t.title = "ok".into();
        t.repeat = Some(Repeat::Daily { every: 0 });
        assert!(t.validate().is_err());
        t.repeat = Some(Repeat::Monthly { every: 1, day: 32 });
        assert!(t.validate().is_err());
        t.repeat = None;
        t.id = "../etc".into();
        assert!(t.validate().is_err());
    }

    #[test]
    fn kinds() {
        let now: Timestamp = "2026-11-04T09:00:00Z".parse().unwrap();
        let mut t = Task::new("Calls", now);
        t.kind = Kind::Target { goal: 30, unit: "calls".into(), every: Some(Span::Week) };
        assert!(t.validate().is_ok() && t.is_counter());
        t.kind = Kind::Target { goal: 0, unit: String::new(), every: Some(Span::Week) };
        assert!(t.validate().is_err());
        // One total needs a date.
        t.kind = Kind::Target { goal: 200, unit: String::new(), every: None };
        assert!(t.validate().is_err());
        t.due = Some(now);
        assert!(t.validate().is_ok() && !t.is_counter());
        t.kind = Kind::Tally { unit: "items".into() };
        t.repeat = Some(Repeat::Daily { every: 1 });
        assert!(t.validate().is_err());
        // Tasks saved before kinds existed still load.
        let old = r#"{"id":"0192f0c4-0000-7000-8000-000000000000","title":"x","due":null,"appointment":null,
            "effortMin":null,"repeat":null,"snoozedUntil":null,"createdAt":"2026-11-04T09:00:00Z","updatedAt":"2026-11-04T09:00:00Z"}"#;
        let t: Task = serde_json::from_str(old).unwrap();
        assert_eq!(t.kind, Kind::Generic);
        assert_eq!(t.activity_name(), "x");
    }

    /// A record written by a newer Sachiva keeps the fields this one does
    /// not know when it is read, changed and written again.
    #[test]
    fn unknown_fields_survive_a_round_trip() {
        fn round_trip<T: serde::de::DeserializeOwned + Serialize>(json: serde_json::Value, edit: impl FnOnce(&mut T)) {
            let mut v: T = serde_json::from_value(json.clone()).unwrap();
            edit(&mut v);
            let back = serde_json::to_value(&v).unwrap();
            assert_eq!(back["fromTheFuture"], json["fromTheFuture"], "{json}");
            assert_eq!(back["nested"], serde_json::json!({"a": [1, 2]}));
        }
        let now: Timestamp = "2026-11-04T09:00:00Z".parse().unwrap();
        let mut task = serde_json::to_value(Task::new("Order gloves", now)).unwrap();
        task["fromTheFuture"] = "kept".into();
        task["nested"] = serde_json::json!({"a": [1, 2]});
        round_trip::<Task>(task, |t| t.title = "Order gloves, size M".into());

        let mut list = serde_json::to_value(crate::waitlist::WaitList::new("Clinic A")).unwrap();
        list["fromTheFuture"] = 3.into();
        list["nested"] = serde_json::json!({"a": [1, 2]});
        round_trip::<crate::waitlist::WaitList>(list, |l| l.archived = true);

        let entry = crate::clinic::Entry::new("l".into(), "REF-A1".into(), "2026-11-05".parse().unwrap(), now);
        let mut entry = serde_json::to_value(entry).unwrap();
        entry["fromTheFuture"] = true.into();
        entry["nested"] = serde_json::json!({"a": [1, 2]});
        round_trip::<crate::clinic::Entry>(entry, |e| e.revision += 1);

        let mut bands = serde_json::to_value(crate::worklog::review::Bands::default()).unwrap();
        bands["fromTheFuture"] = "x".into();
        bands["nested"] = serde_json::json!({"a": [1, 2]});
        round_trip::<crate::worklog::review::Bands>(bands, |b| b.my_band = "Band 3".into());

        let mut settings = serde_json::to_value(crate::reminders::Settings::default()).unwrap();
        settings["fromTheFuture"] = "x".into();
        settings["nested"] = serde_json::json!({"a": [1, 2]});
        round_trip::<crate::reminders::Settings>(settings, |s| s.weekends = true);

        // Nothing extra is written for a record with no unknown fields.
        let plain = serde_json::to_value(Task::new("x", now)).unwrap();
        assert!(plain.get("extra").is_none());
    }
}
