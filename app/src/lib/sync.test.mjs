import { test } from 'node:test'
import assert from 'node:assert/strict'
import { TAILSCALE_HELP, ago, checkedText, countdown, deviceSeen, expiresText, replacedCount, replacedFrom, replacedName, secondsLeft, syncBadge, syncLine, versionNotice } from './sync.ts'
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

const r = (over) => ({ table: 'sachiva_task', id: 't1', kind: 'Job', title: 'Order gloves', here: false, device: 'Ward laptop', at: '2026-11-30T08:00:00Z', deleted: false, canRestore: true, ...over })
test('replaced changes are named and placed', () => {
  assert.equal(replacedName(r({})), 'Job: Order gloves')
  assert.equal(replacedName(r({ deleted: true })), 'Job: Order gloves (deleted)')
  assert.equal(replacedName(r({ kind: 'Dismissed suggestion', title: '' })), 'Dismissed suggestion')
  assert.equal(replacedFrom(r({}), () => 'today'), 'Made on Ward laptop · replaced today')
  assert.equal(replacedFrom(r({ device: '' }), () => 'today'), 'Made on another device · replaced today')
  assert.equal(replacedFrom(r({ here: true }), () => 'today'), 'Made on this device · replaced today')
  assert.equal(replacedCount(0), '')
  assert.equal(replacedCount(1), '1 change replaced on another device')
  assert.equal(replacedCount(3), '3 changes replaced on another device')
})

const st = (over) => ({
  signedIn: true, server: 'https://sync.example.org', email: 'a@example.com', needsRecovery: false, joinCode: null,
  lastSync: '2026-11-30T08:58:00Z', lastError: null, problem: null, pending: 0, held: 0, outdated: null, replaced: 0, clashes: 0,
  needsChoice: false, deviceName: 'Ward laptop', ...over,
})
test('the sync status line reads in plain words', () => {
  assert.equal(syncLine(null, now), null)
  assert.equal(syncLine(st({ signedIn: false }), now), null, 'nothing to say before signing in')
  assert.deepEqual(syncLine(st({}), now), { text: 'Synced 2 min ago', tone: 'ok', tailscale: false })
  assert.equal(syncLine(st({ lastSync: '2026-11-30T08:59:40Z' }), now).text, 'Synced just now')
  assert.equal(syncLine(st({ lastSync: null }), now).text, 'Not synced yet')
  assert.deepEqual(syncLine(st({ pending: 1 }), now), { text: '1 change waiting', tone: 'wait', tailscale: false })
  assert.equal(syncLine(st({ pending: 3 }), now).text, '3 changes waiting')
  assert.equal(syncLine(st({ pending: 3, problem: 'offline' }), now).text, 'Offline: changes are saved here')
  assert.deepEqual(syncLine(st({ problem: 'tailscale' }), now), { text: "Can't reach your sync server. Is Tailscale on?", tone: 'warn', tailscale: true })
  assert.equal(syncLine(st({ problem: 'error' }), now).text, 'Sync needs a look: see Settings › Sync')
  assert.equal(syncLine(st({ needsChoice: true, problem: 'offline' }), now).text, 'Sync is waiting: choose how to start in Settings › Sync')
  assert.equal(syncLine(st({ signedIn: false, needsRecovery: true }), now).tone, 'warn')
})

test('the nav badge counts what waits for the user', () => {
  assert.equal(syncBadge(null), 0)
  assert.equal(syncBadge(st({ signedIn: false, replaced: 2 })), 0)
  assert.equal(syncBadge(st({ replaced: 2, clashes: 1 })), 3)
  assert.equal(syncBadge(st({ needsChoice: true })), 1)
})

test('the update notice counts held items and names an outdated device', () => {
  assert.equal(versionNotice(null), null)
  assert.equal(versionNotice(st({})), null)
  assert.equal(versionNotice(st({ signedIn: false, held: 2 })), null)
  assert.equal(versionNotice(st({ held: 1 })), '1 item was made by a newer Sachiva. Update this device.')
  assert.equal(versionNotice(st({ held: 3 })), '3 items were made by a newer Sachiva. Update this device.')
  assert.equal(versionNotice(st({ held: 3, outdated: '0.7.0' })), 'Your other devices use a newer Sachiva. Update this device to keep syncing.')
  assert.deepEqual(syncLine(st({ outdated: '0.7.0', pending: 2, needsChoice: true }), now), { text: 'Update Sachiva to keep syncing', tone: 'warn', tailscale: false })
  assert.equal(syncBadge(st({ held: 4 })), 1, 'one notice, however many items')
  assert.equal(syncBadge(st({ outdated: '0.7.0', held: 4 })), 1)
})

test('devices and connection checks read in plain words', () => {
  const d = { id: 'a', name: 'Ward laptop', kind: 'Linux computer', lastSeen: '2026-11-30T06:00:00Z', this: false }
  assert.equal(deviceSeen(d, now), 'Linux computer · last change seen 3 h ago')
  assert.equal(deviceSeen({ ...d, lastSeen: null }, now), 'Linux computer · no changes seen yet')
  assert.equal(deviceSeen({ ...d, this: true, lastSeen: null }, now), 'Linux computer · not synced yet')
  assert.equal(checkedText({ ok: true, name: 'Home', problem: null, error: null }), 'Your sync server answered (Home).')
  assert.equal(checkedText({ ok: true, name: null, problem: null, error: null }), 'Your sync server answered.')
  assert.equal(checkedText({ ok: false, name: null, problem: 'tailscale', error: 'Sync server unreachable' }), "Can't reach your sync server. Is Tailscale on?")
  assert.equal(checkedText({ ok: false, name: null, problem: 'error', error: 'That address is not a Brahma sync server' }), 'Your sync server did not answer: That address is not a Brahma sync server')
})

const levels = { revision: 3, levels: [{ id: 'low', label: 'Low' }, { id: 'normal', label: 'Normal' }, { id: 'high', label: 'High' }] }
test('a priority level another device removed shows as the default', () => {
  const task = (priorityLevel, importance = 'high') => ({ priorityLevel, importance })
  assert.equal(shownPriorityId(task(null), levels), 'high')
  assert.equal(shownPriorityId(task('0193e4a0-gone'), levels), 'high')
  assert.equal(shownPriorityId(task('0193e4a0-gone', 'extremelyHigh'), levels), 'normal')
  assert.equal(shownPriorityId(task('low'), levels), 'low')
})

test('the pairing countdown reads as minutes and seconds', () => {
  assert.equal(countdown(590), '9:50')
  assert.equal(countdown(600), '10:00')
  assert.equal(countdown(65), '1:05')
  assert.equal(countdown(5), '0:05')
  assert.equal(countdown(0), '0:00')
  assert.equal(countdown(-3), '0:00')
  assert.equal(countdown(59.9), '0:59')
  const t0 = Date.parse('2026-12-02T09:00:00Z')
  assert.equal(secondsLeft(t0 + 590_000, t0), 590)
  assert.equal(secondsLeft(t0 + 1_500, t0), 2, 'part of a second still counts')
  assert.equal(secondsLeft(t0 - 1_000, t0), 0)
  assert.equal(expiresText(590), 'Expires in 9:50')
  assert.equal(expiresText(0), 'Expired')
  assert.match(TAILSCALE_HELP, /same Tailscale account/)
})
