import { create } from 'zustand'

import { api } from '@/lib/api'
import { notify } from '@/lib/notify'
import { subscribe } from '@/lib/transport'
import { useAppStore } from '@/stores/app'
import { useInbox } from '@/stores/inbox'
import { useReplayStore } from '@/stores/replay'
import { useSession } from '@/stores/session'
import { clearDrag, startPresence } from '@/stores/presence'
import { CLIENT_ID } from '@/lib/transport'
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
/**
 * Le texte en cours d'écriture arrive par rafales, avec un léger retard sur l'étape qui le clôt : sans ce
 * délai de grâce, la fin d'une réponse déjà enregistrée réapparaissait comme si l'agent écrivait encore.
 */
const LATE_DELTA_MS = 400
const without = <T,>(map: Record<string, T>, drop: (key: string) => boolean): Record<string, T> => Object.fromEntries(Object.entries(map).filter(([k]) => !drop(k)))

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
  /** Heure du dernier morceau de texte reçu, par « tâche|agent » : dit qui écrit en ce moment. */
  streamAt: Record<string, number>
  /** Heure de la dernière étape complète, par « tâche|agent » (voir `LATE_DELTA_MS`). */
  cutAt: Record<string, number>
  /** Exécution pour laquelle chaque agent travaille (ou a travaillé en dernier). */
  nodeTask: Record<string, string>
  nodeStartedAt: Record<string, number>
  nodeEndedAt: Record<string, number>
  /** Agent dont la console est ouverte dans le studio. */
  /** Consoles ouvertes, la dernière étant au premier plan. */
  consoles: string[]
  toggleConsole: (agentId: string) => void
  closeConsole: (agentId: string) => void
  raiseConsole: (agentId: string) => void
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
  streamAt: {},
  cutAt: {},
  nodeTask: {},
  nodeStartedAt: {},
  nodeEndedAt: {},
  consoles: [],
  toggleConsole: (id) => set((s) => ({ consoles: s.consoles.includes(id) ? s.consoles.filter((x) => x !== id) : [...s.consoles, id] })),
  closeConsole: (id) => set((s) => ({ consoles: s.consoles.filter((x) => x !== id) })),
  raiseConsole: (id) => set((s) => (s.consoles[s.consoles.length - 1] === id ? s : { consoles: [...s.consoles.filter((x) => x !== id), id] })),
  handle: (e) =>
    set((s) => {
      // Modification d'une donnée par un collègue, ligne du fil d'activité : traitées par l'écouteur ou la vue, pas par l'affichage des exécutions.
      if (e.type === 'changed' || e.type === 'activity') return {}
      // Pendant un rejeu, le canevas montre une exécution passée : le direct ne doit pas s'y mêler.
      if (useReplayStore.getState().active) {
        if (e.type === 'task_finished') return { taskStatus: { ...s.taskStatus, [e.task_id]: e.status }, finishedCount: s.finishedCount + 1, approvalTick: s.approvalTick + 1 }
        return e.type === 'approval' || e.type === 'human' ? { approvalTick: s.approvalTick + 1 } : {}
      }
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
          if (e.step.kind === 'usage') return { steps: [...s.steps, e.step].slice(-2000) }
          return { steps: [...s.steps, e.step].slice(-2000), streams: key in s.streams ? without(s.streams, (k) => k === key) : s.streams, cutAt: { ...s.cutAt, [key]: Date.now() } }
        }
        case 'delta': {
          const key = `${e.task_id}|${e.agent_id}`
          const now = Date.now()
          // Queue d'un texte déjà enregistré, ou agent qui a fini son passage : rien à afficher.
          if (now - (s.cutAt[key] ?? 0) < LATE_DELTA_MS) return {}
          if (s.nodeTask[e.agent_id] === e.task_id && s.nodeStatus[e.agent_id] && s.nodeStatus[e.agent_id] !== 'running') return {}
          return { streams: { ...s.streams, [key]: ((s.streams[key] ?? '') + e.text).slice(-20000) }, streamAt: { ...s.streamAt, [key]: now } }
        }
        case 'approval':
        case 'human':
          return { approvalTick: s.approvalTick + 1 }
        case 'node_started':
          return {
            nodeStatus: { ...s.nodeStatus, [e.agent_id]: 'running' },
            nodeTask: { ...s.nodeTask, [e.agent_id]: e.task_id },
            nodeStartedAt: { ...s.nodeStartedAt, [e.agent_id]: Date.now() },
          }
        case 'node_finished':
          return {
            nodeStatus: { ...s.nodeStatus, [e.agent_id]: e.success ? 'done' : 'error' },
            nodeEndedAt: { ...s.nodeEndedAt, [e.agent_id]: Date.now() },
            // Un agent qui a terminé n'écrit plus : son texte provisoire est retiré.
            streams: without(s.streams, (k) => k === `${e.task_id}|${e.agent_id}`),
          }
        case 'task_finished':
          return {
            taskStatus: { ...s.taskStatus, [e.task_id]: e.status },
            finishedCount: s.finishedCount + 1,
            approvalTick: s.approvalTick + 1,
            streams: without(s.streams, (k) => k.startsWith(`${e.task_id}|`)),
            // Une exécution arrêtée ou en échec ne laisse aucun agent « en cours ».
            nodeStatus: Object.fromEntries(Object.entries(s.nodeStatus).map(([id, st]) => [id, st === 'running' && s.nodeTask[id] === e.task_id ? (e.status === 'succeeded' ? 'done' : 'error') : st])),
          }
      }
    }),
  reset: () => set({ streams: {}, streamAt: {}, cutAt: {}, messages: [], steps: [], nodeStatus: {}, nodeTask: {}, nodeStartedAt: {}, nodeEndedAt: {}, pairs: {}, taskStatus: {}, consoles: [] }),
}))

/**
 * Reconstitue l'état en direct des exécutions déjà en cours : sans cela, une interface (re)chargée en
 * cours de route ne montrait aucun agent au travail avant le prochain démarrage d'agent.
 */
async function hydrateLive(): Promise<void> {
  const running = (await api.taskList(100)).filter((t) => t.status === 'running')
  for (const task of running) {
    const steps = await api.taskSteps(task.id)
    const last = new Map<string, AgentStep>()
    const first = new Map<string, AgentStep>()
    for (const s of steps) {
      if (s.kind === 'usage') continue
      if (s.kind === 'input') first.set(s.agent_id, s)
      last.set(s.agent_id, s)
    }
    useLiveStore.setState((s) => {
      const known = new Set(s.steps.map((x) => x.id))
      const next = { nodeStatus: { ...s.nodeStatus }, nodeTask: { ...s.nodeTask }, nodeStartedAt: { ...s.nodeStartedAt } }
      for (const [agentId, step] of last) {
        // Un événement reçu entre-temps fait foi.
        if (next.nodeStatus[agentId]) continue
        next.nodeStatus[agentId] = step.kind === 'final' ? 'done' : 'running'
        next.nodeTask[agentId] = task.id
        next.nodeStartedAt[agentId] = new Date((first.get(agentId) ?? step).created_at).getTime()
      }
      return { ...next, steps: [...steps.filter((x) => !known.has(x.id)), ...s.steps].slice(-2000) }
    })
  }
}

// Un rechargement à chaud de ce module créerait un second store, que l'abonnement existant n'alimente pas :
// l'interface resterait figée. En développement, on recharge donc la page entière.
if (import.meta.hot) import.meta.hot.accept(() => window.location.reload())

/**
 * Annonce une demande en attente en disant qui demande quoi, et pour quelle exécution : le message doit
 * suffire à décider s'il faut revenir tout de suite. Le bouton ouvre la boîte des validations.
 */
async function announce(taskId: string, agentId: string, source: 'human' | 'approval'): Promise<void> {
  const answer = { label: 'Répondre', run: () => useInbox.getState().setOpen(true) }
  const agent = useAppStore.getState().agents.find((a) => a.id === agentId)?.name ?? 'Un agent'
  let title = source === 'human' ? `${agent} vous attend` : 'Validation requise'
  let detail = source === 'human' ? 'Question ou demande d’accord pour une action.' : `La sortie de ${agent} attend votre accord pour continuer.`
  try {
    const task = (await api.taskList(300)).find((t) => t.id === taskId)?.title
    if (source === 'human') {
      const request = (await api.humanPending()).find((h) => h.task_id === taskId && h.agent_id === agentId)
      if (request) {
        title = request.kind === 'confirmation' ? `${agent} demande votre accord` : request.kind === 'breakpoint' ? 'Point d’arrêt atteint' : `${agent} vous pose une question`
        detail = request.title
      }
    }
    if (task) detail = `${detail} — ${task}`
  } catch {
    // Le message générique suffit.
  }
  toast({ kind: 'info', title, detail, action: answer })
  void notify(`AgentForge — ${title}`, detail)
}

/** Abonne le store aux événements `forge:event` du backend (appelé une fois au démarrage). */
export function startLiveListener(): Promise<() => void> {
  void hydrateLive().catch(() => undefined)
  // Espace d'équipe : après une coupure du lien, on relit ce qui a pu se passer entre-temps.
  let seen = useSession.getState().resyncTick
  const stopResync = useSession.subscribe((s) => {
    if (s.resyncTick === seen) return
    seen = s.resyncTick
    // Ce qui s'est terminé pendant la coupure n'a envoyé aucun événement ici : on repart de l'état du serveur
    // (sinon des agents resteraient affichés « en cours »).
    useLiveStore.getState().reset()
    void hydrateLive().catch(() => undefined)
    // Les modifications des collègues manquées pendant la coupure : tout se relit.
    changed.add('agent').add('pipeline').add('setting')
    scheduleChanges()
    useLiveStore.setState((l) => ({ finishedCount: l.finishedCount + 1, approvalTick: l.approvalTick + 1 }))
  })
  const stopPresence = startPresence()
  // Modifications des collègues : une rafale (import d'un modèle) se relit une fois, quand elle se calme (250 ms
  // sans nouvelle modification, 1,5 s au plus), et jamais deux relectures à la fois.
  const changed = new Set<string>()
  let flush: number | undefined
  let firstAt = 0
  let reading = false
  let again = false
  const applyChanges = async (): Promise<void> => {
    flush = undefined
    if (reading) {
      again = true
      return
    }
    reading = true
    const entities = [...changed]
    changed.clear()
    firstAt = 0
    const app = useAppStore.getState()
    try {
      if (entities.some((e) => e === 'agent' || e === 'pipeline' || e === 'other')) await Promise.all([app.refreshAgents(), app.refreshPipelines()]).catch(() => undefined)
      app.noteChanges(entities)
    } finally {
      reading = false
      if (again || changed.size > 0) {
        again = false
        void applyChanges()
      }
    }
  }
  const scheduleChanges = () => {
    const now = Date.now()
    firstAt ||= now
    window.clearTimeout(flush)
    flush = window.setTimeout(() => void applyChanges(), Math.max(0, Math.min(250, firstAt + 1500 - now)))
  }
  const stopEvents = subscribe((e) => {
    if (e.type === 'changed') {
      if (e.client === CLIENT_ID) return
      if (e.id) useAppStore.setState((s) => ({ changedBy: { ...s.changedBy, [`${e.entity}:${e.id}`]: { by: e.by, version: e.version ?? null } } }))
      if (e.entity === 'agent') clearDrag(e.id)
      changed.add(e.entity)
      scheduleChanges()
      return
    }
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
      void announce(e.task_id, e.agent_id, 'human')
    } else if (e.type === 'approval' && e.pending) {
      void announce(e.task_id, e.from_agent_id, 'approval')
    }
  })
  return stopEvents.then((stop) => () => {
    stopResync()
    stopPresence()
    window.clearTimeout(flush)
    stop()
  })
}
