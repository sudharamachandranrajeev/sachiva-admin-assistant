//! Live: two simulated Sachiva devices sync their records through a real,
//! throwaway Brahma server (brahma/server/src/home.ts, Node 24+) on
//! loopback. Never the real server or a real account. Ignored by default
//! (an application firewall can hold loopback connections from freshly
//! built test binaries); run with
//! `BRAHMA_SERVER_TS=<path to home.ts> cargo test -p sachiva live -- --ignored`.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use brahma_sync::{Account, MemorySecretStore};
use sachiva_core::model::{Kind, Task};

use crate::sync::bridge::{device_names, put_device};
use crate::sync::pairing::{self, DENIED, EXPIRED, Joining, Offer, Step, pair_link};
use crate::sync::testkit::{Device, UTC, now};
use crate::sync::{APP, Pushed, Start, first_sync_with, push, server_devices, server_run};

const EMAIL: &str = "sync-test@example.com";
const PASSWORD: &str = "correct horse battery";

struct Server {
    _dir: tempfile::TempDir,
    child: Child,
    url: String,
    setup: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn home_ts() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("BRAHMA_SERVER_TS")?);
    let node = Command::new("node").arg("--version").output().ok()?;
    let v = String::from_utf8_lossy(&node.stdout);
    let major: u32 = v.trim().trim_start_matches('v').split('.').next()?.parse().ok()?;
    (major >= 24 && p.exists()).then_some(p)
}

fn start(home: &Path) -> Server {
    let dir = tempfile::tempdir().unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let ok = Command::new("node")
        .args([home.to_str().unwrap(), "init", &port.to_string()])
        .env("BRAHMA_SERVER_HOME", dir.path())
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(ok.success());
    let env_file = dir.path().join("server.env");
    let text: Vec<String> = std::fs::read_to_string(&env_file)
        .unwrap()
        .lines()
        .filter(|l| !l.starts_with("RATE_LIMIT_SCALE="))
        .map(|l| {
            if l.starts_with("HOST=") {
                "HOST=127.0.0.1".to_string()
            } else if l.starts_with("PORT=") {
                format!("PORT={port}")
            } else {
                l.to_string()
            }
        })
        .collect();
    let text = text.join("\n") + "\nRATE_LIMIT_SCALE=1000\n";
    std::fs::write(&env_file, &text).unwrap();
    let setup = text.lines().find_map(|l| l.strip_prefix("SETUP_CODE=")).unwrap_or("").to_string();
    let mut child = Command::new("node")
        .args([home.to_str().unwrap(), "serve"])
        .env("BRAHMA_SERVER_HOME", dir.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let started = Instant::now();
    let mut line = String::new();
    while !line.contains("listening") {
        line.clear();
        assert!(out.read_line(&mut line).unwrap() > 0, "the server stopped");
        assert!(started.elapsed() < Duration::from_secs(20), "the server did not start");
    }
    std::thread::spawn(move || for _ in out.lines() {});
    Server { _dir: dir, child, url: format!("http://127.0.0.1:{port}"), setup }
}

fn sync(account: &mut Account<MemorySecretStore>, d: &mut Device, force: bool) -> crate::sync::Cycle {
    let msg = d.store.borrow().work_log_message(&UTC, now()).unwrap();
    push(account, &d.store, &d.bridge, &mut d.sync, &msg, now(), force).unwrap()
}

#[test]
#[ignore = "needs a local Brahma server and loopback allowed; run with --ignored"]
fn records_sync_through_a_local_brahma_server() {
    let Some(home) = home_ts() else {
        eprintln!("skipped: needs Node 24+ and BRAHMA_SERVER_TS");
        return;
    };
    let server = start(&home);
    let (mut a, mut b) = (Device::new(), Device::new());
    let mut acc_a = Account::new(MemorySecretStore::default(), APP, "linux");
    acc_a.sign_up(&server.url, EMAIL, PASSWORD, &server.setup, a.sync.device_id()).unwrap();
    let mut acc_b = Account::new(MemorySecretStore::default(), APP, "linux");
    acc_b.sign_in(&server.url, EMAIL, PASSWORD, b.sync.device_id()).unwrap();
    put_device(&mut a.sync, "Ward laptop", "linux").unwrap();
    put_device(&mut b.sync, "Android phone", "android").unwrap();
    sync(&mut acc_a, &mut a, true);
    sync(&mut acc_b, &mut b, true);

    let mut tally = Task::new("Calls", now());
    tally.kind = Kind::Tally { unit: "calls".into() };
    let t = Task::new("Book interpreter", now());
    {
        let mut s = a.store.borrow_mut();
        s.save(&tally, now()).unwrap();
        s.save(&t, now()).unwrap();
        s.add_count(&tally.id, 3, "", now()).unwrap();
        s.log_done("Filled 14 of 16 ENT cancellation slots", &UTC, now()).unwrap();
    }
    let c = sync(&mut acc_a, &mut a, false);
    assert!(c.synced && matches!(c.pushed, Pushed::Synced { .. }));
    assert_eq!(a.store.borrow().queued().unwrap(), 0);
    let c = sync(&mut acc_b, &mut b, true);
    assert!(c.applied >= 4, "{c:?}");
    assert_eq!(b.records(), a.records());

    // Back the other way: a count and trash.
    {
        let mut s = b.store.borrow_mut();
        s.add_count(&tally.id, 4, "", now()).unwrap();
        s.delete(&t.id, now()).unwrap();
    }
    sync(&mut acc_b, &mut b, false);
    sync(&mut acc_a, &mut a, true);
    assert_eq!(a.store.borrow().counts_of(&tally.id).unwrap().iter().map(|c| c.delta).sum::<i64>(), 7);
    assert_eq!(a.store.borrow().trash().unwrap()[0].task.id, t.id);
    assert_eq!(a.records(), b.records());

    // The server lists both devices; each knows the other's name.
    for (acc, d) in [(&mut acc_a, &mut a), (&mut acc_b, &mut b)] {
        let ids = server_devices(acc, &mut d.sync).unwrap();
        assert!(ids.contains(&d.id()), "{ids:?}");
        assert_eq!(ids.len(), 2, "{ids:?}");
    }
    assert_eq!(device_names(&a.sync).unwrap().get(&b.id()).map(String::as_str), Some("Android phone"));
    assert_eq!(device_names(&b.sync).unwrap().get(&a.id()).map(String::as_str), Some("Ward laptop"));
}

/// One look from the new device: None while the other has not answered.
fn wait_for_grant(
    acc: &Account<MemorySecretStore>,
    joining: &Joining,
) -> Result<Option<brahma_sync::pairing::PairingGrant>, brahma_sync::SyncError> {
    joining.check(acc, Instant::now())
}

#[test]
#[ignore = "needs a local Brahma server and loopback allowed; run with --ignored"]
fn a_device_joins_by_pairing_through_a_local_brahma_server() {
    let Some(home) = home_ts() else {
        eprintln!("skipped: needs Node 24+ and BRAHMA_SERVER_TS");
        return;
    };
    let server = start(&home);
    let mut a = Device::new();
    let mut acc_a = Account::new(MemorySecretStore::default(), APP, "linux");
    acc_a.sign_up(&server.url, EMAIL, PASSWORD, &server.setup, a.sync.device_id()).unwrap();
    put_device(&mut a.sync, "Ward laptop", "linux").unwrap();
    sync(&mut acc_a, &mut a, true);
    {
        let mut s = a.store.borrow_mut();
        s.save(&Task::new("Book interpreter", now()), now()).unwrap();
        s.log_done("Filled 14 of 16 ENT cancellation slots", &UTC, now()).unwrap();
    }
    sync(&mut acc_a, &mut a, false);

    // A shows a code; B opens its link (as the phone's camera would).
    let mut offer = Offer::start(&mut acc_a, pairing::LIFETIME, Instant::now()).unwrap();
    let text = offer.link.to_string();
    assert!(text.starts_with("sachiva://pair?"), "{text}");
    assert!(!pairing::qr_svg(&text).unwrap().is_empty());
    let link = pair_link(&text).unwrap();
    assert_eq!(offer.check(&mut acc_a, Instant::now()), &Step::Showing, "nobody asked yet");

    let mut b = Device::new();
    let mut acc_b = Account::new(MemorySecretStore::default(), APP, "android");
    let joining = Joining::start(&mut acc_b, &link, "Pixel 8", pairing::LIFETIME, Instant::now()).unwrap();
    assert!(wait_for_grant(&acc_b, &joining).unwrap().is_none(), "waiting for A");

    // Both show the same code; A allows.
    let Step::Asked { name, code } = offer.check(&mut acc_a, Instant::now()).clone() else {
        panic!("A should be asked: {:?}", offer.step)
    };
    assert_eq!(name, "“Pixel 8” (Android)");
    assert_eq!(code, joining.ticket.code);
    assert!(matches!(offer.allow(&mut acc_a, Instant::now()).unwrap(), Step::Finishing { .. }));
    assert!(matches!(offer.check(&mut acc_a, Instant::now()), Step::Finishing { .. }), "B has not taken its keys yet");

    // B takes its keys, signs in and gets A's records: it had none, so no
    // Merge question.
    let grant = wait_for_grant(&acc_b, &joining).unwrap().expect("A allowed");
    acc_b.join(&joining.ticket, &grant, b.sync.device_id()).unwrap();
    assert!(acc_b.signed_in().unwrap());
    put_device(&mut b.sync, "Pixel 8", "android").unwrap();
    let c = sync(&mut acc_b, &mut b, true);
    assert!(c.synced && c.applied >= 2, "{c:?}");
    assert_eq!(b.records(), a.records());
    assert!(matches!(offer.check(&mut acc_a, Instant::now()), Step::Done { .. }));
    sync(&mut acc_a, &mut a, true);
    assert_eq!(device_names(&a.sync).unwrap().get(&b.id()).map(String::as_str), Some("Pixel 8"));

    // The link cannot be used twice.
    let mut acc_c = Account::new(MemorySecretStore::default(), APP, "windows");
    let reused = Joining::start(&mut acc_c, &link, "Spare", pairing::LIFETIME, Instant::now()).err().unwrap();
    assert!(reused.to_string().contains("expired or was already used"), "{reused}");
    // A signed-in device cannot join again.
    let again = Joining::start(&mut acc_b, &link, "Pixel 8", pairing::LIFETIME, Instant::now()).err().unwrap();
    assert!(again.to_string().contains("already syncs"), "{again}");

    // Deny: C asks, A denies, C is told and the code is gone.
    let mut offer = Offer::start(&mut acc_a, pairing::LIFETIME, Instant::now()).unwrap();
    let link = pair_link(&offer.link.to_string()).unwrap();
    let joining = Joining::start(&mut acc_c, &link, "Spare", pairing::LIFETIME, Instant::now()).unwrap();
    assert!(matches!(offer.check(&mut acc_a, Instant::now()), Step::Asked { .. }));
    assert_eq!(offer.deny(&mut acc_a), &Step::Ended { message: DENIED.into() });
    let denied = wait_for_grant(&acc_c, &joining).err().unwrap();
    assert!(denied.to_string().contains("declined"), "{denied}");
    assert!(offer.allow(&mut acc_a, Instant::now()).is_err(), "nothing left to allow");
    assert!(!acc_c.signed_in().unwrap());

    // Expiry (a short lifetime for the test): A's code runs out and is
    // withdrawn; the link then fails cleanly on a new device.
    let mut offer = Offer::start(&mut acc_a, Duration::from_millis(300), Instant::now()).unwrap();
    let link = pair_link(&offer.link.to_string()).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(offer.check(&mut acc_a, Instant::now()), &Step::Ended { message: EXPIRED.into() });
    let late = Joining::start(&mut acc_c, &link, "Spare", pairing::LIFETIME, Instant::now()).err().unwrap();
    assert!(late.to_string().contains("expired"), "{late}");

    // The new device's own clock: asked in time, but nobody allowed it.
    let mut offer = Offer::start(&mut acc_a, pairing::LIFETIME, Instant::now()).unwrap();
    let link = pair_link(&offer.link.to_string()).unwrap();
    let joining = Joining::start(&mut acc_c, &link, "Spare", Duration::from_millis(300), Instant::now()).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    let ran_out = wait_for_grant(&acc_c, &joining).err().unwrap();
    assert_eq!(ran_out.to_string(), pairing::JOIN_EXPIRED);
    offer.cancel(&mut acc_a);
    assert!(acc_a.pairing_finished(&offer.link).unwrap(), "cancel withdrew it");

    // A device that already holds records joins, then waits for Merge or
    // Use the account's data.
    let mut d = Device::new();
    d.store.borrow_mut().save(&Task::new("Order gloves", now()), now()).unwrap();
    let mut acc_d = Account::new(MemorySecretStore::default(), APP, "linux");
    let mut offer = Offer::start(&mut acc_a, pairing::LIFETIME, Instant::now()).unwrap();
    let link = pair_link(&offer.link.to_string()).unwrap();
    let joining = Joining::start(&mut acc_d, &link, "Home desk", pairing::LIFETIME, Instant::now()).unwrap();
    offer.check(&mut acc_a, Instant::now());
    offer.allow(&mut acc_a, Instant::now()).unwrap();
    let grant = wait_for_grant(&acc_d, &joining).unwrap().unwrap();
    acc_d.join(&joining.ticket, &grant, d.sync.device_id()).unwrap();
    assert_eq!(sync(&mut acc_d, &mut d, true).pushed, Pushed::NeedsChoice);
}

/// About 5,000 synthetic records across kinds: jobs, counts, clinic
/// references and slots, work-log entries and reminder answers.
fn fill(d: &Device) -> usize {
    use sachiva_core::clinic::{Entry as Ref, Slot};
    use sachiva_core::jiff::SignedDuration;
    use sachiva_core::reminders::{Ack, AckAction};
    use sachiva_core::waitlist::WaitList;

    let mut s = d.store.borrow_mut();
    let mut tallies = Vec::new();
    for i in 0..10 {
        let mut t = Task::new(format!("Tally {i}"), now());
        t.kind = Kind::Tally { unit: "calls".into() };
        s.save(&t, now()).unwrap();
        tallies.push(t);
    }
    let mut jobs = Vec::new();
    for i in 0..1490 {
        let t = Task::new(format!("Synthetic job {i:04}"), now());
        s.save(&t, now()).unwrap();
        jobs.push(t);
    }
    for i in 0..1500 {
        s.add_count(&tallies[i % tallies.len()].id, 1 + (i % 3) as i64, "", now()).unwrap();
    }
    let list = WaitList::new("Clinic A");
    s.save_waitlist(&list, now()).unwrap();
    let target: sachiva_core::jiff::civil::Date = "2026-12-14".parse().unwrap();
    for i in 0..500 {
        s.save_clinic_entry(Ref::new(list.id.clone(), format!("REF-{i:04}"), target, now()), now()).unwrap();
        let start = now() + SignedDuration::from_mins(15 * i);
        s.save_clinic_slot(Slot::new(list.id.clone(), start, now()), now()).unwrap();
    }
    for i in 0..700 {
        s.log_done(&format!("Typed {} clinic letters", 1 + i % 40), &UTC, now()).unwrap();
    }
    for (i, t) in jobs.iter().take(300).enumerate() {
        let moment = now() + SignedDuration::from_mins(i as i64);
        s.ack_reminder(&Ack::new(&t.id, moment, AckAction::Dismissed, None, moment)).unwrap();
    }
    drop(s);
    d.records().len()
}

fn size(d: &Device, name: &str) -> f64 {
    let p = d.dir.path().join(name);
    let mut bytes = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
    for side in ["-wal", "-shm"] {
        bytes += std::fs::metadata(format!("{}{side}", p.display())).map(|m| m.len()).unwrap_or(0);
    }
    bytes as f64 / 1_048_576.0
}

/// R6: the server keeps every batch (no compaction), so a new device pulls
/// the whole history. Times a first Merge of about 5,000 records, a fresh
/// device pulling them, and a cycle with nothing to do. Prints a table.
#[test]
#[ignore = "needs a local Brahma server and loopback allowed; run with --ignored"]
fn first_sync_of_5000_records_is_quick_enough() {
    let Some(home) = home_ts() else {
        eprintln!("skipped: needs Node 24+ and BRAHMA_SERVER_TS");
        return;
    };
    let server = start(&home);
    let mut a = Device::new();
    let t = Instant::now();
    let records = fill(&a);
    let made = t.elapsed();
    let mut acc_a = Account::new(MemorySecretStore::default(), APP, "linux");
    acc_a.sign_up(&server.url, EMAIL, PASSWORD, &server.setup, a.sync.device_id()).unwrap();
    assert_eq!(sync(&mut acc_a, &mut a, true).pushed, Pushed::NeedsChoice);

    // (a) Merge on A: every record goes out.
    let msg = a.store.borrow().work_log_message(&UTC, now()).unwrap();
    let t = Instant::now();
    let c = first_sync_with(
        Start::Merge,
        &a.store,
        &a.bridge,
        &mut a.sync,
        &msg,
        now(),
        || Ok(()),
        |st, between| server_run(&mut acc_a, st, between),
    )
    .unwrap();
    let merge = t.elapsed();
    assert!(c.synced, "{c:?}");
    assert_eq!(a.sync.pending().unwrap(), 0);
    assert_eq!(a.store.borrow().queued().unwrap(), 0);
    let rows: usize = a.bridge.conn.query_row("SELECT count(*) FROM brahma_rows", [], |r| r.get(0)).unwrap();

    // (b) A fresh device B pulls everything.
    let mut b = Device::new();
    let mut acc_b = Account::new(MemorySecretStore::default(), APP, "android");
    acc_b.sign_in(&server.url, EMAIL, PASSWORD, b.sync.device_id()).unwrap();
    let t = Instant::now();
    let c = sync(&mut acc_b, &mut b, true);
    let join = t.elapsed();
    assert!(c.applied >= records, "{c:?}");
    assert_eq!(b.records(), a.records());

    // (c) Nothing to do: asked (Sync now) and not asked (a background
    // cycle with nothing waiting).
    let t = Instant::now();
    let c = sync(&mut acc_a, &mut a, true);
    let steady_a = t.elapsed();
    assert_eq!((c.applied, c.held), (0, 0));
    let t = Instant::now();
    sync(&mut acc_b, &mut b, true);
    let steady_b = t.elapsed();
    let t = Instant::now();
    let c = sync(&mut acc_b, &mut b, false);
    let idle = t.elapsed();
    assert!(!c.synced);
    // Of which: building the work-log message (the app does it each cycle).
    let t = Instant::now();
    b.store.borrow().work_log_message(&UTC, now()).unwrap();
    let message = t.elapsed();

    // One more edit after all that.
    b.store.borrow_mut().save(&Task::new("One more", now()), now()).unwrap();
    let t = Instant::now();
    sync(&mut acc_b, &mut b, false);
    let one_b = t.elapsed();
    let t = Instant::now();
    let c = sync(&mut acc_a, &mut a, true);
    let one_a = t.elapsed();
    assert_eq!(c.applied, 1);

    let batches = rows.div_ceil(brahma_sync::engine::BATCH_SIZE as usize);
    eprintln!(
        "\nR6 first-sync timing ({records} records, {rows} rows in sync.db, {batches} batches of up to {} rows)",
        brahma_sync::engine::BATCH_SIZE
    );
    eprintln!("  making the records here (setup)      {:>8.2} s", made.as_secs_f64());
    eprintln!("  (a) Merge on A, pushing everything   {:>8.2} s", merge.as_secs_f64());
    eprintln!("  (b) fresh B pulls everything         {:>8.2} s", join.as_secs_f64());
    eprintln!("  (c) steady, Sync now on A            {:>8.3} s", steady_a.as_secs_f64());
    eprintln!("      steady, Sync now on B            {:>8.3} s", steady_b.as_secs_f64());
    eprintln!("      background, nothing waiting (B)  {:>8.3} s", idle.as_secs_f64());
    eprintln!("        of which the work-log message  {:>8.3} s", message.as_secs_f64());
    eprintln!("      one edit out (B)                 {:>8.3} s", one_b.as_secs_f64());
    eprintln!("      one edit in (A)                  {:>8.3} s", one_a.as_secs_f64());
    eprintln!("  A: sachiva.db {:.1} MB, sync.db {:.1} MB", size(&a, "sachiva.db"), size(&a, "sync.db"));
    eprintln!("  B: sachiva.db {:.1} MB, sync.db {:.1} MB", size(&b, "sachiva.db"), size(&b, "sync.db"));
    // The plan's limits (a debug build on a computer; a phone is slower).
    assert!(join.as_secs_f64() < 30.0, "a new device's first pull took {join:?}");
    for steady in [steady_a, steady_b, idle] {
        assert!(steady.as_secs_f64() < 1.0, "a cycle with nothing to do took {steady:?}");
    }
}

/// B joins A's account by pairing: A shows the code, B asks, A allows.
fn join(acc_a: &mut Account<MemorySecretStore>, d: &mut Device, name: &str) -> Account<MemorySecretStore> {
    let mut offer = Offer::start(acc_a, pairing::LIFETIME, Instant::now()).unwrap();
    let link = pair_link(&offer.link.to_string()).unwrap();
    let mut acc = Account::new(MemorySecretStore::default(), APP, "linux");
    let joining = Joining::start(&mut acc, &link, name, pairing::LIFETIME, Instant::now()).unwrap();
    assert!(matches!(offer.check(acc_a, Instant::now()), Step::Asked { .. }));
    offer.allow(acc_a, Instant::now()).unwrap();
    let grant = wait_for_grant(&acc, &joining).unwrap().expect("A allowed");
    acc.join(&joining.ticket, &grant, d.sync.device_id()).unwrap();
    put_device(&mut d.sync, name, "linux").unwrap();
    acc
}

/// Three devices in one account on a fresh server: A signs up, B and C pair.
fn three(server: &Server) -> ([Device; 3], Vec<Account<MemorySecretStore>>) {
    let mut d = [Device::new(), Device::new(), Device::new()];
    let mut acc_a = Account::new(MemorySecretStore::default(), APP, "linux");
    acc_a.sign_up(&server.url, EMAIL, PASSWORD, &server.setup, d[0].sync.device_id()).unwrap();
    put_device(&mut d[0].sync, "Ward laptop", "linux").unwrap();
    let acc_b = join(&mut acc_a, &mut d[1], "Office desk");
    let acc_c = join(&mut acc_a, &mut d[2], "Home desk");
    (d, vec![acc_a, acc_b, acc_c])
}

struct LiveNet(Vec<Account<MemorySecretStore>>);

impl crate::sync::converge_tests::Net for LiveNet {
    fn sync(&mut self, i: usize, d: &mut Device, force: bool) -> crate::sync::Cycle {
        sync(&mut self.0[i], d, force)
    }
}

/// The random-edit convergence check (see `converge_tests`) through a real
/// server. `SACHIVA_SEEDS` sets how many (10 by default).
#[test]
#[ignore = "needs a local Brahma server and loopback allowed; run with --ignored"]
fn three_devices_converge_after_random_edits_through_a_local_brahma_server() {
    use crate::sync::converge_tests::{run_seeds, script, seeds};
    let Some(home) = home_ts() else {
        eprintln!("skipped: needs Node 24+ and BRAHMA_SERVER_TS");
        return;
    };
    run_seeds(seeds(10), 80, |seed| {
        let server = start(&home);
        let (mut devices, accounts) = three(&server);
        script(seed, 80, &mut devices, &mut LiveNet(accounts))
    });
}

/// Pairing, a booking clash settled on a third device, undo, a reminder
/// answer and the Friday prompt, across three devices on a real server.
#[test]
#[ignore = "needs a local Brahma server and loopback allowed; run with --ignored"]
fn three_paired_devices_share_clashes_reminders_and_the_friday_prompt() {
    use sachiva_core::clinic::{Entry, EntryState, Slot};
    use sachiva_core::jiff::{SignedDuration, Timestamp};
    use sachiva_core::reminders::{Ack, AckAction};
    use sachiva_core::waitlist::WaitList;
    use sachiva_core::worklog::friday::{Friday, KEY as FRIDAY, TAKEN_KEY};

    use crate::remind::due_in;
    let Some(home) = home_ts() else {
        eprintln!("skipped: needs Node 24+ and BRAHMA_SERVER_TS");
        return;
    };
    let server = start(&home);
    let (mut d, mut acc) = three(&server);
    let settle = |d: &mut [Device; 3], acc: &mut Vec<Account<MemorySecretStore>>| {
        for _ in 0..2 {
            for i in 0..3 {
                let c = sync(&mut acc[i], &mut d[i], true);
                assert!(c.synced, "{c:?}");
            }
        }
    };
    settle(&mut d, &mut acc);
    for x in &d {
        assert_eq!(device_names(&x.sync).unwrap().len(), 3, "each knows all three names");
    }

    // A clinic list made on A, a slot and two waiting references.
    let list = WaitList::new("Clinic A");
    let (slot, e1, e2) = {
        let mut s = d[0].store.borrow_mut();
        s.save_waitlist(&list, now()).unwrap();
        let target = "2026-12-10".parse().unwrap();
        let e1 = s.save_clinic_entry(Entry::new(list.id.clone(), "REF-A17".into(), target, now()), now()).unwrap();
        let e2 = s.save_clinic_entry(Entry::new(list.id.clone(), "REF-B18".into(), target, now()), now()).unwrap();
        let slot = s
            .save_clinic_slot(Slot::new(list.id.clone(), now() + SignedDuration::from_hours(2), now()), now())
            .unwrap();
        (slot, e1, e2)
    };
    settle(&mut d, &mut acc);

    // A and B book the slot while offline, each with a different reference.
    d[0].store.borrow_mut().close_clinic_slot(&slot.id, slot.revision, Some(&e1.id), now(), &UTC).unwrap();
    std::thread::sleep(Duration::from_millis(5));
    d[1].store.borrow_mut().close_clinic_slot(&slot.id, slot.revision, Some(&e2.id), now(), &UTC).unwrap();
    settle(&mut d, &mut acc);
    let ids: Vec<Vec<String>> =
        d.iter().map(|x| x.store.borrow().clinic_clashes().unwrap().iter().map(|c| c.id.clone()).collect()).collect();
    assert_eq!(ids[0].len(), 1, "{ids:?}");
    assert!(ids.iter().all(|x| *x == ids[0]), "the same card on all three: {ids:?}");

    // Settled on C: gone everywhere, and C can undo it.
    {
        let mut s = d[2].store.borrow_mut();
        let clash = s.clinic_clashes().unwrap().remove(0);
        let keep = clash.keep.iter().find(|p| p.entry_id == e1.id).unwrap();
        s.resolve_clinic_clash(&clash.id, Some(keep), now()).unwrap();
    }
    d[2].bridge.review(&mut d[2].store.borrow_mut(), &d[2].sync).unwrap();
    settle(&mut d, &mut acc);
    for x in &d {
        assert!(x.store.borrow().clinic_clashes().unwrap().is_empty());
        let entries = x.store.borrow().clinic_entries().unwrap();
        assert_eq!(entries.iter().find(|e| e.id == e2.id).unwrap().state, EntryState::Waiting);
    }
    assert_eq!(d[0].records(), d[2].records());
    assert_eq!(d[2].store.borrow_mut().undo().unwrap().unwrap().label, "settle booking clash");
    settle(&mut d, &mut acc);
    let back: Vec<usize> = d.iter().map(|x| x.store.borrow().clinic_clashes().unwrap().len()).collect();
    assert_eq!(back, [1, 1, 1], "undo on C brings the card back everywhere");
    assert_eq!(d[0].records(), d[1].records());
    assert_eq!(d[1].records(), d[2].records());

    // A reminder dismissed on B is skipped on A and C.
    let at = |s: &str| s.parse::<Timestamp>().unwrap();
    let mut t = Task::new("Send clinic letters", at("2026-11-29T09:00:00Z"));
    t.due = Some(at("2026-11-30T15:00:00Z"));
    d[0].store.borrow_mut().save(&t, at("2026-11-29T09:00:00Z")).unwrap();
    settle(&mut d, &mut acc);
    let due =
        |x: &Device| due_in(&x.store.borrow(), at("2026-11-30T14:50:00Z"), at("2026-11-30T15:05:00Z"), &UTC).unwrap();
    assert!(d.iter().all(|x| !due(x).is_empty()));
    let moment = at("2026-11-30T15:00:00Z");
    d[1].store.borrow().ack_reminder(&Ack::new(&t.id, moment, AckAction::Dismissed, None, moment)).unwrap();
    settle(&mut d, &mut acc);
    assert!(d.iter().all(|x| due(x).is_empty()), "skipped on all three");

    // The Friday prompt taken on A stops on B and C.
    let on = Friday { on: true, ..Friday::default() };
    d[0].store.borrow().set(FRIDAY, &on).unwrap();
    let prompt = at("2026-12-04T16:00:00Z");
    let opened = on.opens_log(prompt + SignedDuration::from_mins(5), None, &UTC).unwrap();
    d[0].store.borrow().set(TAKEN_KEY, &opened).unwrap();
    settle(&mut d, &mut acc);
    let (from, to) = (prompt - SignedDuration::from_hours(1), prompt + SignedDuration::from_mins(30));
    for x in &d[1..] {
        let got: Friday = x.store.borrow().get(FRIDAY).unwrap().unwrap();
        let taken: Option<Timestamp> = x.store.borrow().get(TAKEN_KEY).unwrap();
        assert!(taken.is_some());
        assert!(got.due(from, to, taken, &UTC).is_empty());
    }
}

/// What reaches the server: identifiers caught by the checker never go
/// out in the shared work-log row, Sachiva's own rows are sealed (the
/// server's files never hold their text), and device-only settings never
/// leave the device.
#[test]
#[ignore = "needs a local Brahma server and loopback allowed; run with --ignored"]
fn the_server_never_sees_record_text_and_the_checker_still_guards_the_work_log_row() {
    use sachiva_core::worklog::share::ROW_ID;

    use crate::sync::TABLE;
    const MARKER: &str = "ZEBRA-MARKER-7Q4";
    let Some(home) = home_ts() else {
        eprintln!("skipped: needs Node 24+ and BRAHMA_SERVER_TS");
        return;
    };
    let server = start(&home);
    let mut a = Device::new();
    let mut acc = Account::new(MemorySecretStore::default(), APP, "linux");
    acc.sign_up(&server.url, EMAIL, PASSWORD, &server.setup, a.sync.device_id()).unwrap();
    sync(&mut acc, &mut a, true);
    // A synthetic NHS number with a valid check digit, and a drama-range
    // phone number, in a work-log entry and a job.
    let planted = format!("{MARKER} rang 07700 900123 about 943 476 5919");
    {
        let mut s = a.store.borrow_mut();
        let mut t = Task::new(format!("{MARKER} job"), now());
        t.notes = planted.clone();
        s.save(&t, now()).unwrap();
        // Text that slipped past the checker in the window.
        s.log_done(&planted, &UTC, now()).unwrap();
        s.set("theme", &"dark").unwrap();
        s.set(sachiva_core::reminders::DEVICE_KEY, &sachiva_core::reminders::OnDevice::Never).unwrap();
        s.set("ai_help", &true).unwrap();
    }
    // The work-log message masks what it finds: the shared row holds
    // neither number.
    sync(&mut acc, &mut a, false);
    let row = a.sync.get(TABLE, ROW_ID).unwrap().expect("the masked row is written");
    let log = row.text("log");
    assert!(log.contains("[phone]") && log.contains("[health number]"), "{log}");
    for needle in ["07700", "9434765919", "943 476 5919"] {
        assert!(!log.contains(needle), "{needle} in the shared row");
    }
    // Text that slipped past masking (an older build, say): the checker
    // stops the whole row; the last good one stays.
    let mut msg = a.store.borrow().work_log_message(&UTC, now()).unwrap();
    msg.entries[0].text = planted.clone();
    let c = push(&mut acc, &a.store, &a.bridge, &mut a.sync, &msg, now(), true).unwrap();
    assert!(matches!(c.pushed, Pushed::Held(n) if n > 0), "{c:?}");
    assert_eq!(a.sync.get(TABLE, ROW_ID).unwrap().unwrap().text("log"), log);

    // Sachiva's rows went out: the job and the entry are in sync.db.
    let mut tables = Vec::new();
    {
        let conn = Device::sync_db(&a.dir);
        let mut st = conn.prepare("SELECT tbl, row_json FROM brahma_rows").unwrap();
        let rows: Vec<(String, String)> =
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<Result<_, _>>().unwrap();
        for (tbl, json) in &rows {
            tables.push(tbl.clone());
            for key in ["\\\"theme\\\"", "ai_help", "reminders.device", "device.name"] {
                assert!(!(tbl == "sachiva_setting" && json.contains(key)), "{tbl}: {json}");
            }
        }
        assert!(rows.iter().any(|(t, j)| t == "sachiva_task" && j.contains(MARKER)));
        assert!(rows.iter().any(|(t, j)| t == "sachiva_work_log" && j.contains(MARKER)));
    }
    tables.sort();
    tables.dedup();
    eprintln!("sent tables: {tables:?}");
    assert_eq!(a.sync.pending().unwrap(), 0);

    // The server's own files never hold the marker, the numbers or the title.
    let mut files = 0;
    let mut stack = vec![server._dir.path().to_path_buf()];
    while let Some(p) = stack.pop() {
        for e in std::fs::read_dir(&p).unwrap().flatten() {
            let path = e.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            files += 1;
            let bytes = std::fs::read(&path).unwrap();
            for needle in [MARKER, "07700", "9434765919", "943 476 5919"] {
                assert!(!bytes.windows(needle.len()).any(|w| w == needle.as_bytes()), "{needle} in {}", path.display());
            }
        }
    }
    assert!(files > 0);
}
