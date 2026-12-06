import { initials, peerColor, usePresence } from '@/stores/presence'
import { useAppStore } from '@/stores/app'
import { useSession } from '@/stores/session'

const VIEWS: Record<string, string> = { studio: 'Studio', dashboard: 'Dashboard', monitor: 'Suivi des agents', knowledge: 'Connaissance & Chat', assistant: 'Assistant', settings: 'Paramètres' }

/** Les collègues connectés à l'espace : une pastille par personne, estompée si elle regarde autre chose. Rien en mode local. */
export function PresenceBar() {
  const team = useSession((s) => s.serverUrl !== null)
  const peers = usePresence((s) => s.peers)
  const you = usePresence((s) => s.you)
  const pipelineId = useAppStore((s) => s.pipelineId)
  const pipelines = useAppStore((s) => s.pipelines)
  if (!team || you === null) return null
  // Une pastille par personne, pas par onglet : on garde de préférence l'onglet qui regarde ce pipeline.
  const me = peers.find((p) => p.conn === you)
  const byPerson = new Map<string, (typeof peers)[number]>()
  for (const p of peers) {
    if (p.conn === you || (p.user_id !== null && p.user_id === me?.user_id)) continue
    const key = p.user_id ?? `conn:${p.conn}`
    const kept = byPerson.get(key)
    if (!kept || (p.view === 'studio' && p.pipeline === pipelineId)) byPerson.set(key, p)
  }
  const others = [...byPerson.values()]
  return (
    <div data-testid="presence-bar" className="flex items-center gap-1.5 text-xs text-muted-foreground">
      <div className="flex -space-x-1.5">
        {others.slice(0, 6).map((p) => {
          const here = p.view === 'studio' && p.pipeline === pipelineId
          const where = p.view === 'studio' && p.pipeline ? `Studio — ${pipelines.find((x) => x.id === p.pipeline)?.name ?? 'un pipeline'}` : (VIEWS[p.view] ?? 'connecté')
          return (
            <span
              key={p.conn}
              data-testid="presence-peer"
              title={`${p.name} — ${here ? 'sur ce pipeline' : where}`}
              className="flex size-6 items-center justify-center rounded-full border-2 border-background text-[10px] font-semibold text-white"
              style={{ backgroundColor: peerColor(p), opacity: here ? 1 : 0.45 }}
            >
              {initials(p.name)}
            </span>
          )
        })}
      </div>
      <span>{others.length === 0 ? 'Vous êtes seul en ligne' : `${others.length + 1} en ligne`}</span>
    </div>
  )
}
