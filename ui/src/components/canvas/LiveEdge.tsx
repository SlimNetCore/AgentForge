import { BaseEdge, EdgeLabelRenderer, getBezierPath, type Edge, type EdgeProps } from '@xyflow/react'

import { MESSAGE_COLORS, MESSAGE_LABELS, edgeColor, edgeLabel } from '@/lib/ui'
import type { EdgeKind } from '@/lib/types'
import type { PairActivity } from '@/stores/live'
import { cn } from '@/lib/utils'

export type LiveEdgeData = {
  kind: EdgeKind
  /** Condition du lien (`contains:x` / `not_contains:x`), affichée sur l'étiquette. */
  condition?: string
  /** Dernier échange sur ce lien, affiché dans le badge tant qu'il est récent. */
  activity?: PairActivity
  recent: boolean
  onSelect: (edgeId: string) => void
}
export type LiveFlowEdge = Edge<LiveEdgeData, 'live'>

export function LiveEdge(props: EdgeProps<LiveFlowEdge>) {
  const { id, sourceX, sourceY, targetX, targetY, sourcePosition, targetPosition, data, selected, markerEnd } = props
  const [path, labelX, labelY] = getBezierPath({ sourceX, sourceY, sourcePosition, targetX, targetY, targetPosition })
  const kind = data?.kind ?? 'delegation'
  const color = edgeColor(kind)
  const recent = data?.recent ?? false

  return (
    <>
      <BaseEdge
        id={id}
        path={path}
        markerEnd={markerEnd}
        style={{ stroke: color, strokeWidth: selected || recent ? 3 : 1.75, opacity: selected || recent ? 1 : 0.7 }}
      />
      <EdgeLabelRenderer>
        <button
          type="button"
          style={{ transform: `translate(-50%, -50%) translate(${labelX}px, ${labelY}px)` }}
          className={cn(
            'nodrag nopan pointer-events-auto absolute max-w-60 cursor-pointer rounded-full border bg-card px-2 py-0.5 text-[10px] shadow-sm',
            selected && 'border-primary',
            recent && 'border-transparent ring-2',
          )}
          onClick={() => data?.onSelect(id)}
        >
          {recent && data?.activity ? (
            <span className="flex items-center gap-1.5">
              <span className={cn('rounded px-1', MESSAGE_COLORS[data.activity.kind])}>{MESSAGE_LABELS[data.activity.kind]}</span>
              <span className="truncate">{data.activity.summary}</span>
            </span>
          ) : (
            <span className="flex items-center gap-1">
              <span style={{ color }}>{edgeLabel(kind)}</span>
              {data?.condition && (
                <span className="truncate text-muted-foreground" title="Condition du lien">
                  · si {data.condition.startsWith('not_contains:') ? 'sans' : 'contient'} « {data.condition.replace(/^(not_contains|contains):/, '')} »
                </span>
              )}
            </span>
          )}
        </button>
      </EdgeLabelRenderer>
    </>
  )
}
