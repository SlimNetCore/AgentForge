import { Handle, Position, type Node, type NodeProps } from '@xyflow/react'
import { Bot, Brain, HelpCircle, Plug, ShieldAlert, Sparkles, Users, Wrench } from 'lucide-react'

import { Badge } from '@/components/ui/badge'
import type { NodeStatus } from '@/stores/live'
import type { Agent, AgentBadges } from '@/lib/types'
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
  // Pastilles : ce qui distingue cet agent (connexions, outils limités, skills, mémoire, délégation, garde-fous).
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
        'w-52 rounded-xl border bg-card px-3 py-2.5 shadow-sm transition',
        selected && 'border-primary',
        status && STATUS_RING[status],
      )}
    >
      <Handle type="target" position={Position.Left} className="!size-2.5 !bg-muted-foreground" />
      <div className="flex items-center gap-2">
        <span className="flex size-7 shrink-0 items-center justify-center rounded-lg bg-primary/15 text-primary">
          <Bot className="size-4" />
        </span>
        <div className="min-w-0">
          <div className="truncate text-sm font-medium">{agent.name}</div>
          <div className="truncate text-xs text-muted-foreground">{agent.role}</div>
        </div>
      </div>
      <div className="mt-2 flex items-center justify-between gap-2">
        <Badge variant="outline" className="max-w-32 truncate text-[10px]">
          {agent.provider} · {agent.model}
        </Badge>
        {status === 'running' && <span className="text-[10px] text-amber-400">en cours…</span>}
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
    </div>
  )
}
