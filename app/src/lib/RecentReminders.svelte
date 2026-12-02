<script lang="ts">
  import BellOff from '@lucide/svelte/icons/bell-off'
  import { api, message, type RecentReminder } from './api'
  import { app } from './state.svelte'
  import { recentLine } from './reminders'

  // Reminders from the last hour not yet answered on any device. Dismissing
  // one here quiets it everywhere: on a phone it leaves the screen after the
  // next sync. Hidden when there are none.
  let recent = $state<RecentReminder[]>([])
  let busy = $state(false)

  $effect(() => {
    void app.version
    let active = true
    api.recentReminders().then((r) => { if (active) recent = r }, () => { if (active) recent = [] })
    return () => { active = false }
  })

  async function dismiss(list: RecentReminder[]) {
    busy = true
    try {
      for (const r of list) await api.dismissReminder(r.taskId, r.at)
      await app.refresh()
      app.say(list.length === 1 ? 'Reminder dismissed on all your devices.' : 'Reminders dismissed on all your devices.')
    } catch (e) {
      app.say(message(e), { error: true })
    } finally {
      busy = false
    }
  }
</script>

{#if recent.length}
  <section class="card recent" aria-labelledby="recent-reminders">
    <h3 id="recent-reminders">Reminders in the last hour</h3>
    <ul>
      {#each recent as r (r.taskId + r.at)}
        <li>
          <span class:urgent={r.urgent}>{recentLine(r)}</span>
          <button class="btn" disabled={busy} onclick={() => dismiss([r])}><BellOff size={14} aria-hidden="true" /> Dismiss</button>
        </li>
      {/each}
    </ul>
    {#if recent.length > 1}
      <button class="btn" disabled={busy} onclick={() => dismiss(recent)}>Dismiss all</button>
    {/if}
    <p class="hint">Dismissing a reminder quiets it on all your devices. Later repeats still come until the job is done.</p>
  </section>
{/if}

<style>
  .recent {
    padding: 14px 16px;
    margin-bottom: 16px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    align-items: flex-start;
  }
  h3 { margin: 0; font-size: 15px; }
  ul { list-style: none; margin: 0; padding: 0; width: 100%; display: flex; flex-direction: column; gap: 6px; }
  li { display: flex; gap: 10px; align-items: center; justify-content: space-between; flex-wrap: wrap; }
  li span { overflow-wrap: anywhere; }
  .urgent { color: var(--urgent); font-weight: 600; }
  .hint { margin: 0; font-size: 12px; color: var(--muted); }
</style>
