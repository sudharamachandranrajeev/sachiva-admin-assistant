<script lang="ts">
  import { onMount } from 'svelte'
  import { ai } from './ai.svelte'

  // Exactly what will be sent, after the checker's mask. Nothing leaves
  // this computer until Send; Stop ends a request that is running.
  let dialog: HTMLDialogElement
  onMount(() => dialog.showModal())
  const p = $derived(ai.preview!)
  let details = $state(false)
</script>

<dialog bind:this={dialog} aria-labelledby="ai-title" oncancel={(e) => { e.preventDefault(); ai.close() }}>
  <h2 id="ai-title">{p.title}: check before sending</h2>
  <p class="muted">
    This is everything that will go to <b>{p.provider}</b> ({p.model}). Details the checker found are already
    replaced with placeholders such as [name]. Nothing is sent until you press Send.
  </p>
  <h3>Your text</h3>
  <pre class="sent" aria-label="Text that will be sent">{p.message}</pre>
  <button class="link" aria-expanded={details} onclick={() => (details = !details)}>{details ? 'Hide' : 'Show'} the instructions sent with it</button>
  {#if details}
    <pre class="sent small" aria-label="Instructions sent with it">{p.system}</pre>
    {#if p.format}<pre class="sent small" aria-label="Answer form">{p.format}</pre>{/if}
  {/if}
  <p class="muted hint">A copy of your text is kept on this computer under Settings, AI help, What was sent.</p>

  {#if ai.error}<p class="error" role="alert">{ai.error}</p>{/if}
  {#if ai.running}<p class="muted" role="status">Waiting for {p.provider}… This can take up to a minute or two.</p>{/if}

  <div class="row actions">
    {#if ai.running}
      <button class="btn" onclick={() => ai.stop()}>Stop</button>
    {:else if ai.error}
      <button class="btn p" onclick={() => ai.close()}>Close</button>
    {:else}
      <button class="btn" onclick={() => ai.close()}>Cancel</button>
      <button class="btn p" onclick={() => ai.send()}>Send</button>
    {/if}
  </div>
</dialog>

<style>
  dialog { margin: auto; width: min(640px, calc(100vw - 32px)); max-height: 85vh; overflow-y: auto; padding: 20px; border: 1px solid var(--line); border-radius: var(--r); background: var(--panel); color: var(--ink); }
  dialog::backdrop { background: rgba(10, 25, 22, 0.4); }
  h2 { margin-top: 0; }
  h3 { margin: 12px 0 6px; font-size: 14px; color: var(--accent); }
  .sent {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    max-height: 260px;
    overflow-y: auto;
    margin: 0;
    padding: 10px 12px;
    border-radius: 10px;
    background: var(--panel2);
    border: 1px solid var(--line);
    font-size: 13px;
  }
  .sent.small { font-size: 11px; margin-top: 6px; }
  .hint { font-size: 12px; }
  .link {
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
  .row { display: flex; gap: 8px; flex-wrap: wrap; justify-content: flex-end; margin-top: 12px; }
  .error { color: var(--urgent); }
</style>
