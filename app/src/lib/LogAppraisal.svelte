<script lang="ts">
  import Download from '@lucide/svelte/icons/download'
  import { api, message, type Bands, type DocFormat, type Located, type LogChoice, type LogMonth, type Pack, type WorkLogCatalogue } from './api'
  import { app } from './state.svelte'
  import { catalogue } from './LogDone.svelte'
  import CheckHeld from './CheckHeld.svelte'
  import { dayLabel, lastYear, tallyText } from './workLog'

  // Looking back: a roll-up per month, and the appraisal evidence pack for
  // a date window, grouped by KSF dimension and skill. Band settings are
  // your own words; no official band data comes with Sachiva.
  let months = $state<LogMonth[]>([])
  let pack = $state<Pack | null>(null)
  let names = $state<WorkLogCatalogue | null>(null)
  let error = $state('')
  const window0 = lastYear()
  let from = $state(window0.from)
  let to = $state(window0.to)

  let bands = $state<Bands>({ myBand: '', aimingFor: '', nextBand: {} })
  let savedBands = $state('')
  let noteKsf = $state('')
  let findings = $state<Located[]>([])
  let busy = $state(false)

  $effect(() => {
    void app.version
    api.workLogMonths().then((m) => (months = m)).catch((e) => (error = message(e)))
    api.getWorkLogBands()
      .then((b) => { bands = b; savedBands = JSON.stringify(b) })
      .catch((e) => (error = message(e)))
  })
  $effect(() => {
    void app.version
    const [f, t] = [from, to]
    if (!f || !t) return
    let live = true
    api.workLogPack(f, t)
      .then((p) => { if (live) { pack = p; error = '' } })
      .catch((e) => { if (live) error = message(e) })
    return () => { live = false }
  })
  $effect(() => { catalogue().then((c) => (names = c)).catch(() => {}) })

  const activity = (id: string) => names?.activities.find((a) => a.id === id)?.label ?? id
  const bandsDirty = $derived(JSON.stringify($state.snapshot(bands)) !== savedBands)
  const notes = $derived(Object.entries(bands.nextBand))
  const expectsLabel = $derived(bands.aimingFor.trim() ? `What ${bands.aimingFor.trim()} expects` : 'What the next band expects')

  async function saveBands(choice: LogChoice = 'check') {
    if (busy) return
    busy = true
    try {
      const out = await api.setWorkLogBands($state.snapshot(bands) as Bands, choice)
      if (!out.value) { findings = out.findings; return }
      findings = []
      bands = out.value
      savedBands = JSON.stringify(out.value)
      app.say('Band settings saved.')
    } catch (e) {
      app.say(message(e), { error: true })
    } finally {
      busy = false
    }
  }

  function addNote() {
    if (noteKsf && !(noteKsf in bands.nextBand)) bands.nextBand = { ...bands.nextBand, [noteKsf]: '' }
    noteKsf = ''
  }

  async function exportPack(format: DocFormat) {
    if (busy) return
    busy = true
    try {
      const r = await api.exportAppraisalPack(from || null, to || null, format)
      const masked = r.masked ? ` The checker masked ${r.masked} ${r.masked === 1 ? 'item' : 'items'}, such as names or numbers.` : ''
      if (r.saved) app.say(`Evidence pack saved.${masked}`)
      else if (masked) app.say(`Not saved.${masked}`)
    } catch (e) {
      app.say(message(e), { error: true })
    } finally {
      busy = false
    }
  }
</script>

{#if error}<p class="card empty error">{error}</p>{/if}

<section class="block" aria-label="Evidence pack">
  <h2>Appraisal evidence pack</h2>
  <p class="muted note">Your evidence for a date window, by KSF dimension and by skill, with your STAR stories and milestones. The checker runs over the whole pack before it is saved.</p>

  <div class="card pane">
    <div class="pair">
      <label>From <input type="date" bind:value={from} max={to} /></label>
      <label>To <input type="date" bind:value={to} min={from} /></label>
    </div>
    <button class="link" onclick={() => { const w = lastYear(); from = w.from; to = w.to }}>Last 12 months</button>

    <h3>Your bands</h3>
    <p class="muted hint">Optional, in your own words. Left empty, the pack leaves them out.</p>
    <div class="pair">
      <label>My band <input bind:value={bands.myBand} maxlength="500" placeholder="For example: Band 3" /></label>
      <label>Band I'm aiming for <input bind:value={bands.aimingFor} maxlength="500" placeholder="For example: Band 4" /></label>
    </div>
    {#each notes as [k] (k)}
      <label class="note-field">
        <span>{expectsLabel}: {names?.ksf.find((x) => x.id === k)?.label ?? k}</span>
        <span class="with-x">
          <textarea rows="2" maxlength="500" bind:value={bands.nextBand[k]}></textarea>
          <button class="btn" aria-label="Remove this note" onclick={() => { const { [k]: _, ...rest } = bands.nextBand; bands.nextBand = rest }}>Remove</button>
        </span>
      </label>
    {/each}
    <label class="note-field">
      <span>Add a note on what the next band expects</span>
      <select bind:value={noteKsf} onchange={addNote} aria-label="KSF dimension for a note">
        <option value="">Pick a KSF dimension</option>
        {#each names?.ksf ?? [] as k (k.id)}{#if !(k.id in bands.nextBand)}<option value={k.id}>{k.label}</option>{/if}{/each}
      </select>
    </label>
    <CheckHeld {findings} {busy} onMask={() => saveBands('mask')} onKeep={() => saveBands('keep')} onEdit={() => (findings = [])} />
    <div class="row">
      <button class="btn p" disabled={busy || !bandsDirty} onclick={() => saveBands()}>Save bands</button>
    </div>
  </div>

  {#if pack}
    <div class="card pane">
      <p class="sum"><b>{pack.entries}</b> {pack.entries === 1 ? 'entry' : 'entries'} in this window, across {pack.ksf.length} KSF {pack.ksf.length === 1 ? 'dimension' : 'dimensions'} and {pack.competencies.length} {pack.competencies.length === 1 ? 'skill' : 'skills'}.</p>
      {#if pack.ksf.length || pack.competencies.length}
        <div class="scroll">
          <table>
            <thead><tr><th scope="col">KSF dimension or skill</th><th scope="col">Entries</th><th scope="col">Stories</th><th scope="col">Milestones</th></tr></thead>
            <tbody>
              {#each [...pack.ksf, ...pack.competencies] as g (g.id)}
                <tr>
                  <th scope="row">{g.label}{#if g.expects}<span class="muted exp">{expectsLabel}: {g.expects}</span>{/if}</th>
                  <td>{g.evidence.length}</td>
                  <td>{g.stories.length}{#if g.stories.some((s) => !s.confirmed)}<span class="muted sub">({g.stories.filter((s) => !s.confirmed).length} not confirmed)</span>{/if}</td>
                  <td>{g.milestones.length}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {:else}
        <p class="muted">Nothing logged in this window yet.</p>
      {/if}
      <div class="row">
        <button class="btn p" disabled={busy} onclick={() => exportPack('pdf')}><Download size={14} aria-hidden="true" /> PDF</button>
        <button class="btn" disabled={busy} onclick={() => exportPack('docx')}><Download size={14} aria-hidden="true" /> Word (.docx)</button>
        <button class="btn" disabled={busy} onclick={() => exportPack('markdown')}><Download size={14} aria-hidden="true" /> Markdown</button>
      </div>
    </div>
  {/if}
</section>

<section class="block" aria-label="Month by month">
  <h2>Month by month</h2>
  {#if !months.length}
    <p class="card empty muted">Nothing logged yet. Each month you log something gets a summary here.</p>
  {/if}
  <ul class="months">
    {#each months as m (m.key)}
      <li class="card month">
        <h3>{m.label}</h3>
        <p class="muted line">{m.entries} {m.entries === 1 ? 'entry' : 'entries'}{#if m.milestones.length}{' · '}{m.milestones.length} {m.milestones.length === 1 ? 'milestone' : 'milestones'}{/if}</p>
        {#if m.tallies.length}<p class="line">{m.tallies.map((t) => tallyText(t, activity(t.activity))).join(', ')}</p>{/if}
        {#if m.milestones.length}<p class="line"><b>Milestones:</b> {m.milestones.map((x) => x.title).join('; ')}</p>{/if}
        {#if m.competencies.length}<p class="line"><b>Skills:</b> {m.competencies.map((c) => c.label).join(', ')}</p>{/if}
        {#if m.ksf.length}<p class="line"><b>KSF:</b> {m.ksf.map((k) => k.label).join(', ')}</p>{/if}
        {#if m.top.length}
          <p class="line"><b>Strongest:</b></p>
          <ol>{#each m.top as ev (ev.entry.id)}<li><span class="muted">{dayLabel(ev.entry.day)}</span> {ev.entry.text}</li>{/each}</ol>
        {/if}
      </li>
    {/each}
  </ul>
</section>

<style>
  .block { margin-top: 18px; }
  .block h2 { margin: 0; font-size: 16px; }
  .note { margin: 4px 0 10px; font-size: 12px; }
  .pane { padding: 14px 16px; margin-top: 10px; display: flex; flex-direction: column; gap: 10px; }
  h3 { margin: 6px 0 0; font-size: 14px; color: var(--accent); }
  .hint { font-size: 12px; margin: 0; }
  .pair { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; }
  .pair label, .note-field { display: flex; flex-direction: column; gap: 4px; font-size: 13px; min-width: 0; }
  input, textarea, select { width: 100%; min-width: 0; }
  input[type='date'] {
    padding: 9px 12px;
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--panel);
    color: var(--ink);
    font: inherit;
  }
  .with-x { display: flex; gap: 8px; align-items: flex-start; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; }
  .sum { margin: 0; }
  .scroll { overflow-x: auto; }
  table { border-collapse: collapse; width: 100%; font-size: 13px; }
  th, td { text-align: left; padding: 6px 8px; border-bottom: 1px solid var(--line); vertical-align: top; }
  thead th { color: var(--muted); font-weight: 600; }
  /* Long names keep whole words; on a phone the table scrolls sideways. */
  tbody th { font-weight: 600; min-width: 11em; }
  td { white-space: nowrap; }
  .sub { display: block; font-size: 12px; }
  .exp { display: block; font-weight: 400; font-size: 12px; }
  .months { list-style: none; margin: 10px 0 0; padding: 0; display: flex; flex-direction: column; gap: 10px; }
  .month { padding: 12px 16px; }
  .month h3 { margin: 0; }
  .line { margin: 4px 0 0; font-size: 13px; overflow-wrap: anywhere; }
  ol { margin: 4px 0 0; padding-left: 20px; font-size: 13px; display: flex; flex-direction: column; gap: 3px; overflow-wrap: anywhere; }
  .link {
    align-self: flex-start;
    padding: 6px 0;
    min-height: 32px;
    border: 0;
    background: none;
    color: var(--accent);
    font: inherit;
    font-size: 13px;
    font-weight: 600;
    text-decoration: underline;
    text-underline-offset: 3px;
    cursor: pointer;
  }
  .empty { padding: 16px 18px; margin-top: 10px; }
  .error { color: var(--urgent); }
  @media (max-width: 760px) {
    .pair { grid-template-columns: 1fr; }
    .row .btn { flex: 1 1 auto; justify-content: center; }
  }
</style>
