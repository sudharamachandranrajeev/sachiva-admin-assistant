<script lang="ts">
  import { onMount } from 'svelte'
  import { api, message, type Finding, type LogChoice } from './api'
  import { app } from './state.svelte'
  import { draftFromNote, draftFromQuick } from './noteCapture'
  import { fromInput, toInput } from './time'
  import type { PrioritySuggestion } from './api'
  import { priorityLabel, setTaskPriority } from './importance'
  import { doneText } from './workLog'

  // Quick capture: type a title, press Enter. Details can follow later.
  let title = $state('')
  let findings = $state<Finding[]>([])
  let dialog: HTMLDialogElement
  let noteMode = $state(false)
  let note = $state('')
  let reviewed = $state(false)
  let draftTitle = $state('')
  let due = $state<string | null>(null)
  let importance = $state('normal')
  let site = $state('')
  let assumedTime = $state(false)
  let busy = $state(false)
  let suggestion = $state<PrioritySuggestion | null>(null)
  // "done: …" goes to the work log instead of making a job.
  const done = $derived(doneText(title))
  let doneHeld = $state(false)

  onMount(() => dialog.showModal())

  $effect(() => {
    if (noteMode) return
    const text = title
    const h = setTimeout(async () => {
      findings = text.trim() ? await api.check(text).catch(() => []) : []
    }, 250)
    return () => clearTimeout(h)
  })

  async function preview(quick = false) {
    if (quick) { note = title; noteMode = true }
    const source = note
    suggestion = null
    const quickDraft = quick ? draftFromQuick(source) : null
    const draft = quickDraft ?? draftFromNote(source)
    site = quickDraft?.site ?? ''
    draftTitle = draft.title
    due = draft.due
    importance = draft.importance
    const priorityLine = source.match(/(?:^|\n)\s*(?:priority|importance)\s*:\s*(.+)\s*$/im)?.[1]?.trim().toLowerCase()
    const named = app.priorityConfig.levels.find((p) => p.label.toLowerCase() === priorityLine)
    if (named) importance = named.id
    assumedTime = !!due && !draft.dateHadTime
    try {
      const checked = await api.check(source)
      if (note !== source || !noteMode) return
      findings = checked
      reviewed = true
    } catch (e) { app.say(message(e), { error: true }) }
  }

  $effect(() => {
    if (!noteMode || !reviewed) return
    const text = `${note}\n${draftTitle}\n${site}`
    let active = true
    const h = setTimeout(async () => {
      try { const checked = await api.check(text); if (active) findings = checked } catch (e) { if (active) app.say(message(e), { error: true }) }
    }, 250)
    return () => { active = false; clearTimeout(h) }
  })

  $effect(() => {
    if (!noteMode || !reviewed) return
    const text = draftTitle
    let active = true
    const timer = setTimeout(async () => {
      try { const result = await api.suggestPriority(text); if (active) suggestion = result }
      catch { if (active) suggestion = null }
    }, 400)
    return () => { active = false; clearTimeout(timer) }
  })

  async function addNote() {
    if (!draftTitle.trim() || busy) return
    busy = true
    try {
      const task = await api.newTask(draftTitle.trim())
      task.notes = note.trim()
      task.due = due
      setTaskPriority(task, importance)
      task.site = site.trim()
      const saved = await api.saveTask(task)
      await app.refresh()
      app.view = 'dashboard'
      app.capturing = false
      app.say(`Added: ${saved.title}.`, { undo: true })
    } catch (e) { app.say(message(e), { error: true }) }
    finally { busy = false }
  }

  async function logDone(choice: LogChoice = 'check') {
    const words = done ?? ''
    if (!words || busy) {
      if (!words) app.say('Write what you finished after “done:”.')
      return
    }
    busy = true
    try {
      const result = await api.logDone(words, choice)
      if (!result.entry) {
        findings = result.findings
        doneHeld = true
        return
      }
      app.capturing = false
      app.say('Logged in your work log.', { undo: true })
    } catch (e) {
      app.say(message(e), { error: true })
    } finally {
      busy = false
    }
  }

  async function add(details: boolean) {
    const text = title.trim()
    if (!text) return
    if (done !== null) return logDone()
    try {
      const saved = await api.saveTask(await api.newTask(text))
      app.capturing = false
      if (details) app.edit(saved)
      else app.say(`Added: ${saved.title}.`, { undo: true })
    } catch (e) {
      app.say(message(e), { error: true })
    }
  }
</script>

<dialog
  bind:this={dialog}
  aria-label="Quick capture"
  oncancel={(e) => {
    e.preventDefault()
    app.capturing = false
  }}
>
  <div class="mode"><button class="btn" onclick={() => { noteMode = !noteMode; findings = []; reviewed = false }}>{noteMode ? 'Quick capture' : 'Create from a note'}</button></div>
  {#if noteMode}
    <label for="capture-note">Paste a note or message</label>
    <textarea id="capture-note" bind:value={note} maxlength="20000" rows="6" placeholder="Subject: Order supplies&#10;Deadline: Friday 2pm&#10;Priority: high&#10;Details…" oninput={() => { reviewed = false; findings = [] }}></textarea>
    <p class="muted hint">Processed on this device. Use reference codes, not patient details.</p>
    <button class="btn" onclick={() => preview()} disabled={!note.trim()}>Extract details</button>
    {#if reviewed}
      <div class="preview">
        <p>Review the suggested details before adding the job. The full note is kept in its notes.</p>
        <label>Title <input bind:value={draftTitle} maxlength="300" /></label>
        <label>Deadline <input type="datetime-local" value={toInput(due)} onchange={(e) => { due = fromInput(e.currentTarget.value); assumedTime = false }} /></label>
        {#if assumedTime}<p class="muted hint">No time was given; 17:00 is suggested. Please check it.</p>{/if}
        <label>Site <input bind:value={site} maxlength="300" placeholder="Optional" /></label>
        <button class="btn" onclick={() => (app.managingPriorities = true)}>Add or reorder priorities</button>
        <label>Priority <select bind:value={importance}>{#each app.priorityConfig.levels as p (p.id)}<option value={p.id}>{p.label}</option>{/each}</select></label>
        {#if suggestion && suggestion.levelId !== importance}
          <p class="hint">Suggested {priorityLabel(suggestion.levelId, app.priorityConfig)} from {suggestion.examples} similar jobs you reprioritised.
            <button class="btn" onclick={() => (importance = suggestion!.levelId)}>Apply suggestion</button>
          </p>
        {/if}
      </div>
      {#if findings.length}<div class="check" role="status">{#each findings as f, i (i)}<div>“{f.text}”. {f.message}</div>{/each}</div>{/if}
      <div class="row"><button class="btn p" onclick={addNote} disabled={!draftTitle.trim() || busy}>Add to dashboard</button></div>
    {/if}
  {:else}
  <!-- svelte-ignore a11y_autofocus -->
  <input
    bind:value={title}
    autofocus
    maxlength="300"
    placeholder="What needs doing? Press Enter to add."
    oninput={() => (doneHeld = false)}
    onkeydown={(e) => {
      if (e.key === 'Enter') {
        e.preventDefault()
        add(e.shiftKey)
      }
    }}
  />
  {#if findings.length}
    <div class="check" role="status">
      {#each findings as f, i (i)}<div>“{f.text}”. {f.message}</div>{/each}
      {#if doneHeld && done !== null}
        <p class="held">Not logged yet. Mask it to save it with placeholders such as [name], or keep it as typed.</p>
        <div class="row">
          <button class="btn p" disabled={busy} onclick={() => logDone('mask')}>Mask and log</button>
          <button class="btn" disabled={busy} onclick={() => logDone('keep')}>Log as typed</button>
        </div>
      {/if}
    </div>
  {/if}
  {#if done !== null}
    <div class="row">
      <span class="muted">Enter logs it in your work log, not as a job.</span>
      <button class="btn p" onclick={() => logDone()} disabled={!done || busy}>Log done</button>
    </div>
  {:else}
  <div class="row">
    <span class="muted">Enter adds it. Shift + Enter adds it and opens the details. Start with “done:” to log finished work.</span>
    <button class="btn" onclick={() => preview(true)} disabled={!title.trim()}>Interpret &amp; review</button>
    <button class="btn" onclick={() => add(true)} disabled={!title.trim()}>Add with details</button>
    <button class="btn p" onclick={() => add(false)} disabled={!title.trim()}>Add</button>
  </div>
  {/if}
  {/if}
</dialog>

<style>
  dialog {
    margin: 12vh auto auto;
    width: min(640px, calc(100vw - 32px));
    padding: 14px;
    border: 1px solid var(--line);
    border-radius: var(--r);
    background: var(--panel);
    color: var(--ink);
    box-shadow: 0 20px 60px rgba(0, 0, 0, 0.25);
    animation: rise 0.18s ease-out;
  }
  dialog::backdrop {
    background: rgba(10, 25, 22, 0.35);
  }
  @keyframes rise {
    from {
      opacity: 0;
      transform: translateY(-6px);
    }
  }
  .mode { margin-bottom: 12px; }
  label { display: block; margin: 10px 0 4px; }
  textarea, select { width: 100%; }
  .preview { margin-top: 14px; }
  .hint { font-size: 12px; margin: 6px 0; }
  dialog { max-height: 85vh; overflow-y: auto; }
  input {
    font-size: 17px;
    padding: 12px 14px;
  }
  .check {
    margin-top: 10px;
    padding: 10px 12px;
    border-radius: 10px;
    background: var(--warn-soft);
    border-left: 4px solid var(--warn);
    font-size: 13px;
  }
  .row {
    display: flex;
    gap: 8px;
    align-items: center;
    margin-top: 10px;
    flex-wrap: wrap;
  }
  .held { margin: 8px 0 0; }
  .row .muted {
    flex: 1;
    font-size: 12px;
  }
</style>
