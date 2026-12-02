<script lang="ts">
  import { api, message } from './api'
  import { app } from './state.svelte'
  import { updates } from './updates.svelte'
  import { versionNotice } from './sync'

  // Records from a newer Sachiva wait here, or the account asks for a newer
  // one: say so calmly and offer the usual update check. With updates
  // turned off, only point to the download page.
  const text = $derived(versionNotice(app.sync))
  const off = $derived(updates.status?.mode === 'off')
  let busy = $state(false)

  async function update() {
    busy = true
    try {
      if (!updates.status) await updates.load()
      if (updates.status?.mode === 'off') {
        await api.openPage('releases')
      } else {
        updates.dismissed = false
        await updates.check()
      }
    } catch (e) {
      app.say(message(e), { error: true })
    } finally {
      busy = false
    }
  }
</script>

{#if text}
  <div class="card notice" role="status">
    <span>{text}</span>
    <button class="btn" disabled={busy} onclick={update}>{off ? 'Open the download page' : 'Check for updates'}</button>
  </div>
{/if}

<style>
  .notice {
    width: 100%;
    margin-top: 14px;
    padding: 12px 16px;
    display: flex;
    gap: 10px;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    border-left: 4px solid var(--accent);
    font-size: 13px;
  }
  .notice span { flex: 1; min-width: 200px; }
</style>
