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

// ── Serveur d'équipe ────────────────────────────────────────────────────────────────────────────────

export interface TeamHooks {
  getToken: () => string | null
  /** La session n'est plus valide : retour à l'écran de connexion. */
  onUnauthorized: () => void
  /** Le lien en direct avec le serveur vient de s'établir ou de se perdre. */
  onStatus: (connected: boolean) => void
  /** Le lien est revenu après une coupure (ou des événements ont été perdus) : l'état doit être relu. */
  onResync: () => void
}

type ServerMessage =
  | { t: 'ready' }
  | { t: 'event'; e: BusEvent }
  | { t: 'resync' }
  | { t: 'chunk'; id: string; e: unknown }
  | { t: 'done'; id: string; result?: unknown; error?: string }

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
          hooks.onStatus(true)
          if (everConnected) hooks.onResync()
          everConnected = true
          resolve(ws)
        } else if (msg.t === 'event') listeners.forEach((l) => l(msg.e))
        else if (msg.t === 'resync') hooks.onResync()
        else if (msg.t === 'chunk') streams.get(msg.id)?.onEvent(msg.e)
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
        hooks.onStatus(false)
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
          headers: { 'content-type': 'application/json', authorization: `Bearer ${hooks.getToken() ?? ''}` },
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
