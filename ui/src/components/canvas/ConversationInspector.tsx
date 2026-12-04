import { useEffect, useMemo, useState } from 'react'

import { Badge } from '@/components/ui/badge'
import { api } from '@/lib/api'
import type { Agent, AgentMessage } from '@/lib/types'
import { MESSAGE_COLORS, MESSAGE_LABELS, timeAgo } from '@/lib/ui'
import { cn } from '@/lib/utils'
import { pairKey, useLiveStore } from '@/stores/live'

/** Liste d'échanges inter-agents ; le détail complet se déplie au clic. */
export function MessageList({ messages, agents, empty }: { messages: AgentMessage[]; agents: Agent[]; empty: string }) {
  const [open, setOpen] = useState<string | null>(null)
  const name = (id: string) => agents.find((a) => a.id === id)?.name ?? '?'
  if (messages.length === 0) return <p className="p-4 text-sm text-muted-foreground">{empty}</p>
  return (
    <ul className="flex flex-col gap-2 p-3">
      {messages.map((m) => (
        <li key={m.id} className="rounded-lg border bg-card/50 p-2.5 text-sm">
          <button type="button" className="w-full text-left" onClick={() => setOpen(open === m.id ? null : m.id)}>
            <div className="flex items-center justify-between gap-2">
              <span className="truncate font-medium">
                {name(m.from_agent_id)} → {name(m.to_agent_id)}
              </span>
              <Badge className={cn('shrink-0 border-0', MESSAGE_COLORS[m.kind])}>{MESSAGE_LABELS[m.kind]}</Badge>
            </div>
            <div className="mt-1 text-muted-foreground">{m.summary}</div>
            <div className="mt-1 text-[10px] text-muted-foreground/70">{timeAgo(m.created_at)}</div>
          </button>
          {open === m.id && (
            <pre className="mt-2 max-h-64 overflow-auto rounded bg-muted/50 p-2 text-xs whitespace-pre-wrap">{m.content}</pre>
          )}
        </li>
      ))}
    </ul>
  )
}

/** Échanges entre deux agents : historique de la dernière tâche du pipeline + flux live. */
export function PairConversation({ pipelineId, a, b, agents }: { pipelineId: string; a: string; b: string; agents: Agent[] }) {
  const live = useLiveStore((s) => s.messages)
  const finished = useLiveStore((s) => s.finishedCount)
  const [history, setHistory] = useState<AgentMessage[]>([])

  useEffect(() => {
    let cancelled = false
    void (async () => {
      const tasks = await api.taskList(20)
      const last = tasks.find((t) => t.pipeline_id === pipelineId)
      const msgs = last ? await api.taskMessages(last.id) : []
      if (!cancelled) setHistory(msgs)
    })()
    return () => {
      cancelled = true
    }
  }, [pipelineId, finished])

  const messages = useMemo(() => {
    const key = pairKey(a, b)
    const byId = new Map<string, AgentMessage>()
    for (const m of [...history, ...live]) if (pairKey(m.from_agent_id, m.to_agent_id) === key) byId.set(m.id, m)
    return [...byId.values()].sort((x, y) => x.created_at.localeCompare(y.created_at))
  }, [history, live, a, b])

  return <MessageList messages={messages} agents={agents} empty="Aucun échange sur ce lien pour l'instant." />
}
