<script lang="ts">
  import Archive from '@lucide/svelte/icons/archive'
  import Pencil from '@lucide/svelte/icons/pencil'
  import Check from '@lucide/svelte/icons/check'
  import Search from '@lucide/svelte/icons/search'
  import Sparkles from '@lucide/svelte/icons/sparkles'
  import { tick } from 'svelte'
  import { api, message, type Finding, type LogChoice, type LogFilter, type LogGap as Gap, type LogSourceKind, type LogWeek, type WorkLogCatalogue, type WorkLogEntry } from './api'
  import { app } from './state.svelte'
  import { ai } from './ai.svelte'
  import LogDone, { catalogue } from './LogDone.svelte'
  import LogAchievements from './LogAchievements.svelte'
  import LogAppraisal from './LogAppraisal.svelte'
  import LogShare from './LogShare.svelte'
  import LogStories from './LogStories.svelte'
  import LogTalk from './LogTalk.svelte'
  import LogGap from './LogGap.svelte'
  import LogOffers from './LogOffers.svelte'
  import LogTotals from './LogTotals.svelte'
  import { amount, dayLabel, emptyFilter, filtering, gapFilter, isoDay, onlyNotDone, parseAmount, recentMonths, summaryParts, sureness, toggle } from './workLog'

  // Entries by week, newest first, after any search and filters. Each
  // reading is a guess: the chips can be fixed, and a fix is remembered for
  // the next entry like it.
  let weeks = $state<LogWeek[]>([])
  let names = $state<WorkLogCatalogue | null>(null)
  let filter = $state<LogFilter>(emptyFilter())
  let loaded = $state(false)
  const months = recentMonths()
  let logBox = $state<LogDone>()

  // A gap suggestion: show the entries about it and put the cursor in Log done.
  async function openGap(gap: Gap) {
    filter = gapFilter(gap)
    await tick()
    logBox?.focus()
  }

  // The entry being corrected, as a draft.
  let fixing = $state<string | null>(null)
  let draft = $state<WorkLogEntry | null>(null)
  let amountText = $state('')
  let addKsf = $state('')

  // The entry whose words are being edited.
  let editing = $state<string | null>(null)
  let editText = $state('')
  let editFindings = $state<Finding[]>([])
  let busy = $state(false)

  $effect(() => {
    void app.version
    const f = $state.snapshot(filter) as LogFilter
    let live = true
    // Wait for a pause in typing before searching.
    const h = setTimeout(() => {
      api.workLogTimeline(f)
        .then((w) => { if (live) { weeks = w; loaded = true } })
        .catch((e) => app.say(message(e), { error: true }))
    }, f.text ? 200 : 0)
    return () => { live = false; clearTimeout(h) }
  })
  $effect(() => { catalogue().then((c) => (names = c)).catch(() => {}) })

  const found = $derived(weeks.reduce((n, w) => n + w.entries.length, 0))
  const sourceName: Record<LogSourceKind, string> = {
    task: 'a done job',
    clinicSlots: 'clinic slots',
    delivery: 'a delivery',
    procurement: 'an order',
    focus: 'focus time',
  }
  const activity = (id: string) => names?.activities.find((a) => a.id === id)?.label ?? id
  const competency = (id: string) => names?.competencies.find((c) => c.id === id)?.label ?? id
  const ksfName = (id: string) => names?.ksf.find((k) => k.id === id)?.label ?? id
  const fixed = (e: WorkLogEntry, f: string) => e.userFixed.includes(f as WorkLogEntry['userFixed'][number])
  const amountOk = $derived(parseAmount(amountText) !== null)

  function startFix(e: WorkLogEntry) {
    editing = null
    fixing = e.id
    draft = structuredClone($state.snapshot(e)) as WorkLogEntry
    const r = e.reading
    amountText = r.quantity == null ? '' : r.quantityTo != null ? `${r.quantity}-${r.quantityTo}` : r.ofTotal != null ? `${r.quantity} of ${r.ofTotal}` : String(r.quantity)
    addKsf = ''
  }

  async function saveFix() {
    if (!draft || busy) return
    const a = parseAmount(amountText)
    if (!a) return
    busy = true
    try {
      draft.reading.quantity = a.quantity
      draft.reading.quantityTo = a.quantityTo
      draft.reading.ofTotal = a.ofTotal
      await api.fixWorkLog($state.snapshot(draft) as WorkLogEntry)
      fixing = null
      draft = null
      app.say('Reading corrected. Sachiva will remember this for next time.', { undo: true })
    } catch (e) {
      app.say(message(e), { error: true })
    } finally {
      busy = false
    }
  }

  function startEdit(e: WorkLogEntry) {
    fixing = null
    editing = e.id
    editText = e.text
    editFindings = []
  }

  // AI help's follow-up questions for one entry. They are only shown: you
  // answer by editing the entry, which is saved and checked as usual.
  let asked = $state<{ id: string; questions: string[] } | null>(null)
  async function askAbout(e: WorkLogEntry) {
    const out = await ai.ask({ kind: 'askEntry', entryId: e.id })
    if (out?.kind !== 'questions') return
    startEdit(e)
    asked = { id: e.id, questions: out.questions.map((q) => q.text) }
  }

  async function saveEdit(e: WorkLogEntry, choice: LogChoice = 'check') {
    if (!editText.trim() || busy) return
    busy = true
    try {
      const result = await api.editWorkLogText(e.id, e.revision, editText.trim(), choice)
      if (!result.entry) { editFindings = result.findings; return }
      editing = null
      asked = null
      app.say('Entry updated and read again.', { undo: true })
    } catch (err) {
      app.say(message(err), { error: true })
    } finally {
      busy = false
    }
  }
</script>

<div class="top">
  <h1>Work log</h1>
  <p class="muted">What you finished, newest first. Sachiva reads each entry on this device. Fix anything it got wrong.</p>
</div>

<div class="tabs" role="tablist" aria-label="Work log">
  {#each [['log', 'Log'], ['achievements', 'Achievements'], ['talk', 'Talk about this'], ['stories', 'Stories'], ['appraisal', 'Appraisal'], ['share', 'Share']] as [id, name] (id)}
    <button role="tab" aria-selected={app.logTab === id} class:sel={app.logTab === id} onclick={() => (app.logTab = id as typeof app.logTab)}>{name}</button>
  {/each}
</div>

{#if app.logTab === 'achievements'}
  <LogAchievements />
{:else if app.logTab === 'talk'}
  <LogTalk />
{:else if app.logTab === 'stories'}
  <LogStories />
{:else if app.logTab === 'appraisal'}
  <LogAppraisal />
{:else if app.logTab === 'share'}
  <LogShare />
{:else}
<LogDone bind:this={logBox} />
<LogGap onOpen={openGap} />

<LogOffers />
<LogTotals />

<section class="filters" aria-label="Search and filters">
  <label class="search">
    <Search size={16} aria-hidden="true" />
    <input type="search" bind:value={filter.text} maxlength="200" placeholder="Search your log" aria-label="Search your log" />
  </label>
  <div class="selects">
    <select bind:value={filter.activity} aria-label="Type of work">
      <option value={null}>Any type</option>
      {#each names?.activities ?? [] as a (a.id)}<option value={a.id}>{a.label}</option>{/each}
    </select>
    <select bind:value={filter.competency} aria-label="Skill">
      <option value={null}>Any skill</option>
      {#each names?.competencies ?? [] as c (c.id)}<option value={c.id}>{c.label}</option>{/each}
    </select>
    <select bind:value={filter.ksf} aria-label="KSF dimension">
      <option value={null}>Any KSF dimension</option>
      {#each names?.ksf ?? [] as k (k.id)}<option value={k.id}>{k.label}</option>{/each}
    </select>
    <select bind:value={filter.month} aria-label="Month">
      <option value={null}>Any month</option>
      {#each months as m (m.value)}<option value={m.value}>{m.label}</option>{/each}
    </select>
  </div>
  <div class="bar">
    <label class="muted"><input type="checkbox" bind:checked={filter.archived} /> Show archived</label>
    {#if filtering(filter)}
      <span class="muted found" role="status">{found} {found === 1 ? 'entry' : 'entries'} found</span>
      <button class="btn" onclick={() => (filter = { ...emptyFilter(), archived: filter.archived })}>Clear</button>
    {/if}
  </div>
</section>

{#if loaded && !weeks.length}
  {#if filtering(filter)}
    <p class="card empty muted">No entries match. Try fewer words, or clear the filters.</p>
  {:else}
    <p class="card empty muted">Nothing logged yet. Write one line above when you finish something.</p>
  {/if}
{/if}

{#each weeks as w (w.start)}
  {@const sum = summaryParts(w.tallies, activity, 4)}
  <section class="week" aria-label={w.label}>
    <div class="week-head">
      <h2>{w.label}</h2>
      <span class="muted">{w.dates}</span>
    </div>
    {#if sum.parts.length}
      <p class="week-sum muted"><b>{filtering(filter) ? 'Matching total' : 'Week total'}:</b> {sum.parts.join(', ')}{sum.more ? `, and ${sum.more} more` : ''}</p>
    {/if}
    <ul class="entries">
      {#each w.entries as e (e.id)}
        {@const r = e.reading}
        <li class="card entry" class:archived={e.archived}>
          <div class="head">
            <span class="day">{dayLabel(e.day)}</span>
            {#if e.archived}<span class="pill">Archived</span>{/if}
            {#if e.source}<span class="pill soft">From {sourceName[e.source.kind]}</span>{/if}
            {#if onlyNotDone(e, filter)}<span class="pill neg" title="Work that did not happen is not counted as evidence">Not counted</span>{/if}
            <span class="muted sure" title="How sure Sachiva is about its reading">{r.learned ? 'From your corrections' : sureness(r.confidence)}</span>
          </div>

          {#if editing === e.id}
            {#if asked?.id === e.id}
              <div class="asked" role="status">
                <b>Questions from AI help</b>
                <ul>{#each asked.questions as q, i (i)}<li>{q}</li>{/each}</ul>
                <p class="muted">Add your answers to the entry in your own words. Only what you type is saved.</p>
              </div>
            {/if}
            <textarea bind:value={editText} maxlength="1000" rows="2" aria-label="Entry text" oninput={() => (editFindings = [])}></textarea>
            {#if editFindings.length}
              <div class="check" role="status">
                {#each editFindings as f, i (i)}<div>“{f.text}”. {f.message}</div>{/each}
                <p>Not saved yet. Mask it, keep it as typed, or change the words.</p>
                <div class="row">
                  <button class="btn p" disabled={busy} onclick={() => saveEdit(e, 'mask')}>Mask and save</button>
                  <button class="btn" disabled={busy} onclick={() => saveEdit(e, 'keep')}>Save as typed</button>
                </div>
              </div>
            {/if}
            <div class="row">
              <button class="btn p" disabled={busy || !editText.trim()} onclick={() => saveEdit(e)}>Save</button>
              <button class="btn" onclick={() => { editing = null; asked = null }}>Cancel</button>
            </div>
          {:else}
            <p class="text">{e.text}</p>
          {/if}

          {#if fixing === e.id && draft}
            <div class="fix">
              <label>Type
                <select bind:value={draft.reading.activity}>
                  {#each names?.activities ?? [] as a (a.id)}<option value={a.id}>{a.label}</option>{/each}
                </select>
              </label>
              <div class="pair">
                <label>How many
                  <input bind:value={amountText} placeholder="e.g. 14 of 16" aria-invalid={!amountOk} />
                </label>
                <label>Of what
                  <input value={draft.reading.unit ?? ''} maxlength="300" placeholder="e.g. slots"
                    oninput={(ev) => (draft!.reading.unit = ev.currentTarget.value || null)} />
                </label>
              </div>
              {#if !amountOk}<p class="hint warn">Write a number, such as 6, 14 of 16 or 10-12.</p>{/if}
              <label>Day <input type="date" max={isoDay()} bind:value={draft.day} /></label>
              <fieldset>
                <legend>Skills it shows</legend>
                <div class="chips">
                  {#each names?.competencies ?? [] as c (c.id)}
                    <button class="chip" aria-pressed={draft.reading.competencies.includes(c.id)}
                      onclick={() => (draft!.reading.competencies = toggle(draft!.reading.competencies, c.id))}>{c.label}</button>
                  {/each}
                </div>
              </fieldset>
              <fieldset>
                <legend>KSF dimensions</legend>
                <div class="chips">
                  {#each draft.reading.ksf as k (k)}
                    <button class="chip" aria-pressed="true" title="Remove" onclick={() => (draft!.reading.ksf = toggle(draft!.reading.ksf, k))}>{ksfName(k)} ✕</button>
                  {/each}
                </div>
                <select bind:value={addKsf} aria-label="Add a KSF dimension"
                  onchange={() => { if (addKsf && !draft!.reading.ksf.includes(addKsf)) draft!.reading.ksf = [...draft!.reading.ksf, addKsf]; addKsf = '' }}>
                  <option value="">Add a dimension…</option>
                  {#each names?.ksf ?? [] as k (k.id)}{#if !draft.reading.ksf.includes(k.id)}<option value={k.id}>{k.label}</option>{/if}{/each}
                </select>
              </fieldset>
              <div class="row">
                <button class="btn p" disabled={busy || !amountOk} onclick={saveFix}><Check size={15} aria-hidden="true" /> Save reading</button>
                <button class="btn" onclick={() => { fixing = null; draft = null }}>Cancel</button>
              </div>
            </div>
          {:else}
            <div class="chips" aria-label="Sachiva's reading">
              <span class="chip type" class:mine={fixed(e, 'activity')}>{activity(r.activity)}</span>
              {#if amount(r)}<span class="chip" class:mine={fixed(e, 'quantity') || fixed(e, 'unit')}>{amount(r)}</span>{/if}
              {#if r.negated}<span class="chip neg">Not done</span>{/if}
              {#each r.competencies as c (c)}<span class="chip soft" class:mine={fixed(e, 'competencies')}>{competency(c)}</span>{/each}
              {#each r.ksf as k (k)}<span class="chip soft" class:mine={fixed(e, 'ksf')} title={ksfName(k)}>{k.toUpperCase()}</span>{/each}
            </div>
            {#if r.outcome}<p class="outcome {r.polarity}"><b>Outcome:</b> {r.outcome}</p>{/if}
            {#if r.more.length}
              <p class="muted more">Also: {r.more.map((m) => [m.verb, amount(m), m.negated ? '(not done)' : ''].filter(Boolean).join(' ')).join('; ')}</p>
            {/if}
          {/if}

          {#if editing !== e.id && fixing !== e.id}
            <div class="row actions">
              <button class="btn" onclick={() => startFix(e)}>Fix reading</button>
              <button class="btn" onclick={() => startEdit(e)}><Pencil size={14} aria-hidden="true" /> Edit text</button>
              {#if ai.on}<button class="btn" onclick={() => askAbout(e)}><Sparkles size={14} aria-hidden="true" /> Ask me about this</button>{/if}
              <button class="btn" onclick={() => app.act(() => api.archiveWorkLog(e.id, e.revision, !e.archived), e.archived ? 'Entry brought back.' : 'Entry archived.')}
                ><Archive size={14} aria-hidden="true" /> {e.archived ? 'Bring back' : 'Archive'}</button>
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  </section>
{/each}
{/if}

<style>
  .top p { margin: 4px 0 0; }
  .tabs {
    display: flex;
    gap: 4px;
    margin: 14px 0 0;
    border-bottom: 1px solid var(--line);
    /* Six tabs do not fit a phone: they scroll sideways. */
    overflow-x: auto;
    scrollbar-width: none;
  }
  .tabs button {
    flex: none;
    white-space: nowrap;
    padding: 8px 14px;
    min-height: 40px;
    color: var(--muted);
    font-weight: 600;
    border-bottom: 2px solid transparent;
    margin-bottom: -1px;
  }
  .tabs button.sel {
    color: var(--accent);
    border-bottom-color: var(--accent);
  }
  .filters { margin: 18px 0 6px; display: flex; flex-direction: column; gap: 8px; }
  .search { position: relative; display: flex; align-items: center; color: var(--muted); }
  .search :global(svg) { position: absolute; left: 12px; pointer-events: none; }
  .search input { width: 100%; padding-left: 36px; }
  .selects { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 8px; }
  .selects select { width: 100%; min-width: 0; }
  .bar { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; min-height: 32px; }
  .bar label { display: inline-flex; align-items: center; gap: 6px; font-size: 13px; }
  .found { font-size: 13px; margin-left: auto; }
  .week { margin-top: 18px; }
  .week-head { display: flex; align-items: baseline; gap: 10px; flex-wrap: wrap; }
  .week-head h2 { margin: 0; font-size: 16px; }
  .week-head span { font-size: 12px; }
  .week-sum { margin: 4px 0 10px; font-size: 13px; overflow-wrap: anywhere; }
  .pill.soft { background: var(--accent-soft); color: var(--accent); }
  .pill.neg { background: var(--urgent-soft); }
  .empty { padding: 16px 18px; }
  .entries { list-style: none; padding: 0; margin: 0; display: flex; flex-direction: column; gap: 10px; }
  .entry { padding: 14px 16px; }
  .entry.archived { opacity: 0.7; }
  .asked { padding: 10px 12px; border-radius: 10px; background: var(--warn-soft); border-left: 4px solid var(--warn); font-size: 14px; }
  .asked ul { margin: 6px 0; padding-left: 20px; }
  .asked p { margin: 0; font-size: 12px; }
  .head { display: flex; align-items: center; gap: 8px; font-size: 12px; }
  .day { font-weight: 700; color: var(--accent); }
  .sure { margin-left: auto; }
  .pill { padding: 1px 8px; border-radius: 99px; background: var(--line); }
  .text { margin: 6px 0 8px; white-space: pre-wrap; overflow-wrap: anywhere; }
  .chips { display: flex; flex-wrap: wrap; gap: 6px; }
  .chip {
    font-size: 12px;
    padding: 3px 10px;
    border-radius: 99px;
    border: 1px solid var(--line);
    background: var(--panel);
    color: var(--ink);
  }
  .chip.type { background: var(--accent-soft); border-color: transparent; font-weight: 600; }
  .chip.soft { color: var(--muted); }
  .chip.neg { background: var(--urgent-soft); border-color: transparent; }
  .chip.mine { border-color: var(--accent); }
  button.chip { min-height: 32px; cursor: pointer; }
  button.chip[aria-pressed='true'] { background: var(--accent); color: var(--on-accent); border-color: var(--accent); }
  .outcome { margin: 8px 0 0; font-size: 13px; }
  .outcome.positive b { color: var(--ok); }
  .outcome.negative b { color: var(--urgent); }
  .more { margin: 6px 0 0; font-size: 12px; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; margin-top: 10px; }
  .fix { display: flex; flex-direction: column; gap: 10px; margin-top: 4px; }
  .fix label { display: flex; flex-direction: column; gap: 4px; font-size: 13px; }
  .pair { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; }
  .fix input, .fix select, textarea { width: 100%; }
  input[type='date'] {
    padding: 9px 12px;
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--panel);
    color: var(--ink);
    font: inherit;
  }
  fieldset { border: 0; padding: 0; margin: 0; display: flex; flex-direction: column; gap: 6px; }
  legend { font-size: 13px; margin-bottom: 6px; }
  .hint { font-size: 12px; margin: 0; }
  .warn { color: var(--warn); }
  .check {
    margin-top: 8px;
    padding: 10px 12px;
    border-radius: 10px;
    background: var(--warn-soft);
    border-left: 4px solid var(--warn);
    font-size: 13px;
  }
  .check p { margin: 8px 0 0; }
  @media (max-width: 760px) {
    .selects { grid-template-columns: 1fr 1fr; }
    .pair { grid-template-columns: 1fr; }
    .actions .btn { flex: 1 1 auto; justify-content: center; }
  }
</style>
