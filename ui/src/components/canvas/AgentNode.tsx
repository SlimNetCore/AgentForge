import { useEffect, useState } from 'react'
import { Handle, Position, type Node, type NodeProps } from '@xyflow/react'
import { Bot, Brain, HelpCircle, Plug, ShieldAlert, Sparkles, SquareTerminal, Users, Wrench } from 'lucide-react'

import { Badge } from '@/components/ui/badge'
import { useAppStore } from '@/stores/app'
import { useDebugStore } from '@/stores/debug'
import { useLiveStore, type NodeStatus } from '@/stores/live'
import type { Agent, AgentBadges } from '@/lib/types'
import { nodeMeta } from '@/lib/nodes'
import { cn } from '@/lib/utils'

export type AgentNodeData = { agent: Agent; status?: NodeStatus; activity?: string; badges?: AgentBadges }
export type AgentFlowNode = Node<AgentNodeData, 'agent'>

const STATUS_RING: Record<NodeStatus, string> = {
  running: 'ring-2 ring-amber-400 animate-pulse',
  done: 'ring-2 ring-emerald-500',
  error: 'ring-2 ring-red-500',
}

export function AgentNode({ data, selected }: NodeProps<AgentFlowNode>) {
  const { agent, status, activity, badges } = data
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
    >
      <Handle type="target" position={Position.Left} className="!size-2.5 !bg-muted-foreground" />
      {pipelineId && agent.id !== 'platform-orchestrator' && (
        <button
          type="button"
          data-testid="breakpoint-toggle"
          aria-pressed={hasBreakpoint}
          title={hasBreakpoint ? 'Retirer le point d’arrêt' : 'Poser un point d’arrêt : l’exécution s’arrêtera avant cet agent'}
          className={cn(
            'nodrag nopan absolute -top-1.5 -left-1.5 size-3.5 rounded-full border transition',
            hasBreakpoint ? 'border-red-300 bg-red-500 shadow-[0_0_0_3px_rgba(239,68,68,0.25)]' : 'border-muted-foreground/40 bg-card opacity-40 hover:border-red-400 hover:bg-red-500/40 hover:opacity-100',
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
        {status === 'running' && <span className="text-[10px] text-amber-400 tabular-nums">en cours · {elapsed >= 60 ? `${Math.floor(elapsed / 60)} min ${elapsed % 60} s` : `${elapsed} s`}</span>}
        {status === 'done' && <span className="text-[10px] text-emerald-400">terminé</span>}
        {status === 'error' && <span className="text-[10px] text-red-400">erreur</span>}
      </div>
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
      {activity && (
        <div
          className={cn(
            'mt-2 truncate rounded bg-black/30 px-1.5 py-1 text-[10px]',
            status === 'running' ? 'text-amber-300' : 'text-muted-foreground',
          )}
          title={activity}
        >
          {activity}
        </div>
      )}
      <Handle type="source" position={Position.Right} className="!size-2.5 !bg-muted-foreground" />
      {(status === 'running' || status === 'error') && (
        <button
          type="button"
          // `nodrag nopan` : le clic ouvre la console au lieu de déplacer le nœud ou le canevas.
          className={cn(
            'nodrag nopan absolute top-full left-1/2 mt-2 flex -translate-x-1/2 items-center gap-1 rounded-full border bg-card px-2 py-0.5 text-[10px] font-medium whitespace-nowrap shadow-sm hover:bg-accent',
            status === 'error' ? 'border-red-500/60 text-red-300' : 'border-amber-400/60 text-amber-300',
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
