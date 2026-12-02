// Types and calls for the Rust side. Field names match core's serde output.

import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import type { CalendarDraft } from './calendarImport'

export type Importance = 'low' | 'normal' | 'high' | 'veryHigh' | 'extremelyHigh'
export interface PrioritySuggestion { levelId: string; examples: number }
export interface PriorityConfig { revision: number; levels: { id: string; label: string }[] }
export type Status =
  | { state: 'open' }
  | { state: 'waiting'; on: string; chase: string | null }
  | { state: 'done'; at: string }
export type Weekday = 'mon' | 'tue' | 'wed' | 'thu' | 'fri' | 'sat' | 'sun'
export type Repeat =
  | { kind: 'daily'; every: number }
  | { kind: 'weekly'; every: number; days: Weekday[] }
  | { kind: 'monthly'; every: number; day: number }
  | { kind: 'afterDone'; days: number }

export interface CheckItem {
  text: string
  done: boolean
}

export type Span = 'day' | 'week' | 'month'

/** What sort of job this is; decides how the dashboard shows it. */
export type Kind =
  | { type: 'generic' }
  | { type: 'deadline' }
  | { type: 'target'; goal: number; unit: string; every: Span | null }
  | { type: 'tally'; unit: string }
  | { type: 'chase' }
  | { type: 'checklist' }
  | { type: 'appointment' }

export interface Task {
  id: string
  title: string
  kind: Kind
  workflow?: Workflow | null
  /** Groups counts in the performance report; empty = the title. */
  activity: string
  notes: string
  due: string | null
  appointment: string | null
  effortMin: number | null
  importance: Importance
  priorityLevel?: string | null
  status: Status
  pinned: boolean
  site: string
  tags: string[]
  checklist: CheckItem[]
  repeat: Repeat | null
  snoozedUntil: string | null
  createdAt: string
  updatedAt: string
}

export type Lane = 'overdue' | 'today' | 'waiting' | 'later'

export interface FocusSession { id: string; taskId: string; title: string; startedAt: string; endedAt: string | null; device: string }

export interface Item {
  task: Task
  score: number
  why: string
  overdue: boolean
  lane: Lane
}

export interface Figure {
  value: number
  label: string
  explain: string
  tone: '' | 'bad' | 'warn'
}

export interface Dashboard {
  now: Item | null
  items: Item[]
  figures: Figure[]
}

export interface Finding {
  kind: string
  start: number
  end: number
  text: string
  message: string
}

/** Work-log reading: the rule reader's guess, every part fixable. */
export type Polarity = 'positive' | 'negative' | 'neutral'
export type WorkLogField = 'activity' | 'quantity' | 'ofTotal' | 'unit' | 'competencies' | 'ksf' | 'day'
export interface Reading {
  activity: string
  verb: string | null
  object: string | null
  quantity: number | null
  quantityTo: number | null
  ofTotal: number | null
  all: boolean
  unit: string | null
  negated: boolean
  outcome: string | null
  polarity: Polarity
  scope: string | null
  scopeLevel: string | null
  time: string | null
  day: string | null
  competencies: string[]
  ksf: string[]
  confidence: number
  key: string
  learned: boolean
  more: Reading[]
}
export interface WorkLogEntry {
  id: string
  day: string
  text: string
  reading: Reading
  userFixed: WorkLogField[]
  archived: boolean
  /** Set when the entry came from an "Add to log?" suggestion. */
  source?: LogSource | null
  createdAt: string
  updatedAt: string
  revision: number
}
/** Check stops at findings; mask swaps them for [name] and so on; keep saves as typed. */
export type LogChoice = 'check' | 'mask' | 'keep'
export interface LogResult { entry: WorkLogEntry | null; findings: Finding[] }
export interface Named { id: string; label: string }
export interface WorkLogCatalogue { activities: Named[]; competencies: Named[]; ksf: Named[] }
export type LogPeriod = 'week' | 'month' | 'year'
/** One running total: an amount of a unit, and times done with no number. */
export interface Tally { activity: string; unit: string | null; amount: number; counted: number; times: number }
export interface LogTotals { period: LogPeriod; start: string; end: string; label: string; entries: number; tallies: Tally[] }
export interface LogWeek {
  year: number
  week: number
  start: string
  end: string
  label: string
  dates: string
  entries: WorkLogEntry[]
  tallies: Tally[]
}
/** Empty fields do not filter. `month` is YYYY-MM. */
export interface LogFilter {
  text: string
  activity: string | null
  competency: string | null
  ksf: string | null
  month: string | null
  archived: boolean
}
export type LogSourceKind = 'task' | 'clinicSlots' | 'delivery' | 'procurement' | 'focus'
export interface LogSource { kind: LogSourceKind; id: string; items: string[] }
/** "Add to log?": finished work Sachiva already knows about. */
export interface LogOffer { id: string; kind: LogSourceKind; day: string; at: string; text: string; items: string[]; reading: Reading }

export type MilestoneKind = 'amount' | 'times' | 'bestMonth' | 'firstActivity' | 'firstCompetency' | 'allCompetencies' | 'aboveLimit'
/** A milestone reached: saved once, never taken away. */
export interface Milestone {
  id: string
  kind: MilestoneKind
  title: string
  activity: string | null
  unit: string | null
  competency: string | null
  month: string | null
  /** The day of the entry that reached it. */
  day: string
  entryId: string
  entryText: string
  unlockedAt: string
}
/** "38 of 50 cancellation slots filled". */
export interface MilestoneProgress { id: string; text: string; have: number; need: number }
/** A skill or KSF dimension with nothing logged in 90 days. */
export interface LogGap { id: string; competency: string | null; ksf: string | null; since: string | null; text: string }
export interface Achievements { unlocked: Milestone[]; nextUp: MilestoneProgress[]; gap: LogGap | null }
/** One entry as evidence for a skill or KSF dimension, with why it ranks
 *  where it does: an outcome, a number, how far the work reached. */
export interface Evidence { entry: WorkLogEntry; outcome: boolean; number: boolean; scope: string | null; why: string[] }
export interface TopicCount { id: string; label: string; entries: number }
/** All 12 skills, and the KSF dimensions with evidence. Ids are
 *  "competency:accuracy" or "ksf:ik1". */
export interface Topics { competencies: TopicCount[]; ksf: TopicCount[] }
export interface Talk {
  id: string
  label: string
  evidence: Evidence[]
  /** "Filled 180 cancellation slots in 2026". */
  totals: string[]
  milestones: Milestone[]
  stories: Story[]
}
export type StoryPart = 'situation' | 'task' | 'action' | 'result'
/** entry: the entry's words; record: Sachiva's job, list or target for it; you: typed by you. */
export type SentenceFrom = 'entry' | 'record' | 'you' | 'ai'
export interface Sentence { text: string; entryId: string | null; from: SentenceFrom; we: boolean }
/** "missing:result" or "we:<entry id>". Worked out by core, never typed. */
export interface StoryQuestion { id: string; part: StoryPart; entryId: string | null; text: string }
export interface Story {
  id: string
  title: string
  entryIds: string[]
  situation: Sentence[]
  task: Sentence[]
  action: Sentence[]
  result: Sentence[]
  competencies: string[]
  ksf: string[]
  confirmed: boolean
  questions: StoryQuestion[]
  createdAt: string
  updatedAt: string
  revision: number
}
export type StoryAnswer = { kind: 'text'; text: string } | { kind: 'allMine' }
/** Optional AI help (desktop only, off by default). */
export type AiProvider = 'claudeCode' | 'ollama'
export interface AiSettings { enabled: boolean; provider: AiProvider; ollamaModel: string; ollamaHost: string; timeoutSecs: number }
/** `available` is false on Android: then nothing of AI help shows. */
export interface AiHelp { available: boolean; settings: AiSettings }
export interface AiFound { ready: boolean; message: string; models: string[] }
export interface AiCheck { claude: AiFound; ollama: AiFound }
export type AiAction = 'polishStory' | 'askEntry' | 'askStory'
export type AiRequest =
  | { kind: 'polishStory'; storyId: string }
  | { kind: 'askEntry'; entryId: string }
  | { kind: 'askStory'; storyId: string }
/** Exactly what will be sent, after the checker's mask. */
export interface AiPreview {
  token: string
  action: AiAction
  title: string
  provider: string
  model: string
  system: string
  message: string
  /** The answer form, when it is sent apart from the instructions. */
  format: string | null
}
export interface AiDropped { text: string; why: string }
export interface AiSuggestion { story: Story; parts: StoryPart[]; dropped: AiDropped[] }
export interface AiQuestion { text: string; part: StoryPart | null }
export type AiOutcome =
  | { kind: 'polish'; storyId: string; revision: number; suggestion: AiSuggestion }
  | { kind: 'questions'; entryId: string | null; storyId: string | null; questions: AiQuestion[] }
export interface AiSent { at: string; action: AiAction; provider: AiProvider; model: string; message: string }
/** A checker finding and where it is: "title", "action.0", "myBand". */
export type Located = Finding & { at: string }
/** Saved (value set) or held back by the checker (findings set). */
export interface Checked<T> { value: T | null; findings: Located[] }
export interface LogMonth {
  key: string
  label: string
  entries: number
  tallies: Tally[]
  milestones: Milestone[]
  competencies: TopicCount[]
  ksf: TopicCount[]
  top: Evidence[]
}
/** Your own words; no official band data comes with Sachiva. */
export interface Bands { myBand: string; aimingFor: string; nextBand: Record<string, string> }
export interface PackGroup {
  id: string
  label: string
  evidence: Evidence[]
  totals: string[]
  stories: Story[]
  milestones: Milestone[]
  expects: string | null
}
export interface Pack {
  from: string
  to: string
  myBand: string
  aimingFor: string
  entries: number
  ksf: PackGroup[]
  competencies: PackGroup[]
}
export type DocFormat = 'markdown' | 'docx' | 'pdf'
export interface PackSaved { saved: boolean; masked: number }
/** The optional Friday prompt. `at` is "16:00:00". */
export interface FridayPrompt { on: boolean; at: string }

export interface Trashed {
  task: Task
  deletedAt: string
}

export interface ReminderSettings {
  quietAfterEditMin: number
  repeatEveryMin: number
  urgentEveryMin: number
  urgentScore: number
  workStart: string
  workEnd: string
  weekends: boolean
}

/** "Remind on this device": kept on each device, never synced. */
export type OnDevice = 'always' | 'whenUsing' | 'never'

export interface ReminderDevice {
  rule: OnDevice
  /** This kind of device's default: phones always, computers when in use. */
  default: OnDevice
  /** No other device shares this data, so "when using" reminds always. */
  onlyDevice: boolean
}

/** A reminder that came recently and is not answered on any device. */
export interface RecentReminder {
  taskId: string
  /** The moment it was planned for. */
  at: string
  kind: string
  urgent: boolean
  title: string
  body: string
}

export type KeyStorage = 'keyring' | 'file' | 'androidKeystore'

export interface AppStatus {
  unlocked: boolean
  problem: string | null
  recoveryPending: boolean
  keyStorage: KeyStorage | null
  platform: string
  /** Something to tell the user once, such as a failed restore at start. */
  notice: string | null
  setupDone: boolean
}

export interface AlarmAccess {
  exact: boolean
  batteryUnrestricted: boolean
}

export type BackupKind = 'daily' | 'manual' | 'preUpdate' | 'beforeRestore' | 'beforeSync'

export interface Backup {
  name: string
  kind: BackupKind
  bytes: number
}

export interface Backups {
  folder: string
  files: Backup[]
}

export interface BackupSummary {
  schema: number
  openJobs: number
  doneJobs: number
  trashed: number
  clinicEntries: number
  clinicSlots: number
  templates: number
  focusSessions: number
  workLogEntries: number
  workLogStories?: number
  lastChange: string | null
}

export type InstallKind = 'installer' | 'appImage' | 'pacman' | 'portable' | 'android' | 'other'
export type UpdateMode = 'ask' | 'off'

export interface UpdateStatus {
  kind: InstallKind
  canInstall: boolean
  current: string
  previous: string | null
  mode: UpdateMode
}

export interface UpdateInfo {
  version: string
  notes: string | null
  date: string | null
  canInstall: boolean
}

export interface RollbackPlan {
  version: string
  backup: string | null
  needsRestore: boolean
}

/** Work log > Share: the file for Udyoga and Vidya, kept on this device. */
export interface ShareStatus {
  folder: string | null
  fileName: string
  /** Rewrite the file after log changes. Off until the user turns it on. */
  keepUpToDate: boolean
  lastWritten: string | null
  lastError: string | null
  /** False on Android: only Save a copy is offered there. */
  canUseFolder: boolean
}

/** What went wrong on the last sync try. */
export type SyncProblem = 'offline' | 'tailscale' | 'error'

/** Settings > Sync: Brahma sync of every record and the shared work-log row. */
export interface SyncStatus {
  signedIn: boolean
  server: string | null
  email: string | null
  /** Signed in, but the account's recovery key is needed once. */
  needsRecovery: boolean
  /** Shown while the other device is asked to approve a join. */
  joinCode: string | null
  lastSync: string | null
  lastError: string | null
  /** What kind of trouble lastError is. */
  problem: SyncProblem | null
  pending: number
  /** Records from other devices held back: made by a newer Sachiva. */
  held: number
  /** The version the account asks for, when this Sachiva is older: nothing is sent until it updates. */
  outdated: string | null
  /** Changes replaced on another device, waiting for Restore or Dismiss. */
  replaced: number
  /** Booking clashes to settle. */
  clashes: number
  /** Signed in, but this device holds records: sync waits for Merge or Use the account's data. */
  needsChoice: boolean
  /** This device's name, as the others see it. */
  deviceName: string
}

/** One device of the account. */
export interface SyncDevice {
  id: string
  name: string
  /** "Android phone", "Linux computer", … */
  kind: string
  /** When it last changed anything this device has seen (for this device: last sync). */
  lastSeen: string | null
  this: boolean
}

export interface SyncDevices {
  devices: SyncDevice[]
  /** Devices on the account with no Sachiva name: Udyoga, Vidya, or a Sachiva not yet updated. */
  others: number
  /** False when the server did not answer: the list is what this device knows. */
  reached: boolean
  error: string | null
}

/** Add a device: where the offer stands. */
export type PairStep =
  | { step: 'showing' }
  | { step: 'asked'; name: string; code: string }
  | { step: 'finishing'; name: string }
  | { step: 'done'; name: string }
  | { step: 'ended'; message: string }

/** Add a device on a signed-in device: the code to show and where it stands. */
export type AddDevice = PairStep & {
  /** The pairing link, for Copy link. */
  link: string
  /** The link as an SVG QR code, made on the Rust side. */
  qr: string
  secondsLeft: number
}

/** A pairing link the system opened Sachiva with, or why it was not one. */
export interface OpenedLink {
  link: string | null
  error: string | null
}

/** What Check connection found. */
export interface SyncChecked {
  ok: boolean
  name: string | null
  problem: SyncProblem | null
  error: string | null
}

/** A version of a record that a newer change from another device replaced. */
export interface Replaced {
  table: string
  id: string
  /** Which replaced version: a record can have more than one. */
  stamp: string
  /** "Job", "Waiting reference", … */
  kind: string
  title: string
  /** Made on this device (else on another one). */
  here: boolean
  /** "this device", the other device's name, or "another device (3f2a)". */
  device: string
  /** When it was replaced. */
  at: string
  /** The replaced version was a deletion. */
  deleted: boolean
  /** False when only a newer Sachiva can read it. */
  canRestore: boolean
}

/** What the clinic fill screen learns when it opens. */
export interface Pulled {
  signedIn: boolean
  lastSync: string | null
  lastError: string | null
}

export interface ClashPairing { slotId: string; entryId: string }
export interface ClashOption { label: string; keep: ClashPairing | null }
/** Two devices booked the same slot or reference: shown until settled. */
export interface ClinicClash {
  id: string
  kind: 'sharedSlot' | 'sharedEntry' | 'mismatch'
  title: string
  slots: string[]
  bookings: string[]
  options: ClashOption[]
}

export interface SyncLinkDone {
  kind: 'pair' | 'moved' | 'setup'
  server: string | null
  view: SyncStatus
}

export type Page = 'releases' | 'bug' | 'idea'

export interface Progress {
  taskId: string
  done: number
  goal: number | null
  unit: string
  /** The period it counts over; null for a one-off target. */
  span: Span | null
  today: number
  week: number
  month: number
  expected: number | null
  behind: boolean
  /** [met, of] over the last periods. */
  met: [number, number] | null
  line: string
  /** A total came out below zero (two devices took away at once); shown as 0. */
  disagree: boolean
}

/** An open target or tally with its progress. */
export interface Counter {
  task: Task
  progress: Progress
}

export interface Count {
  id: number
  /** The same on every device. */
  uid: string
  taskId: string
  at: string
  delta: number
  note: string
}

export interface WaitList {
  id: string
  name: string
  site: string
  clinic: string
  provider: string
  /** Upper band edges in weeks, rising. */
  bands: number[]
  targetWeeks: number | null
  archived: boolean
}

/** Figures for one list and period. null = not entered (never 0). */
export interface Figures {
  listId: string
  span: Span
  /** First day of the period, YYYY-MM-DD. */
  start: string
  total: number | null
  added: number | null
  removed: number | null
  booked: number | null
  bands: (number | null)[]
  longestWeeks: number | null
  note: string
}

export type ReportKind = 'performance' | 'waitingList'
export type ExportFormat = 'xlsx' | 'docx' | 'pptx' | 'pdf'

export interface ReportRequest {
  kind: ReportKind
  span: Span
  from: string
  to: string
  activities: string[]
  lists: string[]
}

export type SpcPoint = 'common' | 'improvement' | 'concern' | 'neutral'
export interface Variation {
  point: SpcPoint
  high: boolean
}
export type Assurance = 'pass' | 'fail' | 'inconsistent'

export interface Spc {
  mean: number
  upper: number
  lower: number
  points: (SpcPoint | null)[]
  trial: boolean
  variation: Variation
  assurance: Assurance | null
}

export interface Series {
  name: string
  values: (number | null)[]
}

export type ChartBody =
  | {
      type: 'spc'
      values: (number | null)[]
      spc: Spc | null
      target: number | null
      better: 'higher' | 'lower' | 'neither'
    }
  | { type: 'bars'; series: Series[]; stacked: boolean }

export interface Chart {
  title: string
  alt: string
  yLabel: string
  labels: string[]
  body: ChartBody
}

export interface SummaryRow {
  measure: string
  latest: number | null
  target: number | null
  variation: Variation | null
  assurance: Assurance | null
  met: string
}

/** A table cell: text, or a number (null = not entered). */
export type Cell = string | number | null

export interface Section {
  title: string
  intro: string
  charts: Chart[]
  table: { columns: string[]; rows: Cell[][] }
}

export interface Report {
  title: string
  period: string
  made: string
  footnote: string
  summary: SummaryRow[]
  sections: Section[]
}

export interface Preview {
  report: Report
  /** The summary table as text, as in the exports. */
  summary: string[][]
  /** SVG text per chart, per section. */
  charts: string[][]
}

export interface ClinicEntry {
  id: string; listId: string; reference: string; target: string; appointmentType: string; minutes: number
  days: number[]; earliest: string | null; latest: string | null
  state: { state: 'waiting' } | { state: 'archived' } | { state: 'booked'; slotId: string }
  revision: number; createdAt: string; updatedAt: string
}
export type ContactOutcome = 'noAnswer' | 'declined' | 'callBack'
export interface ClinicSlot {
  id: string; listId: string; start: string; minutes: number; appointmentType: string
  state: { state: 'open' } | { state: 'filled'; entryId: string; at: string } | { state: 'lost'; at: string }
  contacts: { entryId: string; at: string; outcome: ContactOutcome; note: string }[]
  revision: number; createdAt: string; updatedAt: string
}
export interface ClinicSummary {
  open: number; filled: number; lost: number; refillPercent: number | null; meanFillMinutes: number | null
}
export interface ClinicData { lists: WaitList[]; entries: ClinicEntry[]; slots: ClinicSlot[]; summary: ClinicSummary }
export interface ClinicCandidate { entry: ClinicEntry; why: string }

export type WorkflowKind = 'session' | 'procurement' | 'delivery'
export type ProcurementStage = 'request' | 'quote' | 'ordered' | 'partial' | 'received' | 'invoice'
export type Workflow =
  | { type: 'session'; listId: string; minutes: number; cancelled: boolean }
  | { type: 'procurement'; stage: ProcurementStage; supplier: string; quoteRef: string; poRef: string; quantity: number; received: number; expected: string | null; invoiceRef: string }
  | { type: 'delivery'; windowEnd: string | null; receiver: string; confirmedAt: string | null }
export interface TaskTemplate { id: string; name: string; task: Task; archived: boolean; revision: number }
export interface WorkData { tasks: Task[]; templates: TaskTemplate[]; lists: WaitList[] }

export const api = {
  workData: () => invoke<WorkData>('work_data'),
  newWorkflowTask: (kind: WorkflowKind, listId: string | null) => invoke<Task>('new_workflow_task', { kind, listId }),
  createTemplate: (taskId: string, name: string) => invoke<TaskTemplate>('create_template', { taskId, name }),
  archiveTemplate: (id: string, revision: number, archived: boolean) => invoke<void>('archive_template', { id, revision, archived }),
  taskFromTemplate: (id: string) => invoke<Task>('task_from_template', { id }),
  confirmDelivery: (id: string) => invoke<void>('confirm_delivery', { id }),
  cancelSession: (id: string) => invoke<void>('cancel_session', { id }),
  clinicData: () => invoke<ClinicData>('clinic_data'),
  clinicSummary: () => invoke<ClinicSummary>('clinic_summary'),
  clinicCandidates: (slotId: string) => invoke<ClinicCandidate[]>('clinic_candidates', { slotId }),
  newClinicEntry: (listId: string, reference: string, target: string) => invoke<ClinicEntry>('new_clinic_entry', { listId, reference, target }),
  newClinicSlot: (listId: string, start: string) => invoke<ClinicSlot>('new_clinic_slot', { listId, start }),
  saveClinicEntry: (entry: ClinicEntry) => invoke<ClinicEntry>('save_clinic_entry', { entry }),
  saveClinicSlot: (slot: ClinicSlot) => invoke<ClinicSlot>('save_clinic_slot', { slot }),
  contactClinicEntry: (slotId: string, revision: number, entryId: string, outcome: ContactOutcome, note: string) => invoke<void>('contact_clinic_entry', { slotId, revision, contact: { entryId, outcome, note } }),
  closeClinicSlot: (slotId: string, revision: number, entryId: string | null) => invoke<void>('close_clinic_slot', { slotId, revision, entryId }),
  status: () => invoke<AppStatus>('status'),
  recoveryKey: () => invoke<string>('recovery_key'),
  recoverySaved: () => invoke<void>('recovery_saved'),
  unlockWith: (recovery: string) => invoke<void>('unlock_with', { recovery }),
  dashboard: () => invoke<Dashboard>('get_dashboard'),
  importCalendar: (drafts: CalendarDraft[]) => invoke<{ imported: number; duplicates: number }>('import_calendar', { drafts }),
  focusSessions: () => invoke<FocusSession[]>('focus_sessions'),
  startFocus: (taskId: string) => invoke<FocusSession>('start_focus', { taskId }),
  stopFocus: (id: string) => invoke<FocusSession>('stop_focus', { id }),
  workLog: () => invoke<WorkLogEntry[]>('work_log'),
  workLogCatalogue: () => invoke<WorkLogCatalogue>('work_log_catalogue'),
  logDone: (text: string, choice: LogChoice = 'check') => invoke<LogResult>('log_done', { text, choice }),
  editWorkLogText: (id: string, revision: number, text: string, choice: LogChoice = 'check') =>
    invoke<LogResult>('edit_work_log_text', { id, revision, text, choice }),
  fixWorkLog: (entry: WorkLogEntry) => invoke<WorkLogEntry>('fix_work_log', { entry }),
  archiveWorkLog: (id: string, revision: number, archived: boolean) =>
    invoke<WorkLogEntry>('archive_work_log', { id, revision, archived }),
  workLogTotals: () => invoke<LogTotals[]>('work_log_totals'),
  workLogTimeline: (filter: LogFilter) => invoke<LogWeek[]>('work_log_timeline', { filter }),
  workLogOffers: () => invoke<LogOffer[]>('work_log_offers'),
  addWorkLogOffer: (id: string, choice: LogChoice = 'check') => invoke<LogResult>('add_work_log_offer', { id, choice }),
  dismissWorkLogOffer: (id: string) => invoke<null>('dismiss_work_log_offer', { id }),
  workLogAchievements: () => invoke<Achievements>('work_log_achievements'),
  snoozeWorkLogGap: (id: string) => invoke<null>('snooze_work_log_gap', { id }),
  workLogTopics: () => invoke<Topics>('work_log_topics'),
  workLogTalk: (topic: string) => invoke<Talk>('work_log_talk', { topic }),
  workLogStories: () => invoke<Story[]>('work_log_stories'),
  draftWorkLogStory: (entryIds: string[], choice: LogChoice = 'check') =>
    invoke<Checked<Story>>('draft_work_log_story', { entryIds, choice }),
  saveWorkLogStory: (story: Story, choice: LogChoice = 'check') => invoke<Checked<Story>>('save_work_log_story', { story, choice }),
  answerWorkLogStory: (id: string, revision: number, question: string, answer: StoryAnswer, choice: LogChoice = 'check') =>
    invoke<Checked<Story>>('answer_work_log_story', { id, revision, question, answer, choice }),
  deleteWorkLogStory: (id: string, revision: number) => invoke<null>('delete_work_log_story', { id, revision }),
  aiHelp: () => invoke<AiHelp>('get_ai_help'),
  setAiHelp: (settings: AiSettings) => invoke<AiSettings>('set_ai_help', { settings }),
  aiCheck: () => invoke<AiCheck>('ai_check'),
  aiPrepare: (request: AiRequest) => invoke<AiPreview>('ai_prepare', { request }),
  aiSend: (token: string) => invoke<AiOutcome>('ai_send', { token }),
  aiStop: () => invoke<null>('ai_stop'),
  aiCancel: () => invoke<null>('ai_cancel'),
  aiSentLog: () => invoke<AiSent[]>('ai_sent_log'),
  clearAiSentLog: () => invoke<null>('clear_ai_sent_log'),
  acceptWorkLogPolish: (id: string, revision: number, part: StoryPart, sentences: Sentence[], choice: LogChoice = 'check') =>
    invoke<Checked<Story>>('accept_work_log_polish', { id, revision, part, sentences, choice }),
  workLogMonths: () => invoke<LogMonth[]>('work_log_months'),
  getWorkLogBands: () => invoke<Bands>('get_work_log_bands'),
  setWorkLogBands: (bands: Bands, choice: LogChoice = 'check') => invoke<Checked<Bands>>('set_work_log_bands', { bands, choice }),
  workLogPack: (from: string | null, to: string | null) => invoke<Pack>('work_log_pack', { from, to }),
  exportAppraisalPack: (from: string | null, to: string | null, format: DocFormat) =>
    invoke<PackSaved>('export_appraisal_pack', { from, to, format }),
  shareStatus: () => invoke<ShareStatus>('share_status'),
  sharePickFolder: () => invoke<ShareStatus>('share_pick_folder'),
  shareWriteNow: () => invoke<ShareStatus>('share_write_now'),
  shareKeepUpToDate: (on: boolean) => invoke<ShareStatus>('share_keep_up_to_date', { on }),
  /** False when the user cancelled the save dialog. */
  shareSaveCopy: () => invoke<boolean>('share_save_copy'),
  syncStatus: () => invoke<SyncStatus>('sync_status'),
  syncSignIn: (server: string, email: string, password: string) => invoke<SyncStatus>('sync_sign_in', { server, email, password }),
  syncRecovery: (recoveryKey: string) => invoke<SyncStatus>('sync_recovery', { recoveryKey }),
  syncLink: (link: string) => invoke<SyncLinkDone>('sync_link', { link }),
  syncJoinCheck: () => invoke<SyncStatus>('sync_join_check'),
  syncCancelJoin: () => invoke<null>('sync_cancel_join'),
  syncNow: () => invoke<SyncStatus>('sync_now'),
  syncReplaced: () => invoke<Replaced[]>('sync_replaced'),
  /** True when Undo can take it back. */
  syncRestoreReplaced: (r: { table: string; id: string; stamp: string }) =>
    invoke<boolean>('sync_restore_replaced', { table: r.table, id: r.id, stamp: r.stamp }),
  syncDismissReplaced: (r: { table: string; id: string; stamp: string }) =>
    invoke<null>('sync_dismiss_replaced', { table: r.table, id: r.id, stamp: r.stamp }),
  /** Sync first when signed in; for the clinic fill screen. */
  syncPull: () => invoke<Pulled>('sync_pull'),
  clinicClashes: () => invoke<ClinicClash[]>('clinic_clashes'),
  resolveClinicClash: (clashId: string, keep: ClashPairing | null) => invoke<null>('resolve_clinic_clash', { clashId, keep }),
  syncSignOut: () => invoke<SyncStatus>('sync_sign_out'),
  /** First sync on a device that holds records. */
  syncFirst: (start: 'merge' | 'useAccount') => invoke<SyncStatus>('sync_first', { start }),
  syncDevices: () => invoke<SyncDevices>('sync_devices'),
  syncCheck: () => invoke<SyncChecked>('sync_check'),
  syncRenameDevice: (name: string) => invoke<SyncStatus>('sync_rename_device', { name }),
  /** Android: false when Tailscale is not installed. */
  syncOpenTailscale: () => invoke<boolean>('sync_open_tailscale'),
  /** Add a device: a new code (any earlier one is withdrawn). */
  syncAddDevice: () => invoke<AddDevice>('sync_add_device'),
  syncAddDeviceCheck: () => invoke<AddDevice>('sync_add_device_check'),
  syncAddDeviceAnswer: (allow: boolean) => invoke<AddDevice>('sync_add_device_answer', { allow }),
  syncAddDeviceClose: () => invoke<null>('sync_add_device_close'),
  /** The sachiva://pair link the system opened Sachiva with, once. */
  syncOpenedLink: () => invoke<OpenedLink>('sync_opened_link'),
  /** The id this device's focus sessions carry. */
  thisDevice: () => invoke<string>('this_device'),
  fridayPrompt: () => invoke<FridayPrompt>('get_friday_prompt'),
  setFridayPrompt: (prompt: FridayPrompt) => invoke<null>('set_friday_prompt', { prompt }),
  fridayOpensLog: () => invoke<boolean>('friday_opens_log'),
  doneTasks: () => invoke<Task[]>('done_tasks'),
  newTask: (title: string) => invoke<Task>('new_task', { title }),
  saveTask: (task: Task) => invoke<Task>('save_task', { task }),
  setImportance: (id: string, levelId: string) => invoke<void>('set_importance', { id, levelId }),
  priorityLevels: () => invoke<PriorityConfig>('priority_levels'),
  savePriorityLevels: (config: PriorityConfig) => invoke<PriorityConfig>('save_priority_levels', { config }),
  suggestPriority: (title: string, exclude: string | null = null) => invoke<PrioritySuggestion | null>('suggest_priority', { title, exclude }),
  complete: (id: string) => invoke<void>('complete', { id }),
  reopen: (id: string) => invoke<void>('reopen', { id }),
  deleteTask: (id: string) => invoke<void>('delete_task', { id }),
  restoreTask: (id: string) => invoke<void>('restore_task', { id }),
  trash: () => invoke<Trashed[]>('trash'),
  undo: () => invoke<string | null>('undo'),
  snooze: (id: string, minutes: number) => invoke<void>('snooze', { id, minutes }),
  check: (text: string) => invoke<Finding[]>('check_text', { text }),
  settings: () => invoke<ReminderSettings>('get_settings'),
  setSettings: (settings: ReminderSettings) => invoke<void>('set_settings', { settings }),
  reminderDevice: () => invoke<ReminderDevice>('reminder_device'),
  setReminderDevice: (rule: OnDevice) => invoke<void>('set_reminder_device', { rule }),
  recentReminders: () => invoke<RecentReminder[]>('recent_reminders'),
  dismissReminder: (taskId: string, at: string) => invoke<void>('dismiss_reminder', { taskId, at }),
  setupDone: () => invoke<void>('setup_done'),
  autostart: () => invoke<boolean>('autostart'),
  setAutostart: (on: boolean) => invoke<void>('set_autostart', { on }),
  backups: () => invoke<Backups>('backups'),
  backupNow: () => invoke<string>('backup_now'),
  /** False when the user cancelled the save dialog. */
  exportBackup: (passphrase: string) => invoke<boolean>('export_backup', { passphrase }),
  /** The picked file's name, or null when cancelled. */
  pickBackup: () => invoke<string | null>('pick_backup'),
  /** `name`: a backup in the folder; without it, the picked file with `passphrase`. */
  inspectBackup: (name: string | null, passphrase: string | null) =>
    invoke<BackupSummary>('inspect_backup', { name, passphrase }),
  restoreBackup: (name: string | null, passphrase: string | null) =>
    invoke<string>('restore_backup', { name, passphrase }),
  updateStatus: () => invoke<UpdateStatus>('update_status'),
  setUpdateMode: (mode: UpdateMode) => invoke<void>('set_update_mode', { mode }),
  checkUpdate: () => invoke<UpdateInfo | null>('check_update'),
  installUpdate: (version: string) => invoke<void>('install_update', { version }),
  rollbackPlan: () => invoke<RollbackPlan | null>('rollback_plan'),
  rollback: (restore: boolean) => invoke<void>('rollback', { restore }),
  openPage: (page: Page, fields: Record<string, string> = {}) => invoke<void>('open_page', { page, fields }),
  alarmAccess: () => invoke<AlarmAccess>('alarm_access'),
  openAlarmSettings: () => invoke<void>('open_alarm_settings'),
  openBatterySettings: () => invoke<void>('open_battery_settings'),
  counters: () => invoke<Counter[]>('counters'),
  /** Negative `delta` takes away; a correction is a new entry. */
  addCount: (id: string, delta: number, note = '') => invoke<Progress>('add_count', { id, delta, note }),
  recentCounts: (id: string) => invoke<Count[]>('recent_counts', { id }),
  waitlists: () => invoke<WaitList[]>('waitlists'),
  newWaitlist: (name: string) => invoke<WaitList>('new_waitlist', { name }),
  saveWaitlist: (list: WaitList) => invoke<WaitList>('save_waitlist', { list }),
  getFigures: (listId: string, span: Span, start: string) =>
    invoke<Figures>('get_figures', { listId, span, start }),
  saveFigures: (figures: Figures) => invoke<void>('save_figures', { figures }),
  previewReport: (req: ReportRequest) => invoke<Preview>('preview_report', { req }),
  /** False when the user cancelled the save dialog. */
  exportReport: (req: ReportRequest, format: ExportFormat) => invoke<boolean>('export_report', { req, format }),
}

/** Download progress of an update: bytes so far and the total, if known. */
export function onUpdateProgress(f: (done: number, total: number | null) => void): Promise<UnlistenFn> {
  return listen<[number, number | null]>('update-progress', (e) => f(e.payload[0], e.payload[1]))
}

/** Calls `f` whenever the data changes on the Rust side. */
export function onChanged(f: () => void): Promise<UnlistenFn> {
  return listen('changed', f)
}

/** A background sync finished (or failed). */
export function onSynced(f: () => void): Promise<UnlistenFn> {
  return listen('sync', f)
}

/** The system opened Sachiva with a pairing link: take it with syncOpenedLink. */
export function onPairLink(f: () => void): Promise<UnlistenFn> {
  return listen('pair-link', f)
}

/** Commands reject with a plain-language string; anything else becomes one. */
export function message(e: unknown): string {
  return typeof e === 'string' ? e : e instanceof Error ? e.message : 'Something went wrong.'
}
