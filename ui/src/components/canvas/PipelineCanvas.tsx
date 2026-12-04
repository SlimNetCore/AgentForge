import { api } from '@/lib/api'
import type { AgentBadges } from '@/lib/types'
import {
  Background,
  Controls,
  MarkerType,
  MiniMap,
  ReactFlow,
  useNodesState,
  type Connection,
  type NodeMouseHandler,
} from '@xyflow/react'
import '@xyflow/react/dist/style.css'
import { useEffect, useMemo, useState } from 'react'

import type { Agent, PipelineEdge } from '@/lib/types'
import { edgeColor } from '@/lib/ui'
import { pairKey, useLiveStore } from '@/stores/live'

import { AgentNode, type AgentFlowNode } from './AgentNode'
import { LiveEdge, type LiveFlowEdge } from './LiveEdge'

export type Selection = { type: 'agent' | 'edge'; id: string } | null

interface Props {
  agents: Agent[]
  edges: PipelineEdge[]
  selection: Selection
  onSelect: (s: Selection) => void
  onConnect: (fromAgentId: string, toAgentId: string) => void
  onMove: (agentId: string, x: number, y: number) => void
  /** Mode supervision : animation des liens et statut des nœuds en temps réel. */
  live: boolean
}

const nodeTypes = { agent: AgentNode }
const edgeTypes = { live: LiveEdge }
/** Durée pendant laquelle un lien reste « actif » après un échange. */
const RECENT_MS = 6000

export function PipelineCanvas({ agents, edges, selection, onSelect, onConnect, onMove, live }: Props) {
  const nodeStatus = useLiveStore((s) => s.nodeStatus)
  const pairs = useLiveStore((s) => s.pairs)
  const liveSteps = useLiveStore((s) => s.steps)
  // Pastilles des nœuds : relues quand la liste d'agents change ou qu'on quitte un éditeur (sélection).
  const [badges, setBadges] = useState<Record<string, AgentBadges>>({})
  useEffect(() => {
    let cancelled = false
    void api.agentBadges().then((list) => {
      if (!cancelled) setBadges(Object.fromEntries(list.map((b) => [b.agent_id, b])))
    })
    return () => {
      cancelled = true
    }
  }, [agents, selection])
  // Dernière action de chaque agent, affichée sur son nœud en temps réel.
  const activity = useMemo(() => {
    const out: Record<string, string> = {}
    for (const s of liveSteps) {
      const first = s.content.split('\n').find((l) => l.trim())?.trim().slice(0, 60) ?? ''
      out[s.agent_id] =
        s.kind === 'input'
          ? 'Reçoit la tâche, appelle le modèle…'
          : s.kind === 'question'
            ? `Vous pose une question : ${first}`
          : s.kind === 'delegation'
            ? `Délègue à ${s.name ?? 'un agent'}…`
          : s.kind === 'retry'
            ? 'Nouvelle tentative…'
          : s.kind === 'decision'
            ? `Décision : ${first}`
            : s.kind === 'plan'
              ? `Plan : ${first}`
            : s.kind === 'reflection'
              ? `Réflexion : ${first}`
              : s.kind === 'tool_call'
                ? `Outil ${s.name ?? ''}…`
                : s.kind === 'observation'
                  ? `${s.is_error ? 'Erreur' : 'Résultat'} ${s.name ?? ''}`
                  : 'Réponse finale rédigée'
    }
    return out
  }, [liveSteps])
  // Horloge pour retirer l'animation une fois l'échange ancien.
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    if (!live) return
    const t = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(t)
  }, [live])

  const [nodes, setNodes, onNodesChange] = useNodesState<AgentFlowNode>([])
  useEffect(() => {
    setNodes((prev) =>
      agents.map((a) => {
        const existing = prev.find((n) => n.id === a.id)
        return {
          id: a.id,
          type: 'agent' as const,
          position: existing?.position ?? { x: a.pos_x, y: a.pos_y },
          selected: selection?.type === 'agent' && selection.id === a.id,
          data: { agent: a, status: live ? nodeStatus[a.id] : undefined, activity: live ? activity[a.id] : undefined, badges: badges[a.id] },
        }
      }),
    )
  }, [agents, nodeStatus, activity, live, selection, setNodes, badges])

  const flowEdges = useMemo<LiveFlowEdge[]>(
    () =>
      edges.map((e) => {
        const activity = live ? pairs[pairKey(e.from_agent_id, e.to_agent_id)] : undefined
        const recent = !!activity && now - activity.at < RECENT_MS
        return {
          id: e.id,
          type: 'live' as const,
          source: e.from_agent_id,
          target: e.to_agent_id,
          animated: recent,
          selected: selection?.type === 'edge' && selection.id === e.id,
          markerEnd: { type: MarkerType.ArrowClosed, color: edgeColor(e.kind) },
          data: { kind: e.kind, condition: e.condition ?? undefined, activity, recent, onSelect: (id: string) => onSelect({ type: 'edge', id }) },
        }
      }),
    [edges, pairs, live, now, selection, onSelect],
  )

  const handleConnect = (c: Connection) => {
    if (c.source && c.target && c.source !== c.target) onConnect(c.source, c.target)
  }
  const handleNodeClick: NodeMouseHandler = (_, node) => onSelect({ type: 'agent', id: node.id })

  return (
    <ReactFlow
      nodes={nodes}
      edges={flowEdges}
      nodeTypes={nodeTypes}
      edgeTypes={edgeTypes}
      onNodesChange={onNodesChange}
      onConnect={handleConnect}
      onNodeClick={handleNodeClick}
      onEdgeClick={(_, edge) => onSelect({ type: 'edge', id: edge.id })}
      onPaneClick={() => onSelect(null)}
      onNodeDragStop={(_, node) => onMove(node.id, node.position.x, node.position.y)}
      fitView
      fitViewOptions={{ padding: 0.3, maxZoom: 1 }}
      deleteKeyCode={null}
      proOptions={{ hideAttribution: true }}
    >
      <Background gap={20} />
      <Controls showInteractive={false} />
      <MiniMap pannable zoomable className="!bg-card" />
    </ReactFlow>
  )
}
