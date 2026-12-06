import { ArrowDownRight, ArrowUpRight, Lightbulb, PiggyBank } from 'lucide-react'
import { useEffect, useMemo, useState } from 'react'

import { BarList, ColumnChart, compact, type Column } from '@/components/charts/Charts'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardHeader, CardTitle } from '@/components/ui/card'
import { api, type CostInsights as Insights } from '@/lib/api'
import type { Agent, Pipeline } from '@/lib/types'
import { cn } from '@/lib/utils'
import { useAppStore } from '@/stores/app'
import { useLiveStore } from '@/stores/live'

const RANGES = [
  { value: 7, label: '7 jours' },
  { value: 30, label: '30 jours' },
  { value: 90, label: '90 jours' },
]
/** Séries nommées au plus ; au-delà, le reste est regroupé dans « Autres ». */
const MAX_SERIES = 6
const OTHER = '__other__'
const NONE = '__none__'

const money = (n: number) => `${n.toFixed(n >= 100 ? 0 : 2)} $`
const dayLabel = (iso: string) => `${iso.slice(8, 10)}/${iso.slice(5, 7)}`
const dayTitle = (iso: string) => new Date(`${iso}T12:00:00Z`).toLocaleDateString('fr-FR', { weekday: 'long', day: 'numeric', month: 'long' })
const pct = (n: number) => `${Math.round(n * 100)} %`

function Toggle<T extends string | number>({ value, options, onChange, label }: { value: T; options: { value: T; label: string }[]; onChange: (v: T) => void; label: string }) {
  return (
    <div role="group" aria-label={label} className="flex overflow-hidden rounded-md border text-xs font-normal">
      {options.map((o) => (
        <button key={String(o.value)} type="button" aria-pressed={value === o.value} onClick={() => onChange(o.value)} className={cn('px-2 py-0.5', value === o.value ? 'bg-accent font-medium' : 'text-muted-foreground hover:bg-accent/50')}>
          {o.label}
        </button>
      ))}
    </div>
  )
}

/** Variation entre deux périodes, avec une flèche et un mot : la couleur n'est pas le seul indice. */
function Trend({ now, before, unit, goodWhenUp }: { now: number; before: number | null; unit: 'percent' | 'points'; goodWhenUp: boolean }) {
  if (before === null || (unit === 'percent' && before === 0)) return null
  const delta = unit === 'percent' ? (now - before) / before : now - before
  if (Math.abs(delta) < 0.01) return <span className="text-muted-foreground">stable</span>
  const up = delta > 0
  const Icon = up ? ArrowUpRight : ArrowDownRight
  return (
    <span className={cn('inline-flex items-center gap-0.5 whitespace-nowrap', up === goodWhenUp ? 'text-state-success' : 'text-state-error')}>
      <Icon className="size-3" />
      {up ? '+' : '−'}
      {Math.round(Math.abs(delta) * 100)} {unit === 'percent' ? '%' : 'pts'}
    </span>
  )
}

/**
 * Tableau de bord orienté décisions : où part l'argent (par pipeline ou par agent, dans le temps),
 * ce qui réussit, ce que le cache et la compaction évitent de payer, et quoi regarder en premier.
 */
export function CostInsights({ agents, pipelines }: { agents: Agent[]; pipelines: Pipeline[] }) {
  const finished = useLiveStore((s) => s.finishedCount)
  const [days, setDays] = useState(30)
  const [by, setBy] = useState<'pipeline' | 'agent'>('pipeline')
  const [data, setData] = useState<Insights | null>(null)
  useEffect(() => {
    void api
      .costInsights(days)
      .then(setData)
      .catch(() => setData(null))
  }, [days, finished])

  const view = useMemo(() => {
    if (!data) return null
    const hasCost = data.points.some((p) => p.cost_usd !== null)
    const valueOf = (p: Insights['points'][number]) => (hasCost ? (p.cost_usd ?? 0) : p.input_tokens + p.output_tokens)
    const pipelineName = (id: string | null) => (id === null ? 'Essais et assistant' : (pipelines.find((p) => p.id === id)?.name ?? '(pipeline supprimé)'))
    const agentName = (id: string) => agents.find((a) => a.id === id)?.name ?? '(agent supprimé)'
    const keyOf = (p: Insights['points'][number]) => (by === 'pipeline' ? (p.pipeline_id ?? NONE) : p.agent_id)
    const nameOf = (key: string) => (key === OTHER ? 'Autres' : by === 'pipeline' ? pipelineName(key === NONE ? null : key) : agentName(key))

    const totals = new Map<string, number>()
    for (const p of data.points) totals.set(keyOf(p), (totals.get(keyOf(p)) ?? 0) + valueOf(p))
    const ranked = [...totals.entries()].sort((a, b) => b[1] - a[1])
    const named = new Set(ranked.slice(0, MAX_SERIES).map(([k]) => k))
    // La couleur suit l'entité (ordre des identifiants), pas son rang : elle ne change pas quand le classement bouge.
    const colors = new Map([...totals.keys()].sort().filter((k) => named.has(k)).map((k, i) => [k, `var(--viz-${i + 1})`]))
    const series = [...[...colors.keys()], ...(ranked.length > MAX_SERIES ? [OTHER] : [])]
    const colorOf = (key: string) => colors.get(key) ?? 'var(--viz-neutral)'

    const byDay = new Map<string, Map<string, number>>()
    for (const p of data.points) {
      const k = named.has(keyOf(p)) ? keyOf(p) : OTHER
      const m = byDay.get(p.day) ?? new Map<string, number>()
      m.set(k, (m.get(k) ?? 0) + valueOf(p))
      byDay.set(p.day, m)
    }
    // Toutes les journées de la période, même vides : l'axe du temps reste régulier.
    const today = new Date()
    const columns: Column[] = Array.from({ length: data.days }, (_, i) => {
      const d = new Date(Date.UTC(today.getUTCFullYear(), today.getUTCMonth(), today.getUTCDate() - (data.days - 1 - i))).toISOString().slice(0, 10)
      return { label: dayLabel(d), title: dayTitle(d), segments: series.map((k) => ({ label: nameOf(k), value: byDay.get(d)?.get(k) ?? 0, color: colorOf(k) })) }
    })

    const total = ranked.reduce((n, [, v]) => n + v, 0)
    const prevCost = data.outcomes.some((o) => o.prev_cost_usd !== null) ? data.outcomes.reduce((n, o) => n + (o.prev_cost_usd ?? 0), 0) : null

    // Agents : coût, part du total, nombre de pipelines où ils apparaissent.
    const perAgent = new Map<string, { value: number; tokens: number; pipelines: Set<string> }>()
    for (const p of data.points) {
      const a = perAgent.get(p.agent_id) ?? { value: 0, tokens: 0, pipelines: new Set<string>() }
      a.value += valueOf(p)
      a.tokens += p.input_tokens + p.output_tokens
      a.pipelines.add(p.pipeline_id ?? NONE)
      perAgent.set(p.agent_id, a)
    }
    const agentsRanked = [...perAgent.entries()].sort((a, b) => b[1].value - a[1].value)

    const outcomes = data.outcomes
      .filter((o) => o.pipeline_id !== null && o.runs > 0)
      .map((o) => {
        const done = o.succeeded + o.failed
        const prevDone = o.prev_succeeded + o.prev_failed
        return {
          ...o,
          name: pipelineName(o.pipeline_id),
          rate: done > 0 ? o.succeeded / done : null,
          prevRate: prevDone > 0 ? o.prev_succeeded / prevDone : null,
          perSuccess: o.cost_usd !== null && o.succeeded > 0 ? o.cost_usd / o.succeeded : null,
        }
      })

    return { hasCost, columns, total, prevCost, ranked, nameOf, agentsRanked, agentName, outcomes, format: hasCost ? money : compact }
  }, [data, by, agents, pipelines])

  if (!data || !view) return null
  const { hasCost, format } = view
  const empty = view.total === 0 && view.outcomes.length === 0

  // Ce qu'il faut regarder en premier, déduit des chiffres de la période.
  const notes: { text: string; pipelineId?: string }[] = []
  const [topKey, topValue] = view.ranked[0] ?? [null, 0]
  if (topKey && view.total > 0 && view.ranked.length > 1 && topValue / view.total >= 0.4) {
    notes.push({ text: `${view.nameOf(topKey)} représente ${pct(topValue / view.total)} ${hasCost ? 'du coût' : 'des jetons'} (${format(topValue)}). C’est là qu’une optimisation rapporte le plus.`, pipelineId: by === 'pipeline' && topKey !== NONE ? topKey : undefined })
  }
  const weakest = [...view.outcomes].filter((o) => o.rate !== null && o.succeeded + o.failed >= 3).sort((a, b) => (a.rate ?? 1) - (b.rate ?? 1))[0]
  if (weakest && (weakest.rate ?? 1) < 0.8) {
    const drop = weakest.prevRate !== null && weakest.prevRate - (weakest.rate ?? 0) >= 0.1 ? `, en baisse de ${Math.round((weakest.prevRate - (weakest.rate ?? 0)) * 100)} points` : ''
    notes.push({ text: `« ${weakest.name} » ne réussit que ${weakest.succeeded} exécution${weakest.succeeded > 1 ? 's' : ''} sur ${weakest.succeeded + weakest.failed} (${pct(weakest.rate ?? 0)}${drop}). Chaque échec est payé pour rien.`, pipelineId: weakest.pipeline_id ?? undefined })
  }
  if (view.prevCost !== null && view.prevCost > 0 && hasCost && view.total / view.prevCost >= 1.5) {
    notes.push({ text: `Le coût a augmenté de ${Math.round((view.total / view.prevCost - 1) * 100)} % par rapport aux ${data.days} jours précédents (${money(view.prevCost)} → ${money(view.total)}).` })
  }
  const dearest = [...view.outcomes].filter((o) => o.perSuccess !== null).sort((a, b) => (b.perSuccess ?? 0) - (a.perSuccess ?? 0))[0]
  if (dearest && view.outcomes.filter((o) => o.perSuccess !== null).length > 1) {
    notes.push({ text: `« ${dearest.name} » coûte ${money(dearest.perSuccess ?? 0)} par exécution réussie, le plus élevé de vos pipelines.`, pipelineId: dearest.pipeline_id ?? undefined })
  }

  const open = (pipelineId: string) => {
    useAppStore.getState().setPipelineId(pipelineId)
    useAppStore.getState().setView('studio')
  }
  const s = data.savings

  return (
    <section className="grid gap-4" data-testid="cost-insights" aria-label="Coûts et résultats">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h2 className="text-sm font-semibold">Coûts et résultats</h2>
          {!hasCost && <p className="text-xs text-muted-foreground">Aucun tarif configuré : les montants sont en jetons. Renseignez les tarifs dans Connecteurs & Paramètres pour les voir en dollars.</p>}
        </div>
        <Toggle label="Période" value={days} options={RANGES} onChange={setDays} />
      </div>

      {empty ? (
        <p className="rounded-lg border border-dashed px-4 py-6 text-center text-sm text-muted-foreground">Aucune exécution sur la période. Les coûts par pipeline et par agent apparaîtront ici après la première.</p>
      ) : (
        <>
          <div className="grid gap-4 lg:grid-cols-3 [&>*]:min-w-0">
            <Card size="sm" className="lg:col-span-2">
              <CardHeader>
                <CardTitle className="flex flex-wrap items-center justify-between gap-2">
                  <span>{hasCost ? 'Coût' : 'Jetons'} par jour</span>
                  <Toggle
                    label="Répartition"
                    value={by}
                    options={[
                      { value: 'pipeline', label: 'Par pipeline' },
                      { value: 'agent', label: 'Par agent' },
                    ]}
                    onChange={setBy}
                  />
                </CardTitle>
                <p className="flex flex-wrap items-center gap-x-2 text-xs text-muted-foreground">
                  <b className="text-sm text-foreground tabular-nums" data-testid="insights-total">
                    {format(view.total)}
                  </b>
                  sur {data.days} jours
                  {hasCost && view.prevCost !== null && (
                    <>
                      <Trend now={view.total} before={view.prevCost} unit="percent" goodWhenUp={false} />
                      <span>par rapport aux {data.days} jours précédents</span>
                    </>
                  )}
                </p>
              </CardHeader>
              <CardContent>
                <ColumnChart columns={view.columns} format={format} empty="Aucune consommation enregistrée sur la période." />
              </CardContent>
            </Card>

            <Card size="sm">
              <CardHeader>
                <CardTitle className="flex items-center gap-1.5">
                  <Lightbulb className="size-4" /> À regarder en premier
                </CardTitle>
              </CardHeader>
              <CardContent>
                {notes.length === 0 ? (
                  <p className="text-sm text-muted-foreground">Rien d’anormal sur la période : pas de poste dominant, pas de pipeline en difficulté, pas de hausse marquée.</p>
                ) : (
                  <ul className="grid gap-2.5 text-sm" data-testid="insights-notes">
                    {notes.slice(0, 4).map((n) => (
                      <li key={n.text} className="grid gap-1">
                        <span>{n.text}</span>
                        {n.pipelineId && pipelines.some((p) => p.id === n.pipelineId) && (
                          <div>
                            <Button size="xs" variant="outline" onClick={() => open(n.pipelineId ?? '')}>
                              Ouvrir ce pipeline
                            </Button>
                          </div>
                        )}
                      </li>
                    ))}
                  </ul>
                )}
              </CardContent>
            </Card>
          </div>

          <div className="grid gap-4 lg:grid-cols-3 [&>*]:min-w-0">
            <Card size="sm">
              <CardHeader>
                <CardTitle>Taux de réussite par pipeline</CardTitle>
                <p className="text-xs text-muted-foreground">Exécutions terminées sur la période ; tendance par rapport à la précédente</p>
              </CardHeader>
              <CardContent>
                {view.outcomes.length === 0 ? (
                  <p className="py-6 text-center text-sm text-muted-foreground">Aucune exécution de pipeline sur la période.</p>
                ) : (
                  <ul className="grid gap-3" data-testid="insights-success">
                    {view.outcomes.slice(0, 6).map((o) => {
                      const done = o.succeeded + o.failed
                      return (
                        <li key={o.pipeline_id} className="grid gap-1 text-xs">
                          <div className="flex items-baseline justify-between gap-2">
                            <span className="min-w-0 truncate font-medium" title={o.name}>
                              {o.name}
                            </span>
                            <span className="flex shrink-0 items-center gap-1.5 tabular-nums">
                              {o.rate === null ? <span className="text-muted-foreground">aucune terminée</span> : <b>{pct(o.rate)}</b>}
                              {o.rate !== null && <Trend now={o.rate} before={o.prevRate} unit="points" goodWhenUp />}
                            </span>
                          </div>
                          <div className="flex h-2 gap-0.5 overflow-hidden rounded-full bg-muted" role="img" aria-label={`${o.succeeded} réussies, ${o.failed} en échec`}>
                            {o.succeeded > 0 && <span className="bg-state-success" style={{ width: `${(o.succeeded / Math.max(1, done)) * 100}%` }} />}
                            {o.failed > 0 && <span className="bg-state-error" style={{ width: `${(o.failed / Math.max(1, done)) * 100}%` }} />}
                          </div>
                          <div className="text-muted-foreground">
                            {o.succeeded} réussie{o.succeeded > 1 ? 's' : ''} · {o.failed} en échec
                            {o.cancelled > 0 && ` · ${o.cancelled} annulée${o.cancelled > 1 ? 's' : ''}`}
                            {o.perSuccess !== null && ` · ${money(o.perSuccess)} par réussite`}
                          </div>
                        </li>
                      )
                    })}
                  </ul>
                )}
              </CardContent>
            </Card>

            <Card size="sm">
              <CardHeader>
                <CardTitle>Agents les plus chers</CardTitle>
                <p className="text-xs text-muted-foreground">{hasCost ? 'Coût' : 'Jetons'} sur la période, tous pipelines confondus</p>
              </CardHeader>
              <CardContent>
                <BarList
                  format={format}
                  empty="Aucune consommation enregistrée."
                  bars={view.agentsRanked.slice(0, 8).map(([id, a]) => ({
                    label: view.agentName(id),
                    value: a.value,
                    detail: [
                      { label: 'Part du total', value: pct(a.value / Math.max(1e-9, view.total)) },
                      { label: 'Jetons', value: compact(a.tokens) },
                      { label: 'Pipelines', value: `${a.pipelines.size}` },
                    ],
                  }))}
                />
              </CardContent>
            </Card>

            <Card size="sm">
              <CardHeader>
                <CardTitle className="flex items-center gap-1.5">
                  <PiggyBank className="size-4" /> Économies
                </CardTitle>
                <p className="text-xs text-muted-foreground">Ce que la plateforme a évité de payer sur la période</p>
              </CardHeader>
              <CardContent className="grid gap-3 text-sm" data-testid="insights-savings">
                <div className="grid gap-0.5">
                  <span className="text-xs text-muted-foreground">Cache de prompt</span>
                  {s.cache_tokens > 0 ? (
                    <>
                      <b className="text-lg tabular-nums">{s.cache_usd !== null ? money(s.cache_usd) : `${compact(s.cache_tokens)} jetons`}</b>
                      <span className="text-xs text-muted-foreground">
                        {s.cache_usd !== null && `${compact(s.cache_tokens)} jetons d’entrée non facturés`}
                        {hasCost && s.cache_usd !== null && view.total > 0 && ` · sans le cache, la période aurait coûté ${money(view.total + s.cache_usd)}`}
                      </span>
                    </>
                  ) : (
                    <span className="text-xs text-muted-foreground">Aucune économie mesurée. Elle est comptée pour les modèles Anthropic, à partir des exécutions lancées après cette mise à jour.</span>
                  )}
                </div>
                <div className="grid gap-0.5">
                  <span className="text-xs text-muted-foreground">Compaction de l’historique</span>
                  {s.compactions > 0 ? (
                    <>
                      <b className="text-lg tabular-nums">{compact(s.compaction_tokens)} jetons</b>
                      <span className="text-xs text-muted-foreground">
                        retirés en {s.compactions} compaction{s.compactions > 1 ? 's' : ''}. C’est un minimum : chaque appel suivant de l’agent en profite à nouveau.
                      </span>
                    </>
                  ) : (
                    <span className="text-xs text-muted-foreground">Aucune compaction sur la période : aucun historique n’a été assez long pour être résumé.</span>
                  )}
                </div>
              </CardContent>
            </Card>
          </div>
        </>
      )}
    </section>
  )
}
