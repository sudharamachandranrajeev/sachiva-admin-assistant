//! Commands for the reference-only clinic desk.

use crate::{App, CommandResult, changed, sync};
use sachiva_core::{
    clinic::{self, Candidate, Clash, ClashKind, ContactInput, Entry, EntryState, Pairing, Slot, SlotState, Summary},
    jiff::{Timestamp, civil::Date, tz::TimeZone},
    reminders::{Reminder, Settings},
    store,
    waitlist::WaitList,
};
use serde::Serialize;
use tauri::{AppHandle, State};

/// The red card's heading.
pub const CLASH_TITLE: &str = "Booking clash: check before calling anyone";

/// A booking clash as the clinic screen and the dashboard show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClashView {
    pub id: String,
    pub kind: ClashKind,
    pub title: &'static str,
    /// Each slot: "Clinic A (ENT) · Thu 5 Dec, 10:30".
    pub slots: Vec<String>,
    /// Each booking: "REF-A17 in Clinic A · Thu 5 Dec, 10:30, booked on this device".
    pub bookings: Vec<String>,
    pub options: Vec<ClashOption>,
}

/// One way to settle a clash: "Keep REF-A17, return REF-B18 to waiting".
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClashOption {
    pub label: String,
    /// `None` keeps neither booking (only for a lone mismatch).
    pub keep: Option<Pairing>,
}

/// The slot as a person names it: its list (and clinic), day and time.
fn slot_label(slot: &Slot, lists: &[WaitList], tz: &TimeZone) -> String {
    let list = lists.iter().find(|l| l.id == slot.list_id);
    let name = match list {
        Some(l) if !l.clinic.trim().is_empty() => format!("{} ({})", l.name, l.clinic.trim()),
        Some(l) => l.name.clone(),
        None => "Clinic".to_string(),
    };
    format!("{name} · {}", time_label(slot, tz))
}

fn time_label(slot: &Slot, tz: &TimeZone) -> String {
    slot.start.to_zoned(tz.clone()).strftime("%a %-d %b, %H:%M").to_string()
}

fn sentence(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Clashes in plain words. `by(entity, id)` names the device that last
/// wrote a record ("this device", "another device").
pub fn clash_views(
    clashes: &[Clash],
    slots: &[Slot],
    entries: &[Entry],
    lists: &[WaitList],
    tz: &TimeZone,
    by: impl Fn(&str, &str) -> String,
) -> Vec<ClashView> {
    let slot = |id: &str| slots.iter().find(|s| s.id == id);
    let reference = |id: &str| entries.iter().find(|e| e.id == id).map_or("A reference", |e| e.reference.as_str());
    clashes
        .iter()
        .map(|c| {
            let bookings = c
                .claims
                .iter()
                .map(|(p, by_slot, by_entry)| {
                    let who = if *by_entry { by("clinic_entry", &p.entry_id) } else { by("clinic_slot", &p.slot_id) };
                    let half = match (by_slot, by_entry) {
                        (true, true) => "",
                        (true, false) => " (the slot says so; the reference does not)",
                        _ => " (the reference says so; the slot does not)",
                    };
                    let place = slot(&p.slot_id).map_or_else(|| "a slot".to_string(), |s| slot_label(s, lists, tz));
                    format!("{} in {place}, booked on {who}{half}", reference(&p.entry_id))
                })
                .collect();
            // Each option says what else it changes, worked out by doing it.
            let mut choices: Vec<Option<&Pairing>> = c.keep.iter().map(Some).collect();
            if c.release {
                choices.push(None);
            }
            let options = choices
                .into_iter()
                .map(|keep| {
                    let (cs, ce) = clinic::resolve(c, keep, slots, entries, Timestamp::UNIX_EPOCH).unwrap_or_default();
                    let mut then: Vec<String> = ce
                        .iter()
                        .filter(|e| e.state == EntryState::Waiting)
                        .map(|e| format!("return {} to waiting", e.reference))
                        .collect();
                    then.extend(
                        cs.iter()
                            .filter(|s| s.state == SlotState::Open)
                            .map(|s| format!("reopen the {} slot", time_label(s, tz))),
                    );
                    let label = match keep {
                        Some(k) => {
                            let at = if c.slot_ids.len() > 1 {
                                slot(&k.slot_id).map(|s| format!(" at {}", time_label(s, tz))).unwrap_or_default()
                            } else {
                                String::new()
                            };
                            let head = format!("Keep {}{at}", reference(&k.entry_id));
                            if then.is_empty() { head } else { format!("{head}, {}", sentence(&then)) }
                        }
                        None => {
                            let s = sentence(&then);
                            let mut chars = s.chars();
                            chars.next().map(|f| f.to_uppercase().chain(chars).collect()).unwrap_or(s)
                        }
                    };
                    ClashOption { label, keep: keep.cloned() }
                })
                .collect();
            ClashView {
                id: c.id.clone(),
                kind: c.kind,
                title: CLASH_TITLE,
                slots: c.slot_ids.iter().filter_map(|id| slot(id)).map(|s| slot_label(s, lists, tz)).collect(),
                bookings,
                options,
            }
        })
        .collect()
}

/// Booking clashes now, for the clinic screen and the dashboard.
#[tauri::command]
pub fn clinic_clashes(app: AppHandle, state: State<App>) -> CommandResult<Vec<ClashView>> {
    let (clashes, slots, entries, lists) =
        state.with(|s| Ok((s.clinic_clashes()?, s.clinic_slots()?, s.clinic_entries()?, s.waitlists()?)))?;
    if clashes.is_empty() {
        return Ok(vec![]);
    }
    let by = sync::writers(&app);
    Ok(clash_views(&clashes, &slots, &entries, &lists, &state.tz, |e, id| by(e, id)))
}

/// Settle a clash: one undoable change, sent at once.
#[tauri::command]
pub fn resolve_clinic_clash(
    app: AppHandle,
    state: State<App>,
    clash_id: String,
    keep: Option<Pairing>,
) -> CommandResult<()> {
    state.with(|s| s.resolve_clinic_clash(&clash_id, keep.as_ref(), Timestamp::now()))?;
    sync::reviewed(&app);
    changed(&app);
    sync::soon(&app);
    Ok(())
}

#[derive(Serialize)]
pub struct ClinicData {
    lists: Vec<WaitList>,
    entries: Vec<Entry>,
    slots: Vec<Slot>,
    summary: Summary,
}

#[tauri::command]
pub fn clinic_data(state: State<App>) -> CommandResult<ClinicData> {
    state.with(|s| {
        let slots = s.clinic_slots()?;
        Ok(ClinicData { lists: s.waitlists()?, entries: s.clinic_entries()?, summary: clinic::summary(&slots), slots })
    })
}

#[tauri::command]
pub fn clinic_summary(state: State<App>) -> CommandResult<Summary> {
    state.with(|s| Ok(clinic::summary(&s.clinic_slots()?)))
}

#[tauri::command]
pub fn clinic_candidates(state: State<App>, slot_id: String) -> CommandResult<Vec<Candidate>> {
    state.with(|s| {
        let slot =
            s.clinic_slots()?.into_iter().find(|s| s.id == slot_id).ok_or_else(|| store::Error::NotFound(slot_id))?;
        Ok(clinic::candidates(&s.clinic_entries()?, &slot, Timestamp::now(), &state.tz))
    })
}

#[tauri::command]
pub fn new_clinic_entry(list_id: String, reference: String, target: Date) -> Entry {
    Entry::new(list_id, reference, target, Timestamp::now())
}

#[tauri::command]
pub fn new_clinic_slot(list_id: String, start: Timestamp) -> Slot {
    Slot::new(list_id, start, Timestamp::now())
}

#[tauri::command]
pub fn save_clinic_entry(app: AppHandle, state: State<App>, entry: Entry) -> CommandResult<Entry> {
    let saved = state.with(|s| s.save_clinic_entry(entry, Timestamp::now()))?;
    changed(&app);
    Ok(saved)
}

#[tauri::command]
pub fn save_clinic_slot(app: AppHandle, state: State<App>, slot: Slot) -> CommandResult<Slot> {
    let saved = state.with(|s| s.save_clinic_slot(slot, Timestamp::now()))?;
    changed(&app);
    Ok(saved)
}

#[tauri::command]
pub fn contact_clinic_entry(
    app: AppHandle,
    state: State<App>,
    slot_id: String,
    revision: u32,
    contact: ContactInput,
) -> CommandResult<()> {
    state.with(|s| s.contact_clinic_entry(&slot_id, revision, contact, Timestamp::now(), &state.tz))?;
    changed(&app);
    sync::soon(&app);
    Ok(())
}

#[tauri::command]
pub fn close_clinic_slot(
    app: AppHandle,
    state: State<App>,
    slot_id: String,
    revision: u32,
    entry_id: Option<String>,
) -> CommandResult<()> {
    state.with(|s| s.close_clinic_slot(&slot_id, revision, entry_id.as_deref(), Timestamp::now(), &state.tz))?;
    changed(&app);
    // Another device may be offering the same slot: send the outcome now,
    // not after the usual quiet pause.
    sync::soon(&app);
    Ok(())
}

pub fn planned(state: &App, from: Timestamp, to: Timestamp, settings: &Settings) -> Vec<Reminder> {
    state
        .with(|s| {
            let lists = s.waitlists()?;
            Ok(s.clinic_slots()?
                .iter()
                .flat_map(|slot| {
                    let name = lists.iter().find(|l| l.id == slot.list_id).map_or("Clinic", |l| l.name.as_str());
                    clinic::reminders(slot, name, from, to, settings, &state.tz)
                })
                .collect())
        })
        .unwrap_or_default()
}
