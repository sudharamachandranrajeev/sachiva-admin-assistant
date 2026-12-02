# Changelog

## [Unreleased]

- Add **Log done**: one line about finished work from the Dashboard, or `done:` in quick capture. Entries save at once.
- A rule reader on the device reads each entry: type of work, how many ("14 of 16", number words, ranges, £, %), outcome, time words and the skills it shows. No AI; nothing leaves the device.
- Add the **Work log** page: entries newest first, a fixable reading, edit text, archive and undo. Fixes are remembered for similar entries.
- The confidentiality check runs before each entry is saved, with a choice to mask findings as placeholders such as `[name]`.
- Work-log entries are kept in the encrypted database and its backups, and counted when you inspect a backup.
- Work log totals for this week, month or year, by type of work and unit. Entries with no number count as times. Archived entries and work not done are left out. No streaks or missed days.
- The Work log page groups entries by week, newest first, with each week's totals.
- Search the log (full-text search inside the encrypted database) and filter by type of work, skill, KSF dimension and month.
- **Add to log?** suggests entries from jobs marked done, filled clinic slots, deliveries and orders received, and focus time. Nothing is added without a tap. Hidden suggestions stay hidden. The Dashboard shows how many are waiting.
- The reader treats "but" as a new clause, and a bare number shares the unit of a related clause ("Filled 4 and booked 6 cancellation slots").
- Database migration 9 adds the search index and the list of hidden suggestions. Existing entries are indexed when you update.
- Work log **Achievements** tab: milestones from totals (10 to 1,000 of a unit, 10/50/100 times, best month after 3 months, first type, first skill, all 12 skills, and a month above the upper process limit once there are 15 months). Each shows the entry that reached it. Milestones are never taken away; undoing the change that reached one takes it back with that change.
- **Next up** shows the 3 nearest milestones as progress. A small note appears when one is reached, with no motion when reduced motion is on.
- One quiet suggestion at most: a skill or KSF dimension with nothing logged in 90 days (once the log is 90 days old). Tap to filter the log and focus Log done; Dismiss hides it for 30 days.
- Optional Friday reminder to log what you finished, off by default, with a time setting (16:00). Desktop and Android. It mentions waiting Add to log? suggestions, and opening Sachiva soon after goes to the Work log. No email.
- Database migration 10 adds saved milestones and snoozed suggestions. Milestones already reached by older entries are saved, crediting those entries, at your next log change.
- Work that did not happen ("Couldn't book…") no longer counts as evidence for gaps or anything built on them. The log still lists it, marked **Not counted**.
- Work log **Talk about this** tab: for each of the 12 skills and each KSF dimension with evidence, your strongest entries first (outcome, then number, then reach, then newest), totals such as "Filled 180 cancellation slots in 2026", and its milestones.
- **STAR stories** drafted by rules from the entries you pick. Every sentence links to its entry; missing parts become questions; "we" is held until you say what you did. Edit, tag, confirm, copy and undo. The confidentiality check runs on every save.
- **Appraisal** tab: a month-by-month roll-up (totals, milestones, skills, KSF and the top 3 entries) and an appraisal evidence pack for a date window (last 12 months by default), grouped by KSF dimension and by skill. Export as PDF (tagged), Word or Markdown; the whole pack is checked and masked first, and you are told how many items were masked.
- Optional band settings for the pack: your band, the band you are aiming for, and notes per KSF dimension on what the next band expects. Empty by default; no official band data is bundled.
- Database migration 11 adds STAR stories. They are in backups and counted when you inspect one.
- The reader no longer takes phone, NHS and H&C numbers, postcodes, references and IDs, times ("14:30") or years as amounts.
- Milestones reached on the same day are listed by size (10 before 50 before 100).
- Optional **AI help** on the desktop, off by default and not in the Android app. **Polish this story** suggests plainer wording beside the original, part by part; every sentence must point at one of your entries, and sentences that add numbers or turn "we" into "I" are left out. **Ask me about this** gives up to 3 follow-up questions on an entry or story; only your answers are saved. Uses your own Claude Code (`claude -p`) or a local Ollama model at 127.0.0.1. A preview shows exactly what will be sent, already masked by the confidentiality check, and nothing goes until you press Send. Stop ends a request; it gives up after 90 seconds. Settings lists what was sent, and the list can be cleared. Sachiva stores no API keys.
- **Share with Udyoga and Vidya** (Work log → Share): writes `sachiva-work-log.json`, the last 24 months of the log (entries, totals, milestones, the gap suggestion, STAR stories and, if set, your bands), masked and checked again before it is written. AI help settings and the list of what was sent are never included. Choose a folder once (remembered on this device only), press **Write now**, or tick **Keep it up to date** (off by default) to rewrite it a few seconds after the log changes. The file is written whole, never half. On Android, **Save a copy…** saves a one-off copy.
- **Settings → Sync**: sign in to a Brahma account (server, email and password, then the recovery key once) or join from a signed-in device with a pairing link. Every Sachiva record syncs end to end encrypted, one account table per kind (`sachiva_*`): jobs and the trash, templates, waiting lists and figures, counts, clinic references and slots, focus sessions, priority levels, calendar imports, the work log with its milestones and stories, reminder settings and the Friday prompt. Settings that belong to one device (look, AI help, window, updates, undo history, backups, keys) stay on it. Nothing syncs until you sign in. Sign-in and keys go in the OS keyring, or encrypted with the database key where there is none (Android). Sync now, Check connection, last sync and Sign out.
- The shared work log for Udyoga and Vidya syncs as one row (`bridge_work_log` / `sachiva.worklog`); the checker runs over the whole message again before each write.
- Sachiva syncs in the background: a few seconds after each change, when it opens or comes back, when you leave it, and every 15 minutes, trying less often while the server cannot be reached. A short status line says "Synced 2 min ago", "3 changes waiting", "Offline: changes are saved here" or "Can't reach your sync server. Is Tailscale on?".
- The first sync on a device that already has records asks once: **Merge (keep both)** or **Use the account's data** (a backup is made first).
- When two devices change the same record, the later change wins and the other is listed under **Changes replaced on another device** with Restore and Dismiss. Two devices booking the same clinic slot or reference show a red **Booking clash** card until you choose which to keep. Undo says when a change was since made on another device.
- **Devices**: each device names itself (Rename), and the list shows when each last changed anything. **Add a device** shows a QR code and a `sachiva://pair` link for 10 minutes, with matching codes and Allow or Deny on the device that is already signed in.
- Reminders answered on one device go quiet on the others. **Remind on this device**: Always, Only when I'm using it, or Never.
- A record made by a newer Sachiva is held, not changed, and a calm notice says "N items were made by a newer Sachiva. Update this device." with the usual update check. A newer Sachiva can ask, through the synced `sachiva_meta` row, that older ones stop sending until updated: they then say "Your other devices use a newer Sachiva. Update this device to keep syncing."
- The message format for other apps: `docs/work-log-bridge.md`, `docs/work-log-v1.schema.json` and the example `docs/fixtures/work-log-v1.json`.
- Brahma sync uses the MIT `brahma-sync` crate, vendored from Samriddhi as `sync/`.
- Password, email and address boxes now share the look of the other text boxes.

## [0.5.0]

- Refreshed the dashboard and navigation with icons, gradients, and fluid transitions across themes.
- Improved task layout on narrow screens and retained reduced-motion support.

## [0.4.0]

Efficiency tools, custom priorities and Blue glass (alpha). Updating preserves existing data and backs it up first.

- Add the Blue glass theme, selectable accent colours, and independently combinable raised depth, shadows and glow. Existing light, dark and system settings remain available.

- Import events and dated tasks from an .ics calendar after preview and confidentiality checks. Duplicate imports are skipped and a batch can be undone. Repeating entries and unknown time zones are reported for review.

- Add and reorder priority levels on the go, and change a saved job’s priority from the dashboard or task list. Very high and Extremely high are included by default.
- Local, optional priority suggestions learn from changes to similar saved jobs; suggestions never change tasks automatically.

- Focus timer and time log: start on an open job, stop to log time, and undo either action. Sessions survive a restart and are included in encrypted backups.

- Quick capture can interpret shorthand such as “PO chase fri 2pm !high @site2” and lets you review it before saving.

- Create a job from a pasted note: review suggested title, deadline and priority before saving. The original note is kept and checked for confidential information.

## [0.3.0]

Clinic workflows (alpha). Updating keeps your jobs and backs up first.

- Clinic desk: log cancelled slots, match waiting reference codes by target date,
  site/clinic/provider list, appointment type, duration and preferred days/times.
- Record calls, confirm a booking before filling a slot, or mark it lost. Filling
  and booking the reference are atomic; every clinic change can be undone.
- Open slots use the existing reminder rules until their start time. Dashboard
  shows open/filled/lost counts, refill rate and average time to fill.
- Encrypted backups include clinic records, and restore previews show their counts.
  Existing jobs, waiting-list figures and undo history migrate unchanged.
- Clinic sessions, procurement, delivery confirmation, and reusable task templates.
- Android: keep screens, dialogs and fixed controls clear of the status bar,
  navigation bar and keyboard, including three-button navigation.
- Android: fix startup hanging on "Opening…" when notification permission
  has already been granted.

## [0.2.0]

Targets, tallies, waiting lists and reports (alpha). Updating keeps your jobs; Sachiva backs up first.

Targets, waiting lists and reports:

- Type of job: general, with a deadline, target, tally, chase, recurring checklist, appointment or call.
- Targets per day, week or month, or a total by a date. Progress bar, even-pace marker, "Behind" flag,
  "met in N of the last M", and a working-hours reminder when a repeating target falls behind.
- Tallies count up from 0 with no goal. +1, +N and Undo last on the dashboard; corrections are new
  entries, never edits.
- Waiting lists with site, clinic, provider (initials or role), wait bands and a target wait. Enter
  figures daily, weekly or monthly: total, added, removed, booked, each band and the longest wait.
  Blank means not entered, never 0. Lists are archived, never deleted.
- Reports: personal performance and waiting lists, as control charts in the "Making Data Count"
  style (process limits, special-cause colours, assurance against a target). Preview on screen; save
  as a spreadsheet (.xlsx), document (.docx), slides (.pptx) or PDF (tagged PDF/UA-1, alt text on every chart, no logos).
- The period still running is left out of performance charts and shown as "so far" in the table.

## [0.1.0]

The first release (alpha). Installers for Windows, Linux and Android.

Releases and updates:

- Windows installer (no admin rights needed) and a portable zip. Linux AppImage and Arch package.
  Android APK. Every release lists SHA-256 checksums.
- Checks for a new version at start and asks before installing. Backs up your data first. Every
  download is checked against Sachiva's signature (desktop) or checksum and signing key (Android).
- Go back to the version before the last update (desktop), restoring the matching backup if needed.
- The portable version tells you when a new version is out, since it cannot update itself.
- Backups screen: daily, before updates, made by you, before a restore. Restore any of them after
  seeing what it holds; your current data is backed up first.
- Export a copy locked with a passphrase, and restore from such a file or from another device's
  backup with its recovery key.
- Report a problem / Suggest a feature: opens a GitHub form with version, system, look settings and
  the last three error messages filled in. No job text.
- First-run steps: reminders, updates, look. All skippable.

The foundation:

- Jobs with deadline, appointment time, work needed, importance, site, tags, checklist and notes.
- "Waiting on someone" with a chase date.
- Repeats: every few days, weekly on chosen days, monthly on a day (kept on the 31st where it exists),
  or some days after it was last done. Safe across clock changes.
- Priority score from 0 to 99 with the reason in plain words.
- Dashboard: Do this now, Overdue, Today, Waiting on others, Later, and five counts that explain
  themselves. Refreshes every 30 seconds and on every change.
- Tasks: search and filter by lane, site and tag; Done list with Put back; Trash kept for 30 days.
- Quick capture (N), autosaving editor, undo (Ctrl+Z).
- Confidentiality checker: health numbers (with the check digit), phone numbers, birth dates,
  postcodes, e-mail addresses, titled names and street addresses. It warns and never blocks.
- Reminders: heads-up, due, repeats in working hours, urgent repeats, quiet after an edit, snooze.
  Desktop: tray, starts with the computer. Android: exact alarms planned three days ahead.
- Encrypted database (SQLCipher) with a key in the system password store or Android Keystore,
  recovery key on first run, unlock with the recovery key, daily encrypted backups (14 kept).
- Light and dark colours, calm (reduced) movement.
