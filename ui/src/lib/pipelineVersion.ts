import type { Agent, AgentOptions, Pipeline, PipelineEdge } from '@/lib/types'
import { edgeLabel } from '@/lib/ui'

/** Contenu d'une version de pipeline (les anciennes n'ont ni `agents` ni `settings`). */
export interface PipelineSnapshot {
  pipeline: Pipeline
  agent_ids: string[]
  edges: PipelineEdge[]
  agents?: { agent: Agent; tools: string[] | null; connections?: string[]; options?: Partial<AgentOptions>; skills?: string[] }[]
  settings?: Record<string, unknown>
}

const SETTING_LABELS: Record<string, string> = { params: 'Paramètres', goal: 'Objectif', mode: 'Mode et budget', eval: 'Jeux de tests', guardrails: 'Garde-fous' }

/** Valeurs par défaut masquées : seules les options réellement réglées apparaissent dans la comparaison. */
const isSet = (v: unknown) => !(v === null || v === undefined || v === false || v === 0 || v === '' || (Array.isArray(v) && v.length === 0))

/** Texte comparable d'une version : tout ce qui change le comportement du pipeline. */
export function snapshotAsText(content: string, agentsNow: Agent[]): string {
  const s = JSON.parse(content) as PipelineSnapshot
  const saved = new Map((s.agents ?? []).map((a) => [a.agent.id, a]))
  const name = (id: string) => saved.get(id)?.agent.name ?? agentsNow.find((a) => a.id === id)?.name ?? '(agent supprimé)'
  const out: string[] = [`Nom : ${s.pipeline.name}`, `Description : ${s.pipeline.description}`, `Actif : ${s.pipeline.enabled ? 'oui' : 'non'}`, '', 'Agents', ...s.agent_ids.map(name).sort().map((x) => `- ${x}`), '', 'Liens']
  out.push(
    ...s.edges
      .map((e) => `- ${name(e.from_agent_id)} → ${name(e.to_agent_id)} : ${edgeLabel(e.kind)}${['review', 'loop', 'dialogue'].includes(e.kind) ? ` (max ${e.max_iterations}${e.condition ? `, arrêt : ${e.condition.replace(/^contains:/, '')}` : ''})` : ''}`)
      .sort(),
  )
  for (const [key, label] of Object.entries(SETTING_LABELS)) {
    const v = s.settings?.[key]
    if (v !== undefined) out.push('', label, JSON.stringify(v, null, 2))
  }
  for (const a of [...(s.agents ?? [])].sort((x, y) => x.agent.name.localeCompare(y.agent.name))) {
    out.push('', `━━ Agent : ${a.agent.name} ━━`, `Rôle : ${a.agent.role}`, `Modèle : ${a.agent.provider} / ${a.agent.model}`, `Température : ${a.agent.temperature}`, `Itérations max : ${a.agent.max_iterations}`)
    out.push(`Outils : ${a.tools === null ? 'tous' : [...a.tools].sort().join(', ') || 'aucun'}`)
    if (a.connections?.length) out.push(`Connexions : ${[...a.connections].sort().join(', ')}`)
    if (a.skills?.length) out.push(`Skills : ${a.skills.length}`)
    for (const [k, v] of Object.entries(a.options ?? {}).sort(([x], [y]) => x.localeCompare(y))) {
      if (!isSet(v)) continue
      out.push(`Option ${k} : ${k === 'delegates' && Array.isArray(v) ? v.map((id) => name(String(id))).join(', ') : JSON.stringify(v)}`)
    }
    out.push('', a.agent.system_prompt)
  }
  return out.join('\n')
}
