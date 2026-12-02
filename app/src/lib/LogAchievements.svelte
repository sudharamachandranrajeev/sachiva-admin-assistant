<script lang="ts">
  import Award from '@lucide/svelte/icons/award'
  import { api, message, type Achievements } from './api'
  import { app } from './state.svelte'
  import { dayLabel, progressPercent } from './workLog'

  // Milestones reached, newest first, each with the entry that reached it,
  // and the nearest few still to come. Totals only: no streaks, and nothing
  // here is ever taken away.
  let data = $state<Achievements | null>(null)
  let error = $state('')

  $effect(() => {
    void app.version
    api.workLogAchievements()
      .then((a) => { data = a; error = '' })
      .catch((e) => (error = message(e)))
  })
</script>

{#if error}<p class="card empty error">{error}</p>{/if}

{#if data}
  {#if data.nextUp.length}
    <section class="card next" aria-label="Next up">
      <h3>Next up</h3>
      <ul>
        {#each data.nextUp as p (p.id)}
          <li>
            <span>{p.text}</span>
            <div class="bar" role="progressbar" aria-label={p.text} aria-valuemin="0" aria-valuemax="100" aria-valuenow={progressPercent(p)}>
              <div style:width="{progressPercent(p)}%"></div>
            </div>
          </li>
        {/each}
      </ul>
    </section>
  {/if}

  <section class="list" aria-label="Milestones reached">
    <h2>Milestones</h2>
    {#if data.unlocked.length}
      <p class="muted note">Saved when you reach them. Archiving or editing an entry later never takes one away.</p>
      <ul>
        {#each data.unlocked as m (m.id)}
          <li class="card milestone">
            <Award size={18} aria-hidden="true" />
            <div class="what">
              <b>{m.title}</b>
              <span class="muted from">{dayLabel(m.day)} · from “{m.entryText}”</span>
            </div>
          </li>
        {/each}
      </ul>
    {:else}
      <p class="card empty muted">No milestones yet. They come from totals, such as your first 10 of something. Missing a day never costs you one.</p>
    {/if}
  </section>
{/if}

<style>
  .next { padding: 14px 16px; margin-top: 14px; }
  .next h3 { margin: 0 0 6px; color: var(--accent); }
  .next ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 10px; }
  .next li { display: flex; flex-direction: column; gap: 5px; font-size: 14px; overflow-wrap: anywhere; }
  .bar { height: 6px; border-radius: 99px; background: var(--line); overflow: hidden; }
  .bar div { height: 100%; border-radius: 99px; background: var(--accent); }
  .list { margin-top: 18px; }
  .list h2 { margin: 0; font-size: 16px; }
  .note { margin: 4px 0 10px; font-size: 12px; }
  .list ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 8px; }
  .milestone { display: flex; gap: 12px; align-items: flex-start; padding: 12px 14px; }
  .milestone :global(svg) { color: var(--accent); flex: none; margin-top: 2px; }
  .what { display: flex; flex-direction: column; gap: 2px; min-width: 0; }
  .what b { overflow-wrap: anywhere; }
  .from { font-size: 12px; overflow-wrap: anywhere; }
  .empty { padding: 16px 18px; margin-top: 10px; }
  .error { color: var(--urgent); }
</style>
