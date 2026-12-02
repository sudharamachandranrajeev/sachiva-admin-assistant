// Screenshot harness: fakes the Rust side with demo.json (from export/examples/demo.rs).
// Synthetic data only. Hash options: view, edit, capture, report (performance,
// waiting; with view=reports), theme, platform, mode
// (ok, locked, first, setup), update (an update is waiting), kind (install kind),
// logsearch (words typed into the Work log search), offerheld (Add a suggestion
// the checker stops), nooffers (no "Add to log?" suggestions), logtab
// (achievements, talk, stories, appraisal), nogap (no gap suggestion), unlock
// (a milestone just reached), friday (the Friday reminder is on), story (open
// the first STAR story), storyheld (saving it meets a checker finding),
// bands (band settings filled in), ai (AI help on: claude or ollama),
// aipreview (the send preview for Polish this story), aipolish (the
// polished suggestion beside the story), aiask (questions on a log entry),
// aisent (Settings, What was sent, shown), shared (Work log Share: a folder
// chosen, kept up to date), synced (Settings Sync: signed in), syncjoin
// (Sync: waiting for the other device to approve), adddevice (with synced:
// Add a device opened; showing, or asked for Let this device in?), full
// (with synced: three devices, two replaced changes, a booking clash and a
// held record), outdated (with synced: the account asks for a newer
// Sachiva).
import { mockIPC } from '@tauri-apps/api/mocks'

// Add a device: a stand-in QR code (three finder squares), never a real link.
const fakeQr = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 29 29"><rect width="29" height="29" fill="#fff"/>' +
  [[4, 4], [18, 4], [4, 18]].map(([x, y]) => `<path d="M${x} ${y}h7v7h-7z M${x + 2} ${y + 2}h3v3h-3z" fill="#000" fill-rule="evenodd"/>`).join('') + '</svg>'
const addDevice = (step: object) => ({ link: 'sachiva://pair?s=https%3A%2F%2Fsync.example.org&p=demo00000000000&k=demo', qr: fakeQr, secondsLeft: 590, ...step })
import demo from './demo.json'

const p = new URLSearchParams(location.hash.slice(1))
if (p.get('theme')) localStorage.setItem('sachiva.theme', p.get('theme')!)
if (p.get('effects') === 'all') for (const effect of ['depth', 'shadow', 'glow']) localStorage.setItem(`sachiva.effect.${effect}`, 'on')
if (p.get('accent')) localStorage.setItem('sachiva.accent', p.get('accent')!)
if (p.get('motion')) localStorage.setItem('sachiva.motion', p.get('motion')!)
const mode = p.get('mode') ?? 'ok'
const clinicEntry = { id: '0192f0c4-0000-7000-8000-000000000011', listId: demo.waitlists[0].id,
  reference: 'REF-A17', target: '2026-11-05', appointmentType: 'Review', minutes: 30,
  days: [], earliest: null, latest: null, state: { state: 'waiting' }, revision: 1,
  createdAt: '2026-10-30T09:00:00Z', updatedAt: '2026-10-30T09:00:00Z' }
const clinicSlot = { id: '0192f0c4-0000-7000-8000-000000000012', listId: clinicEntry.listId,
  start: '2026-11-04T10:30:00Z', minutes: 30, appointmentType: 'Review', state: { state: 'open' },
  contacts: [], revision: 1, createdAt: '2026-10-30T09:00:00Z', updatedAt: '2026-10-30T09:00:00Z' }
const clinicSummary = { open: 1, filled: 0, lost: 0, refillPercent: null, meanFillMinutes: null }
const workJobs = [
  { ...demo.dashboard.items[0].task, id:'0192f0c4-0000-7000-8000-000000000021', title:'Clinic A morning session', kind:{type:'appointment'}, status:{state:'open'}, appointment:'2026-11-04T09:00:00Z', workflow:{type:'session',listId:clinicEntry.listId,minutes:180,cancelled:false} },
  { ...demo.dashboard.items[0].task, id:'0192f0c4-0000-7000-8000-000000000022', title:'Order sterile packs', kind:{type:'deadline'}, status:{state:'open'}, appointment:null, due:'2026-11-04T12:00:00Z', workflow:{type:'procurement',stage:'partial',supplier:'Supplier A',quoteRef:'Q-17',poRef:'PO-17',quantity:20,received:8,expected:'2026-11-05T10:00:00Z',invoiceRef:''} },
  { ...demo.dashboard.items[0].task, id:'0192f0c4-0000-7000-8000-000000000023', title:'Receive stock delivery', kind:{type:'appointment'}, status:{state:'open'}, appointment:'2026-11-05T09:00:00Z', workflow:{type:'delivery',windowEnd:'2026-11-05T12:00:00Z',receiver:'Stores role',confirmedAt:null} },
]
const reading = (over: object) => ({ activity: 'other', verb: null, object: null, quantity: null, quantityTo: null,
  ofTotal: null, all: false, unit: null, negated: false, outcome: null, polarity: 'neutral', scope: null, scopeLevel: null,
  time: null, day: null, competencies: [], ksf: [], confidence: 90, key: '', learned: false, more: [], ...over })
const logEntry = (n: number, day: string, text: string, over: object, more: object = {}) => ({ id: `0192f0c4-0000-7000-8000-0000000000${30 + n}`,
  day, text, reading: reading(over), userFixed: [], archived: false, createdAt: `${day}T16:00:00Z`, updatedAt: `${day}T16:00:00Z`, revision: 1, ...more })
const workLog = [
  logEntry(1, '2026-11-04', 'Filled 14 of 16 ENT cancellation slots, so no RTT breaches', { activity: 'cancellation_slots', verb: 'fill',
    quantity: 14, ofTotal: 16, unit: 'cancellation slots', outcome: 'so no RTT breaches', polarity: 'positive',
    competencies: ['prioritising', 'service', 'pressure'], ksf: ['core4', 'g5'], confidence: 95 }),
  logEntry(2, '2026-11-04', 'Booked 6 patients and chased 2 POs for Site B', { activity: 'booking', verb: 'book', quantity: 6, unit: 'patients',
    competencies: ['prioritising', 'service'], ksf: ['core1', 'ik1', 'g5'],
    more: [reading({ activity: 'chasing', verb: 'chase', quantity: 2, unit: 'purchase orders' })] }),
  logEntry(3, '2026-11-03', "Couldn't book the interpreter for Friday", { activity: 'booking', verb: 'book', negated: true, polarity: 'negative',
    unit: 'interpreters', competencies: ['prioritising', 'service', 'values'], ksf: ['core1', 'ik1', 'g5'], confidence: 85 }),
  logEntry(4, '2026-11-02', 'Sorted 4 post bags', { activity: 'procurement', verb: 'sort', quantity: 4, unit: 'bags', learned: true,
    competencies: ['accuracy', 'systems'], ksf: ['g3'] }, { userFixed: ['activity', 'unit'] }),
  logEntry(5, '2026-10-30', 'Validated 40 RTT pathways on the ortho waiting list', { activity: 'waiting_list', verb: 'validate', quantity: 40,
    unit: 'pathways', competencies: ['accuracy', 'systems'], ksf: ['core5', 'ik1', 'ik2'] }),
  logEntry(6, '2026-10-29', 'Filled 6 cancelled slots in “ENT Clinic A”', { activity: 'cancellation_slots', verb: 'fill', quantity: 6,
    unit: 'cancellation slots', competencies: ['prioritising', 'pressure', 'service'], ksf: ['core4', 'g5'] },
    { userFixed: ['day'], source: { kind: 'clinicSlots', id: 'slots:demo:2026-10-29', items: [] } }),
  logEntry(7, '2026-10-28', 'Trained 2 new starters on the booking system', { activity: 'supporting_colleagues', verb: 'train', quantity: 2,
    unit: 'colleagues', competencies: ['supporting', 'teamwork'], ksf: ['core2', 'g6'] }),
  logEntry(8, '2026-10-20', 'Typed 20 clinic letters', { activity: 'correspondence', verb: 'type', quantity: 20, unit: 'letters',
    competencies: ['accuracy'], ksf: ['ik1'] }, { archived: true }),
]
// The Work log page's weeks, totals and suggestions, worked out here the way
// core does it, so filters and search behave in screenshots.
const weekOf = (day: string) => {
  const d = new Date(`${day}T12:00:00Z`)
  const monday = new Date(d)
  monday.setUTCDate(d.getUTCDate() - ((d.getUTCDay() + 6) % 7))
  const thursday = new Date(monday)
  thursday.setUTCDate(monday.getUTCDate() + 3)
  const jan1 = Date.UTC(thursday.getUTCFullYear(), 0, 1)
  const week = Math.floor((thursday.getTime() - jan1) / 86_400_000 / 7) + 1
  return { start: monday.toISOString().slice(0, 10), week, year: thursday.getUTCFullYear(), monday }
}
const clauses = (e: any) => (e.archived ? [] : [e.reading, ...e.reading.more].filter((r: any) => !r.negated))
const tally = (entries: any[]) => {
  const by = new Map<string, any>()
  for (const e of entries) for (const r of clauses(e)) {
    const key = `${r.activity}|${r.unit ?? ''}`
    const t = by.get(key) ?? { activity: r.activity, unit: r.unit, amount: 0, counted: 0, times: 0 }
    if (r.quantity != null && r.unit !== '%') { t.amount += r.quantity; t.counted++ } else t.times++
    by.set(key, t)
  }
  return [...by.values()].sort((a, b) => b.amount - a.amount || b.times - a.times)
}
const short = (d: Date) => d.toLocaleDateString('en-GB', { day: 'numeric', month: 'short', timeZone: 'UTC' })
const timeline = (f: any) => {
  const words = (f.text ?? '').toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean)
  const all = (e: any) => [e.reading, ...e.reading.more]
  const keep = workLog.filter((e: any) => (f.archived || !e.archived)
    && words.every((w: string) => e.text.toLowerCase().includes(w))
    && (!f.activity || all(e).some((r: any) => r.activity === f.activity))
    && (!f.competency || all(e).some((r: any) => r.competencies.includes(f.competency)))
    && (!f.ksf || all(e).some((r: any) => r.ksf.includes(f.ksf)))
    && (!f.month || e.day.startsWith(f.month)))
  const weeks = new Map<string, any>()
  for (const e of keep) {
    const w = weekOf(e.day)
    const end = new Date(w.monday)
    end.setUTCDate(end.getUTCDate() + 6)
    const g = weeks.get(w.start) ?? { year: w.year, week: w.week, start: w.start, end: end.toISOString().slice(0, 10),
      label: `Week ${w.week}, ${w.year}`, dates: `${short(w.monday)} to ${short(end)} ${end.getUTCFullYear()}`, entries: [] }
    g.entries.push(e)
    weeks.set(w.start, g)
  }
  return [...weeks.values()].sort((a, b) => b.start.localeCompare(a.start)).map((w) => ({ ...w, tallies: tally(w.entries) }))
}
const logTotals = [
  { period: 'week', start: '2026-11-02', end: '2026-11-08', label: 'w/c 2 Nov 2026', entries: 3, tallies: tally(workLog.slice(0, 4)) },
  { period: 'month', start: '2026-11-01', end: '2026-11-30', label: 'Nov 2026', entries: 3, tallies: tally(workLog.slice(0, 4)) },
  { period: 'year', start: '2026-01-01', end: '2026-12-31', label: '2026', entries: 6, tallies: tally(workLog) },
]
let logOffers = p.get('nooffers') ? [] : [
  { id: 'task:0192f0c4-0000-7000-8000-000000000041', kind: 'task', day: '2026-11-04', at: '2026-11-04T15:00:00Z',
    text: 'Chase POs for dressings', items: ['task:0192f0c4-0000-7000-8000-000000000041'],
    reading: reading({ activity: 'chasing', verb: 'chase', unit: 'purchase orders' }) },
  { id: `slots:${demo.waitlists[0].id}:2026-11-04`, kind: 'clinicSlots', day: '2026-11-04', at: '2026-11-04T11:00:00Z',
    text: 'Filled 2 cancelled slots in “ENT Clinic A”', items: ['slot:a', 'slot:b'],
    reading: reading({ activity: 'cancellation_slots', verb: 'fill', quantity: 2, unit: 'cancellation slots' }) },
  { id: 'focus:t9:2026-11-03', kind: 'focus', day: '2026-11-03', at: '2026-11-03T14:20:00Z',
    text: 'Spent 1 hour 20 minutes focused on “Validate the ortho list”', items: ['focus:f1'],
    reading: reading({ activity: 'waiting_list', verb: 'spend', unit: 'waiting lists' }) },
  { id: 'task:0192f0c4-0000-7000-8000-000000000042', kind: 'task', day: '2026-11-03', at: '2026-11-03T10:00:00Z',
    text: 'Rebooked Mrs Smith into the 2pm slot', items: ['task:0192f0c4-0000-7000-8000-000000000042'],
    reading: reading({ activity: 'booking', verb: 'rebook', unit: 'slots' }) },
  { id: 'task:0192f0c4-0000-7000-8000-000000000022', kind: 'procurement', day: '2026-11-02', at: '2026-11-02T12:00:00Z',
    text: 'Received all 20 items on order: Sterile packs', items: ['task:0192f0c4-0000-7000-8000-000000000022'],
    reading: reading({ activity: 'procurement', verb: 'receive', quantity: 20, unit: 'items' }) },
]
const milestone = (id: string, kind: string, title: string, e: any, unlockedAt: string, over: object = {}) => ({ id, kind, title,
  activity: null, unit: null, competency: null, month: null, day: e.day, entryId: e.id, entryText: e.text, unlockedAt, ...over })
const logMilestones = [
  milestone('amount:cancellation_slots:cancellation slots:10', 'amount', '10 cancellation slots filled', workLog[0], '2026-11-04T16:00:00Z',
    { activity: 'cancellation_slots', unit: 'cancellation slots' }),
  milestone('best:cancellation_slots:cancellation slots:2026-11', 'bestMonth', 'Your best month for cancellation slots: November 2026', workLog[0],
    '2026-11-04T16:00:00Z', { activity: 'cancellation_slots', unit: 'cancellation slots', month: '2026-11' }),
  milestone('first:activity:chasing', 'firstActivity', 'First time logged: Chasing', workLog[1], '2026-11-04T15:00:00Z', { activity: 'chasing' }),
  milestone('amount:waiting_list:pathways:10', 'amount', '10 pathways logged', workLog[4], '2026-10-30T16:00:00Z',
    { activity: 'waiting_list', unit: 'pathways' }),
  milestone('first:competency:supporting', 'firstCompetency', 'First evidence of Supporting others', workLog[6], '2026-10-28T16:00:00Z',
    { competency: 'supporting' }),
]
let logAchievements: any = {
  unlocked: logMilestones,
  nextUp: [
    { id: 'amount:waiting_list:pathways:50', text: '40 of 50 pathways logged', have: 40, need: 50 },
    { id: 'all:competencies', text: '9 of 12 skills have evidence', have: 9, need: 12 },
    { id: 'amount:cancellation_slots:cancellation slots:50', text: '20 of 50 cancellation slots filled', have: 20, need: 50 },
  ],
  gap: p.get('nogap') ? null : { id: 'competency:supporting', competency: 'supporting', ksf: null, since: '2026-08-03',
    text: "You haven't logged anything about training or supporting colleagues since August. Done any lately?" },
}
let fridayPrompt = { on: Boolean(p.get('friday')), at: '16:00:00' }
let onDevice = 'whenUsing'
// ?recent=1 shows the "Reminders in the last hour" card (synthetic jobs).
let recentReminders: { taskId: string; at: string; kind: string; urgent: boolean; title: string; body: string }[] = p.get('recent')
  ? [
      { taskId: 'demo-1', at: new Date(Date.now() - 5 * 60_000).toISOString(), kind: 'due', urgent: true, title: 'Due now: Chase PO-0419', body: '' },
      { taskId: 'demo-2', at: new Date(Date.now() - 40 * 60_000).toISOString(), kind: 'overdue', urgent: false, title: 'Overdue: Order gloves', body: '' },
    ]
  : []
const logCatalogue = {
  activities: [['booking', 'Booking'], ['cancellation_slots', 'Cancelled slots'], ['waiting_list', 'Waiting list and RTT'], ['chasing', 'Chasing'],
    ['procurement', 'Orders and stock'], ['reporting', 'Reports and data'], ['patient_contact', 'Patient contact'],
    ['information_governance', 'Information governance'], ['improvement', 'Improving how we work'], ['supporting_colleagues', 'Supporting colleagues'],
    ['own_learning', 'My learning'], ['complaints', 'Complaints and concerns'], ['meetings', 'Meetings and diaries'], ['health_safety', 'Health and safety'],
    ['correspondence', 'Letters and records'], ['other', 'Not sure yet']].map(([id, label]) => ({ id, label })),
  competencies: [['prioritising', 'Prioritising'], ['accuracy', 'Accuracy'], ['communication', 'Communication'], ['teamwork', 'Teamwork'],
    ['problem_solving', 'Problem solving'], ['improvement', 'Improving things'], ['service', 'Service to patients'], ['confidentiality', 'Confidentiality'],
    ['systems', 'Systems'], ['supporting', 'Supporting others'], ['pressure', 'Working under pressure'], ['values', 'Values']].map(([id, label]) => ({ id, label })),
  ksf: [['core1', 'Core 1 Communication'], ['core4', 'Core 4 Service improvement'], ['ik1', 'IK1 Information processing'],
    ['g3', 'G3 Procurement and commissioning'], ['g5', 'G5 Services and project management']].map(([id, label]) => ({ id, label })),
}
// "Talk about this", STAR stories, the monthly roll-up and the evidence pack.
const ev = (e: any, why: string[]) => ({ entry: e, outcome: why.includes('Has an outcome'), number: why.includes('Has a number'),
  scope: null, why })
const evidence = [ev(workLog[0], ['Has an outcome', 'Has a number']), ev(workLog[5], ['Has a number']), ev(workLog[1], ['Has a number'])]
const sentence = (text: string, e: any, from = 'entry', we = false) => ({ text, entryId: e?.id ?? null, from, we })
let stories: any[] = [
  { id: '0192f0c4-0000-7000-8000-000000000051', title: 'Filling ENT cancellation slots', entryIds: [workLog[5].id, workLog[0].id],
    situation: [sentence('This was on the ENT Clinic A waiting list, which had RTT targets.', workLog[0], 'record')],
    task: [],
    action: [sentence('We filled 6 cancellation slots.', workLog[5], 'entry', true), sentence('I filled 14 of 16 cancellation slots.', workLog[0])],
    result: [sentence('So no RTT breaches.', workLog[0])],
    competencies: ['prioritising', 'pressure', 'service'], ksf: ['core4', 'g5'], confirmed: false,
    questions: [
      { id: 'missing:task', part: 'task', entryId: null, text: 'What were you asked to do, or what needed to happen?' },
      { id: `we:${workLog[5].id}`, part: 'action', entryId: workLog[5].id, text: 'What did you do yourself?' },
    ],
    createdAt: '2026-11-05T10:00:00Z', updatedAt: '2026-11-05T10:00:00Z', revision: 1 },
  { id: '0192f0c4-0000-7000-8000-000000000052', title: 'Training new starters', entryIds: [workLog[6].id],
    situation: [sentence('Two new starters joined the booking team.', null, 'you')],
    task: [sentence('I was asked to show them the booking system.', null, 'you')],
    action: [sentence('I trained 2 new starters on the booking system.', workLog[6])],
    result: [sentence('Both now book clinics on their own.', null, 'you')],
    competencies: ['supporting', 'teamwork'], ksf: ['core2', 'g6'], confirmed: true, questions: [],
    createdAt: '2026-10-29T10:00:00Z', updatedAt: '2026-10-30T10:00:00Z', revision: 3 },
]
// AI help: off unless the hash says otherwise, and never on Android.
const aiOn = p.get('ai')
let aiSettings = { enabled: Boolean(aiOn), provider: aiOn === 'ollama' ? 'ollama' : 'claudeCode', ollamaModel: 'llama3.2:3b',
  ollamaHost: '127.0.0.1:11434', timeoutSecs: 90 }
const aiPolish = () => {
  const s = structuredClone(stories[0])
  s.action = [sentence('We filled 6 cancellation slots between us.', workLog[5], 'ai', true), sentence('I filled 14 of the 16 cancellation slots.', workLog[0], 'ai')]
  s.result = [sentence('As a result, there were no RTT breaches.', workLog[0], 'ai')]
  return { story: s, parts: ['action', 'result'],
    dropped: [{ text: 'This saved patients 30 hours of waiting.', why: 'It has a number that is not in your log (30).' }] }
}
const aiPreview = (r: any) => ({
  token: 'synthetic', action: r.kind, title: r.kind === 'polishStory' ? 'Polish this story' : 'Ask me about this',
  provider: aiSettings.provider === 'ollama' ? 'Local Ollama' : 'My Claude Code (claude -p)',
  model: aiSettings.provider === 'ollama' ? aiSettings.ollamaModel : 'your Claude Code default',
  system: 'You tidy the wording of a STAR interview story written by an NHS admin worker. Keep every fact exactly…',
  message: r.kind === 'polishStory'
    ? 'Story title: Filling ENT cancellation slots\n\nSentences, one per line, as part | entry | text:\nsituation | e1 | This was on the ENT Clinic A waiting list, which had RTT targets.\naction | e2 | We filled 6 cancellation slots.\naction | e1 | I filled 14 of 16 cancellation slots.\nresult | e1 | So no RTT breaches.'
    : `Work-log entry:\n${workLog.find((e: any) => e.id === r.entryId)?.text ?? ''}`,
  format: '{"type":"object","properties":{"sentences":…}}' })
const topicList = {
  competencies: logCatalogue.competencies.map((c) => ({ id: `competency:${c.id}`, label: c.label,
    entries: workLog.filter((e) => !e.archived && !e.reading.negated && e.reading.competencies.includes(c.id)).length })),
  ksf: logCatalogue.ksf.map((k) => ({ id: `ksf:${k.id}`, label: k.label,
    entries: workLog.filter((e) => !e.archived && !e.reading.negated && e.reading.ksf.includes(k.id)).length })).filter((k) => k.entries),
}
const talkAbout = (id: string) => {
  const [kind, key] = id.split(':')
  const label = [...topicList.competencies, ...topicList.ksf].find((t) => t.id === id)?.label ?? key
  const has = (e: any) => !e.archived && !e.reading.negated && (kind === 'ksf' ? e.reading.ksf : e.reading.competencies).includes(key)
  const evs = evidence.filter((x) => has(x.entry))
  return { id, label, evidence: evs,
    totals: evs.some((x) => x.entry.reading.activity === 'cancellation_slots') ? ['Filled 20 cancellation slots in 2026', 'Booked 6 patients in 2026'] : [],
    milestones: logMilestones.filter((m) => evs.some((x) => x.entry.id === m.entryId) || m.competency === key),
    stories: stories.filter((s) => (kind === 'ksf' ? s.ksf : s.competencies).includes(key)) }
}
const logMonths = [
  { key: '2026-11', label: 'November 2026', entries: 3, tallies: tally(workLog.slice(0, 4)), milestones: logMilestones.slice(0, 3),
    competencies: [{ id: 'competency:prioritising', label: 'Prioritising', entries: 2 }, { id: 'competency:service', label: 'Service to patients', entries: 2 },
      { id: 'competency:accuracy', label: 'Accuracy', entries: 1 }],
    ksf: [{ id: 'ksf:core4', label: 'Core 4 Service improvement', entries: 1 }, { id: 'ksf:g5', label: 'G5 Services and project management', entries: 2 }],
    top: [evidence[0], evidence[2], ev(workLog[3], ['Has a number'])] },
  { key: '2026-10', label: 'October 2026', entries: 3, tallies: tally(workLog.slice(4, 7)), milestones: logMilestones.slice(3),
    competencies: [{ id: 'competency:accuracy', label: 'Accuracy', entries: 1 }, { id: 'competency:supporting', label: 'Supporting others', entries: 1 }],
    ksf: [{ id: 'ksf:ik1', label: 'IK1 Information processing', entries: 1 }],
    top: [ev(workLog[4], ['Has a number']), evidence[1], ev(workLog[6], ['Has a number'])] },
]
const shared = Boolean(p.get('shared'))
let shareStatus: any = { folder: shared ? '/home/user/Documents/Career' : null, fileName: 'sachiva-work-log.json',
  keepUpToDate: shared, lastWritten: shared ? '2026-11-04T16:05:00Z' : null, lastError: null,
  canUseFolder: (p.get('platform') ?? 'linux') !== 'android' }
const signedOut = { signedIn: false, server: null, email: null, needsRecovery: false, joinCode: null, lastSync: null, lastError: null,
  problem: null, pending: 0, held: 0, outdated: null, replaced: 0, clashes: 0, needsChoice: false, deviceName: 'Ward laptop' }
const full = !!p.get('full')
let syncStatus: any = p.get('synced')
  ? { ...signedOut, signedIn: true, server: 'https://sync.example.org', email: 'you@example.org', lastSync: new Date(Date.now() - 2 * 60_000).toISOString(),
      ...(full ? { replaced: 2, clashes: 1, held: 1 } : {}), ...(p.get('outdated') ? { outdated: '0.7.0', pending: 3 } : {}) }
  : p.get('syncjoin') ? { ...signedOut, joinCode: '482 913' } : signedOut
// Full sync (synthetic devices, references and jobs).
const ago = (min: number) => new Date(Date.now() - min * 60_000).toISOString()
const syncDevices = { reached: true, error: null, others: full ? 1 : 0, devices: [
  { id: 'a1b2c3d4', name: 'Ward laptop', kind: 'Linux computer', lastSeen: ago(2), this: true },
  ...(full ? [{ id: 'e5f6a7b8', name: 'Pixel 8', kind: 'Android phone', lastSeen: ago(14), this: false },
    { id: '9c0d1e2f', name: 'Office desk', kind: 'Windows computer', lastSeen: ago(60 * 26), this: false }] : []) ] }
let replacedList: any[] = full ? [
  { table: 'sachiva_task', id: 'demo-1', stamp: 's1', kind: 'Job', title: 'Chase PO-0419', here: true, device: 'this device', at: ago(9), deleted: false, canRestore: true },
  { table: 'sachiva_clinic_entry', id: 'demo-2', stamp: 's2', kind: 'Waiting reference', title: 'REF-B18', here: false, device: 'Pixel 8', at: ago(31), deleted: true, canRestore: true },
] : []
let clashList: any[] = full ? [{ id: 'clash-1', kind: 'sharedSlot', title: 'Booking clash: check before calling anyone',
  slots: ['Clinic A · Mon 30 Nov, 11:00'],
  bookings: ['REF-A17 in Clinic A · Mon 30 Nov, 11:00, booked on this device', 'REF-B18 in Clinic A · Mon 30 Nov, 11:00, booked on Pixel 8'],
  options: [{ label: 'Keep REF-A17, return REF-B18 to waiting', keep: { slotId: 'slot-1', entryId: 'ref-a17' } },
    { label: 'Keep REF-B18, return REF-A17 to waiting', keep: { slotId: 'slot-1', entryId: 'ref-b18' } }] }] : []
let bands: any = p.get('bands') ? { myBand: 'Band 3', aimingFor: 'Band 4', nextBand: { core4: 'Leads a small change to how the clinic list is run.' } }
  : { myBand: '', aimingFor: '', nextBand: {} }
const packOf = (from: string, to: string) => {
  const group = (id: string) => {
    const t = talkAbout(id)
    const key = id.split(':')[1]
    return { id: t.id, label: t.label, evidence: t.evidence, totals: t.totals, stories: t.stories, milestones: t.milestones,
      expects: id.startsWith('ksf:') ? bands.nextBand[key] ?? null : null }
  }
  return { from, to, myBand: bands.myBand, aimingFor: bands.aimingFor, entries: 6,
    ksf: topicList.ksf.map((k) => group(k.id)).filter((g) => g.evidence.length),
    competencies: topicList.competencies.filter((c) => c.entries).map((c) => group(c.id)).filter((g) => g.evidence.length) }
}

mockIPC((cmd, args: any) => {
  switch (cmd) {
    case 'work_data': return { tasks:workJobs, lists:demo.waitlists, templates:[{id:'0192f0c4-0000-7000-8000-000000000024',name:'Clinic setup',task:workJobs[0],archived:false,revision:1}] }
    case 'clinic_data': return { lists: demo.waitlists, entries: [clinicEntry], slots: [clinicSlot], summary: clinicSummary }
    case 'clinic_summary': return clinicSummary
    case 'clinic_candidates': return [{ entry: clinicEntry, why: 'Target 2026-11-05; same site, clinic and provider; length, type and preferred times fit.' }]
    case 'status':
      return { unlocked: mode !== 'locked', problem: mode === 'locked' ? 'The stored database key cannot be read.' : null,
        recoveryPending: mode === 'first', keyStorage: 'keyring', platform: p.get('platform') ?? 'linux',
        notice: null, setupDone: mode !== 'setup' }
    case 'recovery_key': return '3f9a-0c21-7be4-91d0-55aa-e2c7-0f13-8b6d-c4e9-27f0-a1b3-6d58-9e02-f7c4-3a16-b8d5'
    case 'get_dashboard': return demo.dashboard
    case 'import_calendar': return { imported: args.drafts.length, duplicates: 0 }
    case 'focus_sessions': return []
    case 'work_log': return workLog
    case 'work_log_catalogue': return logCatalogue
    case 'log_done': return { entry: workLog[0], findings: [] }
    case 'work_log_totals': return logTotals
    case 'work_log_timeline': return timeline(args.filter)
    case 'work_log_offers': return logOffers
    case 'add_work_log_offer': {
      const o = logOffers.find((x: any) => x.id === args.id)
      if (o?.text.includes('Mrs') && args.choice === 'check')
        return { entry: null, findings: [{ kind: 'name', start: 9, end: 18, text: 'Mrs Smith', message: 'This looks like a name.' }] }
      logOffers = logOffers.filter((x: any) => x.id !== args.id)
      return { entry: workLog[0], findings: [] }
    }
    case 'dismiss_work_log_offer': logOffers = logOffers.filter((x: any) => x.id !== args.id); return null
    case 'work_log_achievements': return logAchievements
    case 'snooze_work_log_gap': logAchievements = { ...logAchievements, gap: null }; return null
    case 'work_log_topics': return topicList
    case 'work_log_talk': return talkAbout(args.topic)
    case 'work_log_stories': return stories
    case 'draft_work_log_story': return { value: stories[0], findings: [] }
    case 'save_work_log_story':
      if (p.get('storyheld') && args.choice === 'check')
        return { value: null, findings: [{ at: 'result.1', kind: 'name', start: 0, end: 9, text: 'Mrs Smith', message: 'This looks like a name.' }] }
      stories = stories.map((s) => (s.id === args.story.id ? { ...args.story, revision: s.revision + 1 } : s))
      return { value: stories.find((s) => s.id === args.story.id), findings: [] }
    case 'answer_work_log_story': return { value: stories.find((s) => s.id === args.id), findings: [] }
    case 'delete_work_log_story': stories = stories.filter((s) => s.id !== args.id); return null
    case 'work_log_months': return logMonths
    case 'get_work_log_bands': return bands
    case 'set_work_log_bands': bands = args.bands; return { value: bands, findings: [] }
    case 'work_log_pack': return packOf(args.from, args.to)
    case 'export_appraisal_pack': return { saved: true, masked: 2 }
    case 'get_friday_prompt': return fridayPrompt
    case 'set_friday_prompt': fridayPrompt = args.prompt; return null
    case 'friday_opens_log': return false
    case 'priority_levels': return { revision: 0, levels: [{id:'low',label:'Low'},{id:'normal',label:'Normal'},{id:'high',label:'High'},{id:'veryHigh',label:'Very high'},{id:'extremelyHigh',label:'Extremely high'}] }
    case 'suggest_priority': return null
    case 'set_importance': return null
    case 'done_tasks': return demo.done
    case 'trash': return []
    case 'get_settings': return demo.settings
    case 'reminder_device': return { rule: onDevice, default: 'whenUsing', onlyDevice: false }
    case 'set_reminder_device': onDevice = args.rule; return null
    case 'recent_reminders': return recentReminders
    case 'dismiss_reminder': recentReminders = recentReminders.filter((r) => !(r.taskId === args.taskId && r.at === args.at)); return null
    case 'backups': return { folder: '/home/user/.local/share/dev.sachiva.sachiva/backups', files: [
      { name: 'sachiva-2026-10-29.db', kind: 'daily', bytes: 98304 },
      { name: 'pre-update-2026-10-28-171502-0.1.0.db', kind: 'preUpdate', bytes: 94208 },
      { name: 'sachiva-2026-10-28.db', kind: 'daily', bytes: 94208 },
    ] }
    case 'update_status': return { kind: p.get('kind') ?? 'appImage', canInstall: !['portable', 'other'].includes(p.get('kind') ?? ''),
      current: '0.1.0', previous: null, mode: 'ask' }
    case 'check_update': return p.get('update') ? { version: '0.1.1', notes: 'Fixes a reminder that came twice.\nFaster start.',
      date: null, canInstall: !['portable', 'other'].includes(p.get('kind') ?? '') } : null
    case 'rollback_plan': return null
    case 'autostart': return true
    case 'alarm_access': return { exact: false, batteryUnrestricted: false }
    case 'check_text': {
      const out = []
      for (const m of String(args.text).matchAll(/\b\d{3} \d{3} \d{4}\b/g))
        out.push({ kind: 'healthNumber', start: m.index, end: m.index! + m[0].length, text: m[0], message: 'This looks like an NHS or H&C number. Use your reference code instead.' })
      return out
    }
    case 'counters': return demo.counters
    case 'recent_counts': return []
    case 'waitlists': return demo.waitlists
    case 'get_figures': return { ...demo.figures, listId: args.listId }
    case 'preview_report': return args.req.kind === 'waitingList' ? demo.waiting : demo.performance
    case 'new_task': return { ...demo.dashboard.items[0].task, id: crypto.randomUUID(), title: args.title }
    case 'plugin:app|version': return '0.1.0'
    case 'get_ai_help': return { available: (p.get('platform') ?? 'linux') !== 'android', settings: aiSettings }
    case 'set_ai_help': aiSettings = args.settings; return aiSettings
    case 'ai_check': return {
      claude: { ready: true, message: 'Claude Code 2.1.0 is ready. Sachiva runs it as you, with your own sign-in, and stores no key.', models: [] },
      ollama: { ready: true, message: 'Ollama is running with llama3.2:3b.', models: ['gemma3:1b', 'llama3.2:3b'] } }
    case 'ai_prepare': return aiPreview(args.request)
    case 'ai_send':
      return p.get('aiask')
        ? { kind: 'questions', entryId: workLog[0].id, storyId: null, questions: [
          { text: 'How many patients were offered a slot but could not come?', part: null },
          { text: 'Who asked you to fill the slots, or did you spot them yourself?', part: null },
          { text: 'What would have happened if the slots had stayed empty?', part: null }] }
        : { kind: 'polish', storyId: stories[0].id, revision: stories[0].revision, suggestion: aiPolish() }
    case 'ai_stop': case 'ai_cancel': case 'clear_ai_sent_log': return null
    case 'ai_sent_log': return [
      { at: '2026-11-05T10:12:00Z', action: 'polishStory', provider: 'claudeCode', model: 'your Claude Code default',
        message: 'Story title: Filling ENT cancellation slots\n\nSentences, one per line, as part | entry | text:\naction | e1 | I filled 14 of 16 cancellation slots for [name].' },
      { at: '2026-11-04T16:40:00Z', action: 'askEntry', provider: 'ollama', model: 'llama3.2:3b', message: 'Work-log entry:\nRang [name] on [phone] to rebook' }]
    case 'accept_work_log_polish': return { value: { ...stories[0], [args.part]: args.sentences, revision: stories[0].revision + 1 }, findings: [] }
    case 'share_status': return shareStatus
    case 'share_pick_folder': shareStatus = { ...shareStatus, folder: '/home/user/Documents/Career', lastWritten: '2026-11-04T16:05:00Z' }; return shareStatus
    case 'share_write_now': shareStatus = { ...shareStatus, lastWritten: '2026-11-04T16:06:00Z' }; return shareStatus
    case 'share_keep_up_to_date': shareStatus = { ...shareStatus, keepUpToDate: args.on }; return shareStatus
    case 'share_save_copy': return true
    case 'sync_status': case 'sync_join_check': return syncStatus
    case 'sync_sign_in': syncStatus = { ...syncStatus, signedIn: true, server: args.server, email: args.email, lastSync: '2026-11-04T16:05:00Z' }; return syncStatus
    case 'sync_recovery': syncStatus = { ...syncStatus, signedIn: true, needsRecovery: false }; return syncStatus
    case 'sync_link': syncStatus = { ...syncStatus, joinCode: '482 913' }; return { kind: 'pair', server: null, view: syncStatus }
    case 'sync_cancel_join': syncStatus = { ...syncStatus, joinCode: null }; return null
    case 'sync_now': syncStatus = { ...syncStatus, lastSync: '2026-11-04T16:07:00Z' }; return syncStatus
    case 'sync_sign_out': syncStatus = signedOut; return syncStatus
    case 'sync_add_device': return addDevice(p.get('adddevice') === 'asked' ? { step: 'asked', name: '“Pixel 8” (Android)', code: '482 913' } : { step: 'showing' })
    case 'sync_add_device_check': return addDevice(p.get('adddevice') === 'asked' ? { step: 'asked', name: '“Pixel 8” (Android)', code: '482 913' } : { step: 'showing' })
    case 'sync_add_device_answer': return addDevice(args.allow ? { step: 'finishing', name: '“Pixel 8” (Android)' } : { step: 'ended', message: 'Denied. Nothing was sent to that device.' })
    case 'sync_add_device_close': return null
    case 'sync_opened_link': return { link: null, error: null }
    case 'sync_devices': return syncDevices
    case 'this_device': return 'a1b2c3d4'
    case 'sync_replaced': return replacedList
    case 'sync_restore_replaced': case 'sync_dismiss_replaced': replacedList = replacedList.filter((r) => r.stamp !== args.stamp); return null
    case 'clinic_clashes': return clashList
    case 'resolve_clinic_clash': clashList = []; return null
    case 'plugin:event|listen': return 1
    default: return null
  }
})

await import('../src/main.ts')
const { app } = await import('../src/lib/state.svelte.ts')
await new Promise((r) => setTimeout(r, 300))
if (p.get('view')) app.view = p.get('view') as any
if (p.get('logtab')) app.logTab = p.get('logtab') as any
if (p.get('adddevice')) {
  await new Promise((r) => setTimeout(r, 400))
  ;[...document.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent?.trim() === 'Add a device')?.click()
}
if (p.get('story')) app.openStory = stories[0].id
if (p.get('storyheld')) {
  await new Promise((r) => setTimeout(r, 300))
  const area = document.querySelector<HTMLTextAreaElement>('.part textarea')
  if (area) { area.value += ' Mrs Smith said thank you.'; area.dispatchEvent(new Event('input', { bubbles: true })) }
  await new Promise((r) => setTimeout(r, 100))
  ;[...document.querySelectorAll<HTMLButtonElement>('.actions button')].find((b) => b.textContent?.trim() === 'Save')?.click()
}
if (p.get('aipreview') || p.get('aipolish') || p.get('aiask')) {
  await new Promise((r) => setTimeout(r, 400))
  const label = p.get('aiask') ? 'Ask me about this' : 'Polish this story'
  ;[...document.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent?.trim() === label)?.click()
  if (!p.get('aipreview')) {
    await new Promise((r) => setTimeout(r, 300))
    ;[...document.querySelectorAll<HTMLButtonElement>('dialog button')].find((b) => b.textContent?.trim() === 'Send')?.click()
  }
}
if (p.get('aisent')) {
  await new Promise((r) => setTimeout(r, 400))
  ;[...document.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent?.trim() === 'Show what was sent')?.click()
}
if (p.get('unlock')) app.unlocked = 'Milestone reached: 10 cancellation slots filled'
if (p.get('work')) {app.view='lists';app.clinicTab='work'}
if (p.get('workedit')) app.editing={task:structuredClone(workJobs.find(t=>t.workflow.type===p.get('workedit'))!) as any,isNew:false}
if (p.get('clinic')) {
  app.clinicTab = 'refill'
  await new Promise((r) => setTimeout(r, 300))
  document.querySelector<HTMLButtonElement>('button.slot')?.click()
}
if (p.get('edit')) {
  const t = structuredClone(demo.dashboard.items[0].task)
  t.notes = 'Offer to next on list. Was 943 476 5919 on the old sheet.'
  app.editing = { task: t as any, isNew: false }
}
if (p.get('capture')) app.capturing = true
if (p.get('logsearch')) {
  await new Promise((r) => setTimeout(r, 200))
  const input = document.querySelector<HTMLInputElement>('input[type="search"]')
  if (input) { input.value = p.get('logsearch')!; input.dispatchEvent(new Event('input', { bubbles: true })) }
  await new Promise((r) => setTimeout(r, 400))
}
if (p.get('offerheld')) {
  await new Promise((r) => setTimeout(r, 200))
  const li = [...document.querySelectorAll('.offers li')].find((x) => x.textContent?.includes('Mrs'))
  li?.querySelector<HTMLButtonElement>('button.p')?.click()
}
if (p.get('priorities')) app.managingPriorities = true
if (p.get('calendar')) {
  app.importingCalendar = true
  await new Promise((r) => setTimeout(r, 150))
  const input = document.querySelector<HTMLInputElement>('input[type="file"]')
  if (input) {
    const sample = ['BEGIN:VCALENDAR','VERSION:2.0','BEGIN:VEVENT','UID:synthetic-1','SUMMARY:Review stock','DTSTART:20261104T120000Z','DESCRIPTION:Confirm supplier reference','END:VEVENT','END:VCALENDAR'].join('\r\n')
    const files = new DataTransfer()
    files.items.add(new File([sample], 'sample.ics', { type: 'text/calendar' }))
    input.files = files.files
    input.dispatchEvent(new Event('change', { bubbles: true }))
  }
}
if (p.get('report')) {
  await new Promise((r) => setTimeout(r, 300))
  if (p.get('report') === 'waiting') (document.querySelector('input[value="waitingList"]') as HTMLInputElement)?.click()
  await new Promise((r) => setTimeout(r, 100))
  ;[...document.querySelectorAll('button')].find((b) => b.textContent === 'Show report')?.click()
}
