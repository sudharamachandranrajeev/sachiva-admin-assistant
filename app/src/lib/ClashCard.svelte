<script lang="ts">
  import { api, message, type ClinicClash, type ClashOption } from './api'
  import { app } from './state.svelte'

  // Two devices booked the same slot or reference before they heard of each
  // other. Shown on the clinic screen and the dashboard until someone picks
  // what to keep; Sachiva never settles it on its own.
  let clashes = $state<ClinicClash[]>([])
  let busy = $state(false)

  $effect(() => {
    void app.version
    let active = true
    api.clinicClashes().then((c) => { if (active) clashes = c }, () => { if (active) clashes = [] })
    return () => { active = false }
  })

  async function settle(c: ClinicClash, o: ClashOption) {
    busy = true
    try {
      await api.resolveClinicClash(c.id, o.keep)
      await app.refresh()
      app.say('Booking clash settled.', { undo: true })
    } catch (e) {
      app.say(message(e), { error: true })
      await app.refresh()
    } finally {
      busy = false
    }
  }
</script>

{#each clashes as c (c.id)}
  <section class="card clash" role="alert" aria-labelledby="clash-{c.id}">
    <h2 id="clash-{c.id}">{c.title}</h2>
    {#each c.slots as s (s)}<p class="slot">{s}</p>{/each}
    <ul>{#each c.bookings as b (b)}<li>{b}</li>{/each}</ul>
    <p class="hint">Check your booking system for who really has the slot, then pick what to keep here. You can undo it.</p>
    <div class="row">
      {#each c.options as o (o.label)}
        <button class="btn" disabled={busy} onclick={() => settle(c, o)}>{o.label}</button>
      {/each}
    </div>
  </section>
{/each}

<style>
  .clash {
    padding: 16px 18px;
    margin-bottom: 16px;
    border-left: 4px solid var(--urgent);
    background: var(--urgent-soft);
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  h2 { font-size: 16px; color: var(--urgent); margin: 0; }
  p { margin: 0; }
  .slot { font-weight: 600; }
  ul { margin: 0; padding-left: 18px; display: flex; flex-direction: column; gap: 4px; }
  .hint { font-size: 12px; color: var(--muted); }
  .row { display: flex; gap: 8px; flex-wrap: wrap; }
  .row .btn { white-space: normal; text-align: left; }
</style>
