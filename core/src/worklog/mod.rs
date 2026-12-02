//! The work log: one or two sentences about something you finished. A rule
//! reader (no AI, nothing leaves the device) picks out what was done, how
//! many, the outcome and the skills it shows. Its guess never blocks a save;
//! every part can be corrected afterwards, and a correction is remembered for
//! next time.
//!
//! The activity types, the mapping to Udyoga's 12 competency ids and to NHS
//! KSF dimensions are Sachiva's own design, not an official NHS list. The
//! word lists live in `data/*.toml` so they are easy to extend.

pub mod achievements;
pub mod friday;
pub mod harvest;
mod lexicon;
mod reader;
pub mod review;
pub mod share;
pub mod star;
pub mod talk;
pub mod totals;

use std::collections::HashMap;

use jiff::Timestamp;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::checker::{self, Finding};

pub use achievements::{Achievements, Gap, Milestone, Progress};
pub use harvest::{Offer, Source, SourceKind};
pub use reader::read;
pub use totals::{Filter, Period, Tally, Totals, Week};

/// Longest entry text, in characters.
pub const MAX_TEXT: usize = 1000;
/// Largest quantity a reading or a correction may hold.
pub const MAX_QUANTITY: f64 = 1_000_000_000.0;

/// What kind of work an entry records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityType {
    Booking,
    CancellationSlots,
    WaitingList,
    Chasing,
    Procurement,
    Reporting,
    PatientContact,
    InformationGovernance,
    Improvement,
    SupportingColleagues,
    OwnLearning,
    Complaints,
    Meetings,
    HealthSafety,
    Correspondence,
    /// The reader could not tell.
    #[default]
    Other,
}

impl ActivityType {
    pub const ALL: [ActivityType; 16] = [
        ActivityType::Booking,
        ActivityType::CancellationSlots,
        ActivityType::WaitingList,
        ActivityType::Chasing,
        ActivityType::Procurement,
        ActivityType::Reporting,
        ActivityType::PatientContact,
        ActivityType::InformationGovernance,
        ActivityType::Improvement,
        ActivityType::SupportingColleagues,
        ActivityType::OwnLearning,
        ActivityType::Complaints,
        ActivityType::Meetings,
        ActivityType::HealthSafety,
        ActivityType::Correspondence,
        ActivityType::Other,
    ];

    pub fn id(self) -> &'static str {
        match self {
            ActivityType::Booking => "booking",
            ActivityType::CancellationSlots => "cancellation_slots",
            ActivityType::WaitingList => "waiting_list",
            ActivityType::Chasing => "chasing",
            ActivityType::Procurement => "procurement",
            ActivityType::Reporting => "reporting",
            ActivityType::PatientContact => "patient_contact",
            ActivityType::InformationGovernance => "information_governance",
            ActivityType::Improvement => "improvement",
            ActivityType::SupportingColleagues => "supporting_colleagues",
            ActivityType::OwnLearning => "own_learning",
            ActivityType::Complaints => "complaints",
            ActivityType::Meetings => "meetings",
            ActivityType::HealthSafety => "health_safety",
            ActivityType::Correspondence => "correspondence",
            ActivityType::Other => "other",
        }
    }

    pub fn from_id(id: &str) -> Option<ActivityType> {
        ActivityType::ALL.into_iter().find(|t| t.id() == id)
    }

    /// Plain words for the user.
    pub fn label(self) -> &'static str {
        match self {
            ActivityType::Booking => "Booking",
            ActivityType::CancellationSlots => "Cancelled slots",
            ActivityType::WaitingList => "Waiting list and RTT",
            ActivityType::Chasing => "Chasing",
            ActivityType::Procurement => "Orders and stock",
            ActivityType::Reporting => "Reports and data",
            ActivityType::PatientContact => "Patient contact",
            ActivityType::InformationGovernance => "Information governance",
            ActivityType::Improvement => "Improving how we work",
            ActivityType::SupportingColleagues => "Supporting colleagues",
            ActivityType::OwnLearning => "My learning",
            ActivityType::Complaints => "Complaints and concerns",
            ActivityType::Meetings => "Meetings and diaries",
            ActivityType::HealthSafety => "Health and safety",
            ActivityType::Correspondence => "Letters and records",
            ActivityType::Other => "Not sure yet",
        }
    }
}

/// Udyoga's 12 competency ids (see udyoga `lib/domain/companion.dart`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Competency {
    Prioritising,
    Accuracy,
    Communication,
    Teamwork,
    ProblemSolving,
    Improvement,
    Service,
    Confidentiality,
    Systems,
    Supporting,
    Pressure,
    Values,
}

impl Competency {
    pub const ALL: [Competency; 12] = [
        Competency::Prioritising,
        Competency::Accuracy,
        Competency::Communication,
        Competency::Teamwork,
        Competency::ProblemSolving,
        Competency::Improvement,
        Competency::Service,
        Competency::Confidentiality,
        Competency::Systems,
        Competency::Supporting,
        Competency::Pressure,
        Competency::Values,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Competency::Prioritising => "prioritising",
            Competency::Accuracy => "accuracy",
            Competency::Communication => "communication",
            Competency::Teamwork => "teamwork",
            Competency::ProblemSolving => "problem_solving",
            Competency::Improvement => "improvement",
            Competency::Service => "service",
            Competency::Confidentiality => "confidentiality",
            Competency::Systems => "systems",
            Competency::Supporting => "supporting",
            Competency::Pressure => "pressure",
            Competency::Values => "values",
        }
    }

    pub fn from_id(id: &str) -> Option<Competency> {
        Competency::ALL.into_iter().find(|c| c.id() == id)
    }

    pub fn label(self) -> &'static str {
        match self {
            Competency::Prioritising => "Prioritising",
            Competency::Accuracy => "Accuracy",
            Competency::Communication => "Communication",
            Competency::Teamwork => "Teamwork",
            Competency::ProblemSolving => "Problem solving",
            Competency::Improvement => "Improving things",
            Competency::Service => "Service to patients",
            Competency::Confidentiality => "Confidentiality",
            Competency::Systems => "Systems",
            Competency::Supporting => "Supporting others",
            Competency::Pressure => "Working under pressure",
            Competency::Values => "Values",
        }
    }
}

/// The 30 NHS KSF dimensions: id and name.
pub const KSF: [(&str, &str); 30] = [
    ("core1", "Core 1 Communication"),
    ("core2", "Core 2 Personal and people development"),
    ("core3", "Core 3 Health, safety and security"),
    ("core4", "Core 4 Service improvement"),
    ("core5", "Core 5 Quality"),
    ("core6", "Core 6 Equality and diversity"),
    ("hwb1", "HWB1 Promotion of health and wellbeing"),
    ("hwb2", "HWB2 Assessment and care planning"),
    ("hwb3", "HWB3 Protection of health and wellbeing"),
    ("hwb4", "HWB4 Enablement"),
    ("hwb5", "HWB5 Provision of care"),
    ("hwb6", "HWB6 Assessment and treatment planning"),
    ("hwb7", "HWB7 Interventions and treatments"),
    ("hwb8", "HWB8 Biomedical investigation"),
    ("hwb9", "HWB9 Equipment and devices"),
    ("hwb10", "HWB10 Products for health and wellbeing"),
    ("ef1", "EF1 Systems, vehicles and equipment"),
    ("ef2", "EF2 Environments and buildings"),
    ("ef3", "EF3 Transport and logistics"),
    ("ik1", "IK1 Information processing"),
    ("ik2", "IK2 Information collection and analysis"),
    ("ik3", "IK3 Knowledge and information resources"),
    ("g1", "G1 Learning and development"),
    ("g2", "G2 Development and innovation"),
    ("g3", "G3 Procurement and commissioning"),
    ("g4", "G4 Financial management"),
    ("g5", "G5 Services and project management"),
    ("g6", "G6 People management"),
    ("g7", "G7 Capacity and capability"),
    ("g8", "G8 Public relations and marketing"),
];

pub fn valid_ksf(id: &str) -> bool {
    KSF.iter().any(|(k, _)| *k == id)
}

/// Sort KSF ids in the order of [`KSF`] and drop repeats.
pub fn sort_ksf(ids: &mut Vec<String>) {
    ids.sort_by_key(|id| KSF.iter().position(|(k, _)| k == id).unwrap_or(usize::MAX));
    ids.dedup();
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Polarity {
    Positive,
    Negative,
    #[default]
    Neutral,
}

/// How far the work reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScopeLevel {
    Team,
    Clinic,
    Site,
    MultiSite,
    Service,
    Organisation,
}

/// What the reader made of an entry. Every field is a guess the user can fix.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Reading {
    pub activity: ActivityType,
    /// The verb's base form ("fill" for "filled").
    pub verb: Option<String>,
    /// The object phrase as found ("cancellation slots").
    pub object: Option<String>,
    pub quantity: Option<f64>,
    /// The top of a range: "10 to 12 calls".
    pub quantity_to: Option<f64>,
    /// "14 of 16": the 16.
    pub of_total: Option<f64>,
    /// "all the slots", "all 16 slots".
    pub all: bool,
    pub unit: Option<String>,
    /// "couldn't book": the work did not happen.
    pub negated: bool,
    pub outcome: Option<String>,
    pub polarity: Polarity,
    pub scope: Option<String>,
    pub scope_level: Option<ScopeLevel>,
    /// The time words found, such as "yesterday" or "by Friday".
    pub time: Option<String>,
    /// The day those words point to, when they name one.
    pub day: Option<Date>,
    pub competencies: Vec<Competency>,
    pub ksf: Vec<String>,
    /// 0 to 100: how sure the reader is.
    pub confidence: u8,
    /// What corrections are remembered under: "verb|unit".
    pub key: String,
    /// A remembered correction was applied.
    pub learned: bool,
    /// Further things done in the same entry: "booked 6 and chased 2 POs".
    pub more: Vec<Reading>,
}

/// A correction remembered from the user, applied to later entries with the
/// same key. Only the fields the user fixed are set.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Learned {
    pub key: String,
    pub activity: Option<ActivityType>,
    /// `Some("")` means the user removed the unit.
    pub unit: Option<String>,
    pub competencies: Option<Vec<Competency>>,
    pub ksf: Option<Vec<String>>,
    /// How many corrections went into it.
    pub examples: u32,
    /// Fields written by a newer Sachiva, kept so saving here does not drop them.
    #[serde(flatten)]
    pub extra: crate::model::Extra,
}

/// The parts of an entry the user corrected. Reading the text again keeps them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Field {
    Activity,
    Quantity,
    OfTotal,
    Unit,
    Competencies,
    Ksf,
    Day,
}

/// One work-log entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    /// The day the work was done.
    pub day: Date,
    /// As typed, after any masking.
    pub text: String,
    pub reading: Reading,
    #[serde(default)]
    pub user_fixed: Vec<Field>,
    #[serde(default)]
    pub archived: bool,
    /// What Sachiva already knew was finished, when the entry came from an
    /// "Add to log?" suggestion.
    #[serde(default)]
    pub source: Option<Source>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub revision: u32,
    /// Fields written by a newer Sachiva, kept so saving here does not drop them.
    #[serde(flatten)]
    pub extra: crate::model::Extra,
}

/// What to do when the confidentiality checker finds something.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Choice {
    /// Stop and show the findings.
    #[default]
    Check,
    /// Replace each finding with a placeholder such as `[name]`.
    Mask,
    /// Save as typed: the user saw the warning and chose to keep it.
    Keep,
}

/// Run the checker on `text` before it is saved. Clean text, or text the
/// user chose to mask or keep, comes back ready to save; otherwise the
/// findings come back and nothing is saved.
pub fn screen(text: &str, choice: Choice, this_year: i32) -> Result<String, Vec<Finding>> {
    let findings = checker::check(text, this_year);
    if findings.is_empty() {
        return Ok(text.to_owned());
    }
    match choice {
        Choice::Check => Err(findings),
        Choice::Keep => Ok(text.to_owned()),
        Choice::Mask => Ok(checker::mask(text, &findings)),
    }
}

/// Ids and labels for the UI, so the names live in one place.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalogue {
    pub activities: Vec<Named>,
    pub competencies: Vec<Named>,
    pub ksf: Vec<Named>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Named {
    pub id: &'static str,
    pub label: &'static str,
}

pub fn catalogue() -> Catalogue {
    Catalogue {
        activities: ActivityType::ALL.iter().map(|t| Named { id: t.id(), label: t.label() }).collect(),
        competencies: Competency::ALL.iter().map(|c| Named { id: c.id(), label: c.label() }).collect(),
        ksf: KSF.iter().map(|(id, label)| Named { id, label }).collect(),
    }
}

/// Read `text` and lay it over `old`, keeping the fields the user fixed.
pub(crate) fn reread(
    text: &str,
    today: Date,
    learned: &HashMap<String, Learned>,
    old: Option<(&Reading, &[Field])>,
) -> Reading {
    // A reader bug must never stop an entry being saved.
    let fresh = std::panic::catch_unwind(|| read(text, today, learned)).unwrap_or_default();
    let Some((old, fixed)) = old else { return fresh };
    let mut r = fresh;
    for f in fixed {
        match f {
            Field::Activity => r.activity = old.activity,
            Field::Quantity => {
                r.quantity = old.quantity;
                r.quantity_to = old.quantity_to;
            }
            Field::OfTotal => r.of_total = old.of_total,
            Field::Unit => r.unit = old.unit.clone(),
            Field::Competencies => r.competencies = old.competencies.clone(),
            Field::Ksf => r.ksf = old.ksf.clone(),
            Field::Day => r.day = old.day,
        }
    }
    r
}

#[cfg(test)]
mod tests;
