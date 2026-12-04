import { Handle, Position, type Node, type NodeProps } from '@xyflow/react'
import { Bot } from 'lucide-react'

import { Badge } from '@/components/ui/badge'
import type { NodeStatus } from '@/stores/live'
import type { Agent } from '@/lib/types'
import { cn } from '@/lib/utils'

export type AgentNodeData = { agent: Agent; status?: NodeStatus; activity?: string }
export type AgentFlowNode = Node<AgentNodeData, 'agent'>

const STATUS_RING: Record<NodeStatus, string> = {
  running: 'ring-2 ring-amber-400 animate-pulse',
  done: 'ring-2 ring-emerald-500',
  error: 'ring-2 ring-red-500',
}

export function AgentNode({ data, selected }: NodeProps<AgentFlowNode>) {
  const { agent, status, activity } = data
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
