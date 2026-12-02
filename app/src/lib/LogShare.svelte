<script lang="ts">
  import FolderOpen from '@lucide/svelte/icons/folder-open'
  import Download from '@lucide/svelte/icons/download'
  import { api, message, type ShareStatus, type SyncStatus } from './api'
  import { app } from './state.svelte'

  // Share with Udyoga and Vidya: a file in a folder the user chose, and the
  // Brahma sync row (set up in Settings). Both carry the same message: the
  // last 24 months of the log, masked, checked again before it goes out.
  let share = $state<ShareStatus | null>(null)
  let sync = $state<SyncStatus | null>(null)
  let busy = $state(false)
  let error = $state('')

  $effect(() => {
    void app.version
    api.shareStatus().then((s) => (share = s)).catch((e) => (error = message(e)))
    api.syncStatus().then((s) => (sync = s)).catch(() => (sync = null))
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

  const pick = () => run(async () => { share = await api.sharePickFolder() })
  const writeNow = () =>
    run(async () => {
      share = await api.shareWriteNow()
      app.say('Written for Udyoga and Vidya.')
    })
  const keep = (on: boolean) => run(async () => { share = await api.shareKeepUpToDate(on) })
  const saveCopy = () =>
    run(async () => {
      if (await api.shareSaveCopy()) app.say('Saved. Open it in Udyoga or Vidya, or keep it with your career file.')
    })
  const when = (s: string | null) => (s ? new Date(s).toLocaleString() : 'not yet')
</script>

<section class="block" aria-label="Share with Udyoga and Vidya">
  <h2>Share with Udyoga and Vidya</h2>
  <p class="muted note">
    Udyoga turns your log into CV bullets and interview stories; Vidya suggests what to learn next. They get the last
    24 months: entries, totals, milestones, the gap suggestion and your STAR stories, with names and numbers masked. The
    checker runs over all of it again before anything is written. Your AI help settings and what was sent never go.
  </p>

  {#if share}
    <div class="card pane">
      {#if share.canUseFolder}
        <h3>A file in a folder</h3>
        <p class="hint muted">
          Sachiva writes <code>{share.fileName}</code> into the folder you choose, such as your career file folder or a
          synced one. Udyoga and Vidya read it from there.
        </p>
        <p class="line">
          Folder: {#if share.folder}<code>{share.folder}</code>{:else}<span class="muted">none chosen yet</span>{/if}
        </p>
        <div class="row">
          <button class="btn" disabled={busy} onclick={pick}><FolderOpen size={14} aria-hidden="true" /> {share.folder ? 'Change folder…' : 'Choose folder…'}</button>
          <button class="btn p" disabled={busy || !share.folder} onclick={writeNow}>Write now</button>
        </div>
        <label class="toggle">
          <input type="checkbox" checked={share.keepUpToDate} disabled={busy || !share.folder} onchange={(e) => keep(e.currentTarget.checked)} />
          <span>
            Keep it up to date
            <span class="hint muted">Rewrites the file a few seconds after the log changes. Off until you turn it on.</span>
          </span>
        </label>
        <p class="line muted">Last written: {when(share.lastWritten)}</p>
        {#if share.lastError}<p class="error" role="alert">{share.lastError}</p>{/if}
      {:else}
        <h3>Save a copy</h3>
        <p class="hint muted">
          Save <code>{share.fileName}</code> where you choose, then open it in Udyoga or Vidya. A phone cannot keep a
          copy up to date by itself; Brahma sync can.
        </p>
      {/if}
      <div class="row">
        <button class="btn" class:p={!share.canUseFolder} disabled={busy} onclick={saveCopy}><Download size={14} aria-hidden="true" /> Save a copy…</button>
      </div>
    </div>
  {/if}

  <div class="card pane">
    <h3>Brahma sync</h3>
    {#if sync?.signedIn}
      <p class="line">
        On: signed in as {sync.email ?? 'your account'}. Udyoga and Vidya on your other devices get the log a few seconds
        after it changes. Last synced: {when(sync.lastSync)}.
      </p>
      {#if sync.lastError}<p class="error" role="alert">{sync.lastError}</p>{/if}
    {:else}
      <p class="line muted">Off. Sign in to your Brahma account to keep Udyoga and Vidya up to date on your other devices.</p>
    {/if}
    <div class="row">
      <button class="btn" onclick={() => (app.view = 'settings')}>Open Settings › Sync</button>
    </div>
  </div>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
</section>

<style>
  .block { margin-top: 18px; }
  .block h2 { margin: 0; font-size: 16px; }
  .note { margin: 4px 0 10px; font-size: 12px; }
  .pane { padding: 14px 16px; margin-top: 10px; display: flex; flex-direction: column; gap: 10px; }
  h3 { margin: 0; font-size: 14px; color: var(--accent); }
  .hint { font-size: 12px; margin: 0; }
  .line { margin: 0; font-size: 13px; }
  code { font-size: 12px; overflow-wrap: anywhere; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; }
  .toggle { display: flex; gap: 10px; align-items: flex-start; font-size: 13px; }
  .toggle input { margin-top: 3px; }
  .toggle .hint { display: block; }
  .error { color: var(--urgent); margin: 0; font-size: 13px; }
</style>
