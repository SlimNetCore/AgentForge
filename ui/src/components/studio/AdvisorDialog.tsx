import { CheckCircle2, Coins, Gauge, Lightbulb, Loader2, MinusCircle, Plug, RefreshCw, Scissors, Wand2, XCircle } from 'lucide-react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'

import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { analyzePipeline, CONDENSED_KEY, condensedKey, mcpEntries, textSignature, tokensOf, type Advice, type AdviceAction, type AdviceCategory, type AdvisorInput, type AdvisorReport, type McpServer, type RewriteTarget } from '@/lib/advisor'
import { api, errorMessage } from '@/lib/api'
import { parseSkill, serializeSkill } from '@/lib/skill'
import type { Agent, PipelineDetail } from '@/lib/types'
import { cn } from '@/lib/utils'
import { useAppStore } from '@/stores/app'

const MCP = 'mcp:'

const CATEGORIES: { id: AdviceCategory; label: string; icon: typeof Coins }[] = [
  { id: 'tokens', label: 'Jetons', icon: Coins },
  { id: 'speed', label: 'Vitesse', icon: Gauge },
  { id: 'mcp', label: 'Serveurs MCP', icon: Plug },
]

const LEVELS = { high: { label: 'fort impact', className: 'border-state-error/50 text-state-error' }, medium: { label: 'impact moyen', className: 'border-state-waiting/50 text-state-waiting' }, low: { label: 'à envisager', className: 'text-muted-foreground' } } as const

const nf = (n: number) => Math.round(n).toLocaleString('fr-FR')

/** Rassemble tout ce que l'analyse doit connaître du pipeline. */
/** Événement qui ouvre le conseiller (émis par la pastille d'alerte d'un nœud du canevas). */
export const OPEN_ADVISOR = 'agentforge:open-advisor'

/**
 * Rassemble ce que le conseiller analyse. `withModels: false` évite d'interroger les fournisseurs
 * (appel réseau) : assez pour signaler les remarques sur le canevas.
 */
export async function gather(agents: Agent[], detail: PipelineDetail, withModels = true): Promise<AdvisorInput> {
  const members = agents.filter((a) => detail.agent_ids.includes(a.id))
  const per = await Promise.all(
    members.map(async (a) => {
      const [skills, policy, catalog, connections, options] = await Promise.all([api.skillListForAgent(a.id), api.agentToolsGet(a.id), api.toolCatalog(a.id), api.agentConnectionsGet(a.id), api.agentOptionsGet(a.id)])
      // Une restriction d'outils réduit ce qui est réellement présenté à l'agent.
      const shown = policy ? catalog.filter((t) => policy.includes(t.name)).length : catalog.length
      return { id: a.id, skills, policy, shown, names: (policy ? catalog.filter((t) => policy.includes(t.name)) : catalog).map((t) => t.name), connections, options }
    }),
  )
  const [stats, mcp, toolUsage, condensed] = await Promise.all([
    api.agentStats(),
    api.settingsGet<{ servers?: McpServer[] }>('mcp_servers'),
    api.agentToolUsage(),
    api.settingsGet<Record<string, string>>(CONDENSED_KEY).catch(() => null),
  ])
  // Sert à proposer un modèle plus léger qui existe vraiment ; un fournisseur injoignable donne une liste vide.
  const providers = [...new Set(members.map((a) => a.provider))]
  const models = Object.fromEntries(withModels ? await Promise.all(providers.map(async (p) => [p, await api.llmModels(p).catch(() => [] as string[])] as const)) : [])
  const map = <T,>(pick: (x: (typeof per)[number]) => T) => Object.fromEntries(per.map((x) => [x.id, pick(x)]))
  return {
    agents: members,
    edges: detail.edges,
    skills: map((x) => x.skills),
    condensed: condensed ?? {},
    toolPolicy: map((x) => x.policy),
    toolCount: map((x) => x.shown),
    toolNames: map((x) => x.names),
    toolUsage,
    connections: map((x) => x.connections),
    options: map((x) => x.options),
    stats,
    mcpServers: mcp?.servers ?? [],
    models,
  }
}

/** Note des textes comme déjà raccourcis ou déjà denses : le conseiller ne les reproposera que s'ils changent. */
async function markCondensed(entries: { kind: 'skill' | 'prompt'; id: string; text: string }[]) {
  if (entries.length === 0) return
  const current = (await api.settingsGet<Record<string, string>>(CONDENSED_KEY).catch(() => null)) ?? {}
  for (const e of entries) current[condensedKey(e.kind, e.id)] = textSignature(e.text)
  await api.settingsSet(CONDENSED_KEY, current)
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

async function apply(action: AdviceAction, pipelineId: string): Promise<void> {
  switch (action.type) {
    case 'batch':
      for (const a of action.actions) await apply(a, pipelineId)
      return
    case 'set_tools':
      return api.agentToolsSet(action.agentId, action.tools)
    case 'reject_skills':
      for (const s of action.skills) await api.skillSetStatus(s.id, 'rejected')
      return
    case 'set_model': {
      const agent = (await api.agentList()).find((a) => a.id === action.agentId)
      if (agent) await api.agentUpdate({ ...agent, model: action.model })
      return
    }
    case 'set_light_model': {
      const options = await api.agentOptionsGet(action.agentId)
      return api.agentOptionsSet(action.agentId, { ...options, light_model: action.model })
    }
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
      // Les autres agents du pipeline ne doivent pas hériter du nouveau serveur : ceux qui recevaient
      // « tous les serveurs » gardent exactement ceux d'avant.
      const before = servers.map((s) => s.name).filter((n) => n && n !== action.server.name)
      for (const id of action.others) await setAgentMcp(id, (picked) => (picked === null ? before : picked))
      return
    }
    case 'parallelize': {
      const e = action.edge
      await api.edgeDelete(e.id)
      for (const source of action.sources) await api.edgeAdd(pipelineId, source, e.to_agent_id, 'delegation', e.max_iterations, e.condition ?? null).catch(() => undefined)
      return
    }
    case 'set_iterations': {
      const current = await api.agentList()
      for (const agent of current.filter((a) => action.agentIds.includes(a.id))) await api.agentUpdate({ ...agent, max_iterations: action.value })
      return
    }
    case 'remove_agent':
      return api.pipelineAgentRemove(pipelineId, action.agentId)
  }
}

interface Props {
  detail: PipelineDetail
  /** Recharge le pipeline affiché après une modification. */
  onChanged: () => Promise<void> | void
}

/** Ce que chaque action change, en une phrase, pour la validation avant application. */
function describe(action: AdviceAction, name: (id: string) => string): string {
  switch (action.type) {
    case 'batch':
      return action.summary
    case 'set_tools':
      return `Limite ${name(action.agentId)} à ${action.tools.length} outils : ${action.tools.join(', ')}. Se rétablit dans son onglet Outils.`
    case 'reject_skills':
      return `Désactive ${action.skills.length} skill${action.skills.length > 1 ? 's' : ''} appris (${action.skills.map((s) => s.name).join(', ')}). Ils restent dans l’onglet Skills, où vous pouvez les réapprouver.`
    case 'set_model':
      return `${name(action.agentId)} utilisera « ${action.model} ». L’ancien réglage reste dans l’historique des versions de l’agent.`
    case 'set_light_model':
      return `Le plan et les résumés d’historique de ${name(action.agentId)} utiliseront « ${action.model} » ; son travail reste sur son modèle. Se rétablit dans son onglet Comportement.`
    case 'remove_edge':
      return 'Supprime ce lien du schéma.'
    case 'set_review_iterations':
      return `Limite la boucle de revue à ${action.value} allers-retours.`
    case 'set_timeout':
      return `Fixe la durée maximale d’une tentative de ${name(action.agentId)} à ${Math.round(action.seconds / 60)} min.`
    case 'set_mcp':
      return action.servers.length === 0 ? `${name(action.agentId)} ne reçoit plus aucun serveur MCP.` : `${name(action.agentId)} ne reçoit plus que : ${action.servers.join(', ')}.`
    case 'add_mcp':
      return `Ajoute le serveur « ${action.server.name} » aux paramètres (${action.server.command} ${action.server.args.join(' ')}) et le donne à : ${action.agentIds.map(name).join(', ')}. Les autres agents de ce pipeline gardent leurs serveurs actuels.`
    case 'parallelize':
      return `Débranche ${name(action.edge.to_agent_id)} de ${name(action.edge.from_agent_id)} et le relie à : ${action.sources.map(name).join(', ')}.`
    case 'set_iterations':
      return `Fixe la limite à ${action.value} étapes pour ${action.agentIds.length} agent${action.agentIds.length > 1 ? 's' : ''}.`
    case 'remove_agent':
      return `Retire ${name(action.agentId)} de ce pipeline (l’agent lui-même est conservé).`
  }
}

interface Outcome {
  title: string
  status: 'done' | 'skipped' | 'failed'
  note?: string
}

/** Version courte d'un texte, rédigée par un modèle, en attente de validation. */
interface Proposal {
  target: RewriteTarget
  model: string
  status: 'waiting' | 'ready' | 'same' | 'failed'
  before: string
  after: string
  note?: string
}

const keyOf = (t: RewriteTarget) => `rw:${t.kind}:${t.id}`

/** Conseils d'optimisation du pipeline : jetons, vitesse d'exécution, serveurs MCP par agent. */
export function AdvisorDialog({ detail, onChanged }: Props) {
  const { agents, focusAgent } = useAppStore()
  const [open, setOpen] = useState(false)
  const [report, setReport] = useState<AdvisorReport | null>(null)
  const [category, setCategory] = useState<AdviceCategory | 'all'>('all')
  const [busy, setBusy] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [applied, setApplied] = useState(0)
  /** `select` : choix des conseils à appliquer ; `result` : bilan de l'application. */
  const [mode, setMode] = useState<'browse' | 'select' | 'rewrite' | 'result'>('browse')
  const [proposals, setProposals] = useState<Proposal[]>([])
  /** Propositions de texte cochées pour enregistrement. */
  const [keep, setKeep] = useState<Set<string>>(new Set())
  /** Numéro de la rédaction en cours : en changer interrompt la précédente. */
  const runId = useRef(0)
  const [picked, setPicked] = useState<Set<string>>(new Set())
  const [outcomes, setOutcomes] = useState<Outcome[]>([])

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
  useEffect(() => {
    const show = () => setOpen(true)
    window.addEventListener(OPEN_ADVISOR, show)
    return () => window.removeEventListener(OPEN_ADVISOR, show)
  }, [])
  useEffect(() => {
    if (!open) {
      runId.current++
      setMode('browse')
    }
  }, [open])

  /** Fait rédiger une version courte de chaque texte, l'une après l'autre ; rien n'est enregistré ici. */
  const startRewrite = async (wanted: RewriteTarget[], carried: Outcome[] = []) => {
    const id = ++runId.current
    setOutcomes(carried)
    setKeep(new Set())
    setProposals(wanted.map((t) => ({ target: t, model: agents.find((a) => a.id === t.agentId)?.model ?? '', status: 'waiting', before: '', after: '' })))
    setMode('rewrite')
    setBusy('rewrite')
    setError(null)
    const dense: { kind: 'skill' | 'prompt'; id: string; text: string }[] = []
    try {
      const [list, skills] = await Promise.all([api.agentList(), api.skillList()])
      for (const t of wanted) {
        if (runId.current !== id) return
        const update = (patch: Partial<Proposal>) => {
          if (runId.current === id) setProposals((cur) => cur.map((p) => (keyOf(p.target) === keyOf(t) ? { ...p, ...patch } : p)))
        }
        try {
          const agent = list.find((a) => a.id === t.agentId)
          if (!agent) throw new Error('agent introuvable')
          let before: string
          let after: string
          if (t.kind === 'skill') {
            const skill = skills.find((x) => x.id === t.id)
            if (!skill) throw new Error('skill introuvable')
            before = skill.content
            // Seules les instructions sont réécrites : le nom, la description et les outils autorisés ne bougent pas.
            const doc = parseSkill(before)
            const body = await api.textCondense(agent.provider, agent.model, 'skill', doc ? doc.body : before)
            after = doc ? serializeSkill({ ...doc, body }) : body
          } else {
            before = agent.system_prompt
            after = await api.textCondense(agent.provider, agent.model, 'prompt', before)
          }
          // Moins de 10 % de gain : le texte était déjà dense, le remplacer ne vaut pas le risque.
          const worth = tokensOf(after) <= tokensOf(before) * 0.9
          if (!worth) dense.push({ kind: t.kind, id: t.id, text: before })
          update({ before, after, status: worth ? 'ready' : 'same' })
        } catch (e) {
          update({ status: 'failed', note: errorMessage(e) })
        }
      }
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      // Un texte jugé dense n'est plus proposé tant qu'il ne change pas : le conseil disparaît de la liste et du canevas.
      if (dense.length > 0) {
        await markCondensed(dense).catch(() => undefined)
        await Promise.resolve(onChanged()).catch(() => undefined)
        await analyze()
      }
      if (runId.current === id) setBusy(null)
    }
  }

  /** Enregistre les versions courtes cochées. L'ancienne version de chaque texte reste dans son historique. */
  const saveRewrites = async () => {
    const chosen = proposals.filter((p) => p.status === 'ready' && keep.has(keyOf(p.target)))
    if (chosen.length === 0) return
    setBusy('save')
    setError(null)
    const results: Outcome[] = [...outcomes]
    try {
      for (const p of chosen) {
        const title = `${p.target.name} : ${nf(tokensOf(p.before))} → ${nf(tokensOf(p.after))} jetons`
        try {
          if (p.target.kind === 'skill') await api.skillUpdate(p.target.id, p.after)
          else {
            const agent = (await api.agentList()).find((a) => a.id === p.target.id)
            if (!agent) throw new Error('agent introuvable')
            await api.agentUpdate({ ...agent, system_prompt: p.after })
          }
          // La version courte ne sera pas reproposée au raccourcissement tant qu'elle ne change pas.
          await markCondensed([{ kind: p.target.kind, id: p.target.id, text: p.after }]).catch(() => undefined)
          results.push({ title, status: 'done' })
        } catch (e) {
          results.push({ title: p.target.name, status: 'failed', note: errorMessage(e) })
        }
      }
      setApplied((n) => n + results.length - outcomes.length - results.slice(outcomes.length).filter((r) => r.status !== 'done').length)
      setOutcomes(results)
      setMode('result')
      await onChanged()
      await analyze()
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setBusy(null)
    }
  }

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

  /** Applique les conseils cochés, un par un. */
  const applyPicked = async () => {
    const chosen = (report?.advice ?? []).filter((a) => a.action && picked.has(a.id))
    const texts = targets.filter((t) => picked.has(keyOf(t)))
    if (chosen.length === 0) {
      if (texts.length > 0) void startRewrite(texts)
      return
    }
    setBusy('picked')
    setError(null)
    const results: Outcome[] = []
    try {
      // Le schéma d'avant reste restaurable depuis « Historique ».
      await api.pipelineSnapshot(detail.pipeline.id, 'avant application des conseils').catch(() => undefined)
      for (const wanted of chosen) {
        try {
          // Chaque changement peut en rendre un autre inutile ou en modifier le détail : le conseil est
          // recalculé sur l'état courant avant d'être appliqué.
          const [list, current] = await Promise.all([api.agentList(), api.pipelineDetail(detail.pipeline.id)])
          const fresh = analyzePipeline(await gather(list, current)).advice.find((a) => a.id === wanted.id)
          if (!fresh?.action) {
            results.push({ title: wanted.title, status: 'skipped', note: 'devenu sans objet après les changements précédents' })
            continue
          }
          await apply(fresh.action, detail.pipeline.id)
          results.push({ title: wanted.title, status: 'done' })
        } catch (e) {
          results.push({ title: wanted.title, status: 'failed', note: errorMessage(e) })
        }
      }
      setApplied((n) => n + results.filter((r) => r.status === 'done').length)
      setOutcomes(results)
      setPicked(new Set())
      await onChanged()
      await analyze()
      // Les textes cochés passent ensuite par la rédaction puis la validation de chaque version courte.
      if (texts.length > 0) {
        void startRewrite(texts, results)
        return
      }
      setMode('result')
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setBusy((b) => (b === 'picked' ? null : b))
    }
  }

  const all = useMemo(() => report?.advice ?? [], [report])
  const actionable = all.filter((a) => a.action)
  /** Textes à raccourcir, une fois chacun : un même skill sert souvent à plusieurs agents. */
  const targets = useMemo(() => {
    const seen = new Map<string, RewriteTarget>()
    for (const a of all) for (const t of a.rewrite ?? []) if (!seen.has(keyOf(t))) seen.set(keyOf(t), t)
    return [...seen.values()]
  }, [all])
  const selectable = [...actionable.map((a) => a.id), ...targets.map(keyOf)]
  const ready = proposals.filter((p) => p.status === 'ready')
  const written = proposals.filter((p) => p.status !== 'waiting').length
  const toggle = (id: string) =>
    setPicked((cur) => {
      const next = new Set(cur)
      if (next.has(id)) next.delete(id)
      else next.add(id)
      return next
    })
  const nameOf = (id: string) => agents.find((x) => x.id === id)?.name ?? 'cet agent'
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

          {mode === 'browse' && (
            <>
          <details className="rounded-md border px-3 py-2 text-xs text-muted-foreground" data-testid="advisor-basis">
            <summary className="cursor-pointer font-medium text-foreground">Sur quoi se basent ces conseils ?</summary>
            <ul className="mt-2 grid list-disc gap-1 pl-4">
              <li>
                <b>La configuration des agents</b> : longueur des instructions et des skills (estimée à un jeton pour quatre caractères), nombre d’outils présentés (environ 150 jetons par outil), limite d’étapes, modèle, serveurs MCP attribués.
              </li>
              <li>
                <b>Le schéma</b> : les liens entre agents, d’où la chaîne la plus longue, les liens redondants, les agents isolés et les relecteurs placés l’un derrière l’autre.
              </li>
              <li>
                <b>L’historique des exécutions</b> : jetons consommés, durée moyenne, rejets en revue, appels d’outil en échec, et les outils que chaque agent a réellement appelés.
              </li>
              <li>
                <b>Le rôle de chaque agent</b> : des mots-clés dans son nom, son rôle et le début de ses instructions, pour les serveurs MCP. C’est la partie la moins sûre : relisez ces propositions.
              </li>
            </ul>
            <p className="mt-2">L’analyse n’appelle aucun modèle d’IA : elle applique des règles fixes, elle est instantanée et gratuite, mais elle ne lit pas le sens des instructions. Seules les « versions courtes » sont rédigées par un modèle (celui de l’agent, un appel payant par texte), et uniquement quand vous le demandez.Les seuils (3 000 jetons de skills, 12 outils, 40 étapes, 5 agents à la suite) sont des repères, pas des mesures.</p>
          </details>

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
              {selectable.length > 0 && (
                <Button
                  size="xs"
                  disabled={busy !== null}
                  title="Choisir les conseils et les serveurs MCP à appliquer, puis valider"
                  onClick={() => {
                    setPicked(new Set())
                    setMode('select')
                  }}
                >
                  <Wand2 className="size-3" /> Appliquer des conseils…
                </Button>
              )}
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
                    {a.gain && <span className="text-xs text-state-success">Gain : {a.gain}</span>}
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
                      {!a.action && !a.rewrite?.length && <span className="self-center text-[11px] text-muted-foreground">à régler à la main</span>}
                      {a.rewrite && a.rewrite.length > 0 && (
                        <Button size="xs" variant="outline" disabled={busy !== null} title="Le modèle de l’agent rédige une version plus courte ; vous comparez puis validez" onClick={() => void startRewrite(a.rewrite ?? [])}>
                          <Scissors className="size-3" /> Proposer {a.rewrite.length > 1 ? `${a.rewrite.length} versions courtes` : 'une version courte'}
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
            </>
          )}

          {mode === 'select' && (
            <div className="flex min-h-0 flex-1 flex-col gap-2" data-testid="advisor-select">
              <div className="flex flex-wrap items-center gap-2 text-sm">
                <span className="font-medium">Cochez ce que vous voulez appliquer</span>
                <span className="text-xs text-muted-foreground">
                  {picked.size} sur {selectable.length}
                </span>
                <label className="ml-auto flex cursor-pointer items-center gap-2 rounded-md border px-2 py-1 text-xs font-medium" data-testid="select-all">
                  <input
                    type="checkbox"
                    checked={picked.size === selectable.length && selectable.length > 0}
                    ref={(el) => {
                      if (el) el.indeterminate = picked.size > 0 && picked.size < selectable.length
                    }}
                    onChange={(e) => setPicked(e.target.checked ? new Set(selectable) : new Set())}
                  />
                  Tout sélectionner
                </label>
              </div>
              <div className="grid min-h-0 flex-1 gap-3 overflow-y-auto pr-1">
                {[
                  { title: 'Améliorations du pipeline', items: actionable.filter((a) => a.category !== 'mcp') },
                  { title: 'Serveurs MCP', items: actionable.filter((a) => a.category === 'mcp') },
                ]
                  .filter((g) => g.items.length > 0)
                  .map((g) => (
                    <section key={g.title} className="grid gap-1.5">
                      <div className="text-xs font-medium tracking-wide text-muted-foreground uppercase">
                        {g.title} ({g.items.length})
                      </div>
                      {g.items.map((a) => (
                        <label key={a.id} className={cn('flex cursor-pointer items-start gap-2 rounded-md border p-2', picked.has(a.id) && 'border-primary bg-primary/5')} data-testid="advice-choice">
                          <input type="checkbox" className="mt-1" checked={picked.has(a.id)} onChange={() => toggle(a.id)} />
                          <span className="grid min-w-0 flex-1 gap-0.5">
                            <span className="text-sm font-medium">{a.title}</span>
                            {a.action && <span className="text-xs text-foreground/80">{describe(a.action, nameOf)}</span>}
                            {a.gain && <span className="text-xs text-state-success">Gain : {a.gain}</span>}
                          </span>
                          <Badge variant="outline" className={cn('shrink-0', LEVELS[a.level].className)}>
                            {LEVELS[a.level].label}
                          </Badge>
                        </label>
                      ))}
                    </section>
                  ))}
                {targets.length > 0 && (
                  <section className="grid gap-1.5">
                    <div className="text-xs font-medium tracking-wide text-muted-foreground uppercase">Textes à raccourcir ({targets.length})</div>
                    <p className="text-xs text-muted-foreground">Le modèle de l’agent rédige une version plus courte de chaque texte coché (un appel payant par texte). Rien n’est remplacé avant que vous ayez comparé et validé chaque version.</p>
                    {targets.map((t) => (
                      <label key={keyOf(t)} className={cn('flex cursor-pointer items-start gap-2 rounded-md border p-2', picked.has(keyOf(t)) && 'border-primary bg-primary/5')} data-testid="rewrite-choice">
                        <input type="checkbox" className="mt-1" checked={picked.has(keyOf(t))} onChange={() => toggle(keyOf(t))} />
                        <span className="grid min-w-0 flex-1 gap-0.5">
                          <span className="text-sm font-medium">{t.kind === 'skill' ? `Skill « ${t.name} »` : t.name}</span>
                          <span className="text-xs text-foreground/80">
                            Environ {nf(t.tokens)} jetons aujourd’hui · proposition rédigée par {agents.find((a) => a.id === t.agentId)?.model ?? 'le modèle de l’agent'}
                          </span>
                        </span>
                      </label>
                    ))}
                  </section>
                )}
              </div>
              <p className="text-xs text-muted-foreground">Le schéma actuel est enregistré dans « Historique » avant l’application : vous pourrez le restaurer. Les réglages d’agents (limite d’étapes, serveurs MCP, durée maximale) se rétablissent dans la fiche de chaque agent.</p>
              <div className="flex justify-end gap-2">
                <Button variant="outline" disabled={busy !== null} onClick={() => setMode('browse')}>
                  Annuler
                </Button>
                <Button disabled={busy !== null || picked.size === 0} onClick={() => void applyPicked()}>
                  <Wand2 className="size-3.5" /> {busy === 'picked' ? 'Application en cours…' : `Valider et appliquer (${picked.size})`}
                </Button>
              </div>
            </div>
          )}

          {mode === 'rewrite' && (
            <div className="flex min-h-0 flex-1 flex-col gap-2" data-testid="advisor-rewrite">
              <div className="flex flex-wrap items-center gap-2 text-sm">
                <span className="font-medium">Versions courtes proposées</span>
                <span className="flex items-center gap-1 text-xs text-muted-foreground">
                  {busy === 'rewrite' && <Loader2 className="size-3 animate-spin" />}
                  {written} sur {proposals.length} rédigée{proposals.length > 1 ? 's' : ''}
                </span>
                {ready.length > 0 && (
                  <label className="ml-auto flex cursor-pointer items-center gap-2 rounded-md border px-2 py-1 text-xs font-medium" data-testid="rewrite-all">
                    <input
                      type="checkbox"
                      checked={keep.size === ready.length}
                      ref={(el) => {
                        if (el) el.indeterminate = keep.size > 0 && keep.size < ready.length
                      }}
                      onChange={(e) => setKeep(e.target.checked ? new Set(ready.map((p) => keyOf(p.target))) : new Set())}
                    />
                    Tout sélectionner
                  </label>
                )}
              </div>
              {error && <p className="text-sm text-destructive">{error}</p>}
              <ul className="grid min-h-0 flex-1 content-start gap-2 overflow-y-auto pr-1">
                {proposals.map((p) => {
                  const k = keyOf(p.target)
                  const [was, now] = [tokensOf(p.before), tokensOf(p.after)]
                  return (
                    <li key={k} className={cn('grid gap-1 rounded-md border p-2', keep.has(k) && 'border-primary bg-primary/5')} data-testid="proposal">
                      <label className={cn('flex items-start gap-2', p.status === 'ready' && 'cursor-pointer')}>
                        <input
                          type="checkbox"
                          className="mt-1"
                          disabled={p.status !== 'ready'}
                          checked={keep.has(k)}
                          onChange={() =>
                            setKeep((cur) => {
                              const next = new Set(cur)
                              if (next.has(k)) next.delete(k)
                              else next.add(k)
                              return next
                            })
                          }
                        />
                        <span className="grid min-w-0 flex-1 gap-0.5">
                          <span className="text-sm font-medium">{p.target.kind === 'skill' ? `Skill « ${p.target.name} »` : p.target.name}</span>
                          {p.status === 'waiting' && <span className="text-xs text-muted-foreground">Rédaction par {p.model || 'le modèle de l’agent'}…</span>}
                          {p.status === 'ready' && (
                            <span className="text-xs text-state-success">
                              {nf(was)} → {nf(now)} jetons (−{Math.round((1 - now / Math.max(1, was)) * 100)} %)
                            </span>
                          )}
                          {p.status === 'same' && <span className="text-xs text-muted-foreground">Déjà dense : la proposition ne gagne presque rien ({nf(was)} → {nf(now)} jetons). Texte laissé tel quel ; il ne sera plus proposé tant qu’il ne change pas.</span>}
                          {p.status === 'failed' && <span className="text-xs text-state-error">Échec : {p.note}</span>}
                        </span>
                      </label>
                      {p.status === 'ready' && (
                        <details className="text-xs">
                          <summary className="cursor-pointer text-muted-foreground">Comparer l’avant et l’après</summary>
                          <div className="mt-1 grid grid-cols-2 gap-2">
                            {[
                              { title: 'Avant', text: p.before },
                              { title: 'Après', text: p.after },
                            ].map((side) => (
                              <div key={side.title} className="grid min-w-0 gap-1">
                                <span className="font-medium text-muted-foreground">{side.title}</span>
                                <pre className="max-h-72 overflow-auto rounded border bg-muted/30 p-2 font-mono text-[11px] leading-4 whitespace-pre-wrap">{side.text}</pre>
                              </div>
                            ))}
                          </div>
                        </details>
                      )}
                    </li>
                  )
                })}
              </ul>
              <p className="text-xs text-muted-foreground">Relisez l’après avant de valider : un modèle peut supprimer une règle en raccourcissant. L’ancienne version de chaque texte reste dans son historique des versions, d’où vous pouvez la restaurer. Un skill modifié l’est pour tous les agents qui l’utilisent.</p>
              <div className="flex justify-end gap-2">
                <Button
                  variant="outline"
                  disabled={busy === 'save'}
                  onClick={() => {
                    runId.current++
                    setBusy(null)
                    setMode(outcomes.length > 0 ? 'result' : 'browse')
                  }}
                >
                  {busy === 'rewrite' ? 'Arrêter' : ready.length === 0 ? 'Fermer' : 'Ne rien remplacer'}
                </Button>
                <Button disabled={busy !== null || keep.size === 0} onClick={() => void saveRewrites()}>
                  <Scissors className="size-3.5" /> {busy === 'save' ? 'Enregistrement…' : `Remplacer par les versions courtes (${keep.size})`}
                </Button>
              </div>
            </div>
          )}

          {mode === 'result' && (
            <div className="flex min-h-0 flex-1 flex-col gap-2" data-testid="advisor-result">
              <div className="text-sm font-medium">
                {outcomes.filter((o) => o.status === 'done').length} modification{outcomes.filter((o) => o.status === 'done').length > 1 ? 's' : ''} appliquée{outcomes.filter((o) => o.status === 'done').length > 1 ? 's' : ''} sur {outcomes.length}
              </div>
              <ul className="grid min-h-0 flex-1 content-start gap-1 overflow-y-auto pr-1">
                {outcomes.map((o, i) => {
                  const Icon = o.status === 'done' ? CheckCircle2 : o.status === 'skipped' ? MinusCircle : XCircle
                  return (
                    <li key={i} className="flex items-start gap-2 text-sm">
                      <Icon className={cn('mt-0.5 size-4 shrink-0', o.status === 'done' ? 'text-state-success' : o.status === 'skipped' ? 'text-muted-foreground' : 'text-state-error')} />
                      <span>
                        {o.title}
                        {o.note && <span className="block text-xs text-muted-foreground">{o.status === 'failed' ? `Échec : ${o.note}` : `Non appliqué : ${o.note}`}</span>}
                      </span>
                    </li>
                  )
                })}
              </ul>
              <p className="text-xs text-muted-foreground">Le schéma d’avant est dans « Historique », sous le nom « avant application des conseils ».</p>
              <div className="flex justify-end">
                <Button variant="outline" onClick={() => setMode('browse')}>
                  Voir les conseils restants ({all.length})
                </Button>
              </div>
            </div>
          )}

        </DialogContent>
      </Dialog>
    </>
  )
}
