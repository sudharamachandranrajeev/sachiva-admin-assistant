# The work-log bridge (Sachiva to Udyoga and Vidya)

Sachiva shares your work log with Udyoga (story bank, CV bullets, daily
check-in) and Vidya (topics to learn). This page is for the apps that read
it. The message is the same whichever way it travels.

- Schema: [`work-log-v1.schema.json`](work-log-v1.schema.json)
- Example: [`fixtures/work-log-v1.json`](fixtures/work-log-v1.json), made by
  a Sachiva test from synthetic data (`UPDATE_FIXTURES=1 cargo test -p
  sachiva-core share` writes it again). Copy it into the reader's tests.
- Builder: `core/src/worklog/share.rs`

## Two routes

1. **File.** Work log > Share writes `sachiva-work-log.json` to a folder the
   user chooses, for example their career file folder. The file is written
   to a temporary name and then renamed, so a reader never sees half a file.
   It is rewritten after log changes only if the user turned on "Keep it up
   to date" (off by default). On Android, Sachiva saves a one-off copy where
   the user picks.
2. **Brahma sync.** One row of the shared table `bridge_work_log`:

   | column    | value                                          |
   |-----------|------------------------------------------------|
   | `id`      | `sachiva.worklog` (the only row)               |
   | `source`  | `sachiva`                                      |
   | `log`     | the message below, as JSON text                |
   | `updated` | when Sachiva wrote it, UTC ISO 8601 (`2026-11-30T09:00:00Z`) |

   Sachiva writes it; Udyoga and Vidya only read it. It syncs end to end
   encrypted like every Brahma table. Sachiva's own records sync in their
   own `sachiva_*` tables, which Udyoga and Vidya do not read.

## Reading rules

- Check `v`. This page describes `v: 1`. A newer Sachiva may add fields
  without changing `v`: **ignore fields you do not know**. A different `v`
  means a reader update is needed; keep the last message you could read.
- The bytes are stable: the same content always encodes the same way, so a
  changed `log` (or file) means something changed.
- Text is already pseudonymised and masked. Anything the confidentiality
  checker flags reads `[name]`, `[health number]`, `[phone]`, `[date]`,
  `[postcode]`, `[email]` or `[address]`, and a field it still flags after
  masking reads `[held back]`. Do not try to undo this.
- Stories arrive **unconfirmed** in Udyoga, whatever `confirmed` says: the
  user confirms them there before they count. A sentence with `we: true`
  still says "we"; only the user can say what they did themselves.
- Vidya only suggests from it: the user taps Add.
- Nothing about AI help is in the message: not its settings and not the log
  of what was sent.

## The message (v1)

Top level, in this order:

| field          | type                 | notes |
|----------------|----------------------|-------|
| `v`            | 1                    | version |
| `source`       | `"sachiva"`          | |
| `asOf`         | date `YYYY-MM-DD`    | the day it was built for |
| `window`       | `{from, to}` dates   | the 24 months up to `asOf`, both ends included |
| `entries`      | array of entry       | oldest first; archived entries left out |
| `counts`       | array of count       | months, then years; oldest first |
| `achievements` | array of achievement | milestones reached inside the window |
| `gap`          | gap or `null`        | the one current gap suggestion |
| `stories`      | array of story       | STAR drafts using an entry in the window, by id |
| `profile`      | profile, optional    | only when the user set a band |

**entry**: `id`, `day`, `text`, `activity`, `verb`, `object`, `quantity`,
`ofTotal`, `unit`, `outcome`, `polarity` (`positive`, `negative`,
`neutral`), `scope` (the words found), `scopeLevel` (`team`, `clinic`,
`site`, `multi_site`, `service`, `organisation` or null), `competencies`
(Udyoga's 12 ids), `ksf` (NHS KSF dimension ids such as `core1`, `ik2`),
`negated` (the work did not happen, so it is not evidence), `sourceKind`
(`task`, `clinicSlots`, `delivery`, `procurement`, `focus` or null).
Numbers may be null; whole numbers are written as integers. The reading is
of the entry's main clause; `counts` include every clause.

**count**: `period` (`month` or `year`), `key` (`2026-11` or `2026`),
`activity`, `unit` (null when none), `amount` (sum of the numbers given),
`counted` (clauses with a number), `times` (clauses with no number, each
once). Percentages are never added up. A year only counts the entries
inside the window.

**achievement**: `id`, `kind` (`amount`, `times`, `bestMonth`,
`firstActivity`, `firstCompetency`, `allCompetencies`, `aboveLimit`),
`title`, `activity`, `unit`, `competency`, `month`, `threshold` (the step
crossed for `amount` and `times`, else null), `day`, `entryId`,
`entryText` (the entry that crossed it, masked).

**gap**: `id` (`competency:<id>` or `ksf:<id>`), `competency`, `ksf`,
`since` (date or null when never), `text`.

**story**: `id`, `title`, `entryIds`, `situation`, `task`, `action`,
`result` (arrays of sentence), `confirmed`, `competencies`, `ksf`,
`questions`.

**sentence**: `text`, `entryId` (null only for the user's own words),
`from` (`entry`, `record`, `you`, `ai`), `we`.

**question**: `id` (`missing:<part>` or `we:<entry id>`), `part`
(`situation`, `task`, `action`, `result`), `entryId`, `text`.

**profile**: `myBand`, `aimingFor`. The notes per KSF dimension stay in
Sachiva.

## Notes for brahma_core (Dart)

In `core/lib/src/db/bridges.dart`, next to the money and wealth bridges:

- `WorkLogColumns`: table `bridge_work_log`, row id `sachiva.worklog`,
  columns `source`, `log`, `updated` (all text).
- `WorkLog.parse(String log)`: never throws; a damaged or missing field
  reads as empty, unknown fields are ignored, and `v != 1` reads as empty
  with the version kept so the app can say "update to read this".
- Test it against `docs/fixtures/work-log-v1.json` copied from Sachiva.
