/** Menu de complétion au-dessus de la zone de saisie (mentions et commandes). */
export function MentionMenu({ items, index, onPick }: { items: { key: string; label: string; hint: string }[]; index: number; onPick: (i: number) => void }) {
  if (items.length === 0) return null
  return (
    <div className="max-h-52 overflow-y-auto rounded-md border bg-popover p-1 text-sm shadow-md" role="listbox" data-testid="mention-menu">
      {items.map((it, i) => (
        <button key={it.key} type="button" role="option" aria-selected={i === index} className={`flex w-full items-baseline gap-2 rounded px-2 py-1 text-left ${i === index ? 'bg-accent' : 'hover:bg-accent/60'}`} onMouseDown={(e) => { e.preventDefault(); onPick(i) }}>
          <span className="truncate">{it.label}</span>
          <span className="shrink-0 text-[11px] text-muted-foreground">{it.hint}</span>
        </button>
      ))}
    </div>
  )
}
