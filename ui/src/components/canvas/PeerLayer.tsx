import { useReactFlow, ViewportPortal } from '@xyflow/react'
import { MousePointer2 } from 'lucide-react'
import { useEffect } from 'react'

import { useAppStore } from '@/stores/app'
import { peerColor, sendCursor, usePresence } from '@/stores/presence'
import { useSession } from '@/stores/session'

/**
 * Collègues sur le canevas (espace d'équipe) : leurs pointeurs nommés, et les agents qu'ils glissent, qui bougent
 * ici pendant le geste. Envoie aussi mon propre pointeur. À placer dans `<ReactFlow>`. Rien en mode local.
 */
export function PeerLayer() {
  const team = useSession((s) => s.serverUrl !== null)
  return team ? <Peers /> : null
}

function Peers() {
  const flow = useReactFlow()
  const pipelineId = useAppStore((s) => s.pipelineId)
  const you = usePresence((s) => s.you)
  const peers = usePresence((s) => s.peers)
  const cursors = usePresence((s) => s.cursors)
  const drags = usePresence((s) => s.drags)

  // Mon pointeur, en coordonnées du canevas : il tombe au même endroit chez les autres, quel que soit leur zoom.
  useEffect(() => {
    // Un seul canevas est affiché à la fois.
    const pane = document.querySelector<HTMLElement>('.react-flow')
    if (!pane) return
    const move = (e: MouseEvent) => {
      const p = flow.screenToFlowPosition({ x: e.clientX, y: e.clientY })
      sendCursor(p.x, p.y)
    }
    pane.addEventListener('mousemove', move)
    return () => pane.removeEventListener('mousemove', move)
  }, [flow])

  // Un agent glissé par un collègue suit son geste (sauf si je le glisse moi-même).
  useEffect(() => {
    if (Object.keys(drags).length === 0) return
    flow.setNodes((nodes) => nodes.map((n) => (drags[n.id] && !n.dragging ? { ...n, position: drags[n.id] } : n)))
  }, [drags, flow])

  return (
    <ViewportPortal>
      {peers
        .filter((p) => p.conn !== you && p.pipeline === pipelineId && cursors[p.conn])
        .map((p) => (
          <div
            key={p.conn}
            data-testid="peer-cursor"
            className="pointer-events-none absolute left-0 top-0 z-50 transition-transform duration-75 ease-linear"
            style={{ transform: `translate(${cursors[p.conn].x}px, ${cursors[p.conn].y}px)`, color: peerColor(p) }}
          >
            <MousePointer2 className="size-4 fill-current" />
            <span className="ml-3 whitespace-nowrap rounded px-1 py-0.5 text-[10px] font-medium text-white" style={{ backgroundColor: peerColor(p) }}>
              {p.name}
            </span>
          </div>
        ))}
    </ViewportPortal>
  )
}
