import { create } from 'zustand'

import { onSignal, signal } from '@/lib/transport'

/** Une personne connectée à l'espace d'équipe (une entrée par onglet ou fenêtre). */
export interface Peer {
  conn: number
  user_id: string | null
  name: string
  view: string
  pipeline: string | null
  /** Élément ouvert : `agent:<id>` ou `edge:<id>`. */
  selected: string | null
}

interface PresenceState {
  /** Ma propre connexion ; `null` en mode local ou hors ligne. */
  you: number | null
  peers: Peer[]
  /** Pointeurs des collègues sur le canevas, par connexion (coordonnées du canevas). */
  cursors: Record<number, { x: number; y: number }>
  /** Agents qu'un collègue est en train de glisser. */
  drags: Record<string, { x: number; y: number }>
}

export const usePresence = create<PresenceState>(() => ({ you: null, peers: [], cursors: {}, drags: {} }))

// Teintes lisibles sur fond clair comme sombre ; une personne garde la sienne d'une session à l'autre.
const COLORS = ['#e5484d', '#f76b15', '#d6a000', '#30a46c', '#12a594', '#0090ff', '#6e56cf', '#d6409f']

export function peerColor(peer: Pick<Peer, 'user_id' | 'conn'>): string {
  const key = peer.user_id ?? String(peer.conn)
  let h = 0
  for (let i = 0; i < key.length; i++) h = (h * 31 + key.charCodeAt(i)) >>> 0
  return COLORS[h % COLORS.length]
}

export const initials = (name: string) =>
  name
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((w) => w[0]?.toUpperCase() ?? '')
    .join('') || '?'

/** Les collègues (pas moi, ni mes autres onglets) présents sur un pipeline. */
export function othersOn(state: PresenceState, pipelineId: string | null, myUserId: string | null): Peer[] {
  if (!pipelineId) return []
  return state.peers.filter((p) => p.conn !== state.you && p.pipeline === pipelineId && (p.user_id === null || p.user_id !== myUserId))
}

const mine = { view: '', pipeline: null as string | null, selected: null as string | null }
const sendMine = () => signal({ t: 'presence', ...mine })

/** Annonce ce que j'ai à l'écran. Sans effet en mode local. */
export function announce(patch: Partial<typeof mine>): void {
  const next = { ...mine, ...patch }
  if (next.view === mine.view && next.pipeline === mine.pipeline && next.selected === mine.selected) return
  Object.assign(mine, next)
  sendMine()
}

/** Au plus un envoi toutes les 50 ms, le dernier l'emporte. */
function throttled<A extends unknown[]>(send: (...args: A) => void): (...args: A) => void {
  let last = 0
  let pending: A | null = null
  let timer: number | undefined
  return (...args: A) => {
    const wait = 50 - (Date.now() - last)
    if (wait <= 0) {
      // Un envoi immédiat remplace tout envoi différé, plus ancien.
      window.clearTimeout(timer)
      timer = undefined
      pending = null
      last = Date.now()
      return send(...args)
    }
    pending = args
    timer ??= window.setTimeout(() => {
      timer = undefined
      last = Date.now()
      if (pending) send(...pending)
      pending = null
    }, wait)
  }
}

export const sendCursor = throttled((x: number, y: number) => signal({ t: 'cursor', x: Math.round(x), y: Math.round(y) }))
export const sendDrag = throttled((agent: string, x: number, y: number) => signal({ t: 'drag', agent, x: Math.round(x), y: Math.round(y) }))

const DRAG_EXPIRY_MS = 600
const dragTimers = new Map<string, number>()

/** L'agent a été enregistré à sa nouvelle place : le glissement en cours n'a plus à être suivi. */
export function clearDrag(agentId: string | null): void {
  for (const [id, timer] of dragTimers) {
    if (agentId === null || id === agentId) {
      window.clearTimeout(timer)
      dragTimers.delete(id)
    }
  }
  usePresence.setState((s) => {
    if (agentId === null) return Object.keys(s.drags).length ? { drags: {} } : s
    if (!(agentId in s.drags)) return s
    const { [agentId]: _, ...drags } = s.drags
    return { drags }
  })
}

type Incoming =
  | { t: 'ready' }
  | { t: 'offline' }
  | { t: 'peers'; you: number; peers: Peer[] }
  | { t: 'cursor'; conn: number; x: number; y: number }
  | { t: 'drag'; conn: number; agent: string; x: number; y: number }

/** Écoute la présence des collègues ; renvoie de quoi arrêter. */
export function startPresence(): () => void {
  return onSignal((raw) => {
    const m = raw as Incoming
    if (m.t === 'ready') sendMine()
    else if (m.t === 'offline') {
      clearDrag(null)
      usePresence.setState({ you: null, peers: [], cursors: {}, drags: {} })
    }
    else if (m.t === 'peers')
      usePresence.setState((s) => {
        // Un pointeur ne survit pas au départ de sa personne, ni à son changement de pipeline.
        const here = new Set(m.peers.filter((p) => p.pipeline === mine.pipeline).map((p) => p.conn))
        const cursors = Object.fromEntries(Object.entries(s.cursors).filter(([conn]) => here.has(Number(conn))))
        return { you: m.you, peers: m.peers, cursors }
      })
    else if (m.t === 'cursor') usePresence.setState((s) => ({ cursors: { ...s.cursors, [m.conn]: { x: m.x, y: m.y } } }))
    else if (m.t === 'drag') {
      usePresence.setState((s) => ({ drags: { ...s.drags, [m.agent]: { x: m.x, y: m.y } } }))
      // Un glissement qui n'est plus alimenté est terminé (lâché sur place, connexion perdue, échec) : il expire.
      window.clearTimeout(dragTimers.get(m.agent))
      dragTimers.set(m.agent, window.setTimeout(() => clearDrag(m.agent), DRAG_EXPIRY_MS))
    }
  })
}
