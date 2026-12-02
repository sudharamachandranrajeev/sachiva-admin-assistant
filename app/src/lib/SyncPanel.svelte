<script lang="ts">
  import { onMount } from 'svelte'
  import { api, message, type Replaced, type SyncStatus } from './api'
  import { app } from './state.svelte'
  import { replacedCount, replacedFrom, replacedName } from './sync'

  // Settings > Sync: a Brahma account keeps the shared work log up to date
  // for Udyoga and Vidya on your other devices. Only that one row syncs;
  // your jobs, clinic records and settings stay on this device.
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

  onMount(() => {
    api.syncStatus().then((s) => (status = s)).catch((e) => (error = message(e)))
  })
  $effect(() => {
    void app.version
    void status?.lastSync
    api.syncReplaced().then((r) => (replaced = r), () => (replaced = []))
  })

  // While the other device is asked to approve, look every few seconds.
  $effect(() => {
    if (!status?.joinCode) return
    const h = setInterval(() => {
      api.syncJoinCheck().then((s) => (status = s)).catch((e) => (error = message(e)))
    }, 3000)
    return () => clearInterval(h)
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
      if (status.signedIn && !status.needsRecovery) app.say('Signed in. The work log syncs from now on.')
    })
  const unlock = () =>
    run(async () => {
      status = await api.syncRecovery(recovery.trim())
      recovery = ''
      app.say('Signed in. The work log syncs from now on.')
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
  const signOut = () =>
    run(async () => {
      status = await api.syncSignOut()
      app.say('Signed out on this device. Your account and other devices keep their copy.')
    })
</script>

<section class="card">
  <h2>Sync</h2>
  <p class="muted">
    Brahma sync keeps the work log you share with Udyoga and Vidya up to date on your other devices, end to end
    encrypted. Only that one shared log syncs: your jobs, clinic records and settings stay on this device. It is off until
    you sign in.
  </p>

  {#if !status}
    <p class="hint">Reading…</p>
  {:else if status.signedIn}
    <p>
      Signed in as <b>{status.email ?? 'your account'}</b>{#if status.server}{' '}on <code>{status.server}</code>{/if}.
    </p>
    <p class="hint">
      Last synced: {when(status.lastSync)}{#if status.pending}{' · '}{status.pending} waiting to send{/if}. Sachiva syncs a
      few seconds after the log changes and when it opens.
    </p>
    {#if status.replaced || status.clashes}
      <p class="badges">
        {#if status.replaced}<span class="badge">{replacedCount(status.replaced)}</span>{/if}
        {#if status.clashes}<span class="badge red">{status.clashes} booking {status.clashes === 1 ? 'clash' : 'clashes'} to check</span>{/if}
      </p>
    {/if}
    {#if status.lastError}<p class="error" role="alert">{status.lastError}</p>{/if}
    <div class="row">
      <button class="btn p" disabled={busy} onclick={syncNow}>Sync now</button>
      <button class="btn" disabled={busy} onclick={signOut}>Sign out</button>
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
      <b>Approve this device on your other one</b>
      <p class="hint">Check that the other device shows this code, then approve it there. Sachiva signs in by itself.</p>
      <code class="code">{status.joinCode}</code>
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
          On a device that is already signed in, open its Brahma pairing link (or the link inside its QR code) and paste
          it here. That device then approves this one; no password is typed here.
        </p>
        <input bind:value={link} placeholder="Pairing link" autocomplete="off" />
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
  .name { overflow-wrap: anywhere; }
</style>
