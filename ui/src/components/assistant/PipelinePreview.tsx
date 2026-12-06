import { Workflow, X } from 'lucide-react'
import { useEffect, useMemo, useState } from 'react'

import { Button } from '@/components/ui/button'
import { api } from '@/lib/api'
import type { Agent, EdgeKind, PipelineDetail } from '@/lib/types'
import { edgeColor } from '@/lib/ui'

import { layoutPreview, NODE_H, NODE_W } from './preview'

interface Props {
  /** Nom ou identifiant du pipeline visé. */
  target: string
  /** Change à chaque action qui modifie quelque chose : déclenche une relecture. */
  refreshKey: number
  onOpen: (nameOrId: string) => void
  onClose: () => void
}

type State = { kind: 'loading' } | { kind: 'missing' } | { kind: 'ready'; detail: PipelineDetail; agents: Agent[] }

/** Le pipeline en construction, dessiné au fil des actions de l'Assistant (lecture seule). */
export function PipelinePreview({ target, refreshKey, onOpen, onClose }: Props) {
  const [state, setState] = useState<State>({ kind: 'loading' })

  useEffect(() => {
    let cancelled = false
    void (async () => {
      try {
        const list = await api.pipelineList()
        const p = list.find((x) => x.id === target) ?? list.find((x) => x.name.toLowerCase() === target.toLowerCase())
        if (!p) return !cancelled && setState({ kind: 'missing' })
        const [detail, agents] = await Promise.all([api.pipelineDetail(p.id), api.agentList()])
        if (!cancelled) setState({ kind: 'ready', detail, agents })
      } catch {
        if (!cancelled) setState({ kind: 'missing' })
      }
    })()
    return () => {
      cancelled = true
    }
  }, [target, refreshKey])

  const layout = useMemo(() => (state.kind === 'ready' ? layoutPreview(state.detail.agent_ids, state.detail.edges.map((e) => ({ from: e.from_agent_id, to: e.to_agent_id, kind: e.kind }))) : null), [state])
  const name = (id: string) => (state.kind === 'ready' ? (state.agents.find((a) => a.id === id)?.name ?? '?') : '?')
  const role = (id: string) => (state.kind === 'ready' ? (state.agents.find((a) => a.id === id)?.role ?? '') : '')
  const pos = (id: string) => layout?.nodes.find((n) => n.id === id)

  return (
    <aside className="hidden w-80 shrink-0 flex-col border-l xl:flex" data-testid="assistant-preview">
      <div className="flex items-center gap-2 border-b p-3 text-sm">
        <Workflow className="size-4 text-muted-foreground" />
        <span className="min-w-0 flex-1 truncate font-medium">{state.kind === 'ready' ? state.detail.pipeline.name : target}</span>
        <Button size="icon" variant="ghost" className="size-7" title="Fermer l’aperçu" onClick={onClose}>
          <X className="size-3.5" />
        </Button>
      </div>
      <div className="min-h-0 flex-1 overflow-auto p-3">
        {state.kind === 'loading' && <p className="text-xs text-muted-foreground">Chargement…</p>}
        {state.kind === 'missing' && <p className="text-xs text-muted-foreground" data-testid="assistant-preview-missing">Pipeline « {target} » introuvable (supprimé ou pas encore créé).</p>}
        {state.kind === 'ready' && layout && layout.nodes.length === 0 && <p className="text-xs text-muted-foreground">Le pipeline est encore vide : les agents apparaîtront ici dès qu’ils sont ajoutés.</p>}
        {state.kind === 'ready' && layout && layout.nodes.length > 0 && (
          <svg width={layout.width + 8} height={layout.height + 8} viewBox={`-4 -4 ${layout.width + 8} ${layout.height + 8}`} role="img" aria-label="Aperçu du pipeline" data-testid="assistant-preview-graph">
            <defs>
              <marker id="pv-arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse">
                <path d="M 0 0 L 10 5 L 0 10 z" fill="currentColor" className="text-muted-foreground" />
              </marker>
            </defs>
            {layout.edges.map((e, i) => {
              const a = pos(e.from)
              const b = pos(e.to)
              if (!a || !b) return null
              const back = b.x <= a.x
              const [x1, y1] = [a.x + (back ? NODE_W / 2 : NODE_W), a.y + NODE_H / 2]
              const [x2, y2] = [b.x + (back ? NODE_W / 2 : 0), b.y + NODE_H / 2]
              return <line key={`${e.from}-${e.to}-${i}`} x1={x1} y1={y1} x2={x2} y2={y2} stroke={edgeColor(e.kind as EdgeKind)} strokeWidth={1.5} strokeDasharray={back ? '4 3' : undefined} markerEnd="url(#pv-arrow)" />
            })}
            {layout.nodes.map((n) => (
              <g key={n.id} transform={`translate(${n.x} ${n.y})`}>
                <rect width={NODE_W} height={NODE_H} rx={8} className="fill-card stroke-border" strokeWidth={1} />
                <text x={10} y={19} className="fill-foreground text-[11px] font-medium">{name(n.id).slice(0, 22)}</text>
                <text x={10} y={33} className="fill-muted-foreground text-[9px]">{role(n.id).slice(0, 26)}</text>
              </g>
            ))}
          </svg>
        )}
      </div>
      {state.kind === 'ready' && (
        <div className="border-t p-2">
          <Button size="sm" variant="outline" className="w-full" onClick={() => onOpen(state.detail.pipeline.id)}>
            <Workflow className="size-3.5" /> Ouvrir dans le Studio
          </Button>
        </div>
      )}
    </aside>
  )
}
