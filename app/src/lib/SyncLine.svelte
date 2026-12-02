<script lang="ts">
  import RefreshCw from '@lucide/svelte/icons/refresh-cw'
  import { api } from './api'
  import { app } from './state.svelte'
  import { syncLine } from './sync'

  // The compact sync status: "Synced 2 min ago", "3 changes waiting",
  // "Offline: changes are saved here". Nothing before signing in.
  let { now = new Date() }: { now?: Date } = $props()
  const line = $derived(syncLine(app.sync, now))
  const android = $derived(app.status?.platform === 'android')

  async function tailscale() {
    const opened = await api.syncOpenTailscale().catch(() => false)
    if (!opened) app.say('Tailscale is not installed on this phone.', { error: true })
  }
</script>

{#if line}
  <div class="sync-line {line.tone}" role="status">
    <button class="text" onclick={() => (app.view = 'settings')} title="Settings › Sync">
      <RefreshCw size={13} aria-hidden="true" />{line.text}
    </button>
    {#if line.tailscale && android}<button class="open" onclick={tailscale}>Open Tailscale</button>{/if}
  </div>
{/if}

<style>
  .sync-line { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; font-size: 12px; color: var(--muted); }
  .text { display: inline-flex; align-items: center; gap: 6px; text-align: left; color: inherit; min-height: 28px; }
  .text:hover { color: var(--ink); }
  .wait { color: var(--accent); }
  .warn { color: var(--urgent); }
  .open { font-weight: 600; color: var(--accent); text-decoration: underline; min-height: 28px; }
</style>
