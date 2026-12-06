import { AlertTriangle } from 'lucide-react'
import { useEffect, useState } from 'react'

import { api } from '@/lib/api'
import { cn } from '@/lib/utils'

interface Quotas {
  max_tokens_per_run?: number
  max_cost_per_run?: number
}

interface OwnBudget {
  budget_tokens?: number
  budget_cost?: number
}

/** Consommation de l'exécution face aux plafonds des Réglages (jetons, coût) ; alerte dès 80 %, rouge au-delà de 100 %. */
export function BudgetMeter({ tokens, cost, active, pipelineId }: { tokens: number; cost: number | null; active: boolean; pipelineId?: string | null }) {
  const [q, setQ] = useState<Quotas>({})
  useEffect(() => {
    void Promise.all([api.settingsGet<Quotas>('quotas'), pipelineId ? api.settingsGet<OwnBudget>(`pipeline_mode:${pipelineId}`) : Promise.resolve(null)]).then(([g, own]) =>
      setQ({
        max_tokens_per_run: own?.budget_tokens || g?.max_tokens_per_run,
        max_cost_per_run: own?.budget_cost || g?.max_cost_per_run,
      }),
    )
  }, [active, pipelineId])

  const bars = [
    q.max_tokens_per_run ? { label: 'Jetons', ratio: tokens / q.max_tokens_per_run, text: `${tokens.toLocaleString('fr-FR')} / ${q.max_tokens_per_run.toLocaleString('fr-FR')}` } : null,
    q.max_cost_per_run && cost !== null ? { label: 'Coût', ratio: cost / q.max_cost_per_run, text: `${cost.toFixed(2)} $ / ${q.max_cost_per_run.toFixed(2)} $` } : null,
  ].filter((b): b is { label: string; ratio: number; text: string } => b !== null)
  if (bars.length === 0) return null

  const worst = Math.max(...bars.map((b) => b.ratio))
  return (
    <div className={cn('grid gap-1.5 rounded-md border p-2 text-xs', worst >= 1 ? 'border-state-error/50 bg-state-error/10' : worst >= 0.8 ? 'border-state-waiting/50 bg-state-waiting/10' : 'bg-card')}>
      {worst >= 0.8 && (
        <div className="flex items-center gap-1.5 font-medium">
          <AlertTriangle className="size-3.5" />
          {worst >= 1 ? 'Budget dépassé : l’exécution s’arrête au prochain contrôle.' : 'Plus de 80 % du budget de cette exécution est consommé.'}
        </div>
      )}
      {bars.map((b) => (
        <div key={b.label} className="grid grid-cols-[3.5rem_1fr_auto] items-center gap-2">
          <span className="text-muted-foreground">{b.label}</span>
          <div className="h-1.5 overflow-hidden rounded-full bg-muted">
            <div className={cn('h-full rounded-full', b.ratio >= 1 ? 'bg-state-error' : b.ratio >= 0.8 ? 'bg-state-waiting' : 'bg-state-success')} style={{ width: `${Math.min(100, b.ratio * 100)}%` }} />
          </div>
          <span className="tabular-nums">{b.text}</span>
        </div>
      ))}
    </div>
  )
}
