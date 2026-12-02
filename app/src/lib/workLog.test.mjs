import { test } from 'node:test'
import assert from 'node:assert/strict'
import { amount, dayLabel, doneText, emptyFilter, filtering, freshMilestones, fullTime, gapFilter, isoDay, parseAmount, progressPercent, recentMonths, summaryParts, sureness, tallyText, toggle, unlockText } from './workLog.ts'

test('done: prefix routes quick capture to the work log', () => {
  assert.equal(doneText('done: filled 3 slots'), 'filled 3 slots')
  assert.equal(doneText('  DONE :  chased 2 POs '), 'chased 2 POs')
  assert.equal(doneText('done:'), '')
  assert.equal(doneText('Order dressings when done: Friday'), null)
  assert.equal(doneText('done chasing'), null)
})

const r = (over) => ({ quantity: null, quantityTo: null, ofTotal: null, all: false, unit: null, ...over })
test('amount reads in plain words', () => {
  assert.equal(amount(r({ quantity: 14, ofTotal: 16, unit: 'cancellation slots' })), '14 of 16 cancellation slots')
  assert.equal(amount(r({ quantity: 10, quantityTo: 12, unit: 'patients' })), '10 to 12 patients')
  assert.equal(amount(r({ quantity: 1200, unit: '£' })), '£1,200')
  assert.equal(amount(r({ quantity: 15, unit: '%' })), '15%')
  assert.equal(amount(r({ quantity: 8, ofTotal: 8, all: true, unit: 'slots' })), 'all 8 slots')
  assert.equal(amount(r({ all: true, unit: 'patients' })), 'all patients')
  assert.equal(amount(r({ quantity: 3 })), '3')
  assert.equal(amount(r({ unit: 'letters' })), '')
})

test('typed amounts are read back, and nonsense is refused', () => {
  assert.deepEqual(parseAmount(''), { quantity: null, quantityTo: null, ofTotal: null })
  assert.deepEqual(parseAmount('14'), { quantity: 14, quantityTo: null, ofTotal: null })
  assert.deepEqual(parseAmount('14 of 16'), { quantity: 14, quantityTo: null, ofTotal: 16 })
  assert.deepEqual(parseAmount('14/16'), { quantity: 14, quantityTo: null, ofTotal: 16 })
  assert.deepEqual(parseAmount('14 out of 16'), { quantity: 14, quantityTo: null, ofTotal: 16 })
  assert.deepEqual(parseAmount('10-12'), { quantity: 10, quantityTo: 12, ofTotal: null })
  assert.deepEqual(parseAmount('10 to 12'), { quantity: 10, quantityTo: 12, ofTotal: null })
  assert.deepEqual(parseAmount('£1,200'), { quantity: 1200, quantityTo: null, ofTotal: null })
  assert.deepEqual(parseAmount('2.5'), { quantity: 2.5, quantityTo: null, ofTotal: null })
  for (const bad of ['16 of 14', '12-10', 'lots', '-3', '5 of 0', '99999999999', '1e5']) {
    assert.equal(parseAmount(bad), null, bad)
  }
})

test('sureness, day labels and toggles', () => {
  assert.equal(sureness(95), 'Sure')
  assert.equal(sureness(60), 'Fairly sure')
  assert.equal(sureness(20), 'A guess')
  const today = new Date(2026, 10, 4, 15, 0)
  assert.equal(dayLabel('2026-11-04', today), 'Today')
  assert.equal(dayLabel('2026-11-03', today), 'Yesterday')
  assert.equal(dayLabel('2026-11-02', today), 'Mon 2 Nov')
  assert.match(dayLabel('2025-12-20', today), /2025/)
  assert.equal(isoDay(today), '2026-11-04')
  assert.deepEqual(toggle(['a', 'b'], 'a'), ['b'])
  assert.deepEqual(toggle(['a'], 'b'), ['a', 'b'])
})

const t = (over) => ({ activity: 'booking', unit: null, amount: 0, counted: 0, times: 0, ...over })
test('running totals read in plain words, times apart from amounts', () => {
  assert.equal(tallyText(t({ unit: 'cancellation slots', amount: 40, counted: 3 }), 'Cancelled slots'), '40 cancellation slots')
  assert.equal(tallyText(t({ unit: '£', amount: 1500, counted: 2 }), 'Orders'), '£1,500')
  assert.equal(tallyText(t({ amount: 6, counted: 1 }), 'Booking'), 'Booking: 6')
  assert.equal(tallyText(t({ times: 3 }), 'Booking'), 'Booking 3 times')
  assert.equal(tallyText(t({ unit: 'patients', times: 1 }), 'Booking'), 'Booking (patients) 1 time')
  assert.equal(tallyText(t({ unit: '%', times: 2 }), 'Improving'), 'Improving 2 times')
  assert.equal(tallyText(t({ unit: 'letters', amount: 12, counted: 2, times: 2 }), 'Letters'), '12 letters, plus 2 times with no number')
})

test('summary names the type only when a unit is shared', () => {
  const label = (id) => ({ booking: 'Booking', patient_contact: 'Patient contact', chasing: 'Chasing' })[id]
  const { parts, more } = summaryParts([
    t({ unit: 'patients', amount: 10, counted: 1, activity: 'patient_contact' }),
    t({ unit: 'patients', amount: 6, counted: 1 }),
    t({ unit: 'purchase orders', amount: 2, counted: 1, activity: 'chasing' }),
    t({ times: 1 }),
  ], label, 3)
  assert.deepEqual(parts, ['10 patients (Patient contact)', '6 patients (Booking)', '2 purchase orders'])
  assert.equal(more, 1)
})

test('month choices and filters', () => {
  const months = recentMonths(new Date(2027, 0, 15), 3)
  assert.deepEqual(months.map((m) => m.value), ['2027-01', '2026-12', '2026-11'])
  assert.match(months[1].label, /December 2026/)
  const f = emptyFilter()
  assert.equal(filtering(f), false)
  assert.equal(filtering({ ...f, archived: true }), false, 'showing archived is not a filter')
  assert.equal(filtering({ ...f, text: '  ' }), false)
  assert.equal(filtering({ ...f, ksf: 'g5' }), true)
})

const ms = (id, title = id) => ({ id, title, kind: 'amount', activity: null, unit: null, competency: null, month: null,
  day: '2026-11-04', entryId: 'e', entryText: 't', unlockedAt: '2026-11-04T09:00:00Z' })
test('only milestones new since the last look are announced', () => {
  const list = [ms('a'), ms('b')]
  assert.deepEqual(freshMilestones(null, list), [], 'the first look announces nothing')
  assert.deepEqual(freshMilestones(new Set(['a', 'b']), list), [])
  assert.deepEqual(freshMilestones(new Set(['a']), list).map((m) => m.id), ['b'])
  assert.equal(unlockText([]), null)
  assert.equal(unlockText([ms('x', '50 cancellation slots filled')]), 'Milestone reached: 50 cancellation slots filled')
  assert.equal(unlockText([ms('x', 'First time logged: Chasing'), ms('y'), ms('z')]), '3 milestones reached: First time logged: Chasing, and 2 more')
})

test('progress, gap filters and the Friday time', () => {
  assert.equal(progressPercent({ have: 38, need: 50 }), 76)
  assert.equal(progressPercent({ have: 60, need: 50 }), 100)
  assert.equal(progressPercent({ have: 3, need: 0 }), 0)
  assert.deepEqual(gapFilter({ competency: 'supporting', ksf: null }), { ...emptyFilter(), competency: 'supporting' })
  assert.deepEqual(gapFilter({ competency: null, ksf: 'core2' }), { ...emptyFilter(), ksf: 'core2' })
  assert.equal(fullTime('16:00'), '16:00:00')
  assert.equal(fullTime('09:30:15'), '09:30:15')
  assert.equal(fullTime(''), '16:00:00')
  assert.equal(fullTime('25:00'), '16:00:00')
})

const rd = (over) => ({ activity: 'other', competencies: [], ksf: [], negated: false, more: [], ...over })
test('work that did not happen is marked, not counted as evidence', async () => {
  const { doneClauses, onlyNotDone } = await import('./workLog.ts')
  const f = (over = {}) => ({ ...emptyFilter(), ...over })
  // "Couldn't book 3 patients but chased 2 POs"
  const mixed = { archived: false, reading: rd({ activity: 'booking', negated: true, competencies: ['service'],
    more: [rd({ activity: 'chasing', competencies: ['communication'] })] }) }
  assert.equal(doneClauses(mixed).length, 1)
  assert.equal(onlyNotDone(mixed, f({ activity: 'booking' })), true)
  assert.equal(onlyNotDone(mixed, f({ competency: 'service' })), true)
  assert.equal(onlyNotDone(mixed, f({ activity: 'chasing' })), false)
  assert.equal(onlyNotDone(mixed, f()), false, 'with no filter the chase is still evidence')
  const none = { archived: false, reading: rd({ activity: 'booking', negated: true }) }
  assert.equal(onlyNotDone(none, f()), true)
  assert.equal(doneClauses({ ...mixed, archived: true }).length, 0)
  assert.equal(onlyNotDone({ archived: false, reading: rd({ activity: 'booking' }) }, f({ activity: 'booking' })), false)
})

test('STAR helpers: where a finding is, where a sentence came from, and copy text', async () => {
  const { placeLabel, sourceLabel, storyText, lastYear } = await import('./workLog.ts')
  assert.equal(placeLabel('title'), 'Title')
  assert.equal(placeLabel('action.0'), 'Action, sentence 1')
  assert.equal(placeLabel('result.2'), 'Result, sentence 3')
  assert.equal(placeLabel('myBand'), 'My band')
  assert.equal(placeLabel('nextBand.ik1'), 'Note for IK1')
  const today = new Date(2026, 10, 4)
  const entries = new Map([['e1', { day: '2026-11-02' }]])
  const dl = dayLabel('2026-11-02')
  assert.equal(sourceLabel({ entryId: 'e1', from: 'entry' }, entries), `From your entry on ${dl}`)
  assert.equal(sourceLabel({ entryId: 'e1', from: 'record' }, entries), `From Sachiva's records, for the entry on ${dl}`)
  assert.equal(sourceLabel({ entryId: 'e1', from: 'you' }, entries), `Your words, for the entry on ${dl}`)
  assert.equal(sourceLabel({ entryId: null, from: 'you' }, entries), 'Your words')
  assert.equal(sourceLabel({ entryId: 'e1', from: 'ai' }, entries), `Reworded with AI help, from your entry on ${dl}`)
  assert.equal(sourceLabel({ entryId: 'gone', from: 'entry' }, entries), 'From your work log')
  const s = (text) => ({ text, entryId: 'e1', from: 'entry', we: false })
  assert.equal(
    storyText({ title: 'Slots', situation: [s('There were 16 slots.')], task: [], action: [s('I filled 14.'), s('I rang round.')], result: [s(' ')] }),
    'Slots\n\nSituation: There were 16 slots.\n\nTask: (not written yet)\n\nAction: I filled 14. I rang round.\n\nResult: (not written yet)',
  )
  assert.deepEqual(lastYear(today), { from: '2025-11-05', to: '2026-11-04' })
  assert.deepEqual(lastYear(new Date(2024, 1, 29)), { from: '2023-03-01', to: '2024-02-29' })
})
