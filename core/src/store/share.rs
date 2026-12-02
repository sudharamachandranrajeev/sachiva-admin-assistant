//! The work-log message for Udyoga and Vidya, built from what the store
//! holds. See [`crate::worklog::share`].

use super::*;
use crate::worklog::share::{self, Inputs, Message};

impl Store {
    /// The message for `now`: the last 24 months, every text field masked.
    /// Call [`share::ready`] on it before writing it anywhere.
    pub fn work_log_message(&self, tz: &TimeZone, now: Timestamp) -> Result<Message> {
        let entries = self.work_log()?;
        let achievements = self.work_log_achievements(tz, now)?;
        let stories = self.work_log_stories()?;
        let bands = self.work_log_bands()?;
        Ok(share::build(Inputs {
            entries: &entries,
            milestones: &achievements.unlocked,
            stories: &stories,
            bands: &bands,
            gap: achievements.gap,
            today: now.to_zoned(tz.clone()).date(),
        }))
    }
}
