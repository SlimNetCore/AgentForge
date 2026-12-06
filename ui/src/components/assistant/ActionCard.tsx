import { ChevronDown, ChevronRight, Wrench } from 'lucide-react'
import { useState } from 'react'

import { BUILD_TOOLS, type Card } from './cards'

function pretty(text: string): string {
  try {
    return JSON.stringify(JSON.parse(text), null, 2)
  } catch {
    return text
  }
}

/** Une action de l'Assistant : une ligne, qui se déplie sur ses arguments et son résultat. */
export function ActionCard({ card }: { card: Card }) {
  const [open, setOpen] = useState(false)
  return (
    <div className="rounded-md border bg-card/50 text-xs" data-testid="action-card">
      <button type="button" className="flex w-full items-center gap-1.5 px-2 py-1 text-left hover:bg-accent/40" onClick={() => setOpen((o) => !o)}>
        {open ? <ChevronDown className="size-3 shrink-0" /> : <ChevronRight className="size-3 shrink-0" />}
        <Wrench className="size-3 shrink-0 text-muted-foreground" />
        <span className="truncate">{card.label}</span>
        {BUILD_TOOLS[card.name] ? null : <span className="text-muted-foreground">(outil {card.name})</span>}
        {card.result === null ? <span className="ml-auto animate-pulse text-state-waiting">…</span> : card.isError ? <span className="ml-auto text-state-error">échec</span> : <span className="ml-auto text-state-success">✓</span>}
      </button>
      {open && (
        <div className="grid gap-1.5 border-t px-2 py-1.5">
          <div>
            <div className="text-[10px] uppercase text-muted-foreground">Arguments</div>
            <pre className="max-h-40 overflow-auto whitespace-pre-wrap break-words">{pretty(card.args)}</pre>
          </div>
          {card.result !== null && (
            <div>
              <div className="text-[10px] uppercase text-muted-foreground">Résultat</div>
              <pre className={`max-h-40 overflow-auto whitespace-pre-wrap break-words ${card.isError ? 'text-state-error' : ''}`}>{pretty(card.result)}</pre>
            </div>
          )}
        </div>
      )}
    </div>
  )
}
