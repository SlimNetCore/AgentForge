import { useState, type ReactNode } from 'react'

import { cn } from '@/lib/utils'

/** Arrondit la valeur maximale à un nombre « propre » (1, 2 ou 5 × 10ⁿ) pour des graduations lisibles. */
function niceMax(max: number): number {
  if (max <= 0) return 1
  const pow = 10 ** Math.floor(Math.log10(max))
  const unit = max / pow
  return (unit <= 1 ? 1 : unit <= 2 ? 2 : unit <= 5 ? 5 : 10) * pow
}

export const compact = (n: number): string =>
  n >= 1_000_000 ? `${(n / 1_000_000).toFixed(n >= 10_000_000 ? 0 : 1)} M` : n >= 10_000 ? `${Math.round(n / 1000)} k` : n >= 1000 ? `${(n / 1000).toFixed(1)} k` : Number.isInteger(n) ? `${n}` : n.toFixed(2)

export interface Segment {
  /** Nom de la série (légende et infobulle). */
  label: string
  value: number
  /** Couleur CSS de la marque (variable `--viz-*`). */
  color: string
}

export interface Column {
  /** Libellé court sous la colonne (ex. « 04/12 »). */
  label: string
  /** Libellé complet pour l'infobulle. */
  title: string
  segments: Segment[]
}

function Tooltip({ title, rows, children }: { title: string; rows: { label: string; value: string; color?: string }[]; children?: ReactNode }) {
  return (
    <div className="pointer-events-none absolute bottom-full left-1/2 z-20 mb-2 w-max max-w-56 -translate-x-1/2 rounded-md border bg-popover px-2 py-1.5 text-xs text-popover-foreground shadow-lg">
      <div className="mb-0.5 font-medium">{title}</div>
      {rows.map((r) => (
        <div key={r.label} className="flex items-center gap-1.5">
          {r.color && <span className="size-2 shrink-0 rounded-sm" style={{ background: r.color }} />}
          <span className="text-muted-foreground">{r.label}</span>
          <span className="ml-auto pl-3 font-medium tabular-nums">{r.value}</span>
        </div>
      ))}
      {children}
    </div>
  )
}

/**
 * Colonnes dans le temps, empilées si plusieurs séries. Une seule échelle, graduations rondes,
 * colonnes fines à tête arrondie séparées par un interstice, infobulle au survol, légende dès deux séries.
 */
export function ColumnChart({ columns, format = compact, height = 160, empty, integer = false }: { columns: Column[]; format?: (n: number) => string; height?: number; empty: string; /** Valeurs entières (comptages) : la graduation médiane doit l'être aussi. */ integer?: boolean }) {
  const [hover, setHover] = useState<number | null>(null)
  const totals = columns.map((c) => c.segments.reduce((s, x) => s + x.value, 0))
  const nice = niceMax(Math.max(0, ...totals))
  // Comptages : un maximum pair, pour que la graduation du milieu tombe sur un entier.
  const max = integer ? Math.max(2, nice % 2 === 0 ? nice : nice + 1) : nice
  const series = columns[0]?.segments.map((s) => ({ label: s.label, color: s.color })) ?? []
  if (columns.length === 0 || totals.every((t) => t === 0)) return <p className="py-6 text-center text-sm text-muted-foreground">{empty}</p>
  // Assez de libellés pour se repérer, sans qu'ils se chevauchent.
  const every = Math.max(1, Math.ceil(columns.length / 8))

  return (
    <div>
      {series.length > 1 && (
        <div className="mb-2 flex flex-wrap gap-x-3 gap-y-1 text-xs text-muted-foreground">
          {series.map((s) => (
            <span key={s.label} className="flex items-center gap-1.5">
              <span className="size-2.5 rounded-sm" style={{ background: s.color }} /> {s.label}
            </span>
          ))}
        </div>
      )}
      <div className="flex gap-2">
        <div className="flex flex-col justify-between text-right text-[10px] text-muted-foreground tabular-nums" style={{ height }}>
          {[1, 0.5, 0].map((f) => (
            <span key={f} className="-translate-y-1/2 first:translate-y-0 last:translate-y-0">
              {format(max * f)}
            </span>
          ))}
        </div>
        <div className="min-w-0 flex-1">
          <div className="relative" style={{ height }}>
            {[0, 0.5, 1].map((f) => (
              <div key={f} className="absolute inset-x-0 border-t" style={{ bottom: `${f * 100}%`, borderColor: 'var(--viz-grid)' }} />
            ))}
            <div className="absolute inset-0 flex items-end justify-around gap-[2px]">
              {columns.map((c, i) => (
                <div key={i} className="relative flex h-full min-w-0 flex-1 items-end justify-center" onMouseEnter={() => setHover(i)} onMouseLeave={() => setHover(null)}>
                  <div className={cn('flex w-full max-w-6 flex-col-reverse gap-[2px] transition-opacity', hover !== null && hover !== i && 'opacity-50')} style={{ height: `${(totals[i] / max) * 100}%` }}>
                    {c.segments
                      .filter((s) => s.value > 0)
                      .map((s, k, arr) => (
                        <div key={s.label} className={cn('w-full', k === arr.length - 1 && 'rounded-t-[4px]')} style={{ background: s.color, flexGrow: s.value, flexBasis: 0, minHeight: 2 }} />
                      ))}
                  </div>
                  {hover === i && <Tooltip title={c.title} rows={c.segments.filter((s) => s.value > 0 || c.segments.length === 1).map((s) => ({ label: s.label, value: format(s.value), color: s.color }))} />}
                </div>
              ))}
            </div>
          </div>
          <div className="mt-1 flex justify-around gap-[2px] text-[10px] text-muted-foreground">
            {columns.map((c, i) => (
              <span key={i} className="flex min-w-0 flex-1 justify-center overflow-visible whitespace-nowrap">
                {i % every === 0 ? c.label : ''}
              </span>
            ))}
          </div>
        </div>
      </div>
    </div>
  )
}

export interface Bar {
  label: string
  value: number
  /** Détail affiché dans l'infobulle. */
  detail?: { label: string; value: string }[]
}

/** Barres horizontales d'une seule série, triées par l'appelant : nom à gauche, valeur au bout de la barre. */
export function BarList({ bars, format = compact, color = 'var(--viz-1)', empty }: { bars: Bar[]; format?: (n: number) => string; color?: string; empty: string }) {
  const [hover, setHover] = useState<number | null>(null)
  const max = Math.max(0, ...bars.map((b) => b.value))
  if (bars.length === 0 || max === 0) return <p className="py-6 text-center text-sm text-muted-foreground">{empty}</p>
  return (
    <div className="grid gap-1.5">
      {bars.map((b, i) => (
        <div key={b.label} className="relative grid grid-cols-[8rem_1fr] items-center gap-2 text-xs" onMouseEnter={() => setHover(i)} onMouseLeave={() => setHover(null)}>
          <span className="truncate text-right text-muted-foreground" title={b.label}>
            {b.label}
          </span>
          <div className="flex items-center gap-1.5">
            <div className={cn('h-4 rounded-r-[4px] transition-opacity', hover !== null && hover !== i && 'opacity-50')} style={{ width: `${Math.max(1, (b.value / max) * 82)}%`, background: color }} />
            <span className="tabular-nums">{format(b.value)}</span>
          </div>
          {hover === i && b.detail && <Tooltip title={b.label} rows={b.detail} />}
        </div>
      ))}
    </div>
  )
}
