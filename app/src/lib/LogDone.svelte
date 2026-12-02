<script lang="ts" module>
  import { api, type WorkLogCatalogue } from './api'

  let cached: Promise<WorkLogCatalogue> | null = null
  /** Type, competency and KSF names, loaded once. */
  export function catalogue(): Promise<WorkLogCatalogue> {
    cached ??= api.workLogCatalogue().catch((e) => { cached = null; throw e })
    return cached
  }
</script>

<script lang="ts">
  import NotebookPen from '@lucide/svelte/icons/notebook-pen'
  import { message, type Finding, type LogChoice } from './api'
  import { app } from './state.svelte'
  import { amount } from './workLog'
  import { prefs } from './prefs.svelte'

  /** On the Dashboard: show how many "Add to log?" suggestions wait. */
  let { showOffers = false }: { showOffers?: boolean } = $props()

  // One line about something finished. Enter saves it; the reading happens
  // after the save and never stops it. Text that may identify a patient is
  // held until the user chooses to mask it, keep it, or edit it.
  let text = $state('')
  let findings = $state<Finding[]>([])
  let held = $state(false)
  let busy = $state(false)
  let input: HTMLInputElement
  let offers = $state(0)

  /** Put the cursor in the box and bring it into view. */
  export function focus() {
    input?.focus({ preventScroll: true })
    input?.scrollIntoView({ block: 'center', behavior: prefs.reduced ? 'auto' : 'smooth' })
  }

  $effect(() => {
    if (!showOffers) return
    void app.version
    api.workLogOffers().then((o) => (offers = o.length)).catch(() => {})
  })

  $effect(() => {
    const t = text
    held = false
    let active = true
    const h = setTimeout(async () => {
      const found = t.trim() ? await api.check(t).catch(() => []) : []
      if (active) findings = found
    }, 250)
    return () => { active = false; clearTimeout(h) }
  })

  async function save(choice: LogChoice = 'check') {
    const t = text.trim()
    if (!t || busy) return
    busy = true
    try {
      const result = await api.logDone(t, choice)
      if (!result.entry) {
        findings = result.findings
        held = true
        return
      }
      const r = result.entry.reading
      const names = await catalogue().catch(() => null)
      const label = names?.activities.find((a) => a.id === r.activity)?.label
      const read = [label, amount(r)].filter(Boolean).join(', ')
      text = ''
      findings = []
      app.say(read ? `Logged. Read as ${read}.` : 'Logged.', { undo: true })
    } catch (e) {
      app.say(message(e), { error: true })
    } finally {
      busy = false
    }
  }
</script>

<section class="card log" aria-label="Log something you finished">
  <h3><NotebookPen size={16} aria-hidden="true" /> Log done</h3>
  <input
    bind:this={input}
    bind:value={text}
    maxlength="1000"
    placeholder="What did you finish? e.g. Filled 14 of 16 cancelled slots"
    aria-label="What did you finish?"
    onkeydown={(e) => {
      if (e.key === 'Enter') {
        e.preventDefault()
        save()
      }
    }}
  />
  {#if findings.length}
    <div class="check" role="status">
      {#each findings as f, i (i)}<div>“{f.text}”. {f.message}</div>{/each}
      {#if held}
        <p>This was not saved. Mask it to save it with placeholders such as [name], or keep it as typed.</p>
        <div class="row">
          <button class="btn p" disabled={busy} onclick={() => save('mask')}>Mask and log</button>
          <button class="btn" disabled={busy} onclick={() => save('keep')}>Log as typed</button>
          <button class="btn" onclick={() => { held = false; input.focus() }}>Edit</button>
        </div>
      {/if}
    </div>
  {/if}
  <p class="muted hint">Press Enter to log it. Sachiva reads it on this device; you can fix anything in Work log.</p>
  {#if showOffers && offers}
    <button class="link" onclick={() => (app.view = 'worklog')}>
      {offers} finished {offers === 1 ? 'thing' : 'things'} to add to your log
    </button>
  {/if}
</section>

<style>
  .log { padding: 16px 18px; margin-top: 14px; }
  .log h3 { margin-bottom: 8px; display: flex; align-items: center; gap: 7px; color: var(--accent); }
  input { width: 100%; }
  .hint { font-size: 12px; margin: 8px 0 0; }
  .check {
    margin-top: 10px;
    padding: 10px 12px;
    border-radius: 10px;
    background: var(--warn-soft);
    border-left: 4px solid var(--warn);
    font-size: 13px;
  }
  .check p { margin: 8px 0 0; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; margin-top: 8px; }
  .link {
    margin-top: 8px;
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
</style>
