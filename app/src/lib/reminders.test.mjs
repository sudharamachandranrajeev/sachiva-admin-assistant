import { test } from 'node:test'
import assert from 'node:assert/strict'
import { ON_DEVICE_CHOICES, choiceHint, choiceLabel, onDeviceNote, recentLine } from './reminders.ts'

const dev = (over) => ({ rule: 'whenUsing', default: 'whenUsing', onlyDevice: false, ...over })

test('the three choices, with the default named for this kind of device', () => {
  assert.deepEqual(ON_DEVICE_CHOICES.map((c) => c.value), ['always', 'whenUsing', 'never'])
  const [always, using] = ON_DEVICE_CHOICES
  assert.equal(choiceLabel(using, dev({}), false), "Only when I'm using it (default on computers)")
  assert.equal(choiceLabel(always, dev({}), false), 'Always')
  assert.equal(choiceLabel(always, dev({ default: 'always' }), true), 'Always (default on phones)')
  assert.match(choiceHint(using, false), /window is in front, or was in the last 10 minutes/)
  assert.match(choiceHint(using, true), /open on screen/)
  assert.equal(choiceHint(always, true), always.hint)
})

test('a note only when the choice cannot work as it says', () => {
  assert.equal(onDeviceNote(dev({})), null)
  assert.equal(onDeviceNote(dev({ rule: 'always', onlyDevice: true })), null)
  assert.match(onDeviceNote(dev({ onlyDevice: true })), /reminds you always for now/)
  assert.match(onDeviceNote(dev({ rule: 'never', onlyDevice: true })), /nothing will remind you/)
  assert.equal(onDeviceNote(dev({ rule: 'never' })), null)
})

test('a recent reminder reads with its local time', () => {
  const at = new Date(2026, 10, 30, 14, 5).toISOString()
  const r = { taskId: 't1', at, kind: 'due', urgent: false, title: 'Due now: Send letters', body: '' }
  assert.equal(recentLine(r), 'Due now: Send letters · 14:05')
  assert.equal(recentLine({ ...r, at: 'garbage' }), 'Due now: Send letters')
})
