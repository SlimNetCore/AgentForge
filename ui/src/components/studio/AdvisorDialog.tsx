import { Coins, Gauge, Lightbulb, Plug, RefreshCw, Wand2 } from 'lucide-react'
import { useCallback, useEffect, useMemo, useState } from 'react'

import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { analyzePipeline, mcpEntries, type Advice, type AdviceAction, type AdviceCategory, type AdvisorInput, type AdvisorReport, type McpServer } from '@/lib/advisor'
import { api, errorMessage } from '@/lib/api'
import type { Agent, PipelineDetail } from '@/lib/types'
import { cn } from '@/lib/utils'
import { useAppStore } from '@/stores/app'

const MCP = 'mcp:'

const CATEGORIES: { id: AdviceCategory; label: string; icon: typeof Coins }[] = [
  { id: 'tokens', label: 'Jetons', icon: Coins },
  { id: 'speed', label: 'Vitesse', icon: Gauge },
  { id: 'mcp', label: 'Serveurs MCP', icon: Plug },
]

const LEVELS = { high: { label: 'fort impact', className: 'border-red-500/50 text-red-400' }, medium: { label: 'impact moyen', className: 'border-amber-500/50 text-amber-300' }, low: { label: 'à envisager', className: 'text-muted-foreground' } } as const

const nf = (n: number) => Math.round(n).toLocaleString('fr-FR')

/** Rassemble tout ce que l'analyse doit connaître du pipeline. */
async function gather(agents: Agent[], detail: PipelineDetail): Promise<AdvisorInput> {
  const members = agents.filter((a) => detail.agent_ids.includes(a.id))
  const per = await Promise.all(
    members.map(async (a) => {
      const [skills, policy, catalog, connections, options] = await Promise.all([api.skillListForAgent(a.id), api.agentToolsGet(a.id), api.toolCatalog(a.id), api.agentConnectionsGet(a.id), api.agentOptionsGet(a.id)])
      // Une restriction d'outils réduit ce qui est réellement présenté à l'agent.
      const shown = policy ? catalog.filter((t) => policy.includes(t.name)).length : catalog.length
      return { id: a.id, skills, policy, shown, connections, options }
    }),
  )
  const [stats, mcp] = await Promise.all([api.agentStats(), api.settingsGet<{ servers?: McpServer[] }>('mcp_servers')])
  const map = <T,>(pick: (x: (typeof per)[number]) => T) => Object.fromEntries(per.map((x) => [x.id, pick(x)]))
  return {
    agents: members,
    edges: detail.edges,
    skills: map((x) => x.skills),
    toolPolicy: map((x) => x.policy),
    toolCount: map((x) => x.shown),
    connections: map((x) => x.connections),
    options: map((x) => x.options),
    stats,
    mcpServers: mcp?.servers ?? [],
  }
}

/** Remplace la sélection de serveurs MCP d'un agent, sans toucher à ses autres connexions. */
async function setAgentMcp(agentId: string, update: (picked: string[] | null) => string[] | null) {
  const current = await api.agentConnectionsGet(agentId)
  const others = current.filter((c) => !c.startsWith(MCP))
  const mine = current.filter((c) => c.startsWith(MCP))
  // `null` = aucune entrée : l'agent reçoit tous les serveurs.
  const picked = mine.length === 0 ? null : mine.filter((c) => c !== 'mcp:-').map((c) => c.slice(MCP.length))
  const next = update(picked)
  await api.agentConnectionsSet(agentId, next === null ? others : [...others, ...mcpEntries(next)])
}

async function apply(action: AdviceAction, pipelineId: string) {
  switch (action.type) {
    case 'remove_edge':
      return api.edgeDelete(action.edgeId)
    case 'set_review_iterations': {
      const e = action.edge
      await api.edgeDelete(e.id)
      await api.edgeAdd(pipelineId, e.from_agent_id, e.to_agent_id, e.kind, action.value, e.condition ?? null)
      return
    }
    case 'set_timeout': {
      const options = await api.agentOptionsGet(action.agentId)
      return api.agentOptionsSet(action.agentId, { ...options, timeout_secs: action.seconds })
    }
    case 'set_mcp':
      return setAgentMcp(action.agentId, () => action.servers)
    case 'add_mcp': {
      const stored = await api.settingsGet<{ servers?: McpServer[] }>('mcp_servers')
      const servers = stored?.servers ?? []
      if (!servers.some((s) => s.name === action.server.name)) await api.settingsSet('mcp_servers', { servers: [...servers, action.server] })
      // Un agent sans sélection reçoit déjà tous les serveurs : seuls ceux qui en ont une sont complétés.
      for (const id of action.agentIds) await setAgentMcp(id, (picked) => (picked === null ? null : [...picked, action.server.name]))
      return
    }
    case 'parallelize': {
      const e = action.edge
      await api.edgeDelete(e.id)
      for (const source of action.sources) await api.edgeAdd(pipelineId, source, e.to_agent_id, 'delegation', e.max_iterations, e.condition ?? null).catch(() => undefined)
      return
    }
  }
}

interface Props {
  detail: PipelineDetail
  /** Recharge le pipeline affiché après une modification. */
  onChanged: () => Promise<void> | void
}

/** Conseils d'optimisation du pipeline : jetons, vitesse d'exécution, serveurs MCP par agent. */
export function AdvisorDialog({ detail, onChanged }: Props) {
  const { agents, focusAgent } = useAppStore()
  const [open, setOpen] = useState(false)
  const [report, setReport] = useState<AdvisorReport | null>(null)
  const [category, setCategory] = useState<AdviceCategory | 'all'>('all')
  const [busy, setBusy] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [applied, setApplied] = useState(0)

  const analyze = useCallback(async () => {
    setError(null)
    try {
      setReport(analyzePipeline(await gather(agents, detail)))
    } catch (e) {
      setError(errorMessage(e))
    }
  }, [agents, detail])

  useEffect(() => {
    if (open) void analyze()
  }, [open, analyze])

  const run = async (key: string, actions: AdviceAction[]) => {
    setBusy(key)
    setError(null)
    try {
      for (const a of actions) await apply(a, detail.pipeline.id)
      setApplied((n) => n + actions.length)
      // Le rechargement du pipeline relance l'analyse (le détail change).
      await onChanged()
      await analyze()
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setBusy(null)
    }
  }

  const all = useMemo(() => report?.advice ?? [], [report])
  const shown = category === 'all' ? all : all.filter((a) => a.category === category)
  const count = (c: AdviceCategory) => all.filter((a) => a.category === c).length
  // Seules les sélections de serveurs MCP s'appliquent en bloc : elles ne changent pas le schéma.
  const bulk = shown.map((a) => a.action).filter((a): a is Extract<AdviceAction, { type: 'set_mcp' }> => a?.type === 'set_mcp')
  const agentName = (a: Advice) => agents.find((x) => x.id === a.agentId)?.name

  return (
    <>
      <Button size="sm" variant="outline" title="Analyser ce pipeline : jetons, vitesse, serveurs MCP" onClick={() => setOpen(true)}>
        <Lightbulb className="size-3.5" /> Conseils
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="flex max-h-[90vh] flex-col sm:max-w-3xl" data-testid="advisor">
          <DialogHeader>
            <DialogTitle>Conseils pour « {detail.pipeline.name} »</DialogTitle>
            <DialogDescription>Analyse de la configuration des agents, du schéma et de l’historique des exécutions. Rien n’est modifié sans votre clic.</DialogDescription>
          </DialogHeader>

          {report && (
            <dl className="grid grid-cols-3 gap-2 text-xs">
              <div className="rounded-md border p-2">
                <dt className="text-muted-foreground">Jetons fixes, tous agents réunis</dt>
                <dd className="text-base font-semibold">≈ {nf(report.fixedTokens)}</dd>
                <dd className="text-muted-foreground">instructions, skills et outils : renvoyés à chaque appel du modèle</dd>
              </div>
              <div className="rounded-md border p-2">
                <dt className="text-muted-foreground">Chaîne la plus longue</dt>
                <dd className="text-base font-semibold">
                  {report.criticalPath.length} agent{report.criticalPath.length > 1 ? 's' : ''}
                  {report.criticalSeconds ? ` · ≈ ${nf(report.criticalSeconds / 60)} min` : ''}
                </dd>
                <dd className="truncate text-muted-foreground" title={report.criticalPath.join(' → ')}>
                  {report.criticalPath.join(' → ') || '—'}
                </dd>
              </div>
              <div className="rounded-md border p-2">
                <dt className="text-muted-foreground">Conseils</dt>
                <dd className="text-base font-semibold">{all.length}</dd>
                <dd className="text-muted-foreground">{applied > 0 ? `${applied} appliqué${applied > 1 ? 's' : ''} dans cette fenêtre` : `dont ${all.filter((a) => a.level === 'high').length} à fort impact`}</dd>
              </div>
            </dl>
          )}

          <div className="flex flex-wrap items-center gap-1.5">
            <button type="button" onClick={() => setCategory('all')} className={cn('rounded-md border px-2 py-1 text-xs', category === 'all' ? 'bg-accent font-medium' : 'text-muted-foreground hover:bg-accent/50')}>
              Tous ({all.length})
            </button>
            {CATEGORIES.map((c) => (
              <button key={c.id} type="button" onClick={() => setCategory(c.id)} className={cn('flex items-center gap-1 rounded-md border px-2 py-1 text-xs', category === c.id ? 'bg-accent font-medium' : 'text-muted-foreground hover:bg-accent/50')}>
                <c.icon className="size-3" /> {c.label} ({count(c.id)})
              </button>
            ))}
            <div className="ml-auto flex gap-1.5">
              {bulk.length > 1 && (
                <Button size="xs" variant="outline" disabled={busy !== null} title="Applique à chaque agent la sélection de serveurs MCP conseillée" onClick={() => void run('bulk', bulk)}>
                  <Wand2 className="size-3" /> Ajuster les MCP de {bulk.length} agents
                </Button>
              )}
              <Button size="xs" variant="ghost" disabled={busy !== null} onClick={() => void analyze()}>
                <RefreshCw className="size-3" /> Réanalyser
              </Button>
            </div>
          </div>

          {error && <p className="text-sm text-destructive">{error}</p>}

          <ul className="grid min-h-0 flex-1 gap-2 overflow-y-auto pr-1">
            {!report && !error && <li className="text-sm text-muted-foreground">Analyse en cours…</li>}
            {report && shown.length === 0 && <li className="rounded-md border p-3 text-sm text-muted-foreground">Rien à signaler ici : la configuration est déjà sobre.</li>}
            {shown.map((a) => {
              const cat = CATEGORIES.find((c) => c.id === a.category) ?? CATEGORIES[0]
              return (
                <li key={a.id} className="grid gap-1.5 rounded-md border p-3" data-testid="advice">
                  <div className="flex items-start gap-2">
                    <cat.icon className="mt-0.5 size-4 shrink-0 text-muted-foreground" />
                    <span className="min-w-0 flex-1 text-sm font-medium">{a.title}</span>
                    <Badge variant="outline" className={cn('shrink-0', LEVELS[a.level].className)}>
                      {LEVELS[a.level].label}
                    </Badge>
                  </div>
                  <p className="text-xs leading-5 text-muted-foreground">{a.detail}</p>
                  <div className="flex flex-wrap items-center gap-2">
                    {a.gain && <span className="text-xs text-emerald-400">Gain : {a.gain}</span>}
                    <div className="ml-auto flex gap-1.5">
                      {a.agentId && (
                        <Button
                          size="xs"
                          variant="ghost"
                          title="Fermer et ouvrir cet agent dans le Studio"
                          onClick={() => {
                            setOpen(false)
                            focusAgent(a.agentId ?? null)
                          }}
                        >
                          Ouvrir {agentName(a) ?? 'l’agent'}
                        </Button>
                      )}
                      {a.action && (
                        <Button size="xs" variant="outline" disabled={busy !== null} onClick={() => a.action && void run(a.id, [a.action])}>
                          <Wand2 className="size-3" /> {busy === a.id ? 'Application…' : a.action.label}
                        </Button>
                      )}
                    </div>
                  </div>
                </li>
              )
            })}
          </ul>
        </DialogContent>
      </Dialog>
    </>
  )
}
