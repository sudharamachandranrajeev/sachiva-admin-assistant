<script lang="ts">
  import { api, message, type LogPeriod, type LogTotals, type WorkLogCatalogue } from './api'
  import { app } from './state.svelte'
  import { catalogue } from './LogDone.svelte'
  import { summaryParts } from './workLog'

  // Running totals for this week, month or year, worked out from the log.
  // Archived entries and work that did not happen are left out. There is no
  // streak and no count of quiet days: an empty period just says so.
  const periods: [LogPeriod, string, string][] = [
    ['week', 'Week', 'This week'],
    ['month', 'Month', 'This month'],
    ['year', 'Year', 'This year'],
  ]
  const KEY = 'sachiva.logPeriod'
  let saved: string | null = null
  try { saved = localStorage.getItem(KEY) } catch { /* private window */ }
  let period = $state<LogPeriod>(saved === 'week' || saved === 'year' ? saved : 'month')
  let totals = $state<LogTotals[]>([])
  let names = $state<WorkLogCatalogue | null>(null)

  $effect(() => {
    void app.version
    api.workLogTotals().then((t) => (totals = t)).catch((e) => app.say(message(e), { error: true }))
  })
  $effect(() => { catalogue().then((c) => (names = c)).catch(() => {}) })

  function pick(p: LogPeriod) {
    period = p
    try { localStorage.setItem(KEY, p) } catch { /* not kept */ }
  }

  const current = $derived(totals.find((t) => t.period === period))
  const label = (id: string) => names?.activities.find((a) => a.id === id)?.label ?? id
  const summary = $derived(current ? summaryParts(current.tallies, label) : { parts: [], more: 0 })
  const words = $derived(periods.find((p) => p[0] === period)?.[2] ?? '')
</script>

<section class="card totals" aria-label="Running totals">
  <div class="head">
    <h3>Totals</h3>
    <div class="seg" role="radiogroup" aria-label="Totals for">
      {#each periods as [id, name] (id)}
        <button role="radio" aria-checked={period === id} class:sel={period === id} onclick={() => pick(id)}>{name}</button>
      {/each}
    </div>
  </div>
  {#if current}
    {#if summary.parts.length}
      <p class="line"><b>{words}:</b> {summary.parts.join(', ')}{summary.more ? `, and ${summary.more} more` : ''}.</p>
      <p class="muted note">{current.label}. From {current.entries} {current.entries === 1 ? 'entry' : 'entries'}. Archived entries and work not done are left out.</p>
    {:else}
      <p class="muted line">Nothing counted for {words.toLowerCase()} yet.</p>
    {/if}
  {/if}
</section>

<style>
  .totals { padding: 14px 16px; margin-top: 14px; }
  .head { display: flex; align-items: center; justify-content: space-between; gap: 10px; flex-wrap: wrap; }
  .head h3 { margin: 0; color: var(--accent); }
  .line { margin: 10px 0 0; overflow-wrap: anywhere; }
  .note { margin: 6px 0 0; font-size: 12px; }
  .seg {
    display: flex;
    border: 1px solid var(--line);
    border-radius: 10px;
    overflow: hidden;
  }
  .seg button {
    padding: 6px 12px;
    min-height: 32px;
    font-size: 13px;
    background: var(--panel2);
    color: var(--ink);
    border: 0;
    border-right: 1px solid var(--line);
    cursor: pointer;
  }
  .seg button:last-child { border-right: 0; }
  .seg button.sel { background: var(--accent-soft); color: var(--accent); font-weight: 600; }
</style>
