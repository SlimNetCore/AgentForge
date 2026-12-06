import type { AgentMessage, AgentStep } from '@/lib/types'
import type { NodeStatus } from '@/stores/live'

/** Un moment de l'exécution rejouée : une étape d'agent ou un échange entre agents. */
export interface ReplayEvent {
  /** Position sur la frise du rejeu (ms) : les longues attentes sont raccourcies. */
  at: number
  /** Temps réel écoulé depuis le début de l'exécution (ms). */
  real: number
  step?: AgentStep
  message?: AgentMessage
}

export interface Timeline {
  events: ReplayEvent[]
  /** Durée du rejeu (ms). */
  duration: number
  /** Durée réelle de l'exécution (ms). */
  realDuration: number
}

/** Une attente (appel au modèle, outil lent) ne dure jamais plus que cela dans le rejeu. */
const MAX_GAP_MS = 2500
/** Petit temps mort après le dernier événement, pour voir l'état final. */
const TAIL_MS = 800

export function buildTimeline(steps: AgentStep[], messages: AgentMessage[]): Timeline {
  const raw = [
    ...steps.filter((s) => s.kind !== 'usage').map((step) => ({ ts: new Date(step.created_at).getTime(), step, message: undefined as AgentMessage | undefined })),
    ...messages.map((message) => ({ ts: new Date(message.created_at).getTime(), step: undefined as AgentStep | undefined, message })),
  ].sort((a, b) => a.ts - b.ts || (a.step?.seq ?? 0) - (b.step?.seq ?? 0))
  if (raw.length === 0) return { events: [], duration: 0, realDuration: 0 }
  const start = raw[0].ts
  let at = 0
  const events = raw.map((e, i) => {
    if (i > 0) at += Math.min(Math.max(e.ts - raw[i - 1].ts, 0), MAX_GAP_MS)
    return { at, real: e.ts - start, step: e.step, message: e.message }
  })
  return { events, duration: at + TAIL_MS, realDuration: raw[raw.length - 1].ts - start }
}

export interface ReplayState {
  steps: AgentStep[]
  messages: AgentMessage[]
  nodeStatus: Record<string, NodeStatus>
  nodeStartedAt: Record<string, number>
  nodeEndedAt: Record<string, number>
  /** Nombre d'événements déjà joués. */
  played: number
}

/** État du canevas à l'instant `t` du rejeu : ce que chaque agent a fait, fait, ou n'a pas encore commencé. */
export function stateAt(timeline: Timeline, t: number): ReplayState {
  const out: ReplayState = { steps: [], messages: [], nodeStatus: {}, nodeStartedAt: {}, nodeEndedAt: {}, played: 0 }
  /** Dernière étape jouée de chaque agent, et s'il lui en reste à jouer. */
  const last: Record<string, AgentStep> = {}
  const pending = new Set<string>()
  for (const e of timeline.events) {
    const visible = e.at <= t
    if (visible) out.played++
    if (e.message && visible) out.messages.push(e.message)
    if (!e.step) continue
    if (!visible) {
      pending.add(e.step.agent_id)
      continue
    }
    out.steps.push(e.step)
    last[e.step.agent_id] = e.step
    const ts = new Date(e.step.created_at).getTime()
    if (e.step.kind === 'input') out.nodeStartedAt[e.step.agent_id] = ts
    out.nodeEndedAt[e.step.agent_id] = ts
  }
  for (const [agent, step] of Object.entries(last)) {
    if (step.kind === 'final') out.nodeStatus[agent] = step.is_error ? 'error' : 'done'
    else if (pending.has(agent)) out.nodeStatus[agent] = 'running'
    // Plus rien après, sans réponse finale : l'agent a été arrêté ou a échoué.
    else out.nodeStatus[agent] = 'error'
    if (out.nodeStatus[agent] === 'running') delete out.nodeEndedAt[agent]
  }
  return out
}

/** Ce qui se passe à un événement, en une ligne. */
export function describeEvent(e: ReplayEvent, agentName: (id: string) => string): string {
  if (e.message) return `${agentName(e.message.from_agent_id)} → ${agentName(e.message.to_agent_id)} : ${e.message.summary}`
  const s = e.step
  if (!s) return ''
  const first = s.content.split('\n').find((l) => l.trim())?.trim().slice(0, 90) ?? ''
  const what =
    s.kind === 'input'
      ? 'reçoit sa consigne'
      : s.kind === 'plan'
        ? `planifie : ${first}`
        : s.kind === 'tool_call'
          ? `appelle l’outil ${s.name ?? ''}`
          : s.kind === 'observation'
            ? `${s.is_error ? 'erreur de' : 'résultat de'} ${s.name ?? 'l’outil'}`
            : s.kind === 'final'
              ? 'rend sa réponse'
              : s.kind === 'decision'
                ? `décide : ${first}`
                : s.kind === 'reflection'
                  ? `réfléchit : ${first}`
                  : s.kind === 'delegation'
                    ? `délègue à ${s.name ?? 'un agent'}`
                    : s.kind === 'question'
                      ? `pose une question : ${first}`
                      : s.kind === 'compaction'
                        ? 'résume son historique'
                        : s.kind === 'guard'
                          ? 'voit sa réponse nettoyée par un garde-fou'
                        : s.kind === 'schema'
                          ? 'doit corriger le format de sa réponse'
                        : s.kind === 'fallback'
                          ? 'bascule sur son modèle de secours'
                        : s.kind === 'retry'
                          ? 'fait une nouvelle tentative'
                          : `${s.kind} ${first}`
  return `${agentName(s.agent_id)} ${what}`
}

export const fmtClock = (ms: number) => {
  const s = Math.max(0, Math.round(ms / 1000))
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`
}
