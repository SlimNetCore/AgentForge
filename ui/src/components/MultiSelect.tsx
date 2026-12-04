import { Check, ChevronDown, Search } from 'lucide-react'
import { useEffect, useRef, useState, type ReactNode } from 'react'

import { cn } from '@/lib/utils'

export interface MultiOption {
  value: string
  label: string
  description?: string
  /** Option cochée d'office et non modifiable (avec la raison affichée). */
  locked?: string
  badge?: ReactNode
}

interface Props {
  options: MultiOption[]
  selected: string[]
  onToggle: (value: string) => void
  placeholder: string
  /** Libellé du résumé, ex. « skill(s) ». */
  noun: string
  empty?: string
}

/** Liste déroulante à choix multiples : cases à cocher, recherche, résumé de la sélection dans le bouton. */
export function MultiSelect({ options, selected, onToggle, placeholder, noun, empty = 'Aucun élément.' }: Props) {
  const [open, setOpen] = useState(false)
  const [query, setQuery] = useState('')
  const root = useRef<HTMLDivElement>(null)
  const search = useRef<HTMLInputElement>(null)

  useEffect(() => {
    if (!open) return
    const onDown = (e: MouseEvent) => {
      if (!root.current?.contains(e.target as Node)) setOpen(false)
    }
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && setOpen(false)
    document.addEventListener('mousedown', onDown)
    document.addEventListener('keydown', onKey)
    search.current?.focus()
    return () => {
      document.removeEventListener('mousedown', onDown)
      document.removeEventListener('keydown', onKey)
    }
  }, [open])

  const isOn = (o: MultiOption) => !!o.locked || selected.includes(o.value)
  const chosen = options.filter(isOn)
  const q = query.trim().toLowerCase()
  const shown = q ? options.filter((o) => `${o.label} ${o.description ?? ''}`.toLowerCase().includes(q)) : options

  return (
    <div ref={root} className="relative">
      <button
        type="button"
        aria-haspopup="listbox"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className={cn('flex min-h-9 w-full items-center gap-2 rounded-md border bg-transparent px-3 py-1.5 text-left text-sm hover:bg-accent/40', open && 'ring-2 ring-ring/50')}
      >
        <span className="flex min-w-0 flex-1 flex-wrap gap-1">
          {chosen.length === 0 ? (
            <span className="text-muted-foreground">{placeholder}</span>
          ) : chosen.length <= 3 ? (
            chosen.map((o) => (
              <span key={o.value} className="max-w-40 truncate rounded bg-muted px-1.5 py-0.5 text-xs">
                {o.label}
              </span>
            ))
          ) : (
            <span>
              {chosen.length} {noun} sélectionné(s)
            </span>
          )}
        </span>
        <ChevronDown className={cn('size-4 shrink-0 text-muted-foreground transition-transform', open && 'rotate-180')} />
      </button>

      {open && (
        <div className="absolute inset-x-0 top-full z-40 mt-1 overflow-hidden rounded-md border bg-popover text-popover-foreground shadow-lg">
          {options.length > 6 && (
            <div className="flex items-center gap-2 border-b px-2">
              <Search className="size-3.5 shrink-0 text-muted-foreground" />
              <input ref={search} value={query} placeholder="Filtrer…" className="h-8 flex-1 bg-transparent text-sm outline-none placeholder:text-muted-foreground" onChange={(e) => setQuery(e.target.value)} />
            </div>
          )}
          <ul role="listbox" aria-multiselectable className="max-h-72 overflow-y-auto p-1">
            {shown.length === 0 && <li className="p-2 text-xs text-muted-foreground">{options.length === 0 ? empty : 'Aucun résultat.'}</li>}
            {shown.map((o) => {
              const on = isOn(o)
              return (
                <li key={o.value} role="option" aria-selected={on}>
                  <button
                    type="button"
                    disabled={!!o.locked}
                    onClick={() => onToggle(o.value)}
                    className={cn('flex w-full items-start gap-2 rounded px-2 py-1.5 text-left text-sm hover:bg-accent', o.locked && 'cursor-default opacity-70 hover:bg-transparent')}
                  >
                    <span className={cn('mt-0.5 flex size-4 shrink-0 items-center justify-center rounded border', on ? 'border-primary bg-primary text-primary-foreground' : 'border-input')}>{on && <Check className="size-3" />}</span>
                    <span className="min-w-0 flex-1">
                      <span className="flex items-center gap-1.5">
                        <span className="truncate font-medium">{o.label}</span>
                        {o.badge}
                      </span>
                      {(o.locked || o.description) && <span className="line-clamp-2 text-xs text-muted-foreground">{o.locked ?? o.description}</span>}
                    </span>
                  </button>
                </li>
              )
            })}
          </ul>
        </div>
      )}
    </div>
  )
}
