//! Reference-only cancellation work. The booking system remains the record.

use jiff::{
    SignedDuration, Timestamp,
    civil::{Date, Time},
    tz::TimeZone,
};
use serde::{Deserialize, Serialize};

use crate::{
    model::{Importance, MAX_NAME, MAX_TITLE, Task},
    priority, reminders,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum EntryState {
    Waiting,
    Archived,
    Booked { slot_id: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub list_id: String,
    pub reference: String,
    pub target: Date,
    pub appointment_type: String,
    pub minutes: u16,
    /// Monday = 1, Sunday = 7; empty means any day.
    pub days: Vec<u8>,
    pub earliest: Option<Time>,
    pub latest: Option<Time>,
    pub state: EntryState,
    pub revision: u32,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// Fields written by a newer Sachiva, kept so saving here does not drop them.
    #[serde(flatten)]
    pub extra: crate::model::Extra,
}

impl Entry {
    pub fn new(list_id: String, reference: String, target: Date, now: Timestamp) -> Self {
        Self {
            id: uuid::Uuid::now_v7().to_string(),
            list_id,
            reference,
            target,
            appointment_type: String::new(),
            minutes: 30,
            days: vec![],
            earliest: None,
            latest: None,
            state: EntryState::Waiting,
            revision: 0,
            created_at: now,
            updated_at: now,
            extra: Default::default(),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        ids(&self.id, &self.list_id)?;
        if self.reference.is_empty()
            || self.reference.len() > 40
            || !self.reference.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_/ .".contains(&b))
            || self.reference.contains(' ')
        {
            return Err("Use a reference code of up to 40 letters, digits, dots, slashes or dashes; no names or contact details.".into());
        }
        details(self.minutes, &self.appointment_type)?;
        if self.days.len() > 7 || self.days.iter().any(|d| !(1..=7).contains(d)) {
            return Err("Pick weekdays from Monday to Sunday.".into());
        }
        if matches!((self.earliest, self.latest), (Some(a), Some(b)) if a >= b) {
            return Err("The preferred end time must follow the start time.".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum SlotState {
    Open,
    Filled { entry_id: String, at: Timestamp },
    Lost { at: Timestamp },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ContactOutcome {
    NoAnswer,
    Declined,
    CallBack,
}

/// A user-entered call result. Its recording time comes from the store.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactInput {
    pub entry_id: String,
    pub outcome: ContactOutcome,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Contact {
    pub entry_id: String,
    pub at: Timestamp,
    pub outcome: ContactOutcome,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Slot {
    pub id: String,
    pub list_id: String,
    pub start: Timestamp,
    pub minutes: u16,
    pub appointment_type: String,
    pub state: SlotState,
    pub contacts: Vec<Contact>,
    pub revision: u32,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// Fields written by a newer Sachiva, kept so saving here does not drop them.
    #[serde(flatten)]
    pub extra: crate::model::Extra,
}

impl Slot {
    pub fn new(list_id: String, start: Timestamp, now: Timestamp) -> Self {
        Self {
            id: uuid::Uuid::now_v7().to_string(),
            list_id,
            start,
            minutes: 30,
            appointment_type: String::new(),
            state: SlotState::Open,
            contacts: vec![],
            revision: 0,
            created_at: now,
            updated_at: now,
            extra: Default::default(),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        ids(&self.id, &self.list_id)?;
        details(self.minutes, &self.appointment_type)?;
        self.start
            .checked_add(SignedDuration::from_mins(i64::from(self.minutes)))
            .map_err(|_| "The appointment ends outside the supported date range.".to_string())?;
        Ok(())
    }
}

fn ids(id: &str, list: &str) -> Result<(), String> {
    if uuid::Uuid::parse_str(id).is_err() || uuid::Uuid::parse_str(list).is_err() {
        return Err("This clinic record has a broken id.".into());
    }
    Ok(())
}

fn details(minutes: u16, kind: &str) -> Result<(), String> {
    if !(1..=1440).contains(&minutes) {
        return Err("Length must be 1 to 1440 minutes.".into());
    }
    if kind.chars().count() > MAX_NAME {
        return Err(format!("Keep the appointment type under {MAX_NAME} characters."));
    }
    Ok(())
}

/// A hard match: same list (site/clinic/provider), enough time, compatible
/// appointment type and the entire appointment inside the preferred window.
pub fn fits(entry: &Entry, slot: &Slot, tz: &TimeZone) -> bool {
    if entry.list_id != slot.list_id
        || entry.state != EntryState::Waiting
        || entry.minutes > slot.minutes
        || (!entry.appointment_type.is_empty() && !entry.appointment_type.eq_ignore_ascii_case(&slot.appointment_type))
    {
        return false;
    }
    let start = slot.start.to_zoned(tz.clone());
    let Ok(end) = slot.start.checked_add(SignedDuration::from_mins(i64::from(entry.minutes))) else {
        return false;
    };
    let end = end.to_zoned(tz.clone());
    if !entry.days.is_empty() && !entry.days.contains(&(start.weekday().to_monday_one_offset() as u8)) {
        return false;
    }
    if entry.earliest.is_some_and(|t| start.time() < t) {
        return false;
    }
    if entry.latest.is_some_and(|t| end.date() != start.date() || end.time() > t) {
        return false;
    }
    !slot.contacts.iter().any(|c| c.entry_id == entry.id && c.outcome == ContactOutcome::Declined)
}

#[derive(Debug, Clone, Serialize)]
pub struct Candidate {
    pub entry: Entry,
    pub why: String,
}

pub fn candidates(entries: &[Entry], slot: &Slot, now: Timestamp, tz: &TimeZone) -> Vec<Candidate> {
    if slot.state != SlotState::Open || slot.start <= now {
        return vec![];
    }
    let mut out: Vec<_> = entries.iter().filter(|e| fits(e, slot, tz)).cloned().collect();
    out.sort_by(|a, b| a.target.cmp(&b.target).then(a.created_at.cmp(&b.created_at)).then(a.id.cmp(&b.id)));
    out.into_iter()
        .map(|entry| Candidate {
            why: format!(
                "Target {}; same site, clinic and provider; length, type and preferred times fit.",
                entry.target
            ),
            entry,
        })
        .collect()
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub open: usize,
    pub filled: usize,
    pub lost: usize,
    pub refill_percent: Option<f64>,
    pub mean_fill_minutes: Option<f64>,
}

pub fn summary(slots: &[Slot]) -> Summary {
    let mut s = Summary::default();
    let mut seconds = 0i64;
    for slot in slots {
        match slot.state {
            SlotState::Open => s.open += 1,
            SlotState::Lost { .. } => s.lost += 1,
            SlotState::Filled { at, .. } => {
                s.filled += 1;
                seconds += (at.as_second() - slot.created_at.as_second()).max(0);
            }
        }
    }
    if s.filled + s.lost > 0 {
        s.refill_percent = Some(100.0 * s.filled as f64 / (s.filled + s.lost) as f64);
    }
    if s.filled > 0 {
        s.mean_fill_minutes = Some(seconds as f64 / 60.0 / s.filled as f64);
    }
    s
}

/// Reuse the task reminder rules without creating an independently editable
/// task that could be completed while the slot remains open. Stop at slot start.
pub fn reminders(
    slot: &Slot,
    list_name: &str,
    from: Timestamp,
    to: Timestamp,
    settings: &reminders::Settings,
    tz: &TimeZone,
) -> Vec<reminders::Reminder> {
    if slot.state != SlotState::Open || from >= slot.start {
        return vec![];
    }
    let mut task = Task::new(format!("Refill cancelled slot: {list_name}"), slot.created_at);
    task.id = slot.id.clone();
    task.due = Some(slot.start);
    task.effort_min = Some(10);
    task.importance = Importance::High;
    task.updated_at = slot.updated_at;
    let Some(p) = priority::score(&task, from) else {
        return vec![];
    };
    reminders::between(&task, &p, from, to.min(slot.start), settings, tz)
}

/// The shape of a booking clash.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ClashKind {
    /// Two or more references booked into one slot.
    SharedSlot,
    /// One reference booked into two or more slots.
    SharedEntry,
    /// A slot and a reference disagree about one booking.
    Mismatch,
}

/// One slot and one reference booked together.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pairing {
    pub slot_id: String,
    pub entry_id: String,
}

/// Bookings that do not agree, usually because two devices booked at once.
/// Never fixed on its own: the user picks which booking to keep.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Clash {
    /// The same while the clash is unchanged: its slot and reference ids.
    pub id: String,
    pub kind: ClashKind,
    pub slot_ids: Vec<String>,
    pub entry_ids: Vec<String>,
    /// Every booking either side claims, one of which can be kept.
    pub keep: Vec<Pairing>,
    /// For each booking, whether the slot says so and whether the reference says so.
    pub claims: Vec<(Pairing, bool, bool)>,
    /// Whether "keep neither" is offered: only for a lone mismatch.
    pub release: bool,
}

/// Find booking clashes. A booking is a slot that says "filled by this
/// reference" and a reference that says "booked into this slot"; a clash is
/// a group of them where the two sides do not agree: two references in one
/// slot, one reference in two slots, or one side alone. A side that points
/// at a slot or reference not here (still on its way from another device) is
/// left out until it arrives.
pub fn reconcile(slots: &[Slot], entries: &[Entry]) -> Vec<Clash> {
    use std::collections::{BTreeMap, BTreeSet};
    let slot_ids: BTreeSet<&str> = slots.iter().map(|s| s.id.as_str()).collect();
    let entry_ids: BTreeSet<&str> = entries.iter().map(|e| e.id.as_str()).collect();
    // (slot, entry) -> (slot says so, entry says so)
    let mut pairs: BTreeMap<Pairing, (bool, bool)> = BTreeMap::new();
    for s in slots {
        if let SlotState::Filled { entry_id, .. } = &s.state
            && entry_ids.contains(entry_id.as_str())
        {
            pairs.entry(Pairing { slot_id: s.id.clone(), entry_id: entry_id.clone() }).or_default().0 = true;
        }
    }
    for e in entries {
        if let EntryState::Booked { slot_id } = &e.state
            && slot_ids.contains(slot_id.as_str())
        {
            pairs.entry(Pairing { slot_id: slot_id.clone(), entry_id: e.id.clone() }).or_default().1 = true;
        }
    }
    // Group the bookings that share a slot or a reference.
    let mut parent: BTreeMap<String, String> = BTreeMap::new();
    fn root(parent: &BTreeMap<String, String>, k: &str) -> String {
        let mut k = k.to_string();
        while let Some(p) = parent.get(&k).filter(|p| **p != k).cloned() {
            k = p;
        }
        k
    }
    for p in pairs.keys() {
        let (a, b) = (format!("s:{}", p.slot_id), format!("e:{}", p.entry_id));
        parent.entry(a.clone()).or_insert_with(|| a.clone());
        parent.entry(b.clone()).or_insert_with(|| b.clone());
        let (ra, rb) = (root(&parent, &a), root(&parent, &b));
        if ra != rb {
            parent.insert(ra, rb);
        }
    }
    let mut groups: BTreeMap<String, Vec<(Pairing, bool, bool)>> = BTreeMap::new();
    for (p, (by_slot, by_entry)) in &pairs {
        let r = root(&parent, &format!("s:{}", p.slot_id));
        groups.entry(r).or_default().push((p.clone(), *by_slot, *by_entry));
    }
    let mut out: Vec<Clash> = groups
        .into_values()
        .filter(|g| g.iter().any(|(_, s, e)| !(s & e)))
        .map(|claims| {
            let slots: BTreeSet<String> = claims.iter().map(|(p, _, _)| p.slot_id.clone()).collect();
            let entries: BTreeSet<String> = claims.iter().map(|(p, _, _)| p.entry_id.clone()).collect();
            let twice = |of: &dyn Fn(&Pairing) -> &str| {
                let mut seen = BTreeSet::new();
                claims.iter().any(|(p, _, _)| !seen.insert(of(p).to_string()))
            };
            let kind = if twice(&|p| &p.slot_id) {
                ClashKind::SharedSlot
            } else if twice(&|p| &p.entry_id) {
                ClashKind::SharedEntry
            } else {
                ClashKind::Mismatch
            };
            let slot_ids: Vec<String> = slots.into_iter().collect();
            let entry_ids: Vec<String> = entries.into_iter().collect();
            let id = format!("{}|{}", slot_ids.join(","), entry_ids.join(","));
            Clash {
                id,
                kind,
                release: kind == ClashKind::Mismatch,
                keep: claims.iter().map(|(p, _, _)| p.clone()).collect(),
                slot_ids,
                entry_ids,
                claims,
            }
        })
        .collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// What resolving a clash writes: the kept booking (if any) on both sides,
/// every other slot in it open again and every other reference waiting
/// again. Slots and references that claim nothing are left as they are.
/// Returns only what changes.
pub fn resolve(
    clash: &Clash,
    keep: Option<&Pairing>,
    slots: &[Slot],
    entries: &[Entry],
    now: Timestamp,
) -> Result<(Vec<Slot>, Vec<Entry>), String> {
    match keep {
        Some(k) if !clash.keep.contains(k) => return Err("Pick one of the bookings in this clash.".into()),
        None if !clash.release => return Err("Pick which booking to keep.".into()),
        _ => {}
    }
    let mut changed_slots = Vec::new();
    for s in slots.iter().filter(|s| clash.slot_ids.contains(&s.id)) {
        let state = match (keep, &s.state) {
            (Some(k), SlotState::Filled { entry_id, at }) if k.slot_id == s.id && *entry_id == k.entry_id => {
                SlotState::Filled { entry_id: entry_id.clone(), at: *at }
            }
            (Some(k), _) if k.slot_id == s.id => SlotState::Filled { entry_id: k.entry_id.clone(), at: now },
            (_, SlotState::Filled { .. }) => SlotState::Open,
            (_, other) => other.clone(),
        };
        if state != s.state {
            let mut s = s.clone();
            s.state = state;
            s.revision += 1;
            s.updated_at = now;
            changed_slots.push(s);
        }
    }
    let mut changed_entries = Vec::new();
    for e in entries.iter().filter(|e| clash.entry_ids.contains(&e.id)) {
        let state = match (keep, &e.state) {
            (Some(k), _) if k.entry_id == e.id => EntryState::Booked { slot_id: k.slot_id.clone() },
            (_, EntryState::Booked { .. }) => EntryState::Waiting,
            (_, other) => other.clone(),
        };
        if state != e.state {
            let mut e = e.clone();
            e.state = state;
            e.revision += 1;
            e.updated_at = now;
            changed_entries.push(e);
        }
    }
    Ok((changed_slots, changed_entries))
}

pub fn validate_note(note: &str) -> Result<(), String> {
    if note.chars().count() > MAX_TITLE {
        Err(format!("Keep call notes under {MAX_TITLE} characters; reference codes only."))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(s: &str) -> Timestamp {
        s.parse().unwrap()
    }
    fn fixture() -> (Entry, Slot) {
        let now = at("2026-11-03T09:00:00Z");
        let list = uuid::Uuid::now_v7().to_string();
        (
            Entry::new(list.clone(), "REF-A17".into(), "2026-11-05".parse().unwrap(), now),
            Slot::new(list, at("2026-11-04T10:30:00Z"), now),
        )
    }
    #[test]
    fn matches_entire_local_window_and_ranks_target_dates() {
        let (mut e, s) = fixture();
        let tz = TimeZone::get("Europe/London").unwrap();
        e.days = vec![3];
        e.earliest = Some("09:00".parse().unwrap());
        e.latest = Some("11:00".parse().unwrap());
        assert!(fits(&e, &s, &tz));
        e.latest = Some("10:59".parse().unwrap());
        assert!(!fits(&e, &s, &tz));
        e.latest = None;
        e.days = vec![4];
        assert!(!fits(&e, &s, &tz));
        e.days.clear();
        e.appointment_type = "Review".into();
        assert!(!fits(&e, &s, &tz));
        e.appointment_type.clear();
        let mut earlier = e.clone();
        earlier.id = uuid::Uuid::now_v7().to_string();
        earlier.target = "2026-11-04".parse().unwrap();
        let ranked = candidates(&[e.clone(), earlier.clone()], &s, s.created_at, &tz);
        assert_eq!(ranked[0].entry.id, earlier.id);
        e.list_id = uuid::Uuid::now_v7().to_string();
        assert!(!fits(&e, &s, &tz));
        e.list_id = s.list_id.clone();
        e.minutes = 31;
        assert!(!fits(&e, &s, &tz));
        assert!(candidates(&[earlier], &s, s.start, &tz).is_empty());
    }
    #[test]
    fn local_preferences_across_clock_change() {
        let (mut e, mut s) = fixture();
        let tz = TimeZone::get("Europe/London").unwrap();
        e.days = vec![7];
        e.earliest = Some("01:00".parse().unwrap());
        e.latest = Some("02:00".parse().unwrap());
        s.start = at("2026-10-25T01:15:00Z");
        assert!(fits(&e, &s, &tz));
        s.start = at("2026-10-25T02:15:00Z");
        assert!(!fits(&e, &s, &tz));
        e.reference = "Patient Name".into();
        assert!(e.validate().is_err());
    }
    fn booked(e: &Entry, slot: &Slot) -> Entry {
        Entry { state: EntryState::Booked { slot_id: slot.id.clone() }, ..e.clone() }
    }
    fn filled(s: &Slot, entry: &Entry) -> Slot {
        Slot { state: SlotState::Filled { entry_id: entry.id.clone(), at: s.created_at }, ..s.clone() }
    }
    fn another(e: &Entry, reference: &str) -> Entry {
        Entry { id: uuid::Uuid::now_v7().to_string(), reference: reference.into(), ..e.clone() }
    }
    fn pair(s: &Slot, e: &Entry) -> Pairing {
        Pairing { slot_id: s.id.clone(), entry_id: e.id.clone() }
    }

    #[test]
    fn consistent_bookings_are_not_clashes() {
        let (e, s) = fixture();
        let other = another(&e, "REF-B18");
        let mut lost = s.clone();
        lost.id = uuid::Uuid::now_v7().to_string();
        lost.state = SlotState::Lost { at: s.created_at };
        assert!(reconcile(&[s.clone(), lost.clone()], &[e.clone(), other.clone()]).is_empty(), "nothing booked");
        assert!(reconcile(&[filled(&s, &e), lost], &[booked(&e, &s), other.clone()]).is_empty(), "both sides agree");
        // A side pointing at a record still on its way is not a clash yet.
        assert!(reconcile(&[filled(&s, &another(&e, "REF-C19"))], std::slice::from_ref(&e)).is_empty());
        assert!(reconcile(&[], &[booked(&e, &s)]).is_empty());
    }

    #[test]
    fn two_references_in_one_slot() {
        // Device A booked e, device B booked other; B's slot write won.
        let (e, s) = fixture();
        let other = another(&e, "REF-B18");
        let slots = [filled(&s, &other)];
        let entries = [booked(&e, &s), booked(&other, &s)];
        let c = reconcile(&slots, &entries);
        assert_eq!(c.len(), 1);
        let c = &c[0];
        assert_eq!(c.kind, ClashKind::SharedSlot);
        assert_eq!(c.slot_ids, vec![s.id.clone()]);
        assert_eq!(c.keep.len(), 2);
        assert!(c.keep.contains(&pair(&s, &e)) && c.keep.contains(&pair(&s, &other)));
        assert!(!c.release);
        assert!(c.claims.contains(&(pair(&s, &e), false, true)));
        assert!(c.claims.contains(&(pair(&s, &other), true, true)));
        // Keep e: the slot moves to it, the other goes back to waiting.
        let now = s.created_at + SignedDuration::from_mins(5);
        let (cs, ce) = resolve(c, Some(&pair(&s, &e)), &slots, &entries, now).unwrap();
        assert_eq!(cs.len(), 1);
        assert_eq!(cs[0].state, SlotState::Filled { entry_id: e.id.clone(), at: now });
        assert_eq!(cs[0].revision, s.revision + 1);
        assert_eq!(ce.len(), 1, "e is already booked there");
        assert_eq!(ce[0].id, other.id);
        assert_eq!(ce[0].state, EntryState::Waiting);
        assert!(reconcile(&cs, &[entries[0].clone(), ce[0].clone()]).is_empty());
        // The reverse keeps the slot's time and sends e back.
        let (cs, ce) = resolve(c, Some(&pair(&s, &other)), &slots, &entries, now).unwrap();
        assert!(cs.is_empty());
        assert_eq!((ce[0].id.as_str(), &ce[0].state), (e.id.as_str(), &EntryState::Waiting));
        assert!(resolve(c, None, &slots, &entries, now).is_err(), "one must be kept");
        let stranger = Pairing { slot_id: s.id.clone(), entry_id: "x".into() };
        assert!(resolve(c, Some(&stranger), &slots, &entries, now).is_err());
    }

    #[test]
    fn one_reference_in_two_slots() {
        let (e, s) = fixture();
        let mut s2 = s.clone();
        s2.id = uuid::Uuid::now_v7().to_string();
        s2.start = s.start + SignedDuration::from_hours(1);
        // Both slots filled with e; e's own write names the second.
        let slots = [filled(&s, &e), filled(&s2, &e)];
        let entries = [booked(&e, &s2)];
        let c = reconcile(&slots, &entries);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].kind, ClashKind::SharedEntry);
        assert_eq!(c[0].slot_ids.len(), 2);
        let now = s.created_at;
        let (cs, ce) = resolve(&c[0], Some(&pair(&s, &e)), &slots, &entries, now).unwrap();
        assert_eq!(cs.len(), 1);
        assert_eq!((cs[0].id.as_str(), &cs[0].state), (s2.id.as_str(), &SlotState::Open));
        assert_eq!(ce[0].state, EntryState::Booked { slot_id: s.id.clone() });
        assert!(reconcile(&[slots[0].clone(), cs[0].clone()], &ce).is_empty());
    }

    #[test]
    fn one_side_alone_is_a_mismatch() {
        let (e, s) = fixture();
        // The reference says booked; the slot was marked lost elsewhere.
        let lost = Slot { state: SlotState::Lost { at: s.created_at }, ..s.clone() };
        let c = reconcile(std::slice::from_ref(&lost), &[booked(&e, &s)]);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].kind, ClashKind::Mismatch);
        assert!(c[0].release);
        assert_eq!(c[0].claims, vec![(pair(&s, &e), false, true)]);
        let (cs, ce) = resolve(&c[0], None, std::slice::from_ref(&lost), &[booked(&e, &s)], s.created_at).unwrap();
        assert!(cs.is_empty(), "a lost slot stays lost");
        assert_eq!(ce[0].state, EntryState::Waiting);
        let (cs, ce) = resolve(&c[0], Some(&pair(&s, &e)), &[lost], &[booked(&e, &s)], s.created_at).unwrap();
        assert!(matches!(cs[0].state, SlotState::Filled { .. }));
        assert!(ce.is_empty());
        // The slot says filled; the reference went back to waiting.
        let c = reconcile(&[filled(&s, &e)], std::slice::from_ref(&e));
        assert_eq!(c[0].kind, ClashKind::Mismatch);
        let (cs, _) = resolve(&c[0], None, &[filled(&s, &e)], std::slice::from_ref(&e), s.created_at).unwrap();
        assert_eq!(cs[0].state, SlotState::Open);
    }

    #[test]
    fn closed_slots_stop_reminders_and_summary_uses_closed_denominator() {
        let (_, mut slot) = fixture();
        let settings = reminders::Settings { quiet_after_edit_min: 0, ..Default::default() };
        let from = at("2026-11-04T09:00:00Z");
        let to = at("2026-11-04T18:00:00Z");
        let r = reminders(&slot, "Clinic A", from, to, &settings, &TimeZone::UTC);
        assert!(!r.is_empty());
        assert!(r.iter().all(|r| r.at <= slot.start));
        slot.state = SlotState::Filled {
            entry_id: uuid::Uuid::now_v7().to_string(),
            at: slot.created_at + SignedDuration::from_mins(20),
        };
        assert!(reminders(&slot, "Clinic A", from, to, &settings, &TimeZone::UTC).is_empty());
        let mut lost = slot.clone();
        lost.state = SlotState::Lost { at: from };
        let mut open = slot.clone();
        open.state = SlotState::Open;
        let s = summary(&[slot, lost, open]);
        assert_eq!((s.open, s.filled, s.lost), (1, 1, 1));
        assert_eq!(s.refill_percent, Some(50.0));
        assert_eq!(s.mean_fill_minutes, Some(20.0));
    }
}
