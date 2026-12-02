import { test } from 'node:test'
import assert from 'node:assert/strict'
import { amount, dayLabel, doneText, emptyFilter, filtering, isoDay, parseAmount, recentMonths, summaryParts, sureness, tallyText, toggle } from './workLog.ts'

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
