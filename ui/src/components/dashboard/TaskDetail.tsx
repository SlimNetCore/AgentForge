import { BudgetMeter } from './BudgetMeter'
import { AlertTriangle, Braces, Brain, FoldVertical, Gavel, LifeBuoy, MessageCircleQuestion, RotateCw, Users, CheckCircle2, ChevronDown, ChevronRight, CircleDot, ListChecks, LogIn, Printer, Rewind, ShieldCheck, Wrench } from 'lucide-react'
import { useCallback, useEffect, useMemo, useState } from 'react'

import { DiffView, diffStats } from '@/components/DiffView'
import { FilePreview, producedFile, producedFiles } from '@/components/FilePreview'
import { LiveStreams } from '@/components/LiveStreams'
import { RichText } from '@/components/RichText'
import { Button } from '@/components/ui/button'
import { ApprovalPanel, RunControls } from './RunControls'
import { HumanPanel } from './HumanPanel'
import { RunTimeline } from './RunTimeline'
import { RunWaterfall } from './RunWaterfall'
import { TaskReport } from './TaskReport'
import { SimpleSelect } from '@/components/SimpleSelect'
import { Badge } from '@/components/ui/badge'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { versionName } from '@/components/VersionHistory'
import { api, type TaskVersion } from '@/lib/api'
import { isTeam } from '@/stores/session'
import type { Agent, AgentMessage, AgentStep, HumanRequest, PendingApproval, Task } from '@/lib/types'
import { MESSAGE_COLORS, MESSAGE_LABELS } from '@/lib/ui'
import { cn } from '@/lib/utils'
import { TaskBadge } from '@/components/StatusBadge'
import { fmtStamp } from '@/lib/time'
import { useAppStore } from '@/stores/app'
import { useLiveStore } from '@/stores/live'
import { useReplayStore } from '@/stores/replay'

// ---------------------------------------------------------------- utilitaires

const AGENT_COLORS = [
  { bar: 'border-l-sky-400', chip: 'bg-sky-500/15 text-sky-300' },
  { bar: 'border-l-violet-400', chip: 'bg-violet-500/15 text-violet-300' },
  { bar: 'border-l-amber-400', chip: 'bg-amber-500/15 text-amber-300' },
  { bar: 'border-l-emerald-400', chip: 'bg-emerald-500/15 text-emerald-300' },
  { bar: 'border-l-pink-400', chip: 'bg-pink-500/15 text-pink-300' },
  { bar: 'border-l-cyan-400', chip: 'bg-cyan-500/15 text-cyan-300' },
  { bar: 'border-l-orange-400', chip: 'bg-orange-500/15 text-orange-300' },
  { bar: 'border-l-lime-400', chip: 'bg-lime-500/15 text-lime-300' },
]

const pretty = (v: unknown): string => {
  if (v === null || v === undefined) return ''
  if (typeof v === 'string') return v
  if (typeof v === 'object') {
    const o = v as Record<string, unknown>
    for (const k of ['input', 'final', 'text', 'output', 'result']) if (typeof o[k] === 'string') return o[k] as string
  }
  return JSON.stringify(v, null, 2)
}

const STEP_META: Record<string, { label: string; icon: typeof Brain; color: string }> = {
  input: { label: 'Entrée reçue', icon: LogIn, color: 'text-blue-300' },
  decision: { label: 'Décision autonome', icon: Gavel, color: 'text-fuchsia-300' },
  memory: { label: 'Note mémorisée', icon: Brain, color: 'text-teal-300' },
  shared_memory: { label: 'Note partagée avec l’équipe', icon: Brain, color: 'text-teal-300' },
  question: { label: 'Question à l’humain', icon: MessageCircleQuestion, color: 'text-sky-300' },
  answer: { label: 'Réponse de l’humain', icon: MessageCircleQuestion, color: 'text-sky-200' },
  delegation: { label: 'Délégation à', icon: Users, color: 'text-indigo-300' },
  retry: { label: 'Nouvelle tentative', icon: RotateCw, color: 'text-orange-300' },
  fallback: { label: 'Repli sur le modèle de secours', icon: LifeBuoy, color: 'text-orange-300' },
  schema: { label: 'Réponse non conforme au schéma', icon: Braces, color: 'text-orange-300' },
  guard: { label: 'Garde-fou : contenu masqué', icon: ShieldCheck, color: 'text-sky-300' },
  plan: { label: 'Plan', icon: ListChecks, color: 'text-sky-300' },
  reflection: { label: 'Réflexion', icon: Brain, color: 'text-violet-300' },
  compaction: { label: 'Compaction', icon: FoldVertical, color: 'text-state-success' },
  tool_call: { label: 'Appel d’outil', icon: Wrench, color: 'text-amber-300' },
  observation: { label: 'Résultat d’outil', icon: CircleDot, color: 'text-slate-300' },
  final: { label: 'Réponse finale', icon: CheckCircle2, color: 'text-state-success' },
}

const fmtTime = fmtStamp
const fmtDuration = (ms: number) => (ms < 1000 ? `${ms} ms` : ms < 60_000 ? `${(ms / 1000).toFixed(1)} s` : `${Math.floor(ms / 60_000)} min ${Math.round((ms % 60_000) / 1000)} s`)

/** Consommation enregistrée dans une étape « usage ». */
function usageOf(step: AgentStep): { tokensIn: number; tokensOut: number; cost: number | null } {
  try {
    const u = JSON.parse(step.content) as { input_tokens?: number; output_tokens?: number; cost_usd?: number | null }
    return { tokensIn: u.input_tokens ?? 0, tokensOut: u.output_tokens ?? 0, cost: u.cost_usd ?? null }
  } catch {
    return { tokensIn: 0, tokensOut: 0, cost: null }
  }
}

export function sumUsage(steps: AgentStep[]) {
  let tokensIn = 0
  let tokensOut = 0
  let cost = 0
  let priced = false
  for (const s of steps) {
    if (s.kind !== 'usage') continue
    const u = usageOf(s)
    tokensIn += u.tokensIn
    tokensOut += u.tokensOut
    if (u.cost !== null) {
      cost += u.cost
      priced = true
    }
  }
  return { tokensIn, tokensOut, cost: priced ? cost : null }
}

const fmtTokens = (n: number) => (n >= 1_000_000 ? `${(n / 1_000_000).toFixed(2)} M` : n >= 1000 ? `${(n / 1000).toFixed(1)} k` : `${n}`)
export const fmtUsage = (u: { tokensIn: number; tokensOut: number; cost: number | null }) =>
  `${fmtTokens(u.tokensIn)} jetons en entrée · ${fmtTokens(u.tokensOut)} en sortie${u.cost !== null ? ` · ${u.cost.toFixed(u.cost < 1 ? 3 : 2)} $` : ''}`

export interface Turn {
  key: string
  n: number
  agentId: string
  steps: AgentStep[]
  input: string
  output: string
  start: number
  end: number
  status: 'running' | 'done' | 'error'
  toolCalls: number
  decisions: number
  errors: number
  usage: { tokensIn: number; tokensOut: number; cost: number | null }
}

/** Découpe les étapes en « tours » : chaque entrée reçue par un agent ouvre un nouveau tour. */
function buildTurns(steps: AgentStep[], taskActive: boolean): Turn[] {
  const groups: AgentStep[][] = []
  for (const s of steps) {
    const last = groups[groups.length - 1]
    if (last && last[0].agent_id === s.agent_id && s.kind !== 'input') last.push(s)
    else groups.push([s])
  }
  return groups
    .map((all, i) => {
    const g = all.filter((s) => s.kind !== 'usage')
    if (g.length === 0) return null
    const final = [...g].reverse().find((s) => s.kind === 'final')
    const times = g.map((s) => new Date(s.created_at).getTime())
    const errors = g.filter((s) => s.is_error).length
    return {
      key: `${g[0].agent_id}-${g[0].id}`,
      n: i + 1,
      agentId: g[0].agent_id,
      steps: g,
      input: g.find((s) => s.kind === 'input')?.content ?? '',
      output: final?.content ?? '',
      start: Math.min(...times),
      end: Math.max(...times),
      status: final ? 'done' : taskActive ? 'running' : 'error',
      toolCalls: g.filter((s) => s.kind === 'tool_call').length,
      decisions: g.filter((s) => s.kind === 'decision').length,
      errors,
      usage: sumUsage(all),
    }
  })
    .filter((t): t is Turn => t !== null)
    .map((t, i) => ({ ...t, n: i + 1 }))
}

// ---------------------------------------------------------------- étapes

function StepRow({ step, agentLabel, n }: { step: AgentStep; agentLabel?: { name: string; chip: string }; n?: number }) {
  const meta = STEP_META[step.kind] ?? STEP_META.reflection
  const multi = step.content.length > 200 || step.content.includes('\n')
  const file = producedFile(step)
  const [open, setOpen] = useState(step.kind === 'final' || step.kind === 'plan' || step.kind === 'decision' || !!file)
  const Icon = step.is_error ? AlertTriangle : meta.icon
  return (
    <li className={cn('rounded-md border bg-card/40 text-sm', step.kind === 'decision' && 'border-fuchsia-500/40 bg-fuchsia-500/5', step.is_error && 'border-state-error/40 bg-state-error/5')}>
      <button type="button" className="flex w-full items-start gap-2 p-2 text-left" onClick={() => setOpen(!open)}>
        <Icon className={cn('mt-0.5 size-4 shrink-0', step.is_error ? 'text-state-error' : meta.color)} />
        <span className="min-w-0 flex-1">
          <span className="flex flex-wrap items-center gap-1.5">
            {n !== undefined && <span className="rounded bg-muted px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground">#{n}</span>}
            {agentLabel && <span className={cn('rounded px-1.5 py-0.5 text-[10px] font-medium', agentLabel.chip)}>{agentLabel.name}</span>}
            <span className="font-medium">{meta.label}</span>
            {step.name && <code className="rounded bg-muted px-1 py-0.5 text-xs">{step.name}</code>}
            {step.is_error && <Badge className="border-0 bg-state-error/15 text-state-error">erreur</Badge>}
            <span className="ml-auto font-mono text-[10px] text-muted-foreground">{fmtTime(step.created_at)}</span>
          </span>
          {!open && <span className="mt-0.5 block truncate text-xs text-muted-foreground">{step.content.split('\n')[0]}</span>}
        </span>
        {multi && (open ? <ChevronDown className="size-4 shrink-0" /> : <ChevronRight className="size-4 shrink-0" />)}
      </button>
      {open && file && (
        <div className="grid gap-2 px-2 pb-2">
          <pre className="rounded bg-black/30 p-2 text-xs whitespace-pre-wrap">{step.content}</pre>
          <FilePreview path={file.path} taskId={step.task_id} compact />
        </div>
      )}
      {open && !file && (
        <div className="px-2 pb-2">
          {step.kind === 'final' || step.kind === 'plan' || step.kind === 'input' || step.kind === 'decision' ? (
            <RichText text={step.content} />
          ) : (
            <pre className="max-h-72 overflow-auto rounded bg-black/30 p-2 text-xs whitespace-pre-wrap">{step.content}</pre>
          )}
        </div>
      )}
    </li>
  )
}

// ---------------------------------------------------------------- erreurs

/** Toutes les erreurs de l'exécution, la plus récente en haut, avec l'appel qui les a provoquées. */
function ErrorsList({ steps, nameOf, colorOf }: { steps: AgentStep[]; nameOf: (id: string) => string; colorOf: (id: string) => (typeof AGENT_COLORS)[number] }) {
  const errors = steps
    .map((s, i) => ({ s, n: i + 1, call: [...steps.slice(0, i)].reverse().find((x) => x.agent_id === s.agent_id && x.kind === 'tool_call') }))
    .filter((e) => e.s.is_error)
    .reverse()
  if (errors.length === 0) return <p className="p-2 text-sm text-muted-foreground">Aucune erreur dans cette exécution.</p>
  return (
    <ul className="grid gap-1.5" data-testid="errors-list">
      {errors.map(({ s, n, call }) => (
        <li key={s.id} className="rounded-md border border-state-error/40 bg-state-error/5 text-sm">
          <details>
            <summary className="flex cursor-pointer flex-wrap items-center gap-1.5 p-2">
              <span className="rounded bg-muted px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground">#{n}</span>
              <span className={cn('rounded px-1.5 py-0.5 text-[10px] font-medium', colorOf(s.agent_id).chip)}>{nameOf(s.agent_id)}</span>
              {s.name && <code className="rounded bg-muted px-1 py-0.5 text-xs">{s.name}</code>}
              <span className="min-w-0 flex-1 truncate text-xs text-state-error">{s.content.split('\n')[0]}</span>
              <span className="font-mono text-[10px] text-muted-foreground">{fmtTime(s.created_at)}</span>
            </summary>
            <div className="grid gap-2 px-2 pb-2">
              {call && (
                <div>
                  <div className="mb-0.5 text-[11px] text-muted-foreground">Appel ({fmtTime(call.created_at)})</div>
                  <pre className="max-h-40 overflow-auto rounded bg-black/30 p-2 text-xs whitespace-pre-wrap">{call.content}</pre>
                </div>
              )}
              <div>
                <div className="mb-0.5 text-[11px] text-muted-foreground">Erreur</div>
                <pre className="max-h-72 overflow-auto rounded bg-black/30 p-2 text-xs whitespace-pre-wrap text-state-error">{s.content}</pre>
              </div>
            </div>
          </details>
        </li>
      ))}
    </ul>
  )
}

/** Sortie d'un agent encore au travail : ce qu'il écrit en ce moment, sinon son dernier message et sa dernière action. */
function LiveOutput({ turn, stream }: { turn: Turn; stream?: string }) {
  const textual = [...turn.steps].reverse().find((s) => !['tool_call', 'observation', 'input', 'usage', 'retry', 'fallback', 'schema', 'guard', 'subpipeline'].includes(s.kind) && s.content.trim())
  const lastCall = [...turn.steps].reverse().find((s) => s.kind === 'tool_call')
  return (
    <div className="grid gap-2">
      <p className="flex items-center gap-1.5 text-xs text-state-running">
        <span className="size-2 animate-pulse rounded-full bg-state-running" /> L’agent travaille — réponse finale pas encore rendue. Voici où il en est :
      </p>
      {stream?.trim() ? (
        <div className="rounded-md border-l-2 border-state-running bg-state-running/5 p-2 text-sm whitespace-pre-wrap">{stream.slice(-3000)}<span className="animate-pulse">▍</span></div>
      ) : textual ? (
        <div>
          <div className="mb-0.5 text-[11px] text-muted-foreground">Dernier message ({STEP_META[textual.kind]?.label ?? textual.kind}, {fmtTime(textual.created_at)})</div>
          <RichText text={textual.content} />
        </div>
      ) : (
        <p className="text-sm text-muted-foreground">Pas encore de message : l’agent enchaîne les outils.</p>
      )}
      {lastCall && (
        <div className="text-xs text-muted-foreground">
          Dernière action ({fmtTime(lastCall.created_at)}) : <code className="rounded bg-muted px-1 py-0.5">{lastCall.name}</code> {lastCall.content.replace(/\s+/g, ' ').slice(0, 200)}
        </div>
      )}
    </div>
  )
}

// ---------------------------------------------------------------- détail d'un tour

function TurnDetail({ turn, turns, agents, colorOf, onRestart, stream }: { turn: Turn; turns: Turn[]; agents: Agent[]; colorOf: (id: string) => (typeof AGENT_COLORS)[number]; onRestart?: () => void; stream?: string }) {
  const agent = agents.find((a) => a.id === turn.agentId)
  const nameOf = (id: string) => agents.find((a) => a.id === id)?.name ?? (id === 'platform-orchestrator' ? 'Orchestrateur AgentForge' : 'Agent')
  const prev = turns.find((t) => t.n === turn.n - 1)
  const [base, setBase] = useState<string>(prev && prev.output ? `out:${prev.key}` : 'input')
  useEffect(() => {
    setBase(prev && prev.output ? `out:${prev.key}` : 'input')
  }, [turn.key, prev])

  const options = [
    { value: 'input', label: 'Entrée reçue par cet agent' },
    ...turns.filter((t) => t.key !== turn.key && t.output).map((t) => ({ value: `out:${t.key}`, label: `Sortie de ${nameOf(t.agentId)} (tour ${t.n})` })),
  ]
  const baseText = base === 'input' ? turn.input : (turns.find((t) => `out:${t.key}` === base)?.output ?? '')

  return (
    <div className="flex min-h-0 flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2">
        <span className={cn('rounded px-2 py-0.5 text-sm font-medium', colorOf(turn.agentId).chip)}>{agent?.name ?? 'Agent inconnu'}</span>
        {agent && <span className="text-xs text-muted-foreground">{agent.role} · {agent.provider}/{agent.model}</span>}
        <span className="ml-auto text-xs text-muted-foreground">
          {fmtDuration(turn.end - turn.start)} · {turn.steps.length} étape(s) · {turn.toolCalls} outil(s) · {turn.decisions} décision(s)
          {(turn.usage.tokensIn > 0 || turn.usage.tokensOut > 0) && <> · {fmtUsage(turn.usage)}</>}
        </span>
        {onRestart && (
          <Button size="xs" variant="outline" title={turn.status === 'done' ? 'Rejoue cet agent et ceux qui dépendent de sa sortie' : 'Reprend cet agent là où il s’est arrêté (étapes déjà faites conservées) et rejoue ceux qui dépendent de sa sortie'} onClick={onRestart}>
            {turn.status === 'done' ? 'Relancer à partir d’ici' : 'Reprendre ici'}
          </Button>
        )}
      </div>
      <Tabs defaultValue="output" className="min-h-0 gap-2">
        <TabsList>
          <TabsTrigger value="input">Entrée</TabsTrigger>
          <TabsTrigger value="output">Sortie</TabsTrigger>
          <TabsTrigger value="diff">Comparer</TabsTrigger>
          <TabsTrigger value="steps">Étapes ({turn.steps.length})</TabsTrigger>
        </TabsList>
        <TabsContent value="input">
          <RichText text={turn.input} empty="Aucune entrée enregistrée pour ce tour." />
        </TabsContent>
        <TabsContent value="output">
          {turn.output || turn.status !== 'running' ? (
            <RichText text={turn.output} empty="Aucune sortie : l’agent n’a pas produit de réponse finale." />
          ) : (
            <LiveOutput turn={turn} stream={stream} />
          )}
        </TabsContent>
        <TabsContent value="diff">
          <div className="grid gap-2">
            <div className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
              Ce qui a changé par rapport à
              <div className="w-72">
                <SimpleSelect value={base} onChange={setBase} options={options} />
              </div>
            </div>
            {turn.output ? <DiffView before={baseText} after={turn.output} beforeLabel={options.find((o) => o.value === base)?.label ?? 'Avant'} afterLabel={`Sortie de ${agent?.name ?? 'cet agent'}`} /> : <p className="text-sm text-muted-foreground">Pas encore de sortie à comparer.</p>}
          </div>
        </TabsContent>
        <TabsContent value="steps">
          <ul className="grid max-h-[50vh] gap-1.5 overflow-y-auto">
            {/* Numérotées dans l'ordre d'exécution, la plus récente en haut. */}
            {[...turn.steps.map((s, i) => ({ s, n: i + 1 }))].reverse().map(({ s, n }) => (
              <StepRow key={s.id} step={s} n={n} />
            ))}
          </ul>
        </TabsContent>
      </Tabs>
    </div>
  )
}

// ---------------------------------------------------------------- échanges

function Exchanges({ messages, agents }: { messages: AgentMessage[]; agents: Agent[] }) {
  const [open, setOpen] = useState<string | null>(null)
  const nameOf = (id: string) => agents.find((a) => a.id === id)?.name ?? '?'
  if (messages.length === 0) return <p className="p-2 text-sm text-muted-foreground">Aucun échange enregistré pour cette tâche.</p>
  return (
    <ul className="grid max-h-[62vh] gap-2 overflow-y-auto">
      {messages.map((m, i) => {
        // Version précédente envoyée par le même auteur au même destinataire : permet de voir ce qui a été corrigé.
        const previous = [...messages.slice(0, i)].reverse().find((x) => x.from_agent_id === m.from_agent_id && x.to_agent_id === m.to_agent_id && x.kind === m.kind)
        return (
          <li key={m.id} className="rounded-lg border bg-card/50 p-2.5 text-sm">
            <button type="button" className="w-full text-left" onClick={() => setOpen(open === m.id ? null : m.id)}>
              <div className="flex items-center justify-between gap-2">
                <span className="font-medium">
                  {nameOf(m.from_agent_id)} → {nameOf(m.to_agent_id)}
                </span>
                <span className="flex items-center gap-2">
                  <span className="text-[10px] text-muted-foreground">{fmtTime(m.created_at)}</span>
                  <Badge className={cn('border-0', MESSAGE_COLORS[m.kind])}>{MESSAGE_LABELS[m.kind]}</Badge>
                </span>
              </div>
              <div className="mt-1 text-muted-foreground">{m.summary}</div>
            </button>
            {open === m.id && (
              <Tabs defaultValue="content" className="mt-2 gap-2">
                <TabsList>
                  <TabsTrigger value="content">Contenu</TabsTrigger>
                  {previous && <TabsTrigger value="diff">Changements depuis l’envoi précédent</TabsTrigger>}
                </TabsList>
                <TabsContent value="content">
                  <RichText text={m.content} />
                </TabsContent>
                {previous && (
                  <TabsContent value="diff">
                    <DiffView before={previous.content} after={m.content} beforeLabel="Envoi précédent" afterLabel="Cet envoi" />
                  </TabsContent>
                )}
              </Tabs>
            )}
          </li>
        )
      })}
    </ul>
  )
}

// ---------------------------------------------------------------- composant principal

/** Suivi complet d'une exécution : agents (entrée / sortie / diff / étapes), journal, échanges, résultat. */
export function TaskDetail({ task, agents, status }: { task: Task; agents: Agent[]; status: Task['status'] }) {
  const liveSteps = useLiveStore((s) => s.steps)
  const liveMessages = useLiveStore((s) => s.messages)
  const finished = useLiveStore((s) => s.finishedCount)
  const [steps, setSteps] = useState<AgentStep[]>([])
  const [messages, setMessages] = useState<AgentMessage[]>([])
  const [output, setOutput] = useState<unknown>(task.output)
  const [pipelineName, setPipelineName] = useState('')
  useEffect(() => {
    void api.pipelineList().then((l) => setPipelineName(l.find((p) => p.id === task.pipeline_id)?.name ?? ''))
  }, [task.pipeline_id])
  const [error, setError] = useState<string | null>(task.error)
  // Version du pipeline qui a produit cette exécution.
  const [version, setVersion] = useState<TaskVersion | null>(null)
  useEffect(() => {
    setVersion(null)
    void api.taskVersion(task.id).then(setVersion).catch(() => undefined)
  }, [task.id])
  // Espace d'équipe : le membre qui a lancé l'exécution (vide pour un déclencheur ou une clé d'API).
  const [startedBy, setStartedBy] = useState<string | null>(null)
  useEffect(() => {
    setStartedBy(null)
    if (isTeam()) void api.taskStartedBy(task.id).then(setStartedBy).catch(() => undefined)
  }, [task.id])
  const [selected, setSelected] = useState<string | null>(null)
  const [tab, setTab] = useState('agents')
  const approvalTick = useLiveStore((s) => s.approvalTick)
  const [approvals, setApprovals] = useState<PendingApproval[]>([])
  const [requests, setRequests] = useState<HumanRequest[]>([])
  const loadApprovals = useCallback(() => {
    void api.approvalsPending().then((all) => setApprovals(all.filter((a) => a.task_id === task.id)))
    void api.humanPending().then((all) => setRequests(all.filter((r) => r.task_id === task.id)))
  }, [task.id])
  useEffect(loadApprovals, [loadApprovals, approvalTick])

  const load = useCallback(async () => {
    const [st, ms, t] = await Promise.all([api.taskSteps(task.id), api.taskMessages(task.id), api.taskList(100)])
    setSteps(st)
    setMessages(ms)
    const fresh = t.find((x) => x.id === task.id)
    if (fresh) {
      setOutput(fresh.output)
      setError(fresh.error)
    }
  }, [task.id])
  useEffect(() => {
    void load()
  }, [load, finished])

  const rawSteps = useMemo(() => {
    const byId = new Map<string, AgentStep>()
    for (const s of [...steps, ...liveSteps]) if (s.task_id === task.id) byId.set(s.id, s)
    return [...byId.values()].sort((a, b) => a.created_at.localeCompare(b.created_at) || a.seq - b.seq)
  }, [steps, liveSteps, task.id])
  const allSteps = useMemo(() => rawSteps.filter((s) => s.kind !== 'usage'), [rawSteps])
  const usage = useMemo(() => sumUsage(rawSteps), [rawSteps])

  const allMessages = useMemo(() => {
    const byId = new Map<string, AgentMessage>()
    for (const m of [...messages, ...liveMessages]) if (m.task_id === task.id) byId.set(m.id, m)
    return [...byId.values()].sort((a, b) => a.created_at.localeCompare(b.created_at))
  }, [messages, liveMessages, task.id])

  const active = status === 'running' || status === 'pending'
  const streams = useLiveStore((s) => s.streams)
  const turns = useMemo(() => buildTurns(rawSteps, active), [rawSteps, active])
  const colorOf = useCallback((id: string) => AGENT_COLORS[Math.max(0, agents.findIndex((a) => a.id === id)) % AGENT_COLORS.length], [agents])
  const nameOf = (id: string) => agents.find((a) => a.id === id)?.name ?? (id === 'platform-orchestrator' ? 'Orchestrateur AgentForge' : 'Agent')

  const current = turns.find((t) => t.key === selected) ?? turns[turns.length - 1]
  const toolCalls = allSteps.filter((s) => s.kind === 'tool_call').length
  const errors = allSteps.filter((s) => s.is_error).length
  const decisions = allSteps.filter((s) => s.kind === 'decision').length
  const files = useMemo(() => producedFiles(allSteps), [allSteps])
  const first = turns.find((t) => t.output)
  const last = [...turns].reverse().find((t) => t.output)
  const outputs = (output as { outputs?: Record<string, string> } | null)?.outputs
  const total = allSteps.length ? new Date(allSteps[allSteps.length - 1].created_at).getTime() - new Date(allSteps[0].created_at).getTime() : 0

  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-3">
      <div className="flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
        <TaskBadge status={status} />
        {task.external_ref && <span>{task.external_ref}</span>}
        {startedBy && <span data-testid="task-started-by">Lancée par {startedBy}</span>}
        {version && (
          <Badge variant="outline" data-testid="task-version" title="Version du pipeline utilisée par cette exécution. Ouvrez « Historique » dans le Studio pour la comparer ou la restaurer.">
            {versionName(version)}
          </Badge>
        )}
        <span>
          {turns.length} tour(s) d’agent · {toolCalls} appel(s) d’outil · {decisions} décision(s) · {errors} erreur(s) · {allMessages.length} échange(s) · {fmtDuration(total)}
          {(usage.tokensIn > 0 || usage.tokensOut > 0) && <> · {fmtUsage(usage)}</>}
        </span>
        <div className="ml-auto flex items-center gap-2">
          {status === 'succeeded' && (
            <Button size="sm" variant="outline" onClick={() => window.print()} title="Rapport global : synthèse, fichiers, résultat et travaux de chaque agent. La fenêtre d’impression permet aussi d’enregistrer en PDF.">
              <Printer className="size-3.5" /> Imprimer le rapport
            </Button>
          )}
          {!active && task.pipeline_id && allSteps.length > 0 && (
            <Button
              size="sm"
              variant="outline"
              data-testid="replay-open"
              title="Revoir cette exécution sur le canevas du Studio : les agents s’animent comme en direct, avec une barre de temps."
              onClick={() => {
                useAppStore.getState().setPipelineId(task.pipeline_id)
                useReplayStore.getState().start(task.id)
                useAppStore.getState().setView('studio')
              }}
            >
              <Rewind className="size-3.5" /> Rejouer sur le canevas
            </Button>
          )}
          <RunControls task={task} status={status} />
        </div>
        {status === 'succeeded' && (
          <TaskReport
            task={task}
            pipeline={pipelineName}
            turns={turns}
            files={files}
            result={outputs ? Object.entries(outputs).map(([k, v]) => `### ${k}\n\n${v}`).join('\n\n') : pretty(output) || last?.output || ''}
            nameOf={nameOf}
            summary={`${turns.length} passage(s) d’agent · ${toolCalls} appel(s) d’outil · ${errors} erreur(s) · ${fmtDuration(total)}${usage.tokensIn + usage.tokensOut > 0 ? ` · ${fmtUsage(usage)}` : ''}`}
          />
        )}
      </div>

      <BudgetMeter tokens={usage.tokensIn + usage.tokensOut} cost={usage.cost} active={active} pipelineId={task.pipeline_id} />

      <LiveStreams agents={agents} taskId={task.id} />

      {requests.map((r) => (
        <HumanPanel key={r.id} request={r} agents={agents} onDone={loadApprovals} />
      ))}
      {approvals.map((a) => (
        <ApprovalPanel key={`${a.from_agent_id}-${a.requested_at}`} approval={a} agents={agents} onDone={loadApprovals} />
      ))}

      {error && (
        <div className="rounded-md border border-state-error/40 bg-state-error/10 p-2 text-xs text-state-error">
          <b>Erreur :</b> {error}
        </div>
      )}

      <Tabs value={tab} onValueChange={setTab} className="min-h-0 min-w-0 flex-1 gap-2">
        <TabsList className="h-auto max-w-full flex-wrap justify-start">
          <TabsTrigger value="agents">Suivi des agents</TabsTrigger>
          <TabsTrigger value="timeline">Frise</TabsTrigger>
          <TabsTrigger value="waterfall">Cascade</TabsTrigger>
          <TabsTrigger value="journal">Journal ({allSteps.length})</TabsTrigger>
          <TabsTrigger value="errors" className={cn(errors > 0 && 'text-state-error')}>Erreurs ({errors})</TabsTrigger>
          <TabsTrigger value="exchanges">Échanges ({allMessages.length})</TabsTrigger>
          {files.length > 0 && <TabsTrigger value="files">Fichiers ({files.length})</TabsTrigger>}
          <TabsTrigger value="result">Résultat</TabsTrigger>
        </TabsList>

        <TabsContent value="agents" className="min-h-0 overflow-y-auto">
          {turns.length === 0 ? (
            <p className="p-2 text-sm text-muted-foreground">
              Aucune étape enregistrée pour cette tâche (les exécutions antérieures au suivi détaillé n’ont pas de trace).
            </p>
          ) : (
            <div className="grid gap-4 md:grid-cols-[250px_1fr]">
              <ol className="grid content-start gap-2">
                {[...turns].reverse().map((t) => {
                  const prev = turns.find((x) => x.n === t.n - 1)
                  const stat = prev?.output && t.output ? diffStats(prev.output, t.output) : null
                  return (
                    <li key={t.key}>
                      <button
                        type="button"
                        onClick={() => setSelected(t.key)}
                        className={cn(
                          'w-full rounded-lg border border-l-4 bg-card/50 p-2 text-left text-sm hover:bg-accent/50',
                          colorOf(t.agentId).bar,
                          current?.key === t.key && 'bg-accent ring-1 ring-primary/40',
                          // L'agent au travail se repère d'un coup d'œil ; ceux qui ont fini s'effacent.
                          t.status === 'running' && 'border-state-running/70 bg-state-running/10 ring-1 ring-state-running/50',
                          active && t.status === 'done' && current?.key !== t.key && 'opacity-60',
                        )}
                      >
                        <div className="flex items-center justify-between gap-2">
                          <span className="truncate font-medium">
                            {t.n}. {nameOf(t.agentId)}
                          </span>
                          <span
                            className={cn(
                              'size-2 shrink-0 rounded-full',
                              t.status === 'running' && 'animate-pulse bg-state-running',
                              t.status === 'done' && 'bg-state-success',
                              t.status === 'error' && 'bg-state-error',
                            )}
                          />
                        </div>
                        <div className="font-mono text-[10px] text-muted-foreground/80">{fmtTime(t.start)}</div>
                        <div className="mt-0.5 text-[11px] text-muted-foreground">
                          {t.status === 'running' && <span className="font-medium text-state-running">au travail · </span>}
                          {fmtDuration(t.end - t.start)} · {t.toolCalls} outil(s){t.decisions > 0 && <span className="text-fuchsia-300"> · {t.decisions} décision(s)</span>}{t.errors > 0 && <span className="text-state-error"> · {t.errors} erreur(s)</span>}
                        </div>
                        {stat && (
                          <div className="mt-1 flex gap-1.5 text-[10px]">
                            <span className="rounded bg-state-success/15 px-1 text-state-success">+{stat.added}</span>
                            <span className="rounded bg-state-error/15 px-1 text-state-error">−{stat.removed}</span>
                            <span className="text-muted-foreground">vs tour {prev?.n}</span>
                          </div>
                        )}
                      </button>
                    </li>
                  )
                })}
              </ol>
              {current && <TurnDetail key={current.key} turn={current} turns={turns} agents={agents} colorOf={colorOf} stream={streams[`${task.id}|${current.agentId}`]} onRestart={active ? undefined : () => void api.taskResume(task.id, current.agentId)} />}
            </div>
          )}
        </TabsContent>

        <TabsContent value="timeline" className="min-h-0 overflow-y-auto">
          <RunTimeline
            turns={turns}
            agents={agents}
            selected={current?.key}
            onSelect={(key) => {
              setSelected(key)
              setTab('agents')
            }}
          />
        </TabsContent>

        <TabsContent value="waterfall" className="min-h-0 overflow-y-auto">
          <RunWaterfall
            turns={turns}
            agents={agents}
            selected={current?.key}
            onSelect={(key) => {
              setSelected(key)
              setTab('agents')
            }}
          />
        </TabsContent>

        <TabsContent value="journal" className="min-h-0 overflow-y-auto">
          {allSteps.length === 0 ? (
            <p className="p-2 text-sm text-muted-foreground">Journal vide.</p>
          ) : (
            <ul className="grid gap-1.5">
              {/* Le plus récent en haut : la dernière étape se lit sans faire défiler. */}
              {[...allSteps.map((s, i) => ({ s, n: i + 1 }))].reverse().map(({ s, n }) => (
                <StepRow key={s.id} step={s} n={n} agentLabel={{ name: nameOf(s.agent_id), chip: colorOf(s.agent_id).chip }} />
              ))}
            </ul>
          )}
        </TabsContent>

        <TabsContent value="errors" className="min-h-0 overflow-y-auto">
          <ErrorsList steps={allSteps} nameOf={nameOf} colorOf={colorOf} />
        </TabsContent>

        <TabsContent value="exchanges" className="min-h-0">
          <Exchanges messages={allMessages} agents={agents} />
        </TabsContent>

        <TabsContent value="files" className="min-h-0 overflow-y-auto">
          <div className="grid gap-4 md:grid-cols-2">
            {files.map((f) => (
              <div key={f.path} className={f.kind === 'pdf' ? 'md:col-span-2' : ''}>
                <FilePreview path={f.path} taskId={task.id} />
              </div>
            ))}
          </div>
        </TabsContent>

        <TabsContent value="result" className="min-h-0 overflow-y-auto">
          <div className="grid gap-4">
            <section>
              <div className="mb-1 text-xs font-medium text-muted-foreground">Entrée de la tâche</div>
              <RichText text={pretty(task.input)} />
            </section>
            {first && last && first.key !== last.key && (
              <section>
                <div className="mb-1 text-xs font-medium text-muted-foreground">
                  Modifications : version de {nameOf(first.agentId)} → version finale de {nameOf(last.agentId)}
                </div>
                <DiffView before={first.output} after={last.output} beforeLabel={`Original (${nameOf(first.agentId)})`} afterLabel={`Corrigé (${nameOf(last.agentId)})`} />
              </section>
            )}
            {outputs && Object.keys(outputs).length > 0 ? (
              Object.entries(outputs).map(([name, text]) => (
                <section key={name}>
                  <div className="mb-1 text-xs font-medium text-muted-foreground">Sortie finale — {name}</div>
                  <RichText text={text} empty="Sortie vide." />
                </section>
              ))
            ) : (
              <section>
                <div className="mb-1 text-xs font-medium text-muted-foreground">Sortie finale</div>
                <RichText text={pretty(output)} empty={active ? 'En cours d’exécution…' : '—'} />
              </section>
            )}
          </div>
        </TabsContent>
      </Tabs>
    </div>
  )
}
