<script lang="ts">
  import type { Located } from './api'
  import { placeLabel } from './workLog'

  // What the confidentiality checker found, and the same three ways on as
  // Log done: mask it, keep it as typed, or go back and edit.
  let { findings, busy = false, verb = 'save', onMask, onKeep, onEdit }: {
    findings: Located[]
    busy?: boolean
    verb?: string
    onMask: () => void
    onKeep: () => void
    onEdit: () => void
  } = $props()
</script>

{#if findings.length}
  <div class="check" role="status">
    {#each findings as f, i (i)}<div><b>{placeLabel(f.at)}:</b> “{f.text}”. {f.message}</div>{/each}
    <p>Nothing was saved. Mask it to {verb} with placeholders such as [name], or keep it as typed.</p>
    <div class="row">
      <button class="btn p" disabled={busy} onclick={onMask}>Mask and {verb}</button>
      <button class="btn" disabled={busy} onclick={onKeep}>Keep as typed</button>
      <button class="btn" onclick={onEdit}>Edit</button>
    </div>
  </div>
{/if}

<style>
  .check {
    margin-top: 8px;
    padding: 10px 12px;
    border-radius: 10px;
    background: var(--warn-soft);
    border-left: 4px solid var(--warn);
    font-size: 13px;
    overflow-wrap: anywhere;
  }
  .check p { margin: 8px 0 0; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; margin-top: 10px; }
</style>
