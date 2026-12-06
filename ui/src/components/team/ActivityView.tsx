import { useCallback, useEffect, useState } from 'react'

import { Button } from '@/components/ui/button'
import { api } from '@/lib/api'
import { subscribe } from '@/lib/transport'
import { timeAgo } from '@/lib/ui'

import { describe, mergeLive, type ActivityEntry } from './activity'

const PAGE = 50
const MAX = 500

/** Qui a fait quoi dans l'espace d'équipe : les actions récentes, en direct. Jamais de contenu. */
export function ActivityView() {
  const [list, setList] = useState<ActivityEntry[]>([])
  const [more, setMore] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [loading, setLoading] = useState(true)

  useEffect(() => {
    let alive = true
    api.activityList(PAGE).then((l) => { if (alive) { setList(l); setMore(l.length === PAGE) } }).catch((e) => alive && setError(String(e))).finally(() => alive && setLoading(false))
    // Les lignes reçues en direct s'ajoutent en tête ; l'événement porte les mêmes champs que la liste.
    const stop = subscribe((e) => {
      if (e.type !== 'activity') return
      const { type: _type, ...entry } = e
      setList((l) => mergeLive(l, entry, MAX))
    })
    return () => { alive = false; void stop.then((s) => s()) }
  }, [])

  const loadMore = useCallback(() => {
    const last = list[list.length - 1]
    if (!last) return
    api.activityList(PAGE, last.id).then((l) => {
      setList((cur) => [...cur, ...l.filter((x) => !cur.some((c) => c.id === x.id))].slice(0, MAX))
      setMore(l.length === PAGE)
    }).catch((e) => setError(String(e)))
  }, [list])

  return (
    <div data-testid="activity-view" className="mx-auto flex h-full w-full max-w-2xl flex-col gap-3 overflow-y-auto p-6">
      <div>
        <h1 className="text-lg font-semibold">Activité de l'équipe</h1>
        <p className="text-sm text-muted-foreground">Qui a fait quoi, en direct. Seules les actions sont gardées, jamais le contenu des échanges ni des réglages.</p>
      </div>
      {error && <p className="text-sm text-destructive">{error}</p>}
      {!loading && list.length === 0 && !error && <p className="text-sm text-muted-foreground">Rien pour l'instant.</p>}
      <ul className="flex flex-col divide-y rounded-lg border">
        {list.map((e) => (
          <li key={e.id} data-testid="activity-row" className="flex items-baseline gap-3 px-3 py-2 text-sm">
            <span className="min-w-0 flex-1">{describe(e)}</span>
            <time dateTime={e.at} title={new Date(e.at).toLocaleString('fr-FR')} className="shrink-0 text-xs text-muted-foreground">{timeAgo(e.at)}</time>
          </li>
        ))}
      </ul>
      {more && <Button variant="outline" size="sm" className="self-center" onClick={loadMore}>Charger plus</Button>}
    </div>
  )
}
