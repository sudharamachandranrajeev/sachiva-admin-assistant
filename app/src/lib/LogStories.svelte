<script lang="ts">
  import Copy from '@lucide/svelte/icons/copy'
  import Trash from '@lucide/svelte/icons/trash-2'
  import X from '@lucide/svelte/icons/x'
  import { api, message, type Located, type LogChoice, type Sentence, type Story, type StoryAnswer, type WorkLogCatalogue, type WorkLogEntry } from './api'
  import { app } from './state.svelte'
  import { catalogue } from './LogDone.svelte'
  import CheckHeld from './CheckHeld.svelte'
  import { STORY_PARTS, dayLabel, sourceLabel, storyText, toggle } from './workLog'

  // STAR stories drafted from the log by rules: every sentence shows the
  // entry it came from, empty parts are questions, and "we" waits until you
  // say what you did yourself. Nothing is made up; you edit and confirm.
  let stories = $state<Story[]>([])
  let entries = $state(new Map<string, WorkLogEntry>())
  let names = $state<WorkLogCatalogue | null>(null)
  let loaded = $state(false)
  let error = $state('')

  let draft = $state<Story | null>(null)
  let findings = $state<Located[]>([])
  let answers = $state<Record<string, string>>({})
  let busy = $state(false)
  let addKsf = $state('')

  $effect(() => {
    void app.version
    Promise.all([api.workLogStories(), api.workLog()])
      .then(([s, log]) => {
        stories = s
        entries = new Map(log.map((e) => [e.id, e]))
        loaded = true
        error = ''
      })
      .catch((e) => (error = message(e)))
  })
  $effect(() => { catalogue().then((c) => (names = c)).catch(() => {}) })

  const open = $derived(stories.find((s) => s.id === app.openStory) ?? null)
  // A fresh copy to edit whenever the open story or its saved version changes.
  $effect(() => {
    const s = open
    draft = s ? (structuredClone($state.snapshot(s)) as Story) : null
    findings = []
    answers = {}
    addKsf = ''
  })
  const dirty = $derived(!!draft && !!open && JSON.stringify($state.snapshot(draft)) !== JSON.stringify($state.snapshot(open)))
  const competency = (id: string) => names?.competencies.find((c) => c.id === id)?.label ?? id
  const ksfName = (id: string) => names?.ksf.find((k) => k.id === id)?.label ?? id
  const entryText = (id: string | null) => (id ? entries.get(id)?.text : undefined)

  async function save(choice: LogChoice = 'check') {
    if (!draft || busy) return
    busy = true
    try {
      const out = await api.saveWorkLogStory($state.snapshot(draft) as Story, choice)
      if (!out.value) { findings = out.findings; return }
      findings = []
      app.say(out.value.confirmed && !open?.confirmed ? 'Story confirmed.' : 'Story saved.', { undo: true })
    } catch (e) {
      app.say(message(e), { error: true })
    } finally {
      busy = false
    }
  }

  async function answer(question: string, a: StoryAnswer, choice: LogChoice = 'check') {
    if (!open || busy) return
    busy = true
    try {
      const out = await api.answerWorkLogStory(open.id, open.revision, question, a, choice)
      if (!out.value) { findings = out.findings; pending = { question, a }; return }
      findings = []
      pending = null
      app.say('Answer added. Read it through, then confirm the story.', { undo: true })
    } catch (e) {
      app.say(message(e), { error: true })
    } finally {
      busy = false
    }
  }
  // An answer the checker held back, to retry with Mask or Keep.
  let pending = $state<{ question: string; a: StoryAnswer } | null>(null)
  function retry(choice: LogChoice) {
    if (pending) answer(pending.question, pending.a, choice)
    else save(choice)
  }

  function remove(s: Story) {
    app.act(async () => {
      await api.deleteWorkLogStory(s.id, s.revision)
      app.openStory = null
    }, 'Story deleted.')
  }

  async function copy(s: Story) {
    try {
      await navigator.clipboard.writeText(storyText(s))
      app.say('Story copied.')
    } catch {
      app.say('Copying is not allowed here. Select the text instead.', { error: true })
    }
  }

  function addSentence(part: (typeof STORY_PARTS)[number]['id']) {
    if (!draft) return
    const s: Sentence = { text: '', entryId: null, from: 'you', we: false }
    draft[part] = [...draft[part], s]
  }
</script>

{#if error}<p class="card empty error">{error}</p>{/if}

{#if loaded && !stories.length}
  <p class="card empty muted">No STAR stories yet. In Talk about this, tick your strongest entries and draft one. Sachiva fills in what your log says and asks about the rest.</p>
{/if}

{#if stories.length}
  <ul class="stories" aria-label="STAR stories">
    {#each stories as s (s.id)}
      <li class="card story" class:open={s.id === app.openStory}>
        <button class="head" aria-expanded={s.id === app.openStory} onclick={() => (app.openStory = s.id === app.openStory ? null : s.id)}>
          <b>{s.title}</b>
          <span class="meta">
            <span class="pill" class:ok={s.confirmed}>{s.confirmed ? 'Confirmed' : 'Not yet confirmed'}</span>
            {#if s.questions.length}<span class="pill warn">{s.questions.length} {s.questions.length === 1 ? 'question' : 'questions'}</span>{/if}
            <span class="muted">{s.entryIds.length} {s.entryIds.length === 1 ? 'entry' : 'entries'}</span>
          </span>
        </button>

        {#if s.id === app.openStory && draft && draft.id === s.id}
          <div class="edit">
            <label class="field">
              <span>Title</span>
              <input bind:value={draft.title} maxlength="120" />
            </label>

            {#if s.questions.length}
              <section class="questions" aria-label="Questions">
                <h3>Still to answer</h3>
                {#if dirty}<p class="muted hint">Save your edits first, then answer.</p>{/if}
                {#each s.questions as q (q.id)}
                  <div class="q">
                    <label for="q-{q.id}">{q.text}</label>
                    {#if q.entryId && entryText(q.entryId)}<p class="muted quote">About: “{entryText(q.entryId)}”</p>{/if}
                    <textarea id="q-{q.id}" rows="2" maxlength="1000" bind:value={answers[q.id]} placeholder={q.entryId ? 'For example: I rang the patients and booked them myself.' : 'In your own words'}></textarea>
                    <div class="row">
                      <button class="btn p" disabled={busy || dirty || !answers[q.id]?.trim()} onclick={() => answer(q.id, { kind: 'text', text: answers[q.id] ?? '' })}>Add answer</button>
                      {#if q.entryId}
                        <button class="btn" disabled={busy || dirty} onclick={() => answer(q.id, { kind: 'allMine' })}>I did all of it</button>
                      {/if}
                    </div>
                  </div>
                {/each}
              </section>
            {/if}

            {#each STORY_PARTS as p (p.id)}
              <section class="part" aria-label={p.label}>
                <h3>{p.label}</h3>
                {#if !draft[p.id].length}<p class="muted hint">Nothing yet.</p>{/if}
                {#each draft[p.id] as sentence, i (i)}
                  <div class="sentence">
                    <textarea rows="2" maxlength="1000" aria-label="{p.label}, sentence {i + 1}" bind:value={sentence.text}></textarea>
                    <button class="icon" aria-label="Remove this sentence" title="Remove" onclick={() => draft && (draft[p.id] = draft[p.id].filter((_, j) => j !== i))}><X size={16} /></button>
                    <p class="src muted">
                      {sourceLabel(sentence, entries)}
                      {#if sentence.we}<span class="pill warn">Says “we”: say what you did</span>{/if}
                    </p>
                  </div>
                {/each}
                <button class="link" onclick={() => addSentence(p.id)}>Add a sentence</button>
              </section>
            {/each}

            <fieldset>
              <legend>Skills</legend>
              <div class="chips">
                {#each names?.competencies ?? [] as c (c.id)}
                  <button class="chip" aria-pressed={draft.competencies.includes(c.id)} onclick={() => draft && (draft.competencies = toggle(draft.competencies, c.id))}>{c.label}</button>
                {/each}
              </div>
            </fieldset>
            <fieldset>
              <legend>KSF dimensions</legend>
              <div class="chips">
                {#each draft.ksf as k (k)}
                  <button class="chip on" aria-label="Remove {ksfName(k)}" onclick={() => draft && (draft.ksf = draft.ksf.filter((x) => x !== k))}>{ksfName(k)} <X size={12} aria-hidden="true" /></button>
                {/each}
              </div>
              <select bind:value={addKsf} aria-label="Add a KSF dimension" onchange={() => { if (draft && addKsf && !draft.ksf.includes(addKsf)) draft.ksf = [...draft.ksf, addKsf]; addKsf = '' }}>
                <option value="">Add a KSF dimension</option>
                {#each names?.ksf ?? [] as k (k.id)}{#if !draft.ksf.includes(k.id)}<option value={k.id}>{k.label}</option>{/if}{/each}
              </select>
            </fieldset>

            <label class="confirm">
              <input type="checkbox" bind:checked={draft.confirmed} />
              I have read this through and it is right. Only confirmed stories count as ready.
            </label>

            <CheckHeld {findings} {busy} onMask={() => retry('mask')} onKeep={() => retry('keep')} onEdit={() => { findings = []; pending = null }} />

            <div class="row actions">
              <button class="btn p" disabled={busy || !dirty} onclick={() => save()}>Save</button>
              <button class="btn" onclick={() => copy(s)}><Copy size={14} aria-hidden="true" /> Copy as text</button>
              <button class="btn danger" onclick={() => remove(s)}><Trash size={14} aria-hidden="true" /> Delete</button>
            </div>
            <p class="muted hint">
              From {s.entryIds.map((id) => (entries.get(id) ? dayLabel(entries.get(id)!.day) : 'an entry')).join(', ')}.
              {#if s.competencies.length}Tagged: {s.competencies.map(competency).join(', ')}.{/if}
            </p>
          </div>
        {/if}
      </li>
    {/each}
  </ul>
{/if}

<style>
  .stories { list-style: none; margin: 14px 0 0; padding: 0; display: flex; flex-direction: column; gap: 10px; }
  .story { padding: 0; }
  .head {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 6px;
    width: 100%;
    padding: 12px 16px;
    min-height: 48px;
    text-align: left;
    background: none;
    border: 0;
    color: var(--ink);
    font: inherit;
    cursor: pointer;
  }
  .head b { overflow-wrap: anywhere; }
  .meta { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; font-size: 12px; }
  .pill { font-size: 12px; padding: 1px 8px; border-radius: 99px; background: var(--line); }
  .pill.ok { background: var(--accent-soft); color: var(--accent); }
  .pill.warn { background: var(--warn-soft); }
  .edit { padding: 0 16px 16px; display: flex; flex-direction: column; gap: 14px; border-top: 1px solid var(--line); padding-top: 12px; }
  .field { display: flex; flex-direction: column; gap: 4px; font-size: 13px; }
  .field input, textarea, select { width: 100%; }
  h3 { margin: 0 0 6px; font-size: 14px; color: var(--accent); }
  .questions { padding: 10px 12px; border-radius: 10px; background: var(--warn-soft); border-left: 4px solid var(--warn); }
  .q { display: flex; flex-direction: column; gap: 6px; margin-top: 8px; font-size: 14px; }
  .q label { font-weight: 600; }
  .quote { margin: 0; font-size: 12px; overflow-wrap: anywhere; }
  .part { display: flex; flex-direction: column; gap: 8px; }
  .sentence { display: grid; grid-template-columns: 1fr auto; gap: 4px 6px; align-items: start; }
  .sentence .src { grid-column: 1 / -1; margin: 0; font-size: 12px; display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
  .icon { min-width: 40px; min-height: 40px; display: grid; place-items: center; border: 0; background: none; color: var(--muted); cursor: pointer; border-radius: 10px; }
  .icon:hover { background: var(--line); }
  fieldset { border: 0; padding: 0; margin: 0; display: flex; flex-direction: column; gap: 6px; }
  legend { font-size: 13px; margin-bottom: 6px; }
  .chips { display: flex; flex-wrap: wrap; gap: 6px; }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 12px;
    padding: 3px 10px;
    min-height: 32px;
    border-radius: 99px;
    border: 1px solid var(--line);
    background: var(--panel);
    color: var(--ink);
    cursor: pointer;
  }
  .chip[aria-pressed='true'], .chip.on { background: var(--accent); color: var(--on-accent); border-color: var(--accent); }
  .confirm { display: flex; gap: 10px; align-items: flex-start; font-size: 14px; }
  .confirm input { width: 18px; height: 18px; margin-top: 2px; flex: none; }
  .hint { font-size: 12px; margin: 0; overflow-wrap: anywhere; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; }
  .link {
    align-self: flex-start;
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
  .empty { padding: 16px 18px; margin-top: 14px; }
  .error { color: var(--urgent); }
  @media (max-width: 760px) {
    .row .btn { flex: 1 1 auto; justify-content: center; }
  }
</style>
