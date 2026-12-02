import { test } from 'node:test'
import assert from 'node:assert/strict'
import { ago, replacedCount, replacedFrom, replacedName } from './sync.ts'
import { shownPriorityId } from './importance.ts'

const now = new Date('2026-11-30T09:00:00Z')
test('last synced reads in plain words', () => {
  assert.equal(ago(null, now), 'not yet')
  assert.equal(ago('garbage', now), 'not yet')
  assert.equal(ago('2026-11-30T08:59:31Z', now), 'just now')
  assert.equal(ago('2026-11-30T08:59:00Z', now), '1 min ago')
  assert.equal(ago('2026-11-30T08:12:00Z', now), '48 min ago')
  assert.equal(ago('2026-11-30T06:00:00Z', now), '3 h ago')
  assert.equal(ago('2026-11-29T08:00:00Z', now), '1 day ago')
  assert.equal(ago('2026-11-25T09:00:00Z', now), '5 days ago')
})

const r = (over) => ({ table: 'sachiva_task', id: 't1', kind: 'Job', title: 'Order gloves', here: false, at: '2026-11-30T08:00:00Z', deleted: false, canRestore: true, ...over })
test('replaced changes are named and placed', () => {
  assert.equal(replacedName(r({})), 'Job: Order gloves')
  assert.equal(replacedName(r({ deleted: true })), 'Job: Order gloves (deleted)')
  assert.equal(replacedName(r({ kind: 'Dismissed suggestion', title: '' })), 'Dismissed suggestion')
  assert.equal(replacedFrom(r({}), () => 'today'), 'Made on another device · replaced today')
  assert.equal(replacedFrom(r({ here: true }), () => 'today'), 'Made on this device · replaced today')
  assert.equal(replacedCount(0), '')
  assert.equal(replacedCount(1), '1 change replaced on another device')
  assert.equal(replacedCount(3), '3 changes replaced on another device')
})

const levels = { revision: 3, levels: [{ id: 'low', label: 'Low' }, { id: 'normal', label: 'Normal' }, { id: 'high', label: 'High' }] }
test('a priority level another device removed shows as the default', () => {
  const task = (priorityLevel, importance = 'high') => ({ priorityLevel, importance })
  assert.equal(shownPriorityId(task(null), levels), 'high')
  assert.equal(shownPriorityId(task('0193e4a0-gone'), levels), 'high')
  assert.equal(shownPriorityId(task('0193e4a0-gone', 'extremelyHigh'), levels), 'normal')
  assert.equal(shownPriorityId(task('low'), levels), 'low')
})
