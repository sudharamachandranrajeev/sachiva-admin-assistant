// Helpers for the work log: the "done:" prefix, how a reading's amount is
// shown, and reading an amount the user types back in.
import type { LogFilter, LogGap, Milestone, MilestoneProgress, Reading, Sentence, Story, StoryPart, Tally, WorkLogEntry } from './api'

/** Largest number an amount may hold; matches core's MAX_QUANTITY. */
export const MAX_AMOUNT = 1_000_000_000

/** "done: filled 3 slots" in quick capture goes to the work log. Returns the
 *  words after the prefix, or null when there is no prefix. */
export function doneText(text: string): string | null {
  const m = text.match(/^\s*done\s*:\s*/i)
  return m ? text.slice(m[0].length).trim() : null
}

function num(n: number): string {
  return n.toLocaleString('en-GB', { maximumFractionDigits: 2 })
}

/** The amount in plain words: "14 of 16 cancellation slots", "10 to 12
 *  patients", "£1,200", "15%", "all 8 slots". Empty when there is none. */
export function amount(r: Pick<Reading, 'quantity' | 'quantityTo' | 'ofTotal' | 'all' | 'unit'>): string {
  const unit = r.unit?.trim() ?? ''
  if (r.quantity == null) return r.all ? ['all', unit].filter(Boolean).join(' ') : ''
  if (unit === '£') return `£${num(r.quantity)}${r.quantityTo != null ? ` to £${num(r.quantityTo)}` : ''}`
  if (unit === '%') return `${num(r.quantity)}%${r.quantityTo != null ? ` to ${num(r.quantityTo)}%` : ''}`
  let n = num(r.quantity)
  if (r.quantityTo != null) n += ` to ${num(r.quantityTo)}`
  if (r.all && r.ofTotal === r.quantity) n = `all ${n}`
  else if (r.ofTotal != null) n += ` of ${num(r.ofTotal)}`
  return [n, unit].filter(Boolean).join(' ')
}

export interface Amount {
  quantity: number | null
  quantityTo: number | null
  ofTotal: number | null
}

/** Read an amount typed by the user: "", "14", "14 of 16", "14/16",
 *  "10-12", "10 to 12", "1,200". Returns null when it cannot be read or does
 *  not add up (more done than the total, a range that runs backwards). */
export function parseAmount(input: string): Amount | null {
  const text = input.trim().toLowerCase().replace(/[£%]/g, '').replace(/[–—]/g, '-')
  if (!text) return { quantity: null, quantityTo: null, ofTotal: null }
  const n = String.raw`(\d{1,3}(?:,\d{3})+|\d+)(?:\.(\d+))?`
  const value = (whole: string, frac?: string) => Number(whole.replace(/,/g, '') + (frac ? `.${frac}` : ''))
  const ok = (...xs: (number | null)[]) => xs.every((x) => x == null || (Number.isFinite(x) && x >= 0 && x <= MAX_AMOUNT))
  let m = text.match(new RegExp(`^${n}$`))
  if (m) {
    const q = value(m[1], m[2])
    return ok(q) ? { quantity: q, quantityTo: null, ofTotal: null } : null
  }
  m = text.match(new RegExp(`^${n}\\s*(?:of|out of|/)\\s*${n}$`))
  if (m) {
    const [q, total] = [value(m[1], m[2]), value(m[3], m[4])]
    return ok(q, total) && total > 0 && q <= total ? { quantity: q, quantityTo: null, ofTotal: total } : null
  }
  m = text.match(new RegExp(`^${n}\\s*(?:-|to)\\s*${n}$`))
  if (m) {
    const [q, to] = [value(m[1], m[2]), value(m[3], m[4])]
    return ok(q, to) && to > q ? { quantity: q, quantityTo: to, ofTotal: null } : null
  }
  return null
}

/** How sure the reader was, in words. */
export function sureness(confidence: number): string {
  if (confidence >= 80) return 'Sure'
  if (confidence >= 50) return 'Fairly sure'
  return 'A guess'
}

/** "Today", "Yesterday" or a short date such as "Mon 2 Nov". `day` is YYYY-MM-DD. */
export function dayLabel(day: string, today = new Date()): string {
  const [y, m, d] = day.split('-').map(Number)
  const date = new Date(y, m - 1, d)
  const start = new Date(today.getFullYear(), today.getMonth(), today.getDate())
  const diff = Math.round((start.getTime() - date.getTime()) / 86_400_000)
  if (diff === 0) return 'Today'
  if (diff === 1) return 'Yesterday'
  const opts: Intl.DateTimeFormatOptions = { weekday: 'short', day: 'numeric', month: 'short' }
  if (y !== today.getFullYear()) opts.year = 'numeric'
  return date.toLocaleDateString('en-GB', opts).replace(',', '')
}

/** Today as YYYY-MM-DD in local time, for the latest day a correction may pick. */
export function isoDay(date = new Date()): string {
  const p = (n: number) => String(n).padStart(2, '0')
  return `${date.getFullYear()}-${p(date.getMonth() + 1)}-${p(date.getDate())}`
}

/** Add `id` to the list, or take it out if it is there. */
export function toggle<T>(list: T[], id: T): T[] {
  return list.includes(id) ? list.filter((x) => x !== id) : [...list, id]
}

/** One running total in plain words: "40 cancellation slots", "£500",
 *  "Booking: 6" (a number with no unit), "Booking 3 times" (no number), or
 *  "12 letters, plus 2 times with no number" when both. `label` names the type. */
export function tallyText(t: Tally, label: string): string {
  const unit = t.unit?.trim() ?? ''
  const times = (n: number) => `${n} ${n === 1 ? 'time' : 'times'}`
  if (!t.counted) return `${label}${unit && unit !== '%' ? ` (${unit})` : ''} ${times(t.times)}`
  const n = unit === '£' ? `£${num(t.amount)}` : unit ? `${num(t.amount)} ${unit}` : `${label}: ${num(t.amount)}`
  return t.times ? `${n}, plus ${times(t.times)} with no number` : n
}

/** The summary line's parts, biggest first, at most `max` of them. When two
 *  types share a unit, the type is named so "6 patients" is not ambiguous. */
export function summaryParts(tallies: Tally[], label: (id: string) => string, max = 6): { parts: string[]; more: number } {
  const units = new Map<string, number>()
  for (const t of tallies) if (t.counted && t.unit) units.set(t.unit.toLowerCase(), (units.get(t.unit.toLowerCase()) ?? 0) + 1)
  const parts = tallies.slice(0, max).map((t) => {
    const text = tallyText(t, label(t.activity))
    return t.counted && t.unit && (units.get(t.unit.toLowerCase()) ?? 0) > 1 ? `${text} (${label(t.activity)})` : text
  })
  return { parts, more: Math.max(0, tallies.length - max) }
}

/** The last `n` months, newest first, for the month filter: value YYYY-MM. */
export function recentMonths(today = new Date(), n = 24): { value: string; label: string }[] {
  const out = []
  for (let i = 0; i < n; i++) {
    const d = new Date(today.getFullYear(), today.getMonth() - i, 1)
    const value = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}`
    out.push({ value, label: d.toLocaleDateString('en-GB', { month: 'long', year: 'numeric' }) })
  }
  return out
}

export function emptyFilter(): LogFilter {
  return { text: '', activity: null, competency: null, ksf: null, month: null, archived: false }
}

/** Whether any search or filter is set (showing archived is not a filter). */
export function filtering(f: LogFilter): boolean {
  return Boolean(f.text.trim() || f.activity || f.competency || f.ksf || f.month)
}

/** Milestones in `list` that were not in `known`. The first look (`known`
 *  null) finds none, so opening the app never announces old milestones. */
export function freshMilestones(known: Set<string> | null, list: Milestone[]): Milestone[] {
  return known ? list.filter((m) => !known.has(m.id)) : []
}

/** The quiet unlock note: "Milestone reached: 50 cancellation slots filled",
 *  or "2 milestones reached: …, and 1 more". Null when there is none. */
export function unlockText(fresh: Milestone[]): string | null {
  if (!fresh.length) return null
  if (fresh.length === 1) return `Milestone reached: ${fresh[0].title}`
  const more = fresh.length - 1
  return `${fresh.length} milestones reached: ${fresh[0].title}, and ${more} more`
}

/** How far along, 0 to 100, for the progress bar. */
export function progressPercent(p: Pick<MilestoneProgress, 'have' | 'need'>): number {
  if (!(p.need > 0)) return 0
  return Math.max(0, Math.min(100, Math.round((p.have / p.need) * 100)))
}

/** The Work log filter a gap opens: its skill or KSF dimension. */
export function gapFilter(gap: Pick<LogGap, 'competency' | 'ksf'>): LogFilter {
  return { ...emptyFilter(), competency: gap.competency, ksf: gap.competency ? null : gap.ksf }
}

/** A time input's "16:00" as core reads it, "16:00:00". Bad input gives the
 *  default, 16:00. */
export function fullTime(hhmm: string): string {
  const m = hhmm.trim().match(/^([01]\d|2[0-3]):([0-5]\d)(?::([0-5]\d))?$/)
  return m ? `${m[1]}:${m[2]}:${m[3] ?? '00'}` : '16:00:00'
}

type Clauses = Pick<WorkLogEntry, 'archived' | 'reading'>

/** The parts of an entry that happened: the main reading and its "also",
 *  leaving out "couldn't book". An archived entry has none. Matches core. */
export function doneClauses(e: Clauses): Reading[] {
  return e.archived ? [] : [e.reading, ...e.reading.more].filter((r) => !r.negated)
}

function matches(rs: Reading[], f: LogFilter): boolean {
  return (!f.activity || rs.some((r) => r.activity === f.activity))
    && (!f.competency || rs.some((r) => r.competencies.includes(f.competency!)))
    && (!f.ksf || rs.some((r) => r.ksf.includes(f.ksf!)))
}

/** The list shows an entry that matched only on work that did not happen
 *  ("couldn't book"), or that has nothing done at all. It stays in the list,
 *  marked, but core does not count it as evidence. */
export function onlyNotDone(e: Clauses, f: LogFilter): boolean {
  const all = [e.reading, ...e.reading.more]
  if (e.archived || !all.some((r) => r.negated)) return false
  const done = doneClauses(e)
  return matches(all, f) && !(done.length > 0 && matches(done, f))
}

export const STORY_PARTS: { id: StoryPart; label: string }[] = [
  { id: 'situation', label: 'Situation' },
  { id: 'task', label: 'Task' },
  { id: 'action', label: 'Action' },
  { id: 'result', label: 'Result' },
]

/** Where a checker finding is, in words: "title" gives "Title", "action.0"
 *  "Action, sentence 1", "nextBand.ik1" "Note for IK1". */
export function placeLabel(at: string): string {
  const [head, rest] = at.split('.')
  const part = STORY_PARTS.find((p) => p.id === head)
  if (part) return rest != null ? `${part.label}, sentence ${Number(rest) + 1}` : part.label
  if (head === 'title') return 'Title'
  if (head === 'myBand') return 'My band'
  if (head === 'aimingFor') return "Band I'm aiming for"
  if (head === 'nextBand') return `Note for ${(rest ?? '').toUpperCase()}`
  return at
}

/** Where a sentence came from, for the line under it. */
export function sourceLabel(s: Pick<Sentence, 'entryId' | 'from'>, entries: Map<string, Pick<WorkLogEntry, 'day'>>): string {
  const e = s.entryId ? entries.get(s.entryId) : undefined
  const when = e ? dayLabel(e.day) : null
  if (s.from === 'you') return when ? `Your words, for the entry on ${when}` : 'Your words'
  if (!when) return 'From your work log'
  if (s.from === 'ai') return `Reworded with AI help, from your entry on ${when}`
  return s.from === 'record' ? `From Sachiva's records, for the entry on ${when}` : `From your entry on ${when}`
}

/** The story as plain text, to copy into a form or notes. A part with
 *  nothing in it says so rather than being left out. */
export function storyText(s: Pick<Story, 'title' | StoryPart>): string {
  const lines = [s.title]
  for (const p of STORY_PARTS) {
    const said = s[p.id].map((x) => x.text.trim()).filter(Boolean).join(' ')
    lines.push('', `${p.label}: ${said || '(not written yet)'}`)
  }
  return lines.join('\n')
}

/** The pack's default window, the 12 months up to today. Matches core. */
export function lastYear(today = new Date()): { from: string; to: string } {
  // A year back, clamped to the month's end (29 Feb gives 28 Feb), then the next day.
  const y = today.getFullYear() - 1
  const last = new Date(y, today.getMonth() + 1, 0).getDate()
  const from = new Date(y, today.getMonth(), Math.min(today.getDate(), last) + 1)
  return { from: isoDay(from), to: isoDay(today) }
}
