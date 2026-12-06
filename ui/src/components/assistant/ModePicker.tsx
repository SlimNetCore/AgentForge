import { Eye, Hand, Zap } from 'lucide-react'

import { MODES, type AssistantMode } from './approvals'

const ICONS = { ask: Hand, auto: Zap, plan: Eye }

/** Mode de permission de la conversation : trois choix côte à côte, avec leur explication au survol. */
export function ModePicker({ value, onChange }: { value: AssistantMode | null; onChange: (m: AssistantMode) => void }) {
  return (
    <div className="flex overflow-hidden rounded-md border text-xs" role="radiogroup" aria-label="Mode de l’Assistant" data-testid="mode-picker">
      {MODES.map((m) => {
        const Icon = ICONS[m.value]
        const on = value === m.value
        return (
          <button
            key={m.value}
            type="button"
            role="radio"
            aria-checked={on}
            title={m.hint}
            className={`flex items-center gap-1 px-2 py-1 ${on ? 'bg-primary text-primary-foreground' : 'hover:bg-accent/60'}`}
            onClick={() => onChange(m.value)}
          >
            <Icon className="size-3" /> {m.label}
          </button>
        )
      })}
    </div>
  )
}
