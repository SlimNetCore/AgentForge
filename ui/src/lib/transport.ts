// Transport entre l'interface et le moteur : l'application de bureau (Tauri) ou un serveur d'équipe (HTTP).
import type { BusEvent } from './types'

export interface Transport {
  call<T>(cmd: string, args?: Record<string, unknown>): Promise<T>
  /** Commande qui émet des événements pendant son exécution ; renvoie son résultat final. */
  stream<T, E>(cmd: string, args: Record<string, unknown>, onEvent: (e: E) => void): Promise<T>
  /** Événements en direct du moteur ; renvoie de quoi se désabonner. */
  subscribe(onEvent: (e: BusEvent) => void): Promise<() => void>
  /** Rétablit le lien en direct après une nouvelle connexion (serveur d'équipe seulement). */
  resume?(): void
  /** Présence (serveur d'équipe) : envoie un message aux collègues, sans attendre de réponse. */
  signal?(message: Record<string, unknown>): void
  /** Présence : messages des collègues, plus `{t:'ready'}` / `{t:'offline'}` quand le lien s'établit ou se perd. */
  onSignal?(listener: (message: unknown) => void): () => void
}

/** Commandes propres à l'application de bureau, qui ne passent pas par le répartiteur commun. */
const NATIVE = new Set(['background_status', 'background_set'])

export function tauriTransport(): Transport {
  return {
    async call<T>(cmd: string, args?: Record<string, unknown>) {
      const { invoke } = await import('@tauri-apps/api/core')
      return NATIVE.has(cmd) ? invoke<T>(cmd, args) : invoke<T>('rpc', { cmd, args: args ?? {} })
    },
    async stream<T, E>(cmd: string, args: Record<string, unknown>, onEvent: (e: E) => void) {
      const { Channel, invoke } = await import('@tauri-apps/api/core')
      const channel = new Channel<E>()
      channel.onmessage = onEvent
      return invoke<T>('rpc_stream', { cmd, args, onEvent: channel })
    },
    async subscribe(onEvent) {
      const { listen } = await import('@tauri-apps/api/event')
      return listen<BusEvent>('forge:event', (ev) => onEvent(ev.payload))
    },
  }
}

let current: Transport = tauriTransport()

export function setTransport(t: Transport): void {
  current = t
}

export const call = <T,>(cmd: string, args?: Record<string, unknown>): Promise<T> => current.call<T>(cmd, args)
export const stream = <T, E>(cmd: string, args: Record<string, unknown>, onEvent: (e: E) => void): Promise<T> => current.stream<T, E>(cmd, args, onEvent)
export const subscribe = (onEvent: (e: BusEvent) => void): Promise<() => void> => current.subscribe(onEvent)
export const resume = (): void => current.resume?.()
export const signal = (message: Record<string, unknown>): void => current.signal?.(message)
export const onSignal = (listener: (message: unknown) => void): (() => void) => current.onSignal?.(listener) ?? (() => undefined)

/** Identifiant de cette page : le serveur le joint aux annonces de modification, pour qu'elle ignore les siennes. */
export const CLIENT_ID: string = crypto.randomUUID()

// ── Serveur d'équipe ────────────────────────────────────────────────────────────────────────────────

export interface TeamHooks {
  getToken: () => string | null
  /** La session n'est plus valide : retour à l'écran de connexion. */
  onUnauthorized: () => void
  /** Le lien en direct avec le serveur vient de s'établir ou de se perdre. */
  onStatus: (connected: boolean) => void
  /**
   * Application de bureau seulement : offre l'abonnement Claude du membre au serveur (relais). `available` dit si le
   * CLI `claude` du poste est utilisable ; `run` fait un appel au modèle avec lui.
   */
  relay?: { available: () => Promise<boolean>; run: (id: string, request: unknown) => Promise<{ response: unknown; usage: unknown }>; cancel: (id: string) => void }
  /** État de l'offre de relais : active, ou CLI introuvable. */
  onRelay?: (state: 'on' | 'missing' | 'off') => void
  /** Le lien est revenu après une coupure (ou des événements ont été perdus) : l'état doit être relu. */
  onResync: () => void
}

type ServerMessage =
  | { t: 'ready' }
  | { t: 'event'; e: BusEvent }
  | { t: 'resync' }
  | { t: 'llm_request'; id: string; req: unknown }
  | { t: 'llm_cancel'; id: string }
  | { t: 'chunk'; id: string; e: unknown }
  | { t: 'done'; id: string; result?: unknown; error?: string }
  | { t: 'peers' | 'cursor' | 'drag' }

const CLOSE_UNAUTHORIZED = 4401
const UNREACHABLE = 'Serveur injoignable : vérifiez votre connexion et l’adresse de l’espace d’équipe.'

/** Appel HTTP sans session (informations de l'espace, connexion, premier compte). */
export async function teamRequest<T>(baseUrl: string, path: string, body?: unknown, token?: string | null): Promise<T> {
  let res: Response
  try {
    res = await fetch(`${baseUrl.replace(/\/+$/, '')}${path}`, {
      method: body === undefined ? 'GET' : 'POST',
      headers: { ...(body === undefined ? {} : { 'content-type': 'application/json' }), ...(token ? { authorization: `Bearer ${token}` } : {}) },
      body: body === undefined ? undefined : JSON.stringify(body),
    })
  } catch {
    throw UNREACHABLE
  }
  const data = (await res.json().catch(() => null)) as { error?: string } | null
  // Comme les commandes de l'application de bureau : l'erreur est le message, prêt à afficher.
  if (!res.ok) throw data?.error ?? `Le serveur a répondu ${res.status}.`
  return data as T
}

export function httpTransport(baseUrl: string, hooks: TeamHooks): Transport {
  const base = baseUrl.replace(/\/+$/, '')
  const listeners = new Set<(e: BusEvent) => void>()
  const signalListeners = new Set<(message: unknown) => void>()
  /** Connexion authentifiée, prête à recevoir la présence. */
  let live: WebSocket | null = null
  const streams = new Map<string, { onEvent: (e: unknown) => void; resolve: (v: unknown) => void; reject: (e: unknown) => void }>()
  let socket: WebSocket | null = null
  let ready: Promise<WebSocket> | null = null
  let delay = 1000
  let everConnected = false
  let stopped = false

  const failStreams = (reason: string) => {
    for (const s of streams.values()) s.reject(reason)
    streams.clear()
  }

  const connect = (): Promise<WebSocket> => {
    if (ready) return ready
    ready = new Promise<WebSocket>((resolve, reject) => {
      const ws = new WebSocket(`${base.replace(/^http/, 'ws')}/api/live`)
      socket = ws
      // Le jeton part dans le premier message, jamais dans l'adresse.
      ws.onopen = () => ws.send(JSON.stringify({ t: 'auth', token: hooks.getToken() ?? '' }))
      ws.onmessage = (m) => {
        let msg: ServerMessage
        try {
          msg = JSON.parse(String(m.data)) as ServerMessage
        } catch {
          return
        }
        if (msg.t === 'ready') {
          delay = 1000
          live = ws
          signalListeners.forEach((l) => l({ t: 'ready' }))
          hooks.onStatus(true)
          // Offre de l'abonnement personnel : seulement depuis l'application de bureau, et si son CLI répond.
          if (hooks.relay) {
            void hooks.relay.available().then((ok) => {
              if (ws.readyState === WebSocket.OPEN && ok) ws.send(JSON.stringify({ t: 'relay_ready' }))
              hooks.onRelay?.(ok ? 'on' : 'missing')
            }).catch(() => hooks.onRelay?.('missing'))
          }
          if (everConnected) hooks.onResync()
          everConnected = true
          resolve(ws)
        } else if (msg.t === 'event') listeners.forEach((l) => l(msg.e))
        else if (msg.t === 'resync') hooks.onResync()
        else if (msg.t === 'llm_cancel' && hooks.relay) hooks.relay.cancel(msg.id)
        else if (msg.t === 'llm_request' && hooks.relay) {
          // Le serveur demande un appel au modèle avec l'abonnement de ce poste.
          const reply = (body: Record<string, unknown>) => ws.readyState === WebSocket.OPEN && ws.send(JSON.stringify({ t: 'llm_reply', id: msg.id, ...body }))
          hooks.relay.run(msg.id, msg.req).then((r) => reply({ response: r.response, usage: r.usage }), (e) => reply({ error: typeof e === 'string' ? e : 'appel au modèle impossible' }))
        }
        else if (msg.t === 'chunk') streams.get(msg.id)?.onEvent(msg.e)
        else if (msg.t === 'peers' || msg.t === 'cursor' || msg.t === 'drag') signalListeners.forEach((l) => l(msg))
        else if (msg.t === 'done') {
          const s = streams.get(msg.id)
          streams.delete(msg.id)
          if (msg.error !== undefined) s?.reject(msg.error)
          else s?.resolve(msg.result)
        }
      }
      ws.onclose = (ev) => {
        socket = null
        ready = null
        live = null
        signalListeners.forEach((l) => l({ t: 'offline' }))
        hooks.onStatus(false)
        hooks.onRelay?.('off')
        failStreams('La connexion au serveur a été coupée pendant l’opération.')
        reject(UNREACHABLE)
        if (ev.code === CLOSE_UNAUTHORIZED) return hooks.onUnauthorized()
        if (stopped || listeners.size === 0) return
        // Reprise automatique, de plus en plus espacée (1 s → 30 s).
        window.setTimeout(() => void connect().catch(() => undefined), delay)
        delay = Math.min(delay * 2, 30000)
      }
    })
    return ready
  }

  return {
    async call<T>(cmd: string, args?: Record<string, unknown>) {
      let res: Response
      try {
        res = await fetch(`${base}/api/rpc/${cmd}`, {
          method: 'POST',
          headers: { 'content-type': 'application/json', authorization: `Bearer ${hooks.getToken() ?? ''}`, 'x-client-id': CLIENT_ID },
          body: JSON.stringify(args ?? {}),
        })
      } catch {
        throw UNREACHABLE
      }
      if (res.status === 401) hooks.onUnauthorized()
      const data = (await res.json().catch(() => null)) as { error?: string } | null
      if (!res.ok) throw data?.error ?? `Le serveur a répondu ${res.status}.`
      return data as T
    },
    async stream<T, E>(cmd: string, args: Record<string, unknown>, onEvent: (e: E) => void) {
      const ws = await connect()
      const id = crypto.randomUUID()
      return new Promise<T>((resolve, reject) => {
        streams.set(id, { onEvent: onEvent as (e: unknown) => void, resolve: resolve as (v: unknown) => void, reject })
        ws.send(JSON.stringify({ t: 'stream', id, cmd, args }))
      })
    },
    signal(message) {
      // La présence est éphémère : hors ligne, elle n'est pas mise en attente.
      if (live?.readyState === WebSocket.OPEN) live.send(JSON.stringify(message))
    },
    onSignal(listener) {
      signalListeners.add(listener)
      return () => signalListeners.delete(listener)
    },
    resume() {
      if (listeners.size > 0) void connect().catch(() => undefined)
    },
    async subscribe(onEvent) {
      listeners.add(onEvent)
      stopped = false
      // Un serveur momentanément injoignable ne bloque pas le démarrage : la reprise est automatique.
      void connect().catch(() => undefined)
      return () => {
        listeners.delete(onEvent)
        if (listeners.size === 0) {
          stopped = true
          socket?.close()
        }
      }
    },
  }
}
