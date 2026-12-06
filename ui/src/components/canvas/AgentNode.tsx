import { useShallow } from 'zustand/react/shallow'
import { othersOn, peerColor, usePresence } from '@/stores/presence'
import { useSession } from '@/stores/session'
import { useEffect, useState } from 'react'
import { Handle, Position, type Node, type NodeProps } from '@xyflow/react'
import { ArrowDown, ArrowUp, Bot, Brain, Coins, HelpCircle, Lightbulb, Plug, ShieldAlert, Sparkles, SquareTerminal, Timer, Users, Wrench } from 'lucide-react'

import { Badge } from '@/components/ui/badge'
import { useAppStore } from '@/stores/app'
import { useDebugStore } from '@/stores/debug'
import { useLiveStore, type NodeStatus } from '@/stores/live'
import type { Agent, AgentBadges } from '@/lib/types'
import { nodeMeta } from '@/lib/nodes'
import { cn } from '@/lib/utils'

/** Ce que l'agent a consommé et produit pendant l'exécution suivie. */
export interface NodeMetrics {
  /** Durée du passage terminé, en secondes. */
  seconds: number | null
  tokensIn: number
  tokensOut: number
  cost: number | null
  /** Début de sa dernière réponse. */
  output: string | null
}
/** Moyennes de l'agent sur tout l'historique (affichées hors exécution). */
export interface NodeAverage {
  runs: number
  seconds: number
  tokens: number
  cost: number | null
}
/** Remarques du conseiller sur cet agent. */
export interface NodeAdvice {
  titles: string[]
  /** Au moins une remarque importante. */
  high: boolean
}
export type AgentNodeData = { agent: Agent; status?: NodeStatus; activity?: string; badges?: AgentBadges; metrics?: NodeMetrics; average?: NodeAverage; advice?: NodeAdvice; onAdvice?: () => void }
export type AgentFlowNode = Node<AgentNodeData, 'agent'>

const duration = (s: number) => (s >= 60 ? `${Math.floor(s / 60)} min ${Math.round(s % 60)} s` : `${s < 10 ? s.toFixed(1).replace('.', ',').replace(',0', '') : Math.round(s)} s`)
const count = (n: number) => (n >= 1_000_000 ? `${(n / 1_000_000).toFixed(1).replace('.', ',')} M` : n >= 1000 ? `${(n / 1000).toFixed(1).replace('.', ',')} k` : String(Math.round(n)))
const money = (usd: number) => `${usd < 0.01 && usd > 0 ? '< 0,01' : usd.toFixed(2).replace('.', ',')} $`

const STATUS_RING: Record<NodeStatus, string> = {
  running: 'ring-2 ring-state-running animate-pulse',
  done: 'ring-2 ring-state-success',
  error: 'ring-2 ring-state-error',
}

export function AgentNode({ data, selected }: NodeProps<AgentFlowNode>) {
  const { agent, status, activity, badges, metrics, average, advice, onAdvice } = data
  const used = !!metrics && metrics.tokensIn + metrics.tokensOut > 0
  // Durée écoulée depuis que l'agent est passé « en cours » (compteur local, une mise à jour par seconde).
  const [since, setSince] = useState<number | null>(null)
  const [tick, setTick] = useState(0)
  useEffect(() => {
    if (status !== 'running') return setSince(null)
    setSince((s) => s ?? Date.now())
    const t = window.setInterval(() => setTick((n) => n + 1), 1000)
    return () => window.clearInterval(t)
  }, [status])
  void tick
  const elapsed = since ? Math.max(0, Math.round((Date.now() - since) / 1000)) : 0
  const consoleOpen = useLiveStore((s) => s.consoles.includes(agent.id))
  // Espace d'équipe : un collègue a cet agent ouvert.
  const myUserId = useSession((s) => s.user?.id ?? null)
  const openedBy = usePresence(useShallow((s) => othersOn(s, useAppStore.getState().pipelineId, myUserId).filter((p) => p.selected === `agent:${agent.id}`)))
  const toggleConsole = useLiveStore((s) => s.toggleConsole)
  // Point d'arrêt du débogueur : l'exécution s'arrête avant cet agent et montre la consigne qu'il va recevoir.
  const pipelineId = useAppStore((s) => s.pipelineId)
  const hasBreakpoint = useDebugStore((s) => (pipelineId ? (s.breakpoints[pipelineId] ?? []).includes(agent.id) : false))
  const toggleBreakpoint = useDebugStore((s) => s.toggle)
  // Pastilles : ce qui distingue cet agent (connexions, outils limités, skills, mémoire, délégation, garde-fous).
  const node = nodeMeta(badges?.node)
  const Icon = node?.icon ?? Bot
  const pills = badges
    ? [
        badges.connections > 0 && { icon: Plug, text: `${badges.connections}`, title: `${badges.connections} connexion(s) propre(s)` },
        badges.tools !== null && { icon: Wrench, text: `${badges.tools}`, title: `Limité à ${badges.tools} outil(s)` },
        badges.skills > 0 && { icon: Sparkles, text: `${badges.skills}`, title: `${badges.skills} skill(s)` },
        badges.memories > 0 && { icon: Brain, text: `${badges.memories}`, title: `${badges.memories} note(s) en mémoire` },
        badges.delegates > 0 && { icon: Users, text: `${badges.delegates}`, title: `Superviseur : délègue à ${badges.delegates} agent(s)` },
        badges.confirm_tools > 0 && { icon: ShieldAlert, text: `${badges.confirm_tools}`, title: `${badges.confirm_tools} action(s) à faire confirmer` },
        badges.ask_user && { icon: HelpCircle, text: '', title: 'Peut vous poser une question' },
      ].filter((p): p is { icon: typeof Bot; text: string; title: string } => !!p)
    : []
  return (
    <div
      className={cn(
        'relative w-52 rounded-xl border bg-card px-3 py-2.5 shadow-sm transition',
        selected && 'border-primary',
        status && STATUS_RING[status],
      )}
      style={openedBy.length > 0 && !status ? { boxShadow: `0 0 0 2px ${peerColor(openedBy[0])}` } : undefined}
    >
      {openedBy.length > 0 && (
        <span data-testid="peer-selection" className="absolute -top-2.5 right-2 z-10 max-w-40 truncate rounded px-1.5 py-0.5 text-[10px] font-medium text-white" style={{ backgroundColor: peerColor(openedBy[0]) }}>
          {openedBy.map((p) => p.name).join(', ')}
        </span>
      )}
      <Handle type="target" position={Position.Left} className="!size-2.5 !bg-muted-foreground" />
      {pipelineId && agent.id !== 'platform-orchestrator' && (
        <button
          type="button"
          data-testid="breakpoint-toggle"
          aria-pressed={hasBreakpoint}
          title={hasBreakpoint ? 'Retirer le point d’arrêt' : 'Poser un point d’arrêt : l’exécution s’arrêtera avant cet agent'}
          className={cn(
            'nodrag nopan absolute -top-1.5 -left-1.5 size-3.5 rounded-full border transition',
            hasBreakpoint ? 'border-state-error bg-state-error shadow-[0_0_0_3px_rgba(239,68,68,0.25)]' : 'border-muted-foreground/40 bg-card opacity-40 hover:border-state-error hover:bg-state-error/40 hover:opacity-100',
          )}
          onClick={(e) => {
            e.stopPropagation()
            void toggleBreakpoint(pipelineId, agent.id)
          }}
        />
      )}
      <div className="flex items-center gap-2">
        <span className={cn('flex size-7 shrink-0 items-center justify-center rounded-lg', node ? 'bg-sky-500/15 text-sky-300' : 'bg-primary/15 text-primary')}>
          <Icon className="size-4" />
        </span>
        <div className="min-w-0">
          <div className="truncate text-sm font-medium">{agent.name}</div>
          <div className="truncate text-xs text-muted-foreground">{node ? 'Nœud sans modèle' : agent.role}</div>
        </div>
      </div>
      <div className="mt-2 flex items-center justify-between gap-2">
        <Badge variant="outline" className="max-w-32 truncate text-[10px]">
          {node ? node.label : `${agent.provider} · ${agent.model}`}
        </Badge>
        {status === 'running' && <span className="text-[10px] text-state-running tabular-nums">en cours · {elapsed >= 60 ? `${Math.floor(elapsed / 60)} min ${elapsed % 60} s` : `${elapsed} s`}</span>}
        {status === 'done' && <span className="text-[10px] text-state-success tabular-nums">terminé{metrics?.seconds != null ? ` · ${duration(metrics.seconds)}` : ''}</span>}
        {status === 'error' && <span className="text-[10px] text-state-error tabular-nums">erreur{metrics?.seconds != null ? ` · ${duration(metrics.seconds)}` : ''}</span>}
      </div>
      {used && metrics && (
        <div className="mt-1.5 flex items-center gap-2 text-[10px] text-muted-foreground tabular-nums" data-testid="node-metrics" title="Consommation de cet agent pendant cette exécution">
          <span className="flex items-center gap-0.5" title={`${metrics.tokensIn.toLocaleString('fr-FR')} jetons envoyés au modèle`}>
            <ArrowUp className="size-3" />
            {count(metrics.tokensIn)}
          </span>
          <span className="flex items-center gap-0.5" title={`${metrics.tokensOut.toLocaleString('fr-FR')} jetons produits par le modèle`}>
            <ArrowDown className="size-3" />
            {count(metrics.tokensOut)}
          </span>
          {metrics.cost !== null && (
            <span className="flex items-center gap-0.5" title="Coût de ce passage, d’après les tarifs configurés">
              <Coins className="size-3" />
              {money(metrics.cost)}
            </span>
          )}
        </div>
      )}
      {!status && !used && average && average.runs > 0 && (
        <div className="mt-1.5 flex items-center gap-2 text-[10px] text-muted-foreground/80 tabular-nums" data-testid="node-average" title={`Moyenne par passage, sur ${average.runs} passage(s) dans l’historique`}>
          <span className="flex items-center gap-0.5">
            <Timer className="size-3" />~{duration(average.seconds)}
          </span>
          {average.tokens > 0 && <span>~{count(average.tokens)} jetons</span>}
          {average.cost !== null && average.cost > 0 && <span>~{money(average.cost)}</span>}
        </div>
      )}
      {pills.length > 0 && (
        <div className="mt-1.5 flex flex-wrap gap-1">
          {pills.map((p) => (
            <span key={p.title} title={p.title} className="flex items-center gap-0.5 rounded bg-muted px-1 py-0.5 text-[10px] text-muted-foreground">
              <p.icon className="size-3" />
              {p.text}
            </span>
          ))}
        </div>
      )}
      {status !== 'running' && metrics?.output ? (
        <div className={cn('mt-2 line-clamp-2 rounded bg-black/30 px-1.5 py-1 text-[10px] leading-snug', status === 'error' ? 'text-state-error' : 'text-muted-foreground')} title={metrics.output} data-testid="node-output">
          {metrics.output}
        </div>
      ) : (
        activity && (
          <div
            className={cn(
              'mt-2 truncate rounded bg-black/30 px-1.5 py-1 text-[10px]',
              status === 'running' ? 'text-state-running' : 'text-muted-foreground',
            )}
            title={activity}
          >
            {activity}
          </div>
        )
      )}
      {advice && advice.titles.length > 0 && (
        <button
          type="button"
          data-testid="node-advice"
          className={cn(
            'nodrag nopan absolute -top-2 -right-2 flex items-center gap-0.5 rounded-full border bg-card px-1.5 py-0.5 text-[10px] font-medium shadow-sm hover:bg-accent',
            advice.high ? 'border-state-waiting/70 text-state-waiting' : 'border-sky-400/60 text-sky-300',
          )}
          title={`Le conseiller a ${advice.titles.length} remarque(s) :\n${advice.titles.map((t) => `• ${t}`).join('\n')}\n\nCliquer pour ouvrir les conseils.`}
          aria-label={`${advice.titles.length} remarque(s) du conseiller sur ${agent.name}`}
          onClick={(e) => {
            e.stopPropagation()
            onAdvice?.()
          }}
        >
          <Lightbulb className="size-3" />
          {advice.titles.length}
        </button>
      )}
      <Handle type="source" position={Position.Right} className="!size-2.5 !bg-muted-foreground" />
      {(status === 'running' || status === 'error') && (
        <button
          type="button"
          // `nodrag nopan` : le clic ouvre la console au lieu de déplacer le nœud ou le canevas.
          className={cn(
            'nodrag nopan absolute top-full left-1/2 mt-2 flex -translate-x-1/2 items-center gap-1 rounded-full border bg-card px-2 py-0.5 text-[10px] font-medium whitespace-nowrap shadow-sm hover:bg-accent',
            status === 'error' ? 'border-state-error/60 text-state-error' : 'border-state-running/60 text-state-running',
            consoleOpen && 'bg-accent',
          )}
          title={status === 'error' ? 'Voir l’erreur, reprendre ou arrêter' : 'Voir ce que fait cet agent en ce moment'}
          data-testid="console-button"
          onClick={(e) => {
            e.stopPropagation()
            toggleConsole(agent.id)
          }}
        >
          <SquareTerminal className="size-3" /> {status === 'error' ? 'Erreur : voir' : 'Console'}
        </button>
      )}
    </div>
  )
}
