// Optional AI help: desktop only, off by default. When it is off, or on a
// phone, `ai.on` is false and nothing of it shows anywhere.
//
// Every request goes through the preview first: `ask` shows exactly what
// will be sent and waits for Send or Cancel.

import { api, message, type AiHelp, type AiOutcome, type AiPreview, type AiRequest } from './api'
import { app } from './state.svelte'

class AiState {
  help = $state<AiHelp | null>(null)
  preview = $state<AiPreview | null>(null)
  running = $state(false)
  error = $state('')
  #done: ((o: AiOutcome | null) => void) | null = null

  get on(): boolean {
    return !!this.help?.available && !!this.help.settings.enabled
  }

  async load() {
    try {
      this.help = await api.aiHelp()
    } catch {
      this.help = null
    }
  }

  /** Show the preview. Resolves with the checked reply, or null when cancelled or failed. */
  async ask(request: AiRequest): Promise<AiOutcome | null> {
    if (!this.on || this.preview) return null
    try {
      this.preview = await api.aiPrepare(request)
    } catch (e) {
      app.say(message(e), { error: true })
      return null
    }
    this.error = ''
    return new Promise((resolve) => (this.#done = resolve))
  }

  async send() {
    const p = this.preview
    if (!p || this.running) return
    this.running = true
    this.error = ''
    try {
      const out = await api.aiSend(p.token)
      this.#finish(out)
    } catch (e) {
      // Shown in the dialog; the request has to be prepared again to retry.
      this.error = message(e)
    } finally {
      this.running = false
    }
  }

  stop() {
    api.aiStop().catch(() => {})
  }

  close() {
    if (this.running) return
    api.aiCancel().catch(() => {})
    this.#finish(null)
  }

  #finish(out: AiOutcome | null) {
    this.preview = null
    this.error = ''
    this.#done?.(out)
    this.#done = null
  }
}

export const ai = new AiState()
