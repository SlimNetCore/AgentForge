import { ChevronDown, ChevronRight } from 'lucide-react'
import { useMemo, useState } from 'react'

import type { Agent } from '@/lib/types'
import { cn } from '@/lib/utils'

import { agentVizColor } from './RunTimeline'
import type { Turn } from './TaskDetail'

const fmtDuration = (ms: number) => (ms < 1000 ? `${Math.round(ms)} ms` : ms < 60_000 ? `${(ms / 1000).toFixed(1)} s` : `${Math.floor(ms / 60_000)} min ${Math.round((ms % 60_000) / 1000)} s`)
const fmtTokens = (n: number) => (n >= 1_000_000 ? `${(n / 1_000_000).toFixed(2)} M` : n >= 1000 ? `${(n / 1000).toFixed(1)} k` : `${Math.round(n)}`)
const fmtCost = (usd: number) => `${usd.toFixed(usd < 1 ? 3 : 2)} $`
const pct = (part: number, whole: number) => (whole > 0 ? `${Math.round((part / whole) * 100)} %` : '0 %')

/** À quoi un agent passe son temps pendant un passage. */
type SegmentKind = 'model' | 'tool' | 'human'
const KINDS: Record<SegmentKind, { label: string; color: string }> = {
  model: { label: 'Modèle (réflexion et rédaction)', color: 'var(--viz-1)' },
  tool: { label: 'Outils', color: 'var(--viz-3)' },
  human: { label: 'Attente d’une personne', color: 'var(--viz-5)' },
}
const ORDER: SegmentKind[] = ['model', 'tool', 'human']

interface Segment {
  kind: SegmentKind
  start: number
  end: number
  /** Nom de l'outil, pour un segment « outil ». */
  name?: string
  failed?: boolean
}

const at = (iso: string) => new Date(iso).getTime()

/** Découpe un passage : appels d'outils (de l'appel à son résultat), attente d'une réponse humaine, et le reste au modèle. */
export function segmentsOf(turn: Turn): Segment[] {
  const busy: Segment[] = []
  turn.steps.forEach((s, i) => {
    if (s.kind === 'tool_call') {
      const result = turn.steps.slice(i + 1).find((x) => x.kind === 'observation' && x.name === s.name)
      if (result) busy.push({ kind: 'tool', start: at(s.created_at), end: at(result.created_at), name: s.name ?? 'outil', failed: result.is_error })
    } else if (s.kind === 'question') {
      const answer = turn.steps.slice(i + 1).find((x) => x.kind === 'answer')
      if (answer) busy.push({ kind: 'human', start: at(s.created_at), end: at(answer.created_at) })
    }
  })
  busy.sort((a, b) => a.start - b.start)
  const out: Segment[] = []
  let cursor = turn.start
  // Des outils lancés en parallèle se recouvrent : le temps n'est compté qu'une fois.
  for (const b of busy) {
    const start = Math.max(b.start, cursor)
    if (start > cursor) out.push({ kind: 'model', start: cursor, end: start })
    if (b.end > start) out.push({ ...b, start })
    cursor = Math.max(cursor, b.end)
  }
  if (turn.end > cursor) out.push({ kind: 'model', start: cursor, end: turn.end })
  return out
}

interface Props {
  turns: Turn[]
  agents: Agent[]
  selected?: string
  onSelect: (key: string) => void
}

/** Barre empilée à légende directe : chaque part est nommée, avec sa valeur. */
function Share({ title, parts, total, format }: { title: string; parts: { key: string; label: string; value: number; color: string }[]; total: number; format: (n: number) => string }) {
  const shown = parts.filter((p) => p.value > 0)
  return (
    <div className="grid gap-1.5">
      <div className="text-xs font-medium">{title}</div>
      <div className="flex h-3 gap-0.5 overflow-hidden rounded-[4px]">
        {shown.map((p) => (
          <div key={p.key} title={`${p.label} : ${format(p.value)} (${pct(p.value, total)})`} style={{ width: `${(p.value / total) * 100}%`, background: p.color }} className="min-w-1" />
        ))}
        {shown.length === 0 && <div className="w-full bg-muted" />}
      </div>
      <div className="flex flex-wrap gap-x-3 gap-y-0.5 text-[11px] text-muted-foreground">
        {shown.map((p) => (
          <span key={p.key} className="flex items-center gap-1">
            <span className="size-2 shrink-0 rounded-sm" style={{ background: p.color }} />
            <span className="text-foreground">{p.label}</span> {format(p.value)} · {pct(p.value, total)}
          </span>
        ))}
        {shown.length === 0 && <span>Aucune donnée.</span>}
      </div>
    </div>
  )
}

/**
 * Vue en cascade, façon traces distribuées : un passage par ligne dans l'ordre de démarrage, découpé entre
 * modèle, outils et attente humaine. On y lit qui a attendu qui, où part le temps et où part l'argent.
 */
export function RunWaterfall({ turns, agents, selected, onSelect }: Props) {
  const [open, setOpen] = useState<Set<string>>(new Set())
  const [hover, setHover] = useState<string | null>(null)
  const name = (id: string) => agents.find((a) => a.id === id)?.name ?? (id === 'platform-orchestrator' ? 'Orchestrateur AgentForge' : 'Agent')

  const rows = useMemo(() => {
    const ordered = [...turns].sort((a, b) => a.start - b.start)
    return ordered.map((t) => {
      // Le passage qui s'est terminé le plus tard avant celui-ci : c'est lui qu'on attendait.
      const before = ordered.filter((o) => o.key !== t.key && o.end <= t.start).sort((a, b) => b.end - a.end)[0]
      return { turn: t, segments: segmentsOf(t), waitedFor: before, gap: before ? t.start - before.end : 0 }
    })
  }, [turns])

  if (turns.length === 0) return <p className="p-2 text-sm text-muted-foreground">Aucune étape enregistrée pour cette exécution.</p>

  const start = Math.min(...turns.map((t) => t.start))
  const end = Math.max(...turns.map((t) => t.end))
  const span = Math.max(1, end - start)
  const x = (ms: number) => ((ms - start) / span) * 100

  const byKind = Object.fromEntries(ORDER.map((k) => [k, rows.reduce((sum, r) => sum + r.segments.filter((s) => s.kind === k).reduce((n, s) => n + (s.end - s.start), 0), 0)])) as Record<SegmentKind, number>
  const worked = ORDER.reduce((n, k) => n + byKind[k], 0)
  const agentIds = [...new Set(turns.map((t) => t.agentId))]
  const priced = turns.some((t) => t.usage.cost !== null)
  const spend = (t: Turn) => (priced ? (t.usage.cost ?? 0) : t.usage.tokensIn + t.usage.tokensOut)
  const byAgent = agentIds.map((id) => ({ key: id, label: name(id), value: turns.filter((t) => t.agentId === id).reduce((n, t) => n + spend(t), 0), color: agentVizColor(agents, id) })).sort((a, b) => b.value - a.value)
  const spent = byAgent.reduce((n, a) => n + a.value, 0)
  const toggle = (key: string) =>
    setOpen((cur) => {
      const next = new Set(cur)
      if (!next.delete(key)) next.add(key)
      return next
    })

  return (
    <div className="grid gap-4" data-testid="run-waterfall">
      <div className="grid gap-4 md:grid-cols-2">
        <Share
          title={`Où part le temps — ${fmtDuration(worked)} de travail cumulé${worked > span * 1.05 ? `, ${fmtDuration(span)} écoulés (agents en parallèle)` : ''}`}
          parts={ORDER.map((k) => ({ key: k, label: KINDS[k].label, value: byKind[k], color: KINDS[k].color }))}
          total={worked}
          format={fmtDuration}
        />
        <Share title={priced ? `Où part l’argent — ${fmtCost(spent)}` : `Où partent les jetons — ${fmtTokens(spent)} (aucun tarif configuré)`} parts={byAgent} total={spent} format={priced ? fmtCost : (n) => `${fmtTokens(n)} jetons`} />
      </div>

      <div className="grid grid-cols-[minmax(9rem,14rem)_1fr_7.5rem] items-center gap-x-3 gap-y-1">
        <span className="text-[10px] tracking-wide text-muted-foreground uppercase">Passage</span>
        <div className="relative h-4 text-[10px] text-muted-foreground tabular-nums">
          {[0, 0.25, 0.5, 0.75, 1].map((f) => (
            <span key={f} className={cn('absolute whitespace-nowrap', f === 0 ? '' : f === 1 ? '-translate-x-full' : '-translate-x-1/2')} style={{ left: `${f * 100}%` }}>
              {fmtDuration(span * f)}
            </span>
          ))}
        </div>
        <span className="text-right text-[10px] tracking-wide text-muted-foreground uppercase">Durée · {priced ? 'coût' : 'jetons'}</span>

        {rows.map(({ turn: t, segments, waitedFor, gap }) => {
          const tools = segments.filter((s) => s.kind !== 'model')
          const expanded = open.has(t.key)
          const Chevron = expanded ? ChevronDown : ChevronRight
          return (
            <div key={t.key} className="contents">
              <div className="flex min-w-0 items-center gap-1 text-xs">
                <button
                  type="button"
                  className={cn('rounded p-0.5 text-muted-foreground hover:bg-accent hover:text-foreground', tools.length === 0 && 'invisible')}
                  aria-expanded={expanded}
                  aria-label={expanded ? 'Masquer le détail' : 'Afficher les outils et les attentes de ce passage'}
                  onClick={() => toggle(t.key)}
                >
                  <Chevron className="size-3.5" />
                </button>
                <span className="size-2.5 shrink-0 rounded-sm" style={{ background: agentVizColor(agents, t.agentId) }} />
                <button type="button" className={cn('min-w-0 truncate text-left hover:underline', selected === t.key && 'font-semibold')} title="Ouvrir le détail de ce passage" onClick={() => onSelect(t.key)}>
                  {t.n}. {name(t.agentId)}
                </button>
              </div>
              <div className="relative h-6" onMouseEnter={() => setHover(t.key)} onMouseLeave={() => setHover(null)}>
                {[0, 0.25, 0.5, 0.75, 1].map((f) => (
                  <div key={f} className="absolute inset-y-0 border-l" style={{ left: `${f * 100}%`, borderColor: 'var(--viz-grid)' }} />
                ))}
                {/* Attente : du passage précédent jusqu'au démarrage de celui-ci. */}
                {waitedFor && gap > span * 0.004 && <div className="absolute top-1/2 border-t border-dashed border-muted-foreground/50" style={{ left: `${x(waitedFor.end)}%`, width: `${x(t.start) - x(waitedFor.end)}%` }} />}
                <div className={cn('absolute top-1 flex h-4 min-w-1.5 gap-px overflow-hidden rounded-[4px]', t.status === 'running' && 'animate-pulse')} style={{ left: `${x(t.start)}%`, width: `${Math.max(0.6, x(t.end) - x(t.start))}%` }}>
                  {segments.map((s, i) => (
                    <div key={i} style={{ flexGrow: Math.max(1, s.end - s.start), flexBasis: 0, background: KINDS[s.kind].color }} />
                  ))}
                  {segments.length === 0 && <div className="grow" style={{ background: KINDS.model.color }} />}
                </div>
                {t.status === 'error' && (
                  <span className="absolute top-0 flex size-3 items-center justify-center rounded-full bg-background text-[9px] leading-none font-bold" style={{ left: `calc(${x(t.end)}% - 2px)`, color: 'var(--viz-critical)' }}>
                    !
                  </span>
                )}
                {hover === t.key && (
                  <span className={cn('pointer-events-none absolute bottom-full z-20 mb-1 w-max max-w-72 rounded-md border bg-popover px-2 py-1.5 text-left text-xs text-popover-foreground shadow-lg', x(t.start) > 55 ? 'right-0' : 'left-0')}>
                    <span className="block font-medium">
                      {name(t.agentId)} · passage {t.n}
                    </span>
                    <span className="block text-muted-foreground">
                      Démarre à {fmtDuration(t.start - start)} · dure {fmtDuration(t.end - t.start)}
                    </span>
                    {waitedFor && (
                      <span className="block text-muted-foreground">
                        A attendu {name(waitedFor.agentId)} (passage {waitedFor.n}){gap > 50 ? `, puis ${fmtDuration(gap)} avant de démarrer` : ''}
                      </span>
                    )}
                    {ORDER.map((k) => {
                      const ms = segments.filter((s) => s.kind === k).reduce((n, s) => n + (s.end - s.start), 0)
                      return ms > 0 ? (
                        <span key={k} className="flex items-center gap-1 text-muted-foreground">
                          <span className="size-2 rounded-sm" style={{ background: KINDS[k].color }} />
                          {KINDS[k].label} : {fmtDuration(ms)}
                        </span>
                      ) : null
                    })}
                    <span className="block text-muted-foreground">{t.status === 'running' ? 'En cours' : t.status === 'error' ? 'Sans réponse finale (échec ou interruption)' : 'Terminé'}</span>
                  </span>
                )}
              </div>
              <span className="text-right text-[11px] text-muted-foreground tabular-nums">
                {fmtDuration(t.end - t.start)}
                {(priced ? t.usage.cost !== null : spend(t) > 0) && ` · ${priced ? fmtCost(t.usage.cost ?? 0) : fmtTokens(spend(t))}`}
              </span>

              {expanded &&
                tools.map((s, i) => (
                  <div key={`${t.key}-${i}`} className="contents">
                    <span className={cn('truncate pl-9 font-mono text-[11px]', s.failed ? 'text-state-error' : 'text-muted-foreground')} title={s.name}>
                      {s.kind === 'human' ? 'réponse attendue' : s.name}
                      {s.failed && ' (échec)'}
                    </span>
                    <div className="relative h-4">
                      <div className="absolute top-1 h-2 min-w-1 rounded-[3px]" style={{ left: `${x(s.start)}%`, width: `${Math.max(0.4, x(s.end) - x(s.start))}%`, background: KINDS[s.kind].color }} />
                    </div>
                    <span className="text-right text-[11px] text-muted-foreground tabular-nums">{fmtDuration(s.end - s.start)}</span>
                  </div>
                ))}
            </div>
          )
        })}
      </div>
      <p className="text-xs text-muted-foreground">
        Chaque ligne est un passage d’agent, dans l’ordre de démarrage. Le trait pointillé relie un passage à celui qu’il a attendu ; deux barres qui se chevauchent ont tourné en parallèle. Dépliez une ligne pour voir ses appels d’outils, cliquez son nom
        pour ouvrir le détail. Le temps « modèle » comprend l’attente de la réponse du fournisseur.
      </p>
    </div>
  )
}
