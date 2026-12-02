//! Reader tests. Every sentence is made up; none comes from real work.

use super::*;
use ActivityType as T;

fn today() -> Date {
    "2026-11-04".parse().unwrap() // a Wednesday
}

fn r(text: &str) -> Reading {
    read(text, today(), &HashMap::new())
}

/// Type, quantity and unit for one sentence.
#[track_caller]
fn expect(text: &str, activity: ActivityType, quantity: Option<f64>, unit: Option<&str>) -> Reading {
    let got = r(text);
    assert_eq!((got.activity, got.quantity, got.unit.as_deref()), (activity, quantity, unit), "{text}: {got:#?}");
    got
}

#[test]
fn every_activity_type_is_recognised() {
    let cases: &[(&str, ActivityType, Option<f64>, Option<&str>)] = &[
        ("Booked 6 patients into Thursday's clinic", T::Booking, Some(6.0), Some("patients")),
        ("Rescheduled 4 follow-up appointments", T::Booking, Some(4.0), Some("appointments")),
        ("Offered 3 patients earlier dates", T::Booking, Some(3.0), Some("patients")),
        ("Filled 14 of 16 ENT cancellation slots", T::CancellationSlots, Some(14.0), Some("cancellation slots")),
        ("Backfilled 2 slots from the reserve list", T::CancellationSlots, Some(2.0), Some("slots")),
        ("Validated 40 RTT pathways on the ortho waiting list", T::WaitingList, Some(40.0), Some("pathways")),
        ("Processed 30 referrals", T::WaitingList, Some(30.0), Some("referrals")),
        ("Triaged 18 new referrals for the consultant", T::WaitingList, Some(18.0), Some("referrals")),
        ("Chased 3 POs for dressings", T::Chasing, Some(3.0), Some("purchase orders")),
        ("Followed up 7 outstanding referrals with GP practices", T::Chasing, Some(7.0), Some("referrals")),
        ("Ordered 20 boxes of gloves for both sites", T::Procurement, Some(20.0), Some("boxes")),
        ("Reconciled 15 invoices against purchase orders", T::Procurement, Some(15.0), Some("invoices")),
        ("Ordered £350 of printer toner", T::Procurement, Some(350.0), Some("£")),
        ("Compiled the monthly DNA report", T::Reporting, None, Some("reports")),
        ("Audited 50 case notes for missing outcome forms", T::Reporting, Some(50.0), Some("records")),
        ("Called back 10 patients about their appointments", T::PatientContact, Some(10.0), Some("patients")),
        ("Answered about 40 calls on the switchboard", T::PatientContact, Some(40.0), Some("calls")),
        ("Checked in 25 patients at the front desk", T::PatientContact, Some(25.0), Some("patients")),
        ("Redacted 5 subject access requests", T::InformationGovernance, Some(5.0), Some("access requests")),
        ("Shredded the confidential waste", T::InformationGovernance, None, Some("confidential waste")),
        ("Created a new template for discharge letters", T::Improvement, Some(1.0), Some("templates")),
        ("Reduced DNAs by 15% across the clinic", T::Improvement, Some(15.0), Some("%")),
        ("Trained 2 new starters on the booking system", T::SupportingColleagues, Some(2.0), Some("colleagues")),
        ("Covered reception for a colleague who was off sick", T::SupportingColleagues, Some(1.0), Some("colleagues")),
        ("Passed my information governance training", T::OwnLearning, None, Some("courses")),
        ("Attended a course on customer service", T::OwnLearning, Some(1.0), Some("courses")),
        ("Resolved a complaint about parking", T::Complaints, Some(1.0), Some("complaints")),
        ("Investigated 2 complaints about waiting times", T::Complaints, Some(2.0), Some("complaints")),
        ("Minuted the governance meeting", T::Meetings, None, Some("meetings")),
        ("Arranged 4 MDT meetings", T::Meetings, Some(4.0), Some("meetings")),
        ("Datixed an incident in the waiting room", T::HealthSafety, Some(1.0), Some("incidents")),
        ("Completed a risk assessment for the reception desk", T::HealthSafety, Some(1.0), Some("risk assessments")),
        ("Logged 2 near misses on Datix", T::HealthSafety, Some(2.0), Some("incidents")),
        ("Typed 20 clinic letters", T::Correspondence, Some(20.0), Some("letters")),
        ("Scanned 45 referrals into the system", T::Correspondence, Some(45.0), Some("referrals")),
        ("Sent out 120 appointment letters", T::Correspondence, Some(120.0), Some("letters")),
        ("Did loads of filing", T::Correspondence, None, None),
        ("Spent £1,200 on stationery", T::Procurement, Some(1200.0), Some("£")),
        ("Spent the morning validating pathways", T::WaitingList, None, Some("pathways")),
        ("Weekly report sent to the manager", T::Reporting, None, Some("reports")),
        ("Had a quiet afternoon", T::Other, None, None),
    ];
    assert!(cases.len() >= 40);
    for (text, activity, quantity, unit) in cases {
        expect(text, *activity, *quantity, *unit);
    }
    let seen: std::collections::HashSet<_> = cases.iter().map(|c| c.1).collect();
    for t in ActivityType::ALL {
        assert!(seen.contains(&t), "no sentence for {t:?}");
    }
}

#[test]
fn parts_of_a_total() {
    for text in [
        "Filled 14 of 16 cancellation slots",
        "Filled 14 out of 16 cancellation slots",
        "Filled 14 of the 16 cancellation slots",
        "Filled 14/16 cancellation slots",
    ] {
        let got = r(text);
        assert_eq!((got.quantity, got.of_total), (Some(14.0), Some(16.0)), "{text}");
        assert_eq!(got.unit.as_deref(), Some("cancellation slots"), "{text}");
    }
    let all = r("Filled all 8 slots on the Saturday list");
    assert_eq!((all.quantity, all.of_total, all.all), (Some(8.0), Some(8.0), true));
    let all = r("Sent text reminders to all the patients");
    assert!(all.all);
    assert_eq!(all.quantity, None, "no number given");
}

#[test]
fn number_words_ranges_money_and_percentages() {
    assert_eq!(r("Rebooked twelve patients").quantity, Some(12.0));
    assert_eq!(r("Rang round a dozen patients").quantity, Some(12.0));
    assert_eq!(r("Rebooked half a dozen patients").quantity, Some(6.0));
    assert_eq!(r("Chased a couple of referrals").quantity, Some(2.0));
    assert_eq!(r("Validated twenty-three pathways").quantity, Some(23.0));
    assert_eq!(r("Validated twenty three pathways").quantity, Some(23.0));
    assert_eq!(r("Sent out one hundred and twenty letters").quantity, Some(120.0));
    assert_eq!(r("Sent out 1,250 letters").quantity, Some(1250.0));
    let range = r("Called back 10 to 12 patients");
    assert_eq!((range.quantity, range.quantity_to), (Some(10.0), Some(12.0)));
    let range = r("Pulled together 2-3 slides for the board report");
    assert_eq!((range.quantity, range.quantity_to), (Some(2.0), Some(3.0)));
    let range = r("Booked between 5 and 7 patients");
    assert_eq!((range.quantity, range.quantity_to), (Some(5.0), Some(7.0)));
    let money = r("Saved £1.5k on agency costs");
    assert_eq!((money.quantity, money.unit.as_deref()), (Some(1500.0), Some("£")));
    assert_eq!(r("Ordered 40 pounds of stationery").unit.as_deref(), Some("£"));
    let pct = r("Cut DNAs by 20 per cent");
    assert_eq!((pct.quantity, pct.unit.as_deref()), (Some(20.0), Some("%")));
}

#[test]
fn times_dates_and_durations_are_not_counts() {
    assert_eq!(r("Booked 3 patients at 10:30").quantity, Some(3.0));
    assert_eq!(r("Booked patients at 9am").quantity, None);
    assert_eq!(r("Booked patients on 3 November").quantity, None);
    assert_eq!(r("Spent 2 hours validating pathways").quantity, None);
    let text = r("Validated pathways for 3 days");
    assert_eq!(text.quantity, None);
}

#[test]
fn phone_numbers_ids_postcodes_times_and_dates_are_not_counts() {
    // Phone numbers, health numbers and postcodes.
    for text in [
        "Rang 07700 900123 back",
        "Rang 07700900123 back",
        "Called +44 28 9012 3456 about the slot",
        "Called 0161 496 0000 to confirm",
        "Rang 07700-900123 back",
        "Updated 943 476 5919 on the system",
        "Updated 9434765919 on the system",
        "Sent the letter to BT9 7AB",
        "Sent the letter to LS1 4AP",
    ] {
        assert_eq!(r(text).quantity, None, "{text}: {:#?}", r(text));
    }
    // References and IDs.
    for text in [
        "Chased ref 12345",
        "Chased invoice 4521",
        "Chased PO #4521",
        "Moved the patient to ward 7",
        "Logged ticket 88123 with IT",
        "Closed the case 20261204",
    ] {
        assert_eq!(r(text).quantity, None, "{text}: {:#?}", r(text));
    }
    // Times and dates.
    for text in [
        "Booked the room for 14:30",
        "Sent the letters by 14.30",
        "Booked the interpreter for 9 am",
        "Booked patients on 02/12",
        "Booked patients on 02/12/2026",
        "Booked patients on 2026-12-02",
        "Validated pathways in 2026",
    ] {
        assert_eq!(r(text).quantity, None, "{text}: {:#?}", r(text));
    }
    // A real count next to an ID is still read.
    expect("Booked 3 patients, ref 12345678", T::Booking, Some(3.0), Some("patients"));
    expect("Rang 07700 900123 and booked 2 patients", T::PatientContact, None, None);
    assert_eq!(r("Rang 07700 900123 and booked 2 patients").more[0].quantity, Some(2.0));
    expect("Filled 30 cancellation slots in 2026", T::CancellationSlots, Some(30.0), Some("cancellation slots"));
    expect("Filled 3/4 cancellation slots", T::CancellationSlots, Some(3.0), Some("cancellation slots"));
    expect("Ordered £150000 of stock", T::Procurement, Some(150000.0), Some("£"));
    expect("Sent out 1,200 appointment letters", T::Correspondence, Some(1200.0), Some("letters"));
    expect("Answered 0 complaints", T::Complaints, Some(0.0), Some("complaints"));
}

#[test]
fn outcomes_and_polarity() {
    let got = r("Filled 14 of 16 ENT cancellation slots, so no RTT breaches");
    assert_eq!(got.outcome.as_deref(), Some("so no RTT breaches"));
    assert_eq!(got.polarity, Polarity::Positive, "'no' flips 'breaches'");
    let got = r("Created a new template for discharge letters, which saved about 2 hours a week");
    assert_eq!(got.outcome.as_deref(), Some("which saved about 2 hours a week"));
    assert_eq!(got.polarity, Polarity::Positive);
    let got = r("Chased the lab results, resulting in 2 breaches anyway");
    assert_eq!(got.polarity, Polarity::Negative);
    let got = r("Validated the cardiology list. All patients now on track.");
    assert_eq!(got.outcome.as_deref(), Some("All patients now on track"));
    assert_eq!(got.polarity, Polarity::Positive);
    let got = r("Escalated 2 breaches to the service manager. Both are now booked.");
    assert_eq!(got.outcome.as_deref(), Some("Both are now booked"));
    assert!(got.more.is_empty(), "a result sentence is not more work");
    let got = r("Escalated 2 breaches to the service manager");
    assert_eq!(got.polarity, Polarity::Neutral, "the object is not the outcome");
    assert_eq!(r("Booked 6 patients").outcome, None);
}

#[test]
fn negatives_mean_the_work_did_not_happen() {
    for text in [
        "Couldn't book the interpreter for Friday",
        "Could not book 3 patients because clinic was full",
        "Wasn't able to finish the audit because the system was down",
        "Didn't manage to chase the POs",
        "Unable to fill the slots",
    ] {
        let got = r(text);
        assert!(got.negated, "{text}");
        assert_eq!(got.polarity, Polarity::Negative, "{text}");
    }
    assert!(!r("Booked 6 patients, no problems").negated);
    assert_eq!(r("Could not book 3 patients").quantity, Some(3.0));
}

#[test]
fn time_words_name_a_day_in_the_past() {
    let day = |t: &str| r(t).day.map(|d| d.to_string());
    assert_eq!(day("Chased 3 POs yesterday").as_deref(), Some("2026-11-03"));
    assert_eq!(day("Booked 6 patients today").as_deref(), Some("2026-11-04"));
    assert_eq!(day("Minuted the meeting on Monday").as_deref(), Some("2026-11-02"));
    assert_eq!(day("Minuted the meeting last Wednesday").as_deref(), Some("2026-10-28"));
    assert_eq!(day("Followed up referrals last Friday").as_deref(), Some("2026-10-30"));
    assert_eq!(day("Reconciled 15 invoices on 2 Nov").as_deref(), Some("2026-11-02"));
    assert_eq!(day("Reconciled 15 invoices on 20th December").as_deref(), Some("2025-12-20"));
    let by = r("Sent the report by Friday");
    assert_eq!((by.time.as_deref(), by.day), (Some("by Friday"), None));
    assert_eq!(r("Validated pathways this week").time.as_deref(), Some("this week"));
    assert_eq!(r("Booked 6 patients").time, None);
}

#[test]
fn several_things_in_one_entry() {
    let got = r("Booked 6 patients and chased 2 POs");
    assert_eq!((got.activity, got.quantity), (T::Booking, Some(6.0)));
    assert_eq!(got.more.len(), 1);
    assert_eq!((got.more[0].activity, got.more[0].quantity), (T::Chasing, Some(2.0)));
    assert_eq!(got.more[0].unit.as_deref(), Some("purchase orders"));
    let got = r("Typed 20 letters; scanned 10 referrals, then filed the post");
    assert_eq!(got.more.len(), 2);
    let got = r("Sorted and filed the post");
    assert_eq!(got.more.len(), 1, "two verbs, one job each");
}

#[test]
fn a_bare_number_shares_the_unit_of_the_same_kind_of_work() {
    let got = r("Filled 4 and booked 6 cancellation slots");
    assert_eq!((got.activity, got.quantity), (T::CancellationSlots, Some(4.0)));
    assert_eq!(got.unit.as_deref(), Some("cancellation slots"), "{got:#?}");
    assert_eq!(got.key, "fill|cancellation slots");
    assert_eq!(got.more[0].unit.as_deref(), Some("cancellation slots"));
    let got = r("Booked 6 and rebooked 4 patients");
    assert_eq!(got.unit.as_deref(), Some("patients"));
    // Different work: the unit is not shared.
    let got = r("Booked 6 and chased 2 POs");
    assert_eq!((got.quantity, got.unit.as_deref()), (Some(6.0), None));
    assert_eq!(got.more[0].unit.as_deref(), Some("purchase orders"));
    // A clause with its own unit keeps it.
    assert_eq!(r("Booked 6 patients and chased 2 POs").unit.as_deref(), Some("patients"));
    assert_eq!(r("Chased 2 POs and booked 6").more[0].unit, None, "nothing after the last clause");
}

#[test]
fn but_starts_a_new_clause() {
    let got = r("Couldn't book 3 patients but chased 2 POs");
    assert!(got.negated);
    assert_eq!(got.more.len(), 1);
    let chased = &got.more[0];
    assert_eq!((chased.activity, chased.quantity, chased.negated), (T::Chasing, Some(2.0), false));
    assert!(r("Booked 6 patients but no problems").more.is_empty(), "no verb after 'but', no new clause");
}

#[test]
fn scope_competencies_and_ksf() {
    let got = r("Organised the away day for the whole directorate");
    assert_eq!(got.scope_level, Some(ScopeLevel::Service));
    assert_eq!(r("Ordered gloves for both sites").scope_level, Some(ScopeLevel::MultiSite));
    assert_eq!(r("Set up a shared tracker for the team").scope_level, Some(ScopeLevel::Team));
    let got = r("Filled 14 of 16 cancellation slots");
    assert!(got.competencies.contains(&Competency::Prioritising));
    assert!(got.ksf.contains(&"g5".to_string()));
    let mut sorted = got.ksf.clone();
    sort_ksf(&mut sorted);
    assert_eq!(sorted, got.ksf, "KSF ids come sorted");
    assert!(r("Covered reception for a colleague").competencies.contains(&Competency::Teamwork));
    assert!(got.ksf.iter().all(|k| valid_ksf(k)));
}

#[test]
fn confidence_rises_with_what_was_found() {
    let full = r("Filled 14 of 16 cancellation slots yesterday");
    let some = r("Did the slots");
    let none = r("Had a quiet afternoon");
    assert!(full.confidence > some.confidence && some.confidence > none.confidence);
    assert!(full.confidence <= 100);
    assert!(none.confidence < 30);
}

#[test]
fn learned_corrections_apply_to_the_same_verb_and_unit() {
    let first = r("Sorted 4 post bags");
    let mut learned = HashMap::new();
    learned.insert(
        first.key.clone(),
        Learned {
            key: first.key.clone(),
            activity: Some(T::Procurement),
            unit: Some("bags".into()),
            competencies: Some(vec![Competency::Teamwork]),
            ksf: None,
            examples: 1,
            extra: Default::default(),
        },
    );
    let next = read("Sorted 9 post bags for site B", today(), &learned);
    assert_eq!(next.key, first.key);
    assert_eq!((next.activity, next.unit.as_deref()), (T::Procurement, Some("bags")));
    assert_eq!(next.competencies, vec![Competency::Teamwork], "cue words do not add to a learned set");
    assert!(next.learned && next.confidence >= 85);
    let other = read("Typed 9 letters", today(), &learned);
    assert!(!other.learned);
}

#[test]
fn reread_keeps_what_the_user_fixed() {
    let old = Reading { activity: T::Meetings, quantity: Some(7.0), ..r("Booked 6 patients") };
    let fixed = [Field::Activity, Field::Quantity];
    let again = reread("Booked 6 patients into clinic", today(), &HashMap::new(), Some((&old, &fixed)));
    assert_eq!((again.activity, again.quantity), (T::Meetings, Some(7.0)));
    assert_eq!(again.unit.as_deref(), Some("patients"), "unfixed fields are read again");
}

#[test]
fn odd_input_never_panics() {
    let long = "Booked 6 patients and ".repeat(200);
    for text in [
        "",
        "   ",
        "...",
        "14 of 16",
        "of of of",
        "all",
        "£",
        "%",
        "a",
        "Booked 999999999999999999999 patients",
        "Filled 16 of 14 slots",
        "🙂 booked 3 patients 🙂",
        "Rebooked Ünïcödé patients — twelve of them",
        "between and to of",
        "on the 31st of February",
        &long,
    ] {
        let got = r(text);
        assert!(got.confidence <= 100, "{text}");
        assert!(got.quantity.is_none_or(|q| q.is_finite()), "{text}");
    }
    assert_eq!(r("Filled 16 of 14 slots").of_total, None, "a total smaller than the part is ignored");
    assert_eq!(r("Rebooked Ünïcödé patients — twelve of them").activity, T::Booking);
}

#[test]
fn screen_checks_masks_or_keeps() {
    let text = "Rebooked Mrs Smith into the 2pm slot";
    let found = screen(text, Choice::Check, 2026).unwrap_err();
    assert_eq!(found.len(), 1);
    assert_eq!(screen(text, Choice::Mask, 2026).unwrap(), "Rebooked [name] into the 2pm slot");
    assert_eq!(screen(text, Choice::Keep, 2026).unwrap(), text);
    assert_eq!(screen("Booked 6 patients", Choice::Check, 2026).unwrap(), "Booked 6 patients");
}

#[test]
fn catalogue_names_every_id() {
    let c = catalogue();
    assert_eq!((c.activities.len(), c.competencies.len(), c.ksf.len()), (16, 12, 30));
    for t in ActivityType::ALL {
        assert_eq!(ActivityType::from_id(t.id()), Some(t));
    }
    for k in Competency::ALL {
        assert_eq!(Competency::from_id(k.id()), Some(k));
    }
}
