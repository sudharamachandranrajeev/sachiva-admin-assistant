<script lang="ts">
  import Copy from '@lucide/svelte/icons/copy'
  import Trash from '@lucide/svelte/icons/trash-2'
  import X from '@lucide/svelte/icons/x'
  import Sparkles from '@lucide/svelte/icons/sparkles'
  import { api, message, type AiQuestion, type AiSuggestion, type Located, type LogChoice, type Sentence, type Story, type StoryAnswer, type StoryPart, type WorkLogCatalogue, type WorkLogEntry } from './api'
  import { app } from './state.svelte'
  import { ai } from './ai.svelte'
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

  async function save(choice: LogChoice = 'check'): Promise<boolean> {
    if (!draft || busy) return false
    busy = true
    try {
      const out = await api.saveWorkLogStory($state.snapshot(draft) as Story, choice)
      if (!out.value) { findings = out.findings; return false }
      findings = []
      pending = null
      app.say(out.value.confirmed && !open?.confirmed ? 'Story confirmed.' : 'Story saved.', { undo: true })
      return true
    } catch (e) {
      app.say(message(e), { error: true })
      return false
    } finally {
      busy = false
    }
  }

  async function answer(question: string, a: StoryAnswer, choice: LogChoice = 'check') {
    if (!open || busy) return
    busy = true
    try {
      const out = await api.answerWorkLogStory(open.id, open.revision, question, a, choice)
      if (!out.value) { findings = out.findings; pending = { kind: 'answer', question, a }; return }
      findings = []
      pending = null
      app.say('Answer added. Read it through, then confirm the story.', { undo: true })
    } catch (e) {
      app.say(message(e), { error: true })
    } finally {
      busy = false
    }
  }
  // An answer or polished part the checker held back, to retry with Mask
  // or Keep. Otherwise a held save is retried.
  let pending = $state<{ kind: 'answer'; question: string; a: StoryAnswer } | { kind: 'polish'; part: StoryPart } | null>(null)
  function retry(choice: LogChoice) {
    if (pending?.kind === 'answer') answer(pending.question, pending.a, choice)
    else if (pending?.kind === 'polish') usePolish(pending.part, choice)
    else save(choice)
  }

  // AI help (only when turned on). Polish: a reworded copy shown beside
  // the original, part by part; nothing changes until you use a part.
  let polish = $state<{ storyId: string; revision: number; suggestion: AiSuggestion; left: StoryPart[] } | null>(null)
  const partLabel = (p: StoryPart) => STORY_PARTS.find((x) => x.id === p)?.label ?? p

  async function startPolish(s: Story) {
    const out = await ai.ask({ kind: 'polishStory', storyId: s.id })
    if (out?.kind !== 'polish') return
    polish = { storyId: out.storyId, revision: out.revision, suggestion: out.suggestion, left: [...out.suggestion.parts] }
    if (!out.suggestion.parts.length) app.say('AI help suggested no changes that passed the checks.')
  }

  function dropPart(part: StoryPart) {
    if (!polish) return
    polish.left = polish.left.filter((p) => p !== part)
    if (!polish.left.length) polish = null
  }

  async function usePolish(part: StoryPart, choice: LogChoice = 'check') {
    if (!polish || busy) return
    busy = true
    try {
      const out = await api.acceptWorkLogPolish(polish.storyId, polish.revision, part, $state.snapshot(polish.suggestion.story[part]) as Sentence[], choice)
      if (!out.value) { findings = out.findings; pending = { kind: 'polish', part }; return }
      findings = []
      pending = null
      polish.revision = out.value.revision
      dropPart(part)
      app.say(`${partLabel(part)} reworded. Read it through, then confirm the story.`, { undo: true })
    } catch (e) {
      app.say(message(e), { error: true })
    } finally {
      busy = false
    }
  }

  // Ask me about this: up to three questions. Your answer is added to the
  // part as your own sentence and saved and checked like any edit.
  let asked = $state<{ storyId: string; questions: AiQuestion[] } | null>(null)
  let askedAnswers = $state<Record<number, string>>({})

  async function startAsk(s: Story) {
    const out = await ai.ask({ kind: 'askStory', storyId: s.id })
    if (out?.kind !== 'questions' || !out.storyId) return
    asked = { storyId: out.storyId, questions: out.questions }
    askedAnswers = {}
  }

  async function addAsked(i: number) {
    const q = asked?.questions[i]
    const text = askedAnswers[i]?.trim()
    if (!draft || !q?.part || !text) return
    draft[q.part] = [...draft[q.part], { text, entryId: null, from: 'you', we: false }]
    if (await save()) dismissAsked(i)
  }

  function dismissAsked(i: number) {
    if (!asked) return
    asked.questions = asked.questions.filter((_, j) => j !== i)
    const next: Record<number, string> = {}
    for (const [k, v] of Object.entries(askedAnswers)) if (+k !== i) next[+k > i ? +k - 1 : +k] = v
    askedAnswers = next
    if (!asked.questions.length) asked = null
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

            {#if ai.on && asked?.storyId === s.id}
              <section class="questions ai" aria-label="Questions from AI help">
                <h3>Questions from AI help</h3>
                <p class="muted hint">Answer in your own words. Only what you type is saved, and it is checked like any edit.</p>
                {#if dirty}<p class="muted hint">Save your edits first, then answer.</p>{/if}
                {#each asked.questions as q, i (q.text)}
                  <div class="q">
                    <label for="aq-{i}">{q.text}</label>
                    <textarea id="aq-{i}" rows="2" maxlength="1000" bind:value={askedAnswers[i]} placeholder="In your own words"></textarea>
                    <div class="row">
                      <button class="btn p" disabled={busy || dirty || !askedAnswers[i]?.trim()} onclick={() => addAsked(i)}>Add to {q.part ? partLabel(q.part) : 'story'}</button>
                      <button class="btn" onclick={() => dismissAsked(i)}>Skip</button>
                    </div>
                  </div>
                {/each}
              </section>
            {/if}

            {#if ai.on && polish?.storyId === s.id}
              <section class="polish" aria-label="Suggested wording from AI help">
                <h3>Suggested wording from AI help</h3>
                <p class="muted hint">
                  Same facts, plainer words. Each sentence still points at your entry. Nothing changes until you use a part,
                  and Undo puts your words back.
                </p>
                {#each polish.left as part (part)}
                  <div class="compare">
                    <b>{partLabel(part)}</b>
                    <div class="cols">
                      <div>
                        <span class="muted hint">Now</span>
                        {#each draft[part] as x, i (i)}<p>{x.text}</p>{:else}<p class="muted">Nothing yet.</p>{/each}
                      </div>
                      <div>
                        <span class="muted hint">Suggested</span>
                        {#each polish.suggestion.story[part] as x, i (i)}<p>{x.text} <span class="muted src">{sourceLabel(x, entries)}</span></p>{/each}
                      </div>
                    </div>
                    <div class="row">
                      <button class="btn p" disabled={busy || dirty} onclick={() => usePolish(part)}>Use this wording</button>
                      <button class="btn" onclick={() => dropPart(part)}>Keep mine</button>
                    </div>
                  </div>
                {/each}
                {#if polish.suggestion.dropped.length}
                  <details>
                    <summary class="hint">{polish.suggestion.dropped.length} suggested {polish.suggestion.dropped.length === 1 ? 'sentence was' : 'sentences were'} left out</summary>
                    <ul class="dropped">{#each polish.suggestion.dropped as d, i (i)}<li>“{d.text}”: {d.why}</li>{/each}</ul>
                  </details>
                {/if}
                <button class="link" onclick={() => (polish = null)}>Discard the suggestion</button>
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
              {#if ai.on}
                <button class="btn" disabled={busy || dirty} title={dirty ? 'Save your edits first' : undefined} onclick={() => startPolish(s)}><Sparkles size={14} aria-hidden="true" /> Polish this story</button>
                <button class="btn" disabled={busy || dirty} title={dirty ? 'Save your edits first' : undefined} onclick={() => startAsk(s)}><Sparkles size={14} aria-hidden="true" /> Ask me about this</button>
              {/if}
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
  .questions.ai { background: var(--accent-soft); border-left-color: var(--accent); }
  .polish { padding: 10px 12px; border-radius: 10px; border: 1px solid var(--line); border-left: 4px solid var(--accent); display: flex; flex-direction: column; gap: 10px; }
  .compare { display: flex; flex-direction: column; gap: 6px; font-size: 14px; }
  .cols { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; }
  .cols > div { padding: 8px 10px; border-radius: 10px; background: var(--panel2); overflow-wrap: anywhere; }
  .cols p { margin: 4px 0; }
  .cols .src { font-size: 11px; display: block; }
  .dropped { margin: 6px 0 0; padding-left: 20px; font-size: 12px; overflow-wrap: anywhere; }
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
    .cols { grid-template-columns: 1fr; }
    .row .btn { flex: 1 1 auto; justify-content: center; }
  }
</style>
