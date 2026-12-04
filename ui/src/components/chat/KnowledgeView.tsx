import { useCallback, useEffect, useState } from 'react'

import { SimpleSelect } from '@/components/SimpleSelect'
import { api } from '@/lib/api'
import type { KnowledgeBase } from '@/lib/types'
import { useAppStore } from '@/stores/app'

import { ChatPanel } from './ChatPanel'
import { KnowledgePanel } from './KnowledgePanel'

export function KnowledgeView() {
  const agents = useAppStore((s) => s.agents)
  const [agentId, setAgentId] = useState<string | null>(null)
  const [kbs, setKbs] = useState<KnowledgeBase[]>([])

  useEffect(() => {
    if (!agentId || !agents.some((a) => a.id === agentId)) setAgentId(agents[0]?.id ?? null)
  }, [agents, agentId])

  const reload = useCallback(async () => {
    setKbs(agentId ? await api.kbListForAgent(agentId) : [])
  }, [agentId])
  useEffect(() => {
    void reload()
  }, [reload])

  const agent = agents.find((a) => a.id === agentId)

  if (!agent) {
    return <div className="flex h-full items-center justify-center text-sm text-muted-foreground">Créez d’abord un agent dans le Studio.</div>
  }

  return (
    <div className="grid h-full min-h-0 grid-cols-[340px_1fr]">
      <aside className="flex min-h-0 flex-col border-r">
        <div className="border-b p-3">
          <SimpleSelect value={agentId} onChange={setAgentId} options={agents.map((a) => ({ value: a.id, label: `${a.name} — ${a.role}` }))} />
        </div>
        <KnowledgePanel agentId={agent.id} kbs={kbs} onChanged={() => void reload()} />
      </aside>
      <ChatPanel agentId={agent.id} agentName={agent.name} />
    </div>
  )
}
