<script lang="ts">
  import { onMount } from 'svelte'
  import { getVersion } from '@tauri-apps/api/app'
  import { api, message, type AiCheck, type AiSent, type AiSettings, type AlarmAccess, type FridayPrompt, type OnDevice, type Page, type ReminderDevice, type ReminderSettings } from './api'
  import { ON_DEVICE_CHOICES, choiceHint, choiceLabel, onDeviceNote } from './reminders'
  import { ai } from './ai.svelte'
  import { fullTime } from './workLog'
  import { app, recentErrors } from './state.svelte'
  import { prefs } from './prefs.svelte'
  import ThemeControls from './ThemeControls.svelte'
  import BackupsPanel from './BackupsPanel.svelte'
  import UpdatesPanel from './UpdatesPanel.svelte'
  import SyncPanel from './SyncPanel.svelte'
  import icalLicense from './licenses/ical-js-MPL-2.0.txt?raw'
  import lucideLicense from './licenses/lucide-ISC.txt?raw'

  let { alarms, onAlarms }: { alarms: AlarmAccess | null; onAlarms: () => void } = $props()

  let s = $state<ReminderSettings | null>(null)
  let saved = $state<ReminderSettings | null>(null)
  let autostart = $state<boolean | null>(null)
  let friday = $state<FridayPrompt | null>(null)
  let onDevice = $state<ReminderDevice | null>(null)
  const phone = $derived(app.status?.platform === 'android')
  let key = $state('')
  let version = $state('')
  let error = $state('')

  const hhmm = (t: string) => t.slice(0, 5)
  const dirty = $derived(JSON.stringify(s) !== JSON.stringify(saved))
  const where: Record<string, string> = {
    keyring: "your computer's password store (the system keyring)",
    file: 'a private file next to your data, because no system keyring was found',
    androidKeystore: "the phone's secure key store (Android Keystore)",
  }

  onMount(async () => {
    try {
      s = await api.settings()
      saved = $state.snapshot(s)
      friday = await api.fridayPrompt()
      onDevice = await api.reminderDevice()
      version = await getVersion()
      if (app.status?.platform !== 'android') autostart = await api.autostart()
    } catch (e) {
      error = message(e)
    }
  })

  async function saveReminders() {
    if (!s) return
    // jiff reads "08:00:00"; the time input gives "08:00".
    const out = { ...s, workStart: hhmm(s.workStart) + ':00', workEnd: hhmm(s.workEnd) + ':00' }
    try {
      await api.setSettings(out)
      saved = $state.snapshot(s)
      app.say('Reminder settings saved.')
    } catch (e) {
      app.say(message(e), { error: true })
    }
  }

  // Kept on this device only. Saved as soon as it changes.
  async function saveOnDevice(rule: OnDevice) {
    try {
      await api.setReminderDevice(rule)
      onDevice = await api.reminderDevice()
      app.say(`Remind on this device: ${ON_DEVICE_CHOICES.find((c) => c.value === rule)?.label}.`)
    } catch (e) {
      app.say(message(e), { error: true })
    }
  }

  // Off by default. Saved as soon as it changes.
  async function saveFriday(next: FridayPrompt) {
    const out = { on: next.on, at: fullTime(next.at) }
    try {
      await api.setFridayPrompt(out)
      friday = out
      app.say(out.on ? `Friday reminder on, at ${out.at.slice(0, 5)}.` : 'Friday reminder off.')
    } catch (e) {
      app.say(message(e), { error: true })
    }
  }

  async function setAutostart(on: boolean) {
    try {
      await api.setAutostart(on)
      autostart = await api.autostart()
    } catch (e) {
      app.say(message(e), { error: true })
    }
  }

  // Opens GitHub in the browser with the details filled in. Nothing is sent
  // until you press Submit there, and no job text is included.
  async function report(page: Page) {
    try {
      await api.openPage(page, { theme: prefs.theme, motion: prefs.motion, errors: recentErrors().join('\n') })
    } catch (e) {
      app.say(message(e), { error: true })
    }
  }

  async function showKey() {
    try {
      key = await api.recoveryKey()
    } catch (e) {
      app.say(message(e), { error: true })
    }
  }

  // AI help: desktop only, off by default. Saved as soon as it changes.
  let found = $state<AiCheck | null>(null)
  let checking = $state(false)
  let sent = $state<AiSent[] | null>(null)
  const actionName: Record<AiSent['action'], string> = { polishStory: 'Polish this story', askEntry: 'Ask me about this (entry)', askStory: 'Ask me about this (story)' }

  async function saveAi(next: AiSettings) {
    const was = ai.help?.settings.enabled
    try {
      const out = await api.setAiHelp(next)
      if (ai.help) ai.help.settings = out
      if (out.enabled !== was) app.say(out.enabled ? 'AI help on. Nothing is sent until you press Send in a preview.' : 'AI help off. No AI buttons show now.')
      if (out.enabled) void checkAi()
    } catch (e) {
      app.say(message(e), { error: true })
    }
  }

  async function checkAi() {
    checking = true
    try {
      found = await api.aiCheck()
    } catch (e) {
      app.say(message(e), { error: true })
    } finally {
      checking = false
    }
  }
  $effect(() => { if (ai.on && !found) void checkAi() })

  async function showSent() {
    try {
      sent = await api.aiSentLog()
    } catch (e) {
      app.say(message(e), { error: true })
    }
  }

  async function clearSent() {
    try {
      await api.clearAiSentLog()
      sent = []
      app.say('What was sent: cleared.')
    } catch (e) {
      app.say(message(e), { error: true })
    }
  }

  const num = (v: unknown, min: number, max: number) => Math.min(max, Math.max(min, Math.round(Number(v) || min)))
</script>

<h1>Settings</h1>
{#if error}<p class="error">{error}</p>{/if}

<section class="card">
  <h2>Reminders</h2>
  <p class="muted">
    Sachiva reminds you before a deadline, when it is due, and again until the job is done. These settings decide how
    often.
  </p>
  {#if s}
    <div class="grid">
      <label class="field">
        Repeat overdue jobs every (minutes)
        <input type="number" min="1" max="1440" bind:value={() => s!.repeatEveryMin, (v) => (s!.repeatEveryMin = num(v, 1, 1440))} />
        <span class="hint">Also used for jobs waiting on someone once it is time to chase.</span>
      </label>
      <label class="field">
        Repeat urgent jobs every (minutes)
        <input type="number" min="1" max="1440" bind:value={() => s!.urgentEveryMin, (v) => (s!.urgentEveryMin = num(v, 1, 1440))} />
        <span class="hint">Urgent jobs repeat from the heads-up until you act on them.</span>
      </label>
      <label class="field">
        A job is urgent from score
        <input type="number" min="1" max="99" bind:value={() => s!.urgentScore, (v) => (s!.urgentScore = num(v, 1, 99))} />
        <span class="hint">The score runs from 0 to 99. The default, 85, is roughly "important and due within hours".</span>
      </label>
      <label class="field">
        Quiet after an edit (minutes)
        <input
          type="number"
          min="0"
          max="1440"
          bind:value={() => s!.quietAfterEditMin, (v) => (s!.quietAfterEditMin = num(v, 0, 1440))}
        />
        <span class="hint">No reminder for a job you have just added or changed.</span>
      </label>
      <label class="field">
        Working day starts
        <input type="time" bind:value={() => hhmm(s!.workStart), (v) => (s!.workStart = v)} />
      </label>
      <label class="field">
        Working day ends
        <input type="time" bind:value={() => hhmm(s!.workEnd), (v) => (s!.workEnd = v)} />
      </label>
    </div>
    <label class="check-row">
      <input type="checkbox" bind:checked={s.weekends} />
      Repeat reminders at weekends too
    </label>
    <p class="hint">
      Repeats only come in working hours. The first heads-up and the "due now" reminder always come, at any hour, because
      you set those times yourself.
    </p>
    <button class="btn p" disabled={!dirty} onclick={saveReminders}>Save reminder settings</button>
  {/if}
  {#if onDevice}
    {@const d = onDevice}
    {@const note = onDeviceNote(d)}
    <fieldset class="on-device">
      <legend>Remind on this device</legend>
      <p class="hint">
        With Sachiva on more than one device, choose where reminders come. This choice stays on this device. Whatever
        you choose, a reminder you finish, snooze or dismiss on one device goes quiet on all of them.
      </p>
      {#each ON_DEVICE_CHOICES as c (c.value)}
        <label class="check-row choice">
          <input type="radio" name="on-device" value={c.value} checked={d.rule === c.value} onchange={() => saveOnDevice(c.value)} />
          <span><b>{choiceLabel(c, d, phone)}</b><span class="hint">{choiceHint(c, phone)}</span></span>
        </label>
      {/each}
      {#if note}<p class="hint warn" role="status">{note}</p>{/if}
    </fieldset>
  {/if}
</section>

{#if alarms}
  <section class="card">
    <h2>Alarms on this phone</h2>
    <p class="muted">
      Android can hold reminders back to save battery. For reminders on time, Sachiva needs both of these. Reminders are
      planned three days ahead; open Sachiva at least every few days to keep them coming.
    </p>
    <div class="status">
      <span class="pill {alarms.exact ? '' : 'bad'}">{alarms.exact ? 'Allowed' : 'Not allowed'}</span>
      <span>Exact alarms: reminders at the minute you set.</span>
      {#if !alarms.exact}
        <button class="btn" onclick={() => api.openAlarmSettings().finally(onAlarms)}>Allow</button>
      {/if}
    </div>
    <div class="status">
      <span class="pill {alarms.batteryUnrestricted ? '' : 'warn'}"
        >{alarms.batteryUnrestricted ? 'Unrestricted' : 'Restricted'}</span
      >
      <span>Battery use: some phones delay or drop reminders when this is restricted.</span>
      {#if !alarms.batteryUnrestricted}
        <button class="btn" onclick={() => api.openBatterySettings().finally(onAlarms)}>Change</button>
      {/if}
    </div>
  </section>
{/if}

<section class="card">
  <h2>Work log</h2>
  <p class="muted">An optional reminder at the end of the week. It never adds anything to your log, and there is no email.</p>
  {#if friday}
    <label class="check-row">
      <input type="checkbox" checked={friday.on} onchange={(e) => saveFriday({ ...friday!, on: e.currentTarget.checked })} />
      Remind me on Fridays to log what I finished
    </label>
    <label class="field">
      Time on Friday
      <input type="time" value={friday.at.slice(0, 5)} disabled={!friday.on}
        onchange={(e) => saveFriday({ ...friday!, at: e.currentTarget.value })} />
      <span class="hint">Tapping it opens the Work log. It mentions any finished work waiting under Add to log?</span>
    </label>
  {/if}
</section>

{#if ai.help?.available}
  {@const a = ai.help.settings}
  <section class="card">
    <h2>AI help</h2>
    <p class="muted">
      Optional, and off unless you turn it on. When on, Polish this story and Ask me about this appear in the Work log.
      Each time, you see exactly what will be sent first, with names and numbers masked, and nothing goes until you press
      Send. Sachiva stores no API keys.
    </p>
    <label class="check-row">
      <input type="checkbox" checked={a.enabled} onchange={(e) => saveAi({ ...a, enabled: e.currentTarget.checked })} />
      Use AI help
    </label>
    {#if a.enabled}
      <fieldset class="choices">
        <legend>Which AI</legend>
        <label class="check-row">
          <input type="radio" name="ai-provider" checked={a.provider === 'claudeCode'} onchange={() => saveAi({ ...a, provider: 'claudeCode' })} />
          My Claude Code (claude -p)
        </label>
        <span class="hint">Runs the Claude Code already on this computer, signed in as you. Text goes to Anthropic under your own account.</span>
        <label class="check-row">
          <input type="radio" name="ai-provider" checked={a.provider === 'ollama'} onchange={() => saveAi({ ...a, provider: 'ollama' })} />
          Local Ollama
        </label>
        <span class="hint">Runs a model on this computer. Nothing leaves it.</span>
      </fieldset>
      {#if a.provider === 'ollama'}
        <div class="grid">
          <label class="field">
            Model
            {#if found?.ollama.models.length}
              <select value={a.ollamaModel} onchange={(e) => saveAi({ ...a, ollamaModel: e.currentTarget.value })}>
                <option value="">Choose a model…</option>
                {#each found.ollama.models as m (m)}<option value={m}>{m}</option>{/each}
              </select>
            {:else}
              <input value={a.ollamaModel} maxlength="100" placeholder="e.g. llama3.2:3b" onchange={(e) => saveAi({ ...a, ollamaModel: e.currentTarget.value.trim() })} />
            {/if}
          </label>
          <label class="field">
            Address
            <input value={a.ollamaHost} maxlength="60" onchange={(e) => saveAi({ ...a, ollamaHost: e.currentTarget.value.trim() })} />
            <span class="hint">Only this computer (127.0.0.1) is allowed.</span>
          </label>
        </div>
      {/if}
      <label class="field">
        Give up after (seconds)
        <input type="number" min="10" max="600" value={a.timeoutSecs} onchange={(e) => saveAi({ ...a, timeoutSecs: num(e.currentTarget.value, 10, 600) })} />
      </label>
      <div class="status" role="status">
        {#if checking}
          <span class="muted">Checking…</span>
        {:else if found}
          {@const f = a.provider === 'ollama' ? found.ollama : found.claude}
          <span class:error={!f.ready}>{f.message}</span>
        {/if}
        <button class="btn" disabled={checking} onclick={checkAi}>Check again</button>
      </div>
    {/if}
    <h3>What was sent</h3>
    {#if sent === null}
      <button class="btn" onclick={showSent}>Show what was sent</button>
    {:else if !sent.length}
      <p class="muted">Nothing has been sent.</p>
    {:else}
      <ul class="sent-log">
        {#each sent as x, i (i)}
          <li>
            <div class="muted hint">{new Date(x.at).toLocaleString()} · {actionName[x.action]} · {x.provider === 'ollama' ? 'Local Ollama' : 'Claude Code'} ({x.model})</div>
            <pre>{x.message}</pre>
          </li>
        {/each}
      </ul>
      <button class="btn" onclick={clearSent}>Clear this list</button>
    {/if}
  </section>
{/if}

<section class="card">
  <h2>Look</h2>
  <ThemeControls />
</section>

<section class="card">
  <h2>Your data</h2>
  <p class="muted">
    Your data is kept in an encrypted database on this device. Nothing is sent anywhere unless you share your work log
    (Work log › Share) or sign in to Sync below, which keeps your records on your other devices, end to end encrypted. The
    key that opens it is kept in
    {app.status?.keyStorage ? where[app.status.keyStorage] : 'a safe place on this device'}.
  </p>

  <h3>Recovery key</h3>
  <p class="hint">
    If this device's key store breaks, the recovery key is the only way to open your data and your backups. Keep it on
    paper, away from the device.
  </p>
  {#if key}
    <code class="key">{key}</code>
    <button class="btn" onclick={() => (key = '')}>Hide</button>
  {:else}
    <button class="btn" onclick={showKey}>Show recovery key</button>
  {/if}

  <BackupsPanel />

  <h3>Deleted jobs</h3>
  <p class="hint">Deleted jobs stay in the trash for 30 days, so you can restore them from Tasks, then go for good.</p>
</section>

<SyncPanel />

<UpdatesPanel />

<section class="card">
  <h2>Help and feedback</h2>
  <p class="muted">
    These open a form on GitHub in your browser, with Sachiva's version, your system, your look settings and the last
    three error messages filled in. No job text is included. Nothing is sent until you press Submit there, and you can
    edit everything first. You need a free GitHub account.
  </p>
  <div class="row">
    <button class="btn" onclick={() => report('bug')}>Report a problem</button>
    <button class="btn" onclick={() => report('idea')}>Suggest a feature</button>
  </div>
</section>

<section class="card">
  <h2>About</h2>
  <p class="muted">Sachiva {version}. Free and open source under the MIT licence.</p>
  <details><summary>Third-party licences</summary><p>Calendar import uses ical.js 2.2.1, licensed under MPL 2.0. Source: https://github.com/kewisch/ical.js/tree/v2.2.1</p><pre class="license">{icalLicense}</pre><p>Icons use Lucide, licensed under ISC.</p><pre class="license">{lucideLicense}</pre></details>
  {#if autostart !== null}
    <label class="check-row">
      <input type="checkbox" checked={autostart} onchange={(e) => setAutostart(e.currentTarget.checked)} />
      Start Sachiva with the computer
    </label>
    <p class="hint">
      Sachiva keeps running in the tray, so reminders arrive with the window closed. If it does not start with the
      computer, reminders only come after you open it. Quit from the tray icon to stop it.
    </p>
  {/if}
</section>

<style>
  .license { white-space: pre-wrap; overflow-wrap: anywhere; max-height: 260px; overflow-y: auto; font-size: 11px; }
  section {
    padding: 18px 20px;
    margin-top: 16px;
    max-width: 860px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    align-items: flex-start;
  }
  section h3 {
    margin-top: 8px;
  }
  .grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 14px;
    width: 100%;
  }
  .hint {
    font-size: 12px;
    font-weight: 400;
    color: var(--muted);
  }
  .check-row {
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .status {
    display: flex;
    gap: 10px;
    align-items: center;
    flex-wrap: wrap;
  }
  .key {
    font-size: 15px;
    letter-spacing: 0.04em;
    padding: 10px 12px;
    border-radius: 10px;
    background: var(--panel2);
    border: 1px solid var(--line);
    overflow-wrap: anywhere;
    user-select: all;
  }
  code {
    font-size: 12px;
    overflow-wrap: anywhere;
  }
  .row {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
  }
  .error {
    color: var(--urgent);
  }
  .choices {
    border: 0;
    padding: 0;
    margin: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .choices legend {
    margin-bottom: 6px;
  }
  .choices .hint {
    margin: 0 0 6px 26px;
  }
  .on-device {
    border: 0;
    padding: 0;
    margin: 8px 0 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .on-device legend {
    font-weight: 600;
    margin-bottom: 4px;
  }
  .on-device .choice {
    align-items: flex-start;
  }
  .on-device .choice > span {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .on-device .warn {
    color: var(--urgent);
  }
  .sent-log {
    list-style: none;
    padding: 0;
    margin: 0;
    width: 100%;
    display: flex;
    flex-direction: column;
    gap: 8px;
    max-height: 360px;
    overflow-y: auto;
  }
  .sent-log pre {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    margin: 4px 0 0;
    padding: 8px 10px;
    border-radius: 10px;
    background: var(--panel2);
    border: 1px solid var(--line);
    font-size: 12px;
  }
  @media (max-width: 760px) {
    .grid {
      grid-template-columns: 1fr;
    }
  }
</style>
