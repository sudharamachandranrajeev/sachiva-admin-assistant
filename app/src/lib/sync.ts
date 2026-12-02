import type { Replaced } from './api'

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
  return `${r.here ? 'Made on this device' : 'Made on another device'} · replaced ${at(r.at)}`
}

/** "1 change replaced on another device", "3 changes …"; '' for none. */
export function replacedCount(n: number): string {
  if (n <= 0) return ''
  return `${n} ${n === 1 ? 'change' : 'changes'} replaced on another device`
}
