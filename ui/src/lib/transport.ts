// Transport entre l'interface et le moteur : l'application de bureau (Tauri) ou un serveur d'équipe (HTTP).
import type { BusEvent } from './types'

export interface Transport {
  call<T>(cmd: string, args?: Record<string, unknown>): Promise<T>
  /** Commande qui émet des événements pendant son exécution ; renvoie son résultat final. */
  stream<T, E>(cmd: string, args: Record<string, unknown>, onEvent: (e: E) => void): Promise<T>
  /** Événements en direct du moteur ; renvoie de quoi se désabonner. */
  subscribe(onEvent: (e: BusEvent) => void): Promise<() => void>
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
