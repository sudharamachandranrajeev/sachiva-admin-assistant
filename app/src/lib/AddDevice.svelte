<script lang="ts">
  import { onDestroy } from 'svelte'
  import { api, message, type AddDevice } from './api'
  import { app } from './state.svelte'
  import { TAILSCALE_HELP, expiresText, secondsLeft } from './sync'

  // Settings › Sync › Add a device, on a device that already syncs: a QR
  // code and link good for 10 minutes. The device that opens it asks to
  // join; both show the same code, and nothing is sent until Allow.
  let { onadded }: { onadded?: () => void } = $props()

  let offer = $state<AddDevice | null>(null)
  let open = $state(false)
  let busy = $state(false)
  let error = $state('')
  let copyFailed = $state(false)
  let deadline = 0
  let left = $state(0)

  function show(o: AddDevice) {
    offer = o
    deadline = Date.now() + o.secondsLeft * 1000
    left = o.secondsLeft
    if (o.step === 'done') onadded?.()
  }

  const live = $derived(offer?.step === 'showing' || offer?.step === 'asked' || offer?.step === 'finishing')

  // Look at the server every 2 seconds while the code is out; count down every second.
  $effect(() => {
    if (!open || !live) return
    let looking = false
    const poll = setInterval(async () => {
      if (looking || busy) return
      looking = true
      try {
        show(await api.syncAddDeviceCheck())
      } catch (e) {
        error = message(e)
      } finally {
        looking = false
      }
    }, 2000)
    const tick = setInterval(() => (left = secondsLeft(deadline)), 1000)
    return () => {
      clearInterval(poll)
      clearInterval(tick)
    }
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

  const start = () =>
    run(async () => {
      open = true
      copyFailed = false
      offer = null
      show(await api.syncAddDevice())
    })
  const answer = (allow: boolean) => run(async () => show(await api.syncAddDeviceAnswer(allow)))
  const close = () =>
    run(async () => {
      open = false
      offer = null
      await api.syncAddDeviceClose()
    })
  async function copy() {
    if (!offer) return
    try {
      await navigator.clipboard.writeText(offer.link)
      copyFailed = false
      app.say('Link copied. It works once, for 10 minutes.')
    } catch {
      copyFailed = true
    }
  }

  // Leaving Settings withdraws the code, unless a device already has its keys.
  onDestroy(() => {
    if (open && offer && (offer.step === 'showing' || offer.step === 'asked')) void api.syncAddDeviceClose().catch(() => {})
  })
</script>

{#if !open}
  <div class="row">
    <button class="btn" disabled={busy} onclick={start}>Add a device</button>
    <span class="hint">Show a code your phone or another computer can join with.</span>
  </div>
{:else}
  <div class="box add" role="region" aria-label="Add a device">
    {#if !offer}
      <b>Add a device</b>
      <p class="hint" role="status">Making a code…</p>
    {:else if offer.step === 'showing'}
      <b>Add a device</b>
      <p class="hint">
        On a phone, point the camera app at this code: Sachiva opens by itself. On a computer, open Sachiva, go to Settings ›
        Sync › Use a link from another device, and paste the link.
      </p>
      <div class="qr" role="img" aria-label="QR code to scan with the new device">{@html offer.qr}</div>
      <div class="row center">
        <button class="btn" onclick={copy}>Copy link</button>
        <span class="hint" aria-live="off">{expiresText(left)}</span>
      </div>
      {#if copyFailed}
        <p class="hint">Could not copy. Select the link and copy it:</p>
        <code class="linktext">{offer.link}</code>
      {/if}
      <p class="hint">You approve the device here before it gets anything.</p>
      <p class="hint">{TAILSCALE_HELP}</p>
      <div class="row"><button class="btn" disabled={busy} onclick={close}>Cancel</button></div>
    {:else if offer.step === 'asked'}
      <b>Let this device in?</b>
      <p>{offer.name} asks to join your sync account.</p>
      <code class="code" aria-label="Code {offer.code.split('').join(' ')}">{offer.code}</code>
      <p class="hint">
        Allow it only if the new device shows the same code. If it does not, deny: someone else may have seen your code.
      </p>
      <div class="row">
        <button class="btn p" disabled={busy} onclick={() => answer(true)}>Allow</button>
        <button class="btn" disabled={busy} onclick={() => answer(false)}>Deny</button>
      </div>
      <span class="hint">{expiresText(left)}</span>
    {:else if offer.step === 'finishing'}
      <b>Let this device in?</b>
      <p class="hint" role="status">Waiting for {offer.name} to finish…</p>
    {:else if offer.step === 'done'}
      <b>Device added</b>
      <p role="status">{offer.name} now syncs with this account.</p>
      <div class="row"><button class="btn p" onclick={() => { open = false; offer = null }}>Done</button></div>
    {:else}
      <b>Add a device</b>
      <p class="error" role="alert">{offer.message}</p>
      <div class="row">
        <button class="btn p" disabled={busy} onclick={start}>New code</button>
        <button class="btn" disabled={busy} onclick={() => { open = false; offer = null }}>Close</button>
      </div>
    {/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}
  </div>
{/if}

<style>
  p { margin: 0; }
  .hint { font-size: 12px; color: var(--muted); }
  .row { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; }
  .center { justify-content: center; }
  .box {
    width: 100%;
    padding: 12px 14px;
    border: 1px solid var(--accent);
    border-radius: 12px;
    background: var(--panel2);
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  /* Always dark on white, whatever the theme: scanners need the contrast. */
  .qr { align-self: center; background: #fff; padding: 8px; border-radius: 8px; width: min(248px, 100%); line-height: 0; }
  .qr :global(svg) { width: 100%; height: auto; display: block; }
  .code { font-size: 24px; letter-spacing: 0.15em; font-variant-numeric: tabular-nums; align-self: center; }
  .linktext { font-size: 12px; overflow-wrap: anywhere; user-select: all; }
  .error { color: var(--urgent); }
</style>
