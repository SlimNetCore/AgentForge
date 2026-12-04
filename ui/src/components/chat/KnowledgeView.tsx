import { Rocket } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'

import { SimpleSelect } from '@/components/SimpleSelect'
import { Button } from '@/components/ui/button'
import { api } from '@/lib/api'
import type { KnowledgeBase } from '@/lib/types'
import { useAppStore } from '@/stores/app'

import { ChatPanel } from './ChatPanel'
import { DeployDialog } from './DeployDialog'
import { KnowledgePanel } from './KnowledgePanel'

export function KnowledgeView() {
  const agents = useAppStore((s) => s.agents)
  const [agentId, setAgentId] = useState<string | null>(null)
  const [kbs, setKbs] = useState<KnowledgeBase[]>([])
  const [mine, setMine] = useState<string[]>([])
  const [links, setLinks] = useState<Record<string, string[]>>({})
  const [stats, setStats] = useState<Record<string, [number, number]>>({})
  const [deploy, setDeploy] = useState(false)

  useEffect(() => {
    if (!agentId || !agents.some((a) => a.id === agentId)) setAgentId(agents[0]?.id ?? null)
  }, [agents, agentId])

  const reload = useCallback(async () => {
    const [all, own, l, st] = await Promise.all([api.kbList(), agentId ? api.kbListForAgent(agentId) : Promise.resolve([]), api.kbAgentsAll(), api.kbStatsAll()])
    setStats(st)
    setKbs(all)
    setMine(own.map((k) => k.id))
    setLinks(l)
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
        <div className="grid gap-2 border-b p-3">
          <SimpleSelect value={agentId} onChange={setAgentId} options={agents.map((a) => ({ value: a.id, label: `${a.name} — ${a.role}` }))} />
          <Button size="sm" variant="outline" onClick={() => setDeploy(true)} title="Créer une application autonome : chat web, API et documentation Swagger">
            <Rocket className="size-3.5" /> Exporter en application
          </Button>
        </div>
        <KnowledgePanel agentId={agent.id} kbs={kbs} accessible={mine} links={links} stats={stats} onChanged={() => void reload()} />
      </aside>
      <ChatPanel agentId={agent.id} agentName={agent.name} />
      <DeployDialog open={deploy} onOpenChange={setDeploy} agentId={agent.id} kbs={kbs} links={links} />
    </div>
  )
}
