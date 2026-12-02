// What the whole UI shares: the dashboard, the open editor, the message bar.

import { defaultPriorities } from './importance'
import { api, message, type AppStatus, type Counter, type Dashboard, type FocusSession, type SyncStatus, type Task } from './api'
import { freshMilestones, unlockText } from './workLog'

export type View = 'dashboard' | 'tasks' | 'worklog' | 'lists' | 'reports' | 'settings'

interface Toast {
  text: string
  undo: boolean
  error: boolean
}

class AppState {
  status = $state<AppStatus | null>(null)
  dash = $state<Dashboard | null>(null)
  /** Open targets and tallies; the dashboard ranks only the other jobs. */
  counters = $state<Counter[]>([])
  focusSessions = $state<FocusSession[]>([])
  /** This device's id: its focus sessions carry it. */
  deviceId = $state('')
  /** Sync status for the status line and the nav badge; null until read. */
  sync = $state<SyncStatus | null>(null)
  priorityConfig = $state(structuredClone(defaultPriorities))
  managingPriorities = $state(false)
  view = $state<View>('dashboard')
  /** A sachiva://pair link the system opened Sachiva with: Settings › Sync joins with it. */
  pairLink = $state<string | null>(null)
  clinicTab = $state<'figures' | 'refill' | 'work'>('figures')
  editing = $state<{ task: Task; isNew: boolean } | null>(null)
  capturing = $state(false)
  importingCalendar = $state(false)
  toast = $state<Toast | null>(null)
  /** A quiet note when a work-log milestone is reached. */
  unlocked = $state<string | null>(null)
  /** The Work log page's tab. */
  logTab = $state<'log' | 'achievements' | 'talk' | 'stories' | 'appraisal' | 'share'>('log')
  /** The STAR story open in the Stories tab. */
  openStory = $state<string | null>(null)
  /** Bumped on every change so lists that fetch their own data reload. */
  version = $state(0)
  #timer: ReturnType<typeof setTimeout> | undefined
  #unlockTimer: ReturnType<typeof setTimeout> | undefined
  /** Milestone ids seen so far; null until the first look. */
  #milestones: Set<string> | null = null

  async loadStatus() {
    this.status = await api.status()
  }

  async refresh() {
    if (!this.status?.unlocked) return
    try {
      ;[this.dash, this.counters, this.focusSessions, this.priorityConfig, this.deviceId] = await Promise.all([api.dashboard(), api.counters(), api.focusSessions(), api.priorityLevels(), api.thisDevice()])
      this.version++
    } catch (e) {
      this.say(message(e), { error: true })
    }
    void this.checkMilestones()
  }

  /** Read the sync status again (after a change, a background sync, or a
   *  minute passing). Never shows an error: the status line is enough. */
  async refreshSync() {
    if (!this.status?.unlocked) return
    try {
      this.sync = await api.syncStatus()
    } catch {
      // Keep the last status.
    }
  }

  /** This device's running focus session, if any. */
  get myFocus(): FocusSession | undefined {
    return this.focusSessions.find((s) => !s.endedAt && (!s.device || s.device === this.deviceId))
  }

  /** Note any milestone reached since the last look. Never announces the
   *  ones already there when the app opens. */
  async checkMilestones() {
    try {
      const list = (await api.workLogAchievements()).unlocked
      const text = unlockText(freshMilestones(this.#milestones, list))
      this.#milestones = new Set(list.map((m) => m.id))
      if (text) {
        clearTimeout(this.#unlockTimer)
        this.unlocked = text
        this.#unlockTimer = setTimeout(() => (this.unlocked = null), 7000)
      }
    } catch {
      // Not worth a message: the Achievements tab shows any error.
    }
  }

  say(text: string, { undo = false, error = false } = {}) {
    if (error) remember(text)
    clearTimeout(this.#timer)
    this.toast = { text, undo, error }
    this.#timer = setTimeout(() => (this.toast = null), undo ? 8000 : 4000)
  }

  /** Run a change; on success show `done` with an Undo button. */
  async act(f: () => Promise<unknown>, done?: string) {
    try {
      await f()
      if (done) this.say(done, { undo: true })
    } catch (e) {
      this.say(message(e), { error: true })
    }
  }

  async undo() {
    try {
      const label = await api.undo()
      this.say(label ? `Undone: ${label}.` : 'Nothing to undo.')
    } catch (e) {
      this.say(message(e), { error: true })
    }
  }

  /** Open the editor on a copy of a saved job. */
  edit(task: Task) {
    this.editing = { task: $state.snapshot(task), isNew: false }
  }

  /** Open the editor on a fresh job; it is saved once it has a title. */
  async startNew(title = '') {
    this.editing = { task: await api.newTask(title), isNew: true }
  }

  /** All site names in use, for suggestions and filters. */
  get sites(): string[] {
    const all = [this.dash?.now, ...(this.dash?.items ?? [])].map((i) => i?.task.site.trim() ?? '')
    return [...new Set(all.filter(Boolean))].sort()
  }

  get tags(): string[] {
    const all = [this.dash?.now, ...(this.dash?.items ?? [])].flatMap((i) => i?.task.tags ?? [])
    return [...new Set(all)].sort()
  }
}

export const app = new AppState()

// The last few error messages, for "Report a problem". Messages only: they
// are Sachiva's own wording and never contain job text.
const ERRORS = 'sachiva.errors'

function remember(text: string) {
  try {
    const list: string[] = JSON.parse(localStorage.getItem(ERRORS) ?? '[]')
    const line = `${new Date().toISOString().slice(0, 16)} ${text}`
    localStorage.setItem(ERRORS, JSON.stringify([line, ...list].slice(0, 3)))
  } catch {
    // Storage blocked: the report goes without them.
  }
}

export function recentErrors(): string[] {
  try {
    const list = JSON.parse(localStorage.getItem(ERRORS) ?? '[]')
    return Array.isArray(list) ? list.filter((x) => typeof x === 'string').slice(0, 3) : []
  } catch {
    return []
  }
}
