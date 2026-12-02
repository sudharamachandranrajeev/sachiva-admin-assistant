<div align="center">
  <img src="branding/icon.svg" alt="Sachiva logo" width="140">
  <h1>Sachiva</h1>
  <h4>A calm desk assistant for admin work: what to do next, why, and reminders that keep going until it is done.</h4>

  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-MIT-1f7a6c" alt="MIT licence"></a>
  <img src="https://img.shields.io/badge/platforms-Windows%20%7C%20Linux%20%7C%20Android-1f7a6c" alt="Windows, Linux and Android">
  <img src="https://img.shields.io/badge/status-alpha-c2410c" alt="Status: alpha">

  <p>
    <a href="#-what-it-does">What it does</a> •
    <a href="#-get-started">Get started</a> •
    <a href="#-how-it-works">How it works</a> •
    <a href="#-faq-and-troubleshooting">FAQ</a> •
    <a href="#%EF%B8%8F-for-developers">For developers</a>
  </p>

  <img src="docs/screenshots/dashboard.png" alt="The Sachiva dashboard: a 'Do this now' card with a score, and lanes for overdue, today and waiting jobs" width="860">
</div>

Sachiva (सचिव, "secretary") is for one person who runs the admin side of a busy service: clinics across
sites, bookings, orders, deliveries and follow-ups. It ranks your jobs, says in plain words why one comes
first, and keeps reminding you until it is done.

It is built for confidential settings. It holds **reference codes only**, never patient details, and it
warns you if something you type looks like a health number, phone number, birth date or address.

> [!NOTE]
> Sachiva is in early development (alpha). Keep the recovery key it gives you on paper, and expect
> changes. See the [CHANGELOG](CHANGELOG.md).

## ✨ What it does

- 🎨 **Make it yours** – choose Blue glass, light, dark or system colours; mix raised depth, shadows, glow and accent colours.
- 🗓️ **Import a calendar** – review events and dated tasks from an .ics file before adding them, with duplicate detection and confidentiality warnings.
- 📓 **Log done** – write one line about something you finished, such as "Filled 14 of 16 cancelled slots". Sachiva reads it on your device, and you can correct what it read. See weekly, monthly and yearly totals, search your log, and add finished jobs with one tap. See [Log done](#log-done).
- ⏱️ **Focus and time log** – start a timer on a job, stop it when finished, and review recorded sessions on the dashboard. The timer keeps running if the app closes.
- 📝 **Create from a note** – paste a message, review its suggested title, deadline and priority, then add it. The original note stays with the job; extraction runs offline.
- 🚦 **Priority and local suggestions** – change priority directly on a job; add levels and arrange them in the order you choose. By default Very high ranks above High and Extremely high above both. Sachiva can suggest a priority from similar jobs you reprioritised locally, for you to review.
- 🎯 **Do this now** – one card shows the job to do next, with a score and the reason, such as "Due in 3 h,
  needs about 30 min, marked important."
- 🗂️ **Lanes for the day** – Overdue, Today, and Waiting on others, updated by themselves as time passes.
- 🔔 **Reminders that keep going** – a heads-up before the deadline, a "due now", then repeats until you act.
  Urgent jobs repeat every ten minutes. Nothing nags you right after an edit or outside working hours.
- ⏳ **Waiting on others** – hand a job to a supplier or a colleague and set a date to chase them.
- 🔁 **Repeating jobs and checklists** – weekly stock checks, month-end returns, every few days after it was
  last done.
- 🔢 **Targets and tallies** – "40 referrals a week" or "60 notes by Friday", with a progress bar and a nudge
  when you fall behind. Or just count: calls, bookings, work-queue items sorted. Press **+1** as you go.
- 📋 **Waiting lists** – enter each list's figures daily, weekly or monthly: how many wait, joined, left and
  were booked, how long they wait (in bands), and the longest wait. Split by site, clinic and provider.
- 🏥 **Cancelled slots** – keep waiting reference codes, see who fits a freed appointment,
  log calls, and record filled or lost slots. See [the clinic desk guide](docs/clinic-desk.md).
- 📊 **Reports** – charts in the "Making Data Count" style used across health services, which show real
  change apart from ordinary ups and downs. Save them as a spreadsheet (.xlsx), document (.docx), slides (.pptx) or PDF.
- 🛡️ **Confidentiality check** – warns, before you keep a job, if the text may identify a person.
- ↩️ **Undo and trash** – undo any change; deleted jobs stay restorable for 30 days.
- 🔒 **Encrypted and offline** – your data stays on your device in an encrypted database, with a daily backup.
- 💾 **Backup and restore** – see what a backup holds before restoring it; export a copy locked with a passphrase.
- ⬆️ **Careful updates** – checks at start, asks first, backs up first, and lets you go back a version.

## 📸 Screenshots

<table>
  <tr>
    <td><img src="docs/screenshots/dashboard-dark.png" alt="Dashboard in dark mode" width="280"></td>
    <td><img src="docs/screenshots/tasks.png" alt="Task list with search and filters" width="280"></td>
    <td><img src="docs/screenshots/editor.png" alt="Job editor with a confidentiality warning" width="280"></td>
  </tr>
  <tr>
    <td align="center">Dark mode</td>
    <td align="center">Every job, with filters</td>
    <td align="center">The checker at work</td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/phone.png" alt="Dashboard on a phone" width="200"></td>
    <td><img src="docs/screenshots/recovery.png" alt="First-run recovery key screen" width="280"></td>
    <td><img src="docs/screenshots/update.png" alt="A new version is out: install and restart, or later" width="280"></td>
  </tr>
  <tr>
    <td align="center">On a phone</td>
    <td align="center">Your recovery key</td>
    <td align="center">Asks before updating</td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/dashboard.png" alt="Dashboard with target and tally cards" width="280"></td>
    <td><img src="docs/screenshots/waiting-lists.png" alt="Entering a week's waiting-list figures" width="280"></td>
    <td><img src="docs/screenshots/report-performance.png" alt="A performance report with control charts" width="280"></td>
  </tr>
  <tr>
    <td align="center">Targets and tallies</td>
    <td align="center">Waiting-list figures</td>
    <td align="center">Reports</td>
  </tr>
</table>

The [Blue glass theme](docs/screenshots/dashboard-glass.png) adds translucent blue surfaces, with optional depth, shadows and glow.

All screenshots use made-up demo data.

## 🚀 Get started

Download from the [latest release](https://github.com/sudharamachandranrajeev/sachiva-admin-assistant/releases/latest). Pick the file for your device:

| Device | File | Updates itself |
| --- | --- | --- |
| Windows 10 or 11 | `Sachiva_<version>_x64-setup.exe` | Yes |
| Windows, no install | `Sachiva_<version>_x64_portable.zip` | No: it tells you when a new version is out |
| Linux, any | `Sachiva_<version>_amd64.AppImage` | Yes |
| Arch Linux | `sachiva-<version>-1-x86_64.pkg.tar.zst` | Yes, through pacman |
| Android 8 or newer (64-bit) | `Sachiva_<version>_aarch64.apk` | Yes, after you confirm |

<details>
<summary><b>Windows installer</b></summary>

1. Download `Sachiva_<version>_x64-setup.exe`.
2. Open it. Windows may say "Windows protected your PC", because Sachiva has no paid code-signing
   certificate. Choose **More info**, then **Run anyway**.
3. It installs for your Windows account only, with no admin password, into
   `%LOCALAPPDATA%\Programs\Sachiva`, and adds Sachiva to the Start menu.
4. To remove it: **Settings** → **Apps** → **Sachiva** → **Uninstall**. Your data stays in
   `%APPDATA%\dev.sachiva.sachiva` until you delete that folder.
</details>

<details>
<summary><b>Windows portable</b></summary>

1. Download `Sachiva_<version>_x64_portable.zip` and unzip it anywhere, for example on a USB stick.
2. Open `sachiva.exe` in the `Sachiva` folder. The same Windows warning as above may appear.
3. Your data is kept in your Windows profile, not in the folder. When Sachiva says a new version is
   out, download the new zip and replace the files in the folder.
</details>

<details>
<summary><b>Linux: AppImage</b></summary>

1. Download `Sachiva_<version>_amd64.AppImage`.
2. Make it runnable: `chmod +x Sachiva_*_amd64.AppImage`
3. Run it: `./Sachiva_*_amd64.AppImage`

It needs FUSE 2 (`libfuse2` on Debian and Ubuntu, `fuse2` on Arch).
</details>

<details>
<summary><b>Arch Linux package</b></summary>

**Arch Linux and Omarchy: one command to install or update.** Paste it in a terminal (on Omarchy: `Super + Enter`):

```sh
curl -fsSL https://raw.githubusercontent.com/sudharamachandranrajeev/sachiva-admin-assistant/main/install-linux.sh | bash
```

It downloads the newest package, checks it (SHA-256) and installs it with `pacman` (asks for your
password). **To update, run the same line again**; your data is kept. To remove it: add
`| bash -s -- --uninstall`. To read it first: [install-linux.sh](install-linux.sh).

1. Download `sachiva-<version>-1-x86_64.pkg.tar.zst`.
2. Install it: `sudo pacman -U sachiva-*-x86_64.pkg.tar.zst`
3. Open Sachiva from the app menu.

Updates install through pacman too: Sachiva asks for your password through the system prompt.
To remove it: `sudo pacman -R sachiva`. Your data stays in `~/.local/share/dev.sachiva.sachiva`.
</details>

<details>
<summary><b>Android</b></summary>

1. On the phone, download `Sachiva_<version>_aarch64.apk`.
2. Open it. Android asks to allow installing from your browser or file app: allow it for this once.
3. Open Sachiva. Allow notifications, exact alarms and unrestricted battery use when asked.
</details>

<details>
<summary><b>Check a download (optional)</b></summary>

Each release has `SHA256SUMS.txt`. Compare its line for your file with:

- Windows: `certutil -hashfile <file> SHA256`
- Linux: `sha256sum <file>`

If they differ, do not open the file. Download it again.
</details>

**First launch**

1. Sachiva shows your **recovery key**: 64 letters and digits in groups of four.
2. Write it down on paper. Tick **I have written the key down**, then press **Continue**.
3. Press **+ Quick capture** (or the **N** key), type a job and press **Enter**.
4. Click the job to add a deadline, how long it takes, a site, a checklist or a repeat.

On a computer, Sachiva starts with the computer and lives in the tray, so reminders arrive with the window
closed. On Android, open **Settings** and allow **exact alarms** and **unrestricted battery use**, or
reminders may come late.

## 🧭 How it works

```mermaid
flowchart LR
  you["You add a job"] --> score["Score and reason"]
  score --> dash["Dashboard lanes"]
  score --> rem["Reminders"]
  rem --> act["You act: done, snooze, edit"]
  act --> score
  db[("Encrypted database\non this device")] --- score
```

- The **score** (0 to 99) rises as the deadline gets close compared with how long the job takes. Important
  jobs get more; overdue jobs climb further. Jobs are ordered first by your priority levels, then by score and pins within each level. An urgent job can take the **Do this now** card ahead of a pin at the same level.
- Jobs **waiting on someone** count for less until it is time to chase them.
- **Reminders** are worked out from the same rules, so the dashboard and your notifications always agree.
- Every number on the dashboard explains itself: tap it.

### Log done

1. On the **Dashboard**, type what you finished in the **Log done** box. For example: "Booked 6 patients into Thursday's clinic".
2. Press **Enter**. The entry is saved at once.
3. Sachiva reads it on this device. It picks out the type of work, how many, the outcome and the skills it shows. No AI is used and nothing is sent anywhere.
4. Open **Work log** to see your entries, newest first.
5. If the reading is wrong, press **Fix reading**. Change the type, the number, the day or the skills. Sachiva remembers your fix for the next entry like it.

You can also start a quick capture with `done:`. For example: `done: chased 3 POs`. It goes to the work log, not your jobs.

The confidentiality check runs before each entry is saved. If it finds something that may identify a person, the entry is held. You choose: **Mask and log** swaps it for a placeholder such as `[name]`, **Log as typed** keeps it, or you edit it first.

Entries can be archived and brought back. **Undo** takes back any change, including a fix and what Sachiva learned from it.

**Totals.** The Work log page adds up what you logged for this week, this month or this year. Pick **Week**, **Month** or **Year**. Amounts are added up by type of work and unit, for example "40 cancellation slots" or "£1,500". An entry with no number counts as 1 time. Archived entries and work that did not happen ("Couldn't book…") are left out. Sachiva never shows streaks or missed days.

**Weeks.** Entries are grouped by week, newest first. Each week shows its own totals.

**Search and filters.**

1. Type in **Search your log** to find words in your entries.
2. Narrow the list by type of work, skill, KSF dimension or month.
3. Press **Clear** to see everything again.

Search runs inside the encrypted database. Nothing is sent anywhere.

**Add to log?** Sachiva can suggest entries from work it already saw you finish in the last 14 days:

- jobs marked done,
- cancelled clinic slots you filled,
- deliveries received and orders completed,
- focus time of 5 minutes or more.

Nothing is added unless you press **Add**. The confidentiality check runs first, as it does for typed entries. Press **Hide** to stop a suggestion for good. **Undo** brings it back. The Dashboard's **Log done** box shows how many suggestions are waiting.

**Achievements.** Open **Work log**, then the **Achievements** tab. Milestones come from your totals, never from streaks:

- 10, 50, 100, 250, 500 and 1,000 of a unit, such as "50 cancellation slots filled";
- a type of work logged 10, 50 or 100 times with no number;
- your best month for a unit, once you have 3 months of entries;
- the first entry of a type of work, the first evidence of a skill, and all 12 skills;
- a month above your usual range, using the same chart rules as Reports. This needs 15 months of entries.

Each milestone shows the entry that reached it. It is saved when you reach it. Archiving or editing that entry later does not take it away. If you undo the change that reached it, the milestone goes too, because it was part of that change. **Next up** shows the 3 milestones you are closest to, for example "38 of 50 cancellation slots filled". When you reach one, a small note appears. There is no confetti, and nothing moves when reduced motion is on.

**A quiet suggestion.** Once your log is 90 days old, Sachiva may show one line under **Log done**: a skill or KSF dimension with nothing logged in the last 90 days. For example: "You haven't logged anything about training or supporting colleagues since August. Done any lately?" There is only ever one. Tap it to see your entries about it, with the cursor in **Log done**. Press **Dismiss** to hide it for 30 days. **Undo** brings it back.

**Friday reminder (optional).** In **Settings**, under **Work log**, tick **Remind me on Fridays to log what I finished** and pick a time (16:00 unless you change it). It is off until you turn it on. The reminder says how many **Add to log?** suggestions are waiting. Opening Sachiva within 12 hours of it takes you to the Work log. It never adds anything by itself, and there is no email.

**Talk about this.** Open **Work log**, then **Talk about this**. Pick a skill or a KSF dimension. Sachiva shows:

- your strongest entries first: ones with an outcome ("so no RTT breaches"), then ones with a number, then how far the work reached, then the newest;
- totals behind them, for example "Filled 180 cancellation slots in 2026";
- the milestones for it, such as "First evidence of Supporting others".

Work that did not happen ("Couldn't book…") is never counted as evidence. It still shows in the log, marked **Not counted**.

**STAR stories.** In **Talk about this**, tick one or more entries and press **Draft STAR story**. Sachiva fills Situation, Task, Action and Result from your entries and its own records. It does not use AI and it never makes text up. So:

1. Each sentence shows where it came from, such as "From your entry on Wed 4 Nov".
2. A part with nothing to go on becomes a question, such as "What changed because of this?"
3. If an entry says "we", Sachiva asks what you did yourself. Answer in your words, or press **I did all of it**.
4. Edit any sentence, add your own, and tag skills and KSF dimensions.
5. Tick **I have read this through and it is right** to confirm the story.

The confidentiality check runs each time you save, with the same **Mask** and **Keep as typed** choices as Log done. **Undo** works for drafts, edits, answers and deletes. Stories are in your backups and counted when you inspect one.

**Appraisal.** The **Appraisal** tab has two parts.

- **Month by month**: each month's totals, milestones, skills and KSF dimensions, and its 3 strongest entries.
- **Appraisal evidence pack**: pick a date window (the last 12 months unless you change it). The pack groups your entries by KSF dimension and by skill, with totals, STAR stories (confirmed first; others marked "not yet confirmed") and milestones, each quoting its entry.

You can add **My band**, **Band I'm aiming for**, and a note per KSF dimension on what the next band expects. These are your own words. Sachiva comes with no band data. Left empty, they are left out of the pack. Save the pack as **PDF**, **Word (.docx)** or **Markdown**. The confidentiality check runs over the whole pack first and masks what it finds. Sachiva then tells you how many items it masked.

**AI help (optional, desktop only).** Sachiva works fully without AI. On a computer you can turn on AI help to reword a story or get follow-up questions. It is off until you turn it on, and it is not in the Android app.

1. Open **Settings**, then **AI help**, and tick **Use AI help**.
2. Pick **My Claude Code (claude -p)** to use the Claude Code already installed and signed in on this computer. Or pick **Local Ollama** to use a model running on this computer, and choose the model.
3. Sachiva says plainly whether it found Claude Code or Ollama. Press **Check again** after installing one.

Then two buttons appear in the Work log:

- **Polish this story** (on a STAR story): plainer wording with the same facts. It shows beside your words, part by part. Each new sentence must point at one of your entries. Sentences that add a number or turn "we" into "I" are left out. Press **Use this wording** for a part, or **Keep mine**. The story goes back to "not yet confirmed", the confidentiality check runs as for any edit, and **Undo** puts your words back.
- **Ask me about this** (on an entry or a story): up to 3 follow-up questions, such as "What changed because of this?". You answer in your own words, and only your answer is saved, through the normal save and check.

**What is sent.** Before anything goes, a preview shows the exact text, the AI it goes to and the model. The confidentiality check runs first, so names, phone and NHS numbers and similar details are already replaced with placeholders such as `[name]`. Nothing is sent until you press **Send**. Press **Stop** to end a request that is taking too long; it gives up by itself after 90 seconds. Only the entry or story you picked is sent: never your jobs, other entries or settings.

- With Claude Code, the text goes to Anthropic under your own Claude account and sign-in. Sachiva runs it with no tools, and stores no API keys.
- With Ollama, the text stays on this computer. Sachiva only talks to Ollama at `127.0.0.1`.

**What was sent.** Settings → AI help → **What was sent** lists each request with its text. Press **Clear this list** to empty it.

**Turn it off.** Untick **Use AI help** in Settings. All AI buttons disappear at once.

### Sharing with Udyoga and Vidya

Udyoga turns your work log into CV bullets and interview stories. Vidya suggests what to learn next. Sachiva can
share the log with them in two ways. Both are off until you turn them on, and both carry the same message: the last
24 months of entries, totals, milestones, the gap suggestion and your STAR stories. Names, phone and NHS numbers and
similar details are already masked. The confidentiality check runs over all of it again before anything is written.
Your AI help settings and the list of what was sent never go.

**A file in a folder (desktop)**

1. Open **Work log → Share**.
2. Press **Choose folder…** and pick a folder, such as your career file folder. Sachiva remembers it on this device
   and writes `sachiva-work-log.json` there at once.
3. Press **Write now** whenever you want a fresh copy. Or tick **Keep it up to date**: Sachiva then rewrites the file
   a few seconds after the log changes. The page shows when the file was last written.

The file is written whole (to a temporary name, then renamed), so Udyoga or Vidya never read half a file.

**Save a copy (Android)**

A phone cannot keep a file in a folder up to date by itself. On **Work log → Share**, press **Save a copy…** and
choose where to save it. Use Brahma sync to keep your other devices up to date.

**Brahma sync**

1. Open **Settings → Sync**.
2. Enter your Brahma server address, email and password and press **Sign in**. The first time on a device, Sachiva
   asks for your account's recovery key once. Or choose **Use a link from another device**: paste the pairing link
   from a device that is already signed in, check the code matches, and approve it there.
3. If this device already has records, Sachiva asks once how to start: **Merge (keep both)** keeps what is here and
   adds the account's records; **Use the account's data** backs this device up first (Settings → Backups), then
   replaces its records with the account's. A new, empty device just syncs.
4. That is all. Sachiva syncs a few seconds after each change, when it opens, when you come back to it after a
   minute, when you leave it, and every 15 minutes. **Sync now** syncs at once; **Check connection** asks the server
   if it is there. A short line in the sidebar (on a phone, on Home) says "Synced 2 min ago", "3 changes waiting",
   "Offline: changes are saved here" or "Can't reach your sync server. Is Tailscale on?". While the server cannot
   be reached, Sachiva tries less often, down to every 15 minutes; your edits never wait for it.

Every Sachiva record syncs, end to end encrypted: jobs and the trash, templates, waiting lists, counts, clinic
references and slots, focus sessions, priority levels, calendar imports, the work log with its milestones and
stories, reminder settings and the Friday prompt. The shared work log for Udyoga and Vidya syncs too. Settings that
belong to one device stay on it: the look and theme, AI help and its sent log, window and tray, starting with the
computer, updates, undo history, backups and the recovery key.

Each device has a name (at first the computer's name, or "Android phone") that your other devices show in
**Settings → Sync → Devices**, with when each last changed anything. A focus timer runs on the device that started
it; the others show it as running there, and stop it there. When two devices change the same record, the later
change is kept and the other one is listed under **Changes replaced on another device** to bring back if you need it.

If another device runs a newer Sachiva, records it made in a newer format wait on this device, untouched, and the
dashboard says "N items were made by a newer Sachiva. Update this device." with a button that checks for updates
(or opens the download page when update checks are off). When the account needs a newer Sachiva everywhere, an
older device keeps receiving but stops sending, and says "Your other devices use a newer Sachiva. Update this device
to keep syncing." Nothing is lost: after the update everything catches up.

If you use an application firewall, allow Sachiva to reach your sync server (on Tailscale, its `.ts.net` address
or 100.64.0.0/10).

The sign-in and keys are kept in your computer's password store (on Android, encrypted with the database key,
which the phone's secure key store protects). **Sign out** removes them from this device; your account and your other
devices keep their copy.

For app developers: the message format is in [`docs/work-log-bridge.md`](docs/work-log-bridge.md) and
[`docs/work-log-v1.schema.json`](docs/work-log-v1.schema.json), with an example in
[`docs/fixtures/work-log-v1.json`](docs/fixtures/work-log-v1.json).

### Targets, waiting lists and reports

**Keep a count**

1. Open a job (or make one) and set **Type of job** to **Target** or **Tally**.
2. For a target, give the number, what you count (such as "referrals") and how often: per day, week or
   month, or once by the job's due date.
3. On the dashboard, press **+1** each time, or type a number and press **Add**. **Undo last** takes the last
   entry back. Nothing is erased: a correction is a new entry, so the record stays complete.
4. A target that falls behind an even pace says **Behind**, and Sachiva reminds you during working hours.

**Keep waiting-list figures**

1. Open **Clinic → Waiting-list figures** and add a list, such as "Follow-ups, Clinic A".
2. Under **About this list**, add the site, clinic and provider (initials or a role, never a name), the
   wait bands in weeks (for example `9, 18, 52`) and, if you have one, a target for the longest wait.
3. Under **Figures**, pick **Day**, **Week** or **Month** and any day in that period, fill in what you
   have and press **Save figures**. Leave a box empty if you do not know it: empty means "not entered",
   never 0.

**Make a report**

1. Open **Reports**. Choose **My counts** or **Waiting lists**, how long each point is, and the dates.
2. Press **Show report** to see it, or **Spreadsheet (.xlsx)**, **Document (.docx)**, **Slides (.pptx)** or **PDF (.pdf)** to save a file.

How to read the charts:

- Each chart shows the figures, their average (solid line) and process limits (dashed lines).
- A **blue** point is a real change for the better, an **orange** point a real change for the worse,
  and a **grey** point ordinary variation.
- With fewer than 15 points the limits are marked as trial limits.
- The red line is the target. **Assurance** says if the target will be met every time, never, or
  only sometimes.
- The week or month still running is left out of the chart (a part-week would look like a fall). The
  table shows it as "so far".

The files carry no logos. The PDF is tagged for screen readers (PDF/UA), and every chart has a text
description.

## 🔒 Your data

- Everything stays on your device. Sachiva sends nothing anywhere and needs no account. There are three
  exceptions, all off unless you turn them on: optional AI help, which sends only the text you see in a preview
  after you press **Send**; sharing your work log with Udyoga and Vidya (a file you place); and Brahma sync, which keeps your records
  on your own devices through your own server, end to end encrypted. See [Sharing with Udyoga and Vidya](#sharing-with-udyoga-and-vidya).
- The database is encrypted (SQLCipher). Its key is kept in your computer's password store, or in the
  phone's secure key store on Android.
- A backup is made once a day; the last 14 are kept, encrypted with the same key.
- Sachiva also backs up before every update and every restore.
- Settings → **Your data** lists your backups. Press **Restore…** on one to see what it holds first; your
  current data is backed up before it is replaced.
- **Export a copy…** saves a file locked with a passphrase you choose, for moving to another device.
  **Restore from a file…** opens it there.

## ⬆️ Updates

- At start, Sachiva checks for a new version (it sends nothing about you or your jobs). If there is one,
  it shows what is new and asks. Nothing installs until you press **Install and restart**.
- Before installing, it backs up your data. Every download is checked against Sachiva's signature, so a
  damaged or altered file is refused.
- Changed your mind? Settings → **Updates** → **Go back to** the version you had before. If that version
  cannot read today's data, Sachiva tells you and uses the backup from before the update.
- On Android, the phone itself asks you to confirm the update. Android cannot go back a version; the
  backups from before each update stay available.
- Turn checking off in Settings → **Updates**.

> [!IMPORTANT]
> The recovery key is the only way to open your data if the device's key store is reset. Nobody else has a
> copy, and it cannot be reset. Keep it on paper.

## ❓ FAQ and troubleshooting

<details>
<summary>Sachiva says it is locked</summary>

The key on this device could not be read, for example after the password store was reset. Enter the
recovery key you wrote down. Your data has not been changed.
</details>

<details>
<summary>Can I put patient names in a job?</summary>

No. Use the reference codes your service already uses. The checker warns about health numbers, phone
numbers, birth dates, postcodes, e-mail addresses, names with a title, and street addresses. It can miss
things, so it is a safety net, not a guarantee.
</details>

<details>
<summary>Reminders on my phone come late</summary>

Open **Settings** → **Alarms on this phone** and allow both. Some phones also stop apps in the background:
look for "battery optimisation" or "app sleep" in the phone's settings. Reminders are planned three days
ahead, so open Sachiva at least every few days.
</details>

<details>
<summary>I closed the window and reminders stopped</summary>

Closing the window keeps Sachiva in the tray. **Quit** from the tray icon stops it. If you quit, start it
again from the app menu.
</details>

<details>
<summary>An update went wrong</summary>

Open Settings → **Updates** → **Go back to** the previous version. Then tell us with **Report a problem**
in Settings. It opens a GitHub form with the version and recent error messages filled in, and no job text.
</details>

<details>
<summary>Windows says "Windows protected your PC"</summary>

This warning appears for programs without a paid code-signing certificate. Choose **More info**, then
**Run anyway**. To be sure the file is genuine, check it against `SHA256SUMS.txt` (see Get started).
</details>

<details>
<summary>Why did a job jump to the top?</summary>

Scores move with the clock. Open the job, or hover it in **Tasks**, to read the reason.
</details>

## 🛠️ For developers

<details>
<summary>Build, test and screenshots</summary>

You need Rust (stable), Node.js 22, and on Linux the WebKitGTK 4.1, libayatana-appindicator and librsvg
development packages.

```bash
cd app
npm ci
npm run tauri dev           # run with live reload
npm run tauri build         # installers for this computer
```

Checks:

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
(cd app && npm run check)
scripts/check-public.sh     # leak scan before any commit or push
scripts/screenshots.sh      # re-render docs/screenshots from demo data
```

Layout:

| Folder | What is in it |
| --- | --- |
| `core/` | The rules, in Rust: jobs, score, repeats, reminders, counts, waiting lists, control charts, checker, encrypted store, backups |
| `export/` | Writes reports as spreadsheet (.xlsx), document (.docx), slides (.pptx) and PDF, and draws the charts |
| `app/src-tauri/` | The app shell: commands, tray, reminder timer, Android alarms |
| `app/src/` | The screens (Svelte) |
| `plugins/device/` | Keeping the database key safe on each platform, Android alarm settings |
| `app/harness/` | Fakes the app shell so screenshots run in a browser with demo data |
| `packaging/` | The Arch package recipe and the portable version's read-me |

Android and Windows builds run in GitHub Actions ([ci.yml](.github/workflows/ci.yml)).
</details>

<details>
<summary>Making a release</summary>

1. Set the same version in `app/src-tauri/tauri.conf.json`, `app/src-tauri/Cargo.toml` and
   `app/package.json`, and add a `## [<version>]` section to `CHANGELOG.md`.
2. Commit, tag `v<version>`, push the tag.
3. [release.yml](.github/workflows/release.yml) runs all checks, then waits for the owner's approval
   (the `release` environment holds the signing keys and accepts only `v*` tags).
4. It builds every file into a **draft** release, signs them, writes `latest.json` and
   `SHA256SUMS.txt`, and checks the signatures, the APK certificate and that the AppImage starts.
5. The owner reads the draft and publishes it. Apps see the update once it is published.

The Arch package is built from [packaging/arch/PKGBUILD](packaging/arch/PKGBUILD).
</details>

## Licence

MIT. See [LICENSE](LICENSE). Calendar import uses [ical.js 2.2.1](https://github.com/kewisch/ical.js/tree/v2.2.1), licensed under [MPL 2.0](app/src/lib/licenses/ical-js-MPL-2.0.txt).

> GitHub [@sudharamachandranrajeev](https://github.com/sudharamachandranrajeev)
