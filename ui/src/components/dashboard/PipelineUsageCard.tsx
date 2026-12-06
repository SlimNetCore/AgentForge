import { ArrowDownRight, ArrowUpRight, Minus } from 'lucide-react'
import { useEffect, useState } from 'react'

import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { api } from '@/lib/api'
import type { Pipeline } from '@/lib/types'

type Usage = Awaited<ReturnType<typeof api.pipelineUsage>>[number]

/** Tendance 7 jours / 7 jours précédents : flèche et variation ; un coût qui monte est signalé en orange. */
function Trend({ now, before, money }: { now: number | null; before: number | null; money?: boolean }) {
  const a = now ?? 0
  const b = before ?? 0
  if (a === 0 && b === 0) return <span className="text-muted-foreground">—</span>
  const text = money ? `${a.toFixed(2)} $` : `${a}`
  if (b === 0) return <span>{text} <ArrowUpRight className="inline size-3 text-state-waiting" /></span>
  const pct = Math.round(((a - b) / b) * 100)
  const Icon = pct > 0 ? ArrowUpRight : pct < 0 ? ArrowDownRight : Minus
  return (
    <span className="whitespace-nowrap">
      {text}{' '}
      <span className={pct > 0 && money ? 'text-state-waiting' : 'text-muted-foreground'}>
        <Icon className="inline size-3" /> {pct > 0 ? '+' : ''}
        {pct} %
      </span>
    </span>
  )
}

/** Coût, volume et taux de réussite par pipeline, avec la tendance par rapport à la semaine précédente. */
export function PipelineUsageCard({ pipelines }: { pipelines: Pipeline[] }) {
  const [rows, setRows] = useState<Usage[]>([])
  useEffect(() => {
    void api.pipelineUsage().then(setRows).catch(() => setRows([]))
  }, [])
  return (
    <Card size="sm">
      <CardHeader>
        <CardTitle>Coût et activité par pipeline</CardTitle>
      </CardHeader>
      <CardContent className="overflow-x-auto">
        {rows.length === 0 ? (
          <p className="text-sm text-muted-foreground">Aucune exécution enregistrée pour l’instant.</p>
        ) : (
          <table className="w-full text-sm">
            <thead className="text-left text-xs text-muted-foreground">
              <tr>
                {['Pipeline', 'Exécutions', 'Réussite', 'Jetons', 'Coût total', 'Coût 7 j (vs 7 j avant)', 'Exécutions 7 j'].map((h) => (
                  <th key={h} className="pb-1.5 pr-3 font-medium whitespace-nowrap">
                    {h}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows.map((r) => {
                const done = r.succeeded + r.failed
                return (
                  <tr key={r.pipeline_id} className="border-t">
                    <td className="py-1.5 pr-3 font-medium">{pipelines.find((p) => p.id === r.pipeline_id)?.name ?? <span className="text-muted-foreground">(pipeline supprimé)</span>}</td>
                    <td className="py-1.5 pr-3">{r.runs}</td>
                    <td className="py-1.5 pr-3">{done === 0 ? '—' : `${Math.round((r.succeeded / done) * 100)} %`}</td>
                    <td className="py-1.5 pr-3 whitespace-nowrap">{(r.input_tokens + r.output_tokens).toLocaleString('fr-FR')}</td>
                    <td className="py-1.5 pr-3">{r.cost_usd == null ? '—' : `${r.cost_usd.toFixed(2)} $`}</td>
                    <td className="py-1.5 pr-3">
                      <Trend now={r.cost_last_7d} before={r.cost_prev_7d} money />
                    </td>
                    <td className="py-1.5">
                      <Trend now={r.runs_last_7d} before={r.runs_prev_7d} />
                    </td>
                  </tr>
                )
              })}
            </tbody>
          </table>
        )}
      </CardContent>
    </Card>
  )
}
