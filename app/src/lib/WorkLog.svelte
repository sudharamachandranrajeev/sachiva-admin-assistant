<script lang="ts">
  import Archive from '@lucide/svelte/icons/archive'
  import Pencil from '@lucide/svelte/icons/pencil'
  import Check from '@lucide/svelte/icons/check'
  import { api, message, type Finding, type LogChoice, type WorkLogCatalogue, type WorkLogEntry } from './api'
  import { app } from './state.svelte'
  import LogDone, { catalogue } from './LogDone.svelte'
  import { amount, dayLabel, isoDay, parseAmount, sureness, toggle } from './workLog'

  // Every entry, newest first. Each reading is a guess: the chips can be
  // fixed, and a fix is remembered for the next entry like it.
  let entries = $state<WorkLogEntry[]>([])
  let names = $state<WorkLogCatalogue | null>(null)
  let showArchived = $state(false)
  let loaded = $state(false)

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
    api.workLog().then((e) => { entries = e; loaded = true }).catch((e) => app.say(message(e), { error: true }))
  })
  $effect(() => { catalogue().then((c) => (names = c)).catch(() => {}) })

  const shown = $derived(entries.filter((e) => showArchived || !e.archived))
  const archivedCount = $derived(entries.filter((e) => e.archived).length)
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

  async function saveEdit(e: WorkLogEntry, choice: LogChoice = 'check') {
    if (!editText.trim() || busy) return
    busy = true
    try {
      const result = await api.editWorkLogText(e.id, e.revision, editText.trim(), choice)
      if (!result.entry) { editFindings = result.findings; return }
      editing = null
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

<LogDone />

<div class="bar">
  {#if archivedCount}
    <label class="muted"><input type="checkbox" bind:checked={showArchived} /> Show archived ({archivedCount})</label>
  {/if}
</div>

{#if loaded && !shown.length}
  <p class="card empty muted">Nothing logged yet. Write one line above when you finish something.</p>
{/if}

<ul class="entries">
  {#each shown as e (e.id)}
    {@const r = e.reading}
    <li class="card entry" class:archived={e.archived}>
      <div class="head">
        <span class="day">{dayLabel(e.day)}</span>
        {#if e.archived}<span class="pill">Archived</span>{/if}
        <span class="muted sure" title="How sure Sachiva is about its reading">{r.learned ? 'From your corrections' : sureness(r.confidence)}</span>
      </div>

      {#if editing === e.id}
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
          <button class="btn" onclick={() => (editing = null)}>Cancel</button>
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
          <p class="muted more">Also: {r.more.map((m) => [m.verb, amount(m)].filter(Boolean).join(' ')).join('; ')}</p>
        {/if}
      {/if}

      {#if editing !== e.id && fixing !== e.id}
        <div class="row actions">
          <button class="btn" onclick={() => startFix(e)}>Fix reading</button>
          <button class="btn" onclick={() => startEdit(e)}><Pencil size={14} aria-hidden="true" /> Edit text</button>
          <button class="btn" onclick={() => app.act(() => api.archiveWorkLog(e.id, e.revision, !e.archived), e.archived ? 'Entry brought back.' : 'Entry archived.')}
            ><Archive size={14} aria-hidden="true" /> {e.archived ? 'Bring back' : 'Archive'}</button>
        </div>
      {/if}
    </li>
  {/each}
</ul>

<style>
  .top p { margin: 4px 0 0; }
  .bar { margin: 14px 0 6px; min-height: 8px; }
  .bar label { display: inline-flex; align-items: center; gap: 6px; font-size: 13px; }
  .empty { padding: 16px 18px; }
  .entries { list-style: none; padding: 0; margin: 0; display: flex; flex-direction: column; gap: 10px; }
  .entry { padding: 14px 16px; }
  .entry.archived { opacity: 0.7; }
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
    .pair { grid-template-columns: 1fr; }
    .actions .btn { flex: 1 1 auto; justify-content: center; }
  }
</style>
