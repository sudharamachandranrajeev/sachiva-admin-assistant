<script lang="ts">
  import Award from '@lucide/svelte/icons/award'
  import { api, message, type Located, type LogChoice, type Talk, type Topics } from './api'
  import { app } from './state.svelte'
  import CheckHeld from './CheckHeld.svelte'
  import { dayLabel, toggle } from './workLog'

  // "Talk about this": for one skill or KSF dimension, your strongest
  // entries first, the totals behind them and the milestones. Pick entries
  // to draft a STAR story from them.
  let topics = $state<Topics | null>(null)
  let topic = $state('')
  let talk = $state<Talk | null>(null)
  let error = $state('')
  let picked = $state<string[]>([])
  let findings = $state<Located[]>([])
  let busy = $state(false)

  $effect(() => {
    void app.version
    api.workLogTopics()
      .then((t) => {
        topics = t
        if (!topic) topic = (t.competencies.find((c) => c.entries > 0) ?? t.competencies[0])?.id ?? ''
      })
      .catch((e) => (error = message(e)))
  })

  $effect(() => {
    void app.version
    const id = topic
    if (!id) return
    let live = true
    api.workLogTalk(id)
      .then((t) => { if (live) { talk = t; error = '' } })
      .catch((e) => { if (live) error = message(e) })
    return () => { live = false }
  })

  $effect(() => {
    void topic
    picked = []
    findings = []
  })

  async function draft(choice: LogChoice = 'check') {
    if (!picked.length || busy) return
    busy = true
    try {
      const out = await api.draftWorkLogStory(picked, choice)
      if (!out.value) { findings = out.findings; return }
      findings = []
      picked = []
      app.openStory = out.value.id
      app.logTab = 'stories'
      app.say('STAR story drafted. Answer its questions, then confirm it.', { undo: true })
    } catch (e) {
      app.say(message(e), { error: true })
    } finally {
      busy = false
    }
  }
</script>

<section class="pick">
  <label>
    <span>Skill or KSF dimension</span>
    <select bind:value={topic} aria-label="Skill or KSF dimension">
      {#if topics}
        <optgroup label="Skills">
          {#each topics.competencies as c (c.id)}<option value={c.id}>{c.label} ({c.entries})</option>{/each}
        </optgroup>
        {#if topics.ksf.length}
          <optgroup label="KSF dimensions">
            {#each topics.ksf as k (k.id)}<option value={k.id}>{k.label} ({k.entries})</option>{/each}
          </optgroup>
        {/if}
      {/if}
    </select>
  </label>
  <p class="muted hint">Strongest first: an outcome, then a number, then how far the work reached, then the newest. Work that did not happen is not counted.</p>
</section>

{#if error}<p class="card empty error">{error}</p>{/if}

{#if talk}
  {#if talk.totals.length}
    <section class="card totals" aria-label="Totals">
      <h3>Totals</h3>
      <ul>{#each talk.totals as t (t)}<li>{t}</li>{/each}</ul>
    </section>
  {/if}

  {#if talk.milestones.length}
    <section class="card miles" aria-label="Milestones">
      <h3>Milestones</h3>
      <ul>
        {#each talk.milestones as m (m.id)}
          <li class:first={m.kind === 'firstCompetency'}>
            <Award size={16} aria-hidden="true" />
            <span><b>{m.title}</b> <span class="muted">· {dayLabel(m.day)} · from “{m.entryText}”</span></span>
          </li>
        {/each}
      </ul>
    </section>
  {/if}

  <section class="list" aria-label="Evidence">
    <h2>Your strongest entries</h2>
    {#if talk.evidence.length}
      <p class="muted note">Tick one or more to draft a STAR story from them.</p>
      <ul>
        {#each talk.evidence as ev (ev.entry.id)}
          <li class="card ev">
            <label class="tick">
              <input type="checkbox" checked={picked.includes(ev.entry.id)} onchange={() => (picked = toggle(picked, ev.entry.id))} aria-label="Use in a STAR story" />
              <span class="body">
                <span class="day">{dayLabel(ev.entry.day)}</span>
                <span class="text">{ev.entry.text}</span>
                {#if ev.why.length}<span class="why">{#each ev.why as w (w)}<span class="pill">{w}</span>{/each}</span>{/if}
              </span>
            </label>
          </li>
        {/each}
      </ul>
      <div class="row sticky">
        <button class="btn p" disabled={!picked.length || busy} onclick={() => draft()}>
          Draft STAR story{picked.length ? ` from ${picked.length} ${picked.length === 1 ? 'entry' : 'entries'}` : ''}
        </button>
      </div>
      <CheckHeld {findings} {busy} verb="draft" onMask={() => draft('mask')} onKeep={() => draft('keep')} onEdit={() => (findings = [])} />
    {:else}
      <p class="card empty muted">Nothing logged for {talk.label} yet. When you log work that shows it, it appears here.</p>
    {/if}
  </section>

  {#if talk.stories.length}
    <section class="list" aria-label="STAR stories">
      <h2>STAR stories</h2>
      <ul>
        {#each talk.stories as s (s.id)}
          <li class="card story">
            <button class="link" onclick={() => { app.openStory = s.id; app.logTab = 'stories' }}>{s.title}</button>
            <span class="pill" class:ok={s.confirmed}>{s.confirmed ? 'Confirmed' : 'Not yet confirmed'}</span>
          </li>
        {/each}
      </ul>
    </section>
  {/if}
{/if}

<style>
  .pick { margin-top: 14px; }
  .pick label { display: flex; flex-direction: column; gap: 4px; font-size: 13px; }
  .pick select { width: 100%; max-width: 480px; }
  .hint { font-size: 12px; margin: 6px 0 0; }
  .card h3 { margin: 0 0 6px; color: var(--accent); font-size: 14px; }
  .totals, .miles { padding: 12px 16px; margin-top: 12px; }
  .totals ul { margin: 0; padding-left: 18px; display: flex; flex-direction: column; gap: 3px; }
  .miles ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 6px; font-size: 13px; }
  .miles li { display: flex; gap: 8px; align-items: flex-start; overflow-wrap: anywhere; }
  .miles li :global(svg) { color: var(--accent); flex: none; margin-top: 2px; }
  .miles li.first b { color: var(--accent); }
  .list { margin-top: 18px; }
  .list h2 { margin: 0; font-size: 16px; }
  .note { margin: 4px 0 10px; font-size: 12px; }
  .list ul { list-style: none; margin: 8px 0 0; padding: 0; display: flex; flex-direction: column; gap: 8px; }
  .ev { padding: 12px 14px; }
  .tick { display: flex; gap: 12px; align-items: flex-start; cursor: pointer; }
  .tick input { margin-top: 3px; width: 18px; height: 18px; flex: none; }
  .body { display: flex; flex-direction: column; gap: 4px; min-width: 0; }
  .day { font-size: 12px; font-weight: 700; color: var(--accent); }
  .text { overflow-wrap: anywhere; white-space: pre-wrap; }
  .why { display: flex; flex-wrap: wrap; gap: 6px; }
  .pill { font-size: 12px; padding: 1px 8px; border-radius: 99px; background: var(--line); }
  .pill.ok { background: var(--accent-soft); color: var(--accent); }
  .story { display: flex; gap: 10px; align-items: center; flex-wrap: wrap; padding: 10px 14px; }
  .link {
    padding: 6px 0;
    min-height: 32px;
    border: 0;
    background: none;
    color: var(--accent);
    font: inherit;
    font-weight: 600;
    text-decoration: underline;
    text-underline-offset: 3px;
    cursor: pointer;
    text-align: left;
    overflow-wrap: anywhere;
  }
  .row { display: flex; gap: 8px; flex-wrap: wrap; margin-top: 10px; }
  .sticky { position: sticky; bottom: calc(8px + env(safe-area-inset-bottom)); }
  .empty { padding: 16px 18px; margin-top: 10px; }
  .error { color: var(--urgent); }
  @media (max-width: 760px) {
    .row .btn { flex: 1 1 auto; justify-content: center; }
  }
</style>
