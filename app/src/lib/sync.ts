import type { Replaced, SyncChecked, SyncDevice, SyncProblem, SyncStatus } from './api'

/** Said on a count card whose totals came out below zero. */
export const DISAGREE = 'Totals from two devices disagree — check the corrections'

/** "just now", "5 min ago", "2 h ago", "3 days ago"; "not yet" for never. */
export function ago(iso: string | null, now: Date = new Date()): string {
  if (!iso) return 'not yet'
  const then = new Date(iso).getTime()
  if (Number.isNaN(then)) return 'not yet'
  const min = Math.floor((now.getTime() - then) / 60_000)
  if (min < 1) return 'just now'
  if (min < 60) return `${min} min ago`
  const h = Math.floor(min / 60)
  if (h < 24) return `${h} h ago`
  const d = Math.floor(h / 24)
  return d === 1 ? '1 day ago' : `${d} days ago`
}

/** "Job: Order gloves", "Job: Order gloves (deleted)". */
export function replacedName(r: Replaced): string {
  const name = r.title ? `${r.kind}: ${r.title}` : r.kind
  return r.deleted ? `${name} (deleted)` : name
}

/** Where the replaced version came from, and when it was replaced. */
export function replacedFrom(r: Replaced, at: (iso: string) => string): string {
  const where = r.here ? 'this device' : r.device || 'another device'
  return `Made on ${where} · replaced ${at(r.at)}`
}

/** The compact sync status line: null when sync is not set up. */
export interface SyncLine {
  text: string
  /** ok: synced; wait: changes waiting; warn: needs a look. */
  tone: 'ok' | 'wait' | 'warn'
  /** Offer to open Tailscale (Android only). */
  tailscale: boolean
}

const PROBLEM: Record<SyncProblem, string> = {
  offline: 'Offline: changes are saved here',
  tailscale: "Can't reach your sync server. Is Tailscale on?",
  error: 'Sync needs a look: see Settings › Sync',
}

/** "Synced 2 min ago", "3 changes waiting", "Offline: changes are saved here", … */
export function syncLine(s: SyncStatus | null, now: Date = new Date()): SyncLine | null {
  if (!s) return null
  if (s.needsRecovery) return { text: 'Sync needs your recovery key: see Settings › Sync', tone: 'warn', tailscale: false }
  if (!s.signedIn) return null
  if (s.needsChoice) return { text: 'Sync is waiting: choose how to start in Settings › Sync', tone: 'warn', tailscale: false }
  if (s.problem) return { text: PROBLEM[s.problem], tone: 'warn', tailscale: s.problem === 'tailscale' }
  if (s.pending > 0) return { text: `${s.pending} ${s.pending === 1 ? 'change' : 'changes'} waiting`, tone: 'wait', tailscale: false }
  if (!s.lastSync) return { text: 'Not synced yet', tone: 'wait', tailscale: false }
  const when = ago(s.lastSync, now)
  return { text: `Synced ${when}`, tone: 'ok', tailscale: false }
}

/** How many things wait for the user in Settings › Sync (nav badge). */
export function syncBadge(s: SyncStatus | null): number {
  if (!s?.signedIn) return 0
  return s.replaced + s.clashes + (s.needsChoice ? 1 : 0)
}

/** "Linux computer · last synced 2 min ago", "Android phone · last change seen 3 h ago". */
export function deviceSeen(d: SyncDevice, now: Date = new Date()): string {
  if (d.this) return d.lastSeen ? `${d.kind} · last synced ${ago(d.lastSeen, now)}` : `${d.kind} · not synced yet`
  return d.lastSeen ? `${d.kind} · last change seen ${ago(d.lastSeen, now)}` : `${d.kind} · no changes seen yet`
}

/** What Check connection says. */
export function checkedText(c: SyncChecked): string {
  if (c.ok) return c.name ? `Your sync server answered (${c.name}).` : 'Your sync server answered.'
  if (c.problem && c.problem !== 'error') return PROBLEM[c.problem]
  return c.error ? `Your sync server did not answer: ${c.error}` : 'Your sync server did not answer.'
}

/** "1 change replaced on another device", "3 changes …"; '' for none. */
export function replacedCount(n: number): string {
  if (n <= 0) return ''
  return `${n} ${n === 1 ? 'change' : 'changes'} replaced on another device`
}
