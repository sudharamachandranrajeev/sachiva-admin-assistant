<script lang="ts">
  import { onMount } from 'svelte'
  import { api, message, type Replaced, type SyncDevices, type SyncStatus } from './api'
  import { app } from './state.svelte'
  import AddDevice from './AddDevice.svelte'
  import VersionBanner from './VersionBanner.svelte'
  import { TAILSCALE_HELP, checkedText, deviceSeen, replacedCount, replacedFrom, replacedName, syncLine } from './sync'

  // Settings > Sync: a Brahma account keeps every Sachiva record the same
  // on all your devices, end to end encrypted, and the shared work log up
  // to date for Udyoga and Vidya. Settings that belong to one device stay
  // on it.
  let status = $state<SyncStatus | null>(null)
  let how = $state<'signin' | 'link'>('signin')
  let server = $state('')
  let email = $state('')
  let password = $state('')
  let recovery = $state('')
  let link = $state('')
  let busy = $state(false)
  let error = $state('')

  const when = (s: string | null) => (s ? new Date(s).toLocaleString() : 'not yet')

  // Changes a newer edit from another device replaced: never lost silently.
  let replaced = $state<Replaced[]>([])

  // The account's devices, read from the server when the panel opens.
  let devices = $state<SyncDevices | null>(null)
  let naming = $state(false)
  let name = $state('')
  let checked = $state('')
  let clock = $state(new Date())

  onMount(() => {
    api.syncStatus().then((s) => (status = s)).catch((e) => (error = message(e)))
    const t = setInterval(() => (clock = new Date()), 30_000)
    return () => clearInterval(t)
  })
  // Keep the app's status line in step with what this panel learns.
  $effect(() => {
    if (status) app.sync = status
  })
  // Background syncs update the app's copy; show them here too.
  $effect(() => {
    const s = app.sync
    if (s && status && !busy && (s.lastSync !== status.lastSync || s.pending !== status.pending || s.lastError !== status.lastError)) status = s
  })
  $effect(() => {
    if (!status?.signedIn || status.needsRecovery) return
    void status.lastSync
    loadDevices()
  })
  function loadDevices() {
    api.syncDevices().then((d) => (devices = d), () => (devices = null))
  }
  const line = $derived(syncLine(status, clock))
  $effect(() => {
    void app.version
    void status?.lastSync
    api.syncReplaced().then((r) => (replaced = r), () => (replaced = []))
  })

  // While the other device is asked to allow this one, look every 2 seconds.
  $effect(() => {
    if (!status?.joinCode) return
    const h = setInterval(async () => {
      try {
        const s = await api.syncJoinCheck()
        if (s.signedIn && !s.needsChoice) app.say('This device now syncs with your account.')
        status = s
      } catch (e) {
        // Denied, or the code ran out: say why and stop waiting.
        error = message(e)
        status = await api.syncStatus().catch(() => status)
      }
    }, 2000)
    return () => clearInterval(h)
  })

  // A sachiva://pair link the system opened Sachiva with (a phone's camera).
  $effect(() => {
    const opened = app.pairLink
    if (!opened || !status || busy) return
    app.pairLink = null
    if (status.signedIn || status.needsRecovery) {
      error = `This device already syncs as ${status.email ?? 'your account'}. To add another device, scan the code with that device instead.`
      return
    }
    how = 'link'
    link = opened
    useLink()
  })

  async function run(f: () => Promise<void>) {
    busy = true
    error = ''
    try {
      await f()
    } catch (e) {
      error = message(e)
    } finally {
      busy = false
    }
  }

  const signIn = () =>
    run(async () => {
      status = await api.syncSignIn(server.trim(), email.trim(), password)
      password = ''
      if (status.signedIn && !status.needsRecovery && !status.needsChoice) app.say('Signed in. Sachiva syncs from now on.')
    })
  const unlock = () =>
    run(async () => {
      status = await api.syncRecovery(recovery.trim())
      recovery = ''
      if (!status.needsChoice) app.say('Signed in. Sachiva syncs from now on.')
    })
  const useLink = () =>
    run(async () => {
      const done = await api.syncLink(link.trim())
      status = done.view
      link = ''
      if (done.kind === 'setup') {
        server = done.server ?? ''
        how = 'signin'
      } else if (done.kind === 'moved') app.say('Your account moved; Sachiva follows it.')
    })
  const cancelJoin = () => run(async () => { await api.syncCancelJoin(); status = await api.syncStatus() })
  const syncNow = () =>
    run(async () => {
      status = await api.syncNow()
      if (!status.lastError) app.say('Synced.')
    })
  const restore = (r: Replaced) =>
    run(async () => {
      const undo = await api.syncRestoreReplaced(r.table, r.id)
      await app.refresh()
      status = await api.syncStatus()
      app.say(`Restored: ${replacedName(r)}. It goes to your other devices next.`, { undo })
    })
  const dismiss = (r: Replaced) =>
    run(async () => {
      await api.syncDismissReplaced(r.table, r.id)
      replaced = await api.syncReplaced()
      status = await api.syncStatus()
    })
  const start = (how: 'merge' | 'useAccount') =>
    run(async () => {
      status = await api.syncFirst(how)
      await app.refresh()
      if (status.outdated) return
      app.say(how === 'merge' ? 'Synced. Records from both are kept.' : "Synced. This device now has the account's records; a backup of what was here is in Backups.")
    })
  const check = () =>
    run(async () => {
      checked = checkedText(await api.syncCheck())
    })
  const rename = () =>
    run(async () => {
      status = await api.syncRenameDevice(name)
      naming = false
      app.say('Renamed. Your other devices see the new name after the next sync.')
    })
  const tailscale = () =>
    run(async () => {
      if (!(await api.syncOpenTailscale())) error = 'Tailscale is not installed on this phone.'
    })
  const signOut = () =>
    run(async () => {
      status = await api.syncSignOut()
      app.say('Signed out on this device. Your account and other devices keep their copy.')
    })
</script>

<section class="card">
  <h2>Sync</h2>
  <p class="muted">
    Brahma sync keeps your jobs, clinic lists, counts, focus time and work log the same on all your devices, end to end
    encrypted: the server cannot read them. It also keeps the work log you share with Udyoga and Vidya up to date. It is off
    until you sign in.
  </p>
  <details class="what">
    <summary>What syncs, and what stays on this device</summary>
    <p class="hint">
      <b>Syncs:</b> jobs (and the trash), templates, waiting lists and their figures, counts, clinic references and cancelled
      slots, focus sessions, priority levels, calendar imports, the work log with its milestones and stories, reminder
      settings, appraisal pack bands and the Friday prompt.
    </p>
    <p class="hint">
      <b>Stays on this device:</b> the look and theme, AI help settings and its sent log, window and tray, starting with the
      computer, updates, undo history, backups, the recovery key and this device's name for itself.
    </p>
  </details>

  {#if !status}
    <p class="hint">Reading…</p>
  {:else if status.signedIn}
    <p>
      Signed in as <b>{status.email ?? 'your account'}</b>{#if status.server}{' '}on <code>{status.server}</code>{/if}.
    </p>
    {#if status.needsChoice}
      <div class="box choice">
        <b>This device already has records</b>
        <p class="hint">Choose once how to start. Nothing has been sent yet.</p>
        <div class="option">
          <button class="btn p" disabled={busy} onclick={() => start('merge')}>Merge (keep both)</button>
          <span class="hint">Keep what is here and add the account's records. Where both have the same record, the account's copy is kept.</span>
        </div>
        <div class="option">
          <button class="btn" disabled={busy} onclick={() => start('useAccount')}>Use the account's data</button>
          <span class="hint">Back up this device first (Settings › Backups), then replace its records with the account's.</span>
        </div>
      </div>
    {/if}
    <VersionBanner />
    {#if line}<p class="line {line.tone}" role="status">{line.text}{#if line.tailscale && app.status?.platform === 'android'}{' '}<button class="link" disabled={busy} onclick={tailscale}>Open Tailscale</button>{/if}</p>{/if}
    <p class="hint">
      Last synced: {when(status.lastSync)}{#if status.pending}{' · '}{status.pending} waiting to send{/if}. Sachiva syncs a
      few seconds after each change, when it opens, when you leave it, and every 15 minutes. Offline, changes are saved here
      and go out once the server answers again.
    </p>
    {#if status.replaced || status.clashes}
      <p class="badges">
        {#if status.replaced}<span class="badge">{replacedCount(status.replaced)}</span>{/if}
        {#if status.clashes}<span class="badge red">{status.clashes} booking {status.clashes === 1 ? 'clash' : 'clashes'} to check</span>{/if}
      </p>
    {/if}
    {#if status.lastError && status.problem === 'error'}<p class="error" role="alert">{status.lastError}</p>{/if}
    <div class="row">
      <button class="btn p" disabled={busy || status.needsChoice} onclick={syncNow}>Sync now</button>
      <button class="btn" disabled={busy} onclick={check}>Check connection</button>
      <button class="btn" disabled={busy} onclick={signOut}>Sign out</button>
    </div>
    {#if checked}<p class="hint" role="status">{checked}</p>{/if}
    {#if !status.needsChoice}<AddDevice onadded={loadDevices} />{/if}

    <div class="box">
      <b>Devices</b>
      {#if devices}
        <ul class="devices">
          {#each devices.devices as d (d.id)}
            <li>
              <div>
                <div class="name">{d.name}{#if d.this}{' '}<span class="badge">this device</span>{/if}</div>
                <div class="hint">{deviceSeen(d, clock)}</div>
              </div>
              {#if d.this && !naming}<button class="btn" disabled={busy} onclick={() => { name = status?.deviceName ?? d.name; naming = true }}>Rename</button>{/if}
            </li>
          {/each}
        </ul>
        {#if devices.others}<p class="hint">Also on this account: {devices.others} {devices.others === 1 ? 'device or app' : 'devices or apps'} without a Sachiva name (Udyoga, Vidya, or a Sachiva not yet updated).</p>{/if}
        {#if !devices.reached}<p class="hint">The server did not answer, so this is the list as this device last saw it.</p>{/if}
      {:else}
        <p class="hint">Reading…</p>
      {/if}
      {#if naming}
        <label class="rename">This device's name
          <input bind:value={name} maxlength="40" autocomplete="off" />
        </label>
        <div class="row">
          <button class="btn p" disabled={busy || !name.trim()} onclick={rename}>Save name</button>
          <button class="btn" disabled={busy} onclick={() => (naming = false)}>Cancel</button>
        </div>
      {/if}
    </div>
  {:else if status.needsRecovery}
    <div class="box">
      <b>Enter your Brahma recovery key</b>
      <p class="hint">
        Signed in as {status.email}. This device needs the account's recovery key once, to open the encrypted data. It is
        kept in this device's key store afterwards.
      </p>
      <input type="password" bind:value={recovery} placeholder="Brahma recovery key" autocomplete="off" />
      <div class="row">
        <button class="btn p" disabled={busy || !recovery.trim()} onclick={unlock}>Continue</button>
        <button class="btn" disabled={busy} onclick={signOut}>Cancel</button>
      </div>
    </div>
  {:else if status.joinCode}
    <div class="box">
      <b>Join from another device</b>
      <p class="hint">Check that the other device shows this code, then allow it there. Sachiva signs in by itself.</p>
      <code class="code" aria-label="Code {status.joinCode.split('').join(' ')}">{status.joinCode}</code>
      <p class="hint" role="status">Waiting for your other device to allow…</p>
      <p class="hint">{TAILSCALE_HELP}</p>
      <div class="row"><button class="btn" disabled={busy} onclick={cancelJoin}>Cancel</button></div>
    </div>
  {:else}
    <div class="tabs" role="tablist" aria-label="How to sign in">
      <button role="tab" aria-selected={how === 'signin'} class:sel={how === 'signin'} onclick={() => (how = 'signin')}>Sign in</button>
      <button role="tab" aria-selected={how === 'link'} class:sel={how === 'link'} onclick={() => (how = 'link')}>Use a link from another device</button>
    </div>
    {#if how === 'signin'}
      <div class="box">
        <label>Server <input bind:value={server} placeholder="https://sync.example.org" autocomplete="url" inputmode="url" /></label>
        <label>Email <input bind:value={email} type="email" autocomplete="username" /></label>
        <label>Password <input bind:value={password} type="password" autocomplete="current-password" /></label>
        <div class="row">
          <button class="btn p" disabled={busy || !server.trim() || !email.trim() || !password} onclick={signIn}>Sign in</button>
        </div>
      </div>
    {:else}
      <div class="box">
        <p class="hint">
          On a device that already syncs, open Settings › Sync › Add a device. On a phone, point the camera app at its code:
          Sachiva opens by itself. On a computer, copy its link and paste it here. That device then allows this one; no
          password is typed here.
        </p>
        <input bind:value={link} placeholder="sachiva://pair?…" autocomplete="off" />
        <p class="hint">{TAILSCALE_HELP}</p>
        <div class="row"><button class="btn p" disabled={busy || !link.trim()} onclick={useLink}>Continue</button></div>
      </div>
    {/if}
  {/if}
  {#if replaced.length}
    <div class="box">
      <b>Changes replaced on another device</b>
      <p class="hint">
        The same record was changed on two devices before they synced. The newer change is in use; the other one is kept
        here. Restore puts it back on every device; Dismiss keeps the newer one.
      </p>
      <ul class="replaced">
        {#each replaced as r (r.table + r.id)}
          <li>
            <div>
              <div class="name">{replacedName(r)}</div>
              <div class="hint">{replacedFrom(r, when)}</div>
              {#if !r.canRestore}<div class="hint">Made by a newer Sachiva. Update this device to restore it.</div>{/if}
            </div>
            <div class="row">
              <button class="btn" disabled={busy || !r.canRestore} onclick={() => restore(r)}>Restore</button>
              <button class="btn" disabled={busy} onclick={() => dismiss(r)}>Dismiss</button>
            </div>
          </li>
        {/each}
      </ul>
    </div>
  {/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
</section>

<style>
  section {
    padding: 18px 20px;
    margin-top: 16px;
    max-width: 860px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    align-items: flex-start;
  }
  p { margin: 0; }
  .hint { font-size: 12px; color: var(--muted); }
  code { font-size: 12px; overflow-wrap: anywhere; }
  .code { font-size: 20px; letter-spacing: 0.15em; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; }
  .box {
    width: 100%;
    padding: 12px 14px;
    border: 1px solid var(--line);
    border-radius: 12px;
    background: var(--panel2);
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .box label { display: flex; flex-direction: column; gap: 4px; font-size: 13px; max-width: 420px; }
  .box input { max-width: 420px; }
  .tabs { width: 100%; display: flex; gap: 4px; border-bottom: 1px solid var(--line); overflow-x: auto; scrollbar-width: none; }
  .tabs button {
    flex: none;
    white-space: nowrap;
    padding: 8px 14px;
    min-height: 40px;
    color: var(--muted);
    font-weight: 600;
    border-bottom: 2px solid transparent;
    margin-bottom: -1px;
  }
  .tabs button.sel { color: var(--accent); border-bottom-color: var(--accent); }
  .error { color: var(--urgent); }
  .badges { display: flex; gap: 6px; flex-wrap: wrap; }
  .badge { font-size: 12px; font-weight: 600; padding: 2px 10px; border-radius: 999px; background: var(--accent-soft); color: var(--accent); }
  .badge.red { background: var(--urgent-soft); color: var(--urgent); }
  .replaced { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; }
  .replaced li { display: flex; gap: 10px; justify-content: space-between; align-items: center; flex-wrap: wrap; padding: 8px 0; border-top: 1px solid var(--line); }
  .replaced li > div:first-child { min-width: 0; flex: 1; }
  .devices { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; }
  .devices li { display: flex; gap: 10px; justify-content: space-between; align-items: center; flex-wrap: wrap; padding: 8px 0; border-top: 1px solid var(--line); }
  .devices li > div:first-child { min-width: 0; flex: 1; }
  .option { display: flex; gap: 10px; align-items: center; flex-wrap: wrap; }
  .option .hint { flex: 1; min-width: 200px; }
  .choice { border-color: var(--accent); }
  .line { font-size: 13px; font-weight: 600; color: var(--muted); }
  .line.ok { color: var(--ok); }
  .line.wait { color: var(--accent); }
  .line.warn { color: var(--urgent); }
  .link { color: var(--accent); text-decoration: underline; font-weight: 600; }
  .what summary { cursor: pointer; font-size: 13px; color: var(--accent); }
  .what p { margin-top: 6px; }
  .rename { display: flex; flex-direction: column; gap: 4px; font-size: 13px; max-width: 420px; }
  .name { overflow-wrap: anywhere; }
</style>
