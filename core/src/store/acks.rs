//! Reminder moments answered on any device (see [`crate::reminders::Ack`]).
//! They sync like every other record, so a reminder done, snoozed or
//! dismissed on one device is quiet on all of them.

use super::*;
use crate::reminders::{Ack, KEEP_ACKS_DAYS};

impl Store {
    /// Save an answer to a reminder moment. A later answer to the same moment
    /// replaces it. Not an undo step: undoing the job's change brings the job
    /// back, and its next moments remind as usual.
    pub fn ack_reminder(&self, ack: &Ack) -> Result<()> {
        self.conn.execute(
            "INSERT INTO reminder_acks (id, json, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET json = ?2, updated_at = ?3",
            params![ack.id(), serde_json::to_string(ack)?, ack.at.as_second()],
        )?;
        Ok(())
    }

    /// Every answered moment kept here.
    pub fn reminder_acks(&self) -> Result<Vec<Ack>> {
        let mut st = self.conn.prepare("SELECT json FROM reminder_acks ORDER BY id")?;
        st.query_map([], |r| r.get::<_, String>(0))?.map(|j| Ok(serde_json::from_str(&j?)?)).collect()
    }

    /// Drop answers given more than [`KEEP_ACKS_DAYS`] ago, here only:
    /// nothing is queued, since every device drops the same ones by itself
    /// and no reminder looks that far back. An old answer that arrives again
    /// from another device is dropped on the next pass. Returns how many.
    pub fn prune_reminder_acks(&mut self, now: Timestamp) -> Result<usize> {
        let cut = (now - SignedDuration::from_hours(24 * KEEP_ACKS_DAYS)).as_second();
        let tx = self.conn.transaction()?;
        tx.execute("UPDATE sync_state SET applying = 1", [])?;
        let n = tx.execute(
            "DELETE FROM reminder_acks WHERE updated_at < ?1
             AND id NOT IN (SELECT id FROM sync_held WHERE entity = 'reminder_ack')",
            [cut],
        )?;
        tx.execute("UPDATE sync_state SET applying = 0", [])?;
        tx.commit()?;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reminders::AckAction;

    fn at(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    #[test]
    fn acks_save_replace_queue_and_prune_locally() {
        let mut s = Store::memory().unwrap();
        s.set_sync_enabled(true).unwrap();
        let moment = at("2026-11-04T15:00:00Z");
        s.ack_reminder(&Ack::new("job-1", moment, AckAction::Dismissed, None, moment)).unwrap();
        let later = Ack::new("job-1", moment, AckAction::Snoozed, Some(at("2026-11-04T16:00:00Z")), moment);
        s.ack_reminder(&later).unwrap();
        assert_eq!(s.reminder_acks().unwrap(), vec![later.clone()], "one record per moment");
        let q = s.drain_queue(10).unwrap();
        assert_eq!(q.len(), 1);
        assert_eq!((q[0].entity.as_str(), q[0].id.as_str()), ("reminder_ack", later.id().as_str()));
        s.clear_queued(&q).unwrap();
        // A task id with a colon in it is fine too.
        let odd = Ack::new("a:b", at("2026-11-20T09:00:00Z"), AckAction::Done, None, at("2026-11-20T09:00:00Z"));
        s.ack_reminder(&odd).unwrap();
        s.clear_queued(&s.drain_queue(10).unwrap()).unwrap();
        assert_eq!(s.prune_reminder_acks(at("2026-12-03T00:00:00Z")).unwrap(), 0);
        assert_eq!(s.prune_reminder_acks(at("2026-12-05T00:00:00Z")).unwrap(), 1);
        assert_eq!(s.reminder_acks().unwrap(), vec![odd]);
        assert_eq!(s.queued().unwrap(), 0, "pruning sends nothing");
    }
}
