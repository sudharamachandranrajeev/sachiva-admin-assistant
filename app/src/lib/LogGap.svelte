<script lang="ts">
  import Lightbulb from '@lucide/svelte/icons/lightbulb'
  import { api, message, type LogGap } from './api'
  import { app } from './state.svelte'

  // One quiet suggestion at most: a skill or KSF dimension with nothing
  // logged in 90 days. No badge and no count. Dismiss hides it for 30 days;
  // tapping it shows your entries about it and puts the cursor in Log done.
  let { onOpen }: { onOpen: (gap: LogGap) => void } = $props()
  let gap = $state<LogGap | null>(null)
  let busy = $state(false)

  $effect(() => {
    void app.version
    api.workLogAchievements().then((a) => (gap = a.gap)).catch(() => (gap = null))
  })

  async function dismiss() {
    if (!gap || busy) return
    busy = true
    try {
      await api.snoozeWorkLogGap(gap.id)
      gap = null
      app.say('Hidden for 30 days.', { undo: true })
    } catch (e) {
      app.say(message(e), { error: true })
    } finally {
      busy = false
    }
  }
</script>

{#if gap}
  <aside class="card gap" aria-label="A suggestion">
    <Lightbulb size={16} aria-hidden="true" />
    <button class="text" onclick={() => gap && onOpen(gap)}>{gap.text}</button>
    <button class="btn" disabled={busy} onclick={dismiss}>Dismiss</button>
  </aside>
{/if}

<style>
  .gap {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 12px 10px 14px;
    margin-top: 10px;
    background: var(--panel2);
    box-shadow: none;
  }
  .gap :global(svg) { color: var(--muted); flex: none; }
  .text {
    flex: 1 1 auto;
    min-width: 0;
    min-height: 32px;
    text-align: left;
    color: var(--ink);
    font-size: 14px;
    overflow-wrap: anywhere;
    cursor: pointer;
  }
  .text:hover { text-decoration: underline; text-underline-offset: 3px; }
  .btn { flex: none; }
  @media (max-width: 760px) {
    .gap { flex-wrap: wrap; }
    .text { flex-basis: calc(100% - 30px); }
    .btn { margin-left: auto; }
  }
</style>
