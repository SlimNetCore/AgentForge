import { api } from '@/lib/api'
import type { Agent, PipelineEdge } from '@/lib/types'

export interface PreflightIssue {
  level: 'error' | 'warn'
  text: string
}

const WRITERS = /impl|dev|writ|code|slice|refactor|migr|fix|build|génér|gener|ecriv|écriv/i
const WRITE_TOOLS = ['fs_write', 'fs_edit']
/** Fournisseurs qui n'ont pas de clé dans le trousseau. */
const KEYLESS = ['ollama', 'claude_code']

/** Contrôle un pipeline avant son lancement : clés manquantes, modèles vides, agents qui ne pourront pas écrire, liens incohérents. */
export async function preflight(agents: Agent[], edges: PipelineEdge[], mode: 'graph' | 'harness'): Promise<PreflightIssue[]> {
  const issues: PreflightIssue[] = []
  if (agents.length === 0) return [{ level: 'error', text: 'Le pipeline ne contient aucun agent.' }]

  // Les nœuds non-IA n'ont ni clé, ni modèle, ni outils : ils sortent de ces contrôles.
  const nodes = new Set((await api.agentBadges().catch(() => [])).filter((b) => b.node).map((b) => b.agent_id))
  const all = agents
  agents = agents.filter((a) => !nodes.has(a.id))

  const byProvider = new Map<string, string[]>()
  for (const a of agents) byProvider.set(a.provider, [...(byProvider.get(a.provider) ?? []), a.name])
  for (const [provider, names] of byProvider) {
    if (KEYLESS.includes(provider)) continue
    const ok = await api.secretExists(`llm:${provider}`).catch(() => true)
    if (!ok) issues.push({ level: 'error', text: `Aucune clé API « ${provider} » dans Réglages (agents : ${names.slice(0, 4).join(', ')}${names.length > 4 ? '…' : ''}).` })
  }

  const noModel = agents.filter((a) => !a.model.trim())
  if (noModel.length > 0) issues.push({ level: 'error', text: `Modèle non choisi : ${noModel.map((a) => a.name).join(', ')}.` })

  const policies = await Promise.all(agents.map((a) => api.agentToolsGet(a.id).catch(() => null)))
  agents.forEach((a, i) => {
    const policy = policies[i]
    if (policy && WRITERS.test(`${a.name} ${a.role}`) && !WRITE_TOOLS.some((t) => policy.includes(t))) {
      issues.push({ level: 'warn', text: `« ${a.name} » semble devoir écrire du code mais n’a ni fs_write ni fs_edit (onglet Outils de l’agent).` })
    }
  })

  const ids = new Set(all.map((a) => a.id))
  const live = edges.filter((e) => ids.has(e.from_agent_id) && ids.has(e.to_agent_id))
  const linked = new Set(live.flatMap((e) => [e.from_agent_id, e.to_agent_id]))
  const lonely = agents.filter((a) => !linked.has(a.id))
  if (agents.length > 1 && lonely.length > 0) {
    issues.push({
      level: 'warn',
      text: `Sans lien, ${lonely.map((a) => `« ${a.name} »`).join(', ')} ${mode === 'harness' ? 'restent joignables par l’orchestrateur mais sans rôle dans le flux' : 'seront traités comme points d’entrée indépendants'}.`,
    })
  }
  const reviewers = new Set(live.filter((e) => ['review', 'loop', 'dialogue'].includes(e.kind)).map((e) => e.to_agent_id))
  const entries = agents.filter((a) => !live.some((e) => e.to_agent_id === a.id && !['review', 'loop', 'dialogue'].includes(e.kind)) && !reviewers.has(a.id))
  if (entries.length > 1 && mode === 'graph') issues.push({ level: 'warn', text: `${entries.length} points d’entrée (${entries.slice(0, 3).map((a) => a.name).join(', ')}…) : chacun reçoit la consigne.` })
  return issues
}
