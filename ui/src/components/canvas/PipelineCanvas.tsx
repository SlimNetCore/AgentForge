import { PeerLayer } from './PeerLayer'
import { sendDrag } from '@/stores/presence'
import { api } from '@/lib/api'
import type { AgentBadges, AgentStat } from '@/lib/types'
import {
  Background,
  Controls,
  MarkerType,
  MiniMap,
  Panel,
  ReactFlow,
  useNodesState,
  useReactFlow,
  type Connection,
  type NodeMouseHandler,
  type OnNodeDrag,
} from '@xyflow/react'
import '@xyflow/react/dist/style.css'
import { ClipboardPaste, Copy, Group, Redo2, StickyNote, Undo2 } from 'lucide-react'
import { useEffect, useMemo, useRef, useState } from 'react'

import { AGENT_SIZE, GROUP_HEADER, inGroup, newId, type CanvasDeco, type CanvasGroup, type CanvasNote } from '@/lib/canvasDeco'
import type { Agent, PipelineEdge } from '@/lib/types'
import { ORCHESTRATOR_ID, orchestratorAgent } from '@/lib/orchestrator'
import { edgeColor } from '@/lib/ui'
import { pairKey, useLiveStore } from '@/stores/live'

import { sumUsage } from '@/components/dashboard/TaskDetail'

import { AgentNode, type AgentFlowNode, type NodeAdvice, type NodeAverage, type NodeMetrics } from './AgentNode'
import { DECO_HANDLE, GroupNode, NoteNode, type GroupFlowNode, type NoteFlowNode } from './DecoNodes'
import { LiveEdge, type LiveFlowEdge } from './LiveEdge'

export type Selection = { type: 'agent' | 'edge'; id: string } | null
export type NodeMove = { id: string; x: number; y: number }
type FlowNode = AgentFlowNode | NoteFlowNode | GroupFlowNode

interface Props {
  agents: Agent[]
  edges: PipelineEdge[]
  selection: Selection
  onSelect: (s: Selection) => void
  onConnect: (fromAgentId: string, toAgentId: string) => void
  onMove: (agentId: string, x: number, y: number) => void
  /** Mode supervision : animation des liens et statut des nœuds en temps réel. */
  live: boolean
  /** Une exécution en harnais de CE pipeline est en cours : l'orchestrateur y travaille. */
  orchestratorActive?: boolean
  /** Notes et groupes du canevas. */
  deco: CanvasDeco
  onDecoChange: (next: CanvasDeco) => void
  /** Déplacement d'un groupe : ses agents et l'habillage bougent en une seule opération annulable. */
  onMoveMany: (moves: NodeMove[], deco: CanvasDeco) => void
  history: { canUndo: boolean; canRedo: boolean; undo: () => void; redo: () => void }
  clipboard: { canCopy: boolean; canPaste: boolean; copy: () => void; paste: () => void }
  /** Remarques du conseiller, par agent. */
  advice?: Record<string, NodeAdvice>
  onAdvice?: () => void
}

const nodeTypes = { agent: AgentNode, note: NoteNode, group: GroupNode }
const edgeTypes = { live: LiveEdge }
/** Durée pendant laquelle un lien reste « actif » après un échange. */
const RECENT_MS = 6000
const noteId = (id: string) => `note:${id}`
const groupId = (id: string) => `group:${id}`
const center = (x: number, y: number, w: number, h: number) => [x + w / 2, y + h / 2] as const

const toolButton = 'flex items-center gap-1 rounded px-1.5 py-1 text-xs text-muted-foreground hover:bg-accent hover:text-foreground disabled:pointer-events-none disabled:opacity-40'

/** Barre d'outils du canevas : habillage, historique, presse-papiers. */
function CanvasTools({ deco, onDecoChange, history, clipboard }: Pick<Props, 'deco' | 'onDecoChange' | 'history' | 'clipboard'>) {
  const flow = useReactFlow()
  // Les nouveaux éléments apparaissent au centre de la vue.
  const at = (w: number, h: number) => {
    const pane = document.querySelector('.react-flow')?.getBoundingClientRect()
    const p = flow.screenToFlowPosition({ x: (pane?.left ?? 0) + (pane?.width ?? 800) / 2, y: (pane?.top ?? 0) + (pane?.height ?? 600) / 2 })
    return { x: Math.round(p.x - w / 2), y: Math.round(p.y - h / 2), w, h }
  }
  return (
    <Panel position="top-left" className="flex items-center gap-0.5 rounded-md border bg-card/95 p-0.5 shadow-sm" data-testid="canvas-tools">
      <button type="button" className={toolButton} title="Ajouter une note adhésive" onClick={() => onDecoChange({ ...deco, notes: [...deco.notes, { id: newId(), ...at(200, 120), text: '', color: 'amber' }] })}>
        <StickyNote className="size-3.5" /> Note
      </button>
      <button
        type="button"
        className={toolButton}
        title="Ajouter un groupe : un cadre titré (équipe, étape…) qui emmène les agents qu’il contient et peut se replier"
        onClick={() => onDecoChange({ ...deco, groups: [...deco.groups, { id: newId(), ...at(520, 300), title: `Groupe ${deco.groups.length + 1}`, color: 'sky' }] })}
      >
        <Group className="size-3.5" /> Groupe
      </button>
      <span className="mx-0.5 h-4 w-px bg-border" />
      <button type="button" className={toolButton} title="Annuler (Ctrl+Z)" aria-label="Annuler" disabled={!history.canUndo} onClick={history.undo}>
        <Undo2 className="size-3.5" />
      </button>
      <button type="button" className={toolButton} title="Rétablir (Ctrl+Y)" aria-label="Rétablir" disabled={!history.canRedo} onClick={history.redo}>
        <Redo2 className="size-3.5" />
      </button>
      <span className="mx-0.5 h-4 w-px bg-border" />
      <button type="button" className={toolButton} title="Copier le nœud sélectionné (Ctrl+C)" aria-label="Copier" disabled={!clipboard.canCopy} onClick={clipboard.copy}>
        <Copy className="size-3.5" />
      </button>
      <button type="button" className={toolButton} title="Coller le nœud copié dans ce pipeline (Ctrl+V)" aria-label="Coller" disabled={!clipboard.canPaste} onClick={clipboard.paste}>
        <ClipboardPaste className="size-3.5" />
      </button>
    </Panel>
  )
}

export function PipelineCanvas({ agents, edges, selection, onSelect, onConnect, onMove, live, orchestratorActive = false, deco, onDecoChange, onMoveMany, history, clipboard, advice, onAdvice }: Props) {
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
          : s.kind === 'subpipeline'
            ? 'Sous-pipeline en cours…'
          : s.kind === 'retry'
            ? 'Nouvelle tentative…'
          : s.kind === 'fallback'
            ? 'Repli sur le modèle de secours…'
          : s.kind === 'schema'
            ? 'Corrige le format de sa réponse…'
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
  // Consommation et dernière réponse de chaque agent, pour l'exécution qu'il vient de servir.
  const nodeTask = useLiveStore((s) => s.nodeTask)
  const startedAt = useLiveStore((s) => s.nodeStartedAt)
  const endedAt = useLiveStore((s) => s.nodeEndedAt)
  const metrics = useMemo(() => {
    const out: Record<string, NodeMetrics> = {}
    for (const a of agents) {
      const mine = liveSteps.filter((s) => s.agent_id === a.id && s.task_id === nodeTask[a.id])
      if (mine.length === 0) continue
      const usage = sumUsage(mine)
      const last = [...mine].reverse().find((s) => s.kind === 'final' && s.content.trim())
      const [start, end] = [startedAt[a.id], endedAt[a.id]]
      out[a.id] = {
        ...usage,
        seconds: start && end && end >= start ? (end - start) / 1000 : null,
        output: last ? last.content.replace(/\s+/g, ' ').trim().slice(0, 240) : null,
      }
    }
    return out
  }, [agents, liveSteps, nodeTask, startedAt, endedAt])
  // Moyennes de l'historique, montrées tant qu'aucune exécution n'est suivie.
  const finishedCount = useLiveStore((s) => s.finishedCount)
  const [averages, setAverages] = useState<Record<string, NodeAverage>>({})
  useEffect(() => {
    let cancelled = false
    void api
      .agentStats()
      .then((list: AgentStat[]) => {
        if (cancelled) return
        setAverages(
          Object.fromEntries(
            list
              .filter((s) => s.runs > 0)
              .map((s) => [s.agent_id, { runs: s.runs, seconds: s.avg_seconds, tokens: (s.input_tokens + s.output_tokens) / s.runs, cost: s.cost_usd === null ? null : s.cost_usd / s.runs }]),
          ),
        )
      })
      .catch(() => undefined)
    return () => {
      cancelled = true
    }
  }, [agents.length, finishedCount])

  // Horloge pour retirer l'animation une fois l'échange ancien.
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    if (!live) return
    const t = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(t)
  }, [live])

  const toggleConsole = useLiveStore((s) => s.toggleConsole)
  // En mode harnais, l'orchestrateur travaille entre deux délégations : son nœud rend ce travail visible.
  const showOrchestrator = live && orchestratorActive && nodeStatus[ORCHESTRATOR_ID] !== undefined
  const shown = useMemo(() => (showOrchestrator ? [...agents, orchestratorAgent(agents[0])] : agents), [agents, showOrchestrator])
  const [nodes, setNodes, onNodesChange] = useNodesState<FlowNode>([])
  // L'habillage courant, lu par les nœuds au moment d'une modification.
  const decoRef = useRef(deco)
  decoRef.current = deco
  const changeRef = useRef(onDecoChange)
  changeRef.current = onDecoChange
  // Dernière position enregistrée de chaque agent : si elle change (annulation, disposition), le nœud la suit.
  const savedPos = useRef(new Map<string, string>())
  // Déplacement d'un groupe en cours : positions de départ de ce qu'il emmène.
  const groupDrag = useRef<{ id: string; x: number; y: number; members: Map<string, { x: number; y: number }> } | null>(null)

  // Ce que chaque groupe contient (par le centre des éléments), et ce que les groupes repliés masquent.
  const { hidden, counts } = useMemo(() => {
    const hidden = new Set<string>()
    const counts: Record<string, number> = {}
    for (const g of deco.groups) {
      const inside = [
        ...agents.filter((a) => inGroup(g, ...center(a.pos_x, a.pos_y, AGENT_SIZE.w, AGENT_SIZE.h))).map((a) => a.id),
        ...deco.notes.filter((n) => inGroup(g, ...center(n.x, n.y, n.w, n.h))).map((n) => noteId(n.id)),
      ]
      counts[g.id] = inside.length
      if (g.collapsed) for (const id of inside) hidden.add(id)
    }
    return { hidden, counts }
  }, [deco, agents])

  useEffect(() => {
    const patchNote = (id: string, patch: Partial<CanvasNote>) => changeRef.current({ ...decoRef.current, notes: decoRef.current.notes.map((n) => (n.id === id ? { ...n, ...patch } : n)) })
    const patchGroup = (id: string, patch: Partial<CanvasGroup>) => changeRef.current({ ...decoRef.current, groups: decoRef.current.groups.map((g) => (g.id === id ? { ...g, ...patch } : g)) })
    setNodes((prev) => {
      const old = new Map(prev.map((n) => [n.id, n]))
      // Pendant un glissement, les positions affichées font foi.
      const keep = (id: string) => (groupDrag.current || old.get(id)?.dragging ? old.get(id)?.position : undefined)
      const groups: GroupFlowNode[] = deco.groups.map((g) => ({
        id: groupId(g.id),
        type: 'group' as const,
        position: keep(groupId(g.id)) ?? { x: g.x, y: g.y },
        width: g.w,
        height: g.collapsed ? GROUP_HEADER : g.h,
        zIndex: -1,
        dragHandle: `.${DECO_HANDLE}`,
        // Le cadre laisse passer les clics vers le canevas : seuls son bandeau et ses poignées réagissent.
        style: { pointerEvents: 'none' as const },
        selected: old.get(groupId(g.id))?.selected,
        data: {
          group: g,
          count: counts[g.id] ?? 0,
          onChange: (patch: Partial<CanvasGroup>) => patchGroup(g.id, patch),
          onDelete: () => changeRef.current({ ...decoRef.current, groups: decoRef.current.groups.filter((x) => x.id !== g.id) }),
        },
      }))
      const agentNodes: AgentFlowNode[] = shown.map((a) => {
        const existing = old.get(a.id)
        const home = a.id === ORCHESTRATOR_ID ? { x: Math.min(...agents.map((x) => x.pos_x)) - 280, y: Math.min(...agents.map((x) => x.pos_y)) } : { x: a.pos_x, y: a.pos_y }
        const saved = `${a.pos_x}:${a.pos_y}`
        const moved = a.id !== ORCHESTRATOR_ID && savedPos.current.has(a.id) && savedPos.current.get(a.id) !== saved
        savedPos.current.set(a.id, saved)
        return {
          id: a.id,
          type: 'agent' as const,
          position: (moved && !groupDrag.current && !existing?.dragging ? undefined : existing?.position) ?? home,
          hidden: hidden.has(a.id),
          selected: selection?.type === 'agent' && selection.id === a.id,
          data: { agent: a, status: live ? nodeStatus[a.id] : undefined, activity: live ? activity[a.id] : undefined, badges: badges[a.id], metrics: live ? metrics[a.id] : undefined, average: averages[a.id], advice: advice?.[a.id], onAdvice },
        }
      })
      const notes: NoteFlowNode[] = deco.notes.map((n) => ({
        id: noteId(n.id),
        type: 'note' as const,
        position: keep(noteId(n.id)) ?? { x: n.x, y: n.y },
        width: n.w,
        height: n.h,
        hidden: hidden.has(noteId(n.id)),
        dragHandle: `.${DECO_HANDLE}`,
        selected: old.get(noteId(n.id))?.selected,
        data: {
          note: n,
          onChange: (patch: Partial<CanvasNote>) => patchNote(n.id, patch),
          onDelete: () => changeRef.current({ ...decoRef.current, notes: decoRef.current.notes.filter((x) => x.id !== n.id) }),
        },
      }))
      return [...groups, ...agentNodes, ...notes]
    })
  }, [shown, agents, nodeStatus, activity, live, selection, setNodes, badges, deco, hidden, counts, metrics, averages, advice, onAdvice])

  const flowEdges = useMemo<LiveFlowEdge[]>(
    () => [
      // Lien discret entre l'orchestrateur et l'agent qu'il fait travailler en ce moment.
      ...(showOrchestrator
        ? agents
            .filter((a) => nodeStatus[a.id] === 'running')
            .map((a) => ({
              id: `orch-${a.id}`,
              source: ORCHESTRATOR_ID,
              target: a.id,
              animated: true,
              style: { stroke: '#fbbf24', strokeDasharray: '4 4' },
              markerEnd: { type: MarkerType.ArrowClosed, color: '#fbbf24' },
            }))
        : []) as unknown as LiveFlowEdge[],
      ...edges.map((e) => {
        const activity = live ? pairs[pairKey(e.from_agent_id, e.to_agent_id)] : undefined
        // En harnais, l'orchestrateur n'échange pas par les liens : un agent au travail anime ceux qui le relient à ses voisins.
        const engaged = live && showOrchestrator && (nodeStatus[e.from_agent_id] === 'running' || nodeStatus[e.to_agent_id] === 'running')
        const recent = engaged || (!!activity && now - activity.at < RECENT_MS)
        return {
          id: e.id,
          type: 'live' as const,
          source: e.from_agent_id,
          target: e.to_agent_id,
          animated: recent,
          // Un lien vers un agent masqué par un groupe replié disparaît avec lui.
          hidden: hidden.has(e.from_agent_id) || hidden.has(e.to_agent_id),
          selected: selection?.type === 'edge' && selection.id === e.id,
          markerEnd: { type: MarkerType.ArrowClosed, color: edgeColor(e.kind) },
          data: { kind: e.kind, condition: e.condition ?? undefined, activity, recent, onSelect: (id: string) => onSelect({ type: 'edge', id }) },
        }
      }),
    ],
    [edges, agents, nodeStatus, showOrchestrator, pairs, live, now, selection, onSelect, hidden],
  )

  const handleConnect = (c: Connection) => {
    if (c.source && c.target && c.source !== c.target) onConnect(c.source, c.target)
  }
  const handleNodeClick: NodeMouseHandler<FlowNode> = (_, node) => {
    if (node.type !== 'agent') return
    if (node.id === ORCHESTRATOR_ID) return toggleConsole(ORCHESTRATOR_ID)
    onSelect({ type: 'agent', id: node.id })
  }

  // Un groupe emmène les agents et les notes dont le centre est dans son cadre.
  const handleDragStart: OnNodeDrag<FlowNode> = (_, node) => {
    if (node.type !== 'group') return
    const g = node.data.group
    const members = new Map<string, { x: number; y: number }>()
    for (const n of nodes) {
      if (n.id === ORCHESTRATOR_ID || n.type === 'group') continue
      const [w, h] = n.type === 'note' ? [n.data.note.w, n.data.note.h] : [AGENT_SIZE.w, AGENT_SIZE.h]
      if (inGroup(g, ...center(n.position.x, n.position.y, w, h))) members.set(n.id, { ...n.position })
    }
    groupDrag.current = { id: node.id, x: node.position.x, y: node.position.y, members }
  }
  const handleDrag: OnNodeDrag<FlowNode> = (_, node) => {
    // Espace d'équipe : les collègues voient l'agent bouger pendant le geste.
    if (node.type === 'agent' && node.id !== ORCHESTRATOR_ID) sendDrag(node.id, node.position.x, node.position.y)
    const drag = groupDrag.current
    if (!drag || drag.id !== node.id) return
    const [dx, dy] = [node.position.x - drag.x, node.position.y - drag.y]
    setNodes((ns) =>
      ns.map((n) => {
        const from = drag.members.get(n.id)
        return from ? { ...n, position: { x: from.x + dx, y: from.y + dy } } : n
      }),
    )
  }
  const handleDragStop: OnNodeDrag<FlowNode> = (_, node) => {
    const [x, y] = [Math.round(node.position.x), Math.round(node.position.y)]
    if (node.type === 'agent') {
      if (node.id !== ORCHESTRATOR_ID) onMove(node.id, x, y)
      return
    }
    if (node.type === 'note') {
      const n = node.data.note
      if (n.x !== x || n.y !== y) onDecoChange({ ...deco, notes: deco.notes.map((o) => (o.id === n.id ? { ...o, x, y } : o)) })
      return
    }
    const drag = groupDrag.current
    groupDrag.current = null
    const g = node.data.group
    const [dx, dy] = [x - g.x, y - g.y]
    if (dx === 0 && dy === 0) return
    const members = drag?.members ?? new Map<string, { x: number; y: number }>()
    const moves: NodeMove[] = []
    for (const [id, from] of members) if (!id.startsWith('note:')) moves.push({ id, x: Math.round(from.x + dx), y: Math.round(from.y + dy) })
    onMoveMany(moves, {
      groups: deco.groups.map((o) => (o.id === g.id ? { ...o, x, y } : o)),
      notes: deco.notes.map((o) => {
        const from = members.get(noteId(o.id))
        return from ? { ...o, x: Math.round(from.x + dx), y: Math.round(from.y + dy) } : o
      }),
    })
  }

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
      onNodeDragStart={handleDragStart}
      onNodeDrag={handleDrag}
      onNodeDragStop={handleDragStop}
      fitView
      fitViewOptions={{ padding: 0.3, maxZoom: 1 }}
      deleteKeyCode={null}
      proOptions={{ hideAttribution: true }}
    >
      <Background gap={20} />
      <Controls showInteractive={false} />
      <MiniMap pannable zoomable className="!bg-card" />
      <CanvasTools deco={deco} onDecoChange={onDecoChange} history={history} clipboard={clipboard} />
      <PeerLayer />
    </ReactFlow>
  )
}
