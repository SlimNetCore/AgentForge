import type { Card } from './cards'

/** Outils dont l'argument `pipeline` désigne le pipeline visé ; `create_pipeline` le désigne par `name`. */
const BY_PIPELINE_KEY = new Set(['add_agent_to_pipeline', 'link_agents', 'set_pipeline_mode', 'describe_pipeline'])

/** Nom (ou identifiant) du dernier pipeline cité par les actions du tour : celui qu'on montre dans l'aperçu. */
export function previewTarget(cards: Card[]): string | null {
  for (const c of [...cards].reverse()) {
    if (c.isError) continue
    const key = c.name === 'create_pipeline' ? 'name' : BY_PIPELINE_KEY.has(c.name) ? 'pipeline' : null
    if (!key) continue
    try {
      const v = (JSON.parse(c.args) as Record<string, unknown>)[key]
      if (typeof v === 'string' && v.trim()) return v.trim()
    } catch {
      /* arguments illisibles : on cherche une action plus ancienne */
    }
  }
  return null
}

export interface PreviewEdge {
  from: string
  to: string
  kind: string
}

export interface PreviewLayout {
  nodes: { id: string; x: number; y: number }[]
  edges: PreviewEdge[]
  width: number
  height: number
}

export const NODE_W = 150
export const NODE_H = 44
const GAP_X = 60
const GAP_Y = 24

/** Mise en page en colonnes : la profondeur d'un agent est sa distance depuis les agents sans lien entrant. */
export function layoutPreview(agentIds: string[], edges: PreviewEdge[]): PreviewLayout {
  const ids = new Set(agentIds)
  const kept = edges.filter((e) => ids.has(e.from) && ids.has(e.to))
  const incoming = new Set(kept.map((e) => e.to))
  const depth = new Map<string, number>()
  // Parcours en largeur depuis les sources ; un cycle ne change pas la profondeur déjà trouvée.
  let queue = agentIds.filter((id) => !incoming.has(id))
  for (const id of queue) depth.set(id, 0)
  while (queue.length > 0) {
    const next: string[] = []
    for (const id of queue) {
      for (const e of kept.filter((x) => x.from === id)) {
        if (!depth.has(e.to)) {
          depth.set(e.to, (depth.get(id) ?? 0) + 1)
          next.push(e.to)
        }
      }
    }
    queue = next
  }
  // Agents dans un cycle sans source, ou jamais atteints : à la suite, dans leur ordre.
  let extra = Math.max(-1, ...depth.values()) + 1
  for (const id of agentIds) if (!depth.has(id)) depth.set(id, extra++)
  const rows = new Map<number, number>()
  const nodes = agentIds.map((id) => {
    const col = depth.get(id) ?? 0
    const row = rows.get(col) ?? 0
    rows.set(col, row + 1)
    return { id, x: col * (NODE_W + GAP_X), y: row * (NODE_H + GAP_Y) }
  })
  const width = nodes.reduce((m, n) => Math.max(m, n.x + NODE_W), 0)
  const height = nodes.reduce((m, n) => Math.max(m, n.y + NODE_H), 0)
  return { nodes, edges: kept, width, height }
}
