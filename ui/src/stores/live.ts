import { listen } from '@tauri-apps/api/event'
import { create } from 'zustand'

import { notify } from '@/lib/notify'
import { useAppStore } from '@/stores/app'
import { toast } from '@/stores/prefs'
import type { AgentMessage, AgentStep, BusEvent, MessageKind, TaskStatus } from '@/lib/types'

export type NodeStatus = 'running' | 'done' | 'error'

export interface PairActivity {
  summary: string
  kind: MessageKind
  at: number
}

/** Clé non orientée : une arête et son retour (rejet de revue) partagent le même badge. */
export const pairKey = (a: string, b: string) => (a < b ? `${a}|${b}` : `${b}|${a}`)

const MAX_MESSAGES = 500

interface LiveState {
  /** Derniers échanges inter-agents, du plus ancien au plus récent. */
  messages: AgentMessage[]
  /** Étapes détaillées des agents (plan, outils, observations), en direct. */
  steps: AgentStep[]
  nodeStatus: Record<string, NodeStatus>
  pairs: Record<string, PairActivity>
  taskStatus: Record<string, TaskStatus>
  /** Incrémenté à chaque tâche terminée : les vues se rafraîchissent dessus. */
  finishedCount: number
  /** Incrémenté quand une validation humaine est demandée ou résolue. */
  approvalTick: number
  /** Texte en cours d'écriture, par « tâche|agent » ; vidé quand l'étape complète arrive. */
  streams: Record<string, string>
  handle: (e: BusEvent) => void
  reset: () => void
}

export const useLiveStore = create<LiveState>((set) => ({
  messages: [],
  steps: [],
  nodeStatus: {},
  pairs: {},
  taskStatus: {},
  finishedCount: 0,
  approvalTick: 0,
  streams: {},
  handle: (e) =>
    set((s) => {
      switch (e.type) {
        case 'message': {
          const m = e.message
          return {
            messages: [...s.messages, m].slice(-MAX_MESSAGES),
            pairs: {
              ...s.pairs,
              [pairKey(m.from_agent_id, m.to_agent_id)]: { summary: m.summary, kind: m.kind, at: Date.now() },
            },
          }
        }
        case 'step': {
          // L'étape complète remplace le texte provisoire de cet agent.
          const key = `${e.step.task_id}|${e.step.agent_id}`
          const streams = key in s.streams && e.step.kind !== 'usage' ? Object.fromEntries(Object.entries(s.streams).filter(([k]) => k !== key)) : s.streams
          return { steps: [...s.steps, e.step].slice(-2000), streams }
        }
        case 'delta': {
          const key = `${e.task_id}|${e.agent_id}`
          return { streams: { ...s.streams, [key]: ((s.streams[key] ?? '') + e.text).slice(-20000) } }
        }
        case 'approval':
        case 'human':
          return { approvalTick: s.approvalTick + 1 }
        case 'node_started':
          return { nodeStatus: { ...s.nodeStatus, [e.agent_id]: 'running' } }
        case 'node_finished':
          return { nodeStatus: { ...s.nodeStatus, [e.agent_id]: e.success ? 'done' : 'error' } }
        case 'task_finished':
          return {
            taskStatus: { ...s.taskStatus, [e.task_id]: e.status },
            finishedCount: s.finishedCount + 1,
            approvalTick: s.approvalTick + 1,
            streams: Object.fromEntries(Object.entries(s.streams).filter(([k]) => !k.startsWith(`${e.task_id}|`))),
          }
      }
    }),
  reset: () => set({ streams: {}, messages: [], steps: [], nodeStatus: {}, pairs: {}, taskStatus: {} }),
}))

/** Abonne le store aux événements `forge:event` du backend (appelé une fois au démarrage). */
export function startLiveListener(): Promise<() => void> {
  return listen<BusEvent>('forge:event', (ev) => {
    const e = ev.payload
    useLiveStore.getState().handle(e)
    const openMonitor = { label: 'Ouvrir le suivi', run: () => useAppStore.getState().setView('monitor') }
    if (e.type === 'task_finished') {
      toast({
        kind: e.status === 'succeeded' ? 'success' : e.status === 'cancelled' ? 'info' : 'error',
        title: e.status === 'succeeded' ? 'Exécution réussie' : e.status === 'cancelled' ? 'Exécution arrêtée' : 'Exécution en échec',
        action: openMonitor,
      })
      const label = e.status === 'succeeded' ? 'Exécution réussie' : e.status === 'cancelled' ? 'Exécution arrêtée' : 'Exécution en échec'
      void notify('AgentForge', `${label}. Ouvrez « Suivi des agents » pour le détail.`)
    } else if (e.type === 'human' && e.pending) {
      toast({ kind: 'info', title: 'Un agent vous attend', detail: 'Question ou demande d’accord pour une action.', action: openMonitor })
      void notify('AgentForge — un agent vous attend', 'Un agent pose une question ou demande votre accord pour une action.')
    } else if (e.type === 'approval' && e.pending) {
      toast({ kind: 'info', title: 'Validation requise', detail: 'Un pipeline attend votre accord pour continuer.', action: openMonitor })
      void notify('AgentForge — validation requise', 'Un pipeline attend votre accord pour continuer.')
    }
  })
}
