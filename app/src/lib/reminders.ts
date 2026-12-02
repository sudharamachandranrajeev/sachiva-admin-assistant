// Words for "Remind on this device" and the recent-reminders card.
import type { OnDevice, RecentReminder, ReminderDevice } from './api'

export interface OnDeviceChoice {
  value: OnDevice
  label: string
  hint: string
}

export const ON_DEVICE_CHOICES: OnDeviceChoice[] = [
  { value: 'always', label: 'Always', hint: 'Every reminder comes on this device.' },
  {
    value: 'whenUsing',
    label: "Only when I'm using it",
    hint: "Reminders come here while you are using Sachiva on this device: its window is in front, or was in the last 10 minutes. Otherwise your other devices remind you.",
  },
  { value: 'never', label: 'Never', hint: 'No reminders on this device. Your other devices still remind you.' },
]

/** "Always (default on phones)". */
export function choiceLabel(c: OnDeviceChoice, d: ReminderDevice, phone: boolean): string {
  return c.value === d.default ? `${c.label} (default on ${phone ? 'phones' : 'computers'})` : c.label
}

/** What the choice does here: on a phone, "using it" means Sachiva is open on screen. */
export function choiceHint(c: OnDeviceChoice, phone: boolean): string {
  if (phone && c.value === 'whenUsing') {
    return 'Reminders come here only while Sachiva is open on screen. Otherwise your other devices remind you.'
  }
  return c.hint
}

/** A note under the choice when it does not work as it says, or null. */
export function onDeviceNote(d: ReminderDevice): string | null {
  if (!d.onlyDevice) return null
  if (d.rule === 'whenUsing') return 'No other device shares your data yet, so this device reminds you always for now.'
  if (d.rule === 'never') return 'No other device shares your data yet: with Never, nothing will remind you.'
  return null
}

/** "Due now: Send letters · 14:15". */
export function recentLine(r: RecentReminder): string {
  const d = new Date(r.at)
  const hm = Number.isNaN(d.getTime())
    ? ''
    : ` · ${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`
  return `${r.title}${hm}`
}
