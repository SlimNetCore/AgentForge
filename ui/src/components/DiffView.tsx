import { diffLines, diffWordsWithSpace, type Change } from 'diff'
import { ChevronsUpDown } from 'lucide-react'
import { Fragment, useMemo, useState } from 'react'

import { cn } from '@/lib/utils'

/** Statistiques mots (utilisées par les résumés compacts). */
export function diffStats(before: string, after: string) {
  let added = 0
  let removed = 0
  for (const p of diffWordsWithSpace(before, after)) {
    const n = p.value.split(/\s+/).filter(Boolean).length
    if (p.added) added += n
    else if (p.removed) removed += n
  }
  return { added, removed }
}

type Seg = { text: string; hl: boolean }
type Row =
  | { kind: 'ctx'; oldNo: number; newNo: number; text: string }
  | { kind: 'del'; oldNo: number; text: string }
  | { kind: 'add'; newNo: number; text: string }
  | { kind: 'mod'; oldNo: number; newNo: number; oldSegs: Seg[]; newSegs: Seg[] }

const linesOf = (c: Change): string[] => {
  const v = c.value.endsWith('\n') ? c.value.slice(0, -1) : c.value
  return v.split('\n')
}

/** Transforme la différence ligne à ligne en lignes de type git : contexte, ajout, suppression, modification. */
function buildRows(before: string, after: string): Row[] {
  const parts = diffLines(before, after)
  const rows: Row[] = []
  let o = 1
  let n = 1
  for (let i = 0; i < parts.length; i++) {
    const p = parts[i]
    if (!p.added && !p.removed) {
      for (const text of linesOf(p)) rows.push({ kind: 'ctx', oldNo: o++, newNo: n++, text })
      continue
    }
    const next = parts[i + 1]
    const removed = p.removed ? linesOf(p) : []
    const added = p.removed ? (next?.added ? linesOf(next) : []) : linesOf(p)
    if (p.removed && next?.added) i++
    const pairs = Math.min(removed.length, added.length)
    // Lignes appariées = modifications : surlignage des mots changés dans la ligne.
    for (let k = 0; k < pairs; k++) {
      const wd = diffWordsWithSpace(removed[k], added[k])
      rows.push({
        kind: 'mod',
        oldNo: o++,
        newNo: n++,
        oldSegs: wd.filter((w) => !w.added).map((w) => ({ text: w.value, hl: !!w.removed })),
        newSegs: wd.filter((w) => !w.removed).map((w) => ({ text: w.value, hl: !!w.added })),
      })
    }
    for (let k = pairs; k < removed.length; k++) rows.push({ kind: 'del', oldNo: o++, text: removed[k] })
    for (let k = pairs; k < added.length; k++) rows.push({ kind: 'add', newNo: n++, text: added[k] })
  }
  return rows
}

const CONTEXT = 3

/** Regroupe les lignes inchangées lointaines en blocs repliables (comme les « hunks » de git). */
type Item = { type: 'row'; row: Row; idx: number } | { type: 'fold'; from: number; to: number }
function fold(rows: Row[], expanded: Set<number>): Item[] {
  const changed = rows.map((r) => r.kind !== 'ctx')
  const near = rows.map((_, i) => {
    for (let d = -CONTEXT; d <= CONTEXT; d++) if (changed[i + d]) return true
    return false
  })
  const items: Item[] = []
  let i = 0
  while (i < rows.length) {
    if (near[i] || expanded.has(i)) {
      items.push({ type: 'row', row: rows[i], idx: i })
      i++
      continue
    }
    let j = i
    while (j < rows.length && !near[j] && !expanded.has(j)) j++
    items.push({ type: 'fold', from: i, to: j })
    i = j
  }
  return items
}

const GUTTER = 'select-none px-2 text-right text-[10px] text-muted-foreground/70 tabular-nums align-top'

function Segs({ segs, tone }: { segs: Seg[]; tone: 'del' | 'add' }) {
  return (
    <>
      {segs.map((s, i) => (
        <span key={i} className={cn(s.hl && (tone === 'del' ? 'rounded-sm bg-red-500/40 text-red-100' : 'rounded-sm bg-emerald-500/40 text-emerald-100'))}>
          {s.text}
        </span>
      ))}
    </>
  )
}

const CELL = {
  del: 'bg-red-500/10',
  add: 'bg-emerald-500/10',
  ctx: '',
  empty: 'bg-muted/20',
}

/**
 * Comparaison façon git : vue côte à côte ou unifiée, numéros de ligne, lignes ajoutées / supprimées / modifiées
 * (mots modifiés surlignés), blocs inchangés repliables.
 */
export function DiffView({ before, after, className, beforeLabel = 'Avant', afterLabel = 'Après' }: { before: string; after: string; className?: string; beforeLabel?: string; afterLabel?: string }) {
  const [mode, setMode] = useState<'split' | 'unified'>('split')
  const [expanded, setExpanded] = useState<Set<number>>(new Set())
  const rows = useMemo(() => buildRows(before, after), [before, after])
  const items = useMemo(() => fold(rows, expanded), [rows, expanded])
  const counts = useMemo(() => {
    let added = 0
    let removed = 0
    let modified = 0
    for (const r of rows) {
      if (r.kind === 'add') added++
      else if (r.kind === 'del') removed++
      else if (r.kind === 'mod') modified++
    }
    return { added, removed, modified }
  }, [rows])
  const identical = before === after

  const expand = (from: number, to: number) =>
    setExpanded((s) => {
      const n = new Set(s)
      for (let i = from; i < to; i++) n.add(i)
      return n
    })

  const foldRow = (it: Extract<Item, { type: 'fold' }>, cols: number) => (
    <tr key={`f${it.from}`}>
      <td colSpan={cols} className="p-0">
        <button type="button" onClick={() => expand(it.from, it.to)} className="flex w-full items-center justify-center gap-1.5 bg-sky-500/10 py-1 text-[11px] text-sky-300 hover:bg-sky-500/20">
          <ChevronsUpDown className="size-3" /> {it.to - it.from} ligne(s) inchangée(s)
        </button>
      </td>
    </tr>
  )

  return (
    <div className={cn('flex min-h-0 flex-col gap-2', className)}>
      <div className="flex flex-wrap items-center gap-2 text-xs">
        <span className="rounded bg-emerald-500/15 px-1.5 py-0.5 text-emerald-300">+{counts.added} ajout(s)</span>
        <span className="rounded bg-red-500/15 px-1.5 py-0.5 text-red-300">−{counts.removed} suppression(s)</span>
        <span className="rounded bg-amber-500/15 px-1.5 py-0.5 text-amber-300">~{counts.modified} modification(s)</span>
        <div className="ml-auto flex overflow-hidden rounded-md border">
          {(['split', 'unified'] as const).map((m) => (
            <button key={m} type="button" onClick={() => setMode(m)} className={cn('px-2 py-0.5', mode === m ? 'bg-accent font-medium' : 'text-muted-foreground hover:bg-accent/50')}>
              {m === 'split' ? 'Côte à côte' : 'Unifié'}
            </button>
          ))}
        </div>
      </div>

      {identical ? (
        <p className="rounded border border-dashed p-3 text-sm text-muted-foreground">Aucune différence : le contenu est identique.</p>
      ) : (
        <div className="max-h-[56vh] overflow-auto rounded-lg border bg-black/20 font-mono text-xs leading-relaxed">
          <table className="w-full table-fixed border-collapse">
            {mode === 'split' ? (
              <>
                <colgroup>
                  <col className="w-10" />
                  <col />
                  <col className="w-10" />
                  <col />
                </colgroup>
                <thead className="sticky top-0 z-10 bg-card text-[10px] text-muted-foreground">
                  <tr>
                    <th colSpan={2} className="border-r px-2 py-1 text-left font-medium">
                      {beforeLabel}
                    </th>
                    <th colSpan={2} className="px-2 py-1 text-left font-medium">
                      {afterLabel}
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {items.map((it) => {
                    if (it.type === 'fold') return foldRow(it, 4)
                    const r = it.row
                    const left = r.kind === 'ctx' ? { no: r.oldNo, cls: CELL.ctx } : r.kind === 'del' || r.kind === 'mod' ? { no: r.oldNo, cls: CELL.del } : { no: null, cls: CELL.empty }
                    const right = r.kind === 'ctx' ? { no: r.newNo, cls: CELL.ctx } : r.kind === 'add' || r.kind === 'mod' ? { no: r.newNo, cls: CELL.add } : { no: null, cls: CELL.empty }
                    return (
                      <tr key={it.idx}>
                        <td className={cn(GUTTER, left.cls)}>{left.no}</td>
                        <td className={cn('border-r px-2 break-words whitespace-pre-wrap', left.cls)}>
                          {r.kind === 'mod' ? <Segs segs={r.oldSegs} tone="del" /> : r.kind === 'ctx' || r.kind === 'del' ? r.text : ''}
                        </td>
                        <td className={cn(GUTTER, right.cls)}>{right.no}</td>
                        <td className={cn('px-2 break-words whitespace-pre-wrap', right.cls)}>
                          {r.kind === 'mod' ? <Segs segs={r.newSegs} tone="add" /> : r.kind === 'ctx' || r.kind === 'add' ? r.text : ''}
                        </td>
                      </tr>
                    )
                  })}
                </tbody>
              </>
            ) : (
              <>
                <colgroup>
                  <col className="w-10" />
                  <col className="w-10" />
                  <col className="w-5" />
                  <col />
                </colgroup>
                <tbody>
                  {items.map((it) => {
                    if (it.type === 'fold') return foldRow(it, 4)
                    const r = it.row
                    if (r.kind === 'mod') {
                      return (
                        <Fragment key={it.idx}>
                          <tr className={CELL.del}>
                            <td className={GUTTER}>{r.oldNo}</td>
                            <td className={GUTTER} />
                            <td className="text-center text-red-400 select-none">−</td>
                            <td className="pr-2 break-words whitespace-pre-wrap">
                              <Segs segs={r.oldSegs} tone="del" />
                            </td>
                          </tr>
                          <tr className={CELL.add}>
                            <td className={GUTTER} />
                            <td className={GUTTER}>{r.newNo}</td>
                            <td className="text-center text-emerald-400 select-none">+</td>
                            <td className="pr-2 break-words whitespace-pre-wrap">
                              <Segs segs={r.newSegs} tone="add" />
                            </td>
                          </tr>
                        </Fragment>
                      )
                    }
                    const cls = r.kind === 'del' ? CELL.del : r.kind === 'add' ? CELL.add : ''
                    return (
                      <tr key={it.idx} className={cls}>
                        <td className={GUTTER}>{r.kind !== 'add' ? r.oldNo : ''}</td>
                        <td className={GUTTER}>{r.kind !== 'del' ? r.newNo : ''}</td>
                        <td className={cn('text-center select-none', r.kind === 'del' ? 'text-red-400' : 'text-emerald-400')}>{r.kind === 'del' ? '−' : r.kind === 'add' ? '+' : ''}</td>
                        <td className="pr-2 break-words whitespace-pre-wrap">{r.text}</td>
                      </tr>
                    )
                  })}
                </tbody>
              </>
            )}
          </table>
        </div>
      )}
    </div>
  )
}
