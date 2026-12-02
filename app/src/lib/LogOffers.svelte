<script lang="ts">
  import ListPlus from '@lucide/svelte/icons/list-plus'
  import { api, message, type Finding, type LogChoice, type LogOffer, type WorkLogCatalogue } from './api'
  import { app } from './state.svelte'
  import { catalogue } from './LogDone.svelte'
  import { amount, dayLabel } from './workLog'

  // "Add to log?": work Sachiva already saw finished. Nothing is added by
  // itself. Add puts it through the same checker and reader as a typed entry;
  // Hide keeps it out for good (Undo brings it back).
  const FIRST = 4
  let offers = $state<LogOffer[]>([])
  let names = $state<WorkLogCatalogue | null>(null)
  let all = $state(false)
  let busy = $state(false)
  let held = $state<string | null>(null)
  let findings = $state<Finding[]>([])

  $effect(() => {
    void app.version
    api.workLogOffers().then((o) => (offers = o)).catch((e) => app.say(message(e), { error: true }))
  })
  $effect(() => { catalogue().then((c) => (names = c)).catch(() => {}) })

  const shown = $derived(all ? offers : offers.slice(0, FIRST))
  const label = (id: string) => names?.activities.find((a) => a.id === id)?.label ?? id
  const from: Record<LogOffer['kind'], string> = {
    task: 'Done job',
    clinicSlots: 'Clinic slots',
    delivery: 'Delivery',
    procurement: 'Order',
    focus: 'Focus time',
  }

  async function add(o: LogOffer, choice: LogChoice = 'check') {
    if (busy) return
    busy = true
    try {
      const result = await api.addWorkLogOffer(o.id, choice)
      if (!result.entry) {
        held = o.id
        findings = result.findings
        return
      }
      held = null
      findings = []
      offers = offers.filter((x) => x.id !== o.id)
      app.say('Added to your log.', { undo: true })
    } catch (e) {
      app.say(message(e), { error: true })
    } finally {
      busy = false
    }
  }

  async function hide(o: LogOffer) {
    if (busy) return
    busy = true
    try {
      await api.dismissWorkLogOffer(o.id)
      if (held === o.id) held = null
      offers = offers.filter((x) => x.id !== o.id)
      app.say('Hidden. It will not be suggested again.', { undo: true })
    } catch (e) {
      app.say(message(e), { error: true })
    } finally {
      busy = false
    }
  }
</script>

{#if offers.length}
  <section class="card offers" aria-label="Add to log?">
    <h3><ListPlus size={16} aria-hidden="true" /> Add to log?</h3>
    <p class="muted hint">Things Sachiva saw you finish. Add the ones worth keeping. Nothing is added unless you tap Add.</p>
    <ul>
      {#each shown as o (o.id)}
        <li>
          <div class="what">
            <span class="meta"><b>{dayLabel(o.day)}</b> · {from[o.kind]}</span>
            <span class="text">{o.text}</span>
            <span class="read muted">{[label(o.reading.activity), amount(o.reading)].filter(Boolean).join(', ')}</span>
          </div>
          <div class="row">
            <button class="btn p" disabled={busy} onclick={() => add(o)}>Add</button>
            <button class="btn" disabled={busy} onclick={() => hide(o)}>Hide</button>
          </div>
          {#if held === o.id && findings.length}
            <div class="check" role="status">
              {#each findings as f, i (i)}<div>“{f.text}”. {f.message}</div>{/each}
              <p>Not added yet. Mask it to add it with placeholders such as [name], or add it as it is.</p>
              <div class="row">
                <button class="btn p" disabled={busy} onclick={() => add(o, 'mask')}>Mask and add</button>
                <button class="btn" disabled={busy} onclick={() => add(o, 'keep')}>Add as it is</button>
              </div>
            </div>
          {/if}
        </li>
      {/each}
    </ul>
    {#if offers.length > FIRST}
      <button class="btn more" onclick={() => (all = !all)}>{all ? 'Show fewer' : `Show ${offers.length - FIRST} more`}</button>
    {/if}
  </section>
{/if}

<style>
  .offers { padding: 14px 16px; margin-top: 14px; }
  .offers h3 { margin: 0; display: flex; align-items: center; gap: 7px; color: var(--accent); }
  .hint { font-size: 12px; margin: 6px 0 4px; }
  ul { list-style: none; margin: 0; padding: 0; }
  li { display: flex; flex-wrap: wrap; align-items: center; gap: 8px 12px; padding: 10px 0; border-top: 1px solid var(--line); }
  li:first-child { border-top: 0; }
  .what { flex: 1 1 260px; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
  .meta { font-size: 12px; color: var(--muted); }
  .meta b { color: var(--accent); }
  .text { overflow-wrap: anywhere; }
  .read { font-size: 12px; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; }
  .check {
    flex-basis: 100%;
    padding: 10px 12px;
    border-radius: 10px;
    background: var(--warn-soft);
    border-left: 4px solid var(--warn);
    font-size: 13px;
  }
  .check p { margin: 8px 0; }
  .more { margin-top: 6px; }
  @media (max-width: 760px) {
    li .row .btn { flex: 1 1 auto; justify-content: center; }
  }
</style>
