import { useEffect, useMemo, useState } from 'react'

import { BarList, ColumnChart, compact, type Column } from '@/components/charts/Charts'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { api } from '@/lib/api'
import type { Agent, AgentStat, DailyStat } from '@/lib/types'
import { cn } from '@/lib/utils'
import { useLiveStore } from '@/stores/live'

const RANGES = [
  { days: 7, label: '7 jours' },
  { days: 30, label: '30 jours' },
  { days: 90, label: '90 jours' },
]

const dayLabel = (iso: string) => `${iso.slice(8, 10)}/${iso.slice(5, 7)}`
const dayTitle = (iso: string) => new Date(`${iso}T12:00:00Z`).toLocaleDateString('fr-FR', { weekday: 'long', day: 'numeric', month: 'long' })

/** Toutes les journées de la période, y compris celles sans activité (sinon l'axe du temps mentirait). */
function fillDays(stats: DailyStat[], days: number): DailyStat[] {
  const byDay = new Map(stats.map((s) => [s.day, s]))
  const out: DailyStat[] = []
  const today = new Date()
  for (let i = days - 1; i >= 0; i--) {
    const d = new Date(Date.UTC(today.getUTCFullYear(), today.getUTCMonth(), today.getUTCDate() - i))
    const key = d.toISOString().slice(0, 10)
    out.push(byDay.get(key) ?? { day: key, succeeded: 0, failed: 0, cancelled: 0, input_tokens: 0, output_tokens: 0, cost_usd: null })
  }
  return out
}

/** Graphiques d'activité : exécutions par jour et par état, consommation par jour, jetons par agent. */
export function ActivityCharts({ agents, agentStats }: { agents: Agent[]; agentStats: AgentStat[] }) {
  const finished = useLiveStore((s) => s.finishedCount)
  const [days, setDays] = useState(30)
  const [stats, setStats] = useState<DailyStat[]>([])
  useEffect(() => {
    void api.dailyStats(days).then(setStats)
  }, [days, finished])

  const filled = useMemo(() => fillDays(stats, days), [stats, days])
  const hasCost = filled.some((d) => d.cost_usd !== null)
  const [metric, setMetric] = useState<'tokens' | 'cost'>('tokens')
  const showCost = metric === 'cost' && hasCost

  const runs: Column[] = filled.map((d) => ({
    label: dayLabel(d.day),
    title: dayTitle(d.day),
    segments: [
      { label: 'Réussies', value: d.succeeded, color: 'var(--viz-good)' },
      { label: 'En échec', value: d.failed, color: 'var(--viz-critical)' },
      { label: 'Annulées', value: d.cancelled, color: 'var(--viz-neutral)' },
    ],
  }))
  const usage: Column[] = filled.map((d) => ({
    label: dayLabel(d.day),
    title: dayTitle(d.day),
    segments: showCost
      ? [{ label: 'Coût', value: d.cost_usd ?? 0, color: 'var(--viz-1)' }]
      : [
          { label: 'Jetons en entrée', value: d.input_tokens, color: 'var(--viz-1)' },
          { label: 'Jetons en sortie', value: d.output_tokens, color: 'var(--viz-2)' },
        ],
  }))
  const totalRuns = filled.reduce((s, d) => s + d.succeeded + d.failed + d.cancelled, 0)
  const ok = filled.reduce((s, d) => s + d.succeeded, 0)
  const totalTokens = filled.reduce((s, d) => s + d.input_tokens + d.output_tokens, 0)
  const totalCost = filled.reduce((s, d) => s + (d.cost_usd ?? 0), 0)

  const perAgent = [...agentStats]
    .map((s) => ({ s, total: s.input_tokens + s.output_tokens }))
    .filter((x) => x.total > 0)
    .sort((a, b) => b.total - a.total)
    .slice(0, 8)
    .map(({ s, total }) => ({
      label: agents.find((a) => a.id === s.agent_id)?.name ?? '(agent supprimé)',
      value: total,
      detail: [
        { label: 'Entrée', value: compact(s.input_tokens) },
        { label: 'Sortie', value: compact(s.output_tokens) },
        { label: 'Passages', value: `${s.runs}` },
        ...(s.cost_usd != null ? [{ label: 'Coût', value: `${s.cost_usd.toFixed(2)} $` }] : []),
      ],
    }))

  const Toggle = <T extends string | number>({ value, options, onChange }: { value: T; options: { value: T; label: string }[]; onChange: (v: T) => void }) => (
    <div className="flex overflow-hidden rounded-md border text-xs font-normal">
      {options.map((o) => (
        <button key={String(o.value)} type="button" onClick={() => onChange(o.value)} className={cn('px-2 py-0.5', value === o.value ? 'bg-accent font-medium' : 'text-muted-foreground hover:bg-accent/50')}>
          {o.label}
        </button>
      ))}
    </div>
  )

  return (
    <div className="grid gap-4 lg:grid-cols-3">
      <Card size="sm">
        <CardHeader>
          <CardTitle className="flex items-center justify-between gap-2">
            Exécutions par jour
            <Toggle value={days} options={RANGES.map((r) => ({ value: r.days, label: r.label }))} onChange={setDays} />
          </CardTitle>
          <p className="text-xs text-muted-foreground">
            {totalRuns} exécution(s){totalRuns > 0 && ` · ${Math.round((ok / totalRuns) * 100)} % réussies`}
          </p>
        </CardHeader>
        <CardContent>
          <ColumnChart columns={runs} empty="Aucune exécution sur la période." format={(n) => `${Math.round(n)}`} integer />
        </CardContent>
      </Card>

      <Card size="sm">
        <CardHeader>
          <CardTitle className="flex items-center justify-between gap-2">
            Consommation par jour
            {hasCost && (
              <Toggle
                value={metric}
                options={[
                  { value: 'tokens', label: 'Jetons' },
                  { value: 'cost', label: 'Coût' },
                ]}
                onChange={setMetric}
              />
            )}
          </CardTitle>
          <p className="text-xs text-muted-foreground">
            {compact(totalTokens)} jetons{hasCost && ` · ${totalCost.toFixed(2)} $`} sur la période
          </p>
        </CardHeader>
        <CardContent>
          <ColumnChart columns={usage} empty="Aucune consommation enregistrée sur la période." format={showCost ? (n) => `${n.toFixed(n < 10 ? 2 : 0)} $` : compact} />
        </CardContent>
      </Card>

      <Card size="sm">
        <CardHeader>
          <CardTitle>Jetons par agent</CardTitle>
          <p className="text-xs text-muted-foreground">Depuis le début, entrée et sortie cumulées</p>
        </CardHeader>
        <CardContent>
          <BarList bars={perAgent} empty="Aucune consommation enregistrée." />
        </CardContent>
      </Card>
    </div>
  )
}
