import { api } from '@/lib/api'
import type { Agent, AgentOptions } from '@/lib/types'

/** Habillage du canevas d'un pipeline : notes adhésives et groupes (couloirs). N'influence pas l'exécution. */
export type DecoColor = 'amber' | 'sky' | 'emerald' | 'rose' | 'violet' | 'slate'

export interface CanvasNote {
  id: string
  x: number
  y: number
  w: number
  h: number
  text: string
  color: DecoColor
}

export interface CanvasGroup {
  id: string
  x: number
  y: number
  w: number
  h: number
  title: string
  color: DecoColor
  /** Replié : le groupe se réduit à son bandeau et masque ce qu'il contient. */
  collapsed?: boolean
}

export interface CanvasDeco {
  notes: CanvasNote[]
  groups: CanvasGroup[]
}

export const EMPTY_DECO: CanvasDeco = { notes: [], groups: [] }

export const DECO_COLORS: Record<DecoColor, { label: string; note: string; group: string; swatch: string }> = {
  amber: { label: 'Jaune', note: 'border-amber-400/60 bg-amber-300/15', group: 'border-amber-400/50 bg-amber-400/5', swatch: 'bg-amber-400' },
  sky: { label: 'Bleu', note: 'border-sky-400/60 bg-sky-300/15', group: 'border-sky-400/50 bg-sky-400/5', swatch: 'bg-sky-400' },
  emerald: { label: 'Vert', note: 'border-emerald-400/60 bg-emerald-300/15', group: 'border-emerald-400/50 bg-emerald-400/5', swatch: 'bg-emerald-400' },
  rose: { label: 'Rose', note: 'border-rose-400/60 bg-rose-300/15', group: 'border-rose-400/50 bg-rose-400/5', swatch: 'bg-rose-400' },
  violet: { label: 'Violet', note: 'border-violet-400/60 bg-violet-300/15', group: 'border-violet-400/50 bg-violet-400/5', swatch: 'bg-violet-400' },
  slate: { label: 'Gris', note: 'border-slate-400/60 bg-slate-300/10', group: 'border-slate-400/50 bg-slate-400/5', swatch: 'bg-slate-400' },
}
const ORDER = Object.keys(DECO_COLORS) as DecoColor[]
export const nextColor = (c: DecoColor): DecoColor => ORDER[(ORDER.indexOf(c) + 1) % ORDER.length]

/** Taille approximative d'un nœud d'agent, pour savoir s'il est dans un groupe. */
export const AGENT_SIZE = { w: 208, h: 96 }
/** Hauteur du bandeau d'un groupe (seule partie visible quand il est replié). */
export const GROUP_HEADER = 40

/** Le point est-il dans le cadre du groupe (replié ou non) ? */
export const inGroup = (g: CanvasGroup, x: number, y: number) => x >= g.x && x <= g.x + g.w && y >= g.y && y <= g.y + g.h

const key = (pipelineId: string) => `canvas:${pipelineId}`

export const loadDeco = async (pipelineId: string): Promise<CanvasDeco> => {
  const saved = await api.settingsGet<Partial<CanvasDeco>>(key(pipelineId)).catch(() => null)
  return { notes: saved?.notes ?? [], groups: saved?.groups ?? [] }
}

export const saveDeco = (pipelineId: string, deco: CanvasDeco) => api.settingsSet(key(pipelineId), deco)

export const newId = () => Math.random().toString(36).slice(2, 10)

// ---------------------------------------------------------------- presse-papiers des nœuds

/** Un agent ou un nœud copié, avec ses réglages : collable dans n'importe quel pipeline. */
export interface CopiedNode {
  agent: Agent
  options: AgentOptions
  tools: string[] | null
  connections: string[]
}

const CLIPBOARD = 'agentforge.clipboard'

export const copyNode = async (agent: Agent): Promise<void> => {
  const [options, tools, connections] = await Promise.all([api.agentOptionsGet(agent.id), api.agentToolsGet(agent.id), api.agentConnectionsGet(agent.id)])
  localStorage.setItem(CLIPBOARD, JSON.stringify({ agent, options, tools, connections } satisfies CopiedNode))
}

export const copiedNode = (): CopiedNode | null => {
  try {
    const raw = localStorage.getItem(CLIPBOARD)
    const parsed = raw ? (JSON.parse(raw) as CopiedNode) : null
    return parsed?.agent?.name ? parsed : null
  } catch {
    return null
  }
}

/** Crée une copie du nœud (nom rendu unique, léger décalage) et la rend ; l'appelant l'ajoute au pipeline. */
export const pasteNode = async (copied: CopiedNode, takenNames: string[]): Promise<Agent> => {
  const taken = new Set(takenNames)
  let name = copied.agent.name
  if (taken.has(name)) {
    name = `${copied.agent.name} (copie)`
    for (let i = 2; taken.has(name); i++) name = `${copied.agent.name} (copie ${i})`
  }
  const now = new Date().toISOString()
  const created = await api.agentCreate({ ...copied.agent, id: '', name, pos_x: copied.agent.pos_x + 40, pos_y: copied.agent.pos_y + 40, created_at: now, updated_at: now })
  await api.agentOptionsSet(created.id, copied.options)
  if (copied.tools !== null) await api.agentToolsSet(created.id, copied.tools)
  if (copied.connections.length > 0) await api.agentConnectionsSet(created.id, copied.connections)
  return created
}
